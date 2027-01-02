//! The history on the code view: with no change to read, the commits its checkout's branch is made of, and how far
//! behind its base it is. One picked is read as a commit of the change is (`rail_commits`), its message first.
//! Design: `docs/ai/side-rail/history.md`.

use serde::{Deserialize, Serialize};

use super::Model;
use super::city::At;
use super::rail_review::Step;
use crate::review::{Base, Commit, LAST_COMMIT, Listing};

/// How many are read at once.
pub const PAGE: usize = 50;
/// Of how many checkouts it is kept.
const KEPT: usize = 4;

/// What the shell is to read: the commits up to `head`, past the first `skip`; or (`count`) only how many `base` has
/// that `head` has not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub root: String,
    pub head: String,
    pub base: Option<String>,
    pub skip: usize,
    pub count: bool,
}

/// What it read; `more`: there are older ones.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub commits: Vec<Commit>,
    pub more: bool,
    pub behind: Option<u32>,
    /// The branch `origin/HEAD` names, when that is the base: `origin/main`.
    pub named: Option<String>,
}

/// A checkout's, as read.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct History {
    root: String,
    head: String,
    base: Option<String>,
    found: Found,
    /// Its end was in sight: older ones are asked for.
    wants: bool,
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum HistoryLine {
    /// Over the commits of a day before today.
    Day(String),
    /// Its place in `Model::rail_commits`.
    Commit(usize),
}

/// Where the branch stands, over the list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stands {
    pub branch: Option<String>,
    pub says: String,
}

impl Model {
    fn rail_held(&self) -> Option<&History> {
        let root = self.empty_folder(At::Rail).filter(|_| self.code_away().is_none())?;
        self.side_rail.reading.history.iter().find(|held| held.root == root)
    }

    /// The commits read of it.
    pub(super) fn rail_held_commits(&self) -> &[Commit] {
        self.rail_held().map_or(&[], |held| &held.found.commits)
    }

    /// The change on show is read and there is nothing in it: its checkout's own, not another pull request's.
    fn rail_clean(&self) -> Option<&crate::review::Change> {
        let change = self.city_change(At::Rail).filter(|_| self.code_away().is_none())?;
        let none = match &change.listing {
            Listing::Read { files, .. } => files.is_empty(),
            Listing::NoBase => true,
            _ => false,
        };
        let local = matches!(&change.local, Some((files, false)) if files.is_empty());
        (none && local && change.head.is_none() && change.layers.is_empty()).then_some(change)
    }

    /// The history is listed in the files' place.
    pub fn rail_history_listed(&self) -> bool {
        self.rail_page().is_some()
            && self.rail_clean().is_some()
            && self.rail_commit().is_none()
            && !self.rail_held_commits().is_empty()
    }

    /// The commit of it being read: picked from it.
    pub fn rail_past(&self) -> Option<&Commit> {
        let reading = &self.side_rail.reading;
        let (root, id) = reading.commit.as_ref().filter(|_| self.code_away().is_none())?;
        self.empty_folder(At::Rail).filter(|at| at == root)?;
        reading.past.as_ref().filter(|past| past.id == *id)
    }

    /// What the shell is to read for it; none: it has all that is wanted.
    pub fn rail_history_asked(&self) -> Option<Asked> {
        let change = self.rail_clean().filter(|change| self.code_open() && !change.moved)?;
        let (root, head) = (self.empty_folder(At::Rail)?.to_string(), change.local_head.clone()?);
        let base = match &change.listing {
            Listing::Read { base, .. } if base != LAST_COMMIT => Some(base.clone()),
            _ => None,
        };
        let held = self.rail_held().filter(|held| (&held.head, &held.base) == (&head, &base));
        let skip = match held {
            Some(held) if held.wants => held.found.commits.len(),
            Some(_) => return None,
            None => 0,
        };
        Some(Asked { root, head, base, skip, count: false })
    }

