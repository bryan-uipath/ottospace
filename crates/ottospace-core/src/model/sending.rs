//! A started task moved to a worker with its work (`docs/ai/remote-workers/plan.md` §11): its agent saves
//! a handoff and ends, the shell sends the checkout, and only then does the worker start. It is moved once the
//! worker has it: until then a step that fails leaves the task here, its session its own, its row saying why.

use super::chat::{Handing, Handover};
use super::{Effect, Model};
use crate::features::Feature;
use crate::sessions::Link;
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
    Starting(Moved, Option<Link>),
    /// Asked to start: the worker may still refuse the work (no room, no history). The session it had here.
    Landing(Moved, Option<Link>),
}

impl Stage {
    /// Its work is not all there yet: nothing of it runs anywhere.
    fn leaving(&self) -> bool {
        matches!(self, Stage::Ending | Stage::Sending)
    }
}

/// The most moves agents propose in an hour, taken or refused.
const PROPOSALS_PER_HOUR: usize = 6;

/// A move its task's agent proposes, waiting for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveAsk {
    pub task: TaskId,
    pub to: WorkerId,
    /// The agent's words: data.
    pub why: String,
    /// One more for each newer proposal: a click names the one it was shown.
    pub revision: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MoveAsks {
    pub pending: Vec<MoveAsk>,
    recent: Vec<u64>,
    revisions: u32,
}

/// A worker as what a task may go on with: `%atlas`.
fn as_target(w: &Worker) -> Handover {
    Handover { key: format!("%{}", w.name), tag: String::new(), name: w.name.clone(), colour: None }
}

impl Model {
    /// The model `subject`'s own agent goes on with for alias `to`: `@fable` in a Claude task.
    pub(super) fn alias_switch(&self, subject: &Subject, to: &Handover) -> Option<String> {
        // `talk_models` lists its own runner's alone.
        let (_, id) = self.alias(&to.key)?;
        self.talk_models(subject).contains(&id).then_some(id)
    }

    /// What a running task's composer may tag: its agents (`@bob`), the aliases (`@astra`), another
    /// runner's models, and the machines (`%atlas`).
    pub(crate) fn talk_targets(&self, subject: &Subject) -> Vec<Handover> {
        let mut all = self.talk_agents(subject);
        let aliases = self.models.aliases().into_iter().filter(|(name, ..)| self.alias(name).is_some());
        let aliases: Vec<Handover> = aliases
            .map(|(name, runner, id)| Handover {
                key: name,
                tag: crate::agents::tag(runner, &id),
                name: self.model_label(Some(runner), &id),
                colour: None,
            })
            // Another runner's is handed the task; its own runner's switches the model in place.
            .filter(|alias| all.iter().any(|to| to.key == alias.tag) || self.alias_switch(subject, alias).is_some())
            .collect();
        let models = all.iter().position(|to| to.colour.is_none()).unwrap_or(all.len());
        all.splice(models..models, aliases);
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
        if task.member_of.is_some() || self.call_waits(id) {
            return Err("it is in a call".into());
        }
        let named = |path: Option<&str>| path.and_then(|path| self.repo_name(path));
        let repo = named(self.task_moved(id)).or_else(|| named(task.repo.as_deref()));
        let Some(repo) = repo.or_else(|| named(task.folder.as_deref())) else {
            return Err("it has no repository to work in there".into());
        };
        self.worker_takes(w, Some(&repo), task.agent.as_deref().or(task.persona.as_deref()))?;
        if !w.moves {
            return Err(format!("{} runs an older Taloplex: set it up again in Machines", w.name));
        }
        // A worker takes one at a time.
        let back = self.returning.iter().any(|r| r.worker == worker);
        if back || self.sending.iter().any(|m| m.worker == worker && m.task != id) {
            return Err(format!("another task is moving to {}: try again once it has", w.name));
        }
        Ok(self.alias_there(w, &repo).to_string())
    }

