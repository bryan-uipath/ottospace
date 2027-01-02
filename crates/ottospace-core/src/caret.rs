//! The editor's caret and selection in a file's `Buffer`: where a key, a click or
//! a drag puts them, and what an editing key takes away or puts in. Offsets are bytes on grapheme
//! boundaries; a line's own moves reuse `edit`'s. Design: `docs/ai/editor/plan.md`.

use std::ops::Range;

use serde::{Serialize, Serializer};
use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::{Buffer, Splice};
use crate::edit::{self, Motion};

/// Where a key moves the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Top,
    Bottom,
}

/// The pointer over a line: pressed (`clicks`: 2 a word, 3 the line; `shift` extends), moved
/// while pressed, or let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    Down {
        clicks: u8,
        shift: bool,
    },
    Drag,
    Up,
    /// ⌥ click: one more cursor there, or one fewer.
    Another,
    /// A drag from it: a cursor on each line, from its column to this one's. Bytes past the line's end are
    /// columns past it.
    Column,
}

/// Text into the focused editable viewer, the user's: typed or the input method's,
/// its marked text ended, or a paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// `text` over `over` (bytes; none: the marked text, else the selection). `mark`: it stays
    /// marked, an input method's composition.
    Type {
        text: String,
        over: Option<[usize; 2]>,
        mark: bool,
    },
    Unmark,
    Paste {
        text: String,
    },
}

/// A file's stamp as the shell found it: modified (ns), size, inode. None: no file there.
pub type Stamp = Option<[u64; 3]>;

/// What the shell's write of a save did (`Action::ViewerSaved`).
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    /// Written; the file now has `stamp`.
    Written {
        stamp: Stamp,
    },
    /// Nothing written: the file was not as last read, it has `stamp` now.
    Changed {
        stamp: Stamp,
    },
    /// Written, but over a write made between the check and the rename: `theirs`, its bytes.
    Displaced {
        theirs: std::sync::Arc<str>,
        stamp: Stamp,
    },
    Failed {
        why: String,
    },
}

/// Why a viewer's foot asks: Keep mine, Take theirs (or Show diff).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    /// The file changed on disk under unsaved changes, or a save found it changed.
    Changed,
    /// A save wrote over a write made in the same instant: ours is on disk, theirs is kept.
    Displaced,
}

/// The user's answer to a conflict's foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mine,
    Theirs,
    Diff,
}

/// What an editing key does (`edit_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    /// ⌫ (`back`) or ⌦, by a character, a word (⌥) or to the line's edge (⌘).
    Delete {
        back: bool,
        by: By,
    },
    Newline,
    Tab,
    Cut,
    Undo,
    Redo,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Char,
    Word,
    Line,
}

/// `key` as the shell names it (`alt-backspace`, `cmd-shift-z`): what it does in an editable
/// viewer. macOS's keys: ⌥ a word, ⌘ the line; ⌃W a word back.
pub fn edit_key(key: &str) -> Option<EditKey> {
    let delete = |back, by| Some(EditKey::Delete { back, by });
    match key {
        "backspace" | "shift-backspace" => delete(true, By::Char),
        "alt-backspace" | "ctrl-w" => delete(true, By::Word),
        "cmd-backspace" => delete(true, By::Line),
        "delete" => delete(false, By::Char),
        "alt-delete" => delete(false, By::Word),
        "cmd-delete" => delete(false, By::Line),
        "enter" | "shift-enter" => Some(EditKey::Newline),
        "tab" => Some(EditKey::Tab),
        "cmd-x" => Some(EditKey::Cut),
        "cmd-z" => Some(EditKey::Undo),
        "cmd-shift-z" => Some(EditKey::Redo),
        "cmd-s" => Some(EditKey::Save),
        _ => None,
    }
}

