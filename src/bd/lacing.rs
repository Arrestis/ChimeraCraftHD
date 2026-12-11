//! Native stream lacer for Dolby TrueHD + AC-3.
//!
//! Blu-ray players expect a lossless TrueHD track to travel with a
//! compatibility core: either one interleaved `.thd+ac3` elementary stream
//! or two paired elementary streams with exact sync metadata. This module
//! implements both with exact, sample-accurate timing:
//!
//! * **TrueHD access units** are walked one by one using the 12-bit
//!   `access_unit_length` field in each AU header (length in 16-bit words).
//!   Major sync units are recognised by the format sync word `0xF8726FBA`
//!   (TrueHD; `0xF8726FBB` is plain MLP) four bytes into the AU, and the
//!   sampling-frequency code that follows tells the rate.
//! * **Every TrueHD AU lasts exactly 1/1200 s** in the 48 kHz family
//!   (40 samples at 48 kHz, 80 at 96 kHz, 160 at 192 kHz), which is exactly
//!   **75 ticks** of the 90 kHz Blu-ray PTS clock — no fractional drift. In
//!   the 44.1 kHz family an AU is 40/44100 s (1102.5 AU/s).
//! * **Every AC-3 frame is 1536 samples** (32 ms / 2880 PTS ticks at
//!   48 kHz), i.e. 38.4 TrueHD AUs. The two clocks realign on an exact
//!   sample boundary every 5 AC-3 frames = 192 TrueHD AUs = 7680 samples
//!   = 160 ms.
//!
//! The interleaver inserts each AC-3 frame at the first TrueHD AU boundary
//! at or after the frame's start time (comparing exact integer sample
//! positions, never floating point), so an AC-3 frame is never inserted
//! inside a TrueHD AU and every byte of both inputs is kept in order.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const AC3_SAMPLES_PER_FRAME: u32 = 1536;

/// TrueHD format sync word (bytes 4..8 of a major-sync access unit).
pub const TRUEHD_MAJOR_SYNC: [u8; 4] = [0xf8, 0x72, 0x6f, 0xba];
/// Plain MLP (DVD-Audio) format sync word, accepted for robustness.
pub const MLP_MAJOR_SYNC: [u8; 4] = [0xf8, 0x72, 0x6f, 0xbb];

/// TrueHD access units per second in the 48 kHz family.
pub const TRUEHD_AU_PER_SEC_48K: u32 = 1200;
/// Samples per access unit at the family base rate (48 kHz or 44.1 kHz).
pub const TRUEHD_BASE_SAMPLES_PER_AU: u32 = 40;
/// Blu-ray / MPEG-2 TS presentation clock.
pub const PTS_CLOCK_HZ: u64 = 90_000;
/// Exact PTS delta per TrueHD AU in the 48 kHz family (90000 / 1200).
pub const TRUEHD_PTS_TICKS_PER_AU_48K: u64 = 75;
/// Exact PTS delta per 48 kHz AC-3 frame (1536 / 48000 * 90000).
pub const AC3_PTS_TICKS_PER_FRAME_48K: u64 = 2880;
/// Typical major-sync spacing at 48 kHz (5120 samples = 106.67 ms).
pub const TRUEHD_TYPICAL_MAJOR_SYNC_INTERVAL: u32 = 128;
/// AC-3 frames after which the AC-3 and TrueHD clocks realign exactly.
pub const AC3_FRAMES_PER_REALIGN: u32 = 5;
/// TrueHD AUs in one realignment period (5 x 1536 / 40).
pub const TRUEHD_AUS_PER_REALIGN: u32 = 192;

/// Dolby Digital bitrates indexed by `frmsizecod >> 1` (kbps).
pub const AC3_BITRATES_KBPS: [u32; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];

/// AC-3 sample rates indexed by `fscod`.
pub const AC3_SAMPLE_RATES: [u32; 3] = [48_000, 44_100, 32_000];

