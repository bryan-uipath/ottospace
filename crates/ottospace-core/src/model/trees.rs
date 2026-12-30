//! The worktrees tasks got on a machine, listed by repository in its Repos in Machines while the user has them open, and one
//! removed at their word: never one an agent works in, or whose task is not done.

use crate::hosts::Ask;
use crate::model::{Effect, Model};
use crate::tasks::{Task, TaskId};
use crate::workers::{Link, WorkerId};

/// The most worktrees a machine is taken to have.
const MAX: usize = 200;

/// One, as its machine says it; its branch's text cleaned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub alias: String,
    /// Its folder's name there: what asks for it to go.
    pub name: String,
    pub branch: Option<String>,
    /// This Mac's job that worked there last.
    pub job: Option<String>,
    pub busy: bool,
    /// Files not committed; none: git could not say.
    pub changes: Option<u32>,
    /// Commits on no other branch.
    pub commits: u32,
}

/// A machine's, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trees {
    /// None: not read yet.
    pub list: Option<Vec<Tree>>,
    pub reading: bool,
    /// Asked for while it was read: read once more.
    again: bool,
    /// The one going (alias, name).
    pub going: Option<(String, String)>,
    /// It is asked for once the read under way ends, by the changes the user saw.
    next: Option<u32>,
    /// Why the last read or removal did not come about.
    pub why: Option<String>,
}

fn commits(n: u32) -> String {
    format!("{n} commit{}", if n == 1 { "" } else { "s" })
}

impl Tree {
    /// Its branch, without the prefix all of them have; on none, its folder.
    pub fn title(&self) -> &str {
        self.branch.as_deref().map_or(&self.name, |b| b.strip_prefix("ottospace/").unwrap_or(b))
    }

    /// What its removal does, asked before it.
    pub fn goes(&self) -> String {
        let lost = match self.changes.unwrap_or(0) {
            0 => "Removes this folder there. All in it is committed, but for what git ignores.".to_string(),
            1 => "Removes this folder there for good: 1 file not committed is lost.".to_string(),
            n => format!("Removes this folder there for good: {n} files not committed are lost."),
        };
        match self.commits {
            0 => lost,
            n => format!("{lost} Its branch stays, for its {}.", commits(n)),
        }
    }
}

impl Model {
    /// `worker`'s Repos, or `repo` in them, opened or closed. Opened, its worktrees are read.
    pub(super) fn fold_repos(&mut self, worker: WorkerId, repo: Option<String>, effects: &mut Vec<Effect>) {
        let known = |repo: &String| self.machine_repos(worker).contains(repo);
        if !self.workers.iter().any(|w| w.id == worker) || !repo.as_ref().is_none_or(known) {
            return;
        }
        let whole = repo.is_none();
        let at = (worker, repo);
        if self.machine_repos_open.contains(&at) {
            self.machine_repos_open.retain(|open| *open != at);
        } else {
            self.machine_repos_open.push(at);
            if whole {
                self.read_trees(worker, effects);
            }
        }
    }

    /// Whether `worker`'s Repos are open under its open row, or with `repo`, that one in them.
    pub fn repos_open(&self, worker: WorkerId, repo: Option<&str>) -> bool {
        self.machines_open.contains(&worker)
            && self.machine_repos_open.iter().any(|(of, open)| *of == worker && open.as_deref() == repo)
    }

    /// The repositories `worker` shares, by name, and any else a worktree on it is of.
    pub fn machine_repos(&self, worker: WorkerId) -> Vec<String> {
        let shared = self.workers.iter().filter(|w| w.id == worker).flat_map(|w| w.aliases.iter());
        let trees = self.trees.get(&worker).and_then(|t| t.list.as_deref()).unwrap_or_default();
        let mut names: Vec<String> = shared.chain(trees.iter().map(|t| &t.alias)).cloned().collect();
        names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
        names.dedup();
        names
    }

