//! The worktree of a machine's task on show, looked at (`docs/ai/remote-workers/plan.md` §13): asked for when
//! `Model::look_asked` says another is due, taken a part at a time, kept in a repository of ours that borrows from
//! the user's (`land::look`), where background reads find it (`child::read_also`). What the worker sends is untrusted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_agents::Untrusted;
use ottospace_core::model::looks::{Asked, Now};
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::WorkerId;
use ottospace_link::msg::{JobId, LOOKS, ToMain, ToWorker};
use ottospace_moves::{land, take};

/// Between two while the code view is open: its agent in a turn, or not. And the least after anything changed.
const BUSY: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(60);
const LEAST: Duration = Duration::from_secs(2);
/// How long a worker may take to pack it, and to send a part.
const ANSWERS: Duration = Duration::from_secs(180);
/// The most of a reason said.
const WHY: usize = 200;
/// Its asks are told from *Bring back*'s by this bit (`ToMain::Work::ask`).
const OURS: u64 = 1 << 62;

/// The commit a look ends at, and the one its change is from.
type At = (String, Option<String>);
/// What a look came to.
pub(crate) type Looked = (TaskId, Result<At, String>);

pub(crate) struct Looks {
    /// Where each job's is kept.
    kept: PathBuf,
    going: Option<Going>,
    /// The task on show and how things are with it; `stirred`: other than when its last look began.
    shown: Option<(TaskId, Now)>,
    stirred: bool,
    /// The jobs whose looks stay, once those of others are gone; `sweeping`: they are going.
    jobs: Option<Vec<String>>,
    sweeping: bool,
    seen: HashMap<TaskId, Seen>,
    last: u64,
    tx: Sender<(u64, Step)>,
    rx: Receiver<(u64, Step)>,
}

/// A task's looks so far.
struct Seen {
    job: String,
    dir: String,
    /// What is kept of it.
    at: Option<At>,
    /// The last one: when it ended, how long it took, whether it failed.
    last: Option<(Instant, Duration, bool)>,
}

struct Going {
    id: u64,
    of: Asked,
    stage: Stage,
    began: Instant,
    asked: Instant,
}

enum Stage {
    /// git, on a thread.
    Git,
    Asked,
    /// `pack`: none, it is as before, and its parts go nowhere.
    Parts {
        at: At,
        head: String,
        pack: Option<land::Incoming>,
    },
}

enum Step {
    /// What an earlier run kept of a task's.
    Kept(TaskId, Option<At>),
    Commits(Result<Vec<String>, String>),
    Landed(Result<At, String>),
    Swept,
}

impl Looks {
    pub(crate) fn new(kept: PathBuf) -> Self {
        let (tx, rx) = channel();
        let (going, shown, jobs) = (None, None, None);
        Self { kept, going, shown, stirred: false, jobs, sweeping: false, seen: HashMap::new(), last: 0, tx, rx }
    }

    /// `jobs`, each with its task: those tasks have on a machine now. What is kept of others goes, an earlier run's too.
    pub(crate) fn keep(&mut self, jobs: Vec<(TaskId, String)>) {
        // Not while one is on its way: it could be of a job these lack.
        if self.sweeping || self.going.is_some() {
            return;
        }
        let of = |jobs: &[(TaskId, String)]| jobs.iter().map(|(_, job)| job.clone()).collect::<Vec<_>>();
        let now = of(&jobs);
        if self.jobs.as_ref() == Some(&now) {
            return;
        }
        self.seen.retain(|task, seen| jobs.iter().any(|(id, job)| (id, job) == (task, &seen.job)));
        self.read_also();
        (self.jobs, self.sweeping) = (Some(now.clone()), true);
        let kept = self.kept.clone();
        self.git(move || {
            land::unlook(&kept, &now);
            Step::Swept
        });
    }

    /// Background reads of each one's checkout find what is kept of it.
    fn read_also(&self) {
        let of = |seen: &Seen| {
            seen.at.as_ref()?;
            Some((Path::new(&seen.dir).canonicalize().ok()?, land::look_objects(&self.kept, &seen.job)?))
        };
        crate::child::read_also(self.seen.values().filter_map(of).collect());
    }

    fn git(&self, run: impl FnOnce() -> Step + Send + 'static) {
        let (tx, id) = (self.tx.clone(), self.last);
        std::thread::spawn(move || {
            let _ = tx.send((id, run()));
            ottospace_mac::wake::post();
        });
    }

