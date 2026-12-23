//! A checkout's work taken to go: as it is, in one commit over `HEAD`, and a pack of what the other side
//! lacks. The checkout is only read: its index, branch and files stay as they are.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_link::msg::{MAX_OFFER, MAX_PACK, PART};

use crate::Scratch;
use crate::git::{WITHIN, end, filters, git, run, run_for};

/// Of the commits offered (`MAX_OFFER`), `HEAD`'s own line; the rest are the newest of its remotes' branches.
const LINE: usize = 200;
/// The most bytes of changed and new files, before they are packed.
const MOST_BYTES: u64 = 512 * 1024 * 1024;

/// Whose checkout it is: which programs its config names may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// The user's: their filters, as in their own `git add` (LFS keeps its pointers).
    User,
    /// A job's: none.
    Job,
}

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

/// git in one checkout, as `Whose` lets it run.
struct Git<'a> {
    dir: &'a Path,
    whose: Whose,
    off: Vec<String>,
}

impl<'a> Git<'a> {
    fn of(dir: &'a Path, whose: Whose) -> Result<Self, String> {
        let off = if whose == Whose::Job { filters(dir)? } else { Vec::new() };
        Ok(Self { dir, whose, off })
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = git(self.dir, &self.off);
        if self.whose == Whose::User {
            // A partial clone of theirs may fetch what it lacks.
            command.env_remove("GIT_NO_LAZY_FETCH");
        }
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        command
    }

    fn ask(&self, args: &[&str]) -> Result<String, String> {
        run(self.command(args), Stdio::null(), None)
    }

    /// The commit it is at.
    fn head(&self) -> Option<String> {
        hex(&self.ask(&["rev-parse", "--verify", "HEAD"]).ok()?)
    }
}

/// An object's whole name: 40 or 64 hex digits.
fn hex(said: &str) -> Option<String> {
    let name = said.trim();
    (matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit())).then(|| name.to_string())
}

/// The tree of the checkout's files as they are, by `git add <add>`: `--update` its tracked ones (`git
/// commit -a`'s), `--all` its new ones too, as git stores them (modes, links, submodules, filters). Built in a
/// copy of the index, so the index and refs are untouched; its blobs are written as `git add` writes them,
/// unreferenced until a commit, and git's own gc removes them. Each git at most `within`. `None`: no commit,
/// or git cannot say.
pub fn tree(checkout: &Path, whose: Whose, add: &str, within: Duration) -> Option<String> {
    /// Past any real index (a million files is ~100 MB).
    const MAX_INDEX: u64 = 512 << 20;
    let git = Git::of(checkout, whose).ok()?;
    let ask = |args: &[&str], index: Option<&Path>| {
        // No warning a file (line endings); one whole index, in our folder.
        let mut command = git.command(&["-c", "core.safecrlf=false", "-c", "core.splitIndex=false"]);
        command.args(args);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        run_for(command, Stdio::null(), None, within).ok()
    };
    git.head()?;
    let index = ask(&["rev-parse", "--path-format=absolute", "--git-path", "index"], None)?;
    let index = Path::new(index.trim_end_matches(['\n', '\r']));
    let scratch = Scratch::new("tree").ok()?;
    let copy = scratch.0.join("index");
    // A regular file of a sane size (a repository's own index could be a link to anything).
    let meta = std::fs::symlink_metadata(index).ok().filter(|m| m.is_file() && m.len() <= MAX_INDEX)?;
    let mut from = File::open(index).ok()?.take(meta.len());
    let mut to = File::create(&copy).ok()?;
    std::io::copy(&mut from, &mut to).ok()?;
    // The index's own time: git rechecks entries as new as it (a same-size edit in the tick of a
    // commit); a copy timed now would hide that edit.
    to.set_modified(meta.modified().ok()?).ok()?;
    ask(&["add", add], Some(&copy))?;
    hex(&ask(&["write-tree"], Some(&copy))?)
}