/// The selection's fixed end and the caret. Equal: no selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub anchor: usize,
    pub head: usize,
    /// The column (graphemes) ↑ and ↓ keep across a shorter line.
    pub(crate) goal: Option<usize>,
    /// What the last press selected and its clicks: a drag extends from it by that unit.
    pressed: Option<(Range<usize>, u8)>,
    /// The input method's text being composed, in the buffer already: drawn underlined.
    pub marked: Option<Range<usize>>,
}

/// In the state: `cursor`, the caret's byte; `selection`, `[anchor, head]` while not empty.
impl Serialize for Caret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(None)?;
        map.serialize_entry("cursor", &self.head)?;
        if self.anchor != self.head {
            map.serialize_entry("selection", &[self.anchor, self.head])?;
        }
        map.end()
    }
}

/// `key` as the shell names an arrow with its modifiers (`shift-alt-left`, `cmd-down`): its move,
/// and whether Shift extends the selection. macOS's: ⌥ a word, ⌘ the line's end or the file's.
pub fn key_move(key: &str) -> Option<(Move, bool)> {
    let (mut cmd, mut alt, mut shift, mut rest) = (false, false, false, key);
    loop {
        if let Some(r) = rest.strip_prefix("cmd-") {
            (cmd, rest) = (true, r);
        } else if let Some(r) = rest.strip_prefix("alt-") {
            (alt, rest) = (true, r);
        } else if let Some(r) = rest.strip_prefix("shift-") {
            (shift, rest) = (true, r);
        } else {
            break;
        }
    }
    let to = match (rest, cmd, alt) {
        ("left", true, _) => Move::LineStart,
        ("right", true, _) => Move::LineEnd,
        ("up", true, _) => Move::Top,
        ("down", true, _) => Move::Bottom,
        ("left", _, true) => Move::WordLeft,
        ("right", _, true) => Move::WordRight,
        ("left", ..) => Move::Left,
        ("right", ..) => Move::Right,
        ("up", ..) => Move::Up,
        ("down", ..) => Move::Down,
        _ => return None,
    };
    Some((to, shift))
}

impl Caret {
    pub fn at(byte: usize) -> Self {
        Caret { anchor: byte, head: byte, ..Caret::default() }
    }

    /// From `anchor` to `head`, the column ↑↓ keep (`goal`).
    pub(crate) fn span(anchor: usize, head: usize, goal: Option<usize>) -> Self {
        Caret { anchor, head, goal, ..Caret::default() }
    }

    /// From its first byte to its last.
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Kept within `buffer` after it was read again: both ends cut to its text and snapped.
    pub fn within(&self, buffer: &Buffer) -> Caret {
        Caret { anchor: buffer.snap(self.anchor), head: buffer.snap(self.head), ..Caret::default() }
    }

    /// Another pane's caret after `splices` changed their shared `buffer`: an end before a change
    /// stays, one after it moves with it, one inside a span replaced stays within what took its
    /// place. Snapped to whole graphemes; its column for ↑↓ kept.
    pub fn shifted(&self, splices: &[Splice], buffer: &Buffer) -> Caret {
        self.shifted_by(&shift(splices, buffer))
    }

    /// As `shifted`, by a `shift` made once for many.
    pub(crate) fn shifted_by(&self, shift: &impl Fn(usize) -> usize) -> Caret {
        let marked = self.marked.as_ref().map(|r| shift(r.start)..shift(r.end)).filter(|r| !r.is_empty());
        Caret { anchor: shift(self.anchor), head: shift(self.head), goal: self.goal, pressed: None, marked }
    }

    /// The whole text selected, the caret at its end.
    pub fn all(buffer: &Buffer) -> Caret {
        Caret { anchor: 0, head: buffer.text().len(), ..Caret::default() }
    }

