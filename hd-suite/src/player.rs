//! StreamPlayer engine: decodes on the fly, applies the monitoring modes, and feeds the sound card.
use crate::codec::FrameCodec;
use crate::container::{FrameReader, Meta, Stream};
use crate::encode::{mix20, mix51, FULL};
use crate::external;
use crate::formats;
use crate::settings::{gain, Downmix};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Stop, Play, Rewind, Forward }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DownmixMonitor { Off, To51, To20 }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LegacyMonitor { Off, Core, Es, X9624 }

enum Audio { Frames { rd: FrameReader, codec: Box<dyn FrameCodec + Send>, cache: Option<(usize, bool, Vec<Vec<i32>>)>, count: usize }, Pcm { file: std::fs::File, path: PathBuf } }
impl Drop for Audio { fn drop(&mut self) { if let Audio::Pcm { path, .. } = self { let _ = std::fs::remove_file(path); } } }

/// One opened stream.
pub struct Track { pub path: PathBuf, pub meta: Meta, pub info: String, pub foreign: bool, pub kind: String, pub names: Vec<&'static str>, audio: Audio }

impl Track {
    pub fn open(path: &Path) -> Result<Track, String> {
        let s = match Stream::open(path) { Ok(s) => s, Err(e) => return Self::other(path, e) };
        let mut meta = s.meta.clone();
        let info = s.info();
        let kind = formats::type_label(meta.stype).to_string();
        if let (false, Some(codec)) = (s.foreign, meta.codec()) {
            let audio = Audio::Frames { rd: s.reader()?, codec, cache: None, count: s.frames.len() };
            return Ok(Track { path: path.into(), names: meta.channels(), meta, info, foreign: false, kind, audio });
        }
        // Real DTS: decoded by FFmpeg to a temporary file.
        let mut src = path.to_path_buf();
        if !s.foreign {
            src = external::temp("dts");
            let mut rd = s.reader()?;
            let mut f = std::io::BufWriter::new(std::fs::File::create(&src).map_err(|e| e.to_string())?);
            for i in 0..s.frames.len() { std::io::Write::write_all(&mut f, &rd.frame(i)?).map_err(|e| e.to_string())?; }
        }
        let out = external::ffmpeg_decode(&src, false);
        let shape = external::ffprobe(&src);
        if src != path { let _ = std::fs::remove_file(&src); }
        let out = out?;
        let probe = shape.ok_or("FFmpeg couldn't read this file")?;
        let (fs, n) = (probe.fs, probe.channels);
        let names = speaker_names(n, &probe.layout)?;
        let file = std::fs::File::open(&out).map_err(|e| e.to_string())?;
        let len = file.metadata().map_or(0, |m| m.len()) / (4 * n as u64);
        meta.fs = fs;
        meta.samples = if s.foreign { len } else { meta.samples.min(len) };
        if n == 8 { meta.layout = 31; }
        Ok(Track { path: path.into(), meta, info, foreign: s.foreign, kind: if s.foreign { probe.label() } else { kind }, names, audio: Audio::Pcm { file, path: out } })
    }
    /// Anything else FFmpeg can play: Dolby TrueHD, Dolby Digital Plus and Atmos, or DTS inside a video file.
    fn other(path: &Path, why: String) -> Result<Track, String> {
        if !external::ffmpeg() { return Err(why); }
        let p = external::ffprobe(path).ok_or(why)?;
        let names = speaker_names(p.channels, &p.layout)?;
        let out = external::ffmpeg_decode(path, false)?;
        let file = std::fs::File::open(&out).map_err(|e| e.to_string())?;
        let samples = file.metadata().map_or(0, |m| m.len()) / (4 * p.channels as u64);
        // 7.1 sound counts as a 7.1 layout, so the downmix and listening choices work.
        let layout = if p.channels == 8 { 31 } else if p.channels == 6 { 19 } else { 7 };
        let meta = Meta { engine: "other".into(), fs: p.fs, samples, kbps: p.kbps, layout, stype: 0, ..Meta::default() };
        Ok(Track { path: path.into(), meta, info: format!("File: {}\n{}", path.display(), p.text()), foreign: true, kind: p.label(), names, audio: Audio::Pcm { file, path: out } })
    }
    /// Audio from `pos` (0 = the first audible sample), full scale = 8388607.
    fn read(&mut self, pos: i64, n: usize, core: bool) -> Vec<Vec<i32>> {
        let nch = self.names.len();
        let total = self.meta.samples as i64;
        match &mut self.audio {
            Audio::Frames { rd, codec, cache, count } => {
                let spf = self.meta.spf as i64;
                let mut out: Vec<Vec<i32>> = vec![];
                for i in 0..n as i64 {
                    let p = pos + i;
                    let abs = p + self.meta.lead as i64;
                    let k = abs.div_euclid(spf);
                    let live = p >= 0 && p < total && k < *count as i64;
                    if live && cache.as_ref().is_none_or(|c| (c.0, c.1) != (k as usize, core)) {
                        *cache = rd.frame(k as usize).and_then(|f| codec.decode(&f, core)).ok().map(|x| (k as usize, core, x));
                    }
                    let frame = cache.as_ref().map(|c| &c.2);
                    if out.is_empty() { out = vec![Vec::with_capacity(n); frame.map_or(nch, |f| f.len())]; }
                    for (c, o) in out.iter_mut().enumerate() {
                        o.push(if live { frame.and_then(|f| f.get(c)).and_then(|c| c.get(abs.rem_euclid(spf) as usize)).copied().unwrap_or(0) } else { 0 });
                    }
                }
                out
            }
            Audio::Pcm { file, .. } => {
                let mut out = vec![vec![0; n]; nch];
                let (a, b) = (pos.max(0), (pos + n as i64).min(total));
                if b > a {
                    let mut buf = vec![0u8; (b - a) as usize * nch * 4];
                    if file.seek(SeekFrom::Start(a as u64 * nch as u64 * 4)).and_then(|_| file.read_exact(&mut buf)).is_ok() {
                        for (i, v) in buf.chunks_exact(4).enumerate() {
                            out[i % nch][(a - pos) as usize + i / nch] = (f32::from_le_bytes(v.try_into().unwrap()) as f64 * FULL) as i32;
                        }
                    }
                }
                out
            }
        }
    }
    fn downmix(&self) -> Downmix { self.meta.downmix.clone().unwrap_or_else(|| Downmix::for_layout(self.meta.layout)) }
}

pub fn speaker_names(n: usize, layout: &str) -> Result<Vec<&'static str>, String> {
    Ok(match n {
        1 => vec!["C"], 2 => vec!["L", "R"], 3 if layout.contains("2.1") => vec!["L", "R", "LFE"], 3 => vec!["L", "R", "C"], 4 => vec!["L", "R", "Ls", "Rs"],
        5 => vec!["L", "R", "C", "Ls", "Rs"], 6 => vec!["L", "R", "C", "LFE", "Ls", "Rs"], 7 => vec!["L", "R", "C", "LFE", "Cs", "Ls", "Rs"],
        8 => vec!["L", "R", "C", "LFE", "Lsr", "Rsr", "Lss", "Rss"],
        _ => return Err(format!("{n} channels are not supported")),
    })
}

