//! Insets: openings between a viewer's lines (a comment, later a code lens), each a whole number
//! of rows, so its list keeps one row height. Maps the file's rows to the rows on show and back.
//! e.g. an inset of 2 rows after line 4: line 5 shows at row 7. A fold is the other way: rows shown
//! as one. A line too long for the view (`wraps`) takes more rows itself, before any inset under it. Design: `docs/ai/editor/plan.md`.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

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
    /// Row `slice`, from 0, of those the file's row `line` takes past its first.
    Wrap { line: u32, slice: u32 },
    /// Row `slice`, from 0, of the inset at `index`.
    Inset { index: usize, slice: u32 },
    /// The file's rows `first` to `last`, folded into this one.
    Fold { first: u32, last: u32 },
}

/// The most rows a view's insets take together.
const MOST: u32 = 1 << 20;

/// A view's insets, in the order they show, and its folds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Insets {
    all: Vec<Inset>,
    /// First and last row of each, in order, apart, no inset opening within one.
    #[serde(skip)]
    folds: Vec<[u32; 2]>,
    /// Each line over more than one row, in order, and the rows past their first of those above it, then
    /// of it too.
    #[serde(skip)]
    wraps: Arc<[[u32; 3]]>,
}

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
        Insets { all: insets, ..Insets::default() }
    }

    /// With `wraps` in place of its own: each line, in order, and the rows it takes past its first.
    pub fn wrapping(mut self, wraps: impl Iterator<Item = (u32, u32)>) -> Self {
        let mut sum = 0u32;
        let summed = wraps.filter(|(_, rows)| *rows > 0).map(|(line, rows)| {
            let above = sum;
            sum = sum.saturating_add(rows).min(MOST);
            [line, above, sum]
        });
        self.wraps = summed.collect();
        self
    }

    /// The rows the lines above `row` take past their first.
    fn wrapped_above(&self, row: u32) -> u32 {
        let above = self.wraps.partition_point(|[line, ..]| *line < row);
        self.wraps[..above].last().map_or(0, |[.., sum]| *sum)
    }

    /// Where the file's `row` is among the lines alone, no inset or fold between them.
    fn unfolded(&self, row: u32) -> u32 {
        row.saturating_add(self.wrapped_above(row))
    }

    /// The rows `row` takes past its first: none, folded.
    pub fn wrapped(&self, row: u32) -> u32 {
        if self.fold_of(row).is_some() { 0 } else { self.within([row, row]) }
    }

    /// The rows under the first of the file's rows `first` to `last`, as they are with no fold.
    pub fn within(&self, [first, last]: [u32; 2]) -> u32 {
        self.unfolded(last.saturating_add(1)).saturating_sub(self.unfolded(first).saturating_add(1))
    }

    /// What row `n`, from 0, of those is.
    pub fn within_at(&self, first: u32, n: u32) -> Shown {
        self.in_lines(self.unfolded(first).saturating_add(1).saturating_add(n))
    }

    /// What is at row `at` of the lines alone, no inset or fold between them.
    fn in_lines(&self, at: u32) -> Shown {
        let from = self.wraps.partition_point(|[line, above, _]| line.saturating_add(*above) <= at);
        let Some(&[line, above, sum]) = self.wraps[..from].last() else { return Shown::Line(at) };
        match at - line.saturating_add(above) {
            0 => Shown::Line(line),
            past if past <= sum - above => Shown::Wrap { line, slice: past - 1 },
            _ => Shown::Line(at - sum),
        }
    }

    /// With `folds` (in order, apart) in place of its own: one an inset opens within stays open.
    pub fn folding(mut self, mut folds: Vec<[u32; 2]>) -> Self {
        folds.retain(|&[first, last]| first < last && !self.all.iter().any(|i| first <= i.after && i.after <= last));
        self.folds = folds;
        self
    }

    pub fn folds(&self) -> &[[u32; 2]] {
        &self.folds
    }

    /// The fold the file's `row` is in.
    pub fn fold_of(&self, row: u32) -> Option<[u32; 2]> {
        self.folds.iter().copied().find(|&[first, last]| first <= row && row <= last)
    }

    /// The rows its folds hide.
    pub fn less(&self) -> u32 {
        self.folds.iter().map(|fold| self.within(*fold)).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&Inset> {
        self.all.get(index)
    }

    /// The rows its insets and its lines' next rows add.
    pub fn rows(&self) -> u32 {
        let wrapped = self.wraps.last().map_or(0, |[.., sum]| *sum);
        self.all.iter().fold(wrapped, |sum, inset| sum.saturating_add(inset.rows))
    }

    /// Where the file's `row` shows: folded, where its fold does.
    pub fn shown(&self, row: u32) -> u32 {
        let row = self.fold_of(row).map_or(row, |[first, _]| first);
        let hidden: u32 = self.folds.iter().take_while(|fold| fold[0] < row).map(|fold| self.within(*fold)).sum();
        let above = self.all.iter().take_while(|inset| inset.after < row);
        above.fold(self.unfolded(row) - hidden, |at, inset| at.saturating_add(inset.rows))
    }

    /// What shows at row `at`.
    pub fn at(&self, at: u32) -> Shown {
        let (mut added, mut hidden, mut folds) = (0u32, 0u32, self.folds.iter().peekable());
        // Each inset after the folds above it, then the folds under them all.
        for index in 0..=self.all.len() {
            let inset = self.all.get(index);
            while let Some(&[first, last]) = folds.next_if(|fold| inset.is_none_or(|inset| fold[0] <= inset.after)) {
                match (self.unfolded(first) - hidden).saturating_add(added) {
                    start if at < start => return self.in_lines(at - added + hidden),
                    start if at == start => return Shown::Fold { first, last },
                    _ => hidden += self.within([first, last]),
                }
            }
            let Some(inset) = inset else { break };
            let under = inset.after.saturating_add(1);
            let start = (self.unfolded(under) - hidden).saturating_add(added);
            if at < start {
                break;
            }
            if at - start < inset.rows {
                return Shown::Inset { index, slice: at - start };
            }
            added = added.saturating_add(inset.rows);
        }
        self.in_lines((at - added).saturating_add(hidden))
    }

    /// The file's row at `at`, a fold's first, or the one an inset there opens under.
    pub fn row(&self, at: u32) -> u32 {
        match self.at(at) {
            Shown::Line(row) | Shown::Wrap { line: row, .. } | Shown::Fold { first: row, .. } => row,
            Shown::Inset { index, .. } => self.all[index].after,
        }
    }

    /// Where what shows at `at` shows in `next`: the line, or the inset's same row; gone, the line
    /// it opened under.
    pub fn moved(&self, at: u32, next: &Insets) -> u32 {
        let (index, slice) = match self.at(at) {
            Shown::Line(row) | Shown::Fold { first: row, .. } => return next.shown(row),
            Shown::Wrap { line, slice } => return next.shown(line).saturating_add((slice + 1).min(next.wrapped(line))),
            Shown::Inset { index, slice } => (index, slice),
        };
        let was = self.all[index];
        match next.span(was.id) {
            Some([first, last]) => (first + slice).min(last),
            None => next.shown(was.after).saturating_add(next.wrapped(was.after)),
        }
    }

    /// The view's top in `next`, of `top` here, for the file's row `held` to stay where it shows. A top within
    /// the rows of `held`, now folded: the fold's.
    pub fn holding(&self, next: &Insets, held: u32, top: u32) -> u32 {
        let (was, now) = (self.shown(held), next.shown(held));
        if top > was && top - was <= self.wrapped(held) && next.fold_of(held).is_some() {
            return now;
        }
        top.saturating_add(now).saturating_sub(was)
    }

    /// The first and last row inset `id` takes on show.
    pub fn span(&self, id: u32) -> Option<[u32; 2]> {
        let index = self.all.iter().position(|inset| inset.id == id)?;
        let Inset { after, rows, .. } = self.all[index];
        let above = self.all[..index].iter().filter(|inset| inset.after == after).map(|inset| inset.rows);
        let first = self.shown(after).saturating_add(1 + self.wrapped(after)).saturating_add(above.sum());
        Some([first, first.saturating_add(rows - 1)])
    }

    /// The line at `at`, else (an inset's row) the nearest the way of `down`, else the other way,
    /// within rows `top` to `bottom` of a file ending at line `end`. `None`: only insets show there.
    pub fn line_near(&self, at: u32, [top, bottom]: [u32; 2], end: u32, down: bool) -> Option<u32> {
        let above = match self.at(at) {
            Shown::Line(row) | Shown::Fold { first: row, .. } => return Some(row.min(end)),
            Shown::Wrap { line, .. } => line,
            Shown::Inset { index, .. } => self.all[index].after,
        };
        let before = Some(above).filter(|row| self.shown(*row) >= top);
        let after = Some(above.saturating_add(1)).filter(|row| *row <= end && self.shown(*row) <= bottom);
        if down { after.or(before) } else { before.or(after) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each row shows, found the slow way: every line's rows, then the insets under it.
    #[test]
    fn a_wrapped_line_takes_its_rows_before_the_insets_under_it() {
        let wraps = [(0, 1), (3, 2), (4, 1)];
        let all = insets(&[(0, 2), (2, 1), (3, 1), (3, 2)]).wrapping(wraps.into_iter());
        let mut rows = Vec::new();
        for line in 0..7 {
            assert_eq!(all.shown(line), rows.len() as u32, "line {line}");
            rows.push(Shown::Line(line));
            let more = wraps.iter().find(|(at, _)| *at == line).map_or(0, |(_, more)| *more);
            rows.extend((0..more).map(|slice| Shown::Wrap { line, slice }));
            for (index, inset) in all.all.iter().enumerate().filter(|(_, inset)| inset.after == line) {
                assert_eq!(all.span(inset.id), Some([rows.len() as u32, rows.len() as u32 + inset.rows - 1]));
                rows.extend((0..inset.rows).map(|slice| Shown::Inset { index, slice }));
            }
        }
        assert_eq!((0..rows.len() as u32).map(|at| all.at(at)).collect::<Vec<_>>(), rows);
        assert_eq!(all.rows() as usize, rows.len() - 7);
        // Wider, line 3 on one row: what was on its third is at its end.
        let wider = all.clone().wrapping([(0, 1)].into_iter());
        assert_eq!(wider.at(all.moved(all.shown(3) + 2, &wider)), Shown::Line(3));
    }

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

    #[test]
    fn a_fold_shows_its_rows_as_one() {
        let all = insets(&[(2, 3), (30, 2)]).folding(vec![[5, 14], [20, 29]]);
        assert_eq!((all.less(), all.shown(5), all.shown(9), all.shown(15)), (18, 8, 8, 9));
        assert_eq!((all.at(8), all.row(8)), (Shown::Fold { first: 5, last: 14 }, 5));
        assert_eq!((all.at(9), all.at(14)), (Shown::Line(15), Shown::Fold { first: 20, last: 29 }));
        assert_eq!((all.shown(30), all.span(2), all.shown(31)), (15, Some([16, 17]), 18));
        assert_eq!((all.moved(8, &insets(&[])), all.fold_of(14), all.fold_of(15)), (5, Some([5, 14]), None));
        assert!(insets(&[(7, 1)]).folding(vec![[5, 14]]).folds().is_empty(), "an inset opens within it");
    }

    /// Every row on show is one line, one fold or one slice, in order, and a line's place maps back to it.
    #[test]
    fn lines_and_slices_round_trip() {
        for seed in 0u32..200 {
            let pick = |n: u32, of: u32| (seed.wrapping_mul(2_654_435_761).wrapping_add(n * 40_503) >> 7) % of;
            let of: Vec<_> = (0..pick(9, 6)).map(|n| (pick(n, 20), pick(n + 50, 5))).collect();
            let folds = [[pick(70, 5), 5 + pick(71, 3)], [9, 9 + pick(72, 4)], [14 + pick(73, 3), 18]];
            let wraps = (0..20).map(|line| (line, pick(line + 80, 4).saturating_sub(1)));
            let all = insets(&of).folding(folds.to_vec()).wrapping(wraps.clone());
            let (mut line, mut slices, mut hidden) = (0, 0, 0);
            for at in 0..20 + all.rows() - all.less() {
                match all.at(at) {
                    Shown::Fold { first, last } => {
                        assert_eq!((first, all.shown(first), all.shown(last)), (line, at, at), "{of:?}");
                        // The rows it hides, found one by one.
                        let rows = (first..=last).flat_map(|line| {
                            let more = wraps.clone().nth(line as usize).map_or(0, |(_, rows)| rows);
                            let next = (0..more).map(move |slice| Shown::Wrap { line, slice });
                            [Shown::Line(line)].into_iter().chain(next)
                        });
                        let under: Vec<_> = rows.skip(1).collect();
                        let within = all.within([first, last]);
                        assert_eq!((0..within).map(|n| all.within_at(first, n)).collect::<Vec<_>>(), under);
                        (line, hidden) = (last + 1, hidden + within - (last - first));
                    }
                    Shown::Line(row) => {
                        assert_eq!((row, all.shown(row)), (line, at), "{of:?}");
                        line += 1;
                    }
                    Shown::Wrap { line: of, slice } => {
                        assert!(of + 1 == line && slice < all.wrapped(of), "{of:?}");
                        slices += 1;
                    }
                    Shown::Inset { index, slice } => {
                        assert!(all.get(index).is_some_and(|i| slice < i.rows && i.after + 1 == line), "{of:?}");
                        slices += 1;
                    }
                }
            }
            assert_eq!((line, slices + hidden), (20, all.rows()), "{of:?}");
        }
    }
}
