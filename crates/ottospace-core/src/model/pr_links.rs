//! A task's pull requests in the model (`crate::pr_links`): linked as its session is read, as its
//! worktree's branch has one, or as its agent says; and how each stands, as Repos last read it.

use std::collections::HashMap;

use super::{Action, Model};
use crate::goto::{Said, What};
use crate::pr_links::{Link, add};
use crate::prs::{Checks, Look, Pr, Review, shown};
use crate::tasks::{Task, TaskId};

/// Sessions read for their pull requests alone at a time (`Model::unread_prs`).
const UNREAD_AT_ONCE: usize = 2;
/// The characters of a pull request's title go-to finds and shows.
const TITLE: usize = 100;

/// Pull requests as last read, by number.
pub(super) type Read<'a> = HashMap<u32, Vec<&'a Pr>>;

impl Model {
    /// Every pull request read of the repositories listed now: an unlisted one's read is kept until its next.
    pub(super) fn read_prs(&self) -> impl Iterator<Item = &Pr> {
        let listed = |repo: &str| self.repos.iter().any(|listed| listed.path == repo);
        self.prs.iter().filter(move |(repo, ..)| listed(repo)).flat_map(|(_, open, branches)| {
            open.iter().chain(branches.iter().filter_map(|branch| branch.prs.as_ref()).flatten())
        })
    }

