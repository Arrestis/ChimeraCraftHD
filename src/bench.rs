//! Hidden speed test (`--bench <seconds>`): draws as fast as the screen
//! allows in a normal, visible window that does not take focus, then
//! prints how smooth it was and exits. Used to check that the interface
//! keeps up with the display.

use eframe::glow::HasContext as _;
use std::time::{Duration, Instant};

pub struct Bench {
    seconds: f32,
    started: Option<Instant>,
    last: Option<Instant>,
    intervals_ms: Vec<f32>,
    update_ms: Vec<f32>,
    cpu_ms: Vec<f32>,
    renderer: String,
}

impl Bench {
    pub fn new(seconds: f32) -> Self {
        Self {
            seconds,
            started: None,
            last: None,
            intervals_ms: Vec::new(),
            update_ms: Vec::new(),
            cpu_ms: Vec::new(),
            renderer: String::new(),
        }
    }

    /// Call at the start of every frame. `force_repaint` is off when the
    /// test should see the program's own pacing (e.g. while encoding).
    pub fn frame_start(&mut self, ctx: &egui::Context, frame: &eframe::Frame, force_repaint: bool) -> Instant {
        let now = Instant::now();
        let started = *self.started.get_or_insert(now);
        // The first second is start-up (fonts, textures): not counted.
        if now - started > Duration::from_secs(1) {
            if let Some(last) = self.last {
                self.intervals_ms.push((now - last).as_secs_f32() * 1000.0);
            }
            if let Some(cpu) = frame.info().cpu_usage {
                self.cpu_ms.push(cpu * 1000.0);
            }
        }
        self.last = Some(now);
        if self.renderer.is_empty() {
            if let Some(gl) = frame.gl() {
                // SAFETY: plain information query on the current context.
                self.renderer = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
            }
        }
        if (now - started).as_secs_f32() > self.seconds + 1.0 {
            self.report();
            crate::stop_running_ffmpeg();
            std::process::exit(0);
        }
        if force_repaint {
            ctx.request_repaint();
        }
        now
    }

    /// Call at the end of every frame with what `frame_start` returned.
    pub fn frame_end(&mut self, start: Instant) {
        self.update_ms.push(start.elapsed().as_secs_f32() * 1000.0);
    }

    fn report(&self) {
        let line = |name: &str, v: &[f32]| {
            let mut v = v.to_vec();
            v.sort_by(|a, b| a.total_cmp(b));
            if v.is_empty() {
                return;
            }
            let at = |p: f32| v[((v.len() - 1) as f32 * p) as usize];
            println!(
                "{:<22} frames {:>5}  median {:>7.2} ms  p95 {:>7.2}  worst {:>7.2}",
                name,
                v.len(),
                at(0.5),
                at(0.95),
                at(1.0)
            );
        };
        println!("drawn by: {}", self.renderer);
        line("time between frames", &self.intervals_ms);
        line("building the screen", &self.update_ms);
        line("whole frame (eframe)", &self.cpu_ms);
    }
}
