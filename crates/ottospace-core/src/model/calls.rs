//! A call: a task and its members (`Task::member_of`). What the task shows for them (`Task::call`)
//! is derived after every step over its own agent's state, so nothing that moves either needs to know.

use super::{Action, Effect, Model};
use crate::sessions::WaitsFor;
use crate::talk::Subject;
use crate::tasks::{State, Task, TaskId};

impl Model {
    /// The members of `host`'s call not dismissed.
    pub(super) fn call(&self, host: TaskId) -> impl Iterator<Item = &Task> {
        self.tasks.members.iter().filter(move |task| task.member_of == Some(host) && !task.dismissed)
    }

    /// Its members have the task (`call::Phase::waits`), an agent of theirs up or not yet.
    pub(super) fn call_waits(&self, id: TaskId) -> bool {
        self.call_phase(id).is_some_and(crate::call::Phase::waits)
    }

    /// A call of task `id` is under way, its own agent at work in it or not.
    pub(super) fn call_goes(&self, id: TaskId) -> bool {
        self.call_phase(id).is_some_and(crate::call::Phase::goes)
    }

    /// The task's own agent runs, or a member's.
    pub(crate) fn call_runs(&self, id: TaskId) -> bool {
        self.call_waits(id)
            || self.agent_runs(&Subject::Task(id))
            || self.call(id).any(|task| self.agent_runs(&Subject::Task(task.id)))
    }

    /// A member's agent works (one asleep until its own wake does not), or the call goes on without
    /// the task's own.
    pub(super) fn call_works(&self, id: TaskId) -> bool {
        let sleeps = |id| self.chat(&Subject::Task(id)).is_some_and(|chat| chat.transcript.sleeps_long().is_some());
        self.call_waits(id) || self.call(id).any(|task| task.state == State::Running && !sleeps(task.id))
    }

    /// The agents of the task and its members stop, as its Stop, Done or dismissal says.
    pub(crate) fn stop_call(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let ids: Vec<TaskId> = std::iter::once(id).chain(self.call(id).map(|task| task.id)).collect();
        // Its own first: a call at work stops its members with it, once. A round's Stop is not its agent's.
        self.call_stop(id, effects);
        for task in ids {
            if task != id && self.is_ending(&Subject::Task(task)) {
                continue;
            }
            self.act(Action::TaskStop { id: Subject::Task(task) }, effects);
        }
    }

    /// Task `id`'s own agent waits on the user: a card, or its session's in a terminal. Its turn
    /// merely over (`WaitsFor::Turn`) asks nothing.
    pub(super) fn agent_asks(&self, task: &Task) -> bool {
        let chat = self.chat(&Subject::Task(task.id)).map(|chat| &chat.transcript);
        let card = chat.is_some_and(|t| t.live && !t.cards.is_empty());
        let waits = |link: &crate::sessions::Link| self.waiting(&link.runner, &link.id).map(|(_, waits)| waits);
        card || task.session.as_ref().and_then(waits).is_some_and(|waits| waits != WaitsFor::Turn)
    }

    /// A member of the task waits on the user. Asked now, not `Task::asks`: `settle_finish` comes before that is settled.
    fn call_asks(&self, id: TaskId) -> bool {
        self.call(id).any(|task| self.foot_asks(task.id) || self.agent_asks(task))
    }

    /// What a task's call says of it: needs you while an agent of it asks, else running while a
    /// member works. A member whose turn is over asks nothing: its answer is for the call.
    /// None: no member asks or works.
    pub(super) fn call_state(&self, host: &Task) -> Option<State> {
        if self.call_asks(host.id) {
            return Some(State::NeedsYou);
        }
        let asks = || self.foot_asks(host.id) || self.agent_asks(host);
        self.call_works(host.id).then(|| if asks() { State::NeedsYou } else { State::Running })
    }

    /// The task's call says it needs the user now.
    pub(super) fn call_needs(&self, id: TaskId) -> bool {
        self.tasks.live(id).is_some_and(|task| self.call_state(task) == Some(State::NeedsYou))
    }

    /// After every step, once `Task::asks` is settled: each task's `Task::call`. A routine's run
    /// whose call is over has its verdict read, as `settle_verdicts` does with no call.
    pub(super) fn settle_calls(&mut self, effects: &mut Vec<Effect>) {
        let calls: Vec<Option<State>> =
            match self.tasks.members.is_empty() && self.tasks.list.iter().all(|task| task.board.is_none()) {
                true => Vec::new(),
                false => self.tasks.list.iter().map(|task| self.call_state(task)).collect(),
            };
        let mut over = Vec::new();
        for (at, task) in self.tasks.list.iter_mut().enumerate() {
            let was = std::mem::replace(&mut task.call, calls.get(at).copied().flatten());
            if was.is_some()
                && task.call.is_none()
                && !task.dismissed
                && task.routine.is_some()
                && task.state == State::NeedsYou
            {
                over.push(task.id);
            }
        }
        over.retain(|id| self.run_over(*id));
        effects.extend(over.into_iter().map(|task| Effect::RoutineVerdictRead { task }));
    }
}
