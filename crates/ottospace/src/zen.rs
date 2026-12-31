//! Zen's drawing (`ottospace_core::model::zen`): the focused pane, or the ⌃G editor, alone under one
//! row, which holds the window's lights and the way out. Design: `docs/ai/zen.md`.

use gpui::{
    AnyView, AppContext, Context, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, px, svg,
};
use ottospace_core::ax::Shortcut;
use ottospace_core::model::{Action, PaneId};
use ottospace_core::theme;

use crate::look::rgb;
use crate::{FILL_ICONS, TOP_BAR, Tooltip, Workspace, Zen, commands};

impl Workspace {
    /// The zen pane over the whole window, while zen is on.
    pub(crate) fn render_zen(&self, cx: &mut Context<Self>) -> Option<Div> {
        let pane = self.model.pane(self.model.zen.as_ref()?.pane)?;
        // An app's own title bar covers its pane's header while live: the lights and the button go above it.
        let strip = self.zen_strip(pane.id).then(|| {
            let strip = div().h(px(TOP_BAR)).flex_none().px_2().flex().items_center().justify_end();
            strip.bg(rgb(theme::RAISED)).border_b_1().border_color(rgb(theme::BORDER)).child(self.zen_button(cx))
        });
        let body = div().flex_1().min_h_0().w_full().flex().child(self.render_pane(pane, cx));
        Some(div().size_full().flex().flex_col().children(strip).child(body))
    }

    /// The editor on a message alone over the whole window, its text in a column a page wide.
    pub(crate) fn render_editor_zen(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.model.editor_zen.then(|| {
            let editor = self.editor_body(cx);
            div().size_full().flex().flex_col().bg(rgb(theme::BACKGROUND)).child(editor)
        })
    }

    /// Zen draws a row of its own over pane `id`, not in its header.
    fn zen_strip(&self, id: PaneId) -> bool {
        self.hosted.get(&id).is_some_and(|hosted| hosted.bar > 0.)
    }

    /// Pane `id`'s header is zen's one row: as tall as the top row, clear of the window's lights.
    pub(crate) fn zen_header(&self, id: PaneId) -> bool {
        self.model.zen.as_ref().is_some_and(|zen| zen.pane == id) && !self.zen_strip(id)
    }

    /// The way out, beside ⌘⇧↵.
    pub(crate) fn zen_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.zen_icon("zen:leave", FILL_ICONS[1], "Leave zen · ⌘⇧↵", cx).on_click(cx.listener(|this, _, window, cx| {
            this.dispatch(Action::ZenLeave, this.input, window, cx);
        }))
    }

    /// Zen's icon button, in or out.
    pub(crate) fn zen_icon(
        &self,
        control: &'static str,
        icon: &'static str,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Sneak mode shows the key, not letters.
        let key = commands::action_key(&cx.key_bindings().borrow(), &Zen).map(Shortcut::Key);
        div()
            .id(control)
            .relative()
            .flex_none()
            .w(px(28.))
            .h(px(22.))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(svg().path(icon).size(px(16.)).text_color(rgb(theme::MUTED)))
            .child(self.controls.mark_key(control, key))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }
}
