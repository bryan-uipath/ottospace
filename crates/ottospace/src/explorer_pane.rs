//! Shell half of the file explorer (`ottospace_core::explorer`, `model::explorer`): lists one
//! folder at a time on a thread of its own, never through a link nor outside the root, reads
//! which files git ignores (`city::checkout_files`, the one reader) and git's marks (`git status`,
//! hardened, only in a checkout Repos lists), and draws the rows. Never a name in the state
//! outside a test run.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{
    AnyElement, Context, ElementId, MouseButton, MouseDownEvent, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};
use ottospace_core::explorer::{Change, Entry, Listing, MAX_ENTRIES, Mark, TAKEN, listable, split, within};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::Workspace;
use crate::look::rgb;

/// How long `git status` may take, and how much of what it says is read.
const STATUS_TIME: Duration = Duration::from_secs(5);
const STATUS_BYTES: u64 = 4 << 20;
/// One row, in points.
const ROW: f32 = 22.;

enum Job {
    List { pane: PaneId, root: String, dir: String, roots: Vec<String>, notes: Option<PathBuf> },
    Marks { pane: PaneId, root: String, roots: Vec<String> },
    Change { pane: PaneId, root: String, change: Change, roots: Vec<String>, notes: Option<PathBuf> },
}

enum Read {
    Listed { pane: PaneId, dir: String, entries: Option<Vec<Entry>>, cut: bool },
    Marks { pane: PaneId, marks: Vec<(String, Mark)>, lines: Vec<(String, u32, u32)> },
    Changed { pane: PaneId, dir: String, made: Option<String>, gone: Option<String>, open: bool, why: Option<String> },
}

/// What git ignores in a checkout, as it says it (`dir/` for a whole folder). `None`: not read
/// (not a listed checkout, or git said too much).
type Ignored = Option<HashSet<String>>;

