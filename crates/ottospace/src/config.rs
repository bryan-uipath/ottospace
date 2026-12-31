//! The user's folder: `~/.ottospace`, or `$OTTOSPACE_HOME`. It holds `settings.json` and the
//! tasks kept between runs. Read at start; a few settings apply again when the file changes (`live`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::{fs, io};

use ottospace_core::repos::{RepoDir, RepoDirs};
use ottospace_core::runner::RunnerId;
use ottospace_core::settings::{Settings, expand_home, repos_of, with_repos};
use ottospace_core::tasks::Task;
use ottospace_sessions::ConfigDirs;

pub struct Config {
    pub settings: Settings,
    /// `None`: a test run that named no folder. It reads no settings and keeps nothing on disk,
    /// so a test cannot read or change the user's own.
    pub home: Option<PathBuf>,
    /// Why `settings.json` could not be read, to show the user. What is wrong in its text the
    /// core says, from `SettingsRead`.
    pub error: Option<String>,
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn get() -> &'static Config {
    CONFIG.get_or_init(load)
}

/// As `get`, but `None` until read: for a panic hook, which must not read it (the panic may be in `load`).
pub fn loaded() -> Option<&'static Config> {
    CONFIG.get()
}

pub fn user_home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

fn load() -> Config {
    let named = std::env::var_os("OTTOSPACE_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
    let home = named.or_else(|| (!test_run).then(|| Path::new(&user_home()).join(".ottospace")));
    let file = home.as_ref().map(|home| home.join("settings.json"));
    let (settings, error) = match file.as_ref().map(fs::read_to_string) {
        // Every key that is right is kept; what is wrong the core says (`settings::Watch`).
        Some(Ok(text)) => (Settings::read(&text).0, None),
        // No file is the usual case: the defaults.
        Some(Err(err)) if err.kind() != io::ErrorKind::NotFound => {
            (Settings::default(), Some(format!("settings.json: {err}")))
        }
        _ => (Settings::default(), None),
    };
    Config { settings, home, error }
}

/// The settings read as they are used, not only at start: the last good read of the file
/// (`Effect::ApplySettings`). The rest of `get().settings` stays as it was at start.
pub fn live() -> Arc<Settings> {
    live_cell().read().map(|live| live.clone()).unwrap_or_else(|_| Arc::new(get().settings.clone()))
}

pub fn set_live(settings: Settings) {
    if let Ok(mut live) = live_cell().write() {
        *live = Arc::new(settings);
    }
}

fn live_cell() -> &'static RwLock<Arc<Settings>> {
    static LIVE: OnceLock<RwLock<Arc<Settings>>> = OnceLock::new();
    LIVE.get_or_init(|| RwLock::new(Arc::new(get().settings.clone())))
}

/// `settings.json`'s modified time and length: a change of either is a change of the file.
pub type Stamp = (std::time::SystemTime, u64);

/// `settings.json` as it is now, through a link. `None`: there is no folder in this run, no
/// file, or not a small plain file (a pipe would hang the read).
pub fn settings_stamp() -> Option<Stamp> {
    stamp(&get().home.as_ref()?.join("settings.json"))
}

/// `settings_stamp` of `file`.
pub fn stamp(file: &Path) -> Option<Stamp> {
    let meta = fs::metadata(file).ok()?;
    (meta.is_file() && meta.len() <= 1_048_576).then(|| meta.modified().ok().map(|at| (at, meta.len()))).flatten()
}

/// The text of `settings.json` now, if `settings_stamp` finds a file to read.
pub fn settings_text() -> Option<String> {
    settings_stamp()?;
    fs::read_to_string(get().home.as_ref()?.join("settings.json")).ok()
}

/// The folder `settings.json` is in, absolute: its fixer's agent works there. `None` in a test run
/// that named none.
pub fn settings_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?).ok()
}

/// Where `settings.json` is, there or not: absolute, as a pane's file is. `None` as `settings_dir`.
pub fn settings_path() -> Option<PathBuf> {
    Some(settings_dir()?.join("settings.json"))
}

/// Where Open Settings edits: `settings_path`, made `{}` if there is none yet. `Err`: a test run
/// that named no folder, or the file could not be made.
pub fn settings_file() -> Result<PathBuf, String> {
    let (Some(home), Some(file)) = (settings_dir(), settings_path()) else {
        return Err("no Taloplex folder in this run".into());
    };
    // A link, even to nowhere, is the user's: the editor follows it.
    if fs::symlink_metadata(&file).is_err() {
        fs::create_dir_all(&home).map_err(|err| format!("settings.json: {err}"))?;
        match fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut made) => io::Write::write_all(&mut made, b"{}\n").map_err(|err| format!("settings.json: {err}"))?,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(format!("settings.json: {err}")),
        }
    }
    Ok(file)
}

/// The Repos list's entries: `$OTTOSPACE_REPOS` (directories, `:` between them, listed flat),
/// else the settings' `repos` as the Repos section last changed them; none by default. Each as
/// named and resolved (links, `..`) now: a link may point elsewhere since the start.
pub fn repo_dirs() -> RepoDirs {
    let resolved = |text: String, path: PathBuf, pinned: bool| {
        let path = path.canonicalize().unwrap_or(path).to_string_lossy().into_owned();
        RepoDir { text, path, pinned }
    };
    if let Some(list) = std::env::var_os("OTTOSPACE_REPOS") {
        let named = std::env::split_paths(&list).filter(|p| !p.as_os_str().is_empty());
        let dirs = named.map(|p| resolved(p.to_string_lossy().into_owned(), p, false)).collect();
        return RepoDirs { dirs, fixed: true, worktrees: worktrees_dir(), clone: clone_dir() };
    }
    let changed = NAMED.lock().ok().and_then(|named| named.clone());
    let settings = || get().settings.repos.iter().map(|entry| (entry.path().to_string(), entry.pinned())).collect();
    let dirs = changed.unwrap_or_else(settings).into_iter().map(|(text, pinned)| {
        let path = PathBuf::from(expand_home(&text, &user_home()));
        resolved(text, path, pinned)
    });
    let mut dirs = RepoDirs { dirs: dirs.collect(), fixed: false, worktrees: worktrees_dir(), clone: clone_dir() };
    dirs.settle();
    dirs
}

