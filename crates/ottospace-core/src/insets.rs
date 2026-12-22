//! Insets: openings between a viewer's lines (a comment, later a code lens), each a whole number
//! of rows, so its list keeps one row height. Maps the file's rows to the rows on show and back.
//! e.g. an inset of 2 rows after line 4: line 5 shows at row 7. Design: `docs/ai/editor/plan.md`.

use serde::{Deserialize, Serialize};

/// An opening under a row: whose it is (a comment's id), and how many rows it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A view's insets, in the order they show.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Insets(Vec<Inset>);

impl Insets {
    /// By row, those under one row in the order given; one of no rows is none.
    pub fn new(mut insets: Vec<Inset>) -> Self {
        insets.retain(|inset| inset.rows > 0);
        insets.sort_by_key(|inset| inset.after);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insets(of: &[(u32, u32)]) -> Insets {
        Insets::new(of.iter().zip(1..).map(|(&(after, rows), id)| Inset { id, after, rows }).collect())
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
