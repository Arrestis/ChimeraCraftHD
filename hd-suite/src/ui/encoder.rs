//! The Encoder: Audio, Bitstream and Downmix panels, and the encode queue.
use super::theme::*;
use super::Dialogs;
use crate::audio::AudioInfo;
use crate::autoimport;
use crate::import;
use crate::encode::Request;
use crate::external::{self, AafReader, StubAaf};
use crate::folder::{self, Batch};
use crate::formats::{self, *};
use crate::queue::{output_of, Kind, Queue, State};
use crate::settings::*;
use crate::timecode::{self as tc, ALL_RATES};
use eframe::egui::{*, Layout};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
pub enum Tab { Audio, Bitstream, Downmix }

pub struct Encoder {
    pub s: EncoderSettings, pub inputs: Inputs, names: Vec<&'static str>, pub tab: Tab,
    issues: Vec<Issue>, messages: Vec<String>, hot_row: Option<usize>,
    overwrite: Option<Vec<PathBuf>>, batch: Option<Batch>, batch_ids: Vec<u32>, batch_done: bool,
    picked: Vec<u32>, aaf_open: bool,
    todo: Vec<Todo>, working: Option<&'static str>, done: Arc<Mutex<Option<Done>>>,
    /// Where each converted file came from: the original, and its channel.
    sources: HashMap<PathBuf, (PathBuf, usize)>, failed: Vec<(PathBuf, u32)>,
}

