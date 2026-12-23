//! The side rail (`side_rail` flag, `ottospace_core::model::side_rail`): a panel over other apps on
//! the display ottospace is not on. Always as wide as the rail, clear and click-through but for its
//! sliver until the pointer calls it: nothing is resized as it slides. In a test run the window
//! draws it: no panel opens on the user's screen, and ottospace's window is never moved.

use gpui::{AnyElement, App, Context, MouseButton, Window, div, prelude::*, px, rgb, svg};
use ottospace_core::ax::Frame;
use ottospace_core::model::overlay::SLIDE_MS;
use ottospace_core::model::side_rail::{Act, SLIVER, Side, WIDTH};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::{input, wheel};

use crate::ask_panel::test_run;
use crate::motion::Slide;
use crate::{Workspace, float_panel, loop_ms, ns_view};

/// A press on the rail, carried out on the next tick in the main window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Comment,
    NewTask,
    Pin,
}

/// What the shell holds of the rail.
#[derive(Default)]
pub(crate) struct SideRail {
    /// The rail, and the display it would be dropped on.
    panels: [float_panel::Panel; 2],
    slide: Slide,
    /// It slides: each tick looks.
    moves: bool,
    /// Whether its panel lets clicks through, as last set.
    through: Option<bool>,
    /// In the order they came.
    pressed: Vec<Press>,
    /// The user holds the rail, and where the pointer is.
    held: Option<[f64; 2]>,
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
        rail.moves || rail.held.is_some() || !rail.pressed.is_empty() || !test_run() && self.model.side_rail_waits()
    }

    /// Each tick: what was pressed, where the pointer is, then the panels.
    pub(crate) fn side_rail_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        // With no rail (the Curtain, a display gone) what was pressed or slid is over.
        if self.model.side_rail().is_none() {
            let rail = &mut self.side_rail;
            (rail.held, rail.released, rail.moves) = (None, None, false);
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
        self.sync_side_rail(cx);
    }

    fn side_rail_press(&mut self, press: Press, window: &Window, cx: &mut Context<Self>) {
        match press {
            Press::Comment => {
                self.error = self.comment_start(Origin::User, false, window, cx).err();
                cx.notify();
            }
            Press::NewTask => {
                self.with_origin(Origin::User, |this| this.new_task(window, cx));
                // The box is in ottospace's window: it comes forward with it.
                if !test_run() {
                    if let Some(view) = ns_view(window) {
                        // SAFETY: GPUI's own view, on the main thread.
                        unsafe { ottospace_mac::window::unminimize(view) };
                    }
                    cx.activate(true);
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
        let drawn = format!("{shown:?} {target:?} {}", self.model.comment.is_some());
        let redraw = drawn != self.side_rail.drawn;
        self.side_rail.drawn = drawn;
        let slot: float_panel::Slot = |ws, at| &mut ws.side_rail.panels[at];
        for (at, frame) in [shown.map(|rail| rail.frame), target.map(|target| target.frame)].into_iter().enumerate() {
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
        self.side_rail_view(window, cx).unwrap_or_else(|| div().into_any_element())
    }

    /// In a test run: the rail over the window, at its side.
    pub(crate) fn render_side_rail(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !test_run() {
            return None;
        }
        let side = self.model.side_rail()?.side;
        let view = self.side_rail_view(window, cx)?;
        let at = div().absolute().top(px(crate::TOP_BAR)).bottom_0().w(px(WIDTH as f32));
        let at = if side == Side::Left { at.left_0() } else { at.right_0() };
        Some(at.child(view).into_any_element())
    }

    /// The rail as far out as it has slid, over its sliver.
    fn side_rail_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rail = self.model.side_rail()?;
        let calm = crate::dial::calm().then_some(Why::ReduceMotion);
        let (share, moves) = self.side_rail.slide.frame(Anim::SideRail, rail.out, calm, SLIDE_MS, window);
        // In at last: the next tick lets clicks through.
        if std::mem::replace(&mut self.side_rail.moves, moves) && !moves {
            ottospace_mac::wake::post();
        }
        let left = rail.side == Side::Left;
        let (width, hidden) = (WIDTH as f32, (1. - share) * WIDTH as f32);
        let grip = div().w(px(18.)).h(px(5.)).border_t_1().border_b_1().border_color(rgb(theme::MUTED));
        let column = div()
            .id("side-rail")
            .absolute()
            .top_0()
            .left(px(if left { -hidden } else { hidden }))
            .w(px(width))
            .h_full()
            .py_2()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .bg(rgb(theme::BACKGROUND))
            .border_color(rgb(theme::BORDER_STRONG))
            .map(|d| if left { d.border_r_1() } else { d.border_l_1() })
            .cursor_grab()
            // Held anywhere but on a button, it is dragged: the tick follows the pointer.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    let at = wheel::pointer();
                    this.side_rail.released = None;
                    this.side_rail.held = (!test_run()).then_some([at.x, at.y]);
                    ottospace_mac::wake::post();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .child(div().h(px(14.)).flex_none().flex().items_center().child(grip))
            .child(self.side_rail_cell(
                "comment",
                "icons/comment.svg",
                "Comment",
                self.model.comment.is_some(),
                Press::Comment,
                cx,
            ))
            .child(self.side_rail_cell("new-task", "icons/plus.svg", "New task", false, Press::NewTask, cx))
            .child(div().flex_1())
            .child(self.side_rail_cell(
                "pin",
                "icons/pin.svg",
                if rail.pinned { "Unpin" } else { "Pin" },
                rail.pinned,
                Press::Pin,
                cx,
            ));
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

    /// Its label is under its icon: a tooltip would be cut at the panel's edge.
    fn side_rail_cell(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        lit: bool,
        press: Press,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let color = rgb(if lit { theme::PRIMARY } else { theme::MUTED });
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(px(WIDTH as f32 - 4.))
            .h(px(44.))
            .rounded_md()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(svg().path(icon).size(px(18.)).text_color(color))
            .child(div().text_size(px(10.)).line_height(px(12.)).text_color(color).child(label))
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
