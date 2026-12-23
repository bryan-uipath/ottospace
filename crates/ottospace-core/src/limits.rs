//! The plan's usage limits of a conversation's account (`usage_limits` flag), for the status bar:
//! how full each window (5 hours, a week) is. A reading is its agent process's own: two tasks may
//! run on two accounts. Design: `docs/ai/usage-limits/plan.md`.

use crate::activity::Level;
use crate::features::Feature;
use crate::model::Model;
use crate::talk::Subject;
use crate::transcript::View;
use crate::workers::{Link, Worker};

/// A shown conversation's limits are read this often.
pub const EVERY_MS: u64 = 2 * 60_000;
/// One back on show is read again, unless it was this lately (tabs gone through).
pub const AGAIN_MS: u64 = 15_000;
/// A reading older than this is drawn dimmed.
pub const STALE_MS: u64 = 10 * 60_000;
/// The most windows kept of an account: a worker may name any.
pub const MAX_WINDOWS: usize = 4;
/// Only ottospace's own clock asks an agent for its limits.
pub const CLOCKS: &str = "only ottospace reads an agent's limits";

/// One window of the plan, e.g. 5 hours (`mins` 300), 38% used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub mins: u64,
    /// Percent used, 0 to 100.
    pub used: u8,
    /// When it starts again (ms since 1970), if said.
    pub resets: Option<u64>,
}

impl Window {
    /// `used` in percent, as a runner says it: rounded, held in 0 to 100. None: not a number, or
    /// longer than a year.
    pub fn new(mins: u64, used: f64, resets: Option<u64>) -> Option<Self> {
        ((1..=527_040).contains(&mins) && used.is_finite()).then(|| Self {
            mins,
            used: used.round().clamp(0., 100.) as u8,
            resets,
        })
    }
}

/// What a conversation's agent process said of its account's limits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limits {
    /// Shortest first, each with when it was last read (ms since 1970).
    windows: Vec<(Window, u64)>,
    /// When it was last asked for.
    asked: Option<u64>,
    /// Asked, it could not say (a token's account): not asked again. A turn may still say.
    untold: bool,
}

impl Limits {
    /// A reading: each window said replaces its last one; `whole`, all of them. A whole one of
    /// none: it cannot say.
    pub fn read(&mut self, windows: Vec<Window>, whole: bool, now: u64) {
        if windows.is_empty() {
            self.untold |= whole;
            return;
        }
        self.windows.retain(|_| !whole);
        for window in windows {
            self.windows.retain(|(w, _)| w.mins != window.mins);
            self.windows.push((window, now));
            // The oldest reading goes, as each comes: a long list costs no more than its length.
            if self.windows.len() > MAX_WINDOWS
                && let Some(oldest) = (0..self.windows.len()).min_by_key(|n| self.windows[*n].1)
            {
                self.windows.remove(oldest);
            }
        }
        self.windows.sort_by_key(|(w, _)| w.mins);
    }

    /// Its worker's link is new: asked again, even one that could not say, as the worker says a turn's
    /// readings only once asked on this link.
    pub fn relinked(&mut self) {
        (self.asked, self.untold) = (None, false);
    }

    fn wanted(&self, now: u64, every: u64) -> bool {
        !self.untold && self.asked.is_none_or(|at| now.saturating_sub(at) >= every)
    }
}

/// A window as the bar draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// `5h`, `wk`.
    pub name: String,
    /// None: not read yet, or it started again since.
    pub used: Option<u8>,
    /// The share of its time gone, 0 to 1: the tick. Used beyond it runs out before the reset.
    pub passed: Option<f32>,
    pub resets: Option<u64>,
}

impl Bar {
    fn empty(mins: u64) -> Self {
        Self { name: name(mins), used: None, passed: None, resets: None }
    }

    fn of(window: &Window, now: u64) -> Self {
        // Started again since the reading: how full it is now is not known.
        if window.resets.is_some_and(|at| at <= now) {
            return Self::empty(window.mins);
        }
        let long = (window.mins * 60_000) as f32;
        let passed = window.resets.map(|at| (1. - (at - now) as f32 / long).clamp(0., 1.));
        Self { name: name(window.mins), used: Some(window.used), passed, resets: window.resets }
    }

    /// As the Mac's load: amber from 85%, red from 95%.
    pub fn level(&self) -> Level {
        self.used.map_or(Level::Calm, crate::status_bar::load)
    }

    /// `38%`, `–` when not known.
    pub fn figure(&self) -> String {
        self.used.map_or("–".into(), |used| format!("{used}%"))
    }

