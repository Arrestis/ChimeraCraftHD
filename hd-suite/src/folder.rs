//! Folder-based encoding: one job per complete set of mono files.
use crate::audio::AudioInfo;
use crate::autoimport;
use crate::encode::Request;
use crate::queue::Job;
use crate::settings::{validate, EncoderSettings, Inputs, Prefs, Side, Slot};
use std::path::Path;

#[derive(Clone, Default)]
pub struct Batch { pub ready: Vec<Request>, pub problems: Vec<String> }

pub fn scan(dir: &Path, s: &EncoderSettings, p: &Prefs) -> Batch {
    let ch = s.channels();
    let (groups, missing) = autoimport::find_groups(dir, &ch);
    let mut b = Batch::default();
    for m in missing { b.problems.push(format!("{m}: some channels are missing for this layout")); }
    for (name, files) in groups {
        let mut inputs = Inputs::default();
        let mut bad = None;
        for f in &files {
            match AudioInfo::open(f) {
                Ok(i) if i.channels == 1 => inputs.slots.push(Some(Slot { info: i, side: Side::Mono })),
                Ok(_) => bad = Some("batch mode needs mono files".to_string()),
                Err(e) => bad = Some(e),
            }
        }
        // Every set is encoded whole, from the same start time.
        let set = EncoderSettings { name: name.clone(), entire: true, ..s.clone() };
        if bad.is_none() { bad = validate(&set, &inputs, p).first().map(|i| i.text.clone()); }
        match bad { Some(e) => b.problems.push(format!("{name}: {e}")), None => b.ready.push(Request { settings: set, inputs, prefs: p.clone() }) }
    }
    b
}
/// Text version of the summary window.
pub fn summary(jobs: &[Job]) -> String {
    let mut o = String::from("FOLDER-BASED ENCODE SUMMARY\n\n");
    for j in jobs { o += &format!("{:<12} {}\n             log: {}\n", j.state.label(), j.output().display(), j.log_file().display()); }
    o
}