    /// `worker`'s are read again, if its Repos are open and its link up.
    pub(super) fn read_trees(&mut self, worker: WorkerId, effects: &mut Vec<Effect>) {
        let up = self.workers.iter().any(|w| w.id == worker && w.link == Link::Up);
        if !up || !self.repos_open(worker, None) {
            return;
        }
        let trees = self.trees.entry(worker).or_default();
        if trees.reading {
            trees.again = true;
            return;
        }
        (trees.reading, trees.why) = (true, None);
        effects.push(Effect::TreesRead { worker, gone: None });
    }

    pub(super) fn drop_tree(&mut self, worker: WorkerId, alias: String, name: String, effects: &mut Vec<Effect>) {
        let Some(changes) = self.listed_tree(worker, &alias, &name).and_then(|t| t.changes) else { return };
        let Some(trees) = self.trees.get_mut(&worker) else { return };
        (trees.why, trees.going) = (None, Some((alias.clone(), name.clone())));
        // One answer at a time: that of the read under way is not this one's.
        if trees.reading {
            trees.next = Some(changes);
            return;
        }
        trees.reading = true;
        effects.push(Effect::TreesRead { worker, gone: Some((alias, name, changes)) });
    }

    /// `list` none: they could not be read, `why`; what was listed stays.
    pub(super) fn trees_said(
        &mut self,
        worker: WorkerId,
        list: Option<Vec<Tree>>,
        why: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        let Some(trees) = self.trees.get_mut(&worker).filter(|t| t.reading) else { return };
        let next = trees.next.take().zip(trees.going.clone());
        (trees.reading, trees.going) = (next.is_some(), trees.going.take().filter(|_| next.is_some()));
        trees.why = why.map(|why| crate::agents::plain(&why).chars().take(200).collect());
        if let Some(mut list) = list {
            // A name asks for it as it is: one that is not plain is none of ours.
            list.retain(|t| crate::agents::plain(&t.name) == t.name && t.name.chars().count() <= 100);
            list.truncate(MAX);
            for tree in &mut list {
                let branch = tree.branch.take();
                tree.branch = branch.map(|b| crate::agents::plain(&b).chars().take(100).collect());
            }
            list.sort_by_cached_key(|t| (t.alias.to_lowercase(), t.name.clone()));
            trees.list = Some(list);
        }
        if let Some((changes, (alias, name))) = next {
            effects.push(Effect::TreesRead { worker, gone: Some((alias, name, changes)) });
        } else if std::mem::take(&mut trees.again) {
            // What is said of a removal stays through the read after it.
            let why = trees.why.take();
            self.read_trees(worker, effects);
            self.trees.entry(worker).or_default().why = why;
        }
    }

    /// Its link dropped, or a new one came in its place: no answer is coming.
    pub(super) fn trees_lost(&mut self, worker: WorkerId) {
        if let Some(trees) = self.trees.get_mut(&worker).filter(|t| t.reading) {
            (trees.reading, trees.again) = (false, false);
            let sent = trees.next.take().is_none();
            trees.why = trees.going.take().map(|_| match sent {
                true => "its link was lost: it may be gone".into(),
                false => "its link was lost: not removed".into(),
            });
        }
    }

    fn listed_tree(&self, worker: WorkerId, alias: &str, name: &str) -> Option<&Tree> {
        self.trees.get(&worker)?.list.iter().flatten().find(|t| t.alias == alias && t.name == name)
    }

    /// The task whose agent worked there last, if it is on the list still.
    pub fn tree_task(&self, worker: WorkerId, tree: &Tree) -> Option<&Task> {
        let job = tree.job.as_ref()?;
        self.tasks.all().find(|t| t.job.as_ref().is_some_and(|j| j.worker == worker && j.id == *job))
    }

    /// Whether the user may have it removed: its agent ended, its task done, or gone, and git could say what is in it.
    pub fn tree_may_go(&self, worker: WorkerId, alias: &str, name: &str) -> bool {
        let up = self.workers.iter().any(|w| w.id == worker && w.link == Link::Up);
        let free = self.trees.get(&worker).is_some_and(|t| t.going.is_none());
        let fits = |t: &Tree| !t.busy && t.changes.is_some() && self.tree_task(worker, t).is_none_or(|t| !t.undone());
        let shown = self.repos_open(worker, None) && self.repos_open(worker, Some(alias));
        up && free && shown && self.listed_tree(worker, alias, name).is_some_and(fits)
    }

