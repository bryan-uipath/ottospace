//! Machines a provider makes for the user (`workers` flag; `docs/ai/remote-workers/plan.md` §9): Janus's
//! agents, listed by the user's own `janus`, one of them set up as a worker over SSH on the user's word.
//! Pure: the shell runs `janus` and says what came of it.

use crate::workers::{Os, State, Worker};

/// The most agents listed, and the longest name or status kept of one.
const MOST: usize = 64;
const LONGEST: usize = 64;

/// A Janus agent, as `janus agents list` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    /// Its id, checked (`is_id`): the one word of it ever in an argv.
    pub id: String,
    pub name: String,
    pub os: Os,
    /// `Running`: SSH reaches it.
    pub ready: bool,
    /// Its state in Janus's word, lower case: `running`, `terminated`.
    pub status: String,
}

/// Setting one up, step by step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Checking,
    Installing,
    Pairing,
    Starting,
}

impl Stage {
    pub fn words(self) -> &'static str {
        match self {
            Stage::Checking => "Checking it over SSH…",
            Stage::Installing => "Installing the worker…",
            Stage::Pairing => "Pairing, and sharing its repositories…",
            Stage::Starting => "Starting the worker…",
        }
    }
}

/// The shell's word on the one being set up.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    At(Stage),
    /// Both pins written: its worker joins the list, or takes its old place.
    Joined {
        worker: Worker,
    },
    Failed {
        why: String,
    },
}

/// The provider's agents as the Machines pane shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hosts {
    /// `None`: never listed; the user asks (`Action::HostsRead`).
    pub list: Option<Vec<Host>>,
    pub reading: bool,
    /// Why the last listing failed.
    pub why: Option<String>,
    /// The one whose Connect… asks to confirm.
    pub asked: Option<String>,
    pub connecting: Option<(String, Stage)>,
    /// The one last tried, and why it failed.
    pub failed: Option<(String, String)>,
}

impl Hosts {
    pub fn find(&self, id: &str) -> Option<&Host> {
        self.list.iter().flatten().find(|h| h.id == id)
    }
}

/// Why `host` cannot be set up now; `None`: it can. `worker`: the one it is already.
pub fn unfit(host: &Host, worker: Option<&Worker>, now: u64) -> Option<&'static str> {
    if host.os != Os::Linux {
        return Some("Linux agents only for now");
    }
    if !host.ready {
        return Some("not running");
    }
    // Its worker is started again: a task there would end.
    worker.is_some_and(|w| w.state(now) == State::Busy).then_some("a task runs there")
}

/// An id that is one plain word, never an option.
fn is_id(id: &str) -> bool {
    (1..=LONGEST).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// One line of another program's words, as the pane may show it.
pub fn plain(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string()
}

/// `janus agents list --json`: `{"agents": [{"id", "name", "status", "os", ..}]}`.
pub fn parse(json: &str) -> Result<Vec<Host>, String> {
    let unread = || "janus said something ottospace does not read: is it up to date?".to_string();
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| unread())?;
    let agents = v["agents"].as_array().ok_or_else(unread)?;
    let host = |a: &serde_json::Value| {
        let text = |key: &str| a[key].as_str().map(|t| plain(t, LONGEST)).filter(|t| !t.is_empty());
        let status = text("status")?.to_lowercase();
        let os = match text("os")?.to_lowercase().as_str() {
            "linux" => Os::Linux,
            "windows" => Os::Windows,
            "macos" => Os::Mac,
            _ => return None,
        };
        let id = a["id"].as_str().filter(|id| is_id(id))?.to_string();
        Some(Host { id, name: text("name")?, os, ready: status == "running", status })
    };
    Ok(agents.iter().filter_map(host).take(MOST).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_are_read_and_no_id_is_an_option() {
        let json = r#"{"agents": [
            {"id": "ce22-1", "name": "janus-agent-2", "status": "Running", "os": "linux", "cpuCores": 4},
            {"id": "ce22-2", "name": "old\u001b[1m", "status": "Terminated", "os": "Windows"},
            {"id": "-oProxyCommand=x", "name": "bad", "status": "Running", "os": "linux"},
            {"id": "a b", "name": "bad", "status": "Running", "os": "linux"},
            {"id": "ce22-3", "status": "Running", "os": "linux"}
        ]}"#;
        let hosts = parse(json).unwrap();
        assert_eq!(hosts.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["janus-agent-2", "old[1m"]);
        assert_eq!((hosts[0].ready, hosts[0].os, unfit(&hosts[0], None, 0)), (true, Os::Linux, None));
        assert_eq!(unfit(&hosts[1], None, 0), Some("Linux agents only for now"));
        assert_eq!(unfit(&Host { ready: false, ..hosts[0].clone() }, None, 0), Some("not running"));
        assert!(parse("Sign in first").is_err() && parse("{}").is_err());
    }
}
