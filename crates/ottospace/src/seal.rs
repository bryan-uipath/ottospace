//! The seal in the shell: the user's Done (`Effect::Seal`), drawn over what is on show now. Where each part is at a moment is the core's (`ottospace_core::seal::frame`);
//! this keeps the clock, draws, and asks for frames only while it plays. It takes no click.

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Background, Bounds, BoxShadow, ContentMask, Corners, Hsla, PathBuilder, Pixels, Point, Rgba, Window,
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size,
};
use ottospace_core::model::Owner;
use ottospace_core::motion::{Anim, Why};
use ottospace_core::seal::{self, Frame, Piece, Style};
use ottospace_core::tasks::TaskId;
use ottospace_core::theme;

use crate::Workspace;
use crate::dial::{arc, colour, disc, stroke};
use crate::motion::Clock;

/// The ring's radius at rest, and the dark disc under it that keeps the ✓ clear of what it is over.
const RING: f32 = 28.;
const GROUND: f32 = 44.;
/// The sun's radius; the horizon under the middle, and how deep the grid goes from it.
const SUN_R: f32 = 34.;
const HORIZON: f32 = 22.;
const GRID_DEEP: f32 = 30.;
const PINK: u32 = 0xff2e97;
const CYAN: u32 = 0x22e6ff;
const VIOLET: u32 = 0xa45cff;
const SUN: u32 = 0xffb03a;
const YELLOW: u32 = 0xffd23f;
const CORAL: u32 = 0xff5e6c;

/// One playing: the task done, how it looks, how long it lasts (ms) and its clock from its first frame, where,
/// and the workspace it is over: another shown, it ends.
struct Sealing {
    task: TaskId,
    style: Style,
    lasts: f32,
    clock: Clock,
    at: Bounds<Pixels>,
    over: Owner,
}

/// The seal playing, and the frames it asked for (`counts`, test runs).
#[derive(Default)]
pub(crate) struct Seals {
    now: Option<Sealing>,
    pub(crate) frames: u64,
    /// Of those, the frames with confetti: none under Reduce Motion.
    pub(crate) confetti_frames: u64,
}

impl Workspace {
    /// The user's Done: over its conversation as last drawn, or, its workspace `closed`, all the panes.
    pub(crate) fn seal_start(&mut self, task: TaskId, closed: bool) {
        let at = if closed { Some(self.zooming.area.get()) } else { self.controls.bounds("talk") };
        let over = self.model.space().clone();
        let Some(at) = at else { return };
        let lasts = seal::lasts(crate::dial::calm());
        let clock = Clock::new(Anim::Done, None, Duration::from_secs_f32(lasts / 1000.)).fades();
        self.seals.now = Some(Sealing { task, style: crate::config::live().done_style, lasts, clock, at, over });
    }

    /// The seal's frame now, over everything; none at rest. Asks for the next while it plays.
    pub(crate) fn render_seal(&mut self, window: &mut Window) -> Option<AnyElement> {
        let sealing = self.seals.now.as_mut()?;
        // Its clock starts at its first frame: a slow one (a workspace closing) uses up none of it.
        if !sealing.clock.playing() {
            sealing.clock.begin(Instant::now());
        }
        let (at, style) = (sealing.at, sealing.style);
        // Undone, opened again (`Model::seal_plays`), or another workspace shown: it stops at once.
        let plays = sealing.over == *self.model.space() && self.model.seal_plays(sealing.task);
        let share = if plays { sealing.clock.frame(window) } else { None };
        let Some(share) = share else {
            self.seals.now = None;
            return None;
        };
        let Some(frame) = seal::frame(share * sealing.lasts, crate::dial::calm(), style) else {
            // Reduce Motion turned on past its shorter end.
            sealing.clock.stop(Why::ReduceMotion);
            self.seals.now = None;
            return None;
        };
        self.seals.frames += 1;
        self.seals.confetti_frames += u64::from(!frame.confetti.is_empty());
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            paint_seal(&frame, style, bounds, window)
        };
        let layer = div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height);
        Some(layer.child(canvas(|_, _, _| {}, paint).absolute().size_full()).into_any_element())
    }
}