    /// The same for its count alone: a fetch moves the base, not the checkout.
    pub fn rail_history_recount(&self) -> Option<Asked> {
        let held = self.rail_held().filter(|held| held.base.is_some() && self.rail_history_listed())?;
        let (root, head, base) = (held.root.clone(), held.head.clone(), held.base.clone());
        Some(Asked { root, head, base, skip: 0, count: true })
    }

    /// The shell read it; none: git could not.
    pub(super) fn rail_history_read(&mut self, of: Asked, found: Option<Found>) {
        let asked = !of.count && self.rail_history_asked().as_ref() == Some(&of);
        let kept = &mut self.side_rail.reading.history;
        let held = kept.iter().position(|held| held.root == of.root);
        if of.count || of.skip > 0 {
            let same = |held: &&mut History| (&held.head, &held.base) == (&of.head, &of.base);
            let Some(held) = held.and_then(|at| kept.get_mut(at)).filter(same) else { return };
            match found {
                Some(found) if of.count => (held.found.behind, held.found.named) = (found.behind, found.named),
                Some(found) if asked => {
                    held.found.commits.extend(found.commits);
                    held.found.more = found.more;
                    held.wants = false;
                }
                // Not asked again and again.
                None if asked => (held.found.more, held.wants) = (false, false),
                _ => {}
            }
            return;
        }
        if asked {
            held.map(|at| kept.remove(at));
            let (found, wants) = (found.unwrap_or_default(), false);
            kept.insert(0, History { root: of.root, head: of.head, base: of.base, found, wants });
            kept.truncate(KEPT);
        }
    }

    /// Its last ones are in sight.
    pub(super) fn rail_history_more(&mut self) {
        let Some(root) = self.rail_held().filter(|held| held.found.more).map(|held| held.root.clone()) else { return };
        let held = self.side_rail.reading.history.iter_mut().find(|held| held.root == root);
        held.into_iter().for_each(|held| held.wants = true);
    }

    /// There are older ones than those listed.
    pub fn rail_history_has_more(&self) -> bool {
        self.rail_held().is_some_and(|held| held.found.more)
    }

    /// The list, the newest first, each day before today under its date. `offset`: the zone's at a time, in seconds.
    pub fn rail_history_lines(&self, now: u64, offset: &dyn Fn(u64) -> i64) -> Vec<HistoryLine> {
        let day = |at: u64| crate::calendar::day_name(at, offset(at));
        let (mut lines, mut last) = (Vec::new(), day(now));
        for (at, commit) in self.rail_commits().iter().enumerate() {
            let of = day(commit.at);
            if of != last {
                lines.push(HistoryLine::Day(of.clone()));
                last = of;
            }
            lines.push(HistoryLine::Commit(at));
        }
        lines
    }

    /// The branch, and where it stands against its base as last fetched.
    pub fn rail_stands(&self) -> Option<Stands> {
        let held = self.rail_held()?;
        let branch = self.checkout_branch_name(&held.root);
        let base = held.found.named.as_deref().or(held.base.as_deref()).map(crate::review::base_name);
        // Its own name here, or one git could not resolve: said whole.
        let own = |name: &str| name == "HEAD" || Some(name) == branch.as_deref();
        let short = base.map(|base| base.strip_prefix("origin/").filter(|name| !own(name)).unwrap_or(base));
        let says = match (held.found.behind, short) {
            (Some(0), Some(base)) => format!("No changes · up to date with {base}"),
            (Some(n), Some(base)) => format!("No changes · {n} behind {base}"),
            _ => "No changes".into(),
        };
        Some(Stands { branch, says })
    }

    /// More than one person's: who made each is said.
    pub fn rail_history_shared(&self) -> bool {
        let commits = self.rail_held_commits();
        commits.windows(2).any(|two| two[0].by != two[1].by)
    }

