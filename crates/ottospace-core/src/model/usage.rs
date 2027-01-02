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

/// A run's agent and level, its models picked from.
pub(crate) struct Picked {
    pub who: (Option<String>, Option<String>),
    /// The saved agent the model was picked for: its instructions, and its row in Agents.
    pub persona: Option<String>,
    /// Why that model, as the run's first message ends.
    pub why: Option<String>,
}

impl Model {
    /// `routine` as its model is picked: itself, or with the models and rule of the saved agent it names, and
    /// that agent. None: no choice.
    pub(super) fn routing(&self, routine: &Routine) -> Option<(Routine, Option<String>)> {
        if routine.chooses() {
            return Some((routine.clone(), None));
        }
        let agent = routine.agent.as_deref()?;
        let whole = self.is_saved(agent);
        let name = if whole { agent } else { agents::split_file(agent).0 };
        let saved = self.saved_named(name)?;
        // `runner: codex` with `[gpt-6-astra, gpt-6-luna]`: that runner's.
        let named = |models: &str| {
            let one = |one: &str| match saved.runner {
                Some(runner) if !one.contains('/') && self.candidate_runner(one).is_none() => {
                    format!("{}/{one}", runner.name())
                }
                _ => one.to_string(),
            };
            models.split('|').map(str::trim).filter(|one| !one.is_empty()).map(one).collect::<Vec<_>>().join(" | ")
        };
        let pick = crate::model_pick::Rule { low: saved.pick.low.as_deref().map(named), ..saved.pick.clone() };
        // The agent's own `effort:`, whose file's models then name none.
        let own = saved.effort.clone().filter(|_| !saved.models.as_ref().is_some_and(|models| models.contains('@')));
        let model = saved.models.as_deref().map(named);
        let effort = routine.efforts(whole).into_iter().next().or(own);
        let routed = Routine { agent: None, model, pick, effort, ..routine.clone() };
        routed.chooses().then(|| (routed, Some(saved.name.clone())))
    }

    /// The runner a routine's model names (`codex/gpt-6-astra@high`).
    fn candidate_runner(&self, model: &str) -> Option<RunnerId> {
        agents::read(&agents::model_tag(None, Some(model))?, &self.models).runner
    }

    /// The agent and level `routine`'s run starts with, its model picked now.
    pub(crate) fn routine_picked(&self, routine: &Routine) -> Picked {
        let plain = || Picked { who: self.routine_who(routine), persona: None, why: None };
        let Some((routed, persona)) = self.routing(routine) else { return plain() };
        let models = routed.model.as_deref().unwrap_or_default();
        let runner = |model: &str| self.candidate_runner(model);
        let left = |runner| self.usage.left(runner, self.now);
        // Chance is the clock's, and the routine's: two due at once are not picked alike.
        let seed = routine.name.bytes().fold(self.now, |seed, b| seed.wrapping_mul(31).wrapping_add(b.into()));
        let Some(pick) = routed.pick.pick(models, self.model_cutoff, runner, left, seed) else { return plain() };
        let picked = Routine { model: Some(pick.model.clone()), ..routed.clone() };
        let saved = persona.as_deref().map(|name| self.agent(name).runner);
        // A saved agent's first model is the one it starts by its name, an alias kept (`claude/opus`), unless its
        // `runner:` is another's.
        let first = models.split(" | ").next() == Some(pick.model.as_str());
        let who = match saved {
            Some(starts) if first && starts == runner(&pick.model) => self.routine_who(routine),
            // The routine's own levels, all of them, then the model's.
            Some(_) => {
                let whole = routine.agent.as_deref().is_some_and(|name| self.is_saved(name));
                self.routine_at(picked.agent(), [routine.efforts(whole), picked.efforts(false)].concat())
            }
            None => self.routine_who(&picked),
        };
        // The level it starts at, as `effort_at` has it.
        let asked = who.1.clone().or_else(|| self.agent(persona.as_deref()?).effort);
        let (default, worker) = (self.default_agent(), self.default_effort.as_deref());
        let name = who.0.as_deref().unwrap_or(default);
        let level = agents::effort(name, asked.as_deref(), default, worker, &self.models, &self.saved_agents);
        let level = level.map(|level| format!(" · effort {level}")).unwrap_or_default();
        let model = pick.model.split('@').next().unwrap_or_default();
        let why = Some(format!("{PICKED}{model}{level}: {}.", pick.why));
        Picked { who, persona, why }
    }

    /// The runners `routine` picks from: none where it leaves no choice, or names no runner.
    fn picks_of(&self, routine: &Routine) -> BTreeSet<RunnerId> {
        let Some((routed, _)) = self.routing(routine) else { return BTreeSet::new() };
        let candidates = routed.model.as_deref().into_iter().flat_map(|models| routed.pick.candidates(models));
        candidates.filter_map(|model| self.candidate_runner(model)).collect()
    }

    /// Until when `routine`, due since `at`, waits for a reading it picks by: never so long that it is missed. One
    /// whose last run is at work waits for none: its time is passed over now, not when that run ends.
    fn usage_wait(&self, routine: &Routine, at: u64) -> Option<u64> {
        let last = at.saturating_add(crate::routines::GRACE_MS - BEFORE_MISSED_MS);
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
