//! The commits of the change on the code view: one picked, its files, their diffs and the lit buildings are
//! what it alone changed; none, the whole change. They are the picked pull request's, from the picked base
//! (`stack`). Design: `docs/ai/side-rail/plan.md`.

use super::city::At;
use super::rail_review::RAIL;
use super::{Effect, Model};
use crate::review::{Commit, Listing};

/// The most kept.
pub const MAX_COMMITS: usize = 200;

impl Model {
    /// The commits of the change there, the newest first; none read yet: none.
    pub fn rail_commits(&self) -> &[Commit] {
        let read = self.city_change(At::Rail).and_then(|change| change.commits.as_ref());
        read.map_or(&[], |(commits, _)| commits)
    }

    /// The one picked; none: the whole change.
    pub fn rail_commit(&self) -> Option<&Commit> {
        let (root, id) = self.side_rail.reading.commit.as_ref()?;
        self.empty_folder(At::Rail).filter(|at| at == root)?;
        self.rail_commits().iter().find(|commit| commit.id == *id)
    }

    /// Their list is open.
    pub fn rail_commits_open(&self) -> bool {
        !self.side_rail.reading.commits_shut
    }

    /// The change whose commits the shell is to read, while the code view is open: its checkout, its base, the
    /// commit it ends at (none: `HEAD`) and its ask.
    pub fn rail_commits_asked(&self) -> Option<(&str, &str, Option<&str>, u64)> {
        let root = self.empty_folder(At::Rail).filter(|_| self.code_open())?;
        let change = self.changes.get(root).filter(|change| !change.moved)?;
        let Listing::Read { base, .. } = &change.listing else { return None };
        // Its base may be another by now: the list for this ask first.
        let due = change.listed_of == Some(change.asking) && change.commits_of != Some(change.asking);
        due.then_some((root, base, change.head.as_deref(), change.asking))
    }

    /// The shell read them; none: git could not.
    pub(super) fn rail_commits_read(&mut self, root: &str, asking: u64, commits: Option<Vec<Commit>>, cut: bool) {
        let read = |change: &&mut std::sync::Arc<crate::review::Change>| {
            change.asking == asking
                && change.listed_of == Some(asking)
                && matches!(change.listing, Listing::Read { .. })
        };
        let Some(change) = self.changes.get_mut(root).filter(read) else { return };
        let change = std::sync::Arc::make_mut(change);
        change.commits_of = Some(asking);
        change.commits = commits.map(|mut commits| {
            let cut = cut || commits.len() > MAX_COMMITS;
            commits.truncate(MAX_COMMITS);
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
        self.side_rail.reading.commit = self.empty_folder(At::Rail).map(String::from).zip(id);
    }

    /// The commit to go to: the next, newer one (`forward`), or the one before; past those that changed no file.
    pub fn rail_commit_next(&self, forward: bool) -> Option<&str> {
        let commits = self.rail_commits();
        let at = self.rail_commit().and_then(|now| commits.iter().position(|commit| commit.id == now.id));
        // From the whole change: its first commit, or its last.
        let (newer, older) = at.map_or((commits, commits), |at| (&commits[..at], &commits[at + 1..]));
        let has = |commit: &&Commit| !commit.files.is_empty();
        let to = if forward { newer.iter().rev().find(has) } else { older.iter().find(has) };
        to.map(|commit| commit.id.as_str())
    }

    /// `]k` or `[k`: the commit after the one on show, or before it, in the order they were made.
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
