//! Where work happens: a task's worktree, a workspace's default worktree, and the Repos click
//! that finds or makes the workspace of a checkout. A repository's own folder counts as its main
//! checkout. See `docs/ai/repos.md` and `docs/ai/spaces.md`.

use super::{Effect, Model, Space};
use crate::layout::Axis;
use crate::model::spaces::Owner;
use crate::repos::Repo;
use crate::runner::RunnerId;
use crate::sessions;
use crate::tasks::TaskId;
use crate::workbook::Workbook;

/// Why a client's → on a repository is refused: it opens the box over the user's work.
pub const NEW_TASK_USERS: &str = "only the user opens a new task from a repository's →";

/// How often a folder an agent moved into, that the Repos list does not hold yet, is looked for
/// again (ms), and for how long: a worktree made a moment ago may not be read yet.
pub(crate) const MOVE_RETRY_MS: u64 = 2_000;
pub(crate) const MOVE_WAIT_MS: u64 = 10_000;

/// A folder a task's agent said it works in, not yet a listed checkout of its repository.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moving {
    pub(crate) task: TaskId,
    pub(crate) cwd: String,
    /// When it was said, and when the list was last asked for again (ms).
    pub(crate) since: u64,
    pub(crate) asked: u64,
}

/// A new task's worktree the box asked git for (`asked`, on `branch`), not made yet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Making {
    pub(crate) task: TaskId,
    pub(crate) asked: String,
    pub(crate) branch: String,
    /// A bug report's (`bug_send`): its repository need not be listed.
    pub(crate) bug: bool,
    /// What a refused branch's retry needs: the repository, `worktrees_dir`, the pair's seed,
    /// and the branches git refused so far (`retry_worktree`).
    pub(crate) repo: String,
    pub(crate) root: String,
    pub(crate) seed: u64,
    pub(crate) refused: Vec<String>,
    /// The checkout it starts from (a call's member's); none: the repository's HEAD.
    pub(crate) from: Option<String>,
    /// What ends its branch after the pair: `-bob`, a member's. Else empty.
    pub(crate) tail: String,
    /// Why git refused it, as last said (`CallWorktree`).
    pub(crate) why: Option<String>,
    /// On a branch there is, the one the user picked: never another's place.
    pub(crate) there: bool,
}

impl Making {
    pub(super) fn new(task: TaskId, repo: String, root: String, branch: String, seed: u64) -> Self {
        Self {
            task,
            asked: String::new(),
            branch,
            bug: false,
            repo,
            root,
            seed,
            refused: Vec::new(),
            from: None,
            tail: String::new(),
            why: None,
            there: false,
        }
    }
}

/// How many branches git may refuse for one new task before it waits in its checkout.
pub(crate) const RETRIES: usize = 8;

/// The new-task box's choice, while it offers one: the task works in its checkout, or (`new`)
/// in a new worktree of `repo` (its name) on `branch`, a new one or (`there`) one it has.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct WorktreeChoice {
    pub new: bool,
    pub repo: String,
    pub branch: String,
    pub there: bool,
}

/// What ↵ asks for with the box's choice on: the worktree of the repository at `repo` on
/// `branch`, inside `root`.
#[derive(Clone)]
pub(crate) struct NewWorktree {
    pub(super) repo: String,
    pub(super) branch: String,
    root: String,
    /// Picked `branch` (`branch_pair`); the next pairs if git refuses it.
    seed: u64,
    /// `branch` is there already.
    pub(super) there: bool,
}

impl NewWorktree {
    /// As a time's start keeps it (`later`): a new branch is chosen when it starts, its folder then.
    pub(crate) fn fresh(self) -> crate::later::Fresh {
        let branch = self.there.then_some(self.branch);
        crate::later::Fresh { repo: self.repo, seed: self.seed, branch }
    }
}

/// The user's delete of a linked worktree that git is at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Deleting {
    pub(crate) path: String,
    pub(crate) repo: String,
    pub(crate) branch: String,
    /// One of Delete Done Worktrees…'s: told with the others, once (`Swept`).
    pub(crate) swept: bool,
}

/// Delete Done Worktrees…'s results so far, told in one toast once git is done with all.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Swept {
    pub(crate) gone: usize,
    /// The branches of those git kept, and the first one's reason.
    pub(crate) kept: Vec<String>,
    pub(crate) why: Option<String>,
}

/// A task and the listed checkout it works in (`Model::placed`).
pub(super) type Placed<'a> = (&'a crate::tasks::Task, &'a str);

/// A repository's checkouts: its own folder, then its worktrees.
pub(super) fn paths(repo: &crate::repos::Repo) -> impl Iterator<Item = &str> {
    std::iter::once(repo.path.as_str()).chain(repo.worktrees.iter().map(|worktree| worktree.path.as_str()))
}

/// True if `path` is in a worktree an agent's sub-agent made: Claude Code's
/// `<repo>/.claude/worktrees/agent-<id>`. Such a move is never the task's.
pub(crate) fn subagent_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.windows(3).any(|w| w[0] == ".claude" && w[1] == "worktrees" && w[2].starts_with("agent-"))
}

impl Model {
    /// The workspace's folder and its repository, if it is a listed checkout.
    pub fn workspace_repo(&self) -> Option<(&str, &crate::repos::Repo)> {
        let dir = self.workspace_folder()?;
        Some((dir, self.repos.iter().find(|repo| paths(repo).any(|path| path == dir))?))
    }

    /// The listed checkout `dir` is in or below: a repository's own folder or a worktree, the longest.
    pub fn checkout_at(&self, dir: &str) -> Option<&str> {
        // By bytes, `..` looked for once: every Repos row asks this of every task each frame, and
        // `sessions::below` splits both paths each time. A `dir` not in one form (`/code//app`) goes there.
        if dir.split('/').any(|part| part == "..") {
            return None;
        }
        let plain = !dir.contains("//") && !dir.contains("/./");
        let inside = |path: &&str| match plain {
            true => crate::talk::below(dir, path).is_some(),
            false => sessions::below(dir, path),
        };
        self.repos.iter().flat_map(paths).filter(inside).max_by_key(|path| path.len())
    }

