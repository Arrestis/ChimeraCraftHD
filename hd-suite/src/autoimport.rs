//! Finding the other channels of a set by file name.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const IDS: [&str; 23] = ["Lhs", "Rhs", "Lss", "Rss", "Lsr", "Rsr", "LFE", "LF", "SW", "Lt", "Rt", "Ls", "Rs", "Lw", "Rw",
    "Lh", "Rh", "Cs", "Ch", "Oh", "L", "R", "C"];
const SEPARATORS: [char; 4] = ['.', '-', '_', ' '];

fn canonical(id: &str) -> Option<&'static str> {
    if id.eq_ignore_ascii_case("S") { return Some("Cs"); }
    IDS.iter().find(|x| x.eq_ignore_ascii_case(id)).map(|x| match *x { "LF" | "SW" => "LFE", o => o })
}
pub fn is_audio(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["wav", "aif", "aiff"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}
/// Splits "Movie_L.wav" or "L_Movie.wav" into (base name, channel).
pub fn split_name(file_name: &str) -> Option<(String, &'static str)> {
    let stem = match file_name.rfind('.') { Some(i) => &file_name[..i], None => file_name };
    if let Some(c) = canonical(stem) { return Some((String::new(), c)); }
    if let Some(i) = stem.rfind(SEPARATORS) {
        if let Some(c) = canonical(&stem[i + 1..]) { return Some((stem[..i].to_string(), c)); }
    }
    if let Some(i) = stem.find(SEPARATORS) {
        if let Some(c) = canonical(&stem[..i]) { return Some((stem[i + 1..].to_string(), c)); }
    }
    None
}
fn same(slot: &str, found: &str) -> bool { slot == found || (slot == "S" && found == "Cs") }

fn list(dir: &Path, ok: fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.retain(|p| p.is_file() && ok(p));
    v.sort();
    v
}
/// Given the file loaded in the left slot, finds files for the other `channels` in the same folder.
pub fn find_mates(left: &Path, channels: &[&str]) -> Vec<(usize, PathBuf)> {
    let Some(name) = left.file_name().and_then(|n| n.to_str()) else { return vec![] };
    let Some((base, _)) = split_name(name) else { return vec![] };
    let Some(dir) = left.parent() else { return vec![] };
    let mut files = list(dir, crate::import::can_open);
    // Of two versions of a channel, the uncompressed one is better.
    files.sort_by_key(|p| !is_audio(p));
    channels.iter().enumerate().filter_map(|(i, c)| {
        files.iter().find(|p| p.as_path() != left && p.file_name().and_then(|n| n.to_str()).and_then(split_name)
            .is_some_and(|(b, id)| b.eq_ignore_ascii_case(&base) && same(c, id))).map(|p| (i, p.clone()))
    }).collect()
}
/// All complete channel sets in a folder, and the base names that were missing something.
pub fn find_groups(dir: &Path, channels: &[&str]) -> (Vec<(String, Vec<PathBuf>)>, Vec<String>) {
    let mut sets: BTreeMap<String, Vec<(&'static str, PathBuf)>> = BTreeMap::new();
    for p in list(dir, is_audio) {
        if let Some((b, c)) = p.file_name().and_then(|n| n.to_str()).and_then(split_name) { sets.entry(b).or_default().push((c, p)); }
    }
    let (mut ok, mut missing) = (vec![], vec![]);
    for (base, files) in sets {
        let row: Vec<PathBuf> = channels.iter().filter_map(|c| files.iter().find(|(id, _)| same(c, id)).map(|x| x.1.clone())).collect();
        let label = if base.is_empty() { "DTSENC".to_string() } else { base };
        if row.len() == channels.len() { ok.push((label, row)) } else { missing.push(label) }
    }
    (ok, missing)
}