/// Reads each folder asked, in turn, on a thread of its own.
pub struct Reader {
    jobs: Sender<Job>,
    reads: Receiver<Read>,
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, inbox) = channel::<Job>();
        let (done, reads) = channel();
        let copied = done.clone();
        std::thread::spawn(move || {
            // Each root's ignored list: read before its first listing, read again with its marks.
            let mut ignored: HashMap<String, Ignored> = HashMap::new();
            for job in inbox {
                let read = match job {
                    Job::Marks { pane, root, roots } => {
                        ignored.insert(root.clone(), git_ignored(&root, &roots));
                        let (marks, lines) = marks(&root, &roots);
                        Read::Marks { pane, marks, lines }
                    }
                    // A copy may be long: on its own, so nothing else waits for it.
                    Job::Change { pane, root, change: change @ Change::Bring { .. }, roots, notes } => {
                        let copied = copied.clone();
                        std::thread::spawn(move || {
                            if copied.send(changed(pane, &root, &change, &roots, notes.as_deref())).is_ok() {
                                ottospace_mac::wake::post();
                            }
                        });
                        continue;
                    }
                    Job::Change { pane, root, change, roots, notes } => {
                        changed(pane, &root, &change, &roots, notes.as_deref())
                    }
                    Job::List { pane, root, dir, roots, notes } => {
                        let kept = ignored.entry(root.clone()).or_insert_with(|| git_ignored(&root, &roots));
                        // Only a checkout Repos lists, or the notes: a restored pane or a stale ask reads nothing else.
                        let top = listed_top(&root, &roots).or_else(|| notes_top(&root, notes.as_deref()));
                        let listed = top.and_then(|top| list(&top, &dir, kept.as_ref()));
                        let cut = listed.as_ref().is_some_and(|(_, cut)| *cut);
                        Read::Listed { pane, dir, entries: listed.map(|(entries, _)| entries), cut }
                    }
                };
                if done.send(read).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { jobs, reads }
    }
}

/// `root` resolved, if it is a checkout Repos lists (`status_bar::reads_changes`).
pub(crate) fn listed_top(root: &str, roots: &[String]) -> Option<PathBuf> {
    let top = Path::new(root).canonicalize().ok()?;
    ottospace_core::status_bar::reads_changes(top.to_str()?, roots).then_some(top)
}

/// `root` resolved, if it is the notes folder or one in it: not where a link leads out of them.
fn notes_top(root: &str, notes: Option<&Path>) -> Option<PathBuf> {
    let top = Path::new(root).canonicalize().ok()?;
    top.starts_with(notes?.canonicalize().ok()?).then_some(top)
}

/// A folder opened by descriptor, never by its path again: each part from the root opened with
/// `O_NOFOLLOW | O_DIRECTORY` under the one before, so a link swapped in at any moment is refused,
/// never followed, and nothing outside the root is reached.
struct Folder(std::os::fd::OwnedFd);

impl Folder {
    fn open(top: &Path, dir: &str) -> Option<Folder> {
        use std::os::fd::{FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let top = std::ffi::CString::new(top.as_os_str().as_bytes()).ok()?;
        // SAFETY: a NUL-ended path; the descriptor is owned from here.
        let fd = unsafe { libc::open(top.as_ptr(), flags) };
        let mut at = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
        if !Path::new(dir).components().all(|c| matches!(c, Component::Normal(_))) {
            return None;
        }
        for part in dir.split('/').filter(|part| !part.is_empty()) {
            if !listable(part) {
                return None;
            }
            let name = std::ffi::CString::new(part).ok()?;
            // SAFETY: `at` is an open folder; `name` one plain part, NUL-ended.
            let fd = unsafe { libc::openat(std::os::fd::AsRawFd::as_raw_fd(&at), name.as_ptr(), flags) };
            at = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
        }
        Some(Folder(at))
    }

    /// The file number of `name` in it, a link's own.
    fn number(&self, name: &str) -> Option<u64> {
        let name = std::ffi::CString::new(name).ok()?;
        // SAFETY: an open folder, a NUL-ended name, a zeroed struct for the answer.
        unsafe {
            let mut stat: libc::stat = std::mem::zeroed();
            let fd = std::os::fd::AsRawFd::as_raw_fd(&self.0);
            (libc::fstatat(fd, name.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) == 0).then_some(stat.st_ino)
        }
    }

    /// Its path by volume and file number (`/.vol/16777230/1234`), which stays this folder whatever its name leads to.
    fn by_number(&self) -> Option<PathBuf> {
        use std::os::unix::fs::MetadataExt;
        let own = std::fs::File::from(self.0.try_clone().ok()?).metadata().ok()?;
        let path = PathBuf::from(format!("/.vol/{}/{}", own.dev(), own.ino()));
        path.metadata().is_ok_and(|at| (at.dev(), at.ino()) == (own.dev(), own.ino())).then_some(path)
    }

    /// Its names and their own types (a link is not followed): at most `most`, `true` if more.
    fn entries(self, most: usize) -> Option<(Vec<(String, bool, bool)>, bool)> {
        use std::os::fd::IntoRawFd;
        let fd = self.0.into_raw_fd();
        // SAFETY: `fd` is an open folder, handed to the stream, which closes it.
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            // SAFETY: not taken by the stream: closed here.
            unsafe { libc::close(fd) };
            return None;
        }
        let (mut names, mut cut) = (Vec::new(), false);
        loop {
            // SAFETY: `stream` is open until `closedir` below.
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                break;
            }
            // SAFETY: `readdir` gave a valid entry; its name is NUL-ended.
            let name = unsafe { std::ffi::CStr::from_ptr((*entry).d_name.as_ptr()) };
            let Ok(name) = name.to_str() else { continue };
            if !listable(name) {
                continue;
            }
            if names.len() == most {
                cut = true;
                break;
            }
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            let c = std::ffi::CString::new(name).ok()?;
            // SAFETY: the stream's own folder; the name inside it; the link itself, not followed.
            let ok = unsafe { libc::fstatat(libc::dirfd(stream), c.as_ptr(), &mut stat, libc::AT_SYMLINK_NOFOLLOW) };
            if ok != 0 {
                continue;
            }
            let kind = stat.st_mode & libc::S_IFMT;
            names.push((name.to_string(), kind == libc::S_IFDIR, kind == libc::S_IFLNK));
        }
        // SAFETY: opened above, closed once.
        unsafe { libc::closedir(stream) };
        Some((names, cut))
    }
}

const NOT_THERE: &str = "Its folder is not there";

/// What came of `change` in the explorer of `root`.
fn changed(pane: PaneId, root: &str, change: &Change, roots: &[String], notes: Option<&Path>) -> Read {
    let top = listed_top(root, roots).or_else(|| notes_top(root, notes));
    let done = top.ok_or_else(|| NOT_THERE.to_string()).and_then(|top| change_files(&top, change));
    let gone = match change {
        Change::Rename { path, .. } | Change::Trash { path } if done.is_ok() => Some(path.clone()),
        _ => None,
    };
    let open = matches!(change, Change::Make { folder: false, .. }) && done.is_ok();
    let (made, why) = match done {
        Ok(made) => (made, None),
        Err(why) => (None, Some(why)),
    };
    Read::Changed { pane, dir: change.dir().to_string(), made, gone, open, why }
}

