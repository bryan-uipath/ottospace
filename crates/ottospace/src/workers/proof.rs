//! Evidence jobs' agents attach on their workers (`docs/ai/remote-workers/plan.md` §12), taken here a part at a
//! time, then kept as a local agent's is (`evidence::Workspace::keep_sent`). What a worker sends is untrusted.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};

use ottospace_core::capture::plain;
use ottospace_core::evidence::{self, Kind, MAX_BYTES, MAX_SUBJECT, MAX_SUMMARY, Proof};
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::WorkerId;
use ottospace_link::msg::{self, JobId, ToMain, ToWorker};
use ottospace_moves::land::Incoming;

use crate::web::MAX_PAGE;

/// The most of a file's name kept.
const MAX_NAME: usize = 255;
/// The longest path of its own kept, in bytes.
const MAX_PATH: usize = 4096;

/// Names each piece's file on its way.
static LAST: AtomicU64 = AtomicU64::new(0);

/// A piece all here, its bytes in a file of no name. `proof`: what is known of it before it is kept.
#[derive(Debug)]
pub(crate) struct Sent {
    pub(crate) from: (WorkerId, JobId),
    pub(crate) n: u64,
    pub(crate) proof: Proof,
    pub(crate) file: File,
}

struct Coming {
    n: u64,
    proof: Proof,
    size: u64,
    pack: Incoming,
}

/// The pieces on their way, one a job.
#[derive(Default)]
pub(crate) struct Proofs {
    coming: HashMap<(WorkerId, JobId), Coming>,
    /// Those all here, being written (`kept` ends it): their jobs' next is refused, so a worker queues no more
    /// than one a job, whatever connection it is on.
    keeping: HashSet<(WorkerId, JobId)>,
}

impl Proofs {
    /// What `worker` said of a piece: what to send back, and the piece once all of it is here. `task`: the one
    /// whose job on that worker it is.
    pub(crate) fn heard(
        &mut self,
        worker: WorkerId,
        msg: &ToMain,
        task: impl Fn(&JobId) -> Option<TaskId>,
    ) -> (Option<ToWorker>, Option<Sent>) {
        let (ToMain::Evidence { job, n, .. } | ToMain::EvidencePart { job, n, .. }) = msg else { return (None, None) };
        let key = (worker, job.clone());
        let refused = |why: String| (Some(ToWorker::EvidenceKept { job: job.clone(), n: *n, why: Some(why) }), None);
        let (part, data, last) = match msg {
            ToMain::EvidencePart { part, data, last, .. } => (*part, data, *last),
            ToMain::Evidence { what, .. } => {
                // The one before was given up.
                self.coming.remove(&key);
                return match self.begun(&key, *n, what, task(job)) {
                    Ok(coming) => {
                        self.coming.insert(key, coming);
                        (None, None)
                    }
                    Err(why) => refused(why),
                };
            }
            _ => return (None, None),
        };
        // A part of one refused or given up: said once already.
        if self.coming.get(&key).is_none_or(|c| c.n != *n || task(job) != Some(c.proof.task)) {
            return (None, None);
        }
        let Some(mut coming) = self.coming.remove(&key) else { return (None, None) };
        let fits = coming.pack.part(part, data, last) && coming.pack.size() <= coming.size;
        if !fits || (last && coming.pack.size() != coming.size) {
            return refused("it did not arrive whole".into());
        }
        if !last {
            self.coming.insert(key, coming);
            return (Some(ToWorker::EvidenceGot { job: job.clone(), n: *n, part }), None);
        }
        let Some(file) = coming.pack.pack() else { return refused("it did not arrive whole".into()) };
        self.keeping.insert(key.clone());
        (None, Some(Sent { from: key, n: *n, proof: coming.proof, file }))
    }

    fn begun(
        &self,
        key: &(WorkerId, JobId),
        n: u64,
        what: &msg::Evidence,
        task: Option<TaskId>,
    ) -> Result<Coming, String> {
        let task = task.ok_or("no task here runs that job")?;
        if self.keeping.contains(key) {
            return Err("the one before is still being written".into());
        }
        let proof = checked(task, what)?;
        let at = format!("ottospace-proof-{}-{}", std::process::id(), LAST.fetch_add(1, Ordering::Relaxed));
        let pack = Incoming::new(&std::env::temp_dir().join(at)).map_err(|e| format!("not kept: {e}"))?;
        Ok(Coming { n, proof, size: what.size, pack })
    }

