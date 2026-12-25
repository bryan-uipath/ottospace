//! The user's answers in a row, for the mark each gets (`docs/ai/small-wins/plan.md`): how far into
//! the run it is, and once nothing needs them, that all is clear. Kept while the app runs; never
//! in a file.

use super::{Model, Subject, chat};

/// The last answer: its row in its conversation, and what its mark says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Win {
    pub subject: Subject,
    pub item: u64,
    /// The nth in this run: each brighter than the last.
    pub nth: usize,
    /// `5 of 7`: what the run cleared, of that and what still needs the user. `None`: it cleared
    /// nothing (its task asks more), or it is the only one.
    pub count: Option<(usize, usize)>,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wins {
    /// Answered in this step: whose card, its row, and how many needed the user before it.
    answered: Option<(Subject, u64, usize)>,
    nth: usize,
    cleared: usize,
    pub last: Option<Win>,
    /// How many times the user's answer left nothing that needs them.
    pub clears: u64,
}

impl Model {
    /// As `needs_you`, and the conversations of sessions no task has with a card: no list counts those.
    pub fn waiting_on_user(&self) -> usize {
        let asks = |chat: &&chat::Chat| chat.subject.task().is_none() && !chat.transcript.cards.is_empty();
        self.needs_you() + self.chats.iter().filter(asks).count()
    }

    /// The user answered `subject`'s card, folded to its last row; `before` it, so many waited.
    pub(super) fn answered(&mut self, subject: &Subject, before: usize) {
        let row = self.chat(subject).and_then(|chat| chat.transcript.items().last()).map(|item| item.id);
        if let Some(item) = row.filter(|_| self.by_user) {
            self.wins.answered = Some((subject.clone(), item, before));
        }
    }

    /// The task whose card the user answered in this step.
    pub(super) fn answered_task(&self) -> Option<crate::tasks::TaskId> {
        self.wins.answered.as_ref().and_then(|(subject, ..)| subject.task())
    }

    /// After every step, once each task's call is settled: what the answer cleared. Nothing waits on
    /// the user, however that came: the next answer starts a run.
    pub(super) fn settle_wins(&mut self) {
        let answered = self.wins.answered.take();
        if answered.is_none() && self.wins.nth == 0 {
            return;
        }
        let (left, at) = (self.waiting_on_user(), self.now);
        let wins = &mut self.wins;
        if let Some((subject, item, before)) = answered {
            let clears = left < before;
            wins.nth += 1;
            wins.cleared += usize::from(clears);
            wins.clears += u64::from(clears && left == 0);
            let of = wins.cleared + left;
            let count = (clears && of > 1).then_some((wins.cleared, of));
            wins.last = Some(Win { subject, item, nth: wins.nth, count, at });
        }
        if left == 0 {
            (wins.nth, wins.cleared) = (0, 0);
        }
    }
}
