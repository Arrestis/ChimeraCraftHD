//! Starting. Like the DTS launcher this project recreates, the program
//! opens its window as a program of its own, prints nothing and finishes
//! with 0. Unlike it, it first watches the window for a few seconds, so a
//! failed start is reported.
//!
//! `--gui` skips that: it draws the window in this process, and everything
//! after it is an ordinary option of the window.

use std::ffi::OsString;
use std::process::{exit, Command, Stdio};
use std::time::{Duration, Instant};

const WINDOW: &str = "--gui";
/// How long the window must stay up to count as started. (Craft Anything
/// takes a program that quits within two seconds as one that failed.)
const WATCH: Duration = Duration::from_secs(4);

/// The window's arguments, or - when this is the starter - no return.
pub fn window_arguments() -> Vec<OsString> {
    let mut args = std::env::args_os();
    let me = args.next().unwrap_or_default();
    let rest: Vec<OsString> = args.collect();
    // Only development builds, the ones compared with the original, start
    // in two steps. Downloads open their window directly: an AppImage or a
    // Mac app would otherwise vanish from under its own window.
    if !cfg!(debug_assertions) {
        let skip = rest.first().is_some_and(|a| a == WINDOW) as usize;
        return std::iter::once(me).chain(rest.into_iter().skip(skip)).collect();
    }
    match rest.first().map(|a| a.to_string_lossy().into_owned()) {
        Some(a) if a == WINDOW => std::iter::once(me).chain(rest.into_iter().skip(1)).collect(),
        // The original ignores its arguments and stays silent.
        Some(a) if a.starts_with('-') => exit(0),
        _ => start(),
    }
}

fn start() -> ! {
    let Ok(me) = std::env::current_exe() else { exit(1) };
    let mut c = Command::new(me);
    c.arg(WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        use windows_sys::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        // Without this, whoever reads our output would wait for the
        // window to close.
        for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: clears one flag on this process's own handles.
            unsafe { SetHandleInformation(GetStdHandle(h), HANDLE_FLAG_INHERIT, 0) };
        }
    }
    let Ok(mut window) = c.spawn() else { exit(1) };
    let began = Instant::now();
    while began.elapsed() < WATCH {
        // Closed or failed early: pass its result on.
        if let Ok(Some(s)) = window.try_wait() {
            exit(s.code().unwrap_or(1));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    exit(0)
}
