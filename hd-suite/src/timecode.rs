//! SMPTE timecode, including drop-frame numbering.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FrameRate { F23976, F24, F25, F2997, F2997D, F30, F30D }

pub const ALL_RATES: [FrameRate; 7] = [FrameRate::F23976, FrameRate::F24, FrameRate::F25,
    FrameRate::F2997, FrameRate::F2997D, FrameRate::F30, FrameRate::F30D];

impl FrameRate {
    pub fn label(self) -> &'static str {
        match self { Self::F23976 => "23.976", Self::F24 => "24", Self::F25 => "25", Self::F2997 => "29.97",
            Self::F2997D => "29.97 Drop", Self::F30 => "30", Self::F30D => "30 Drop" }
    }
    /// Frames counted per timecode second.
    pub fn nominal(self) -> i64 {
        match self { Self::F23976 | Self::F24 => 24, Self::F25 => 25, _ => 30 }
    }
    /// True speed as a fraction (frames per second).
    pub fn fraction(self) -> (i64, i64) {
        match self { Self::F23976 => (24000, 1001), Self::F24 => (24, 1), Self::F25 => (25, 1),
            Self::F2997 | Self::F2997D => (30000, 1001), Self::F30 | Self::F30D => (30, 1) }
    }
    pub fn drop(self) -> bool { matches!(self, Self::F2997D | Self::F30D) }
    pub fn fps(self) -> f64 { let (n, d) = self.fraction(); n as f64 / d as f64 }
}

pub const DROP_MESSAGE: &str = "For drop frame timecode, frames :00 and :01 are skipped at every minute change except minutes 00, 10, 20, 30, 40 and 50. Enter a valid drop frame timecode.";

/// "HH:MM:SS:FF" (or ";" before frames) to a frame count.
pub fn parse(text: &str, rate: FrameRate) -> Result<i64, String> {
    let parts: Vec<&str> = text.trim().split([':', ';']).collect();
    if parts.len() != 4 { return Err(format!("'{text}' is not a timecode (HH:MM:SS:FF)")); }
    let mut v = [0i64; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 2 || !p.bytes().all(|c| c.is_ascii_digit()) {
            return Err(format!("'{text}' is not a timecode (HH:MM:SS:FF)"));
        }
        v[i] = p.parse().unwrap();
    }
    let [h, m, s, f] = v;
    if m > 59 || s > 59 { return Err("Minutes and seconds must be 59 or less".into()); }
    if f >= rate.nominal() { return Err(format!("Frames must be less than {} at {}", rate.nominal(), rate.label())); }
    if h > 23 || (h == 23 && m == 59 && s == 59 && f > 0) {
        return Err("Timecodes greater than 23:59:59:00 are not permitted".into());
    }
    if rate.drop() && s == 0 && f < 2 && m % 10 != 0 { return Err(DROP_MESSAGE.into()); }
    let mut n = (h * 3600 + m * 60 + s) * rate.nominal() + f;
    if rate.drop() { let mins = h * 60 + m; n -= 2 * (mins - mins / 10); }
    Ok(n)
}

pub fn format(frames: i64, rate: FrameRate) -> String {
    let mut n = frames.max(0);
    let fps = rate.nominal();
    if rate.drop() {
        let (per10, per1) = (fps * 600 - 18, fps * 60 - 2);
        let (d, r) = (n / per10, n % per10);
        n += 18 * d + if r >= 2 { 2 * ((r - 2) / per1) } else { 0 };
    }
    let (s, f) = (n / fps, n % fps);
    format!("{:02}:{:02}:{:02}{}{:02}", s / 3600, s / 60 % 60, s % 60, if rate.drop() { ';' } else { ':' }, f)
}

pub fn frames_to_samples(frames: i64, rate: FrameRate, fs: u32) -> i64 {
    let (n, d) = rate.fraction();
    ((frames as i128 * d as i128 * fs as i128 * 2 + n as i128) / (2 * n as i128)) as i64
}
pub fn samples_to_frames(samples: i64, rate: FrameRate, fs: u32) -> i64 {
    let (n, d) = rate.fraction();
    let den = d as i128 * fs as i128;
    ((samples as i128 * n as i128 * 2 + den) / (2 * den)) as i64
}
pub fn to_samples(text: &str, rate: FrameRate, fs: u32) -> Result<i64, String> {
    Ok(frames_to_samples(parse(text, rate)?, rate, fs))
}
pub fn from_samples(samples: i64, rate: FrameRate, fs: u32) -> String {
    format(samples_to_frames(samples, rate, fs), rate)
}
/// Clock time, HH:MM:SS.mmm.
pub fn clock(samples: u64, fs: u32) -> String {
    let ms = samples as u128 * 1000 / fs.max(1) as u128;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}
/// Keeps digits only and lays them into the HH:MM:SS:FF placeholder.
pub fn mask(text: &str, rate: FrameRate) -> String {
    let mut d: String = text.chars().filter(|c| c.is_ascii_digit()).take(8).collect();
    while d.len() < 8 { d.push('0'); }
    format!("{}:{}:{}{}{}", &d[..2], &d[2..4], &d[4..6], if rate.drop() { ';' } else { ':' }, &d[6..])
}