    pub(super) fn prs_by_number(&self) -> Read<'_> {
        let mut read = Read::new();
        self.read_prs().for_each(|pr| read.entry(pr.number).or_default().push(pr));
        read
    }

    /// `links` of `task`, one with no repository in the task's own: where its pull requests are read
    /// from, a fork's parent. None read there yet: as it was (`link_read_prs` says it later).
    fn at_home(&self, task: &Task, links: Vec<Link>) -> Vec<Link> {
        if links.iter().all(|link| link.repo.is_some()) {
            return links;
        }
        let of = self.task_repo(task).and_then(|repo| self.prs.iter().find(|(path, ..)| *path == repo.path));
        let home = of.and_then(|(_, open, branches)| {
            let read = open.iter().chain(branches.iter().filter_map(|branch| branch.prs.as_ref()).flatten());
            read.into_iter().find_map(Pr::base_slug)
        });
        links.into_iter().map(|link| Link { repo: link.repo.or_else(|| home.clone()), ..link }).collect()
    }

    /// Task `id` is linked to `links`.
    pub(super) fn link_prs(&mut self, id: TaskId, links: Vec<Link>, read: bool) {
        let Some(links) = self.tasks.get(id).map(|task| self.at_home(task, links)) else { return };
        let Some(task) = self.tasks.get_mut(id) else { return };
        add(&mut task.prs, links);
        task.prs_read |= read;
    }

    /// Pull requests were read. Links with no repository learn it. Each open task at work in a worktree is
    /// linked to the open one of the branch there now: a stack's are each kept as its agent goes from one
    /// to the next. Not in a repository's own folder: tasks that never touched its branch work there too.
    pub(super) fn link_read_prs(&mut self) {
        let unknown = self.tasks.list.iter().filter(|task| task.prs.iter().any(|link| link.repo.is_none()));
        let known: Vec<_> = unknown.map(|task| (task.id, self.at_home(task, task.prs.clone()))).collect();
        for (id, links) in known {
            if let Some(task) = self.tasks.get_mut(id) {
                task.prs.clear();
                add(&mut task.prs, links);
            }
        }
        // One started there: one filed there, not begun, has done nothing on its branch.
        let started = |task: &&Task| task.undone() && (task.started_at.is_some() || task.session.is_some());
        let there: Vec<(&Task, &str)> = (self.tasks.all().filter(started))
            .filter_map(|task| Some((task, self.task_checkout(task)?)))
            .filter(|(_, path)| self.linked_worktree(path).is_some())
            .collect();
        let link = |(task, path): &(&Task, &str)| {
            // Several there: only the one it was made for.
            let made = task.made.as_ref().is_some_and(|made| made.path == *path);
            if !made && there.iter().filter(|(_, other)| other == path).count() > 1 {
                return None;
            }
            // The branch's own, not the one it was made from (`prs::pick`).
            let pr = self.checkout_pr(path).filter(|pr| pr.number > 0)?;
            self.checkout_branch(path).filter(|branch| crate::prs::ours(pr, branch))?;
            Some((task.id, Link { repo: pr.base_slug(), number: pr.number, own: true }))
        };
        let found: Vec<(TaskId, Link)> = there.iter().filter_map(link).collect();
        for (id, link) in found {
            if let Some(task) = self.tasks.get_mut(id) {
                add(&mut task.prs, [link]);
            }
        }
    }

    /// The action that links the task of session `id` to what was read of it, if that says anything new.
    pub fn session_prs(&self, runner: &str, id: &str, links: Vec<Link>) -> Option<Action> {
        let task = self.tasks.adopter(runner, id)?;
        let links = self.at_home(task, links);
        let news = !task.prs_read || add(&mut task.prs.clone(), links.iter().cloned());
        news.then_some(Action::TaskPrs { id: task.id, links, read: true })
    }

    /// The sessions never read for their pull requests that `worked_sessions` does not give (tasks
    /// done, most), as it gives them: the newest, a few at a time.
    pub fn unread_prs(&self) -> Vec<(String, String, Option<String>)> {
        let worked = self.worked_sessions();
        let mut unread: Vec<&Task> = self.tasks.list.iter().filter(|task| !task.prs_read).collect();
        unread.sort_by_key(|task| std::cmp::Reverse((task.ended_at.max(task.finished_at), task.id)));
        let keys = unread.into_iter().filter_map(|task| {
            let link = task.session.as_ref()?;
            // Where it was started: the worktree made for it, gone or not.
            let dir = task.made.as_ref().map(|made| &made.path).or(task.works_in());
            Some((link.runner.clone(), link.id.clone(), dir.cloned()))
        });
        keys.filter(|(runner, id, _)| !worked.iter().any(|(r, i, _)| (r, i) == (runner, id)))
            .take(UNREAD_AT_ONCE)
            .collect()
    }

    /// A task's own pull requests, the newest first, as its row says it: `#12 draft`.
    pub(super) fn own_prs(&self, task: &Task) -> Vec<String> {
        let mut own: Vec<&Link> = task.prs.iter().filter(|link| link.own).collect();
        if own.is_empty() {
            return Vec::new();
        }
        own.sort_by_key(|link| std::cmp::Reverse(link.number));
        let read = self.prs_by_number();
        let line = |link: &Link| match linked(&read, link) {
            Some(pr) => format!("#{} {}", link.number, stands(pr)),
            None => format!("#{}", link.number),
        };
        own.into_iter().map(line).collect()
    }

    /// A task's pull requests in the words go-to finds them by. Titles are other people's text:
    /// drawn for the user, never in the state.
    pub(super) fn said_prs(&self, task: &Task, read: &Read) -> Vec<(Link, Said)> {
        let said = |link: &Link| {
            let mut words = format!("#{}", link.number);
            if let Some(pr) = linked(read, link) {
                words += &format!(" {} · {}", shown(pr.title.as_deref().unwrap_or(""), TITLE), stands(pr));
            }
            (link.clone(), Said::new(if link.own { What::Pr } else { What::NamedPr }, &words))
        };
        task.prs.iter().map(said).collect()
    }
}

/// The pull request of `link` among those read.
fn linked<'a>(read: &Read<'a>, link: &Link) -> Option<&'a Pr> {
    read.get(&link.number)?.iter().copied().find(|pr| link.repo.is_some() && pr.base_slug() == link.repo)
}

