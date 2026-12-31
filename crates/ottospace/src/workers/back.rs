//! A task's work on its way back from a worker (`docs/ai/remote-workers/plan.md` §11), stage by stage: asked for,
//! taken a part at a time, landed in a new worktree here. Its git is `ottospace_moves`', on threads. What the
//! worker sends is untrusted.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ottospace_agents::Untrusted;
use ottospace_core::repos::Repo;
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::{Back, WorkerId};
use ottospace_link::msg::{JobId, ToMain, ToWorker, Work};
use ottospace_moves::{land, take};

/// How long a worker may take to pack its work, and to send a part of it.
const PACKS: Duration = Duration::from_secs(600);
const SENDS: Duration = Duration::from_secs(120);
/// The most of a worker's or git's reason said.
const WHY: usize = 300;

/// How each task's way back ended: its work here, or why not.
pub(crate) type Ended = (TaskId, Result<Back, String>);

/// What is asked for (`Effect::WorkFetch`), and the repositories listed (a worktree's folder is named past them).
pub(crate) struct Ask {
    pub task: TaskId,
    pub worker: WorkerId,
    pub job: String,
    pub dir: String,
    pub repo: String,
    pub root: String,
    pub name: String,
    pub listed: Vec<Repo>,
}

/// The tasks' work on its way back, one a worker (the core's rule).
pub(crate) struct Backs {
    going: Vec<Going>,
    /// Counts the ways back: a thread's end is its own way's alone.
    last: u64,
    tx: Sender<(u64, Step)>,
    rx: Receiver<(u64, Step)>,
}

struct Going {
    id: u64,
    ask: Ask,
    stage: Stage,
    /// When the worker was last asked something.
    asked: Instant,
}

enum Stage {
    /// The commits here are read, on a thread.
    Reading,
    /// It lands, on a thread.
    Git,
    /// `base`: the commit here its work is compared with.
    Asked {
        base: String,
    },
    Parts {
        base: String,
        work: Work,
        counts: (usize, usize),
        pack: land::Incoming,
        n: u32,
    },
}

/// What a thread's git made. `Landed`: in this repository.
enum Step {
    Commits(Result<Vec<String>, String>),
    Landed(PathBuf, Result<Back, String>),
}

impl Backs {
    pub(crate) fn new() -> Self {
        let (tx, rx) = channel();
        Self { going: Vec::new(), last: 0, tx, rx }
    }

    /// Begins: the commits here read on a thread, then named to the worker (`step`).
    pub(crate) fn start(&mut self, ask: Ask) {
        self.going.retain(|g| g.ask.task != ask.task && g.ask.worker != ask.worker);
        self.last += 1;
        let (id, dir) = (self.last, PathBuf::from(&ask.dir));
        self.going.push(Going { id, ask, stage: Stage::Reading, asked: Instant::now() });
        self.git(id, move || Step::Commits(take::commits(&dir)));
    }

