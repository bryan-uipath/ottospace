//! Editing a file viewer's text (insert mode): typing and the input method, editing
//! keys, paste, cut, undo, ⌘S and what the disk says back. Only the user edits or saves; the
//! shell writes (`Effect::SaveFile`) and says how it went (`ViewerSaved`). A clean text follows
//! the disk; an unsaved one never reloads or overwrites: its foot asks. Design:
//! `docs/ai/editor/plan.md`.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use super::vim_repeat::Typed;
use super::{Effect, Kind, Model, PaneId};
use crate::buffer::Buffer;
use crate::caret::{self, Caret, Choice, Conflict, EditKey, Input, Saved, Stamp};
use crate::layout::Axis;
use crate::viewer::{Read, Shows, Viewer};
use crate::vim_change::Changes;
use crate::vim_edit::Mode;
use crate::vim_op::Region;

/// Why a client may not type in, save or answer for a file the user edits.
pub(crate) const USERS_ALONE: &str = "only the user edits and saves a file in a viewer";
/// Why a client may not say what a save did.
pub(crate) const SHELLS_ALONE: &str = "only Taloplex says what a save wrote";
/// Why a tab or a routine's other tab is not shown over unsaved text.
pub(crate) const KEEP_FIRST: &str = "Unsaved changes: save them (⌘S) or close their pane (⌘W) first";
/// Why a client may not close a viewer's unsaved text.
pub(crate) const CLOSES_ALONE: &str = "only the user closes a file with unsaved changes, or one a program waits for";

/// Typing this long after the last key starts another undo step.
pub(crate) const PAUSE_MS: u64 = 1000;
/// The longest an idea's typed text waits to be saved.
pub(crate) const SAVE_MS: u64 = 500;

/// What a run of edits is, for undo's steps: typing joins typing (without a pause), deleting
/// joins deleting; anything else is a step of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Run {
    #[default]
    Alone,
    Typing {
        at: u64,
    },
    Deleting,
    /// Vim's `c`: every edit until Esc, a caret move or an undo is its step's too.
    Change,
}

/// A file's text and what editing it keeps, shared by every viewer pane on the file:
/// one history, one dirty dot, one save. Each pane keeps its own caret. Never in the state.
#[derive(Clone, Debug)]
pub(crate) struct Doc {
    pub(crate) buffer: Buffer,
    pub(super) run: Run,
    /// Where the caret was after the last edit; none once a key or the pointer moved it: the
    /// next edit then starts a step.
    pub(super) after: Option<usize>,
    /// The file's stamp when its saved text was read or written: a save expects it there.
    base: Stamp,
    /// The file's latest stamp seen, read or found by a save: Keep mine expects it.
    disk: Stamp,
    /// Their text: the file's, read under unsaved changes, or a write a save displaced.
    theirs: Option<Arc<str>>,
    /// A save on its way: its id (`Model::saves`) and the revision it writes.
    pub(super) saving: Option<(u64, u64)>,
    /// Why every pane on it asks: the file and its unsaved text disagree.
    pub(super) conflict: Option<Conflict>,
    /// An idea's (`idea_open`): saved as it is typed, so nothing asks to save it.
    pub(super) idea: bool,
    /// When an idea's unsaved text is saved next.
    due: Option<u64>,
    /// The version a save could not write: not tried again until the text changes.
    pub(super) failed: Option<u64>,
    /// The undo step its text is at, and where each comment an edit changed was at the step before
    /// (its rows, `outdated`), by step and comment: undo and redo put it back there.
    pub(super) step: u64,
    pub(super) marks: BTreeMap<(u64, u32), ([u32; 2], bool)>,
}

impl Doc {
    pub(crate) fn new(text: &str, stamp: Stamp) -> Self {
        let buffer = Buffer::new(text);
        Doc {
            step: buffer.top(),
            marks: BTreeMap::new(),
            buffer,
            run: Run::Alone,
            after: None,
            base: stamp,
            disk: stamp,
            theirs: None,
            saving: None,
            conflict: None,
            idea: false,
            due: None,
            failed: None,
        }
    }

    /// Which text it has: another after each change, and after the file is read again.
    pub(super) fn revision(&self) -> super::language::Revision {
        (self.base, self.buffer.version())
    }

    /// Its text is the file's as last read or saved, with nothing asked or on its way.
    pub(super) fn settled(&self) -> bool {
        !self.unsaved() && self.saving.is_none() && self.conflict.is_none()
    }

    /// An idea's text that saves by itself, its panes closed or not.
    fn saves_itself(&self) -> bool {
        self.idea && self.conflict.is_none() && self.failed != Some(self.buffer.version())
    }

    /// Kept with no pane on it: an idea's, until it is written. Not one the user closed at the question.
    pub(super) fn owed(&self) -> bool {
        self.saves_itself() && (self.saving.is_some() || self.unsaved())
    }

    /// Closing every pane on it loses text: unsaved, or a write its save displaced, unanswered.
    pub(super) fn unsaved(&self) -> bool {
        self.buffer.dirty() || self.theirs.is_some()
    }
}

/// Lines as the viewer counts them (`Read::Shown`): a last one with no break counts, an empty
/// text has none.
pub(super) fn counted(buffer: &Buffer) -> u32 {
    let text = buffer.text();
    let lines = buffer.lines() - usize::from(text.is_empty() || text.ends_with('\n'));
    lines.min(u32::MAX as usize) as u32
}

/// `view` after its text changed: its lines counted again, its marks and picked rows within them.
fn recounted(view: &mut Viewer, buffer: &Buffer) {
    let lines = counted(buffer);
    // Its end as far again as the lines it gained or lost, until the shell tells it: a follow
    // after an undo reaches the lines it brought back.
    if let (Read::Shown { lines: was }, Some(most)) = (&view.read, view.most) {
        view.most = Some((most + lines).saturating_sub(*was));
    }
    view.read = Read::Shown { lines };
    view.marked = view.marked.and_then(|at| at.within(lines));
    if view.select.is_some_and(|[a, b]| a.max(b) >= lines) {
        view.select = None;
    }
}

impl Model {
    /// Viewer `pane`'s file's text and what editing it keeps.
    pub(super) fn doc(&self, pane: PaneId) -> Option<&Doc> {
        self.buffers.get(self.viewers.get(&pane)?.file.as_deref()?)
    }

    /// Viewer `pane` and its file's text.
    pub(super) fn view_doc(&mut self, pane: PaneId) -> Option<(&mut Viewer, &mut Doc)> {
        let view = self.viewers.get_mut(&pane)?;
        let doc = self.buffers.get_mut(view.file.as_deref()?)?;
        Some((view, doc))
    }

    /// The viewer panes on file `file` (a real path, `Viewer::file`).
    pub fn file_viewers(&self, file: &str) -> Vec<PaneId> {
        self.viewers.iter().filter(|(_, view)| view.file.as_deref() == Some(file)).map(|(id, _)| *id).collect()
    }

    /// Save `save` on its way is of the text `file`'s panes have.
    pub fn saves_as(&self, file: &str, save: u64) -> bool {
        self.buffers.get(file).and_then(|doc| doc.saving).is_some_and(|(id, _)| id == save)
    }

    /// True if viewer `pane`'s file's text has unsaved changes.
    pub fn viewer_dirty(&self, pane: PaneId) -> bool {
        self.doc(pane).is_some_and(|doc| doc.buffer.dirty())
    }

    /// The focused viewer, if its text can be edited: never a diff.
    pub fn keyboard_editor(&self) -> Option<PaneId> {
        self.keyboard_viewer().filter(|id| self.viewers.get(id).is_some_and(Viewer::types))
    }

    /// True if `key` changes the focused viewer's text or saves it, or is vim's there (`editor.vim`):
    /// the user's alone.
    pub(super) fn edit_keyed(&self, key: &str) -> bool {
        // In a diff too.
        if self.language_key(key).is_some() {
            return true;
        }
        let Some(id) = self.keyboard_editor() else { return false };
        caret::edit_key(key).is_some()
            || super::cursors::adds(key).is_some()
            || super::cursors::nexts(key)
            || self.viewers.get(&id).is_some_and(|view| Self::vim_takes(view, key))
    }

    /// True if closing viewer `pane` loses text: its file's, unsaved or a displaced write
    /// unanswered, and no other pane on it keeps it.
    pub fn viewer_unsaved(&self, pane: PaneId) -> bool {
        !self.losing(&[pane]).is_empty()
    }

    /// Closing `panes` ends what the user types in them: a file's text not saved, a comment in the
    /// editor, or a file a program waits for.
    pub(super) fn closes_typed(&self, panes: &[PaneId]) -> bool {
        let comment = matches!(&self.inline_input, Some(crate::inline_input::InlineInput::Comment { pane, .. })
            if self.edits_comment() && panes.contains(pane));
        let waits = panes.iter().any(|pane| self.program_edit(*pane).is_some());
        comment || waits || !self.losing(panes).is_empty()
    }

    /// Of `panes`, one for each file whose unsaved text closing them all loses: every pane on it
    /// is among them.
    pub(super) fn losing(&self, panes: &[PaneId]) -> Vec<PaneId> {
        let mut files: Vec<&str> = Vec::new();
        let mut lost = Vec::new();
        let closing = self.undoable_panes();
        for pane in panes {
            let Some(file) = self.viewers.get(pane).and_then(|view| view.file.as_deref()) else { continue };
            let lost_of = |doc: &Doc| doc.unsaved() && !doc.saves_itself();
            if files.contains(&file) || !self.buffers.get(file).is_some_and(lost_of) {
                continue;
            }
            files.push(file);
            // Another pane keeps it while it can hold a caret, or is its Preview, and is not in a closing workspace.
            let keeps = |id: &PaneId| {
                !panes.contains(id)
                    && !closing.contains(id)
                    && self
                        .viewers
                        .get(id)
                        .is_some_and(|v| v.caret.is_some() || v.drawn() || super::caret::takes_caret(v))
            };
            if !self.file_viewers(file).iter().any(keeps) {
                lost.push(*pane);
            }
        }
        lost
    }

    /// The panes of workspaces closing (their Undo running out): none of them keeps a file's text.
    fn undoable_panes(&self) -> Vec<PaneId> {
        let closing = |of: &super::spaces::Owner| matches!(of, super::spaces::Owner::Workbook { id } if self.workbooks.closing(*id));
        (self.tabs.iter().zip(self.tab_panes()))
            .filter(|(tab, _)| closing(&tab.space))
            .flat_map(|(_, panes)| panes)
            .collect()
    }

    /// True if viewer `pane`'s conflict has their text to take (none: the file is gone or not text).
    pub fn viewer_theirs(&self, pane: PaneId) -> bool {
        self.doc(pane).is_some_and(|doc| doc.theirs.is_some())
    }

    /// Pane `pane` holds what closing it loses: an app's unsaved window, a viewer's unsaved text.
    pub(super) fn unsaved(&self, pane: PaneId) -> bool {
        self.edited.contains(&pane) || self.viewer_unsaved(pane)
    }

    /// A viewer in tab `index` (default: the active one) whose file's unsaved text closing the
    /// tab loses.
    pub(super) fn tab_unsaved(&self, index: Option<usize>) -> Option<PaneId> {
        let panes = self.tab_panes().into_iter().nth(index.unwrap_or(self.active))?;
        self.losing(&panes).first().copied()
    }

    /// `closes_typed` of tab `index`'s panes (default: the active one's).
    pub(super) fn tab_closes_typed(&self, index: Option<usize>) -> bool {
        let panes = self.tab_panes().into_iter().nth(index.unwrap_or(self.active));
        panes.is_some_and(|panes| self.closes_typed(&panes))
    }

    /// `panes`' viewers whose unsaved text closing them loses, as rows of a close's question
    /// (`Running`).
    pub(super) fn unsaved_rows(&self, panes: &[PaneId]) -> Vec<super::Running> {
        let named = |pane: &PaneId| match self.pane(*pane).map(|p| &p.kind) {
            Some(Kind::File { path }) => Some(path.rsplit('/').next().unwrap_or(path).to_string()),
            _ => None,
        };
        let row = |pane: &PaneId| super::Running {
            pane: *pane,
            program: Some(format!("{}, unsaved changes", named(pane).unwrap_or_default())),
            background: false,
        };
        self.losing(panes).iter().map(row).collect()
    }

