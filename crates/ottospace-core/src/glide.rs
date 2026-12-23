//! The editor's motion (`editor`): where its drawn caret and view are on their way to the place the
//! model already moved them to, on a damped spring. The shell keeps the clock and draws
//! (`viewer.rs`); under Reduce Motion it snaps. Design: `docs/ai/editor/plan.md`.

/// The caret's and the view's spring, and the caret's trail's, in radians a second: stiffer is
/// snappier. The trail's is softer, so its tail lags the caret into a streak. The caret and the view
/// share one, so the caret's place on screen is itself that spring.
pub const SPRING: f32 = 50.;
pub const TAIL: f32 = 26.;
/// An inset's opening and closing: softer, and critically damped, as every line under it rides on it.
pub const OPENING: f32 = 26.;
pub const OPENING_ZETA: f32 = 1.;
/// Every spring's damping: a touch under critical, so a move lands past its place by under 4% of
/// its distance (a page's shows; a line's, under a point, does not), then settles.
pub const ZETA: f32 = 0.72;
/// The trail shows while its tail is this many points or more behind the caret: a character's
/// step (about 7) never draws one.
pub const TRAIL: f32 = 9.;

/// Room kept beside the caret when the view follows it sideways, in points.
pub const MARGIN: f32 = 32.;

/// At rest once its energy is that of a spring held this many points out: no more frames. Energy only
/// falls, so once at rest it never moves again by itself.
const REST: f32 = 0.5;

/// The trail's strength at the caret (its alpha); at its tail, `TRAIL_FAINT` of it.
pub const TRAIL_OPACITY: f32 = 0.38;
pub const TRAIL_FAINT: f32 = 0.21;

/// What a setting may make each, so no value stalls or flings a spring: stiffness in radians a
/// second, damping, the trail's opacity.
pub const OMEGA: std::ops::RangeInclusive<f32> = 5.0..=200.;
pub const DAMPING: std::ops::RangeInclusive<f32> = 0.3..=1.;
pub const OPACITY: std::ops::RangeInclusive<f32> = 0.0..=1.;

/// The springs as tuned (`developer.editor_*`): by default the constants above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springs {
    pub spring: f32,
    pub tail: f32,
    pub zeta: f32,
    pub trail: f32,
}

impl Default for Springs {
    fn default() -> Self {
        Springs { spring: SPRING, tail: TAIL, zeta: ZETA, trail: TRAIL_OPACITY }
    }
}

impl Springs {
    /// Each value given kept in its range; not a number, or not given: its default.
    pub fn tuned(given: [Option<f32>; 4]) -> Springs {
        let d = Springs::default();
        let [spring, tail, zeta, trail] = given;
        let kept = |v: Option<f32>, range: &std::ops::RangeInclusive<f32>, default: f32| {
            v.map_or(default, |v| crate::layout_file::bounded(v, *range.start(), *range.end(), default))
        };
        Springs {
            spring: kept(spring, &OMEGA, d.spring),
            tail: kept(tail, &OMEGA, d.tail),
            zeta: kept(zeta, &DAMPING, d.zeta),
            trail: kept(trail, &OPACITY, d.trail),
        }
    }
}

/// One coordinate on a spring toward `to`: from `from` at `velocity` (points a second) at `since`
/// (ms on the shell's clock), stiffness `omega`, damping `zeta`. Pure: where it is follows from
/// the time alone (the spring's closed form), so each frame steps by the real time elapsed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glide {
    from: f32,
    velocity: f32,
    to: f32,
    since: u64,
    omega: f32,
    zeta: f32,
}

impl Glide {
    /// Where it is and how fast it moves at `now`.
    fn state(&self, now: u64) -> (f32, f32) {
        let (e0, v0, w, z) = (self.from - self.to, self.velocity, self.omega, self.zeta);
        if w <= 0. {
            return (self.to, 0.);
        }
        let t = now.saturating_sub(self.since) as f32 / 1000.;
        let decay = (-z * w * t).exp();
        let (e, v) = if z >= 0.999 {
            let b = v0 + w * e0;
            ((e0 + b * t) * decay, (v0 - w * b * t) * decay)
        } else {
            let wd = w * (1. - z * z).sqrt();
            let (sin, cos) = (wd * t).sin_cos();
            let e = decay * (e0 * cos + (v0 + z * w * e0) / wd * sin);
            let v = decay * (v0 * cos - (z * w * v0 + w * w * e0) / wd * sin);
            (e, v)
        };
        (self.to + e, v)
    }

