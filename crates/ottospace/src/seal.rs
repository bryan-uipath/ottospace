//! The seal in the shell: the user's Done (`Effect::Seal`), drawn over what is on show now. Where each part is at a moment is the core's (`ottospace_core::seal::frame`);
//! this keeps the clock, draws, and asks for frames only while it plays. It takes no click.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Hsla, PathBuilder, Pixels, Window, canvas, div, fill, point, prelude::*, px};
use ottospace_core::model::Owner;
use ottospace_core::motion::{Anim, Why};
use ottospace_core::seal::{self, Frame};
use ottospace_core::tasks::TaskId;
use ottospace_core::theme;

use crate::Workspace;
use crate::city::fill_face;
use crate::dial::{arc, colour, disc, stroke};
use crate::finish::DONE;
use crate::motion::Clock;

/// The ring's radius at rest, and the dark disc under it that keeps the ✓ clear of what it is over.
const RING: f32 = 28.;
pub(crate) const GROUND: f32 = 44.;
/// A piece of confetti, in points.
const PIECE: (f32, f32) = (7., 4.);

/// One playing: the task done, how long it lasts (ms) and its clock from its first frame, where,
/// and the workspace it is over: another shown, it ends.
struct Sealing {
    task: TaskId,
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
        self.seals.now = Some(Sealing { task, lasts, clock, at, over });
    }

    /// The seal's frame now, over everything; none at rest. Asks for the next while it plays.
    pub(crate) fn render_seal(&mut self, window: &mut Window) -> Option<AnyElement> {
        let sealing = self.seals.now.as_mut()?;
        // Its clock starts at its first frame: a slow one (a workspace closing) uses up none of it.
        if !sealing.clock.playing() {
            sealing.clock.begin(Instant::now());
        }
        let at = sealing.at;
        // Undone, opened again (`Model::seal_plays`), or another workspace shown: it stops at once.
        let plays = sealing.over == *self.model.space() && self.model.seal_plays(sealing.task);
        let share = if plays { sealing.clock.frame(window) } else { None };
        let Some(share) = share else {
            self.seals.now = None;
            return None;
        };
        let Some(frame) = seal::frame(share * sealing.lasts, crate::dial::calm()) else {
            // Reduce Motion turned on past its shorter end.
            sealing.clock.stop(Why::ReduceMotion);
            self.seals.now = None;
            return None;
        };
        self.seals.frames += 1;
        self.seals.confetti_frames += u64::from(!frame.confetti.is_empty());
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            paint_seal(&frame, bounds, window)
        };
        let layer = div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height);
        Some(layer.child(canvas(|_, _, _| {}, paint).absolute().size_full()).into_any_element())
    }
}

/// The ground lifting off, the ring and the ✓ drawn as far as it has got, and the confetti.
fn paint_seal(frame: &Frame, bounds: Bounds<Pixels>, window: &mut Window) {
    let (c, green, ground) = (bounds.center(), colour(DONE), colour(theme::BACKGROUND));
    if frame.veil > 0. {
        window.paint_quad(fill(bounds, ground.opacity(frame.veil)));
    }
    if frame.alpha > 0. {
        disc(window, c, GROUND * frame.ring, ground.opacity(0.85 * frame.alpha));
        let ring = arc(3., c, RING * frame.ring, 0., std::f32::consts::TAU);
        stroke(window, ring, green.opacity(frame.alpha));
    }
    // The ✓: two strokes, drawn along their length.
    let scale = frame.ring * 1.25;
    let pts = [(-10., 1.), (-3., 8.), (10., -7.)].map(|(x, y): (f32, f32)| c + point(px(x * scale), px(y * scale)));
    let lengths = [dist(pts[0], pts[1]), dist(pts[1], pts[2])];
    let mut left = frame.tick * (lengths[0] + lengths[1]);
    let mut tick = PathBuilder::stroke(px(4.));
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
    if frame.tick > 0. && frame.alpha > 0. {
        stroke(window, tick, green.opacity(frame.alpha));
    }
    let hues: [Hsla; 4] = [colour(theme::PRIMARY), colour(theme::SNEAK), green, colour(theme::APP)];
    for (n, piece) in frame.confetti.iter().enumerate() {
        let (sin, cos) = piece.turn.sin_cos();
        // It tumbles: seen edge on, then flat again.
        let (w, h) = (PIECE.0 / 2., PIECE.1 / 2. * (piece.turn * 1.7).cos().abs().max(0.25));
        let corner = |x: f32, y: f32| c + point(px(piece.dx + x * cos - y * sin), px(piece.dy + x * sin + y * cos));
        let corners = [corner(-w, -h), corner(w, -h), corner(w, h), corner(-w, h)];
        fill_face(&corners, hues[n % hues.len()].opacity(piece.alpha), window);
    }
}

fn dist(a: gpui::Point<Pixels>, b: gpui::Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(b.x - a.x), f32::from(b.y - a.y));
    (dx * dx + dy * dy).sqrt()
}
