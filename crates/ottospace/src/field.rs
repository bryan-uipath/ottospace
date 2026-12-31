//! The single-line text field, drawn: the new-task box's line and the picker's filter. The text,
//! cursor and selection are the core's (`ottospace_core::edit`); this draws them, turns keys, the
//! mouse and the input method into `Edit`s, and owns the clipboard.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, GlobalElementId, InspectorElementId, IntoElement, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill, point, prelude::*, px, relative, size,
};
use ottospace_core::clip::Verb;
use ottospace_core::edit::{self, Edit, Key};
use ottospace_core::inline_input::InlineInput;
use ottospace_core::{Action, theme};

use crate::Workspace;
use crate::look::rgb;

/// The caret shows for this long, then hides for as long.
const BLINK: Duration = Duration::from_millis(530);
/// How far a placeholder sits right of the caret, so the caret never covers its first letter.
const PLACEHOLDER_GAP: f32 = 4.;

/// The caret at `x` on a row `top`..`top + height`: 2 points wide, rounded, as tall as the
/// letters rather than the row (a 24-point row: an 18-point caret).
fn caret_quad(x: Pixels, top: Pixels, height: Pixels, color: theme::Token) -> gpui::PaintQuad {
    let inset = height * 0.125;
    fill(Bounds::new(point(x, top + inset), size(px(2.), height - inset * 2.)), rgb(color)).corner_radii(px(1.))
}

/// What the last paint drew, for the mouse and the input method to measure against.
#[derive(Default)]
pub struct Drawn {
    line: Option<ShapedLine>,
    bounds: Bounds<Pixels>,
    /// How far the text is shifted left, so the cursor stays in a box narrower than the text.
    scroll: Pixels,
    /// The mouse is down in the field: a move extends the selection.
    selecting: bool,
    /// The text and cursor last drawn, and since when: a change shows the caret at once.
    shown: (SharedString, usize),
    since: Option<Instant>,
    /// A redraw for the next blink is on its way.
    ticking: bool,
    /// The window's height when it was drawn: what hangs under the field knows its room.
    viewport: Pixels,
    /// Where the new-task box's content was last drawn, and its dropdown.
    panel: Bounds<Pixels>,
    pub menu: Bounds<Pixels>,
    /// A field of several lines (the conversation's composer): its lines wrapped at its width,
    /// every row they wrap into, the first row shown, and what they were shaped from (to shape
    /// again only on a change); and the pointer's last height, to pick the row it is over.
    lines: Vec<(usize, WrappedLine)>,
    rows: Vec<Row>,
    first: usize,
    shaped: Option<(SharedString, Option<Range<usize>>, Vec<(Range<usize>, theme::Token)>, Pixels, usize)>,
    line_height: Pixels,
    pointer_y: Pixels,
    /// The conversation's page draws the field (`chat_page`): its caret, in the window, and the
    /// places (UTF-16) on the rows above and below the caret, for ↑ and ↓.
    page: Option<(Bounds<Pixels>, Option<usize>, Option<usize>)>,
}

impl Drawn {
    pub fn set_panel(&mut self, bounds: Bounds<Pixels>) {
        self.panel = bounds;
    }

    /// The conversation's page drew the field at `bounds` and its caret at `caret` (window points).
    pub fn set_page(&mut self, bounds: Bounds<Pixels>, caret: Option<Bounds<Pixels>>) {
        self.bounds = bounds;
        let moves = self.page.and_then(|(_, up, down)| Some((up, down))).unwrap_or_default();
        self.page = caret.map(|caret| (caret, moves.0, moves.1));
        (self.line, self.rows, self.lines, self.shaped) = (None, Vec::new(), Vec::new(), None);
    }

    /// The page's places on the rows above and below its caret.
    pub fn set_page_moves(&mut self, up: Option<usize>, down: Option<usize>) {
        if let Some(page) = self.page.as_mut() {
            (page.1, page.2) = (up, down);
        }
    }

    /// True if `position` is over the new-task box's content, or the padding around it.
    pub fn over_panel(&self, position: gpui::Point<Pixels>) -> bool {
        let pad = px(14.);
        let (from, to) = (self.panel.origin - point(pad, pad), self.panel.bottom_right() + point(pad, pad));
        self.panel.size.width > px(1.) && Bounds::from_corners(from, to).contains(&position)
    }
}

pub type Shared = Rc<RefCell<Drawn>>;

