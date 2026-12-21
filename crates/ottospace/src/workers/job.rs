//! A task run on a worker (`docs/ai/remote-workers/plan.md` §7): `Remote`, the conversation's
//! `Process`, and the link's book of jobs, what each still has to send and what came back.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use ottospace_agents::{Event, Input, Process, Untrusted};
use ottospace_core::activity::Station;
use ottospace_core::transcript::{By, Outcome, Status};
use ottospace_core::workers::WorkerId;
use ottospace_link::msg::{self, JobId, Rejection, ToWorker};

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

/// The link's end of a job. `start`: its `Start`, sent again at each connection until answered
/// (the worker's journal makes a retry safe). `queued`: what waits for the worker's link.
struct Job {
    worker: WorkerId,
    tx: Sender<Event>,
    reaped: Arc<AtomicBool>,
    start: ToWorker,
    answered: bool,
    seq: u64,
    queued: Vec<ToWorker>,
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
        let queued = Vec::new();
        let entry = Job { worker, tx, reaped: reaped.clone(), start, answered: false, seq: 0, queued };
        self.jobs.insert(job.clone(), entry);
        Some(Remote { worker, job, events, out: self.out.clone(), reaped, op: AtomicU64::new(0) })
    }

    /// What the conversations asked, queued on their jobs.
    pub(crate) fn take_asked(&mut self) {
        while let Ok((job, msg)) = self.asked.try_recv() {
            if let Some(j) = self.jobs.get_mut(&job) {
                j.queued.push(msg);
            }
        }
    }

    /// What `worker` should be sent now, its link up: on `connected`, each unanswered `Start`
    /// again and a `Resume` for each answered job (the worker replays what was not acked).
    pub(crate) fn outgoing(&mut self, worker: WorkerId, connected: bool) -> Vec<ToWorker> {
        let mut out = Vec::new();
        for (job, j) in self.jobs.iter_mut().filter(|(_, j)| j.worker == worker) {
            if connected {
                out.push(if j.answered { ToWorker::Resume { job: job.clone() } } else { j.start.clone() });
            }
            out.append(&mut j.queued);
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
                say(
                    j,
                    Event::Note { text: Untrusted::carried(&format!("The worker refused it: {}.", refused(&reason))) },
                );
                return self.end(&job, None);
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
                say(j, Event::Note { text: Untrusted::carried(text) });
            }
            M::Gap { .. } | M::Snapshot { .. } => {
                say(j, Event::Note { text: Untrusted::carried("Some of its output was lost while away.") });
            }
            M::Survivors { pids, .. } => {
                let text = format!("{} of its processes outlived it on the worker.", pids.len());
                say(j, Event::Note { text: Untrusted::carried(&text) });
            }
            M::Exited { code, signal, .. } => {
                j.answered = true;
                let ack = ToWorker::Ack { job: job.clone(), seq: j.seq };
                return [self.end(&job, Some((code, signal))), vec![ack]].concat();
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
                drop(j.tx.send(Event::Note { text: Untrusted::carried(text) }));
            }
            self.end(&job, None);
        }
    }

    /// The job ends: its conversation hears `Exited`.
    fn end(&mut self, job: &JobId, exit: Option<(Option<i32>, Option<i32>)>) -> Vec<ToWorker> {
        if let Some(j) = self.jobs.remove(job) {
            let (code, signal) = exit.unwrap_or((None, None));
            drop(j.tx.send(Event::Exited { code, signal, stderr: Untrusted::default() }));
            j.reaped.store(true, Ordering::Relaxed);
        }
        Vec::new()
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

/// A worker's event as the conversation reads it: its text untrusted, names checked again.
fn event_of(event: msg::Event) -> Option<Event> {
    use msg::Event as E;
    let text = |t: &str| Untrusted::carried(t);
    Some(match event {
        E::Started { model, mode } => Event::Started { session: None, model, mode },
        E::TurnStarted => Event::TurnStarted,
        E::TextDelta { text: t } => Event::TextDelta { text: text(&t) },
        E::Text { text: t } => Event::Text { text: text(&t) },
        E::ToolStart { id, parent, tool, station, label, detail } => Event::ToolStart {
            id,
            parent,
            tool,
            station: Station::named(&station).unwrap_or(Station::Other),
            label,
            detail: text(&detail),
            diff: None,
            gist: None,
        },
        E::ToolEnd { id, failed, output } => Event::ToolEnd { id, failed, output: text(&output) },
        E::Subtask { id, description } => Event::Subtask { id, description: text(&description) },
        E::SubtaskEnded { id, status, summary } => {
            Event::SubtaskEnded { id, status: Status::named(Some(&status)), summary: text(&summary) }
        }
        E::Note { text: t } => Event::Note { text: text(&t) },
        E::DeniedBy { tool, by } => Event::DeniedBy { tool, by: by_named(&by) },
        E::ModelFallback { from, to } => Event::ModelFallback { from, to },
        // Its approval comes as `Pending`.
        E::Permission { .. } | E::PermissionClosed { .. } => return None,
        E::AutoDenied { tool, label, reason: _, detail } => {
            Event::AutoDenied { tool, label, reason: "denied on the worker", detail: text(&detail) }
        }
        E::Usage { context, window, cost_micro_usd, output } => {
            Event::Usage { context, window, cost_micro_usd, output }
        }
        E::Compaction => Event::Compaction,
        E::TurnFinished { outcome } => Event::TurnFinished {
            outcome: match outcome.as_str() {
                "completed" => Outcome::Completed,
                "interrupted" => Outcome::Interrupted,
                other => Outcome::Failed { kind: other.strip_prefix("failed:").unwrap_or("other").into() },
            },
        },
        E::Error { kind, retrying } => Event::Error { kind, retrying },
        E::Unknown { kind } => Event::Unknown { kind },
    })
}

fn by_named(name: &str) -> By {
    match name {
        "settings" => By::Settings,
        "mode" => By::Mode,
        "auto_mode" => By::AutoMode,
        "hook" => By::Hook,
        "folder" => By::Folder,
        "safety" => By::Safety,
        "sandbox" => By::Sandbox,
        "nobody" => By::Nobody,
        _ => By::Other,
    }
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
    fn a_start_is_sent_until_answered_then_its_job_resumes() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), start("a")).unwrap();
        assert_eq!(jobs.outgoing(WorkerId(2), true), [], "another worker's");
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")]);
        assert_eq!(jobs.outgoing(WorkerId(1), true), [start("a")], "again at the next connection");
        jobs.heard(WorkerId(1), ToMain::Accepted { job: JobId("a".into()) });
        assert_eq!(jobs.outgoing(WorkerId(1), true), [ToWorker::Resume { job: JobId("a".into()) }]);
        remote.send(Input::Send { text: "more".into(), images: Vec::new() }).unwrap();
        jobs.take_asked();
        let sent = ToWorker::Send { job: JobId("a".into()), op: 0, text: "more".into() };
        assert_eq!(jobs.outgoing(WorkerId(1), false), [sent], "queued until its link is up");
        assert_eq!(jobs.of(WorkerId(1)), [JobId("a".into())]);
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
    fn a_refused_start_ends_its_conversation_saying_why() {
        let mut jobs = Jobs::default();
        let remote = jobs.start(WorkerId(1), start("a")).unwrap();
        jobs.heard(WorkerId(1), ToMain::Rejected { job: JobId("a".into()), reason: Rejection::Alias });
        let said: Vec<Event> = remote.events().try_iter().collect();
        assert!(matches!(&said[..], [Event::Note { text }, Event::Exited { .. }] if text.text().contains("folder")));
        assert!(remote.reaped());
    }
}
