//! Stream files: `.dtshd` (chunked), `.cpt` (bare frames) and music-disc `.wav`.
use crate::codec::{self, FrameInfo};
use crate::formats;
use crate::settings::{Downmix, Secondary};
use crate::timecode::{self as tc, FrameRate, ALL_RATES};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const BUILD: &str = "HD Audio Suite 2.6";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub dest: u8, pub stype: u8, pub layout: u8, pub fs: u32, pub bits: u16, pub kbps: u32,
    pub spf: u32, pub dialnorm: i32, pub rate: FrameRate,
    /// First audible sample (samples since midnight), audible length, and samples hidden before it in frame 0.
    pub start: i64, pub samples: u64, pub lead: u32,
    pub reference: Option<i64>,
    pub program_info: String, pub branches: Vec<String>, pub downmix: Option<Downmix>, pub legacy_matrix: bool,
    pub engine: String, pub restriped: bool, pub smoothed: bool, pub premixed: bool,
    pub secondary: Option<Secondary>,
}
impl Default for Meta {
    fn default() -> Self {
        Meta { dest: 1, stype: 6, layout: 19, fs: 48000, bits: 24, kbps: 1509, spf: 512, dialnorm: -31, rate: FrameRate::F23976,
            start: 0, samples: 0, lead: 0, reference: None, program_info: String::new(), branches: vec![], downmix: None,
            legacy_matrix: false, engine: "reference".into(), restriped: false, smoothed: false, premixed: false, secondary: None }
    }
}
impl Meta {
    pub fn tc(&self, sample: i64) -> String { tc::from_samples(sample, self.rate, self.fs) }
    pub fn tc_start(&self) -> String { self.tc(self.start) }
    pub fn end(&self) -> i64 { self.start + self.samples as i64 }
    pub fn tc_end(&self) -> String { self.tc(self.end()) }
    /// Where frame 0 begins.
    pub fn grid(&self) -> i64 { self.start - self.lead as i64 }
    pub fn channels(&self) -> Vec<&'static str> { formats::coded_channels(self.layout) }
    pub fn frame_info(&self) -> FrameInfo {
        FrameInfo { dest: self.dest, stype: self.stype, layout: self.layout, bits: self.bits as u8, fs: self.fs, kbps: self.kbps as u16 }
    }
    pub fn badge(&self) -> String {
        format!("{}  {:.1} kHz  {}-bit", formats::type_label(self.stype), self.fs as f64 / 1000.0, self.bits)
    }
    /// The codec that reads and writes this stream's frames, unless another program made them.
    pub fn codec(&self) -> Option<Box<dyn codec::FrameCodec + Send>> {
        match self.engine.as_str() {
            "reference" => Some(Box::new(codec::ReferenceCodec::new(self.frame_info(), self.spf as usize))),
            "dts" => Some(Box::new(crate::xll::XllCodec { names: self.channels(), fs: self.fs, bits: self.bits, dialnorm: self.dialnorm, core: self.kbps > 0 })),
            _ => None,
        }
    }
    fn has_core(&self) -> bool { self.stype != formats::EXPRESS && self.kbps > 0 }
    fn has_ext(&self) -> bool { matches!(self.stype, formats::EXPRESS | formats::HRA | formats::MA) }
    fn core_payload(&self) -> u64 { self.kbps as u64 * 1000 * self.spf as u64 / 8 / self.fs.max(1) as u64 }
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub path: PathBuf, pub meta: Meta,
    /// Position and length of every frame.
    pub frames: Vec<(u64, u32)>,
    pub chunks: Vec<(String, u64)>,
    /// Made by another encoder: can be inspected and played, not edited.
    pub foreign: bool,
    /// Music disc: stored as 16-bit little-endian words.
    pub swap: bool,
    /// What's wrong, when part of the file couldn't be read as frames.
    pub damage: Option<String>,
}

fn rd(f: &mut impl Read, n: usize) -> std::io::Result<Vec<u8>> { let mut b = vec![0; n]; f.read_exact(&mut b)?; Ok(b) }

