//! Dolby Atmos: saving an Atmos master (DAMF), and turning it into Dolby Digital Plus with Atmos.
//!
//! The encoder is `joc.rs`, with FFmpeg for the ordinary 5.1 part. Its files are unsigned, so Dolby-certified
//! equipment plays them as ordinary surround.
use crate::encode::{plan, Control, Request, Source, FULL};
use crate::external::{self, quiet};
use crate::formats;
use crate::joc;
use crate::settings::{validate, Issue};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering::Relaxed;

/// Where a speaker sits in the room: left to right, back to front, floor to ceiling.
fn place(c: &str) -> [f32; 3] {
    match c {
        "L" => [-1.0, 1.0, 0.0], "R" => [1.0, 1.0, 0.0], "C" => [0.0, 1.0, 0.0],
        "Ls" => [-1.0, -0.5, 0.0], "Rs" => [1.0, -0.5, 0.0], "Lss" => [-1.0, 0.0, 0.0], "Rss" => [1.0, 0.0, 0.0],
        "Lsr" => [-1.0, -1.0, 0.0], "Rsr" => [1.0, -1.0, 0.0], "Cs" | "S" => [0.0, -1.0, 0.0], "Lw" => [-1.0, 0.5, 0.0], "Rw" => [1.0, 0.5, 0.0],
        "Lh" => [-1.0, 1.0, 1.0], "Rh" => [1.0, 1.0, 1.0], "Ch" => [0.0, 1.0, 1.0], "Lhs" => [-1.0, 0.0, 1.0], "Rhs" => [1.0, 0.0, 1.0],
        _ => [0.0, 0.0, 1.0],
    }
}
/// Why the loaded files can't become Atmos, if they can't.
pub fn problem(r: &Request) -> Option<String> {
    let s = &r.settings;
    if s.sel.fs != 48000 { return Some("Atmos needs 48000 Hz files".into()); }
    if formats::is_matrix(s.sel.layout) || s.sel.layout == 6 || s.sel.layout == 8 { return Some("Matrix and Lt/Rt layouts can't become Atmos. Choose a discrete layout.".into()); }
    let mine = |i: &Issue| ["inputs", "start", "from", "to", "ref"].contains(&i.field);
    validate(s, &r.inputs, &r.prefs).into_iter().find(mine).map(|i| i.text)
}
fn side(p: &Path, ext: &str) -> PathBuf { let mut o = p.as_os_str().to_owned(); o.push(ext); o.into() }
fn quoted(p: &Path) -> String { serde_json::to_string(&p.file_name().unwrap_or_default().to_string_lossy()).unwrap() }

