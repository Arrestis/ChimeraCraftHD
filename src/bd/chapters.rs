//! Chapter parsing and Blu-ray-safe alignment to IDR/keyframe boundaries.
//!
//! Blu-ray chapters must land on a decodable access unit, otherwise a
//! player can seek into the middle of a GOP and show garbage. This module
//! parses the common chapter formats, scans an H.264 elementary stream for
//! IDR frames (the only legal seek points for a closed GOP), and snaps
//! each chapter to the requested keyframe.

use crate::bd::config::ChapterSnap;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    /// Start time in milliseconds.
    pub time_ms: u64,
    pub title: String,
}

/// Parse `HH:MM:SS.mmm`, `HH:MM:SS,mmm`, `HH:MM:SS:ff`, `MM:SS` or a bare
/// millisecond count.
pub fn parse_timestamp(s: &str) -> Option<u64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    // Drop trailing frame-rate annotations such as "23.976".
    let t = t.split_whitespace().next().unwrap_or(t);
    let t = t.replace(',', ".");
    let parts: Vec<&str> = t.split(':').collect();
    let (h, m, sec) = match parts.len() {
        1 => {
            // bare milliseconds
            return t.parse::<u64>().ok();
        }
        2 => (0u64, parts[0].parse::<u64>().ok()?, parts[1]),
        3 => (
            parts[0].parse().ok()?,
            parts[1].parse().ok()?,
            parts[2],
        ),
        4 => {
            // HH:MM:SS:ff (frames) - treated as 30 fps, the common DVD form.
            let h: u64 = parts[0].parse().ok()?;
            let m: u64 = parts[1].parse().ok()?;
            let s: u64 = parts[2].parse().ok()?;
            let f: u64 = parts[3].parse().ok()?;
            return Some((h * 3600 + m * 60 + s) * 1000 + f * 1000 / 30);
        }
        _ => return None,
    };
    let (whole, frac) = match sec.split_once('.') {
        Some((w, f)) => (w, f),
        None => (sec, "0"),
    };
    let secs: u64 = whole.parse().ok()?;
    let mut ms: u64 = 0;
    if !frac.is_empty() {
        let digits: String = frac.chars().take(3).collect();
        let padded = format!("{:0<3}", digits);
        ms = padded.parse().ok()?;
    }
    Some(((h * 60 + m) * 60 + secs) * 1000 + ms)
}

/// Format milliseconds as `HH:MM:SS.mmm`.
pub fn format_timestamp(ms: u64) -> String {
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let f = ms % 1000;
    format!("{:02}:{:02}:{:02}.{:03}", h, m, s, f)
}

