//! The usage readings a routine picks its model by (`model_pick`): when they are asked for, and the pick.

use std::collections::{BTreeMap, BTreeSet};

use super::{Effect, Model, Section};
use crate::agents;
use crate::model_pick::Step;
use crate::routines::Routine;
use crate::runner::RunnerId;

/// `usage_commands` by runner, and `model_cutoff`.
pub(super) fn usage_settings(settings: &crate::settings::Settings) -> (BTreeMap<RunnerId, String>, u8) {
    let named = |(name, text): (&String, &String)| Some((RunnerId::named(name)?, text.clone()));
    let commands = settings.usage_commands.iter().flatten().filter_map(named).collect();
    (commands, settings.model_cutoff.unwrap_or(crate::model_pick::CUTOFF))
}

impl Model {
    /// The runner a routine's model names (`codex/gpt-6-astra@high`).
    fn candidate_runner(&self, model: &str) -> Option<RunnerId> {
        agents::read(&agents::model_tag(None, Some(model))?, &self.models).runner
    }

    /// The agent and level `routine`'s run starts with, its model picked now, and why that one.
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
        let why = format!("Taloplex picked this run's model, {}: {}.", pick.model, pick.why);
        (self.routine_who(&Routine { model: Some(pick.model), ..routine.clone() }), Some(why))
    }

    /// The runners `routine` picks from: none where it leaves no choice, or names no runner.
    fn picks_of(&self, routine: &Routine) -> BTreeSet<RunnerId> {
        let models = routine.model.as_deref().filter(|_| routine.chooses());
        let candidates = models.into_iter().flat_map(|models| routine.pick.candidates(models));
        candidates.filter_map(|model| self.candidate_runner(model)).collect()
    }

    /// The routine `name` is due but picks its model by a reading still to come.
    pub(super) fn usage_waits(&self, name: &str) -> bool {
        let mut of = self.routines.listed.iter().filter(|r| r.name == name);
        of.any(|r| !self.picks_of(r).is_empty()) && self.usage.step(self.now) != Step::Ready
    }

    /// When a reading is due: at once for a routine due now, and kept fresh while the section is open, where
    /// ▶ picks by the last one.
    pub(super) fn usage_due(&self) -> Option<u64> {
        let open = self.sidebar() == Some(Section::Routines);
        (open && self.routines.listed.iter().any(|r| !self.picks_of(r).is_empty())).then(|| self.usage.stale_at())
    }

    /// Asks for a reading, if one is due, of the runners the routines name.
    pub(super) fn usage_ask(&mut self, effects: &mut Vec<Effect>) {
        let due = self.routines.due(self.now);
        let fires = due.iter().any(|(name, _, missed)| !missed && self.usage_waits(name));
        let open = self.usage_due().is_some_and(|at| at <= self.now);
        if !(fires || open) || self.usage.step(self.now) != Step::Ask {
            return;
        }
        let runners: BTreeSet<RunnerId> = self.routines.listed.iter().flat_map(|r| self.picks_of(r)).collect();
        let of = |runner| (runner, self.runner_command(runner), self.usage_commands.get(&runner).cloned());
        let runners = runners.into_iter().map(of).collect();
        effects.push(Effect::ReadUsage { asked: self.usage.asking(self.now), runners });
    }
}
