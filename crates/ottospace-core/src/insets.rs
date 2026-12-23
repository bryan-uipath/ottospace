//! Insets: openings between a viewer's lines (a comment, later a code lens), each a whole number
//! of rows, so its list keeps one row height. Maps the file's rows to the rows on show and back.
//! e.g. an inset of 2 rows after line 4: line 5 shows at row 7. Design: `docs/ai/editor/plan.md`.

use serde::{Deserialize, Serialize};

/// An opening under a row: whose it is (a comment's id), and how many rows it takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inset {
    pub id: u32,
    /// The file's row it opens under, from 0.
    pub after: u32,
    pub rows: u32,
}

/// What a row on show is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The file's row.
    Line(u32),
    /// Row `slice`, from 0, of the inset at `index`.
    Inset { index: usize, slice: u32 },
}

/// The most rows a view's insets take together.
const MOST: u32 = 1 << 20;

/// A view's insets, in the order they show.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Insets(Vec<Inset>);

impl Insets {
    /// Of a view of `rows` rows: by row, those under one row in the order given. One of no rows, or
    /// under no row of the view, is none; past `MOST` rows in all they are cut, so no sum wraps.
    pub fn new(mut insets: Vec<Inset>, rows: u32) -> Self {
        insets.sort_by_key(|inset| inset.after);
        let mut left = MOST;
        insets.retain_mut(|inset| {
            let fits = inset.after < rows;
            inset.rows = inset.rows.min(if fits { left } else { 0 });
            left -= inset.rows;
            inset.rows > 0
        });
        Insets(insets)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Inset> {
        self.0.get(index)
    }

    /// The rows they add.
    pub fn rows(&self) -> u32 {
        self.0.iter().fold(0, |sum, inset| sum.saturating_add(inset.rows))
    }

    /// Where the file's `row` shows.
    pub fn shown(&self, row: u32) -> u32 {
        let above = self.0.iter().take_while(|inset| inset.after < row);
        above.fold(row, |at, inset| at.saturating_add(inset.rows))
    }

    /// What shows at row `at`.
    pub fn at(&self, at: u32) -> Shown {
        let mut added = 0u32;
        for (index, inset) in self.0.iter().enumerate() {
            let start = inset.after.saturating_add(1).saturating_add(added);
            if at < start {
                break;
            }
            if at - start < inset.rows {
                return Shown::Inset { index, slice: at - start };
            }
            added = added.saturating_add(inset.rows);
        }
        Shown::Line(at - added)
    }

    /// The file's row at `at`, or the one an inset there opens under.
    pub fn row(&self, at: u32) -> u32 {
        match self.at(at) {
            Shown::Line(row) => row,
            Shown::Inset { index, .. } => self.0[index].after,
        }
    }

    /// Where what shows at `at` shows in `next`: the line, or the inset's same row; gone, the line
    /// it opened under.
    pub fn moved(&self, at: u32, next: &Insets) -> u32 {
        let (index, slice) = match self.at(at) {
            Shown::Line(row) => return next.shown(row),
            Shown::Inset { index, slice } => (index, slice),
        };
        let was = self.0[index];
        match next.span(was.id) {
            Some([first, last]) => (first + slice).min(last),
            None => next.shown(was.after),
        }
    }

    /// The first and last row inset `id` takes on show.
    pub fn span(&self, id: u32) -> Option<[u32; 2]> {
        let index = self.0.iter().position(|inset| inset.id == id)?;
        let above = self.0[..index].iter().map(|inset| inset.rows).sum::<u32>();
        let first = self.0[index].after.saturating_add(1).saturating_add(above);
        Some([first, first.saturating_add(self.0[index].rows - 1)])
    }

    /// The line at `at`, else (an inset's row) the nearest the way of `down`, else the other way,
    /// within rows `top` to `bottom` of a file ending at line `end`. `None`: only insets show there.
    pub fn line_near(&self, at: u32, [top, bottom]: [u32; 2], end: u32, down: bool) -> Option<u32> {
        let above = match self.at(at) {
            Shown::Line(row) => return Some(row.min(end)),
            Shown::Inset { index, .. } => self.0[index].after,
        };
        let before = Some(above).filter(|row| self.shown(*row) >= top);
        let after = Some(above.saturating_add(1)).filter(|row| *row <= end && self.shown(*row) <= bottom);
        if down { after.or(before) } else { before.or(after) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insets(of: &[(u32, u32)]) -> Insets {
        Insets::new(of.iter().zip(1..).map(|(&(after, rows), id)| Inset { id, after, rows }).collect(), 1000)
    }

    #[test]
    fn none_leaves_every_row_where_it_is() {
        let none = insets(&[(3, 0)]);
        assert!(none.is_empty());
        assert_eq!((none.shown(7), none.at(7), none.rows()), (7, Shown::Line(7), 0));
    }

    #[test]
    fn an_inset_moves_the_rows_under_it_down() {
        let one = insets(&[(4, 2)]);
        assert_eq!((one.shown(4), one.shown(5)), (4, 7));
        assert_eq!(one.at(5), Shown::Inset { index: 0, slice: 0 });
        assert_eq!(one.at(6), Shown::Inset { index: 0, slice: 1 });
        assert_eq!((one.at(7), one.row(6)), (Shown::Line(5), 4));
    }

    #[test]
    fn two_under_one_row_stack_in_order() {
        let two = insets(&[(4, 2), (4, 3), (0, 1)]);
        assert_eq!(two.at(1), Shown::Inset { index: 0, slice: 0 });
        assert_eq!(two.get(1).map(|i| i.id), Some(1));
        assert_eq!(two.at(6), Shown::Inset { index: 1, slice: 0 });
        assert_eq!(two.at(8), Shown::Inset { index: 2, slice: 0 });
        assert_eq!((two.shown(5), two.at(11)), (11, Shown::Line(5)));
    }

    #[test]
    fn one_under_no_row_is_none_and_no_sum_wraps() {
        let at = |id: u32, after: u32, rows: u32| Inset { id, after, rows };
        let all = Insets::new(vec![at(1, 9, 2), at(2, 0, u32::MAX), at(3, 5, u32::MAX)], 9);
        assert_eq!((all.rows(), all.get(1)), (MOST, None));
        assert_eq!((all.shown(8), all.at(8 + MOST)), (8 + MOST, Shown::Line(8)));
    }

    #[test]
    fn what_shows_at_a_row_is_found_again_once_they_change() {
        let (was, wider) = (insets(&[(4, 10), (20, 2)]), insets(&[(4, 3), (20, 2)]));
        assert_eq!((was.span(1), was.span(2)), (Some([5, 14]), Some([31, 32])));
        assert_eq!((was.moved(7, &wider), was.moved(14, &wider)), (7, 7), "the same words, or its last");
        assert_eq!((was.moved(15, &wider), was.moved(9, &insets(&[]))), (8, 4));
    }

    /// Every row on show is one line or one slice, in order, and a line's place maps back to it.
    #[test]
    fn lines_and_slices_round_trip() {
        for seed in 0u32..200 {
            let pick = |n: u32, of: u32| (seed.wrapping_mul(2_654_435_761).wrapping_add(n * 40_503) >> 7) % of;
            let of: Vec<_> = (0..pick(9, 6)).map(|n| (pick(n, 20), pick(n + 50, 5))).collect();
            let all = insets(&of);
            let (mut line, mut slices) = (0, 0);
            for at in 0..20 + all.rows() {
                match all.at(at) {
                    Shown::Line(row) => {
                        assert_eq!((row, all.shown(row)), (line, at), "{of:?}");
                        line += 1;
                    }
                    Shown::Inset { index, slice } => {
                        assert!(all.get(index).is_some_and(|i| slice < i.rows && i.after + 1 == line), "{of:?}");
                        slices += 1;
                    }
                }
            }
            assert_eq!((line, slices), (20, all.rows()), "{of:?}");
        }
    }
}
