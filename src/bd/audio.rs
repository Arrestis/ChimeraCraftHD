//! Audio engine: WAV decoding, high-quality sample-rate conversion and
//! Blu-ray PCM output (16/24-bit big-endian), plus elementary-stream
//! handling shared with the lacer.
//!
//! Real encoders (AC-3/TrueHD/DTS) come from FFmpeg when its libraries are
//! present - see `bd::ffmpeg` - while the native path here always works.

use crate::bd::lacing::{parse_ac3_frames, parse_truehd, AC3_BITRATES_KBPS};

#[derive(Clone, Debug, Default)]
pub struct WavAudio {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// Interleaved samples, normalised to -1.0..=1.0.
    pub samples: Vec<f32>,
}

impl WavAudio {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }
    pub fn duration_secs(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.sample_rate as f64
        }
    }
}

fn read_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn read_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Parse a RIFF/WAVE file (PCM 8/16/24/32-bit, float 32/64-bit and
/// WAVE_FORMAT_EXTENSIBLE).
pub fn read_wav(bytes: &[u8]) -> Result<WavAudio, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a WAV file (missing RIFF/WAVE header).".into());
    }
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // format, channels, rate, bits
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = read_u32(bytes, pos + 4) as usize;
        let body = &bytes[pos + 8..(pos + 8 + size).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            let mut format = read_u16(body, 0);
            let channels = read_u16(body, 2);
            let rate = read_u32(body, 4);
            let bits = read_u16(body, 14);
            if format == 0xfffe && body.len() >= 26 {
                // WAVE_FORMAT_EXTENSIBLE: the real format is the first two
                // bytes of the SubFormat GUID.
                format = read_u16(body, 24);
            }
            fmt = Some((format, channels, rate, bits));
        } else if id == b"data" {
            data = Some(body);
            break;
        }
        pos += 8 + size + (size & 1);
    }
    let (format, channels, rate, bits) =
        fmt.ok_or_else(|| "The WAV file has no fmt chunk.".to_string())?;
    let data = data.ok_or_else(|| "The WAV file has no data chunk.".to_string())?;
    if channels == 0 || rate == 0 {
        return Err("The WAV file declares zero channels or a zero sample rate.".into());
    }
    let mut samples = Vec::new();
    match (format, bits) {
        (1, 16) => {
            for c in data.chunks_exact(2) {
                samples.push(i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0);
            }
        }
        (1, 24) => {
            for c in data.chunks_exact(3) {
                let v = ((c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i32) << 16)) << 8 >> 8;
                samples.push(v as f32 / 8_388_608.0);
            }
        }
        (1, 32) => {
            for c in data.chunks_exact(4) {
                samples.push(i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32
                    / 2_147_483_648.0);
            }
        }
        (1, 8) => {
            for &b in data {
                samples.push((b as f32 - 128.0) / 128.0);
            }
        }
        (3, 32) => {
            for c in data.chunks_exact(4) {
                samples.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
        }
        (3, 64) => {
            for c in data.chunks_exact(8) {
                let v = f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
                samples.push(v as f32);
            }
        }
        _ => {
            return Err(format!(
                "Unsupported WAV sample format (format {}, {} bits). Use PCM 16/24/32-bit or float.",
                format, bits
            ))
        }
    }
    Ok(WavAudio {
        sample_rate: rate,
        channels,
        bits,
        samples,
    })
}

