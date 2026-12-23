//! The side overlays in the shell (`ottospace_core::model::overlay`): the open
//! sidebar and the open drawer drawn over the panes at their rails, sliding in, with a shadow.
//! The panes are laid out as with both collapsed, so nothing under them moves. A live app's
//! window is above ottospace and may cover one: the part that shows still takes clicks.
//! A closed one slides back into its rail, drawn only: it takes no click, and the model has moved on.

use std::cell::Cell;
use std::time::Instant;

use gpui::{
    AnyElement, App, Bounds, ContentMask, Context, CursorStyle, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, Pixels, Point, Stateful, Window, div,
    prelude::*, px,
};
use ottospace_core::Action;
use ottospace_core::model::Left;
use ottospace_core::model::overlay::{SLIDE_MS, slide, travel};

use crate::{Mark, Workspace, mark};

/// One side's slide: where it was (milliseconds in), since when, and whether it moves in.
/// Zoom-out's zoom is one too (`zoom`).
#[derive(Default)]
pub(crate) struct Slide {
    from: f32,
    since: Option<Instant>,
    opening: bool,
}

impl Slide {
    /// This frame's share in (0 out of sight, 1 at rest), and whether it still moves. A close plays
    /// the opening backwards from where it is; `at_once` (Reduce Motion, nothing to draw): no slide.
    /// `ms`: how long the whole slide lasts.
    pub(crate) fn step(&mut self, shown: bool, at_once: bool, ms: f32) -> (f32, bool) {
        let now = Instant::now();
        let at = |s: &Self| {
            s.since.map_or(s.from, |since| travel(s.from, (now - since).as_secs_f32() * 1000., s.opening, ms))
        };
        if shown != self.opening {
            (self.from, self.since, self.opening) = (at(self), Some(now), shown);
        }
        if at_once {
            (self.from, self.since) = (if shown { ms } else { 0. }, None);
        }
        let at = at(self);
        (slide(at, ms), if shown { at < ms } else { at > 0. })
    }
}

/// What the open drawer showed that the model keeps once it folds, so it can slide back drawn.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kept {
    Talk,
    Transcript,
}

/// Both sides' slides, and the frames they asked for (the state's `counts.overlay_frames`).
#[derive(Default)]
pub(crate) struct Slides {
    left: Slide,
    right: Slide,
    pub(crate) frames: u64,
    /// What the left rail's side last drew (`Left`): it slides back showing it.
    left_drawn: Option<Left>,
    /// What the drawer drew this frame (`Kept`), noted by what drew it.
    pub(crate) kept: Cell<Option<Kept>>,
    /// While the folded drawer slides back: what to draw in it although the model closed it.
    pub(crate) ghost: Option<Kept>,
    /// The open drawer's width, kept while it slides back: a fold closes the btw column that widened it.
    inner: f32,
    /// The drawer pulled out or back: its width then and since when, eased to the new one.
    /// `pulled`: as last drawn, so a change starts it.
    grow: Option<(f32, Instant)>,
    pulled: bool,
    drawn_width: f32,
    /// The sidebar's width this frame: as dragged, but never over half the window past the rail.
    pub(crate) sidebar: f32,
}

impl Slides {
    /// The drawer's width this frame, on its way to `to`: eased from where it was when it was
    /// pulled out or back (`pulled` changed), at once under Reduce Motion (`calm`) or for any other
    /// change (a drag of its edge, the window). True while it moves: the caller asks for a frame.
    pub(crate) fn drawer_width(&mut self, to: f32, pulled: bool, calm: bool) -> (f32, bool) {
        let now = Instant::now();
        if pulled != self.pulled {
            self.pulled = pulled;
            self.grow = (!calm && self.drawn_width > 0.).then_some((self.drawn_width, now));
        }
        let width = match self.grow {
            Some((from, since)) => {
                let t = slide((now - since).as_secs_f32() * 1000., SLIDE_MS);
                if t >= 1. {
                    self.grow = None;
                }
                from + (to - from) * t
            }
            None => to,
        };
        self.drawn_width = width;
        if self.grow.is_some() {
            self.frames += 1;
        }
        (width, self.grow.is_some())
    }

    /// Whether that side is open in the model, not only drawn sliding back.
    pub(crate) fn open(&self, left: bool) -> bool {
        if left { self.left.opening } else { self.right.opening }
    }
}

