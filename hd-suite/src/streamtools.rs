//! Edits on finished streams. Every cut falls between stream frames; nothing is re-encoded except
//! the silence that Add Silence creates.
use crate::container::{Meta, Stream, StreamWriter};
use crate::encode::mix51;
use crate::formats::{self, MA};
use crate::settings::Downmix;
use crate::timecode::{self as tc, FrameRate};
use std::ops::Range;
use std::path::Path;

pub fn editable(s: &Stream) -> Result<(), String> {
    let n = s.name();
    if !s.is_dtshd() { return Err(format!("{n}: only .dtshd streams can be edited. DVD (.cpt) and music disc (.wav) files can't.")); }
    if s.foreign { return Err(format!("{n}: this stream was made by another encoder. It can be inspected and played here, but not edited.")); }
    if s.meta.smoothed { return Err(format!("{n}: peak bit rate smoothing has been done on this file. No further editing is possible.")); }
    if let Some(d) = &s.damage { return Err(format!("{n}: this file is damaged ({d})")); }
    Ok(())
}
pub fn compatible(a: &Stream, b: &Stream) -> Result<(), String> {
    editable(a)?;
    editable(b)?;
    let (x, y) = (&a.meta, &b.meta);
    let mut d = vec![];
    if x.stype != y.stype { d.push("stream type"); }
    if x.dest != y.dest { d.push("destination format"); }
    if x.layout != y.layout { d.push("channel layout"); }
    if x.fs != y.fs { d.push("sample rate"); }
    if x.bits != y.bits { d.push("bit depth"); }
    if x.kbps != y.kbps { d.push("bit rate"); }
    if x.rate != y.rate { d.push("frame rate"); }
    if x.dialnorm != y.dialnorm { d.push("dialog normalization"); }
    if x.engine != y.engine { d.push("encoding engine"); }
    if d.is_empty() { Ok(()) } else { Err(format!("Files are not compatible: different {}", d.join(", "))) }
}

enum Part<'a> { Frames(&'a Stream, Range<usize>), Made(Vec<u8>, usize) }
fn write(out: &Path, m: &Meta, parts: Vec<Part>) -> Result<(), String> {
    if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("dtshd")) { return Err("The output file must be a .dtshd file".into()); }
    let mut w = StreamWriter::create(out, m)?;
    for p in parts {
        match p {
            Part::Frames(s, r) => { let mut rd = s.reader()?; for i in r { w.push(&rd.frame(i)?)?; } }
            Part::Made(f, n) => for _ in 0..n { w.push(&f)?; },
        }
    }
    w.finish(m)
}
fn nearest(m: &Meta, sample: i64) -> i64 { (2 * (sample - m.grid()) + m.spf as i64).div_euclid(2 * m.spf as i64) }
/// Frames that make up at least one second.
fn one_second(m: &Meta) -> i64 { m.fs.div_ceil(m.spf) as i64 }
/// Timecode text on a stream, in samples.
pub fn at(m: &Meta, text: &str) -> Result<i64, String> { tc::to_samples(text, m.rate, m.fs) }

fn same_frames(a: &Stream, b: &Stream, shift: i64, r: Range<i64>) -> Result<(), String> {
    let (mut x, mut y) = (a.reader()?, b.reader()?);
    for i in r {
        let (f, g) = (x.frame(i as usize)?, y.frame((i - shift) as usize)?);
        // Only the lossless audio has to match; the two cores were encoded separately.
        let same = if a.meta.engine == "dts" { crate::xll::lossless_part(&f) == crate::xll::lossless_part(&g) } else { f == g };
        if !same {
            return Err(format!("Overlapping audio must be identical. It differs at {}.", a.meta.tc(a.meta.grid() + i * a.meta.spf as i64)));
        }
    }
    Ok(())
}
/// Frame offset of B on A's frame grid.
fn aligned(a: &Stream, b: &Stream) -> Result<i64, String> {
    compatible(a, b)?;
    let r = |m: &Meta| m.reference.unwrap_or(m.start);
    if r(&a.meta) != r(&b.meta) {
        return Err(format!("The reference timecodes don't match ({} and {}). Encode both with the same Reference TC.", a.meta.tc(r(&a.meta)), b.meta.tc(r(&b.meta))));
    }
    let d = b.meta.grid() - a.meta.grid();
    if d % a.meta.spf as i64 != 0 { return Err("The two streams' frames don't line up. Encode both with the same Reference TC.".into()); }
    Ok(d / a.meta.spf as i64)
}
const SHORT: &str = "Overlapping region too short: at least 1 second of identical audio is needed before and after the join point";

