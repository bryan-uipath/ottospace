//! A task not started here (in line for room, at a time, or filed) started on a paired machine instead:
//! *Start on atlas* in its menu. The user's alone; it takes no place of this Mac's (`room`).

use super::{Effect, Model, Subject};
use crate::features::Feature;
use crate::tasks::TaskId;
use crate::workers::{Worker, WorkerId};

impl Model {
    /// The machines task `id`'s menu offers to start it on: every one paired, one that cannot saying why.
    pub fn starters(&self, id: TaskId) -> Vec<&Worker> {
        let here = self.start_open(id).is_some_and(|task| task.machine.is_none());
        self.workers.iter().filter(|_| here && self.features.on(Feature::Workers)).collect()
    }

    /// Whether task `id` can start on `worker` now, or why not.
    pub(crate) fn starts_on(&self, id: TaskId, worker: WorkerId) -> Result<(), String> {
        const GONE: &str = "only a task not started yet starts there";
        let w = self.starters(id).into_iter().find(|w| w.id == worker).ok_or(GONE)?;
        let task = self.tasks.get(id).ok_or(GONE)?;
        if task.routine_draft || task.agent_draft.is_some() {
            return Err("it writes a file of this Mac's".into());
        }
        if Self::bug_saved(task) {
            return Err("a bug report starts in a worktree of this Mac's".into());
        }
        if task.member_of.is_some() || task.board.is_some() || self.call_waits(id) {
            return Err("it is in a call".into());
        }
        // One picked by name may be on this Mac alone.
        if let Some(branch) = task.new_worktree().and_then(|fresh| fresh.branch.as_ref()) {
            return Err(format!("it starts on this Mac's branch {branch}"));
        }
        // As `keep_alias` names its folder there.
        let repo = task.repo.as_deref().and_then(|path| self.repo_name(path));
        let repo = repo.map(|name| self.repo_of(&name).map_or(name.clone(), str::to_string)).or(task.alias.clone());
        if repo.is_none() && task.dir().is_some() {
            return Err("it has no repository to work in there".into());
        }
        self.worker_takes(w, repo.as_deref(), task.agent.as_deref().or(task.persona.as_deref()))
    }

