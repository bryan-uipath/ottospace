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
}

impl GivesWay {
    /// Puts what the agents among `roots`' processes run in the background (`on`), or back. Called every
    /// 2 s: a command started since joins then, and what one in the background starts follows it by
    /// itself. How many are held.
    pub fn sweep(&mut self, roots: &[i32], on: bool) -> usize {
        self.held.retain(|pid, began| process::started(*pid) == Some(*began));
        // What those held started, too: one whose agent ended is in no agent's tree now.
        let under: Vec<i32> = self.held.keys().flat_map(|pid| process::tree(*pid)).map(|p| p.pid).collect();
        if on {
            for pid in under.into_iter().chain(commands(roots)) {
                if process::set_background(pid, true) {
                    self.held.extend(process::started(pid).map(|began| (pid, began)));
                }
            }
        } else {
            let slowed = under.into_iter().filter(|pid| process::in_background(*pid));
            // Held until none is found: one may start, or exec, while it is put back.
            if slowed.filter(|pid| process::set_background(*pid, false)).count() == 0 {
                self.held.clear();
            }
        }
        self.held.len()
    }
}

/// The most processes looked through for agents.
const LOOKED: usize = 2000;

/// Every process under an agent in `roots`' trees, however deep (`login`, `zsh`, `npx`, `node`, `codex`):
/// what it runs, never the agent, so it still answers at once; nor what the user runs in a terminal.
fn commands(roots: &[i32]) -> Vec<i32> {
    let (mut found, mut queue, mut looked) = (Vec::new(), roots.to_vec(), 0);
    while let Some(pid) = queue.pop().filter(|_| looked < LOOKED) {
        looked += 1;
        let arg0 = process::args(pid).and_then(|args| args.into_iter().next());
        if arg0.as_deref().and_then(RunnerId::of_program).is_some() {
            found.extend(process::tree(pid).into_iter().map(|p| p.pid).filter(|under| *under != pid));
        } else {
            queue.extend(process::children(pid));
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
        }
    }

    /// `Effect::SaveCallMode`: the user's pick, in the settings file.
    pub fn save_call_mode(&mut self, mode: Mode) {
        if let Err(why) = config::save_value("call_mode", &serde_json::json!(mode)) {
            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    use super::*;

    /// An agent four levels down is found; what it left running when it ended is put back, with what
    /// that has started since.
    #[test]
    fn what_an_agent_left_running_is_put_back_with_its_children() {
        // An agent running this in a call: all of it is in the background already.
        if process::in_background(std::process::id() as i32) {
            return eprintln!("skipped: call mode slows this test run");
        }
        // bash, thrice, each waiting on the next; the last is `claude`, its command below it.
        let command = r#"echo $$; read go; sleep 30 & echo $!; wait"#;
        let mut shell = Command::new("/bin/bash")
            .args(["-c", r#"/bin/bash -c '/bin/bash -c "$NEXT"; :'; :"#])
            .env("NEXT", r#"(exec -a claude /bin/bash -c "$AGENT"); :"#)
            .env("AGENT", r#"exec 3<&0; /bin/sh -c "$COMMAND" <&3 & wait"#)
            .env("COMMAND", command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (root, mut lines) = (shell.id() as i32, BufReader::new(shell.stdout.take().unwrap()).lines());
        let mut pid = || lines.next().unwrap().unwrap().parse::<i32>().unwrap();
        let command = pid();
        let agent = process::parent(command).unwrap();
        let mut gives = GivesWay::default();
        assert_eq!(gives.sweep(&[root], true), 1);
        assert!(process::in_background(command) && !process::in_background(agent));
        // The agent ends; its command runs on, and starts another.
        Command::new("/bin/kill").args(["-9", &agent.to_string()]).status().unwrap();
        shell.stdin.take().unwrap().write_all(b"go\n").unwrap();
        let child = pid();
        assert!(process::in_background(child));
        assert_eq!(gives.sweep(&[root], true), 2, "both held, under no agent now");
        // Again until none is found: one put back as it execs is in the background after.
        assert!((0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            gives.sweep(&[root], false) == 0
        }));
        assert!(!process::in_background(command) && !process::in_background(child));
        Command::new("/bin/kill").args([child.to_string(), command.to_string()]).status().unwrap();
        shell.wait().unwrap();
    }
}
