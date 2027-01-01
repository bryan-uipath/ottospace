//! At most so many tasks run at once (`max_running_tasks`, `docs/ai/max-running.md`): one the user
//! starts over that waits under Later, and starts by itself once there is room (`later_start`). So does the
//! user's reply to a task whose agent rests.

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
        let resumed = self.resume_left.iter().chain(&self.resume_reads).chain(&self.finish.resume).copied();
        let resumed = resumed.filter(|id| !paused(id));
        // A resume whose session is still read is on its way too.
        let starting = self.starting.iter().map(|(of, _)| of).chain(&self.awaiting).filter_map(Subject::task);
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
        let replies = self.replies();
        let waits = |task: &&Task| (waits_for_room(task) || replies.contains(&task.id)) && task.machine == on;
        let mut line: Vec<&Task> = self.tasks.list.iter().filter(waits).collect();
        line.sort_by_key(|task| (task.priority, task.id));
        line.into_iter().map(|task| task.id).collect()
    }

    /// The tasks whose agent rests and gets the user's reply once there is room.
    pub(super) fn replies(&self) -> BTreeSet<TaskId> {
        let lined = self.chats.iter().filter(|chat| chat.lined).filter_map(|chat| chat.subject.task());
        lined.filter(|id| self.reply_in_line(*id)).collect()
    }

    /// Not while its agent works on by itself, or asks: that needs the user first.
    pub(super) fn reply_in_line(&self, id: TaskId) -> bool {
        let subject = Subject::Task(id);
        let rests = |chat: &super::chat::Chat| chat.lined && !chat.transcript.busy();
        self.chat(&subject).is_some_and(rests)
            && !self.queue_of(&subject).is_empty()
            && self.tasks.live(id).is_some_and(|task| task.undone() && !task.asks)
            && !self.agent_works(id)
            && !self.starting.iter().any(|(of, _)| *of == subject)
    }

    /// `subject` is a started task whose replies the limit holds: not a call's, nor the dispatcher's.
    pub(super) fn limited(&self, subject: &Subject) -> bool {
        let Some(task) = subject.task().and_then(|id| self.tasks.live(id)) else { return false };
        let alone = task.board.is_none() && self.tasks.host(task.id) == task.id && !task.dispatched;
        let begun = self.chat(subject).is_some_and(|chat| !chat.transcript.preview);
        self.later.read && self.room_on(task.machine).is_some() && alone && begun && task.undone()
    }

    /// The user's ↵ to `subject`, its agent idle or ended, would wait: no room, or its last one waits already.
    pub fn reply_waits(&self, subject: &Subject) -> bool {
        let Some(id) = subject.task().filter(|_| self.limited(subject)) else { return false };
        let chat = self.chat(subject);
        let busy = chat.is_some_and(|chat| chat.transcript.busy()) || self.is_ending(subject) || self.agent_works(id);
        let moves = self.handing(id).is_some() || self.starting.iter().any(|(of, _)| of == subject);
        // One that only the user may start (`agent_start`), or nothing can, does not wait.
        let theirs = self.tasks.get(id).is_some_and(|task| task.loads && task.machine.is_none());
        let starts = || self.talk_live(subject) || (!theirs && self.agent_would(subject).is_some());
        !busy && !moves && starts() && (chat.is_some_and(|chat| chat.lined) || self.full_before(id))
    }

    /// `subject`'s queue waits in line from here on.
    pub(super) fn in_line(&mut self, subject: &Subject, effects: &mut Vec<Effect>) {
        let Some(chat) = self.chat_mut(subject) else { return };
        (chat.lined, chat.held) = (true, false);
        let on = subject.task().and_then(|id| self.tasks.get(id)).and_then(|task| task.machine);
        effects.push(Effect::Notice { text: format!("Later · sends when there's room · {}", self.running_on(on)) });
    }

    /// `subject`'s queue waits for room no more: it goes as its agent takes it.
    pub(super) fn unline(&mut self, subject: &Subject) {
        if let Some(chat) = self.chat_mut(subject).filter(|chat| chat.lined) {
            (chat.lined, chat.held) = (false, false);
        }
    }

    /// Room for task `id`'s reply: sent, its agent started first if it ended. Never shown.
    pub(super) fn reply_go(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(id);
        self.unline(&subject);
        // Its own worktree went meanwhile: back first, as Resume (`readded`).
        if !self.talk_live(&subject) && self.regain_worktree(id, effects) {
            return;
        }
        self.read_before_resume(&subject, false, effects);
        if self.talk_live(&subject) {
            return self.send_queued(&subject, effects);
        }
        let brief = self.tasks.get(id).and_then(|task| task.materials_dir().map(str::to_string));
        match self.agent_start(&subject) {
            Some(start) => self.launch(subject, start, brief, effects),
            // Nothing here to start: the message waits for the user's ↵, under Needs you.
            None => self.reply_holds(&subject),
        }
    }

    /// What waits for `subject`'s agent waits for the user's ↵ instead.
    pub(super) fn reply_holds(&mut self, subject: &Subject) {
        let waits = !self.queue_of(subject).is_empty();
        if let Some(chat) = self.chat_mut(subject).filter(|_| waits) {
            chat.held = true;
        }
    }

    /// The user put `subject` off, or stopped it: its reply in line does not start it again.
    pub(super) fn reply_off(&mut self, subject: &Subject) {
        if self.chat(subject).is_some_and(|chat| chat.lined) {
            self.reply_holds(subject);
        }
    }

    /// After every step: a line of no message is none, a stop or hold of the user's takes it out of the line, and
    /// a task done or dismissed leaves it, its messages held.
    pub(super) fn settle_replies(&mut self) {
        let lined = self.chats.iter().filter(|chat| chat.lined).map(|chat| chat.subject.clone());
        for subject in lined.collect::<Vec<_>>() {
            let empty = self.queue_of(&subject).is_empty();
            let open = subject.task().and_then(|id| self.tasks.live(id)).is_some_and(|task| task.undone());
            if let Some(chat) = self.chat_mut(&subject).filter(|chat| chat.held || empty || !open) {
                (chat.lined, chat.held) = (false, chat.held || !empty);
            }
        }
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
        self.later.read && self.full_before(id) && self.agent_start(&Subject::Task(id)).is_some()
    }

    /// No place for task `id` where it runs. In that line already (Start on, from another), it is not before itself.
    fn full_before(&self, id: TaskId) -> bool {
        let on = self.tasks.get(id).and_then(|task| task.machine);
        let before = || self.room_line(on).into_iter().filter(|of| *of != id).count();
        self.room_on(on).is_some_and(|room| room <= before())
    }

    /// The user's start of task `id` over the limit: filed under Later, armed, where it was asked for.
    /// False: there is room, the user's ⌘↵ passes the limit, or nothing here to start.
    pub(super) fn hold_for_room(
        &mut self,
        id: TaskId,
        shares: bool,
        fresh: Option<Fresh>,
        effects: &mut Vec<Effect>,
    ) -> bool {
        if !self.by_user || self.start_past_limit || !self.over_limit(id) {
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
        self.tasks.get(id).is_some_and(|task| super::later_start::waits(task, u64::MAX)) || self.reply_in_line(id)
    }

    /// The user's Start now, over the limit.
    pub(crate) fn start_over(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if self.by_user && self.reply_in_line(id) {
            return self.reply_go(id, effects);
        }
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

    /// The user's ↵ on `line`: its task, and what started.
    pub(in crate::model) fn enter(m: &mut Model, line: &str) -> (TaskId, Vec<TaskId>) {
        m.update(Action::OpenCompose { text: line.into() }.sent_by(Origin::User));
        let effects = m.update(Action::ComposeEnter.sent_by(Origin::User));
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

    /// ⌘↵ in the conversation of a task in line was its Done: it starts it, over the limit, with what is written.
    #[test]
    fn command_enter_on_a_task_in_line_starts_it_and_never_finishes_it() {
        for words in ["", "and the logs"] {
            let mut m = limited(1, 10);
            enter(&mut m, "one");
            let (waits, started) = enter(&mut m, "two");
            assert!(started.is_empty());
            m.update(Action::TaskTalk { id: waits }.sent_by(Origin::User));
            m.update(Action::TalkKeys { on: true }.sent_by(Origin::User));
            crate::model::chat::tests::typed(&mut m, words);
            assert_eq!((m.start_key(), m.done_key()), (Some(Action::TalkStart), None), "{words:?}");
            assert!(!m.done_tip(waits).contains("⌘↵"));
            let effects = m.update(Action::TalkStart.sent_by(Origin::User));
            // Pressed again while it starts: neither.
            assert_eq!((m.start_key(), m.done_key()), (None, None), "{words:?}");
            assert_eq!(began(&mut m, &effects), [waits], "{words:?}");
            assert_eq!(m.done_key(), None, "its first turn is on its way");
        }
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

    /// The user writes `text` to task `id` and presses ↵, or ⌘↵ (`now`).
    fn says(m: &mut Model, id: TaskId, text: &str, now: bool) -> Vec<Effect> {
        m.update(Action::TaskTalk { id }.sent_by(Origin::User));
        m.update(Action::TalkKeys { on: true }.sent_by(Origin::User));
        crate::model::chat::tests::typed(m, text);
        assert!(!now || m.talk_sends(), "⌘↵ with words is never Done");
        m.update(if now { Action::TalkSendNow } else { Action::TalkSend }.sent_by(Origin::User))
    }

    fn sent(effects: &[Effect], id: TaskId) -> bool {
        effects.iter().any(|e| matches!(e, Effect::AgentSend { task, .. } if task.task() == Some(id)))
    }

    /// At most one at once: `asks`, a P4, waits for the user; `works` runs.
    fn one_asks() -> (Model, TaskId, TaskId) {
        let mut m = limited(1, 1);
        let (asks, _) = enter(&mut m, "asks p4");
        ends(&mut m, asks);
        let (works, started) = enter(&mut m, "works");
        assert_eq!(started, [works]);
        (m, asks, works)
    }

    /// The owner's case: a P2 in line goes before the user's reply to a P4.
    #[test]
    fn a_reply_with_no_room_waits_under_later_by_its_priority() {
        let (mut m, asks, works) = one_asks();
        assert_eq!(m.next_task(), Some(asks));
        let (urgent, _) = enter(&mut m, "urgent p2");
        assert!(!sent(&says(&mut m, asks, "go on", false), asks));
        assert_eq!((m.room_line(None), m.next_task()), (vec![urgent, asks], None));
        let sections = m.task_sections(1_000);
        let later = sections.iter().find(|s| s.heading == Heading::Later).unwrap();
        let facts: Vec<_> = later.rows.iter().map(|row| (row.id, row.fact.clone().unwrap())).collect();
        assert_eq!(facts, [(urgent, "next in line".into()), (asks, "2nd in line".into())]);
        // A second one joins it.
        assert!(!sent(&says(&mut m, asks, "and this", false), asks));
        assert_eq!(m.queue_of(&Subject::Task(asks)).len(), 2);
        ends(&mut m, works);
        let effects = tick(&mut m, 1_100);
        assert_eq!((began(&mut m, &effects), sent(&effects, asks)), (vec![urgent], false));
        ends(&mut m, urgent);
        assert!(m.due(1_200));
        assert!(sent(&tick(&mut m, 1_200), asks));
        assert!(m.room_line(None).is_empty() && m.running_here() == 1);
        assert_eq!(m.tasks.get(asks).unwrap().state, State::Running);
    }

    #[test]
    fn a_reply_goes_at_once_with_room_or_by_command_enter_or_start_now() {
        let (mut m, asks, works) = one_asks();
        assert!(sent(&says(&mut m, asks, "now", true), asks), "over the limit");
        let (mut m2, asks2, works2) = one_asks();
        ends(&mut m2, works2);
        assert!(sent(&says(&mut m2, asks2, "go on", false), asks2), "with room");
        ends(&mut m, asks);
        says(&mut m, asks, "go on", false);
        // An empty box: ⌘↵ sends what waits.
        assert!(m.talk_sends() && !m.done_tip(asks).contains("⌘↵"), "Done does not say a key that sends");
        assert!(sent(&m.update(Action::TalkSendNow.sent_by(Origin::User)), asks));
        ends(&mut m, asks);
        says(&mut m, asks, "again", false);
        assert!(m.waits_to_start(asks));
        m.by_user = true;
        let mut effects = Vec::new();
        m.start_over(asks, &mut effects);
        assert!(sent(&effects, asks));
        // Mid-turn a message waits for its own agent alone.
        says(&mut m, works, "and this", false);
        assert!(m.room_line(None).is_empty());
    }

    /// Its agent ended: gone on with once there is room, or at once by ⌘↵, then sent the message.
    #[test]
    fn a_reply_to_an_ended_agent_starts_it_once_there_is_room() {
        const ID: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";
        for now in [false, true] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            m.tasks.link(asks, crate::sessions::Link { runner: "claude".into(), id: ID.into(), state: None });
            m.update(Action::AgentExited { task: of.clone() }.sent_by(Origin::System));
            assert!(!m.talk_live(&of));
            let mut effects = says(&mut m, asks, "go on", now);
            if !now {
                assert!(!effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
                assert_eq!(m.room_line(None), [asks]);
                m.update(Action::TaskTalk { id: works }.sent_by(Origin::User));
                ends(&mut m, works);
                effects = tick(&mut m, 1_100);
                assert_eq!(m.tab_task(), Some(works), "never shown");
            }
            // Its session is read first: its place is taken meanwhile.
            assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })), "{effects:?}");
            assert_eq!(m.running_here(), if now { 2 } else { 1 });
            let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found: None, past: Vec::new() };
            let effects = m.update(read.sent_by(Origin::System));
            assert!(effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
            let up = Action::AgentStarted { task: of.clone(), session: None, at: 1_101 };
            let up = m.update(up.sent_by(Origin::System));
            assert!(sent(&up, asks), "{up:?}");
        }
    }

    /// The user's stop, of a turn its agent began by itself or of the agent: what waited is theirs to send again.
    #[test]
    fn a_stop_takes_a_reply_out_of_the_line() {
        for turn in [true, false] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            says(&mut m, asks, "go on", false);
            if turn {
                let events = vec![Event::TurnStarted];
                m.update(Action::AgentEvents { task: of.clone(), events, at: 1_050 }.sent_by(Origin::System));
                m.update(Action::TalkInterrupt.sent_by(Origin::User));
                ends(&mut m, asks);
            } else {
                m.update(Action::TaskStop { id: of.clone() }.sent_by(Origin::User));
                m.update(Action::AgentExited { task: of.clone() }.sent_by(Origin::System));
            }
            ends(&mut m, works);
            assert!(m.room_line(None).is_empty() && !m.due(1_100), "turn {turn}");
            assert!(tick(&mut m, 1_100).is_empty(), "turn {turn}");
            assert!(m.chat(&of).is_some_and(|chat| chat.held) && m.queue_of(&of).len() == 1);
        }
    }

    /// A stop with nothing waiting holds nothing: the next reply waits for room. One that held a message keeps it.
    #[test]
    fn a_stop_before_a_reply_lets_none_past_the_limit() {
        for waited in [false, true] {
            let (mut m, asks, works) = one_asks();
            let of = Subject::Task(asks);
            m.update(
                Action::AgentEvents { task: of.clone(), events: vec![Event::TurnStarted], at: 1_050 }
                    .sent_by(Origin::System),
            );
            if waited {
                says(&mut m, asks, "stopped", false);
            }
            m.update(Action::TaskTalk { id: asks }.sent_by(Origin::User));
            m.update(Action::TalkInterrupt.sent_by(Origin::User));
            ends(&mut m, asks);
            assert!(m.chat(&of).is_some_and(|chat| chat.held));
            if waited {
                m.by_user = true;
                assert!(m.send_message(&of, "a review".into(), &mut Vec::new()));
                m.by_user = false;
            } else {
                assert!(!sent(&says(&mut m, asks, "go on", false), asks));
            }
            assert_eq!(m.room_line(None), if waited { vec![] } else { vec![asks] });
            ends(&mut m, works);
            assert_eq!(sent(&tick(&mut m, 1_100), asks), !waited);
        }
    }

    /// `one_asks`, its P4's agent ended, a reply to it in line.
    fn ended_in_line() -> (Model, TaskId, TaskId) {
        let (mut m, asks, works) = one_asks();
        let id = "8f14e45f-ceea-467f-a8d3-0242ac130003".to_string();
        m.tasks.link(asks, crate::sessions::Link { runner: "claude".into(), id, state: None });
        m.update(Action::AgentExited { task: Subject::Task(asks) }.sent_by(Origin::System));
        says(&mut m, asks, "go on", false);
        assert_eq!(m.room_line(None), [asks]);
        (m, asks, works)
    }

    #[test]
    fn a_reply_in_line_to_an_ended_agent_is_taken_back_and_outlives_other_conversations() {
        let (mut m, asks, _) = ended_in_line();
        for n in 0..40 {
            m.keep_chat(&Subject::Task(1_000 + n));
        }
        assert_eq!(m.room_line(None), [asks]);
        let id = m.queue_of(&Subject::Task(asks))[0].id;
        m.update(Action::QueueRemove { id }.sent_by(Origin::User));
        assert!(m.queue_of(&Subject::Task(asks)).is_empty() && m.room_line(None).is_empty());
    }

    /// Its session found at work elsewhere: the reply waits for the user, never neither sent nor held.
    #[test]
    fn a_reply_whose_agent_does_not_start_is_held() {
        let (mut m, asks, works) = ended_in_line();
        ends(&mut m, works);
        let effects = tick(&mut m, 1_100);
        let (runner, id) = m.session_of(&Subject::Task(asks)).unwrap();
        assert!(effects.iter().any(|e| matches!(e, Effect::ReadSession { .. })));
        m.tasks
            .link(asks, crate::sessions::Link { runner: runner.clone(), id: id.clone(), state: Some(State::Running) });
        m.update(Action::SessionRead { runner, id, found: None, past: Vec::new() }.sent_by(Origin::System));
        assert!(m.chat(&Subject::Task(asks)).is_some_and(|chat| chat.held && !chat.lined));
    }

    /// An empty ↵ on an ended agent's held queue, as after a restart: with no room it takes its place
    /// in line, and starts nothing past the limit; again, it stays there. ⌘↵ sends it, never Done.
    #[test]
    fn an_empty_enter_on_a_held_reply_waits_for_room() {
        let (mut m, asks, _) = ended_in_line();
        m.update(Action::TaskTalk { id: asks }.sent_by(Origin::User));
        if let Some(chat) = m.chat_mut(&Subject::Task(asks)) {
            (chat.lined, chat.held) = (false, true);
        }
        assert!(m.room_line(None).is_empty());
        let of = Subject::Task(asks);
        let queue = crate::chat_page::queue(&m, m.chat(&of).unwrap()).unwrap();
        assert_eq!(queue.when, Some("waiting for you: ↵ waits for room"));
        assert!(m.talk_sends(), "⌘↵ is not Done");
        let enter = || Action::TalkSend.sent_by(Origin::User);
        assert!(matches!(&m.update(enter())[..], [Effect::Notice { .. }]));
        assert_eq!(m.room_line(None), [asks]);
        assert_eq!((m.update(enter()), m.room_line(None)), (vec![], vec![asks]));
        // Held again: ⌘↵ goes past the line.
        if let Some(chat) = m.chat_mut(&of) {
            (chat.lined, chat.held) = (false, true);
        }
        let now = m.update(Action::TalkSendNow.sent_by(Origin::User));
        assert!(now.iter().any(|e| matches!(e, Effect::ReadSession { .. } | Effect::StartAgent { .. })), "{now:?}");
        assert!(m.chat(&of).is_some_and(|chat| !chat.held && !chat.lined));
    }

    /// Only the user starts one whose folder came back from a machine with settings of its own.
    #[test]
    fn a_reply_only_the_user_may_start_the_agent_of_never_waits() {
        let (mut m, asks, _) = ended_in_line();
        let of = Subject::Task(asks);
        m.unline(&of);
        assert!(m.reply_waits(&of));
        m.tasks.get_mut(asks).unwrap().loads = true;
        assert!(!m.reply_waits(&of));
    }

    #[test]
    fn a_task_put_off_takes_its_reply_out_of_the_line() {
        for n in 0..4 {
            let (mut m, asks, works) = one_asks();
            says(&mut m, asks, "go on", false);
            let act = match n {
                0 => Action::TaskHold { id: asks },
                1 => Action::RowHold { id: asks },
                2 => Action::TaskSnooze { id: asks, until: 90_000 },
                _ => Action::RowSnooze { id: asks, until: 90_000 },
            };
            m.update(act.sent_by(Origin::User));
            ends(&mut m, works);
            assert!(m.room_line(None).is_empty() && !sent(&tick(&mut m, 1_100), asks), "{n}");
            assert_eq!(m.queue_of(&Subject::Task(asks)).len(), 1);
        }
    }

    /// A phone's message goes at once, what waited in line before it.
    #[test]
    fn a_devices_message_waits_for_no_room() {
        let (mut m, asks, _) = one_asks();
        says(&mut m, asks, "go on", false);
        let all = super::super::remote::Grants { read: true, answer: true, start: true, control: true };
        let act = Action::RemoteMessage { task: asks, text: "and this".into() };
        let effects = m.update(act.sent_by(Origin::Remote(all)));
        assert!(sent(&effects, asks), "{effects:?}");
        assert!(m.room_line(None).is_empty() && m.queue_of(&Subject::Task(asks)).len() == 1);
    }

    /// Done, or its message taken back: out of the line, nothing sent.
    #[test]
    fn a_reply_in_line_leaves_it_with_its_task_or_its_message() {
        let (mut m, asks, works) = one_asks();
        says(&mut m, asks, "go on", false);
        let id = m.queue_of(&Subject::Task(asks))[0].id;
        m.update(Action::QueueRemove { id }.sent_by(Origin::User));
        assert_eq!((m.room_line(None), m.next_task()), (vec![], Some(asks)));
        says(&mut m, asks, "go on", false);
        m.update(Action::TaskDone { id: asks }.sent_by(Origin::User));
        assert!(m.room_line(None).is_empty());
        ends(&mut m, works);
        assert!(!sent(&tick(&mut m, 1_100), asks));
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
