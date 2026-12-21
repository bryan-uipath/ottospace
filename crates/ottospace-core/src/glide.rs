//! The editor's motion (`editor`): where its drawn caret and view are on their way to the place the
//! model already moved them to, on a damped spring. The shell keeps the clock and draws
//! (`viewer.rs`); under Reduce Motion it snaps. Design: `docs/ai/editor/plan.md`.

/// The caret's spring and the view's, in radians a second: stiffer is snappier.
pub const CARET: f32 = 60.;
pub const SCROLL: f32 = 45.;
/// Damping of a far move: a touch under critical, so it lands with a small bounce (about 3% of the
/// distance, under a line or two once a long jump starts a page short). Near moves: critical.
pub const FAR: f32 = 0.72;

/// Room kept beside the caret when the view follows it sideways, in points.
pub const MARGIN: f32 = 32.;

/// At rest within this many points, and slower than `REST_SPEED` points a second: no more frames.
const REST: f32 = 0.5;
const REST_SPEED: f32 = 10.;

/// How damped a move of `distance` is: critical (1, no bounce) up to `near`, easing to `FAR` at
/// `far` and beyond.
pub fn damping(distance: f32, near: f32, far: f32) -> f32 {
    let t = ((distance - near) / (far - near).max(1.)).clamp(0., 1.);
    1. - (1. - FAR) * t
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

    /// Toward `to` from where it is drawn at `now`, keeping its speed (a new aim mid-way bends the
    /// motion, never restarts or queues it). Further than `reach`: from `reach` short of it, so a
    /// long jump shows its direction without racing through the lines between.
    pub fn aim(&mut self, to: f32, now: u64, reach: f32, omega: f32, zeta: f32) {
        let (from, velocity) = if self.resting(now) { (self.at(now), 0.) } else { self.state(now) };
        let from = if (to - from).abs() > reach { to - reach.copysign(to - from) } else { from };
        *self = Glide { from, velocity, to, since: now, omega, zeta };
    }

    /// There at once: typing, a drag, Reduce Motion.
    pub fn snap(&mut self, to: f32) {
        *self = Glide { from: to, to, ..Glide::default() };
    }
}

/// Where a view `width` wide, its left edge at `left`, goes so the caret at `at` (points from the
/// text's start) shows `MARGIN` from either edge: unmoved while it does; never left of the start.
pub fn across(left: f32, width: f32, at: f32) -> f32 {
    let margin = MARGIN.min(width / 4.);
    if at - margin < left {
        (at - margin).max(0.)
    } else if at + margin > left + width {
        at + margin - width
    } else {
        left
    }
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
        // Turned back: it carries on a little first, then comes back.
        g.aim(0., 1030, f32::MAX, SCROLL, 1.);
        assert!(g.at(1035) > at, "kept going");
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
}
