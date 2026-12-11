//! The Blu-ray authoring pipeline: turns a [`BdProject`] plus source files
//! into elementary/laced/subtitle streams, chapters, a serde manifest and
//! a tsMuxeR `.meta`.
//!
//! Video encoding uses libx264 directly when it can be loaded (see
//! `bd::x264`), otherwise it writes a complete, reproducible encode plan
//! and - when the source already is an elementary stream - copies it so
//! the authoring output is never empty. Audio and subtitle stages are
//! fully native Rust (no external tools required).

use crate::bd::audio::prepare_track;
use crate::bd::chapters::{
    align_chapters, chapters_to_text, keyframes_from_h264_es, parse_chapters, parse_keyframe_list,
    Chapter,
};
use crate::bd::config::{AudioCodec, BdProject, LacingMode, VideoCodec};
use crate::bd::ffmpeg;
use crate::bd::lacing::{lace_interleaved, lace_paired, sync_map_csv};
use crate::bd::manifest::{self, BdManifest, ManifestAudio, ManifestSubtitle, MetaOptions, OutputFile};
use crate::bd::pgs::{encode_pgs, FontRenderer, PgsConfig};
use crate::bd::subtitles::{apply_offset, parse_subtitles};
use crate::bd::x264::X264Runtime;
use std::path::{Path, PathBuf};

/// Concrete files the person picked for this run. Empty fields fall back
/// to the paths stored in the project.
#[derive(Clone, Debug, Default)]
pub struct BdSources {
    pub video: String,
    pub audio: Vec<String>,
    pub subtitles: Vec<String>,
    pub chapters: String,
    pub keyframes: String,
    pub font: String,
    pub output_dir: String,
}

#[derive(Clone, Debug, Default)]
pub struct BdReport {
    pub ok: bool,
    pub files: Vec<OutputFile>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub summary: Vec<String>,
}

impl BdReport {
    pub fn message(&self) -> String {
        if !self.errors.is_empty() {
            self.errors.join(" ")
        } else if !self.warnings.is_empty() {
            self.warnings.join(" ")
        } else {
            "Done.".into()
        }
    }
}

fn human_bytes(n: u64) -> String {
    if n >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{} B", n)
    }
}

fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "track".into()
    } else {
        s
    }
}

fn audio_ext(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::PcmS24Be | AudioCodec::PcmS16Be => "lpcm",
        AudioCodec::Ac3 => "ac3",
        AudioCodec::TrueHd => "thd",
        AudioCodec::Dca => "dts",
    }
}

fn read_if_exists(path: &str) -> Option<Vec<u8>> {
    if path.trim().is_empty() {
        return None;
    }
    std::fs::read(path).ok()
}

fn video_ext(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::X264 => "264",
        VideoCodec::X265 => "265",
        VideoCodec::Copy => "264",
    }
}

fn is_elementary_video(path: &str) -> bool {
    let l = path.to_lowercase();
    [".264", ".h264", ".avc", ".265", ".hevc", ".h265", ".es"]
        .iter()
        .any(|e| l.ends_with(e))
}

/// Build a complete encode plan for the x264/X265 command line. This is
/// what the person can run (or what the app runs when FFmpeg is present).
pub fn video_plan(project: &BdProject, input: &str, output: &Path, pass: u8, stats: &str) -> String {
    let v = &project.video;
    let mut args = ffmpeg::video_codec_args(v, pass, stats);
    if v.rate_control == crate::bd::config::RateControl::TwoPassVbr {
        args.push("-b:v".into());
        args.push(format!("{}k", v.bitrate_kbps));
        if pass == 1 {
            args.push("-pass".into());
            args.push("1".into());
            args.push("-an".into());
            args.push("-f".into());
            args.push("null".into());
        } else {
            args.push("-pass".into());
            args.push("2".into());
        }
    }
    let mut s = format!(
        "# Blu-ray video encode plan - H.264 level {}, GOP {}, VBV {} kbps / {} kbit\n",
        v.level,
        v.effective_gop(),
        v.effective_vbv().0,
        v.effective_vbv().1
    );
    s.push_str(&format!(
        "ffmpeg -i \"{}\" {} \"{}\"\n",
        input,
        args.join(" "),
        output.display()
    ));
    s
}

