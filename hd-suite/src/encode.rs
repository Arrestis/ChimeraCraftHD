//! Runs one encode: reads the input files, processes the channels, writes the stream and its log.
use crate::audio::PcmReader;
use crate::codec::{FrameCodec, ReferenceCodec};
use crate::container::{Meta, Stream, StreamWriter, BUILD};
use crate::external::{self, Engine};
use crate::formats::{self, *};
use crate::settings::*;
use crate::timecode as tc;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

pub const FULL: f64 = 8_388_607.0;

#[derive(Clone, Debug)]
pub struct Request { pub settings: EncoderSettings, pub inputs: Inputs, pub prefs: Prefs }
/// Shared with the window while a job runs.
#[derive(Default)]
pub struct Control { pub permille: AtomicU32, pub cancel: AtomicBool }
impl Control {
    fn step(&self, done: u64, all: u64) -> Result<(), String> {
        self.permille.store((done * 1000 / all.max(1)) as u32, Relaxed);
        if self.cancel.load(Relaxed) { Err("Canceled".into()) } else { Ok(()) }
    }
}

/// Applies channel processing. Holds the open input files.
pub struct Source { readers: Vec<(PcmReader, usize)>, s: EncoderSettings }
impl Source {
    pub fn new(r: &Request) -> Result<Source, String> {
        let readers = r.inputs.slots.iter().flatten().map(|x| Ok((PcmReader::open(&x.info)?, (x.side == Side::Right) as usize))).collect::<Result<_, String>>()?;
        Ok(Source { readers, s: r.settings.clone() })
    }
    /// The coded channels for a span of the input.
    pub fn read(&mut self, start: i64, n: usize) -> Result<Vec<Vec<i32>>, String> {
        let (s, names) = (&self.s, self.s.channels());
        let touched = s.rear3 || (is_matrix(s.sel.layout) && !s.premixed);
        if !touched { return self.readers.iter_mut().map(|(r, c)| r.read(*c, start, n)).collect(); }
        let mut m: HashMap<&str, Vec<f64>> = HashMap::new();
        for (k, name) in names.iter().enumerate() {
            let shift = s.phase && matches!(*name, "Ls" | "Rs");
            let (r, c) = &mut self.readers[k];
            let x = if shift {
                let x = r.read(*c, start - HALF, n + 2 * HALF as usize)?;
                phase45(&x, n, *name == "Ls")
            } else { r.read(*c, start, n)?.iter().map(|v| *v as f64).collect() };
            let g = if s.rear3 && matches!(*name, "Ls" | "Rs" | "Cs") { gain(-3.0) } else { 1.0 };
            m.insert(name, x.iter().map(|v| v * g).collect());
        }
        if is_matrix(s.sel.layout) && !s.premixed {
            let cs = m.remove("Cs").unwrap_or_else(|| vec![0.0; n]);
            for c in ["Ls", "Rs"] { for (a, b) in m.get_mut(c).unwrap().iter_mut().zip(&cs) { *a += b * gain(-3.0); } }
        }
        Ok(coded_channels(s.sel.layout).iter().map(|c| m[c].iter().map(|v| round24(*v)).collect()).collect())
    }
}
fn round24(v: f64) -> i32 { (v.round() as i64).clamp(-8_388_608, 8_388_607) as i32 }

const HALF: i64 = 63;
/// Turns the signal's phase by plus or minus 45 degrees (a Hilbert filter blended with a matching delay).
fn phase45(x: &[i32], n: usize, up: bool) -> Vec<f64> {
    let c = std::f64::consts::FRAC_1_SQRT_2;
    (0..n).map(|i| {
        let mid = i as i64 + HALF;
        let mut h = 0.0;
        let mut k = 1;
        while k <= HALF {
            let w = 0.54 + 0.46 * (std::f64::consts::PI * k as f64 / HALF as f64).cos();
            let t = 2.0 / (std::f64::consts::PI * k as f64) * w;
            h += t * (x[(mid - k) as usize] as f64 - x[(mid + k) as usize] as f64);
            k += 2;
        }
        c * x[mid as usize] as f64 + if up { c * h } else { -c * h }
    }).collect()
}

