//! tsMuxeR-style Muxer window: its settings, the `.meta` file it builds,
//! and running the tsMuxeR command-line program when it is installed.
//!
//! Without tsMuxeR the window still works for TS / M2TS / MKV muxing,
//! splitting, cutting, joining and demuxing through ffmpeg (stream copy,
//! see `run_splitter_job` in main.rs); Blu-ray / AVCHD folders and ISOs
//! need tsMuxeR itself, or are handed to DiscCraft.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;

/// The Output choices along the bottom of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OutMode {
    #[default]
    Ts,
    M2ts,
    Mkv,
    BdIso,
    BdFolder,
    Avchd,
    Demux,
}

impl OutMode {
    pub const ALL: [OutMode; 7] = [
        OutMode::Ts,
        OutMode::M2ts,
        OutMode::Mkv,
        OutMode::BdIso,
        OutMode::BdFolder,
        OutMode::Avchd,
        OutMode::Demux,
    ];
    pub fn label(self) -> &'static str {
        match self {
            OutMode::Ts => "TS muxing",
            OutMode::M2ts => "M2TS muxing",
            OutMode::Mkv => "MKV muxing",
            OutMode::BdIso => "Blu-ray ISO",
            OutMode::BdFolder => "Blu-ray folder",
            OutMode::Avchd => "AVCHD folder",
            OutMode::Demux => "Demux",
        }
    }
    /// File ending for single-file outputs (None = a folder).
    pub fn ext(self) -> Option<&'static str> {
        match self {
            OutMode::Ts => Some("ts"),
            OutMode::M2ts => Some("m2ts"),
            OutMode::Mkv => Some("mkv"),
            OutMode::BdIso => Some("iso"),
            _ => None,
        }
    }
    /// Only tsMuxeR can make these (disc structures).
    pub fn needs_tsmuxer(self) -> bool {
        matches!(self, OutMode::BdIso | OutMode::BdFolder | OutMode::Avchd)
    }
    pub fn field_label(self) -> &'static str {
        if self.ext().is_some() {
            "File name"
        } else {
            "Folder"
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BitrateMode {
    #[default]
    Vbr,
    RestrictedVbr,
    Cbr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ChapterMode {
    None,
    #[default]
    Every,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SplitMode {
    #[default]
    None,
    Duration,
    Size,
    Chapters,
}

/// Everything on the General, Blu-ray, Split & cut and Subtitles tabs.
#[derive(Clone, Debug)]
pub struct MuxSettings {
    pub bitrate: BitrateMode,
    pub max_kbps: f32,
    pub min_kbps: f32,
    pub cbr_kbps: f32,
    pub vbv_ms: u32,
    pub hdmv_ts: bool,
    pub open_folder_when_done: bool,
    pub chapters: ChapterMode,
    pub chapter_every_min: u32,
    pub custom_chapters: String,
    pub force_v3: bool,
    pub first_mpls: u32,
    pub first_m2ts: u32,
    pub start_time: String,
    pub split: SplitMode,
    pub split_secs: u32,
    pub split_size: f32,
    pub split_gb: bool,
    pub cut_enabled: bool,
    pub cut_start: String,
    pub cut_end: String,
    pub sub_font: String,
    pub sub_size: u32,
    pub sub_color: String,
    pub sub_border: u32,
    pub sub_line_spacing: f32,
    pub sub_bottom: u32,
    pub sub_fade: String,
    /// Build the meta text from these settings (off = the text is edited by hand).
    pub meta_auto: bool,
    pub meta_text: String,
}

impl Default for MuxSettings {
    fn default() -> Self {
        Self {
            bitrate: BitrateMode::Vbr,
            max_kbps: 48000.0,
            min_kbps: 0.0,
            cbr_kbps: 8000.0,
            vbv_ms: 500,
            hdmv_ts: true,
            open_folder_when_done: false,
            chapters: ChapterMode::Every,
            chapter_every_min: 5,
            custom_chapters: String::new(),
            force_v3: false,
            first_mpls: 0,
            first_m2ts: 0,
            start_time: "0:00:00.000".into(),
            split: SplitMode::None,
            split_secs: 60,
            split_size: 1.0,
            split_gb: true,
            cut_enabled: false,
            cut_start: "0:00:00.000".into(),
            cut_end: "0:00:00.000".into(),
            sub_font: "Arial".into(),
            sub_size: 65,
            sub_color: "0xffffffff".into(),
            sub_border: 5,
            sub_line_spacing: 1.0,
            sub_bottom: 24,
            sub_fade: "None".into(),
            meta_auto: true,
            meta_text: String::new(),
        }
    }
}

impl MuxSettings {
    /// The cut as (start, end) seconds, when cutting is on and valid.
    pub fn cut_secs(&self) -> Option<(f32, f32)> {
        if !self.cut_enabled {
            return None;
        }
        let s = parse_clock(&self.cut_start)?;
        let e = parse_clock(&self.cut_end)?;
        if e > s || (s > 0.0 && e == 0.0) {
            Some((s, e))
        } else {
            None
        }
    }
    /// Split size in megabytes.
    pub fn split_size_mb(&self) -> u32 {
        let mb = if self.split_gb { self.split_size * 1024.0 } else { self.split_size };
        mb.round().max(1.0) as u32
    }
}

/// The BDMV folder -> ISO tab.
#[derive(Clone, Debug)]
pub struct IsoForm {
    pub folder: String,
    pub output: String,
    pub disc: usize,
    pub label: String,
    pub status: String,
}

impl Default for IsoForm {
    fn default() -> Self {
        Self { folder: String::new(), output: String::new(), disc: 1, label: String::new(), status: String::new() }
    }
}

/// Recordable Blu-ray discs: (name, free 2048-byte sectors, layers).
pub const DISC_TYPES: [(&str, u64, u32); 5] = [
    ("BD-R 25 GB, 1 layer (12,219,392 sectors)", 12_219_392, 1),
    ("BD-R DL 50 GB, 2 layers (24,438,784 sectors)", 24_438_784, 2),
    ("BD-R XL 100 GB, 3 layers (48,878,592 sectors)", 48_878_592, 3),
    ("BD-R XL 128 GB, 4 layers (62,500,864 sectors)", 62_500_864, 4),
    ("BD-RE DL 50 GB, 2 layers (23,652,352 sectors)", 23_652_352, 2),
];

/// Sector numbers where each layer ends on a multi-layer disc (equal layers).
pub fn layer_breaks(free_sectors: u64, layers: u32) -> Vec<u64> {
    if layers < 2 {
        return Vec::new();
    }
    let per = free_sectors / layers as u64;
    (1..layers as u64).map(|i| per * i).collect()
}

/// Everything the Muxer window keeps besides the shared sp_* fields.
#[derive(Default)]
pub struct MuxerUi {
    pub tab: usize,
    pub settings: MuxSettings,
    pub out_mode: OutMode,
    pub sel_input: Option<usize>,
    pub sel_track: Option<(usize, usize)>,
    pub queue: Vec<MuxTask>,
    pub queue_open: bool,
    pub queue_running: bool,
    pub iso: IsoForm,
    pub tsmuxer: Option<PathBuf>,
    pub tsmuxer_checked: bool,
}

/// One entry of the Muxer queue.
#[derive(Clone, Debug)]
pub enum MuxTask {
    Ffmpeg { label: String, job: crate::SplitterJob },
    TsMuxer { label: String, meta: String, output: String },
}

impl MuxTask {
    pub fn label(&self) -> &str {
        match self {
            MuxTask::Ffmpeg { label, .. } | MuxTask::TsMuxer { label, .. } => label,
        }
    }
}

/// One track line for the meta file.
#[derive(Clone, Debug, Default)]
pub struct MetaTrack {
    pub kind: String,
    pub codec: String,
    pub path: String,
    pub track_id: u32,
    pub lang: String,
    pub delay_ms: i64,
    pub width: u32,
    pub height: u32,
}

/// tsMuxeR's codec name for an ffprobe codec (None = tsMuxeR can't mux it).
pub fn tsmuxer_codec(kind: &str, codec: &str) -> Option<&'static str> {
    let c = codec.to_ascii_lowercase();
    Some(match (kind, c.as_str()) {
        ("video", "h264") => "V_MPEG4/ISO/AVC",
        ("video", "hevc" | "h265") => "V_MPEGH/ISO/HEVC",
        ("video", "vvc" | "h266") => "V_MPEGI/ISO/VVC",
        ("video", "mpeg2video") => "V_MPEG-2",
        ("video", "vc1") => "V_MS/VFW/WVC1",
        ("audio", "ac3" | "eac3" | "truehd") => "A_AC3",
        ("audio", "dts" | "dca") => "A_DTS",
        ("audio", "aac") => "A_AAC",
        ("audio", "mp2" | "mp3") => "A_MP3",
        ("audio", c) if c.starts_with("pcm") => "A_LPCM",
        ("subtitle", "hdmv_pgs_subtitle" | "pgssub") => "S_HDMV/PGS",
        ("subtitle", "subrip" | "srt" | "text") => "S_TEXT/UTF8",
        _ => return None,
    })
}

/// "h:mm:ss.ms" (or plain seconds) to seconds.
pub fn parse_clock(s: &str) -> Option<f32> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut total = 0.0f64;
    for part in s.split(':') {
        let v: f64 = part.trim().parse().ok()?;
        total = total * 60.0 + v;
    }
    Some(total as f32)
}

/// Seconds to "h:mm:ss.mmm" (tsMuxeR's clock format, 2-digit hours for chapters).
pub fn fmt_clock(secs: f32, two_digit_hours: bool) -> String {
    let ms_total = (secs.max(0.0) as f64 * 1000.0).round() as u64;
    let h = ms_total / 3_600_000;
    let m = (ms_total / 60_000) % 60;
    let s = (ms_total / 1000) % 60;
    let ms = ms_total % 1000;
    if two_digit_hours {
        format!("{:02}:{:02}:{:02}.{:03}", h, m, s, ms)
    } else {
        format!("{}:{:02}:{:02}.{:03}", h, m, s, ms)
    }
}

/// Chapter start times shown on the Blu-ray tab.
pub fn chapter_times(s: &MuxSettings, total_secs: f32) -> Vec<f32> {
    match s.chapters {
        ChapterMode::None => Vec::new(),
        ChapterMode::Every => {
            let step = (s.chapter_every_min.max(1) * 60) as f32;
            let end = if total_secs > 0.0 { total_secs } else { 3600.0 };
            let mut v = Vec::new();
            let mut t = 0.0;
            while t <= end + 0.001 && v.len() < 1000 {
                v.push(t);
                t += step;
            }
            v
        }
        ChapterMode::Custom => s
            .custom_chapters
            .split([';', '\n', ','])
            .filter_map(parse_clock)
            .collect(),
    }
}

/// The MUXOPT line plus one line per track - the tsMuxeR meta file.
pub fn build_meta(tracks: &[MetaTrack], s: &MuxSettings, mode: OutMode, total_secs: f32) -> String {
    let mut opt = vec!["MUXOPT".to_string(), "--no-pcr-on-video-pid".into(), "--new-audio-pes".into()];
    if !s.hdmv_ts {
        opt.push("--no-hdmv-descriptors".into());
    }
    match s.bitrate {
        BitrateMode::Vbr => opt.push("--vbr".into()),
        BitrateMode::RestrictedVbr => {
            opt.push("--vbr".into());
            opt.push(format!("--minbitrate={}", s.min_kbps));
            opt.push(format!("--maxbitrate={}", s.max_kbps));
        }
        BitrateMode::Cbr => {
            opt.push("--cbr".into());
            opt.push(format!("--bitrate={}", s.cbr_kbps));
        }
    }
    opt.push(format!("--vbv-len={}", s.vbv_ms));
    match mode {
        OutMode::BdIso | OutMode::BdFolder => {
            opt.push(if s.force_v3 { "--blu-ray-v3".into() } else { "--blu-ray".into() })
        }
        OutMode::Avchd => opt.push("--avchd".into()),
        OutMode::Demux => opt.push("--demux".into()),
        _ => {}
    }
    if matches!(mode, OutMode::BdIso | OutMode::BdFolder | OutMode::Avchd | OutMode::M2ts) {
        match s.chapters {
            ChapterMode::Every => opt.push(format!("--auto-chapters={}", s.chapter_every_min.max(1))),
            ChapterMode::Custom => {
                let list: Vec<String> = chapter_times(s, total_secs).iter().map(|t| fmt_clock(*t, false)).collect();
                if !list.is_empty() {
                    opt.push(format!("--custom-chapters={}", list.join(";")));
                }
            }
            ChapterMode::None => {}
        }
        if s.first_mpls > 0 {
            opt.push(format!("--mplsOffset={}", s.first_mpls));
        }
        if s.first_m2ts > 0 {
            opt.push(format!("--m2tsOffset={}", s.first_m2ts));
        }
        if let Some(t) = parse_clock(&s.start_time).filter(|t| *t > 0.0) {
            // tsMuxeR's start time is on the 45 kHz clock.
            opt.push(format!("--start-time={}", (t as f64 * 45_000.0).round() as u64));
        }
    }
    match s.split {
        SplitMode::Duration => opt.push(format!("--split-duration={}s", s.split_secs.max(1))),
        SplitMode::Size => {
            let (v, unit) = if s.split_gb { (s.split_size, "GB") } else { (s.split_size, "MB") };
            opt.push(format!("--split-size={}{}", trim_num(v), unit));
        }
        _ => {}
    }
    if let Some((a, b)) = s.cut_secs() {
        opt.push(format!("--cut-start={}ms", (a * 1000.0).round() as u64));
        if b > a {
            opt.push(format!("--cut-end={}ms", (b * 1000.0).round() as u64));
        }
    }
    let mut out = opt.join(" ");
    out.push('\n');
    for t in tracks {
        let Some(codec) = tsmuxer_codec(&t.kind, &t.codec) else { continue };
        let mut line = format!("{}, \"{}\"", codec, t.path);
        if codec == "V_MPEG4/ISO/AVC" {
            line.push_str(", insertSEI, contSPS");
        }
        if codec == "S_TEXT/UTF8" {
            line.push_str(&format!(
                ", font-name=\"{}\", font-size={}, font-color={}, bottom-offset={}, font-border={}, text-align=center, video-width={}, video-height={}, fps=23.976",
                s.sub_font, s.sub_size, s.sub_color, s.sub_bottom, s.sub_border,
                if t.width > 0 { t.width } else { 1920 },
                if t.height > 0 { t.height } else { 1080 },
            ));
            if (s.sub_line_spacing - 1.0).abs() > 0.001 {
                line.push_str(&format!(", line-spacing={}", trim_num(s.sub_line_spacing)));
            }
            if s.sub_fade != "None" {
                line.push_str(&format!(", fadein-time={}, fadeout-time={}", fade_ms(&s.sub_fade), fade_ms(&s.sub_fade)));
            }
        }
        if t.track_id > 0 {
            line.push_str(&format!(", track={}", t.track_id));
        }
        if t.delay_ms != 0 {
            line.push_str(&format!(", timeshift={}ms", t.delay_ms));
        }
        if !t.lang.trim().is_empty() && t.lang != "und" {
            line.push_str(&format!(", lang={}", t.lang.trim()));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn fade_ms(fade: &str) -> u32 {
    match fade {
        "Fast" => 100,
        "Normal" => 250,
        "Slow" => 500,
        _ => 0,
    }
}

fn trim_num(v: f32) -> String {
    let s = format!("{:.3}", v);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The quoted file paths in a meta file (to add them back as inputs).
pub fn meta_input_paths(meta: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in meta.lines() {
        if line.trim_start().starts_with("MUXOPT") {
            continue;
        }
        if let Some(start) = line.find('"') {
            if let Some(len) = line[start + 1..].find('"') {
                let p = line[start + 1..start + 1 + len].to_string();
                if !p.is_empty() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Where tsMuxeR is installed, if anywhere.
pub fn find_tsmuxer() -> Option<PathBuf> {
    for var in ["TSMUXER_PATH", "MEDIA_ENCODER_TSMUXER"] {
        if let Ok(v) = std::env::var(var) {
            let p = PathBuf::from(v.trim());
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let names: &[&str] = if cfg!(windows) { &["tsMuxeR.exe", "tsmuxer.exe"] } else { &["tsMuxeR", "tsmuxer"] };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(dir.clone());
        dirs.push(dir.join("tsMuxeR"));
    }
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let base = PathBuf::from(base);
                dirs.push(base.join("tsMuxeR"));
                dirs.push(base.join("Programs").join("tsMuxeR"));
            }
        }
    } else {
        dirs.push(PathBuf::from("/usr/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/Applications/tsMuxeR.app/Contents/MacOS"));
    }
    if let Ok(path) = std::env::var("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// "12.3% complete" -> 0.123
pub fn parse_tsmuxer_progress(line: &str) -> Option<f32> {
    let i = line.find("% complete")?;
    let num: String = line[..i].chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().chars().rev().collect();
    num.parse::<f32>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0))
}

/// Run tsMuxeR on `meta` (written to a temporary .meta file), reporting
/// progress like the other Splitter/Muxer jobs.
pub fn run_tsmuxer(exe: PathBuf, meta: String, output: String, tx: mpsc::Sender<crate::SplitMsg>) {
    use std::io::Read;
    let meta_path = std::env::temp_dir().join(format!("chimeracrafthd_{}_{}.meta", std::process::id(), crate::unix_millis()));
    if let Err(e) = std::fs::write(&meta_path, &meta) {
        let _ = tx.send(crate::SplitMsg::Done(false, format!("Could not write the meta file: {}", e)));
        return;
    }
    if let Some(parent) = Path::new(&output).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let child = crate::tool_command(&exe)
        .arg(&meta_path)
        .arg(&output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(crate::SplitMsg::Done(false, format!("Could not start tsMuxeR ({}): {}", exe.display(), e)));
            return;
        }
    };
    let _running = crate::RunningChild::register(&mut child);
    let mut log = String::new();
    if let Some(mut out) = child.stdout.take() {
        let mut buf = [0u8; 4096];
        let mut pending = String::new();
        while let Ok(n) = out.read(&mut buf) {
            if n == 0 {
                break;
            }
            pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(pos) = pending.find(['\n', '\r']) {
                let line: String = pending.drain(..=pos).collect();
                if let Some(p) = parse_tsmuxer_progress(&line) {
                    if tx.send(crate::SplitMsg::Progress(p)).is_err() {
                        let _ = child.kill();
                        return;
                    }
                } else if !line.trim().is_empty() {
                    log.push_str(line.trim());
                    log.push('\n');
                }
            }
        }
    }
    let mut err = String::new();
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    let _ = std::fs::remove_file(&meta_path);
    let msg = if ok {
        format!("Done: tsMuxeR wrote {}", output)
    } else {
        let detail = err.lines().chain(log.lines()).filter(|l| !l.trim().is_empty()).last().unwrap_or("no details").to_string();
        format!("tsMuxeR could not finish: {}", detail)
    };
    let _ = tx.send(crate::SplitMsg::Done(ok, msg));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<MetaTrack> {
        vec![
            MetaTrack { kind: "video".into(), codec: "h264".into(), path: r"D:\in.m2ts".into(), track_id: 4113, lang: String::new(), ..Default::default() },
            MetaTrack { kind: "audio".into(), codec: "ac3".into(), path: r"D:\in.m2ts".into(), track_id: 4352, lang: "eng".into(), delay_ms: -40, ..Default::default() },
            MetaTrack { kind: "subtitle".into(), codec: "subrip".into(), path: r"D:\in.srt".into(), track_id: 1, lang: "eng".into(), ..Default::default() },
            MetaTrack { kind: "video".into(), codec: "av1".into(), path: r"D:\x.mkv".into(), ..Default::default() },
        ]
    }

    #[test]
    fn default_meta_matches_tsmuxer_defaults() {
        let m = build_meta(&tracks(), &MuxSettings::default(), OutMode::Ts, 0.0);
        let first = m.lines().next().unwrap();
        assert_eq!(first, "MUXOPT --no-pcr-on-video-pid --new-audio-pes --vbr --vbv-len=500");
        assert!(m.contains("V_MPEG4/ISO/AVC, \"D:\\in.m2ts\", insertSEI, contSPS, track=4113"));
        assert!(m.contains("A_AC3, \"D:\\in.m2ts\", track=4352, timeshift=-40ms, lang=eng"));
        assert!(m.contains("S_TEXT/UTF8, \"D:\\in.srt\", font-name=\"Arial\", font-size=65"));
        assert!(!m.contains("x.mkv"), "AV1 is not muxable by tsMuxeR");
    }

    #[test]
    fn blu_ray_split_cut_and_chapters_options() {
        let mut s = MuxSettings::default();
        s.split = SplitMode::Size;
        s.split_size = 1.5;
        s.cut_enabled = true;
        s.cut_start = "0:01:00.000".into();
        s.cut_end = "0:02:30.500".into();
        s.bitrate = BitrateMode::Cbr;
        let m = build_meta(&tracks(), &s, OutMode::BdFolder, 600.0);
        let first = m.lines().next().unwrap();
        assert!(first.contains("--cbr --bitrate=8000"));
        assert!(first.contains("--blu-ray"));
        assert!(first.contains("--auto-chapters=5"));
        assert!(first.contains("--split-size=1.5GB"));
        assert!(first.contains("--cut-start=60000ms --cut-end=150500ms"));
        assert_eq!(s.split_size_mb(), 1536);
        assert_eq!(s.cut_secs(), Some((60.0, 150.5)));
    }

    #[test]
    fn clocks_chapters_and_progress() {
        assert_eq!(parse_clock("1:02:03.500"), Some(3723.5));
        assert_eq!(fmt_clock(3723.5, true), "01:02:03.500");
        let s = MuxSettings::default();
        let ch = chapter_times(&s, 900.0);
        assert_eq!(ch, vec![0.0, 300.0, 600.0, 900.0]);
        assert_eq!(parse_tsmuxer_progress("Processed 12.5% complete"), Some(0.125));
        assert_eq!(layer_breaks(24_438_784, 2), vec![12_219_392]);
        let paths = meta_input_paths("MUXOPT --vbr\nA_AC3, \"D:\\a b.ac3\", track=1\nV_MPEG-2, \"D:\\v.m2v\"\n");
        assert_eq!(paths, vec![r"D:\a b.ac3".to_string(), r"D:\v.m2v".to_string()]);
    }
}
