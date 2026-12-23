//! A call: a task and its members (`Task::member_of`). What the task shows for them, derived after
//! every step, so nothing that moves a member's state needs to know of its task.

use super::{Action, Effect, Model, Moved};
use crate::talk::Subject;
use crate::tasks::{State, Task, TaskId};

/// A host's state the call may move: open, and not on hold.
fn follows(host: &Task) -> bool {
    !host.dismissed && !matches!(host.state, State::Done | State::Cleaned | State::Parked)
}

impl Model {
    /// The members of `host`'s call not dismissed.
    pub(super) fn call(&self, host: TaskId) -> impl Iterator<Item = &Task> {
        self.tasks.members.iter().filter(move |task| task.member_of == Some(host) && !task.dismissed)
    }

    /// The task and its members: whose agents its stop, Done and dismissal are for.
    pub(super) fn call_ids(&self, id: TaskId) -> Vec<TaskId> {
        std::iter::once(id).chain(self.call(id).map(|task| task.id)).collect()
    }

    /// An agent of the task's call runs, or its own.
    pub(crate) fn call_runs(&self, id: TaskId) -> bool {
        self.call_ids(id).into_iter().any(|id| self.agent_runs(&Subject::Task(id)))
    }

    /// The agents of the task and its members stop, as its Stop, Done or dismissal says.
    pub(super) fn stop_call(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        for id in self.call_ids(id) {
            self.act(Action::TaskStop { id: Subject::Task(id) }, effects);
        }
    }

    /// Task `id`'s own agent waits on the user: a card, or its session's question in a terminal.
    fn agent_asks(&self, task: &Task) -> bool {
        let chat = self.chat(&Subject::Task(task.id)).map(|chat| &chat.transcript);
        let card = chat.is_some_and(|t| t.live && !t.cards.is_empty());
        card || task.session.as_ref().is_some_and(|link| self.waiting(&link.runner, &link.id).is_some())
    }

    /// A member of the task waits on the user.
    pub(super) fn call_asks(&self, id: TaskId) -> bool {
        self.call(id).any(|task| task.asks || self.agent_asks(task))
    }

    /// The state of a task as its call says: needs you while an agent of it asks, else running
    /// while one works. A member whose turn is over asks nothing: its answer is for the call.
    /// None: no member asks or works.
    pub(super) fn call_state(&self, host: &Task) -> Option<State> {
        let asks = self.call_asks(host.id);
        let works = self.call(host.id).any(|task| task.state == State::Running);
        let state = if asks || self.agent_asks(host) { State::NeedsYou } else { State::Running };
        (asks || works).then_some(state)
    }

    /// The tasks whose state the call gives now: not one the user put away, but by a snooze.
    pub(super) fn call_hosts(&self) -> Vec<TaskId> {
        let mut hosts: Vec<TaskId> = self.tasks.members.iter().filter_map(|task| task.member_of).collect();
        hosts.sort_unstable();
        hosts.dedup();
        hosts.retain(|id| self.tasks.live(*id).is_some_and(follows) && (!self.put_away(*id) || self.snoozed(*id)));
        hosts
    }

    /// After every step: each host as its call says; once no member asks or works, as its own agent does.
    pub(super) fn settle_calls(&mut self) {
        if self.tasks.members.is_empty() && self.called.is_empty() {
            return;
        }
        let hosts = self.call_hosts();
        self.called.retain(|id| hosts.contains(id));
        for id in hosts {
            let Some(host) = self.tasks.live(id) else { continue };
            let (was, said) = (host.state, self.call_state(host));
            let called = self.called.contains(&id);
            let own = || match self.task_turns(host) && !self.agent_asks(host) {
                true => State::Running,
                false => State::NeedsYou,
            };
            let Some(state) = said.or_else(|| called.then(own)) else { continue };
            match (said.is_some(), called) {
                (true, false) => self.called.push(id),
                (false, true) => self.called.retain(|other| *other != id),
                _ => {}
            }
            if state != was {
                self.tasks.set_state(id, state);
            }
        }
        // A state newer than the user's move takes its undo (`set_state`): the offer goes with it.
        let of_mark = self.undo_offer.is_some_and(|offer| offer.moved == Moved::MarkRemoved);
        if !of_mark && !self.tasks.can_undo() {
            self.undo_offer = None;
        }
    }

    /// Tasks read back: a host that ran may have run for members that do no more (`settle_calls`).
    pub(super) fn restore_calls(&mut self) {
        let ran = |id: &TaskId| self.tasks.live(*id).is_some_and(|task| task.state == State::Running);
        self.called = self.call_hosts().into_iter().filter(ran).collect();
    }
}
