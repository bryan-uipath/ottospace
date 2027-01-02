//! What Runs…: every command, section, status item, city layer and service that `config.ts` and `config.builtins.ts` give, each with what sets it
//! off, its last run and its line, to look at from the palette. A row's ↵ opens its source. Titles and errors are the
//! user's words: never in the state. Design: `docs/ai/config-ts/foundation.md`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Effect, Model, own_status};
use crate::ax::truncate;
use crate::layout::Axis;
use crate::spoken::one_line;
use crate::viewer::Lines;

const ERROR: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Of {
    Command,
    Section,
    Status,
    Layer,
    Service,
}

/// One that runs: an item by its id, the others by title.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct What {
    pub of: Of,
    /// Of `config.builtins.ts`.
    pub built_in: bool,
    pub id: String,
}

/// The line that registers one, as its run said.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Placed {
    pub of: Of,
    pub id: String,
    pub line: u32,
    /// Another file of Taloplex's own, if not `config.builtins.ts`.
    #[serde(default)]
    pub file: Option<String>,
}

/// How its last run went: its end and how long it took (ms), and why it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Last {
    pub at: u64,
    pub took: u64,
    pub failed: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    /// A status item called as what it shows changes.
    Live,
    /// A status item the user has not let run yet.
    Waits,
    /// A service: on all the time, one that waits for a yes, or that crashed too often.
    Serves,
    NotLet,
    Stopped,
    /// One of ours whose title the user's own has.
    Replaced,
}

/// A row of What Runs….
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub what: What,
    pub title: String,
    pub state: State,
    /// What sets it off, e.g. "every 5m".
    pub when: String,
    pub line: Option<u32>,
    pub file: Option<String>,
    pub last: Option<Last>,
}

impl Row {
    /// Under its title, e.g. "Status bar item, every 5m · config.ts:3".
    pub fn about(&self) -> String {
        let of = match self.what.of {
            Of::Command => "Command",
            Of::Section => "Section",
            Of::Status => "Status bar item",
            Of::Layer => "City layer",
            Of::Service => "Service",
        };
        let file = self.file();
        let line = self.line.map(|line| format!(":{line}")).unwrap_or_default();
        format!("{of}, {} · {file}{line}", self.when)
    }

    /// The name of its source: `~/.ottospace/config.ts`, or one of Taloplex's own.
    fn file(&self) -> &str {
        let ours = || self.file.as_deref().filter(|name| !name.contains('/')).unwrap_or("config.builtins.ts");
        if self.what.built_in { ours() } else { "config.ts" }
    }

    /// Why its last run failed, for one that still runs.
    pub fn failed(&self) -> Option<&str> {
        self.last
            .as_ref()
            .filter(|_| matches!(self.state, State::On | State::Live | State::Serves | State::Stopped))?
            .failed
            .as_deref()
    }

    /// At its end: how it stands, `at` saying a time of day, e.g. "12:04, 0.4 s".
    pub fn note(&self, at: impl Fn(u64) -> String) -> String {
        match (self.state, &self.last) {
            (State::Waits, _) => "waits for your click in the bar".into(),
            (State::NotLet, _) => "turn config.ts off and on to let it".into(),
            (State::Stopped, _) => "stopped".into(),
            (State::Serves, None) => "on".into(),
            (State::Serves, Some(last)) => format!("on, last ended {}", at(last.at)),
            (State::Replaced, _) => "replaced by yours".into(),
            (State::Live, Some(Last { failed: Some(_), .. })) => "live, failed".into(),
            (State::Live, _) => "live".into(),
            (State::On, None) => "not run yet".into(),
            (State::On, Some(last)) => {
                let failed = if last.failed.is_some() { "failed " } else { "" };
                format!("{failed}{}, {:.1} s", at(last.at), last.took as f64 / 1000.)
            }
        }
    }
}

