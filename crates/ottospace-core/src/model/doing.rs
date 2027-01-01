//! What a task's agent does, decided once: the status bar, the Curtain and the limit (`room`) count by it, so they
//! never disagree.

use super::Model;
use crate::talk::Subject;
use crate::tasks::{Group, State, Task};

/// A task counted nowhere (captured, on hold, snoozed, asleep, done) has none.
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
        match task.group()? {
            Group::Running if self.at_rest(task) => Some(Doing::Background),
            Group::Running => Some(Doing::Working),
            Group::NeedsYou if !self.snoozed(task.id) => Some(Doing::NeedsYou),
            _ => None,
        }
    }

    /// Its pull request in review, or only a command of its agent's runs.
    fn at_rest(&self, task: &Task) -> bool {
        let chat = self.chat(&Subject::Task(task.id));
        task.shown() == State::Review || chat.is_some_and(|chat| chat.transcript.waits_on_commands())
    }
}
