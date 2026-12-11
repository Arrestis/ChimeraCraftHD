//! Typed configuration for the Blu-ray authoring pipeline.
//!
//! Everything here is additive: the existing queue/Job workflow in
//! `main.rs` keeps working unchanged. `BdProject::from_legacy` adapts the
//! old flat settings into the new typed project so old callers can opt in
//! to the new engine one field at a time, and every struct is
//! `#[serde(default)]` so manifests written by older versions still load.

use serde::{Deserialize, Serialize};
use std::fmt;

// ---------------------------------------------------------------------------
// Video
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    /// H.264 / AVC through libx264 - the strict HD Blu-ray default.
    #[default]
    X264,
    /// H.265 / HEVC through libx265 - for UHD workflows.
    X265,
    /// Copy the source elementary stream unchanged.
    Copy,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::X264 => "H.264 (libx264)",
            VideoCodec::X265 => "H.265 (libx265)",
            VideoCodec::Copy => "Copy source stream",
        }
    }
    pub fn all() -> [VideoCodec; 3] {
        [VideoCodec::X264, VideoCodec::X265, VideoCodec::Copy]
    }
}

impl fmt::Display for VideoCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RateControl {
    /// Two-pass VBR with a target average bitrate (Blu-ray default).
    #[default]
    TwoPassVbr,
    /// Constant quality.
    Crf,
    /// One-pass average bitrate.
    Abr,
}

impl RateControl {
    pub fn label(self) -> &'static str {
        match self {
            RateControl::TwoPassVbr => "Two-pass VBR",
            RateControl::Crf => "Constant quality (CRF)",
            RateControl::Abr => "Average bitrate (1-pass)",
        }
    }
    pub fn all() -> [RateControl; 3] {
        [RateControl::TwoPassVbr, RateControl::Crf, RateControl::Abr]
    }
}

impl fmt::Display for RateControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One video track's typed settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoConfig {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    /// Frame rate as an exact rational ("24000/1001" for 23.976).
    pub fps_num: u32,
    pub fps_den: u32,
    pub preset: String,
    pub profile: String,
    pub level: String,
    pub rate_control: RateControl,
    pub bitrate_kbps: u32,
    pub crf: f32,
    pub maxrate_kbps: u32,
    pub bufsize_kbits: u32,
    pub slices: u32,
    pub aud: bool,
    pub pic_timing_sei: bool,
    pub nal_hrd: String,
    /// Fixed GOP length in frames. 0 = derive from the frame rate.
    pub gop_frames: u32,
    pub bframes: u32,
    pub ref_frames: u32,
    pub two_pass: bool,
    pub bluray_compliance: bool,
    /// Optional x264 tune (e.g. "film", "animation"). Empty = none.
    pub tune: String,
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            codec: VideoCodec::X264,
            width: 1920,
            height: 1080,
            fps_num: 24000,
            fps_den: 1001,
            preset: "slow".into(),
            profile: "High".into(),
            level: "4.1".into(),
            rate_control: RateControl::TwoPassVbr,
            bitrate_kbps: 25_000,
            crf: 18.0,
            maxrate_kbps: 40_000,
            bufsize_kbits: 30_000,
            slices: 4,
            aud: true,
            pic_timing_sei: true,
            nal_hrd: "vbr".into(),
            gop_frames: 0,
            bframes: 3,
            ref_frames: 4,
            two_pass: true,
            bluray_compliance: true,
            tune: String::new(),
        }
    }
}

/// Spec ceilings (kbps, video elementary stream) for Blu-ray H.264.
/// Level numbers follow the H.264 levels used on Blu-ray; the disc format
/// caps the HD profile at 40 Mbps regardless.
pub fn h264_level_max_kbps(level: &str) -> u32 {
    match level {
        "3.0" => 10_000,
        "3.1" => 14_000,
        "3.2" => 20_000,
        "4.0" => 25_000,
        _ => 40_000, // 4.1 / 4.2 / disc cap
    }
}

