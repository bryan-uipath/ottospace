//! A task run on a worker (`docs/ai/remote-workers/plan.md` §7): `Remote`, the conversation's
//! `Process`, and the link's book of jobs, what each still has to send and what came back.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use ottospace_agents::{Answer, Event, Image, Input, MAX_DETAIL, MAX_TEXT, Process, Ticket, Untrusted};
use ottospace_core::activity::Station;
use ottospace_core::ask::{self, Choice, Question};
use ottospace_core::limits::{MAX_WINDOWS, Window};
use ottospace_core::tasks::TaskId;
use ottospace_core::transcript::{By, Outcome, Status, Text};
use ottospace_core::workers::{Job as Kept, JobState, WorkerId};
use ottospace_link::Key;
use ottospace_link::msg::{self, JobId, Rejection, ToWorker};
use ottospace_sessions::station;

/// The conversation's end of a job: what it sends goes to the link, which sends it on.
pub(crate) struct Remote {
    worker: WorkerId,
    job: JobId,
    events: Receiver<Event>,
    out: Sender<(JobId, Asked)>,
    reaped: Arc<AtomicBool>,
    op: AtomicU64,
}

/// What a conversation asks of its job: a message, or its answer to a card (by its number here).
enum Asked {
    Msg(ToWorker),
    Answer(u64, msg::Reply),
}

impl Remote {
    fn to(&self, msg: ToWorker) -> io::Result<()> {
        self.ask(Asked::Msg(msg))
    }

    fn ask(&self, asked: Asked) -> io::Result<()> {
        self.out.send((self.job.clone(), asked)).map_err(|_| io::Error::other("the link is gone"))
    }
}

impl Process for Remote {
    fn send(&self, input: Input) -> io::Result<()> {
        let job = self.job.clone();
        match input {
            Input::Send { text, images } => {
                let op = self.op.fetch_add(1, Ordering::Relaxed);
                parts(&job, op, &images).try_for_each(|part| self.to(part))?;
                self.to(ToWorker::Send { job, op, text })
            }
            Input::Interrupt => self.to(ToWorker::Interrupt { job }),
            Input::ReadLimits => self.to(ToWorker::ReadLimits { job }),
            Input::Answer { ticket, answer } => {
                let n = ticket.relayed_id().ok_or_else(|| io::Error::other("not a worker's request"))?;
                self.ask(Asked::Answer(n, reply_of(answer)))
            }
            _ => Err(io::Error::new(io::ErrorKind::Unsupported, "not on a worker yet")),
        }
    }

    fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    fn stop(&mut self) {
        let _ = self.to(ToWorker::Stop { job: self.job.clone() });
    }

    fn kill(&mut self) -> io::Result<()> {
        self.to(ToWorker::Stop { job: self.job.clone() })
    }

    fn reaped(&self) -> bool {
        self.reaped.load(Ordering::Relaxed)
    }

    fn machine(&self) -> Option<WorkerId> {
        Some(self.worker)
    }
}

/// `images` as the link carries them, before message `op`.
fn parts(job: &JobId, op: u64, images: &[Image]) -> impl Iterator<Item = ToWorker> {
    images.iter().flat_map(move |image| {
        (0..image.bytes.len().div_ceil(msg::PART) as u32).map(move |n| {
            let (data, last) = ottospace_moves::take::part(&image.bytes, n);
            ToWorker::Image { job: job.clone(), op, data, last }
        })
    })
}

/// Leaves `msgs` without images, for a worker that would end the session at one: a message of images alone goes
/// nowhere. Whether there were any.
fn worded(msgs: &mut Vec<ToWorker>) -> bool {
    let any = msgs.iter().any(|m| matches!(m, ToWorker::Image { .. }));
    if any {
        msgs.retain(|m| match m {
            ToWorker::Send { text, .. } => !text.is_empty(),
            m => !matches!(m, ToWorker::Image { .. }),
        });
    }
    any
}

/// The link's end of a job. `start`: its `Start`, sent at once and again at each connection
/// until answered (the worker's journal makes a retry safe), after `first`, its images. `queued`: what waits for the
/// worker's link. `kept`: the `Send`s written, again at each connection (the worker applies an
/// `op` once). `stopping`: Stop pressed, said again at each connection until it ends. `asks`: the
/// worker's requests shown here as cards. `rev`: the worker's policy revision, for answers.
/// `link`: its connections counted. `held`: connected again, its answers wait for the worker's list.
/// `again`: connected again, what it may have missed not yet said again. `record`: what its task
/// keeps. `misses`: the worker's job lists in a row without it, once it ran.
struct Job {
    worker: WorkerId,
    task: TaskId,
    record: Kept,
    misses: u8,
    tx: Sender<Event>,
    reaped: Arc<AtomicBool>,
    first: Vec<ToWorker>,
    start: ToWorker,
    sent: bool,
    answered: bool,
    seq: u64,
    queued: Vec<ToWorker>,
    kept: Vec<ToWorker>,
    stopping: bool,
    asks: Vec<Ask>,
    shown: u64,
    rev: u64,
    link: u64,
    held: bool,
    again: bool,
}

/// A worker's pending request, a card here (`n`: its number here). `answer`: ours, and the
/// connection it went out on (`None`: not yet): said again only if the worker, connected again,
/// still lists it.
struct Ask {
    n: u64,
    ticket: msg::Ticket,
    digest: Key,
    answer: Option<(msg::Answer, Option<u64>)>,
}

/// The jobs on workers, and what their conversations asked to send.
pub(crate) struct Jobs {
    jobs: HashMap<JobId, Job>,
    out: Sender<(JobId, Asked)>,
    asked: Receiver<(JobId, Asked)>,
    /// Each task's job as it is to be kept now (`Action::TaskJob`), for the shell to tell the core.
    changes: Vec<(TaskId, Option<Kept>)>,
    /// Changes taken, not yet on disk (`saved`): no `Start` is written meanwhile, so a quit never
    /// leaves a job the worker has kept as unsent.
    saving: bool,
    /// The tasks whose captures are still being written: no `Start` of theirs is until then.
    waits: HashSet<TaskId>,
    /// Each worker's `Hello.version`, as it last connected.
    versions: HashMap<WorkerId, u32>,
    /// The moves whose work its worker refused at its `Start`, and why.
    pub(crate) unmoved: Vec<(TaskId, String)>,
}

impl Default for Jobs {
    fn default() -> Self {
        let (out, asked) = channel();
        Self {
            jobs: HashMap::new(),
            out,
            asked,
            changes: Vec::new(),
            saving: false,
            waits: HashSet::new(),
            versions: HashMap::new(),
            unmoved: Vec::new(),
        }
    }
}

const UNSEEN: &str =
    "Its images stay on this Mac: the worker is an older one. Update it (Set up again…, for a machine of a provider).";

/// The worker's job lists in a row that may lack a job it ran before this Mac asks it again: the
/// first after a connection may come before what it replays.
const MISSES: u8 = 2;

/// Its record's state now; a change is the task's to keep.
fn set(j: &mut Job, state: JobState, changes: &mut Vec<(TaskId, Option<Kept>)>) {
    if j.record.stage != state {
        j.record.stage = state;
        changes.push((j.task, Some(j.record.clone())));
    }
}

impl Jobs {
    /// A task's job, new or kept (after a quit): its `Start` queued unless the worker answered it,
    /// its conversation's `Remote` returned.
    pub(crate) fn start(&mut self, worker: WorkerId, task: TaskId, record: Kept) -> Remote {
        let job = JobId(record.id.clone());
        let rev = record.policy_rev;
        let start = ToWorker::Start {
            job: job.clone(),
            runner: record.runner.clone(),
            model: record.model.clone(),
            alias: record.alias.clone(),
            // An older worker refuses it: a stricter one is never dropped.
            mode: record.access.map(|a| a.id().into()),
            prompt: record.prompt.clone(),
            policy_rev: rev,
            effort: record.effort.clone(),
            told: record.told.clone(),
            work: record.work.clone().map(|w| msg::Work { name: w.name, commit: w.commit, head: w.head }),
            own: record.own.clone(),
        };
        let (sent, answered) = (record.stage != JobState::Unsent, record.stage == JobState::Running);
        self.changes.push((task, Some(record.clone())));
        let (tx, events) = channel();
        let reaped = Arc::new(AtomicBool::new(false));
        let entry = Job {
            worker,
            task,
            record,
            misses: 0,
            tx,
            reaped: reaped.clone(),
            first: Vec::new(),
            start,
            sent,
            answered,
            seq: 0,
            queued: Vec::new(),
            kept: Vec::new(),
            stopping: false,
            asks: Vec::new(),
            shown: 0,
            rev,
            link: 0,
            held: false,
            again: false,
        };
        self.jobs.insert(job.clone(), entry);
        // Ops count up from now: after a quit, above those the worker had (it takes each once).
        Remote { worker, job, events, out: self.out.clone(), reaped, op: AtomicU64::new(crate::now_ms()) }
    }

