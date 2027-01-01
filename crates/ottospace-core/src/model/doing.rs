//! What a task's agent does, decided once: the status bar, the Curtain and the limit (`room`) count by it, so they
//! never disagree.

use super::Model;
use crate::talk::Subject;
use crate::tasks::{Group, State, Task, TaskId};

/// A task counted nowhere (captured, on hold, snoozed, asleep, in review, done) has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// Its agent works: on this Mac it holds a place of `max_running_tasks`.
    Working,
    /// It goes on by itself, its agent at rest: a background command runs (a build, a CI watch). Holds no place.
    Background,
    /// It waits for room (`room_line`).
    Queued,
    NeedsYou,
}

impl Model {
    pub fn doing(&self, task: &Task) -> Option<Doing> {
        if self.waits_for_place(task) {
            return Some(Doing::Queued);
        }
        match task.group() {
            Some(Group::Running) if self.runs_commands(task.id) => Some(Doing::Background),
            // Its pull request in review: no agent of it works.
            Some(Group::Running) if task.shown() == State::Review && !self.agent_works(task.id) => None,
            Some(Group::Running) => Some(Doing::Working),
            Some(Group::NeedsYou) if !self.snoozed(task.id) => Some(Doing::NeedsYou),
            // Put off in a turn: it works on, and holds its place till the turn ends.
            _ if task.undone() && self.in_turn(task.id) && self.agent_works(task.id) => Some(Doing::Working),
            _ => None,
        }
    }

    fn runs_commands(&self, id: TaskId) -> bool {
        self.chat(&Subject::Task(id)).is_some_and(|chat| chat.transcript.waits_on_commands())
    }

    fn in_turn(&self, id: TaskId) -> bool {
        self.chat(&Subject::Task(id)).is_some_and(|chat| chat.transcript.turn.is_some())
    }

    /// Something goes on by itself: the Mac is kept awake for it. A reply in line needs no word here: what holds its
    /// place works.
    pub(crate) fn at_work(&self) -> bool {
        let agents = self.agents();
        agents.working + agents.background > 0
    }
}
