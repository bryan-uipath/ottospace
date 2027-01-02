//! Services of the user's `config.ts` (`service` in `taloplex.ts`): each a process of its own that stays up while the file is
//! on, the window hidden or the screen locked. One that throws or ends is run again, later each time; one that crashes too often
//! is stopped. Each needs the user's yes, as a status item does (`Allowed`). Titles and errors are the user's words: never in
//! the state. The shell keeps the processes (`service.rs`). Design: `docs/ai/remote-extension/plan.md`.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::what_runs::{Last, Of, What};
use super::{Effect, Model};
use crate::ax::truncate;
use crate::features::Feature;
use crate::spoken::one_line;

pub const MOST: usize = 4;
const TITLE: usize = 80;
const ERROR: usize = 300;
/// The longest wait until one is run again; one that ran as long had begun well, and waits as the first did.
const MOST_WAIT: u64 = 60_000;
/// As many crashes within this long stop it.
const CRASHES: usize = 3;
const WITHIN: u64 = 600_000;
/// One that fails this soon after the user turned it on, or saved it, says so on a card: they are there to see it.
const SOON: u64 = 10_000;

/// A service as registered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnService {
    pub title: String,
    pub id: String,
}

/// How a run of one ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Its `run` threw or was done, e.g. as a network went.
    Done,
    /// Its process died, froze or held too much memory.
    Crashed,
}

/// The runs of one service, of one text.
#[derive(Debug, Default)]
pub struct Runs {
    short: u32,
    crashes: Vec<u64>,
}

impl Runs {
    /// One that took `took` ended at `now` (ms, of a clock that stands still in sleep): how long until the next; none: no more.
    pub fn ended(&mut self, end: End, took: u64, now: u64) -> Option<u64> {
        if end == End::Crashed {
            self.crashes.retain(|at| now.saturating_sub(*at) < WITHIN);
            self.crashes.push(now);
            if self.crashes.len() >= CRASHES {
                return None;
            }
        }
        if took >= MOST_WAIT {
            self.short = 0;
        }
        let wait = (1000 << self.short.min(6)).min(MOST_WAIT);
        self.short += 1;
        Some(wait)
    }
}

/// What is known of a service's runs, of the text of `hash`.
#[derive(Debug)]
pub(crate) struct Held {
    hash: String,
    failed: bool,
    stopped: bool,
}

pub(crate) type Services = BTreeMap<String, Held>;

/// How a service stands, without a word of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stands {
    pub waits: bool,
    /// Its last run failed.
    pub failed: bool,
    /// It crashed too often: not run until the file is changed, or turned off and on.
    pub stopped: bool,
}

pub(super) fn registered(all: Vec<OwnService>) -> Vec<OwnService> {
    let cut = |text: &str| truncate(&one_line(text), TITLE);
    all.into_iter().take(MOST).map(|own| OwnService { title: cut(&own.title), id: cut(&own.id) }).collect()
}

/// What a yes to a service is kept by: no id of an item, a list of tags or a command has a line's end.
fn yes(id: &str) -> String {
    format!("service\n{id}")
}

/// Whether what `Effect::ConfigTsFailed` names is a service: its card goes as its text does.
pub fn card(of: &str) -> bool {
    of.starts_with("service\n")
}

impl Model {
    fn config_ts_services(&self) -> &[OwnService] {
        self.config_ts_registered().map_or(&[], |all| &all.services)
    }

