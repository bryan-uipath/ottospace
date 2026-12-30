//! A provider's machines as workers (`docs/ai/remote-workers/plan.md` §9): the commands the user's settings
//! name (`workers.providers`) list them, set one up over SSH, and carry its link: a reverse forward from a
//! port of the machine's own loopback to this Mac's listener, kept up while it is paired. Each command
//! is an argv, run by no shell here, the machine's checked id its one word from a listing; each script
//! a constant; what is said to the machine goes by stdin. Never runs by itself but for the forward of
//! a machine the user set up, and to ask what is signed in there once its link is up. A test run's programs are named by a full path, never found.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::capture::plain;
use ottospace_core::clone::{AT, RAN, Remote};
use ottospace_core::hosts::{self, Ask, Gh, Host, HostId, Login, Stage};
use ottospace_core::runner::RunnerId;
use ottospace_core::settings::{Provider, expand_home};
use ottospace_core::workers::Access;
use ottospace_link::Key;
use ottospace_worker_core::variables;

use super::keys;

/// How long one SSH command may take, its connection made; the upload has longer.
const TIMEOUT: Duration = Duration::from_secs(60);
const UPLOAD: Duration = Duration::from_secs(5 * 60);
/// How long a provider may take to make a machine, or delete one.
const MAKE: Duration = Duration::from_secs(40 * 60);
const DELETE: Duration = Duration::from_secs(10 * 60);
/// How long an editor may take to open: a provider may prepare the machine for it first.
const EDITOR: Duration = Duration::from_secs(10 * 60);
/// A clone: its worker gives up at 30 minutes, and says so.
const CLONES: Duration = Duration::from_secs(31 * 60);
/// How often a clone's progress is taken; its worker says it less often, and again while it stays: one missed is made up for.
const TOLD_EVERY: Duration = Duration::from_millis(200);
/// A forward down is tried again after this, doubling to `RETRY_MOST`; one that held `HELD`, from the
/// start again.
const RETRY: Duration = Duration::from_secs(2);
const RETRY_MOST: Duration = Duration::from_secs(60);
const HELD: Duration = Duration::from_secs(60);
/// A forward dropped stays this long: a removed worker is told over it first.
const LINGER: Duration = Duration::from_secs(3);
/// What is kept of a program's words, and of a list: more is said, never cut.
const MOST: u64 = 64 * 1024;
const LIST_MOST: u64 = 4 * 1024 * 1024;

