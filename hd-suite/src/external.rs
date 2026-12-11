//! Optional helpers outside this program: FFmpeg (real DTS decoding, real DTS core encoding, video
//! frames) and AAF files. All are behind small interfaces, so others can be swapped in.
use crate::formats;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

pub fn quiet(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
    c
}
static TOOL: Mutex<(String, Option<bool>)> = Mutex::new((String::new(), None));
/// Where FFmpeg is, when the main program has found it somewhere.
pub fn set_ffmpeg(path: &str) {
    let mut t = TOOL.lock().unwrap();
    if t.0 != path { *t = (path.into(), None); }
}
pub fn ffmpeg_path() -> String {
    let t = TOOL.lock().unwrap();
    if t.0.is_empty() { "ffmpeg".into() } else { t.0.clone() }
}
/// FFprobe comes with FFmpeg, in the same folder.
fn ffprobe_path() -> String {
    let p = PathBuf::from(ffmpeg_path());
    let beside = p.with_file_name(format!("ffprobe{}", std::env::consts::EXE_SUFFIX));
    if p.parent().is_some_and(|d| !d.as_os_str().is_empty()) && beside.is_file() { beside.display().to_string() } else { "ffprobe".into() }
}
/// Is FFmpeg installed?
pub fn ffmpeg() -> bool {
    if let Some(x) = TOOL.lock().unwrap().1 { return x; }
    let x = quiet(&ffmpeg_path()).arg("-version").status().is_ok_and(|s| s.success());
    TOOL.lock().unwrap().1 = Some(x);
    x
}
pub fn temp(ext: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("hdsuite_{}_{}.{ext}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// FFmpeg's name for a set of channels its DTS encoder accepts.
pub fn core_layout(names: &[&str]) -> Option<&'static str> {
    match names {
        ["C"] => Some("mono"), ["L", "R"] | ["Lt", "Rt"] => Some("stereo"), ["L", "R", "Ls", "Rs"] => Some("quad(side)"),
        ["L", "R", "C", "Ls", "Rs"] => Some("5.0(side)"), ["L", "R", "C", "LFE", "Ls", "Rs"] => Some("5.1(side)"), _ => None,
    }
}
/// How far FFmpeg's DTS core lags its input, in samples.
pub const CORE_DELAY: i64 = 512;

/// What will make a stream.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine { Reference, Core, Lossless { core: bool } }
/// The best engine for a selection.
pub fn engine(s: &formats::Selection, real: bool) -> Engine {
    if !real { return Engine::Reference; }
    let has = |l: u8| core_layout(&formats::coded_channels(l)).is_some();
    match s.stype {
        formats::MA if s.fs <= 96000 => {
            let five = if formats::is_7x(s.layout) || formats::is_discrete6(s.layout) { if matches!(s.layout, 22 | 24) { 18 } else { 19 } } else { s.layout };
            Engine::Lossless { core: s.fs == 48000 && s.kbps > 0 && has(five) && ffmpeg() }
        }
        formats::DS | formats::ES if s.fs <= 48000 && !formats::is_discrete6(s.layout) && has(s.layout) && ffmpeg() => Engine::Core,
        _ => Engine::Reference,
    }
}
pub fn engine_label(e: Engine) -> &'static str {
    match e {
        Engine::Reference => "Stand-in (plays in this program only)",
        Engine::Core => "Real DTS Digital Surround",
        Engine::Lossless { core: true } => "Real DTS-HD Master Audio with DTS core",
        Engine::Lossless { core: false } => "Real DTS-HD Master Audio, lossless only",
    }
}
/// Starts a real DTS core encode: feed 32-bit samples to its stdin.
pub fn ffmpeg_encoder(names: &[&str], fs: u32, kbps: u32, out: &Path) -> Result<Child, String> {
    let n = names.len();
    quiet(&crate::external::ffmpeg_path()).args(["-y", "-v", "error", "-f", "s32le", "-ar", &fs.to_string(), "-ac", &n.to_string(), "-i", "-", "-af",
        &format!("pan={}|{}", core_layout(names).ok_or("This layout can't have a DTS core")?, (0..n).map(|i| format!("c{i}=c{i}")).collect::<Vec<_>>().join("|")),
        "-c:a", "dca", "-strict", "-2", "-b:a", &format!("{kbps}k"), "-f", "dts"]).arg(out)
        .stdin(Stdio::piped()).spawn().map_err(|e| format!("FFmpeg: {e}"))
}
/// Finishes a core frame's header: dialog normalization, and the ES mark for matrix surround.
pub fn finish_core(f: &mut [u8], dialnorm: i32, es: bool) {
    let mut put = |at: usize, n: usize, v: u32| for i in 0..n {
        let (p, m) = ((at + i) / 8, 0x80u8 >> ((at + i) % 8));
        if v >> (n - 1 - i) & 1 == 1 { f[p] |= m } else { f[p] &= !m }
    };
    let a = (31 + dialnorm).clamp(0, 30) as u32;
    put(89, 4, if a > 15 { 6 } else { 7 });
    put(100, 4, a & 15);
    if es { put(97, 1, 1); }
}
/// One frame of silent core matching a stream.
pub fn silent_core(m: &crate::container::Meta) -> Result<Vec<u8>, String> {
    if !ffmpeg() { return Err("This needs FFmpeg, which isn't installed".into()); }
    let silent: Vec<Vec<i32>> = vec![vec![0; 4]; m.channels().len()];
    let (names, _) = crate::encode::mix51(&m.channels(), &silent, m.layout, &crate::settings::Downmix::for_layout(m.layout));
    let tmp = temp("dts");
    let go = || {
        let mut c = ffmpeg_encoder(&names, m.fs, m.kbps, &tmp)?;
        std::io::Write::write_all(&mut c.stdin.take().unwrap(), &vec![0; names.len() * 4 * 512 * 6]).map_err(|e| e.to_string())?;
        c.wait().map_err(|e| e.to_string())?;
        let mut f = crate::container::Stream::open(&tmp)?.reader()?.frame(3)?;
        finish_core(&mut f, m.dialnorm, formats::is_matrix(m.layout));
        Ok(f)
    };
    let r = go();
    let _ = std::fs::remove_file(&tmp);
    r
}
/// Decodes any DTS file to a temporary file of raw 32-bit float samples.
pub fn ffmpeg_decode(input: &Path, core_only: bool) -> Result<PathBuf, String> {
    if !ffmpeg() { return Err("Playing this file needs FFmpeg, which isn't installed.".into()); }
    let out = temp("f32");
    let mut c = quiet(&crate::external::ffmpeg_path());
    c.args(["-y", "-v", "error"]);
    if core_only { c.args(["-core_only", "1"]); }
    let ok = c.arg("-i").arg(input)
        .args(["-vn", "-c:a", "pcm_f32le", "-f", "f32le"]).arg(&out).status().map_err(|e| e.to_string())?.success();
    if ok { Ok(out) } else { let _ = std::fs::remove_file(&out); Err(format!("FFmpeg couldn't decode {}", input.file_name().unwrap_or_default().to_string_lossy())) }
}
/// The first audio track of any file, as FFmpeg sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe { pub codec: String, pub profile: String, pub fs: u32, pub channels: usize, pub layout: String, pub kbps: u32 }
impl Probe {
    pub fn atmos(&self) -> bool { self.profile.contains("Atmos") }
    pub fn dolby(&self) -> bool { matches!(self.codec.as_str(), "truehd" | "eac3" | "ac3" | "mlp" | "ac4") }
    pub fn label(&self) -> String {
        let base = match self.codec.as_str() { "truehd" => "Dolby TrueHD", "eac3" => "Dolby Digital Plus", "ac3" => "Dolby Digital", "dts" => "DTS", c => c };
        if self.profile.is_empty() || self.profile == "unknown" { base.into() } else if self.dolby() || self.profile.starts_with("DTS") { self.profile.clone() } else { format!("{base} {}", self.profile) }
    }
    pub fn text(&self) -> String {
        format!("Format={}\nDolby Atmos={}\nSample Rate={}\nChannels={} ({})\nBit Rate={}\n{}", self.label(), if self.atmos() { "yes" } else { "no" }, self.fs, self.channels, self.layout,
            if self.kbps > 0 { format!("{} kbps", self.kbps) } else { "variable or not stated".into() },
            if self.atmos() { "\nThis program plays the regular channels of an Atmos stream. Its moving objects are not rendered.\n" } else { "" })
    }
}
pub fn ffprobe(input: &Path) -> Option<Probe> {
    let o = quiet(&ffprobe_path()).args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=codec_name,profile,sample_rate,channels,channel_layout,bit_rate", "-of", "default=nw=1"])
        .arg(input).stdout(Stdio::piped()).output().ok()?;
    let mut p = Probe::default();
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        let Some((k, v)) = l.trim().split_once('=') else { continue };
        match k { "codec_name" => p.codec = v.into(), "profile" => p.profile = v.into(), "sample_rate" => p.fs = v.parse().unwrap_or(0), "channels" => p.channels = v.parse().unwrap_or(0),
            "channel_layout" => p.layout = v.into(), "bit_rate" => p.kbps = v.parse::<u32>().unwrap_or(0) / 1000, _ => {} }
    }
    (p.fs > 0 && p.channels > 0).then_some(p)
}
/// Decodes a whole file just to see whether FFmpeg reports any errors.
pub fn ffmpeg_verify(input: &Path) -> Result<(), String> {
    let o = quiet(&crate::external::ffmpeg_path()).args(["-v", "error", "-i"]).arg(input).args(["-map", "0:a:0", "-f", "null", "-"]).stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    let e = String::from_utf8_lossy(&o.stderr);
    if o.status.success() && e.trim().is_empty() { Ok(()) } else { Err(e.lines().next().unwrap_or("it could not be decoded").to_string()) }
}
pub const VIDEO_SIZE: (usize, usize) = (480, 270);
pub const VIDEO_FPS: u32 = 12;
/// Starts sending small video frames (RGB) from `at` seconds.
pub fn ffmpeg_video(input: &Path, at: f64) -> Result<Child, String> {
    let (w, h) = VIDEO_SIZE;
    quiet(&crate::external::ffmpeg_path()).args(["-v", "error", "-ss", &format!("{at:.3}"), "-i"]).arg(input)
        .args(["-an", "-vf", &format!("fps={VIDEO_FPS},scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"),
            "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped()).spawn().map_err(|e| format!("Video needs FFmpeg: {e}"))
}

/// Where AAF automation comes from. Plug a real AAF library in here.
pub trait AafReader { fn tracks(&self, file: &Path) -> Result<Vec<String>, String>; }
/// Stand-in: checks that the file really is an AAF and offers eight generic tracks.
pub struct StubAaf;
impl AafReader for StubAaf {
    fn tracks(&self, file: &Path) -> Result<Vec<String>, String> {
        use std::io::Read;
        let mut h = [0u8; 8];
        std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut h)).map_err(|e| e.to_string())?;
        if h != [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] { return Err("This is not an AAF file".into()); }
        Ok((1..=8).map(|i| format!("Track {i}")).collect())
    }
}