    /// Its row's words: who has it, then what only it holds.
    pub fn tree_words(&self, worker: WorkerId, tree: &Tree) -> String {
        let trees = self.trees.get(&worker);
        if trees.and_then(|t| t.going.as_ref()).is_some_and(|(a, n)| *a == tree.alias && *n == tree.name) {
            return "removing…".into();
        }
        let task = self.tree_task(worker, tree).filter(|t| t.undone());
        // As its task's row says it; another's agent, or none on the list, by what the machine says.
        let who = task.and_then(|t| t.shown().group()).map(|g| g.title().to_string());
        let who = who.or_else(|| tree.busy.then(|| "at work".to_string()));
        let holds = [
            tree.changes.filter(|n| *n > 0).map(|n| format!("{n} changed")),
            (tree.commits > 0).then(|| commits(tree.commits)),
            tree.changes.is_none().then(|| "not readable".to_string()),
        ];
        let words: Vec<String> = who.into_iter().chain(holds.into_iter().flatten()).collect();
        if words.is_empty() { "nothing of its own".into() } else { words.join(" · ") }
    }

    /// A job of `task`'s began or ended: its machine's list is old.
    pub(super) fn trees_moved(&mut self, task: TaskId, effects: &mut Vec<Effect>) {
        if let Some(worker) = self.tasks.get(task).and_then(|t| t.machine) {
            self.read_trees(worker, effects);
        }
    }

