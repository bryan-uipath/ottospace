//! `GET prs` of remote devices' dev transport: each listed repository's pull requests as the app
//! last read them (`prs`, the Repos section's read). Only what the model holds: nothing is read
//! for a device.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::Serialize;

use super::Model;
use crate::prs::{self, Branch, Checks, Pr};
use crate::tasks::TaskId;

/// A listed repository's pull requests.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RepoPrs {
    /// As `GET tasks` names it in `repos`.
    pub name: String,
    /// Read since the app started: else `prs` is empty, not "none".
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
    /// Null where its checks were not read (merged, closed).
    pub checks: Option<CheckState>,
    /// The checkout its branch is, as `GET tasks` names it in `repos`.
    pub worktree: Option<String>,
    /// The live task working in that checkout.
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
        let repo = |repo: &crate::repos::Repo| {
            let Some((_, open, branches)) = self.prs.iter().find(|(of, ..)| *of == repo.path) else {
                return RepoPrs { name: repo.name.clone(), read: false, prs: Vec::new() };
            };
            // Only a branch read as the one checked out now (`checkout_branch`): none after a switch.
            let now: Vec<&Branch> = branches.iter().filter(|b| self.checkout_branch(&b.path) == Some(*b)).collect();
            let of_open = |pr: &Pr| now.iter().find(|b| prs::pick(open, b).is_some_and(|p| p.number == pr.number));
            let mut rows: Vec<PrRow> = open.iter().map(|pr| self.remote_pr(pr, of_open(pr).copied())).collect();
            let mut shut: Vec<PrRow> = (now.iter())
                .flat_map(|b| b.prs.iter().flatten().filter(|pr| prs::ours(pr, b)).map(move |pr| (pr, *b)))
                .filter(|(pr, _)| !open.iter().any(|o| o.number == pr.number))
                .map(|(pr, b)| self.remote_pr(pr, Some(b)))
                .collect();
            shut.sort_by_key(|row| std::cmp::Reverse(row.number));
            shut.dedup_by_key(|row| row.number);
            rows.extend(shut);
            RepoPrs { name: repo.name.clone(), read: true, prs: rows }
        };
        self.repos.iter().map(repo).collect()
    }

    /// `pr` as a device reads it, `branch` the checkout it is of.
    fn remote_pr(&self, pr: &Pr, branch: Option<&Branch>) -> PrRow {
        let path = branch.map(|b| b.path.as_str());
        let worktree = path.and_then(|path| self.repo_names().find(|(_, p)| *p == path)).map(|(n, _)| n.to_string());
        let live = |t: &&crate::tasks::Task| !t.dismissed && path.is_some() && self.task_worktree(t.id) == path;
        let state = match pr.state.as_deref() {
            Some("MERGED") => PrState::Merged,
            Some("CLOSED") => PrState::Closed,
            _ => PrState::Open,
        };
        // A merged or closed one comes from its branch's read: its state, no title or checks.
        let checks = pr.status_check_rollup.as_ref().map(|_| match pr.summary().checks {
            Checks::Passing => CheckState::Passing,
            Checks::Failing => CheckState::Failing,
            Checks::Running => CheckState::Pending,
            Checks::None => CheckState::None,
        });
        let title = pr
            .title
            .as_deref()
            .map(|t| crate::ax::truncate(crate::transcript::clean(t).replace('\n', " ").trim(), TITLE));
        PrRow {
            number: pr.number,
            title,
            state,
            draft: pr.is_draft,
            branch: pr.head_ref_name.clone(),
            base: pr.base_ref_name.clone(),
            checks: checks.or((state == PrState::Open).then_some(CheckState::None)),
            worktree,
            task: self.tasks.list.iter().find(live).map(|t| t.id),
            url: pr.link().map(str::to_string),
        }
    }

    /// The change feed's `prs` topic: a value that moves when `remote_prs` does.
    pub(super) fn remote_prs_topic(&self) -> (String, u64) {
        let mut hasher = DefaultHasher::new();
        serde_json::to_string(&self.remote_prs()).unwrap_or_default().hash(&mut hasher);
        ("prs".into(), hasher.finish())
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
        m.update(Action::TaskFromLine { line: "zoom >app-zoom".into(), known: Default::default(), open: false });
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
            state(pr(3, "old", "o"), "MERGED"),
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
        assert!(!m.remote_prs()[1].read);
    }

    #[test]
    fn the_topic_moves_when_a_read_changes_what_a_device_sees() {
        let mut m = listed();
        let before = m.remote_prs_topic();
        assert_eq!(before.0, "prs");
        assert_eq!(m.remote_prs_topic(), before);
        let branches = vec![branch("/code/app-zoom", "fix/zoom", None)];
        let open = Pr { status_check_rollup: Some(vec![check("SUCCESS")]), ..pr(7, "fix/zoom", "o") };
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![open.clone()], branches: branches.clone() });
        let read = m.remote_prs_topic();
        assert_ne!(read, before);
        // Its checks fail: moved again.
        let failing = Pr { status_check_rollup: Some(vec![check("FAILURE")]), ..open };
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![failing], branches });
        assert_ne!(m.remote_prs_topic(), read);
    }
}
