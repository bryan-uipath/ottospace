//! The top row's ‹: back a space (⌃-). A right click, or a hold, lists the spaces back by name
//! (the core's `MenuOf::Back`). Beside it ›: forward a space (⌃=).

use std::time::{Duration, Instant};

use gpui::{AnyView, Context, Div, MouseButton, Stateful, Window, div, prelude::*, px, svg};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::{Action, Origin, theme};

use ottospace_core::ax::Shortcut;

use crate::look::rgb;
use crate::{Tooltip, Workspace, commands};

/// The width of ‹ and › with their margins: the top row's spaces make room for them.
pub(crate) const BACK_ROOM: f32 = 56.;
/// How long a press is held before it lists the spaces back, as Safari's back button.
const HOLD: Duration = Duration::from_millis(400);

/// ‹ or ›, dimmed with nowhere to go.
fn arrow(id: &'static str, icon: &'static str, goes: bool, tip: String) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .w(px(24.))
        .h(px(24.))
        .mx(px(2.))
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .when(goes, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::SELECTED))))
        .when(!goes, |d| d.opacity(0.35))
        .child(svg().path(icon).size(px(16.)).text_color(rgb(theme::MUTED)))
        .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
}

impl Workspace {
    /// ‹, dimmed with nowhere to go back to. Its tip names where it goes.
    pub(crate) fn render_back(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let to = self.model.history_back().next().map(|of| self.model.space_title(of));
        let key = commands::action_key(&cx.key_bindings().borrow(), &crate::GoBack).map(Shortcut::Key);
        let tip = match &to {
            Some(name) => format!("Back to {name}  ⌃- · right-click for more"),
            None => "Back  ⌃-".into(),
        };
        arrow("go-back", "icons/go-back.svg", to.is_some(), tip)
            .child(self.controls.mark_key("top:back", key))
            // Its own: no press here moves or zooms the window, as the row's would.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.back_press(window, cx);
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.back_release(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.back_held = None))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    // Nothing back: no list, and no move that would end a mode.
                    if this.model.history_back().len() > 0 {
                        this.open_row_menu(MenuOf::Back, false, window, cx);
                    }
                }),
            )
    }

    /// ›, dimmed with nowhere to go forward to. Its tip names where it goes.
    pub(crate) fn render_forward(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let to = self.model.history_target(1).map(|of| self.model.space_title(of));
        let key = commands::action_key(&cx.key_bindings().borrow(), &crate::GoForward).map(Shortcut::Key);
        let tip = match &to {
            Some(name) => format!("Forward to {name}  ⌃="),
            None => "Forward  ⌃=".into(),
        };
        arrow("go-forward", "icons/go-forward.svg", to.is_some(), tip)
            .child(self.controls.mark_key("top:forward", key))
            // As ‹: no press here moves or zooms the window.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| {
                // Nothing forward: no move that would end a mode.
                if this.model.history_target(1).is_some() {
                    this.dispatch(Action::SpaceHistory { steps: 1 }, this.input, window, cx);
                }
            }))
    }

    /// A press on ‹: held past `HOLD`, the list opens; released before, it goes back.
    fn back_press(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.model.history_back().len() == 0 {
            return;
        }
        let pressed = Instant::now();
        self.back_held = Some(pressed);
        // Only the user's hold opens the list: a client's press is a click (the menu is the user's alone).
        if self.input != Origin::User {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.back_held == Some(pressed) {
                    this.back_held = None;
                    this.open_row_menu(MenuOf::Back, false, window, cx);
                }
            });
        })
        .detach();
    }

    /// Released on ‹ before the list opened: back one space.
    fn back_release(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.back_held.take().is_some() {
            self.dispatch(Action::SpaceHistory { steps: -1 }, self.input, window, cx);
        }
    }
}
