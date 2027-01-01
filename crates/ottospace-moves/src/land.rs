//! A task's work landed: the commits both sides have, and a pack of what is past them in a worktree of
//! its own inside the folder, with no hook or filter run.

use std::fs::{File, OpenOptions};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_core::paths::{inside, runner_config};
use ottospace_core::repos::branch_for;
use ottospace_core::review::commit_id;
use ottospace_link::msg::{MAX_PACK, Work};

use crate::disk::{disk, real};
use crate::git::{WITHIN, ask, ask_past, git, programs, run};
use crate::take::hidden;

/// Where tasks work, inside their shared folder: its policy's file check holds as it is.
const PLACE: &str = ".ottospace/worktrees";

/// The most files a moved checkout may hold, and their bytes: a small pack can unfold to a full disk.
const MOST_FILES: usize = 1_000_000;
const MOST_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// A pack on its way, in parts.
pub struct Incoming {
    file: File,
    next: u32,
    size: u64,
    whole: bool,
}

impl Incoming {
    /// `at`: a new file (0600), unlinked at once where the system lets it be.
    pub fn new(at: &Path) -> std::io::Result<Self> {
        let _ = std::fs::remove_file(at);
        let mut new = OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        let file = new.read(true).write(true).create_new(true).open(at)?;
        #[cfg(unix)]
        std::fs::remove_file(at)?;
        Ok(Self { file, next: 0, size: 0, whole: false })
    }

    /// Part `n`, in order: false for one out of turn, after the last, or past `MAX_PACK`.
    pub fn part(&mut self, n: u32, data: &str, last: bool) -> bool {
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

    /// The bytes here so far.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The pack from its start, once whole.
    pub fn pack(mut self) -> Option<File> {
        (self.whole && self.file.rewind().is_ok()).then_some(self.file)
    }
}

/// Whether `folder` (canonical) is a repository's own checkout, all of it in there. A folder inside one, or a
/// linked worktree, keeps its history outside what is shared.
pub(crate) fn whole(folder: &Path) -> Result<(), String> {
    let at = |what: &str| {
        let said = ask(folder, &["rev-parse", "--path-format=absolute", what]);
        said.map(|path| real(Path::new(&path))).map_err(|_| "that folder there is not a git repository")
    };
    let here = real(folder);
    let git = real(&folder.join(".git"));
    if here.is_none() || at("--show-toplevel")? != here {
        return Err("that folder there is inside a repository, not its top".into());
    }
    let objects = real(&folder.join(".git").join("objects"));
    let within = |path: &Option<String>| match (folder.to_str(), path) {
        (Some(folder), Some(path)) => inside(folder, path),
        _ => false,
    };
    if at("--git-common-dir")? != git || !within(&git) || !within(&objects) {
        return Err("that folder there is a worktree of a repository elsewhere".into());
    }
    dense(folder)
}

/// A sparse checkout would hide moved files.
fn dense(folder: &Path) -> Result<(), String> {
    match ask(folder, &["config", "--type=bool", "--get", "core.sparseCheckout"]).is_ok_and(|on| on == "true") {
        true => Err("that repository there is a sparse checkout".into()),
        false => Ok(()),
    }
}

/// Which of `commits` the repository at `folder` has: one at least.
pub fn has(folder: &Path, commits: &[String]) -> Result<Vec<String>, String> {
    whole(folder)?;
    let found = known(folder, commits)?;
    match found.is_empty() {
        true => Err("the repository there has none of this one's recent commits: update it there first".into()),
        false => Ok(found),
    }
}

/// Which of `commits` are in the repository at `folder`.
pub(crate) fn known(folder: &Path, commits: &[String]) -> Result<Vec<String>, String> {
    let mut command = git(folder, &[]);
    command.args(["cat-file", "--batch-check=%(objectname) %(objecttype)"]);
    let out = run(command, Some(commits.join("\n") + "\n"), WITHIN)?;
    Ok(out.lines().filter_map(|l| l.strip_suffix(" commit")).map(str::to_string).collect())
}

/// Whether `commit`'s files fit at `at`, with half the free disk left.
fn fits(folder: &Path, commit: &str, at: &Path) -> Result<(), String> {
    let sizes = ask(folder, &["ls-tree", "-r", "--format=%(objectsize)", commit]);
    let sizes = sizes.map_err(|_| "its files are too many, or could not be listed")?;
    // A submodule's is `-`.
    let bytes = sizes.lines().filter_map(|l| l.trim().parse::<u64>().ok()).fold(0, u64::saturating_add);
    let (free, _) = disk(at);
    if sizes.lines().count() > MOST_FILES || bytes > MOST_BYTES.min(free / 2) {
        return Err("its files are too large for the disk they go to".into());
    }
    Ok(())
}

/// `pack` landed in the repository at `folder` (canonical) as a new branch and worktree, its changes not
/// committed there as here. Its folder, from the shared one. Never one that was there before, nor one of `taken`:
/// a removed one's name would send its old job to another's.
pub fn land(folder: &Path, work: &Work, pack: File, taken: &[String]) -> Result<String, String> {
    named(work)?;
    let _one = one();
    whole(folder)?;
    let off = programs(folder, WITHIN)?;
    unpack(folder, &off, work, pack)?;
    own(folder, &off, work, taken)
}

/// A new branch named for `name` and its worktree, at the commit the repository at `folder` (canonical) is on.
/// What is not committed there stays there. Its folder, from the shared one, none of `taken`.
pub fn fresh(folder: &Path, name: &str, taken: &[String]) -> Result<String, String> {
    let _one = one();
    whole(folder)?;
    let commit = ask(folder, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])
        .map_err(|_| "the repository there has no commit yet")?;
    let off = programs(folder, WITHIN)?;
    own(folder, &off, &Work { name: name.into(), head: commit.clone(), commit }, taken)
}

