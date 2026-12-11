//! Dolby Digital Plus with Atmos, written from the published standards only:
//! ETSI TS 103 420 (object audio: OAMD and joint object coding) and ETSI TS 102 366 (E-AC-3; annex E, annex H).
//!
//! FFmpeg makes an ordinary 5.1 E-AC-3 stream. For every frame this module works out how each object can be
//! rebuilt from those five channels, and stores that, with where each object stands, in the frame's skip field.
use std::sync::LazyLock;

pub const FRAME: usize = 1536;
/// How far FFmpeg's E-AC-3 runs behind its input, in samples.
const DELAY: i64 = 256;
const QMF: usize = 64;

// ---------- bits ----------
#[derive(Default, Clone)]
pub struct Bits { pub v: Vec<u8>, pub n: usize }
impl Bits {
    pub fn put(&mut self, n: usize, v: u32) {
        for i in (0..n).rev() {
            if self.n % 8 == 0 { self.v.push(0); }
            if v >> i & 1 == 1 { self.v[self.n / 8] |= 0x80 >> (self.n % 8); }
            self.n += 1;
        }
    }
    fn align(&mut self) { while self.n % 8 != 0 { self.put(1, 0); } }
    fn add(&mut self, from: &[u8], start: usize, end: usize) { for i in start..end { self.put(1, (from[i / 8] >> (7 - i % 8) & 1) as u32); } }
    /// TS 102 366 H.2.2.2.1: groups of n bits, each followed by "there is more".
    pub fn variable(&mut self, n: usize, mut v: u32) {
        let mut groups = 1;
        while v >= 1 << (n * groups) { v -= 1 << (n * groups); groups += 1; }
        for g in (0..groups).rev() { self.put(n, v >> (n * g) & ((1 << n) - 1)); self.put(1, (g > 0) as u32); }
    }
}
pub struct Reader<'a> { pub v: &'a [u8], pub at: usize }
impl Reader<'_> {
    pub fn get(&mut self, n: usize) -> u32 { (0..n).fold(0, |a, _| { let b = self.v.get(self.at / 8).map_or(0, |x| x >> (7 - self.at % 8) & 1); self.at += 1; a << 1 | b as u32 }) }
    fn skip(&mut self, n: usize) { self.at += n; }
    pub fn flag(&mut self) -> bool { self.get(1) == 1 }
    pub fn variable(&mut self, n: usize) -> u32 { let mut v = 0; loop { v += self.get(n); if !self.flag() { return v; } v = (v << n) + (1 << n); } }
}

// ---------- joint object coding ----------
/// How finely a frame's parameters are stored: band count index (table 50) and quantizer index (table 51). Best first.
const GRADES: [(u32, u32); 5] = [(7, 1), (7, 0), (5, 0), (2, 0), (0, 0)];
/// First QMF subband of each of the 23 parameter bands (table 54).
const BAND23: [usize; 23] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16, 18, 20, 23, 26, 30, 35, 41, 48];
/// The 12- and 5-band mappings, per 23-band band (table 54).
const TO12: [usize; 23] = [0, 1, 2, 3, 4, 4, 5, 5, 6, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 10, 11, 11, 11];
const TO5: [usize; 23] = [0, 1, 1, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4];
pub fn bands(idx: u32) -> usize { [1, 3, 5, 7, 9, 12, 15, 23][idx as usize] }
fn band_of(idx: u32, b23: usize) -> usize { match idx { 7 => b23, 5 => TO12[b23], 2 => TO5[b23], _ => 0 } }
fn levels(quant: u32) -> i32 { if quant == 0 { 96 } else { 192 } }
pub fn step(quant: u32) -> f64 { 820.0 / (4096.0 * (1 + quant) as f64) }

/// Annex A.1's two code trees for full matrices. A negative entry -k is the value k-1.
pub fn tree(quant: u32) -> &'static [[i16; 2]] { if quant == 0 { &crate::joc_tables::COARSE } else { &crate::joc_tables::FINE } }
fn codes(quant: u32) -> &'static [(u32, usize)] {
    static C: LazyLock<[Vec<(u32, usize)>; 2]> = LazyLock::new(|| [0, 1].map(|q| {
        let t = tree(q);
        let mut out = vec![(0, 0); levels(q) as usize];
        let mut stack = vec![(0usize, 0u32, 0usize)];
        while let Some((node, code, len)) = stack.pop() {
            for bit in 0..2 {
                let (next, c) = (t[node][bit], code << 1 | bit as u32);
                if next < 0 { out[(-next - 1) as usize] = (c, len + 1); } else { stack.push((next as usize, c, len + 1)); }
            }
        }
        out
    }));
    &C[quant as usize]
}

