//! `git worktree add` for the Repos section's +, and `git worktree remove` of a done task's own
//! worktree (the core says which). Fixed argvs, the branch checked by the core
//! (`repos::check_branch`), the folder checked here to be new (a done task's added back: or a plain
//! one, its files moved into the checkout) and inside `worktrees_dir`. Runs off
//! the main thread. Nothing is deleted but a folder made here, empty, and a worktree git removes
//! without `--force`: a dirty one stays.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;
use std::{fs, io};

use ottospace_core::repos::{self, Branch, Repo, git_said};

use crate::warm_target::Warm;

/// How long git may take: a checkout of a large repository.
const TIMEOUT: Duration = Duration::from_secs(120);
/// The most of git's output read.
const MAX_OUTPUT: u64 = 64 * 1024;

/// What a try came to: the worktree's folder, resolved, or why there is none (for the status bar).
pub struct Made {
    pub repo: String,
    /// The folder asked for, as asked (`result` has it resolved).
    pub asked: String,
    /// As asked: a new task's.
    pub fresh: bool,
    /// A new task's, refused for a branch a ref has: the core may ask for another.
    pub taken: bool,
    /// The untracked files of the checkout it starts from (`from`), left out of it.
    pub left: Vec<String>,
    pub result: Result<String, String>,
}

/// Starts the worktree of the repository at `repo` on `branch` at `path`, inside `root`. Its end
/// comes on `done`.
/// `fresh`: a new task's, on a branch no local or remote ref has (else nothing is made).
/// `there`: a new task's too, on a branch the repository has (else nothing is made).
/// `restore`: a done task's, added back where it was (`add`).
/// `from`: a new branch starts from this checkout as it is (`tip`), not from the repository's HEAD, with its
/// untracked files that the handoff's items beside it name.
/// `root` `None`: not `worktrees_dir`, nothing is made.
/// `warm`: its `target/` cloned from the checkout at `repo` (`warm_target`).
#[allow(clippy::too_many_arguments)] // reason: one effect's fields, and where its end goes
pub fn start(
    repo: String,
    branch: String,
    path: String,
    root: Option<String>,
    fresh: bool,
    there: bool,
    restore: bool,
    (from, with): (Option<String>, Vec<String>),
    warm: bool,
    done: mpsc::Sender<Made>,
) {
    std::thread::spawn(move || {
        // Cloned before the checkout, whose files are then newer.
        let warm = root.as_ref().filter(|_| warm).and_then(|root| Warm::stage(Path::new(&repo), Path::new(root)));
        let new = from.as_ref().map(|from| untracked(Path::new(from))).unwrap_or_default();
        let top = from.as_deref().unwrap_or_default();
        let (with, left) = ottospace_core::call::named_files(&with, top, new);
        let from = from.as_deref().map(|from| (from, &with[..]));
        let made = match &root {
            Some(root) => {
                let on = if there {
                    On::There
                } else if fresh {
                    On::New
                } else {
                    On::Either
                };
                add(Path::new(&repo), &branch, Path::new(&path), Path::new(root), on, restore, from)
            }
            None => Err(format!("{path} is not inside worktrees_dir")),
        };
        if let (Some(warm), Ok(target)) = (warm, &made) {
            warm.place(target);
        }
        let taken = fresh && made.as_ref().is_err_and(|why| *why == taken_said(&branch));
        let left = if made.is_ok() { left } else { Vec::new() };
        let result = made.map(|target| target.to_string_lossy().into_owned());
        let _ = done.send(Made { repo, asked: path, fresh, taken, left, result });
        ottospace_mac::wake::post();
    });
}

/// What a removal came to: `kept` none, removed; else why it stays.
pub struct Removed {
    pub task: Option<ottospace_core::tasks::TaskId>,
    pub path: String,
    pub kept: Option<String>,
    /// Kept for this many uncommitted changes; 0: removed, or kept for another reason.
    pub changes: usize,
}

/// Removes a done task's own worktree at `path`, of the repository at `repo`, in `root`
/// (`worktrees_dir`); or (`task` none) the linked one the user deletes, wherever it is. Its end
/// comes on `done`.
pub fn start_remove(
    task: Option<ottospace_core::tasks::TaskId>,
    repo: String,
    path: String,
    root: Option<String>,
    (branch, force): (Option<String>, bool),
    done: mpsc::Sender<Removed>,
) {
    std::thread::spawn(move || {
        let kept = match task {
            Some(_) => {
                remove(Path::new(&repo), Path::new(&path), root.as_deref().map(Path::new), branch.as_deref(), force)
            }
            None => git_remove(Path::new(&repo), Path::new(&path), None, false),
        };
        let (kept, changes) = kept.err().unzip();
        let _ = done.send(Removed { task, path, kept, changes: changes.unwrap_or(0) });
        ottospace_mac::wake::post();
    });
}

/// `git worktree remove` with no `--force` (`git_remove`): git refuses one with changes or
/// untracked files, and it stays; its branch always does. Why it stays, for the status bar: "Kept
/// the worktree: 3 uncommitted changes". Only one at `<root>/<repo>/<branch>`, both resolved: as
/// `target` makes one.
fn remove(
    repo: &Path,
    path: &Path,
    root: Option<&Path>,
    branch: Option<&str>,
    force: bool,
) -> Result<(), (String, usize)> {
    let resolved = (path.canonicalize().ok(), root.and_then(|root| root.canonicalize().ok()));
    let rest = match &resolved {
        (Some(path), Some(root)) => path.strip_prefix(root).ok(),
        _ => None,
    };
    if rest.is_none_or(|rest| rest.components().count() != 2) {
        return Err(("Kept the worktree: it is not in worktrees_dir".into(), 0));
    }
    git_remove(repo, path, branch, force)
}