/// Does `change` under the resolved folder `top`; what is there now, by its path from it. Nothing is ever
/// written over, and the folder it is in is opened as a listing's: through no link.
fn change_files(top: &Path, change: &Change) -> Result<Option<String>, String> {
    use std::os::fd::AsRawFd;
    let folder = |dir: &str| Folder::open(top, dir).ok_or_else(|| NOT_THERE.to_string());
    let c = |name: &str| std::ffi::CString::new(name).map_err(|_| NOT_THERE.to_string());
    let said = |ok: bool| match ok {
        true => Ok(()),
        false => Err(match std::io::Error::last_os_error() {
            why if why.kind() == std::io::ErrorKind::AlreadyExists => TAKEN.to_string(),
            why => format!("It could not be done: {why}"),
        }),
    };
    match change {
        Change::Make { dir, name, folder: true } => {
            let at = folder(dir)?;
            // SAFETY: an open folder; one name, NUL-ended.
            said(unsafe { libc::mkdirat(at.0.as_raw_fd(), c(name)?.as_ptr(), 0o755) } == 0)?;
            Ok(Some(within(dir, name)))
        }
        Change::Make { dir, name, folder: false } => {
            let at = folder(dir)?;
            let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
            // SAFETY: as above; the descriptor is closed at once.
            let fd = unsafe { libc::openat(at.0.as_raw_fd(), c(name)?.as_ptr(), flags, 0o644) };
            said(fd >= 0)?;
            unsafe { libc::close(fd) };
            Ok(Some(within(dir, name)))
        }
        Change::Rename { path, name } => {
            let (dir, was) = split(path);
            let at = folder(dir)?;
            let (fd, from, to) = (at.0.as_raw_fd(), c(was)?, c(name)?);
            // SAFETY: as above, two names in the one folder.
            let rename = |flags| unsafe { libc::renameatx_np(fd, from.as_ptr(), fd, to.as_ptr(), flags) } == 0;
            // `readme` to `README` is one file to most disks: taken by itself. On one that tells them apart it is another.
            let itself = || {
                was.to_lowercase() == name.to_lowercase() && at.number(was).is_some_and(|n| at.number(name) == Some(n))
            };
            said(rename(libc::RENAME_EXCL) || (itself() && rename(0)))?;
            Ok(Some(within(dir, name)))
        }
        Change::Trash { path } => {
            folder(split(path).0)?;
            crate::projects::trash(&top.join(path)).map_err(|_| "Couldn't move it to the Trash".to_string())?;
            Ok(None)
        }
        Change::Bring { dir, from } => {
            let at = folder(dir)?;
            // By its number: a link put in its place meanwhile leads nowhere else. A share without those: by its path.
            let into = at.by_number().unwrap_or_else(|| top.join(dir));
            let mut first = None;
            for from in from.iter().map(Path::new) {
                let name = from.file_name().and_then(|name| name.to_str()).filter(|name| listable(name));
                let name = name.ok_or("One of them has a name that cannot be used here")?;
                if from.canonicalize().is_ok_and(|from| top.join(dir).starts_with(from)) {
                    return Err("A folder cannot go into itself".into());
                }
                let name = free_name(name, |name| into.join(name).symlink_metadata().is_ok());
                use std::os::unix::ffi::OsStrExt;
                let path = |path: &Path| {
                    std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| NOT_THERE.to_string())
                };
                let flags = libc::COPYFILE_METADATA
                    | libc::COPYFILE_DATA
                    | libc::COPYFILE_RECURSIVE
                    | libc::COPYFILE_EXCL
                    | libc::COPYFILE_NOFOLLOW_SRC;
                // SAFETY: two NUL-ended paths, no state.
                let done = unsafe {
                    libc::copyfile(path(from)?.as_ptr(), path(&into.join(&name))?.as_ptr(), std::ptr::null_mut(), flags)
                };
                said(done == 0)?;
                first.get_or_insert(within(dir, &name));
            }
            Ok(first)
        }
    }
}

/// `name`, or as Finder numbers one `taken`: `shot 2.png`.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, kind) = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).unwrap_or((name, ""));
    let numbered = (2..).map(|n: u32| match kind {
        "" => format!("{stem} {n}"),
        kind => format!("{stem} {n}.{kind}"),
    });
    std::iter::once(name.to_string()).chain(numbered).find(|name| !taken(name)).unwrap_or_default()
}

/// Folder `dir` of the resolved checkout `top`, at most `MAX_ENTRIES` names (`true`: there were
/// more). A link is listed as one, never followed; a name git ignores (or under a folder it
/// ignores) says so.
fn list(top: &Path, dir: &str, ignored: Option<&HashSet<String>>) -> Option<(Vec<Entry>, bool)> {
    let (names, cut) = Folder::open(top, dir)?.entries(MAX_ENTRIES)?;
    let under_ignored = ignored.is_some_and(|ignored| {
        let mut at = String::new();
        dir.split('/').filter(|p| !p.is_empty()).any(|part| {
            at.push_str(part);
            at.push('/');
            ignored.contains(&at)
        })
    });
    let entries = names
        .into_iter()
        .map(|(name, folder, link)| {
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let says = |path: &str| ignored.is_some_and(|ignored| ignored.contains(path));
            let ignored = under_ignored || says(&path) || (folder && says(&format!("{path}/")));
            Entry { name, dir: folder, link, ignored }
        })
        .collect();
    Some((entries, cut))
}

/// What git ignores in the checkout at `root` (`git ls-files --others --ignored --directory`,
/// hardened as the status bar's git), only where Repos lists it.
fn git_ignored(root: &str, roots: &[String]) -> Ignored {
    let top = listed_top(root, roots)?;
    let mut ask = crate::child::git_read(&top);
    ask.args(["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--directory"]);
    let said = crate::child::run(ask, STATUS_TIME, STATUS_BYTES).ok()?;
    if !said.ok || said.out.len() as u64 >= STATUS_BYTES {
        return None;
    }
    Some(said.out.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect())
}

