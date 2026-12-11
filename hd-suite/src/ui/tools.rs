//! StreamTools: nine tools on finished streams.
use super::theme::*;
use super::Dialogs;
use crate::container::Stream;
use crate::encode::{self, Control};
use crate::pbr::{self, Pbr};
use crate::streamtools as st;
use crate::timecode::{self as tc, FrameRate, ALL_RATES};
use eframe::egui::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const TOOLS: [&str; 9] = ["JOIN/REPLACE", "APPEND", "TRIM", "SPLIT", "RESTRIPE", "ADD SILENCE", "FILE INFO", "VERIFY", "PBR ANALYSIS"];

/// One loaded stream with its editable times.
#[derive(Clone, Default)]
struct Row { stream: Option<Stream>, error: String, from: String, to: String }
impl Row {
    fn load(&mut self, p: &Path) {
        match Stream::open(p) {
            Ok(s) => { self.error.clear(); (self.from, self.to) = (s.meta.tc_start(), s.meta.tc_end()); self.stream = Some(s); }
            Err(e) => { self.stream = None; self.error = e; }
        }
    }
    fn rate(&self) -> FrameRate { self.stream.as_ref().map_or(FrameRate::F24, |s| s.meta.rate) }
}
#[derive(Default)]
struct Verdict { path: PathBuf, text: String, ok: Option<bool> }
enum Out { Text(Result<String, String>), Graph(Result<(Pbr, PathBuf), String>), Verdicts }

pub struct Tools {
    pub tool: usize, rows: Vec<Vec<Row>>, outs: [String; 11], status: (String, bool),
    task: Arc<Mutex<Option<Out>>>, busy: bool, control: Arc<Control>,
    replace: bool, count: usize, at: String, to: String,
    rate: FrameRate, start: String, sa: String, sb: String, use_c: bool, sc: String,
    info: String, verdicts: Arc<Mutex<Vec<Verdict>>>, pub graph: Graph,
}
impl Default for Tools {
    fn default() -> Self {
        let z = || "00:00:00:00".to_string();
        Tools { tool: 0, rows: vec![vec![Row::default(); 8]; 9], outs: Default::default(), status: Default::default(), task: Arc::default(), busy: false, control: Arc::default(),
            replace: false, count: 2, at: z(), to: z(), rate: FrameRate::F23976, start: z(), sa: z(), sb: z(), use_c: false, sc: z(), info: String::new(), verdicts: Arc::default(), graph: Graph::default() }
    }
}

