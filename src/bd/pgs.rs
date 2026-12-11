//! Blu-ray PGS subtitle encoder (`.sup`).
//!
//! Renders each subtitle event to a 2-bit bitmap with a real font
//! rasteriser (ab_glyph), packs it with PGS run-length encoding, and emits
//! the standard presentation segments (PCS/WDS/PDS/ODS/END) with 90 kHz
//! timestamps. A system font is used when the project does not name one.

use crate::bd::subtitles::SubtitleEvent;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// Segment types
pub const SEG_PDS: u8 = 0x14;
pub const SEG_ODS: u8 = 0x15;
pub const SEG_PCS: u8 = 0x16;
pub const SEG_WDS: u8 = 0x17;
pub const SEG_END: u8 = 0x80;

/// PGS frame-rate codes (high nibble of the PCS frame rate byte).
pub fn frame_rate_code(fps: f32) -> u8 {
    let f = fps as f64;
    // The PGS table distinguishes 23.976 from 24, 29.97 from 30 and 59.94
    // from 60, so compare with a tolerance instead of rounding.
    if (f - 23.976).abs() < 0.01 {
        1
    } else if (f - 24.0).abs() < 0.01 {
        2
    } else if (f - 25.0).abs() < 0.01 {
        3
    } else if (f - 29.97).abs() < 0.01 {
        4
    } else if (f - 30.0).abs() < 0.01 {
        5
    } else if (f - 50.0).abs() < 0.01 {
        6
    } else if (f - 59.94).abs() < 0.01 {
        7
    } else if (f - 60.0).abs() < 0.01 {
        8
    } else {
        1
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PgsConfig {
    pub video_width: u16,
    pub video_height: u16,
    pub fps: f32,
    pub font_size: f32,
    pub margin_bottom: u16,
    pub margin_side: u16,
    pub line_gap: f32,
    /// Draw a soft drop shadow behind the text.
    pub shadow: bool,
}

impl Default for PgsConfig {
    fn default() -> Self {
        Self {
            video_width: 1920,
            video_height: 1080,
            fps: 23.976,
            font_size: 42.0,
            margin_bottom: 60,
            margin_side: 80,
            line_gap: 6.0,
            shadow: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Font rendering
// ---------------------------------------------------------------------------

pub struct FontRenderer {
    font: ab_glyph::FontVec,
}

#[derive(Clone, Debug, Default)]
pub struct TextMask {
    pub width: usize,
    pub height: usize,
    /// 0..=255 coverage, row-major.
    pub coverage: Vec<u8>,
}

impl TextMask {
    pub fn get(&self, x: usize, y: usize) -> u8 {
        if x < self.width && y < self.height {
            self.coverage[y * self.width + x]
        } else {
            0
        }
    }
}

impl FontRenderer {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, String> {
        ab_glyph::FontVec::try_from_vec(data)
            .map(|font| Self { font })
            .map_err(|e| format!("That file is not a usable font: {}", e))
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let data = std::fs::read(path)
            .map_err(|e| format!("Cannot read the font {}: {}", path.display(), e))?;
        Self::from_bytes(data)
    }

    /// First usable system font, so subtitles work without configuration.
    pub fn find_system_font() -> Option<PathBuf> {
        let candidates: &[&str] = if cfg!(target_os = "windows") {
            &[
                "C:\\Windows\\Fonts\\segoeui.ttf",
                "C:\\Windows\\Fonts\\arial.ttf",
                "C:\\Windows\\Fonts\\calibri.ttf",
                "C:\\Windows\\Fonts\\tahoma.ttf",
            ]
        } else if cfg!(target_os = "macos") {
            &[
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/System/Library/Fonts/SFNS.ttf",
                "/Library/Fonts/Arial.ttf",
            ]
        } else {
            &[
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
            ]
        };
        for c in candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }

    /// Width in pixels of one line.
    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        use ab_glyph::{Font, ScaleFont};
        let scaled = self.font.as_scaled(ab_glyph::PxScale::from(size));
        text.chars()
            .map(|c| scaled.h_advance(self.font.glyph_id(c)))
            .sum()
    }

    /// Render a block of lines, centred horizontally.
    pub fn render_block(&self, lines: &[String], size: f32, line_gap: f32) -> TextMask {
        use ab_glyph::{Font, ScaleFont};
        let scale = ab_glyph::PxScale::from(size);
        let scaled = self.font.as_scaled(scale);
        let ascent = scaled.ascent();
        let descent = scaled.descent();
        let line_h = ascent - descent + line_gap;
        let widths: Vec<f32> = lines.iter().map(|l| self.text_width(l, size)).collect();
        let max_w = widths.iter().cloned().fold(0.0f32, f32::max);
        let height = ((lines.len().max(1) as f32 - 1.0) * line_h + ascent - descent)
            .ceil()
            .max(1.0) as usize;
        let width = max_w.ceil().max(1.0) as usize;
        let mut mask = TextMask {
            width,
            height,
            coverage: vec![0; width * height],
        };
        for (i, line) in lines.iter().enumerate() {
            let baseline = ascent + i as f32 * line_h;
            let mut caret = (max_w - widths[i]) / 2.0;
            for ch in line.chars() {
                let glyph_id = self.font.glyph_id(ch);
                let glyph = glyph_id.with_scale_and_position(
                    scale,
                    ab_glyph::point(caret, baseline),
                );
                if let Some(outlined) = self.font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    outlined.draw(|x, y, c| {
                        let px = bounds.min.x as i32 + x as i32;
                        let py = bounds.min.y as i32 + y as i32;
                        if px >= 0 && py >= 0 && (px as usize) < mask.width && (py as usize) < mask.height {
                            let slot = &mut mask.coverage[py as usize * mask.width + px as usize];
                            *slot = (*slot).max((c * 255.0).round() as u8);
                        }
                    });
                }
                caret += scaled.h_advance(glyph_id);
            }
        }
        mask
    }
}

// ---------------------------------------------------------------------------
// RLE
// ---------------------------------------------------------------------------

/// PGS run-length encode one row of 2-bit indices. The decoder fills one
/// row per call, so runs stop at the row end.
pub fn rle_row(indices: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < indices.len() {
        let color = indices[i] & 0x03;
        let mut run = 1usize;
        while i + run < indices.len() && (indices[i + run] & 0x03) == color {
            run += 1;
        }
        i += run;
        if run <= 63 {
            out.push((color << 6) | run as u8);
        } else {
            out.push(color << 6);
            let mut rem = run;
            while rem >= 255 {
                out.push(0xff);
                rem -= 255;
            }
            out.push(rem as u8);
        }
    }
    out
}

/// Inverse of [`rle_row`], for tests and for reading our own output.
pub fn rle_row_decode(data: &[u8], width: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(width);
    let mut i = 0usize;
    while i < data.len() && out.len() < width {
        let b = data[i];
        i += 1;
        let color = b >> 6;
        let mut len = (b & 0x3f) as usize;
        if len == 0 {
            loop {
                let n = *data.get(i).unwrap_or(&0);
                i += 1;
                len += n as usize;
                if n != 0xff {
                    break;
                }
            }
        }
        for _ in 0..len {
            if out.len() < width {
                out.push(color);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Segments
// ---------------------------------------------------------------------------

fn push_segment(out: &mut Vec<u8>, pts_ms: u64, seg_type: u8, payload: &[u8]) {
    out.extend_from_slice(b"PG");
    let pts = ((pts_ms.saturating_mul(90)) & 0xffff_ffff) as u32;
    out.extend_from_slice(&pts.to_be_bytes());
    out.extend_from_slice(&pts.to_be_bytes()); // DTS = PTS for PGS subtitles
    out.push(seg_type);
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(payload);
}

fn pcs_payload(
    cfg: &PgsConfig,
    composition_number: u16,
    state: u8,
    objects: &[(u16, u8, u16, u16)],
) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&cfg.video_width.to_be_bytes());
    p.extend_from_slice(&cfg.video_height.to_be_bytes());
    p.push(frame_rate_code(cfg.fps) << 4);
    p.extend_from_slice(&composition_number.to_be_bytes());
    p.push(state);
    p.push(0); // palette update flag
    p.push(0); // palette id
    p.push(objects.len() as u8);
    for &(obj_id, win_id, x, y) in objects {
        p.extend_from_slice(&obj_id.to_be_bytes());
        p.push(win_id);
        p.push(0); // not cropped
        p.extend_from_slice(&x.to_be_bytes());
        p.extend_from_slice(&y.to_be_bytes());
    }
    p
}

fn wds_payload(windows: &[(u8, u16, u16, u16, u16)]) -> Vec<u8> {
    let mut p = Vec::new();
    p.push(windows.len() as u8);
    for &(id, x, y, w, h) in windows {
        p.push(id);
        p.extend_from_slice(&x.to_be_bytes());
        p.extend_from_slice(&y.to_be_bytes());
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
    }
    p
}

/// Palette entries as (index, Y, Cr, Cb, alpha).
pub fn default_palette(shadow: bool) -> Vec<(u8, u8, u8, u8, u8)> {
    let mut v = vec![
        (0u8, 16u8, 128u8, 128u8, 0u8),
        (1, 235, 128, 128, 255),
    ];
    if shadow {
        v.push((2, 16, 128, 128, 160));
    }
    v
}

fn pds_payload(entries: &[(u8, u8, u8, u8, u8)]) -> Vec<u8> {
    let mut p = Vec::new();
    p.push(0); // palette id
    p.push(0); // palette version
    for &(i, y, cr, cb, a) in entries {
        p.push(i);
        p.push(y);
        p.push(cr);
        p.push(cb);
        p.push(a);
    }
    p
}

fn ods_payload(object_id: u16, width: u16, height: u16, rle: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&object_id.to_be_bytes());
    p.push(0); // object version
    p.push(0xc0); // first and last segment
    let data_len = 4 + rle.len();
    p.push(((data_len >> 16) & 0xff) as u8);
    p.push(((data_len >> 8) & 0xff) as u8);
    p.push((data_len & 0xff) as u8);
    p.extend_from_slice(&width.to_be_bytes());
    p.extend_from_slice(&height.to_be_bytes());
    p.extend_from_slice(rle);
    p
}

/// A rendered subtitle bitmap: palette indices plus dimensions.
#[derive(Clone, Debug, Default)]
pub struct PgsBitmap {
    pub width: u16,
    pub height: u16,
    pub indices: Vec<u8>,
}

impl PgsBitmap {
    pub fn rle(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for row in 0..self.height as usize {
            let start = row * self.width as usize;
            let end = start + self.width as usize;
            out.extend(rle_row(&self.indices[start..end]));
        }
        out
    }
}

/// Turn a text mask into a 2-bit indexed bitmap, optionally with a drop
/// shadow. The result is trimmed to the visible area.
pub fn mask_to_bitmap(mask: &TextMask, shadow: bool) -> PgsBitmap {
    if mask.width == 0 || mask.height == 0 {
        return PgsBitmap::default();
    }
    let pad = if shadow { 2 } else { 0 };
    let w = mask.width + pad;
    let h = mask.height + pad;
    let mut idx = vec![0u8; w * h];
    let mut any = false;
    for y in 0..mask.height {
        for x in 0..mask.width {
            let c = mask.get(x, y);
            if c == 0 {
                continue;
            }
            any = true;
            if shadow {
                let sx = x + pad;
                let sy = y + pad;
                idx[sy * w + sx] = idx[sy * w + sx].max(2);
            }
            idx[y * w + x] = 1;
        }
    }
    if !any {
        return PgsBitmap::default();
    }
    PgsBitmap {
        width: w as u16,
        height: h as u16,
        indices: idx,
    }
}

/// Wrap text into lines that fit `max_width` pixels.
pub fn wrap_lines(font: &FontRenderer, text: &str, size: f32, max_width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let words: Vec<&str> = raw.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let mut line = String::new();
        for word in words {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{} {}", line, word)
            };
            if !line.is_empty() && font.text_width(&candidate, size) > max_width {
                out.push(line);
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    if out.is_empty() {
        out.push(text.trim().to_string());
    }
    out
}

/// Encode subtitle events into a PGS `.sup` stream.
pub fn encode_pgs(
    events: &[SubtitleEvent],
    cfg: &PgsConfig,
    font: &FontRenderer,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    let mut composition: u16 = 0;
    let mut last_end: u64 = 0;
    let max_text_w = cfg
        .video_width
        .saturating_sub(cfg.margin_side.saturating_mul(2)) as f32;
    for (n, ev) in events.iter().enumerate() {
        if ev.start_ms < last_end {
            warnings.push(format!(
                "Subtitle {} overlaps the previous one; it starts after it ends on the disc.",
                n + 1
            ));
        }
        let start = ev.start_ms.max(last_end);
        let end = ev.end_ms.max(start + 200);
        last_end = end;
        let lines = wrap_lines(font, &ev.text(), cfg.font_size, max_text_w);
        if lines.iter().all(|l| l.trim().is_empty()) {
            continue;
        }
        let mask = font.render_block(&lines, cfg.font_size, cfg.line_gap);
        let bmp = mask_to_bitmap(&mask, cfg.shadow);
        if bmp.width == 0 || bmp.height == 0 {
            warnings.push(format!("Subtitle {} has no visible text.", n + 1));
            continue;
        }
        let win_w = bmp.width;
        let win_h = bmp.height;
        let x = ((cfg.video_width as i32 - win_w as i32) / 2).max(0) as u16;
        let y = cfg
            .video_height
            .saturating_sub(cfg.margin_bottom)
            .saturating_sub(win_h);
        let object_id = (n % 64) as u16 + 1;
        let palette = default_palette(cfg.shadow);
        // Display set: PCS, WDS, PDS, ODS, END.
        push_segment(
            &mut out,
            start,
            SEG_PCS,
            &pcs_payload(cfg, composition, 0x80, &[(object_id, 0, x, y)]),
        );
        composition = composition.wrapping_add(1);
        push_segment(&mut out, start, SEG_WDS, &wds_payload(&[(0, x, y, win_w, win_h)]));
        push_segment(&mut out, start, SEG_PDS, &pds_payload(&palette));
        push_segment(
            &mut out,
            start,
            SEG_ODS,
            &ods_payload(object_id, bmp.width, bmp.height, &bmp.rle()),
        );
        push_segment(&mut out, start, SEG_END, &[]);
        // Clear set: an empty normal PCS + END.
        push_segment(&mut out, end, SEG_PCS, &pcs_payload(cfg, composition, 0x00, &[]));
        composition = composition.wrapping_add(1);
        push_segment(&mut out, end, SEG_END, &[]);
    }
    Ok((out, warnings))
}

/// Split a `.sup` stream back into segment types and payloads (used by the
/// checks and available to downstream tooling).
pub fn read_segments(data: &[u8]) -> Vec<(u64, u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 13 <= data.len() {
        if &data[i..i + 2] != b"PG" {
            i += 1;
            continue;
        }
        let pts = u32::from_be_bytes([data[i + 2], data[i + 3], data[i + 4], data[i + 5]]) as u64
            / 90;
        let seg = data[i + 10];
        let len = u16::from_be_bytes([data[i + 11], data[i + 12]]) as usize;
        let payload = data
            .get(i + 13..i + 13 + len)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        out.push((pts, seg, payload));
        i += 13 + len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_font() -> Option<FontRenderer> {
        FontRenderer::find_system_font().and_then(|p| FontRenderer::from_file(&p).ok())
    }

    #[test]
    fn rle_round_trip_short_and_long_runs() {
        for width in [1usize, 5, 64, 300, 1920] {
            let mut row = vec![1u8; width];
            if width > 3 {
                row[1] = 0;
                row[2] = 2;
            }
            let enc = rle_row(&row);
            let dec = rle_row_decode(&enc, width);
            assert_eq!(dec, row, "width {}", width);
        }
    }

    #[test]
    fn rle_uses_extension_bytes_for_long_runs() {
        let row = vec![1u8; 300];
        let enc = rle_row(&row);
        // color 1 header (0x40), then 0xff + 45
        assert_eq!(enc[0], 0x40);
        assert_eq!(enc[1], 0xff);
        assert_eq!(enc[2], 45);
        assert_eq!(rle_row_decode(&enc, 300), row);
        // exact multiple of 255 must terminate with a zero byte
        let row = vec![1u8; 510];
        let enc = rle_row(&row);
        assert_eq!(enc, vec![0x40, 0xff, 0xff, 0x00]);
        assert_eq!(rle_row_decode(&enc, 510), row);
    }

    #[test]
    fn pgs_segments_have_magic_timestamps_and_order() {
        let Some(font) = test_font() else {
            return; // no font on this machine
        };
        let cfg = PgsConfig::default();
        let ev = vec![SubtitleEvent {
            start_ms: 1000,
            end_ms: 3000,
            lines: vec!["Hello".into(), "world".into()],
        }];
        let (sup, warns) = encode_pgs(&ev, &cfg, &font).unwrap();
        assert!(warns.is_empty());
        assert_eq!(&sup[0..2], b"PG");
        let segs = read_segments(&sup);
        let types: Vec<u8> = segs.iter().map(|s| s.1).collect();
        assert_eq!(types, vec![SEG_PCS, SEG_WDS, SEG_PDS, SEG_ODS, SEG_END, SEG_PCS, SEG_END]);
        assert_eq!(segs[0].0, 1000);
        assert_eq!(segs[5].0, 3000);
        // PCS carries the video size and one object
        let pcs = &segs[0].2;
        assert_eq!(u16::from_be_bytes([pcs[0], pcs[1]]), 1920);
        assert_eq!(u16::from_be_bytes([pcs[2], pcs[3]]), 1080);
        assert_eq!(pcs[10], 1); // one composition object
    }

    #[test]
    fn wrapping_respects_the_pixel_width() {
        let Some(font) = test_font() else {
            return;
        };
        let text = "This is quite a long subtitle line that must wrap into several lines";
        let lines = wrap_lines(&font, text, 40.0, 500.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(font.text_width(l, 40.0) <= 500.0 + 1.0, "{} too wide", l);
        }
    }

    #[test]
    fn overlapping_events_are_serialised_with_a_warning() {
        let Some(font) = test_font() else {
            return;
        };
        let cfg = PgsConfig::default();
        let ev = vec![
            SubtitleEvent { start_ms: 0, end_ms: 5000, lines: vec!["one".into()] },
            SubtitleEvent { start_ms: 1000, end_ms: 2000, lines: vec!["two".into()] },
        ];
        let (sup, warns) = encode_pgs(&ev, &cfg, &font).unwrap();
        assert!(warns.iter().any(|w| w.contains("overlaps")));
        let segs = read_segments(&sup);
        let second_pts = segs.iter().filter(|s| s.1 == SEG_PCS).nth(2).unwrap().0;
        assert!(second_pts >= 5000);
    }

    #[test]
    fn frame_rate_codes_match_the_spec() {
        assert_eq!(frame_rate_code(23.976), 1);
        assert_eq!(frame_rate_code(24.0), 2);
        assert_eq!(frame_rate_code(25.0), 3);
        assert_eq!(frame_rate_code(29.97), 4);
        assert_eq!(frame_rate_code(30.0), 5);
        assert_eq!(frame_rate_code(50.0), 6);
        assert_eq!(frame_rate_code(59.94), 7);
        assert_eq!(frame_rate_code(60.0), 8);
    }
}

