//! Short task names (`task_names` flag): a title too long for its row is named in a few words by
//! the summarizer, once; the row draws the name, its card the title.

use super::{Effect, Model};
use crate::features::Feature;
use crate::tasks::{self, Heading, TaskId};

impl Model {
    /// Asks once a run for the name of each task on show whose title is too long for its row:
    /// what needs you, runs, waits, or was done today (an older done task is not drawn).
    pub(super) fn settle_names(&mut self, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::TaskNames) {
            return;
        }
        let asked = &self.naming;
        let wanted: Vec<(TaskId, String)> = self
            .task_places()
            .into_iter()
            .filter(|place| place.heading != Heading::Done && place.task.needs_name())
            .filter(|place| !asked.contains(&place.task.id))
            .map(|place| (place.task.id, place.task.title.clone()))
            .collect();
        for (id, title) in wanted {
            self.naming.push(id);
            effects.push(Effect::NameTask { id, title });
        }
    }

    /// The summarizer's answer for task `id`: its name, if the answer reads as one. A failed or
    /// unreadable one leaves the title: it is not asked again this run.
    pub(super) fn task_named(&mut self, id: TaskId, answer: Result<String, String>) {
        let name = answer.ok().as_deref().and_then(tasks::name_from);
        if let Some(task) = self.tasks.list.iter_mut().find(|task| task.id == id && task.name.is_none()) {
            task.name = name;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::{Feature, Features};
    use crate::model::{Action, Effect, Model, Origin};
    use crate::tasks::{Assign, State};

    const LONG: &str = "hi, can you help me investigate why the snooze button loses focus";

    fn add(m: &mut Model, title: &str, state: State) -> Vec<Effect> {
        m.update(Action::TaskAdd { title: title.into(), priority: 3, state, tab: None, assign: Assign::default() })
    }

    fn asked(effects: &[Effect]) -> Vec<u32> {
        effects.iter().filter_map(|e| if let Effect::NameTask { id, .. } = e { Some(*id) } else { None }).collect()
    }

    fn named(m: &mut Model, id: u32, answer: Result<String, String>) {
        m.update(Action::TaskNamed { id, answer }.sent_by(Origin::System));
    }

    #[test]
    fn a_long_title_is_named_once_and_its_row_draws_the_name() {
        let mut m = Model::default();
        let effects = add(&mut m, LONG, State::NeedsYou);
        assert_eq!(
            effects.iter().find(|e| matches!(e, Effect::NameTask { .. })),
            Some(&Effect::NameTask { id: 1, title: LONG.into() })
        );
        // Asked: not again, answered or not.
        assert!(asked(&m.update(Action::Tick { now: 5 })).is_empty());
        named(&mut m, 1, Ok("\"Snooze loses focus.\"\n".into()));
        let task = m.tasks.get(1).unwrap();
        assert_eq!((task.row_title(), task.title.as_str()), ("Snooze loses focus", LONG));
        assert_eq!(m.card(1, 0).map(|card| card.title), Some(LONG.to_string()));
        // A second answer changes nothing.
        named(&mut m, 1, Ok("Other words".into()));
        assert_eq!(m.tasks.get(1).and_then(|t| t.name.clone()).as_deref(), Some("Snooze loses focus"));
    }

    #[test]
    fn a_short_title_an_old_done_task_and_a_flag_off_ask_for_none() {
        let mut m = Model::default();
        assert!(asked(&add(&mut m, "Fix login", State::NeedsYou)).is_empty());
        assert!(asked(&add(&mut m, LONG, State::Done)).is_empty());
        m.update(Action::SetFeatures { features: Features::default() });
        assert!(asked(&add(&mut m, LONG, State::Running)).is_empty());
        // On again: the running one is asked for, the done one still not.
        let effects = m.update(Action::SetFeatures { features: Features::all() });
        assert!(m.features.on(Feature::TaskNames));
        assert_eq!(asked(&effects), [3]);
    }

    #[test]
    fn a_failed_long_or_empty_answer_keeps_the_title_and_a_client_names_none() {
        let mut m = Model::default();
        add(&mut m, LONG, State::NeedsYou);
        named(&mut m, 1, Err("timed out".into()));
        named(&mut m, 1, Ok("  \n".into()));
        named(&mut m, 1, Ok("x".repeat(41)));
        assert_eq!(m.tasks.get(1).map(|t| t.row_title()), Some(LONG));
        m.update(Action::TaskNamed { id: 1, answer: Ok("Forged".into()) }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(1).and_then(|t| t.name.clone()), None);
    }
}
