//! The worker's local control socket's messages (`<worker home>/control.sock`, one JSON line each
//! way): its console subcommands and its window speak them. Only this machine's user reaches it
//! (the folder is 0700), so every request is `Origin::Local`.

use serde::{Deserialize, Serialize};

use crate::policy::Policy;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Req {
    /// For a person: lines of text.
    Status,
    /// For the window: `Reply::state`.
    State,
    /// One job, or every one; of one main (its name or `fp:<key>`), as two mains' jobs may share
    /// an id.
    Stop {
        job: Option<String>,
        #[serde(default)]
        main: Option<String>,
    },
    /// A main by its name or its fingerprint.
    Forget { main: String },
    /// Show it, or replace it; with `base`, only if it is still that revision (a window's draft
    /// never undoes a change it did not see).
    Policy {
        policy: Option<Box<Policy>>,
        #[serde(default)]
        base: Option<u64>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    pub text: String,
    #[serde(default)]
    pub state: Option<Box<State>>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub mains: Vec<MainRow>,
    pub jobs: Vec<JobRow>,
    pub policy: Policy,
    /// The screen is locked: app control paused.
    pub locked: bool,
    /// The runners found here, by name: those the user gives a level.
    #[serde(default)]
    pub runners: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MainRow {
    pub name: String,
    pub fingerprint: String,
    /// Its whole key in hex: what an action names it by.
    pub key: String,
    pub addr: String,
    /// Where else it is dialed.
    #[serde(default)]
    pub others: Vec<String>,
    pub connected: bool,
    /// The main ends every dial: it no longer knows this worker's key. Pair again.
    #[serde(default)]
    pub refused: bool,
    /// Paired here, not yet confirmed by the main.
    pub pending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRow {
    pub id: String,
    /// Its main's name.
    pub main: String,
    /// Its main's whole key in hex.
    pub main_key: String,
    pub alias: String,
    pub running: bool,
    /// While running: the lease's time left, in ms.
    pub lease_left: Option<u64>,
    /// Its agent, for the dashboard on this machine's own screen, as the next two. Empty: an older worker.
    #[serde(default)]
    pub runner: String,
    /// The first line of what it was asked.
    #[serde(default)]
    pub task: String,
    /// The last thing its agent said.
    #[serde(default)]
    pub said: String,
    /// Where it works: the shared folder, or its own worktree. Empty: an older worker, which says none of these.
    #[serde(default)]
    pub cwd: String,
    /// Its questions the main has not answered yet.
    #[serde(default)]
    pub waiting: usize,
    /// Its agent is in a turn.
    #[serde(default)]
    pub turn: bool,
}

/// `text`'s first line with words, at most `most` characters of it: a dashboard's row.
pub fn first_line(text: &str, most: usize) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}

impl Reply {
    pub fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into(), state: None }
    }

    pub fn err(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into(), state: None }
    }

    /// What a stop says: never "ended" while a process the worker found is alive.
    pub fn ended(survivors: &[i32]) -> Self {
        if survivors.is_empty() {
            Self::ok(
                "ended: no process the worker can find is left (one started through launchd, or one that left the tree and closed its inherited files, cannot be found)",
            )
        } else {
            Self::err(format!("NOT stopped: {} processes survive: {survivors:?}", survivors.len()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_with_a_survivor_is_never_ended() {
        assert!(Reply::ended(&[]).ok);
        let r = Reply::ended(&[42]);
        assert!(!r.ok && r.text.starts_with("NOT stopped") && r.text.contains("42"));
    }

    #[test]
    fn a_row_shows_the_first_line_with_words() {
        assert_eq!(first_line("\n  Fix the build \nthen push", 40), "Fix the build");
        assert_eq!((first_line("héllo wörld", 6), first_line("", 6)), ("héllo…".into(), String::new()));
    }

    #[test]
    fn an_older_workers_row_still_reads() {
        let row = r#"{"id":"1","main":"m","main_key":"k","alias":"a","running":true,"lease_left":null}"#;
        let row: JobRow = serde_json::from_str(row).unwrap();
        assert!(row.running && row.cwd.is_empty() && row.waiting == 0);
    }

    #[test]
    fn requests_read_as_the_console_writes_them() {
        let r: Req = serde_json::from_str(r#"{"t":"stop","job":null}"#).unwrap();
        assert!(matches!(r, Req::Stop { job: None, main: None }));
        let r: Req = serde_json::from_str(r#"{"t":"policy","policy":null}"#).unwrap();
        assert!(matches!(r, Req::Policy { policy: None, base: None }));
        let r: Reply = serde_json::from_str(r#"{"ok":true,"text":"x"}"#).unwrap();
        assert!(r.state.is_none(), "a reply without a state");
        let older = r#"{"id":"1","main":"m","main_key":"k","alias":"a","running":true,"lease_left":null}"#;
        let row: JobRow = serde_json::from_str(older).unwrap();
        assert_eq!((row.cwd.as_str(), row.waiting, row.turn), ("", 0, false));
    }
}
