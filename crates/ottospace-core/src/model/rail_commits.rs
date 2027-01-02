//! The commits of the change on the code view: one picked, its files, their diffs and the lit buildings are
//! what it alone changed; none, the whole change. They are the picked pull request's, from the picked base,
//! or the whole stack's, by pull request (`stack`). Design: `docs/ai/side-rail/plan.md`.

use super::city::At;
use super::rail_review::RAIL;
use super::{Effect, Model};
use crate::review::{Base, Commit, Listing};

/// A line of their list.
#[derive(Clone, Debug, PartialEq)]
pub enum CommitLine {
    /// The whole change.
    All,
    /// In the whole stack, over a pull request's: its number and title; none: over those of none. `picked`: the one
    /// picked is folded under it.
    Pr { number: Option<u32>, title: String, commits: usize, shut: bool, picked: bool },
    /// Its place in `Model::rail_commits`.
    Commit(usize),
}

/// The most kept.
pub const MAX_COMMITS: usize = 200;

impl Model {
    /// The commits of the change there, the newest first; the whole stack's by pull request, the top one's first.
    /// None read yet: none. Those of the history while that is listed, or one of it read (`rail_history`).
    pub fn rail_commits(&self) -> &[Commit] {
        if self.rail_past().is_some() || self.rail_history_listed() {
            return self.rail_held_commits();
        }
        self.rail_change_commits()
    }

    /// The change's own, whatever is listed.
    pub(super) fn rail_change_commits(&self) -> &[Commit] {
        let read = self.city_change(At::Rail).and_then(|change| change.commits.as_ref());
        read.map_or(&[], |(commits, _)| commits)
    }

    /// The one picked; none: the whole change.
    pub fn rail_commit(&self) -> Option<&Commit> {
        let (root, id) = self.side_rail.reading.commit.as_ref()?;
        self.empty_folder(At::Rail).filter(|at| at == root)?;
        self.rail_past().or_else(|| self.rail_change_commits().iter().find(|commit| commit.id == *id))
    }

    /// The one the city lights: under the pointer, else the keyboard's in the history, else the one picked.
    pub fn rail_lit_commit(&self) -> Option<&Commit> {
        let (root, pointed) = (self.empty_folder(At::Rail)?, self.side_rail.reading.pointed.as_ref());
        let over = pointed.filter(|(at, _)| at == root);
        let over = over.and_then(|(_, id)| self.rail_commits().iter().find(|commit| commit.id == *id));
        over.or_else(|| self.rail_commits().get(self.rail_history_row()?)).or_else(|| self.rail_commit())
    }

    /// Whether the pointer's commit is `id`, as last said.
    pub fn rail_points_at(&self, id: Option<&str>) -> bool {
        self.side_rail.reading.pointed.as_ref().map(|(_, at)| at.as_str()) == id
    }

    /// Their list is open.
    pub fn rail_commits_open(&self) -> bool {
        !self.side_rail.reading.commits_shut
    }

    /// The lines of their list: each pull request's under its heading while the whole stack shows.
    pub fn rail_commit_lines(&self) -> Vec<CommitLine> {
        let (commits, root) = (self.rail_commits(), self.empty_folder(At::Rail).unwrap_or_default());
        // The history has no whole.
        let past = self.rail_past().is_some();
        let mut lines = if past { Vec::new() } else { vec![CommitLine::All] };
        if past || !self.city_change(At::Rail).is_some_and(|change| change.commits_by_pr) {
            lines.extend((0..commits.len()).map(CommitLine::Commit));
            return lines;
        }
        let (open, now) = (self.checkout_open_prs(root).unwrap_or_default(), self.rail_commit().map(|now| &now.id));
        let mut at = 0;
        for group in commits.chunk_by(|a, b| a.pr == b.pr) {
            let number = group[0].pr;
            let shut = self.side_rail.reading.prs_shut.contains(&(root.to_string(), number));
            let title = open.iter().find(|pr| Some(pr.number) == number).and_then(|pr| pr.title.as_deref());
            let title = crate::prs::shown(title.unwrap_or_default(), 120);
            let picked = shut && group.iter().any(|commit| Some(&commit.id) == now);
            lines.push(CommitLine::Pr { number, title, commits: group.len(), shut, picked });
            if !shut {
                lines.extend((at..at + group.len()).map(CommitLine::Commit));
            }
            at += group.len();
        }
        lines
    }

    /// The user's click on the heading over pull request `number`'s: folded, or open again.
    pub(super) fn rail_commits_fold(&mut self, root: String, number: Option<u32>) {
        if self.rail_commits().iter().any(|commit| commit.pr == number) {
            let (shut, of) = (&mut self.side_rail.reading.prs_shut, (root, number));
            if !shut.remove(&of) {
                shut.insert(of);
            }
        }
    }

    /// The change whose commits the shell is to read, while the code view is open; and its ask.
    pub fn rail_commits_asked(&self) -> Option<(Base, u64)> {
        let root = self.empty_folder(At::Rail).filter(|_| self.code_open())?;
        let change = self.change_at(At::Rail).filter(|change| !change.moved)?;
        let Listing::Read { base, .. } = &change.listing else { return None };
        // Its base may be another by now: the list for this ask first.
        let due = change.listed_of == Some(change.asking) && change.commits_of != Some(change.asking);
        // To the commit the files were read at: another may be checked out by now.
        let head = change.head.clone().or_else(|| change.local_head.clone());
        let (root, base, layers) = (root.into(), base.clone(), change.layers.clone());
        due.then_some((Base { root, base, from: None, head, layers }, change.asking))
    }

