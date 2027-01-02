//! The sections `config.ts` and `config.builtins.ts` give (`ottospace_core::model::own_sections`), in the shell: their
//! rows read by bun while one is open (`config_ts.rs`), and drawn as every section's.

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::list::ListGroup;
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_sections::{Fact, FactIcon, FactTone, Icon, Line, OfferIcon, RowIcon, Tone};
use ottospace_core::{Action, Axis, Origin, Section, theme};

use crate::explorer_pane::{self, icon_svg};
use crate::look::rgb;
use crate::{Mark, SECTIONS, Tooltip, Workspace, cut_text, now_ms, rect, row_meta, ui, well};

/// A row, whose actions show as the pointer is on it.
const ROW_GROUP: &str = "own-row";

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

/// What is before a row's title; a link's mark is after it. `open`: it is a heading unfolded.
fn row_icon(icon: &RowIcon, open: Option<bool>) -> Option<gpui::AnyElement> {
    let svg = match icon {
        RowIcon::Link => return None,
        RowIcon::Emoji(emoji) => {
            let cell = div().flex_none().w(px(14.)).overflow_hidden().text_xs().child(emoji.clone());
            return Some(cell.into_any_element());
        }
        RowIcon::Web => "icons/tool-web.svg",
        RowIcon::Robot => "icons/robot.svg",
        RowIcon::Folder => explorer_pane::icon("", true, open == Some(true), false),
        RowIcon::File(name) => explorer_pane::icon(name.rsplit('/').next().unwrap_or_default(), false, false, false),
    };
    Some(icon_svg(svg).into_any_element())
}

/// A pin, some text or both.
fn fact(Fact { text, icon, tone }: &Fact) -> gpui::Div {
    let colour = match tone {
        Some(FactTone::Warning) => theme::WARNING,
        Some(FactTone::NeedsYou) => theme::NEEDS_YOU,
        Some(FactTone::Error) => theme::ERROR,
        None => theme::MUTED,
    };
    let pin = |FactIcon::Pin| gpui::svg().path("icons/pin.svg").size(px(10.)).flex_none().text_color(rgb(colour));
    let text = (!text.is_empty()).then(|| row_meta(text.clone()).text_color(rgb(colour)));
    div().flex().flex_none().items_center().gap_1().children(icon.map(pin)).children(text)
}