/// Where the Repos section's + makes worktrees: `worktrees_dir` (`~` expanded), else `worktrees` in
/// the ottospace folder; a relative path is inside it. `None` in a test run with no folder of its own.
/// Resolved (links, as git lists a worktree's path), also before it is made: so a task's record
/// is checked against it (`own_worktree`).
pub fn worktrees_dir() -> Option<String> {
    let home = get().home.as_ref()?;
    let named = live().worktrees_dir.as_ref().map(|dir| home.join(expand_home(dir, &user_home())));
    let dir = named.unwrap_or_else(|| home.join("worktrees"));
    dir.is_absolute().then(|| resolved(&dir).to_string_lossy().into_owned())
}

/// Where From GitHub… clones: `clone_dir` (`~` expanded; a relative path is inside the ottospace
/// folder), else `~/code`. A test run has none unless its own settings name one: never the user's.
/// Resolved, as `worktrees_dir` is.
pub fn clone_dir() -> Option<String> {
    let home = get().home.as_ref()?;
    let named = live().clone_dir.as_ref().map(|dir| home.join(expand_home(dir, &user_home())));
    let test = std::env::var_os("OTTOSPACE_E2E").is_some();
    let dir = named.or_else(|| (!test).then(|| PathBuf::from(user_home()).join("code")))?;
    dir.is_absolute().then(|| resolved(&dir).to_string_lossy().into_owned())
}

/// `dir` with its links resolved, as far as it is there: `/var/x/new` → `/private/var/x/new`.
pub(crate) fn resolved(dir: &Path) -> PathBuf {
    match (dir.canonicalize(), dir.parent(), dir.file_name()) {
        (Ok(dir), ..) => dir,
        (Err(_), Some(parent), Some(name)) => resolved(parent).join(name),
        _ => dir.to_path_buf(),
    }
}

/// Where transcripts are kept: `transcripts_dir` (`~` expanded), else `transcripts` in the
/// ottospace folder; a relative path is inside it. `None` in a test run with no folder of its own:
/// it writes none.
pub fn transcripts_dir() -> Option<PathBuf> {
    let home = get().home.as_ref()?;
    let named = live().transcripts_dir.as_ref().map(|dir| home.join(expand_home(dir, &user_home())));
    Some(named.unwrap_or_else(|| home.join("transcripts")))
}

/// The notes folder: `notes_dir` (`~` expanded; a relative path is inside the ottospace folder),
/// else `notes` there; and whether it is that one, ottospace's own to make. None in a test run with
/// no folder of its own: nothing is read or made.
pub fn notes_dir() -> Option<(PathBuf, bool)> {
    let home = get().home.as_ref()?;
    // An empty one is none: joined, it would be the ottospace folder.
    let named = live().notes_dir.clone().filter(|dir| !dir.trim().is_empty());
    let dir = named.as_ref().map_or_else(|| home.join("notes"), |dir| home.join(expand_home(dir, &user_home())));
    Some((std::path::absolute(dir).ok()?, named.is_none()))
}

/// The to-do note on `day` (days since 1970), from the notes folder: `todo_note`, else `todo.md`.
pub fn todo_note(day: i64) -> Result<String, &'static str> {
    let named = live().todo_note.clone().filter(|note| !note.trim().is_empty());
    ottospace_core::todo::note_on(named.as_deref().unwrap_or(ottospace_core::todo::DEFAULT), day)
}

/// Agents may read the user's to-dos and suggest one (`agents_todos`).
pub fn agents_todos() -> bool {
    live().agents_todos == Some(true)
}

/// The routines folder: `routines` in the ottospace folder, as an absolute path (a run works there).
/// None in a test run with no folder of its own: nothing is read. None too in an instance that
/// does not hold `routines.lock`: one instance on a home runs routines and keeps `routines.json`.
pub fn routines_dir() -> Option<PathBuf> {
    routines_locked(get().home.as_ref()?).then(routine_files).flatten()
}

/// The same folder in any instance: only to read what is in it.
pub fn routine_files() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("routines")).ok()
}

/// The user's factory files: `<home>/factories`. None with no home.
pub fn factories_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("factories")).ok()
}

/// Where factories' logs are, a folder each: `<home>/factory-runs`, never in a repository. None with no home.
pub fn factory_runs_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("factory-runs")).ok()
}

/// The user's apps, a folder each: `<home>/apps`. None with no home.
pub fn applets_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("apps")).ok()
}

/// What app `id` keeps: `<home>/app-data/<id>`, apart from its folder, so no version of it is one of its data.
pub fn applet_data(id: &str) -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("app-data").join(id)).ok()
}

/// App `id`'s draft while it is changed in Design: `<home>/app-drafts/<id>`, its builder's folder.
pub fn applet_draft(id: &str) -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("app-drafts").join(id)).ok()
}

/// The versions Design keeps of app `id` of a repository: `<home>/app-history/<id>`, so its checkout gains no commit.
pub fn applet_history(id: &str) -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("app-history").join(id)).ok()
}

/// A routine run's folder, `<home>/runs/<routines::run_folder>`, as an absolute path: its agent
/// writes its verdict and report there. None with no home.
pub fn run_dir(task: &ottospace_core::tasks::Task) -> Option<PathBuf> {
    let home = get().home.as_ref()?;
    std::path::absolute(home.join("runs").join(ottospace_core::routines::run_folder(task))).ok()
}

