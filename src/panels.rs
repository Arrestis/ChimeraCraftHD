//! What is inside each panel. Every function draws into the `Ui` it is
//! given - already clipped to the panel's own frame, so nothing can spill
//! over a neighbour - wherever the panel happens to be docked.

use super::*;

impl App {
    /// Draw one panel inside its frame.
    pub(crate) fn draw_panel(&mut self, ui: &mut egui::Ui, panel: dock::Panel, rect: Rect, pal: Palette) {
        let pad = if panel == dock::Panel::Encoding { 6.0 } else { PANEL_PAD_X };
        let content = Rect::from_min_max(
            egui::pos2(rect.min.x + pad, rect.min.y + PANEL_PAD_TOP),
            egui::pos2(rect.max.x - pad, rect.max.y - PANEL_PAD_BOTTOM),
        );
        let mut inner = ui.child_ui_with_id_source(
            content,
            egui::Layout::top_down(egui::Align::LEFT),
            ("panel", panel),
        );
        inner.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        match panel {
            dock::Panel::Queue => self.draw_queue(&mut inner, content, pal),
            dock::Panel::Encoding => self.draw_encoding(&mut inner, content, pal),
            dock::Panel::Presets => self.draw_presets(&mut inner, content, pal),
            dock::Panel::Watch => self.draw_watch(&mut inner, content, pal),
            dock::Panel::PathMap => self.draw_path_mapping(&mut inner, content, pal),
        }
    }

