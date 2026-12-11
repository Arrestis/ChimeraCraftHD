//! Direct libx264 integration, loaded at runtime.
//!
//! The Blu-ray app must build on machines without x264 development files,
//! so the library is opened with `libloading` instead of being linked. Only
//! the opaque-pointer API is used (`x264_param_alloc`, `x264_param_parse`,
//! `x264_encoder_open`, `x264_encoder_headers`): the layout of
//! `x264_param_t` is never guessed, which keeps the FFI safe across x264
//! versions. When the library is missing the caller falls back to the
//! FFmpeg bridge or to elementary-stream copy.
//!
//! libx265 is probed the same way for UHD workflows.

use crate::bd::config::VideoConfig;
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::PathBuf;

/// x264's NAL struct, which is part of the stable public header.
#[repr(C)]
#[derive(Clone, Copy)]
struct X264Nal {
    i_ref_idc: c_int,
    i_type: c_int,
    b_long_startcode: c_int,
    i_first_mb: c_int,
    i_last_mb: c_int,
    i_payload: c_int,
    p_payload: *mut u8,
    i_padding: c_int,
}

#[derive(Clone, Debug, Default)]
pub struct CodecRuntimeInfo {
    pub found: bool,
    pub library: String,
    pub note: String,
}

/// Candidate library names, most specific first. `X264_LIBRARY` /
/// `X265_LIBRARY` override the search (a full path or a name).
pub fn x264_candidates() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(custom) = std::env::var("X264_LIBRARY") {
        if !custom.trim().is_empty() {
            v.push(custom);
        }
    }
    v.extend([
        "libx264.dll".to_string(),
        "x264.dll".to_string(),
        "libx264.so.164".to_string(),
        "libx264.so".to_string(),
        "libx264.dylib".to_string(),
    ]);
    v
}

pub fn x265_candidates() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(custom) = std::env::var("X265_LIBRARY") {
        if !custom.trim().is_empty() {
            v.push(custom);
        }
    }
    v.extend([
        "libx265.dll".to_string(),
        "x265.dll".to_string(),
        "libx265.so".to_string(),
        "libx265.dylib".to_string(),
    ]);
    v
}

fn probe_library(candidates: &[String]) -> Option<(Library, String)> {
    for name in candidates {
        // SAFETY: loading a shared library only maps code; every symbol is
        // checked below before it is called.
        if let Ok(lib) = unsafe { Library::new(name) } {
            let shown = if name.is_empty() { "?".into() } else { name.clone() };
            return Some((lib, shown));
        }
    }
    None
}

pub struct X264Runtime {
    lib: Library,
    pub library_name: String,
}

impl X264Runtime {
    pub fn load() -> Option<Self> {
        let (lib, name) = probe_library(&x264_candidates())?;
        Some(Self {
            lib,
            library_name: name,
        })
    }

    pub fn info() -> CodecRuntimeInfo {
        match Self::load() {
            Some(rt) => CodecRuntimeInfo {
                found: true,
                library: rt.library_name.clone(),
                note: "libx264 loaded - video can be encoded directly.".into(),
            },
            None => CodecRuntimeInfo {
                found: false,
                library: String::new(),
                note: "libx264 was not found. Install it (or set X264_LIBRARY) to encode H.264 directly; until then the app writes an encode plan or copies the source stream.".into(),
            },
        }
    }