    /// Used faster than its time goes.
    pub fn ahead(&self) -> bool {
        self.used.zip(self.passed).is_some_and(|(used, passed)| f32::from(used) > passed * 100.)
    }
}

/// `5h`, `wk`, `3d`, `90m`.
fn name(mins: u64) -> String {
    match mins {
        10_080 => "wk".into(),
        m if m % 1_440 == 0 => format!("{}d", m / 1_440),
        m if m % 60 == 0 => format!("{}h", m / 60),
        m => format!("{m}m"),
    }
}

/// The shown conversation's limits, for the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// `Claude Code`, `Codex`.
    pub runner: &'static str,
    /// The worker its agent runs on, by name.
    pub machine: Option<String>,
    /// That worker is too old to say.
    pub older: bool,
    pub bars: Vec<Bar>,
    /// When its oldest window was read.
    pub at: Option<u64>,
    pub stale: bool,
}

impl Shown {
    /// The fuller window alone, for a narrow bar; of none known, the first.
    pub fn fuller(&self) -> Option<&Bar> {
        self.bars.iter().rev().max_by_key(|bar| bar.used)
    }
}

impl Model {
    /// The conversation the bar's limits are of: the focused pane's, else the one shown open. It is
    /// drawn natively: one in a terminal says none (yet).
    fn limits_subject(&self) -> Option<&Subject> {
        let focused = self.status_pane().and_then(|pane| match &pane.kind {
            crate::model::Kind::Conversation { subject } => Some(subject),
            _ => None,
        });
        // Behind another tab of its pane, it is not on show.
        let front = |s: &Subject| self.talk_pane(s).is_none_or(|pane| self.shown_panes().contains(&pane));
        let open = || self.talk.as_ref().filter(|talk| talk.open).map(|talk| &talk.task).filter(|s| front(s));
        let subject = focused.or_else(open)?;
        let live = self.chat(subject).is_some_and(|chat| chat.transcript.live && !chat.transcript.watched);
        let native = live && self.talk_view(subject) == View::Native;
        (self.features.on(Feature::UsageLimits) && native).then_some(subject)
    }

    /// The worker `subject`'s agent runs on.
    fn limits_worker(&self, subject: &Subject) -> Option<&Worker> {
        let machine = self.tasks.get(subject.task().filter(|_| self.on_worker(subject))?)?.machine?;
        self.workers.iter().find(|w| w.id == machine)
    }

    /// The limits the status bar shows at `now`. Before the first reading: both windows, empty.
    pub fn limits_shown(&self, now: u64) -> Option<Shown> {
        let subject = self.limits_subject()?;
        let limits = &self.chat(subject)?.transcript.limits;
        let bars = match limits.windows.is_empty() {
            true => vec![Bar::empty(300), Bar::empty(10_080)],
            false => limits.windows.iter().map(|(w, _)| Bar::of(w, now)).collect(),
        };
        let at = limits.windows.iter().map(|(_, at)| *at).min();
        let stale = at.is_some_and(|at| now.saturating_sub(at) >= STALE_MS);
        let worker = self.limits_worker(subject);
        let machine = worker.map(|w| w.name.clone());
        let older = worker.is_some_and(|w| w.link == Link::Up && !w.limits);
        Some(Shown { runner: self.runner_of(subject)?.spec().display, machine, older, bars, at, stale })
    }

    /// The shown conversation, if its agent can be asked: a worker's with its link up, not too old.
    fn limits_asked_of(&self) -> Option<&Subject> {
        let asked =
            |s: &&Subject| !self.on_worker(s) || self.limits_worker(s).is_some_and(|w| w.link == Link::Up && w.limits);
        self.limits_subject().filter(asked)
    }

    /// Whether the shown conversation's limits are due a read (`Action::LimitsAsk`): at once when
    /// it comes on show, then every `EVERY_MS`.
    pub fn limits_wanted(&self, now: u64) -> bool {
        let subject = self.limits_asked_of();
        let limits = subject.and_then(|s| self.chat(s)).map(|chat| &chat.transcript.limits);
        let changed = subject != self.limits_seen.as_ref();
        self.features.on(Feature::UsageLimits) && (changed || limits.is_some_and(|limits| limits.wanted(now, EVERY_MS)))
    }