    /// The whole workspace: docked frames, what is in them, the dividers.
    pub(crate) fn show_workspace(&mut self, ctx: &egui::Context, pal: Palette) {
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg))
            .show(ctx, |ui| {
                let full = ui.available_rect_before_wrap();
                let need = self.dock.min_size();
                if need.x <= full.width() + 0.5 && need.y <= full.height() + 0.5 {
                    self.show_docked(ui, full, pal);
                    return;
                }
                // A window too small for every panel's minimum: scroll the
                // workspace rather than squash anything out of reach.
                egui::ScrollArea::both()
                    .id_source("workspace_scroll")
                    .auto_shrink([false, false])
                    .drag_to_scroll(false)
                    .show(ui, |ui| {
                        let (area, _) = ui.allocate_exact_size(need.max(full.size()), Sense::hover());
                        self.show_docked(ui, area, pal);
                    });
            });
        if self.dock.take_changed() && self.screenshot_path.is_none() && self.bench.is_none() {
            save_setting(LAYOUT_FILE, &self.dock.to_json());
        }
    }

    fn show_docked(&mut self, ui: &mut egui::Ui, area: Rect, pal: Palette) {
        let style = dock::Style {
            panel: pal.panel,
            border: pal.border,
            focus: pal.focus_border,
            strip: pal.tab_bg,
            tab: pal.tab_active,
            tab_back: pal.header_bg,
            text: pal.text,
            muted: pal.muted,
        };
        let lang = self.gui_lang.clone();
        let rules = self.path_mappings.len();
        let title = move |p: dock::Panel| match p {
            dock::Panel::Queue => i18n::tr(&lang, "Queue").to_string(),
            dock::Panel::Encoding => i18n::tr(&lang, "Encoding").to_string(),
            dock::Panel::Presets => i18n::tr(&lang, "Preset Browser").to_string(),
            dock::Panel::Watch => i18n::tr(&lang, "Watch Folders").to_string(),
            dock::Panel::PathMap => format!("{} ({})", i18n::tr(&lang, "Path Mapping"), rules),
        };
        let panels = self.dock.show_frames(ui, area, &style, &title);
        if panels.is_empty() {
            let lines = Rect::from_center_size(area.center(), Vec2::new(area.width().min(360.0), 70.0));
            ui.allocate_ui_at_rect(lines, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("Every panel is closed. Open one from the Window menu.").color(pal.muted));
                    if ui.button("Reset layout").clicked() {
                        self.dock.reset();
                    }
                });
            });
        }
        for (panel, rect) in panels {
            self.draw_panel(ui, panel, rect, pal);
        }
        self.dock.show_dividers(ui, area, &style);
    }

    fn run_queue_tool(&mut self, tool: QueueTool) {
        match tool {
            QueueTool::Add => {
                self.dlg_source.clear();
                self.dlg_output.clear();
                self.dlg_error.clear();
                self.dlg_format = "H.264 (Legacy)".into();
                self.add_source_open = true;
            }
            QueueTool::AddMenu => self.add_source_open = true,
            QueueTool::Remove => self.remove_selected_job(),
            QueueTool::Duplicate => self.duplicate_selected_job(),
            QueueTool::Browse => self.open_browse(0),
            QueueTool::Search => self.open_file_search(),
            QueueTool::Muxer => self.open_splitter(),
            QueueTool::BluRay => self.bd.open = true,
            QueueTool::Stop => self.stop_encoding(),
            QueueTool::Start => self.start_queue(),
            QueueTool::Filter | QueueTool::Gpu | QueueTool::Auto => {}
        }
    }

    /// Graphics-card (GPU) encoding: the master switch for jobs added from
    /// now on, applied at once to everything already queued. The chosen card
    /// family lives in Export Settings.
    fn gpu_checkbox(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let label = self.t("Use GPU");
        let resp = ui.checkbox(&mut self.gpu_enabled, egui::RichText::new(label).size(11.0).color(pal.text));
        if resp.clicked() {
            let on = self.gpu_enabled;
            let engine = self.gpu_engine.clone();
            for queued in &mut self.jobs {
                queued.use_gpu = on;
                queued.gpu_engine = engine.clone();
            }
        }
        resp.on_hover_text(self.gpu_status_line());
    }

    /// The Queue's toolbar. Whatever doesn't fit moves, least important
    /// first, into the "»" menu, so nothing is ever cut off or overlaps.
    fn queue_toolbar(&mut self, ui: &mut egui::Ui, width: f32, pal: Palette) {
        use QueueTool::*;
        let selected = self.selected_job.is_some();
        let can_stop = self.is_encoding();
        let can_start = !can_stop && self.jobs.iter().any(|j| j.status == "Ready");
        // (tool, label, hint, enabled, importance: 0 goes last)
        let tools: Vec<(QueueTool, &str, &str, bool, u8)> = vec![
            (Add, "+", "Add Source", true, 0),
            (AddMenu, "···", "Add Source (menu)", true, 9),
            (Remove, "−", "Remove from Queue", selected, 3),
            (Duplicate, self.t("Duplicate"), "Duplicate the selected source", selected, 10),
            (Browse, self.t("Browse Files..."), "Browse for files to encode", true, 2),
            (Search, self.t("Search Files"), "Search for files to encode", true, 4),
            (Muxer, self.t("Muxer"), "Muxer (mux, split, join, demux)", true, 6),
            (BluRay, "Blu-ray", "Blu-ray Authoring", true, 7),
            (Filter, self.t("Filter queue"), "", true, 5),
            (Gpu, self.t("Use GPU"), "", true, 8),
            (Auto, self.t("Auto-Encode Watch Folders"), "", true, 11),
            (Stop, "■", "Stop Encoding", can_stop, 1),
            (Start, "▶", "Start Queue", can_start, 1),
        ];
        let widths: Vec<f32> = tools
            .iter()
            .map(|(t, label, ..)| match t {
                Filter => FILTER_MIN + TOOL_GAP,
                Gpu | Auto => checkbox_width(ui, label),
                Stop | Start => button_width(ui, label, 11.0),
                _ => button_width(ui, label, 12.0),
            })
            .collect();
        let ranks: Vec<u8> = tools.iter().map(|t| t.4).collect();
        let plan = plan_toolbar(&widths, &ranks, width, button_width(ui, "»", 12.0));
        let grow = plan.spare.min(FILTER_MAX - FILTER_MIN);
        let gap = plan.spare - if plan.shown[8] { grow } else { 0.0 };
        let mut run: Option<QueueTool> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(TOOL_GAP, 1.0);
            for (i, (tool, label, hint, enabled, _)) in tools.iter().enumerate() {
                if i == 9 {
                    // Everything from here on sits at the right.
                    if plan.overflow {
                        let menu = ui.menu_button(egui::RichText::new("»").size(12.0).color(pal.text), |ui| {
                            for (j, (tool, label, _, enabled, _)) in tools.iter().enumerate() {
                                if plan.shown[j] {
                                    continue;
                                }
                                match tool {
                                    Filter => {
                                        ui.add(egui::TextEdit::singleline(&mut self.queue_filter).desired_width(150.0).hint_text(*label));
                                    }
                                    Gpu => self.gpu_checkbox(ui, &pal),
                                    Auto => {
                                        ui.checkbox(&mut self.auto_encode, *label);
                                    }
                                    _ => {
                                        let name = if *tool == AddMenu { "Add Source..." } else { *label };
                                        if ui.add_enabled(*enabled, egui::Button::new(name)).clicked() {
                                            run = Some(*tool);
                                            ui.close_menu();
                                        }
                                    }
                                }
                            }
                        });
                        menu.response.on_hover_text("More");
                    }
                    ui.add_space(gap.max(0.0));
                }
                if !plan.shown[i] {
                    continue;
                }
                match tool {
                    Filter => {
                        ui.visuals_mut().extreme_bg_color = pal.tab_bg;
                        // 8 = the text box's own inner margins.
                        ui.add(
                            egui::TextEdit::singleline(&mut self.queue_filter)
                                .desired_width(FILTER_MIN + grow - 8.0)
                                .hint_text(*label),
                        );
                    }
                    Gpu => self.gpu_checkbox(ui, &pal),
                    Auto => {
                        ui.checkbox(&mut self.auto_encode, egui::RichText::new(*label).size(11.0).color(pal.text));
                    }
                    Stop | Start => {
                        let (colour, fill) = match (tool, enabled) {
                            (Stop, true) if pal.dark => (Color32::from_rgb(0xe0, 0x6a, 0x5a), pal.button_bg),
                            (Stop, true) => (Color32::from_rgb(0xa6, 0x2a, 0x2a), pal.button_bg),
                            (Start, true) => (Color32::WHITE, pal.green),
                            _ => (pal.muted, pal.button_bg),
                        };
                        let b = egui::Button::new(egui::RichText::new(*label).size(if *tool == Stop { 10.0 } else { 11.0 }).color(colour))
                            .fill(fill)
                            .stroke(Stroke::new(1.0, pal.border));
                        if ui.add_enabled(*enabled, b).on_hover_text(*hint).clicked() {
                            run = Some(*tool);
                        }
                    }
                    _ => {
                        if toolbar_button(ui, label, hint, *enabled, &pal).clicked() {
                            run = Some(*tool);
                        }
                    }
                }
            }
            audit_fits(ui, width);
        });
        if let Some(tool) = run {
            self.run_queue_tool(tool);
        }
    }

    fn draw_queue(&mut self, ui: &mut egui::Ui, content: Rect, pal: Palette) {
        let mut bar = ui.child_ui(content, egui::Layout::top_down(egui::Align::LEFT));
        self.queue_toolbar(&mut bar, content.width(), pal);

        // table header
        let header_rect = Rect::from_min_size(content.min + Vec2::new(0.0, 24.0), Vec2::new(content.width(), 19.0));
        // Where the columns start; shared out more evenly in a narrow panel.
        let (at_preset, at_out, at_status) =
            if content.width() >= 460.0 { (0.115, 0.39, 0.775) } else { (0.22, 0.45, 0.76) };
        table_header(
            ui,
            header_rect,
            &[(self.t("Format"), 0.005), (self.t("Preset"), at_preset), (self.t("Output File"), at_out), (self.t("Status"), at_status)],
            &pal,
        );

        // rows
        let rows_rect = Rect::from_min_max(
            egui::pos2(content.min.x, header_rect.max.y + 1.0),
            egui::pos2(content.max.x, content.max.y),
        );
        let mut rows_ui = ui.child_ui(rows_rect, egui::Layout::top_down(egui::Align::LEFT));
        let w = rows_rect.width();
        let queue_query = self.queue_filter.trim().to_lowercase();
        let jobs_snapshot: Vec<(usize, Job)> = self
            .jobs
            .iter()
            .cloned()
            .enumerate()
            .filter(|(_, j)| {
                queue_query.is_empty()
                    || j.source.to_lowercase().contains(&queue_query)
                    || j.output.to_lowercase().contains(&queue_query)
                    || j.format.to_lowercase().contains(&queue_query)
                    || j.preset.to_lowercase().contains(&queue_query)
                    || j.status.to_lowercase().contains(&queue_query)
            })
            .collect();
        let queue_filtered = !queue_query.is_empty();
        let mut clicked_job: Option<usize> = None;
        let mut settings_for: Option<usize> = None;
        egui::ScrollArea::vertical()
            .id_source("queue_scroll")
            .auto_shrink([false, false])
            .show(&mut rows_ui, |ui| {
                if jobs_snapshot.is_empty() {
                    ui.add_space((rows_rect.height() * 0.1).min(18.0));
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(if queue_filtered {
                                self.t("No queued files match your filter.")
                            } else {
                                self.t("Queue is empty. Click + to add a source, drag a file here, or click Search Files.")
                            })
                            .size(11.5)
                            .color(pal.muted),
                        );
                    });
                }
                for (idx, job) in &jobs_snapshot {
                    let idx = *idx;
                    let row_h = 19.0;
                    let chosen = Some(idx) == self.selected_job;
                    let (rect1, resp1) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                    let painter = ui.painter().clone();
                    if chosen {
                        painter.rect_filled(rect1, 0.0, pal.selected_bg);
                    }
                    draw_disclosure(&painter, egui::pos2(rect1.min.x + 10.0, rect1.center().y), true, pal.muted);
                    // help "?" badge
                    let badge_c = egui::pos2(rect1.min.x + 30.0, rect1.center().y);
                    painter.circle_stroke(badge_c, 7.0, Stroke::new(1.0, pal.muted));
                    painter.text(badge_c, Align2::CENTER_CENTER, "?", FontId::proportional(10.0), pal.text);
                    text_in(&painter, egui::pos2(rect1.min.x + 44.0, rect1.center().y), w - 50.0, &file_name(&job.source), 11.5, pal.text);
                    if resp1.clicked() {
                        clicked_job = Some(idx);
                    }
                    if resp1.double_clicked() {
                        settings_for = Some(idx);
                    }

                    let (rect2, resp2) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click_and_drag());
                    let painter2 = ui.painter().clone();
                    if chosen {
                        painter2.rect_filled(rect2, 0.0, pal.selected_bg);
                    }
                    let mid_y = rect2.center().y;
                    draw_disclosure(&painter2, egui::pos2(rect2.min.x + 8.0, mid_y), true, pal.muted);
                    let preset_x = rect2.min.x + w * at_preset + 4.0;
                    // The format starts after the row's arrow, sooner when
                    // the column is narrow.
                    let fmt_x = (rect2.min.x + 38.0).min(preset_x - 34.0).max(rect2.min.x + 15.0);
                    let out_x = rect2.min.x + w * at_out + 4.0;
                    let status_x = rect2.min.x + w * at_status + 4.0;
                    // Selection arrows sit at the right-hand side of their
                    // column; words are shortened to end before the arrow.
                    let cell = |x: f32, end: f32| Rect::from_min_max(egui::pos2(x, rect2.min.y + 2.0), egui::pos2(end.max(x + 4.0), rect2.min.y + 17.0));
                    let link = |x: f32, end: f32, text: &str, underline: bool| {
                        let used = text_in(&painter2, egui::pos2(x, mid_y), end - x, text, 11.0, pal.link);
                        if underline && used > 0.0 {
                            painter2.line_segment(
                                [egui::pos2(x, rect2.min.y + 15.0), egui::pos2(x + used, rect2.min.y + 15.0)],
                                Stroke::new(1.0, pal.link),
                            );
                        }
                    };
                    link(fmt_x, preset_x - 16.0, &job.format, false);
                    draw_disclosure(&painter2, egui::pos2(preset_x - 9.0, mid_y), true, pal.link);
                    link(preset_x, out_x - 16.0, &job.preset, true);
                    draw_disclosure(&painter2, egui::pos2(out_x - 9.0, mid_y), true, pal.link);
                    link(out_x, status_x - 8.0, &job.output, true);
                    text_in(&painter2, egui::pos2(status_x, mid_y), rect2.max.x - status_x - 4.0, &i18n::translate_name(&self.gui_lang, &job.status), 11.0, pal.muted);
                    if resp2.clicked() {
                        clicked_job = Some(idx);
                    }
                    for (name, rect) in [
                        ("fmt", cell(fmt_x, preset_x - 4.0)),
                        ("preset", cell(preset_x, out_x - 4.0)),
                        ("out", cell(out_x, status_x - 8.0)),
                    ] {
                        let resp = ui.interact(rect, ui.id().with((name, idx)), Sense::click());
                        let resp = if name == "out" { resp.on_hover_text(&job.output) } else { resp };
                        if resp.clicked() {
                            clicked_job = Some(idx);
                            settings_for = Some(idx);
                        }
                    }
                }
            });
        if let Some(idx) = clicked_job {
            self.selected_job = Some(idx);
        }
        if let Some(idx) = settings_for {
            self.open_settings_for(idx);
        }
    }

    fn draw_encoding(&mut self, ui: &mut egui::Ui, content: Rect, pal: Palette) {
        // While encoding, a live picture of the video sits on
        // the right of the panel (16:9 box, caption and a
        // button for the larger preview window underneath).
        let pv_w = if self.current.is_some() {
            (content.width() * 0.4)
                .min(440.0)
                .min((content.height() - 34.0).max(0.0) * 16.0 / 9.0)
        } else {
            0.0
        };
        let info_rect = if pv_w >= 120.0 {
            let pv_rect = Rect::from_min_size(
                egui::pos2(content.max.x - pv_w, content.min.y + 4.0),
                Vec2::new(pv_w, pv_w * 9.0 / 16.0),
            );
            draw_encode_preview(ui.painter(), pv_rect, &self.preview, self.progress, self.simulated, &pal);
            let caption_rect = Rect::from_min_size(
                egui::pos2(pv_rect.min.x, pv_rect.max.y + 4.0),
                Vec2::new(pv_w, 22.0),
            );
            let mut cap = ui.child_ui(caption_rect, egui::Layout::left_to_right(egui::Align::Center));
            // Beside a small picture there is only room for the button.
            if pv_w >= 240.0 {
                cap.label(
                    egui::RichText::new(preview_caption(&self.preview, self.progress))
                        .size(11.0)
                        .color(pal.muted),
                );
            }
            cap.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.preview.window_open { "Hide larger preview" } else { "Larger preview" };
                if small_button(ui, label, "Show the encoding preview in its own, bigger window", &pal).clicked() {
                    self.preview.window_open = !self.preview.window_open;
                }
            });
            Rect::from_min_max(content.min, egui::pos2(content.max.x - pv_w - 14.0, content.max.y))
        } else {
            content
        };
        if let Some(idx) = self.current {
            let mut info = ui.child_ui(info_rect, egui::Layout::top_down(egui::Align::LEFT));
            // Scrolls when the panel is short, so Pause and Stop can
            // always be reached.
            egui::ScrollArea::vertical().id_source("encoding_scroll").auto_shrink([false, false]).show(&mut info, |child| {
            if let Some(job) = self.jobs.get(idx).cloned() {
                child.label(egui::RichText::new(file_name(&job.source)).strong().color(pal.text));
                child.label(
                    egui::RichText::new(format!(
                        "{}  •  {}  •  {}x{}  •  {}/s  •  {} {}",
                        job.format, job.preset, job.width, job.height, job.bitrate_kbps, job.audio_codec, job.audio_channels
                    ))
                    .size(11.0)
                    .color(pal.muted),
                );
                child.add_space(6.0);
                // progress bar
                let bar_w = (info_rect.width() - 2.0).clamp(40.0, 560.0);
                let (bar_rect, _) = child.allocate_exact_size(Vec2::new(bar_w, 16.0), Sense::hover());
                let painter = child.painter().clone();
                painter.rect_filled(bar_rect, 2.0, if pal.dark { translucent(darkened_blue(Color32::from_rgb(0x00, 0x1a, 0x34))) } else { translucent(Color32::from_rgb(0xff, 0xff, 0xff)) });
                painter.rect_stroke(bar_rect, 2.0, Stroke::new(1.0, pal.border));
                let filled_w = bar_w * self.bar_shown.clamp(0.0, 1.0);
                if filled_w > 2.0 {
                    painter.rect_filled(
                        Rect::from_min_size(bar_rect.min + Vec2::new(1.0, 1.0), Vec2::new(filled_w - 2.0, 14.0)),
                        2.0,
                        pal.green,
                    );
                }
                let pct = (self.progress * 100.0) as u32;
                // If ffmpeg has not reported a position
                // yet (its length is still unknown), say
                // so instead of showing a stuck-looking
                // 0% - the elapsed clock below is moving.
                let pct_text = if self.paused {
                    format!("{}%  (Paused)", pct)
                } else if !self.simulated && self.progress <= 0.001 && self.elapsed > 2.0 {
                    "Working... (no percentage yet)".to_string()
                } else {
                    format!("{}%", pct)
                };
                child.label(
                    egui::RichText::new(pct_text)
                    .size(11.5)
                    .color(pal.text),
                );
                child.add_space(2.0);
                let (elapsed_s, remaining_s) = if self.progress > 0.001 {
                    let total = self.elapsed / self.progress.max(0.001);
                    (self.elapsed, (total - self.elapsed).max(0.0))
                } else {
                    (self.elapsed, 0.0)
                };
                child.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("Elapsed: {}", fmt_time(elapsed_s))).size(11.0).color(pal.muted));
                    ui.add_space(18.0);
                    ui.label(egui::RichText::new(if self.progress > 0.001 {
                        format!("Remaining: {}", fmt_time(remaining_s))
                    } else {
                        "Remaining: --".to_string()
                    }).size(11.0).color(pal.muted));
                    ui.add_space(18.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Output: {}",
                            file_name(&job.output)
                        ))
                        .size(11.0)
                        .color(pal.muted),
                    );
                });
                if !self.encode_note.is_empty() {
                    child.add_space(2.0);
                    child.label(
                        egui::RichText::new(self.encode_note.clone())
                            .size(10.5)
                            .color(pal.muted),
                    );
                }
                if !self.ffmpeg_available || self.simulated {
                    child.add_space(2.0);
                    child.label(
                        egui::RichText::new("Preview mode: install ffmpeg to convert files for real.")
                            .size(10.5)
                            .color(pal.muted),
                    );
                    if !self.ffmpeg_available {
                        child.horizontal(|ui| {
                            if small_button(ui, "Install FFmpeg...", "Open the FFmpeg installer (Help menu)", &pal).clicked() {
                                self.ffmpeg_install_open = true;
                                self.ffmpeg_install_status.clear();
                            }
                        });
                    }
                }
                child.add_space(8.0);
                child.horizontal(|ui| {
                    if small_button(ui, if self.paused { "Resume" } else { "Pause" }, "Pause or resume encoding", &pal).clicked() {
                        self.toggle_pause();
                    }
                    if small_button(ui, "Stop", "Stop encoding this job", &pal).clicked() {
                        self.stop_encoding();
                    }
                });
            }
            });
        } else {
            // pill in the upper-middle of the panel, like the original
            let center = egui::pos2(
                content.center().x,
                (content.min.y + content.height() * 0.17).max(content.min.y + 12.0),
            );
            let pill = pill_text(ui, center, self.t("Not currently encoding."), content.width(), &pal);
            // Under the pill, whether this PC can encode
            // on its graphics card right now.
            let gpu_line = self.gpu_status_line();
            let galley = centred_text(ui, &gpu_line, content.width() - 8.0, 11.0, pal.muted);
            ui.painter().galley(egui::pos2(center.x, pill.max.y + 7.0), galley, pal.muted);
        }
    }

    /// The larger preview window.
    pub(crate) fn show_preview_window(&mut self, ctx: &egui::Context, pal: Palette) {
        if self.preview.window_open {
            let mut open = true;
            let encoding = self.current.is_some();
            let title_file = self
                .current
                .and_then(|i| self.jobs.get(i))
                .map(|j| file_name(&j.source))
                .unwrap_or_default();
            egui::Window::new("Encoding Preview")
                .open(&mut open)
                .resizable(true)
                .default_size([680.0, 420.0])
                .min_width(320.0)
                .show(ctx, |ui| {
                    if encoding {
                        ui.label(egui::RichText::new(title_file).strong().color(pal.text));
                        let w = ui.available_width().max(200.0);
                        let h = (ui.available_height() - 24.0).max(90.0).min(w * 9.0 / 16.0);
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                        draw_encode_preview(ui.painter(), rect, &self.preview, self.progress, self.simulated, &pal);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}   -   encoded {}%",
                                preview_caption(&self.preview, self.progress),
                                (self.progress * 100.0) as u32
                            ))
                            .size(11.0)
                            .color(pal.muted),
                        );
                    } else {
                        ui.label(egui::RichText::new("Not currently encoding.").color(pal.muted));
                    }
                });
            if !open {
                self.preview.window_open = false;
            }
        }
    }

    fn draw_presets(&mut self, ui: &mut egui::Ui, content: Rect, pal: Palette) {
        let mut bar = ui.child_ui(content, egui::Layout::top_down(egui::Align::LEFT));
        self.preset_toolbar(&mut bar, content.width(), pal);

        let pw = content.width();
        // Where the columns start. A narrow panel drops the last ones so
        // the names stay readable.
        let hidden = 9.0;
        let (col_format, col_size, col_rate, col_bitrate) = if pw >= 420.0 {
            (0.50, 0.675, 0.80, 0.915)
        } else if pw >= 300.0 {
            (0.54, 0.78, hidden, hidden)
        } else {
            (0.68, hidden, hidden, hidden)
        };
        let header_rect = Rect::from_min_size(content.min + Vec2::new(0.0, 24.0), Vec2::new(pw, 19.0));
        let heads: Vec<(&str, f32)> = [
            (self.t("Preset Name"), 0.01),
            (self.t("Format"), col_format),
            (self.t("Frame Size"), col_size),
            (self.t("Frame Rate"), col_rate),
        ]
        .into_iter()
        .filter(|(_, at)| *at < 1.0)
        .collect();
        table_header(ui, header_rect, &heads, &pal);
        // sort arrow over the header (decorative, like original)
        {
            let c = egui::pos2(header_rect.min.x + pw * (col_format - 0.025), header_rect.center().y);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(c.x - 4.0, c.y + 2.5),
                    egui::pos2(c.x + 4.0, c.y + 2.5),
                    egui::pos2(c.x, c.y - 2.5),
                ],
                pal.muted,
                Stroke::NONE,
            ));
        }

        let rows_rect = Rect::from_min_max(
            egui::pos2(content.min.x, header_rect.max.y + 1.0),
            egui::pos2(content.max.x, content.max.y - 2.0),
        );
        let mut rows_ui = ui.child_ui(rows_rect, egui::Layout::top_down(egui::Align::LEFT));
        let searching = !self.preset_search.trim().is_empty();
        let query = self.preset_search.trim().to_lowercase();
        let rows_snapshot = self.preset_rows.clone();
        let mut toggle_idx: Option<usize> = None;
        let mut select_idx: Option<usize> = None;
        let mut apply_idx: Option<usize> = None;
        let mut skip_below: Option<u8> = None;
        egui::ScrollArea::vertical()
            .id_source("preset_scroll")
            .auto_shrink([false, false])
            .show(&mut rows_ui, |ui| {
                for (idx, row) in rows_snapshot.iter().enumerate() {
                    if searching {
                        if row.kind == RowKind::Group
                            || !row.name.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                    } else if let Some(depth) = skip_below {
                        if row.level > depth {
                            continue;
                        } else {
                            skip_below = None;
                        }
                    }
                    let row_h = 20.5;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(pw, row_h), Sense::click());
                    let painter = ui.painter().clone();
                    let selected = Some(idx) == self.selected_preset;
                    if selected {
                        painter.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(pw, row_h)),
                            0.0,
                            pal.selected_bg,
                        );
                    }
                    // row separator
                    painter.line_segment(
                        [egui::pos2(rect.min.x, rect.max.y - 0.5), egui::pos2(rect.max.x, rect.max.y - 0.5)],
                        Stroke::new(1.0, pal.faint_line),
                    );
                    let indent = 6.0 + row.level as f32 * 16.0;
                    let mid_y = rect.min.y + row_h / 2.0;
                    if row.kind == RowKind::Group {
                        draw_disclosure(
                            &painter,
                            egui::pos2(rect.min.x + indent + 5.0, mid_y),
                            row.expanded,
                            pal.muted,
                        );
                    }
                    let label_color = if row.kind == RowKind::Group && row.level == 0 {
                        pal.text
                    } else if row.kind == RowKind::Preset || row.kind == RowKind::Leaf {
                        pal.text
                    } else {
                        pal.text
                    };
                    // small category chip for first-level groups (like the original's icons)
                    let label_x = if row.kind == RowKind::Group && row.level >= 1 {
                        let chip = Rect::from_center_size(
                            egui::pos2(rect.min.x + indent + 17.0, mid_y),
                            Vec2::new(11.0, 11.0),
                        );
                        // Small coloured category chip, like
                        // the little group icons in the
                        // person's blue picture.
                        let chip_color = match row.name.as_str() {
                            "Audio Only" => Color32::from_rgb(0x8a, 0xa5, 0xb8),
                            "Dolby Atmos" => Color32::from_rgb(0xe8, 0xb9, 0x3c),
                            "Broadcast" => Color32::from_rgb(0xc1, 0x9a, 0x5b),
                            "Camera" => Color32::from_rgb(0x7f, 0xb0, 0x69),
                            "MTS & AVCHD" => Color32::from_rgb(0x8a, 0x9b, 0xa8),
                            "Devices" => Color32::from_rgb(0xa7, 0x8b, 0xba),
                            "DVD & Blu-ray" => Color32::from_rgb(0xd9, 0x7b, 0x5f),
                            "Image Sequence" => Color32::from_rgb(0x7f, 0xb3, 0xd5),
                            "Web Video" => Color32::from_rgb(0x3e, 0xc6, 0xa7),
                            "Flash" => Color32::from_rgb(0xd6, 0x5f, 0x5f),
                            _ => Color32::from_rgb(0x9a, 0xa3, 0xab),
                        };
                        painter.rect_filled(chip, 2.0, chip_color);
                        rect.min.x + indent + 33.0
                    } else {
                        rect.min.x + indent + 14.0
                    };
                    let has_format = row.kind == RowKind::Preset && !row.format.is_empty();
                    let name_end = rect.min.x + if has_format { pw * col_format } else { pw };
                    text_in(
                        &painter,
                        egui::pos2(label_x, mid_y),
                        name_end - label_x - 4.0,
                        &i18n::translate_name(&self.gui_lang, &row.name),
                        11.0,
                        label_color,
                    );
                    let columns = [
                        (col_format, if has_format { row.format.as_str() } else { "" }),
                        (col_size, row.frame_size.as_str()),
                        (col_rate, row.frame_rate.as_str()),
                        (col_bitrate, row.bitrate.as_str()),
                    ];
                    for (i, (at, text)) in columns.iter().enumerate() {
                        if *at < 1.0 && !text.is_empty() {
                            let end = columns.get(i + 1).map_or(1.0, |c| c.0).min(1.0);
                            let x = rect.min.x + pw * at + 4.0;
                            text_in(&painter, egui::pos2(x, mid_y), rect.min.x + pw * end - x - 2.0, text, 11.0, pal.muted);
                        }
                    }
                    if resp.clicked() {
                        if row.kind == RowKind::Group {
                            toggle_idx = Some(idx);
                        } else {
                            select_idx = Some(idx);
                        }
                    }
                    if resp.double_clicked() && row.kind != RowKind::Group {
                        select_idx = Some(idx);
                        apply_idx = Some(idx);
                    }
                    if row.kind == RowKind::Group && !row.expanded && !searching {
                        skip_below = Some(row.level);
                    }
                }
                if searching && self.selected_preset.is_none() {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("No presets match your search.").size(11.0).color(pal.muted));
                }
            });
        if let Some(idx) = toggle_idx {
            if !searching {
                self.preset_rows[idx].expanded = !self.preset_rows[idx].expanded;
            }
            self.selected_preset = Some(idx);
        }
        if let Some(idx) = select_idx {
            self.selected_preset = Some(idx);
        }
        if let Some(idx) = apply_idx {
            self.apply_preset_to_selected_job(idx);
        }
        let _ = skip_below;
    }

    /// The Preset Browser's toolbar; see `queue_toolbar`.
    fn preset_toolbar(&mut self, ui: &mut egui::Ui, width: f32, pal: Palette) {
        #[derive(Clone, Copy, PartialEq)]
        enum Tool {
            Add,
            Remove,
            Duplicate,
            Import,
            Find,
            Apply,
        }
        let row = self.selected_preset.and_then(|i| self.preset_rows.get(i));
        let can_remove = row.is_some_and(|r| r.user_owned);
        let can_apply = row.is_some_and(|r| !r.format.is_empty()) && self.selected_job.is_some();
        let tools: [(Tool, &str, &str, bool, u8); 6] = [
            (Tool::Add, "+", "Add Custom Preset", true, 1),
            (Tool::Remove, "−", "Remove Preset", can_remove, 3),
            (Tool::Duplicate, self.t("Duplicate"), "Duplicate the selected preset", row.is_some(), 4),
            (Tool::Import, self.t("Import"), "Import Preset", true, 5),
            (Tool::Find, self.t("Search presets"), "", true, 0),
            (Tool::Apply, self.t("Apply Preset"), "Use this preset for the selected queue item", can_apply, 2),
        ];
        const FIND_MIN: f32 = 112.0;
        const FIND_MAX: f32 = 268.0;
        let widths: Vec<f32> = tools
            .iter()
            .map(|(t, label, ..)| match t {
                Tool::Find => FIND_MIN + TOOL_GAP,
                Tool::Apply => button_width(ui, label, 11.0),
                _ => button_width(ui, label, 12.0),
            })
            .collect();
        let ranks: Vec<u8> = tools.iter().map(|t| t.4).collect();
        let plan = plan_toolbar(&widths, &ranks, width, button_width(ui, "»", 12.0));
        let grow = plan.spare.min(FIND_MAX - FIND_MIN);
        let gap = plan.spare - grow;
        let mut run: Option<Tool> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(TOOL_GAP, 1.0);
            for (i, (tool, label, hint, enabled, _)) in tools.iter().enumerate() {
                if *tool == Tool::Find {
                    // The search box and Apply sit at the right.
                    if plan.overflow {
                        ui.menu_button(egui::RichText::new("»").size(12.0).color(pal.text), |ui| {
                            for (j, (tool, label, hint, enabled, _)) in tools.iter().enumerate() {
                                let name = if *tool == Tool::Remove { *hint } else { *label };
                                if !plan.shown[j] && ui.add_enabled(*enabled, egui::Button::new(name)).clicked() {
                                    run = Some(*tool);
                                    ui.close_menu();
                                }
                            }
                        })
                        .response
                        .on_hover_text("More");
                    }
                    ui.add_space(gap.max(0.0));
                }
                if !plan.shown[i] {
                    continue;
                }
                match tool {
                    Tool::Find => {
                        ui.visuals_mut().extreme_bg_color = pal.panel_bright;
                        // 8 = the text box's own inner margins.
                        ui.add(
                            egui::TextEdit::singleline(&mut self.preset_search)
                                .desired_width(FIND_MIN + grow - 8.0)
                                .hint_text(*label),
                        )
                        .on_hover_text(*label);
                    }
                    Tool::Apply => {
                        let colour = if *enabled { pal.text } else { pal.muted };
                        let b = egui::Button::new(egui::RichText::new(*label).size(11.0).color(colour))
                            .fill(pal.button_bg)
                            .stroke(Stroke::new(1.0, pal.border));
                        if ui.add_enabled(*enabled, b).on_hover_text(*hint).clicked() {
                            run = Some(*tool);
                        }
                    }
                    _ => {
                        if toolbar_button(ui, label, hint, *enabled, &pal).clicked() {
                            run = Some(*tool);
                        }
                    }
                }
            }
            audit_fits(ui, width);
        });
        match run {
            Some(Tool::Add | Tool::Duplicate) => self.add_custom_preset(),
            Some(Tool::Remove) => self.remove_selected_preset(),
            Some(Tool::Apply) => {
                if let Some(p) = self.selected_preset {
                    self.apply_preset_to_selected_job(p);
                }
            }
            // No file picker yet: kept as a visible affordance.
            Some(Tool::Import | Tool::Find) | None => {}
        }
    }

    fn draw_watch(&mut self, ui: &mut egui::Ui, content: Rect, pal: Palette) {
        let mut child = ui.child_ui(content, egui::Layout::top_down(egui::Align::LEFT));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(2.0, 1.0);
            if toolbar_button(ui, "+", "Add Folder", true, &pal).clicked() {
                self.wf_path.clear();
                self.wf_output.clear();
                self.wf_error.clear();
                self.wf_format = "H.264 (Legacy)".into();
                self.wf_preset = "Custom".into();
                self.add_folder_open = true;
            }
            if toolbar_button(ui, "···", "Add Folder (menu)", true, &pal).clicked() {
                self.add_folder_open = true;
            }
            if toolbar_button(ui, "−", "Remove Watch Folder", self.selected_watch.is_some(), &pal).clicked() {
                if let Some(i) = self.selected_watch.take() {
                    if i < self.watch_folders.len() {
                        self.watch_folders.remove(i);
                    }
                    self.selected_watch = None;
                }
            }
        });

        let ww = content.width();
        let header_rect = Rect::from_min_size(content.min + Vec2::new(0.0, 24.0), Vec2::new(ww, 19.0));
        table_header(ui, header_rect, &[(self.t("Format"), 0.005), (self.t("Preset"), 0.185), (self.t("Output Folder"), 0.55)], &pal);

        let rows_rect = Rect::from_min_max(
            egui::pos2(content.min.x, header_rect.max.y + 1.0),
            egui::pos2(content.max.x, content.max.y - 2.0),
        );
        if self.watch_folders.is_empty() {
            // A little below the table heading; closer in a short panel.
            let pill_dy = if rows_rect.height() >= 60.0 { 34.0 } else { 14.0 };
            let center = egui::pos2(rows_rect.center().x, rows_rect.min.y + pill_dy);
            let pill_rect = pill_text(
                ui,
                center,
                self.t("To add a Watch Folder, drag a folder here or click the Add Folder button."),
                rows_rect.width(),
                &pal,
            );
            // make the pill clickable
            if ui
                .interact(pill_rect, ui.id().with("watch_pill"), Sense::click())
                .clicked()
            {
                self.wf_path.clear();
                self.wf_output.clear();
                self.wf_error.clear();
                self.add_folder_open = true;
            }
        } else {
            let mut rows_ui = ui.child_ui(rows_rect, egui::Layout::top_down(egui::Align::LEFT));
            let folders = self.watch_folders.clone();
            let mut clicked: Option<usize> = None;
            egui::ScrollArea::vertical()
                .id_source("watch_scroll")
                .auto_shrink([false, false])
                .show(&mut rows_ui, |ui| {
                    for (i, wf) in folders.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ww, 19.0), Sense::click());
                        let painter = ui.painter().clone();
                        if Some(i) == self.selected_watch {
                            painter.rect_filled(rect, 0.0, pal.selected_bg);
                        }
                        let mid_y = rect.center().y;
                        text_in(&painter, egui::pos2(rect.min.x + 8.0, mid_y), ww * 0.185 - 10.0, &wf.format, 11.0, pal.text);
                        text_in(&painter, egui::pos2(rect.min.x + ww * 0.185 + 4.0, mid_y), ww * 0.365 - 6.0, &wf.preset, 11.0, pal.text);
                        text_in(&painter, egui::pos2(rect.min.x + ww * 0.55 + 4.0, mid_y), ww * 0.45 - 8.0, &wf.output_folder, 11.0, pal.link);
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                        if resp.double_clicked() {
                            clicked = Some(i);
                            self.selected_watch = Some(i);
                            self.add_folder_open = true;
                        }
                    }
                });
            if let Some(i) = clicked {
                self.selected_watch = Some(i);
            }
        }
    }

    fn draw_path_mapping(&mut self, ui: &mut egui::Ui, content: Rect, pal: Palette) {
        let rules_snapshot = self.path_mappings.clone();
        let mut toggle_rule: Option<(usize, bool)> = None;
        let mut remove_rule: Option<usize> = None;
        let mut add_rule_clicked = false;
        let mut outer = ui.child_ui(content, egui::Layout::top_down(egui::Align::LEFT));
        egui::ScrollArea::vertical().id_source("path_scroll").auto_shrink([false, false]).show(&mut outer, |child| {
        if rules_snapshot.is_empty() {
            child.label(
                egui::RichText::new("No rules yet. Add one below: files and outputs starting with From go to To instead.")
                    .size(10.5)
                    .color(pal.muted),
            );
        }
        for (i, rule) in rules_snapshot.iter().enumerate() {
            child.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 1.0);
                let mut enabled = rule.enabled;
                if ui.checkbox(&mut enabled, "").changed() {
                    toggle_rule = Some((i, enabled));
                }
                let col = if enabled { pal.link } else { pal.muted };
                ui.label(egui::RichText::new(&rule.from).size(11.0).color(col));
                ui.label(egui::RichText::new("->").size(11.0).color(pal.muted));
                ui.label(egui::RichText::new(&rule.to).size(11.0).color(col));
                ui.label(egui::RichText::new(&rule.scope).size(10.0).color(pal.muted));
                if ui.small_button("x").on_hover_text("Remove this path mapping").clicked() {
                    remove_rule = Some(i);
                }
                audit_fits(ui, content.width());
            });
        }
        // The two folder boxes share the line with the choice and Add
        // button when there is room, and have their own line when not.
        let one_line = content.width() >= 460.0;
        let folder_w = if one_line {
            ((content.width() - 270.0) * 0.5 - 8.0).clamp(80.0, 220.0)
        } else {
            ((content.width() - 30.0) * 0.5 - 8.0).max(60.0)
        };
        let scope = &mut self.path_scope_input;
        let mut choose = |ui: &mut egui::Ui| {
            // Wide enough that the arrow sits at the right edge, clear of
            // the words.
            egui::ComboBox::from_id_source("path_scope")
                .selected_text(scope.clone())
                .width(165.0f32.min(content.width() - 60.0))
                .show_ui(ui, |ui| {
                    for s in PATH_SCOPES {
                        ui.selectable_value(scope, s.to_string(), s);
                    }
                });
            if ui.small_button("Add").on_hover_text("Add this path mapping").clicked() {
                add_rule_clicked = true;
            }
        };
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.path_from_input)
                    .desired_width(folder_w)
                    .hint_text("From folder (old path)"),
            );
            ui.label(egui::RichText::new("->").size(11.0).color(pal.muted));
            ui.add(
                egui::TextEdit::singleline(&mut self.path_to_input)
                    .desired_width(folder_w)
                    .hint_text("To folder (new path)"),
            );
            if one_line {
                choose(ui);
            }
            audit_fits(ui, content.width());
        });
        if !one_line {
            child.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
                choose(ui);
                audit_fits(ui, content.width());
            });
        }
        if !self.path_error.is_empty() {
            child.label(
                egui::RichText::new(&self.path_error)
                    .size(10.5)
                    .color(if pal.dark { Color32::from_rgb(0xff, 0x9a, 0x8a) } else { Color32::from_rgb(0xa6, 0x2a, 0x2a) }),
            );
        } else {
            child.label(
                egui::RichText::new("Longest matching folder wins. Example: D:\\bbctomb -> D:\\Videos relinks moved files.")
                    .size(10.0)
                    .color(pal.muted),
            );
        }
        });
        if let Some((i, en)) = toggle_rule {
            if let Some(r) = self.path_mappings.get_mut(i) {
                r.enabled = en;
            }
        }
        if let Some(i) = remove_rule {
            if i < self.path_mappings.len() {
                self.path_mappings.remove(i);
            }
        }
        if add_rule_clicked {
            let from = self.path_from_input.trim().to_string();
            let to = self.path_to_input.trim().to_string();
            if from.is_empty() || to.is_empty() {
                self.path_error = "Type a From folder and a To folder first.".into();
            } else if from.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(
                to.trim_end_matches(['\\', '/']),
            ) {
                self.path_error = "From and To are the same folder — nothing would change.".into();
            } else {
                self.path_mappings.push(PathMapping {
                    from,
                    to,
                    scope: self.path_scope_input.clone(),
                    enabled: true,
                });
                self.path_from_input.clear();
                self.path_to_input.clear();
                self.path_error.clear();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueTool {
    Add,
    AddMenu,
    Remove,
    Duplicate,
    Browse,
    Search,
    Muxer,
    BluRay,
    Filter,
    Gpu,
    Auto,
    Stop,
    Start,
}

/// Space between toolbar items.
const TOOL_GAP: f32 = 2.0;
/// The queue filter box is between these widths.
const FILTER_MIN: f32 = 72.0;
const FILTER_MAX: f32 = 132.0;

fn text_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE)
        .size()
        .x
}