/// The machine's worker, where it is kept there; and the user's service manager, which SSH may not name.
const THERE: &str = r#"d="$HOME/.local/share/ottospace"; b="$d/ottospace-worker"; export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"; "#;
/// What it is, and the checksum of the worker it has (none: empty). Marked: a shell's own greeting may
/// come first.
const CHECK: &str = r#"echo "is:$(uname -sm)"; echo "has:$(sha256sum "$b" 2>/dev/null | cut -c1-64)""#;
/// The worker from stdin, whole or not at all: `SUM` is this build's checksum.
const INSTALL: &str = r#"mkdir -p "$d" && n="$d/new.$$" && cat > "$n" && chmod 755 "$n" && [ "$(sha256sum < "$n" | cut -c1-64)" = SUM ] && mv "$n" "$b" || { rm -f "$n"; echo "the worker did not arrive whole" >&2; exit 1; }"#;
const JOIN: &str = r#""$b" join"#;
/// Lingering: it runs at boot, and once no SSH session is open.
const START: &str = r#"loginctl enable-linger 2>/dev/null; "$b" start-at-login on >/dev/null && systemctl --user daemon-reload && systemctl --user restart ottospace-worker"#;
/// Its `gh`: `github:in`, `out` or `none`. That asks GitHub nothing, and never renews a token (cut off, it would be lost): a `gh`
/// that does not know `--no-refresh` renews none.
const SIGNED_GITHUB: &str = r#"t() { gh auth token --hostname github.com "$@" >/dev/null 2>&1; }; if ! command -v gh >/dev/null; then echo github:none; elif t --no-refresh || t; then echo github:in; else echo github:out; fi"#;
/// Whether a task there finds each runner installed signed in (`claude:signed-in:yes` or `no`; `claude:none`: not installed), then its `gh`.
/// A worker from before a runner says nothing of it.
fn signed_script() -> String {
    let programs = RunnerId::ALL.iter().filter(|r| r.spec().confined.is_some()).map(|r| r.spec().terminal.program);
    let ask =
        |p| format!(r#"if command -v {p} >/dev/null; then echo "{p}:$("$b" signed-in {p})"; else echo {p}:none; fi; "#);
    programs.map(ask).chain([SIGNED_GITHUB.to_string()]).collect()
}
/// By a code typed on GitHub's page, no key pressed here: it says the code and waits. `git` there then
/// uses it too, or its terminal stays to say why not.
const SIGN_IN_GITHUB: &str = "GH_PROMPT_DISABLED=1 gh auth login --hostname github.com --git-protocol https --web && { gh auth setup-git --hostname github.com || { echo; echo 'Signed in, but git there cannot use it. Press return to close.'; read -r _; }; }";
const CLONE: &str = r#""$b" clone"#;
/// What agents there may do: its own worker changes its policy, as its user, whom SSH proved.
/// Claude is not named: a worker from before levels takes `full` and `ask` alone, and means it.
fn access_script(runner: RunnerId, access: Access) -> String {
    let named = if runner == RunnerId::Claude { String::new() } else { format!(" {}", runner.name()) };
    format!(r#""$b" access {}{named}"#, access.id())
}
/// What every task there gets in its environment: `.env` text on stdin, never in an argument. Each answers
/// with the names, a line each: `variable:NAME`.
const VARS: &str = r#""$b" variables"#;
const CARRY: &str = r#"exec "$b" carry"#;

pub(crate) enum News {
    Listed(String, Box<Provider>, Result<Vec<Host>, String>),
    /// A machine made, or deleted.
    Done(Ask, Result<(), String>),
    Cloned(HostId, Result<(), String>),
    /// A line its worker printed as it clones that repository.
    CloneSaid(HostId, Remote, String),
    /// Whether each runner, then its `gh`, are signed in there, if it said.
    Signed(HostId, u64, BTreeMap<RunnerId, Option<bool>>, Option<Gh>),
    /// The names of a machine's variables now, for that ask.
    Vars(u64, Result<Vec<String>, String>),
    /// Of a set-up, and the SSH command it runs by: changed since, it is another machine's.
    SetUp(HostId, Vec<String>, SetUp),
}

/// `why`, unless a program between quoted a value it was given: that is said to nobody.
fn unquoted(why: String, all: &[variables::Variable]) -> String {
    let mut parts = all.iter().flat_map(|v| v.value.lines()).map(str::trim).filter(|part| part.len() > 2);
    if parts.any(|part| why.contains(part)) { "not set: the machine refused them".into() } else { why }
}

/// What `variables` is asked to do.
pub(crate) enum Vars {
    List,
    Set(Vec<variables::Variable>),
    Remove(String),
}

pub(crate) enum SetUp {
    At(Stage),
    Joined(Box<Joined>),
    Failed(String),
}

/// A machine set up: what its worker said of itself, and the pairing both sides now hold.
pub(crate) struct Joined {
    pub host: Host,
    pub key: Key,
    pub pairing: Key,
    pub os: String,
    pub arch: String,
}

/// What a set-up needs from this Mac.
pub(crate) struct Setup {
    pub host: Host,
    pub provider: Provider,
    pub main: Key,
    pub name: String,
}

/// What the providers' commands are doing, and the forwards up.
pub(crate) struct Machines {
    tx: Sender<News>,
    rx: Receiver<News>,
    forwards: Vec<Forward>,
}

/// Why a machine's worker refused, for its row.
fn worker_said(why: String) -> String {
    match why.contains("usage: ottospace-worker") {
        true => "its worker is an older one: Set up again… first".into(),
        // Its program's name says nothing here.
        false => why.strip_prefix("ottospace-worker: ").unwrap_or(&why).to_string(),
    }
}

impl Default for Machines {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, forwards: Vec::new() }
    }
}

impl Machines {
    pub(crate) fn news(&self) -> Vec<News> {
        self.rx.try_iter().collect()
    }