    /// Each tick: a look begun if one is due (`of`; `version`: its worker's), gone on with, or ended. `free`: a worker
    /// can be looked at now (`Model::look_free`).
    pub(crate) fn step(
        &mut self,
        of: Option<Asked>,
        version: u32,
        free: impl Fn(WorkerId) -> bool,
    ) -> (Option<(WorkerId, ToWorker)>, Vec<Looked>) {
        let (mut out, mut ended) = (None, Vec::new());
        // One under way ends, another task on show or not: its worker would refuse the next till then.
        self.going.take_if(|g| !free(g.of.worker));
        let shown = of.as_ref().map(|of| (of.task, of.now));
        self.stirred |= shown != self.shown;
        self.shown = shown;
        while let Ok((id, step)) = self.rx.try_recv() {
            // One already looked at is newer.
            if let Step::Kept(task, at) = &step {
                let seen = self.seen.get_mut(task).filter(|seen| seen.at.is_none());
                if let Some((seen, at)) = seen.zip(at.clone()) {
                    seen.at = Some(at.clone());
                    self.read_also();
                    ended.push((*task, Ok(at)));
                }
                continue;
            }
            self.sweeping &= !matches!(step, Step::Swept);
            let Some(g) = self.going.as_mut().filter(|g| g.id == id) else {
                // Written after its job's went, maybe: they are gone through again.
                if matches!(step, Step::Landed(_)) {
                    self.jobs = None;
                }
                continue;
            };
            match step {
                Step::Commits(Ok(commits)) if !commits.is_empty() => {
                    (g.stage, g.asked) = (Stage::Asked, Instant::now());
                    let job = JobId(g.of.job.clone());
                    out = Some((g.of.worker, ToWorker::Fetch { job, ask: OURS | id, commits, look: true }));
                }
                Step::Commits(made) => {
                    let why = made.err().unwrap_or_else(|| "its repository here has no commit".into());
                    ended.extend(self.end(Err(why)));
                }
                Step::Landed(made) => ended.extend(self.end(made)),
                Step::Kept(..) | Step::Swept => {}
            }
        }
        if self.going.as_ref().is_some_and(|g| !matches!(g.stage, Stage::Git) && g.asked.elapsed() > ANSWERS) {
            ended.extend(self.end(Err("it did not answer".into())));
        }
        if let Some(of) = of.filter(|_| self.going.is_none() && !self.sweeping) {
            ended.extend(self.begin(of, version));
        }
        (out, ended)
    }

    fn begin(&mut self, of: Asked, version: u32) -> Option<Looked> {
        let job = |seen: &Seen| (&seen.job, &seen.dir) == (&of.job, &of.dir);
        if !self.seen.get(&of.task).is_some_and(job) {
            // First what an earlier run kept: its machine may be away.
            let (task, job, kept) = (of.task, of.job.clone(), self.kept.clone());
            self.seen.insert(task, Seen { job: job.clone(), dir: of.dir, at: None, last: None });
            self.git(move || Step::Kept(task, land::looked(&kept, &job)));
            return None;
        }
        let seen = self.seen.get_mut(&of.task)?;
        let due = seen.last.is_none_or(|(at, took, failed)| {
            let every = if of.now.busy { BUSY } else { IDLE };
            let past = at.elapsed();
            past >= took * 3 && ((self.stirred && past >= LEAST) || ((of.now.open || failed) && past >= every))
        });
        if !due || !of.now.free {
            return None;
        }
        if version < LOOKS {
            (seen.last, self.stirred) = (Some((Instant::now(), Duration::ZERO, true)), false);
            return Some((of.task, Err("its worker is older: set it up again in Machines".into())));
        }
        (self.last, self.stirred) = (self.last + 1, false);
        let (id, dir, now) = (self.last, PathBuf::from(&of.dir), Instant::now());
        self.going = Some(Going { id, of, stage: Stage::Git, began: now, asked: now });
        self.git(move || Step::Commits(take::commits(&dir)));
        None
    }

    fn end(&mut self, how: Result<At, String>) -> Option<Looked> {
        let g = self.going.take()?;
        // Its task runs another job since: what came is not that one's.
        let seen = self.seen.get_mut(&g.of.task).filter(|seen| seen.job == g.of.job)?;
        seen.last = Some((Instant::now(), g.began.elapsed(), how.is_err()));
        if let Ok(at) = &how {
            seen.at = Some(at.clone());
            self.read_also();
        }
        Some((g.of.task, how.map_err(|why| Untrusted::carried(&why, WHY).text().replace('\n', " "))))
    }