/// `git worktree remove` of the worktree at `path`: git refuses a dirty or locked one, and says
/// why, with its count of changes when it refused for them. One not on `branch` still stays: its
/// commits may be on no branch. `force` (the user's yes to losing a done task's changes): a dirty
/// one goes too. Never the branch.
fn git_remove(repo: &Path, path: &Path, branch: Option<&str>, force: bool) -> Result<(), (String, usize)> {
    let mut args = vec![OsStr::new("worktree"), OsStr::new("remove")];
    if let Some(branch) = branch {
        let on = git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map_err(|why| (why, 0))?;
        if !on.0 || on.1.trim() != branch {
            return Err(("Kept the worktree: it is on another branch now".into(), 0));
        }
    }
    if force {
        args.push(OsStr::new("--force"));
    }
    args.extend([OsStr::new("--"), path.as_os_str()]);
    let (ok, said) = git(repo, &args).map_err(|why| (why, 0))?;
    if ok {
        return Ok(());
    }
    // Counted only when its changes are why: not a locked one, nor one with submodules.
    let dirty = said.contains("contains modified or untracked files");
    let changes =
        git(path, &["status", "--porcelain"]).ok().filter(|(ok, _)| *ok && dirty).map(|(_, out)| out.lines().count());
    Err(match changes {
        Some(1) => ("Kept the worktree: 1 uncommitted change".into(), 1),
        Some(n) if n > 1 => (format!("Kept the worktree: {n} uncommitted changes"), n),
        _ => (format!("Kept the worktree: {}", git_said(&said)), 0),
    })
}

/// The user's Lock worktree or Unlock worktree: `git worktree lock` or `unlock` of `path`, off the
/// main thread. Its end comes on `done`: why not, for the status bar.
pub fn start_lock(repo: String, path: String, lock: bool, done: mpsc::Sender<Result<(), String>>) {
    std::thread::spawn(move || {
        let verb = if lock { "lock" } else { "unlock" };
        let args = [OsStr::new("worktree"), OsStr::new(verb), OsStr::new("--"), OsStr::new(&path)];
        let said = git(Path::new(&repo), &args)
            .and_then(|(ok, said)| if ok { Ok(()) } else { Err(format!("Not {verb}ed: {}", git_said(&said))) });
        let _ = done.send(said);
        ottospace_mac::wake::post();
    });
}

/// What a fresh worktree's refusal says: a ref has `branch`.
fn taken_said(branch: &str) -> String {
    format!("A branch {branch} is there already: no worktree made")
}

/// Which branch `add` takes: one no ref has, one there is, or whichever its name says.
#[derive(Clone, Copy, PartialEq)]
enum On {
    New,
    There,
    Either,
}

/// Makes the worktree: a local branch is checked out; one only a remote has (`origin/feat`, of one
/// remote) is made to track it; any other name is a new branch from the repository's HEAD, or `from`.
/// `on`: `New`, only the last; a name any ref has is refused, so no one's code is checked out. `There`: never the last.
/// `restore`: a plain folder at `path` (files a tool wrote after Done removed it, e.g. `.vite/`)
/// is set aside for git, then moved into the checkout.
/// `from`: a new branch alone, from that checkout's `tip`; nothing is made at `path` if it has none.
fn add(
    repo: &Path,
    branch: &str,
    path: &Path,
    root: &Path,
    on: On,
    restore: bool,
    from: Option<(&str, &[String])>,
) -> Result<PathBuf, String> {
    let fresh = on == On::New || from.is_some();
    let local = format!("refs/heads/{branch}");
    let exists = git(repo, &["rev-parse", "--verify", "--quiet", &local])?.0;
    if fresh && (exists || !remote_refs(repo, branch)?.is_empty()) {
        return Err(taken_said(branch));
    }
    let start = match from {
        Some((from, with)) => tip(repo, Path::new(from), with)?,
        None => "HEAD".into(),
    };
    // Fresh: never a remote's, even one fetched since the check; `-b` refuses a local one made since.
    let remote = if exists || fresh { None } else { remote_branch(repo, branch) };
    if on == On::There && !exists && remote.is_none() {
        return Err(format!("No branch {branch} there now, or two remotes have it: no worktree made"));
    }
    let (target, made, left) = target(path, root, restore)?;
    let target = target.as_os_str();
    let args: Vec<&OsStr> = match (exists, &remote) {
        (true, _) => {
            ["worktree", "add", "--"].map(OsStr::new).into_iter().chain([target, OsStr::new(branch)]).collect()
        }
        (false, Some(remote)) => ["worktree", "add", "--track", "-b", branch, "--"]
            .map(OsStr::new)
            .into_iter()
            .chain([target, OsStr::new(remote)])
            .collect(),
        (false, None) => ["worktree", "add", "-b", branch, "--"]
            .map(OsStr::new)
            .into_iter()
            .chain([target, OsStr::new(&start)])
            .collect(),
    };
    let target = PathBuf::from(target);
    let ran = git(repo, &args);
    if let (Some(left), Ok((true, _))) = (&left, &ran) {
        merge(left, &target);
        return Ok(target);
    }
    // Refused: what was set aside goes back where it was, or says where it is.
    let kept = left.filter(|left| rename_new(left, &target).is_err());
    let kept = kept.map(|left| format!(" (files kept in {})", left.display())).unwrap_or_default();
    let (ok, stderr) = ran.map_err(|why| format!("{why}{kept}"))?;
    if ok {
        return Ok(target);
    }
    let said = format!("{}{kept}", git_said(&stderr));
    // What git made is left as it is, and said; an empty folder of ours goes.
    if fs::symlink_metadata(&target).is_ok() {
        return Err(format!("{said} (it left {})", target.display()));
    }
    if let Some(folder) = made {
        let _ = fs::remove_dir(folder);
    }
    Err(said)
}

