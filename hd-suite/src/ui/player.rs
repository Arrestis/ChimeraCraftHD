//! The StreamPlayer window.
use super::theme::*;
use super::Dialogs;
use crate::external;
use crate::formats;
use crate::player::{DownmixMonitor, LegacyMonitor, Mode, Player, Video};
use crate::settings::Downmix;
use eframe::egui::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Attr { Primary, Secondary, Video }

const AUDIO: [&str; 10] = ["dtshd", "cpt", "wav", "dts", "thd", "truehd", "eac3", "ec3", "ac3", "mka"];

pub struct PlayerUi {
    pub p: Option<Player>, lists: [Vec<PathBuf>; 3], picked: [Option<usize>; 3], attr: Attr,
    video: Option<Video>, tex: Option<(u64, TextureHandle)>, settings: bool, metadata: bool, last: Mode, note: String,
}
impl Default for PlayerUi {
    fn default() -> Self {
        PlayerUi { p: None, lists: Default::default(), picked: [None; 3], attr: Attr::Primary, video: None, tex: None, settings: false, metadata: false, last: Mode::Stop, note: String::new() }
    }
}

impl PlayerUi {
    pub fn add(&mut self, kind: usize, path: &Path) {
        self.lists[kind].push(path.to_path_buf());
        self.activate(kind, self.lists[kind].len() - 1);
    }
    pub fn stop(&mut self) {
        if let Some(p) = &self.p { if p.shared.lock().unwrap().mode != Mode::Stop { p.set(Mode::Stop); } }
        if let Some(v) = &self.video { v.stop(); }
        self.last = Mode::Stop;
    }
    fn activate(&mut self, kind: usize, i: usize) {
        self.picked[kind] = Some(i);
        let path = self.lists[kind][i].clone();
        match kind {
            2 => {
                self.note = if external::ffmpeg() { String::new() } else { "Showing video needs FFmpeg, which isn't installed".into() };
                self.video = Some(Video::new(path));
                self.tex = None;
                self.attr = Attr::Video;
            }
            k => {
                self.p.get_or_insert_with(Player::new).load(path, k == 1);
                self.attr = if k == 1 { Attr::Secondary } else { Attr::Primary };
            }
        }
    }
    pub fn show(&mut self, ctx: &Context, d: &mut Dialogs) {
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(p) = f.path {
                let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                self.add(if AUDIO.contains(&e.as_str()) { 0 } else { 2 }, &p);
            }
        }
        self.p.get_or_insert_with(Player::new);
        let shared = self.p.as_ref().unwrap().shared.clone();
        let mode = shared.lock().unwrap().mode;
        if mode != self.last {
            if let Some(v) = &self.video { if mode == Mode::Play { if let Err(e) = v.start(shared.clone()) { self.note = e; } } else { v.stop(); } }
            self.last = mode;
        }
        if mode != Mode::Stop || shared.lock().unwrap().loading { ctx.request_repaint_after(Duration::from_millis(30)); }

