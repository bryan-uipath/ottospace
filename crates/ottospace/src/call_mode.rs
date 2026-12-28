//! Call mode, carried out (`docs/ai/call-mode.md`): whether another app uses a microphone, and while
//! the core says so, what agents run put in macOS's background, on the efficiency cores.

use std::collections::HashMap;

use gpui::{Context, Window};
use ottospace_core::call_mode::{CallMode, Mode};
use ottospace_core::runner::RunnerId;
use ottospace_core::settings::Settings;
use ottospace_core::{Action, Origin};
use ottospace_mac::{meeting, process};

use crate::{Workspace, config};

/// Whether a call is on. `None`: not known, so what was heard last stands.
pub fn hear() -> Option<bool> {
    match meeting::call() {
        meeting::Call::InCall => Some(true),
        meeting::Call::NotInCall => Some(false),
        meeting::Call::Unknown => None,
    }
}

/// The settings' pick, for the core, if it differs. An On is kept while the file still says Auto.
pub fn from_settings(settings: &Settings, held: &CallMode) -> Option<Action> {
    let mode = settings.call_mode.unwrap_or_default();
    (mode.saved() != held.mode.saved()).then_some(Action::CallMode { mode })
}

/// What was put in the background, to put it back.
#[derive(Default)]
pub struct GivesWay {
    /// By pid, when each started: a pid used again is another process.
    held: HashMap<i32, u64>,
    /// Nothing is left to put back. False at launch: a run that crashed in a call left some.
    settled: bool,
}

impl GivesWay {
    /// Puts what the agents among `roots`' processes run in the background (`on`), or back. Said every
    /// 2 s: a command started since joins then, and what one in the background starts follows it by
    /// itself. How many are held.
    pub fn sweep(&mut self, roots: &[i32], on: bool) -> usize {
        self.held.retain(|pid, began| process::started(*pid) == Some(*began));
        if on {
            self.settled = false;
            for pid in commands(roots) {
                let slowed = process::in_background(pid) || process::set_background(pid, true);
                self.held.extend(process::started(pid).filter(|_| slowed).map(|began| (pid, began)));
            }
        } else if !self.settled {
            // Those held too: one whose agent ended is in no tree now. Again until none is found: one
            // may start while its parent is put back.
            let held = self.held.keys().flat_map(|pid| process::tree(*pid)).map(|p| p.pid);
            let mut found: Vec<i32> = held.chain(commands(roots)).filter(|pid| process::in_background(*pid)).collect();
            found.sort_unstable();
            found.dedup();
            let back = found.iter().filter(|pid| process::set_background(**pid, false)).count();
            self.held.clear();
            self.settled = back == 0;
        }
        self.held.len()
    }
}

/// Every process under an agent in `roots`' trees: what it runs, never the agent, so it still answers
/// at once; nor what the user runs in a terminal.
fn commands(roots: &[i32]) -> Vec<i32> {
    let mut found = Vec::new();
    for root in roots {
        // As `pane_runners`: an agent is at most three levels under the shell.
        let mut queue = vec![(*root, 0)];
        while let Some((pid, depth)) = queue.pop() {
            let arg0 = process::args(pid).and_then(|args| args.into_iter().next());
            if arg0.as_deref().and_then(RunnerId::of_program).is_some() {
                found.extend(process::tree(pid).into_iter().map(|p| p.pid).filter(|under| *under != pid));
            } else if depth < 3 {
                queue.extend(process::children(pid).into_iter().map(|child| (child, depth + 1)));
            }
        }
    }
    found
}

impl Workspace {
    /// Whether a call is on, told to the core when `UsageReader` heard a change.
    pub fn read_call(&mut self, window: &Window, cx: &mut Context<Self>) {
        let heard = self.usage_reader.as_ref().and_then(|reader| reader.call.try_iter().last());
        if let Some(in_call) = heard {
            drop(self.dispatch(Action::CallHeard { in_call }, Origin::System, window, cx));
            cx.notify();
        }
    }

    /// `Effect::SaveCallMode`: the user's pick, in the settings file.
    pub fn save_call_mode(&mut self, mode: Mode) {
        if let Err(why) = config::save_value("call_mode", &serde_json::json!(mode)) {
            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
        }
    }
}