pub const BLURAY_LEVELS: [&str; 5] = ["4.1", "4.0", "3.2", "3.1", "3.0"];
pub const BLURAY_PRESETS: [&str; 10] = [
    "ultrafast", "fast", "medium", "slow", "slower", "veryslow", "placebo", "film", "animation",
    "grain",
];

impl VideoConfig {
    pub fn fps(&self) -> f32 {
        if self.fps_den == 0 {
            25.0
        } else {
            self.fps_num as f32 / self.fps_den as f32
        }
    }

    /// Exact rational frame rate for x264's `--fps` and the manifest.
    pub fn frame_rate_arg(&self) -> String {
        format!("{}/{}", self.fps_num.max(1), self.fps_den.max(1))
    }

    /// Framerate-locked GOP: one keyframe per second, at least 12 frames
    /// and at most 60. Blu-ray requires closed GOPs with a maximum
    /// duration of one second for the main program.
    pub fn effective_gop(&self) -> u32 {
        if self.gop_frames > 0 {
            return self.gop_frames;
        }
        (self.fps().round() as u32).clamp(12, 60)
    }

    /// VBV pair (maxrate, bufsize in kbit) for the selected level. The
    /// configured values win when they are non-zero, otherwise the level
    /// ceiling and a 30 Mbit buffer (the Blu-ray buffer model) are used.
    pub fn effective_vbv(&self) -> (u32, u32) {
        let level_cap = h264_level_max_kbps(&self.level);
        let maxrate = if self.maxrate_kbps > 0 {
            self.maxrate_kbps.min(level_cap)
        } else {
            level_cap.min(40_000)
        };
        let bufsize = if self.bufsize_kbits > 0 {
            self.bufsize_kbits
        } else {
            30_000
        };
        (maxrate, bufsize)
    }

    pub fn is_hd_frame_size(&self) -> bool {
        matches!(
            (self.width, self.height),
            (1920, 1080) | (1440, 1080) | (1280, 720) | (720, 576) | (720, 480)
        )
    }

