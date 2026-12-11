//! The in-app Blu-ray Authoring window.
//!
//! Everything here is plain egui so it inherits the app's theme. The window
//! is additive: it edits a `BdProject` and runs the pipeline, while the
//! existing queue/presets workflow is untouched.

use crate::bd::config::{
    AudioCodec, AudioRole, BdProject, ChapterSnap, LacingMode, RateControl, VideoCodec,
    BLURAY_LEVELS, BLURAY_PRESETS, BLURAY_SAMPLE_RATES,
};
use crate::bd::ffmpeg::FfmpegCapabilities;
use crate::bd::pgs::FontRenderer;
use crate::bd::pipeline::{self, BdReport, BdSources};
use crate::bd::x264::{CodecRuntimeInfo, X264Runtime, X265Runtime};
use egui::RichText;
use std::path::PathBuf;

const TABS: [&str; 4] = ["Video", "Audio", "Subtitles & Chapters", "Output"];

pub struct BdDialogState {
    pub open: bool,
    pub tab: usize,
    pub project: BdProject,
    pub sources: BdSources,
    pub report: Option<BdReport>,
    pub status: String,
    engine_checked: bool,
    x264: CodecRuntimeInfo,
    x265: CodecRuntimeInfo,
    ffmpeg: FfmpegCapabilities,
    system_font: Option<PathBuf>,
    show_engines: bool,
    disccraft_status: String,
}

impl Default for BdDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: 0,
            project: BdProject::demo(),
            sources: BdSources::default(),
            report: None,
            status: String::new(),
            engine_checked: false,
            x264: CodecRuntimeInfo::default(),
            x265: CodecRuntimeInfo::default(),
            ffmpeg: FfmpegCapabilities::default(),
            system_font: None,
            show_engines: false,
            disccraft_status: String::new(),
        }
    }
}

impl BdDialogState {
    fn ensure_engine(&mut self) {
        if self.engine_checked {
            return;
        }
        self.engine_checked = true;
        self.x264 = X264Runtime::info();
        self.x265 = X265Runtime::info();
        self.ffmpeg = crate::bd::ffmpeg::detect();
        self.system_font = FontRenderer::find_system_font();
    }
}

fn human_bytes(n: u64) -> String {
    if n >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} KB", n as f64 / 1024.0)
    }
}

fn path_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(RichText::new(label).strong());
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
}

fn combo<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut T,
    options: &[T],
    text: impl Fn(T) -> &'static str,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_source(id)
            .selected_text(text(*value))
            .width(210.0)
            .show_ui(ui, |ui| {
                for &opt in options {
                    ui.selectable_value(value, opt, text(opt));
                }
            });
    });
}