/// The 5.1 mix of a layout: names and unclipped audio. Layouts of 5.1 or less pass through.
pub fn mix51(names: &[&'static str], pcm: &[Vec<i32>], layout: u8, d: &Downmix) -> (Vec<&'static str>, Vec<Vec<f64>>) {
    let f = |v: &Vec<i32>| v.iter().map(|x| *x as f64).collect::<Vec<_>>();
    let extras = Downmix::extras(layout);
    if extras.is_empty() { return (names.to_vec(), pcm.iter().map(f).collect()); }
    let fixed;
    let d = if d.legacy_matrix && is_7x(layout) { fixed = Downmix::for_layout(layout); &fixed } else { d };
    let at = |n: &str| names.iter().position(|x| *x == n);
    let mut out = (vec![], vec![]);
    for (row, (name, alt)) in [("L", "L"), ("R", "R"), ("C", "C"), ("LFE", "LFE"), ("Ls", "Lss"), ("Rs", "Rss")].into_iter().enumerate() {
        let Some(i) = at(name).or_else(|| at(alt)) else { continue };
        let g = gain(d.to51[row][0]);
        let mut y: Vec<f64> = pcm[i].iter().map(|v| *v as f64 * g).collect();
        for (k, e) in extras.iter().enumerate() {
            let g = gain(d.to51[row][1 + k]) * if d.flip51[row][k] { -1.0 } else { 1.0 };
            if g != 0.0 { for (a, b) in y.iter_mut().zip(&pcm[at(e).unwrap()]) { *a += *b as f64 * g; } }
        }
        out.0.push(name);
        out.1.push(y);
    }
    out
}
/// The stereo mix of a 5.1 (or smaller) set.
pub fn mix20(names: &[&str], x: &[Vec<f64>], d: &Downmix) -> [Vec<f64>; 2] {
    let n = x.first().map_or(0, |c| c.len());
    let mut o = [vec![0.0; n], vec![0.0; n]];
    for (k, name) in names.iter().enumerate() {
        let g = match *name {
            "Lt" => [1.0, 0.0], "Rt" => [0.0, 1.0], "S" | "Cs" => [gain(-6.0); 2],
            _ => match ["L", "R", "C", "LFE", "Ls", "Rs"].iter().position(|c| c == name) {
                Some(r) => [0, 1].map(|s| gain(d.to20[r][s]) * if d.flip20[r][s] { -1.0 } else { 1.0 }),
                None => [gain(-6.0); 2],
            }
        };
        for s in 0..2 { if g[s] != 0.0 { for (a, b) in o[s].iter_mut().zip(&x[k]) { *a += b * g[s]; } } }
    }
    o
}

/// Finds runs of three or more full-scale samples in a row.
#[derive(Default)]
pub struct Saturation { run: HashMap<&'static str, u32>, pub hits: Vec<(&'static str, i64)> }
impl Saturation {
    pub fn feed(&mut self, names: &[&'static str], x: &[Vec<f64>], first: i64) {
        for (c, v) in names.iter().zip(x) {
            let run = self.run.entry(c).or_insert(0);
            for (i, s) in v.iter().enumerate() {
                if s.abs() >= FULL { *run += 1; if *run == 3 { self.hits.push((c, first + i as i64 - 2)); } } else { *run = 0; }
            }
        }
    }
    pub fn report(&self, m: &Meta) -> String {
        if self.hits.is_empty() { return "No saturation found.\n".into(); }
        let mut o = format!("WARNING: {} place(s) with 3 or more full-scale samples in a row:\n", self.hits.len());
        for (c, s) in self.hits.iter().take(200) { o += &format!("    {}  channel {c}\n", m.tc(*s)); }
        if self.hits.len() > 200 { o += &format!("    ... and {} more\n", self.hits.len() - 200); }
        o
    }
}

/// Where the encode starts in the input files, how many frames it has, and the stream's description.
pub fn plan(r: &Request) -> Result<(Meta, i64, u64), String> {
    let s = &r.settings;
    let t = times(s, &r.inputs).map_err(|i| i.text)?;
    let spf = s.sel.frame_samples();
    let legacy = r.prefs.legacy;
    let reference = if s.use_ref && !legacy { Some(tc::to_samples(&s.reference, s.rate, s.sel.fs)?) } else { None };
    let lead = reference.map_or(0, |x| (t.from - x).rem_euclid(spf as i64)) as u32;
    let samples = (t.to - t.from).max(0) as u64;
    if samples == 0 { return Err("There is no audio to encode".into()); }
    let remap = s.remap && s.can_remap();
    let mut downmix = s.downmix.clone();
    if remap { downmix.wide_preset(); }
    let m = Meta { dest: s.sel.dest, stype: s.sel.stype, layout: if remap { 31 } else { s.sel.layout }, fs: s.sel.fs,
        bits: r.inputs.active().next().map_or(24, |i| i.bits), kbps: s.sel.kbps, spf, dialnorm: s.dialnorm, rate: s.rate,
        start: if legacy { 0 } else { t.from }, samples, lead, reference,
        program_info: if matches!(s.sel.dest, BD | BD2) { s.program_info.clone() } else { String::new() },
        branches: if s.use_csv && s.sel.dest == BD { read_branches(Path::new(&s.csv), s.rate)? } else { vec![] },
        downmix: is_5x_up(s.sel.layout).then_some(downmix), legacy_matrix: s.downmix.legacy_matrix, engine: "reference".into(),
        premixed: s.premixed, secondary: (s.sel.dest == BD2).then(|| s.secondary.clone()), ..Meta::default() };
    Ok((m, t.from - t.start - lead as i64, (lead as u64 + samples).div_ceil(spf as u64)))
}

/// Encodes and returns the log text. The log is also written next to the stream.
pub fn run(r: &Request, ctl: &Control) -> Result<String, String> {
    let out = r.settings.output();
    let res = encode(r, ctl);
    let log = match &res { Ok(l) => l.clone(), Err(e) => format!("{}\nERROR: {e}\n", head_log(r)) };
    if ctl.cancel.load(Relaxed) { return Err("Canceled".into()); }
    std::fs::write(log_path(&out), &log).map_err(|e| format!("The log could not be saved: {e}"))?;
    res
}

fn encode(r: &Request, ctl: &Control) -> Result<String, String> {
    let s = &r.settings;
    let out = s.output();
    let (mut m, first, frames) = plan(r)?;
    let mut src = Source::new(r)?;
    let names = coded_channels(s.sel.layout);
    let core_wanted = matches!(m.stype, MA | HRA) && !Downmix::extras(m.layout).is_empty();
    let dm = m.downmix.clone().unwrap_or_default();
    // After a Wide remap the same audio carries the 7.1 rear-surround names.
    let names: Vec<&'static str> = if m.layout != s.sel.layout { coded_channels(m.layout) } else { names };
    let mut sat = Saturation::default();
    let spf = m.spf as usize;
    let engine = external::engine(&Selection { layout: m.layout, ..s.sel }, r.prefs.real_dts);
    if engine != Engine::Reference {
        let lossless = matches!(engine, Engine::Lossless { .. });
        m.engine = if lossless { "dts" } else { "ffmpeg" }.into();
        if engine == (Engine::Lossless { core: false }) { m.kbps = 0; }
        let want_core = engine != (Engine::Lossless { core: false });
        let tmp = external::temp("dts");
        let res = (|| {
            let mut cores: Option<Stream> = None;
            if want_core {
                let probe = vec![vec![0; 1]; names.len()];
                let core_names = mix51(&names, &probe, m.layout, &dm).0;
                let mut child = external::ffmpeg_encoder(&core_names, m.fs, m.kbps, &tmp)?;
                let mut pipe = child.stdin.take().unwrap();
                // Fed early by the core's delay, so that core and lossless audio line up.
                for i in 0..frames + 2 {
                    if let Err(e) = ctl.step(i / 2, frames + 2) { let _ = child.kill(); let _ = child.wait(); return Err(e); }
                    let x = src.read(first + i as i64 * spf as i64 + external::CORE_DELAY, spf)?;
                    let (_, y) = mix51(&names, &x, m.layout, &dm);
                    let mut b = Vec::with_capacity(spf * y.len() * 4);
                    for k in 0..spf { for c in &y { b.extend((round24(c[k]) << 8).to_le_bytes()); } }
                    pipe.write_all(&b).map_err(|e| format!("FFmpeg stopped: {e}"))?;
                }
                drop(pipe);
                if !child.wait().is_ok_and(|x| x.success()) { return Err("FFmpeg couldn't encode this audio".to_string()); }
                cores = Some(Stream::open(&tmp)?);
            }
            let mut rd = match &cores { Some(c) => Some(c.reader()?), None => None };
            let codec = crate::xll::XllCodec { names: names.clone(), fs: m.fs, bits: m.bits, dialnorm: m.dialnorm, core: want_core };
            let mut w = StreamWriter::create(&out, &m)?;
            for i in 0..frames {
                ctl.step(frames / 2 + i / 2, frames)?;
                let mut f = vec![];
                if let Some(r) = &mut rd {
                    f = r.frame(i as usize)?;
                    external::finish_core(&mut f, m.dialnorm, is_matrix(m.layout));
                }
                if lossless {
                    let x = src.read(first + i as i64 * spf as i64, spf)?;
                    if core_wanted { let (cn, cx) = mix51(&names, &x, m.layout, &dm); sat.feed(&cn, &cx, m.grid() + i as i64 * spf as i64); }
                    f.extend(codec.encode(&x, None));
                }
                w.push(&f)?;
            }
            w.finish(&m)
        })();
        let _ = std::fs::remove_file(&tmp);
        res?;
    } else {
        let codec = ReferenceCodec::new(m.frame_info(), spf);
        let mut w = StreamWriter::create(&out, &m)?;
        for i in 0..frames {
            ctl.step(i, frames)?;
            let at = first + i as i64 * spf as i64;
            let x = src.read(at, spf)?;
            let (cn, cx) = mix51(&names, &x, m.layout, &dm);
            if core_wanted { sat.feed(&cn, &cx, m.grid() + i as i64 * spf as i64); }
            let core: Vec<Vec<i32>> = if core_wanted { cx.iter().map(|c| c.iter().map(|v| round24(*v)).collect()).collect() } else { vec![] };
            w.push(&codec.encode(&x, if core_wanted { Some(&core) } else if matches!(m.stype, MA | HRA) { Some(&x) } else { None }))?;
        }
        ctl.step(frames, frames)?;
        w.finish(&m)?;
    }
    let mut log = head_log(r);
    log += "\nSATURATION\n";
    log += &if core_wanted { sat.report(&m) } else { "Not applicable.\n".into() };
    if r.prefs.auto_pbr && m.stype == MA && s.ext() == "dtshd" {
        log += "\nPBR\n";
        match crate::pbr::analyze(&Stream::open(&out)?) {
            Ok(p) => { p.save(&out.with_extension("dtspbr"))?; log += &p.text(); }
            Err(e) => log += &format!("{e}\n"),
        }
    }
    log += &format!("\nMD5\n    {}\n\nEncode completed successfully.\n", md5_file(&out)?);
    Ok(log)
}

/// Checks the 5.1 downmix without writing a stream.
pub fn saturation_check(r: &Request, ctl: &Control) -> Result<String, String> {
    let (m, first, frames) = plan(r)?;
    let mut src = Source::new(r)?;
    let names = coded_channels(m.layout);
    let dm = m.downmix.clone().unwrap_or_default();
    let spf = m.spf as usize;
    let mut sat = Saturation::default();
    for i in 0..frames {
        ctl.step(i, frames)?;
        let x = src.read(first + i as i64 * spf as i64, spf)?;
        let (n, y) = mix51(&names, &x, m.layout, &dm);
        sat.feed(&n, &y, m.grid() + i as i64 * spf as i64);
    }
    let out = r.settings.output();
    let log = format!("{BUILD}\nDOWNMIX SATURATION CHECK\n\n{}\nDownmix saturation check completed.\n", sat.report(&m));
    std::fs::write(out.with_file_name(format!("{}_saturation_log.txt", clean_name(&r.settings.name))), &log).map_err(|e| e.to_string())?;
    Ok(log)
}

pub fn md5_file(p: &Path) -> Result<String, String> {
    use md5::{Digest, Md5};
    use std::io::Read;
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = Md5::new();
    let mut b = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        h.update(&b[..n]);
    }
    Ok(h.finalize().iter().map(|x| format!("{x:02x}")).collect())
}

