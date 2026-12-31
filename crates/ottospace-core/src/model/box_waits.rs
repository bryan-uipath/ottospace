//! The new-task box while this Mac runs as many tasks as it may (`room`): it says the task will wait, and
//! offers a paired machine that can take it now (⌃↵). It only offers: the user alone sends it there, or starts it
//! here over the limit (⌘↵).

use super::box_read::BoxRead;
use super::workers::not_found;
use super::{Action, Enter, Model};
use crate::compose::{self, Draft};
use crate::later::Clock;
use crate::workers::Worker;

/// Said at ⌃↵ with no machine to offer: nothing starts, nor waits in line unasked.
const NONE_FREE: &str = "no machine can take it now: ↵ puts it in line here";

/// What ↵ does with the box's line while there is no room for it here.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Waits {
    /// `5 running here · this would be 2nd in line`; for a machine it names, `5 running on atlas · ..`; held by its
    /// repository's own limit, `3 running in app · ..`.
    pub line: String,
    /// The machine that would start it now, by its name.
    pub on: Option<String>,
}

impl BoxRead<'_> {
    /// None: ↵ starts it at once, or starts nothing now.
    pub fn waits(&self) -> Option<Waits> {
        let starts = self.compose_plan()?.starts && self.compose_picked.when == Clock::Now;
        let on = self.draft.as_ref().and_then(|draft| self.box_machine(draft)).map(|worker| worker.id);
        // A machine it names that is gone: refused, not this Mac.
        if !starts || (self.box_sends() && on.is_none()) {
            return None;
        }
        let priority = self.draft.as_ref()?.priority.unwrap_or(crate::tasks::default_priority());
        let line = self.would_wait(on, self.box_repo().filter(|_| on.is_none()), priority)?;
        // The machine the user named: no other in its place.
        let spare = if on.is_none() { self.spare() } else { None };
        Some(Waits { line, on: spare.map(|(worker, _)| worker.name.clone()) })
    }

    /// The machine to offer, and the box's repository (none: its home, all of the machine given): online, with that
    /// repository, the one with the most room (`machine_room`). None when something of this Mac's would stay behind.
    fn spare(&self) -> Option<(&Worker, Option<String>)> {
        let draft = self.draft.as_ref().filter(|_| self.box_machines())?;
        let theirs = self.compose_theirs || self.compose_picked.theirs;
        let holds = self.capture.is_some() || !self.compose_images.is_empty() || self.compose_brief.is_some();
        let names = !draft.refs.is_empty() || self.names_paths(draft) || not_found(&draft.title).is_some();
        // A checkout of this Mac's chosen, on its branch: not what a machine's folder is on.
        let checkout = self.compose_worktree().is_some_and(|choice| !choice.new) || self.box_branch().is_some();
        let here = checkout || self.compose_picked.permission.is_some() || self.box_calls(draft);
        if theirs || holds || names || here || self.compose_taken().is_some() {
            return None;
        }
        let repo = match (&draft.repo, self.box_shared_place()) {
            (Some(repo), _) => Some(repo.clone()),
            (None, (_, Some(_))) => return None,
            (None, (Some(at), None)) => Some(self.repo_of(&at)?.to_string()),
            // Its project's notes folder is on this Mac.
            (None, (None, None)) if draft.project.as_deref().is_some_and(|p| self.project_home(p).is_some()) => {
                return None;
            }
            (None, (None, None)) => None,
        };
        let agent = draft.agent.as_deref();
        let can = self.workers.iter().filter(|w| self.worker_takes(w, repo.as_deref(), agent).is_ok());
        // Never two agents in one checkout.
        let can = can.filter(|w| repo.as_deref().is_none_or(|repo| !self.works_in(w.id, repo)));
        Some((self.most_room(can)?, repo))
    }

    /// The repository the box's task would work in here, by its path.
    fn box_repo(&self) -> Option<&str> {
        let folder = self.compose_taken().map(|taken| taken.place.clone());
        let shared = || {
            let (repo, folder) = self.box_shared_place();
            folder.or(repo)
        };
        let notes = || self.project_home(self.draft.as_ref()?.project.as_deref()?);
        let said = folder.or_else(|| self.compose_repo());
        // A routine's or an agent's draft is written in its own folder, not the workspace's.
        let dir = if self.box_tasks() { said.or_else(shared).or_else(notes) } else { said }?;
        self.repo_holding(&dir)
    }

    /// The line names files of this Mac's: in its title as found, or not looked up yet; in its body, as typed.
    fn names_paths(&self, draft: &Draft) -> bool {
        let typed = |text: &str| !compose::path_words(text).is_empty();
        let unread = !self.compose_read() && self.compose_line().is_some_and(|line| typed(line));
        !draft.paths.is_empty() || unread || draft.body.as_deref().is_some_and(typed)
    }
}