    /// The words of the page `base` names: a commit's of the history, or its pull request's.
    pub fn brief_words(&self, base: &Base) -> Option<std::sync::Arc<str>> {
        let Some(id) = &base.head else { return self.review_brief(&base.root).map(|read| read.brief.clone()) };
        let of = self.side_rail.reading.history.iter().filter(|held| held.root == base.root);
        let commit = of.flat_map(|held| &held.found.commits).chain(self.rail_past()).find(|commit| commit.id == *id)?;
        Some(commit.page().into())
    }

    /// The row the keyboard is on, while the history has it: the last one's, else the first.
    pub fn rail_history_row(&self) -> Option<usize> {
        if !self.rail_history_listed() || !self.rail_rows_keys() {
            return None;
        }
        let at = match &self.side_rail.reading.rows.at {
            Some(Step::Commit { id }) => self.rail_commits().iter().position(|commit| Some(&commit.id) == id.as_ref()),
            _ => None,
        };
        Some(at.unwrap_or(0))
    }

    /// `j` or `k` there, and what ↵ opens.
    pub(super) fn rail_history_step(&self, at: usize, down: Option<bool>) -> Option<Step> {
        let at = match down {
            Some(true) => (at + 1).min(self.rail_commits().len().saturating_sub(1)),
            Some(false) => at.saturating_sub(1),
            None => at,
        };
        self.rail_commits().get(at).map(|commit| Step::Commit { id: Some(commit.id.clone()) })
    }
}

#[cfg(test)]
mod tests {
    use super::super::rail_review::tests::{APP, commit, file, listed, local, open, reading, step};
    use super::super::rail_review::{Line, Page};
    use super::super::side_rail::Act;
    use super::*;
    use crate::{Action, Origin};

    const HEAD: &str = "1";

    fn clean() -> Model {
        let mut m = reading();
        listed(&mut m, vec![]);
        local(&mut m, HEAD, vec![]);
        m
    }

    fn answer(m: &mut Model, found: Option<Found>) -> Asked {
        let of = m.rail_history_asked().expect("asked");
        m.update(Action::SideRail(Act::History { of: of.clone(), found }).sent_by(Origin::System));
        of
    }

    fn found(commits: Vec<Commit>) -> Option<Found> {
        Some(Found { commits, behind: Some(6), ..Default::default() })
    }

    fn id(n: usize) -> Option<String> {
        Some(n.to_string().repeat(40))
    }

    #[test]
    fn with_no_change_the_branchs_history_is_listed_and_where_it_stands() {
        let mut m = reading();
        local(&mut m, HEAD, vec![]);
        assert_eq!(m.rail_history_asked(), None, "there is a change to read");
        listed(&mut m, vec![]);
        let of = answer(&mut m, found(vec![commit(3, &["a.rs"]), commit(2, &["b.rs"])]));
        assert_eq!((of.root.as_str(), of.head.as_str(), of.base.as_deref(), of.skip), (APP, HEAD, Some("main"), 0));
        assert!(m.rail_history_listed() && m.rail_history_asked().is_none(), "once");
        assert_eq!(m.rail_stands().unwrap().says, "No changes · 6 behind main");
        // A file changed: the change is what there is to read.
        local(&mut m, HEAD, vec![file("a.rs")]);
        assert!(!m.rail_history_listed() && m.rail_commits().is_empty());
        local(&mut m, HEAD, vec![]);
        assert!(m.rail_history_listed());
        // Counted again after a fetch.
        let of = m.rail_history_recount().unwrap();
        let counted = Some(Found { behind: Some(0), ..Default::default() });
        m.update(Action::SideRail(Act::History { of, found: counted }).sent_by(Origin::System));
        assert_eq!(
            (m.rail_stands().unwrap().says.as_str(), m.rail_commits().len()),
            ("No changes · up to date with main", 2)
        );
        // Another commit checked out: read again, those listed stay meanwhile.
        local(&mut m, "2", vec![]);
        listed(&mut m, vec![]);
        assert!(m.rail_history_listed() && m.rail_history_asked().unwrap().head == "2");
        // git could not: not asked again and again.
        answer(&mut m, None);
        assert!(!m.rail_history_listed() && m.rail_history_asked().is_none());
    }