/// One object's matrix: how much of each 5.1 channel (L R C Ls Rs) rebuilds it, in each of the 23 bands.
pub type Matrix = [[f64; 5]; 23];
/// The joc() payload. `energy` weighs bands that share a parameter.
fn joc_payload(objects: &[Matrix], energy: &[f64; 23], seq: u32, (band_idx, quant): (u32, u32)) -> Vec<u8> {
    let (n, half, count) = (levels(quant), levels(quant) / 2, bands(band_idx));
    let mut b = Bits::default();
    b.put(3, 0); // a 5.1 mix
    b.put(6, objects.len() as u32 - 1);
    b.put(3, 0);
    b.put(8, 0); // clip gain 1
    b.put(10, seq);
    for _ in objects { b.put(1, 1); b.put(3, band_idx); b.put(1, 0); b.put(1, quant); b.put(2, 0); }
    for m in objects {
        for ch in 0..5 {
            let mut last = half;
            for pb in 0..count {
                let (mut sum, mut w) = (0.0, 0.0);
                for k in (0..23).filter(|k| band_of(band_idx, *k) == pb) { sum += m[k][ch] * energy[k]; w += energy[k]; }
                let v = if w > 0.0 { sum / w } else { 0.0 };
                let q = ((v / step(quant)).round() as i32 + half).clamp(0, n - 1);
                let (code, len) = codes(quant)[(q - last).rem_euclid(n) as usize];
                b.put(len, code);
                last = q;
            }
        }
    }
    b.align();
    b.v
}

// ---------- object positions ----------
/// The object_audio_metadata_payload(): the LFE, then objects at fixed places (left to right, back to front, floor to ceiling; -1 to 1, height from 0).
fn oamd_payload(places: &[[f32; 3]]) -> Vec<u8> {
    let mut e = Bits::default();
    e.put(1, 0); // keep if unknown
    e.put(2, 0); // from the frame's first sample
    e.put(3, 0); // one update
    e.put(6, 0);
    e.put(2, 2); // glide over the whole frame; some players ignore a place without a glide
    e.put(1, 1);
    e.put(5, 0b00010); // the LFE: active, 0 dB, normal priority, nothing more
    for p in places {
        let at = |v: f32, top: f32| (v.clamp(0.0, 1.0) * top).round() as u32;
        e.put(4, 0b0001); // active, 0 dB, normal priority
        e.put(6, at((p[0] + 1.0) / 2.0, 62.0));
        e.put(6, at((1.0 - p[1]) / 2.0, 62.0));
        e.put(1, 1);
        e.put(4, at(p[2], 15.0));
        e.put(1, 0); // inside the room
        e.put(4, 0b0001); // every zone, height allowed
        e.put(2, 0); // a point
        e.put(1, 0); // not tied to the screen
        e.put(1, 0); // not snapped to a speaker
        e.put(1, 0);
    }
    e.align();
    let mut b = Bits::default();
    b.put(2, 0);
    b.put(5, places.len() as u32); // objects with the LFE, less one
    b.put(2, 0b11); // only objects, and an LFE
    b.put(1, 0);
    b.put(4, 1);
    b.put(4, 1); // an object element
    b.variable(4, e.v.len() as u32 - 1);
    b.add(&e.v, 0, e.n);
    b.align();
    b.v
}

