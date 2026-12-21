//! A new worktree's Cargo `target/`, cloned from its repository's checkout (`warm_target` flag):
//! an APFS copy-on-write clone, so dependencies are neither built nor stored twice, and each
//! worktree still has a `target/` (and Cargo lock) of its own. See `docs/ai/warm-target.md`.
//! Cargo may replace this: a shared `build-dir`, once `-Z fine-grain-locking` is stable.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;
use std::{fs, io};

/// `<sys/clonefile.h>`; libc has none.
const CLONE_NOFOLLOW: u32 = 1;

/// A clone of a checkout's `target/`, waiting beside the worktrees for one to be made. Dropped, it goes.
pub struct Warm {
    staged: PathBuf,
    since: SystemTime,
}

impl Warm {
    /// Clones the `target/` of the checkout at `repo` into `root` (`worktrees_dir`), under Cargo's
    /// locks; none if a build runs there, it has none, or `root` is on another volume. Before the
    /// worktree's checkout: its sources are then newer, so Cargo builds the workspace's own crates
    /// again; and no lock is held while git runs a hook, which may run Cargo.
    pub fn stage(repo: &Path, root: &Path) -> Option<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let target = repo.join("target");
        if !repo.join("Cargo.toml").is_file() || !is_dir(&target) {
            return None;
        }
        let held = Held::take(&target)?;
        fs::create_dir_all(root).ok()?;
        let name = format!(".warm-target-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let warm = Self { staged: root.join(name), since: SystemTime::now() };
        clone(&target, &warm.staged).ok()?;
        // A profile's first build makes its lock after ours were listed: part of it may be here.
        (locks(&warm.staged, DEPTH).len() == held.0.len()).then_some(warm)
    }

    /// Moves it into the new `worktree`, never over a `target` there. Best effort: a worktree that is
    /// no Cargo project, or where git would list it, stays cold; so does one whose files a hook
    /// dated before the clone (`git restore-mtime`), as Cargo would take the clone's crates for its own.
    pub fn place(self, worktree: &Path) {
        let dated = fs::metadata(worktree.join("Cargo.toml")).and_then(|meta| meta.modified());
        if dated.is_ok_and(|at| at >= self.since) && ignored(worktree) {
            let _ = crate::worktree::rename_new(&self.staged, &worktree.join("target"));
        }
    }
}

impl Drop for Warm {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.staged);
    }
}

/// How deep Cargo's locks are looked for: `target/<tool's>/<triple>/<profile>/.cargo-lock`.
const DEPTH: usize = 3;

/// Cargo's locks in a `target/`, held.
struct Held(Vec<fs::File>);

impl Held {
    /// None if there is none, or a build has one.
    fn take(target: &Path) -> Option<Self> {
        let mut held = Self(Vec::new());
        for lock in locks(target, DEPTH) {
            let file = fs::File::open(lock).ok()?;
            file.try_lock().ok()?;
            held.0.push(file);
        }
        (!held.0.is_empty()).then_some(held)
    }
}

impl Drop for Held {
    /// Unlocked, not only closed: a child forked meanwhile has the open files too, until it execs.
    fn drop(&mut self) {
        for lock in &self.0 {
            let _ = lock.unlock();
        }
    }
}

/// Cargo's lock files under `at` (`.cargo-lock`, `.cargo-build-lock`), links not followed. A folder
/// with one is a profile's: not looked into.
fn locks(at: &Path, depth: usize) -> Vec<PathBuf> {
    let paths: Vec<PathBuf> = fs::read_dir(at).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    let is_lock = |path: &&PathBuf| {
        let name = path.file_name().unwrap_or_default().as_bytes();
        name.starts_with(b".cargo") && name.ends_with(b"lock") && fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
    };
    let here: Vec<PathBuf> = paths.iter().filter(is_lock).cloned().collect();
    if !here.is_empty() || depth == 0 {
        return here;
    }
    paths.iter().filter(|path| is_dir(path)).flat_map(|path| locks(path, depth - 1)).collect()
}