impl Model {
    /// All there is, the user's first, each file's in its order.
    pub(super) fn what_runs(&self) -> Vec<Row> {
        let (theirs, ours) = (self.config_ts_registered(), &self.config_ts_built_in);
        let keys = self.config_ts_keys();
        let mut rows = Vec::new();
        for (all, built_in) in theirs.map(|all| (all, false)).into_iter().chain([(ours, true)]) {
            let mut add = |of, id: &str, title: &str, when: String, state| {
                let what = What { of, built_in, id: id.into() };
                let placed = all.lines.iter().find(|placed| placed.of == of && placed.id == id);
                let (line, file) = (placed.map(|placed| placed.line), placed.and_then(|placed| placed.file.clone()));
                let last = self.config_ts_ends.get(&what).cloned();
                rows.push(Row { what, title: title.into(), state, when, line, file, last });
            };
            let replaced = |yes: bool| if built_in && yes { State::Replaced } else { State::On };
            for own in &all.commands {
                // As bound: a key of the user's is theirs alone.
                let key = keys.iter().find(|(_, title, ours)| *title == own.title && *ours == built_in);
                let key = key.map(|(key, ..)| format!(" or press {}", key_said(key))).unwrap_or_default();
                let state = replaced(self.config_ts_commands().iter().any(|theirs| theirs.title == own.title));
                add(Of::Command, &own.title, &own.title, format!("as you choose it{key}"), state);
            }
            for own in &all.sections {
                let state = replaced(self.config_ts_sections().iter().any(|theirs| theirs.title == own.title));
                add(Of::Section, &own.title, &own.title, "while it is open".into(), state);
            }
            for own in &all.layers {
                let state = replaced(self.config_ts_layers().iter().any(|theirs| theirs.title == own.title));
                add(Of::Layer, &own.title, &own.title, "while you have it on in a city".into(), state);
            }
            for own in all.services.iter().filter(|_| !built_in) {
                let stands = self.service_stands(own);
                let state = match (stands.waits, stands.stopped) {
                    (true, _) => State::NotLet,
                    (_, true) => State::Stopped,
                    _ => State::Serves,
                };
                add(Of::Service, &own.id, &own.title, "all the time".into(), state);
            }
            for own in &all.statuses {
                let state = match !built_in && self.item_waits(own) {
                    true => State::Waits,
                    false if built_in && own_status::replaced(self.config_ts_statuses(), own) => State::Replaced,
                    false if own.live => State::Live,
                    false => State::On,
                };
                add(Of::Status, &own.id, &own.title, own.when(), state);
            }
        }
        // A live one has no run of its own that ended.
        for place in self.status_items(0).into_iter().filter(|place| place.own.live) {
            let row = rows.iter_mut().find(|row| {
                row.what.of == Of::Status && row.what.built_in == place.built_in && row.what.id == place.own.id
            });
            let failed = place.failed.map(String::from);
            if let Some(row) = row.filter(|_| failed.is_some()) {
                row.last = Some(Last { at: 0, took: 0, failed });
            }
        }
        rows
    }

    /// One ended: kept while there is such a one.
    pub(super) fn what_ended(&mut self, what: What, last: Last) {
        let failed = last.failed.map(|why| truncate(&one_line(&why), ERROR));
        self.config_ts_ends.insert(what, Last { failed, ..last });
        self.what_settle();
    }

    /// After what is registered changed: the last run of one no longer there goes.
    pub(super) fn what_settle(&mut self) {
        // Said again soon: a save forgets no run.
        if self.config_ts_ends.is_empty() || self.config_ts_pending() {
            return;
        }
        let there: Vec<What> = self.what_runs().into_iter().map(|row| row.what).collect();
        self.config_ts_ends.retain(|what, _| there.contains(what));
    }

    /// Its source, at its line, in the viewer. `folder`: Taloplex's own.
    pub(super) fn what_open(&mut self, row: &Row, folder: &str, effects: &mut Vec<Effect>) {
        let file = if row.what.built_in { format!("node_modules/taloplex/{}", row.file()) } else { "config.ts".into() };
        // A save that failed left the file another text than the one on: its lines are not these.
        let same = row.what.built_in || self.config_ts_reloads().1;
        // As it is now: a reload while the list was open may have moved it.
        let line = self.what_runs().into_iter().find(|now| now.what == row.what).and_then(|now| now.line);
        let at = line.filter(|_| same).and_then(|line| Lines::new(line, line));
        self.open_file(format!("{folder}/{file}"), Axis::Right, None, false, at, false, effects);
    }
}

