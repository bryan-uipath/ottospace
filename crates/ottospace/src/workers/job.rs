//! A task run on a worker (`docs/ai/remote-workers/plan.md` §7): `Remote`, the conversation's
//! `Process`, and the link's book of jobs, what each still has to send and what came back.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use ottospace_agents::{Event, Input, MAX_DETAIL, MAX_TEXT, Process, Untrusted};
use ottospace_core::activity::Station;
use ottospace_core::transcript::{By, Outcome, Status};
use ottospace_core::workers::WorkerId;
use ottospace_link::msg::{self, JobId, Rejection, ToWorker};
use ottospace_sessions::station;

/// The conversation's end of a job: what it sends goes to the link, which sends it on.
pub(crate) struct Remote {
    worker: WorkerId,
    job: JobId,
    events: Receiver<Event>,
    out: Sender<(JobId, ToWorker)>,
    reaped: Arc<AtomicBool>,
    op: AtomicU64,
}

impl Remote {
    fn to(&self, msg: ToWorker) -> io::Result<()> {
        self.out.send((self.job.clone(), msg)).map_err(|_| io::Error::other("the link is gone"))
    }
}

impl Process for Remote {
    fn send(&self, input: Input) -> io::Result<()> {
        let job = self.job.clone();
        match input {
            // Text only: images stay on this Mac (plan rule 8).
            Input::Send { text, .. } => {
                self.to(ToWorker::Send { job, op: self.op.fetch_add(1, Ordering::Relaxed), text })
            }
            Input::Interrupt => self.to(ToWorker::Interrupt { job }),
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

/// The link's end of a job. `start`: its `Start`, sent at once and again at each connection
/// until answered (the worker's journal makes a retry safe). `queued`: what waits for the
/// worker's link. `kept`: the `Send`s written, again at each connection (the worker applies an
/// `op` once). `stopping`: Stop pressed, said again at each connection until it ends.
struct Job {
    worker: WorkerId,
    tx: Sender<Event>,
    reaped: Arc<AtomicBool>,
    start: ToWorker,
    sent: bool,
    answered: bool,
    seq: u64,
    queued: Vec<ToWorker>,
    kept: Vec<ToWorker>,
    stopping: bool,
}

/// The jobs on workers, and what their conversations asked to send.
pub(crate) struct Jobs {
    jobs: HashMap<JobId, Job>,
    out: Sender<(JobId, ToWorker)>,
    asked: Receiver<(JobId, ToWorker)>,
}

impl Default for Jobs {
    fn default() -> Self {
        let (out, asked) = channel();
        Self { jobs: HashMap::new(), out, asked }
    }
}

impl Jobs {
    /// A new job: its `Start` queued, its conversation's `Remote` returned.
    pub(crate) fn start(&mut self, worker: WorkerId, start: ToWorker) -> Option<Remote> {
        let ToWorker::Start { job, .. } = &start else { return None };
        let job = job.clone();
        let (tx, events) = channel();
        let reaped = Arc::new(AtomicBool::new(false));
        let entry = Job {
            worker,
            tx,
            reaped: reaped.clone(),
            start,
            sent: false,
            answered: false,
            seq: 0,
            queued: Vec::new(),
            kept: Vec::new(),
            stopping: false,
        };
        self.jobs.insert(job.clone(), entry);
        Some(Remote { worker, job, events, out: self.out.clone(), reaped, op: AtomicU64::new(0) })
    }

    /// A note of ours in `job`'s conversation: what the worker is not told.
    pub(crate) fn note(&self, job: &JobId, text: &str) {
        if let Some(j) = self.jobs.get(job) {
            drop(j.tx.send(Event::Note { text: note(text) }));
        }
    }

    /// What the conversations asked, queued on their jobs. A Stop before the worker had its
    /// `Start` ends the job here: the worker never runs it.
    pub(crate) fn take_asked(&mut self) {
        while let Ok((job, msg)) = self.asked.try_recv() {
            let Some(j) = self.jobs.get_mut(&job) else { continue };
            if matches!(msg, ToWorker::Stop { .. }) {
                if !j.sent {
                    drop(j.tx.send(Event::Note { text: note("Stopped before its worker had it.") }));
                    self.end(&job, None);
                    continue;
                }
                j.stopping = true;
            }
            j.queued.push(msg);
        }
    }

    /// What `worker` should be sent now, its link up: a new job's `Start`, then what its
    /// conversation asked. On `connected`, each unanswered `Start` again, its `Send`s again and a
    /// pressed Stop again; the worker replays what was not acked by itself.
    pub(crate) fn outgoing(&mut self, worker: WorkerId, connected: bool) -> Vec<ToWorker> {
        let mut out = Vec::new();
        for (job, j) in self.jobs.iter_mut().filter(|(_, j)| j.worker == worker) {
            if !j.answered && (connected || !j.sent) {
                out.push(j.start.clone());
            }
            j.sent = true;
            if connected {
                out.extend(j.kept.iter().cloned());
                if j.stopping && !j.queued.iter().any(|m| matches!(m, ToWorker::Stop { .. })) {
                    out.push(ToWorker::Stop { job: job.clone() });
                }
            }
            for msg in j.queued.drain(..) {
                if matches!(msg, ToWorker::Send { .. }) {
                    j.kept.push(msg.clone());
                }
                out.push(msg);
            }
        }
        out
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
            M::Pending { job, .. } | M::Snapshot { job, .. } | M::Gap { job, .. } | M::Survivors { job, .. } => {
                job.clone()
            }
            M::Hello(_) | M::Vitals(_) | M::Artifacts { .. } => return Vec::new(),
        };
        let Some(j) = self.jobs.get_mut(&job).filter(|j| j.worker == worker) else { return Vec::new() };
        let say = |j: &Job, event: Event| drop(j.tx.send(event));
        match msg {
            M::Accepted { .. } => j.answered = true,
            M::Rejected { reason, .. } => {
                say(j, Event::Note { text: note(&format!("The worker refused it: {}.", refused(&reason))) });
                self.end(&job, None);
            }
            M::Ev { seq, event, .. } => {
                j.answered = true;
                if seq > j.seq {
                    j.seq = seq;
                    if let Some(event) = event_of(event) {
                        say(j, event);
                    }
                }
                return vec![ToWorker::Ack { job, seq }];
            }
            M::Pending { .. } => {
                let text = "It waits for an approval on the worker: answering it here comes next.";
                say(j, Event::Note { text: note(text) });
            }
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
            M::Exited { code, signal, .. } => {
                j.answered = true;
                let ack = ToWorker::Ack { job: job.clone(), seq: j.seq };
                self.end(&job, Some((code, signal)));
                return vec![ack];
            }
            M::Hello(_) | M::Vitals(_) | M::Artifacts { .. } => {}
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

    /// The job ends: its conversation hears `Exited`.
    fn end(&mut self, job: &JobId, exit: Option<(Option<i32>, Option<i32>)>) {
        if let Some(j) = self.jobs.remove(job) {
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

fn refused(reason: &Rejection) -> &'static str {
    match reason {
        Rejection::Alias => "its folder is not one it grants",
        Rejection::Runner => "that agent is not allowed or not installed there",
        Rejection::Conflict => "a job of that id is already there",
        Rejection::Stale => "its policy changed: try again",
        Rejection::Policy => "its policy does not allow it",
    }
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
            tool: station::tool_label(&tool),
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
        E::Note { text: t } => Event::Note { text: detail(&t) },
        E::DeniedBy { tool, by } => Event::DeniedBy { tool: station::tool_label(&tool), by: By::named(&by) },
        E::ModelFallback { from, to } => Event::ModelFallback { from: model(from), to: model(Some(to))? },
        // Its approval comes as `Pending`.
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
        }
    }

    #[test]
    fn a_start_is_sent_until_answered_and_a_send_and_stop_are_said_again() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), start("a")).unwrap();
        assert_eq!(jobs.outgoing(WorkerId(2), true), [], "another worker's");
        assert_eq!(jobs.outgoing(WorkerId(1), false), [start("a")], "a new job's, at once");
        assert_eq!(jobs.outgoing(WorkerId(1), false), [], "once");
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")]);
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")], "again at the next connection");
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        assert_eq!(jobs.outgoing(WorkerId(1), true), [], "answered: the worker replays by itself, never a Resume");
        remote.send(Input::Send { text: "more".into(), images: Vec::new() }).unwrap();
        jobs.take_asked();
        let sent = ToWorker::Send { job: JobId("a".into()), op: 0, text: "more".into() };
        assert_eq!(jobs.outgoing(WorkerId(1), false), std::slice::from_ref(&sent), "queued until its link is up");
        assert_eq!(jobs.outgoing(WorkerId(1), false), []);
        let mut remote = remote;
        remote.stop();
        jobs.take_asked();
        let stop = ToWorker::Stop { job: JobId("a".into()) };
        assert_eq!(jobs.outgoing(WorkerId(1), false), std::slice::from_ref(&stop));
        assert_eq!(jobs.outgoing(WorkerId(1), true), [sent, stop], "a Send and a Stop said again: either may be lost");
        assert_eq!(jobs.of(WorkerId(1)), [JobId("a".into())]);
    }

    #[test]
    fn a_stop_before_the_worker_had_it_ends_it_here() {
        let mut jobs = Jobs::default();
        let mut remote = jobs.start(WorkerId(1), start("a")).unwrap();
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
        let remote = jobs.start(WorkerId(1), start("a")).unwrap();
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

    #[test]
    fn a_refused_start_ends_its_conversation_saying_why() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), start("a")).unwrap();
        jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("a".into()), reason: Rejection::Alias });
        let said: Vec<Event> = remote.events().try_iter().collect();
        assert!(matches!(&said[..], [Event::Note { text }, Event::Exited { .. }] if text.text().contains("folder")));
        assert!(remote.reaped());
    }
}