/// Frame-by-frame check of a stream. Returns the report and whether it passed.
pub fn verify(path: &Path, ctl: &Control) -> (String, bool) {
    let mut o = format!("----- Verify: {} -----\n", path.display());
    let s = match Stream::open(path) {
        Ok(s) => s,
        // Dolby files and other containers: a full test decode.
        Err(e) => return match external::ffprobe(path).filter(|p| p.dolby() || p.codec == "dts") {
            Some(p) => {
                o += &p.text();
                match external::ffmpeg_verify(path) { Ok(()) => (o + "Decoded from start to end with no errors.\nPASSED\n", true), Err(e) => (format!("{o}{e}\nFAILED\n"), false) }
            }
            None => (format!("{o}{e}\nFAILED\n"), false),
        },
    };
    o += &s.info();
    let mut ok = 0;
    let mut why = s.damage.clone();
    match s.reader() {
        Err(e) => why = Some(e),
        Ok(mut rd) => for i in 0..s.frames.len() {
            if i % 64 == 0 && ctl.step(i as u64, s.frames.len() as u64).is_err() { return (format!("{o}Canceled\n"), false); }
            match rd.frame(i).and_then(|f| { crate::codec::check(&f)?; if s.meta.engine == "dts" { crate::xll::check(&f) } else { Ok(()) } }) {
                Ok(()) => ok += 1,
                Err(e) => { o += &format!("Error in frame {i}: {e}\n"); why.get_or_insert(format!("frame {i}: {e}")); }
            }
        }
    }
    let m = &s.meta;
    let need = (m.lead as u64 + m.samples).div_ceil(m.spf as u64);
    if s.is_dtshd() && !s.foreign && (s.frames.len() as u64) < need && why.is_none() {
        why = Some(format!("{need} frames expected but only {} found", s.frames.len()));
    }
    o += &format!("{ok} out of {} frames verified successfully\n", s.frames.len());
    match why {
        None => { o += "Stream passes verification with no errors.\nPASSED\n"; (o, true) }
        Some(w) => { o += &format!("Stream fails verification: {w}\nFAILED\n"); (o, false) }
    }
}

