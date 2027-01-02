//! What a language server finds wrong in the files on show: asked by itself once the text rests, again when another
//! file it reads changed. Each mark moves with the text until the next answer.

use super::language::{Hover, LONGEST, Revision, Want, byte_in};
use super::rail_review::RAIL;
use super::{Effect, Model, PaneId};
use crate::buffer::{Buffer, Splice};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// How long the text rests before it is asked about: not at each key.
const REST_MS: u64 = 400;

/// The worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warning,
    /// Unused, unreachable, deprecated: no fault, so neither counted nor gone to.
    Hint,
}

/// As a server says it: between two places, each a line from 0 and a column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub from: [usize; 2],
    pub to: [usize; 2],
    pub level: Level,
    pub text: String,
}

/// One in its file's text, `at` in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub at: Range<usize>,
    pub level: Level,
    pub text: String,
}

/// A file's, while its server is ready.
#[derive(Debug, Default)]
struct Found {
    /// It is on show, and read: to be asked about.
    waits: bool,
    /// When its text came to rest: none until the shell says the time.
    since: Option<u64>,
    /// The question about the texts as they are now, once asked.
    asked: Option<u64>,
    /// The last answer came, or why it did not.
    said: Option<Result<(), String>>,
    all: Vec<Problem>,
}

#[derive(Debug, Default)]
pub(super) struct Problems {
    files: BTreeMap<String, Found>,
    /// The open files as last seen, each with its repository: a change may mend that one's others, or break them.
    texts: BTreeMap<String, (String, Option<Revision>)>,
}

impl Problems {
    /// `file` has another text, not by edits: they were of the one before.
    pub(super) fn reread(&mut self, file: &str) {
        self.files.remove(file);
    }

    /// When the first file's text has rested; at once, for one that just changed.
    pub(super) fn due(&self) -> Option<u64> {
        let waits = self.files.values().filter(|found| found.waits && found.asked.is_none());
        waits.map(|found| found.since.map_or(0, |since| since.saturating_add(REST_MS))).min()
    }
}

/// `fault` in `buffer`, if it has its line; never nothing wide, but on an empty one.
fn placed(fault: Fault, buffer: &Buffer, utf16: bool) -> Option<Problem> {
    let byte = |at: [usize; 2]| (buffer.line(at[0]).len() <= LONGEST).then(|| byte_in(buffer, at, utf16));
    if fault.from[0] >= buffer.lines() {
        return None;
    }
    let (mut from, mut to) = (byte(fault.from)?, byte(fault.to)?);
    let line = buffer.line_of(from);
    let [start, end] = [buffer.line_start(line), buffer.line_start(line) + buffer.line(line).len()];
    if from == end && start < end {
        // Past the line's last character, a missing `;` say: on that.
        from = crate::vim_edit::normal_at(buffer, from);
    } else if from >= to && from < end {
        to = crate::vim_edit::next(buffer, from);
    }
    Some(Problem { at: from..to.max(from), level: fault.level, text: fault.text })
}

impl Model {
    /// After every step: those of the files open in a server that is ready, asked about anew once any of them changed.
    pub(super) fn settle_problems(&mut self, open: &BTreeSet<String>) {
        let ready: BTreeSet<&String> = open.iter().filter(|file| self.language_ready(file)).collect();
        let shown = |pane: &PaneId| *pane == RAIL || self.seen(*pane);
        let shown: BTreeSet<String> = (self.viewers.keys().copied().filter(shown))
            .filter(|pane| self.viewer(*pane).is_some_and(|view| !view.before))
            .filter_map(|pane| self.language_file(pane))
            .filter(|file| ready.contains(file) && self.language_text(file).is_some())
            .collect();
        let texts: BTreeMap<_, _> = (ready.iter())
            .filter_map(|file| {
                let Some(Some(Some(place))) = self.language.places.get(*file) else { return None };
                Some((file.to_string(), (place.repo.clone(), self.revision_now(file))))
            })
            .collect();
        let Problems { files, texts: were } = &mut self.language.problems;
        files.retain(|file, _| ready.contains(file));
        if *were != texts {
            let changed = were.iter().filter(|(file, was)| texts.get(*file) != Some(was));
            let changed = changed.chain(texts.iter().filter(|(file, _)| !were.contains_key(*file)));
            let repos: BTreeSet<&String> = changed.map(|(_, (repo, _))| repo).collect();
            let of = |file: &String| texts.get(file).is_some_and(|(repo, _)| repos.contains(repo));
            files
                .iter_mut()
                .filter(|(file, _)| of(file))
                .for_each(|(_, found)| (found.since, found.asked) = (None, None));
            *were = texts;
        }
        for file in &shown {
            files.entry(file.clone()).or_default();
        }
        files.iter_mut().for_each(|(file, found)| found.waits = shown.contains(file));
    }