    /// The user's *Start on* `worker`: it leaves Later and starts there, the tab on show left alone.
    /// One that cannot start stays as it was, and says why.
    pub(crate) fn start_on(&mut self, id: TaskId, worker: WorkerId, effects: &mut Vec<Effect>) {
        if !self.by_user {
            return;
        }
        let Some(was) = self.tasks.get(id).map(|task| task.alias.clone()) else { return };
        let fits = self.starts_on(id, worker).and_then(|()| {
            self.tasks.set_machine(id, Some(worker));
            self.keep_alias(id);
            self.agent_start(&Subject::Task(id)).map(drop).ok_or_else(|| {
                self.tasks.set_machine(id, None);
                self.tasks.set_alias(id, was);
                "its agent cannot start".to_string()
            })
        });
        let text = match fits {
            Err(why) => format!("Not started: {why}"),
            Ok(()) => {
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
    use crate::call_mode::Mode;
    use crate::list::ListRow;
    use crate::model::room::Limits;
    use crate::model::workers::tests::atlas;
    use crate::model::{Action, Effect, Model, Origin, Section, Subject};
    use crate::repos::Repo;
    use crate::row_menu::{Item, MenuOf};
    use crate::tasks::TaskId;
    use crate::workers::{Link, WorkerId};

    const ATLAS: WorkerId = WorkerId(9);

    /// The user's ⌘↵ on `line`: its task, its agent running if it started.
    fn enter(m: &mut Model, line: &str) -> TaskId {
        m.update(Action::OpenCompose { text: line.into() }.sent_by(Origin::User));
        let effects = m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::User));
        for id in starts(&effects) {
            let at = m.now + 1;
            m.update(Action::AgentStarted { task: Subject::Task(id), session: None, at }.sent_by(Origin::System));
        }
        m.tasks.list.iter().map(|task| task.id).max().unwrap()
    }

    fn starts(effects: &[Effect]) -> Vec<TaskId> {
        let started = effects.iter().filter_map(|e| match e {
            Effect::StartAgent { task, .. } => task.task(),
            _ => None,
        });
        started.collect()
    }

    /// `atlas` paired, sharing `app`, not `web`; one task at work, the most at once.
    fn full() -> Model {
        let mut m = Model::default();
        m.later.read = true;
        m.update(Action::CallMode { mode: Mode::Off }.sent_by(Origin::System));
        let limits = Limits { working: 1, curtain: 1 };
        m.update(Action::MaxRunning { limits }.sent_by(Origin::System));
        m.update(Action::Tick { now: 1_000 }.sent_by(Origin::System));
        let repo = |name: &str| Repo { name: name.into(), path: format!("/r/{name}"), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo("app"), repo("web")] }.sent_by(Origin::System));
        m.update(Action::WorkerPaired { worker: atlas() }.sent_by(Origin::User));
        enter(&mut m, "one >app");
        m.open_section(Section::Tasks, &mut Vec::new());
        m
    }

    /// The user opens task `id`'s menu: where *Start on atlas* is in it.
    fn menu(m: &mut Model, id: TaskId) -> Option<usize> {
        let row = MenuOf::Row(ListRow::Task(id));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        m.row_menu().unwrap().1.iter().position(|item| *item == Item::StartOn(0))
    }

    #[test]
    fn a_task_in_line_starts_on_a_machine_by_the_user_alone() {
        let mut m = full();
        let id = enter(&mut m, "two >app");
        assert_eq!(m.room_line(), [id]);
        let tab = m.active;
        for (origin, goes) in [(Origin::Socket, false), (Origin::User, true)] {
            let at = menu(&mut m, id).expect("offered");
            let item = m.row_menu().unwrap().1[at];
            assert_eq!((m.menu_label(item), m.row_menu_why(at)), ("Start on atlas".into(), None));
            let effects = m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(origin));
            assert_eq!(starts(&effects) == [id], goes, "{origin:?}");
            m.update(Action::RowMenuClose.sent_by(Origin::User));
        }
        let task = m.tasks.get(id).unwrap();
        assert_eq!((task.machine, task.alias.as_deref()), (Some(ATLAS), Some("app")));
        assert!(task.later.is_none() && m.later.arms.is_empty() && m.room_line().is_empty());
        assert_eq!((m.running_here(), m.active), (1, tab), "no place of this Mac's, nor its tab");
        assert_eq!(menu(&mut m, id), None, "started");
    }

    #[test]
    fn a_task_its_machine_cannot_take_says_why_and_stays_in_line() {
        let mut m = full();
        let (web, none) = (enter(&mut m, "two >web"), enter(&mut m, "three"));
        let app = enter(&mut m, "four >app");
        // Filed from a workspace, it took its repository.
        m.tasks.get_mut(none).unwrap().repo = None;
        let refused = |m: &mut Model, id: TaskId, why: &str| {
            let line = m.room_line();
            let at = menu(m, id).expect("offered");
            assert_eq!(m.row_menu_why(at).as_deref(), Some(why));
            let effects = m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::User));
            assert!(starts(&effects).is_empty());
            assert!(effects.contains(&Effect::Notice { text: format!("Not started: {why}") }), "{effects:?}");
            assert_eq!((m.tasks.get(id).unwrap().machine, m.room_line()), (None, line));
        };
        refused(&mut m, web, "atlas has no web");
        refused(&mut m, none, "atlas needs a repository");
        m.workers[0].link = Link::Lost { since: 0 };
        let down = m.workers[0].state(m.now).word();
        refused(&mut m, app, &format!("atlas is {down}"));
        m.workers.clear();
        assert_eq!(menu(&mut m, app), None);
    }
}
