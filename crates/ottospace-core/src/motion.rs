//! What the app's animations did lately: which, when each started, ended or was cut short. A bug
//! report keeps the seconds before its key (`bug::Facts::motion`). Fixed names and numbers only:
//! nothing here can hold a title, a path or text. The clock that writes it is the shell's (`motion.rs`).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::model::PaneId;

/// A bug report keeps this long before its key, and at most this many moments of it.
pub const RECENT_MS: u64 = 10_000;
pub const MAX_RECENT: usize = 60;
/// Moments kept: more than a report reads.
const KEPT: usize = 200;

/// Every animation on the shared clock. A new one is added here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anim {
    /// A place's first city growing out of its grid, and its first picture fading in instead.
    CityRise,
    CityFade,
    /// A new task's city easing into its pane; any other ease of a city's camera.
    CityGlide,
    CityCamera,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Its first frame.
    Start,
    /// Begun again while it played.
    Restart,
    End,
    /// Replaced, or what it moved went away, while it played.
    Cut,
    /// Not played, or not to its end: `Why`.
    GaveUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    ReduceMotion,
    /// A frame of it took too long, or could not be made.
    Slow,
    Failed,
    /// It waited too long to start.
    Late,
    /// What it would bring in shows already.
    Shown,
    /// Its pane went.
    Gone,
}

/// The word an enum of this module is written as (`city_rise`).
fn word(value: impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// One moment of an animation, `ago` ms before it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moment {
    pub ago: u64,
    pub anim: Anim,
    pub phase: Phase,
    pub pane: Option<PaneId>,
    pub why: Option<Why>,
    /// Restarts in a row, as one: how many, `ago` the last's.
    pub times: u32,
}

impl Moment {
    /// `-2.310s city_rise start pane 3`.
    pub fn line(&self) -> String {
        let pane = self.pane.map(|pane| format!(" pane {pane}")).unwrap_or_default();
        let why = self.why.map(|why| format!(" ({})", word(why))).unwrap_or_default();
        let times = if self.times > 1 { format!(" x{}", self.times) } else { String::new() };
        let (s, ms) = (self.ago / 1000, self.ago % 1000);
        format!("-{s}.{ms:03}s {} {}{times}{pane}{why}", word(self.anim), word(self.phase))
    }
}

/// The last moments, oldest first. Times are the caller's, in ms from any fixed start.
#[derive(Debug, Default)]
pub struct Log(VecDeque<(u64, Moment)>);

impl Log {
    pub fn note(&mut self, now: u64, anim: Anim, pane: Option<PaneId>, phase: Phase, why: Option<Why>) {
        // An animation restarted every frame is one moment, or it would push out all others.
        let last = self.0.iter_mut().rev().find(|(_, m)| (m.anim, m.pane) == (anim, pane));
        if let Some((at, last)) = last.filter(|(_, m)| phase == Phase::Restart && m.phase == phase) {
            (*at, last.times) = (now, last.times.saturating_add(1));
            return;
        }
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((now, Moment { ago: 0, anim, phase, pane, why, times: 1 }));
    }

    /// The `RECENT_MS` before `now`, oldest first: the newest `MAX_RECENT` of them.
    pub fn recent(&self, now: u64) -> Vec<Moment> {
        let aged = self.0.iter().map(|(at, m)| Moment { ago: now.saturating_sub(*at), ..*m });
        let mut recent: Vec<Moment> = aged.filter(|m| m.ago <= RECENT_MS).collect();
        // A restart's time moved on: by time again.
        recent.sort_by_key(|m| std::cmp::Reverse(m.ago));
        recent.split_off(recent.len().saturating_sub(MAX_RECENT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_reads_as_its_time_name_phase_pane_and_reason() {
        let mut log = Log::default();
        log.note(1_000, Anim::CityRise, Some(3), Phase::Start, None);
        log.note(1_250, Anim::CityRise, Some(3), Phase::GaveUp, Some(Why::Slow));
        let lines: Vec<String> = log.recent(3_310).iter().map(Moment::line).collect();
        assert_eq!(lines, ["-2.310s city_rise start pane 3", "-2.060s city_rise gave_up pane 3 (slow)"]);
    }

    #[test]
    fn restarts_in_a_row_are_one_moment_and_push_nothing_out() {
        let mut log = Log::default();
        log.note(0, Anim::CityRise, Some(1), Phase::Start, None);
        log.note(5, Anim::CityGlide, Some(1), Phase::Start, None);
        for n in 0..1_000 {
            log.note(10 + n, Anim::CityRise, Some(1), Phase::Restart, None);
            log.note(10 + n, Anim::CityRise, Some(2), Phase::Restart, None);
        }
        let lines: Vec<String> = log.recent(1_009).iter().map(Moment::line).collect();
        let restarts = ["-0.000s city_rise restart x1000 pane 1", "-0.000s city_rise restart x1000 pane 2"];
        assert_eq!(lines[..2], ["-1.009s city_rise start pane 1", "-1.004s city_glide start pane 1"]);
        assert_eq!(lines[2..], restarts);
    }

    #[test]
    fn only_the_last_seconds_are_read_and_no_more_than_the_most() {
        let mut log = Log::default();
        for n in 0..500 {
            log.note(n * 100, Anim::CityCamera, None, Phase::Start, None);
        }
        let now = 499 * 100;
        let recent = log.recent(now);
        assert_eq!((recent.len(), recent.last().map(|m| m.ago)), (MAX_RECENT, Some(0)));
        assert_eq!(log.recent(now + RECENT_MS).len(), 1, "one just inside");
        assert!(log.recent(now + RECENT_MS + 1).is_empty());
    }
}
