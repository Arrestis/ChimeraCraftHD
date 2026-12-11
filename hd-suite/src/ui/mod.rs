//! The HD Audio tab: menus, the modules and shared dialogs. The main window owns the tab and calls `tick` and `show`.
mod atmos;
mod encoder;
mod player;
mod theme;
mod tools;

use crate::pbr::Pbr;
use crate::queue::{Job, Queue};
use crate::settings::{cores, Prefs};
use eframe::egui::*;
use std::path::PathBuf;
use theme::*;
pub use theme::{set_skin, Skin};

pub const TITLE: &str = "HD Master Audio Suite";
pub const LEGACY_TITLE: &str = "Surround Audio Suite";

#[derive(Clone, Copy, PartialEq)]
enum Module { Encoder, Atmos, Player, Tools }

/// Pop-ups any part of the program can open.
#[derive(Default)]
pub struct Dialogs { alert: Option<(String, String)>, text: Option<(String, String)>, pub batch: Option<Vec<Job>>, pub to_muxer: Vec<PathBuf> }
impl Dialogs {
    pub fn alert(&mut self, title: &str, text: &str) { self.alert = Some((title.into(), text.into())); }
    pub fn show_text(&mut self, title: &str, text: &str) { self.text = Some((title.into(), text.into())); }
}

pub struct App {
    prefs: Prefs, saved: Prefs, module: Module, encoder: encoder::Encoder, player: player::PlayerUi, tools: tools::Tools, queue: Queue, d: Dialogs,
    about: bool, help: bool, quit_asked: bool, graph: tools::Graph, graph_open: bool, atmos: atmos::AtmosUi,
}

/// The program's state. `view` picks the first screen; `files` are loaded into it.
fn build(prefs: Prefs, view: &str, files: &[PathBuf]) -> App {
    let mut app = App { saved: prefs.clone(), prefs, module: Module::Encoder, encoder: Default::default(), player: Default::default(), tools: Default::default(),
        queue: Queue::default(), d: Dialogs::default(), about: false, help: false, quit_asked: false, graph: Default::default(), graph_open: false, atmos: Default::default() };
    let sel = app.encoder.s.sel;
    app.encoder.refresh(&app.prefs, sel);
    match view {
        "bitstream" => app.encoder.tab = encoder::Tab::Bitstream,
        "downmix" => app.encoder.tab = encoder::Tab::Downmix,
        "encoder_atmos" => { app.encoder.s.atmos = true; let sel = app.encoder.s.sel; app.encoder.refresh(&app.prefs, sel); }
        "atmos" => app.module = Module::Atmos,
        "player" => app.module = Module::Player,
        v if v.starts_with("tool") => { app.module = Module::Tools; app.tools.tool = v[4..].parse().unwrap_or(0).min(8); }
        _ => {}
    }
    for (i, f) in files.iter().enumerate() {
        match app.module { Module::Encoder | Module::Atmos => app.encoder.load_file(i, f, &app.prefs), Module::Player => app.player.add(i.min(2), f), Module::Tools => app.tools.loaded(i.min(7), f) }
    }
    app
}

/// For tests: without saved preferences.
pub fn test_app(view: &str, files: &[PathBuf]) -> App { build(Prefs::default(), view, files) }
impl Default for App { fn default() -> Self { build(Prefs::load(), "", &[]) } }

