//! The pane on the rail's display (`ottospace_core::model::stage`): drawn in the code backdrop's window, with its
//! keyboard; and its line in ottospace's window, where it was.

use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use ottospace_core::model::stage;
use ottospace_core::terminal::Button;
use ottospace_core::{Action, Node, Origin, PaneId, theme};

use super::test_run;
use crate::Workspace;
use crate::look::rgb;

/// The line's height in ottospace's window.
const LINE: f32 = 28.;

impl Workspace {
    /// The pane in `room` of the backdrop's window.
    pub(super) fn stage_view(
        &mut self,
        pane: PaneId,
        room: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !test_run() {
            self.controls.begin_stage(window);
            // ottospace's window, covered, draws no frame that would ask for the next output.
            self.output = false;
            self.chat_pages_sync();
        }
        let pane = self.model.pane(pane)?.clone();
        let drawn = self.render_pane(&pane, cx).into_any_element();
        let back = div().id("side-rail-stage").relative().size_full().overflow_hidden();
        // The code's city may be on a live layer under this window's content: over it.
        let back = match self.rail_background(window) {
            Some(around) => {
                self.rail_city_still(window);
                back.child(around)
            }
            None => back.bg(rgb(theme::BACKGROUND)),
        };
        let release = |button: MouseButton, of: Button| {
            (
                button,
                cx.listener(move |this: &mut Self, e: &gpui::MouseUpEvent, _, _| {
                    this.terminal_release(of, Some(e.position), e.modifiers);
                    if of == Button::Left {
                        this.dragging = None;
                    }
                }),
            )
        };
        let (left, right, middle) = (
            release(MouseButton::Left, Button::Left),
            release(MouseButton::Right, Button::Right),
            release(MouseButton::Middle, Button::Middle),
        );
        let id = pane.id;
        let back = back
            // As the workspace's root: a selection, and a program's mouse.
            .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| this.mouse_move(e, &[id], cx)))
            .on_mouse_up(left.0, left.1)
            .on_mouse_up(right.0, right.1)
            .on_mouse_up(middle.0, middle.1)
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, _, _| {
                    this.terminal_release(Button::Left, None, e.modifiers);
                    this.dragging = None;
                }),
            )
            .capture_any_mouse_down(cx.listener(|this, e, window, cx| {
                this.press_first(e, window, cx);
                this.side_rail.diff_take = !test_run();
                ottospace_mac::wake::post();
            }));
        let menu = (!test_run()).then(|| self.render_row_menu(window, cx)).flatten();
        let at = div().absolute().left(room.origin.x).top(room.origin.y).w(room.size.width).h(room.size.height);
        Some(back.child(at.flex().child(drawn)).children(menu).into_any_element())
    }

    /// The open row menu is of a pane in the backdrop's window: drawn there, not in ottospace's.
    pub(crate) fn stage_menu_away(&self) -> bool {
        !test_run() && self.model.row_menu().is_some_and(|(menu, _)| self.model.stage_menu(&menu.row))
    }

    /// `Bring back`, in its header there.
    pub(crate) fn stage_back(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.model.stage() == Some(id)).then(|| self.stage_word("stage-back", "Bring back", stage::toggled(id), cx))
    }

    fn stage_word(&self, id: &'static str, word: &'static str, action: Action, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id(id)
            .relative()
            .flex_none()
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(word)
            .child(self.controls.mark(id))
            // The press must not reach the header: it would focus the pane, or start a drag.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                drop(this.dispatch(action.clone(), this.input, window, cx));
            }))
            .into_any_element()
    }

    /// ottospace's panes, and under them where the one moved from here is.
    pub(crate) fn stage_line(&self, tree: Option<AnyElement>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(id) = self.model.stage_away() else { return tree };
        let tree = tree?;
        let pane = self.model.pane(id)?;
        let says = format!("{} is on display two", self.pane_title(pane));
        let name = div().id("stage-go").relative().min_w_0().truncate().cursor_pointer().child(says);
        let name = name.child(self.controls.mark("stage-go")).hover(|s| s.text_color(rgb(theme::TEXT)));
        let name = name.on_click(cx.listener(move |this, _, window, cx| {
            drop(this.dispatch(Action::Focus { pane: id }, this.input, window, cx));
        }));
        let line = div().flex_none().h(px(LINE)).px_3().flex().items_center().gap_3().text_xs();
        let line = line.border_t_1().border_color(rgb(theme::BORDER)).bg(rgb(theme::RAISED));
        let line = line.text_color(rgb(theme::MUTED)).child(name);
        let line = line.child(self.stage_word("stage-line-back", "Bring back", stage::toggled(id), cx));
        let panes = div().flex_1().min_h_0().w_full().flex().child(tree);
        Some(div().flex_1().min_w_0().h_full().flex().flex_col().child(panes).child(line).into_any_element())
    }

    /// `node` is the moved pane alone.
    pub(crate) fn stage_leaf(&self, node: &Node) -> bool {
        matches!(node, Node::Leaf(id) if self.model.stage() == Some(*id))
    }

    /// A key in its window: what ottospace's own window would do with it.
    pub(super) fn stage_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // ⌃⇥ and the like are bindings of ottospace's window (⌘ keys: `stage_typed`).
        let bound = |keystroke: &gpui::Keystroke| {
            let keys = cx.key_bindings();
            let bound = !keys.borrow().all_bindings_for_input(std::slice::from_ref(keystroke)).is_empty();
            bound
        };
        if event.keystroke.modifiers.control && bound(&event.keystroke) {
            cx.stop_propagation();
            return self.stage_typed(&event.keystroke, cx);
        }
        self.key_down(event, window, cx);
    }

    /// A shortcut pressed there is ottospace's: carried out in its window.
    pub(super) fn stage_typed(&self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) {
        let (main, keystroke) = (self.main_window, keystroke.clone());
        cx.defer(move |cx| drop(main.update(cx, |_, window, cx| window.dispatch_keystroke(keystroke, cx))));
    }

    /// Each tick: its window has the keyboard while its pane does; else ottospace's has. True: a pane is there.
    pub(super) fn stage_keys_follow(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let there = self.model.stage().is_some();
        let was = std::mem::replace(&mut self.side_rail.staged, there);
        if !there && !was {
            return false;
        }
        let handle = self.side_rail.panels[6].handle();
        let view = handle.and_then(|handle| handle.update(cx, |_, w, _| crate::ns_view(w)).ok()).flatten();
        // SAFETY: GPUI's own view of a live window, on the main thread.
        let is_key = |view| unsafe { ottospace_mac::window::is_key(view) };
        let has = view.is_some_and(is_key);
        let clicked = std::mem::take(&mut self.side_rail.diff_take);
        match self.model.stage_keys() {
            // Clicked, over another app too; or gone to from ottospace's window.
            true if !has && (clicked || crate::ns_view(window).is_some_and(is_key)) => {
                if let Some(view) = view {
                    // SAFETY: as above. The app in front stays there.
                    unsafe { ottospace_mac::window::take_keys(view) };
                }
            }
            // The palette, a list, another pane, or none there any more: ottospace's window has them.
            false if has => self.side_rail_main_forward(cx),
            _ => {}
        }
        there
    }

    /// `window` is the backdrop's, with a pane in it: what is done there is about ottospace's window.
    pub(super) fn stage_window(&self, window: &Window) -> bool {
        self.model.stage().is_some() && self.side_rail_code_window(window)
    }

    /// Of a test run, which has one window: the pane there is in it.
    pub(crate) fn state_panes(&self) -> Vec<PaneId> {
        if test_run() { self.model.seen_panes() } else { self.model.drawn_panes() }
    }

    /// ⌃⌘O: the focused pane over, or back. Held down, once.
    pub(crate) fn stage_press(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input != Origin::User || !ottospace_mac::window::key_repeating() {
            let action = Action::SideRail(super::Act::Move { pane: None });
            drop(self.dispatch(action, self.input, window, cx));
        }
    }
}
