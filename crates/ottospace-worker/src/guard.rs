//! `ottospace-worker guard -- <program> <args>`: a job's first process, between the driver and the
//! runner CLI. It holds the read end of the worker's lifeline on fd 3: if the worker dies (a
//! crash, `kill -9`), the lifeline closes and the guard ends the job's every process (`tree`).
//! On Linux it is the job's subreaper: a process whose parent ends becomes its child, not init's,
//! so none leaves the job's tree. When the CLI exits by itself, the guard ends what it left, then exits as the CLI did. Its stdio
//! is the CLI's: the driver speaks through it.

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus};

use crate::tree;

/// The lifeline's fd in the guard.
pub(crate) const LIFELINE: i32 = 3;

pub(crate) fn guard(program: &str, args: &[&str]) -> Result<(), String> {
    let mark = tree::Mark::held().ok_or("guard: no job mark on fd 4")?;
    // SAFETY: fd 3 is the lifeline the worker put there; the CLI must not inherit it.
    unsafe { libc::fcntl(LIFELINE, libc::F_SETFD, libc::FD_CLOEXEC) };
    // SAFETY: plain integers. Before the CLI starts, so nothing it starts is missed.
    #[cfg(target_os = "linux")]
    if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } != 0 {
        return Err(format!("guard: subreaper: {}", std::io::Error::last_os_error()));
    }
    let child = Command::new(program).args(args).spawn().map_err(|e| format!("{program}: {e}"))?;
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
    let status = wait(child).map_err(|e| e.to_string())?;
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

/// The CLI's exit. On Linux every other child is reaped on the way: the job's orphans are the
/// guard's, and would stay as zombies until the job ends.
fn wait(mut child: Child) -> std::io::Result<ExitStatus> {
    #[cfg(target_os = "macos")]
    return child.wait();
    #[cfg(target_os = "linux")]
    loop {
        let mut status = 0;
        // SAFETY: an int it writes.
        match unsafe { libc::waitpid(-1, &mut status, 0) } {
            -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            -1 => return child.wait(),
            pid if pid == child.id() as i32 => return Ok(ExitStatus::from_raw(status)),
            _ => {}
        }
    }
}