// ---------- packing into frames ----------
/// The EMDF container with both payloads (annex H), sync word included.
fn container(oamd: &[u8], joc: &[u8]) -> Vec<u8> {
    let mut b = Bits::default();
    b.put(2, 0);
    b.put(3, 0); // no signing key
    for (id, p) in [(11, oamd), (14, joc)] {
        b.put(5, id);
        b.put(2, 0); // whole frame
        b.put(1, 1);
        b.variable(2, 0); // both in group 0
        b.put(1, 1);
        b.put(8, 0);
        b.put(1, 0);
        b.put(1, 1); // aligned with the frame
        b.put(2, 0);
        b.put(7, 0);
        b.variable(8, p.len() as u32);
        b.add(p, 0, p.len() * 8);
    }
    b.put(5, 0);
    // Protection: a plain checksum. Dolby's own equipment wants a signature only Dolby can make.
    let sum = crc32fast::hash(&b.v);
    b.put(2, 0b10);
    b.put(2, 0);
    b.put(32, sum);
    b.align();
    let mut o = vec![0x58, 0x38];
    o.extend((b.v.len() as u16).to_be_bytes());
    o.extend(b.v);
    o
}
/// What has to be known about a frame to add to it: positions in bits.
struct Map { addbsi: usize, skip_flag: usize, /** Where each block's skip field goes. */ skips: Vec<usize>, /** Data already there. */ data: Option<(usize, usize)> }
/// First mantissa of each band (table 6.12).
const BAND: [usize; 51] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 31, 34, 37, 40, 43, 46, 49, 55, 61, 67, 73, 79, 85, 97, 109, 121, 133, 157, 181, 205, 229, 253];
/// The mantissa sizes of one channel (clause 6.2.2): how many of each kind, by bit allocation pointer.
fn allocate(exp: &[u8], snr: i32, count: &mut [usize; 16]) {
    const BAP: [u8; 64] = [0, 1, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14, 14, 14, 14, 14, 14, 14, 14, 15, 15, 15, 15, 15, 15, 15, 15, 15];
    // The values E-AC-3 uses when a frame doesn't give its own.
    let (sdecay, fdecay, sgain, knee, floor, fgain) = (0x13, 0x53, 0x4d8, 0x900, -2048, 0x280);
    let end = exp.len();
    let psd: Vec<i32> = exp.iter().map(|e| 3072 - ((*e as i32) << 7)).collect();
    let bands = BAND.partition_point(|b| *b < end);
    let mut bp: Vec<i32> = (0..bands).map(|b| psd[BAND[b] + 1..BAND[b + 1].min(end)].iter().fold(psd[BAND[b]], |a, v| {
        a.max(*v) + crate::joc_tables::LOG_ADD.get(((a - v).abs() >> 1) as usize).copied().unwrap_or(0)
    })).collect();
    bp.push(0);
    let low = |a: i32, b0: i32, b1: i32, bin: usize| if bin < 20 {
        if b0 + 256 == b1 { if bin < 7 { 384 } else { 320 } } else if b0 > b1 { (a - 64).max(0) } else { a }
    } else { (a - 128).max(0) };
    let lfe = bands == 7;
    let mut ex = vec![0; bands];
    let mut lc = low(0, bp[0], bp[1], 0);
    ex[0] = bp[0] - fgain - lc;
    lc = low(lc, bp[1], bp[2], 1);
    ex[1] = bp[1] - fgain - lc;
    let (mut fast, mut slow, mut begin) = (0, 0, 7);
    for b in 2..7 {
        let last = lfe && b == 6;
        if !last { lc = low(lc, bp[b], bp[b + 1], b); }
        (fast, slow) = (bp[b] - fgain, bp[b] - sgain);
        ex[b] = fast - lc;
        if !last && bp[b] <= bp[b + 1] { begin = b + 1; break; }
    }
    for b in begin..bands {
        if b < 22 && !(lfe && b == 6) { lc = low(lc, bp[b], bp[b + 1], b); }
        fast = (fast - fdecay).max(bp[b] - fgain);
        slow = (slow - sdecay).max(bp[b] - sgain);
        ex[b] = (if b < 22 { fast - lc } else { fast }).max(slow);
    }
    for b in 0..bands {
        if bp[b] < knee { ex[b] += (knee - bp[b]) >> 2; }
        let mask = ((ex[b].max(crate::joc_tables::HEARING[b]) - snr - floor).max(0) & 0x1fe0) + floor;
        for v in &psd[BAND[b]..BAND[b + 1].min(end)] { count[BAP[((v - mask) >> 5).clamp(0, 63) as usize] as usize] += 1; }
    }
}
/// Reads a frame's structure: annex E, for the kind of frame FFmpeg makes without coupling.
fn map(f: &[u8]) -> Result<Map, String> {
    let odd = || "FFmpeg made a kind of E-AC-3 frame this program doesn't know".to_string();
    let addbsi = addbsi_at(f)?;
    let acmod = (f[4] >> 1 & 7) as usize;
    if f[4] >> 4 != 3 { return Err(odd()); } // 48 kHz, six blocks
    let (chans, lfe) = ([2, 1, 2, 3, 3, 4, 4, 5][acmod], f[4] & 1 == 1);
    let mut r = Reader { v: f, at: addbsi };
    if r.flag() { let n = r.get(6) as usize; r.skip((n + 1) * 8); }
    // The frame's own settings.
    let per_block = r.flag();
    if r.flag() || r.get(2) != 0 || r.flag() { return Err(odd()); }
    let (switches, dither) = (r.flag(), r.flag());
    if r.get(3) != 0 { return Err(odd()); }
    let skip_flag = r.at;
    let has_skip = r.flag();
    if r.flag() { return Err(odd()); }
    if acmod > 1 {
        if r.flag() { return Err(odd()); }
        for _ in 1..6 { if r.flag() && r.flag() { return Err(odd()); } }
    }
    let mut plan = vec![[0u8; 6]; chans];
    if per_block { for b in 0..6 { for p in plan.iter_mut() { p[b] = r.get(2) as u8; } } }
    else { for p in plan.iter_mut() { *p = crate::joc_tables::STRATEGIES[r.get(5) as usize]; } }
    let low: Vec<bool> = (0..6).map(|_| lfe && r.flag()).collect();
    r.skip(5 * chans);
    let snr = (((r.get(6) as i32 - 15) << 4) + r.get(4) as i32) << 2;
    if r.flag() { return Err(odd()); }
    // The blocks.
    let mut exps: Vec<Vec<u8>> = vec![vec![]; chans + lfe as usize];
    let (mut skips, mut data) = (vec![], None);
    for b in 0..6 {
        if switches { r.skip(chans); }
        if dither { r.skip(chans); }
        if r.flag() { r.skip(8); }
        if (b == 0 || r.flag()) && r.flag() { return Err(odd()); } // spectral extension
        if acmod == 2 && (b == 0 || r.flag()) { r.skip(4); }
        let ends: Vec<usize> = (0..chans).map(|c| if plan[c][b] != 0 { 37 + 3 * (r.get(6) as usize + 12) } else { exps[c].len() }).collect();
        let read = |r: &mut Reader, end: usize, step: usize| -> Vec<u8> {
            let mut now = r.get(4) as i32;
            let mut v = vec![now as u8];
            while v.len() < end {
                let g = r.get(7) as i32;
                for d in [g / 25, g / 5 % 5, g % 5] { now += d - 2; for _ in 0..step { v.push(now.clamp(0, 24) as u8); } }
            }
            v.truncate(end);
            v
        };
        for c in 0..chans {
            if plan[c][b] != 0 { if ends[c] > 253 { return Err(odd()); } exps[c] = read(&mut r, ends[c], [0, 1, 2, 4][plan[c][b] as usize]); r.skip(2); }
        }
        if low[b] { exps[chans] = read(&mut r, 7, 1); }
        if r.flag() { r.skip(10); }
        skips.push(r.at);
        if has_skip && r.flag() { let n = r.get(9) as usize * 8; data = Some((r.at, n)); r.skip(n); }
        let mut n = [0usize; 16];
        for e in &exps { if e.len() < 7 { return Err(odd()); } allocate(e, snr, &mut n); }
        r.skip(n[1].div_ceil(3) * 5 + n[2].div_ceil(3) * 7 + n[3] * 3 + n[4].div_ceil(2) * 7 + (5..16).map(|k| n[k] * [4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16][k - 5]).sum::<usize>());
        if r.at > f.len() * 8 - 18 { return Err(odd()); }
    }
    Ok(Map { addbsi, skip_flag, skips, data })
}
/// Bit position of addbsie in a frame (annex E.1.2.2).
fn addbsi_at(f: &[u8]) -> Result<usize, String> {
    let mut r = Reader { v: f, at: 16 };
    let kind = r.get(2);
    r.skip(14);
    let fscod = r.get(2);
    let blocks = r.get(2);
    let (acmod, lfe) = (r.get(3), r.flag());
    r.skip(10);
    if fscod == 3 || kind != 0 || acmod == 0 { return Err("an unexpected kind of E-AC-3 stream".into()); }
    if r.flag() { r.skip(8); }
    if r.flag() {
        if acmod > 2 { r.skip(2); }
        if acmod & 1 == 1 && acmod > 2 { r.skip(6); }
        if acmod & 4 != 0 { r.skip(6); }
        if lfe && r.flag() { r.skip(5); }
        if r.flag() { r.skip(6); }
        if r.flag() { r.skip(6); }
        match r.get(2) { 0 => {} 1 => r.skip(5), 2 => r.skip(12), _ => return Err("unsupported mixing data".into()) }
        if acmod < 2 && r.flag() { r.skip(14); }
        if r.flag() {
            if blocks == 0 { r.skip(5); } else { for _ in 0..[1, 2, 3, 6][blocks as usize] { if r.flag() { r.skip(5); } } }
        }
    }
    if r.flag() {
        r.skip(5);
        if acmod == 2 { r.skip(4); }
        if acmod >= 6 { r.skip(2); }
        if r.flag() { r.skip(8); }
        r.skip(1);
    }
    if blocks != 3 { r.skip(1); }
    Ok(r.at)
}
fn crc(b: &[u8]) -> u16 {
    b.iter().fold(0u16, |mut c, x| {
        c ^= (*x as u16) << 8;
        for _ in 0..8 { c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 }; }
        c
    })
}
/// Adds a container to a frame, making it exactly `size` bytes. None if it doesn't fit.
fn rebuild(f: &[u8], objects: usize, emdf: &[u8], size: usize) -> Result<Option<Vec<u8>>, String> {
    let m = map(f)?;
    if (Reader { v: f, at: m.addbsi }).flag() || (Reader { v: f, at: m.skip_flag }).flag() { return Err("the E-AC-3 stream already has an extension".into()); }
    if emdf.len() > 511 { return Ok(None); }
    let mut b = Bits::default();
    b.add(f, 0, m.addbsi);
    b.put(1, 1);
    b.put(6, 1); // two bytes follow: the Atmos mark, and how many objects
    b.put(8, 1);
    b.put(8, objects as u32);
    b.add(f, m.addbsi + 1, m.skip_flag);
    b.put(1, 1);
    let mut at = m.skip_flag + 1;
    for (k, p) in m.skips.iter().enumerate() {
        b.add(f, at, *p);
        at = *p;
        // The container goes in the first block's skip field; the others have none.
        b.put(1, (k == 0) as u32);
        if k == 0 { b.put(9, emdf.len() as u32); b.add(emdf, 0, emdf.len() * 8); }
    }
    let end = f.len() * 8 - 18;
    let want = size * 8 - 18;
    b.add(f, at, end);
    if b.n > want { return Ok(None); }
    while b.n < want { b.put(1, 0); }
    b.put(2, 0);
    let mut o = b.v;
    let words = size as u32 / 2 - 1;
    o[2] = o[2] & 0xF8 | (words >> 8) as u8;
    o[3] = words as u8;
    // The bit before the checksum exists so that the checksum can never look like a sync word.
    let mut sum = crc(&o[2..]);
    if sum == 0x0B77 { let k = o.len() - 1; o[k] |= 1; sum = crc(&o[2..]); }
    o.extend(sum.to_be_bytes());
    Ok(Some(o))
}