/// Writes an Atmos master: `path` (a .atmos file) plus its audio and metadata files.
/// The LFE is the bed; every other channel is an object standing where its speaker would.
pub fn save_master(r: &Request, path: &Path, ctl: &Control) -> Result<(), String> {
    if let Some(p) = problem(r) { return Err(p); }
    let names = r.settings.channels();
    let (meta, first, _) = plan(r)?;
    let start = first + meta.lead as i64;
    let lfe = names.iter().position(|n| *n == "LFE");
    let objects: Vec<usize> = (0..names.len()).filter(|i| Some(*i) != lfe).collect();
    let (audio, events) = (side(path, ".audio"), side(path, ".metadata"));
    let io = |e: std::io::Error| format!("{}: {e}", path.display());

    let mut t = format!("version: 0.5.1\npresentations:\n  - type: home\n    simplified: false\n    metadata: {}\n    audio: {}\n    offset: 0.0\n    fps: {}\n    bedInstances:\n      - channels:\n          - channel: LFE\n            ID: 3\n    objects:\n",
        quoted(&events), quoted(&audio), r.settings.rate.label().split(' ').next().unwrap());
    for k in 0..objects.len() { t += &format!("      - ID: {}\n", 10 + k); }
    let mut e = "sampleRate: 48000\nevents:\n".to_string();
    for (k, c) in objects.iter().enumerate() {
        e += &format!("  - ID: {}\n    samplePos: 0\n    active: true\n    pos: {:?}\n    snap: false\n    elevation: true\n    zones: all\n    size: 0.0\n    importance: 1.0\n    gain: 0\n    rampLength: 0\n", 10 + k, place(names[*c]));
    }
    // The audio, as a CAF file of 24-bit samples.
    let n = objects.len() + 1;
    let mut f = BufWriter::new(std::fs::File::create(&audio).map_err(io)?);
    let mut h = b"caff\0\x01\0\0desc".to_vec();
    h.extend(32i64.to_be_bytes());
    h.extend(48000f64.to_be_bytes());
    h.extend(b"lpcm");
    for v in [0u32, 3 * n as u32, 1, n as u32, 24] { h.extend(v.to_be_bytes()); }
    h.extend(b"data");
    h.extend((4 + meta.samples as i64 * 3 * n as i64).to_be_bytes());
    h.extend([0; 4]);
    f.write_all(&h).map_err(io)?;
    let mut src = Source::new(r)?;
    let mut at = 0u64;
    while at < meta.samples {
        if ctl.cancel.load(Relaxed) { drop(f); let _ = std::fs::remove_file(&audio); return Err("Canceled".into()); }
        ctl.permille.store((at * 1000 / meta.samples) as u32, Relaxed);
        let len = (meta.samples - at).min(8192) as usize;
        let x = src.read(start + at as i64, len)?;
        let mut b = Vec::with_capacity(len * n * 3);
        for i in 0..len {
            b.extend(&lfe.map_or(0, |l| x[l][i]).to_be_bytes()[1..]);
            for c in &objects { b.extend(&x[*c][i].to_be_bytes()[1..]); }
        }
        f.write_all(&b).map_err(io)?;
        at += len as u64;
    }
    f.flush().map_err(io)?;
    std::fs::write(&events, e).map_err(io)?;
    std::fs::write(path, t).map_err(io)
}

