//! A checkout's work taken to go: as it is, in one commit over `HEAD`, and a pack of what the other side
//! lacks. The checkout is only read: its index, branch and files stay as they are.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_core::clone::GIT_PLACES;
use ottospace_core::paths::inside;
use ottospace_core::review::commit_id;
use ottospace_link::msg::{MAX_OFFER, MAX_PACK, PART};

use crate::Scratch;
use crate::disk::{open, real};
use crate::git::{ask, end, git, programs, run, said};
use crate::land::{known, whole};

/// The longest one git command may run: the user waits on it.
const WITHIN: Duration = Duration::from_secs(120);
/// Of the commits offered (`MAX_OFFER`), `HEAD`'s own line; the rest are the newest of its remotes' branches.
const LINE: usize = 200;
/// The most bytes of changed and new files, before they are packed.
const MOST_BYTES: u64 = 512 * 1024 * 1024;

/// A checkout as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// Everything that goes; `head` itself when nothing there is uncommitted.
    pub commit: String,
    pub head: String,
    /// Files changed or new since `head`.
    pub files: usize,
    /// Commits the other side may have too, newest first.
    pub offer: Vec<String>,
}

/// git in one checkout, each at most `within`.
struct Git<'a> {
    dir: &'a Path,
    /// A repository of ours over a job's files, and the filters its git runs none of (`give`). None: the
    /// user's own.
    ours: Option<(PathBuf, Vec<String>)>,
    within: Duration,
}

impl<'a> Git<'a> {
    fn of(dir: &'a Path, within: Duration) -> Self {
        Self { dir, ours: None, within }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = match &self.ours {
            Some((ours, off)) => {
                let mut command = git(self.dir, off);
                command.env("GIT_DIR", ours).env("GIT_WORK_TREE", self.dir);
                command
            }
            // As their own `git add` would run, what its environment sets too: only no hook or monitor.
            None => {
                let mut command = Command::new("git");
                command.arg("-C").arg(self.dir).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null());
                command.args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]);
                for name in GIT_PLACES {
                    command.env_remove(name);
                }
                command
            }
        };
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        command
    }

    fn ask(&self, args: &[&str]) -> Result<String, String> {
        run(self.command(args), None, self.within)
    }

    /// The commit it is at.
    fn head(&self) -> Option<String> {
        let within = self.within.min(Duration::from_secs(5));
        object(&run(self.command(&["rev-parse", "--verify", "HEAD"]), None, within).ok()?)
    }

    /// The folder git named: its line's end alone is not the name's.
    fn folder(&self, what: &[&str]) -> Result<PathBuf, String> {
        let said = self.ask(&[&["rev-parse", "--path-format=absolute"], what].concat())?;
        Ok(PathBuf::from(said.strip_suffix('\n').unwrap_or(&said)))
    }
}

/// An object's whole name, as git said it.
fn object(said: &str) -> Option<String> {
    Some(said.trim()).filter(|name| commit_id(name)).map(str::to_string)
}

/// The tree of the checkout's files as they are, by `git add <add>`: `--update` its tracked ones (`git
/// commit -a`'s), `--all` its new ones too, as git stores them (modes, links, submodules, filters). Built in a
/// copy of the index, so the index and refs are untouched; its blobs are written as `git add` writes them,
/// unreferenced until a commit, and git's own gc removes them. Each git at most `within`. `None`: no commit,
/// or git cannot say.
pub fn tree(checkout: &Path, add: &str, within: Duration) -> Option<String> {
    tree_with(checkout, add, &[], within)
}

/// `tree`, and the new files `with`, each by its path from the checkout's top.
pub fn tree_with(checkout: &Path, add: &str, with: &[String], within: Duration) -> Option<String> {
    let git = Git::of(checkout, within);
    git.head()?;
    let index = git.folder(&["--git-path", "index"]).ok()?;
    let scratch = Scratch::new("tree").ok()?;
    let copy = scratch.0.join("index");
    copied(&index, &copy)?;
    let tree = added(&git, &[add], Some(&copy))?;
    if with.is_empty() {
        return Some(tree);
    }
    let with: Vec<String> = with.iter().map(|path| format!(":(top,literal){path}")).collect();
    added(&git, &["--"].into_iter().chain(with.iter().map(String::as_str)).collect::<Vec<_>>(), Some(&copy))
}

/// The index at `from` in a new file, its time with it. `None`: none there, or not a plain file of a sane size.
fn copied(from: &Path, to: &Path) -> Option<()> {
    /// Past any real index (a million files is ~100 MB).
    const MAX_INDEX: u64 = 512 << 20;
    // A repository's own index could be a link to anything.
    let sane = |m: &std::fs::Metadata| m.is_file() && m.len() <= MAX_INDEX;
    std::fs::symlink_metadata(from).ok().filter(sane)?;
    let from = open(from, false).ok()?;
    // Asked of what is open: another may be in its place since.
    let meta = from.metadata().ok().filter(sane)?;
    let mut from = from.take(meta.len());
    let mut to = File::create(to).ok()?;
    std::io::copy(&mut from, &mut to).ok()?;
    // The index's own time: git rechecks entries as new as it (a same-size edit in the tick of a
    // commit); a copy timed now would hide that edit. Closed on return: git replaces it.
    to.set_modified(meta.modified().ok()?).ok()
}

/// The tree once `git add <add>` ran in `index` (none: the repository's own).
fn added(git: &Git, add: &[&str], index: Option<&Path>) -> Option<String> {
    let ask = |args: &[&str]| {
        // No warning a file (line endings); one whole index, in our folder.
        let mut command = git.command(&["-c", "core.safecrlf=false", "-c", "core.splitIndex=false"]);
        command.args(args);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        run(command, None, git.within).ok()
    };
    ask(&[&["add"], add].concat())?;
    object(&ask(&["write-tree"])?)
}

