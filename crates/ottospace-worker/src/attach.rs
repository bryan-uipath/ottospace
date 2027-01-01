//! A file a job's agent attaches as evidence, on its way to its main (`docs/ai/remote-workers/plan.md` §12): what
//! may go, and its parts. When each goes is `run`'s.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use ottospace_agents::attach::{Attach, Call};
use ottospace_core::evidence::{self, Kind, MAX_BYTES};
use ottospace_core::paths::inside;
use ottospace_link::msg::{self, JobId, ToMain};

use crate::convert::name as word;
use crate::paths;

/// How long a main may take over one part: past it the call fails, for the agent to go on.
pub(crate) const WITHIN_MS: u64 = 60_000;
/// The most files of a job waiting for the one before.
pub(crate) const MOST: usize = evidence::MAX_PER_TASK;

/// One file, open since it was checked: what is sent is what was.
pub(crate) struct Sending {
    pub(crate) call: Call,
    /// The connection it goes on: another starts nothing again.
    pub(crate) link: u64,
    pub(crate) n: u64,
    what: msg::Evidence,
    file: File,
    /// The part sent last, and when; none yet: it waits its turn.
    pub(crate) sent: Option<(u32, u64)>,
}

impl Sending {
    pub(crate) fn new(cwd: &str, attach: Attach, call: Call, (link, n): (u64, u64)) -> Result<Self, String> {
        let Attach { path, kind, summary, subject, role } = attach;
        if kind == Kind::Snippet {
            return Err("only tests, a screenshot, a demo or an html page goes from here".into());
        }
        let name = Path::new(&path).file_name().and_then(|name| name.to_str()).unwrap_or_default().to_string();
        if let Some(why) = evidence::refusal(kind, &name, &summary, subject.as_deref(), role) {
            return Err(why);
        }
        let (file, size) = open(cwd, &path)?;
        let there = named(cwd, path);
        let (kind, role) = (word(&kind), role.as_ref().map(word));
        let what = msg::Evidence { kind, name, summary, subject, role, size, there: Some(there) };
        Ok(Self { call, link, n, what, file, sent: None })
    }

    /// What it is, said before its first part.
    pub(crate) fn said(&self, job: &JobId) -> ToMain {
        ToMain::Evidence { job: job.clone(), n: self.n, what: self.what.clone() }
    }

    /// Part `part` of it, read now: each once, in order.
    pub(crate) fn part(&mut self, job: &JobId, part: u32) -> Result<ToMain, String> {
        let from = u64::from(part) * msg::PART as u64;
        let len = self.what.size.saturating_sub(from).min(msg::PART as u64);
        let mut bytes = vec![0; len as usize];
        let read = self.file.read_exact(&mut bytes);
        read.map_err(|_| format!("{} changed while it was sent", self.what.name))?;
        let (data, _) = ottospace_moves::take::part(&bytes, 0);
        Ok(ToMain::EvidencePart { job: job.clone(), n: self.n, part, data, last: self.last(part) })
    }

    pub(crate) fn last(&self, part: u32) -> bool {
        (u64::from(part) + 1) * msg::PART as u64 >= self.what.size
    }
}

/// `path` as its agent's reply may name it: one whole, or with `..`, as `cwd` is, its links resolved.
fn named(cwd: &str, path: String) -> msg::There {
    let up = |part| part == std::path::Component::ParentDir;
    let resolve = Path::new(&path).is_absolute() || Path::new(&path).components().any(up);
    let whole = resolve.then(|| paths::canonical(cwd, &path)).flatten();
    let slashed = |at: &str| at.replace(std::path::MAIN_SEPARATOR, "/");
    msg::There { path: slashed(whole.as_deref().unwrap_or(&path)), root: slashed(cwd), said: path }
}

