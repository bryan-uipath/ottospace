//! A task not started yet (filed for later, or its start failed): who will work it and where,
//! changed from its conversation's foot. Three chips, each a row menu (`MenuOf::Start`): its agent,
//! its repository, and this checkout or a new worktree. What is picked is kept on the task, so
//! Start, and its time (`later`), use it.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::{Effect, Model, Subject};
use crate::agents;
use crate::later::Fresh;
use crate::tasks::{Task, TaskId};

const NO_WORKTREE: &str = "its new worktree cannot be made (no `worktrees_dir`, or its repository is not listed)";

/// Which of a task's choices a chip, and its menu, changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartPick {
    Agent,
    Repo,
    Worktree,
}

impl StartPick {
    pub const ALL: [StartPick; 3] = [StartPick::Agent, StartPick::Repo, StartPick::Worktree];

    /// Its chip's control, after `talk:`.
    pub fn control(self) -> &'static str {
        match self {
            StartPick::Agent => "start-agent",
            StartPick::Repo => "start-repo",
            StartPick::Worktree => "start-worktree",
        }
    }

    /// Its menu's heading.
    pub fn title(self) -> &'static str {
        match self {
            StartPick::Agent => "Agent",
            StartPick::Repo => "Repository",
            StartPick::Worktree => "Where",
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            StartPick::Agent => "Which agent starts it",
            StartPick::Repo => "Which repository it starts in",
            StartPick::Worktree => "This checkout or a new worktree",
        }
    }
}

/// What a row sets.
#[derive(Clone, Debug, PartialEq, Hash)]
enum Set {
    Agent(String),
    /// A listed repository's path; none: the home folder.
    Repo(Option<String>),
    Worktree(bool),
}

/// A row of a chip's menu; `on`: the task's now.
#[derive(Clone, Debug, PartialEq)]
pub struct StartRow {
    pub name: String,
    pub on: bool,
    set: Set,
}

impl StartRow {
    /// Tells its row from another at its place, once the list under an open menu changed.
    pub(crate) fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.set.hash(&mut hasher);
        hasher.finish()
    }
}

impl Model {
    /// Task `id`, while what its start uses can still be changed: never started, no routine's run.
    pub(super) fn start_open(&self, id: TaskId) -> Option<&Task> {
        let task = self.tasks.live(id).filter(|task| task.undone() && !task.unattended())?;
        self.never_started(id).then_some(task)
    }

    /// The chips of task `id`, each with the words of its choice now. None: nothing to change.
    pub fn start_picks(&self, id: TaskId) -> Vec<(StartPick, String)> {
        let label = |pick| Some((pick, self.start_rows(id, pick).into_iter().find(|row| row.on)?.name));
        StartPick::ALL.into_iter().filter_map(label).collect()
    }

    /// The rows of `pick`'s menu for task `id`, the task's own `on`. None: it is not offered.
    pub fn start_rows(&self, id: TaskId, pick: StartPick) -> Vec<StartRow> {
        let Some(task) = self.start_open(id) else { return Vec::new() };
        // Where it works is said by what it is: a draft's file's folder, a report's worktree, a worker's folder.
        let placed = task.bug_saved || task.routine_draft || task.agent_draft.is_some() || task.machine.is_some();
        match pick {
            StartPick::Agent => self.start_agents(task),
            _ if placed => Vec::new(),
            StartPick::Repo => self.start_repos(task),
            // One chosen that cannot be made now is still shown: only the user's pick drops it.
            StartPick::Worktree
                if task.new_worktree().is_some()
                    || (self.start_repo(task).is_some() && self.repo_dirs.worktrees.is_some()) =>
            {
                let new = task.new_worktree().is_some();
                let row = |name: &str, to| StartRow { name: name.into(), on: new == to, set: Set::Worktree(to) };
                let on = task.new_worktree().and_then(|fresh| fresh.branch.as_ref());
                let made = on.map_or("new worktree".into(), |branch| format!("worktree on {branch}"));
                vec![row("this checkout", false), row(&made, true)]
            }
            StartPick::Worktree => Vec::new(),
        }
    }

