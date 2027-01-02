//! Reads what the new-task box's tags may name: agents, skills and paths. Names only, never a
//! file's text. The core checks a line's tags against this (`Action::SetKnown`).
//!
//! Reading is disk I/O, and a path word may name a place that answers slowly (a share that is
//! offline), so a thread of its own does it (`Reader`): the window asks, and takes the answers
//! when they are there. Nothing here is called on the window's thread but `Reader`'s methods.

use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use ottospace_core::agents::{self, Models, Saved};
use ottospace_core::compose::{self, Names, PathFound, SkillName};
use ottospace_routines::skills::Globals;

use crate::config;

/// The most entries of one folder listed: the core narrows them to what is typed.
const MAX_LISTED: usize = 2000;

/// How often the saved agents are read again while no job waits: an edited `bob.md` starts as
/// it says now, whatever starts it (the drawer, a routine, a resume).
const AGENTS_EVERY: Duration = Duration::from_secs(2);

/// What to read.
pub struct Job {
    /// 0: for the line in the new-task box, where only the newest line matters. Else a socket
    /// call's own number: every one of those is answered, in order.
    pub call: u64,
    pub line: String,
    /// The folder of the path being typed at the cursor (`~/`, `./src/`), to list.
    pub typing: Option<String>,
    /// The repository the line names with `>name`: a `./path` is inside it, and its skills
    /// folders count.
    pub repo: Option<String>,
    /// Read the agents and skills too. They change seldom: once when the box opens, and when
    /// the repository changes.
    pub names: bool,
}

/// What was read for a job.
pub struct Read {
    pub call: u64,
    pub line: String,
    /// The folder listed, as typed and where it is.
    pub typing: Option<(String, String)>,
    pub names: Option<Names>,
    pub paths: Vec<PathFound>,
    pub entries: Vec<String>,
    /// The repository it was read in, as asked.
    pub repo: Option<String>,
}

/// The agents folder as read: its saved agents, and each one's memory (`<name>.memory.md`).
/// Then the machines' notes, in the folder beside it.
pub type Folder = (Vec<Saved>, Vec<(String, String)>, Vec<(String, String)>);

pub struct Reader {
    jobs: Sender<Job>,
    read: Receiver<Read>,
    /// The saved agents and their memories, each time they read differently: who an `@name` of
    /// one starts. Sent before the `Read` they were read with.
    saved: Receiver<Folder>,
}

