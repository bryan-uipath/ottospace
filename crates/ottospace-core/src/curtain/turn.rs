//! A city's turn on the Curtain: it comes out of the dark, its repository's name typed and then its agents
//! counted; with others at work, after `TURN_MS` the name is taken back and it goes dark for the next.
//! The decisions are here; the shell draws them.

use super::{Curtain, face};
use crate::seal::part;

/// Its city turns this many degrees a second (`Model::curtain_spins`).
pub const SPIN: f32 = 1.1;
/// How long a turn is, its leaving too.
pub(crate) const TURN_MS: u64 = 18_000;
/// It leaves over this long: its name taken back, then dark.
pub(crate) const OUT_MS: u64 = 1_500;
const DARK_MS: f32 = 900.;
/// The name's typing: from when, a letter each this long, and the longest it may take.
const TYPE_AT: f32 = 500.;
const KEY_MS: f32 = 55.;
const TYPE_MS: f32 = 1_600.;
const COUNTS_MS: f32 = 400.;
/// All of it on by then.
const IN_MS: u64 = (TYPE_AT + TYPE_MS + COUNTS_MS) as u64;

/// Since when a city shows, and when it is gone, once it has to go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub since: u64,
    pub ends: Option<u64>,
}

/// A turn at a moment: how dark its city is, how many letters of its name are typed, and how much
/// its agents' counts show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: f32,
    pub typed: usize,
    pub counts: f32,
}

impl Turn {
    /// When it starts to leave.
    fn leaves(&self) -> Option<u64> {
        self.ends.map(|ends| ends.saturating_sub(OUT_MS))
    }

    fn leaving(&self, now: u64) -> bool {
        self.leaves().is_some_and(|at| now >= at)
    }

    /// How it looks `now`, its name `letters` long. Under Reduce Motion all of it, at once.
    pub fn look(&self, now: u64, letters: usize, still: bool) -> Look {
        if still {
            return Look { dark: 0., typed: letters, counts: 1. };
        }
        // It leaves only once it is all in (`PICK_MS` at the soonest).
        if let Some(at) = self.leaves().filter(|at| now >= *at) {
            let (t, out) = ((now - at) as f32, OUT_MS as f32);
            let left = 1. - part(t, 0., out - DARK_MS);
            let typed = (left * letters as f32).ceil() as usize;
            return Look { dark: part(t, out - DARK_MS, out), typed, counts: left };
        }
        let t = now.saturating_sub(self.since) as f32;
        let typed_by = TYPE_AT + (letters as f32 * KEY_MS).clamp(1., TYPE_MS);
        Look {
            dark: 1. - part(t, 0., DARK_MS),
            typed: (part(t, TYPE_AT, typed_by) * letters as f32) as usize,
            counts: part(t, typed_by, typed_by + COUNTS_MS),
        }
    }

    /// Its next frame: each `face::FRAME_MS` while it comes or goes, else when it starts to go.
    pub(super) fn wake(&self, now: u64) -> Option<u64> {
        let moves = now < self.since.saturating_add(IN_MS) || self.leaving(now);
        if moves { Some(now.saturating_add(face::FRAME_MS)) } else { self.leaves() }
    }
}

impl Curtain {
    /// Its city's place in the turns looked at `now`: `active`, whether an agent works or waits there;
    /// `others`, whether one does elsewhere. True once it is gone: the next one's turn.
    pub(super) fn turn_over(&mut self, now: u64, active: bool, others: bool) -> bool {
        let turn = &mut self.turn;
        if turn.ends.is_some_and(|ends| now >= ends) {
            return true;
        }
        if !turn.leaving(now) {
            turn.ends = match (active, others) {
                (true, false) => None,
                (true, true) => Some(turn.since.saturating_add(TURN_MS).max(now.saturating_add(OUT_MS))),
                (false, _) => Some(now.saturating_add(OUT_MS)),
            };
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_comes_out_of_the_dark_its_name_typed_then_its_agents_counted() {
        let turn = Turn { since: 1_000, ends: None };
        let at = |t: u64| turn.look(1_000 + t, 10, false);
        assert_eq!(at(0), Look { dark: 1., typed: 0, counts: 0. });
        assert_eq!((at(450).dark, at(450).typed), (0.5, 0));
        assert_eq!((at(780).typed, at(780).counts), (5, 0.));
        assert_eq!(at(IN_MS), Look { dark: 0., typed: 10, counts: 1. });
        assert_eq!(turn.look(1_000 + IN_MS, 400, false).typed, 400, "a long name in no longer");
        assert_eq!(turn.look(1_000, 10, true), Look { dark: 0., typed: 10, counts: 1. }, "Reduce Motion");
        assert_eq!((turn.wake(1_000), turn.wake(1_000 + IN_MS)), (Some(1_000 + face::FRAME_MS), None));
    }

    #[test]
    fn it_leaves_with_its_name_taken_back_then_dark() {
        let turn = Turn { since: 0, ends: Some(20_000) };
        let at = |t: u64| turn.look(20_000 - OUT_MS + t, 10, false);
        assert_eq!(at(0), Look { dark: 0., typed: 10, counts: 1. });
        assert_eq!((at(300).dark, at(300).typed, at(300).counts), (0., 5, 0.5));
        assert_eq!(at(600), Look { dark: 0., typed: 0, counts: 0. });
        assert_eq!(at(OUT_MS), Look { dark: 1., typed: 0, counts: 0. });
        assert_eq!(turn.wake(10_000), Some(20_000 - OUT_MS), "still until then");
        assert_eq!(turn.wake(19_000), Some(19_000 + face::FRAME_MS));
    }
}
