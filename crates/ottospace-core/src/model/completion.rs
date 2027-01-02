//! The completion list (`language`): what a server offers at the caret, narrowed as the word is typed on, and one
//! taken. Asked for by ⌃Space, or as a word is begun (`completion_typed`); its question is `language`'s, as the hover's is.

use super::editing::Run;
use super::language::{Edit, Hover, Shows, Spot, Step, Want, units_in};
use super::vim_repeat::Typed;
use super::{Effect, Model, PaneId};
use crate::caret::{self, By, EditKey};
use crate::complete;
use crate::snippet::{Stop, laid};
use crate::vim_edit::Mode;
use std::hash::{DefaultHasher, Hash, Hasher};
use unicode_segmentation::UnicodeSegmentation;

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
    /// How much after the caret it takes, counted as `from`: the rest of a string.
    pub past: u32,
    /// Taking it changes the file elsewhere too, e.g. imports it: its number in the answer, by which that is asked.
    pub adds: Option<usize>,
    /// The places in `text` to fill in (`snippet::parse`): none for a plain word.
    pub stops: Vec<Stop>,
    /// What else it changes, all before its word: made with it.
    pub edits: Vec<Edit>,
}

/// The word a list is for: where it starts, and a hash of the text around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Word {
    start: usize,
    around: u64,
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
    /// All of it is typed: `a` of TypeScript's `?.a` too.
    done: bool,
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
pub(super) fn names(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '#')
}

