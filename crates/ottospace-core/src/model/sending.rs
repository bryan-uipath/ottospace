//! A started task moved to a worker with its work (`docs/ai/remote-workers/plan.md` §11): its agent saves
//! a handoff and ends, the shell sends the checkout, and only then does the worker start. A step that fails
//! leaves the task here, its row saying why.

use super::chat::{Handing, Handover, unqueue};
use super::{Effect, Model};
use crate::features::Feature;
use crate::talk::Subject;
use crate::tasks::{State, TaskId};
use crate::transcript::MoveStage;
use crate::workers::{Moved, Worker, WorkerId};

/// A move under way, its agent told to end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sending {
    pub task: TaskId,
    pub worker: WorkerId,
    pub name: String,
    pub alias: String,
    pub stage: Stage,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stage {
    /// Its agent ends: one writer at a time.
    Ending,
    /// The shell sends its work (`Effect::WorkSend`).
    Sending,
    /// All there: it starts on it.
    Starting(Moved),
}

/// A worker as what a task may go on with: `%atlas`.
fn as_target(w: &Worker) -> Handover {
    Handover { key: format!("%{}", w.name), tag: String::new(), name: w.name.clone(), colour: None }
}

impl Model {
    /// What a running task's composer may tag: its agents (`@bob`), and the machines (`%atlas`).
    pub(crate) fn talk_targets(&self, subject: &Subject) -> Vec<Handover> {
        let mut all = self.talk_agents(subject);
        all.extend(subject.task().map(|id| self.movers(id)).unwrap_or_default().into_iter().map(as_target));
        all
    }

    /// The machines task `id`'s menus offer: every one paired, one that cannot take it saying why when picked.
    pub fn movers(&self, id: TaskId) -> Vec<&Worker> {
        let here = self.tasks.get(id).is_some_and(|t| t.undone() && t.machine.is_none() && t.dir().is_some());
        let on = here && self.features.on(Feature::Workers) && self.task_started(id);
        self.workers.iter().filter(|_| on).collect()
    }

    pub(super) fn mover(&self, key: &str) -> Option<WorkerId> {
        let name = key.strip_prefix('%')?;
        self.workers.iter().find(|w| w.name == name).map(|w| w.id)
    }

    /// The alias task `id`'s repository has on `worker`, or why it cannot move there now.
    pub(crate) fn move_fits(&self, id: TaskId, worker: WorkerId) -> Result<String, String> {
        let w = self.movers(id).into_iter().find(|w| w.id == worker).ok_or("only a started task here moves")?;
        let task = self.tasks.get(id).ok_or("only a started task here moves")?;
        if self.making.iter().any(|making| making.task == id) {
            return Err("its worktree is still being made".into());
        }
        if task.routine_draft || task.agent_draft.is_some() {
            return Err("it writes a file of this Mac's".into());
        }
        let named = |path: &Option<String>| path.as_deref().and_then(|path| self.repo_name(path));
        let Some(repo) = named(&task.repo).or_else(|| named(&task.folder)) else {
            return Err("it has no repository to work in there".into());
        };
        self.worker_takes(w, Some(&repo), task.agent.as_deref().or(task.persona.as_deref()))?;
        if !w.moves {
            return Err(format!("{} runs an older ottospace: set it up again in Machines", w.name));
        }
        // A worker takes one at a time.
        if self.sending.iter().any(|m| m.worker == worker && m.task != id) {
            return Err(format!("another task is moving to {}: try again once it has", w.name));
        }
        Ok(self.repo_of(&repo).map_or(repo.clone(), str::to_string))
    }