/// What a toolbar button takes up, with the gap after it.
fn button_width(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    (text_width(ui, text, size) + 2.0 * ui.spacing().button_padding.x).ceil() + TOOL_GAP
}

fn checkbox_width(ui: &egui::Ui, text: &str) -> f32 {
    (text_width(ui, text, 11.0) + ui.spacing().icon_width + ui.spacing().icon_spacing).ceil() + TOOL_GAP
}

#[derive(Debug, PartialEq)]
struct ToolbarPlan {
    shown: Vec<bool>,
    /// Something had to move into the "»" menu.
    overflow: bool,
    /// Room left over.
    spare: f32,
}

/// Which toolbar items fit in `width`. The most important (lowest rank) are
/// kept; the rest go into a menu that itself needs `menu_width`.
fn plan_toolbar(widths: &[f32], ranks: &[u8], width: f32, menu_width: f32) -> ToolbarPlan {
    let total: f32 = widths.iter().sum();
    if total <= width {
        return ToolbarPlan { shown: vec![true; widths.len()], overflow: false, spare: width - total };
    }
    let mut order: Vec<usize> = (0..widths.len()).collect();
    order.sort_by_key(|i| ranks[*i]);
    let mut left = width - menu_width;
    let mut shown = vec![false; widths.len()];
    for i in order {
        if widths[i] > left {
            break;
        }
        left -= widths[i];
        shown[i] = true;
    }
    ToolbarPlan { shown, overflow: true, spare: left.max(0.0) }
}

