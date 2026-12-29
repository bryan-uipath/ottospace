//! The keyboard in the code view's files: ⌃⌘C gives it them, `j` `k` move, ↵ opens, Esc goes back: from a
//! diff opened so to its row, from there to where the keyboard came from. Design: `docs/ai/side-rail/plan.md`.

use super::rail_review::{Line, Step};
use super::side_rail::Act;
use super::{Effect, Model};
use crate::changes::Area;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Rows {
    /// They have the keyboard though a diff is open beside them.
    pub(super) on: bool,
    /// The keyboard came by them: Esc in the diff goes back to them.
    pub(super) back: bool,
    /// The row it was on last.
    at: Option<Row>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    path: String,
    folder: bool,
    local: bool,
}

impl Model {
    /// ⌃⌘C: the code view in sight on the rail's display gets the keyboard, else it opens or closes.
    pub fn code_key(&self) -> Act {
        let waits = self.side_rail_code_seen() && !self.rail_window_keys();
        if waits { Act::Review(Step::Rows { on: true }) } else { Act::Code }
    }

    /// The code view's own window has the keyboard, as the shell said last.
    pub fn rail_window_keys(&self) -> bool {
        self.side_rail.reading.keys
    }

    /// The keyboard came to the code view by its files: a diff closed leaves it to them.
    pub fn rail_rows_came(&self) -> bool {
        self.side_rail.reading.rows.back
    }

    /// Its files have the keyboard: no diff is open, or it was given them.
    pub fn rail_rows_keys(&self) -> bool {
        (self.rail_window_keys() || self.code_reads())
            && self.rail_page().is_some()
            && !self.rail_places_shown()
            && !self.rail_callers_listed()
            && (self.side_rail.reading.rows.on || self.rail_open().is_none())
    }

    /// The row of `lines` (`rail_lines`) the keyboard is on: the last one, else the open file's, else the first file's.
    pub fn rail_row(&self, lines: &[Line]) -> Option<usize> {
        if !self.rail_rows_keys() {
            return None;
        }
        let rows: Vec<Option<Row>> = lines.iter().map(|line| self.rail_row_of(line)).collect();
        let place = |of: &Row| rows.iter().position(|row| row.as_ref() == Some(of));
        let last = self.side_rail.reading.rows.at.as_ref().and_then(place);
        let first = || lines.iter().position(|line| matches!(line, Line::File { .. }));
        let first = || first().or_else(|| rows.iter().position(Option::is_some));
        last.or_else(|| place(&self.rail_open_row()?)).or_else(first)
    }

    fn rail_open_row(&self) -> Option<Row> {
        let local = self.rail_is_local();
        self.rail_open().map(|open| Row { path: open.path.clone(), folder: false, local })
    }

    fn rail_row_of(&self, line: &Line) -> Option<Row> {
        match line {
            Line::Group { .. } => None,
            Line::Folder { path, local, .. } => Some(Row { path: path.clone(), folder: true, local: *local }),
            Line::File { at, local, .. } => {
                Some(Row { path: self.rail_files().get(*at)?.path.clone(), folder: false, local: *local })
            }
        }
    }

    /// Esc in its diff, back to the row it was opened from; none: Esc is not theirs.
    pub fn rail_escape(&self) -> Option<Act> {
        let back = self.rail_keys() && self.side_rail.reading.rows.back;
        back.then_some(Act::Review(Step::Rows { on: true }))
    }

    pub(super) fn rail_rows_step(&mut self, on: bool) {
        if on {
            // What is in their place gives way, and the open file is where they start.
            self.side_rail.reading.listed = false;
            self.rail_places_open(false);
            if let Some(row) = self.rail_open_row() {
                self.side_rail.reading.rows.at = Some(row);
            }
            self.side_rail.reading.rows.back = true;
        }
        self.side_rail.reading.rows.on = on;
    }

    /// The keyboard went elsewhere: the next Esc is not theirs.
    pub(super) fn rail_rows_end(&mut self) {
        let rows = &mut self.side_rail.reading.rows;
        (rows.on, rows.back) = (false, false);
    }

    /// `j` or `k`: over the groups' headings, to the last or first row and no further.
    pub(super) fn rail_row_move(&mut self, delta: i32) {
        let lines = self.rail_lines();
        let Some(at) = self.rail_row(&lines) else { return };
        let ahead: Vec<Row> = match delta > 0 {
            true => lines[at + 1..].iter().filter_map(|line| self.rail_row_of(line)).collect(),
            false => lines[..at].iter().rev().filter_map(|line| self.rail_row_of(line)).collect(),
        };
        let steps = delta.unsigned_abs() as usize;
        let to = ahead.into_iter().take(steps).last().or_else(|| self.rail_row_of(&lines[at]));
        self.side_rail.reading.rows.at = to;
    }

    /// ↵: a folder folds or unfolds; a file's diff opens with the keyboard.
    pub(super) fn rail_row_open(&mut self, effects: &mut Vec<Effect>) {
        let lines = self.rail_lines();
        let Some(row) = self.rail_row(&lines).and_then(|at| self.rail_row_of(&lines[at])) else { return };
        self.side_rail.reading.rows.at = Some(row.clone());
        let Row { path, folder, local } = row;
        if folder {
            return self.rail_step(Step::Folder { path, local }, effects);
        }
        self.rail_file(if local { Area::Uncommitted } else { Area::Branch }, &path, None);
        let rows = &mut self.side_rail.reading.rows;
        (rows.on, rows.back) = (false, true);
    }
}
