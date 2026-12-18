//! The History section (`history` flag): the past agent sessions of the listed repositories and
//! their worktrees, as the shell last read them, newest first. Read-only (`docs/ai/history.md`).

use serde::Serialize;

use crate::sessions::{Found, kept};

/// The most sessions listed.
pub const MAX_HISTORY: usize = 500;
/// The most read: room for hidden ones, left out after (`Model::history_shown`).
pub const MAX_READ: usize = 600;

/// The section's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Sessions can be read (`sessions` not off): the section shows (flag on).
    pub on: bool,
    /// Cleaned as the poller's (`sessions::kept`), newest first.
    pub listed: Vec<Found>,
}

/// A row as the state gives it: never a title, model or path.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub runner: String,
    /// When its file last changed (ms since 1970).
    pub last_activity: Option<u64>,
    /// It has a title to show; else the row names its repository.
    pub titled: bool,
}

impl History {
    /// A read: cleaned, newest first, at most `MAX_READ`.
    pub fn set(&mut self, on: bool, listed: Vec<Found>) {
        let mut listed = kept(listed);
        listed.sort_by_key(|s| std::cmp::Reverse(s.last_activity));
        listed.truncate(MAX_READ);
        (self.on, self.listed) = (on, listed);
    }
}

impl Row {
    pub fn of(session: &Found) -> Self {
        Row { runner: session.runner.clone(), last_activity: session.last_activity, titled: session.title.is_some() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, at: Option<u64>) -> Found {
        Found {
            runner: "claude".into(),
            id: id.into(),
            cwd: "/r/app".into(),
            repo: "/r/app".into(),
            started: None,
            last_activity: at,
            len: None,
            active: false,
            station: None,
            label: None,
            title: Some("fix\nthe zoom".into()),
            model: Some("claude-opus-4-7".into()),
            held: false,
            subagents: 0,
            sub_files: Vec::new(),
        }
    }

    #[test]
    fn a_read_is_cleaned_newest_first_once_each_and_capped() {
        let mut h = History::default();
        let bad = Found { runner: "vim".into(), ..found("x", Some(9)) };
        h.set(true, vec![found("a", Some(1)), found("b", None), found("c", Some(3)), found("a", Some(5)), bad]);
        let ids: Vec<&str> = h.listed.iter().map(|s| s.id.as_str()).collect();
        assert_eq!((h.on, ids), (true, vec!["c", "a", "b"]));
        // A title's first line, a model in short: as Elsewhere shows them.
        assert_eq!((h.listed[0].title.as_deref(), h.listed[0].model.as_deref()), (Some("fix"), Some("opus-4.7")));
        assert_eq!(Row::of(&h.listed[0]), Row { runner: "claude".into(), last_activity: Some(3), titled: true });
        h.set(true, (0..MAX_READ as u64 + 9).map(|n| found(&n.to_string(), Some(n))).collect());
        assert_eq!((h.listed.len(), h.listed[0].id.as_str()), (MAX_READ, "608"));
        h.set(false, Vec::new());
        assert_eq!(h, History::default());
    }

    #[test]
    fn list_mode_stays_on_its_session_when_a_read_reorders_the_rows() {
        use crate::list::ListRow;
        use crate::model::{Action, Model, Section};
        let mut m = Model::default();
        m.update(Action::SetHistory { on: true, listed: vec![found("a", Some(1)), found("b", Some(2))] });
        m.update(Action::ToggleSection { section: Section::History });
        m.list = Some(1);
        let past = |id: &str| ListRow::Past("claude".into(), id.into());
        assert_eq!(m.list_rows().get(1), Some(&past("a")));
        // C works: it goes first, and the cursor keeps A.
        m.update(Action::SetHistory {
            on: true,
            listed: vec![found("a", Some(1)), found("b", Some(2)), found("c", Some(3))],
        });
        assert_eq!(m.list.and_then(|at| m.list_rows().get(at).cloned()), Some(past("a")));
    }
}
