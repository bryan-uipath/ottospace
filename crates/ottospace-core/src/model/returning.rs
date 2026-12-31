//! *Bring back*: a worker's task goes on here with its work (`docs/ai/remote-workers/plan.md` §11). Its agent
//! there says its handoff and ends, the shell takes its checkout into a new worktree here, and only then does an
//! agent here start. Until the work is here, a step that fails leaves the task on its worker, its row saying why.

use super::chat::sent;
use super::{Effect, Model};
use crate::features::Feature;
use crate::handoff::{Given, MAX_SUMMARY};
use crate::talk::Subject;
use crate::tasks::{State, TaskId};
use crate::transcript::{Entry, MoveStage, Notice};
use crate::workers::{Back, JobState, Link, WorkerId};

/// A way back under way.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Returning {
    pub task: TaskId,
    pub worker: WorkerId,
    /// Its worker's.
    pub name: String,
    pub job: String,
    /// The repository here its work goes to.
    pub repo: String,
    stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Its agent there says its handoff, at its turn's end; `true` once asked.
    Asking(bool),
    /// It ends: one writer at a time.
    Ending,
    /// The shell takes its work (`Effect::WorkFetch`).
    Fetching,
}

const ASK: &str = "The user is bringing this task back to their own machine: another agent goes on with it there, in a \
     copy of this checkout as it is now. Reply with a handoff for it (what is done, decisions, what is open, how to \
     verify; under 300 words), then stop: do not go on with the work.";

impl Model {
    /// Whether task `id`'s menus offer *Bring back*: its agent ran on a worker, which may say why not when picked.
    pub fn backs(&self, id: TaskId) -> bool {
        let ran = |t: &crate::tasks::Task| {
            t.machine.is_some() && t.undone() && t.job.as_ref().is_some_and(|job| job.stage.ran())
        };
        self.features.on(Feature::Workers) && self.tasks.get(id).is_some_and(ran)
    }

    /// Task `id`'s way back as it would begin now, or why it cannot.
    pub(crate) fn back_fits(&self, id: TaskId) -> Result<Returning, String> {
        const GONE: &str = "only a task that ran on a machine comes back";
        let task = self.tasks.get(id).filter(|_| self.backs(id)).ok_or(GONE)?;
        let job = task.job.as_ref().ok_or(GONE)?;
        let w = self.workers.iter().find(|w| w.id == job.worker).ok_or("it is no longer paired")?;
        if self.returning.iter().any(|r| r.task == id) {
            return Err("it is on its way already".into());
        }
        if !w.gives {
            return Err(format!("{} runs an older Taloplex: set it up again in Machines", w.name));
        }
        if w.link != Link::Up {
            return Err(format!("{} is not connected", w.name));
        }
        if task.member_of.is_some() || self.call_waits(id) {
            return Err("it is in a call".into());
        }
        if self.is_ending(&Subject::Task(id)) {
            return Err("its agent is stopping: try again once it has".into());
        }
        // A worker moves one at a time, either way.
        if self.returning.iter().any(|r| r.worker == w.id) || self.sending.iter().any(|m| m.worker == w.id) {
            return Err(format!("another task is moving from or to {}: try again once it has", w.name));
        }
        let repo = self.task_repo(task).ok_or("its repository is not listed in Repos here")?.path.clone();
        if self.repo_dirs.worktrees.is_none() {
            return Err("there is no folder for worktrees here (worktrees_dir)".into());
        }
        let (worker, name, job) = (w.id, w.name.clone(), job.id.clone());
        Ok(Returning { task: id, worker, name, job, repo, stage: Stage::Asking(false) })
    }

    /// The user's *Bring back*: `settle_back` takes it from here.
    pub(crate) fn task_back(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        match self.back_fits(id) {
            Ok(way) => {
                if self.agent_runs(&Subject::Task(id)) {
                    self.move_row(&Subject::Task(id), &way.name, MoveStage::BackAsking);
                }
                self.returning.push(way);
            }
            Err(why) => effects.push(Effect::Notice { text: format!("Not brought back: {why}") }),
        }
    }

