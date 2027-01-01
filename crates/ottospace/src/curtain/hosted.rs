//! What this Mac's own worker (`taloplex-worker`) runs for other Macs, for the Curtain's counts and cities: read
//! from its control socket while the Curtain is up, off the main thread. It is in no list of ours.

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::curtain::Hosted;
use ottospace_core::{Action, Origin};
use ottospace_worker_core::control::{Req, State};

use crate::Workspace;
use client::Asked;

/// The worker's own: its home and socket, never a copy that drifts.
#[path = "../../../ottospace-worker/src/client.rs"]
mod client;

const EVERY: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Reader {
    asked: Option<Instant>,
    /// One ask at a time: a busy worker may take a while.
    reply: Option<Receiver<Vec<Hosted>>>,
    last: Vec<Hosted>,
}

/// Those at work or asking: one between turns is not counted, as a task here is not.
fn jobs(state: State) -> Vec<Hosted> {
    let live = state.jobs.into_iter().filter(|j| j.running && !j.cwd.is_empty() && (j.turn || j.waiting > 0));
    live.map(|j| Hosted { dir: j.cwd, asks: j.waiting > 0 }).collect()
}

fn read() -> Vec<Hosted> {
    let Ok(home) = client::home_dir() else { return Vec::new() };
    match client::ask(&home, &Req::State) {
        Asked::Reply(reply) => reply.state.map(|state| jobs(*state)).unwrap_or_default(),
        Asked::NotRunning | Asked::NoAnswer => Vec::new(),
    }
}

impl Workspace {
    pub(crate) fn read_hosted(&mut self, window: &Window, cx: &mut Context<Self>) {
        // A test run asks only a worker of its own home, never the user's.
        let set = |name| std::env::var_os(name).is_some();
        if self.model.curtain.is_none() || (set("OTTOSPACE_E2E") && !set("OTTOSPACE_HOME")) {
            self.curtain.hosted = Reader::default();
            return;
        }
        let reader = &mut self.curtain.hosted;
        if let Some(jobs) = reader.reply.as_ref().and_then(|reply| reply.try_recv().ok()) {
            reader.reply = None;
            if jobs != reader.last {
                reader.last = jobs.clone();
                self.dispatch(Action::SetHosted { jobs }, Origin::System, window, cx);
            }
            return;
        }
        if reader.reply.is_none() && reader.asked.is_none_or(|at| at.elapsed() >= EVERY) {
            let (send, reply) = channel();
            (reader.asked, reader.reply) = (Some(Instant::now()), Some(reply));
            std::thread::spawn(move || send.send(read()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_counts_while_in_a_turn_or_asking() {
        let row = |cwd: &str, running: bool, turn: bool, waiting: usize| {
            serde_json::json!({"id": "1", "main": "m", "main_key": "k", "alias": "a", "running": running,
                "lease_left": null, "cwd": cwd, "turn": turn, "waiting": waiting})
        };
        let rows = [
            row("/a", true, true, 0),
            row("/b", true, true, 1),
            row("/c", true, false, 0),
            row("/d", false, true, 0),
            row("", true, true, 0),
        ];
        let rows = rows.into_iter().map(|row| serde_json::from_value(row).unwrap()).collect();
        let hosted = |dir: &str, asks: bool| Hosted { dir: dir.into(), asks };
        assert_eq!(jobs(State { jobs: rows, ..State::default() }), [hosted("/a", false), hosted("/b", true)]);
    }
}