/// Sample rate from the TrueHD `audio_sampling_frequency` code.
pub fn truehd_rate_from_code(code: u8) -> Option<u32> {
    match code {
        0 => Some(48_000),
        1 => Some(96_000),
        2 => Some(192_000),
        8 => Some(44_100),
        9 => Some(88_200),
        10 => Some(176_400),
        _ => None,
    }
}

/// The family base rate (48 kHz or 44.1 kHz) of a TrueHD sample rate.
pub fn truehd_base_rate(rate: u32) -> u32 {
    if rate % 44_100 == 0 {
        44_100
    } else {
        48_000
    }
}

/// Samples per access unit at the stream's own rate (40/80/160).
pub fn truehd_samples_per_au(rate: u32) -> u32 {
    TRUEHD_BASE_SAMPLES_PER_AU * (rate / truehd_base_rate(rate)).max(1)
}

/// Start time of access unit `n` in milliseconds.
pub fn truehd_au_time_ms(n: u64, rate: u32) -> f64 {
    (n * TRUEHD_BASE_SAMPLES_PER_AU as u64) as f64 * 1000.0 / truehd_base_rate(rate) as f64
}

/// 90 kHz PTS of access unit `n` (exactly `75 * n` in the 48 kHz family).
pub fn truehd_au_pts_90k(n: u64, rate: u32) -> u64 {
    n * TRUEHD_BASE_SAMPLES_PER_AU as u64 * PTS_CLOCK_HZ / truehd_base_rate(rate) as u64
}

/// MP4/ISOBMFF `sample_delta` when the track timescale equals the rate.
pub fn truehd_mp4_sample_delta(rate: u32) -> u32 {
    truehd_samples_per_au(rate)
}

/// Matroska block timestamp of AU `n` (in TimestampScale units of
/// `scale_ns`). With the default 1 ms scale the values jitter
/// (0,0,1,2,3,4 ... repeating every 6 AUs); 1000 ns keeps them exact.
pub fn truehd_mkv_timestamp(n: u64, rate: u32, scale_ns: u64) -> u64 {
    let ns = n * TRUEHD_BASE_SAMPLES_PER_AU as u64 * 1_000_000_000 / truehd_base_rate(rate) as u64;
    ns / scale_ns.max(1)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ac3Frame {
    pub offset: usize,
    pub len: usize,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
    pub samples: u32,
}

impl Ac3Frame {
    pub fn duration_ms(&self) -> f64 {
        self.samples as f64 * 1000.0 / self.sample_rate as f64
    }
}

/// One TrueHD access unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrueHdAu {
    pub offset: usize,
    pub len: usize,
    /// Carries a major sync (stream configuration header).
    pub major_sync: bool,
}

/// A parsed TrueHD elementary stream.
#[derive(Clone, Debug, Default)]
pub struct TrueHdStream {
    /// Bytes before the first major sync (kept, emitted first).
    pub leading: usize,
    pub aus: Vec<TrueHdAu>,
    /// Bytes after the last whole AU (a cut-off final unit, kept).
    pub trailing: usize,
    pub sample_rate: u32,
    pub major_syncs: u32,
    /// Largest gap between major syncs, in AUs.
    pub max_major_sync_interval: u32,
    pub warnings: Vec<String>,
}

impl TrueHdStream {
    pub fn samples_per_au(&self) -> u32 {
        truehd_samples_per_au(self.sample_rate)
    }
    pub fn base_rate(&self) -> u32 {
        truehd_base_rate(self.sample_rate)
    }
    pub fn duration_ms(&self) -> f64 {
        truehd_au_time_ms(self.aus.len() as u64, self.sample_rate)
    }
}

#[derive(Clone, Debug)]
pub enum LaceError {
    EmptyAc3,
    Ac3Gap { offset: usize },
    Ac3Truncated { offset: usize },
    NoTrueHdSync,
    TrueHdCorrupt { offset: usize },
    UnsupportedAc3 { offset: usize, reason: String },
}