/// Where routines' notes are kept: `<home>/routine-memory`, a folder each (`memory_file`).
pub fn memory_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("routine-memory")).ok()
}

/// Routine `name`'s notes, kept between its runs (`$OTTO_MEMORY`): `<home>/routine-memory/<folder>/notes.md`.
pub fn memory_file(name: &str) -> Option<PathBuf> {
    Some(memory_dir()?.join(ottospace_core::routines::memory_folder(name)).join("notes.md"))
}

/// Where routines' text as the user armed them is kept, to diff a changed one from: `<home>/routine-armed`.
pub fn armed_dir() -> Option<PathBuf> {
    std::path::absolute(get().home.as_ref()?.join("routine-armed")).ok()
}

/// Takes `<home>/routines.lock` once, held until the app exits: another instance then has none
/// until it starts again.
fn routines_locked(home: &Path) -> bool {
    static HELD: OnceLock<Option<fs::File>> = OnceLock::new();
    let take = || {
        use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
        let flags = libc::O_NOFOLLOW;
        let mut open = fs::OpenOptions::new();
        let file =
            open.write(true).create(true).mode(0o600).custom_flags(flags).open(home.join("routines.lock")).ok()?;
        (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(file)
    };
    HELD.get_or_init(take).is_some()
}

/// Where the global skills are, for the Skills section and `$skill`: the user's home and the
/// runners' config folders (`$CLAUDE_CONFIG_DIR`, `$CODEX_HOME`). In a test run the folders of
/// `$OTTOSPACE_SKILLS_HOME`, else none (a test never reads the user's skills).
pub fn skills_globals() -> Option<ottospace_routines::skills::Globals> {
    let named = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return named("OTTOSPACE_SKILLS_HOME").map(|home| ottospace_routines::skills::Globals::of_home(&home));
    }
    let runners = ottospace_sessions::config_dirs();
    Some(ottospace_routines::skills::Globals { home: named("HOME"), claude: runners.claude, codex: runners.codex })
}

/// The settings' `repos` as the Repos section last changed them: each entry as named, and pinned.
static NAMED: Mutex<Option<Vec<(String, bool)>>> = Mutex::new(None);

/// The file's `repos` as it is now, for an act on the list to start from: an entry written by
/// hand since the start stays. Not read (no file, not a list of entries): as before.
pub fn reread_repos() {
    let Some(Ok(entries)) = settings_text().map(|text| repos_of(&text)) else { return };
    if let Ok(mut named) = NAMED.lock() {
        *named = Some(entries.iter().map(|entry| (entry.path().to_string(), entry.pinned())).collect());
    }
}

/// Where repositories are looked for now, on any thread: each entry's folder.
pub fn repo_roots() -> Vec<PathBuf> {
    repo_dirs().dirs.into_iter().map(|dir| PathBuf::from(dir.path)).collect()
}

/// The model's entries changed: later reads of the list look there.
pub fn set_repo_roots(dirs: &RepoDirs) {
    if let Ok(mut named) = NAMED.lock() {
        *named = Some(dirs.dirs.iter().map(|dir| (dir.text.clone(), dir.pinned)).collect());
    }
}

/// Where sessions are read from: `session_dirs` in the settings, else `~/.claude` and `~/.codex`
/// (an app started from the Dock has no `CLAUDE_CONFIG_DIR` to go by). `None`: nothing is read,
/// because `"sessions": false` says so, or because this is a test run whose settings name no
/// directory: a test never reads the user's own sessions.
pub fn session_dirs() -> Option<ConfigDirs> {
    let settings = &get().settings;
    let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
    if settings.sessions == Some(false) || (test_run && settings.session_dirs.is_none()) {
        return None;
    }
    let named = settings.session_dirs.clone().unwrap_or_default();
    let path = |dir: &String| PathBuf::from(expand_home(dir, &user_home()));
    // In a test run a runner the settings leave out has no directory, not the user's.
    let default = |dir: &str| (!test_run).then(|| dir.to_string());
    let claude = named.claude.unwrap_or_else(|| default("~/.claude").into_iter().collect());
    let codex = named.codex.or_else(|| default("~/.codex"));
    Some(ConfigDirs { claude: claude.iter().map(path).collect(), codex: codex.as_ref().map(path) })
}

/// How many of a terminal's last lines the layout file keeps: `workbook_scrollback_lines` in the
/// settings, else 500, at most 2000. 0: none.
pub fn workbook_lines() -> usize {
    let lines = live().workbook_scrollback_lines.map(|lines| lines as usize);
    lines.unwrap_or(ottospace_core::workbook::HISTORY_LINES).min(ottospace_core::workbook::MAX_HISTORY_LINES)
}

/// Where tasks are kept: `tasks` in the settings (a relative path is inside the user's folder),
/// else `tasks` in the user's folder. `None`: nothing is kept.
pub fn tasks_dir() -> Option<PathBuf> {
    let home = get().home.as_ref()?;
    let dir = get().settings.tasks.as_deref().map_or_else(|| "tasks".to_string(), |dir| expand_home(dir, &user_home()));
    Some(home.join(dir)) // `join` keeps an absolute path as it is
}

/// Where captures are kept: `materials` in the user's folder, whatever `tasks` says. Not in the
/// tasks folder, which may be a notes repository that is shared: a picture of a window is not
/// for there. `None`: nothing is kept.
pub fn materials_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("materials"))
}

/// Where what agents did in the desktop's windows is kept for the user (`audit`): `audit` in the user's folder,
/// private. `None`: none is kept (a test run that named no folder).
pub fn audit_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("audit"))
}