    pub(crate) fn list(&self, key: String, provider: Box<Provider>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let listed = command(&provider.list)
                .and_then(|list| run_most(list, &[], TIMEOUT, LIST_MOST))
                .and_then(|json| hosts::parse(&key, &provider, &json));
            let _ = tx.send(News::Listed(key, provider, listed));
            ottospace_mac::wake::post();
        });
    }

    /// The provider's `create`, or its `delete` or `editor` of one, to its end.
    pub(crate) fn act(&self, ask: Ask, provider: Box<Provider>) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (argv, within) = match &ask {
                Ask::Create(_) => (provider.create.clone(), MAKE),
                Ask::Delete(host) => (provider.delete_argv(&host.id), DELETE),
                Ask::Editor(host) => (provider.editor_argv(&host.id), EDITOR),
                Ask::Connect(_) | Ask::Levels(..) | Ask::Access(..) | Ask::Remove(_) | Ask::Tree(..) => return,
            };
            let done = argv.ok_or_else(|| "no command for it".to_string()).and_then(|argv| command(&argv));
            let done = done.map(|mut run| {
                // The editor may keep what it is started with: its own terminals would lose their colours.
                if matches!(ask, Ask::Editor(_)) {
                    run.env_remove("NO_COLOR");
                }
                run
            });
            let done = done.and_then(|run| run_most(run, &[], within, LIST_MOST)).map(drop);
            let _ = tx.send(News::Done(ask, done));
            ottospace_mac::wake::post();
        });
    }

    /// `repo` cloned on `host` by its worker, which then shares it.
    pub(crate) fn clone_on(&self, host: HostId, repo: Remote, provider: Provider) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ask = format!("{}\n", serde_json::json!({ "repo": repo.slug(), "progress": true }));
            let (says, at) = (tx.clone(), host.clone());
            let mut wanted = told();
            let heard = move |line: &str| {
                if !wanted(line, Instant::now()) {
                    return;
                }
                let _ = says.send(News::CloneSaid(at.clone(), repo.clone(), line.to_string()));
                ottospace_mac::wake::post();
            };
            // Held open: its end, this app's too, ends the clone there. A dead link is noticed.
            let alive = ["-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4"];
            let done = ssh(&provider, &host, &alive, CLONE);
            let done = done.and_then(|clone| run_with(clone, ask.as_bytes(), CLONES, MOST, Some(Box::new(heard))));
            let _ = tx.send(News::Cloned(host, done.map(drop).map_err(worker_said)));
            ottospace_mac::wake::post();
        });
    }

    /// `host`'s variables: listed, `set` from `.env` text, or one removed.
    pub(crate) fn variables(&self, host: HostId, ask: u64, does: Vars, provider: Provider) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (script, all) = match does {
                Vars::List => (VARS.to_string(), Vec::new()),
                Vars::Set(all) => (format!("{VARS} set"), all),
                // A plain name: `refused` checked it.
                Vars::Remove(name) => (format!("{VARS} remove {name}"), Vec::new()),
            };
            let text = variables::write(&all);
            // As many names as it keeps, each on its line.
            let said = unattended(&provider, &host, &[], &script)
                .and_then(|it| run_most(it, text.as_bytes(), TIMEOUT, LIST_MOST));
            let names = |said: String| {
                let names = said.lines().filter_map(|l| l.trim().strip_prefix("variable:"));
                names.filter(|name| variables::refused(name).is_none()).map(String::from).collect()
            };
            let _ = tx.send(News::Vars(ask, said.map(names).map_err(|why| unquoted(worker_said(why), &all))));
            ottospace_mac::wake::post();
        });
    }

    /// `host`'s worker told what `runner` may do there unasked.
    pub(crate) fn access(&self, (host, runner, access): (HostId, RunnerId, Access), provider: Provider) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let done = unattended(&provider, &host, &[], &access_script(runner, access));
            let done = done.and_then(|run_it| run(run_it, &[], TIMEOUT)).map(drop).map_err(worker_said);
            let _ = tx.send(News::Done(Ask::Access(host, runner, access), done));
            ottospace_mac::wake::post();
        });
    }

    /// Asks a machine set up whether its runners and its `gh` are signed in there.
    pub(crate) fn signed(&self, host: HostId, ask: u64, provider: Provider) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let said = unattended(&provider, &host, &[], &signed_script()).and_then(|asked| run(asked, &[], TIMEOUT));
            let said = said.unwrap_or_default();
            let answer = |mark: &str| said.lines().find_map(|l| l.trim().strip_prefix(mark));
            let runner = |r: RunnerId| match answer(&format!("{}:", r.spec().terminal.program))? {
                "signed-in:yes" => Some((r, Some(true))),
                "signed-in:no" => Some((r, Some(false))),
                "none" => Some((r, None)),
                _ => None,
            };
            let runners = RunnerId::ALL.into_iter().filter_map(runner).collect();
            let github = match answer("github:") {
                Some("in") => Some(Gh::In),
                Some("out") => Some(Gh::Out),
                Some("none") => Some(Gh::Absent),
                _ => None,
            };
            let _ = tx.send(News::Signed(host, ask, runners, github));
            ottospace_mac::wake::post();
        });
    }

    /// Sets a machine up on a thread of its own, each step said.
    pub(crate) fn connect(&self, setup: Setup) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (id, ssh) = (setup.host.id.clone(), setup.provider.ssh.clone());
            let say = |news| {
                let _ = tx.send(News::SetUp(id.clone(), ssh.clone(), news));
                ottospace_mac::wake::post();
            };
            say(match set_up(setup, |stage| say(SetUp::At(stage))) {
                Ok(joined) => SetUp::Joined(Box::new(joined)),
                Err(why) => SetUp::Failed(why),
            });
        });
    }

    /// One forward for each of `wanted`, to `port` here for the main `main`; the rest end.
    pub(crate) fn keep(&mut self, wanted: &[(HostId, Provider)], port: u16, main: Key) {
        let same =
            |f: &Forward, (host, provider): &(HostId, Provider)| f.host == *host && f.provider.reaches_as(provider);
        self.forwards.retain(|f| f.port == port && f.main == main && wanted.iter().any(|w| same(f, w)));
        for want in wanted {
            if !self.forwards.iter().any(|f| same(f, want)) {
                self.forwards.push(Forward::start(want.0.clone(), want.1.clone(), port, main));
            }
        }
    }

    pub(crate) fn drop_forwards(&mut self) {
        self.forwards.clear();
    }

    /// Why `host`'s forward is down, once it failed.
    pub(crate) fn why(&self, host: &HostId) -> Option<String> {
        let forward = self.forwards.iter().find(|f| f.host == *host)?;
        forward.why.lock().ok()?.clone()
    }
}