    /// The listed checkout at `path` as Repos names it: its branch, else its folder's name.
    pub fn checkout_label(&self, path: &str) -> Option<&str> {
        self.repos.iter().find_map(|repo| match repo.path == path {
            true => Some(repo.branch.as_deref().unwrap_or(&repo.name)),
            false => repo.worktrees.iter().find(|tree| tree.path == path).map(|tree| tree.label()),
        })
    }

    /// Where `dir` is, as the drawer says it (`talk::where_of`): the listed repository it is in,
    /// and the worktree (a listed one, wherever its folder is: as Repos lists it), named by branch.
    pub fn where_at(&self, dir: &str, home: Option<&str>) -> crate::talk::Where {
        use crate::talk::Checkout;
        let checkout = self.checkout_at(dir);
        let repo = self.repos.iter().find(|repo| checkout.is_some_and(|at| paths(repo).any(|path| path == at)));
        let tree = repo.and_then(|repo| repo.worktrees.iter().find(|tree| Some(tree.path.as_str()) == checkout));
        let worktree = tree.map(|tree| Checkout { name: tree.label(), path: &tree.path });
        let repo = repo.map(|repo| Checkout { name: &repo.name, path: &repo.path });
        crate::talk::where_of(dir, home, repo, worktree)
    }

    /// Whether task `id`'s new worktree is still being made: its city is its checkout's till then.
    pub fn worktree_making(&self, id: TaskId) -> bool {
        self.making.iter().any(|making| making.task == id)
    }

    /// The worktree a task's agent works in: the one it moved into, while listed (`task_moved`),
    /// else the listed checkout of its folder. `None`: none (the home folder, or a folder outside
    /// the list).
    pub fn task_worktree(&self, id: TaskId) -> Option<&str> {
        self.task_checkout(self.tasks.get(id)?)
    }

    /// `task_worktree` of a task in hand: no lookup by id.
    pub(super) fn task_checkout<'a>(&'a self, task: &'a crate::tasks::Task) -> Option<&'a str> {
        let moved = task.worktree.as_deref().filter(|path| self.repo_listed(path));
        moved.or_else(|| self.checkout_at(task.dir()?))
    }

    /// The Project view's group of a task: its `#project`, else the name of the listed repository
    /// it works in (a task in a worktree of `ottospace` is in `ottospace`). `None`: neither.
    pub(crate) fn task_project(&self, task: &crate::tasks::Task) -> Option<String> {
        if task.project.is_some() {
            return task.project.clone();
        }
        self.task_repo(task).map(|repo| repo.name.clone())
    }

    /// Its checkout's repository, else the one its worktree was made of (Done removed it).
    pub(super) fn task_repo(&self, task: &crate::tasks::Task) -> Option<&crate::repos::Repo> {
        let holding = |at: &str| self.repos.iter().find(|repo| paths(repo).any(|path| path == at));
        let made = || task.made.as_ref().and_then(|made| holding(&made.repo));
        self.task_checkout(task).and_then(holding).or_else(made)
    }

    /// The listed worktree a task's agent moved into, if it did: where it works and starts now.
    pub fn task_moved(&self, id: TaskId) -> Option<&str> {
        let path = self.tasks.get(id)?.worktree.as_deref()?;
        self.repo_listed(path).then_some(path)
    }

    /// The checkouts of the repository that has `checkout` among its own.
    fn sibling_checkouts(&self, checkout: &str) -> Vec<&str> {
        let repo = self.repos.iter().find(|repo| paths(repo).any(|path| path == checkout));
        repo.map(|repo| paths(repo).collect()).unwrap_or_default()
    }

    /// A task's session said where its agent works now (`SessionWork`, the system's reading of
    /// it): in another checkout of its repository, the task works there from now on. Not for a
    /// runner whose records do not move with the agent, nor into a sub-agent's worktree. A folder
    /// the list does not hold yet: the list is read again (`Effect::ReadRepos`), a while.
    pub(crate) fn agent_cwd(&mut self, runner: &str, session: &str, cwd: String, effects: &mut Vec<Effect>) {
        if !RunnerId::named(runner).is_some_and(|runner| runner.spec().disk.cwd_moves) {
            return;
        }
        let Some(id) = self.tasks.adopter(runner, session).map(|task| task.id) else { return };
        // Said again (each read says the last one): nothing new.
        if self.agent_cwds.iter().any(|(task, seen)| *task == id && *seen == cwd) {
            return;
        }
        self.agent_cwds.retain(|(task, _)| *task != id);
        self.agent_cwds.push((id, cwd.clone()));
        self.moving.retain(|moving| moving.task != id);
        if subagent_path(&cwd) {
            return;
        }
        let now = self.now;
        self.moving.push(Moving { task: id, cwd, since: now, asked: now });
        if !self.follow_moves() {
            effects.push(Effect::ReadRepos);
        }
    }

    /// Each folder an agent moved into that is now a listed checkout of its task's repository:
    /// the task works there. True if none waits for the list. One that does stays, a task's
    /// last: any later read of the list (the user's + too) may find it.
    pub(crate) fn follow_moves(&mut self) -> bool {
        let moving = std::mem::take(&mut self.moving);
        let mut waits = false;
        for moving in moving {
            let Some(task) = self.tasks.get(moving.task) else { continue };
            // The worktree it moved into last, though no longer listed: what its workspace may still name.
            let stored = task.worktree.clone();
            // A task of no checkout of its own (a routine's folder) follows its agent into any
            // listed one: e.g. into a PR's worktree, then another repository's. Others, their own repository's.
            let own = task.dir().is_some_and(|dir| self.checkout_at(dir).is_some());
            let home = task.dir().is_some_and(|dir| sessions::below(&moving.cwd, dir));
            let Some(current) = self.task_worktree(moving.task).map(String::from) else {
                match self.checkout_at(&moving.cwd).map(String::from) {
                    Some(new) => {
                        // Below a listed one: a worktree in it may not be listed yet, so it waits too.
                        let exact = new == moving.cwd;
                        self.moved(moving.task, "", new);
                        if !exact {
                            waits = true;
                            self.moving.push(moving)
                        }
                    }
                    None if home => {}
                    None => {
                        waits = true;
                        self.moving.push(moving)
                    }
                }
                continue;
            };
            let at = if own {
                let siblings = self.sibling_checkouts(&current);
                siblings.into_iter().filter(|path| sessions::below(&moving.cwd, path)).max_by_key(|p| p.len())
            } else {
                self.checkout_at(&moving.cwd)
            };
            let at = at.map(String::from);
            let gone = stored.as_ref().filter(|stored| **stored != current);
            match at {
                Some(new) if new != current => self.moved(moving.task, stored.as_deref().unwrap_or(&current), new),
                // Back in the checkout it works in, after its last one went: that one is forgotten.
                Some(new) if gone.is_some() && new == moving.cwd => {
                    let was = gone.cloned().unwrap_or_default();
                    self.moved(moving.task, &was, new)
                }
                // In its own checkout: a `cd`, unless it is a new worktree there not listed yet.
                Some(same) if same == moving.cwd => {}
                // Back in its own folder of no checkout: it stays where it last worked.
                None if home => {}
                _ => {
                    waits = true;
                    self.moving.push(moving)
                }
            }
        }
        !waits
    }

