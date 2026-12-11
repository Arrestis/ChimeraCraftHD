//! Peak bit rate analysis of lossless streams, and the `.dtspbr` graph file. The sums follow the original's
//! tool program (see MECHANICS.md, "Peak bit rate").
use crate::container::Stream;
use crate::formats::MA;
use crate::timecode::{self as tc, FrameRate, ALL_RATES};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Pbr {
    pub avg: u32, pub peak: u32,
    /// Where the bit rate is at its highest: from, and the first time it's lower again.
    pub runs: Vec<(String, String)>,
    /// (seconds, kbps), one per timecode frame.
    pub points: Vec<(f64, f64)>,
    rate: FrameRate, first: i64,
}

/// The average, and the largest single frame. The graph takes the largest frame within each timecode frame.
pub fn analyze(s: &Stream) -> Result<Pbr, String> {
    if s.meta.stype != MA { return Err("PBR analysis cannot be performed on lossy encodes".into()); }
    let m = &s.meta;
    let dur = m.spf as f64 / m.fs as f64;
    let n = s.frames.len();
    // The first frame doesn't count.
    let skip = (n > 1) as usize;
    let rate: Vec<f64> = s.frames.iter().map(|f| f.1 as f64 * 8.0 / dur).collect();
    let mean = rate[skip..].iter().sum::<f64>() / (n - skip) as f64;
    let top = rate[skip..].iter().fold(0.0, |a: f64, b| a.max(*b));
    let first = tc::samples_to_frames(m.start, m.rate, m.fs);
    let last = tc::samples_to_frames(m.end(), m.rate, m.fs).max(first + 1);
    let frame_at = |t: i64| ((tc::frames_to_samples(t, m.rate, m.fs) - m.grid()).max(0) / m.spf as i64) as usize;
    let points = (first..last).map(|t| {
        let a = frame_at(t).clamp(skip, n - 1);
        let b = frame_at(t + 1).clamp(a + 1, n);
        ((t - first) as f64 / m.rate.fps(), (rate[a..b].iter().fold(0.0, |x: f64, y| x.max(*y)) / 1000.0).floor())
    }).collect();
    let mut p = Pbr { avg: ((mean + 500.0) / 1000.0).ceil() as u32, peak: (top / 1000.0).ceil() as u32, runs: vec![], points, rate: m.rate, first };
    p.find_runs();
    Ok(p)
}

impl Pbr {
    fn time(&self, k: usize) -> String { tc::format(self.first + k as i64, self.rate) }
    fn find_runs(&mut self) {
        let top = self.points.iter().fold(0.0, |a: f64, p| a.max(p.1));
        let (mut runs, mut from) = (vec![], None);
        for k in 0..=self.points.len() {
            let high = self.points.get(k).is_some_and(|p| p.1 >= top);
            match (high, from) { (true, None) => from = Some(k), (false, Some(a)) => { runs.push((self.time(a), self.time(k))); from = None; } _ => {} }
        }
        self.runs = runs;
    }
    pub fn text(&self) -> String {
        let mut o = format!("    Avg  Bitrate CBR core + VBR Lossless ext (kbps): {}\n    Peak Bitrate CBR core + VBR Lossless ext (kbps): {}\n", self.avg, self.peak);
        for (a, b) in self.runs.iter().take(100) { o += &format!("    PBR max from {a} to {b}\n"); }
        if self.runs.len() > 100 { o += &format!("    ... and {} more\n", self.runs.len() - 100); }
        o
    }
    /// The original's file: the frame rate, then "timecode,kbps" for every timecode frame.
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let mut o = format!("{}\n", self.rate.label().replace("Drop", "DROP"));
        for (k, (_, v)) in self.points.iter().enumerate() { o += &format!("{},{v:.0}\n", self.time(k)); }
        std::fs::write(p, o).map_err(|e| format!("{}: {e}", p.display()))
    }
    pub fn load(p: &Path) -> Result<Pbr, String> {
        let t = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let bad = || "This isn't a bit rate graph file".to_string();
        let mut l = t.lines();
        let head = l.next().ok_or_else(bad)?.trim();
        let rate = *ALL_RATES.iter().find(|r| r.label().eq_ignore_ascii_case(head)).ok_or_else(bad)?;
        let mut r = Pbr { avg: 0, peak: 0, runs: vec![], points: vec![], rate, first: 0 };
        for line in l.map(str::trim).filter(|l| !l.is_empty()) {
            let (a, b) = line.split_once(',').ok_or_else(bad)?;
            let k = r.points.len();
            if k == 0 { r.first = tc::parse(a, rate)?; }
            r.points.push((k as f64 / rate.fps(), b.trim().parse().map_err(|_| bad())?));
        }
        if r.points.is_empty() { return Err(bad()); }
        r.avg = (r.points.iter().map(|p| p.1).sum::<f64>() / r.points.len() as f64).round() as u32;
        r.peak = r.points.iter().fold(0.0, |a: f64, p| a.max(p.1)) as u32;
        r.find_runs();
        Ok(r)
    }
}
