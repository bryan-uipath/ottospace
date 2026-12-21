//! `ottospace-worker-window`: the remote worker's window on its own screen (plan §3, §5, slice
//! 4a). Pairing (the code `S`, the main's six digits, Allow or Reject, what the worker allows), the
//! policy (only this window, the local user, changes it; each save bumps its revision), the jobs
//! with Stop and Stop all, Remove a main, and the lock (app control paused while locked).
//!
//! It holds nothing itself: it asks the running worker over `<home>/worker/control.sock` and runs
//! `ottospace-worker pair` for a pairing.

#[cfg(target_os = "macos")]
mod window;

#[cfg(target_os = "macos")]
fn main() {
    window::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("ottospace-worker-window: macOS only for now (Windows: slice 4b)");
    std::process::exit(2);
}