    /// The task works in `new` now. Its workspace's default follows it from `was` (its worktree
    /// until now) when it is the workspace's only task; with others there, it stays as it is.
    fn moved(&mut self, id: TaskId, was: &str, new: String) {
        self.default_follows(id, was, Some(new.clone()));
        if let Some(task) = self.tasks.get_mut(id) {
            task.worktree = Some(new);
        }
    }

    /// A task's workspace's default follows it from `was` to `new` when it is the workspace's
    /// only task; with others there, it stays as it is. `new` none: no default.
    pub(super) fn default_follows(&mut self, id: TaskId, was: &str, new: Option<String>) {
        let of = self.task_space(id);
        let book = self.space_book(&of).filter(|book| book.worktree.as_deref() == Some(was)).map(|book| book.id);
        if let Some(book) = book.filter(|_| self.members(&of) == [id]) {
            self.workbooks.set_worktree(book, new);
        }
    }

    /// What ↵ in the new-task box would ask for with a new worktree: offered while the box is
    /// the drawer's, the task would start an agent in a listed checkout (the line's `>repo`, else
    /// the workspace's), not in a folder of its own, and there is a folder for worktrees.
    pub(crate) fn box_worktree(&self) -> Option<NewWorktree> {
        let root = self.repo_dirs.worktrees.clone()?;
        // A routine's or agent's line is written in its folder: no worktree (`routine_draft`, `agent_draft`).
        // Nor on a worker: it runs in the folder shared there.
        if self.compose.is_none()
            || self.box_sends()
            || self.compose_folder().is_some()
            || self.compose_routine
            || self.compose_agent.is_some()
        {
            return None;
        }
        let draft = self.compose_draft()?;
        // A worker's task runs in the worker's folder.
        if self.tagged_machine(&draft).is_some() {
            return None;
        }
        // The quick note's too: its ⌘↵ starts it.
        let starts =
            self.compose_plan().is_some_and(|plan| plan.starts || self.quick.is_some() && self.launches(&plan.agent));
        let named = draft.repo.as_deref().and_then(|name| self.repo_named(name));
        let place = match named {
            Some(path) => path,
            None => match self.box_shared_place() {
                (Some(repo), None) => repo,
                _ => return None,
            },
        };
        let repo = self.repos.iter().find(|repo| paths(repo).any(|path| path == place)).filter(|_| starts)?;
        let picked = self.box_branch().map(String::from);
        let there = picked.is_some();
        let branch = picked.unwrap_or_else(|| self.free_pair(&repo.path, &root, self.compose_seed, &[], ""));
        Some(NewWorktree { repo: repo.path.clone(), branch, root, seed: self.compose_seed, there })
    }

    /// The branch with no checkout picked in where's Existing branch: its worktree is made. A `>repo` or a folder in
    /// the line wins while it is there.
    pub(super) fn box_branch(&self) -> Option<&str> {
        let picked = self.compose_picked.branch.as_deref().filter(|_| !self.compose_worktree)?;
        let gone = self.compose_picked.repo.as_deref().is_none_or(|repo| !self.repo_listed(repo));
        if gone || self.compose_folder().is_some() {
            return None;
        }
        self.compose_line().is_some_and(|line| self.draft(line).repo.is_none()).then_some(picked)
    }

    /// A checkout of the repository at `repo` is on `branch`, or is being made on it.
    pub(super) fn checked_out(&self, repo: &str, branch: &str) -> bool {
        let of = self.repos.iter().find(|r| r.path == repo);
        let on = |at: &Option<String>| at.as_deref() == Some(branch);
        of.is_some_and(|r| on(&r.branch) || r.worktrees.iter().any(|tree| on(&tree.branch)))
            || self.making.iter().any(|making| making.repo == repo && making.branch == branch)
    }

    /// ↵ makes a worktree, where the box offers one: on a new branch, or the one picked.
    pub(super) fn box_makes(&self) -> bool {
        self.compose_worktree || self.box_branch().is_some()
    }

    /// Where's list is open and a worktree can be made: its repository's branches are read, once a box.
    pub(super) fn settle_branches(&mut self, effects: &mut Vec<Effect>) {
        if !self.compose_picker.as_ref().is_some_and(|(mark, _)| *mark == '>') {
            return;
        }
        let Some(repo) = self.box_worktree().map(|made| made.repo) else { return };
        if self.branches.as_ref().is_none_or(|(of, _)| *of != repo) {
            self.branches = Some((repo.clone(), Vec::new()));
            effects.push(Effect::ReadBranches { repo });
        }
    }

    /// A listed checkout is at `dir`, or one is being made there.
    fn dir_taken(&self, dir: &str) -> bool {
        self.repos.iter().any(|r| paths(r).any(|path| path == dir)) || self.making.iter().any(|m| m.asked == dir)
    }