    /// After a key's move. Without `extend` an arrow ← or → over a selection first collapses it
    /// to that side.
    pub fn moved(&self, buffer: &Buffer, to: Move, extend: bool) -> Caret {
        let selection = self.selection();
        let line = buffer.line_of(self.head);
        let mut goal = None;
        let head = match to {
            Move::Left if !extend && !selection.is_empty() => selection.start,
            Move::Right if !extend && !selection.is_empty() => selection.end,
            Move::Left | Move::Right | Move::WordLeft | Move::WordRight => step(buffer, self.head, to),
            Move::Up | Move::Down => {
                let want = self.goal.unwrap_or_else(|| column(buffer, self.head));
                goal = Some(want);
                match to {
                    Move::Up if line == 0 => 0,
                    Move::Down if line + 1 >= buffer.lines() => buffer.text().len(),
                    _ => at_column(buffer, if to == Move::Up { line - 1 } else { line + 1 }, want),
                }
            }
            Move::LineStart => buffer.line_start(line),
            Move::LineEnd => buffer.line_start(line) + buffer.line(line).len(),
            Move::Top => 0,
            Move::Bottom => buffer.text().len(),
        };
        let anchor = if extend { self.anchor } else { head };
        Caret { anchor, head, goal, ..Caret::default() }
    }

    /// Moved to `line` (a page's move: the view moved, the caret with it), its column kept as ↑↓
    /// keep it, the selection gone.
    pub fn paged(&self, buffer: &Buffer, line: usize) -> Caret {
        let want = self.goal.unwrap_or_else(|| column(buffer, self.head));
        let head = at_column(buffer, line.min(buffer.lines() - 1), want);
        Caret { goal: Some(want), ..Caret::at(head) }
    }

    /// A press of `clicks` at byte `at`: 1 puts the caret there, 2 selects the word, 3 the line.
    /// `shift` extends the selection to it instead.
    pub fn click(&self, buffer: &Buffer, at: usize, clicks: u8, shift: bool) -> Caret {
        let at = buffer.snap(at);
        if shift {
            return Caret {
                anchor: self.anchor,
                head: at,
                pressed: Some((self.anchor..self.anchor, 1)),
                ..Caret::default()
            };
        }
        let unit = unit(buffer, at, clicks);
        Caret { anchor: unit.start, head: unit.end, pressed: Some((unit, clicks)), ..Caret::default() }
    }

    /// The pressed pointer moved to byte `to`: the selection grows by the press's unit from what
    /// it selected. None pressed: as it is.
    pub fn dragged(&self, buffer: &Buffer, to: usize) -> Caret {
        let Some((from, clicks)) = self.pressed.clone() else { return self.clone() };
        let from = buffer.snap(from.start)..buffer.snap(from.end);
        let to = unit(buffer, buffer.snap(to), clicks);
        // The pressed unit stays selected; backwards, the caret leads.
        let (anchor, head) =
            if to.start < from.start { (from.end, to.start) } else { (from.start, to.end.max(from.end)) };
        Caret { anchor, head, pressed: Some((from, clicks)), ..Caret::default() }
    }

    /// The pointer let go: a drag after it extends nothing.
    pub fn released(&self) -> Caret {
        Caret { pressed: None, ..self.clone() }
    }

    /// What a delete key takes away: the selection, else from the caret back or on by `by`. ⌘⌫ at
    /// a line's start takes its break, as a character would.
    pub fn deletion(&self, buffer: &Buffer, back: bool, by: By) -> Range<usize> {
        let selection = self.selection();
        if !selection.is_empty() {
            return selection;
        }
        let at = self.head;
        let line = buffer.line_of(at);
        let to = match (back, by) {
            (true, By::Char) => step(buffer, at, Move::Left),
            (false, By::Char) => step(buffer, at, Move::Right),
            (true, By::Word) => step(buffer, at, Move::WordLeft),
            (false, By::Word) => step(buffer, at, Move::WordRight),
            (true, By::Line) => {
                Some(buffer.line_start(line)).filter(|s| *s != at).unwrap_or_else(|| step(buffer, at, Move::Left))
            }
            (false, By::Line) => {
                let end = buffer.line_start(line) + buffer.line(line).len();
                if end != at { end } else { step(buffer, at, Move::Right) }
            }
        };
        at.min(to)..at.max(to)
    }

