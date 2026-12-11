//! Everything the person can set in the Encoder, saving it, and checking it before an encode.
use crate::audio::AudioInfo;
use crate::formats::{self, Selection};
use crate::props;
use crate::timecode::{self as tc, FrameRate};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Fader floor. Anything at or below it means -INF (off).
pub const INF: f32 = -61.0;
pub fn gain(db: f32) -> f64 { if db <= -60.5 { 0.0 } else { 10f64.powf(db as f64 / 20.0) } }
pub fn db_text(db: f32) -> String { if db <= -60.5 { "-INF".into() } else { format!("{db:.1}") } }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Downmix {
    /// For L, R, C, LFE, Ls, Rs: [its own level, first extra channel, second extra channel].
    pub to51: [[f32; 3]; 6], pub flip51: [[bool; 2]; 6],
    /// For L, R, C, LFE, Ls, Rs: [into left, into right].
    pub to20: [[f32; 2]; 6], pub flip20: [[bool; 2]; 6],
    pub enable20: bool, pub embed: bool, pub legacy_matrix: bool,
}
impl Default for Downmix { fn default() -> Self { Downmix::for_layout(31) } }
impl Downmix {
    pub fn for_layout(layout: u8) -> Downmix {
        let mut d = Downmix { to51: [[-3.0, INF, INF]; 6], flip51: [[false; 2]; 6], to20: [[-3.0, INF], [INF, -3.0], [-6.0, -6.0],
            [INF, INF], [-6.0, INF], [INF, -6.0]], flip20: [[false; 2]; 6], enable20: false, embed: false, legacy_matrix: false };
        let (l, r, c, ls, rs) = (0, 1, 2, 4, 5);
        let mut set = |row: usize, a: f32, b: f32| { d.to51[row][1] = a; d.to51[row][2] = b; };
        match layout {
            22 | 23 => { set(ls, -6.0, INF); set(rs, -6.0, INF); }
            25 => { set(l, -3.0, INF); set(r, INF, -3.0); }
            26 => { set(c, INF, -13.0); set(ls, -6.0, -10.0); set(rs, -6.0, -10.0); }
            27 => { set(c, INF, -6.0); set(ls, -6.0, INF); set(rs, -6.0, INF); }
            28 => { set(ls, -4.5, -8.2); set(rs, -8.2, -4.5); }
            29 => { set(ls, -6.0, INF); set(rs, INF, -6.0); }
            30 => { set(l, -6.0, INF); set(r, INF, -6.0); }
            _ => { set(ls, -3.0, INF); set(rs, INF, -3.0); }
        }
        if formats::is_discrete6(layout) { d.legacy_matrix = true; }
        d
    }
    pub fn reset51(&mut self, layout: u8) {
        let d = Downmix::for_layout(layout);
        self.to51 = d.to51;
        self.flip51 = d.flip51;
        self.legacy_matrix = d.legacy_matrix;
    }
    pub fn reset20(&mut self) {
        let d = Downmix::for_layout(31);
        self.to20 = d.to20;
        self.flip20 = d.flip20;
    }
    /// The fixed 5.1 mix used with 7.1 Wide remapping.
    pub fn wide_preset(&mut self) { self.to51 = [[0.0, INF, INF]; 6]; self.flip51 = [[false; 2]; 6]; }
    /// Extra channel names feeding the 5.1 mix.
    pub fn extras(layout: u8) -> Vec<&'static str> {
        let ch = formats::layout(layout).ch;
        match layout { 24..=31 => ch[ch.len() - 2..].to_vec(), 22 | 23 => vec!["Cs"], _ => vec![] }
    }
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let mut v = props::Props::new();
        props::from_downmix(self, &mut v);
        props::write(&p.with_extension("dtshddmx"), &v)
    }
    pub fn load(p: &Path) -> Result<Downmix, String> {
        let t = read_text(p)?;
        // Files saved by earlier versions of this program are JSON.
        if t.trim_start().starts_with('{') { return read_json(p); }
        let v = props::read(&t);
        if !v.contains_key("51_left_primary") { return Err(not_settings(p)); }
        let mut d = Downmix::default();
        props::to_downmix(&v, &mut d);
        Ok(d)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secondary {
    pub attenuation: f32, pub fade_down: f32, pub fade_up: f32,
    /// Where a mono secondary plays: L, R, C, LFE, Ls, Rs.
    pub map: [f32; 6],
    pub use_aaf: bool, pub aaf_file: String, pub aaf_tracks: Vec<String>,
    pub aaf_attenuation: Option<usize>, pub aaf_pan: [Option<usize>; 6], pub aaf_pan_on: [bool; 6],
}
impl Default for Secondary {
    fn default() -> Self {
        Secondary { attenuation: -6.0, fade_down: 0.0, fade_up: 0.0, map: [INF, INF, 0.0, INF, INF, INF], use_aaf: false,
            aaf_file: String::new(), aaf_tracks: vec![], aaf_attenuation: None, aaf_pan: [None; 6], aaf_pan_on: [false; 6] }
    }
}
impl Secondary {
    /// (primary attenuation, panning): "Using AAF", "Static" or "NA".
    pub fn aaf_summary(&self, layout: u8) -> (&'static str, &'static str) {
        let ready = self.use_aaf && !self.aaf_file.is_empty();
        (if ready && self.aaf_attenuation.is_some() { "Using AAF" } else { "Static" },
         if layout != 1 { "NA" } else if ready && (0..6).any(|i| self.aaf_pan_on[i] && self.aaf_pan[i].is_some()) { "Using AAF" } else { "Static" })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncoderSettings {
    pub sel: Selection, pub dialnorm: i32,
    pub core9624: bool, pub rear3: bool, pub phase: bool, pub premixed: bool,
    pub rate: FrameRate, pub start: String, pub entire: bool, pub from: String, pub to: String,
    pub use_ref: bool, pub reference: String,
    pub folder: String, pub name: String,
    /// Save bare DTS (.dts) rather than the destination's own file type.
    pub raw_dts: bool,
    /// Make Dolby Atmos instead of DTS, at this bit rate.
    pub atmos: bool, pub atmos_kbps: u32,
    pub secondary: Secondary, pub use_csv: bool, pub csv: String, pub program_info: String, pub remap: bool,
    pub downmix: Downmix,
}
impl Default for EncoderSettings {
    fn default() -> Self {
        let z = || "00:00:00:00".to_string();
        EncoderSettings { sel: Selection::default(), dialnorm: -31, core9624: false, rear3: false, phase: false, premixed: false,
            rate: FrameRate::F23976, start: z(), entire: true, from: z(), to: z(), use_ref: false, reference: z(),
            folder: String::new(), name: "DTSENC".into(), raw_dts: false, atmos: false, atmos_kbps: 768, secondary: Secondary::default(), use_csv: false, csv: String::new(),
            program_info: String::new(), remap: false, downmix: Downmix::for_layout(31) }
    }
}
impl EncoderSettings {
    /// Re-applies every rule after a change. `before` is the selection as it was.
    pub fn tidy(&mut self, legacy: bool, all71: bool, before: Selection) {
        if legacy { self.atmos = false; }
        // As in the original, choosing DVD always starts from Digital Surround.
        if self.sel.dest == formats::DVD && before.dest != formats::DVD { self.sel.stype = formats::DS; }
        if self.atmos {
            // Discrete channels at 48 kHz, whatever was chosen before.
            let l = self.sel.layout;
            let layout = if formats::is_matrix(l) || l == 6 { 31 } else { l };
            self.sel = Selection { dest: formats::BD, stype: formats::MA, fs: 48000, layout, kbps: self.sel.kbps };
            self.use_ref = false;
        }
        self.sel.normalize(legacy, all71 || self.atmos);
        if self.sel.layout != before.layout { let e = (self.downmix.enable20, self.downmix.embed); self.downmix = Downmix::for_layout(self.sel.layout); (self.downmix.enable20, self.downmix.embed) = e; }
        if self.sel != (Selection { kbps: self.sel.kbps, ..before }) { self.sel.top_rate(); }
        let m = formats::is_matrix(self.sel.layout);
        if m && self.sel.lossless() { self.premixed = true; }
        if !m { self.premixed = false; }
        if !self.sel.can_9624_core() { self.core9624 = false; }
        if !self.sel.can_rear3(self.premixed) { self.rear3 = false; }
        if !self.sel.can_phase(self.premixed) { self.phase = false; }
        if formats::is_discrete6(self.sel.layout) { self.dialnorm = -31; }
        if !self.can_remap() { self.remap = false; }
        if !self.sel.downmix20_active() || self.core9624 { self.downmix.enable20 = false; }
        if !self.downmix.enable20 { self.downmix.embed = false; }
    }
    pub fn can_remap(&self) -> bool { self.sel.layout == 25 && matches!(self.sel.stype, formats::HRA | formats::MA) }
    pub fn channels(&self) -> Vec<&'static str> { formats::input_channels(self.sel.layout, self.premixed) }
    pub fn output(&self) -> PathBuf { Path::new(&self.folder).join(format!("{}.{}", clean_name(&self.name), self.ext())) }
    pub fn ext(&self) -> &'static str { if self.raw_dts && self.sel.dest != formats::CD { "dts" } else { formats::dest_ext(self.sel.dest) } }
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let mut v = props::from_settings(self);
        v.insert(props::OWN.into(), serde_json::to_string(self).unwrap());
        props::write(&p.with_extension("dtshdsettings"), &v)
    }
    pub fn load(p: &Path) -> Result<EncoderSettings, String> {
        let t = read_text(p)?;
        if t.trim_start().starts_with('{') { return read_json(p); }
        let v = props::read(&t);
        // This program's own line is complete, as long as nobody has changed the rest since.
        if let Some(s) = v.get(props::OWN).and_then(|t| serde_json::from_str::<EncoderSettings>(t).ok()) {
            let mut again = props::from_settings(&s);
            again.insert(props::OWN.into(), v[props::OWN].clone());
            if again == v { return Ok(s); }
        }
        props::to_settings(&v)
    }
}
/// Removes an extension the person typed themselves.
pub fn clean_name(name: &str) -> String {
    let mut n = name.trim();
    while let Some(i) = n.rfind('.') {
        if ["dtshd", "cpt", "wav", "dts", "eac3"].iter().any(|e| n[i + 1..].eq_ignore_ascii_case(e)) { n = &n[..i] } else { break }
    }
    n.to_string()
}
fn not_settings(p: &Path) -> String { format!("{} isn't a settings file this program can read", p.file_name().unwrap_or_default().to_string_lossy()) }
fn read_text(p: &Path) -> Result<String, String> { std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{}: {e}", p.display())) }
fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let t = read_text(p)?;
    serde_json::from_str(&t).map_err(|_| not_settings(p))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub legacy: bool, pub auto_verify: bool, pub auto_pbr: bool, pub bwf: bool, pub all71: bool, pub drive_check: bool,
    pub folder_based: bool, pub max_encodes: usize, pub real_dts: bool, pub auto_convert: bool,
}
pub fn cores() -> usize { std::thread::available_parallelism().map_or(2, |n| n.get()) }
impl Default for Prefs {
    fn default() -> Self {
        Prefs { legacy: false, auto_verify: false, auto_pbr: true, bwf: false, all71: false, drive_check: false, folder_based: false,
            max_encodes: (cores() - 1).max(1), real_dts: true, auto_convert: true }
    }
}
/// Where this program keeps its own files.
pub fn app_folder() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))?;
    Some(base.join("hd-audio-suite"))
}
impl Prefs {
    fn file() -> Option<PathBuf> { Some(app_folder()?.join("preferences.json")) }
    pub fn load() -> Prefs { Self::file().and_then(|f| read_json(&f).ok()).unwrap_or_default() }
    pub fn save(&self) {
        if let Some(f) = Self::file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap());
            let _ = std::fs::write(f, serde_json::to_string_pretty(self).unwrap());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side { Mono, Left, Right }
impl Side { pub fn label(self) -> &'static str { match self { Side::Mono => "M", Side::Left => "L", Side::Right => "R" } } }
#[derive(Clone, Debug, PartialEq)]
pub struct Slot { pub info: AudioInfo, pub side: Side }

/// The second slot of a pair that may share one stereo file.
pub fn stereo_partner(ch: &[&str], i: usize) -> Option<usize> {
    let pairs = [("L", "R"), ("Lt", "Rt"), ("C", "LFE"), ("Ls", "Rs"), ("Lss", "Rss"), ("Lsr", "Rsr"), ("Lh", "Rh"), ("Lhs", "Rhs"), ("Lw", "Rw")];
    (i + 1 < ch.len() && pairs.contains(&(ch[i], ch[i + 1]))).then_some(i + 1)
}

/// The input files, one per channel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs { pub slots: Vec<Option<Slot>> }
impl Inputs {
    pub fn resize(&mut self, n: usize) { self.slots.resize(n, None); }
    pub fn active(&self) -> impl Iterator<Item = &AudioInfo> { self.slots.iter().flatten().map(|s| &s.info) }
    pub fn longest(&self) -> u64 { self.active().map(|i| i.frames).max().unwrap_or(0) }
    pub fn shortest(&self) -> u64 { self.active().map(|i| i.frames).min().unwrap_or(0) }
    /// Puts a file in a slot. A stereo file also fills the slot's partner.
    pub fn load(&mut self, ch: &[&str], i: usize, info: AudioInfo) -> Result<(), String> {
        self.resize(ch.len());
        if info.channels == 1 {
            if self.slots[i].as_ref().is_some_and(|s| s.side != Side::Mono) {
                return Err("A mono file can't replace a stereo file. Clear the stereo file first (right-click), then load the mono file.".into());
            }
            self.slots[i] = Some(Slot { info, side: Side::Mono });
            return Ok(());
        }
        let first = if stereo_partner(ch, i).is_some() { i } else if i > 0 && stereo_partner(ch, i - 1).is_some() { i - 1 }
            else { return Err(format!("Channel {} needs a mono file", ch[i])); };
        self.slots[first] = Some(Slot { info: info.clone(), side: Side::Left });
        self.slots[first + 1] = Some(Slot { info, side: Side::Right });
        Ok(())
    }
    /// Clears a slot, and its partner when they share a stereo file.
    pub fn clear(&mut self, i: usize) {
        let Some(Some(s)) = self.slots.get(i).cloned() else { return };
        self.slots[i] = None;
        match s.side { Side::Left => if i + 1 < self.slots.len() { self.slots[i + 1] = None; }, Side::Right => if i > 0 { self.slots[i - 1] = None; }, Side::Mono => {} }
    }
}

pub fn overwrite_targets(s: &EncoderSettings) -> Vec<PathBuf> {
    let o = s.output();
    [o.clone(), log_path(&o)].into_iter().filter(|p| p.exists()).collect()
}
pub fn log_path(out: &Path) -> PathBuf { out.with_file_name(format!("{}_log.txt", out.file_stem().unwrap_or_default().to_string_lossy())) }

/// A problem, and the field it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Issue { pub field: &'static str, pub text: String }

/// Start, end, from and to as samples since midnight.
pub struct Times { pub start: i64, pub end: i64, pub from: i64, pub to: i64 }
pub fn times(s: &EncoderSettings, inp: &Inputs) -> Result<Times, Issue> {
    let at = |field: &'static str, t: &str| tc::to_samples(t, s.rate, s.sel.fs).map_err(|text| Issue { field, text });
    let start = at("start", &s.start)?;
    let end = start + if s.entire { inp.longest() } else { inp.shortest() } as i64;
    if s.entire { return Ok(Times { start, end, from: start, to: end }); }
    Ok(Times { start, end, from: at("from", &s.from)?, to: at("to", &s.to)? })
}

pub fn validate(s: &EncoderSettings, inp: &Inputs, p: &Prefs) -> Vec<Issue> {
    let mut v = vec![];
    let mut no = |field: &'static str, text: &str| v.push(Issue { field, text: text.into() });
    let sel = &s.sel;
    let mut fixed = *sel;
    fixed.normalize(p.legacy, true);
    if fixed != *sel { no("format", "This combination of format, stream type, layout and bit rate isn't allowed"); }
    let ch = s.channels();
    if inp.slots.len() != ch.len() || inp.slots.iter().any(|x| x.is_none()) { no("inputs", "Please load a file for every channel"); }
    let first = inp.active().next().cloned();
    if let Some(f) = &first {
        if inp.active().any(|i| i.bits != f.bits) { no("inputs", "Input files do not all have the same bit depth"); }
        if inp.active().any(|i| i.fs != f.fs) { no("inputs", "Input files do not all have the same sample rate"); }
        else if f.fs != sel.fs { no("inputs", "The sample rate of the input files does not match the selected sample rate"); }
    }
    if sel.lossless() && formats::is_matrix(sel.layout) && !s.premixed { no("premixed", "ES Pre-Mixed must be on for lossless 6.x Matrix encodes"); }
    if s.phase && s.premixed { no("premixed", "ES Pre-Mixed cannot be used with ES Phase Shift"); }
    if sel.dest == formats::DVD && sel.fs == 96000 && sel.kbps == 754 && matches!(sel.layout, 4 | 6) {
        no("format", "Lt/Rt and mono DVD encodes at 96 kHz can't use 754 kbps");
    }
    if matches!(sel.dest, formats::BD | formats::DECE) && sel.layout == 23 && !s.downmix.legacy_matrix { no("downmix", "Use Legacy Matrix must be on for 6.1 Discrete encodes"); }
    if s.core9624 && s.downmix.enable20 { no("downmix", "The 96/24 core can't be combined with Downmix to 2.0"); }
    if formats::is_discrete6(sel.layout) && s.dialnorm != -31 { no("dialnorm", "Dialog Normalization must be -31 dBFS for 6.x Discrete layouts"); }
    if sel.dest != formats::BD2 && sel.stype == formats::HRA && formats::is_7x(sel.layout) && (1..6).any(|i| s.downmix.to51[i][0] != s.downmix.to51[0][0]) {
        no("downmix", "For High Resolution encodes, the six main Downmix to 5.1 levels must all be the same");
    }
    if sel.dest == formats::BD2 {
        if sel.layout == 1 && s.secondary.map.iter().all(|x| *x <= -60.5) { no("map", "At least one mono output fader must be above -INF"); }
        if s.secondary.use_aaf && s.secondary.aaf_file.is_empty() { no("aaf", "Embed AAF Metadata is on, but no AAF file is loaded"); }
    }
    if s.use_csv && sel.dest != formats::BD2 { if let Err(e) = read_branches(Path::new(&s.csv), s.rate) { no("csv", &e); } }
    match times(s, inp) {
        Err(i) => no(i.field, &i.text),
        Ok(t) => {
            if !s.entire && first.is_some() {
                if t.from < t.start { no("from", "Encode From must be the same as or later than the Start Time"); }
                else if t.to > t.end + 1 { no("to", "Encode To must be the same as or earlier than the End Time"); }
                else if t.from >= t.to { no("from", "Encode From must be earlier than Encode To"); }
            }
            if s.use_ref && !p.legacy {
                match tc::to_samples(&s.reference, s.rate, sel.fs) {
                    Err(e) => no("ref", &e),
                    Ok(r) if r > t.from => no("ref", "The Reference Time must be the same as or earlier than the start of the encode"),
                    _ => {}
                }
            }
        }
    }
    if s.ext() == "dts" && crate::external::engine(&Selection { layout: if s.remap { 31 } else { s.sel.layout }, ..s.sel }, p.real_dts) == crate::external::Engine::Reference {
        no("format", "Only real DTS can be saved as .dts. Choose DTS-HD Master Audio at 48 or 96 kHz, or DTS Digital Surround (mono, stereo, 4.0, 5.0 or 5.1, with FFmpeg installed), and keep Make real DTS streams on in Preferences.");
    }
    let name = clean_name(&s.name);
    if name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) { no("name", "Please give the output file a valid name"); }
    if s.folder.is_empty() || !Path::new(&s.folder).is_dir() { no("folder", "Please choose a folder to save to"); }
    else if p.drive_check {
        let need = estimate_bytes(inp);
        if let Some(free) = free_space(Path::new(&s.folder)) {
            if free < need { no("folder", &format!("Not enough room on the drive: about {} MB needed, {} MB free. To go ahead anyway, switch off Auto Drive Space Check in Preferences.", need >> 20, free >> 20)); }
        }
    }
    if s.program_info.chars().count() > 2000 { no("info", "Program Info is limited to 2000 characters"); }
    // The rest are DTS rules.
    if s.atmos { v.retain(|i| ["inputs", "start", "from", "to", "name", "folder"].contains(&i.field)); }
    v
}
/// How much room to ask for: eight tenths of the input files' size, as in the original.
pub fn estimate_bytes(inp: &Inputs) -> u64 {
    let mut files: Vec<&PathBuf> = inp.active().map(|i| &i.path).collect();
    files.sort();
    files.dedup();
    files.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum::<u64>() * 8 / 10
}
/// Branch points: one timecode per line, in order.
pub fn read_branches(p: &Path, rate: FrameRate) -> Result<Vec<String>, String> {
    let t = std::fs::read_to_string(p).map_err(|_| "The branch point file could not be read".to_string())?;
    let mut out: Vec<String> = vec![];
    let mut last = -1;
    for (i, l) in t.lines().enumerate() {
        let l = l.trim().trim_start_matches('\u{feff}').trim_matches('"');
        if l.is_empty() { continue; }
        if l.contains(',') { return Err(format!("Branch points, line {}: only one column is allowed", i + 1)); }
        let n = tc::parse(l, rate).map_err(|e| format!("Branch points, line {}: {e}", i + 1))?;
        if n <= last { return Err(format!("Branch points, line {}: timecodes must be in order", i + 1)); }
        last = n;
        out.push(tc::format(n, rate));
    }
    if out.is_empty() { return Err("The branch point file has no timecodes".into()); }
    Ok(out)
}

#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}
#[cfg(not(windows))]
pub fn free_space(dir: &Path) -> Option<u64> {
    let o = std::process::Command::new("df").arg("-Pk").arg(dir).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout);
    t.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|k| k * 1024)
}
