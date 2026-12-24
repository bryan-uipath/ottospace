//! The centred new-task box in the shell: the dim over the panes, the box, and
//! the ghost that plays when it leaves (`ottospace_core::fly`). ↵ grows it into the drawer, which is
//! already the task's and takes keys under it; any other close fades it. With tabs in panes a new
//! task's box grows into its conversation's pane (`Effect::TaskFill`). The ghost takes no click.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Bounds, Context, Pixels, Window, div, prelude::*, px};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::{fly, theme};

use crate::look::rgb;
use crate::motion::Clock;
use crate::{PaneId, Workspace};

/// The box's width at most, and its margin from the panes' edges.
pub(crate) const WIDTH: f32 = 680.;
const MARGIN: f32 = 24.;
/// How dark the dim over the panes is.
const DIM: f32 = 0.45;

/// The box leaving: when it left, its ghost's clock and how long that is at most (ms), where it was
/// drawn, its line, whether it grows, the pane it grows into (a new task's), and whether the box was
/// the page (`chat_page::task_box`): the ghost takes its look.
/// `shown`: ms into the fill when that pane's page painted (`fly::fill` waits for it).
pub(crate) struct Flying {
    left: Instant,
    clock: Clock,
    lasts: f32,
    shown: Option<f32>,
    from: Bounds<Pixels>,
    line: String,
    grow: bool,
    into: Option<PaneId>,
    page: bool,
}

/// What the box was before a step: its bounds, line, whether at an empty place's foot, whether the page.
pub(crate) type Before = (Bounds<Pixels>, String, bool, bool);

/// The ghost playing, if one is, and the frames it asked for (`counts.fly_frames`, test runs; a
/// grow into a pane's `counts.task_fill_frames`).
#[derive(Default)]
pub(crate) struct Fly {
    now: Option<Flying>,
    pub(crate) frames: u64,
    pub(crate) fill_frames: u64,
}

impl Workspace {
    /// Before a step: the open box's bounds, line, whether it is at an empty place's foot, and whether the page.
    /// None while the box is laid out unseen, its page not painted yet: no ghost of a box never shown.
    pub(crate) fn fly_before(&self) -> Option<Before> {
        let unseen = self.box_page_unseen();
        let at = self.model.compose_centred().then(|| self.controls.bounds("new-task-centred")).flatten();
        let at = at.filter(|_| !unseen)?;
        Some((at, self.model.compose_line()?.clone(), self.model.compose_placed(), self.box_page_shown()))
    }

    /// After it: the box closed or was put aside. A task it started grows into its pane (`into`);
    /// else ↵ that filed its task grows into the drawer; Esc, ⇧↵, ⌘↵ or a click outside fade. At an
    /// empty place's foot only the grow plays: the place shows a fade blurred. Handed to the drawer
    /// still open (⌃G's editor, the flag off): none.
    pub(crate) fn fly_after(&mut self, before: Option<Before>, entered: bool, into: Option<PaneId>) {
        let Some((from, line, placed, page)) = before.filter(|_| self.model.compose.is_none()) else { return };
        let grow = into.is_some() || entered && !self.model.drawer_collapsed();
        if placed && into.is_none() {
            return;
        }
        let (anim, lasts) = match (into, grow) {
            (Some(_), _) => (Anim::BoxFill, fly::FILL_MOST_MS),
            (None, true) => (Anim::BoxGrow, fly::GROW_MS),
            (None, false) => (Anim::BoxFade, fly::FADE_MS),
        };
        let left = Instant::now();
        let mut clock = Clock::new(anim, into, Duration::from_secs_f32(lasts / 1000.));
        if into.is_none() {
            clock.begin(left);
        }
        self.fly.now = Some(Flying { left, clock, lasts, shown: None, from, line, grow, into, page });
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
            let dim = div().absolute().size_full().bg(crate::look::veil().opacity(DIM));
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
        let into = self.fly.now.as_ref()?.into;
        let drawn =
            into.and_then(|pane| self.frames.get(&pane)).map(|cell| cell.get()).filter(|b| b.size.width > px(1.));
        let flying = self.fly.now.as_mut()?;
        // A new pane is drawn a frame or more after its step: the fill's clock starts at its first frame.
        match (into, drawn) {
            (Some(_), Some(_)) if !flying.clock.playing() => flying.clock.begin(Instant::now()),
            // Closed mid-way, or not drawn in a moment: it ends.
            (Some(_), None) if flying.clock.playing() || flying.left.elapsed().as_millis() > 500 => {
                if !flying.clock.playing() {
                    flying.clock.stop(Why::Late);
                }
                self.fly.now = None;
                return None;
            }
            _ => {}
        }
        // Its pane left the screen (another tab or space): the ghost goes with it, never over another.
        if into.is_some_and(|pane| !self.model.shown_panes().contains(&pane)) {
            if !flying.clock.playing() {
                flying.clock.stop(Why::Gone);
            }
            self.fly.now = None;
            return None;
        }
        // Its pane's page not painted yet (the web build): the ghost stays landed over it.
        let page = self.chat_page_subject().and_then(|subject| self.model.talk_pane(&subject));
        let waits = into.is_some() && page == into && !self.chat_page_shown();
        let flying = self.fly.now.as_mut()?;
        let Some(share) = flying.clock.step(Instant::now(), crate::dial::calm()) else {
            self.fly.now = None;
            return None;
        };
        let t = share * flying.lasts;
        if flying.shown.is_none() && !waits {
            flying.shown = Some(t);
        }
        let frame = match flying.into {
            Some(_) => fly::fill(t, flying.shown),
            None => fly::frame(t, flying.grow),
        };
        let Some(frame) = frame else {
            flying.clock.end();
            self.fly.now = None;
            return None;
        };
        let flying = self.fly.now.as_ref()?;
        // Not the clock's ask (`Clock::frame`): the fill may end before its length.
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
        // The page's box: its border and its field's padding and size (`mockup.css`), not the native box's.
        let (edge, pad_x, pad_y) =
            if flying.page { (theme::BORDER_STRONG, 12., 10.) } else { (theme::COMPOSE, 12., 12.) };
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
            .border_color(rgb(edge))
            .opacity(frame.alpha)
            .px(px(pad_x))
            .py(px(pad_y))
            .when(flying.page, |d| d.text_size(px(14.)))
            .when(!flying.page, |d| d.text_sm())
            .text_color(rgb(theme::TEXT))
            .child(flying.line.clone());
        let dim = div().absolute().size_full().bg(crate::look::veil().opacity(DIM * frame.dim));
        Some(div().absolute().size_full().child(dim).child(ghost).into_any_element())
    }
}