/// File conversions, done in the background one at a time.
enum Todo { Import(usize, PathBuf), Fill }
type Names = Vec<(&'static str, AudioInfo)>;
enum Done { Import(usize, PathBuf, Result<Names, String>), Convert(Vec<(Slot, Result<AudioInfo, String>, (PathBuf, usize))>), Fill(Result<Names, String>) }

impl Default for Encoder {
    fn default() -> Self {
        let mut s = EncoderSettings::default();
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let docs = home.join("Documents");
        s.folder = if docs.is_dir() { docs } else { home }.display().to_string();
        let mut e = Encoder { names: s.channels(), s, inputs: Inputs::default(), tab: Tab::Audio, issues: vec![], messages: vec![], hot_row: None,
            overwrite: None, batch: None, batch_ids: vec![], batch_done: true, picked: vec![], aaf_open: false, todo: vec![], working: None, done: Arc::default(), sources: HashMap::new(), failed: vec![] };
        e.inputs.resize(e.names.len());
        e
    }
}

impl Encoder {
    fn bad(&self, f: &str) -> bool { self.issues.iter().any(|i| i.field == f) }
    fn say(&mut self, t: impl Into<String>) { self.messages.push(t.into()); }

    /// Re-applies the rules and keeps loaded files with their channels.
    pub fn refresh(&mut self, p: &Prefs, before: formats::Selection) {
        self.s.tidy(p.legacy, p.all71, before);
        if !downmix_active(&self.s, p) && self.tab == Tab::Downmix { self.tab = Tab::Audio; }
        if !bitstream_active(&self.s, p) && self.tab == Tab::Bitstream { self.tab = Tab::Audio; }
        let now = self.s.channels();
        if now != self.names {
            let old = std::mem::take(&mut self.inputs.slots);
            self.inputs.slots = now.iter().map(|c| import::row_for(&self.names, c).and_then(|i| old.get(i).cloned().flatten())).collect();
            // Half a stereo pair can't stay on its own.
            for i in 0..now.len() {
                let side = self.inputs.slots[i].as_ref().map(|s| s.side);
                let mate = |j: Option<usize>, want: Side| j.and_then(|j| self.inputs.slots.get(j)).and_then(|s| s.as_ref()).is_some_and(|s| s.side == want);
                let ok = match side { Some(Side::Left) => stereo_partner(&now, i).is_some() && mate(Some(i + 1), Side::Right), Some(Side::Right) => mate(i.checked_sub(1), Side::Left), _ => true };
                if !ok { self.inputs.slots[i] = None; }
            }
            self.names = now;
        }
        self.issues.clear();
    }

    pub fn load_file(&mut self, row: usize, path: &Path, p: &Prefs) {
        let names = self.names.clone();
        let row = row.min(names.len() - 1);
        // Ready as it is, or something to convert first?
        let info = AudioInfo::open(path).ok().filter(|i| i.channels == 1 || stereo_partner(&names, row).is_some() || (row > 0 && stereo_partner(&names, row - 1).is_some()));
        let probe = if info.is_none() { external::ffprobe(path) } else { None };
        let fs = info.as_ref().map(|i| i.fs).or(probe.as_ref().map(|x| x.fs)).unwrap_or(self.s.sel.fs);
        if self.inputs.active().next().is_none() && self.working.is_none() && self.todo.is_empty() {
            // The first file picks the sample rate, when the stream type allows it, and surround files their layout.
            let before = self.s.sel;
            if sample_rates(before.dest, before.stype).contains(&fs) { self.s.sel.fs = fs; }
            let fit = match probe.as_ref().map_or(0, |x| x.channels) { 4 => Some(15), 5 => Some(18), 6 => Some(19), 7 => Some(23), 8 => Some(31), _ => None };
            if let Some(l) = fit.filter(|l| layouts(before.dest, before.stype, self.s.sel.fs, p.all71).contains(l)) { self.s.sel.layout = l; }
            if self.s.sel != before { self.refresh(p, before); }
        }
        let Some(info) = info else {
            if probe.is_none() {
                let e = AudioInfo::open(path).err().unwrap_or_else(|| "this file has more channels than this row can take".into());
                return self.say(if external::ffmpeg() { e } else { format!("{e}. With FFmpeg installed, many more kinds of file work.") });
            }
            self.todo.push(Todo::Import(row, path.to_path_buf()));
            return;
        };
        self.say(format!("{}: {}-bit, {} Hz", path.file_name().unwrap_or_default().to_string_lossy(), info.bits, info.fs));
        let origin = info.origin;
        if let Err(e) = self.inputs.load(&names, row, info) { return self.say(e); }
        if p.folder_based { return; }
        if row == 0 {
            for (i, f) in autoimport::find_mates(path, &names) {
                if self.inputs.slots[i].is_some() { continue; }
                if AudioInfo::open(&f).is_err() { self.todo.push(Todo::Import(i, f)); continue; }
                match AudioInfo::open(&f).and_then(|x| self.inputs.load(&names, i, x)) { Ok(()) => self.say(format!("Auto Import: {}", f.file_name().unwrap().to_string_lossy())), Err(e) => self.say(e) }
            }
            if let (true, Some(o)) = (p.bwf, origin.filter(|o| *o > 0)) {
                // Only trusted when it lands on a picture frame at this frame rate.
                let n = tc::samples_to_frames(o as i64, self.s.rate, self.s.sel.fs);
                if (tc::frames_to_samples(n, self.s.rate, self.s.sel.fs) - o as i64).abs() <= 1 {
                    self.s.start = tc::format(n, self.s.rate);
                    let t = format!("Start time {} taken from the Broadcast WAVE file", self.s.start);
                    self.say(t);
                } else { self.say("The Broadcast WAVE time doesn't fit this frame rate, so it wasn't used"); }
            }
        }
        self.issues.clear();
    }

    pub fn busy(&self) -> bool { self.working.is_some() || !self.todo.is_empty() }
    /// Loaded files that don't share the selected sample rate and one bit depth.
    fn misfits(&self) -> Vec<Slot> {
        let deep = self.inputs.active().map(|i| i.bits).max().unwrap_or(0);
        let fs = self.s.sel.fs;
        self.inputs.slots.iter().flatten().filter(|s| s.info.fs != fs || s.info.bits != deep).filter(|s| !self.failed.contains(&(s.info.path.clone(), fs))).cloned().collect()
    }
    /// Collects finished conversions and starts the next one. Runs on every redraw.
    pub fn work(&mut self, ctx: &Context, p: &Prefs) {
        let got = self.done.lock().unwrap().take();
        if let Some(got) = got { self.working = None; self.finish(got); }
        if self.working.is_some() { ctx.request_repaint_after(std::time::Duration::from_millis(150)); return; }
        let fs = self.s.sel.fs;
        let (slot, wake) = (self.done.clone(), ctx.clone());
        let post = move |d: Done| { *slot.lock().unwrap() = Some(d); wake.request_repaint(); };
        if !self.todo.is_empty() {
            match self.todo.remove(0) {
                Todo::Import(row, path) => {
                    self.working = Some("Converting file...");
                    // A single row takes a mix of everything.
                    let mono = self.names.len() == 1;
                    std::thread::spawn(move || { let r = import::import(&path, fs, mono); post(Done::Import(row, path, r)); });
                }
                Todo::Fill => {
                    self.working = Some("Making the missing channels...");
                    let (rows, have) = (self.names.clone(), self.sources_now());
                    std::thread::spawn(move || post(Done::Fill(import::fill(&rows, &have, fs))));
                }
            }
            ctx.request_repaint();
        } else if p.auto_convert && external::ffmpeg() {
            let odd = self.misfits();
            if odd.is_empty() { return; }
            self.working = Some("Converting files to fit...");
            // Always from the original, so quality is lost only once.
            let jobs: Vec<(Slot, (PathBuf, usize))> = odd.into_iter().map(|s| {
                let from = self.sources.get(&s.info.path).cloned().unwrap_or((s.info.path.clone(), (s.side == Side::Right) as usize));
                (s, from)
            }).collect();
            std::thread::spawn(move || post(Done::Convert(jobs.into_iter().map(|(s, from)| {
                let r = import::convert(&from.0, from.1, fs, s.info.origin.map(|o| (o, s.info.fs)));
                (s, r, from)
            }).collect())));
        }
    }
    fn sources_now(&self) -> Vec<(&'static str, PathBuf, usize)> {
        self.names.iter().zip(&self.inputs.slots).filter_map(|(n, s)| s.as_ref().map(|s| (*n, s.info.path.clone(), (s.side == Side::Right) as usize))).collect()
    }
    fn put(&mut self, i: usize, info: AudioInfo) { self.inputs.clear(i); self.inputs.slots[i] = Some(Slot { info, side: Side::Mono }); }
    fn finish(&mut self, d: Done) {
        match d {
            Done::Import(_, _, Err(e)) | Done::Fill(Err(e)) => self.say(e),
            Done::Import(row, path, Ok(v)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let count = v.len();
                let names = self.names.clone();
                let row = row.min(names.len() - 1);
                // A stereo file dropped on a pair fills that pair.
                let pair = if count != 2 { None } else if stereo_partner(&names, row).is_some() { Some(row) } else if row > 0 && stereo_partner(&names, row - 1).is_some() { Some(row - 1) } else { None };
                let mut unused = vec![];
                for (k, (ch, info)) in v.into_iter().enumerate() {
                    let at = if count == 1 { Some(row) } else if let Some(p) = pair { Some(p + k) } else { import::row_for(&names, ch) };
                    if count > 1 { self.sources.insert(info.path.clone(), (path.clone(), k)); } else if !names.is_empty() && names.len() > 1 { self.sources.insert(info.path.clone(), (path.clone(), 0)); }
                    match at { Some(i) => self.put(i, info), None => unused.push(ch) }
                }
                self.say(format!("{name}: opened {count} channel(s) as 24-bit, {} Hz", self.s.sel.fs));
                if !unused.is_empty() { self.say(format!("This layout has no place for {}. Choose a larger layout and load the file again.", unused.join(", "))); }
                if self.inputs.slots.iter().any(|s| s.is_none()) && count > 1 { self.say("Some channels are empty. Fill Empty Channels can make them from the ones you have."); }
            }
            Done::Fill(Ok(v)) => {
                let made: Vec<&str> = v.iter().map(|x| x.0).collect();
                let text = format!("Made from the other channels: {}", made.join(", "));
                for (ch, info) in v { if let Some(i) = self.names.iter().position(|n| *n == ch) { if self.inputs.slots[i].is_none() { self.put(i, info); } } }
                self.say(text);
            }
            Done::Convert(v) => {
                let (mut n, mut fs) = (0, 0);
                for (old, r, from) in v {
                    match r {
                        Ok(info) => {
                            n += 1;
                            fs = info.fs;
                            self.sources.insert(info.path.clone(), from);
                            // Only if it's still loaded. Both halves of a stereo file become mono files.
                            for s in self.inputs.slots.iter_mut() { if s.as_ref() == Some(&old) { *s = Some(Slot { info: info.clone(), side: Side::Mono }); } }
                        }
                        Err(e) => { self.failed.push((old.info.path.clone(), self.s.sel.fs)); self.say(e); }
                    }
                }
                if n > 0 { self.say(format!("{n} file(s) converted to 24-bit, {fs} Hz. Your originals are unchanged.")); }
            }
        }
        self.issues.clear();
    }

    pub fn show(&mut self, ctx: &Context, p: &mut Prefs, queue: &mut Queue, d: &mut Dialogs) {
        TopBottomPanel::top("enc_top").frame(Frame::none().fill(bg()).inner_margin(8.0)).show_separator_line(false).show(ctx, |ui| ui.horizontal(|ui| {
            caption(ui, "Destination Format:");
            let before = self.s.sel;
            // 0 stands for Dolby Atmos.
            let old = if self.s.atmos { 0 } else { before.dest };
            let mut pick = old;
            let label = |x: u8| if x == 0 { "Dolby Atmos (.eac3)" } else { dest_label(x) };
            combo(ui, "dest", label(old), 270.0, true, |ui| {
                for x in destinations(p.legacy) { ui.selectable_value(&mut pick, x, label(x)); }
                if !p.legacy { ui.selectable_value(&mut pick, 0, label(0)); }
            });
            if pick != old {
                self.s.atmos = pick == 0;
                if pick != 0 { self.s.sel.dest = pick; }
                self.refresh(p, before);
            }
            if p.folder_based { caption(ui, "Folder-based encoding is on"); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tab(ui, "DOWNMIX", self.tab == Tab::Downmix, downmix_active(&self.s, p)) { self.tab = Tab::Downmix; }
                if tab(ui, "BITSTREAM", self.tab == Tab::Bitstream, bitstream_active(&self.s, p)) { self.tab = Tab::Bitstream; }
                if tab(ui, "AUDIO", self.tab == Tab::Audio, true) { self.tab = Tab::Audio; }
            });
        }));
        TopBottomPanel::bottom("queue").resizable(true).default_height(118.0).min_height(90.0).frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| self.queue_ui(ui, queue, d));
        CentralPanel::default().frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.set_min_width(1040.0);
            match self.tab {
                Tab::Audio => self.audio(ui, p, queue, d),
                Tab::Bitstream => self.bitstream(ui, d),
                Tab::Downmix => self.downmix(ui, p, queue, d),
            }
        }));
        self.windows(ctx, p, queue, d);
        self.take_drops(ctx, p);
    }
    pub fn take_drops(&mut self, ctx: &Context, p: &Prefs) {
        // Files dropped on the window go to the row under the pointer, or the first empty one.
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(path) = f.path.filter(|x| import::can_open(x)) {
                let row = self.hot_row.or_else(|| self.inputs.slots.iter().position(|s| s.is_none())).unwrap_or(0);
                self.load_file(row, &path, p);
                self.hot_row = None;
            }
        }
    }

    // ---------- Audio ----------
    fn audio(&mut self, ui: &mut Ui, p: &Prefs, queue: &mut Queue, d: &mut Dialogs) {
        let before = self.s.sel;
        let atmos = self.s.atmos;
        ui.columns(2, |c| {
            let ui = &mut c[0];
            panel(ui, "Layout", |ui| ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    caption(ui, "Stream Type:");
                    combo(ui, "type", if atmos { "Dolby Digital Plus with Atmos" } else { type_label(self.s.sel.stype) }, 280.0, !atmos, |ui| for t in stream_types(self.s.sel.dest).into_iter().rev() { ui.selectable_value(&mut self.s.sel.stype, t, type_label(t)); });
                    caption(ui, "Channel Layout:");
                    combo(ui, "layout", formats::layout(self.s.sel.layout).label, 280.0, true, |ui| for l in layouts(self.s.sel.dest, self.s.sel.stype, self.s.sel.fs, p.all71 || atmos).into_iter().rev().filter(|l| !atmos || !(is_matrix(*l) || *l == 6)) { ui.selectable_value(&mut self.s.sel.layout, l, formats::layout(l).label); });
                    caption(ui, "Sample Rate:");
                    combo(ui, "fs", &self.s.sel.fs.to_string(), 280.0, !atmos, |ui| for x in sample_rates(self.s.sel.dest, self.s.sel.stype) { ui.selectable_value(&mut self.s.sel.fs, x, x.to_string()); });
                });
                speakers(ui, vec2(170.0, 160.0), formats::layout(self.s.sel.layout).ch, is_matrix(self.s.sel.layout), &|_| None);
            }));
            ui.add_space(4.0);
            self.input_files(ui, p);
            let ui = &mut c[1];
            panel(ui, "", |ui| {
                ui.horizontal(|ui| {
                    caption(ui, "Dialog Normalization:");
                    let text = |v: i32| if v == -31 { "-31 dBFS LeqA (No Attenuation)".to_string() } else { format!("{v} dBFS LeqA") };
                    combo(ui, "dn", &text(self.s.dialnorm), 230.0, !atmos && !is_discrete6(self.s.sel.layout), |ui| for v in -31..=-1 { ui.selectable_value(&mut self.s.dialnorm, v, text(v)); });
                });
                if atmos { inner(ui, "Dolby Atmos", |ui| {
                    ui.horizontal(|ui| { caption(ui, "Bit Rate (kbps):"); atmos_rates(ui, &mut self.s.atmos_kbps); });
                    note(ui, "Each channel becomes a sound object where its speaker stands. Certified receivers and TVs play it as ordinary surround.");
                    if !external::ffmpeg() { ui.label(RichText::new("Making Atmos needs FFmpeg, which isn't installed.").color(red())); }
                }); } else { inner(ui, if self.s.sel.lossless() { "Constant Bit Rate / Master Audio Core" } else { "Constant Bit Rate Parameters" }, |ui| {
                    ui.horizontal(|ui| {
                        caption(ui, "Bit Rate (kbps):");
                        let text = |v: u32| if v == 0 { "0 (lossless only)".to_string() } else { v.to_string() };
                        combo(ui, "kbps", &text(self.s.sel.kbps), 150.0, true, |ui| for v in bit_rates(self.s.sel.dest, self.s.sel.stype, self.s.sel.fs, self.s.sel.layout).into_iter().rev() { ui.selectable_value(&mut self.s.sel.kbps, v, text(v)); });
                    });
                    ui.horizontal(|ui| {
                        let sel = self.s.sel;
                        if toggle(ui, "96/24 Core", &mut self.s.core9624, sel.can_9624_core()) && self.s.core9624 { self.s.downmix.enable20 = false; self.s.downmix.embed = false; }
                        toggle(ui, "Rear Ch -3dB", &mut self.s.rear3, sel.can_rear3(self.s.premixed));
                        toggle(ui, "ES Phase Shift", &mut self.s.phase, sel.can_phase(self.s.premixed));
                        let locked = sel.lossless() && is_matrix(sel.layout);
                        if toggle(ui, "ES Pre-Mixed", &mut self.s.premixed, sel.can_premix(self.s.phase) && !locked) { self.refresh(p, sel); }
                    });
                }); }
                inner(ui, "Timecode Settings", |ui| self.timecode(ui, p));
                Frame::none().fill(readout_fill()).rounding(4.0).inner_margin(6.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ScrollArea::vertical().id_source("msgs").max_height(74.0).min_scrolled_height(74.0).auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                        for i in &self.issues { ui.label(RichText::new(&i.text).size(12.0).strong().color(red())); }
                        for m in &self.messages { ui.label(RichText::new(m).size(12.0).color(ink())); }
                    });
                });
                ui.horizontal(|ui| {
                    if button(ui, "Save To", true) { if let Some(f) = rfd::FileDialog::new().set_directory(&self.s.folder).pick_folder() { self.s.folder = f.display().to_string(); self.issues.clear(); } }
                    let w = ui.available_width() - 12.0;
                    let bad = self.bad("folder");
                    field(ui, &mut self.s.folder, w, true, bad);
                });
                ui.horizontal(|ui| {
                    caption(ui, "File Name:");
                    let (w, bad) = (ui.available_width() - 96.0, self.bad("name"));
                    if field(ui, &mut self.s.name, w, !p.folder_based, bad).lost_focus() { self.s.name = clean_name(&self.s.name); }
                    if atmos { readout(ui, ".eac3", 62.0); } else { combo(ui, "ext", &format!(".{}", self.s.ext()), 62.0, self.s.sel.dest != CD, |ui| {
                        ui.selectable_value(&mut self.s.raw_dts, false, format!(".{}", dest_ext(self.s.sel.dest)));
                        ui.selectable_value(&mut self.s.raw_dts, true, ".dts   (plain DTS, for other players)");
                    }); }
                });
                ui.horizontal(|ui| {
                    let jobs = queue.snapshot();
                    let done = jobs.iter().filter(|j| j.state.active()).map(|j| j.control.permille.load(std::sync::atomic::Ordering::Relaxed)).max().unwrap_or(0);
                    ui.add(ProgressBar::new(done as f32 / 1000.0).desired_width(ui.available_width() - 110.0).show_percentage());
                    let b = Button::new(RichText::new("ENCODE").strong().color(Color32::WHITE)).fill(Color32::from_rgb(0x2E, 0x7D, 0x3A)).rounding(18.0).min_size(vec2(96.0, 36.0));
                    if ui.add(b).clicked() { self.encode(p, queue, d); }
                });
            });
        });
        if self.s.sel != before { self.refresh(p, before); }
    }

    fn timecode(&mut self, ui: &mut Ui, p: &Prefs) {
        let on = !p.legacy && !self.s.atmos;
        ui.horizontal(|ui| {
            caption(ui, "TC Frame Rate:");
            let old = self.s.rate;
            combo(ui, "rate", self.s.rate.label(), 110.0, true, |ui| for r in ALL_RATES { ui.selectable_value(&mut self.s.rate, r, r.label()); });
            if self.s.rate != old { for t in [&mut self.s.start, &mut self.s.from, &mut self.s.to, &mut self.s.reference] { *t = tc::mask(t, self.s.rate); } }
            if toggle(ui, "Encode Entire File", &mut self.s.entire, true) && !self.s.entire {
                self.s.from = self.s.start.clone();
                self.s.to = self.end_time();
            }
        });
        let (rate, start, end) = (self.s.rate, self.bad("start"), self.end_time());
        let mut edited = false;
        Grid::new("tc").num_columns(4).spacing(vec2(10.0, 5.0)).show(ui, |ui| {
            caption(ui, "Start Time:");
            edited |= tc_field(ui, &mut self.s.start, rate, true, start);
            caption(ui, "End Time:");
            readout(ui, &end, 92.0);
            ui.end_row();
            let (a, b, part) = (self.bad("from"), self.bad("to"), !self.s.entire);
            caption(ui, "Encode From:");
            edited |= tc_field(ui, &mut self.s.from, rate, part, a);
            caption(ui, "Encode To:");
            edited |= tc_field(ui, &mut self.s.to, rate, part, b);
            ui.end_row();
        });
        ui.horizontal(|ui| {
            toggle(ui, "Enable Reference TC", &mut self.s.use_ref, on);
            caption(ui, "Reference TC:");
            let bad = self.bad("ref");
            edited |= tc_field(ui, &mut self.s.reference, rate, on && self.s.use_ref, bad);
        });
        if edited { self.issues.retain(|i| !["start", "from", "to", "ref"].contains(&i.field)); }
    }
    fn end_time(&self) -> String {
        let len = if self.s.entire { self.inputs.longest() } else { self.inputs.shortest() };
        tc::to_samples(&self.s.start, self.s.rate, self.s.sel.fs).map_or("--:--:--:--".into(), |t| tc::from_samples(t + len as i64, self.s.rate, self.s.sel.fs))
    }

    pub fn input_files(&mut self, ui: &mut Ui, p: &Prefs) {
        let names = self.names.clone();
        let mut clear = None;
        let mut pick = None;
        self.hot_row = None;
        panel(ui, "Input Files", |ui| {
            let wfile = (ui.available_width() - 330.0).max(120.0);
            Grid::new("files").num_columns(6).striped(false).spacing(vec2(6.0, 5.0)).show(ui, |ui| {
                for h in ["", "Files", "Ch", "Bw", "Fs", "Duration"] { caption(ui, h); }
                ui.end_row();
                for (i, n) in names.iter().enumerate() {
                    let slot = self.inputs.slots.get(i).cloned().flatten();
                    let col = if is_height(n) { good() } else { ink() };
                    ui.label(RichText::new(*n).strong().color(col));
                    let name = slot.as_ref().map_or(String::new(), |s| s.info.path.file_name().unwrap_or_default().to_string_lossy().to_string());
                    let empty_bad = slot.is_none() && self.bad("inputs");
                    let fill = if empty_bad { bad_fill() } else { field_fill() };
                    let b = ui.add_enabled(!p.folder_based, Button::new(RichText::new(fitted(ui, if name.is_empty() { "Click to choose, or drop a file" } else { &name }, wfile - 18.0))
                        .color(if name.is_empty() { note_ink() } else { ink() })).fill(fill).stroke(Stroke::new(1.0_f32, line())).min_size(vec2(wfile, 22.0)));
                    if b.clicked() { pick = Some(i); }
                    if ui.rect_contains_pointer(b.rect.expand2(vec2(40.0, 2.0))) { self.hot_row = Some(i); }
                    let b = if let Some(s) = &slot { b.on_hover_text(s.info.path.display().to_string()) } else { b };
                    b.context_menu(|ui| {
                        if ui.add_enabled(slot.is_some(), Button::new("Clear")).clicked() { clear = Some(Some(i)); ui.close_menu(); }
                        if ui.button("Clear All").clicked() { clear = Some(None); ui.close_menu(); }
                    });
                    let s = slot.as_ref();
                    readout(ui, s.map_or("", |s| s.side.label()), 18.0);
                    readout(ui, &s.map_or(String::new(), |s| s.info.bits.to_string()), 20.0);
                    readout(ui, &s.map_or(String::new(), |s| s.info.fs.to_string()), 46.0);
                    readout(ui, &s.map_or(String::new(), |s| s.info.duration()), 88.0);
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                let some = self.inputs.active().next().is_some();
                if button(ui, "Clear All", some) { clear = Some(None); }
                let gaps = some && self.inputs.slots.iter().any(|s| s.is_none());
                if button(ui, "Fill Empty Channels", gaps && !self.busy() && external::ffmpeg()) { self.todo.push(Todo::Fill); }
                if let Some(t) = self.working { ui.spinner(); note(ui, t); }
                if is_matrix(self.s.sel.layout) && self.s.premixed { note(ui, "Cs is already inside Ls and Rs (pre-mixed)"); }
                if p.folder_based { note(ui, "Press ENCODE to choose a folder of mono files"); }
            });
        });
        match clear { Some(Some(i)) => self.inputs.clear(i), Some(None) => self.inputs.slots.iter_mut().for_each(|s| *s = None), None => {} }
        if let Some(i) = pick {
            if let Some(f) = rfd::FileDialog::new().add_filter("Audio and video files", &import::EXTENSIONS).add_filter("All files", &["*"]).pick_file() { self.load_file(i, &f, p); }
        }
    }

    pub fn trouble(&self) -> String { self.issues.iter().map(|i| i.text.clone()).chain(self.messages.iter().cloned()).collect::<Vec<_>>().join("; ") }
    pub fn encode(&mut self, p: &Prefs, queue: &mut Queue, d: &mut Dialogs) {
        if self.busy() { return self.say("Please wait for the files to finish converting"); }
        self.messages.clear();
        if p.folder_based {
            if let Some(dir) = rfd::FileDialog::new().set_title("Choose the folder of mono files to encode").pick_folder() { self.batch = Some(folder::scan(&dir, &self.s, p)); }
            return;
        }
        self.issues = validate(&self.s, &self.inputs, p);
        if let Some(i) = self.issues.first() {
            if !["start", "from", "to", "ref", "inputs", "name", "folder", "dialnorm", "premixed"].contains(&i.field) { d.alert("The encode can't start", &i.text); }
            return;
        }
        let there = if self.s.atmos {
            if !external::ffmpeg() { return d.alert("Dolby Atmos", "Making Atmos needs FFmpeg, which isn't installed."); }
            vec![output_of(&self.request(p), self.kind())].into_iter().filter(|f| f.exists()).collect()
        } else { overwrite_targets(&self.s) };
        if there.is_empty() { self.queue_now(p, queue) } else { self.overwrite = Some(there); }
    }
    fn queue_now(&mut self, p: &Prefs, queue: &mut Queue) {
        let (r, k) = (self.request(p), self.kind());
        let out = output_of(&r, k);
        match queue.add(r, k, false) { Ok(_) => self.say(format!("{} added to the queue", out.display())), Err(e) => self.say(e) }
    }
    fn request(&self, p: &Prefs) -> Request { Request { settings: self.s.clone(), inputs: self.inputs.clone(), prefs: p.clone() } }
    fn kind(&self) -> Kind { if self.s.atmos { Kind::Atmos(self.s.atmos_kbps) } else { Kind::Encode } }

    fn windows(&mut self, ctx: &Context, p: &Prefs, queue: &mut Queue, d: &mut Dialogs) {
        if let Some(files) = self.overwrite.clone() {
            let mut close = false;
            Window::new("Replace existing files?").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                for f in &files { ui.label(f.display().to_string()); }
                ui.horizontal(|ui| {
                    if button(ui, "Replace", true) { self.queue_now(p, queue); close = true; }
                    if button(ui, "Cancel", true) { close = true; }
                });
            });
            if close { self.overwrite = None; }
        }
        if let Some(b) = self.batch.clone() {
            let mut close = false;
            Window::new("Proceed?").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.label(format!("{} complete set(s) of files found.", b.ready.len()));
                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for r in &b.ready {
                        let out = output_of(r, self.kind());
                        let over = if out.exists() { "  (replaces an existing file)" } else { "" };
                        ui.label(format!("  {}{over}", out.file_name().unwrap().to_string_lossy()));
                    }
                    for x in &b.problems { ui.label(RichText::new(format!("  {x}")).color(red())); }
                });
                ui.horizontal(|ui| {
                    if button(ui, "Proceed", !b.ready.is_empty()) {
                        self.batch_ids.clear();
                        for r in b.ready.clone() { match queue.add(r, self.kind(), true) { Ok(id) => self.batch_ids.push(id), Err(e) => { d.alert("Folder-based encode", &e); break; } } }
                        self.batch_done = self.batch_ids.is_empty();
                        close = true;
                    }
                    if button(ui, "Cancel", true) { close = true; }
                });
            });
            if close { self.batch = None; }
        }
        // When the last job of a batch ends, its summary opens.
        if !self.batch_done {
            let jobs: Vec<_> = queue.snapshot().into_iter().filter(|j| self.batch_ids.contains(&j.id)).collect();
            if jobs.iter().all(|j| j.state.finished()) {
                self.batch_done = true;
                if let Some(j) = jobs.first() { let _ = std::fs::write(j.output().with_file_name("folder_encode_summary.txt"), folder::summary(&jobs)); }
                d.batch = Some(jobs);
            }
        }
        if self.aaf_open { self.aaf_window(ctx); }
    }

    // ---------- Bitstream ----------
    fn bitstream(&mut self, ui: &mut Ui, d: &mut Dialogs) {
        let bd2 = self.s.sel.dest == BD2;
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.add_enabled_ui(bd2, |ui| panel(ui, "DTS Express Secondary Audio Mixing Metadata", |ui| {
                let layout = self.s.sel.layout;
                let x = &mut self.s.secondary;
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        caption(ui, "Primary Audio\nAttenuation (Static)");
                        fader(ui, &mut x.attenuation, INF, "dBFS", 110.0, bd2, None);
                        Grid::new("fades").show(ui, |ui| {
                            for (t, v) in [("Fade Down", &mut x.fade_down), ("Fade Up", &mut x.fade_up)] {
                                caption(ui, t);
                                combo(ui, t, &format!("{v:.1} s"), 70.0, bd2, |ui| for k in 0..=18 { let s = k as f32 * 0.5; ui.selectable_value(v, s, format!("{s:.1} s")); });
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        caption(ui, "Mono Secondary Audio -\nChannel Output Mapping");
                        ui.horizontal(|ui| for (k, n) in ["L", "R", "C", "LFE", "Ls", "Rs"].iter().enumerate() { fader(ui, &mut x.map[k], INF, n, 110.0, bd2 && layout == 1, None); });
                        if layout != 1 { note(ui, "Used with the 1.0 layout only"); }
                        else if x.map.iter().all(|v| *v <= -60.5) { ui.label(RichText::new("At least one fader must be above -INF").color(red())); }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    toggle(ui, "Embed AAF Metadata", &mut x.use_aaf, bd2);
                    if button(ui, "AAF File", bd2 && x.use_aaf) {
                        if let Some(f) = rfd::FileDialog::new().add_filter("AAF", &["aaf"]).pick_file() {
                            match StubAaf.tracks(&f) { Ok(t) => { x.aaf_tracks = t; x.aaf_file = f.display().to_string(); } Err(e) => d.alert("AAF file", &e) }
                        }
                    }
                    readout(ui, &x.aaf_file, 140.0);
                    if button(ui, "Select AAF Tracks", bd2 && x.use_aaf && !x.aaf_tracks.is_empty()) { self.aaf_open = true; }
                });
                let (a, b) = x.aaf_summary(layout);
                inner(ui, "AAF Automation Use Summary", |ui| {
                    ui.label(RichText::new(format!("Primary Audio Attenuation: {a}\nSecondary Audio Panning: {b}")).color(inner_ink()));
                });
                if x.use_aaf { note(ui, "Automation inside AAF files isn't read yet; tracks are placeholders."); }
            }));
            let ui = &mut c[1];
            let bd = self.s.sel.dest == BD;
            ui.add_enabled_ui(bd, |ui| panel(ui, "Seamless Branching", |ui| {
                ui.horizontal(|ui| {
                    let mut single = !self.s.use_csv;
                    if toggle(ui, "Single Clip", &mut single, bd) { self.s.use_csv = false; }
                    toggle(ui, "Use CSV Branch Points", &mut self.s.use_csv, bd);
                });
                ui.horizontal(|ui| {
                    if button(ui, "CSV File", bd && self.s.use_csv) { if let Some(f) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() { self.s.csv = f.display().to_string(); } }
                    readout(ui, &self.s.csv, 300.0);
                });
                if self.s.use_csv && !self.s.csv.is_empty() {
                    match read_branches(Path::new(&self.s.csv), self.s.rate) { Ok(v) => note(ui, &format!("{} branch points", v.len())), Err(e) => { ui.label(RichText::new(e).color(red())); } }
                }
            }));
            ui.add_enabled_ui(matches!(self.s.sel.dest, BD | BD2), |ui| panel(ui, "Program Info", |ui| {
                ui.add(TextEdit::multiline(&mut self.s.program_info).desired_rows(6).desired_width(f32::INFINITY).char_limit(2000));
                ui.label(RichText::new(format!("{} / 2000", self.s.program_info.chars().count())).size(11.0));
            }));
            let can = self.s.can_remap();
            panel(ui, "7.1 Wide Processing", |ui| {
                ui.horizontal(|ui| if toggle(ui, "Remap Mode", &mut self.s.remap, can) {
                    if self.s.remap { self.s.downmix.wide_preset() } else { self.s.downmix.reset51(self.s.sel.layout) }
                });
                note(ui, "Sends Lw/Rw layouts out as 7.1 with side and rear surrounds, with a fixed 5.1 downmix.");
            });
        });
    }
    fn aaf_window(&mut self, ctx: &Context) {
        let mut open = true;
        Window::new("AAF Metadata Settings").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let mono = self.s.sel.layout == 1;
            let x = &mut self.s.secondary;
            let pick = |ui: &mut Ui, id: &str, v: &mut Option<usize>, tracks: &[String], on: bool| {
                let t = v.and_then(|i| tracks.get(i)).cloned().unwrap_or("None".into());
                combo(ui, id, &t, 130.0, on, |ui| { ui.selectable_value(v, None, "None"); for (i, t) in tracks.iter().enumerate() { ui.selectable_value(v, Some(i), t); } });
            };
            let tracks = x.aaf_tracks.clone();
            caption(ui, "Primary Audio Attenuation");
            pick(ui, "aaf_att", &mut x.aaf_attenuation, &tracks, true);
            ui.separator();
            caption(ui, "Secondary Audio Panning");
            Grid::new("aafpan").show(ui, |ui| for (k, n) in ["L", "R", "C", "LFE", "Ls", "Rs"].iter().enumerate() {
                caption(ui, n);
                pick(ui, n, &mut x.aaf_pan[k], &tracks, mono);
                toggle(ui, "Enable", &mut x.aaf_pan_on[k], mono);
                ui.end_row();
            });
            if button(ui, "Submit", true) { self.aaf_open = false; }
        });
        if !open { self.aaf_open = false; }
    }

    // ---------- Downmix ----------
    fn downmix(&mut self, ui: &mut Ui, p: &Prefs, queue: &mut Queue, d: &mut Dialogs) {
        let (sel, layout) = (self.s.sel, self.s.sel.layout);
        let five = sel.downmix51_active() && !self.s.remap;
        let extras = Downmix::extras(layout);
        let side_names = if matches!(layout, 24 | 31) { ["Lss", "Rss"] } else { ["Ls", "Rs"] };
        ui.horizontal_top(|ui| {
            let wide = ui.available_width() - 190.0;
            ui.vertical(|ui| {
                ui.set_width(wide);
                panel(ui, "Downmix to 5.1", |ui| ui.horizontal(|ui| for k in 0..6 {
                    let name = ["L", "R", "C", "LFE", side_names[0], side_names[1]][k];
                    let m = &mut self.s.downmix;
                    let on = five && !(name == "LFE" && layout == 24) && !m.legacy_matrix;
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.0;
                            fader(ui, &mut m.to51[k][0], -6.0, name, 110.0, on, None);
                            let [f0, f1] = &mut m.flip51[k];
                            for (j, f) in [f0, f1].into_iter().enumerate() { if let Some(e) = extras.get(j) { fader(ui, &mut m.to51[k][1 + j], INF, e, 110.0, on && !is_discrete6(layout), Some(f)); } }
                        });
                        caption(ui, &format!("Downmix {name}"));
                    });
                }));
                let on2 = sel.downmix20_active() && !self.s.core9624;
                let m = &mut self.s.downmix;
                panel(ui, "Downmix to 2.0", |ui| ui.horizontal(|ui| for (k, n) in ["Left In", "Right In", "Center In", "LFE In", "Ls In", "Rs In"].iter().enumerate() {
                    ui.vertical(|ui| {
                        caption(ui, n);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 1.0;
                            for s in 0..2 { fader(ui, &mut m.to20[k][s], INF, ["L", "R"][s], 100.0, on2 && m.enable20, Some(&mut m.flip20[k][s])); }
                        });
                    });
                    ui.add_space(14.0);
                }));
            });
            ui.vertical(|ui| {
                ui.add_space(20.0);
                let w = 168.0;
                if wide_button(ui, "Reset Downmix to\n5.1 Settings", five, w) { self.s.downmix.reset51(layout); }
                toggle(ui, "Use Legacy Matrix", &mut self.s.downmix.legacy_matrix, five);
                ui.add_space(16.0);
                let on2 = sel.downmix20_active() && !self.s.core9624;
                if toggle(ui, "Enable Downmix to 2.0", &mut self.s.downmix.enable20, on2) && !self.s.downmix.enable20 { self.s.downmix.embed = false; }
                if wide_button(ui, "Reset Downmix to\n2.0 Settings", on2 && self.s.downmix.enable20, w) { self.s.downmix.reset20(); }
                let en = self.s.downmix.enable20;
                toggle(ui, "Embed Downmix", &mut self.s.downmix.embed, en);
                ui.add_space(16.0);
                if wide_button(ui, "Save Settings", true, w) { save_downmix(&self.s, d); }
                if wide_button(ui, "Recall Settings", true, w) { load_downmix(&mut self.s, d); }
                if wide_button(ui, "Saturation Check", true, w) {
                    self.issues = validate(&self.s, &self.inputs, p);
                    match self.issues.first() {
                        Some(i) => d.alert("Saturation check", &i.text),
                        None => if let Err(e) = queue.add(Request { settings: self.s.clone(), inputs: self.inputs.clone(), prefs: p.clone() }, Kind::Saturation, false) { d.alert("Saturation check", &e) },
                    }
                }
            });
        });
    }

    // ---------- queue ----------
    pub fn queue_ui(&mut self, ui: &mut Ui, q: &mut Queue, d: &mut Dialogs) {
        let jobs = q.snapshot();
        self.picked.retain(|id| jobs.iter().any(|j| j.id == *id));
        ui.horizontal(|ui| {
            caption(ui, &format!("Encode Queue  ({} of {})", jobs.len(), crate::queue::LIMIT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done: Vec<PathBuf> = jobs.iter().filter(|j| self.picked.contains(&j.id) && matches!(j.state, State::Completed | State::Passed) && j.kind != Kind::Saturation).map(|j| j.output()).collect();
                if button(ui, "Add to Muxer", !done.is_empty()) { d.to_muxer.extend(done); }
                if button(ui, "Clear All Complete", jobs.iter().any(|j| j.state.finished())) { q.clear_complete(); }
                if button(ui, "Clear", self.picked.iter().any(|id| jobs.iter().any(|j| j.id == *id && !j.state.active()))) { q.clear(&self.picked); }
                let live: Vec<u32> = self.picked.iter().copied().filter(|id| jobs.iter().any(|j| j.id == *id && !j.state.finished())).collect();
                if button(ui, "Cancel", !live.is_empty()) { for id in live { q.cancel(id); } }
                let one = if let [id] = self.picked[..] { Some(id) } else { None };
                if button(ui, "Down", one.is_some_and(|id| q.can_move(id, false))) { q.shift(one.unwrap(), false); }
                if button(ui, "Up", one.is_some_and(|id| q.can_move(id, true))) { q.shift(one.unwrap(), true); }
            });
        });
        Frame::none().fill(readout_fill()).rounding(4.0).inner_margin(4.0).show(ui, |ui| ScrollArea::vertical().id_source("jobs").auto_shrink(false).show(ui, |ui| {
            if jobs.is_empty() { note(ui, "No jobs yet. Load your files and press ENCODE."); }
            for (n, j) in jobs.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("i").on_hover_text("Show this job's log").clicked() { d.show_text(&j.title(), &j.log); }
                    let on = self.picked.contains(&j.id);
                    let r = ui.selectable_label(on, format!("{:>2}.  {}{}", n + 1, j.title(), if j.folder { "   (folder)" } else { "" })).on_hover_text(j.output().display().to_string());
                    if r.clicked() {
                        if ui.input(|i| i.modifiers.command || i.modifiers.shift) { if on { self.picked.retain(|x| *x != j.id) } else { self.picked.push(j.id) } } else { self.picked = vec![j.id]; }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let col = match j.state { State::Passed | State::Completed => good(), State::Failed | State::Error => red(), State::InProgress | State::Verifying => info(), _ => ink() };
                        ui.add_sized(vec2(90.0, 16.0), Label::new(RichText::new(j.state.label()).strong().color(col)));
                        if j.state.active() { ui.add(ProgressBar::new(j.control.permille.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0).desired_width(160.0)); }
                    });
                });
            }
        }));
    }
}