    /// Text into the focused editable viewer, at `at` (ms): typed, composed, or pasted.
    pub(super) fn viewer_input(&mut self, input: Input, at: u64, effects: &mut Vec<Effect>) {
        if let Some(id) = self.keyboard_editor() {
            self.cursors_input(id, input, at, effects);
        }
    }

    /// Dictated `words` at each of viewer `id`'s cursors, as ⌘V puts them there, a space before
    /// them unless one is there. In vim's Normal after the caret's character, as `a`.
    pub(super) fn viewer_dictated(&mut self, id: PaneId, words: &str, effects: &mut Vec<Effect>) {
        if words.trim().is_empty() {
            return;
        }
        let commands = self.viewer_mode(id).is_some_and(|mode| !mode.types());
        if self.viewer_mode(id) == Some(Mode::Normal) {
            let heads = self.cursor_heads(id);
            let Some((view, doc)) = self.view_doc(id) else { return };
            // All before any types: one's words then move the next. Undo goes back to where they were.
            view.cursors.before = heads;
            for caret in view.cursors.others.iter_mut().map(|cursor| &mut cursor.caret).chain(&mut view.caret) {
                *caret = Caret::at(crate::vim_edit::appends_at(&doc.buffer, caret.head));
            }
        }
        self.at_each(id, effects, |m, _, effects| {
            let Some((at, doc)) = m.viewer_selection(id).zip(m.doc(id)) else { return };
            let before = doc.buffer.text()[..at.start].chars().last();
            let text = crate::dictation::joined(before, words, "");
            m.viewer_input_one(id, Input::Paste { text }, 0, effects);
            // Onto the last character said, as Esc after `a`: the next words go on from it.
            if commands
                && let Some((view, doc)) = m.view_doc(id)
                && let Some(caret) = view.caret.as_mut()
            {
                let left = crate::vim_edit::Motion::Left;
                *caret = Caret::at(crate::vim_edit::moved(&doc.buffer, caret.head, None, left, None).0);
            }
        });
        self.editor_typed(effects);
    }

    /// `input` at viewer `id`'s main cursor.
    pub(super) fn viewer_input_one(&mut self, id: PaneId, input: Input, at: u64, effects: &mut Vec<Effect>) {
        let Some((caret, doc)) = self.viewers.get(&id).and_then(|v| v.caret.clone()).zip(self.doc(id)) else {
            return;
        };
        let len = doc.buffer.text().len();
        let typing = self.viewer_mode(id).is_none_or(crate::vim_edit::Mode::types);
        let selection = self.viewer_selection(id).unwrap_or_else(|| caret.selection());
        match input {
            // Normal and Visual modes type nothing: their letters are commands.
            Input::Type { .. } if !typing => {}
            Input::Type { text, over, mark } => {
                let over = match over {
                    Some([a, b]) => a.min(len)..b.min(len),
                    None => caret.marked.clone().unwrap_or_else(|| caret.selection()),
                };
                self.vim_typed_over(id, &over, if mark { "" } else { &text });
                // A line break typed is a step of its own, as ↵ is.
                let run = if text.contains('\n') { Run::Alone } else { Run::Typing { at } };
                let over = self.vim_composed(id, over, &text, mark, caret.marked.is_some());
                self.change(id, over, &text, run, mark, effects);
                if !mark {
                    self.completion_typed(id, &text, effects);
                    self.hint_typed(id, &text);
                }
            }
            Input::Unmark => {
                let kept = caret.marked.clone().and_then(|marked| doc.buffer.text().get(marked)).map(String::from);
                if let Some(text) = kept.clone().filter(|text| !text.is_empty()) {
                    self.vim_typed(id, Typed::Text(text));
                }
                if let Some(view) = self.viewers.get_mut(&id).and_then(|v| v.caret.as_mut()) {
                    view.marked = None;
                }
                // Kept as it is: in Replace, over what is after it.
                if let Some((marked, text)) = caret.marked.zip(kept) {
                    let over = self.vim_composed(id, marked.clone(), &text, false, true);
                    if over != marked {
                        self.change(id, over, &text, Run::Typing { at }, false, effects);
                    }
                }
            }
            Input::Paste { text } => {
                let text = caret::pasted(&doc.buffer, &text);
                self.vim_typed(id, Typed::Text(text.clone()));
                let selection =
                    if selection.is_empty() { self.vim_over(id, selection, &text, None) } else { selection };
                self.change(id, selection, &text, Run::Alone, false, effects);
            }
        }
    }

    /// What ⌫ or ⌦ takes in viewer `id`.
    fn viewer_deletes(&self, id: PaneId, back: bool, by: caret::By) -> Option<Range<usize>> {
        Some(self.viewer(id)?.caret.as_ref()?.deletion(&self.doc(id)?.buffer, back, by))
    }

    /// An editing key in viewer `id`: deletes, ↵, Tab, cut, undo, redo, ⌘S.
    pub(super) fn viewer_edit_key(&mut self, id: PaneId, key: EditKey, effects: &mut Vec<Effect>) {
        match key {
            EditKey::Undo | EditKey::Redo | EditKey::Save => return self.viewer_edit_key_one(id, key, effects),
            // Replace's ⌫ puts back, a character of its own each.
            EditKey::Delete { back, by } if !back || !self.viewer(id).is_some_and(Viewer::replaces) => {
                self.cursors_take(id, false, |m| {
                    let selection = m.viewer_selection(id).filter(|range| !range.is_empty());
                    let range = selection.or_else(|| m.viewer_deletes(id, back, by))?;
                    Some(Region { range, lines: false })
                });
            }
            _ => {}
        }
        self.at_each(id, effects, |m, _, effects| m.viewer_edit_key_one(id, key, effects));
    }

    /// `key` at viewer `id`'s main cursor.
    pub(super) fn viewer_edit_key_one(&mut self, id: PaneId, key: EditKey, effects: &mut Vec<Effect>) {
        let selection = self.viewer_selection(id).unwrap_or_default();
        match key {
            // A selection's: not what the key does again.
            // Nor one with nothing to take.
            EditKey::Delete { back, by }
                if !selection.is_empty() || self.viewer_deletes(id, back, by).is_none_or(|gone| gone.is_empty()) =>
            {
                self.vim_typing(id)
            }
            EditKey::Delete { .. } | EditKey::Newline | EditKey::Tab => self.vim_typed(id, Typed::Key(key)),
            EditKey::Cut => self.vim_typed_ends(),
            EditKey::Undo | EditKey::Redo | EditKey::Save => {}
        }
        let Some((view, doc)) = self.view_doc(id) else { return };
        let Some(caret) = view.caret.clone() else { return };
        match key {
            // Visual's selection whole (⌘⌫ there), else the key's.
            EditKey::Delete { .. } if view.vim.as_ref().is_some_and(|vim| vim.mode.visual()) => {
                self.change(id, selection, "", Run::Deleting, false, effects);
            }
            EditKey::Delete { back: true, by } if caret.selection().is_empty() && view.replaces() => {
                let gone = caret.deletion(&doc.buffer, true, by);
                self.vim_put_back(id, gone, effects);
            }
            EditKey::Delete { back, by } => {
                // With several cursors, found before any of them changed the text.
                let gone = match view.cursors.taken.take() {
                    Some(taken) => taken.map_or(caret.head..caret.head, |(span, _)| span.selection()),
                    None => caret.deletion(&doc.buffer, back, by),
                };
                self.change(id, gone, "", Run::Deleting, false, effects);
            }
            EditKey::Newline => {
                let text = caret::newline(&doc.buffer, caret.selection().start);
                let over = self.vim_over(id, caret.selection(), &text, Some(0));
                self.change(id, over, &text, Run::Alone, false, effects);
            }
            EditKey::Tab => {
                let text = caret::indent(&doc.buffer);
                let over = self.vim_over(id, caret.selection(), text, Some(usize::from(selection.is_empty())));
                self.change(id, over, text, Run::Alone, false, effects);
            }
            // The shell put the selection on the clipboard first.
            EditKey::Cut if !selection.is_empty() => {
                self.change(id, selection, "", Run::Alone, false, effects);
            }
            EditKey::Cut => {}
            // The file's history: the last step, whichever pane made it.
            EditKey::Undo | EditKey::Redo => {
                self.viewer_history(id, key == EditKey::Redo, false, effects);
            }
            EditKey::Save => self.save(id, false, effects),
        }
    }

    /// The file's last step undone in viewer `id`, or done again (`redo`): the caret at the end
    /// of what changed, or its `start` (vim's); several, where they were. False: none left.
    pub(super) fn viewer_history(&mut self, id: PaneId, redo: bool, start: bool, effects: &mut Vec<Effect>) -> bool {
        let Some((_, doc)) = self.view_doc(id) else { return false };
        let Some(back) = (if redo { doc.buffer.redo() } else { doc.buffer.undo() }) else { return false };
        (doc.run, doc.after) = (Run::Alone, None);
        // Back at the text on disk: nothing left to ask.
        if doc.conflict == Some(Conflict::Changed) && doc.theirs.as_deref() == Some(doc.buffer.text()) {
            let revision = doc.buffer.revision();
            doc.buffer.saved_as(revision);
            (doc.base, doc.theirs, doc.conflict) = (doc.disk, None, None);
        }
        let heads = doc.buffer.cursors(redo, id).to_vec();
        let at = heads.last().copied().unwrap_or(if start { back.start } else { back.end });
        let at = doc.buffer.snap(at);
        self.caret_after(id, Caret::at(at), effects);
        self.cursors_back(id, &heads);
        true
    }

    /// Replace `over` in viewer `id`'s text with `text`, one undo step of its own.
    pub(super) fn viewer_replace(&mut self, id: PaneId, over: Range<usize>, text: &str, effects: &mut Vec<Effect>) {
        self.vim_typed_ends();
        self.change(id, over, text, Run::Alone, false, effects);
    }

    /// `changes` in viewer `id`'s text, one undo step; none if it would be too large to open.
    pub(super) fn viewer_changes(&mut self, id: PaneId, changes: Changes, effects: &mut Vec<Effect>) {
        let Some((_, doc)) = self.view_doc(id) else { return };
        let (new, old) = changes.sizes();
        if changes.edits.is_empty() || doc.buffer.text().len() - old + new > crate::viewer::MAX_BYTES as usize {
            return;
        }
        doc.buffer.seal();
        doc.buffer.replace_all(changes.edits);
        doc.buffer.seal();
        (doc.run, doc.after) = (Run::Alone, None);
        self.caret_after(id, Caret::at(changes.caret), effects);
    }