impl Reader {
    /// `None` if the thread could not start: then no `@agent`, `$skill` or `/path` is ever known.
    pub fn start() -> Option<Self> {
        let (jobs, queue) = channel::<Job>();
        let (send, answers) = channel();
        let (send_saved, saved) = channel();
        let spawned = std::thread::Builder::new().name("tags".into()).spawn(move || {
            let (agents_dir, globals) = (agents_dir(), config::skills_globals());
            // The core's own list replaces these (`ModelsRead`).
            let models = Models::with(config::get().settings.agent_models.as_ref(), &Default::default());
            let read_saved = || agents_dir.as_deref().map(read_folder).unwrap_or_default();
            // The saved agents last sent; sent again only when they read differently.
            let mut saved = read_saved();
            // At start, the names and saved agents: a task filed earlier starts its saved agent's runner.
            let first = Job { call: 0, line: String::new(), typing: None, repo: None, names: true };
            if send_saved.send(saved.clone()).is_err()
                || send.send(read(first, &models, &saved.0, globals.as_ref())).is_err()
            {
                return;
            }
            ottospace_mac::wake::post();
            // Ends when the window is gone.
            loop {
                let first = match queue.recv_timeout(AGENTS_EVERY) {
                    Ok(first) => first,
                    Err(RecvTimeoutError::Timeout) => {
                        let now = read_saved();
                        if now != saved {
                            saved = now;
                            if send_saved.send(saved.clone()).is_err() {
                                return;
                            }
                            ottospace_mac::wake::post();
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                let mut waiting: Vec<Job> = std::iter::once(first).chain(queue.try_iter()).collect();
                // Of the lines typed since, only the last is still in the box. If one of those
                // skipped asked for the names, the last one reads them.
                let names = waiting.iter().any(|job| job.call == 0 && job.names);
                let last = waiting.iter().rposition(|job| job.call == 0);
                let mut at = 0;
                waiting.retain(|job| {
                    at += 1;
                    job.call != 0 || Some(at - 1) == last
                });
                for mut job in waiting {
                    job.names |= job.call == 0 && names;
                    if job.names {
                        let now = read_saved();
                        if now != saved {
                            saved = now;
                            if send_saved.send(saved.clone()).is_err() {
                                return;
                            }
                        }
                    }
                    if send.send(read(job, &models, &saved.0, globals.as_ref())).is_err() {
                        return;
                    }
                    ottospace_mac::wake::post();
                }
            }
        });
        spawned.ok().map(|_| Self { jobs, read: answers, saved })
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// The answers that are in, oldest first.
    pub fn take(&self) -> Vec<Read> {
        self.read.try_iter().collect()
    }

    /// The saved agents and memories as last read, if they changed since the last take. Taken
    /// before `take`: a `Read` comes after the agents read with it.
    pub fn take_saved(&self) -> Option<Folder> {
        self.saved.try_iter().last()
    }
}

fn read(job: Job, models: &Models, saved: &[Saved], globals: Option<&Globals>) -> Read {
    let asked = job.repo.clone();
    let repo = job.repo.as_deref().map(Path::new);
    let names = job.names.then(|| Names { agents: agents(models, saved), skills: skills(globals, repo) });
    let roots = Roots::now();
    let paths = paths(&compose::path_words(&job.line), repo, &roots);
    // The folder, with where it is: a folder taken from it is there, with no second read.
    let place = |folder: String| Some((roots.place(&folder, repo)?.to_string_lossy().into_owned(), folder));
    let typing = job.typing.and_then(place).map(|(place, folder)| (folder, place));
    let entries = typing.as_ref().map(|(folder, _)| entries(folder, repo, &roots)).unwrap_or_default();
    Read { call: job.call, line: job.line, typing, names, paths, entries, repo: asked }
}

/// What a path word may reach. `home`: the folder `~` stands for. `inside`: a path in none of
/// these is never looked at; `None`: any is.
struct Roots {
    home: Option<PathBuf>,
    inside: Option<Vec<PathBuf>>,
}

impl Roots {
    /// `$HOME`, anywhere. A test run (`OTTOSPACE_E2E`) reads no folder of the user's: `~` is
    /// `OTTOSPACE_PATH_HOME` (none named: no folder), and nothing outside the temp folder is
    /// looked at, where a test makes its own.
    fn now() -> Self {
        let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let home = var("OTTOSPACE_PATH_HOME").or_else(|| var("HOME").filter(|_| !test));
        // As named and with its links resolved: `/var/folders/..` is `/private/var/folders/..`.
        let temp = std::env::temp_dir();
        let inside = test.then(|| temp.canonicalize().into_iter().chain([temp.clone()]).collect());
        Roots { home, inside }
    }

    /// Where a path word is, with `.` and `..` taken out by its text: `~/x` in the home folder,
    /// `./x` and `../x` beside the repository's own, `/x` from the root of the disk. `None`: it
    /// has none, or one out of reach.
    fn place(&self, word: &str, repo: Option<&Path>) -> Option<PathBuf> {
        let place = match word.strip_prefix("~/") {
            Some(rest) => self.home.as_ref()?.join(rest),
            None if compose::relative(word) => repo?.join(word),
            None if word.starts_with('/') => PathBuf::from(word),
            None => return None,
        };
        let mut plain = PathBuf::new();
        for part in place.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => drop(plain.pop()),
                part => plain.push(part),
            }
        }
        let reached = self.inside.as_ref().is_none_or(|inside| inside.iter().any(|dir| plain.starts_with(dir)));
        reached.then_some(plain)
    }
}

/// The user's folder of saved agents, if there is a user's folder.
pub(crate) fn agents_dir() -> Option<PathBuf> {
    config::get().home.as_ref().map(|home| home.join("agents"))
}

/// The saved agents as they read now: at start, before the reader's thread has sent any.
pub(crate) fn saved_agents() -> Vec<Saved> {
    agents_dir().as_deref().map(read_agents).unwrap_or_default()
}

/// The agents folder `dir` as it reads now.
fn read_folder(dir: &Path) -> Folder {
    let machines = ottospace_routines::agents::machines(&dir.with_file_name("machines"));
    (read_agents(dir), ottospace_routines::agents::memories(dir), machines)
}

/// The saved agents in `dir`. A `secretary.md` (the briefer's old name) becomes `briefer.md` first,
/// where there is none: one file, read by every place that reads the briefer's.
fn read_agents(dir: &Path) -> Vec<Saved> {
    let (was, now) = (dir.join("secretary.md"), dir.join(format!("{}.md", ottospace_core::agents::BRIEFER)));
    if was.is_file() && !now.exists() {
        let _ = std::fs::rename(&was, &now);
    }
    ottospace_routines::agents::read(dir)
}

/// The built-in runners and their models, then the saved agents.
fn agents(models: &Models, saved: &[Saved]) -> Vec<String> {
    agents::names(models, saved.iter().map(|agent| agent.name.clone()).collect())
}

/// The skills, global and the repository's, each with its folders' group (whose runner loads it,
/// the core says): the Skills section's folders (`ottospace_routines::skills`). No globals: the repository's alone.
fn skills(globals: Option<&Globals>, repo: Option<&Path>) -> Vec<SkillName> {
    let listed = ottospace_routines::skills::read(globals.unwrap_or(&Globals::default()), repo);
    let mut names: Vec<SkillName> =
        listed.into_iter().map(|skill| SkillName { name: skill.name, runner: skill.runner }).collect();
    names.sort_by(|a, b| (&a.name, a.runner).cmp(&(&b.name, b.runner)));
    names.dedup();
    names
}

/// The path words that name a file or directory, with where each was found. For each word, the
/// first of what it may be (`compose::path_words`) that is there.
fn paths(words: &[Vec<String>], repo: Option<&Path>, roots: &Roots) -> Vec<PathFound> {
    let found = |typed: &String| {
        let place = roots.place(typed, repo).filter(|place| place.exists())?;
        Some(PathFound { typed: typed.clone(), resolved: place.to_string_lossy().into_owned() })
    };
    words.iter().filter_map(|candidates| candidates.iter().find_map(found)).collect()
}

/// The entries of `folder` (as typed, ending in `/`), each written after it, a directory's with
/// a `/`: `~/` → `~/notes/`, `~/notes.md`. At most `MAX_LISTED`. A link is listed as what it
/// points at, and never followed further. A folder that does not read lists nothing.
fn entries(folder: &str, repo: Option<&Path>, roots: &Roots) -> Vec<String> {
    let listed = roots.place(folder, repo).and_then(|place| std::fs::read_dir(place).ok());
    let mut found = Vec::new();
    for entry in listed.into_iter().flatten().flatten().take(MAX_LISTED) {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let linked = |entry: &std::fs::DirEntry| std::fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir());
        let dir = entry.file_type().is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && linked(&entry)));
        found.push(format!("{folder}{name}{}", if dir { "/" } else { "" }));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test's own, empty.
    fn temp(name: &str) -> crate::scratch::Scratch {
        crate::scratch::Scratch::dir(&format!("ottospace-tags-{name}-{}", std::process::id()))
    }