pub fn atmos_rates(ui: &mut Ui, kbps: &mut u32) {
    combo(ui, "atmos_kbps", &kbps.to_string(), 120.0, true, |ui| for k in [1024, 768, 640, 576, 448, 384] { ui.selectable_value(kbps, k, k.to_string()); });
}
fn downmix_active(s: &EncoderSettings, p: &Prefs) -> bool { !s.atmos && s.sel.downmix_active(p.legacy) }
fn bitstream_active(s: &EncoderSettings, p: &Prefs) -> bool { !p.legacy && !s.atmos && (matches!(s.sel.dest, BD | BD2) || s.can_remap()) }

pub fn save_downmix(s: &EncoderSettings, d: &mut Dialogs) {
    if let Some(f) = rfd::FileDialog::new().add_filter("Downmix settings", &["dtshddmx"]).set_file_name("DTSENC.dtshddmx").save_file() {
        if let Err(e) = s.downmix.save(&f) { d.alert("Save Downmix Settings", &e); }
    }
}
pub fn load_downmix(s: &mut EncoderSettings, d: &mut Dialogs) {
    if let Some(f) = rfd::FileDialog::new().add_filter("Downmix settings", &["dtshddmx"]).pick_file() {
        match Downmix::load(&f) {
            Ok(x) => { s.downmix = x; let sel = s.sel; s.tidy(false, true, sel); }
            Err(e) => d.alert("Load Downmix Settings", &e),
        }
    }
}
impl Encoder {
    pub fn save_settings(&self, d: &mut Dialogs) {
        if let Some(f) = rfd::FileDialog::new().add_filter("Encoder settings", &["dtshdsettings"]).set_file_name("DTSENC.dtshdsettings").save_file() {
            if let Err(e) = self.s.save(&f) { d.alert("Save Encoder Settings", &e); }
        }
    }
    pub fn load_settings(&mut self, p: &Prefs, d: &mut Dialogs) {
        if let Some(f) = rfd::FileDialog::new().add_filter("Encoder settings", &["dtshdsettings"]).pick_file() {
            match EncoderSettings::load(&f) {
                Ok(x) => { self.s = x; let sel = self.s.sel; self.refresh(&Prefs { all71: true, ..p.clone() }, sel); }
                Err(e) => d.alert("Load Encoder Settings", &e),
            }
        }
    }
}
