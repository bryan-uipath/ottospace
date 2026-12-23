//! A task moved here with its work (plan §11): the commits both sides have, the pack of what is past
//! them, and a worktree of its own inside the shared folder. git by a fixed argv, with no hook; each
//! blocks, so the worker's loop calls them on a thread.

use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_core::clone::GIT_PLACES;
use ottospace_core::paths::inside;
use ottospace_link::msg::{JobId, MAX_PACK, Work};

/// The most commits an `Offer` may name.
pub(crate) const MOST: usize = 256;
/// The longest one git command may run: a large checkout is written by one.
const WITHIN: Duration = Duration::from_secs(300);
/// Where moved tasks work, inside their shared folder: its policy's file check holds as it is.
const PLACE: &str = ".ottospace/worktrees";

/// A pack on its way from a main, one at a time: a new `Offer` replaces it.
pub(crate) struct Incoming {
    pub(crate) job: JobId,
    file: File,
    next: u32,
    size: u64,
    whole: bool,
}

impl Incoming {
    /// `at`: the main's own file in the worker's home, unlinked at once where the system lets it be.
    pub(crate) fn new(job: JobId, at: &Path) -> std::io::Result<Self> {
        let _ = std::fs::remove_file(at);
        let file = crate::home::private().read(true).write(true).create_new(true).open(at)?;
        #[cfg(unix)]
        std::fs::remove_file(at)?;
        Ok(Self { job, file, next: 0, size: 0, whole: false })
    }

    /// Part `n`, in order: false for one out of turn, after the last, or past `MAX_PACK`.
    pub(crate) fn part(&mut self, n: u32, data: &str, last: bool) -> bool {
        let Some(bytes) = STANDARD.decode(data).ok().filter(|_| !self.whole && n == self.next) else {
            return false;
        };
        self.size += bytes.len() as u64;
        if self.size > MAX_PACK || self.file.write_all(&bytes).is_err() {
            return false;
        }
        (self.next, self.whole) = (n + 1, last);
        true
    }

    /// The pack from its start, once whole.
    pub(crate) fn pack(mut self) -> Option<File> {
        (self.whole && self.file.rewind().is_ok()).then_some(self.file)
    }
}

/// A commit's name as git writes it whole: never an option or another revision.
pub(crate) fn is_commit(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    for setting in ["core.hooksPath=/dev/null", "core.fsmonitor=false", "gc.auto=0", "maintenance.auto=false"] {
        command.args(["-c", setting]);
    }
    GIT_PLACES.iter().for_each(|name| drop(command.env_remove(name)));
    // LFS objects stay on the Mac: their pointers are written, none fetched.
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_LFS_SKIP_SMUDGE", "1").env("GIT_NO_LAZY_FETCH", "1");
    command
}

