//! The clock an animation of the shell plays on. It asks for frames only while it plays, ends at
//! once under Reduce Motion, and notes its start, end, restart or cut (`ottospace_core::motion`)
//! for a bug report. What starts it, its easing and what it draws stay its own. A new animation
//! uses it (a test below holds that). Design: `docs/ai/motion.md`.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::Window;
use ottospace_core::PaneId;
use ottospace_core::model::overlay::{slide, travel};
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
    /// It plays under Reduce Motion too (`fades`).
    fades: bool,
    /// When it starts. `None`: it waits at its start.
    since: Option<Instant>,
    started: bool,
    done: bool,
}

impl Clock {
    /// Waiting at its start until `begin`. `over`: how long it lasts.
    pub(crate) fn new(anim: Anim, pane: Option<PaneId>, over: Duration) -> Self {
        Self { anim, pane, over, fades: false, since: None, started: false, done: false }
    }

    /// Under Reduce Motion it plays as well: nothing in it moves then, it only fades.
    pub(crate) fn fades(mut self) -> Self {
        self.fades = true;
        self
    }

    /// From its start at `at`, which may be yet to come: moved before its first frame, it has not
    /// restarted.
    pub(crate) fn begin(&mut self, at: Instant) {
        self.again(at, Phase::Restart);
    }

    /// Sent the other way at `at`, from where what it moves is: that takes as long again.
    pub(crate) fn turn(&mut self, at: Instant) {
        self.again(at, Phase::Turn);
    }

    fn again(&mut self, at: Instant, phase: Phase) {
        if self.playing() {
            note(self.anim, self.pane, phase, None);
        }
        (self.since, self.done) = (Some(at), false);
    }