    /// After each step: each way back goes on as far as it can, or ends, whatever stopped it.
    pub(super) fn settle_back(&mut self, effects: &mut Vec<Effect>) {
        for way in self.returning.clone() {
            let (id, subject) = (way.task, Subject::Task(way.task));
            let link = self.workers.iter().find(|w| w.id == way.worker).map(|w| w.link);
            let gone = match self.tasks.get(id) {
                _ if !self.features.on(Feature::Workers) => Some("remote workers are off"),
                _ if link.is_none() => Some("it is no longer paired"),
                // The shell says so itself while it takes its work.
                Some(task) if task.undone() && task.machine == Some(way.worker) => {
                    (way.stage != Stage::Fetching && link != Some(Link::Up)).then_some("its connection dropped")
                }
                _ => Some("its task ended"),
            };
            if let Some(why) = gone {
                self.back_failed(id, why.into(), effects);
                continue;
            }
            let runs = self.agent_runs(&subject);
            let idle = self.chat(&subject).is_some_and(|chat| chat.transcript.live && !chat.transcript.busy());
            let next = match way.stage {
                Stage::Fetching => continue,
                _ if !runs => {
                    self.back_fetch(&way, effects);
                    Stage::Fetching
                }
                Stage::Asking(false) if idle => {
                    let now = self.now;
                    if let Some(chat) = self.chat_mut(&subject) {
                        chat.transcript.send_with(ASK, Vec::new(), now);
                    }
                    effects.push(sent(&subject, ASK.into(), Vec::new()));
                    self.chat_state(&subject);
                    Stage::Asking(true)
                }
                Stage::Asking(true) if idle => {
                    if !self.switching.contains(&subject) {
                        self.switching.push(subject.clone());
                        effects.push(Effect::StopAgent { task: subject });
                    }
                    Stage::Ending
                }
                stage => stage,
            };
            if let Some(way) = self.returning.iter_mut().find(|r| r.task == id) {
                way.stage = next;
            }
        }
    }

    /// Its agent on a worker ended: its last reply is kept, also through a restart.
    pub(super) fn keep_said(&mut self, id: TaskId) {
        let said = self.last_said(id);
        if let Some(task) = self.tasks.get_mut(id).filter(|t| t.machine.is_some() && said.is_some()) {
            task.said = said;
        }
    }

    /// Its last reply is its handoff: it has no `task_handoff` there. None said: the one before stays.
    fn back_handoff(&mut self, id: TaskId) {
        let kept = self.tasks.get_mut(id).and_then(|task| task.said.take());
        if let Some(summary) = self.last_said(id).or(kept) {
            self.task_handoff(id, Given { summary, ..Given::default() }, self.now);
        }
    }

    fn last_said(&self, id: TaskId) -> Option<String> {
        let said = self.chat(&Subject::Task(id)).and_then(|chat| {
            // Said there: not what an agent here said before it moved.
            let moved =
                |entry: &Entry| matches!(entry, Entry::Notice(Notice::Move { stage: MoveStage::Moved { .. }, .. }));
            let there = chat.transcript.items().rev().take_while(|item| !moved(&item.entry));
            there.into_iter().find_map(|item| match &item.entry {
                Entry::Assistant { text, .. } if !text.text().trim().is_empty() => Some(text.text().to_string()),
                _ => None,
            })
        });
        let plain = |c: char| if c.is_control() && c != '\n' { ' ' } else { c };
        said.map(|said| said.trim().chars().map(plain).take(MAX_SUMMARY).collect())
    }

    fn back_fetch(&mut self, way: &Returning, effects: &mut Vec<Effect>) {
        let Some(task) = self.tasks.get(way.task) else { return };
        let name = task.title.clone();
        // The checkout it left: the commits both sides have are there.
        let dir = self.task_worktree(way.task).unwrap_or(&way.repo).to_string();
        let root = self.repo_dirs.worktrees.clone().unwrap_or_default();
        self.move_row(&Subject::Task(way.task), &way.name, MoveStage::BackSending);
        let (task, worker, job, repo) = (way.task, way.worker, way.job.clone(), way.repo.clone());
        effects.push(Effect::WorkFetch { task, worker, job, dir, repo, root, name });
    }