    /// It is `now`: the files whose text has rested are asked about.
    pub(super) fn problems_rest(&mut self, now: u64, effects: &mut Vec<Effect>) {
        let language = &mut self.language;
        for (file, found) in language.problems.files.iter_mut().filter(|(_, found)| found.waits) {
            if found.asked.is_some() || now < found.since.get_or_insert(now).saturating_add(REST_MS) {
                continue;
            }
            let Some(Some(Some(place))) = language.places.get(file) else { continue };
            language.asks += 1;
            found.asked = Some(language.asks);
            let (repo, file) = (place.repo.clone(), file.clone());
            effects.push(Effect::LanguageAsk { ask: language.asks, want: Want::Problems, repo, file, byte: 0 });
        }
    }

    /// `repo`'s server says files changed under it: what it said before may no longer hold.
    pub(super) fn problems_again(&mut self, repo: &str) {
        let (places, files) = (&self.language.places, &mut self.language.problems.files);
        let of = |file: &String| matches!(places.get(file), Some(Some(Some(place))) if place.repo == repo);
        files.iter_mut().filter(|(file, _)| of(file)).for_each(|(_, found)| (found.since, found.asked) = (None, None));
    }

    /// Failed, what it said before stays.
    pub(super) fn problems_found(&mut self, ask: u64, faults: Result<Vec<Fault>, String>, utf16: bool) {
        let files = &mut self.language.problems.files;
        let Some((file, found)) = files.iter_mut().find(|(_, found)| found.asked == Some(ask)) else { return };
        let faults = match faults {
            Ok(faults) => faults,
            Err(why) => return found.said = Some(Err(why)),
        };
        let file = file.clone();
        let Some(buffer) = self.language_buffer(&file) else { return };
        let mut all: Vec<Problem> = faults.into_iter().filter_map(|fault| placed(fault, buffer, utf16)).collect();
        all.sort_by_key(|problem| (problem.at.start, problem.level));
        if let Some(found) = self.language.problems.files.get_mut(&file) {
            (found.all, found.said) = (all, Some(Ok(())));
        }
    }

    /// `file` changed: each moves with its text, and goes with it.
    pub(super) fn problems_moved(&mut self, file: &str, splices: &[Splice]) {
        let Self { buffers, language, .. } = self;
        let Some((doc, found)) = buffers.get(file).zip(language.problems.files.get_mut(file)) else { return };
        // What is typed right before one, or after, is no part of it.
        let start = crate::caret::shift_past(splices, &doc.buffer, true);
        let end = crate::caret::shift(splices, &doc.buffer);
        found.all.retain_mut(|Problem { at, .. }| {
            let from = start(at.start);
            let was = std::mem::replace(at, from..end(at.end).max(from));
            at.start < at.end || was.is_empty() && at.start == at.end
        });
    }

    #[cfg(test)]
    pub(super) fn problems_fit(&self) -> bool {
        self.language.problems.files.iter().all(|(file, found)| {
            let text = self.language_text(file).unwrap_or_default();
            found.all.iter().all(|problem| text.get(problem.at.clone()).is_some())
        })
    }

    fn problems_in(&self, file: &str) -> &[Problem] {
        self.language.problems.files.get(file).map(|found| found.all.as_slice()).unwrap_or_default()
    }

