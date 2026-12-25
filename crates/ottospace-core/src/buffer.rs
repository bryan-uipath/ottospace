//! A file's text for the editor: lines found by byte, one way to change it, undo by change.
//! Offsets are bytes, every edge on a grapheme boundary. The text is kept as read: line endings,
//! tabs and a missing final newline stay as they were, so a file opened and saved untouched is the
//! same bytes. Design: `docs/ai/editor/plan.md`.

use std::ops::Range;

use crate::edit;

/// Bytes of undo kept, removed and inserted text both counted. The oldest steps go first. Small
/// in tests, so the property test drops steps.
#[cfg(not(test))]
const HISTORY: usize = 8 << 20;
#[cfg(test)]
const HISTORY: usize = 300;

/// One change: at `at`, `removed` gave way to `inserted`.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    at: usize,
    removed: String,
    inserted: String,
}

/// Changes made at once, in the text's order, each `at` as it was before any of them (`>G`).
type Batch = Vec<Change>;

/// What one undo takes back: a typing run, a paste, a vim operator. `id` tells a save's step
/// from the one that replaced it.
#[derive(Clone, Debug)]
struct Step {
    id: u64,
    changes: Vec<Batch>,
    /// Where several cursors were before it and after it, the main one's last; of one, none.
    cursors: [Vec<usize>; 2],
    /// The pane they are in.
    by: u32,
}

impl Step {
    fn bytes(&self) -> usize {
        self.changes.iter().map(|batch| bytes(batch)).sum()
    }
}

/// What `batch` keeps for undo: its text, and past one change what holds each.
fn bytes(batch: &[Change]) -> usize {
    let text: usize = batch.iter().map(|c| c.removed.len() + c.inserted.len()).sum();
    text + batch.len().saturating_sub(1) * size_of::<Change>()
}

/// A span of the text swapped for another: at `at`, `removed` bytes gave way to `inserted`.
/// Another pane's caret on the same file is shifted by it (`Caret::shifted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splice {
    pub at: usize,
    pub removed: usize,
    pub inserted: usize,
    /// The line `at` was on, and how many line endings were taken out and put in.
    line: u32,
    cut: u32,
    added: u32,
    /// Text was left on that line before the change, and after it on the last line it reached.
    head: bool,
    tail: bool,
    /// The first and last line some text or ending of was in what was taken out.
    out: [u32; 2],
    /// What went in ended with a line ending.
    ended: bool,
}

impl Splice {
    /// Where lines `[first, last]` are after this change: lines above it stay, those below move, a
    /// line cut in two grows. `None`: every one was taken out, or gave way with lines not theirs.
    fn rows(&self, [first, last]: [u32; 2]) -> Option<[u32; 2]> {
        let (line, end, now) = (self.line, self.line + self.cut, self.line + self.added);
        let below = |r: u32| r + self.added - self.cut;
        let has = |r: u32| first <= r && r <= last;
        // Some of their text is left; or they are all that gave way, and what came is theirs.
        let left = first < line || last > end || (has(line) && self.head) || (has(end) && self.tail);
        // (Joined to the line above, it is that one's.)
        let came = self.cut == 0 || self.added > 0 || (self.inserted > 0 && self.out[0] == line);
        let theirs = has(self.out[0]) && has(self.out[1]) && came;
        if !left && !theirs {
            return None;
        }
        // Nothing of the last line it reached is left: the next one starts after `now`.
        let next = if self.tail || self.added > 0 { now } else { now + 1 };
        let start = match first {
            r if r < line => r,
            r if r > end => below(r),
            // A line put in above it pushes it down.
            r if r == line && (self.cut > 0 || self.head || !self.tail) => r,
            r if r == end => next,
            _ => (line + u32::from(self.head)).min(next),
        };
        let whole = !self.head && (self.ended || self.inserted == 0);
        let stop = match last {
            r if r < line => r,
            r if r > end => below(r),
            // A line put in below it is not its own.
            r if r == line && self.cut == 0 && !self.tail => r,
            r if r == end && self.tail => now,
            // The last of what took their place.
            _ => now.saturating_sub(u32::from(whole)),
        };
        Some([start, stop.max(start)])
    }

