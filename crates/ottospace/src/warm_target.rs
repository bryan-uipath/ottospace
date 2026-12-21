//! A new worktree's Cargo `target/`, cloned from its repository's checkout (`warm_target` flag):
//! an APFS copy-on-write clone, so dependencies are neither built nor stored twice, and each
//! worktree still has a `target/` (and Cargo lock) of its own. See `docs/ai/warm-target.md`.

use std::ffi::{CString, OsStr};
use std::os::unix::{ffi::OsStrExt, io::AsRawFd};
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Cargo's locks in a profile's folder: `target/debug/.cargo-lock`.
const LOCKS: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];

/// `<sys/clonefile.h>`; libc has none.
const CLONE_NOFOLLOW: u32 = 1;

/// A checkout's `target/`, no build running in it while this is held.
pub struct Warm {
    target: PathBuf,
    locks: Vec<fs::File>,
}

impl Drop for Warm {
    /// Unlocked, not only closed: a child forked meanwhile has the open files too, until it execs.
    fn drop(&mut self) {
        for lock in &self.locks {
            unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

impl Warm {
    /// The `target/` of the checkout at `repo`, its locks taken; none if it has none Cargo made, or
    /// a build runs there. Take it before the worktree's checkout: the sources are then newer than
    /// what it holds, so Cargo builds the workspace's own crates again.
    pub fn hold(repo: &Path) -> Option<Self> {
        let target = repo.join("target");
        if !is_dir(&target) || !target.join(".rustc_info.json").is_file() {
            return None;
        }
        let mut warm = Self { target, locks: Vec::new() };
        // `target/<profile>`, and `target/<triple>/<profile>`.
        let profiles = folders(&warm.target).into_iter().flat_map(|at| [vec![at.clone()], folders(&at)].concat());
        for lock in profiles.flat_map(|profile| LOCKS.map(|name| profile.join(name))) {
            match fs::File::open(&lock) {
                Ok(file) if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 => {
                    warm.locks.push(file);
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                _ => return None,
            }
        }
        (!warm.locks.is_empty()).then_some(warm)
    }

    /// Clones it into the new `worktree`. Best effort: a worktree with no `Cargo.toml`, with a
    /// `target` already, or where git would list it, stays cold; so does one on another volume.
    pub fn clone_into(&self, worktree: &Path) {
        let to = worktree.join("target");
        if !worktree.join("Cargo.toml").is_file() || fs::symlink_metadata(&to).is_ok() || !ignored(worktree) {
            return;
        }
        let c = |path: &Path| CString::new(path.as_os_str().as_bytes());
        let (Ok(from), Ok(into)) = (c(&self.target), c(&to)) else { return };
        if unsafe { libc::clonefile(from.as_ptr(), into.as_ptr(), CLONE_NOFOLLOW) } != 0
            && io::Error::last_os_error().kind() != io::ErrorKind::AlreadyExists
        {
            // Part of a clone: a build must not trust it.
            let _ = fs::remove_dir_all(&to);
        }
    }
}

/// Whether git ignores `target/` in `worktree`.
fn ignored(worktree: &Path) -> bool {
    crate::worktree::git(worktree, &["check-ignore", "-q", "target/"].map(OsStr::new)).is_ok_and(|(ok, _)| ok)
}

fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// The folders in `at`, links not followed.
fn folders(at: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(at).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).filter(|path| is_dir(path)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::process::Command;

    /// A checkout with a `target/` as Cargo leaves it, and a worktree's folder that ignores its own.
    fn checkouts(name: &str) -> (Scratch, PathBuf, PathBuf) {
        let scratch = Scratch::dir(&format!("ottospace-warm-{name}-{}", std::process::id()));
        let (repo, worktree) = (scratch.join("app"), scratch.join("wt"));
        for dir in ["app/target/debug", "app/target/wasm32/release", "wt"] {
            fs::create_dir_all(scratch.join(dir)).unwrap();
        }
        fs::write(repo.join("target/.rustc_info.json"), "{}").unwrap();
        fs::write(repo.join("target/debug/.cargo-lock"), "").unwrap();
        fs::write(repo.join("target/debug/lib.rlib"), "main's").unwrap();
        assert!(Command::new("git").arg("-C").arg(&worktree).args(["init", "-q"]).status().unwrap().success());
        fs::write(worktree.join("Cargo.toml"), "").unwrap();
        fs::write(worktree.join(".gitignore"), "/target/\n").unwrap();
        (scratch, repo, worktree)
    }

    #[test]
    fn a_clone_is_a_target_of_its_own() {
        let (_scratch, repo, worktree) = checkouts("own");
        let mtime = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        Warm::hold(&repo).unwrap().clone_into(&worktree);
        let (theirs, ours) = (repo.join("target/debug/lib.rlib"), worktree.join("target/debug/lib.rlib"));
        assert_eq!(mtime(&theirs), mtime(&ours), "Cargo compares times");
        fs::write(&ours, "the branch's").unwrap();
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "main's");
        // One there already is left as it is.
        Warm::hold(&repo).unwrap().clone_into(&worktree);
        assert_eq!(fs::read_to_string(&ours).unwrap(), "the branch's");
    }

    #[test]
    fn a_running_build_leaves_the_worktree_cold() {
        let (_scratch, repo, _worktree) = checkouts("busy");
        // A build for another triple counts too.
        for lock in ["target/debug/.cargo-lock", "target/wasm32/release/.cargo-build-lock"] {
            let build = fs::File::create(repo.join(lock)).unwrap();
            assert_eq!(unsafe { libc::flock(build.as_raw_fd(), libc::LOCK_SH) }, 0);
            assert!(Warm::hold(&repo).is_none(), "{lock}");
            unsafe { libc::flock(build.as_raw_fd(), libc::LOCK_UN) };
        }
        assert!(Warm::hold(&repo).is_some(), "released");
    }

    #[test]
    fn only_a_cargo_target_git_ignores_is_cloned() {
        let (_scratch, repo, worktree) = checkouts("ignored");
        fs::write(worktree.join(".gitignore"), "").unwrap();
        Warm::hold(&repo).unwrap().clone_into(&worktree);
        assert!(!worktree.join("target").exists(), "git would list it");
        fs::remove_file(repo.join("target/.rustc_info.json")).unwrap();
        assert!(Warm::hold(&repo).is_none(), "another tool's target/");
    }
}