#[derive(Clone)]
pub struct Monitor { pub downmix: DownmixMonitor, pub legacy: LegacyMonitor, pub listen: Option<u8> }
impl Default for Monitor { fn default() -> Self { Monitor { downmix: DownmixMonitor::Off, legacy: LegacyMonitor::Off, listen: None } } }

/// A span of primary audio after legacy, downmix and listening-setup processing.
pub fn monitored(t: &mut Track, mon: &Monitor, pos: i64, n: usize) -> (Vec<&'static str>, Vec<Vec<f64>>) {
    let core_mode = mon.legacy != LegacyMonitor::Off;
    let extras = Downmix::extras(t.meta.layout);
    let dm = t.downmix();
    let five = |names: &[&'static str]| names.iter().copied().filter(|c| !extras.contains(c)).map(|c| match c { "Lss" => "Ls", "Rss" => "Rs", o => o }).collect::<Vec<_>>();
    let has_core = t.meta.engine == "reference" && t.meta.stype != formats::EXPRESS && t.meta.kbps > 0;
    let x = t.read(pos, n, core_mode && has_core);
    let mut names = t.names.clone();
    let mut y: Vec<Vec<f64>>;
    if x.len() < names.len() {
        // The core of a larger stream is already its 5.1 mix.
        names = five(&names);
        y = x.iter().map(|c| c.iter().map(|v| *v as f64).collect()).collect();
        y.truncate(names.len());
    } else if mon.downmix != DownmixMonitor::Off || (core_mode && mon.legacy != LegacyMonitor::Es) {
        (names, y) = mix51(&names, &x, t.meta.layout, &dm);
    } else {
        y = x.iter().map(|c| c.iter().map(|v| *v as f64).collect()).collect();
    }
    if mon.downmix == DownmixMonitor::To20 && y.len() > 2 {
        let [l, r] = mix20(&names, &y, &dm);
        return (vec!["L", "R"], vec![l, r]);
    }
    if let Some(l) = mon.listen {
        let to = formats::layout(l).ch;
        if names.len() == 8 && to.len() == 8 { names = to.to_vec(); }
    }
    (names, y)
}

pub struct Shared {
    pub pos: i64, pub mode: Mode, pub monitor: Monitor,
    pub primary: Option<Track>, pub secondary: Option<Track>,
    /// Channel names and levels (0..1) for the meters.
    pub levels: Vec<(&'static str, f32)>,
    pub status: String, pub loading: bool,
}
struct Ring { q: VecDeque<f32> }

pub struct Player {
    pub shared: Arc<Mutex<Shared>>, ring: Arc<Mutex<Ring>>, quit: Arc<AtomicBool>,
    _out: Option<cpal::Stream>, pub device: String,
}

impl Player {
    pub fn new() -> Player {
        let shared = Arc::new(Mutex::new(Shared { pos: 0, mode: Mode::Stop, monitor: Monitor::default(), primary: None, secondary: None, levels: vec![], status: String::new(), loading: false }));
        let ring = Arc::new(Mutex::new(Ring { q: VecDeque::new() }));
        let quit = Arc::new(AtomicBool::new(false));
        let (out, device, rate, ch) = match open_device(ring.clone()) { Some((s, n, r, c)) => (Some(s), n, r, c), None => (None, "No sound device".into(), 48000, 0) };
        {
            let (s, r, q) = (shared.clone(), ring.clone(), quit.clone());
            std::thread::spawn(move || feed(s, r, q, rate, ch));
        }
        Player { shared, ring, quit, _out: out, device }
    }
    pub fn load(&self, path: PathBuf, secondary: bool) {
        let sh = self.shared.clone();
        {
            let mut s = sh.lock().unwrap();
            s.loading = true;
            s.status = format!("Opening {}...", path.file_name().unwrap_or_default().to_string_lossy());
            s.mode = Mode::Stop;
        }
        std::thread::spawn(move || {
            let t = Track::open(&path);
            let mut s = sh.lock().unwrap();
            s.loading = false;
            match t {
                Ok(t) => {
                    s.status = t.meta.badge();
                    if secondary { s.secondary = Some(t) } else {
                        s.levels = t.names.iter().map(|n| (*n, 0.0)).collect();
                        s.monitor.listen = None;
                        s.primary = Some(t);
                        s.pos = 0;
                    }
                }
                Err(e) => s.status = e,
            }
        });
    }
    /// Directions change through Stop, like a tape deck.
    pub fn set(&self, m: Mode) {
        let mut s = self.shared.lock().unwrap();
        if s.primary.is_none() || (m != Mode::Stop && s.mode != Mode::Stop) { return; }
        if m == Mode::Play { let end = s.primary.as_ref().unwrap().meta.samples as i64; if s.pos >= end { s.pos = 0; } }
        s.mode = m;
        self.ring.lock().unwrap().q.clear();
    }
    pub fn seek(&self, pos: i64) {
        let mut s = self.shared.lock().unwrap();
        let end = s.primary.as_ref().map_or(0, |t| t.meta.samples as i64);
        s.pos = pos.clamp(0, end);
        self.ring.lock().unwrap().q.clear();
    }
}
impl Default for Player { fn default() -> Self { Self::new() } }
impl Drop for Player { fn drop(&mut self) { self.quit.store(true, Relaxed); } }

fn open_device(ring: Arc<Mutex<Ring>>) -> Option<(cpal::Stream, String, u32, usize)> {
    let d = cpal::default_host().default_output_device()?;
    let c = d.default_output_config().ok()?;
    let (rate, ch) = (c.sample_rate().0, c.channels() as usize);
    fn fill<T>(ring: &Mutex<Ring>, out: &mut [T], f: impl Fn(f32) -> T) {
        let mut r = ring.lock().unwrap();
        for o in out { *o = f(r.q.pop_front().unwrap_or(0.0)); }
    }
    let cfg = c.config();
    let err = |_| {};
    let s = match c.sample_format() {
        cpal::SampleFormat::F32 => d.build_output_stream(&cfg, move |o: &mut [f32], _: &_| fill(&ring, o, |v| v), err, None),
        cpal::SampleFormat::I16 => d.build_output_stream(&cfg, move |o: &mut [i16], _: &_| fill(&ring, o, |v| (v * 32767.0) as i16), err, None),
        cpal::SampleFormat::I32 => d.build_output_stream(&cfg, move |o: &mut [i32], _: &_| fill(&ring, o, |v| (v as f64 * 2147483647.0) as i32), err, None),
        _ => return None,
    }.ok()?;
    s.play().ok()?;
    Some((s, d.name().unwrap_or_else(|_| "Sound device".into()), rate, ch))
}

/// Background loop that keeps the sound card supplied.
fn feed(sh: Arc<Mutex<Shared>>, ring: Arc<Mutex<Ring>>, quit: Arc<AtomicBool>, rate: u32, ch: usize) {
    let flat = Downmix::for_layout(31);
    while !quit.load(Relaxed) {
        let mode = sh.lock().unwrap().mode;
        if mode == Mode::Stop {
            for l in &mut sh.lock().unwrap().levels { l.1 = 0.0; }
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        if ch > 0 && ring.lock().unwrap().q.len() > rate as usize * ch / 8 { std::thread::sleep(Duration::from_millis(5)); continue; }
        let mut guard = sh.lock().unwrap();
        let s = &mut *guard;
        let Some(t) = s.primary.as_mut() else { s.mode = Mode::Stop; continue };
        let (fs, end) = (t.meta.fs, t.meta.samples as i64);
        // Keep it an exact number of output samples where possible.
        let n = fs as usize / 50;
        let (names, mut y) = monitored(t, &s.monitor, s.pos, n);
        let mut g = gain(-(31 + t.meta.dialnorm) as f32);
        if let Some(sec) = s.secondary.as_mut().filter(|x| x.meta.fs == fs) {
            if s.pos < sec.meta.samples as i64 {
                let mix = sec.meta.secondary.clone().unwrap_or_default();
                g *= gain(mix.attenuation);
                let x = sec.read(s.pos, n, false);
                for c in &mut y { for v in c { *v *= g; } }
                g = 1.0;
                for (k, name) in sec.names.clone().iter().enumerate() {
                    for (j, out) in names.iter().enumerate() {
                        let base = match *out { "Lss" => "Ls", "Rss" => "Rs", "Lt" => "L", "Rt" => "R", o => o };
                        let w = if sec.names.len() == 1 { ["L", "R", "C", "LFE", "Ls", "Rs"].iter().position(|c| *c == base).map_or(0.0, |i| gain(mix.map[i])) } else { (base == *name) as u8 as f64 };
                        if w != 0.0 { for (a, b) in y[j].iter_mut().zip(&x[k]) { *a += *b as f64 * w; } }
                    }
                }
            }
        }
        for c in &mut y { for v in c { *v = (*v * g / FULL).clamp(-1.0, 1.0); } }
        s.levels = names.iter().zip(&y).map(|(n, c)| {
            let p = c.iter().fold(0.0f64, |a, v| a.max(v.abs())) as f32;
            let old = s.levels.iter().find(|l| l.0 == *n).map_or(0.0, |l| l.1);
            (*n, p.max(old * 0.86))
        }).collect();
        match s.mode { Mode::Play => s.pos += n as i64, Mode::Forward => s.pos += 8 * n as i64, Mode::Rewind => s.pos -= 8 * n as i64, Mode::Stop => {} }
        let fast = s.mode != Mode::Play;
        if s.pos >= end || s.pos <= 0 { s.pos = s.pos.clamp(0, end); s.mode = Mode::Stop; }
        drop(guard);
        if ch == 0 { std::thread::sleep(Duration::from_millis(20)); continue; }
        // To the sound card: straight across if it has enough outputs, otherwise as stereo.
        let outs: Vec<Vec<f64>> = if ch >= names.len() && ch > 2 { y } else {
            let mut d = flat.clone();
            if names.len() <= 2 { d.to20[0][0] = 0.0; d.to20[1][1] = 0.0; d.to20[2] = [-3.0, -3.0]; }
            mix20(&names, &y, &d).to_vec()
        };
        let m = n * rate as usize / fs as usize;
        let mut r = ring.lock().unwrap();
        for i in 0..m {
            let p = i as f64 * n as f64 / m as f64;
            let (k, f) = (p as usize, p.fract());
            for c in 0..ch {
                let v = outs.get(c).map_or(0.0, |o| o[k] + (o[(k + 1).min(n - 1)] - o[k]) * f);
                r.q.push_back((v * if fast { 0.4 } else { 1.0 }).clamp(-1.0, 1.0) as f32);
            }
        }
    }
}

/// Small synchronized video picture, through FFmpeg.
pub struct Video { pub path: PathBuf, child: Arc<Mutex<Option<std::process::Child>>>, pub frame: Arc<Mutex<Option<(u64, Vec<u8>)>>> }
impl Video {
    pub fn new(path: PathBuf) -> Video { Video { path, child: Arc::default(), frame: Arc::default() } }
    pub fn stop(&self) { if let Some(mut c) = self.child.lock().unwrap().take() { let _ = c.kill(); let _ = c.wait(); } }
    /// Shows pictures from the player's position on, while it plays.
    pub fn start(&self, sh: Arc<Mutex<Shared>>) -> Result<(), String> {
        self.stop();
        let (pos, fs) = { let s = sh.lock().unwrap(); (s.pos, s.primary.as_ref().map_or(48000, |t| t.meta.fs)) };
        let mut c = external::ffmpeg_video(&self.path, pos as f64 / fs as f64)?;
        let mut out = c.stdout.take().unwrap();
        *self.child.lock().unwrap() = Some(c);
        let frame = self.frame.clone();
        std::thread::spawn(move || {
            let (w, h) = external::VIDEO_SIZE;
            let mut b = vec![0u8; w * h * 3];
            let mut k = 0u64;
            while out.read_exact(&mut b).is_ok() {
                let due = pos + (k * fs as u64 / external::VIDEO_FPS as u64) as i64;
                loop {
                    let s = sh.lock().unwrap();
                    if s.mode != Mode::Play { return; }
                    if s.pos >= due { break; }
                    drop(s);
                    std::thread::sleep(Duration::from_millis(10));
                }
                let id = frame.lock().unwrap().as_ref().map_or(0, |f| f.0) + 1;
                *frame.lock().unwrap() = Some((id, b.clone()));
                k += 1;
            }
        });
        Ok(())
    }
}
impl Drop for Video { fn drop(&mut self) { self.stop(); } }