// ---------- analysis ----------
const FFT: usize = 2048;
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 { j ^= bit; bit >>= 1; }
        j |= bit;
        if i < j { re.swap(i, j); im.swap(i, j); }
    }
    let mut len = 2;
    while len <= n {
        let (wr, wi) = { let a = -std::f64::consts::TAU / len as f64; (a.cos(), a.sin()) };
        for s in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in s..s + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * cr - im[m] * ci, re[m] * ci + im[m] * cr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                (re[k], im[k]) = (re[k] + tr, im[k] + ti);
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len *= 2;
    }
}
fn spectrum(x: &[f64]) -> Vec<(f64, f64)> {
    let mut re: Vec<f64> = x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FFT as f64).cos())).collect();
    let mut im = vec![0.0; FFT];
    fft(&mut re, &mut im);
    re.into_iter().zip(im).take(FFT / 2).collect()
}
/// Solves a 5 x 5 system whose matrix is symmetric and positive.
fn solve(mut a: [[f64; 5]; 5], mut y: [f64; 5]) -> [f64; 5] {
    for i in 0..5 {
        let p = (i..5).max_by(|p, q| a[*p][i].abs().total_cmp(&a[*q][i].abs())).unwrap();
        a.swap(i, p);
        y.swap(i, p);
        if a[i][i].abs() < 1e-12 { continue; }
        for r in i + 1..5 {
            let k = a[r][i] / a[i][i];
            for c in i..5 { a[r][c] -= k * a[i][c]; }
            y[r] -= k * y[i];
        }
    }
    let mut x = [0.0; 5];
    for i in (0..5).rev() {
        let s: f64 = (i + 1..5).map(|c| a[i][c] * x[c]).sum();
        x[i] = if a[i][i].abs() < 1e-12 { 0.0 } else { (y[i] - s) / a[i][i] };
    }
    x
}
/// The samples `analyze` wants for frame `i`: where they start, and how many.
pub fn span(i: u64) -> (i64, usize) {
    // A frame's parameters are reached at its end, so they describe the sound around that moment.
    ((i as i64 + 1) * FRAME as i64 - DELAY - 1792, 3584)
}
/// How to rebuild each object from the 5.1 mix (without its LFE), by least squares in every band.
pub fn analyze(objects: &[Vec<f64>], mix: &[Vec<f64>; 5]) -> (Vec<Matrix>, [f64; 23]) {
    let (mut xx, mut sx) = ([[[0.0; 5]; 5]; 23], vec![[[0.0; 5]; 23]; objects.len()]);
    for at in (0..=mix[0].len() - FFT).step_by(512) {
        let x: Vec<_> = mix.iter().map(|c| spectrum(&c[at..at + FFT])).collect();
        let s: Vec<_> = objects.iter().map(|c| spectrum(&c[at..at + FFT])).collect();
        for k in 0..FFT / 2 {
            let sb = k * QMF / (FFT / 2);
            let b = BAND23.partition_point(|f| *f <= sb) - 1;
            let dot = |a: (f64, f64), b: (f64, f64)| a.0 * b.0 + a.1 * b.1;
            for i in 0..5 {
                for j in 0..5 { xx[b][i][j] += dot(x[i][k], x[j][k]); }
                for (o, s) in s.iter().enumerate() { sx[o][b][i] += dot(s[k], x[i][k]); }
            }
        }
    }
    let mut energy = [0.0; 23];
    for (e, m) in energy.iter_mut().zip(&mut xx) {
        *e = (0..5).map(|i| m[i][i]).sum::<f64>();
        for i in 0..5 { m[i][i] += *e * 1e-4 + 1e-9; }
    }
    let m = sx.iter().map(|o| std::array::from_fn(|b| solve(xx[b], o[b]))).collect();
    (m, energy)
}
/// One finished frame.
pub fn frame(core: &[u8], places: &[[f32; 3]], m: &[Matrix], energy: &[f64; 23], i: u64, size: usize) -> Result<Vec<u8>, String> {
    let seq = if i < 1024 { i } else { (i - 1) % 1023 + 1 } as u32;
    let oamd = oamd_payload(places);
    for g in GRADES {
        if let Some(f) = rebuild(core, places.len() + 1, &container(&oamd, &joc_payload(m, energy, seq, g)), size)? { return Ok(f); }
    }
    Err("there isn't enough room for the objects at this bit rate".into())
}