    pub(super) fn service_yeses(&self) -> impl Iterator<Item = String> + '_ {
        self.config_ts_services().iter().map(|own| yes(&own.id))
    }

    pub(super) fn service_stands(&self, own: &OwnService) -> Stands {
        let held = self.own_services.get(&own.id).filter(|held| Some(&held.hash) == self.config_ts.on.as_ref());
        Stands {
            waits: !self.config_ts.items.lets(&yes(&own.id)),
            failed: held.is_some_and(|held| held.failed),
            stopped: held.is_some_and(|held| held.stopped),
        }
    }

    pub fn services_stand(&self) -> Vec<Stands> {
        self.config_ts_services().iter().map(|own| self.service_stands(own)).collect()
    }

    pub(super) fn services_waiting(&self) -> usize {
        self.services_stand().iter().filter(|stands| stands.waits).count()
    }

    /// The services that are to run now, by id, with the hash of their text: whatever shows, and with the screen locked.
    pub fn services_run(&self) -> Vec<(String, String)> {
        let Some(hash) =
            self.config_ts.on.as_ref().filter(|_| self.features.on(Feature::ConfigTs) && !self.config_ts.undoing)
        else {
            return Vec::new();
        };
        let all = self.config_ts_services().iter().filter(|own| {
            let stands = self.service_stands(own);
            !stands.waits && !stands.stopped
        });
        all.map(|own| (hash.clone(), own.id.clone())).collect()
    }

    /// A run of `id`, of the text of `hash`, ended. `stops`: for good.
    pub(super) fn service_ended(
        &mut self,
        (hash, id): (String, String),
        last: Last,
        stops: bool,
        effects: &mut Vec<Effect>,
    ) {
        // Of a text that is not on any more: nothing.
        if self.config_ts.on.as_ref() != Some(&hash) {
            return;
        }
        let Some(own) = self.config_ts_services().iter().find(|own| own.id == id) else { return };
        let title = own.title.clone();
        let first = self.own_services.get(&id).is_none_or(|held| held.hash != hash);
        let why = last.failed.as_deref().map(|why| truncate(&one_line(why), ERROR));
        let card = match &why {
            Some(why) if stops => Some(format!(
                "{title} is stopped, as it crashed {CRASHES} times: {why}. Reload a changed config.ts, or turn it off and on, to run it again"
            )),
            Some(why) if first && last.took < SOON => Some(format!("{title} failed: {why}")),
            _ => None,
        };
        // Of a text being taken back: kept with no card, as it may yet stay on.
        if let Some(text) = card.filter(|_| !self.config_ts.undoing) {
            effects.push(Effect::ConfigTsFailed { title: Some(yes(&id)), text });
        }
        self.own_services.insert(id.clone(), Held { hash, failed: why.is_some(), stopped: stops });
        self.what_ended(What { of: Of::Service, built_in: false, id }, last);
    }

    /// After what is registered changed: what was held of one no longer there, or of a text before, goes.
    pub(super) fn services_settle(&mut self) {
        if self.config_ts_pending() {
            return;
        }
        let there: Vec<String> = self.config_ts_services().iter().map(|own| own.id.clone()).collect();
        let on = self.config_ts.on.clone();
        self.own_services.retain(|id, held| there.contains(id) && Some(&held.hash) == on.as_ref());
        let held = &self.own_services;
        self.config_ts_ends.retain(|what, _| what.of != Of::Service || held.contains_key(&what.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config_ts::Registered;
    use crate::model::config_ts::Step;
    use crate::model::own_status::Allowed;
    use crate::model::what_runs::State;
    use crate::model::{Action, Origin};

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    fn read(m: &mut Model, hash: &str, items: Allowed) {
        let hash = Some(hash.to_string());
        step(m, Step::Read { file: hash.clone(), on: hash, reloads: true, saved: false, items });
    }

    fn services(ids: &[&str]) -> Registered {
        let own = |id: &&str| OwnService { title: format!("The {id}"), id: id.to_string() };
        Registered { services: ids.iter().map(own).collect(), ..Registered::default() }
    }

    fn on(items: Allowed, ids: &[&str]) -> Model {
        let mut m = Model::default();
        read(&mut m, "a", items);
        step(&mut m, Step::Ran { hash: "a".into(), said: Ok(services(ids)), taken: vec![] });
        m
    }

    fn ended(m: &mut Model, hash: &str, took: u64, failed: Option<&str>, stops: bool) -> Vec<String> {
        let last = Last { at: 9, took, failed: failed.map(Into::into) };
        let said = step(m, Step::ServiceEnded { hash: hash.into(), id: "push".into(), last, stops });
        let text = |effect| if let Effect::ConfigTsFailed { text, .. } = effect { Some(text) } else { None };
        said.into_iter().filter_map(text).collect()
    }

    fn ids(m: &Model) -> Vec<String> {
        m.services_run().into_iter().map(|(_, id)| id).collect()
    }

    #[test]
    fn a_yes_to_the_file_is_to_its_services_and_not_to_one_a_save_adds() {
        let mut m = on(Allowed::All, &["push"]);
        assert_eq!(m.services_run(), [("a".to_string(), "push".to_string())]);
        // Saved with another.
        let hash = |hash: &str| Some(hash.to_string());
        let items = m.config_ts.items.clone();
        step(&mut m, Step::Read { file: hash("b"), on: hash("a"), reloads: true, saved: true, items });
        step(&mut m, Step::Tried { hash: "b".into(), said: Ok(services(&["push", "chat"])), taken: vec![] });
        assert_eq!(ids(&m), ["push"]);
        let card = m.config_ts_reloaded().expect("a card").0.text;
        assert_eq!(card, "config.ts reloaded: turn it off and on for its new services; added “The chat”");
        let waits = m.what_runs().into_iter().find(|row| row.what.id == "chat").expect("listed");
        assert_eq!(waits.note(|_| String::new()), "turn config.ts off and on to let it");
        // An item, or a list of tags, of the same name is no yes to it.
        assert!(ids(&on(Allowed::These(vec!["push".into(), "tags\npush".into()]), &["push"])).is_empty());
    }

    #[test]
    fn none_runs_once_the_file_or_its_flag_is_off() {
        let mut m = on(Allowed::All, &["push"]);
        m.update(
            Action::SetFeatures { features: crate::features::Features::parse_list("").unwrap() }
                .sent_by(Origin::System),
        );
        assert!(ids(&m).is_empty());
        let mut m = on(Allowed::All, &["push"]);
        m.update(Action::ConfigTs(Step::Toggle).sent_by(Origin::User));
        assert!(ids(&m).is_empty());
    }

    #[test]
    fn one_that_fails_at_once_says_so_and_later_ones_only_in_what_runs() {
        let mut m = on(Allowed::All, &["push"]);
        assert_eq!(ended(&mut m, "a", 20, Some("no\nsecret"), false), ["The push failed: no secret"]);
        assert!(ended(&mut m, "a", 20, Some("no secret"), false).is_empty(), "said once");
        assert_eq!(ids(&m), ["push"]);
        let row = |m: &Model| m.what_runs().into_iter().find(|row| row.what.of == Of::Service).expect("listed");
        assert_eq!(row(&m).failed(), Some("no secret"));
        assert_eq!(row(&m).note(|_| "12:04".into()), "on, last ended 12:04");
        // One that had run a while.
        let mut m = on(Allowed::All, &["push"]);
        assert!(ended(&mut m, "a", 3_600_000, Some("the relay went"), false).is_empty());
        // Of a text before.
        assert!(ended(&mut m, "z", 20, Some("x"), true).is_empty());
        assert_eq!(ids(&m), ["push"]);
    }

    #[test]
    fn one_stopped_runs_again_as_the_file_is_saved_or_turned_on() {
        let mut m = on(Allowed::All, &["push"]);
        ended(&mut m, "a", 3_600_000, None, false);
        let said = ended(&mut m, "a", 20, Some("its process ended"), true);
        assert!(said[0].starts_with("The push is stopped, as it crashed 3 times: its process ended."), "{said:?}");
        assert!(ids(&m).is_empty());
        assert_eq!(m.what_runs().iter().find(|row| row.what.of == Of::Service).expect("listed").state, State::Stopped);
        let hash = |hash: &str| Some(hash.to_string());
        let items = m.config_ts.items.clone();
        step(&mut m, Step::Read { file: hash("b"), on: hash("a"), reloads: true, saved: true, items });
        step(&mut m, Step::Tried { hash: "b".into(), said: Ok(services(&["push"])), taken: vec![] });
        assert_eq!(ids(&m), ["push"]);
        let row = m.what_runs().into_iter().find(|row| row.what.of == Of::Service).expect("listed");
        assert_eq!((row.last, row.state), (None, State::Serves), "what failed was of the text before");
    }

    #[test]
    fn one_of_a_text_taken_back_ends_at_once() {
        let mut m = on(Allowed::All, &["push"]);
        let (hash, items) = (|hash: &str| Some(hash.to_string()), m.config_ts.items.clone());
        step(&mut m, Step::Read { file: hash("b"), on: hash("a"), reloads: true, saved: true, items: items.clone() });
        step(&mut m, Step::Tried { hash: "b".into(), said: Ok(services(&["push"])), taken: vec![] });
        assert_eq!(m.services_run(), [("b".to_string(), "push".to_string())]);
        m.update(Action::ConfigTs(Step::Undo).sent_by(Origin::User));
        assert!(ids(&m).is_empty());
        step(&mut m, Step::NotUndone);
        assert_eq!(m.services_run(), [("b".to_string(), "push".to_string())], "its disk was full: all stays");
        m.update(Action::ConfigTs(Step::Undo).sent_by(Origin::User));
        assert!(ended(&mut m, "b", 20, Some("late"), true).is_empty());
        step(&mut m, Step::NotUndone);
        assert!(m.services_run().is_empty() && m.services_stand()[0].stopped, "its last crash is not lost");
        m.update(Action::ConfigTs(Step::Undo).sent_by(Origin::User));
        // The file is back.
        step(&mut m, Step::Read { file: hash("a"), on: hash("a"), reloads: true, saved: true, items });
        step(&mut m, Step::Ran { hash: "a".into(), said: Ok(services(&["push"])), taken: vec![] });
        assert_eq!(m.services_run(), [("a".to_string(), "push".to_string())]);
    }

    #[test]
    fn it_waits_longer_each_time_and_a_lost_network_never_stops_it() {
        let mut runs = Runs::default();
        let waits: Vec<_> = (0..9).map(|n| runs.ended(End::Done, 50, n).expect("again") / 1000).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(runs.ended(End::Done, 60_000, 10), Some(1000), "it had begun well");
        assert!((0..1000).all(|n| runs.ended(End::Done, 50, n).is_some()));
    }

    #[test]
    fn three_crashes_in_ten_minutes_stop_it() {
        let mut runs = Runs::default();
        assert!(runs.ended(End::Crashed, 50, 0).is_some());
        assert!(runs.ended(End::Crashed, 50, 1000).is_some());
        assert!(runs.ended(End::Done, 50, 2000).is_some());
        assert!(runs.ended(End::Crashed, 50, 600_000).is_some(), "the first is long ago");
        assert_eq!(runs.ended(End::Crashed, 50, 600_500), None);
    }
}
