//! The drawer's right rail in the shell: a narrow column at the window's right edge, always
//! shown. On top an item for each task of the workspace and + for a new task here; at the foot,
//! below a divider, the transcript, idle or recording; the drawer collapsed, ← to open it. Which
//! items, their order and which is selected are the core's (`ottospace_core::model::rail`).

use gpui::{AnyElement, AnyView, Context, Div, Stateful, Window, div, prelude::*, px, svg};
use ottospace_core::listen::Status;
use ottospace_core::model::rail::RailItem;
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{Tooltip, Workspace, rect, ui};

/// The rail's width, and +'s, in points.
pub(crate) const WIDTH: f32 = 48.;

/// The control id of an item: `drawer-rail:transcript`, `drawer-rail:3`.
fn control(item: RailItem) -> String {
    match item {
        RailItem::Transcript => "drawer-rail:transcript".into(),
        RailItem::Task { id } => format!("drawer-rail:{id}"),
    }
}

impl Workspace {
    /// Right of the panes: the drawer's place, `width` wide with its rail at the right edge, always
    /// shown. In the place, what the core says is there: the inspector, a capture's draft, the
    /// transcript, the new-task box, the conversation or a brief. Nothing: the drawer is collapsed,
    /// the rail alone. With the width drawn, and the body to draw over the panes as an overlay.
    pub(crate) fn render_right(&self, width: f32, cx: &mut Context<Self>) -> (AnyElement, f32, Option<AnyElement>) {
        let body = self.drawer_body((width - self.drawer_rail_width()).max(0.), cx);
        // No rail: the body alone, over the panes.
        (div().into_any_element(), 0., body)
    }

    /// What the core says is in the drawer's place, `inner` wide: none while it is collapsed.
    pub(crate) fn drawer_body(&self, inner: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The inspector is in its pane (`Kind::Inspector`), the transcript over the left rail
        // (`overlays_drawn`): not here.
        self.render_draft(cx).or_else(|| self.render_drawer(inner, cx))
    }

    /// The drawer rail's width: none.
    pub(crate) fn drawer_rail_width(&self) -> f32 {
        0.
    }

    /// What an item shows, and its hover: the transcript's waveform, grey while idle, in the
    /// accent while one is on, with a red dot while it records; a task's badge, whose dot is its
    /// state's colour.
    pub(crate) fn rail_face(&self, item: RailItem) -> Option<(AnyElement, gpui::SharedString)> {
        match item {
            RailItem::Transcript => {
                let status = self.model.listen.on.as_ref().map(|on| on.status);
                let recording = status == Some(Status::On);
                let colour = if status.is_some() { theme::PRIMARY } else { theme::MUTED };
                let wave = svg().path("icons/waveform.svg").size(px(20.)).text_color(rgb(colour));
                let face = div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(wave)
                    .when(recording, |d| d.child(recording_dot()));
                let tip = match status {
                    None => "Transcript: not listening",
                    Some(Status::On) => "Transcript: recording",
                    Some(Status::Paused) => "Transcript: paused",
                    Some(Status::Starting) => "Transcript: starting",
                };
                Some((face.into_any_element(), tip.into()))
            }
            RailItem::Task { id } => {
                let task = self.model.tasks.get(id)?;
                let badge = self.task_badge(id, 22.)?;
                let label = self.model.worktree_label(id);
                let tip = label.map_or(task.title.clone(), |label| format!("{} · {label}", task.title));
                let face = div().size_full().flex().items_center().justify_center().child(badge);
                Some((face.into_any_element(), tip.into()))
            }
        }
    }

    /// The left rail's foot, under a divider: the tool sections (`tools`), then the transcript, its
    /// face as the drawer rail's was; a click shows it over the panes, again hides it.
    pub(crate) fn rail_tools(&self, tools: Vec<Stateful<Div>>, cx: &mut Context<Self>) -> Div {
        // Folded, the transcript is in the …'s list (`rail_folded`).
        let transcript = (self.model.rail_transcript() && !self.model.rail_folded())
            .then(|| self.rail_face(RailItem::Transcript))
            .flatten()
            .map(|(face, tip)| {
                let shown = self.model.transcript_left();
                let accent = shown.then_some(theme::PRIMARY);
                ui::rail_cell("rail-transcript", ui::Side::Left, accent, ui::State::Rest)
                    .child(face)
                    .child(self.controls.mark("rail:transcript"))
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                    .on_click(cx.listener(|this, _, window, cx| this.rail_transcript(window, cx)))
            });
        let line = div().w(px(20.)).h(px(1.)).bg(rgb(theme::BORDER));
        let divider = div().flex_none().w_full().py(px(8.)).flex().justify_center().border_r_1();
        let divider = divider.border_color(rgb(theme::BORDER)).child(line);
        div().flex_none().flex().flex_col().child(divider).children(tools).children(transcript)
    }

    /// The left rail's transcript, clicked or its sneak label: shown, or hidden again.
    pub(crate) fn rail_transcript(&mut self, window: &Window, cx: &mut Context<Self>) {
        let show = Action::ListenShow { on: !self.model.listen_shown() };
        if let Some(why) = self.model.refusal(&show, self.input) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.dispatch(show, self.input, window, cx);
    }

    /// A click on an item, or its sneak label: shown, as whoever acts (a client's is refused).
    fn rail_click(&mut self, item: RailItem, window: &Window, cx: &mut Context<Self>) {
        if let Some(why) = self.model.refusal(&Action::RailSelect { item }, self.input) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.dispatch(Action::RailSelect { item }, self.input, window, cx);
    }

    /// A sneak label on the rail: `drawer-rail:transcript`, `drawer-rail:3`, `drawer-rail:new`.
    /// False: not the rail's.
    pub(crate) fn click_drawer_rail(
        &mut self,
        kind: &str,
        name: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if kind != "drawer-rail" {
            return false;
        }
        match name {
            "new" => self.new_task(window, cx),
            "transcript" => self.rail_click(RailItem::Transcript, window, cx),
            id => {
                if let Ok(id) = id.parse() {
                    self.rail_click(RailItem::Task { id }, window, cx);
                }
            }
        }
        true
    }

    /// The rail as the state shows it: each item's `kind`, `id` (a task's, else null),
    /// `section` (`workspace` on top, `everywhere` below the divider), `selected` (what the drawer shows: none while collapsed or beside the box) and where it
    /// was drawn (null: not drawn). Empty: no rail. Never a transcript's text.
    pub(crate) fn rail_json(&self) -> serde_json::Value {
        let selected = self.model.rail_shown();
        let row = |item: RailItem| {
            let (kind, id) = match item {
                RailItem::Transcript => ("transcript", None),
                RailItem::Task { id } => ("task", Some(id)),
            };
            let drawn = self.controls.bounds(&control(item)).map(rect);
            let section = item.section();
            serde_json::json!({"kind": kind, "id": id, "section": section, "selected": selected == Some(item), "rect": drawn})
        };
        serde_json::Value::Array(self.model.rail().into_iter().map(row).collect())
    }
}

/// The red dot at a cell's corner while the transcript records: the transcript's, or the left
/// rail's … with it folded.
pub(crate) fn recording_dot() -> Div {
    div()
        .absolute()
        .top(px(3.))
        .right(px(3.))
        .size(px(7.))
        .rounded_full()
        .bg(rgb(theme::RECORDING))
        .border_1()
        .border_color(rgb(theme::BACKGROUND))
}