/// The ground lifting off, the grid, the ring or the sun, the ✓ as far as it has got, the confetti.
fn paint_seal(frame: &Frame, style: Style, bounds: Bounds<Pixels>, window: &mut Window) {
    let (c, ground) = (bounds.center(), colour(theme::BACKGROUND));
    if frame.veil > 0. {
        window.paint_quad(fill(bounds, ground.opacity(frame.veil)));
    }
    if frame.alpha > 0. {
        disc(window, c, GROUND * frame.ring, ground.opacity(0.85 * frame.alpha));
    }
    if frame.grid > 0. {
        paint_grid(frame, c, window);
    }
    if frame.alpha > 0. {
        match style {
            Style::Sunset => paint_sun(frame, c, window),
            Style::Neon | Style::Hybrid => paint_ring(frame, c, window),
        }
        paint_tick(frame, c, if style == Style::Sunset { theme::TEXT } else { CYAN }, window);
    }
    for (n, piece) in frame.confetti.iter().enumerate() {
        paint_piece(n, piece, c, window);
    }
}

/// `path` as a neon tube: a wide dim stroke either side of a thin bright one.
fn neon(window: &mut Window, width: f32, hue: Hsla, path: impl Fn(f32) -> PathBuilder) {
    for (wider, alpha) in [(8., 0.1), (4., 0.2), (0., 1.)] {
        stroke(window, path(width + wider), hue.opacity(alpha * hue.a));
    }
}