/// Where the name at the end of `text` starts.
pub(super) fn name_start(text: &str) -> usize {
    // By its first character: `é` may be two.
    let letters = text.grapheme_indices(true).rev().take_while(|(_, letter)| letter.starts_with(names));
    letters.last().map_or(text.len(), |(at, _)| at)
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

    /// The word viewer `pane`'s caret is at the end of; empty after e.g. a `.`.
    pub(super) fn word_at(&self, pane: PaneId) -> Option<Word> {
        let (before, after) = self.doc(pane)?.buffer.text().split_at(self.viewer(pane)?.caret.as_ref()?.head);
        let start = name_start(before);
        let mut around = DefaultHasher::new();
        (&before[..start], after).hash(&mut around);
        Some(Word { start, around: around.finish() })
    }

    /// `hover`'s word is still being typed, and nothing else in its file changed.
    pub(super) fn word_goes_on(&self, hover: &Hover) -> bool {
        let shows = match hover.shows {
            Shows::Waiting => true,
            // One that came by itself is only hidden: ⌫ brings it back.
            Shows::Offers(_) => hover.quiet || self.completions().is_some(),
            // Its question too: a ↵ typed is no answer to it.
            _ => false,
        };
        shows && self.word_at(hover.pane) == hover.word && !(hover.quiet && self.word_gone(hover))
    }

    /// No letter of `hover`'s word is left, and it is not one after a `.`: the next letter begins another.
    fn word_gone(&self, hover: &Hover) -> bool {
        let head = self.viewer(hover.pane).and_then(|view| view.caret.as_ref()).map(|caret| caret.head);
        let before = self.doc(hover.pane).zip(head).and_then(|(doc, head)| doc.buffer.text().get(..head));
        before.is_none_or(|before| hover.word.is_some_and(|word| word.start == before.len()) && !before.ends_with('.'))
    }

    /// The list on show, the best match first. None: no list, or nothing offered matches.
    pub fn completions(&self) -> Option<Listed<'_>> {
        let hover = self.language.hover.as_ref()?;
        let (Shows::Offers(offers), Some(word)) = (&hover.shows, hover.word) else { return None };
        let head = self.viewer(hover.pane)?.caret.as_ref()?.head;
        let buffer = &self.doc(hover.pane)?.buffer;
        let typed = buffer.text().get(word.start..head)?;
        // One that came by itself offers no `answer` to an `n`: its first letter is typed.
        let first = |text: &str| text.chars().flat_map(char::to_lowercase).next();
        // Thousands of imports have one place: it is found once.
        let mut last: Option<(&Spot, usize)> = None;
        let found = offers.iter().enumerate().filter_map(|(index, offer)| {
            // On the word's own line, or a server took text the user does not see go.
            let from = offer.from.as_ref().map(|spot| {
                let byte = last.filter(|(of, _)| *of == spot).map_or_else(|| spot.byte(buffer), |(_, byte)| byte);
                last = Some((spot, byte));
                byte
            });
            let from = from.filter(|from| *from <= word.start && buffer.line_of(*from) == buffer.line_of(head));
            let from = from.unwrap_or(word.start);
            let whole = &buffer.text()[from..head];
            let begun = || first(typed) == first(&offer.label) || offer.filter.starts_with(whole);
            if hover.quiet && !typed.is_empty() && !begun() {
                return None;
            }
            let (rank, matched) = complete::matching(whole, &offer.filter)?;
            let label = |typed| complete::matching(typed, &offer.label).map(|(_, matched)| matched);
            let matched = match offer.label == offer.filter {
                true => matched,
                false => label(whole).or_else(|| label(typed)).unwrap_or_default(),
            };
            // All of it typed first, then as it was typed, its case too, then what is in scope.
            let order = (offer.filter != whole, rank, !offer.filter.starts_with(whole), offer.adds.is_some());
            let done = offer.text == whole || offer.label == typed || !offer.stops.is_empty() && offer.filter == whole;
            Some((order, Row { offer, index, from, matched, done }))
        });
        let mut found: Vec<_> = found.collect();
        found.sort_by_key(|(order, _)| *order);
        let rows: Vec<Row> = found.into_iter().map(|(_, row)| row).collect();
        let moved = hover.moved.and_then(|moved| rows.iter().position(|row| row.index == moved));
        (!rows.is_empty()).then(|| Listed { rows, selected: moved.unwrap_or(0), typed })
    }

    /// `text` was typed in viewer `pane`: a word it begins, or a `.`, is asked about by itself, of a server that is
    /// ready. Nothing is said until there is something to offer.
    pub(super) fn completion_typed(&mut self, pane: PaneId, text: &str, effects: &mut Vec<Effect>) {
        let asks = self.language.suggests && self.by_user && self.completes(pane);
        if !asks || !self.language_file(pane).is_some_and(|file| self.language_ready(&file)) {
            return;
        }
        let Some((caret, doc)) = self.viewer(pane).and_then(|view| view.caret.as_ref()).zip(self.doc(pane)) else {
            return;
        };
        let (before, after) = doc.buffer.text().split_at(caret.head);
        let Some(was) = before.strip_suffix(text) else { return };
        let begins = match text {
            // Not `...`.
            "." => !was.ends_with('.'),
            _ => text.starts_with(names) && !text.starts_with(char::is_numeric) && name_start(before) == was.len(),
        };
        // A `.`'s list goes on with the word after it.
        let listed = self.language.hover.as_ref().is_some_and(|hover| self.word_goes_on(hover));
        // Nor of the word after a `.` whose list was closed.
        let closed = |(of, word)| of == pane && self.word_at(pane) == Some(word);
        if begins && !listed && !after.starts_with(names) && (text == "." || !self.language.closed.is_some_and(closed))
        {
            self.hover_ask(Want::Completion, effects);
            self.language.hover.iter_mut().for_each(|hover| hover.quiet = true);
        }
    }

    /// What `key` does to the list on show.
    pub(super) fn completion_key(&self, key: &str) -> Option<Step> {
        let list = self.completions()?;
        let row = list.selected;
        // One that came by itself leaves ↵ a line break until something is typed that it would finish.
        // So too ⇥ with a stop to go to.
        let hover = self.language.hover.as_ref().filter(|hover| hover.quiet && hover.moved.is_none());
        let leaves = |hover: &Hover| key == "enter" || key == "tab" && self.stops_in(hover.pane);
        if hover.is_some_and(leaves) && (list.typed.is_empty() || list.rows[row].done) {
            return None;
        }
        Some(match key {
            "up" | "ctrl-p" => Step::Move { delta: -1 },
            "down" | "ctrl-n" => Step::Move { delta: 1 },
            "enter" | "tab" => Step::Take { row },
            _ => return None,
        })
    }

    pub(super) fn completion_move(&mut self, delta: i32) {
        let Some(list) = self.completions() else { return };
        let to = complete::moved(Some(list.selected), delta, list.rows.len());
        let index = to.map(|to| list.rows[to].index);
        if let Some(hover) = &mut self.language.hover {
            hover.moved = index;
        }
    }

    /// Row `row` in the word's place, one undo step, the caret at its first stop; vim's `.` types it again.
    pub(super) fn completion_take(&mut self, row: usize, effects: &mut Vec<Effect>) {
        let Some(row) = self.completions().and_then(|list| list.rows.into_iter().nth(row)) else { return };
        let (from, past, adds) = (row.from, row.offer.past as usize, row.offer.adds);
        let Offer { text, stops, edits, .. } = row.offer.clone();
        let utf16 = row.offer.from.as_ref().is_some_and(|spot| spot.utf16);
        let Some(hover) = self.language.hover.take() else { return };
        let (pane, head) = (hover.pane, hover.byte());
        let Some(buffer) = self.doc(pane).map(|doc| &doc.buffer) else { return };
        let line = buffer.line_of(head);
        let rest = buffer.line(line).get(head - buffer.line_start(line)..).unwrap_or("");
        let after = &rest[..rest.floor_char_boundary(units_in(rest, past, utf16))];
        let (to, letters) = (head + after.len(), after.graphemes(true).count());
        let (text, stops) = laid(&text, &stops, &caret::newline(buffer, from), caret::indent(buffer));
        for _ in 0..letters {
            self.vim_typed(pane, Typed::Key(EditKey::Delete { back: false, by: By::Char }));
        }
        self.vim_typed_over(pane, &(from..head), &text);
        self.change(pane, from..to, &text, Run::Alone, false, effects);
        // A plain word at a stop of another snippet leaves that as it is.
        let fills = !stops.is_empty();
        // What is typed before the first is still there once the others are filled in.
        let name = stops.first().map(|(_, at)| at.start).filter(|at| *at > 0).unwrap_or(text.len());
        if fills {
            self.stops_begin(pane, &hover.file, from, stops);
        }
        match adds {
            Some(item) => self.addition_ask(hover, from, text[..name].into(), item, effects),
            None if !edits.is_empty() => self.addition_known(hover, from, text, edits, effects),
            None => {}
        }
        if fills {
            self.stop_first(effects);
        }
    }

    /// Esc: the list, or its question, goes. One that came after a `.` stays away as the word there is typed.
    pub(super) fn hover_close(&mut self) {
        let Some(hover) = self.language.hover.take().filter(|hover| hover.quiet) else { return };
        let head = self.viewer(hover.pane).and_then(|view| view.caret.as_ref()).map(|caret| caret.head);
        self.language.closed = hover.word.filter(|word| Some(word.start) == head).map(|word| (hover.pane, word));
    }

    /// The answer to a `Want::Completion`.
    pub(super) fn completion_offered(&mut self, ask: u64, said: Result<Vec<Offer>, String>) {
        let asked = |hover: &&mut Hover| hover.ask == ask && hover.shows == Shows::Waiting;
        let Some(hover) = self.language.hover.as_mut().filter(asked) else { return };
        hover.shows = said.map_or_else(Shows::Failed, Shows::Offers);
        // One that came by itself is only hidden: ⌫ may bring it back.
        let empty = matches!(hover.shows, Shows::Offers(_)) && self.completions().is_none();
        if let Some(hover) = self.language.hover.as_mut().filter(|hover| empty && !hover.quiet) {
            hover.shows = Shows::Nothing;
        }
    }
}