/// B follows A from `time` on.
pub fn join(a: &Stream, b: &Stream, time: i64, out: &Path) -> Result<String, String> {
    let shift = aligned(a, b)?;
    let (na, nb) = (a.frames.len() as i64, b.frames.len() as i64);
    let k = nearest(&a.meta, time);
    if k <= 0 || k > na || k < shift || k >= shift + nb { return Err("No common timecode for the join: both streams must hold audio at the join time".into()); }
    let (from, to) = (shift.max(0), na.min(shift + nb));
    if a.meta.stype == MA || to > from {
        // The outermost frames may be padded, so they don't count as overlap.
        let lo = from + (b.meta.lead > 0 && from == shift) as i64;
        let hi = to - (tail(a) > 0 && to == na) as i64 - (tail(b) > 0 && to == shift + nb) as i64;
        let need = one_second(&a.meta);
        if k - lo < need || hi - k < need { return Err(SHORT.into()); }
        same_frames(a, b, shift, lo..hi)?;
    }
    let mut m = a.meta.clone();
    m.samples = (b.meta.end() - m.start) as u64;
    write(out, &m, vec![Part::Frames(a, 0..k as usize), Part::Frames(b, (k - shift) as usize..nb as usize)])?;
    Ok(format!("Joined at {}. New end: {}.", m.tc(m.grid() + k * m.spf as i64), m.tc_end()))
}
/// Hidden samples after the audio in the last frame.
fn tail(s: &Stream) -> i64 { s.frames.len() as i64 * s.meta.spf as i64 - s.meta.lead as i64 - s.meta.samples as i64 }

/// Punches B into A between two times.
pub fn replace(a: &Stream, b: &Stream, from: i64, to: i64, out: &Path) -> Result<String, String> {
    let shift = aligned(a, b)?;
    let (na, nb) = (a.frames.len() as i64, b.frames.len() as i64);
    let (i, o) = (nearest(&a.meta, from), nearest(&a.meta, to));
    if i >= o { return Err("The replace start must be earlier than its end".into()); }
    let need = one_second(&a.meta);
    if i - need < 0.max(shift) || o + need > na.min(shift + nb) { return Err(SHORT.into()); }
    same_frames(a, b, shift, i - need..i)?;
    same_frames(a, b, shift, o..o + need)?;
    write(out, &a.meta, vec![Part::Frames(a, 0..i as usize), Part::Frames(b, (i - shift) as usize..(o - shift) as usize), Part::Frames(a, o as usize..na as usize)])?;
    let t = |k: i64| a.meta.tc(a.meta.grid() + k * a.meta.spf as i64);
    Ok(format!("Replaced {} to {}.", t(i), t(o)))
}