/// The commit a worktree from the checkout at `from` starts at: its HEAD, or one commit over it with
/// its uncommitted tracked changes, staged or not, as `git commit -a` would (`evidence::tree`, in a
/// copy of its index: the checkout is only read). Untracked files are left out, but `with`.
fn tip(repo: &Path, from: &Path, with: &[String]) -> Result<String, String> {
    let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    if git_out(repo, &common)? != git_out(from, &common)? {
        return Err(format!("{} is no checkout of {}", from.display(), repo.display()));
    }
    // An agent may commit there meanwhile: its commit's work is then not uncommitted. Read again.
    for _ in 0..3 {
        let head = git_out(from, &["rev-parse", "--verify", "HEAD"])?;
        let tree = ottospace_moves::take::tree_with(from, "--update", with, Duration::from_secs(30));
        let tree = tree.ok_or_else(|| format!("Could not read {}'s changes", from.display()))?;
        // Asked after: a merge begun meanwhile too. The tree took a conflict's markers as its answer.
        if !git_out(from, &["ls-files", "--unmerged"])?.is_empty() {
            return Err(format!("{} has conflicts to resolve", from.display()));
        }
        if git_out(from, &["rev-parse", "--verify", "HEAD"])? != head {
            continue;
        }
        if git_out(from, &["rev-parse", &format!("{head}^{{tree}}")])? == tree {
            return Ok(head);
        }
        // Git with no name for the user refuses to commit: this one is then Taloplex's.
        let named = git_out(from, &["var", "GIT_COMMITTER_IDENT"]).is_ok();
        let ours: &[&str] =
            if named { &[] } else { &["-c", "user.name=Taloplex", "-c", "user.email=taloplex@localhost"] };
        return git_out(from, &[ours, &["commit-tree", &tree, "-p", &head, "-m", "Uncommitted work"]].concat());
    }
    Err(format!("{} is being committed to: try again", from.display()))
}

/// The files of the checkout at `dir` git does not track nor ignore, from its top.
fn untracked(dir: &Path) -> Vec<String> {
    let Ok(said) = git_out(dir, &["ls-files", "--others", "--exclude-standard", "-z"]) else {
        return vec!["(too many to list)".into()];
    };
    said.split('\0').filter(|path| !path.is_empty()).map(String::from).collect()
}

/// What git says there, its last newline off, or why it could not.
fn git_out(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = crate::child::git(dir);
    command.args(args);
    let said = crate::child::run(command, TIMEOUT, MAX_OUTPUT)?;
    if !said.ok {
        return Err(git_said(&said.err));
    }
    Ok(said.out.strip_suffix('\n').unwrap_or(&said.out).to_string())
}

/// The most branches listed, and of git's list of them read.
const MOST_BRANCHES: usize = 50;
const MAX_REFS: u64 = 4 * 1024 * 1024;

/// Reads the branches of the repository at `repo`; they come on `done`, none if git cannot say.
pub fn start_branches(repo: String, done: mpsc::Sender<(String, Vec<Branch>)>) {
    std::thread::spawn(move || {
        let found = branches(Path::new(&repo)).unwrap_or_default();
        let _ = done.send((repo, found));
        ottospace_mac::wake::post();
    });
}

/// The branches no checkout is on, the latest commits first: local ones and those only one
/// remote has, as last fetched. No network.
fn branches(repo: &Path) -> Result<Vec<Branch>, String> {
    let mut command = crate::child::git(repo);
    let format = "--format=%(refname)%09%(symref)%09%(worktreepath)";
    command.args(["for-each-ref", "--sort=-committerdate", format, "refs/heads", "refs/remotes"]);
    let said = crate::child::run(command, TIMEOUT, MAX_REFS)?;
    if !said.ok {
        return Err(git_said(&said.err));
    }
    let read = |line: &str| -> Option<(Option<String>, String, bool)> {
        let mut parts = line.splitn(3, '\t');
        let (at, names, out) = (parts.next()?, parts.next()?, parts.next()?);
        // A remote's HEAD names another ref (`origin/HEAD`): no branch of its own.
        let (remote, name) = match at.strip_prefix("refs/heads/") {
            _ if !names.is_empty() => return None,
            Some(name) => (None, name),
            None => at.strip_prefix("refs/remotes/")?.split_once('/').map(|(of, name)| (Some(of.into()), name))?,
        };
        Some((remote, name.into(), !out.is_empty()))
    };
    let refs: Vec<_> = said.out.lines().filter_map(read).collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    refs.iter().for_each(|(_, name, _)| *count.entry(name).or_default() += 1);
    // Checked out already: the Repos list has it.
    let free = refs.iter().filter(|(of, name, out)| !out && (of.is_none() || count[name.as_str()] == 1));
    Ok(free.take(MOST_BRANCHES).map(|(of, name, _)| Branch { name: name.clone(), remote: of.clone() }).collect())
}

/// The remotes' branches of that name (`origin/feat/map`, from `refs/remotes/*/<branch>`).
fn remote_refs(repo: &Path, branch: &str) -> Result<Vec<String>, String> {
    let pattern = format!("refs/remotes/*/{branch}");
    let said = git_out(repo, &["for-each-ref", "--format=%(refname)", &pattern])?;
    Ok(said.lines().filter_map(|line| line.strip_prefix("refs/remotes/")).map(String::from).collect())
}