    /// Human-readable problems; empty means the settings are valid.
    pub fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        if self.width == 0 || self.height == 0 {
            errs.push("The frame size must be greater than zero.".into());
        }
        if self.width % 2 != 0 || self.height % 2 != 0 {
            errs.push("The frame width and height must be even numbers for H.264/H.265.".into());
        }
        if self.fps_num == 0 || self.fps_den == 0 {
            errs.push("The frame rate must be a valid fraction such as 24000/1001.".into());
        }
        if self.codec == VideoCodec::X264 && self.bluray_compliance {
            if self.width > 1920 || self.height > 1080 {
                errs.push("HD Blu-ray tops out at 1920x1080 - use the H.265 path for UHD.".into());
            }
            if !self.is_hd_frame_size() {
                errs.push(
                    "Blu-ray accepts 1920x1080, 1280x720, 720x576 or 720x480 for HD video.".into(),
                );
            }
            let cap = h264_level_max_kbps(&self.level);
            if self.bitrate_kbps > cap {
                errs.push(format!(
                    "The video bitrate {} kbps is above the {} kbps cap for H.264 level {}.",
                    self.bitrate_kbps, cap, self.level
                ));
            }
            let (maxrate, _) = self.effective_vbv();
            if self.bitrate_kbps > maxrate {
                errs.push(format!(
                    "The average bitrate must not exceed the VBV maxrate ({} kbps).",
                    maxrate
                ));
            }
        }
        if self.rate_control != RateControl::Crf && self.bitrate_kbps == 0 {
            errs.push("A target bitrate is required for VBR/ABR rate control.".into());
        }
        if self.slices == 0 || self.slices > 16 {
            errs.push("The slice count must be between 1 and 16.".into());
        }
        errs
    }

    /// Non-fatal Blu-ray conformance notes worth surfacing in the UI.
    pub fn compliance_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        let gop = self.effective_gop();
        if gop as f32 / self.fps() > 1.05 {
            notes.push(format!(
                "A {}-frame GOP is longer than one second at {:.3} fps; Blu-ray players may reject it.",
                gop,
                self.fps()
            ));
        }
        if self.nal_hrd != "vbr" {
            notes.push("Blu-ray expects NAL HRD with VBR filling.".into());
        }
        if !self.aud {
            notes.push("Blu-ray expects access unit delimiters (AUD).".into());
        }
        if !self.pic_timing_sei {
            notes.push("Blu-ray expects picture timing SEI in the stream.".into());
        }
        if self.codec == VideoCodec::X264 && self.profile != "High" {
            notes.push("1080p Blu-ray uses the H.264 High profile.".into());
        }
        notes
    }

    /// x264 option list, in the order the CLI wants them. `pass` is 0 for
    /// a single pass, 1/2 for the first/second pass of two-pass VBR.
    pub fn x264_params(&self, pass: u8, stats_file: &str) -> Vec<(String, String)> {
        let mut p: Vec<(String, String)> = Vec::new();
        p.push(("preset".into(), self.preset.clone()));
        if !self.tune.trim().is_empty() {
            p.push(("tune".into(), self.tune.clone()));
        }
        p.push(("profile".into(), self.profile.to_lowercase()));
        p.push(("level".into(), self.level.clone()));
        p.push(("fps".into(), self.frame_rate_arg()));
        p.push(("input-res".into(), format!("{}x{}", self.width, self.height)));
        let gop = self.effective_gop();
        p.push(("keyint".into(), gop.to_string()));
        p.push(("min-keyint".into(), gop.to_string()));
        p.push(("scenecut".into(), "0".into()));
        p.push(("open-gop".into(), "0".into()));
        p.push(("bframes".into(), self.bframes.to_string()));
        p.push(("ref".into(), self.ref_frames.to_string()));
        p.push(("slices".into(), self.slices.to_string()));
        p.push(("aud".into(), if self.aud { "1" } else { "0" }.into()));
        if self.pic_timing_sei {
            p.push(("pic-struct".into(), "1".into()));
        }
        p.push(("nal-hrd".into(), self.nal_hrd.clone()));
        let (maxrate, bufsize) = self.effective_vbv();
        p.push(("vbv-maxrate".into(), maxrate.to_string()));
        p.push(("vbv-bufsize".into(), bufsize.to_string()));
        p.push(("vbv-init".into(), "0.9".into()));
        match self.rate_control {
            RateControl::Crf => p.push(("crf".into(), format!("{:.1}", self.crf))),
            RateControl::Abr => p.push(("bitrate".into(), self.bitrate_kbps.to_string())),
            RateControl::TwoPassVbr => {
                p.push(("bitrate".into(), self.bitrate_kbps.to_string()));
                p.push(("pass".into(), pass.max(1).to_string()));
                p.push(("stats".into(), stats_file.into()));
            }
        }
        p.push(("colorprim".into(), "bt709".into()));
        p.push(("transfer".into(), "bt709".into()));
        p.push(("colormatrix".into(), "bt709".into()));
        p
    }
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    /// Uncompressed 24-bit big-endian PCM (Blu-ray LPCM).
    #[default]
    PcmS24Be,
    /// Uncompressed 16-bit big-endian PCM.
    PcmS16Be,
    /// Dolby Digital (AC-3).
    Ac3,
    /// Dolby TrueHD (with the AC-3 core laced alongside).
    TrueHd,
    /// DTS (optional dcaenc path).
    Dca,
}

impl AudioCodec {
    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::PcmS24Be => "LPCM 24-bit",
            AudioCodec::PcmS16Be => "LPCM 16-bit",
            AudioCodec::Ac3 => "AC-3 (Dolby Digital)",
            AudioCodec::TrueHd => "TrueHD (lossless)",
            AudioCodec::Dca => "DTS",
        }
    }
    pub fn all() -> [AudioCodec; 5] {
        [
            AudioCodec::PcmS24Be,
            AudioCodec::PcmS16Be,
            AudioCodec::Ac3,
            AudioCodec::TrueHd,
            AudioCodec::Dca,
        ]
    }
    /// TrueHD is limited to 5.1 in practice; the others carry up to 7.1.
    pub fn channel_ceiling(self) -> u32 {
        match self {
            AudioCodec::TrueHd => 6,
            AudioCodec::Ac3 => 6,
            _ => 8,
        }
    }
}

