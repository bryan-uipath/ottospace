//! `GET prs` of remote devices' dev transport: each listed repository's pull requests as the app
//! last read them (`prs`, the Repos section's read). Only what the model holds: nothing is read
//! for a device.

use std::cell::LazyCell;

use serde::Serialize;

use super::Model;
use crate::prs::{self, Branch, Checks, Pr};
use crate::tasks::TaskId;

/// A listed repository's pull requests.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RepoPrs {
    /// As `GET tasks` names it in `repos`.
    pub name: String,
    /// The app holds a read of it. False (not read yet, the last read failed, or `repos_prs` is
    /// off): `prs` is empty, not "none".
    pub read: bool,
    /// Open ones in gh's order, then merged and closed ones (its worktrees' branches'), newest first.
    pub prs: Vec<PrRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PrRow {
    pub number: u32,
    /// Its title, cleaned to one line; null where only its state was read (merged, closed).
    pub title: Option<String>,
    pub state: PrState,
    pub draft: bool,
    pub branch: Option<String>,
    pub base: Option<String>,
    /// Null where its checks were not read (merged, closed, an older one of no checkout).
    pub checks: Option<CheckState>,
    /// The checkout its branch is, as `GET tasks` names it in `repos`.
    pub worktree: Option<String>,
    /// That checkout's folder: `config.ts`'s alone, a device gets no path.
    #[serde(skip)]
    pub folder: Option<String>,
    /// The task working in that checkout, as its Repos row's badge picks it.
    pub task: Option<TaskId>,
    /// Only a plain `https://github.com/<owner>/<repo>/pull/<n>` (`prs::openable`).
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Passing,
    Failing,
    Pending,
    None,
}

/// The most characters of a title a device gets.
const TITLE: usize = 200;

impl Model {
    /// Each listed repository's pull requests, in the Repos section's order.
    pub fn remote_prs(&self) -> Vec<RepoPrs> {
        // Once for all, and only for one with a checkout: a feed's every look builds this.
        let placed = LazyCell::new(|| self.placed());
        let task = |path: &str| self.task_in(path, &placed);
        let repo = |repo: &crate::repos::Repo| {
            let Some((_, open, branches)) = self.prs.iter().find(|(of, ..)| *of == repo.path) else {
                return RepoPrs { name: repo.name.clone(), read: false, prs: Vec::new() };
            };
            // Only a branch read as the one checked out now (`checkout_branch`): none after a switch.
            let now: Vec<&Branch> = branches.iter().filter(|b| self.checkout_branch(&b.path) == Some(*b)).collect();
            // Each checkout's open one, picked once: a feed's every look builds this.
            let picked: Vec<(u32, &Branch)> =
                now.iter().filter_map(|b| prs::pick(open, b).map(|pr| (pr.number, *b))).collect();
            // Of two at it, the one of its name: the other may be made from it.
            let of_open = |pr: &Pr| {
                let mut of = picked.iter().filter(|(number, _)| *number == pr.number).map(|(_, b)| *b);
                of.clone().find(|b| prs::ours(pr, b)).or_else(|| of.next())
            };
            let mut rows: Vec<PrRow> = open.iter().map(|pr| self.remote_pr(pr, of_open(pr), &task)).collect();
            // A branch's read gives states alone: an open one it finds past the open list is left out.
            let shut = |pr: &&Pr| matches!(pr.state.as_deref(), Some("MERGED" | "CLOSED"));
            let mut shut: Vec<PrRow> = (now.iter())
                .flat_map(|b| b.prs.iter().flatten().filter(|pr| prs::ours(pr, b)).map(move |pr| (pr, *b)))
                .filter(|(pr, _)| shut(pr) && !open.iter().any(|o| o.number == pr.number))
                .map(|(pr, b)| self.remote_pr(pr, Some(b), &task))
                .collect();
            shut.sort_by_key(|row| std::cmp::Reverse(row.number));
            shut.dedup_by_key(|row| row.number);
            rows.extend(shut);
            RepoPrs { name: repo.name.clone(), read: true, prs: rows }
        };
        self.repos.iter().map(repo).collect()
    }

