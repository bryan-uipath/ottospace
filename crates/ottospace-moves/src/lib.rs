//! A task's work between machines (`docs/ai/remote-workers/plan.md` §11): taken from a checkout as one
//! commit and a pack (`take`), landed in a repository as a branch and worktree of its own (`land`). The
//! same code on both sides of the link; what is asked and when is theirs.

use std::path::PathBuf;

pub mod disk;
pub mod git;
pub mod land;
pub mod take;

/// A folder of ours alone under the temp dir, removed when dropped.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(what: &str) -> Result<Self, String> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let since = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_nanos());
        let dir = std::env::temp_dir().join(format!("ottospace-{what}-{}-{since}-{seq}", std::process::id()));
        #[cfg_attr(windows, expect(unused_mut, reason = "no mode on Windows"))]
        let mut new = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
        // Fails on one there already: never another's.
        new.create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
