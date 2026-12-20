//! A file's text for the editor: lines found by byte, one way to change it, undo by change.
//! Offsets are bytes, every edge on a grapheme boundary. The text is kept as read: line endings,
//! tabs and a missing final newline stay as they were, so a file opened and saved untouched is the
//! same bytes. Design: `docs/ai/editor/plan.md`.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// Bytes of undo kept, removed and inserted text both counted. The oldest steps go first.
const HISTORY: usize = 8 << 20;

/// One change: at `at`, `removed` gave way to `inserted`.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    at: usize,
    removed: String,
    inserted: String,
}

/// What one undo takes back: a typing run, a paste, a vim operator. `id` tells a save's step
/// from the one that replaced it.
#[derive(Clone, Debug)]
struct Step {
    id: u64,
    changes: Vec<Change>,
}

impl Step {
    fn bytes(&self) -> usize {
        self.changes.iter().map(|c| c.removed.len() + c.inserted.len()).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Buffer {
    text: String,
    /// The byte each line starts at: 0, then each byte after a `\n`.
    starts: Vec<usize>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Changes join the last step until `seal`.
    open: bool,
    next_id: u64,
    /// The top undo step's id when saved; 0 before any step.
    saved: u64,
}

impl Buffer {
    /// A file's text as read, saved as it is.
    pub fn new(text: &str) -> Self {
        let mut buffer = Self {
            text: text.to_string(),
            starts: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            open: false,
            next_id: 1,
            saved: 0,
        };
        buffer.starts = starts(&buffer.text);
        buffer
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Lines, as an editor counts them: `"a\n"` is two, the last empty.
    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// Line `n`'s text without its `\n` or `\r\n`; past the end, empty.
    pub fn line(&self, n: usize) -> &str {
        let Some(&start) = self.starts.get(n) else { return "" };
        let end = self.starts.get(n + 1).map_or(self.text.len(), |next| next - 1);
        let line = &self.text[start..end];
        line.strip_suffix('\r').filter(|_| end < self.text.len()).unwrap_or(line)
    }

    /// Where line `n` starts; past the end, the text's end.
    pub fn line_start(&self, n: usize) -> usize {
        self.starts.get(n).copied().unwrap_or(self.text.len())
    }

    /// The line `byte` is on.
    pub fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|start| *start <= byte) - 1
    }

    /// The nearest grapheme boundary at or before `byte`.
    pub fn snap(&self, byte: usize) -> usize {
        if byte >= self.text.len() {
            return self.text.len();
        }
        // Only the cursor's line is walked: a line break always ends a cluster.
        let start = self.line_start(self.line_of(byte));
        let line = &self.text[start..];
        start + line.grapheme_indices(true).map(|(i, _)| i).take_while(|i| start + i <= byte).last().unwrap_or(0)
    }

    /// The nearest grapheme boundary at or after `byte`.
    fn snap_up(&self, byte: usize) -> usize {
        let before = self.snap(byte);
        if before >= byte.min(self.text.len()) {
            return before;
        }
        self.text[before..].graphemes(true).next().map_or(self.text.len(), |g| before + g.len())
    }

    /// Puts `text` in place of `range` (widened to whole graphemes, cut to the text) and returns
    /// where it now is. Joins the open undo step, or starts one.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let start = self.snap(range.start.min(range.end));
        let end = self.snap_up(range.start.max(range.end));
        if start == end && text.is_empty() {
            return start..start;
        }
        let removed = self.put(start, end, text);
        if !self.open || self.undo.is_empty() {
            let id = self.next_id;
            self.next_id += 1;
            self.undo.push(Step { id, changes: Vec::new() });
            self.open = true;
        }
        if let Some(step) = self.undo.last_mut() {
            step.changes.push(Change { at: start, removed, inserted: text.to_string() });
        }
        self.redo.clear();
        self.trim();
        start..start + text.len()
    }

    /// Ends the open undo step: the next change starts another.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Takes back the last step; returns where its first change's old text is back, for the
    /// cursor; none with nothing to undo.
    pub fn undo(&mut self) -> Option<Range<usize>> {
        let step = self.undo.pop()?;
        self.open = false;
        let mut at = 0..0;
        for c in step.changes.iter().rev() {
            self.put(c.at, c.at + c.inserted.len(), &c.removed);
            at = c.at..c.at + c.removed.len();
        }
        self.redo.push(step);
        Some(at)
    }

