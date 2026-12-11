//! Real DTS-HD Master Audio frames, written from the published standard (ETSI TS 102 114).
//!
//! Each frame is an extension substream holding lossless audio that stands on its own, so cutting and
//! joining frames never disturbs it. A DTS core frame, when there is one, goes in front.
use crate::codec::{part_len, W};

const XLL_SYNC: u32 = 0x41A2_9547;
const SIZE_BITS: u32 = 20;
const SEG_LOG2: u32 = 7;
const SEG: usize = 1 << SEG_LOG2;

/// Speaker number in the lossless header, and its group in the substream header.
fn speaker(c: &str) -> (u32, u32) {
    match c {
        "C" => (0, 0), "L" | "Lt" => (1, 1), "R" | "Rt" => (2, 1), "Ls" => (3, 2), "Rs" => (4, 2), "LFE" => (5, 3), "Cs" | "S" => (6, 4),
        "Lsr" => (7, 6), "Rsr" => (8, 6), "Lss" => (9, 11), "Rss" => (10, 11), "Lh" => (13, 5), "Ch" => (14, 7), "Rh" => (15, 5),
        "Lw" => (17, 10), "Rw" => (18, 10), "Oh" => (19, 8), "Lhs" => (20, 13), "Rhs" => (21, 13),
        _ => (0, 0),
    }
}
/// The order channels are stored in: position k holds input channel order[k].
fn order(names: &[&str]) -> Vec<usize> {
    let mut v: Vec<usize> = (0..names.len()).collect();
    v.sort_by_key(|i| speaker(names[*i]).0);
    v
}
fn crc16(b: &[u8]) -> u16 {
    b.iter().fold(0xffff, |mut c: u16, x| {
        c ^= (*x as u16) << 8;
        for _ in 0..8 { c = if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }; }
        c
    })
}
/// Pads a header so that it ends with its checksum at a byte boundary, and returns its length in bytes.
fn seal(mut b: Vec<u8>, from: usize) -> Vec<u8> {
    let c = crc16(&b[from..]);
    b.extend(c.to_be_bytes());
    b
}
fn zigzag(v: i64) -> u64 { ((v << 1) ^ (v >> 63)) as u64 }

/// One channel's segment: the Rice parameter (None = all zero) that packs it best.
fn rice(z: &[u64]) -> Option<u32> {
    let top = *z.iter().max().unwrap();
    if top == 0 { return None; }
    // The unary part may not reach 128.
    let least = (64 - top.leading_zeros()).saturating_sub(6);
    (least..=least.max(26)).min_by_key(|k| z.iter().map(|v| (v >> k) + 1 + *k as u64).sum::<u64>())
}

