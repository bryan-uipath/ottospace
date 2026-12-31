//! What the dashboard shows of this machine's repositories: those in the folders its user shared,
//! read by `git` alone, never written.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ottospace_core::atlas::{self, Atlas};
use ottospace_core::{paths, strata};

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// The most repositories listed, and folders deep they are looked for under a shared one.
const MOST: usize = 40;
const DEEP: usize = 2;
/// The rest of the list is read this often; the one on show, each pass.
const ALL_EVERY: Duration = Duration::from_secs(30);
const WITHIN: Duration = Duration::from_secs(20);
/// How many are read at once.
const ATONCE: usize = 4;
const MOST_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Repo {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) status: Status,
}

/// `git status --porcelain=v2 --branch -z`, read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Status {
    pub(crate) branch: String,
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
    pub(crate) changed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Commit {
    pub(crate) at: u64,
    pub(crate) subject: String,
}

/// One pass over them.
#[derive(Clone, Default)]
pub(crate) struct Found {
    pub(crate) repos: Vec<Repo>,
    /// The one on show: its path, city and newest commits.
    pub(crate) shown: Option<(String, Arc<Atlas>, Vec<Commit>)>,
    /// What each folder an agent works in has changed, by that folder.
    pub(crate) agents: HashMap<String, Vec<String>>,
    /// The first look: the others' own state is still to be read, at once.
    pub(crate) rough: bool,
}

type City = (String, Arc<Atlas>, Vec<Commit>);

#[derive(Default)]
pub(crate) struct Reader {
    repos: Vec<Repo>,
    roots: Vec<String>,
    /// They were listed, and no more: the one on show is drawn before the others are read.
    rough: bool,
    all_at: Option<Instant>,
    /// Each city read, by its repository's path, with the commit it is of.
    cities: HashMap<String, City>,
}

/// Without Windows' verbatim prefix, which git and a comparison by parts do not take: `\\?\C:\x` is `C:\x`.
pub(crate) fn plain(path: &str) -> String {
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_string(),
        _ => path.to_string(),
    }
}

/// The repository of `repos` that `cwd` is in: the deepest.
pub(crate) fn of<'a>(repos: &'a [Repo], cwd: &str) -> Option<&'a Repo> {
    let cwd = plain(cwd);
    repos.iter().filter(|r| !cwd.is_empty() && paths::inside(&r.path, &cwd)).max_by_key(|r| r.path.len())
}

impl Reader {
    pub(crate) fn pass(&mut self, roots: &[String], shown: Option<&str>, agents: &[String]) -> Found {
        let roots: Vec<String> = roots.iter().map(|root| plain(root)).collect();
        if self.roots != roots || self.all_at.is_none_or(|at| at.elapsed() > ALL_EVERY) {
            self.rough = self.roots != roots;
            let found = find(&roots);
            let read = |path: PathBuf, status| {
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some(Repo { name, path: path.to_string_lossy().into_owned(), status })
            };
            self.repos = match self.rough {
                true => found.into_iter().filter_map(|path| read(path, Status::default())).collect(),
                // A few at a time: each waits on the disk.
                false => found
                    .chunks(ATONCE)
                    .flat_map(|some| {
                        std::thread::scope(|scope| {
                            let asked: Vec<_> = some.iter().map(|path| (path, scope.spawn(|| status(path)))).collect();
                            let told = asked.into_iter().filter_map(|(path, on)| read(path.clone(), on.join().ok()??));
                            told.collect::<Vec<_>>()
                        })
                    })
                    .collect(),
            };
            self.repos.sort_by_key(|repo| repo.name.to_lowercase());
            self.all_at = (!self.rough).then(Instant::now);
            self.roots = roots;
        }
        let at = shown.and_then(|path| self.repos.iter().position(|r| r.path == path));
        let shown = at.or(if self.repos.is_empty() { None } else { Some(0) }).and_then(|at| {
            let repo = &mut self.repos[at];
            // At first its city alone: the rest is read next.
            if !self.rough
                && let Some(status) = status(Path::new(&repo.path))
            {
                repo.status = status;
            }
            let path = repo.path.clone();
            let (_, plan, commits) = self.city(&path)?;
            Some((path, plan, commits))
        });
        let agents = agents
            .iter()
            .filter(|_| !self.rough)
            .filter_map(|cwd| Some((cwd.clone(), status(Path::new(&plain(cwd)))?.changed)));
        let agents = agents.collect();
        Found { shown, agents, repos: self.repos.clone(), rough: std::mem::take(&mut self.rough) }
    }

