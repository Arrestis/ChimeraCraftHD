//! Making any audio or video file fit the encoder, through FFmpeg: other formats, sample rates, bit depths and
//! channel counts become one 24-bit mono WAV per channel. Originals are never touched.
use crate::audio::AudioInfo;
use crate::external::{ffmpeg, ffprobe, quiet, Probe};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const EXTENSIONS: [&str; 34] = ["wav", "aif", "aiff", "aifc", "flac", "mp3", "m4a", "aac", "alac", "ogg", "oga", "opus", "wma", "wv", "ape", "caf", "w64", "rf64", "au",
    "ac3", "eac3", "ec3", "thd", "dts", "dtshd", "mka", "mkv", "mp4", "m4v", "mov", "avi", "m2ts", "ts", "webm"];
pub fn can_open(p: &Path) -> bool { p.extension().is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x))) }

/// Converted files live here until the program closes.
pub fn cache() -> PathBuf { std::env::temp_dir().join(format!("hdsuite_import_{}", std::process::id())) }
pub fn clear_cache() { let _ = std::fs::remove_dir_all(cache()); }
fn fresh(stem: &str, tag: &str) -> Result<PathBuf, String> {
    static N: AtomicU32 = AtomicU32::new(0);
    std::fs::create_dir_all(cache()).map_err(|e| e.to_string())?;
    Ok(cache().join(format!("{stem}_{tag}_{}.wav", N.fetch_add(1, Relaxed))))
}
fn stem(p: &Path) -> String { p.file_stem().unwrap_or_default().to_string_lossy().to_string() }

/// What the channels of a file are.
pub fn channel_names(p: &Probe) -> Result<Vec<&'static str>, String> {
    if p.channels == 4 && p.layout == "4.0" { return Ok(vec!["L", "R", "C", "Cs"]); }
    crate::player::speaker_names(p.channels, &p.layout)
}
/// The row a channel belongs in. Close relatives share rows: Ls with Lss, S with Cs, L with Lt.
pub fn row_for(rows: &[&str], channel: &str) -> Option<usize> {
    let other = match channel { "Ls" => "Lss", "Rs" => "Rss", "Lss" => "Ls", "Rss" => "Rs", "Cs" => "S", "S" => "Cs", "L" => "Lt", "R" => "Rt", "Lt" => "L", "Rt" => "R", _ => "" };
    rows.iter().position(|r| *r == channel).or_else(|| rows.iter().position(|r| *r == other))
}

fn run(mut c: std::process::Command, name: &str) -> Result<(), String> {
    let o = c.stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    if o.status.success() { return Ok(()); }
    Err(format!("{name}: {}", String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("it couldn't be converted")))
}
fn rate(fs: u32) -> String { format!("aresample={fs}:filter_size=64:cutoff=0.96") }
const WAV: [&str; 5] = ["-c:a", "pcm_s24le", "-bitexact", "-f", "wav"];

/// Every channel of a file, or a single mono mix of them.
pub fn import(path: &Path, fs: u32, mono: bool) -> Result<Vec<(&'static str, AudioInfo)>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    if !ffmpeg() { return Err(format!("{name}: opening this kind of file needs FFmpeg, which isn't installed")); }
    let probe = ffprobe(path).ok_or(format!("{name}: no audio found in this file"))?;
    let names = channel_names(&probe).map_err(|e| format!("{name}: {e}"))?;
    let parts: Vec<(&'static str, String)> = if mono && names.len() > 1 {
        let g = 1.0 / names.len() as f64;
        vec![("C", (0..names.len()).map(|i| format!("{g:.4}*c{i}")).collect::<Vec<_>>().join("+"))]
    } else { names.iter().enumerate().map(|(i, n)| (*n, format!("c{i}"))).collect() };
    let mut c = quiet(&crate::external::ffmpeg_path());
    c.args(["-y", "-v", "error"]);
    // Dolby's built-in volume leveling would change the sound.
    if matches!(probe.codec.as_str(), "ac3" | "eac3") { c.args(["-drc_scale", "0"]); }
    c.arg("-i").arg(path);
    let mut out = vec![];
    for (n, mix) in parts {
        let f = fresh(&stem(path), n)?;
        c.args(["-map", "0:a:0", "-af", &format!("pan=mono|c0={mix},{}", rate(fs))]).args(WAV).arg(&f);
        out.push((n, f));
    }
    run(c, &name)?;
    out.into_iter().map(|(n, f)| Ok((n, AudioInfo::open(&f)?))).collect()
}

