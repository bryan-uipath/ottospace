//! The Agents section (`agents` flag): each persona, what it runs, and the tasks it works
//! (`Model::personas`). A task's row opens its conversation, as in Tasks.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px, rgb};
use ottospace_core::features::Feature;
use ottospace_core::model::Action;
use ottospace_core::model::personas::Persona;
use ottospace_core::theme;

use crate::{Mark, Workspace, mark, open_task, rect, row_meta, sidebar_row, task_title_cells, ui, words};

impl Workspace {
    pub(crate) fn render_agents_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut children: Vec<AnyElement> = Vec::new();
        let mut at = 0;
        for persona in self.model.personas() {
            children.push(self.persona_heading(&persona, at, cx).into_any_element());
            at += 1;
            let tasks = if persona.folded { Vec::new() } else { persona.tasks };
            for id in tasks {
                children.push(self.virtual_row(Some(at), Some(Mark::AgentRow(at)), crate::ROW, cx, move |this, cx| {
                    let task = this.model.tasks.get(id).expect("task listed this frame");
                    let dot = div().flex_none().size(px(6.)).rounded_full();
                    let dot = dot.bg(rgb(task.group().map_or(theme::MUTED, theme::task)));
                    sidebar_row(("agent-task", id as usize), this.model.list == Some(at))
                        .pl(px(22.))
                        .child(dot)
                        .children(task_title_cells(task, this.on(Feature::TaskNames)))
                        .on_click(open_task(id, cx))
                }));
                at += 1;
            }
        }
        let list = div().id("agents").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("agents", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// A persona's heading, as a repository's in Repos: a chevron that folds its tasks (a click
    /// anywhere on the line does), its name, how many, and what it runs (red when it runs nothing);
    /// ✎ under the pointer.
    fn persona_heading(&self, persona: &Persona, at: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.model.list == Some(at);
        let detail = row_meta(persona.detail.clone())
            .when(persona.broken, |meta| meta.text_color(rgb(theme::ERROR)))
            .min_w_0()
            .flex_shrink()
            .truncate();
        // ✎: its file in a viewer, to comment on or edit (`AgentOpen`). A name no tag could name
        // gets none: the core refuses it.
        let edit = ottospace_core::agents::is_name(&persona.name).then(|| {
            let key = persona.key();
            let control = format!("agent-edit:{key}");
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.agent_draft(Action::AgentOpen { name: key.clone() }, window, cx);
            };
            self.icon_word(control, ("icons/pen.svg", "Customize"), click, cx)
        });
        let key = persona.key();
        let open = !persona.folded;
        let state = ui::State::focus(selected);
        ui::section_heading(("agent-head", at), open, persona.name.clone(), persona.tasks.len(), Some(detail), state)
            .group("agent-name")
            .when(at > 0, |d| d.mt_1())
            .mb_1()
            .child(words::words("agent-name", selected).top_0().bottom_0().items_center().children(edit))
            .child(mark(&self.marks, Mark::AgentRow(at)))
            .child(self.controls.mark(format!("agent-fold:{key}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::AgentFold { name: key.clone(), fold: None }, this.input, window, cx);
            }))
    }

    /// The section's + (`AgentDraft`) or a row's ✎ (`AgentOpen`, the box where the agent has no
    /// file). Where the box opened, the agents folder is made, so its agent can start in it.
    pub(crate) fn agent_draft(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(action, self.input, window, cx);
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
            let shown = if persona.folded { 0 } else { persona.tasks.len() };
            row["task_rows"] = (at + 1..=at + shown).map(drawn).collect();
            at += 1 + shown;
            rows.push(row);
        }
        serde_json::json!({ "on": on, "rows": rows })
    }
}
