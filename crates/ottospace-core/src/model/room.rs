//! At most so many tasks run at once (`max_running_tasks`, `docs/ai/max-running.md`): one the user
//! starts over that waits under Later, and starts by itself once there is room (`later_start`).

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Effect, Model, State, Subject};
use crate::call::Phase;
use crate::later::{Fresh, Later, When};
use crate::tasks::{Task, TaskId};
use crate::workers::WorkerId;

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
    /// the user or a background command, or sleeps.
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
        let waits = transcript.is_some_and(|t| t.waits_on_commands());
        !asks && !waits && task.asleep.is_none() && (turn || task.shown() == State::Running)
    }

    /// How many more tasks may start now. None: no limit.
    pub(super) fn room(&self) -> Option<usize> {
        let away = self.curtain.is_some() && !self.call_mode.on();
        let most = if away { self.limits.curtain } else { self.limits.working };
        (most > 0).then(|| most.saturating_sub(self.running_here()))
    }

    /// `room`, of a machine (`workers.max_running_tasks`); none: this Mac.
    pub(super) fn room_on(&self, on: Option<WorkerId>) -> Option<usize> {
        let Some(on) = on else { return self.room() };
        let most = self.workers.iter().find(|w| w.id == on).map_or(0, |w| self.machine_limit(w));
        (most > 0).then(|| most.saturating_sub(self.at_work_on(on)))
    }

    /// The tasks that wait for room on a machine (none: this Mac), the next to start first: by priority, then oldest.
    pub(crate) fn room_line(&self, on: Option<WorkerId>) -> Vec<TaskId> {
        let waits = |task: &&Task| waits_for_room(task) && task.machine == on;
        let mut line: Vec<&Task> = self.tasks.list.iter().filter(waits).collect();
        line.sort_by_key(|task| (task.priority, task.id));
        line.into_iter().map(|task| task.id).collect()
    }

    /// Every line, this Mac's first.
    pub(super) fn room_lines(&self) -> Vec<Vec<TaskId>> {
        let machines = self.workers.iter().map(|w| Some(w.id));
        std::iter::once(None).chain(machines).map(|on| self.room_line(on)).collect()
    }

    /// Whether one more would be too many on this Mac.
    pub(super) fn no_room(&self) -> bool {
        self.no_room_on(None)
    }

    /// `full_on`, where one more would wait. Never where Later starts nothing (another instance keeps the arms).
    pub(super) fn no_room_on(&self, on: Option<WorkerId>) -> bool {
        self.later.read && self.full_on(on)
    }

    /// Whether one more would be too many on a machine (none: this Mac). Tasks already in line count: a less
    /// urgent one does not pass them.
    pub(super) fn full_on(&self, on: Option<WorkerId>) -> bool {
        self.room_on(on).is_some_and(|room| room <= self.room_line(on).len())
    }

    /// Whether task `id`, started now, would be that one.
    pub(super) fn over_limit(&self, id: TaskId) -> bool {
        let on = self.tasks.get(id).and_then(|task| task.machine);
        // In that line already (Start on, from another), it is not before itself.
        let before = || self.room_line(on).into_iter().filter(|of| *of != id).count();
        let full = self.later.read && self.room_on(on).is_some_and(|room| room <= before());
        full && self.agent_start(&Subject::Task(id)).is_some()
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
        let on = self.tasks.get(id).and_then(|task| task.machine);
        effects.push(Effect::Notice { text: format!("Later · starts when there's room · {}", self.running_on(on)) });
        true
    }

    /// `5 running`; of a machine's, `5 running on atlas`.
    pub(super) fn running_on(&self, on: Option<WorkerId>) -> String {
        match on.and_then(|on| self.workers.iter().find(|w| w.id == on)) {
            Some(w) => format!("{} running on {}", self.at_work_on(w.id), w.name),
            None => format!("{} running", self.running_here()),
        }
    }

    /// What its row says of a task in line: `next in line`, `2nd in line`.
    pub(super) fn line_fact(lines: &[Vec<TaskId>], id: TaskId) -> Option<String> {
        lines.iter().find_map(|line| line.iter().position(|of| *of == id)).map(|before| Self::nth_in_line(before + 1))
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
    use crate::activity::Station;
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
        assert_eq!(m.room_line(None), [high, low]);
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
        assert_eq!(m.room_line(None), [low]);
    }

    /// The user's `%atlas` over that machine's own limit waits for it, whatever this Mac runs, and starts there
    /// when one ends its turn.
    #[test]
    fn a_task_for_a_machine_at_its_limit_waits_in_that_machines_line() {
        const ATLAS: Option<WorkerId> = Some(WorkerId(9));
        let mut m = limited(1, 1);
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: crate::model::workers::tests::atlas() }.sent_by(Origin::User));
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        let (first, started) = enter(&mut m, "one %atlas >app");
        assert_eq!(started, [first]);
        // Its limit alone: here there is room.
        let (here, started) = enter(&mut m, "two >app");
        assert_eq!(started, [here]);
        m.update(Action::OpenCompose { text: "three %atlas >app p4".into() }.sent_by(Origin::User));
        let says = m.box_read().waits().expect("no room there");
        assert_eq!((says.line.as_str(), says.on), ("1 running on atlas · this would be next in line", None));
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let (low, started) = enter(&mut m, "three %atlas >app p4");
        assert!(started.is_empty());
        let (high, _) = enter(&mut m, "four %atlas >app p1");
        let (waits, _) = enter(&mut m, "five >app");
        assert_eq!((m.room_line(ATLAS), m.room_line(None)), (vec![high, low], vec![waits]));
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let fact = |id| later.rows.iter().find(|row| row.id == id).and_then(|row| row.fact.clone());
        assert_eq!([high, low, waits].map(|id| fact(id).unwrap()), ["next in line", "2nd in line", "next in line"]);
        ends(&mut m, first);
        assert!(m.due(1_100));
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [high], "this Mac's line does not move");
        assert_eq!(m.tasks.get(high).unwrap().machine, ATLAS);
        m.open_section(crate::model::Section::Tasks, &mut Vec::new());
        // Start on it, from this Mac's line, is held to its limit too; Start now is not.
        let start = |m: &mut Model, item| {
            let row = MenuOf::Row(crate::list::ListRow::Task(waits));
            m.update(Action::RowMenuClose.sent_by(Origin::User));
            m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
            let index = m.row_menu().unwrap().1.iter().position(|i| *i == item).expect("listed");
            m.update(Action::RowMenuChoose { index: Some(index) }.sent_by(Origin::User))
        };
        let effects = start(&mut m, Item::StartOn(WorkerId(9)));
        assert!(began(&mut m, &effects).is_empty());
        assert_eq!((m.room_line(ATLAS), m.room_line(None)), (vec![waits, low], vec![]));
        let effects = start(&mut m, Item::StartNow);
        assert_eq!(began(&mut m, &effects), [waits]);
        // No limit any more: the line starts.
        m.workers_reach.max_running_tasks.clear();
        let effects = tick(&mut m, 1_200);
        assert_eq!(began(&mut m, &effects), [low]);
    }

    /// `atlas` paired, sharing `app`, at most one task at once there; as many as ever here.
    fn atlas_of_one() -> Model {
        let mut m = limited(0, 0);
        let repo = crate::repos::Repo { name: "app".into(), path: "/r/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: crate::model::workers::tests::atlas() }.sent_by(Origin::User));
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        m
    }

    /// After a quit the tasks are read before the machines: the line waits for them, its arms kept.
    #[test]
    fn a_machines_line_waits_until_the_machines_are_read_and_the_flag_is_on() {
        let mut m = atlas_of_one();
        enter(&mut m, "one %atlas >app");
        let (waits, _) = enter(&mut m, "two %atlas >app");
        let workers = std::mem::take(&mut m.workers);
        m.workers_read = false;
        ends(&mut m, TaskId::from(1u8));
        assert!(!m.due(1_100) && tick(&mut m, 1_100).is_empty());
        let armed = |m: &Model| m.later_armed(m.tasks.get(waits).unwrap()).is_ok();
        assert!(armed(&m));
        m.update(Action::WorkersRestore { workers, jobs: vec![] }.sent_by(Origin::System));
        let features = m.features.clone();
        m.update(
            Action::SetFeatures { features: features.clone().with(crate::features::Feature::Workers, false) }
                .sent_by(Origin::System),
        );
        assert!(tick(&mut m, 1_200).is_empty(), "never on this Mac instead");
        assert!(armed(&m) && m.room_line(None).is_empty());
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        let effects = tick(&mut m, 1_300);
        assert_eq!(began(&mut m, &effects), [waits]);
        // Its machine removed: missed, and said.
        let (gone, _) = enter(&mut m, "three %atlas >app");
        m.workers.clear();
        assert!(began_none(&mut m, 1_400));
        assert!(m.tasks.get(gone).unwrap().later.as_ref().unwrap().missed);
        assert!(m.unstarted_notice().unwrap().text.contains("its machine is gone"));
    }

    fn began_none(m: &mut Model, at: u64) -> bool {
        let effects = tick(m, at);
        began(m, &effects).is_empty()
    }

    /// From this Mac's line to a machine with one place free: it starts, not held by itself; one on hold, with
    /// none free, waits there and starts in its turn.
    #[test]
    fn start_on_takes_a_free_place_and_one_on_hold_waits_for_it() {
        let mut m = atlas_of_one();
        m.update(Action::MaxRunning { limits: Limits { working: 1, curtain: 1 } }.sent_by(Origin::System));
        enter(&mut m, "here >app");
        let (first, _) = enter(&mut m, "one >app");
        let on = |m: &mut Model, id| {
            m.by_user = true;
            let mut effects = Vec::new();
            m.start_on(id, WorkerId(9), &mut effects);
            began(m, &effects)
        };
        assert_eq!(m.room_line(None), [first]);
        assert_eq!(on(&mut m, first), [first]);
        let (held, _) = enter(&mut m, "two >app");
        m.tasks.set_state(held, State::Parked);
        assert!(on(&mut m, held).is_empty());
        assert_eq!(m.room_line(Some(WorkerId(9))), [held]);
        ends(&mut m, first);
        let effects = tick(&mut m, 1_100);
        assert_eq!(began(&mut m, &effects), [held]);
    }

    #[test]
    fn the_curtain_makes_room_and_a_call_takes_it_back() {
        let mut m = limited(1, 3);
        let ids: Vec<TaskId> = ["one", "two", "three"].map(|line| enter(&mut m, line).0).into();
        assert_eq!(m.room_line(None), ids[1..]);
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
        assert!(began(&mut m, &effects).is_empty() && m.room_line(None) == [id] && !m.due(5_001));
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

    /// Its turn over, a build in the background holds no place; a sub-agent there does.
    #[test]
    fn a_task_waiting_on_a_background_command_makes_room_and_one_on_a_sub_agent_does_not() {
        for (tool, runs) in [("Bash", 0), ("Agent", 1), ("Workflow", 1)] {
            let mut m = limited(1, 1);
            let (first, _) = enter(&mut m, "one");
            let (next, _) = enter(&mut m, "two");
            let station = if tool == "Bash" { Station::Shell } else { Station::Agents };
            let call = Event::ToolStart {
                id: "a".into(),
                parent: None,
                tool: tool.into(),
                station,
                label: tool.into(),
                detail: Default::default(),
                diff: None,
                gist: None,
            };
            let events = vec![
                Event::TurnStarted,
                call,
                Event::Subtask { id: Some("a".into()), description: Default::default() },
                Event::TurnFinished { outcome: crate::transcript::Outcome::Completed },
            ];
            m.update(Action::AgentEvents { task: Subject::Task(first), events, at: 1_050 }.sent_by(Origin::System));
            assert_eq!(m.tasks.get(first).unwrap().state, State::Running, "{tool}");
            assert_eq!(m.running_here(), runs, "{tool}");
            let effects = tick(&mut m, 1_100);
            assert_eq!(began(&mut m, &effects), if runs == 0 { vec![next] } else { vec![] }, "{tool}");
        }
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
            assert!(m.room_line(None).is_empty());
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
                    Model::line_fact(&[line], n).unwrap()
                })
                .collect::<Vec<_>>(),
            ["4th in line", "11th in line", "21st in line"]
        );
    }
}
