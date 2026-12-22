//! The clock an animation of the shell plays on. It asks for frames only while it plays, ends at
//! once under Reduce Motion, and notes its start, end, restart or cut (`ottospace_core::motion`)
//! for a bug report. What starts it, its easing and what it draws stay its own. A new animation
//! uses it (a test below holds that). Design: `docs/ai/motion.md`.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::Window;
use ottospace_core::PaneId;
use ottospace_core::motion::{Anim, Log, Moment, Phase, Why};

thread_local! {
    /// The UI thread's: every animation is.
    static LOG: RefCell<Log> = RefCell::default();
}

/// Milliseconds from the first ask, for the log's times.
fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn note(anim: Anim, pane: Option<PaneId>, phase: Phase, why: Option<Why>) {
    // `try_with`: a clock dropped as the app quits finds no log.
    let _ = LOG.try_with(|log| log.borrow_mut().note(now_ms(), anim, pane, phase, why));
    let fields = serde_json::json!({ "anim": anim, "phase": phase, "pane": pane, "why": why });
    crate::trace::record("motion", fields);
}

/// The last seconds' moments, for a bug report.
pub(crate) fn recent() -> Vec<Moment> {
    LOG.with_borrow(|log| log.recent(now_ms()))
}

/// An animation that never got a clock: one given up before it could start.
pub(crate) fn gave_up(anim: Anim, pane: Option<PaneId>, why: Why) {
    note(anim, pane, Phase::GaveUp, Some(why));
}

/// One animation's clock: waiting, playing, then done.
#[derive(Debug)]
pub(crate) struct Clock {
    anim: Anim,
    pane: Option<PaneId>,
    over: Duration,
    /// When it starts. `None`: it waits at its start.
    since: Option<Instant>,
    started: bool,
    done: bool,
}

impl Clock {
    /// Waiting at its start until `begin`. `over`: how long it lasts.
    pub(crate) fn new(anim: Anim, pane: Option<PaneId>, over: Duration) -> Self {
        Self { anim, pane, over, since: None, started: false, done: false }
    }

    /// From its start at `at`, which may be yet to come: moved before its first frame, it has not
    /// restarted.
    pub(crate) fn begin(&mut self, at: Instant) {
        if self.playing() {
            note(self.anim, self.pane, Phase::Restart, None);
        }
        (self.since, self.done) = (Some(at), false);
    }

    /// How far through it is at `now`, 0 to 1. `None`: over. `calm`: Reduce Motion.
    pub(crate) fn step(&mut self, now: Instant, calm: bool) -> Option<f32> {
        if self.done {
            return None;
        }
        if calm {
            self.stop(Why::ReduceMotion);
            return None;
        }
        let Some(since) = self.since.filter(|since| *since <= now) else { return Some(0.) };
        if !self.started {
            self.started = true;
            note(self.anim, self.pane, Phase::Start, None);
        }
        let share = (now - since).as_secs_f32() / self.over.as_secs_f32();
        if share < 1. {
            return Some(share);
        }
        (self.started, self.done) = (false, true);
        note(self.anim, self.pane, Phase::End, None);
        None
    }

    /// `step` now, and the window's next frame until it is over; none while nothing has begun it.
    pub(crate) fn frame(&mut self, window: &Window) -> Option<f32> {
        let share = self.step(Instant::now(), crate::dial::calm());
        if share.is_some() && self.since.is_some() {
            window.request_animation_frame();
        }
        share
    }

    /// Given up: it does not play, or no further.
    pub(crate) fn stop(&mut self, why: Why) {
        if !self.done {
            (self.started, self.done) = (false, true);
            gave_up(self.anim, self.pane, why);
        }
    }

    pub(crate) fn anim(&self) -> Anim {
        self.anim
    }

    pub(crate) fn playing(&self) -> bool {
        self.started
    }

    pub(crate) fn done(&self) -> bool {
        self.done
    }
}

/// Dropped while it played: it was cut short.
impl Drop for Clock {
    fn drop(&mut self) {
        if self.playing() {
            note(self.anim, self.pane, Phase::Cut, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVER: Duration = Duration::from_millis(400);

    fn clock() -> Clock {
        Clock::new(Anim::CityRise, Some(1), OVER)
    }

    /// What this test's thread noted.
    fn phases() -> Vec<(Phase, Option<Why>)> {
        recent().iter().map(|m| (m.phase, m.why)).collect()
    }

    #[test]
    fn a_clock_waits_plays_once_and_says_so() {
        let (t, mut clock) = (Instant::now(), clock());
        assert_eq!(clock.step(t, false), Some(0.));
        clock.begin(t + OVER);
        clock.begin(t);
        assert!(phases().is_empty(), "nothing has shown");
        assert_eq!(clock.step(t, false), Some(0.));
        assert_eq!(clock.step(t + OVER / 2, false), Some(0.5));
        assert_eq!(clock.step(t + OVER, false), None);
        assert_eq!(clock.step(t + OVER * 2, false), None);
        drop(clock);
        assert_eq!(phases(), [(Phase::Start, None), (Phase::End, None)]);
    }

    #[test]
    fn begun_again_or_dropped_while_it_plays_it_restarted_or_was_cut() {
        let (t, mut clock) = (Instant::now(), clock());
        clock.begin(t);
        clock.step(t, false);
        clock.begin(t + OVER / 2);
        assert_eq!(clock.step(t + OVER / 2, false), Some(0.));
        drop(clock);
        assert_eq!(phases(), [(Phase::Start, None), (Phase::Restart, None), (Phase::Cut, None)]);
    }

    #[test]
    fn under_reduce_motion_it_is_over_at_once() {
        let (t, mut clock) = (Instant::now(), clock());
        clock.begin(t);
        assert_eq!((clock.step(t, true), clock.step(t, false)), (None, None));
        clock.stop(Why::Slow);
        assert_eq!(phases(), [(Phase::GaveUp, Some(Why::ReduceMotion))]);
    }

    /// The files that ask for animation frames themselves, and how often: from before the clock.
    /// Only ever lowered: a new animation plays on `Clock`.
    const OWN_CLOCKS: &[(&str, usize)] = &[
        ("city.rs", 7),
        ("city/roof.rs", 1),
        ("fly.rs", 1),
        ("ghost.rs", 1),
        ("main.rs", 4),
        ("notices.rs", 1),
        ("overlays.rs", 1),
        ("scrollbar.rs", 1),
        ("seal.rs", 2),
        ("viewer.rs", 2),
        ("zoom.rs", 1),
    ];

    #[test]
    fn a_new_animation_plays_on_the_clock() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        files(&src, &mut paths);
        assert!(paths.len() > 50, "the scan is broken");
        let mut over = Vec::new();
        for path in paths {
            let file = path.strip_prefix(&src).unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            // The calls' names, however they are called.
            let calls = ["request_animation_frame(", "on_next_frame(", "with_animation(", "with_animations("];
            let asks: usize = calls.iter().map(|call| text.matches(call).count()).sum();
            let most = OWN_CLOCKS.iter().find(|(of, _)| *of == file).map_or(0, |(_, most)| *most);
            if asks > most && file != "motion.rs" {
                over.push(format!("(\"{file}\", {asks}), was {most}"));
            }
        }
        assert!(over.is_empty(), "play a new animation on `motion::Clock` (docs/ai/motion.md): {over:#?}");
    }
}
