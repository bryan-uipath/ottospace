//! The user's answers in a row, for the mark each gets (`docs/ai/small-wins/plan.md`): how far into
//! the run it is, and once nothing needs them, that all is clear. Kept while the app runs; never
//! in a file.

use super::{Model, Subject};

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
    nth: usize,
    cleared: usize,
    pub last: Option<Win>,
    /// How many times the user's answer left nothing that needs them.
    pub clears: u64,
}

impl Model {
    /// The user answered `subject`'s card, folded to its last row; `before` it, so many needed them.
    pub(super) fn answered(&mut self, subject: &Subject, before: usize) {
        if !self.by_user {
            return;
        }
        let left = self.needs_you();
        let Some(item) = self.chat(subject).and_then(|chat| chat.transcript.items().last()).map(|item| item.id) else {
            return;
        };
        let wins = &mut self.wins;
        wins.nth += 1;
        let clears = left < before;
        wins.cleared += usize::from(clears);
        let (of, at) = (wins.cleared + left, self.now);
        let count = (clears && of > 1).then_some((wins.cleared, of));
        wins.last = Some(Win { subject: subject.clone(), item, nth: wins.nth, count, at });
        if clears && left == 0 {
            wins.clears += 1;
            (wins.nth, wins.cleared) = (0, 0);
        }
    }

    /// Nothing needs the user, however that came: the next answer starts a run.
    pub(super) fn settle_wins(&mut self) {
        if self.wins.nth > 0 && self.needs_you() == 0 {
            (self.wins.nth, self.wins.cleared) = (0, 0);
        }
    }
}