impl Tools {
    fn run(&mut self, ctx: &Context, f: impl FnOnce(&Control) -> Out + Send + 'static) {
        if self.busy { return; }
        self.busy = true;
        self.status = ("Working...".into(), true);
        self.control = Arc::default();
        let (slot, ctx, c) = (self.task.clone(), ctx.clone(), self.control.clone());
        std::thread::spawn(move || {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&c))).unwrap_or_else(|_| Out::Text(Err("The tool stopped unexpectedly".into())));
            *slot.lock().unwrap() = Some(out);
            ctx.request_repaint();
        });
    }
    pub fn show(&mut self, ctx: &Context, d: &mut Dialogs) {
        let done = self.task.lock().unwrap().take();
        if let Some(o) = done {
            self.busy = false;
            self.status = match o {
                Out::Text(Ok(t)) => (t, true),
                Out::Text(Err(e)) => (e, false),
                Out::Verdicts => ("Verification finished".into(), true),
                Out::Graph(Err(e)) => (e, false),
                Out::Graph(Ok((p, f))) => { let t = format!("Saved {}", f.display()); self.graph.set(p); (t, true) }
            };
        }
        TopBottomPanel::top("tools_top").frame(Frame::none().fill(bg()).inner_margin(8.0)).show_separator_line(false).show(ctx, |ui| ui.horizontal_wrapped(|ui| {
            for (i, t) in TOOLS.iter().enumerate() { if tab(ui, t, self.tool == i, !self.busy) { self.tool = i; self.status = Default::default(); } }
        }));
        TopBottomPanel::bottom("tools_status").frame(Frame::none().fill(bg()).inner_margin(8.0)).show_separator_line(false).show(ctx, |ui| {
            Frame::none().fill(readout_fill()).rounding(4.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if self.busy {
                        ui.spinner();
                        ui.add(ProgressBar::new(self.control.permille.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0).desired_width(120.0));
                        if button(ui, "Cancel", true) { self.control.cancel.store(true, std::sync::atomic::Ordering::Relaxed); }
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    ui.add(Label::new(RichText::new(if self.status.0.is_empty() { "Ready" } else { &self.status.0 }).color(if self.status.1 || self.status.0.is_empty() { ink() } else { red() })).wrap(true));
                });
            });
        });
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for p in dropped { self.drop_file(ctx, &p); }
        CentralPanel::default().frame(Frame::none().fill(bg()).inner_margin(8.0)).show(ctx, |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tool {
            0 => self.join(ui), 1 => self.append(ui), 2 => self.trim(ui), 3 => self.split(ui), 4 => self.restripe(ui),
            5 => self.silence(ui), 6 => self.file_info(ui, d), 7 => self.verify(ui, d), _ => self.pbr(ui),
        }));
    }
    fn drop_file(&mut self, ctx: &Context, p: &Path) {
        match self.tool {
            7 => self.add_verify(ctx, vec![p.to_path_buf()]),
            6 | 8 => self.loaded(0, p),
            t => {
                let n = match t { 0 => 2, 1 => self.count, _ => 1 };
                let i = (0..n).find(|i| self.rows[t][*i].stream.is_none()).unwrap_or(0);
                self.loaded(i, p);
            }
        }
    }
    /// Loads a file into a row of the current tool, with sensible starting times.
    pub fn loaded(&mut self, i: usize, p: &Path) {
        let t = self.tool;
        let row = &mut self.rows[t][i];
        row.load(p);
        if t == 6 && row.stream.is_none() {
            // Dolby and other files that aren't DTS streams.
            if let Some(x) = crate::external::ffprobe(p) { self.info = format!("File: {}\n{}", p.display(), x.text()); self.status = Default::default(); row.error = p.display().to_string(); return; }
        }
        self.status = (row.error.clone(), false);
        if let Some(s) = row.stream.clone() {
            let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let name = |x: &str| p.with_file_name(format!("{stem}_{x}.dtshd")).display().to_string();
            match t {
                0 if i == 0 => { self.outs[0] = name("joined"); self.at = s.meta.tc_start(); self.to = s.meta.tc_end(); }
                1 if i == 0 => self.outs[1] = name("appended"),
                2 => self.outs[2] = name("trimmed"),
                3 => { self.outs[3] = name("part1"); self.outs[9] = name("part2"); self.at = s.meta.tc((s.meta.start + s.meta.end()) / 2); }
                4 => { self.outs[4] = name("restriped"); self.rate = s.meta.rate; self.start = s.meta.tc_start(); }
                5 => { self.outs[5] = name("silence"); self.sc = s.meta.tc_start(); for x in [&mut self.sa, &mut self.sb] { *x = tc::mask(x, s.meta.rate); } }
                6 => self.info = s.info(),
                _ => {}
            }
        }
    }
    fn file_row(&mut self, ui: &mut Ui, i: usize, label: &str) {
        let t = self.tool;
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.add_sized(vec2(100.0, 20.0), Label::new(RichText::new(label).strong()));
            if button(ui, "Browse", !self.busy) {
                let all = ["dtshd", "cpt", "wav", "dts", "thd", "truehd", "eac3", "ec3", "ac3", "mka", "mkv", "mp4", "m2ts"];
                pick = rfd::FileDialog::new().add_filter("DTS streams", if t < 6 { &all[..1] } else { &all }).add_filter("All files", &["*"]).pick_file();
            }
            let r = &self.rows[t][i];
            readout(ui, &r.stream.as_ref().map_or(r.error.clone(), |s| s.path.display().to_string()), (ui.available_width() - 340.0).max(150.0));
            let (a, b) = r.stream.as_ref().filter(|s| s.is_dtshd() && !s.foreign).map_or((String::new(), String::new()), |s| (s.meta.tc_start(), s.meta.tc_end()));
            caption(ui, "TC Start");
            readout(ui, &a, 80.0);
            caption(ui, "TC End");
            readout(ui, &b, 80.0);
        });
        if let Some(s) = &self.rows[t][i].stream {
            ui.horizontal(|ui| { ui.add_space(110.0); note(ui, &format!("{}   {}", if s.foreign { "Made by another encoder".into() } else { s.meta.badge() }, if s.foreign { "" } else { crate::formats::layout(s.meta.layout).label })); });
        }
        if let Some(p) = pick { self.loaded(i, &p); }
    }
    fn out_row(&mut self, ui: &mut Ui, k: usize, label: &str) {
        ui.horizontal(|ui| {
            ui.add_sized(vec2(100.0, 20.0), Label::new(RichText::new(label).strong()));
            if button(ui, "Save To", !self.busy) { if let Some(f) = rfd::FileDialog::new().add_filter("DTS-HD stream", &["dtshd"]).save_file() { self.outs[k] = f.with_extension("dtshd").display().to_string(); } }
            let w = ui.available_width() - 12.0;
            field(ui, &mut self.outs[k], w, true, false);
        });
    }
    /// Runs an edit on the loaded rows, writing to one output.
    fn process(&mut self, ui: &mut Ui, ready: bool, job: impl FnOnce(&Path, &Path) -> Result<String, String> + Send + 'static) {
        ui.add_space(6.0);
        if wide_button(ui, "PROCESS", ready && !self.busy, 120.0) {
            let t = self.tool;
            let mut o = PathBuf::from(self.outs[t].trim());
            let mut o2 = PathBuf::from(self.outs[9].trim());
            if o.as_os_str().is_empty() || (t == 3 && o2.as_os_str().is_empty()) { self.status = ("Please choose where to save".into(), false); return; }
            for p in [&mut o, &mut o2] { if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("dtshd")) { let mut x = p.as_os_str().to_owned(); x.push(".dtshd"); *p = x.into(); } }
            let exists: Vec<&PathBuf> = [&o, &o2].into_iter().take(if t == 3 { 2 } else { 1 }).filter(|p| p.exists()).collect();
            if !exists.is_empty() {
                let yes = rfd::MessageDialog::new().set_title("Replace existing file?").set_description(format!("{} already exists. Replace it?", exists[0].display()))
                    .set_buttons(rfd::MessageButtons::YesNo).show() == rfd::MessageDialogResult::Yes;
                if !yes { return; }
            }
            let ctx = ui.ctx().clone();
            self.run(&ctx, move |_| Out::Text(job(&o, &o2)));
        }
    }
    fn stream(&self, i: usize) -> Option<Stream> { self.rows[self.tool][i].stream.clone() }

    fn join(&mut self, ui: &mut Ui) {
        panel(ui, "Join two streams, or replace part of one with another", |ui| {
            ui.horizontal(|ui| {
                let mut j = !self.replace;
                if toggle(ui, "Join", &mut j, true) { self.replace = false; }
                toggle(ui, "Replace", &mut self.replace, true);
            });
            self.file_row(ui, 0, "Encode 1");
            self.file_row(ui, 1, "Encode 2");
            let rate = self.rows[0][0].rate();
            ui.horizontal(|ui| {
                caption(ui, if self.replace { "Replace From:" } else { "Join Time:" });
                tc_field(ui, &mut self.at, rate, true, false);
                if self.replace { caption(ui, "Replace To:"); tc_field(ui, &mut self.to, rate, true, false); }
            });
            self.out_row(ui, 0, "Output");
            note(ui, "Both streams need the same Reference TC and at least 1 second of identical audio on each side of the join.");
            let (a, b, at, to, rep) = (self.stream(0), self.stream(1), self.at.clone(), self.to.clone(), self.replace);
            self.process(ui, a.is_some() && b.is_some(), move |o, _| {
                let (a, b) = (a.unwrap(), b.unwrap());
                let x = st::at(&a.meta, &at)?;
                if rep { st::replace(&a, &b, x, st::at(&a.meta, &to)?, o) } else { st::join(&a, &b, x, o) }
            });
        });
    }
    fn append(&mut self, ui: &mut Ui) {
        panel(ui, "Append 2 to 8 streams, one after another", |ui| {
            for i in 0..self.count {
                self.file_row(ui, i, &format!("Encode {}", i + 1));
                let rate = self.rows[1][i].rate();
                let on = self.rows[1][i].stream.is_some();
                ui.horizontal(|ui| {
                    ui.add_space(110.0);
                    let r = &mut self.rows[1][i];
                    caption(ui, "Edit Start");
                    tc_field(ui, &mut r.from, rate, on, false);
                    caption(ui, "Edit End");
                    tc_field(ui, &mut r.to, rate, on, false);
                    if on && button(ui, "Remove", true) { *r = Row::default(); }
                });
            }
            ui.horizontal(|ui| {
                if button(ui, "Add another", self.count < 8) { self.count += 1; }
                if button(ui, "Fewer", self.count > 2) { self.count -= 1; self.rows[1][self.count] = Row::default(); }
            });
            self.out_row(ui, 1, "Output");
            note(ui, "Frames are kept whole, so streams after the first can drift slightly from their timecode.");
            let rows: Vec<Row> = self.rows[1][..self.count].iter().filter(|r| r.stream.is_some()).cloned().collect();
            let ready = rows.len() >= 2;
            self.process(ui, ready, move |o, _| {
                let mut v = vec![];
                for r in rows {
                    let s = r.stream.unwrap();
                    // An untouched end keeps every last frame.
                    let to = if r.to == s.meta.tc_end() { s.meta.end() } else { st::at(&s.meta, &r.to)? };
                    let from = st::at(&s.meta, &r.from)?;
                    v.push((s, from, to));
                }
                st::append(&v, o)
            });
        });
    }
    fn trim(&mut self, ui: &mut Ui) {
        panel(ui, "Trim: keep only the part between two times", |ui| {
            self.file_row(ui, 0, "Input");
            let rate = self.rows[2][0].rate();
            ui.horizontal(|ui| {
                let r = &mut self.rows[2][0];
                caption(ui, "Trim Start:");
                tc_field(ui, &mut r.from, rate, r.stream.is_some(), false);
                caption(ui, "Trim End:");
                tc_field(ui, &mut r.to, rate, r.stream.is_some(), false);
            });
            self.out_row(ui, 2, "Output");
            let r = self.rows[2][0].clone();
            self.process(ui, r.stream.is_some(), move |o, _| {
                let s = r.stream.unwrap();
                st::trim(&s, st::at(&s.meta, &r.from)?, st::at(&s.meta, &r.to)?, o)
            });
        });
    }
    fn split(&mut self, ui: &mut Ui) {
        panel(ui, "Split one stream into two", |ui| {
            self.file_row(ui, 0, "Input");
            let rate = self.rows[3][0].rate();
            ui.horizontal(|ui| { caption(ui, "Split At:"); tc_field(ui, &mut self.at, rate, true, false); });
            self.out_row(ui, 3, "First part");
            self.out_row(ui, 9, "Second part");
            note(ui, "The cut falls on the nearest stream frame.");
            let (s, at) = (self.stream(0), self.at.clone());
            self.process(ui, s.is_some(), move |a, b| { let s = s.unwrap(); st::split(&s, st::at(&s.meta, &at)?, a, b) });
        });
    }
    fn restripe(&mut self, ui: &mut Ui) {
        panel(ui, "Restripe: give a stream a new start time or frame rate", |ui| {
            self.file_row(ui, 0, "Input");
            ui.horizontal(|ui| {
                caption(ui, "New TC Start:");
                tc_field(ui, &mut self.start, self.rate, true, false);
                caption(ui, "Frame Rate:");
                let old = self.rate;
                combo(ui, "rs_rate", self.rate.label(), 110.0, true, |ui| for r in ALL_RATES { ui.selectable_value(&mut self.rate, r, r.label()); });
                if old != self.rate { self.start = tc::mask(&self.start, self.rate); }
                let end = self.rows[4][0].stream.as_ref().and_then(|s| tc::to_samples(&self.start, self.rate, s.meta.fs).ok().map(|x| tc::from_samples(x + s.meta.samples as i64, self.rate, s.meta.fs)));
                caption(ui, "New TC End:");
                readout(ui, &end.unwrap_or_default(), 90.0);
            });
            self.out_row(ui, 4, "Output");
            ui.label(RichText::new("Caution: restriping drops sync with the old timecode, and Join can't keep sync with a restriped stream.").color(red()));
            let (s, start, rate) = (self.stream(0), self.start.clone(), self.rate);
            self.process(ui, s.is_some(), move |o, _| st::restripe(&s.unwrap(), &start, rate, o));
        });
    }
    fn silence(&mut self, ui: &mut Ui) {
        panel(ui, "Add silence before and after a primary audio stream", |ui| {
            self.file_row(ui, 0, "Input");
            let rate = self.rows[5][0].rate();
            Grid::new("sil").spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                caption(ui, "A   Silence before");
                tc_field(ui, &mut self.sa, rate, true, false);
                caption(ui, "B   Silence after");
                tc_field(ui, &mut self.sb, rate, true, false);
                ui.end_row();
                toggle(ui, "C   New TC Start", &mut self.use_c, true);
                tc_field(ui, &mut self.sc, rate, self.use_c, false);
                caption(ui, "D   New TC End");
                let end = self.stream(0).and_then(|s| st::silence_end(&s.meta, &self.sa, &self.sb, self.use_c.then_some(self.sc.as_str())));
                readout(ui, &end.unwrap_or_default(), 90.0);
                ui.end_row();
            });
            self.out_row(ui, 5, "Output");
            let (s, a, b, c) = (self.stream(0), self.sa.clone(), self.sb.clone(), self.use_c.then(|| self.sc.clone()));
            self.process(ui, s.is_some(), move |o, _| st::add_silence(&s.unwrap(), &a, &b, c.as_deref(), o));
        });
    }
    fn report(ui: &mut Ui, text: &str, height: f32) {
        Frame::none().fill(field_fill()).stroke(Stroke::new(1.0_f32, line())).inner_margin(8.0).show(ui, |ui| ScrollArea::both().id_source("report").max_height(height).min_scrolled_height(height).auto_shrink(false).show(ui, |ui| {
            ui.add(Label::new(RichText::new(text).monospace().color(ink())).selectable(true).wrap(false));
        }));
    }
    fn export(ui: &mut Ui, text: &str, name: &str, d: &mut Dialogs) {
        ui.horizontal(|ui| {
            if button(ui, "Copy", !text.is_empty()) { ui.ctx().copy_text(text.to_string()); }
            if button(ui, "Save To File", !text.is_empty()) {
                if let Some(f) = rfd::FileDialog::new().add_filter("Text", &["txt"]).set_file_name(name).save_file() { if let Err(e) = std::fs::write(f, text) { d.alert("Save To File", &e.to_string()); } }
            }
        });
    }
    fn file_info(&mut self, ui: &mut Ui, d: &mut Dialogs) {
        panel(ui, "File Info", |ui| {
            self.file_row(ui, 0, "Input");
            ui.horizontal(|ui| {
                Self::export(ui, &self.info, "file_info.txt", d);
                let s = self.stream(0);
                if button(ui, "Save As DTS", s.is_some() && !self.busy) {
                    let s = s.unwrap();
                    if let Some(f) = rfd::FileDialog::new().add_filter("DTS", &["dts"]).set_file_name(format!("{}.dts", s.path.file_stem().unwrap_or_default().to_string_lossy())).save_file() {
                        let f = f.with_extension("dts");
                        let ctx = ui.ctx().clone();
                        self.run(&ctx, move |_| Out::Text(s.save_dts(&f).map(|_| format!("Saved {}", f.display()))));
                    }
                }
            });
            let h = (ui.available_height() - 40.0).max(260.0);
            Self::report(ui, &self.info, h);
        });
    }
    fn add_verify(&mut self, ctx: &Context, files: Vec<PathBuf>) {
        let list = self.verdicts.clone();
        if self.busy || files.is_empty() { return; }
        self.run(ctx, move |c| {
            let from = { let mut l = list.lock().unwrap(); let n = l.len(); l.extend(files.iter().map(|p| Verdict { path: p.clone(), ..Default::default() })); n };
            for (i, f) in files.iter().enumerate() {
                let (text, ok) = encode::verify(f, c);
                let mut l = list.lock().unwrap();
                l[from + i].text = text;
                l[from + i].ok = Some(ok);
                if c.cancel.load(std::sync::atomic::Ordering::Relaxed) { break; }
            }
            Out::Verdicts
        });
    }
    fn verify(&mut self, ui: &mut Ui, d: &mut Dialogs) {
        panel(ui, "Verify every frame of one or more files", |ui| {
            ui.horizontal(|ui| {
                if button(ui, "Add Files and Verify", !self.busy) {
                    let f = rfd::FileDialog::new().add_filter("DTS and Dolby streams", &["dtshd", "cpt", "wav", "dts", "thd", "truehd", "eac3", "ec3", "ac3"]).pick_files().unwrap_or_default();
                    let ctx = ui.ctx().clone();
                    self.add_verify(&ctx, f);
                }
                if button(ui, "Clear", !self.busy) { self.verdicts.lock().unwrap().clear(); }
            });
            let l = self.verdicts.lock().unwrap();
            for v in l.iter() {
                let (t, c) = match v.ok { None => ("checking...", ink()), Some(true) => ("PASSED", good()), Some(false) => ("FAILED", red()) };
                ui.label(RichText::new(format!("{t}   {}", v.path.display())).strong().color(c));
            }
            let text: String = l.iter().map(|v| v.text.as_str()).collect::<Vec<_>>().join("\n\n");
            drop(l);
            Self::export(ui, &text, "verify.txt", d);
            let h = (ui.available_height() - 40.0).max(260.0);
            Self::report(ui, &text, h);
        });
    }
    fn pbr(&mut self, ui: &mut Ui) {
        panel(ui, "Peak bit rate analysis", |ui| {
            self.file_row(ui, 0, "Input");
            ui.horizontal(|ui| {
                let s = self.stream(0);
                if wide_button(ui, "ANALYZE", s.is_some() && !self.busy, 120.0) {
                    let ctx = ui.ctx().clone();
                    self.run(&ctx, move |_| Out::Graph((|| {
                        let s = s.unwrap();
                        let p = pbr::analyze(&s)?;
                        let f = s.path.with_extension("dtspbr");
                        p.save(&f)?;
                        Ok((p, f))
                    })()));
                }
                if button(ui, "Open Graph", true) {
                    if let Some(f) = rfd::FileDialog::new().add_filter("Bit rate graph", &["dtspbr"]).pick_file() {
                        match Pbr::load(&f) { Ok(p) => self.graph.set(p), Err(e) => self.status = (e, false) }
                    }
                }
            });
            self.graph.show(ui);
        });
    }
}