    #[test]
    fn a_commit_of_it_opens_on_its_message_then_its_files_and_esc_is_back() {
        let mut m = clean();
        answer(&mut m, found(vec![commit(3, &["a.rs", "b.rs"]), commit(2, &["b.rs"])]));
        assert_eq!(m.rail_page(), Some(Page::City));
        step(&mut m, Step::Commit { id: id(3) });
        assert!(m.rail_brief_shown() && m.rail_past().is_some() && !m.rail_history_listed());
        assert_eq!(m.rail_page(), Some(Page::Files { map: true }));
        let base = m.viewer(super::super::rail_review::RAIL).unwrap().base.clone().unwrap();
        assert!(m.brief_words(&base).unwrap().starts_with("# commit 3"));
        assert!(m.prs_viewed().is_empty(), "nothing is asked of GitHub for it");
        assert!(matches!(m.rail_lines()[0], Line::Brief { .. }) && m.rail_files().len() == 2);
        // Its files: what it alone changed. Nothing there is ticked.
        open(&mut m, "b.rs");
        let of = m.rail_reads().unwrap().base;
        assert_eq!((Some(of.base), of.head), (id(2), id(3)));
        assert!(!m.rail_marks());
        // The older one, on its message again.
        m.rail_commit_step(false, &mut Vec::new());
        assert_eq!((m.rail_past().map(|of| of.id.clone()), m.rail_brief_shown()), (id(2), true));
        // An agent changes a file meanwhile: what is being read stays.
        local(&mut m, HEAD, vec![file("z.rs")]);
        assert!(m.rail_past().is_some());
        local(&mut m, HEAD, vec![]);
        m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        let back = m.rail_escape().expect("back to it");
        m.update(Action::SideRail(back).sent_by(Origin::User));
        assert!(m.rail_history_listed() && m.rail_diff().is_none());
        assert_eq!(m.rail_history_row(), Some(1), "where it was");
        step(&mut m, Step::Row { down: false });
        step(&mut m, Step::Row { down: false });
        assert_eq!(m.rail_history_row(), Some(0));
        step(&mut m, Step::RowOpen);
        assert_eq!(m.rail_past().map(|of| of.id.clone()), id(3));
    }

    #[test]
    fn opened_by_the_keyboard_its_message_has_it_and_space_ticks_nothing() {
        let mut m = clean();
        answer(&mut m, found(vec![commit(4, &["a.rs"]), commit(3, &[]), commit(2, &["b.rs"])]));
        let keys = |m: &mut Model| {
            m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        };
        keys(&mut m);
        step(&mut m, Step::Rows { on: true });
        step(&mut m, Step::RowOpen);
        assert!(m.rail_past().is_some() && m.rail_keys() && !m.rail_rows_keys());
        // One that changed no file is stepped to as well.
        assert_eq!(m.rail_commit_next(false), id(3).as_deref());
        step(&mut m, Step::Rows { on: true });
        step(&mut m, Step::Row { down: true });
        let before = m.done.clone();
        step(&mut m, Step::RowDone);
        step(&mut m, Step::Done { path: "a.rs".into(), folder: false, local: false });
        assert_eq!(m.done, before);
    }

    #[test]
    fn one_being_read_stays_when_the_change_has_it_too_and_when_the_list_no_longer_does() {
        let mut m = clean();
        // A commit and its revert: no change, yet both are the change's commits.
        let (asking, both) = (m.rail_commits_asked().unwrap().1, vec![commit(3, &["a.rs"]), commit(2, &["a.rs"])]);
        m.rail_commits_read(APP, asking, Some(both.clone()), false, false);
        answer(&mut m, found(both));
        step(&mut m, Step::Commit { id: id(2) });
        assert!(m.rail_past().is_some() && m.rail_brief_shown());
        // Moved forward: the page read again ends before it.
        local(&mut m, "2", vec![]);
        listed(&mut m, vec![]);
        answer(&mut m, found(vec![commit(4, &["c.rs"])]));
        assert_eq!(m.rail_past().map(|of| of.id.clone()), id(2));
        let base = m.viewer(super::super::rail_review::RAIL).unwrap().base.clone().unwrap();
        assert!(m.brief_words(&base).is_some() && m.rail_commit_next(true).is_none());
        step(&mut m, Step::Commit { id: None });
        assert!(m.rail_history_listed());
    }