/// The tree of all its files, those in the submodules `links` never looked at.
fn past(git: &Git, links: &[String]) -> Option<String> {
    let links: Vec<String> = links.iter().map(|name| format!(":(top,exclude,literal){name}")).collect();
    let all: Vec<&str> = ["--all", "--", ":(top)"].into_iter().chain(links.iter().map(String::as_str)).collect();
    added(git, if links.is_empty() { &all[..1] } else { &all }, None)
}

/// `dir`'s checkout in one commit, made through an index of its own (`tree`).
pub fn snapshot(dir: &Path) -> Result<Snapshot, String> {
    let git = Git::of(dir, WITHIN);
    git.head().ok_or("its folder is not a git repository with a commit")?;
    let top = git.folder(&["--show-toplevel"])?;
    let git = Git { dir: &top, ..git };
    // Someone may commit there meanwhile: its commit's work is then not uncommitted. Read again.
    for _ in 0..3 {
        let head = git.head().ok_or("git could not say its commit")?;
        fits(&git)?;
        let tree = tree(&top, "--all", WITHIN).ok_or("git could not read its changes")?;
        // Asked after: a merge begun meanwhile too. The tree took a conflict's markers as its answer.
        if !git.ask(&["ls-files", "--unmerged"])?.is_empty() {
            return Err(UNMERGED.into());
        }
        if git.head().as_ref() != Some(&head) {
            continue;
        }
        let offer = offer(&git, &head)?;
        return over(&git, head, &tree, offer);
    }
    Err("it is being committed to: try again".into())
}

const UNMERGED: &str = "a merge there has conflicts: finish it first";