fn head_log(r: &Request) -> String {
    let s = &r.settings;
    let yn = |b: bool| if b { "Yes" } else { "No" };
    let mut o = format!("{BUILD}\n\nAUDIO INPUT SETTINGS\n");
    let mut row = |k: &str, v: String| o += &format!("    {k:<26}{v}\n");
    row("Destination Format", dest_label(s.sel.dest).into());
    row("Stream Type", type_label(s.sel.stype).into());
    row("Channel Layout", formats::layout(s.sel.layout).label.into());
    row("Sample Rate", format!("{} Hz", s.sel.fs));
    row("Bit Rate", format!("{} kbps{}", s.sel.kbps, if s.sel.lossless() { " (core)" } else { "" }));
    row("Dialog Normalization", format!("{} dBFS", s.dialnorm));
    row("96/24 Core", yn(s.core9624).into());
    row("Rear Ch -3dB", yn(s.rear3).into());
    row("ES Phase Shift", yn(s.phase).into());
    row("ES Pre-Mixed", yn(s.premixed).into());
    row("Engine", external::engine_label(external::engine(&Selection { layout: if s.remap { 31 } else { s.sel.layout }, ..s.sel }, r.prefs.real_dts)).into());
    o += "\nINPUT FILES\n";
    for (c, x) in s.channels().iter().zip(&r.inputs.slots) {
        if let Some(x) = x { o += &format!("    {c:<5} {} [{}] {}-bit {} Hz {}\n", x.info.path.display(), x.side.label(), x.info.bits, x.info.fs, x.info.duration()); }
    }
    o += "\nBITSTREAM SETTINGS\n";
    if s.sel.dest == BD2 {
        let x = &s.secondary;
        let (a, b) = x.aaf_summary(s.sel.layout);
        o += &format!("    Primary attenuation {} dB, fade down {:.1} s, fade up {:.1} s ({a})\n    Panning: {b}\n", db_text(x.attenuation), x.fade_down, x.fade_up);
        if s.sel.layout == 1 { o += &format!("    Mono mapping L R C LFE Ls Rs: {}\n", x.map.map(db_text).join(" ")); }
    }
    if s.remap { o += "    7.1 Wide remap: on\n"; }
    if !s.program_info.is_empty() { o += &format!("    Program Info: {}\n", s.program_info); }
    if s.use_csv && s.sel.dest == BD {
        o += "\nBRANCH POINTS\n";
        match read_branches(Path::new(&s.csv), s.rate) { Ok(v) => for b in v { o += &format!("    {b}\n"); }, Err(e) => o += &format!("    {e}\n") }
    }
    o += "\nTIMECODE SETTINGS\n";
    if r.prefs.legacy { o += "    No timecode is embedded in this mode.\n"; }
    else if let Ok(t) = times(s, &r.inputs) {
        let f = |x| tc::from_samples(x, s.rate, s.sel.fs);
        o += &format!("    Frame rate {}\n    Start {}   End {}\n    Encoded {} to {}\n    Reference {}\n", s.rate.label(), f(t.start), f(t.end), f(t.from), f(t.to),
            if s.use_ref { s.reference.as_str() } else { "n/a" });
    }
    o += &format!("\nOUTPUT LOCATION\n    {}\n", s.output().display());
    if s.sel.downmix_active(r.prefs.legacy) {
        let mut d = s.downmix.clone();
        if s.remap { d.wide_preset(); }
        o += "\nDOWNMIX SETTINGS\n";
        if s.sel.downmix51_active() {
            o += &format!("    Use Legacy Matrix: {}\n    To 5.1 (own level, extra 1, extra 2):\n", yn(d.legacy_matrix));
            for (k, c) in ["L", "R", "C", "LFE", "Ls", "Rs"].iter().enumerate() {
                o += &format!("        {c:<4}{:>7}{:>7}{}{:>7}{}\n", db_text(d.to51[k][0]), db_text(d.to51[k][1]), if d.flip51[k][0] { "Ø" } else { " " }, db_text(d.to51[k][2]), if d.flip51[k][1] { "Ø" } else { " " });
            }
        }
        o += &format!("    Downmix to 2.0: {}   Embedded: {}\n", yn(d.enable20), yn(d.embed));
        if d.enable20 { for (k, c) in ["L", "R", "C", "LFE", "Ls", "Rs"].iter().enumerate() {
            o += &format!("        {c:<4}{:>7}{}{:>7}{}\n", db_text(d.to20[k][0]), if d.flip20[k][0] { "Ø" } else { " " }, db_text(d.to20[k][1]), if d.flip20[k][1] { "Ø" } else { " " });
        } }
    }
    o
}
