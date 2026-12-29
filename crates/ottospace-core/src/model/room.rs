//! At most so many tasks run at once (`max_running_tasks`, `docs/ai/max-running.md`): one the user
//! starts over that waits under Later, and starts by itself once there is room (`later_start`).

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Effect, Model, State, Subject};
use crate::call::Phase;
use crate::later::{Fresh, Later, When};
use crate::tasks::{Task, TaskId};

/// `max_running_tasks` in the settings. 0: no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// While the user works at the Mac, and in a call.
    pub working: usize,
    /// While the Curtain is up.
    pub curtain: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { working: 5, curtain: 10 }
    }
}

impl Limits {
    pub const NONE: Limits = Limits { working: 0, curtain: 0 };
}

/// Why a client may not set them: its tasks are what they hold.
pub const LIMITS_SETTINGS: &str = "max_running_tasks is the settings'";

impl Model {
    /// The tasks whose agents work on this Mac now, a call of several as one: not one that waits for
    /// the user, or sleeps.
    pub(crate) fn running_here(&self) -> usize {
        let works = |id: &TaskId| self.agent_works(*id);
        let paused = |id: &TaskId| self.call_phase(self.tasks.host(*id)) == Some(Phase::Paused);
        // A call between its members and its mediator has no agent, and is at work.
        let closing = self.tasks.list.iter().map(|task| task.id);
        let closing = closing.filter(|id| self.call_phase(*id) == Some(Phase::Closing));
        // Those that ran at the last quit go on once their sessions are read.
        let resumed = self.resume_left.iter().chain(&self.resume_reads).copied().filter(|id| !paused(id));
        let starting = self.starting.iter().filter_map(|(of, _)| of.task());
        let all = self.agents.iter().filter_map(Subject::task).filter(works).chain(starting);
        let all = all.chain(self.making.iter().map(|m| m.task)).chain(closing).chain(resumed);
        let here = all.filter(|id| !self.on_worker(&Subject::Task(*id))).map(|id| self.tasks.host(id));
        here.collect::<BTreeSet<_>>().len()
    }

    /// By the agent, not the task's state alone: one put on hold in a turn works on.
    pub(super) fn agent_works(&self, id: TaskId) -> bool {
        let Some(task) = self.tasks.get(id) else { return false };
        let transcript = self.chat(&Subject::Task(id)).map(|chat| &chat.transcript);
        let asks = task.asks || transcript.is_some_and(|t| !t.cards.is_empty());
        let turn = transcript.is_some_and(|t| t.turn.is_some());
        !asks && task.asleep.is_none() && (turn || task.shown() == State::Running)
    }

    /// How many more tasks may start now. None: no limit.
    pub(super) fn room(&self) -> Option<usize> {
        let away = self.curtain.is_some() && !self.call_mode.on();
        let most = if away { self.limits.curtain } else { self.limits.working };
        (most > 0).then(|| most.saturating_sub(self.running_here()))
    }

    /// The tasks that wait for room, the next to start first: by priority, then oldest.
    pub(crate) fn room_line(&self) -> Vec<TaskId> {
        let mut line: Vec<&Task> = self.tasks.list.iter().filter(|task| waits_for_room(task)).collect();
        line.sort_by_key(|task| (task.priority, task.id));
        line.into_iter().map(|task| task.id).collect()
    }

    /// Whether one more would be too many on this Mac. Tasks already in line count: a less urgent one does not
    /// pass them. Never where Later starts nothing (another instance keeps the arms).
    pub(super) fn no_room(&self) -> bool {
        self.later.read && self.room().is_some_and(|room| room <= self.room_line().len())
    }

    /// Whether task `id`, started now, would be that one.
    pub(super) fn over_limit(&self, id: TaskId) -> bool {
        let subject = Subject::Task(id);
        self.no_room() && !self.on_worker(&subject) && self.agent_start(&subject).is_some()
    }

    /// The user's start of task `id` over the limit: filed under Later, armed, where it was asked for.
    /// False: there is room, or nothing here to start.
    pub(super) fn hold_for_room(
        &mut self,
        id: TaskId,
        shares: bool,
        fresh: Option<Fresh>,
        effects: &mut Vec<Effect>,
    ) -> bool {
        if !self.by_user || !self.over_limit(id) {
            return false;
        }
        self.keep_place(id, shares, fresh.as_ref());
        self.later_file(id, Later::room(fresh), effects);
        let running = self.running_here();
        effects.push(Effect::Notice { text: format!("Later · starts when there's room · {running} running") });
        true
    }

    /// What its row says of a task in line: `next in line`, `2nd in line`.
    pub(super) fn line_fact(line: &[TaskId], id: TaskId) -> Option<String> {
        line.iter().position(|of| *of == id).map(|before| Self::nth_in_line(before + 1))
    }

