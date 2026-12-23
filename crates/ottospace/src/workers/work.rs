//! A task's work on its way to a worker (`docs/ai/remote-workers/plan.md` §11), stage by stage: offered,
//! packed, sent a part at a time. Its git is `ottospace_moves::take`'s, each on a thread.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_agents::Untrusted;
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::{Moved, Work, WorkerId};
use ottospace_link::msg::{JobId, ToMain, ToWorker};
use ottospace_moves::take::{self, Snapshot, Whose};

/// How long a worker may take to answer an offer or a part.
const ANSWERS: Duration = Duration::from_secs(120);
/// The most of a worker's or git's reason said.
const WHY: usize = 300;

/// How each task's work ended: all there, or why not.
pub(crate) type Ended = (TaskId, Result<Moved, String>);

/// The tasks' work on its way to workers (`Effect::WorkSend`), one a worker (the core's rule).
pub(crate) struct Moves {
    going: Vec<Going>,
    tx: Sender<(JobId, Step)>,
    rx: Receiver<(JobId, Step)>,
}

struct Going {
    job: JobId,
    task: TaskId,
    worker: WorkerId,
    dir: PathBuf,
    alias: String,
    name: String,
    policy_rev: u64,
    stage: Stage,
    /// When the worker was last asked something.
    asked: Instant,
}

enum Stage {
    /// git works on a thread.
    Git,
    Offered(Snapshot),
    Parts {
        work: Snapshot,
        pack: Vec<u8>,
        commits: usize,
        n: u32,
    },
}

/// What a thread's git made.
enum Step {
    Snapshot(Result<Snapshot, String>),
    Pack(Snapshot, Result<(Vec<u8>, usize), String>),
}

impl Moves {
    pub(crate) fn new() -> Self {
        let (tx, rx) = channel();
        Self { going: Vec::new(), tx, rx }
    }

    /// Begins: its checkout read on a thread, then offered (`step`).
    pub(crate) fn start(&mut self, of: (TaskId, WorkerId, u64), alias: &str, dir: &str, name: &str) -> Option<Ended> {
        let (task, worker, policy_rev) = of;
        let Some(id) = crate::talk::new_uuid() else { return Some((task, Err("no random bytes for a job id".into()))) };
        let (job, dir) = (JobId(id), PathBuf::from(dir));
        self.going.retain(|g| g.task != task && g.worker != worker);
        let (alias, name, asked) = (alias.to_string(), name.to_string(), Instant::now());
        let at = dir.clone();
        let stage = Stage::Git;
        self.going.push(Going { job: job.clone(), task, worker, dir, alias, name, policy_rev, stage, asked });
        self.git(job, move || Step::Snapshot(take::snapshot(&at, Whose::User)));
        None
    }

    fn git(&self, job: JobId, run: impl FnOnce() -> Step + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((job, run()));
            ottospace_mac::wake::post();
        });
    }

    /// Those stopped meanwhile (`Model::work_goes`) send no more.
    pub(crate) fn keep(&mut self, goes: impl Fn(TaskId) -> bool) {
        self.going.retain(|g| goes(g.task));
    }

    fn at(&self, job: &JobId) -> Option<usize> {
        self.going.iter().position(|g| g.job == *job)
    }

    /// What git made since, and who has not answered: what to send, and which moves ended.
    pub(crate) fn step(&mut self) -> (Vec<(WorkerId, ToWorker)>, Vec<Ended>) {
        let (mut out, mut ended) = (Vec::new(), Vec::new());
        while let Ok((job, step)) = self.rx.try_recv() {
            // Stopped meanwhile.
            let Some(at) = self.at(&job) else { continue };
            let g = &mut self.going[at];
            g.asked = Instant::now();
            let made = match step {
                Step::Snapshot(made) => made.map(|work| {
                    let (alias, commits) = (g.alias.clone(), work.offer.clone());
                    g.stage = Stage::Offered(work);
                    ToWorker::Offer { job, alias, policy_rev: g.policy_rev, commits }
                }),
                Step::Pack(work, made) => made.map(|(pack, commits)| {
                    let first = part(&job, &pack, 0);
                    g.stage = Stage::Parts { work, pack, commits, n: 0 };
                    first
                }),
            };
            match made {
                Ok(msg) => out.push((g.worker, msg)),
                Err(why) => ended.push(self.end(at, Err(why))),
            }
        }
        let late = |g: &Going| !matches!(g.stage, Stage::Git) && g.asked.elapsed() > ANSWERS;
        while let Some(at) = self.going.iter().position(late) {
            ended.push(self.end(at, Err("it did not answer".into())));
        }
        (out, ended)
    }

    /// A worker's answer to an offer or a part, or its refusal. Untrusted.
    pub(crate) fn heard(&mut self, worker: WorkerId, msg: &ToMain) -> (Option<ToWorker>, Option<Ended>) {
        let (ToMain::Has { job, .. } | ToMain::Took { job, .. } | ToMain::Rejected { job, .. }) = msg else {
            return (None, None);
        };
        let Some(at) = self.at(job).filter(|at| self.going[*at].worker == worker) else { return (None, None) };
        let g = &mut self.going[at];
        match (msg, std::mem::replace(&mut g.stage, Stage::Git)) {
            (ToMain::Has { commits, .. }, Stage::Offered(work)) => {
                let (dir, has, job) = (g.dir.clone(), commits.clone(), g.job.clone());
                self.git(job, move || {
                    let made = take::pack(&dir, Whose::User, &work, &has);
                    Step::Pack(work, made)
                });
                (None, None)
            }
            (ToMain::Took { n: took, .. }, Stage::Parts { work, pack, commits, n }) if *took == n => {
                g.asked = Instant::now();
                if take::part(&pack, n).1 {
                    let moved = Moved {
                        job: g.job.0.clone(),
                        work: Work { name: g.name.clone(), commit: work.commit, head: work.head },
                        commits,
                        files: work.files,
                    };
                    return (None, Some(self.end(at, Ok(moved))));
                }
                let next = part(&g.job, &pack, n + 1);
                g.stage = Stage::Parts { work, pack, commits, n: n + 1 };
                (Some(next), None)
            }
            (ToMain::Rejected { reason, .. }, _) => (None, Some(self.end(at, Err(super::job::refused(reason))))),
            // Out of turn: as before.
            (_, stage) => {
                g.stage = stage;
                (None, None)
            }
        }
    }

    /// `worker`'s link dropped: what it had of the pack is not gone on with.
    pub(crate) fn lost(&mut self, worker: WorkerId) -> Option<Ended> {
        let at = self.going.iter().position(|g| g.worker == worker)?;
        Some(self.end(at, Err("its connection dropped".into())))
    }

    fn end(&mut self, at: usize, how: Result<Moved, String>) -> Ended {
        let cut = |why: String| Untrusted::carried(&why, WHY).text().replace('\n', " ");
        (self.going.remove(at).task, how.map_err(cut))
    }
}

