//! The original's settings files (`.dtshdsettings`, `.dtshddmx`): Java properties, with its names and values.
//! One extra line, `mediacraft`, holds what the original doesn't know; it ignores that line.
use crate::formats::{self, Selection};
use crate::settings::{Downmix, EncoderSettings, INF};
use crate::timecode::ALL_RATES;
use std::collections::BTreeMap;
use std::path::Path;

pub type Props = BTreeMap<String, String>;
pub const OWN: &str = "mediacraft";
/// The release the files say they are for; the original refuses anything else.
const COMPATIBLE: &str = "2.5";
const TYPES: [&str; 6] = ["DTS-HD_LBR.jpg", "DTS_DigitalSurround.jpg", "DTS-9624.jpg", "DTS_ES.jpg", "DTS-HD_HighResAudio.jpg", "DTS_MasterAudio.jpg"];
const ROWS: [&str; 6] = ["left", "right", "center", "lfe", "ls", "rs"];
const MONO: [&str; 6] = ["L", "R", "C", "LFE", "Ls", "Rs"];

fn escape(s: &str, key: bool) -> String {
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => o += "\\\\", '\n' => o += "\\n", '\r' => o += "\\r", '\t' => o += "\\t",
            ' ' if key || i == 0 => o += "\\ ",
            ':' | '=' | '#' | '!' => { o.push('\\'); o.push(c); }
            c if (' '..='~').contains(&c) => o.push(c),
            c => { let mut b = [0; 2]; for u in c.encode_utf16(&mut b) { o += &format!("\\u{u:04X}"); } }
        }
    }
    o
}
fn unescape(s: &str) -> String {
    let mut o: Vec<u16> = vec![];
    let mut it = s.chars();
    let mut b = [0; 2];
    while let Some(c) = it.next() {
        if c != '\\' { o.extend_from_slice(c.encode_utf16(&mut b)); continue; }
        match it.next() {
            Some('n') => o.push(10), Some('r') => o.push(13), Some('t') => o.push(9),
            Some('u') => { let h: String = it.by_ref().take(4).collect(); o.push(u16::from_str_radix(&h, 16).unwrap_or(0xFFFD)); }
            Some(x) => o.extend_from_slice(x.encode_utf16(&mut b)), None => {}
        }
    }
    String::from_utf16_lossy(&o)
}
pub fn write(p: &Path, v: &Props) -> Result<(), String> {
    let t: String = v.iter().map(|(k, v)| format!("{}={}\n", escape(k, true), escape(v, false))).collect();
    std::fs::write(p, t).map_err(|e| format!("{}: {e}", p.display()))
}
pub fn read(text: &str) -> Props {
    let mut out = Props::new();
    let mut whole = String::new();
    for l in text.lines() {
        let l = l.trim_start();
        if whole.is_empty() && (l.is_empty() || l.starts_with(['#', '!'])) { continue; }
        whole += l;
        // An odd number of backslashes at the end carries on to the next line.
        if whole.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1 { whole.pop(); continue; }
        let mut slash = false;
        let at = whole.char_indices().find(|(_, c)| { let hit = !slash && matches!(c, '=' | ':' | ' ' | '\t'); slash = *c == '\\' && !slash; hit }).map_or(whole.len(), |x| x.0);
        let (k, v) = whole.split_at(at);
        let v = v.trim_start().strip_prefix(['=', ':']).unwrap_or(v).trim_start();
        out.insert(unescape(k), unescape(v));
        whole.clear();
    }
    out
}

/// Tenths of a dB; -600 is off.
fn tenths(db: f32) -> String { if db <= -60.5 { "-600".into() } else { format!("{:?}", (db * 10.0).round()) } }
fn level(t: &str) -> Option<f32> { let v: f32 = t.trim().parse().ok()?; Some(if v <= -600.0 { INF } else { v / 10.0 }) }
fn yes(b: bool) -> String { if b { "yes" } else { "no" }.into() }