/// Puts 2 to 8 streams (or parts of them) one after another.
pub fn append(list: &[(Stream, i64, i64)], out: &Path) -> Result<String, String> {
    if !(2..=8).contains(&list.len()) { return Err("Append needs 2 to 8 streams".into()); }
    for (s, ..) in &list[1..] { compatible(&list[0].0, s)?; }
    let mut parts = vec![];
    let mut m = list[0].0.meta.clone();
    let mut total = 0i64;
    for (n, (s, from, to)) in list.iter().enumerate() {
        let x = &s.meta;
        let all = s.frames.len() as i64;
        let k0 = if *from <= x.start { 0 } else { nearest(x, *from) };
        let k1 = if *to >= x.end() { all } else { nearest(x, *to) }.min(all);
        if k0 >= k1 { return Err(format!("{}: Edit Start must be earlier than Edit End", s.name())); }
        if n == 0 && k0 > 0 { m.start = x.grid() + k0 * x.spf as i64; m.lead = 0; }
        total += (k1 - k0) * x.spf as i64;
        if n == list.len() - 1 && k1 == all { total -= tail(s); }
        parts.push(Part::Frames(s, k0 as usize..k1 as usize));
    }
    m.samples = (total - m.lead as i64) as u64;
    write(out, &m, parts)?;
    Ok(format!("{} streams appended. New end: {}. Because frames are kept whole, the later streams may sit slightly off their timecode.", list.len(), m.tc_end()))
}

pub fn trim(s: &Stream, from: i64, to: i64, out: &Path) -> Result<String, String> {
    editable(s)?;
    let x = &s.meta;
    // One picture frame of slack, since the end may not land on a timecode.
    let slack = tc::frames_to_samples(1, x.rate, x.fs);
    if from < x.start || from >= x.end() || to > x.end() + slack { return Err("Timecode is out of the stream's range".into()); }
    if from >= to { return Err("Trim Start must be earlier than Trim End".into()); }
    let spf = x.spf as i64;
    let to = to.min(x.end());
    let k0 = (from - x.grid()) / spf;
    let k1 = ((to - x.grid()) + spf - 1) / spf;
    let m = Meta { start: from, samples: (to - from) as u64, lead: (from - x.grid() - k0 * spf) as u32, ..x.clone() };
    write(out, &m, vec![Part::Frames(s, k0 as usize..(k1 as usize).min(s.frames.len()))])?;
    Ok(format!("Trimmed to {} - {} ({} frames kept).", m.tc_start(), m.tc_end(), k1 - k0))
}

pub fn split(s: &Stream, time: i64, out1: &Path, out2: &Path) -> Result<String, String> {
    editable(s)?;
    if out1 == out2 { return Err("The two output files must have different names".into()); }
    if out1 == s.path || out2 == s.path { return Err("Please choose output names different from the input file".into()); }
    let x = &s.meta;
    let k = nearest(x, time);
    let n = s.frames.len() as i64;
    if time <= x.start || time >= x.end() || k < 1 || k >= n { return Err("Split At must be inside the stream".into()); }
    let cut = x.grid() + k * x.spf as i64;
    let a = Meta { samples: (cut - x.start) as u64, ..x.clone() };
    let b = Meta { start: cut, samples: (x.end() - cut) as u64, lead: 0, ..x.clone() };
    write(out1, &a, vec![Part::Frames(s, 0..k as usize)])?;
    write(out2, &b, vec![Part::Frames(s, k as usize..n as usize)])?;
    let warn = if x.stype == MA { " A lossless stream split this way has no overlap, so the halves can't be re-joined with Join; use Append." } else { "" };
    Ok(format!("Split at {} (nearest frame).{warn}", x.tc(cut)))
}

pub fn restripe(s: &Stream, start: &str, rate: FrameRate, out: &Path) -> Result<String, String> {
    editable(s)?;
    let x = &s.meta;
    let new = tc::to_samples(start, rate, x.fs)?;
    let reference = x.reference.map(|r| {
        let moved = (r + new - x.start).max(0);
        tc::frames_to_samples(tc::samples_to_frames(moved, rate, x.fs), rate, x.fs)
    });
    let m = Meta { start: new, rate, reference, restriped: true, ..x.clone() };
    write(out, &m, vec![Part::Frames(s, 0..s.frames.len())])?;
    Ok(format!("New timecode {} to {}. Caution: sync to the old timecode is lost, and Join can't keep sync with a restriped stream.", m.tc_start(), m.tc_end()))
}