impl Workspace {
    fn edit(&mut self, edit: Edit, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::FieldEdit { edit }, self.input, window, cx);
        cx.notify();
    }

    /// A key for the open field. True: it was an editing key, or one that must not type (⌃X).
    /// False: it types text (the input method inserts it) or is a ⌘ shortcut for a binding.
    pub fn field_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let (key, m) = (&event.keystroke.key, event.keystroke.modifiers);
        let mods = crate::mods(m);
        let vertical = matches!(key.as_str(), "up" | "down") && !m.platform && !m.alt && !m.control;
        match edit::key(key, mods) {
            _ if self.model.field().is_none() => return false,
            _ if vertical && let Some(at) = self.field_row_move(key == "down") => {
                self.edit(Edit::Move { to: edit::Motion::At(at), select: m.shift }, window, cx)
            }
            Some(Key::Edit(edit)) => self.edit(edit, window, cx),
            Some(Key::Copy) => drop(self.field_copy(false, window, cx)),
            Some(Key::Cut) => drop(self.field_copy(true, window, cx)),
            Some(Key::Paste) => drop(self.field_paste(window, cx)),
            None => return m.control,
        }
        true
    }

    /// ↑ or ↓ in a field of several rows: the byte under the cursor on the row drawn above or below.
    /// None on the first or last row (the field's own ↑ and ↓ go to its start or end).
    fn field_row_move(&self, down: bool) -> Option<usize> {
        let (_, field) = self.model.field()?;
        let drawn = self.drawn();
        let drawn = drawn.borrow();
        // The page drew it: the places it measured.
        if let Some((_, above, below)) = drawn.page {
            return if down { below } else { above }.map(|at| field.byte(at));
        }
        let on = drawn.row_of(field.cursor())?;
        let to = if down { on + 1 } else { on.checked_sub(1)? };
        let x = drawn.row_x(&drawn.rows[on], field.cursor());
        Some(drawn.row_index(drawn.rows.get(to)?, x))
    }

    /// ⌘C or ⌘X in a field. False: no field has the keyboard.
    pub fn field_copy(&mut self, cut: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let Some((_, field)) = self.model.field() else { return false };
        let text = field.selected().to_string();
        if !text.is_empty() {
            let verb = if cut { Verb::Cut } else { Verb::Copied };
            self.copy_text(text, None, verb, cx);
            if cut {
                self.edit(Edit::Cut, window, cx);
            }
        }
        true
    }

    /// The field that has the keyboard has text selected: ⌘C has something to copy.
    pub fn field_selected(&self) -> bool {
        self.model.field().is_some_and(|(_, field)| !field.selected().is_empty())
    }

    /// ⌘V in a field. False: no field has the keyboard.
    pub fn field_paste(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.field().is_none() {
            return false;
        }
        // Files copied in Finder go into the new-task line as paths.
        if self.paste_files(window, cx) {
            return true;
        }
        // An image and no text (a screenshot copied): attached to the message being written.
        let writing = self.model.field().is_some_and(|(of, _)| matches!(of, "compose" | "talk"));
        if writing && self.clipboard.text(cx).is_none() && self.paste_image(window, cx) {
            return true;
        }
        if let Some(text) = self.clipboard.text(cx) {
            self.edit(Edit::Paste(text), window, cx);
        }
        true
    }

    /// What the last paint drew of the field `of`. Each has its own: two can show at once (the
    /// box's line, and a note or the picker's filter).
    fn drawn_of(&self, of: &str) -> Shared {
        match of {
            "note" => self.note_field.clone(),
            "bug" => self.bug_field.clone(),
            // The picker and the palette are never open together.
            "picker" | "palette" => self.picker_field.clone(),
            "workbook" | "tab" | "task" | "worktree" | "project" | "address" | "comment" | "design" | "name"
            | "packet" | "board" => self.inline_field.clone(),
            "inspector" => self.inspector_field.clone(),
            "slot" => self.slot_field.clone(),
            // Drawn beside the composer: each its own.
            "btw" => self.btw_field.clone(),
            _ => self.field.clone(),
        }
    }

    /// That of the field that has the keyboard.
    fn drawn(&self) -> Shared {
        self.drawn_of(self.model.field().map_or("compose", |(of, _)| of))
    }

    /// The byte of the text nearest window position `x`.
    fn field_index(&self, x: Pixels) -> usize {
        let drawn = self.drawn();
        let drawn = drawn.borrow();
        let empty = self.model.field().is_none_or(|(_, field)| field.text().is_empty());
        // Several rows: the one the pointer is over, else the last above it.
        let shown = drawn.rows.iter().filter(|row| row.top.is_some());
        let row = shown.clone().rev().find(|row| row.top <= Some(drawn.pointer_y)).or(shown.clone().next());
        if let Some(row) = row.filter(|_| !empty) {
            return drawn.row_index(row, x - drawn.bounds.left());
        }
        match &drawn.line {
            Some(line) if !empty => line.closest_index_for_x(x - drawn.bounds.left() + drawn.scroll),
            _ => 0,
        }
    }

    /// A field opened, closed or lost the keyboard: a drag begun before is over.
    pub fn field_changed_hands(&mut self) {
        for of in [
            "compose",
            "note",
            "picker",
            "workbook",
            "tab",
            "worktree",
            "address",
            "comment",
            "design",
            "name",
            "packet",
            "board",
            "inspector",
            "slot",
        ] {
            self.drawn_of(of).borrow_mut().selecting = false;
        }
        // The new-task box closed: its panel is nowhere, and nothing is pointed at.
        if self.model.compose.is_none() {
            (self.field.borrow_mut().panel, self.pointing) = (Bounds::default(), None);
        }
    }

    /// While a name is typed it takes every key: its text, ⌫, ↵ and Esc.
    pub(crate) fn inline_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // A comment's ⇥: who sees it; ⌃G: a bigger field, or back.
        let tall = key.key == "g" && key.modifiers.control;
        if (key.key == "tab" || tall)
            && let Some(InlineInput::Comment { pane, .. }) = self.model.inline_input
            && let Some(typed) = self.model.typed_comment(pane)
        {
            cx.stop_propagation();
            use ottospace_core::model::threads::ThreadAct;
            let next = self.model.seen_next(pane, typed.id, typed.to, typed.pr);
            let act = if tall { ThreadAct::Tall } else { next };
            self.dispatch(Action::Thread { pane, thread: typed.id, act }, self.input, window, cx);
            return cx.notify();
        }
        // The box's name: ⇥ and ⇧⇥ go to its next picker, as from the line.
        if key.key == "tab" && matches!(self.model.inline_input, Some(InlineInput::Name { .. })) {
            cx.stop_propagation();
            let delta = if key.modifiers.shift { -1 } else { 1 };
            self.dispatch(Action::ComposePickerStep { delta }, self.input, window, cx);
            return cx.notify();
        }
        // A name is a text field: it edits as the others do, and what types text is left to
        // the input method.
        if !matches!(key.key.as_str(), "escape" | "enter") {
            if self.field_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        cx.stop_propagation();
        let action = match key.key.as_str() {
            "escape" => Action::InlineCancel,
            "enter"
                if key.modifiers.shift
                    && matches!(
                        self.model.inline_input,
                        Some(InlineInput::Comment { .. } | InlineInput::Board { .. })
                    ) =>
            {
                Action::FieldEdit { edit: ottospace_core::edit::Edit::Insert("\n".into()) }
            }
            "enter" if !event.is_held => Action::InlineSubmit,
            _ => return,
        };
        self.dispatch(action, self.input, window, cx);
        // The key that ended the wait is still down: its repeats are for nothing else. A held ↵
        // after a rename must not run what sits at the shell's prompt.
        self.sneak_spent = self.model.inline_input.is_none();
        // From a moved page's window its address is still to be sent.
        if self.stage_window(window) {
            let ws = cx.entity();
            cx.defer(move |cx| ws.update(cx, |ws, _| ws.sneak_spent = ws.model.inline_input.is_none()));
        }
    }

    /// True if a name is being typed and `position` is in its field: a click there
    /// places the cursor, and does not end the typing.
    pub fn in_inline_field(&self, position: gpui::Point<Pixels>) -> bool {
        let renaming = self.model.field().is_some_and(|(of, _)| {
            matches!(
                of,
                "workbook"
                    | "tab"
                    | "task"
                    | "worktree"
                    | "project"
                    | "address"
                    | "comment"
                    | "design"
                    | "name"
                    | "packet"
                    | "board"
            )
        });
        // A comment's: who sees it, under its field.
        let typed = self.marks.borrow().get(&crate::Mark::ThreadTyped).is_some_and(|at| at.contains(&position));
        (typed && self.model.edits_comment())
            || renaming && (typed || self.inline_field.borrow().bounds.contains(&position))
    }

    /// The Edit menu's Cut, Select All, Undo and Redo, and their keys when no handler took them.
    /// Nothing without a field that has the keyboard.
    pub fn field_menu(&mut self, key: Key, window: &Window, cx: &mut Context<Self>) {
        match key {
            Key::Edit(edit) if self.model.field().is_some() => self.edit(edit, window, cx),
            Key::Cut => drop(self.field_copy(true, window, cx)),
            _ => {}
        }
    }

    /// Where byte `at` of the open field's text was last drawn: its window x, the field's
    /// bounds, and the window's height then. `None`: not drawn yet.
    pub fn field_place(&self, at: usize) -> Option<(Pixels, Bounds<Pixels>, Pixels)> {
        let drawn = self.field.borrow();
        let empty = self.model.open_field().is_none_or(|(_, field)| field.text().is_empty());
        let x = match (&drawn.line, drawn.place(at)) {
            _ if empty => px(0.),
            (_, Some((x, _))) => x,
            (Some(line), None) => line.x_for_index(at),
            (None, None) => px(0.),
        };
        (drawn.bounds.size.width > px(1.))
            .then(|| (drawn.bounds.left() + x - drawn.scroll, drawn.bounds, drawn.viewport))
    }

    /// The mouse went down in the field at window `x`.
    pub fn field_press(&mut self, x: Pixels, count: usize, shift: bool, window: &Window, cx: &mut Context<Self>) {
        if self.model.field().is_none() {
            return;
        }
        self.drawn().borrow_mut().selecting = true;
        self.edit(Edit::Click { at: self.field_index(x), count, shift }, window, cx);
    }

    /// The pressed mouse moved to window `x`, inside the field or past its edge.
    pub fn field_drag(&mut self, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        if self.drawn().borrow().selecting && self.model.field().is_some() {
            self.edit(Edit::Drag { to: self.field_index(x) }, window, cx);
        }
    }

    /// The open field for the state: whose it is, the text, and the cursor and selection in
    /// UTF-16 units (JavaScript string indexes). `bounds` and `cursor_x` are as last drawn, in
    /// window points.
    pub fn field_snapshot(&self) -> serde_json::Value {
        let Some((of, field)) = self.model.field() else { return serde_json::Value::Null };
        // Where the cursor is, never the words (`Model::field_hidden`).
        let (text, selected) = match self.model.field_hidden() {
            true => ("", ""),
            false => (field.text(), field.selected()),
        };
        let drawn = self.drawn();
        let drawn = drawn.borrow();
        let (b, selection) = (drawn.bounds, field.selection());
        let x = match (&drawn.line, drawn.place(field.cursor())) {
            _ if let Some((caret, ..)) = drawn.page => caret.left() - b.left() + drawn.scroll,
            _ if field.text().is_empty() => px(0.),
            (_, Some((x, _))) => x,
            (Some(line), None) => line.x_for_index(field.cursor()),
            (None, None) => px(0.),
        };
        serde_json::json!({
            "of": of,
            "text": text,
            "cursor": field.utf16(field.cursor()),
            "selection": [field.utf16(selection.start), field.utf16(selection.end)],
            "selected": selected,
            "marked": field.marked().map(|m| [field.utf16(m.start), field.utf16(m.end)]),
            "bounds": [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)],
            "cursor_x": f32::from(b.origin.x + x - drawn.scroll),
        })
    }

    /// The open field as an element: as wide as its parent lets it be, one line tall.
    pub fn render_field(&self, placeholder: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let of = self.model.open_field().map_or("compose", |(of, _)| of);
        self.render_field_of(of, placeholder, cx)
    }

    /// The field `of` (`compose`, `note`, `picker`, `apps` or `mark`), whether or not it has the keyboard.
    pub fn render_field_of(
        &self,
        of: &'static str,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let field = self.model.field_of(of).cloned().unwrap_or_default();
        // The new-task line shows which of its tags are understood.
        let spans = if of == "compose" { self.model.compose_spans() } else { Vec::new() };
        let spans = spans.into_iter().map(|span| (span.range, crate::new_task::tag_color(span.mark))).collect();
        div()
            .id(("field", of.len()))
            .flex_1()
            .min_w_0()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.drawn_of(of).borrow_mut().pointer_y = event.position.y;
                    this.field_press(event.position.x, event.click_count, event.modifiers.shift, window, cx);
                    // A name sits in its row: the row's click would open it, and the section's
                    // take the keyboard back. Either ends the rename.
                    if this.in_inline_field(event.position) {
                        cx.stop_propagation();
                    }
                }),
            )
            .child(FieldElement {
                workspace: cx.entity(),
                spans,
                active: self.model.field().is_some_and(|(has, _)| has == of),
                focus: self.focus.clone(),
                drawn: self.drawn_of(of),
                text: field.text().to_string().into(),
                selection: field.selection(),
                cursor: field.cursor(),
                marked: field.marked(),
                placeholder: placeholder.into(),
                accent: theme::accent(self.model.mode()),
                // The new-task box has several rows.
                rows: match of {
                    "btw" | "board" => ROWS,
                    "comment" => crate::viewer::comment_rows(&self.model)[1],
                    "compose" => ROWS,
                    _ => 1,
                },
            })
    }
}

