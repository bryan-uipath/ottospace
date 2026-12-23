//! Pending approvals (`plan.md` §1): each bound to its main, job, the request's digest, the
//! policy revision it was raised under, and who answers. An answer that no longer matches is
//! refused; each passes once. They live outside the event ring and are resent after every
//! reconnect. Never answered by time.

use std::collections::BTreeMap;

use ottospace_link::msg::{JobId, Ticket};

use crate::Origin;
use ottospace_link::Key;

/// Who answers it: `Policy::decide`'s `AskLocal` or `AskMain`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Local,
    Main,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub main: Key,
    pub job: JobId,
    pub digest: Key,
    pub policy_rev: u64,
    pub who: Who,
    /// An app tool's: void while the screen is locked (app control paused).
    pub app: bool,
}

/// What an answer names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<'a> {
    pub ticket: Ticket,
    pub job: &'a JobId,
    pub digest: &'a Key,
    pub policy_rev: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Never raised, already answered, or withdrawn.
    Unknown,
    /// Another main's, or a local question answered by a main (or the reverse).
    NotYours,
    /// The job, digest or policy revision no longer matches.
    Stale,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approvals {
    next: u64,
    pending: BTreeMap<Ticket, Pending>,
}

impl Approvals {
    pub fn raise(&mut self, pending: Pending) -> Ticket {
        self.next += 1;
        let ticket = Ticket(self.next);
        self.pending.insert(ticket, pending);
        ticket
    }

    pub fn get(&self, ticket: Ticket) -> Option<&Pending> {
        self.pending.get(&ticket)
    }

    /// `rev`: the policy's now. Passed, the approval is gone and returned.
    pub fn answer(&mut self, origin: Origin, answer: &Answer, rev: u64) -> Result<Pending, Refused> {
        let p = self.pending.get(&answer.ticket).ok_or(Refused::Unknown)?;
        let yours = match (origin, p.who) {
            (Origin::Local, Who::Local) => true,
            (Origin::Main(key), Who::Main) => key == p.main,
            _ => false,
        };
        if !yours {
            return Err(Refused::NotYours);
        }
        if *answer.job != p.job
            || *answer.digest != p.digest
            || answer.policy_rev != p.policy_rev
            || p.policy_rev != rev
        {
            return Err(Refused::Stale);
        }
        Ok(self.pending.remove(&answer.ticket).expect("found above"))
    }

    /// The runner withdrew it.
    pub fn close(&mut self, ticket: Ticket) -> Option<Pending> {
        self.pending.remove(&ticket)
    }

    /// Raised under an older revision: answers to them are refused `Stale`, so the worker closes them.
    pub fn stale(&self, rev: u64) -> Vec<Ticket> {
        self.pending.iter().filter(|(_, p)| p.policy_rev != rev).map(|(t, _)| *t).collect()
    }

    /// The policy only gained folders (`Policy::only_adds`): what waits was asked under no less, and stands.
    pub fn rebase(&mut self, rev: u64) {
        self.pending.values_mut().for_each(|p| p.policy_rev = rev);
    }

    /// The job ended: its approvals are void.
    pub fn end_job(&mut self, main: &Key, job: &JobId) -> Vec<Ticket> {
        self.void(|p| p.main == *main && p.job == *job)
    }

    /// The screen locked: every app tool's approval is void (app control paused), answered or not.
    pub fn lock(&mut self) -> Vec<Ticket> {
        self.void(|p| p.app)
    }

    /// Whether an answer may go through now: never an app tool's while locked.
    pub fn open(&self, ticket: Ticket, locked: bool) -> bool {
        self.pending.get(&ticket).is_some_and(|p| !(p.app && locked))
    }

    /// The main was removed: its approvals are void.
    pub fn forget(&mut self, main: &Key) -> Vec<Ticket> {
        self.void(|p| p.main == *main)
    }

