//! A task's pull requests in the model (`crate::pr_links`): linked as its session is read, as its
//! worktree's branch has one, or as its agent says; and how each stands, as Repos last read it.

use super::{Action, Model};
use crate::goto::{Said, What};
use crate::pr_links::{Link, add};
use crate::prs::{Look, Pr, shown};
use crate::tasks::{Task, TaskId};

/// Sessions read for their pull requests alone at a time (`Model::unread_prs`).
const UNREAD_AT_ONCE: usize = 2;
/// The characters of a pull request's title go-to finds and shows.
const TITLE: usize = 100;

impl Model {
    /// Task `id` is linked to `links`; one with no repository is in the task's own.
    pub(super) fn link_prs(&mut self, id: TaskId, links: Vec<Link>, read: bool) {
        let home = self.tasks.get(id).and_then(|task| self.checkout_branch(self.task_checkout(task)?)?.slug.clone());
        let Some(task) = self.tasks.get_mut(id) else { return };
        add(&mut task.prs, links.into_iter().map(|link| Link { repo: link.repo.or_else(|| home.clone()), ..link }));
        task.prs_read |= read;
    }

    /// Each open task in a worktree is linked to the pull request of the branch checked out there now:
    /// a stack's are each kept as its agent goes from one branch to the next. Not a repository's own
    /// folder: tasks that never touched its branch work there too.
    pub(super) fn link_branch_prs(&mut self) {
        let link = |task: &Task| {
            let path = self.task_checkout(task).filter(|path| self.linked_worktree(path).is_some())?;
            let pr = self.checkout_pr(path).or_else(|| self.checkout_merged(path))?;
            Some((task.id, Link { repo: pr.base_slug(), number: pr.number, own: true }))
        };
        let found: Vec<(TaskId, Link)> = self.tasks.all().filter(|task| task.undone()).filter_map(link).collect();
        for (id, link) in found.into_iter().filter(|(_, link)| link.number > 0) {
            if let Some(task) = self.tasks.get_mut(id) {
                add(&mut task.prs, [link]);
            }
        }
    }

    /// The action that links the task of session `id` to what was read of it, if that says anything new.
    pub fn session_prs(&self, runner: &str, id: &str, links: Vec<Link>) -> Option<Action> {
        let task = self.tasks.adopter(runner, id)?;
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

    /// The pull request of `link` as last read, of the listed repositories.
    fn linked_pr(&self, link: &Link) -> Option<&Pr> {
        let read = self.prs.iter().flat_map(|(_, open, branches)| {
            open.iter().chain(branches.iter().filter_map(|branch| branch.prs.as_ref()).flatten())
        });
        read.filter(|pr| pr.number == link.number).find(|pr| link.repo.is_some() && pr.base_slug() == link.repo)
    }

    /// A task's own pull requests by number, a stack's in the order they were opened: `#12 draft`.
    pub(super) fn own_prs(&self, task: &Task) -> Vec<String> {
        let mut own: Vec<&Link> = task.prs.iter().filter(|link| link.own).collect();
        own.sort_by_key(|link| link.number);
        let line = |link: &Link| match self.linked_pr(link) {
            Some(pr) => format!("#{} {}", link.number, stands(pr)),
            None => format!("#{}", link.number),
        };
        own.into_iter().map(line).collect()
    }

    /// A task's pull requests in the words go-to finds them by. Titles are other people's text:
    /// drawn for the user, never in the state.
    pub(super) fn said_prs(&self, task: &Task) -> Vec<(Link, Said)> {
        let said = |link: &Link| {
            let mut words = format!("#{}", link.number);
            if let Some(pr) = self.linked_pr(link) {
                words += &format!(" {} · {}", shown(pr.title.as_deref().unwrap_or(""), TITLE), stands(pr));
            }
            (link.clone(), Said::new(if link.own { What::Pr } else { What::NamedPr }, &words))
        };
        task.prs.iter().map(said).collect()
    }
}

/// How a pull request stands, in a word.
fn stands(pr: &Pr) -> &'static str {
    match pr.state.as_deref() {
        Some("MERGED") => "merged",
        Some("CLOSED") => "closed",
        _ => match pr.summary().look {
            Look::Failing => "failing",
            Look::Draft => "draft",
            Look::Pending => "pending",
            Look::Ready => "ready",
            Look::Open => "open",
        },
    }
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
            m.tasks.list.last_mut().unwrap().repo = Some(repo.into());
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
        assert_eq!((own(&m, 1), own(&m, 2)), (vec!["#1 draft".to_string(), "#2 draft".into()], vec![]));
        // Merged and gone from the open list: still its.
        read(&mut m, "two", vec![]);
        assert_eq!(own(&m, 1), ["#1", "#2"]);
        assert_eq!(m.card(1, 0).unwrap().prs, ["#1", "#2"]);
    }

    #[test]
    fn an_agent_links_one_by_number_in_its_repository_and_no_client_says_a_session_was_read() {
        let mut m = model();
        read(&mut m, "one", vec![pr(1, "one"), pr(9, "elsewhere")]);
        let link = |read| Action::TaskPrs { id: 1, links: vec![Link { repo: None, number: 9, own: true }], read };
        assert_eq!(m.refusal(&link(true), Origin::Socket), Some(crate::pr_links::SHELLS_READ));
        assert_eq!(m.refusal(&link(false), Origin::Socket), None);
        m.update(link(false).sent_by(Origin::Socket));
        assert_eq!(own(&m, 1), ["#1 draft", "#9 draft"]);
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
}