impl Workspace {
    /// Where the input method's candidate window goes for UTF-16 `range` of the field drawn in
    /// `bounds` (none: where it was last drawn): at the page's caret, else under the range.
    pub(crate) fn candidate(&self, range: Range<usize>, bounds: Option<Bounds<Pixels>>) -> Option<Bounds<Pixels>> {
        let (_, field) = self.model.field()?;
        let drawn = self.drawn();
        let drawn = drawn.borrow();
        let bounds = bounds.unwrap_or(drawn.bounds);
        // The page drew it: at its caret.
        if let Some((caret, ..)) = drawn.page {
            return Some(caret);
        }
        // Several rows: under the row the range starts on.
        if let Some((x, top)) = drawn.place(field.byte(range.start)).filter(|_| !field.text().is_empty()) {
            let (left, height) = (drawn.bounds.left() + x, drawn.line_height);
            return Some(Bounds::new(point(left, top), size(px(1.), height)));
        }
        let line = drawn.line.as_ref().filter(|_| !field.text().is_empty())?;
        let x = |utf16| bounds.left() + line.x_for_index(field.byte(utf16)) - drawn.scroll;
        Some(Bounds::from_corners(point(x(range.start), bounds.top()), point(x(range.end), bounds.bottom())))
    }
}

/// The input method (IME, dead keys, the accent menu, dictation) talks to the open field, else
/// to an editable viewer with the keyboard (`editing::viewer_ime`: its caret's lines). Ranges are
/// UTF-16; the core converts.
impl EntityInputHandler for Workspace {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if let Some((_, shown, _)) = self.viewer_ime() {
            use ottospace_core::edit::{byte_at, utf16_at};
            let (from, to) = (byte_at(shown, range.start), byte_at(shown, range.end.max(range.start)));
            adjusted.replace(utf16_at(shown, from)..utf16_at(shown, to));
            return Some(shown[from..to].to_string());
        }
        let (_, field) = self.model.field()?;
        let bytes = field.byte(range.start)..field.byte(range.end).max(field.byte(range.start));
        adjusted.replace(field.utf16(bytes.start)..field.utf16(bytes.end));
        Some(field.text()[bytes].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        if let Some((span, shown, caret)) = self.viewer_ime() {
            let at = |byte: usize| ottospace_core::edit::utf16_at(shown, byte.saturating_sub(span.start));
            let selection = caret.selection();
            let reversed = caret.head < caret.anchor;
            return Some(UTF16Selection { range: at(selection.start)..at(selection.end), reversed });
        }
        let (_, field) = self.model.field()?;
        let selection = field.selection();
        Some(UTF16Selection {
            range: field.utf16(selection.start)..field.utf16(selection.end),
            reversed: !selection.is_empty() && field.cursor() == selection.start,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if let Some((span, shown, caret)) = self.viewer_ime() {
            let at = |byte: usize| ottospace_core::edit::utf16_at(shown, byte.saturating_sub(span.start));
            return caret.marked.as_ref().map(|m| at(m.start)..at(m.end));
        }
        let (_, field) = self.model.field()?;
        field.marked().map(|m| field.utf16(m.start)..field.utf16(m.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.viewer_unmark(window, cx) {
            self.edit(Edit::Unmark, window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.input == crate::Origin::User && self.model.composing() {
            self.typing_log.borrow_mut().compose.input(Instant::now());
        }
        if self.viewer_ime_input(range.clone(), text, false, window, cx) {
            return;
        }
        self.edit(Edit::Replace { range, text: text.into() }, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewer_ime_input(range.clone(), text, true, window, cx) {
            return;
        }
        self.edit(Edit::Mark { range, text: text.into(), selected }, window, cx);
    }

    /// Where the candidate window goes: under the marked text.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.viewer_ime().is_some() {
            let id = self.model.keyboard_editor()?;
            return self.viewers.get(&id)?.caret_at.get();
        }
        self.candidate(range, Some(bounds))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (_, field) = self.model.field()?;
        // Several rows: the row at that height.
        self.drawn().borrow_mut().pointer_y = point.y;
        Some(field.utf16(self.field_index(point.x)))
    }
}

/// A row of a field of several lines: the line it is in (`Drawn.lines`), which of that line's
/// rows, its bytes, and its top while it shows.
#[derive(Clone)]
struct Row {
    line: usize,
    of: usize,
    range: Range<usize>,
    top: Option<Pixels>,
}

impl Drawn {
    /// The row the caret at byte `at` is drawn on: at a wrap, the end of the row before it.
    fn row_of(&self, at: usize) -> Option<usize> {
        self.rows.iter().position(|row| row.range.start <= at && at <= row.range.end)
    }

    /// Where byte `at` is drawn, from `row`'s left edge.
    fn row_x(&self, row: &Row, at: usize) -> Pixels {
        let Some((from, line)) = self.lines.get(row.line) else { return px(0.) };
        let layout = &line.unwrapped_layout;
        layout.x_for_index(at.saturating_sub(*from)) - layout.x_for_index(row.range.start.saturating_sub(*from))
    }

    /// Where the caret at byte `at` is drawn while its row shows: from the field's left, and its top.
    fn place(&self, at: usize) -> Option<(Pixels, Pixels)> {
        let row = &self.rows[self.row_of(at)?];
        Some((self.row_x(row, at), row.top?))
    }

    /// The byte nearest `x` from `row`'s left edge, on that row.
    fn row_index(&self, row: &Row, x: Pixels) -> usize {
        let Some((from, line)) = self.lines.get(row.line) else { return 0 };
        let y = self.line_height * (row.of as f32 + 0.5);
        let at = line.closest_index_for_position(point(x.max(px(0.)), y), self.line_height);
        (from + at.unwrap_or_else(|at| at)).clamp(row.range.start, row.range.end)
    }
}

/// The rows of `lines` (each line's start, and the line wrapped): one per wrap, and its last.
fn rows_of(lines: &[(usize, WrappedLine)]) -> Vec<Row> {
    let mut rows = Vec::new();
    for (line, (from, wrapped)) in lines.iter().enumerate() {
        let runs = &wrapped.unwrapped_layout.runs;
        let ends = wrapped.wrap_boundaries.iter().map(|b| runs[b.run_ix].glyphs[b.glyph_ix].index);
        let mut start = 0;
        for (of, end) in ends.chain([wrapped.len()]).enumerate() {
            rows.push(Row { line, of, range: from + start..from + end, top: None });
            start = end;
        }
    }
    rows
}

/// `text` shaped and wrapped at `width`, a line per `\n`: each with where it starts.
fn wrapped(
    text: &SharedString,
    size: Pixels,
    runs: &[TextRun],
    width: Option<Pixels>,
    window: &Window,
) -> Vec<(usize, WrappedLine)> {
    let lines = window.text_system().shape_text(text.clone(), size, runs, width, None).unwrap_or_default();
    let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1));
    starts.zip(lines).collect()
}

/// Paints the line, the selection and the caret, and registers the input handler.
struct FieldElement {
    workspace: Entity<Workspace>,
    /// Tags to draw in their colour, by their bytes in the text.
    spans: Vec<(Range<usize>, theme::Token)>,
    /// The field has the keyboard: not under the key reference or the quit question.
    active: bool,
    focus: FocusHandle,
    drawn: Shared,
    text: SharedString,
    selection: Range<usize>,
    cursor: usize,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    accent: theme::Token,
    /// The most rows it shows: 1, one line that scrolls sideways; more, each line wrapped.
    rows: usize,
}

/// The most lines the conversation's composer shows; past them, those around the cursor.
pub(crate) const ROWS: usize = 8;

impl IntoElement for FieldElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for FieldElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let line_height = window.line_height();
        if self.rows == 1 {
            style.size.height = line_height.into();
            return (window.request_layout(style, [], cx), ());
        }
        // Several rows: as many as the text wraps into at the width it is given, at most `rows`.
        // Only its first `rows` lines are shaped: each is a row at least.
        let text_style = window.text_style();
        let (font, font_size) = (text_style.font(), text_style.font_size.to_pixels(window.rem_size()));
        let empty = self.text.is_empty();
        let text = if empty { &self.placeholder } else { &self.text };
        let cap = self.rows;
        let head: SharedString = text.split_inclusive('\n').take(cap).collect::<String>().into();
        let measure = move |known: gpui::Size<Option<Pixels>>,
                            space: gpui::Size<gpui::AvailableSpace>,
                            window: &mut Window,
                            _: &mut App| {
            let width = known.width.or(match space.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let run = TextRun {
                len: head.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            // A placeholder is painted right of the caret (`paint_rows`): measured at that width.
            let width = width.map(|width| width - px(if empty { PLACEHOLDER_GAP } else { 0. }));
            let lines = wrapped(&head, font_size, &[run], width, window);
            let rows = lines.iter().map(|(_, line)| line.wrap_boundaries.len() + 1).sum::<usize>();
            size(width.unwrap_or(px(0.)), line_height * rows.clamp(1, cap) as f32)
        };
        (window.request_measured_layout(style, measure), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // The workspace's root has the focus, so the field gets text without taking it.
        if self.active {
            window.handle_input(&self.focus, ElementInputHandler::new(bounds, self.workspace.clone()), cx);
        }
        if self.rows > 1 {
            self.paint_rows(bounds, window, cx);
            return self.listen(window);
        }

        let style = window.text_style();
        let empty = self.text.is_empty();
        let (shown, color) = match empty {
            true => (self.placeholder.clone(), rgb(theme::MUTED).into()),
            false => (self.text.clone(), style.color),
        };
        let runs = self.runs(&shown, color, style.font(), empty);
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(shown, font_size, &runs, None);
        let x = |index: usize| if empty { px(0.) } else { line.x_for_index(index) };

        let mut drawn = self.drawn.borrow_mut();
        drawn.page = None;
        // Keep the cursor in view; never scroll past the text's end.
        let (cursor_x, width) = (x(self.cursor), bounds.size.width - px(2.));
        let furthest = if empty { px(0.) } else { (line.width - width).max(px(0.)) };
        drawn.scroll = drawn.scroll.max(cursor_x - width).min(cursor_x).min(furthest).max(px(0.));
        let origin = bounds.origin - point(drawn.scroll, px(0.));

        let caret_on = self.blink(&mut drawn, cx);

        let selection = self.selection.clone();
        let line_height = window.line_height();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            // A tag that is understood sits on a faint chip of its own colour.
            for (range, tint) in self.spans.iter().filter(|(range, _)| !empty && range.end <= self.text.len()) {
                let (from, to) = (origin.x + x(range.start) - px(2.), origin.x + x(range.end) + px(2.));
                let chip =
                    Bounds::from_corners(point(from, bounds.top() + px(1.)), point(to, bounds.bottom() - px(1.)));
                window.paint_quad(fill(chip, gpui::Hsla::from(rgb(*tint)).opacity(0.14)).corner_radii(px(4.)));
            }
            if !selection.is_empty() {
                let (from, to) = (origin.x + x(selection.start), origin.x + x(selection.end));
                let quad = Bounds::from_corners(point(from, bounds.top()), point(to, bounds.bottom()));
                window.paint_quad(fill(quad, rgb(theme::SELECTION)));
            }
            let gap = point(px(if empty { PLACEHOLDER_GAP } else { 0. }), px(0.));
            let _ = line.paint(origin + gap, line_height, window, cx);
            if selection.is_empty() && caret_on && self.active {
                window.paint_quad(caret_quad(origin.x + cursor_x, bounds.top(), bounds.size.height, self.accent));
            }
        });
        drawn.line = Some(line);
        (drawn.rows, drawn.lines, drawn.shaped) = (Vec::new(), Vec::new(), None);
        drawn.bounds = bounds;
        drawn.viewport = window.viewport_size().height;
        drop(drawn);
        self.listen(window);
    }
}

impl FieldElement {
    /// The text's runs: one between each two places where the look changes, a tag's ends (in its
    /// colour) and the composition's (underlined).
    fn runs(&self, shown: &str, color: gpui::Hsla, font: gpui::Font, empty: bool) -> Vec<TextRun> {
        let run = |len: usize, color: gpui::Hsla, underline: bool| TextRun {
            len,
            font: font.clone(),
            color,
            background_color: None,
            underline: underline.then_some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
            strikethrough: None,
        };
        let (marked, spans) = (self.marked.clone().filter(|_| !empty), self.spans.iter().filter(|_| !empty));
        let mut cuts: Vec<usize> = spans.clone().flat_map(|(range, _)| [range.start, range.end]).collect();
        cuts.extend(marked.iter().flat_map(|m| [m.start, m.end]));
        cuts.extend([0, shown.len()]);
        cuts.retain(|cut| *cut <= shown.len() && shown.is_char_boundary(*cut));
        cuts.sort_unstable();
        cuts.dedup();
        let part = |ends: &[usize]| {
            let (from, to) = (ends[0], ends[1]);
            let tag = spans.clone().find(|(range, _)| range.start <= from && to <= range.end);
            let composing = marked.as_ref().is_some_and(|m| m.start <= from && to <= m.end);
            run(to - from, tag.map_or(color, |(_, tint)| rgb(*tint).into()), composing)
        };
        cuts.windows(2).map(part).collect()
    }

    /// True while the caret shows. Asks for the redraw of the next blink, for the field with
    /// the keyboard only: one that only shows asks for none.
    fn blink(&self, drawn: &mut Drawn, cx: &mut App) -> bool {
        let now = Instant::now();
        if drawn.shown != (self.text.clone(), self.cursor) {
            drawn.shown = (self.text.clone(), self.cursor);
            drawn.since = Some(now);
        }
        let caret_on = ((now - drawn.since.unwrap_or(now)).as_millis() / BLINK.as_millis()).is_multiple_of(2);
        if self.active && !drawn.ticking {
            drawn.ticking = true;
            let (shared, workspace) = (self.drawn.clone(), self.workspace.downgrade());
            cx.spawn(async move |cx| {
                cx.background_executor().timer(BLINK).await;
                shared.borrow_mut().ticking = false;
                let _ = workspace.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        caret_on
    }

    /// A field of several lines: each line wrapped at the field's width, at most `rows` rows,
    /// those around the cursor; the selection and the caret on the rows they are on.
    fn paint_rows(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let style = window.text_style();
        let empty = self.text.is_empty();
        let (shown, color) = match empty {
            true => (self.placeholder.clone(), rgb(theme::MUTED).into()),
            false => (self.text.clone(), style.color),
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();
        let mut drawn = self.drawn.borrow_mut();
        drawn.page = None;
        // Shaped again only when the text, its composition or the width changed: not to blink.
        let marked = self.marked.clone().filter(|_| !empty);
        // A placeholder wraps in the width it is drawn in, right of the caret.
        let width = bounds.size.width - px(if empty { PLACEHOLDER_GAP } else { 0. });
        let key = Some((shown.clone(), marked.clone(), self.spans.clone(), width, crate::look::id()));
        if drawn.shaped != key || drawn.line_height != line_height {
            let runs = self.runs(&shown, color, style.font(), empty);
            drawn.lines = wrapped(&shown, font_size, &runs, Some(width), window);
            drawn.rows = rows_of(&drawn.lines);
            (drawn.shaped, drawn.line_height) = (key, line_height);
        }
        let on = drawn.row_of(self.cursor).unwrap_or(0);
        // The rows shown move only as far as the cursor needs.
        let last = drawn.rows.len().saturating_sub(self.rows);
        let first = drawn.first.min(on).max((on + 1).saturating_sub(self.rows)).min(last);
        let caret_on = self.blink(&mut drawn, cx);
        let shows = first..first + self.rows;
        for (at, row) in drawn.rows.iter_mut().enumerate() {
            row.top = shows.contains(&at).then(|| bounds.top() + line_height * (at - first) as f32);
        }
        let shaped = &*drawn;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let drawn = shaped;
            for (at, row) in drawn.rows.iter().enumerate().skip(first).take(self.rows) {
                let top = row.top.unwrap_or(bounds.top());
                let x = |index: usize| bounds.left() + if empty { px(0.) } else { drawn.row_x(row, index) };
                let (start, end) = (row.range.start, row.range.end);
                // A tag that is understood sits on a faint chip of its own colour, on its row.
                for (range, tint) in
                    self.spans.iter().filter(|(range, _)| !empty && range.start < end && range.end > start)
                {
                    let (from, to) = (x(range.start.max(start)) - px(2.), x(range.end.min(end)) + px(2.));
                    let chip = Bounds::from_corners(point(from, top + px(1.)), point(to, top + line_height - px(1.)));
                    window.paint_quad(fill(chip, gpui::Hsla::from(rgb(*tint)).opacity(0.14)).corner_radii(px(4.)));
                }
                let (from, to) = (self.selection.start.max(start), self.selection.end.min(end));
                if from < to || (self.selection.start < start && self.selection.end > end) {
                    let quad = Bounds::from_corners(point(x(from), top), point(x(to.max(from)), top + line_height));
                    window.paint_quad(fill(quad, rgb(theme::SELECTION)));
                }
                // A line is painted whole, from its first row's top: once, at its first row shown.
                if row.of == 0 || at == first {
                    let line_top = top - line_height * row.of as f32;
                    let gap = px(if empty { PLACEHOLDER_GAP } else { 0. });
                    let _ = drawn.lines[row.line].1.paint(
                        point(bounds.left() + gap, line_top),
                        line_height,
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
            let caret = drawn.rows.get(on).and_then(|row| Some((row, row.top?)));
            if let Some((row, top)) = caret.filter(|_| self.selection.is_empty() && caret_on && self.active) {
                let x = bounds.left() + if empty { px(0.) } else { drawn.row_x(row, self.cursor) };
                window.paint_quad(caret_quad(x, top, line_height, self.accent));
            }
        });
        drawn.first = first;
        drawn.line = None;
        drawn.scroll = px(0.);
        drawn.bounds = bounds;
        drawn.viewport = window.viewport_size().height;
    }

    /// The mouse and modifier handlers every field has.
    fn listen(&self, window: &mut Window) {
        // On the window, not the field: a drag goes on past its edges, and ends anywhere.
        let (workspace, shared) = (self.workspace.clone(), self.drawn.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if event.pressed_button == Some(MouseButton::Left) {
                shared.borrow_mut().pointer_y = event.position.y;
                workspace.update(cx, |this, cx| this.field_drag(event.position.x, window, cx));
            }
        });
        let shared = self.drawn.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, _, _, _| shared.borrow_mut().selecting = false);
        listen_pointing(&self.workspace, window);
    }
}

/// With ⌥ held over the workspace, the new-task box, drawn natively or by its page, outlines what a
/// click would reference. ⌥ alone, the pointer still: the root's `on_modifiers_changed`.
pub(crate) fn listen_pointing(workspace: &Entity<Workspace>, window: &mut Window) {
    let of = workspace.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble {
            of.update(cx, |this, cx| this.compose_hover(event.position, event.modifiers.alt, cx));
        }
    });
}
