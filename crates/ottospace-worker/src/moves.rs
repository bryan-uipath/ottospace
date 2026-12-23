//! A task moved here with its work (plan §11): the commits both sides have, the pack of what is past
//! them, and a worktree of its own inside the shared folder. git by a fixed argv, with no hook; each
//! blocks, so the worker's loop calls them on a thread.

use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_core::clone::GIT_PLACES;
use ottospace_core::paths::inside;
use ottospace_core::repos::{branch_for, git_said};
use ottospace_core::review::commit_id;
use ottospace_link::msg::{JobId, MAX_PACK, Work};
use ottospace_worker_core::jobs::Spec;

/// The most commits an `Offer` may name.
pub(crate) const MOST: usize = 256;
/// The longest one git command may run: a large checkout is written by one.
const WITHIN: Duration = Duration::from_secs(300);
/// Where moved tasks work, inside their shared folder: its policy's file check holds as it is.
const PLACE: &str = ".ottospace/worktrees";

/// The most files a moved checkout may hold, and their bytes: a small pack can unfold to a full disk.
const MOST_FILES: usize = 1_000_000;
const MOST_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// The most of git's output read: a size a line of `MOST_FILES`.
const MOST_SAID: u64 = 16 * 1024 * 1024;

/// A main's move, one at a time. `n`: this move's number: what a thread says of an older one is dropped.
/// `path`: the shared folder its commits were asked of; the pack lands there alone.
pub(crate) struct Move {
    pub(crate) n: u64,
    pub(crate) job: JobId,
    pub(crate) path: String,
    pub(crate) stage: Stage,
}

pub(crate) enum Stage {
    /// git is asked which commits are here.
    Asking(Incoming),
    Coming(Incoming),
    /// `stopped`: Stop came meanwhile; it never starts.
    Landing {
        spec: Box<Spec>,
        stopped: bool,
    },
}

/// A pack on its way, in parts.
pub(crate) struct Incoming {
    file: File,
    next: u32,
    size: u64,
    whole: bool,
}

