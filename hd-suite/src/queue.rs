//! The encode queue: first in, first out, at most 99 jobs.
use crate::encode::{self, Control, Request};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

pub const LIMIT: usize = 99;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State { Pending, InProgress, Verifying, Completed, Passed, Failed, Error, Canceled }
impl State {
    pub fn label(self) -> &'static str {
        match self { State::Pending => "Pending", State::InProgress => "In-Progress", State::Verifying => "Verifying", State::Completed => "Completed",
            State::Passed => "Passed", State::Failed => "Failed", State::Error => "Error", State::Canceled => "Canceled" }
    }
    pub fn active(self) -> bool { matches!(self, State::InProgress | State::Verifying) }
    pub fn finished(self) -> bool { !self.active() && self != State::Pending }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Encode, Saturation, /** At this many kbps. */ Atmos(u32) }

#[derive(Clone)]
pub struct Job {
    pub id: u32, pub kind: Kind, pub folder: bool, pub request: Request, pub state: State, pub control: Arc<Control>, pub log: String,
}
impl Job {
    pub fn output(&self) -> PathBuf { output_of(&self.request, self.kind) }
    pub fn log_file(&self) -> PathBuf {
        let o = self.output();
        if matches!(self.kind, Kind::Atmos(_)) { o.with_file_name(format!("{}_atmos_log.txt", o.file_stem().unwrap_or_default().to_string_lossy())) } else { crate::settings::log_path(&o) }
    }
    pub fn title(&self) -> String {
        let n = self.output().file_name().unwrap_or_default().to_string_lossy().to_string();
        if self.kind == Kind::Saturation { format!("Saturation check: {n}") } else { n }
    }
}

/// The file a job writes.
pub fn output_of(r: &Request, k: Kind) -> PathBuf {
    let s = &r.settings;
    if matches!(k, Kind::Atmos(_)) { std::path::Path::new(&s.folder).join(format!("{}.eac3", crate::settings::clean_name(&s.name))) } else { s.output() }
}

#[derive(Clone, Default)]
pub struct Queue { jobs: Arc<Mutex<Vec<Job>>>, next: u32 }

impl Queue {
    pub fn add(&mut self, request: Request, kind: Kind, folder: bool) -> Result<u32, String> {
        let mut j = self.jobs.lock().unwrap();
        if j.len() >= LIMIT { return Err(format!("The queue is full ({LIMIT} jobs). Clear some finished jobs first.")); }
        if kind != Kind::Saturation && j.iter().any(|x| !x.state.finished() && x.kind != Kind::Saturation && x.output() == output_of(&request, kind)) {
            return Err("A job in the queue is already writing that file".into());
        }
        self.next += 1;
        j.push(Job { id: self.next, kind, folder, request, state: State::Pending, control: Arc::default(), log: "Waiting to start.".into() });
        Ok(self.next)
    }
    pub fn snapshot(&self) -> Vec<Job> { self.jobs.lock().unwrap().clone() }
    pub fn busy(&self) -> bool { self.jobs.lock().unwrap().iter().any(|j| !j.state.finished()) }

    /// Can this pending job swap with its neighbour? Folder jobs keep their place.
    fn swap_target(j: &[Job], id: u32, up: bool) -> Option<(usize, usize)> {
        let i = j.iter().position(|x| x.id == id)?;
        let k = if up { i.checked_sub(1)? } else { i + 1 };
        let free = |x: &Job| x.state == State::Pending && !x.folder;
        (free(&j[i]) && j.get(k).is_some_and(free)).then_some((i, k))
    }
    pub fn can_move(&self, id: u32, up: bool) -> bool { Self::swap_target(&self.jobs.lock().unwrap(), id, up).is_some() }
    pub fn shift(&self, id: u32, up: bool) -> bool {
        let mut j = self.jobs.lock().unwrap();
        match Self::swap_target(&j, id, up) { Some((a, b)) => { j.swap(a, b); true } None => false }
    }
    pub fn cancel(&self, id: u32) {
        let mut j = self.jobs.lock().unwrap();
        if let Some(x) = j.iter_mut().find(|x| x.id == id) {
            if x.state == State::Pending { x.state = State::Canceled; x.log = "Canceled before it started.".into(); }
            else if x.state.active() { x.control.cancel.store(true, Relaxed); }
        }
    }
    /// Removes jobs that aren't running.
    pub fn clear(&self, ids: &[u32]) { self.jobs.lock().unwrap().retain(|x| !ids.contains(&x.id) || x.state.active()); }
    pub fn clear_complete(&self) { self.jobs.lock().unwrap().retain(|x| !x.state.finished()); }

    /// Marks the next jobs as started, up to `max` at once, and returns them.
    pub fn take(&self, max: usize) -> Vec<Job> {
        let mut j = self.jobs.lock().unwrap();
        let mut room = max.max(1).saturating_sub(j.iter().filter(|x| x.state.active()).count());
        let mut out = vec![];
        for x in j.iter_mut() {
            if room == 0 { break; }
            if x.state == State::Pending { x.state = State::InProgress; x.log = "Encoding...".into(); out.push(x.clone()); room -= 1; }
        }
        out
    }
    fn set(jobs: &Mutex<Vec<Job>>, id: u32, state: State, log: String) {
        if let Some(x) = jobs.lock().unwrap().iter_mut().find(|x| x.id == id) { x.state = state; x.log = log; }
    }
    /// Starts whatever can start, each in its own thread. `wake` is called when something changes.
    pub fn pump(&self, max: usize, wake: impl Fn() + Send + Clone + 'static) {
        for job in self.take(max) {
            let (jobs, wake) = (self.jobs.clone(), wake.clone());
            std::thread::spawn(move || {
                let c = &job.control;
                let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match job.kind {
                    Kind::Encode => encode::run(&job.request, c),
                    Kind::Saturation => encode::saturation_check(&job.request, c),
                    Kind::Atmos(kbps) => crate::atmos::encode(&job.request, &job.output(), kbps, c).inspect(|log| { let _ = std::fs::write(job.log_file(), log); }),
                })).unwrap_or_else(|_| Err("The encoder stopped unexpectedly".into()));
                let canceled = || c.cancel.load(Relaxed);
                match work {
                    _ if canceled() => Self::set(&jobs, job.id, State::Canceled, "Canceled.".into()),
                    Err(e) => Self::set(&jobs, job.id, State::Error, e),
                    Ok(log) if job.kind == Kind::Saturation || !job.request.prefs.auto_verify => Self::set(&jobs, job.id, State::Completed, log),
                    Ok(log) => {
                        Self::set(&jobs, job.id, State::Verifying, log.clone());
                        wake();
                        let (report, ok) = encode::verify(&job.output(), c);
                        let log = format!("{log}\n{report}");
                        let _ = std::fs::write(job.log_file(), &log);
                        Self::set(&jobs, job.id, if canceled() { State::Canceled } else if ok { State::Passed } else { State::Failed }, log);
                    }
                }
                wake();
            });
        }
    }
    /// For tests: forces a job's state.
    pub fn force(&self, id: u32, state: State) { Self::set(&self.jobs, id, state, String::new()); }
}