impl fmt::Display for AudioCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioRole {
    #[default]
    Primary,
    /// The AC-3 core laced with TrueHD.
    CompatibilityCore,
    Commentary,
    Downmix,
}

impl AudioRole {
    pub fn label(self) -> &'static str {
        match self {
            AudioRole::Primary => "Primary (lossless)",
            AudioRole::CompatibilityCore => "Compatibility core",
            AudioRole::Commentary => "Commentary",
            AudioRole::Downmix => "Downmix",
        }
    }
    pub fn all() -> [AudioRole; 4] {
        [
            AudioRole::Primary,
            AudioRole::CompatibilityCore,
            AudioRole::Commentary,
            AudioRole::Downmix,
        ]
    }
}

impl fmt::Display for AudioRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One audio track. `offset_ms` shifts the track against the media clock
/// (positive = later), and is written into the manifest and the tsMuxeR
/// `timeshift` option so downstream muxing keeps exact sync.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioTrackConfig {
    pub label: String,
    pub role: AudioRole,
    pub codec: AudioCodec,
    /// ISO 639-2 language code ("eng", "fra", ...).
    pub language: String,
    pub source: String,
    /// AC-3 core for TrueHD lacing (empty when not lacing).
    pub core_source: String,
    pub channels: u32,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
    pub offset_ms: i64,
    /// For downmix tracks: index of the track this is a downmix of.
    pub downmix_from: Option<usize>,
}

impl Default for AudioTrackConfig {
    fn default() -> Self {
        Self {
            label: "Main audio".into(),
            role: AudioRole::Primary,
            codec: AudioCodec::TrueHd,
            language: "eng".into(),
            source: String::new(),
            core_source: String::new(),
            channels: 6,
            sample_rate: 48_000,
            bitrate_kbps: 0,
            offset_ms: 0,
            downmix_from: None,
        }
    }
}

/// The Blu-ray sample rates we accept.
pub const BLURAY_SAMPLE_RATES: [u32; 4] = [48_000, 96_000, 192_000, 44_100];

impl AudioTrackConfig {
    pub fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        if self.language.len() != 3 || !self.language.chars().all(|c| c.is_ascii_alphabetic()) {
            errs.push(format!(
                "\"{}\" is not a 3-letter language code (e.g. eng, fra, jpn).",
                self.language
            ));
        }
        if self.channels == 0 || self.channels > 8 {
            errs.push("Audio tracks carry 1 to 8 channels.".into());
        }
        if self.channels > self.codec.channel_ceiling() {
            errs.push(format!(
                "{} supports at most {} channels; use LPCM for more.",
                self.codec.label(),
                self.codec.channel_ceiling()
            ));
        }
        if !BLURAY_SAMPLE_RATES.contains(&self.sample_rate) {
            errs.push("Blu-ray uses 48, 96, 192 kHz (or 44.1 kHz for CD sources).".into());
        }
        if self.codec == AudioCodec::TrueHd && self.core_source.trim().is_empty() {
            errs.push(
                "TrueHD needs an AC-3 core track (or turn on paired-stream output).".into(),
            );
        }
        errs
    }

    /// Bytes per audio frame at this codec's nominal frame duration, used
    /// to size lacing buffers and to estimate output size.
    pub fn nominal_frame_duration_ms(&self) -> f32 {
        match self.codec {
            AudioCodec::Ac3 | AudioCodec::Dca => 32.0,
            AudioCodec::TrueHd => 1000.0 / 1200.0,
            _ => 1000.0 / 20.0, // 20 ms LPCM blocks
        }
    }
}

// ---------------------------------------------------------------------------
// Stream lacing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LacingMode {
    /// One `.thd+ac3` file with TrueHD access units and AC-3 frames interleaved.
    #[default]
    Interleave,
    /// Two separate elementary streams plus exact sync/delay metadata.
    PairedStreams,
}