/// One channel of a file at another sample rate, as 24-bit.
pub fn convert(path: &Path, channel: usize, fs: u32, origin: Option<(u64, u32)>) -> Result<AudioInfo, String> {
    if !ffmpeg() { return Err("Converting files needs FFmpeg, which isn't installed".into()); }
    let f = fresh(&stem(path), &format!("{}k", fs / 1000))?;
    let mut c = quiet(&crate::external::ffmpeg_path());
    c.args(["-y", "-v", "error", "-i"]).arg(path).args(["-map", "0:a:0", "-af", &format!("pan=mono|c0=c{channel},{}", rate(fs))]).args(WAV).arg(&f);
    run(c, &path.file_name().unwrap_or_default().to_string_lossy())?;
    let mut i = AudioInfo::open(&f)?;
    // A Broadcast WAVE start time comes along.
    i.origin = origin.map(|(o, from)| (o as u128 * fs as u128 / from.max(1) as u128) as u64);
    Ok(i)
}

/// How to make a missing channel from the ones there are: what to mix, and what to do to it.
fn recipe(want: &str, have: &dyn Fn(&str) -> bool) -> Option<(Vec<(&'static str, f64)>, &'static str)> {
    let first = |list: &[&'static str]| list.iter().copied().find(|c| have(c));
    let (l, r) = (first(&["L", "Lt"]), first(&["R", "Rt"]));
    let (Some(l), Some(r)) = (l, r) else {
        // Nothing but a center, or one side: send it where it makes sense.
        let m = first(&["C", "L", "R", "Lt", "Rt"])?;
        return match want { "L" | "R" | "Lt" | "Rt" | "C" => Some((vec![(m, 0.7)], "")), "LFE" => Some((vec![(m, 0.5)], LOW)), _ => Some((vec![(m, 0.3)], "adelay=15:all=1")) };
    };
    let (ls, rs) = (first(&["Ls", "Lss"]), first(&["Rs", "Rss"]));
    Some(match want {
        "C" => (vec![(l, 0.5), (r, 0.5)], ""),
        "LFE" => (vec![(l, 0.35), (r, 0.35)], LOW),
        // The difference between left and right holds the sense of space.
        "Ls" | "Lss" => (vec![(l, 0.6), (r, -0.35)], "adelay=12:all=1,lowpass=f=9000"),
        "Rs" | "Rss" => (vec![(r, 0.6), (l, -0.35)], "adelay=12:all=1,lowpass=f=9000"),
        "Lsr" => if let Some(s) = ls { (vec![(s, 0.7)], "adelay=10:all=1") } else { (vec![(l, 0.45), (r, -0.3)], "adelay=20:all=1,lowpass=f=8000") },
        "Rsr" => if let Some(s) = rs { (vec![(s, 0.7)], "adelay=10:all=1") } else { (vec![(r, 0.45), (l, -0.3)], "adelay=20:all=1,lowpass=f=8000") },
        "Cs" | "S" => match (ls, rs) { (Some(a), Some(b)) => (vec![(a, 0.5), (b, 0.5)], ""), _ => (vec![(l, 0.5), (r, -0.4)], "adelay=18:all=1,lowpass=f=8000") },
        "Lw" => (vec![(l, 0.6)], "adelay=4:all=1"),
        "Rw" => (vec![(r, 0.6)], "adelay=4:all=1"),
        "Lh" | "Lhs" => (vec![(l, 0.4), (r, -0.1)], HIGH),
        "Rh" | "Rhs" => (vec![(r, 0.4), (l, -0.1)], HIGH),
        "Ch" | "Oh" => (vec![(l, 0.25), (r, 0.25)], HIGH),
        _ => return None,
    })
}
const LOW: &str = "lowpass=f=120,lowpass=f=120";
const HIGH: &str = "highpass=f=400,adelay=6:all=1";

/// Makes the missing channels of a layout. `have`: channel, file, and which channel of that file.
pub fn fill(rows: &[&'static str], have: &[(&'static str, PathBuf, usize)], fs: u32) -> Result<Vec<(&'static str, AudioInfo)>, String> {
    if !ffmpeg() { return Err("Filling in channels needs FFmpeg, which isn't installed".into()); }
    let mut out = vec![];
    for want in rows.iter().filter(|r| !have.iter().any(|h| h.0 == **r)) {
        let (mix, effect) = recipe(want, &|c| have.iter().any(|h| h.0 == c)).ok_or(format!("{want} can't be made from the loaded channels"))?;
        let mut c = quiet(&crate::external::ffmpeg_path());
        c.args(["-y", "-v", "error"]);
        let mut graph = String::new();
        for (k, (n, g)) in mix.iter().enumerate() {
            let h = have.iter().find(|h| h.0 == *n).unwrap();
            c.arg("-i").arg(&h.1);
            graph += &format!("[{k}:a]pan=mono|c0={g:.3}*c{},{}[a{k}];", h.2, rate(fs));
        }
        graph += &(0..mix.len()).map(|k| format!("[a{k}]")).collect::<String>();
        graph += &format!("amix=inputs={}:normalize=0", mix.len());
        if !effect.is_empty() { graph += &format!(",{effect}"); }
        let f = fresh("made", want)?;
        c.args(["-filter_complex", &graph]).args(WAV).arg(&f);
        run(c, want)?;
        out.push((*want, AudioInfo::open(&f)?));
    }
    Ok(out)
}