/// Where tasks' evidence is kept: `evidence/<task>/` in the user's folder, private, each a copy
/// and `index.json`. Not in the tasks folder, which may be shared. `None`: none is kept (a test
/// run that named no folder), so none is attached.
pub fn evidence_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("evidence"))
}

/// Every task's kept evidence: each `<task>/index.json`, its records of that task alone.
pub fn load_evidence() -> Vec<ottospace_core::evidence::Proof> {
    let Some(entries) = evidence_dir().and_then(|dir| fs::read_dir(dir).ok()) else { return Vec::new() };
    use ottospace_core::evidence::{Kind, MAX_SNIPPET_BYTES};
    let read = |task: u32, dir: PathBuf| {
        let bytes = crate::collect::read_plain(&dir.join("index.json"), 1 << 20)?;
        let kept: Vec<ottospace_core::evidence::Proof> = serde_json::from_slice(&bytes).ok()?;
        // A snippet kept before its record held its lines: read from its copy.
        let lines = move |mut p: ottospace_core::evidence::Proof| {
            if p.kind == Kind::Snippet && p.text.is_none() && !p.file.contains('/') {
                let bytes = crate::collect::read_plain(&dir.join(&p.file), MAX_SNIPPET_BYTES as u64);
                p.text = bytes.map(|b| String::from_utf8_lossy(&b).into_owned());
            }
            p
        };
        Some(kept.into_iter().filter(move |p| p.task == task).map(lines))
    };
    let task = |e: &fs::DirEntry| e.file_name().to_str()?.parse::<u32>().ok();
    entries.flatten().filter_map(|e| read(task(&e)?, e.path())).flatten().collect()
}

/// Writes a task's `index.json` (0600), then removes the copies of those that went (`gone`): only
/// theirs, never another attach's still on its way to the index.
pub fn save_evidence(task: u32, kept: &[ottospace_core::evidence::Proof], gone: &[String]) -> io::Result<()> {
    let Some(dir) = evidence_dir().map(|dir| dir.join(task.to_string())) else { return Ok(()) };
    let text = serde_json::to_string_pretty(kept).map_err(io::Error::other)? + "\n";
    write_mode(&dir, "index.json", text.as_bytes(), Some(0o600))?;
    // A copy's name is the shell's own (`<at>-<n>.<ext>`): never a path.
    for file in gone.iter().filter(|file| !file.contains('/') && !file.starts_with('.')) {
        removed(fs::remove_file(dir.join(file)))?;
    }
    Ok(())
}

/// Where the exact words of what sent a task its messages are kept (`dispatch::written`): `runs` in
/// the user's folder, private, one `<task>.json` each. Not in the tasks folder, which may be shared:
/// they quote other tasks. `None`: none is kept.
fn runs_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("runs"))
}

/// How long a private file outlives its task's file: a tasks folder on another branch, or another
/// folder tried in the settings, is not a deleted task.
const RUNS_DAYS: u64 = 30;

/// Puts back into `tasks` the words kept in `dir`. A file no task of `numbers` (each task file's, read
/// or not) has had for `RUNS_DAYS` is a deleted task's: removed.
fn load_runs(dir: &Path, tasks: &mut [Task], numbers: &BTreeSet<u32>, now: std::time::SystemTime) {
    let files = fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path());
    for path in files.filter(|path| path.extension().is_some_and(|ext| ext == "json")) {
        let number = path.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.parse::<u32>().ok());
        let Some(id) = number else { continue };
        if let Some(task) = tasks.iter_mut().find(|task| task.id == id) {
            let bytes = crate::collect::read_plain(&path, 2 << 20).unwrap_or_default();
            ottospace_core::dispatch::put_back(task, &bytes);
        } else if !numbers.contains(&id) {
            let written = fs::symlink_metadata(&path).and_then(|meta| meta.modified()).unwrap_or(now);
            if stale(written, written, now, std::time::Duration::from_secs(RUNS_DAYS * 24 * 60 * 60)) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

/// Writes a task's private words and what waits in it, if its file has others; a dismissed task keeps none.
fn save_runs(dir: &Path, task: &Task) -> io::Result<()> {
    let name = format!("{}.json", task.id);
    if task.dismissed {
        return removed(fs::remove_file(dir.join(name)));
    }
    let kept = crate::collect::read_plain(&dir.join(&name), 2 << 20);
    // None has words here: nothing to put in place of a file not read, but what waited is answered.
    let text = if task.waits.is_none() && task.runs.iter().all(ottospace_core::dispatch::Run::bare) {
        let Some(rest) = kept.as_deref().and_then(|kept| ottospace_core::dispatch::answered(task, kept)) else {
            return Ok(());
        };
        rest
    } else {
        ottospace_core::dispatch::written(task, kept.as_deref())
    };
    if kept.is_some_and(|kept| kept == text) {
        return Ok(());
    }
    write_mode(dir, &name, &text, Some(0o600))
}

/// Where pasted images wait for their message: `images` in the user's folder, private, each
/// `<id>.<kind>` (`tasks::Pasted`), removed once nothing holds it. `None`: no image is kept, so none
/// is pasted (a test run that named no folder).
pub fn images_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("images"))
}

/// Where an agent puts a picture to show the user: `shared` in the user's folder, private. A chat
/// draws a picture there as it draws one of the task's checkout (`![alt](path)`); nothing else of
/// the disk. `None`: none (a test run that named no folder).
pub fn shared_dir() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("shared"))
}

/// How long a picture stays in `shared_dir`: older ones go at start.
const SHARED_DAYS: u64 = 7;