    /// The user's Move: its agent, if one runs, is asked for a handoff first, at its turn's end.
    pub(crate) fn task_move(&mut self, id: TaskId, worker: WorkerId, effects: &mut Vec<Effect>) {
        let Some(to) = self.workers.iter().find(|w| w.id == worker).map(as_target) else { return };
        let subject = Subject::Task(id);
        let live = self.chat(&subject).is_some_and(|chat| chat.transcript.live);
        let why = match self.move_fits(id, worker) {
            Err(why) => Some(why),
            Ok(_) if self.sending.iter().any(|m| m.task == id) => Some("it is moving already".into()),
            Ok(_) if self.is_ending(&subject) => Some("its agent is stopping: try again once it has".into()),
            Ok(_) if self.session_away(id) => Some("its session is open elsewhere: end it there first".into()),
            Ok(_) if self.agent_runs(&subject) && !live => Some("its agent runs in a terminal: end it first".into()),
            Ok(_) => None,
        };
        if let Some(why) = why {
            return effects.push(Effect::Notice { text: format!("Not moved to {}: {why}", to.name) });
        }
        self.handing.retain(|handing| handing.task != id);
        if !live {
            return self.move_go(id, worker, effects);
        }
        self.move_asked(&subject, &to.name);
        self.handing.push(Handing { task: id, to, armed: true, from: 0, asked: None, again: false });
        // The user's hold on the queue is not one on this.
        if let Some(chat) = self.chat_mut(&subject) {
            chat.held = false;
        }
        self.send_queued(&subject, effects);
    }

    /// Its row, once a turn's end is all it waits for.
    pub(super) fn move_asked(&mut self, subject: &Subject, to: &str) {
        self.move_row(subject, to, MoveStage::Asking);
    }

    fn move_row(&mut self, subject: &Subject, to: &str, stage: MoveStage) {
        if let Some(chat) = self.chat_mut(subject) {
            chat.transcript.moving(to, stage);
        }
    }

    /// Its handoff saved, or no agent to ask: the agent ends, then its work goes.
    pub(super) fn move_go(&mut self, id: TaskId, worker: WorkerId, effects: &mut Vec<Effect>) {
        let Some(name) = self.workers.iter().find(|w| w.id == worker).map(|w| w.name.clone()) else { return };
        let subject = Subject::Task(id);
        let alias = match self.move_fits(id, worker) {
            Ok(alias) => alias,
            Err(why) => return self.move_failed(id, &name, why, effects),
        };
        self.sending.push(Sending { task: id, worker, name, alias, stage: Stage::Ending });
        if !self.agent_runs(&subject) {
            self.move_send(id, effects);
            return;
        }
        if !self.switching.contains(&subject) {
            self.switching.push(subject.clone());
            effects.push(Effect::StopAgent { task: subject });
        }
    }

    /// Its agent has ended: its work goes. False: no move waits on that.
    pub(super) fn move_send(&mut self, id: TaskId, effects: &mut Vec<Effect>) -> bool {
        let Some(sending) = self.sending.iter_mut().find(|m| m.task == id && m.stage == Stage::Ending) else {
            return false;
        };
        sending.stage = Stage::Sending;
        let Sending { worker, name, alias, .. } = sending.clone();
        let Some((dir, title)) = self.tasks.get(id).and_then(|t| Some((t.dir()?.clone(), t.title.clone()))) else {
            self.move_failed(id, &name, "its folder is gone".into(), effects);
            return true;
        };
        // It is on its way, not the user's to look at.
        self.tasks.set_state(id, State::Running);
        self.move_row(&Subject::Task(id), &name, MoveStage::Sending);
        effects.push(Effect::WorkSend { task: id, worker, alias, dir, name: title });
        true
    }

    /// The shell's word: its work is all there, or why not.
    pub(super) fn work_sent(&mut self, id: TaskId, sent: Result<Moved, String>, effects: &mut Vec<Effect>) {
        let Some(at) = self.sending.iter().position(|m| m.task == id && m.stage == Stage::Sending) else { return };
        let Sending { worker, name, alias, .. } = self.sending[at].clone();
        // Changed meanwhile (done, its machine removed): it stays.
        let sent = sent.and_then(|moved| self.move_fits(id, worker).map(|_| moved));
        let moved = match sent {
            Ok(moved) => moved,
            Err(why) => return self.move_failed(id, &name, why, effects),
        };
        let stage = MoveStage::Moved { commits: moved.commits, files: moved.files, branch: None };
        self.move_row(&Subject::Task(id), &name, stage);
        self.sending[at].stage = Stage::Starting(moved);
        self.tasks.set_machine(id, Some(worker));
        self.tasks.set_alias(id, Some(alias));
        self.continuing.retain(|task| *task != id);
        self.continuing.push(id);
        self.continue_start(id, effects);
    }