/// A checkout's marks by file, and its changed files' lines added and removed.
type Marks = (Vec<(String, Mark)>, Vec<(String, u32, u32)>);

/// Git's marks of the checkout at `root` (`git status`) and its changed lines since the last
/// commit (`git diff --numstat HEAD`), hardened (`child::git_read`), only where its top folder is
/// one Repos lists (`status_bar::reads_changes`).
fn marks(root: &str, roots: &[String]) -> Marks {
    let Some(top) = Path::new(root).canonicalize().ok().and_then(|top| top.to_str().map(str::to_string)) else {
        return Marks::default();
    };
    if !ottospace_core::status_bar::reads_changes(&top, roots) {
        return Marks::default();
    }
    let mut status = crate::child::git_read(Path::new(&top));
    status.args(["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignore-submodules=dirty"]);
    let Ok(said) = crate::child::run(status, STATUS_TIME, STATUS_BYTES) else { return Marks::default() };
    // As the city's numstat: no program the repository names, no fetch; cut short or failed, no counts.
    let mut diff = crate::child::git_read(Path::new(&top));
    diff.args(["diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv"])
        .args(["--ignore-submodules=dirty", "HEAD", "--"])
        .env("GIT_NO_LAZY_FETCH", "1");
    let lines = match crate::child::run(diff, STATUS_TIME, STATUS_BYTES) {
        Ok(d) if d.ok && (d.out.len() as u64) < STATUS_BYTES => counts(&d.out),
        _ => Vec::new(),
    };
    (parse_status(&said.out), lines)
}

/// `git diff --numstat -z`: `added\tremoved\tpath` and a NUL, or for a rename `added\tremoved\t`,
/// NUL, the old path, NUL, the new one (its counts the new path's). A binary file's `-` has none.
fn counts(out: &str) -> Vec<(String, u32, u32)> {
    let narrow = |n: &str| n.parse::<u64>().ok().map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let mut parts = out.split('\0');
    let mut counts = Vec::new();
    while let Some(record) = parts.next() {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let path = if path.is_empty() { parts.nth(1).unwrap_or_default() } else { path };
        if let (Some(added), Some(removed), false) = (narrow(added), narrow(removed), path.is_empty()) {
            counts.push((path.to_string(), added, removed));
        }
    }
    counts
}

/// `git status --porcelain=v1 -z`: `XY path`, a rename's old path after it.
fn parse_status(out: &str) -> Vec<(String, Mark)> {
    let mut marks = Vec::new();
    let mut parts = out.split('\0');
    while let Some(record) = parts.next() {
        let (Some(code), Some(path)) = (record.get(..2), record.get(3..)) else { continue };
        let mark = match code {
            "??" => Mark::Untracked,
            "DD" | "AA" => Mark::Conflicted,
            code if code.contains('U') => Mark::Conflicted,
            code if code.starts_with('A') => Mark::Added,
            _ => Mark::Modified,
        };
        if code.starts_with('R') || code.starts_with('C') {
            parts.next();
        }
        if path.split('/').all(listable) {
            marks.push((path.trim_end_matches('/').to_string(), mark));
        }
    }
    marks
}

impl Workspace {
    /// `ListDir`: read folder `dir` of explorer `pane`.
    pub(crate) fn list_dir(&self, pane: PaneId, root: &str, dir: &str) {
        let roots = self.model.checkout_roots();
        let notes = crate::config::notes_dir().map(|(dir, _)| dir);
        let job = Job::List { pane, root: root.into(), dir: dir.into(), roots, notes };
        let _ = self.explorer_reader.jobs.send(job);
    }

    /// `ExplorerChange`: a file of explorer `pane` made, renamed, trashed or brought in.
    pub(crate) fn change_explorer(&self, pane: PaneId, root: &str, change: &Change) {
        let (roots, notes) = (self.model.checkout_roots(), crate::config::notes_dir().map(|(dir, _)| dir));
        let job = Job::Change { pane, root: root.into(), change: change.clone(), roots, notes };
        let _ = self.explorer_reader.jobs.send(job);
    }

    /// Files dropped from Finder on folder `dir` of explorer `pane`.
    fn explorer_dropped(
        &mut self,
        pane: PaneId,
        dir: &str,
        dropped: &gpui::ExternalPaths,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let from = crate::dropped_names(dropped.paths()).0;
        self.dispatch(Action::ExplorerDrop { pane, dir: dir.into(), from }, self.input, window, cx);
        cx.notify();
    }