/// The lossless part of a frame. `pcm` is 24-bit; 16-bit streams carry their top 16 bits.
pub fn pack(names: &[&str], pcm: &[Vec<i32>], fs: u32, bits: u16) -> Vec<u8> {
    let n = pcm[0].len();
    assert!(n % SEG == 0 && n.is_power_of_two() && pcm.len() <= 8);
    let ord = order(names);
    let segs = n / SEG;
    let depth = if bits == 16 { 16 } else { 24 };
    let nabits = if depth > 16 { 5 } else { 4 };
    // Fixed prediction: the order with the smallest differences.
    let mut orders = vec![];
    let mut res: Vec<Vec<u64>> = vec![];
    for &c in &ord {
        let mut x: Vec<i64> = pcm[c].iter().map(|v| (*v >> (24 - depth)) as i64).collect();
        let (mut best, mut cost, mut k) = (x.clone(), u64::MAX, 0);
        for o in 0..4 {
            let s = x.iter().map(|v| v.unsigned_abs()).sum();
            if s < cost { cost = s; best = x.clone(); k = o; }
            for i in (1..n).rev() { x[i] -= x[i - 1]; }
        }
        orders.push(k);
        res.push(best.into_iter().map(zigzag).collect());
    }
    // Audio segments.
    let mut sizes = vec![];
    let mut data = vec![];
    for s in 0..segs {
        let mut w = W::default();
        let part: Vec<&[u64]> = res.iter().map(|r| &r[s * SEG..(s + 1) * SEG]).collect();
        let k: Vec<Option<u32>> = part.iter().map(|p| rice(p)).collect();
        if s > 0 { w.put(0, 1); }
        w.put(0, 1);
        for x in &k { match x { Some(_) => w.put(0b10, 2), None => w.put(0, 1) } }
        for x in &k {
            if s == 0 { w.put(0, nabits); }
            w.put(x.unwrap_or(0) as u64, nabits);
        }
        for (p, x) in part.iter().zip(&k) {
            if let Some(k) = x {
                for v in p.iter() {
                    let q = (v >> k) as u32;
                    for _ in 0..q / 32 { w.put(0, 32); }
                    w.put(0, q % 32);
                    w.put(1, 1);
                    w.put(*v, *k);
                }
            }
        }
        let b = w.end();
        sizes.push(b.len());
        data.extend(b);
    }
    // Channel set header.
    let mask = ord.iter().fold(0u64, |m, c| m | 1 << speaker(names[*c]).0);
    let nch = ord.len() as u32;
    let mut h = W::default();
    h.put(0, 10);
    h.put(nch as u64 - 1, 4);
    h.put((1 << nch) - 1, nch);
    h.put(depth as u64 - 1, 5);
    h.put(depth as u64 - 1, 5);
    h.put(match fs { 44100 => 8, 96000 => 13, 88200 => 9, _ => 12 }, 4);
    h.put(0, 4);
    h.put(0b1, 1); // primary set
    h.put(0, 1); // no downmix coefficients
    h.put(1, 1); // part of the hierarchy
    h.put(1, 1); // speaker mask follows
    h.put(mask, 32);
    h.put(0, 1); // no channel decorrelation
    for _ in &ord { h.put(0, 4); }
    for o in &orders { h.put(*o as u64, 2); }
    let mut set = h.end();
    let len = set.len() as u16 + 1; // with checksum, minus one
    set[0] |= (len >> 2) as u8;
    set[1] |= (len << 6) as u8;
    let set = seal(set, 0);
    // Segment sizes.
    let mut nav = W::default();
    for s in &sizes { nav.put(*s as u64 - 1, 24); }
    let nav = seal(nav.end(), 0);
    // Frame header: 32+4+8+5+32+4+4+4+5+2+1+5 bits.
    let head_len = 14 + 2;
    let total = (head_len + set.len() + nav.len() + data.len()).next_multiple_of(4);
    let mut w = W::default();
    w.put(XLL_SYNC as u64, 32);
    w.put(0, 4);
    w.put(head_len as u64 - 1, 8);
    w.put(31, 5);
    w.put(total as u64 - 1, 32);
    w.put(0, 4);
    w.put(segs.trailing_zeros() as u64, 4);
    w.put(SEG_LOG2 as u64, 4);
    w.put(23, 5);
    w.put(0, 2);
    w.put(0, 1);
    w.put(31, 5);
    let mut o = w.end();
    o.resize(head_len - 2, 0);
    let mut o = seal(o, 4);
    o.extend(set);
    o.extend(nav);
    o.extend(data);
    o.resize(total, 0);
    o
}

