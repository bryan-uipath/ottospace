//! The editor's motion (`editor`): where its drawn caret and view are on their way to the place the
//! model already moved them to, on a damped spring. The shell keeps the clock and draws
//! (`viewer.rs`); under Reduce Motion it snaps. Design: `docs/ai/editor/plan.md`.

/// The caret's spring, the view's and the caret's trail's, in radians a second: stiffer is
/// snappier. The trail's is softer, so its tail lags the caret into a streak.
pub const CARET: f32 = 60.;
pub const SCROLL: f32 = 45.;
pub const TAIL: f32 = 26.;
/// The trail shows while its tail is this many points or more behind the caret: a character's
/// step (about 7) never draws one.
pub const TRAIL: f32 = 9.;
/// Damping of a far move: a touch under critical, so it lands with a small bounce (about 3% of the
/// distance, under a line or two once a long jump starts a page short). Near moves: critical.
pub const FAR: f32 = 0.72;

/// Room kept beside the caret when the view follows it sideways, in points.
pub const MARGIN: f32 = 32.;

/// At rest within this many points, and slower than `REST_SPEED` points a second: no more frames.
const REST: f32 = 0.5;
const REST_SPEED: f32 = 10.;

/// The trail's strength at the caret (its alpha); at its tail, `TRAIL_FAINT` of it.
pub const TRAIL_OPACITY: f32 = 0.38;
pub const TRAIL_FAINT: f32 = 0.21;

/// What a setting may make each, so no value stalls or flings a spring: stiffness in radians a
/// second, a far move's damping, the trail's opacity.
pub const OMEGA: std::ops::RangeInclusive<f32> = 5.0..=200.;
pub const DAMPING: std::ops::RangeInclusive<f32> = 0.3..=1.;
pub const OPACITY: std::ops::RangeInclusive<f32> = 0.0..=1.;

/// The springs as tuned (`developer.editor_*`): by default the constants above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springs {
    pub caret: f32,
    pub scroll: f32,
    pub tail: f32,
    pub far: f32,
    pub trail: f32,
}

impl Default for Springs {
    fn default() -> Self {
        Springs { caret: CARET, scroll: SCROLL, tail: TAIL, far: FAR, trail: TRAIL_OPACITY }
    }
}

impl Springs {
    /// Each value given kept in its range; not a number, or not given: its default.
    pub fn tuned(given: [Option<f32>; 5]) -> Springs {
        let d = Springs::default();
        let [caret, scroll, tail, far, trail] = given;
        let kept = |v: Option<f32>, range: &std::ops::RangeInclusive<f32>, default: f32| {
            v.filter(|v| v.is_finite()).map_or(default, |v| v.clamp(*range.start(), *range.end()))
        };
        Springs {
            caret: kept(caret, &OMEGA, d.caret),
            scroll: kept(scroll, &OMEGA, d.scroll),
            tail: kept(tail, &OMEGA, d.tail),
            far: kept(far, &DAMPING, d.far),
            trail: kept(trail, &OPACITY, d.trail),
        }
    }

    /// How damped a move of `distance` is: critical (1, no bounce) up to `near`, easing to `far`'s
    /// damping at `reach` and beyond.
    pub fn damping(&self, distance: f32, near: f32, reach: f32) -> f32 {
        let t = ((distance - near) / (reach - near).max(1.)).clamp(0., 1.);
        1. - (1. - self.far) * t
    }
}

