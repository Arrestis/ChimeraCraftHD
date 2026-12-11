//! The Dolby Atmos tab. It shares the Encoder's input files and queue.
use super::encoder::Encoder;
use super::theme::*;
use super::Dialogs;
use crate::atmos;
use crate::encode::{Control, Request};
use crate::external;
use crate::formats::{self, EXTRA_71};
use crate::queue::{output_of, Kind, Queue};
use crate::settings::{clean_name, validate, Prefs};
use eframe::egui::*;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

pub struct AtmosUi { busy: bool, task: Arc<Mutex<Option<Result<String, String>>>>, control: Arc<Control>, status: Option<Result<String, String>> }
impl Default for AtmosUi {
    fn default() -> Self { AtmosUi { busy: false, task: Arc::default(), control: Arc::default(), status: None } }
}
impl AtmosUi {
    pub fn show(&mut self, ctx: &Context, e: &mut Encoder, p: &mut Prefs, q: &mut Queue, d: &mut Dialogs) {
        let done = self.task.lock().unwrap().take();
        if let Some(x) = done { self.busy = false; self.status = Some(x); }
        TopBottomPanel::bottom("queue").resizable(true).default_height(118.0).min_height(90.0).frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| e.queue_ui(ui, q, d));
        CentralPanel::default().frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.set_min_width(1040.0);
            ui.columns(2, |c| {
                let ui = &mut c[0];
                panel(ui, "Sound Objects", |ui| ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        caption(ui, "Channel Layout:");
                        let before = e.s.sel;
                        let ok = |l: &u8| !formats::is_matrix(*l) && *l != 6;
                        combo(ui, "atmos_layout", formats::layout(before.layout).label, 280.0, true, |ui| {
                            for l in formats::layouts(before.dest, before.stype, before.fs, true).into_iter().rev().filter(ok) { ui.selectable_value(&mut e.s.sel.layout, l, formats::layout(l).label); }
                        });
                        if e.s.sel != before {
                            // The height layouts are the point of Atmos, so choosing one turns them on.
                            if EXTRA_71.contains(&e.s.sel.layout) { p.all71 = true; }
                            e.refresh(p, before);
                        }
                        note(ui, "Each channel becomes a sound object where its speaker stands. Layouts with Lh/Rh, Lhs/Rhs, Ch or Oh (green) add sound from above.");
                    });
                    let l = e.s.sel.layout;
                    speakers(ui, vec2(170.0, 160.0), formats::layout(l).ch, formats::is_matrix(l), &|_| None);
                }));
                ui.add_space(4.0);
                // One set of files at a time here, so batch mode doesn't apply.
                let plain = Prefs { folder_based: false, ..p.clone() };
                e.input_files(ui, &plain);
                let ui = &mut c[1];
                panel(ui, "Dolby Atmos", |ui| self.controls(ui, ctx, e, &plain, q));
            });
        }));
        e.take_drops(ctx, &Prefs { folder_based: false, ..p.clone() });
    }

    fn controls(&mut self, ui: &mut Ui, ctx: &Context, e: &mut Encoder, p: &Prefs, q: &mut Queue) {
        ui.horizontal(|ui| {
            caption(ui, "Bit Rate (kbps):");
            super::encoder::atmos_rates(ui, &mut e.s.atmos_kbps);
        });
        ui.horizontal(|ui| {
            if button(ui, "Save To", true) { if let Some(f) = rfd::FileDialog::new().set_directory(&e.s.folder).pick_folder() { e.s.folder = f.display().to_string(); } }
            let w = ui.available_width() - 12.0;
            field(ui, &mut e.s.folder, w, true, false);
        });
        ui.horizontal(|ui| {
            caption(ui, "File Name:");
            let w = ui.available_width() - 80.0;
            if field(ui, &mut e.s.name, w, true, false).lost_focus() { e.s.name = clean_name(&e.s.name); }
            readout(ui, ".eac3", 46.0);
        });
        let req = Request { settings: e.s.clone(), inputs: e.inputs.clone(), prefs: p.clone() };
        let place = if !std::path::Path::new(&e.s.folder).is_dir() { Some("Please choose a folder to save to".to_string()) } else if clean_name(&e.s.name).is_empty() { Some("Please give the file a name".into()) } else { None };
        let problem = atmos::problem(&req).or(place);
        if let Some(t) = &problem { ui.label(RichText::new(t).color(red())); }
        if !external::ffmpeg() { ui.label(RichText::new("Making an Atmos file needs FFmpeg, which isn't installed.").color(red())); }
        ui.add_space(4.0);
        let b = Button::new(RichText::new("MAKE ATMOS").strong().color(Color32::WHITE)).fill(Color32::from_rgb(0x2E, 0x7D, 0x3A)).rounding(18.0).min_size(vec2(130.0, 36.0));
        let ready = problem.is_none() && !e.busy();
        let (mut atmos_now, mut dts_now) = (false, false);
        ui.horizontal(|ui| {
            atmos_now = ui.add_enabled(ready && external::ffmpeg(), b).clicked();
            let b = Button::new(RichText::new("SAVE AS DTS").strong().color(button_ink())).fill(blue()).rounding(18.0).min_size(vec2(130.0, 36.0));
            dts_now = ui.add_enabled(ready, b).on_hover_text("The same files as a .dts file, using the Encoder's stream type. DTS has no Atmos objects: the channels are kept as they are.").clicked();
        });
        if atmos_now || dts_now {
            let mut req = req.clone();
            let kind = if dts_now { req.settings.raw_dts = true; req.settings.atmos = false; Kind::Encode } else { Kind::Atmos(e.s.atmos_kbps) };
            let issue = if dts_now { validate(&req.settings, &req.inputs, &req.prefs).into_iter().next() } else { None };
            let out = output_of(&req, kind);
            if let Some(i) = issue { self.status = Some(Err(i.text)); } else {
                let go = !out.exists() || rfd::MessageDialog::new().set_title("Replace existing file?").set_description(format!("{} already exists. Replace it?", out.display()))
                    .set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes;
                if go { self.status = Some(q.add(req, kind, false).map(|_| format!("{} added to the queue", out.display()))); }
            }
        }
        if e.s.sel.fs != 48000 && formats::sample_rates(e.s.sel.dest, e.s.sel.stype).contains(&48000) && button(ui, "Convert files to 48 kHz", external::ffmpeg()) {
            let before = e.s.sel;
            e.s.sel.fs = 48000;
            e.refresh(p, before);
        }
        note(ui, "Plays as Atmos in software players. Dolby-certified receivers and TVs play it as ordinary surround, because only Dolby's own encoder can sign Atmos files.");
        ui.separator();
        ui.horizontal(|ui| if wide_button(ui, "Save Atmos Master", problem.is_none() && !self.busy, 150.0) {
            if let Some(f) = rfd::FileDialog::new().add_filter("Atmos master", &["atmos"]).set_directory(&e.s.folder).set_file_name(format!("{}.atmos", clean_name(&e.s.name))).save_file() {
                let f = f.with_extension("atmos");
                self.busy = true;
                self.status = None;
                self.control = Arc::default();
                let (slot, ctx, c) = (self.task.clone(), ctx.clone(), self.control.clone());
                std::thread::spawn(move || {
                    let r = atmos::save_master(&req, &f, &c).map(|_| format!("Saved {} and its two companion files", f.display()));
                    *slot.lock().unwrap() = Some(r);
                    ctx.request_repaint();
                });
            }
        });
        note(ui, "Three files meant for Dolby's own encoder, for Atmos that certified equipment accepts. Not yet tried with Dolby's tools.");
        if self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Saving...");
                if button(ui, "Cancel", true) { self.control.cancel.store(true, Relaxed); }
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
        match &self.status { Some(Ok(t)) => { ui.label(t); } Some(Err(t)) => { ui.label(RichText::new(t).color(red())); } None => {} }
    }
}