/// Parse a chapter file. Supports OGM/tsMuxeR (`CHAPTER01=...` +
/// `CHAPTER01NAME=...`), ffmetadata (`[CHAPTER]`, `TIMEBASE`, `START`,
/// `title`), and plain `00:00:00.000 Title` lines.
pub fn parse_chapters(text: &str) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = Vec::new();
    let mut pending: std::collections::BTreeMap<u64, String> = std::collections::BTreeMap::new();
    let mut ff_start: Option<u64> = None;
    let mut ff_title = String::new();
    let mut ff_timebase: (u64, u64) = (1, 1000);
    let mut ff_in_chapter = false;
    let flush_ff = |start: &mut Option<u64>,
                       title: &mut String,
                       timebase: (u64, u64),
                       out: &mut Vec<Chapter>| {
        if let Some(s) = start.take() {
            let ms = if timebase.1 == 0 {
                s
            } else {
                s.saturating_mul(1000).saturating_mul(timebase.0) / timebase.1
            };
            out.push(Chapter {
                time_ms: ms,
                title: std::mem::take(title),
            });
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("[chapter]") {
            flush_ff(&mut ff_start, &mut ff_title, ff_timebase, &mut out);
            ff_in_chapter = true;
            ff_timebase = (1, 1000);
            continue;
        }
        if line.starts_with('[') {
            flush_ff(&mut ff_start, &mut ff_title, ff_timebase, &mut out);
            ff_in_chapter = false;
            continue;
        }
        if ff_in_chapter {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim().to_ascii_uppercase().as_str() {
                    "TIMEBASE" => {
                        if let Some((a, b)) = v.split_once('/') {
                            ff_timebase = (
                                a.trim().parse().unwrap_or(1),
                                b.trim().parse().unwrap_or(1000),
                            );
                        }
                    }
                    "START" => ff_start = v.trim().parse().ok(),
                    "TITLE" => ff_title = v.trim().to_string(),
                    _ => {}
                }
            }
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("CHAPTER") {
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim().to_ascii_uppercase();
                if key.ends_with("NAME") {
                    if let Some((_, rest)) = key.split_once("NAME") {
                        let _ = rest;
                    }
                    // CHAPTER01NAME -> attach to the matching chapter number
                    let num: u64 = key
                        .trim_start_matches("CHAPTER")
                        .trim_end_matches("NAME")
                        .parse()
                        .unwrap_or(0);
                    if let Some(slot) = pending.get_mut(&num) {
                        *slot = v.trim().to_string();
                    }
                } else {
                    if let Some(ms) = parse_timestamp(v) {
                        let num: u64 = key
                            .trim_start_matches("CHAPTER")
                            .parse()
                            .unwrap_or(out.len() as u64 + 1);
                        pending.insert(num, String::new());
                        out.push(Chapter {
                            time_ms: ms,
                            title: String::new(),
                        });
                        // remember which entry this is for the NAME line
                        if let Some(last) = out.last_mut() {
                            last.title = format!("\u{0}{}", num);
                        }
                    }
                }
                continue;
            }
        }
        // Plain "00:00:00.000 Title"
        if let Some((first, rest)) = line.split_once(char::is_whitespace) {
            if let Some(ms) = parse_timestamp(first) {
                out.push(Chapter {
                    time_ms: ms,
                    title: rest.trim().to_string(),
                });
                continue;
            }
        }
        if let Some(ms) = parse_timestamp(line) {
            out.push(Chapter {
                time_ms: ms,
                title: String::new(),
            });
        }
    }
    flush_ff(&mut ff_start, &mut ff_title, ff_timebase, &mut out);
    // Resolve the "\0N" markers for OGM-style titles.
    for ch in &mut out {
        if let Some(num) = ch.title.strip_prefix('\u{0}') {
            let n: u64 = num.parse().unwrap_or(0);
            ch.title = pending.remove(&n).unwrap_or_default();
        }
    }
    out.sort_by_key(|c| c.time_ms);
    out.dedup_by_key(|c| c.time_ms);
    for (i, ch) in out.iter_mut().enumerate() {
        if ch.title.trim().is_empty() {
            ch.title = format!("Chapter {}", i + 1);
        }
    }
    out
}

/// Render chapters as a tsMuxeR/OGM chapter file.
pub fn chapters_to_text(chapters: &[Chapter]) -> String {
    let mut s = String::new();
    for (i, ch) in chapters.iter().enumerate() {
        s.push_str(&format!(
            "CHAPTER{:02}={}\nCHAPTER{:02}NAME={}\n",
            i + 1,
            format_timestamp(ch.time_ms),
            i + 1,
            ch.title
        ));
    }
    s
}