impl Workspace {
    /// Once a frame, after the drawer's body: the sidebar and the drawer over the panes, each slid as
    /// far in as it is, and how far (left, right). Closed, one slides back drawn from what the model
    /// still holds; asks for the next frame while one moves.
    pub(crate) fn overlays_drawn(
        &mut self,
        drawer: Option<AnyElement>,
        last: Option<Kept>,
        inner: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>, f32, f32) {
        let calm = crate::dial::calm();
        // Pinned, what is open from the left rail is beside the panes (`docked`), no overlay: it
        // neither slides nor floats.
        let pinned = self.model.sidebar_pinned;
        let open = self.model.on_left.filter(|_| !pinned);
        let (left, right) = (open.is_some(), drawer.is_some());
        let none_kept = self.slides.left_drawn.is_none();
        // Pinned and open is all the way in: unpinned, it stays where it is, not slid in again.
        let left_in = self.model.on_left.is_some();
        let ((l, left_moves), (r, right_moves)) = (
            self.slides.left.step(left_in, calm || pinned || (!left && none_kept), SLIDE_MS),
            self.slides.right.step(right, calm || (!right && last.is_none()), SLIDE_MS),
        );
        if left_moves || right_moves {
            self.slides.frames += 1;
            window.request_animation_frame();
        }
        if right {
            self.slides.inner = inner;
        }
        if left {
            self.slides.left_drawn = open;
        } else if !left_moves {
            self.slides.left_drawn = None;
        }
        let width = self.slides.sidebar;
        // Closed, it slides back drawn as it was.
        let body = open.or(self.slides.left_drawn.filter(|_| left_moves)).and_then(|on| self.left_body(on, width, cx));
        let bar = body.map(|body| self.overlay(body, true, width, (crate::TOP_BAR, crate::RAIL, l), cx));
        // Docked, only its edge is over the panes.
        let bar =
            bar.or_else(|| self.docked().map(|width| self.sidebar_edge(crate::RAIL + width, cx).into_any_element()));
        // The folded drawer: its conversation or transcript again, as the model still holds it.
        let drawer = drawer.or_else(|| {
            let kept = last.filter(|_| right_moves)?;
            self.slides.ghost = Some(kept);
            let body = self.drawer_body(self.slides.inner, cx);
            self.slides.ghost = None;
            body
        });
        let inner = self.slides.inner;
        let drawer =
            drawer.map(|body| self.overlay(body, false, inner, (crate::TOP_BAR, self.drawer_rail_width(), r), cx));
        (bar, drawer, l, r)
    }