/// The one remote's branch of that name (`origin/feat/map`), if exactly one remote has it.
fn remote_branch(repo: &Path, branch: &str) -> Option<String> {
    match &remote_refs(repo, branch).ok()?[..] {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// A new branch named for `title` that no local or remote ref has, and its worktree's folder in `root`, not there
/// yet: for a task's work back from a worker. Also the repository's folder in `root`, if made here.
pub(crate) fn free_place(
    repo: &Path,
    root: &Path,
    listed: &[Repo],
    title: &str,
) -> Result<(PathBuf, String, Option<PathBuf>), String> {
    let (repo_at, root_at) = (repo.to_string_lossy(), root.to_string_lossy());
    let dir = |branch: &str| PathBuf::from(repos::worktree_dir(&root_at, &repo_at, listed, branch));
    // One git cannot say of ends the search, refused: never taken for free.
    let unread = std::cell::RefCell::new(None);
    let has = |branch: &str| -> Result<bool, String> {
        let local = git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")])?.0;
        Ok(local || !remote_refs(repo, branch)?.is_empty() || fs::symlink_metadata(dir(branch)).is_ok())
    };
    let branch = repos::branch_for(title, |branch| {
        has(branch).unwrap_or_else(|why| {
            *unread.borrow_mut() = Some(why);
            false
        })
    });
    if let Some(why) = unread.into_inner() {
        return Err(why);
    }
    let (path, made, _) = target(&dir(&branch), root, false)?;
    Ok((path, branch, made))
}

/// The folder to make, resolved: `path` is `<root>/<repo>/<branch>`, two plain names under
/// `root`. `<repo>` may be there already as a real folder (not a link); the worktree's folder
/// must not be there at all, or (`restore`) is a plain one with no `.git`, set aside. Also the
/// `<repo>` folder if it is made here, and where the plain one was set aside.
#[allow(clippy::type_complexity)] // reason: three results of one check, each named above
fn target(path: &Path, root: &Path, restore: bool) -> Result<(PathBuf, Option<PathBuf>, Option<PathBuf>), String> {
    let outside = || format!("{} is not a folder inside {}", path.display(), root.display());
    let rest = path.strip_prefix(root).map_err(|_| outside())?;
    let parts: Vec<&OsStr> = rest
        .components()
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err(outside()),
        })
        .collect::<Result<_, _>>()?;
    let [folder, name] = parts[..] else { return Err(outside()) };
    let failed = |what: &Path, err: io::Error| format!("{}: {err}", what.display());
    fs::create_dir_all(root).map_err(|err| failed(root, err))?;
    let root = root.canonicalize().map_err(|err| failed(root, err))?;
    let folder = root.join(folder);
    let made = match fs::symlink_metadata(&folder) {
        // `worktrees_dir` inside the repositories' folder: the worktree would be in a checkout.
        Ok(meta) if meta.is_dir() && folder.join(".git").exists() => {
            return Err(format!("{} is a repository: set worktrees_dir to a folder of its own", folder.display()));
        }
        Ok(meta) if meta.is_dir() => None,
        Ok(_) => return Err(format!("{} is a link or a file, not a folder", folder.display())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            match fs::create_dir(&folder) {
                Ok(()) => Some(folder.clone()),
                // Another of a call's worktrees made it meanwhile.
                Err(_) if fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) => None,
                Err(err) => return Err(failed(&folder, err)),
            }
        }
        Err(err) => return Err(failed(&folder, err)),
    };
    let target = folder.join(name);
    match fs::symlink_metadata(&target) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok((target, made, None)),
        Ok(meta) if restore && meta.is_dir() && fs::symlink_metadata(target.join(".git")).is_err() => {
            let left = set_aside(&target)?;
            Ok((target, made, Some(left)))
        }
        Ok(_) => Err(format!("{} is there already", target.display())),
        Err(err) => Err(failed(&target, err)),
    }
}

/// Renames `at` to a free sibling (`quiet-oak.left`, `quiet-oak.left-2`), never over anything.
fn set_aside(at: &Path) -> Result<PathBuf, String> {
    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
    for n in 1..100 {
        let left = at.with_file_name(if n == 1 { format!("{name}.left") } else { format!("{name}.left-{n}") });
        match rename_new(at, &left) {
            Ok(()) => return Ok(left),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("{}: {err}", at.display())),
        }
    }
    Err(format!("{} is there already", at.display()))
}

/// Moves what `from` holds into `into`, folder into folder, as far as it goes: a name `into` has
/// already (or one that will not move) stays in `from`, which goes once empty. Nothing is overwritten.
fn merge(from: &Path, into: &Path) {
    let Ok(entries) = fs::read_dir(from) else { return };
    for entry in entries.flatten() {
        let to = into.join(entry.file_name());
        let both = |err: &io::Error| {
            let dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            err.kind() == io::ErrorKind::AlreadyExists && dir && fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir())
        };
        if rename_new(&entry.path(), &to).as_ref().is_err_and(both) {
            merge(&entry.path(), &to);
        }
    }
    let _ = fs::remove_dir(from);
}

/// Renames `from` to `to` in one step, never over anything at `to` (`RENAME_EXCL`): `AlreadyExists`
/// if something is there.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