/// At start: `shared_dir` made (private), and the files put in it more than `SHARED_DAYS` ago
/// removed: its top level only, a link itself and never what it points at, never a folder.
/// "Put in" is the later of its change and its contents' time: a picture moved in keeps an older
/// modified time.
pub fn tidy_shared() {
    use std::os::unix::fs::DirBuilderExt;
    let Some(dir) = shared_dir() else { return };
    if fs::symlink_metadata(&dir).is_ok_and(|meta| !meta.is_dir()) {
        return;
    }
    let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
    // Private also when it was there before.
    let _ = fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let old = std::time::Duration::from_secs(SHARED_DAYS * 24 * 60 * 60);
    for entry in entries.flatten() {
        use std::os::unix::fs::MetadataExt;
        let Ok(meta) = fs::symlink_metadata(entry.path()) else { continue };
        let changed = std::time::UNIX_EPOCH + std::time::Duration::from_secs(meta.ctime().max(0) as u64);
        let modified = meta.modified().unwrap_or(changed);
        if !meta.is_dir() && stale(modified, changed, std::time::SystemTime::now(), old) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// A file in `shared_dir` is older than `old`: put in (the later of its contents' time and its
/// change, as `mv` keeps the first) that long before `now`. One from the future is not.
fn stale(
    modified: std::time::SystemTime,
    changed: std::time::SystemTime,
    now: std::time::SystemTime,
    old: std::time::Duration,
) -> bool {
    now.duration_since(modified.max(changed)).is_ok_and(|age| age > old)
}

/// What the tasks folder held at start.
#[derive(Default)]
pub struct Kept {
    pub tasks: Vec<Task>,
    /// Files named `*.json` that are not a task of that number.
    pub unread: usize,
    /// The highest number among `<number>.json` files, read or not: new tasks start above it,
    /// so a file that could not be read is never overwritten.
    pub highest: u32,
    /// The folder could not be listed. Nothing must be written into it: what it holds is unknown.
    pub error: Option<String>,
}

/// Reads the tasks folder. A file counts as a task only if it is `<id>.json` for the id inside:
/// a copy (`5 copy.json`) must not stand in for the task it was copied from.
pub fn load_tasks() -> Kept {
    let Some(dir) = tasks_dir() else { return Kept::default() };
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Kept::default(), // nothing kept yet
        Err(err) => return Kept { error: Some(format!("tasks: {}: {err}", dir.display())), ..Kept::default() },
    };
    let files = entries.flatten().map(|entry| entry.path());
    let files = files.filter(|path| path.extension().is_some_and(|ext| ext == "json"));
    // A regular file only, not a pipe, which would hang the read; and under 2 MiB: room for the
    // new-task box's text (`MAX_PROMPT`, as typed and as its body), its queued messages and its drafts.
    let read = |path: &PathBuf| {
        let meta = fs::metadata(path).ok()?;
        (meta.is_file() && meta.len() < 2 << 20).then(|| fs::read_to_string(path).ok()).flatten()
    };
    let mut kept = Kept::default();
    let mut numbers = BTreeSet::new();
    for path in files {
        let number = path.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.parse::<u32>().ok());
        kept.highest = kept.highest.max(number.unwrap_or(0));
        numbers.extend(number);
        let task = read(&path).and_then(|text| serde_json::from_str::<Task>(&text).ok());
        match task.filter(|task| Some(task.id) == number) {
            Some(task) => kept.tasks.push(task),
            None => kept.unread += 1,
        }
    }
    if let Some(dir) = runs_dir() {
        load_runs(&dir, &mut kept.tasks, &numbers, std::time::SystemTime::now());
    }
    kept
}

/// Writes `text` to `name` in `dir`, whole or not at all: beside the file, synced, then renamed
/// over it. The folder and the file are the user's alone: a title or a directory can be private.
/// A file that is there keeps its mode.
fn write_whole(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    write_private(dir, name, text.as_bytes())
}

/// As `write_whole`, for any bytes: a capture's picture.
pub fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    write_mode(dir, name, bytes, None)
}

/// As `write_private`; `mode`: the file's, else the one there keeps its own.
pub fn write_mode(dir: &Path, name: &str, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    if !dir.is_dir() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let kept = || fs::metadata(dir.join(name)).map(|meta| meta.permissions().mode() & 0o777).unwrap_or(0o600);
    let mode = mode.unwrap_or_else(kept);
    // The process id keeps two running ottospaces from writing one draft.
    let draft = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let write = || {
        let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)?;
        file.write_all(bytes)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        // On disk before it takes the old file's place: a crash leaves one or the other, whole.
        file.sync_all()?;
        fs::rename(&draft, dir.join(name))
    };
    let moved = write();
    if moved.is_err() {
        let _ = fs::remove_file(&draft);
    }
    moved
}

/// Removes drafts of `settings.json` an ottospace that crashed left in the user's folder
/// (`.settings.json.<pid>.tmp`), once they are a minute old: not one being written now.
pub fn remove_stale_drafts() {
    let Some(home) = get().home.as_ref() else { return };
    let old = |path: &PathBuf| {
        let age = fs::metadata(path).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
        age.is_some_and(|age| age.as_secs() >= 60)
    };
    let draft = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        name.starts_with(".settings.json.") && name.ends_with(".tmp")
    };
    let entries = fs::read_dir(home).into_iter().flatten().flatten().map(|entry| entry.path());
    for path in entries.filter(|path| draft(path) && old(path)) {
        let _ = fs::remove_file(path);
    }
}

/// Writes one task to `<id>.json` in the tasks folder, and its runs' words to their private file (`save_runs`).
pub fn save_task(task: &Task) -> io::Result<()> {
    let Some(dir) = tasks_dir() else { return Ok(()) };
    // Its private words failing keeps none of the task's file back: said after it.
    let words = runs_dir().map_or(Ok(()), |dir| save_runs(&dir, task));
    // Less of a reference than the session knows: the folder may be shared.
    // Its queued messages' words too: only here (`Task::file_json`).
    let text = serde_json::to_string_pretty(&task.file_json()).map_err(io::Error::other)? + "\n";
    write_whole(&dir, &format!("{}.json", task.id), &text)?;
    words
}

