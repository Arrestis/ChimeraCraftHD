//! Draws every screen in memory (no window) to make sure nothing breaks.
use eframe::egui::{self, accesskit, Event, PointerButton, Pos2, Rect, Vec2};
use std::path::PathBuf;
use std::time::Duration;
use suite::audio::{write_wav, AudioInfo};
use suite::encode::{run, Control, Request};
use suite::settings::{EncoderSettings, Inputs, Prefs};
use suite::ui;

/// A window in memory that can be read and clicked.
struct Screen { ctx: egui::Context, app: ui::App, seen: Vec<(String, Pos2)> }
impl Screen {
    fn new(view: &str, files: &[PathBuf]) -> Screen {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Screen { ctx, app: ui::test_app(view, files), seen: vec![] }
    }
    fn step(&mut self, events: Vec<Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1510.0, 860.0))), events, ..Default::default() };
        let app = &mut self.app;
        let out = self.ctx.run(input, |ctx| { app.tick(ctx); app.show(ctx); });
        // Turning the picture into triangles catches bad shapes too.
        self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let nodes: Vec<(accesskit::NodeId, accesskit::Node)> = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        self.seen = nodes.iter().filter_map(|(_, n)| {
            let b = n.bounds()?;
            Some((n.name()?.to_string(), Pos2::new((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0)))
        }).collect();
    }
    fn wait(&mut self, frames: usize) { for _ in 0..frames { self.step(vec![]); std::thread::sleep(Duration::from_millis(40)); } }
    fn shows(&self, text: &str) -> bool { self.seen.iter().any(|(t, _)| t.contains(text)) }
    fn click(&mut self, label: &str) {
        let pos = self.seen.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("no {label}: {:?}", self.seen)).1;
        let press = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(vec![press(true)]);
        self.step(vec![press(false)]);
    }
}
fn shoot(view: &str, files: &[PathBuf], expect: &str, click: &str) {
    let mut s = Screen::new(view, files);
    s.wait(12);
    assert!(s.shows(expect), "{view}: {expect} isn't there: {:?}", s.seen);
    if !click.is_empty() { s.click(click); s.wait(12); }
}
#[test]
fn every_screen_draws() {
    let dir = std::env::temp_dir().join(format!("hdsuite_screens_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A real 7.1 stream to show.
    let s = EncoderSettings { folder: dir.display().to_string(), name: "demo".into(), start: "01:00:00:00".into(), ..Default::default() };
    let ch = s.channels();
    let mut inputs = Inputs::default();
    let mut files = vec![];
    for (i, c) in ch.iter().enumerate() {
        let f = dir.join(format!("Demo_{c}.wav"));
        let x: Vec<i32> = (0..48000 * 6).map(|k| { let t = k as f64 / 48000.0; ((t * 400.0 * (i + 1) as f64).sin() * 3e6 * (t * (0.5 + i as f64 * 0.2)).sin().abs()) as i32 }).collect();
        write_wav(&f, 48000, 24, &[x], None).unwrap();
        inputs.load(&ch, i, AudioInfo::open(&f).unwrap()).unwrap();
        files.push(f);
    }
    let r = Request { settings: s, inputs, prefs: Prefs::default() };
    run(&r, &Control::default()).unwrap();
    let stream = vec![r.settings.output()];
    shoot("encoder", &files[..1], "Input Files", "");
    if suite::external::ffmpeg() {
        // Stereo music at another sample rate, then the missing channels.
        let song = dir.join("song.flac");
        assert!(std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(900*t)|0.3*sin(1300*t)':s=44100:d=3:c=stereo"]).arg(&song).status().unwrap().success());
        let mut s = Screen::new("encoder", &[song]);
        s.wait(80);
        s.click("Fill Empty Channels");
        s.wait(80);
        assert!(s.shows("Made from the other channels"), "{:?}", s.seen);
    }
    shoot("encoder", &[], "Input Files", "ENCODE");
    shoot("encoder_atmos", &files[..1], "Bit Rate (kbps):", "");
    shoot("atmos", &files[..1], "MAKE ATMOS", "");
    shoot("bitstream", &[], "Seamless Branching", "");
    shoot("downmix", &[], "Downmix to 5.1", "Enable Downmix to 2.0");
    shoot("player", &stream, "Downmix Monitor", "to 2.0");
    for i in 0..9 { shoot(&format!("tool{i}"), &stream, "TRIM", if i == 8 { "ANALYZE" } else { "" }); }
    assert!(dir.join("demo.dtspbr").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