impl Model {
    /// ⌃↵ is ↵, but while the task would wait in line here and a machine is paired.
    pub(super) fn there_or_enter(&self) -> Action {
        // ↵ answers a capture's "Discard?".
        let asked = self.capture.as_ref().is_some_and(|draft| draft.asked);
        let waits = self.box_machines() && !asked && self.enter() == Enter::Add && !self.box_sends();
        let waits = waits && self.box_read().waits().is_some();
        if waits { Action::ComposeThere } else { Action::ComposeEnter }
    }

    /// The user's ⌃↵: the machine offered and the box's repository picked, then as its ↵. The line stays as typed.
    pub(super) fn send_there(&mut self) -> Action {
        let read = self.box_read();
        let titled = read.draft.as_ref().is_some_and(|draft| !draft.title.is_empty());
        let named = read.draft.as_ref().is_some_and(|draft| draft.repo.is_some());
        let Some((name, repo)) = read.spare().map(|(worker, repo)| (worker.name.clone(), repo)) else {
            self.compose_note = Some(NONE_FREE.into());
            return Action::ComposeThere;
        };
        // Nothing to file: no machine is picked for the next line.
        if titled {
            self.compose_pick('%', Some(name));
            // The workspace's own: a machine given whole would start it in its home.
            if !named {
                self.compose_picked.repo = repo;
            }
        }
        Action::ComposeSubmit { open: true }
    }
}

#[cfg(test)]
mod tests {
    use super::NONE_FREE;
    use crate::agents::Permission;
    use crate::edit::Edit;
    use crate::later::Clock;
    use crate::model::room::tests::{began, enter, limited};
    use crate::model::workers::tests::atlas;
    use crate::model::{Action, Model, Origin};
    use crate::repos::{Repo, Worktree};
    use crate::tasks::{State, Task};
    use crate::workers::{Link, USERS_ALONE, WorkerId};

    const ATLAS: WorkerId = WorkerId(9);
    const LINE: &str = "1 running here · this would be next in line";

    fn user(m: &mut Model, action: Action) {
        let effects = m.update(action.sent_by(Origin::User));
        began(m, &effects);
    }

    /// `atlas` paired, sharing `app`, not `web`; at most `most` tasks here, `one >app` at work.
    fn busy(most: usize) -> Model {
        let mut m = limited(most, most);
        let repo =
            |name: &str| Repo { name: name.into(), path: format!("/r/{name}"), branch: None, worktrees: Vec::new() };
        m.update(Action::SetRepos { repos: vec![repo("app"), repo("web")] }.sent_by(Origin::System));
        user(&mut m, Action::WorkerPaired { worker: atlas() });
        enter(&mut m, "one >app");
        m
    }

    /// The box opened on `line`: what it says, and the machine offered.
    fn says(m: &mut Model, line: &str) -> Option<(String, Option<String>)> {
        user(m, Action::CloseCompose);
        user(m, Action::OpenCompose { text: line.into() });
        m.box_read().waits().map(|waits| (waits.line, waits.on))
    }

    fn offered(m: &mut Model, line: &str) -> Option<String> {
        says(m, line).expect("no room").1
    }

    fn newest(m: &Model) -> Task {
        m.tasks.list.iter().max_by_key(|task| task.id).unwrap().clone()
    }

    #[test]
    fn with_room_the_box_is_as_ever_and_control_enter_is_enter() {
        let mut m = busy(2);
        assert_eq!(says(&mut m, "two >app"), None);
        assert!(m.compose_status().unwrap().starts_with("↵ start"));
        user(&mut m, Action::ComposeThere);
        assert_eq!((newest(&m).machine, m.running_here()), (None, 2));
        // No limit: none.
        let mut m = busy(0);
        assert_eq!(says(&mut m, "two >app"), None);
    }

    #[test]
    fn without_room_it_says_its_place_by_priority() {
        let mut m = busy(1);
        assert_eq!(says(&mut m, "two >app").unwrap().0, LINE);
        // Said before a word is typed: nothing moves while it is.
        assert_eq!(says(&mut m, "").unwrap().0, LINE);
        user(&mut m, Action::CloseCompose);
        enter(&mut m, "two >app");
        enter(&mut m, "three >app p5");
        let place =
            |m: &mut Model, line: &str| says(m, line).unwrap().0.rsplit("would be ").next().unwrap().to_string();
        for (line, at) in [("x p1", "next in line"), ("x", "2nd in line"), ("x p5", "3rd in line")] {
            assert_eq!(place(&mut m, line), at, "{line}");
        }
        // As it then is.
        user(&mut m, Action::CloseCompose);
        let (id, _) = enter(&mut m, "x");
        assert_eq!(m.room_line(None).iter().position(|of| *of == id), Some(1));
    }

