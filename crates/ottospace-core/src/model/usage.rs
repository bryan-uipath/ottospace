//! The usage readings a routine picks its model by (`model_pick`): when they are asked for, and the pick.

use std::collections::BTreeSet;

use super::{Effect, Model, Section};
use crate::agents;
use crate::model_pick::Step;
use crate::routines::Routine;
use crate::runner::RunnerId;

/// How a run's first message says its pick: found again when an unstarted run is picked anew.
const PICKED: &str = "\n\nTaloplex picked this run's model, ";

/// How long before a fire would be missed it goes without its reading.
const BEFORE_MISSED_MS: u64 = 10_000;

/// `body` with `why` in place of an earlier pick's.
pub(super) fn repicked(body: &str, why: Option<&str>) -> String {
    let kept = match body.rfind(PICKED) {
        Some(at) => {
            let rest = &body[at + PICKED.len()..];
            format!("{}{}", &body[..at], rest.find("\n\n").map_or("", |end| &rest[end..]))
        }
        None => body.to_string(),
    };
    kept + why.unwrap_or_default()
}

impl Model {
    /// The runner a routine's model names (`codex/gpt-6-astra@high`).
    fn candidate_runner(&self, model: &str) -> Option<RunnerId> {
        agents::read(&agents::model_tag(None, Some(model))?, &self.models).runner
    }

    /// The agent and level `routine`'s run starts with, its model picked now, and why that one, as its first
    /// message ends.
    pub(super) fn routine_picked(&self, routine: &Routine) -> ((Option<String>, Option<String>), Option<String>) {
        let models = routine.model.as_deref().filter(|_| routine.chooses());
        let pick = models.and_then(|models| {
            let runner = |model: &str| self.candidate_runner(model);
            let left = |runner| self.usage.left(runner, self.now);
            // Chance is the clock's, and the routine's: two due at once are not picked alike.
            let seed = routine.name.bytes().fold(self.now, |seed, b| seed.wrapping_mul(31).wrapping_add(b.into()));
            routine.pick.pick(models, self.model_cutoff, runner, left, seed)
        });
        let Some(pick) = pick else { return (self.routine_who(routine), None) };
        let who = self.routine_who(&Routine { model: Some(pick.model.clone()), ..routine.clone() });
        // The level it starts at: the file's `effort:` wins over the model's own.
        let level = who.1.as_ref().map(|level| format!(" · effort {level}")).unwrap_or_default();
        let model = pick.model.split('@').next().unwrap_or_default();
        let why = format!("{PICKED}{model}{level}: {}.", pick.why);
        (who, Some(why))
    }

    /// The runners `routine` picks from: none where it leaves no choice, or names no runner.
    fn picks_of(&self, routine: &Routine) -> BTreeSet<RunnerId> {
        let models = routine.model.as_deref().filter(|_| routine.chooses());
        let candidates = models.into_iter().flat_map(|models| routine.pick.candidates(models));
        candidates.filter_map(|model| self.candidate_runner(model)).collect()
    }

    /// Until when `routine`, due since `at`, waits for a reading it picks by: never so long that it is missed. One
    /// whose last run is at work waits for none: its time is passed over now, not when that run ends.
    fn usage_wait(&self, routine: &Routine, at: u64) -> Option<u64> {
        let last = at + crate::routines::GRACE_MS - BEFORE_MISSED_MS;
        let until = |runner| match self.usage.step(runner, self.now) {
            Step::Ready => None,
            Step::Ask => Some(self.now),
            Step::Wait(until) => Some(until.min(last)),
        };
        let runners = self.picks_of(routine);
        if runners.is_empty() || self.now >= last || self.routine_at_work(&routine.name) {
            return None;
        }
        runners.into_iter().filter_map(until).max()
    }

    /// The routine `name`, due since `at`, still waits for its reading.
    pub(super) fn usage_waits(&self, name: &str, at: u64) -> bool {
        let routine = self.routines.listed.iter().find(|r| r.name == name);
        routine.and_then(|routine| self.usage_wait(routine, at)).is_some_and(|until| until > self.now)
    }

    /// When a routine fires next, of those the reads gave: one that waits for a reading, once it stops.
    pub(super) fn routine_next(&self) -> Option<u64> {
        self.routines
            .pending()
            .map(|(r, at)| if at > self.now { at } else { self.usage_wait(r, at).unwrap_or(at) })
            .min()
    }

    /// The runners the open section keeps fresh: its ▶ picks by the last reading.
    fn usage_shown(&self) -> BTreeSet<RunnerId> {
        let open = self.sidebar() == Some(Section::Routines);
        self.routines.listed.iter().filter(|_| open).flat_map(|r| self.picks_of(r)).collect()
    }

    /// When the open section asks for a reading next.
    pub(super) fn usage_due(&self) -> Option<u64> {
        self.usage_shown().into_iter().map(|runner| self.usage.next(runner)).min()
    }

    /// Asks for the readings due: of the runners a routine due now picks from, and those on show.
    pub(super) fn usage_ask(&mut self, effects: &mut Vec<Effect>) {
        let fires = self.routines.pending().filter(|(r, at)| *at <= self.now && self.usage_wait(r, *at).is_some());
        let mut runners: BTreeSet<RunnerId> = fires.flat_map(|(r, _)| self.picks_of(r)).collect();
        runners.extend(self.usage_shown());
        runners.retain(|runner| self.usage.step(*runner, self.now) == Step::Ask);
        if runners.is_empty() {
            return;
        }
        let of = |runner: &RunnerId| (*runner, self.runner_command(*runner), self.usage_commands.get(runner).cloned());
        let asks = runners.iter().map(of).collect();
        let runners: Vec<RunnerId> = runners.into_iter().collect();
        effects.push(Effect::ReadUsage { asked: self.usage.asking(&runners, self.now), runners: asks });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_picks_words_go_as_a_new_one_is_made() {
        let (old, new) = (format!("Do it.{PICKED}codex/a: x."), format!("{PICKED}claude/b: y."));
        assert_eq!(repicked(&old, Some(&new)), format!("Do it.{new}"));
        assert_eq!(repicked(&format!("{old}\n\nMine too."), Some(&new)), format!("Do it.\n\nMine too.{new}"));
        assert_eq!([repicked(&old, None), repicked("Do it.", None)], ["Do it.", "Do it."]);
    }
}