    /// The lines its selection covers, from 0: a selection that ends at a line's start leaves
    /// that line out.
    pub fn lines(&self, buffer: &Buffer) -> [u32; 2] {
        let sel = self.selection();
        let last = if sel.end > sel.start && buffer.line_start(buffer.line_of(sel.end)) == sel.end {
            sel.end - 1
        } else {
            sel.end
        };
        [buffer.line_of(sel.start) as u32, buffer.line_of(last.max(sel.start)) as u32]
    }
}

/// How many characters are before byte `at` on its line.
pub(crate) fn column(buffer: &Buffer, at: usize) -> usize {
    buffer.text()[buffer.line_start(buffer.line_of(at))..at].graphemes(true).count()
}

/// Where a byte is after `splices`, which made `buffer`'s text.
pub(crate) fn shift<'a>(splices: &'a [Splice], buffer: &'a Buffer) -> impl Fn(usize) -> usize + 'a {
    shift_past(splices, buffer, false)
}

/// As `shift`; `past`: what was put in right at a byte goes before it, as an import above its line does.
pub(crate) fn shift_past<'a>(splices: &'a [Splice], buffer: &'a Buffer, past: bool) -> impl Fn(usize) -> usize + 'a {
    // After one change only its own lines' characters can have joined: the rest need no look, which counts with
    // a thousand cursors.
    let joined = match splices {
        [one] => {
            let last = buffer.line_of(one.at + one.inserted);
            // Its break too: a `\r` joins the `\n` after it.
            buffer.line_start(buffer.line_of(one.at))..=buffer.line_start(last + 1)
        }
        _ => 0..=usize::MAX,
    };
    move |p| {
        let p = splices.iter().fold(p, |p, s| match p {
            p if p < s.at || p == s.at && !(past && s.removed == 0) => p,
            p if p >= s.at + s.removed => p + s.inserted - s.removed,
            p => p.min(s.at + s.inserted),
        });
        if joined.contains(&p) { buffer.snap(p) } else { p }
    }
}

/// Line `line`'s byte at grapheme column `want`, or its end.
pub(crate) fn at_column(buffer: &Buffer, line: usize, want: usize) -> usize {
    let text = buffer.line(line);
    buffer.line_start(line) + text.grapheme_indices(true).nth(want).map_or(text.len(), |(i, _)| i)
}

/// The line break the file uses: `\r\n` if its first line ends so, else `\n`.
pub fn line_ending(buffer: &Buffer) -> &'static str {
    if buffer.lines() > 1 && buffer.text()[..buffer.line_start(1)].ends_with("\r\n") { "\r\n" } else { "\n" }
}

/// What ↵ puts in at byte `at`: the file's line break, and the line's indent up to `at`.
pub fn newline(buffer: &Buffer, at: usize) -> String {
    let start = buffer.line_start(buffer.line_of(at));
    let before = &buffer.text()[start..at.max(start)];
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    format!("{}{indent}", line_ending(buffer))
}

/// What Tab puts in: a tab in a file indented by tabs (of its first 1000 lines, most indented
/// lines start with one, or none is indented), else spaces, as many as its least indent of 2 or 4.
pub fn indent(buffer: &Buffer) -> &'static str {
    let (mut tabs, mut spaces, mut least) = (0, 0, usize::MAX);
    for n in 0..buffer.lines().min(1000) {
        let line = buffer.line(n);
        if line.starts_with('\t') {
            tabs += 1;
        } else if line.starts_with(' ') && !line.trim().is_empty() {
            spaces += 1;
            least = least.min(line.len() - line.trim_start_matches(' ').len());
        }
    }
    match () {
        _ if tabs >= spaces => "\t",
        _ if least < 4 => "  ",
        _ => "    ",
    }
}