    /// The default agent, the saved ones, then each runner and its models: those that start.
    fn start_agents(&self, task: &Task) -> Vec<StartRow> {
        let now = task.who().unwrap_or(self.default_agent()).to_string();
        let saved = self.saved_agents.iter().map(|saved| saved.name.clone()).filter(|name| self.is_saved(name));
        // No aliases: a row has no room for the model one stands for, and that model has a row.
        let built_in = agents::names(&self.models, Vec::new()).into_iter().filter(|name| self.alias(name).is_none());
        // On a worker, only what it runs (as it last said).
        let worker = task.machine.and_then(|id| self.workers.iter().find(|w| w.id == id));
        let runs = |runner| worker.is_none_or(|w| crate::workers::unrun(w, runner).is_none());
        let mut names: Vec<String> = Vec::new();
        for name in std::iter::once(self.default_agent().to_string()).chain(saved).chain(built_in) {
            let starts = self.agent(&name).runner.is_some_and(runs);
            if starts && !names.iter().any(|seen| seen.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
        // Its own, though no list has it (a model typed, a saved agent gone): still the one chosen.
        if !names.iter().any(|name| name.eq_ignore_ascii_case(&now)) {
            names.insert(0, now.clone());
        }
        let row = |name: String| StartRow { on: name.eq_ignore_ascii_case(&now), set: Set::Agent(name.clone()), name };
        names.into_iter().map(row).collect()
    }

    fn start_repos(&self, task: &Task) -> Vec<StartRow> {
        let at = task.dir();
        let none = StartRow { name: "no repository".into(), on: at.is_none(), set: Set::Repo(None) };
        let listed = self.repos.iter().map(|repo| StartRow {
            name: repo.name.clone(),
            on: at == Some(&repo.path),
            set: Set::Repo(Some(repo.path.clone())),
        });
        let mut rows: Vec<StartRow> = std::iter::once(none).chain(listed).collect();
        if let Some(at) = at.filter(|_| !rows.iter().any(|row| row.on)) {
            let name = super::short(self.home.as_deref(), at);
            rows.push(StartRow { name, on: true, set: Set::Repo(Some(at.clone())) });
        }
        rows
    }

    /// The listed repository `task`'s checkout is of: a new worktree can be made of it.
    fn start_repo(&self, task: &Task) -> Option<&str> {
        let at = task.repo.as_deref().filter(|_| task.folder.is_none())?;
        let repo = self.repos.iter().find(|repo| super::worktrees::paths(repo).any(|path| path == at))?;
        Some(&repo.path)
    }

    /// Row `at` of `pick`'s menu taken, the user's act: kept on task `id`. One armed to start at
    /// its time stays armed, as it is now.
    pub(crate) fn start_pick(&mut self, id: TaskId, pick: StartPick, at: usize, effects: &mut Vec<Effect>) {
        let Some(row) = self.start_rows(id, pick).into_iter().nth(at).filter(|row| self.by_user && !row.on) else {
            return;
        };
        let was = self.later_was(id, effects);
        match row.set {
            Set::Agent(name) => {
                self.untag(id, '@');
                self.retag(id, name, effects);
            }
            Set::Repo(path) => {
                self.untag(id, '>');
                let was = self.tasks.get(id).and_then(Task::new_worktree).cloned();
                // Its workspace's default was its checkout: the one picked now.
                let at = self.tasks.get(id).and_then(Task::dir).and_then(|dir| self.checkout_at(dir));
                if let Some(at) = at.map(String::from) {
                    self.default_follows(id, &at, path.clone());
                }
                // A new worktree stays one, of the repository picked.
                let next = was.zip(path.clone()).map(|(fresh, repo)| {
                    // A branch is its repository's.
                    let branch = fresh.branch.filter(|_| fresh.repo == repo);
                    Fresh { repo, seed: fresh.seed, branch }
                });
                if let Some(task) = self.tasks.get_mut(id) {
                    (task.repo, task.folder, task.alias) = (path, None, None);
                }
                self.set_fresh(id, next);
            }
            Set::Worktree(new) => {
                let repo = self.tasks.get(id).and_then(|task| self.start_repo(task)).map(String::from);
                let seed = self.now;
                self.set_fresh(id, repo.filter(|_| new).map(|repo| Fresh { repo, seed, branch: None }));
            }
        }
        self.later_rearm(id, was, effects);
    }

    fn set_fresh(&mut self, id: TaskId, fresh: Option<Fresh>) {
        if let Some(task) = self.tasks.get_mut(id) {
            task.set_new_worktree(fresh);
        }
    }

    /// The tag of `mark` out of the line task `id` was filed from: its first message would name what
    /// it no longer uses (`>app` once in another repository).
    fn untag(&mut self, id: TaskId, mark: char) {
        use crate::compose::{Part, parts};
        // A call's `@` tags are its members: they stay.
        let kept = |task: &&mut Task| mark == '@' && task.board.is_some();
        let Some(task) = self.tasks.get_mut(id).filter(|task| !kept(task)) else { return };
        let Some(line) = task.line.take() else { return };
        // A repository only a worker has (`alias`) is a tag too.
        let mut filed = task.clone();
        filed.repo = filed.repo.or(filed.alias.take().filter(|alias| alias != crate::workers::HOME_ALIAS));
        let mut text = String::new();
        for part in parts(&line, &filed) {
            match part {
                Part::Tag { mark: of, .. } if of == mark => text.truncate(text.trim_end_matches(' ').len()),
                Part::Tag { word, .. } => text.push_str(&word),
                Part::Text(words) => text.push_str(&words),
            }
        }
        task.line = Some(text.trim().to_string());
    }

    /// The new worktree chosen for task `id`, while its start would make it here: not a worker's,
    /// which runs in the worker's folder.
    fn chosen(&self, id: TaskId) -> Option<&Fresh> {
        self.start_open(id).filter(|task| task.machine.is_none())?.new_worktree()
    }

    /// Task `id` cannot start now: the new worktree chosen for it cannot be made.
    pub(super) fn worktree_stuck(&self, id: TaskId) -> bool {
        self.chosen(id).is_some_and(|fresh| self.worktree_of(fresh).is_none())
    }

    /// Why `fresh`'s worktree cannot be made now.
    pub(super) fn stuck_why(&self, fresh: &Fresh) -> String {
        match fresh.branch.as_ref().filter(|branch| self.checked_out(&fresh.repo, branch)) {
            Some(branch) => format!("{branch} has a checkout now"),
            None => NO_WORKTREE.into(),
        }
    }

    /// The user's start of task `id` with a new worktree chosen: git makes it first, in the
    /// workspace the task has, and its agent starts there (`worktree_made`). Git failing leaves the
    /// choice, for the next Start. One that cannot be made starts nothing, and says so: never in the
    /// checkout instead. True: nothing to start now.
    pub(super) fn chosen_worktree(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let Some(fresh) = self.chosen(id).cloned() else { return false };
        if self.agent_start(&Subject::Task(id)).is_none() {
            return false;
        }
        let Some(new) = self.worktree_of(&fresh) else {
            effects.push(Effect::Notice { text: format!("Not started: {}", self.stuck_why(&fresh)) });
            return true;
        };
        // Its time goes with the start; its choice stays until the worktree is made.
        self.later_drop(id, effects);
        if let Some(task) = self.tasks.get_mut(id) {
            task.fresh = Some(fresh);
        }
        self.make_worktree_for(id, new, effects);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin, Owner};
    use crate::repos::{Repo, RepoDirs};
    use crate::row_menu::MenuOf;
    use crate::tasks::State;

    /// `app` and `web` listed, worktrees allowed, and task 1 filed for later in `app`, its
    /// conversation open.
    fn filed() -> (Model, TaskId) {
        let mut m = Model::default();
        m.later.read = true;
        m.update(Action::Tick { now: 1_000 }.sent_by(Origin::System));
        let repo = |name: &str| Repo { name: name.into(), path: format!("/r/{name}"), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo("app"), repo("web")] }.sent_by(Origin::System));
        let dirs = RepoDirs { worktrees: Some("/w".into()), ..Default::default() };
        m.update(Action::SetRepoDirs { dirs }.sent_by(Origin::System));
        let id = m.tasks.add("tidy the helpers".into(), 3, State::Captured);
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        (task.repo, task.line) = (Some("/r/app".into()), Some("tidy >app the helpers @claude".into()));
        task.agent = Some("claude".into());
        m.update(Action::TaskTalk { id });
        (m, id)
    }