impl App {
    pub fn open(view: &str) -> App { build(Prefs::load(), view, &[]) }
    /// Keeps encodes and file conversions going. Call on every redraw, whichever tab is showing.
    pub fn tick(&mut self, ctx: &Context) {
        let wake = ctx.clone();
        self.queue.pump(self.prefs.max_encodes, move || wake.request_repaint());
        let busy = self.queue.busy();
        if busy { ctx.request_repaint_after(std::time::Duration::from_millis(150)); }
        if ctx.input(|i| i.viewport().close_requested()) && busy && !self.quit_asked {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.quit_asked = true;
        }
        self.encoder.work(ctx, &self.prefs);
        if self.prefs != self.saved { self.prefs.save(); self.saved = self.prefs.clone(); }
    }
    /// The tab itself, in what the main window's own panels leave free.
    pub fn show(&mut self, ctx: &Context) {
        let style = theme::enter(ctx);
        self.menus(ctx);
        match self.module {
            Module::Encoder => self.encoder.show(ctx, &mut self.prefs, &mut self.queue, &mut self.d),
            Module::Atmos => self.atmos.show(ctx, &mut self.encoder, &mut self.prefs, &mut self.queue, &mut self.d),
            Module::Player => self.player.show(ctx, &mut self.d),
            Module::Tools => self.tools.show(ctx, &mut self.d),
        }
        self.dialogs(ctx);
        ctx.set_style(style);
    }
    /// Asks before closing while encodes run. Shown over either tab.
    pub fn quit_question(&mut self, ctx: &Context) {
        if !self.quit_asked { return; }
        Window::new("HD Audio encodes are still running").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("Closing now stops them. Close anyway?");
            ui.horizontal(|ui| {
                if button(ui, "Close", true) { self.cancel_all(); ctx.send_viewport_cmd(ViewportCommand::Close); }
                if button(ui, "Keep working", true) { self.quit_asked = false; }
            });
        });
    }
    fn cancel_all(&self) { for j in self.queue.snapshot() { self.queue.cancel(j.id); } }
    /// The tab was left: playback shouldn't go on unseen.
    pub fn hide(&mut self) { self.player.stop(); }
    /// The program is closing.
    pub fn shut(&mut self) { self.player.stop(); self.cancel_all(); crate::import::clear_cache(); }
    /// Loads a file from the main window as the encoder's first input.
    pub fn load(&mut self, path: &std::path::Path) {
        self.module = Module::Encoder;
        self.encoder.tab = encoder::Tab::Audio;
        self.encoder.load_file(0, path, &self.prefs);
    }
    /// Finished files the person wants in the main window's Muxer.
    pub fn take_for_muxer(&mut self) -> Vec<PathBuf> { std::mem::take(&mut self.d.to_muxer) }
    // ---------- for tests ----------
    pub fn loaded_files(&self) -> Vec<PathBuf> { self.encoder.inputs.active().map(|i| i.path.clone()).collect() }
    pub fn send_to_muxer(&mut self, f: PathBuf) { self.d.to_muxer.push(f); }
    /// Queues a mono Master Audio encode; returns the file it will write.
    pub fn test_encode(&mut self, input: &std::path::Path, folder: &std::path::Path) -> PathBuf {
        let before = self.encoder.s.sel;
        self.encoder.s.sel.layout = 4;
        self.encoder.refresh(&self.prefs, before);
        self.encoder.load_file(0, input, &self.prefs);
        self.encoder.s.folder = folder.display().to_string();
        self.encoder.s.name = "test".into();
        self.encoder.s.start = "01:00:00:00".into();
        self.encoder.encode(&self.prefs, &mut self.queue, &mut self.d);
        self.queue.snapshot().first().map(|j| j.output()).unwrap_or_default()
    }
    pub fn finished(&self) -> bool { !self.queue.busy() && !self.queue.snapshot().is_empty() }
    pub fn test_log(&self) -> String { self.queue.snapshot().iter().map(|j| j.log.clone()).collect::<Vec<_>>().join("\n") + &self.encoder.trouble() }

    fn menus(&mut self, ctx: &Context) {
        TopBottomPanel::top("hd_bar").frame(Frame::none().fill(bg()).inner_margin(Margin::symmetric(8.0, 5.0))).show(ctx, |ui| ui.horizontal(|ui| {
            for (m, t) in [(Module::Encoder, "ENCODER"), (Module::Atmos, "DOLBY ATMOS"), (Module::Player, "STREAMPLAYER"), (Module::Tools, "STREAMTOOLS")] {
                if tab(ui, t, self.module == m, true) { if m != Module::Player { self.player.stop(); } self.module = m; }
            }
            ui.add_space(14.0);
            ui.menu_button("Graph", |ui| {
                if ui.button("Open PBR Analysis Graph").clicked() {
                    ui.close_menu();
                    if let Some(f) = rfd::FileDialog::new().add_filter("Bit rate graph", &["dtspbr"]).pick_file() {
                        match Pbr::load(&f) { Ok(p) => { self.graph.set(p); self.graph_open = true; } Err(e) => self.d.alert("PBR Analysis Graph", &e) }
                    }
                }
            });
            let before = self.prefs.clone();
            ui.menu_button("Preferences", |ui| {
                let p = &mut self.prefs;
                ui.checkbox(&mut p.auto_verify, "Auto Verify");
                ui.checkbox(&mut p.auto_pbr, "Auto PBR Analysis");
                ui.checkbox(&mut p.auto_convert, "Convert Input Files to Fit")
                    .on_hover_text("Changes files to the selected sample rate and one bit depth, using FFmpeg. Your originals are unchanged.");
                ui.checkbox(&mut p.bwf, "Broadcast WAVE Support");
                ui.checkbox(&mut p.all71, "Display all 7.1 Channel Layouts");
                ui.checkbox(&mut p.drive_check, "Auto Drive Space Check");
                ui.checkbox(&mut p.folder_based, "Folder-based Encoding");
                ui.menu_button(format!("Max Concurrent Encodes ({})", p.max_encodes), |ui| ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    let safe = (cores() - 1).max(1);
                    for n in 1..=cores() { if ui.radio_value(&mut p.max_encodes, n, if n == safe { format!("{n}  (recommended)") } else { n.to_string() }).clicked() { ui.close_menu(); } }
                }));
                ui.separator();
                ui.checkbox(&mut p.real_dts, "Make real DTS streams")
                    .on_hover_text("DTS-HD Master Audio at 48 and 96 kHz, and with FFmpeg installed, DTS Digital Surround and ES Matrix. Everything else uses the stand-in engine.");
                ui.checkbox(&mut p.legacy, "Surround Audio Suite mode (DVD and music disc only)");
            });
            if before.legacy != self.prefs.legacy {
                // Each mode starts from its own settings.
                let sel = self.encoder.s.sel;
                self.encoder.s.sel = if self.prefs.legacy { crate::formats::Selection::legacy_start() } else { Default::default() };
                self.encoder.refresh(&self.prefs, sel);
            }
            if before.all71 != self.prefs.all71 { let sel = self.encoder.s.sel; self.encoder.refresh(&self.prefs, sel); }
            ui.menu_button("Save/Recall Settings", |ui| {
                for (k, t) in ["Save Current Encoder Settings", "Load Encoder Settings", "Save Downmix Settings", "Load Downmix Settings"].into_iter().enumerate() {
                    if ui.button(t).clicked() {
                        ui.close_menu();
                        match k { 0 => self.encoder.save_settings(&mut self.d), 1 => self.encoder.load_settings(&self.prefs, &mut self.d), 2 => encoder::save_downmix(&self.encoder.s, &mut self.d), _ => encoder::load_downmix(&mut self.encoder.s, &mut self.d) }
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "?", true) { self.help = true; }
                if button(ui, "About", true) { self.about = true; }
                if self.prefs.legacy { caption(ui, LEGACY_TITLE); }
            });
        }));
    }

    fn dialogs(&mut self, ctx: &Context) {
        let mid = |t: &str| Window::new(t.to_string()).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]);
        if let Some((t, x)) = self.d.alert.clone() {
            let mut close = false;
            mid(&t).show(ctx, |ui| { ui.set_max_width(420.0); ui.label(x); if button(ui, "OK", true) { close = true; } });
            if close { self.d.alert = None; }
        }
        if let Some((t, x)) = self.d.text.clone() {
            let mut open = true;
            Window::new(t).id(Id::new("text")).open(&mut open).default_size([640.0, 460.0]).show(ctx, |ui| {
                if button(ui, "Copy", true) { ctx.copy_text(x.clone()); }
                ScrollArea::both().auto_shrink(false).show(ui, |ui| ui.add(Label::new(RichText::new(&x).monospace()).wrap(false)));
            });
            if !open { self.d.text = None; }
        }
        if let Some(jobs) = self.d.batch.clone() {
            let mut open = true;
            // The latest state, or the one recorded when the batch ended.
            let now = self.queue.snapshot();
            Window::new("Folder-based encode summary").open(&mut open).default_width(560.0).show(ctx, |ui| for j in &jobs {
                let j = now.iter().find(|x| x.id == j.id).unwrap_or(j);
                ui.horizontal(|ui| {
                    ui.add_sized(vec2(90.0, 18.0), Label::new(RichText::new(j.state.label()).strong()));
                    ui.label(j.title());
                    if ui.link("View log").clicked() {
                        let t = std::fs::read_to_string(j.log_file()).unwrap_or_else(|_| j.log.clone());
                        self.d.text = Some((j.title(), t));
                    }
                });
            });
            if !open { self.d.batch = None; }
        }
        if self.about {
            mid("About").show(ctx, |ui| ui.vertical_centered(|ui| {
                ui.heading(if self.prefs.legacy { LEGACY_TITLE } else { TITLE });
                ui.label("Version 2.6 recreation");
                ui.label("Encoder, Dolby Atmos, StreamPlayer and StreamTools");
                ui.add_space(6.0);
                ui.label("Free software: GNU General Public License, version 3 or later.\nWritten from the public ETSI standards. FFmpeg is used when installed.");
                ui.add_space(6.0);
                ui.label("DTS-HD Master Audio (48 and 96 kHz) and DTS Digital Surround are real DTS.\nOther stream types come from a stand-in engine and play here only.");
                ui.add_space(6.0);
                if button(ui, "Close", true) { self.about = false; }
            }));
        }
        Window::new("Help").open(&mut self.help).default_width(480.0).show(ctx, |ui| {
            for (t, x) in [
                ("Encoding", "Work from the top down: choose a Destination Format, Stream Type and Channel Layout, then load one file per channel. Loading the left channel finds the others by name (Movie_L, Movie_R, ...). Press ENCODE to add the job to the queue."),
                ("Input files", "Any audio or video file FFmpeg can read: WAV, FLAC, MP3, AAC, Dolby, DTS, MKV, MP4 and more. Files are converted to the selected sample rate by themselves. Surround files fill their rows at once; Fill Empty Channels makes missing ones from the rest. Converting up makes a file fit, but can't add detail it never had. Right-click a row to clear it."),
                ("Queue", "Click a job to select it, hold Ctrl for several. The i button shows its log."),
                ("Dolby Atmos", "Uses the same input files as the Encoder. Each channel becomes a sound object where its speaker stands; layouts with Lh/Rh, Lhs/Rhs, Ch or Oh add sound from above. Needs FFmpeg."),
                ("Playing", "Press Stop before changing direction. Space starts and stops."),
                ("Muxer", "Select a finished job in the queue and press Add to Muxer to combine it with video in the Media Encoder tab."),
                ("Stream tools", "Edits work on .dtshd streams made here. DVD and music disc files can be inspected and verified."),
            ] { ui.label(RichText::new(t).strong()); ui.label(x); ui.add_space(5.0); }
        });
        Window::new("PBR Analysis Graph").open(&mut self.graph_open).default_size([700.0, 480.0]).show(ctx, |ui| self.graph.show(ui));
    }
}