/// How a pull request stands, in its card's words: `draft`, `draft failing`, `changes requested`.
fn stands(pr: &Pr) -> String {
    let s = pr.summary();
    let now = match (pr.state.as_deref(), s.look) {
        (Some("MERGED"), _) => return "merged".into(),
        (Some("CLOSED"), _) => return "closed".into(),
        (_, Look::Failing) if s.checks == Checks::Failing => "failing",
        (_, Look::Failing) if s.review == Review::ChangesRequested => "changes requested",
        (_, Look::Failing) => "conflicts",
        (_, Look::Draft) => return "draft".into(),
        (_, Look::Pending) if s.checks == Checks::Running => "checks running",
        (_, Look::Pending) => "review required",
        (_, Look::Ready) => "ready",
        (_, Look::Open) => "open",
    };
    if s.draft { format!("draft {now}") } else { now.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Assign, Origin};
    use crate::prs::{Branch, Login, Named};
    use crate::repos::{Repo, Worktree};
    use crate::sessions;
    use crate::tasks::State;

    const TREE: &str = "/code/app-2";

    /// Task 1 in the worktree `app-2`, task 2 in the repository's own folder.
    fn model() -> Model {
        let mut m = Model::default();
        m.update(Action::SetRepos {
            repos: vec![Repo {
                name: "app".into(),
                path: "/code/app".into(),
                branch: Some("main".into()),
                worktrees: vec![Worktree {
                    name: "app-2".into(),
                    path: TREE.into(),
                    branch: Some("one".into()),
                    locked: false,
                }],
            }],
        });
        for repo in [TREE, "/code/app"] {
            let assign = Assign::default();
            m.update(Action::TaskAdd { title: "t".into(), priority: 2, state: State::Running, tab: None, assign });
            let task = m.tasks.list.last_mut().unwrap();
            (task.repo, task.started_at) = (Some(repo.into()), Some(1));
        }
        m
    }

    fn pr(number: u32, branch: &str) -> Pr {
        Pr {
            number,
            head_ref_name: Some(branch.into()),
            head_repository_owner: Some(Login { login: "o".into() }),
            head_repository: Some(Named { name: "app".into() }),
            url: Some(format!("https://github.com/o/app/pull/{number}")),
            title: Some(format!("Part {number}")),
            is_draft: true,
            ..Default::default()
        }
    }

    /// Repos read `app`: `branch` checked out in the worktree, `open` its open pull requests.
    fn read(m: &mut Model, branch: &str, open: Vec<Pr>) {
        for repo in &mut m.repos {
            repo.worktrees.iter_mut().for_each(|tree| tree.branch = Some(branch.into()));
        }
        let of = |path: &str, name: &str| Branch {
            path: path.into(),
            name: name.into(),
            slug: Some("o/app".into()),
            ..Default::default()
        };
        let branches = vec![of("/code/app", "main"), of(TREE, branch)];
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: open, branches }.sent_by(Origin::System));
    }

    fn own(m: &Model, id: TaskId) -> Vec<String> {
        m.own_prs(m.tasks.get(id).unwrap())
    }

    #[test]
    fn a_stacks_pull_requests_stay_the_worktrees_tasks_as_its_branch_changes() {
        let mut m = model();
        read(&mut m, "one", vec![pr(1, "one"), pr(5, "main")]);
        read(&mut m, "two", vec![pr(1, "one"), pr(2, "two")]);
        // Not the repository's own folder's: tasks of any work share it.
        assert_eq!((own(&m, 1), own(&m, 2)), (vec!["#2 draft".to_string(), "#1 draft".into()], vec![]));
        // Merged and gone from the open list: still its.
        read(&mut m, "two", vec![]);
        assert_eq!(own(&m, 1), ["#2", "#1"]);
        assert_eq!(m.card(1, 0).unwrap().prs, ["#2", "#1"]);
    }

    #[test]
    fn an_agent_links_one_by_number_in_its_repository_and_no_client_says_a_session_was_read() {
        let mut m = model();
        read(&mut m, "one", vec![pr(1, "one"), pr(9, "elsewhere")]);
        let link = |read| Action::TaskPrs { id: 1, links: vec![Link { repo: None, number: 9, own: true }], read };
        assert_eq!(m.refusal(&link(true), Origin::Socket), Some("only Taloplex reads sessions"));
        assert_eq!(m.refusal(&link(false), Origin::Socket), None);
        m.update(link(false).sent_by(Origin::Socket));
        assert_eq!(own(&m, 1), ["#9 draft", "#1 draft"]);
        assert_eq!(m.tasks.get(1).unwrap().prs[1].repo.as_deref(), Some("o/app"));
    }

    #[test]
    fn a_session_is_read_once_when_done_and_told_only_as_it_has_news() {
        let mut m = model();
        let task = m.tasks.get_mut(1).unwrap();
        task.session = Some(sessions::Link { runner: "claude".into(), id: "s1".into(), state: None });
        assert!(m.unread_prs().is_empty(), "at work: read as its work is");
        (m.tasks.get_mut(1).unwrap().state, m.now) = (State::Done, 1 << 40);
        assert_eq!(m.unread_prs(), [("claude".into(), "s1".into(), Some(TREE.into()))]);
        let links = || vec![Link { repo: Some("o/app".into()), number: 3, own: false }];
        let told = m.session_prs("claude", "s1", links()).unwrap();
        m.update(told.sent_by(Origin::System));
        assert_eq!((m.unread_prs(), m.session_prs("claude", "s1", links())), (vec![], None));
        assert!(own(&m, 1).is_empty(), "named alone is not its own");
        assert_eq!(m.session_prs("claude", "other", links()), None);
    }

    #[test]
    fn a_branchs_is_the_task_that_works_on_it_alone() {
        let mut m = model();
        // Filed there, not begun; then begun beside the first: whose the branch is, nobody knows.
        (m.tasks.get_mut(2).unwrap().repo, m.tasks.get_mut(2).unwrap().started_at) = (Some(TREE.into()), None);
        read(&mut m, "one", vec![pr(1, "one")]);
        assert_eq!((own(&m, 1), own(&m, 2)), (vec!["#1 draft".to_string()], vec![]));
        m.tasks.get_mut(2).unwrap().started_at = Some(2);
        read(&mut m, "two", vec![pr(1, "one"), pr(2, "two")]);
        assert_eq!((own(&m, 1), own(&m, 2)), (vec!["#1 draft".to_string()], vec![]));
    }

    #[test]
    fn a_number_alone_learns_its_repository_once_it_is_read_a_forks_parent() {
        let mut m = model();
        let link = |repo: Option<&str>| Link { repo: repo.map(Into::into), number: 7, own: false };
        m.update(Action::TaskPrs { id: 2, links: vec![link(None)], read: true }.sent_by(Origin::System));
        assert_eq!(m.tasks.get(2).unwrap().prs, [link(None)]);
        let up = Pr { url: Some("https://github.com/up/app/pull/3".into()), ..pr(3, "x") };
        read(&mut m, "one", vec![up]);
        assert_eq!(m.tasks.get(2).unwrap().prs, [link(Some("up/app"))]);
    }

    #[test]
    fn how_one_stands_says_draft_and_why_it_waits() {
        let draft = Pr { mergeable: Some("CONFLICTING".into()), ..pr(1, "x") };
        assert_eq!(stands(&draft), "draft conflicts");
        let asked = Pr { is_draft: false, review_decision: Some("CHANGES_REQUESTED".into()), ..pr(1, "x") };
        assert_eq!(stands(&asked), "changes requested");
        let waits = Pr { is_draft: false, review_decision: Some("REVIEW_REQUIRED".into()), ..pr(1, "x") };
        assert_eq!(stands(&waits), "review required");
    }
}
