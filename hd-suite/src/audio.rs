//! LPCM input files: WAV, Broadcast WAVE and AIFF.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct AudioInfo {
    pub path: PathBuf, pub channels: u16, pub bits: u16, pub fs: u32, pub frames: u64,
    /// Broadcast WAVE time reference, in samples since midnight.
    pub origin: Option<u64>,
    data: u64, big_endian: bool,
}

fn be(b: &[u8]) -> u64 { b.iter().fold(0, |a, x| a << 8 | *x as u64) }
fn le(b: &[u8]) -> u64 { b.iter().rev().fold(0, |a, x| a << 8 | *x as u64) }
fn f80(b: &[u8]) -> u32 {
    let e = be(&b[..2]) as i32 & 0x7fff;
    (be(&b[2..10]) as f64 * 2f64.powi(e - 16383 - 63)) as u32
}

impl AudioInfo {
    pub fn open(path: &Path) -> Result<AudioInfo, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let bad = |m: &str| format!("{name}: {m}");
        let mut f = File::open(path).map_err(|e| bad(&e.to_string()))?;
        let total = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut h = [0u8; 12];
        f.read_exact(&mut h).map_err(|_| bad("not an audio file"))?;
        let aiff = &h[..4] == b"FORM" && matches!(&h[8..], b"AIFF" | b"AIFC");
        if !aiff && !(matches!(&h[..4], b"RIFF" | b"RF64") && &h[8..] == b"WAVE") { return Err(bad("not a WAV or AIFF file")); }
        let mut i = AudioInfo { path: path.into(), channels: 0, bits: 0, fs: 0, frames: 0, origin: None, data: 0, big_endian: aiff };
        let (mut pos, mut data_len, mut ds64) = (12u64, 0u64, 0u64);
        while pos + 8 <= total {
            f.seek(SeekFrom::Start(pos)).map_err(|e| bad(&e.to_string()))?;
            let mut c = [0u8; 8];
            f.read_exact(&mut c).map_err(|e| bad(&e.to_string()))?;
            let mut len = if aiff { be(&c[4..]) } else { le(&c[4..]) };
            if &c[..4] == b"data" && len == 0xffff_ffff { len = ds64; }
            let mut body = vec![0u8; len.min(700) as usize];
            let n = f.read(&mut body).unwrap_or(0);
            body.truncate(n);
            match &c[..4] {
                b"ds64" if n >= 16 => ds64 = le(&body[8..16]),
                b"fmt " if n >= 16 => {
                    let mut tag = le(&body[..2]);
                    if tag == 0xfffe && n >= 26 { tag = le(&body[24..26]); }
                    if tag != 1 { return Err(bad("only uncompressed LPCM is supported")); }
                    i.channels = le(&body[2..4]) as u16; i.fs = le(&body[4..8]) as u32; i.bits = le(&body[14..16]) as u16;
                }
                b"bext" if n >= 346 => i.origin = Some(le(&body[338..346])),
                b"data" => { i.data = pos + 8; data_len = len; }
                b"COMM" if n >= 18 => {
                    i.channels = be(&body[..2]) as u16; i.bits = be(&body[6..8]) as u16; i.fs = f80(&body[8..18]);
                    if &h[8..] == b"AIFC" && n >= 22 {
                        match &body[18..22] { b"NONE" | b"twos" => {} b"sowt" => i.big_endian = false, _ => return Err(bad("only uncompressed LPCM is supported")) }
                    }
                }
                b"SSND" if n >= 8 => { i.data = pos + 16 + be(&body[..4]); data_len = len.saturating_sub(8); }
                _ => {}
            }
            pos += 8 + len + (len & 1);
        }
        if i.data == 0 || i.channels == 0 { return Err(bad("no audio data found")); }
        if i.bits != 16 && i.bits != 24 { return Err(bad(&format!("{}-bit audio is not supported (16 or 24 bit only)", i.bits))); }
        if i.channels > 2 { return Err(bad("only mono and stereo files are supported")); }
        i.frames = data_len.min(total.saturating_sub(i.data)) / (i.channels as u64 * i.bits as u64 / 8);
        Ok(i)
    }
    pub fn duration(&self) -> String { crate::timecode::clock(self.frames, self.fs) }
}

/// Reads any span of samples; anything outside the file is digital silence.
pub struct PcmReader { file: File, pub info: AudioInfo }
impl PcmReader {
    pub fn open(info: &AudioInfo) -> Result<PcmReader, String> {
        Ok(PcmReader { file: File::open(&info.path).map_err(|e| format!("{}: {e}", info.path.display()))?, info: info.clone() })
    }
    /// One channel, as 24-bit integers.
    pub fn read(&mut self, channel: usize, start: i64, count: usize) -> Result<Vec<i32>, String> {
        let mut out = vec![0i32; count];
        let from = start.max(0);
        let to = (start + count as i64).min(self.info.frames as i64);
        if to <= from { return Ok(out); }
        let bytes = self.info.bits as usize / 8;
        let stride = bytes * self.info.channels as usize;
        let mut buf = vec![0u8; (to - from) as usize * stride];
        self.file.seek(SeekFrom::Start(self.info.data + from as u64 * stride as u64)).map_err(|e| e.to_string())?;
        self.file.read_exact(&mut buf).map_err(|e| format!("{}: {e}", self.info.path.display()))?;
        for (k, frame) in buf.chunks_exact(stride).enumerate() {
            let s = &frame[channel * bytes..channel * bytes + bytes];
            let raw = (if self.info.big_endian { be(s) } else { le(s) }) as u32;
            let v = ((raw << (32 - 8 * bytes)) as i32) >> 8;
            out[(from - start) as usize + k] = v;
        }
        Ok(out)
    }
}

/// Writes LPCM (samples are 24-bit integers).
pub fn write_wav(path: &Path, fs: u32, bits: u16, ch: &[Vec<i32>], origin: Option<u64>) -> Result<(), String> {
    let n = ch.first().map_or(0, |c| c.len());
    let bytes = bits as usize / 8;
    let mut body = Vec::with_capacity(n * ch.len() * bytes);
    for k in 0..n { for c in ch { body.extend_from_slice(&(c[k] >> (24 - bits)).to_le_bytes()[..bytes]); } }
    let mut o = b"RIFF\0\0\0\0WAVE".to_vec();
    if let Some(t) = origin {
        let mut b = vec![0u8; 602];
        b[338..346].copy_from_slice(&t.to_le_bytes());
        o.extend(b"bext"); o.extend((b.len() as u32).to_le_bytes()); o.extend(b);
    }
    let align = (ch.len() * bytes) as u16;
    o.extend(b"fmt "); o.extend(16u32.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend((ch.len() as u16).to_le_bytes());
    o.extend(fs.to_le_bytes()); o.extend((fs * align as u32).to_le_bytes()); o.extend(align.to_le_bytes()); o.extend(bits.to_le_bytes());
    o.extend(b"data"); o.extend((body.len() as u32).to_le_bytes()); o.extend(body);
    let len = (o.len() - 8) as u32;
    o[4..8].copy_from_slice(&len.to_le_bytes());
    File::create(path).and_then(|mut f| f.write_all(&o)).map_err(|e| format!("{}: {e}", path.display()))
}
