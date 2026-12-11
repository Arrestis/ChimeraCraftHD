//! Frame codecs.
//!
//! `FrameCodec` is the plug-in point for a real DTS library. `ReferenceCodec` is the bundled stand-in:
//! it uses DTS-style frames (a constant-rate core, and an extension that is constant or variable) so
//! every workflow behaves properly, and its lossless mode really is bit exact, but the coded audio
//! inside is private. Its streams play in this program only.

pub const CORE_SYNC: u32 = 0x7FFE_8001;
pub const EXT_SYNC: u32 = 0x6458_2025;
const MAGIC: &[u8; 4] = b"CAX1";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo { pub dest: u8, pub stype: u8, pub layout: u8, pub bits: u8, pub fs: u32, pub kbps: u16 }

pub trait FrameCodec {
    /// `pcm`: every coded channel; `core`: the backward-compatible mix, when the stream has one.
    fn encode(&self, pcm: &[Vec<i32>], core: Option<&[Vec<i32>]>) -> Vec<u8>;
    /// Core only, or the best the frame holds.
    fn decode(&self, frame: &[u8], core_only: bool) -> Result<Vec<Vec<i32>>, String>;
}

// ---------- frame headers ----------
/// (is core, length) of the substream starting at `b`. Reads standard DTS core and extension headers.
pub fn part_len(b: &[u8]) -> Option<(bool, usize)> {
    if b.len() < 10 { return None; }
    let w = |i: usize| b[i] as u64;
    match u32::from_be_bytes([b[0], b[1], b[2], b[3]]) {
        CORE_SYNC => {
            let x = w(4) << 24 | w(5) << 16 | w(6) << 8 | w(7);
            Some((true, (x >> 4 & 0x3fff) as usize + 1))
        }
        EXT_SYNC => {
            let x = w(5) << 32 | w(6) << 24 | w(7) << 16 | w(8) << 8 | w(9);
            Some((false, if x >> 37 & 1 == 1 { (x >> 5 & 0xfffff) as usize + 1 } else { (x >> 13 & 0xffff) as usize + 1 }))
        }
        _ => None,
    }
}
pub fn is_reference(frame: &[u8]) -> Option<FrameInfo> {
    let o = match part_len(frame)? { (true, _) => 8, _ => 10 };
    let h = frame.get(o..o + 14)?;
    (&h[..4] == MAGIC).then(|| FrameInfo { dest: h[4], stype: h[5], layout: h[6], bits: h[7],
        fs: u32::from_le_bytes([h[8], h[9], h[10], h[11]]), kbps: u16::from_le_bytes([h[12], h[13]]) })
}
/// Checks sync words, sizes and checksums. Genuine DTS frames get sync and size checks only.
pub fn check(frame: &[u8]) -> Result<(), String> {
    let mut p = 0;
    while p < frame.len() {
        let (core, n) = part_len(&frame[p..]).ok_or("sync word missing")?;
        let part = frame.get(p..p + n).ok_or("substream is cut short")?;
        let o = if core { 8 } else { 10 };
        if part.get(o..o + 4) == Some(MAGIC) {
            if n < o + 22 { return Err("substream too small".into()); }
            let c = u32::from_le_bytes(part[n - 4..].try_into().unwrap());
            if crc32fast::hash(&part[..n - 4]) != c { return Err(format!("{} checksum failure", if core { "core" } else { "extension" })); }
        }
        p += n;
    }
    Ok(())
}

// ---------- bits ----------
#[derive(Default)]
pub(crate) struct W { b: Vec<u8>, acc: u64, n: u32 }
impl W {
    pub(crate) fn put(&mut self, v: u64, n: u32) {
        if n == 0 { return; }
        self.acc = self.acc << n | (v & ((1u64 << n) - 1));
        self.n += n;
        while self.n >= 8 { self.n -= 8; self.b.push((self.acc >> self.n) as u8); }
    }
    pub(crate) fn end(mut self) -> Vec<u8> { if self.n > 0 { let k = 8 - self.n; self.put(0, k); } self.b }
}
struct R<'a> { b: &'a [u8], p: usize }
impl R<'_> {
    fn bit(&mut self) -> u32 {
        let v = self.b.get(self.p >> 3).map_or(0, |x| x >> (7 - (self.p & 7)) & 1);
        self.p += 1;
        v as u32
    }
    fn get(&mut self, n: u32) -> u64 { (0..n).fold(0, |a, _| a << 1 | self.bit() as u64) }
    fn signed(&mut self, n: u32) -> i32 { ((self.get(n) << (64 - n)) as i64 >> (64 - n)) as i32 }
}

