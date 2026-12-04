//! Short task names (`task_names` flag): a title too long for its row is named in a few words by
//! the summarizer, once; the row draws the name, its card the title.

use super::{Effect, Model};
use crate::features::Feature;
use crate::tasks::{self, Heading, TaskId};

impl Model {
    /// Each task on show whose title is too long for its row, not yet asked for this run: what
    /// needs you, runs, waits, or was done today (an older done task is not drawn). None while
    /// the flag is off.
    pub(super) fn names_wanted(&self) -> impl Iterator<Item = (TaskId, String)> {
        let on = self.features.on(Feature::TaskNames);
        let places = if on { self.task_places() } else { Vec::new() };
        let wanted = places.into_iter().filter(|place| place.heading != Heading::Done && place.task.needs_name());
        let wanted: Vec<(TaskId, String)> = wanted
            .filter(|place| !self.naming.contains(&place.task.id))
            .map(|place| (place.task.id, place.task.title.clone()))
            .collect();
        wanted.into_iter()
    }

    /// On a tick, which every path carries out (`due` asks for one), asks once a run for each
    /// wanted name. The flag off: what was asked and not answered may be asked again.
    pub(super) fn settle_names(&mut self, ticked: bool, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::TaskNames) {
            let tasks = &self.tasks;
            self.naming.retain(|id| tasks.get(*id).is_some_and(|task| task.name.is_some()));
            return;
        }
        if !ticked {
            return;
        }
        for (id, title) in self.names_wanted().collect::<Vec<_>>() {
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

    fn tick(m: &mut Model) -> Vec<u32> {
        asked(&m.update(Action::Tick { now: 5 }))
    }

    #[test]
    fn a_long_title_is_named_once_at_the_next_tick_and_its_row_draws_the_name() {
        let mut m = Model::default();
        // Asked only on a tick: every path carries a tick's effects out (a restore's at start too).
        assert!(asked(&add(&mut m, LONG, State::NeedsYou)).is_empty());
        assert!(m.due(5));
        let effects = m.update(Action::Tick { now: 5 });
        assert!(effects.contains(&Effect::NameTask { id: 1, title: LONG.into() }));
        // Asked: not again, answered or not, and no tick is due for it.
        assert!(!m.due(5) && tick(&mut m).is_empty());
        named(&mut m, 1, Ok("\"Snooze loses focus\".\n".into()));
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
        add(&mut m, "Fix login", State::NeedsYou);
        add(&mut m, LONG, State::Done);
        assert!(tick(&mut m).is_empty());
        m.update(Action::SetFeatures { features: Features::default() });
        add(&mut m, LONG, State::Running);
        assert!(!m.due(5) && tick(&mut m).is_empty());
        // On again: the running one is asked for, the done one still not.
        m.update(Action::SetFeatures { features: Features::all() });
        assert!(m.features.on(Feature::TaskNames));
        assert_eq!(tick(&mut m), [3]);
    }

    #[test]
    fn asked_then_off_and_on_again_is_asked_again() {
        let mut m = Model::default();
        add(&mut m, LONG, State::NeedsYou);
        assert_eq!(tick(&mut m), [1]);
        m.update(Action::SetFeatures { features: Features::default() });
        // Its answer while off is dropped (the flag's action).
        named(&mut m, 1, Ok("Snooze loses focus".into()));
        m.update(Action::SetFeatures { features: Features::all() });
        assert_eq!(tick(&mut m), [1]);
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