fn video_tab(ui: &mut egui::Ui, v: &mut crate::bd::config::VideoConfig) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Video");
        ui.add_space(4.0);
        let mut codec = v.codec;
        combo(
            ui,
            "bd-vcodec",
            "Engine",
            &mut codec,
            &VideoCodec::all(),
            |c| c.label(),
        );
        v.codec = codec;
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Frame size");
            ui.add(egui::DragValue::new(&mut v.width).clamp_range(16..=7680).suffix(" px"));
            ui.label("x");
            ui.add(egui::DragValue::new(&mut v.height).clamp_range(16..=4320).suffix(" px"));
        });
        ui.horizontal(|ui| {
            ui.label("Frame rate");
            ui.add(
                egui::DragValue::new(&mut v.fps_num)
                    .clamp_range(1..=240000u32)
                    .suffix(" /"),
            );
            ui.add(egui::DragValue::new(&mut v.fps_den).clamp_range(1..=1001u32));
            ui.label(format!("= {:.3} fps", v.fps()));
        });
        ui.separator();
        let mut rc = v.rate_control;
        let before = rc;
        egui::ComboBox::from_id_source("bd-rc")
            .selected_text(format!("Rate control: {}", rc.label()))
            .show_ui(ui, |ui| {
                for o in RateControl::all() {
                    ui.selectable_value(&mut rc, o, o.label());
                }
            });
        v.rate_control = rc;
        ui.horizontal(|ui| {
            ui.label("Target bitrate");
            ui.add(
                egui::DragValue::new(&mut v.bitrate_kbps)
                    .clamp_range(1..=100_000u32)
                    .suffix(" kbps"),
            );
            if v.rate_control == RateControl::Crf {
                ui.label("CRF");
                ui.add(egui::DragValue::new(&mut v.crf).clamp_range(0.0..=51.0).speed(0.5));
            }
        });
        if rc != before {
            v.two_pass = rc == RateControl::TwoPassVbr;
        }
        ui.horizontal(|ui| {
            ui.label("VBV maxrate");
            ui.add(
                egui::DragValue::new(&mut v.maxrate_kbps)
                    .clamp_range(0..=100_000u32)
                    .suffix(" kbps"),
            );
            ui.label("buffer");
            ui.add(
                egui::DragValue::new(&mut v.bufsize_kbits)
                    .clamp_range(0..=200_000u32)
                    .suffix(" kbit"),
            );
        });
        ui.label(
            RichText::new(format!(
                "Effective VBV for level {}: {} kbps / {} kbit (0 = automatic)",
                v.level,
                v.effective_vbv().0,
                v.effective_vbv().1
            ))
            .small(),
        );
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("H.264 level");
            egui::ComboBox::from_id_source("bd-level")
                .selected_text(v.level.clone())
                .show_ui(ui, |ui| {
                    for l in BLURAY_LEVELS {
                        ui.selectable_value(&mut v.level, l.to_string(), l);
                    }
                });
            ui.label("preset");
            egui::ComboBox::from_id_source("bd-preset")
                .selected_text(v.preset.clone())
                .show_ui(ui, |ui| {
                    for p in BLURAY_PRESETS {
                        ui.selectable_value(&mut v.preset, p.to_string(), p);
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Slices");
            ui.add(egui::DragValue::new(&mut v.slices).clamp_range(1..=16u32));
            ui.label("B-frames");
            ui.add(egui::DragValue::new(&mut v.bframes).clamp_range(0..=8u32));
            ui.label("Ref frames");
            ui.add(egui::DragValue::new(&mut v.ref_frames).clamp_range(1..=16u32));
        });
        ui.horizontal(|ui| {
            ui.label("GOP frames (0 = one second)");
            ui.add(egui::DragValue::new(&mut v.gop_frames).clamp_range(0..=300u32));
            ui.label(format!("-> {}", v.effective_gop()));
        });
        ui.checkbox(&mut v.aud, "Access unit delimiters (AUD)");
        ui.checkbox(&mut v.pic_timing_sei, "Picture timing SEI");
        ui.checkbox(&mut v.bluray_compliance, "Strict Blu-ray limits");
        ui.checkbox(&mut v.two_pass, "Two-pass VBR");
        ui.horizontal(|ui| {
            ui.label("NAL HRD");
            egui::ComboBox::from_id_source("bd-hrd")
                .selected_text(v.nal_hrd.clone())
                .show_ui(ui, |ui| {
                    for o in ["vbr", "cbr", "none"] {
                        ui.selectable_value(&mut v.nal_hrd, o.to_string(), o);
                    }
                });
        });
        ui.separator();
        let errs = v.validate();
        if errs.is_empty() {
            ui.label(RichText::new("Settings are within Blu-ray limits.").color(egui::Color32::from_rgb(0x2e, 0x9e, 0x5f)));
        } else {
            for e in errs {
                ui.colored_label(egui::Color32::from_rgb(0xc0, 0x39, 0x2b), format!("\u{26a0} {}", e));
            }
        }
        for n in v.compliance_notes() {
            ui.label(RichText::new(format!("\u{2139} {}", n)).small());
        }
    });
}