    fn git(&self, id: u64, run: impl FnOnce() -> Step + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((id, run()));
            ottospace_mac::wake::post();
        });
    }

    /// Those stopped meanwhile (`Model::work_comes`) take no more.
    pub(crate) fn keep(&mut self, comes: impl Fn(TaskId) -> bool) {
        self.going.retain(|g| comes(g.ask.task));
    }

    /// What git made since, and who has not answered: what to send, and which ways ended.
    pub(crate) fn step(&mut self) -> (Vec<(WorkerId, ToWorker)>, Vec<Ended>) {
        let (mut out, mut ended) = (Vec::new(), Vec::new());
        while let Ok((id, step)) = self.rx.try_recv() {
            let at = self.going.iter().position(|g| g.id == id);
            match (at, step) {
                (Some(at), Step::Commits(Ok(commits))) if !commits.is_empty() => {
                    let g = &mut self.going[at];
                    (g.stage, g.asked) = (Stage::Asked { base: commits[0].clone() }, Instant::now());
                    out.push((
                        g.ask.worker,
                        ToWorker::Fetch { job: JobId(g.ask.job.clone()), ask: id, commits, look: false },
                    ));
                }
                (Some(at), Step::Commits(made)) => {
                    let why = made.err().unwrap_or_else(|| "its repository here has no commit".into());
                    ended.push(self.end(at, Err(why)));
                }
                (Some(at), Step::Landed(_, made)) => ended.push(self.end(at, made)),
                // Stopped while it landed: taken away again.
                (None, Step::Landed(repo, Ok(back))) => {
                    std::thread::spawn(move || land::undo(&repo, Path::new(&back.path), &back.branch));
                }
                (None, _) => {}
            }
        }
        let late = |g: &Going| match g.stage {
            Stage::Reading | Stage::Git => false,
            Stage::Asked { .. } => g.asked.elapsed() > PACKS,
            Stage::Parts { .. } => g.asked.elapsed() > SENDS,
        };
        while let Some(at) = self.going.iter().position(late) {
            ended.push(self.end(at, Err("it did not answer".into())));
        }
        (out, ended)
    }

    /// A worker's answer to what was asked of it. Untrusted.
    pub(crate) fn heard(&mut self, worker: WorkerId, msg: &ToMain) -> (Option<ToWorker>, Option<Ended>) {
        let (ToMain::Work { job, .. } | ToMain::Part { job, .. } | ToMain::Kept { job, .. }) = msg else {
            return (None, None);
        };
        let at = self.going.iter().position(|g| g.ask.worker == worker && g.ask.job == job.0);
        let Some(at) = at else { return (None, None) };
        let g = &mut self.going[at];
        // The answer to an ask given up.
        if matches!(msg, ToMain::Work { ask, .. } | ToMain::Kept { ask, .. } if *ask != g.id) {
            return (None, None);
        }
        match (msg, std::mem::replace(&mut g.stage, Stage::Git)) {
            // One while parts came: the answer to this ask, those a dropped one's.
            (ToMain::Work { commit, head, commits, files, .. }, Stage::Asked { base } | Stage::Parts { base, .. }) => {
                let file = format!("ottospace-back-{}-{}", std::process::id(), g.id);
                let pack = match land::Incoming::new(&std::env::temp_dir().join(file)) {
                    Ok(pack) => pack,
                    Err(e) => return (None, Some(self.end(at, Err(format!("its pack: {e}"))))),
                };
                let work = Work { name: g.ask.name.clone(), commit: commit.clone(), head: head.clone() };
                g.stage = Stage::Parts { base, work, counts: (*commits, *files), pack, n: 0 };
                g.asked = Instant::now();
                (None, None)
            }
            (ToMain::Part { n, data, last, .. }, Stage::Parts { base, work, counts, mut pack, n: next }) => {
                if !pack.part(*n, data, *last) {
                    let why = format!("part {n} of its work is not the one due ({next}), or is too large");
                    return (None, Some(self.end(at, Err(why))));
                }
                g.asked = Instant::now();
                let got = ToWorker::Got { job: job.clone(), n: *n };
                if !*last {
                    g.stage = Stage::Parts { base, work, counts, pack, n: next + 1 };
                    return (Some(got), None);
                }
                let (id, repo, root) = (g.id, PathBuf::from(&g.ask.repo), g.ask.root.clone());
                let listed = std::mem::take(&mut g.ask.listed);
                self.git(id, move || {
                    let back = landed(&repo, &root, &listed, (&base, &work), counts, pack);
                    Step::Landed(repo, back)
                });
                (Some(got), None)
            }
            (ToMain::Kept { why, .. }, Stage::Asked { .. } | Stage::Parts { .. }) => {
                (None, Some(self.end(at, Err(why.clone()))))
            }
            // Out of turn: as before.
            (_, stage) => {
                g.stage = stage;
                (None, None)
            }
        }
    }

    /// `worker`'s link dropped: what came is not gone on with. One whole here already still lands.
    pub(crate) fn lost(&mut self, worker: WorkerId) -> Option<Ended> {
        let waits = |g: &Going| g.ask.worker == worker && !matches!(g.stage, Stage::Git);
        let at = self.going.iter().position(waits)?;
        Some(self.end(at, Err("its connection dropped".into())))
    }

    fn end(&mut self, at: usize, how: Result<Back, String>) -> Ended {
        let cut = |why: String| Untrusted::carried(&why, WHY).text().replace('\n', " ");
        (self.going.remove(at).ask.task, how.map_err(cut))
    }
}