    /// `next in line`, `2nd in line`.
    pub(super) fn nth_in_line(place: usize) -> String {
        let end = match (place % 10, place % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        if place == 1 { "next in line".into() } else { format!("{place}{end} in line") }
    }

    /// Whether task `id` waits to start by itself, at a time or for room: its menu starts it now.
    pub(crate) fn waits_to_start(&self, id: TaskId) -> bool {
        self.tasks.get(id).is_some_and(|task| super::later_start::waits(task, u64::MAX))
    }

    /// The user's Start now, over the limit.
    pub(crate) fn start_over(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if self.by_user && self.waits_to_start(id) {
            self.talk_to(Subject::Task(id), true, effects);
        }
    }
}

pub(super) fn waits_for_room(task: &Task) -> bool {
    let room = task.later.as_ref().is_some_and(|later| later.when == When::Room);
    room && super::later_start::waits(task, u64::MAX)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::row_menu::{Item, MenuOf};
    use crate::tasks::Heading;
    use crate::transcript::Event;

    fn tick(m: &mut Model, now: u64) -> Vec<Effect> {
        m.update(Action::Tick { now }.sent_by(Origin::System))
    }

    /// The tasks whose agents these start, each then running.
    pub(in crate::model) fn began(m: &mut Model, effects: &[Effect]) -> Vec<TaskId> {
        let started = effects.iter().filter_map(|e| match e {
            Effect::StartAgent { task, .. } => task.task(),
            _ => None,
        });
        let started: Vec<TaskId> = started.collect();
        for id in &started {
            let at = m.now + 1;
            m.update(Action::AgentStarted { task: Subject::Task(*id), session: None, at }.sent_by(Origin::System));
        }
        started
    }

    /// Task `id`'s turn ends: it waits for the user.
    fn ends(m: &mut Model, id: TaskId) {
        let events = vec![Event::TurnFinished { outcome: crate::transcript::Outcome::Completed }];
        m.update(Action::AgentEvents { task: Subject::Task(id), events, at: m.now + 1 }.sent_by(Origin::System));
    }

    /// The user's ⌘↵ on `line`: its task, and what started.
    pub(in crate::model) fn enter(m: &mut Model, line: &str) -> (TaskId, Vec<TaskId>) {
        m.update(Action::OpenCompose { text: line.into() }.sent_by(Origin::User));
        let effects = m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::User));
        let started = began(m, &effects);
        (m.tasks.list.iter().map(|task| task.id).max().unwrap(), started)
    }

    pub(in crate::model) fn limited(working: usize, curtain: usize) -> Model {
        let mut m = Model::default();
        m.later.read = true;
        m.update(Action::MaxRunning { limits: Limits { working, curtain } }.sent_by(Origin::System));
        tick(&mut m, 1_000);
        m
    }

    #[test]
    fn a_start_over_the_limit_waits_and_the_most_urgent_starts_when_one_ends() {
        let mut m = limited(2, 10);
        let ids = ["one", "two"].map(|line| {
            let (id, started) = enter(&mut m, line);
            assert_eq!(started, [id]);
            id
        });
        let (low, started) = enter(&mut m, "three p4");
        assert!(started.is_empty() && m.running_here() == 2);
        let (high, _) = enter(&mut m, "four p1");
        assert_eq!(m.room_line(), [high, low]);
        assert_eq!(m.later_next(), None, "nothing to look at until one ends");
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let rows: Vec<_> = later.rows.iter().map(|row| (row.id, row.fact.clone().unwrap())).collect();
        assert_eq!(rows, [(high, "next in line".into()), (low, "2nd in line".into())]);
        // One waits for the user: its place is free.
        ends(&mut m, ids[0]);
        assert!(m.due(1_100));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [high]);
        // Answered, three run: none is stopped, none more starts.
        m.update(
            Action::AgentEvents { task: Subject::Task(ids[0]), events: vec![Event::TurnStarted], at: 1_150 }
                .sent_by(Origin::System),
        );
        assert!(m.running_here() == 3 && !m.due(1_200));
        assert_eq!(m.room_line(), [low]);
    }

    #[test]
    fn the_curtain_makes_room_and_a_call_takes_it_back() {
        let mut m = limited(1, 3);
        let ids: Vec<TaskId> = ["one", "two", "three"].map(|line| enter(&mut m, line).0).into();
        assert_eq!(m.room_line(), ids[1..]);
        m.update(Action::CallMode { mode: crate::call_mode::Mode::On }.sent_by(Origin::System));
        m.update(Action::CurtainDraw { now: 1_000, seed: 0 }.sent_by(Origin::User));
        assert!(!m.due(1_100), "in a call");
        m.update(Action::CallMode { mode: crate::call_mode::Mode::Off }.sent_by(Origin::System));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), ids[1..]);
    }

    #[test]
    fn the_users_start_now_passes_the_limit_and_is_theirs_alone() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        let row = MenuOf::Row(crate::list::ListRow::Task(id));
        for (origin, starts) in [(Origin::Socket, false), (Origin::User, true)] {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(Origin::User));
            let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::StartNow);
            let effects = m.update(Action::RowMenuChoose { index: at }.sent_by(origin));
            assert_eq!(began(&mut m, &effects) == [id], starts, "{origin:?}");
            m.update(Action::RowMenuClose.sent_by(Origin::User));
        }
        assert!(m.running_here() == 2 && m.later.arms.is_empty());
        let limits = Action::MaxRunning { limits: Limits::NONE };
        assert_eq!(m.refusal(&limits, Origin::Socket), Some(LIMITS_SETTINGS));
    }

    #[test]
    fn a_task_in_line_starts_after_a_restart_and_never_by_its_file_alone() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        let (task, arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        let json = serde_json::to_value(&task.later).unwrap();
        assert_eq!(json, serde_json::json!({"when": "room", "then": "start"}));
        for (arms, starts) in [(arms, true), (Vec::new(), false)] {
            let mut m = limited(1, 1);
            m.tasks.list.push(task.clone());
            m.later.arms = arms;
            let effects = tick(&mut m, 2_000);
            assert_eq!(began(&mut m, &effects) == [id], starts);
            assert_eq!(m.tasks.get(id).unwrap().later.as_ref().is_some_and(|later| later.missed), !starts);
        }
    }

    #[test]
    fn one_in_line_at_a_restart_is_not_changed_before_the_models_are_read() {
        let mut m = limited(1, 1);
        enter(&mut m, "one");
        let (id, _) = enter(&mut m, "two");
        let (task, mut arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        arms[0].who.as_mut().unwrap().agents[0].model = Some("a-model-only-the-cli-lists".into());
        let mut m = limited(1, 1);
        m.tasks.list.push(task);
        m.later.arms = arms;
        assert!(!m.due(2_000));
        m.update(Action::RecheckModels { told: false }.sent_by(Origin::System));
        m.update(Action::ModelsRead { asked: 1, models: Vec::new() }.sent_by(Origin::System));
        tick(&mut m, 2_100);
        assert!(m.tasks.get(id).unwrap().later.as_ref().unwrap().missed, "changed indeed");
    }

    #[test]
    fn a_time_that_comes_while_all_places_are_taken_waits_its_turn() {
        let mut m = limited(1, 1);
        let (first, _) = enter(&mut m, "one");
        let id = m.tasks.add("tidy".into(), 3, State::Captured);
        m.tasks.get_mut(id).unwrap().later = Some(Later::start_at(5_000, None));
        let task = m.tasks.get(id).unwrap().clone();
        m.later_arm(&task);
        assert!(m.due(5_000));
        let effects = tick(&mut m, 5_000);
        assert!(began(&mut m, &effects).is_empty() && m.room_line() == [id] && !m.due(5_001));
        // In line from then on: a restart does not miss it.
        let (task, arms) = (m.tasks.get(id).unwrap().clone(), m.later.arms.clone());
        let mut again = limited(1, 1);
        again.tasks.list.push(task);
        again.later.arms = arms;
        let effects = tick(&mut again, 9_000);
        assert_eq!(began(&mut again, &effects), [id]);
        ends(&mut m, first);
        let effects = tick(&mut m, 5_100);
        assert_eq!(began(&mut m, &effects), [id]);
    }

    #[test]
    fn a_working_agent_counts_whatever_its_tasks_state_and_one_to_resume_too() {
        let mut m = limited(2, 2);
        let (id, _) = enter(&mut m, "one");
        let of = Subject::Task(id);
        let events = vec![Event::TurnStarted];
        m.update(Action::AgentEvents { task: of, events, at: 1_002 }.sent_by(Origin::System));
        m.update(Action::TaskHold { id }.sent_by(Origin::User));
        assert_eq!(m.running_here(), 1, "on hold, its turn goes on");
        m.resume_left.push(77);
        assert_eq!(m.running_here(), 2);
    }

    #[test]
    fn nothing_waits_where_another_instance_keeps_the_arms() {
        let mut m = limited(1, 1);
        m.later.read = false;
        assert!(["one", "two"].iter().all(|line| enter(&mut m, line).1.len() == 1));
    }

    #[test]
    fn a_clients_undo_puts_no_task_back_in_line() {
        for (origin, missed) in [(Origin::Socket, true), (Origin::User, false)] {
            let mut m = limited(1, 1);
            enter(&mut m, "one");
            let (id, _) = enter(&mut m, "two");
            m.update(Action::RowSnooze { id, until: 90_000 }.sent_by(Origin::User));
            assert!(m.room_line().is_empty());
            m.update(Action::TaskUndo.sent_by(origin));
            assert_eq!(m.tasks.get(id).unwrap().later.as_ref().unwrap().missed, missed);
        }
    }

    #[test]
    fn with_no_limit_every_start_starts() {
        let mut m = limited(0, 0);
        assert!((0..12).all(|n| enter(&mut m, &format!("task {n}")).1.len() == 1));
        assert_eq!(
            (4..=4)
                .chain([11, 21])
                .map(|n| {
                    let line: Vec<TaskId> = (1..=n).collect();
                    Model::line_fact(&line, n).unwrap()
                })
                .collect::<Vec<_>>(),
            ["4th in line", "11th in line", "21st in line"]
        );
    }
}
