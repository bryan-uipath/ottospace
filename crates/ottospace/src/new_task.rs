//! The new-task box. `new_task_content` is what it holds: the line, the dropdown that finishes
//! the tag at the cursor, the hints. It knows nothing of where it is: no size, no position.
//! The drawer hosts it, in its new-task state (`render_new_task`), or in its collecting state
//! as the draft's title (`collect.rs`). Which one is the core's `compose_host`.

use std::path::PathBuf;

use gpui::{
    App, Bounds, Context, Div, ExternalPaths, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, PathPromptOptions,
    Pixels, Point, Window, div, prelude::*, px,
};
use ottospace_core::complete::{self, Dropdown, Row};
use ottospace_core::model::pickers::{ATTACHED_MENU, Attached};
use ottospace_core::model::{Pointed, TerminalInfo, fit_status};
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::{Workspace, dialog, new_task_key, ui};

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
        '@' => theme::VISUAL,
        '%' => theme::APP,
        '$' => theme::SNEAK,
        '^' => theme::PICK,
        _ => theme::TEXT,
    }
}

/// Over a new routine's line (the Routines section's +).
const ROUTINE_SAYS: &str = "New routine: an agent writes its file. Nothing fires until you arm it.";
impl Workspace {
    /// The box's keys. ↵ takes the dropdown's highlighted row, else adds the task and starts
    /// its agent; ⇧↵ or ⌥↵ starts a new line; ⌘⇧↵ adds it for later; ⌘↵ adds and starts it; ⌥⌘N switches between this checkout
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
            // In the bar's one-line title ⇧↵ files for later, as ⌘⇧↵ does.
            "enter" if m.shift && self.model.bar_draft().is_some() => Action::ComposeSubmit { open: false },
            // A line break, in the box.
            "enter" if (m.shift || m.alt) && !m.control && self.model.bar_draft().is_none() => {
                let edit = ottospace_core::edit::Edit::Replace { range: None, text: "\n".into() };
                Action::FieldEdit { edit }
            }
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
        let shown = self.model.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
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
        let said = if agent { self.model.agent_label(&row.name) } else { row.name.clone() };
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

