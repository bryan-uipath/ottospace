//! Soft wrap: a line too long for its view shown over several rows, broken where the shell measured.
//! Its rows after the first are held as an inset under it (`insets`), so a view keeps one row height.
//! e.g. line 4 over 3 rows: line 5 shows at row 7.

use crate::buffer::Buffer;
use crate::insets::Inset;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A line shown over more than one row: the bytes in it where its second row and on start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wrap {
    pub line: u32,
    pub starts: Vec<u32>,
}

/// A view's wrapped lines, in order. As measured: a line edited since is only near until measured again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wraps(Vec<Wrap>);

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
        Wraps(wraps)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The rows its lines take past their first.
    pub fn insets(&self) -> Vec<Inset> {
        self.0.iter().map(|w| Inset { id: w.line, after: w.line, rows: w.starts.len() as u32 }).collect()
    }

    fn starts(&self, line: usize) -> &[u32] {
        self.0.iter().find(|wrap| wrap.line as usize == line).map_or(&[], |wrap| &wrap.starts)
    }

    /// The rows `line` takes past its first.
    pub fn more(&self, line: usize) -> u32 {
        self.starts(line).len() as u32
    }

    /// Which of `line`'s rows holds its byte `column`: at a break, the row it starts.
    pub fn row(&self, line: usize, column: usize) -> u32 {
        self.starts(line).iter().take_while(|at| **at as usize <= column).count() as u32
    }

    /// The bytes of `buffer` on row `row` of `line`, whole graphemes.
    pub fn span(&self, buffer: &Buffer, line: usize, row: u32) -> Range<usize> {
        let (start, len, starts) = (buffer.line_start(line), buffer.line(line).len(), self.starts(line));
        let at = |n: usize| starts.get(n).map_or(start + len, |at| buffer.snap(start + (*at as usize).min(len)));
        let from = if row == 0 { start } else { at(row as usize - 1) };
        from..at(row as usize).max(from)
    }

    /// The byte at grapheme `want` of row `row` of `line`, else its last place: the line's end, or on
    /// a row that goes on, before its last character (after it is the next row).
    pub fn at_column(&self, buffer: &Buffer, line: usize, row: u32, want: usize) -> usize {
        let span = self.span(buffer, line, row);
        let text = &buffer.text()[span.clone()];
        let last = match self.starts(line).len() > row as usize {
            true => text.grapheme_indices(true).next_back().map_or(0, |(at, _)| at),
            false => text.len(),
        };
        span.start + text.grapheme_indices(true).nth(want).map_or(last, |(at, _)| at.min(last))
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
        let from = self.span(buffer, line, row).start.min(head);
        let want = goal.unwrap_or_else(|| buffer.text()[from..head].graphemes(true).count());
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
        let wraps = [Wrap { line: 0, starts: vec![8, 14] }, Wrap { line: 2, starts: vec![6] }];
        (Buffer::new("one two three four\nab\né é é"), Wraps::new(wraps.to_vec()))
    }

    #[test]
    fn a_byte_is_on_the_row_that_shows_it() {
        let (b, w) = text();
        assert_eq!([0, 7, 8, 13, 14, 18].map(|at| w.row(0, at)), [0, 0, 1, 1, 2, 2]);
        assert_eq!(w.row(1, 2), 0);
        assert_eq!([0, 1, 2].map(|row| &b.text()[w.span(&b, 0, row)]), ["one two ", "three ", "four"]);
        assert_eq!(w.insets(), [Inset { id: 0, after: 0, rows: 2 }, Inset { id: 2, after: 2, rows: 1 }]);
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
    fn breaks_of_a_text_edited_since_cut_no_character() {
        let w = Wraps::new(vec![Wrap { line: 0, starts: vec![0, 3, 3, 90] }, Wrap { line: 9, starts: vec![] }]);
        let b = Buffer::new("éé");
        let rows: Vec<_> = (0..3).map(|row| &b.text()[w.span(&b, 0, row)]).collect();
        assert_eq!(rows.concat(), "éé");
        assert_eq!(w.insets().len(), 1);
    }
}
