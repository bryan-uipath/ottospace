//! What the code view's checkout has not committed (`Model::rail_local_asked`), read off the main thread
//! every few seconds: an agent at work changes it all the time.

use std::io::Read as _;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::model::side_rail::Act;
use ottospace_core::review::{File, MAX_FILES, Status, parse_change};
use ottospace_core::{Action, Origin};

use crate::{Workspace, child};

const TIME: Duration = Duration::from_secs(10);
const MOST: u64 = 4 << 20;
/// How often it is read while the code view is open, and for its button's count alone.
const OPEN: Duration = Duration::from_secs(3);
const SHUT: Duration = Duration::from_secs(10);
/// A new file's lines are counted up to this size, and all of them together up to `COUNTED_ALL`.
const COUNTED: u64 = 1 << 20;
const COUNTED_ALL: u64 = 16 << 20;

/// The commit checked out, and the files changed since; none: git could not say. `true`: more than are kept.
type Found = (Option<String>, Option<Vec<File>>, bool);

#[derive(Default)]
pub(super) struct Reader {
    /// The checkout last read, the code view open or not.
    of: Option<(String, bool)>,
    read: Option<Receiver<Found>>,
    asked: Option<Instant>,
    took: Duration,
}

/// The files of the checkout at `root` that differ from its commit, staged or not, and the new ones: only
/// where Repos lists it. By no filter the repository names (`child::git_unfiltered`): nobody opened them.
fn read(root: &str, roots: &[String]) -> Found {
    let Some(top) = crate::explorer_pane::listed_top(root, roots) else { return (None, None, false) };
    // Before the files: one committed meanwhile is seen at the next read.
    let head = child::git_head(&top);
    let Some((files, cut)) = changed(&top, head.is_some()) else { return (head, None, false) };
    (head, Some(files), cut)
}

/// `committed`: there is a commit to compare with; none yet: from nothing.
fn changed(top: &Path, committed: bool) -> Option<(Vec<File>, bool)> {
    let mut diff = child::git_unfiltered(top)?;
    // The index is never written: an agent's `git add` may be at it.
    diff.env("GIT_NO_LAZY_FETCH", "1").args(["-c", "diff.autoRefreshIndex=false"]);
    diff.args(["diff", "--no-color", "--no-ext-diff", "--no-textconv"]);
    diff.args(["--ignore-submodules=dirty", "-M", "--raw", "--no-abbrev", "--numstat", "-z"]);
    diff.args([if committed { "HEAD" } else { ottospace_core::review::EMPTY_TREE }, "--"]);
    let mut new = child::git_read(top);
    new.args(["ls-files", "--others", "--exclude-standard", "-z"]);
    let diff = child::run(diff, TIME, MOST).ok().filter(|said| said.ok && (said.out.len() as u64) < MOST)?;
    let (mut files, mut cut) = parse_change(&diff.out);
    // The new ones too many, or not read: what git has is listed all the same, cut.
    let new = child::run(new, TIME, MOST).ok().filter(|said| said.ok || said.out.len() as u64 >= MOST);
    cut |= new.as_ref().is_none_or(|said| said.out.len() as u64 >= MOST);
    let new = new.map(|said| said.out).unwrap_or_default();
    // The last may be cut short.
    let new = new.rsplit_once('\0').map_or("", |(whole, _)| whole);
    // Git has no id of a file as saved: its times and size.
    let stamp = |path: &str| {
        let meta = std::fs::symlink_metadata(top.join(path)).ok()?;
        Some((meta.ctime(), meta.ctime_nsec(), crate::repos::stamp(meta)?))
    };
    files.retain_mut(|file| {
        let raw: Vec<&str> = file.seen.split(' ').collect();
        let [mode, now, id, ..] = raw[..] else { return false };
        // Saved again as it was: git lists it, no line of it changed.
        let lines = file.added + file.removed > 0 || file.binary;
        let same = file.status == Status::Modified && mode == now && !lines;
        // Not its id in the index: `git add` changes no file.
        let id = if file.status == Status::Added { "" } else { id };
        let there = stamp(&file.path);
        file.kept = file.status == Status::Removed && there.is_some();
        file.seen = format!("{id} {} {there:?}", file.from.as_deref().unwrap_or_default());
        !same
    });
    let mut left = COUNTED_ALL;
    for path in new.split_terminator('\0') {
        // Taken out of the index alone: git has it as removed.
        if files.iter().any(|file| file.path == path) {
            continue;
        }
        if files.len() >= MAX_FILES {
            cut = true;
            break;
        }
        let seen = format!("  {:?}", stamp(path));
        let (added, binary) = lines(&top.join(path), &mut left);
        let (path, from) = (path.to_string(), None);
        files.push(File {
            path,
            from,
            status: Status::Added,
            added,
            removed: 0,
            commits: 0,
            seen,
            binary,
            kept: false,
        });
    }
    Some((files, cut))
}

