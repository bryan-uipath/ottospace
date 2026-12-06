//! The centred new-task box in the shell: the dim over the panes, the box, and
//! the ghost that plays when it leaves (`ottospace_core::fly`). ↵ grows it into the drawer, which is
//! already the task's and takes keys under it; any other close fades it. With tabs in panes a new
//! task's box grows into its conversation's pane (`Effect::TaskFill`). The ghost takes no click.

use std::time::Instant;

use gpui::{AnyElement, Bounds, Context, Pixels, Window, div, hsla, prelude::*, px, rgb};
use ottospace_core::{fly, theme};

use crate::{PaneId, Workspace};

/// The box's width at most, and its margin from the panes' edges.
const WIDTH: f32 = 680.;
const MARGIN: f32 = 24.;
/// How dark the dim over the panes is.
const DIM: f32 = 0.45;
/// How long a grow waits for its pane's first frame: past it the box is just gone.
const WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// The box leaving: when it left, since when its ghost plays, where it was drawn, its line, whether it grows, and the pane it
/// grows into (a new task's, `pane_tabs`).
pub(crate) struct Flying {
    left: Instant,
    since: Option<Instant>,
    from: Bounds<Pixels>,
    line: String,
    grow: bool,
    into: Option<PaneId>,
}

/// The ghost playing, if one is, and the frames it asked for (`counts.fly_frames`, test runs; a
/// grow into a pane's `counts.task_fill_frames`).
#[derive(Default)]
pub(crate) struct Fly {
    now: Option<Flying>,
    pub(crate) frames: u64,
    pub(crate) fill_frames: u64,
}

impl Workspace {
    /// Before a step: the open box's bounds, line, and whether it is at an empty place's foot.
    pub(crate) fn fly_before(&self) -> Option<(Bounds<Pixels>, String, bool)> {
        let at = self.model.compose_centred().then(|| self.controls.bounds("new-task-centred")).flatten()?;
        Some((at, self.model.compose_line()?.clone(), self.model.compose_placed()))
    }

    /// After it: the box closed or was put aside. A task it started grows into its pane (`into`);
    /// else ↵ that filed its task grows into the drawer; Esc, ⇧↵, ⌘↵ or a click outside fade. At an
    /// empty place's foot only the grow plays: the place shows a fade blurred. Handed to the drawer
    /// still open (⌃G's editor, the flag off): none.
    pub(crate) fn fly_after(
        &mut self,
        before: Option<(Bounds<Pixels>, String, bool)>,
        entered: bool,
        into: Option<PaneId>,
    ) {
        let Some((from, line, placed)) = before.filter(|_| self.model.compose.is_none()) else { return };
        let grow = into.is_some() || entered && !self.model.drawer_collapsed();
        if placed && into.is_none() {
            return;
        }
        self.fly.now =
            Some(Flying { left: Instant::now(), since: into.is_none().then(Instant::now), from, line, grow, into });
    }

    /// The dim, the centred box over it, and the ghost of one leaving. None at rest with no box.
    pub(crate) fn render_fly(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        // The box at an empty place's foot is the place's own (`home::place_box`).
        if self.model.compose_placed() {
            self.fly.now = None;
            return None;
        }
        if self.model.compose_centred() {
            self.fly.now = None;
            let width = WIDTH.min(w - crate::RAIL - self.drawer_rail_width() - 2. * MARGIN).max(200.);
            let dim = div().absolute().size_full().bg(hsla(0., 0., 0., DIM));
            // Centred over the panes, a little below the middle's top: near where the eye rests.
            let place = div().absolute().top(px(crate::TOP_BAR)).bottom_0().flex().justify_center().items_start();
            let place = place.left(px(crate::RAIL)).right(px(self.drawer_rail_width()));
            let place = place.pt(px((h * 0.4).max(MARGIN))).child(self.render_new_task_centred(px(width).into(), cx));
            return Some(div().absolute().size_full().child(dim).child(place).into_any_element());
        }
        // The box's ✎ marks up: the box is tucked away to a line at the bottom that says the keys,
        // clear of the pane's header and its tools.
        // It takes no click: the panes under it are what is marked.
        if self.model.pen_marking() {
            let hint = "Marking up · drag: circle · ⇧ box · ⌥ pen · click: note · ↵ back to the box · Esc cancel";
            let pill = crate::ui::lifted(div()).px_3().py_1().text_xs().text_color(rgb(theme::TEXT)).child(hint);
            let place = div().absolute().bottom(px(crate::STATUS_BAR + 12.)).left_0().right_0().flex().justify_center();
            return Some(place.child(pill).into_any_element());
        }
        let calm = crate::dial::calm();
        let into = self.fly.now.as_ref()?.into;
        let drawn =
            into.and_then(|pane| self.frames.get(&pane)).map(|cell| cell.get()).filter(|b| b.size.width > px(1.));
        let flying = self.fly.now.as_mut()?;
        // A new pane is drawn a frame or more after its step: the fill's clock starts at its first frame.
        let late = flying.left.elapsed() > WAIT;
        match (into, drawn) {
            (Some(_), Some(_)) if flying.since.is_none() && !late => flying.since = Some(Instant::now()),
            // Drawn late (a grow then would pop up after the box is gone), Reduce Motion, or closed
            // mid-way: it ends.
            (Some(_), _) if flying.since.is_none() && (late || calm) => {
                self.fly.now = None;
                return None;
            }
            (Some(_), None) if flying.since.is_some() => {
                self.fly.now = None;
                return None;
            }
            _ => {}
        }
        let flying = self.fly.now.as_ref()?;
        // Until the pane is drawn, nothing: a ghost held where the box was looks like a box left open.
        if flying.into.is_some() && flying.since.is_none() {
            window.request_animation_frame();
            return None;
        }
        let t = flying.since.map_or(0., |since| since.elapsed().as_secs_f32() * 1000.);
        let frame = match flying.into {
            Some(_) => fly::fill(t, calm),
            None => fly::frame(t, flying.grow, calm),
        };
        let Some(frame) = frame else {
            self.fly.now = None;
            return None;
        };
        window.request_animation_frame();
        let to = match flying.into {
            // The pane as last drawn; before its first frame, where the box is.
            Some(_) => {
                self.fly.fill_frames += 1;
                drawn.unwrap_or(flying.from)
            }
            // Where the drawer lies at rest: against its rail, under the top row.
            None => {
                self.fly.frames += 1;
                let inner = (self.drawer.width - self.drawer_rail_width()).max(0.);
                Bounds::new(
                    gpui::point(px(w - self.drawer.width), px(crate::TOP_BAR)),
                    gpui::size(px(inner), px(h - crate::TOP_BAR - crate::STATUS_BAR)),
                )
            }
        };
        let from = flying.from;
        let mix = |a: Pixels, b: Pixels| a + (b - a) * frame.at;
        let ghost = div()
            .absolute()
            .left(mix(from.origin.x, to.origin.x))
            .top(mix(from.origin.y, to.origin.y))
            .w(mix(from.size.width, to.size.width))
            .h(mix(from.size.height, to.size.height))
            .rounded(px(frame.radius))
            .overflow_hidden()
            .bg(rgb(theme::RAISED))
            .border_1()
            .border_color(rgb(theme::COMPOSE))
            .opacity(frame.alpha)
            .p_3()
            .text_sm()
            .text_color(rgb(theme::TEXT))
            .child(flying.line.clone());
        let dim = div().absolute().size_full().bg(hsla(0., 0., 0., DIM * frame.dim));
        Some(div().absolute().size_full().child(dim).child(ghost).into_any_element())
    }
}
