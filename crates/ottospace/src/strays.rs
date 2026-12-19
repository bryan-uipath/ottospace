//! Agents an earlier ottospace started and left running: it ended (killed, crashed) without
//! stopping them, so they hold their sessions with no terminal to quit them in. Each run keeps its
//! agents' process groups (`Driver::spawn`: its own session) in `<home>/agents`; the next reads it.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ottospace_core::sessions::Stray;
use ottospace_mac::process;

/// `pid started_ms` a line: each agent's group leader and when it started (a reused pid differs).
const FILE: &str = "agents";

/// How often the processes are looked through while a watched conversation shows.
const EVERY: Duration = Duration::from_secs(2);

/// A group leader as recorded: its pid and start.
type Leader = (i32, u64);

fn file() -> Option<PathBuf> {
    crate::config::get().home.as_ref().map(|home| home.join(FILE))
}

fn parse(text: &str) -> Vec<Leader> {
    let line = |line: &str| {
        let (pid, at) = line.split_once(' ')?;
        Some((pid.parse().ok().filter(|pid| *pid > 1)?, at.parse().ok()?))
    };
    text.lines().filter_map(line).collect()
}

/// The leaders the file names, left by their ottospace (`left`). This run's are not: their parent lives.
fn read() -> Vec<Leader> {
    let text = file().and_then(|file| std::fs::read_to_string(file).ok()).unwrap_or_default();
    parse(&text).into_iter().filter(|leader| left(*leader)).collect()
}

/// A recorded start within this of the process's is its own: a pid reused so soon is not credible.
const SAME_START_MS: u64 = 2_000;

/// True if `leader` is still that process, an agent's group left by its ottospace: launchd's child
/// now, its own session's leader, started when recorded. Checked again before a stop.
fn left((pid, started): Leader) -> bool {
    // SAFETY: `getsid` takes a plain integer and touches no memory of ours.
    let leads = unsafe { libc::getsid(pid) } == pid;
    let same = process::started(pid).is_some_and(|at| at.abs_diff(started) < SAME_START_MS);
    leads && process::parent(pid) == Some(1) && same
}

/// The sessions such agents hold, by what their runners record of their processes: the leader
/// itself (its shell `exec`ed it) or a child (the shell runs it).
fn find() -> Vec<Stray> {
    let Some(dirs) = crate::config::session_dirs() else { return Vec::new() };
    let readers = ottospace_sessions::readers(&dirs);
    let mut strays = Vec::new();
    for (leader, started) in read() {
        let Ok(group) = u32::try_from(leader) else { continue };
        for pid in std::iter::once(leader).chain(process::children(leader)) {
            let Ok(holder) = u32::try_from(pid) else { continue };
            for reader in &readers {
                let runner = reader.runner();
                let Some(held) = reader.process(holder).filter(|_| runner.spec().disk.held) else { continue };
                // The record is this process's, not one gone whose pid it has.
                if ottospace_core::sessions::holds(process::started(pid), held.recorded) {
                    strays.push(Stray { runner: runner.name().into(), id: held.id, group, started });
                }
            }
        }
    }
    strays
}

/// The strays last found, and this run's agents as last written.
#[derive(Default)]
pub(crate) struct Scan {
    at: Option<Instant>,
    answer: Option<Receiver<Vec<Stray>>>,
    last: Vec<Stray>,
    written: Option<Vec<i32>>,
}

impl Scan {
    /// This run's agents (`Driver::pid`), written when they change, with the earlier runs' still
    /// left: a stray outlives another unclean end.
    pub(crate) fn note(&mut self, groups: impl Iterator<Item = i32>) {
        let ours: Vec<i32> = groups.collect();
        let Some(file) = file().filter(|_| self.written.as_ref() != Some(&ours)) else { return };
        let started = ours.iter().filter_map(|pid| Some((*pid, process::started(*pid)?)));
        let text: String = started.chain(read()).map(|(pid, at)| format!("{pid} {at}\n")).collect();
        let part = file.with_extension("part");
        if std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &file)).is_ok() {
            self.written = Some(ours);
        }
    }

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

    /// Kills a stray's process group (the agent, its shell and tools) if it is still the one
    /// recorded, and waits a little for them to be gone: the session is read again next.
    pub(crate) fn stop(&mut self, group: u32, started: u64) {
        self.at = None;
        let Ok(group) = i32::try_from(group) else { return };
        if !read().contains(&(group, started)) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_pids_and_starts_and_nothing_else() {
        assert_eq!(parse("12 1000\nx 1\n1 5\n0 5\n-3 5\n7\n8 y\n9 2000\n"), [(12, 1000), (9, 2000)]);
    }
}