    /// `pr` as a device reads it, `branch` the checkout it is of.
    fn remote_pr(&self, pr: &Pr, branch: Option<&Branch>, task: &dyn Fn(&str) -> Option<TaskId>) -> PrRow {
        let path = branch.map(|b| b.path.as_str());
        let worktree = path.and_then(|path| self.repo_names().find(|(_, p)| *p == path)).map(|(n, _)| n.to_string());
        let state = match pr.state.as_deref() {
            Some("MERGED") => PrState::Merged,
            Some("CLOSED") => PrState::Closed,
            _ => PrState::Open,
        };
        // A merged or closed one comes from its branch's read: its state, no title or checks.
        let checks = match pr.summary().checks {
            Checks::NotRead => None,
            Checks::Passing => Some(CheckState::Passing),
            Checks::Failing => Some(CheckState::Failing),
            Checks::Running => Some(CheckState::Pending),
            Checks::None => Some(CheckState::None),
        };
        // Other people's text, a fork's branch name too: cleaned, one line, cut.
        let shown = |text: &Option<String>| text.as_deref().map(|t| prs::shown(t, TITLE));
        PrRow {
            number: pr.number,
            // A shut one's title is the Repos hover's alone (`prs::history`): a device gets none.
            title: (state == PrState::Open).then(|| shown(&pr.title)).flatten(),
            state,
            draft: pr.is_draft,
            branch: shown(&pr.head_ref_name),
            base: shown(&pr.base_ref_name),
            checks,
            worktree,
            folder: path.map(str::to_string),
            task: path.and_then(task),
            url: pr.link().map(str::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::prs::{Check, Login, Named};
    use crate::repos::{Repo, Worktree};

    fn worktree(name: &str, branch: &str) -> Worktree {
        Worktree { name: name.into(), path: format!("/code/{name}"), branch: Some(branch.into()), locked: false }
    }

    /// `app` (on `main`) with worktrees `app-zoom` (`fix/zoom`) and `app-old` (`old`); `web`, unread.
    fn listed() -> Model {
        let mut m = Model::default();
        let app = Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: Some("main".into()),
            worktrees: vec![worktree("app-zoom", "fix/zoom"), worktree("app-old", "old")],
        };
        let web = Repo { name: "web".into(), path: "/code/web".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app, web] });
        m
    }

    fn pr(number: u32, branch: &str, owner: &str) -> Pr {
        Pr {
            number,
            head_ref_name: Some(branch.into()),
            head_repository_owner: Some(Login { login: owner.into() }),
            head_repository: Some(Named { name: "app".into() }),
            is_cross_repository: owner != "o",
            ..Pr::default()
        }
    }

    fn branch(path: &str, name: &str, prs: Option<Vec<Pr>>) -> Branch {
        Branch { path: path.into(), name: name.into(), slug: Some("o/app".into()), prs, ..Branch::default() }
    }

    fn check(conclusion: &str) -> Check {
        Check {
            name: Some("ci".into()),
            status: Some("COMPLETED".into()),
            conclusion: Some(conclusion.into()),
            ..Check::default()
        }
    }

    #[test]
    fn a_repository_not_read_yet_says_so_and_lists_none() {
        let m = listed();
        let view = m.remote_prs();
        assert_eq!(
            view.iter().map(|r| (r.name.as_str(), r.read, r.prs.len())).collect::<Vec<_>>(),
            [("app", false, 0), ("web", false, 0)]
        );
    }

    #[test]
    fn open_ones_with_their_checks_then_merged_and_closed_each_with_its_worktree_and_task() {
        let mut m = listed();
        m.update(Action::TaskFromLine {
            line: "zoom >app-zoom".into(),
            known: Default::default(),
            open: false,
            body: None,
            by: None,
        });
        let zoom = Pr {
            title: Some("Fix \u{1b}[31mzoom\nnow".into()),
            is_draft: true,
            base_ref_name: Some("main".into()),
            status_check_rollup: Some(vec![check("SUCCESS"), check("FAILURE")]),
            url: Some("https://github.com/o/app/pull/7".into()),
            ..pr(7, "fix/zoom", "o")
        };
        // A fork's of the same branch name: the repository's, but no worktree's. Its link is no plain one.
        let forked = Pr {
            status_check_rollup: Some(vec![]),
            url: Some("https://github.com/o/app/pull/8?token=x".into()),
            ..pr(8, "fix/zoom", "mallory")
        };
        let state = |pr: Pr, s: &str| Pr { state: Some(s.into()), ..pr };
        let old = vec![
            state(Pr { title: Some("Internal migration".into()), ..pr(3, "old", "o") }, "MERGED"),
            state(pr(5, "old", "o"), "CLOSED"),
            state(pr(6, "old", "mallory"), "MERGED"),
        ];
        let branches = vec![
            branch("/code/app", "main", None),
            branch("/code/app-zoom", "fix/zoom", Some(vec![state(zoom.clone(), "OPEN")])),
            branch("/code/app-old", "old", Some(old)),
        ];
        let set = Action::SetPrs { repo: "/code/app".into(), prs: vec![zoom, forked], branches };
        m.update(set.sent_by(Origin::System));
        let app = &m.remote_prs()[0];
        assert!(app.read);
        let rows: Vec<_> =
            app.prs.iter().map(|r| (r.number, r.state, r.checks, r.worktree.as_deref(), r.task)).collect();
        assert_eq!(
            rows,
            [
                (7, PrState::Open, Some(CheckState::Failing), Some("app-zoom"), Some(1)),
                (8, PrState::Open, Some(CheckState::None), None, None),
                (5, PrState::Closed, None, Some("app-old"), None),
                (3, PrState::Merged, None, Some("app-old"), None),
            ]
        );
        let seven = &app.prs[0];
        assert_eq!(
            (seven.draft, seven.branch.as_deref(), seven.base.as_deref()),
            (true, Some("fix/zoom"), Some("main"))
        );
        assert_eq!(
            seven.title.as_deref().map(|t| t.contains('\n') || t.contains('\u{1b}')),
            Some(false),
            "{:?}",
            seven.title
        );
        assert_eq!(seven.url.as_deref(), Some("https://github.com/o/app/pull/7"));
        assert_eq!(app.prs[1].url, None);
        let json = serde_json::to_value(app).unwrap();
        assert_eq!(
            (&json["prs"][0]["state"], &json["prs"][0]["checks"]),
            (&serde_json::json!("open"), &serde_json::json!("failing"))
        );
        assert_eq!(app.prs[3].title, None, "a merged one's title stays on this Mac");
        assert!(!m.remote_prs()[1].read);
    }

