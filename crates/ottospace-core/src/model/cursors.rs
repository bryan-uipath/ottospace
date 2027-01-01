//! Several cursors in an editable viewer: ⌥ click and ⌥⇧↓ ⌥⇧↑ make one, and each key runs at every one of
//! them, one undo step in all. The main one, made last, is the view's, and vim's register, search
//! and `.`; Esc leaves it alone. Where they are, and which meet: `crate::cursors`.

use super::{Effect, Model, PaneId};
use crate::buffer::Buffer;
use crate::caret::{self, Caret, Input, Move, at_column};
use crate::cursors::{Block, Cursor, Word, taken};
use crate::viewer::Viewer;
use crate::vim_change::Small;
use crate::vim_edit::{self, Command, Enter, Mode};
use crate::vim_op::{Op, Over, Region, Register};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// The way `key` makes one more cursor: on the line below (true) or above.
pub(super) fn adds(key: &str) -> Option<bool> {
    match key {
        "alt-shift-down" => Some(true),
        "alt-shift-up" => Some(false),
        _ => None,
    }
}

/// ⌃N or ⌃X: the user's alone.
pub(super) fn nexts(key: &str) -> bool {
    matches!(key, "ctrl-n" | "ctrl-x")
}

/// `range` selected: in vim's Visual its last character is the caret's.
fn picked(buffer: &Buffer, range: Range<usize>, vim: bool) -> Caret {
    let caret = Caret::span(range.start, range.end, None);
    if vim { vim_edit::inclusive(buffer, &caret) } else { caret }
}

/// The word a cursor at `at` is on; a bar (no `vim`) is on the one it ends, too.
fn word_at(buffer: &Buffer, at: usize, vim: bool) -> Option<(Range<usize>, bool)> {
    let ended = || {
        let before = buffer.text()[..at].graphemes(true).next_back().filter(|_| !vim)?;
        vim_edit::word_here(buffer, at - before.len()).filter(|(word, whole)| *whole && word.end == at)
    };
    ended().or_else(|| vim_edit::word_here(buffer, at))
}

/// The most cursors a column or a block makes: each key's time goes by their square (0.2 s at these).
const MOST: usize = 5_000;
const TOO_MANY: &str = "Too many lines: 5,000 cursors at most";

fn too_many(cursors: usize, effects: &mut Vec<Effect>) -> bool {
    if cursors > MOST {
        effects.push(Effect::Notice { text: TOO_MANY.into() });
    }
    cursors > MOST
}

/// The lines from `from` to `to`, in the order gone.
fn spanned(from: usize, to: usize) -> impl Iterator<Item = usize> {
    (0..=from.abs_diff(to)).map(move |n| if from <= to { from + n } else { from - n })
}

/// The column of a block's `caret`: the one `j` keeps where its line is too short for it, else where it is (a
/// wrapped line's row has a column of its own).
fn reach(buffer: &Buffer, caret: &Caret) -> usize {
    let column = caret::column(buffer, caret.head);
    let long = buffer.line(buffer.line_of(caret.head)).graphemes(true).count();
    match caret.goal {
        Some(usize::MAX) => usize::MAX,
        Some(goal) if goal > column && column + 1 >= long => goal,
        _ => column,
    }
}

/// `Model::cursor_places`.
struct Places {
    comments: Vec<(u32, ([u32; 2], bool))>,
    selected: Vec<(PaneId, vim_edit::Selected)>,
}

/// What several cursors took, in the text's order, as one: lines whole, else a line each.
pub(super) fn joined(took: &[Register]) -> Register {
    let took: Vec<&Register> = took.iter().filter(|r| !r.text.is_empty()).collect();
    let lines = took.iter().all(|r| r.lines);
    let text: Vec<&str> = took.iter().map(|r| r.text.as_str()).collect();
    Register { text: text.join(if lines { "" } else { "\n" }), lines }
}

/// The last line a cursor goes to.
fn last_line(view: &Viewer, buffer: &Buffer) -> usize {
    if view.vim.is_some() { vim_edit::last_line(buffer) } else { buffer.lines() - 1 }
}

impl Model {
    /// Viewer `pane`'s cursors beside its main one: each one's caret and what it selects, as
    /// `viewer_visual` has it.
    pub fn viewer_others(&self, pane: PaneId) -> Vec<(&Caret, Option<(Range<usize>, bool)>)> {
        let Some((view, doc)) = self.viewer(pane).zip(self.doc(pane)) else { return Vec::new() };
        let mode = self.viewer_mode(pane).filter(|mode| mode.visual());
        let visual =
            |c: &Caret| mode.map(|m| (vim_edit::selected(&doc.buffer, c.anchor, c.head, m), m == Mode::VisualLine));
        view.cursors.others.iter().map(|cursor| (&cursor.caret, visual(&cursor.caret))).collect()
    }

    /// Where viewer `id`'s cursors are, the main one's last: Visual's at its start.
    pub(super) fn cursor_heads(&self, id: PaneId) -> Vec<usize> {
        let visual = self.viewer_mode(id).is_some_and(Mode::visual);
        let at = |c: &Caret| if visual { c.anchor.min(c.head) } else { c.head };
        let Some(view) = self.viewer(id) else { return Vec::new() };
        view.cursors.others.iter().map(|cursor| &cursor.caret).chain(&view.caret).map(at).collect()
    }

    /// Each of viewer `id`'s cursors' place among them in the text, by its turn.
    fn cursor_ranks(&self, id: PaneId) -> Vec<usize> {
        let heads = self.cursor_heads(id);
        heads.iter().map(|at| heads.iter().filter(|other| *other < at).count()).collect()
    }