fn part(job: &JobId, pack: &[u8], n: u32) -> ToWorker {
    let (data, last) = take::part(pack, n);
    ToWorker::Part { job: job.clone(), n, data, last }
}

#[cfg(test)]
mod tests {
    use ottospace_link::msg::PART;

    use super::*;

    /// A repository with one commit, in a folder removed when dropped.
    fn repo() -> (Scratch, PathBuf) {
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let app = std::env::temp_dir().join(format!("ottospace-work-{}-{seq}", std::process::id()));
        std::fs::create_dir(&app).unwrap();
        let scratch = Scratch(app.clone());
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
            assert!(crate::child::git(&app).args(who).args(args).output().unwrap().status.success());
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        (scratch, app)
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A move until it sends something or ends: git's thread answers on its own time.
    fn next(moves: &mut Moves) -> (Vec<(WorkerId, ToWorker)>, Vec<Ended>) {
        for _ in 0..1_000 {
            let (out, ended) = moves.step();
            if !out.is_empty() || !ended.is_empty() {
                return (out, ended);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("git never answered");
    }

    /// Offered, packed past what the worker has, sent a part at a time; another worker's words are not its.
    #[test]
    fn work_goes_a_part_at_a_time_and_ends_once() {
        let (_scratch, app) = repo();
        // Past one part, and not to be packed smaller.
        let mut noise = vec![0u8; PART + PART / 2];
        let mut x = 1u64;
        for byte in &mut noise {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *byte = (x >> 56) as u8;
        }
        std::fs::write(app.join("noise"), noise).unwrap();
        let (one, two) = (WorkerId(1), WorkerId(2));
        let mut moves = Moves::new();
        assert!(moves.start((7, one, 3), "app", app.to_str().unwrap(), "Fix it").is_none());
        let (out, _) = next(&mut moves);
        let [(to, ToWorker::Offer { job, alias, policy_rev: 3, commits })] = &out[..] else { panic!("{out:?}") };
        assert_eq!((*to, alias.as_str(), commits.len()), (one, "app", 1));
        let has = ToMain::Has { job: job.clone(), commits: commits.clone() };
        assert!(matches!(moves.heard(two, &has), (None, None)));
        moves.heard(one, &has);
        let (out, _) = next(&mut moves);
        assert!(matches!(&out[..], [(_, ToWorker::Part { n: 0, last: false, .. })]));
        let took = |n| ToMain::Took { job: job.clone(), n };
        assert!(matches!(moves.heard(one, &took(1)), (None, None)), "out of turn");
        assert!(matches!(moves.heard(one, &took(0)), (Some(ToWorker::Part { n: 1, last: true, .. }), None)));
        let (_, Some((7, Ok(moved)))) = moves.heard(one, &took(1)) else { panic!("not whole") };
        assert_eq!((moved.job.as_str(), moved.commits, moved.files), (job.0.as_str(), 0, 1));
        assert!(moves.lost(one).is_none(), "ended");
        // Stopped: nothing more of it goes.
        moves.start((7, one, 3), "app", app.to_str().unwrap(), "Fix it");
        moves.keep(|_| false);
        assert!(moves.lost(one).is_none());
    }

    #[test]
    fn a_refusal_and_a_lost_link_say_why() {
        use ottospace_link::msg::Rejection;
        let (_scratch, app) = repo();
        let mut moves = Moves::new();
        moves.start((7, WorkerId(1), 3), "app", app.to_str().unwrap(), "Fix it");
        let (out, _) = next(&mut moves);
        let [(_, ToWorker::Offer { job, .. })] = &out[..] else { panic!("{out:?}") };
        let no = ToMain::Rejected { job: job.clone(), reason: Rejection::Work { why: "no\nroom".into() } };
        assert!(matches!(moves.heard(WorkerId(1), &no), (None, Some((7, Err(why)))) if why.contains("no room")));
        moves.start((7, WorkerId(1), 3), "app", app.to_str().unwrap(), "Fix it");
        assert!(matches!(moves.lost(WorkerId(1)), Some((7, Err(_)))));
    }
}