    /// The tags a line may hold, under it: each mark in a small cap, then its word, e.g. [>] repo.
    /// A click types the mark at the cursor, as the user's key would, and its dropdown opens.
    fn tag_caps(&self, cx: &mut Context<Self>) -> Div {
        let tags = self.model.tag_keys().map(|(key, word)| {
            let mark = key.chars().next().filter(|_| key.chars().count() == 1);
            let id = format!("compose:tag:{key}");
            div()
                .id(gpui::SharedString::from(id.clone()))
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .rounded_sm()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(ui::pill(key, ui::Pill::Key { lit: false, small: true }))
                .child(word)
                .child(self.controls.mark(id))
                .when_some(mark, |d, mark| {
                    // On the press, and no further: the line keeps the keyboard and its cursor.
                    d.cursor_pointer().hover(|s| s.text_color(rgb(theme::TEXT))).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.dispatch(Action::ComposeTag { mark }, this.input, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                })
        });
        div().flex_1().min_w_0().flex().flex_wrap().items_center().gap_x_3().gap_y_1().children(tags)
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
            .children(rows)
            .children(note)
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
                let text = material.map(snapshot_text).unwrap_or_default();
                text.strip_prefix("Snapshot · ").unwrap_or(&text).to_string()
            }
            Attached::Image(n) => {
                let comment = self.model.compose_images().get(*n).is_some_and(|image| image.is_comment());
                format!("{} {}", if comment { "Comment" } else { "Image" }, n + 1)
            }
        }
    }

    /// What the box will point at, inside its field: the quick note's pills (a meeting, a
    /// transcript, what is in front) and the folder its agent runs in, each with × to leave it out.
    /// A meeting's title is drawn from the calendar here, never kept in the state.
    fn attachments(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        use ottospace_core::model::quick::Pill;
        let off = |id: String, mark: Option<String>, action: Action| self.pill_off(id, mark, action, cx);
        let pills = self.model.quick_pills().zip(self.model.quick_at()).into_iter().flat_map(|(pills, at)| {
            pills.iter().map(move |pill| {
                let kind = pill.kind();
                let name = serde_json::json!(kind).as_str().unwrap_or_default().to_string();
                // A meeting's title is another's words: in its own colour, as data.
                let accent = matches!(pill, Pill::Meeting(_)).then_some(theme::VISUAL);
                let x = off(format!("pill-off:{name}"), Some(format!("pill:{name}")), Action::QuickPill { kind });
                ui::chip(self.pill_text(pill, at), accent).child(x).into_any_element()
            })
        });
        let pills: Vec<_> = pills.collect();
        // The folder taken from the dropdown: the agent runs there. × leaves the path in the line.
        let folder = self.model.compose_folder().map(|folder| {
            let text = format!("runs in {}", ottospace_core::transcript::clean(folder));
            let x = off("compose-folder-clear".into(), Some("compose-folder-clear".into()), Action::ComposeFolderClear);
            ui::chip(text, None).id("compose-folder").child(x).into_any_element()
        });
        let images = self.image_chips(self.model.compose_images(), "compose-image", cx);
        pills.into_iter().chain(folder).chain(self.snapshots(cx)).chain(images).collect()
    }

    /// The box's ✎ captures, a pill each: the part marked, cropped from its picture, where it is
    /// from and how many marks; × drops it.
    fn snapshots(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let Some(draft) = self.model.capture.as_ref().filter(|draft| draft.boxed) else { return Vec::new() };
        let pill = |material: &ottospace_core::capture::Material| {
            let n = material.n;
            let label = snapshot_text(material);
            let off = self.pill_off(
                format!("snapshot-off:{n}"),
                Some(format!("snapshot:{n}")),
                Action::CaptureRemove { material: n },
                cx,
            );
            let crop = ottospace_core::capture::crop(&material.marks.shapes).unwrap_or([0., 0., 1., 1.]);
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(self.crop_thumb(n, crop))
                .child(ui::chip(label, None).child(off))
                .into_any_element()
        };
        draft.materials.iter().map(pill).collect()
    }

    /// The part `crop` (`[x, y, w, h]`, 0..1) of capture `n`'s picture, 44 by 28 points: the
    /// picture scaled so the part fills it.
    fn crop_thumb(&self, n: u32, crop: [f64; 4]) -> Div {
        use crate::collect::{Frozen, Shot};
        let (w, h) = (44., 28.);
        let picture = match self.shots.get(&n) {
            Some(Shot { frozen: Frozen::App { buffer, .. }, .. }) => {
                Some(gpui::surface(buffer.clone()).object_fit(gpui::ObjectFit::Fill).size_full().into_any_element())
            }
            Some(Shot { png: Some(png), .. }) => {
                Some(gpui::img(png.clone()).object_fit(gpui::ObjectFit::Fill).size_full().into_any_element())
            }
            _ => None,
        };
        let [x, y, cw, ch] = crop.map(|v| v as f32);
        let (sw, sh) = (w / cw.max(0.01), h / ch.max(0.01));
        let scaled = div().absolute().left(px(-x * sw)).top(px(-y * sh)).w(px(sw)).h(px(sh)).children(picture);
        div()
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .rounded(px(theme::RADIUS_SM))
            .border_1()
            .border_color(rgb(theme::BORDER_STRONG))
            .bg(rgb(theme::SELECTED))
            .child(scaled)
    }

    /// A picker in the box's edge: its sigil and what ↵ will use, ▾; a click opens its list under
    /// it. Its list, while open.
    fn picker(&self, mark: char, label: String, cx: &mut Context<Self>) -> gpui::AnyElement {
        let menu = self.model.picker_menu().filter(|menu| menu.mark == mark);
        let open = menu.is_some();
        let id = format!("picker:{mark}");
        let list = menu.map(|menu| self.picker_list(&menu, matches!(mark, '@' | '!' | '?' | '~'), cx));
        // Names the picker and its mark: a project and a repository may share a name.
        let tip: &'static str = match mark {
            '#' => "Project · type #",
            '>' => "Repository · type >",
            '~' => "When it starts",
            '!' => "Effort · type @agent@high",
            '?' => "Permission mode",
            '%' => "Machine · type %",
            _ => "Agent · type @",
        };
        ui::picker(gpui::SharedString::from(id.clone()), label, tag_color(mark), open)
            .child(self.controls.mark(id))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
            // On the press, and no further: the line keeps the keyboard.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::ComposePicker { mark: Some(mark) }, this.input, window, cx);
                    cx.stop_propagation();
                }),
            )
            .children(list)
            .into_any_element()
    }

    /// A picker's open list, hung from its parent: its own width, not the picker's; `right` (the
    /// agent's, at the edge's right) opens leftward. Over the centred box, low in the window, it
    /// opens upward: below there may be no room.
    pub(crate) fn picker_list(&self, menu: &Dropdown, right: bool, cx: &mut Context<Self>) -> gpui::Deferred {
        let list = self.menu_list(menu, cx).w(px(PICKER_WIDTH));
        let list = if self.model.compose_centred() { list.bottom_full().mb_1() } else { list.top_full().mt_1() };
        gpui::deferred(if right { list.right_0() } else { list.left_0() })
    }

    /// A chip per pasted image: its thumbnail, and × to take it off (`<mark>:<n>`, its ×'s label).
    pub(crate) fn image_chips(
        &self,
        images: &[ottospace_core::tasks::Pasted],
        mark: &str,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let dir = crate::config::images_dir();
        let chip = |(n, image): (usize, &ottospace_core::tasks::Pasted)| {
            // Checked as a send reads it (`image_file`); a GIF's every frame would be decoded: none.
            let file = dir.as_ref().and_then(|dir| crate::conversation::image_file(dir, image));
            let thumb = file.filter(|_| image.kind() != "gif").map(|file| gpui::img(file).size(px(16.)).rounded_sm());
            let remove = Action::ImageRemove { id: image.id().into() };
            let x = self.pill_off(format!("{mark}-off:{}", image.id()), Some(format!("{mark}:{n}")), remove, cx);
            // A comment's picture (its note goes with it): named so.
            let name = if image.is_comment() { "Comment" } else { "Image" };
            ui::chip(format!("{name} {}", n + 1), None).children(thumb).child(x).into_any_element()
        };
        images.iter().enumerate().map(chip).collect()
    }

    /// A pill's ×: `action` on a click; `mark`, where it is drawn (`compose_rects`, sneak).
    fn pill_off(&self, id: String, mark: Option<String>, action: Action, cx: &Context<Self>) -> gpui::Stateful<Div> {
        div()
            .id(gpui::SharedString::from(id))
            .relative()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)).text_color(rgb(theme::TEXT)))
            .child("×")
            .children(mark.map(|mark| self.controls.mark(mark)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
            )
    }

    /// The project and repository pickers, the machine's once a worker is paired, and where there is a choice, this checkout or a new
    /// worktree (⌥⌘N).
    fn pickers(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        // The quick note: its project's alone, × leaves it untagged.
        if self.model.quick_pills().is_some() {
            let project = self.model.quick_project();
            let off = project.as_ref().map(|_| {
                let untag = Action::ComposePick { mark: '#', name: None };
                self.pill_off("quick-project-off".into(), Some("quick-project-off".into()), untag, cx)
            });
            let label = project.unwrap_or_else(|| "no project".into());
            let pill =
                div().flex().flex_shrink().min_w_0().items_center().child(self.picker('#', label, cx)).children(off);
            let pill = self.model.compose_offers_project().then(|| pill.into_any_element());
            return self.place_pickers(cx).into_iter().chain(pill).collect();
        }
        let Some(choices) = self.model.compose_choices() else { return Vec::new() };
        // Plain names: the marks are the line's, for who types them.
        let project = choices.project.unwrap_or_else(|| "no project".into());
        let project = self.model.compose_offers_project().then(|| self.picker('#', project, cx));
        self.place_pickers(cx).into_iter().chain(project).collect()
    }

    /// Where the task goes, and on which machine: each picker Tab steps to is drawn, its list with it.
    fn place_pickers(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let shown = self.model.compose_shown();
        let label = |mark: char| shown.iter().find(|shown| shown.mark == mark).map(|shown| shown.label.clone());
        // A new agent's file has a folder of its own: its workspace alone, no toggle beside it.
        let agent = self.model.compose_agent.is_some();
        let place = self.model.compose_choices().and_then(|choices| choices.place);
        let place = label('>').map(|goes| if agent { goes } else { place.unwrap_or_else(|| "no repository".into()) });
        let place = place.map(|place| self.picker('>', place, cx));
        let toggle = if agent { None } else { self.where_toggle(cx) };
        let machine = label('%').map(|machine| self.picker('%', machine, cx));
        place.into_iter().chain(toggle).chain(machine).collect()
    }

    /// Where the task goes, while there is a choice (`compose_where`): a click flips it (⌥⌘N).
    fn where_toggle(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.model.compose_where().map(|label| {
            ui::picker("pick:worktree", label.to_string(), theme::COMPOSE, false)
                .child(self.controls.mark("pick:worktree"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.dispatch(Action::ComposeWorktree { new: None }, this.input, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        })
    }

    /// The agent's picker, at the edge's right: the default shows from the start; then the clock's
    /// (`later`).
    fn agent_picker(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let choices = self.model.compose_choices()?;
        let agent = self.picker('@', choices.agent.to_string(), cx);
        let effort = choices.effort.map(|effort| self.picker('!', effort, cx));
        let mode = choices.permission.map(|mode| self.picker('?', mode, cx));
        let when = choices.when.map(|when| self.picker('~', when, cx));
        Some(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(agent)
                .children(effort)
                .children(mode)
                .children(when)
                .into_any_element(),
        )
    }

    /// The box's one primary button: ↵ as a click. Start for a task; File for the quick note.
    fn compose_button(&self, quick: bool, call: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let when = self.model.compose_choices().and_then(|c| c.when);
        let label = if quick { "File ↵" } else { start_label(when.as_deref(), call) };
        ui::button("compose-start", ui::Button::Primary(label.into()), ui::State::Rest)
            .flex_none()
            .whitespace_nowrap()
            .child(self.controls.mark("compose-start"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // Start starts: an open picker's list closes first, its row not taken.
                    if this.model.picker_menu().is_some() {
                        this.dispatch(Action::ComposePicker { mark: None }, this.input, window, cx);
                    }
                    this.dispatch(Action::ComposeEnter, this.input, window, cx);
                    cx.stop_propagation();
                }),
            )
    }

    /// The new-task box's content, for any host, top to bottom: the field (the line, with the tags
    /// it understands in their colours; what it will point at; + to attach files), the one line
    /// that says what ↵ does, and the tags' sheet when asked for. The dropdown for the tag at the
    /// cursor hangs over what is below. As wide as the host makes it. Files dropped on it go in.
    pub fn new_task_content(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let menu = self.model.dropdown().map(|menu| self.render_dropdown(&menu, cx));
        // What the box could not do: a name with no room, files left out.
        let note = self.model.compose_note().map(str::to_string);
        let note = note.map(|note| div().text_xs().text_color(rgb(theme::ERROR)).child(note));
        let panel = self.field.clone();
        let tip = |text: &'static str| {
            move |_: &mut Window, cx: &mut gpui::App| gpui::AnyView::from(cx.new(|_| crate::Tooltip(text.into())))
        };
        let attach = ui::button("compose-attach", ui::Button::Ghost(ui::Face::Icon("icons/plus.svg")), ui::State::Rest)
            .child(self.controls.mark("compose-attach"))
            .tooltip(tip("Attach files"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.pick_files(window, cx);
                    cx.stop_propagation();
                }),
            );
        // Not over a draft in the bar: that one is the capture key's.
        let pen = self.model.bar_draft().is_none().then(|| {
            ui::button("compose-pen", ui::Button::Ghost(ui::Face::Icon("icons/pen.svg")), ui::State::Rest)
                .child(self.controls.mark("compose-pen"))
                .tooltip(tip("Mark up a pane for it · ⌘⇧M"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.dispatch(Action::ComposePen, this.input, window, cx);
                        cx.stop_propagation();
                    }),
                )
        });
        // ⌃G as a button: room for a long brief (a spec) in the user's editor.
        let editor = self.model.bar_draft().is_none().then(|| {
            ui::button("compose-editor", ui::Button::Ghost(ui::Face::Icon("icons/editor.svg")), ui::State::Rest)
                .child(self.controls.mark("compose-editor"))
                .tooltip(tip("Write it in your editor · ⌃G"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.dispatch(Action::EditorOpen, this.input, window, cx);
                        cx.stop_propagation();
                    }),
                )
        });
        let quick = self.model.quick_pills().is_some();
        let call = self.model.compose_call();
        let line = div()
            .relative()
            .min_h(px(44.))
            .px_3()
            .pt_1()
            .flex()
            .items_center()
            .text_base()
            .child(self.render_field_of("compose", self.compose_placeholder(quick), cx))
            .children(menu);
        let attached = self.attachments(cx);
        let attached =
            (!attached.is_empty()).then(|| div().px_2().pb_1().flex().flex_wrap().gap_1().children(attached));
        // The field's own row: + and ✎ left; who runs it and the button right.
        let edge =
            div().id("compose-edge").relative().h(px(40.)).px_1().flex().items_center().gap_1().overflow_hidden();
        // While dictating, the strip takes the row: no button moves under the pointer.
        let edge = match self.dictate_strip(crate::dictate::Spot::Compose, cx) {
            Some(strip) => edge.child(strip),
            None => edge
                .child(attach)
                .children(pen)
                .children(editor)
                .children(self.dictate_mic(crate::dictate::Spot::Compose, cx))
                .child(div().flex_1())
                .children(self.agent_picker(cx))
                .child(self.compose_button(quick, call.is_some(), cx)),
        };
        // A call's steps, as the page draws them: who does what, and what it costs by the status line.
        let steps = call.as_ref().map(|call| {
            let step = |(name, what): &(&'static str, String)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .border_t_2()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .pt_1()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(*name)
                    .child(div().child(what.clone()))
            };
            let steps = div().relative().px_3().pb_2().flex().gap_1p5().children(call.steps.iter().map(step));
            steps.child(self.controls.mark("compose-call"))
        });
        let cost = call.map(|call| div().flex_none().text_color(rgb(theme::TEXT)).child(call.cost));
        let field = ui::well(div().flex().flex_col())
            .child(line)
            .children(attached)
            .children(steps)
            .child(edge.child(self.controls.mark("compose-edge")))
            .children(self.dictate_ring(crate::dictate::Spot::Compose));
        // Under the field, where it goes: project, repository, checkout. Wraps to a second row, never cut short.
        let pickers = self.pickers(cx);
        let place = (!pickers.is_empty()).then(|| {
            div()
                .id("compose-tags")
                .relative()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .children(pickers)
                .child(self.controls.mark("compose-tags"))
        });
        let sheet_open = self.model.compose_hint().is_some();
        let tags = ui::button(
            "compose-sheet",
            ui::Button::Ghost(ui::Face::Label("?".into())),
            if sheet_open { ui::State::Pressed } else { ui::State::Rest },
        )
        .child(self.controls.mark("compose-sheet"))
        .tooltip(tip("Tags you can type · ⌘/"))
        // On the press, and no further: the line keeps the keyboard and its cursor.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.dispatch(Action::ComposeSheet, this.input, window, cx);
                cx.stop_propagation();
            }),
        );
        // As it fit its room when last drawn; measured again as drawn, and drawn again if it changed.
        let full = self.model.compose_status().unwrap_or_default();
        let status_text =
            Some(self.field.borrow().status.clone()).filter(|(of, _)| *of == full).map_or(full.clone(), |(_, fit)| fit);
        let room = self.field.clone();
        let measure = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let width = f32::from(bounds.size.width);
            let fit = fit_status(&full, |text| crate::status_bar::width(window, text) <= width);
            let mut room = room.borrow_mut();
            if room.status != (full.clone(), fit.clone()) {
                room.status = (full, fit);
                window.refresh();
            }
        };
        // One line: what ↵ does with the line as it is, then the other keys.
        let status = div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .children(cost)
            // One line, whatever it says: what is under it never moves. Too long, its trailing
            // keys go, then words of what ↵ does (the core says which), never part of a word.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(gpui::canvas(measure, |_, _, _, _| {}).absolute().size_full())
                    .child(status_text),
            )
            .child(tags);
        let sheet = sheet_open.then(|| self.tag_caps(cx));
        div()
            .id("compose-content")
            .relative()
            .flex()
            .flex_col()
            .gap_2()
            // While files are dragged over it, the box says it will take them.
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
                this.compose_attach(dropped.paths(), this.input, window, cx);
            }))
            // The draft's title says what it is; the drawer's header does that in its new-task state.
            .children(
                (self.model.compose_host() == Some(ottospace_core::model::Host::Bar))
                    .then(|| div().text_xs().text_color(rgb(theme::COMPOSE)).child("NEW TASK")),
            )
            // Where the content is drawn: an ⌥-click over it references nothing.
            .child(
                gpui::canvas(move |bounds, _, _| panel.borrow_mut().set_panel(bounds), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(field)
            .children(place)
            .children(note)
            .child(status)
            .children(sheet)
    }

    /// The line's placeholder: a quick note's, a new routine's (when, and what), an agent's, or a task's.
    pub(crate) fn compose_placeholder(&self, quick: bool) -> &'static str {
        match (quick, self.model.compose_routine, self.model.compose_agent.as_deref()) {
            (true, ..) => "Jot it down",
            (_, true, _) => "When, and what? e.g. weekdays 9am: check CI on main",
            (_, _, Some("")) => "Who, and on what? e.g. reviews pull requests in depth, on sonnet",
            (_, _, Some(_)) => "What should change? e.g. terser replies, on sonnet",
            _ => "What needs doing?",
        }
    }

    /// The line over an open box that is not a task's: who writes the routine's or agent's file.
    pub(crate) fn box_says(&self) -> Option<String> {
        match self.model.compose_agent.as_deref() {
            _ if self.model.compose_routine => Some(ROUTINE_SAYS.into()),
            Some("") => Some("New agent: an agent writes its file.".into()),
            Some(name) => Some(format!("Customize {name}: an agent changes its file.")),
            None => None,
        }
    }

    /// The drawer in its new-task state, `width` points wide: one-click picks for where and who,
    /// what ↵ will do when not the default, and the box at the bottom. With the box closed (nothing
    /// open yet, `Model::welcome`) a click on its line opens it.
    pub fn render_new_task(&self, width: f32, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let open = self.model.compose.is_some();
        let close = div()
            .id("new-task-close")
            .relative()
            .px_1p5()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
            .child("×")
            .child(self.controls.mark("drawer:close"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(|this, _, window, cx| drop(this.dispatch(Action::CloseCompose, this.input, window, cx))),
            );
        // Its header is as high as the top row above it.
        let header = div()
            .h(px(crate::TOP_BAR))
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(div().text_xs().text_color(rgb(theme::COMPOSE)).child(
                match (self.model.compose_routine, &self.model.compose_agent) {
                    (true, _) => "NEW ROUTINE",
                    (_, Some(_)) => "AGENT",
                    _ => "NEW TASK",
                },
            ))
            .children(open.then_some(close));
        div()
            .id("new-task-drawer")
            .flex_none()
            .w(px(width))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::RAISED))
            .border_l_1()
            .border_color(rgb(theme::BORDER))
            .child(header)
            .child(self.new_task_body(cx).flex_1().min_h_0())
    }

    /// The box centred over the dimmed panes (`Model::compose_centred`), or at an empty place's foot, `width` wide: the
    /// drawer's picks and lines, then the line. Its bounds are where ↵'s grow starts (`fly.rs`).
    pub(crate) fn render_new_task_centred(&self, width: gpui::Length, cx: &mut Context<Self>) -> Div {
        // The page draws it (`chat_page::task_box`), the native box over it until it painted.
        let lifted = self.box_page_or(|this, cx| this.native_task_centred(cx), cx);
        // A faint glow of the box's colour under it, so it lifts off the dimmed panes.
        let glow = gpui::BoxShadow {
            color: gpui::Hsla::from(rgb(theme::COMPOSE)).opacity(0.10),
            offset: gpui::point(px(0.), px(24.)),
            blur_radius: px(120.),
            spread_radius: px(0.),
        };
        div().w(width).rounded(px(dialog::RADIUS)).shadow(vec![glow]).child(lifted)
    }

    /// The native box: its body lifted off what is under it.
    pub(crate) fn native_task_centred(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        ui::lifted(div())
            .id("new-task-centred")
            .relative()
            .w_full()
            .occlude()
            .child(self.centred_body(cx))
            .child(self.controls.mark("new-task-centred"))
            .child(crate::mark(&self.marks, crate::Mark::CentredBox))
    }

    /// The centred box's body: its line, or with tabs in panes (no drawer) the editor while ⌃G has it.
    fn centred_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.model.edits_compose() {
            return div().h(px(360.)).flex().flex_col().child(self.editor_body(cx)).into_any_element();
        }
        self.new_task_body(cx).into_any_element()
    }

    /// The new-task state's box (or, closed, the line to open it), under the line that says where it goes.
    fn new_task_body(&self, cx: &mut Context<Self>) -> Div {
        let open = self.model.compose.is_some();
        // The view moved on while the box was open: it still goes where it was opened; Switch brings it here.
        let pinned = self.model.compose_space().filter(|_| self.model.compose_elsewhere()).map(|of| {
            let switch = div()
                .id("compose-switch")
                .relative()
                .cursor_pointer()
                .text_color(rgb(theme::TEXT))
                .hover(|s| s.underline())
                .child(format!("Switch to {}", self.model.space_title(self.model.space())))
                .child(self.controls.mark("compose-switch"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(
                    cx.listener(|this, _, window, cx| drop(this.dispatch(Action::ComposeHere, this.input, window, cx))),
                );
            // From Home or a session's space, or with a new worktree or workspace, ↵ makes a workspace: no name to give it yet.
            let name = if self.model.compose_joined().is_some() {
                self.model.space_title(&of)
            } else {
                "a new workspace".into()
            };
            let goes = format!("This task goes to {name} · ");
            div().flex().flex_wrap().text_xs().text_color(rgb(theme::COMPOSE)).child(goes).child(switch)
        });
        let idle = (!open).then(|| {
            dialog::panel(theme::BORDER_STRONG)
                .id("drawer-new-task")
                .p_3()
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(theme::COMPOSE)))
                .text_color(rgb(theme::MUTED))
                .child("What needs doing?")
                .child(self.controls.mark_key("drawer:new_task", new_task_key(cx)))
                .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)))
        });
        // A routine's or agent's line: who writes its file (a routine's: nothing fires until armed).
        let routine = open
            .then(|| self.box_says())
            .flatten()
            .map(|says| div().text_xs().text_color(rgb(theme::COMPOSE)).child(says));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .children(pinned)
            .children(routine)
            .children(open.then(|| self.new_task_content(cx)))
            .children(idle)
    }
}

fn snapshot_text(material: &ottospace_core::capture::Material) -> String {
    let marks = material.marks.shapes.len();
    format!("Snapshot · {} · {marks} mark{}", material.source.label(), if marks == 1 { "" } else { "s" })
}

/// The new-task box's button: Start, or Later once the clock has a time (`when`, its words).
pub(crate) fn start_label(when: Option<&str>, call: bool) -> &'static str {
    match when.is_some_and(|when| when != "now") {
        true => "Later ↵",
        false if call => "Start call ↵",
        false => "Start ↵",
    }
}