/// `tree` as a commit over `head`: `head` itself, if it is its tree.
fn over(git: &Git, head: String, tree: &str, offer: Vec<String>) -> Result<Snapshot, String> {
    let was = git.ask(&["rev-parse", &format!("{head}^{{tree}}")])?.trim().to_string();
    if tree == was {
        return Ok(Snapshot { commit: head.clone(), head, files: 0, offer });
    }
    let changed = git.ask(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", &was, tree])?;
    let files = changed.split('\0').filter(|name| !name.is_empty()).count();
    // The same files are the same commit: looked at again, nothing changed.
    let date = git.ask(&["rev-list", "-1", "--format=%ct", &head])?;
    let date = format!("{} +0000", date.lines().last().unwrap_or_default());
    let mut made = git.command(&["commit-tree", tree, "-p", &head, "-m", "Work in progress"]);
    // Never the user's name or address: it is no commit of theirs.
    for who in ["AUTHOR", "COMMITTER"] {
        made.env(format!("GIT_{who}_NAME"), "ottospace");
        made.env(format!("GIT_{who}_EMAIL"), "ottospace@localhost");
        made.env(format!("GIT_{who}_DATE"), &date);
    }
    let commit = run(made, None, WITHIN)?.trim().to_string();
    Ok(Snapshot { commit, head, files, offer })
}

fn absent(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// What a job's index may not say, read before any file is: a conflict; a change hidden from git; a submodule
/// checked out there, where `git add` runs git, whose own config may name a filter. Its submodules' names.
fn sound(git: &Git) -> Result<Vec<String>, String> {
    let all = git.ask(&["ls-files", "-z", "-v", "--stage"])?;
    if all.split('\0').filter_map(|line| line.split_once('\t')).any(|(said, _)| !said.ends_with(" 0")) {
        return Err(UNMERGED.into());
    }
    hidden(&all, &git.dir)?;
    let links =
        all.split('\0').filter_map(|line| line.split_once('\t')).filter(|(said, _)| said.starts_with("H 160000 "));
    Ok(links.map(|(_, name)| name.to_string()).collect())
}

/// Refused of an index's files (`ls-files -v --stage`): changes `git status` would not show, or only by a program.
pub(crate) fn hidden(all: &str, dir: &Path) -> Result<(), String> {
    // Only one surely not there passes, or its empty folder: git says nothing of files in one. A name not in
    // UTF-8 is not the one read here.
    let there = |name: &str| match std::fs::read_dir(dir.join(name)) {
        _ if name.contains(char::REPLACEMENT_CHARACTER) => true,
        Ok(mut files) => files.next().is_some(),
        Err(e) => !absent(&e),
    };
    // `H 100644 <object> 0\t<name>`: its tag in lower case is assume-unchanged, `S` skip-worktree.
    for (said, name) in all.split('\0').filter_map(|line| line.split_once('\t')) {
        // In conflict (not ` 0`): git shows it.
        if said.ends_with(" 0") && !said.starts_with("H ") {
            return Err(format!("{name} is marked there so that git does not see its changes"));
        }
        // In conflict too: `git status` runs in it, by its own config.
        if said.split(' ').nth(1) == Some("160000") && there(name) {
            return Err(format!("{name} is a submodule checked out there: its files would stay"));
        }
    }
    Ok(())
}

/// A file `work` changed that one of `filters` (`filter.<name>`, the job's config's) stores in another form (LFS,
/// git-crypt): none of them runs, so its own content would go.
fn filtered(git: &Git, work: &Snapshot, filters: &[String]) -> Result<(), String> {
    let changed = git.ask(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", &work.head, &work.commit])?;
    let asked = git.command(&["check-attr", "-z", "--stdin", "filter"]);
    let said = run(asked, Some(changed), WITHIN)?;
    let said: Vec<&str> = said.split('\0').collect();
    match said.chunks_exact(3).find(|by| filters.iter().any(|f| f.strip_prefix("filter.") == Some(by[2]))) {
        Some(by) => Err(format!("{} goes through the git filter {} there: push it from there", by[0], by[2])),
        None => Ok(()),
    }
}

/// Refused before git reads them: files too large to go, and a repository inside it that it does not track,
/// whose files git would leave out.
fn fits(git: &Git) -> Result<(), String> {
    let mut list = git.command(&["ls-files", "-z", "--modified", "--others", "--exclude-standard"]);
    list.env("LC_ALL", "C");
    let listed = said(list, None, git.within);
    let (names, warned) = listed.map_err(|_| "its changed files are too many, or could not be listed")?;
    // git only warns, and goes on without what is in it.
    if let Some(line) = warned.lines().find(|line| line.contains("could not open directory")) {
        return Err(line.trim_start_matches("warning: ").to_string());
    }
    let (mut all, mut most) = (0, (0, ""));
    for name in names.split('\0').filter(|name| !name.is_empty()) {
        // git lists only such a folder whole; one in a tracked file's place, by that file's name.
        if name.ends_with('/') || git.dir.join(name).join(".git").symlink_metadata().is_ok() {
            return Err(format!("{name} is a repository of its own, whose files would stay: ignore or move it first"));
        }
        let size = match std::fs::symlink_metadata(git.dir.join(name)) {
            Ok(meta) => meta.len(),
            // Not the name git read: how large it is cannot be said.
            Err(_) if name.contains(char::REPLACEMENT_CHARACTER) => return Err(format!("{name} is not a UTF-8 name")),
            Err(e) if absent(&e) => 0,
            Err(e) => return Err(format!("{name}: {e}")),
        };
        all += size;
        most = most.max((size, name));
    }
    match all > MOST_BYTES {
        true => Err(format!("its changed files are over 512 MB ({} is the largest)", most.1)),
        false => Ok(()),
    }
}

/// Refused once read: the files `work` changed are too large to go.
fn small(git: &Git, work: &Snapshot) -> Result<(), String> {
    let changed = git.ask(&["diff-tree", "-r", "--no-renames", "--no-abbrev", &work.head, &work.commit])?;
    // `:100644 100644 <old> <new> M<tab>name`.
    let new = changed.lines().filter_map(|line| line.split(' ').nth(3)).collect::<Vec<_>>().join("\n");
    let sizes = run(git.command(&["cat-file", "--batch-check=%(objectsize)"]), Some(new + "\n"), WITHIN)?;
    // One removed, or a submodule's, is `missing`.
    match sizes.lines().filter_map(|size| size.parse::<u64>().ok()).sum::<u64>() > MOST_BYTES {
        true => Err("its changed files are over 512 MB".into()),
        false => Ok(()),
    }
}

/// The commits the other side may have: its line's, then its remotes' branches'. One named twice does no harm.
fn offer(git: &Git, head: &str) -> Result<Vec<String>, String> {
    let line = git.ask(&["rev-list", "--first-parent", &format!("--max-count={LINE}"), head])?;
    let count = format!("--count={}", MAX_OFFER - LINE);
    let theirs = git.ask(&[
        "for-each-ref",
        "--sort=-committerdate",
        &count,
        "--format=%(objecttype) %(objectname)",
        "refs/remotes",
    ])?;
    Ok(line.lines().chain(theirs.lines().filter_map(|l| l.strip_prefix("commit "))).map(String::from).collect())
}

/// The commits the checkout at `dir` may have in common with the other side: what a `Fetch` names.
pub fn commits(dir: &Path) -> Result<Vec<String>, String> {
    let git = Git::of(dir, WITHIN);
    let head = git.head().ok_or("its folder is not a git repository with a commit")?;
    offer(&git, &head)
}

/// What the other side lacks, packed, and how many of its commits that is. `has`: its answer to
/// `offer`: untrusted, so only what was offered counts.
pub fn pack(dir: &Path, work: &Snapshot, has: &[String]) -> Result<(Vec<u8>, usize), String> {
    packed(&Git::of(dir, WITHIN), work, has)
}

fn packed(git: &Git, work: &Snapshot, has: &[String]) -> Result<(Vec<u8>, usize), String> {
    let has: Vec<&String> = work.offer.iter().filter(|commit| has.contains(commit)).collect();
    if has.is_empty() {
        return Err("the repository there has none of this one's recent commits: update it there first".into());
    }
    let mut count = git.command(&["rev-list", "--count", &work.head, "--not"]);
    count.args(&has);
    let commits = run(count, None, WITHIN)?.trim().parse().map_err(|_| "git counted no commits")?;
    let scratch = Scratch::new("pack")?;
    let at = scratch.0.join("pack");
    let (asked, wrote) = (scratch.0.join("asked"), |e: std::io::Error| format!("its pack: {e}"));
    let not = has.iter().map(|commit| format!("^{commit}\n")).collect::<String>();
    std::fs::write(&asked, format!("{}\n{not}", work.commit)).map_err(wrote)?;
    let mut packs = git.command(&["pack-objects", "--revs", "--thin", "--delta-base-offset", "--stdout", "--quiet"]);
    packs.stdin(File::open(&asked).map_err(wrote)?);
    packs.stdout(File::create(&at).map_err(wrote)?).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut packs, 0);
    let mut child = packs.spawn().map_err(|e| format!("git: {e}"))?;
    let (start, size) = (Instant::now(), || std::fs::metadata(&at).map_or(0, |m| m.len()));
    let ok = loop {
        let late = start.elapsed() > WITHIN;
        if late || size() > MAX_PACK {
            end(&mut child);
            return Err(if late { "git took longer than 2 minutes".into() } else { too_large() });
        }
        match child.try_wait().map_err(|e| format!("git: {e}"))? {
            Some(status) => break status.success(),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !ok {
        return Err("git could not pack it".into());
    }
    let mut bytes = Vec::new();
    File::open(&at).map_err(wrote)?.take(MAX_PACK + 1).read_to_end(&mut bytes).map_err(wrote)?;
    match bytes.len() as u64 > MAX_PACK {
        true => Err(too_large()),
        false => Ok((bytes, commits)),
    }
}

fn too_large() -> String {
    "its work is over 64 MB: push its branch, or update the other side's repository first".into()
}

/// A job's work given back: `cwd`'s checkout, and a pack of what is past `commits`, those the main has. `cwd` is
/// `folder` (canonical), the shared one, or a worktree of its repository in it. What the job left in its `.git`
/// is not trusted: its files are read by a repository of ours (`ours`), gone when this returns.
pub fn give(folder: &Path, cwd: &Path, commits: &[String]) -> Result<(Snapshot, Vec<u8>, usize), String> {
    whole(folder)?;
    // These run nothing its config names.
    let at =
        |what| ask(cwd, &["rev-parse", "--path-format=absolute", what]).ok().and_then(|path| real(Path::new(&path)));
    let here = cwd.to_str().map(str::to_string);
    let git_dir = real(&folder.join(".git"));
    // Itself, not a link to another checkout.
    if here.is_none() || real(cwd) != here || at("--show-toplevel") != here || at("--git-common-dir") != git_dir {
        return Err("its worktree there is gone, or not that repository's any more".into());
    }
    if ask(cwd, &["config", "--type=bool", "--get", "core.sparseCheckout"]).is_ok_and(|on| on == "true") {
        return Err("it is a sparse checkout there".into());
    }
    let git_dir = folder.join(".git");
    plain(&git_dir.join("objects"))?;
    let head = object(&ask(cwd, &["rev-parse", "--verify", "HEAD"])?).ok_or("git could not say its commit")?;
    let filters = programs(cwd, WITHIN)?;
    let known = known(folder, commits)?;
    if known.is_empty() {
        return Err("the repository here has none of its commits: update it first".into());
    }
    let scratch = Scratch::new("give")?;
    let git = ours(&scratch.0, &git_dir, cwd, &head)?;
    // Its agent may still run: a submodule checked out from here on is never looked in.
    let links = sound(&git)?;
    fits(&git)?;
    let tree = past(&git, &links).ok_or("git could not read its changes")?;
    let work = over(&git, head, &tree, known)?;
    // Said again of what was read: a file may have grown since, or a filter been set.
    small(&git, &work)?;
    filtered(&git, &work, &filters)?;
    filtered(&git, &work, &programs(cwd, WITHIN)?)?;
    reaches(&git, &work)?;
    let (pack, commits) = packed(&git, &work, &work.offer)?;
    Ok((work, pack, commits))
}

/// The commit `head`, a job's, left its repository's default branch at: what its change is told from. None: not said.
pub fn base(cwd: &Path, head: &str) -> Option<String> {
    let from = |base: &str| object(&ask(cwd, &["merge-base", base, head]).ok()?);
    ottospace_core::review::bases(None).iter().find_map(|base| from(base))
}

/// Whether its history goes back to commits the main has: a shallow one may end before, and would not land.
fn reaches(git: &Git, work: &Snapshot) -> Result<(), String> {
    let Some((ours, _)) = &git.ours else { return Ok(()) };
    let Ok(ends) = std::fs::read_to_string(ours.join("shallow")) else { return Ok(()) };
    let mut past = git.command(&["rev-list", &work.head, "--not"]);
    past.args(&work.offer);
    let ends: Vec<&str> = ends.lines().collect();
    match run(past, None, WITHIN)?.lines().any(|commit| ends.contains(&commit)) {
        true => Err("its history there is cut short (a shallow clone): fetch the rest there first".into()),
        false => Ok(()),
    }
}

/// A repository of ours in `at` over `cwd`'s files, reading `git_dir`'s objects and writing its own: none of the
/// job's config, hooks, filters or refs. Its index is a copy: a file the job did not touch is not read again, so
/// what a filter stored stays as it was stored.
fn ours<'a>(at: &Path, git_dir: &Path, cwd: &'a Path, head: &str) -> Result<Git<'a>, String> {
    let wrote = |e: std::io::Error| format!("its snapshot: {e}");
    let format = if head.len() == 64 { "--object-format=sha256" } else { "--object-format=sha1" };
    ask(at, &["init", "-q", "--template=", format])?;
    let dir = at.join(".git");
    let objects = git_dir.join("objects");
    let objects = objects.to_str().filter(|path| !path.contains('\n')).ok_or("its folder's name is not plain")?;
    let objects = if cfg!(windows) { objects.replace('\\', "/") } else { objects.to_string() };
    std::fs::create_dir_all(dir.join("objects/info")).map_err(wrote)?;
    std::fs::write(dir.join("objects/info/alternates"), objects + "\n").map_err(wrote)?;
    let index = PathBuf::from(ask(cwd, &["rev-parse", "--path-format=absolute", "--git-path", "index"])?);
    // Its worktree's own, in that repository.
    let within = index.parent().and_then(real).zip(real(git_dir)).is_some_and(|(at, git)| inside(&git, &at));
    if !within || copied(&index, &dir.join("index")).is_none() {
        return Err("its git index there could not be read".into());
    }
    // Where its history ends, what it leaves out, what a filter stores: data, the size of a sane one. Not read: nothing goes, or an
    // ignored file could.
    std::fs::create_dir_all(dir.join("info")).map_err(wrote)?;
    for name in ["shallow", "info/exclude", "info/attributes"] {
        let from = git_dir.join(name);
        let Ok(meta) = from.symlink_metadata() else { continue };
        // Patterns may be a link to the user's own; git says a bad line of `shallow` aloud, so never another file's.
        let meta = if name == "shallow" { Ok(meta) } else { std::fs::metadata(&from) };
        let sane = |m: &std::fs::Metadata| m.is_file() && m.len() <= 1 << 20;
        let file = meta.is_ok_and(|m| sane(&m)).then(|| open(&from, name != "shallow").ok()).flatten();
        // Asked of what is open: another may be in its place since.
        let Some(file) = file.filter(|file| file.metadata().is_ok_and(|m| sane(&m))) else {
            return Err(format!("its .git/{name} there could not be read"));
        };
        std::io::copy(&mut file.take(1 << 20), &mut File::create(dir.join(name)).map_err(wrote)?).map_err(wrote)?;
    }
    // How its files are read: each a word or a file's name, naming no program.
    for key in [
        "core.autocrlf",
        "core.eol",
        "core.fileMode",
        "core.symlinks",
        "core.ignoreCase",
        "core.longpaths",
        "core.excludesFile",
        "core.attributesFile",
    ] {
        // To its end: a file's name may end in a space.
        let mut get = crate::git::git(cwd, &[]);
        get.args(["config", "-z", "--get", key]);
        if let Ok(value) = run(get, None, WITHIN) {
            ask(at, &["config", key, value.trim_end_matches('\0')])?;
        }
    }
    // Its cache of what is new could leave a file out.
    ask(at, &["config", "core.untrackedCache", "false"])?;
    let mut git = Git::of(cwd, WITHIN);
    git.ours = Some((dir, programs(at, WITHIN)?));
    Ok(git)
}

/// Whether the objects at `at` are all in there: none borrowed from another repository.
fn plain(at: &Path) -> Result<(), String> {
    const BORROWED: &str = "that repository there borrows another's objects";
    let read = |e: std::io::Error| format!("its objects: {e}");
    if !at.symlink_metadata().map_err(read)?.is_dir() {
        return Err(BORROWED.into());
    }
    if ["info/alternates", "info/http-alternates"].iter().any(|name| at.join(name).symlink_metadata().is_ok()) {
        return Err(BORROWED.into());
    }
    let mut dirs = vec![at.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).map_err(read)? {
            let entry = entry.map_err(read)?;
            let kind = entry.file_type().map_err(read)?;
            match kind.is_dir() {
                true => dirs.push(entry.path()),
                false if kind.is_file() => {}
                false => return Err(BORROWED.into()),
            }
        }
    }
    Ok(())
}

/// Part `n` of `pack` as it goes, base64, and whether it is the last.
pub fn part(pack: &[u8], n: u32) -> (String, bool) {
    let from = (n as usize).saturating_mul(PART).min(pack.len());
    let to = from.saturating_add(PART).min(pack.len());
    (STANDARD.encode(&pack[from..to]), to == pack.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let mut git = super::git(dir, &[]);
        git.args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args);
        run(git, None, WITHIN).unwrap().trim().to_string()
    }

    fn repo() -> (Scratch, PathBuf) {
        let scratch = Scratch::new("take").unwrap();
        let app = scratch.0.join("app");
        std::fs::create_dir(&app).unwrap();
        git(&app, &["init", "-q"]);
        std::fs::write(app.join("a"), "a\n").unwrap();
        std::fs::write(app.join(".gitignore"), ".env\n").unwrap();
        git(&app, &["add", "-A"]);
        git(&app, &["commit", "-q", "-m", "one"]);
        (scratch, app)
    }

    /// The user's filters run, as in their own `git add`. A job's config starts no program: no filter, no hook
    /// (git 2.54 runs those its config names), and none of a submodule's.
    #[test]
    fn a_jobs_config_starts_no_program() {
        let (scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        let base = [git(&app, &["rev-parse", "HEAD"])];
        let ran = scratch.0.join("ran");
        let touch = format!("touch '{}'", ran.display());
        git(&app, &["config", "filter.up.clean", "tr a-z A-Z"]);
        std::fs::write(app.join(".gitattributes"), "*.txt filter=up\n").unwrap();
        std::fs::write(app.join("b.txt"), "made up\n").unwrap();
        let work = snapshot(&app).unwrap();
        assert_eq!(git(&app, &["show", &format!("{}:b.txt", work.commit)]), "MADE UP");
        git(&app, &["config", "filter.up.clean", &format!("{touch}; cat")]);
        for event in ["post-index-change", "reference-transaction"] {
            git(&app, &["config", "--add", "hook.x.event", event]);
        }
        git(&app, &["config", "hook.x.command", &touch]);
        let _ = std::fs::remove_file(&ran);
        assert!(give(&app, &app, &base).unwrap_err().contains("filter up"));
        std::fs::remove_file(app.join("b.txt")).unwrap();
        assert_eq!(give(&app, &app, &base).unwrap().0.files, 1);
        assert!(!ran.exists(), "a program of its config ran");
        // A submodule's own config may name one: git would run in it.
        git(&app, &["config", "--remove-section", "hook.x"]);
        git(&app, &["init", "-q", "sub"]);
        git(&app.join("sub"), &["commit", "-q", "--allow-empty", "-m", "sub"]);
        git(&app, &["add", "sub"]);
        assert!(give(&app, &app, &base).unwrap_err().contains("submodule"));
        // One checked out once that was asked, by an agent still at work: never looked in.
        let sub = app.join("sub");
        std::fs::write(sub.join(".gitattributes"), "* filter=up\n").unwrap();
        std::fs::write(sub.join("c"), "c\n").unwrap();
        git(&sub, &["add", "."]);
        git(&sub, &["commit", "-q", "-m", "c"]);
        git(&sub, &["config", "filter.up.clean", &format!("{touch}; cat")]);
        git(&app, &["add", "sub"]);
        std::fs::rename(&sub, scratch.0.join("sub")).unwrap();
        let (kept, head) = (Scratch::new("race").unwrap(), base[0].clone());
        let ours = ours(&kept.0, &app.join(".git"), &app, &head).unwrap();
        let links = sound(&ours).unwrap();
        assert_eq!(links, ["sub"]);
        std::fs::rename(scratch.0.join("sub"), &sub).unwrap();
        std::fs::write(sub.join("c"), "d\n").unwrap();
        let _ = std::fs::remove_file(&ran);
        past(&ours, &links).unwrap();
        assert!(!ran.exists(), "git ran in the submodule");
        past(&ours, &[]).unwrap();
        assert!(ran.exists(), "it would have");
        // Named in the index alone, not in UTF-8: its folder cannot be looked for.
        git(&app, &["rm", "-q", "-f", "--cached", "sub"]);
        std::fs::remove_dir_all(app.join("sub")).unwrap();
        let (odd, link) = (super::git(&app, &[]), format!("160000 {}\t\"s\\377b\"\n", base[0]));
        let mut odd = odd;
        odd.args(["update-index", "--index-info"]);
        run(odd, Some(link), WITHIN).unwrap();
        git(&app, &["commit", "-q", "-m", "odd"]);
        assert!(give(&app, &app, &base).unwrap_err().contains("submodule"));
    }

    /// What the job's index or excludes would hide goes; objects of another repository never do.
    #[test]
    fn a_job_hides_no_change_and_lends_no_other_repository() {
        let (scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        let base = [git(&app, &["rev-parse", "HEAD"])];
        std::fs::write(app.join("a"), "hidden\n").unwrap();
        for (hide, show) in [("--assume-unchanged", "--no-assume-unchanged"), ("--skip-worktree", "--no-skip-worktree")]
        {
            git(&app, &["update-index", hide, "a"]);
            assert!(give(&app, &app, &base).unwrap_err().contains("a is marked"));
            git(&app, &["update-index", show, "a"]);
        }
        std::fs::write(app.join(".env"), "made up\n").unwrap();
        std::fs::write(app.join("own"), "excluded\n").unwrap();
        std::fs::write(app.join(".git/info/exclude"), "own\n").unwrap();
        let objects = || git(&app, &["count-objects", "-v"]);
        let before = objects();
        let (work, pack, _) = give(&app, &app, &base).unwrap();
        assert_eq!((work.files, objects()), (1, before), "nothing of it is left there");
        git(&app, &["add", "-f", ".env"]);
        assert_eq!(give(&app, &app, &base).unwrap().0.files, 2, "ignored, but added");
        // Whole here: a clone takes it.
        git(&scratch.0, &["clone", "-q", app.to_str().unwrap(), "here"]);
        let here = scratch.0.join("here");
        let at = scratch.0.join("pack");
        std::fs::write(&at, &pack).unwrap();
        let mut index = super::git(&here, &[]);
        index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).stdin(File::open(&at).unwrap());
        run(index, None, WITHIN).unwrap();
        assert_eq!(git(&here, &["show", &format!("{}:a", work.commit)]), "hidden");
        let lent = app.join(".git/objects/info/alternates");
        std::fs::create_dir_all(lent.parent().unwrap()).unwrap();
        std::fs::write(&lent, format!("{}\n", here.join(".git/objects").display())).unwrap();
        assert!(give(&app, &app, &base).unwrap_err().contains("borrows"));
        std::fs::remove_file(&lent).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(here.join(".git/objects/pack"), app.join(".git/objects/zz")).unwrap();
            assert!(give(&app, &app, &base).unwrap_err().contains("borrows"));
            std::fs::remove_file(app.join(".git/objects/zz")).unwrap();
            // The whole store in another's, in the shared folder too.
            std::fs::rename(app.join(".git/objects"), app.join("store")).unwrap();
            std::os::unix::fs::symlink(app.join("store"), app.join(".git/objects")).unwrap();
            assert!(give(&app, &app, &base).unwrap_err().contains("borrows"));
        }
    }

    /// A file a filter stores in another form (LFS, git-crypt): untouched, it stays as stored; changed, the work
    /// does not go, or its plain content would.
    #[test]
    fn a_filtered_file_never_goes_in_its_plain_form() {
        let (_scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        git(&app, &["config", "filter.up.clean", "tr a-z A-Z"]);
        std::fs::write(app.join(".gitattributes"), "*.txt filter=up\n").unwrap();
        std::fs::write(app.join("b.txt"), "secret\n").unwrap();
        git(&app, &["add", "-A"]);
        git(&app, &["commit", "-q", "-m", "two"]);
        // Its index is newer than the file, as after any while.
        std::thread::sleep(Duration::from_millis(1100));
        git(&app, &["update-index", "--refresh"]);
        git(&app, &["read-tree", "HEAD"]);
        git(&app, &["update-index", "--refresh"]);
        let base = [git(&app, &["rev-parse", "HEAD"])];
        std::fs::write(app.join("a"), "changed\n").unwrap();
        let (work, ..) = give(&app, &app, &base).unwrap();
        assert_eq!(work.files, 1);
        std::fs::write(app.join("b.txt"), "another secret\n").unwrap();
        let plain = || give(&app, &app, &base).unwrap_err().contains("b.txt goes through the git filter up");
        assert!(plain());
        // Said outside the tree: in its `.git`, or a file its config names.
        git(&app, &["rm", "-q", "-f", ".gitattributes"]);
        assert!(give(&app, &app, &base).is_ok());
        std::fs::create_dir_all(app.join(".git/info")).unwrap();
        std::fs::write(app.join(".git/info/attributes"), "*.txt filter=up\n").unwrap();
        assert!(plain());
        std::fs::rename(app.join(".git/info/attributes"), app.join(".git/mine")).unwrap();
        git(&app, &["config", "core.attributesFile", app.join(".git/mine").to_str().unwrap()]);
        assert!(plain());
    }

    /// Too large is said before a byte of it is stored; staged replacements, and a folder now a link, all go.
    #[test]
    fn a_job_may_replace_a_file_by_a_folder_and_grows_none_past_the_most() {
        let (_scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        std::fs::create_dir(app.join("d")).unwrap();
        std::fs::write(app.join("d/x"), "x\n").unwrap();
        git(&app, &["add", "-A"]);
        git(&app, &["commit", "-q", "-m", "two"]);
        let base = [git(&app, &["rev-parse", "HEAD"])];
        std::fs::remove_file(app.join("a")).unwrap();
        std::fs::create_dir(app.join("a")).unwrap();
        std::fs::write(app.join("a/readme"), "r\n").unwrap();
        git(&app, &["add", "-A"]);
        #[cfg(unix)]
        {
            std::fs::remove_dir_all(app.join("d")).unwrap();
            std::os::unix::fs::symlink("a", app.join("d")).unwrap();
        }
        let (work, ..) = give(&app, &app, &base).unwrap();
        assert_eq!(work.files, if cfg!(unix) { 4 } else { 2 });
        // Sparse: no disk is used.
        File::options().write(true).open(app.join(".gitignore")).unwrap().set_len(MOST_BYTES + 1).unwrap();
        assert!(give(&app, &app, &base).unwrap_err().contains("over 512 MB"));
    }

    /// Files git would leave out with a warning, or none: the work does not go without them.
    #[test]
    fn a_job_leaves_no_file_behind_unsaid() {
        let (_scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        let base = [git(&app, &["rev-parse", "HEAD"])];
        // A submodule never checked out: its empty folder is fine, a file in it is not.
        git(&app, &["update-index", "--add", "--cacheinfo", &format!("160000,{},sub", base[0])]);
        std::fs::create_dir(app.join("sub")).unwrap();
        assert!(give(&app, &app, &base).is_ok());
        std::fs::write(app.join("sub/x"), "x\n").unwrap();
        assert!(give(&app, &app, &base).unwrap_err().contains("sub is a submodule"));
        std::fs::remove_dir_all(app.join("sub")).unwrap();
        git(&app, &["update-index", "--force-remove", "sub"]);
        // A repository in a tracked file's place.
        std::fs::remove_file(app.join("a")).unwrap();
        git(&app, &["init", "-q", "a"]);
        git(&app.join("a"), &["commit", "-q", "--allow-empty", "-m", "a"]);
        assert!(give(&app, &app, &base).unwrap_err().contains("a is a repository of its own"));
        std::fs::remove_dir_all(app.join("a")).unwrap();
        assert!(give(&app, &app, &base).is_ok());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir(app.join("data")).unwrap();
            std::fs::write(app.join("data/x"), "x\n").unwrap();
            let mode = |mode| std::fs::set_permissions(app.join("data"), PermissionsExt::from_mode(mode)).unwrap();
            mode(0o000);
            // Root reads it all the same.
            let unread = std::fs::read_dir(app.join("data")).is_err();
            let why = give(&app, &app, &base).err().unwrap_or_default();
            mode(0o700);
            assert!(!unread || why.contains("data"), "{why}");
        }
    }

    /// Excludes it cannot read, or a history that ends short of the main's: nothing goes.
    #[test]
    fn a_job_gives_nothing_it_cannot_say_whole() {
        let (_scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        let base = [git(&app, &["rev-parse", "HEAD"])];
        std::fs::write(app.join("own"), "x\n").unwrap();
        let mine = if cfg!(windows) { ".git/mine" } else { ".git/mine " };
        std::fs::write(app.join(mine), "own\n").unwrap();
        git(&app, &["config", "core.excludesFile", app.join(mine).to_str().unwrap()]);
        assert_eq!(give(&app, &app, &base).unwrap().0.files, 0, "its own excludes file");
        let _ = std::fs::remove_file(app.join(".git/info/exclude"));
        std::fs::create_dir_all(app.join(".git/info/exclude")).unwrap();
        assert!(give(&app, &app, &base).unwrap_err().contains("info/exclude"));
        std::fs::remove_dir(app.join(".git/info/exclude")).unwrap();
        for n in ["two", "three"] {
            git(&app, &["commit", "-q", "--allow-empty", "-m", n]);
        }
        std::fs::write(app.join(".git/shallow"), git(&app, &["rev-parse", "HEAD"]) + "\n").unwrap();
        assert!(give(&app, &app, &base).unwrap_err().contains("cut short"));
        #[cfg(unix)]
        {
            std::fs::rename(app.join(".git/shallow"), app.join(".git/other")).unwrap();
            std::os::unix::fs::symlink("other", app.join(".git/shallow")).unwrap();
            assert!(give(&app, &app, &base).unwrap_err().contains(".git/shallow"));
        }
    }

    /// A job's worktree comes back with what the main lacks; one that leads to another repository gives nothing.
    #[test]
    fn a_job_gives_its_own_worktree_alone() {
        let (scratch, app) = repo();
        let app = PathBuf::from(real(&app).unwrap());
        let base = git(&app, &["rev-parse", "HEAD"]);
        // By parts, as `Job::cwd`: `give` compares it as text, and Windows' canonical path has no `/`.
        let job = app.join(".ottospace").join("worktrees").join("fix");
        git(&app, &["worktree", "add", "-q", "-b", "fix", job.to_str().unwrap()]);
        std::fs::write(job.join("b"), "b\n").unwrap();
        git(&job, &["add", "b"]);
        git(&job, &["commit", "-q", "-m", "two"]);
        std::fs::write(job.join("new"), "new\n").unwrap();
        let (work, _, commits) = give(&app, &job, &["0".repeat(40), base.clone()]).unwrap();
        assert_eq!((commits, work.files, &work.head), (1, 1, &git(&job, &["rev-parse", "HEAD"])));
        assert_ne!(work.commit, work.head);
        assert!(give(&app, &job, &["0".repeat(40)]).unwrap_err().contains("none of its commits"));
        // A link in its place, to the user's own checkout.
        #[cfg(unix)]
        {
            let link = app.join(".ottospace/worktrees/link");
            std::os::unix::fs::symlink(&app, &link).unwrap();
            assert!(give(&app, &link, std::slice::from_ref(&base)).unwrap_err().contains("is gone"));
        }
        git(&job, &["sparse-checkout", "set", "none"]);
        assert!(give(&app, &job, std::slice::from_ref(&base)).unwrap_err().contains("sparse"));
        // Another repository of the user's, named by the worktree's own `.git`.
        let other = scratch.0.join("other");
        git(&scratch.0, &["clone", "-q", app.to_str().unwrap(), "other"]);
        std::fs::write(job.join(".git"), format!("gitdir: {}\n", other.join(".git").display())).unwrap();
        assert!(give(&app, &job, std::slice::from_ref(&base)).unwrap_err().contains("not that repository's"));
        assert!(give(&app, &other, &[base]).is_err(), "outside the shared folder");
    }

    /// The whole checkout goes, and the user's index, branch and files are as they were.
    #[test]
    fn a_snapshot_is_the_checkout_as_it_is_and_changes_nothing_of_it() {
        let (_scratch, app) = repo();
        let clean = snapshot(&app).unwrap();
        assert_eq!((&clean.commit, clean.files), (&clean.head, 0));
        std::fs::write(app.join("a"), "changed\n").unwrap();
        std::fs::write(app.join("new"), "new\n").unwrap();
        std::fs::write(app.join("staged"), "staged\n").unwrap();
        std::fs::write(app.join(".env"), "made up\n").unwrap();
        git(&app, &["add", "staged"]);
        let before = (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"]));
        let work = snapshot(&app).unwrap();
        assert_eq!((&work.head, work.files), (&clean.head, 3));
        assert_eq!(git(&app, &["ls-tree", "-r", "--name-only", &work.commit]), ".gitignore\na\nnew\nstaged");
        assert_eq!(git(&app, &["show", &format!("{}:a", work.commit)]), "changed");
        assert_eq!(
            git(&app, &["show", "-s", "--format=%an %ae %P", &work.commit]).split(' ').next(),
            Some("ottospace")
        );
        assert_eq!(before, (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"])));
        // git's clock is in seconds.
        std::thread::sleep(Duration::from_millis(1_100));
        assert_eq!(snapshot(&app).unwrap().commit, work.commit, "the same files, the same commit");
    }

    /// Only what is past the worker's commits goes; a repository with none of them takes nothing.
    #[test]
    fn a_pack_holds_what_the_worker_lacks_and_lands_in_its_clone() {
        let (scratch, app) = repo();
        let there = scratch.0.join("there");
        git(&scratch.0, &["clone", "-q", "app", "there"]);
        std::fs::write(app.join("b"), "b\n").unwrap();
        git(&app, &["add", "b"]);
        git(&app, &["commit", "-q", "-m", "two"]);
        std::fs::write(app.join("c"), "c\n").unwrap();
        let work = snapshot(&app).unwrap();
        assert_eq!(work.offer.len(), 2);
        assert!(pack(&app, &work, &["0".repeat(40)]).is_err(), "never offered");
        let has = vec![git(&there, &["rev-parse", "HEAD"])];
        let (bytes, commits) = pack(&app, &work, &has).unwrap();
        assert_eq!(commits, 1);
        let at = scratch.0.join("sent");
        std::fs::write(&at, bytes).unwrap();
        let mut index = super::git(&there, &[]);
        index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).stdin(std::fs::File::open(&at).unwrap());
        assert!(index.output().unwrap().status.success());
        assert_eq!(git(&there, &["show", &format!("{}:c", work.commit)]), "c");
        // Nothing past it: still a pack git takes.
        git(&app, &["clean", "-fdq"]);
        let same = snapshot(&app).unwrap();
        assert_eq!(pack(&app, &same, std::slice::from_ref(&same.head)).unwrap().1, 0);
    }

    #[test]
    fn an_unfinished_merge_and_a_folder_with_no_commit_do_not_go() {
        let (scratch, app) = repo();
        git(&app, &["checkout", "-q", "-b", "other"]);
        std::fs::write(app.join("a"), "theirs\n").unwrap();
        git(&app, &["commit", "-qam", "theirs"]);
        git(&app, &["checkout", "-q", "-"]);
        std::fs::write(app.join("a"), "ours\n").unwrap();
        git(&app, &["commit", "-qam", "ours"]);
        let mut merge = super::git(&app, &[]);
        // A name, or a machine with none fails before the conflict.
        merge.args(["-c", "user.name=t", "-c", "user.email=t@example.com", "merge", "-q", "other"]);
        assert!(!merge.output().unwrap().status.success());
        assert!(snapshot(&app).unwrap_err().contains("conflicts"));
        // A repository inside it: git would take its commit alone.
        git(&app, &["merge", "--abort"]);
        let inner = app.join("inner");
        std::fs::create_dir(&inner).unwrap();
        git(&inner, &["init", "-q"]);
        std::fs::write(inner.join("x"), "x\n").unwrap();
        git(&inner, &["add", "x"]);
        git(&inner, &["commit", "-q", "-m", "x"]);
        assert!(snapshot(&app).unwrap_err().contains("inner/"));
        let empty = scratch.0.join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(snapshot(&empty).is_err());
    }
}
