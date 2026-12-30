//! Soft wrap: a line too long for its view shown over several rows, broken where the shell measured.
//! Its rows after the first are counted by `Insets`, so a view keeps one row height.
//! e.g. line 4 over 3 rows: line 5 shows at row 7.

use crate::buffer::Buffer;
use std::ops::Range;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// A line shown over more than one row: the bytes in it where its second row and on start, and how many
/// columns in those are drawn (its own indent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wrap {
    pub line: u32,
    pub starts: Vec<u32>,
    pub indent: u32,
}

/// A view's wrapped lines, in order. As measured: a line edited since is only near until measured again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wraps {
    all: Arc<[Wrap]>,
    /// The text changed since: no view follows its caret by these rows, but once measured again.
    stale: bool,
}

/// `breaks` of `text`, going up, each at or before where it was: never within a character of several (an
/// emoji and its skin tone). Once through the text.
pub fn whole(text: &str, breaks: impl Iterator<Item = usize>) -> Vec<u32> {
    let mut starts = text.grapheme_indices(true).map(|(at, _)| at).peekable();
    let (mut out, mut last) = (Vec::new(), 0);
    for at in breaks {
        while let Some(start) = starts.next_if(|start| *start <= at) {
            last = start as u32;
        }
        if last > out.last().copied().unwrap_or(0) {
            out.push(last);
        }
    }
    out
}

impl serde::Serialize for Wraps {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u32(self.rows().map(|(_, rows)| rows).sum())
    }
}

impl Wraps {
    pub fn new(mut wraps: Vec<Wrap>) -> Self {
        wraps.retain_mut(|wrap| {
            wrap.starts.retain(|at| *at > 0);
            wrap.starts.sort_unstable();
            wrap.starts.dedup();
            !wrap.starts.is_empty()
        });
        wraps.sort_by_key(|wrap| wrap.line);
        wraps.dedup_by_key(|wrap| wrap.line);
        Wraps { all: wraps.into(), stale: false }
    }

    pub(crate) fn edited(&mut self) {
        self.stale = !self.all.is_empty();
    }