    /// A worker's answer to what was asked of it. Untrusted.
    pub(crate) fn heard(&mut self, worker: WorkerId, msg: &ToMain) -> (Option<ToWorker>, Option<Looked>) {
        let none = (None, None);
        let (ToMain::Work { job, .. } | ToMain::Part { job, .. } | ToMain::Kept { job, .. }) = msg else { return none };
        let Some(g) = self.going.as_mut().filter(|g| g.of.worker == worker && g.of.job == job.0) else { return none };
        if matches!(msg, ToMain::Work { ask, .. } | ToMain::Kept { ask, .. } if *ask != OURS | g.id) {
            return none;
        }
        match (msg, std::mem::replace(&mut g.stage, Stage::Git)) {
            (ToMain::Work { commit, head, base, .. }, Stage::Asked) => {
                let at = (commit.clone(), base.clone());
                let same = self.seen.get(&g.of.task).is_some_and(|seen| seen.at.as_ref() == Some(&at));
                let file = std::env::temp_dir().join(format!("ottospace-look-{}-{}", std::process::id(), g.id));
                let pack = match (!same).then(|| land::Incoming::new(&file)).transpose() {
                    Ok(pack) => pack,
                    Err(e) => return (None, self.end(Err(format!("its pack: {e}")))),
                };
                (g.stage, g.asked) = (Stage::Parts { at, head: head.clone(), pack }, Instant::now());
                none
            }
            (ToMain::Part { n, data, last, .. }, Stage::Parts { at, head, mut pack }) => {
                if pack.as_mut().is_some_and(|pack| !pack.part(*n, data, *last)) {
                    return (None, self.end(Err("its parts are not in order, or too large".into())));
                }
                g.asked = Instant::now();
                let got = Some(ToWorker::Got { job: job.clone(), n: *n });
                if !*last {
                    g.stage = Stage::Parts { at, head, pack };
                    return (got, None);
                }
                let Some(pack) = pack else { return (got, self.end(Ok(at))) };
                let (dir, job, kept) = (PathBuf::from(&g.of.dir), g.of.job.clone(), self.kept.clone());
                self.git(move || {
                    let pack = pack.pack().ok_or_else(|| "it did not arrive whole".to_string());
                    Step::Landed(
                        pack.and_then(|pack| land::look(&kept, &job, &dir, (&at.0, &head, at.1.as_deref()), pack))
                            .map(|()| at),
                    )
                });
                (got, None)
            }
            (ToMain::Kept { why, .. }, Stage::Asked | Stage::Parts { .. }) => (None, self.end(Err(why.clone()))),
            // Out of turn: as before.
            (_, stage) => {
                g.stage = stage;
                none
            }
        }
    }