fn encode_one(m: &Meta, pcm: &[Vec<i32>]) -> Vec<u8> {
    let (_, c) = mix51(&m.channels(), pcm, m.layout, &m.downmix.clone().unwrap_or_else(|| Downmix::for_layout(m.layout)));
    let core: Vec<Vec<i32>> = c.iter().map(|c| c.iter().map(|v| v.round().clamp(-8_388_608.0, 8_388_607.0) as i32).collect()).collect();
    m.codec().map(|x| x.encode(pcm, Some(&core))).unwrap_or_default()
}
/// Silence of `a` before and `b` after (timecode durations), with an optional new start.
pub fn add_silence(s: &Stream, a: &str, b: &str, new_start: Option<&str>, out: &Path) -> Result<String, String> {
    editable(s)?;
    let x = &s.meta;
    if x.dest == formats::BD2 || x.stype == formats::EXPRESS { return Err("Silence can be added to primary audio streams only".into()); }
    let Some(codec) = x.codec() else { return Err("Silence can't be added to lossy DTS core streams".into()) };
    let dur = |t: &str| tc::parse(&t.replace(';', ":"), match x.rate { FrameRate::F2997D => FrameRate::F2997, FrameRate::F30D => FrameRate::F30, r => r })
        .map(|f| tc::frames_to_samples(f, x.rate, x.fs));
    let (la, lb) = (dur(a)?, dur(b)?);
    if la == 0 && lb == 0 { return Err("Please enter how much silence to add".into()); }
    let (spf, n) = (x.spf as i64, s.frames.len());
    let start = match new_start { Some(t) => at(x, t)?, None => x.start - la };
    if start < 0 { return Err("There isn't room before 00:00:00:00 for that much silence. Turn on New TC Start and set one.".into()); }
    let quiet = if x.engine == "dts" && x.kbps > 0 { crate::external::silent_core(x)? } else { vec![] };
    let encode_one = |m: &Meta, pcm: &[Vec<i32>]| { let mut f = quiet.clone(); f.extend(encode_one(m, pcm)); f };
    let silent = encode_one(x, &vec![vec![0; x.spf as usize]; x.channels().len()]);
    let mut rd = s.reader()?;
    // Hidden audio at the edges would become audible, so it's silenced.
    let mut clean = |i: usize, r: Range<usize>| -> Result<Vec<u8>, String> {
        let mut p = codec.decode(&rd.frame(i)?, false)?;
        for c in &mut p { c[r.clone()].fill(0); }
        Ok(encode_one(x, &p))
    };
    let lead = x.lead as i64;
    let before = ((la - lead).max(0) + spf - 1) / spf;
    let hidden = tail(s).clamp(0, spf - 1);
    let after = ((lb - hidden).max(0) + spf - 1) / spf;
    let (fix_a, fix_b) = (la > 0 && lead > 0, lb > 0 && hidden > 0);
    let mut parts = vec![Part::Made(silent.clone(), before as usize)];
    let (mut lo, mut hi) = (0, n);
    if fix_a { parts.push(Part::Made(clean(0, 0..lead as usize)?, 1)); lo = 1; }
    let end = if fix_b && (n > 1 || !fix_a) { hi = n - 1; Some(clean(n - 1, (spf - hidden) as usize..spf as usize)?) } else { None };
    parts.push(Part::Frames(s, lo..hi.max(lo)));
    if let Some(f) = end { parts.push(Part::Made(f, 1)); }
    parts.push(Part::Made(silent, after as usize));
    let m = Meta { start, samples: x.samples + (la + lb) as u64, lead: if la > 0 { (before * spf + lead - la) as u32 } else { x.lead }, ..x.clone() };
    write(out, &m, parts)?;
    Ok(format!("Silence added. New timecode {} to {}.", m.tc_start(), m.tc_end()))
}
/// What the new end would be, for the New TC End field.
pub fn silence_end(x: &Meta, a: &str, b: &str, new_start: Option<&str>) -> Option<String> {
    let d = |t: &str| at(x, t).ok();
    let start = match new_start { Some(t) => d(t)?, None => x.start - d(a)? };
    Some(x.tc(start + d(a)? + d(b)? + x.samples as i64))
}