fn audio_tab(ui: &mut egui::Ui, p: &mut BdProject) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Audio tracks");
        ui.label(
            RichText::new("Lossless primary, laced core, commentary and downmix tracks, each with a language tag and a sync offset.")
                .small(),
        );
        let mut remove: Option<usize> = None;
        let mut add_core_after: Option<usize> = None;
        let mut add_downmix_after: Option<usize> = None;
        for (i, t) in p.audio.iter_mut().enumerate() {
            let title = format!(
                "{}. {} [{}]",
                i + 1,
                if t.label.trim().is_empty() { "Track" } else { &t.label },
                t.language
            );
            egui::CollapsingHeader::new(title)
                .default_open(i == 0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Label");
                        ui.text_edit_singleline(&mut t.label);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Role");
                        egui::ComboBox::from_id_source(format!("bd-arole-{}", i))
                            .selected_text(t.role.label())
                            .show_ui(ui, |ui| {
                                for r in AudioRole::all() {
                                    ui.selectable_value(&mut t.role, r, r.label());
                                }
                            });
                        ui.label("Codec");
                        egui::ComboBox::from_id_source(format!("bd-acodec-{}", i))
                            .selected_text(t.codec.label())
                            .show_ui(ui, |ui| {
                                for c in AudioCodec::all() {
                                    ui.selectable_value(&mut t.codec, c, c.label());
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Language");
                        ui.add(
                            egui::TextEdit::singleline(&mut t.language)
                                .desired_width(42.0)
                                .char_limit(3),
                        );
                        ui.label("Channels");
                        ui.add(egui::DragValue::new(&mut t.channels).clamp_range(1..=8u32));
                        ui.label("Rate");
                        egui::ComboBox::from_id_source(format!("bd-arate-{}", i))
                            .selected_text(format!("{} Hz", t.sample_rate))
                            .show_ui(ui, |ui| {
                                for r in BLURAY_SAMPLE_RATES {
                                    ui.selectable_value(
                                        &mut t.sample_rate,
                                        r,
                                        format!("{} Hz", r),
                                    );
                                }
                            });
                        ui.label("Bitrate");
                        ui.add(
                            egui::DragValue::new(&mut t.bitrate_kbps)
                                .clamp_range(0..=9216u32)
                                .suffix(" kbps"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Sync offset");
                        ui.add(
                            egui::DragValue::new(&mut t.offset_ms)
                                .clamp_range(-60_000..=60_000i64)
                                .suffix(" ms"),
                        );
                        ui.label(
                            RichText::new("positive = later").small(),
                        );
                    });
                    path_row(ui, "Source file", &mut t.source, "C:\\media\\main_truehd.thd");
                    if t.codec == AudioCodec::TrueHd {
                        path_row(
                            ui,
                            "AC-3 core file (for lacing)",
                            &mut t.core_source,
                            "C:\\media\\main_core.ac3",
                        );
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Lace a core after this").clicked() {
                            add_core_after = Some(i);
                        }
                        if ui.button("Add downmix").clicked() {
                            add_downmix_after = Some(i);
                        }
                        if ui.button("Remove track").clicked() {
                            remove = Some(i);
                        }
                    });
                    let errs = t.validate();
                    for e in errs {
                        ui.colored_label(
                            egui::Color32::from_rgb(0xc0, 0x39, 0x2b),
                            format!("\u{26a0} {}", e),
                        );
                    }
                });
        }
        if let Some(i) = remove {
            if p.audio.len() > 1 {
                p.audio.remove(i);
            }
        }
        if let Some(i) = add_core_after {
            let mut core = crate::bd::config::AudioTrackConfig::default();
            core.label = "AC-3 core".into();
            core.role = AudioRole::CompatibilityCore;
            core.codec = AudioCodec::Ac3;
            core.language = p.audio[i].language.clone();
            core.channels = p.audio[i].channels.min(6);
            core.bitrate_kbps = 640;
            p.audio.insert(i + 1, core);
        }
        if let Some(i) = add_downmix_after {
            let mut dm = crate::bd::config::AudioTrackConfig::default();
            dm.label = "Stereo downmix".into();
            dm.role = AudioRole::Downmix;
            dm.codec = AudioCodec::Ac3;
            dm.language = p.audio[i].language.clone();
            dm.channels = 2;
            dm.bitrate_kbps = 192;
            dm.downmix_from = Some(i);
            p.audio.insert(i + 1, dm);
        }
        ui.horizontal(|ui| {
            if ui.button("+ Add audio track").clicked() {
                p.audio.push(crate::bd::config::AudioTrackConfig::default());
            }
        });
        ui.separator();
        ui.heading("Lacing");
        ui.horizontal(|ui| {
            ui.label("Mode");
            egui::ComboBox::from_id_source("bd-lacing")
                .selected_text(p.lacing.mode.label())
                .show_ui(ui, |ui| {
                    for m in LacingMode::all() {
                        ui.selectable_value(&mut p.lacing.mode, m, m.label());
                    }
                });
        });
        ui.label(
            RichText::new("The native lacer interleaves TrueHD access units with the AC-3 core frames, or keeps the streams separate and writes an exact sync map.")
                .small(),
        );
    });
}