impl fmt::Display for LaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaceError::EmptyAc3 => write!(f, "The AC-3 core file has no frames."),
            LaceError::Ac3Gap { offset } => write!(
                f,
                "The AC-3 core has a gap or junk at byte {} - expected a 0x0B77 frame sync.",
                offset
            ),
            LaceError::Ac3Truncated { offset } => write!(
                f,
                "The AC-3 core ends in the middle of a frame starting at byte {}.",
                offset
            ),
            LaceError::NoTrueHdSync => write!(
                f,
                "No TrueHD major sync (F8726FBA) was found - is this really a TrueHD stream?"
            ),
            LaceError::TrueHdCorrupt { offset } => write!(
                f,
                "The TrueHD access unit at byte {} has an impossible length - the stream is damaged.",
                offset
            ),
            LaceError::UnsupportedAc3 { offset, reason } => write!(
                f,
                "The AC-3 frame at byte {} cannot be used: {}",
                offset, reason
            ),
        }
    }
}

impl std::error::Error for LaceError {}

/// Parse every AC-3 frame in `data`, requiring them back to back.
pub fn parse_ac3_frames(data: &[u8]) -> Result<Vec<Ac3Frame>, LaceError> {
    let mut frames = Vec::new();
    let mut off = 0usize;
    while off < data.len() {
        if off + 8 > data.len() {
            return Err(LaceError::Ac3Truncated { offset: off });
        }
        if data[off] != 0x0b || data[off + 1] != 0x77 {
            return Err(LaceError::Ac3Gap { offset: off });
        }
        let fscod = (data[off + 4] >> 6) & 0x03;
        let frmsizecod = data[off + 4] & 0x3f;
        let bsid = (data[off + 5] >> 3) & 0x1f;
        if fscod > 2 {
            return Err(LaceError::UnsupportedAc3 {
                offset: off,
                reason: format!("reserved sample-rate code {}", fscod),
            });
        }
        if bsid > 10 {
            return Err(LaceError::UnsupportedAc3 {
                offset: off,
                reason: format!("bitstream id {} is E-AC-3/other, not plain AC-3", bsid),
            });
        }
        let idx = (frmsizecod >> 1) as usize;
        if idx >= AC3_BITRATES_KBPS.len() {
            return Err(LaceError::UnsupportedAc3 {
                offset: off,
                reason: format!("reserved frame size code {}", frmsizecod),
            });
        }
        let sample_rate = AC3_SAMPLE_RATES[fscod as usize];
        let bitrate = AC3_BITRATES_KBPS[idx];
        // Exact size in bytes at this rate, rounded up to the even word count.
        let bytes = (bitrate as u64 * 1000 * AC3_SAMPLES_PER_FRAME as u64)
            / (sample_rate as u64 * 8);
        let len = ((bytes + 1) & !1) as usize;
        if off + len > data.len() {
            return Err(LaceError::Ac3Truncated { offset: off });
        }
        frames.push(Ac3Frame {
            offset: off,
            len,
            sample_rate,
            bitrate_kbps: bitrate,
            samples: AC3_SAMPLES_PER_FRAME,
        });
        off += len;
    }
    if frames.is_empty() {
        return Err(LaceError::EmptyAc3);
    }
    Ok(frames)
}

fn is_major_sync_at(data: &[u8], au_start: usize) -> Option<bool> {
    let s = data.get(au_start + 4..au_start + 8)?;
    if s == TRUEHD_MAJOR_SYNC {
        Some(true)
    } else if s == MLP_MAJOR_SYNC {
        Some(false)
    } else {
        None
    }
}