    fn labels(m: &Model, id: TaskId) -> Vec<String> {
        m.start_picks(id).into_iter().map(|(_, label)| label).collect()
    }

    /// The user's pick of the row `name` in `pick`'s menu.
    fn pick(m: &mut Model, id: TaskId, pick: StartPick, name: &str) -> Vec<Effect> {
        let at = m.start_rows(id, pick).iter().position(|row| row.name == name).expect("listed");
        m.update(Action::RowMenu { row: MenuOf::Start(id, pick), dots: None, keys: false });
        m.update(Action::RowMenuChoose { index: Some(at) })
    }

    fn started(effects: &[Effect]) -> Option<(crate::runner::RunnerId, Option<String>)> {
        effects.iter().find_map(|e| match e {
            Effect::StartAgent { start, cwd, .. } => Some((start.runner(), cwd.clone())),
            _ => None,
        })
    }

    #[test]
    fn a_deferred_task_starts_with_the_agent_and_repository_picked() {
        let (mut m, id) = filed();
        assert_eq!(labels(&m, id), ["claude", "app", "this checkout"]);
        let shown = |m: &Model| m.chat(&Subject::Task(id)).and_then(|c| c.transcript.items().next()).map(|i| i.rev);
        let before = shown(&m);
        pick(&mut m, id, StartPick::Agent, "codex");
        pick(&mut m, id, StartPick::Repo, "web");
        assert!(before.is_some() && shown(&m) > before, "the page draws its message again");
        assert_eq!(labels(&m, id), ["codex", "web", "this checkout"]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.line.as_deref()), Some("tidy the helpers"), "no stale tag");
        let effects = m.update(Action::TalkStart);
        assert_eq!(started(&effects), Some((crate::runner::RunnerId::Codex, Some("/r/web".into()))));
        assert_eq!(m.start_picks(id), [], "nothing to change once it starts");
    }

    #[test]
    fn no_repository_offers_no_worktree() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        pick(&mut m, id, StartPick::Repo, "no repository");
        assert_eq!(labels(&m, id), ["claude", "no repository"]);
        assert_eq!(started(&m.update(Action::TalkStart)).map(|(_, cwd)| cwd), Some(None));
    }

    /// Its worktree is of the repository picked after it, made before its agent; failing, the
    /// choice stays for the next Start.
    #[test]
    fn a_new_worktree_picked_is_made_before_its_agent_starts() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        pick(&mut m, id, StartPick::Repo, "web");
        assert_eq!(labels(&m, id), ["claude", "web", "new worktree"]);
        let spaces = m.spaces.len();
        let asked = |effects: &[Effect]| {
            effects.iter().find_map(|e| match e {
                Effect::AddWorktree { repo, path, .. } => Some((repo.clone(), path.clone())),
                _ => None,
            })
        };
        let effects = m.update(Action::TalkStart);
        let (repo, path) = asked(&effects).expect("a worktree asked");
        assert_eq!((repo.as_str(), started(&effects), m.spaces.len()), ("/r/web", None, spaces));
        assert_eq!(m.start_picks(id), [], "git is at it");
        let repos = m.repos.clone();
        let failed = Action::WorktreeFailed { asked: path, fresh: true, taken: false, repos };
        m.update(failed.sent_by(Origin::System));
        assert_eq!(labels(&m, id), ["claude", "web", "new worktree"]);
        let (_, path) = asked(&m.update(Action::TalkStart)).expect("asked again");
        let mut effects = Vec::new();
        m.making.clear();
        m.worktree_made(id, path.clone(), &mut effects);
        assert_eq!(started(&effects).map(|(_, cwd)| cwd), Some(Some(path)));
        assert_eq!(m.tasks.get(id).and_then(|t| t.fresh.clone()), None);
    }

    /// One armed for a time: still armed after the user's pick, and started so at its time; the
    /// user's Start before it makes the worktree its time had.
    #[test]
    fn a_pick_keeps_a_timed_start_armed() {
        let timed = || {
            let (mut m, id) = filed();
            let mut effects = Vec::new();
            m.by_user = true;
            m.later_file(id, crate::later::Later::start_at(5_000, None), &mut effects);
            pick(&mut m, id, StartPick::Agent, "codex");
            let effects = pick(&mut m, id, StartPick::Worktree, "new worktree");
            assert!(effects.iter().any(|e| matches!(e, Effect::SaveLaterArms { .. })), "{effects:?}");
            assert_eq!(m.later_armed(m.tasks.get(id).unwrap()), Ok(()));
            (m, id)
        };
        let made = |effects: &[Effect]| effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. }));
        let (mut m, _) = timed();
        assert!(made(&m.update(Action::Tick { now: 5_000 }.sent_by(Origin::System))));
        let (mut m, id) = timed();
        assert!(made(&m.update(Action::TalkStart)));
        assert_eq!(m.tasks.get(id).and_then(|t| t.later.clone()), None);
    }

    /// Not armed (a task file alone): the user's pick is no consent to its time.
    #[test]
    fn a_pick_arms_nothing_that_was_not() {
        let (mut m, id) = filed();
        m.tasks.list.iter_mut().find(|t| t.id == id).unwrap().later = Some(crate::later::Later::start_at(5_000, None));
        pick(&mut m, id, StartPick::Agent, "codex");
        assert!(m.later_armed(m.tasks.get(id).unwrap()).is_err());
    }

    /// An arm of what the task was before is dropped by a pick: picked back, it is still no consent.
    #[test]
    fn a_pick_back_to_what_was_armed_arms_nothing() {
        let (mut m, id) = filed();
        let of = |m: &mut Model, agent: &str| {
            let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
            (task.agent, task.later) = (Some(agent.into()), Some(crate::later::Later::start_at(5_000, None)));
            task.line = None;
            task.clone()
        };
        let armed = of(&mut m, "claude");
        m.later_arm(&armed);
        of(&mut m, "codex");
        pick(&mut m, id, StartPick::Agent, "claude");
        assert!(m.later_armed(m.tasks.get(id).unwrap()).is_err());
    }

    fn worktree_asked(effects: &[Effect]) -> Option<String> {
        effects.iter().find_map(|e| match e {
            Effect::AddWorktree { path, .. } => Some(path.clone()),
            _ => None,
        })
    }

    /// Its time spent, git failing: the next Start makes the worktree, never in the checkout.
    #[test]
    fn a_timed_start_whose_worktree_failed_keeps_the_choice() {
        let (mut m, id) = filed();
        m.by_user = true;
        m.later_file(id, crate::later::Later::start_at(5_000, None), &mut Vec::new());
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        let asked = worktree_asked(&m.update(Action::Tick { now: 5_000 }.sent_by(Origin::System))).expect("asked");
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        assert_eq!(labels(&m, id), ["claude", "app", "new worktree"]);
        let effects = m.update(Action::TalkStart);
        assert!(worktree_asked(&effects).is_some() && started(&effects).is_none(), "{effects:?}");
    }

    /// Its repository unlisted since: said, and nothing starts until the user picks the checkout.
    #[test]
    fn a_worktree_that_cannot_be_made_never_starts_in_the_checkout() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        let repos = m.repos.iter().filter(|repo| repo.name != "app").cloned().collect();
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        let effects = m.update(Action::TalkStart);
        assert!(effects.contains(&Effect::Notice { text: format!("Not started: {NO_WORKTREE}") }), "{effects:?}");
        assert_eq!((worktree_asked(&effects), started(&effects)), (None, None));
        assert_eq!(labels(&m, id), ["claude", "/r/app", "new worktree"]);
        pick(&mut m, id, StartPick::Worktree, "this checkout");
        assert!(started(&m.update(Action::TalkStart)).is_some());
    }

    /// Words written before Start wait for the worktree, and go to the agent; git failing, back in the composer.
    #[test]
    fn words_sent_with_a_start_wait_for_its_worktree() {
        let sent = || {
            let (mut m, id) = filed();
            pick(&mut m, id, StartPick::Worktree, "new worktree");
            m.update(Action::TalkKeys { on: true });
            m.chat_mut(&Subject::Task(id)).unwrap().draft.apply(crate::edit::Edit::Paste("and the docs".into()));
            let asked = worktree_asked(&m.update(Action::TalkSend)).expect("asked");
            let queued = m.chat(&Subject::Task(id)).and_then(|chat| chat.queued.clone());
            assert_eq!(queued.as_deref(), Some("and the docs"));
            (m, id, asked)
        };
        let (mut m, id, asked) = sent();
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        let chat = m.chat(&Subject::Task(id)).unwrap();
        assert_eq!((chat.queued.clone(), chat.draft.text()), (None, "and the docs"));
    }

    /// Many conversations opened while git is at it: the one waiting for its worktree keeps its words.
    #[test]
    fn a_conversation_waiting_for_its_worktree_gives_way_to_none() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        m.update(Action::TalkKeys { on: true });
        m.chat_mut(&Subject::Task(id)).unwrap().draft.apply(crate::edit::Edit::Paste("and the docs".into()));
        assert!(worktree_asked(&m.update(Action::TalkSend)).is_some());
        for n in 0..40 {
            let other = m.tasks.add(format!("task {n}"), 3, State::Captured);
            m.keep_chat(&Subject::Task(other));
        }
        let queued = m.chat(&Subject::Task(id)).and_then(|chat| chat.queued.clone());
        assert_eq!(queued.as_deref(), Some("and the docs"));
    }

    /// The level picked for the agent before is not the next one's.
    #[test]
    fn another_agent_starts_at_its_own_effort() {
        let (mut m, id) = filed();
        m.tasks.set_effort(id, Some("high".into()));
        pick(&mut m, id, StartPick::Agent, "codex");
        assert_eq!(m.tasks.get(id).and_then(|t| t.effort.clone()), None);
    }

    /// On a worker: only the agents it runs, and Start makes no worktree here.
    #[test]
    fn a_workers_task_offers_its_agents_and_makes_no_worktree() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        m.workers.push(super::super::workers::tests::atlas());
        m.tasks.set_machine(id, Some(crate::workers::WorkerId(9)));
        let names: Vec<String> = m.start_rows(id, StartPick::Agent).into_iter().map(|row| row.name).collect();
        assert!(names.contains(&"claude".into()) && !names.contains(&"codex".into()), "{names:?}");
        assert_eq!(worktree_asked(&m.update(Action::TalkStart)), None);
    }

    /// `>winapp`, only a worker's: another repository picked, neither its tag nor its alias stays.
    #[test]
    fn a_repository_picked_replaces_a_workers_alias() {
        let (mut m, id) = filed();
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        (task.repo, task.alias, task.line) = (None, Some("winapp".into()), Some("tidy the helpers >winapp".into()));
        pick(&mut m, id, StartPick::Repo, "web");
        let task = m.tasks.get(id).unwrap();
        assert_eq!((task.line.as_deref(), task.alias.as_deref()), (Some("tidy the helpers"), None));
    }

    /// A timed task snoozed keeps its new worktree; Undo gives its time the choice as it is by then.
    #[test]
    fn a_snooze_and_its_undo_keep_the_worktree_chosen() {
        let snoozed = || {
            let (mut m, id) = filed();
            m.by_user = true;
            m.later_file(id, crate::later::Later::start_at(5_000, None), &mut Vec::new());
            pick(&mut m, id, StartPick::Worktree, "new worktree");
            m.update(Action::TaskSnooze { id, until: 9_000 });
            assert_eq!(labels(&m, id), ["claude", "app", "new worktree"]);
            (m, id)
        };
        let timed = |m: &Model, id| m.tasks.get(id).and_then(|t| t.later.as_ref()?.worktree.clone()).is_some();
        let (mut m, id) = snoozed();
        m.update(Action::TaskUndo);
        assert!(timed(&m, id) && m.later_armed(m.tasks.get(id).unwrap()).is_ok(), "as it was armed");
        let (mut m, id) = snoozed();
        pick(&mut m, id, StartPick::Worktree, "this checkout");
        m.update(Action::TaskUndo);
        assert!(!timed(&m, id));
        assert_eq!(labels(&m, id), ["claude", "app", "this checkout"]);
    }

    /// Its worktree cannot be made: a device's message is refused, never taken and left unsent.
    #[test]
    fn a_device_is_told_a_worktree_cannot_be_made() {
        use crate::model::remote::{Grants, Refused};
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        let grants = Grants { control: true, ..Default::default() };
        assert_eq!(m.remote_message_check(id, "go", grants), Ok(()));
        m.update(Action::SetRepoDirs { dirs: RepoDirs::default() }.sent_by(Origin::System));
        assert_eq!(m.remote_message_check(id, "go", grants), Err(Refused::NoWorktree));
    }

    /// Its worker refused it: *Run here* makes the worktree chosen, and git failing leaves the chips.
    #[test]
    fn run_here_makes_the_worktree_chosen() {
        let (mut m, id) = filed();
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        m.workers.push(super::super::workers::tests::atlas());
        m.tasks.set_machine(id, Some(crate::workers::WorkerId(9)));
        m.tasks.started(id, Some(1_000));
        let effects = m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        assert_eq!(started(&effects), None);
        let asked = worktree_asked(&effects).expect("asked");
        let repos = m.repos.clone();
        m.update(Action::WorktreeFailed { asked, fresh: true, taken: false, repos }.sent_by(Origin::System));
        assert_eq!(labels(&m, id), ["claude", "app", "new worktree"]);
    }

    /// Its conversation opened before its time: its start makes no second space.
    #[test]
    fn a_timed_worktree_uses_the_space_the_task_has() {
        let (mut m, id) = filed();
        m.by_user = true;
        m.later_file(id, crate::later::Later::start_at(5_000, None), &mut Vec::new());
        pick(&mut m, id, StartPick::Worktree, "new worktree");
        let spaces = m.spaces.len();
        assert!(worktree_asked(&m.update(Action::Tick { now: 5_000 }.sent_by(Origin::System))).is_some());
        assert_eq!(m.spaces.len(), spaces);
    }

    /// Its own workspace's default was its checkout: new terminals there open in the one picked.
    #[test]
    fn a_repository_picked_is_its_workspaces_default() {
        let (mut m, id) = filed();
        let Owner::Workbook { id: book } = m.stray_workspace(None) else { panic!("a workspace") };
        m.workbooks.set_worktree(book, Some("/r/app".into()));
        m.workbooks.bind(book, Some(id));
        let default = |m: &Model| m.workbooks.get(book).and_then(|book| book.worktree.clone());
        pick(&mut m, id, StartPick::Repo, "web");
        assert_eq!(default(&m).as_deref(), Some("/r/web"));
        pick(&mut m, id, StartPick::Repo, "no repository");
        assert_eq!(default(&m), None);
    }

    /// A saved agent whose name holds an `@`: its whole tag goes.
    #[test]
    fn another_agent_picked_drops_a_tag_with_an_at_in_its_name() {
        let (mut m, id) = filed();
        let task = m.tasks.list.iter_mut().find(|t| t.id == id).unwrap();
        (task.agent, task.line) = (Some("ana@high".into()), Some("tidy the helpers @ana@high".into()));
        pick(&mut m, id, StartPick::Agent, "codex");
        assert_eq!(m.tasks.get(id).and_then(|t| t.line.as_deref()), Some("tidy the helpers"));
    }

    /// A row past 256 is still its own.
    #[test]
    fn a_long_list_of_repositories_is_reached_to_its_end() {
        let (mut m, id) = filed();
        let repo = |n: usize| Repo { name: format!("r{n}"), path: format!("/r/r{n}"), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: (0..300).map(repo).collect() }.sent_by(Origin::System));
        pick(&mut m, id, StartPick::Repo, "r299");
        assert_eq!(m.tasks.get(id).and_then(|t| t.repo.as_deref()), Some("/r/r299"));
    }

    /// Set repository… in its row's menu and its conversation's ⋯: the chip's choice, a client's no more than there.
    /// None once it starts.
    #[test]
    fn a_tasks_menu_sets_the_repository_it_starts_in() {
        use crate::list::ListRow;
        use crate::row_menu::Item;
        let choose = |m: &mut Model, of: &MenuOf, item: &dyn Fn(&Model, Item) -> bool| {
            let at = m.menu_items(of).into_iter().position(|one| item(m, one)).expect("offered");
            m.update(Action::RowMenuChoose { index: Some(at) });
        };
        for head in [false, true] {
            let (mut m, id) = filed();
            m.update(Action::ToggleSection { section: crate::Section::Tasks });
            let (of, then) = match head {
                true => (MenuOf::Task(id), MenuOf::HeadRepo(id)),
                false => (MenuOf::Row(ListRow::Task(id)), MenuOf::TaskRepo(id)),
            };
            let open = |row: &MenuOf| Action::RowMenu { row: row.clone(), dots: None, keys: false };
            assert!(m.refusal(&open(&then), Origin::Socket).is_some());
            m.update(open(&of));
            choose(&mut m, &of, &|_, item| item == Item::SetRepo);
            assert_eq!(m.row_menu().map(|(menu, _)| menu.row.clone()), Some(then.clone()));
            choose(&mut m, &then, &|m, item| m.menu_label(item) == "web");
            assert!(m.row_menu().is_none());
            assert_eq!(m.tasks.get(id).and_then(|t| t.repo.as_deref()), Some("/r/web"));
            m.update(Action::TalkStart);
            assert!(!m.menu_items(&of).contains(&Item::SetRepo), "started");
        }
    }

    #[test]
    fn only_the_user_opens_or_takes_from_the_menu() {
        let (mut m, id) = filed();
        let open = Action::RowMenu { row: MenuOf::Start(id, StartPick::Agent), dots: None, keys: true };
        assert!(m.refusal(&open, Origin::Socket).is_some());
        m.update(open);
        assert!(m.refusal(&Action::RowMenuChoose { index: Some(1) }, Origin::Socket).is_some());
    }

    /// The list changed under the open menu: it closes, so a row's place never takes another.
    #[test]
    fn a_menu_whose_rows_changed_closes() {
        let (mut m, id) = filed();
        m.update(Action::RowMenu { row: MenuOf::Start(id, StartPick::Repo), dots: None, keys: true });
        assert!(m.row_menu().is_some());
        let mut repos = m.repos.clone();
        repos.remove(1);
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        assert!(m.row_menu().is_none());
    }
}