    /// The images of `job`'s prompt: none once its worker has it.
    pub(crate) fn picture(&mut self, job: &JobId, images: &[Image]) {
        if let Some(j) = self.jobs.get_mut(job).filter(|j| !j.answered) {
            j.first = parts(job, 0, images).collect();
        }
    }

    /// Task `id`'s captures are being written (`on`), or are.
    pub(crate) fn wait(&mut self, id: TaskId, on: bool) {
        match on {
            true => self.waits.insert(id),
            false => self.waits.remove(&id),
        };
    }

    pub(crate) fn waits(&self, id: TaskId) -> bool {
        self.waits.contains(&id)
    }

    /// Whether task `id` has a job here its worker cannot have, and no moved work's: its agent was told already.
    pub(crate) fn unsent(&self, id: TaskId) -> bool {
        self.jobs.values().any(|j| j.task == id && j.record.stage == JobState::Unsent && j.record.work.is_none())
    }

    /// Task `id`'s captures, for its job not sent yet: `text` after its prompt, `images` with it, `left` said.
    pub(crate) fn captured(&mut self, id: TaskId, text: &str, images: &[Image], left: &[String]) {
        let mine = |(_, j): &(&JobId, &mut Job)| j.task == id && j.record.stage == JobState::Unsent;
        let Some((job, j)) = self.jobs.iter_mut().find(mine) else { return };
        j.record.prompt.push_str(text);
        if let ToWorker::Start { prompt, .. } = &mut j.start {
            prompt.push_str(text);
        }
        j.first = parts(job, 0, images).collect();
        self.changes.push((id, Some(j.record.clone())));
        if !left.is_empty() {
            drop(j.tx.send(Event::Note { text: note(&format!("Not sent to the worker: {}.", left.join("; "))) }));
        }
    }

    /// What each task is to keep of its job, since last asked; `saved` once on disk.
    pub(crate) fn take_changes(&mut self) -> Vec<(TaskId, Option<Kept>)> {
        self.saving |= !self.changes.is_empty();
        std::mem::take(&mut self.changes)
    }

    /// The changes taken are on disk: a `Start` may be written.
    pub(crate) fn saved(&mut self) {
        self.saving = false;
    }

    /// The user's *Run here* (`Effect::WorkerJobDrop`): its job dropped unsent, its conversation
    /// here ended; the core starts it on this Mac.
    pub(crate) fn drop_task(&mut self, task: TaskId) {
        let found = self.jobs.iter().find(|(_, j)| j.task == task && !j.sent).map(|(job, _)| job.clone());
        if let Some(job) = found {
            self.note(&job, "Runs on this Mac instead.");
            self.end(&job, None);
        }
    }

    /// `worker`'s job list (`Vitals`): a job it ran, missing from `MISSES` lists in a row with
    /// nothing heard of it between (the worker restarted), has its `Start` sent again. The
    /// worker's journal answers it (ended: `Exited`), or, without a record, runs it once; a
    /// refusal offers Run here. The list names only live jobs, so a missing one may have ended.
    pub(crate) fn vitals(&mut self, worker: WorkerId, running: &[JobId]) {
        for (job, j) in self.jobs.iter_mut().filter(|(_, j)| j.worker == worker && j.answered) {
            j.misses = if running.contains(job) { 0 } else { j.misses + 1 };
            if j.misses >= MISSES {
                (j.answered, j.sent, j.misses) = (false, false, 0);
            }
        }
    }

    /// A note of ours in `job`'s conversation: what the worker is not told.
    pub(crate) fn note(&self, job: &JobId, text: &str) {
        if let Some(j) = self.jobs.get(job) {
            drop(j.tx.send(Event::Note { text: note(text) }));
        }
    }

    /// The same in each of `worker`'s jobs' conversations, one it has not answered too.
    pub(crate) fn note_all(&self, worker: WorkerId, text: &str) {
        for (job, _) in self.jobs.iter().filter(|(_, j)| j.worker == worker) {
            self.note(job, text);
        }
    }

    /// What the conversations asked, queued on their jobs. A Stop before the worker had its
    /// `Start` ends the job here: the worker never runs it.
    pub(crate) fn take_asked(&mut self) {
        while let Ok((job, asked)) = self.asked.try_recv() {
            let Some(j) = self.jobs.get_mut(&job) else { continue };
            let msg = match asked {
                Asked::Msg(msg) => msg,
                // Bound to the request as the worker sent it; one answer each.
                Asked::Answer(n, answer) => {
                    let Some(a) = j.asks.iter_mut().find(|a| a.n == n && a.answer.is_none()) else { continue };
                    let (ticket, digest, policy_rev) = (a.ticket, a.digest, j.rev);
                    let answer = msg::Answer { job: job.clone(), ticket, digest, policy_rev, answer };
                    a.answer = Some((answer, None));
                    continue;
                }
            };
            if matches!(msg, ToWorker::Stop { .. }) {
                if !j.sent {
                    drop(j.tx.send(Event::Note { text: note("Stopped before its worker had it.") }));
                    self.end(&job, None);
                    continue;
                }
                j.stopping = true;
                // Kept: never taken up again after a quit.
                j.record.stopped = true;
                self.changes.push((j.task, Some(j.record.clone())));
            }
            j.queued.push(msg);
        }
    }

    /// What `worker` should be sent now, its link up: a new job's `Start`, then what its
    /// conversation asked. On `connected`, each unanswered `Start` again, its `Send`s again and a
    /// pressed Stop again; the worker replays what was not acked by itself.
    pub(crate) fn outgoing(&mut self, worker: WorkerId, connected: bool) -> Vec<ToWorker> {
        let mut out = Vec::new();
        // Changes not yet taken are not on disk either.
        let saving = self.saving || !self.changes.is_empty();
        let version = self.version(worker);
        let waits = &self.waits;
        for (job, j) in self.jobs.iter_mut().filter(|(_, j)| j.worker == worker) {
            j.link += u64::from(connected);
            j.held |= connected;
            j.again |= connected;
            if j.record.stage == JobState::Unsent && waits.contains(&j.task) {
                continue;
            }
            if !j.answered && (j.again || !j.sent) {
                // Kept as sent before it is: written once that is on disk, at a later call.
                if j.record.stage == JobState::Unsent {
                    untold(j, version);
                    set(j, JobState::Sent, &mut self.changes);
                    continue;
                }
                if saving {
                    continue;
                }
                // Kept as sent to a newer worker, which may have it: this one would journal another job.
                let tells = j.record.effort.is_some() || j.record.told.is_some();
                if (tells && version < msg::TELLS) || (j.record.own.is_some() && version < msg::OWNS) {
                    if connected {
                        let text =
                            "Waiting: the worker now runs an older Taloplex than this task was sent to. Update it.";
                        drop(j.tx.send(Event::Note { text: note(text) }));
                    }
                    continue;
                }
                if version < msg::SEES && !std::mem::take(&mut j.first).is_empty() {
                    drop(j.tx.send(Event::Note { text: note(UNSEEN) }));
                }
                out.extend(j.first.iter().cloned());
                out.push(j.start.clone());
            }
            j.sent = true;
            if version < msg::SEES && worded(&mut j.kept) {
                drop(j.tx.send(Event::Note { text: note(UNSEEN) }));
            }
            if std::mem::take(&mut j.again) {
                out.extend(j.kept.iter().cloned());
                if j.stopping && !j.queued.iter().any(|m| matches!(m, ToWorker::Stop { .. })) {
                    out.push(ToWorker::Stop { job: job.clone() });
                }
            }
            // Before its answer it may not be there yet (its worktree is made first): only a Stop goes.
            let (now, later) = std::mem::take(&mut j.queued)
                .into_iter()
                .partition(|m| j.answered || matches!(m, ToWorker::Stop { .. }));
            j.queued = later;
            let mut now: Vec<ToWorker> = now;
            if version < msg::SEES && worded(&mut now) {
                drop(j.tx.send(Event::Note { text: note(UNSEEN) }));
            }
            for msg in now {
                // An older worker would end the session at it.
                if matches!(msg, ToWorker::ReadLimits { .. }) && version < msg::LIMITS {
                    continue;
                }
                if matches!(msg, ToWorker::Send { .. } | ToWorker::Image { .. }) {
                    j.kept.push(msg.clone());
                }
                out.push(msg);
            }
            // Answers go on a link whose list of requests came: one may have closed while away.
            if !j.held {
                for (answer, on) in j.asks.iter_mut().filter_map(|a| a.answer.as_mut()).filter(|(_, on)| on.is_none()) {
                    out.push(ToWorker::Answer(answer.clone()));
                    *on = Some(j.link);
                }
            }
        }
        out
    }