    /// The lines it put in, or changed.
    pub(crate) fn lines(&self) -> [u32; 2] {
        [self.line, self.line + self.added]
    }

    /// As many lines as before.
    pub(crate) fn level(&self) -> bool {
        self.cut == self.added
    }

    /// It changed some of lines `[first, last]`.
    fn touches(&self, [first, last]: [u32; 2]) -> bool {
        first <= self.line + self.cut && self.line <= last
    }
}

/// Where lines `rows` are after `splices`, and whether any of them changed; `Err`: all taken out,
/// with the line they were last at.
pub(crate) fn moved_rows(splices: &[Splice], mut rows: [u32; 2]) -> (Result<[u32; 2], u32>, bool) {
    let mut touched = false;
    for splice in splices {
        touched |= splice.touches(rows);
        match splice.rows(rows) {
            Some(now) => rows = now,
            None => return (Err(rows[0].min(splice.line)), true),
        }
    }
    (Ok(rows), touched)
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
    /// The top undo step's id when saved; the history's floor before any step.
    saved: u64,
    /// The last step dropped past `HISTORY`: with none above it, the text is as that step left it.
    floor: u64,
    /// `undo`'s bytes, as `trim` counts them.
    kept: usize,
    /// Each change to the text counts one: what was drawn of it is stale when this moves.
    version: u64,
    /// Each change since `take_splices`, in order: edits, undos and redos alike.
    splices: Vec<Splice>,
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
            floor: 0,
            kept: 0,
            version: 0,
            splices: Vec::new(),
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
        // Walked from the line's start, not the text's: a line break always ends a cluster.
        let start = self.line_start(self.line_of(byte));
        start + edit::snap(&self.text[start..], byte - start)
    }

    /// The nearest grapheme boundary at or after `byte`.
    pub(crate) fn snap_up(&self, byte: usize) -> usize {
        if byte >= self.text.len() {
            return self.text.len();
        }
        let start = self.line_start(self.line_of(byte));
        start + edit::snap_up(&self.text[start..], byte - start)
    }

    /// `len` bytes from `at`, widened to whole graphemes: a change may join a cluster (an accent
    /// after a letter, `\n` after `\r`). Empty stays empty, at the cluster's start.
    fn landed(&self, at: usize, len: usize) -> Range<usize> {
        let start = self.snap(at);
        start..if len == 0 { start } else { self.snap_up(at + len) }
    }

    pub(crate) fn top(&self) -> u64 {
        self.undo.last().map_or(self.floor, |step| step.id)
    }

    /// Puts `text` in place of `range` (widened to whole graphemes, cut to the text; an empty
    /// one inserts at its cluster's start) and returns where it now is. Joins the open undo step,
    /// or starts one.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let start = self.snap(range.start.min(range.end));
        let end = if range.start == range.end { start } else { self.snap_up(range.start.max(range.end)) };
        if start == end && text.is_empty() {
            return start..start;
        }
        self.make(vec![Change { at: start, removed: self.text[start..end].to_string(), inserted: text.to_string() }]);
        self.landed(start, text.len())
    }

    /// The one change that turns the text into `new`: what it replaces, whole graphemes, and what
    /// goes there.
    pub(crate) fn turned_into<'a>(&self, new: &'a str) -> (Range<usize>, &'a str) {
        let was = self.text.as_str();
        let start = self.snap(was.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count());
        let room = was.len().min(new.len()) - start;
        let behind = was.bytes().rev().zip(new.bytes().rev()).take(room).take_while(|(a, b)| a == b).count();
        let end = self.snap_up(was.len() - behind).max(start);
        match new.get(start..new.len() - (was.len() - end)) {
            Some(new) => (start..end, new),
            None => (0..was.len(), new),
        }
    }

    /// Each range's text in its place, as `replace` would from the last up, in one pass: many
    /// lines indented are quick. In the text's order, none over another.
    pub fn replace_all(&mut self, edits: Vec<(Range<usize>, String)>) {
        let (mut batch, mut free) = (Batch::new(), 0);
        for (range, inserted) in edits {
            let start = self.snap(range.start).max(free);
            let end = if range.is_empty() { start } else { self.snap_up(range.end).max(start) };
            if start < end || !inserted.is_empty() {
                batch.push(Change { at: start, removed: self.text[start..end].to_string(), inserted });
            }
            free = end;
        }
        if !batch.is_empty() {
            self.make(batch);
        }
    }

    /// Makes `batch`'s changes, in the open undo step or one it starts.
    fn make(&mut self, batch: Batch) {
        self.put_all(batch.iter().map(|c| (c.at..c.at + c.removed.len(), c.inserted.as_str())).collect());
        self.kept += bytes(&batch);
        if !self.open || self.undo.is_empty() {
            let id = self.next_id;
            self.next_id += 1;
            self.undo.push(Step { id, changes: Vec::new(), cursors: Default::default(), by: 0 });
            self.open = true;
        }
        if let Some(step) = self.undo.last_mut() {
            step.changes.push(batch);
        }
        self.redo.clear();
        self.trim();
    }

    /// What was undone last is gone for good: no redo brings it back.
    pub fn forget_redo(&mut self) {
        self.redo.clear();
    }

    /// Ends the open undo step: the next change starts another.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// The steps made after `since` are one, made by pane `by`'s cursors at `before`, now at `after`; with
    /// none made, the last is theirs, begun where it was.
    pub(crate) fn join(&mut self, since: u64, by: u32, [before, after]: [Vec<usize>; 2]) {
        while let [.., was, last] = &mut self.undo[..]
            && was.id > since
        {
            was.changes.append(&mut last.changes);
            // The last's: what was kept of this text knows it by that.
            was.id = last.id;
            self.undo.pop();
        }
        if let Some(step) = self.undo.last_mut() {
            if step.cursors[0].is_empty() {
                (step.cursors[0], step.by) = (before, by);
            }
            step.cursors[1] = after;
        }
    }

    /// The last step's cursors, if several made it, are at `after` now.
    pub(crate) fn ended(&mut self, after: Vec<usize>) {
        if let Some(step) = self.undo.last_mut().filter(|step| !step.cursors[0].is_empty()) {
            step.cursors[1] = after;
        }
    }

    /// Where pane `by`'s cursors go now that the last step was undone, or done again (`redo`); none if
    /// another's made it.
    pub(crate) fn cursors(&self, redo: bool, by: u32) -> &[usize] {
        let step = if redo { self.undo.last() } else { self.redo.last() };
        step.filter(|step| step.by == by).map_or(&[], |step| &step.cursors[usize::from(redo)])
    }

    /// Takes back the last step; returns where its first change's old text is back, for the
    /// cursor; none with nothing to undo.
    pub fn undo(&mut self) -> Option<Range<usize>> {
        let step = self.undo.pop()?;
        self.open = false;
        self.kept -= step.bytes();
        let mut at = (0, 0);
        for batch in step.changes.iter().rev() {
            // Where each is now: moved by those before it.
            let (mut added, mut gone) = (0, 0);
            let back = batch.iter().map(|c| {
                let start = c.at + added - gone;
                (added, gone) = (added + c.inserted.len(), gone + c.removed.len());
                (start..start + c.inserted.len(), c.removed.as_str())
            });
            at = self.put_all(back.collect());
        }
        self.redo.push(step);
        Some(self.landed(at.0, at.1))
    }

    /// Does again the last step undone; returns where its last change now is, for the cursor.
    pub fn redo(&mut self) -> Option<Range<usize>> {
        let step = self.redo.pop()?;
        self.open = false;
        self.kept += step.bytes();
        let mut at = (0, 0);
        for batch in &step.changes {
            at = self.put_all(batch.iter().map(|c| (c.at..c.at + c.removed.len(), c.inserted.as_str())).collect());
        }
        self.undo.push(step);
        Some(self.landed(at.0, at.1))
    }

    /// The text as it is now was written to the file.
    pub fn mark_saved(&mut self) {
        self.open = false;
        self.saved = self.top();
    }

    /// What the text is now, as undo knows it: a save names it (`saved_as`). Sealed first, so
    /// a change after it starts another step and another revision.
    pub fn revision(&mut self) -> u64 {
        self.open = false;
        self.top()
    }

    /// The text at `revision` was written to the file: clean when undo comes back to it.
    pub fn saved_as(&mut self, revision: u64) {
        self.saved = revision;
    }

    /// How many changes the text has had since it was read.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The changes since the last call, oldest first.
    pub fn take_splices(&mut self) -> Vec<Splice> {
        std::mem::take(&mut self.splices)
    }

    /// Differs from what was last read or saved, as far as undo knows: typing a letter and
    /// deleting it is two steps, and dirty.
    pub fn dirty(&self) -> bool {
        self.saved != self.top()
    }

    /// Swaps each range for its text, in the text's order; returns where they now are, from the
    /// first's start: that and a length. The splices are the last's first, so each is where it was.
    fn put_all(&mut self, edits: Vec<(Range<usize>, &str)>) -> (usize, usize) {
        let (Some((first, one)), Some((last, _))) = (edits.first(), edits.last()) else { return (0, 0) };
        let (start, end) = (first.start, last.end);
        if edits.len() == 1 {
            self.put(start, end, one);
            return (start, one.len());
        }
        self.version += 1;
        let mut below: Option<(usize, bool)> = None;
        for (over, text) in edits.iter().rev() {
            let mut splice = self.splice(over.start, over.end, text);
            // The one below begins where it ends: what is left there is that one's.
            if let Some((_, tail)) = below.filter(|(at, _)| *at == over.end) {
                splice.tail = tail;
            }
            let begins = if text.is_empty() { splice.tail } else { !text.starts_with(['\r', '\n']) };
            below = Some((over.start, begins));
            self.splices.push(splice);
        }
        let (mut now, mut at) = (self.text[..start].to_string(), start);
        for (over, text) in &edits {
            now.push_str(&self.text[at..over.start]);
            now.push_str(text);
            at = over.end;
        }
        let len = now.len() - start;
        now.push_str(&self.text[end..]);
        self.starts = starts(&now);
        self.text = now;
        (start, len)
    }

    /// `start..end` giving way to `text`, by the lines it is on.
    fn splice(&self, start: usize, end: usize, text: &str) -> Splice {
        let (first, last) = (self.line_of(start), self.line_of(end));
        Splice {
            at: start,
            removed: end - start,
            inserted: text.len(),
            line: first as u32,
            cut: (last - first) as u32,
            added: text.matches('\n').count() as u32,
            head: start > self.starts[first],
            tail: end < self.starts[last] + self.line(last).len(),
            out: match last - first {
                0 => [first as u32; 2],
                // From a line's end, its break alone goes; to a line's start, nothing of that one.
                _ => {
                    let bare = start > self.starts[first] && start >= self.starts[first] + self.line(first).len();
                    [(first + usize::from(bare)) as u32, (last - usize::from(end == self.starts[last])) as u32]
                }
            },
            ended: text.ends_with('\n'),
        }
    }

    /// Swaps `start..end` for `text` and keeps `starts`: lines that started inside the old span
    /// go, the new text's are added, those after shift.
    fn put(&mut self, start: usize, end: usize, text: &str) {
        self.version += 1;
        self.splices.push(self.splice(start, end, text));
        let first = self.line_of(start);
        self.text.replace_range(start..end, text);
        let after = self.starts.partition_point(|s| *s <= end);
        let tail: Vec<usize> = self.starts[after..].iter().map(|s| s + text.len() - (end - start)).collect();
        self.starts.truncate(first + 1);
        self.starts.extend(text.match_indices('\n').map(|(i, _)| start + i + 1));
        self.starts.extend(tail);
    }

    /// Drops the oldest steps past `HISTORY`. The newest stays, however large: a whole 5 MB
    /// file replaced is one step of 10 MB.
    fn trim(&mut self) {
        let mut drop = 0;
        while self.kept > HISTORY && drop + 1 < self.undo.len() {
            self.kept -= self.undo[drop].bytes();
            self.floor = self.undo[drop].id;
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
    fn the_change_between_two_texts_is_one_replacement() {
        let turned = |old: &str, new: &str| {
            let mut b = Buffer::new(old);
            let (range, with) = b.turned_into(new);
            let with = with.to_string();
            b.replace(range.clone(), &with);
            assert_eq!(b.text(), new, "{old:?}");
            (range, with)
        };
        assert_eq!(turned("runner: claude\nBé.\n", "runner: codex\nBé.\n"), (9..14, "odex".into()));
        assert_eq!(turned("é", "é"), (2..2, String::new()));
        assert_eq!(turned("aé", "aè"), (1..3, "è".into()));
        // Whole graphemes, whatever is alike inside them; what repeats is counted once.
        for (old, new) in [
            ("ae\u{301}b", "aeb"),
            ("aeb", "ae\u{301}b"),
            ("a\r\nb", "a\nb"),
            ("aa", "aaa"),
            ("aaa", "aa"),
            ("", "x"),
            ("x", ""),
        ] {
            turned(old, new);
        }
    }

    #[test]
    fn a_change_widens_to_whole_graphemes() {
        let mut b = Buffer::new("ae\u{301}b");
        // Byte 2 is inside "é": the whole cluster goes.
        assert_eq!(b.replace(2..3, "x"), 1..2);
        assert_eq!(b.text(), "axb");
        assert_eq!(b.snap(99), 3);
        // Inside a cluster, an empty range inserts before it and deletes nothing.
        let mut b = Buffer::new("a\r\nb");
        assert_eq!(b.replace(2..2, "x"), 1..2);
        assert_eq!(b.text(), "ax\r\nb");
        // What lands joins a cluster: the range covers all of it, the caret never inside.
        let mut b = Buffer::new("\rx\n");
        assert_eq!((b.replace(1..2, ""), b.text()), (0..0, "\r\n"));
        let mut b = Buffer::new("ab");
        assert_eq!(b.replace(1..1, "\u{301}"), 0..3);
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
        // "a" was never saved: the step that typed it is gone, but the text still differs.
        assert!(b.dirty());
    }

    #[test]
    fn many_changes_at_once_are_those_changes_from_the_last_up() {
        for seed in 0..2_000 {
            let rng = &mut Rng::new(seed);
            let text: String = (0..rng.below(14)).map(|_| rng.pick(&["a", "\n", "\r\n", "e\u{301}", " "])).collect();
            let (mut all, mut each) = (Buffer::new(&text), Buffer::new(&text));
            let (mut edits, mut at) = (Vec::new(), 0);
            while at <= text.len() && edits.len() < 5 {
                let from = all.snap(at + rng.below(3));
                let to = all.snap_up((from + rng.below(3)).min(text.len()));
                edits.push((from..to, rng.pick(&["", "x", "\n", "x\n"]).to_string()));
                at = to.max(from) + rng.below(2);
            }
            all.replace_all(edits.clone());
            let clean = edits.iter().all(|(r, new)| !r.is_empty() || !new.is_empty());
            for (over, new) in edits.iter().rev() {
                each.replace(over.clone(), new);
            }
            assert_eq!((all.text(), &all.starts), (each.text(), &starts(each.text())), "{text:?} {edits:?}");
            if clean {
                assert_eq!(all.take_splices(), each.take_splices(), "{text:?} {edits:?}");
            }
            let now = all.text().to_string();
            all.undo();
            assert_eq!((all.text(), &all.starts), (text.as_str(), &starts(&text)));
            all.redo();
            assert_eq!((all.text(), all.undo.len() <= 1), (now.as_str(), true));
        }
    }

    /// `rows` of `text` after `over` gives way to `with`.
    fn moved(text: &str, over: Range<usize>, with: &str, rows: [u32; 2]) -> Option<[u32; 2]> {
        let mut b = Buffer::new(text);
        b.take_splices();
        b.replace(over, with);
        moved_rows(&b.take_splices(), rows).0.ok()
    }

    #[test]
    fn rows_move_with_the_lines_put_in_and_taken_out() {
        let text = "a\nbb\ncc\nd\n";
        // A line above, below, and in the middle of `bb` and `cc`.
        assert_eq!(moved(text, 0..0, "x\n", [1, 2]), Some([2, 3]));
        assert_eq!(moved(text, 2..2, "x\n", [1, 2]), Some([2, 3]), "`O` on its first");
        assert_eq!(moved(text, 1..1, "\nx", [1, 2]), Some([2, 3]), "`o` above it");
        assert_eq!(moved(text, 7..7, "\nx", [1, 2]), Some([1, 2]), "`o` on its last");
        assert_eq!(moved(text, 4..4, "\nx", [1, 2]), Some([1, 3]));
        assert_eq!(moved(text, 3..3, "\n", [1, 1]), Some([1, 2]), "cut in two");
        assert_eq!(moved(text, 3..4, "x", [1, 2]), Some([1, 2]));
        // Lines out: above, one of its two, then all.
        assert_eq!(moved(text, 0..2, "", [1, 2]), Some([0, 1]));
        assert_eq!(moved(text, 2..5, "", [1, 2]), Some([1, 1]));
        assert_eq!(moved(text, 5..8, "", [1, 2]), Some([1, 1]));
        assert_eq!(moved(text, 2..8, "", [1, 2]), None);
        assert_eq!(moved(text, 0..9, "", [1, 1]), None);
        // Other lines in their place are theirs; two joined are one.
        assert_eq!(moved(text, 2..8, "x\ny\nz\n", [1, 2]), Some([1, 3]));
        assert_eq!(moved(text, 2..7, "x", [1, 2]), Some([1, 1]));
        assert_eq!(moved(text, 1..7, "\nx\ny", [1, 2]), Some([1, 2]));
        assert_eq!(moved(text, 1..7, "x", [1, 2]), None, "joined to the line above");
        assert_eq!(moved(text, 4..5, " ", [1, 2]), Some([1, 1]));
        // Taken out with the break before them, from inside a line above, or among others.
        assert_eq!(moved(text, 1..4, "", [1, 1]), None);
        assert_eq!(moved(text, 1..4, "", [1, 2]), Some([1, 1]));
        assert_eq!(moved("aa\nb\ncc", 1..6, "", [1, 1]), None);
        assert_eq!(moved(text, 0..10, "x\ny\n", [1, 1]), None);
        assert_eq!(moved(text, 0..10, "x\ny\n", [0, 3]), Some([0, 1]));
        assert_eq!(moved("a\n\nb", 2..2, "\nx", [1, 1]), Some([1, 1]), "`o` on an empty line");
    }

    #[test]
    fn a_line_no_change_touched_is_found_at_its_row() {
        for seed in 0..2_000 {
            let rng = &mut Rng::new(seed);
            let text: String = (0..12).map(|n| format!("line {n}\n")).collect();
            let mut b = Buffer::new(&text);
            b.take_splices();
            for _ in 0..4 {
                let from = rng.below(b.text().len() + 1);
                let to = (from + rng.below(14)).min(b.text().len());
                b.replace(from..to, rng.pick(&["", "x", "\n", "y\n", "\nz", "p\nq\n"]));
            }
            if rng.below(2) == 0 {
                b.seal();
                b.undo();
            }
            let splices = b.take_splices();
            for row in 0..12 {
                if let (Ok([first, last]), false) = moved_rows(&splices, [row, row]) {
                    assert_eq!((first, b.line(first as usize)), (last, format!("line {row}").as_str()), "seed {seed}");
                }
            }
            // Never out of the text, nor upside down.
            for (first, last) in (0..12).flat_map(|a| (a..12).map(move |b| (a, b))) {
                if let Ok([a, z]) = moved_rows(&splices, [first, last]).0 {
                    assert!(a <= z && (z as usize) < b.lines(), "seed {seed}: {first}-{last}: {a}-{z}");
                }
            }
        }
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
                    if !b.text().get(at.clone()).is_some_and(|got| got.contains(text.as_str())) {
                        return Err(format!("step {n}: {text:?} not in {at:?}"));
                    }
                    if b.snap(at.start) != at.start || b.snap(at.end) != at.end {
                        return Err(format!("step {n}: {at:?} splits a cluster of {:?}", b.text()));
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
            // Steps dropped past the cap can no longer be undone.
            let dropped = before.len().saturating_sub(b.undo.len());
            before.drain(..dropped);
            if b.kept != b.undo.iter().map(Step::bytes).sum::<usize>() {
                return Err(format!("step {n}: kept {} bytes", b.kept));
            }
            if b.starts != starts(b.text()) {
                return Err(format!("step {n}: line starts {:?} for {:?}", b.starts, b.text()));
            }
            if !b.dirty() && b.text() != saved {
                return Err(format!("step {n}: clean, but {:?} is not the saved {saved:?}", b.text()));
            }
        }
        // Everything undone: the text as read, unless steps were dropped.
        while b.undo().is_some() {}
        if b.floor == 0 && b.text() != start {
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