/// How a channel is shared among L R C Ls Rs for listeners without Atmos.
pub fn to_five(c: &str) -> [f64; 5] {
    const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
    match c {
        "L" => [1.0, 0.0, 0.0, 0.0, 0.0], "R" => [0.0, 1.0, 0.0, 0.0, 0.0], "C" => [0.0, 0.0, 1.0, 0.0, 0.0],
        "Ls" => [0.0, 0.0, 0.0, 1.0, 0.0], "Rs" => [0.0, 0.0, 0.0, 0.0, 1.0],
        "Lss" | "Lsr" => [0.0, 0.0, 0.0, H, 0.0], "Rss" | "Rsr" => [0.0, 0.0, 0.0, 0.0, H],
        "Cs" | "S" => [0.0, 0.0, 0.0, H, H], "Lw" => [H, 0.0, 0.0, H, 0.0], "Rw" => [0.0, H, 0.0, 0.0, H],
        "Lh" => [H, 0.0, 0.0, 0.0, 0.0], "Rh" => [0.0, H, 0.0, 0.0, 0.0], "Ch" => [0.0, 0.0, H, 0.0, 0.0],
        "Lhs" => [0.0, 0.0, 0.0, H, 0.0], "Rhs" => [0.0, 0.0, 0.0, 0.0, H],
        _ => [0.5, 0.5, 0.0, 0.5, 0.5],
    }
}