fn clone(from: &Path, to: &Path) -> io::Result<()> {
    let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) } == 0 {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

/// Whether git ignores `target/` in `worktree`.
fn ignored(worktree: &Path) -> bool {
    crate::worktree::git(worktree, &["check-ignore", "-q", "target/"]).is_ok_and(|(ok, _)| ok)
}

fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::process::Command;

    /// A checkout with a `target/` as Cargo leaves it, in a folder for worktrees.
    fn checkout(name: &str) -> (Scratch, PathBuf) {
        let scratch = Scratch::dir(&format!("ottospace-warm-{name}-{}", std::process::id()));
        let repo = scratch.join("app");
        fs::create_dir_all(repo.join("target/debug")).unwrap();
        fs::write(repo.join("Cargo.toml"), "").unwrap();
        fs::write(repo.join("target/debug/.cargo-lock"), "").unwrap();
        fs::write(repo.join("target/debug/lib.rlib"), "main's").unwrap();
        (scratch, repo)
    }

    /// A worktree's checkout, made now.
    fn worktree(at: PathBuf, ignore: &str) -> PathBuf {
        fs::create_dir_all(&at).unwrap();
        assert!(Command::new("git").arg("-C").arg(&at).args(["init", "-q"]).status().unwrap().success());
        fs::write(at.join("Cargo.toml"), "").unwrap();
        fs::write(at.join(".gitignore"), ignore).unwrap();
        at
    }

    fn staged(root: &Path) -> usize {
        let names = fs::read_dir(root).unwrap().flatten().map(|entry| entry.file_name());
        names.filter(|name| name.to_string_lossy().starts_with(".warm-target")).count()
    }

    #[test]
    fn a_clone_is_a_target_of_its_own() {
        let (scratch, repo) = checkout("own");
        let mtime = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        let warm = Warm::stage(&repo, &scratch).unwrap();
        // Not held while git runs: a hook's Cargo in the checkout does not wait.
        assert!(Held::take(&repo.join("target")).is_some());
        let made = worktree(scratch.join("wt"), "/target/\n");
        warm.place(&made);
        let (theirs, ours) = (repo.join("target/debug/lib.rlib"), made.join("target/debug/lib.rlib"));
        assert_eq!(mtime(&theirs), mtime(&ours), "Cargo compares times");
        fs::write(&ours, "the branch's").unwrap();
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "main's");
        // One there already is left as it is.
        let warm = Warm::stage(&repo, &scratch).unwrap();
        fs::write(made.join("Cargo.toml"), "").unwrap();
        warm.place(&made);
        assert_eq!(fs::read_to_string(&ours).unwrap(), "the branch's");
        assert_eq!(staged(&scratch), 0, "a clone was left behind");
    }

    #[test]
    fn a_running_build_leaves_the_worktree_cold() {
        let (scratch, repo) = checkout("busy");
        fs::create_dir_all(repo.join("target/llvm-cov-target/wasm32/release")).unwrap();
        for lock in ["target/debug/.cargo-lock", "target/llvm-cov-target/wasm32/release/.cargo-build-lock"] {
            let build = fs::File::create(repo.join(lock)).unwrap();
            build.lock_shared().unwrap();
            assert!(Warm::stage(&repo, &scratch).is_none(), "{lock}");
            build.unlock().unwrap();
        }
        assert!(Warm::stage(&repo, &scratch).is_some(), "released");
    }

    #[test]
    fn a_worktree_cargo_or_git_would_misread_stays_cold() {
        let (scratch, repo) = checkout("cold");
        let warm = Warm::stage(&repo, &scratch).unwrap();
        let listed = worktree(scratch.join("listed"), "");
        warm.place(&listed);
        assert!(!listed.join("target").exists(), "git would list it");
        let warm = Warm::stage(&repo, &scratch).unwrap();
        let dated = worktree(scratch.join("dated"), "/target/\n");
        let manifest = fs::File::options().write(true).open(dated.join("Cargo.toml")).unwrap();
        manifest.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        warm.place(&dated);
        assert!(!dated.join("target").exists(), "its sources are older than the clone");
        assert_eq!(staged(&scratch), 0, "a clone was left behind");
    }
}