/// Walk a TrueHD stream access unit by access unit.
pub fn parse_truehd(data: &[u8]) -> Result<TrueHdStream, LaceError> {
    // First major sync: the sync word sits 4 bytes into its AU.
    let first = (0..data.len().saturating_sub(7))
        .find(|&i| is_major_sync_at(data, i).is_some())
        .ok_or(LaceError::NoTrueHdSync)?;
    let mut st = TrueHdStream {
        leading: first,
        sample_rate: 48_000,
        ..Default::default()
    };
    if first > 0 {
        st.warnings.push(format!(
            "{} byte(s) before the first TrueHD major sync were kept as-is.",
            first
        ));
    }
    // Rate from the first major sync (TrueHD only; MLP stays at 48 kHz).
    if is_major_sync_at(data, first) == Some(true) {
        let code = data.get(first + 8).map(|b| b >> 4).unwrap_or(0);
        match truehd_rate_from_code(code) {
            Some(r) => st.sample_rate = r,
            None => st.warnings.push(format!(
                "Unknown TrueHD sampling-frequency code {}; timing assumes 48 kHz.",
                code
            )),
        }
    } else {
        st.warnings
            .push("This is an MLP stream, not TrueHD; timing assumes 48 kHz.".into());
    }

    let mut off = first;
    let mut since_sync: u32 = 0;
    while off < data.len() {
        if off + 4 > data.len() {
            st.trailing = data.len() - off;
            break;
        }
        let words = (((data[off] & 0x0f) as usize) << 8) | data[off + 1] as usize;
        let len = words * 2;
        if len < 4 {
            return Err(LaceError::TrueHdCorrupt { offset: off });
        }
        if off + len > data.len() {
            st.trailing = data.len() - off;
            st.warnings.push(format!(
                "The last TrueHD access unit (byte {}) is cut off; its {} byte(s) were kept.",
                off,
                st.trailing
            ));
            break;
        }
        let major = is_major_sync_at(data, off).is_some();
        if major {
            st.major_syncs += 1;
            if !st.aus.is_empty() {
                st.max_major_sync_interval = st.max_major_sync_interval.max(since_sync);
            }
            since_sync = 0;
        }
        since_sync += 1;
        st.aus.push(TrueHdAu {
            offset: off,
            len,
            major_sync: major,
        });
        off += len;
    }
    st.max_major_sync_interval = st.max_major_sync_interval.max(since_sync);
    if st.aus.is_empty() {
        return Err(LaceError::NoTrueHdSync);
    }
    Ok(st)
}

/// One entry of the sync map (one per AC-3 frame).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncPoint {
    pub ac3_frame: u32,
    /// AC-3 frame start (ms).
    pub time_ms: f64,
    /// AC-3 frame start on the 90 kHz clock (2880 ticks per 48 kHz frame).
    pub ac3_pts_90k: u64,
    pub ac3_offset: u64,
    /// TrueHD AU that starts at or right after the AC-3 frame start.
    pub truehd_au: u32,
    /// Byte offset of that AU in the TrueHD source.
    pub truehd_offset: u64,
    pub truehd_time_ms: f64,
    /// That AU's PTS (75 ticks per AU in the 48 kHz family).
    pub truehd_pts_90k: u64,
    /// Where the AC-3 frame was written in the laced stream (0 when paired).
    pub laced_offset: u64,
    /// The AC-3 frame starts exactly on a TrueHD AU boundary
    /// (every 5th frame / 192 AUs when both run at 48 kHz).
    pub exact_alignment: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LacedOutput {
    /// The interleaved `.thd+ac3` bytes (empty in paired mode).
    pub laced: Vec<u8>,
    /// Paired elementary streams (empty in interleaved mode).
    pub truehd: Vec<u8>,
    pub ac3: Vec<u8>,
    pub sync_map: Vec<SyncPoint>,
    pub program_ms: f64,
    pub truehd_aus: u32,
    pub truehd_rate: u32,
    pub warnings: Vec<String>,
}

/// Exact timing shared by both modes.
struct Timing {
    ac3_frames: Vec<Ac3Frame>,
    thd: TrueHdStream,
    warnings: Vec<String>,
    program_ms: f64,
}