    /// Open a libx264 encoder with the Blu-ray parameter set, read its
    /// SPS/PPS headers and close it again. This validates every option
    /// against the real encoder without needing frame buffers.
    pub fn validate_and_headers(&self, cfg: &VideoConfig) -> Result<Vec<u8>, String> {
        unsafe {
            let alloc: Symbol<unsafe extern "C" fn() -> *mut c_void> = self
                .lib
                .get(b"x264_param_alloc\0")
                .map_err(|_| "This libx264 is too old (no x264_param_alloc).".to_string())?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void)> = self
                .lib
                .get(b"x264_param_free\0")
                .map_err(|_| "This libx264 has no x264_param_free.".to_string())?;
            let parse: Symbol<
                unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
            > = self
                .lib
                .get(b"x264_param_parse\0")
                .map_err(|_| "This libx264 has no x264_param_parse.".to_string())?;
            let open: Symbol<unsafe extern "C" fn(*mut c_void) -> *mut c_void> = self
                .lib
                .get(b"x264_encoder_open\0")
                .map_err(|_| "This libx264 has no x264_encoder_open.".to_string())?;
            let close: Symbol<unsafe extern "C" fn(*mut c_void)> = self
                .lib
                .get(b"x264_encoder_close\0")
                .map_err(|_| "This libx264 has no x264_encoder_close.".to_string())?;
            let headers: Symbol<
                unsafe extern "C" fn(*mut c_void, *mut *mut X264Nal, *mut c_int) -> c_int,
            > = self
                .lib
                .get(b"x264_encoder_headers\0")
                .map_err(|_| "This libx264 has no x264_encoder_headers.".to_string())?;

            let param = alloc();
            if param.is_null() {
                return Err("libx264 could not allocate parameters.".into());
            }
            // RAII-ish guard: always free the parameter block.
            let mut enc: *mut c_void = std::ptr::null_mut();
            let result = (|| -> Result<Vec<u8>, String> {
                if let Ok(default_preset) = self.lib.get::<
                    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
                >(b"x264_param_default_preset\0") {
                    let p = CString::new(cfg.preset.as_str()).unwrap_or_default();
                    let t = CString::new(cfg.tune.as_str()).unwrap_or_default();
                    default_preset(param, p.as_ptr(), t.as_ptr());
                }
                for (key, value) in cfg.x264_params(2, "chimeracrafthd-pass.log") {
                    let k = CString::new(key).unwrap();
                    let v = CString::new(value).unwrap();
                    let rc = parse(param, k.as_ptr(), v.as_ptr());
                    if rc < 0 {
                        return Err(format!(
                            "libx264 rejected the setting {} = {}.",
                            k.to_string_lossy(),
                            v.to_string_lossy()
                        ));
                    }
                }
                if let Ok(apply_profile) = self
                    .lib
                    .get::<unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int>(
                        b"x264_param_apply_profile\0",
                    )
                {
                    let prof = CString::new(cfg.profile.to_lowercase()).unwrap();
                    apply_profile(param, prof.as_ptr());
                }
                enc = open(param);
                if enc.is_null() {
                    return Err("libx264 refused these settings (usually an impossible bitrate/VBV combination).".into());
                }
                let mut nals: *mut X264Nal = std::ptr::null_mut();
                let mut count: c_int = 0;
                let rc = headers(enc, &mut nals, &mut count);
                if rc < 0 || nals.is_null() || count <= 0 {
                    return Err("libx264 could not produce stream headers.".into());
                }
                let mut out = Vec::new();
                for n in 0..count as usize {
                    let nal = &*nals.add(n);
                    if !nal.p_payload.is_null() && nal.i_payload > 0 {
                        out.extend_from_slice(&[0, 0, 0, 1]);
                        out.extend_from_slice(std::slice::from_raw_parts(
                            nal.p_payload,
                            nal.i_payload as usize,
                        ));
                    }
                }
                Ok(out)
            })();
            if !enc.is_null() {
                close(enc);
            }
            free(param);
            result
        }
    }
}

pub struct X265Runtime {
    lib: Library,
    pub library_name: String,
}

impl X265Runtime {
    pub fn load() -> Option<Self> {
        let (lib, name) = probe_library(&x265_candidates())?;
        Some(Self {
            lib,
            library_name: name,
        })
    }

    pub fn info() -> CodecRuntimeInfo {
        match Self::load() {
            Some(rt) => CodecRuntimeInfo {
                found: true,
                library: rt.library_name.clone(),
                note: "libx265 loaded - UHD/HEVC workflows are available.".into(),
            },
            None => CodecRuntimeInfo {
                found: false,
                library: String::new(),
                note: "libx265 was not found; HD Blu-ray (H.264) is unaffected.".into(),
            },
        }
    }

    /// Whether the loaded x265 exposes the parameter API we would use.
    pub fn has_param_api(&self) -> bool {
        unsafe {
            self.lib.get::<*const c_void>(b"x265_param_alloc\0").is_ok()
                && self.lib.get::<*const c_void>(b"x265_encoder_open\0").is_ok()
        }
    }

    /// Print the x265 build banner (it logs through x265_api_get/version).
    pub fn version_note(&self) -> String {
        unsafe {
            if let Ok(version) = self
                .lib
                .get::<unsafe extern "C" fn() -> *const c_char>(b"x265_version_str\0")
            {
                let p = version();
                if !p.is_null() {
                    if let Ok(s) = CStr::from_ptr(p).to_str() {
                        return s.to_string();
                    }
                }
            }
        }
        format!("libx265 loaded from {}", self.library_name)
    }
}

/// Where the encoder would write pass logs, next to the output.
pub fn stats_path(output_dir: &std::path::Path, base: &str) -> PathBuf {
    output_dir.join(format!("{}.x264-stats.log", base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_lists_include_platform_names() {
        let c = x264_candidates();
        assert!(c.iter().any(|n| n.contains("x264")));
        assert!(c.iter().any(|n| n.ends_with(".dll")) || c.iter().any(|n| n.ends_with(".so")));
        let h = x265_candidates();
        assert!(h.iter().any(|n| n.contains("x265")));
    }

    #[test]
    fn runtime_info_never_panics_when_missing() {
        let info = X264Runtime::info();
        assert!(info.found || !info.note.is_empty());
        let x265 = X265Runtime::info();
        assert!(x265.found || !x265.note.is_empty());
    }

    #[test]
    fn nal_struct_matches_the_public_header_layout() {
        // Six ints, then the payload pointer, then the padding int, with
        // pointer alignment padding before the pointer.
        let ptr = std::mem::size_of::<usize>();
        let ints = 6 * std::mem::size_of::<c_int>();
        let expected = (ints + ptr - 1) / ptr * ptr + ptr + std::mem::size_of::<c_int>();
        let padded = (expected + ptr - 1) / ptr * ptr;
        assert_eq!(std::mem::size_of::<X264Nal>(), padded);
    }

    #[test]
    fn stats_path_is_next_to_the_output() {
        let p = stats_path(std::path::Path::new("/tmp/out"), "movie");
        assert!(p.to_string_lossy().contains("movie.x264-stats.log"));
    }
}
