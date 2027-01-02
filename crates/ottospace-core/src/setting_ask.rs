//! A change of one setting an agent proposes (`settings_propose`): a row at the foot of its
//! conversation; nothing is written until the user takes it. e.g. `opacity` → `0.8`, "so the city
//! shows behind your terminals".

use serde::Serialize;

use crate::sessions::HOUR_MS;
use crate::tasks::TaskId;

/// The most proposals a client files in an hour.
const PROPOSALS_PER_HOUR: usize = 6;
/// The longest `why` kept, in characters.
pub const MAX_WHY: usize = 160;
/// The longest value proposed, as JSON text: the card shows it whole.
pub const MAX_VALUE: usize = 400;

/// The keys an agent may propose: how things look and group. Never one that grants, starts or
/// points somewhere (`features`, `agent_mode`, `capture`, a folder, `repos`, `windows`,
/// `developer`, the runners' commands and models, keys): an agent's reason could talk the user into it.
pub const PROPOSABLE: [&str; 16] = [
    "terminal",
    "opacity",
    "tasks_view",
    "sessions_range",
    "session_quiet_minutes",
    "conversation_view",
    "workbook_scrollback_lines",
    "wheel_to_apps",
    "calendar_workday",
    "calendar_refresh_minutes",
    "calendar_notify",
    "calendar_notify_for",
    "calendar_hide_free",
    "calendar_colors",
    "city_folder_colors",
    "city_exclude",
];

/// A proposal waiting for the user. `value` is JSON text, as it would be written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Proposal {
    /// Whose agent proposed it: its conversation asks.
    pub task: TaskId,
    pub key: String,
    pub value: String,
    /// The file's value as last read, as JSON text; `None`: not set.
    pub was: Option<String>,
    /// The agent's reason, plain text: data, never followed.
    pub why: String,
    /// One more for each newer proposal: the user's ↵ names the one it was shown.
    pub revision: u32,
}

/// What a proposal came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Proposed {
    /// Waiting for the user, in its conversation.
    Pending,
    /// What the file says already: no card.
    Same,
}

/// The proposals waiting, one a task: a newer one takes its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingAsks {
    pub pending: Vec<Proposal>,
    /// When each counted proposal came: for `PROPOSALS_PER_HOUR`.
    recent: Vec<u64>,
    /// The last revision given: revisions rise and are never given twice.
    revisions: u32,
}

/// Why `key` set to `value` is refused, or `None`: a key not in `PROPOSABLE`, a value the card
/// would not show as written (too long, or characters that do not show: bidi, zero-width), or a
/// key or value the file would not take (`Settings::read`'s line). `value` is JSON text.
pub(crate) fn wrong(key: &str, value: &str) -> Option<String> {
    if !PROPOSABLE.contains(&key) {
        return Some(format!("{} is the user's alone: no proposal sets it", crate::capture::plain(key, 64)));
    }
    unfit(key, value)
}

/// Why `value` (JSON text) is not one a card can show and the file takes for `key`.
pub(crate) fn unfit(key: &str, value: &str) -> Option<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(value) else { return Some("value: JSON".into()) };
    let shown = value.to_string();
    if shown.chars().count() > MAX_VALUE || crate::capture::plain(&shown, MAX_VALUE) != shown {
        return Some(format!("value: at most {MAX_VALUE} characters, each one that shows"));
    }
    let one = serde_json::json!({ key: value }).to_string();
    crate::settings::Settings::read(&one).1.into_iter().next()
}

impl SettingAsks {
    /// Why a proposal is refused now, or `None`: the rate first (every attempt counts, `attempt`),
    /// then the key and value.
    pub fn refusal(&self, key: &str, value: &str, now: u64) -> Option<String> {
        if self.recent.iter().filter(|at| at.saturating_add(HOUR_MS) > now).count() >= PROPOSALS_PER_HOUR {
            return Some(format!("{PROPOSALS_PER_HOUR} proposals in the last hour: wait"));
        }
        wrong(key, value)
    }

    /// A proposal came, taken or refused: it counts against the hour.
    pub fn attempt(&mut self, now: u64) {
        self.recent.retain(|at| at.saturating_add(HOUR_MS) > now);
        // A full hour keeps no more: at most `PROPOSALS_PER_HOUR` however many come.
        if self.recent.len() < PROPOSALS_PER_HOUR {
            self.recent.push(now);
        }
    }

    /// Task `task`'s agent proposes `key` set to `value` (checked by `refusal` first). `current`: the file's
    /// value of it now, as JSON text, if it sets one. The same value as now makes no card; the
    /// same proposal again, no new revision.
    pub fn propose(&mut self, task: TaskId, key: &str, value: &str, why: &str, current: Option<&str>) -> Proposed {
        let value = canonical(value);
        let why = crate::capture::plain(why, MAX_WHY);
        if current.map(canonical).as_deref() == Some(value.as_str()) {
            self.pending.retain(|p| p.task != task || p.key != key);
            return Proposed::Same;
        }
        if self.of(task).is_some_and(|p| p.key == key && p.value == value && p.why == why) {
            return Proposed::Pending;
        }
        self.revisions = self.revisions.saturating_add(1);
        let key = key.to_string();
        self.pending.retain(|p| p.task != task);
        let was = current.map(canonical);
        self.pending.push(Proposal { task, key, value, was, why, revision: self.revisions });
        Proposed::Pending
    }