/// Makes a Dolby Digital Plus file with Atmos.
pub fn encode(r: &Request, out: &Path, kbps: u32, ctl: &Control) -> Result<String, String> {
    if !external::ffmpeg() { return Err("Making Atmos needs FFmpeg, which isn't installed".into()); }
    if let Some(p) = problem(r) { return Err(p); }
    let names = r.settings.channels();
    let (meta, first, _) = plan(r)?;
    let start = first + meta.lead as i64;
    let objects: Vec<usize> = (0..names.len()).filter(|i| names[*i] != "LFE").collect();
    let places: Vec<[f32; 3]> = objects.iter().map(|c| place(names[*c])).collect();
    let shares: Vec<[f64; 5]> = objects.iter().map(|c| joc::to_five(names[*c])).collect();
    let lfe = names.iter().position(|n| *n == "LFE");
    // The ordinary 5.1 mix of some audio, full scale being 1.
    let five = |x: &[Vec<i32>], gain: f64| -> [Vec<f64>; 5] {
        std::array::from_fn(|k| (0..x[0].len()).map(|i| objects.iter().zip(&shares).map(|(c, s)| x[*c][i] as f64 * s[k]).sum::<f64>() * gain / FULL).collect())
    };
    let canceled = || if ctl.cancel.load(Relaxed) { Err("Canceled".to_string()) } else { Ok(()) };
    let step = |part: u64, done: u64, all: u64| ctl.permille.store((part * 1000 / 10 + done * 100 / all.max(1) * [2, 0, 3, 0, 0, 5][part as usize]) as u32, Relaxed);
    const BLOCK: u64 = 1 << 15;

    // 1: how loud the mix gets, so it can be turned down rather than clip. The objects are rebuilt at full level.
    let mut src = Source::new(r)?;
    let mut peak = 0f64;
    for at in (0..meta.samples).step_by(BLOCK as usize) {
        canceled()?;
        step(0, at, meta.samples);
        let x = src.read(start + at as i64, (meta.samples - at).min(BLOCK) as usize)?;
        peak = five(&x, 1.0).iter().flatten().fold(peak, |p, v| p.max(v.abs()));
    }
    let gain = if peak > 0.98 { 0.98 / peak } else { 1.0 };

    let (core, part) = (external::temp("eac3"), side(out, ".part"));
    let mut go = || -> Result<(), String> {
        // 2: everything mixed to 5.1 becomes the part ordinary players hear. It leaves room for the objects.
        let rate = kbps - if kbps > 448 { 128 } else { 64 };
        let mut enc = quiet(&external::ffmpeg_path()).args(["-y", "-v", "error", "-f", "f32le", "-ar", "48000", "-ac", "6", "-i", "-", "-c:a", "eac3", "-channel_coupling", "0", "-b:a", &format!("{rate}k"), "-f", "eac3"]).arg(&core)
            .stdin(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let mut feed = || -> Result<(), String> {
            let mut pipe = BufWriter::new(enc.stdin.take().unwrap());
            for at in (0..meta.samples).step_by(BLOCK as usize) {
                canceled()?;
                step(2, at, meta.samples);
                let x = src.read(start + at as i64, (meta.samples - at).min(BLOCK) as usize)?;
                let m = five(&x, gain);
                for i in 0..x[0].len() {
                    let low = lfe.map_or(0.0, |l| x[l][i] as f64 / FULL);
                    for v in [m[0][i], m[1][i], m[2][i], low, m[3][i], m[4][i]] { pipe.write_all(&(v as f32).to_le_bytes()).map_err(|e| format!("FFmpeg: {e}"))?; }
                }
            }
            pipe.flush().map_err(|e| format!("FFmpeg: {e}"))
        };
        let fed = feed();
        let done = enc.wait().is_ok_and(|s| s.success());
        fed?;
        if !done { return Err("FFmpeg couldn't encode the 5.1 mix".into()); }

        // 3: add the objects to every frame.
        let len = std::fs::metadata(&core).map_err(|e| e.to_string())?.len();
        let frames = len / (rate as u64 * 4);
        let mut input = std::io::BufReader::new(std::fs::File::open(&core).map_err(|e| e.to_string())?);
        let mut o = BufWriter::new(std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?);
        let mut f = vec![0u8; rate as usize * 4];
        for i in 0..frames {
            canceled()?;
            step(5, i, frames);
            input.read_exact(&mut f).map_err(|e| e.to_string())?;
            if f[..2] != [0x0B, 0x77] { return Err("FFmpeg made frames of an unexpected size".into()); }
            let (from, n) = joc::span(i);
            let x = src.read(start + from, n)?;
            let alone: Vec<Vec<f64>> = objects.iter().map(|c| x[*c].iter().map(|v| *v as f64 / FULL).collect()).collect();
            let (m, energy) = joc::analyze(&alone, &five(&x, gain));
            o.write_all(&joc::frame(&f, &places, &m, &energy, i, kbps as usize * 4)?).map_err(|e| e.to_string())?;
        }
        o.flush().map_err(|e| e.to_string())
    };
    let res = go();
    let _ = std::fs::remove_file(&core);
    if let Err(e) = res { let _ = std::fs::remove_file(&part); return Err(e); }
    std::fs::rename(&part, out).map_err(|e| e.to_string())?;
    match external::ffprobe(out) {
        Some(p) if p.atmos() => Ok(format!("{}\nDOLBY ATMOS\n    {} at {kbps} kbps\n    Layout {}\n    Objects: {} and the LFE\n    5.1 mix level: {:.1} dB\n    Unsigned: Dolby-certified receivers and TVs play it as ordinary surround.\n\nOUTPUT LOCATION\n    {}\n\nEncode completed successfully.\n",
            crate::container::BUILD, p.label(), formats::layout(r.settings.sel.layout).label, objects.len(), 20.0 * gain.log10(), out.display())),
        _ => Err("The file was written, but it isn't recognized as Atmos".into()),
    }
}
