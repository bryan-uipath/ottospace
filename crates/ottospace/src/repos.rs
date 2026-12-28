//! Finds repositories on disk for the Repos section. Reads git's own files; runs no `git`.

use std::fs;
use std::path::{Path, PathBuf};

use ottospace_core::repos::{Repo, Worktree, branch_of, name_of, worktree_path};

/// Where to look. Each directory is a repository itself, or holds repositories one level down.
pub fn roots() -> Vec<PathBuf> {
    crate::config::repo_roots()
}

/// Every repository under `roots()`, unsorted. The core arranges the list.
pub fn scan() -> Vec<Repo> {
    roots().iter().flat_map(|root| found_in(root)).collect()
}

/// The repository `dir` (resolved) is in: the nearest folder up with a `.git`; a linked
/// worktree's (`gitdir: /code/app/.git/worktrees/app-2`) is its main repository, `/code/app`.
/// `None`: in none.
pub fn repository_of(dir: &Path) -> Option<PathBuf> {
    let top = dir.ancestors().find(|at| at.join(".git").exists())?;
    let pointer = text(&top.join(".git")).and_then(|text| Some(top.join(text.trim().strip_prefix("gitdir: ")?)));
    let main = pointer.and_then(|git_dir| {
        let worktrees = git_dir.canonicalize().ok()?.parent()?.to_path_buf();
        let dot_git = worktrees.parent().filter(|_| worktrees.ends_with("worktrees"))?;
        dot_git.ends_with(".git").then(|| dot_git.parent().map(Path::to_path_buf)).flatten()
    });
    Some(main.unwrap_or_else(|| top.to_path_buf()))
}

/// The repositories of one directory: itself, or those it holds one level down.
pub fn found_in(root: &Path) -> Vec<Repo> {
    if root.join(".git").exists() {
        return read(root).into_iter().collect();
    }
    let children = fs::read_dir(root).into_iter().flatten().flatten().map(|entry| entry.path());
    // A clone on its way (`clone::staging`) is no repository yet.
    let staged = |dir: &PathBuf| {
        dir.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(ottospace_core::clone::STAGING))
    };
    children.filter(|dir| !staged(dir) && dir.join(".git").exists()).filter_map(|dir| read(&dir)).collect()
}

/// The repository at `dir`. A linked worktree (its `.git` is a file) reads as a repository with
/// no worktrees of its own; the core drops it if its main repository lists it.
///
/// Every path is resolved (symlinks, `..`), so a worktree found through its repository and the
/// same directory found by itself have the same path, and the core can tell they are one.
fn read(dir: &Path) -> Option<Repo> {
    let dir = dir.canonicalize().ok()?;
    let git_dir = git_dir(&dir)?;
    let linked = fs::read_dir(git_dir.join("worktrees")).into_iter().flatten().flatten().filter_map(|entry| {
        // The worktree's `.git` file: absolute, or relative to this entry. Gone if the worktree
        // was deleted and git has not pruned it yet.
        let backlink = entry.path().join(text(&entry.path().join("gitdir"))?.trim()).canonicalize().ok()?;
        let path = worktree_path(&backlink.to_string_lossy())?;
        // `git worktree lock` leaves a `locked` file: git then refuses to remove it.
        let locked = entry.path().join("locked").exists();
        Some(Worktree { name: name_of(&path), branch: branch(&entry.path()), path, locked })
    });
    let path = dir.to_string_lossy().into_owned();
    Some(Repo { name: name_of(&path), branch: branch(&git_dir), worktrees: linked.collect(), path })
}

/// The checkout `dir` is in: the nearest folder up with a `.git`, and its branch. `None`: in none.
pub fn checkout_of(dir: &Path) -> Option<(PathBuf, Option<String>)> {
    let top = dir.ancestors().find(|at| at.join(".git").exists())?;
    Some((top.to_path_buf(), branch(&git_dir(top)?)))
}

/// The length of a checkout's `HEAD` log (`<gitdir>/logs/HEAD`): it grows by a line per commit.
/// One stat, no `git`. A checkout with no log yet (no commit) is 0, so its first commit grows it.
/// `None`: no checkout, or the log cannot be read.
pub fn head_log(checkout: &Path) -> Option<u64> {
    match fs::metadata(git_dir(checkout)?.join("logs").join("HEAD")) {
        Ok(meta) => meta.is_file().then(|| meta.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(0),
        Err(_) => None,
    }
}

/// Each checkout's `head_log`, for a background thread: a stat waits as long as the disk does.
pub(crate) fn head_logs(checkouts: Vec<String>) -> Vec<(String, u64)> {
    let logs = checkouts.into_iter().filter_map(|path| head_log(Path::new(&path)).map(|log| (path, log))).collect();
    slow_disk_stand_in();
    logs
}

/// A test run's slow disk: a read ends only once the file `OTTOSPACE_HEADS_HOLD` names is gone.
fn slow_disk_stand_in() {
    let hold = std::env::var_os("OTTOSPACE_E2E").and_then(|_| std::env::var_os("OTTOSPACE_HEADS_HOLD"));
    while hold.as_ref().is_some_and(|hold| Path::new(hold).exists()) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A checkout's index as last written (its time and size, mixed): staging moves it, the file not.
pub fn index_stamp(checkout: &Path) -> Option<u64> {
    stamp(fs::metadata(git_dir(checkout)?.join("index")).ok()?)
}

/// A file's time and size, mixed.
pub(crate) fn stamp(meta: fs::Metadata) -> Option<u64> {
    let at = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((at.as_nanos() as u64) ^ meta.len().rotate_left(48))
}

/// A checkout's git folder: its `.git`, or where its `.git` file points (a linked worktree's).
pub(crate) fn git_dir(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    // e.g. `gitdir: /code/app/.git/worktrees/app-2`, or relative to `dir`.
    let pointer = text(&dot_git)?;
    dir.join(pointer.trim().strip_prefix("gitdir: ")?).canonicalize().ok()
}

/// The branch checked out, or a short commit id, as `HEAD` in `git_dir` says.
fn branch(git_dir: &Path) -> Option<String> {
    text(&git_dir.join("HEAD")).and_then(|head| branch_of(&head))
}

/// A small regular file's text. Not a pipe or device (reading one would hang), and not a huge file.
fn text(file: &Path) -> Option<String> {
    small_text(file, 4096)
}

/// As `text`, up to `most` bytes.
pub(crate) fn small_text(file: &Path, most: u64) -> Option<String> {
    let meta = fs::metadata(file).ok()?;
    (meta.is_file() && meta.len() < most).then(|| fs::read_to_string(file).ok()).flatten()
}
