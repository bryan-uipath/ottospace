//! The Machines section (`workers` flag; `docs/ai/remote-workers/plan.md` §7): paired worker
//! machines, remote UIs and trusted networks, drawn from the model. Its controls are the user's.

use gpui::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb};
use ottospace_core::theme;

use crate::Workspace;
use crate::skills::sub_heading;

/// A muted line under a heading: what is there when nothing is.
fn hint(text: &'static str) -> gpui::AnyElement {
    div().px_2().pb_1().text_xs().text_color(rgb(theme::MUTED)).child(text).into_any_element()
}

impl Workspace {
    /// A heading, marked for tests (`machines:workers`), its count after it.
    fn machines_heading(&self, id: &'static str, label: &'static str, n: usize) -> gpui::AnyElement {
        div().child(sub_heading(label, n)).child(self.controls.mark(id)).into_any_element()
    }

    /// Workers, then remote UIs, then trusted networks, each under its heading. Empty until their slices.
    pub(crate) fn render_machines_section(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let children = vec![
            self.machines_heading("machines:workers", "Workers", 0),
            hint("None paired yet."),
            self.machines_heading("machines:remote", "Remote UIs", 0),
            hint("None yet."),
            self.machines_heading("machines:networks", "Trusted networks", 0),
            hint("None yet."),
        ];
        let list = div().id("machines").flex_1().flex().flex_col().p_2().gap(px(2.)).overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("machines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }
}
