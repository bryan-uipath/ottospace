//! The Agents section (`agents` flag): each persona, what it runs, and the tasks it works
//! (`Model::personas`). A task's row opens its conversation, as in Tasks.

use gpui::{AnyElement, AnyView, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px, rgb};
use ottospace_core::features::Feature;
use ottospace_core::model::Action;
use ottospace_core::model::personas::{Kind, Persona};
use ottospace_core::theme;

use crate::{Mark, Tooltip, Workspace, cut_text, mark, open_task, rect, row_meta, sidebar_row, task_title_cells};

impl Workspace {
    pub(crate) fn render_agents_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut children: Vec<AnyElement> = Vec::new();
        let mut at = 0;
        for persona in self.model.personas() {
            children.push(self.persona_row(&persona, at, cx).into_any_element());
            at += 1;
            for id in persona.tasks {
                let Some(task) = self.model.tasks.get(id) else { continue };
                let dot = div().flex_none().size(px(6.)).rounded_full();
                let dot = dot.bg(rgb(task.group().map_or(theme::MUTED, theme::task)));
                let row = sidebar_row(("agent-task", id as usize), self.model.list == Some(at)).pl(px(22.));
                let row = row
                    .child(dot)
                    .children(task_title_cells(task, self.on(Feature::TaskNames)))
                    .child(mark(&self.marks, Mark::AgentRow(at)))
                    .on_click(open_task(id, cx));
                children.push(row.into_any_element());
                at += 1;
            }
        }
        let list = div().id("agents").flex_1().flex().flex_col().gap_1().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("agents", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// A persona's row: its icon, name and what it runs (in red when it runs nothing).
    fn persona_row(&self, persona: &Persona, at: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = match persona.kind {
            Kind::Secretary => "icons/pen.svg",
            Kind::Assistant => "icons/mic.svg",
            Kind::Worker | Kind::Saved => "icons/agents.svg",
        };
        let icon = gpui::svg().path(icon).flex_none().size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED));
        let detail = row_meta(persona.detail.clone())
            .when(persona.broken, |meta| meta.text_color(rgb(theme::ERROR)))
            .min_w_0()
            .truncate();
        let count = (!persona.tasks.is_empty()).then(|| row_meta(persona.tasks.len().to_string()));
        // ✎ on hover (always while sneak labels): an agent drafts the change the user asks for.
        let group = format!("agent-row-{at}");
        let name = persona.name.clone();
        let edit = div()
            .id(("agent-edit", at))
            .relative()
            .flex_none()
            .px_1()
            .rounded_sm()
            .hover(|s| s.bg(rgb(theme::BACKGROUND)))
            .when(self.model.sneak.is_none(), |b| b.invisible().group_hover(group.clone(), |s| s.visible()))
            .child(gpui::svg().path("icons/pen.svg").size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED)))
            .child(self.controls.mark(format!("agent-edit:{}", persona.name)))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Customize".into()))))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.agent_draft(Some(name.clone()), window, cx);
            }));
        sidebar_row(("agent", at), self.model.list == Some(at))
            .group(group)
            .child(icon)
            .child(cut_text(persona.name.clone()).flex_none())
            .child(detail.flex_1())
            .children(count)
            // A name no tag could name gets no ✎: the core refuses its draft.
            .children(ottospace_core::agents::is_name(&persona.name).then_some(edit))
            .child(mark(&self.marks, Mark::AgentRow(at)))
    }

    /// The section's + (`name` none) or a row's ✎: the box, its line what the user wants of that
    /// agent. The agents folder is made first, so its agent can start in it.
    pub(crate) fn agent_draft(&mut self, name: Option<String>, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::AgentDraft { name }, self.input, window, cx);
        // Made once the core opened the box: a refused click writes nothing.
        if self.model.compose_agent.is_some()
            && let Some(dir) = crate::tags::agents_dir()
        {
            let _ = std::fs::create_dir_all(dir);
        }
    }

    /// The section as the state gives it: each persona's name, kind, what it runs, whether it
    /// runs nothing, its tasks, and where its row and its tasks' rows were drawn.
    pub(crate) fn agents_bar(&self) -> serde_json::Value {
        let on = self.on(Feature::Agents);
        let marks = self.marks.borrow();
        let drawn = |at: usize| serde_json::json!(marks.get(&Mark::AgentRow(at)).copied().map(rect));
        let mut at = 0;
        let mut rows = Vec::new();
        let personas = if on { self.model.personas() } else { Vec::new() };
        for persona in personas {
            let mut row = serde_json::json!(persona);
            row["row"] = drawn(at);
            row["task_rows"] = (at + 1..=at + persona.tasks.len()).map(drawn).collect();
            at += 1 + persona.tasks.len();
            rows.push(row);
        }
        serde_json::json!({ "on": on, "rows": rows })
    }
}