/// `dir`'s checkout in one commit, made through an index of its own (`tree`).
pub fn snapshot(dir: &Path, whose: Whose) -> Result<Snapshot, String> {
    let git = Git::of(dir, whose)?;
    git.head().ok_or("its folder is not a git repository with a commit")?;
    let top = PathBuf::from(git.ask(&["rev-parse", "--show-toplevel"])?.trim_end_matches(['\n', '\r']));
    let git = Git { dir: &top, ..git };
    // Someone may commit there meanwhile: its commit's work is then not uncommitted. Read again.
    for _ in 0..3 {
        let head = git.head().ok_or("git could not say its commit")?;
        fits(&git)?;
        let tree = self::tree(&top, whose, "--all", WITHIN).ok_or("git could not read its changes")?;
        // Asked after: a merge begun meanwhile too. The tree took a conflict's markers as its answer.
        if !git.ask(&["ls-files", "--unmerged"])?.is_empty() {
            return Err("a merge there has conflicts: finish it first".into());
        }
        if git.head().as_ref() != Some(&head) {
            continue;
        }
        let was = git.ask(&["rev-parse", &format!("{head}^{{tree}}")])?.trim().to_string();
        let (commit, files) = match tree == was {
            true => (head.clone(), 0),
            false => {
                let changed = git.ask(&["diff-tree", "-r", "-z", "--no-renames", "--name-only", &was, &tree])?;
                let mut made = git.command(&["commit-tree", &tree, "-p", &head, "-m", "Work in progress"]);
                // Never the user's name or address: it is no commit of theirs.
                for who in ["AUTHOR", "COMMITTER"] {
                    made.env(format!("GIT_{who}_NAME"), "ottospace");
                    made.env(format!("GIT_{who}_EMAIL"), "ottospace@localhost");
                }
                (
                    run(made, Stdio::null(), None)?.trim().to_string(),
                    changed.split('\0').filter(|name| !name.is_empty()).count(),
                )
            }
        };
        return Ok(Snapshot { commit, offer: offer(&git, &head)?, head, files });
    }
    Err("it is being committed to: try again".into())
}

/// Refused before git reads them: files too large to go, and a repository inside it that it does not track,
/// whose files git would leave out.
fn fits(git: &Git) -> Result<(), String> {
    let names = git.ask(&["ls-files", "-z", "--modified", "--others", "--exclude-standard"]);
    let names = names.map_err(|_| "its changed files are too many, or could not be listed")?;
    let (mut all, mut most) = (0, (0, ""));
    for name in names.split('\0').filter(|name| !name.is_empty()) {
        // git lists only such a folder whole.
        if name.ends_with('/') {
            return Err(format!("{name} is a repository of its own, whose files would stay: ignore or move it first"));
        }
        let size = std::fs::symlink_metadata(git.dir.join(name)).map_or(0, |m| m.len());
        all += size;
        most = most.max((size, name));
    }
    match all > MOST_BYTES {
        true => Err(format!("its changed files are over 512 MB ({} is the largest)", most.1)),
        false => Ok(()),
    }
}

/// The commits the worker may have: its line's, then its remotes' branches'. One named twice does no harm.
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

