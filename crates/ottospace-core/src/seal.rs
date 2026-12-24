//! What the user's Done plays, the same whether its workspace closes or stays, over a model that
//! has already moved on: what is on show now comes in, a ✓ draws itself over it, a little confetti
//! falls, in one of three synthwave styles. Where each part is `t` ms after the click. Pure: the shell keeps the clock and draws.
//! Under Reduce Motion (`calm`): a still ✓ that fades.

/// What is on show now comes in from the ground over this long.
const VEIL_MS: f32 = 180.;
/// The ✓ has drawn itself by then, holds, and is gone at `MARK_MS`.
const DRAWN_MS: f32 = 240.;
const HELD_MS: f32 = 440.;
const MARK_MS: f32 = 600.;
/// The confetti flies from `BURST_MS`, as the ✓ is drawn, to the end.
const BURST_MS: f32 = 120.;
const END_MS: f32 = 900.;
/// The sunset's and the hybrid's mark is held this much longer: there is more of it to see.
const LINGER_MS: f32 = 80.;
/// The sun is up, and the grid fades from `GRID_FADE_MS` to the end.
const RISEN_MS: f32 = 260.;
const GRID_FADE_MS: f32 = 520.;
/// How many pieces: a small celebration.
const PIECES: usize = 16;

/// How it looks (`done_style`): a neon ring and ✓; a striped sun rising over a neon grid, a ✓ on it;
/// or the neon ring and ✓ on that grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Neon,
    Sunset,
    #[default]
    Hybrid,
}

/// A piece of confetti now: from the ✓'s middle in points, how far it has turned (radians), and
/// how much of it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub dx: f32,
    pub dy: f32,
    pub turn: f32,
    pub alpha: f32,
}

/// Every part at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// How much of the ground still covers what is on show.
    pub veil: f32,
    /// The ring's scale, how much of the ✓ is drawn, and how much of both shows.
    pub ring: f32,
    pub tick: f32,
    pub alpha: f32,
    /// How far up the sun is, how much of the grid shows (none in `Neon`), and how far its lines
    /// have run toward the user, in lines.
    pub sun: f32,
    pub grid: f32,
    pub run: f32,
    pub confetti: Vec<Piece>,
}

/// `at` of the way from `a` to `b`.
fn mix(a: f32, b: f32, at: f32) -> f32 {
    a + (b - a) * at.clamp(0., 1.)
}

/// How far `t` is from `from` to `to`, 0 to 1.
pub(crate) fn part(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}

pub(crate) fn ease_out(x: f32) -> f32 {
    1. - (1. - x).powi(3)
}

/// Through keyframes `(at, value)`, `at` rising from 0 to 1.
pub fn keys(x: f32, frames: &[(f32, f32)]) -> f32 {
    let mut last = frames[0];
    for &(at, value) in frames {
        if x <= at {
            return mix(last.1, value, if at > last.0 { (x - last.0) / (at - last.0) } else { 1. });
        }
        last = (at, value);
    }
    last.1
}

/// Piece `n` of the burst, `x` of the way through: out and up in a fan, slowed by the air, then
/// falling. The same burst each time.
fn piece(n: usize, x: f32) -> Piece {
    // From -1 (left) to 1, the middle ones higher; near and far ones take turns.
    let side = (n as f32 + 0.5) / PIECES as f32 * 2. - 1.;
    let far = [1., 0.62, 0.84, 0.72][n % 4];
    let out = ease_out(x);
    let (dx, up) = (side * 120. * far * out, (96. - 44. * side.abs()) * far * out);
    let turn = (n as f32) * 0.9 + x * if n.is_multiple_of(2) { 5. } else { -5. };
    Piece { dx, dy: 120. * x * x - up, turn, alpha: keys(x, &[(0., 0.), (0.08, 1.), (0.6, 1.), (1., 0.)]) }
}

/// How long it plays, in milliseconds.
pub fn lasts(calm: bool) -> f32 {
    if calm { MARK_MS } else { END_MS }
}