    /// The shell read them; none: git could not. `by_pr`: with each one's pull request.
    pub(super) fn rail_commits_read(
        &mut self,
        root: &str,
        asking: u64,
        commits: Option<Vec<Commit>>,
        cut: bool,
        by_pr: bool,
    ) {
        let read = |change: &&mut std::sync::Arc<crate::review::Change>| {
            change.asking == asking
                && change.listed_of == Some(asking)
                && matches!(change.listing, Listing::Read { .. })
        };
        // Asks are numbered across both.
        let looks = self.looks.values_mut().map(|look| &mut look.shown);
        let Some(change) = self.changes.get_mut(root).into_iter().chain(looks).find(read) else { return };
        let change = std::sync::Arc::make_mut(change);
        (change.commits_of, change.commits_by_pr) = (Some(asking), by_pr);
        change.commits = commits.map(|mut commits| {
            let cut = cut || commits.len() > MAX_COMMITS;
            commits.truncate(MAX_COMMITS);
            // The top pull request's first, over them those of none; git's order in each.
            let place = |commit: &Commit| change.layers.iter().position(|(number, _)| Some(*number) == commit.pr);
            commits.sort_by_key(|commit| std::cmp::Reverse(place(commit).unwrap_or(usize::MAX)));
            (commits, cut)
        });
    }

    /// The user's pick. A comment being typed on the diff before ends with it, as with another file.
    pub(super) fn rail_commit_pick(&mut self, id: Option<String>, effects: &mut Vec<Effect>) {
        let known = |id: &String| self.rail_commits().iter().any(|commit| commit.id == *id);
        if id.as_ref().is_some_and(|id| !known(id)) || id.as_ref() == self.rail_commit().map(|commit| &commit.id) {
            return;
        }
        self.rail_write_end(effects);
        // Its row may be gone from under the pointer.
        self.side_rail.reading.pointed = None;
        // Back to the history: on the one that was read, its page closed.
        if let (Some(past), None) = (self.rail_past().map(|commit| commit.id.clone()), &id) {
            let reading = &mut self.side_rail.reading;
            (reading.open, reading.pane, reading.rows.on) = (None, None, false);
            reading.rows.at = Some(super::rail_review::Step::Commit { id: Some(past) });
        }
        // Kept apart from the list: a change may have it too, and a page read again may not.
        let past = self.rail_past().is_some() || self.rail_history_listed();
        let of = self.rail_held_commits().iter().find(|commit| past && Some(&commit.id) == id.as_ref()).cloned();
        self.side_rail.reading.past = of;
        self.side_rail.reading.commit = self.empty_folder(At::Rail).map(String::from).zip(id);
        // Gone to under a folded heading: it opens.
        if let Some(of) = self.empty_folder(At::Rail).map(String::from).zip(self.rail_commit().map(|now| now.pr)) {
            self.side_rail.reading.prs_shut.remove(&of);
        }
        // One of the history starts at its message, which has the keyboard.
        if self.rail_past().is_some() {
            self.side_rail.reading.rows.on = false;
            self.rail_brief_open();
        }
    }

    /// The commit to go to: the next, newer one (`forward`), or the one before; past those that changed no file, but in the history.
    pub fn rail_commit_next(&self, forward: bool) -> Option<&str> {
        let commits = self.rail_commits();
        let at = self.rail_commit().and_then(|now| commits.iter().position(|commit| commit.id == now.id));
        let past = self.rail_past().is_some();
        if past && at.is_none() {
            return None;
        }
        // From the whole change: its first commit, or its last.
        let (newer, older) = at.map_or((commits, commits), |at| (&commits[..at], &commits[at + 1..]));
        let has = |commit: &&Commit| past || !commit.files.is_empty();
        let to = if forward { newer.iter().rev().find(has) } else { older.iter().find(has) };
        to.map(|commit| commit.id.as_str())
    }

    /// `]k` or `[k`: the commit after the one on show, or before it, up or down their list.
    pub(super) fn rail_commit_step(&mut self, forward: bool, effects: &mut Vec<Effect>) {
        if let Some(id) = self.rail_commit_next(forward).map(String::from) {
            self.rail_commit_pick(Some(id), effects);
        }
    }

    /// After every step: the picked commit gone (amended, or another pull request picked), the whole change
    /// shows; and the open diff is of what shows: its own file's, else the first not read's.
    pub(super) fn settle_rail_commit(&mut self) {
        let Some(root) = self.empty_folder(At::Rail).map(String::from) else { return };
        if self.typed_comment(RAIL).is_some() {
            return;
        }
        if self.rail_commit().is_none() {
            self.side_rail.reading.commit.take_if(|(at, _)| *at == root);
        }
        let now = self.rail_commit().map(|commit| &commit.id);
        let Some(path) = self.rail_open().filter(|open| open.commit.as_ref() != now).map(|open| open.path.clone())
        else {
            return;
        };
        // What shows is being read: the diff stays until it is.
        let reading = |change: &crate::review::Change| matches!(change.listing, Listing::Reading | Listing::Unlisted);
        if self.change_pick(&root).is_some_and(|pick| pick.fresh) || self.city_change(At::Rail).is_some_and(reading) {
            return;
        }
        let files = self.rail_change().map(|(_, files)| files).unwrap_or_default();
        // Its committed change before what is not.
        let of = files.iter().rev().find(|(_, file)| file.path == path).map(|(area, _)| *area);
        match of {
            Some(area) => self.rail_file(area, &path, None),
            None => self.rail_follow(&root),
        }
    }
}