    /// The pair of `seed` (`branch_pair`) for a new worktree of `repo` that no checkout, folder,
    /// worktree being made, nor `refused` (branches git has) takes; `tail` after it (`-bob`).
    pub(super) fn free_pair(&self, repo: &str, root: &str, seed: u64, refused: &[String], tail: &str) -> String {
        let taken = |pair: &str| {
            let branch = &format!("{pair}{tail}");
            let dir = crate::repos::worktree_dir(root, repo, &self.repos, branch);
            self.checked_out(repo, branch) || self.dir_taken(&dir) || refused.iter().any(|b| b == branch)
        };
        crate::repos::branch_pair(seed, taken) + tail
    }

    /// A refused branch for the worktree at `asked` is asked again on another (`retry_worktree`):
    /// the shell says nothing of it. `repos`: as read since, its repository still among them.
    pub fn retries_worktree(&self, asked: &str, repos: &[Repo]) -> bool {
        self.making.iter().any(|m| Self::retries(m, asked, repos))
    }

    fn retries(making: &Making, asked: &str, repos: &[Repo]) -> bool {
        let listed = repos.iter().any(|repo| repo.path == making.repo);
        making.asked == asked && !making.bug && !making.there && making.refused.len() < RETRIES && listed
    }

    /// Git refused a new task's worktree at `asked` for a branch it has (one Done kept, a
    /// remote's): the next free pair is asked for. False: not
    /// the box's, its repository no longer listed, or refused `RETRIES` times; the task waits in its checkout.
    pub(crate) fn retry_worktree(&mut self, asked: &str, effects: &mut Vec<Effect>) -> bool {
        let Some(at) = self.making.iter().position(|m| Self::retries(m, asked, &self.repos)) else { return false };
        let mut making = self.making.remove(at);
        making.refused.push(making.branch.clone());
        let branch = self.free_pair(&making.repo, &making.root, making.seed, &making.refused, &making.tail);
        let path = crate::repos::worktree_dir(&making.root, &making.repo, &self.repos, &branch);
        let (repo, root) = (making.repo.clone(), making.root.clone());
        effects.push(Effect::AddWorktree {
            repo,
            branch: branch.clone(),
            path: path.clone(),
            root,
            fresh: true,
            there: false,
            restore: false,
            from: making.from.clone(),
        });
        (making.asked, making.branch) = (path, branch);
        self.making.push(making);
        true
    }

    /// The box's choice of where the task works, while it offers one (`box_worktree`).
    pub fn compose_worktree(&self) -> Option<WorktreeChoice> {
        let NewWorktree { repo, branch, there, .. } = self.box_worktree()?;
        let repo = self.repos.iter().find(|r| r.path == repo).map_or(repo, |r| r.name.clone());
        Some(WorktreeChoice { new: self.box_makes(), repo, branch, there })
    }

    /// The user's ↵ with a new worktree chosen: the task gets a new workspace, named for it,
    /// selected, its conversation in front; the one it was asked from stays as it was ("this
    /// checkout" joins it). Git makes the worktree (`Effect::AddWorktree`), the workspace's default
    /// follows, and its agent starts there (`worktree_made`). A saved agent: as without.
    pub(crate) fn start_in_worktree(&mut self, id: TaskId, new: NewWorktree, effects: &mut Vec<Effect>) {
        // Kept until git makes it (`worktree_made`): failing, the next Start makes it.
        if let Some(task) = self.tasks.get_mut(id) {
            task.fresh = Some(new.clone().fresh());
        }
        if self.agent_start(&super::Subject::Task(id)).is_none() {
            return self.start(id, true, effects);
        }
        self.later_drop(id, effects);
        self.make_worktree_for(id, new, effects);
        self.talk_to(super::Subject::Task(id), true, effects);
    }

    /// A task's start at its time (`later`) in a new worktree of `fresh.repo`, a listed repository:
    /// as `start_in_worktree`, never shown. False: it cannot start now.
    pub(crate) fn start_fresh(&mut self, id: TaskId, fresh: &crate::later::Fresh, effects: &mut Vec<Effect>) -> bool {
        let Some(new) = self.worktree_of(fresh) else { return false };
        if self.agent_start(&super::Subject::Task(id)).is_none() {
            return false;
        }
        self.make_worktree_for(id, new, effects);
        true
    }

    /// `fresh`'s worktree, on a branch free now. None: it cannot be made (`fresh_ok`).
    pub(crate) fn worktree_of(&self, fresh: &crate::later::Fresh) -> Option<NewWorktree> {
        let root = self.repo_dirs.worktrees.clone().filter(|_| self.fresh_ok(fresh))?;
        // Checked out since, e.g. by another task: git would refuse a second.
        if fresh.branch.as_ref().is_some_and(|branch| self.checked_out(&fresh.repo, branch)) {
            return None;
        }
        let there = fresh.branch.is_some();
        let branch = fresh.branch.clone().unwrap_or_else(|| self.free_pair(&fresh.repo, &root, fresh.seed, &[], ""));
        Some(NewWorktree { repo: fresh.repo.clone(), branch, root, seed: fresh.seed, there })
    }

    /// `fresh`'s worktree can be made now: a worktrees folder, its repository listed, its branch (a file's) a name git takes.
    pub(crate) fn fresh_ok(&self, fresh: &crate::later::Fresh) -> bool {
        fresh.branch.as_ref().is_none_or(|branch| crate::repos::check_branch(branch).is_ok())
            && self.repo_dirs.worktrees.is_some()
            && self.repos.iter().any(|repo| repo.path == fresh.repo)
    }

    /// Asks git for task `id`'s new worktree, in a workspace of its own (made if it has none); its agent starts there
    /// once made (`worktree_made`).
    pub(crate) fn make_worktree_for(&mut self, id: TaskId, new: NewWorktree, effects: &mut Vec<Effect>) {
        // Its repository's checkout until git makes the worktree, the new workspace's default.
        self.share_place(id);
        // It has its workspace, or is in another's: never a second. Its conversation opened alone has a
        // space with no workspace, so no folder for its terminals: made, in the same space.
        let own = Owner::Task { id };
        if self.workbooks.bound_to(id).is_some() || self.task_space(id) != own {
            return self.ask_worktree(id, new, effects);
        }
        // Named for the task, not its branch (`brisk-otter`).
        let title = self.tasks.get(id).map(|task| task.title.clone());
        if let Owner::Workbook { id: book } = self.stray_workspace(title) {
            let checkout = self.tasks.get(id).and_then(|task| task.dir()).and_then(|dir| self.checkout_at(dir));
            self.workbooks.set_worktree(book, checkout.map(String::from));
            self.workbooks.bind(book, Some(id));
            // Its place on the row is its workspace's in the list (`settle_space_order`).
            if !self.spaces.iter().any(|space| space.of == own) {
                self.spaces.push(Space::new(own));
            }
        }
        self.ask_worktree(id, new, effects);
    }