/// Snap each chapter to a keyframe. Keyframes must be sorted milliseconds.
/// Chapters that would collide on the same keyframe keep the first and the
/// later ones move to the following keyframe so the disc stays seekable.
pub fn align_chapters(
    chapters: &[Chapter],
    keyframes_ms: &[u64],
    snap: ChapterSnap,
) -> (Vec<Chapter>, Vec<String>) {
    let mut warnings = Vec::new();
    if keyframes_ms.is_empty() {
        warnings.push("No keyframes were found, so chapters were left where they were.".into());
        return (chapters.to_vec(), warnings);
    }
    let mut kf = keyframes_ms.to_vec();
    kf.sort_unstable();
    kf.dedup();
    let mut out: Vec<Chapter> = Vec::with_capacity(chapters.len());
    for ch in chapters {
        let target = match snap {
            ChapterSnap::Before => kf.iter().rev().find(|&&k| k <= ch.time_ms).copied(),
            ChapterSnap::After => kf.iter().find(|&&k| k >= ch.time_ms).copied(),
            ChapterSnap::Nearest => kf
                .iter()
                .min_by_key(|&&k| k.abs_diff(ch.time_ms))
                .copied(),
        };
        let time = target.unwrap_or(ch.time_ms);
        if target.is_none() {
            warnings.push(format!(
                "\"{}\" at {} has no keyframe to snap to; it kept its time.",
                ch.title,
                format_timestamp(ch.time_ms)
            ));
        }
        let mut final_time = time;
        // avoid two chapters on the same frame
        while out.iter().any(|c| c.time_ms == final_time) {
            match kf.iter().find(|&&k| k > final_time).copied() {
                Some(next) => final_time = next,
                None => break,
            }
        }
        out.push(Chapter {
            time_ms: final_time,
            title: ch.title.clone(),
        });
    }
    // Blu-ray chapters should be at least a second apart.
    for w in out.windows(2) {
        if w[1].time_ms.saturating_sub(w[0].time_ms) < 1000 {
            warnings.push(format!(
                "\"{}\" and \"{}\" are less than a second apart - players may merge them.",
                w[0].title, w[1].title
            ));
        }
    }
    if out.len() > 999 {
        warnings.push("Blu-ray allows at most 999 chapters; the rest are dropped.".into());
        out.truncate(999);
    }
    (out, warnings)
}

/// Parse a keyframe list file: one entry per line, either a timestamp or
/// a frame number (when the line is a plain integer and `fps` is given).
pub fn parse_keyframe_list(text: &str, fps_num: u32, fps_den: u32) -> Vec<u64> {
    let mut out = Vec::new();
    let fps = fps_num.max(1) as f64 / fps_den.max(1) as f64;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.contains(':') || line.contains('.') || line.contains(',') {
            if let Some(ms) = parse_timestamp(line) {
                out.push(ms);
            }
        } else if let Ok(frame) = line.parse::<u64>() {
            out.push(((frame as f64 * 1000.0 / fps).round()) as u64);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct KeyframeScan {
    pub keyframes_ms: Vec<u64>,
    pub idr_count: u32,
    pub frames_seen: u32,
    /// True when the frame rate was supplied rather than read from the
    /// stream (Blu-ray IDR times are then an estimate).
    pub estimated: bool,
    pub warnings: Vec<String>,
}

struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }
    fn bit(&mut self) -> Option<u32> {
        let byte = self.bit / 8;
        if byte >= self.data.len() {
            return None;
        }
        let b = (self.data[byte] >> (7 - (self.bit % 8))) & 1;
        self.bit += 1;
        Some(b as u32)
    }
    /// Read `n` bits, MSB first.
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    /// Unsigned Exp-Golomb.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0u32;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = if zeros == 0 { 0 } else { self.bits(zeros)? };
        Some((1u32 << zeros) - 1 + rest)
    }
}

/// Remove H.264 emulation-prevention bytes (00 00 03 -> 00 00).
fn rbsp(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &b in data {
        if zeros >= 2 && b == 0x03 {
            zeros = 0;
            continue;
        }
        out.push(b);
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
    }
    out
}

