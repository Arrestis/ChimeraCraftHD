//! Which stream types, sample rates, layouts and bit rates go together.
//! Every rule here comes from the original's configuration library (see MECHANICS.md).
use serde::{Deserialize, Serialize};

pub const BD: u8 = 1;
pub const BD2: u8 = 2;
pub const DVD: u8 = 3;
pub const CD: u8 = 4;
pub const DECE: u8 = 5;

pub const EXPRESS: u8 = 1;
pub const DS: u8 = 2;
pub const DS9624: u8 = 3;
pub const ES: u8 = 4;
pub const HRA: u8 = 5;
pub const MA: u8 = 6;

pub fn dest_label(d: u8) -> &'static str {
    ["", "Blu-ray Disc (.dtshd)", "Blu-ray Disc Secondary Audio (.dtshd)", "DVD (.cpt)", "DTS Music Disc (.wav)", "Digital Delivery (.dtshd)"][d as usize]
}
pub fn dest_ext(d: u8) -> &'static str { match d { DVD => "cpt", CD => "wav", _ => "dtshd" } }
pub fn type_label(t: u8) -> &'static str {
    ["", "DTS Express", "DTS Digital Surround", "DTS Digital Surround | 96/24", "DTS Digital Surround | ES", "DTS-HD High Resolution Audio", "DTS-HD Master Audio"][t as usize]
}

