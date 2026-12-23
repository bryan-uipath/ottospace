//! A task's work on its way to a worker (`docs/ai/remote-workers/plan.md` §11): the checkout as it is, as
//! one commit over `HEAD`, and a pack of what the worker lacks. Read only to the user: their index, branch
//! and files stay as they are. git blocks, so each runs on a thread.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_agents::Untrusted;
use ottospace_core::repos::git_said;
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::{Moved, Work, WorkerId};
use ottospace_link::msg::{JobId, MAX_OFFER, MAX_PACK, PART, ToMain, ToWorker};

use crate::{child, evidence};

/// Of the commits offered (`MAX_OFFER`), `HEAD`'s own line; the rest are the newest of its remotes' branches.
const LINE: usize = 200;
/// The most bytes of changed and new files, before they are packed.
const MOST_BYTES: u64 = 512 * 1024 * 1024;
const WITHIN: Duration = Duration::from_secs(120);
const MOST_SAID: u64 = 16 * 1024 * 1024;

/// A checkout as it is now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snapshot {
    /// Everything that goes; `head` itself when nothing there is uncommitted.
    pub(crate) commit: String,
    pub(crate) head: String,
    /// Files changed or new since `head`.
    pub(crate) files: usize,
    /// Commits the worker may have too, newest first.
    pub(crate) offer: Vec<String>,
}

/// A folder of ours alone, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let name = crate::talk::new_uuid().ok_or("no random bytes for a folder's name")?;
        let dir = std::env::temp_dir().join(format!("ottospace-move-{name}"));
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
            .create(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn said(command: Command) -> Result<String, String> {
    let said = child::run(command, WITHIN, MOST_SAID)?;
    if said.out.len() as u64 >= MOST_SAID {
        return Err("it has too many files".into());
    }
    said.ok.then_some(said.out).ok_or_else(|| git_said(&said.err))
}

fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut git = child::git_read(dir);
    git.args(args);
    said(git)
}

/// `dir`'s checkout in one commit, made through an index of its own (`evidence::tree_with`).
pub(crate) fn snapshot(dir: &Path) -> Result<Snapshot, String> {
    child::git_head(dir).ok_or("its folder is not a git repository with a commit")?;
    let top = PathBuf::from(ask(dir, &["rev-parse", "--show-toplevel"])?.trim_end_matches('\n'));
    // Someone may commit there meanwhile: its commit's work is then not uncommitted. Read again.
    for _ in 0..3 {
        let head = child::git_head(&top).ok_or("git could not say its commit")?;
        fits(&top)?;
        let tree = evidence::tree_with(&top, "--all", WITHIN).ok_or("git could not read its changes")?;
        // Asked after: a merge begun meanwhile too. The tree took a conflict's markers as its answer.
        if !ask(&top, &["ls-files", "--unmerged"])?.is_empty() {
            return Err("a merge there has conflicts: finish it first".into());
        }
        if child::git_head(&top).as_ref() != Some(&head) {
            continue;
        }
        let was = ask(&top, &["rev-parse", &format!("{head}^{{tree}}")])?.trim().to_string();
        let (commit, files) = match tree == was {
            true => (head.clone(), 0),
            false => {
                let changed = ask(&top, &["diff-tree", "-r", "-z", "--no-renames", "--name-only", &was, &tree])?;
                let mut git = child::git(&top);
                git.args(["commit-tree", &tree, "-p", &head, "-m", "Work in progress"]);
                // Never the user's name or address: it is no commit of theirs.
                for who in ["AUTHOR", "COMMITTER"] {
                    git.env(format!("GIT_{who}_NAME"), "ottospace");
                    git.env(format!("GIT_{who}_EMAIL"), "ottospace@localhost");
                }
                (said(git)?.trim().to_string(), changed.split('\0').filter(|name| !name.is_empty()).count())
            }
        };
        return Ok(Snapshot { commit, offer: offer(&top, &head)?, head, files });
    }
    Err("it is being committed to: try again".into())
}

/// Refused before git reads them: files too large to go, and a repository inside it that it does not track,
/// whose files git would leave out.
fn fits(top: &Path) -> Result<(), String> {
    let names = ask(top, &["ls-files", "-z", "--modified", "--others", "--exclude-standard"])?;
    let (mut all, mut most) = (0, (0, ""));
    for name in names.split('\0').filter(|name| !name.is_empty()) {
        // git lists only such a folder whole.
        if name.ends_with('/') {
            return Err(format!("{name} is a repository of its own, whose files would stay: ignore or move it first"));
        }
        let size = std::fs::symlink_metadata(top.join(name)).map_or(0, |m| m.len());
        all += size;
        most = most.max((size, name));
    }
    match all > MOST_BYTES {
        true => Err(format!("its changed files are over 512 MB ({} is the largest)", most.1)),
        false => Ok(()),
    }
}

