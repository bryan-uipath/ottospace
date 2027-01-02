//! The places to fill in of a snippet taken from the completion list (`completion`): ⇥ goes to the next, ⇧⇥ back.
//! Until the last is reached, or the caret is elsewhere.

use super::{Effect, Model, PaneId};
use crate::buffer::Splice;
use crate::caret::Caret;
use crate::snippet::Stop;
use crate::vim_edit::Mode;
use std::ops::Range;

/// A snippet being filled in.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stops {
    pane: PaneId,
    file: String,
    /// In the text's order, bytes of the file: never one in another.
    all: Vec<Stop>,
    /// The one the caret is in.
    at: usize,
}

impl Stops {
    /// The one whose turn is next, or was before.
    fn next(&self, back: bool) -> Option<usize> {
        let turn = self.all[self.at].0;
        let turns = self.all.iter().map(|(turn, _)| *turn);
        let to = if back { turns.filter(|of| *of < turn).max() } else { turns.filter(|of| *of > turn).min() };
        to.and_then(|to| self.all.iter().position(|(turn, _)| *turn == to))
    }

    /// As the text changed. False: more than what is in one stop, or beside them, did. `past`: what was put in right at a
    /// byte goes before it, as an import does.
    fn moved(&mut self, splice: &Splice, past: bool) -> bool {
        let (from, to, at) = (splice.at, splice.at + splice.removed, self.at);
        let here = &self.all[at].1;
        // Typed in the caret's: those at its very end go after it.
        let above = past && splice.removed == 0 && from == here.start;
        let within = here.start <= from && to <= here.end && !above;
        let more = |byte: usize| byte + splice.inserted - splice.removed;
        self.all.iter_mut().enumerate().all(|(n, (_, range))| {
            let beside = to <= range.start || range.end <= from;
            if within && n == at {
                range.end = more(range.end);
            } else if if within { n > at } else { to <= range.start } {
                *range = more(range.start)..more(range.end);
            }
            within || beside
        })
    }
}

impl Model {
    /// `stops`, in the text just typed from byte `from` in viewer `pane`: to be filled in.
    pub(super) fn stops_begin(&mut self, pane: PaneId, file: &str, from: usize, mut all: Vec<Stop>) {
        all.iter_mut().for_each(|(_, at)| *at = at.start + from..at.end + from);
        let first = all.iter().enumerate().min_by_key(|(_, (turn, _))| *turn).map(|(at, _)| at);
        self.language.stops = first.map(|at| Stops { pane, file: file.into(), all, at });
    }

    /// The caret to the first stop.
    pub(super) fn stop_first(&mut self, effects: &mut Vec<Effect>) {
        if let Some(at) = self.language.stops.as_ref().map(|stops| stops.at) {
            self.stop_at(at, effects);
        }
    }

    pub(super) fn stop_go(&mut self, back: bool, effects: &mut Vec<Effect>) {
        let to = self.language.stops.as_ref().and_then(|stops| stops.next(back));
        if let Some(to) = to {
            self.stop_at(to, effects);
        }
    }

    /// The caret to stop `at`, what it holds selected; the last ends them.
    fn stop_at(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let Some(stops) = &mut self.language.stops else { return };
        stops.at = at;
        let (pane, Range { start, end }) = (stops.pane, stops.all[at].1.clone());
        if stops.next(false).is_none() {
            self.language.stops = None;
        }
        let Some(buffer) = self.doc(pane).map(|doc| &doc.buffer) else { return };
        let now = Caret::span(buffer.snap(start), buffer.snap(end), None);
        // There already: what is typed goes on, one undo step and one `.` in vim.
        let same = |caret: &Caret| (caret.anchor, caret.head) == (now.anchor, now.head);
        if !self.viewer(pane).and_then(|view| view.caret.as_ref()).is_some_and(same) {
            self.vim_put(pane, now, effects);
        }
    }

    /// The caret of viewer `pane` is in a snippet's stop, with another to go to.
    pub(super) fn stops_in(&self, pane: PaneId) -> bool {
        self.language.stops.as_ref().is_some_and(|stops| stops.pane == pane)
    }

    /// `file` changed: its stops move with it, or end. `past`: as `Stops::moved`'s.
    pub(super) fn stops_moved(&mut self, file: &str, splices: &[Splice], past: bool) {
        self.language
            .stops
            .take_if(|stops| stops.file == file && !splices.iter().all(|splice| stops.moved(splice, past)));
    }

    /// `file` was read again: they were of the text before.
    pub(super) fn stops_reread(&mut self, file: &str) {
        self.language.stops.take_if(|stops| stops.file == file);
    }

    /// After every step: they end once the caret is out of its stop, or no longer types.
    pub(super) fn settle_stops(&mut self, keys: impl Fn(PaneId) -> bool) {
        let stays = |stops: &Stops| {
            let view = self.viewer(stops.pane).filter(|view| view.file.as_ref() == Some(&stops.file) && !view.diff)?;
            let (caret, at) = (view.caret.as_ref()?, &stops.all[stops.at].1);
            let types = self.viewer_mode(stops.pane).is_none_or(|mode| mode == Mode::Insert) && view.cursors.is_empty();
            let within = |byte: usize| at.start <= byte && byte <= at.end;
            Some(types && keys(stops.pane) && within(caret.head) && within(caret.anchor))
        };
        if self.language.stops.as_ref().is_some_and(|stops| stays(stops) != Some(true)) {
            self.language.stops = None;
        }
    }

    /// The stops, of viewer `pane`'s snippet, on line `line`: bytes in it.
    pub fn language_stops(&self, pane: PaneId, line: usize) -> Vec<Range<usize>> {
        let stops = self.language.stops.as_ref().filter(|stops| stops.pane == pane);
        let Some((stops, doc)) = stops.zip(self.doc(pane)) else { return Vec::new() };
        let start = doc.buffer.line_start(line);
        let end = start + doc.buffer.line(line).len();
        let on = stops.all.iter().filter(|(_, at)| at.start <= end && start <= at.end);
        let cut = on.map(|(_, at)| (at.is_empty(), at.start.max(start) - start..at.end.min(end) - start));
        cut.filter(|(empty, cut)| *empty || !cut.is_empty()).map(|(_, cut)| cut).collect()
    }
}