/// Text pasted into `buffer`: its line breaks made the file's.
pub fn pasted(buffer: &Buffer, text: &str) -> String {
    let plain = text.replace("\r\n", "\n");
    match line_ending(buffer) {
        "\n" => plain,
        ending => plain.replace('\n', ending),
    }
}

/// The bytes the input method sees of `buffer`: the lines the selection and the
/// marked text are on. Its offsets count UTF-16 from the first's start, so a long file costs
/// no more than its line.
pub fn ime_span(buffer: &Buffer, caret: &Caret) -> Range<usize> {
    let sel = caret.selection();
    let (from, to) =
        caret.marked.as_ref().map_or((sel.start, sel.end), |m| (sel.start.min(m.start), sel.end.max(m.end)));
    let (first, last) = (buffer.line_of(from), buffer.line_of(to));
    buffer.line_start(first)..buffer.line_start(last) + buffer.line(last).len()
}

/// What a press of `clicks` at `at` selects: nothing, the word or the line (with its break).
fn unit(buffer: &Buffer, at: usize, clicks: u8) -> Range<usize> {
    let line = buffer.line_of(at);
    let start = buffer.line_start(line);
    match clicks {
        0 | 1 => at..at,
        2 => {
            // A word's ends on grapheme boundaries: a cluster is never split.
            let word = edit::word_at(buffer.line(line), at - start);
            buffer.snap(start + word.start)..buffer.snap_up(start + word.end)
        }
        _ => start..buffer.line_start(line + 1),
    }
}

/// A move by a character or a word: within its line by `edit`'s rules, across a line's end to the
/// next line (or the one before), over empty lines for a word.
fn step(buffer: &Buffer, at: usize, to: Move) -> usize {
    let forward = matches!(to, Move::Right | Move::WordRight);
    let motion = match to {
        Move::Left => Motion::Left,
        Move::Right => Motion::Right,
        Move::WordLeft => Motion::WordLeft,
        _ => Motion::WordRight,
    };
    let word = matches!(to, Move::WordLeft | Move::WordRight);
    let mut line = buffer.line_of(at);
    let mut within = at - buffer.line_start(line);
    loop {
        let text = buffer.line(line);
        let next = edit::target(text, within, motion);
        // Moved within the line, and for a word onto one.
        let landed = next != within && (!word || on_word(text, next, forward));
        if landed {
            // A word's end inside a cluster (`\u{600}🙂`) goes on to the cluster's end.
            let at = buffer.line_start(line) + next;
            return if forward { buffer.snap_up(at) } else { buffer.snap(at) };
        }
        // At the line's edge: a character steps over its break; a word looks on the next line.
        if forward {
            if line + 1 >= buffer.lines() {
                return buffer.text().len();
            }
            line += 1;
            within = 0;
            if !word {
                return buffer.line_start(line);
            }
        } else {
            if line == 0 {
                return 0;
            }
            line -= 1;
            within = buffer.line(line).len();
            if !word {
                return buffer.line_start(line) + within;
            }
        }
    }
}