    /// The task whose job on `worker` `job` is.
    pub(crate) fn task(&self, worker: WorkerId, job: &JobId) -> Option<TaskId> {
        self.jobs.get(job).filter(|j| j.worker == worker).map(|j| j.task)
    }

    /// `worker`'s `Hello.version`, as it last connected.
    pub(crate) fn version(&self, worker: WorkerId) -> u32 {
        self.versions.get(&worker).copied().unwrap_or(0)
    }

    /// `worker`'s policy revision now, from its `Hello`: what an answer is bound to; and its version.
    pub(crate) fn hello(&mut self, worker: WorkerId, rev: u64, version: u32) {
        self.versions.insert(worker, version);
        self.jobs.values_mut().filter(|j| j.worker == worker).for_each(|j| j.rev = rev);
    }

    /// The answered jobs on `worker`, for its `Renew`.
    pub(crate) fn of(&self, worker: WorkerId) -> Vec<JobId> {
        let answered = self.jobs.iter().filter(|(_, j)| j.worker == worker && j.answered);
        answered.map(|(job, _)| job.clone()).collect()
    }

    /// What `worker` said of `job`: its events to the conversation, and what to send back (an
    /// `Ack`). Another worker's job, or one not known, is not its to speak of.
    pub(crate) fn heard(&mut self, worker: WorkerId, msg: msg::ToMain) -> Vec<ToWorker> {
        use msg::ToMain as M;
        let job = match &msg {
            M::Accepted { job } | M::Rejected { job, .. } | M::Ev { job, .. } | M::Exited { job, .. } => job.clone(),
            M::Pending { job, .. }
            | M::Snapshot { job, .. }
            | M::Gap { job, .. }
            | M::Survivors { job, .. }
            | M::Limits { job, .. }
            | M::Seen { job, .. }
            | M::Landed { job, .. } => job.clone(),
            M::Hello(_)
            | M::Vitals(_)
            | M::Artifacts { .. }
            | M::Trees { .. }
            | M::Has { .. }
            | M::Took { .. }
            | M::Work { .. }
            | M::Part { .. }
            | M::Kept { .. }
            // `proof`'s.
            | M::Evidence { .. }
            | M::EvidencePart { .. }
            // `query`'s.
            | M::Query { .. } => return Vec::new(),
        };
        let Some(j) = self.jobs.get_mut(&job).filter(|j| j.worker == worker) else { return Vec::new() };
        let say = |j: &Job, event: Event| drop(j.tx.send(event));
        if matches!(msg, M::Accepted { .. } | M::Ev { .. } | M::Exited { .. }) {
            j.misses = 0;
            j.first.clear();
            set(j, JobState::Running, &mut self.changes);
        }
        match msg {
            M::Accepted { .. } => j.answered = true,
            M::Seen { op, .. } => j.kept.retain(|m| !matches!(m, ToWorker::Image { op: of, .. } if *of == op)),
            // Drawn on its move's row; of a new task, its checkout there is free for another.
            M::Landed { branch, .. } => {
                if (j.record.work.is_some() || j.record.own.is_some())
                    && ottospace_core::repos::check_branch(&branch).is_ok()
                {
                    j.record.branch = Some(branch);
                    self.changes.push((j.task, Some(j.record.clone())));
                }
            }
            // Once it runs, a refusal is of an answer: the request stays the worker's to close.
            M::Rejected { .. } if j.answered => {
                let text = "The worker refused that answer: the request it named has changed or is gone.";
                say(j, Event::Note { text: note(text) });
            }
            // Its work goes no further: its task is here again (`Action::WorkSent`), said on its move's row.
            M::Rejected { reason, .. } if j.record.work.is_some() && j.record.stage != JobState::Running => {
                self.unmoved.push((j.task, refused(&reason)));
                self.end(&job, None);
            }
            M::Rejected { reason, .. } => {
                let text = format!("The worker refused it: {}. {RUN_HERE}", refused(&reason));
                say(j, Event::Note { text: note(&text) });
                self.end_as(&job, None, Some(JobState::Gone));
            }
            M::Ev { seq, event, .. } => {
                j.answered = true;
                if seq > j.seq {
                    j.seq = seq;
                    match event {
                        msg::Event::PermissionClosed { ticket } => closed(j, ticket),
                        event => event_of(event).into_iter().for_each(|event| say(j, event)),
                    }
                }
                return vec![ToWorker::Ack { job, seq }];
            }
            M::Pending { pending, .. } => return pending_now(j, &job, pending),
            M::Gap { .. } => say(j, Event::Note { text: note("Some of its output was lost while away.") }),
            // Its last reply, whole, in place of what the ring lost.
            M::Snapshot { last_turn, .. } if !last_turn.is_empty() => {
                say(j, Event::Text { text: Untrusted::carried(&last_turn, MAX_TEXT) });
            }
            M::Snapshot { .. } => {}
            M::Survivors { pids, .. } => {
                let text = format!("{} of its processes outlived it on the worker.", pids.len());
                say(j, Event::Note { text: note(&text) });
            }
            M::Limits { windows, whole, .. } => {
                let window = |w: msg::Window| Window::new(w.mins, w.used.into(), w.resets);
                let windows = windows.into_iter().filter_map(window).take(MAX_WINDOWS).collect();
                say(j, Event::Windows { windows, whole });
            }
            M::Exited { code, signal, .. } => {
                j.answered = true;
                let ack = ToWorker::Ack { job: job.clone(), seq: j.seq };
                // Kept: its work there may be brought back.
                self.end_as(&job, Some((code, signal)), Some(JobState::Ended));
                return vec![ack];
            }
            M::Hello(_)
            | M::Vitals(_)
            | M::Artifacts { .. }
            | M::Trees { .. }
            | M::Has { .. }
            | M::Took { .. }
            | M::Work { .. }
            | M::Part { .. }
            | M::Kept { .. }
            // `proof`'s.
            | M::Evidence { .. }
            | M::EvidencePart { .. }
            // `query`'s.
            | M::Query { .. } => {}
        }
        Vec::new()
    }

    /// `worker` is gone from the list: its jobs end here.
    pub(crate) fn forget(&mut self, worker: WorkerId) {
        let gone: Vec<JobId> =
            self.jobs.iter().filter(|(_, j)| j.worker == worker).map(|(job, _)| job.clone()).collect();
        for job in gone {
            if let Some(j) = self.jobs.get(&job) {
                let text = "Its worker was removed.";
                drop(j.tx.send(Event::Note { text: note(text) }));
            }
            self.end(&job, None);
        }
    }

    /// The job ends: its conversation hears `Exited`; its task keeps nothing of it.
    fn end(&mut self, job: &JobId, exit: Option<(Option<i32>, Option<i32>)>) {
        self.end_as(job, exit, None);
    }