    /// `over` replaced by `text` in viewer `id`, joining the open undo step if `run` goes on
    /// from it; the caret after it (`mark`: what landed is the input method's, marked).
    pub(super) fn change(
        &mut self,
        id: PaneId,
        over: Range<usize>,
        text: &str,
        run: Run,
        mark: bool,
        effects: &mut Vec<Effect>,
    ) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let head = view.caret.as_ref().map(|c| c.head);
        let joins = doc.after == head
            && match (doc.run, run) {
                (Run::Typing { at: was }, Run::Typing { at }) => at.saturating_sub(was) < PAUSE_MS,
                (Run::Deleting, Run::Deleting) | (Run::Change, _) => true,
                _ => false,
            };
        if !joins {
            doc.buffer.seal();
        }
        let run = if joins && doc.run == Run::Change { Run::Change } else { run };
        let landed = doc.buffer.replace(over, text);
        if run == Run::Alone {
            doc.buffer.seal();
        }
        let mut now = Caret::at(landed.end);
        now.marked = Some(landed).filter(|landed| mark && !landed.is_empty());
        (doc.run, doc.after) = (run, Some(now.head));
        self.caret_after(id, now, effects);
    }

    /// Insert began in viewer `id` with nothing changed: what is typed until Esc is one step.
    pub(super) fn change_starts(&mut self, id: PaneId) {
        if let Some((_, doc)) = self.view_doc(id) {
            doc.buffer.seal();
        }
        self.change_goes_on(id);
    }

    /// The last undo step is what was typed up to viewer `id`'s caret.
    pub(super) fn typed_here(&self, id: PaneId) -> bool {
        let head = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        self.doc(id).is_some_and(|doc| doc.after.is_some() && doc.after == head)
    }

    /// The step open in viewer `id` goes on from where its caret is now.
    pub(super) fn change_goes_on(&mut self, id: PaneId) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        (doc.run, doc.after) = (Run::Change, view.caret.as_ref().map(|c| c.head));
    }

    /// Viewer `id`'s caret is `now` after its file's text changed: its view on it. Every pane on
    /// the file has its lines counted again; the others' carets shift with the change.
    fn caret_after(&mut self, id: PaneId, now: Caret, effects: &mut Vec<Effect>) {
        let Some(file) = self.viewers.get(&id).and_then(|view| view.file.clone()) else { return };
        self.text_moved(&file, Some((id, now)), effects);
    }

    /// `edits` made in `file` beside what is typed there, as an import is: each caret stays on its text, and the rows
    /// on show where they are. `with`: pane `by`'s caret before the last undo step and where that leaves it, to be one
    /// with it.
    pub(super) fn text_added(
        &mut self,
        file: &str,
        edits: Vec<(Range<usize>, String)>,
        by: PaneId,
        with: Option<(usize, usize)>,
        effects: &mut Vec<Effect>,
    ) {
        // The pane being typed in.
        let typing = self.file_viewers(file).into_iter().find(|id| self.typed_here(*id));
        let head = |m: &Self, id| m.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        let vim = self.viewer(by).is_some_and(|view| view.vim.is_some());
        let was = head(self, by);
        let Some(doc) = self.buffers.get_mut(file) else { return };
        // Vim's Insert is one step until Esc.
        let goes_on = doc.run == Run::Change && typing.is_some();
        let last = doc.buffer.top();
        let breaks = |text: &str| text.matches('\n').count();
        let lines = |(range, text): &(Range<usize>, String)| {
            let (line, gone) = (doc.buffer.line_of(range.start), &doc.buffer.text()[range.clone()]);
            // Put in right before a line, it is above it.
            let above = range.is_empty() && doc.buffer.line_start(line) == range.start;
            (line, above, breaks(text) as i64 - breaks(gone) as i64)
        };
        let lines: Vec<_> = edits.iter().map(lines).collect();
        let end = with.map(|(_, end)| {
            edits
                .iter()
                .filter(|(range, _)| range.end <= end)
                .fold(end, |end, (range, text)| end + text.len() - range.len())
        });
        if !goes_on {
            doc.buffer.seal();
            doc.run = Run::Alone;
        }
        doc.buffer.replace_all(edits);
        if !goes_on {
            doc.buffer.seal();
        }
        for (id, view) in self.viewers.iter_mut().filter(|(_, view)| view.file.as_deref() == Some(file)) {
            let top = view.insets.row(view.top) as usize;
            let above = lines.iter().filter(|(line, above, _)| *line < top || *line == top && *above && top > 0);
            let more = above.map(|(.., more)| more).sum::<i64>();
            if more != 0 {
                view.top = u32::try_from(i64::from(view.top) + more).unwrap_or(0);
                effects.push(Effect::ViewerScroll { pane: *id, top: view.top });
            }
        }
        self.text_moved(file, None, effects);
        let (after, now) = (typing.and_then(|id| head(self, id)), head(self, by));
        let Some(doc) = self.buffers.get_mut(file) else { return };
        doc.after = after;
        // Undone or done again, the caret is where it was typed, not at the import. A step of vim's Insert began
        // elsewhere: undone, it is where that is.
        let before = with.map_or(was, |(head, _)| Some(head)).filter(|_| !goes_on && !(vim && with.is_some()));
        let heads = [before, end.or(now)].map(|head| head.into_iter().collect());
        doc.buffer.join(if with.is_some() && !goes_on { last.saturating_sub(1) } else { last }, by, heads);
    }

    /// `file`'s text changed: that viewer's caret is `now`; with none, what came beside each caret is before it.
    fn text_moved(&mut self, file: &str, now: Option<(PaneId, Caret)>, effects: &mut Vec<Effect>) {
        let clear = now.as_ref().map(|(id, _)| self.viewer_clear(*id)).unwrap_or_default();
        let Some(doc) = self.buffers.get_mut(file) else { return };
        let (splices, steps) = (doc.buffer.take_splices(), [doc.step, doc.buffer.top()]);
        self.comments_moved(file, &splices);
        self.additions_moved(file, &splices);
        self.stops_moved(file, &splices, now.is_none());
        self.problems_moved(file, &splices);
        let Some(doc) = self.buffers.get(file) else { return };
        let buffer = &doc.buffer;
        for (pane, view) in self.viewers.iter_mut().filter(|(_, view)| view.file.as_deref() == Some(file)) {
            recounted(view, buffer);
            if !splices.is_empty() {
                view.wraps.edited();
            }
            if let Some(vim) = view.vim.as_mut() {
                vim.lines_moved(&splices, steps);
            }
            view.dirty = buffer.dirty();
            view.cursors.shifted(&splices, buffer);
            let Some((id, now)) = now.as_ref().filter(|(id, _)| pane == id) else {
                // What was being typed there is not what comes next to it now.
                if let Some(repeat) = self.repeat.as_mut().filter(|_| now.is_some()) {
                    repeat.elsewhere(*pane);
                }
                let shift = crate::caret::shift_past(&splices, buffer, now.is_none());
                view.caret = view.caret.as_ref().map(|c| c.shifted_by(&shift));
                continue;
            };
            (view.caret, view.pending) = (Some(now.clone()), Default::default());
            // The next `x` is the text's, though the caret is still on a thread's byte.
            view.thread = None;
            // An edit ends Visual mode (a cut, a paste over its selection).
            if let Some(vim) = view.vim.as_mut().filter(|vim| vim.mode.visual()) {
                vim.mode = crate::vim_edit::Mode::Normal;
            }
            if let Some(top) = view.follow_caret(buffer, clear) {
                effects.push(Effect::ViewerScroll { pane: *id, top });
            }
        }
    }

    /// ⌘S, or Keep mine (`anyway`): the text to the shell to write, expecting the file as last
    /// read or saved (Keep mine: as last seen). Not while a conflict asks, a save is on its way,
    /// or nothing changed.
    pub(super) fn save(&mut self, id: PaneId, anyway: bool, effects: &mut Vec<Effect>) {
        // Written to the file's real path, never a link the pane was opened by (it may be gone).
        let file = self.viewers.get(&id).and_then(|view| view.file.clone());
        file.into_iter().for_each(|file| self.save_text(file, anyway, effects));
    }

    pub(super) fn save_text(&mut self, file: String, anyway: bool, effects: &mut Vec<Effect>) {
        let save = self.saves + 1;
        let Some(doc) = self.buffers.get_mut(&file) else { return };
        if doc.saving.is_some() || (!anyway && (doc.conflict.is_some() || !doc.buffer.dirty())) {
            return;
        }
        let revision = doc.buffer.revision();
        doc.saving = Some((save, revision));
        let expect = if anyway { doc.disk } else { doc.base };
        let text = Arc::from(doc.buffer.text());
        self.saves = save;
        let in_place = self.program_holds(&file);
        let renames = self.language.writes.contains(&save);
        effects.push(Effect::SaveFile { file, text, save, expect, in_place, renames });
    }

    /// What the shell's write `save` of file `file` did.
    pub(super) fn viewer_saved(&mut self, file: &str, save: u64, saved: Saved, effects: &mut Vec<Effect>) {
        let renamed = self.rename_written(file, save, &saved, effects);
        let Some(doc) = self.buffers.get_mut(file) else { return };
        let Some((_, revision)) = doc.saving.filter(|(id, _)| *id == save) else { return };
        doc.saving = None;
        match saved {
            Saved::Written { stamp } => {
                doc.buffer.saved_as(revision);
                (doc.base, doc.disk) = (stamp, stamp);
                if self.projects.is_idea(file) {
                    let title = crate::projects::idea_title(doc.buffer.text());
                    self.projects.idea_saved(file, title, self.now);
                }
            }
            Saved::Changed { stamp } => {
                doc.disk = stamp;
                doc.conflict = Some(Conflict::Changed);
            }
            Saved::Displaced { theirs, stamp } => {
                doc.buffer.saved_as(revision);
                (doc.base, doc.disk, doc.theirs) = (stamp, stamp, Some(theirs));
                doc.conflict = Some(Conflict::Displaced);
            }
            Saved::Failed { why } => {
                doc.failed = Some(doc.buffer.version());
                if !renamed {
                    effects.push(Effect::Notice { text: format!("Not saved: {why}") })
                }
            }
        }
        // Closed meanwhile, and not written as it was: its page is back, to ask.
        if doc.idea && !doc.saves_itself() && self.file_viewers(file).is_empty() {
            self.idea_view(file.to_string(), Axis::Right, true, effects);
        }
    }

    /// ⌘I: a page on the empty file `path`, typed into before the shell has read it; in a new workspace of uid
    /// `workspace` if given.
    pub(super) fn idea_open(
        &mut self,
        path: String,
        stamp: Stamp,
        axis: Axis,
        workspace: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        // A path the viewer refuses makes no workspace: `open_file` says why.
        if let Some(uid) = workspace.filter(|_| crate::viewer::sound(&path))
            && !self.workbook_make(uid, effects)
        {
            return;
        }
        self.projects.ideas_dir = path.rsplit_once('/').map(|(dir, _)| dir.to_string());
        self.text_open(path, "", stamp, axis, true, effects);
    }

    /// A page `axis` of the focused pane on the file `path` just made with `text`: the caret after it.
    pub(crate) fn text_open(
        &mut self,
        path: String,
        text: &str,
        stamp: Stamp,
        axis: Axis,
        idea: bool,
        effects: &mut Vec<Effect>,
    ) {
        // Never over words still held for a file of that name that went.
        self.buffers.entry(path.clone()).or_insert_with(|| Doc { idea, ..Doc::new(text, stamp) });
        let Some(id) = self.idea_view(path, axis, false, effects) else { return };
        let Some(view) = self.viewers.get_mut(&id) else { return };
        // The page's own text: open already, it may be on the file `path` links to (seed 51391).
        let doc = view.file.as_ref().and_then(|file| self.buffers.get(file));
        view.caret = Some(Caret::at(doc.map_or(0, |doc| doc.buffer.text().len())));
        if self.vim {
            view.vim.get_or_insert_default().mode = Mode::Insert;
        }
    }

    /// An idea's page, its text to type in, not drawn: the one open in this tab, else a new one, on the
    /// words held for it if any. `behind`: the keyboard stays where it is.
    pub(super) fn idea_view(
        &mut self,
        path: String,
        axis: Axis,
        behind: bool,
        effects: &mut Vec<Effect>,
    ) -> Option<PaneId> {
        let open = |m: &Model| m.focused.and_then(|from| m.viewer_of(&path, from));
        let id = match open(self) {
            Some(id) => {
                self.focus(id, effects);
                id
            }
            None => {
                self.open_file(path.clone(), axis, None, behind, None, false, effects);
                open(self)?
            }
        };
        // Drawn markdown until now: read again, as text.
        if self.viewers.get(&id).is_some_and(Viewer::drawn) {
            self.viewer_turn(id, Shows::Code, effects);
        }
        let Some(view) = self.viewers.get_mut(&id).filter(|view| view.caret.is_none()) else { return Some(id) };
        if let Some(doc) = self.buffers.get(&path) {
            view.read = Read::Shown { lines: counted(&doc.buffer) };
            (view.file, view.caret) = (Some(path), Some(Caret::default()));
        }
        Some(id)
    }

    /// An idea's file is at `to` now, `text` in it: the text held for `from`, its history and its panes follow,
    /// and it still saves itself.
    pub(super) fn page_moved(&mut self, from: &str, to: &str, text: &str, stamp: Stamp, effects: &mut Vec<Effect>) {
        // Written by another since it was read: theirs, or for unsaved words a save that finds it changed and asks.
        let held = self.buffers.remove(from).filter(|doc| doc.buffer.dirty() || doc.buffer.text() == text);
        let mut doc = held.unwrap_or_else(|| Doc::new(text, stamp));
        doc.idea = true;
        if !doc.buffer.dirty() {
            (doc.base, doc.disk) = (stamp, stamp);
        }
        self.diff_comments.iter_mut().filter(|c| c.path == from).for_each(|c| {
            (c.path, c.shown) = (to.to_string(), to.to_string());
        });
        for view in self.viewers.values_mut() {
            // One on a file `to` was before shows this one.
            if view.file.as_deref().is_some_and(|file| file == from || file == to) {
                view.file = Some(to.to_string());
                view.caret = view.caret.as_ref().map(|c| c.within(&doc.buffer));
                recounted(view, &doc.buffer);
                // `text` may be shorter than what was on show: no further than its end.
                view.top = view.top.min(view.most.unwrap_or(view.top));
            }
        }
        self.buffers.insert(to.to_string(), doc);
        for pane in &mut self.panes {
            if let Kind::File { path } = &mut pane.kind
                && path == from
            {
                *path = to.to_string();
                effects.push(Effect::ViewFile { pane: pane.id });
            }
        }
    }

    /// The page `file`'s first line made a heading, if it is none: one undo step, saved now.
    pub(super) fn page_titled(&mut self, file: &str, effects: &mut Vec<Effect>) {
        let Some(doc) = self.buffers.get_mut(file) else { return };
        let Some(at) = crate::projects::untitled_at(doc.buffer.text()) else { return };
        doc.buffer.seal();
        doc.buffer.replace(at..at, "# ");
        (doc.run, doc.after) = (Run::Alone, None);
        doc.buffer.seal();
        let shift = |byte: usize| if byte >= at { byte + 2 } else { byte };
        let mut panes = self.file_viewers(file).into_iter();
        let moved = panes.find_map(|id| Some((id, self.viewers.get(&id)?.caret.as_ref()?.shifted_by(&shift))));
        if let Some((id, now)) = moved {
            self.caret_after(id, now, effects);
        }
        self.save_text(file.to_string(), false, effects);
    }

    /// Every idea's text due now (`Action::IdeasSave`): `settle_ideas` saves it.
    pub(super) fn ideas_now(&mut self) {
        self.buffers.values_mut().filter(|doc| doc.idea).for_each(|doc| doc.due = Some(0));
    }

    /// After every step: each idea's unsaved text saved within `SAVE_MS` of its first change since the
    /// last save, or at once with no pane on it. One left with no words is no idea: its file goes.
    pub(super) fn settle_ideas(&mut self, effects: &mut Vec<Effect>) {
        let (now, mut saves) = (self.now, Vec::new());
        for (file, doc) in &mut self.buffers {
            doc.idea |= self.projects.is_idea(file);
            if !doc.idea {
                continue;
            }
            let gone = !self.viewers.values().any(|view| view.file.as_deref() == Some(file));
            // Not a project's note it became (`page_moved`).
            if gone && doc.settled() && doc.buffer.text().trim().is_empty() && self.projects.is_idea(file) {
                effects.push(Effect::IdeaDrop { file: file.clone() });
            }
            if !(doc.buffer.dirty() && doc.saving.is_none() && doc.saves_itself()) {
                doc.due = None;
                continue;
            }
            if gone || *doc.due.get_or_insert(now.saturating_add(SAVE_MS)) <= now {
                // Asked now: due no more, or the next step, even a refused one, would change it.
                doc.due = None;
                saves.push(file.clone());
            }
        }
        saves.into_iter().for_each(|file| self.save_text(file, false, effects));
    }

    /// When the next idea is saved (`settle_ideas`).
    pub(super) fn ideas_due(&self) -> Option<u64> {
        self.buffers.values().filter_map(|doc| doc.due).min()
    }

    /// The user's answer to viewer `pane`'s conflict: write theirs over (Keep mine), take their
    /// text as one undoable change (Take theirs), or the file's diff beside it (Show diff).
    pub(super) fn viewer_conflict(&mut self, pane: PaneId, choice: Choice, effects: &mut Vec<Effect>) {
        let Some(conflict) = self.doc(pane).and_then(|doc| doc.conflict) else { return };
        match choice {
            Choice::Mine => {
                if let Some((_, doc)) = self.view_doc(pane) {
                    (doc.conflict, doc.theirs) = (None, None);
                }
                // Displaced: ours is on disk already.
                if conflict == Conflict::Changed {
                    self.save(pane, true, effects);
                }
            }
            Choice::Theirs => {
                let Some((view, doc)) = self.view_doc(pane) else { return };
                let Some(theirs) = doc.theirs.take() else { return };
                doc.buffer.seal();
                // Only what differs: comments and marks elsewhere stay on their lines.
                let (range, now) = doc.buffer.turned_into(&theirs);
                doc.buffer.replace(range, now);
                // The disk has theirs: clean, and undo brings ours back, unsaved.
                if conflict == Conflict::Changed {
                    let revision = doc.buffer.revision();
                    doc.buffer.saved_as(revision);
                    doc.base = doc.disk;
                }
                doc.buffer.seal();
                (doc.run, doc.after, doc.conflict) = (Run::Alone, None, None);
                let head = view.caret.as_ref().map_or(0, |c| c.head);
                let now = Caret::at(doc.buffer.snap(head));
                self.caret_after(pane, now, effects);
            }
            Choice::Diff => {
                let Some(Kind::File { path }) = self.pane(pane).map(|p| p.kind.clone()) else { return };
                self.open_diff(path, Some(pane), None, effects);
            }
        }
    }

    /// The shell read viewer `pane`'s file, real path `file`, as `text`, its stamp `stamp`. New:
    /// its text, the caret kept within. Another pane's already, the disk as it last saw it: shared
    /// as it is. The same as ours: clean. Changed under a clean text: read again, every pane's
    /// caret kept. Changed under unsaved changes (or a save on its way): kept, and the foot asks.
    pub(super) fn viewer_text(&mut self, pane: PaneId, path: &str, file: &str, text: &str, stamp: Stamp) {
        let shows = self.pane(pane).is_some_and(|open| open.kind == Kind::File { path: path.to_string() });
        if shows && self.viewers.get(&pane).is_some_and(|view| view.diff) {
            return self.diff_text(pane, text);
        }
        // Its real path moved (a link changed) under unsaved text only it holds: kept.
        let moved = self.viewers.get(&pane).and_then(|view| view.file.as_deref()).is_some_and(|was| was != file);
        if moved && self.viewer_unsaved(pane) {
            // Its rows are its text's, not the new file's (`ViewerRead` counted those).
            if let Some((view, doc)) = self.view_doc(pane) {
                recounted(view, &doc.buffer);
                view.top = view.most.map_or(view.top, |most| view.top.min(most));
            }
            return;
        }
        // A Preview's too, of the text it keeps: a change on disk is asked about there as well.
        let takes = |view: &&mut Viewer| super::caret::takes_caret(view) || (view.drawn() && view.file.is_some());
        let Some(view) = self.viewers.get_mut(&pane).filter(|view| shows && takes(view)) else { return };
        let joins = view.file.as_deref() != Some(file);
        view.file = Some(file.to_string());
        let (doc, fresh) = match self.buffers.remove(file) {
            None => (Doc::new(text, stamp), true),
            Some(mut doc) if doc.buffer.text() == text => {
                doc.disk = stamp;
                if doc.saving.is_none() {
                    let revision = doc.buffer.revision();
                    doc.buffer.saved_as(revision);
                    doc.base = stamp;
                    if doc.conflict == Some(Conflict::Changed) {
                        (doc.conflict, doc.theirs) = (None, None);
                    }
                }
                (doc, false)
            }
            // The disk as last seen (another pane's read of it, or one joining): nothing new. A
            // save that found it changed waits for this read for their text.
            Some(doc)
                if stamp.is_some()
                    && doc.disk == stamp
                    && (joins || !(doc.conflict.is_some() && doc.theirs.is_none())) =>
            {
                (doc, false)
            }
            Some(doc) if !doc.buffer.dirty() && doc.saving.is_none() && doc.conflict.is_none() => {
                (Doc::new(text, stamp), true)
            }
            Some(mut doc) => {
                (doc.disk, doc.theirs, doc.conflict) = (stamp, Some(Arc::from(text)), Some(Conflict::Changed));
                (doc, false)
            }
        };
        for view in self.viewers.values_mut().filter(|view| view.file.as_deref() == Some(file)) {
            if fresh {
                view.caret = view.caret.as_ref().map(|c| c.within(&doc.buffer));
            }
            recounted(view, &doc.buffer);
            // Fewer rows: not left past them (seed 3483). An edit's view follows its caret instead, and says so.
            view.top = view.most.map_or(view.top, |most| view.top.min(most));
            view.dirty = doc.buffer.dirty();
        }
        // The pane that read it: a caret, kept within.
        if let Some(view) = self.viewers.get_mut(&pane).filter(|view| !view.drawn()) {
            view.caret = Some(view.caret.as_ref().map_or_else(Caret::default, |c| c.within(&doc.buffer)));
        }
        self.buffers.insert(file.to_string(), doc);
        if fresh {
            self.stops_reread(file);
            self.language.problems.reread(file);
        }
    }

    /// Each file with unsaved text, for the shell to keep in case this run ends without a quit: its
    /// path, its text, the stamp its changes were made on, and a number that moves with the text.
    pub fn unsaved_texts(&self) -> impl Iterator<Item = (&str, &str, Stamp, u64)> {
        // A message's is no file: it is never written.
        let dirty = self.buffers.iter().filter(|(file, doc)| doc.buffer.dirty() && *file != super::editor::DRAFT_FILE);
        dirty.map(|(file, doc)| (file.as_str(), doc.buffer.text(), doc.base, doc.buffer.version()))
    }

    /// The files whose text could take back what a run before left unsaved, with it: open, and as
    /// they are on disk.
    pub fn settled_texts(&self) -> impl Iterator<Item = (&str, &str)> {
        let settled = self.buffers.iter().filter(|(file, doc)| {
            doc.settled() && *file != super::editor::DRAFT_FILE && !self.file_viewers(file).is_empty()
        });
        settled.map(|(file, doc)| (file.as_str(), doc.buffer.text()))
    }

    /// The files whose unsaved text the quit question up says it loses: a yes lets them go.
    pub fn quit_loses(&self) -> Vec<String> {
        let rows = self.confirm.iter().filter(|confirm| confirm.quits()).flat_map(|confirm| &confirm.unsent);
        rows.filter_map(|row| self.viewer(row.pane?)?.file.clone()).collect()
    }

    /// File `file`'s unsaved text from a run that ended without a quit, over its text just read:
    /// one step, so undo is back at the file. The file changed since: the foot asks.
    pub(super) fn viewer_recovered(&mut self, file: &str, text: &str, stamp: Stamp, effects: &mut Vec<Effect>) {
        let Some(id) = self.file_viewers(file).first().copied() else { return };
        let Some((_, doc)) = self.view_doc(id) else { return };
        let was = doc.buffer.text();
        if !doc.settled() || was == text {
            return;
        }
        // What differs alone, so a comment elsewhere keeps its lines.
        let (over, new) = doc.buffer.turned_into(text);
        if stamp != doc.base {
            // Its changes were made on `stamp` still: so kept, another crash asks again.
            (doc.base, doc.theirs, doc.conflict) = (stamp, Some(Arc::from(was)), Some(Conflict::Changed));
        }
        doc.buffer.seal();
        let landed = doc.buffer.replace(over, new);
        doc.buffer.seal();
        (doc.run, doc.after) = (Run::Alone, None);
        let line = doc.buffer.line_of(landed.start) as u32;
        self.caret_after(id, Caret::at(landed.start), effects);
        // Not laid out yet: placed there as a file opened at a line is.
        if let Some(view) = self.viewers.get_mut(&id).filter(|view| view.page == 0) {
            view.top = view.insets.shown(line).saturating_sub(crate::viewer::CONTEXT);
            effects.retain(|effect| !matches!(effect, Effect::ViewerScroll { pane, .. } if *pane == id));
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        effects.push(Effect::Told { text: format!("Unsaved changes to {name} are back") });
    }

    /// The file under viewer `pane`'s unsaved changes is gone or no longer text: they are kept,
    /// with its read as it was, and the foot asks. True: so kept.
    pub(super) fn viewer_lost(&mut self, pane: PaneId, read: &Read) -> bool {
        let Some((_, doc)) = self.view_doc(pane) else { return false };
        if matches!(read, Read::Shown { .. }) || !doc.buffer.dirty() {
            return false;
        }
        // Gone: Keep mine makes it again. Else its stamp is learnt from Keep mine's first try.
        if *read == Read::Missing {
            doc.disk = None;
        }
        (doc.theirs, doc.conflict) = (None, Some(Conflict::Changed));
        true
    }

    /// The gutter's + on viewer `pane`'s `line`: a comment on the
    /// caret's selected lines, if `line` is one of them, else on that line; one there goes in focus.
    pub(super) fn viewer_comment(&mut self, pane: PaneId, line: u32, effects: &mut Vec<Effect>) {
        // A message in the editor is no file's: nothing to comment on.
        if self.pane(pane).is_none() {
            return;
        }
        let selection = self.viewer_selection(pane);
        let Some((view, doc)) = self.view_doc(pane) else { return };
        let Some(caret) = view.caret.as_ref().filter(|_| view.selectable() && line < view.rows()) else { return };
        // Visual's selection, both ends' characters in it.
        let shown = selection.map(|sel| crate::caret::Caret::span(sel.start, sel.end, None));
        let [first, last] = shown.as_ref().unwrap_or(caret).lines(&doc.buffer);
        let picked = if (first..=last).contains(&line) { [first, last.min(view.rows() - 1)] } else { [line, line] };
        // A diff's from its anchor to its caret, which stays there.
        let up = view.diff && caret.head < caret.anchor;
        view.select = Some(if up { [picked[1], picked[0]] } else { picked });
        // Vim's Visual ends as a command takes its lines, the caret where it was; a diff's is the rows picked
        // (`settle_diff_carets`), and ends as the comment is kept.
        if let Some(vim) = view.vim.as_mut().filter(|vim| vim.mode.visual() && !view.diff) {
            vim.mode = crate::vim_edit::Mode::Normal;
            view.caret = Some(Caret::at(caret.head));
        }
        // On a comment: it goes in focus, where `r` answers it; there already, it is written again.
        if let Some(on) = self.selected_comment(pane).map(|c| c.id)
            && self.focused_thread(pane).map(|c| c.id) != Some(on)
        {
            return self.thread_kept(pane, on);
        }
        effects.extend(self.comment_open(pane, true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;
    use crate::model::{Action, Origin};

    const PATH: &str = "/w/app/src/main.rs";
    const STAMP: Stamp = Some([1, 2, 3]);

    fn opened(text: &str) -> (Model, PaneId) {
        let mut m = Model::default();
        let open = Action::OpenFile {
            path: PATH.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(open);
        let id = m.focused.unwrap_or_default();
        let read = Read::Shown { lines: text.lines().count() as u32 };
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read }.sent_by(Origin::System));
        read_text(&mut m, id, text, STAMP);
        (m, id)
    }

    fn read_text(m: &mut Model, id: PaneId, text: &str, stamp: Stamp) -> Vec<Effect> {
        let read = Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text: Arc::from(text), stamp };
        m.update(read.sent_by(Origin::System))
    }

    fn text(m: &Model, id: PaneId) -> String {
        m.viewer_buffer(id).map(|b| b.text().to_string()).unwrap_or_default()
    }

    fn typed(m: &mut Model, words: &str, at: u64) -> Vec<Effect> {
        let input = Input::Type { text: words.into(), over: None, mark: false };
        m.update(Action::ViewerInput { input, at })
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    #[test]
    fn a_page_moved_with_a_shorter_text_scrolls_no_further_than_its_end() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(&long);
        m.update(Action::ViewerScrolled { pane: id, top: 90, most: 90, page: 10 }.sent_by(Origin::System));
        let file = m.viewers[&id].file.clone().unwrap();
        m.page_moved(&file, "/p/README.md", "one\ntwo\n", None, &mut Vec::new());
        assert_eq!((m.viewers[&id].top, m.viewers[&id].most), (0, Some(0)));
    }

    /// Undo takes back lines the view was scrolled to: the shell is told where the caret is, as its own
    /// end may be further than the lines say (they wrap).
    #[test]
    fn an_undo_far_down_scrolls_the_view_to_its_caret() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(&long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 62, page: 40 }.sent_by(Origin::System));
        keys(&mut m, &["cmd-down"]);
        m.update(Action::ViewerInput { input: Input::Paste { text: "x\n".repeat(200) }, at: 1 });
        m.update(Action::ViewerScrolled { pane: id, top: 262, most: 262, page: 40 }.sent_by(Origin::System));
        let told = keys(&mut m, &["cmd-z"]);
        assert!(told.iter().any(|e| matches!(e, Effect::ViewerScroll { pane, .. } if *pane == id)), "{told:?}");
    }

    fn save(m: &mut Model) -> Option<(u64, Stamp)> {
        keys(m, &["cmd-s"]).into_iter().find_map(|e| match e {
            Effect::SaveFile { save, expect, .. } => Some((save, expect)),
            _ => None,
        })
    }

    fn saved(m: &mut Model, id: PaneId, revision: u64, saved: Saved) -> Vec<Effect> {
        m.update(
            Action::ViewerSaved { file: m.viewers[&id].file.clone().unwrap_or_default(), save: revision, saved }
                .sent_by(Origin::System),
        )
    }

    #[test]
    fn typing_runs_are_one_undo_step_and_a_pause_or_a_move_starts_another() {
        let (mut m, id) = opened("fn main() {}\n");
        keys(&mut m, &["cmd-right"]);
        for (n, c) in " // hi".chars().enumerate() {
            typed(&mut m, &c.to_string(), 100 + n as u64 * 50);
        }
        assert_eq!(text(&m, id), "fn main() {} // hi\n");
        // A pause, then more: its own step.
        typed(&mut m, "!", 5000);
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "fn main() {} // hi\n");
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "fn main() {}\n");
        assert_eq!(m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head), Some(12));
        keys(&mut m, &["cmd-shift-z"]);
        assert_eq!(text(&m, id), "fn main() {} // hi\n");
        // A move between two keys splits them.
        typed(&mut m, "a", 6000);
        keys(&mut m, &["left", "right"]);
        typed(&mut m, "b", 6010);
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "fn main() {} // hia\n");
        // Deletes run together, apart from typing.
        keys(&mut m, &["backspace", "backspace", "alt-backspace"]);
        assert_eq!(text(&m, id), "fn main() {} // \n");
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "fn main() {} // hia\n");
    }

    #[test]
    fn keys_delete_by_character_word_and_line_and_enter_keeps_the_ending_and_indent() {
        let (mut m, id) = opened("a\r\n    let x = 1;\r\n");
        keys(&mut m, &["down", "cmd-right"]);
        keys(&mut m, &["enter"]);
        assert_eq!(text(&m, id), "a\r\n    let x = 1;\r\n    \r\n", "CRLF and the indent");
        keys(&mut m, &["cmd-backspace"]);
        assert_eq!(text(&m, id), "a\r\n    let x = 1;\r\n\r\n", "⌘⌫: to the line's start");
        keys(&mut m, &["backspace"]);
        assert_eq!(text(&m, id), "a\r\n    let x = 1;\r\n", "over `\\r\\n` at once");
        keys(&mut m, &["alt-backspace"]);
        assert_eq!(text(&m, id), "a\r\n    let x = \r\n", "⌥⌫: the word and what follows it");
        keys(&mut m, &["cmd-z", "ctrl-w"]);
        assert_eq!(text(&m, id), "a\r\n    let x = \r\n", "⌃W: as ⌥⌫");
        // ⌦ a space, ⌥⌦ to `let`'s end; Tab indents as the file does (its least indent, 1: two spaces).
        keys(&mut m, &["cmd-left", "delete", "alt-delete", "tab"]);
        assert_eq!(text(&m, id), "a\r\n   x = \r\n");
    }

    #[test]
    fn paste_takes_the_files_line_endings_and_cut_takes_the_selection() {
        let (mut m, id) = opened("one\r\ntwo\r\n");
        keys(&mut m, &["down", "shift-cmd-right"]);
        keys(&mut m, &["cmd-x"]);
        assert_eq!(text(&m, id), "one\r\n\r\n");
        let paste = Input::Paste { text: "a\nb".into() };
        m.update(Action::ViewerInput { input: paste, at: 0 });
        assert_eq!(text(&m, id), "one\r\na\r\nb\r\n");
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "one\r\n\r\n", "a paste is its own step");
    }

    #[test]
    fn the_input_method_marks_its_text_until_it_commits() {
        let (mut m, id) = opened("x\n");
        let mark = |text: &str| Input::Type { text: text.into(), over: None, mark: true };
        m.update(Action::ViewerInput { input: mark("n"), at: 0 });
        m.update(Action::ViewerInput { input: mark("に"), at: 10 });
        let marked = m.viewer(id).and_then(|v| v.caret.as_ref()).and_then(|c| c.marked.clone());
        assert_eq!((text(&m, id), marked), ("にx\n".into(), Some(0..3)));
        typed(&mut m, "日", 20);
        let marked = m.viewer(id).and_then(|v| v.caret.as_ref()).and_then(|c| c.marked.clone());
        assert_eq!((text(&m, id), marked), ("日x\n".into(), None));
        keys(&mut m, &["cmd-z"]);
        assert_eq!(text(&m, id), "x\n", "the composition and its word, one step");
    }

    #[test]
    fn save_writes_and_cleans_only_once_the_shell_says_it_wrote() {
        let (mut m, id) = opened("a\n");
        assert_eq!(save(&mut m), None, "clean: nothing to write");
        typed(&mut m, "b", 0);
        assert!(m.viewer(id).is_some_and(|v| v.dirty));
        let (revision, expect) = save(&mut m).expect("a write");
        assert_eq!(expect, STAMP);
        assert!(save(&mut m).is_none(), "one save at a time");
        // Typed during the write: still dirty after it.
        typed(&mut m, "c", 10);
        saved(&mut m, id, revision, Saved::Written { stamp: Some([9, 9, 9]) });
        assert!(m.viewer(id).is_some_and(|v| v.dirty));
        keys(&mut m, &["cmd-z"]);
        assert!(m.viewer(id).is_some_and(|v| !v.dirty), "undone to what was written");
        // A failure says why and keeps the changes.
        keys(&mut m, &["cmd-shift-z"]);
        let (revision, expect) = save(&mut m).expect("a write");
        assert_eq!(expect, Some([9, 9, 9]), "expects what it wrote");
        let said = saved(&mut m, id, revision, Saved::Failed { why: "disk full".into() });
        assert_eq!(said, vec![Effect::Notice { text: "Not saved: disk full".into() }]);
        assert!(m.viewer(id).is_some_and(|v| v.dirty));
        // A socket client neither types nor saves.
        let typed = Action::ViewerInput { input: Input::Paste { text: "x".into() }, at: 0 };
        assert_eq!(m.refusal(&typed, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.refusal(&Action::ViewerKey { key: "cmd-s".into() }, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.refusal(&Action::ViewerKey { key: "cmd-down".into() }, Origin::Socket), None);
        let saved = Action::ViewerSaved { file: PATH.into(), save: revision, saved: Saved::Written { stamp: None } };
        assert_eq!(m.refusal(&saved, Origin::Socket), Some(SHELLS_ALONE));
    }

    #[test]
    fn a_clean_text_follows_the_disk_and_a_dirty_one_asks() {
        let (mut m, id) = opened("one\ntwo\n");
        keys(&mut m, &["down", "right"]);
        read_text(&mut m, id, "one\ntwo\nthree\n", Some([2, 0, 0]));
        assert_eq!((text(&m, id), m.viewer(id).and_then(|v| v.conflict)), ("one\ntwo\nthree\n".into(), None));
        assert_eq!(m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head), Some(5), "the caret kept");
        assert_eq!(m.viewer(id).map(|v| v.read.clone()), Some(Read::Shown { lines: 3 }));
        // Dirty: kept, and asked; ⌘S writes nothing meanwhile.
        typed(&mut m, "X", 0);
        read_text(&mut m, id, "agent's\n", Some([3, 0, 0]));
        assert_eq!(text(&m, id), "one\ntXwo\nthree\n");
        assert_eq!(m.viewer(id).and_then(|v| v.conflict), Some(Conflict::Changed));
        assert_eq!(save(&mut m), None);
        // Take theirs: one undoable step, clean; undo brings ours back, unsaved.
        m.update(Action::ViewerConflict { pane: id, choice: Choice::Theirs });
        assert_eq!((text(&m, id), m.viewer(id).map(|v| v.dirty)), ("agent's\n".into(), Some(false)));
        keys(&mut m, &["cmd-z"]);
        assert_eq!((text(&m, id), m.viewer(id).map(|v| v.dirty)), ("one\ntXwo\nthree\n".into(), Some(true)));
        // Keep mine: written over theirs, expecting theirs on disk.
        read_text(&mut m, id, "again\n", Some([4, 0, 0]));
        let effects = m.update(Action::ViewerConflict { pane: id, choice: Choice::Mine });
        let expect = effects.iter().find_map(|e| match e {
            Effect::SaveFile { expect, .. } => Some(*expect),
            _ => None,
        });
        assert_eq!((expect, m.viewer(id).and_then(|v| v.conflict)), (Some(Some([4, 0, 0])), None));
        // Read back what we have, while it is written: kept dirty until the write says so.
        read_text(&mut m, id, "one\ntXwo\nthree\n", Some([5, 0, 0]));
        assert!(m.viewer(id).is_some_and(|v| v.dirty && v.conflict.is_none()));
        // Gone under unsaved changes: kept, asked.
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Missing }.sent_by(Origin::System));
        assert_eq!((text(&m, id), m.viewer(id).and_then(|v| v.conflict)), ("ba\n".into(), Some(Conflict::Changed)));
        // Nothing of theirs to take; Keep mine makes it again (expects none there).
        assert!(!m.viewer_theirs(id));
        let effects = m.update(Action::ViewerConflict { pane: id, choice: Choice::Mine });
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveFile { expect: None, .. })), "{effects:?}");
        // No longer text: Keep mine learns its stamp from a first try, then writes over it.
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Binary }.sent_by(Origin::System));
        let effects = m.update(Action::ViewerConflict { pane: id, choice: Choice::Mine });
        let revision = effects.iter().find_map(|e| match e {
            Effect::SaveFile { save, .. } => Some(*save),
            _ => None,
        });
        saved(&mut m, id, revision.unwrap_or_default(), Saved::Changed { stamp: Some([9, 0, 0]) });
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Binary }.sent_by(Origin::System));
        let effects = m.update(Action::ViewerConflict { pane: id, choice: Choice::Mine });
        let expect = Some([9, 0, 0]);
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveFile { expect: e, .. } if *e == expect)), "{effects:?}");
    }

    #[test]
    fn unsaved_text_of_a_run_that_crashed_is_back_as_one_change_and_asks_if_the_file_moved_on() {
        let back = |m: &mut Model, id: PaneId, text: &str, stamp| {
            let file = m.viewers[&id].file.clone().unwrap_or_default();
            m.update(Action::ViewerRecovered { file, text: text.into(), stamp }.sent_by(Origin::System))
        };
        let (mut m, id) = opened("one\ntwo\nthree\n");
        assert_eq!(m.unsaved_texts().count(), 0);
        typed(&mut m, "x", 0);
        let (_, kept, stamp, _) = m.unsaved_texts().next().unwrap();
        let kept = kept.to_string();
        // Another run: the same file read, then what was kept.
        let (mut m, id2) = opened("one\ntwo\nthree\n");
        assert_eq!(id, id2);
        let effects = back(&mut m, id, &kept, stamp);
        assert!(effects.contains(&Effect::Told { text: "Unsaved changes to main.rs are back".into() }));
        assert_eq!((text(&m, id), m.viewer_dirty(id), m.viewers[&id].conflict), (kept, true, None));
        keys(&mut m, &["cmd-z"]);
        assert_eq!((text(&m, id).as_str(), m.viewer_dirty(id)), ("one\ntwo\nthree\n", false));
        // Before the pane is laid out: the change a few lines down, as a file opened at a line.
        let (mut m, id) = opened(&"x\n".repeat(90));
        m.viewers.get_mut(&id).unwrap().page = 0;
        let effects = back(&mut m, id, &format!("{}y{}", "x\n".repeat(50), "\nx".repeat(40)), None);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::ViewerScroll { .. })), "{effects:?}");
        assert_eq!((head(&m, id), m.viewers[&id].top), (Some(100), 50 - crate::viewer::CONTEXT));
        // The file changed since: ours, and theirs to take. Any texts, whatever they share.
        for ours in ["one\nTWO\nthree\n", "", "one\n", "one\ntwo\ntwo\nthree\n", "\u{301}one\r\ntwo", "e\u{301}"] {
            let (mut m, id) = opened("one\ntwo\nthree\n");
            back(&mut m, id, ours, Some([7, 7, 7]));
            assert_eq!((text(&m, id).as_str(), m.viewers[&id].conflict), (ours, Some(Conflict::Changed)));
            assert_eq!(m.unsaved_texts().next().map(|(_, _, stamp, _)| stamp), Some(Some([7, 7, 7])));
            m.update(Action::ViewerConflict { pane: id, choice: Choice::Theirs });
            assert_eq!((text(&m, id).as_str(), m.viewer_dirty(id)), ("one\ntwo\nthree\n", false));
            // Undo is theirs too: nothing asks.
            let (mut m, id) = opened("one\ntwo\nthree\n");
            back(&mut m, id, ours, Some([7, 7, 7]));
            keys(&mut m, &["cmd-z"]);
            assert_eq!((m.viewer_unsaved(id), m.viewers[&id].conflict, m.settled_texts().count()), (false, None, 1));
        }
        // A yes to the quit question lets go of the files it names, one back since too.
        let (mut m, id) = opened("one\n");
        assert_eq!(m.quit_loses(), Vec::<String>::new());
        m.update(Action::QuitAsked {
            running: vec![crate::model::Running { pane: id, program: None, background: true }],
        });
        assert_eq!((m.confirm.is_some(), m.quit_loses()), (true, vec![]));
        back(&mut m, id, "two\n", None);
        assert_eq!(m.quit_loses(), [PATH]);
        m.update(Action::QuitCancel);
        assert_eq!(m.quit_loses(), Vec::<String>::new());
        // Typed in already, or the same as the file: left as it is.
        let (mut m, id) = opened("one\n");
        assert_eq!(back(&mut m, id, "one\n", None), []);
        typed(&mut m, "y", 0);
        let was = text(&m, id);
        assert_eq!((back(&mut m, id, "two\n", None), text(&m, id)), (vec![], was));
    }

    #[test]
    fn a_save_that_finds_the_file_changed_or_displaces_a_write_asks() {
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        let (revision, _) = save(&mut m).expect("a write");
        saved(&mut m, id, revision, Saved::Changed { stamp: Some([7, 0, 0]) });
        assert_eq!(m.viewer(id).map(|v| (v.dirty, v.conflict)), Some((true, Some(Conflict::Changed))));
        // Theirs read: Show diff opens the file's diff beside it.
        read_text(&mut m, id, "theirs\n", Some([7, 0, 0]));
        let effects = m.update(Action::ViewerConflict { pane: id, choice: Choice::Diff });
        assert!(m.viewers.values().any(|v| v.diff), "{effects:?}");
        // Displaced: ours on disk, clean; Take theirs puts theirs back as an unsaved change.
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        let (revision, _) = save(&mut m).expect("a write");
        saved(&mut m, id, revision, Saved::Displaced { theirs: Arc::from("lost\n"), stamp: Some([8, 0, 0]) });
        assert_eq!(m.viewer(id).map(|v| (v.dirty, v.conflict)), Some((false, Some(Conflict::Displaced))));
        // Unanswered, theirs is only here: closing asks.
        m.update(Action::Close { pane: Some(id) });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.edited), Some(id));
        m.update(Action::QuitCancel);
        m.update(Action::ViewerConflict { pane: id, choice: Choice::Theirs });
        assert_eq!((text(&m, id), m.viewer(id).map(|v| (v.dirty, v.conflict))), ("lost\n".into(), Some((true, None))));
    }

    #[test]
    fn unsaved_text_outlives_a_tab_close_and_a_clients_close() {
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        // A second tab, then the user's close of the first: kept, focused, said.
        m.update(Action::NewTab);
        let effects = m.update(Action::CloseTab { index: Some(0) });
        assert!(effects.contains(&Effect::Notice { text: KEEP_FIRST.into() }), "{effects:?}");
        assert_eq!((m.focused, text(&m, id)), (Some(id), "ba\n".to_string()));
        // A client's close of it, or of its tab: refused.
        let close = Action::Close { pane: Some(id) };
        assert_eq!(m.refusal(&close, Origin::Socket), Some(CLOSES_ALONE));
        assert_eq!(m.refusal(&Action::CloseTab { index: None }, Origin::Socket), Some(CLOSES_ALONE));
    }

    #[test]
    fn closing_or_quitting_over_unsaved_text_asks() {
        let (mut m, id) = opened("a\n");
        typed(&mut m, "b", 0);
        m.update(Action::Close { pane: Some(id) });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.edited), Some(id));
        m.update(Action::QuitCancel);
        let quit = m.update(Action::QuitAsked { running: Vec::new() });
        assert!(quit.is_empty(), "asked first");
        let rows = m.confirm.as_ref().map(|c| c.unsent.iter().map(|u| u.line()).collect::<Vec<_>>());
        assert_eq!(rows, Some(vec!["Unsaved changes · main.rs".to_string()]));
        m.update(Action::QuitCancel);
        // A reused viewer with unsaved text is not reused: the next file opens beside it.
        let open = Action::OpenFile {
            path: "/w/b.rs".into(),
            axis: Axis::Right,
            beside: Some(id),
            reuse: true,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(open);
        assert!(m.pane(id).is_some_and(|p| p.kind == Kind::File { path: PATH.into() }));
    }

    #[test]
    fn the_gutter_plus_comments_on_the_selected_lines_or_its_own() {
        let (mut m, id) = opened("a\nb\nc\n");
        keys(&mut m, &["shift-down", "shift-down"]);
        m.update(Action::ViewerComment { pane: id, line: 1 });
        assert_eq!(m.viewer(id).and_then(|v| v.select), Some([0, 1]), "line 2's start ends it: lines 1 and 2");
        assert!(matches!(m.inline_input, Some(crate::inline_input::InlineInput::Comment { .. })));
        let (mut m, id) = opened("a\nb\nc\n");
        m.update(Action::ViewerComment { pane: id, line: 2 });
        assert_eq!(m.viewer(id).and_then(|v| v.select), Some([2, 2]));
        // Letters type; they are no comment keys.
        keys(&mut m, &["escape"]);
        assert!(!m.viewer_takes("V") && !m.viewer_takes("j") && m.viewer_takes("ctrl-d"));
    }

    /// A second pane on `path` (real path `file`) beside `from`, read at `stamp` as `text`.
    fn beside(m: &mut Model, from: PaneId, path: &str, file: &str, text: &str, stamp: Stamp) -> PaneId {
        let open = Action::OpenFile {
            path: path.into(),
            axis: Axis::Right,
            beside: Some(from),
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(open);
        let id = m.focused.unwrap_or_default();
        let read = Read::Shown { lines: text.lines().count() as u32 };
        m.update(Action::ViewerRead { pane: id, path: path.into(), read }.sent_by(Origin::System));
        let text = Arc::from(text);
        let read = Action::ViewerText { pane: id, path: path.into(), file: file.into(), text, stamp };
        m.update(read.sent_by(Origin::System));
        id
    }

    fn head(m: &Model, id: PaneId) -> Option<usize> {
        m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head)
    }

    #[test]
    fn panes_on_one_file_share_its_text_and_history_each_its_own_caret() {
        let (mut m, a) = opened("one\ntwo\n");
        let b = beside(&mut m, a, PATH, PATH, "one\ntwo\n", STAMP);
        assert_ne!(a, b);
        // B's caret on `two`; A types at the top: B's text follows, its caret shifts with it.
        keys(&mut m, &["down", "right"]);
        m.update(Action::Focus { pane: a });
        typed(&mut m, "zero\n", 0);
        assert_eq!((text(&m, a), text(&m, b)), ("zero\none\ntwo\n".to_string(), "zero\none\ntwo\n".to_string()));
        assert_eq!((head(&m, a), head(&m, b)), (Some(5), Some(10)));
        assert!(m.viewer(b).is_some_and(|v| v.dirty && v.read == Read::Shown { lines: 3 }));
        // Undo is the file's: B takes back A's step, and A's caret goes with it.
        m.update(Action::Focus { pane: b });
        keys(&mut m, &["cmd-z"]);
        assert_eq!(
            (text(&m, a), head(&m, a), m.viewer(a).map(|v| v.dirty)),
            ("one\ntwo\n".into(), Some(0), Some(false))
        );
        // B deletes a selection over A's caret: A's lands within what is left.
        keys(&mut m, &["cmd-shift-z", "cmd-up", "shift-down", "shift-down"]);
        m.update(Action::Focus { pane: a });
        keys(&mut m, &["down", "right", "right"]);
        m.update(Action::Focus { pane: b });
        keys(&mut m, &["backspace"]);
        assert_eq!((text(&m, a), head(&m, a), head(&m, b)), ("two\n".into(), Some(0), Some(0)));
        // One save, from either; written, both clean.
        let effects = keys(&mut m, &["cmd-s"]);
        let Some(Effect::SaveFile { file, save: revision, .. }) =
            effects.into_iter().find(|e| matches!(e, Effect::SaveFile { .. }))
        else {
            panic!("no save")
        };
        assert_eq!(file, PATH);
        m.update(Action::Focus { pane: a });
        assert_eq!(save(&mut m), None, "one save at a time, the file's");
        saved(&mut m, b, revision, Saved::Written { stamp: Some([5, 0, 0]) });
        assert!([a, b].iter().all(|id| m.viewer(*id).is_some_and(|v| !v.dirty)));
    }

    #[test]
    fn a_link_and_its_target_are_one_text_and_a_conflict_asks_on_both() {
        let (mut m, a) = opened("x\n");
        // The shell found `link.rs`'s real path: `main.rs`, the first pane's.
        let b = beside(&mut m, a, "/w/app/link.rs", PATH, "x\n", STAMP);
        typed(&mut m, "y", 0);
        assert_eq!(text(&m, a), "yx\n");
        read_text(&mut m, a, "agent's\n", Some([7, 0, 0]));
        let asks = |m: &Model, id| m.viewer(id).and_then(|v| v.conflict);
        assert_eq!((asks(&m, a), asks(&m, b)), (Some(Conflict::Changed), Some(Conflict::Changed)));
        m.update(Action::ViewerConflict { pane: b, choice: Choice::Theirs });
        assert_eq!((text(&m, a), asks(&m, a), asks(&m, b)), ("agent's\n".into(), None, None));
        // A pane joining with the disk as last seen shares the unsaved text, no conflict.
        keys(&mut m, &["cmd-up"]);
        typed(&mut m, "!", 0);
        let c = beside(&mut m, b, PATH, PATH, "agent's\n", Some([7, 0, 0]));
        assert_eq!((asks(&m, c), text(&m, c)), (None, "!agent's\n".into()), "joined, not read over");
        assert!(m.viewer(c).is_some_and(|v| v.dirty));
    }

    #[test]
    fn closing_one_of_two_panes_on_unsaved_text_asks_nothing_and_the_last_asks() {
        let (mut m, a) = opened("a\n");
        let b = beside(&mut m, a, PATH, PATH, "a\n", STAMP);
        typed(&mut m, "b", 0);
        // Quitting loses it once: one row for the file.
        m.update(Action::QuitAsked { running: Vec::new() });
        let rows = m.confirm.as_ref().map(|c| c.unsent.len());
        assert_eq!(rows, Some(1));
        m.update(Action::QuitCancel);
        // A client may close one: the other keeps it.
        assert_eq!(m.refusal(&Action::Close { pane: Some(a) }, Origin::Socket), None);
        m.update(Action::Close { pane: Some(a) });
        assert!(m.confirm.is_none() && m.pane(a).is_none(), "closed without a question");
        assert_eq!((text(&m, b), m.viewer(b).map(|v| v.dirty)), ("ba\n".into(), Some(true)));
        m.update(Action::Close { pane: Some(b) });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.edited), Some(b), "the last asks");
    }

    #[test]
    fn a_second_panes_read_of_a_reload_already_taken_asks_nothing_and_a_late_save_answer_is_dropped() {
        let (mut m, a) = opened("a\n");
        let b = beside(&mut m, a, PATH, PATH, "a\n", STAMP);
        // Changed on disk: A's read takes it, the user types, then B's read of the same comes.
        read_text(&mut m, a, "b\n", Some([2, 0, 0]));
        typed(&mut m, "x", 0);
        read_text(&mut m, b, "b\n", Some([2, 0, 0]));
        assert_eq!((m.viewer(b).and_then(|v| v.conflict), text(&m, b)), (None, "xb\n".into()));
        // An answer to a save not on its way changes nothing.
        let (first, _) = save(&mut m).expect("a write");
        saved(&mut m, b, first, Saved::Written { stamp: Some([3, 0, 0]) });
        typed(&mut m, "y", 10);
        let (second, _) = save(&mut m).expect("a second write");
        assert_ne!(first, second);
        saved(&mut m, b, first, Saved::Written { stamp: Some([3, 0, 0]) });
        assert!(m.viewer(b).is_some_and(|v| v.dirty), "cleaned by an older save");
    }

    #[test]
    fn a_comment_goes_with_its_lines_and_comes_back_with_undo() {
        let (mut m, a) = opened("one\ntwo\nthree\nfour\n");
        let edit = |m: &mut Model, over, text: &str| m.viewer_replace(a, over, text, &mut Vec::new());
        m.update(Action::ViewerComment { pane: a, line: 2 });
        let quote = |rows, quote: &[&str]| Action::DiffCommentQuote {
            pane: a,
            rows,
            quote: quote.iter().map(|row| row.to_string()).collect(),
            lines: Some(rows.map(|row| row + 1)),
            on: None,
        };
        m.update(quote([2, 2], &["three"]).sent_by(Origin::System));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        let on = |m: &Model| {
            let c = &m.diff_comments[0];
            (c.rows, c.lines, c.quote.join("|"), c.outdated)
        };
        assert_eq!(on(&m), ([2, 2], Some([3, 3]), "three".into(), false));
        edit(&mut m, 0..0, "zero\n");
        assert_eq!(on(&m), ([3, 3], Some([4, 4]), "three".into(), false));
        // Changed, it is quoted as it is now.
        edit(&mut m, 13..18, "THREE");
        assert_eq!(on(&m), ([3, 3], Some([4, 4]), "THREE".into(), false));
        // Taken out: outdated where it was, said with its words; undone, it is back.
        edit(&mut m, 13..19, "");
        assert_eq!(on(&m), ([3, 3], Some([4, 4]), "THREE".into(), true));
        keys(&mut m, &["cmd-z"]);
        assert_eq!(on(&m), ([3, 3], Some([4, 4]), "THREE".into(), false));
        keys(&mut m, &["cmd-z", "cmd-z"]);
        assert_eq!(on(&m), ([2, 2], Some([3, 3]), "three".into(), false));
        // Taken out with the line above, or by its text and then its break: undone, it is back.
        edit(&mut m, 4..14, "");
        assert_eq!(on(&m), ([1, 1], Some([2, 2]), "three".into(), true));
        keys(&mut m, &["cmd-z"]);
        assert_eq!(on(&m), ([2, 2], Some([3, 3]), "three".into(), false));
        keys(&mut m, &["cmd-shift-z"]);
        assert!(on(&m).3, "redone, gone again");
        keys(&mut m, &["cmd-z"]);
        edit(&mut m, 8..13, "");
        edit(&mut m, 7..8, "");
        assert!(on(&m).3);
        keys(&mut m, &["cmd-z", "cmd-z"]);
        assert_eq!(on(&m), ([2, 2], Some([3, 3]), "three".into(), false));
        // The last lines gone, it is on the last there is, where it still shows.
        edit(&mut m, 8..19, "");
        assert_eq!((on(&m).0, on(&m).3, m.drawn_comments(a).len()), ([1, 1], true, 1));
        keys(&mut m, &["cmd-z"]);
        // The whole text another's (Take theirs): on its line there, never on all of it.
        edit(&mut m, 0..19, "zero\none\ntwo\nthree\n");
        assert_eq!(on(&m), ([3, 3], Some([4, 4]), "three".into(), false));
        keys(&mut m, &["cmd-z"]);
        edit(&mut m, 0..19, "other\n");
        assert_eq!(on(&m), ([0, 0], Some([1, 1]), "three".into(), true));
        keys(&mut m, &["cmd-z"]);
        assert_eq!(on(&m), ([2, 2], Some([3, 3]), "three".into(), false));
        // Changed on disk, its text read after its rows: looked for once that is in.
        let effects = read_text(&mut m, a, "new\none\ntwo\nthree\nfour\n", Some([2, 0, 0]));
        assert_eq!(effects.last(), Some(&Effect::CommentsAnchor { pane: a }));
    }

    #[test]
    fn a_pane_that_no_longer_shows_the_text_keeps_nothing_on_its_close() {
        let (mut m, a) = opened("a\n");
        let b = beside(&mut m, a, "/w/app/link.rs", PATH, "a\n", STAMP);
        typed(&mut m, "b", 0);
        let (save, _) = save(&mut m).expect("a write");
        saved(&mut m, b, save, Saved::Displaced { theirs: Arc::from("theirs\n"), stamp: Some([4, 0, 0]) });
        // The link is gone: B shows that, and no longer holds the text.
        let gone = Action::ViewerRead { pane: b, path: "/w/app/link.rs".into(), read: Read::Missing };
        m.update(gone.sent_by(Origin::System));
        assert!(m.viewer(b).is_some_and(|v| v.caret.is_none()));
        m.update(Action::Close { pane: Some(a) });
        assert_eq!(m.confirm.as_ref().and_then(|c| c.edited), Some(a), "theirs would go unasked");
    }

    #[test]
    fn a_workspace_closing_keeps_no_text_for_the_next_close() {
        use crate::model::spaces::Owner;
        let mut m = Model::default();
        let open = |m: &mut Model, uid: &str| {
            m.update(Action::WorkbookNew { uid: uid.into() });
            m.update(Action::OpenFile {
                path: PATH.into(),
                axis: Axis::Right,
                beside: None,
                reuse: false,
                at: None,
                owner: None,
                tab: false,
            });
            let id = m.focused.unwrap_or_default();
            let read = Read::Shown { lines: 1 };
            m.update(Action::ViewerRead { pane: id, path: PATH.into(), read }.sent_by(Origin::System));
            read_text(m, id, "a\n", STAMP);
        };
        open(&mut m, "9f3a61c2d4e5b708");
        open(&mut m, "1b7c0e9a55d2f346");
        typed(&mut m, "b", 0);
        // The second closed: the first keeps its text, so nothing asks.
        m.update(Action::SpaceHideAsked { index: None, running: Vec::new() });
        assert!(m.confirm.is_none(), "asked while another pane holds it");
        // The first closed while the second's Undo runs: the text would go with both.
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 1 } });
        m.update(Action::SpaceHideAsked { index: None, running: Vec::new() });
        assert!(m.confirm.as_ref().is_some_and(|c| c.close == Some(1)), "{:?}", m.confirm);
    }

    const IDEA: &str = "/n/raw/ideas/2026-12-24-1432.md";
    const MADE: Stamp = Some([1, 0, 7]);

    fn idea(m: &mut Model) -> PaneId {
        m.update(Action::Tick { now: 1_000 }.sent_by(Origin::System));
        m.update(Action::IdeaOpen { path: IDEA.into(), stamp: MADE, axis: Axis::Right, workspace: None });
        m.focused.unwrap()
    }

    fn tick(m: &mut Model, now: u64) -> Option<(u64, Stamp, String)> {
        written(m.update(Action::Tick { now }.sent_by(Origin::System)))
    }

    fn written(effects: Vec<Effect>) -> Option<(u64, Stamp, String)> {
        effects.into_iter().find_map(|effect| match effect {
            Effect::SaveFile { save, expect, text, .. } => Some((save, expect, text.to_string())),
            _ => None,
        })
    }

    fn wrote(m: &mut Model, save: u64, stamp: Stamp) -> Vec<Effect> {
        let saved = Action::ViewerSaved { file: IDEA.into(), save, saved: Saved::Written { stamp } };
        m.update(saved.sent_by(Origin::System))
    }

    #[test]
    fn an_idea_takes_words_at_once_and_saves_itself() {
        let mut m = Model::default();
        m.vim = true;
        let id = idea(&mut m);
        assert_eq!(
            (m.keyboard_editor(), m.viewer_mode(id)),
            (Some(id), Some(Mode::Insert)),
            "typed into before its read"
        );
        typed(&mut m, "A quieter city", 1_000);
        // The shell's read of the empty file, late, changes nothing.
        read_as(&mut m, id, "", MADE);
        assert_eq!((text(&m, id), m.viewer_unsaved(id)), ("A quieter city".into(), false), "nothing asks to save it");
        assert_eq!((m.next_due(), tick(&mut m, 1_400)), (Some(1_500), None));
        assert_eq!((m.due(1_499), m.due(1_500)), (false, true), "an app at rest wakes to save it");
        let (save, expect, words) = tick(&mut m, 1_500).expect("saved");
        assert_eq!((expect, words.as_str()), (MADE, "A quieter city"));
        // Typed on while it is written: saved after it, over what it wrote.
        typed(&mut m, "!", 1_600);
        assert_eq!(tick(&mut m, 9_000), None, "one save at a time");
        wrote(&mut m, save, Some([2, 14, 8]));
        assert_eq!(m.projects.ideas[0].title, "A quieter city!");
        let (save, expect, _) = tick(&mut m, 10_000).expect("saved again");
        assert_eq!(expect, Some([2, 14, 8]));
        wrote(&mut m, save, Some([3, 15, 9]));
        assert!(!m.viewer_dirty(id) && m.next_due().is_none());
    }

    #[test]
    fn an_idea_closed_at_once_is_still_written_and_an_empty_one_goes() {
        let mut m = Model::default();
        let id = idea(&mut m);
        typed(&mut m, "Late", 1_000);
        let (save, ..) = written(m.update(Action::Close { pane: Some(id) })).expect("saved as it closes");
        assert!(m.confirm.is_none() && m.pane(id).is_none());
        wrote(&mut m, save, Some([2, 4, 8]));
        assert!(m.buffers.is_empty() && m.projects.ideas.len() == 1);
        // With no words: its file goes, and it is not listed.
        let mut m = Model::default();
        let id = idea(&mut m);
        let effects = m.update(Action::Close { pane: Some(id) });
        assert!(effects.contains(&Effect::IdeaDrop { file: IDEA.into() }), "{effects:?}");
        assert!(m.buffers.is_empty() && m.projects.ideas.is_empty());
    }

    #[test]
    fn an_idea_that_cannot_be_saved_says_so_once_and_then_asks() {
        let mut m = Model::default();
        let id = idea(&mut m);
        typed(&mut m, "Words", 1_000);
        let (save, ..) = tick(&mut m, 2_000).expect("saved");
        let failed = Saved::Failed { why: "disk full".into() };
        let effects = m.update(Action::ViewerSaved { file: IDEA.into(), save, saved: failed }.sent_by(Origin::System));
        assert!(effects.iter().any(|e| matches!(e, Effect::Notice { .. })), "{effects:?}");
        assert_eq!(tick(&mut m, 9_000), None, "not tried each tick");
        assert!(m.viewer_unsaved(id), "closing it would lose the words: it asks");
        typed(&mut m, "!", 9_000);
        assert!(!m.viewer_unsaved(id) && tick(&mut m, 9_500).is_some(), "tried again once it changes");
    }

    #[test]
    fn a_listed_idea_opens_as_text_once_a_tab_and_only_by_the_user() {
        let mut m = Model::default();
        let page = crate::projects::Project {
            path: IDEA.into(),
            title: "City".into(),
            note: Some(IDEA.into()),
            modified: 1,
            front: Default::default(),
        };
        let ideas = Some(("/n/raw/ideas".to_string(), vec![page]));
        let set = Action::SetProjects { unread: false, on: true, listed: vec![], areas: vec![], ideas };
        m.update(set.sent_by(Origin::System));
        let open = Action::ProjectOpen { path: IDEA.into(), axis: Axis::Right };
        m.update(open.clone());
        let id = m.focused.unwrap();
        assert_eq!(m.viewers[&id].shows, Shows::Code);
        read_as(&mut m, id, "City", MADE);
        m.update(open);
        assert_eq!((m.focused, m.panes.iter().filter(|p| matches!(p.kind, Kind::File { .. })).count()), (Some(id), 1));
        typed(&mut m, "Big ", 1_000);
        assert!(!m.viewer_unsaved(id) && tick(&mut m, 9_000).is_some(), "it saves itself too");
        let count = m.panes.len();
        m.update(
            Action::IdeaOpen { path: "/n/raw/ideas/b.md".into(), stamp: MADE, axis: Axis::Right, workspace: None }
                .sent_by(Origin::Socket),
        );
        assert_eq!(m.panes.len(), count);
    }

    /// ⌘⇧I: below. ⌘⌃I: alone in a new workspace, typed into there; the one it came from is as it was.
    #[test]
    fn an_idea_opens_below_or_in_a_workspace_of_its_own() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let open = |file: &str, axis, workspace| Action::IdeaOpen { path: file.into(), stamp: MADE, axis, workspace };
        m.update(open("/n/raw/ideas/a.md", Axis::Down, None));
        assert!(matches!(&m.layout, Some(crate::Node::Split { axis: Axis::Down, .. })), "{:?}", m.layout);
        let (from, layout) = (m.space().clone(), m.layout.clone());
        m.update(open(IDEA, Axis::Right, Some("9f3a61c2d4e5b708".into())));
        assert_eq!(m.layout.as_ref().map(crate::Node::leaves), Some(vec![m.focused.unwrap()]));
        assert!(*m.space() != from && m.keyboard_editor() == m.focused);
        m.update(Action::SpaceOpen { space: from });
        assert_eq!(m.layout, layout);
        // A workspace there already, or a path no viewer takes: nothing moves.
        for (file, uid) in [("/n/raw/ideas/c.md", "9f3a61c2d4e5b708"), ("/n\n/c.md", "1b7c0e9a55d2f346")] {
            m.update(open(file, Axis::Right, Some(uid.into())));
            assert_eq!((&m.layout, m.spaces().len()), (&layout, 3), "{file:?}");
        }
    }

    /// xreview: with the keys on the rail, or in ⌘N's box, the page opened (or not) and the letters went elsewhere.
    #[test]
    fn an_ideas_page_takes_the_keyboard_from_the_rail_and_the_new_task_box() {
        let open = || Action::IdeaOpen {
            path: IDEA.into(),
            stamp: MADE,
            axis: Axis::Right,
            workspace: Some("9f3a61c2d4e5b708".into()),
        };
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        m.rail_focus = Some(crate::model::zones::RailFocus::Left(crate::Section::Tasks));
        m.update(open());
        assert!(m.keyboard_editor().is_some() && m.rail_focus.is_none());
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        m.update(Action::OpenCompose { text: "half".into() });
        m.update(open());
        assert_eq!((m.keyboard_editor(), m.compose.is_none()), (m.focused, true));
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(m.compose_line().map(String::as_str), Some("half"), "its line is kept");
    }

    /// xreview: a page closed before its save went wrong comes back to ask, the keyboard left alone.
    #[test]
    fn an_idea_closed_and_not_written_is_back_to_ask() {
        let theirs: Arc<str> = "Theirs".into();
        for bad in [
            Saved::Failed { why: "disk full".into() },
            Saved::Changed { stamp: Some([5, 6, 7]) },
            Saved::Displaced { theirs, stamp: Some([5, 6, 7]) },
        ] {
            let mut m = Model::default();
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            let shell = m.focused;
            let id = idea(&mut m);
            typed(&mut m, "Mine", 1_000);
            let (save, ..) = written(m.update(Action::Close { pane: Some(id) })).expect("saved");
            assert_eq!(m.focused, shell);
            m.update(Action::ViewerSaved { file: IDEA.into(), save, saved: bad.clone() }.sent_by(Origin::System));
            let back = m.file_viewers(IDEA)[0];
            assert_eq!((text(&m, back), m.viewer_unsaved(back), m.focused), ("Mine".into(), true, shell), "{bad:?}");
            if matches!(bad, Saved::Changed { .. }) {
                read_as(&mut m, back, "Theirs", Some([5, 6, 7]));
                assert!(m.viewer_theirs(back), "both texts to choose from");
            }
            // Closed at the question: gone, not back with the idea later.
            m.update(Action::Close { pane: Some(back) });
            m.update(Action::QuitConfirm);
            assert!(m.pane(back).is_none() && m.buffers.is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn an_idea_is_known_by_its_folder_and_saved_before_a_quit() {
        let mut m = Model::default();
        m.update(
            Action::SetProjects {
                unread: false,
                on: true,
                listed: vec![],
                areas: vec![],
                ideas: Some(("/n/raw/ideas".into(), vec![])),
            }
            .sent_by(Origin::System),
        );
        // An empty one, not listed, back after a restart.
        m.update(Action::OpenFile {
            path: IDEA.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: crate::viewer::Lines::new(1, 1),
            owner: None,
            tab: false,
        });
        let id = m.focused.unwrap();
        read_as(&mut m, id, "", MADE);
        typed(&mut m, "Words", 1_000);
        assert!(!m.viewer_unsaved(id));
        assert!(written(m.update(Action::IdeasSave.sent_by(Origin::System))).is_some(), "at once");
        // Its Preview on show, a click on its row still opens it to type in.
        let mut m = Model::default();
        m.projects.ideas_dir = Some("/n/raw/ideas".into());
        m.projects.idea_saved(IDEA, Some("City".into()), 1);
        m.update(Action::OpenFile {
            path: IDEA.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        });
        m.update(Action::ViewerEdit { pane: None });
        assert_eq!(m.viewers[&m.focused.unwrap()].shows, Shows::Markdown);
        let effects = m.update(Action::ProjectOpen { path: IDEA.into(), axis: Axis::Right });
        let id = m.focused.unwrap();
        assert!(m.viewers[&id].shows == Shows::Code && effects.contains(&Effect::ViewFile { pane: id }));
    }

    fn read_as(m: &mut Model, pane: PaneId, text: &str, stamp: Stamp) {
        let (path, lines) = (IDEA.to_string(), text.lines().count() as u32);
        let read = Action::ViewerRead { pane, path: path.clone(), read: Read::Shown { lines } };
        m.update(read.sent_by(Origin::System));
        let words = Action::ViewerText { pane, path: path.clone(), file: path, text: text.into(), stamp };
        m.update(words.sent_by(Origin::System));
    }
}
