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

    /// The task's own agent runs, or a member's.
    pub(crate) fn call_runs(&self, id: TaskId) -> bool {
        self.agent_runs(&Subject::Task(id)) || self.call(id).any(|task| self.agent_runs(&Subject::Task(task.id)))
    }

    /// A member's agent works.
    pub(super) fn call_works(&self, id: TaskId) -> bool {
        self.call(id).any(|task| task.state == State::Running)
    }

    /// The agents of the task and its members stop, as its Stop, Done or dismissal says.
    pub(super) fn stop_call(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let ids: Vec<TaskId> = std::iter::once(id).chain(self.call(id).map(|task| task.id)).collect();
        for id in ids {
            self.act(Action::TaskStop { id: Subject::Task(id) }, effects);
        }
    }

    /// Task `id`'s own agent waits on the user: a card, or its session's in a terminal. Its turn
    /// merely over (`WaitsFor::Turn`) asks nothing.
    fn agent_asks(&self, task: &Task) -> bool {
        let chat = self.chat(&Subject::Task(task.id)).map(|chat| &chat.transcript);
        let card = chat.is_some_and(|t| t.live && !t.cards.is_empty());
        let waits = |link: &crate::sessions::Link| self.waiting(&link.runner, &link.id).map(|(_, waits)| waits);
        card || task.session.as_ref().and_then(waits).is_some_and(|waits| waits != WaitsFor::Turn)
    }

    /// A member of the task waits on the user.
    pub(super) fn call_asks(&self, id: TaskId) -> bool {
        self.call(id).any(|task| task.asks || self.agent_asks(task))
    }

    /// What a task's call says of it: needs you while an agent of it asks, else running while a
    /// member works. A member whose turn is over asks nothing: its answer is for the call.
    /// None: no member asks or works.
    pub(super) fn call_state(&self, host: &Task) -> Option<State> {
        let (asks, works) = (self.call_asks(host.id), self.call_works(host.id));
        let state = if asks || self.agent_asks(host) { State::NeedsYou } else { State::Running };
        (asks || works).then_some(state)
    }

    /// After every step, once `Task::asks` is settled: each task's `Task::call`.
    pub(super) fn settle_calls(&mut self) {
        let calls: Vec<Option<State>> = match self.tasks.members.is_empty() {
            true => Vec::new(),
            false => self.tasks.list.iter().map(|task| self.call_state(task)).collect(),
        };
        for (at, task) in self.tasks.list.iter_mut().enumerate() {
            task.call = calls.get(at).copied().flatten();
        }
    }
}