    /// `body` over the panes, `width` wide, against the left rail (`left`) or the drawer's rail,
    /// `top` points down and `inset` points in from the window's edge. Slid `t` of the way in.
    /// Open, its body takes the pointer where it is drawn, sliding too: nothing under it is hovered or
    /// clicked. Closed and sliding back, the reverse: drawn only, the pointer goes to what is under it.
    fn overlay(
        &self,
        body: AnyElement,
        left: bool,
        width: f32,
        (top, inset, t): (f32, f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shift = (1. - t) * width;
        let inner = div().id(if left { "overlay-left" } else { "overlay-right" }).absolute().top_0().bottom_0();
        let inner = inner.w(px(width)).flex().child(body).child(mark(&self.marks, Mark::Overlay(left)));
        let inner = if left { inner.left(px(-shift)) } else { inner.right(px(-shift)) };
        let open = self.slides.open(left);
        // Occluded, the root's press handling never sees a press here: it runs here too.
        let inner = if open { inner.occlude().capture_any_mouse_down(cx.listener(Self::press_first)) } else { inner };
        let place = div().absolute().top(px(top)).bottom_0();
        let place = if left { place.left(px(inset)) } else { place.right(px(inset)) };
        // As the side zones' shadow onto the workspace, from the overlay's inner edge.
        let place: Div = place.w(px(width)).overflow_hidden().shadow(crate::side_shadow(left)).child(inner);
        if !open {
            return Inert(place.into_any_element()).into_any_element();
        }
        if !left {
            return place.into_any_element();
        }
        let edge = self.sidebar_edge(inset + width - shift, cx);
        div().absolute().inset_0().child(place).child(edge).into_any_element()
    }

    /// The sidebar's right edge, at `x` in the window: dragged, it sets its width. Across the
    /// boundary, past an overlay's clip and clear of a list's scrollbar. Occluded as the overlay, so
    /// a press there dismisses nothing.
    fn sidebar_edge(&self, x: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let edge = div().id("sidebar-edge").absolute().top(px(crate::TOP_BAR)).bottom_0().left(px(x - 3.));
        let edge = edge.w(px(6.)).cursor(CursorStyle::ResizeLeftRight).occlude();
        let edge = edge.capture_any_mouse_down(cx.listener(Self::press_first));
        edge.on_drag(crate::DraggedSidebarEdge, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
    }

    /// What is open from the left rail, a section's list or the transcript, `width` wide: the overlay
    /// and the pinned sidebar draw the same. The transcript, closed, is drawn as it slides back.
    pub(crate) fn left_body(&mut self, on: Left, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        match on {
            Left::Section(section) => Some(self.render_bar(section, cx).into_any_element()),
            Left::Transcript => {
                // What the drawer noted it drew (`kept`) stays its own: the transcript here is not the drawer's.
                let kept = self.slides.kept.get();
                // Closed, sliding back: drawn although the model hid it.
                let ghost = !self.model.transcript_left();
                if ghost {
                    self.slides.ghost = Some(Kept::Transcript);
                }
                let body = self.render_listen_view(width, cx);
                if ghost {
                    self.slides.ghost = None;
                }
                self.slides.kept.set(kept);
                body
            }
        }
    }

    /// The pinned sidebar's width while it (a section or the transcript) is open beside the panes.
    pub(crate) fn docked(&self) -> Option<f32> {
        (self.model.sidebar_pinned && self.model.on_left.is_some()).then_some(self.slides.sidebar)
    }

    /// Whether an open overlay is drawn at `position`: what is under it there is hidden.
    pub(crate) fn over_overlay(&self, position: Point<Pixels>) -> bool {
        let marks = self.marks.borrow();
        [true, false].into_iter().any(|left| {
            self.slides.open(left) && marks.get(&Mark::Overlay(left)).is_some_and(|b| b.contains(&position))
        })
    }

    /// A press anywhere in the window, before what is under it takes it: outside both overlays
    /// and both rails, the user's click dismisses them (the core says what closes). The click goes
    /// on to what is under it. Over an overlay nothing here is hovered: it never arrives.
    pub(crate) fn overlay_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.model.on_left.is_some() || !self.model.drawer_collapsed();
        // ⌥-click is the new-task box's reference to what is under it (`compose_point`), not outside it.
        let alt = event.modifiers.alt;
        if !open || alt || event.button != MouseButton::Left || self.on_rails(event.position, window) {
            return;
        }
        let over = self.over_overlay(event.position);
        // The centred new-task box is the drawer's: a click in it is no click outside.
        // So is one in its dropdown, which may hang past it.
        let listed = self.model.dropdown().is_some() || self.model.picker_menu().is_some();
        let menu = listed && self.field.borrow().menu.contains(&event.position);
        let boxed = self.model.compose_centred()
            && (menu || self.controls.bounds("new-task-centred").is_some_and(|b| b.contains(&event.position)));
        if !over && !boxed {
            self.dispatch(Action::OverlayDismiss, self.input, window, cx);
        }
    }

    /// Over the left rail (and the pinned sidebar) or the drawer's: their clicks open, switch and close
    /// the overlays themselves.
    /// They reach as low as the overlays: the status bar under them is outside.
    fn on_rails(&self, at: Point<Pixels>, window: &Window) -> bool {
        let width = f32::from(window.viewport_size().width);
        let marks = self.marks.borrow();
        let foot =
            [true, false].into_iter().filter_map(|left| marks.get(&Mark::Overlay(left))).map(|b| b.bottom()).max();
        let x = f32::from(at.x);
        (x < crate::RAIL + self.docked().unwrap_or(0.) || x > width - self.drawer_rail_width())
            && foot.is_some_and(|foot| at.y <= foot)
    }
}

/// Its child painted, but its hitboxes put under an empty mask: none is ever under the pointer, so
/// the click, the wheel and the hover go to what lies beneath it (a closing overlay's pane).
pub(crate) struct Inert(pub(crate) AnyElement);

impl IntoElement for Inert {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Inert {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds: Bounds::default() }), |window| {
            self.0.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(window, cx);
    }
}