    /// Does again the last step undone; returns where its last change now is, for the cursor.
    pub fn redo(&mut self) -> Option<Range<usize>> {
        let step = self.redo.pop()?;
        self.open = false;
        let mut at = 0..0;
        for c in &step.changes {
            self.put(c.at, c.at + c.removed.len(), &c.inserted);
            at = c.at..c.at + c.inserted.len();
        }
        self.undo.push(step);
        Some(at)
    }

    /// The text as it is now was written to the file.
    pub fn mark_saved(&mut self) {
        self.open = false;
        self.saved = self.undo.last().map_or(0, |step| step.id);
    }

    /// Differs from what was last read or saved, as far as undo knows: typing a letter and
    /// deleting it is two steps, and dirty.
    pub fn dirty(&self) -> bool {
        self.saved != self.undo.last().map_or(0, |step| step.id)
    }

    /// Swaps `start..end` for `text`, keeps `starts`, and returns what was there.
    fn put(&mut self, start: usize, end: usize, text: &str) -> String {
        let removed = self.text[start..end].to_string();
        self.text.replace_range(start..end, text);
        // Lines from the one `start` is on are found again; those after shift.
        let first = self.line_of(start);
        let after = self.starts.partition_point(|s| *s <= end);
        let shift = |s: usize| s + text.len() - (end - start);
        let found = self.text[self.starts[first]..start + text.len()]
            .match_indices('\n')
            .map(|(i, _)| self.starts[first] + i + 1);
        let tail: Vec<usize> = self.starts[after..].iter().map(|s| shift(*s)).collect();
        let new: Vec<usize> = found.collect();
        self.starts.truncate(first + 1);
        self.starts.extend(new);
        self.starts.extend(tail);
        removed
    }

    /// Drops the oldest steps past `HISTORY`. The newest stays, however large.
    fn trim(&mut self) {
        let mut total: usize = self.undo.iter().chain(&self.redo).map(Step::bytes).sum();
        let mut drop = 0;
        while total > HISTORY && drop + 1 < self.undo.len() {
            total -= self.undo[drop].bytes();
            drop += 1;
        }
        self.undo.drain(..drop);
    }
}