impl Stream {
    pub fn open(path: &Path) -> Result<Stream, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let fail = |e: std::io::Error| format!("{name}: {e}");
        let file = File::open(path).map_err(fail)?;
        let total = file.metadata().map_or(0, |m| m.len());
        let mut f = BufReader::with_capacity(1 << 16, file);
        let mut s = Stream { path: path.into(), meta: Meta::default(), frames: vec![], chunks: vec![], foreign: false, swap: false, damage: None };
        let head = rd(&mut f, 12.min(total as usize)).map_err(fail)?;
        let (mut from, mut to) = (0, total);
        let (mut have_meta, mut have_aupr, mut spf_hint) = (false, false, 0u32);
        if head.starts_with(b"DTSHDHDR") {
            let mut pos = 0u64;
            from = total;
            while pos + 16 <= total {
                f.seek(SeekFrom::Start(pos)).map_err(fail)?;
                let h = rd(&mut f, 16).map_err(fail)?;
                let len = u64::from_be_bytes(h[8..].try_into().unwrap());
                if !h[..8].iter().all(|c| c.is_ascii_graphic() || *c == b' ') || len > total - pos - 16 {
                    s.damage = Some(format!("damaged chunk at byte {pos}"));
                    break;
                }
                let id = String::from_utf8_lossy(&h[..8]).to_string();
                if id == "STRMDATA" {
                    (from, to) = (pos + 16, pos + 16 + len);
                } else if len < 8_000_000 {
                    let b = rd(&mut f, len as usize).map_err(fail)?;
                    match id.as_str() {
                        "CRAFTMET" => if let Ok(m) = serde_json::from_slice(&b) { s.meta = m; have_meta = true; },
                        "AUPR-HDR" if !have_meta && b.len() >= 17 => {
                            have_aupr = true;
                            s.meta.fs = u32::from_be_bytes([0, b[3], b[4], b[5]]).max(1);
                            spf_hint = u16::from_be_bytes([b[10], b[11]]) as u32;
                            s.meta.samples = b[12..17].iter().fold(0, |a, v| a << 8 | *v as u64);
                        }
                        "CORESSMD" if !have_meta && b.len() >= 5 => s.meta.kbps = u16::from_be_bytes([b[3], b[4]]) as u32,
                        _ => {}
                    }
                }
                s.chunks.push((id, len));
                pos = (pos + 16 + len).next_multiple_of(4);
            }
            s.foreign = !have_meta;
            if from == total { return Err(format!("{name}: no stream data found")); }
        } else if head.starts_with(b"RIFF") {
            from = 44;
            f.seek(SeekFrom::Start(44)).map_err(fail)?;
            s.swap = rd(&mut f, 4).is_ok_and(|b| b == [0xFE, 0x7F, 0x01, 0x80]);
        }
        // Index the frames. An extension directly after a core belongs to the same frame.
        let mut pos = from;
        let mut h = [0u8; 32];
        let mut prev: Option<(bool, u64)> = None;
        while pos + 10 <= to {
            f.seek(SeekFrom::Start(pos)).map_err(fail)?;
            let n = f.read(&mut h).map_err(fail)?;
            if s.swap { swap(&mut h[..n]); }
            match codec::part_len(&h[..n]) {
                Some((core, len)) if pos + len as u64 <= to => {
                    if s.frames.is_empty() && !have_meta {
                        if let Some(i) = codec::is_reference(&h[..n]) {
                            let sel = formats::Selection { dest: i.dest, stype: i.stype, fs: i.fs, layout: i.layout, kbps: 0 };
                            s.meta = Meta { dest: i.dest, stype: i.stype, layout: i.layout, fs: i.fs, bits: i.bits as u16,
                                kbps: i.kbps as u32, spf: sel.frame_samples(), ..Meta::default() };
                        } else {
                            s.foreign = true;
                            s.meta.engine = "other".into();
                            s.meta.stype = if core { formats::DS } else { formats::EXPRESS };
                            s.meta.spf = if spf_hint > 0 { spf_hint } else { (u32::from_be_bytes([h[4], h[5], h[6], h[7]]) >> 18 & 127) * 32 + 32 };
                        }
                    }
                    let follows = !core && prev.is_some_and(|(has_core, end)| has_core && end == pos);
                    if follows { s.frames.last_mut().unwrap().1 += len as u32; } else { s.frames.push((pos, len as u32)); }
                    if follows && s.foreign { s.meta.stype = formats::MA; }
                    pos += len as u64;
                    prev = Some((core || follows, pos));
                }
                Some(_) => { s.damage = Some(format!("the last frame is cut short at byte {pos}")); break; }
                // Padding is zeros; anything else is damage.
                None => match h[..n].iter().position(|x| *x != 0) {
                    Some(0) => { s.damage = Some(format!("sync word missing at byte {pos}")); break; }
                    Some(k) => pos += k as u64,
                    None => pos += n.max(1) as u64,
                },
            }
        }
        if s.frames.is_empty() { return Err(format!("{name}: no DTS frames found in this file")); }
        if !have_meta && !have_aupr { s.meta.samples = s.frames.len() as u64 * s.meta.spf as u64; }
        Ok(s)
    }
    pub fn reader(&self) -> Result<FrameReader, String> {
        Ok(FrameReader { f: File::open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?, index: self.frames.clone(), swap: self.swap })
    }
    /// Writes the frames alone, as a .dts file any DTS player can read.
    pub fn save_dts(&self, out: &Path) -> Result<(), String> {
        if !self.foreign && self.meta.engine == "reference" { return Err(format!("{}: this stream was made with the stand-in engine, so it isn't real DTS. Encode it again as Master Audio or Digital Surround.", self.name())); }
        if out == self.path { return Err("Please choose a name different from the input file".into()); }
        let mut rd = self.reader()?;
        let mut w = StreamWriter::create(out, &self.meta)?;
        for i in 0..self.frames.len() { w.push(&rd.frame(i)?)?; }
        w.finish(&self.meta)
    }
    pub fn name(&self) -> String { self.path.file_name().unwrap_or_default().to_string_lossy().to_string() }
    pub fn is_dtshd(&self) -> bool { self.chunks.first().is_some_and(|c| c.0 == "DTSHDHDR") }

    /// The File Info report.
    pub fn info(&self) -> String {
        let m = &self.meta;
        let size = std::fs::metadata(&self.path).map_or(0, |x| x.len());
        let mut o = format!("{BUILD}\nFile: {}\nSize: {size} bytes\n\n", self.path.display());
        let mut sec = |name: &str, lines: Vec<String>| {
            o += &format!("Begin {name}\n");
            for l in lines { o += &format!("    {l}\n"); }
            o += &format!("End {name}\n\n");
        };
        let on = |b: bool| if b { "enabled" } else { "disabled" };
        if self.is_dtshd() {
            sec("DTSHD Header Chunk (DTSHDHDR)", vec![format!("TimeCode reference clock=1.0/{}.0", m.fs),
                format!("TimeCode Frame Rate={}", m.rate.label()), format!("Core Substream mask {}", on(m.has_core())),
                format!("Extension Substream mask {}", on(m.has_ext())), "Num of Audio Presentations=1".into()]);
        }
        if m.has_core() {
            let mut v = vec![format!("Core Sample Rate={}", m.fs.min(48000)), format!("Core Encode BitRate={}", if m.stype == formats::HRA { 1509 } else { m.kbps })];
            if m.stype != formats::HRA { v.push(format!("Core Frame Payload(Bytes)={}", m.core_payload())); }
            sec("Core SubStream Chunk (CORESS)", v);
        }
        if m.has_ext() {
            sec("Ext SubStream Chunk (EXTSS)", if m.stype == formats::MA { vec!["Ext contains VBR component.".into(), "PBR=n/a".into()] }
                else { vec![format!("Avg BitRate={}", m.kbps), format!("Ext Frame Payload(Bytes)={}", m.core_payload())] });
        }
        let (kind, lay, ch) = if self.foreign { ("DTS (made by another encoder)", "not read", "not read".to_string()) }
            else { (formats::type_label(m.stype), formats::layout(m.layout).label, m.channels().join(" ")) };
        sec("Audio Presentation Chunk", vec!["Audio Presentation Index =0".into(), format!("Stream Type={kind}"),
            format!("Presentation={}", if m.stype == formats::MA { "Lossless" } else { "Lossy" }),
            format!("Max SampleRate={}", m.fs), format!("Bit Depth={}", m.bits),
            format!("Total Number of Frames={}", self.frames.len()), format!("Total Number of samples per frame={}", m.spf),
            format!("Total Number of samples in original={}", m.samples), format!("Channel Layout={lay}"), format!("Channels: {ch}"),
            format!("Dialog Normalization={} dBFS", m.dialnorm)]);
        sec("Time code Chunk (TIMECODE)", if self.is_dtshd() && !self.foreign {
            let mut v = vec![format!("TimeCode Frame Rate={}", m.rate.label()), format!("Start TimeCode={}", m.tc_start()),
                format!("End TimeCode={}", m.tc_end()), format!("Reference TimeCode={}", m.reference.map_or("n/a".into(), |r| m.tc(r)))];
            if m.restriped { v.push("This stream has been restriped.".into()); }
            v
        } else { vec!["File contains no timecode".into()] });
        sec("Stream Data Chunk (STRMDATA)", vec![format!("Encoded Stream Size={} bytes", self.frames.iter().map(|f| f.1 as u64).sum::<u64>())]);
        if !m.program_info.is_empty() { sec("File Info Chunk (FILEINFO)", vec![m.program_info.clone()]); }
        if !m.branches.is_empty() { sec("Branch Table Chunk (BRANCHPT)", m.branches.clone()); }
        if !self.chunks.is_empty() { o += &format!("Chunks: {}\n", self.chunks.iter().map(|c| c.0.trim()).collect::<Vec<_>>().join(", ")); }
        if let Some(j) = &self.damage { o += &format!("\nWarning: {j}\n"); }
        o
    }
}

