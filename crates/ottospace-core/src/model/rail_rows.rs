//! The keyboard in the code view's files: ⌃⌘C gives it them, `j` `k` move, ↵ opens, Esc goes back: from a
//! diff opened so to its row, from there to where the keyboard came from. Design: `docs/ai/side-rail/plan.md`.

use super::rail_review::{Line, Step};
use super::side_rail::Act;
use super::{Effect, Model};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Rows {
    /// They have the keyboard though a diff is open beside them.
    pub(super) on: bool,
    /// The keyboard came by them: Esc in the diff goes back to them.
    pub(super) back: bool,
    /// The row it was on last, as what a click on it does: `Step::File` or `Step::Folder`.
    pub(super) at: Option<Step>,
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
        let place = |of: &Step| lines.iter().position(|line| self.rail_row_of(line).as_ref() == Some(of));
        let last = self.side_rail.reading.rows.at.as_ref().and_then(place);
        last.or_else(|| place(&self.rail_open_row()?))
            .or_else(|| lines.iter().position(|line| matches!(line, Line::File { .. })))
            .or_else(|| lines.iter().position(|line| !matches!(line, Line::Group { .. })))
    }

    fn rail_open_row(&self) -> Option<Step> {
        self.rail_open().map(|open| match open.brief {
            true => Step::Brief,
            false => Step::File { path: open.path.clone(), local: self.rail_is_local() },
        })
    }

    fn rail_row_of(&self, line: &Line) -> Option<Step> {
        match line {
            Line::Group { .. } => None,
            Line::Brief { .. } => Some(Step::Brief),
            Line::Folder { path, local, .. } => Some(Step::Folder { path: path.clone(), local: *local }),
            Line::File { at, local, .. } => {
                Some(Step::File { path: self.rail_files().get(*at)?.path.clone(), local: *local })
            }
        }
    }

    /// Esc in its diff, back to the row it was opened from; none: Esc is not theirs.
    pub fn rail_escape(&self) -> Option<Act> {
        // From a commit of the history, back to it.
        if self.rail_past().is_some() && (self.rail_keys() || self.rail_rows_keys()) {
            return Some(Act::Review(Step::Commit { id: None }));
        }
        let back = self.rail_keys() && self.side_rail.reading.rows.back;
        back.then_some(Act::Review(Step::Rows { on: true }))
    }

    /// The keyboard to the files: from the open diff to its row, from elsewhere to the last one.
    pub(super) fn rail_rows_start(&mut self) {
        let from = if self.rail_keys() { self.rail_open_row() } else { None };
        // What is in their place gives way.
        self.rail_places_open(false);
        let reading = &mut self.side_rail.reading;
        reading.listed = false;
        (reading.rows.on, reading.rows.back) = (true, true);
        reading.rows.at = from.or(reading.rows.at.take());
    }

    /// The keyboard went elsewhere: the next Esc is not theirs.
    pub(super) fn rail_rows_end(&mut self) {
        let rows = &mut self.side_rail.reading.rows;
        (rows.on, rows.back) = (false, false);
    }

    /// The user clicked a file or its diff: that has the keyboard, and they start there next.
    pub(super) fn rail_rows_clicked(&mut self) {
        self.side_rail.reading.rows = Rows::default();
    }

    /// `j` or `k`: the next row down or up, over the groups' headings; at an end, it stays.
    pub(super) fn rail_row_move(&mut self, down: bool) {
        if let Some(at) = self.rail_history_row() {
            self.side_rail.reading.rows.at = self.rail_history_step(at, Some(down));
            return;
        }
        let lines = self.rail_lines();
        let Some(at) = self.rail_row(&lines) else { return };
        let row = |line: &Line| self.rail_row_of(line);
        let next = match down {
            true => lines[at + 1..].iter().find_map(row),
            false => lines[..at].iter().rev().find_map(row),
        };
        self.side_rail.reading.rows.at = next.or_else(|| row(&lines[at]));
    }

    /// Space: as a click on the row's box.
    pub(super) fn rail_row_done(&mut self, effects: &mut Vec<Effect>) {
        let lines = self.rail_lines();
        let Some(row) = self.rail_row(&lines).and_then(|at| self.rail_row_of(&lines[at])) else { return };
        let folder = matches!(row, Step::Folder { .. });
        match row {
            Step::Folder { path, local } | Step::File { path, local } => {
                self.rail_step(Step::Done { path, folder, local }, effects)
            }
            _ => self.rail_step(Step::BriefDone, effects),
        }
    }

    /// ↵: as a click on the row, but Esc comes back to it.
    pub(super) fn rail_row_open(&mut self, effects: &mut Vec<Effect>) {
        let lines = self.rail_lines();
        let row = match self.rail_history_row() {
            Some(at) => self.rail_history_step(at, None),
            None => self.rail_row(&lines).and_then(|at| self.rail_row_of(&lines[at])),
        };
        let Some(row) = row else { return };
        self.rail_step(row.clone(), effects);
        let rows = &mut self.side_rail.reading.rows;
        rows.back |= matches!(row, Step::File { .. } | Step::Brief | Step::Commit { .. });
        rows.at = Some(row);
    }
}
