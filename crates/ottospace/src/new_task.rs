//! The new-task box round its page (`chat_page::task_box`): its keys, its lists (the tag's dropdown, a
//! picker's), files, and what an ⌥-click points at.

use std::path::PathBuf;

use gpui::{
    Bounds, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, PathPromptOptions, Pixels, Point,
    Window, div, prelude::*, px,
};
use ottospace_core::complete::{self, Dropdown, Row};
use ottospace_core::model::pickers::{self, ATTACHED_MENU, Attached, PlaceTab};
use ottospace_core::model::{Pointed, TerminalInfo};
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::{Workspace, dialog, ui};

/// The dropdown's width, and a row's height: the shell knows its room from them.
const MENU_WIDTH: f32 = 340.;
const ROW: f32 = 26.;
/// A picker's list: wide enough for a model's id and its word of detail.
pub(crate) const PICKER_WIDTH: f32 = 280.;

/// A tag's colour, by its mark: in the line, and on the dropdown's kind marks.
pub fn tag_color(mark: char) -> theme::Token {
    match mark {
        '#' => theme::COMPOSE,
        '>' => theme::PRIMARY,
        '@' | '+' => theme::VISUAL,
        '%' => theme::APP,
        '$' => theme::SNEAK,
        '^' => theme::PICK,
        _ => theme::TEXT,
    }
}