        SidePanel::right("playlist").default_width(310.0).frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| self.playlist(ui));
        CentralPanel::default().frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.columns(2, |c| {
                let ui = &mut c[0];
                panel(ui, "", |ui| self.transport(ui));
                panel(ui, "", |ui| self.monitors(ui));
                if !self.note.is_empty() { ui.label(RichText::new(&self.note).color(red())); }
                self.picture(ui);
                let ui = &mut c[1];
                panel(ui, "", |ui| {
                    let s = shared.lock().unwrap();
                    let levels = s.levels.clone();
                    let lay = s.primary.as_ref().map(|t| t.meta.layout);
                    drop(s);
                    meters(ui, &levels);
                    ui.add_space(8.0);
                    let names: Vec<&str> = levels.iter().map(|l| l.0).collect();
                    let w = ui.available_width();
                    let matrix = lay.is_some_and(formats::is_matrix) && names.len() > 2;
                    speakers(ui, vec2(w, (w * 0.8).min(280.0)), &names, matrix, &|n| levels.iter().find(|l| l.0 == n).map(|l| l.1));
                });
            });
        }));
        self.dialogs(ctx, d);
    }

    fn transport(&mut self, ui: &mut Ui) {
        let p = self.p.as_ref().unwrap();
        let s = p.shared.lock().unwrap();
        let (pos, mode, status, loading) = (s.pos, s.mode, s.status.clone(), s.loading);
        let m = s.primary.as_ref().map(|t| t.meta.clone());
        let kind = s.primary.as_ref().map(|t| t.kind.clone()).unwrap_or_default();
        drop(s);
        let time = m.as_ref().map_or("--:--:--:--".into(), |m| m.tc(m.start + pos));
        ui.horizontal(|ui| {
            Frame::none().fill(well()).rounding(6.0).inner_margin(10.0).show(ui, |ui| { ui.label(RichText::new(time).monospace().size(32.0).color(green())); });
            Frame::none().fill(well()).rounding(6.0).inner_margin(10.0).show(ui, |ui| ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                let (a, b) = m.as_ref().map_or(("No stream loaded".to_string(), String::new()), |m| (kind.clone(),
                    format!("{:.1} kHz   {}-bit   {} kbps", m.fs as f64 / 1000.0, m.bits, m.kbps)));
                ui.label(RichText::new(a).color(green()).size(12.0));
                ui.label(RichText::new(if loading || b.is_empty() { status.clone() } else { b }).color(green()).size(12.0));
            }));
        });
        if !loading && m.is_none() && !status.is_empty() { ui.label(RichText::new(&status).color(red())); }
        // The position bar works while stopped.
        let end = m.as_ref().map_or(1, |m| m.samples.max(1) as i64);
        let mut v = pos as f64 / end as f64;
        ui.spacing_mut().slider_width = ui.available_width() - 10.0;
        let on = mode == Mode::Stop && m.is_some();
        if ui.add_enabled(on, Slider::new(&mut v, 0.0..=1.0).show_value(false)).changed() { p.seek((v * end as f64) as i64); }
        ui.horizontal(|ui| {
            let dir = on;
            for (icon, tip, act, ok) in [("bof", "Beginning of file", 0, on), ("rew", "Rewind", 1, dir), ("stop", "Stop", 2, m.is_some()), ("play", "Play", 3, dir), ("fwd", "Fast forward", 4, dir), ("eof", "End of file", 5, on)] {
                let lit = matches!((act, mode), (1, Mode::Rewind) | (2, Mode::Stop) | (3, Mode::Play) | (4, Mode::Forward));
                let (r, resp) = ui.allocate_exact_size(vec2(56.0, 36.0), if ok { Sense::click() } else { Sense::hover() });
                icon_button(ui, r, icon, ok || lit, lit);
                if resp.on_hover_text(tip).clicked() {
                    match act { 0 => p.seek(0), 1 => p.set(Mode::Rewind), 2 => p.set(Mode::Stop), 3 => p.set(Mode::Play), 4 => p.set(Mode::Forward), _ => p.seek(end) }
                }
            }
        });
        if ui.input(|i| i.key_pressed(Key::Space)) && ui.ctx().memory(|x| x.focused().is_none()) { p.set(if mode == Mode::Stop { Mode::Play } else { Mode::Stop }); }
    }

    fn monitors(&mut self, ui: &mut Ui) {
        let p = self.p.as_ref().unwrap();
        let mut s = p.shared.lock().unwrap();
        let (layout, stype, fs, n) = s.primary.as_ref().map_or((0, 0, 0, 0), |t| (t.meta.layout, t.meta.stype, t.meta.fs, t.names.len()));
        let mut m = s.monitor.clone();
        inner(ui, "Downmix Monitor", |ui| ui.horizontal(|ui| for (v, t, ok) in [(DownmixMonitor::Off, "Off", true), (DownmixMonitor::To51, "to 5.1", n > 6 || formats::is_discrete6(layout)), (DownmixMonitor::To20, "to 2.0", n > 2)] {
            ui.add_enabled_ui(ok, |ui| ui.radio_value(&mut m.downmix, v, RichText::new(t).color(inner_ink())));
        }));
        let full = n > 0 && stype > formats::EXPRESS;
        inner(ui, "Legacy Monitor", |ui| ui.horizontal(|ui| for (v, t, ok) in [(LegacyMonitor::Off, "Off", true), (LegacyMonitor::Core, "DTS Core", full), (LegacyMonitor::Es, "DTS ES", full && (20..=23).contains(&layout)), (LegacyMonitor::X9624, "DTS 96/24", full && fs == 96000)] {
            ui.add_enabled_ui(ok, |ui| ui.radio_value(&mut m.legacy, v, RichText::new(t).color(inner_ink())));
        }));
        inner(ui, "Listening Setup", |ui| {
            let ok = formats::is_7x(layout) && layout != 24;
            let t = if ok { formats::layout(m.listen.unwrap_or(layout)).label } else { "Available for 7.1 streams" };
            combo(ui, "listen", t, ui.available_width() - 12.0, ok, |ui| for l in (25..=31).rev() {
                let mut x = m.listen.unwrap_or(layout);
                if ui.selectable_value(&mut x, l, formats::layout(l).label).clicked() { m.listen = (l != layout).then_some(l); }
            });
        });
        s.monitor = m;
        drop(s);
        ui.horizontal(|ui| {
            if button(ui, "Settings", true) { self.settings = true; }
            if button(ui, "Metadata", n > 0) { self.metadata = true; }
        });
    }

    fn picture(&mut self, ui: &mut Ui) {
        let Some(v) = &self.video else { return };
        if let Some((id, rgb)) = v.frame.lock().unwrap().as_ref() {
            if self.tex.as_ref().is_none_or(|t| t.0 != *id) {
                let (w, h) = external::VIDEO_SIZE;
                let img = ColorImage::from_rgb([w, h], rgb);
                match &mut self.tex { Some(t) => { t.0 = *id; t.1.set(img, TextureOptions::LINEAR); } None => self.tex = Some((*id, ui.ctx().load_texture("video", img, TextureOptions::LINEAR))) }
            }
        }
        let w = ui.available_width().min(480.0);
        match &self.tex {
            Some((_, t)) => { ui.image((t.id(), vec2(w, w * 9.0 / 16.0))); }
            None => { Frame::none().fill(well()).show(ui, |ui| { ui.set_min_size(vec2(w, 90.0)); ui.centered_and_justified(|ui| ui.label(RichText::new("Video appears during playback").color(Color32::GRAY))); }); }
        }
    }

    fn playlist(&mut self, ui: &mut Ui) {
        for (k, name) in ["Primary Audio", "Secondary Audio", "Video"].iter().enumerate() {
            ui.horizontal(|ui| {
                caption(ui, name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Clear", !self.lists[k].is_empty()) {
                        match self.picked[k].take() { Some(i) if i < self.lists[k].len() => { self.lists[k].remove(i); } _ => self.lists[k].clear() }
                        match k {
                            2 => { self.video = None; self.tex = None; }
                            _ => if let Some(p) = &self.p {
                                p.set(Mode::Stop);
                                let mut s = p.shared.lock().unwrap();
                                if k == 1 { s.secondary = None } else { s.primary = None; s.levels.clear(); s.pos = 0; s.status.clear(); }
                            }
                        }
                    }
                    if button(ui, "Playlist", true) {
                        let dlg = if k == 2 { rfd::FileDialog::new().add_filter("Video", &["mp4", "mov", "mkv", "avi", "m2ts", "mpg", "wmv"]) } else { rfd::FileDialog::new().add_filter("DTS and Dolby streams", &AUDIO) };
                        for f in dlg.add_filter("All files", &["*"]).pick_files().unwrap_or_default() { self.lists[k].push(f); let n = self.lists[k].len() - 1; if self.picked[k].is_none() { self.activate(k, n); } }
                    }
                });
            });
            Frame::none().fill(readout_fill()).rounding(4.0).inner_margin(4.0).show(ui, |ui| ScrollArea::vertical().id_source(name).max_height(80.0).min_scrolled_height(80.0).auto_shrink(false).show(ui, |ui| {
                let mut go = None;
                for (i, f) in self.lists[k].iter().enumerate() {
                    let r = ui.selectable_label(self.picked[k] == Some(i), f.file_name().unwrap_or_default().to_string_lossy()).on_hover_text("Double-click to load");
                    if r.clicked() { self.picked[k] = Some(i); }
                    if r.double_clicked() { go = Some(i); }
                }
                if let Some(i) = go { self.activate(k, i); }
            }));
        }
        ui.separator();
        ui.horizontal(|ui| for (a, t) in [(Attr::Primary, "Primary/Main"), (Attr::Secondary, "Secondary/Sub"), (Attr::Video, "Video")] {
            let mut on = self.attr == a;
            if toggle(ui, t, &mut on, true) { self.attr = a; }
        });
        let mut rows: Vec<(&str, String)> = vec![];
        if self.attr == Attr::Video {
            if let Some(v) = &self.video { rows = vec![("File", v.path.file_name().unwrap_or_default().to_string_lossy().into()), ("Picture", if external::ffmpeg() { "Synchronized".into() } else { "Needs FFmpeg".into() })]; }
        } else if let Some(p) = &self.p {
            let s = p.shared.lock().unwrap();
            if let Some(t) = if self.attr == Attr::Primary { &s.primary } else { &s.secondary } {
                let m = &t.meta;
                rows = vec![("File Type", t.path.extension().unwrap_or_default().to_string_lossy().into()), ("Stream Type", t.kind.clone()),
                    ("Channels", t.names.join(" ")), ("Frame Rate", m.rate.label().into()), ("TC Start", m.tc_start()), ("TC End", m.tc_end()),
                    ("Duration", crate::timecode::clock(m.samples, m.fs)), ("Dialnorm", format!("{} dBFS", m.dialnorm)), ("Bit Rate", format!("{} kbps", m.kbps))];
            }
        }
        Frame::none().fill(readout_fill()).rounding(4.0).inner_margin(6.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if rows.is_empty() { note(ui, "Nothing loaded"); }
            Grid::new("attrs").num_columns(2).show(ui, |ui| for (a, b) in &rows { caption(ui, a); ui.label(RichText::new(b).size(12.0)); ui.end_row(); });
        });
    }

    fn dialogs(&mut self, ctx: &Context, _d: &mut Dialogs) {
        let Some(p) = &self.p else { return };
        Window::new("Player Settings").open(&mut self.settings).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label(format!("Sound output: {}", p.device));
            ui.label(format!("Video and other makers' DTS files: {}", if external::ffmpeg() { "ready (FFmpeg found)" } else { "need FFmpeg, not found" }));
        });
        let s = p.shared.lock().unwrap();
        let text = s.primary.as_ref().map(|t| {
            let mut o = t.info.clone();
            if let Some(x) = &t.meta.downmix { o += &format!("\nEmbedded downmix to 5.1 (dB):\n{:?}\n2.0 downmix: {}\n", x.to51, if x.enable20 { "on" } else { "off" }); let _ = Downmix::extras(t.meta.layout); }
            o
        }).unwrap_or_default();
        drop(s);
        Window::new("Metadata").open(&mut self.metadata).default_size([520.0, 420.0]).show(ctx, |ui| ScrollArea::both().auto_shrink(false).show(ui, |ui| ui.add(Label::new(RichText::new(text).monospace()).wrap(false))));
    }
}