    /// The job ends, its task keeping it as `kept` (`Gone`: *Run here* offered) or not at all.
    fn end_as(&mut self, job: &JobId, exit: Option<(Option<i32>, Option<i32>)>, kept: Option<JobState>) {
        if let Some(j) = self.jobs.remove(job) {
            let mut record = kept.map(|state| Kept { stage: state, ..j.record.clone() });
            // Never sent again: only what asks for its work is kept.
            if let Some(record) = record.as_mut().filter(|r| r.stage == JobState::Ended) {
                (record.prompt, record.told) = (String::new(), None);
            }
            self.changes.push((j.task, record));
            let (code, signal) = exit.unwrap_or((None, None));
            drop(j.tx.send(Event::Exited { code, signal, stderr: Untrusted::default() }));
            j.reaped.store(true, Ordering::Relaxed);
        }
    }

    /// Whether `job` is still on its worker as far as this Mac knows.
    #[cfg(test)]
    fn has(&self, job: &JobId) -> bool {
        self.jobs.contains_key(job)
    }
}

/// An older worker would drop these unsaid: taken out, for good (the same job again must ask the same),
/// and said.
fn untold(j: &mut Job, version: u32) {
    let ToWorker::Start { effort, told, own, .. } = &mut j.start else { return };
    let mut said = Vec::new();
    if version < msg::TELLS {
        said.extend(match (told.take(), effort.take()) {
            (None, None) => None,
            (Some(_), None) => Some("Its agent's instructions and skills stay on this Mac"),
            (None, Some(_)) => Some("Its effort stays on this Mac"),
            (Some(_), Some(_)) => Some("Its agent's instructions, skills and effort stay on this Mac"),
        });
        (j.record.effort, j.record.told) = (None, None);
    }
    if version < msg::OWNS && own.take().is_some() {
        said.push("It works in the shared folder itself, with no worktree of its own");
        j.record.own = None;
    }
    if said.is_empty() {
        return;
    }
    let text = format!(
        "{}: the worker is an older one. Update it (Set up again…, for a machine of a provider).",
        said.join(". ")
    );
    drop(j.tx.send(Event::Note { text: note(&text) }));
}

/// The worker closed `ticket` (the runner withdrew it, the policy changed, the screen locked):
/// its card goes, unanswered.
fn closed(j: &mut Job, ticket: msg::Ticket) {
    let Some(at) = j.asks.iter().rposition(|a| a.ticket == ticket) else { return };
    let ask = j.asks.remove(at);
    // An answer taken spends the request: closed, ours never reached it.
    match ask.answer {
        None => drop(j.tx.send(Event::PermissionClosed { ticket: Ticket::relayed(ask.n) })),
        Some(_) => drop(j.tx.send(Event::Note { text: note(UNREACHED) })),
    }
}

/// An answer of ours the worker closed the request before it took.
const UNREACHED: &str = "The worker closed that request before your answer reached it.";

/// The worker's requests waiting now, all of them: each new one a card, one it no longer lists
/// gone, and an answer of ours it still waits for after a lost connection said again. Returns
/// what to send.
fn pending_now(j: &mut Job, job: &JobId, pending: Vec<msg::Pending>) -> Vec<ToWorker> {
    let listed = |a: &Ask| pending.iter().any(|p| p.ticket == a.ticket && p.digest == a.digest);
    let (kept, gone): (Vec<Ask>, Vec<Ask>) = std::mem::take(&mut j.asks).into_iter().partition(listed);
    j.asks = kept;
    // Unlisted: taken, if ours went on this link; else closed, ours (if any) never reaching it.
    let (link, rev) = (j.link, j.rev);
    for ask in gone {
        match ask.answer {
            None => drop(j.tx.send(Event::PermissionClosed { ticket: Ticket::relayed(ask.n) })),
            Some((_, on)) if on.is_none_or(|on| on < link) => drop(j.tx.send(Event::Note { text: note(UNREACHED) })),
            Some(_) => {}
        }
    }
    j.held = false;
    let mut back = Vec::new();
    for p in pending {
        if let Some(a) = j.asks.iter_mut().find(|a| a.ticket == p.ticket && a.digest == p.digest) {
            if let Some((answer, on)) = a.answer.as_mut().filter(|(_, on)| on.is_none_or(|on| on < link)) {
                // Under the worker's policy now: a request from before a change is closed, never listed.
                answer.policy_rev = rev;
                back.push(ToWorker::Answer(answer.clone()));
                *on = Some(link);
            }
            continue;
        }
        j.shown += 1;
        let n = j.shown;
        let (tool, label) = (station::tool_label(&p.tool), label(&p.label));
        let event = match questions(&p.questions) {
            Some(questions) => ottospace_agents::relayed(n, tool, label, &p.detail, questions),
            None => {
                Event::AutoDenied { tool, label, reason: "a question here cannot show", detail: Untrusted::default() }
            }
        };
        let mut ask = Ask { n, ticket: p.ticket, digest: p.digest, answer: None };
        // Not shown: denied at once (the worker takes no Allow for a request with questions).
        if let Event::AutoDenied { reason, .. } = &event {
            let message = Some(format!("Taloplex denied this: {reason}."));
            let answer = msg::Answer {
                job: job.clone(),
                ticket: p.ticket,
                digest: p.digest,
                policy_rev: j.rev,
                answer: msg::Reply::Deny { message },
            };
            back.push(ToWorker::Answer(answer.clone()));
            ask.answer = Some((answer, Some(link)));
        }
        j.asks.push(ask);
        drop(j.tx.send(event));
    }
    back
}

/// A worker's questions as a card shows them, checked as a local runner's (`ask`'s limits, each
/// text whole). `Some(empty)`: none, a permission card. `None`: none a card can show.
fn questions(asked: &[msg::Question]) -> Option<Vec<Question>> {
    if asked.len() > ask::MAX_QUESTIONS {
        return None;
    }
    let text = |t: &str| (t.len() <= MAX_DETAIL).then(|| Text::new(t));
    let read = |q: &msg::Question| {
        let choice = |(l, d): &(String, String)| {
            Some(Choice { label: text(l).filter(|l| !l.is_empty())?, description: text(d)? })
        };
        let options = q.options.iter().map(choice).collect::<Option<Vec<Choice>>>()?;
        (options.len() <= ask::MAX_OPTIONS).then_some(())?;
        Some(Question { header: text(&q.header)?, question: text(&q.question)?, options, multi: q.multi })
    };
    let read: Vec<Question> = asked.iter().map(read).collect::<Option<_>>()?;
    let alike = read.iter().enumerate().any(|(i, q)| read[..i].iter().any(|o| o.question == q.question));
    (!alike).then_some(read)
}

/// A card's answer as the link carries it.
fn reply_of(answer: Answer) -> msg::Reply {
    match answer {
        Answer::Allow => msg::Reply::Allow,
        Answer::Deny { message } => msg::Reply::Deny { message },
        Answer::Questions(chosen) => msg::Reply::Questions {
            answers: chosen.into_iter().map(|c| msg::Chosen { options: c.options, other: c.other }).collect(),
        },
    }
}

/// Where *Run here* is: what a conversation says when its worker cannot have the job.
pub(crate) const RUN_HERE: &str = "Run here, under its worker in Machines, runs it on this Mac.";

pub(super) fn refused(reason: &Rejection) -> String {
    let said = match reason {
        Rejection::Alias => "its folder is not one it grants",
        Rejection::Runner => "that agent is not allowed or not installed there",
        Rejection::Conflict => "a job of that id is already there",
        Rejection::Stale => "its policy changed: try again",
        Rejection::Policy => "its policy does not allow it",
        Rejection::Work { why } => return format!("its work cannot land there: {why}"),
    };
    said.into()
}

/// A note of ours on a job, in its conversation.
fn note(text: &str) -> Untrusted {
    Untrusted::carried(text, MAX_DETAIL)
}

