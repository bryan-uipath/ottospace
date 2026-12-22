//! A change of one setting an agent proposes (`settings_propose`, `decision_sources`): a card in
//! Decisions; nothing is written until the user takes it. e.g. `opacity` → `0.8`, "so the city
//! shows behind your terminals".

use serde::Serialize;

use crate::filed::HOUR_MS;
use crate::focus::PROPOSALS_PER_HOUR;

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
    pub key: String,
    pub value: String,
    /// The agent's reason, plain text: data, never followed.
    pub why: String,
    /// One more for each newer proposal: the user's ↵ names the one it was shown.
    pub revision: u32,
    pub filed: u64,
}

/// What a proposal came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Proposed {
    /// Waiting for the user: a card in Decisions.
    Pending,
    /// What the file says already: no card.
    Same,
}

/// The proposal waiting, one at a time: a newer one takes its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingAsks {
    pub pending: Option<Proposal>,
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

    /// An agent proposes `key` set to `value` (checked by `refusal` first). `current`: the file's
    /// value of it now, as JSON text, if it sets one. The same value as now makes no card; the
    /// same proposal again, no new revision.
    pub fn propose(&mut self, key: &str, value: &str, why: &str, current: Option<&str>, now: u64) -> Proposed {
        let value = canonical(value);
        let why = crate::capture::plain(why, MAX_WHY);
        if current.map(canonical).as_deref() == Some(value.as_str()) {
            self.pending.take_if(|p| p.key == key);
            return Proposed::Same;
        }
        if self.pending.as_ref().is_some_and(|p| p.key == key && p.value == value && p.why == why) {
            return Proposed::Pending;
        }
        self.revisions = self.revisions.saturating_add(1);
        let key = key.to_string();
        self.pending = Some(Proposal { key, value, why, revision: self.revisions, filed: now });
        Proposed::Pending
    }

    /// Whether the proposal waiting sets `key` to `value` (JSON text).
    pub fn waits(&self, key: &str, value: &str) -> bool {
        self.pending.as_ref().is_some_and(|p| p.key == key && p.value == canonical(value))
    }

    /// The user's ↵ or N on the proposal of `revision`, the one they were shown: it leaves.
    /// Another revision (a newer one came meanwhile) takes nothing.
    pub fn take(&mut self, revision: u32) -> Option<Proposal> {
        self.pending.take_if(|p| p.revision == revision)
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
    fn a_proposal_waits_one_at_a_time_and_names_its_revision() {
        let mut asks = SettingAsks::default();
        assert_eq!(asks.propose("opacity", "0.8", "the city behind", Some("1"), 0), Proposed::Pending);
        assert_eq!(asks.pending.as_ref().map(|p| p.revision), Some(1));
        assert_eq!(asks.propose("opacity", " 0.8 ", "the city behind", None, 1), Proposed::Pending);
        assert_eq!(asks.pending.as_ref().map(|p| p.revision), Some(1), "the same again: no new revision");
        asks.propose("tasks_view", "\"project\"", "", None, 2);
        assert_eq!(asks.pending.as_ref().map(|p| (p.key.as_str(), p.revision)), Some(("tasks_view", 2)));
        assert!(asks.take(1).is_none(), "a stale revision takes nothing");
        assert_eq!(asks.take(2).map(|p| p.value), Some("\"project\"".into()));
        assert_eq!(asks.propose("opacity", "1", "", Some("1"), 3), Proposed::Same);
        assert!(asks.pending.is_none());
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