/// One lands at a time: two of one title would pick one name, and a config read before a wait is an old one.
fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `work`, its commits here, in a new branch and worktree inside `folder`.
fn own(folder: &Path, off: &[String], work: &Work, taken: &[String]) -> Result<String, String> {
    fits(folder, &work.commit, folder)?;
    let parent = parent(folder)?;
    let has_branch =
        |name: &str| ask(folder, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{}", branch(name))]).is_ok();
    let name = branch_for(&work.name, |name| {
        taken.contains(&rel(name)) || parent.join(name).symlink_metadata().is_ok() || has_branch(name)
    });
    place(folder, off, work, &branch(&name), &parent.join(&name))?;
    Ok(rel(&name))
}

/// `pack` landed in the user's own repository at `repo`, as `land` does, on the new branch and in the new folder
/// `at` picks once it is whole. That folder and branch.
pub fn land_at(
    repo: &Path,
    work: &Work,
    pack: File,
    at: impl FnOnce() -> Result<(PathBuf, String), String>,
) -> Result<(PathBuf, String), String> {
    named(work)?;
    dense(repo)?;
    let off = programs(repo, WITHIN)?;
    unpack(repo, &off, work, pack)?;
    // What is not committed is what is past `head`: one elsewhere would show other work as its changes.
    ask(repo, &["merge-base", "--is-ancestor", &work.head, &work.commit]).map_err(|_| "its commits do not add up")?;
    let (path, branch) = at()?;
    fits(repo, &work.commit, path.parent().unwrap_or(repo))?;
    // No filter, the user's own neither: one could write a file `loads` never sees. Git LFS's stay pointers.
    place(repo, &off, work, &branch, &path)?;
    Ok((path, branch))
}

/// Where the last look at job `job`'s worktree is kept under `looks`: a bare repository of ours.
fn look_store(looks: &Path, job: &str) -> Option<PathBuf> {
    let plain = !job.is_empty() && job.len() <= 64 && job.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    plain.then(|| looks.join(job))
}

/// git in that repository, whatever `safe.bareRepository` says.
fn in_store(store: &Path) -> Command {
    let mut command = git(store, &[]);
    command.env("GIT_DIR", store);
    command
}

/// `pack`, a look at job `job`'s worktree (its commit, the one it is over, the one its change is from), kept under
/// `looks` in place of the one before. It borrows what the user's repository at `repo` has; nothing is written there.
pub fn look(
    looks: &Path,
    job: &str,
    repo: &Path,
    (at, head, from): (&str, &str, Option<&str>),
    pack: File,
) -> Result<(), String> {
    named(&Work { name: String::new(), commit: at.into(), head: head.into() })?;
    let store = look_store(looks, job).ok_or("not a job's name")?;
    if !from.is_none_or(commit_id) {
        return Err("not a commit".into());
    }
    let _one = one();
    let wrote = |e: std::io::Error| format!("{}: {e}", store.display());
    std::fs::create_dir_all(looks).map_err(wrote)?;
    if pack.metadata().map_err(wrote)?.len() > disk(looks).0 / 4 {
        return Err("the disk here is nearly full".into());
    }
    if !store.join("HEAD").exists() {
        let format = ask(repo, &["rev-parse", "--show-object-format"])?;
        let mut init = git(looks, &[]);
        init.args(["init", "-q", "--bare", "--template=", &format!("--object-format={format}"), "--"]).arg(&store);
        run(init, None, WITHIN)?;
    }
    let objects = ask(repo, &["rev-parse", "--path-format=absolute", "--git-path", "objects"])?;
    std::fs::write(store.join("objects/info/alternates"), objects + "\n").map_err(wrote)?;
    let before = packs(&store);
    let had = crate::take::commits(repo)?;
    let made = looked_at(&store, &had, (at, head, from), pack);
    // The one before stays for what still reads it; an older one goes, as does one refused.
    let newest = before.iter().max_by_key(|pack| pack.metadata().and_then(|m| m.modified()).ok());
    for old in packs(&store) {
        if if made.is_ok() { before.contains(&old) && Some(&old) != newest } else { !before.contains(&old) } {
            for kind in ["idx", "rev", "pack"] {
                let _ = std::fs::remove_file(old.with_extension(kind));
            }
        }
    }
    made
}

fn packs(store: &Path) -> Vec<PathBuf> {
    let found = std::fs::read_dir(store.join("objects/pack")).into_iter().flatten().flatten().map(|entry| entry.path());
    found.filter(|path| path.extension().is_some_and(|kind| kind == "pack")).collect()
}

fn looked_at(
    store: &Path,
    had: &[String],
    (at, head, from): (&str, &str, Option<&str>),
    pack: File,
) -> Result<(), String> {
    index(in_store(store), pack)?;
    let ask = |args: &[&str], text: Option<String>| {
        let mut command = in_store(store);
        command.args(args);
        run(command, text, WITHIN)
    };
    // Every object it needs is here, past what the repository it borrows from has.
    let past = format!("{at}\n--not\n{}\n", had.join("\n"));
    ask(&["rev-list", "--objects", "--quiet", "--stdin"], Some(past)).map_err(|_| "some of its history is missing")?;
    for old in [Some(head), from].into_iter().flatten() {
        ask(&["merge-base", "--is-ancestor", old, at], None).map_err(|_| "its commits do not add up")?;
    }
    // Both, or neither.
    let from = from.map_or(format!("delete {LOOK_FROM}"), |from| format!("update {LOOK_FROM} {from}"));
    ask(&["update-ref", "--no-deref", "--stdin"], Some(format!("update {LOOK_AT} {at}\n{from}\n"))).map(drop)
}

const LOOK_AT: &str = "refs/look/at";
const LOOK_FROM: &str = "refs/look/from";

/// The last look at job `job`'s worktree kept there: its commit, and the one its change is from.
pub fn looked(looks: &Path, job: &str) -> Option<(String, Option<String>)> {
    let store = look_store(looks, job).filter(|store| store.join("HEAD").exists())?;
    let of = |what: &str| {
        let mut ask = in_store(&store);
        ask.args(["rev-parse", "--verify", "--quiet", &format!("{what}^{{commit}}")]);
        run(ask, None, WITHIN).ok().map(|id| id.trim().to_string()).filter(|id| commit_id(id))
    };
    Some((of(LOOK_AT)?, of(LOOK_FROM)))
}

/// Where its objects are.
pub fn look_objects(looks: &Path, job: &str) -> Option<PathBuf> {
    Some(look_store(looks, job)?.join("objects"))
}

/// Those of no job of `jobs` go.
pub fn unlook(looks: &Path, jobs: &[String]) {
    let _one = one();
    for entry in std::fs::read_dir(looks).into_iter().flatten().flatten() {
        if !jobs.iter().any(|job| entry.file_name() == job.as_str()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn named(work: &Work) -> Result<(), String> {
    match commit_id(&work.commit) && commit_id(&work.head) {
        true => Ok(()),
        false => Err("not a commit".into()),
    }
}

/// `pack` in the repository of `git`, whole.
fn index(mut git: Command, pack: File) -> Result<(), String> {
    git.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).arg(format!("--max-input-size={MAX_PACK}"));
    git.stdin(pack);
    run(git, None, WITHIN).map_err(|why| format!("its work did not arrive whole: {why}")).map(drop)
}

fn unpack(repo: &Path, off: &[String], work: &Work, pack: File) -> Result<(), String> {
    index(git(repo, off), pack)?;
    // Every object it needs is here, not only those the pack held.
    for commit in [&work.commit, &work.head] {
        ask(repo, &["rev-list", "--objects", "--quiet", commit, "--not", "--all"])
            .map_err(|_| "some of its history is missing where it goes: update that repository first")?;
    }
    Ok(())
}

/// The new `branch` and its worktree at `path`: both, or neither.
fn place(repo: &Path, off: &[String], work: &Work, branch: &str, path: &Path) -> Result<(), String> {
    // Fails if one of that name came meanwhile: what is undone below is only ever made here.
    ask_past(repo, off, &["branch", "--no-track", branch, &work.commit])?;
    let mut add = git(repo, off);
    add.args(["worktree", "add", "--quiet", "--"]).arg(path).arg(branch);
    let made = run(add, None, WITHIN).and_then(|_| match work.head == work.commit {
        true => Ok(String::new()),
        // As in the checkout it left: its changes not committed, its new files not added.
        false => ask_past(path, off, &["reset", "--quiet", &work.head]),
    });
    made.inspect_err(|_| undo(repo, path, branch)).map(drop)
}

/// What a runner started in `commit`'s checkout loads by itself (`runner_config`) that its changes since `base`
/// reach: another machine's hooks and settings would run here unasked. One changed; settings (JSON, TOML),
/// whatever changed: a script they run may be what did; a link, unless to another of these.
pub fn loads(repo: &Path, base: &str, commit: &str) -> Result<Vec<String>, String> {
    let config = |path: &str| path.split('/').any(runner_config);
    let changed = ask(repo, &["diff-tree", "-r", "-z", "--name-only", "--no-renames", base, commit])?;
    if changed.is_empty() {
        return Ok(Vec::new());
    }
    let mut found: Vec<String> = changed.split('\0').filter(|path| config(path)).map(String::from).collect();
    let all = ask(repo, &["ls-tree", "-r", "-z", commit])?;
    for (entry, path) in all.split('\0').filter_map(|line| line.split_once('\t')) {
        let Some((mode, blob)) = entry.split_once(" blob ").filter(|_| config(path)) else { continue };
        if found.iter().any(|f| f == path) {
            continue;
        }
        let ends = |end: &str| path.to_ascii_lowercase().ends_with(end);
        let reached = if mode == "120000" {
            // As it is: a name may end in a space.
            let mut link = git(repo, &[]);
            link.args(["cat-file", "blob", blob]);
            let to = run(link, None, WITHIN)?;
            to.contains("..") || to.starts_with('/') || !config(&to)
        } else {
            ends(".json") || ends(".toml")
        };
        if reached {
            found.push(path.into());
        }
    }
    Ok(found)
}

/// A worktree and branch made here, taken away: nothing worked there yet.
pub fn undo(repo: &Path, path: &Path, branch: &str) {
    let Ok(off) = programs(repo, WITHIN) else { return };
    // Only the one on our branch: another may have come to that folder first.
    let ours = format!("branch refs/heads/{branch}");
    let listed = ask_past(repo, &off, &["worktree", "list", "--porcelain", "-z"]).unwrap_or_default();
    let at = |of: &str| of.split('\0').find_map(|line| line.strip_prefix("worktree ")).map(PathBuf::from);
    let mine = listed.split("\0\0").find(|of| of.split('\0').any(|line| line == ours)).and_then(at);
    if mine.is_some_and(|mine| real(&mine).is_some() && real(&mine) == real(path)) {
        let _ = forced(repo, &off, path);
    }
    let _ = ask_past(repo, &off, &["branch", "-D", branch]);
}

/// The worktree `name`'s folder, from the shared one.
pub fn rel(name: &str) -> String {
    format!("{PLACE}/{name}")
}

/// The branch of the worktree at `rel`, as `land` made it.
pub fn branch_at(rel: &str) -> String {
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
    match real(&at) {
        Some(real) if folder.to_str().is_some_and(|folder| inside(folder, &real)) => Ok(at),
        _ => Err("its worktrees' folder is outside the shared one".into()),
    }
}

/// A worktree `land` or `fresh` made, as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its folder's name.
    pub name: String,
    /// None: on no branch.
    pub branch: Option<String>,
    /// Files not committed; none: git could not say.
    pub changes: Option<u32>,
    /// Commits on no other branch, a remote's included.
    pub commits: u32,
}

/// The worktrees made in the repository at `folder` (canonical), without `skip` (each from `folder`), at most
/// `most`; none if it is no repository's top.
pub fn made(folder: &Path, skip: &[String], most: usize) -> Vec<Found> {
    if whole(folder).is_err() {
        return Vec::new();
    }
    let Ok(off) = programs(folder, WITHIN) else { return Vec::new() };
    let mine = names(folder, &off).into_iter().filter(|(name, _)| !skip.contains(&rel(name)));
    let found = |(name, branch): (String, Option<String>)| {
        let held = held(folder, &name, branch.as_deref()).ok();
        Found { name, branch, changes: held.map(|(changes, _)| changes), commits: held.map_or(0, |(_, own)| own) }
    };
    mine.take(most).map(found).collect()
}

/// Each worktree's folder's name and branch, of those right in `PLACE`.
fn names(folder: &Path, off: &[String]) -> Vec<(String, Option<String>)> {
    // Not one that is a link out of the shared folder.
    let within = |place: &String| folder.to_str().is_some_and(|folder| inside(folder, place));
    let Some(place) = real(&folder.join(PLACE)).filter(within) else { return Vec::new() };
    let listed = ask_past(folder, off, &["worktree", "list", "--porcelain", "-z"]).unwrap_or_default();
    let one = |of: &str| {
        let said = |what: &str| of.split('\0').find_map(|line| line.strip_prefix(what));
        // Its folder gone: git lists it until it prunes.
        let at = real(Path::new(said("worktree ")?))?;
        let name = Path::new(&at).strip_prefix(&place).ok()?.to_str()?;
        let direct = !name.is_empty() && !name.contains(['/', '\\']);
        direct.then(|| (name.to_string(), said("branch refs/heads/").map(String::from)))
    };
    listed.split("\0\0").filter_map(one).collect()
}

/// What only the worktree `name` holds: files not committed, each counted, and commits on no other branch.
fn held(folder: &Path, name: &str, branch: Option<&str>) -> Result<(u32, u32), String> {
    let at = folder.join(PLACE).join(name);
    // Its `.git` is a file there: one that leads elsewhere brings a config of its own, and filters.
    let common = ask(&at, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    if real(Path::new(&common)) != real(&folder.join(".git")) {
        return Err("it is no longer this repository's worktree".into());
    }
    let off = programs(&at, WITHIN)?;
    hidden(&ask_past(&at, &off, &["ls-files", "-z", "-v", "--stage"])?, &at)?;
    let status = ["--no-optional-locks", "status", "--porcelain", "-z", "--no-renames", "--untracked-files=all"];
    let said = ask_past(&at, &off, &[&status[..], &["--ignore-submodules=none"]].concat())?;
    let changed: Vec<&str> = said.split('\0').filter(|line| !line.is_empty()).collect();
    // git says nothing of what is in one: `?? <name>/`.
    if let Some(inner) = changed.iter().find(|line| line.ends_with('/')) {
        return Err(format!("{} is a repository of its own in it", inner.trim_start_matches("?? ")));
    }
    let own = own_commits(&at, &off, "HEAD", branch.unwrap_or_default());
    Ok((changed.len().try_into().unwrap_or(u32::MAX), own.ok_or("git could not count its commits")?))
}

/// How many commits `tip` has that no branch but `branch` does, a remote's included.
fn own_commits(at: &Path, off: &[String], tip: &str, branch: &str) -> Option<u32> {
    let not = format!("--exclude={branch}");
    ask_past(at, off, &["rev-list", "--count", tip, "--not", "--remotes", &not, "--branches", "--"]).ok()?.parse().ok()
}

/// The worktree `name` removed, files and all, if it is as the user saw it: `changes` files not committed. The
/// branch made for it goes too, unless it holds commits nothing else has.
pub fn remove(folder: &Path, name: &str, changes: u32) -> Result<(), String> {
    let _one = one();
    whole(folder)?;
    let off = programs(folder, WITHIN)?;
    let listed = || names(folder, &off).into_iter().find(|(of, _)| of == name);
    let (_, on) = listed().ok_or("it is not there any more")?;
    let (now, own) = held(folder, name, on.as_deref())?;
    if now != changes {
        return Err("it changed there meanwhile: look again".into());
    }
    if on.is_none() && own > 0 {
        return Err("its commits are on no branch: give them one there first".into());
    }
    let gone = forced(folder, &off, &folder.join(PLACE).join(name));
    // Failed with some of its files left, git has let go of it all the same: so does its branch.
    if gone.is_err() && listed().is_some() {
        return gone;
    }
    let mine = format!("refs/heads/{}", branch(name));
    let ask = |args: &[&str]| ask_past(folder, &off, args).ok();
    let free = ask(&["for-each-ref", "--format=%(worktreepath)", &mine]).is_some_and(|at| at.is_empty());
    if let Some(tip) = ask(&["rev-parse", "--verify", "--quiet", &mine])
        && free
        && own_commits(folder, &off, &tip, &branch(name)) == Some(0)
    {
        // Only as counted: a commit made on it meanwhile keeps it.
        ask(&["update-ref", "-d", &mine, &tip]);
    }
    gone.map_err(|why| format!("some of {} is left there: {why}", rel(name)))
}

/// The worktree at `path` removed. Twice forced: a locked one too, as a cut-off `worktree add` leaves it.
fn forced(repo: &Path, off: &[String], path: &Path) -> Result<(), String> {
    let mut remove = git(repo, off);
    remove.args(["worktree", "remove", "--force", "--force", "--"]).arg(path);
    run(remove, None, WITHIN).map(drop)
}

/// What `land` made at `rel` in `folder`, taken away: no job began there.
pub fn discard(folder: &Path, rel: &str) {
    let Some(name) = rel.strip_prefix(PLACE).and_then(|rest| rest.strip_prefix('/')) else { return };
    undo(folder, &folder.join(rel), &branch(name));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    use crate::Scratch;

    fn scratch(name: &str) -> (Scratch, PathBuf) {
        let dir = Scratch::new(name).unwrap();
        std::fs::create_dir(dir.0.join("app")).unwrap();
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
        command.args(["pack-objects", "--stdout", "-q"]);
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
        let land = || land(&app, &work("../../Etc/passwd", &commit), empty(&dir.0, &app), &[]);
        assert_eq!(land().unwrap(), format!("{PLACE}/etc-passwd-2"));
        assert_eq!(land().unwrap(), format!("{PLACE}/etc-passwd-3"));
        discard(&app, &format!("{PLACE}/etc-passwd-3"));
        let left = ask(&app, &["branch", "--list", "--format=%(refname:short)", "ottospace/*"]).unwrap();
        assert_eq!(left, "ottospace/etc-passwd\nottospace/etc-passwd-2");
        assert!(!app.join(PLACE).join("etc-passwd-3").exists());
    }

    /// At its last commit, what is not committed left where it is; two of one title at once get one each.
    #[test]
    fn a_fresh_worktree_is_at_the_last_commit_and_its_own() {
        let (_dir, app) = scratch("fresh");
        assert!(fresh(&app, "x", &[]).unwrap_err().contains("not a git repository"));
        ask(&app, &["init", "-q"]).unwrap();
        assert!(fresh(&app, "x", &[]).unwrap_err().contains("no commit"));
        let commit = repo(&app);
        std::fs::write(app.join("a"), "changed").unwrap();
        let mut both = std::thread::scope(|s| {
            [(); 2].map(|_| s.spawn(|| fresh(&app, "Fix it", &[]))).map(|made| made.join().unwrap().unwrap())
        });
        both.sort();
        assert_eq!(both, [format!("{PLACE}/fix-it"), format!("{PLACE}/fix-it-2")]);
        for dir in both {
            let at = app.join(&dir);
            assert_eq!(std::fs::read_to_string(at.join("a")).unwrap(), "a");
            assert_eq!(ask(&at, &["rev-parse", "HEAD"]).unwrap(), commit);
            assert_eq!(ask(&at, &["branch", "--show-current"]).unwrap(), branch_at(&dir));
        }
        assert_eq!(std::fs::read_to_string(app.join("a")).unwrap(), "changed");
    }

    /// On the user's own Mac: where the caller says, its changes not committed; undone, nothing of it is left.
    #[test]
    fn work_lands_where_it_is_told_and_is_undone_whole() {
        let (dir, app) = scratch("at");
        let head = repo(&app);
        std::fs::write(app.join("a"), "changed").unwrap();
        ask(&app, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qam", "b"]).unwrap();
        let commit = ask(&app, &["rev-parse", "HEAD"]).unwrap();
        ask(&app, &["reset", "-q", "--hard", &head]).unwrap();
        let work = Work { name: "x".into(), commit, head: head.clone() };
        let place = || Ok((dir.0.join("tree"), "fix".to_string()));
        let (path, branch) = land_at(&app, &work, empty(&dir.0, &app), place).unwrap();
        assert_eq!(std::fs::read_to_string(path.join("a")).unwrap(), "changed");
        assert_eq!((ask(&path, &["rev-parse", "HEAD"]).unwrap(), branch.as_str()), (head, "fix"));
        // One of that name is another's: neither it nor its folder is touched.
        let again = || Ok((dir.0.join("other"), "fix".to_string()));
        assert!(land_at(&app, &work, empty(&dir.0, &app), again).is_err());
        assert!(path.join("a").exists() && !dir.0.join("other").exists());
        // Another's worktree where it was to go, its work not committed: it stays, our branch goes.
        let taken = || Ok((path.clone(), "ours".to_string()));
        std::fs::write(path.join("theirs"), "x").unwrap();
        assert!(land_at(&app, &work, empty(&dir.0, &app), taken).is_err());
        assert!(path.join("theirs").exists());
        assert_eq!(ask(&app, &["branch", "--list", "ours"]).unwrap(), "");
        undo(&app, &path, &branch);
        assert!(!path.exists());
        assert_eq!(ask(&app, &["branch", "--list", "fix"]).unwrap(), "");
        // Commits that are not under its changes: they would show as undone.
        let astray = Work { name: "x".into(), commit: work.head.clone(), head: work.commit.clone() };
        let place = || Ok((dir.0.join("tree"), "fix".to_string()));
        assert!(land_at(&app, &astray, empty(&dir.0, &app), place).unwrap_err().contains("add up"));
    }

    /// To look at alone, in a repository of ours: nothing is written in the user's. The one before the last goes,
    /// as does one refused; and all of a job that is no more.
    #[test]
    fn a_look_is_kept_beside_the_repository() {
        let (dir, app) = scratch("look");
        let head = repo(&app);
        let there = dir.0.join("there");
        ask(&dir.0, &["clone", "-q", "app", "there"]).unwrap();
        let looks = dir.0.join("looks");
        let commit = |text: &str| {
            std::fs::write(there.join("a"), text).unwrap();
            ask(&there, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qam", "b"]).unwrap();
            ask(&there, &["rev-parse", "HEAD"]).unwrap()
        };
        let pack = |at: &str| {
            let mut packs = git(&there, &[]);
            packs.args(["pack-objects", "--revs", "--thin", "--stdout", "-q"]);
            sent(&dir.0, run_bytes(packs, &format!("{at}\n^{head}\n")).as_slice())
        };
        let files = || {
            let mut all: Vec<_> = walk(&app);
            all.sort();
            all
        };
        let before = files();
        let one = commit("one");
        let take = |job: &str, at: &str, from: Option<&str>| look(&looks, job, &app, (at, &head, from), pack(at));
        assert!(take("../x", &one, Some(&head)).is_err() && !dir.0.join("x").exists(), "a job's name is no path");
        assert!(take("job-1", &one, Some("--all")).is_err());
        assert_eq!(looked(&looks, "job-1"), None);
        take("job-1", &one, Some(&head)).unwrap();
        assert_eq!(looked(&looks, "job-1"), Some((one.clone(), Some(head.clone()))));
        let store = looks.join("job-1");
        assert_eq!(packs(&store).len(), 1);
        // One that does not add up leaves the last as it was.
        let two = commit("two");
        assert!(look(&looks, "job-1", &app, (&two, &"0".repeat(40), None), pack(&two)).is_err());
        assert_eq!((looked(&looks, "job-1").unwrap().0, packs(&store).len()), (one, 1));
        take("job-1", &two, None).unwrap();
        let three = commit("three");
        take("job-1", &three, None).unwrap();
        assert_eq!((looked(&looks, "job-1"), packs(&store).len()), (Some((three, None)), 2));
        assert_eq!(files(), before, "nothing in the user's repository");
        unlook(&looks, &["job-1".into()]);
        assert!(store.exists());
        unlook(&looks, &[]);
        assert!(!store.exists());
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
        entries.flat_map(|at| if at.is_dir() { walk(&at) } else { vec![at] }).collect()
    }

    fn run_bytes(mut command: Command, text: &str) -> Vec<u8> {
        command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
        let mut child = command.spawn().unwrap();
        child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        child.wait_with_output().unwrap().stdout
    }

    /// Hooks and settings changed there are named; a link to one's own instructions is not.
    #[cfg(unix)]
    #[test]
    fn what_a_runner_would_load_is_named() {
        let (_dir, app) = scratch("loads");
        let commit = || {
            ask(&app, &["add", "-Af"]).unwrap();
            ask(&app, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "b"]).unwrap();
            ask(&app, &["rev-parse", "HEAD"]).unwrap()
        };
        repo(&app);
        std::fs::write(app.join("AGENTS.md"), "a").unwrap();
        std::os::unix::fs::symlink("AGENTS.md", app.join("CLAUDE.md")).unwrap();
        let base = commit();
        std::fs::write(app.join("a"), "code").unwrap();
        let code = commit();
        assert!(loads(&app, &base, &code).unwrap().is_empty());
        std::fs::create_dir_all(app.join("sub/.Claude")).unwrap();
        std::fs::write(app.join("sub/.Claude/settings.json"), "{}").unwrap();
        std::os::unix::fs::symlink("a", app.join(".mcp.json")).unwrap();
        let hooks = commit();
        assert_eq!(loads(&app, &base, &hooks).unwrap(), [".mcp.json", "sub/.Claude/settings.json"]);
        assert!(loads(&app, &hooks, &hooks).unwrap().is_empty(), "nothing changed");
        std::os::unix::fs::symlink("AGENTS.md ", app.join("sub/AGENTS.md")).unwrap();
        // A link and a hook as they were: what they lead to may not be.
        std::fs::write(app.join("a"), "other code").unwrap();
        let named = loads(&app, &hooks, &commit()).unwrap();
        assert_eq!(named, ["sub/AGENTS.md", ".mcp.json", "sub/.Claude/settings.json"]);
        assert!(loads(&app, "gone", &hooks).is_err());
    }

    /// The moved files pick a filter the repository's config names, a program of theirs: it never runs, nor does
    /// a hook the config names (git 2.54).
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
        for event in ["post-checkout", "post-index-change", "reference-transaction"] {
            ask(&app, &["config", "--add", "hook.x.event", event]).unwrap();
        }
        ask(&app, &["config", "hook.x.command", "sh ./tool.sh"]).unwrap();
        let head = ask(&app, &["rev-parse", "HEAD^"]).unwrap();
        land(&app, &Work { name: "x".into(), commit, head }, empty(&dir.0, &app), &[]).unwrap();
        assert!(!ran.exists(), "a filter or a hook ran");
    }

    /// A condition of its config's could name a filter in the new worktree alone.
    #[test]
    fn a_config_with_a_condition_takes_no_work() {
        let (dir, app) = scratch("include");
        let commit = repo(&app);
        ask(&app, &["config", "includeIf.gitdir:**/worktrees/**.path", "../more"]).unwrap();
        let why = land(&app, &work("fix", &commit), empty(&dir.0, &app), &[]).unwrap_err();
        assert!(why.contains("includeIf"), "{why}");
        assert!(!app.join(PLACE).exists());
    }

    /// Each worktree is listed with what only it holds; removed only as the user saw it, its branch kept while
    /// it alone has a commit.
    #[test]
    fn a_worktree_is_removed_as_it_was_seen_and_its_commits_stay() {
        let (_dir, app) = scratch("remove");
        repo(&app);
        for name in ["clean", "worked"] {
            fresh(&app, name, &[]).unwrap();
        }
        // One of the user's own, elsewhere in it, is not listed.
        ask(&app, &["worktree", "add", "-q", "-b", "mine", "mine"]).unwrap();
        let at = app.join(PLACE).join("worked");
        std::fs::write(at.join("b"), "b").unwrap();
        ask(&at, &["add", "b"]).unwrap();
        ask(&at, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "b"]).unwrap();
        std::fs::write(at.join("a"), "changed").unwrap();
        std::fs::write(at.join("new"), "new").unwrap();
        let of = |name: &str, changes, commits| Found {
            name: name.into(),
            branch: Some(branch(name)),
            changes: Some(changes),
            commits,
        };
        let mut found = made(&app, &[], 9);
        found.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(found, [of("clean", 0, 0), of("worked", 2, 1)]);
        assert_eq!(made(&app, &[], 1).len(), 1);
        assert!(remove(&app, "worked", 1).unwrap_err().contains("changed"), "not as it was seen");
        assert!(at.exists());
        for (name, changes) in [("worked", 2), ("clean", 0)] {
            remove(&app, name, changes).unwrap();
        }
        assert!(!at.exists() && made(&app, &[], 9).is_empty());
        let left = ask(&app, &["branch", "--list", "--format=%(refname:short)", "ottospace/*"]).unwrap();
        assert_eq!(left, branch("worked"), "the one with a commit of its own");
        for name in ["../../mine", "mine", "", "clean"] {
            assert!(remove(&app, name, 0).is_err(), "{name:?}");
        }
        assert!(app.join("mine").exists());
    }

    /// Commits on no branch would be lost with their worktree: it stays.
    #[test]
    fn a_worktree_whose_commits_are_on_no_branch_stays() {
        let (_dir, app) = scratch("detached");
        repo(&app);
        fresh(&app, "x", &[]).unwrap();
        let at = app.join(PLACE).join("x");
        ask(&at, &["checkout", "-q", "--detach"]).unwrap();
        let commit =
            ["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "b"];
        ask(&at, &commit).unwrap();
        assert!(remove(&app, "x", 0).unwrap_err().contains("no branch"));
        assert!(at.exists());
    }

    /// Work that is not whole, or a folder of the repository's that leads out: nothing is left behind.
    #[test]
    fn work_that_cannot_land_leaves_nothing() {
        let (dir, app) = scratch("land");
        let commit = repo(&app);
        let why = land(&app, &work("fix", &commit), sent(&dir.0, b"junk"), &[]).unwrap_err();
        assert!(why.contains("did not arrive whole"), "{why}");
        assert!(land(&app, &work("fix", "HEAD"), empty(&dir.0, &app), &[]).is_err());
        assert_eq!(ask(&app, &["branch", "--list", "ottospace/*"]).unwrap(), "");
        #[cfg(unix)]
        {
            let out = dir.0.join("out");
            std::fs::create_dir(&out).unwrap();
            std::os::unix::fs::symlink(&out, app.join(".ottospace")).unwrap();
            let why = land(&app, &work("fix", &commit), empty(&dir.0, &app), &[]).unwrap_err();
            assert!(why.contains("is not a folder"), "{why}");
            assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "nothing written past the link");
        }
    }

    /// What `git status` leaves out by default is counted, or keeps it: a new folder's files, new files a config
    /// hides, a repository of its own in it, a file marked to be left alone, a `.git` that leads elsewhere.
    #[test]
    fn nothing_in_a_worktree_goes_uncounted() {
        let (dir, app) = scratch("uncounted");
        repo(&app);
        ask(&app, &["config", "status.showUntrackedFiles", "no"]).unwrap();
        let new = |name: &str| app.join(fresh(&app, name, &[]).unwrap());
        let changes = |name: &str| made(&app, &[], 9).into_iter().find(|t| t.name == name).unwrap().changes;
        let folder = new("folder");
        std::fs::create_dir(folder.join("sub")).unwrap();
        for file in ["one", "two"] {
            std::fs::write(folder.join("sub").join(file), "x").unwrap();
        }
        assert_eq!(changes("folder"), Some(2));
        let nested = new("nested");
        std::fs::create_dir(nested.join("inner")).unwrap();
        repo(&nested.join("inner"));
        let marked = new("marked");
        ask(&marked, &["update-index", "--assume-unchanged", "a"]).unwrap();
        std::fs::write(marked.join("a"), "changed").unwrap();
        let led = new("led");
        std::fs::create_dir(dir.0.join("other")).unwrap();
        repo(&dir.0.join("other"));
        std::fs::write(led.join(".git"), format!("gitdir: {}", dir.0.join("other/.git").display())).unwrap();
        for name in ["nested", "marked", "led"] {
            assert_eq!(changes(name), None, "{name}");
            assert!(remove(&app, name, 0).is_err() && app.join(PLACE).join(name).exists(), "{name}");
        }
        assert!(made(&app, &[rel("folder")], 9).iter().all(|t| t.name != "folder"), "left out");
    }

    /// A submodule checked out there and in conflict: `git status` would run a program its own config names.
    /// Never checked out, or another file in conflict: counted as before.
    #[test]
    fn a_submodule_in_conflict_runs_no_program() {
        let (dir, app) = scratch("conflict");
        let commit = repo(&app);
        let blob = ask(&app, &["rev-parse", "HEAD:a"]).unwrap();
        let at = app.join(fresh(&app, "x", &[]).unwrap());
        let conflict = |entry: &str, name: &str| {
            ask(&at, &["rm", "-q", "-f", "--cached", "--ignore-unmatch", "--", name]).unwrap();
            let mut index = git(&at, &[]);
            index.args(["update-index", "--index-info"]);
            let stages: String = (1..4).map(|stage| format!("{entry} {stage}\t{name}\n")).collect();
            run(index, Some(stages), WITHIN).unwrap();
        };
        let changes = || made(&app, &[], 9)[0].changes;
        conflict(&format!("100644 {blob}"), "a");
        assert_eq!(changes(), Some(1), "a file in conflict");
        let (sub, ran) = (at.join("sub"), dir.0.join("ran"));
        std::fs::create_dir(&sub).unwrap();
        conflict(&format!("160000 {commit}"), "sub");
        assert_eq!(changes(), Some(2), "a submodule never checked out");
        repo(&sub);
        ask(&sub, &["config", "filter.x.clean", &format!("touch '{}'; cat", ran.display())]).unwrap();
        std::fs::write(sub.join(".gitattributes"), "* filter=x\n").unwrap();
        std::fs::write(sub.join("a"), "b").unwrap();
        let count = changes();
        assert!(!ran.exists(), "a program of the submodule's config ran");
        assert_eq!(count, None);
        assert!(remove(&app, "x", 2).unwrap_err().contains("sub is a submodule") && at.exists());
        assert!(!ran.exists());
    }

    /// A tag of the branch's name does not stand for it; a removed one's name is no later task's.
    #[test]
    fn a_removed_worktrees_branch_is_told_from_a_tag_and_its_name_not_used_again() {
        let (_dir, app) = scratch("tag");
        repo(&app);
        let at = app.join(fresh(&app, "x", &[]).unwrap());
        ask(&app, &["tag", "ottospace/x"]).unwrap();
        std::fs::write(at.join("a"), "b").unwrap();
        ask(&at, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qam", "b"]).unwrap();
        assert_eq!(made(&app, &[], 9)[0].commits, 1);
        remove(&app, "x", 0).unwrap();
        ask(&app, &["show-ref", "--verify", "refs/heads/ottospace/x"]).expect("its commit's branch stays");
        let used = [rel("y")];
        assert_eq!(fresh(&app, "y", &used).unwrap(), rel("y-2"));
    }
}