    /// `move_fits`, and its agent can hand over now: what *Move* asks. A refusal says why.
    fn move_ready(&self, id: TaskId, worker: WorkerId) -> Result<String, String> {
        let alias = self.move_fits(id, worker)?;
        let subject = Subject::Task(id);
        let live = self.chat(&subject).is_some_and(|chat| chat.transcript.live);
        Err(if self.sending.iter().any(|m| m.task == id) {
            "it is moving already"
        } else if self.is_ending(&subject) {
            "its agent is stopping: try again once it has"
        } else if self.session_away(id) {
            "its session is open elsewhere: end it there first"
        } else if self.agent_runs(&subject) && !live {
            "its agent runs in a terminal: end it first"
        } else if !live && self.tasks.get(id).is_some_and(|t| t.session.is_some()) {
            // What it knows is in its session alone: only it can hand that over.
            "its agent does not run: resume it first, so it can save a handoff"
        } else {
            return Ok(alias);
        }
        .into())
    }

    /// The user's Move: its agent is asked for a handoff first, at its turn's end. False: it stays, said why.
    pub(crate) fn task_move(&mut self, id: TaskId, worker: WorkerId, effects: &mut Vec<Effect>) -> bool {
        let Some(to) = self.workers.iter().find(|w| w.id == worker).map(as_target) else { return false };
        let subject = Subject::Task(id);
        let live = self.chat(&subject).is_some_and(|chat| chat.transcript.live);
        if let Err(why) = self.move_ready(id, worker) {
            effects.push(Effect::Notice { text: format!("Not moved to {}: {why}", to.name) });
            return false;
        }
        self.handing.retain(|handing| handing.task != id);
        if !live {
            self.move_go(id, worker, effects);
            return true;
        }
        self.move_row(&subject, &to.name, MoveStage::Asking);
        self.handing.push(Handing { task: id, to, armed: true, from: 0, asked: None, again: false });
        // The user's hold on the queue is not one on this, nor its wait for room.
        if let Some(chat) = self.chat_mut(&subject) {
            (chat.lined, chat.held) = (false, false);
        }
        self.send_queued(&subject, effects);
        true
    }

    /// The machine named `name` for a move of `task` its agent proposes, or why it is refused.
    pub fn move_proposable(&self, task: TaskId, name: &str, why: &str, now: u64) -> Result<WorkerId, String> {
        if self.move_asks.recent.iter().filter(|at| crate::sessions::within_hour(**at, now)).count()
            >= PROPOSALS_PER_HOUR
        {
            return Err(format!("{PROPOSALS_PER_HOUR} proposals in the last hour: wait"));
        }
        if crate::capture::plain(why, crate::setting_ask::MAX_WHY).is_empty() {
            return Err("say why, in one line".into());
        }
        let name = name.trim_start_matches('%');
        let to = self.worker_named(name).ok_or_else(|| format!("no machine named {name}: `machines` lists them"))?.id;
        if self.handing(task).is_some() {
            return Err("it is handed over already".into());
        }
        self.move_ready(task, to).map(|_| to)
    }

    /// One a task: a newer one takes its place, the same again changes nothing. A refused one counts too.
    pub(super) fn move_propose(&mut self, task: TaskId, name: &str, why: &str, now: u64) {
        let to = self.move_proposable(task, name, why, now);
        let asks = &mut self.move_asks;
        asks.recent.retain(|at| crate::sessions::within_hour(*at, now));
        if asks.recent.len() < PROPOSALS_PER_HOUR {
            asks.recent.push(now);
        }
        let Ok(to) = to else { return };
        let why = crate::capture::plain(why, crate::setting_ask::MAX_WHY);
        if asks.pending.iter().any(|ask| (ask.task, ask.to, &ask.why) == (task, to, &why)) {
            return;
        }
        asks.revisions = asks.revisions.saturating_add(1);
        asks.pending.retain(|ask| ask.task != task);
        asks.pending.push(MoveAsk { task, to, why, revision: asks.revisions });
    }

    /// The user's click on the card on show: Move is as their own *Move to…*.
    pub(super) fn move_answer(&mut self, revision: u32, go: bool, effects: &mut Vec<Effect>) {
        let ask = self.move_asks.pending.iter().find(|ask| ask.revision == revision).cloned();
        let Some(ask) = ask.filter(|ask| self.foot_on_show(ask.task)) else { return };
        // One that cannot go now stays, to be answered once it can.
        if !go || self.task_move(ask.task, ask.to, effects) {
            self.move_asks.pending.retain(|ask| ask.revision != revision);
            self.end_snooze(&Subject::Task(ask.task));
        }
    }