    /// Marks the read asked for; whose it is, if one is due.
    pub(crate) fn limits_ask(&mut self, now: u64) -> Option<Subject> {
        let subject = self.limits_asked_of().cloned();
        let every = if subject == self.limits_seen { EVERY_MS } else { AGAIN_MS };
        self.limits_seen = subject.clone();
        let limits = &mut self.chat_mut(subject.as_ref()?)?.transcript.limits;
        if !limits.wanted(now, every) {
            return None;
        }
        limits.asked = Some(now);
        subject
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 60_000;
    const NOW: u64 = 1_794_560_400_000;

    fn window(mins: u64, used: f64, left_mins: u64) -> Window {
        Window::new(mins, used, Some(NOW + left_mins * M)).unwrap()
    }

    #[test]
    fn a_window_is_named_by_its_length_and_ticks_by_its_time_gone() {
        let bar = Bar::of(&window(300, 38.4, 75), NOW);
        assert_eq!((bar.name.as_str(), bar.figure().as_str(), bar.passed), ("5h", "38%", Some(0.75)));
        assert!(!bar.ahead() && Bar::of(&window(300, 76., 75), NOW).ahead());
        assert_eq!([10_080, 4_320, 90].map(name), ["wk", "3d", "90m"]);
        let level = |used| Bar::of(&window(300, used, 75), NOW).level();
        assert_eq!([84., 85., 94., 95.].map(level), [Level::Calm, Level::Amber, Level::Amber, Level::Red]);
        assert_eq!(Window::new(300, f64::NAN, None), None);
        assert_eq!(Window::new(u64::MAX, 1., None), None, "no such window");
        assert_eq!(Window::new(300, 130., None).map(|w| w.used), Some(100));
    }

    #[test]
    fn a_window_started_again_since_its_reading_is_not_known() {
        let bar = Bar::of(&window(300, 90., 0), NOW);
        assert_eq!((bar.figure().as_str(), bar.passed, bar.level()), ("–", None, Level::Calm));
    }

    #[test]
    fn a_reading_keeps_the_windows_it_does_not_say_and_one_that_cannot_say_ends_the_asking() {
        let mut limits = Limits::default();
        let said =
            |limits: &Limits| limits.windows.iter().map(|(w, at)| (w.mins, w.used, at - NOW)).collect::<Vec<_>>();
        assert!(limits.wanted(NOW, EVERY_MS), "at once");
        limits.asked = Some(NOW);
        assert!(!limits.wanted(NOW + EVERY_MS - 1, EVERY_MS) && limits.wanted(NOW + EVERY_MS, EVERY_MS));
        limits.read(vec![window(10_080, 71., 900), window(300, 38., 75)], true, NOW);
        limits.read(vec![window(300, 40., 70)], false, NOW + 1);
        assert_eq!(said(&limits), [(300, 40, 1), (10_080, 71, 0)], "each its own age");
        limits.read(Vec::new(), false, NOW + 2);
        assert!(limits.wanted(NOW + EVERY_MS, EVERY_MS));
        limits.read(Vec::new(), true, NOW + 2);
        assert!(!limits.wanted(NOW + EVERY_MS, EVERY_MS) && limits.windows.len() == 2, "what a turn said is kept");
        limits.read(vec![window(10_080, 72., 900)], true, NOW + 3);
        assert_eq!(said(&limits), [(10_080, 72, 3)], "a window its plan has no more");
        limits.read((1..100).map(|mins| window(mins, 1., 0)).collect(), false, NOW + 4);
        limits.read(vec![window(5, 1., 0), window(5, 2., 0)], false, NOW + 5);
        assert_eq!(said(&limits), [(5, 2, 5), (97, 1, 4), (98, 1, 4), (99, 1, 4)], "a few, each once");
        limits.read(vec![window(5, 3., 0)], false, NOW + 6);
        limits.read(vec![window(200, 1., 0)], false, NOW + 7);
        assert!(said(&limits).contains(&(5, 3, 6)), "the oldest reading goes, not the shortest window");
    }

    #[test]
    fn the_fuller_window_is_the_one_a_narrow_bar_keeps() {
        let shown = |a: Option<u8>, b: Option<u8>| {
            let bar = |mins, used| Bar { used, ..Bar::empty(mins) };
            let shown = Shown {
                runner: "Codex",
                machine: None,
                older: false,
                bars: vec![bar(300, a), bar(10_080, b)],
                at: None,
                stale: false,
            };
            shown.fuller().map(|bar| bar.name.clone()).unwrap()
        };
        assert_eq!([shown(Some(38), Some(71)), shown(Some(90), Some(71)), shown(None, None)], ["wk", "5h", "5h"]);
    }
}