    fn void(&mut self, which: impl Fn(&Pending) -> bool) -> Vec<Ticket> {
        let gone: Vec<Ticket> = self.pending.iter().filter(|(_, p)| which(p)).map(|(t, _)| *t).collect();
        gone.iter().for_each(|t| drop(self.pending.remove(t)));
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::{Rng, seeds};

    const A: Key = [1; 32];
    const B: Key = [2; 32];

    fn pending(main: Key, job: &str, who: Who) -> Pending {
        Pending { main, job: JobId(job.into()), digest: [9; 32], policy_rev: 1, who, app: false }
    }

    fn answer<'a>(ticket: Ticket, job: &'a JobId, digest: &'a Key) -> Answer<'a> {
        Answer { ticket, job, digest, policy_rev: 1 }
    }

    /// Locked: an app tool's approval is void and cannot be answered; a file tool's stays.
    #[test]
    fn a_lock_voids_app_approvals() {
        let mut a = Approvals::default();
        let app = a.raise(Pending { app: true, ..pending(A, "j", Who::Main) });
        let file = a.raise(pending(A, "j", Who::Main));
        assert!(a.open(app, false) && !a.open(app, true), "an app answer waits for the unlock");
        assert!(a.open(file, true));
        assert_eq!(a.lock(), vec![app]);
        assert!(a.get(app).is_none() && a.get(file).is_some());
    }

    #[test]
    fn an_answer_passes_once_for_its_own_request() {
        let mut a = Approvals::default();
        let t = a.raise(pending(A, "j", Who::Main));
        let job = JobId("j".into());
        assert!(a.answer(Origin::Main(A), &answer(t, &job, &[9; 32]), 1).is_ok());
        assert_eq!(a.answer(Origin::Main(A), &answer(t, &job, &[9; 32]), 1), Err(Refused::Unknown));
    }

    #[test]
    fn a_stale_or_foreign_answer_is_refused() {
        let mut a = Approvals::default();
        let t = a.raise(pending(A, "j", Who::Main));
        let (job, other) = (JobId("j".into()), JobId("k".into()));
        let main = Origin::Main(A);
        assert_eq!(a.answer(Origin::Main(B), &answer(t, &job, &[9; 32]), 1), Err(Refused::NotYours));
        assert_eq!(a.answer(Origin::Local, &answer(t, &job, &[9; 32]), 1), Err(Refused::NotYours));
        assert_eq!(a.answer(main, &answer(t, &other, &[9; 32]), 1), Err(Refused::Stale));
        assert_eq!(a.answer(main, &answer(t, &job, &[8; 32]), 1), Err(Refused::Stale));
        assert_eq!(a.answer(main, &answer(t, &job, &[9; 32]), 2), Err(Refused::Stale), "the policy changed");
        assert!(a.get(t).is_some(), "still waiting: never answered by time");
    }

    #[test]
    fn what_waits_stands_once_folders_are_only_added() {
        let mut a = Approvals::default();
        let t = a.raise(pending(A, "j", Who::Main));
        let job = JobId("j".into());
        a.rebase(2);
        assert!(a.stale(2).is_empty());
        let now = Answer { policy_rev: 2, ..answer(t, &job, &[9; 32]) };
        assert!(a.answer(Origin::Main(A), &now, 2).is_ok());
    }

    #[test]
    fn a_local_question_is_the_local_users() {
        let mut a = Approvals::default();
        let t = a.raise(pending(A, "j", Who::Local));
        let job = JobId("j".into());
        assert_eq!(a.answer(Origin::Main(A), &answer(t, &job, &[9; 32]), 1), Err(Refused::NotYours));
        assert!(a.answer(Origin::Local, &answer(t, &job, &[9; 32]), 1).is_ok());
    }

    #[test]
    fn a_policy_change_stales_and_removal_voids() {
        let mut a = Approvals::default();
        let t1 = a.raise(pending(A, "j", Who::Main));
        let t2 = a.raise(pending(B, "k", Who::Main));
        assert_eq!(a.stale(1), vec![]);
        assert_eq!(a.stale(2), vec![t1, t2]);
        assert_eq!(a.forget(&B), vec![t2]);
        assert_eq!(a.end_job(&A, &JobId("j".into())), vec![t1]);
        assert_eq!(a.get(t1), None);
    }

    /// Random raises and answers from random origins: an answer passes only once, only from
    /// whoever the approval names, under the revision it was raised under.
    #[test]
    fn random_answers_pass_only_when_bound() {
        for seed in seeds(300) {
            let mut r = Rng::new(seed);
            let mut a = Approvals::default();
            let mut answered = Vec::new();
            let mut rev = 1;
            for step in 0..200 {
                let main = [r.below(2) as u8 + 1; 32];
                let job = JobId(["a", "b"][r.below(2) as usize].into());
                match r.below(4) {
                    0 => {
                        let who = if r.coin() { Who::Local } else { Who::Main };
                        a.raise(Pending {
                            main,
                            job,
                            digest: [r.below(2) as u8; 32],
                            policy_rev: rev,
                            who,
                            app: false,
                        });
                    }
                    1 => rev += u64::from(r.coin()),
                    _ => {
                        let ticket = Ticket(1 + r.below(a.next.max(1)));
                        let before = a.get(ticket).cloned();
                        let origin = if r.coin() { Origin::Local } else { Origin::Main(main) };
                        let digest = [r.below(2) as u8; 32];
                        let ans =
                            Answer { ticket, job: &job, digest: &digest, policy_rev: rev - r.below(2).min(rev - 1) };
                        if let Ok(p) = a.answer(origin, &ans, rev) {
                            assert!(!answered.contains(&ticket), "seed {seed} step {step}: twice");
                            answered.push(ticket);
                            assert_eq!(Some(&p), before.as_ref());
                            assert!(p.job == job && p.digest == digest && p.policy_rev == rev);
                            match origin {
                                Origin::Local => assert_eq!(p.who, Who::Local),
                                Origin::Main(k) => assert!(p.who == Who::Main && p.main == k),
                            }
                        } else {
                            assert_eq!(a.get(ticket), before.as_ref(), "seed {seed} step {step}");
                        }
                    }
                }
            }
        }
    }
}