/// Scan an H.264 Annex B elementary stream and return the time of every
/// IDR access unit. Frame times use the given frame rate; SPS timing is not
/// parsed, so `estimated` is true unless the caller knows the rate exactly.
pub fn keyframes_from_h264_es(data: &[u8], fps_num: u32, fps_den: u32) -> KeyframeScan {
    let mut scan = KeyframeScan {
        estimated: true,
        ..Default::default()
    };
    let fps = fps_num.max(1) as f64 / fps_den.max(1) as f64;
    // Find NAL units by Annex B start codes.
    let mut i = 0usize;
    let mut nal_starts: Vec<usize> = Vec::new();
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            nal_starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut frame_index: u32 = 0;
    let mut seen_vcl_in_frame = false;
    for (n, &start) in nal_starts.iter().enumerate() {
        if start >= data.len() {
            continue;
        }
        let end = nal_starts.get(n + 1).map(|&s| s.saturating_sub(3)).unwrap_or(data.len());
        if end <= start {
            continue;
        }
        let header = data[start];
        let nal_type = header & 0x1f;
        if nal_type == 1 || nal_type == 5 {
            let payload = rbsp(&data[start + 1..end]);
            let first_mb = BitReader::new(&payload).ue().unwrap_or(0);
            if first_mb == 0 {
                if seen_vcl_in_frame {
                    frame_index += 1;
                }
                seen_vcl_in_frame = true;
                scan.frames_seen = frame_index + 1;
                if nal_type == 5 {
                    let ms = (frame_index as f64 * 1000.0 / fps).round() as u64;
                    if scan.keyframes_ms.last() != Some(&ms) {
                        scan.keyframes_ms.push(ms);
                        scan.idr_count += 1;
                    }
                }
            }
        }
    }
    if scan.keyframes_ms.is_empty() {
        scan.warnings
            .push("No IDR frames were found - chapters cannot be keyframe-aligned.".into());
    } else {
        scan.warnings.push(format!(
            "IDR times are estimated from the {} fps frame rate ({} IDR frames in {} frames).",
            fps, scan.idr_count, scan.frames_seen
        ));
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_in_every_common_shape() {
        assert_eq!(parse_timestamp("00:00:01.500"), Some(1500));
        assert_eq!(parse_timestamp("00:00:01,500"), Some(1500));
        assert_eq!(parse_timestamp("01:02:03.004"), Some(3_723_004));
        assert_eq!(parse_timestamp("02:30"), Some(150_000));
        assert_eq!(parse_timestamp("1500"), Some(1500));
        assert_eq!(parse_timestamp("00:00:01:15"), Some(1500));
        assert_eq!(parse_timestamp("nope"), None);
        assert_eq!(format_timestamp(3_723_004), "01:02:03.004");
    }

    #[test]
    fn parses_ogm_tsmuxer_and_plain_lists() {
        let ogm = "CHAPTER01=00:00:00.000\nCHAPTER01NAME=Intro\nCHAPTER02=00:05:00.000\nCHAPTER02NAME=Main\n";
        let ch = parse_chapters(ogm);
        assert_eq!(ch.len(), 2);
        assert_eq!(ch[0].title, "Intro");
        assert_eq!(ch[1].time_ms, 300_000);

        let plain = "00:00:00.000 Opening\n00:01:30.000 Part two\n";
        let ch = parse_chapters(plain);
        assert_eq!(ch[1].title, "Part two");
        assert_eq!(ch[1].time_ms, 90_000);
    }

    #[test]
    fn parses_ffmetadata() {
        let meta = ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=60000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=60000\nEND=120000\ntitle=Two\n";
        let ch = parse_chapters(meta);
        assert_eq!(ch.len(), 2);
        assert_eq!(ch[1].title, "Two");
        assert_eq!(ch[1].time_ms, 60_000);
    }

    #[test]
    fn alignment_snaps_and_avoids_collisions() {
        let ch = vec![
            Chapter { time_ms: 400, title: "A".into() },
            Chapter { time_ms: 900, title: "B".into() },
        ];
        let kf = vec![0, 800, 2000];
        let (out, warn) = align_chapters(&ch, &kf, ChapterSnap::Before);
        assert_eq!(out[0].time_ms, 0);
        assert_eq!(out[1].time_ms, 800);
        assert!(warn.iter().any(|w| w.contains("less than a second")));
        let (out, _) = align_chapters(&ch, &kf, ChapterSnap::Nearest);
        assert_eq!(out[0].time_ms, 0);
        assert_eq!(out[1].time_ms, 800);
    }

    #[test]
    fn keyframe_list_accepts_frames_and_times() {
        let ms = parse_keyframe_list("# keys\n24\n00:00:02.000\n", 24, 1);
        assert_eq!(ms, vec![1000, 2000]);
    }

    #[test]
    fn idr_scan_finds_idrs_in_annex_b() {
        // Two access units: IDR (type 5) then non-IDR (type 1), each with
        // first_mb_in_slice = 0, then another IDR.
        let mut es: Vec<u8> = Vec::new();
        for t in [5u8, 1, 5] {
            es.extend([0, 0, 0, 1, t]);
            es.push(0x88); // ue(0) = first_mb_in_slice 0, then trailing bits
            es.push(0x84);
        }
        let scan = keyframes_from_h264_es(&es, 25, 1);
        assert_eq!(scan.keyframes_ms, vec![0, 80]);
        assert_eq!(scan.idr_count, 2);
    }
}
