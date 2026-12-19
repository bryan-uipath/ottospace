//! Agents an earlier ottospace started and left running: it ended (killed, crashed) without
//! stopping them, so they hold their sessions with no terminal to quit them in. Each runs in a
//! login shell of its own session (`Driver::spawn`), marked `ottospace-agent`, now launchd's child.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ottospace_core::sessions::Stray;
use ottospace_mac::process;

/// The marker in an agent's shell's arguments: `$SHELL -lic <script> ottospace-agent <argv…>`.
const MARK: &str = "ottospace-agent";

/// How often the processes are looked through while a watched conversation shows.
const EVERY: Duration = Duration::from_secs(2);

/// True if `pid` is an agent's shell an earlier ottospace left: launchd's child, its own
/// session's leader, marked. Checked again before a stop: its pid may have been reused.
fn left(pid: i32) -> bool {
    // SAFETY: `getsid` takes a plain integer and touches no memory of ours.
    let leader = unsafe { libc::getsid(pid) } == pid;
    leader
        && process::parent(pid) == Some(1)
        && process::args(pid).is_some_and(|args| args.get(3).is_some_and(|a| a == MARK))
}

/// The sessions such agents hold, by what their runners record of their processes.
fn find() -> Vec<Stray> {
    let Some(dirs) = crate::config::session_dirs() else { return Vec::new() };
    let readers = ottospace_sessions::readers(&dirs);
    let mut strays = Vec::new();
    for shell in process::children(1).into_iter().filter(|pid| left(*pid)) {
        for child in process::children(shell) {
            let Ok(pid) = u32::try_from(child) else { continue };
            for reader in &readers {
                let runner = reader.runner();
                let Some(held) = reader.process(pid).filter(|_| runner.spec().disk.held) else { continue };
                // The record is this process's, not one gone whose pid it has.
                if !ottospace_core::sessions::holds(process::started(child), held.recorded) {
                    continue;
                }
                let group = u32::try_from(shell).unwrap_or_default();
                strays.push(Stray { runner: runner.name().into(), id: held.id, group });
            }
        }
    }
    strays
}

/// Kills a stray's process group (its shell, the agent and its tools), if it is still one.
pub(crate) fn stop(group: u32) {
    let Ok(group) = i32::try_from(group) else { return };
    if group > 1 && left(group) {
        // SAFETY: plain integers.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
}

/// Looks for strays on a thread, at most every `EVERY`.
#[derive(Default)]
pub(crate) struct Scan {
    at: Option<Instant>,
    answer: Option<Receiver<Vec<Stray>>>,
    last: Vec<Stray>,
}

impl Scan {
    /// The strays found, when they changed. `wanted`: a watched conversation shows; else none.
    pub(crate) fn poll(&mut self, wanted: bool) -> Option<Vec<Stray>> {
        if let Some(answer) = &self.answer {
            match answer.try_recv() {
                Ok(found) => {
                    self.answer = None;
                    if found == self.last {
                        return None;
                    }
                    self.last = found.clone();
                    return Some(found);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => self.answer = None,
            }
        }
        // None wanted: told once that none are known.
        if !wanted {
            return (!std::mem::take(&mut self.last).is_empty()).then(Vec::new);
        }
        if self.at.is_some_and(|at| at.elapsed() < EVERY) {
            return None;
        }
        self.at = Some(Instant::now());
        let (send, answer) = mpsc::channel();
        self.answer = Some(answer);
        std::thread::spawn(move || {
            let _ = send.send(find());
            ottospace_mac::wake::post();
        });
        None
    }

    /// Look again at the next poll: one was just stopped.
    pub(crate) fn again(&mut self) {
        self.at = None;
    }
}