    fn words(line: &str) -> Vec<Vec<String>> {
        compose::path_words(line)
    }

    #[test]
    fn a_secretary_md_becomes_the_briefers_file_unless_there_is_one() {
        let dir = temp("briefer");
        std::fs::write(dir.join("secretary.md"), "---\nmodel: opus\n---\nBe brief.").unwrap();
        let read = read_agents(&dir);
        assert_eq!(read.iter().map(|agent| agent.name.as_str()).collect::<Vec<_>>(), ["briefer"]);
        assert!(!dir.join("secretary.md").exists());
        // With a briefer.md already, the old file is left as it is: a saved agent of its own.
        std::fs::write(dir.join("secretary.md"), "---\nmodel: haiku\n---\n").unwrap();
        assert_eq!(read_agents(&dir).len(), 2);
    }

    #[test]
    fn a_path_is_in_the_home_folder_the_repository_or_from_the_root() {
        let dir = temp("paths");
        let (repo, home) = (dir.join("app"), dir.join("home"));
        std::fs::create_dir_all(repo.join("src/export")).unwrap();
        std::fs::create_dir_all(repo.join("My Notes")).unwrap();
        std::fs::create_dir_all(home.join("notes")).unwrap();
        std::fs::write(repo.join("src/extra.rs"), "").unwrap();
        std::fs::write(repo.join("src/.hidden"), "").unwrap();
        std::fs::write(repo.join("src/v1."), "").unwrap();
        std::os::unix::fs::symlink(repo.join("src"), home.join("linked")).unwrap();
        let roots = Roots { home: Some(home.clone()), inside: None };
        let inside = Some(&*repo);
        let at = |part: &str| repo.join(part).to_string_lossy().into_owned();
        let found = |typed: &str, resolved: String| PathFound { typed: typed.into(), resolved };

        // `./` is the repository's, `~/` the home folder's, `/` the root's.
        let read = paths(&words("see ./src/export, ~/notes, ./nowhere and /tmp"), inside, &roots);
        let home_notes = home.join("notes").to_string_lossy().into_owned();
        assert_eq!(
            read,
            [found("./src/export", at("src/export")), found("~/notes", home_notes), found("/tmp", "/tmp".into())]
        );
        // `/src/export` is no longer looked for inside the repository; `./` without one is nothing.
        assert_eq!(paths(&words("see /src/export and ./src"), None, &roots), []);
        assert_eq!(paths(&words("see ../app/src"), inside, &roots), [found("../app/src", at("src"))]);
        // An absolute path counts by itself.
        let absolute = format!("look in {}", at("src"));
        assert_eq!(paths(&words(&absolute), None, &roots), [found(&at("src"), at("src"))]);
        // The word as typed first: a name may end in a dot. A space is written with a backslash.
        let read = paths(&words(r"read ./src/v1. and ./src/extra.rs. in ./My\ Notes"), inside, &roots);
        let typed: Vec<&str> = read.iter().map(|path| path.typed.as_str()).collect();
        assert_eq!(typed, ["./src/v1.", "./src/extra.rs", "./My Notes"]);

        // A folder is listed whole, a directory (or a link to one) with a `/`; the core narrows it.
        let mut listed = entries("./src/", inside, &roots);
        listed.sort();
        assert_eq!(listed, ["./src/.hidden", "./src/export/", "./src/extra.rs", "./src/v1."]);
        let mut listed = entries("~/", inside, &roots);
        listed.sort();
        assert_eq!(listed, ["~/linked/", "~/notes/"]);
        assert_eq!(
            entries("./nowhere/", inside, &roots),
            Vec::<String>::new(),
            "a folder that is not there lists nothing"
        );
        // No home folder: `~` lists nothing. Kept inside a folder: nothing outside it is looked at.
        let homeless = Roots { home: None, inside: None };
        assert_eq!((entries("~/", None, &homeless), paths(&words("~/notes"), None, &homeless)), (vec![], vec![]));
        let kept = Roots { home: Some(home.clone()), inside: Some(vec![dir.to_path_buf()]) };
        assert_eq!((entries("/", None, &kept), paths(&words("see /tmp"), None, &kept)), (vec![], vec![]));
        assert_eq!(entries("../../", inside, &kept), Vec::<String>::new(), "`..` leads out of it by its text");
        assert_eq!(entries("~/", None, &kept).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_and_skills_are_read_from_the_folders_given() {
        let dir = temp("names");
        // No folder: the built-in runners, each with its models, a family's newest by its name too.
        let models = Models { claude: vec!["claude-opus-5-5".into()], codex: Vec::new(), efforts: Default::default() };
        assert_eq!(agents(&models, &[]), ["claude", "opus", "claude-opus-5-5", "codex"]);
        let read_dir = |dir: &Path| agents(&models, &ottospace_routines::agents::read(dir));
        assert_eq!(read_dir(&dir.join("none")), ["claude", "opus", "claude-opus-5-5", "codex"]);
        std::fs::create_dir_all(dir.join("agents/sub.md")).unwrap();
        for file in ["reviewer.md", "claude.md", "claude-opus-5-5.md", "codex-reviewer.md", "notes.txt", "ana.md"] {
            std::fs::write(dir.join("agents").join(file), "").unwrap();
        }
        let read = read_dir(&dir.join("agents"));
        assert_eq!(read, ["claude", "opus", "claude-opus-5-5", "codex", "ana", "reviewer"]);

        // A skill is a folder with a `SKILL.md`, global or the repository's; only its runner's.
        let skill = |root: &str, name: &str| {
            std::fs::create_dir_all(dir.join(root).join(name)).unwrap();
            std::fs::write(dir.join(root).join(name).join("SKILL.md"), "").unwrap();
        };
        skill("claude/skills", "deploy");
        skill("codex/skills", "code-review");
        skill("codex/skills", "deploy");
        skill("home/.agents/skills", "notes");
        skill("repo/.claude/skills", "release");
        std::fs::create_dir_all(dir.join("claude/skills/empty")).unwrap();
        let globals =
            Globals { home: Some(dir.join("home")), claude: vec![dir.join("claude")], codex: Some(dir.join("codex")) };
        use ottospace_core::skills::Group;
        let of = |pairs: &[(&str, Group)]| {
            pairs.iter().map(|(name, runner)| SkillName { name: name.to_string(), runner: *runner }).collect::<Vec<_>>()
        };
        // Each with its group, each pair once: which runner loads it the core says.
        let all = of(&[
            ("code-review", Group::Codex),
            ("deploy", Group::Claude),
            ("deploy", Group::Codex),
            ("notes", Group::Agents),
        ]);
        assert_eq!(skills(Some(&globals), None), all);
        let repo = skills(Some(&globals), Some(&dir.join("repo")));
        assert!(repo.contains(&of(&[("release", Group::Claude)])[0]) && repo.len() == 5);
        assert_eq!(skills(None, None), Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
