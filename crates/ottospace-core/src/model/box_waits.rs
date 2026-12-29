//! The new-task box while this Mac runs as many tasks as it may (`room`): it says the task will wait, and
//! offers a paired machine that can take it now (⌃↵). It only offers: the user alone sends it there.

use super::box_read::BoxRead;
use super::workers::not_found;
use super::worktrees::paths;
use super::{Action, Model, State, Subject};
use crate::later::Clock;
use crate::workers::{Worker, WorkerId};

/// Said at ⌃↵ with no machine to offer: nothing starts, nor waits in line unasked.
const NONE_FREE: &str = "no machine can take it now: ↵ puts it in line here";

/// What ↵ does with the box's line while there is no room for it here.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Waits {
    /// `5 running here · this would be 2nd in line`.
    pub line: String,
    /// The machine that would start it now, by its name.
    pub on: Option<String>,
}

/// The machine offered, and the folder there: none, its home (all of the machine given).
struct Spare<'a> {
    worker: &'a Worker,
    repo: Option<String>,
}

impl BoxRead<'_> {
    /// None: ↵ starts it here at once, or starts nothing now.
    pub fn waits(&self) -> Option<Waits> {
        let starts = self.compose_plan()?.starts && self.compose_picked.when == Clock::Now && !self.box_sends();
        let line = self.room_line();
        // As `over_limit`, before the task is filed.
        if !starts || !self.later.read || self.room().is_none_or(|room| room > line.len()) {
            return None;
        }
        let priority = self.draft.as_ref()?.priority.unwrap_or(crate::tasks::default_priority());
        let before = line.iter().filter_map(|id| self.tasks.get(*id)).filter(|task| task.priority <= priority);
        let place = Model::nth_in_line(before.count() + 1);
        let line = format!("{} running here · this would be {place}", self.running_here());
        Some(Waits { line, on: self.spare().map(|spare| spare.worker.name.clone()) })
    }

    /// The machine to offer: online, with the box's own repository, the fewest tasks at work on it. None when
    /// the task would leave something of this Mac's behind (`starts_on`'s rules, before it is filed).
    fn spare(&self) -> Option<Spare<'_>> {
        let draft = self.draft.as_ref().filter(|_| self.box_machines())?;
        let theirs = self.compose_theirs || self.compose_picked.theirs;
        let holds = self.capture.is_some() || !self.compose_images.is_empty() || self.compose_brief.is_some();
        let names = !draft.refs.is_empty() || !draft.paths.is_empty() || not_found(&draft.title).is_some();
        let here = self.compose_picked.permission.is_some() || self.box_branch().is_some() || self.box_calls(draft);
        if theirs || holds || names || here || self.compose_taken().is_some() {
            return None;
        }
        let repo = match &draft.repo {
            Some(repo) => Some(self.repo_of(repo).filter(|_| self.repo_listed(repo)).unwrap_or(repo).to_string()),
            None => match self.box_shared_place() {
                (_, Some(_)) => return None,
                (Some(at), None) => {
                    let of = self.repos.iter().find(|repo| paths(repo).any(|path| path == at))?;
                    Some(of.name.clone())
                }
                // Its project's notes folder is on this Mac.
                (None, None) if draft.project.as_deref().is_some_and(|name| self.project_home(name).is_some()) => {
                    return None;
                }
                (None, None) => None,
            },
        };
        let agent = draft.agent.as_deref();
        let can = self.workers.iter().filter(|w| self.worker_takes(w, repo.as_deref(), agent).is_ok());
        let worker = can.min_by_key(|w| self.at_work_on(w.id))?;
        Some(Spare { worker, repo })
    }
}

impl Model {
    /// How many tasks run or start on `worker`.
    fn at_work_on(&self, worker: WorkerId) -> usize {
        let starts = |id| self.starting.iter().any(|(of, _)| *of == Subject::Task(id));
        self.worker_tasks(worker).into_iter().filter(|t| t.shown() == State::Running || starts(t.id)).count()
    }

    /// ⌃↵ is ↵, but while the task would wait in line here.
    pub(super) fn there_or_enter(&self) -> Action {
        let waits = self.enter() == super::Enter::Add && self.box_read().waits().is_some();
        if waits { Action::ComposeThere } else { Action::ComposeEnter }
    }

    /// The user's ⌃↵: the machine offered and the box's repository picked, then as its ↵. The line stays as typed.
    pub(super) fn send_there(&mut self) -> Action {
        let read = self.box_read();
        let titled = read.draft.as_ref().is_some_and(|draft| !draft.title.is_empty());
        let Some((name, repo)) = read.spare().map(|spare| (spare.worker.name.clone(), spare.repo)) else {
            return Action::ComposeThere;
        };
        let named = read.draft.as_ref().is_some_and(|draft| draft.repo.is_some());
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

    /// ⌃↵ with no machine to offer.
    pub(super) fn none_there(&mut self) {
        if self.composing() {
            self.compose_note = Some(NONE_FREE.into());
        }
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
    use crate::repos::Repo;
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
        assert_eq!(m.room_line().iter().position(|of| *of == id), Some(1));
    }

    #[test]
    fn control_enter_starts_it_on_the_machine_offered_and_takes_no_place() {
        let mut m = busy(1);
        assert_eq!(offered(&mut m, "two >app").as_deref(), Some("atlas"));
        let status = m.compose_status().unwrap();
        assert!(status.starts_with("↵ wait in line · ⌃↵ start on atlas · ⌘⇧↵ later"), "{status}");
        // The user's alone.
        let was = m.tasks.list.len();
        assert_eq!(m.refusal(&Action::ComposeThere, Origin::Socket), Some(USERS_ALONE));
        m.update(Action::ComposeThere.sent_by(Origin::Socket));
        assert_eq!((m.tasks.list.len(), m.composing()), (was, true));
        user(&mut m, Action::ComposeThere);
        let sent = newest(&m);
        assert_eq!((sent.machine, sent.alias.as_deref()), (Some(ATLAS), Some("app")));
        assert_eq!((sent.line.as_deref(), sent.title.as_str()), (Some("two >app"), "two"), "as typed");
        assert!(sent.later.is_none() && m.room_line().is_empty() && !m.composing());
        assert_eq!(m.running_here(), 1);
        // ↵ still waits.
        let (id, started) = enter(&mut m, "three >app");
        assert!(started.is_empty() && m.room_line() == [id]);
    }

    #[test]
    fn a_machine_given_whole_starts_it_in_the_workspaces_repository_not_its_home() {
        let mut m = busy(1);
        m.workers[0].full = true;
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
        assert_eq!(offered(&mut m, "three >app").as_deref(), Some("atlas"));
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