    /// What task `task`'s agent proposes: the machine's name, and whether it can go now.
    pub fn move_ask(&self, task: TaskId) -> Option<(&MoveAsk, &str, Result<String, String>)> {
        let ask = self.move_asks.pending.iter().find(|ask| ask.task == task)?;
        let to = self.workers.iter().find(|w| w.id == ask.to)?;
        Some((ask, &to.name, self.move_ready(task, ask.to)))
    }

    /// A card leaves with its machine, or once its task moves, ends or goes on with another agent; one only
    /// picked, with nothing sent, may be taken back.
    pub(super) fn settle_move_asks(&mut self) {
        let mut asks = std::mem::take(&mut self.move_asks.pending);
        asks.retain(|ask| {
            let there = self.movers(ask.task).iter().any(|w| w.id == ask.to);
            let handed = self.handing(ask.task).is_some_and(|handing| handing.armed || handing.moves());
            there && !handed && !self.sending.iter().any(|m| m.task == ask.task)
        });
        self.move_asks.pending = asks;
    }

    pub(super) fn move_row(&mut self, subject: &Subject, to: &str, stage: MoveStage) {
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
        // Where its agent works: the worktree it moved into, else its folder (`agent_start`).
        let at = self.task_moved(id).map(String::from);
        let Some((dir, title)) = self.tasks.get(id).and_then(|t| Some((at.or(t.dir().cloned())?, t.title.clone())))
        else {
            self.move_failed(id, &name, "its folder is gone".into(), effects);
            return true;
        };
        // It is on its way, not the user's to look at. Its link says so too: a quit meanwhile leaves it here,
        // the user's again (`settle_links`).
        if self.tasks.get(id).is_some_and(|t| t.session.is_some()) {
            self.tasks.set_state(id, State::Running);
            self.tasks.followed(id, State::Running);
        }
        self.move_row(&Subject::Task(id), &name, MoveStage::Sending);
        effects.push(Effect::WorkSend { task: id, worker, alias, dir, name: title });
        true
    }

    /// The shell's word: its work is all there, or why not.
    pub(super) fn work_sent(&mut self, id: TaskId, sent: Result<Moved, String>, effects: &mut Vec<Effect>) {
        let Some(at) = self.sending.iter().position(|m| m.task == id) else {
            // Refused after a quit: its job alone tells of the move, its session here is not known any more.
            let job = self.tasks.get(id).and_then(|t| t.job.as_ref()).filter(|job| job.work.is_some());
            let name = job.and_then(|job| self.workers.iter().find(|w| w.id == job.worker)).map(|w| w.name.clone());
            if let (Some(name), Err(why)) = (name, sent) {
                self.tasks.set_machine(id, None);
                self.tasks.set_alias(id, None);
                self.move_failed(id, &name, why, effects);
            }
            return;
        };
        let Sending { worker, name, alias, stage, .. } = self.sending[at].clone();
        // Not this one's word: its agent has not ended, or it is there already.
        if stage == Stage::Ending || (sent.is_ok() && stage != Stage::Sending) {
            return;
        }
        // Changed meanwhile (done, its machine removed): it stays.
        let sent = sent.and_then(|moved| self.move_fits(id, worker).map(|_| moved));
        let moved = match sent {
            Ok(moved) => moved,
            Err(why) => return self.move_failed(id, &name, why, effects),
        };
        let session = self.tasks.get(id).and_then(|t| t.session.clone());
        self.sending[at].stage = Stage::Starting(moved, session);
        self.tasks.set_machine(id, Some(worker));
        self.tasks.set_alias(id, Some(alias));
        self.continuing.retain(|task| *task != id);
        self.continuing.push(id);
        self.continue_start(id, effects);
    }

    /// Its conversation there runs: the worker is asked to start, and may refuse its work yet.
    pub(super) fn move_started(&mut self, id: TaskId) {
        if let Some(m) = self.sending.iter_mut().find(|m| m.task == id)
            && let Stage::Starting(moved, session) = &mut m.stage
        {
            m.stage = Stage::Landing(moved.clone(), session.take());
        }
    }