fn icon_button(ui: &Ui, r: Rect, icon: &str, enabled: bool, lit: bool) {
    let p = ui.painter();
    p.rect_filled(r, 4.0, if lit && icon == "play" { Color32::from_rgb(0x1C, 0x4A, 0x22) } else { dark() });
    p.rect_stroke(r, 4.0, Stroke::new(1.0_f32, line()));
    let col = if !enabled { note_ink().gamma_multiply(0.6) } else if icon == "stop" { Color32::from_rgb(0xE0, 0x3A, 0x3A) } else if lit && icon == "play" { green() } else { button_ink() };
    let c = r.center();
    let tri = |x: f32, dir: f32| { p.add(Shape::convex_polygon(vec![c + vec2(x - 5.0 * dir, -7.0), c + vec2(x + 6.0 * dir, 0.0), c + vec2(x - 5.0 * dir, 7.0)], col, Stroke::NONE)); };
    let bar = |x: f32| { p.rect_filled(Rect::from_center_size(c + vec2(x, 0.0), vec2(3.0, 14.0)), 0.0, col); };
    match icon {
        "bof" => { bar(-9.0); tri(2.0, -1.0); }
        "rew" => { tri(-5.0, -1.0); tri(6.0, -1.0); }
        "stop" => { p.rect_filled(Rect::from_center_size(c, vec2(13.0, 13.0)), 1.0, col); }
        "play" => tri(0.0, 1.0),
        "fwd" => { tri(-6.0, 1.0); tri(5.0, 1.0); }
        _ => { tri(-2.0, 1.0); bar(9.0); }
    }
}