/// What the worker lacks, packed, and how many of the user's commits that is. `has`: its answer to
/// `offer`: untrusted, so only what was offered counts.
pub fn pack(dir: &Path, whose: Whose, work: &Snapshot, has: &[String]) -> Result<(Vec<u8>, usize), String> {
    let has: Vec<&String> = work.offer.iter().filter(|commit| has.contains(commit)).collect();
    if has.is_empty() {
        return Err("the repository there has none of this one's recent commits: update it there first".into());
    }
    let git = Git::of(dir, whose)?;
    let mut count = git.command(&["rev-list", "--count", &work.head, "--not"]);
    count.args(&has);
    let commits = run(count, Stdio::null(), None)?.trim().parse().map_err(|_| "git counted no commits")?;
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
            return Err(if late { "git took longer than 5 minutes".into() } else { too_large() });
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
    "its work is over 64 MB: push its branch, or update the repository there first".into()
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
        run(git, Stdio::null(), None).unwrap().trim().to_string()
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

    /// The user's filters run, as in their own `git add`; a job's config starts no program.
    #[test]
    fn a_jobs_checkout_is_taken_with_no_filter() {
        let (_scratch, app) = repo();
        git(&app, &["config", "filter.up.clean", "tr a-z A-Z"]);
        git(&app, &["config", "filter.up.required", "true"]);
        std::fs::write(app.join(".gitattributes"), "*.txt filter=up\n").unwrap();
        std::fs::write(app.join("b.txt"), "made up\n").unwrap();
        for (whose, stored) in [(Whose::User, "MADE UP"), (Whose::Job, "made up")] {
            let work = snapshot(&app, whose).unwrap();
            assert_eq!(git(&app, &["show", &format!("{}:b.txt", work.commit)]), stored, "{whose:?}");
        }
    }

    /// The whole checkout goes, and the user's index, branch and files are as they were.
    #[test]
    fn a_snapshot_is_the_checkout_as_it_is_and_changes_nothing_of_it() {
        let (_scratch, app) = repo();
        let clean = snapshot(&app, Whose::User).unwrap();
        assert_eq!((&clean.commit, clean.files), (&clean.head, 0));
        std::fs::write(app.join("a"), "changed\n").unwrap();
        std::fs::write(app.join("new"), "new\n").unwrap();
        std::fs::write(app.join("staged"), "staged\n").unwrap();
        std::fs::write(app.join(".env"), "made up\n").unwrap();
        git(&app, &["add", "staged"]);
        let before = (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"]));
        let work = snapshot(&app, Whose::User).unwrap();
        assert_eq!((&work.head, work.files), (&clean.head, 3));
        assert_eq!(git(&app, &["ls-tree", "-r", "--name-only", &work.commit]), ".gitignore\na\nnew\nstaged");
        assert_eq!(git(&app, &["show", &format!("{}:a", work.commit)]), "changed");
        assert_eq!(
            git(&app, &["show", "-s", "--format=%an %ae %P", &work.commit]).split(' ').next(),
            Some("ottospace")
        );
        assert_eq!(before, (git(&app, &["status", "--porcelain"]), git(&app, &["log", "--all", "--format=%H"])));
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
        let work = snapshot(&app, Whose::User).unwrap();
        assert_eq!(work.offer.len(), 2);
        assert!(pack(&app, Whose::User, &work, &["0".repeat(40)]).is_err(), "never offered");
        let has = vec![git(&there, &["rev-parse", "HEAD"])];
        let (bytes, commits) = pack(&app, Whose::User, &work, &has).unwrap();
        assert_eq!(commits, 1);
        let at = scratch.0.join("sent");
        std::fs::write(&at, bytes).unwrap();
        let mut index = super::git(&there, &[]);
        index.args(["index-pack", "--stdin", "--fix-thin", "--strict"]).stdin(std::fs::File::open(&at).unwrap());
        assert!(index.output().unwrap().status.success());
        assert_eq!(git(&there, &["show", &format!("{}:c", work.commit)]), "c");
        // Nothing past it: still a pack git takes.
        git(&app, &["clean", "-fdq"]);
        let same = snapshot(&app, Whose::User).unwrap();
        assert_eq!(pack(&app, Whose::User, &same, std::slice::from_ref(&same.head)).unwrap().1, 0);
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
        merge.args(["merge", "-q", "other"]);
        assert!(!merge.output().unwrap().status.success());
        assert!(snapshot(&app, Whose::User).unwrap_err().contains("conflicts"));
        // A repository inside it: git would take its commit alone.
        git(&app, &["merge", "--abort"]);
        let inner = app.join("inner");
        std::fs::create_dir(&inner).unwrap();
        git(&inner, &["init", "-q"]);
        std::fs::write(inner.join("x"), "x\n").unwrap();
        git(&inner, &["add", "x"]);
        git(&inner, &["commit", "-q", "-m", "x"]);
        assert!(snapshot(&app, Whose::User).unwrap_err().contains("inner/"));
        let empty = scratch.0.join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert!(snapshot(&empty, Whose::User).is_err());
    }
}