    #[test]
    fn the_remotes_default_branch_is_said_by_its_name() {
        let mut m = clean();
        answer(&mut m, found(vec![commit(2, &["b.rs"])]));
        let held = &mut m.side_rail.reading.history[0];
        held.base = Some("origin/HEAD".into());
        assert_eq!(m.rail_stands().unwrap().says, "No changes · 6 behind origin/HEAD");
        m.side_rail.reading.history[0].found.named = Some("origin/main".into());
        assert_eq!(m.rail_stands().unwrap().says, "No changes · 6 behind main");
    }

    #[test]
    fn the_city_lights_what_the_commit_pointed_at_changed() {
        let mut m = clean();
        answer(&mut m, found(vec![commit(4, &["a.rs"]), commit(3, &["b.rs"]), commit(2, &["c.rs"])]));
        let lit = |m: &Model| m.rail_lit_commit().map(|of| of.id.clone());
        let point = |n: usize, on: bool| Step::Point { id: n.to_string().repeat(40), on };
        assert_eq!(lit(&m), None);
        step(&mut m, point(3, true));
        assert_eq!(lit(&m), id(3));
        // Onto the next before off the last.
        step(&mut m, point(2, true));
        step(&mut m, point(3, false));
        assert_eq!(lit(&m), id(2));
        step(&mut m, point(2, false));
        step(&mut m, point(9, true));
        assert_eq!(lit(&m), None, "none of them");
        // By the keyboard, the pointer before it.
        m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        step(&mut m, Step::Rows { on: true });
        step(&mut m, Step::Row { down: true });
        assert_eq!(lit(&m), id(3));
        step(&mut m, point(2, true));
        assert_eq!(lit(&m), id(2));
        // Opened, its own; another under the pointer meanwhile, that one's.
        step(&mut m, Step::Commit { id: id(2) });
        assert_eq!(lit(&m), id(2));
        step(&mut m, point(4, true));
        assert_eq!((lit(&m), m.rail_past().map(|of| of.id.clone())), (id(4), id(2)));
    }

    #[test]
    fn older_ones_are_read_as_its_end_comes_in_sight() {
        let mut m = clean();
        answer(&mut m, Some(Found { commits: vec![commit(3, &["a.rs"])], more: true, ..Default::default() }));
        assert_eq!(m.rail_stands().unwrap().says, "No changes");
        let more = |m: &mut Model| drop(m.update(Action::SideRail(Act::HistoryMore).sent_by(Origin::System)));
        more(&mut m);
        assert_eq!(m.rail_history_asked().unwrap().skip, 1);
        answer(&mut m, found(vec![commit(2, &["b.rs"])]));
        more(&mut m);
        assert_eq!((m.rail_commits().len(), m.rail_history_asked()), (2, None), "all there is");
    }

    #[test]
    fn each_day_before_today_has_its_date() {
        const DAY: u64 = 86_400_000;
        let mut m = clean();
        let at = |n: usize, at: u64| Commit { at, ..commit(n, &[]) };
        answer(&mut m, found(vec![at(4, 2 * DAY + 5), at(3, DAY + 9), at(2, DAY + 1)]));
        let day = || HistoryLine::Day("Fri 2 Jan".into());
        let lines = [HistoryLine::Commit(0), day(), HistoryLine::Commit(1), HistoryLine::Commit(2)];
        assert_eq!(m.rail_history_lines(2 * DAY + 9, &|_| 0), lines);
    }
}