pub fn from_downmix(d: &Downmix, v: &mut Props) {
    let mut put = |k: String, x: String| { v.insert(k, x); };
    for (i, r) in ROWS.iter().enumerate() {
        for (j, c) in ["primary", "xcha", "xchb"].iter().enumerate() {
            put(format!("51_{r}_{c}"), tenths(d.to51[i][j]));
            put(format!("51_{r}_{c}_inverted"), yes(j > 0 && d.flip51[i][j - 1]));
        }
        for (j, c) in ["xcha", "xchb"].iter().enumerate() {
            put(format!("20_{r}_{c}"), tenths(d.to20[i][j]));
            put(format!("20_{r}_{c}_inverted"), yes(d.flip20[i][j]));
        }
    }
    for (k, x) in [("useLegacyMatrix", d.legacy_matrix), ("use51Downmix", true), ("isEmbeddedDownmix", d.embed), ("use20Downmix", d.enable20), ("is2ChDmixLoRo", true), ("is2ChDmixLtRt", false)] { put(k.into(), x.to_string()); }
}
pub fn to_downmix(v: &Props, d: &mut Downmix) {
    let num = |k: String, x: &mut f32| if let Some(n) = v.get(&k).and_then(|t| level(t)) { *x = n; };
    let bit = |k: String, x: &mut bool| if let Some(t) = v.get(&k) { *x = t == "yes"; };
    for (i, r) in ROWS.iter().enumerate() {
        for (j, c) in ["primary", "xcha", "xchb"].iter().enumerate() {
            num(format!("51_{r}_{c}"), &mut d.to51[i][j]);
            if j > 0 { bit(format!("51_{r}_{c}_inverted"), &mut d.flip51[i][j - 1]); }
        }
        for (j, c) in ["xcha", "xchb"].iter().enumerate() {
            num(format!("20_{r}_{c}"), &mut d.to20[i][j]);
            bit(format!("20_{r}_{c}_inverted"), &mut d.flip20[i][j]);
        }
    }
    let on = |k: &str, x: &mut bool| if let Some(t) = v.get(k) { *x = t == "true"; };
    on("useLegacyMatrix", &mut d.legacy_matrix);
    on("use20Downmix", &mut d.enable20);
    on("isEmbeddedDownmix", &mut d.embed);
}
/// What the original calls a layout.
fn layout_name(l: u8) -> &'static str {
    match l { 1 => "1.0 - Mono (LBR)", 2 => "2.0 - Stereo (LBR)", 3 => "5.1 - L, R, C, LFE, Ls, Rs (LBR)", 4 => "1.0 - C (Mono)", l => formats::layout(l).label }
}

