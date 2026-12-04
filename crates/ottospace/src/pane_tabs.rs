//! A pane's tab strip (`pane_tabs`, `docs/ai/pane-tabs.md`): in the header of a pane of several
//! tabs, each tab's title and ×, the shown one lifted. A click shows a tab, a drag carries it.

use gpui::{
    AnyElement, AppContext, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, rgb,
};
use ottospace_core::model::{Action, PaneId};
use ottospace_core::theme;

use crate::{DragChip, DraggedPane, Workspace, cut_text};

/// A tab never narrower: its title cut, its × still there.
const TAB_MIN: f32 = 56.;

impl Workspace {
    /// The strip of the stack `id` shows, if it shows one.
    pub(crate) fn pane_tab_strip(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stack = self.model.stacks.iter().find(|stack| stack.shown == id)?;
        let tabs = stack.tabs.iter().filter_map(|tab| self.model.pane(*tab)).map(|pane| {
            let (tab, shown, label) = (pane.id, pane.id == id, self.pane_label(pane));
            let workspace = cx.weak_entity();
            let drag = label.clone();
            div()
                .id(("pane-tab", tab))
                .flex()
                .flex_shrink()
                .min_w(px(TAB_MIN))
                .items_center()
                .gap_1()
                .px_2()
                .py(px(1.))
                .rounded_sm()
                .cursor_pointer()
                .relative()
                .map(|d| match shown {
                    true => d.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)),
                    false => d.text_color(rgb(theme::MUTED)).hover(|s| s.text_color(rgb(theme::TEXT))),
                })
                .child(cut_text(label).flex_1())
                .child(
                    div()
                        .id(("pane-tab-close", tab))
                        .flex_none()
                        .relative()
                        .hover(|s| s.text_color(rgb(theme::ERROR)))
                        .child("×")
                        .child(self.controls.mark(format!("pane-tab-close:{tab}")))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| this.close_pane(tab, window, cx))),
                )
                .child(self.controls.mark(format!("pane-tab:{tab}")))
                // The tab's own press: it is shown and focused, not the pane under the header.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(Action::Focus { pane: tab }, this.input, window, cx);
                    }),
                )
                // A tab dragged out goes where it is dropped, as its pane's header would.
                .on_drag(DraggedPane(tab), move |_, offset, window, cx| {
                    let at = window.mouse_position();
                    let _ = workspace.update(cx, |this, cx| this.pane_drag_move(tab, at, window, cx));
                    cx.new(|_| DragChip { label: drag.clone(), offset })
                })
        });
        let strip = div().flex().flex_1().min_w_0().gap_1().items_center().overflow_hidden().children(tabs);
        Some(strip.into_any_element())
    }
}