/// Bit rate over time. Drag across it to zoom in.
#[derive(Default)]
pub struct Graph { pub data: Option<Pbr>, zoom: Option<(f64, f64)>, drag: Option<f32> }
impl Graph {
    pub fn set(&mut self, p: Pbr) { *self = Graph { data: Some(p), ..Default::default() }; }
    pub fn show(&mut self, ui: &mut Ui) {
        let Some(d) = self.data.clone() else { note(ui, "No graph yet."); return };
        let at = match &d.runs[..] { [] => String::new(), [x] => format!("     Peak from {} to {}", x.0, x.1), [x, ..] => format!("     Peak from {} to {}, and {} more times", x.0, x.1, d.runs.len() - 1) };
        ui.label(RichText::new(format!("Average {} kbps     Peak {} kbps{at}", d.avg, d.peak)).strong());
        ui.horizontal(|ui| {
            if button(ui, "Reset Zoom", self.zoom.is_some()) { self.zoom = None; }
            if button(ui, "Export CSV", true) {
                if let Some(f) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("bitrate.csv").save_file() {
                    let t: String = std::iter::once("seconds,kbps\n".to_string()).chain(d.points.iter().map(|(a, b)| format!("{a:.3},{b:.1}\n"))).collect();
                    let _ = std::fs::write(f, t);
                }
            }
            note(ui, "Drag across the graph to zoom in.");
        });
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 30.0).clamp(240.0, 460.0)), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 6.0, readout_fill());
        let g = Rect::from_min_max(r.min + vec2(64.0, 14.0), r.max - vec2(16.0, 30.0));
        let end = d.points.last().map_or(1.0, |x| x.0).max(0.1);
        let (a, b) = self.zoom.unwrap_or((0.0, end));
        let top = d.points.iter().filter(|x| x.0 >= a && x.0 <= b).map(|x| x.1).fold(d.avg as f64, f64::max) * 1.1 + 1.0;
        let x = |t: f64| g.left() + ((t - a) / (b - a)) as f32 * g.width();
        let y = |k: f64| g.bottom() - (k / top) as f32 * g.height();
        let f = FontId::proportional(11.0);
        for i in 0..=5 {
            let k = top * i as f64 / 5.0;
            p.hline(g.x_range(), y(k), Stroke::new(0.5_f32, line()));
            p.text(pos2(g.left() - 6.0, y(k)), Align2::RIGHT_CENTER, format!("{k:.0}"), f.clone(), ink());
            let t = a + (b - a) * i as f64 / 5.0;
            p.text(pos2(x(t), g.bottom() + 12.0), Align2::CENTER_CENTER, if b - a < 20.0 { format!("{t:.1} s") } else { format!("{:02}:{:02}:{:02}", t as u64 / 3600, t as u64 / 60 % 60, t as u64 % 60) }, f.clone(), ink());
        }
        p.hline(g.x_range(), y(d.avg as f64), Stroke::new(1.5_f32, good()));
        // A film has far more points than the screen has columns: keep each column's highest.
        let seen = &d.points[d.points.partition_point(|q| q.0 < a).saturating_sub(1)..(d.points.partition_point(|q| q.0 <= b) + 1).min(d.points.len())];
        let pts: Vec<Pos2> = seen.chunks(seen.len().div_ceil(1500).max(1)).filter_map(|c| c.iter().max_by(|m, n| m.1.total_cmp(&n.1))).map(|q| pos2(x(q.0), y(q.1))).collect();
        ui.painter_at(g).add(Shape::line(pts, Stroke::new(1.8_f32, info())));
        let time = |px: f32| a + ((px - g.left()) / g.width()).clamp(0.0, 1.0) as f64 * (b - a);
        if resp.drag_started() { self.drag = ui.input(|i| i.pointer.press_origin()).map(|q| q.x); }
        if let (Some(s), Some(q)) = (self.drag, resp.interact_pointer_pos()) {
            p.rect_filled(Rect::from_x_y_ranges(s.min(q.x)..=s.max(q.x), g.y_range()), 0.0, blue().gamma_multiply(0.25));
            if resp.drag_stopped() {
                let (t0, t1) = (time(s.min(q.x)), time(s.max(q.x)));
                if t1 - t0 > (b - a) * 0.01 { self.zoom = Some((t0, t1)); }
                self.drag = None;
            }
        }
        if let Some(q) = resp.hover_pos().filter(|q| g.contains(*q)) {
            if let Some(n) = d.points.iter().min_by(|m, n| (m.0 - time(q.x)).abs().total_cmp(&(n.0 - time(q.x)).abs())) {
                p.circle_filled(pos2(x(n.0), y(n.1)), 4.0, red());
                p.text(g.right_top() + vec2(-4.0, 4.0), Align2::RIGHT_TOP, format!("{:.1} s   {:.0} kbps", n.0, n.1), FontId::proportional(12.0), ink());
            }
        }
    }
}