/// `command`'s output, its stdin `input`; `Err`: the end of what it said, failed or late.
fn run(mut command: Command, input: Stdio, text: Option<String>) -> Result<String, String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .stdin(if text.is_some() { Stdio::piped() } else { input })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (text, child.stdin.take()) {
        std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = pipe.map(|mut pipe| pipe.read_to_end(&mut out));
            tx.send(String::from_utf8_lossy(&out).into_owned())
        });
        rx
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| format!("git: {e}"))? {
            Some(status) => break status,
            None if start.elapsed() > WITHIN => {
                #[cfg(unix)]
                // SAFETY: its own group, its leader not yet reaped.
                unsafe {
                    libc::killpg(child.id() as i32, libc::SIGKILL)
                };
                let _ = child.kill();
                let _ = child.wait();
                return Err("git took longer than 5 minutes".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let last = Duration::from_secs(2);
    if status.success() {
        return Ok(out.recv_timeout(last).unwrap_or_default());
    }
    let said = err.recv_timeout(last).unwrap_or_default();
    Err(said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("git failed").trim().to_string())
}

fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = git(dir);
    command.args(args);
    run(command, Stdio::null(), None).map(|out| out.trim().to_string())
}

/// Which of `commits` the repository at `folder` has. `Err`: it is no repository's top folder.
pub(crate) fn has(folder: &Path, commits: &[String]) -> Result<Vec<String>, String> {
    // Of a folder inside a repository, the work would land beside what is shared.
    let top =
        ask(folder, &["rev-parse", "--show-toplevel"]).map_err(|_| "that folder there is not a git repository")?;
    if crate::paths::real(Path::new(&top)) != crate::paths::real(folder) {
        return Err("that folder there is inside a repository, not its top".into());
    }
    let mut command = git(folder);
    command.args(["cat-file", "--batch-check=%(objectname) %(objecttype)"]);
    let out = run(command, Stdio::null(), Some(commits.join("\n") + "\n"))?;
    Ok(out.lines().filter_map(|l| l.strip_suffix(" commit")).map(str::to_string).collect())
}

/// The folder `job` works in, from the shared one: a name of the worker's making.
fn place(job: &JobId, name: &str) -> String {
    let clean = |text: &str, most: usize| -> String {
        let kept = text.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' });
        kept.collect::<String>()
            .split('-')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .chars()
            .take(most)
            .collect()
    };
    let (name, id) = (clean(name, 40), clean(&job.0, 80));
    let id: String = id.chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{}-{}", if name.is_empty() { "task" } else { name.trim_end_matches('-') }, id.trim_start_matches('-'))
}

/// `pack` landed in the repository at `folder` (canonical) as a worktree at `work.commit`, its changes not
/// committed there as here. Its folder, from the shared one. The same job again finds what it made.
pub(crate) fn land(folder: &Path, job: &JobId, work: &Work, pack: File) -> Result<String, String> {
    if ![&work.commit, &work.head].into_iter().all(|id| is_commit(id)) {
        return Err("not a commit".into());
    }
    let name = place(job, &work.name);
    let parent = folder.join(PLACE);
    let made = |e: std::io::Error| format!("{}: {e}", parent.display());
    // The repository's own files may make a part of it a link out of the shared folder: nothing is written
    // until what is there of it is known to be inside.
    let mut at = folder.to_path_buf();
    for part in PLACE.split('/') {
        at.push(part);
        match std::fs::create_dir(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(made(e)),
            _ => {}
        }
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
            return Err(format!("{} is not a folder", at.display()));
        }
    }
    let real = crate::paths::real(&parent).ok_or("its worktrees' folder cannot be read")?;
    if !folder.to_str().is_some_and(|folder| inside(folder, &real)) {
        return Err("its worktrees' folder is outside the shared one".into());
    }
    let dest = parent.join(&name);
    let rel = format!("{PLACE}/{name}");
    if dest.exists() {
        return Err(format!("{rel} is there already"));
    }
    // Unseen by the repository's own `git status`.
    let ignore = parent.join(".gitignore");
    if std::fs::symlink_metadata(&ignore).is_err() {
        std::fs::write(&ignore, "*\n").map_err(made)?;
    }
    let mut index = git(folder);
    index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).arg(format!("--max-input-size={MAX_PACK}"));
    run(index, Stdio::from(pack), None).map_err(|why| format!("its work did not arrive whole: {why}"))?;
    // Every object the commit needs is here, not only those the pack held.
    ask(folder, &["rev-list", "--objects", "--quiet", &work.commit, "--not", "--all"])
        .map_err(|_| "some of its history is missing there: fetch it there first")?;
    let branch = format!("ottospace/{name}");
    let undo = |why: String| {
        let _ = ask(folder, &["worktree", "remove", "--force", &rel]);
        let _ = ask(folder, &["branch", "-D", &branch]);
        why
    };
    ask(folder, &["worktree", "add", "--quiet", "--no-track", "-b", &branch, &rel, &work.commit]).map_err(undo)?;
    if work.head != work.commit {
        // As in the checkout it left: its changes not committed, its new files not added.
        ask(&dest, &["reset", "--quiet", &work.head]).map_err(undo)?;
    }
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::paths::{Scratch, real};

    fn scratch(name: &str) -> (Scratch, PathBuf) {
        let dir = Scratch(std::env::temp_dir().join(format!("ottospace-move-{}-{name}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("app")).unwrap();
        let app = PathBuf::from(real(&dir.0.join("app")).unwrap());
        (dir, app)
    }

    /// A repository with one commit: its name.
    fn repo(app: &Path) -> String {
        ask(app, &["init", "-q"]).unwrap();
        std::fs::write(app.join("a"), "a").unwrap();
        ask(app, &["add", "a"]).unwrap();
        ask(app, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "a"]).unwrap();
        ask(app, &["rev-parse", "HEAD"]).unwrap()
    }

    fn sent(dir: &Path, bytes: &[u8]) -> File {
        let mut incoming = Incoming::new(JobId("j".into()), &dir.join("p")).unwrap();
        assert!(incoming.part(0, &STANDARD.encode(bytes), true));
        incoming.pack().unwrap()
    }

    #[test]
    fn parts_come_in_order_and_end_with_the_last() {
        let (dir, _) = scratch("parts");
        let new = || Incoming::new(JobId("j".into()), &dir.0.join("p")).unwrap();
        let mut incoming = new();
        assert!(!incoming.part(1, "YQ==", false), "out of turn");
        assert!(!incoming.part(0, "not base64!", false));
        assert!(incoming.part(0, "YQ==", false));
        assert!(!incoming.part(0, "YQ==", false), "said twice");
        assert!(new().pack().is_none(), "never whole");
        assert!(incoming.part(1, "Yg==", true) && !incoming.part(2, "Yw==", true), "after the last");
        let mut said = String::new();
        incoming.pack().unwrap().read_to_string(&mut said).unwrap();
        assert_eq!(said, "ab");
    }

    #[test]
    fn only_whole_commit_names_are_asked_of_git_and_only_a_repositorys_top_takes_work() {
        assert!(
            is_commit(&"a1".repeat(20)) && !is_commit("HEAD") && !is_commit("--all") && !is_commit(&"A1".repeat(20))
        );
        let (_dir, app) = scratch("has");
        assert!(has(&app, &[]).unwrap_err().contains("not a git repository"));
        let commit = repo(&app);
        assert_eq!(has(&app, &["0".repeat(40), commit.clone()]).unwrap(), [commit.clone()]);
        std::fs::create_dir(app.join("sub")).unwrap();
        assert!(has(&app.join("sub"), &[commit]).unwrap_err().contains("not its top"));
    }

    #[test]
    fn a_name_is_never_a_path() {
        let at = |name: &str| place(&JobId("0123-4567-89ab".into()), name);
        assert_eq!(at("../../Etc/passwd"), "etc-passwd-567-89ab");
        assert_eq!(at("--"), "task-567-89ab");
        assert_eq!(place(&JobId("../..".into()), "x"), "x-");
    }

    /// Work that is not whole, or a folder of the repository's that leads out: nothing is left behind.
    #[test]
    fn work_that_cannot_land_leaves_nothing() {
        let (dir, app) = scratch("land");
        let commit = repo(&app);
        let job = JobId("job-00000001".into());
        let work = |commit: &str| Work { name: "fix".into(), commit: commit.into(), head: commit.into() };
        let why = land(&app, &job, &work(&commit), sent(&dir.0, b"junk")).unwrap_err();
        assert!(why.contains("did not arrive whole"), "{why}");
        assert!(land(&app, &job, &work("HEAD"), sent(&dir.0, b"")).is_err());
        assert_eq!(ask(&app, &["branch", "--list", "ottospace/*"]).unwrap(), "");
        #[cfg(unix)]
        {
            let out = dir.0.join("out");
            std::fs::create_dir(&out).unwrap();
            std::fs::remove_dir_all(app.join(".ottospace")).unwrap();
            std::os::unix::fs::symlink(&out, app.join(".ottospace")).unwrap();
            let why = land(&app, &job, &work(&commit), sent(&dir.0, b"")).unwrap_err();
            assert!(why.contains("is not a folder"), "{why}");
            assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "nothing written past the link");
        }
    }
}