    /// The main cursor's place taken by the `n`th other, or given back.
    fn cursor_swap(&mut self, id: PaneId, n: usize) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let (Some(caret), Some(cursor)) = (view.caret.as_mut(), view.cursors.others.get_mut(n)) else { return };
        std::mem::swap(caret, &mut cursor.caret);
        std::mem::swap(&mut view.cursors.taken, &mut cursor.taken);
        if let Some(vim) = view.vim.as_mut() {
            std::mem::swap(&mut vim.replaced, &mut cursor.replaced);
        }
        if let Some(repeat) = self.repeat.as_mut() {
            std::mem::swap(&mut repeat.from, &mut cursor.from);
        }
    }

    /// `turn` run at each of viewer `id`'s cursors, given its number, the main one's last; what they change
    /// is one undo step, which keeps where they were.
    pub(super) fn at_each(
        &mut self,
        id: PaneId,
        effects: &mut Vec<Effect>,
        mut turn: impl FnMut(&mut Self, usize, &mut Vec<Effect>),
    ) {
        let now = self.cursor_heads(id);
        let count = now.len().saturating_sub(1);
        let Some((view, doc)) = self.view_doc(id) else { return };
        let heads = Some(std::mem::take(&mut view.cursors.before)).filter(|heads| !heads.is_empty()).unwrap_or(now);
        let version = doc.buffer.version();
        if heads.len() <= 1 {
            turn(self, 0, effects);
            // Going on in a step several began: where it ends is where this one is.
            if self.doc(id).is_some_and(|doc| doc.buffer.version() != version) {
                self.cursors_kept(id);
            }
            return;
        }
        let mode = view.vim.as_ref().map(|vim| vim.mode);
        // Each goes on from the step open at the main one, or none does.
        let (run, goes_on) = (doc.run, doc.after == view.caret.as_ref().map(|c| c.head));
        let since = doc.buffer.top();
        let places = self.cursor_places(id);
        let mut repeat = self.repeat.clone();
        let mut types = None;
        for n in 0..=count {
            self.repeat = repeat.clone();
            self.cursor_swap(id, n);
            if let Some((view, doc)) = self.view_doc(id) {
                view.cursors.aside = n < count;
                if let (Some(vim), Some(mode)) = (view.vim.as_mut(), mode) {
                    vim.mode = mode;
                }
                (doc.run, doc.after) = (run, view.caret.as_ref().map(|c| c.head).filter(|_| goes_on));
            }
            // The main one says what they all did.
            if n < count {
                turn(self, n, &mut Vec::new())
            } else {
                turn(self, n, effects)
            }
            types = self.viewer_mode(id).filter(|mode| mode.types()).or(types);
            if let Some(view) = self.viewers.get_mut(&id) {
                view.cursors.taken = None;
            }
            self.cursor_swap(id, n);
            // Where what the main one types starts moved with what this one did.
            if n < count
                && let Some((kept, now)) = repeat.as_mut().zip(self.repeat.as_ref())
            {
                kept.from = now.from;
            }
        }
        // One began to type (`ct,` where the main one's line has no comma): they all do.
        if let Some(types) = types.filter(|_| mode.is_some_and(|mode| !mode.types()))
            && let Some(vim) = self.viewers.get_mut(&id).and_then(|view| view.vim.as_mut())
            && !vim.mode.types()
        {
            vim.mode = types;
            self.change_goes_on(id);
        }
        self.cursors_meet(id);
        let now = self.cursor_heads(id);
        if let Some((_, doc)) = self.view_doc(id)
            && doc.buffer.version() != version
        {
            doc.buffer.join(since, id, [heads, now]);
            self.cursor_places_back(id, since, places);
        }
    }

    /// The last undo step of viewer `id`'s file, if several cursors made it: they are where they are now.
    pub(super) fn cursors_kept(&mut self, id: PaneId) {
        let now = self.cursor_heads(id);
        if let Some((_, doc)) = self.view_doc(id) {
            doc.buffer.ended(now);
        }
    }

    /// What an edit of viewer `id`'s file moves and undo puts back by its step: comments' rows, and vim's
    /// last selection in each pane.
    fn cursor_places(&self, id: PaneId) -> Places {
        let file = self.viewer(id).and_then(|view| view.file.as_deref()).unwrap_or_default();
        let selected = |pane: PaneId| Some((pane, self.viewer(pane)?.vim.as_ref()?.selected?));
        Places {
            comments: self.diff_comments.iter().map(|c| (c.id, (c.rows, c.outdated))).collect(),
            selected: self.file_viewers(file).into_iter().filter_map(selected).collect(),
        }
    }

    /// The steps each cursor made since `since` are one: undo from it goes back to `places`.
    fn cursor_places_back(&mut self, id: PaneId, since: u64, places: Places) {
        let Some((_, doc)) = self.view_doc(id) else { return };
        let top = doc.buffer.top();
        if top == since {
            return;
        }
        for (comment, was) in places.comments {
            if doc.marks.range((since, 0)..(top, 0)).any(|((_, id), _)| *id == comment) {
                doc.marks.insert((since, comment), was);
            }
        }
        doc.marks.retain(|(step, _), _| *step <= since || *step >= top);
        for (pane, was) in places.selected {
            if let Some(vim) = self.viewers.get_mut(&pane).and_then(|view| view.vim.as_mut())
                && vim.selected != Some(was)
            {
                vim.unmoved = Some((since, was));
            }
        }
    }

    /// Viewer `id`'s cursors that meet are one.
    fn cursors_meet(&mut self, id: PaneId) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(main), vim, buffer) = (view.caret.as_mut(), view.vim.as_ref(), &doc.buffer) else { return };
        let mode = vim.map(|vim| vim.mode).filter(|mode| mode.visual());
        // Out of Insert none is past its line's last character: two may be on it.
        if vim.is_some_and(|vim| !vim.mode.types()) {
            for caret in view.cursors.others.iter_mut().map(|cursor| &mut cursor.caret).chain([&mut *main]) {
                caret.head = vim_edit::normal_at(buffer, caret.head);
                if mode.is_none() {
                    caret.anchor = caret.head;
                }
            }
        }
        view.cursors.meet(main, |c| match mode {
            Some(mode) => vim_edit::selected(buffer, c.anchor, c.head, mode),
            None => c.selection(),
        });
    }

    /// After every step: other cursors only beside a main one, within the text, none twice.
    pub(super) fn settle_cursors(&mut self) {
        let several: Vec<PaneId> =
            self.viewers.iter().filter(|(_, view)| !view.cursors.is_empty()).map(|(id, _)| *id).collect();
        for id in several {
            let Some((view, doc)) = self.view_doc(id) else { continue };
            for cursor in &mut view.cursors.others {
                let caret = &mut cursor.caret;
                (caret.anchor, caret.head) = (doc.buffer.snap(caret.anchor), doc.buffer.snap(caret.head));
            }
            self.cursors_meet(id);
        }
        for view in self.viewers.values_mut() {
            if view.vim.as_ref().is_none_or(|vim| vim.mode != Mode::VisualBlock) {
                view.cursors.block = None;
            }
        }
        let blocks: Vec<PaneId> =
            self.viewers.iter().filter(|(_, view)| view.cursors.block.is_some()).map(|(id, _)| *id).collect();
        for id in blocks {
            // Its file read again, shorter.
            if let Some((view, doc)) = self.view_doc(id)
                && let Some(block) = &mut view.cursors.block
            {
                let caret = &mut block.caret;
                (caret.anchor, caret.head) = (doc.buffer.snap(caret.anchor), doc.buffer.snap(caret.head));
            }
        }
        // What ⌃N found, until the main one selects something else.
        let found: Vec<PaneId> =
            self.viewers.iter().filter(|(_, view)| view.cursors.word.is_some()).map(|(id, _)| *id).collect();
        for id in found.into_iter().filter(|id| self.cursor_word(*id).is_none()).collect::<Vec<_>>() {
            self.viewers.entry(id).and_modify(|view| view.cursors.word = None);
        }
    }

    /// Viewer `id`'s cursors as an undo step left them (`heads`, the main one's last); one with none.
    pub(super) fn cursors_back(&mut self, id: PaneId, heads: &[usize]) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let others = &heads[..heads.len().saturating_sub(1)];
        let at = |at: &usize| Cursor { caret: Caret::at(doc.buffer.snap(*at)), ..Cursor::default() };
        view.cursors.others = others.iter().map(at).collect();
    }

    /// Viewer `id`'s other cursors moved as many lines as a page moved its main one, on line `was` before.
    pub(super) fn cursors_paged(&mut self, id: PaneId, was: usize) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(now), buffer) = (view.caret.as_ref(), &doc.buffer) else { return };
        let by = buffer.line_of(now.head) as i64 - was as i64;
        let visual = view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
        let last = last_line(view, buffer);
        for cursor in view.cursors.others.iter_mut().filter(|_| by != 0) {
            let caret = &cursor.caret;
            // One on the empty line after the last break stays there, as the main one does.
            let on = buffer.line_of(caret.head);
            let line = (on as i64 + by).clamp(0, last.max(on) as i64);
            let paged = caret.paged(buffer, line as usize);
            cursor.caret = if visual { Caret::span(caret.anchor, paged.head, paged.goal) } else { paged };
        }
    }

    /// ⌥ click in viewer `id` at byte `at`: a cursor there, the main one now; one there already goes,
    /// unless it is alone.
    pub(super) fn cursor_turn(&mut self, id: PaneId, at: usize) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let types = view.vim.as_ref().is_none_or(|vim| vim.mode.types());
        let at = if types { doc.buffer.snap(at) } else { vim_edit::normal_at(&doc.buffer, at) };
        let others = &mut view.cursors.others;
        if let Some(n) = others.iter().position(|cursor| cursor.caret.head == at) {
            others.remove(n);
        } else if view.caret.as_ref().is_some_and(|main| main.head == at) {
            // The one made before it is the main one.
            if let Some(cursor) = others.pop() {
                view.caret = Some(cursor.caret);
                if let Some(vim) = view.vim.as_mut() {
                    vim.replaced = cursor.replaced;
                }
            }
        } else {
            self.cursor_made(id, Caret::at(at));
        }
    }

    /// One more cursor in viewer `id`, the main one now.
    fn cursor_made(&mut self, id: PaneId, now: Caret) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let Some(mut caret) = view.caret.replace(now) else { return };
        // What an input method composed there stays, as after a plain click.
        caret.marked = None;
        let mut made = Cursor { caret, ..Cursor::default() };
        if let Some(vim) = view.vim.as_mut() {
            made.replaced = std::mem::take(&mut vim.replaced);
            vim.clear();
            if vim.mode.visual() {
                vim.mode = Mode::Normal;
            }
        }
        view.cursors.others.push(made);
    }

    /// What each of viewer `id`'s cursors selects, the main one's last.
    fn cursor_spans(&self, id: PaneId) -> Vec<Range<usize>> {
        let others = self.viewer_others(id).into_iter();
        let span = |(caret, visual): (&Caret, Option<(_, bool)>)| visual.map_or(caret.selection(), |(span, _)| span);
        others.map(span).chain(self.viewer_selection(id)).collect()
    }

    /// What ⌃N found in viewer `id`, while the main cursor selects a place of it.
    fn cursor_word(&self, id: PaneId) -> Option<&Word> {
        let word = self.viewer(id)?.cursors.word.as_ref()?;
        let at = self.viewer_selection(id)?;
        let lines = self.viewer_mode(id) == Some(Mode::VisualLine);
        let on = at.len() == word.len && word.places.binary_search(&at.start).is_ok();
        (on && !lines && self.doc(id)?.buffer.version() == word.version).then_some(word)
    }

    /// How far down viewer `id`'s text each cursor is, 0 to 1, the main one's last: the edge's ticks.
    pub fn cursor_ticks(&self, id: PaneId) -> Vec<f32> {
        let Some((view, doc)) = self.viewer(id).zip(self.doc(id)) else { return Vec::new() };
        let last = (doc.buffer.lines() - 1).max(1) as f32;
        let heads = view.cursors.others.iter().map(|cursor| &cursor.caret).chain(&view.caret).map(|c| c.head);
        heads.map(|at| doc.buffer.line_of(at) as f32 / last).collect()
    }

    /// True while ⌃N goes on and ⌃X skips in viewer `id`, for the pane's foot.
    pub fn viewer_goes_next(&self, id: PaneId) -> bool {
        self.cursor_word(id).is_some_and(|word| word.free(0, &self.cursor_spans(id)).next().is_some())
    }

    /// Where ⌃N can go in viewer `id`, cut to bytes `row` of its text.
    pub fn viewer_nexts(&self, id: PaneId, row: Range<usize>) -> Vec<Range<usize>> {
        let Some(word) = self.cursor_word(id) else { return Vec::new() };
        let spans = self.cursor_spans(id);
        let on = word.free((row.start + 1).saturating_sub(word.len), &spans).take_while(|at| at.start < row.end);
        on.map(|at| at.start.max(row.start)..at.end.min(row.end)).collect()
    }

    /// True if `key` is ⌃N, or ⌃X on what ⌃N found (else it is vim's), where viewer `id` types nothing by it.
    /// Over `V`'s lines ⌃N does nothing.
    pub(super) fn next_takes(&self, id: PaneId, key: &str) -> bool {
        let mode = self.viewer_mode(id);
        nexts(key) && !mode.is_some_and(Mode::types) && (key == "ctrl-n" || self.cursor_word(id).is_some())
    }

    /// ⌃N in viewer `id`: the word at each cursor, one with none gone; again (or on a selection), one more cursor at
    /// its next place that has none, past the text's end from its start. ⌃X: there in place of the main one.
    pub(super) fn cursor_next(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        if !self.next_takes(id, key) {
            return false;
        }
        let (word, spans) = (self.cursor_word(id).cloned(), self.cursor_spans(id));
        let lines = self.viewer_mode(id) == Some(Mode::VisualLine);
        let Some(main) = spans.last().cloned().filter(|_| !lines) else { return true };
        let Some((view, doc)) = self.view_doc(id) else { return true };
        let (buffer, vim) = (&doc.buffer, view.vim.is_some());
        let found = |at: Range<usize>, whole: bool| {
            let (text, version) = (buffer.text(), buffer.version());
            let mut places = vim_edit::places(text, &text[at.clone()], whole);
            // Vim's caret is on a line's break only where the line is empty.
            if vim && text[at.clone()].ends_with('\n') {
                places.retain(|to| {
                    let head = picked(buffer, *to..*to + at.len(), true).head;
                    vim_edit::normal_at(buffer, head) == head
                });
            }
            Word { len: at.len(), places, version }
        };
        let now = if main.is_empty() {
            let mut whole = false;
            let mut all = std::mem::take(&mut view.cursors.others);
            all.extend(view.caret.clone().map(|caret| Cursor { caret, ..Cursor::default() }));
            let words = all.iter().map(|cursor| word_at(buffer, cursor.caret.head, vim)).collect::<Vec<_>>();
            let Some(last) = words.iter().rposition(Option::is_some) else {
                all.pop();
                view.cursors.others = all;
                return true;
            };
            let mut now = main;
            for (n, (mut cursor, word)) in all.into_iter().zip(words).enumerate() {
                let Some((at, alone)) = word else { continue };
                if n == last {
                    (now, whole) = (at, alone);
                } else {
                    cursor.caret = picked(buffer, at, vim);
                    view.cursors.others.push(cursor);
                }
            }
            view.cursors.word = Some(found(now.clone(), whole));
            picked(buffer, now, vim)
        } else {
            let word = word.unwrap_or_else(|| found(main.clone(), false));
            let to = word.free(main.end, &spans).next().or_else(|| word.free(0, &spans).next());
            let now = to.map(|to| picked(buffer, to, vim));
            view.cursors.word = Some(word);
            let Some(now) = now else { return true };
            if key == "ctrl-n" {
                self.cursor_made(id, now.clone());
            }
            now
        };
        self.vim_put(id, now, effects);
        if let Some(vim) = self.viewers.get_mut(&id).and_then(|view| view.vim.as_mut()) {
            vim.clear();
            vim.mode = Mode::Visual;
        }
        true
    }

    /// ⌥⇧↓ (`below`) or ⌥⇧↑ in viewer `id`: one more cursor, on the line past the lowest or the highest.
    pub(super) fn cursor_beside(&mut self, id: PaneId, below: bool, effects: &mut Vec<Effect>) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let buffer = &doc.buffer;
        let all = view.cursors.others.iter().map(|cursor| &cursor.caret).chain(&view.caret);
        let Some(from) = (if below { all.max_by_key(|c| c.head) } else { all.min_by_key(|c| c.head) }) else { return };
        let last = last_line(view, buffer);
        let line = buffer.line_of(from.head);
        if if below { line >= last } else { line == 0 } {
            return;
        }
        let now = from.moved(buffer, if below { Move::Down } else { Move::Up }, false);
        self.cursor_made(id, now.clone());
        self.vim_put(id, now, effects);
    }

    /// Before a key changes viewer `id`'s text: what it takes at each cursor (`find`, at the main one's place), once
    /// however many take it. Those whose texts are over one another are one; `stay`: the last has it all.
    pub(super) fn cursors_take(&mut self, id: PaneId, stay: bool, find: impl Fn(&mut Self) -> Option<Region>) {
        let heads = self.cursor_heads(id);
        let count = heads.len().saturating_sub(1);
        if count == 0 {
            return;
        }
        let mut all: Vec<(usize, Region)> = Vec::new();
        for n in 0..=count {
            self.cursor_swap(id, n);
            let region = find(self);
            self.cursor_swap(id, n);
            all.extend(region.map(|region| (n, region)));
        }
        all.sort_by_key(|(n, region)| (region.range.start, *n));
        let mut gone = Vec::new();
        let mut kept: Vec<(usize, Region)> = Vec::new();
        for (n, region) in all {
            match kept.last_mut().filter(|(_, was)| region.range.start < was.range.end) {
                Some((was, over)) => {
                    gone.push(n.min(*was));
                    *was = n.max(*was);
                    over.range.end = over.range.end.max(region.range.end);
                }
                None => kept.push((n, region)),
            }
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let of = |n: usize| Some(kept.iter().find(|(at, _)| *at == n).map(|(_, region)| taken(region)));
        view.cursors.taken = of(count);
        view.cursors.others.iter_mut().enumerate().for_each(|(n, cursor)| cursor.taken = of(n));
        view.cursors.before = heads;
        if !stay {
            let mut n = 0..;
            view.cursors.others.retain(|_| n.next().is_some_and(|n| !gone.contains(&n)));
        }
    }

    /// Viewer `id`'s cursors made one a line of `lines`, the last the main one: each as `make` has it. How many;
    /// none: they stay as they were, as when there would be too many (`None`).
    fn cursor_lines(
        &mut self,
        id: PaneId,
        lines: impl Iterator<Item = usize>,
        make: impl Fn(&Buffer, usize) -> Option<Caret>,
        effects: &mut Vec<Effect>,
    ) -> Option<usize> {
        let (view, doc) = self.view_doc(id)?;
        let mut all: Vec<Caret> = lines.filter_map(|line| make(&doc.buffer, line)).take(MOST + 1).collect();
        if too_many(all.len(), effects) {
            return None;
        }
        let count = all.len();
        if let Some(main) = all.pop() {
            view.cursors.others = all.into_iter().map(|caret| Cursor { caret, ..Cursor::default() }).collect();
            view.caret = Some(main);
        }
        Some(count)
    }

    /// ⌥ dragged in viewer `id` to `to`, its line and column: a cursor on each line from where it was pressed,
    /// those before it gone; over more than one column, what is between them selected.
    pub(super) fn cursor_column(&mut self, id: PaneId, to: [usize; 2], effects: &mut Vec<Effect>) {
        let Some((view, _)) = self.view_doc(id) else { return };
        let Some(from) = view.cursors.pressed else { return };
        // A click's own tremble.
        if !view.cursors.dragged && from[0] == to[0] && from[1].abs_diff(to[1]) < 2 {
            return;
        }
        view.cursors.dragged = true;
        let (least, wide) = (from[1].min(to[1]), from[1] != to[1]);
        // Vim's block is on a character: none is selected from a line's end on.
        let on = view.vim.as_ref().is_some_and(|vim| !vim.mode.types());
        let make = |buffer: &Buffer, line| {
            let long = buffer.line(line).graphemes(true).count();
            let [anchor, head] = [from[1], to[1]].map(|column| at_column(buffer, line, column));
            let short = long < least || on && wide && long == least;
            (!short).then(|| picked(buffer, anchor..head, on && wide))
        };
        let Some(made) = self.cursor_lines(id, spanned(from[0], to[0]), make, effects) else { return };
        let Some((view, doc)) = self.view_doc(id) else { return };
        if made == 0 {
            view.cursors.others.clear();
            view.caret = Some(Caret::at(at_column(&doc.buffer, to[0], to[1])));
        }
        if let Some(vim) = view.vim.as_mut().filter(|_| on) {
            vim.mode = if wide && made > 0 { Mode::Visual } else { Mode::Normal };
        }
    }

    /// Viewer `id`'s block as one caret from corner to corner, for what moves it.
    pub(super) fn block_alone(&mut self, id: PaneId) -> Option<Block> {
        let view = self.viewers.get_mut(&id)?;
        let block = view.cursors.block.take()?;
        view.cursors.others.clear();
        view.caret = Some(block.caret.clone());
        Some(block)
    }

    /// The main caret of viewer `id` is its block's, corner to corner, if it is still one: its cursors. Its
    /// corners `turned`: each keeps its column. Too tall: as it `was`.
    pub(super) fn block_spread(&mut self, id: PaneId, was: Option<Block>, turned: bool, effects: &mut Vec<Effect>) {
        if self.viewer_mode(id) != Some(Mode::VisualBlock) {
            return;
        }
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(mut caret), buffer) = (view.caret.clone(), &doc.buffer) else { return };
        let columns = match &was {
            Some(Block { columns: [from, to], .. }) if turned => {
                caret.goal = Some(*from);
                [*to, *from]
            }
            _ => {
                let kept = was.as_ref().filter(|was| was.caret.anchor == caret.anchor);
                let from = kept.map_or_else(|| caret::column(buffer, caret.anchor), |was| was.columns[0]);
                [from, reach(buffer, &caret)]
            }
        };
        let on = Block { columns: [caret::column(buffer, caret.head); 2], caret: Caret::at(caret.head) };
        if !self.block_is(id, Block { caret, columns }, effects) {
            let back = was.unwrap_or(on);
            self.vim_put(id, back.caret.clone(), effects);
            self.block_is(id, back, effects);
        }
    }

    /// Viewer `id`'s block is `block`: a cursor on each line long enough to be in it; false: too many.
    fn block_is(&mut self, id: PaneId, block: Block, effects: &mut Vec<Effect>) -> bool {
        let Some((_, doc)) = self.view_doc(id) else { return true };
        let [from, to] = block.columns;
        let [first, last] = [block.caret.anchor, block.caret.head].map(|at| doc.buffer.line_of(at));
        // To each line's end: `.` goes to its own too.
        let goal = (from.max(to) == usize::MAX).then_some(usize::MAX);
        let make = |buffer: &Buffer, line| {
            let last = buffer.line(line).graphemes(true).count().checked_sub(1)?;
            let on = |column: usize| at_column(buffer, line, column.min(last));
            (from.min(to) <= last).then(|| Caret::span(on(from), on(to), goal))
        };
        let Some(made) = self.cursor_lines(id, spanned(first, last), make, effects) else { return false };
        let Some(view) = self.viewers.get_mut(&id) else { return true };
        if made == 0 {
            view.cursors.others.clear();
            view.caret = Some(Caret::at(block.caret.head));
        }
        view.cursors.block = Some(block);
        true
    }

    /// Vim's `key` in viewer `id`'s block, if it takes more than the block: `D` and `C` to each line's end; `J`,
    /// `X`, `Y`, `>` and the rest its lines, whole, as one.
    pub(super) fn block_lines(
        &mut self,
        id: PaneId,
        key: &str,
        command: Command,
        effects: &mut Vec<Effect>,
    ) -> Command {
        if self.viewer_mode(id) != Some(Mode::VisualBlock) {
            return command;
        }
        match command {
            Command::Operate { op, over: Over::Selection { lines: true }, count } if matches!(key, "D" | "C") => {
                if let Some(mut block) = self.block_alone(id) {
                    block.columns = [block.columns[0].min(block.columns[1]), usize::MAX];
                    self.block_is(id, block, effects);
                }
                Command::Operate { op, over: Over::Selection { lines: false }, count }
            }
            Command::Operate { over: Over::Selection { lines: true }, .. }
            | Command::Small { small: Small::Join, .. } => {
                self.block_alone(id);
                if let Some(vim) = self.viewers.get_mut(&id).and_then(|view| view.vim.as_mut()) {
                    vim.mode = Mode::VisualLine;
                }
                command
            }
            command => command,
        }
    }

    /// Visual's `I` (`enter`: `LineFirst`) or `A` (`LineEnd`) in viewer `id`: Normal, a cursor at each
    /// selection's start or end; of lines, at each line's first letter or end, none on an empty one. Then what
    /// types there; none: too many.
    fn vim_visual_types(
        &mut self,
        id: PaneId,
        enter: Enter,
        count: Option<u32>,
        effects: &mut Vec<Effect>,
    ) -> Option<Command> {
        let spans = self.cursor_spans(id);
        if self.viewer_mode(id) == Some(Mode::VisualLine) {
            let buffer = &self.doc(id)?.buffer;
            let lines = spans.iter().map(|span| Caret::span(span.start, span.end, None).lines(buffer));
            let all: std::collections::BTreeSet<usize> =
                lines.flat_map(|[first, last]| first as usize..=last as usize).collect();
            let typed = |line: &usize| !buffer.line(*line).trim().is_empty();
            let some = all.iter().any(typed);
            let on: Vec<usize> = all.into_iter().filter(|line| !some || typed(line)).collect();
            if too_many(on.len(), effects) {
                return None;
            }
            self.vim_escape(id);
            let make = |buffer: &Buffer, line| Some(Caret::at(buffer.line_start(line)));
            self.cursor_lines(id, on.into_iter(), make, effects);
            return Some(Command::Insert { enter, count });
        }
        self.vim_escape(id);
        let first = enter == Enter::LineFirst;
        let (view, doc) = self.view_doc(id)?;
        let carets = view.cursors.others.iter_mut().map(|cursor| &mut cursor.caret).chain(&mut view.caret);
        for (caret, span) in carets.zip(spans) {
            *caret = Caret::at(if first { span.start } else { picked(&doc.buffer, span, true).head });
        }
        Some(Command::Insert { enter: if first { Enter::Before } else { Enter::After }, count })
    }

    /// Vim's `command` at each of viewer `id`'s cursors. Each takes and puts text of its own; it is one
    /// text to a cursor alone.
    pub(super) fn vim_run(&mut self, id: PaneId, command: Command, effects: &mut Vec<Effect>) {
        let mode = self.viewer_mode(id);
        let blocks = matches!(command, Command::Visual(Mode::VisualBlock) | Command::Reselect);
        if blocks || mode == Some(Mode::VisualBlock) && command.shapes_block() {
            let (was, turned) = (self.block_alone(id), matches!(command, Command::OtherEnd));
            self.vim_run_one(id, command, effects);
            return self.block_spread(id, was, turned, effects);
        }
        let command = match command {
            Command::Insert { enter: enter @ (Enter::LineFirst | Enter::LineEnd), count }
                if mode.is_some_and(Mode::visual) =>
            {
                self.vim_visual_types(id, enter, count, effects)
            }
            command => Some(command),
        };
        let Some(command) = command else { return };
        if self.viewer(id).is_none_or(|view| view.cursors.is_empty()) || !command.at_each() {
            return self.vim_run_one(id, command, effects);
        }
        let visual = self.viewer_mode(id).is_some_and(Mode::visual);
        // `.`: what it does again.
        let (does, extent) = match &command {
            Command::Repeat { count } => self.vim_repeats(*count),
            command => (command.clone(), None),
        };
        let yanks = matches!(does, Command::Operate { op: Op::Yank, .. });
        if matches!(
            does,
            Command::Operate { .. } | Command::Small { small: Small::Join | Small::Toggle | Small::Add { .. }, .. }
        ) {
            let seen = self.vim_seen(id, does.clone());
            self.cursors_take(id, yanks, |m| m.vim_takes_at(id, &seen, extent));
        }
        let takes = matches!(does, Command::Operate { .. });
        let swaps = visual && matches!(does, Command::Put { before: false, .. });
        let ranks = self.cursor_ranks(id);
        let had = (self.register.clone(), std::mem::take(&mut self.registers));
        let mut took = vec![Register::default(); ranks.len()];
        let mut again = None;
        self.at_each(id, effects, |m, n, effects| {
            let was = m.doc(id).map(|doc| doc.buffer.version());
            m.register = match had.1.get(ranks[n]).filter(|_| had.1.len() == ranks.len()) {
                _ if takes => Register::default(),
                Some(own) => own.clone(),
                None => had.0.clone(),
            };
            m.vim_run_one(id, command.clone(), effects);
            took[ranks[n]] = std::mem::take(&mut m.register);
            // `.` is what changed the text, though the main one had nothing to change.
            if m.doc(id).map(|doc| doc.buffer.version()) != was || m.viewer_mode(id).is_some_and(Mode::types) {
                again = m.repeat.clone();
            }
        });
        if again.is_some() {
            self.repeat = again;
        }
        (self.register, self.registers) = match (takes || swaps) && took.iter().any(|r| !r.text.is_empty()) {
            true => (joined(&took), took),
            false => had,
        };
        // The clipboard has all of it, whichever took it.
        effects.retain(|effect| !matches!(effect, Effect::Yanked { pane, .. } if *pane == id));
        if yanks && !self.registers.is_empty() {
            effects.push(Effect::Yanked { pane: id, text: self.register.text.clone() });
        }
    }

    /// `input` at each of viewer `id`'s cursors. An input method composes at the main one; what it
    /// settles on goes in at all.
    pub(super) fn cursors_input(&mut self, id: PaneId, input: Input, at: u64, effects: &mut Vec<Effect>) {
        let Some((main, doc)) = self.viewer(id).and_then(|view| view.caret.clone()).zip(self.doc(id)) else { return };
        let kept = main.marked.clone().and_then(|marked| doc.buffer.text().get(marked)).map(String::from);
        let ranks = self.cursor_ranks(id);
        // As many lines as cursors: a line each.
        let lines: Vec<&str> = match &input {
            Input::Paste { text } => text.lines().collect(),
            _ => Vec::new(),
        };
        let each = ranks.len() > 1 && lines.len() == ranks.len();
        self.at_each(id, effects, |m, n, effects| {
            let head = m.viewer(id).and_then(|view| view.caret.as_ref()).map_or(0, |c| c.head);
            let here = |to: usize| (head + to).saturating_sub(main.head);
            let input = match &input {
                Input::Paste { .. } if each => Input::Paste { text: lines[ranks[n]].into() },
                // Its place moved by what the others typed before it.
                Input::Type { text, over, mark } if n + 1 >= ranks.len() => {
                    Input::Type { text: text.clone(), over: over.map(|over| over.map(here)), mark: *mark }
                }
                input if n + 1 >= ranks.len() => input.clone(),
                Input::Type { mark: true, .. } => return,
                // Composed and taken back.
                Input::Type { text, .. } if text.is_empty() && kept.is_some() => return,
                Input::Type { text, over, .. } => {
                    // An accent over the letter just typed: over each one's.
                    let own = over.filter(|over| kept.is_none() && main.selection() != (over[0]..over[1]));
                    Input::Type { text: text.clone(), over: own.map(|over| over.map(here)), mark: false }
                }
                Input::Unmark => match &kept {
                    Some(text) => Input::Type { text: text.clone(), over: None, mark: false },
                    None => return,
                },
                input => input.clone(),
            };
            m.viewer_input_one(id, input, at, effects);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::Pointer;
    use crate::layout::Axis;
    use crate::model::{Action, Origin};
    use crate::viewer::Read;

    const PATH: &str = "/w/app/src/main.rs";

    fn opened(text: &str, vim: bool) -> (Model, PaneId) {
        let mut m = Model::default();
        let settings = if vim { r#"{"editor": {"vim": true}}"# } else { "{}" };
        m.update(Action::SettingsRead { text: settings.into(), written: false }.sent_by(Origin::System));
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
        let lines = text.lines().count() as u32;
        let read = Read::Shown { lines };
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read }.sent_by(Origin::System));
        let (path, file) = (PATH.into(), PATH.into());
        m.update(Action::ViewerText { pane: id, path, file, text: text.into(), stamp: None }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 90, page: 12 }.sent_by(Origin::System));
        (m, id)
    }

    /// The text with each cursor in it: `|` before the main one, `¦` before the others.
    fn shown(m: &Model, id: PaneId) -> String {
        let (Some(view), Some(buffer)) = (m.viewer(id), m.viewer_buffer(id)) else { return String::new() };
        let mut heads: Vec<(usize, char)> = view.cursors.others.iter().map(|c| (c.caret.head, '¦')).collect();
        heads.extend(view.caret.as_ref().map(|c| (c.head, '|')));
        heads.sort();
        let mut text = buffer.text().to_string();
        heads.iter().rev().for_each(|(at, mark)| text.insert(*at, *mark));
        text
    }

    fn input(m: &mut Model, input: Input) {
        m.update(Action::ViewerInput { input, at: 0 });
    }

    /// Each key pressed, or typed where that is text.
    fn keys(m: &mut Model, keys: &str) -> Vec<Effect> {
        let mut effects = Vec::new();
        for key in keys.split(' ') {
            let id = m.focused.unwrap_or_default();
            match m.viewer_mode(id).is_none_or(Mode::types) && key.chars().count() == 1 {
                true => input(m, Input::Type { text: key.into(), over: None, mark: false }),
                false => effects.extend(m.update(Action::ViewerKey { key: key.into() })),
            }
        }
        effects
    }

    fn click(m: &mut Model, id: PaneId, [line, column]: [u32; 2], pointer: Pointer) {
        m.update(Action::ViewerPoint { pane: id, line, column, pointer });
    }

    /// Vim on `text`, a cursor at each of `at` (line, column), the last the main one.
    fn at(text: &str, at: &[[u32; 2]]) -> (Model, PaneId) {
        let (mut m, id) = opened(text, true);
        click(&mut m, id, at[0], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, at[0], Pointer::Up);
        at[1..].iter().for_each(|at| click(&mut m, id, *at, Pointer::Another));
        (m, id)
    }

    #[test]
    fn option_click_makes_a_cursor_and_takes_one_away() {
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 1], [1, 1], [2, 1]]);
        assert_eq!(shown(&m, id), "o¦ne\nt¦wo\ns|ix\n");
        click(&mut m, id, [0, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt¦wo\ns|ix\n");
        // The main one: the one made before it is.
        click(&mut m, id, [2, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n");
        click(&mut m, id, [1, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n", "never the last");
        // Past a line's end, vim's last character: one there already goes.
        click(&mut m, id, [0, 2], Pointer::Another);
        click(&mut m, id, [0, 3], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n");
        click(&mut m, id, [2, 0], Pointer::Another);
        click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
        assert_eq!(shown(&m, id), "|one\ntwo\nsix\n", "a plain click: one again");
        let state = serde_json::to_value(m.viewer(id)).unwrap();
        assert!(state.get("cursors").is_none(), "{state}");
        click(&mut m, id, [1, 0], Pointer::Another);
        assert_eq!(serde_json::to_value(m.viewer(id)).unwrap()["cursors"], serde_json::json!([0]));
    }

    #[test]
    fn option_shift_arrows_make_one_past_the_lowest_and_the_highest() {
        let (mut m, id) = at("four\nx\nfour\nend\n", &[[1, 0]]);
        keys(&mut m, "alt-shift-down alt-shift-down alt-shift-up");
        assert_eq!(shown(&m, id), "|four\n¦x\n¦four\n¦end\n");
        keys(&mut m, "alt-shift-up alt-shift-down");
        assert_eq!(shown(&m, id), "|four\n¦x\n¦four\n¦end\n", "no line past the first or the last");
        // The column is kept across a shorter line.
        let (mut m, id) = at("four\nx\nfour\n", &[[0, 3]]);
        keys(&mut m, "alt-shift-down alt-shift-down");
        assert_eq!(shown(&m, id), "fou¦r\n¦x\nfou|r\n");
        // Only the user makes one.
        let key = Action::ViewerKey { key: "alt-shift-up".into() };
        m.update(key.sent_by(Origin::Socket));
        assert_eq!(shown(&m, id), "fou¦r\n¦x\nfou|r\n");
        // Modeless too.
        let (mut m, id) = opened("ab\ncd", false);
        keys(&mut m, "alt-shift-down x");
        assert_eq!(shown(&m, id), "x¦ab\nx|cd");
    }

    #[test]
    fn a_motion_moves_each_and_those_that_meet_are_one() {
        let (mut m, id) = at("one two\nsix ten\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "w");
        assert_eq!(shown(&m, id), "one ¦two\nsix |ten\n");
        keys(&mut m, "g g");
        assert_eq!(shown(&m, id), "|one two\nsix ten\n");
    }

    #[test]
    fn typing_goes_in_at_each_and_one_u_takes_it_back_with_the_cursors() {
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 0], [1, 0], [2, 0]]);
        keys(&mut m, "i a b enter c backspace d escape");
        assert_eq!(shown(&m, id), "ab\n¦done\nab\n¦dtwo\nab\n|dsix\n");
        keys(&mut m, "l u");
        assert_eq!(shown(&m, id), "¦one\n¦two\n|six\n");
        keys(&mut m, "ctrl-r");
        assert_eq!(m.viewer(id).map(|view| view.cursors.others.len()), Some(2), "{}", shown(&m, id));
        keys(&mut m, "u A ! escape");
        assert_eq!(shown(&m, id), "one¦!\ntwo¦!\nsix|!\n");
        // Two on one line.
        let (mut m, id) = at("one two\n", &[[0, 0], [0, 4]]);
        keys(&mut m, "i a b escape");
        assert_eq!(shown(&m, id), "a¦bone a|btwo\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦one |two\n");
    }

    #[test]
    fn a_count_and_dot_are_each_ones_own() {
        let (mut m, id) = at("one\ntwo\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "3 i a b escape");
        assert_eq!(shown(&m, id), "ababa¦bone\nababa|btwo\n");
        let (mut m, id) = at("a b c\nd e f\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "c w x y escape w .");
        assert_eq!(shown(&m, id), "xy x¦y c\nxy x|y f\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "xy ¦b c\nxy |e f\n");
        // The main one with nothing to change: `.` is still that.
        let (mut m, id) = at("abc\n\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "x j k .");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "c\n\n");
    }

    #[test]
    fn a_line_goes_once_and_cursors_land_where_the_next_lines_are() {
        // Apart: each lands on the line that takes its place.
        let (mut m, id) = at("a\nb\nc\nd\ne\n", &[[0, 0], [2, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "¦b\n|d\ne\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦a\nb\n|c\nd\ne\n");
        // Together: all on the next line, one now.
        let (mut m, id) = at("a\nb\nc\nd\ne\n", &[[0, 0], [2, 0], [1, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|d\ne\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦a\n|b\n¦c\nd\ne\n", "the lines and the cursors, the main one too");
        // Two on one line: it goes once.
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 0], [0, 2]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|two\nsix\n");
        // At the text's end.
        let (mut m, id) = at("a\nb\nc", &[[1, 0], [2, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|a");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "a\n¦b\n|c");
        // What one takes over another's, once: `dj`, `cw` in one word, `>>`, `J` and `g~~` on one line.
        for (from, places, press, to) in [
            ("a\nb\nc\nd\n", [[0, 0], [1, 0]], "d j", "|d\n"),
            ("word next\n", [[0, 0], [0, 2]], "c w x escape", "|x next\n"),
            ("word next\n", [[0, 0], [0, 2]], "d w", "|next\n"),
            ("ab\nc\n", [[0, 0], [0, 1]], "> >", "\t|ab\nc\n"),
            ("ab\nc\nd\n", [[0, 0], [0, 1]], "J", "ab| c\nd\n"),
            ("a\nb\nc\nd\ne\n", [[0, 0], [1, 0]], "3 J", "a b c| d\ne\n"),
            ("abcde\n", [[0, 0], [0, 1]], "2 ~", "ABC|de\n"),
            ("one\ntwo\nsix\n", [[0, 0], [0, 2]], "d d", "|two\nsix\n"),
            ("ab\nc\n", [[0, 0], [0, 1]], "g ~ ~", "|AB\nc\n"),
        ] {
            let (mut m, id) = at(from, &places);
            keys(&mut m, press);
            let now = shown(&m, id);
            assert_eq!(now.replace("  ", "\t").replace("\t\t", "\t"), to, "{press} in {from:?}");
        }
    }

    #[test]
    fn each_takes_its_own_text_and_puts_it_back() {
        let (mut m, id) = at("one x\ntwo y\n", &[[0, 0], [1, 0]]);
        let effects = keys(&mut m, "y w $ p");
        assert_eq!(shown(&m, id), "one xone¦ \ntwo ytwo| \n");
        let yanked =
            effects.iter().filter_map(|e| if let Effect::Yanked { text, .. } = e { Some(&**text) } else { None });
        assert_eq!(yanked.collect::<Vec<_>>(), ["one \ntwo "], "the clipboard once, with all");
        // To one alone, all of it; whole lines are lines.
        let (mut m, id) = at("a\nb\nc\nd\n", &[[0, 0], [2, 0]]);
        keys(&mut m, "y y escape G p");
        assert_eq!(shown(&m, id), "a\nb\nc\nd\n|a\nc\n");
        // One's since then is every one's.
        keys(&mut m, "g g y l alt-shift-down p");
        assert_eq!(shown(&m, id), "a¦a\nb|a\nc\nd\na\nc\n");
    }

    #[test]
    fn visual_grows_at_each_and_selections_that_meet_are_one() {
        let (mut m, id) = at("one two\nsix ten\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "v e");
        assert_eq!(m.viewer_copy().map(|(_, text)| text.to_string()), Some("one\nsix".into()));
        keys(&mut m, "d");
        assert_eq!(shown(&m, id), "¦ two\n| ten\n");
        let (mut m, id) = at("one two six\n", &[[0, 0], [0, 4]]);
        keys(&mut m, "v w w");
        assert_eq!(m.viewer(id).map(|view| view.cursors.others.len()), Some(0));
        assert_eq!(m.viewer_copy().map(|(_, text)| text.to_string()), Some("one two six".into()));
        // Esc: out of Visual, then one alone.
        let (mut m, id) = at("one\nsix\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "v l escape");
        assert_eq!((m.viewer_mode(id), shown(&m, id)), (Some(Mode::Normal), "o¦ne\ns|ix\n".into()));
        assert!(m.viewer_takes("escape"));
        keys(&mut m, "escape");
        assert_eq!(shown(&m, id), "one\ns|ix\n");
        assert!(!m.viewer_takes("escape"));
    }

    #[test]
    fn a_paste_of_as_many_lines_is_a_line_each() {
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "i");
        input(&mut m, Input::Paste { text: "1\n2\n".into() });
        assert_eq!(shown(&m, id), "1¦a\n2|b\n");
        input(&mut m, Input::Paste { text: "xy".into() });
        assert_eq!(shown(&m, id), "1xy¦a\n2xy|b\n");
        keys(&mut m, "escape u u");
        assert_eq!(shown(&m, id), "¦a\n|b\n");
    }

    #[test]
    fn an_input_method_composes_at_the_main_one_and_lands_at_all() {
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "i");
        let compose = |text: &str| Input::Type { text: text.into(), over: None, mark: true };
        input(&mut m, compose("に"));
        assert_eq!(shown(&m, id), "¦a\nに|b\n");
        input(&mut m, Input::Type { text: "日".into(), over: None, mark: false });
        assert_eq!(shown(&m, id), "日¦a\n日|b\n");
        input(&mut m, compose("x"));
        input(&mut m, Input::Unmark);
        assert_eq!(shown(&m, id), "日x¦a\n日x|b\n");
        // An accent picked for the letter just typed: at each.
        let at = m.viewer(id).and_then(|v| v.caret.as_ref()).map_or(0, |c| c.head);
        input(&mut m, Input::Type { text: "é".into(), over: Some([at - 1, at]), mark: false });
        assert_eq!(shown(&m, id), "日é¦a\n日é|b\n");
        keys(&mut m, "escape u");
        assert_eq!(shown(&m, id), "¦a\n|b\n");
    }

    #[test]
    fn replace_puts_back_at_each() {
        let (mut m, id) = at("abcd\nefgh\n", &[[0, 0], [1, 1]]);
        keys(&mut m, "R x y backspace");
        assert_eq!(shown(&m, id), "x¦bcd\nex|gh\n");
        keys(&mut m, "backspace");
        assert_eq!(shown(&m, id), "¦abcd\ne|fgh\n");
    }

    #[test]
    fn a_page_moves_them_all_and_the_view_stays_with_the_main_one() {
        let text = "line\n".repeat(60);
        let (mut m, id) = at(&text, &[[0, 0], [2, 0]]);
        keys(&mut m, "ctrl-d");
        let lines = |m: &Model| {
            let buffer = m.viewer_buffer(id).unwrap();
            m.cursor_heads(id).iter().map(|at| buffer.line_of(*at)).collect::<Vec<_>>()
        };
        let now = lines(&m);
        assert_eq!(now[1] - now[0], 2, "{now:?}");
        assert!(now[0] > 0);
        // One far away moves the view nowhere.
        let (mut m, id) = at(&text, &[[50, 0], [2, 0]]);
        keys(&mut m, "x l i z escape");
        assert_eq!(m.viewer(id).map(|view| view.top), Some(0));
    }

    #[test]
    fn a_change_made_by_one_alone_is_taken_back_by_one_alone() {
        let (mut m, id) = at("abc\ndef\n", &[[0, 0]]);
        keys(&mut m, "x alt-shift-down x");
        assert_eq!(shown(&m, id), "¦c\n|ef\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦bc\n|def\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "|abc\ndef\n");
    }

    fn cursors(m: &Model, id: PaneId) -> usize {
        m.viewer(id).map_or(0, |view| view.cursors.others.len() + 1)
    }

    #[test]
    fn what_two_cursors_delete_goes_once_modeless_too() {
        for (key, to) in [
            ("cmd-backspace", "first\n|"),
            ("alt-backspace", "first\n|"),
            ("cmd-delete", "first\nab|"),
            ("backspace", "first\na¦c|"),
        ] {
            let (mut m, id) = opened("first\nabcd", false);
            let forward = key == "cmd-delete";
            click(&mut m, id, [1, 4 - u32::from(forward)], Pointer::Down { clicks: 1, shift: false });
            click(&mut m, id, [1, 2], Pointer::Another);
            keys(&mut m, key);
            let now = shown(&m, id).replace('¦', "|");
            assert_eq!(now, to.replace('¦', "|"), "{key}");
            keys(&mut m, "cmd-z");
            assert_eq!((cursors(&m, id), shown(&m, id).replace(['|', '¦'], "")), (2, "first\nabcd".into()), "{key}");
        }
    }

    #[test]
    fn dot_types_its_keys_once_at_each_and_takes_visuals_text_once() {
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "2 i x enter y backspace escape");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "x\nx\na\nx\nx\nb\n");
        keys(&mut m, "u i x enter escape .");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "x\nx\na\nx\nx\nb\n");
        // `Vjd` again on two lines together: three lines go.
        let (mut m, id) = at("1\n2\na\nb\nc\nd\ne\n", &[[0, 0]]);
        keys(&mut m, "V j d alt-shift-down .");
        assert_eq!(shown(&m, id), "|d\ne\n");
        let (mut m, id) = at("xyz\nabcdef\n", &[[0, 0]]);
        keys(&mut m, "v l d j");
        click(&mut m, id, [1, 1], Pointer::Another);
        keys(&mut m, ".");
        assert_eq!(shown(&m, id), "z\n|def\n");
    }

    #[test]
    fn one_that_begins_to_type_makes_them_all() {
        let (mut m, id) = at("abx\nqrs\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "c f x");
        assert_eq!(m.viewer_mode(id), Some(Mode::Insert));
        keys(&mut m, "n escape");
        assert_eq!(shown(&m, id), "¦n\n|nqrs\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦abx\n|qrs\n", "one step");
    }

    #[test]
    fn a_yank_is_on_the_clipboard_whichever_took_it_and_once() {
        let yanked = |effects: Vec<Effect>| -> Vec<String> {
            effects
                .into_iter()
                .filter_map(|e| if let Effect::Yanked { text, .. } = e { Some(text) } else { None })
                .collect()
        };
        let (mut m, id) = at("ab\n\n", &[[0, 0], [1, 0]]);
        assert_eq!(yanked(keys(&mut m, "y l")), ["a"]);
        assert_eq!(cursors(&m, id), 2);
        let (mut m, id) = at("one\ntwo\n", &[[0, 0], [0, 2]]);
        assert_eq!(yanked(keys(&mut m, "y y")), ["one\n"]);
        assert_eq!(cursors(&m, id), 2);
        // `P` over a selection keeps what there is to put.
        let (mut m, id) = at("foo\na\nb\n", &[[0, 0]]);
        keys(&mut m, "y w j alt-shift-down v P escape G o escape p");
        assert_eq!(shown(&m, id), "foo\nfoo\nfoo\nfo|o\n");
        // Lines copied without a last break are lines all the same.
        let (mut m, _) = at("a\nb\nc", &[[0, 0], [2, 0]]);
        keys(&mut m, "V");
        assert_eq!(m.viewer_copy().map(|(_, text)| text.to_string()), Some("a\nc\n".into()));
    }

    #[test]
    fn undo_brings_back_the_cursors_that_became_one_and_redo_where_they_ended() {
        let (mut m, id) = at("word next\n", &[[0, 0], [0, 2]]);
        keys(&mut m, "c w x escape u");
        assert_eq!(shown(&m, id), "¦wo|rd next\n");
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "i x y escape");
        let done = shown(&m, id);
        keys(&mut m, "u ctrl-r");
        assert_eq!(shown(&m, id), done);
        // One now, that went on in the step two began.
        let (mut m, id) = opened("abcdefghij", false);
        click(&mut m, id, [0, 5], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, [0, 6], Pointer::Another);
        keys(&mut m, "backspace backspace backspace");
        let done = shown(&m, id);
        keys(&mut m, "cmd-z cmd-shift-z");
        assert_eq!(shown(&m, id), done);
    }

    #[test]
    fn esc_modeless_leaves_one_with_nothing_selected() {
        let (mut m, id) = opened("ab\ncd", false);
        keys(&mut m, "alt-shift-down shift-right escape x");
        assert_eq!(shown(&m, id), "ab\ncx|d");
    }

    #[test]
    fn a_jump_to_a_mark_is_the_main_ones_and_d_to_one_each_ones() {
        let (mut m, id) = at("a\nb\nc\nd\n", &[[0, 0]]);
        keys(&mut m, "m a j j alt-shift-down ' a");
        assert_eq!(shown(&m, id), "|a\nb\n¦c\nd\n");
        // The mark's line goes with the first's: the other takes what it was to take.
        let (mut m, id) = at("1\n2\nm\n4\n5\n6\n", &[[2, 0]]);
        keys(&mut m, "m a");
        click(&mut m, id, [4, 0], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, [0, 0], Pointer::Another);
        keys(&mut m, "d ' a");
        assert_eq!(shown(&m, id), "|6\n");
    }

    #[test]
    fn a_comment_comes_back_with_its_line() {
        let (mut m, id) = at("a\nb\nc\nd\n", &[[2, 0]]);
        m.update(Action::ViewerComment { pane: id, line: 2 });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        let kept = |m: &Model| m.diff_comments.iter().map(|c| (c.rows, c.outdated)).collect::<Vec<_>>();
        assert_eq!(kept(&m), [([2, 2], false)]);
        click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, [2, 0], Pointer::Another);
        keys(&mut m, "d d");
        assert_eq!(kept(&m).iter().map(|c| c.1).collect::<Vec<_>>(), [true]);
        keys(&mut m, "u");
        assert_eq!(kept(&m), [([2, 2], false)]);
    }

    #[test]
    fn a_client_makes_no_cursor() {
        let (mut m, id) = at("a\nb\n", &[[0, 0]]);
        let click = Action::ViewerPoint { pane: id, line: 1, column: 0, pointer: Pointer::Another };
        m.update(click.sent_by(Origin::Socket));
        assert_eq!(shown(&m, id), "|a\nb\n");
    }

    /// Cursors a line apart do to each line what one alone does to it, whatever is pressed.
    /// Not in `KEYS`: what reads other lines (`>`'s indent, `2ciw`) or takes a line's break.
    #[test]
    fn each_line_is_as_one_cursor_alone_leaves_it() {
        const LINES: [&str; 4] = ["let to = foo(one);", "  so", "", "\tfn to_do(x, y) // o"];
        const KEYS: &[&str] = &[
            "h",
            "l",
            "0",
            "$",
            "^",
            "x",
            "X",
            "3 x",
            "D",
            "~",
            "3 ~",
            "r z",
            "f o",
            ";",
            "d f o",
            "c l",
            "v l ~",
            "i a b escape",
            "3 i a escape",
            "A c backspace d escape",
            "I n escape",
            "R q r backspace escape",
            "2 R w escape",
            "A c escape .",
            "I n escape 2 .",
            "g U l",
            "C k escape",
        ];
        for seed in 0..200 {
            let mut rng = crate::fuzz::Rng::new(seed);
            let run: Vec<&str> = (0..12).map(|_| KEYS[rng.below(KEYS.len())]).collect();
            let (mut m, id) = at(&(LINES.join("\n") + "\nend"), &[[0, 0], [1, 0], [2, 0], [3, 0]]);
            let mut alone: Vec<_> = LINES.iter().map(|line| at(line, &[[0, 0]])).collect();
            for (n, press) in run.iter().enumerate() {
                keys(&mut m, press);
                let each = alone.iter_mut().map(|(m, id)| {
                    keys(m, press);
                    shown(m, *id).replace('|', "¦")
                });
                let each: Vec<String> = each.collect();
                assert_eq!(shown(&m, id).replace('|', "¦"), each.join("\n") + "\nend", "seed {seed}: {:?}", &run[..=n]);
            }
        }
    }

    /// What each cursor selects, the main one's last.
    fn spans(m: &Model, id: PaneId) -> Vec<(usize, usize)> {
        m.cursor_spans(id).into_iter().map(|span| (span.start, span.end)).collect()
    }

    #[test]
    fn ctrl_n_takes_the_word_then_its_next_places_and_ctrl_x_skips_one() {
        const TEXT: &str = "tide a\ntides\ntide b\ntide c\n";
        let (mut m, id) = at(TEXT, &[[2, 2]]);
        keys(&mut m, "ctrl-n");
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(13, 17)], Some(Mode::Visual)));
        assert_eq!(m.viewer_nexts(id, 0..TEXT.len()), [0..4, 20..24], "whole words, not the one it has");
        assert!(m.viewer_goes_next(id));
        keys(&mut m, "ctrl-n ctrl-n");
        assert_eq!(spans(&m, id), [(13, 17), (20, 24), (0, 4)], "past the end, from the start");
        assert!(m.viewer_nexts(id, 0..TEXT.len()).is_empty());
        assert_eq!((m.cursor_ticks(id), m.viewer_goes_next(id)), (vec![0.5, 0.75, 0.], false));
        keys(&mut m, "ctrl-n ctrl-x");
        assert_eq!(cursors(&m, id), 3, "all taken");
        keys(&mut m, "c e b b escape");
        assert_eq!(shown(&m, id), "eb|b a\ntides\neb¦b b\neb¦b c\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), TEXT);
        // Not this one: the first stays, the next has its place.
        let (mut m, id) = at(TEXT, &[[0, 0]]);
        keys(&mut m, "ctrl-n ctrl-n ctrl-x");
        assert_eq!(spans(&m, id), [(0, 4), (20, 24)]);
        assert_eq!(m.viewer_nexts(id, 0..TEXT.len()), [13..17], "to come back to");
        keys(&mut m, "escape escape");
        assert_eq!((cursors(&m, id), m.viewer_goes_next(id)), (1, false));
        assert!(!m.next_takes(id, "ctrl-x"), "nothing to skip");
    }

    #[test]
    fn ctrl_a_and_ctrl_x_count_at_each_cursor_and_one_number_once() {
        let (mut m, id) = at("a 1\nb 9\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "ctrl-a");
        assert_eq!(shown(&m, id), "a ¦2\nb 1|0\n");
        keys(&mut m, "2 .");
        assert_eq!(shown(&m, id), "a ¦4\nb 1|2\n");
        keys(&mut m, "u u");
        assert_eq!(shown(&m, id), "¦a 1\n|b 9\n");
        // Two before the same number.
        let (mut m, id) = at("ab 5 7\n", &[[0, 0], [0, 1]]);
        keys(&mut m, "3 ctrl-x");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "ab 2 7\n");
        let (mut m, id) = at("1 5\u{301}\n", &[[0, 0], [0, 2]]);
        keys(&mut m, "ctrl-a");
        assert_eq!(shown(&m, id), "¦2 |6\u{301}\n");
        // Beside one another, whichever is the main one.
        for cursors in [[[0, 0], [0, 2]], [[0, 2], [0, 0]]] {
            let (mut m, id) = at("1-1\n", &cursors);
            keys(&mut m, "ctrl-a");
            assert_eq!(shown(&m, id).replace('¦', "|"), "|2|0\n");
            keys(&mut m, "u");
            assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "1-1\n");
        }
        // A block's column.
        let (mut m, id) = at("1 1\n1 1\n", &[[0, 2]]);
        keys(&mut m, "ctrl-v j ctrl-a");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "1 2\n1 2\n");
        // What ⌃N found: ⌃A counts there, ⌃X skips.
        let (mut m, id) = at("5 5 5\n", &[[0, 0]]);
        keys(&mut m, "ctrl-n ctrl-n ctrl-x ctrl-a");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "6 5 6\n");
    }

    #[test]
    fn ctrl_n_goes_on_from_a_selection_by_its_text() {
        let (mut m, id) = at("xab ab\nabab\n", &[[0, 1]]);
        keys(&mut m, "v l ctrl-n ctrl-n ctrl-n ctrl-n");
        assert_eq!(spans(&m, id), [(1, 3), (4, 6), (7, 9), (9, 11)], "within words too");
        // Matches over one another are one place.
        let (mut m, id) = at("aaaaa\n", &[[0, 0]]);
        keys(&mut m, "v l ctrl-n ctrl-n");
        assert_eq!(spans(&m, id), [(0, 2), (2, 4)]);
        let (mut m, id) = at("a\na\n", &[[0, 0]]);
        keys(&mut m, "V ctrl-n");
        assert_eq!((cursors(&m, id), m.viewer_mode(id)), (1, Some(Mode::VisualLine)), "not by lines");
    }

    #[test]
    fn ctrl_n_modeless_takes_the_word_a_bar_ends() {
        let (mut m, id) = opened("foo.bar foo", false);
        click(&mut m, id, [0, 3], Pointer::Down { clicks: 1, shift: false });
        keys(&mut m, "ctrl-n ctrl-n");
        assert_eq!(spans(&m, id), [(0, 3), (8, 11)]);
        keys(&mut m, "x");
        assert_eq!(shown(&m, id), "x¦.bar x|");
        // Two in one word are one; each takes its own.
        click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, [0, 3], Pointer::Another);
        click(&mut m, id, [0, 4], Pointer::Another);
        keys(&mut m, "ctrl-n");
        assert_eq!(spans(&m, id), [(0, 1), (2, 5)]);
    }

    #[test]
    fn ctrl_n_is_the_users_and_not_inserts() {
        let (mut m, id) = at("a a\n", &[[0, 0]]);
        m.update(Action::ViewerKey { key: "ctrl-n".into() }.sent_by(Origin::Socket));
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal));
        keys(&mut m, "i");
        assert!(!m.viewer_takes("ctrl-n"));
        keys(&mut m, "escape");
        // Nothing there to take.
        let (mut m, id) = at("\n\n", &[[0, 0]]);
        keys(&mut m, "ctrl-n");
        assert_eq!((cursors(&m, id), m.viewer_mode(id)), (1, Some(Mode::Normal)));
    }

    #[test]
    fn ctrl_n_goes_only_where_a_caret_can_stand() {
        // `♂` within the runner, an accent on another letter, half a CRLF, half a flag.
        for (text, vim, press) in [
            ("♂ 🏃\u{200d}♂\u{fe0f}", true, "v"),
            ("e e\u{301}", true, "v"),
            ("\u{301}\n界\u{301}", false, "shift-right"),
            ("🇸🇺 🇺🇸🇺🇸", true, "v"),
        ] {
            let (mut m, id) = opened(text, vim);
            click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
            keys(&mut m, press);
            keys(&mut m, "ctrl-n");
            assert_eq!((cursors(&m, id), m.viewer_goes_next(id)), (1, false), "{text:?}");
        }
        // An empty line again, never another line's break.
        let (mut m, id) = at("\nab\ncd\n\nef\n", &[[0, 0]]);
        keys(&mut m, "v ctrl-n ctrl-n d");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "ab\ncd\nef\n");
    }

    #[test]
    fn what_ctrl_n_found_ends_with_its_selection() {
        for again in ["escape escape 0 v l l l", "escape escape w b v e"] {
            let (mut m, id) = at("tide tides tide\n", &[[0, 0]]);
            keys(&mut m, "ctrl-n");
            assert_eq!(m.viewer_nexts(id, 0..16), [11..15]);
            keys(&mut m, again);
            assert!(!m.next_takes(id, "ctrl-x") && !m.viewer_goes_next(id), "{again}");
            keys(&mut m, "ctrl-n");
            assert_eq!(spans(&m, id), [(0, 4), (5, 9)], "the user's own: within words");
        }
        // One taken away: its place is free again, and said.
        let (mut m, id) = at("foo foo\n", &[[0, 0]]);
        keys(&mut m, "ctrl-n ctrl-n");
        assert!(!m.viewer_goes_next(id));
        click(&mut m, id, [0, 2], Pointer::Another);
        assert!(m.viewer_goes_next(id));
        assert_eq!(m.viewer_nexts(id, 0..8), [0..3]);
    }

    #[test]
    fn a_cursor_with_no_word_goes_when_another_has_one() {
        let (mut m, id) = at("foo\n\nbar\n", &[[0, 0], [2, 1], [1, 0]]);
        keys(&mut m, "ctrl-n");
        assert_eq!(spans(&m, id), [(0, 3), (5, 8)]);
        // Over `V`'s lines both keys are the editor's, and make no cursor.
        let (mut m, id) = at("a\na\n", &[[0, 0]]);
        keys(&mut m, "V");
        assert!(m.viewer_takes("ctrl-x") && m.viewer_takes("ctrl-n"));
        keys(&mut m, "ctrl-x");
        assert_eq!(cursors(&m, id), 1);
    }

    #[test]
    fn where_ctrl_n_goes_is_underlined_over_lines_and_overlaps_too() {
        let (mut m, id) = at("aaaaaaa\n", &[[0, 1]]);
        keys(&mut m, "v l ctrl-n");
        assert_eq!(m.viewer_nexts(id, 0..7), [5..7]);
        let (mut m, id) = at("a\nb\na\nb\n", &[[0, 0]]);
        keys(&mut m, "v j");
        keys(&mut m, "ctrl-n ctrl-x");
        assert_eq!(cursors(&m, id), 2);
        click(&mut m, id, [1, 0], Pointer::Another);
        assert_eq!([0..1, 2..3, 4..5].map(|row| m.viewer_nexts(id, row)), [vec![0..1], vec![2..3], vec![]]);
        // A long line's drawn part alone is gone through.
        let line = "a ".repeat(200_000);
        let (mut m, id) = at(&line, &[[0, 0]]);
        keys(&mut m, "ctrl-n");
        assert_eq!(m.viewer_nexts(id, 0..2_000).len(), 999);
    }

    #[test]
    fn ctrl_v_is_a_block_its_corner_moved_by_every_motion() {
        const TEXT: &str = "abcd\nab\n\nabcdef\n";
        let (mut m, id) = at(TEXT, &[[0, 1]]);
        keys(&mut m, "ctrl-v");
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(1, 2)], Some(Mode::VisualBlock)));
        // Over shorter lines its column is kept; one that ends before it, and an empty one, are not in it.
        keys(&mut m, "l l j");
        assert_eq!(spans(&m, id), [(1, 4), (6, 7)]);
        keys(&mut m, "j j");
        assert_eq!(spans(&m, id), [(1, 4), (6, 7), (10, 13)]);
        keys(&mut m, "$");
        assert_eq!(spans(&m, id), [(1, 4), (6, 7), (10, 15)]);
        keys(&mut m, "0 o l");
        assert_eq!(spans(&m, id), [(9, 12), (5, 7), (0, 3)], "its other corner");
        // The arrows and a page move it too; `v` and `V` make it something else, ⌃V again ends it.
        keys(&mut m, "down");
        assert_eq!(spans(&m, id), [(9, 12), (5, 7)]);
        keys(&mut m, "ctrl-d");
        assert_eq!(spans(&m, id), [(9, 12)]);
        keys(&mut m, "ctrl-v");
        assert_eq!((cursors(&m, id), m.viewer_mode(id)), (1, Some(Mode::Normal)));
        let (mut m, id) = at(TEXT, &[[0, 1]]);
        keys(&mut m, "ctrl-v j v");
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(1, 7)], Some(Mode::Visual)));
        keys(&mut m, "ctrl-v escape");
        assert_eq!((cursors(&m, id), m.viewer_mode(id)), (2, Some(Mode::Normal)), "Esc: a cursor on each");
        keys(&mut m, "escape g v");
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(1, 2), (6, 7)], Some(Mode::VisualBlock)));
    }

    #[test]
    fn a_block_types_and_deletes_on_each_of_its_lines() {
        const TEXT: &str = "one 1;\nx\ntwo 2;\nsix 6;\n";
        for (press, to) in [
            ("ctrl-v j j j l l I - escape", "¦-one 1;\n¦-x\n¦-two 2;\n|-six 6;\n"),
            ("l l ctrl-v j j j A - escape", "one¦- 1;\nx\ntwo¦- 2;\nsix|- 6;\n"),
            ("ctrl-v 3 j $ A / escape", "one 1;¦/\nx¦/\ntwo 2;¦/\nsix 6;|/\n"),
            ("ctrl-v 3 j l l d", "¦ 1;\n¦\n¦ 2;\n| 6;\n"),
            ("4 l ctrl-v 3 j c 0 escape", "one ¦0;\nx\ntwo ¦0;\nsix |0;\n"),
            ("4 l ctrl-v 3 j D", "one¦ \nx\ntwo¦ \nsix| \n"),
            ("ctrl-v 2 j r #", "¦#ne 1;\n¦#\n|#wo 2;\nsix 6;\n"),
            ("ctrl-v 2 j J", "one 1; x| two 2;\nsix 6;\n"),
            ("3 l ctrl-v 2 j X", "|six 6;\n"),
            ("ctrl-v 2 j l l y P", "on¦eone 1;\n¦xx\ntw|otwo 2;\nsix 6;\n"),
        ] {
            let (mut m, id) = at(TEXT, &[[0, 0]]);
            keys(&mut m, press);
            assert_eq!(shown(&m, id), to, "{press}");
            keys(&mut m, "u");
            assert_eq!(shown(&m, id).replace(['|', '¦'], ""), TEXT, "one step: {press}");
        }
        // `.` types it again at each.
        let (mut m, id) = at("a\nb\n", &[[0, 0]]);
        keys(&mut m, "ctrl-v j I - escape .");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "--a\n--b\n");
    }

    #[test]
    fn visual_lines_i_and_a_type_at_each_that_has_text() {
        const TEXT: &str = "  one\n\n  two\nsix\n";
        let (mut m, id) = at(TEXT, &[[0, 3]]);
        keys(&mut m, "V 3 j I - escape");
        assert_eq!(shown(&m, id), "  ¦-one\n\n  ¦-two\n|-six\n");
        let (mut m, id) = at(TEXT, &[[3, 0]]);
        keys(&mut m, "V 3 k A ; escape");
        assert_eq!(shown(&m, id), "  one¦;\n\n  two¦;\nsix|;\n");
        // By characters: at the selection's ends.
        let (mut m, id) = at("abcd\n", &[[0, 1]]);
        keys(&mut m, "v l A ) escape 0 l v l I ( escape");
        assert_eq!(shown(&m, id), "a|(bc)d\n");
        let (mut m, id) = at("\n\n", &[[0, 0]]);
        keys(&mut m, "V j I x escape");
        assert_eq!(shown(&m, id), "¦x\n|x\n", "none has text: each");
    }

    #[test]
    fn an_option_drag_makes_a_column() {
        const TEXT: &str = "abcdef\nab\nabcdef\n";
        let (mut m, id) = at(TEXT, &[[2, 5]]);
        click(&mut m, id, [0, 3], Pointer::Another);
        click(&mut m, id, [0, 4], Pointer::Column);
        assert_eq!(cursors(&m, id), 2, "a click's tremble");
        click(&mut m, id, [2, 3], Pointer::Column);
        assert_eq!((shown(&m, id), m.viewer_mode(id)), ("abc¦def\nab\nabc|def\n".into(), Some(Mode::Normal)));
        click(&mut m, id, [2, 5], Pointer::Column);
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(3, 5), (13, 15)], Some(Mode::Visual)));
        // Over the short line, its columns past the end: the others keep theirs.
        click(&mut m, id, [1, 5], Pointer::Column);
        assert_eq!(spans(&m, id), [(3, 5)]);
        // Bars, up from below: one may be past the last character.
        let (mut m, id) = opened(TEXT, false);
        click(&mut m, id, [2, 2], Pointer::Another);
        click(&mut m, id, [0, 2], Pointer::Column);
        keys(&mut m, "x");
        assert_eq!(shown(&m, id), "abx|cdef\nabx¦\nabx¦cdef\n");
        click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
        m.update(
            Action::ViewerPoint { pane: id, line: 2, column: 0, pointer: Pointer::Column }.sent_by(Origin::Socket),
        );
        assert_eq!(cursors(&m, id), 1, "the user's alone");
    }

    #[test]
    fn a_block_or_a_column_too_tall_is_refused() {
        let (mut m, id) = at(&"tide\n".repeat(MOST + 1), &[[0, 0]]);
        let said = |effects: &[Effect]| effects.contains(&Effect::Notice { text: TOO_MANY.into() });
        keys(&mut m, "ctrl-v j");
        let effects = keys(&mut m, "G");
        assert!(said(&effects), "{effects:?}");
        assert_eq!((spans(&m, id), m.viewer_mode(id)), (vec![(0, 1), (5, 6)], Some(Mode::VisualBlock)), "as it was");
        keys(&mut m, "escape escape g g V G");
        let effects = keys(&mut m, "I");
        assert!(said(&effects), "{effects:?}");
        assert_eq!((spans(&m, id).len(), m.viewer_mode(id)), (1, Some(Mode::VisualLine)), "as it was");
        keys(&mut m, "escape g g j ctrl-v G");
        assert_eq!(cursors(&m, id), MOST, "as many as may be");
        keys(&mut m, "escape escape g g V G ctrl-v");
        assert_eq!((cursors(&m, id), m.viewer_mode(id)), (1, Some(Mode::VisualBlock)));
    }

    #[test]
    fn a_blocks_edges_hold_whichever_way_it_was_made() {
        for (text, press, to) in [
            // From right to left: from its left edge.
            ("abcdef\nabcdef", "3 l ctrl-v j h h D", "¦a\n|a"),
            ("abcdef\nabcdef", "4 l ctrl-v j h h C - escape", "ab¦-\nab|-"),
            // `o` over a line too short for the corner.
            ("abcd\nx\nabcd", "3 l ctrl-v j o d", "ab|c\nx\nabcd"),
            ("abcd\nx\nabcd", "3 l ctrl-v j o o j d", "ab¦c\nx\nab|c"),
            // Text objects move a corner.
            ("one abc\ntwo def", "ctrl-v i w j d", "¦ abc\n| def"),
            ("abc def\nxyz", "ctrl-v j i w d", "¦ def\n|"),
            // Empty lines have nothing of it, their breaks least.
            ("\n\nabc", "ctrl-v j d", "|\n\nabc"),
            ("\n\nabc", "ctrl-v j j d", "\n\n|bc"),
            // `.` after `D` goes to the line's own end.
            ("aXX\naXX\naYYYY\naYYYY", "l ctrl-v j D escape j j l .", "a\na\naYYYY\n|a"),
        ] {
            let (mut m, id) = at(text, &[[0, 0]]);
            keys(&mut m, press);
            let now = shown(&m, id);
            if press.ends_with('.') || text.starts_with('\n') {
                assert_eq!(now.replace(['|', '¦'], ""), to.replace(['|', '¦'], ""), "{press}");
            } else {
                assert_eq!(now, to, "{press}");
            }
        }
    }

    #[test]
    fn a_block_follows_all_that_moves_its_caret() {
        const TEXT: &str = "abcd\nabcd\nabcd\nabcd\n";
        // ⌘A: every line. ⇧-click: its corner.
        let (mut m, id) = at(TEXT, &[[0, 1]]);
        keys(&mut m, "ctrl-v j cmd-a");
        assert_eq!((m.viewer_mode(id), cursors(&m, id)), (Some(Mode::VisualLine), 1));
        keys(&mut m, "escape g g l ctrl-v j");
        click(&mut m, id, [2, 3], Pointer::Down { clicks: 1, shift: true });
        assert_eq!(m.viewer_mode(id), Some(Mode::VisualBlock));
        assert_eq!(spans(&m, id).len(), 3);
        keys(&mut m, "j");
        assert_eq!(spans(&m, id).len(), 4, "from there");
        // ⌥⇧↓: one more beside them.
        keys(&mut m, "escape escape g g ctrl-v j alt-shift-down");
        assert_eq!(cursors(&m, id), 3);
        // Read again from disk, shorter.
        keys(&mut m, "escape escape g g 3 l ctrl-v 3 j");
        let file = m.viewer(id).and_then(|view| view.file.clone()).unwrap_or_default();
        m.viewer_text(id, &file, &file, "é", Some([9, 9, 9]));
        assert_eq!(m.doc(id).map(|doc| doc.buffer.text()), Some("é"));
        m.settle_cursors();
        for key in ["o", "j", "k", "l", "o", "d"] {
            keys(&mut m, key);
        }
    }

    #[test]
    fn a_column_goes_back_with_the_pointer_and_takes_no_line_break() {
        let (mut m, id) = at("abc\n\ndef\n", &[[2, 0]]);
        click(&mut m, id, [0, 0], Pointer::Another);
        click(&mut m, id, [2, 2], Pointer::Column);
        keys(&mut m, "d");
        assert_eq!(shown(&m, id), "¦c\n\n|f\n");
        // Pressed past the last character: each line's last.
        let (mut m, id) = at("abc\nabc\nabc\n", &[[2, 0]]);
        click(&mut m, id, [0, 3], Pointer::Another);
        click(&mut m, id, [2, 3], Pointer::Column);
        assert_eq!(shown(&m, id), "ab¦c\nab¦c\nab|c\n");
        // Back where it began: one.
        click(&mut m, id, [0, 3], Pointer::Column);
        assert_eq!(shown(&m, id), "ab|c\nabc\nabc\n");
        // Past every line's end: one, where the pointer is.
        click(&mut m, id, [1, 9], Pointer::Another);
        click(&mut m, id, [2, 8], Pointer::Column);
        assert_eq!(shown(&m, id), "abc\nabc\nab|c\n");
    }

    #[test]
    fn a_blocks_corner_moved_by_a_wrapped_lines_row_is_where_it_went() {
        let (mut m, id) = at("one two three four\nx\n", &[[0, 1]]);
        let wraps = vec![crate::wraps::Wrap { line: 0, starts: vec![8, 14], indent: 0 }];
        m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited: false }.sent_by(Origin::System));
        keys(&mut m, "ctrl-v down");
        assert_eq!(spans(&m, id), [(1, 10)]);
    }
}
