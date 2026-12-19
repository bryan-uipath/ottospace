//! Agents an earlier ottospace started and left running: it ended (killed, crashed) without
//! stopping them, so they hold their sessions with no terminal to quit them in. Each runs in a
//! login shell of its own session (`Driver::spawn`), marked `ottospace-agent`, now launchd's child.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ottospace_core::sessions::Stray;
use ottospace_mac::process;

/// The marker in an agent's shell's arguments: `$SHELL -lic <script> ottospace-agent <argv…>`. A
/// shell that `exec`s its program loses it: the environment (`VAR`) keeps it.
const MARK: &str = "ottospace-agent";

/// Set in each agent's environment (`conversation::start_native`): it survives `exec`.
pub(crate) const VAR: &str = "OTTOSPACE_AGENT";

/// How often the processes are looked through while a watched conversation shows.
const EVERY: Duration = Duration::from_secs(2);

/// True if `pid` leads an agent's process group an earlier ottospace left: launchd's child, its
/// own session's leader, marked. Checked again before a stop: its pid may have been reused.
fn left(pid: i32) -> bool {
    // SAFETY: `getsid` takes a plain integer and touches no memory of ours.
    let leader = unsafe { libc::getsid(pid) } == pid;
    let marked = || {
        let set = format!("{VAR}=1");
        process::args(pid).is_some_and(|args| args.get(3).is_some_and(|a| a == MARK))
            || process::env(pid).is_some_and(|env| env.contains(&set))
    };
    leader && process::parent(pid) == Some(1) && marked()
}

/// The sessions such agents hold, by what their runners record of their processes: the leader
/// itself (its shell `exec`ed it) or a child (the shell runs it).
fn find() -> Vec<Stray> {
    let Some(dirs) = crate::config::session_dirs() else { return Vec::new() };
    let readers = ottospace_sessions::readers(&dirs);
    let mut strays = Vec::new();
    for leader in process::children(1).into_iter().filter(|pid| left(*pid)) {
        let Ok(group) = u32::try_from(leader) else { continue };
        for pid in std::iter::once(leader).chain(process::children(leader)) {
            let Ok(holder) = u32::try_from(pid) else { continue };
            for reader in &readers {
                let runner = reader.runner();
                let Some(held) = reader.process(holder).filter(|_| runner.spec().disk.held) else { continue };
                // The record is this process's, not one gone whose pid it has.
                if ottospace_core::sessions::holds(process::started(pid), held.recorded) {
                    strays.push(Stray { runner: runner.name().into(), id: held.id, group });
                }
            }
        }
    }
    strays
}

/// Kills a stray's process group (the agent, its shell and tools), if it is still one, and waits
/// a little for them to be gone: the session is read again next (`Effect::ReadSession`).
pub(crate) fn stop(group: u32) {
    let Ok(group) = i32::try_from(group) else { return };
    if group <= 1 || !left(group) {
        return;
    }
    let pids: Vec<i32> = std::iter::once(group).chain(process::children(group)).collect();
    // SAFETY: plain integers.
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let since = Instant::now();
    while pids.iter().any(|pid| process::alive(*pid)) && since.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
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