    /// The row a file's name is typed in: a new one's, or `was` there.
    fn explorer_field(&self, folder: bool, depth: usize, cx: &mut Context<Self>) -> AnyElement {
        let typed = self.model.field_of("file").map(|field| field.text().to_string()).unwrap_or_default();
        div()
            .h(px(ROW))
            .w_full()
            .pl(px(crate::ui::indent(depth)))
            .pr_2()
            .flex()
            .items_center()
            .gap_1()
            .bg(rgb(theme::SELECTED))
            .text_color(rgb(theme::TEXT))
            .child(div().flex_none().w(px(12.)))
            .child(icon_svg(icon(&typed, folder, false, false)))
            .child(self.render_field_of("file", if folder { "Folder name" } else { "File name" }, cx))
            .into_any_element()
    }

    /// `ExplorerMarks`: git's list and marks of explorer `pane`'s checkout.
    pub(crate) fn read_explorer_marks(&self, pane: PaneId, root: &str) {
        let roots = self.model.checkout_roots();
        let _ = self.explorer_reader.jobs.send(Job::Marks { pane, root: root.into(), roots });
    }

    /// What the reader read since, to the core.
    pub(crate) fn take_explorer_reads(&mut self, window: &Window, cx: &mut Context<Self>) {
        let came: Vec<Read> = self.explorer_reader.reads.try_iter().collect();
        for read in came {
            let action = match read {
                Read::Listed { pane, dir, entries, cut } => Action::ExplorerListed { pane, dir, entries, cut },
                Read::Marks { pane, marks, lines } => Action::ExplorerMarks { pane, marks, lines },
                Read::Changed { pane, dir, made, gone, open, why } => {
                    Action::ExplorerChanged { pane, dir, made, gone, open, why }
                }
            };
            self.dispatch(action, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// A key while the focused explorer has the keyboard. True: it was the explorer's.
    pub(crate) fn explorer_key(&mut self, event: &gpui::KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if event.keystroke.modifiers.control {
            return false;
        }
        let Some(name) = crate::viewer::key_name(event) else { return false };
        // Not the explorer's: it goes on to its binding, and drops a count or find waiting.
        let takes = self.model.explorer_takes(&name);
        if !takes && self.model.explorer_pending().is_none() {
            return false;
        }
        self.dispatch(Action::ExplorerKey { key: name }, self.input, window, cx);
        cx.notify();
        takes
    }

    /// An explorer pane's body: its folder's rows, a header with the root and Hide ignored.
    pub(crate) fn explorer_body(&self, id: PaneId, root: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(explorer) = self.model.explorer(id) else { return div().into_any_element() };
        let rows = std::rc::Rc::new(explorer.rows());
        let selected = explorer.selected_at(&rows);
        // A new file's name is typed in a row of its own, at the top of its folder; another name in its file's.
        let naming = self.model.explorer_naming(id).cloned();
        let new = naming.as_ref().filter(|of| of.was.is_none()).map(|of| {
            let under = rows.iter().position(|row| row.path == of.dir && !of.dir.is_empty());
            (under.map_or(0, |at| at + 1), under.map_or(0, |at| rows[at].depth + 1), of.folder)
        });
        let renamed = naming.and_then(|of| Some((within(&of.dir, &of.was?), of.folder)));
        let shows_ignored = explorer.show_ignored;
        let said = match explorer.listings.get("") {
            // The name typed shows, whatever the folder says.
            _ if new.is_some() => None,
            Some(Listing::Reading) => Some("Reading…"),
            Some(Listing::Unread) | None => Some("This folder could not be read"),
            Some(Listing::Unlisted) => Some("Not a checkout Repos lists, nor in your notes folder"),
            Some(Listing::Read { entries, .. }) if entries.is_empty() => Some("Empty folder"),
            Some(Listing::Read { .. }) => None,
        };
        let cut = matches!(explorer.listings.get(""), Some(Listing::Read { cut: true, .. }));
        let handle: UniformListScrollHandle = self.explorer_scroll.borrow_mut().entry(id).or_default().clone();
        // The selected row, or the one a name is typed in, in view: once each time it changes.
        let typed = new.map(|(at, ..)| at).or_else(|| {
            let (path, _) = renamed.as_ref()?;
            rows.iter().position(|row| row.path == *path)
        });
        if let Some(at) = typed.or(selected)
            && self.explorer_shown.borrow_mut().insert(id, (at, typed.is_some())) != Some((at, typed.is_some()))
        {
            handle.scroll_to_item(at, gpui::ScrollStrategy::Top);
        }
        let name = root.trim_end_matches('/').rsplit('/').next().unwrap_or(root).to_string();
        let toggle = format!("explorer-ignored:{id}");
        let header = div()
            .flex_none()
            .h(px(ROW))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            // Not `cut_text`: measured here before there is room, it stays `…`.
            .child(div().flex_1().min_w_0().truncate().child(if cut {
                format!("{name} · first {MAX_ENTRIES}")
            } else {
                name
            }))
            .child(self.icon_word(
                format!("explorer-add:{id}"),
                ("icons/plus.svg", "New file or folder"),
                move |this, window, cx| {
                    // Its first item is lit, as another +'s.
                    this.open_row_menu(MenuOf::Explorer(id, String::new()), true, window, cx);
                },
                cx,
            ))
            // Git, which ignores, is read in a checkout alone.
            .children(self.model.repo_listed(root).then(|| {
                div()
                    .id(ElementId::Name(toggle.clone().into()))
                    .relative()
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                    .child(if shows_ignored { "Hide ignored" } else { "Show ignored" })
                    .child(self.controls.mark(toggle))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::ExplorerIgnored { pane: id }, this.input, window, cx);
                    }))
            }));
        let focused = self.model.focused == Some(id);
        let list = uniform_list(
            ElementId::Name(format!("explorer:{id}").into()),
            rows.len() + usize::from(new.is_some()),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|line| {
                        let at = match new {
                            Some((place, depth, folder)) if line == place => {
                                return this.explorer_field(folder, depth, cx);
                            }
                            Some((place, ..)) if line > place => line - 1,
                            _ => line,
                        };
                        let row = &rows[at];
                        if let Some((_, folder)) = renamed.as_ref().filter(|(path, _)| *path == row.path) {
                            return this.explorer_field(*folder, row.depth, cx);
                        }
                        // A file's drop is its folder's.
                        let into = if row.dir { row.path.clone() } else { split(&row.path).0.to_string() };
                        let on = selected == Some(at);
                        let path = row.path.clone();
                        let chevron = row.dir.then(|| {
                            let path = if row.open { CHEVRON_OPEN } else { CHEVRON_CLOSED };
                            gpui::svg().path(path).size(px(12.)).text_color(rgb(theme::MUTED))
                        });
                        let icon = icon(row.name(), row.dir, row.open, row.link);
                        let tint = row.mark.map(|mark| match mark {
                            Mark::Modified => theme::MODIFIED,
                            Mark::Added | Mark::Untracked => theme::ADDED,
                            Mark::Conflicted => theme::ERROR,
                        });
                        let mark = row.mark.zip(tint).map(|(mark, colour)| {
                            let letter = match mark {
                                Mark::Modified => "M",
                                Mark::Added => "A",
                                Mark::Untracked => "U",
                                Mark::Conflicted => "!",
                            };
                            div().flex_none().text_color(rgb(colour)).child(letter)
                        });
                        // `+12 −3`: lines added and removed since the last commit (a folder's, those under it).
                        let lines = row.lines.map(|(added, removed)| {
                            let count = |n: u32, sign: &str, colour| {
                                (n > 0).then(|| div().text_color(rgb(colour)).child(format!("{sign}{n}")))
                            };
                            div()
                                .flex_none()
                                .flex()
                                .gap_1()
                                .text_xs()
                                .children(count(added, "+", theme::ADDED))
                                .children(count(removed, "−", theme::REMOVED))
                        });
                        let control = format!("explorer-row:{id}:{at}");
                        div()
                            .id(ElementId::Name(control.clone().into()))
                            .relative()
                            .w_full()
                            .h(px(ROW))
                            .pl(px(crate::ui::indent(row.depth)))
                            .pr_2()
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .when(on && focused, |d| d.bg(rgb(theme::SELECTED)))
                            .when(on && !focused, |d| d.bg(rgb(theme::RAISED)))
                            .hover(|s| s.bg(rgb(theme::RAISED)))
                            // Named in its git mark's colour, a folder in its strongest file's.
                            .text_color(rgb(tint.unwrap_or(if row.link { theme::MUTED } else { theme::TEXT })))
                            // Ignored: the whole row faded, icon and mark too.
                            .when(row.ignored, |d| d.opacity(0.45))
                            .child(div().flex_none().w(px(12.)).flex().items_center().children(chevron))
                            .child(icon_svg(icon))
                            .child(crate::cut_text(row.name().to_string()).flex_1())
                            .children(row.cut.then(|| {
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(rgb(theme::MUTED))
                                    .child(format!("first {MAX_ENTRIES}"))
                            }))
                            .children(lines)
                            .children(mark)
                            .child(this.controls.mark(control))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch(Action::ExplorerClick { pane: id, row: at }, this.input, window, cx);
                            }))
                            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
                            .on_drop(cx.listener(move |this, dropped: &gpui::ExternalPaths, window, cx| {
                                this.explorer_dropped(id, &into, dropped, window, cx)
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.open_row_menu_at(MenuOf::Explorer(id, path.clone()), e.position, window, cx);
                                }),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(handle)
        .flex_1()
        .text_sm();
        let body = match said {
            Some(said) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(rgb(theme::MUTED))
                .child(said)
                .into_any_element(),
            None => list.into_any_element(),
        };
        // Past the rows: the root's own drop and menu.
        let body = div()
            .id(ElementId::Name(format!("explorer-body:{id}").into()))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::RAISED)))
            .on_drop(cx.listener(move |this, dropped: &gpui::ExternalPaths, window, cx| {
                this.explorer_dropped(id, "", dropped, window, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_row_menu_at(MenuOf::Explorer(id, String::new()), e.position, window, cx);
                }),
            )
            .child(body);
        div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            // Under 1, the city behind its tab shows through (`city_behind`).
            .when(self.model.pane_opacity(id) == 1., |d| d.bg(rgb(theme::BACKGROUND)))
            .child(header)
            .child(body)
            .into_any_element()
    }

    /// The explorers for the state: their shape, never a name. A test run's adds each row's path.
    pub(crate) fn explorers_snapshot(&self) -> serde_json::Value {
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let shape = |explorer: &ottospace_core::explorer::Explorer| {
            let rows = explorer.rows();
            let reading = explorer.listings.values().filter(|l| matches!(l, Listing::Reading)).count();
            serde_json::json!({
                "rows": rows.len(),
                "selected": explorer.selected_at(&rows),
                "open": explorer.open.len(),
                "reading": reading,
                "marked": rows.iter().filter(|row| row.mark.is_some()).count(),
                "show_ignored": explorer.show_ignored,
                "paths": test.then(|| rows.iter().map(|row| row.path.clone()).collect::<Vec<_>>()),
            })
        };
        let all: serde_json::Map<String, serde_json::Value> = self
            .model
            .panes
            .iter()
            .filter_map(|pane| Some((pane.id.to_string(), shape(self.model.explorer(pane.id)?))))
            .collect();
        serde_json::Value::Object(all)
    }
}

