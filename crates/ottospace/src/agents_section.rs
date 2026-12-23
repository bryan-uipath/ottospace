//! The Agents section: each persona, what it runs, and the tasks it works
//! (`Model::personas`). A task's row opens its conversation, as in Tasks.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::list::ListRow;
use ottospace_core::model::Action;
use ottospace_core::model::personas::{Kind, Persona};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::theme;

use crate::look::rgb;
use crate::skills::sub_heading;
use crate::{
    Mark, Workspace, cut_text, mark, open_task, rect, row_meta, sidebar_row, task_title_cells, ui, well, words,
};

impl Workspace {
    pub(crate) fn render_agents_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let personas = self.model.personas();
        let built_in = personas.iter().filter(|p| p.kind != Kind::Saved).count();
        let yours = personas.len() - built_in;
        // The agent whose menu is open: its ⋯ stays shown.
        let menu_of = match self.model.row_menu().map(|(menu, _)| &menu.row) {
            Some(MenuOf::Row(ListRow::Agent(key))) => Some(key.clone()),
            _ => None,
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut at = 0;
        for (place, persona) in personas.into_iter().enumerate() {
            // Built-in agents, then the user's own, each under its name, as Skills' runners.
            if place == 0 {
                rows.push(sub_heading("Built-in", built_in).into_any_element());
            }
            if place == built_in && yours > 0 {
                rows.push(sub_heading("Yours", yours).into_any_element());
            }
            let menu_open = menu_of.as_deref() == Some(persona.key().as_str());
            rows.push(self.persona_row(&persona, at, menu_open, cx).into_any_element());
            at += 1;
            let tasks = if persona.folded { Vec::new() } else { persona.tasks };
            for id in tasks {
                // Under its agent's name: past the chevron's and the colour's columns.
                rows.push(self.virtual_row(Some(at), Some(Mark::AgentRow(at)), crate::ROW, cx, move |this, cx| {
                    let task = this.model.tasks.get(id).expect("task listed this frame");
                    let dot = div().flex_none().size(px(6.)).rounded_full();
                    let dot = dot.bg(rgb(task.group().map_or(theme::MUTED, theme::task)));
                    sidebar_row(("agent-task", id as usize), this.model.list == Some(at))
                        .pl(px(30.))
                        .child(dot)
                        .children(task_title_cells(task, this.model.briefing().names))
                        .on_click(open_task(id, cx))
                }));
                at += 1;
            }
        }
        let list = div().id("agents").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(well(rows, 0.));
        self.bars.tracked("agents", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// An agent's row, as a routine's: a chevron that folds its tasks (a click anywhere on the row
    /// does), its colour, its name and how many tasks, what it runs (red when it runs nothing);
    /// Memory, ✎ and ⋯ (its colour) over that on hover.
    fn persona_row(&self, persona: &Persona, at: usize, menu_open: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.model.list == Some(at);
        let key = persona.key();
        let fold = (!persona.tasks.is_empty()).then(|| ui::fold_mark(!persona.folded).text_color(rgb(theme::MUTED)));
        let fold = div().flex_none().w(px(10.)).flex().items_center().children(fold);
        let colour = crate::home::dot(theme::identity(Some(persona.colour)));
        let count = (!persona.tasks.is_empty()).then(|| row_meta(format!("{}", persona.tasks.len())));
        let detail = row_meta(persona.detail.clone())
            .when(persona.broken, |meta| meta.text_color(rgb(theme::ERROR)))
            .min_w_0()
            .flex_shrink()
            .truncate()
            .group_hover("agent-row", |s| s.invisible());
        // ✎: its file in a viewer, to comment on or edit (`AgentOpen`). A name no tag could name
        // gets none: the core refuses it.
        let edit = ottospace_core::agents::is_name(&persona.name).then(|| {
            let key = key.clone();
            let control = format!("agent-edit:{key}");
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.agent_draft(Action::AgentOpen { name: key.clone(), memory: false }, window, cx);
            };
            self.icon_word(control, ("icons/pen.svg", "Customize"), click, cx)
        });
        // Memory: its memory's file in a viewer (`AgentOpen` with `memory`). The dispatcher and the
        // briefer keep none.
        let memory = self.model.memory_of_row(&key).is_some().then(|| {
            let (control, key) = (format!("agent-memory:{key}"), key.clone());
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.agent_draft(Action::AgentOpen { name: key.clone(), memory: true }, window, cx);
            };
            self.word(control, ("Memory", "Its memory"), click, cx)
        });
        // ⋯: its colour, one of the tasks' palette.
        let menu = {
            let (control, key) = (format!("agent-menu:{key}"), key.clone());
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.open_row_menu(MenuOf::Row(ListRow::Agent(key.clone())), false, window, cx);
            };
            self.word(control, ("⋯", "Colour"), click, cx)
        };
        let inline = selected || menu_open || self.model.sneak.is_some();
        let hovered = words::words("agent-row", inline)
            .top_0()
            .bottom_0()
            .items_center()
            .children(memory)
            .children(edit)
            .child(menu);
        let fold_key = key.clone();
        sidebar_row(("agent-head", at), selected)
            .group("agent-row")
            .child(fold)
            .child(colour)
            .child(cut_text(persona.name.clone()).flex_shrink())
            .children(count)
            .child(div().flex_1())
            .child(detail)
            .child(hovered)
            .child(mark(&self.marks, Mark::AgentRow(at)))
            .child(self.controls.mark(format!("agent-fold:{key}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::AgentFold { name: fold_key.clone(), fold: None }, this.input, window, cx);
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
        let marks = self.marks.borrow();
        let drawn = |at: usize| serde_json::json!(marks.get(&Mark::AgentRow(at)).copied().map(rect));
        let mut at = 0;
        let mut rows = Vec::new();
        for persona in self.model.personas() {
            let mut row = serde_json::json!(persona);
            row["row"] = drawn(at);
            let shown = if persona.folded { 0 } else { persona.tasks.len() };
            row["task_rows"] = (at + 1..=at + shown).map(drawn).collect();
            at += 1 + shown;
            rows.push(row);
        }
        serde_json::json!({ "rows": rows })
    }
}