    /// What the shell keeps of its job: running, the worker has its work, and it is moved; none, it ended
    /// before the worker had it.
    pub(super) fn move_landed(&mut self, id: TaskId, job: Option<&crate::workers::Job>, effects: &mut Vec<Effect>) {
        let subject = Subject::Task(id);
        let landing = self.sending.iter().find(|m| m.task == id).and_then(|m| match &m.stage {
            Stage::Landing(moved, _) => Some((m.name.clone(), moved.commits, moved.files)),
            _ => None,
        });
        let branch = job.filter(|job| job.work.is_some()).and_then(|job| job.branch.clone());
        match (landing, job) {
            (Some((name, commits, files)), Some(job)) if job.stage == crate::workers::JobState::Running => {
                self.sending.retain(|m| m.task != id);
                self.move_row(&subject, &name, MoveStage::Moved { commits, files, branch });
            }
            (Some((name, ..)), None) => self.move_failed(id, &name, "stopped before it started there".into(), effects),
            _ => {
                if let (Some(branch), Some(chat)) = (branch, self.chat_mut(&subject)) {
                    chat.transcript.moved_branch(&branch);
                }
            }
        }
    }

    /// After each step: a move that can go no further ends, whatever stopped it (its task done or dismissed,
    /// its agent gone with no handoff saved, its machine removed, the flag off).
    pub(super) fn settle_moves(&mut self, effects: &mut Vec<Effect>) {
        if self.sending.is_empty() && !self.handing.iter().any(Handing::moves) {
            return;
        }
        let on = self.features.on(Feature::Workers);
        let over = |m: &Model, id: TaskId, paired: bool| match m.tasks.get(id) {
            _ if !on => Some("remote workers are off"),
            _ if !paired => Some("it is no longer paired"),
            Some(task) if task.undone() => None,
            _ => Some("its task ended"),
        };
        let mut ended = Vec::new();
        for m in &self.sending {
            let paired = self.workers.iter().any(|w| w.id == m.worker);
            let why = match &m.stage {
                stage if stage.leaving() || !paired => over(self, m.task, paired),
                Stage::Starting(..) if !self.agent_runs(&Subject::Task(m.task)) => Some("it did not start there"),
                _ => None,
            };
            ended.extend(why.map(|why| (m.task, m.name.clone(), why)));
        }
        for handing in self.handing.iter().filter(|handing| handing.moves()) {
            let live = self.chat(&Subject::Task(handing.task)).is_some_and(|chat| chat.transcript.live);
            let why = over(self, handing.task, self.mover(&handing.to.key).is_some());
            let why = why.or((!live).then_some("its agent ended before it saved a handoff"));
            ended.extend(why.map(|why| (handing.task, handing.to.name.clone(), why)));
        }
        for (id, name, why) in ended {
            self.move_failed(id, &name, why.into(), effects);
        }
    }

    /// It stays here, its session its own again, its messages waiting for the user's ↵.
    pub(super) fn move_failed(&mut self, id: TaskId, to: &str, why: String, effects: &mut Vec<Effect>) {
        let sending = self.sending.iter().position(|m| m.task == id).map(|at| self.sending.remove(at));
        self.handing.retain(|handing| handing.task != id);
        if let Some(Stage::Starting(_, session) | Stage::Landing(_, session)) = sending.map(|m| m.stage) {
            self.tasks.set_machine(id, None);
            self.tasks.set_alias(id, None);
            if let Some(task) = self.tasks.get_mut(id).filter(|_| session.is_some()) {
                task.session = session;
            }
        }
        self.move_stays(id);
        let subject = Subject::Task(id);
        self.hold_queue(&subject);
        effects.push(Effect::Notice { text: format!("Not moved to {to}: {why}") });
        self.move_row(&subject, to, MoveStage::Failed { why });
    }

    /// With no agent of its own at work, it is the user's to look at: not one they ended.
    fn move_stays(&mut self, id: TaskId) {
        if self.tasks.get(id).is_some_and(|t| t.undone()) && !self.agent_runs(&Subject::Task(id)) {
            self.tasks.set_state(id, State::NeedsYou);
        }
        self.tasks.followed(id, State::NeedsYou);
    }