/// Writes the Repos list's entries, in order, as `repos` in `settings.json`, as the file is now:
/// read again here, so a key written since the start (by hand, by another ottospace) stays.
/// Nothing is written in a test run that named no folder, or if the file would not change.
/// `Err`: the file could not be read as settings, its `repos` is not a list of entries, or it is
/// a link to nowhere. It is left as it is.
pub fn save_repos(dirs: &[RepoDir]) -> Result<(), String> {
    save_settings(|text| with_repos(text, dirs))
}

/// Sets one key of `settings.json` to `value`, as `save_repos` writes its list.
pub fn save_value(key: &str, value: &serde_json::Value) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_value(text, key, value))
}

/// Sets the theme chosen in `settings.json` as the file is now (`settings::with_theme`).
pub fn save_theme(theme: &ottospace_core::model::themes::Choice, light: bool) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_theme(text, theme, light))
}

/// Sets `dictation.translate`, a `yes` to that runner or a no, in `settings.json` as the file is now: a model set by
/// hand since stays.
pub fn save_dictation_translate(yes: Option<RunnerId>) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_dictation_translate(text, yes))
}

/// Sets `window_layouts.<app>` in `settings.json` as the file is now: other apps' stay.
pub fn save_window_layouts(app: &str, layouts: &[ottospace_core::window_layout::Layout]) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_window_layouts(text, app, layouts))
}

/// Sets `desktop_grants.<app>` in `settings.json` as the file is now: other apps' stay.
pub fn save_desktop_grant(app: &str, level: ottospace_core::agent_mode::Level) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_desktop_grant(text, app, level))
}

/// Adds `repo` to `language_repos` in `settings.json` as the file is now.
pub fn save_language_repo(repo: &str) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_language_repo(text, repo))
}

/// Sets `workers.interfaces` in `settings.json` as the file is now: a port set by hand stays.
pub fn save_workers_interfaces(interfaces: &[String]) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_workers_interfaces(text, interfaces))
}

/// Makes `change` to web profile `name`'s rule in `web_profiles`, from the file as it is now.
pub fn save_profile_rule(name: &str, change: ottospace_core::profile_rules::Change) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_profile_rule(text, name, change))
}

/// Sets `features.<name>` in `settings.json`, as `save_value` sets a key.
pub fn save_feature(name: &str, on: bool) -> Result<(), String> {
    save_settings(|text| ottospace_core::settings::with_feature(text, name, on))
}

/// `settings.json` made over by `edit`, from the file as it is now.
fn save_settings(edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let Some(home) = get().home.as_ref() else { return Ok(()) };
    let file = home.join("settings.json");
    let (file, dir, name) = linked_file(file)?;
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err.to_string()),
    };
    let new = edit(&text)?;
    if new == text { Ok(()) } else { write_whole(&dir, &name, &new).map_err(|err| err.to_string()) }
}

/// Where `file` is written, its folder and its name. Through a link to the file it names: one kept elsewhere stays
/// linked. A link to nowhere is not replaced by a file: where it points is the user's to mend.
pub fn linked_file(file: PathBuf) -> Result<(PathBuf, PathBuf, String), String> {
    let linked = fs::symlink_metadata(&file).is_ok_and(|meta| meta.file_type().is_symlink());
    let file = match fs::canonicalize(&file) {
        Ok(target) => target,
        Err(_) if linked => return Err("it is a link to a file that is not there".into()),
        Err(_) => file,
    };
    match (file.parent().map(Path::to_path_buf), file.file_name().and_then(|name| name.to_str()).map(String::from)) {
        (Some(dir), Some(name)) => Ok((file, dir, name)),
        _ => Err("no place for the file".into()),
    }
}

/// True if marks are kept between runs: not in a test run that named no folder.
pub fn keeps_marks() -> bool {
    get().home.is_some()
}

/// The text of `marks.json` in the user's folder. `None`: no file, or nothing is kept. The
/// error names a file that could not be read; it must then be left as it is.
pub fn read_marks() -> Result<Option<String>, String> {
    let Some(file) = get().home.as_ref().map(|home| home.join("marks.json")) else { return Ok(None) };
    match fs::metadata(&file) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
        // A small regular file only: not a pipe, which would hang the read.
        Ok(meta) if !meta.is_file() || meta.len() > 1_048_576 => Err("not a file of marks".into()),
        Ok(_) => fs::read_to_string(&file).map(Some).map_err(|err| err.to_string()),
    }
}

/// Writes `marks.json`, as `save_task` writes a task.
pub fn save_marks(text: &str) -> io::Result<()> {
    let Some(home) = get().home.as_ref() else { return Ok(()) };
    write_whole(home, "marks.json", text)
}

/// `keys.json`: how much each key is used. `None`: no file, nothing is kept, or not a small
/// plain file of text.
pub fn read_keys() -> Option<String> {
    let file = get().home.as_ref()?.join("keys.json");
    let most = ottospace_core::key_use::MAX_FILE_BYTES as u64;
    String::from_utf8(crate::collect::read_plain(&file, most)?).ok()
}