fn subtitles_tab(ui: &mut egui::Ui, p: &mut BdProject, sources: &mut BdSources) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Subtitles");
        let mut remove: Option<usize> = None;
        for (i, s) in p.subtitles.iter_mut().enumerate() {
            egui::CollapsingHeader::new(format!(
                "{} [{}]",
                if s.label.trim().is_empty() { "Subtitle" } else { &s.label },
                s.language
            ))
            .default_open(i == 0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Label");
                    ui.text_edit_singleline(&mut s.label);
                    ui.label("Language");
                    ui.add(
                        egui::TextEdit::singleline(&mut s.language)
                            .desired_width(42.0)
                            .char_limit(3),
                    );
                });
                path_row(ui, "Subtitle file (.srt or .ass)", &mut s.source, "C:\\media\\subs.srt");
                ui.horizontal(|ui| {
                    ui.label("Sync offset");
                    ui.add(
                        egui::DragValue::new(&mut s.offset_ms)
                            .clamp_range(-60_000..=60_000i64)
                            .suffix(" ms"),
                    );
                    ui.label("Text size");
                    ui.add(
                        egui::DragValue::new(&mut s.font_size)
                            .clamp_range(8.0..=120.0)
                            .suffix(" px"),
                    );
                });
                path_row(ui, "Font (optional)", &mut s.font, "C:\\Windows\\Fonts\\segoeui.ttf");
                if ui.button("Remove subtitle").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            p.subtitles.remove(i);
        }
        if ui.button("+ Add subtitle track").clicked() {
            p.subtitles.push(crate::bd::config::SubtitleTrackConfig::default());
        }
        path_row(
            ui,
            "Font for every subtitle track (optional)",
            &mut sources.font,
            "empty = a system font is used",
        );
        ui.separator();
        ui.heading("Chapters");
        path_row(
            ui,
            "Chapter file",
            &mut p.chapters.source,
            "OGM / tsMuxeR / ffmetadata / plain text",
        );
        ui.checkbox(&mut p.chapters.align_to_keyframes, "Align chapters to keyframes");
        ui.horizontal(|ui| {
            ui.label("Snap to");
            egui::ComboBox::from_id_source("bd-snap")
                .selected_text(p.chapters.snap.label())
                .show_ui(ui, |ui| {
                    for s in ChapterSnap::all() {
                        ui.selectable_value(&mut p.chapters.snap, s, s.label());
                    }
                });
        });
        path_row(
            ui,
            "Keyframe list or H.264 elementary stream (optional)",
            &mut p.chapters.keyframe_source,
            "an .264 file is scanned for IDR frames; a .txt lists times or frame numbers",
        );
        ui.horizontal(|ui| {
            ui.label("Frame rate for frame-numbered keyframes");
            ui.add(
                egui::DragValue::new(&mut p.chapters.fps_num)
                    .clamp_range(1..=240000u32)
                    .suffix(" /"),
            );
            ui.add(egui::DragValue::new(&mut p.chapters.fps_den).clamp_range(1..=1001u32));
        });
    });
}

/// What the DiscCraft section asked for this frame.
#[derive(Default)]
struct DiscCraftActions {
    find: bool,
    send: bool,
    open_folder: bool,
}

