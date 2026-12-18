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
    /// One job, or every one.
    Stop { job: Option<String> },
    /// A main by its name or its fingerprint.
    Forget { main: String },
    /// Show it, or replace it.
    Policy { policy: Option<Box<Policy>> },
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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MainRow {
    pub name: String,
    pub fingerprint: String,
    pub addr: String,
    pub connected: bool,
    /// Paired here, not yet confirmed by the main.
    pub pending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRow {
    pub id: String,
    /// Its main's name.
    pub main: String,
    pub alias: String,
    pub running: bool,
    /// While running: the lease's time left, in ms.
    pub lease_left: Option<u64>,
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
    fn requests_read_as_the_console_writes_them() {
        let r: Req = serde_json::from_str(r#"{"t":"stop","job":null}"#).unwrap();
        assert!(matches!(r, Req::Stop { job: None }));
        let r: Reply = serde_json::from_str(r#"{"ok":true,"text":"x"}"#).unwrap();
        assert!(r.state.is_none(), "a reply without a state");
    }
}