/// `projects.json`: the Projects order and open times. Default: none kept, no file, or not a
/// small plain file that reads.
pub fn read_projects() -> ottospace_core::projects::Kept {
    let file = get().home.as_ref().map(|home| home.join("projects.json"));
    let bytes = file.and_then(|file| crate::collect::read_plain(&file, ottospace_core::projects::MAX_FILE_BYTES));
    bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Writes `projects.json`, as `save_task` writes a task. Nothing in a test run that named no folder.
pub fn save_projects(kept: &ottospace_core::projects::Kept) -> io::Result<()> {
    let Some(home) = get().home.as_ref() else { return Ok(()) };
    let text = serde_json::to_string_pretty(kept).map_err(io::Error::other)? + "\n";
    write_whole(home, "projects.json", &text)
}

/// `focus.json`: the weeks' focus as the user set it. Nothing read in a test run that named no folder.
pub fn read_focus() -> ottospace_core::focus::Kept {
    let file = get().home.as_ref().map(|home| home.join("focus.json"));
    let bytes = file.and_then(|file| crate::collect::read_plain(&file, 256 * 1024));
    bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Writes `focus.json` (0600), whole or not at all. Nothing in a test run that named no folder.
pub fn save_focus(kept: &ottospace_core::focus::Kept) -> io::Result<()> {
    let Some(home) = get().home.as_ref() else { return Ok(()) };
    let text = serde_json::to_string_pretty(kept).map_err(io::Error::other)? + "\n";
    write_mode(home, "focus.json", text.as_bytes(), Some(0o600))
}

/// `routines.json` as it is now: the routines armed. None: no file, or not a small plain file, or
/// another instance keeps it (`routines_locked`).
pub fn routine_arms_bytes() -> Option<Vec<u8>> {
    let file = get().home.as_ref().filter(|home| routines_locked(home))?.join("routines.json");
    // With a full board of notes (`routine_board`), well under this.
    crate::collect::read_plain(&file, 1024 * 1024)
}

/// Writes `routines.json` (0600), whole or not at all, and gives what it wrote. Nothing in a test
/// run that named no folder, or in an instance without `routines.lock`: its copy is an old one.
pub fn save_routine_arms(kept: &ottospace_core::routines::Kept) -> io::Result<Option<Vec<u8>>> {
    let Some(home) = get().home.as_ref().filter(|home| routines_locked(home)) else { return Ok(None) };
    let text = serde_json::to_string_pretty(kept).map_err(io::Error::other)? + "\n";
    write_mode(home, "routines.json", text.as_bytes(), Some(0o600))?;
    Ok(Some(text.into_bytes()))
}

/// `later.json`: the person's consent to start tasks at their time (`ottospace_core::later`).
/// Beside the tasks, never in their folder: a task file is not consent. None or unreadable: none.
/// None too in an instance without `routines.lock`: one instance a home fires times, as routines.
pub fn read_later_arms() -> Option<Vec<ottospace_core::later::Arm>> {
    let home = get().home.as_ref().filter(|home| routines_locked(home))?;
    let bytes = crate::collect::read_plain(&home.join("later.json"), LATER_MOST);
    Some(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default())
}

/// Where unsaved text is kept in case of a crash (`unsaved.rs`). `None`: nothing is (a test run that
/// named no folder, or an instance without `routines.lock`).
pub fn unsaved_dir() -> Option<PathBuf> {
    Some(get().home.as_ref().filter(|home| routines_locked(home))?.join("unsaved"))
}

/// `apps.json`: what the user let each app do (`ottospace_core::applets::grants`). None or unreadable: nothing.
/// None too in an instance without `routines.lock`: one instance a home keeps it, another asks again.
pub fn read_applet_grants() -> Option<ottospace_core::applets::grants::Kept> {
    let home = get().home.as_ref().filter(|home| routines_locked(home))?;
    serde_json::from_slice(&crate::collect::read_plain(&home.join("apps.json"), LATER_MOST)?).ok()
}

/// Writes `apps.json` (0600), whole or not at all. Nothing in a test run that named no folder, or in an
/// instance without `routines.lock`.
pub fn save_applet_grants(kept: &ottospace_core::applets::grants::Kept) -> io::Result<()> {
    let Some(home) = get().home.as_ref().filter(|home| routines_locked(home)) else { return Ok(()) };
    let text = serde_json::to_string_pretty(kept).map_err(io::Error::other)? + "\n";
    if text.len() as u64 > LATER_MOST {
        return Err(io::Error::other("too large"));
    }
    write_mode(home, "apps.json", text.as_bytes(), Some(0o600))
}

/// `later.json`'s and `apps.json`'s largest size, read or written: a bigger one is refused, never written to be lost.
const LATER_MOST: u64 = 16 * 1024 * 1024;

/// Writes `later.json` (0600), whole or not at all. Nothing in a test run that named no folder, or
/// in an instance without `routines.lock`.
pub fn save_later_arms(arms: &[ottospace_core::later::Arm]) -> io::Result<()> {
    let Some(home) = get().home.as_ref().filter(|home| routines_locked(home)) else { return Ok(()) };
    let text = serde_json::to_string_pretty(arms).map_err(io::Error::other)? + "\n";
    if text.len() as u64 > LATER_MOST {
        return Err(io::Error::other("too large"));
    }
    write_mode(home, "later.json", text.as_bytes(), Some(0o600))
}

/// Writes `keys.json`, as `save_task` writes a task. Nothing in a test run that named no folder.
pub fn save_keys(text: &str) -> io::Result<()> {
    let Some(home) = get().home.as_ref() else { return Ok(()) };
    write_whole(home, "keys.json", text)
}

/// A removal or a move of a file that is not there succeeded: it is gone.
pub fn removed(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// `layout.json` in the user's folder: the tabs and layout kept between runs. `None`: nothing
/// is kept (a test run that named no folder), or `restore_layout` is off.
fn layout_file() -> Option<PathBuf> {
    get().settings.restore_layout.unwrap_or(true).then(layout_path).flatten()
}

/// Where `layout.json` is, whether it is kept or not.
fn layout_path() -> Option<PathBuf> {
    Some(get().home.as_ref()?.join("layout.json"))
}

/// True if the layout is kept between runs.
pub fn keeps_layout() -> bool {
    layout_file().is_some()
}

/// True if an app a restored pane names may be started: `restore_apps`, default off.
pub fn restores_apps() -> bool {
    get().settings.restore_apps.unwrap_or(false)
}

/// The text of `layout.json`. `None`: no file, or nothing is kept. The error: it is there and
/// is not a small plain file (a link, a pipe, too large) or not text.
pub fn read_layout() -> Result<Option<String>, String> {
    let Some(file) = layout_file() else { return Ok(None) };
    match fs::symlink_metadata(&file) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
        Ok(_) => {}
    }
    let most = ottospace_core::layout_file::MAX_FILE_BYTES as u64;
    let bytes = crate::collect::read_plain(&file, most).ok_or(format!("not a plain file of at most {most} bytes"))?;
    String::from_utf8(bytes).map(Some).map_err(|_| "not text".into())
}

/// Writes `layout.json`, as `save_task` writes a task: whole and renamed into place, but always
/// 0600: it may hold terminal text.
pub fn save_layout(text: &str) -> io::Result<()> {
    let Some(file) = layout_file() else { return Ok(()) };
    let dir = file.parent().ok_or_else(|| io::Error::other("no folder"))?;
    write_mode(dir, "layout.json", text.as_bytes(), Some(0o600))
}

/// Puts `layout.json` aside as `layout.json.<end>` (`bad`; an older one is replaced), or with
/// `None` removes it and the copy set aside, whatever `restore_layout` says: both may hold
/// terminal text.
pub fn layout_aside(end: Option<&str>) -> io::Result<()> {
    let Some(file) = layout_path() else { return Ok(()) };
    let bad = file.with_extension("json.bad");
    match end {
        Some(end) => removed(fs::rename(&file, file.with_extension(format!("json.{end}")))),
        None => removed(fs::remove_file(&file)).and(removed(fs::remove_file(bad))),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_shared_file_goes_once_put_in_a_week_ago_even_moved_in_with_an_older_time() {
        use std::time::{Duration, SystemTime};
        let (now, day) = (SystemTime::now(), Duration::from_secs(24 * 60 * 60));
        let week = 7 * day;
        assert!(super::stale(now - 9 * day, now - 8 * day, now, week));
        // Moved in yesterday: its contents' time is old, its change is new. It stays.
        assert!(!super::stale(now - 30 * day, now - day, now, week));
        assert!(!super::stale(now - day, now - day, now, week));
        assert!(!super::stale(now + day, now + day, now, week), "from the future: kept");
    }
    use super::*;
    use crate::scratch::Scratch;

    /// A worktrees folder not made yet, through a link: resolved as far as it is there.
    #[test]
    fn a_folder_not_made_yet_is_resolved_as_far_as_it_is_there() {
        let scratch = Scratch::dir(&format!("ottospace-config-resolved-{}", std::process::id()));
        let real = scratch.canonicalize().unwrap();
        fs::create_dir_all(real.join("a")).unwrap();
        std::os::unix::fs::symlink(real.join("a"), real.join("l")).unwrap();
        assert_eq!(resolved(&scratch.join("l/new/x")), real.join("a/new/x"));
    }

    /// A task's words are the user's alone, come back at the next start, and go with it.
    #[test]
    fn a_tasks_runs_are_kept_apart_from_its_file_and_go_with_it() {
        use ottospace_core::dispatch::{self, Handover, Run, What};
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::dir(&format!("ottospace-config-runs-{}", std::process::id()));
        let dir = scratch.join("runs");
        let mut task: Task =
            serde_json::from_value(serde_json::json!({ "id": 5, "title": "a", "state": "captured" })).unwrap();
        save_runs(&dir, &task).unwrap();
        assert!(!dir.exists(), "none to keep");
        let said = Some(dispatch::Exact::new("look at login", 100));
        let handover = Handover { from: "claude".into(), summary: "half done".into(), said, started: None };
        let what = What::Handover(handover);
        let run = Run { n: 0, at: 1, to: "codex".into(), before: None, what, fresh: false, fold: None };
        dispatch::keep(&mut task.runs, run);
        save_runs(&dir, &task).unwrap();
        let file = dir.join("5.json");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // As its own file has it, then with its words again.
        let mut read = [task.for_file()];
        assert!(read[0].runs[0].bare());
        let now = std::time::SystemTime::now();
        load_runs(&dir, &mut read, &BTreeSet::from([5]), now);
        assert_eq!(read[0].runs, task.runs);
        // One read without its words writes nothing over them.
        save_runs(&dir, &task.for_file()).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("login"));
        // Dismissed, none; taken back, they are written again.
        let mut gone = task.clone();
        gone.dismissed = true;
        save_runs(&dir, &gone).unwrap();
        save_runs(&dir, &gone).unwrap();
        assert!(!file.exists());
        save_runs(&dir, &task).unwrap();
        // What waited is answered: it goes, though the task has no other words.
        let entry = serde_json::json!([{ "filed": null, "waits": { "words": "secret" } }]);
        fs::write(&file, entry.to_string()).unwrap();
        save_runs(&dir, &task.for_file()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "[]");
        save_runs(&dir, &task).unwrap();
        // Its file cannot be read, or is only just gone (another folder tried): kept. Long gone: removed.
        let later = now + std::time::Duration::from_secs(31 * 24 * 60 * 60);
        load_runs(&dir, &mut [], &BTreeSet::from([5]), later);
        load_runs(&dir, &mut [], &BTreeSet::from([6]), now);
        assert!(file.exists());
        load_runs(&dir, &mut [], &BTreeSet::new(), later);
        assert!(!file.exists());
    }
}