fn output_tab(
    ui: &mut egui::Ui,
    p: &mut BdProject,
    sources: &BdSources,
    report: &Option<BdReport>,
    build_now: &mut bool,
    dc: &mut DiscCraftActions,
    dc_status: &str,
) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.heading("Output");
        path_row(
            ui,
            "Output folder",
            &mut p.output.output_dir,
            "C:\\Blu-ray\\MyMovie",
        );
        ui.horizontal(|ui| {
            ui.label("File name");
            ui.add(egui::TextEdit::singleline(&mut p.output.base_name).desired_width(180.0));
            ui.label("Disc name");
            ui.add(egui::TextEdit::singleline(&mut p.output.disc_name).desired_width(90.0));
        });
        ui.checkbox(&mut p.output.write_manifest, "Write the authoring manifest (JSON)");
        ui.checkbox(&mut p.output.write_meta, "Write the tsMuxeR .meta file");
        ui.checkbox(&mut p.output.write_chapters, "Write the chapter file");
        ui.checkbox(
            &mut p.output.copy_video_when_no_encoder,
            "Copy an elementary video stream when no encoder is available",
        );
        ui.label(
            RichText::new(format!(
                "Estimated size for one hour of program: {}",
                human_bytes(p.estimated_bytes_per_hour())
            ))
            .small(),
        );
        ui.separator();
        if ui
            .add(
                egui::Button::new(
                    RichText::new("\u{25b6} Build authoring files").strong(),
                )
                .min_size(egui::vec2(220.0, 30.0)),
            )
            .clicked()
        {
            *build_now = true;
        }
        let _ = sources;
        if let Some(r) = report {
            ui.add_space(6.0);
            if r.ok {
                ui.label(
                    RichText::new("Build finished.")
                        .strong()
                        .color(egui::Color32::from_rgb(0x2e, 0x9e, 0x5f)),
                );
            } else {
                ui.label(
                    RichText::new("Build has problems.")
                        .strong()
                        .color(egui::Color32::from_rgb(0xc0, 0x39, 0x2b)),
                );
            }
            for s in &r.summary {
                ui.label(format!("\u{2713} {}", s));
            }
            for w in &r.warnings {
                ui.colored_label(egui::Color32::from_rgb(0xb8, 0x86, 0x0b), format!("\u{26a0} {}", w));
            }
            for e in &r.errors {
                ui.colored_label(egui::Color32::from_rgb(0xc0, 0x39, 0x2b), format!("\u{2717} {}", e));
            }
            if !r.files.is_empty() {
                egui::CollapsingHeader::new(format!("Files written ({})", r.files.len()))
                    .show(ui, |ui| {
                        for f in &r.files {
                            ui.label(format!(
                                "{} - {} ({})",
                                f.path,
                                f.description,
                                human_bytes(f.bytes)
                            ));
                        }
                    });
            }
        }
        ui.add_space(8.0);
        ui.separator();
        ui.heading("Burn with DiscCraft");
        ui.label(
            RichText::new(
                "ChimeraCraftHD makes Blu-ray-compatible files but does not burn discs. \
                 Send the finished build to DiscCraft to author and burn it.",
            )
            .small(),
        );
        path_row(
            ui,
            "DiscCraft program",
            &mut p.output.disccraft_path,
            "Leave empty to find DiscCraft automatically",
        );
        ui.horizontal(|ui| {
            if ui.button("Find DiscCraft").clicked() {
                dc.find = true;
            }
            let built = report.as_ref().map(|r| r.ok && !r.files.is_empty()).unwrap_or(false);
            if ui
                .add_enabled(built, egui::Button::new(RichText::new("Send to DiscCraft").strong()))
                .on_disabled_hover_text("Build the authoring files first.")
                .on_hover_text("Writes a .disccraft.json sheet listing every file and opens DiscCraft with it.")
                .clicked()
            {
                dc.send = true;
            }
            if ui
                .add_enabled(!p.output.output_dir.trim().is_empty(), egui::Button::new("Open output folder"))
                .clicked()
            {
                dc.open_folder = true;
            }
        });
        ui.checkbox(
            &mut p.output.send_to_disccraft_after_build,
            "Send to DiscCraft automatically after a successful build",
        );
        if !dc_status.is_empty() {
            ui.label(RichText::new(dc_status).small());
        }
    });
}

