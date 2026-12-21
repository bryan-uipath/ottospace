//! The Machines section (`workers` flag; `docs/ai/remote-workers/plan.md` §7): paired worker
//! machines, remote UIs and trusted networks, drawn from the model. Its controls are the user's.

use gpui::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb};
use ottospace_core::features::Feature;
use ottospace_core::theme;
use ottospace_core::workers::{Os, State, Worker};

use crate::skills::sub_heading;
use crate::{Workspace, cut_text, now_ms, row_meta, sidebar_row, well};

/// A muted line under a heading: what is there when nothing is.
fn hint(text: &'static str) -> gpui::AnyElement {
    div().px_2().pb_1().text_xs().text_color(rgb(theme::MUTED)).child(text).into_any_element()
}

/// `online`, `busy`, `reconnecting`, `offline · 12m`.
pub(crate) fn state_text(worker: &Worker, now: u64) -> String {
    match worker.state(now) {
        State::Online => "online".into(),
        State::Busy => "busy".into(),
        State::Reconnecting => "reconnecting".into(),
        State::Offline { since } => format!("offline · {}m", now.saturating_sub(since) / 60_000),
    }
}

fn os_name(os: Os) -> &'static str {
    match os {
        Os::Mac => "macOS",
        Os::Windows => "Windows",
        Os::Linux => "Linux",
    }
}

impl Workspace {
    /// Workers, then remote UIs, then trusted networks, each under its heading.
    pub(crate) fn render_machines_section(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let workers = &self.model.workers;
        let rows: Vec<gpui::AnyElement> = workers
            .iter()
            .enumerate()
            .map(|(at, worker)| {
                sidebar_row(("machine", at), false)
                    .child(cut_text(worker.name.clone()).flex_1())
                    .child(row_meta(format!("{} · {}", os_name(worker.os), state_text(worker, now))))
                    .into_any_element()
            })
            .collect();
        let mut children = vec![sub_heading("Workers", workers.len()).into_any_element()];
        if rows.is_empty() {
            children.push(hint("None paired yet."));
        }
        children.extend(well(rows, 0.));
        let remote = self.model.features.on(Feature::Remote);
        children.push(sub_heading("Remote UIs", 0).into_any_element());
        children.push(hint(match remote {
            true => "Phone and Quest reach this Mac through the dev transport (ottospace remote).",
            false => "None: the remote flag is off.",
        }));
        children.push(sub_heading("Trusted networks", 0).into_any_element());
        children.push(hint("None yet."));
        let list = div().id("machines").flex_1().flex().flex_col().p_2().gap(px(2.)).overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("machines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }
}