/// Wraps lossless data in an extension substream.
pub fn substream(xll: &[u8], names: &[&str], fs: u32, bits: u16, dialnorm: i32, core: bool) -> Vec<u8> {
    let samples: u32 = 512 * (fs / if fs % 44100 == 0 { 44100 } else { 48000 });
    let groups = names.iter().fold(0u64, |m, c| m | 1 << speaker(c).1);
    // Asset description.
    let mut d = W::default();
    d.put(0, 9);
    d.put(0, 3);
    d.put(0, 3); // no type, language or text
    d.put(if bits == 16 { 15 } else { 23 }, 5);
    d.put(match fs { 44100 => 8, 88200 => 9, 96000 => 13, _ => 12 }, 4);
    d.put(names.len() as u64 - 1, 8);
    d.put(1, 1); // channels map to speakers
    if names.len() > 2 { d.put(0, 1); }
    if names.len() > 6 { d.put(0, 1); }
    d.put(1, 1);
    d.put(3, 2);
    d.put(groups, 16);
    d.put(0, 3);
    d.put(0, 1); // no dynamic range data
    d.put(1, 1);
    d.put((31 + dialnorm).clamp(0, 31) as u64, 5);
    if core { d.put(0, 2); d.put(0x201, 12); } else { d.put(1, 2); }
    d.put(xll.len() as u64 - 1, SIZE_BITS);
    d.put(1, 1); // a decoder can start here
    d.put(0, 4);
    d.put(0, 5);
    d.put(0, 1);
    d.put(0, SIZE_BITS);
    d.put(0, 3); // stream number
    d.put(0, 2);
    let mut desc = d.end();
    // Decoders skip what follows the known fields; this program keeps a checksum there.
    desc.extend(crc32fast::hash(xll).to_be_bytes());
    let l = desc.len() as u16 - 1;
    desc[0] |= (l >> 1) as u8;
    desc[1] |= (l << 7) as u8;

    let build = |header: usize, total: usize| {
        let mut w = W::default();
        w.put(crate::codec::EXT_SYNC as u64, 32);
        w.put(0, 8);
        w.put(0, 2);
        w.put(1, 1);
        w.put(header as u64 - 1, 12);
        w.put(total as u64 - 1, SIZE_BITS);
        w.put(1, 1);
        w.put(if fs % 44100 == 0 { 1 } else { 2 }, 2);
        w.put(samples as u64 / 512 - 1, 3);
        w.put(0, 1);
        w.put(0, 3);
        w.put(0, 3);
        w.put(1, 1); // one presentation, one asset
        w.put(1, 8);
        w.put(0, 1);
        w.put(xll.len() as u64 - 1, SIZE_BITS);
        for b in &desc { w.put(*b as u64, 8); }
        w.put(0, 1); // no core inside this substream
        let mut o = w.end();
        while (o.len() + 2) % 4 != 0 { o.push(0); }
        seal(o, 5)
    };
    let header = build(1, 1).len();
    let total = header + xll.len();
    let mut o = build(header, total);
    o.extend(xll);
    o
}