/// The frame `t` ms after the click; `None` once over: at rest, nothing to draw.
pub fn frame(t: f32, calm: bool, style: Style) -> Option<Frame> {
    if !(0. ..lasts(calm)).contains(&t) {
        return None;
    }
    let grid = |alpha: f32| if style == Style::Neon { 0. } else { alpha };
    let linger = if calm { 0. } else { grid(LINGER_MS) };
    let alpha = part(t, 0., 60.).min(1. - part(t, HELD_MS + linger, MARK_MS + linger));
    if calm {
        let still =
            Frame { veil: 0., ring: 1., tick: 1., alpha, sun: 1., grid: grid(alpha), run: 0., confetti: vec![] };
        return Some(still);
    }
    let ring = keys(part(t, 0., DRAWN_MS), &[(0., 0.7), (0.5, 1.06), (1., 1.)]);
    let flown = part(t, BURST_MS, END_MS);
    let confetti = if t >= BURST_MS { (0..PIECES).map(|n| piece(n, flown)).collect() } else { Vec::new() };
    let veil = 1. - ease_out(part(t, 0., VEIL_MS));
    Some(Frame {
        veil,
        ring,
        tick: ease_out(part(t, 40., DRAWN_MS)),
        alpha,
        sun: ease_out(part(t, 0., RISEN_MS)),
        grid: grid(part(t, 0., 120.).min(1. - part(t, GRID_FADE_MS, END_MS))),
        run: t / END_MS * 1.6,
        confetti,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: [Style; 3] = [Style::Neon, Style::Sunset, Style::Hybrid];

    #[test]
    fn done_comes_in_ticks_celebrates_once_and_rests() {
        for style in STYLES {
            let at = |t: f32| frame(t, false, style).expect("playing");
            // The click: the ground, no ✓ yet. What is on show is there by 180 ms.
            assert_eq!((at(0.).veil, at(0.).tick, at(0.).alpha, at(0.).confetti.len()), (1., 0., 0., 0));
            assert_eq!((at(0.).sun, at(0.).grid, at(VEIL_MS).veil), (0., 0., 0.));
            // The ✓ draws, holds, fades.
            assert!(at(100.).tick > 0. && at(100.).tick < 1.);
            assert_eq!((at(300.).tick, at(300.).ring, at(300.).alpha, at(300.).sun), (1., 1., 1., 1.));
            assert_eq!(at(MARK_MS + LINGER_MS).alpha, 0.);
            // The grid is the sunset's and the hybrid's, gone by the last frame.
            assert_eq!(at(300.).grid, if style == Style::Neon { 0. } else { 1. });
            assert!(at(END_MS - 1.).grid < 0.01);
            // One burst: up at first, below where it left at the end, gone before the last frame.
            assert_eq!(at(200.).confetti.len(), PIECES);
            assert!(at(300.).confetti.iter().all(|p| p.dy < 0. && p.alpha == 1.));
            assert!(at(END_MS - 1.).confetti.iter().all(|p| p.dy > 0. && p.alpha < 0.01));
            assert!(at(300.).confetti.iter().all(|p| p.dx.abs() < 130. && p.dy > -130.), "small");
            assert_eq!(frame(END_MS, false, style), None, "at rest");
            assert_eq!((frame(-1., false, style), frame(f32::NAN, false, style)), (None, None));
        }
    }

    #[test]
    fn each_part_moves_by_small_steps_and_the_veil_only_lifts() {
        for style in STYLES {
            let mut last = frame(0., false, style).expect("playing");
            for t in (4..END_MS as u32).step_by(4) {
                let now = frame(t as f32, false, style).expect("playing");
                assert!(now.veil <= last.veil && now.tick >= last.tick && now.sun >= last.sun, "{t}");
                assert!((now.alpha - last.alpha).abs() < 0.1 && (now.ring - last.ring).abs() < 0.05, "{t}");
                assert!((now.grid - last.grid).abs() < 0.05 && now.run > last.run, "{t}");
                for (a, b) in last.confetti.iter().zip(&now.confetti) {
                    assert!((a.dx - b.dx).abs() < 3. && (a.dy - b.dy).abs() < 3., "{t}: {a:?} {b:?}");
                }
                last = now;
            }
        }
    }

    #[test]
    fn reduce_motion_has_a_still_tick_alone() {
        for style in STYLES {
            for t in [0., 100., 300., 599.] {
                let f = frame(t, true, style).expect("playing");
                assert_eq!((f.veil, f.ring, f.tick, f.sun, f.run, f.confetti.len()), (0., 1., 1., 1., 0., 0), "{t}");
            }
            assert_eq!(frame(MARK_MS, true, style), None);
        }
    }
}