impl Incoming {
    /// `at`: the main's own file in the worker's home, unlinked at once where the system lets it be.
    pub(crate) fn new(at: &Path) -> std::io::Result<Self> {
        let _ = std::fs::remove_file(at);
        let file = crate::home::private().read(true).write(true).create_new(true).open(at)?;
        #[cfg(unix)]
        std::fs::remove_file(at)?;
        Ok(Self { file, next: 0, size: 0, whole: false })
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

/// `git -C <dir>` that runs no program of the repository's: no hook, no monitor, and none of `filters`
/// (drivers its config names, which the moved files' `.gitattributes` could pick).
fn git(dir: &Path, filters: &[String]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    GIT_PLACES.iter().for_each(|name| drop(command.env_remove(name)));
    let mut settings: Vec<(String, &str)> = [
        ("core.hooksPath", "/dev/null"),
        ("core.fsmonitor", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("submodule.recurse", "false"),
    ]
    .map(|(key, value)| (key.to_string(), value))
    .to_vec();
    for name in filters {
        let set = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
        settings.extend(set.map(|(key, value)| (format!("filter.{name}.{key}"), value)));
    }
    // By the environment, not `-c`: a driver's name may hold a `=`.
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (n, (key, value)) in settings.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{n}"), key).env(format!("GIT_CONFIG_VALUE_{n}"), value);
    }
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_LAZY_FETCH", "1");
    command
}

/// The filter drivers the config names, `filter.<name>.<key>` each.
fn filters(dir: &Path) -> Result<Vec<String>, String> {
    let mut command = git(dir, &[]);
    command.args(["config", "-z", "--name-only", "--list"]);
    let all = run(command, Stdio::null(), None)?;
    let names = all.split('\0').filter_map(|key| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0.to_string()));
    Ok(names.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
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
            // Past the most, the pipe closes: git ends, failed.
            let _ = pipe.map(|pipe| pipe.take(MOST_SAID).read_to_end(&mut out));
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
                crate::clone::end(&mut child);
                return Err("git took longer than 5 minutes".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let last = Duration::from_secs(2);
    if status.success() {
        return Ok(out.recv_timeout(last).unwrap_or_default());
    }
    Err(git_said(&err.recv_timeout(last).unwrap_or_default()))
}

fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    ask_past(dir, &[], args)
}

fn ask_past(dir: &Path, filters: &[String], args: &[&str]) -> Result<String, String> {
    let mut command = git(dir, filters);
    command.args(args);
    run(command, Stdio::null(), None).map(|out| out.trim().to_string())
}

/// Whether `folder` (canonical) is a repository's own checkout, all of it in there. A folder inside one, or a
/// linked worktree, keeps its history outside what is shared; a sparse one would hide moved files.
fn whole(folder: &Path) -> Result<(), String> {
    let at = |what: &str| {
        let said = ask(folder, &["rev-parse", "--path-format=absolute", what]);
        said.map(|path| crate::paths::real(Path::new(&path))).map_err(|_| "that folder there is not a git repository")
    };
    let here = crate::paths::real(folder);
    let git = crate::paths::real(&folder.join(".git"));
    if here.is_none() || at("--show-toplevel")? != here {
        return Err("that folder there is inside a repository, not its top".into());
    }
    let objects = crate::paths::real(&folder.join(".git").join("objects"));
    let within = |path: &Option<String>| match (folder.to_str(), path) {
        (Some(folder), Some(path)) => inside(folder, path),
        _ => false,
    };
    if at("--git-common-dir")? != git || !within(&git) || !within(&objects) {
        return Err("that folder there is a worktree of a repository elsewhere".into());
    }
    if ask(folder, &["config", "--type=bool", "--get", "core.sparseCheckout"]).is_ok_and(|on| on == "true") {
        return Err("that repository there is a sparse checkout".into());
    }
    Ok(())
}

/// Which of `commits` the repository at `folder` has: one at least.
pub(crate) fn has(folder: &Path, commits: &[String]) -> Result<Vec<String>, String> {
    whole(folder)?;
    let mut command = git(folder, &[]);
    command.args(["cat-file", "--batch-check=%(objectname) %(objecttype)"]);
    let out = run(command, Stdio::null(), Some(commits.join("\n") + "\n"))?;
    let found: Vec<String> = out.lines().filter_map(|l| l.strip_suffix(" commit")).map(str::to_string).collect();
    match found.is_empty() {
        true => Err("the repository there has none of this one's recent commits: update it there first".into()),
        false => Ok(found),
    }
}

/// Whether `commit`'s files fit, with half the free disk left.
fn fits(folder: &Path, commit: &str) -> Result<(), String> {
    let sizes = ask(folder, &["ls-tree", "-r", "--format=%(objectsize)", commit]);
    let sizes = sizes.map_err(|_| "its files are too many, or could not be listed")?;
    // A submodule's is `-`.
    let bytes = sizes.lines().filter_map(|l| l.trim().parse::<u64>().ok()).fold(0, u64::saturating_add);
    let (free, _) = crate::run::disk(folder);
    if sizes.lines().count() > MOST_FILES || bytes > MOST_BYTES.min(free / 2) {
        return Err("its files are too large for the disk there".into());
    }
    Ok(())
}

/// `pack` landed in the repository at `folder` (canonical) as a new branch and worktree, its changes not
/// committed there as here. Its folder, from the shared one. Never one that was there before.
pub(crate) fn land(folder: &Path, work: &Work, pack: File) -> Result<String, String> {
    if !commit_id(&work.commit) || !commit_id(&work.head) {
        return Err("not a commit".into());
    }
    whole(folder)?;
    let filters = filters(folder)?;
    let mut index = git(folder, &[]);
    index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).arg(format!("--max-input-size={MAX_PACK}"));
    run(index, Stdio::from(pack), None).map_err(|why| format!("its work did not arrive whole: {why}"))?;
    // Every object it needs is here, not only those the pack held.
    for commit in [&work.commit, &work.head] {
        ask(folder, &["rev-list", "--objects", "--quiet", commit, "--not", "--all"])
            .map_err(|_| "some of its history is missing there: update that repository first")?;
    }
    fits(folder, &work.commit)?;
    let parent = parent(folder)?;
    let has_branch =
        |name: &str| ask(folder, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{}", branch(name))]).is_ok();
    let name = branch_for(&work.name, |name| parent.join(name).symlink_metadata().is_ok() || has_branch(name));
    // Fails if one of that name came meanwhile: what is undone below is only ever made here.
    ask(folder, &["branch", "--no-track", &branch(&name), &work.commit])?;
    let rel = format!("{PLACE}/{name}");
    let made = ask_past(folder, &filters, &["worktree", "add", "--quiet", &rel, &branch(&name)]).and_then(|_| {
        match work.head == work.commit {
            true => Ok(String::new()),
            // As in the checkout it left: its changes not committed, its new files not added.
            false => ask_past(&parent.join(&name), &filters, &["reset", "--quiet", &work.head]),
        }
    });
    made.inspect_err(|_| discard(folder, &rel)).map(|_| rel)
}

/// The branch of the worktree at `rel`, as `land` made it.
pub(crate) fn branch_at(rel: &str) -> String {
    branch(rel.rsplit('/').next().unwrap_or(rel))
}

fn branch(name: &str) -> String {
    format!("ottospace/{name}")
}

/// Where `folder`'s worktrees go, made if it is not there. The repository's own files may make a part of it a
/// link out of the shared folder: then nothing.
fn parent(folder: &Path) -> Result<PathBuf, String> {
    let mut at = folder.to_path_buf();
    for part in PLACE.split('/') {
        at.push(part);
        let new = match std::fs::create_dir(&at) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => return Err(format!("{}: {e}", at.display())),
        };
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
            return Err(format!("{} is not a folder", at.display()));
        }
        // Unseen by the repository's own `git status`.
        if new && PLACE.ends_with(part) {
            std::fs::write(at.join(".gitignore"), "*\n").map_err(|e| format!("{}: {e}", at.display()))?;
        }
    }
    match crate::paths::real(&at) {
        Some(real) if folder.to_str().is_some_and(|folder| inside(folder, &real)) => Ok(at),
        _ => Err("its worktrees' folder is outside the shared one".into()),
    }
}