fn starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuzz::{self, Rng};

    #[test]
    fn lines_keep_their_endings_and_the_last_may_be_empty() {
        let b = Buffer::new("a\r\nb\nc");
        assert_eq!((b.lines(), b.line(0), b.line(1), b.line(2)), (3, "a", "b", "c"));
        assert_eq!((b.line_start(1), b.line_of(3), b.line_of(2)), (3, 1, 0));
        let b = Buffer::new("x\n");
        assert_eq!((b.lines(), b.line(1), b.line(9)), (2, "", ""));
        // A lone `\r` at the very end is text, not an ending.
        assert_eq!(Buffer::new("x\r").line(0), "x\r");
        assert_eq!(Buffer::new("").lines(), 1);
    }

    #[test]
    fn a_change_widens_to_whole_graphemes() {
        let mut b = Buffer::new("ae\u{301}b");
        // Byte 2 is inside "é": the whole cluster goes.
        assert_eq!(b.replace(2..3, "x"), 1..2);
        assert_eq!(b.text(), "axb");
        assert_eq!(b.snap(99), 3);
    }

    #[test]
    fn undo_takes_back_a_step_and_redo_brings_it_back() {
        let mut b = Buffer::new("fix\n");
        b.replace(3..3, " zoom");
        b.replace(8..8, "s");
        b.seal();
        b.replace(0..3, "mend");
        assert_eq!(b.text(), "mend zooms\n");
        assert_eq!(b.undo(), Some(0..3));
        assert_eq!(b.text(), "fix zooms\n");
        assert_eq!(b.undo(), Some(3..3));
        assert_eq!(b.text(), "fix\n");
        assert_eq!(b.undo(), None);
        assert_eq!(b.redo(), Some(8..9));
        assert_eq!(b.text(), "fix zooms\n");
        // A new change drops what could be redone.
        b.replace(0..0, "!");
        assert_eq!(b.redo(), None);
    }

    #[test]
    fn dirty_until_saved_or_undone_to_the_save() {
        let mut b = Buffer::new("a");
        assert!(!b.dirty());
        b.replace(1..1, "b");
        assert!(b.dirty());
        b.mark_saved();
        assert!(!b.dirty());
        b.seal();
        b.replace(2..2, "c");
        assert!(b.dirty());
        b.undo();
        assert!(!b.dirty());
        b.undo();
        assert!(b.dirty());
        b.redo();
        assert!(!b.dirty());
        // Undone past the save and changed: that save is gone for good.
        b.undo();
        b.replace(0..0, "b");
        assert!(b.dirty());
    }

    #[test]
    fn history_keeps_the_newest_step_past_its_cap() {
        let mut b = Buffer::new("");
        let big = "x".repeat(HISTORY);
        b.replace(0..0, "a");
        b.seal();
        b.replace(0..0, &big);
        assert_eq!(b.undo().map(|r| r.len()), Some(0));
        assert_eq!(b.text(), "a");
        assert_eq!(b.undo(), None);
    }

    #[derive(Clone, Debug)]
    enum Op {
        Replace(Range<usize>, String),
        Seal,
        Undo,
        Redo,
        Save,
    }

    /// Runs `ops` from `start`; an error says which rule broke.
    fn run(start: &str, ops: &[Op]) -> Result<(), String> {
        let mut b = Buffer::new(start);
        let mut saved = start.to_string();
        // Each step's text before it, for undo to go back to.
        let mut before: Vec<String> = Vec::new();
        let mut undone: Vec<String> = Vec::new();
        for (n, op) in ops.iter().enumerate() {
            let was = b.text().to_string();
            let top = b.undo.last().map(|step| step.id);
            match op {
                Op::Replace(range, text) => {
                    let at = b.replace(range.clone(), text);
                    if b.undo.last().map(|step| step.id) != top {
                        before.push(was.clone());
                    }
                    if b.redo.is_empty() {
                        undone.clear();
                    }
                    if b.text().get(at.clone()) != Some(text.as_str()) {
                        return Err(format!("step {n}: {text:?} not at {at:?}"));
                    }
                }
                Op::Seal => b.seal(),
                Op::Undo => {
                    if b.undo().is_some() {
                        let back = before.pop().unwrap_or_default();
                        if b.text() != back {
                            return Err(format!("step {n}: undo gave {:?}, not {back:?}", b.text()));
                        }
                        undone.push(was);
                    }
                }
                Op::Redo => {
                    if b.redo().is_some() {
                        let again = undone.pop().unwrap_or_default();
                        if b.text() != again {
                            return Err(format!("step {n}: redo gave {:?}, not {again:?}", b.text()));
                        }
                        before.push(was);
                    }
                }
                Op::Save => {
                    b.mark_saved();
                    saved = b.text().to_string();
                }
            }
            if b.starts != starts(b.text()) {
                return Err(format!("step {n}: line starts {:?} for {:?}", b.starts, b.text()));
            }
            if !b.dirty() && b.text() != saved {
                return Err(format!("step {n}: clean, but {:?} is not the saved {saved:?}", b.text()));
            }
        }
        // Everything undone: the text as read.
        while b.undo().is_some() {}
        if b.text() != start {
            return Err(format!("all undone: {:?}, not {start:?}", b.text()));
        }
        Ok(())
    }

    /// Random changes, seals, undos, redos and saves over hostile text. A failure prints the
    /// least ops that still fail.
    #[test]
    fn any_changes_in_any_order_leave_a_sound_buffer() {
        let one = |seed: u64| {
            let mut rng = Rng::new(seed);
            let start: String =
                (0..rng.below(6)).map(|_| rng.pick(&["ab", "\n", "\r\n", "e\u{301}", "👍🏽", "\t"])).collect();
            let mut len = start.len();
            let mut ops = Vec::new();
            for _ in 0..60 {
                // Ends from anywhere, inside a character and past the end too.
                let (a, b) = (rng.below(len + 3), rng.below(len + 3));
                ops.push(match rng.below(10) {
                    0..=4 => {
                        let text = if rng.coin() {
                            rng.pick(&["\n", "\r\n", "x", "\u{301}"]).to_string()
                        } else {
                            fuzz::hostile(&mut rng)
                        };
                        len += text.len();
                        Op::Replace(a.min(b)..a.max(b), text)
                    }
                    5 => Op::Seal,
                    6 | 7 => Op::Undo,
                    8 => Op::Redo,
                    _ => Op::Save,
                });
            }
            let fails = |ops: &[Op]| fuzz::caught(|| run(&start, ops)).unwrap_or_else(Err).is_err();
            fails(&ops).then(|| {
                let least = fuzz::shrink(ops, fails);
                let why = fuzz::caught(|| run(&start, &least)).unwrap_or_else(Err).err().unwrap_or_default();
                format!("seed {seed}: {why}\n    start {start:?}, ops {least:?}")
            })
        };
        if let Some(report) = fuzz::each_seed(0, 2_000, one) {
            panic!("{report}");
        }
    }
}