    /// `path`'s city at its commit: read again only once that moved.
    fn city(&mut self, path: &str) -> Option<City> {
        let dir = Path::new(path);
        let head = git(dir, &["rev-parse", "--verify", "-q", "HEAD"])?.trim().to_string();
        if let Some(city) = self.cities.get(path).filter(|city| city.0 == head) {
            return Some(city.clone());
        }
        let count = ["diff", "--numstat", "-z", "--no-renames", "--no-ext-diff", "--no-textconv", EMPTY_TREE, &head];
        let log = ["log", "--since=12.months", "-n", "2000", "--no-renames", "--root", "--name-only", "-z"];
        let format = ["--format=%x01%ct%x09%s", "--no-show-signature", "--no-color", &head];
        let (count, log) = std::thread::scope(|scope| {
            let count = scope.spawn(|| git(dir, &count));
            let log = git(dir, &[&log[..], &format[..]].concat()).unwrap_or_default();
            (count.join(), log)
        });
        let mut files: Vec<(String, u64)> =
            atlas::numstat(&count.ok()??).into_iter().filter_map(|(path, lines)| Some((path, lines?.0))).collect();
        files.sort();
        let plan = Arc::new(atlas::atlas(&atlas::repo_with(&files, &strata::history(&log))));
        let newest = ["log", "-n", "6", "-z", "--format=%ct%x09%s", "--no-show-signature", "--no-color", &head];
        let commits = commits(&git(dir, &newest).unwrap_or_default());
        let city = (head, plan, commits);
        self.cities.insert(path.to_string(), city.clone());
        Some(city)
    }
}

fn commits(said: &str) -> Vec<Commit> {
    let line = |line: &str| {
        let (at, subject) = line.split_once('\t')?;
        Some(Commit { at: at.trim().parse().ok()?, subject: subject.to_string() })
    };
    said.split('\0').filter_map(line).collect()
}

/// The checkouts in `roots`: each that is one, else those a few folders down.
fn find(roots: &[String]) -> Vec<PathBuf> {
    let (mut found, mut next) = (Vec::new(), roots.iter().map(PathBuf::from).collect::<Vec<_>>());
    for deep in 0..=DEEP {
        for dir in std::mem::take(&mut next) {
            if found.len() == MOST {
                return found;
            }
            if dir.join(".git").exists() {
                if !found.contains(&dir) {
                    found.push(dir);
                }
                continue;
            }
            if deep == DEEP {
                continue;
            }
            // A link is not followed: `file_type` is the entry's own.
            let entries = std::fs::read_dir(&dir).into_iter().flatten().flatten();
            let folders = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
            let named = folders.filter(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                !name.starts_with('.') && !["appdata", "library", "node_modules", "target"].contains(&name.as_str())
            });
            let mut folders: Vec<PathBuf> = named.map(|e| e.path()).collect();
            folders.sort();
            next.extend(folders);
        }
    }
    found
}

fn status(dir: &Path) -> Option<Status> {
    git(dir, &["status", "--porcelain=v2", "--branch", "-z", "--ignore-submodules=all"]).map(|said| read_status(&said))
}

fn read_status(said: &str) -> Status {
    let mut status = Status::default();
    let mut records = said.split('\0');
    while let Some(record) = records.next() {
        // How many fields stand before the path, which may hold spaces.
        let fields = match record.as_bytes().first() {
            Some(b'#') => {
                if let Some(branch) = record.strip_prefix("# branch.head ") {
                    status.branch = branch.to_string();
                } else if let Some((ahead, behind)) =
                    record.strip_prefix("# branch.ab +").and_then(|ab| ab.split_once(" -"))
                {
                    (status.ahead, status.behind) = (ahead.parse().unwrap_or(0), behind.parse().unwrap_or(0));
                }
                continue;
            }
            Some(b'1') => 8,
            Some(b'2') => {
                // The path it had: a record of its own.
                records.next();
                9
            }
            Some(b'u') => 10,
            Some(b'?') => 1,
            _ => continue,
        };
        status.changed.extend(record.splitn(fields + 1, ' ').nth(fields).map(str::to_string));
    }
    status
}

