//! A task not started (in line for room, at a time, or filed) started on a paired machine:
//! *Start on atlas* in its menu. The user's alone; it takes no place of this Mac's (`room`).

use super::workers::not_found;
use super::{Effect, Model, Subject};
use crate::features::Feature;
use crate::tasks::{State, Task, TaskId};
use crate::workers::{HOME_ALIAS, Worker, WorkerId};

impl Model {
    /// The machines task `id`'s menu offers to start it on: every one paired, one that cannot saying why.
    pub(crate) fn starters(&self, id: TaskId) -> Vec<&Worker> {
        let open = self.features.on(Feature::Workers) && self.start_open(id).is_some();
        self.workers.iter().filter(|_| open).collect()
    }

    /// The folder task `id` starts in on `worker`, by its alias there, or why it cannot start there now.
    /// Nothing of the task is left behind unsaid: what a worker's `Start` does not carry refuses.
    pub(crate) fn starts_on(&self, id: TaskId, worker: WorkerId) -> Result<String, String> {
        const GONE: &str = "only a task not started yet starts there";
        let w = self.starters(id).into_iter().find(|w| w.id == worker).ok_or(GONE)?;
        let task = self.tasks.get(id).ok_or(GONE)?;
        if task.routine_draft || task.agent_draft.is_some() {
            return Err("it writes a file of this Mac's".into());
        }
        if Self::bug_saved(task) {
            return Err("a bug report starts in a worktree of this Mac's".into());
        }
        if task.member_of.is_some() || task.board.is_some() {
            return Err("it is in a call".into());
        }
        // Its brief may name a meeting and a transcript of this Mac's.
        if task.note.is_some() {
            return Err("what its note was filed with stays on this Mac".into());
        }
        if let Some(mode) = task.permission {
            return Err(format!("{} has its own permission mode, not {}", w.name, mode.label()));
        }
        // One picked by name may be on this Mac alone.
        if let Some(branch) = task.new_worktree().and_then(|fresh| fresh.branch.as_ref()) {
            return Err(format!("it starts on this Mac's branch {branch}"));
        }
        let alias = self.folder_there(w, task)?;
        let agent = task.agent.as_deref().or(task.persona.as_deref());
        self.worker_takes(w, alias.as_deref(), agent)?;
        self.agent_would(&Subject::Task(id)).ok_or("its agent cannot start")?;
        Ok(alias.unwrap_or_else(|| HOME_ALIAS.into()))
    }

    /// The alias on `w` of the folder `task` works in: the folder it took, a `>name` only a machine has, or its
    /// repository. None: it names no folder.
    fn folder_there(&self, w: &Worker, task: &Task) -> Result<Option<String>, String> {
        let named = task.alias.as_deref().filter(|alias| *alias != HOME_ALIAS && task.folder.is_none());
        if let Some(alias) = named {
            return Ok(Some(self.alias_there(w, alias).to_string()));
        }
        let Some(path) = task.dir() else {
            let missing = not_found(&task.title).map(|name| format!("{} has no {name}", w.name));
            return missing.map_or(Ok(None), Err);
        };
        // By its path: two repositories may share a name. A worktree's own alias first, as `alias_there`.
        let there = self.repos.iter().find_map(|repo| {
            let tree = repo.worktrees.iter().find(|tree| tree.path == *path);
            let own = tree.filter(|tree| w.shares(&tree.name)).map(|tree| tree.name.clone());
            (repo.path == *path || tree.is_some()).then(|| own.unwrap_or_else(|| repo.name.clone()))
        });
        there.map(Some).ok_or_else(|| "it works in a folder of this Mac's".into())
    }

    /// The user's *Start on* `worker`: it leaves Later and starts there, the tab on show left alone.
    /// One that cannot start stays as it was, and says why.
    pub(crate) fn start_on(&mut self, id: TaskId, worker: WorkerId, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        let text = match self.starts_on(id, worker) {
            Err(why) => format!("Not started: {why}"),
            Ok(alias) => {
                self.tasks.set_machine(id, Some(worker));
                self.tasks.set_alias(id, Some(alias));
                // Its time goes, the new worktree chosen stays: Run here, refused there, makes it.
                if let Some(task) = self.tasks.get_mut(id) {
                    task.fresh = task.new_worktree().cloned();
                }
                self.end_snooze(&Subject::Task(id));
                // At its own limit it waits there; one on hold is filed again, to wait at all.
                if self.over_limit(id) && self.tasks.get(id).is_some_and(|task| task.state == State::Parked) {
                    self.tasks.set_state(id, State::Captured);
                }
                if self.hold_for_room(id, false, None, effects) {
                    return;
                }
                self.start_now(id, effects);
                let name = self.workers.iter().find(|w| w.id == worker).map(|w| w.name.as_str());
                format!("Starting on {}", name.unwrap_or_default())
            }
        };
        effects.push(Effect::Notice { text });
    }
}