    /// The user's Stop, or another pick: no more of the move, and its row says so. Once the worker is asked
    /// to start, its answer settles it (`move_landed`).
    pub(super) fn move_drop(&mut self, id: TaskId) {
        let asked = self.handing(id).filter(|handing| handing.moves()).map(|h| h.to.name.clone());
        let sending = self.sending.iter().find(|m| m.task == id && m.stage.leaving()).map(|m| m.name.clone());
        if sending.is_some() {
            self.sending.retain(|m| m.task != id);
            self.move_stays(id);
        }
        self.handing.retain(|handing| handing.task != id || !handing.moves());
        if let Some(name) = asked.or(sending) {
            self.move_row(&Subject::Task(id), &name, MoveStage::Failed { why: "stopped".into() });
        }
    }

    /// The work the shell's `Start` names: its job's id and the commit, all there.
    pub fn work_of(&self, id: TaskId) -> Option<&Moved> {
        self.sending.iter().find(|m| m.task == id).and_then(|m| match &m.stage {
            Stage::Starting(moved, _) => Some(moved),
            _ => None,
        })
    }

    /// The machine task `id` moves to, from the user's Move until it is there or the move fails.
    pub(super) fn moving_to(&self, id: TaskId) -> Option<WorkerId> {
        let sending = self.sending.iter().find(|m| m.task == id).map(|m| m.worker);
        // Only picked, nothing sent: not moving yet.
        let asked = || self.handing(id).filter(|handing| handing.armed).and_then(|h| self.mover(&h.to.key));
        sending.or_else(asked)
    }

    /// Whether its messages wait for the move.
    pub(super) fn move_holds(&self, id: TaskId) -> bool {
        self.sending.iter().any(|m| m.task == id && m.stage.leaving()) || self.returning.iter().any(|r| r.task == id)
    }