/// A worker's event as the conversation reads it, checked as the local parsers check a runner's
/// (`ottospace-agents`): names by their shape, ids made opaque, a tool by its label, text untrusted
/// and capped. A worker's words are no more trusted than a CLI's.
fn event_of(event: msg::Event) -> Option<Event> {
    use msg::Event as E;
    let (text, detail) = (|t: &str| Untrusted::carried(t, MAX_TEXT), |t: &str| Untrusted::carried(t, MAX_DETAIL));
    let id = |id: &str| ottospace_sessions::opaque(id);
    let model = |m: Option<String>| m.as_deref().and_then(ottospace_agents::model_name);
    let kind = |k: &str| station::name(k, "other");
    Some(match event {
        E::Started { model: m, mode } => {
            Event::Started { session: None, model: model(m), mode: mode.filter(|m| station::is_name(m)) }
        }
        E::TurnStarted => Event::TurnStarted,
        E::TextDelta { text: t } => Event::TextDelta { text: text(&t) },
        E::Text { text: t } => Event::Text { text: text(&t) },
        E::ToolStart { id: i, parent, tool, station: at, label: l, detail: d } => Event::ToolStart {
            id: id(&i)?,
            parent: parent.as_deref().and_then(id),
            // Labelled there already; a call that attached evidence is drawn as its piece here, one that filed a
            // task as a way to it, one that saved a note as what it said.
            tool: match tool.as_str() {
                ottospace_core::evidence::TOOL | ottospace_core::tasks::TASK_NEW | ottospace_core::memory::TOOL => tool,
                _ => station::tool_label(&tool),
            },
            station: Station::named(&at).unwrap_or(Station::Other),
            label: label(&l),
            detail: detail(&d),
            diff: None,
            gist: None,
        },
        E::ToolEnd { id: i, failed, output } => Event::ToolEnd { id: id(&i)?, failed, output: detail(&output) },
        E::Subtask { id: i, description } => {
            Event::Subtask { id: i.as_deref().and_then(id), description: detail(&description) }
        }
        E::SubtaskEnded { id: i, status, summary } => Event::SubtaskEnded {
            id: i.as_deref().and_then(id),
            status: Status::named(Some(&status)),
            summary: detail(&summary),
        },
        // Another session's message comes as one: whole, as a reply is.
        E::Note { text: t } => Event::Note { text: text(&t) },
        E::DeniedBy { tool, by } => Event::DeniedBy { tool: station::tool_label(&tool), by: By::named(&by) },
        E::ModelFallback { from, to } => Event::ModelFallback { from: model(from), to: model(Some(to))? },
        // Its request comes whole as `Pending`; its closing is `closed`'s.
        E::Permission { .. } | E::PermissionClosed { .. } => return None,
        E::AutoDenied { tool, label: l, reason: _, detail: d } => Event::AutoDenied {
            tool: station::tool_label(&tool),
            label: label(&l),
            reason: "denied on the worker",
            detail: detail(&d),
        },
        E::Usage { context, window, cost_micro_usd, output } => {
            Event::Usage { context, window, cost_micro_usd, output }
        }
        E::Compaction => Event::Compaction,
        E::TurnFinished { outcome } => Event::TurnFinished {
            outcome: match outcome.as_str() {
                "completed" => Outcome::Completed,
                "interrupted" => Outcome::Interrupted,
                other => Outcome::Failed { kind: kind(other.strip_prefix("failed:").unwrap_or(other)) },
            },
        },
        E::Error { kind: k, retrying } => Event::Error { kind: kind(&k), retrying },
        E::Unknown { kind: k } => Event::Unknown { kind: kind(&k) },
    })
}

/// The most of a tool's label kept: a path's end, a host, a command's first words.
const MAX_LABEL: usize = 120;