    /// Asks git for `new`, task `id`'s.
    pub(crate) fn ask_worktree(&mut self, id: TaskId, new: NewWorktree, effects: &mut Vec<Effect>) {
        let NewWorktree { repo, branch, root, seed, there } = new;
        self.make_worktree(Making { there, ..Making::new(id, repo, root, branch, seed) }, effects);
    }

    /// Asks git for a new task's worktree, on a new branch, or the one picked.
    pub(super) fn make_worktree(&mut self, mut making: Making, effects: &mut Vec<Effect>) {
        let Making { repo, root, branch, from, there, .. } = making.clone();
        let mut path = crate::repos::worktree_dir(&root, &repo, &self.repos, &branch);
        // Its folder may hold another branch now (an agent's `git switch`): the next, `fix-zoom-2`.
        if there && self.dir_taken(&path) {
            path = (2..).map(|n| format!("{path}-{n}")).find(|path| !self.dir_taken(path)).unwrap_or(path);
        }
        making.asked = path.clone();
        self.making.push(making);
        effects.push(Effect::AddWorktree { repo, branch, path, root, fresh: true, there, restore: false, from });
    }

    /// A new task's worktree is made at `path`: the task works there (and its workspace's
    /// default with it, if it is its one task), and its agent starts, unless it went or runs.
    pub(crate) fn worktree_made(&mut self, id: TaskId, path: String, effects: &mut Vec<Effect>) {
        if self.tasks.there(id).is_none() {
            self.later.fired.retain(|fired| fired.task != id);
            return;
        }
        // A member's brief is its task's.
        let brief = self.tasks.get(self.tasks.host(id)).and_then(|task| task.materials_dir()).map(str::to_string);
        self.works_at(id, path);
        let subject = super::Subject::Task(id);
        // Nor one the user marked done or put away while git made it.
        let busy = self.talk_live(&subject) || self.starting.iter().any(|(of, _)| *of == subject) || self.put_away(id);
        if busy {
            // Its time's start is over with it: the next is the person's.
            self.later.fired.retain(|fired| fired.task != id);
        } else if self.later_holds(id, effects)
            && let Some(start) = self.agent_start(&subject)
        {
            self.launch(subject, start, brief, effects);
        }
    }

    /// The task works in its new worktree at `path`, its workspace's default with it.
    pub(super) fn works_at(&mut self, id: TaskId, path: String) {
        let was = self.tasks.get(id).and_then(|task| task.dir().cloned());
        if let Some(was) = was.as_deref().and_then(|dir| self.checkout_at(dir)).map(String::from) {
            self.default_follows(id, &was, Some(path.clone()));
        }
        if let Some(task) = self.tasks.get_mut(id) {
            (task.repo, task.folder, task.bug_saved, task.fresh) = (Some(path), None, false, None);
            // A time missed as git made it: it has its worktree.
            if let Some(later) = &mut task.later {
                later.worktree = None;
            }
        }
    }

    /// A while after a move into a folder not listed yet: the list is read again, until it is
    /// there or the wait is over (then only a read for another reason finds it).
    pub(crate) fn retry_moves(&mut self, effects: &mut Vec<Effect>) {
        let now = self.now;
        let waiting = |moving: &&mut Moving| now.saturating_sub(moving.since) <= MOVE_WAIT_MS;
        let due =
            self.moving.iter_mut().filter(waiting).filter(|moving| now.saturating_sub(moving.asked) >= MOVE_RETRY_MS);
        let mut ask = false;
        for moving in due {
            moving.asked = now;
            ask = true;
        }
        if ask {
            effects.push(Effect::ReadRepos);
        }
    }

    /// The workspace of a space: its own, or the one bound to its task.
    pub(crate) fn space_book(&self, of: &Owner) -> Option<&Workbook> {
        let id = match of {
            Owner::Workbook { id } => Some(*id),
            Owner::Task { id } => self.workbooks.bound_to(*id),
            Owner::Home | Owner::Session { .. } => None,
        };
        self.workbooks.get(id?)
    }

    /// A space's default worktree, while it is listed: where its new terminals and tasks start.
    pub fn space_worktree(&self, of: &Owner) -> Option<&str> {
        let path = self.space_book(of)?.worktree.as_deref()?;
        self.repo_listed(path).then_some(path)
    }

    /// A pane that just became a terminal, with no folder of its own, starts in its tab's
    /// checkout (one `open_repo` gave it or a new tab carried), else the default worktree of its
    /// tab's space, as listed now.
    pub(crate) fn start_in_default(&mut self, pane: u32) {
        let tab = self.tab_of(pane).and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
        let own = tab.and_then(|tab| tab.folder.as_deref()).filter(|path| self.repo_listed(path));
        let default = own.or_else(|| tab.and_then(|tab| self.space_worktree(&tab.space))).map(String::from);
        let terminal = |p: &&mut super::Pane| p.id == pane && p.kind == super::Kind::Terminal && p.cwd.is_none();
        if let Some(opened) = self.panes.iter_mut().find(terminal) {
            opened.cwd = default;
        }
    }

    /// What a workspace opened for a checkout is named: a worktree's branch, else its folder's
    /// name; a repository's own folder, the repository's name.
    pub(super) fn checkout_title(&self, path: &str) -> Option<String> {
        self.repos.iter().find_map(|repo| {
            let worktree = repo.worktrees.iter().find(|worktree| worktree.path == path);
            let named = worktree.map(|worktree| worktree.label().to_string());
            named.or((repo.path == path).then(|| repo.name.clone()))
        })
    }

    /// How lately a space was selected: higher is later; never, 0.
    pub(super) fn picked(&self, of: &Owner) -> usize {
        self.last_spaces.iter().rposition(|last| last == of).map_or(0, |at| at + 1)
    }