    /// Whether the shell still sends its work: a move stopped meanwhile sends no more.
    pub fn work_goes(&self, id: TaskId) -> bool {
        self.sending.iter().any(|m| m.task == id && m.stage == Stage::Sending)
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
pub(super) mod tests {
    use super::*;
    use crate::handoff::Given;
    use crate::model::chat::tests::{events, second, texts, two_live, typed};
    use crate::model::{Action, Origin};
    use crate::runner::RunnerId;
    use crate::transcript::{Entry, Event, Notice, Outcome};
    use crate::workers::{JobState, Link, Os, Work};

    pub(in crate::model) const ATLAS: WorkerId = WorkerId(9);

    /// Two live conversations, the shown one's task in a repository `atlas` shares.
    pub(in crate::model) fn live() -> (Model, Subject, TaskId) {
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
            gives: true,
            access: Default::default(),
            levels: true,
            raises: None,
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

    pub(in crate::model) fn rows(m: &Model, of: &Subject) -> Vec<MoveStage> {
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
        assert_eq!(rows(&m, &two), [MoveStage::Asking, MoveStage::Sending], "its worker may still refuse it");
        let started = Action::AgentStarted { task: two.clone(), session: None, at: 6 };
        m.update(started.sent_by(Origin::System));
        assert_eq!(m.work_of(id), None);
        let turn = vec![Event::TurnStarted, Event::TurnFinished { outcome: Outcome::Completed }];
        let effects = events(&mut m, &two, turn);
        assert_eq!(effects, [Effect::AgentSend { task: two.clone(), text: "and the docs".into() }]);
        // Its worker runs it: moved. The branch, once it says it.
        let went = |branch| MoveStage::Moved { commits: 2, files: 3, branch };
        for (stage, branch) in [(JobState::Sent, None), (JobState::Running, None), (JobState::Running, Some("fix"))] {
            m.update(Action::TaskJob { task: id, job: Some(job(stage, branch)) }.sent_by(Origin::System));
            let row = if stage == JobState::Sent { MoveStage::Sending } else { went(branch.map(String::from)) };
            assert_eq!(rows(&m, &two)[1], row);
        }
    }

    /// Its machine lists it from the user's Move on, not only once its work is there; a failed one leaves.
    #[test]
    fn a_moving_task_is_listed_under_its_machine() {
        let (mut m, two, id) = live();
        let there = |m: &Model| {
            let rows = m.tasks_there(ATLAS, 1);
            (
                rows.iter().map(|row| (row.id, row.fact.as_deref() == Some("moving here"))).collect(),
                m.machine_counts(ATLAS),
            )
        };
        let moving = (vec![(id, true)], Some("1 moving here".to_string()));
        assert_eq!(there(&m), (vec![], None));
        m.update(Action::TaskMove { task: id, to: ATLAS });
        assert_eq!(there(&m), moving, "its agent saves a handoff");
        m.open_section(crate::model::Section::Machines, &mut Vec::new());
        m.update(Action::MachineOpen { worker: ATLAS });
        assert!(m.task_listed(id), "its menu opens there");
        handoff(&mut m, &two);
        assert_eq!(there(&m), moving, "its agent ends");
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert_eq!(there(&m), moving, "its work goes");
        m.update(Action::WorkSent { task: id, sent: Ok(moved()) }.sent_by(Origin::System));
        assert_eq!(there(&m).0, [(id, false)], "there");
        // One stopped before it went is this Mac's alone again.
        let (mut m, _, id) = live();
        m.update(Action::TaskMove { task: id, to: ATLAS });
        assert_eq!(there(&m).0, [(id, true)]);
        m.move_drop(id);
        assert_eq!(there(&m), (vec![], None));
    }

    pub(in crate::model) fn job(stage: JobState, branch: Option<&str>) -> crate::workers::Job {
        crate::workers::Job {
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
            own: None,
            access: None,
            branch: branch.map(String::from),
            stage,
            stopped: false,
        }
    }

    /// Its work on its way: its agent handed off and ended.
    fn sending() -> (Model, Subject, TaskId, Vec<Effect>) {
        let (mut m, two, id) = live();
        let session = of_session();
        if let Some(task) = m.tasks.get_mut(id) {
            task.session = Some(session);
        }
        m.update(Action::TaskMove { task: id, to: ATLAS });
        handoff(&mut m, &two);
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(sends(&effects) && m.work_goes(id), "{effects:?}");
        (m, two, id, effects)
    }

    fn of_session() -> crate::sessions::Link {
        crate::sessions::Link { runner: "claude".into(), id: "s1".into(), state: None }
    }

    fn failed(m: &Model, of: &Subject) -> String {
        match rows(m, of).last() {
            Some(MoveStage::Failed { why }) => why.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// Its reply waits in line for room: the handoff is asked for at once all the same.
    #[test]
    fn a_move_waits_for_no_room() {
        let (mut m, two, id) = live();
        let queued = m.queued("go on".into(), Vec::new());
        m.queue_mut(&two).unwrap().push(queued);
        m.chat_mut(&two).unwrap().lined = true;
        assert!(asked(&m.update(Action::TaskMove { task: id, to: ATLAS })));
        assert!(m.chat(&two).is_some_and(|chat| !chat.lined));
    }

    /// Refused once its worker is asked to start: here again, its session its own.
    #[test]
    fn work_its_worker_refuses_brings_the_task_back_with_its_session() {
        let (mut m, two, id, _) = sending();
        let session = |m: &Model| m.tasks.get(id).and_then(|t| t.session.as_ref()).map(|s| s.id.clone());
        assert_eq!(m.tasks.get(id).map(|t| t.state), Some(State::Running));
        m.update(Action::WorkSent { task: id, sent: Ok(moved()) }.sent_by(Origin::System));
        m.update(Action::AgentStarted { task: two.clone(), session: None, at: 6 }.sent_by(Origin::System));
        let refused = Action::WorkSent { task: id, sent: Err("no room".into()) };
        m.update(refused.sent_by(Origin::System));
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert_eq!((failed(&m, &two).as_str(), session(&m).as_deref()), ("no room", Some("s1")));
        let task = m.tasks.get(id).unwrap();
        assert_eq!((task.machine, &task.alias, task.state), (None, &None, State::NeedsYou));
        // After a quit its job alone tells of it.
        let (mut m, two, id, _) = sending();
        m.sending.clear();
        m.tasks.set_machine(id, Some(ATLAS));
        m.tasks.set_job(id, Some(job(JobState::Sent, None)));
        m.update(Action::WorkSent { task: id, sent: Err("no room".into()) }.sent_by(Origin::System));
        assert_eq!((failed(&m, &two).as_str(), m.tasks.get(id).and_then(|t| t.machine)), ("no room", None));
    }

    /// Whatever ends it on its way ends the move too: the shell sends no more, and an ended task stays ended.
    #[test]
    fn a_move_ends_with_its_task_its_machine_or_the_flag() {
        let (mut m, two, id, _) = sending();
        m.update(Action::TaskStop { id: two.clone() });
        assert_eq!((failed(&m, &two).as_str(), m.work_goes(id)), ("stopped", false));
        assert_eq!(m.tasks.get(id).map(|t| t.state), Some(State::NeedsYou));
        let (mut m, _, id, _) = sending();
        m.tasks.set_state(id, State::Done);
        m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert_eq!((m.work_goes(id), m.tasks.get(id).map(|t| t.state)), (false, Some(State::Done)));
        let (mut m, two, id, _) = sending();
        m.workers.clear();
        m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert_eq!((failed(&m, &two).as_str(), m.work_goes(id)), ("it is no longer paired", false));
        // Asked for its handoff, its agent ends without one.
        let (mut m, two, id) = live();
        m.update(Action::TaskMove { task: id, to: ATLAS });
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        assert!(failed(&m, &two).contains("handoff") && m.handing(id).is_none());
    }

    /// Its agent works in a worktree it moved into: that is what goes. A stopped one cannot hand over.
    #[test]
    fn the_checkout_its_agent_works_in_goes() {
        let (mut m, two, id) = live();
        let path = "/code/app-fix".to_string();
        let tree = crate::repos::Worktree { name: "app-fix".into(), path: path.clone(), branch: None, locked: false };
        m.repos[0].worktrees = vec![tree];
        if let Some(task) = m.tasks.get_mut(id) {
            task.worktree = Some(path);
        }
        m.update(Action::TaskMove { task: id, to: ATLAS });
        handoff(&mut m, &two);
        let effects = m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let dir =
            effects.iter().find_map(|e| if let Effect::WorkSend { dir, .. } = e { Some(dir.as_str()) } else { None });
        assert_eq!(dir, Some("/code/app-fix"));
        let (mut m, two, id) = live();
        if let Some(task) = m.tasks.get_mut(id) {
            task.session = Some(of_session());
        }
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let effects = m.update(Action::TaskMove { task: id, to: ATLAS });
        assert!(matches!(&effects[..], [Effect::Notice { text }] if text.contains("resume it first")), "{effects:?}");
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
        assert!(why(&|w| w.moves = false).contains("older Taloplex"));
        assert!(why(&|w| w.aliases = vec!["web".into()]).contains("app"));
        assert!(why(&|w| w.runners = vec![RunnerId::Codex]).contains("claude"));
        assert!(why(&|w| w.link = Link::Lost { since: 0 }).contains("atlas"));
        let effects = m.update(Action::TaskMove { task: id, to: ATLAS }.sent_by(Origin::Socket));
        assert!(effects.is_empty(), "the user's alone");
    }

    /// Its agent only proposes: the card waits, the user's Move alone moves it, at the card they were shown.
    #[test]
    fn an_agent_proposes_a_move_and_only_the_users_click_moves_it() {
        let (mut m, two, id) = live();
        assert_eq!(m.move_proposable(id, "%Atlas", "x", 0), Ok(ATLAS));
        assert!(m.move_proposable(id, "nope", "x", 0).is_err_and(|why| why.contains("nope")));
        let propose = |m: &mut Model, why: &str, now| {
            m.update(
                Action::MovePropose { task: id, machine: "atlas".into(), why: why.into(), now }.sent_by(Origin::Socket),
            )
        };
        assert!(propose(&mut m, "a long build", 1).is_empty() && rows(&m, &two).is_empty(), "nothing moves");
        let card = crate::chat_page::foot_rows(&m, &two).pop().expect("a card");
        assert_eq!((card.asks.of, card.asks.id, card.asks.why.as_str()), ("move", 1, "a long build"));
        assert!(card.asks.ready && m.tasks.get(id).is_some_and(|t| t.asks), "it needs the user");
        let answer = |m: &mut Model, revision, go, by| m.update(Action::MoveAnswer { revision, go }.sent_by(by));
        assert!(!asked(&answer(&mut m, 1, true, Origin::Socket)), "never an agent's");
        propose(&mut m, "and a quieter Mac", 2);
        assert!(!asked(&answer(&mut m, 1, true, Origin::User)), "a newer one took its place");
        answer(&mut m, 2, false, Origin::User);
        assert!(m.move_ask(id).is_none() && rows(&m, &two).is_empty(), "stays");
        propose(&mut m, "again", 3);
        m.workers[0].moves = false;
        assert!(crate::chat_page::foot_rows(&m, &two).pop().is_some_and(|c| !c.asks.ready), "dimmed, saying why");
        answer(&mut m, 3, true, Origin::User);
        assert!(m.move_ask(id).is_some(), "refused, it waits");
        m.workers[0].moves = true;
        assert!(asked(&answer(&mut m, 3, true, Origin::User)));
        assert_eq!(rows(&m, &two), [MoveStage::Asking]);
        assert!(m.move_ask(id).is_none() && m.move_proposable(id, "atlas", "x", 4).is_err());
        let (mut m, _, id) = live();
        for n in 0..9 {
            // A refused one counts too.
            let machine = if n % 2 == 0 { "atlas" } else { "nope" }.to_string();
            m.update(Action::MovePropose { task: id, machine, why: n.to_string(), now: n });
        }
        assert_eq!(m.move_ask(id).map(|(ask, ..)| ask.revision), Some(3), "six an hour");
        assert!(m.move_proposable(id, "atlas", "x", 9).is_err_and(|why| why.contains("hour")));
    }

    /// The card says what a click would: its agent gone or in a terminal, no Move. An answer ends a snooze, and
    /// an agent only picked, then taken back, leaves the card.
    #[test]
    fn a_proposed_moves_card_offers_only_what_can_go() {
        let propose = |m: &mut Model, id, why: &str| {
            m.update(Action::MovePropose { task: id, machine: "atlas".into(), why: why.into(), now: 1 });
        };
        let (mut m, two, id) = live();
        assert!(m.move_proposable(id, "atlas", " ", 1).is_err_and(|why| why.contains("why")));
        propose(&mut m, id, "a long build");
        if let Some(task) = m.tasks.get_mut(id) {
            task.session = Some(of_session());
        }
        m.update(Action::AgentExited { task: two.clone() }.sent_by(Origin::System));
        let card = crate::chat_page::foot_rows(&m, &two).pop().expect("a card");
        assert!(!card.asks.ready && card.asks.advice.contains("resume it first"), "{card:?}");
        assert!(m.tasks.get(id).is_some_and(|t| !t.asks));
        assert!(m.move_proposable(id, "atlas", "x", 1).is_err_and(|why| why.contains("resume it first")));
        let (mut m, two, id) = live();
        propose(&mut m, id, "a long build");
        let to = Handover { key: "bob".into(), tag: String::new(), name: "bob".into(), colour: None };
        m.handing.push(Handing { task: id, to, armed: false, from: 0, asked: None, again: false });
        m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        m.handing.clear();
        assert!(m.move_ask(id).is_some(), "only picked");
        m.update(Action::TaskSnooze { id, until: 99 }.sent_by(Origin::User));
        let snoozed = |m: &Model| m.tasks.get(id).is_some_and(|t| t.snoozed_until().is_some());
        assert!(snoozed(&m));
        m.update(Action::TaskTalk { id });
        let revision = m.move_ask(id).unwrap().0.revision;
        m.update(Action::MoveAnswer { revision, go: false }.sent_by(Origin::User));
        assert!(!snoozed(&m) && m.move_ask(id).is_none() && rows(&m, &two).is_empty());
    }

    /// Another task's move ends, so this one's card can go: it needs the user in the same step.
    #[test]
    fn a_card_is_the_users_as_soon_as_its_machine_is_free() {
        let (mut m, _, id) = live();
        let other = m.tasks.all().map(|t| t.id).find(|t| *t != id).unwrap();
        let (name, alias) = ("atlas".into(), "app".into());
        m.sending.push(Sending { task: other, worker: ATLAS, name, alias, stage: Stage::Sending });
        m.move_asks.pending.push(MoveAsk { task: id, to: ATLAS, why: "x".into(), revision: 1 });
        m.update(Action::Tick { now: 9 }.sent_by(Origin::System));
        assert!(m.tasks.get(id).is_some_and(|t| !t.asks), "another is moving there");
        m.tasks.set_state(other, State::Done);
        m.update(Action::Tick { now: 10 }.sent_by(Origin::System));
        assert!(m.tasks.get(id).is_some_and(|t| t.asks));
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
            assert!(m.row_menu_why(at).is_some_and(|why| why.contains("older Taloplex")));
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