fn landed(
    repo: &Path,
    root: &str,
    listed: &[Repo],
    (base, work): (&str, &Work),
    (commits, files): (usize, usize),
    pack: land::Incoming,
) -> Result<Back, String> {
    // One at a time: one's failure takes away the empty folder another chose.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let pack = pack.pack().ok_or("its work did not arrive whole")?;
    let mut made = None;
    let place = || {
        let (path, branch, folder) = crate::worktree::free_place(repo, Path::new(root), listed, &work.name)?;
        made = folder;
        Ok((path, branch))
    };
    let landed = land::land_at(repo, work, pack, place).and_then(|(path, branch)| {
        // Its commits' and its changes': either may be checked out there.
        let mut loads = land::loads(repo, base, &work.commit).inspect_err(|_| land::undo(repo, &path, &branch))?;
        let committed = land::loads(repo, base, &work.head).inspect_err(|_| land::undo(repo, &path, &branch))?;
        loads.extend(committed);
        loads.sort();
        loads.dedup();
        Ok((path, branch, loads))
    });
    let (path, branch, loads) = landed.inspect_err(|_| {
        // The repository's folder made for it: gone while empty.
        let _ = made.map(std::fs::remove_dir);
    })?;
    Ok(Back { path: path.to_string_lossy().into_owned(), branch, root: root.into(), commits, files, loads })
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

    /// This Mac's repository, and a worker's clone of it with a file changed.
    fn repos(name: &str) -> (Scratch, PathBuf, PathBuf) {
        let dir = Scratch::dir(&format!("ottospace-back-{name}-{}", std::process::id()));
        let (here, there) = (dir.join("app"), dir.join("there"));
        std::fs::create_dir(&here).unwrap();
        git(&here, &["init", "-q", "-b", "main"]);
        std::fs::write(here.join("a"), "one").unwrap();
        git(&here, &["add", "a"]);
        git(&here, &["commit", "-qm", "one"]);
        git(&dir, &["clone", "-q", "app", "there"]);
        std::fs::write(there.join("a"), "two").unwrap();
        (dir, here, there)
    }

    fn ask(dir: &Path, here: &Path) -> Ask {
        let path = |p: &Path| p.to_str().unwrap().to_string();
        let (job, name) = ("j".into(), "Fix it".into());
        let root = path(&dir.join("trees"));
        Ask { task: 7, worker: ONE, job, dir: path(here), repo: path(here), root, name, listed: vec![] }
    }

    fn next(backs: &mut Backs) -> (Vec<(WorkerId, ToWorker)>, Vec<Ended>) {
        for _ in 0..1_000 {
            let (out, ended) = backs.step();
            if !out.is_empty() || !ended.is_empty() {
                return (out, ended);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("git never answered");
    }

    /// The worker's side of it, as its answer to a `Fetch`: the `Work`, and its one part.
    fn gives(there: &Path, backs: &mut Backs) -> [ToMain; 2] {
        let (out, _) = next(backs);
        let [(ONE, ToWorker::Fetch { job, ask, commits, .. })] = &out[..] else { panic!("{out:?}") };
        let folder = there.canonicalize().unwrap();
        let (work, pack, count) = take::give(&folder, &folder, commits).unwrap();
        let (data, last) = take::part(&pack, 0);
        let (job, ask) = (job.clone(), *ask);
        [
            ToMain::Work {
                job: job.clone(),
                ask,
                commit: work.commit,
                head: work.head,
                commits: count,
                files: work.files,
                base: None,
            },
            ToMain::Part { job, n: 0, data, last },
        ]
    }

    /// Asked, taken, landed on a branch and in a folder no other has, its changes not committed.
    #[test]
    fn work_comes_back_into_a_new_worktree() {
        let (dir, here, there) = repos("lands");
        git(&here, &["branch", "fix-it"]);
        let mut backs = Backs::new();
        backs.start(ask(&dir, &here));
        let [work, part] = gives(&there, &mut backs);
        assert!(matches!(backs.heard(ONE, &part), (None, None)), "a part of nothing said yet");
        assert!(matches!(backs.heard(WorkerId(2), &work), (None, None)), "another worker's");
        backs.heard(ONE, &work);
        assert!(matches!(backs.heard(ONE, &part), (Some(ToWorker::Got { n: 0, .. }), None)));
        assert!(backs.lost(ONE).is_none(), "all of it is here");
        let (_, ended) = next(&mut backs);
        let [(7, Ok(back))] = &ended[..] else { panic!("{ended:?}") };
        assert_eq!((back.branch.as_str(), back.commits, back.files, back.loads.len()), ("fix-it-2", 0, 1, 0));
        assert!(back.path.ends_with("trees/app/fix-it-2"), "{}", back.path);
        assert_eq!(std::fs::read_to_string(Path::new(&back.path).join("a")).unwrap(), "two");
        assert_eq!(git(Path::new(&back.path), &["status", "--porcelain"]), "M a");
        assert_eq!(git(&here, &["status", "--porcelain"]), "", "the user's checkout as it was");
    }

    /// Stopped while it lands: its worktree and branch go again.
    #[test]
    fn work_that_lands_after_a_stop_is_taken_away() {
        let (dir, here, there) = repos("stopped");
        let mut backs = Backs::new();
        backs.start(ask(&dir, &here));
        gives(&there, &mut backs).iter().for_each(|msg| drop(backs.heard(ONE, msg)));
        backs.keep(|_| false);
        let gone = || git(&here, &["branch", "--list", "fix-it"]).is_empty() && !dir.join("trees/app/fix-it").exists();
        for _ in 0..1_000 {
            // Landed (its folder there), then gone.
            let (out, ended) = backs.step();
            assert!(out.is_empty() && ended.is_empty());
            if dir.join("trees/app").exists() && gone() && git(&here, &["worktree", "list"]).lines().count() == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it stayed");
    }

    #[test]
    fn a_way_back_that_fails_says_why() {
        let (dir, here, there) = repos("fails");
        let mut backs = Backs::new();
        backs.start(ask(&dir, &here));
        let [work, part] = gives(&there, &mut backs);
        let again = |ask| {
            let ToMain::Work { job, commit, head, commits, files, .. } = work.clone() else { unreachable!() };
            ToMain::Work { job, ask, commit, head, commits, files, base: None }
        };
        let job = JobId("j".into());
        let kept = ToMain::Kept { job: job.clone(), ask: 1, why: "no\nroom".into() };
        assert!(matches!(backs.heard(ONE, &kept), (None, Some((7, Err(why)))) if why == "no room"));
        backs.start(ask(&dir, &here));
        // Its link gone while the commits here are read: nobody is left to ask.
        assert!(matches!(backs.lost(ONE), Some((7, Err(_)))));
        backs.start(ask(&dir, &here));
        next(&mut backs);
        // The first ask's answer, late: none of it is this one's.
        for old in [&work, &part, &kept] {
            assert!(matches!(backs.heard(ONE, old), (None, None)), "{old:?}");
        }
        backs.heard(ONE, &again(3));
        let late = ToMain::Part { job: job.clone(), n: 1, data: String::new(), last: true };
        assert!(matches!(backs.heard(ONE, &late), (None, Some((7, Err(_))))), "out of order");
        // Junk for a pack: nothing is made of it.
        backs.start(ask(&dir, &here));
        next(&mut backs);
        backs.heard(ONE, &again(4));
        backs.heard(ONE, &ToMain::Part { job, n: 0, data: "anVuaw==".into(), last: true });
        let (_, ended) = next(&mut backs);
        assert!(matches!(&ended[..], [(7, Err(why))] if why.contains("did not arrive whole")), "{ended:?}");
        assert_eq!(git(&here, &["branch", "--list", "fix-it"]), "");
        assert!(!dir.join("trees/app").exists(), "nor of its folder");
        // A folder that is no repository.
        backs.start(Ask { dir: dir.to_str().unwrap().into(), ..ask(&dir, &here) });
        assert!(matches!(&next(&mut backs).1[..], [(7, Err(_))]));
    }
}