    /// Settled: close enough and slow enough that drawing it at `to` shows no jump.
    fn resting(&self, now: u64) -> bool {
        let (at, speed) = self.state(now);
        (at - self.to).hypot(speed / self.omega.max(1.)) < REST
    }

    /// Where it is drawn at `now`; at rest exactly `to`.
    pub fn at(&self, now: u64) -> f32 {
        if self.resting(now) { self.to } else { self.state(now).0 }
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn moving(&self, now: u64) -> bool {
        !self.resting(now)
    }

    /// Gone past `to` since its last aim (a bounce on its way back).
    fn passed(&self, now: u64) -> bool {
        (self.to - self.at(now)) * (self.to - self.from) < 0.
    }

    /// Toward `to` from where it is drawn at `now`, at the speed it has: a new aim mid-way only
    /// moves the place it pulls toward, so the motion bends, never restarts or queues.
    pub fn aim(&mut self, to: f32, now: u64, omega: f32, zeta: f32) {
        let (from, velocity) = if self.resting(now) { (self.to, 0.) } else { self.state(now) };
        *self = Glide { from, velocity, to, since: now, omega, zeta };
    }

    /// There at once: typing, a drag, Reduce Motion.
    pub fn snap(&mut self, to: f32) {
        *self = Glide { from: to, to, ..Glide::default() };
    }
}

/// The caret as drawn over the view (`editor`): its place from the view's top-left corner, and
/// its trail's tail, each axis on a spring. Over the view, not the text: while the text scrolls on
/// its own spring, the caret goes straight from where it showed to where it lands, in sight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ride {
    x: Glide,
    y: Glide,
    tail_x: Glide,
    tail_y: Glide,
}

impl Ride {
    /// Toward `to` (x, y) from where it is drawn; the tail on its softer spring.
    pub fn aim(&mut self, to: [f32; 2], now: u64, springs: &Springs) {
        let axes = [(&mut self.x, &mut self.tail_x), (&mut self.y, &mut self.tail_y)];
        for ((head, tail), to) in axes.into_iter().zip(to) {
            head.aim(to, now, springs.spring, springs.zeta);
            tail.aim(to, now, springs.tail, springs.zeta);
        }
    }

    /// There at once, no trail: typing, a drag, the wheel, Reduce Motion.
    pub fn snap(&mut self, to: [f32; 2]) {
        for (glide, to) in
            [(&mut self.x, to[0]), (&mut self.tail_x, to[0]), (&mut self.y, to[1]), (&mut self.tail_y, to[1])]
        {
            glide.snap(to);
        }
    }

    pub fn to(&self) -> [f32; 2] {
        [self.x.to(), self.y.to()]
    }

    pub fn moving(&self, now: u64) -> bool {
        [self.x, self.y, self.tail_x, self.tail_y].iter().any(|glide| glide.moving(now))
    }

    /// Where its head is drawn at `now`, a caret `size` (width, height) in a `view`: on its way,
    /// never out of the view (a bounce past an edge, a jump's far end); at rest exactly at `to`.
    pub fn head(&self, now: u64, view: [f32; 2], size: [f32; 2]) -> [f32; 2] {
        match self.moving(now) {
            true => inside([self.x.at(now), self.y.at(now)], view, size),
            false => self.to(),
        }
    }

    /// Its trail at `now`: steps from the tail (strength 0) toward the head (to 1), in the view as
    /// the head is; none while the tail is within `TRAIL` of it, so none at rest, nor once the tail
    /// has bounced past where the caret lands (it would draw ahead of it).
    pub fn trail(&self, now: u64, view: [f32; 2], size: [f32; 2]) -> Vec<([f32; 2], f32)> {
        if !self.moving(now) || self.tail_x.passed(now) || self.tail_y.passed(now) {
            return Vec::new();
        }
        let head = self.head(now, view, size);
        let tail = inside([self.tail_x.at(now), self.tail_y.at(now)], view, size);
        let (dx, dy) = (head[0] - tail[0], head[1] - tail[1]);
        let length = dx.hypot(dy);
        if length < TRAIL {
            return Vec::new();
        }
        let steps = (length / 2.).ceil().clamp(2., 32.) as usize;
        (0..steps)
            .map(|k| {
                let t = k as f32 / steps as f32;
                ([tail[0] + dx * t, tail[1] + dy * t], t)
            })
            .collect()
    }
}

/// How far out of a view `height` tall a caret at `y`, `tall` itself, was scrolled: less than 0
/// above it, more below, whole (1) once a caret's height past the edge; 0 while any of it shows.
pub fn away(y: f32, height: f32, tall: f32) -> f32 {
    let (above, below) = (-(y + tall), y - height);
    let share = |out: f32| (out / tall.max(1.)).clamp(0., 1.);
    share(below) - share(above)
}

