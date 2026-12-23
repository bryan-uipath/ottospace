//! A pane's tab strip (`docs/ai/pane-tabs.md`): in the header of a pane of several
//! tabs, each tab's title and ×, the shown one lifted. A click shows a tab, a drag carries it.

use gpui::{
    AnyElement, AnyView, AppContext, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px,
};
use ottospace_core::model::{Action, PaneId};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::theme;

use crate::look::rgb;
use crate::{DraggedPane, Tooltip, Workspace, cut_text, pane_drag};

/// A tab never narrower: its title cut, its × still there.
const TAB_MIN: f32 = 56.;

impl Workspace {
    /// The strip of the stack `id` shows, if it shows one.
    pub(crate) fn pane_tab_strip(&self, id: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stack = self.model.stack_shown(id)?;
        let tabs = stack.tabs.iter().filter_map(|tab| self.model.pane(*tab)).map(|pane| {
            let (tab, shown, label) = (pane.id, pane.id == id, self.pane_label(pane));
            // A file's tab: its full path on hover; shown, a click opens its title's menu.
            let tip = self.title_tip(tab);
            let titled = shown && tip.is_some();
            let drag = pane_drag(cx.weak_entity(), tab, label.clone());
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
                .when(titled, |d| d.child(self.controls.mark(format!("title:{tab}"))))
                .when_some(tip, |d, tip| d.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone())))))
                // The press is the tab's, not the header's. Shown on the click, not the press: a
                // press that showed it would draw the header again under a new id, and a drag
                // begun with it would be lost.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| match titled {
                    true => this.open_row_menu(MenuOf::Title(tab), false, window, cx),
                    false => drop(this.dispatch(Action::Focus { pane: tab }, this.input, window, cx)),
                }))
                // A tab dragged out goes where it is dropped, as its pane's header would.
                .on_drag(DraggedPane(tab), drag)
        });
        // More tabs than fit scroll sideways.
        let strip = div().id(("pane-tabs", id)).flex().flex_1().min_w_0().gap_1().items_center().overflow_x_scroll();
        let strip = strip.children(tabs);
        Some(strip.into_any_element())
    }
}