/// A row's Codicon by what it is: a folder (open or not), a link, else the kind of file its name says.
pub(crate) fn icon(name: &str, dir: bool, open: bool, link: bool) -> &'static str {
    match (link, dir, open) {
        (true, ..) => "icons/codicons/file-symlink-file.svg",
        (_, true, true) => "icons/codicons/folder-opened.svg",
        (_, true, false) => "icons/codicons/folder.svg",
        _ => match ottospace_core::viewer::shows(&format!("/{name}")) {
            ottospace_core::viewer::Shows::Markdown => "icons/codicons/markdown.svg",
            ottospace_core::viewer::Shows::Code => "icons/codicons/file-code.svg",
            ottospace_core::viewer::Shows::Image => "icons/codicons/file-media.svg",
            ottospace_core::viewer::Shows::Text => "icons/codicons/file.svg",
        },
    }
}

/// A row's Codicon drawn, muted. Also the Changes section's.
pub(crate) fn icon_svg(path: &'static str) -> gpui::Svg {
    gpui::svg().path(path).flex_none().size(px(14.)).text_color(rgb(theme::MUTED))
}

/// A folder's chevron, open or closed.
const CHEVRON_OPEN: &str = "icons/codicons/chevron-down.svg";
const CHEVRON_CLOSED: &str = "icons/codicons/chevron-right.svg";

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_is_listed_inside_the_root_only_never_through_a_link() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-explorer-{}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("app/src")).expect("folders");
        let root = dir.0.join("app").canonicalize().expect("the root");
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("a file");
        std::fs::create_dir_all(dir.0.join("outside")).expect("a folder outside");
        std::fs::write(dir.0.join("outside/secret.txt"), "made-up").expect("a file outside");
        std::os::unix::fs::symlink(dir.0.join("outside"), root.join("out")).expect("a link");
        let names = |dir: &str| {
            let (entries, _) = list(&root, dir, None)?;
            let mut names: Vec<(String, bool, bool)> = entries.into_iter().map(|e| (e.name, e.dir, e.link)).collect();
            names.sort();
            Some(names)
        };
        assert_eq!(names(""), Some(vec![("out".into(), false, true), ("src".into(), true, false)]));
        assert_eq!(names("src"), Some(vec![("main.rs".into(), false, false)]));
        // Through the link, up and out, or a hostile name: nothing.
        for bad in ["out", "..", "src/..", "../outside", "src/../../outside", "src/main.rs", ".git"] {
            assert_eq!(names(bad), None, "{bad}");
        }
        // What git ignores, a file or a whole folder (and what is under it): said so; a link not.
        std::fs::create_dir_all(root.join("target/debug")).expect("a folder");
        std::fs::write(root.join("build.log"), "made-up").expect("a file");
        let ignored: HashSet<String> = ["build.log".to_string(), "target/".to_string()].into();
        let said = |dir: &str| {
            let (entries, _) = list(&root, dir, Some(&ignored)).expect("listed");
            let mut said: Vec<(String, bool)> = entries.into_iter().map(|e| (e.name, e.ignored)).collect();
            said.sort();
            said
        };
        assert_eq!(
            said(""),
            [("build.log".into(), true), ("out".into(), false), ("src".into(), false), ("target".into(), true)]
        );
        assert_eq!(said("target"), [("debug".to_string(), true)]);
    }

    #[test]
    fn a_folder_of_the_notes_is_read_and_a_link_out_of_them_is_not() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-explorer-notes-{}", std::process::id())));
        let (notes, outside) = (dir.0.join("notes"), dir.0.join("outside"));
        std::fs::create_dir_all(notes.join("projects/atlas")).expect("folders");
        std::fs::create_dir_all(&outside).expect("a folder outside");
        std::os::unix::fs::symlink(&outside, notes.join("out")).expect("a link");
        let top = |path: PathBuf, notes: Option<&Path>| notes_top(path.to_str().expect("a path"), notes).is_some();
        assert!(top(notes.clone(), Some(&notes)) && top(notes.join("projects/atlas"), Some(&notes)));
        assert!(!top(notes.join("out"), Some(&notes)) && !top(outside, Some(&notes)));
        assert!(!top(notes.join("projects"), None));
    }

    #[test]
    fn files_are_made_renamed_brought_and_trashed_and_none_is_written_over() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-explorer-change-{}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("app/src")).expect("folders");
        std::fs::create_dir_all(dir.0.join("finder/mocks/deep")).expect("folders");
        let top = dir.0.join("app").canonicalize().expect("the root");
        std::fs::write(dir.0.join("finder/shot.png"), "new").expect("a file");
        std::fs::write(dir.0.join("finder/mocks/deep/a.png"), "a").expect("a file");
        std::os::unix::fs::symlink(dir.0.join("finder"), top.join("out")).expect("a link");
        let make = |dir: &str, name: &str, folder| {
            change_files(&top, &Change::Make { dir: dir.into(), name: name.into(), folder })
        };
        let rename =
            |path: &str, name: &str| change_files(&top, &Change::Rename { path: path.into(), name: name.into() });
        let bring = |into: &str, from: &[&Path]| {
            let from = from.iter().map(|path| path.to_str().expect("a path").to_string()).collect();
            change_files(&top, &Change::Bring { dir: into.into(), from })
        };
        assert_eq!(make("src", "shot.png", false), Ok(Some("src/shot.png".into())));
        assert_eq!(make("", "mocks", true), Ok(Some("mocks".into())));
        for (at, name, folder) in [("src", "shot.png", false), ("", "mocks", true)] {
            assert_eq!(make(at, name, folder), Err(TAKEN.into()));
        }
        // Brought in beside one of its name, and a folder with all it holds.
        let (shot, mocks) = (dir.0.join("finder/shot.png"), dir.0.join("finder/mocks"));
        assert_eq!(bring("src", &[&shot, &mocks]), Ok(Some("src/shot 2.png".into())));
        let read = |path: &str| std::fs::read_to_string(top.join(path)).ok();
        assert_eq!(read("src/shot.png").as_deref(), Some(""), "the one there is as it was");
        assert_eq!((read("src/shot 2.png"), read("src/mocks/deep/a.png")), (Some("new".into()), Some("a".into())));
        assert!(shot.exists(), "a copy");
        assert!(bring("src/mocks", &[&top.join("src")]).is_err(), "into itself");
        assert_eq!(rename("src/shot.png", "shot 2.png"), Err(TAKEN.into()));
        assert_eq!(rename("src/shot.png", "SHOT.png"), Ok(Some("src/SHOT.png".into())), "the case alone");
        assert_eq!(rename("src", "lib"), Ok(Some("lib".into())));
        // Through a link, or out: nothing.
        for at in ["out", "..", "lib/../.."] {
            assert!(make(at, "x", false).is_err() && bring(at, &[&shot]).is_err(), "{at}");
        }
        assert!(rename("out/shot.png", "x").is_err() && !dir.0.join("finder/x").exists());
    }

    #[test]
    fn a_folder_by_its_number_stays_itself_when_a_link_takes_its_place() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-explorer-number-{}", std::process::id())));
        std::fs::create_dir_all(dir.0.join("app/in")).expect("folders");
        std::fs::create_dir_all(dir.0.join("elsewhere")).expect("folders");
        let top = dir.0.join("app").canonicalize().expect("the root");
        let at = Folder::open(&top, "in").and_then(|at| at.by_number()).expect("a number");
        std::fs::rename(top.join("in"), top.join("moved")).expect("moved");
        std::os::unix::fs::symlink(dir.0.join("elsewhere"), top.join("in")).expect("a link");
        std::fs::write(at.join("a.txt"), "a").expect("a file");
        assert!(top.join("moved/a.txt").exists() && !dir.0.join("elsewhere/a.txt").exists());
    }

    #[test]
    fn numstat_counts_a_rename_on_its_new_path_and_skips_binaries() {
        let out = "3\t1\tsrc/a.rs\0-\t-\tpic.png\01\t0\t\0old.txt\0src/new.txt\00\t7\tgone.md\0";
        let said = [("src/a.rs".to_string(), 3, 1), ("src/new.txt".into(), 1, 0), ("gone.md".into(), 0, 7)];
        assert_eq!(counts(out), said);
    }

    #[test]
    fn git_status_says_each_files_mark() {
        let out = " M src/a.rs\0?? new.md\0A  added.rs\0UU both.rs\0R  to.rs\0from.rs\0 M ../escape\0";
        assert_eq!(
            parse_status(out),
            [
                ("src/a.rs".to_string(), Mark::Modified),
                ("new.md".into(), Mark::Untracked),
                ("added.rs".into(), Mark::Added),
                ("both.rs".into(), Mark::Conflicted),
                ("to.rs".into(), Mark::Modified),
            ]
        );
    }
}