    #[test]
    fn control_enter_starts_it_on_the_machine_offered_and_takes_no_place() {
        let mut m = busy(1);
        assert_eq!(offered(&mut m, "two >app").as_deref(), Some("atlas"));
        let status = m.compose_status().unwrap();
        assert!(status.starts_with("↵ wait in line · ⌃↵ start on atlas · ⌘↵ start now · ⌘⇧↵ later"), "{status}");
        // The user's alone.
        let was = m.tasks.list.len();
        assert_eq!(m.refusal(&Action::ComposeThere, Origin::Socket), Some(USERS_ALONE));
        m.update(Action::ComposeThere.sent_by(Origin::Socket));
        assert_eq!((m.tasks.list.len(), m.composing()), (was, true));
        user(&mut m, Action::ComposeThere);
        let sent = newest(&m);
        assert_eq!((sent.machine, sent.alias.as_deref()), (Some(ATLAS), Some("app")));
        assert_eq!((sent.line.as_deref(), sent.title.as_str()), (Some("two >app"), "two"), "as typed");
        assert!(sent.later.is_none() && m.room_line(None).is_empty() && !m.composing());
        assert_eq!(m.running_here(), 1);
        // ↵ still waits.
        let (id, started) = enter(&mut m, "three >app");
        assert!(started.is_empty() && m.room_line(None) == [id]);
    }

