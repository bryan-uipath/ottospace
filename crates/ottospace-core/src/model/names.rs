//! Short task names (`task_names` flag): a title too long for its row is named in a few words by
//! the summarizer, once; the row draws the name, its card the title. And under a task that needs
//! you with no card waiting, a line of what its agent's last reply asks of you, once a reply.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Effect, Model};
use crate::features::Feature;
use crate::talk::Subject;
use crate::tasks::{self, Group, Heading, TaskId};
use crate::transcript::{Entry, View};

/// The most of a reply sent to the summarizer: its end, where an agent asks.
pub(crate) const REPLY_MOST: usize = 4000;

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
        let name = answer.ok().as_deref().and_then(|a| tasks::line_from(a, tasks::NAME_MOST));
        if let Some(task) = self.tasks.list.iter_mut().find(|task| task.id == id && task.name.is_none()) {
            task.name = name;
        }
    }
}

impl Model {
    /// A task's conversation's last reply, when the task needs you for it: no turn runs, no card
    /// waits (a card has its own line), nothing was said after it, and its transcript is drawn (a
    /// terminal's is not kept up). Its key (its item and words: a rebuilt chat numbers items again)
    /// and its words.
    pub(super) fn last_reply(&self, id: TaskId) -> Option<(u64, &str)> {
        let needs = self.tasks.get(id).is_some_and(|task| task.group() == Some(Group::NeedsYou));
        let subject = Subject::Task(id);
        let native = needs && self.talk_view(&subject) == View::Native;
        let transcript = &self.chat(&subject).filter(|_| native)?.transcript;
        if transcript.busy() {
            return None;
        }
        let last =
            transcript.items().rev().find(|item| matches!(item.entry, Entry::Assistant { .. } | Entry::User { .. }));
        let Entry::Assistant { text, streaming: false } = &last?.entry else { return None };
        let mut key = DefaultHasher::new();
        (last?.id, text.text()).hash(&mut key);
        Some((key.finish(), text.text()))
    }

    /// Each reply a needs line is wanted for, not yet asked this run: task, key, its end.
    pub(super) fn needs_wanted(&self) -> impl Iterator<Item = (TaskId, u64, String)> {
        let ids: Vec<TaskId> = match self.features.on(Feature::TaskNames) {
            true => self
                .tasks
                .list
                .iter()
                .filter(|task| task.group() == Some(Group::NeedsYou))
                .map(|task| task.id)
                .collect(),
            false => Vec::new(),
        };
        let wanted: Vec<(TaskId, u64, String)> = ids
            .into_iter()
            .filter_map(|id| self.last_reply(id).map(|(item, text)| (id, item, text)))
            .filter(|(id, item, _)| !self.needs_asked.contains(&(*id, *item)))
            .map(|(id, item, text)| (id, item, tail(text, REPLY_MOST).to_string()))
            .collect();
        wanted.into_iter()
    }

    /// On a tick, as `settle_names`: asks once a reply. The flag off: lines and asks are forgotten.
    pub(super) fn settle_needs(&mut self, ticked: bool, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::TaskNames) {
            (self.needs_asked, self.needs_lines) = (Vec::new(), Vec::new());
            return;
        }
        if !ticked {
            return;
        }
        for (id, item, reply) in self.needs_wanted().collect::<Vec<_>>() {
            self.needs_asked.push((id, item));
            effects.push(Effect::SummarizeNeeds { id, item, reply });
        }
    }

    /// The summarizer's line for reply `item` of task `id`, if it reads as one.
    pub(super) fn task_needs(&mut self, id: TaskId, item: u64, answer: Result<String, String>) {
        let Some(line) = answer.ok().as_deref().and_then(|a| tasks::needs_from(a)) else { return };
        self.needs_lines.retain(|(task, _, _)| *task != id);
        self.needs_lines.push((id, item, line));
    }

    /// What task `id` needs, in one line, while it needs you for the reply that line read.
    /// The agent's words, summarized: drawn only, never in the state.
    pub fn needs_line(&self, id: TaskId) -> Option<&str> {
        let (item, _) = self.last_reply(id)?;
        self.needs_lines.iter().find(|(task, at, _)| (*task, *at) == (id, item)).map(|(_, _, line)| line.as_str())
    }
}

