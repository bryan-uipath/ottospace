//! A program run to its end off the main thread, as the Repos section runs git and gh: nothing on
//! its standard input, its output read up to a cap, killed if it takes too long.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// What it said: whether it succeeded, its standard output and error (each cut to `most` bytes).
pub struct Said {
    pub ok: bool,
    /// Its exit code; none: a signal ended it.
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

/// Program `name` in `PATH`, Homebrew's folders or `more`: an app started from the Dock has a short `PATH`.
pub fn installed(name: &str, more: &[PathBuf]) -> Option<PathBuf> {
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let dirs = path.into_iter().filter(|dir| dir.is_absolute());
    let dirs = dirs.chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from)).chain(more.iter().cloned());
    dirs.map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// Runs `command` (its argv and environment set by the caller) for at most `timeout`.
pub fn run(command: Command, timeout: Duration, most: u64) -> Result<Said, String> {
    run_until(command, timeout, most, &|| false)
}

/// `run`, killed as soon as `stop` says so (looked at while it waits).
pub fn run_until(mut command: Command, timeout: Duration, most: u64, stop: &dyn Fn() -> bool) -> Result<Said, String> {
    command.stdin(Stdio::null());
    run_fed(command, None, timeout, most, stop, false)
}

/// `run_until` in a process group of its own, killed whole as it ends: what it started goes too.
/// Its stdin is as the caller set it.
pub fn run_group(mut command: Command, timeout: Duration, most: u64, stop: &dyn Fn() -> bool) -> Result<Said, String> {
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    run_fed(command, None, timeout, most, stop, true)
}

/// `run` with `input` on its stdin: what must not be in an argv, which others may list.
pub fn run_with(command: Command, input: String, timeout: Duration, most: u64) -> Result<Said, String> {
    run_fed(command, Some(input), timeout, most, &|| false, false)
}

/// `run_with` and `run_until` at once.
pub fn run_fed(
    mut command: Command,
    input: Option<String>,
    timeout: Duration,
    most: u64,
    stop: &dyn Fn() -> bool,
    group: bool,
) -> Result<Said, String> {
    let name = command.get_program().to_string_lossy().rsplit('/').next().unwrap_or("program").to_string();
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|err| format!("{name}: {err}"))?;
    // Its stdin ends with the input: written on a thread, as a full pipe would hold this up.
    if let Some((mut stdin, input)) = child.stdin.take().zip(input) {
        std::thread::spawn(move || std::io::Write::write_all(&mut stdin, input.as_bytes()));
    }
    // Read on threads: a full pipe would hold the program up while this waits.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(most).read_to_end(&mut bytes);
            }
            let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        rx
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + timeout;
    // Looked at often first, then less: a git that ends in 5 ms is not waited on for 50.
    let mut pause = Duration::from_millis(1);
    let status = loop {
        // Its group is killed once it ended and before it is reaped: after, its id may be another's.
        let runs = group && alive(&child);
        if group && !runs {
            kill_group(&child);
        }
        match if runs { Ok(None) } else { child.try_wait() } {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline && !stop() => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(50));
            }
            Ok(None) => {
                if group {
                    kill_group(&child);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name} took longer than {} seconds", timeout.as_secs()));
            }
            Err(err) => return Err(format!("{name}: {err}")),
        }
    };
    // A process it left behind (a hook's `&`) may hold its pipes open: what came by then is enough.
    let done = |rx: mpsc::Receiver<String>| rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok(Said { ok: status.success(), code: status.code(), out: done(out), err: done(err) })
}

/// A program kept running, a line in and lines out: a group of its own, ended when dropped.
pub struct Lined {
    child: Child,
    /// Its stdin, written on a thread of its own: one that reads nothing holds nobody up.
    pub asks: Sender<String>,
    /// Ends as its output does.
    pub lines: Receiver<String>,
}

impl Lined {
    pub fn start(command: Command) -> std::io::Result<Self> {
        Self::start_answering(command, |_| None)
    }

