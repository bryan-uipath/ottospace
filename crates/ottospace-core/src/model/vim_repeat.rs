//! Vim's `.`: the last change, and what was typed in it, done again where the caret is.

use super::{Effect, Model, PaneId};
use crate::caret::{self, By, Caret, EditKey};
use crate::vim_edit::{self, Command, Enter, Mode};
use unicode_segmentation::UnicodeSegmentation;

/// The last change, for `.`. Never in the state.
#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    command: Command,
    /// Visual's selection it was over, by its size.
    extent: Option<Extent>,
    /// What was typed after it, until Esc.
    typed: Vec<Typed>,
    /// Where it is still being typed.
    typing: Option<PaneId>,
}

/// As much text again: `rows` lines on; of characters, `chars` on one line, else up to that
/// column of the last.
#[derive(Clone, Copy, Debug)]
struct Extent {
    lines: bool,
    rows: usize,
    chars: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Typed {
    Text(String),
    Key(EditKey),
}

impl Model {
    /// `command` in viewer `id`, kept for `.` if it changed the text or began typing.
    pub(super) fn vim_run(&mut self, id: PaneId, command: Command, effects: &mut Vec<Effect>) {
        if let Command::Repeat { count } = command {
            return self.vim_again(id, count, effects);
        }
        if !command.changes() {
            return self.vim_do(id, command, effects);
        }
        let extent = self.vim_extent(id);
        let was = self.doc(id).map(|doc| doc.buffer.top());
        self.vim_do(id, command.clone(), effects);
        let typing = self.viewer_mode(id) == Some(Mode::Insert);
        if typing || self.doc(id).map(|doc| doc.buffer.top()) != was {
            self.repeat = Some(Repeat { command, extent, typed: Vec::new(), typing: typing.then_some(id) });
        }
    }

    /// Visual's selection in viewer `id`, by its size.
    fn vim_extent(&self, id: PaneId) -> Option<Extent> {
        let mode = self.viewer_mode(id).filter(|mode| mode.visual())?;
        let (caret, buffer) = (self.viewer(id)?.caret.as_ref()?, &self.doc(id)?.buffer);
        let (from, to) = (caret.anchor.min(caret.head), caret.anchor.max(caret.head));
        let rows = buffer.line_of(to) - buffer.line_of(from);
        let start = if rows == 0 { from } else { buffer.line_start(buffer.line_of(to)) };
        let chars = buffer.text()[start..to].graphemes(true).count() + 1;
        Some(Extent { lines: mode == Mode::VisualLine, rows, chars })
    }

    /// What is typed in Insert, kept for `.`; the caret moved since: only this on, as in vim.
    pub(super) fn vim_typed(&mut self, id: PaneId, typed: Typed) {
        if self.viewer_mode(id) != Some(Mode::Insert) {
            return;
        }
        let head = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        let on = self.doc(id).is_some_and(|doc| doc.after.is_some() && doc.after == head);
        if !on || self.repeat.as_ref().is_none_or(|repeat| repeat.typing != Some(id)) {
            let command = Command::Insert(Enter::Before);
            self.repeat = Some(Repeat { command, extent: None, typed: Vec::new(), typing: Some(id) });
        }
        let Some(repeat) = &mut self.repeat else { return };
        match (repeat.typed.last_mut(), typed) {
            (Some(Typed::Text(text)), Typed::Text(more)) => text.push_str(&more),
            (_, typed) => repeat.typed.push(typed),
        }
    }

    /// Text put over `over` in viewer `id` (an accent picked for the letter before it).
    pub(super) fn vim_typed_over(&mut self, id: PaneId, over: &std::ops::Range<usize>, text: &str) {
        let Some((caret, doc)) = self.viewer(id).and_then(|v| v.caret.as_ref()).zip(self.doc(id)) else { return };
        let gone = match caret.marked.is_none() && caret.anchor == caret.head && over.end == caret.head {
            true => doc.buffer.text().get(over.clone()).map_or(0, |was| was.graphemes(true).count()),
            false => 0,
        };
        for _ in 0..gone {
            self.vim_typed(id, Typed::Key(EditKey::Delete { back: true, by: By::Char }));
        }
        if !text.is_empty() {
            self.vim_typed(id, Typed::Text(text.into()));
        }
    }

    /// Esc in Insert: what `.` types is whole.
    pub(super) fn vim_typed_ends(&mut self) {
        if let Some(repeat) = &mut self.repeat {
            repeat.typing = None;
        }
    }

    /// `.` in viewer `id`; `count`: in place of its own.
    fn vim_again(&mut self, id: PaneId, count: Option<u32>, effects: &mut Vec<Effect>) {
        let Some(mut repeat) = self.repeat.take() else { return };
        repeat.command.recount(count);
        if let Some(extent) = repeat.extent {
            self.vim_select(id, extent);
        }
        self.vim_do(id, repeat.command.clone(), effects);
        if self.viewer_mode(id) == Some(Mode::Insert) {
            for typed in &repeat.typed {
                match typed {
                    Typed::Text(text) => self.vim_type(id, text, effects),
                    Typed::Key(key) => self.viewer_edit_key(id, *key, effects),
                }
            }
            self.vim_escape(id);
        }
        if let Some(vim) = self.viewers.get_mut(&id).and_then(|view| view.vim.as_mut()) {
            vim.mode = Mode::Normal;
        }
        repeat.typing = None;
        self.repeat = Some(repeat);
    }

    fn vim_type(&mut self, id: PaneId, text: &str, effects: &mut Vec<Effect>) {
        let Some((caret, doc)) = self.viewer(id).and_then(|v| v.caret.as_ref()).zip(self.doc(id)) else { return };
        let (at, text) = (caret.head, caret::pasted(&doc.buffer, text));
        if doc.buffer.text().len() + text.len() <= crate::viewer::MAX_BYTES as usize {
            self.change(id, at..at, &text, super::editing::Run::Change, false, effects);
        }
    }

    /// Visual over as much text as `extent`, from the caret of viewer `id` on.
    fn vim_select(&mut self, id: PaneId, extent: Extent) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(at), Some(vim), buffer) = (view.caret.as_ref().map(|c| c.head), view.vim.as_mut(), &doc.buffer)
        else {
            return;
        };
        let line = (buffer.line_of(at) + extent.rows).min(vim_edit::last_line(buffer));
        let from = if extent.rows == 0 { at } else { buffer.line_start(line) };
        let rest = &buffer.text()[from..(buffer.line_start(line) + buffer.line(line).len()).max(from)];
        let head = rest.grapheme_indices(true).take(extent.chars).last().map_or(from, |(i, _)| from + i);
        vim.mode = if extent.lines { Mode::VisualLine } else { Mode::Visual };
        view.caret = Some(Caret::span(at, head.max(at), None));
    }
}
