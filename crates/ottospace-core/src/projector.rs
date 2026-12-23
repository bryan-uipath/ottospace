//! The side rail's projector: while an app's layout panel is open, light from the app's icon shows where each
//! of its windows would go, at full size. Pure: where each beam falls, and how it comes on.
//! Design: `docs/ai/side-rail/layouts.md`.

use crate::ax::Frame;
use crate::seal::keys;

/// How long it takes to come on.
pub const ON_MS: f32 = 420.;

/// How bright it is, `x` of the way on: it flickers, as a lamp does.
pub fn alpha(x: f32) -> f32 {
    keys(x, &[(0., 0.), (0.18, 0.7), (0.3, 0.25), (0.48, 0.9), (0.6, 0.6), (1., 1.)])
}

/// The two corners of `on` that a beam from `lamp` passes: the widest apart, seen from there.
pub fn beam(lamp: (f64, f64), on: Frame) -> [(f64, f64); 2] {
    let corners = [(on.x, on.y), (on.x, on.y + on.h), (on.x + on.w, on.y), (on.x + on.w, on.y + on.h)];
    // Turned from the middle of the place, so that no corner is behind.
    let (mx, my) = (on.x + on.w / 2. - lamp.0, on.y + on.h / 2. - lamp.1);
    let turn = |(x, y): (f64, f64)| {
        let (x, y) = (x - lamp.0, y - lamp.1);
        (mx * y - my * x).atan2(mx * x + my * y)
    };
    let far = |a: (f64, f64), b: (f64, f64), left: bool| if (turn(b) < turn(a)) == left { b } else { a };
    [true, false].map(|left| corners.into_iter().reduce(|a, b| far(a, b, left)).unwrap_or(lamp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_beam_passes_the_corners_widest_apart_from_either_side() {
        let on = Frame::new(0., 0., 100., 100.);
        // Level with it: its near edge. From over it: the near top corner's opposite ones.
        assert_eq!(beam((200., 50.), on), [(100., 100.), (100., 0.)]);
        assert_eq!(beam((-100., 50.), on), [(0., 0.), (0., 100.)]);
        assert_eq!(beam((200., -100.), on), [(100., 100.), (0., 0.)]);
    }

    #[test]
    fn it_flickers_on_and_stays() {
        assert_eq!((alpha(0.), alpha(1.), alpha(2.)), (0., 1., 1.));
        assert!(alpha(0.3) < alpha(0.18));
    }
}