    /// How far through it is at `now`, 0 to 1. `None`: over. `calm`: Reduce Motion.
    pub(crate) fn step(&mut self, now: Instant, calm: bool) -> Option<f32> {
        if self.done {
            return None;
        }
        if calm && !self.fades {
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
        self.end();
        None
    }

    /// Played out: at its length, or sooner where that is only the most it may take.
    pub(crate) fn end(&mut self) {
        if self.playing() {
            note(self.anim, self.pane, Phase::End, None);
        }
        (self.started, self.done) = (false, true);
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

/// What slides in and back out, or zooms so, out of sight at first: turned midway, it goes back
/// from where it is.
#[derive(Default)]
pub(crate) struct Slide {
    /// Where it was (milliseconds in), and since when it moves. `None`: at rest.
    from: f32,
    since: Option<Instant>,
    opening: bool,
}

impl Slide {
    /// Whether it is in, or on its way in.
    pub(crate) fn open(&self) -> bool {
        self.opening
    }

    /// Its share in at `now` (0 out of sight, 1 at rest), and whether it still moves. A close plays
    /// the opening backwards. `at_once`: why it does not play. `ms`: how long the whole slide lasts.
    fn step(&mut self, anim: Anim, now: Instant, shown: bool, at_once: Option<Why>, ms: f32) -> (f32, bool) {
        let at = self.since.map_or(self.from, |since| {
            travel(self.from, now.saturating_duration_since(since).as_secs_f32() * 1000., self.opening, ms)
        });
        let rest = |shown| if shown { ms } else { 0. };
        let (mut moved, turned) = (self.since.is_some(), shown != self.opening);
        // It got there with no frame since: over, not turned midway.
        if moved && turned && at == rest(self.opening) {
            note(anim, None, Phase::End, None);
            moved = false;
        }
        let rest = rest(shown);
        self.opening = shown;
        if at_once.is_some() || at == rest {
            (self.from, self.since) = (rest, None);
            if moved || turned {
                note(anim, None, if at_once.is_some() { Phase::GaveUp } else { Phase::End }, at_once);
            }
        } else if turned {
            (self.from, self.since) = (at, Some(now));
            note(anim, None, if moved { Phase::Turn } else { Phase::Start }, None);
        }
        let moves = self.since.is_some();
        (slide(if moves { at } else { rest }, ms), moves)
    }

    /// `step` now, and the window's next frame while it moves.
    pub(crate) fn frame(
        &mut self,
        anim: Anim,
        shown: bool,
        at_once: Option<Why>,
        ms: f32,
        window: &Window,
    ) -> (f32, bool) {
        let (share, moves) = self.step(anim, Instant::now(), shown, at_once, ms);
        if moves {
            window.request_animation_frame();
        }
        (share, moves)
    }
}

/// A value easing to where it should be, from where it was drawn when that last changed: as long
/// each way, sent back midway too.
#[derive(Default)]
pub(crate) struct Ease(Option<(f32, Clock)>);

impl Ease {
    /// It goes from `from` now, for `ms`.
    pub(crate) fn go(&mut self, anim: Anim, from: f32, ms: f32) {
        self.go_at(Instant::now(), anim, from, ms);
    }

    fn go_at(&mut self, now: Instant, anim: Anim, from: f32, ms: f32) {
        // One over with no frame since ended: it is not turned.
        let playing = self.0.take().and_then(|(_, mut clock)| clock.step(now, false).is_some().then_some(clock));
        let mut clock = playing.unwrap_or_else(|| Clock::new(anim, None, Duration::from_secs_f32(ms / 1000.)));
        clock.turn(now);
        self.0 = Some((from, clock));
    }

    /// Where it is this frame on its way to `to`, and whether it still moves: then it asks for the next.
    pub(crate) fn frame(&mut self, to: f32, window: &Window) -> (f32, bool) {
        match self.0.as_mut().and_then(|(from, clock)| Some((*from, clock.frame(window)?))) {
            Some((from, share)) => (from + (to - from) * slide(share, 1.), true),
            None => {
                self.0 = None;
                (to, false)
            }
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

    #[test]
    fn a_slide_plays_once_each_way_and_turns_from_where_it_is() {
        let (t, ms) = (Instant::now(), |n| Duration::from_millis(n));
        let mut slide = Slide::default();
        let mut step = |at, shown| slide.step(Anim::Zoom, t + ms(at), shown, None, 200.);
        assert_eq!(step(0, false), (0., false));
        assert_eq!(step(0, true), (0., true));
        let half = step(100, true).0;
        // Sent back: from where it was, and as long back.
        assert_eq!(step(100, false), (half, true));
        assert_eq!(step(200, false), (0., false));
        assert_eq!(step(900, false), (0., false));
        step(1000, true);
        assert_eq!((step(1200, true), step(5000, true)), ((1., false), (1., false)));
        // Closed, and opened again only after it was over, no frame between.
        step(6000, false);
        assert_eq!(step(7000, true), (0., true));
        use Phase::{End, Start, Turn};
        let noted: Vec<Phase> = phases().iter().map(|(phase, _)| *phase).collect();
        assert_eq!(noted, [Start, Turn, End, Start, End, Start, End, Start]);
    }

    #[test]
    fn an_ease_sent_back_turns_and_one_over_unseen_starts_again() {
        let (t, mut ease) = (Instant::now(), Ease::default());
        let step = |ease: &mut Ease, at| ease.0.as_mut().and_then(|(_, clock)| clock.step(at, false));
        ease.go_at(t, Anim::Toast, 0., 400.);
        assert_eq!(step(&mut ease, t), Some(0.));
        ease.go_at(t + OVER / 2, Anim::Toast, 0.5, 400.);
        assert_eq!(step(&mut ease, t + OVER), Some(0.5), "as long back");
        ease.go_at(t + OVER * 3, Anim::Toast, 0.5, 400.);
        assert_eq!(step(&mut ease, t + OVER * 3), Some(0.));
        use Phase::{End, Start, Turn};
        assert_eq!(phases().iter().map(|(phase, _)| *phase).collect::<Vec<_>>(), [Start, Turn, End, Start]);
    }

    #[test]
    fn a_slide_that_may_not_play_is_there_at_once() {
        let (t, mut slide) = (Instant::now(), Slide::default());
        let calm = Some(Why::ReduceMotion);
        assert_eq!(slide.step(Anim::LeftSlide, t, true, calm, 200.), (1., false));
        assert_eq!(slide.step(Anim::LeftSlide, t + OVER, true, calm, 200.), (1., false));
        assert_eq!(phases(), [(Phase::GaveUp, calm)], "said once");
    }

    #[test]
    fn one_that_only_fades_plays_under_reduce_motion() {
        let (t, mut clock) = (Instant::now(), clock().fades());
        clock.begin(t);
        assert_eq!((clock.step(t + OVER / 2, true), clock.step(t + OVER, true)), (Some(0.5), None));
        assert_eq!(phases(), [(Phase::Start, None), (Phase::End, None)]);
    }

    /// The files that ask for animation frames themselves, and how often: from before the clock.
    /// Only ever lowered: a new animation plays on `Clock`.
    const OWN_CLOCKS: &[(&str, usize)] = &[
        ("city.rs", 7),
        ("city/roof.rs", 1),
        ("fly.rs", 1),
        ("ghost.rs", 1),
        ("main.rs", 3),
        ("scrollbar.rs", 1),
        ("viewer.rs", 2),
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