    /// Those that row `row` of viewer `pane` shows, less what a worse one covers: bytes in it, the worst last. `line`: as `language_uses`'.
    pub fn language_problems(&self, pane: PaneId, row: usize, line: Option<u32>) -> Vec<(Range<usize>, Level)> {
        let on = || {
            // Not a diff's page of the file as it was.
            self.viewer(pane).filter(|view| !view.before)?;
            let (line, file) = (line? as usize, self.language_file(pane)?);
            let all = self.problems_in(&file);
            let (shown, now) = (&self.doc(pane)?.buffer, self.language_buffer(&file)?);
            if all.is_empty() || !Self::row_is(shown, row, now, line) {
                return None;
            }
            let (start, len) = (now.line_start(line), now.line(line).len());
            // They are in the order of their starts.
            let before = &all[..all.partition_point(|problem| problem.at.start <= start + len)];
            let cut = |Problem { at, level, .. }: &Problem| {
                let cut = at.start.saturating_sub(start)..(at.end - start).min(len);
                // One over many lines has nothing on an empty one.
                (at.is_empty() || cut.start < cut.end).then_some((cut, *level))
            };
            let mut on: Vec<(Range<usize>, Level)> =
                before.iter().filter(|problem| problem.at.end >= start).filter_map(cut).collect();
            on.sort_by_key(|(_, level)| std::cmp::Reverse(*level));
            // A line under a line: only the worst of one place is drawn.
            let covered = |n: usize, at: &Range<usize>| {
                on[n + 1..].iter().any(|(worse, _)| worse.start <= at.start && at.end <= worse.end)
            };
            let on = on.iter().enumerate().filter(|(n, (at, _))| !covered(*n, at)).map(|(_, on)| on.clone()).collect();
            Some(on)
        };
        on().unwrap_or_default()
    }

    /// What is wrong where the hover on show is, the worst first.
    pub fn hover_problems(&self) -> Vec<&Problem> {
        let asks = |hover: &&Hover| hover.want == Want::Hover && hover.placed();
        let Some(hover) = self.language_hover().filter(asks) else { return Vec::new() };
        let byte = hover.byte();
        let here = |problem: &&Problem| problem.at.contains(&byte) || problem.at == (byte..byte);
        let mut on: Vec<&Problem> = self.problems_in(&hover.file).iter().filter(here).collect();
        on.sort_by_key(|problem| problem.level);
        on
    }

    /// How many errors and warnings the file of viewer `pane` has. A diff shows a part of its own: not said.
    pub(super) fn problems_count(&self, pane: PaneId) -> [usize; 2] {
        let file = self.viewer(pane).filter(|view| !view.diff).and_then(|view| view.file.as_deref());
        let all = file.map(|file| self.problems_in(file)).unwrap_or_default();
        [Level::Error, Level::Warning].map(|level| all.iter().filter(|problem| problem.level == level).count())
    }

    /// The caret to the error or warning `delta` on from it, round the file's end, and what it is said beside it.
    pub(super) fn problem_go(&mut self, delta: i32, effects: &mut Vec<Effect>) {
        let Some(pane) = self.keyboard_viewer() else { return };
        let Some(view) = self.viewer(pane) else { return };
        let notice = |text: &str| Effect::Notice { text: text.into() };
        if view.diff {
            return effects.push(notice("Errors are gone through in the file, not its diff"));
        }
        let file = view.file.clone();
        let found = file.as_ref().and_then(|file| self.language.problems.files.get(file));
        // No server to say: the card says why, or offers to turn it on.
        let Some(found) = found else { return self.hover_ask(Want::Hover, effects) };
        let mut starts: Vec<usize> =
            found.all.iter().filter(|problem| problem.level != Level::Hint).map(|problem| problem.at.start).collect();
        starts.dedup();
        let Some(head) = view.caret.as_ref().map(|caret| caret.head) else { return };
        if starts.is_empty() {
            effects.push(match &found.said {
                Some(Ok(())) => notice("No errors or warnings here"),
                Some(Err(why)) => notice(&format!("TypeScript's server: {}", crate::transcript::clean(why))),
                None => notice("TypeScript is still reading this file"),
            });
            // It failed, and the user asks: so it is asked again.
            let failed = |found: &&mut Found| matches!(found.said, Some(Err(_)));
            if let Some(found) = file.and_then(|file| self.language.problems.files.get_mut(&file)).filter(failed) {
                (found.since, found.asked, found.said) = (None, None, None);
            }
            return;
        }
        let (count, delta) = (starts.len() as i64, i64::from(delta));
        let to = match delta > 0 {
            true => starts.partition_point(|start| *start <= head) as i64 + delta - 1,
            false => starts.partition_point(|start| *start < head) as i64 + delta,
        };
        let to = starts[to.rem_euclid(count) as usize];
        let Some(line) = self.doc(pane).map(|doc| doc.buffer.line_of(to) as u32) else { return };
        self.vim_goes(pane, Some(to));
        self.caret_go(pane, line, Some(to), effects);
        self.hover_ask(Want::Hover, effects);
    }
}