/// What `git` says, read only: as the app's `child::git_read`, no hook, fsmonitor, external diff or
/// prompt, no lock taken. `None`: it failed, or took too long.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    for setting in [
        "core.fsmonitor=false",
        "core.untrackedCache=false",
        "core.hooksPath=/dev/null",
        "core.attributesFile=/dev/null",
        "diff.external=",
        "core.quotePath=false",
    ] {
        command.args(["-c", setting]);
    }
    command.args(["--no-pager", "--no-optional-locks"]).args(args);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        command.env_remove(name);
    }
    // The system's config is read, unlike there: Git for Windows keeps `core.autocrlf` in it, without
    // which every file of a checkout may look changed.
    if !cfg!(windows) {
        command.env("GIT_CONFIG_NOSYSTEM", "1");
    }
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_ATTR_NOSYSTEM", "1").env("GIT_NO_LAZY_FETCH", "1");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let out = child.stdout.take()?;
    let read = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.take(MOST_BYTES).read_to_end(&mut bytes);
        bytes
    });
    let late = Instant::now() + WITHIN;
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < late => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = read.join().ok()?;
    ended.then(|| String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_read_with_its_renames_and_spaces() {
        let said = "# branch.oid abc\0# branch.head feat/x\0# branch.ab +2 -1\0\
            1 .M N... 100644 100644 100644 aa bb src/a b.rs\0\
            2 R. N... 100644 100644 100644 aa bb R100 new.rs\0old.rs\0\
            u UU N... 100644 100644 100644 100644 aa bb cc both.rs\0? notes.md\0";
        let status = read_status(said);
        assert_eq!((status.branch.as_str(), status.ahead, status.behind), ("feat/x", 2, 1));
        assert_eq!(status.changed, ["src/a b.rs", "new.rs", "both.rs", "notes.md"]);
    }

    #[test]
    fn a_verbatim_drive_path_is_made_plain_and_a_share_is_not() {
        assert_eq!(plain(r"\\?\C:\code\app"), r"C:\code\app");
        assert_eq!(plain(r"\\?\UNC\srv\x"), r"\\?\UNC\srv\x");
    }

    #[test]
    fn a_folder_of_checkouts_is_read_and_an_agents_worktree_is_its_repositorys() {
        let root = std::env::temp_dir().join(format!("ow-dash-{}", std::process::id()));
        let repo = root.join("team").join("app");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/a.rs"), "one\ntwo\n").unwrap();
        for args in [&["init", "-q"][..], &["add", "."], &["commit", "-qm", "First"]] {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
            assert!(Command::new("git").arg("-C").arg(&repo).args(who).args(args).status().unwrap().success());
        }
        std::fs::write(repo.join("new.rs"), "x\n").unwrap();
        let mut reader = Reader::default();
        let cwd = repo.join("src").to_string_lossy().into_owned();
        let roots = [root.to_string_lossy().into_owned()];
        // The first look has the city, and leaves the rest to the next.
        let first = reader.pass(&roots, None, std::slice::from_ref(&cwd));
        assert!(first.rough && first.agents.is_empty() && first.repos[0].status == Status::default());
        assert!(first.shown.unwrap().1.index("src/a.rs").is_some());
        let found = reader.pass(&roots, None, std::slice::from_ref(&cwd));
        assert!(!found.rough);
        assert_eq!(found.repos.len(), 1);
        assert_eq!(found.repos[0].status.changed, ["new.rs"]);
        let (_, plan, commits) = found.shown.unwrap();
        assert!(plan.index("src/a.rs").is_some());
        assert_eq!(commits[0].subject, "First");
        assert_eq!(found.agents[&cwd], ["new.rs"]);
        assert_eq!(of(&found.repos, &cwd).map(|r| r.name.as_str()), Some("app"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