fn prepare(truehd: &[u8], ac3: &[u8]) -> Result<Timing, LaceError> {
    let ac3_frames = parse_ac3_frames(ac3)?;
    let thd = parse_truehd(truehd)?;
    let mut warnings = thd.warnings.clone();
    let ac3_rate = ac3_frames[0].sample_rate;
    if truehd_base_rate(ac3_rate) != thd.base_rate() || ac3_rate == 32_000 {
        warnings.push(format!(
            "The AC-3 core runs at {} Hz but TrueHD at {} Hz; Blu-ray needs both in the 48 kHz family.",
            ac3_rate, thd.sample_rate
        ));
    }
    let ac3_ms = ac3_frames.len() as f64 * AC3_SAMPLES_PER_FRAME as f64 * 1000.0 / ac3_rate as f64;
    let thd_ms = thd.duration_ms();
    if (ac3_ms - thd_ms).abs() > 32.0 {
        warnings.push(format!(
            "TrueHD lasts {:.3} s but the AC-3 core {:.3} s; they should match within one AC-3 frame.",
            thd_ms / 1000.0,
            ac3_ms / 1000.0
        ));
    }
    if thd.max_major_sync_interval > TRUEHD_TYPICAL_MAJOR_SYNC_INTERVAL * (thd.sample_rate / thd.base_rate()).max(1) {
        warnings.push(format!(
            "TrueHD major syncs are up to {} access units apart (typically {} or fewer); seeking may be slow.",
            thd.max_major_sync_interval, TRUEHD_TYPICAL_MAJOR_SYNC_INTERVAL
        ));
    }
    Ok(Timing {
        ac3_frames,
        thd,
        warnings,
        program_ms: ac3_ms.max(thd_ms),
    })
}

/// Index of the first TrueHD AU starting at or after AC-3 frame `k`, and
/// whether it starts exactly there. Pure integer maths:
/// AU n starts at n*40/base s, AC-3 frame k at k*1536/ac3_rate s.
fn au_at_ac3_frame(k: u64, ac3_rate: u32, base: u32) -> (u64, bool) {
    let num = k * AC3_SAMPLES_PER_FRAME as u64 * base as u64;
    let den = TRUEHD_BASE_SAMPLES_PER_AU as u64 * ac3_rate as u64;
    let n = num.div_ceil(den);
    (n, num % den == 0)
}

fn ac3_pts_90k(k: u64, ac3_rate: u32) -> u64 {
    k * AC3_SAMPLES_PER_FRAME as u64 * PTS_CLOCK_HZ / ac3_rate as u64
}

fn sync_point(t: &Timing, k: usize, laced_offset: u64, source_len: usize) -> SyncPoint {
    let f = &t.ac3_frames[k];
    let rate = t.thd.sample_rate;
    let (n, exact) = au_at_ac3_frame(k as u64, f.sample_rate, t.thd.base_rate());
    let truehd_offset = t
        .thd
        .aus
        .get(n as usize)
        .map(|a| a.offset)
        .unwrap_or(source_len) as u64;
    SyncPoint {
        ac3_frame: k as u32,
        time_ms: k as f64 * AC3_SAMPLES_PER_FRAME as f64 * 1000.0 / f.sample_rate as f64,
        ac3_pts_90k: ac3_pts_90k(k as u64, f.sample_rate),
        ac3_offset: f.offset as u64,
        truehd_au: n as u32,
        truehd_offset,
        truehd_time_ms: truehd_au_time_ms(n, rate),
        truehd_pts_90k: truehd_au_pts_90k(n, rate),
        laced_offset,
        exact_alignment: exact,
    }
}