fn meters(ui: &mut Ui, levels: &[(&'static str, f32)]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 8.0, well());
    let g = Rect::from_min_max(r.min + vec2(40.0, 12.0), r.max - vec2(12.0, 26.0));
    let y = |db: f32| remap_clamp(db, -50.0..=0.0, g.bottom()..=g.top());
    for db in [0, -10, -20, -30, -40] { p.text(pos2(g.left() - 8.0, y(db as f32)), Align2::RIGHT_CENTER, db.to_string(), FontId::proportional(11.0), gold()); }
    p.text(pos2(g.left() - 8.0, g.bottom()), Align2::RIGHT_CENTER, "Sig", FontId::proportional(11.0), gold());
    if levels.is_empty() { p.text(r.center(), Align2::CENTER_CENTER, "Load a stream to see its levels", FontId::proportional(13.0), Color32::GRAY); return; }
    let w = g.width() / levels.len() as f32;
    for (i, (n, v)) in levels.iter().enumerate() {
        let x = g.left() + w * (i as f32 + 0.5);
        let half = (w * 0.28).min(9.0);
        p.rect_filled(Rect::from_x_y_ranges(x - half..=x + half, g.y_range()), 1.0, Color32::from_gray(0x1C));
        let db = 20.0 * v.max(1e-6).log10();
        let seg = |lo: f32, hi: f32, c: Color32| if db > lo { p.rect_filled(Rect::from_x_y_ranges(x - half..=x + half, y(db.min(hi))..=y(lo)), 0.0, c); };
        seg(-50.0, -18.0, Color32::from_rgb(0x2C, 0xD8, 0x44));
        seg(-18.0, -3.0, Color32::from_rgb(0xF2, 0xD2, 0x22));
        seg(-3.0, 0.0, Color32::from_rgb(0xE8, 0x2A, 0x2A));
        p.text(pos2(x, g.bottom() + 13.0), Align2::CENTER_CENTER, *n, FontId::proportional(11.0), if formats::is_height(n) { green() } else { gold() });
    }
}