/// The file at `path` in worktree `cwd`, and its size: a regular one of one name (a hard link may be another job's
/// file), in it by no link out of it, still there once it is open.
fn open(cwd: &str, path: &str) -> Result<(File, u64), String> {
    let within = || paths::canonical(cwd, path).filter(|at| inside(cwd, at));
    let outside = || format!("{path}: not a file in your worktree");
    let at = within().ok_or_else(outside)?;
    let opened = |at: &str| ottospace_moves::disk::open(Path::new(at), false).map_err(|_| outside());
    let file = opened(&at)?;
    let meta = file.metadata().map_err(|_| outside())?;
    let (id, names) = identity(&file).ok_or_else(outside)?;
    // A folder of its path made a link meanwhile: another file.
    if !meta.is_file() || within().as_ref() != Some(&at) || identity(&opened(&at)?).is_none_or(|(now, _)| now != id) {
        return Err(outside());
    }
    match meta.len() {
        _ if names > 1 => Err(format!("{path}: it has another name (a hard link): attach a copy")),
        0 => Err(format!("{path}: it is empty")),
        len if len > MAX_BYTES => Err(format!("{path}: larger than {} MB", MAX_BYTES >> 20)),
        len => Ok((file, len)),
    }
}

/// Which file it is, and how many names it has.
#[cfg(unix)]
fn identity(file: &File) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    file.metadata().ok().map(|meta| ((meta.dev(), meta.ino()), meta.nlink()))
}

#[cfg(windows)]
fn identity(file: &File) -> Option<((u64, u64), u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    // SAFETY: plain integers, all zeroes a value of it; the handle is `file`'s, open for the call.
    let info = unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        (GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0).then_some(info)?
    };
    let at = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    Some(((u64::from(info.dwVolumeSerialNumber), at), u64::from(info.nNumberOfLinks)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_from_its_own_worktree_alone() {
        let scratch = paths::Scratch(std::env::temp_dir().join(format!("ottospace-attach-{}", std::process::id())));
        let tree = scratch.0.join("tree");
        std::fs::create_dir_all(tree.join("out")).unwrap();
        let cwd = ottospace_moves::disk::real(&tree).unwrap();
        std::fs::write(tree.join("out/a.png"), b"shot").unwrap();
        std::fs::write(tree.join("empty.png"), b"").unwrap();
        std::fs::write(scratch.0.join("secret.png"), b"another's").unwrap();
        std::fs::hard_link(scratch.0.join("secret.png"), tree.join("hard.png")).unwrap();
        std::fs::File::create(tree.join("big.png")).unwrap().set_len(MAX_BYTES + 1).unwrap();
        // As an agent there gives it: Windows' temp folder may have a short name (`RUNNER~1`), refused by its text.
        let whole = Path::new(&cwd).join("out/a.png").to_str().unwrap().to_string();
        assert_eq!(open(&cwd, "out/a.png").map(|(_, len)| len), Ok(4));
        assert!(open(&cwd, &whole).is_ok(), "its whole path too");
        let there = named(&cwd, whole.clone());
        assert_eq!((there.path, there.said), (format!("{}/out/a.png", there.root), whole));
        let refuses = |path: &str, why: &str| {
            let said = open(&cwd, path).map(|(_, len)| len).unwrap_err();
            assert!(said.contains(why), "{path}: {said}");
        };
        for (path, why) in [
            ("../secret.png", "worktree"),
            ("out", "worktree"),
            ("gone.png", "worktree"),
            ("hard.png", "hard link"),
            ("empty.png", "empty"),
            ("big.png", "50 MB"),
        ] {
            refuses(path, why);
        }
        #[cfg(windows)]
        refuses("../tree/out/a.png", "worktree");
        #[cfg(unix)]
        {
            // Windows refuses any `..` by its text (`paths::local`): no such file is sent.
            let up = named(&cwd, "../tree/out/a.png".into());
            assert_eq!((up.path, up.said), (format!("{}/out/a.png", up.root), "../tree/out/a.png".into()));
            std::os::unix::fs::symlink(scratch.0.join("secret.png"), tree.join("soft.png")).unwrap();
            std::os::unix::fs::symlink(&scratch.0, tree.join("up")).unwrap();
            refuses("soft.png", "worktree");
            refuses("up/secret.png", "worktree");
        }
    }
}