    /// It stays here, its messages waiting for the user's ↵.
    pub(super) fn move_failed(&mut self, id: TaskId, to: &str, why: String, effects: &mut Vec<Effect>) {
        self.sending.retain(|m| m.task != id);
        self.handing.retain(|handing| handing.task != id);
        let subject = Subject::Task(id);
        if !self.agent_runs(&subject) {
            self.tasks.set_state(id, State::NeedsYou);
        }
        if let Some(chat) = self.chat_mut(&subject) {
            chat.held = true;
            unqueue(chat);
        }
        effects.push(Effect::Notice { text: format!("Not moved to {to}: {why}") });
        self.move_row(&subject, to, MoveStage::Failed { why });
    }

    /// The user's Stop, or its task's end: no more of the move. Its row says so.
    pub(super) fn move_drop(&mut self, id: TaskId) {
        let asked = self.handing(id).filter(|h| h.to.key.starts_with('%')).map(|h| h.to.name.clone());
        let sending = self.sending.iter().find(|m| m.task == id).map(|m| m.name.clone());
        self.sending.retain(|m| m.task != id);
        if let Some(name) = asked.or(sending) {
            self.move_row(&Subject::Task(id), &name, MoveStage::Failed { why: "stopped".into() });
        }
    }

    /// The work the shell's `Start` names: its job's id and the commit, all there.
    pub fn work_of(&self, id: TaskId) -> Option<&Moved> {
        self.sending.iter().find(|m| m.task == id).and_then(|m| match &m.stage {
            Stage::Starting(moved) => Some(moved),
            _ => None,
        })
    }

    /// Whether its messages wait for the move.
    pub(super) fn move_holds(&self, id: TaskId) -> bool {
        self.sending.iter().any(|m| m.task == id && !matches!(m.stage, Stage::Starting(_)))
    }

    /// *Run here*: a moved task goes on from its handoff.
    pub(super) fn start_back(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        if self.tasks.get(id).is_some_and(|t| t.handoff.is_some()) {
            self.continuing.push(id);
        }
        self.start_now(id, effects);
        self.continuing.retain(|task| *task != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff::Given;
    use crate::model::chat::tests::{events, second, texts, two_live, typed};
    use crate::model::{Action, Origin};
    use crate::runner::RunnerId;
    use crate::transcript::{Entry, Event, Notice, Outcome};
    use crate::workers::{Link, Os, Work};

    const ATLAS: WorkerId = WorkerId(9);

    /// Two live conversations, the shown one's task in a repository `atlas` shares.
    fn live() -> (Model, Subject, TaskId) {
        let mut m = two_live();
        let worker = Worker {
            limits: false,
            id: ATLAS,
            name: "atlas".into(),
            os: Os::Linux,
            arch: "x86_64".into(),
            link: Link::Up,
            runners: vec![RunnerId::Claude],
            aliases: vec!["app".into()],
            folders: 1,
            policy_rev: 1,
            vitals: None,
            offline_limit: 0,
            host: None,
            moves: true,
        };
        m.update(Action::WorkerPaired { worker }.sent_by(Origin::User));
        let path = "/code/app".to_string();
        m.repos = vec![crate::repos::Repo { name: "app".into(), path: path.clone(), branch: None, worktrees: vec![] }];
        let two = second(&m);
        let id = two.task().unwrap();
        m.tasks.set_folder(id, Some(path));
        m.update(Action::TaskTalk { id });
        (m, two, id)
    }

    fn moved() -> Moved {
        let work = Work { name: "fix".into(), commit: "a".repeat(40), head: "b".repeat(40) };
        Moved { job: "j".into(), work, commits: 2, files: 3 }
    }

    fn rows(m: &Model, of: &Subject) -> Vec<MoveStage> {
        let stage = |entry: &Entry| match entry {
            Entry::Notice(Notice::Move { to, stage }) if to == "atlas" => Some(stage.clone()),
            _ => None,
        };
        m.chat(of).map(|c| c.transcript.items().filter_map(|i| stage(&i.entry)).collect()).unwrap_or_default()
    }

    fn asked(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::AgentSend { text, .. } if text.contains("task_handoff")))
    }