    /// The question on show, if it is of a worktree of `worker`'s: its alias and name.
    pub fn tree_asked(&self, worker: WorkerId) -> Option<(&str, &str)> {
        match &self.hosts.asked {
            Some(Ask::Tree(of, alias, name)) if *of == worker => Some((alias, name)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin, Section};
    use crate::workers::{JobState, Said};

    const ATLAS: WorkerId = WorkerId(9);

    fn tree(name: &str) -> Tree {
        Tree {
            alias: "app".into(),
            name: name.into(),
            branch: Some(format!("ottospace/{name}")),
            job: None,
            busy: false,
            changes: Some(0),
            commits: 0,
        }
    }

    fn fold(repo: Option<&str>) -> Action {
        Action::MachineRepos { worker: ATLAS, repo: repo.map(str::to_string) }
    }

    /// Machines shown, atlas up, its Repos and `app` in them opened: read once.
    fn opened() -> Model {
        let mut m = crate::model::workers::tests::paired();
        m.workers[0].link = Link::Up;
        m.update(Action::ToggleSection { section: Section::Machines });
        assert!(m.update(Action::MachineOpen { worker: ATLAS }).is_empty(), "its Repos closed");
        assert_eq!(m.update(fold(None)), [Effect::TreesRead { worker: ATLAS, gone: None }]);
        assert!(m.update(fold(Some("app"))).is_empty());
        m
    }

    fn said(m: &mut Model, list: Vec<Tree>) -> Vec<Effect> {
        m.update(Action::TreesSaid { worker: ATLAS, list: Some(list), why: None }.sent_by(Origin::System))
    }

    fn names(m: &Model) -> Vec<&str> {
        m.trees[&ATLAS].list.iter().flatten().map(|t| t.name.as_str()).collect()
    }

    /// Read as its Repos open, and again when a job there moves; asked for meanwhile, once more after.
    #[test]
    fn a_machines_worktrees_are_read_while_its_repos_are_open() {
        let mut m = opened();
        let id = crate::model::workers::tests::on_atlas(&mut m, JobState::Running);
        assert!(said(&mut m, vec![tree("two"), tree("one"), tree("\u{1b}[31m")]).len() == 1, "read once more");
        assert_eq!(names(&m), ["one", "two"], "one whose name is not plain is none of ours");
        assert!(said(&mut m, vec![tree("one")]).is_empty());
        assert!(said(&mut m, Vec::new()).is_empty() && names(&m) == ["one"], "nobody asked");
        m.update(fold(None));
        let job = m.tasks.get(id).and_then(|t| t.job.clone());
        let moved = Action::TaskJob { task: id, job };
        assert!(m.update(moved.sent_by(Origin::System)).is_empty(), "closed: not read");
    }

    /// Each repository shared is listed, one with no worktree too, and opens by itself; the user's click alone.
    #[test]
    fn a_machines_repositories_fold_by_the_users_click() {
        let mut m = opened();
        m.workers[0].aliases = vec!["web".into(), "app".into()];
        said(&mut m, vec![tree("one"), Tree { alias: "Old".into(), ..tree("two") }]);
        assert_eq!(m.machine_repos(ATLAS), ["app", "Old", "web"], "one shared no more: its worktree is there");
        assert!(m.repos_open(ATLAS, Some("app")) && !m.repos_open(ATLAS, Some("web")));
        m.update(fold(Some("web")).sent_by(Origin::Socket));
        m.update(fold(Some("gone")));
        assert!(!m.repos_open(ATLAS, Some("web")) && !m.repos_open(ATLAS, Some("gone")));
        // A question goes with the repository it is in.
        m.update(Action::HostAsk { ask: Some(Ask::Tree(ATLAS, "app".into(), "one".into())) });
        assert!(m.tree_asked(ATLAS).is_some());
        m.update(fold(Some("app")));
        assert_eq!((m.tree_asked(ATLAS), m.tree_may_go(ATLAS, "app", "one")), (None, false));
        // Its row closed, they are not on show; open again, they are read again.
        let row = Action::MachineOpen { worker: ATLAS };
        assert!(m.update(row.clone()).is_empty() && !m.repos_open(ATLAS, None));
        assert_eq!(m.update(row), [Effect::TreesRead { worker: ATLAS, gone: None }]);
        // Open again after a restart, once its worker is back.
        m.update(fold(Some("web")));
        let restore = |layout| Action::RestoreLayout { layout, gone: Vec::new(), home: None, launch: false };
        let mut back = Model::default();
        back.update(restore(Box::new(m.layout_file(&[], &[], 0))).sent_by(Origin::System));
        assert!(back.repos_open(ATLAS, None) && back.repos_open(ATLAS, Some("web")));
        back.update(Action::WorkersRestore { workers: Vec::new(), jobs: Vec::new() }.sent_by(Origin::System));
        assert!(back.machine_repos_open.is_empty(), "its worker gone");
    }

    /// Only at the user's yes, of one no agent is in and whose task is done; by what they saw.
    #[test]
    fn a_worktree_goes_at_the_users_word_once_its_task_is_done() {
        let mut m = opened();
        let id = crate::model::workers::tests::on_atlas(&mut m, JobState::Ended);
        let job = m.tasks.get(id).and_then(|t| t.job.as_ref()).map(|j| j.id.clone());
        let list = vec![
            Tree { busy: true, ..tree("busy") },
            Tree { changes: Some(2), commits: 1, ..tree("done") },
            Tree { changes: None, ..tree("odd") },
            Tree { job, ..tree("waits") },
        ];
        said(&mut m, list.clone());
        said(&mut m, list);
        let ask = |name: &str| Ask::Tree(ATLAS, "app".into(), name.into());
        let may = |m: &Model| ["busy", "done", "odd", "waits"].map(|name| m.tree_may_go(ATLAS, "app", name));
        assert_eq!(may(&m), [false, true, false, false]);
        let words: Vec<String> = m.trees[&ATLAS].list.iter().flatten().map(|t| m.tree_words(ATLAS, t)).collect();
        assert_eq!(words[..3], ["at work", "2 changed · 1 commit", "not readable"]);
        m.tasks.set_state(id, crate::tasks::State::Done);
        assert!(m.tree_may_go(ATLAS, "app", "waits"), "its task done");

        m.update(Action::HostAsk { ask: Some(ask("busy")) });
        assert_eq!(m.hosts.asked, None);
        m.update(Action::HostAsk { ask: Some(ask("done")) }.sent_by(Origin::Socket));
        assert_eq!(m.hosts.asked, None, "the user's alone");
        assert!(m.update(Action::HostDo { ask: ask("done") }).is_empty(), "not asked");
        m.update(Action::HostAsk { ask: Some(ask("done")) });
        assert_eq!(m.tree_asked(ATLAS), Some(("app", "done")));
        let gone = Some(("app".to_string(), "done".to_string(), 2));
        assert_eq!(m.update(Action::HostDo { ask: ask("done") }), [Effect::TreesRead { worker: ATLAS, gone }]);
        let going = m.trees[&ATLAS].list.iter().flatten().find(|t| t.name == "done").map(|t| m.tree_words(ATLAS, t));
        assert_eq!(going.as_deref(), Some("removing…"));
        assert_eq!(may(&m), [false; 4], "one at a time");
        // Its link lost: no answer comes, and it may be gone.
        m.update(Action::WorkerLost { worker: ATLAS, at: 1 }.sent_by(Origin::System));
        assert!(m.trees[&ATLAS].why.as_deref().is_some_and(|why| why.contains("may be gone")));
        assert!(!m.trees[&ATLAS].reading);
    }

    /// Its link back: read again, by open Repos alone.
    #[test]
    fn open_repos_are_read_again_once_its_link_is_back() {
        let mut m = opened();
        m.update(Action::WorkerLost { worker: ATLAS, at: 1 }.sent_by(Origin::System));
        let hello = Said::Hello {
            os: crate::workers::Os::Linux,
            arch: "x86_64".into(),
            runners: Vec::new(),
            aliases: vec!["app".into()],
            policy_rev: 1,
            offline_limit: 0,
            moves: true,
            gives: true,
            limits: true,
            access: Default::default(),
            levels: true,
            raises: None,
        };
        let back = m.update(Action::WorkerSaid { worker: ATLAS, said: hello }.sent_by(Origin::Worker(ATLAS)));
        assert!(back.contains(&Effect::TreesRead { worker: ATLAS, gone: None }), "{back:?}");
    }

    /// A read under way neither takes the question away nor answers it.
    #[test]
    fn a_question_outlives_a_read_and_its_yes_waits_for_it() {
        let mut m = opened();
        let id = crate::model::workers::tests::on_atlas(&mut m, JobState::Running);
        said(&mut m, vec![tree("one")]);
        said(&mut m, vec![tree("one")]);
        let ask = Ask::Tree(ATLAS, "app".into(), "one".into());
        m.update(Action::HostAsk { ask: Some(ask.clone()) });
        let job = m.tasks.get(id).and_then(|t| t.job.clone());
        m.update(Action::TaskJob { task: id, job }.sent_by(Origin::System));
        assert!(m.trees[&ATLAS].reading && m.tree_asked(ATLAS).is_some());
        assert!(m.update(Action::HostDo { ask: ask.clone() }).is_empty(), "after the read");
        let gone = Some(("app".to_string(), "one".to_string(), 0));
        assert_eq!(said(&mut m, vec![tree("one")]), [Effect::TreesRead { worker: ATLAS, gone }]);
        assert_eq!(m.tree_words(ATLAS, &tree("one")), "removing…");
        assert!(said(&mut m, Vec::new()).is_empty() && names(&m).is_empty());
        assert!(!m.trees[&ATLAS].reading);
    }

    #[test]
    fn what_a_removal_loses_is_said() {
        let said = Tree { changes: Some(3), commits: 2, ..tree("a") }.goes();
        assert_eq!(
            said,
            "Removes this folder there for good: 3 files not committed are lost. Its branch stays, for its 2 commits."
        );
        assert!(tree("a").goes().contains("All in it is committed"));
        assert_eq!((tree("a").title(), Tree { branch: None, ..tree("b") }.title()), ("a", "b"));
    }
}