// ---------- lossless ----------
const BLOCK: usize = 256;
fn diff(x: &[i32], i: usize, order: usize) -> i64 {
    let a = |k: usize| x[i - k] as i64;
    match order { 0 => a(0), 1 => a(0) - a(1), 2 => a(0) - 2 * a(1) + a(2), _ => a(0) - 3 * a(1) + 3 * a(2) - a(3) }
}
fn pack_lossless(x: &[i32], w: &mut W) {
    let all = x.iter().fold(0, |a, v| a | v);
    if all == 0 { w.put(0, 1); return; }
    w.put(1, 1);
    let sh = all.trailing_zeros().min(23);
    let y: Vec<i32> = x.iter().map(|v| v >> sh).collect();
    let order = (0..4usize).min_by_key(|&o| (o..y.len()).map(|i| diff(&y, i, o).unsigned_abs()).sum::<u64>()).unwrap();
    w.put(sh as u64, 5);
    w.put(order as u64, 2);
    for v in &y[..order] { w.put(*v as i64 as u64, 25); }
    for s in (order..y.len()).step_by(BLOCK) {
        let z: Vec<u64> = (s..(s + BLOCK).min(y.len())).map(|i| { let d = diff(&y, i, order); ((d << 1) ^ (d >> 63)) as u64 }).collect();
        let mean = z.iter().sum::<u64>() / z.len() as u64;
        let k = (64 - mean.leading_zeros()).saturating_sub(1).min(28);
        w.put(k as u64, 5);
        for v in z {
            let q = v >> k;
            if q < 24 { w.put((1 << q) - 1, q as u32); w.put(0, 1); w.put(v, k); } else { w.put((1 << 24) - 1, 24); w.put(v, 34); }
        }
    }
}
fn unpack_lossless(r: &mut R, n: usize) -> Vec<i32> {
    if r.bit() == 0 { return vec![0; n]; }
    let sh = r.get(5) as u32;
    let order = r.get(2) as usize;
    let mut y: Vec<i32> = (0..order.min(n)).map(|_| r.signed(25)).collect();
    while y.len() < n {
        let k = r.get(5) as u32;
        for _ in 0..BLOCK.min(n - y.len()) {
            let mut q = 0u64;
            while q < 24 && r.bit() == 1 { q += 1; }
            let v = if q == 24 { r.get(34) } else { q << k | r.get(k) };
            let d = (v >> 1) as i64 ^ -((v & 1) as i64);
            let a = |k: usize| y[y.len() - k] as i64;
            let s = d + match order { 0 => 0, 1 => a(1), 2 => 2 * a(1) - a(2), _ => 3 * a(1) - 3 * a(2) + a(3) };
            y.push(s as i32);
        }
    }
    y.iter().map(|v| v << sh).collect()
}

// ---------- constant bit rate ----------
const SUB: usize = 32;
/// (halvings of the sample rate, bits per sample) that fit the budget.
fn lossy_plan(budget_bits: usize, nch: usize, n: usize) -> (u32, u32) {
    let each = budget_bits / nch.max(1);
    for d in 0..6u32 {
        let m = n >> d;
        let b = each.saturating_sub(m.div_ceil(SUB) * 6) / m.max(1);
        if b >= 2 || d == 5 { return (d, b.clamp(2, 16) as u32); }
    }
    unreachable!()
}
fn step(i: u32) -> f64 { 2f64.powf(i as f64 / 2.0 - 2.0) }
const LEAK: f64 = 0.9;
fn pack_lossy(x: &[i32], d: u32, b: u32, w: &mut W) {
    let m = 1usize << d;
    let y: Vec<f64> = x.chunks(m).map(|c| c.iter().map(|v| *v as f64).sum::<f64>() / c.len() as f64).collect();
    let top = ((1i64 << (b - 1)) - 1) as f64;
    let mut prev = 0.0f64;
    for c in y.chunks(SUB) {
        let (mut last, mut peak) = (prev, 0.0f64);
        for v in c { peak = peak.max((v - LEAK * last).abs()); last = *v; }
        if c.iter().all(|v| *v == 0.0) { peak = 0.0; }
        let mut s = 0;
        if peak > 0.0 { s = 1; while s < 63 && step(s) * top < peak { s += 1; } }
        w.put(s as u64, 6);
        for v in c {
            let p = LEAK * prev;
            let q = if s == 0 { 0.0 } else { ((v - p) / step(s)).round().clamp(-top, top) };
            w.put(q as i64 as u64, b);
            prev = if s == 0 { 0.0 } else { p + q * step(s) };
        }
    }
}
fn unpack_lossy(r: &mut R, n: usize, d: u32, b: u32) -> Vec<i32> {
    let m = 1usize << d;
    let cnt = n.div_ceil(m);
    let mut y: Vec<f64> = Vec::with_capacity(cnt);
    let mut prev = 0.0;
    while y.len() < cnt {
        let s = r.get(6) as u32;
        for _ in 0..SUB.min(cnt - y.len()) {
            let q = r.signed(b);
            prev = if s == 0 { 0.0 } else { LEAK * prev + q as f64 * step(s) };
            y.push(prev);
        }
    }
    (0..n).map(|i| {
        let t = (i as f64 + 0.5) / m as f64 - 0.5;
        let k = t.floor().max(0.0) as usize;
        let f = (t - k as f64).clamp(0.0, 1.0);
        let (a, c) = (y[k.min(cnt - 1)], y[(k + 1).min(cnt - 1)]);
        ((a + (c - a) * f).round() as i32).clamp(-8_388_608, 8_388_607)
    }).collect()
}