fn swap(b: &mut [u8]) { for p in b.chunks_exact_mut(2) { p.swap(0, 1); } }
pub struct FrameReader { f: File, index: Vec<(u64, u32)>, swap: bool }
impl FrameReader {
    pub fn frame(&mut self, i: usize) -> Result<Vec<u8>, String> {
        let (o, n) = *self.index.get(i).ok_or("frame out of range")?;
        self.f.seek(SeekFrom::Start(o)).map_err(|e| e.to_string())?;
        let mut b = rd(&mut self.f, n as usize).map_err(|e| e.to_string())?;
        if self.swap { swap(&mut b); }
        Ok(b)
    }
}

/// A chunk's size includes its padding, so readers that don't align (FFmpeg) find the next chunk.
fn chunk(id: &str, body: &[u8]) -> Vec<u8> {
    let mut body = body.to_vec();
    // Spaces, so text stays readable.
    let fill = if matches!(id, "CRAFTMET" | "FILEINFO" | "BUILDVER") { b' ' } else { 0 };
    while body.len() < 4 || body.len() % 4 != 0 { body.push(fill); }
    let mut o = format!("{id:<8}").into_bytes();
    o.extend((body.len() as u64).to_be_bytes());
    o.extend(body);
    o
}
/// Everything before the stream data's length field. Always the same size, so it can be rewritten at the end.
fn header(m: &Meta, frames: u64) -> Vec<u8> {
    let rate = ALL_RATES.iter().position(|r| *r == m.rate).unwrap() as u8 + 1;
    let mut o = chunk("DTSHDHDR", &[0, 0, 0, 1, 2, rate, 0, (m.has_core() as u8) << 4 | (m.has_ext() as u8) << 3 | 2, 1, m.has_ext() as u8]);
    let mut a = vec![0, 0, 0];
    a.extend(&m.fs.to_be_bytes()[1..]);
    a.extend((frames as u32).to_be_bytes());
    a.extend((m.spf as u16).to_be_bytes());
    a.extend(&m.samples.to_be_bytes()[3..]);
    a.extend([0; 4]);
    o.extend(chunk("AUPR-HDR", &a));
    let mut c = m.fs.min(48000).to_be_bytes()[1..].to_vec();
    c.extend((m.kbps as u16).to_be_bytes());
    c.extend([0, 0]);
    c.extend((m.core_payload() as u32).to_be_bytes());
    o.extend(chunk("CORESSMD", &c));
    let mut t = m.fs.to_be_bytes().to_vec();
    t.push(rate);
    for v in [m.start, m.end(), m.reference.unwrap_or(m.start)] { t.extend(v.to_be_bytes()); }
    o.extend(chunk("TIMECODE", &t));
    o.extend(b"STRMDATA");
    o
}

