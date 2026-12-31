//! The sections `config.ts` and `config.builtins.ts` give (`ottospace_core::model::own_sections`), in the shell: their
//! rows read by bun while one is open (`config_ts.rs`), and drawn as every section's.

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px, svg};
use ottospace_core::list::ListGroup;
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_sections::{Icon, Level, RowIcon, Tone};
use ottospace_core::{Action, Axis, Origin, Section, theme};

use crate::look::rgb;
use crate::{Mark, SECTIONS, Tooltip, Workspace, cut_text, now_ms, rect, row_meta, ui, well};

fn icon_of(icon: Icon) -> &'static str {
    match icon {
        Icon::Book => "icons/skills.svg",
        Icon::Clock => "icons/routines.svg",
        Icon::Folder => "icons/folder.svg",
        Icon::List => "icons/tasks.svg",
        Icon::Robot => "icons/robot.svg",
        Icon::Web => "icons/tool-web.svg",
    }
}

/// The control of an own section's cell, by its number: its title is the user's words, and controls are in the state.
pub(crate) fn rail_id(id: u16) -> String {
    format!("rail:own-{id}")
}

impl Workspace {
    /// A section's icon, on the rail and in its … menu.
    pub(crate) fn section_icon(&self, section: Section) -> &'static str {
        match section {
            Section::Own(id) => self.model.own_section(id).map_or("", |own| icon_of(own.section.icon)),
            _ => SECTIONS.iter().find(|(of, ..)| *of == section).map_or("", |(_, icon, _)| icon),
        }
    }

    /// The open section's rows, read when the core says they are due.
    pub(crate) fn tick_own_section(&mut self, window: &Window, cx: &mut Context<Self>) {
        let open = self.model.sidebar().filter(|section| matches!(section, Section::Own(_)));
        let opened = std::mem::replace(&mut self.own_open, open) != open;
        if self.model.own_due(opened, now_ms()) {
            self.dispatch(Action::ConfigTs(Step::SectionRead), Origin::System, window, cx);
        }
    }

    pub(crate) fn render_own_section(&self, id: u16, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lines = self.model.own_lines(id);
        let (failed, answered) = self.model.own_read(id);
        let say = |text: String, colour| div().px_2().pb_1().text_xs().text_color(rgb(colour)).child(text);
        let failed = failed.map(|why| say(format!("Can't read: {why}"), theme::ERROR));
        // Nothing is said until a first read says there is none.
        let empty = (lines.is_empty() && answered && failed.is_none())
            .then(|| self.model.own_section(id).map_or("", |own| &own.section.empty))
            .map(|text| say(if text.is_empty() { "Nothing here yet" } else { text }.into(), theme::MUTED));
        let (mut children, mut rows) = (Vec::new(), Vec::new());
        // `listed`: a line's place among list mode's rows, which a name over rows is not.
        let mut listed = 0;
        for (at, line) in lines.iter().enumerate() {
            // A row under no heading, after one with rows: a well of its own.
            if at > 0 && lines[at - 1].under.is_some() && line.under.is_none() {
                children.extend(well(std::mem::take(&mut rows), 0.));
            }
            match line.level {
                Level::Heading(count) => {
                    children.extend(well(std::mem::take(&mut rows), 0.));
                    let group = ListGroup::Own(id, line.key.clone());
                    let open = !self.model.is_folded(&group);
                    let (name, tip) = ((line.title.clone(), count), line.hover.clone());
                    let fold = Action::GroupFold { group };
                    let heading = self.group_heading(format!("own-group:{at}"), (open, listed), name, tip, fold, cx);
                    children.push(heading.into_any_element());
                }
                Level::Sub(count) => {
                    rows.push(sub_heading(&line.title, Some(count)).into_any_element());
                    continue;
                }
                Level::Row => rows.push(self.own_line(id, at, listed, cx)),
            }
            listed += 1;
        }
        children.extend(well(rows, 0.));
        let list = div().id("own-section").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(failed).children(empty).children(children);
        self.bars.tracked("own-section", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// The row at `at` of the lines, `listed` among list mode's.
    fn own_line(&self, id: u16, at: usize, listed: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.virtual_row(Some(listed), Some(Mark::Own(at)), crate::ROW, cx, move |this, cx| {
            let state = ui::State::focus(this.model.list == Some(listed));
            let Some(line) = this.model.own_lines(id).get(at).map(|line| (*line).clone()) else {
                return ui::list_row(("own", at), ui::Row::Inert, state);
            };
            // One that opens nothing does not look as if it did.
            let opens = this.model.own_opens(id, &line);
            let kind = if opens { ui::Row::Normal } else { ui::Row::Inert };
            let row = ui::list_row(("own", at), kind, state);
            // The whole title first: the row may cut it.
            let tip = line.hover.map_or(line.title.clone(), |hover| format!("{}\n{hover}", line.title));
            let icon = line.icon.map(|RowIcon::Link| {
                let icon = "icons/codicons/file-symlink-file.svg";
                svg().path(icon).flex_none().size(px(theme::ICON_SM)).text_color(rgb(theme::MUTED))
            });
            let title = cut_text(line.title).flex_1();
            let title = title.when(line.tone == Some(Tone::Error), |d| d.text_color(rgb(theme::ERROR)));
            row.when(line.tone == Some(Tone::Dim), |row| row.opacity(0.55))
                .child(title)
                .children(icon)
                .children(line.detail.map(row_meta))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                .when(opens, |row| {
                    let mark = this.controls.mark(format!("own:{at}"));
                    row.child(mark).on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                        let axis = if e.modifiers().shift { Axis::Down } else { Axis::Right };
                        if let Some(open) = this.model.own_open(&line.key, axis) {
                            this.dispatch(open, this.input, window, cx);
                        }
                    }))
                })
        })
    }

    /// Each section as the state gives it, never its words: whether it comes with Taloplex, and the open one's lines,
    /// each its kind and where it was drawn.
    pub(crate) fn own_sections_json(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let section = |own: ottospace_core::model::own_sections::Shown| {
            let open = self.model.sidebar() == Some(Section::Own(own.id));
            let (failed, answered) = self.model.own_read(own.id);
            let line = |(at, line): (usize, &&ottospace_core::model::own_sections::Line)| {
                let (kind, count) = match line.level {
                    Level::Heading(count) => ("heading", Some(count)),
                    Level::Sub(count) => ("name", Some(count)),
                    Level::Row => ("row", None),
                };
                let row = marks.get(&Mark::Own(at)).copied().map(rect);
                serde_json::json!({ "kind": kind, "count": count, "opens": self.model.own_opens(own.id, line), "row": row })
            };
            let rows: Vec<serde_json::Value> =
                self.model.own_lines(own.id).iter().enumerate().filter(|_| open).map(line).collect();
            let (id, built_in, failed) = (own.id, own.built_in, failed.is_some());
            serde_json::json!({ "own": id, "built_in": built_in, "read": answered, "failed": failed, "rows": rows })
        };
        self.model.own_sections().into_iter().map(section).collect()
    }
}

/// A name over rows in a well, and how many, if said: a folder's over its skills in a scope's well.
pub(crate) fn sub_heading(label: &str, count: Option<usize>) -> impl IntoElement + use<> {
    let muted = |text: String| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text);
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .pt_1()
        .child(div().text_xs().text_color(rgb(theme::MUTED)).child(label.to_string()))
        .children(count.map(|count| muted(format!("· {count}"))))
}
