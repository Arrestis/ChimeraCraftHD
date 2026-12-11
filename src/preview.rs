//! Moving video preview while encoding.
//!
//! A background thread runs one low-priority ffmpeg that decodes the
//! source to small raw pictures, and plays them at normal speed from the
//! point the encode has reached. When a fast encode gets more than a few
//! seconds ahead the preview jumps forward to catch up; when a slow encode
//! falls behind, the preview waits for it. It only ever reads the source,
//! so it can't disturb the file being written.

use std::io::Read;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const WIDTH: usize = 480;
pub const HEIGHT: usize = 270;
pub const FPS: f32 = 24.0;
/// How far (seconds of video) the preview may lag before it jumps ahead.
const MAX_LAG: f32 = 4.0;

pub enum PreviewMsg {
    Duration(f32),
    Frame { image: egui::ColorImage, at: f32 },
    NoVideo,
}

/// Controls shared with the preview thread.
struct Shared {
    progress: AtomicU32,
    paused: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A running preview; dropping it stops the thread and its ffmpeg.
pub struct PreviewPlayer {
    pub rx: mpsc::Receiver<PreviewMsg>,
    shared: Arc<Shared>,
}

impl PreviewPlayer {
    pub fn start(ffmpeg: String, ffprobe: String, source: String, ctx: egui::Context) -> Self {
        // A short queue: when the window is busy, frames are dropped
        // rather than piling up.
        let (tx, rx) = mpsc::sync_channel(3);
        let shared = Arc::new(Shared {
            progress: AtomicU32::new(0f32.to_bits()),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let theirs = shared.clone();
        std::thread::spawn(move || play(&ffmpeg, &ffprobe, &source, &theirs, &tx, &ctx));
        Self { rx, shared }
    }

    pub fn update(&self, progress: f32, paused: bool) {
        self.shared.progress.store(progress.to_bits(), Ordering::Relaxed);
        self.shared.paused.store(paused, Ordering::Relaxed);
    }
}

impl Drop for PreviewPlayer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

fn spawn_decoder(ffmpeg: &str, source: &str, at: f32) -> Option<Child> {
    let filter = format!(
        "fps={FPS},scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=decrease,pad={WIDTH}:{HEIGHT}:(ow-iw)/2:(oh-ih)/2"
    );
    let mut cmd = crate::tool_command(ffmpeg);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        // No console window, and below-normal priority so the real
        // encode always comes first.
        cmd.creation_flags(crate::CREATE_NO_WINDOW | 0x0000_4000);
    }
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-ss", &format!("{:.3}", at), "-i", source])
        .args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &filter])
        .args(["-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Wait, staying responsive to being stopped. False = stop now.
fn nap(shared: &Shared, total: Duration) -> bool {
    let end = Instant::now() + total;
    while Instant::now() < end {
        if shared.stopped() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    !shared.stopped()
}

fn play(
    ffmpeg: &str,
    ffprobe: &str,
    source: &str,
    shared: &Shared,
    tx: &mpsc::SyncSender<PreviewMsg>,
    ctx: &egui::Context,
) {
    let duration = crate::probe_duration_secs(source, ffprobe);
    if tx.send(PreviewMsg::Duration(duration)).is_err() {
        return;
    }
    let frame_time = Duration::from_secs_f32(1.0 / FPS);
    let mut pixels = vec![0u8; WIDTH * HEIGHT * 3];
    let mut shown_any = false;
    while !shared.stopped() {
        let at = crate::preview_seek_secs(duration, shared.progress());
        let Some(mut child) = spawn_decoder(ffmpeg, source, at) else {
            let _ = tx.try_send(PreviewMsg::NoVideo);
            return;
        };
        let running = crate::RunningChild::register(&mut child);
        let mut frames = 0u32;
        if let Some(mut out) = child.stdout.take() {
            let mut due = Instant::now();
            while out.read_exact(&mut pixels).is_ok() {
                let t = at + frames as f32 / FPS;
                frames += 1;
                // Hold until this frame's turn, and while the encode is
                // paused or hasn't reached this point yet.
                loop {
                    if shared.stopped() {
                        break;
                    }
                    let ahead = duration > 0.0 && t > duration * shared.progress() + 0.5;
                    let now = Instant::now();
                    if ahead || shared.paused.load(Ordering::Relaxed) {
                        due = now + frame_time;
                    } else if now >= due {
                        break;
                    }
                    let wait = due.saturating_duration_since(now);
                    std::thread::sleep(wait.clamp(Duration::from_millis(1), Duration::from_millis(40)));
                }
                if shared.stopped() {
                    break;
                }
                // Never try to make up for lost time with a burst.
                due = (due + frame_time).max(Instant::now());
                shown_any = true;
                let image = egui::ColorImage::from_rgb([WIDTH, HEIGHT], &pixels);
                match tx.try_send(PreviewMsg::Frame { image, at: t }) {
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                    _ => ctx.request_repaint(),
                }
                let lag = duration * shared.progress() - t;
                if lag > MAX_LAG && frames as f32 > FPS * 2.0 {
                    break; // jump ahead to where the encode is now
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        drop(running);
        if !shown_any {
            let _ = tx.try_send(PreviewMsg::NoVideo);
            ctx.request_repaint();
            return;
        }
        if (frames as f32) < FPS && !nap(shared, Duration::from_millis(500)) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With ffmpeg here (skipped without): the preview really plays, at a
    /// steady rate, starts where the encode is and jumps when it races on.
    #[test]
    fn real_ffmpeg_preview_plays_and_keeps_up() {
        let Some(ff) = crate::find_tool("ffmpeg") else { return };
        let probe = crate::find_tool("ffprobe").unwrap_or_default();
        let src = std::env::temp_dir().join(format!("chimeracrafthd_preview_{}.mp4", std::process::id()));
        let made = crate::tool_command(&ff)
            .args(["-y", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=25:duration=60"])
            .args(["-c:v", "mpeg4", "-g", "25"])
            .arg(&src)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let player = PreviewPlayer::start(ff, probe, src.to_string_lossy().to_string(), egui::Context::default());
        player.update(0.5, false); // the encode is at 30 s of 60
        let mut times: Vec<f32> = Vec::new();
        let mut collect = |secs: f32, progress: f32| {
            let end = Instant::now() + Duration::from_secs_f32(secs);
            times.clear();
            let mut p = progress;
            while Instant::now() < end {
                p += 0.0005; // the encode moves along at ~3x speed
                player.update(p.min(1.0), false);
                while let Ok(m) = player.rx.try_recv() {
                    match m {
                        PreviewMsg::Frame { at, image } => {
                            assert_eq!(image.size, [WIDTH, HEIGHT]);
                            times.push(at);
                        }
                        PreviewMsg::Duration(d) => assert!((d - 60.0).abs() < 1.0, "{d}"),
                        PreviewMsg::NoVideo => panic!("no picture"),
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            times.clone()
        };
        let first = collect(2.5, 0.5);
        // 60 at full speed; far fewer on a busy build machine.
        assert!(first.len() >= 10, "only {} frames in 2.5 s", first.len());
        assert!(first[0] > 29.0, "starts at {}", first[0]);
        assert!(first.windows(2).all(|w| w[1] > w[0]), "{first:?}");
        // The encode leaps ahead: the preview follows it.
        let second = collect(3.5, 0.85);
        assert!(second.last().copied().unwrap_or(0.0) > 50.0, "{second:?}");
        drop(player);
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_file(&src);
    }
}
