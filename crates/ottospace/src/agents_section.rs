//! The Agents section: each persona, what it runs, and the tasks it works
//! (`Model::personas`). A task's row opens its conversation, as in Tasks.

use gpui::{AnyElement, AnyView, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::list::{ListGroup, ListRow};
use ottospace_core::model::Action;
use ottospace_core::model::personas::Persona;
use ottospace_core::row_menu::MenuOf;
use ottospace_core::theme;

use crate::look::rgb;
use crate::{Mark, Tooltip, Workspace, cut_text, mark, rect, row_meta, sidebar_row, ui, well, words};

impl Workspace {
    pub(crate) fn render_agents_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let personas = self.model.personas();
        // The agent whose menu is open: its ⋯ stays shown.
        let menu_of = match self.model.row_menu().map(|(menu, _)| &menu.row) {
            Some(MenuOf::Row(ListRow::Agent(key))) => Some(key.clone()),
            _ => None,
        };
        let mut groups: Vec<AnyElement> = Vec::new();
        let mut at = 0;
        // Built-in agents, then the user's own, each under a heading that folds.
        for of in personas.chunk_by(|a, b| a.group() == b.group()) {
            let group = of[0].group();
            let (control, name, tip) = match group {
                ListGroup::BuiltIn => {
                    ("agent-group:built-in", "Built-in", "Taloplex's own; a file of its name changes one")
                }
                _ => ("agent-group:global", "Global", "~/.ottospace/agents"),
            };
            let open = !self.model.is_folded(&group);
            let fold = Action::GroupFold { group };
            let name = (name.into(), of.len());
            let heading = self.group_heading(control.into(), (open, at), name, Some(tip.into()), fold, cx);
            groups.push(heading.into_any_element());
            at += 1;
            let mut rows: Vec<AnyElement> = Vec::new();
            for persona in of.iter().filter(|_| open) {
                let menu_open = menu_of.as_deref() == Some(persona.key().as_str());
                rows.push(self.persona_row(persona, at, menu_open, cx).into_any_element());
                at += 1;
                for id in persona.tasks.iter().copied().filter(|_| !persona.folded) {
                    // Under its agent's name: past the chevron's and the colour's columns.
                    rows.push(self.virtual_row(Some(at), Some(Mark::AgentRow(at)), crate::ROW, cx, move |this, cx| {
                        this.task_under("agent-task", id, at, 30., cx)
                    }));
                    at += 1;
                }
            }
            groups.extend(well(rows, 0.));
        }
        // Then each family's tag and the model it runs now; no task or menu of its own.
        let aliases = self.model.aliases();
        if !aliases.is_empty() {
            let open = !self.model.is_folded(&ListGroup::Latest);
            let (control, name) = ("agent-group:latest".into(), ("Latest models".into(), aliases.len()));
            let tip = "Each family's newest, by its @ tag";
            let fold = Action::GroupFold { group: ListGroup::Latest };
            groups.push(self.group_heading(control, (open, at), name, Some(tip.into()), fold, cx).into_any_element());
            let rows = aliases.into_iter().filter(|_| open).enumerate().map(|(place, alias)| {
                let tip = format!("@{} · {}", alias.name, alias.detail);
                // It opens nothing: no hover, no key.
                let row = ui::list_row(("agent-alias", place), ui::Row::Inert, ui::State::focus(false))
                    // Past the chevron's column, its name under the agents' colours.
                    .child(div().flex_none().w(px(10.)))
                    .child(div().flex_none().child(format!("@{}", alias.name)))
                    .child(div().flex_1())
                    .child(row_meta(alias.detail).min_w_0().flex_shrink().truncate())
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))));
                row.into_any_element()
            });
            groups.extend(well(rows.collect(), 0.));
        }
        let list = div().id("agents").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(groups);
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
        let (fold_key, row_of) = (key.clone(), ListRow::Agent(key.clone()));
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
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, e, window, cx| this.right_click_menu(&row_of, e, window, cx)),
            )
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
    /// runs nothing, its tasks, and where its row and its tasks' rows were drawn; `latest`, each
    /// family's tag and what it runs now.
    pub(crate) fn agents_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let drawn = |at: usize| serde_json::json!(marks.get(&Mark::AgentRow(at)).copied().map(rect));
        // Its place in the list, headings and all; none in a folded group.
        let listed = self.model.list_rows();
        let place = |key: String| listed.iter().position(|row| *row == ListRow::Agent(key.clone()));
        let mut rows = Vec::new();
        for persona in self.model.personas() {
            let mut row = serde_json::json!(persona);
            let at = place(persona.key());
            row["row"] = at.map(drawn).unwrap_or_default();
            let shown = if persona.folded || at.is_none() { 0 } else { persona.tasks.len() };
            let first = at.unwrap_or_default() + 1;
            row["task_rows"] = (first..first + shown).map(drawn).collect();
            rows.push(row);
        }
        serde_json::json!({ "rows": rows, "latest": self.model.aliases() })
    }
}