    pub(crate) fn stale(&self) -> bool {
        self.stale
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Each line, and the rows it takes past its first.
    pub fn rows(&self) -> impl Iterator<Item = (u32, u32)> {
        self.all.iter().map(|wrap| (wrap.line, wrap.starts.len() as u32))
    }

    fn of(&self, line: usize) -> Option<&Wrap> {
        self.all.binary_search_by_key(&line, |wrap| wrap.line as usize).ok().map(|n| &self.all[n])
    }

    fn starts(&self, line: usize) -> &[u32] {
        self.of(line).map_or(&[], |wrap| &wrap.starts)
    }

    /// The columns in that row `row` of `line` is drawn: its first at the edge.
    pub fn indent(&self, line: usize, row: u32) -> usize {
        self.of(line).filter(|_| row > 0).map_or(0, |wrap| wrap.indent as usize)
    }

    /// The rows `line` takes past its first.
    pub fn more(&self, line: usize) -> u32 {
        self.starts(line).len() as u32
    }

    /// The byte in `line` where its row `row` starts.
    pub(crate) fn start(&self, line: usize, row: u32) -> usize {
        (row as usize).checked_sub(1).and_then(|n| self.starts(line).get(n)).map_or(0, |at| *at as usize)
    }

    /// Which of `line`'s rows holds its byte `column`: at a break, the row it starts.
    pub fn row(&self, line: usize, column: usize) -> u32 {
        self.starts(line).iter().take_while(|at| **at as usize <= column).count() as u32
    }

    /// The bytes of `buffer` on row `row` of `line`: whole characters, though it was edited since.
    pub fn span(&self, buffer: &Buffer, line: usize, row: u32) -> Range<usize> {
        let (start, part) = (buffer.line_start(line), self.part(buffer.line(line), line, row));
        start + part.start..start + part.end
    }

    /// The bytes of `text`, `line`'s, on its row `row`.
    pub fn part(&self, text: &str, line: usize, row: u32) -> Range<usize> {
        let starts = self.starts(line);
        let at = |n: usize| starts.get(n).map_or(text.len(), |at| text.floor_char_boundary(*at as usize));
        let from = if row == 0 { 0 } else { at(row as usize - 1) };
        from..at(row as usize).max(from)
    }

    /// The byte at column `want` as drawn of row `row` of `line`, else its last place: the line's end, or
    /// on a row that goes on, before its last character (after it is the next row).
    pub fn at_column(&self, buffer: &Buffer, line: usize, row: u32, want: usize) -> usize {
        let (span, want) = (self.span(buffer, line, row), want.saturating_sub(self.indent(line, row)));
        let text = &buffer.text()[span.clone()];
        let last = match self.starts(line).len() > row as usize {
            true => text.grapheme_indices(true).next_back().map_or(0, |(at, _)| at),
            false => text.len(),
        };
        span.start + text.grapheme_indices(true).nth(want).map_or(last, |(at, _)| at.min(last))
    }

    /// The column as drawn of the caret at `head`, or the one it keeps (`goal`).
    pub fn column(&self, buffer: &Buffer, head: usize, goal: Option<usize>) -> usize {
        let line = buffer.line_of(head);
        let row = self.row(line, head - buffer.line_start(line));
        let from = self.span(buffer, line, row).start.min(head);
        goal.unwrap_or_else(|| self.indent(line, row) + buffer.text()[from..head].graphemes(true).count())
    }

    /// The caret at `head` moved `by` rows as shown (up: less than 0), no further than line `last`, and
    /// the column it keeps (`goal`). `None`: no row that way.
    pub fn stepped(
        &self,
        buffer: &Buffer,
        head: usize,
        goal: Option<usize>,
        by: i64,
        last: usize,
    ) -> Option<(usize, usize)> {
        let mut line = buffer.line_of(head);
        let mut row = self.row(line, head - buffer.line_start(line));
        let want = self.column(buffer, head, goal);
        let was = (line, row);
        for _ in 0..by.unsigned_abs() {
            match by > 0 {
                true if (row as usize) < self.starts(line).len() => row += 1,
                true if line < last => (line, row) = (line + 1, 0),
                false if row > 0 => row -= 1,
                false if line > 0 => (line, row) = (line - 1, self.starts(line - 1).len() as u32),
                _ => break,
            }
        }
        ((line, row) != was).then(|| (self.at_column(buffer, line, row, want), want))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `one two ` `three ` `four`, `ab`, `é é ` `é`.
    fn text() -> (Buffer, Wraps) {
        let wraps = [Wrap { line: 0, starts: vec![8, 14], indent: 0 }, Wrap { line: 2, starts: vec![6], indent: 0 }];
        (Buffer::new("one two three four\nab\né é é"), Wraps::new(wraps.to_vec()))
    }

    #[test]
    fn a_byte_is_on_the_row_that_shows_it() {
        let (b, w) = text();
        assert_eq!([0, 7, 8, 13, 14, 18].map(|at| w.row(0, at)), [0, 0, 1, 1, 2, 2]);
        assert_eq!(w.row(1, 2), 0);
        assert_eq!([0, 1, 2].map(|row| &b.text()[w.span(&b, 0, row)]), ["one two ", "three ", "four"]);
        assert_eq!(w.rows().collect::<Vec<_>>(), [(0, 2), (2, 1)]);
    }

    #[test]
    fn a_step_goes_by_rows_as_shown_and_keeps_its_column() {
        let (b, w) = text();
        let step = |at, goal, down| w.stepped(&b, at, goal, if down { 1 } else { -1 }, 2);
        // `w` of two, down: `e` of three; four's end; `ab`'s end; back up.
        assert_eq!(step(5, None, true), Some((13, 5)), "the row's last character, not the next row");
        assert_eq!(step(13, Some(5), true), Some((18, 5)));
        assert_eq!(step(18, Some(5), true), Some((21, 5)));
        assert_eq!(step(21, Some(5), false), Some((18, 5)));
        assert_eq!(w.stepped(&b, 0, None, 99, 2), Some((22 + 6, 0)), "as far as there are rows");
        assert_eq!(w.stepped(&b, 0, None, 99, 1), Some((19, 0)), "no further than asked");
        assert_eq!((step(3, None, false), step(b.text().len(), None, true)), (None, None));
    }

    #[test]
    fn a_step_keeps_its_column_under_the_lines_indent() {
        let b = Buffer::new("  let a = one two\nabcdefgh");
        let w = Wraps::new(vec![Wrap { line: 0, starts: vec![10], indent: 2 }]);
        // `a`, column 6, down: `t` of two, four in under the indent; on to `g`, and back.
        assert_eq!(w.stepped(&b, 6, None, 1, 1), Some((14, 6)));
        assert_eq!(w.stepped(&b, 14, None, 1, 1), Some((18 + 6, 6)), "from where it is drawn");
        assert_eq!(w.stepped(&b, 24, Some(6), -1, 1), Some((14, 6)));
        assert_eq!(w.stepped(&b, 18, None, -1, 1), Some((10, 0)), "left of the indent: the row's first");
    }

    #[test]
    fn a_break_is_never_within_a_character_of_several() {
        // `a`, a thumb and its skin tone (8 bytes), `é` of two characters (3), `b`.
        let text = "a👍🏽e\u{301}b";
        assert_eq!(whole(text, [1, 5, 9, 10, 12, 40].into_iter()), [1, 9, 12]);
        assert_eq!(whole(text, [0, 5].into_iter()), [1]);
        assert!(whole("", [0].into_iter()).is_empty());
    }

    #[test]
    fn breaks_of_a_text_edited_since_cut_no_character() {
        let w = Wraps::new(vec![
            Wrap { line: 0, starts: vec![0, 3, 3, 90], indent: 0 },
            Wrap { line: 9, ..Wrap::default() },
        ]);
        let b = Buffer::new("éé");
        let rows: Vec<_> = (0..3).map(|row| &b.text()[w.span(&b, 0, row)]).collect();
        assert_eq!(rows.concat(), "éé");
        assert_eq!(w.rows().count(), 1);
    }
}