    /// `worker`'s link dropped: what came is not gone on with.
    pub(crate) fn lost(&mut self, worker: WorkerId) {
        self.going.take_if(|g| g.of.worker == worker && !matches!(g.stage, Stage::Git));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const ONE: WorkerId = WorkerId(1);

    fn git(at: &Path, args: &[&str]) -> String {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
        let out = crate::child::git(at).args(who).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn asked(dir: &Path, open: bool) -> Asked {
        let now = Now { free: true, busy: false, open };
        Asked { task: 7, worker: ONE, job: "j".into(), dir: dir.to_str().unwrap().into(), now }
    }

    /// Ticks until something is sent or said.
    fn next(looks: &mut Looks, of: &Asked) -> (Option<ToWorker>, Vec<Looked>) {
        for _ in 0..1_000 {
            let (out, ended) = looks.step(Some(of.clone()), LOOKS, |_| of.now.free);
            if out.is_some() || !ended.is_empty() {
                return (out.map(|(_, msg)| msg), ended);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("git never answered");
    }

    /// What the worker answers `msg` with, its job's worktree at `there`.
    fn answer(there: &Path, msg: Option<ToWorker>) -> [ToMain; 2] {
        let Some(ToWorker::Fetch { job, ask, commits, look: true }) = msg else { panic!("{msg:?}") };
        let there = there.canonicalize().unwrap();
        let (work, pack, count) = take::give(&there, &there, &commits).unwrap();
        let (data, last) = take::part(&pack, 0);
        let (base, files) = (take::base(&there, &work.head), work.files);
        let work =
            ToMain::Work { job: job.clone(), ask, commit: work.commit, head: work.head, commits: count, files, base };
        [work, ToMain::Part { job, n: 0, data, last }]
    }

    /// The machine's files come as a commit background reads of the checkout find: nothing of the repository here changes.
    /// The same files again are no other look; an earlier run's is there at once; gone with its job.
    #[test]
    fn a_look_is_a_commit_reads_find_and_nothing_else() {
        let dir = Scratch::dir(&format!("ottospace-looks-{}", std::process::id()));
        let (here, there) = (dir.join("app"), dir.join("there"));
        std::fs::create_dir(&here).unwrap();
        git(&here, &["init", "-q", "-b", "main"]);
        std::fs::write(here.join("a"), "one\n").unwrap();
        git(&here, &["add", "a"]);
        git(&here, &["commit", "-qm", "one"]);
        let one = git(&here, &["rev-parse", "HEAD"]);
        git(&dir, &["clone", "-q", "app", "there"]);
        git(&there, &["checkout", "-q", "-b", "fix"]);
        std::fs::write(there.join("a"), "two\n").unwrap();
        git(&there, &["commit", "-qam", "two"]);
        std::fs::write(there.join("new"), "new\n").unwrap();
        std::fs::write(here.join("mine"), "mine\n").unwrap();
        let state = || {
            (git(&here, &["status", "--porcelain"]), git(&here, &["for-each-ref"]), git(&here, &["worktree", "list"]))
        };
        let was = state();

        let (kept, of) = (dir.join("looks"), asked(&here, true));
        let mut looks = Looks::new(kept.clone());
        let (msg, _) = next(&mut looks, &of);
        let [work, part] = answer(&there, msg);
        assert_eq!(looks.heard(ONE, &work), (None, None));
        assert!(matches!(looks.heard(ONE, &part), (Some(ToWorker::Got { n: 0, .. }), None)));
        let (_, said) = next(&mut looks, &of);
        let [(7, Ok((at, Some(from))))] = &said[..] else { panic!("{said:?}") };
        assert_eq!(*from, one, "where it left main");
        let mut diff = crate::child::git_read(&here.canonicalize().unwrap());
        let diff = diff.args(["diff", "--name-only", from, at]).output().unwrap();
        assert_eq!(String::from_utf8(diff.stdout).unwrap(), "a\nnew\n");
        assert!(
            !crate::child::git(&here).args(["cat-file", "-e", at]).status().unwrap().success(),
            "not in the user's"
        );
        assert_eq!(state(), was);

        // Not again at once; the agent's turn over, it is: the same files, said with no git.
        let past =
            |looks: &mut Looks| looks.seen.get_mut(&7).unwrap().last = Some((Instant::now() - LEAST, LEAST / 9, false));
        past(&mut looks);
        assert!(looks.step(Some(of.clone()), LOOKS, |_| true).0.is_none() && looks.going.is_none());
        let busy = Asked { now: Now { busy: true, ..of.now }, ..of.clone() };
        let (msg, _) = next(&mut looks, &busy);
        let [work, part] = answer(&there, msg);
        looks.heard(ONE, &work);
        let (got, again) = looks.heard(ONE, &part);
        assert!(got.is_some());
        assert_eq!(again, Some(said[0].clone()));
        // Another task was on show since: its own agent may have worked.
        past(&mut looks);
        looks.step(None, LOOKS, |_| true);
        looks.step(Some(busy), LOOKS, |_| true);
        assert!(looks.going.is_some());

        // Its machine away, a run later.
        let mut looks = Looks::new(kept.clone());
        looks.keep(vec![(7, "j".into())]);
        let away = Asked { now: Now { free: false, ..of.now }, ..of.clone() };
        assert_eq!(next(&mut looks, &away), (None, said));
        looks.keep(Vec::new());
        for _ in 0..1_000 {
            if land::looked(&kept, "j").is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it stayed");
    }

    /// An older worker is not asked; a refusal is said; a look goes on with another task on show, never past a move.
    #[test]
    fn a_look_that_fails_says_why() {
        let dir = Scratch::dir(&format!("ottospace-looks-no-{}", std::process::id()));
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let (mut looks, of) = (Looks::new(dir.join("looks")), asked(&dir, true));
        assert_eq!(looks.step(Some(of.clone()), LOOKS - 1, |_| true), (None, vec![]));
        let (out, said) = looks.step(Some(of.clone()), LOOKS - 1, |_| true);
        assert!(out.is_none() && said[0].1.as_ref().unwrap_err().contains("older"), "{said:?}");
        looks.seen.get_mut(&7).unwrap().last = None;
        let (Some(ToWorker::Fetch { job, ask, .. }), _) = next(&mut looks, &of) else { panic!("not asked") };
        let kept = |ask| ToMain::Kept { job: job.clone(), ask, why: "no\nroom".into() };
        assert_eq!(looks.heard(ONE, &kept(1)), (None, None), "Bring back's");
        assert_eq!(looks.heard(ONE, &kept(ask)), (None, Some((7, Err("no room".into())))));
        looks.seen.get_mut(&7).unwrap().last = None;
        let (Some(ToWorker::Fetch { ask, .. }), _) = next(&mut looks, &of) else { panic!("not asked") };
        looks.step(None, LOOKS, |_| true);
        assert!(looks.going.is_some());
        looks.step(None, LOOKS, |_| false);
        assert_eq!(looks.heard(ONE, &kept(ask)), (None, None));
    }
}