impl LacingMode {
    pub fn label(self) -> &'static str {
        match self {
            LacingMode::Interleave => "Laced .thd+ac3 file",
            LacingMode::PairedStreams => "Paired streams + sync map",
        }
    }
    pub fn all() -> [LacingMode; 2] {
        [LacingMode::Interleave, LacingMode::PairedStreams]
    }
}

impl fmt::Display for LacingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LacingConfig {
    pub mode: LacingMode,
    /// TrueHD access-unit duration: always exactly 1/1200 s in the 48 kHz
    /// family (40/80/160 samples at 48/96/192 kHz = 75 ticks of the 90 kHz
    /// PTS clock). The lacer reads each AU's real length and rate from the
    /// stream itself; this value is shown for reference.
    pub truehd_au_ms: f32,
    /// Interleave the core AC-3 frame after each TrueHD group.
    pub keep_core_in_sync: bool,
}

impl Default for LacingConfig {
    fn default() -> Self {
        Self {
            mode: LacingMode::Interleave,
            truehd_au_ms: 1000.0 / 1200.0,
            keep_core_in_sync: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Subtitles and chapters
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleFormat {
    #[default]
    Pgs,
}

impl SubtitleFormat {
    pub fn label(self) -> &'static str {
        match self {
            SubtitleFormat::Pgs => "Blu-ray PGS (.sup)",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleTrackConfig {
    pub label: String,
    pub language: String,
    /// .srt or .ass input.
    pub source: String,
    pub offset_ms: i64,
    pub format: SubtitleFormat,
    /// Raster size is the video frame; text is scaled by this size in pixels.
    pub font_size: f32,
    /// Optional font file; empty = auto-detect a system font.
    pub font: String,
}

impl Default for SubtitleTrackConfig {
    fn default() -> Self {
        Self {
            label: "English subtitles".into(),
            language: "eng".into(),
            source: String::new(),
            offset_ms: 0,
            format: SubtitleFormat::Pgs,
            font_size: 42.0,
            font: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChapterSnap {
    /// Move the chapter to the last keyframe at or before its time.
    #[default]
    Before,
    Nearest,
    After,
}

impl ChapterSnap {
    pub fn label(self) -> &'static str {
        match self {
            ChapterSnap::Before => "Previous keyframe",
            ChapterSnap::Nearest => "Nearest keyframe",
            ChapterSnap::After => "Next keyframe",
        }
    }
    pub fn all() -> [ChapterSnap; 3] {
        [ChapterSnap::Before, ChapterSnap::Nearest, ChapterSnap::After]
    }
}

impl fmt::Display for ChapterSnap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ChapterConfig {
    pub source: String,
    pub align_to_keyframes: bool,
    pub snap: ChapterSnap,
    /// Optional keyframe list file (one time or "frame" per line).
    pub keyframe_source: String,
    /// Frame rate used to turn IDR frame indices into times when the
    /// elementary stream has no timing information.
    pub fps_num: u32,
    pub fps_den: u32,
}

impl Default for ChapterConfig {
    fn default() -> Self {
        Self {
            source: String::new(),
            align_to_keyframes: true,
            snap: ChapterSnap::Before,
            keyframe_source: String::new(),
            fps_num: 24000,
            fps_den: 1001,
        }
    }
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    pub output_dir: String,
    pub base_name: String,
    pub write_manifest: bool,
    pub write_meta: bool,
    pub write_chapters: bool,
    /// Disc name used in the tsMuxeR meta (the BDMV folder name).
    pub disc_name: String,
    /// Copy the video elementary stream when no encoder library is found.
    pub copy_video_when_no_encoder: bool,
    /// DiscCraft program used to burn the built files (empty = find it).
    pub disccraft_path: String,
    /// Hand the build to DiscCraft automatically when it succeeds.
    pub send_to_disccraft_after_build: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            output_dir: String::new(),
            base_name: "movie".into(),
            write_manifest: true,
            write_meta: true,
            write_chapters: true,
            disc_name: "BDMV".into(),
            copy_video_when_no_encoder: true,
            disccraft_path: String::new(),
            send_to_disccraft_after_build: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Project + legacy adapter
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BdProject {
    pub name: String,
    pub video: VideoConfig,
    pub audio: Vec<AudioTrackConfig>,
    pub subtitles: Vec<SubtitleTrackConfig>,
    pub chapters: ChapterConfig,
    pub lacing: LacingConfig,
    pub output: OutputConfig,
}

impl BdProject {
    /// A ready-to-edit Blu-ray project with one lossless track and its core.
    pub fn demo() -> Self {
        let mut primary = AudioTrackConfig::default();
        primary.label = "Main audio (TrueHD)".into();
        primary.codec = AudioCodec::TrueHd;
        primary.role = AudioRole::Primary;
        primary.channels = 6;
        primary.core_source = String::new();
        let mut core = AudioTrackConfig::default();
        core.label = "AC-3 core".into();
        core.codec = AudioCodec::Ac3;
        core.role = AudioRole::CompatibilityCore;
        core.language = "eng".into();
        core.bitrate_kbps = 640;
        let mut commentary = AudioTrackConfig::default();
        commentary.label = "Commentary".into();
        commentary.role = AudioRole::Commentary;
        commentary.codec = AudioCodec::Ac3;
        commentary.channels = 2;
        commentary.bitrate_kbps = 192;
        Self {
            name: "Untitled Blu-ray".into(),
            video: VideoConfig::default(),
            audio: vec![primary, core, commentary],
            subtitles: vec![SubtitleTrackConfig::default()],
            chapters: ChapterConfig::default(),
            lacing: LacingConfig::default(),
            output: OutputConfig::default(),
        }
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errs = self.video.validate();
        for (i, t) in self.audio.iter().enumerate() {
            for e in t.validate() {
                errs.push(format!("Audio track {} ({}): {}", i + 1, t.label, e));
            }
        }
        if !self.output.output_dir.trim().is_empty()
            && !std::path::Path::new(&self.output.output_dir).is_dir()
        {
            errs.push("The output folder does not exist yet - it will be created.".into());
        }
        errs
    }

    /// Non-fatal notes (compliance, fit, codec availability).
    pub fn notes(&self) -> Vec<String> {
        let mut notes = self.video.compliance_notes();
        let total_audio_kbps: u32 = self
            .audio
            .iter()
            .map(|t| if t.bitrate_kbps == 0 { 4608 } else { t.bitrate_kbps })
            .sum();
        if self.video.bitrate_kbps + total_audio_kbps > 48_000 && self.video.codec == VideoCodec::X264 {
            notes.push(format!(
                "Video + audio is about {} kbps; HD Blu-ray allows 48,000 kbps together.",
                self.video.bitrate_kbps + total_audio_kbps
            ));
        }
        if self.audio.iter().any(|t| t.codec == AudioCodec::TrueHd) {
            notes.push("TrueHD carries 5.1 at most; 7.1 needs DTS-HD MA or LPCM.".into());
        }
        let mut langs = std::collections::HashSet::new();
        for t in &self.audio {
            if !langs.insert(t.language.to_lowercase()) {
                notes.push(format!(
                    "More than one track uses \"{}\" - that is allowed, but players list each track separately.",
                    t.language
                ));
            }
        }
        notes
    }

    /// Estimated bytes for one hour of program, for the UI's size hint.
    pub fn estimated_bytes_per_hour(&self) -> u64 {
        let audio_kbps: u64 = self
            .audio
            .iter()
            .map(|t| {
                if t.bitrate_kbps == 0 {
                    (t.sample_rate as u64 / 1000) * t.channels as u64 * 24
                } else {
                    t.bitrate_kbps as u64
                }
            })
            .sum();
        (self.video.bitrate_kbps as u64 + audio_kbps) * 3600 / 8 * 1000
    }
}

/// The old flat encoder settings, field-for-field compatible with the
/// queue's Job, so existing callers keep their configuration and gain the
/// Blu-ray options only when they opt in.
#[derive(Clone, Debug, Default)]
pub struct LegacyEncodeSettings {
    pub format: String,
    pub preset: String,
    pub output: String,
    pub width: u32,
    pub height: u32,
    pub fps: String,
    pub bitrate_kbps: u32,
    pub quality: String,
    pub audio_codec: String,
    pub audio_channels: String,
    pub audio_bitrate_kbps: u32,
    pub audio_sample_rate: u32,
    pub authoring_export: String,
    pub source: String,
}

fn parse_fps(s: &str) -> (u32, u32) {
    let t = s.trim().trim_end_matches(" fps");
    if let Some((a, b)) = t.split_once('/') {
        if let (Ok(n), Ok(d)) = (a.trim().parse(), b.trim().parse()) {
            return (n, d);
        }
    }
    match t.parse::<f32>() {
        Ok(v) if v > 0.0 => {
            if (v - 23.976).abs() < 0.02 {
                (24000, 1001)
            } else if (v - 29.97).abs() < 0.03 {
                (30000, 1001)
            } else if (v - 59.94).abs() < 0.05 {
                (60000, 1001)
            } else {
                (v.round() as u32, 1)
            }
        }
        _ => (24000, 1001),
    }
}

fn channels_from_label(label: &str) -> u32 {
    if label.contains("7.1") {
        8
    } else if label.contains("5.1") {
        6
    } else if label.contains("Mono") {
        1
    } else {
        2
    }
}

fn codec_from_label(label: &str) -> AudioCodec {
    let l = label.to_lowercase();
    if l.contains("truehd") {
        AudioCodec::TrueHd
    } else if l.contains("lpcm") || l.contains("wav pcm 24") {
        AudioCodec::PcmS24Be
    } else if l.contains("wav pcm 16") {
        AudioCodec::PcmS16Be
    } else if l.contains("dts") {
        AudioCodec::Dca
    } else {
        AudioCodec::Ac3
    }
}

impl BdProject {
    /// Migration shim: old flat settings to the typed project. Existing
    /// fields keep their meaning; new Blu-ray fields get sensible defaults.
    pub fn from_legacy(s: &LegacyEncodeSettings) -> Self {
        let mut p = BdProject::default();
        p.name = if s.preset.trim().is_empty() {
            "Queue export".into()
        } else {
            s.preset.clone()
        };
        p.video.width = if s.width > 0 { s.width } else { 1920 };
        p.video.height = if s.height > 0 { s.height } else { 1080 };
        let (n, d) = parse_fps(&s.fps);
        p.video.fps_num = n;
        p.video.fps_den = d;
        p.video.bitrate_kbps = s.bitrate_kbps.max(1);
        p.video.rate_control = if s.quality.to_lowercase().contains("2-pass") {
            RateControl::TwoPassVbr
        } else if s.quality.to_lowercase().contains("vbr") || s.quality.to_lowercase().contains("quality") {
            RateControl::Crf
        } else {
            RateControl::Abr
        };
        p.video.two_pass = p.video.rate_control == RateControl::TwoPassVbr;
        p.video.maxrate_kbps = h264_level_max_kbps(&p.video.level);
        p.video.bufsize_kbits = 30_000;
        p.video.codec = if s.format.to_lowercase().contains("hevc") || s.format.to_lowercase().contains("h.265") {
            VideoCodec::X265
        } else if s.quality.to_lowercase().contains("stream copy") {
            VideoCodec::Copy
        } else {
            VideoCodec::X264
        };
        let mut track = AudioTrackConfig::default();
        track.source = s.source.clone();
        track.codec = codec_from_label(&s.audio_codec);
        track.channels = channels_from_label(&s.audio_channels);
        track.sample_rate = if s.audio_sample_rate > 0 {
            s.audio_sample_rate
        } else {
            48_000
        };
        track.bitrate_kbps = s.audio_bitrate_kbps;
        track.label = "Main audio".into();
        p.audio = vec![track];
        // Split output into directory + file stem by hand, not with
        // std::path::Path: a Windows path (D:\out\movie.m2ts) must parse the
        // same way on macOS/Linux, where '\' is just a character and Path
        // treats the whole string as one file name.
        let out_norm = s.output.replace('/', "\\");
        match out_norm.rfind('\\') {
            Some(sep) => {
                p.output.output_dir = out_norm[..sep].to_string();
                let file = &out_norm[sep + 1..];
                p.output.base_name = file
                    .rsplit('.')
                    .nth(1)
                    .unwrap_or(file)
                    .to_string();
            }
            None => {
                p.output.output_dir = String::new();
                let file = out_norm.as_str();
                p.output.base_name = file
                    .rsplit('.')
                    .nth(1)
                    .unwrap_or(file)
                    .to_string();
            }
        }
        p.output.write_meta = s.authoring_export.to_lowercase().contains("disc")
            || s.authoring_export.to_lowercase().contains("encore");
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_bluray_safe() {
        let v = VideoConfig::default();
        assert!(v.validate().is_empty(), "{:?}", v.validate());
        assert_eq!(v.effective_gop(), 24); // one second at 23.976
        assert_eq!(v.effective_vbv().0, 40_000);
    }

    #[test]
    fn oversize_or_odd_frames_are_rejected() {
        let mut v = VideoConfig::default();
        v.width = 3841;
        v.height = 2161;
        let errs = v.validate();
        assert!(errs.iter().any(|e| e.contains("1920x1080")));
        assert!(errs.iter().any(|e| e.contains("even")));
    }

    #[test]
    fn x264_params_carry_bluray_requirements() {
        let v = VideoConfig::default();
        let p = v.x264_params(2, "pass.log");
        let get = |k: &str| p.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone()).unwrap();
        assert_eq!(get("nal-hrd"), "vbr");
        assert_eq!(get("aud"), "1");
        assert_eq!(get("pic-struct"), "1");
        assert_eq!(get("slices"), "4");
        assert_eq!(get("vbv-maxrate"), "40000");
        assert_eq!(get("vbv-bufsize"), "30000");
        assert_eq!(get("keyint"), "24");
        assert_eq!(get("pass"), "2");
    }

    #[test]
    fn legacy_adapter_keeps_old_meanings() {
        let s = LegacyEncodeSettings {
            format: "Blu-ray".into(),
            preset: "Blu-ray 1080p".into(),
            output: "D:\\out\\movie.m2ts".into(),
            width: 1920,
            height: 1080,
            fps: "23.976 fps".into(),
            bitrate_kbps: 25_000,
            quality: "Target Bitrate (2-Pass)".into(),
            audio_codec: "Dolby Atmos (TrueHD, copy from source)".into(),
            audio_channels: "7.1 Surround".into(),
            audio_bitrate_kbps: 0,
            audio_sample_rate: 48_000,
            authoring_export: "DiscCraft".into(),
            source: "D:\\in\\movie.mkv".into(),
        };
        let p = BdProject::from_legacy(&s);
        assert_eq!(p.video.width, 1920);
        assert_eq!((p.video.fps_num, p.video.fps_den), (24000, 1001));
        assert_eq!(p.video.rate_control, RateControl::TwoPassVbr);
        assert_eq!(p.audio[0].codec, AudioCodec::TrueHd);
        assert_eq!(p.audio[0].channels, 8);
        assert_eq!(p.output.base_name, "movie");
        assert!(p.output.write_meta);
    }

    #[test]
    fn truehd_channel_ceiling_is_five_one() {
        let mut t = AudioTrackConfig::default();
        t.codec = AudioCodec::TrueHd;
        t.channels = 8;
        t.core_source = "core.ac3".into();
        assert!(t.validate().iter().any(|e| e.contains("6 channels")));
    }

    #[test]
    fn json_round_trip_keeps_unknown_fields_defaulted() {
        let p = BdProject::demo();
        let json = serde_json::to_string(&p).unwrap();
        let back: BdProject = serde_json::from_str(&json).unwrap();
        assert_eq!(back.audio.len(), p.audio.len());
        // old manifest without the new keys still loads
        let old = r#"{"name":"old","audio":[{"label":"a","language":"eng"}]}"#;
        let parsed: BdProject = serde_json::from_str(old).unwrap();
        assert_eq!(parsed.video.width, 1920);
        assert_eq!(parsed.audio[0].channels, 6);
    }
}