    /// The space a Repos row's click selects, and the task it puts in front: a workspace whose
    /// default it is, else one that holds a live task working there (the one started last). Of
    /// several, the one selected last, then the first on the row. `closed`: a workspace
    /// not on the row counts too (opening it is the user's).
    pub(crate) fn repo_space(&self, path: &str, closed: bool) -> Option<(Owner, Option<TaskId>)> {
        let on_row = |of: &Owner| self.spaces.iter().any(|space| space.of == *of);
        let books = self.workbooks.list.iter().map(|book| self.workbooks.space_of(&Owner::Workbook { id: book.id }));
        let defaults = books.filter(|of| self.space_worktree(of) == Some(path) && (closed || on_row(of)));
        let rank = |of: &Owner| (self.picked(of), std::cmp::Reverse(self.space_rank(of)));
        if let Some(of) = defaults.max_by_key(rank) {
            return Some((of, None));
        }
        let working = self.tasks.list.iter().filter(|task| !task.dismissed && self.task_checkout(task) == Some(path));
        let latest = |task: &&crate::tasks::Task| (task.started_at, task.created, task.id);
        let mut working: Vec<&crate::tasks::Task> = working.collect();
        working.sort_by_key(latest);
        // A task not done first; a done one's workspace opens with none put in front.
        let task = working.iter().max_by_key(|task| (task.undone(), rank(&self.task_space(task.id))))?;
        Some((self.task_space(task.id), Some(task.id).filter(|_| task.undone())))
    }

    /// A Repos row's click: the workspace of that checkout (`repo_space`), else, the user's, a
    /// new workspace for it (named by `checkout_title`, the checkout its default), empty,
    /// selected: the user opens a terminal if they want one. A client's opens a terminal as `OpenRepo` does.
    pub(crate) fn repo_click(&mut self, path: String, axis: Axis, user: bool, effects: &mut Vec<Effect>) {
        // Only the user's own step changes the front: git's answer to their + opens as a click, front aside.
        let front = self.by_user;
        match self.repo_space(&path, user) {
            Some((Owner::Workbook { id }, _)) if !self.spaces.iter().any(|s| s.of == Owner::Workbook { id }) => {
                // One closing whose space went with its last tab: the user's own click brings it back (#785).
                if front && self.workbooks.closing(id) {
                    self.workbook_reopen(id, effects)
                } else {
                    self.workbook_open(id, effects)
                }
            }
            Some((of, task)) => {
                self.open_space(of, effects);
                if let Some(task) = task.filter(|_| front) {
                    self.set_front(task);
                }
            }
            None if user => self.repo_workspace(path, effects),
            None => self.act(super::Action::OpenRepo { path, axis }, effects),
        }
    }

    /// A new workspace for a listed checkout, after the selected space, selected, empty: the
    /// checkout is its default, so its city shows and a terminal opened there starts in it.
    fn repo_workspace(&mut self, path: String, effects: &mut Vec<Effect>) {
        let Some(name) = self.checkout_title(&path) else { return };
        let of = self.stray_workspace(Some(name));
        if let Owner::Workbook { id } = of {
            self.workbooks.set_worktree(id, Some(path));
        }
        // After the selected workspace; from Home, at the row's end, as what Home makes goes.
        let after = self.spaces.iter().position(|space| space.of == *self.space() && space.of != Owner::Home);
        self.spaces.insert(after.map_or(self.spaces.len(), |at| at + 1), Space::new(of.clone()));
        self.list = None;
        self.open_space(of, effects);
    }

    /// The user's → on a repository: its workspace (`repo_click`), then the new-task box there
    /// (as ⌘N). An empty line gets the repository picked when the workspace's own place is
    /// another (its default `web`, a task there in `app`); a line the user wrote stays as it is.
    /// A capture draft keeps the box: only the workspace opens.
    pub(crate) fn repo_new_task(&mut self, path: String, axis: Axis, effects: &mut Vec<Effect>) {
        self.repo_click(path.clone(), axis, true, effects);
        let open = super::Action::OpenCompose { text: String::new() };
        if self.capture.is_some() || self.waits(&open).is_some() {
            return;
        }
        self.act(open, effects);
        let empty = self.compose_line().is_some_and(|line| line.is_empty());
        if empty && self.shared_place().0.as_deref() != Some(path.as_str()) {
            let name = self.repos.iter().find(|repo| repo.path == path).map(|repo| repo.name.clone());
            self.compose_pick('>', name);
        }
    }

    /// The worktree a task's row and rail item name while its workspace's tasks work in more
    /// than one: its checkout's name (`app-2`), else its folder's (`~`: the home folder).
    pub fn worktree_label(&self, id: TaskId) -> Option<String> {
        let members = self.members(&self.task_space(id));
        let first = members.first().map(|first| self.task_worktree(*first));
        let apart = members.iter().any(|other| Some(self.task_worktree(*other)) != first);
        if !apart || !members.contains(&id) {
            return None;
        }
        let checkout = self.task_worktree(id).and_then(|path| self.repo_name(path));
        let folder = || self.tasks.get(id)?.dir().map(|dir| crate::repos::name_of(dir));
        Some(checkout.or_else(folder).unwrap_or_else(|| "~".into()))
    }
}

impl Model {
    /// The listed linked worktree at `path`, and its repository. Never a repository's own folder.
    pub fn linked_worktree(&self, path: &str) -> Option<(&crate::repos::Repo, &crate::repos::Worktree)> {
        if self.repos.iter().any(|repo| repo.path == path) {
            return None;
        }
        self.repos.iter().find_map(|repo| Some((repo, repo.worktrees.iter().find(|w| w.path == path)?)))
    }

    /// True if a terminal is in `path` or below: its shell, the program in front of it, or the
    /// folder it started in.
    pub(crate) fn terminal_in(&self, path: &str) -> bool {
        self.terminal_in_but(path, &[])
    }