/// Interleave TrueHD access units and AC-3 frames, preserving every byte of
/// both inputs in order. Each AC-3 frame goes in front of the first TrueHD
/// AU that starts at or after the frame's start time.
pub fn lace_interleaved(truehd: &[u8], ac3: &[u8]) -> Result<LacedOutput, LaceError> {
    let t = prepare(truehd, ac3)?;
    let mut out: Vec<u8> = Vec::with_capacity(truehd.len() + ac3.len());
    let mut sync_map = Vec::with_capacity(t.ac3_frames.len());
    // Leading bytes before the first major sync stay at the front.
    out.extend_from_slice(&truehd[..t.thd.leading]);
    let base = t.thd.base_rate();
    let mut ai = 0usize;
    for (n, au) in t.thd.aus.iter().enumerate() {
        while ai < t.ac3_frames.len() {
            let (first_au, _) = au_at_ac3_frame(ai as u64, t.ac3_frames[ai].sample_rate, base);
            if first_au > n as u64 {
                break;
            }
            let f = &t.ac3_frames[ai];
            sync_map.push(sync_point(&t, ai, out.len() as u64, truehd.len()));
            out.extend_from_slice(&ac3[f.offset..f.offset + f.len]);
            ai += 1;
        }
        out.extend_from_slice(&truehd[au.offset..au.offset + au.len]);
    }
    // Cut-off tail of the TrueHD stream, then any AC-3 frames that start
    // after the last TrueHD AU (no byte is ever dropped).
    out.extend_from_slice(&truehd[truehd.len() - t.thd.trailing..]);
    while ai < t.ac3_frames.len() {
        let f = &t.ac3_frames[ai];
        sync_map.push(sync_point(&t, ai, out.len() as u64, truehd.len()));
        out.extend_from_slice(&ac3[f.offset..f.offset + f.len]);
        ai += 1;
    }
    Ok(LacedOutput {
        laced: out,
        truehd: Vec::new(),
        ac3: Vec::new(),
        sync_map,
        program_ms: t.program_ms,
        truehd_aus: t.thd.aus.len() as u32,
        truehd_rate: t.thd.sample_rate,
        warnings: t.warnings,
    })
}

/// Paired-stream mode: keep TrueHD and AC-3 separate and emit the exact
/// sync map (AC-3 frame -> PTS -> TrueHD AU) for downstream muxing.
pub fn lace_paired(truehd: &[u8], ac3: &[u8]) -> Result<LacedOutput, LaceError> {
    let t = prepare(truehd, ac3)?;
    let sync_map = (0..t.ac3_frames.len())
        .map(|k| sync_point(&t, k, 0, truehd.len()))
        .collect();
    Ok(LacedOutput {
        laced: Vec::new(),
        truehd: truehd.to_vec(),
        ac3: ac3.to_vec(),
        sync_map,
        program_ms: t.program_ms,
        truehd_aus: t.thd.aus.len() as u32,
        truehd_rate: t.thd.sample_rate,
        warnings: t.warnings,
    })
}

