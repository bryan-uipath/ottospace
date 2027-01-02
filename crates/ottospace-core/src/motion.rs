//! What the app's animations did lately: which, when each started, ended or was cut short. A bug
//! report keeps the seconds before its key (`bug::Facts::motion`). Fixed names and numbers only:
//! nothing here can hold a title, a path or text. The clock that writes it is the shell's (`motion.rs`).

use std::collections::VecDeque;

use serde::Serialize;

use crate::model::PaneId;

/// A bug report keeps this long before its key, and at most this many moments of it.
pub(crate) const RECENT_MS: u64 = 10_000;
pub(crate) const MAX_RECENT: usize = 60;
/// Moments kept: more than a report reads.
const KEPT: usize = 200;
/// Restarts this close to the first are one moment.
const TOGETHER_MS: u64 = 1_000;

/// Every animation on the shared clock. A new one is added here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Anim {
    /// A place's first city growing out of its grid; its first picture (that grid's, else its
    /// city's) fading in.
    CityRise,
    CityFade,
    /// A new task's city easing into its pane; any other ease of a city's camera.
    CityGlide,
    CityCamera,
    /// What is open from the left rail, and the drawer, sliding out of its rail or back.
    LeftSlide,
    DrawerSlide,
    /// The drawer pulled out wider, or back.
    DrawerWidth,
    /// The side rail on another display, out from its edge or back.
    SideRail,
    /// The rail's city, from beside the files into the map over them, or back; a file's diff there
    /// waited for, and coming on.
    RailMap,
    RailWait,
    RailDiff,
    /// A picked function's arcs growing over the city there.
    RailArcs,
    /// Round each window of a layout just saved.
    Surge,
    /// Where an app's windows would go, coming on over their display.
    Projector,
    /// Zoom-out, both ways.
    Zoom,
    /// Done's ✓ and confetti.
    Done,
    /// The notices' toast, in and out.
    Toast,
    /// The new-task box leaving: into the drawer, into its task's pane, or faded where it was.
    BoxGrow,
    BoxFill,
    BoxFade,
    /// The status bar's sweep and "all clear".
    AllClear,
    /// The edge between panes, one of them opened or closed.
    PaneSlide,
    /// The building of an agent just answered from a city.
    CityGlow,
    /// Made-up work going through a factory's city.
    FactoryDemo,
    /// Work packets on their way between a factory's stations.
    FactoryRide,
    /// One entry of a factory's log, played again.
    FactoryReplay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Its first frame.
    Start,
    /// Begun again while it played.
    Restart,
    /// Sent back the way it came while it played: it goes on from where it was.
    Turn,
    End,
    /// Replaced, or what it moved went away, while it played.
    Cut,
    /// Not played, or not to its end: `Why`.
    GaveUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
    /// Pinned beside the panes: it comes and goes at once.
    Docked,
    /// Its pane went.
    Gone,
}

/// The word an enum is written as in the state (`city_rise`).
pub(crate) fn word(value: impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// One moment of an animation, `ago` ms before it was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Moment {
    pub ago: u64,
    pub anim: Anim,
    pub phase: Phase,
    pub pane: Option<PaneId>,
    pub why: Option<Why>,
    /// Restarts in a row within a second, as one: how many, `ago` the first's.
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
        // An animation restarted every frame is one moment a second, or it would push out all others.
        let last = self.0.iter_mut().rev().find(|(_, m)| (m.anim, m.pane) == (anim, pane));
        let together = |at: u64| now.saturating_sub(at) < TOGETHER_MS;
        if let Some((_, last)) = last.filter(|(at, m)| phase == Phase::Restart && m.phase == phase && together(*at)) {
            last.times = last.times.saturating_add(1);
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
        for n in 0..2_000 {
            log.note(10 + n, Anim::CityRise, Some(1), Phase::Restart, None);
            log.note(10 + n, Anim::CityRise, Some(2), Phase::Restart, None);
        }
        let lines: Vec<String> = log.recent(2_010).iter().map(Moment::line).collect();
        assert_eq!(lines[..2], ["-2.010s city_rise start pane 1", "-2.005s city_glide start pane 1"]);
        let (first, second) = ("-2.000s city_rise restart x1000 pane", "-1.000s city_rise restart x1000 pane");
        assert_eq!(
            lines[2..],
            [format!("{first} 1"), format!("{first} 2"), format!("{second} 1"), format!("{second} 2")]
        );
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