pub(super) type Ends = BTreeMap<What, Last>;

/// `cmd-ctrl-shift-y` as "⌘⌃⇧Y".
fn key_said(key: &str) -> String {
    let (shift, letter) = match key.trim_start_matches("cmd-ctrl-").strip_prefix("shift-") {
        Some(letter) => ("⇧", letter),
        None => ("", key.trim_start_matches("cmd-ctrl-")),
    };
    format!("⌘⌃{shift}{}", letter.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config_ts::{Own, Registered, Step};
    use crate::model::own_status::{Allowed, OwnStatus};
    use crate::model::{Action, Origin};

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    fn command(title: &str, key: Option<&str>) -> Own {
        Own { title: title.into(), key: key.map(Into::into) }
    }

    fn model() -> Model {
        let mut m = Model::default();
        let ours = vec![command("One", None), command("Two", Some("cmd-ctrl-shift-y"))];
        step(&mut m, Step::BuiltIn { said: Ok(ours.into()) });
        let hash = Some("a".to_string());
        let items = Allowed::default();
        step(&mut m, Step::Read { file: hash.clone(), on: hash, reloads: true, saved: false, items });
        let ci =
            OwnStatus { title: "CI".into(), id: "ci".into(), every: 300_000, live: false, chars: 12, workspace: false };
        let lines = vec![Placed { of: Of::Status, id: "ci".into(), line: 3, file: None }];
        let commands = vec![command("One", Some("cmd-ctrl-shift-y"))];
        let said = Ok(Registered { commands, statuses: vec![ci], lines, ..Registered::default() });
        step(&mut m, Step::Ran { hash: "a".into(), said, taken: vec![] });
        m
    }

    fn open(m: &mut Model, origin: Origin) -> Vec<Row> {
        m.update(Action::PaletteRuns { folder: "/h/.ottospace".into() }.sent_by(origin));
        m.palette.as_ref().map(|p| p.run_matches().into_iter().cloned().collect()).unwrap_or_default()
    }

    #[test]
    fn it_lists_each_with_what_sets_it_off_its_line_and_which_is_replaced() {
        let mut m = model();
        assert!(open(&mut m, Origin::Socket).is_empty(), "only the user's");
        let rows = open(&mut m, Origin::User);
        let said: Vec<_> = rows.iter().map(|row| (row.about(), row.note(|_| String::new()))).collect();
        let said: Vec<_> = said.iter().map(|(about, note)| (about.as_str(), note.as_str())).collect();
        assert_eq!(
            said,
            [
                ("Command, as you choose it or press ⌘⌃⇧Y · config.ts", "not run yet"),
                ("Status bar item, every 5m · config.ts:3", "waits for your click in the bar"),
                ("Command, as you choose it · config.builtins.ts", "replaced by yours"),
                ("Command, as you choose it · config.builtins.ts", "not run yet"),
            ]
        );
        assert!(!serde_json::to_string(&m.palette).unwrap().contains("CI"), "the user's words");
    }

    #[test]
    fn a_city_layer_is_listed_and_yours_takes_the_place_of_ours() {
        use crate::model::own_layers::OwnLayer;
        let mut m = model();
        let layers = || Registered {
            layers: vec![OwnLayer { title: "Sentry".into(), ..OwnLayer::default() }],
            ..Registered::default()
        };
        step(&mut m, Step::BuiltIn { said: Ok(layers()) });
        step(&mut m, Step::Ran { hash: "a".into(), said: Ok(layers()), taken: vec![] });
        let what = What { of: Of::Layer, built_in: false, id: "Sentry".into() };
        step(&mut m, Step::Ended { what, last: Last { at: 7, took: 400, failed: None } });
        let rows = open(&mut m, Origin::User);
        let notes: Vec<_> = rows.iter().map(|row| row.note(|_| "12:04".into())).collect();
        assert_eq!(notes, ["12:04, 0.4 s", "replaced by yours"]);
        assert!(rows[0].about().starts_with("City layer, while you have it on in a city · config.ts"));
    }

    #[test]
    fn it_says_how_the_last_run_went_until_what_ran_is_gone() {
        let mut m = model();
        let what = What { of: Of::Command, built_in: false, id: "One".into() };
        let last = Last { at: 7, took: 430, failed: Some("no\nDock".into()) };
        step(&mut m, Step::Ended { what: what.clone(), last });
        let row = open(&mut m, Origin::User).remove(0);
        assert_eq!((row.failed(), row.note(|at| format!("at {at}")).as_str()), (Some("no Dock"), "failed at 7, 0.4 s"));
        m.update(Action::ClosePalette.sent_by(Origin::User));
        m.update(Action::ConfigTs(Step::Toggle).sent_by(Origin::User));
        assert!(m.config_ts_ends.is_empty());
        let rows = open(&mut m, Origin::User);
        assert!(rows.len() == 2 && rows.iter().all(|row| row.what.built_in && row.state == State::On), "{rows:?}");
    }

    #[test]
    fn a_rows_enter_opens_its_source_at_its_line_and_runs_nothing() {
        let mut m = model();
        open(&mut m, Origin::User);
        let effects = m.update(Action::PaletteChoose { index: Some(1) }.sent_by(Origin::User));
        assert!(
            m.palette.is_none() && !effects.iter().any(|e| matches!(e, Effect::ConfigTsCall { .. })),
            "{effects:?}"
        );
        let opened = m.panes.iter().any(|pane| format!("{:?}", pane.kind).contains("/h/.ottospace/config.ts"));
        assert!(opened, "{:?}", m.panes.iter().map(|pane| &pane.kind).collect::<Vec<_>>());
        let at_line = |m: &Model| m.viewers.values().filter(|view| view.marked == Lines::new(3, 3)).count();
        assert_eq!((m.viewers.len(), at_line(&m)), (1, 1));
        // Saved since, and that text failed: its lines are others.
        let (file, on) = (Some("b".to_string()), Some("a".to_string()));
        step(&mut m, Step::Read { file, on, reloads: true, saved: true, items: Allowed::default() });
        open(&mut m, Origin::User);
        m.update(Action::PaletteChoose { index: Some(1) }.sent_by(Origin::User));
        assert_eq!((m.viewers.len(), at_line(&m)), (2, 1), "at no line");
    }

    #[test]
    fn a_reload_while_the_list_is_open_moves_its_line() {
        let mut m = model();
        open(&mut m, Origin::User);
        let (file, on) = (Some("b".to_string()), Some("a".to_string()));
        step(&mut m, Step::Read { file, on, reloads: true, saved: true, items: Allowed::default() });
        let ci =
            OwnStatus { title: "CI".into(), id: "ci".into(), every: 300_000, live: false, chars: 12, workspace: false };
        let lines = vec![Placed { of: Of::Status, id: "ci".into(), line: 30, file: None }];
        let commands = vec![command("One", None)];
        let said = Ok(Registered { commands, statuses: vec![ci], lines, ..Registered::default() });
        step(&mut m, Step::Tried { hash: "b".into(), said, taken: vec![] });
        m.update(Action::PaletteChoose { index: Some(1) }.sent_by(Origin::User));
        assert!(m.viewers.values().any(|view| view.marked == Lines::new(30, 30)));
    }

    #[test]
    fn it_goes_with_the_flag() {
        let mut m = model();
        let what = What { of: Of::Command, built_in: false, id: "One".into() };
        step(&mut m, Step::Ended { what, last: Last { at: 7, took: 1, failed: None } });
        open(&mut m, Origin::User);
        let off = m.features.with(crate::features::Feature::ConfigTs, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert!(m.palette.is_none() && m.config_ts_ends.is_empty());
    }
}