/// Over a new routine's line (the Routines section's +).
const ROUTINE_SAYS: &str = "New routine: an agent writes its file. Nothing fires until you arm it.";
/// Over a new app's line (the Apps section's +).
const APP_SAYS: &str = "New app: an agent makes its first version. Or an HTML file: drop it here, or its path.";
impl Workspace {
    /// The box's keys. ↵ takes the dropdown's highlighted row, else adds the task and starts
    /// its agent; ⇧↵ or ⌥↵ starts a new line; ⌘⇧↵ adds it for later; ⌘↵ adds and starts it, over the limit too; ⌃↵, while it would wait here, starts it on the machine offered; ⌥⌘N switches between this checkout
    /// and a new worktree, where offered; Tab takes a row; ↑ ↓ (⌃P ⌃N) move over a list's rows while one shows, else a
    /// row of the text; ⌃G edits the line in the user's editor; Esc closes the dropdown,
    /// then the box. The rest edit the line. ⌘ shortcuts the line does not use
    /// still reach their bindings; pane ones wait.
    pub fn compose_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let m = key.modifiers;
        let plain = !m.shift && !m.alt && !m.platform;
        // A list shows rows (the tag's dropdown, a picker's): ↑ ↓ are its rows; else the text's.
        let rows = self.model.dropdown().is_some_and(|menu| !menu.rows.is_empty());
        let listed = rows || self.model.picker_menu().is_some();
        let action = match key.key.as_str() {
            "enter" if event.is_held => return,
            "enter" if m.platform && m.shift => Action::ComposeSubmit { open: false },
            "enter" if m.platform => Action::ComposeSubmit { open: true },
            // In the agent's list: the highlighted one becomes the default.
            "enter" if m.alt && self.model.picker_default().is_some() => Action::ComposeDefault,
            // A line break, in the box.
            "enter" if (m.shift || m.alt) && !m.control => {
                let edit = ottospace_core::edit::Edit::Replace { range: None, text: "\n".into() };
                Action::FieldEdit { edit }
            }
            // No room here: on the machine the box offers. Else as ↵.
            "enter" if m.control => Action::ComposeThere,
            "enter" => Action::ComposeEnter,
            // Held down, Esc is one press: its repeat must not answer the draft's "Discard?".
            "escape" if event.is_held => return cx.stop_propagation(),
            "escape" => Action::ComposeEscape,
            "tab" if m.shift => Action::ComposePickerStep { delta: -1 },
            "tab" => Action::ComposeComplete,
            "up" if plain && !m.control && listed => Action::ComposeMove { delta: -1 },
            "down" if plain && !m.control && listed => Action::ComposeMove { delta: 1 },
            "p" if plain && m.control => Action::ComposeMove { delta: -1 },
            "n" if plain && m.control => Action::ComposeMove { delta: 1 },
            // The line in the user's editor.
            "g" if plain && m.control => Action::EditorOpen,
            "n" if m.platform && m.alt && !m.shift && !m.control => Action::ComposeWorktree { new: None },
            // ✎: mark up a pane for the task, and come back.
            "m" if m.platform && m.shift && !m.alt && !m.control => Action::ComposePen,
            // What types text is not stopped: the input method inserts it.
            _ => {
                if self.field_key(event, window, cx) {
                    cx.stop_propagation();
                }
                return;
            }
        };
        self.dispatch(action, self.input, window, cx);
        cx.stop_propagation();
    }

    /// The box is about to open: tells the core what a `^reference` may name that only the
    /// shell knows. Each terminal's directory and program, and the apps installed.
    pub fn tell_compose_context(&mut self, cx: &mut Context<Self>) {
        self.tell_terminals();
        self.offer_installed(cx);
    }

    /// Each terminal's directory, its shell's and its program, now.
    pub fn tell_terminals(&mut self) {
        let info = |(pane, terminal): (&ottospace_core::PaneId, &crate::Terminal)| TerminalInfo {
            pane: *pane,
            cwd: terminal.cwd(),
            program: terminal.running().and_then(|work| work.program),
            shell: terminal.shell_cwd(),
        };
        let terminals = self.terminals.iter().map(info).collect();
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        self.model.update(Action::SetTerminals { terminals, home }.sent_by(Origin::System));
    }

    /// Files or folders for the line: dropped on the box, picked, or pasted. Each goes in at
    /// the cursor as a path word.
    pub fn compose_attach(&mut self, paths: &[PathBuf], origin: Origin, window: &Window, cx: &mut Context<Self>) {
        // A name that is not text cannot be in the line: the core is told how many were left out.
        let (named, unreadable) = crate::dropped_names(paths);
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        self.dispatch(Action::ComposeAttach { paths: named, home, unreadable }, origin, window, cx);
    }

    /// The box's + button: the system's file picker. What is chosen goes into the line.
    /// Not in a test run: nothing could answer the panel.
    pub fn pick_files(&mut self, window: &Window, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        let options = PathPromptOptions { files: true, directories: true, multiple: true, prompt: Some("Add".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.compose_attach(&paths, Origin::User, window, cx));
        })
        .detach();
    }

    /// ⌘V with files on the clipboard (copied in Finder): they go into the new-task line as
    /// paths. False: there are none, or the line is not the new-task box's.
    pub fn paste_files(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let composing = self.model.field().is_some_and(|(of, _)| of == "compose");
        if !composing {
            return false;
        }
        // A test run's stand-in holds no files: the system's is never read.
        let files = self.clipboard.files();
        if files.is_empty() {
            return false;
        }
        self.compose_attach(&files, self.input, window, cx);
        true
    }

    /// The tab or pane drawn at a window position: what an ⌥-click there would reference.
    /// Nothing under the box's own panel: that click is the box's.
    fn pointed_at(&self, position: Point<Pixels>) -> Option<(Pointed, Bounds<Pixels>)> {
        // Nor under its dropdown, which may hang past it.
        let listed = self.model.dropdown().is_some() || self.model.picker_menu().is_some();
        let menu = listed && self.field.borrow().menu.contains(&position);
        // Nor a pane hidden under the drawer or the sidebar.
        if menu || self.field.borrow().over_panel(position) || self.over_overlay(position) {
            return None;
        }
        let tab = self.model.tabs.iter().find_map(|tab| {
            let bounds = self.controls.bounds(&format!("tab:{}", tab.id))?;
            bounds.contains(&position).then_some((Pointed::Tab(tab.id), bounds))
        });
        let shown = self.model.drawn_panes();
        let pane = shown.into_iter().find_map(|id| {
            let bounds = self.frames.get(&id)?.get();
            bounds.contains(&position).then_some((Pointed::Pane(id), bounds))
        });
        tab.or(pane)
    }

    /// The pointer moved: with ⌥ held while the box is open, what is under it is outlined.
    pub fn compose_hover(&mut self, position: Point<Pixels>, alt: bool, cx: &mut Context<Self>) {
        self.hover_at = position;
        let pointing = self.model.compose.as_ref().filter(|_| alt).and_then(|_| self.pointed_at(position));
        let outline = pointing.map(|(_, bounds)| bounds);
        if self.pointing != outline {
            self.pointing = outline;
            cx.notify();
        }
    }

    /// An ⌥-click while the box is open: the tab or pane under it goes into the line as a
    /// reference. True: the click was the box's, whatever was under it. Nothing else changes.
    pub fn compose_point(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.compose.is_none() || !event.modifiers.alt {
            return false;
        }
        if let Some((target, _)) = self.pointed_at(event.position) {
            self.dispatch(Action::ComposeRef { target }, self.input, window, cx);
        }
        true
    }

    /// The outline of what an ⌥-click would reference.
    pub fn render_pointing(&self) -> Option<Div> {
        let bounds = self.pointing.filter(|_| self.model.compose.is_some())?;
        let outline = div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .rounded(px(4.))
            .border_2()
            .border_color(rgb(theme::PICK));
        Some(outline)
    }

    /// One row of the dropdown: what it is, its name with the matched letters stronger, a word
    /// of detail.
    fn dropdown_row(
        &self,
        index: usize,
        row: &Row,
        menu: &Dropdown,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Who: named and coloured as Agents lists it (`worker` for the default runner).
        let agent = menu.mark == '@' && self.model.picker_menu().is_some();
        let said = match row.kind {
            _ if agent => self.model.agent_label(&row.name),
            pickers::BACK => format!("‹ {}", row.name),
            _ => row.name.clone(),
        };
        // `worker` is its name there: beside it, what it runs.
        let detail = match row.detail.strip_prefix("worker") {
            Some(rest) if said == "worker" => format!("{}{rest}", row.name),
            _ => row.detail.clone(),
        };
        let matched: &[usize] = if said == row.name { &row.matched } else { &[] };
        let dot = agent.then(|| self.model.shown_colour(&row.name).map(|c| crate::home::dot(theme::identity(Some(c)))));
        let letters = said.chars().enumerate().fold(Vec::<(bool, String)>::new(), |mut runs, (at, c)| {
            let hit = matched.contains(&at);
            match runs.last_mut() {
                Some((was, text)) if *was == hit => text.push(c),
                _ => runs.push((hit, c.to_string())),
            }
            runs
        });
        let name = letters.into_iter().map(|(hit, text)| {
            let part = div().flex_none().child(text);
            if hit { part.text_color(rgb(theme::TEXT)).font_weight(FontWeight::BOLD) } else { part }
        });
        div()
            .id(("compose-row", index))
            .h(px(ROW))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .cursor_pointer()
            .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            // A tag's row says what it is; a picker's needs not (its picker says it).
            .when(self.model.picker_menu().is_none(), |d| {
                d.child(div().w(px(54.)).flex_none().text_color(rgb(tag_color(menu.mark))).child(row.kind))
            })
            .when_some(dot, |d, dot| d.child(div().w(px(8.)).flex_none().children(dot)))
            .child(
                div().flex().flex_none().max_w(px(180.)).overflow_hidden().text_color(rgb(theme::MUTED)).children(name),
            )
            .child(div().flex_1().min_w_0().truncate().text_color(rgb(theme::MUTED)).opacity(0.7).child(detail))
            // On the press, and no further: a click must not move the line's cursor or close the box.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::ComposeAccept { index }, this.input, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    /// A row of the attachments' list: what it is, and × to leave it out; a click elsewhere on it does nothing.
    fn attached_row(&self, index: usize, menu: &Dropdown, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = self.model.compose_attached().get(index).map(|a| self.attached_text(a)).unwrap_or_default();
        let x = div()
            .id(("attached-off", index))
            .relative()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)).text_color(rgb(theme::TEXT)))
            .child("×")
            .child(self.controls.mark(format!("attached-off:{index}")))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::ComposeAccept { index }, this.input, window, cx);
                    cx.stop_propagation();
                }),
            );
        div()
            .h(px(ROW))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(x)
    }

    /// The dropdown, hung under the line at its tag (over it, if the window has no room below),
    /// over what is under it: nothing in the box moves when it opens.
    pub(crate) fn render_dropdown(&self, menu: &Dropdown, cx: &mut Context<Self>) -> gpui::Deferred {
        // Above or below by the tallest it can be, not by its rows now: it never jumps as they change.
        let height = px(ROW * (complete::MAX_ROWS + 1) as f32 + 10.);
        let place = self.field_place(menu.start);
        // The line's left edge is the content's: the dropdown is pushed right to sit under its tag.
        let indent = place.map_or(px(0.), |(x, field, _)| (x - field.left()).min(field.size.width - px(MENU_WIDTH)));
        let above = place.is_some_and(|(_, field, viewport)| field.bottom() + height + px(90.) > viewport);
        // Never wider than the field; in points: under a percentage max the kept bounds were 5 pt short at first.
        let width = place.map_or(px(MENU_WIDTH), |(_, field, _)| field.size.width.min(px(MENU_WIDTH)));
        let list = self.menu_list(menu, cx).w(width).left(indent.max(px(0.)));
        let list = if above { list.bottom_full().mb_1() } else { list.top_full().mt_1() };
        gpui::deferred(list)
    }

    /// A list of rows that floats over the box, `MENU_WIDTH` wide at most: the tag's dropdown, or
    /// a picker's. The caller places it. Where it is drawn is kept, so a click on it is the box's.
    fn menu_list(&self, menu: &Dropdown, cx: &mut Context<Self>) -> Div {
        // At most `MAX_ROWS`, as many as the dropdown's, around the highlighted one: a long list of
        // projects stays in the window, and ↑ ↓ bring the rest into view.
        let most = complete::MAX_ROWS;
        let from = menu.selected.unwrap_or(0).saturating_sub(most - 1).min(menu.rows.len().saturating_sub(most));
        let tabs = self.place_tabs(menu, cx);
        let shown = menu.rows.iter().enumerate().skip(from).take(most);
        let rows = shown.flat_map(|(i, row)| {
            let heading = self.model.picker_heading(menu, i).map(|said| {
                let line = div().h(px(ROW)).px_2().flex().items_center().text_xs();
                line.text_color(rgb(theme::MUTED)).opacity(0.7).child(said).into_any_element()
            });
            let row = match menu.mark {
                ATTACHED_MENU => self.attached_row(i, menu, cx).into_any_element(),
                _ => self.dropdown_row(i, row, menu, cx).into_any_element(),
            };
            heading.into_iter().chain([row])
        });
        let more = menu.rows.len().saturating_sub(most);
        let note = menu.note.clone().or_else(|| (more > 0).then(|| format!("{more} more: ↑ ↓"))).map(|note| {
            div().h(px(ROW)).px_2().flex().items_center().text_xs().text_color(rgb(theme::MUTED)).child(note)
        });
        let drawn = self.field.clone();
        div()
            .absolute()
            .w(px(MENU_WIDTH))
            .py_1()
            .flex()
            .flex_col()
            .rounded(px(dialog::INNER_RADIUS))
            .bg(rgb(theme::BACKGROUND))
            .border_1()
            .border_color(rgb(theme::BORDER_STRONG))
            .shadow(dialog::shadow())
            .overflow_hidden()
            .occlude()
            .child(
                gpui::canvas(move |bounds, _, _| drawn.borrow_mut().menu = bounds, |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .children(tabs)
            .children(rows)
            .children(note)
    }

    /// Over where's list: New branch or Existing branch, the box's choice; a click changes it, the list still open.
    fn place_tabs(&self, menu: &Dropdown, cx: &mut Context<Self>) -> Option<Div> {
        let on = self.model.where_tab().filter(|_| menu.mark == '>' && self.model.picker_menu().is_some())?;
        let tabs = [(true, "icons/branch-new.svg", "New branch"), (false, "icons/repos.svg", "Existing branch")];
        let tab = |(new, icon, said): (bool, &'static str, &'static str)| {
            let lit = new == (on == PlaceTab::New);
            let colour = rgb(if lit { theme::TEXT } else { theme::MUTED });
            div()
                .id(said)
                .relative()
                .h(px(ROW))
                .px_2()
                .flex()
                .items_center()
                .gap_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(colour)
                .when(lit, |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(gpui::svg().path(icon).size(px(14.)).flex_none().text_color(colour))
                .child(said)
                .child(self.controls.mark(if new { "place-tab:new" } else { "place-tab:existing" }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::ComposeWorktree { new: Some(new) }, this.input, window, cx);
                        cx.stop_propagation();
                    }),
                )
        };
        let key = div().ml_auto().pr_1().text_color(rgb(theme::MUTED)).opacity(0.7).child("⌥⌘N");
        let row = div().flex().items_center().gap_1().px_1().pb_1().mb_1().text_xs();
        Some(row.border_b_1().border_color(rgb(theme::BORDER)).children(tabs.map(tab)).child(key))
    }

    fn pill_text(&self, pill: &ottospace_core::model::quick::Pill, at: u64) -> String {
        use ottospace_core::model::{Owner, quick::Pill};
        match pill {
            Pill::Meeting(meeting) => format!("Meeting · {}", meeting.title),
            Pill::Transcript(_) => {
                format!("Transcript · {}", ottospace_core::calendar::clock(at, crate::calendar::zone_offset(at)))
            }
            Pill::Front { of: of @ Owner::Task { .. } } => format!("Task · {}", self.model.space_title(of)),
            Pill::Front { of } => format!("Workspace · {}", self.model.space_title(of)),
        }
    }

    /// What an attachment is, in words: drawn, never in the state (a meeting's title, a folder).
    pub(crate) fn attached_text(&self, attached: &Attached) -> String {
        match attached {
            Attached::Pill(kind) => {
                let pills = self.model.quick_pills().unwrap_or_default();
                let pill = pills.iter().find(|pill| pill.kind() == *kind);
                pill.zip(self.model.quick_at()).map(|(pill, at)| self.pill_text(pill, at)).unwrap_or_default()
            }
            Attached::Folder => {
                format!(
                    "runs in {}",
                    ottospace_core::transcript::clean(self.model.compose_folder().unwrap_or_default())
                )
            }
            Attached::Snapshot(n) => {
                let draft = self.model.capture.as_ref();
                let material = draft.and_then(|draft| draft.materials.iter().find(|m| m.n == *n));
                // What it is of; a chip has no room for more words.
                material.map(snapshot_text).unwrap_or_default()
            }
            Attached::Image(n) => {
                let comment = self.model.compose_images().get(*n).is_some_and(|image| image.is_comment());
                format!("{} {}", if comment { "Comment" } else { "Image" }, n + 1)
            }
        }
    }

    /// A picker's open list, hung from its parent: its own width, not the picker's; `right` (the
    /// agent's, at the edge's right) opens leftward. Over the centred box, low in the window, it
    /// opens upward: below there may be no room.
    pub(crate) fn picker_list(&self, menu: &Dropdown, right: bool, cx: &mut Context<Self>) -> gpui::Deferred {
        self.over_box(self.menu_list(menu, cx).w(px(PICKER_WIDTH)), right)
    }

    /// `picker_list`'s place, for what a picker opens.
    pub(crate) fn over_box<T: Styled + IntoElement>(&self, list: T, right: bool) -> gpui::Deferred {
        let list = if self.model.compose_centred() { list.bottom_full().mb_1() } else { list.top_full().mt_1() };
        gpui::deferred(if right { list.right_0() } else { list.left_0() })
    }

    /// The line's placeholder: a quick note's, a new routine's (when, and what), an agent's, or a task's.
    pub(crate) fn compose_placeholder(&self, quick: bool) -> &'static str {
        match (quick, self.model.compose_routine, self.model.compose_agent.as_deref()) {
            (true, ..) => "Jot it down",
            _ if self.model.compose_applet => "What should it do? e.g. a tea timer",
            (_, true, _) => "When, and what? e.g. weekdays 9am: check CI on main",
            (_, _, Some("")) => "Who, and on what? e.g. reviews pull requests in depth, on sonnet",
            (_, _, Some(_)) => "What should change? e.g. terser replies, on sonnet",
            _ => "What needs doing?",
        }
    }

    /// The line over an open box that is not a task's: who writes the routine's or agent's file.
    pub(crate) fn box_says(&self) -> Option<String> {
        match self.model.compose_agent.as_deref() {
            _ if self.model.compose_applet => Some(APP_SAYS.into()),
            _ if self.model.compose_routine => Some(ROUTINE_SAYS.into()),
            Some("") => Some("New agent: an agent writes its file.".into()),
            Some(name) => Some(format!("Customize {name}: an agent changes its file.")),
            None => None,
        }
    }

    /// The box centred over the dimmed panes (`Model::compose_centred`), or at an empty place's foot, `width` wide.
    /// Its bounds are where ↵'s grow starts (`fly.rs`).
    pub(crate) fn render_new_task_centred(&self, width: gpui::Length, cx: &mut Context<Self>) -> Div {
        // The page draws it (`chat_page::task_box`); while ⌃G has its line, the editor.
        let lifted = if self.model.edits_compose() {
            let frame = ui::lifted(div()).id("new-task-centred").w_full().h(px(360.)).flex().flex_col().occlude();
            let frame = frame.child(self.editor_body(cx)).child(self.controls.mark("new-task-centred"));
            frame.child(crate::mark(&self.marks, crate::Mark::CentredBox)).into_any_element()
        } else {
            self.box_page(cx)
        };
        // A faint glow of the box's colour under it, so it lifts off the dimmed panes.
        let glow = gpui::BoxShadow {
            color: gpui::Hsla::from(rgb(theme::COMPOSE)).opacity(0.10),
            offset: gpui::point(px(0.), px(24.)),
            blur_radius: px(120.),
            spread_radius: px(0.),
        };
        div().w(width).rounded(px(dialog::RADIUS)).shadow(vec![glow]).child(lifted)
    }
}

fn snapshot_text(material: &ottospace_core::capture::Material) -> String {
    let marks = material.marks.shapes.len();
    format!("{} · {marks} mark{}", material.source.label(), if marks == 1 { "" } else { "s" })
}

/// The new-task box's button: Start, or what it makes (`does`, e.g. `Create routine`), or Later once the clock has a
/// time (`when`, its words).
pub(crate) fn start_label(when: Option<&str>, call: bool, does: Option<&str>) -> String {
    let label = match when.is_some_and(|when| when != "now") {
        true => "Later",
        false if call => "Start call",
        false => does.unwrap_or("Start"),
    };
    format!("{label} ↵")
}