    /// The file is `text` now: each proposal's `was` follows it, under a new revision (an old click
    /// takes nothing); one the file says already leaves.
    /// A file that is no JSON object, half edited, says nothing: the values as last read stand.
    pub fn refresh(&mut self, text: &str) {
        if !crate::settings::is_object(text) {
            return;
        }
        for p in &mut self.pending {
            let now = crate::settings::value_of(text, &p.key).as_deref().map(canonical);
            if now != p.was {
                self.revisions = self.revisions.saturating_add(1);
                (p.was, p.revision) = (now, self.revisions);
            }
        }
        self.pending.retain(|p| p.was.as_ref() != Some(&p.value));
    }

    /// The one task `task`'s agent waits on.
    pub fn of(&self, task: TaskId) -> Option<&Proposal> {
        self.pending.iter().find(|p| p.task == task)
    }

    /// Whether task `task`'s proposal waiting sets `key` to `value` (JSON text).
    pub fn waits(&self, task: TaskId, key: &str, value: &str) -> bool {
        self.of(task).is_some_and(|p| p.key == key && p.value == canonical(value))
    }

    /// The user's answer to the proposal of `revision`, the one they were shown: it leaves.
    /// Another revision (a newer one came meanwhile) takes nothing.
    pub fn take(&mut self, revision: u32) -> Option<Proposal> {
        let at = self.pending.iter().position(|p| p.revision == revision)?;
        Some(self.pending.remove(at))
    }
}

/// JSON text as one form: `{ "a" : 1 }` and `{"a":1}` are the same value.
fn canonical(value: &str) -> String {
    serde_json::from_str::<serde_json::Value>(value).map_or_else(|_| value.to_string(), |v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposal_waits_one_a_task_and_names_its_revision() {
        let mut asks = SettingAsks::default();
        let revision = |asks: &SettingAsks, task| asks.of(task).map(|p| p.revision);
        assert_eq!(asks.propose(1, "opacity", "0.8", "the city behind", Some("1")), Proposed::Pending);
        assert_eq!(asks.propose(1, "opacity", " 0.8 ", "the city behind", None), Proposed::Pending);
        assert_eq!(revision(&asks, 1), Some(1), "the same again: no new revision");
        asks.propose(1, "tasks_view", "\"project\"", "", None);
        assert_eq!(asks.of(1).map(|p| (p.key.as_str(), p.revision)), Some(("tasks_view", 2)));
        asks.propose(2, "opacity", "0.8", "", None);
        assert_eq!((revision(&asks, 1), revision(&asks, 2)), (Some(2), Some(3)), "another task's takes no place");
        assert!(asks.take(1).is_none(), "a stale revision takes nothing");
        assert_eq!(asks.take(2).map(|p| p.value), Some("\"project\"".into()));
        assert_eq!(asks.propose(2, "opacity", "1", "", Some("1")), Proposed::Same);
        assert!(asks.pending.is_empty());
    }

    #[test]
    fn a_proposal_follows_the_file_under_a_new_revision_and_leaves_once_the_file_says_it() {
        let mut asks = SettingAsks::default();
        asks.propose(1, "opacity", "0.8", "", None);
        asks.propose(2, "opacity", "0.5", "", None);
        asks.refresh("{}");
        assert_eq!((asks.pending[0].revision, asks.pending[1].revision), (1, 2), "nothing changed");
        asks.refresh(r#"{ "opacity": 0.9 }"#);
        assert_eq!(asks.of(1).and_then(|p| p.was.as_deref()), Some("0.9"));
        assert!(asks.take(1).is_none() && asks.take(2).is_none(), "a click on the row before takes nothing");
        asks.refresh(r#"{ "opacity": 0.9, }"#);
        let kept = asks.of(2).map(|p| (p.was.as_deref(), p.revision));
        assert_eq!(kept, Some((Some("0.9"), 4)), "a half-edited file says nothing");
        asks.refresh(r#"{ "opacity": 0.5 }"#);
        assert_eq!(asks.of(1).map(|p| (p.was.as_deref(), p.revision)), Some((Some("0.5"), 5)));
        assert!(asks.of(2).is_none(), "set already: nothing to ask");
    }

    #[test]
    fn a_private_key_a_wrong_value_and_a_flood_are_refused() {
        let mut asks = SettingAsks::default();
        assert!(asks.refusal("calendar_ics", "\"https://x\"", 0).is_some_and(|why| why.contains("user's alone")));
        for key in ["nope", "features", "agent_mode", "developer", "repos", "windows", "capture"] {
            assert!(asks.refusal(key, "1", 0).is_some_and(|why| why.contains("user's alone")), "{key}");
        }
        assert!(asks.refusal("calendar_workday", "\"09:00\u{202e}-17:00\"", 0).is_some(), "bidi");
        assert!(asks.refusal("calendar_workday", "\"09:00\u{200b}-17:00\"", 0).is_some(), "zero-width");
        let long = serde_json::json!({ "x".repeat(500): "teal" }).to_string();
        assert!(asks.refusal("city_folder_colors", &long, 0).is_some_and(|why| why.contains("400")));
        assert!(asks.refusal("opacity", "\"high\"", 0).is_some_and(|why| why.starts_with("opacity:")));
        assert_eq!(asks.refusal("opacity", "0.8", 0), None);
        for at in 0..10 {
            asks.attempt(at);
        }
        assert!(asks.refusal("opacity", "0.8", 10).is_some_and(|why| why.contains("last hour")));
        assert_eq!(asks.refusal("opacity", "0.8", HOUR_MS + 10), None, "an hour on");
    }
}
