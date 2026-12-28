//! The commits of the change on the code view: one picked, its files, their diffs and the lit buildings are
//! what it alone changed; none, the whole change. They are the picked pull request's, from the picked base
//! (`stack`). Design: `docs/ai/side-rail/plan.md`.

use super::city::At;
use super::rail_review::RAIL;
use super::{Effect, Model};
use crate::review::{Commit, Listing};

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

/// What the shell is to read a change's commits from (`Model::rail_commits_asked`).
#[derive(Clone, Debug, PartialEq)]
pub struct CommitsAsked {
    pub root: String,
    pub base: String,
    /// The commit it ends at; none: `HEAD`.
    pub head: Option<String>,
    /// The whole stack's (`Base::layers`).
    pub layers: Vec<(u32, String)>,
    pub asking: u64,
}

/// The most kept.
pub const MAX_COMMITS: usize = 200;

impl Model {
    /// The commits of the change there, the newest first; the whole stack's by pull request, the top one's first.
    /// None read yet: none.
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

    /// The lines of their list: each pull request's under its heading while the whole stack shows.
    pub fn rail_commit_lines(&self) -> Vec<CommitLine> {
        let (commits, root) = (self.rail_commits(), self.empty_folder(At::Rail).unwrap_or_default());
        let mut lines = vec![CommitLine::All];
        if commits.iter().all(|commit| commit.pr.is_none()) {
            lines.extend((0..commits.len()).map(CommitLine::Commit));
            return lines;
        }
        let (open, now) = (self.checkout_open_prs(root).unwrap_or_default(), self.rail_commit().map(|now| &now.id));
        let mut at = 0;
        for group in commits.chunk_by(|a, b| a.pr == b.pr) {
            let number = group[0].pr;
            let shut = self.side_rail.reading.prs_shut.contains(&(root.to_string(), number));
            let title =
                open.iter().find(|pr| Some(pr.number) == number).and_then(|pr| pr.title.clone()).unwrap_or_default();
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
        let over = |line: &CommitLine| matches!(line, CommitLine::Pr { number: of, .. } if *of == number);
        if self.rail_commit_lines().iter().any(over) {
            let (shut, of) = (&mut self.side_rail.reading.prs_shut, (root, number));
            if !shut.remove(&of) {
                shut.insert(of);
            }
        }
    }

    /// The change whose commits the shell is to read, while the code view is open.
    pub fn rail_commits_asked(&self) -> Option<CommitsAsked> {
        let root = self.empty_folder(At::Rail).filter(|_| self.code_open())?;
        let change = self.changes.get(root).filter(|change| !change.moved)?;
        let Listing::Read { base, .. } = &change.listing else { return None };
        // Its base may be another by now: the list for this ask first.
        let due = change.listed_of == Some(change.asking) && change.commits_of != Some(change.asking);
        due.then(|| CommitsAsked {
            root: root.into(),
            base: base.clone(),
            head: change.head.clone(),
            layers: change.layers.clone(),
            asking: change.asking,
        })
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
        self.side_rail.reading.commit = self.empty_folder(At::Rail).map(String::from).zip(id);
        // Gone to under a folded heading: it opens.
        if let Some(of) = self.empty_folder(At::Rail).map(String::from).zip(self.rail_commit().map(|now| now.pr)) {
            self.side_rail.reading.prs_shut.remove(&of);
        }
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