// ---------- reading back ----------
/// What a frame says about its objects.
#[derive(Debug, Default)]
pub struct Found { pub complexity: u32, pub places: Vec<[f32; 3]>, pub matrices: Vec<Vec<[f64; 5]>>, pub seq: u32 }
/// Reads a frame's objects back, as a decoder would. For checking what was written; knows only what this module writes.
pub fn read(f: &[u8]) -> Result<Found, String> {
    if crc(&f[2..]) != 0 { return Err("checksum".into()); }
    let mut r = Reader { v: f, at: addbsi_at(f)? };
    if !r.flag() || r.get(6) != 1 || r.get(8) != 1 { return Err("no Atmos mark".into()); }
    let mut out = Found { complexity: r.get(8), ..Default::default() };
    let Some((at, len)) = map(f)?.data else { return Err("no skip field".into()) };
    let mut r = Reader { v: f, at };
    if r.get(16) != 0x5838 { return Err("no container".into()); }
    if (r.get(16) as usize + 4) * 8 != len { return Err("container length".into()); }
    r.skip(5);
    loop {
        let id = r.get(5);
        if id == 0 { break; }
        if r.flag() || r.flag() || !r.flag() { return Err("payload settings".into()); }
        r.variable(2);
        if r.flag() { r.skip(8); }
        if r.flag() || !r.flag() { return Err("payload settings".into()); }
        r.skip(9);
        let n = r.variable(8) as usize;
        let body: Vec<u8> = (0..n).map(|_| r.get(8) as u8).collect();
        let mut p = Reader { v: &body, at: 0 };
        match id {
            11 => {
                p.skip(2);
                let n = p.get(5);
                if p.get(2) != 3 || p.flag() || p.get(4) != 1 || p.get(4) != 1 { return Err("object metadata".into()); }
                let size = (p.variable(4) as usize + 1) * 8;
                let end = p.at + size;
                p.skip(1 + 2 + 3 + 6 + 2 + 1 + 5);
                for _ in 0..n {
                    p.skip(4);
                    let (x, y, up, z) = (p.get(6), p.get(6), p.flag(), p.get(4));
                    p.skip(10);
                    out.places.push([x as f32 / 31.0 - 1.0, 1.0 - y as f32 / 31.0, z as f32 / if up { 15.0 } else { -15.0 }]);
                }
                if p.at > end || end > body.len() * 8 { return Err("object metadata length".into()); }
            }
            14 => {
                p.skip(3);
                let n = p.get(6) + 1;
                p.skip(11);
                out.seq = p.get(10);
                let set: Vec<(u32, u32)> = (0..n).map(|_| { p.skip(1); let b = p.get(3); p.skip(1); let q = p.get(1); p.skip(2); (b, q) }).collect();
                for (b, q) in set {
                    let mut m = vec![[0.0; 5]; bands(b)];
                    for ch in 0..5 {
                        let mut last = levels(q) / 2;
                        for row in m.iter_mut() {
                            let mut node = 0i16;
                            loop { node = tree(q)[node as usize][p.get(1) as usize]; if node < 0 { break; } if p.at > body.len() * 8 { return Err("objects cut short".into()); } }
                            last = (last + (-node - 1) as i32) % levels(q);
                            row[ch] = (last - levels(q) / 2) as f64 * step(q);
                        }
                    }
                    out.matrices.push(m);
                }
                if p.at > body.len() * 8 || body.len() * 8 - p.at > 7 { return Err("object data length".into()); }
            }
            _ => return Err("unknown payload".into()),
        }
    }
    Ok(out)
}