    /// A `Sent` piece is kept, or not: its job's next may come.
    pub(crate) fn kept(&mut self, from: &(WorkerId, JobId)) {
        self.keeping.remove(from);
    }

    /// Those whose worker's link dropped, or whose job ended, take no more.
    pub(crate) fn keep(&mut self, comes: impl Fn(WorkerId, &JobId) -> bool) {
        self.coming.retain(|(worker, job), _| comes(*worker, job));
    }
}

/// `what` as this Mac takes it for `task`, or why not: `task_evidence`'s rules again, then its text cleaned of what
/// does not show. Of no code known: its tree is there.
fn checked(task: TaskId, what: &msg::Evidence) -> Result<Proof, String> {
    let kind = serde_json::from_value(what.kind.as_str().into()).ok();
    // A snippet is no file.
    let kind =
        kind.filter(|kind| *kind != Kind::Snippet).ok_or("it takes tests, a screenshot, a demo or an html page")?;
    let role = match what.role.as_deref() {
        Some(role) => Some(serde_json::from_value(role.into()).map_err(|_| "a role is before or after")?),
        None => None,
    };
    if what.name.contains(['/', '\\']) || what.name.chars().count() > MAX_NAME {
        return Err("its name is a file's, no path".into());
    }
    // A page of ours reads no more.
    let most = if kind == Kind::Html { MAX_PAGE } else { MAX_BYTES };
    if what.size == 0 || what.size > most {
        return Err(format!("it is empty or larger than {} MB", most >> 20));
    }
    let fault = |name: &str, summary: &str, subject: Option<&str>| {
        evidence::refusal(kind, name, summary, subject, role).map_or(Ok(()), Err)
    };
    fault(&what.name, &what.summary, what.subject.as_deref())?;
    let (name, summary) = (plain(&what.name, MAX_NAME), plain(&what.summary, MAX_SUMMARY));
    let subject = what.subject.as_deref().map(|subject| plain(subject, MAX_SUBJECT));
    // Nothing of it showed.
    fault(&name, &summary, subject.as_deref())?;
    // What a reply calls it by; a path it could not be is dropped.
    let there = what
        .there
        .as_ref()
        .filter(|at| [&at.said, &at.path, &at.root].iter().all(|part| part.len() <= MAX_PATH) && !at.root.is_empty());
    let there = there.and_then(|at| {
        let path = evidence::there(&at.path, &at.root)?;
        Some(evidence::There { said: at.said.clone(), path, root: at.root.clone() })
    });
    Ok(Proof {
        task,
        n: 0,
        kind,
        summary,
        name,
        file: String::new(),
        commit: None,
        dirty: false,
        tree: None,
        at: 0,
        created: None,
        subject,
        role,
        verdict: None,
        text: None,
        there,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    use super::*;

    const ONE: WorkerId = WorkerId(1);

    fn what(kind: &str, name: &str, size: u64) -> msg::Evidence {
        let (kind, name, summary) = (kind.into(), name.into(), "It works".into());
        msg::Evidence {
            kind,
            name,
            summary,
            subject: Some("menu".into()),
            role: None,
            size,
            there: Some(msg::There { said: "./out/a.png".into(), path: "./out/a.png".into(), root: "/w".into() }),
        }
    }

    fn job() -> JobId {
        JobId("j".into())
    }

    fn begins(n: u64, what: msg::Evidence) -> ToMain {
        ToMain::Evidence { job: job(), n, what }
    }

    fn part(n: u64, part: u32, bytes: &[u8], last: bool) -> ToMain {
        ToMain::EvidencePart { job: job(), n, part, data: STANDARD.encode(bytes), last }
    }

    fn task(of: &JobId) -> Option<TaskId> {
        (of.0 == "j").then_some(7)
    }

    fn why(heard: (Option<ToWorker>, Option<Sent>)) -> String {
        let (Some(ToWorker::EvidenceKept { why: Some(why), .. }), None) = heard else { panic!("{heard:?}") };
        why
    }

    #[test]
    fn a_piece_comes_whole_in_its_parts_and_is_its_jobs_tasks() {
        let mut proofs = Proofs::default();
        assert!(matches!(proofs.heard(ONE, &begins(1, what("screenshot", "a.png", 5)), task), (None, None)));
        assert!(
            matches!(proofs.heard(WorkerId(2), &part(1, 0, b"abc", false), task), (None, None)),
            "another worker's"
        );
        let (got, None) = proofs.heard(ONE, &part(1, 0, b"abc", false), task) else { panic!() };
        assert_eq!(got, Some(ToWorker::EvidenceGot { job: job(), n: 1, part: 0 }));
        let (None, Some(mut sent)) = proofs.heard(ONE, &part(1, 1, b"de", true), task) else { panic!() };
        let mut bytes = Vec::new();
        sent.file.read_to_end(&mut bytes).unwrap();
        assert_eq!((sent.proof.task, &sent.from, sent.n, &bytes[..]), (7, &(ONE, job()), 1, &b"abcde"[..]));
        assert_eq!((sent.proof.kind, sent.proof.name.as_str()), (Kind::Screenshot, "a.png"));
        assert_eq!(sent.proof.there.map(|at| at.path).as_deref(), Some("out/a.png"));
        // Its next waits for this one to be written: none queues.
        let next = begins(2, what("screenshot", "b.png", 5));
        assert!(why(proofs.heard(ONE, &next, task)).contains("still being written"));
        proofs.kept(&sent.from);
        assert!(matches!(proofs.heard(ONE, &next, task), (None, None)));
        // Its job ended meanwhile.
        assert!(matches!(proofs.heard(ONE, &part(2, 0, b"abcde", true), |_| None), (None, None)));
    }

    #[test]
    fn what_a_worker_says_of_a_piece_is_checked_again() {
        let mut proofs = Proofs::default();
        let mut refused = |what: msg::Evidence, says: &str| {
            let why = why(proofs.heard(ONE, &begins(1, what.clone()), task));
            assert!(why.contains(says), "{what:?}: {why}");
        };
        refused(what("html", "a.png", 5), ".html");
        refused(what("html", "a.html", MAX_PAGE + 1), "16 MB");
        refused(what("snippet", "a.txt", 5), "it takes");
        refused(what("secret", "a.png", 5), "it takes");
        refused(what("screenshot", "a.sh", 5), ".png");
        refused(what("screenshot", "../a.png", 5), "no path");
        refused(what("screenshot", "a.png", 0), "empty");
        refused(what("screenshot", "a.png", MAX_BYTES + 1), "50 MB");
        refused(msg::Evidence { summary: "é".repeat(MAX_SUMMARY + 1), ..what("demo", "a.mp4", 5) }, "longer");
        refused(msg::Evidence { summary: "a\nb".into(), ..what("demo", "a.mp4", 5) }, "one line");
        refused(msg::Evidence { role: Some("during".into()), ..what("demo", "a.mp4", 5) }, "before or after");
        refused(msg::Evidence { summary: "\u{202e}".into(), ..what("demo", "a.mp4", 5) }, "empty");
        let hidden = msg::Evidence { summary: "a\u{202e}b\u{1b}c".into(), ..what("demo", "a.mp4", 5) };
        assert_eq!(checked(7, &hidden).unwrap().summary, "abc");
        let other = ToMain::Evidence { job: JobId("k".into()), n: 1, what: what("demo", "a.mp4", 5) };
        assert!(why(proofs.heard(ONE, &other, task)).contains("no task"));
        assert!(proofs.coming.is_empty());
    }

    /// More bytes than said, fewer, or a part out of turn: refused once, and what follows of it is nothing.
    #[test]
    fn a_piece_not_as_it_said_is_refused() {
        for (n, bytes, last) in [(0, &b"abcdef"[..], false), (0, b"abc", true), (1, b"abc", false)] {
            let mut proofs = Proofs::default();
            proofs.heard(ONE, &begins(1, what("screenshot", "a.png", 5)), task);
            assert!(why(proofs.heard(ONE, &part(1, n, bytes, last), task)).contains("whole"));
            assert!(matches!(proofs.heard(ONE, &part(1, n + 1, b"x", true), task), (None, None)));
        }
        // Given up for a newer one, or its job gone.
        let mut proofs = Proofs::default();
        proofs.heard(ONE, &begins(1, what("screenshot", "a.png", 5)), task);
        proofs.heard(ONE, &begins(2, what("screenshot", "b.png", 5)), task);
        assert!(matches!(proofs.heard(ONE, &part(1, 0, b"abcde", true), task), (None, None)));
        assert!(matches!(
            proofs.heard(ONE, &part(2, 0, b"abc", false), task),
            (Some(ToWorker::EvidenceGot { .. }), None)
        ));
        proofs.keep(|_, _| false);
        assert!(matches!(proofs.heard(ONE, &part(2, 1, b"de", true), task), (None, None)));
    }
}