/// The commits the worker may have: its line's, then its remotes' branches'. One named twice does no harm.
fn offer(top: &Path, head: &str) -> Result<Vec<String>, String> {
    let line = ask(top, &["rev-list", "--first-parent", &format!("--max-count={LINE}"), head])?;
    let count = format!("--count={}", MAX_OFFER - LINE);
    let theirs = ask(
        top,
        &["for-each-ref", "--sort=-committerdate", &count, "--format=%(objecttype) %(objectname)", "refs/remotes"],
    )?;
    Ok(line.lines().chain(theirs.lines().filter_map(|l| l.strip_prefix("commit "))).map(String::from).collect())
}

/// What the worker lacks, packed, and how many of the user's commits that is. `has`: its answer to
/// `offer`: untrusted, so only what was offered counts.
pub(crate) fn pack(dir: &Path, work: &Snapshot, has: &[String]) -> Result<(Vec<u8>, usize), String> {
    let has: Vec<&String> = work.offer.iter().filter(|commit| has.contains(commit)).collect();
    if has.is_empty() {
        return Err("the repository there has none of this one's recent commits: update it there first".into());
    }
    let mut git = child::git_read(dir);
    git.args(["rev-list", "--count", &work.head, "--not"]).args(&has);
    let commits = said(git)?.trim().parse().map_err(|_| "git counted no commits")?;
    let scratch = Scratch::new()?;
    let at = scratch.0.join("pack");
    let (asked, wrote) = (scratch.0.join("asked"), |e: std::io::Error| format!("its pack: {e}"));
    let not = has.iter().map(|commit| format!("^{commit}\n")).collect::<String>();
    std::fs::write(&asked, format!("{}\n{not}", work.commit)).map_err(wrote)?;
    let mut git = child::git_read(dir);
    git.args(["pack-objects", "--revs", "--thin", "--delta-base-offset", "--stdout", "--quiet"]);
    git.stdin(std::fs::File::open(&asked).map_err(wrote)?);
    git.stdout(std::fs::File::create(&at).map_err(wrote)?).stderr(Stdio::null());
    let mut child = git.spawn().map_err(|e| format!("git: {e}"))?;
    let (start, size) = (Instant::now(), || std::fs::metadata(&at).map_or(0, |m| m.len()));
    let ok = loop {
        let late = start.elapsed() > WITHIN;
        if late || size() > MAX_PACK {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if late { "git took longer than 2 minutes".into() } else { too_large() });
        }
        match child.try_wait().map_err(|e| format!("git: {e}"))? {
            Some(status) => break status.success(),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !ok {
        return Err("git could not pack it".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&at).map_err(wrote)?.take(MAX_PACK + 1).read_to_end(&mut bytes).map_err(wrote)?;
    match bytes.len() as u64 > MAX_PACK {
        true => Err(too_large()),
        false => Ok((bytes, commits)),
    }
}

fn too_large() -> String {
    "its work is over 64 MB: push its branch, or update the repository there first".into()
}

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
        self.git(job, move || Step::Snapshot(snapshot(&at)));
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
                    let made = pack(&dir, &work, &has);
                    Step::Pack(work, made)
                });
                (None, None)
            }
            (ToMain::Took { n: took, .. }, Stage::Parts { work, pack, commits, n }) if *took == n => {
                g.asked = Instant::now();
                if last(&pack, n) {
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

fn last(pack: &[u8], n: u32) -> bool {
    (n as usize + 1) * PART >= pack.len()
}

fn part(job: &JobId, pack: &[u8], n: u32) -> ToWorker {
    let from = (n as usize * PART).min(pack.len());
    let data = STANDARD.encode(&pack[from..(from + PART).min(pack.len())]);
    ToWorker::Part { job: job.clone(), n, data, last: last(pack, n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let mut git = child::git(dir);
        git.args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args);
        said(git).unwrap().trim().to_string()
    }

    fn repo() -> (Scratch, PathBuf) {
        let scratch = Scratch::new().unwrap();
        let app = scratch.0.join("app");
        std::fs::create_dir(&app).unwrap();
        git(&app, &["init", "-q"]);
        std::fs::write(app.join("a"), "a\n").unwrap();
        std::fs::write(app.join(".gitignore"), ".env\n").unwrap();
        git(&app, &["add", "-A"]);
        git(&app, &["commit", "-q", "-m", "one"]);
        (scratch, app)
    }

    /// The whole checkout goes, and the user's index, branch and files are as they were.
    #[test]
    fn a_snapshot_is_the_checkout_as_it_is_and_changes_nothing_of_it() {
        let (_scratch, app) = repo();
        let clean = snapshot(&app).unwrap();
        assert_eq!((&clean.commit, clean.files), (&clean.head, 0));
        std::fs::write(app.join("a"), "changed\n").unwrap();
        std::fs::write(app.join("new"), "new\n").unwrap();
        std::fs::write(app.join("staged"), "staged\n").unwrap();
        std::fs::write(app.join(".env"), "made up\n").unwrap();
        git(&app, &["add", "staged"]);
        let before = (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"]));
        let work = snapshot(&app).unwrap();
        assert_eq!((&work.head, work.files), (&clean.head, 3));
        assert_eq!(git(&app, &["ls-tree", "-r", "--name-only", &work.commit]), ".gitignore\na\nnew\nstaged");
        assert_eq!(git(&app, &["show", &format!("{}:a", work.commit)]), "changed");
        assert_eq!(
            git(&app, &["show", "-s", "--format=%an %ae %P", &work.commit]).split(' ').next(),
            Some("ottospace")
        );
        assert_eq!(before, (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"])));
    }

    /// Only what is past the worker's commits goes; a repository with none of them takes nothing.
    #[test]
    fn a_pack_holds_what_the_worker_lacks_and_lands_in_its_clone() {
        let (scratch, app) = repo();
        let there = scratch.0.join("there");
        git(&scratch.0, &["clone", "-q", "app", "there"]);
        std::fs::write(app.join("b"), "b\n").unwrap();
        git(&app, &["add", "b"]);
        git(&app, &["commit", "-q", "-m", "two"]);
        std::fs::write(app.join("c"), "c\n").unwrap();
        let work = snapshot(&app).unwrap();
        assert_eq!(work.offer.len(), 2);
        assert!(pack(&app, &work, &["0".repeat(40)]).is_err(), "never offered");
        let has = vec![git(&there, &["rev-parse", "HEAD"])];
        let (bytes, commits) = pack(&app, &work, &has).unwrap();
        assert_eq!(commits, 1);
        let at = scratch.0.join("sent");
        std::fs::write(&at, bytes).unwrap();
        let mut index = child::git(&there);
        index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).stdin(std::fs::File::open(&at).unwrap());
        assert!(index.output().unwrap().status.success());
        assert_eq!(git(&there, &["show", &format!("{}:c", work.commit)]), "c");
        // Nothing past it: still a pack git takes.
        git(&app, &["clean", "-fdq"]);
        let same = snapshot(&app).unwrap();
        assert_eq!(pack(&app, &same, std::slice::from_ref(&same.head)).unwrap().1, 0);
    }

    #[test]
    fn an_unfinished_merge_and_a_folder_with_no_commit_do_not_go() {
        let (scratch, app) = repo();
        git(&app, &["checkout", "-q", "-b", "other"]);
        std::fs::write(app.join("a"), "theirs\n").unwrap();
        git(&app, &["commit", "-qam", "theirs"]);
        git(&app, &["checkout", "-q", "-"]);
        std::fs::write(app.join("a"), "ours\n").unwrap();
        git(&app, &["commit", "-qam", "ours"]);
        let mut merge = child::git(&app);
        merge.args(["merge", "-q", "other"]);
        assert!(!merge.output().unwrap().status.success());
        assert!(snapshot(&app).unwrap_err().contains("conflicts"));
        // A repository inside it: git would take its commit alone.
        git(&app, &["merge", "--abort"]);
        let inner = app.join("inner");
        std::fs::create_dir(&inner).unwrap();
        git(&inner, &["init", "-q"]);
        std::fs::write(inner.join("x"), "x\n").unwrap();
        git(&inner, &["add", "x"]);
        git(&inner, &["commit", "-q", "-m", "x"]);
        assert!(snapshot(&app).unwrap_err().contains("inner/"));
        let empty = scratch.0.join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(snapshot(&empty).is_err());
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