/// A band of colour from `from` to `to` along `angle` (degrees: 90 rightwards, 180 down).
fn blend(angle: f32, from: Hsla, to: Hsla) -> Background {
    linear_gradient(angle, linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

/// The ring, orange at its top through pink to violet at its foot, its light round it.
fn paint_ring(frame: &Frame, c: Point<Pixels>, window: &mut Window) {
    let (r, alpha) = (RING * frame.ring, frame.alpha);
    let shade = BoxShadow {
        color: colour(PINK).opacity(0.45 * alpha),
        offset: point(px(0.), px(0.)),
        blur_radius: px(14.),
        spread_radius: px(1.),
    };
    let round = Bounds::centered_at(c, size(px(r * 2.), px(r * 2.)));
    window.paint_shadows(round, Corners::all(px(r)), &[shade]);
    disc(window, c, r, colour(theme::BACKGROUND).opacity(alpha));
    let (top, middle, foot) = (colour(SUN).opacity(alpha), colour(PINK).opacity(alpha), colour(VIOLET).opacity(alpha));
    // Angles from straight up: the upper half, then the lower.
    let halves = [(-PI / 2., blend(180., top, middle)), (PI / 2., blend(180., middle, foot))];
    for (from, hue) in halves {
        if let Ok(path) = arc(3., c, r, from, PI).build() {
            window.paint_path(path, hue);
        }
    }
}

/// The sun, yellow to pink, up from behind the horizon; its foot in ever thinner bands.
fn paint_sun(frame: &Frame, c: Point<Pixels>, window: &mut Window) {
    let sunk = (1. - frame.sun) * 26.;
    let glow = BoxShadow {
        color: colour(PINK).opacity(0.4 * frame.alpha),
        offset: point(px(0.), px(0.)),
        blur_radius: px(18.),
        spread_radius: px(0.),
    };
    let horizon = c.y + px(HORIZON);
    let above = Bounds::from_corners(point(c.x - px(80.), c.y - px(80.)), point(c.x + px(80.), horizon));
    window.with_content_mask(Some(ContentMask { bounds: above }), |window| {
        let middle = c + point(px(0.), px(sunk));
        let round = Bounds::centered_at(middle, size(px(SUN_R * 2.), px(SUN_R * 2.)));
        window.paint_shadows(round, Corners::all(px(SUN_R)), &[glow]);
        // From the sun's middle, in points: whole to just under it, then bands with gaps between.
        let bands = [(-SUN_R, 2.), (4., 9.), (12., 16.), (19.5, 22.5), (26.5, 29.)];
        for (top, foot) in bands {
            let steps = 24;
            let edge = |i: usize, side: f32| {
                let y: f32 = top + (foot - top) * i as f32 / steps as f32;
                middle + point(px(side * (SUN_R * SUN_R - y * y).max(0.).sqrt()), px(y))
            };
            let mut path = PathBuilder::fill();
            path.move_to(edge(0, -1.));
            (0..=steps).for_each(|i| path.line_to(edge(i, 1.)));
            (0..=steps).rev().for_each(|i| path.line_to(edge(i, -1.)));
            path.close();
            let hue = |y: f32| {
                let down = (y + SUN_R) / (SUN_R * 2.);
                let (a, b, at) = if down < 0.5 { (YELLOW, CORAL, down * 2.) } else { (CORAL, PINK, down * 2. - 1.) };
                mixed(a, b, at).opacity(frame.alpha)
            };
            if let Ok(path) = path.build() {
                window.paint_path(path, blend(180., hue(top), hue(foot)));
            }
        }
    });
}

/// The grid: a bright horizon, lines running toward the user under it, others spreading from it.
fn paint_grid(frame: &Frame, c: Point<Pixels>, window: &mut Window) {
    let alpha = frame.grid * 0.75;
    let at = |x: f32, y: f32| c + point(px(x), px(HORIZON + y));
    // A level line, clear at both ends.
    let level = |y: f32, half: f32, tall: f32, hue: Hsla, window: &mut Window| {
        let (none, y) = (hue.opacity(0.), y - tall / 2.);
        window.paint_quad(fill(Bounds::from_corners(at(-half, y), at(0., y + tall)), blend(90., none, hue)));
        window.paint_quad(fill(Bounds::from_corners(at(0., y), at(half, y + tall)), blend(90., hue, none)));
    };
    for i in -7..=7 {
        let i = i as f32;
        let hue = colour(PINK).opacity(alpha * (1. - i.abs() / 9.));
        let mut path = PathBuilder::stroke(px(1.));
        path.move_to(at(i * 11., 0.));
        path.line_to(at(i * 26., GRID_DEEP));
        if let Ok(path) = path.build() {
            window.paint_path(path, blend(180., hue, hue.opacity(0.)));
        }
    }
    for i in 0..5 {
        let near = ((i as f32 + frame.run) % 5.) / 5.;
        level(GRID_DEEP * near * near, 140., 1., colour(VIOLET).opacity(alpha * (1. - near)), window);
    }
    level(0., 125., 6., colour(CYAN).opacity(alpha * 0.15), window);
    level(0., 125., 1.5, colour(CYAN).opacity(alpha), window);
}

/// The ✓: two strokes, drawn along their length.
fn paint_tick(frame: &Frame, c: Point<Pixels>, hue: u32, window: &mut Window) {
    let scale = frame.ring * 1.25;
    let pts = [(-10., 1.), (-3., 8.), (10., -7.)].map(|(x, y): (f32, f32)| c + point(px(x * scale), px(y * scale)));
    let lengths = [dist(pts[0], pts[1]), dist(pts[1], pts[2])];
    if frame.tick <= 0. {
        return;
    }
    neon(window, 4., colour(hue).opacity(frame.alpha), |width| {
        let mut left = frame.tick * (lengths[0] + lengths[1]);
        let mut tick = PathBuilder::stroke(px(width));
        tick.move_to(pts[0]);
        for (i, len) in lengths.iter().enumerate() {
            if left <= 0. {
                break;
            }
            let along = (left / len).min(1.);
            let (a, b) = (pts[i], pts[i + 1]);
            tick.line_to(a + point((b.x - a.x) * along, (b.y - a.y) * along));
            left -= len;
        }
        tick
    });
}

/// Piece `n`: a triangle's outline, a bar or a square's outline, in neon.
fn paint_piece(n: usize, piece: &Piece, c: Point<Pixels>, window: &mut Window) {
    let hue = colour([PINK, CYAN, VIOLET, SUN][n % 4]).opacity(piece.alpha);
    let shape: &[(f32, f32)] = match n % 3 {
        0 => &[(0., -4.6), (4.2, 3.), (-4.2, 3.), (0., -4.6)],
        1 => &[(-4., 0.), (4., 0.)],
        _ => &[(-3., -3.), (3., -3.), (3., 3.), (-3., 3.), (-3., -3.)],
    };
    let (sin, cos) = piece.turn.sin_cos();
    let at = |(x, y): (f32, f32)| c + point(px(piece.dx + x * cos - y * sin), px(piece.dy + x * sin + y * cos));
    neon(window, if n % 3 == 1 { 2.6 } else { 1.5 }, hue, |width| {
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(at(shape[0]));
        shape[1..].iter().for_each(|corner| path.line_to(at(*corner)));
        path
    });
}

/// `at` of the way from colour `a` to `b`, by channel: by hue, orange to pink would pass red's end.
fn mixed(a: u32, b: u32, at: f32) -> Hsla {
    let (a, b) = (rgb(a), rgb(b));
    let way = |a: f32, b: f32| a + (b - a) * at;
    Rgba { r: way(a.r, b.r), g: way(a.g, b.g), b: way(a.b, b.b), a: 1. }.into()
}

fn dist(a: gpui::Point<Pixels>, b: gpui::Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(b.x - a.x), f32::from(b.y - a.y));
    (dx * dx + dy * dy).sqrt()
}
