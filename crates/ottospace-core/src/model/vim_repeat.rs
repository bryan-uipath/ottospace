//! Vim's `.`: the last change, and what was typed in it, done again where the caret is.

use super::{Effect, Model, PaneId};
use crate::caret::{self, By, Caret, EditKey};
use crate::viewer::MAX_BYTES;
use crate::vim_edit::{self, Command, Enter, Mode};
use crate::vim_op::line_end;
use unicode_segmentation::UnicodeSegmentation;

/// The last change, for `.`. Never in the state.
#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    command: Command,
    /// `3.` over an insert: its text three times, then and after.
    times: Option<u32>,
    /// Visual's selection it was over, by its size.
    extent: Option<Extent>,
    /// What was typed after it, until Esc.
    typed: Vec<Typed>,
    /// Where it is still being typed.
    typing: Option<PaneId>,
}

/// As much text again: `rows` lines on; of characters, `chars` on one line, else up to that
/// column of the last (`$`: its end).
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
        let extent = self.vim_extent(id);
        let was = self.doc(id).map(|doc| doc.buffer.top());
        let cases = self.vim_cases(id, &command);
        self.vim_do(id, command.clone(), effects);
        if command.takes_visual() {
            self.vim_visual_ends(id);
        }
        if !command.changes() {
            return;
        }
        let typing = self.viewer_mode(id) == Some(Mode::Insert);
        // `gi` again is `i`, where the caret is.
        let command = if command == Command::Insert(Enter::Last) { Command::Insert(Enter::Before) } else { command };
        if typing || cases || self.doc(id).map(|doc| doc.buffer.top()) != was {
            self.repeat =
                Some(Repeat { command, times: None, extent, typed: Vec::new(), typing: typing.then_some(id) });
        }
    }

    /// Visual's selection in viewer `id`, by its size.
    fn vim_extent(&self, id: PaneId) -> Option<Extent> {
        let mode = self.viewer_mode(id).filter(|mode| mode.visual())?;
        let (caret, buffer) = (self.viewer(id)?.caret.as_ref()?, &self.doc(id)?.buffer);
        let (from, to) = (caret.anchor.min(caret.head), caret.anchor.max(caret.head));
        let rows = buffer.line_of(to) - buffer.line_of(from);
        let start = if rows == 0 { from } else { buffer.line_start(buffer.line_of(to)) };
        let chars = match caret.goal {
            Some(usize::MAX) => usize::MAX,
            _ => buffer.text()[start..to].graphemes(true).count() + 1,
        };
        Some(Extent { lines: mode == Mode::VisualLine, rows, chars })
    }

    /// Before an edit in Insert: the caret moved since the last, so what is typed from here on is
    /// what `.` types, and one step for `u`, as in vim.
    pub(super) fn vim_typing(&mut self, id: PaneId) {
        if self.viewer_mode(id) != Some(Mode::Insert) {
            return;
        }
        let head = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        let on = self.doc(id).is_some_and(|doc| doc.after.is_some() && doc.after == head);
        if !on || self.repeat.as_ref().is_none_or(|repeat| repeat.typing != Some(id)) {
            let command = Command::Insert(Enter::Before);
            self.repeat = Some(Repeat { command, times: None, extent: None, typed: Vec::new(), typing: Some(id) });
            self.change_starts(id);
        }
    }

    /// What is typed in Insert, kept for `.`.
    pub(super) fn vim_typed(&mut self, id: PaneId, typed: Typed) {
        self.vim_typing(id);
        if self.viewer_mode(id) != Some(Mode::Insert) {
            return;
        }
        let Some(repeat) = &mut self.repeat else { return };
        match (repeat.typed.last_mut(), typed) {
            (Some(Typed::Text(text)), Typed::Text(more)) => text.push_str(&more),
            (_, typed) => repeat.typed.push(typed),
        }
    }

    /// Text put over `over` in viewer `id` (an accent picked for the letter before it); none while
    /// an input method composes it.
    pub(super) fn vim_typed_over(&mut self, id: PaneId, over: &std::ops::Range<usize>, text: &str) {
        self.vim_typing(id);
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

    /// `.` in viewer `id`; `count`: in place of its own. Nothing to do, or a text too large to
    /// open: all as it was, that count too.
    fn vim_again(&mut self, id: PaneId, count: Option<u32>, effects: &mut Vec<Effect>) {
        let Some(old) = self.repeat.clone() else { return };
        // What it types is kept in this one meanwhile, not in the old.
        self.repeat = Some(Repeat { typed: Vec::new(), typing: Some(id), ..old.clone() });
        let caret = self.viewer(id).and_then(|view| view.caret.clone());
        let was = self.doc(id).map(|doc| (doc.buffer.top(), doc.buffer.text().len()));
        let mut repeat = Repeat { typing: None, times: count.or(old.times), ..old.clone() };
        repeat.command.recount(count);
        if let Some(extent) = repeat.extent {
            self.vim_select(id, extent);
        }
        let fits = self.vim_replay(id, &repeat, effects);
        self.vim_visual_ends(id);
        let now = self.doc(id).map(|doc| (doc.buffer.top(), doc.buffer.text().len()));
        let grown = now.map(|n| n.1) > was.map(|w| w.1).max(Some(MAX_BYTES as usize));
        if !fits || grown {
            while self.doc(id).map(|doc| doc.buffer.top()) != was.map(|w| w.0) {
                if !self.viewer_history(id, false, true, effects) {
                    break;
                }
            }
            if let Some((view, doc)) = self.view_doc(id) {
                doc.buffer.forget_redo();
                view.caret = caret;
            }
        }
        let changed = self.doc(id).map(|doc| doc.buffer.top()) != was.map(|w| w.0);
        self.repeat = Some(if changed { repeat } else { Repeat { typing: None, ..old } });
    }

    /// `repeat`'s command and what was typed after it, in viewer `id`. False: more than a file the
    /// viewer opens; it stops there.
    fn vim_replay(&mut self, id: PaneId, repeat: &Repeat, effects: &mut Vec<Effect>) -> bool {
        let Some((head, doc)) = self.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head).zip(self.doc(id)) else {
            return true;
        };
        let line = doc.buffer.line_of(head);
        let opened = match repeat.command {
            Command::Insert(Enter::Below) => Some((line_end(&doc.buffer, line), "")),
            Command::Insert(Enter::Above) => Some((doc.buffer.line_start(line), caret::line_ending(&doc.buffer))),
            _ => None,
        };
        self.vim_do(id, repeat.command.clone(), effects);
        if self.viewer_mode(id) != Some(Mode::Insert) {
            return true;
        }
        let (from, ending) = opened.unwrap_or_else(|| (self.vim_head(id), ""));
        let mut fits = self.vim_retype(id, repeat, effects);
        let more = match repeat.command {
            Command::Insert(_) => repeat.times.unwrap_or(1).max(1) as usize - 1,
            _ => 0,
        };
        if fits && more > 0 {
            // What came, as many times more at once; not where ⌫ took text before it: key by key.
            let (to, len) = (self.vim_head(id), self.doc(id).map_or(0, |doc| doc.buffer.text().len()));
            let came =
                self.doc(id).and_then(|doc| doc.buffer.text().get(from..to)).map(|came| format!("{ending}{came}"));
            let whole = !repeat.typed.iter().any(|typed| matches!(typed, Typed::Key(EditKey::Delete { .. })));
            fits = match came.filter(|_| whole) {
                Some(came) if came.len().saturating_mul(more) > (MAX_BYTES as usize).saturating_sub(len) => false,
                Some(came) => {
                    self.vim_type(id, &came.repeat(more), effects);
                    true
                }
                None => (0..more.min(1000)).all(|_| {
                    if opened.is_some() {
                        self.vim_do(id, repeat.command.clone(), effects);
                    }
                    self.vim_retype(id, repeat, effects)
                }),
            };
        }
        self.vim_escape(id);
        fits
    }

    /// What `repeat` typed, typed again in viewer `id`. False: the text is past what it opens.
    fn vim_retype(&mut self, id: PaneId, repeat: &Repeat, effects: &mut Vec<Effect>) -> bool {
        let len = |m: &Model| m.doc(id).map_or(0, |doc| doc.buffer.text().len());
        let most = len(self).max(MAX_BYTES as usize);
        repeat.typed.iter().all(|typed| {
            match typed {
                Typed::Text(text) => self.vim_type(id, text, effects),
                Typed::Key(key) => self.viewer_edit_key(id, *key, effects),
            }
            len(self) <= most
        })
    }

    fn vim_type(&mut self, id: PaneId, text: &str, effects: &mut Vec<Effect>) {
        let Some((caret, doc)) = self.viewer(id).and_then(|v| v.caret.as_ref()).zip(self.doc(id)) else { return };
        let (at, text) = (caret.head, caret::pasted(&doc.buffer, text));
        self.change(id, at..at, &text, super::editing::Run::Change, false, effects);
    }

    fn vim_head(&self, id: PaneId) -> usize {
        self.viewer(id).and_then(|view| view.caret.as_ref()).map_or(0, |c| c.head)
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
        let rest = &buffer.text()[from..line_end(buffer, line).max(from)];
        let head = rest.grapheme_indices(true).take(extent.chars).last().map_or(from, |(i, _)| from + i);
        vim.mode = if extent.lines { Mode::VisualLine } else { Mode::Visual };
        view.caret = Some(Caret::span(at, head.max(at), None));
    }
}
