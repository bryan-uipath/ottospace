//! `ottospace-worker-window`: the remote worker's window on its own screen (plan §3, §5, slice
//! 4a). Pairing (the code `S`, the main's six digits, Allow or Reject, what the worker allows), the
//! policy (only this window, the local user, changes it; each save bumps its revision), the jobs
//! with Stop and Stop all, Remove a main, and the lock (app control paused while locked).
//!
//! It holds nothing itself: it asks the running worker over `<home>/worker/control.sock` (on
//! Windows the named pipe `<home>\worker\control.pipe` names) and runs `ottospace-worker pair` for
//! a pairing. `--start-worker` (start at login on Windows) starts the worker and opens no window.

// No console window of its own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(target_os = "macos", windows))]
mod window;

#[cfg(any(target_os = "macos", windows))]
fn main() {
    window::main();
}

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {
    eprintln!("ottospace-worker-window: macOS and Windows only for now");
    std::process::exit(2);
}