/// A provider's program: a path (`~/` the user's home), or a name on `PATH`, else where Homebrew's and
/// npm's are: an app started from the Dock has a short `PATH`. A test run's is a full path.
fn find(program: &str) -> Option<PathBuf> {
    let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
    if test_run && !program.starts_with('/') {
        return None;
    }
    if program.contains('/') {
        let path = PathBuf::from(expand_home(program, &crate::config::user_home()));
        return Some(path).filter(|p| p.is_absolute() && p.is_file());
    }
    let mut dirs: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".local/bin"));
        let versions = std::fs::read_dir(home.join(".nvm/versions/node")).into_iter().flatten().flatten();
        dirs.extend(versions.map(|v| v.path().join("bin")));
    }
    dirs.into_iter().filter(|dir| dir.is_absolute()).map(|dir| dir.join(program)).find(|p| p.is_file())
}

/// `argv` with its program's own folder first on `PATH`: npm's `node` is beside it.
fn command(argv: &[String]) -> Result<Command, String> {
    let (name, args) = argv.split_first().ok_or("no command")?;
    let program = find(name).ok_or_else(|| format!("{} was not found on this Mac", plain(name, 80)))?;
    let mut command = Command::new(&program);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = program.parent().map(Path::to_path_buf).into_iter().chain(std::env::split_paths(&path));
    // Never the folder it was started in.
    let dirs = dirs.filter(|dir| dir.is_absolute());
    if let Ok(path) = std::env::join_paths(dirs) {
        command.env("PATH", path);
    }
    command.env("NO_COLOR", "1").args(args);
    Ok(command)
}

/// The provider's SSH command, running `script` on `host`.
fn ssh(provider: &Provider, host: &HostId, options: &[&str], script: &str) -> Result<Command, String> {
    command(&provider.ssh_argv(&host.id, options, &format!("{THERE}{script}")))
}