#[cfg(test)]
thread_local! {
    /// Toolbars found wider than their panel (checked by the tests).
    pub(crate) static TOO_WIDE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tests: note any toolbar that came out wider than it was allowed.
fn audit_fits(ui: &egui::Ui, width: f32) {
    let used = ui.min_rect().width();
    #[cfg(test)]
    if used > width + 0.5 {
        TOO_WIDE.with(|t| t.borrow_mut().push(format!("{used} in {width}")));
    }
    let _ = (used, width);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock::{Dock, Panel, Side, Target};

    fn new_app() -> App {
        App::new(None, false, false, false, false, false, false, false, false, false, false)
    }

    #[test]
    fn toolbars_keep_the_important_tools_and_always_fit() {
        let widths = [20.0, 60.0, 40.0, 30.0];
        let ranks = [0, 3, 2, 1];
        let all = plan_toolbar(&widths, &ranks, 150.0, 18.0);
        assert_eq!(all, ToolbarPlan { shown: vec![true; 4], overflow: false, spare: 0.0 });
        let some = plan_toolbar(&widths, &ranks, 120.0, 18.0);
        assert_eq!(some, ToolbarPlan { shown: vec![true, false, true, true], overflow: true, spare: 12.0 });
        for w in 0..200 {
            let p = plan_toolbar(&widths, &ranks, w as f32, 18.0);
            let used: f32 = widths.iter().zip(&p.shown).filter(|(_, s)| **s).map(|(w, _)| w).sum();
            assert!(used + if p.overflow && w > 18 { 18.0 } else { 0.0 } <= w as f32 + 0.01 || used == 0.0);
        }
    }

    #[test]
    fn a_new_arrangement_is_saved_and_read_back() {
        let mut app = new_app();
        let ctx = egui::Context::default();
        let saved = || load_setting(LAYOUT_FILE).and_then(|s| Dock::from_json(&s));
        app.dock.dock(vec![Panel::Presets], Target::Edge(Side::Left));
        app.dock.close(Panel::Watch);
        let _ = ctx.run(Default::default(), |ctx| app.show_workspace(ctx, dark_palette()));
        let back = saved().expect("layout.json");
        assert!(back.is_open(Panel::Presets) && !back.is_open(Panel::Watch));
        assert_eq!(back.to_json(), app.dock.to_json());
    }

    /// Draw the real window, headless, in many arrangements, at many window
    /// sizes and zoom levels: every toolbar must fit inside its panel.
    #[test]
    fn every_toolbar_fits_at_every_size_and_zoom() {
        let mut app = new_app();
        app.splash_done = true;
        app.jobs = vec![];
        for i in 0..3 {
            app.add_job(format!(r"D:\Videos\A rather long file name number {i} for the queue.mp4"), "H.264 (Legacy)".into(), "Match Source - High bitrate".into());
        }
        app.selected_job = Some(0);
        app.selected_preset = Some(4);
        app.path_mappings.push(PathMapping { from: r"D:Old placewith a rather long folder name".into(), to: r"E:FilmsNew".into(), scope: "Source and output".into(), enabled: true });
        let mut arrangements: Vec<Dock> = Vec::new();
        arrangements.push(Dock::default());
        // Path Mapping open too.
        let mut d = Dock::default();
        d.open(Panel::PathMap);
        arrangements.push(d);
        // Everything in one tall narrow column on the left.
        let mut d = Dock::default();
        d.open(Panel::PathMap);
        for p in [Panel::Queue, Panel::Presets, Panel::Watch, Panel::PathMap, Panel::Encoding] {
            d.dock(vec![p], Target::Edge(Side::Bottom));
        }
        arrangements.push(d);
        // Five narrow columns.
        let mut d = Dock::default();
        d.open(Panel::PathMap);
        for p in Panel::ALL {
            d.dock(vec![p], Target::Edge(Side::Left));
        }
        arrangements.push(d);
        // One tab group, then each panel in front in turn.
        for front in Panel::ALL {
            let mut d = Dock::default();
            for p in Panel::ALL {
                d.dock(vec![p], Target::Tab(if p == Panel::Queue { Panel::Encoding } else { Panel::Queue }, 9));
            }
            d.open(front);
            arrangements.push(d);
        }
        let ctx = egui::Context::default();
        TOO_WIDE.with(|t| t.borrow_mut().clear());
        let mut drawn = 0;
        // (Not saved: another test checks the saved file.)
        app.screenshot_path = Some(PathBuf::new());
        for d in &arrangements {
            for (w, h) in [(640.0, 420.0), (900.0, 600.0), (1280.0, 720.0), (1510.0, 799.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
                for zoom in [0.75, 1.0, 1.06, 1.25, 1.5, 2.0] {
                    for lang in ["en", "es", "ja"] {
                        app.gui_lang = lang.into();
                        app.dock = d.clone();
                        app.ui_scale = zoom;
                        // As eframe does it: the screen is measured in points.
                        let input = egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(w, h) / zoom)),
                            ..Default::default()
                        };
                        let pal = dark_palette();
                        let _ = ctx.run(input, |ctx| app.show_workspace(ctx, pal));
                        drawn += 1;
                    }
                }
            }
        }
        let wide = TOO_WIDE.with(|t| t.borrow().clone());
        assert!(wide.is_empty(), "{} toolbars too wide, e.g. {:?}", wide.len(), &wide[..wide.len().min(8)]);
        assert!(drawn > 900);
    }
}