/// Draw the window. Returns true when the Build button ran the pipeline
/// this frame (so the caller can repaint).
pub fn show(
    ctx: &egui::Context,
    state: &mut BdDialogState,
    selected: Option<&crate::bd::config::LegacyEncodeSettings>,
) -> bool {
    if !state.open {
        return false;
    }
    state.ensure_engine();
    let mut open = state.open;
    let mut build_now = false;
    let mut build_ran = false;
    let mut dc = DiscCraftActions::default();
    egui::Window::new("Blu-ray Authoring")
        .open(&mut open)
        .resizable(true)
        .default_width(860.0)
        .default_height(680.0)
        .min_width(680.0)
        .min_height(420.0)
        .show(ctx, |ui| {
            // header
            ui.horizontal(|ui| {
                ui.heading("Authoring");
                ui.label(
                    RichText::new(format!(
                        "{} - {}x{} @ {:.3} fps",
                        state.project.name,
                        state.project.video.width,
                        state.project.video.height,
                        state.project.video.fps()
                    ))
                    .small(),
                );
            });
            ui.horizontal(|ui| {
                for (i, t) in TABS.iter().enumerate() {
                    if ui.selectable_label(state.tab == i, *t).clicked() {
                        state.tab = i;
                    }
                }
                ui.separator();
                if let Some(legacy) = selected {
                    if ui
                        .button("Use selected queue settings")
                        .on_hover_text(format!("{} -> {}", legacy.source, legacy.output))
                        .clicked()
                    {
                        // Migration shim: the old flat settings become the
                        // typed Blu-ray project without losing any field.
                        state.project = crate::bd::config::BdProject::from_legacy(legacy);
                        state.sources.video = legacy.source.clone();
                        state.report = None;
                        state.status = "Imported the selected queue item's settings.".into();
                    }
                }
            });
            ui.separator();
            let errs = state.project.validate();
            if !errs.is_empty() {
                egui::CollapsingHeader::new(
                    RichText::new(format!("\u{26a0} {} thing(s) to fix", errs.len()))
                        .color(egui::Color32::from_rgb(0xc0, 0x39, 0x2b)),
                )
                .default_open(false)
                .show(ui, |ui| {
                    for e in &errs {
                        ui.colored_label(egui::Color32::from_rgb(0xc0, 0x39, 0x2b), e);
                    }
                });
            }
            match state.tab {
                0 => video_tab(ui, &mut state.project.video),
                1 => audio_tab(ui, &mut state.project),
                2 => subtitles_tab(ui, &mut state.project, &mut state.sources),
                3 => output_tab(
                    ui,
                    &mut state.project,
                    &state.sources,
                    &state.report,
                    &mut build_now,
                    &mut dc,
                    &state.disccraft_status,
                ),
                _ => {}
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.checkbox(&mut state.show_engines, "Codec engines");
                if !state.status.is_empty() {
                    ui.label(RichText::new(&state.status).small());
                }
            });
            if state.show_engines {
                ui.label(format!(
                    "\u{2022} H.264: {}",
                    if state.x264.found {
                        format!("ready ({})", state.x264.library)
                    } else {
                        "libx264 not found".to_string()
                    }
                ));
                ui.label(format!(
                    "\u{2022} H.265: {}",
                    if state.x265.found {
                        format!("ready ({})", state.x265.library)
                    } else {
                        "libx265 not found".to_string()
                    }
                ));
                ui.label(format!(
                    "\u{2022} FFmpeg: {}",
                    if state.ffmpeg.libraries.is_empty() {
                        "libraries not found".to_string()
                    } else {
                        format!(
                            "{} ({})",
                            state.ffmpeg.version.clone().unwrap_or_else(|| "loaded".into()),
                            state.ffmpeg.libraries.join(", ")
                        )
                    }
                ));
                for (name, ok) in &state.ffmpeg.encoders {
                    ui.label(RichText::new(format!("   {} {}", if *ok { "\u{2713}" } else { "\u{2717}" }, name)).small());
                }
                ui.label(format!(
                    "\u{2022} Font: {}",
                    state
                        .system_font
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_else(|| "no system font found".into())
                ));
            }
        });
    state.open = open;
    if build_now {
        let report = pipeline::run(&mut state.project, &state.sources);
        state.status = report.message();
        let send = report.ok && state.project.output.send_to_disccraft_after_build;
        state.report = Some(report);
        build_ran = true;
        dc.send |= send;
    }
    if dc.find {
        state.disccraft_status = match crate::bd::disccraft::find_disccraft() {
            Some(p) => {
                state.project.output.disccraft_path = p.to_string_lossy().to_string();
                format!("Found DiscCraft: {}", p.display())
            }
            None => "DiscCraft was not found. Type or paste where DiscCraft is installed.".into(),
        };
    }
    if dc.open_folder {
        if let Err(e) = crate::bd::disccraft::open_folder(&state.project.output.output_dir) {
            state.disccraft_status = format!("Could not open the folder: {}", e);
        }
    }
    if dc.send {
        state.disccraft_status = send_to_disccraft(state);
    }
    build_ran
}

fn send_to_disccraft(state: &mut BdDialogState) -> String {
    use crate::bd::disccraft;
    let Some(report) = state.report.as_ref() else {
        return "Build the authoring files first.".into();
    };
    let handoff = match disccraft::write_handoff(&state.project, report) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let typed = state.project.output.disccraft_path.trim().to_string();
    let exe = if !typed.is_empty() {
        Some(PathBuf::from(typed))
    } else {
        disccraft::find_disccraft()
    };
    match exe {
        Some(exe) if exe.exists() => match disccraft::launch(&exe, &handoff) {
            Ok(()) => {
                state.project.output.disccraft_path = exe.to_string_lossy().to_string();
                format!("Opened DiscCraft with {}", handoff.display())
            }
            Err(e) => e,
        },
        Some(exe) => format!(
            "Wrote {} but DiscCraft is not at {}. Fix the path or open the sheet from DiscCraft.",
            handoff.display(),
            exe.display()
        ),
        None => format!(
            "Wrote {}. DiscCraft was not found - open that sheet from DiscCraft, or set its location above.",
            handoff.display()
        ),
    }
}