/// `ssh`, by itself: `check` first, as signed out it might open a browser to sign in, uninvited; signed
/// out since, `CI` says nobody is there to answer.
fn unattended(provider: &Provider, host: &HostId, options: &[&str], script: &str) -> Result<Command, String> {
    if let Some(check) = &provider.check {
        run(command(check)?, &[], TIMEOUT)?;
    }
    let mut ssh = ssh(provider, host, options, script)?;
    ssh.env("CI", "1");
    Ok(ssh)
}

/// The argv of a terminal at the sign-in on `host`: its program's folder, its full path, its words.
pub(crate) fn sign_in(provider: &Provider, host: &HostId, login: Login) -> Result<Vec<String>, String> {
    let script = match login {
        Login::Runner(runner) => format!(r#""$b" login {}"#, runner.spec().terminal.program),
        Login::GitHub => SIGN_IN_GITHUB.to_string(),
    };
    terminal(provider, host, &script)
}

/// The argv of a terminal at a login shell on `host`, as `sign_in`'s.
pub(crate) fn shell(provider: &Provider, host: &HostId) -> Result<Vec<String>, String> {
    terminal(provider, host, r#"exec "${SHELL:-/bin/sh}" -l"#)
}

fn terminal(provider: &Provider, host: &HostId, script: &str) -> Result<Vec<String>, String> {
    // A dead link is noticed, and said: never a terminal that only hangs.
    let options = ["-t", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4"];
    let mut argv = provider.ssh_argv(&host.id, &options, &format!("{THERE}{script}"));
    let name = argv.first_mut().ok_or("no command")?;
    let program = find(name).ok_or_else(|| format!("{} was not found on this Mac", plain(name, 80)))?;
    *name = program.to_string_lossy().into_owned();
    argv.insert(0, program.parent().unwrap_or(Path::new("/bin")).to_string_lossy().into_owned());
    Ok(argv)
}

/// The Linux worker this build carries: in the app's Resources; a dev build's, where
/// `cargo build --release --target x86_64-unknown-linux-musl` leaves it. A test run: `OTTOSPACE_WORKER_LINUX`.
fn worker() -> Result<PathBuf, String> {
    let found = if std::env::var_os("OTTOSPACE_E2E").is_some() {
        std::env::var_os("OTTOSPACE_WORKER_LINUX").map(PathBuf::from).filter(|p| p.is_file())
    } else {
        let exe = std::env::current_exe().and_then(|exe| exe.canonicalize()).map_err(|e| e.to_string())?;
        let up = |n: usize| exe.ancestors().nth(n).map(Path::to_path_buf);
        let app = up(2).map(|contents| contents.join("Resources/ottospace-worker-x86_64-linux"));
        let dev = up(2).map(|target| target.join("x86_64-unknown-linux-musl/release/ottospace-worker"));
        // A dev web bundle: `<target>/web/ottospace.app`.
        let web = up(5).map(|target| target.join("x86_64-unknown-linux-musl/release/ottospace-worker"));
        app.into_iter().chain(dev).chain(web).find(|p| p.is_file())
    };
    found.ok_or_else(|| "this build of Taloplex carries no Linux worker: install the app (osi install)".into())
}

/// Checked, installed if it has another build's, paired, started.
fn set_up(setup: Setup, at: impl Fn(Stage)) -> Result<Joined, String> {
    let Setup { host, provider, main, name } = setup;
    let there = |script: &str, input: &[u8], within| run(ssh(&provider, &host.id, &[], script)?, input, within);
    let worker = std::fs::read(worker()?).map_err(|e| format!("the Linux worker: {e}"))?;
    let sum = sha256(&worker);
    at(Stage::Checking);
    let said = there(CHECK, &[], TIMEOUT)?;
    let marked = |mark: &str| said.lines().find_map(|l| l.trim().strip_prefix(mark)).unwrap_or_default();
    let what = marked("is:");
    // A test run's machine is this Mac.
    if what != "Linux x86_64" && std::env::var_os("OTTOSPACE_E2E").is_none() {
        return Err(format!("it is {}: the worker is for Linux x86_64", plain(what, 40)));
    }
    if marked("has:") != sum {
        at(Stage::Installing);
        there(&INSTALL.replace("SUM", &sum), &worker, UPLOAD)?;
    }
    at(Stage::Pairing);
    let pairing = keys::random().ok_or("no random bytes for a pairing")?;
    let ask = serde_json::json!({ "main": main, "name": name, "pairing": pairing });
    let said = there(JOIN, format!("{ask}\n").as_bytes(), TIMEOUT)?;
    #[derive(serde::Deserialize)]
    struct Said {
        key: Key,
        /// The one asked for, or, paired already, the one it has.
        pairing: Key,
        os: String,
        arch: String,
    }
    // Its last line: a login shell may have said something first.
    let said: Said = (said.lines().next_back())
        .and_then(|line| serde_json::from_str(line).ok())
        .ok_or("its worker said something this Taloplex does not read")?;
    at(Stage::Starting);
    there(START, &[], TIMEOUT)?;
    let (os, arch) = (plain(&said.os, 16), plain(&said.arch, 16));
    Ok(Joined { host, key: said.key, pairing: said.pairing, os, arch })
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The line of `err` that says why: the last that is no warning.
fn reason(err: &str) -> Option<String> {
    let lines = err.lines().map(|l| plain(l, 200));
    lines.filter(|l| !l.is_empty() && !l.starts_with("Warning: ")).last()
}

/// A child and all it started (a provider's program runs `ssh`), ended when dropped.
struct Group(Child);

impl Group {
    fn spawn(mut command: Command) -> Result<Self, String> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
        command.spawn().map(Self).map_err(|e| format!("it did not start: {e}"))
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            // SAFETY: its own group, its leader not yet reaped.
            unsafe { libc::killpg(self.0.id() as i32, libc::SIGKILL) };
        }
        let _ = self.0.wait();
    }
}

/// `command` given `input`, to its end within `within`: what it printed, or why not.
fn run(command: Command, input: &[u8], within: Duration) -> Result<String, String> {
    run_most(command, input, within, MOST)
}

fn run_most(command: Command, input: &[u8], within: Duration, most: u64) -> Result<String, String> {
    run_with(command, input, within, most, None)
}

/// Which of a clone's lines are passed on: its command once, git's line each `TOLD_EVERY` at most. A machine
/// that prints without end fills no queue.
fn told() -> impl FnMut(&str, Instant) -> bool {
    let (mut ran, mut last) = (false, None::<Instant>);
    move |line, now| {
        if line.starts_with(RAN) {
            return !std::mem::replace(&mut ran, true);
        }
        let due = line.starts_with(AT) && last.is_none_or(|at| now.duration_since(at) >= TOLD_EVERY);
        if due {
            last = Some(now);
        }
        due
    }
}

/// Given each line a command prints, as it does.
type Heard = Box<dyn FnMut(&str) + Send>;

/// `heard`: its lines go there, none is returned or counted, and its stdin stays open until it ends.
fn run_with(
    command: Command,
    input: &[u8],
    within: Duration,
    most: u64,
    heard: Option<Heard>,
) -> Result<String, String> {
    let hold = heard.is_some();
    let mut child = Group::spawn(command)?;
    let (ended, held) = channel::<()>();
    if let Some(mut stdin) = child.0.stdin.take() {
        let input = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
            if hold {
                let _ = held.recv();
            }
        });
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.map(|pipe| pipe.take(most).read_to_end(&mut bytes));
            let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        rx
    };
    let out = match heard {
        None => read(child.0.stdout.take().map(|p| Box::new(p) as _)),
        Some(heard) => {
            let (tx, rx) = mpsc::channel();
            let out = child.0.stdout.take();
            std::thread::spawn(move || {
                let _ = out.map(|out| lines(out, heard));
                let _ = tx.send(String::new());
            });
            rx
        }
    };
    let err = read(child.0.stderr.take().map(|p| Box::new(p) as _));
    let deadline = Instant::now() + within;
    let status = loop {
        match child.0.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            None => return Err(format!("no answer in {} seconds", within.as_secs())),
        }
    };
    drop(ended);
    let said = |rx: Receiver<String>| rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let out = said(out);
    match status.success() {
        _ if out.len() as u64 >= most => Err(format!("it printed more than {} KB", most / 1024)),
        true => Ok(out),
        false => Err(reason(&said(err)).unwrap_or_else(|| format!("the command ended with {status}"))),
    }
}