    /// `terminal_in`, but for the panes `but` (those about to close).
    pub(crate) fn terminal_in_but(&self, path: &str, but: &[super::PaneId]) -> bool {
        let terminal = |pane: &&super::Pane| pane.kind == super::Kind::Terminal && !but.contains(&pane.id);
        let mut cwds = self.panes.iter().filter(terminal).flat_map(|pane| {
            let live = self.terminals.iter().filter(|t| t.pane == pane.id);
            let live: Vec<&str> = live.flat_map(|t| [t.cwd.as_deref(), t.shell.as_deref()]).flatten().collect();
            live.into_iter().chain(pane.cwd.as_deref())
        });
        cwds.any(|dir| sessions::below(dir, path))
    }

    /// Why the worktree at `path` is not deleted now: a terminal is in it, or a task works there
    /// (not done, or its agent runs), as Done keeps one (`KEPT_TASK`): an adopted session's agent
    /// may run with no pane of ottospace's.
    pub fn worktree_busy(&self, path: &str) -> Option<&'static str> {
        self.busy(path, &self.placed())
    }

    /// The tasks a checkout's row asks about (not done, or its agent runs), each with its checkout
    /// (`task_checkout`): found once for every row of a frame, not once a row.
    pub(super) fn placed(&self) -> Vec<Placed<'_>> {
        let works = self.tasks.list.iter().filter(|t| self.works_there(t));
        works.filter_map(|t| Some((t, self.task_checkout(t)?))).collect()
    }

    /// A task that holds its checkout: not done, or its agent runs.
    fn works_there(&self, t: &crate::tasks::Task) -> bool {
        self.tasks.there(t.id).is_some()
            && (t.state != crate::tasks::State::Done || self.agent_runs(&crate::talk::Subject::Task(t.id)))
    }

    fn busy(&self, path: &str, placed: &[Placed]) -> Option<&'static str> {
        // Locked (e.g. by another tool's agent): git refuses to remove it, so never asked.
        if self.linked_worktree(path).is_some_and(|(_, w)| w.locked) {
            return Some(crate::repos::LOCKED);
        }
        if self.terminal_in(path) {
            return Some(crate::repos::TERMINAL_IN);
        }
        // A call's members work in worktrees of their own: no row says so, but none may be removed.
        let members = self.tasks.members.iter().filter(|t| self.works_there(t)).filter_map(|t| self.task_checkout(t));
        let mut held = placed.iter().map(|(_, at)| *at).chain(members);
        held.any(|at| sessions::below(at, path)).then_some(crate::repos::TASK_IN)
    }

    /// A linked worktree ready to delete; Repos draws × in its dot's place. One the new-task box
    /// made: listed on the branch it was made on, each task it was made for done or dismissed,
    /// its agent stopped, nothing left to merge by its branch's own read (`prs::nothing_to_merge`:
    /// unread is never "none"). Any other (the user's own, an outside session's): its own pull
    /// request merged at its commit (`prs::merged_at_head`). Either: no session working there;
    /// deletable (not locked, no terminal or live task in it).
    pub fn worktree_done(&self, path: &str) -> bool {
        self.done(path, &self.placed())
    }

    pub(super) fn done(&self, path: &str, placed: &[Placed]) -> bool {
        let Some((repo, tree)) = self.linked_worktree(path) else { return false };
        let made = |t: &&crate::tasks::Task| {
            t.made.as_ref().is_some_and(|m| {
                !m.removed && m.path == path && m.repo == repo.path && tree.branch.as_deref() == Some(m.branch.as_str())
            })
        };
        let mut owners = self.tasks.all().filter(made).peekable();
        let branch = self.checkout_branch(path);
        let finished = |t: &crate::tasks::Task| {
            (t.state == crate::tasks::State::Done || t.dismissed) && !self.agent_runs(&crate::talk::Subject::Task(t.id))
        };
        // Any session at work there, adopted or not: a dismissed task's goes on.
        let session = self.at_work.iter().any(|s| s.repo == path);
        let ready = match owners.peek() {
            Some(_) => owners.all(finished) && branch.is_some_and(crate::prs::nothing_to_merge),
            None => branch.is_some_and(crate::prs::merged_at_head),
        };
        // The repository's open list knows one of its: not done (its own read keeps only 30).
        ready
            && self.checkout_pr(path).is_none()
            && !session
            && self.activity(&[path], placed).0 == super::repo_dots::Activity::Idle
            && self.free(path, placed)
    }

    /// The user may be asked to delete it: a listed linked worktree, nothing in it, not being
    /// deleted, nor removed by a Done.
    pub(crate) fn deletable(&self, path: &str) -> bool {
        self.free(path, &self.placed())
    }

    fn free(&self, path: &str, placed: &[Placed]) -> bool {
        let asked = self.deleting.iter().any(|d| d.path == path) || self.removing(path).is_some();
        self.linked_worktree(path).is_some() && self.busy(path, placed).is_none() && !asked
    }

    /// Delete worktree…: the question first. In use: why not, and no question.
    pub(crate) fn worktree_delete_ask(&mut self, path: String, effects: &mut Vec<Effect>) {
        if let Some(why) = self.worktree_busy(&path) {
            return effects.push(Effect::Notice { text: why.into() });
        }
        if !self.deletable(&path) {
            return;
        }
        // The question is ottospace's own UI: a live window would cover it.
        self.leave(effects);
        self.confirm = Some(super::Confirm { delete: Some(path), ..super::Confirm::default() });
    }

    /// Every listed worktree ready to delete (`worktree_done`), in the Repos list's order.
    pub fn done_worktrees(&self) -> Vec<String> {
        let linked = self.repos.iter().flat_map(|repo| repo.worktrees.iter().map(|w| w.path.as_str()));
        let placed = self.placed();
        linked.filter(|path| self.done(path, &placed)).map(str::to_string).collect()
    }

    /// Delete Done Worktrees…: one question for all of them. None: why not, and no question.
    pub(crate) fn worktrees_delete_ask(&mut self, effects: &mut Vec<Effect>) {
        let paths = self.done_worktrees();
        if paths.is_empty() {
            return effects.push(Effect::Notice { text: crate::repos::NONE_DONE.into() });
        }
        self.leave(effects);
        self.confirm = Some(super::Confirm { delete_all: paths, ..super::Confirm::default() });
    }

    /// Yes to "Delete N done worktrees?": each still done, as Delete worktree…'s yes; one toast.
    pub(crate) fn worktrees_delete(&mut self, paths: Vec<String>, effects: &mut Vec<Effect>) {
        for path in paths {
            if self.worktree_done(&path) && self.worktree_delete(path, effects) {
                if let Some(d) = self.deleting.last_mut() {
                    d.swept = true;
                }
            }
        }
        // A batch still on its way: this one's join its toast.
        if self.deleting.iter().any(|d| d.swept) {
            self.swept.get_or_insert_default();
        }
    }

    /// Lock worktree or Unlock worktree: git locks or unlocks a listed linked one, if not so already.
    pub(crate) fn worktree_lock(&mut self, path: String, lock: bool, effects: &mut Vec<Effect>) {
        let Some((repo, worktree)) = self.linked_worktree(&path) else { return };
        if worktree.locked != lock {
            effects.push(Effect::LockWorktree { repo: repo.path.clone(), path, lock });
        }
    }

    /// Yes to "Delete this worktree?": git removes it, without `--force`; its branch stays.
    /// False: not asked of git (not deletable now).
    pub(crate) fn worktree_delete(&mut self, path: String, effects: &mut Vec<Effect>) -> bool {
        if !self.deletable(&path) {
            return false;
        }
        let Some((repo, worktree)) = self.linked_worktree(&path) else { return false };
        let (repo, branch) = (repo.path.clone(), worktree.branch.clone().unwrap_or_else(|| "(no branch)".into()));
        self.deleting.push(Deleting { path: path.clone(), repo: repo.clone(), branch, swept: false });
        effects.push(Effect::RemoveWorktree { task: None, repo, path, branch: None, force: false });
        true
    }

    /// What git did with the user's delete: gone (the list is read again; a workspace whose
    /// default it was falls back to its repository), or kept, and git's reason.
    pub(crate) fn worktree_deleted(&mut self, path: &str, kept: Option<String>, effects: &mut Vec<Effect>) {
        let Some(at) = self.deleting.iter().position(|d| d.path == path) else { return };
        let Deleting { repo, branch, swept, .. } = self.deleting.remove(at);
        if swept {
            let sweep = self.swept.get_or_insert_default();
            match &kept {
                Some(why) => {
                    sweep.kept.push(branch.clone());
                    sweep.why.get_or_insert_with(|| why.clone());
                }
                None => sweep.gone += 1,
            }
        }
        if let Some(why) = kept {
            if !swept {
                effects.push(Effect::Notice { text: why });
            }
            return self.swept_told(effects);
        }
        self.workbooks.default_gone(path, &repo);
        // A done task's own: removed, as its Done would (Undo adds it back).
        for task in self.tasks.all_mut() {
            if let Some(made) = task.made.as_mut().filter(|made| made.path == path) {
                made.removed = true;
            }
        }
        if !swept {
            effects.push(Effect::Told { text: format!("Deleted the worktree of {branch} · its branch is kept") });
        }
        effects.push(Effect::ReadRepos);
        self.swept_told(effects);
    }

    /// Once git is done with all of Delete Done Worktrees…'s: one toast (a notice from git's
    /// reply would be no one's). e.g. "Deleted 5 worktrees · their branches are kept",
    /// "Deleted 1 worktree, kept 1 · fix/x: <git's reason>".
    fn swept_told(&mut self, effects: &mut Vec<Effect>) {
        if self.deleting.iter().any(|d| d.swept) {
            return;
        }
        let Some(Swept { gone, kept, why }) = self.swept.take() else { return };
        let text = match (gone, why) {
            (1, None) => "Deleted 1 worktree · its branch is kept".into(),
            (_, None) => format!("Deleted {gone} worktrees · their branches are kept"),
            (_, Some(why)) => {
                let s = if gone == 1 { "" } else { "s" };
                format!("Deleted {gone} worktree{s}, kept {} · {}: {why}", kept.len(), kept.join(", "))
            }
        };
        effects.push(Effect::Told { text });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::{Repo, Worktree};

    /// `checkout_at` compares bytes: it must find what `sessions::below`, part by part, would.
    #[test]
    fn a_folders_checkout_is_the_longest_it_is_in_part_by_part() {
        let mut m = Model::default();
        let tree = |path: &str| Worktree { name: path.into(), path: path.into(), branch: None, locked: false };
        let worktrees = ["/code/app-2", "/code/app/.trees/fix", "/code/é"].map(tree).to_vec();
        m.repos = vec![Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees }];
        for (dir, at) in [
            ("/code/app", Some("/code/app")),
            ("/code/app/", Some("/code/app")),
            ("/code//app/src", Some("/code/app")),
            ("/code/./app-2", Some("/code/app-2")),
            ("/code/app/.", Some("/code/app")),
            ("/code/app/src/a..b", Some("/code/app")),
            ("/code/app-2/src", Some("/code/app-2")),
            ("/code/app/.trees/fix/src", Some("/code/app/.trees/fix")),
            ("/code/app/.trees/fixed", Some("/code/app")),
            ("/code/é/src", Some("/code/é")),
            ("/code/app-3", None),
            ("/code/app/../app-2", None),
            ("/code", None),
            ("code/app", None),
            ("", None),
        ] {
            assert_eq!(m.checkout_at(dir), at, "{dir}");
            let below = m.repos.iter().flat_map(paths).filter(|path| sessions::below(dir, path));
            assert_eq!(below.max_by_key(|path| path.len()), at, "{dir}");
        }
    }

    /// A task's folder is kept as written: one with `//` still keeps its worktree from being deleted.
    #[test]
    fn a_task_in_a_folder_written_unevenly_keeps_its_worktree() {
        let mut m = Model::default();
        let tree = Worktree { name: "app-2".into(), path: "/code/app-2".into(), branch: None, locked: false };
        m.repos = vec![Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![tree] }];
        let id = m.tasks.add("t".into(), 3, crate::tasks::State::NeedsYou);
        for folder in ["/code//app-2/src", "/code/./app-2"] {
            m.tasks.set_folder(id, Some(folder.into()));
            assert_eq!(m.worktree_busy("/code/app-2"), Some(crate::repos::TASK_IN), "{folder}");
            assert_eq!(m.repo_task("/code/app-2"), Some(id), "{folder}");
        }
    }
}