/// `at` kept within `view`, a thing `size` big: never past its right or bottom edge, nor left or
/// above it.
fn inside(at: [f32; 2], view: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|n| at[n].clamp(0., (view[n] - size[n]).max(0.)))
}

/// Where a view `width` wide, its left edge at `left`, goes so the caret at `at` (points from the
/// text's start) shows `MARGIN` from either edge: unmoved while it does; never left of the start.
pub fn across(left: f32, width: f32, at: f32) -> f32 {
    let margin = MARGIN.min(width / 4.);
    crate::list::reveal(left, width, (at - margin, at + margin)).max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuzz::Rng;

    fn glide(from: f32, to: f32, omega: f32) -> Glide {
        let mut g = Glide::default();
        g.snap(from);
        g.aim(to, 1000, omega, ZETA);
        g
    }

    /// How far past `to` it goes, from `now` on: 0 if never.
    fn past(g: &Glide, now: u64) -> f32 {
        let sign = (g.to() - g.at(now)).signum();
        (now..now + 2000).map(|t| (g.at(t) - g.to()) * sign).fold(0., f32::max)
    }

    #[test]
    fn a_spring_converges_and_rests_exactly_on_its_place() {
        let g = glide(0., 100., SPRING);
        assert_eq!(g.at(1000), 0.);
        assert!(g.at(1040) > 50., "most of the way in 40 ms: {}", g.at(1040));
        assert!(g.moving(1050));
        // At rest by 300 ms, and exactly there: no frame asked for after.
        assert_eq!((g.at(1300), g.moving(1300), g.at(9000)), (100., false, 100.));
        let mut g = g;
        g.snap(7.);
        assert_eq!((g.at(0), g.moving(0)), (7., false));
    }

    #[test]
    fn a_move_lands_past_its_place_by_a_share_of_it() {
        // A line (18 points): under a point past, unseen. A page (800): a few percent, seen.
        assert!(past(&glide(0., 18., SPRING), 1000) < 1.);
        let page = past(&glide(0., 800., SPRING), 1000);
        assert!(page > 800. * 0.03 && page < 800. * 0.04, "{page}");
        for distance in (1..=1440).step_by(7).map(|d| d as f32).flat_map(|d| [d, -d]) {
            assert!(past(&glide(0., distance, SPRING), 1000) <= distance.abs() * 0.04, "{distance}");
        }
    }

    #[test]
    fn settling_takes_as_long_near_or_far() {
        // A spring's time does not grow with the distance: 6,000 lines land within 0.4 s, as a page does.
        for distance in [800., 108_000.] {
            let g = glide(0., distance, SPRING);
            assert!(!g.moving(1400), "{distance}");
        }
    }

    #[test]
    fn a_new_aim_keeps_its_place_and_speed() {
        let mut g = glide(0., 100., SPRING);
        let (at, speed) = g.state(1030);
        for to in [200., 0.] {
            g.aim(to, 1030, SPRING, ZETA);
            let (now, now_speed) = g.state(1030);
            assert!((now - at).abs() < 1e-3 && (now_speed - speed).abs() < 1e-2, "to {to}: no jump, no restart");
        }
        assert_eq!(g.at(2000), 0.);
    }

    #[test]
    fn a_caret_scrolled_out_of_the_view_says_which_way_it_is() {
        for (y, want) in [(0., 0.), (-17., 0.), (-27., -0.5), (-900., -1.), (99., 0.), (109., 0.5), (900., 1.)] {
            assert_eq!(away(y, 100., 18.), want, "{y}");
        }
    }

    #[test]
    fn the_view_follows_the_caret_sideways_only_when_it_leaves() {
        // 400 wide from 0: a caret at 200 shows; at 420 the view moves so it is 32 from the right.
        assert_eq!(across(0., 400., 200.), 0.);
        assert_eq!(across(0., 400., 420.), 52.);
        // Back left of the edge: 32 left of it, never past the start.
        assert_eq!(across(300., 400., 310.), 278.);
        assert_eq!(across(300., 400., 10.), 0.);
        // A narrow view keeps a quarter of itself.
        assert_eq!(across(0., 40., 50.), 20.);
    }

    #[test]
    fn converges_at_every_frame_rate() {
        let mut gaps = Rng::new(7);
        for omega in [SPRING, TAIL] {
            for distance in [1., 36., 720., 108_000.].into_iter().flat_map(|d: f32| [d, -d]) {
                let g = glide(0., distance, omega);
                // 30, 60 and 120 Hz, and gaps of any length.
                for step in [33, 17, 8, 0] {
                    let mut now = 1000;
                    while now < 1600 {
                        let at = g.at(now);
                        assert!(at.is_finite() && at == g.at(now), "omega {omega} distance {distance} at {now}");
                        now += if step == 0 { 1 + gaps.within(0., 60.) as u64 } else { step };
                    }
                }
                assert_eq!((g.at(1700), g.moving(1700)), (distance, false), "omega {omega} distance {distance}");
            }
        }
    }

    #[test]
    fn rapid_retargets_never_diverge_and_settle() {
        // Keys every 8 to 60 ms, both ways, near and far: never further from the last place than
        // the farthest jump asked, and at rest on it within a second of the last.
        for seed in 0..500 {
            let mut r = Rng::new(seed);
            let mut g = Glide::default();
            g.snap(0.);
            let (mut now, mut lo, mut hi) = (0, 0f32, 0f32);
            for _ in 0..(2 + seed as usize % 30) {
                let next = now + r.within(8., 60.) as u64;
                for t in now..next {
                    let at = g.at(t);
                    let span = (hi - lo).max(1.);
                    assert!(at >= lo - span * 0.5 && at <= hi + span * 0.5, "seed {seed} at {t}: {at}");
                }
                now = next;
                let to = g.to() + r.within(-3000., 3000.) * [0.02, 0.3, 1.][seed as usize % 3];
                (lo, hi) = (lo.min(to), hi.max(to));
                g.aim(to, now, SPRING, ZETA);
            }
            assert_eq!((g.at(now + 1000), g.moving(now + 1000)), (g.to(), false), "seed {seed}");
        }
    }

    /// The view's spring and the caret's ride on a long jump each way, at three heights: the
    /// caret is drawn within the page every frame, and lands exactly.
    #[test]
    fn jump_caret_stays_inside_page() {
        const LINE: f32 = 18.;
        for height in [360., 674., 720.] {
            let (view, size) = ([600., height], [2., LINE]);
            let max = (6000. + 2.) * LINE - height;
            let last = 5999. * LINE - max;
            for (from, to, caret_from, caret_to) in [(0., max, 0., last), (max, 0., last, 0.)] {
                let top = glide(from, to, SPRING);
                let mut ride = Ride::default();
                ride.snap([0., caret_from]);
                ride.aim([0., caret_to], 1000, &Springs::default());
                for now in (1000..1800).step_by(8) {
                    let [_, y] = ride.head(now, view, size);
                    assert!((0. ..=height - LINE).contains(&y), "height {height}: {y} at {now}");
                    for ([_, y], _) in ride.trail(now, view, size) {
                        assert!((0. ..=height - LINE).contains(&y), "trail at {y}");
                    }
                }
                assert_eq!((ride.head(1800, view, size), ride.moving(1800)), ([0., caret_to], false));
                assert!(!top.moving(1800));
            }
        }
    }

    #[test]
    fn trail_follows_then_expires() {
        let (view, size) = ([600., 720.], [2., 18.]);
        let springs = Springs::default();
        let mut ride = Ride::default();
        ride.snap([0., 0.]);
        ride.aim([0., 360.], 1000, &springs);
        let trail = ride.trail(1030, view, size);
        let head = ride.head(1030, view, size);
        assert!(!trail.is_empty() && trail.len() <= 32, "a trail on a 20-line move");
        // Behind the head on its way, faint at the tail, stronger toward the head.
        assert!(trail.iter().all(|([_, y], t)| *y <= head[1] && (0. ..1.).contains(t)));
        assert!(trail.windows(2).all(|w| w[0].1 < w[1].1));
        // Turned back: it follows, then fades away, and nothing more moves.
        ride.aim([0., 0.], 1040, &springs);
        assert!(ride.moving(1100));
        assert!(ride.trail(1800, view, size).is_empty() && !ride.moving(1800));
        // At rest past the view's edge (scrolled away): no trail either.
        ride.snap([900., 100.]);
        assert!(ride.trail(1900, view, size).is_empty());
        ride.snap([0., 0.]);
        // A character's step: no trail at all.
        ride.aim([7., 0.], 2000, &springs);
        assert!((2000..2300).all(|now| ride.trail(now, view, size).is_empty()));
    }

    #[test]
    fn the_trail_is_behind_the_caret_every_frame() {
        // A move from rest, down or up, near or far: no step of it ever ahead of the caret.
        let (view, size) = ([600., 900.], [2., 18.]);
        for (from, to) in [(0., 360.), (0., 800.), (800., 0.), (400., 20.)] {
            let mut ride = Ride::default();
            ride.snap([0., from]);
            ride.aim([0., to], 1000, &Springs::default());
            for now in 1000..1600 {
                let head = ride.head(now, view, size)[1];
                for ([_, y], _) in ride.trail(now, view, size) {
                    assert!((y - head) * (to - from) <= 1e-3, "{from} to {to} at {now}: {y} ahead of {head}");
                }
            }
        }
    }

    #[test]
    fn once_at_rest_it_stays_there() {
        // Even the softest spring a setting may make: no rest, then motion again.
        for (omega, zeta) in [(*OMEGA.start(), *DAMPING.start()), (SPRING, ZETA), (*OMEGA.end(), *DAMPING.start())] {
            for distance in [1., 18., 800., -18.] {
                let mut g = Glide::default();
                g.aim(distance, 0, omega, zeta);
                let rest = (0..20_000).find(|t| !g.moving(*t)).expect("rests");
                assert!((rest..rest + 5000).all(|t| !g.moving(t) && g.at(t) == distance), "{omega} {zeta} {distance}");
            }
        }
    }

    #[test]
    fn snap_clears_trail() {
        let (view, size) = ([600., 720.], [2., 18.]);
        let mut ride = Ride::default();
        ride.snap([0., 0.]);
        ride.aim([300., 600.], 1000, &Springs::default());
        assert!(!ride.trail(1020, view, size).is_empty());
        ride.snap([40., 100.]);
        assert_eq!(ride.head(1020, view, size), [40., 100.]);
        assert!(ride.trail(1020, view, size).is_empty() && !ride.moving(1020));
    }

    #[test]
    fn across_is_idempotent() {
        let mut r = Rng::new(3);
        for _ in 0..5000 {
            let (left, width, at) = (r.within(0., 3000.), r.within(10., 2000.), r.within(0., 6000.));
            let to = across(left, width, at);
            assert!(to >= 0. && (to..=to + width).contains(&at), "{left} {width} {at}: {to}");
            assert_eq!(across(to, width, at), to, "{left} {width} {at}");
        }
    }

    #[test]
    fn trail_is_bounded() {
        // The caret in view in flight and at rest, its trail too, under any keys and snaps.
        for seed in 0..200 {
            let mut r = Rng::new(seed);
            let view = [r.within(100., 1400.), r.within(100., 900.)];
            let size = [2., 18.];
            let mut ride = Ride::default();
            ride.snap([0., 0.]);
            let mut now = 0;
            for _ in 0..20 {
                now += r.within(0., 300.) as u64;
                let to = [r.within(0., view[0] - size[0]), r.within(0., view[1] - size[1])];
                match r.below(100) < 15 {
                    true => ride.snap(to),
                    false => ride.aim(to, now, &Springs::default()),
                }
                let [x, y] = ride.head(now + 10, view, size);
                assert!(x >= 0. && y >= 0. && x <= view[0] - size[0] && y <= view[1] - size[1], "seed {seed}");
                let trail = ride.trail(now + 10, view, size);
                assert!(trail.len() <= 32, "seed {seed}");
                for ([x, y], t) in trail {
                    assert!((0. ..1.).contains(&t) && x >= 0. && y >= 0., "seed {seed}");
                    assert!(x <= view[0] - size[0] + 1e-3 && y <= view[1] - size[1] + 1e-3, "seed {seed}");
                }
            }
            assert!(ride.trail(now + 2000, view, size).is_empty() && !ride.moving(now + 2000), "seed {seed}");
        }
    }

    #[test]
    fn tuned_springs_keep_their_ranges_and_default_the_rest() {
        assert_eq!(Springs::tuned([None; 4]), Springs::default());
        let tuned = Springs::tuned([Some(90.), Some(0.), Some(f32::NAN), Some(-1.)]);
        assert_eq!(tuned, Springs { spring: 90., tail: 5., zeta: ZETA, trail: 0. });
        assert_eq!(
            Springs::tuned([Some(1e9), None, Some(0.1), Some(2.)]),
            Springs { spring: 200., tail: TAIL, zeta: 0.3, trail: 1. }
        );
        // Every spring a setting may make still settles, at either end of its range.
        for omega in [*OMEGA.start(), *OMEGA.end()] {
            for zeta in [*DAMPING.start(), *DAMPING.end()] {
                let mut g = Glide::default();
                g.aim(720., 0, omega, zeta);
                assert!(!g.moving(10_000), "omega {omega}, zeta {zeta}");
            }
        }
    }
}