/// A machine's forward, kept up on a thread of its own until dropped.
struct Forward {
    host: HostId,
    provider: Provider,
    port: u16,
    main: Key,
    stop: Arc<AtomicBool>,
    why: Arc<Mutex<Option<String>>>,
}

impl Drop for Forward {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Forward {
    fn start(host: HostId, provider: Provider, port: u16, main: Key) -> Self {
        let (stop, why) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let (id, by, stopped, says) = (host.clone(), provider.clone(), stop.clone(), why.clone());
        std::thread::spawn(move || {
            again(&stopped.clone(), || {
                let ended = carry(&by, &id, port, &main, &stopped, &says);
                if let Ok(mut why) = says.lock() {
                    *why = Some(ended);
                }
                ottospace_mac::wake::post();
            });
        });
        Self { host, provider, port, main, stop, why }
    }
}

/// `session` over and over until `stopped`, a wait between.
pub(super) fn again(stopped: &AtomicBool, mut session: impl FnMut()) {
    let mut wait = RETRY;
    while !stopped.load(Ordering::Relaxed) {
        let began = Instant::now();
        session();
        if began.elapsed() >= HELD {
            wait = RETRY;
        }
        let until = Instant::now() + wait;
        while Instant::now() < until && !stopped.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        wait = (wait * 2).min(RETRY_MOST);
    }
}

/// A port of the machine's for this forward: another each time, as its SSH server may hold a dead
/// session's for minutes. Below Linux's own (32768 on).
fn forward_port() -> Option<u16> {
    let random = keys::random()?;
    Some(20_000 + u16::from_le_bytes([random[0], random[1]]) % 12_000)
}

/// Each line of `from` to its end, one with no end in pieces: the machine's words fill no memory.
fn lines(from: impl Read, mut each: impl FnMut(&str)) {
    let (mut from, mut line) = (BufReader::new(from), Vec::new());
    while from.by_ref().take(4096).read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        each(String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
}

/// One SSH session: the forward, and `carry`, which has the worker dial it. Returns why it ended.
fn carry(
    provider: &Provider,
    host: &HostId,
    port: u16,
    main: &Key,
    stop: &AtomicBool,
    why: &Arc<Mutex<Option<String>>>,
) -> String {
    let Some(there) = forward_port() else { return "no random bytes for a port".into() };
    let forward = format!("127.0.0.1:{there}:127.0.0.1:{port}");
    let ask = serde_json::json!({ "main": main, "addr": format!("127.0.0.1:{there}") });
    let why = why.clone();
    hold(provider, host, &["-R", &forward], CARRY, Some(ask.to_string()), stop, move |line| {
        if let (true, Ok(mut why)) = (line == "carrying", why.lock()) {
            *why = None;
        }
    })
}

/// One SSH session with the forward `forward`, running `script`, given the line `ask`: until it ends, or
/// `stop`. `heard`: each line it prints. Its stdin stays open here: this app gone, however, it ends there,
/// and the forward with it. Returns why it ended.
pub(super) fn hold(
    provider: &Provider,
    host: &HostId,
    forward: &[&str],
    script: &str,
    ask: Option<String>,
    stop: &AtomicBool,
    heard: impl FnMut(&str) + Send + 'static,
) -> String {
    let kept = ["-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3"];
    let ssh = unattended(provider, host, &[&kept[..], forward].concat(), script);
    // Dropped as it was checked: another may have its place, so its port is never said.
    if stop.load(Ordering::Relaxed) {
        return String::new();
    }
    let mut child = match ssh.and_then(Group::spawn) {
        Ok(child) => child,
        Err(why) => return why,
    };
    let stdin: Option<ChildStdin> = child.0.stdin.take().and_then(|mut stdin| {
        if let Some(ask) = ask {
            writeln!(stdin, "{ask}").ok()?;
        }
        Some(stdin)
    });
    if let Some(out) = child.0.stdout.take() {
        std::thread::spawn(move || lines(out, heard));
    }
    let last = Arc::new(Mutex::new(String::new()));
    if let Some(err) = child.0.stderr.take() {
        let last = last.clone();
        std::thread::spawn(move || {
            lines(err, |line| {
                if let (Some(line), Ok(mut last)) = (reason(line), last.lock()) {
                    *last = line;
                }
            });
        });
    }
    let mut until: Option<Instant> = None;
    while until.is_none_or(|until| Instant::now() < until) {
        if until.is_none() && stop.load(Ordering::Relaxed) {
            until = Some(Instant::now() + LINGER);
        }
        match child.0.try_wait() {
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            _ => break,
        }
    }
    drop(stdin);
    let said = last.lock().map(|last| last.clone()).unwrap_or_default();
    if said.is_empty() { "the SSH session ended".into() } else { said }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_its_own_last_line_never_a_warning() {
        let err = "Warning: no setup yet\nremote port forwarding failed\u{7}\n\n";
        assert_eq!(reason(err).as_deref(), Some("remote port forwarding failed"));
        assert_eq!(reason("Warning: x\n"), None);
    }

    #[test]
    fn a_refusal_that_quotes_a_value_is_not_repeated() {
        let all = variables::parse("KEY='made-up\nsecond line'\nN=1").unwrap();
        assert_eq!(unquoted("line 1 is refused".into(), &all), "line 1 is refused");
        assert!(!unquoted("sh: second line: not found".into(), &all).contains("second"));
    }

    #[test]
    fn a_command_is_given_its_input_and_a_slow_one_is_ended() {
        let sh = |script: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]);
            c
        };
        assert_eq!(run(sh("cat; echo no >&2"), b"hello", TIMEOUT).as_deref(), Ok("hello"));
        assert_eq!(run(sh("echo why >&2; exit 3"), b"", TIMEOUT), Err("why".into()));
        let long = |most| run_most(sh("head -c 100000 /dev/zero | tr '\\0' x"), b"", TIMEOUT, most);
        assert!(long(MOST).is_err_and(|e| e.contains("more than 64 KB")));
        assert_eq!(long(LIST_MOST).map(|out| out.len()), Ok(100_000));
        assert!(run(sh("sleep 30"), b"", Duration::from_millis(100)).is_err_and(|e| e.contains("no answer")));
    }

    #[test]
    fn a_commands_lines_are_heard_as_it_runs_its_stdin_open() {
        let mut c = Command::new("/bin/sh");
        // Ends only once its first line was heard: its stdin's end would end `read` with no word.
        c.args(["-c", "read -r a; echo \"at: $a\"; read -r b && exit 1; echo end"]);
        let (tx, rx) = channel();
        let heard: Heard = Box::new(move |line| drop(tx.send(line.to_string())));
        let ran = std::thread::spawn(move || run_with(c, b"x\n", Duration::from_secs(1), MOST, Some(heard)));
        assert_eq!(rx.recv_timeout(TIMEOUT).as_deref(), Ok("at: x"));
        assert_eq!(ran.join().unwrap(), Err("no answer in 1 seconds".into()), "its stdin was open");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_machine_that_prints_without_end_is_heard_now_and_then() {
        let (mut wanted, now) = (told(), Instant::now());
        assert!(wanted("ran: gh", now) && !wanted("ran: gh", now), "its command once");
        assert!(wanted("at: 1%", now) && !wanted("at: 2%", now) && !wanted("noise", now + TOLD_EVERY));
        assert!(wanted("at: 3%", now + TOLD_EVERY));
    }

    #[test]
    fn a_line_with_no_end_is_read_in_pieces() {
        let mut seen = Vec::new();
        lines(format!("carrying\n{}", "x".repeat(9000)).as_bytes(), |l| seen.push(l.len()));
        assert_eq!(seen, [8, 4096, 4096, 808]);
    }

    /// The upload: whole, or nothing left behind.
    #[test]
    fn a_worker_cut_short_is_not_installed() {
        let home = std::env::temp_dir().join(format!("ottospace-hosts-{}", std::process::id()));
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        std::fs::create_dir_all(&home).unwrap();
        let home = Gone(home);
        let install = |bytes: &[u8]| {
            let mut c = Command::new("/bin/sh");
            // macOS has no `sha256sum` everywhere.
            let sum = "sha256sum() { shasum -a 256 \"$@\"; }; ";
            c.args(["-c", &format!("{sum}{THERE}{}", INSTALL.replace("SUM", &sha256(b"worker")))]).env("HOME", &home.0);
            run(c, bytes, TIMEOUT)
        };
        let dir = home.0.join(".local/share/ottospace");
        assert_eq!(install(b"work"), Err("the worker did not arrive whole".into()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(install(b"worker").as_deref(), Ok(""));
        assert_eq!(std::fs::read(dir.join("ottospace-worker")).unwrap(), b"worker");
    }
}