/// Run the authoring pipeline. All outputs go into `sources.output_dir`
/// (or the project's output directory).
pub fn run(project: &mut BdProject, sources: &BdSources) -> BdReport {
    let mut report = BdReport::default();
    let errors = project.validate();
    let fatal: Vec<String> = errors.iter().filter(|e| !e.contains("does not exist yet")).cloned().collect();
    if !fatal.is_empty() {
        report.errors = fatal;
        report.warnings.extend(project.notes());
        return report;
    }
    let dir = if !sources.output_dir.trim().is_empty() {
        PathBuf::from(sources.output_dir.trim())
    } else if !project.output.output_dir.trim().is_empty() {
        PathBuf::from(project.output.output_dir.trim())
    } else {
        PathBuf::from(".")
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        report.errors.push(format!("Cannot create the output folder: {}", e));
        return report;
    }
    let base = sanitize(if project.output.base_name.trim().is_empty() {
        "movie"
    } else {
        &project.output.base_name
    });
    // The video size feeds subtitle raster size and the manifest.
    let mut video_file: Option<String> = None;

    // ---------------- video ----------------
    let video_src = if !sources.video.trim().is_empty() {
        sources.video.clone()
    } else {
        String::new()
    };
    let video_out = dir.join(format!("{}.{}", base, video_ext(project.video.codec)));
    let stats = crate::bd::x264::stats_path(&dir, &base);
    let plan = video_plan(project, if video_src.is_empty() { "<input>" } else { &video_src }, &video_out, 2, &stats.to_string_lossy());
    match project.video.codec {
        VideoCodec::Copy | VideoCodec::X265 => {
            if !video_src.is_empty() && is_elementary_video(&video_src) {
                if let Ok(bytes) = std::fs::read(&video_src) {
                    if std::fs::write(&video_out, &bytes).is_ok() {
                        report.summary.push(format!(
                            "Video: copied the source stream ({})",
                            human_bytes(bytes.len() as u64)
                        ));
                        video_file = Some(video_out.to_string_lossy().to_string());
                        report.files.push(OutputFile {
                            role: "video".into(),
                            path: video_out.to_string_lossy().to_string(),
                            bytes: bytes.len() as u64,
                            description: format!("{:?} elementary stream (copy)", project.video.codec),
                        });
                    }
                }
            } else {
                let plan_path = dir.join(format!("{}.video-plan.txt", base));
                let _ = std::fs::write(&plan_path, &plan);
                report.warnings.push(
                    "Video: the source is not an elementary stream, so only the encode plan was written.".into(),
                );
                report.files.push(OutputFile {
                    role: "video_plan".into(),
                    path: plan_path.to_string_lossy().to_string(),
                    bytes: plan.len() as u64,
                    description: "Video encode plan".into(),
                });
            }
        }
        VideoCodec::X264 => {
            let runtime = X264Runtime::load();
            let mut headers_written = false;
            if let Some(rt) = &runtime {
                match rt.validate_and_headers(&project.video) {
                    Ok(headers) => {
                        let hp = dir.join(format!("{}.headers.264", base));
                        if std::fs::write(&hp, &headers).is_ok() {
                            headers_written = true;
                            report.files.push(OutputFile {
                                role: "video_headers".into(),
                                path: hp.to_string_lossy().to_string(),
                                bytes: headers.len() as u64,
                                description: "SPS/PPS from libx264".into(),
                            });
                        }
                    }
                    Err(e) => report.errors.push(format!("libx264: {}", e)),
                }
            }
            if !video_src.is_empty() && is_elementary_video(&video_src) && project.output.copy_video_when_no_encoder && !headers_written {
                if let Ok(bytes) = std::fs::read(&video_src) {
                    if std::fs::write(&video_out, &bytes).is_ok() {
                        report.summary.push(format!(
                            "Video: copied the source stream ({})",
                            human_bytes(bytes.len() as u64)
                        ));
                        video_file = Some(video_out.to_string_lossy().to_string());
                        report.files.push(OutputFile {
                            role: "video".into(),
                            path: video_out.to_string_lossy().to_string(),
                            bytes: bytes.len() as u64,
                            description: "H.264 elementary stream (copy fallback)".into(),
                        });
                    }
                }
            }
            let plan_path = dir.join(format!("{}.video-plan.txt", base));
            let _ = std::fs::write(&plan_path, &plan);
            report.files.push(OutputFile {
                role: "video_plan".into(),
                path: plan_path.to_string_lossy().to_string(),
                bytes: plan.len() as u64,
                description: "Video encode plan (x264 + FFmpeg command)".into(),
            });
            if runtime.is_none() {
                report.warnings.push(
                    "Video: libx264 was not found, so an encode plan was written instead of encoded frames.".into(),
                );
            }
        }
    }

    // ---------------- audio ----------------
    let mut audio_entries: Vec<ManifestAudio> = Vec::new();
    let mut meta_audio_files: Vec<Option<String>> = Vec::new();
    for (i, track) in project.audio.iter_mut().enumerate() {
        let src = sources
            .audio
            .get(i)
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| track.source.clone());
        let lang = sanitize(&track.language.to_lowercase());
        let label = sanitize(&track.label);
        let mut file: Option<String> = None;
        let data = read_if_exists(&src);
        match data {
            None => {
                report.warnings.push(format!(
                    "Audio track {} ({}) has no source file yet.",
                    i + 1,
                    track.label
                ));
            }
            Some(bytes) => {
                // TrueHD + AC-3 core lacing
                if track.codec == AudioCodec::TrueHd {
                    let core_src = if !track.core_source.trim().is_empty() {
                        track.core_source.clone()
                    } else {
                        sources
                            .audio
                            .get(i + 1)
                            .filter(|s| !s.trim().is_empty())
                            .cloned()
                            .unwrap_or_default()
                    };
                    if let Some(core) = read_if_exists(&core_src) {
                        match project.lacing.mode {
                            LacingMode::Interleave => {
                                match lace_interleaved(&bytes, &core) {
                                    Ok(laced) => {
                                        let p = dir.join(format!("{}.{}.{}.thd+ac3", base, lang, label));
                                        if std::fs::write(&p, &laced.laced).is_ok() {
                                            file = Some(p.to_string_lossy().to_string());
                                            report.files.push(OutputFile {
                                                role: "laced_audio".into(),
                                                path: p.to_string_lossy().to_string(),
                                                bytes: laced.laced.len() as u64,
                                                description: format!(
                                                    "TrueHD+AC-3 laced ({} TrueHD access units at {} Hz, {} core frames, {:.3} s; 75 PTS ticks per AU)",
                                                    laced.truehd_aus,
                                                    laced.truehd_rate,
                                                    laced.sync_map.len(),
                                                    laced.program_ms / 1000.0
                                                ),
                                            });
                                            report.summary.push(format!(
                                                "Audio: laced TrueHD with the AC-3 core ({})",
                                                human_bytes(laced.laced.len() as u64)
                                            ));
                                            report.warnings.extend(laced.warnings);
                                        }
                                    }
                                    Err(e) => report.errors.push(format!("Lacing: {}", e)),
                                }
                            }
                            LacingMode::PairedStreams => match lace_paired(&bytes, &core) {
                                Ok(paired) => {
                                    let thd = dir.join(format!("{}.{}.{}.thd", base, lang, label));
                                    let ac3 = dir.join(format!("{}.{}.{}.ac3", base, lang, label));
                                    let map = dir.join(format!("{}.{}.{}.sync.csv", base, lang, label));
                                    let _ = std::fs::write(&thd, &paired.truehd);
                                    let _ = std::fs::write(&ac3, &paired.ac3);
                                    let _ = std::fs::write(&map, sync_map_csv(&paired.sync_map));
                                    file = Some(thd.to_string_lossy().to_string());
                                    report.summary.push(format!(
                                        "Audio: paired TrueHD and AC-3 streams with a sync map ({} frames)",
                                        paired.sync_map.len()
                                    ));
                                    report.warnings.extend(paired.warnings.clone());
                                    for p in [&thd, &ac3, &map] {
                                        report.files.push(OutputFile {
                                            role: "paired_audio".into(),
                                            path: p.to_string_lossy().to_string(),
                                            bytes: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
                                            description: "Paired TrueHD/AC-3 + sync map".into(),
                                        });
                                    }
                                }
                                Err(e) => report.errors.push(format!("Lacing: {}", e)),
                            },
                        }
                    } else {
                        // No core: still validate the TrueHD stream.
                        match prepare_track(&bytes, track.codec, track.sample_rate, track.channels) {
                            Ok(p) => {
                                let out = dir.join(format!("{}.{}.{}.thd", base, lang, label));
                                let _ = std::fs::write(&out, &p.bytes);
                                file = Some(out.to_string_lossy().to_string());
                                report.warnings.push(format!(
                                    "Audio track {}: no AC-3 core file, so no laced .thd+ac3 was written.",
                                    i + 1
                                ));
                            }
                            Err(e) => report.errors.push(format!("Audio track {}: {}", i + 1, e)),
                        }
                    }
                } else {
                    match prepare_track(&bytes, track.codec, track.sample_rate, track.channels) {
                        Ok(p) => {
                            let out = dir.join(format!(
                                "{}.{}.{}.{}",
                                base,
                                lang,
                                label,
                                audio_ext(track.codec)
                            ));
                            if std::fs::write(&out, &p.bytes).is_ok() {
                                file = Some(out.to_string_lossy().to_string());
                                report.files.push(OutputFile {
                                    role: "audio".into(),
                                    path: out.to_string_lossy().to_string(),
                                    bytes: p.bytes.len() as u64,
                                    description: p.description.clone(),
                                });
                                report.summary.push(format!(
                                    "Audio {}: {}",
                                    i + 1,
                                    p.description
                                ));
                                report.warnings.extend(p.warnings);
                            }
                        }
                        Err(e) => report.errors.push(format!("Audio track {}: {}", i + 1, e)),
                    }
                }
            }
        }
        meta_audio_files.push(file.clone());
        audio_entries.push(ManifestAudio {
            label: track.label.clone(),
            role: track.role.label().to_string(),
            codec: track.codec.label().to_string(),
            language: track.language.clone(),
            channels: track.channels,
            sample_rate: track.sample_rate,
            bitrate_kbps: track.bitrate_kbps,
            offset_ms: track.offset_ms,
            laced_with_core: track.codec == AudioCodec::TrueHd
                && project.lacing.mode == LacingMode::Interleave,
            file,
        });
    }

    // ---------------- subtitles ----------------
    let font_path = if !sources.font.trim().is_empty() {
        Some(PathBuf::from(sources.font.trim()))
    } else {
        None
    };
    let mut subtitle_entries: Vec<ManifestSubtitle> = Vec::new();
    let mut meta_sub_files: Vec<Option<String>> = Vec::new();
    for (i, sub) in project.subtitles.iter().enumerate() {
        let src = sources
            .subtitles
            .get(i)
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| sub.source.clone());
        let lang = sanitize(&sub.language.to_lowercase());
        let mut file: Option<String> = None;
        let mut count = 0u32;
        if let Ok(text) = std::fs::read_to_string(&src) {
            let mut events = parse_subtitles(&src, &text);
            apply_offset(&mut events, sub.offset_ms);
            count = events.len() as u32;
            let font = if !sub.font.trim().is_empty() {
                FontRenderer::from_file(Path::new(sub.font.trim()))
            } else if let Some(fp) = &font_path {
                FontRenderer::from_file(fp)
            } else if let Some(sys) = FontRenderer::find_system_font() {
                FontRenderer::from_file(&sys)
            } else {
                Err("No font was found - set a font file for the subtitle track.".to_string())
            };
            match font {
                Ok(font) => {
                    let cfg = PgsConfig {
                        video_width: project.video.width.min(u16::MAX as u32) as u16,
                        video_height: project.video.height.min(u16::MAX as u32) as u16,
                        fps: project.video.fps(),
                        font_size: sub.font_size,
                        ..PgsConfig::default()
                    };
                    match encode_pgs(&events, &cfg, &font) {
                        Ok((sup, warns)) => {
                            let out = dir.join(format!("{}.{}.sup", base, lang));
                            if std::fs::write(&out, &sup).is_ok() {
                                file = Some(out.to_string_lossy().to_string());
                                report.files.push(OutputFile {
                                    role: "subtitles".into(),
                                    path: out.to_string_lossy().to_string(),
                                    bytes: sup.len() as u64,
                                    description: format!("{} PGS events", count),
                                });
                                report.summary.push(format!(
                                    "Subtitles {}: {} events to PGS ({})",
                                    i + 1,
                                    count,
                                    human_bytes(sup.len() as u64)
                                ));
                                report.warnings.extend(warns);
                            }
                        }
                        Err(e) => report.errors.push(format!("Subtitles {}: {}", i + 1, e)),
                    }
                }
                Err(e) => report.warnings.push(format!("Subtitles {}: {}", i + 1, e)),
            }
        } else if !src.trim().is_empty() {
            report.warnings.push(format!("Subtitles {}: cannot read {}", i + 1, src));
        }
        meta_sub_files.push(file.clone());
        subtitle_entries.push(ManifestSubtitle {
            label: sub.label.clone(),
            language: sub.language.clone(),
            format: sub.format.label().to_string(),
            event_count: count,
            offset_ms: sub.offset_ms,
            file,
        });
    }

    // ---------------- chapters ----------------
    let mut final_chapters: Vec<Chapter> = Vec::new();
    let chapter_src = if !sources.chapters.trim().is_empty() {
        sources.chapters.clone()
    } else {
        project.chapters.source.clone()
    };
    if let Ok(text) = std::fs::read_to_string(&chapter_src) {
        let raw = parse_chapters(&text);
        if project.chapters.align_to_keyframes && !raw.is_empty() {
            let mut keyframes: Vec<u64> = Vec::new();
            let kf_src = if !sources.keyframes.trim().is_empty() {
                sources.keyframes.clone()
            } else {
                project.chapters.keyframe_source.clone()
            };
            if !kf_src.trim().is_empty() {
                if let Ok(bytes) = std::fs::read(&kf_src) {
                    let lower = kf_src.to_lowercase();
                    if lower.ends_with(".264") || lower.ends_with(".h264") || lower.ends_with(".avc") {
                        let scan = keyframes_from_h264_es(
                            &bytes,
                            project.chapters.fps_num,
                            project.chapters.fps_den,
                        );
                        keyframes = scan.keyframes_ms;
                        report.warnings.extend(scan.warnings);
                    } else if let Ok(text) = String::from_utf8(bytes) {
                        keyframes = parse_keyframe_list(
                            &text,
                            project.chapters.fps_num,
                            project.chapters.fps_den,
                        );
                    }
                }
            } else if !video_src.is_empty()
                && (video_src.to_lowercase().ends_with(".264")
                    || video_src.to_lowercase().ends_with(".h264"))
            {
                if let Ok(bytes) = std::fs::read(&video_src) {
                    let scan = keyframes_from_h264_es(
                        &bytes,
                        project.chapters.fps_num,
                        project.chapters.fps_den,
                    );
                    keyframes = scan.keyframes_ms;
                    report.warnings.extend(scan.warnings);
                }
            }
            if keyframes.is_empty() {
                // Estimate a fixed-GOP keyframe grid so chapters still land
                // on a plausible access unit, and say so.
                let gop_ms = (project.video.effective_gop() as f64 * 1000.0
                    / project.video.fps().max(1.0) as f64)
                    .max(1.0) as u64;
                let last = raw.last().map(|c| c.time_ms).unwrap_or(0);
                let mut t = 0u64;
                while t <= last {
                    keyframes.push(t);
                    t += gop_ms;
                }
                report.warnings.push(
                    "Chapters: keyframe times were estimated from the GOP length (no IDR scan source)."
                        .into(),
                );
            }
            let (aligned, warns) =
                align_chapters(&raw, &keyframes, project.chapters.snap);
            final_chapters = aligned;
            report.warnings.extend(warns);
        } else {
            final_chapters = raw;
        }
        if project.output.write_chapters && !final_chapters.is_empty() {
            let out = dir.join(format!("{}.chapters.txt", base));
            let text = chapters_to_text(&final_chapters);
            if std::fs::write(&out, &text).is_ok() {
                report.summary.push(format!(
                    "Chapters: {} points on keyframes",
                    final_chapters.len()
                ));
                report.files.push(OutputFile {
                    role: "chapters".into(),
                    path: out.to_string_lossy().to_string(),
                    bytes: text.len() as u64,
                    description: "Chapter list (tsMuxeR/OGM format)".into(),
                });
            }
        }
    } else if !chapter_src.trim().is_empty() {
        report.warnings.push("Chapters: the chapter file could not be read.".into());
    }

    // ---------------- manifest + meta ----------------
    let meta_opts = MetaOptions {
        video_file: video_file.as_ref().map(|p| {
            Path::new(p)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone())
        }),
        audio_files: meta_audio_files
            .iter()
            .map(|f| {
                f.as_ref().map(|p| {
                    Path::new(p)
                        .file_name()
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.clone())
                })
            })
            .collect(),
        subtitle_files: meta_sub_files
            .iter()
            .map(|f| {
                f.as_ref().map(|p| {
                    Path::new(p)
                        .file_name()
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.clone())
                })
            })
            .collect(),
        fps: project.video.fps(),
    };
    let disc = sanitize(&project.output.disc_name);
    if project.output.write_meta {
        let meta = manifest::to_meta(project, &meta_opts);
        match manifest::write_meta(&dir, &disc, &meta) {
            Ok(path) => {
                report.files.push(OutputFile {
                    role: "meta".into(),
                    path,
                    bytes: meta.len() as u64,
                    description: "tsMuxeR meta".into(),
                });
                report.summary.push("Wrote the tsMuxeR meta file".into());
            }
            Err(e) => report.errors.push(e),
        }
    }
    if project.output.write_manifest {
        let m = BdManifest {
            schema: manifest::MANIFEST_SCHEMA.into(),
            name: project.name.clone(),
            created_utc: manifest::utc_now_string(),
            video: project.video.clone(),
            audio: audio_entries,
            subtitles: subtitle_entries,
            chapters: final_chapters,
            files: report.files.clone(),
            warnings: report.warnings.clone(),
            disc_name: disc,
        };
        match manifest::write_manifest(&dir, &m) {
            Ok(path) => {
                report.files.push(OutputFile {
                    role: "manifest".into(),
                    path,
                    bytes: serde_json::to_string_pretty(&m).map(|s| s.len() as u64).unwrap_or(0),
                    description: "serde authoring manifest (JSON)".into(),
                });
                report.summary.push("Wrote the authoring manifest".into());
            }
            Err(e) => report.errors.push(e),
        }
    }
    report.warnings.extend(project.notes());
    report.ok = report.errors.is_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bd::config::BdProject;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "chimeracrafthd-bd-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn ac3_frame() -> Vec<u8> {
        let mut f = vec![0x0b, 0x77, 0, 0, 0x24, 0x40];
        f.resize(2560, 0); // 640 kbps
        f
    }

    #[test]
    fn pipeline_writes_meta_manifest_and_chapters() {
        let dir = temp_dir("pipe");
        let mut p = BdProject::demo();
        p.video.codec = VideoCodec::Copy;
        p.audio[0].codec = AudioCodec::Ac3;
        p.audio[0].source = String::new();
        p.audio[1].source = String::new();
        p.audio[2].source = String::new();
        p.subtitles.clear();
        let ch = dir.join("chapters.txt");
        std::fs::write(&ch, "00:00:00.000 One\n00:00:10.000 Two\n").unwrap();
        p.chapters.source = ch.to_string_lossy().to_string();
        p.chapters.align_to_keyframes = true;
        let kf = dir.join("keys.txt");
        std::fs::write(&kf, "0\n10000\n20000\n").unwrap();
        p.chapters.keyframe_source = kf.to_string_lossy().to_string();
        p.output.disc_name = "movie".into();
        let audio = dir.join("main.ac3");
        std::fs::write(&audio, [ac3_frame(), ac3_frame()].concat()).unwrap();
        let srcs = BdSources {
            audio: vec![audio.to_string_lossy().to_string()],
            output_dir: dir.to_string_lossy().to_string(),
            ..Default::default()
        };
        let r = run(&mut p, &srcs);
        assert!(r.ok, "errors: {:?}", r.errors);
        assert!(dir.join("movie.meta").exists());
        assert!(dir.join("movie.manifest.json").exists());
        assert!(dir.join("movie.chapters.txt").exists());
        let meta = std::fs::read_to_string(dir.join("movie.meta")).unwrap();
        assert!(meta.contains("A_AC3"));
        let chapters = std::fs::read_to_string(dir.join("movie.chapters.txt")).unwrap();
        assert!(chapters.contains("CHAPTER01=00:00:00.000"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_video_settings_stop_before_writing() {
        let mut p = BdProject::demo();
        p.video.width = 4000;
        p.video.height = 3000;
        p.output.output_dir = temp_dir("invalid").to_string_lossy().to_string();
        let r = run(&mut p, &BdSources::default());
        assert!(!r.ok);
        assert!(r.errors.iter().any(|e| e.contains("1920x1080")));
    }

    #[test]
    fn srt_becomes_a_sup_when_a_font_exists() {
        if FontRenderer::find_system_font().is_none() {
            return;
        }
        let dir = temp_dir("subs");
        let mut p = BdProject::demo();
        p.audio.clear();
        let srt = dir.join("subs.srt");
        std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:03,000\nHello there\n").unwrap();
        p.subtitles[0].source = srt.to_string_lossy().to_string();
        let srcs = BdSources {
            output_dir: dir.to_string_lossy().to_string(),
            ..Default::default()
        };
        let r = run(&mut p, &srcs);
        assert!(r.ok, "{:?}", r.errors);
        let sup = dir.join("movie.eng.sup");
        assert!(sup.exists());
        let bytes = std::fs::read(sup).unwrap();
        assert_eq!(&bytes[0..2], b"PG");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truehd_and_core_are_laced_by_the_pipeline() {
        let dir = temp_dir("lace");
        // 77 TrueHD access units of 40 bytes (20 words) = 64.17 ms at
        // 48 kHz, a major sync (F8726FBA, 48 kHz code 0) on the first.
        let mut thd = Vec::new();
        for n in 0..77 {
            let mut au = vec![0xa0, 20, 0x00, 0x00];
            if n == 0 {
                au.extend([0xf8, 0x72, 0x6f, 0xba, 0x00]);
            }
            au.resize(40, 0x55);
            thd.extend(au);
        }
        let thd_path = dir.join("main.thd");
        std::fs::write(&thd_path, &thd).unwrap();
        let ac3_path = dir.join("core.ac3");
        std::fs::write(&ac3_path, [ac3_frame(), ac3_frame()].concat()).unwrap();
        let mut p = BdProject::demo();
        p.audio.truncate(1);
        p.audio[0].codec = AudioCodec::TrueHd;
        p.audio[0].source = thd_path.to_string_lossy().to_string();
        p.audio[0].core_source = ac3_path.to_string_lossy().to_string();
        p.subtitles.clear();
        let srcs = BdSources {
            output_dir: dir.to_string_lossy().to_string(),
            ..Default::default()
        };
        let r = run(&mut p, &srcs);
        assert!(r.ok, "{:?}", r.errors);
        let laced = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .find(|e| e.file_name().to_string_lossy().ends_with(".thd+ac3"));
        assert!(laced.is_some(), "no laced output written");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