/// `Springs::damping` as tuned by default.
pub fn damping(distance: f32, near: f32, far: f32) -> f32 {
    Springs::default().damping(distance, near, far)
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
        (at - self.to).abs() < REST && speed.abs() < REST_SPEED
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

    /// Toward `to` from where it is drawn at `now` (a new aim mid-way bends the motion, never
    /// restarts or queues it). Further than `reach`: from `reach` short of it, so a long jump shows
    /// its direction without racing through the lines between. From rest it lands as `zeta` says
    /// (a far jump's small bounce). Aimed again while moving (a held key, quick pages, a reversal)
    /// it lands calm: critical, keeping only its speed toward `to`, at most `omega` × the distance,
    /// so it goes straight there and never past it.
    pub fn aim(&mut self, to: f32, now: u64, reach: f32, omega: f32, zeta: f32) {
        let moving = !self.resting(now);
        let (from, velocity) = if moving { self.state(now) } else { (self.at(now), 0.) };
        let from = if (to - from).abs() > reach { to - reach.copysign(to - from) } else { from };
        let most = omega * (to - from).abs();
        let velocity = if velocity * (to - from) > 0. { velocity.clamp(-most, most) } else { 0. };
        let zeta = if moving { zeta.max(1.) } else { zeta };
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
    /// Toward `to` (x, y) from where it is drawn: critical within `near`, a small bounce across
    /// `view` (width, height); the tail critical, softer.
    pub fn aim(&mut self, to: [f32; 2], now: u64, near: f32, view: [f32; 2], springs: &Springs) {
        let axes = [(&mut self.x, &mut self.tail_x), (&mut self.y, &mut self.tail_y)];
        for ((head, tail), (to, far)) in axes.into_iter().zip(to.into_iter().zip(view)) {
            let zeta = springs.damping((to - head.at(now)).abs(), near, far);
            head.aim(to, now, f32::MAX, springs.caret, zeta);
            tail.aim(to, now, f32::MAX, springs.tail, 1.);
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
    /// the head is; none while the tail is within `TRAIL` of it, so none at rest.
    pub fn trail(&self, now: u64, view: [f32; 2], size: [f32; 2]) -> Vec<([f32; 2], f32)> {
        if !self.moving(now) {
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

    fn glide(from: f32, to: f32, omega: f32, zeta: f32) -> Glide {
        let mut g = Glide::default();
        g.snap(from);
        g.aim(to, 1000, f32::MAX, omega, zeta);
        g
    }

    /// Each frame's place over a second at 120 Hz.
    fn path(g: &Glide) -> Vec<f32> {
        (0..120).map(|n| g.at(1000 + n * 1000 / 120)).collect()
    }

    #[test]
    fn a_spring_converges_and_rests_exactly_on_its_place() {
        let g = glide(0., 100., SCROLL, 1.);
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
    fn a_near_move_never_overshoots() {
        // A line down (18 points): critical, so it never passes its place.
        let zeta = damping(18., 36., 800.);
        assert_eq!(zeta, 1.);
        for omega in [CARET, SCROLL] {
            assert!(path(&glide(0., 18., omega, zeta)).iter().all(|at| *at <= 18.), "omega {omega}");
            assert!(path(&glide(18., 0., omega, zeta)).iter().all(|at| *at >= 0.), "omega {omega}");
        }
    }

    #[test]
    fn a_far_move_lands_with_a_small_bounce() {
        // A page (800 points): under-damped, past it by a few percent, then back to rest.
        let zeta = damping(800., 36., 800.);
        assert_eq!(zeta, FAR);
        let g = glide(0., 800., SCROLL, zeta);
        let most = path(&g).into_iter().fold(0., f32::max);
        assert!(most > 800. && most < 800. * 1.05, "overshoot {most}");
        assert!(!g.moving(1000 + 600), "settled in 600 ms");
    }

    #[test]
    fn a_new_aim_keeps_its_place_and_speed() {
        let mut g = glide(0., 100., SCROLL, 1.);
        let (at, speed) = g.state(1030);
        g.aim(200., 1030, f32::MAX, SCROLL, 1.);
        let (now, now_speed) = g.state(1030);
        assert!((now - at).abs() < 1e-3 && (now_speed - speed).abs() < 1e-2, "no jump, no restart");
        assert!(speed > 0.);
        // Turned back: no speed away from its place, so no carrying on past.
        g.aim(0., 1030, f32::MAX, SCROLL, 1.);
        assert!(g.at(1035) <= at, "turned at once");
        assert_eq!(g.at(2000), 0.);
    }

    #[test]
    fn a_long_jump_starts_a_reach_short_of_its_place() {
        // 5,000 lines down, a reach of 40: from 40 short; up, from 40 past.
        let mut g = Glide::default();
        g.snap(0.);
        g.aim(5000., 0, 40., SCROLL, 1.);
        assert_eq!(g.at(0), 4960.);
        g.snap(5000.);
        g.aim(0., 0, 40., SCROLL, 1.);
        assert_eq!(g.at(0), 40.);
        // Within reach: from where it is.
        g.snap(10.);
        g.aim(30., 0, 40., SCROLL, 1.);
        assert_eq!(g.at(0), 10.);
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

    use crate::fuzz::Rng;

    #[test]
    fn converges_at_every_frame_rate() {
        let mut gaps = Rng::new(7);
        for omega in [CARET, SCROLL, TAIL] {
            for distance in [1., 36., 720., 108_000.].into_iter().flat_map(|d: f32| [d, -d]) {
                let mut g = Glide::default();
                g.snap(0.);
                g.aim(distance, 1000, 720., omega, damping(distance.abs(), 36., 720.));
                // 30, 60 and 120 Hz, and gaps of any length.
                for step in [33, 17, 8, 0] {
                    let mut now = 1000;
                    while now < 1600 {
                        let at = g.at(now);
                        assert!(at.is_finite() && at == g.at(now), "omega {omega} distance {distance} at {now}");
                        now += if step == 0 { 1 + gaps.within(0., 60.) as u64 } else { step };
                    }
                }
                assert_eq!((g.at(1600), g.moving(1600)), (distance, false), "omega {omega} distance {distance}");
            }
        }
    }

    #[test]
    fn overshoot_scales_with_distance() {
        for omega in [CARET, SCROLL] {
            for distance in (1..=1440).step_by(7).map(|d| d as f32).flat_map(|d| [d, -d]) {
                let mut g = Glide::default();
                g.snap(0.);
                g.aim(distance, 0, 720., omega, damping(distance.abs(), 36., 720.));
                let past = (0..600).map(|t| (g.at(t) - distance) * distance.signum()).fold(0., f32::max);
                let travel = distance.abs().min(720.);
                match travel <= 36. {
                    true => assert!(past < 1e-3, "{distance}: no bounce, {past} past"),
                    false => assert!(past <= travel * 0.04 + 0.01, "{distance}: {past} past"),
                }
                if travel >= 720. {
                    assert!(past >= travel * 0.03, "a page's bounce shows: {past}");
                }
            }
        }
    }

    #[test]
    fn retarget_keeps_speed_toward_its_place_only() {
        for after in [8, 20, 40, 80] {
            for to in [0., 360., 900.] {
                let mut g = glide(0., 720., SCROLL, damping(720., 36., 720.));
                let before = g.state(1000 + after);
                g.aim(to, 1000 + after, f32::MAX, SCROLL, damping((to - before.0).abs(), 36., 720.));
                let now = g.state(1000 + after);
                assert!((now.0 - before.0).abs() < 1e-3, "{after} ms, to {to}: no jump");
                // Toward its place: kept, capped; away: dropped.
                let toward = before.1 * (to - before.0) > 0.;
                let most = SCROLL * (to - before.0).abs();
                let want = if toward { before.1.clamp(-most, most) } else { 0. };
                assert!((now.1 - want).abs() < 0.5, "{after} ms, to {to}");
                // Its own place, never an earlier aim's.
                assert_eq!(g.at(3000), to);
            }
        }
    }

    #[test]
    fn far_reversal_bounds_inherited_speed() {
        let mut g = Glide::default();
        g.snap(0.);
        let mut to = 0.;
        for n in 0..10u64 {
            to = if n % 2 == 0 { 108_000. } else { 0. };
            let now = 1000 + n * 25;
            g.aim(to, now, 720., SCROLL, FAR);
            assert!((g.at(now) - to).abs() <= 720.01, "restarted within reach");
            for t in now..now + 25 {
                assert!((g.at(t) - to).abs() <= 720. * 1.1, "never flung away: {}", g.at(t));
            }
        }
        assert_eq!((g.at(3000), g.moving(3000)), (to, false));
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
                let mut top = Glide::default();
                top.snap(from);
                top.aim(to, 1000, height, SCROLL, damping((to - from).abs(), 36., height));
                let mut ride = Ride::default();
                ride.snap([0., caret_from]);
                ride.aim([0., caret_to], 1000, 36., view, &Springs::default());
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
        let mut ride = Ride::default();
        ride.snap([0., 0.]);
        ride.aim([0., 360.], 1000, 36., view, &Springs::default());
        let trail = ride.trail(1030, view, size);
        let head = ride.head(1030, view, size);
        assert!(!trail.is_empty() && trail.len() <= 32, "a trail on a 20-line move");
        // Behind the head on its way, faint at the tail, stronger toward the head.
        assert!(trail.iter().all(|([_, y], t)| *y <= head[1] && (0. ..1.).contains(t)));
        assert!(trail.windows(2).all(|w| w[0].1 < w[1].1));
        // Turned back: it follows, then fades away, and nothing more moves.
        ride.aim([0., 0.], 1040, 36., view, &Springs::default());
        assert!(ride.moving(1100));
        assert!(ride.trail(1800, view, size).is_empty() && !ride.moving(1800));
        // At rest past the view's edge (scrolled away): no trail either.
        ride.snap([900., 100.]);
        assert!(ride.trail(1900, view, size).is_empty());
        ride.snap([0., 0.]);
        // A character's step: no trail at all.
        ride.aim([7., 0.], 2000, 36., view, &Springs::default());
        assert!((2000..2300).all(|now| ride.trail(now, view, size).is_empty()));
    }

    #[test]
    fn snap_clears_trail() {
        let (view, size) = ([600., 720.], [2., 18.]);
        let mut ride = Ride::default();
        ride.snap([0., 0.]);
        ride.aim([300., 600.], 1000, 36., view, &Springs::default());
        assert!(!ride.trail(1020, view, size).is_empty());
        ride.snap([40., 100.]);
        assert_eq!(ride.head(1020, view, size), [40., 100.]);
        assert!(ride.trail(1020, view, size).is_empty() && !ride.moving(1020));
    }

    #[test]
    fn arbitrary_glides_settle() {
        for seed in 0..200 {
            let mut r = Rng::new(seed);
            let mut g = Glide::default();
            g.snap(0.);
            let mut now = 0;
            for _ in 0..20 {
                now += r.within(0., 200.) as u64;
                let to = r.within(-5000., 5000.);
                match r.one_in(10) {
                    true => g.snap(to),
                    false => {
                        let reach = r.within(36., 2000.);
                        g.aim(to, now, reach, [CARET, SCROLL, TAIL][seed as usize % 3], r.within(FAR, 1.))
                    }
                }
                let (at, speed) = g.state(now + 5);
                assert!(at.is_finite() && speed.is_finite(), "seed {seed}");
            }
            assert_eq!((g.at(now + 1000), g.moving(now + 1000)), (g.to(), false), "seed {seed}");
        }
    }

    #[test]
    fn rapid_retargets_land_calm() {
        // Keys every 8 to 60 ms, both ways, near and far: no bounce past the last place (a
        // jump from rest keeps its own small one), one turn at most after it, settled in a second.
        for seed in 0..500 {
            let mut r = Rng::new(seed);
            let mut g = Glide::default();
            g.snap(0.);
            let (mut now, mut from_rest, mut travel) = (0, true, 0.);
            for _ in 0..(2 + seed as usize % 30) {
                now += r.within(8., 60.) as u64;
                let to = g.to() + r.within(-3000., 3000.) * [0.02, 0.3, 1.][seed as usize % 3];
                let at = g.at(now);
                from_rest = !g.moving(now);
                travel = (to - at).abs().min(720.);
                g.aim(to, now, 720., SCROLL, damping((to - at).abs(), 36., 720.));
            }
            let (to, sign) = (g.to(), (g.to() - g.at(now)).signum());
            let past = (now..now + 1000).map(|t| (g.at(t) - to) * sign).fold(0., f32::max);
            let bound = if from_rest { travel * 0.04 + 0.01 } else { 1e-3 };
            assert!(past <= bound, "seed {seed}: {past} past");
            let turns = (now..now + 1000)
                .map(|t| g.at(t + 1) - g.at(t))
                .filter(|d| d.abs() > 1e-4)
                .collect::<Vec<_>>()
                .windows(2)
                .filter(|w| w[0].signum() != w[1].signum())
                .count();
            assert!(turns <= 1, "seed {seed}: {turns} turns");
            assert!(!g.moving(now + 1000), "seed {seed}");
        }
    }

    #[test]
    fn a_held_key_never_goes_back() {
        // Same way every 8 to 60 ms (a held key, ⌘↓ again and again): each frame at or past the last.
        for seed in 0..300 {
            let mut r = Rng::new(seed);
            let mut g = Glide::default();
            g.snap(0.);
            let (mut now, mut last) = (0, 0.);
            for _ in 0..40 {
                let next = now + r.within(8., 60.) as u64;
                for t in now..next {
                    assert!(g.at(t) >= last - 1e-3, "seed {seed} at {t}");
                    last = g.at(t);
                }
                now = next;
                let to = g.to() + r.within(1., [20., 400., 2000.][seed as usize % 3]);
                g.aim(to, now, 720., SCROLL, damping(to - g.at(now), 36., 720.));
            }
            for t in now..now + 1000 {
                assert!(g.at(t) >= last - 1e-3 && g.at(t) <= g.to() + 1e-3, "seed {seed} at {t}");
                last = g.at(t);
            }
        }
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
                    false => ride.aim(to, now, 36., view, &Springs::default()),
                }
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
        assert_eq!(Springs::tuned([None; 5]), Springs::default());
        let tuned = Springs::tuned([Some(90.), Some(1e9), Some(0.), Some(f32::NAN), Some(-1.)]);
        assert_eq!(tuned, Springs { caret: 90., scroll: 200., tail: 5., far: FAR, trail: 0. });
        assert_eq!(Springs::tuned([None, None, None, Some(0.1), Some(2.)]).far, 0.3);
        assert_eq!(Springs::tuned([None, None, None, Some(0.1), Some(2.)]).trail, 1.);
        // A tuned far damping is a far move's; near ones stay critical.
        let soft = Springs::tuned([None, None, None, Some(0.5), None]);
        assert_eq!((soft.damping(800., 36., 800.), soft.damping(18., 36., 800.)), (0.5, 1.));
        // Every spring a setting may make still settles, at either end of its range.
        for omega in [*OMEGA.start(), *OMEGA.end()] {
            for zeta in [*DAMPING.start(), *DAMPING.end()] {
                let g = glide(0., 720., omega, zeta);
                assert!(!g.moving(1000 + 10_000), "omega {omega}, zeta {zeta}");
            }
        }
    }
}