pub fn from_settings(s: &EncoderSettings) -> Props {
    let mut v = Props::new();
    from_downmix(&s.downmix, &mut v);
    let x = &s.secondary;
    let mut put = |k: &str, t: String| { v.insert(k.into(), t); };
    put("settingsCompatibility", COMPATIBLE.into());
    put("mediatype", formats::dest_label(s.sel.dest).into());
    put("producttype", TYPES[s.sel.stype as usize - 1].into());
    put("channellayout", layout_name(s.sel.layout).into());
    put("samplerate", s.sel.fs.to_string());
    put("dialognormalization", if s.dialnorm == -31 { "-31 dBFS (No Attenuation)".into() } else { format!("{} dBFS", s.dialnorm) });
    put("bitrate", format!("{}000", s.sel.kbps));
    for (k, b) in [("attenuation", s.rear3), ("esphaseshift", s.phase), ("premix", s.premixed), ("encodeentirefile", s.entire), ("usereferencetime", s.use_ref), ("useaaf", x.use_aaf),
        ("usePrimaryAudioAttenuation", true), ("useexpressdialogmode", false), ("usewideremapping", s.remap), ("use9624", s.core9624)] { put(k, b.to_string()); }
    put("tcframerate", s.rate.label().into());
    // The end isn't kept here; the original works it out again from the files.
    for (k, t) in [("starttime", &s.start), ("endtime", &s.to), ("encodefrom", &s.from), ("encodeto", &s.to), ("referencetime", &s.reference), ("programinfo", &s.program_info), ("aaffilename", &x.aaf_file)] { put(k, t.clone()); }
    for (i, c) in MONO.iter().enumerate() { put(&format!("monoMetadata{c}Value"), if x.map[i] <= -60.5 { "600".into() } else { format!("{:.0}", x.map[i] * 10.0) }); }
    put("paMetadataPrimaryValue", if x.attenuation <= -60.5 { "INF".into() } else { format!("{:.0}", x.attenuation * 10.0) });
    put("paMappingFadeUpValue", format!("{:.1}", x.fade_up));
    put("paMappingFadeDownValue", format!("{:.1}", x.fade_down));
    v
}
pub fn to_settings(v: &Props) -> Result<EncoderSettings, String> {
    if v.get("settingsCompatibility").is_none_or(|x| x != COMPATIBLE) { return Err("The selected settings file is not compatible with this program".into()); }
    let mut s = EncoderSettings::default();
    let get = |k: &str| v.get(k).map(|t| t.trim());
    let mut sel = Selection::default();
    if let Some(t) = get("mediatype") { if let Some(d) = (1..=5).find(|d| formats::dest_label(*d) == t) { sel.dest = d; } }
    if let Some(t) = get("producttype") { if let Some(k) = TYPES.iter().position(|x| t.ends_with(x)) { sel.stype = k as u8 + 1; } }
    if let Some(t) = get("channellayout") { if let Some(l) = (1..=31).find(|l| layout_name(*l) == t) { sel.layout = l; } }
    if let Some(n) = get("samplerate").and_then(|t| t.parse().ok()) { sel.fs = n; }
    if let Some(n) = get("bitrate").and_then(|t| t.parse::<u32>().ok()) { sel.kbps = n / 1000; }
    sel.normalize(false, true);
    s.sel = sel;
    s.downmix = Downmix::for_layout(sel.layout);
    to_downmix(v, &mut s.downmix);
    if let Some(n) = get("dialognormalization").and_then(|t| t.split(' ').next()?.parse::<i32>().ok()) { s.dialnorm = n.clamp(-31, -1); }
    if let Some(t) = get("tcframerate") { if let Some(r) = ALL_RATES.iter().find(|r| r.label().eq_ignore_ascii_case(t)) { s.rate = *r; } }
    let x = &mut s.secondary;
    for (k, b) in [("attenuation", &mut s.rear3), ("esphaseshift", &mut s.phase), ("premix", &mut s.premixed), ("encodeentirefile", &mut s.entire), ("usereferencetime", &mut s.use_ref), ("usewideremapping", &mut s.remap), ("use9624", &mut s.core9624)] { if let Some(t) = get(k) { *b = t == "true"; } }
    for (k, o) in [("starttime", &mut s.start), ("encodefrom", &mut s.from), ("encodeto", &mut s.to), ("referencetime", &mut s.reference)] { if let Some(t) = get(k).filter(|t| t.len() >= 11 && t.is_ascii()) { *o = t[..11].into(); } }
    if let Some(t) = v.get("programinfo") { s.program_info = t.chars().take(2000).collect(); }
    for (i, c) in MONO.iter().enumerate() { if let Some(n) = get(&format!("monoMetadata{c}Value")).and_then(|t| t.parse::<f32>().ok()) { x.map[i] = if n.abs() >= 600.0 { INF } else { -n.abs() / 10.0 }; } }
    if let Some(t) = get("paMetadataPrimaryValue") { x.attenuation = match t.parse::<f32>() { Ok(n) if n.abs() < 600.0 => -n.abs() / 10.0, _ => INF }; }
    for (k, o) in [("paMappingFadeUpValue", &mut x.fade_up), ("paMappingFadeDownValue", &mut x.fade_down)] { if let Some(n) = get(k).and_then(|t| t.parse::<f32>().ok()) { *o = n.clamp(0.0, 9.0); } }
    // As the original does, a loaded file never switches AAF on: its file may be gone.
    x.use_aaf = false;
    Ok(s)
}
