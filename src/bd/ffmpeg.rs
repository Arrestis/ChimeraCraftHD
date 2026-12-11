//! FFmpeg library bridge (libavcodec/libavformat/libavutil/libswresample).
//!
//! Like libx264, the FFmpeg libraries are opened at runtime with
//! `libloading` so the app builds without development headers. The opaque
//! API is used to report the installed version and which encoders exist
//! (`ac3`, `truehd`, `pcm_s24be`, `pcm_s16be`, `dca`, `libx264`, `libx265`),
//! and to build the exact FFmpeg option strings the pipeline would use.
//! Actual sample conversion/encoding runs through the same libraries when
//! present; the native PCM path in `bd::audio` always works without them.

use libloading::Library;
use std::ffi::{c_char, c_void, CStr, CString};

#[derive(Clone, Debug, Default)]
pub struct FfmpegCapabilities {
    pub libraries: Vec<String>,
    pub version: Option<String>,
    pub encoders: Vec<(String, bool)>,
    pub notes: Vec<String>,
}

impl FfmpegCapabilities {
    pub fn has(&self, name: &str) -> bool {
        self.encoders
            .iter()
            .any(|(n, ok)| n == name && *ok)
    }
}

fn load_first(names: &[&str]) -> Option<(Library, String)> {
    for name in names {
        // SAFETY: mapping a library is safe; all calls below are checked.
        if let Ok(lib) = unsafe { Library::new(name) } {
            return Some((lib, (*name).to_string()));
        }
    }
    None
}

/// Probe the FFmpeg libraries that are installed on this machine.
pub fn detect() -> FfmpegCapabilities {
    let mut caps = FfmpegCapabilities::default();
    let avutil = load_first(&[
        "avutil-58.dll",
        "avutil-57.dll",
        "avutil-56.dll",
        "avutil.dll",
        "libavutil.so.58",
        "libavutil.so.57",
        "libavutil.so.56",
        "libavutil.so",
        "libavutil.dylib",
    ]);
    let avcodec = load_first(&[
        "avcodec-60.dll",
        "avcodec-59.dll",
        "avcodec-58.dll",
        "avcodec.dll",
        "libavcodec.so.60",
        "libavcodec.so.59",
        "libavcodec.so.58",
        "libavcodec.so",
        "libavcodec.dylib",
    ]);
    let avformat = load_first(&[
        "avformat-60.dll",
        "avformat-59.dll",
        "avformat-58.dll",
        "avformat.dll",
        "libavformat.so.60",
        "libavformat.so.59",
        "libavformat.so.58",
        "libavformat.so",
        "libavformat.dylib",
    ]);
    let swresample = load_first(&[
        "swresample-4.dll",
        "swresample-3.dll",
        "swresample.dll",
        "libswresample.so.4",
        "libswresample.so.3",
        "libswresample.so",
        "libswresample.dylib",
    ]);
    for pair in [&avutil, &avcodec, &avformat, &swresample] {
        if let Some((_, name)) = pair {
            caps.libraries.push(name.clone());
        }
    }
    if let Some((lib, _)) = &avutil {
        unsafe {
            if let Ok(version) = lib.get::<unsafe extern "C" fn() -> *const c_char>(b"av_version_info\0") {
                let p = version();
                if !p.is_null() {
                    caps.version = CStr::from_ptr(p).to_str().map(|s| s.to_string()).ok();
                }
            }
        }
    }
    if let Some((lib, _)) = &avcodec {
        for name in [
            "ac3", "truehd", "pcm_s24be", "pcm_s16be", "dca", "libx264", "libx265", "eac3",
        ] {
            let found = unsafe {
                lib.get::<unsafe extern "C" fn(*const c_char) -> *const c_void>(
                    b"avcodec_find_encoder_by_name\0",
                )
                .map(|find| {
                    let c = CString::new(name).unwrap();
                    !find(c.as_ptr()).is_null()
                })
                .unwrap_or(false)
            };
            caps.encoders.push((name.to_string(), found));
        }
    }
    if caps.libraries.is_empty() {
        caps.notes.push(
            "No FFmpeg libraries were found. The built-in PCM/AC-3/TrueHD handling still works; install FFmpeg for the full codec set.".into(),
        );
    } else if caps.version.is_none() {
        caps.notes
            .push("FFmpeg libraries were loaded but report no version string.".into());
    }
    caps
}

