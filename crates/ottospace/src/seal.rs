//! The seal in the shell: the user's Done (`Effect::Seal`) and an answered decision, drawn over what
//! is on show now. Where each part is at a moment is the core's (`ottospace_core::seal::frame`);
//! this keeps the clock, draws, and asks for frames only while it plays. It takes no click.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Hsla, PathBuilder, Pixels, Window, canvas, div, fill, point, prelude::*, px};
use ottospace_core::model::{Owner, PaneId};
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
const GROUND: f32 = 44.;
/// A piece of confetti, in points.
const PIECE: (f32, f32) = (7., 4.);

/// One playing: the task done (none: a decision answered), how long it lasts (ms) and its
/// clock from its first frame, where, and the workspace it is over: another shown, it ends.
struct Sealing {
    task: Option<TaskId>,
    lasts: f32,
    clock: Clock,
    at: Bounds<Pixels>,
    over: Owner,
}

/// The seals playing (a Done's, an answer's: neither ends the other), and the frames it asked for (`counts`, test runs).
#[derive(Default)]
pub(crate) struct Seals {
    now: Vec<Sealing>,
    pub(crate) frames: u64,
    /// Of those, the frames with confetti: none under Reduce Motion.
    pub(crate) confetti_frames: u64,
}

impl Workspace {
    /// The user's Done: over its conversation as last drawn, or, its workspace `closed`, all the panes.
    pub(crate) fn seal_start(&mut self, task: TaskId, closed: bool) {
        let at = if closed { Some(self.zooming.area.get()) } else { self.controls.bounds("talk") };
        self.seal_over(Some(task), at);
    }

    /// A Decisions card was answered: over the card's pane, the next card under it already taking
    /// keys. None under Reduce Motion: the next card is there at once.
    pub(crate) fn card_seal_start(&mut self, pane: PaneId) {
        if crate::dial::calm() {
            return crate::motion::gave_up(Anim::Answer, None, Why::ReduceMotion);
        }
        self.seal_over(None, self.controls.bounds(&format!("pane:{pane}")));
    }

    fn seal_over(&mut self, task: Option<TaskId>, at: Option<Bounds<Pixels>>) {
        let over = self.model.space().clone();
        let Some(at) = at else { return };
        self.seals.now.retain(|playing| playing.task.is_some() != task.is_some());
        let (done, lasts) = (task.is_some(), seal::lasts(task.is_some(), crate::dial::calm()));
        let over_ms = Duration::from_secs_f32(lasts / 1000.);
        let clock = Clock::new(if done { Anim::Done } else { Anim::Answer }, None, over_ms).fades();
        self.seals.now.push(Sealing { task, lasts, clock, at, over });
    }

    /// The seals' frame now, over everything; none at rest. Asks for the next while one plays.
    pub(crate) fn render_seal(&mut self, window: &mut Window) -> Vec<AnyElement> {
        let mut drawn = Vec::new();
        let Seals { now, frames, confetti_frames } = &mut self.seals;
        let model = &self.model;
        now.retain_mut(|sealing| {
            // Its clock starts at its first frame: a slow one (a workspace closing) uses up none of it.
            if !sealing.clock.playing() {
                sealing.clock.begin(Instant::now());
            }
            let (task, at) = (sealing.task, sealing.at);
            // Undone, opened again (`Model::seal_plays`), or another workspace shown: it stops at once.
            let plays = sealing.over == *model.space() && task.is_none_or(|task| model.seal_plays(task));
            let share = if plays { sealing.clock.frame(window) } else { None };
            let Some(share) = share else { return false };
            let Some(frame) = seal::frame(share * sealing.lasts, task.is_some(), crate::dial::calm()) else {
                // Reduce Motion turned on past its shorter end.
                sealing.clock.stop(Why::ReduceMotion);
                return false;
            };
            *frames += 1;
            *confetti_frames += u64::from(!frame.confetti.is_empty());
            let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
                paint_seal(&frame, bounds, window)
            };
            let layer = div().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height);
            drawn.push(layer.child(canvas(|_, _, _| {}, paint).absolute().size_full()).into_any_element());
            true
        });
        drawn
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