/// The last `most` bytes of `text`, cut at a character.
fn tail(text: &str, most: usize) -> &str {
    let mut at = text.len().saturating_sub(most);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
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

    fn said(m: &mut Model, id: u32, words: &str) {
        use crate::transcript::{Event, Outcome, Text};
        let events = vec![
            Event::TurnStarted,
            Event::Text { text: Text::new(words) },
            Event::TurnFinished { outcome: Outcome::Completed },
        ];
        let task = crate::talk::Subject::Task(id);
        m.update(Action::AgentEvents { task, events, at: 5 }.sent_by(Origin::System));
    }

    fn needs_asked(effects: &[Effect]) -> Vec<(u32, String)> {
        let asked = effects.iter().filter_map(|e| match e {
            Effect::SummarizeNeeds { id, reply, .. } => Some((*id, reply.clone())),
            _ => None,
        });
        asked.collect()
    }

    #[test]
    fn a_reply_that_needs_you_gets_one_line_until_the_next_reply() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Done. Shall I merge #12, or keep the made-up flag?");
        assert_eq!(m.tasks.get(id).and_then(|t| t.group()), Some(crate::tasks::Group::NeedsYou));
        let effects = m.update(Action::Tick { now: 6 });
        let asked = needs_asked(&effects);
        assert!(asked.contains(&(id, "Done. Shall I merge #12, or keep the made-up flag?".into())), "{asked:?}");
        // Once a reply.
        assert!(needs_asked(&m.update(Action::Tick { now: 7 })).iter().all(|(task, _)| *task != id));
        let item = effects.iter().find_map(|e| match e {
            Effect::SummarizeNeeds { id: task, item, .. } if *task == id => Some(*item),
            _ => None,
        });
        let item = item.unwrap_or_default();
        m.update(
            Action::TaskNeeds { id, item, answer: Ok("Merge #12 or keep the flag?\n".into()) }.sent_by(Origin::System),
        );
        assert_eq!(m.needs_line(id), Some("Merge #12 or keep the flag?"));
        // Never in the state: the agent's words.
        assert!(!serde_json::to_string(&m).unwrap_or_default().contains("Merge #12"));
        // A newer reply: the old line goes, a new one is asked for.
        said(&mut m, id, "Merged. Anything else?");
        assert_eq!(m.needs_line(id), None);
        assert_eq!(needs_asked(&m.update(Action::Tick { now: 8 })).iter().filter(|(task, _)| *task == id).count(), 1);
    }

    #[test]
    fn a_running_task_or_a_flag_off_asks_for_no_line() {
        let mut m = crate::model::chat::tests::two_live();
        m.update(Action::SetFeatures { features: Features::default() });
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Shall I merge?");
        assert!(needs_asked(&m.update(Action::Tick { now: 6 })).is_empty());
        m.update(Action::SetFeatures { features: Features::all() });
        m.update(Action::TaskSetState { id, state: State::Running }.sent_by(Origin::System));
        assert!(needs_asked(&m.update(Action::Tick { now: 7 })).iter().all(|(task, _)| *task != id));
    }

    #[test]
    fn a_line_goes_once_the_user_answers_elsewhere_or_the_conversation_shows_in_a_terminal() {
        use crate::transcript::{Event, Text, View};
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        said(&mut m, id, "Shall I merge?");
        let item = m.last_reply(id).map(|(item, _)| item).unwrap_or_default();
        m.update(Action::TaskNeeds { id, item, answer: Ok("Merge or not".into()) }.sent_by(Origin::System));
        assert_eq!(m.needs_line(id), Some("Merge or not"));
        // A long line is kept, cut at NEEDS_MOST with an ellipsis: the row cuts it shorter.
        let long = format!("Choose: {}", "rebase and fix comments ".repeat(20));
        m.update(Action::TaskNeeds { id, item, answer: Ok(long.clone()) }.sent_by(Origin::System));
        let kept = m.needs_line(id).unwrap_or_default();
        assert!(
            long.starts_with(kept.trim_end_matches('…')) && kept.chars().count() == crate::tasks::NEEDS_MOST + 1,
            "{kept}"
        );
        m.update(Action::TaskNeeds { id, item, answer: Ok("Merge or not".into()) }.sent_by(Origin::System));
        // Its terminal's transcript is not kept up: no line.
        m.restore_views(vec![(id, View::Terminal)]);
        assert_eq!(m.needs_line(id), None);
        m.restore_views(vec![(id, View::Native)]);
        // Answered in a terminal of the user's own: the reply needs nothing more.
        let events = vec![Event::UserText { text: Text::new("yes") }];
        m.update(Action::AgentEvents { task: crate::talk::Subject::Task(id), events, at: 6 }.sent_by(Origin::System));
        assert_eq!(m.needs_line(id), None);
    }
}