struct Bits<'a> { b: &'a [u8], p: usize }
impl Bits<'_> {
    fn get(&mut self, n: u32) -> Option<u64> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | (self.b.get(self.p >> 3)? >> (7 - (self.p & 7)) & 1) as u64;
            self.p += 1;
        }
        Some(v)
    }
}
/// Reads back the lossless audio of a frame made by `pack`. Not a general DTS decoder.
pub fn unpack(frame: &[u8], names: &[&str]) -> Result<Vec<Vec<i32>>, String> {
    let bad = || "this lossless frame could not be read".to_string();
    let (core, n) = part_len(frame).ok_or_else(bad)?;
    let ext = if core { frame.get(n..).ok_or_else(bad)? } else { frame };
    if ext.len() < 10 { return Err(bad()); }
    let mut h = Bits { b: ext, p: 43 };
    let header = h.get(12).ok_or_else(bad)? as usize + 1;
    let x = ext.get(header..).ok_or_else(bad)?;
    read(x, names).ok_or_else(bad)
}
fn read(x: &[u8], names: &[&str]) -> Option<Vec<Vec<i32>>> {
    let mut r = Bits { b: x, p: 0 };
    if r.get(32)? as u32 != XLL_SYNC { return None; }
    r.get(4)?;
    let head = r.get(8)? as usize + 1;
    let fb = r.get(5)? as u32 + 1;
    r.get(fb)?;
    if r.get(4)? != 0 { return None; }
    let segs = 1usize << r.get(4)?;
    if r.get(4)? as u32 != SEG_LOG2 || segs > 64 { return None; }
    if crc16(x.get(4..head)?) != 0 { return None; }
    let set_at = head * 8;
    r.p = set_at;
    let set_len = r.get(10)? as usize + 1;
    if crc16(x.get(head..head + set_len)?) != 0 { return None; }
    let nch = r.get(4)? as usize + 1;
    if nch != names.len() { return None; }
    r.get(nch as u32)?;
    let depth = r.get(5)? as u32 + 1;
    r.get(5 + 4 + 4 + 4 + 32 + 1)?;
    for _ in 0..nch { if r.get(4)? != 0 { return None; } }
    let mut orders = vec![];
    for _ in 0..nch { orders.push(r.get(2)?); }
    let nabits = if depth > 16 { 5 } else { 4 };
    r.p = (head + set_len) * 8;
    let mut sizes = vec![];
    for _ in 0..segs { sizes.push(r.get(24)? as usize + 1); }
    let mut at = head + set_len + segs * 3 + 2;
    let n = segs * SEG;
    let mut out = vec![Vec::with_capacity(n); nch];
    for (s, size) in sizes.iter().enumerate() {
        let mut r = Bits { b: x.get(at..at + size)?, p: 0 };
        at += size;
        if s > 0 { r.get(1)?; }
        r.get(1)?;
        let mut on = vec![];
        for _ in 0..nch { let f = r.get(1)? == 1; if f { r.get(1)?; } on.push(f); }
        let mut k = vec![];
        for _ in 0..nch { if s == 0 { r.get(nabits)?; } k.push(r.get(nabits)? as u32); }
        for c in 0..nch {
            for _ in 0..SEG {
                let mut v = 0u64;
                if on[c] {
                    while r.get(1)? == 0 { v += 1; }
                    v = v << k[c] | r.get(k[c])?;
                }
                out[c].push((v >> 1) as i64 ^ -((v & 1) as i64));
            }
        }
    }
    let ord = order(names);
    let mut pcm = vec![vec![]; nch];
    for (k, mut y) in out.into_iter().enumerate() {
        for _ in 0..orders[k] { for i in 1..n { y[i] += y[i - 1]; } }
        pcm[ord[k]] = y.into_iter().map(|v| (v << (24 - depth)) as i32).collect();
    }
    Some(pcm)
}
/// A frame's lossless part on its own, for comparing audio without the core.
pub fn lossless_part(frame: &[u8]) -> &[u8] {
    match part_len(frame) { Some((true, n)) if n < frame.len() => &frame[n..], _ => frame }
}
/// Checks the checksum kept in frames this program made.
pub fn check(frame: &[u8]) -> Result<(), String> {
    let x = lossless_part(frame);
    let go = || -> Option<bool> {
        if part_len(x)?.0 { return None; }
        let header = Bits { b: x, p: 43 }.get(12)? as usize + 1;
        let mut r = Bits { b: x, p: DESC_AT };
        let end = DESC_AT + (r.get(9)? as usize + 1) * 8;
        let want = Bits { b: x, p: end - 32 }.get(32)? as u32;
        Some(crc32fast::hash(x.get(header..)?) == want)
    };
    match go() { Some(true) => Ok(()), Some(false) => Err("lossless checksum failure".into()), None => Err("the lossless audio is missing".into()) }
}
/// Where the asset description starts, in bits.
const DESC_AT: usize = 118;

/// The codec behind streams made here as real DTS-HD Master Audio.
pub struct XllCodec { pub names: Vec<&'static str>, pub fs: u32, pub bits: u16, pub dialnorm: i32, pub core: bool }
impl crate::codec::FrameCodec for XllCodec {
    fn encode(&self, pcm: &[Vec<i32>], _: Option<&[Vec<i32>]>) -> Vec<u8> {
        let n: Vec<&str> = self.names.to_vec();
        substream(&pack(&n, pcm, self.fs, self.bits), &n, self.fs, self.bits, self.dialnorm, self.core)
    }
    fn decode(&self, frame: &[u8], _: bool) -> Result<Vec<Vec<i32>>, String> { unpack(frame, &self.names) }
}