/// A tool's label as a worker said it: one line of characters that show (no control or
/// direction-turning ones), nothing credential-shaped, at most `MAX_LABEL` characters.
fn label(text: &str) -> String {
    ottospace_core::secrets::hide(&ottospace_core::capture::plain(text, MAX_LABEL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use msg::ToMain;

    fn start(job: &str) -> ToWorker {
        ToWorker::Start {
            job: JobId(job.into()),
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            mode: None,
            prompt: "hi".into(),
            policy_rev: 1,
            effort: None,
            told: None,
            work: None,
            own: None,
        }
    }

    fn kept(job: &str, state: JobState) -> Kept {
        let (runner, alias, prompt) = ("claude".into(), "app".into(), "hi".into());
        Kept {
            id: job.into(),
            worker: WorkerId(1),
            runner,
            model: None,
            alias,
            prompt,
            policy_rev: 1,
            effort: None,
            told: None,
            work: None,
            own: None,
            access: None,
            branch: None,
            stage: state,
            stopped: false,
        }
    }

    /// Its changes on disk, as the shell does each frame.
    fn on_disk(jobs: &mut Jobs) {
        jobs.take_changes();
        jobs.saved();
    }

    /// The user's images go before what they came with, again on a new connection until the worker has them; an
    /// older worker is sent none, and it is said.
    #[test]
    fn images_go_before_their_message_until_the_worker_has_them() {
        let image = |bytes: usize| Image { media: ottospace_agents::Media::Png, bytes: vec![7; bytes] };
        let send = |remote: &Remote, text: &str| {
            remote.send(Input::Send { text: text.into(), images: vec![image(msg::PART + 1), image(1)] }).unwrap()
        };
        let said = |out: &[ToWorker]| -> Vec<String> {
            let one = |m: &ToWorker| match m {
                ToWorker::Image { op, last, .. } => {
                    format!("image {} {last}", if *op == 0 { "first" } else { "later" })
                }
                ToWorker::Start { .. } => "start".into(),
                ToWorker::Send { text, .. } => format!("send {text}"),
                other => panic!("{other:?}"),
            };
            out.iter().map(one).collect()
        };
        let later = ["image later false", "image later true", "image later true", "send look"];
        for version in [msg::SEES, msg::SEES - 1] {
            let sees = version == msg::SEES;
            let mut jobs = Jobs::default();
            let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Sent));
            let job = JobId("a".into());
            jobs.picture(&job, &[image(1)]);
            on_disk(&mut jobs);
            jobs.hello(WorkerId(1), 1, version);
            let first = if sees { &["image first true", "start"][..] } else { &["start"] };
            assert_eq!(said(&jobs.outgoing(WorkerId(1), true)), first);
            jobs.heard(WorkerId(1), ToMain::Accepted { job: job.clone() });
            on_disk(&mut jobs);
            send(&remote, "look");
            send(&remote, "");
            jobs.take_asked();
            let out = jobs.outgoing(WorkerId(1), false);
            if !sees {
                assert_eq!(said(&out), ["send look"]);
                let notes: Vec<_> = remote.events().try_iter().collect();
                assert_eq!(notes, vec![Event::Note { text: note(UNSEEN) }; 2]);
                continue;
            }
            assert_eq!(said(&out)[..4], later);
            assert_eq!(out.len(), 8);
            assert_eq!(said(&jobs.outgoing(WorkerId(1), true)).len(), 8, "a new connection");
            for op in out.iter().filter_map(|m| if let ToWorker::Send { op, .. } = m { Some(*op) } else { None }) {
                jobs.heard(WorkerId(1), ToMain::Seen { job: job.clone(), op });
            }
            assert_eq!(said(&jobs.outgoing(WorkerId(1), true)), ["send look", "send "]);
            // Set up again with an older worker before it had them.
            send(&remote, "more");
            jobs.take_asked();
            jobs.outgoing(WorkerId(1), false);
            jobs.hello(WorkerId(1), 1, msg::SEES - 1);
            assert_eq!(said(&jobs.outgoing(WorkerId(1), true)), ["send look", "send more"]);
            let notes: Vec<_> = remote.events().try_iter().collect();
            assert_eq!(notes, [Event::Note { text: note(UNSEEN) }]);
        }
    }

    #[test]
    fn an_older_worker_is_sent_no_instructions_or_effort_and_it_is_said() {
        for (version, sent) in [(msg::TELLS - 1, false), (msg::TELLS, true)] {
            let mut jobs = Jobs::default();
            let (effort, told) = (Some("high".to_string()), Some("Be brief.".to_string()));
            let record = Kept { effort: effort.clone(), told: told.clone(), ..kept("j", JobState::Unsent) };
            let remote = jobs.start(WorkerId(1), 1, record);
            on_disk(&mut jobs);
            jobs.hello(WorkerId(1), 1, version);
            assert!(jobs.outgoing(WorkerId(1), true).is_empty(), "kept as sent first");
            // What is kept is what was sent: a retry must ask the same.
            let changes = jobs.take_changes();
            let record = changes.last().and_then(|(_, record)| record.clone()).expect("kept");
            jobs.saved();
            let want = if sent { (effort, told) } else { (None, None) };
            assert_eq!((record.effort, record.told), want);
            let out = jobs.outgoing(WorkerId(1), false);
            let [ToWorker::Start { effort, told, .. }] = &out[..] else { panic!("{out:?}") };
            assert_eq!((effort.clone(), told.clone()), want);
            assert_eq!(remote.events.try_iter().count(), usize::from(!sent), "said once");
            // Unanswered, and back as an older one: what it was sent is not sent otherwise.
            jobs.hello(WorkerId(1), 1, msg::TELLS - 1);
            assert_eq!(jobs.outgoing(WorkerId(1), true).len(), usize::from(!sent));
            assert!(jobs.outgoing(WorkerId(1), false).is_empty());
            assert_eq!(remote.events.try_iter().count(), usize::from(sent), "said");
            jobs.hello(WorkerId(1), 1, msg::TELLS);
            assert_eq!(jobs.outgoing(WorkerId(1), true).len(), 1, "updated: sent");
        }
    }

    /// Its captures still being written, its `Start` waits, and goes with them.
    #[test]
    fn a_start_waits_for_its_captures() {
        let mut jobs = Jobs::default();
        jobs.wait(1, true);
        let remote = jobs.start(WorkerId(1), 1, Kept { prompt: "fix it".into(), ..kept("j", JobState::Unsent) });
        jobs.hello(WorkerId(1), 1, msg::SEES);
        for connected in [true, false] {
            on_disk(&mut jobs);
            assert!(jobs.outgoing(WorkerId(1), connected).is_empty());
        }
        assert!(jobs.unsent(1));
        jobs.captured(
            1,
            " and its brief",
            &[Image { media: ottospace_agents::Media::Png, bytes: vec![7] }],
            &["a picture".into()],
        );
        jobs.wait(1, false);
        on_disk(&mut jobs);
        assert!(jobs.outgoing(WorkerId(1), false).is_empty(), "kept as sent first");
        let changes = jobs.take_changes();
        let record = changes.last().and_then(|(_, record)| record.clone()).expect("kept");
        assert_eq!(record.prompt, "fix it and its brief", "a retry asks the same");
        jobs.saved();
        let out = jobs.outgoing(WorkerId(1), false);
        let [ToWorker::Image { .. }, ToWorker::Start { prompt, .. }] = &out[..] else { panic!("{out:?}") };
        assert_eq!(prompt, "fix it and its brief");
        assert_eq!(remote.events.try_iter().count(), 1, "what stays is said");
    }

    /// A worktree of its own is asked of a worker that makes them; of an older one, that it has none is said.
    #[test]
    fn its_own_worktree_is_asked_of_a_newer_worker() {
        for (version, sent) in [(msg::OWNS - 1, false), (msg::OWNS, true)] {
            let mut jobs = Jobs::default();
            let record = Kept { own: Some("Fix it".into()), told: Some("x".into()), ..kept("j", JobState::Unsent) };
            let remote = jobs.start(WorkerId(1), 1, record);
            on_disk(&mut jobs);
            jobs.hello(WorkerId(1), 1, version);
            assert!(jobs.outgoing(WorkerId(1), true).is_empty(), "kept as sent first");
            on_disk(&mut jobs);
            let out = jobs.outgoing(WorkerId(1), false);
            let [ToWorker::Start { own, told, .. }] = &out[..] else { panic!("{out:?}") };
            assert_eq!((own.is_some(), told.is_some()), (sent, true));
            assert_eq!(remote.events.try_iter().count(), usize::from(!sent), "an older one's is said");
        }
    }

    /// Its worktree is made before it is answered: words and Esc wait for that, in order; a Stop does not.
    #[test]
    fn what_is_said_before_the_answer_waits_for_it() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("j", JobState::Sent));
        on_disk(&mut jobs);
        jobs.hello(WorkerId(1), 1, msg::VERSION);
        remote.send(Input::Send { text: "docs only".into(), images: Vec::new() }).unwrap();
        remote.send(Input::Interrupt).unwrap();
        jobs.take_asked();
        let out = jobs.outgoing(WorkerId(1), true);
        assert!(matches!(&out[..], [ToWorker::Start { .. }]), "{out:?}");
        assert!(jobs.outgoing(WorkerId(1), false).is_empty());
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("j".into()) });
        let out = jobs.outgoing(WorkerId(1), false);
        assert!(matches!(&out[..], [ToWorker::Send { .. }, ToWorker::Interrupt { .. }]), "{out:?}");
    }

    #[test]
    fn a_limits_read_goes_to_a_worker_that_knows_it_and_its_answer_to_the_conversation() {
        for (version, sent) in [(msg::LIMITS - 1, 0), (msg::LIMITS, 1)] {
            let mut jobs = Jobs::default();
            let job = JobId("a".into());
            let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Running));
            jobs.hello(WorkerId(1), 1, version);
            on_disk(&mut jobs);
            remote.send(Input::ReadLimits).unwrap();
            jobs.take_asked();
            let out = jobs.outgoing(WorkerId(1), true);
            assert_eq!(
                out.iter().filter(|m| **m == ToWorker::ReadLimits { job: job.clone() }).count(),
                sent,
                "{out:?}"
            );
            assert_eq!(jobs.outgoing(WorkerId(1), true), [], "not said again");
            let windows = vec![
                msg::Window { mins: 300, used: 255, resets: Some(9) },
                msg::Window { mins: 0, used: 1, resets: None },
            ];
            let said = ToMain::Limits { job, windows, whole: true };
            assert_eq!(jobs.heard(WorkerId(2), said.clone()), [], "another worker's");
            assert_eq!(jobs.heard(WorkerId(1), said), [], "no event of the job's: no ack");
            let windows = vec![Window { mins: 300, used: 100, resets: Some(9) }];
            assert_eq!(remote.events.try_iter().collect::<Vec<_>>(), [Event::Windows { windows, whole: true }]);
        }
    }

    #[test]
    fn a_start_is_sent_until_answered_and_a_send_and_stop_are_said_again() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        assert_eq!(jobs.outgoing(WorkerId(2), true), [], "another worker's");
        assert_eq!(jobs.outgoing(WorkerId(1), false), [], "kept as sent first");
        assert_eq!(jobs.outgoing(WorkerId(1), false), [], "written once that is on disk");
        on_disk(&mut jobs);
        assert_eq!(jobs.outgoing(WorkerId(1), false), [start("a")], "a new job's, then at once");
        assert_eq!(jobs.outgoing(WorkerId(1), false), [], "once");
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")]);
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")], "again at the next connection");
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        assert_eq!(jobs.outgoing(WorkerId(1), true), [], "answered: the worker replays by itself, never a Resume");
        remote.send(Input::Send { text: "more".into(), images: Vec::new() }).unwrap();
        jobs.take_asked();
        let out = jobs.outgoing(WorkerId(1), false);
        let [sent @ ToWorker::Send { op, .. }] = &out[..] else { panic!("queued until its link is up: {out:?}") };
        // Counted from now: after a quit, above what the worker had.
        assert!(*op >= 1_700_000_000_000, "{op}");
        let sent = sent.clone();
        assert_eq!(jobs.outgoing(WorkerId(1), false), []);
        let mut remote = remote;
        remote.stop();
        jobs.take_asked();
        let stop = ToWorker::Stop { job: JobId("a".into()) };
        let stopped = jobs.take_changes().iter().any(|(_, j)| j.as_ref().is_some_and(|j| j.stopped));
        assert!(stopped, "kept stopped: never taken up after a quit");
        assert_eq!(jobs.outgoing(WorkerId(1), false), std::slice::from_ref(&stop));
        assert_eq!(jobs.outgoing(WorkerId(1), true), [sent, stop], "a Send and a Stop said again: either may be lost");
        assert_eq!(jobs.of(WorkerId(1)), [JobId("a".into())]);
    }

    #[test]
    fn a_stop_before_the_worker_had_it_ends_it_here() {
        let mut jobs = Jobs::default();
        let mut remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        remote.stop();
        jobs.take_asked();
        assert_eq!(jobs.outgoing(WorkerId(1), true), [], "never started there");
        let said: Vec<Event> = remote.events().try_iter().collect();
        assert!(matches!(&said[..], [Event::Note { .. }, Event::Exited { .. }]), "{said:?}");
        assert!(remote.reaped());
    }

    #[test]
    fn its_events_reach_the_conversation_once_from_its_own_worker_alone() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        let ev = |seq| ToMain::Ev { job: JobId("a".into()), seq, event: msg::Event::Text { text: "done".into() } };
        assert_eq!(jobs.heard(WorkerId(2), ev(1)), [], "not its job");
        assert!(remote.events().try_recv().is_err());
        assert_eq!(jobs.heard(WorkerId(1), ev(1)), [ToWorker::Ack { job: JobId("a".into()), seq: 1 }]);
        assert!(matches!(remote.events().try_recv(), Ok(Event::Text { .. })));
        jobs.heard(WorkerId(1), ev(1));
        assert!(remote.events().try_recv().is_err(), "a replay is not said twice");
        let exited = ToMain::Exited { job: JobId("a".into()), code: Some(0), signal: None };
        assert_eq!(jobs.heard(WorkerId(1), exited), [ToWorker::Ack { job: JobId("a".into()), seq: 1 }]);
        assert!(matches!(remote.events().try_recv(), Ok(Event::Exited { code: Some(0), .. })));
        assert!(remote.reaped() && !jobs.has(&JobId("a".into())));
    }

    #[test]
    fn a_workers_hostile_names_and_text_are_checked_as_a_local_runners() {
        let secret = "ghp_0123456789abcdef0123456789abcdef0123";
        let started = event_of(msg::Event::Started { model: Some(secret.into()), mode: Some("\u{1b}[31mx".into()) });
        assert!(matches!(started, Some(Event::Started { model: None, mode: None, .. })), "{started:?}");
        let long = "x".repeat(10_000);
        let tool = msg::Event::ToolStart {
            id: long.clone(),
            parent: Some("p".into()),
            tool: "rm -rf /\n".into(),
            station: "nowhere".into(),
            label: format!("a\u{1b}[2J\r\nb{long}"),
            detail: long.repeat(10),
        };
        let Some(Event::ToolStart { id, tool, station, label: shown, detail, .. }) = event_of(tool) else { panic!() };
        assert_eq!((id.len(), tool.as_str(), station), (16, "tool", Station::Other));
        assert!(
            shown.chars().count() <= MAX_LABEL + 1 && !shown.contains('\u{1b}') && !shown.contains('\n'),
            "{shown}"
        );
        assert!(detail.text().len() <= MAX_DETAIL);
        let error = event_of(msg::Event::Error { kind: "bad\u{7}kind with spaces".into(), retrying: false });
        assert!(matches!(error, Some(Event::Error { kind, .. }) if kind == "other"));
        let failed = event_of(msg::Event::TurnFinished { outcome: format!("failed:{long}") });
        assert!(matches!(failed, Some(Event::TurnFinished { outcome: Outcome::Failed { kind } }) if kind == "other"));
        let fallback = event_of(msg::Event::ModelFallback { from: None, to: "--dangerously".into() });
        assert!(fallback.is_none(), "{fallback:?}");
        assert_eq!(label(&format!("token {secret}")), ottospace_core::secrets::hide(&format!("token {secret}")));
    }

    fn pending(ticket: u64, digest: u8) -> msg::Pending {
        msg::Pending {
            ticket: msg::Ticket(ticket),
            digest: [digest; 32],
            tool: "Bash".into(),
            label: "cargo test".into(),
            detail: r#"{"command":"cargo test"}"#.into(),
            questions: Vec::new(),
        }
    }

    fn asked(job: &str, pending: Vec<msg::Pending>) -> ToMain {
        ToMain::Pending { job: JobId(job.into()), pending }
    }

    /// A worker's request is a card here; its answer goes back bound to the request and the
    /// worker's policy now, once. After a lost connection it is said again only while the
    /// worker, connected again, still lists the request.
    #[test]
    fn a_workers_request_is_a_card_whose_answer_goes_back_bound_to_it() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        jobs.outgoing(WorkerId(1), false);
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        jobs.hello(WorkerId(1), 4, msg::VERSION);
        assert_eq!(jobs.heard(WorkerId(1), asked("a", vec![pending(7, 1)])), []);
        let Ok(Event::Permission { ticket, tool, label, detail, cut: false, questions, .. }) =
            remote.events().try_recv()
        else {
            panic!("a card")
        };
        assert_eq!((tool.as_str(), label.as_str(), questions.len()), ("Bash", "cargo test", 0));
        assert!(detail.text().contains("cargo test") && ticket.full().text().contains("command"));
        jobs.heard(WorkerId(1), asked("a", vec![pending(7, 1)]));
        assert!(remote.events().try_recv().is_err(), "listed again: one card");
        remote.send(Input::Answer { ticket: ticket.clone(), answer: Answer::Allow }).unwrap();
        remote.send(Input::Answer { ticket, answer: Answer::Allow }).unwrap();
        jobs.take_asked();
        let answer = msg::Answer {
            job: JobId("a".into()),
            ticket: msg::Ticket(7),
            digest: [1; 32],
            policy_rev: 4,
            answer: msg::Reply::Allow,
        };
        let allow = ToWorker::Answer(answer);
        assert_eq!(jobs.outgoing(WorkerId(1), false), std::slice::from_ref(&allow), "once");
        assert_eq!(jobs.heard(WorkerId(1), asked("a", vec![pending(7, 1)])), [], "not lost: not again");
        // The link drops; connected again, the worker still waits for it: said again, once.
        assert_eq!(jobs.outgoing(WorkerId(1), true), []);
        assert_eq!(jobs.heard(WorkerId(1), asked("a", vec![pending(7, 1)])), std::slice::from_ref(&allow));
        assert_eq!(jobs.heard(WorkerId(1), asked("a", vec![pending(7, 1)])), []);
        // A worker that restarted numbers from 1 again, under another digest: a new card.
        jobs.heard(WorkerId(1), asked("a", vec![pending(7, 2)]));
        assert!(matches!(remote.events().try_recv(), Ok(Event::Permission { .. })));
    }

    #[test]
    fn a_request_the_worker_closed_leaves_its_card_and_a_refused_answer_is_said() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        jobs.heard(WorkerId(1), asked("a", vec![pending(1, 1), pending(2, 1)]));
        let shown: Vec<Event> = remote.events().try_iter().collect();
        assert_eq!(shown.len(), 2);
        let closed = msg::Event::PermissionClosed { ticket: msg::Ticket(1) };
        jobs.heard(WorkerId(1), ToMain::Ev { job: JobId("a".into()), seq: 1, event: closed });
        let Ok(Event::PermissionClosed { ticket }) = remote.events().try_recv() else { panic!("closed") };
        assert_eq!(ticket.relayed_id(), Some(1));
        // Gone from the list (its closing lost): closed too.
        jobs.heard(WorkerId(1), asked("a", vec![pending(3, 1)]));
        let said: Vec<Event> = remote.events().try_iter().collect();
        assert!(
            matches!(&said[..], [Event::PermissionClosed { ticket }, Event::Permission { .. }] if ticket.relayed_id() == Some(2))
        );
        // Running, a `Rejected` refuses an answer: the job goes on.
        jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("a".into()), reason: Rejection::Stale });
        assert!(matches!(remote.events().try_recv(), Ok(Event::Note { .. })));
        assert!(!remote.reaped() && jobs.has(&JobId("a".into())));
    }

    /// An answer given while the worker was away waits for its list of requests: sent if the
    /// request is still there, else said to have missed it. A closing after our answer says so too.
    #[test]
    fn an_answer_given_while_away_waits_for_the_workers_list() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        jobs.outgoing(WorkerId(1), false);
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        jobs.heard(WorkerId(1), asked("a", vec![pending(1, 1), pending(2, 1)]));
        let cards: Vec<Ticket> = remote
            .events()
            .try_iter()
            .filter_map(|e| if let Event::Permission { ticket, .. } = e { Some(ticket) } else { None })
            .collect();
        for ticket in cards {
            remote.send(Input::Answer { ticket, answer: Answer::Allow }).unwrap();
        }
        jobs.take_asked();
        // Connected again before they went: held for the list.
        assert_eq!(jobs.outgoing(WorkerId(1), true), []);
        let back = jobs.heard(WorkerId(1), asked("a", vec![pending(2, 1)]));
        assert!(matches!(&back[..], [ToWorker::Answer(msg::Answer { ticket: msg::Ticket(2), .. })]), "{back:?}");
        assert!(
            matches!(remote.events().try_recv(), Ok(Event::Note { text }) if text.text().contains("before your answer"))
        );
        // The worker then closes it all the same: ours did not take.
        let closed = msg::Event::PermissionClosed { ticket: msg::Ticket(2) };
        jobs.heard(WorkerId(1), ToMain::Ev { job: JobId("a".into()), seq: 1, event: closed });
        assert!(matches!(remote.events().try_recv(), Ok(Event::Note { .. })));
        // An empty list closes a card left open.
        jobs.heard(WorkerId(1), asked("a", vec![pending(3, 1)]));
        assert!(matches!(remote.events().try_recv(), Ok(Event::Permission { .. })));
        jobs.heard(WorkerId(1), asked("a", Vec::new()));
        assert!(matches!(remote.events().try_recv(), Ok(Event::PermissionClosed { .. })));
    }

    /// A worker's request its card would not draw as it came is denied, never shown in part.
    #[test]
    fn a_request_with_hidden_marks_is_denied() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        let hidden = msg::Pending { detail: "command: echo \u{1b}[2K hi".into(), ..pending(1, 1) };
        let back = jobs.heard(WorkerId(1), asked("a", vec![hidden]));
        assert!(
            matches!(&back[..], [ToWorker::Answer(msg::Answer { answer: msg::Reply::Deny { .. }, .. })]),
            "{back:?}"
        );
        assert!(matches!(remote.events().try_recv(), Ok(Event::AutoDenied { .. })));
    }

    /// A question a card cannot show (an option's label too long) is denied at once, and shown
    /// denied: the worker takes no Allow for a request with questions.
    #[test]
    fn a_question_a_card_cannot_show_is_denied_at_once() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        let q = msg::Question {
            header: "H".into(),
            question: "Which?".into(),
            options: vec![("x".repeat(MAX_DETAIL + 1), String::new())],
            multi: false,
        };
        let back = jobs.heard(WorkerId(1), asked("a", vec![msg::Pending { questions: vec![q], ..pending(1, 1) }]));
        assert!(
            matches!(&back[..], [ToWorker::Answer(msg::Answer { answer: msg::Reply::Deny { .. }, .. })]),
            "{back:?}"
        );
        assert!(matches!(remote.events().try_recv(), Ok(Event::AutoDenied { .. })));
        assert_eq!(jobs.heard(WorkerId(1), asked("a", vec![pending(1, 1)])), [], "denied once");
    }

    /// What the task keeps follows the link: unsent, written, answered; refused, gone.
    #[test]
    fn its_task_keeps_where_the_job_stands() {
        let state = |jobs: &mut Jobs| jobs.take_changes().last().cloned().map(|(_, j)| j.map(|j| j.stage));
        let mut jobs = Jobs::default();
        let _remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        assert_eq!(state(&mut jobs), Some(Some(JobState::Unsent)));
        jobs.outgoing(WorkerId(1), false);
        assert_eq!(state(&mut jobs), Some(Some(JobState::Sent)));
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        assert_eq!(state(&mut jobs), Some(Some(JobState::Running)));
        jobs.heard(WorkerId(1), ToMain::Exited { job: JobId("a".into()), code: Some(0), signal: None });
        assert_eq!(state(&mut jobs), Some(Some(JobState::Ended)), "done: its work may come back");
        // Refused: gone, Run here offered.
        let _remote = jobs.start(WorkerId(1), 2, kept("b", JobState::Sent));
        jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("b".into()), reason: Rejection::Alias });
        assert_eq!(state(&mut jobs), Some(Some(JobState::Gone)));
        // Kept as written (after a quit): its `Start` again at the connection, never at once.
        let _remote = jobs.start(WorkerId(1), 3, kept("c", JobState::Sent));
        on_disk(&mut jobs);
        assert_eq!(jobs.outgoing(WorkerId(1), false), []);
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("c")]);
    }

    /// A worker that restarted: a job it ran, missing from two job lists with nothing of it
    /// between, is asked for again by its `Start`, never offered to Run here: the worker's journal
    /// may say it ended. A list naming it, or its events, keep it.
    #[test]
    fn a_job_its_worker_no_longer_lists_is_asked_for_again() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Running));
        on_disk(&mut jobs);
        let job = JobId("a".into());
        jobs.vitals(WorkerId(1), &[]);
        jobs.heard(WorkerId(1), ToMain::Ev { job: job.clone(), seq: 1, event: msg::Event::TurnStarted });
        jobs.vitals(WorkerId(1), &[]);
        jobs.vitals(WorkerId(1), std::slice::from_ref(&job));
        jobs.vitals(WorkerId(1), &[]);
        jobs.vitals(WorkerId(2), &[]);
        jobs.vitals(WorkerId(2), &[]);
        assert_eq!(jobs.outgoing(WorkerId(1), false), [], "listed, heard of, or another worker's list");
        jobs.vitals(WorkerId(1), &[]);
        assert_eq!(jobs.outgoing(WorkerId(1), false), [start("a")]);
        assert!(jobs.take_changes().is_empty(), "kept as running: no Run here");
        // It ended while away: the journal says so.
        jobs.heard(WorkerId(1), ToMain::Accepted { job: job.clone() });
        jobs.heard(WorkerId(1), ToMain::Exited { job: job.clone(), code: Some(0), signal: None });
        assert!(!jobs.has(&job) && remote.reaped());
    }

    /// *Run here*: a job never written is dropped, its conversation ended; one written is not.
    #[test]
    fn run_here_drops_only_a_job_never_written() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Sent));
        jobs.drop_task(1);
        assert!(jobs.has(&JobId("a".into())) && !remote.reaped());
        let remote = jobs.start(WorkerId(1), 2, kept("b", JobState::Unsent));
        jobs.drop_task(2);
        on_disk(&mut jobs);
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")], "b's Start never goes");
        assert!(remote.reaped());
    }

    #[test]
    fn a_refused_start_ends_its_conversation_saying_why() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), 1, kept("a", JobState::Unsent));
        jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("a".into()), reason: Rejection::Alias });
        let said: Vec<Event> = remote.events().try_iter().collect();
        assert!(matches!(&said[..], [Event::Note { text }, Event::Exited { .. }] if text.text().contains("folder")));
        assert!(remote.reaped());
    }

    /// A move's work refused at its `Start` is said to its task, with no Run here: it never left. Once it ran
    /// there, a refusal is any job's.
    #[test]
    fn a_moves_refused_work_is_said_to_its_task() {
        for (stage, unmoved) in [(JobState::Unsent, 1), (JobState::Running, 0)] {
            let mut jobs = Jobs::default();
            let work = Some(ottospace_core::workers::Work { name: "fix".into(), commit: "a".into(), head: "b".into() });
            let _remote = jobs.start(WorkerId(1), 1, Kept { work, ..kept("a", stage) });
            // Run there, then missing from its worker's lists: asked for again.
            (0..MISSES).for_each(|_| jobs.vitals(WorkerId(1), &[]));
            jobs.take_changes();
            jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("a".into()), reason: Rejection::Alias });
            assert_eq!(jobs.unmoved.len(), unmoved);
            let kept = jobs.take_changes().pop().and_then(|(_, job)| job).map(|job| job.stage);
            assert_eq!(kept, (unmoved == 0).then_some(JobState::Gone));
        }
    }
}