/// A new file's lines, as git counts them, and whether it is no text; not counted: none.
fn lines(path: &Path, left: &mut u64) -> (u32, bool) {
    let mut open = std::fs::OpenOptions::new();
    // Never through a link, never waiting on a pipe.
    let Ok(file) = open.read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path) else {
        return (0, false);
    };
    let size = file.metadata().ok().filter(|meta| meta.is_file()).map(|meta| meta.len());
    let Some(size) = size.filter(|size| *size <= COUNTED && *size <= *left) else { return (0, false) };
    *left -= size;
    let mut text = Vec::new();
    if file.take(COUNTED).read_to_end(&mut text).is_err() {
        return (0, false);
    }
    // As git tells one: a zero byte near its start.
    if text.iter().take(8000).any(|byte| *byte == 0) {
        return (0, true);
    }
    let ends = text.iter().filter(|byte| **byte == b'\n').count();
    ((ends + usize::from(text.last().is_some_and(|byte| *byte != b'\n'))) as u32, false)
}

impl Workspace {
    /// Each tick: what is not committed read when it is due, and what was read since, to the core.
    pub(super) fn rail_local_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let open = self.model.code_open();
        let of = self.model.rail_local_asked().map(|root| (root.to_string(), open));
        let reader = &mut self.side_rail.local;
        if reader.of != of {
            // Another checkout's read on its way is not heard.
            if reader.of.as_ref().map(|(root, _)| root) != of.as_ref().map(|(root, _)| root) {
                reader.read = None;
            }
            (reader.of, reader.asked) = (of.clone(), None);
        }
        let Some((root, open)) = of else { return };
        if let Some(Ok((head, files, cut))) = reader.read.as_ref().map(Receiver::try_recv) {
            reader.took = reader.asked.map_or(Duration::ZERO, |asked| asked.elapsed());
            reader.read = None;
            let act = Act::Local { root: root.clone(), head, files, cut };
            self.dispatch(Action::SideRail(act), Origin::System, window, cx);
            cx.notify();
        }
        let reader = &mut self.side_rail.local;
        // A big checkout's git is not cheap: at most a fifth of the time.
        let every = if open { OPEN } else { SHUT }.max(reader.took * 5);
        if reader.read.is_none() && reader.asked.is_none_or(|asked| asked.elapsed() >= every) {
            let (send, read_there) = channel();
            let roots = self.model.checkout_roots();
            (reader.read, reader.asked) = (Some(read_there), Some(Instant::now()));
            std::thread::spawn(move || {
                let _ = send.send(read(&root, &roots));
                ottospace_mac::wake::post();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_not_committed_is_staged_not_staged_and_new_together() {
        let dir = std::env::temp_dir().join(format!("ottospace-local-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let _gone = Gone(dir.clone());
        let top = dir.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.arg("-C").arg(&top).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.output().expect("git runs").status.success(), "{args:?}");
        };
        let write = |path: &str, text: &str| std::fs::write(top.join(path), text).expect("a file");
        git(&["init", "-q", "-b", "main"]);
        for path in ["both.rs", "gone.rs", "kept.rs", "out.rs"] {
            write(path, "one\n");
        }
        write(".gitignore", "*.log\n");
        git(&["add", "."]);
        git(&["commit", "-qm", "one"]);
        write("both.rs", "one\ntwo\n");
        git(&["add", "both.rs"]);
        write("both.rs", "one\ntwo\nthree\n");
        std::fs::remove_file(top.join("gone.rs")).expect("removed");
        git(&["rm", "-q", "--cached", "out.rs"]);
        write("new.rs", "a\nb");
        write("new.log", "ignored\n");
        std::fs::write(top.join("new.bin"), [1, 0, 2]).expect("a file");
        std::os::unix::fs::symlink("/etc/hosts", top.join("link")).expect("a link");

        let root = top.to_string_lossy().into_owned();
        assert_eq!(read(&root, &[]), (None, None, false), "Repos does not list it");
        let (head, files, cut) = read(&root, std::slice::from_ref(&root));
        assert!(head.is_some() && !cut);
        let mut files = files.expect("read");
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let says: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.status, f.added, f.removed, f.binary)).collect();
        let all = [
            ("both.rs", Status::Modified, 2, 0, false),
            ("gone.rs", Status::Removed, 0, 1, false),
            ("link", Status::Added, 0, 0, false),
            ("new.bin", Status::Added, 0, 0, true),
            ("new.rs", Status::Added, 2, 0, false),
            ("out.rs", Status::Removed, 0, 1, false),
        ];
        assert_eq!(says, all);
        let kept: Vec<_> = files.iter().filter(|f| f.kept).map(|f| f.path.as_str()).collect();
        assert_eq!(kept, ["out.rs"], "taken out of the index alone");

        // A save that changes nothing: not listed, and the index is not written for it.
        let index = || std::fs::metadata(top.join(".git/index")).expect("there").modified().expect("a time");
        let seen = || {
            let mut seen: Vec<_> = read(&root, std::slice::from_ref(&root)).1.expect("read");
            seen.sort_by(|a, b| a.path.cmp(&b.path));
            seen.into_iter().map(|file| (file.path, file.seen)).collect::<Vec<_>>()
        };
        std::thread::sleep(Duration::from_millis(20));
        write("kept.rs", "one\n");
        let was = (index(), seen());
        assert_eq!((was.1.len(), index()), (6, was.0));
        // Staged: as it was. Saved with its time set back: another.
        git(&["add", "both.rs", "new.rs"]);
        assert_eq!(seen(), was.1);
        let old = std::fs::metadata(top.join("both.rs")).expect("there").modified().expect("a time");
        write("both.rs", "one\ntwo\nTHREE\n");
        let file = std::fs::File::options().write(true).open(top.join("both.rs")).expect("open");
        file.set_modified(old).expect("set");
        assert_ne!(seen()[0], was.1[0]);
    }

    #[test]
    fn with_nothing_committed_yet_every_file_is_listed() {
        let dir = std::env::temp_dir().join(format!("ottospace-unborn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let _gone = Gone(dir.clone());
        let top = dir.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git").arg("-C").arg(&top).args(args).output();
            assert!(done.expect("git runs").status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(top.join("a.rs"), "one\n").expect("a file");
        git(&["add", "a.rs"]);
        std::fs::write(top.join("b.rs"), "one\n").expect("a file");
        let root = top.to_string_lossy().into_owned();
        let (head, files, _) = read(&root, std::slice::from_ref(&root));
        let paths: Vec<_> = files.expect("read").into_iter().map(|file| (file.path, file.added)).collect();
        assert_eq!((head, paths), (None, vec![("a.rs".into(), 1), ("b.rs".into(), 1)]));
    }
}