#[cfg(test)]
mod tests {
    use crate::agents::Permission;
    use crate::later::{Fresh, Later};
    use crate::list::ListRow;
    use crate::model::room::tests::{began, enter, limited};
    use crate::model::workers::tests::atlas;
    use crate::model::{Action, Effect, Model, Origin, Section};
    use crate::repos::{Repo, Worktree};
    use crate::row_menu::{Item, MenuOf};
    use crate::tasks::{Task, TaskId};
    use crate::workers::{HOME_ALIAS, Link, WorkerId};

    const ATLAS: WorkerId = WorkerId(9);

    /// `atlas` paired, sharing `app`, not `web`; one task at work, the most at once.
    fn full() -> Model {
        let mut m = limited(1, 1);
        let tree = Worktree { name: "app-2".into(), path: "/r/app-2".into(), branch: None, locked: false };
        let repo =
            |name: &str, worktrees| Repo { name: name.into(), path: format!("/r/{name}"), branch: None, worktrees };
        let repos = vec![repo("app", vec![tree]), repo("web", vec![])];
        m.update(Action::SetRepos { repos }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: atlas() }.sent_by(Origin::User));
        enter(&mut m, "one >app");
        m.open_section(Section::Tasks, &mut Vec::new());
        m
    }

    fn task(m: &mut Model, id: TaskId) -> &mut Task {
        m.tasks.get_mut(id).unwrap()
    }

    /// The user opens task `id`'s menu: where *Start on atlas* is in it.
    fn menu(m: &mut Model, id: TaskId) -> Option<usize> {
        m.update(Action::RowMenuClose.sent_by(Origin::User));
        let row = MenuOf::Row(ListRow::Task(id));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        m.row_menu().unwrap().1.iter().position(|item| *item == Item::StartOn(ATLAS))
    }

    /// The user's *Start on atlas* for task `id`: whether it started.
    fn sends(m: &mut Model, id: TaskId) -> bool {
        let at = menu(m, id).expect("offered");
        assert_eq!(m.row_menu_why(at), None);
        let effects = m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::User));
        began(m, &effects) == [id]
    }

    #[test]
    fn a_task_in_line_starts_on_a_machine_by_the_user_alone() {
        let mut m = full();
        let (id, _) = enter(&mut m, "two >app");
        assert_eq!(m.room_line(None), [id]);
        let tab = m.active;
        let at = menu(&mut m, id).expect("offered");
        assert_eq!(m.menu_label(m.row_menu().unwrap().1[at]), "Start on atlas");
        let effects = m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::Socket));
        assert!(began(&mut m, &effects).is_empty() && m.room_line(None) == [id]);
        assert!(sends(&mut m, id));
        let sent = task(&mut m, id).clone();
        assert_eq!((sent.machine, sent.alias.as_deref()), (Some(ATLAS), Some("app")));
        assert!(sent.later.is_none() && m.later.arms.is_empty() && m.room_line(None).is_empty());
        assert_eq!((m.running_here(), m.active), (1, tab), "no place of this Mac's, nor its tab");
        assert_eq!(menu(&mut m, id), None, "started");
    }

    #[test]
    fn a_task_its_machine_cannot_take_says_why_and_stays_as_it_was() {
        let mut m = full();
        let (id, _) = enter(&mut m, "two >app");
        let was = task(&mut m, id).clone();
        let down = |m: &mut Model| m.workers[0].link = Link::Lost { since: 0 };
        let cases: [(fn(&mut Task), &str); 9] = [
            (|t| t.repo = Some("/r/web".into()), "atlas has no web"),
            (|t| t.repo = None, "atlas needs a repository"),
            (|t| (t.repo, t.title) = (None, "fix >ghost".into()), "atlas has no >ghost"),
            // Only another machine has it, the workspace's repository beside it.
            (|t| t.alias = Some("api".into()), "atlas has no api"),
            (|t| t.folder = Some("/tmp/x".into()), "it works in a folder of this Mac's"),
            (|t| t.permission = Some(Permission::Plan), "atlas has its own permission mode, not plan"),
            (|t| t.note = Some(format!("{}-k3f9a2c41b7d", t.id)), "what its note was filed with stays on this Mac"),
            (|t| t.agent = Some("gone-agent".into()), "its agent cannot start"),
            (
                |t| {
                    let branch = Some("fix/x".into());
                    t.later = Some(Later::room(Some(Fresh { repo: "/r/app".into(), seed: 1, branch })));
                },
                "it starts on this Mac's branch fix/x",
            ),
        ];
        for (n, (change, why)) in cases.into_iter().enumerate() {
            // Full access: a name not found is still said, never run in its home.
            m.workers[0].set_full(n == 2);
            *task(&mut m, id) = was.clone();
            change(task(&mut m, id));
            let (before, arms) = (task(&mut m, id).clone(), m.later.arms.clone());
            let at = menu(&mut m, id).expect("offered");
            assert_eq!(m.row_menu_why(at).as_deref(), Some(why));
            let effects = m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::User));
            assert!(effects.contains(&Effect::Notice { text: format!("Not started: {why}") }), "{effects:?}");
            assert_eq!((m.tasks.get(id), &m.later.arms), (Some(&before), &arms), "{why}");
        }
        *task(&mut m, id) = was;
        down(&mut m);
        let at = menu(&mut m, id).expect("offered");
        let state = m.workers[0].state(m.now).word();
        assert_eq!(m.row_menu_why(at), Some(format!("atlas is {state}")));
        m.workers.clear();
        assert_eq!(menu(&mut m, id), None);
    }

    /// Its captures and images go along.
    #[test]
    fn a_task_with_captures_starts_on_a_machine() {
        let mut m = full();
        let (id, _) = enter(&mut m, "two >app");
        task(&mut m, id).materials = vec![format!("{id}-k3f9a2c41b7d/1.json")];
        assert!(sends(&mut m, id));
    }

    /// The folder it asks for there; one filed for another machine goes too; a snooze ends.
    #[test]
    fn it_starts_there_in_its_own_folder_and_leaves_later() {
        let cases: [(fn(&mut Model, TaskId), &str); 4] = [
            (|m, id| task(m, id).repo = Some("/r/app-2".into()), "app"),
            (
                |m, id| {
                    task(m, id).repo = Some("/r/app-2".into());
                    m.workers[0].aliases.push("app-2".into());
                },
                "app-2",
            ),
            (
                |m, id| {
                    task(m, id).repo = None;
                    m.workers[0].set_full(true);
                },
                HOME_ALIAS,
            ),
            (
                |m, id| {
                    m.workers.push(crate::workers::Worker { id: WorkerId(8), name: "studio".into(), ..atlas() });
                    m.tasks.set_machine(id, Some(WorkerId(8)));
                    m.tasks.set_alias(id, Some("app".into()));
                    task(m, id).later = Some(Later::back_at(m.now + 60_000));
                },
                "app",
            ),
        ];
        for (change, alias) in cases {
            let mut m = full();
            let (id, _) = enter(&mut m, "two >app");
            change(&mut m, id);
            assert!(sends(&mut m, id), "{alias}");
            let sent = task(&mut m, id);
            assert_eq!((sent.machine, sent.alias.as_deref()), (Some(ATLAS), Some(alias)));
            assert!(sent.later.is_none() && sent.group().is_some(), "{:?}", sent.later);
        }
    }

    /// Refused there, Run here still makes the worktree its line chose.
    #[test]
    fn the_new_worktree_chosen_is_kept_for_run_here() {
        let mut m = full();
        let (id, _) = enter(&mut m, "two >app");
        let fresh = Fresh { repo: "/r/app".into(), seed: 1, branch: None };
        task(&mut m, id).later = Some(Later::room(Some(fresh.clone())));
        assert!(sends(&mut m, id));
        assert_eq!(task(&mut m, id).fresh, Some(fresh));
    }
}