/// Write the sync map as a small CSV next to the paired streams.
pub fn sync_map_csv(points: &[SyncPoint]) -> String {
    let mut s = String::from(
        "ac3_frame,time_ms,ac3_pts_90k,ac3_offset,truehd_au,truehd_offset,truehd_time_ms,truehd_pts_90k,exact_alignment\n",
    );
    for p in points {
        s.push_str(&format!(
            "{},{:.6},{},{},{},{},{:.6},{},{}\n",
            p.ac3_frame,
            p.time_ms,
            p.ac3_pts_90k,
            p.ac3_offset,
            p.truehd_au,
            p.truehd_offset,
            p.truehd_time_ms,
            p.truehd_pts_90k,
            p.exact_alignment
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ac3_frame(bitrate_code: u8) -> Vec<u8> {
        // sync + crc1 + fscod/frmsizecod + bsid + padding
        let mut h = vec![0x0b, 0x77, 0x00, 0x00, (0b00 << 6) | bitrate_code, 0x40];
        let idx = (bitrate_code >> 1) as usize;
        let bytes = (AC3_BITRATES_KBPS[idx] as u64 * 1000 * 1536) / (48_000 * 8);
        let len = ((bytes + 1) & !1) as usize;
        h.resize(len, 0);
        h
    }

    /// A synthetic TrueHD AU of `len` bytes (even), optionally a major sync
    /// with the given sampling-frequency code.
    fn truehd_au(len: usize, major: Option<u8>) -> Vec<u8> {
        let words = len / 2;
        let mut b = vec![0xa0 | ((words >> 8) as u8 & 0x0f), words as u8, 0x00, 0x00];
        if let Some(code) = major {
            b.extend(TRUEHD_MAJOR_SYNC);
            b.push(code << 4);
        }
        b.resize(len, 0x55);
        b
    }

    /// `count` AUs with a major sync every `interval`.
    fn truehd_stream(count: usize, interval: usize, code: u8) -> Vec<u8> {
        let mut v = Vec::new();
        for n in 0..count {
            let major = if n % interval == 0 { Some(code) } else { None };
            v.extend(truehd_au(40 + (n % 7) * 2, major));
        }
        v
    }

    #[test]
    fn exact_timing_constants() {
        assert_eq!(PTS_CLOCK_HZ / TRUEHD_AU_PER_SEC_48K as u64, TRUEHD_PTS_TICKS_PER_AU_48K);
        for rate in [48_000, 96_000, 192_000] {
            assert_eq!(truehd_au_pts_90k(1, rate), 75);
            assert_eq!(truehd_au_pts_90k(1200, rate), 90_000);
            assert!((truehd_au_time_ms(1, rate) - 1000.0 / 1200.0).abs() < 1e-12);
        }
        assert_eq!(truehd_samples_per_au(48_000), 40);
        assert_eq!(truehd_samples_per_au(96_000), 80);
        assert_eq!(truehd_samples_per_au(192_000), 160);
        assert_eq!(truehd_samples_per_au(44_100), 40);
        assert_eq!(truehd_samples_per_au(88_200), 80);
        assert_eq!(truehd_samples_per_au(176_400), 160);
        assert!((truehd_au_time_ms(1, 44_100) - 0.907029).abs() < 1e-6);
        assert!((truehd_au_time_ms(2, 176_400) * 1102.5 / 2.0 - 1000.0).abs() < 1e-9);
        assert_eq!(ac3_pts_90k(1, 48_000), AC3_PTS_TICKS_PER_FRAME_48K);
        assert_eq!(truehd_mp4_sample_delta(96_000), 80);
        // 5 AC-3 frames = 192 AUs = 160 ms, exactly.
        assert_eq!(au_at_ac3_frame(5, 48_000, 48_000), (192, true));
        assert_eq!(au_at_ac3_frame(1, 48_000, 48_000), (39, false)); // 38.4 -> next AU
        assert_eq!(AC3_FRAMES_PER_REALIGN as u64 * 1536 / 40, TRUEHD_AUS_PER_REALIGN as u64);
    }

    #[test]
    fn matroska_millisecond_jitter_and_microsecond_precision() {
        let ms: Vec<u64> = (0..7).map(|n| truehd_mkv_timestamp(n, 48_000, 1_000_000)).collect();
        assert_eq!(ms, vec![0, 0, 1, 2, 3, 4, 5]);
        assert_eq!(truehd_mkv_timestamp(6, 48_000, 1_000), 5_000);
        assert_eq!(truehd_mkv_timestamp(1, 48_000, 1_000), 833);
    }

    #[test]
    fn ac3_frames_parse_exactly() {
        let mut data = Vec::new();
        for _ in 0..3 {
            data.extend(ac3_frame(36)); // 640 kbps
        }
        let frames = parse_ac3_frames(&data).unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].len, 2560);
        assert_eq!(frames[0].bitrate_kbps, 640);
        assert!((frames[0].duration_ms() - 32.0).abs() < 1e-9);
    }

    #[test]
    fn ac3_garbage_is_reported_not_ignored() {
        let mut data = ac3_frame(36);
        data.extend([0u8; 32]);
        match parse_ac3_frames(&data) {
            Err(LaceError::Ac3Gap { .. }) => {}
            other => panic!("expected a gap error, got {:?}", other),
        }
    }

    #[test]
    fn truehd_walks_every_access_unit() {
        let data = truehd_stream(300, 128, 1); // 96 kHz
        let st = parse_truehd(&data).unwrap();
        assert_eq!(st.aus.len(), 300);
        assert_eq!(st.sample_rate, 96_000);
        assert_eq!(st.samples_per_au(), 80);
        assert_eq!(st.major_syncs, 3);
        assert_eq!(st.max_major_sync_interval, 128);
        assert_eq!(st.leading, 0);
        assert_eq!(st.trailing, 0);
        assert!((st.duration_ms() - 250.0).abs() < 1e-9);
    }

    #[test]
    fn truehd_rejects_streams_without_sync() {
        match parse_truehd(&[0u8; 100]) {
            Err(LaceError::NoTrueHdSync) => {}
            other => panic!("expected NoTrueHdSync, got {:?}", other),
        }
    }

    #[test]
    fn interleaving_is_sample_exact_and_lossless() {
        // 10 AC-3 frames = 320 ms = 384 AUs at 48 kHz.
        let ac3: Vec<u8> = (0..10).flat_map(|_| ac3_frame(36)).collect();
        let thd = truehd_stream(384, 128, 0);
        let out = lace_interleaved(&thd, &ac3).unwrap();
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        assert!((out.program_ms - 320.0).abs() < 1e-9);
        assert_eq!(out.truehd_aus, 384);
        assert_eq!(out.laced.len(), thd.len() + ac3.len());
        assert_eq!(out.sync_map.len(), 10);
        // Frame k sits before AU ceil(38.4k); exact every 5 frames.
        let expect = [0u32, 39, 77, 116, 154, 192, 231, 269, 308, 346];
        for (k, p) in out.sync_map.iter().enumerate() {
            assert_eq!(p.truehd_au, expect[k]);
            assert_eq!(p.ac3_pts_90k, 2880 * k as u64);
            assert_eq!(p.truehd_pts_90k, 75 * expect[k] as u64);
            assert_eq!(p.exact_alignment, k % 5 == 0);
        }
        // Removing the AC-3 frames gives back the TrueHD stream byte for byte.
        let mut stripped = out.laced.clone();
        for p in out.sync_map.iter().rev() {
            let at = p.laced_offset as usize;
            assert_eq!(&stripped[at..at + 2], &[0x0b, 0x77]);
            stripped.drain(at..at + 2560);
        }
        assert_eq!(stripped, thd);
    }

    #[test]
    fn paired_mode_keeps_streams_separate_and_maps_sync() {
        let ac3 = [ac3_frame(36), ac3_frame(36)].concat();
        let thd = truehd_stream(77, 128, 0);
        let out = lace_paired(&thd, &ac3).unwrap();
        assert!(out.laced.is_empty());
        assert_eq!(out.truehd, thd);
        assert_eq!(out.ac3, ac3);
        assert_eq!(out.sync_map.len(), 2);
        assert_eq!(out.sync_map[0].ac3_offset, 0);
        assert_eq!(out.sync_map[1].ac3_offset, 2560);
        assert_eq!(out.sync_map[1].truehd_au, 39);
        let csv = sync_map_csv(&out.sync_map);
        assert!(csv.starts_with("ac3_frame,time_ms,ac3_pts_90k"));
        assert_eq!(csv.lines().count(), 3);
    }

    #[test]
    fn missing_truehd_sync_is_an_error() {
        let ac3 = ac3_frame(36);
        match lace_interleaved(&[0u8; 100], &ac3) {
            Err(LaceError::NoTrueHdSync) => {}
            other => panic!("expected NoTrueHdSync, got {:?}", other),
        }
    }
}