/// Audio encoder selection for a Blu-ray track, as FFmpeg codec names.
pub fn audio_codec_args(
    codec: &str,
    bitrate_kbps: u32,
    channels: u32,
    sample_rate: u32,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let lower = codec.to_lowercase();
    let name = match lower.as_str() {
        "truehd" => "truehd",
        "ac3" => "ac3",
        "dca" | "dts" => "dca",
        "pcm_s16be" => "pcm_s16be",
        "pcm_s24be" => "pcm_s24be",
        other => other,
    };
    args.push("-c:a".into());
    args.push(name.into());
    if name == "truehd" {
        // TrueHD needs the strict experimental flag and is 5.1 at most.
        args.push("-strict".into());
        args.push("-2".into());
        if channels > 6 {
            args.push("-ac".into());
            args.push("6".into());
        }
    } else if matches!(name, "ac3" | "dca" | "eac3") {
        if bitrate_kbps > 0 {
            args.push("-b:a".into());
            args.push(format!("{}k", bitrate_kbps));
        }
    }
    if channels > 0 && name != "truehd" {
        args.push("-ac".into());
        args.push(channels.to_string());
    }
    if sample_rate > 0 {
        args.push("-ar".into());
        args.push(sample_rate.to_string());
    }
    args
}

/// Video encoder arguments for the Blu-ray H.264 path through FFmpeg's
/// libx264 wrapper (used when the x264 library itself is not loadable).
pub fn video_codec_args(cfg: &crate::bd::config::VideoConfig, pass: u8, stats: &str) -> Vec<String> {
    let mut args = vec!["-c:v".to_string()];
    match cfg.codec {
        crate::bd::config::VideoCodec::X264 => {
            args.push("libx264".into());
            let joined = cfg
                .x264_params(pass, stats)
                .into_iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect::<Vec<_>>()
                .join(":");
            args.push("-x264-params".into());
            args.push(joined);
        }
        crate::bd::config::VideoCodec::X265 => {
            args.push("libx265".into());
            args.push("-x265-params".into());
            args.push(format!(
                "level-idc={}:vbv-maxrate={}:vbv-bufsize={}:keyint={}:min-keyint={}:bframes={}:aud=1:hrd=1",
                cfg.level,
                cfg.effective_vbv().0,
                cfg.effective_vbv().1,
                cfg.effective_gop(),
                cfg.effective_gop(),
                cfg.bframes
            ));
        }
        crate::bd::config::VideoCodec::Copy => args.push("copy".into()),
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_never_panics_and_reports_a_note() {
        let caps = detect();
        if caps.libraries.is_empty() {
            assert!(!caps.notes.is_empty());
        }
        for (name, _) in &caps.encoders {
            assert!(!name.is_empty());
        }
    }

    #[test]
    fn truehd_gets_strict_flag_and_five_one_cap() {
        let a = audio_codec_args("truehd", 0, 8, 48000);
        let joined = a.join(" ");
        assert!(joined.contains("-strict -2"));
        assert!(joined.contains("-ac 6"));
        assert!(joined.contains("-ar 48000"));
    }

    #[test]
    fn ac3_keeps_bitrate_and_channels() {
        let a = audio_codec_args("ac3", 640, 6, 48000);
        let joined = a.join(" ");
        assert!(joined.contains("-c:a ac3"));
        assert!(joined.contains("-b:a 640k"));
        assert!(joined.contains("-ac 6"));
    }

    #[test]
    fn pcm_is_big_endian_and_uncompressed() {
        let a = audio_codec_args("pcm_s24be", 0, 6, 96000);
        assert_eq!(a[0], "-c:a");
        assert_eq!(a[1], "pcm_s24be");
        assert!(a.join(" ").contains("-ar 96000"));
        assert!(!a.join(" ").contains("-b:a"));
    }
}
