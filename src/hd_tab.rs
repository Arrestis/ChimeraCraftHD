//! The HD Audio tab: the whole `suite` crate (encoder, Dolby Atmos, player
//! and stream tools) inside this window, in this window's colours.

use super::*;

/// The suite's colours for the current light or dark look.
fn skin(pal: &Palette) -> suite::ui::Skin {
    let c = Color32::from_rgb;
    suite::ui::Skin {
        bg: pal.bg,
        panel: pal.panel_bright,
        inner: if pal.dark { pal.tab_active } else { pal.header_bg },
        ink: pal.text,
        note: pal.muted,
        line: if pal.dark { c(0x1d, 0x4c, 0x70) } else { pal.border },
        field: if pal.dark { pal.tab_bg } else { Color32::WHITE },
        readout: if pal.dark { pal.header_bg } else { pal.tab_bg },
        // Meters, read-outs and the speaker picture stay dark in both looks.
        well: c(0x00, 0x0a, 0x15),
        button: pal.button_bg,
        button_ink: pal.text,
        on: if pal.dark { c(0x1f, 0x6f, 0xc4) } else { pal.button_active },
        gold: c(0xff, 0xbe, 0x2e),
        info: if pal.dark { c(0x6f, 0xb7, 0xff) } else { c(0x1a, 0x5f, 0xa8) },
        good: if pal.dark { c(0x5f, 0xd0, 0x70) } else { c(0x0b, 0x6b, 0x22) },
        bad: if pal.dark { c(0xff, 0x82, 0x78) } else { c(0xc8, 0x1e, 0x1e) },
        bad_fill: if pal.dark { c(0x5a, 0x1a, 0x1a) } else { c(0xff, 0xb8, 0xb8) },
    }
}

impl App {
    /// Open the tab, for a test picture, at one of its screens.
    pub(crate) fn show_hd(&mut self, view: &str, files: &[PathBuf]) {
        self.hd = Some(Box::new(suite::ui::test_app(view, files)));
        self.hd_showing = true;
    }

    fn hd(&mut self) -> &mut suite::ui::App {
        self.hd.get_or_insert_with(Default::default)
    }

    /// Every frame: its encodes carry on whichever tab is showing.
    pub(crate) fn tick_hd(&mut self, ctx: &egui::Context, pal: &Palette) {
        if self.hd.is_none() && !self.hd_showing {
            return;
        }
        suite::ui::set_skin(skin(pal));
        suite::external::set_ffmpeg(self.ffmpeg_path.as_deref().unwrap_or(""));
        self.hd().tick(ctx);
        let files = self.hd().take_for_muxer();
        if !files.is_empty() {
            self.set_tab(false);
            self.open_splitter();
            for f in files {
                self.add_mux_input(f.to_string_lossy().to_string());
            }
            self.mx_after_inputs_changed();
        }
    }