/// The open own section's own action at `at`, as its header's + or its empty row takes it.
pub(crate) fn act_of_section(at: u8) -> Action {
    Action::ConfigTs(Step::RowAct { key: None, at, axis: Axis::Right })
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

    /// The place of the row `key` among the section's lines on show.
    pub(crate) fn own_at(&self, id: u16, key: &str) -> Option<usize> {
        self.model.own_lines(id).iter().position(|line| line.key == key)
    }

    /// The menu of a row, or of the header's +: at the pointer `at`, a right click's.
    pub(crate) fn own_menu(
        &mut self,
        key: Option<String>,
        at: Option<gpui::Point<gpui::Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match (self.model.own_menu(key), at) {
            (Some(menu), Some(at)) => self.open_row_menu_at(menu, at, window, cx),
            (Some(menu), None) => self.open_row_menu(menu, self.model.sneak.is_some(), window, cx),
            (None, _) => {}
        }
    }

    /// What the row at `at` offers, at its end on hover: the first two with an icon, then its ⋯. None: nothing.
    fn own_words(&self, id: u16, line: &Line, at: usize, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let menu = self.model.own_menu(Some(line.key.clone()))?;
        let open = self.model.row_menu_of() == Some(&menu);
        let shown = self.model.list == Some(at) || self.model.sneak.is_some() || open;
        let icons = line.actions.iter().enumerate().filter_map(|(nth, offer)| {
            let icon = match offer.icon? {
                OfferIcon::Plus => "icons/plus.svg",
                OfferIcon::File => "icons/tool-file.svg",
            };
            Some((nth, icon, offer.title.clone()))
        });
        let icons: Vec<_> = icons.take(2).collect();
        // A menu by a right click is placed by the row's own control, which one that opens nothing has not.
        let all = icons.len() == line.actions.len() && (line.count.is_some() || self.model.own_opens(id, line));
        let icons = icons.into_iter().map(|(nth, icon, title)| {
            let key = Some(line.key.clone());
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                let axis = if window.modifiers().shift { Axis::Down } else { Axis::Right };
                let act = Step::RowAct { key: key.clone(), at: nth as u8, axis };
                this.row_menu_act(Action::ConfigTs(act), window, cx)
            };
            self.icon_word(format!("own-act:{at}:{nth}"), (icon, title), click, cx)
        });
        let words = crate::words::words(ROW_GROUP, shown).top_0().bottom_0().items_center().children(icons);
        let dots = (!all).then(|| self.row_dots(("own-menu", at), format!("own-menu:{at}"), menu, cx));
        Some(words.children(dots))
    }

    /// A line being typed for an action, in a box of its own.
    fn own_field(&self, hint: &str, cx: &mut Context<Self>) -> gpui::Div {
        let field = div().px_2().py_0p5().rounded_md().border_1().border_color(rgb(theme::MARK));
        field.text_size(px(13.)).child(self.render_field_saying("own", hint.to_string().into(), cx))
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
        let adds: Vec<_> = (self.model.own_offers(id, None).iter().enumerate().filter(|_| empty.is_some()))
            .map(|(at, offer)| self.empty_add(at, format!("own-empty:{at}"), offer.title.clone(), None, cx))
            .collect();
        let typed = self.model.own_typing(id, None).map(|hint| self.own_field(hint, cx).mx_2().mt_2());
        let (mut children, mut rows) = (Vec::new(), Vec::new());
        for (at, line) in lines.iter().enumerate() {
            // A row under no heading, after one with rows: a well of its own.
            if at > 0 && lines[at - 1].depth > 0 && line.depth == 0 {
                children.extend(well(std::mem::take(&mut rows), 0.));
            }
            match line.count {
                Some(count) if line.depth == 0 => {
                    children.extend(well(std::mem::take(&mut rows), 0.));
                    let group = ListGroup::Own(id, line.key.clone());
                    let open = !self.model.own_folded(id, line);
                    let (name, tip) = ((line.title.clone(), count), line.hover.clone());
                    let fold = Action::GroupFold { group };
                    let heading = self.group_heading(format!("own-group:{at}"), (open, at), name, tip, fold, cx);
                    let (key, words) = (line.key.clone(), self.own_words(id, line, at, cx));
                    let menu = words.is_some();
                    let heading = heading.group(ROW_GROUP).relative().children(words).when(menu, |heading| {
                        heading.on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.own_menu(Some(key.clone()), Some(e.position), window, cx)
                            }),
                        )
                    });
                    children.push(heading.into_any_element());
                }
                _ => rows.push(self.own_line(id, at, cx)),
            }
            // What a heading asks for goes in it.
            if let Some(hint) = line.count.and_then(|_| self.model.own_typing(id, Some(&line.key))) {
                rows.push(self.own_field(hint, cx).into_any_element());
            }
        }
        children.extend(well(rows, 0.));
        let list = div().id("own-section").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list =
            list.track_scroll(&self.list_scroll).children(failed).children(empty).children(adds).children(children);
        let list = self.bars.tracked("own-section", list, &self.list_scroll, theme::RAISED).min_h(px(0.));
        // Over the list, however far that is scrolled.
        div().flex_1().min_h_0().flex().flex_col().children(typed).child(list)
    }

    /// The row at `at` of the lines: one that opens a file, or a heading in a heading, drawn as a machine's repository.
    fn own_line(&self, id: u16, at: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.virtual_row(Some(at), Some(Mark::Own(at)), crate::ROW, cx, move |this, cx| {
            let state = ui::State::focus(this.model.list == Some(at));
            let lines = this.model.own_lines(id);
            let Some(line) = lines.get(at).map(|line| (*line).clone()) else {
                return ui::list_row(("own", at), ui::Row::Inert, state);
            };
            let indent = line.depth.saturating_sub(1);
            if let Some(task) = line.task {
                // Its dot is where the rows it is among have their chevron.
                let row = this.task_under("own-task", task, at, ui::indent(indent), cx);
                let row = row.children(line.detail.map(row_meta));
                return row.child(this.controls.mark(format!("project-task:{task}")));
            }
            // One that does not fold lines up with those of its top heading that do.
            let (before, after) = lines.split_at(at);
            let near =
                before.iter().rev().take_while(|of| of.depth > 0).chain(after.iter().take_while(|of| of.depth > 0));
            let gap = line.count.is_none() && line.check.is_none() && near.into_iter().any(|of| of.count.is_some());
            // One that opens nothing does not look as if it did.
            let opens = this.model.own_opens(id, &line);
            let kind = if opens || line.count.is_some() { ui::Row::Normal } else { ui::Row::Inert };
            let row = ui::nested(ui::list_row(("own", at), kind, state), indent);
            let open = line.count.map(|_| !this.model.own_folded(id, &line));
            // The whole title first: the row may cut it. Then what its icons stand for.
            let agents: Vec<_> = line.runners.iter().map(|runner| runner.spec().display).collect();
            let agents = Some(agents.join(", ")).filter(|agents| !agents.is_empty());
            let tip: Vec<_> = [Some(line.title.clone()), agents, line.hover.clone()].into_iter().flatten().collect();
            let tip = tip.join("\n");
            let words = this.own_words(id, &line, at, cx);
            // What is at its end gives way to them.
            let hides = words.is_some();
            let hint = line.count.is_none().then(|| this.model.own_typing(id, Some(&line.key))).flatten();
            let field = hint.map(|hint| {
                div().flex_1().min_w_0().child(this.render_field_saying("own", hint.to_string().into(), cx))
            });
            let (right, menu) = (line.key.clone(), hides);
            let title = cut_text(line.title).flex_1();
            let title = title.when(line.tone == Some(Tone::Error), |d| d.text_color(rgb(theme::ERROR)));
            let title = title.when(line.check == Some(true), |d| d.line_through().text_color(rgb(theme::MUTED)));
            let counted = line.count.filter(|_| line.counted).map(|count| count.to_string());
            let row = row.group(ROW_GROUP).relative();
            row.when(line.tone == Some(Tone::Dim), |row| row.opacity(0.55))
                .children(open.map(ui::fold_cell))
                .children(gap.then(ui::fold_gap))
                .children(line.check.map(|done| crate::conversation::task_box(done).mt_0()))
                .children(line.icon.as_ref().and_then(|icon| row_icon(icon, open)))
                .child(field.map_or_else(|| title.into_any_element(), IntoElement::into_any_element))
                .when(line.icon == Some(RowIcon::Link), |row| {
                    row.child(icon_svg("icons/codicons/file-symlink-file.svg"))
                })
                .children(
                    line.facts.iter().map(|of| fact(of).when(hides, |d| d.group_hover(ROW_GROUP, |s| s.invisible()))),
                )
                .children(line.detail.or(counted).map(row_meta))
                .children(words)
                .when(menu, |row| {
                    row.on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.own_menu(Some(right.clone()), Some(e.position), window, cx)
                        }),
                    )
                })
                .children(line.runners.iter().map(|runner| icon_svg(runner.spec().icon)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                .when(open.is_some(), |row| {
                    let fold = Action::GroupFold { group: ListGroup::Own(id, line.key.clone()) };
                    row.child(this.controls.mark(format!("own-group:{at}"))).on_click(cx.listener(
                        move |this, _, window, cx| {
                            drop(this.dispatch(fold.clone(), this.input, window, cx));
                        },
                    ))
                })
                .when(opens && open.is_none(), |row| {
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
            let line = |(at, line): (usize, &&Line)| {
                let kind = if line.task.is_some() {
                    "task"
                } else if line.count.is_some() {
                    "heading"
                } else {
                    "row"
                };
                let (count, facts) = (line.count, line.facts.len());
                // Its rows are there, or it does not fold.
                let open = line.count.map(|_| !self.model.own_folded(own.id, line));
                let row = marks.get(&Mark::Own(at)).copied().map(rect);
                serde_json::json!({ "kind": kind, "depth": line.depth, "count": count, "opens": self.model.own_opens(own.id, line),
                    "open": open, "check": line.check, "facts": facts, "actions": self.model.own_offers(own.id, Some(&line.key)).len(), "row": row })
            };
            let rows: Vec<serde_json::Value> =
                self.model.own_lines(own.id).iter().enumerate().filter(|_| open).map(line).collect();
            let (id, built_in, failed) = (own.id, own.built_in, failed.is_some());
            serde_json::json!({ "own": id, "built_in": built_in, "read": answered, "failed": failed, "rows": rows })
        };
        self.model.own_sections().into_iter().map(section).collect()
    }
}

/// A name over rows in a well, and how many, if said.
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
