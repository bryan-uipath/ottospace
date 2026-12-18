//! `ottospace-worker guard -- <program> <args>`: a job's first process, between the driver and the
//! runner CLI. It holds the read end of the worker's lifeline on fd 3: if the worker dies (a
//! crash, `kill -9`), the lifeline closes and the guard ends the job's every process (`tree`).
//! When the CLI exits by itself, the guard ends what it left, then exits as the CLI did. Its stdio
//! is the CLI's: the driver speaks through it.

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

use crate::tree;

/// The lifeline's fd in the guard.
pub(crate) const LIFELINE: i32 = 3;

pub(crate) fn guard(program: &str, args: &[&str]) -> Result<(), String> {
    let mark = tree::Mark::held().ok_or("guard: no job mark on fd 4")?;
    // SAFETY: fd 3 is the lifeline the worker put there; the CLI must not inherit it.
    unsafe { libc::fcntl(LIFELINE, libc::F_SETFD, libc::FD_CLOEXEC) };
    let mut child = Command::new(program).args(args).spawn().map_err(|e| format!("{program}: {e}"))?;
    let (me, leader) = (std::process::id() as i32, unsafe { libc::getpgrp() });
    std::thread::spawn(move || {
        // SAFETY: ours alone from here on.
        let mut lifeline = unsafe { std::fs::File::from_raw_fd(LIFELINE) };
        let mut byte = [0u8; 1];
        // The worker never writes: any return is its end.
        let _ = lifeline.read(&mut byte);
        let survivors = tree::sweep(&tree::System, Some(mark), Some(leader), me, || ());
        if !survivors.is_empty() {
            let _ = writeln!(
                std::io::stderr(),
                "ottospace-worker guard: the worker died; {} processes survive: {survivors:?}",
                survivors.len()
            );
        }
        std::process::exit(137);
    });
    let status = child.wait().map_err(|e| e.to_string())?;
    let survivors = tree::sweep(&tree::System, Some(mark), Some(leader), me, || ());
    if !survivors.is_empty() {
        let _ =
            writeln!(std::io::stderr(), "ottospace-worker guard: {} processes survive: {survivors:?}", survivors.len());
    }
    if let Some(signal) = status.signal() {
        // SAFETY: back to the default action, then the same signal: the driver sees it as the CLI's.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::kill(me, signal);
        }
    }
    std::process::exit(status.code().unwrap_or(1));
}