/// What `land` made at `rel` in `folder`, taken away: no job began there.
pub(crate) fn discard(folder: &Path, rel: &str) {
    let Some(name) = rel.strip_prefix(PLACE).and_then(|rest| rest.strip_prefix('/')) else { return };
    // Twice forced: a cut-off `worktree add` leaves it locked.
    let _ = ask(folder, &["worktree", "remove", "--force", "--force", rel]);
    let _ = ask(folder, &["branch", "-D", &branch(name)]);
}

#[cfg(test)]
mod tests {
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
        let mut incoming = Incoming::new(&dir.join("p")).unwrap();
        assert!(incoming.part(0, &STANDARD.encode(bytes), true));
        incoming.pack().unwrap()
    }

    #[test]
    fn parts_come_in_order_and_end_with_the_last() {
        let (dir, _) = scratch("parts");
        let new = || Incoming::new(&dir.0.join("p")).unwrap();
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
    fn only_a_whole_repository_of_the_same_history_takes_work() {
        let (_dir, app) = scratch("has");
        assert!(has(&app, &[]).unwrap_err().contains("not a git repository"));
        let commit = repo(&app);
        assert_eq!(has(&app, &["0".repeat(40), commit.clone()]).unwrap(), [commit.clone()]);
        std::fs::create_dir(app.join("sub")).unwrap();
        let asked = [commit];
        assert!(has(&app.join("sub"), &asked).unwrap_err().contains("not its top"));
        assert!(has(&app, &["0".repeat(40)]).unwrap_err().contains("none of this one's"));
        // A linked worktree: its history is outside what is shared.
        ask(&app, &["worktree", "add", "-q", "--detach", "../linked"]).unwrap();
        let linked = PathBuf::from(real(&app.join("../linked")).unwrap());
        assert!(has(&linked, &asked).unwrap_err().contains("elsewhere"));
        ask(&app, &["config", "core.sparseCheckout", "true"]).unwrap();
        assert!(has(&app, &asked).unwrap_err().contains("sparse"));
    }

    /// A pack of nothing more: the commit is here.
    fn empty(dir: &Path, app: &Path) -> File {
        let mut command = git(app, &[]);
        command.args(["pack-objects", "--stdout", "-q"]).stdin(Stdio::null());
        sent(dir, &command.output().unwrap().stdout)
    }

    fn work(name: &str, commit: &str) -> Work {
        Work { name: name.into(), commit: commit.into(), head: commit.into() }
    }

    /// A branch of that name with commits of its own is never taken or removed.
    #[test]
    fn a_name_is_never_a_path_and_never_anothers() {
        let (dir, app) = scratch("name");
        let commit = repo(&app);
        ask(&app, &["branch", "ottospace/etc-passwd"]).unwrap();
        let land = || land(&app, &work("../../Etc/passwd", &commit), empty(&dir.0, &app));
        assert_eq!(land().unwrap(), format!("{PLACE}/etc-passwd-2"));
        assert_eq!(land().unwrap(), format!("{PLACE}/etc-passwd-3"));
        discard(&app, &format!("{PLACE}/etc-passwd-3"));
        let left = ask(&app, &["branch", "--list", "--format=%(refname:short)", "ottospace/*"]).unwrap();
        assert_eq!(left, "ottospace/etc-passwd\nottospace/etc-passwd-2");
        assert!(!app.join(PLACE).join("etc-passwd-3").exists());
    }

    /// The moved files pick a filter the repository's config names, a program of theirs: it never runs.
    #[cfg(unix)]
    #[test]
    fn moved_files_run_no_filter() {
        let (dir, app) = scratch("filter");
        repo(&app);
        let ran = dir.0.join("ran");
        let script = format!("#!/bin/sh\ntouch {}\ncat\n", ran.display());
        std::fs::write(app.join("tool.sh"), script).unwrap();
        std::fs::write(app.join(".gitattributes"), "* filter=a=b.c\n").unwrap();
        ask(&app, &["add", "-A"]).unwrap();
        ask(&app, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "b"]).unwrap();
        let commit = ask(&app, &["rev-parse", "HEAD"]).unwrap();
        for key in ["clean", "smudge"] {
            ask(&app, &["config", &format!("filter.a=b.c.{key}"), "sh ./tool.sh"]).unwrap();
        }
        ask(&app, &["config", "filter.a=b.c.required", "true"]).unwrap();
        let head = ask(&app, &["rev-parse", "HEAD^"]).unwrap();
        land(&app, &Work { name: "x".into(), commit, head }, empty(&dir.0, &app)).unwrap();
        assert!(!ran.exists(), "a filter ran");
    }

    /// Work that is not whole, or a folder of the repository's that leads out: nothing is left behind.
    #[test]
    fn work_that_cannot_land_leaves_nothing() {
        let (dir, app) = scratch("land");
        let commit = repo(&app);
        let why = land(&app, &work("fix", &commit), sent(&dir.0, b"junk")).unwrap_err();
        assert!(why.contains("did not arrive whole"), "{why}");
        assert!(land(&app, &work("fix", "HEAD"), empty(&dir.0, &app)).is_err());
        assert_eq!(ask(&app, &["branch", "--list", "ottospace/*"]).unwrap(), "");
        #[cfg(unix)]
        {
            let out = dir.0.join("out");
            std::fs::create_dir(&out).unwrap();
            std::os::unix::fs::symlink(&out, app.join(".ottospace")).unwrap();
            let why = land(&app, &work("fix", &commit), empty(&dir.0, &app)).unwrap_err();
            assert!(why.contains("is not a folder"), "{why}");
            assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "nothing written past the link");
        }
    }
}