// ---------- the bundled codec ----------
pub struct ReferenceCodec { pub info: FrameInfo, pub samples: usize }

impl ReferenceCodec {
    pub fn new(info: FrameInfo, samples: usize) -> Self { ReferenceCodec { info, samples } }
    /// Bytes per frame at a bit rate in kbps.
    pub fn frame_bytes(&self, kbps: u32) -> usize { (kbps as u64 * 1000 * self.samples as u64 / 8 / self.info.fs as u64) as usize }
    /// One substream. `size` fixes its length (constant bit rate); without it the audio is packed losslessly.
    fn part(&self, core: bool, pcm: &[Vec<i32>], size: Option<usize>) -> Vec<u8> {
        let mut o = vec![0u8; if core { 8 } else { 10 }];
        o.extend(MAGIC);
        let i = &self.info;
        o.extend([i.dest, i.stype, i.layout, i.bits]);
        o.extend(i.fs.to_le_bytes());
        o.extend(i.kbps.to_le_bytes());
        o.extend([size.is_some() as u8, pcm.len() as u8]);
        o.extend((self.samples as u16).to_le_bytes());
        let mut w = W::default();
        match size {
            None => for c in pcm { pack_lossless(c, &mut w); },
            Some(s) => {
                let (d, b) = lossy_plan(s.saturating_sub(o.len() + 6) * 8, pcm.len(), self.samples);
                w.put(d as u64, 3);
                w.put((b - 1) as u64, 4);
                for c in pcm { pack_lossy(c, d, b, &mut w); }
            }
        }
        o.extend(w.end());
        let len = size.unwrap_or(0).max(o.len() + 4).next_multiple_of(4);
        o.resize(len - 4, 0);
        let n = len as u64 - 1;
        if core {
            o[..4].copy_from_slice(&CORE_SYNC.to_be_bytes());
            let x = 1u64 << 31 | 31 << 26 | ((self.samples as u64 / 32 - 1) & 127) << 18 | (n & 0x3fff) << 4 | 15;
            o[4..8].copy_from_slice(&(x as u32).to_be_bytes());
        } else {
            o[..4].copy_from_slice(&EXT_SYNC.to_be_bytes());
            let x = 1u64 << 37 | 9 << 25 | (n & 0xfffff) << 5;
            for k in 0..5 { o[5 + k] = (x >> (32 - 8 * k)) as u8; }
        }
        let c = crc32fast::hash(&o);
        o.extend(c.to_le_bytes());
        o
    }
    fn decode_part(&self, p: &[u8], core: bool) -> Result<Vec<Vec<i32>>, String> {
        let h = if core { 8 } else { 10 } + 14;
        if p.len() < h + 8 || is_reference(p).is_none() { return Err("this frame was made by another encoder".into()); }
        let (lossy, nch, n) = (p[h] == 1, p[h + 1] as usize, u16::from_le_bytes([p[h + 2], p[h + 3]]) as usize);
        let mut r = R { b: &p[h + 4..p.len() - 4], p: 0 };
        Ok(if !lossy { (0..nch).map(|_| unpack_lossless(&mut r, n)).collect() } else {
            let d = r.get(3) as u32;
            let b = r.get(4) as u32 + 1;
            (0..nch).map(|_| unpack_lossy(&mut r, n, d, b)).collect()
        })
    }
}

impl FrameCodec for ReferenceCodec {
    fn encode(&self, pcm: &[Vec<i32>], core: Option<&[Vec<i32>]>) -> Vec<u8> {
        use crate::formats::{EXPRESS, HRA, MA};
        let kbps = self.info.kbps as u32;
        match self.info.stype {
            MA => {
                let mut f = match core { Some(c) if kbps > 0 => self.part(true, c, Some(self.frame_bytes(kbps) & !3)), _ => vec![] };
                f.extend(self.part(false, pcm, None));
                f
            }
            HRA => {
                let total = self.frame_bytes(kbps) & !3;
                let c = self.frame_bytes(1509).min(total * 3 / 4) & !3;
                let mut f = self.part(true, core.unwrap_or(pcm), Some(c));
                f.extend(self.part(false, pcm, Some(total - c)));
                f
            }
            EXPRESS => self.part(false, pcm, Some(self.frame_bytes(kbps) & !3)),
            _ => self.part(true, pcm, Some(self.frame_bytes(kbps) & !3)),
        }
    }
    fn decode(&self, frame: &[u8], core_only: bool) -> Result<Vec<Vec<i32>>, String> {
        check(frame)?;
        let (core, n) = part_len(frame).ok_or("sync word missing")?;
        if core && !core_only && frame.len() > n { return self.decode_part(&frame[n..], false); }
        self.decode_part(&frame[..n], core)
    }
}