    /// The shell's word: its work is in a new worktree here, or why not.
    pub(super) fn work_back(&mut self, id: TaskId, back: Result<Back, String>, effects: &mut Vec<Effect>) {
        let at = self.returning.iter().position(|r| r.task == id && r.stage == Stage::Fetching);
        let Some(at) = at else { return };
        let Back { path, branch, root, commits, files, loads } = match back {
            Ok(back) => back,
            Err(why) => return self.back_failed(id, why, effects),
        };
        let way = self.returning.remove(at);
        // Only now: *Run here* after a failed way back must not go on from work that is not here.
        self.back_handoff(id);
        self.tasks.set_machine(id, None);
        self.tasks.set_alias(id, None);
        if let Some(task) = self.tasks.get_mut(id) {
            // Done closes the workspace one before it had of its own.
            let own = task.made.as_ref().is_some_and(|made| made.own);
            let asked = crate::repos::worktree_dir(&root, &way.repo, &self.repos, &branch);
            let repo = way.repo.clone();
            let made = crate::tasks::Made {
                repo,
                branch: branch.clone(),
                path: path.clone(),
                asked,
                root,
                removed: false,
                own,
            };
            (task.made, task.worktree) = (Some(made), None);
        }
        let subject = Subject::Task(id);
        // Or it left with some no agent here was let load.
        let waits = !loads.is_empty() || self.tasks.get(id).is_some_and(|t| t.loads);
        self.move_row(&subject, &way.name, MoveStage::Back { commits, files, branch: Some(branch), loads });
        self.works_at(id, path);
        effects.push(Effect::ReadRepos);
        // Another machine's hooks and settings run here only by the user's own start.
        if waits {
            self.tasks.unlink(id);
            if let Some(task) = self.tasks.get_mut(id) {
                task.loads = true;
            }
            self.tasks.set_state(id, State::NeedsYou);
            return self.hold_queue(&subject);
        }
        self.continuing.retain(|task| *task != id);
        self.continuing.push(id);
        self.continue_start(id, effects);
    }

    /// It stays on its worker, with all it did there; its messages wait for the user's ↵.
    fn back_failed(&mut self, id: TaskId, why: String, effects: &mut Vec<Effect>) {
        let Some(at) = self.returning.iter().position(|r| r.task == id) else { return };
        let name = self.returning.remove(at).name;
        let subject = Subject::Task(id);
        if self.tasks.get(id).is_some_and(|t| t.undone()) && !self.agent_runs(&subject) {
            self.tasks.set_state(id, State::NeedsYou);
        }
        self.hold_queue(&subject);
        effects.push(Effect::Notice { text: format!("Not brought back from {name}: {why}") });
        self.move_row(&subject, &name, MoveStage::BackFailed { why });
    }

    /// The user's Stop: no more of it, and its row says so.
    pub(super) fn back_drop(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        self.back_failed(id, "stopped".into(), effects);
    }

    /// Whether the shell still takes its work: one stopped meanwhile lands nothing.
    pub fn work_comes(&self, id: TaskId) -> bool {
        self.returning.iter().any(|r| r.task == id && r.stage == Stage::Fetching)
    }
}

