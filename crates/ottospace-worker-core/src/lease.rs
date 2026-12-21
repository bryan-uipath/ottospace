//! A job's lease (`plan.md` §1, "Leases"): `Renew` keeps it. With none for the policy's
//! `offline_limit`, the job is interrupted, then `GRACE` later killed. A waiting approval is never
//! answered by time: the lease ends the job instead.

/// From the interrupt to the kill.
pub const GRACE: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    renewed: u64,
    interrupted: Option<u64>,
    killed: bool,
}

/// What the lease says to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Interrupt,
    /// End the job's whole tree.
    Kill,
}

impl Lease {
    pub fn new(now: u64) -> Self {
        Self { renewed: now, interrupted: None, killed: false }
    }

    /// The main renewed it: an interrupted job goes on, unless it was killed or its kill is due.
    pub fn renew(&mut self, now: u64) {
        let overdue = self.interrupted.is_some_and(|at| now >= at.saturating_add(GRACE));
        if !self.killed && !overdue {
            self.renewed = self.renewed.max(now);
            self.interrupted = None;
        }
    }

    /// Each at most once: the interrupt at `limit` past the last renewal, the kill `GRACE` after.
    pub fn due(&mut self, now: u64, limit: u64) -> Option<Due> {
        match self.interrupted {
            _ if self.killed => None,
            None if now >= self.renewed.saturating_add(limit) => {
                self.interrupted = Some(now);
                Some(Due::Interrupt)
            }
            Some(at) if now >= at.saturating_add(GRACE) => {
                self.killed = true;
                Some(Due::Kill)
            }
            _ => None,
        }
    }

    /// Milliseconds until the interrupt: the worker's row shows it. None left once interrupted.
    pub fn left(&self, now: u64, limit: u64) -> u64 {
        match self.interrupted {
            Some(_) => 0,
            None => self.renewed.saturating_add(limit).saturating_sub(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::{Rng, seeds};

    #[test]
    fn offline_past_the_limit_interrupts_then_kills() {
        let mut lease = Lease::new(0);
        assert_eq!(lease.due(999, 1000), None);
        assert_eq!(lease.left(400, 1000), 600);
        assert_eq!(lease.due(1000, 1000), Some(Due::Interrupt));
        assert_eq!(lease.left(2000, 3_600_000), 0, "interrupted: a longer limit since gives no time back");
        assert_eq!(lease.due(1000 + GRACE - 1, 1000), None);
        assert_eq!(lease.due(1000 + GRACE, 1000), Some(Due::Kill));
        assert_eq!(lease.due(u64::MAX, 1000), None);
    }

    #[test]
    fn a_renewal_keeps_it_and_saves_an_interrupted_job() {
        let mut lease = Lease::new(0);
        lease.renew(900);
        assert_eq!(lease.due(1000, 1000), None);
        assert_eq!(lease.due(1900, 1000), Some(Due::Interrupt));
        lease.renew(1950);
        assert_eq!(lease.due(1900 + GRACE, 1000), Some(Due::Interrupt), "a new period");
    }

    #[test]
    fn a_renewal_after_the_kill_was_due_saves_nothing() {
        let mut lease = Lease::new(0);
        assert_eq!(lease.due(1_000, 1_000), Some(Due::Interrupt));
        lease.renew(1_000 + GRACE + 1);
        assert_eq!(lease.due(1_000 + GRACE + 1, 1_000), Some(Due::Kill));
    }

    #[test]
    fn a_killed_job_stays_killed() {
        let mut lease = Lease::new(0);
        lease.due(10, 10);
        lease.due(10 + GRACE, 10);
        lease.renew(20 + GRACE);
        assert_eq!(lease.due(u64::MAX, 10), None);
    }

    /// Random renewals and ticks: nothing is due before the limit since the last renewal, a kill
    /// only `GRACE` after an interrupt with no renewal between, and at most one kill.
    #[test]
    fn random_renewals_never_end_a_job_early() {
        for seed in seeds(300) {
            let mut r = Rng::new(seed);
            let limit = 1 + r.below(5_000);
            let (mut lease, mut now, mut renewed, mut interrupted, mut kills) = (Lease::new(0), 0, 0, None, 0);
            for step in 0..300 {
                now += r.below(3_000);
                if r.below(4) == 0 {
                    lease.renew(now);
                    if kills == 0 && interrupted.is_none_or(|at| now < at + GRACE) {
                        renewed = now;
                        interrupted = None;
                    }
                    continue;
                }
                match lease.due(now, limit) {
                    Some(Due::Interrupt) => {
                        assert!(now >= renewed + limit, "seed {seed} step {step}");
                        interrupted = Some(now);
                    }
                    Some(Due::Kill) => {
                        let at = interrupted.expect("killed with no interrupt");
                        assert!(now >= at + GRACE, "seed {seed} step {step}");
                        kills += 1;
                    }
                    None => {}
                }
                assert!(kills <= 1, "seed {seed} step {step}");
            }
        }
    }
}