    fn sends(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::WorkSend { .. }))
    }

    /// Its agent saves its handoff, then its turn ends.
    fn handoff(m: &mut Model, of: &Subject) -> Vec<Effect> {
        let given = Given { summary: "tests pass".into(), ..Given::default() };
        let id = of.task().unwrap();
        let effects = m.update(Action::TaskHandoff { id, given: Box::new(given), at: 5 }.sent_by(Origin::Socket));
        assert!(effects.is_empty(), "its turn goes on");
        events(m, of, vec![Event::TurnFinished { outcome: Outcome::Completed }])
    }

    /// Asked, its handoff saved, its agent ended, its work there: only then does the worker start.
    #[test]
    fn a_task_moves_only_once_its_agent_ended_and_its_work_is_there() {
        let (mut m, two, id) = live();
        assert!(asked(&m.update(Action::TaskMove { task: id, to: ATLAS })), "no message needed");
        assert_eq!(rows(&m, &two), [MoveStage::Asking]);
        typed(&mut m, "and the docs");
        m.update(Action::TalkSend);
        assert_eq!(handoff(&mut m, &two), [Effect::StopAgent { task: two.clone() }]);
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(sends(&effects) && !effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert_eq!(rows(&m, &two), [MoveStage::Asking, MoveStage::Sending]);
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None, "here until it is there");
        let effects = m.update(Action::TalkStart);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "nothing here writes: {effects:?}");
        assert!(m.update(Action::WorkSent { task: id, sent: Ok(moved()) }.sent_by(Origin::Socket)).is_empty());
        let effects = m.update(Action::WorkSent { task: id, sent: Ok(moved()) }.sent_by(Origin::System));
        let body = effects.iter().find_map(|e| match e {
            Effect::StartAgent { start: crate::agents::Start::New(launch), .. } => launch.body.clone(),
            _ => None,
        });
        assert!(body.is_some_and(|body| body.contains("tests pass")), "{effects:?}");
        let task = m.tasks.get(id).cloned().unwrap();
        assert_eq!((task.machine, task.alias.as_deref()), (Some(ATLAS), Some("app")));
        assert_eq!(m.work_of(id), Some(&moved()));
        assert_eq!(texts(&m, &two), ["and the docs"], "waits for the agent there");
        let went = |branch| MoveStage::Moved { commits: 2, files: 3, branch };
        assert_eq!(rows(&m, &two), [MoveStage::Asking, went(None)]);
        let started = Action::AgentStarted { task: two.clone(), session: None, at: 6 };
        m.update(started.sent_by(Origin::System));
        assert_eq!(m.work_of(id), None);
        let turn = vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }];
        let effects = events(&mut m, &two, turn);
        assert_eq!(effects, [Effect::AgentSend { task: two.clone(), text: "and the docs".into() }]);
        // The branch, once the worker says it.
        let job = crate::workers::Job {
            id: "j".into(),
            worker: ATLAS,
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            prompt: "fix".into(),
            policy_rev: 1,
            effort: None,
            told: None,
            work: Some(moved().work),
            branch: Some("ottospace/fix".into()),
            stage: crate::workers::JobState::Running,
            stopped: false,
        };
        m.update(Action::TaskJob { task: id, job: Some(job) }.sent_by(Origin::System));
        assert_eq!(rows(&m, &two)[1], went(Some("ottospace/fix".into())));
    }

    /// Whatever goes wrong, it is still here, said in its conversation, and nothing runs it there.
    #[test]
    fn a_move_that_fails_leaves_the_task_here_and_says_why() {
        let (mut m, two, id) = live();
        m.update(Action::TaskMove { task: id, to: ATLAS });
        handoff(&mut m, &two);
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let effects = m.update(Action::WorkSent { task: id, sent: Err("too large".into()) }.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })), "{effects:?}");
        assert_eq!(rows(&m, &two)[1], MoveStage::Failed { why: "too large".into() });
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None);
        // A turn that ends with no handoff.
        let (mut m, two, id) = live();
        m.update(Action::TaskMove { task: id, to: ATLAS });
        events(&mut m, &two, vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }]);
        assert_eq!(rows(&m, &two)[1], MoveStage::Failed { why: "its agent saved no handoff".into() });
        assert!(m.handing(id).is_none());
        // Stop while it is sent; what the shell says after is of no move.
        let (mut m, two, id) = live();
        m.update(Action::TaskMove { task: id, to: ATLAS });
        handoff(&mut m, &two);
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        m.update(Action::TaskStop { id: two.clone() });
        assert!(m.update(Action::WorkSent { task: id, sent: Ok(moved()) }.sent_by(Origin::System)).is_empty());
        assert_eq!(rows(&m, &two)[1], MoveStage::Failed { why: "stopped".into() });
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None);
    }

    /// Mid-turn it waits for the turn's end. A machine that cannot take it asks nothing of its agent.
    #[test]
    fn a_move_waits_for_the_turn_and_a_machine_that_cannot_take_it_says_why() {
        let (mut m, two, id) = live();
        m.update(Action::TalkSend);
        events(&mut m, &two, vec![Event::TurnStarted]);
        assert!(!asked(&m.update(Action::TaskMove { task: id, to: ATLAS })));
        assert!(asked(&events(&mut m, &two, vec![Event::TurnFinished { outcome: Outcome::Completed }])));
        let why = |change: &dyn Fn(&mut Worker)| {
            let (mut m, two, id) = live();
            change(&mut m.workers[0]);
            let effects = m.update(Action::TaskMove { task: id, to: ATLAS });
            assert!(rows(&m, &two).is_empty() && m.handing(id).is_none());
            match effects.as_slice() {
                [Effect::Notice { text }] => text.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert!(why(&|w| w.moves = false).contains("older ottospace"));
        assert!(why(&|w| w.aliases = vec!["web".into()]).contains("app"));
        assert!(why(&|w| w.runners = vec![RunnerId::Codex]).contains("claude"));
        assert!(why(&|w| w.link = Link::Lost { since: 0 }).contains("atlas"));
        let effects = m.update(Action::TaskMove { task: id, to: ATLAS }.sent_by(Origin::Socket));
        assert!(effects.is_empty(), "the user's alone");
    }

    /// Each machine in the task's menu and its conversation's: one that cannot take it greyed, saying why.
    #[test]
    fn a_tasks_menus_move_it() {
        use crate::list::ListRow;
        use crate::row_menu::{Item, MenuOf};
        let (mut m, two, id) = live();
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        for row in [MenuOf::Row(ListRow::Task(id)), MenuOf::Model(two.clone())] {
            m.update(Action::RowMenu { row, dots: None, keys: true });
            let (_, items) = m.row_menu().expect("open");
            let at = items.iter().position(|i| *i == Item::MoveTo(0)).expect("offered");
            assert_eq!((m.menu_label(items[at]), m.row_menu_why(at)), ("Move to atlas".into(), None));
            m.workers[0].moves = false;
            assert!(m.row_menu_why(at).is_some_and(|why| why.contains("older ottospace")));
            m.workers[0].moves = true;
            assert_eq!(m.row_menu_action(Some(at)), Some(Action::TaskMove { task: id, to: ATLAS }));
            m.update(Action::RowMenuClose);
        }
        m.update(Action::RowMenu { row: MenuOf::Row(ListRow::Task(id)), dots: None, keys: true });
        let at = m.row_menu().unwrap().1.iter().position(|i| *i == Item::MoveTo(0));
        assert!(asked(&m.update(Action::RowMenuChoose { index: at })));
    }

    /// `%atlas` in a running task's composer: completed, and its words go to the agent there.
    #[test]
    fn a_machine_tagged_in_the_composer_moves_the_task_there() {
        let (mut m, two, id) = live();
        typed(&mut m, "%at");
        let menu = m.mention_menu().expect("offered");
        assert_eq!((menu.mark, menu.rows[0].name.as_str()), ('%', "atlas"));
        m.update(m.mention_key("enter", crate::keys::Mods::default()).expect("taken"));
        typed(&mut m, "go on there");
        assert!(asked(&m.update(Action::TalkSend)));
        assert_eq!(texts(&m, &two), ["go on there"]);
        assert!(m.handing(id).is_some());
        // Alone, it moves with no message; one that cannot take it keeps the words.
        let (mut m, two, _) = live();
        typed(&mut m, "%atlas");
        assert!(asked(&m.update(Action::TalkSend)) && texts(&m, &two).is_empty());
        let (mut m, two, _) = live();
        m.workers[0].moves = false;
        typed(&mut m, "%atlas go on");
        assert!(!asked(&m.update(Action::TalkSend)));
        assert_eq!(m.chat(&two).map(|c| c.draft.text().to_string()).as_deref(), Some("%atlas go on"));
    }
}
