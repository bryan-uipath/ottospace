//! Vim's `.`: the last change, and what was typed in it, done again where the caret is.

use super::{Effect, Model, PaneId};
use crate::caret::{self, By, Caret, EditKey};
use crate::viewer::MAX_BYTES;
use crate::vim_edit::{self, Command, Enter, Mode};
use crate::vim_op::line_end;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// The last change, for `.`. Never in the state.
#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    command: Command,
    /// Where what it typed starts, for its count (`3i`).
    from: usize,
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

/// How many times `command` types what is typed after it.
fn times(command: &Command) -> usize {
    match command {
        Command::Insert { count, .. } => count.unwrap_or(1).max(1) as usize,
        _ => 1,
    }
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
        let from = self.vim_from(id, &command);
        self.vim_do(id, command.clone(), effects);
        if command.takes_visual() {
            self.vim_visual_ends(id);
        }
        if !command.changes() {
            return;
        }
        let typing = self.viewer_mode(id).is_some_and(Mode::types);
        // `gi` again is `i`, where the caret is.
        let command = match command {
            Command::Insert { enter: Enter::Last, count } => Command::Insert { enter: Enter::Before, count },
            command => command,
        };
        let from = from.unwrap_or_else(|| self.vim_head(id));
        if typing || cases || self.doc(id).map(|doc| doc.buffer.top()) != was {
            self.repeat = Some(Repeat { command, from, extent, typed: Vec::new(), typing: typing.then_some(id) });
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
        let Some(mode) = self.viewer_mode(id).filter(|mode| mode.types()) else { return };
        let head = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        let on = self.doc(id).is_some_and(|doc| doc.after.is_some() && doc.after == head);
        if !on || self.repeat.as_ref().is_none_or(|repeat| repeat.typing != Some(id)) {
            let enter = if mode == Mode::Replace { Enter::Over } else { Enter::Before };
            let command = Command::Insert { enter, count: None };
            self.repeat =
                Some(Repeat { command, from: head.unwrap_or(0), extent: None, typed: Vec::new(), typing: Some(id) });
            self.change_starts(id);
        }
    }

    /// What is typed in Insert, kept for `.`.
    pub(super) fn vim_typed(&mut self, id: PaneId, typed: Typed) {
        self.vim_typing(id);
        if !self.viewer_mode(id).is_some_and(Mode::types) {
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
    pub(super) fn vim_typed_over(&mut self, id: PaneId, over: &Range<usize>, text: &str) {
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
        let mut repeat = Repeat { typing: None, ..old.clone() };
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
        let from = self.vim_from(id, &repeat.command);
        self.vim_do(id, repeat.command.clone(), effects);
        if !self.viewer_mode(id).is_some_and(Mode::types) {
            return true;
        }
        let first = from.unwrap_or_else(|| self.vim_head(id));
        let fits = self.vim_retype(id, repeat, effects) && self.vim_times(id, repeat, first, effects);
        self.vim_escape(id);
        fits
    }

    /// Where what `command` types starts, if it opens a line for it (`o`, `O`): that line's break is its.
    fn vim_from(&self, id: PaneId, command: &Command) -> Option<usize> {
        let buffer = &self.doc(id)?.buffer;
        let line = buffer.line_of(self.viewer(id)?.caret.as_ref()?.head);
        match command {
            Command::Insert { enter: Enter::Below, .. } => Some(line_end(buffer, line)),
            Command::Insert { enter: Enter::Above, .. } => Some(buffer.line_start(line)),
            _ => None,
        }
    }

    /// Esc after `3i` in viewer `id`: what was typed, twice more; not once the caret was moved.
    pub(super) fn vim_typed_times(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        let Some(repeat) = self.repeat.clone().filter(|repeat| repeat.typing == Some(id)) else { return };
        if self.doc(id).is_some_and(|doc| doc.after == Some(self.vim_head(id))) {
            self.vim_times(id, &repeat, repeat.from, effects);
            self.repeat = Some(repeat);
        }
    }

    /// What `repeat` typed, from `from` to the caret, as many times in all as its count says. False: the text
    /// is past what the viewer opens.
    fn vim_times(&mut self, id: PaneId, repeat: &Repeat, from: usize, effects: &mut Vec<Effect>) -> bool {
        let more = times(&repeat.command) - 1;
        // Where ⌫ took text before it, at once is not the same: key by key.
        if !repeat.typed.iter().any(|typed| matches!(typed, Typed::Key(EditKey::Delete { .. }))) {
            return self.vim_more(id, &repeat.command, from, effects);
        }
        let opens = matches!(repeat.command, Command::Insert { enter: Enter::Below | Enter::Above, .. });
        (0..more.min(1000)).all(|_| {
            // `O`'s next lines too are under its first.
            if opens {
                self.vim_do(id, Command::Insert { enter: Enter::Below, count: None }, effects);
            }
            self.vim_retype(id, repeat, effects)
        })
    }

    /// The text from `from` to the caret, as many times more at once as `command`'s count says. False: more
    /// than a file the viewer opens, and nothing done.
    fn vim_more(&mut self, id: PaneId, command: &Command, from: usize, effects: &mut Vec<Effect>) -> bool {
        let (more, to) = (times(command) - 1, self.vim_head(id));
        let Some(buffer) = self.doc(id).map(|doc| &doc.buffer) else { return true };
        let ending = match command {
            Command::Insert { enter: Enter::Above, .. } => caret::line_ending(buffer),
            _ => "",
        };
        let Some(came) = buffer.text().get(from..to).map(|came| format!("{ending}{came}")) else { return true };
        if came.len().saturating_mul(more) > (MAX_BYTES as usize).saturating_sub(buffer.text().len()) {
            return false;
        }
        if more > 0 && !came.is_empty() {
            self.vim_type(id, &came.repeat(more), effects);
        }
        true
    }

    /// `over`, where `text` is about to be typed in viewer `id`: in Replace, with the `takes` characters after
    /// it (`None`: as many as it types), to the line's end at most.
    pub(super) fn vim_over(
        &mut self,
        id: PaneId,
        over: Range<usize>,
        text: &str,
        takes: Option<usize>,
    ) -> Range<usize> {
        let Some((view, doc)) = self.view_doc(id) else { return over };
        let Some(vim) = view.vim.as_mut().filter(|vim| vim.mode == Mode::Replace) else { return over };
        let buffer = &doc.buffer;
        let came = text.graphemes(true).count();
        let takes = takes.unwrap_or_else(|| text.graphemes(true).filter(|c| !c.contains('\n')).count());
        let rest = &buffer.text()[over.end..line_end(buffer, buffer.line_of(over.end)).max(over.end)];
        let was: Vec<String> = rest.graphemes(true).take(takes).map(String::from).collect();
        let end = over.end + was.iter().map(String::len).sum::<usize>();
        let (at, replaced) = &mut vim.replaced;
        if *at != over.start {
            replaced.clear();
        }
        let none = came.saturating_sub(was.len());
        replaced.extend(was.into_iter().chain(std::iter::repeat_n(String::new(), none)));
        *at = over.start + text.len();
        over.start..end
    }

    /// ⌫ over `gone` in Replace: what was there put back; before what was typed, the caret alone moves.
    pub(super) fn vim_put_back(&mut self, id: PaneId, gone: Range<usize>, effects: &mut Vec<Effect>) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let Some(vim) = view.vim.as_mut() else { return };
        let (at, replaced) = &mut vim.replaced;
        if *at != gone.end {
            replaced.clear();
        }
        let typed = &doc.buffer.text()[gone.clone()];
        let back = typed.graphemes(true).count().min(replaced.len());
        let from = typed.grapheme_indices(true).rev().take(back).last().map_or(gone.end, |(i, _)| gone.start + i);
        let was = replaced.split_off(replaced.len() - back).concat();
        *at = gone.start;
        if from < gone.end {
            self.change(id, from..gone.end, &was, super::editing::Run::Change, false, effects);
        }
        self.vim_put(id, Caret::at(gone.start), effects);
        self.change_goes_on(id);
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
        let over = self.vim_over(id, at..at, &text, None);
        self.change(id, over, &text, super::editing::Run::Change, false, effects);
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