    /// The two tabs under the menu bar.
    pub(crate) fn show_tabs(&mut self, ctx: &egui::Context, pal: &Palette) {
        let mut pick = None;
        egui::TopBottomPanel::top("app_tabs")
            .exact_height(30.0)
            .frame(egui::Frame::none().fill(pal.header_bg).inner_margin(egui::Margin { left: 6.0, right: 6.0, top: 4.0, bottom: 0.0 }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (hd, name) in [(false, "Media Encoder"), (true, "HD Audio")] {
                        let on = self.hd_showing == hd;
                        let text = egui::RichText::new(name).size(13.0).color(if on { pal.text } else { pal.muted });
                        let tab = egui::Button::new(text)
                            .fill(if on { pal.tab_active } else { pal.tab_bg })
                            .stroke(Stroke::new(1.0, pal.border))
                            .rounding(egui::Rounding { nw: 5.0, ne: 5.0, sw: 0.0, se: 0.0 })
                            .min_size(Vec2::new(124.0, 26.0));
                        let r = ui.add(tab);
                        if on {
                            ui.painter().hline(r.rect.x_range(), r.rect.max.y - 1.0, Stroke::new(2.0, pal.focus_border));
                        }
                        if r.clicked() {
                            pick = Some(hd);
                        }
                    }
                });
            });
        if let Some(hd) = pick {
            self.set_tab(hd);
        }
    }

    pub(crate) fn set_tab(&mut self, hd: bool) {
        if !hd && self.hd_showing {
            if let Some(s) = &mut self.hd {
                s.hide();
            }
        }
        self.hd_showing = hd;
    }

    pub(crate) fn show_hd_tab(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        suite::ui::set_skin(skin(&pal));
        self.hd().show(ctx);
    }

    /// Over either tab: closing while its encodes run asks first.
    pub(crate) fn show_hd_quit(&mut self, ctx: &egui::Context) {
        if let Some(s) = &mut self.hd {
            s.quit_question(ctx);
        }
    }

    /// The queue's selected file becomes the HD encoder's input.
    pub(crate) fn send_selected_to_hd(&mut self) {
        let Some(job) = self.selected_job.and_then(|i| self.jobs.get(i)) else { return };
        let source = PathBuf::from(&job.source);
        suite::external::set_ffmpeg(self.ffmpeg_path.as_deref().unwrap_or(""));
        self.hd().load(&source);
        self.set_tab(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut a = App::new(None, false, false, false, false, false, false, false, false, false, false);
        a.splash_done = true;
        a
    }
    fn frame(ctx: &egui::Context, a: &mut App, events: Vec<egui::Event>, dropped: Vec<PathBuf>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1510.0, 799.0))),
            dropped_files: dropped.into_iter().map(|p| egui::DroppedFile { path: Some(p), ..Default::default() }).collect(),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| a.draw_frame(ctx));
    }
    fn click(ctx: &egui::Context, a: &mut App, at: egui::Pos2) {
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(ctx, a, vec![egui::Event::PointerMoved(at)], vec![]);
        frame(ctx, a, vec![press(true)], vec![]);
        frame(ctx, a, vec![press(false)], vec![]);
    }
    fn wav(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hdtab_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("Tone_L.wav");
        suite::audio::write_wav(&f, 48000, 24, &[vec![1000; 48000]], None).unwrap();
        f
    }

    #[test]
    fn real_clicks_switch_tabs_and_the_look_is_put_back() {
        let ctx = egui::Context::default();
        let mut a = app();
        frame(&ctx, &mut a, vec![], vec![]);
        let spacing = ctx.style().spacing.item_spacing;
        assert!(!a.hd_showing && a.hd.is_none(), "nothing is loaded until the tab is opened");
        click(&ctx, &mut a, egui::pos2(200.0, 44.0));
        assert!(a.hd_showing);
        frame(&ctx, &mut a, vec![], vec![]);
        assert_eq!(ctx.style().spacing.item_spacing, spacing);
        click(&ctx, &mut a, egui::pos2(60.0, 44.0));
        assert!(!a.hd_showing);
        frame(&ctx, &mut a, vec![], vec![]);
    }

    #[test]
    fn system_presets_start_closed() {
        let a = app();
        let row = a.preset_rows.iter().find(|r| r.name == "System Presets").unwrap();
        assert!(!row.expanded);
    }

    #[test]
    fn dropped_files_go_to_the_tab_that_is_showing() {
        let f = wav("drop");
        let ctx = egui::Context::default();
        let mut a = app();
        a.hd = Some(Box::new(suite::ui::test_app("", &[])));
        a.hd_showing = true;
        let jobs = a.jobs.len();
        frame(&ctx, &mut a, vec![], vec![f.clone()]);
        assert_eq!(a.jobs.len(), jobs);
        assert_eq!(a.hd().loaded_files(), vec![f.clone()]);
        a.set_tab(false);
        frame(&ctx, &mut a, vec![], vec![f.clone()]);
        assert_eq!(a.jobs.len(), jobs + 1);
        assert_eq!(a.hd().loaded_files().len(), 1);
    }

    #[test]
    fn delete_on_the_hd_tab_leaves_the_queue_alone() {
        let ctx = egui::Context::default();
        let mut a = app();
        a.hd = Some(Box::new(suite::ui::test_app("", &[])));
        a.add_job(r"C:\nothing.mp4".into(), "H.264 (Legacy)".into(), "Match Source - High bitrate".into());
        a.selected_job = Some(0);
        let n = a.jobs.len();
        let key = || vec![egui::Event::Key { key: egui::Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }];
        a.hd_showing = true;
        frame(&ctx, &mut a, key(), vec![]);
        assert_eq!(a.jobs.len(), n);
        a.set_tab(false);
        frame(&ctx, &mut a, key(), vec![]);
        assert_eq!(a.jobs.len(), n - 1);
    }

    #[test]
    fn a_queued_file_opens_in_the_hd_tab() {
        let f = wav("send");
        let mut a = app();
        a.hd = Some(Box::new(suite::ui::test_app("", &[])));
        a.add_job(f.to_string_lossy().into(), "H.264 (Legacy)".into(), "Match Source - High bitrate".into());
        a.selected_job = Some(a.jobs.len() - 1);
        a.send_selected_to_hd();
        assert!(a.hd_showing);
        assert_eq!(a.hd().loaded_files(), vec![f]);
    }

    /// Real sound goes in at the HD tab, is encoded while the other tab
    /// shows, and lands in the Muxer.
    #[test]
    fn an_hd_encode_finishes_on_the_other_tab_and_reaches_the_muxer() {
        let f = wav("mux");
        let ctx = egui::Context::default();
        let mut a = app();
        a.hd = Some(Box::new(suite::ui::test_app("", &[])));
        let out = a.hd().test_encode(&f, f.parent().unwrap());
        a.set_tab(false);
        for _ in 0..600 {
            frame(&ctx, &mut a, vec![], vec![]);
            if a.hd().finished() { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(a.hd().finished() && out.is_file(), "{}", a.hd().test_log());
        a.hd().send_to_muxer(out.clone());
        frame(&ctx, &mut a, vec![], vec![]);
        assert!(a.splitter_open);
        assert!(a.sp_mux_inputs.iter().any(|i| Path::new(&i.path) == out));
        // Where FFmpeg is installed, the Muxer can read what was made.
        if let Some(probe) = find_tool("ffprobe") {
            let o = Command::new(probe).args(["-v", "error", "-show_entries", "stream=codec_name,profile", "-of", "csv=p=0"]).arg(&out).output().unwrap();
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            assert!(text.contains("dts"), "{text} {}", String::from_utf8_lossy(&o.stderr));
        }
    }
}
