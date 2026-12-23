//! The side rail (`side_rail` flag, `ottospace_core::model::side_rail`): a panel over other apps on
//! the display ottospace is not on. Always as wide as the rail, clear and click-through but for its
//! sliver until the pointer calls it: nothing is resized as it slides. In a test run the window
//! draws it: no panel opens on the user's screen, and ottospace's window is never moved.

use gpui::{AnyElement, App, Context, MouseButton, Window, div, prelude::*, px, svg};
use ottospace_core::ax::Frame;
use ottospace_core::model::overlay::SLIDE_MS;
use ottospace_core::model::side_rail::{Act, SLIVER, Shown, Side, WIDTH};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::{input, wheel};

use crate::ask_panel::test_run;
use crate::look::rgb;
use crate::motion::Slide;
use crate::{Workspace, float_panel, fly, loop_ms, ns_view};

/// A press on the rail, carried out on the next tick in the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Comment,
    NewTask,
    Pin,
}

/// A cell's side, the room above and below the cells, the grip's height, and the gap under each.
const CELL: f32 = 38.;
const PAD: f32 = 8.;
const GRIP: f32 = 14.;
const GAP: f32 = 4.;
/// The strip beside the rail: its shadow, and the tooltip of the cell under the pointer.
const BESIDE: f32 = 260.;
const SHADOW: f32 = 20.;

/// The new-task box on the rail's display: the clear margin its shadow has in its panel, and that
/// panel's height, with room for its lists.
const BOX_MARGIN: f32 = 12.;
const BOX_HIGH: f64 = 540.;

/// The box's panel on a display `screen`, the rail's: centred, its top as far down as the box's over
/// the panes (`fly.rs`).
fn box_frame(rail: Shown, screen: Frame) -> Frame {
    let (f, w) = (rail.frame, f64::from(fly::WIDTH + 2. * BOX_MARGIN).min(screen.w));
    let down = (f.h * 0.4).round();
    let (x, y) = (screen.x + ((screen.w - w) / 2.).round(), f.y + down - f64::from(BOX_MARGIN));
    Frame { x, y, w, h: BOX_HIGH.min(f.h - down) }
}

/// A press on the rail moved this far is a drag. The room its label has.
const DRAG: f64 = 4.;
const CHIP_WIDTH: f64 = 220.;
const CHIP_HIGH: f64 = 32.;

impl Press {
    /// The middle of its cell, down a rail this tall.
    fn middle(self, height: f32) -> f32 {
        let from_top = |nth: f32| PAD + GRIP + GAP + nth * (CELL + GAP) + CELL / 2.;
        match self {
            Press::Comment => from_top(0.),
            Press::NewTask => from_top(1.),
            Press::Pin => height - PAD - CELL / 2.,
        }
    }

    fn says(self, pinned: bool) -> &'static str {
        match self {
            Press::Comment => "Comment on something on screen",
            Press::NewTask => "New task",
            Press::Pin if pinned => "Unpin the rail",
            Press::Pin => "Keep the rail open",
        }
    }
}

/// What the shell holds of the rail.
#[derive(Default)]
pub(crate) struct SideRail {
    /// The rail, the display it would be dropped on, and what is beside it (clicks go through).
    /// Then the new-task box, and what a drag of the rail carries.
    panels: [float_panel::Panel; 5],
    /// The box's panel has the keyboard, taken from this app (its pid; none: ottospace's).
    keys: Option<Option<i32>>,
    /// The box is to take the keyboard: it opened, or was clicked.
    take: bool,
    /// Where the box is, or was until its keyboard is given back.
    box_at: Option<Frame>,
    /// It was on the rail's display at the last tick.
    beside: bool,
    /// The cell under the pointer.
    hovered: Option<Press>,
    /// How far out it is drawn, 0 to 1.
    share: f32,
    slide: Slide,
    /// It slides: each tick looks.
    moves: bool,
    /// Whether its panel lets clicks through, as last set.
    through: Option<bool>,
    /// In the order they came.
    pressed: Vec<Press>,
    /// The user holds the rail, and where the pointer is.
    held: Option<[f64; 2]>,
    /// Where it was taken, and whether it has moved from there: a drag, not a click.
    from: [f64; 2],
    dragged: bool,
    /// Where it was let go: the pointer may be elsewhere by the next tick.
    released: Option<[f64; 2]>,
    /// The pointer's moves are heard.
    listens: bool,
    drawn: String,
    /// Test runs: the times ottospace's window would have moved.
    pub(crate) main_moves: usize,
}

