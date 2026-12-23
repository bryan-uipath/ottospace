//! What a saved window layout plays round each window it kept: two bolts race along its border from one
//! corner to the far one, leaving it lit; where they meet it flashes, then fades. Pure: the shell keeps
//! the clock and draws. Under Reduce Motion (`calm`): a lit border that fades.

use crate::seal::{ease_out, part};

/// The bolts have met by then; the border fades from `HELD_MS` to `END_MS`.
const RUN_MS: f32 = 380.;
const HELD_MS: f32 = 520.;
pub const END_MS: f32 = 950.;
/// How long each jag of a bolt stands, how far apart its points are and how far they stray, in points.
const JAG_MS: f32 = 35.;
const STEP: f32 = 14.;
const STRAY: f32 = 9.;
/// A bolt's length, as a share of its half of the border.
const TAIL: f32 = 0.3;

pub type Point = (f32, f32);

/// Every part at one moment, in points from the window's top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// The border behind each bolt, as a line.
    pub lit: [Vec<Point>; 2],
    pub bolts: [Vec<Point>; 2],
    /// How much of the border shows, and of the flash.
    pub alpha: f32,
    pub flash: f32,
}

/// `along` (0 to 1) the border of a `w` by `h` window from its top left to its bottom right, over its top
/// and right side, or (`under`) its left side and bottom.
fn on_border(w: f32, h: f32, along: f32, under: bool) -> Point {
    let far = along.clamp(0., 1.) * (w + h);
    match (under, far <= if under { h } else { w }) {
        (false, true) => (far, 0.),
        (false, false) => (w, far - w),
        (true, true) => (0., far),
        (true, false) => (far - h, h),
    }
}

/// -1 to 1, the same for the same `n`.
fn stray(n: u32) -> f32 {
    let mixed = n.wrapping_mul(0x9E37_79B9) ^ (n.wrapping_mul(0x85EB_CA6B) >> 13);
    (mixed.wrapping_mul(0xC2B2_AE35) >> 16) as f32 / 32_767.5 - 1.
}

/// `t` ms in, round a window `w` by `h`. None: over.
pub fn frame(t: f32, (w, h): (f32, f32), calm: bool) -> Option<Frame> {
    if !(0. ..END_MS).contains(&t) || w + h <= 0. {
        return None;
    }
    let alpha = 1. - part(t, HELD_MS, END_MS);
    let head = if calm { 1. } else { ease_out(part(t, 0., RUN_MS)) };
    let corner = |under: bool| if under { h } else { w } / (w + h);
    let lit = [false, true].map(|under| {
        let mut line = vec![on_border(w, h, 0., under)];
        line.extend((head > corner(under)).then(|| on_border(w, h, corner(under), under)));
        line.push(on_border(w, h, head, under));
        line
    });
    let bolts = [false, true].map(|under| {
        if calm || t >= HELD_MS {
            return Vec::new();
        }
        // Met, their tails catch up.
        let tail = (head - TAIL * (1. - part(t, RUN_MS * 0.6, HELD_MS))).max(0.);
        let steps = (((head - tail) * (w + h) / STEP).ceil() as u32).max(1);
        let jag = (t / JAG_MS) as u32 * 997 + u32::from(under) * 7919;
        let point = |i: u32| {
            let (x, y) = on_border(w, h, tail + (head - tail) * i as f32 / steps as f32, under);
            // Its ends stay on the border.
            let off = if i == 0 || i == steps { 0. } else { STRAY };
            (x + off * stray(jag + i * 2), y + off * stray(jag + i * 2 + 1))
        };
        (0..=steps).map(point).collect()
    });
    let flash = if calm { 0. } else { part(t, RUN_MS * 0.7, RUN_MS) * (1. - part(t, RUN_MS, HELD_MS + 120.)) };
    Some(Frame { lit, bolts, alpha, flash })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (800., 600.);

    #[test]
    fn two_bolts_light_the_border_meet_flash_and_fade() {
        let at = |t: f32| frame(t, SIZE, false).expect("playing");
        assert_eq!((at(0.).lit[0].last(), at(0.).flash), (Some(&(0., 0.)), 0.));
        assert!(at(100.).bolts.iter().all(|bolt| bolt.len() > 5));
        // Met at the far corner, each by its own way round.
        for (lit, corner) in at(RUN_MS).lit.iter().zip([(800., 0.), (0., 600.)]) {
            assert_eq!(lit[2], (800., 600.));
            assert!((lit[1].0 - corner.0).hypot(lit[1].1 - corner.1) < 0.01);
        }
        assert_eq!((at(RUN_MS).flash, at(RUN_MS).alpha), (1., 1.));
        assert!(at(END_MS - 1.).alpha < 0.01 && at(HELD_MS).bolts[0].is_empty());
        assert_eq!(
            (frame(END_MS, SIZE, false), frame(f32::NAN, SIZE, false), frame(1., (0., 0.), false)),
            (None, None, None)
        );
    }

    #[test]
    fn a_bolt_keeps_to_the_border() {
        for t in (0..END_MS as u32).step_by(7) {
            for (x, y) in frame(t as f32, SIZE, false).expect("playing").bolts.concat() {
                let (dx, dy) = (x.abs().min((x - SIZE.0).abs()), y.abs().min((y - SIZE.1).abs()));
                assert!(dx.min(dy) <= STRAY + 0.1, "{t}: {x} {y}");
            }
        }
    }

    #[test]
    fn under_reduce_motion_nothing_moves() {
        let at = |t: f32| frame(t, SIZE, true).expect("playing");
        assert_eq!(at(0.).lit, at(900.).lit);
        assert!(at(0.).bolts.concat().is_empty() && at(200.).flash == 0. && at(900.).alpha < at(600.).alpha);
    }
}