/// Writes a stream frame by frame. `finish` fills in the headers; dropping it early removes the partial file.
pub struct StreamWriter { f: Option<BufWriter<File>>, tmp: PathBuf, path: PathBuf, frames: u64, bytes: u64, pad: usize, chunked: bool, swap: bool }

impl StreamWriter {
    pub fn create(path: &Path, m: &Meta) -> Result<StreamWriter, String> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".part");
        let tmp = PathBuf::from(tmp);
        let mut f = BufWriter::new(File::create(&tmp).map_err(|e| format!("{}: {e}", path.display()))?);
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let lead = match ext.as_str() { "cpt" | "dts" => vec![], "wav" => vec![0; 44], _ => { let mut h = header(m, 0); h.extend([0; 8]); h } };
        f.write_all(&lead).map_err(|e| e.to_string())?;
        // Music disc: each frame fills the space its audio would take as 16-bit stereo.
        let pad = if ext == "wav" { m.spf as usize * 44100 / m.fs as usize * 4 } else { 0 };
        Ok(StreamWriter { f: Some(f), tmp, path: path.into(), frames: 0, bytes: 0, pad, chunked: !matches!(ext.as_str(), "cpt" | "wav" | "dts"), swap: pad > 0 && m.engine == "ffmpeg" })
    }
    pub fn push(&mut self, frame: &[u8]) -> Result<(), String> {
        let f = self.f.as_mut().unwrap();
        if self.swap { let mut b = frame.to_vec(); swap(&mut b); f.write_all(&b) } else { f.write_all(frame) }.map_err(|e| e.to_string())?;
        let n = frame.len().max(self.pad);
        if n > frame.len() { f.write_all(&vec![0; n - frame.len()]).map_err(|e| e.to_string())?; }
        self.frames += 1;
        self.bytes += n as u64;
        Ok(())
    }
    pub fn finish(mut self, m: &Meta) -> Result<(), String> {
        let mut f = self.f.take().unwrap();
        let done = (|| -> std::io::Result<()> {
            if self.chunked {
                while f.stream_position()? % 4 != 0 { f.write_all(&[0])?; self.bytes += 1; }
                f.write_all(&chunk("CRAFTMET", &serde_json::to_vec(m).unwrap()))?;
                f.write_all(&chunk("FILEINFO", m.program_info.as_bytes()))?;
                f.write_all(&chunk("BUILDVER", BUILD.as_bytes()))?;
                f.seek(SeekFrom::Start(0))?;
                f.write_all(&header(m, self.frames))?;
                f.write_all(&self.bytes.to_be_bytes())?;
            } else if self.pad > 0 {
                f.seek(SeekFrom::Start(0))?;
                let mut h = b"RIFF".to_vec();
                h.extend((self.bytes as u32 + 36).to_le_bytes());
                h.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
                h.extend(44100u32.to_le_bytes());
                h.extend(176400u32.to_le_bytes());
                h.extend([4, 0, 16, 0]);
                h.extend(b"data");
                h.extend((self.bytes as u32).to_le_bytes());
                f.write_all(&h)?;
            }
            f.flush()
        })().map_err(|e| e.to_string());
        drop(f);
        if let Err(e) = done { let _ = std::fs::remove_file(&self.tmp); return Err(e); }
        std::fs::rename(&self.tmp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}
impl Drop for StreamWriter {
    fn drop(&mut self) { if let Some(f) = self.f.take() { drop(f); let _ = std::fs::remove_file(&self.tmp); } }
}