    #[test]
    fn command_enter_starts_it_here_over_the_limit() {
        let mut m = busy(1);
        m.repo_dirs.worktrees = Some("/w".into());
        // In this checkout, in a new worktree, then past one in line already.
        for (n, new) in [(2, false), (3, true)] {
            says(&mut m, "two >app").expect("no room");
            user(&mut m, Action::ComposeWorktree { new: Some(new) });
            user(&mut m, Action::ComposeSubmit { open: true });
            let task = newest(&m);
            assert!(task.later.is_none() && task.machine.is_none() && m.room_line(None).is_empty(), "{task:?}");
            assert_eq!((m.running_here(), m.composing()), (n, false), "new worktree: {new}");
        }
        let (waits, started) = enter(&mut m, "three >app");
        assert!(started.is_empty());
        says(&mut m, "four >app").expect("no room");
        user(&mut m, Action::ComposeSubmit { open: true });
        assert_eq!((m.room_line(None), m.running_here()), (vec![waits], 4));
        // That press alone: the next ↵ waits.
        let (next, _) = enter(&mut m, "five >app");
        assert_eq!(m.room_line(None), [waits, next]);
        // A client's starts nothing.
        user(&mut m, Action::CloseCompose);
        m.update(Action::OpenCompose { text: "six >app".into() }.sent_by(Origin::Socket));
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::Socket));
        assert_eq!(m.running_here(), 4);
    }

    #[test]
    fn command_enter_starts_it_on_the_machine_named_over_its_limit() {
        let mut m = busy(0);
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        enter(&mut m, "two %atlas >app");
        says(&mut m, "three %atlas >app").expect("no room there");
        user(&mut m, Action::ComposeSubmit { open: true });
        let task = newest(&m);
        assert_eq!((task.machine, task.later.is_none()), (Some(ATLAS), true));
        assert!(m.room_line(Some(ATLAS)).is_empty());
    }

    #[test]
    fn a_machine_given_whole_starts_it_in_the_workspaces_repository_not_its_home() {
        let mut m = busy(1);
        m.workers[0].set_full(true);
        // The workspace on show is `app`'s.
        assert_eq!(m.box_shared_place().0.as_deref(), Some("/r/app"));
        assert_eq!(offered(&mut m, "two").as_deref(), Some("atlas"));
        user(&mut m, Action::ComposeThere);
        assert_eq!(newest(&m).alias.as_deref(), Some("app"));
    }

    #[test]
    fn the_machine_with_the_fewest_at_work_is_offered() {
        let mut m = busy(1);
        let birch = crate::workers::Worker { id: WorkerId(8), name: "birch".into(), ..atlas() };
        user(&mut m, Action::WorkerPaired { worker: birch });
        assert_eq!(offered(&mut m, "two >app").as_deref(), Some("atlas"));
        user(&mut m, Action::ComposeThere);
        let id = newest(&m).id;
        m.tasks.get_mut(id).unwrap().state = State::Running;
        assert_eq!(offered(&mut m, "three >app").as_deref(), Some("birch"));
        m.workers[1].link = Link::Lost { since: 0 };
        assert_eq!(offered(&mut m, "three >app"), None, "two agents in one checkout");
        let job = crate::model::sending::tests::job(crate::workers::JobState::Running, Some("ottospace/two"));
        m.tasks.get_mut(id).unwrap().job = Some(job);
        assert_eq!(offered(&mut m, "three >app").as_deref(), Some("atlas"), "it has a worktree of its own");
    }

    #[test]
    fn no_machine_is_offered_where_the_task_would_leave_something_behind() {
        let mut m = busy(1);
        // `atlas` shares one folder: never in place of the repository asked for.
        for line in ["two >web", "two >app >ghost"] {
            assert_eq!(offered(&mut m, line), None, "{line}");
        }
        let changes: [(fn(&mut Model), &str); 5] = [
            (|m| m.compose_picked.permission = Some(Permission::Plan), "Plan mode"),
            (|m| m.compose_picked.theirs = true, "a client's choice"),
            (|m| m.workers[0].link = Link::Lost { since: 0 }, "offline"),
            (|m| m.workers[0].runners.clear(), "no agent there"),
            (|m| m.compose_theirs = true, "a client's words"),
        ];
        for (change, why) in changes {
            assert!(offered(&mut m, "two >app").is_some());
            let workers = m.workers.clone();
            change(&mut m);
            assert_eq!(m.box_read().waits().unwrap().on, None, "{why}");
            m.workers = workers;
        }
        m.compose_theirs = false;
        // Not now, or on a machine already: nothing waits.
        says(&mut m, "two >app");
        m.compose_picked.when = Clock::Tonight;
        assert_eq!(m.box_read().waits(), None);
        assert_eq!(says(&mut m, "two >app %atlas"), None);
    }

    #[test]
    fn a_line_with_this_macs_files_or_checkout_is_offered_no_machine() {
        let mut m = busy(1);
        // Pasted, not looked up yet; then not there: words of the title.
        assert_eq!(offered(&mut m, "two >app /tmp/a.log "), None);
        let line = m.compose_line().cloned().unwrap();
        m.known_line = Some(line);
        assert_eq!(m.box_read().waits().unwrap().on.as_deref(), Some("atlas"));
        // Under the title it is read as text: never looked up.
        assert_eq!(offered(&mut m, "two >app\nsee ~/a.log"), None);
        assert!(offered(&mut m, "two >app\nand its tests").is_some());
        // A new worktree of it, or an existing checkout: its branch is this Mac's.
        let tree =
            Worktree { name: "app-2".into(), path: "/r/app-2".into(), branch: Some("fix".into()), locked: false };
        m.repos[0].worktrees = vec![tree];
        m.repo_dirs.worktrees = Some("/w".into());
        assert!(offered(&mut m, "two >app").is_some());
        says(&mut m, "two");
        user(&mut m, Action::ComposeWorktree { new: Some(false) });
        user(&mut m, Action::ComposePick { mark: '>', name: Some("/r/app-2".into()) });
        assert_eq!(m.compose_picked.repo.as_deref(), Some("/r/app-2"));
        assert_eq!(m.box_read().waits().unwrap().on, None);
    }

    #[test]
    fn with_no_machine_paired_control_enter_waits_in_line_as_enter() {
        let mut m = busy(1);
        m.workers.clear();
        assert_eq!(offered(&mut m, "two >app"), None);
        user(&mut m, Action::ComposeThere);
        assert_eq!(m.room_line(None), [newest(&m).id]);
    }

    #[test]
    fn with_none_to_offer_control_enter_says_so_and_starts_nothing() {
        let mut m = busy(1);
        assert_eq!(offered(&mut m, "two >web"), None);
        let was = m.tasks.list.len();
        user(&mut m, Action::ComposeThere);
        assert_eq!((m.compose_note.as_deref(), m.tasks.list.len()), (Some(NONE_FREE), was));
        // Nothing typed: nothing filed, nor a machine picked for what is typed next.
        says(&mut m, "");
        user(&mut m, Action::ComposeThere);
        assert_eq!((m.tasks.list.len(), &m.compose_picked.machine), (was, &None));
        user(&mut m, Action::FieldEdit { edit: Edit::Replace { range: None, text: "x".into() } });
        assert!(m.box_read().waits().is_some());
    }
}