impl JobState {
    /// Its agent ran on the worker, and may still.
    pub fn ran(self) -> bool {
        matches!(self, JobState::Running | JobState::Ended)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::chat::tests::{events, texts, typed};
    use crate::model::sending::tests::{ATLAS, job, live, rows};
    use crate::model::{Action, Origin};
    use crate::transcript::{Event, Outcome};

    /// A task whose agent runs on `atlas`, its turn over.
    pub(crate) fn there() -> (Model, Subject, TaskId) {
        let (mut m, two, id) = live();
        m.repo_dirs.worktrees = Some("/trees".into());
        m.tasks.set_machine(id, Some(ATLAS));
        m.tasks.set_alias(id, Some("app".into()));
        m.tasks.started(id, Some(1));
        kept(&mut m, id, JobState::Running);
        (m, two, id)
    }

    fn kept(m: &mut Model, id: TaskId, stage: JobState) {
        m.update(Action::TaskJob { task: id, job: Some(job(stage, None)) }.sent_by(Origin::System));
    }

    fn back(m: &mut Model, id: TaskId) -> Vec<Effect> {
        m.update(Action::TaskBack { task: id }.sent_by(Origin::User))
    }

    fn landed(m: &mut Model, id: TaskId, back: Result<(), &str>) -> Vec<Effect> {
        let done = Back {
            path: "/trees/app/fix".into(),
            branch: "fix".into(),
            root: "/trees".into(),
            commits: 1,
            files: 2,
            loads: vec![],
        };
        let back = back.map(|()| done).map_err(String::from);
        m.update(Action::WorkBack { task: id, back }.sent_by(Origin::System))
    }

    fn reply(m: &mut Model, of: &Subject, text: &str) -> Vec<Effect> {
        let text = crate::transcript::Text::new(text);
        events(m, of, vec![Event::Text { text }, Event::TurnFinished { outcome: Outcome::Completed }])
    }

    fn starts(effects: &[Effect]) -> Option<(crate::agents::Start, Option<String>)> {
        effects.iter().find_map(|e| match e {
            Effect::StartAgent { start, cwd, .. } => Some((start.clone(), cwd.clone())),
            _ => None,
        })
    }

    fn fetches(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::WorkFetch { job, repo, .. } if job == "j" && repo == "/code/app"))
    }

    /// Asked for its handoff, its agent ended, its work here: only then does one start here, in the new worktree.
    #[test]
    fn a_task_comes_back_only_once_its_agent_ended_and_its_work_is_here() {
        let (mut m, two, id) = there();
        assert!(m.update(Action::TaskBack { task: id }.sent_by(Origin::Socket)).is_empty(), "the user's alone");
        let effects = back(&mut m, id);
        assert!(matches!(&effects[..], [Effect::AgentSend { text, .. }] if text.contains("handoff")), "{effects:?}");
        assert_eq!(rows(&m, &two), [MoveStage::BackAsking]);
        typed(&mut m, "and the docs");
        m.update(Action::TalkSend);
        assert_eq!(reply(&mut m, &two, "Half done: tests pass."), [Effect::StopAgent { task: two.clone() }]);
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(fetches(&effects) && starts(&effects).is_none(), "{effects:?}");
        assert!(m.work_comes(id));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), Some(ATLAS), "there until it is here");
        assert_eq!(starts(&m.update(Action::TalkStart)), None, "nothing writes meanwhile");
        kept(&mut m, id, JobState::Ended);
        let effects = landed(&mut m, id, Ok(()));
        let Some((crate::agents::Start::New(launch), cwd)) = starts(&effects) else { panic!("{effects:?}") };
        assert!(launch.body.is_some_and(|body| body.contains("Half done: tests pass.")));
        assert_eq!(cwd.as_deref(), Some("/trees/app/fix"));
        assert!(effects.contains(&Effect::ReadRepos));
        let task = m.tasks.get(id).cloned().unwrap();
        assert_eq!((task.machine, task.alias, task.job), (None, None, None));
        assert!(task.made.is_some_and(|made| made.path == "/trees/app/fix" && made.repo == "/code/app"));
        let row = MoveStage::Back { commits: 1, files: 2, branch: Some("fix".into()), loads: vec![] };
        assert_eq!(rows(&m, &two), [MoveStage::BackAsking, row]);
        assert_eq!(texts(&m, &two), ["and the docs"], "waits for the agent here");
        assert!(!m.work_comes(id) && landed(&mut m, id, Ok(())).is_empty(), "once");
    }

    /// Whatever stops it, the task is its worker's still, and may be asked for again.
    #[test]
    fn a_way_back_that_fails_leaves_the_task_on_its_worker() {
        let (mut m, two, id) = there();
        back(&mut m, id);
        reply(&mut m, &two, "done");
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        kept(&mut m, id, JobState::Ended);
        let effects = landed(&mut m, id, Err("no room"));
        assert!(matches!(&effects[..], [Effect::Notice { text }] if text.contains("no room")), "{effects:?}");
        let task = m.tasks.get(id).unwrap();
        assert_eq!((task.machine, task.state), (Some(ATLAS), State::NeedsYou));
        assert_eq!(rows(&m, &two).last(), Some(&MoveStage::BackFailed { why: "no room".into() }));
        assert!(fetches(&back(&mut m, id)), "its agent ended: nothing to ask");
        // Stopped while it lands: what comes is not its any more.
        m.update(Action::TaskStop { id: two.clone() }.sent_by(Origin::User));
        assert!(!m.work_comes(id) && landed(&mut m, id, Ok(())).is_empty());
        assert_eq!(rows(&m, &two).last(), Some(&MoveStage::BackFailed { why: "stopped".into() }));
        // Its task done meanwhile.
        back(&mut m, id);
        assert!(m.work_comes(id));
        m.tasks.set_state(id, State::Done);
        m.update(Action::FillEnded);
        assert!(!m.work_comes(id));
    }

    /// Hooks it wrote there run here only by the user's own start, which goes on from its handoff all the same.
    #[test]
    fn work_with_settings_a_runner_loads_waits_for_the_user() {
        let (mut m, two, id) = there();
        back(&mut m, id);
        typed(&mut m, "and the docs");
        m.update(Action::TalkSend);
        reply(&mut m, &two, "Half done.");
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let hooks = ".claude/settings.json".to_string();
        let done = Back { path: "/trees/app/fix".into(), loads: vec![hooks.clone()], ..Back::default() };
        let effects = m.update(Action::WorkBack { task: id, back: Ok(done) }.sent_by(Origin::System));
        assert_eq!(starts(&effects), None);
        let row = rows(&m, &two).pop().unwrap();
        assert!(crate::transcript::move_text("atlas", &row).contains(&hooks), "{row:?}");
        assert_eq!(m.tasks.get(id).map(|t| (t.machine, t.state)), Some((None, State::NeedsYou)));
        assert_eq!(starts(&m.update(Action::Tick { now: 9_000_000 }.sent_by(Origin::System))), None);
        // Nor by a client's or ottospace's own start.
        assert_eq!(starts(&m.update(Action::TalkStart.sent_by(Origin::Socket))), None);
        assert!(m.agent_start(&two).is_none() && m.tasks.get(id).unwrap().loads);
        // The user is offered it all the same.
        assert_eq!((m.talk_resumes(), m.talk_note()), (Some(false), None));
        let effects = m.update(Action::TalkStart.sent_by(Origin::User));
        let Some((crate::agents::Start::New(launch), cwd)) = starts(&effects) else { panic!("{effects:?}") };
        assert!(launch.body.is_some_and(|body| body.contains("Half done.")));
        assert_eq!(cwd.as_deref(), Some("/trees/app/fix"));
    }

    /// Its agent gone by itself is not asked; what it said last goes on.
    #[test]
    fn an_agent_that_ends_unasked_still_hands_over() {
        let (mut m, two, id) = there();
        events(&mut m, &two, vec![Event::TurnStarted]);
        assert!(back(&mut m, id).is_empty(), "in a turn: asked at its end");
        events(&mut m, &two, vec![Event::Text { text: crate::transcript::Text::new("Nearly\u{7} there") }]);
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(fetches(&effects), "{effects:?}");
        assert!(m.tasks.get(id).unwrap().handoff.is_none(), "not to go on from here, while its worker has it");
        landed(&mut m, id, Ok(()));
        assert_eq!(m.tasks.get(id).and_then(|t| t.handoff.clone()).unwrap().given.summary, "Nearly  there");
    }

    /// Its work did not come: *Run here* goes on from the handoff before it, never from what it said there.
    #[test]
    fn a_failed_way_back_hands_nothing_over() {
        let (mut m, two, id) = there();
        m.task_handoff(id, Given { summary: "From before it moved.".into(), ..Given::default() }, 1);
        back(&mut m, id);
        reply(&mut m, &two, "All done there.");
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        kept(&mut m, id, JobState::Ended);
        landed(&mut m, id, Err("no room"));
        assert_eq!(m.tasks.get(id).and_then(|t| t.handoff.clone()).unwrap().given.summary, "From before it moved.");
        let effects = m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        let Some((crate::agents::Start::New(launch), _)) = starts(&effects) else { panic!("{effects:?}") };
        assert!(!launch.body.unwrap_or_default().contains("All done there."));
    }

    /// Its link gone while it is asked, it does not wait for ever; and *Run here* never takes it from its work.
    #[test]
    fn a_way_back_ends_with_its_link_and_holds_the_task() {
        let (mut m, two, id) = there();
        events(&mut m, &two, vec![Event::TurnStarted]);
        back(&mut m, id);
        m.update(Action::WorkerLost { worker: ATLAS, at: 1 }.sent_by(Origin::System));
        assert!(matches!(rows(&m, &two).last(), Some(MoveStage::BackFailed { why }) if why.contains("connection")));
        let (mut m, two, id) = there();
        events(&mut m, &two, vec![Event::Text { text: crate::transcript::Text::new("All but the docs.") }]);
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let task = m.tasks.get(id).unwrap();
        assert_eq!(task.file_json()["said"], "All but the docs.", "kept for after a restart");
        assert!(serde_json::to_value(task).unwrap().get("said").is_none(), "never in the state");
        assert!(task.handoff.is_none(), "Run here starts without its work: it does not go on from there");
        kept(&mut m, id, JobState::Ended);
        // After a restart its conversation is not there.
        m.chats.retain(|chat| chat.subject != two);
        assert!(fetches(&back(&mut m, id)));
        assert!(!m.run_here(id));
        m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), Some(ATLAS));
        assert!(m.work_comes(id));
        landed(&mut m, id, Ok(()));
        assert_eq!(m.tasks.get(id).and_then(|t| t.handoff.clone()).unwrap().given.summary, "All but the docs.");
    }

    /// ⌘↵ holds a message for the agent here, as ↵ does; Stop in its conversation ends the way back.
    #[test]
    fn its_messages_wait_and_its_stop_ends_it() {
        let (mut m, two, id) = there();
        back(&mut m, id);
        typed(&mut m, "and the docs");
        let effects = m.update(Action::TalkSendNow.sent_by(Origin::User));
        assert!(!effects.iter().any(|e| matches!(e, Effect::AgentSend { .. } | Effect::AgentInterrupt { .. })));
        assert_eq!(texts(&m, &two), ["and the docs"]);
        m.update(Action::TalkInterrupt.sent_by(Origin::User));
        assert_eq!(rows(&m, &two).last(), Some(&MoveStage::BackFailed { why: "stopped".into() }));
        assert!(m.returning.is_empty());
    }

    /// Settings no agent here was let load: a worker takes it all the same, and it waits again once back.
    #[test]
    fn a_task_held_for_its_settings_may_go_to_a_worker_again() {
        let (mut m, two, id) = there();
        m.tasks.get_mut(id).unwrap().loads = true;
        m.tasks.began(id);
        assert!(m.tasks.get(id).unwrap().loads, "started there, not here");
        back(&mut m, id);
        reply(&mut m, &two, "Done.");
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert_eq!(starts(&landed(&mut m, id, Ok(()))), None);
        assert_eq!(m.tasks.get(id).map(|t| (t.loads, t.state)), Some((true, State::NeedsYou)));
        let (mut m, two, id) = live();
        m.tasks.get_mut(id).unwrap().loads = true;
        m.agents.retain(|of| *of != two);
        m.by_user = false;
        assert!(m.agent_start(&two).is_none());
        m.tasks.set_machine(id, Some(ATLAS));
        m.tasks.get_mut(id).unwrap().job = Some(job(JobState::Unsent, None));
        assert!(m.agent_start(&two).is_some());
    }

    /// The worktree it left was removed: its repository is the one that was made of.
    #[test]
    fn a_task_whose_worktree_here_is_gone_comes_back() {
        let (mut m, _, id) = there();
        let made = |repo: &str| crate::tasks::Made {
            repo: repo.into(),
            branch: "old".into(),
            path: "/trees/app/old".into(),
            asked: "/trees/app/old".into(),
            root: "/trees".into(),
            removed: true,
            own: false,
        };
        let task = m.tasks.get_mut(id).unwrap();
        task.folder = None;
        (task.made, task.repo, task.worktree) = (Some(made("/code/app")), Some("/trees/app/old".into()), None);
        assert_eq!(m.back_fits(id).map(|way| way.repo).as_deref(), Ok("/code/app"));
        m.tasks.get_mut(id).unwrap().made = Some(made("/code/gone"));
        assert!(m.back_fits(id).unwrap_err().contains("not listed"));
    }

    #[test]
    fn a_way_back_says_why_it_cannot_begin() {
        let why = |change: &dyn Fn(&mut Model, TaskId)| {
            let (mut m, _, id) = there();
            change(&mut m, id);
            let why = m.back_fits(id).err().unwrap_or_default();
            assert!(!back(&mut m, id).iter().any(|e| !matches!(e, Effect::Notice { .. })), "{why}");
            why
        };
        assert!(why(&|m, _| m.workers[0].gives = false).contains("older Taloplex"));
        assert!(why(&|m, _| m.workers[0].link = Link::Lost { since: 0 }).contains("not connected"));
        assert!(why(&|m, _| m.repo_dirs.worktrees = None).contains("worktrees_dir"));
        assert!(why(&|m, _| m.repos.clear()).contains("not listed"));
        assert!(why(&|m, id| kept(m, id, JobState::Sent)).contains("only a task that ran"));
        let (mut m, _, id) = there();
        back(&mut m, id);
        assert!(m.back_fits(id).unwrap_err().contains("already"));
    }
}