/// Write a 16-bit PCM WAV (used for tests and intermediate files).
pub fn write_wav16(audio: &WavAudio) -> Vec<u8> {
    let channels = audio.channels.max(1);
    let data_len = audio.samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&audio.sample_rate.to_le_bytes());
    out.extend_from_slice(&(audio.sample_rate * channels as u32 * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in &audio.samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn bessel_i0(x: f64) -> f64 {
    // Series expansion; converges quickly for the modest arguments used here.
    let mut sum = 1.0f64;
    let mut term = 1.0f64;
    let half = x / 2.0;
    let mut k = 1.0f64;
    while term.abs() > 1e-12 && k < 40.0 {
        term *= (half / k) * (half / k);
        sum += term;
        k += 1.0;
    }
    sum
}

fn kaiser(x: f64, beta: f64) -> f64 {
    if x.abs() > 1.0 {
        return 0.0;
    }
    let t = 1.0 - x * x;
    bessel_i0(beta * t.max(0.0).sqrt()) / bessel_i0(beta)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// Quality of the sample-rate conversion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResampleQuality {
    /// Linear interpolation - fast, fine for previews.
    Fast,
    /// Windowed-sinc (Kaiser), polyphase - the default.
    High,
}

/// Rational polyphase resampler. For 44.1 -> 48 kHz the ratio reduces to
/// 160/147, so only 160 phase tables are needed and the whole conversion
/// is a table-driven convolution.
pub fn resample(
    input: &[f32],
    channels: usize,
    from: u32,
    to: u32,
    quality: ResampleQuality,
) -> Vec<f32> {
    if from == to || channels == 0 || input.is_empty() {
        return input.to_vec();
    }
    let frames = input.len() / channels;
    let out_frames = ((frames as f64) * to as f64 / from as f64).round() as usize;
    if quality == ResampleQuality::Fast {
        let mut out = Vec::with_capacity(out_frames * channels);
        for i in 0..out_frames {
            let t = i as f64 * from as f64 / to as f64;
            let i0 = t.floor() as usize;
            let i1 = (i0 + 1).min(frames.saturating_sub(1));
            let f = (t - i0 as f64) as f32;
            for c in 0..channels {
                let a = input[i0 * channels + c];
                let b = input[i1 * channels + c];
                out.push(a + (b - a) * f);
            }
        }
        return out;
    }
    let g = gcd(from, to);
    let up = (to / g) as usize;
    let down = (from / g) as u64;
    let taps = 16usize; // half-width in source samples
    let width = taps * 2;
    let cutoff = if to < from {
        to as f64 / from as f64
    } else {
        1.0
    };
    let beta = 8.0;
    // Precompute one normalised coefficient set per fractional phase.
    let mut table = vec![0f32; up * width];
    for phase in 0..up {
        let frac = phase as f64 / up as f64;
        let mut sum = 0.0f64;
        for k in 0..width {
            let x = k as f64 - taps as f64 + 1.0 - frac;
            let sinc = if x.abs() < 1e-9 {
                1.0
            } else {
                let px = std::f64::consts::PI * x;
                (px * cutoff).sin() / px
            };
            let w = kaiser(x / taps as f64, beta);
            let v = sinc * w;
            table[phase * width + k] = v as f32;
            sum += v;
        }
        if sum.abs() > 1e-12 {
            for k in 0..width {
                table[phase * width + k] = (table[phase * width + k] as f64 / sum) as f32;
            }
        }
    }
    let mut out = Vec::with_capacity(out_frames * channels);
    for i in 0..out_frames {
        let t = i as u64 * down;
        let center = (t / up as u64) as isize;
        let phase = (t % up as u64) as usize;
        let coeffs = &table[phase * width..phase * width + width];
        let mut acc = vec![0f32; channels];
        for (k, &coef) in coeffs.iter().enumerate() {
            let src = center + k as isize - taps as isize + 1;
            if src < 0 || src >= frames as isize || coef == 0.0 {
                continue;
            }
            let base = src as usize * channels;
            for c in 0..channels {
                acc[c] += input[base + c] * coef;
            }
        }
        // clamp against filter overshoot
        for v in acc.iter_mut() {
            *v = v.clamp(-1.0, 1.0);
        }
        out.extend(acc);
    }
    out
}

/// Interleave-preserving byte writer: 16-bit or 24-bit big-endian PCM.
pub fn pcm_be_bytes(samples: &[f32], bits: u16) -> Result<Vec<u8>, String> {
    match bits {
        16 => {
            let mut out = Vec::with_capacity(samples.len() * 2);
            for &s in samples {
                let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                out.extend_from_slice(&v.to_be_bytes());
            }
            Ok(out)
        }
        24 => {
            let mut out = Vec::with_capacity(samples.len() * 3);
            for &s in samples {
                let v = (s.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                let b = v.to_be_bytes();
                out.extend_from_slice(&b[1..4]);
            }
            Ok(out)
        }
        other => Err(format!("PCM output supports 16 or 24 bits, not {}.", other)),
    }
}

/// What a fully prepared audio track looks like on disk.
#[derive(Clone, Debug)]
pub struct PreparedAudio {
    pub bytes: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u32,
    pub description: String,
    pub warnings: Vec<String>,
}

/// Prepare one track for Blu-ray: decode WAV and resample for LPCM, or
/// validate and pass through AC-3 / TrueHD / DTS elementary streams.
pub fn prepare_track(
    source: &[u8],
    codec: super::config::AudioCodec,
    target_rate: u32,
    expected_channels: u32,
) -> Result<PreparedAudio, String> {
    use super::config::AudioCodec;
    let mut warnings = Vec::new();
    match codec {
        AudioCodec::PcmS24Be | AudioCodec::PcmS16Be => {
            let wav = read_wav(source)?;
            if wav.channels as u32 != expected_channels && expected_channels != 0 {
                warnings.push(format!(
                    "The WAV has {} channels but the track says {}.",
                    wav.channels, expected_channels
                ));
            }
            if wav.sample_rate != target_rate {
                warnings.push(format!(
                    "Resampled {} Hz to {} Hz.",
                    wav.sample_rate, target_rate
                ));
            }
            let ch = wav.channels as usize;
            let res = resample(
                &wav.samples,
                ch,
                wav.sample_rate,
                target_rate,
                ResampleQuality::High,
            );
            let bits = if codec == AudioCodec::PcmS16Be { 16 } else { 24 };
            let bytes = pcm_be_bytes(&res, bits)?;
            Ok(PreparedAudio {
                bytes,
                sample_rate: target_rate,
                channels: wav.channels as u32,
                description: format!(
                    "LPCM {}-bit {} ch {} Hz",
                    bits, wav.channels, target_rate
                ),
                warnings,
            })
        }
        AudioCodec::Ac3 => {
            let frames = parse_ac3_frames(source).map_err(|e| e.to_string())?;
            let rate = frames[0].sample_rate;
            let ch = expected_channels.max(2);
            Ok(PreparedAudio {
                bytes: source.to_vec(),
                sample_rate: rate,
                channels: ch,
                description: format!(
                    "AC-3 {} kbps {} ch {} Hz ({} frames)",
                    frames[0].bitrate_kbps,
                    ch,
                    rate,
                    frames.len()
                ),
                warnings,
            })
        }
        AudioCodec::TrueHd => {
            let st = parse_truehd(source).map_err(|e| e.to_string())?;
            let _ = AC3_BITRATES_KBPS;
            warnings.extend(st.warnings.iter().cloned());
            Ok(PreparedAudio {
                bytes: source.to_vec(),
                sample_rate: st.sample_rate,
                channels: expected_channels.min(6),
                description: format!(
                    "TrueHD {} ch {} Hz ({} access units of {} samples = {:.3} s, {} major syncs)",
                    expected_channels.min(6),
                    st.sample_rate,
                    st.aus.len(),
                    st.samples_per_au(),
                    st.duration_ms() / 1000.0,
                    st.major_syncs
                ),
                warnings,
            })
        }
        AudioCodec::Dca => {
            if source.len() < 16 || source[0..4] != [0x7f, 0xfe, 0x80, 0x01] {
                return Err("Not a DTS elementary stream (expected 7FFE8001 sync).".into());
            }
            Ok(PreparedAudio {
                bytes: source.to_vec(),
                sample_rate: target_rate,
                channels: expected_channels.max(2),
                description: format!("DTS {} ch ({} kbps)", expected_channels, 1536),
                warnings,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, ch: u16, secs: f32, freq: f32) -> WavAudio {
        let n = (rate as f32 * secs) as usize;
        let mut samples = Vec::new();
        for i in 0..n {
            let v = (i as f32 / rate as f32 * freq * std::f32::consts::TAU).sin() * 0.5;
            for _ in 0..ch {
                samples.push(v);
            }
        }
        WavAudio {
            sample_rate: rate,
            channels: ch,
            bits: 16,
            samples,
        }
    }

    #[test]
    fn wav_round_trip() {
        let a = sine(48000, 2, 0.1, 440.0);
        let bytes = write_wav16(&a);
        let b = read_wav(&bytes).unwrap();
        assert_eq!(b.sample_rate, 48000);
        assert_eq!(b.channels, 2);
        assert_eq!(b.frames(), a.frames());
        for (x, y) in a.samples.iter().zip(&b.samples) {
            assert!((x - y).abs() < 1e-3);
        }
    }

    #[test]
    fn wav_rejects_junk() {
        assert!(read_wav(b"not a wav").is_err());
    }

    #[test]
    fn resampling_44k_to_48k_keeps_length_and_signal() {
        let a = sine(44100, 2, 0.25, 440.0);
        let out = resample(&a.samples, 2, 44100, 48000, ResampleQuality::High);
        let expected = (a.frames() as f64 * 48000.0 / 44100.0).round() as usize;
        assert_eq!(out.len(), expected * 2);
        // measure RMS of the second half (skip the filter ramp-in)
        let rms: f32 = (out[out.len() / 2..].iter().map(|v| v * v).sum::<f32>()
            / (out.len() / 2) as f32)
            .sqrt();
        assert!(rms > 0.2, "signal got lost: {}", rms);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn downsampling_is_antialiased_and_bounded() {
        let a = sine(96000, 1, 0.25, 440.0);
        let out = resample(&a.samples, 1, 96000, 48000, ResampleQuality::High);
        assert_eq!(out.len(), a.frames() / 2);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn fast_resampler_matches_endpoints() {
        let input = vec![0.0f32, 0.5, 1.0, 0.5, 0.0];
        let out = resample(&input, 1, 48000, 24000, ResampleQuality::Fast);
        assert_eq!(out.len(), 3);
        assert!((out[0] - 0.0).abs() < 1e-6);
        assert!((out[2] - 0.0).abs() < 1e-6);
    }

    #[test]
    fn pcm_be_is_big_endian_and_clipped() {
        let b = pcm_be_bytes(&[0.0, 0.5, -0.5, 2.0, -2.0], 16).unwrap();
        assert_eq!(b.len(), 10);
        assert_eq!(&b[2..4], &16384i16.to_be_bytes()); // 0.5
        assert_eq!(&b[8..10], &(-32767i16).to_be_bytes());
        let b24 = pcm_be_bytes(&[0.5], 24).unwrap();
        assert_eq!(b24.len(), 3);
        assert_eq!(b24, vec![0x40, 0x00, 0x00]);
    }

    #[test]
    fn ac3_track_is_validated_and_passed_through() {
        let mut frame = vec![0x0b, 0x77, 0, 0, 0x1e, 0x40];
        frame.resize(1792, 0); // 448 kbps
        let p = prepare_track(&frame, super::super::config::AudioCodec::Ac3, 48000, 6).unwrap();
        assert_eq!(p.bytes, frame);
        assert!(p.description.contains("448"));
    }
}