/// True if a word move to `at` reached a word (`__init__` too): `edit::target` goes to the line's
/// end or start when none is left.
fn on_word(text: &str, at: usize, forward: bool) -> bool {
    edit::segments(text).any(|(r, word)| word && if forward { r.end == at } else { r.start == at })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "fn main() {\n    let x = 1;\n\n}\n";

    fn go(b: &Buffer, from: usize, keys: &[&str]) -> Caret {
        keys.iter().fold(Caret::at(from), |c, key| {
            let (to, extend) = key_move(key).unwrap_or_else(|| panic!("{key}"));
            c.moved(b, to, extend)
        })
    }

    #[test]
    fn keys_name_their_moves_by_macos_convention() {
        assert_eq!(key_move("left"), Some((Move::Left, false)));
        assert_eq!(key_move("shift-alt-right"), Some((Move::WordRight, true)));
        assert_eq!(key_move("alt-shift-right"), Some((Move::WordRight, true)));
        assert_eq!(key_move("cmd-shift-down"), Some((Move::Bottom, true)));
        assert_eq!(key_move("cmd-left"), Some((Move::LineStart, false)));
        assert_eq!((key_move("j"), key_move("ctrl-left"), key_move("shift-")), (None, None, None));
    }

    #[test]
    fn arrows_cross_line_ends_and_keep_their_column() {
        let b = Buffer::new(TEXT);
        // → at a line's end: the next line's start; ← back.
        assert_eq!(go(&b, 11, &["right"]).head, 12);
        assert_eq!(go(&b, 12, &["left"]).head, 11);
        // ↓ from column 8 of line 0 to line 1's column 8; over the empty line, back to 8.
        let c = go(&b, 8, &["down"]);
        assert_eq!(c.head, 20);
        assert_eq!(go(&b, 8, &["down", "down"]).head, 27, "an empty line: its start");
        assert_eq!(go(&b, 8, &["down", "down", "down"]).head, 29, "the closing brace: its end, shorter");
        assert_eq!(go(&b, 8, &["down", "down", "up"]).head, 20, "the column kept");
        // Past the ends: the file's start or end.
        assert_eq!((go(&b, 3, &["up"]).head, go(&b, 29, &["down", "down"]).head), (0, TEXT.len()));
        // ⌘: the line's ends, the file's.
        assert_eq!((go(&b, 16, &["cmd-left"]).head, go(&b, 16, &["cmd-right"]).head), (12, 26));
        assert_eq!((go(&b, 16, &["cmd-up"]).head, go(&b, 16, &["cmd-down"]).head), (0, TEXT.len()));
    }

    #[test]
    fn a_word_move_crosses_lines_to_the_next_word() {
        let b = Buffer::new(TEXT);
        assert_eq!(go(&b, 0, &["alt-right"]).head, 2);
        assert_eq!(go(&b, 2, &["alt-right"]).head, 7);
        // From `{` at line 0's end: over the break to `let`'s end.
        assert_eq!(go(&b, 10, &["alt-right"]).head, 19);
        assert_eq!(go(&b, 16, &["alt-left"]).head, 3, "`main`, the line before");
        assert_eq!(go(&b, 28, &["alt-right"]).head, TEXT.len(), "no word left: the end");
        assert_eq!(go(&b, 3, &["alt-left", "alt-left"]).head, 0);
        // `_` is a word's: `__init__` is one word, the move stops at its ends.
        let b = Buffer::new("def __init__(self):\n    pass\n");
        assert_eq!(go(&b, 3, &["alt-right"]).head, 12);
        assert_eq!(go(&b, 12, &["alt-left"]).head, 4);
    }

    #[test]
    fn shift_extends_and_a_plain_arrow_collapses_to_its_side() {
        let b = Buffer::new(TEXT);
        let c = go(&b, 3, &["shift-right", "shift-right", "shift-alt-right"]);
        assert_eq!((c.anchor, c.head, c.selection()), (3, 7, 3..7));
        assert_eq!(c.moved(&b, Move::Left, false).head, 3);
        assert_eq!(c.moved(&b, Move::Right, false).head, 7);
        assert_eq!(Caret::all(&b).selection(), 0..TEXT.len());
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(json, serde_json::json!({"cursor": 7, "selection": [3, 7]}));
        assert_eq!(serde_json::to_value(Caret::at(4)).unwrap(), serde_json::json!({"cursor": 4}));
    }

    #[test]
    fn clicks_select_a_word_or_a_line_and_a_drag_grows_by_it() {
        let b = Buffer::new(TEXT);
        let c = Caret::default().click(&b, 5, 1, false);
        assert_eq!(c.selection(), 5..5);
        assert_eq!(c.dragged(&b, 20).selection(), 5..20);
        // A double click: `main`; dragged back to `fn`, both words, the caret first.
        let w = Caret::default().click(&b, 5, 2, false);
        assert_eq!(w.selection(), 3..7);
        let back = w.dragged(&b, 0);
        assert_eq!((back.anchor, back.head), (7, 0));
        assert_eq!(w.dragged(&b, 4).selection(), 3..7, "forward inside it: the word stays whole");
        assert_eq!(Caret::default().click(&b, 16, 3, false).selection(), 12..27, "the line, its break too");
        // Shift-click extends from the anchor; released, a drag does nothing.
        let s = c.click(&b, 20, 1, true);
        assert_eq!((s.anchor, s.head), (5, 20));
        assert_eq!(s.released().dragged(&b, 0), s.released());
        // Inside a cluster: snapped to its start.
        let e = Buffer::new("ae\u{301}b");
        assert_eq!(Caret::default().click(&e, 2, 1, false).head, 1);
        // A word that ends inside a cluster selects the cluster whole.
        let p = Buffer::new("\u{600}🙂");
        assert_eq!(Caret::default().click(&p, 0, 2, false).selection(), 0..6);
    }

    #[test]
    fn crlf_lines_and_wide_graphemes_step_whole() {
        let b = Buffer::new("a👍🏽b\r\nc");
        assert_eq!(go(&b, 1, &["right"]).head, 9);
        assert_eq!(go(&b, 10, &["right"]).head, 12, "over `\\r\\n` at once");
        assert_eq!(go(&b, 12, &["left"]).head, 10);
        assert_eq!(go(&b, 12, &["up"]).head, 0);
        let c = Caret { anchor: 99, head: 11, ..Caret::default() }.within(&b);
        assert_eq!((c.anchor, c.head), (13, 10), "cut to the text, `\\r\\n` one cluster");
    }

    #[test]
    fn another_panes_caret_shifts_with_an_edit_before_it_and_not_after() {
        let mut b = Buffer::new("one two three\n");
        let sel = |anchor, head| Caret { anchor, head, ..Caret::default() };
        let other = sel(4, 7);
        // Typed before it: it moves on; after it, or at its start, it stays.
        b.replace(0..0, "ab");
        let moved = other.shifted(&b.take_splices(), &b);
        assert_eq!((moved.anchor, moved.head), (6, 9));
        b.replace(14..14, "!");
        assert_eq!(moved.shifted(&b.take_splices(), &b), moved);
        b.replace(6..6, "x");
        let at_start = sel(6, 6).shifted(&b.take_splices(), &b);
        assert_eq!(at_start.head, 6, "an insert at it leaves it before");
        // Overlapping: inside the span replaced, it stays within what took its place.
        let mut b = Buffer::new("one two three\n");
        b.replace(2..9, "X");
        let over = sel(4, 11).shifted(&b.take_splices(), &b);
        assert_eq!((over.anchor, over.head), (3, 5), "anchor inside: the replacement's end");
        // A whole text replaced by one as long: the caret where it was. Snapped to a cluster.
        let mut b = Buffer::new("abc\n");
        b.replace(0..4, "e\u{301}fg\n");
        assert_eq!(sel(2, 2).shifted(&b.take_splices(), &b).head, 0, "inside `é`: its start");
        // Undo moves it back.
        let mut b = Buffer::new("x y\n");
        b.replace(0..0, "abc");
        b.take_splices();
        let c = sel(5, 5);
        b.undo();
        assert_eq!(c.shifted(&b.take_splices(), &b).head, 2);
        // `\r` and `\n` joined into one break by what went between.
        let mut b = Buffer::new("a\rX\nb");
        b.replace(2..3, "");
        assert_eq!(sel(2, 2).shifted(&b.take_splices(), &b).head, 1);
    }
}