impl Workspace {
    /// The rail needs each frame: it slides, is held, or waits on the pointer.
    pub(crate) fn side_rail_busy(&self) -> bool {
        let rail = &self.side_rail;
        rail.keys.is_some()
            || rail.beside
            || rail.take
            || rail.moves
            || rail.held.is_some()
            || !rail.pressed.is_empty()
            || !test_run() && self.model.side_rail_waits()
    }

    /// Each tick: what was pressed, where the pointer is, then the panels.
    pub(crate) fn side_rail_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        // With no rail (the Curtain, a display gone) what was pressed or slid is over.
        if self.model.side_rail().is_none() {
            let rail = &mut self.side_rail;
            (rail.held, rail.released, rail.moves, rail.hovered, rail.share) = (None, None, false, None, 0.);
            rail.pressed.clear();
        }
        for press in std::mem::take(&mut self.side_rail.pressed) {
            self.side_rail_press(press, window, cx);
        }
        if test_run() {
            return;
        }
        if self.model.side_rail().is_some() {
            self.side_rail_pointer(window, cx);
        }
        self.side_rail_keys(window, cx);
        self.sync_side_rail(cx);
    }

    fn side_rail_press(&mut self, press: Press, window: &Window, cx: &mut Context<Self>) {
        match press {
            Press::Comment => {
                self.error = self.comment_start(Origin::User, false, window, cx).err();
                cx.notify();
            }
            Press::NewTask => {
                // Open already, its line is kept: it comes here, or takes the keyboard again.
                if !self.model.compose_modal() {
                    self.with_origin(Origin::User, |this| this.new_task(window, cx));
                }
                self.dispatch(Action::SideRail(Act::Box { beside: true }), Origin::User, window, cx);
                self.side_rail.take = self.model.side_rail_box();
                // Refused a place there, the box is in ottospace's window.
                if !self.side_rail.take {
                    self.side_rail_to_main(window, cx);
                }
            }
            Press::Pin => {
                self.dispatch(Action::SideRail(Act::Pin), Origin::User, window, cx);
            }
        }
    }

    /// The pointer, read while it matters: near the edge, off the rail, or holding it.
    fn side_rail_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.side_rail.listens, true) {
            wheel::listen_moves();
        }
        let at = wheel::pointer();
        if self.side_rail.held.is_some() {
            let released = self.side_rail.released.take();
            if released.is_none() && input::left_button_down() {
                self.side_rail.held = Some([at.x, at.y]);
                let [x, y] = self.side_rail.from;
                self.side_rail.dragged |= (at.x - x).hypot(at.y - y) >= DRAG;
                return;
            }
            self.side_rail.held = None;
            let [x, y] = released.unwrap_or([at.x, at.y]);
            // SAFETY: GPUI's own view, on the main thread.
            let placed = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::placement(view) });
            if let Some(placed) = placed {
                let drop = Act::Drop { x, y, window: placed.window };
                self.dispatch(Action::SideRail(drop), Origin::User, window, cx);
            }
        } else if self.model.side_rail_minds(at.x, at.y) {
            let act = Act::Pointer { x: at.x, y: at.y, now: loop_ms() };
            self.dispatch(Action::SideRail(act), Origin::System, window, cx);
        }
    }

    fn sync_side_rail(&mut self, cx: &mut Context<Self>) {
        let shown = self.model.side_rail();
        wheel::wake_on(self.model.side_rail_wakes());
        let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
        if !shown.is_some_and(|rail| rail.out) {
            self.side_rail.hovered = None;
        }
        let (hovered, share) = (self.side_rail.hovered, self.side_rail.share);
        let drawn = format!(
            "{shown:?} {target:?} {} {hovered:?} {share:.2} {}",
            self.model.comment.is_some(),
            self.side_rail.held.is_some()
        );
        let beside = shown.filter(|rail| rail.out || self.side_rail.moves).map(|rail| {
            let (f, w) = (rail.frame, f64::from(BESIDE));
            Frame { x: if rail.side == Side::Left { f.x + f.w } else { f.x - w }, w, ..f }
        });
        let redraw = drawn != self.side_rail.drawn;
        self.side_rail.drawn = drawn;
        let slot: float_panel::Slot = |ws, at| &mut ws.side_rail.panels[at];
        // The box's stays, empty, until ↵ is up, its display gone too: its repeats never reach the app
        // under it.
        let screen = |rail: &Shown| self.model.displays()[rail.display].frame;
        let now = shown.filter(|rail| rail.boxed).map(|rail| box_frame(rail, screen(&rail)));
        self.side_rail.box_at = now.or(self.side_rail.box_at.filter(|_| self.side_rail.keys.is_some()));
        let boxed = self.side_rail.box_at;
        // Just off the pointer, as a dragged pane's.
        let chip = self.side_rail.held.filter(|_| self.side_rail.dragged && shown.is_some());
        let chip = chip.map(|[x, y]| Frame { x: x + 12., y: y + 10., w: CHIP_WIDTH, h: CHIP_HIGH });
        let frames = [shown.map(|rail| rail.frame), target.map(|target| target.frame), beside, boxed, chip];
        self.side_rail.panels[3].typed = Some(Self::side_rail_typed);
        for (at, frame) in frames.into_iter().enumerate() {
            self.side_rail.panels[at].rail = true;
            self.side_rail.panels[at].sync(frame, redraw, at, Self::draw_side_rail, slot, cx);
        }
        let Some(handle) = self.side_rail.panels[0].handle() else {
            self.side_rail.through = None;
            return;
        };
        // On its way back in, a button still seen still takes its click.
        let through = !shown.is_some_and(|rail| rail.out) && !self.side_rail.moves;
        if self.side_rail.through != Some(through) {
            self.side_rail.through = Some(through);
            cx.defer(move |cx: &mut App| {
                let _ = handle.update(cx, |_, window, _| {
                    if let Some(view) = ns_view(window) {
                        // SAFETY: GPUI's own view of a live window, on the main thread.
                        unsafe { ottospace_mac::window::click_through(view, through) };
                    }
                });
            });
        }
    }

    fn draw_side_rail(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if at == 1 {
            let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
            let says = if target.is_some_and(|t| t.swap) { "Swap with ottospace" } else { "Move the rail here" };
            let area = div().size_full().flex().items_center().justify_center().border_2();
            let area = area.border_color(rgb(theme::PRIMARY)).bg(gpui::Hsla::from(rgb(theme::PRIMARY)).opacity(0.15));
            let says = div().px_4().py_2().rounded_md().bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT)).child(says);
            return area.child(says).into_any_element();
        }
        let view = match at {
            2 => self.side_rail_beside(f32::from(window.viewport_size().height)),
            3 => self.side_rail_box_view(window, cx),
            4 => Some(self.side_rail_chip()),
            _ => self.side_rail_view(window, cx),
        };
        view.unwrap_or_else(|| div().into_any_element())
    }

    /// In a test run: the rail over the window, at its side.
    pub(crate) fn render_side_rail(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !test_run() {
            return None;
        }
        let side = self.model.side_rail()?.side;
        let view = self.side_rail_view(window, cx)?;
        let beside = self.side_rail_beside(f32::from(window.viewport_size().height) - crate::TOP_BAR);
        let from_edge = |x: f32, w: f32| {
            let at = div().absolute().top(px(crate::TOP_BAR)).bottom_0().w(px(w));
            if side == Side::Left { at.left(px(x)) } else { at.right(px(x)) }
        };
        let rail = from_edge(0., WIDTH as f32).child(view);
        let beside = beside.map(|beside| from_edge(WIDTH as f32, BESIDE).child(beside));
        let boxed = self.model.side_rail_box().then(|| {
            let down = f32::from(window.viewport_size().height) * 0.4;
            let place = div().absolute().inset_0().flex().justify_center().items_start().pt(px(down));
            place.child(div().w(px(fly::WIDTH)).child(self.native_task_centred(cx)))
        });
        Some(div().absolute().inset_0().child(rail).children(beside).children(boxed).into_any_element())
    }

    /// The new-task box in its panel, at the top; a click on the clear room under it (its lists' room)
    /// is a click outside the box: it closes, as over the panes.
    fn side_rail_box_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model.side_rail_box() {
            return None;
        }
        // As the workspace's root: the field takes text while it has the focus.
        window.focus(&self.focus);
        let root = div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| this.compose_key(event, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| drop(this.dispatch(Action::CloseCompose, Origin::User, window, cx))),
            );
        // Any click in it takes the keyboard back; heard here, as the box hides the root from the pointer.
        let ws = cx.weak_entity();
        let clicks = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = ws.update(cx, |ws, _| ws.side_rail.take = true);
                        ottospace_mac::wake::post();
                    }
                });
            },
        );
        let margin = px(BOX_MARGIN);
        let root = root.child(clicks.absolute().size_0());
        Some(root.px(margin).pt(margin).child(self.native_task_centred(cx)).into_any_element())
    }

    /// What a drag carries: what a drop here does.
    fn side_rail_chip(&self) -> AnyElement {
        let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
        let says = match target {
            Some(target) if target.swap => "Swap with ottospace",
            Some(_) => "Move the rail here",
            None => "Drag to the other display",
        };
        div()
            .size_full()
            .flex()
            .items_start()
            .child(crate::ui::tooltip(says.into(), crate::ui::Tip::Drag))
            .into_any_element()
    }

    /// A ⌘ key in the box's panel: the box's own; no binding of ottospace's window runs there.
    fn side_rail_typed(&mut self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let event = gpui::KeyDownEvent { keystroke: keystroke.clone(), is_held: false, native_key_code: None };
        self.compose_key(&event, window, cx);
    }

    /// `window` is the box's panel.
    pub(crate) fn side_rail_box_window(&self, window: &Window) -> bool {
        self.side_rail.panels[3].handle().is_some_and(|handle| handle == Window::window_handle(window))
    }

    /// An action sent from the box's panel, carried out in ottospace's window, which its effects are
    /// about: next, in the order they came. What it did is not known here.
    pub(crate) fn dispatch_in_main(
        &self,
        action: Action,
        origin: Origin,
        cx: &mut Context<Self>,
    ) -> Vec<ottospace_core::Effect> {
        let (main, ws) = (self.main_window, cx.entity());
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                ws.update(cx, |ws, cx| {
                    ws.dispatch(action, origin, window, cx);
                    cx.notify();
                })
            });
        });
        Vec::new()
    }

    /// ottospace's window forward, from the Dock too, with the keyboard.
    fn side_rail_to_main(&self, window: &Window, cx: &mut Context<Self>) {
        if test_run() || self.model.curtain.is_some() {
            return;
        }
        if let Some(view) = ns_view(window) {
            // SAFETY: GPUI's own view, on the main thread.
            unsafe { ottospace_mac::window::unminimize(view) };
        }
        cx.activate(true);
        window.activate_window();
    }

    /// The keyboard: the box's panel takes it as it opens or is clicked, without bringing ottospace
    /// forward (as Ask's), and gives it back once the box is closed and ↵ is up. A box still open but
    /// not here (⌃G's editor, ✎, the rail gone) is ottospace's window's from then on, keyboard and all.
    fn side_rail_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        let handle = self.side_rail.panels[3].handle();
        let view = handle.and_then(|handle| handle.update(cx, |_, w, _| ns_view(w)).ok()).flatten();
        // The user went to ottospace's window: what they type there is never the box's, unseen.
        let main = ns_view(window);
        // SAFETY: GPUI's own view, on the main thread.
        let in_main = main.is_some_and(|main| unsafe { ottospace_mac::window::is_key(main) });
        let went = self.model.side_rail_box() && in_main && self.side_rail.keys.is_some() && !self.side_rail.take;
        let was = std::mem::replace(&mut self.side_rail.beside, self.model.side_rail_box());
        let left = was && !self.side_rail.beside && self.model.compose.is_some();
        if went || left {
            self.dispatch(Action::SideRail(Act::Box { beside: false }), Origin::User, window, cx);
            (self.side_rail.beside, self.side_rail.take) = (false, false);
            if self.side_rail.keys.take().is_some() && !went {
                self.side_rail_to_main(window, cx);
            }
            return;
        }
        let open = self.side_rail.beside;
        self.side_rail.take &= open;
        if let Some(view) = view.filter(|_| self.side_rail.take) {
            self.side_rail.take = false;
            // SAFETY: GPUI's own view of a live window, on the main thread.
            if !unsafe { ottospace_mac::window::is_key(view) } {
                // SAFETY: as above.
                self.side_rail.keys = Some(unsafe { ottospace_mac::window::take_keys(view) });
            }
        }
        if !open
            && !ottospace_mac::window::return_down()
            && let Some(pid) = self.side_rail.keys.take()
        {
            // Under the Curtain no other app is brought forward.
            let pid = pid.filter(|_| self.model.curtain.is_none());
            // SAFETY: as above.
            unsafe { ottospace_mac::window::give_keys(view, pid) };
        }
    }

    /// Beside the rail, `height` tall: its shadow over the app there, and the hovered cell's words.
    fn side_rail_beside(&self, height: f32) -> Option<AnyElement> {
        let (rail, share) = (self.model.side_rail()?, self.side_rail.share);
        let left = rail.side == Side::Left;
        let stop = |alpha: f32, at: f32| gpui::linear_color_stop(gpui::black().opacity(alpha * share), at);
        let shade = gpui::linear_gradient(if left { 90. } else { 270. }, stop(0.4, 0.), stop(0., 1.));
        let shadow = div().absolute().top_0().h_full().w(px(SHADOW)).bg(shade);
        let tip = self.side_rail.hovered.filter(|_| rail.out && !rail.boxed && share == 1.).map(|press| {
            let row = div().absolute().top(px(press.middle(height) - CELL / 2.)).h(px(CELL)).flex().items_center();
            let row = if left { row.left(px(6.)) } else { row.right(px(6.)) };
            row.child(crate::ui::tooltip(press.says(rail.pinned).into(), crate::ui::Tip::Hint))
        });
        let shadow = if left { shadow.left_0() } else { shadow.right_0() };
        Some(div().relative().size_full().child(shadow).children(tip).into_any_element())
    }

    /// The rail as far out as it has slid, over its sliver.
    fn side_rail_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rail = self.model.side_rail()?;
        let calm = crate::dial::calm().then_some(Why::ReduceMotion);
        let (share, moves) = self.side_rail.slide.frame(Anim::SideRail, rail.out, calm, SLIDE_MS, window);
        self.side_rail.share = share;
        // In at last: the next tick lets clicks through.
        if std::mem::replace(&mut self.side_rail.moves, moves) && !moves {
            ottospace_mac::wake::post();
        }
        let left = rail.side == Side::Left;
        let (width, hidden) = (WIDTH as f32, (1. - share) * WIDTH as f32);
        // Taken, it says so before it moves: its grip and edge lit, the hand closed.
        let held = self.side_rail.held.is_some();
        let (lines, edge) =
            if held { (theme::PRIMARY, theme::PRIMARY) } else { (theme::SCROLL_THUMB_HELD, theme::BORDER) };
        let grip = div().w(px(18.)).h(px(4.)).border_t_1().border_b_1().border_color(rgb(lines));
        let column = div()
            .id("side-rail")
            .absolute()
            .top_0()
            .left(px(if left { -hidden } else { hidden }))
            .w(px(width))
            .h_full()
            .py(px(PAD))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(GAP))
            .bg(rgb(theme::BACKGROUND))
            .border_color(rgb(edge))
            .map(|d| if left { d.border_r_1() } else { d.border_l_1() })
            .map(|d| if held { d.cursor_grabbing() } else { d.cursor_grab() })
            // Held anywhere but on a button, it is dragged: the tick follows the pointer.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    let at = wheel::pointer();
                    (this.side_rail.released, this.side_rail.dragged) = (None, false);
                    this.side_rail.from = [at.x, at.y];
                    this.side_rail.held = (!test_run()).then_some([at.x, at.y]);
                    ottospace_mac::wake::post();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .child(div().h(px(GRIP)).flex_none().flex().items_center().child(grip))
            .child(self.side_rail_cell(
                "comment",
                "icons/comment.svg",
                self.model.comment.is_some(),
                Press::Comment,
                cx,
            ))
            .child(self.side_rail_cell("new-task", "icons/plus.svg", rail.boxed, Press::NewTask, cx))
            .child(div().flex_1())
            .child(self.side_rail_cell("pin", "icons/pin.svg", rail.pinned, Press::Pin, cx));
        let sliver = div().absolute().top_0().h_full().w(px(SLIVER as f32)).bg(rgb(theme::BORDER_STRONG));
        let sliver = if left { sliver.left_0() } else { sliver.right_0() };
        let view = div().relative().size_full().overflow_hidden().child(sliver.opacity(0.8 * (1. - share)));
        // Out of sight it takes no click.
        Some(view.when(share > 0., |view| view.child(column)).into_any_element())
    }

    fn side_rail_let_go(&mut self) {
        if self.side_rail.held.is_some() {
            let at = wheel::pointer();
            self.side_rail.released = Some([at.x, at.y]);
            ottospace_mac::wake::post();
        }
    }

    /// Its words are in the strip beside the rail: a tooltip would be cut at the panel's edge.
    fn side_rail_cell(
        &self,
        id: &'static str,
        icon: &'static str,
        lit: bool,
        press: Press,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (color, fill) = if lit { (theme::TEXT, theme::SELECTED) } else { (theme::MUTED, theme::RAISED) };
        div()
            .id(id)
            .group(id)
            .relative()
            .flex_none()
            .size(px(CELL))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(lit, |d| d.bg(rgb(fill)))
            .hover(|s| s.bg(rgb(fill)))
            .child(
                svg()
                    .path(icon)
                    .size(px(theme::ICON))
                    .text_color(rgb(color))
                    .group_hover(id, |s| s.text_color(rgb(theme::TEXT))),
            )
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let hovered = &mut this.side_rail.hovered;
                // The next cell's enter may come before this one's leave.
                if *over || *hovered == Some(press) {
                    *hovered = over.then_some(press);
                    cx.notify();
                    ottospace_mac::wake::post();
                }
            }))
            // Sneak mode labels the main window's controls: only a test run draws the rail there.
            .children(test_run().then(|| self.controls.mark(format!("side-rail:{id}"))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, _| {
                this.side_rail.pressed.push(press);
                ottospace_mac::wake::post();
            }))
    }

    /// `Effect::MoveMain`: ottospace's window to `to`. Outside this update, as `fill_display`, and after
    /// its own if it just ended the fill.
    pub(crate) fn move_main(&mut self, to: Frame, window: &Window, cx: &mut Context<Self>) {
        if test_run() {
            self.side_rail.main_moves += 1;
            return;
        }
        let Some(view) = ns_view(window).map(|view| view as usize) else { return };
        cx.spawn(async move |this, cx| {
            // SAFETY: the window's own view, alive while its workspace is; the main thread.
            unsafe { ottospace_mac::window::set_frame(view as *mut std::ffi::c_void, to) };
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Test runs only: a drop at a point, ottospace filling its made-up display's area.
    pub(crate) fn side_rail_dropped(&mut self, [x, y]: [f64; 2], window: &Window, cx: &mut Context<Self>) {
        let main = self.model.main_display().map(|at| self.model.displays()[at].usable());
        if let Some(main) = main {
            self.dispatch(Action::SideRail(Act::Drop { x, y, window: main }), Origin::User, window, cx);
        }
    }
}