    /// `start`; a line `answers` has an answer to gets it at once and is not in `lines`.
    pub fn start_answering(
        mut command: Command,
        answers: impl Fn(&str) -> Option<String> + Send + 'static,
    ) -> std::io::Result<Self> {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::process::CommandExt;
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
        let mut child = command.spawn()?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (send, lines) = channel();
        let (asks, asked) = channel::<String>();
        let back = asks.clone();
        std::thread::spawn(move || {
            for line in stdout.into_iter().flat_map(|stdout| BufReader::new(stdout).lines()).map_while(Result::ok) {
                let gone = match answers(&line) {
                    Some(answer) => back.send(answer).is_err(),
                    None => send.send(line).is_err(),
                };
                if gone {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let Some(mut stdin) = stdin else { return };
            for line in asked {
                if writeln!(stdin, "{line}").and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, asks, lines })
    }

    pub fn alive(&self) -> bool {
        alive(&self.child)
    }

    pub fn id(&self) -> i32 {
        self.child.id() as i32
    }
}

impl Drop for Lined {
    fn drop(&mut self) {
        kill_group(&self.child);
        let _ = self.child.wait();
    }
}

/// A program in a group of its own: dropped, it ends with all it started.
pub(crate) struct Group(Child);

impl Group {
    pub(crate) fn start(mut command: Command) -> std::io::Result<Self> {
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command.spawn().map(Self)
    }

    pub(crate) fn id(&self) -> i32 {
        self.0.id() as i32
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // Before it is waited for: until then its group is its own.
        kill_group(&self.0);
        let _ = self.0.wait();
    }
}

/// Still running. Asked without reaping it: until it is reaped, its id names no other group.
fn alive(child: &Child) -> bool {
    // SAFETY: `info` is a zeroed `siginfo_t` that `waitid` writes into; `WNOWAIT` leaves it unreaped.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let id = child.id() as libc::id_t;
    let waited = unsafe { libc::waitid(libc::P_PID, id, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
    waited == 0 && info.si_pid == 0
}

/// Kills the group `child` leads.
fn kill_group(child: &Child) {
    // SAFETY: a signal to the group this child leads.
    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
}

/// `git -C <dir>`: no prompt, and no environment that points it at another repository.
pub fn git(dir: &std::path::Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).env("GIT_TERMINAL_PROMPT", "0");
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
        command.env_remove(name);
    }
    command
}

/// The commit `dir`'s checkout is at: 40 or 64 hex digits (SHA-1 or SHA-256). `None`: git could not say.
pub fn git_head(dir: &std::path::Path) -> Option<String> {
    let mut git = git_read(dir);
    git.args(["rev-parse", "HEAD"]);
    let said = run(git, Duration::from_secs(5), 256).ok().filter(|said| said.ok)?;
    let head = said.out.trim();
    (matches!(head.len(), 40 | 64) && head.bytes().all(|b| b.is_ascii_hexdigit())).then(|| head.to_string())
}

/// `dir`'s checkout holds what is in no commit, or git could not say.
pub fn git_dirty(dir: &std::path::Path) -> bool {
    // No filter of the repository's config runs; of a submodule, whose config is its own, only its commit is looked at.
    let Some(mut git) = git_unfiltered(dir) else { return true };
    git.env("GIT_NO_LAZY_FETCH", "1");
    git.args(["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=dirty"]);
    run(git, Duration::from_secs(5), 1 << 20).ok().is_none_or(|said| !said.ok || !said.out.trim().is_empty())
}

/// Checkouts whose background reads find the objects of these folders too: a machine's worktree as last looked at
/// (`workers::looks`), kept out of the user's repository.
static ALSO: std::sync::Mutex<Vec<(std::path::PathBuf, std::path::PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// Each (checkout, objects) of `also`, in place of the ones before.
pub fn read_also(also: Vec<(std::path::PathBuf, std::path::PathBuf)>) {
    *ALSO.lock().unwrap_or_else(|held| held.into_inner()) = also;
}

/// `git` for a read in the background: no program the repository's own config or hooks name
/// (fsmonitor, an external diff, hooks), no system config or attributes, no pager, no optional lock.
pub fn git_read(dir: &std::path::Path) -> Command {
    let mut command = git(dir);
    let settings = [
        "core.fsmonitor=false",
        "core.untrackedCache=false",
        "core.hooksPath=/dev/null",
        "core.attributesFile=/dev/null",
        "diff.external=",
    ];
    for setting in settings {
        command.args(["-c", setting]);
    }
    command
        .args(["--no-pager", "--no-optional-locks"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_PAGER", "cat");
    let also = ALSO.lock().unwrap_or_else(|held| held.into_inner());
    let objects: Vec<_> = also.iter().filter(|(of, _)| of == dir).map(|(_, objects)| objects).collect();
    if let Some(objects) = (!objects.is_empty()).then(|| std::env::join_paths(objects).ok()).flatten() {
        command.env("GIT_ALTERNATE_OBJECT_DIRECTORIES", objects);
    }
    command
}

/// The hooks `dir`'s config names (`hook.<name>`), for `hooks_off`: `core.hooksPath` does not stop them.
pub fn config_hooks(dir: &std::path::Path, within: Duration) -> Result<Vec<String>, String> {
    let mut hooks = ottospace_moves::git::programs(dir, within)?;
    hooks.retain(|name| name.starts_with("hook."));
    Ok(hooks)
}

/// `hooks` do not run. By the environment: a hook's name may hold a `=`.
pub fn hooks_off(git: &mut Command, hooks: &[String]) {
    git.env("GIT_CONFIG_COUNT", hooks.len().to_string());
    for (n, hook) in hooks.iter().enumerate() {
        git.env(format!("GIT_CONFIG_KEY_{n}"), format!("{hook}.enabled"));
        git.env(format!("GIT_CONFIG_VALUE_{n}"), "false");
    }
}

/// A `git_read` that reads `dir`'s files with no filter the repository's own config names
/// (`filter.<name>.clean`, picked by its `.gitattributes`). The user's own, e.g. LFS, still run. None
/// where not every name is known for sure.
pub fn git_unfiltered(dir: &std::path::Path) -> Option<Command> {
    let mut command = git_read(dir);
    config_env(&mut command, &filters_off(dir)?);
    Some(command)
}

/// `git`, or what runs it, reads each (key, value) as its config's.
fn config_env(command: &mut Command, config: &[(String, String)]) {
    for (n, (key, value)) in config.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{n}"), key).env(format!("GIT_CONFIG_VALUE_{n}"), value);
    }
    command.env("GIT_CONFIG_COUNT", config.len().to_string());
}

/// The config that turns off each filter of the repository's own (`git_unfiltered`).
fn filters_off(dir: &std::path::Path) -> Option<Vec<(String, String)>> {
    let keys = own_keys(dir, r"^filter\.")?;
    let names: std::collections::BTreeSet<&str> =
        keys.iter().filter_map(|key| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0)).collect();
    let off = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
    let each = names.iter().flat_map(|name| off.map(|(key, value)| (format!("filter.{name}.{key}"), value.into())));
    Some(each.collect())
}

/// The keys like `pattern` the repository's own config sets. None: not every one is known for sure.
fn own_keys(dir: &std::path::Path, pattern: &str) -> Option<Vec<String>> {
    const MOST: u64 = 64 * 1024;
    let mut config = git_read(dir);
    // Bytes: in a UTF-8 locale a name that is not UTF-8 never matches, and is not listed.
    config.env("LC_ALL", "C");
    config.args(["config", "--show-scope", "--name-only", "-z", "--get-regexp", pattern]);
    let said = run(config, Duration::from_secs(5), MOST).ok()?;
    // Git fails with nothing said when there is none; cut, or a name not UTF-8: unknown.
    let none = said.out.is_empty() && said.err.trim().is_empty();
    if !(said.ok || none) || said.out.len() as u64 >= MOST || said.out.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    let words: Vec<&str> = said.out.split('\0').collect();
    let own = words.chunks_exact(2).filter(|pair| matches!(pair[0], "local" | "worktree"));
    Some(own.map(|pair| pair[1].to_string()).collect())
}

/// A submodule is checked out in `dir`, a worktree's top. None: git could not say.
fn has_submodule(dir: &std::path::Path) -> Option<bool> {
    const MOST: u64 = 64 << 20;
    let mut files = git_read(dir);
    files.args(["ls-files", "-s", "-z"]);
    let said = run(files, Duration::from_secs(10), MOST).ok().filter(|said| said.ok)?;
    let mut links = said.out.split('\0').filter(|line| line.starts_with("160000 "));
    let made = |line: &str| line.split_once('\t').is_some_and(|(_, path)| dir.join(path).join(".git").exists());
    ((said.out.len() as u64) < MOST).then(|| links.any(made))
}

/// The git that `command`, an agent that only reads `dir`, runs: it starts no program the repository's own config
/// names, and fetches nothing. `Err`: that can't be held to, why.
pub fn git_only_reads(command: &mut Command, dir: &std::path::Path) -> Result<(), String> {
    const UNKNOWN: &str = "git can't say which programs its worktree's config names";
    // Refused, not turned off: a diff would fail. `core.worktree`: the files read would be others.
    let refused = own_keys(dir, r"^(diff\.(external|.*\.(command|textconv))|core\.worktree)$").ok_or(UNKNOWN)?;
    if let Some(key) = refused.first() {
        return Err(format!("its repository's git config sets {key}"));
    }
    // In a submodule git reads its config alone, none of what is set here.
    if has_submodule(dir).ok_or(UNKNOWN)? {
        return Err("a submodule is checked out in its worktree".into());
    }
    let mut off = filters_off(dir).ok_or(UNKNOWN)?;
    // `core.hooksPath` does not stop those the config names.
    let hooks = own_keys(dir, r"^hook\.").ok_or(UNKNOWN)?;
    off.extend(hooks.iter().filter_map(|key| Some((format!("{}.enabled", key.rsplit_once('.')?.0), "false".into()))));
    let programs = r"^(merge\..*\.driver|trailer\..*\.(command|cmd)|tar\..*\.command|core\.alternaterefscommand)$";
    off.extend(own_keys(dir, programs).ok_or(UNKNOWN)?.into_iter().map(|key| (key, "false".into())));
    let own = [
        ("core.fsmonitor", "false"),
        ("core.hooksPath", "/dev/null"),
        ("log.showSignature", "false"),
        ("gpg.program", "false"),
        ("gpg.openpgp.program", "false"),
        ("gpg.x509.program", "false"),
        ("gpg.ssh.program", "false"),
    ];
    off.extend(own.map(|(key, value)| (key.into(), value.into())));
    config_env(command, &off);
    command.envs([
        ("GIT_PAGER", "cat"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        // No way to a remote is so named: none is used, nor the ssh or helper its config names.
        ("GIT_ALLOW_PROTOCOL", "none"),
    ]);
    Ok(())
}

/// A thread of its own that answers jobs with `read`, only the newest of those waiting (a
/// focus that moved on while git ran needs no read of the old one), and wakes the app for
/// each answer. It ends when either end is dropped.
pub fn newest<J, R>(read: impl Fn(J) -> R + Send + 'static) -> (Sender<J>, Receiver<R>)
where
    J: Send + 'static,
    R: Send + 'static,
{
    let (jobs, inbox) = channel::<J>();
    let (done, reads) = channel();
    std::thread::spawn(move || {
        while let Ok(job) = inbox.recv() {
            let job = inbox.try_iter().last().unwrap_or(job);
            if done.send(read(job)).is_err() {
                return;
            }
            ottospace_mac::wake::post();
        }
    });
    (jobs, reads)
}