pub struct Layout { pub id: u8, pub label: &'static str, pub ch: &'static [&'static str] }
macro_rules! lay { ($($id:literal $label:literal [$($c:literal),*];)*) => { &[$(Layout { id: $id, label: $label, ch: &[$($c),*] }),*] } }
pub static LAYOUTS: &[Layout] = lay! {
    1 "1.0 - C (Express)" ["C"];
    2 "2.0 - L, R (Express)" ["L","R"];
    3 "5.1 - L, R, C, LFE, Ls, Rs (Express)" ["L","R","C","LFE","Ls","Rs"];
    4 "1.0 - C" ["C"];
    5 "1.1 - C, LFE" ["C","LFE"];
    6 "2.0 - Lt, Rt" ["Lt","Rt"];
    7 "2.0 - L, R" ["L","R"];
    8 "2.1 - Lt, Rt, LFE" ["Lt","Rt","LFE"];
    9 "2.1 - L, R, LFE" ["L","R","LFE"];
    10 "3.0 - L, R, S" ["L","R","S"];
    11 "3.0 - L, C, R" ["L","C","R"];
    12 "3.1 - L, R, S, LFE" ["L","R","S","LFE"];
    13 "3.1 - L, C, R, LFE" ["L","C","R","LFE"];
    14 "4.0 - L, C, R, S" ["L","C","R","S"];
    15 "4.0 - L, R, Ls, Rs" ["L","R","Ls","Rs"];
    16 "4.1 - L, C, R, S, LFE" ["L","C","R","S","LFE"];
    17 "4.1 - L, R, Ls, Rs, LFE" ["L","R","Ls","Rs","LFE"];
    18 "5.0 - L, R, C, Ls, Rs" ["L","R","C","Ls","Rs"];
    19 "5.1 - L, R, C, LFE, Ls, Rs" ["L","R","C","LFE","Ls","Rs"];
    20 "6.0 ES Matrix - L, R, C, Ls, Rs, Cs" ["L","R","C","Ls","Rs","Cs"];
    21 "6.1 ES Matrix - L, R, C, LFE, Ls, Rs, Cs" ["L","R","C","LFE","Ls","Rs","Cs"];
    22 "6.0 ES Discrete - L, R, C, Ls, Rs, Cs" ["L","R","C","Ls","Rs","Cs"];
    23 "6.1 ES Discrete - L, R, C, LFE, Ls, Rs, Cs" ["L","R","C","LFE","Ls","Rs","Cs"];
    24 "7.0 - L, R, C, Lss, Rss, Lsr, Rsr" ["L","R","C","Lss","Rss","Lsr","Rsr"];
    25 "7.1 - L, R, C, LFE, Ls, Rs, Lw, Rw" ["L","R","C","LFE","Ls","Rs","Lw","Rw"];
    26 "7.1 - L, R, C, LFE, Ls, Rs, Cs, Oh" ["L","R","C","LFE","Ls","Rs","Cs","Oh"];
    27 "7.1 - L, R, C, LFE, Ls, Rs, Cs, Ch" ["L","R","C","LFE","Ls","Rs","Cs","Ch"];
    28 "7.1 - L, R, C, LFE, Ls, Rs, Lsr, Rsr" ["L","R","C","LFE","Ls","Rs","Lsr","Rsr"];
    29 "7.1 - L, R, C, LFE, Ls, Rs, Lhs, Rhs" ["L","R","C","LFE","Ls","Rs","Lhs","Rhs"];
    30 "7.1 - L, R, C, LFE, Ls, Rs, Lh, Rh" ["L","R","C","LFE","Ls","Rs","Lh","Rh"];
    31 "7.1 - L, R, C, LFE, Lss, Rss, Lsr, Rsr" ["L","R","C","LFE","Lss","Rss","Lsr","Rsr"];
};
/// The 7.x layouts hidden unless "Display all 7.1 Channel Layouts" is on.
pub const EXTRA_71: [u8; 6] = [24, 25, 26, 27, 29, 30];

pub fn layout(id: u8) -> &'static Layout { &LAYOUTS[(id.clamp(1, 31) - 1) as usize] }
pub fn is_matrix(l: u8) -> bool { l == 20 || l == 21 }
pub fn is_discrete6(l: u8) -> bool { l == 22 || l == 23 }
pub fn is_7x(l: u8) -> bool { (24..=31).contains(&l) }
pub fn is_5x_up(l: u8) -> bool { (18..=31).contains(&l) }
/// Channels fed by input files. Pre-mixed matrix encodes carry Cs inside Ls/Rs already.
pub fn input_channels(l: u8, premixed: bool) -> Vec<&'static str> {
    layout(l).ch.iter().copied().filter(|c| !(is_matrix(l) && premixed && *c == "Cs")).collect()
}
/// Channels actually carried in the stream.
pub fn coded_channels(l: u8) -> Vec<&'static str> { input_channels(l, true) }
pub fn is_height(c: &str) -> bool { matches!(c, "Lh" | "Rh" | "Lhs" | "Rhs" | "Ch" | "Oh") }

const KBPS: [u32; 32] = [0, 48, 64, 96, 128, 192, 255, 256, 318, 384, 447, 510, 639, 754, 768, 960, 1152, 1234,
    1344, 1509, 2046, 2304, 2559, 2814, 3018, 3456, 3840, 4224, 4608, 4992, 5376, 5760];
fn range(lo: u8, hi: u8, skip: &[u8]) -> Vec<u8> { (lo..=hi).filter(|x| !skip.contains(x)).collect() }

pub fn destinations(legacy: bool) -> Vec<u8> { if legacy { vec![DVD, CD] } else { range(1, 5, &[]) } }
pub fn stream_types(d: u8) -> Vec<u8> {
    match d { BD => range(2, 6, &[]), BD2 => vec![EXPRESS], DVD => range(2, 4, &[]), CD => vec![DS, ES], _ => range(1, 6, &[]) }
}
pub fn sample_rates(d: u8, t: u8) -> Vec<u32> {
    match (d, t) {
        (CD, DS) => vec![44100, 88200],
        (CD, _) => vec![44100],
        (_, DS9624) => vec![96000],
        (_, HRA) | (DECE, MA) => vec![48000, 96000],
        (_, MA) => vec![48000, 96000, 192000],
        _ => vec![48000],
    }
}
pub fn layouts(d: u8, t: u8, fs: u32, all71: bool) -> Vec<u8> {
    let mut v = match (d, t) {
        (_, EXPRESS) => range(1, 3, &[]),
        (_, ES) => range(20, 23, &[]),
        (DVD, DS) => range(4, 19, &[8]),
        (DVD, _) => range(4, 21, &[8]),
        (CD, _) if fs == 88200 => range(6, 9, &[8]),
        (_, DS) => range(6, 19, &[8]),
        (_, DS9624) => range(4, 21, &[5, 8]),
        (_, HRA) => if fs == 48000 { range(10, 31, &[]) } else { range(6, 31, &[8]) },
        (BD, _) if fs == 192000 => range(6, 19, &[8]),
        _ => range(4, 31, &[5, 8]),
    };
    if !all71 { v.retain(|l| !EXTRA_71.contains(l)); }
    v
}
pub fn bit_rates(d: u8, t: u8, fs: u32, l: u8) -> Vec<u32> {
    let mono = (4..=5).contains(&l);
    let stereo = matches!(l, 6 | 7 | 9);
    let three = (10..=13).contains(&l);
    let four = (14..=17).contains(&l);
    let idx: Vec<u8> = match (d, t) {
        (DVD, DS) => if mono { vec![13] } else { vec![13, 19] },
        (DVD, DS9624) => if matches!(l, 4 | 5 | 7) { vec![13, 19] } else { vec![19] },
        (DVD, _) => vec![13, 19],
        (CD, _) => vec![17],
        (DECE, EXPRESS) => match l { 1 => range(1, 4, &[]), 2 => range(2, 7, &[6]), _ => range(5, 11, &[6]) },
        (_, EXPRESS) => match l { 1 => range(1, 3, &[]), 2 => range(2, 5, &[]), _ => vec![5, 7] },
        (_, DS) => if stereo { range(6, 19, &[7, 13, 17]) } else if three { range(9, 19, &[13, 17]) }
            else if four { range(11, 19, &[13, 17]) } else { range(14, 19, &[17]) },
        (_, DS9624) => if mono { range(9, 19, &[13, 17]) } else if stereo { range(14, 19, &[17]) }
            else if three { range(15, 19, &[17]) } else if four { vec![18, 19] } else { vec![19] },
        (_, ES) => range(14, 19, &[17]),
        (_, HRA) => {
            let hi = fs >= 96000;
            if stereo { vec![20] } else if three { range(20, if hi { 24 } else { 21 }, &[]) }
            else if four { range(20, if hi { 27 } else { 24 }, &[]) }
            else if l <= 21 { range(20, if hi { 27 } else { 26 }, &[]) }
            else if l <= 23 { range(20, if hi { 27 } else { 28 }, &[]) }
            else if hi { range(22, 31, &[]) } else { range(20, 30, &[]) }
        }
        // Master Audio: this is the core's rate. 0 = lossless only, offered for Digital Delivery.
        _ => if mono { range(5, 14, &[7, 13]) }
            else if d == DECE && matches!(l, 6 | 7) { range(0, 19, &[1, 2, 3, 4, 5, 7, 13, 17]) }
            else if stereo { range(6, 19, &[7, 13, 17]) } else if three { range(9, 19, &[13, 17]) }
            else if four { range(11, 19, &[13, 17]) }
            else if d == DECE && !(20..=23).contains(&l) { vec![0, 14, 15, 16, 18, 19] }
            else { range(14, 19, &[17]) },
    };
    idx.into_iter().map(|i| KBPS[i as usize]).collect()
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Selection { pub dest: u8, pub stype: u8, pub fs: u32, pub layout: u8, pub kbps: u32 }

impl Default for Selection {
    fn default() -> Self { Selection { dest: BD, stype: MA, fs: 48000, layout: 31, kbps: 1509 } }
}
impl Selection {
    /// Where the surround-only mode starts.
    pub fn legacy_start() -> Selection { Selection { dest: DVD, stype: DS, fs: 48000, layout: 19, kbps: 1509 } }
    /// Repairs each choice that stopped being valid. Layouts are listed largest first, so the
    /// first valid one is the largest; bit rate goes to the highest.
    pub fn normalize(&mut self, legacy: bool, all71: bool) {
        let fix = |v: &Vec<u8>, x: &mut u8| if !v.contains(x) { *x = *v.last().unwrap() };
        let dests = destinations(legacy);
        if !dests.contains(&self.dest) { self.dest = dests[0]; }
        fix(&stream_types(self.dest), &mut self.stype);
        let r = sample_rates(self.dest, self.stype);
        if !r.contains(&self.fs) { self.fs = r[0]; }
        fix(&layouts(self.dest, self.stype, self.fs, all71), &mut self.layout);
        let b = bit_rates(self.dest, self.stype, self.fs, self.layout);
        if !b.contains(&self.kbps) { self.kbps = *b.last().unwrap(); }
    }
    pub fn top_rate(&mut self) { self.kbps = *bit_rates(self.dest, self.stype, self.fs, self.layout).last().unwrap(); }
    pub fn lossless(&self) -> bool { self.stype == MA }
    pub fn can_9624_core(&self) -> bool {
        self.lossless() && self.fs >= 96000 && matches!(self.layout, 7 | 18 | 19 | 21) && self.kbps == 1509
    }
    pub fn can_rear3(&self, premixed: bool) -> bool {
        !self.lossless() && (is_discrete6(self.layout) || (18..=19).contains(&self.layout) || (is_matrix(self.layout) && premixed))
    }
    pub fn can_phase(&self, premixed: bool) -> bool { !self.lossless() && is_matrix(self.layout) && !premixed }
    pub fn can_premix(&self, phase: bool) -> bool { is_matrix(self.layout) && !phase }
    pub fn downmix_active(&self, legacy: bool) -> bool { !legacy && is_5x_up(self.layout) }
    pub fn downmix51_active(&self) -> bool { is_7x(self.layout) || is_discrete6(self.layout) }
    pub fn downmix20_active(&self) -> bool { is_5x_up(self.layout) && !is_matrix(self.layout) }
    /// Samples per stream frame.
    pub fn frame_samples(&self) -> u32 {
        if self.stype == EXPRESS { 4096 } else { 512 * (self.fs / if self.fs % 44100 == 0 { 44100 } else { 48000 }) }
    }
}
