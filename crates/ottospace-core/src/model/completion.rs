//! The completion list (`language`): what a server offers at the caret, narrowed as the word is typed on, and one
//! taken. Asked for by ⌃Space alone; its question is `language`'s, as the hover's is.

use super::editing::Run;
use super::language::{Hover, Shows, Spot, Step, Want};
use super::{Effect, Model, PaneId};
use crate::buffer::Buffer;
use crate::complete;
use crate::vim_edit::Mode;

/// What a server offers for the word at the caret, the likelier first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// As drawn, e.g. `readTable`.
    pub label: String,
    /// What it is, e.g. `function`.
    pub kind: &'static str,
    pub detail: String,
    /// What is typed is matched with this.
    pub filter: String,
    /// What taking it types.
    pub text: String,
    /// Where that goes from, if not the word's start: TypeScript's `?.a` takes the `.` too.
    pub from: Option<Spot>,
}

/// The word a list is for: where it starts, and how much text follows the caret.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Word {
    start: usize,
    after: usize,
}

/// One row of the list on show.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<'a> {
    pub offer: &'a Offer,
    /// Its number among those offered.
    index: usize,
    /// The bytes taking it replaces, from here to the caret.
    from: usize,
    /// The characters of its label that match what is typed.
    pub matched: Vec<usize>,
}

/// The list on show: never empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed<'a> {
    pub rows: Vec<Row<'a>>,
    pub selected: usize,
    /// How much of the word is typed.
    pub typed: &'a str,
}

/// A character of a name in TypeScript: `$`, and `#` of a private one, too.
fn names(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '#')
}

impl Word {
    /// The one that ends at byte `head`; empty after e.g. a `.`.
    fn at(buffer: &Buffer, head: usize) -> Self {
        let before = &buffer.text()[..head];
        Word { start: before.trim_end_matches(names).len(), after: buffer.text().len() - head }
    }
}

impl Model {
    /// Text is typed in viewer `pane`, at one caret: a list may be asked for.
    pub(super) fn completes(&self, pane: PaneId) -> bool {
        let Some((view, caret)) = self.viewer(pane).and_then(|view| Some((view, view.caret.as_ref()?))) else {
            return false;
        };
        let types = self.viewer_mode(pane).is_none_or(|mode| mode == Mode::Insert);
        types && view.cursors.is_empty() && caret.anchor == caret.head && caret.marked.is_none()
    }

    /// The word viewer `pane`'s caret is at the end of.
    pub(super) fn word_at(&self, pane: PaneId) -> Option<Word> {
        let head = self.viewer(pane)?.caret.as_ref()?.head;
        Some(Word::at(&self.doc(pane)?.buffer, head))
    }

    /// `hover`'s word is still being typed, and nothing else in its file changed.
    pub(super) fn word_goes_on(&self, hover: &Hover) -> bool {
        let waits = matches!(hover.shows, Shows::Placing | Shows::Trust { .. } | Shows::Waiting | Shows::Offers(_));
        let same = self.completes(hover.pane) && self.word_at(hover.pane) == hover.word;
        waits && same && (!matches!(hover.shows, Shows::Offers(_)) || self.completions().is_some())
    }

    /// The list on show, the best match first. None: no list, or nothing offered matches.
    pub fn completions(&self) -> Option<Listed<'_>> {
        let hover = self.language.hover.as_ref()?;
        let (Shows::Offers(offers), Some(word)) = (&hover.shows, hover.word) else { return None };
        let head = self.viewer(hover.pane)?.caret.as_ref()?.head;
        let buffer = &self.doc(hover.pane)?.buffer;
        let typed = buffer.text().get(word.start..head)?;
        let row = |(index, offer): (usize, &'_ Offer)| {
            // On the word's own line, or a server took text the user does not see go.
            let from = offer.from.as_ref().map(|spot| spot.byte(buffer));
            let from = from.filter(|from| *from <= word.start && buffer.line_of(*from) == buffer.line_of(head));
            let from = from.unwrap_or(word.start);
            let whole = &buffer.text()[from..head];
            let (rank, _) = complete::matching(whole, &offer.filter)?;
            let label = |typed| complete::matching(typed, &offer.label).map(|(_, matched)| matched);
            let matched = label(whole).or_else(|| label(typed)).unwrap_or_default();
            // All of it typed first, then as it was typed, its case too.
            let order = (offer.filter != whole, rank, !offer.filter.starts_with(whole));
            Some((order, (index, from, matched)))
        };
        let mut found: Vec<_> = offers.iter().enumerate().filter_map(row).collect();
        found.sort_by_key(|(order, _)| *order);
        let rows: Vec<Row> = (found.into_iter())
            .map(|(_, (index, from, matched))| Row { offer: &offers[index], index, from, matched })
            .collect();
        let moved = hover.moved.and_then(|moved| rows.iter().position(|row| row.index == moved));
        (!rows.is_empty()).then(|| Listed { rows, selected: moved.unwrap_or(0), typed })
    }

    /// What `key` does to the list on show.
    pub(super) fn completion_key(&self, key: &str) -> Option<Step> {
        let step = match key {
            "up" | "ctrl-p" => Step::Move { delta: -1 },
            "down" | "ctrl-n" => Step::Move { delta: 1 },
            "enter" | "tab" => Step::Take { row: self.completions()?.selected },
            _ => return None,
        };
        self.completions().map(|_| step)
    }

    pub(super) fn completion_move(&mut self, delta: i32) {
        let Some(list) = self.completions() else { return };
        let to = complete::moved(Some(list.selected), delta, list.rows.len());
        let index = to.map(|to| list.rows[to].index);
        if let Some(hover) = &mut self.language.hover {
            hover.moved = index;
        }
    }

    /// Row `row` in the word's place, one undo step; vim's `.` types it again.
    pub(super) fn completion_take(&mut self, row: usize, effects: &mut Vec<Effect>) {
        let Some(row) = self.completions().and_then(|list| list.rows.into_iter().nth(row)) else { return };
        let (from, text) = (row.from, row.offer.text.clone());
        let Some(pane) = self.language.hover.take().map(|hover| hover.pane) else { return };
        let Some(head) = self.viewer(pane).and_then(|view| view.caret.as_ref()).map(|caret| caret.head) else { return };
        self.vim_typed_over(pane, &(from..head), &text);
        self.change(pane, from..head, &text, Run::Alone, false, effects);
    }

    /// The answer to a `Want::Completion`.
    pub(super) fn completion_offered(&mut self, ask: u64, said: Result<Vec<Offer>, String>) {
        let asked =
            |hover: &&mut Hover| hover.ask == ask && hover.shows == Shows::Waiting && hover.want == Want::Completion;
        let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
        hover.shows = said.map_or_else(Shows::Failed, Shows::Offers);
        let empty = matches!(hover.shows, Shows::Offers(_)) && self.completions().is_none();
        if let Some(hover) = self.language.hover.as_mut().filter(|_| empty) {
            hover.shows = Shows::Nothing;
        }
    }
}