/// Runs `git -C <repo> <args>`: no prompt, no environment that points it at another repository.
/// Whether it succeeded, and what it said.
pub(crate) fn git<S: AsRef<OsStr>>(repo: &Path, args: &[S]) -> Result<(bool, String), String> {
    let mut command = crate::child::git(repo);
    command.args(args);
    let said = crate::child::run(command, TIMEOUT, MAX_OUTPUT)?;
    // Its message, on standard error, else on standard output.
    Ok((said.ok, if said.err.trim().is_empty() { said.out } else { said.err }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::process::{Command, Stdio};

    /// git with none of the user's settings (a signing key, hooks): the test's own repository.
    fn git_in(dir: &Path, args: &[&str]) {
        let mut git = Command::new("git");
        git.arg("-C").arg(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        assert!(git.stdin(Stdio::null()).status().unwrap().success(), "git {args:?}");
    }

    /// A repository with one commit on `main`, made with the real git: no network.
    fn repository(at: &Path) {
        fs::create_dir_all(at).unwrap();
        git_in(at, &["init", "-q", "-b", "main"]);
        git_in(at, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "one"]);
    }

    #[test]
    fn the_folder_is_new_and_inside_the_worktrees_folder_with_no_link_on_the_way() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-target-{}", std::process::id()));
        let root = scratch.join("worktrees");
        let real = scratch.canonicalize().unwrap().join("worktrees");
        // Made: the repository's folder too, and said so; then there is one to go into.
        let made = target(&root.join("app/fix-zoom"), &root, false).unwrap();
        assert_eq!(made, (real.join("app/fix-zoom"), Some(real.join("app")), None));
        assert_eq!(target(&root.join("app/two"), &root, false).unwrap().1, None);
        // Anything but two plain names under the folder.
        for path in ["app", "app/a/b", "app/../x", "../app/x"] {
            assert!(target(&root.join(path), &root, false).is_err(), "{path}");
        }
        assert!(target(&scratch.join("elsewhere/app/x"), &root, false).is_err());
        // Not where something is already.
        fs::create_dir_all(real.join("app/taken")).unwrap();
        assert!(target(&root.join("app/taken"), &root, false).unwrap_err().ends_with("is there already"));
        // A link as the repository's folder, or as the worktree's, is not followed out of it.
        let away = scratch.join("away");
        fs::create_dir_all(&away).unwrap();
        std::os::unix::fs::symlink(&away, real.join("linked")).unwrap();
        assert!(target(&root.join("linked/x"), &root, true).unwrap_err().contains("is a link"));
        std::os::unix::fs::symlink(&away, real.join("app/dangling")).unwrap();
        assert!(target(&root.join("app/dangling"), &root, true).unwrap_err().ends_with("is there already"));
        assert_eq!(fs::read_dir(&away).unwrap().count(), 0, "nothing was made through a link");
    }

    #[test]
    fn branches_are_the_local_ones_and_those_one_remote_has() {
        let scratch = Scratch::dir(&format!("ottospace-branches-{}", std::process::id()));
        let (repo, clone) = (scratch.join("app"), scratch.join("clone"));
        repository(&repo);
        git_in(&repo, &["branch", "feat/map"]);
        git_in(&repo, &["branch", "both"]);
        git_in(&scratch, &["clone", "-q", repo.to_str().unwrap(), clone.to_str().unwrap()]);
        // `both` is another remote's too: which one is not known.
        git_in(&clone, &["update-ref", "refs/remotes/fork/both", "HEAD"]);
        git_in(&clone, &["branch", "mine"]);
        let mut found = branches(&clone).unwrap();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let of = |name: &str, remote: Option<&str>| Branch { name: name.into(), remote: remote.map(Into::into) };
        assert_eq!(found, [of("feat/map", Some("origin")), of("mine", None)]);
        // One there is checked out; gone, or two remotes', never made anew.
        let root = scratch.join("worktrees");
        let on = |branch: &str| {
            add(
                &clone,
                branch,
                &root.join(format!("clone/{}", branch.replace('/', "-"))),
                &root,
                On::There,
                false,
                None,
            )
        };
        assert!(on("feat/map").is_ok() && on("mine").is_ok());
        for branch in ["both", "gone"] {
            assert!(on(branch).unwrap_err().starts_with("No branch"));
            assert!(!git(&clone, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).unwrap().0);
        }
        assert!(branches(&scratch.join("none")).is_err());
    }

    #[test]
    fn a_new_branch_is_made_from_head_and_an_existing_one_checked_out() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-git-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        git_in(&repo, &["branch", "feat/map"]);
        let root = scratch.join("worktrees");
        let head = |dir: &Path| fs::read_to_string(dir.join(".git")).is_ok();
        add(&repo, "fix/zoom", &root.join("app/fix-zoom"), &root, On::Either, false, None).unwrap();
        add(&repo, "feat/map", &root.join("app/feat-map"), &root, On::Either, false, None).unwrap();
        assert!(head(&root.join("app/fix-zoom")) && head(&root.join("app/feat-map")));
        // Checked out already: git's own words, and nothing is left behind.
        let err = add(&repo, "feat/map", &root.join("app/again"), &root, On::Either, false, None).unwrap_err();
        assert!(err.starts_with("git: ") && err.contains("feat/map"), "{err}");
        assert!(!root.join("app/again").exists());
        // A branch only the remote has: tracked, not made anew from HEAD.
        let clone = scratch.join("clone");
        git_in(&scratch, &["clone", "-q", repo.to_str().unwrap(), clone.to_str().unwrap()]);
        add(&clone, "feat/map", &root.join("clone/feat-map"), &root, On::Either, false, None).unwrap();
        let mut tracks = Command::new("git");
        tracks.arg("-C").arg(root.join("clone/feat-map")).args(["rev-parse", "--abbrev-ref", "@{u}"]);
        assert_eq!(String::from_utf8_lossy(&tracks.output().unwrap().stdout).trim(), "origin/feat/map");
        // A worktrees folder that is a checkout itself is not put into.
        let err = add(&repo, "x", &scratch.join("app/x"), &scratch, On::Either, false, None).unwrap_err();
        assert!(err.ends_with("set worktrees_dir to a folder of its own"), "{err}");
        // Nor is a folder of it set aside, added back or not.
        fs::create_dir_all(repo.join("src")).unwrap();
        let err = add(&repo, "src", &scratch.join("app/src"), &scratch, On::Either, true, None).unwrap_err();
        assert!(err.ends_with("set worktrees_dir to a folder of its own"), "{err}");
        assert!(repo.join("src").is_dir() && !repo.join("src.left").exists());
        // Not a repository: said, and the empty folder made for it goes.
        let err = add(&scratch.join("none"), "x", &root.join("none/x"), &root, On::Either, false, None).unwrap_err();
        assert!(err.starts_with("git"), "{err}");
        assert!(!root.join("none").exists());
    }

    /// Done removed the worktree, then a tool wrote into its folder again (`.vite/`): adding it
    /// back takes those files into the checkout; any other add still refuses the folder.
    #[test]
    fn files_left_where_a_worktree_was_go_back_into_it() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-left-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        fs::write(repo.join("README"), "r").unwrap();
        git_in(&repo, &["add", "README"]);
        git_in(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "two"]);
        let root = scratch.join("worktrees");
        let path = root.join("app/quiet-oak");
        let made = add(&repo, "quiet-oak", &path, &root, On::New, false, None).unwrap();
        remove(&repo, &made, Some(&root), None, false).unwrap();
        fs::create_dir_all(made.join("web/.vite")).unwrap();
        fs::write(made.join("web/.vite/deps.json"), "{}").unwrap();
        fs::write(made.join("README"), "mine").unwrap();
        assert!(add(&repo, "x", &path, &root, On::New, false, None).unwrap_err().ends_with("is there already"));
        assert!(
            add(&repo, "quiet-oak", &path, &root, On::Either, false, None).unwrap_err().ends_with("is there already")
        );
        assert_eq!(add(&repo, "quiet-oak", &path, &root, On::Either, true, None).unwrap(), made);
        assert!(made.join(".git").is_file());
        assert!(made.join("web/.vite/deps.json").is_file(), "moved back in");
        assert_eq!(fs::read_to_string(made.join("README")).unwrap(), "r", "the checkout's file wins");
        let left = made.with_file_name("quiet-oak.left");
        assert_eq!(fs::read_to_string(left.join("README")).unwrap(), "mine", "a clash stays aside");
        assert!(!left.join("web").exists());
        // git refuses: the files go back where they were.
        let elsewhere = root.join("app/again");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("a"), "a").unwrap();
        assert!(add(&repo, "quiet-oak", &elsewhere, &root, On::Either, true, None).is_err());
        assert!(elsewhere.join("a").is_file());
    }

    /// A new task's worktree is always a new branch from HEAD: a name a local branch or any
    /// remote has is refused, and nothing is made, so no one's code is checked out for its agent.
    #[test]
    fn a_fresh_worktree_takes_no_branch_any_ref_has() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-fresh-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        git_in(&repo, &["branch", "mine"]);
        // A remote's ref, as a fetch would leave it: no network.
        git_in(&repo, &["update-ref", "refs/remotes/fork/theirs", "HEAD"]);
        let root = scratch.join("worktrees");
        for branch in ["mine", "theirs"] {
            let err = add(&repo, branch, &root.join(format!("app/{branch}")), &root, On::New, false, None).unwrap_err();
            assert_eq!(err, format!("A branch {branch} is there already: no worktree made"));
            assert!(!root.join("app").exists(), "nothing made for {branch}");
        }
        let made = add(&repo, "new-task", &root.join("app/new-task"), &root, On::New, false, None).unwrap();
        let mut branch = Command::new("git");
        branch.arg("-C").arg(&made).args(["rev-parse", "--abbrev-ref", "HEAD"]);
        assert_eq!(String::from_utf8_lossy(&branch.output().unwrap().stdout).trim(), "new-task");
    }

    /// Done's removal: a clean worktree goes, its branch stays; one with an edit or an untracked
    /// file stays, and says how many.
    #[test]
    fn a_clean_worktree_is_removed_and_a_dirty_one_kept_with_its_count() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-remove-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        let root = scratch.join("worktrees");
        let clean = add(&repo, "fix-login", &root.join("app/fix-login"), &root, On::New, false, None).unwrap();
        remove(&repo, &clean, Some(&root), None, false).unwrap();
        assert!(!clean.exists());
        let mut branch = Command::new("git");
        branch.arg("-C").arg(&repo).args(["rev-parse", "--verify", "--quiet", "refs/heads/fix-login"]);
        assert!(branch.status().unwrap().success(), "the branch stays");
        let dirty = add(&repo, "docs", &root.join("app/docs"), &root, On::New, false, None).unwrap();
        fs::write(dirty.join("a.md"), "a").unwrap();
        fs::write(dirty.join("b.md"), "b").unwrap();
        assert_eq!(
            remove(&repo, &dirty, Some(&root), None, false),
            Err(("Kept the worktree: 2 uncommitted changes".into(), 2))
        );
        assert!(dirty.join("a.md").exists(), "nothing of it went");
    }

    /// A clean worktree outside `worktrees_dir` (one the user made by hand, named by a task's
    /// record from disk) stays: Done removes only one made there.
    #[test]
    fn a_worktree_outside_the_worktrees_folder_is_never_removed() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-outside-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        let root = scratch.join("worktrees");
        fs::create_dir_all(&root).unwrap();
        let elsewhere = scratch.join("code/app");
        fs::create_dir_all(scratch.join("code")).unwrap();
        git_in(&repo, &["worktree", "add", "-q", "-b", "fix-login", elsewhere.to_str().unwrap()]);
        let kept = Err(("Kept the worktree: it is not in worktrees_dir".into(), 0));
        // Not even forced: only one in the folder is Done's to remove.
        assert_eq!(remove(&repo, &elsewhere, Some(&root), Some("fix-login"), true), kept);
        assert_eq!(remove(&repo, &elsewhere, None, None, false), kept);
        // Its `<repo>/<branch>` through a link into the folder: resolved, still outside.
        std::os::unix::fs::symlink(scratch.join("code"), root.join("code")).unwrap();
        assert_eq!(remove(&repo, &root.join("code/app"), Some(&root), None, false), kept);
        assert!(elsewhere.join(".git").is_file(), "it stays");
    }

    /// The user's Delete worktree…: one made by hand, outside the folder, goes and its branch
    /// stays; a locked one, a dirty one and the repository's own checkout stay, git saying why.
    #[test]
    fn the_users_delete_removes_any_clean_linked_worktree_and_never_its_branch() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-delete-{}", std::process::id()));
        let repo = scratch.join("app");
        repository(&repo);
        let by_hand = scratch.join("app-wheel");
        git_in(&repo, &["worktree", "add", "-q", "-b", "wheel", by_hand.to_str().unwrap()]);
        git_remove(&repo, &by_hand, None, false).unwrap();
        assert!(!by_hand.exists());
        let mut branch = Command::new("git");
        branch.arg("-C").arg(&repo).args(["rev-parse", "--verify", "--quiet", "refs/heads/wheel"]);
        assert!(branch.status().unwrap().success(), "the branch stays");
        let locked = scratch.join("app-locked");
        git_in(&repo, &["worktree", "add", "-q", "-b", "locked", locked.to_str().unwrap()]);
        git_in(&repo, &["worktree", "lock", locked.to_str().unwrap()]);
        fs::write(locked.join("a.md"), "a").unwrap();
        let (err, changes) = git_remove(&repo, &locked, None, false).unwrap_err();
        assert!(err.starts_with("Kept the worktree: ") && err.contains("locked") && changes == 0, "{err}");
        assert!(git_remove(&repo, &locked, Some("locked"), true).is_err(), "--force once leaves a locked one");
        let dirty = scratch.join("app-dirty");
        git_in(&repo, &["worktree", "add", "-q", "-b", "dirty", dirty.to_str().unwrap()]);
        fs::write(dirty.join("a.md"), "a").unwrap();
        assert_eq!(git_remove(&repo, &dirty, None, false), Err(("Kept the worktree: 1 uncommitted change".into(), 1)));
        // The user's yes to losing them, but the worktree switched since: kept.
        let switched = git_remove(&repo, &dirty, Some("other"), true);
        assert_eq!(switched, Err(("Kept the worktree: it is on another branch now".into(), 0)));
        // On its branch: `--force`, the branch still kept.
        git_remove(&repo, &dirty, Some("dirty"), true).unwrap();
        assert!(!dirty.exists());
        assert!(git_remove(&repo, &repo, Some("main"), true).is_err() && repo.join(".git").is_dir());
    }

    #[test]
    fn the_untracked_files_a_handoff_names_go_with_it_and_the_worktree_is_clean() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-with-{}", std::process::id()));
        let (repo, root) = (scratch.join("app"), scratch.join("w"));
        repository(&repo);
        git_in(&repo, &["config", "user.name", "t"]);
        git_in(&repo, &["config", "user.email", "t@t"]);
        fs::create_dir(repo.join("docs")).unwrap();
        for file in ["docs/plan [v2].md", "notes.txt"] {
            fs::write(repo.join(file), "new\n").unwrap();
        }
        let (send, done) = mpsc::channel();
        let from = Some(repo.to_str().unwrap().to_string());
        let (path, top) = (root.join("app/x").to_str().unwrap().to_string(), root.to_str().unwrap().to_string());
        let with = (from.clone(), vec!["`docs/plan [v2].md`: the proposal".to_string()]);
        start(from.unwrap(), "x".into(), path, Some(top), true, false, false, with, false, send);
        let made = done.recv_timeout(Duration::from_secs(30)).unwrap();
        let at = PathBuf::from(made.result.unwrap());
        assert_eq!(fs::read_to_string(at.join("docs/plan [v2].md")).unwrap(), "new\n");
        assert!(made.left == ["notes.txt"] && !at.join("notes.txt").exists(), "{:?}", made.left);
        // In the commit it starts at: nothing of its own keeps the worktree.
        assert_eq!(git_out(&at, &["status", "--porcelain"]).unwrap(), "");
        assert!(git_out(&repo, &["status", "--porcelain"]).unwrap().contains("docs/"), "the checkout is as it was");
        // With no name of the user's, all the same.
        git_in(&repo, &["config", "user.name", ""]);
        let files = ["notes.txt".to_string()];
        let tip = tip(&repo, &repo, &files).unwrap();
        assert_eq!(git_out(&repo, &["log", "-1", "--format=%an", &tip]).unwrap(), "Taloplex");
        git_in(&repo, &["config", "user.name", "t"]);
        // A tracked change git cannot take: none is made without it.
        git_in(&repo, &["config", "filter.bad.clean", "false"]);
        git_in(&repo, &["config", "filter.bad.required", "true"]);
        fs::write(repo.join(".git/info/attributes"), "*.rs filter=bad\n").unwrap();
        fs::write(repo.join("bad.rs"), "one\n").unwrap();
        git_in(&repo, &["-c", "filter.bad.clean=cat", "add", "bad.rs"]);
        fs::write(repo.join("bad.rs"), "two two\n").unwrap();
        let with = ["notes.txt".to_string()];
        let within = Duration::from_secs(30);
        assert_eq!(ottospace_moves::take::tree_with(&repo, "--update", &with, within), None);
    }

    #[test]
    fn a_worktree_from_a_checkout_has_its_uncommitted_work_in_one_commit_and_leaves_it_alone() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-from-{}", std::process::id()));
        let (repo, root) = (scratch.join("app"), scratch.join("w"));
        repository(&repo);
        git_in(&repo, &["config", "user.name", "t"]);
        git_in(&repo, &["config", "user.email", "t@t"]);
        for file in ["staged", "unstaged", "both", "gone", "secret"] {
            fs::write(repo.join(file), "one\n").unwrap();
        }
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-q", "-m", "two"]);
        // One already stashed: the list is the user's, and shared by every worktree.
        fs::write(repo.join("both"), "stashed\n").unwrap();
        git_in(&repo, &["stash", "push", "-q"]);
        // From a linked worktree, a commit ahead of the repository's HEAD.
        let from = add(&repo, "task", &root.join("app/task"), &root, On::New, false, None).unwrap();
        git_in(&from, &["commit", "-q", "--allow-empty", "-m", "three"]);
        let tip = |dir: &Path| git_out(dir, &["rev-parse", "HEAD"]).unwrap();
        let make = |branch: &str| {
            let path = root.join(format!("app/{branch}"));
            add(&repo, branch, &path, &root, On::New, false, Some((from.to_str().unwrap(), &[])))
        };
        // Clean: its HEAD, no commit of ours; its files only written again too.
        assert_eq!(tip(&make("clean").unwrap()), tip(&from));
        fs::write(from.join("staged"), "one\n").unwrap();
        let index = || fs::read(repo.join(".git/worktrees/task/index")).unwrap();
        let held = index();
        assert_eq!(tip(&make("touched").unwrap()), tip(&from));
        assert!(index() == held, "its index is not written");

        fs::write(from.join("staged"), "two\n").unwrap();
        fs::write(from.join("both"), "two\n").unwrap();
        fs::write(from.join("new"), "two\n").unwrap();
        git_in(&from, &["add", "staged", "both", "new"]);
        fs::write(from.join("both"), "three\n").unwrap();
        fs::write(from.join("unstaged"), "two\n").unwrap();
        fs::remove_file(from.join("gone")).unwrap();
        fs::write(from.join("untracked"), "x").unwrap();
        // Tracked no more, kept on disk; added, then deleted; to be added, by its name alone.
        git_in(&from, &["rm", "-q", "--cached", "secret"]);
        fs::write(from.join("secret"), "key\n").unwrap();
        fs::write(from.join("brief"), "x").unwrap();
        git_in(&from, &["add", "brief"]);
        fs::remove_file(from.join("brief")).unwrap();
        fs::write(from.join("meant"), "x").unwrap();
        git_in(&from, &["add", "-N", "meant"]);
        let state = |dir: &Path| {
            let asked: [&[&str]; 4] =
                [&["status", "--porcelain"], &["diff"], &["diff", "--cached"], &["stash", "list"]];
            asked.map(|args| git_out(dir, args).unwrap())
        };
        let (before, held) = (state(&from), index());
        // Nor does a hook of the user's run there.
        let hook = repo.join(".git/hooks/post-index-change");
        fs::create_dir_all(repo.join(".git/hooks")).unwrap();
        fs::write(&hook, "#!/bin/sh\ntouch hooked\n").unwrap();
        fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let made = make("dirty").unwrap();
        assert_eq!(untracked(&from), ["secret", "untracked"], "said to who works in it");
        fs::remove_file(&hook).unwrap();
        assert!(!from.join("hooked").exists(), "a hook ran");
        // `git worktree add` runs the user's hooks in the new one, as ever.
        let _ = fs::remove_file(made.join("hooked"));
        assert!(index() == held && state(&from) == before, "the checkout, its index and the stash list changed");
        let read = |file: &str| fs::read_to_string(made.join(file)).ok();
        let two = Some("two\n".to_string());
        assert_eq!([read("staged"), read("unstaged"), read("new")], [two.clone(), two.clone(), two]);
        assert_eq!(read("both"), Some("three\n".into()), "as it is on disk, not as staged");
        assert_eq!(["gone", "untracked", "secret", "brief"].map(read), [None, None, None, None]);
        assert_eq!(read("meant"), Some("x".into()), "git add -N tracks it");
        assert_eq!(git_out(&made, &["status", "--porcelain"]).unwrap(), "", "committed, nothing left over");
        assert_eq!(
            git_out(&made, &["log", "-1", "--format=%P %s"]).unwrap(),
            format!("{} Uncommitted work", tip(&from))
        );

        // A branch there already, and another repository's checkout: nothing made.
        assert_eq!(make("dirty").unwrap_err(), taken_said("dirty"));
        let other = scratch.join("other");
        repository(&other);
        let path = root.join("app/x");
        let err = add(&repo, "x", &path, &root, On::New, false, Some((other.to_str().unwrap(), &[]))).unwrap_err();
        assert!(err.contains("is no checkout of") && !path.exists(), "{err}");
        // A merge with conflicts: nothing made.
        git_in(&from, &["add", "."]);
        git_in(&from, &["commit", "-q", "-m", "four"]);
        git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "side"]);
        fs::write(repo.join("both"), "side\n").unwrap();
        git_in(&repo, &["commit", "-qam", "side"]);
        assert!(git_out(&from, &["merge", "-q", "main"]).is_err());
        let err = make("mid-merge").unwrap_err();
        assert!(err.ends_with("has conflicts to resolve") && !root.join("app/mid-merge").exists(), "{err}");
    }

    #[test]
    fn a_checkout_of_many_line_endings_git_warns_of_is_read_whole() {
        let scratch = Scratch::dir(&format!("ottospace-worktree-crlf-{}", std::process::id()));
        let (repo, root) = (scratch.join("app"), scratch.join("w"));
        repository(&repo);
        for (key, value) in [("user.name", "t"), ("user.email", "t@t"), ("core.autocrlf", "input")] {
            git_in(&repo, &["config", key, value]);
        }
        let write = |text: &str| (0..80).for_each(|n| fs::write(repo.join(format!("file-{n}")), text).unwrap());
        write("one\n");
        git_in(&repo, &["add", "."]);
        git_in(&repo, &["commit", "-q", "-m", "two"]);
        write("two\r\n");
        let made =
            add(&repo, "x", &root.join("app/x"), &root, On::New, false, Some((repo.to_str().unwrap(), &[]))).unwrap();
        assert_eq!(fs::read_to_string(made.join("file-79")).unwrap(), "two\n");
    }
}