    #[test]
    fn the_topic_moves_when_a_read_changes_what_a_device_sees() {
        let mut m = listed();
        let topic = |m: &Model| m.remote_digest().into_iter().find(|(topic, _)| topic == "prs").map(|(_, v)| v);
        let before = topic(&m);
        assert!(before.is_some());
        assert_eq!(topic(&m), before);
        let branches = vec![branch("/code/app-zoom", "fix/zoom", None)];
        let open = Pr { status_check_rollup: Some(vec![check("SUCCESS")]), ..pr(7, "fix/zoom", "o") };
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![open.clone()], branches: branches.clone() });
        let read = topic(&m);
        assert_ne!(read, before);
        // Its checks fail: moved again.
        let failing = Pr { status_check_rollup: Some(vec![check("FAILURE")]), ..open };
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![failing], branches });
        assert_ne!(topic(&m), read);
    }

    /// The phone's page looks a pull request's checks up by the words `GET prs` gives.
    #[test]
    fn the_phones_page_knows_each_word_for_checks() {
        let page = include_str!("../../../ottospace-remote/src/page/app.js");
        for state in [CheckState::Passing, CheckState::Failing, CheckState::Pending] {
            let word = serde_json::to_value(state).unwrap();
            assert!(page.contains(&format!("['{}', ['Checks ", word.as_str().unwrap())), "{word}");
        }
    }

    #[test]
    fn an_open_one_only_its_branch_read_found_is_left_out_and_a_forks_names_are_cleaned() {
        let mut m = listed();
        // Past the open list: the branch's read has its state alone.
        let past = Pr { state: Some("OPEN".into()), ..pr(2, "old", "o") };
        let forked = Pr { base_ref_name: Some("ma\u{1b}[31min".into()), ..pr(8, "fix/\u{202e}gnp\nx", "mallory") };
        let branches = vec![branch("/code/app-old", "old", Some(vec![past]))];
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![forked], branches }.sent_by(Origin::System));
        let rows = &m.remote_prs()[0].prs;
        assert_eq!(rows.iter().map(|r| r.number).collect::<Vec<_>>(), [8]);
        let shown = prs::shown("fix/\u{202e}gnp\nx", TITLE);
        assert_eq!((rows[0].branch.as_deref(), rows[0].base.as_deref()), (Some(shown.as_str()), Some("main")));
        assert!(!shown.contains('\n'));
    }

    #[test]
    fn a_checkouts_task_is_the_one_its_repos_row_shows() {
        let mut m = listed();
        for line in ["zoom >app-zoom", "zoom again >app-zoom"] {
            m.update(Action::TaskFromLine {
                line: line.into(),
                known: Default::default(),
                open: false,
                body: None,
                by: None,
            });
        }
        let branches = vec![branch("/code/app-zoom", "fix/zoom", None)];
        let set = Action::SetPrs { repo: "/code/app".into(), prs: vec![pr(7, "fix/zoom", "o")], branches };
        m.update(set.sent_by(Origin::System));
        assert_eq!(m.remote_prs()[0].prs[0].task, m.repo_task("/code/app-zoom"));
        assert_eq!(m.repo_task("/code/app-zoom"), Some(2));
    }
}
