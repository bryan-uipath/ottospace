//! The driver against fake `claude` and `codex` scripts (`tests/fakes`) that replay hand-written
//! fixtures and record their argv and stdin: a turn with a permission asked and allowed, then a
//! turn interrupted, then stdin closed. No real CLI runs. Windows runs no `#!/bin/sh`: there each
//! fake is `tests/fakes/fake.rs`, by its role.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ottospace_agents::claude::{self, Claude};
use ottospace_agents::codex::{self, Codex};
use ottospace_agents::driver::Driver;
use ottospace_agents::{Answer, Argv, Event, Input, Process, Start, Wire};
use ottospace_core::transcript::Outcome;

const CLAUDE_SESSION: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";
const CODEX_THREAD: &str = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b";

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// A fresh folder for what the fake records, removed when the test ends, pass or fail.
fn record_dir(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("ottospace-agents-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

/// A folder removed on drop. Use it as a `&Path`.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// The fake named `role`.
#[cfg(unix)]
fn fake(role: &str) -> Command {
    Command::new(here().join("fakes").join(role))
}

#[cfg(windows)]
fn fake(role: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ottospace-agents-fake"));
    command.env("FAKE_ROLE", role);
    command
}

/// The fake in place of `argv.program`, with the table's arguments.
fn spawn(argv: &Argv, dir: &Path, protocol: impl Wire) -> Driver {
    let mut command = fake(argv.program);
    command.args(&argv.args).current_dir(dir);
    command.env("FAKE_DIR", dir).env("FAKE_FIXTURES", here().join("fixtures").join(argv.program));
    Driver::spawn(command, protocol).unwrap()
}

/// Events up to and including the first that `stop` picks.
fn until(driver: &Driver, stop: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let event = driver.events().recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("{seen:#?}"));
        let done = stop(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn texts(events: &[Event]) -> Vec<String> {
    let text = |event: &Event| match event {
        Event::TextDelta { text } => Some(format!("+{}", text.text())),
        Event::Text { text } => Some(format!("={}", text.text())),
        _ => None,
    };
    events.iter().filter_map(text).collect()
}

fn finished(outcome: Outcome) -> impl Fn(&Event) -> bool {
    move |event| *event == Event::TurnFinished { outcome: outcome.clone() }
}

/// One session's two turns: a permission round trip, then an interrupt, then stdin closed.
fn two_turns(driver: &mut Driver) -> (Vec<Event>, Vec<Event>) {
    driver.send(Input::Send { text: "Say hi".into(), images: vec![] }).unwrap();
    let mut first = until(driver, |event| matches!(event, Event::Permission { .. }));
    let Some(Event::Permission { ticket, .. }) = first.last().cloned() else { unreachable!() };
    driver.send(Input::Answer { ticket, answer: Answer::Allow }).unwrap();
    first.extend(until(driver, finished(Outcome::Completed)));

    driver.send(Input::Send { text: "Go on".into(), images: vec![] }).unwrap();
    let mut second = until(driver, |event| matches!(event, Event::TextDelta { .. }));
    driver.send(Input::Interrupt).unwrap();
    second.extend(until(driver, finished(Outcome::Interrupted)));
    driver.stop();
    second.extend(until(driver, |event| matches!(event, Event::Exited { .. })));
    (first, second)
}

fn lines(path: &Path) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(path).unwrap();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[test]
fn claude_asks_is_allowed_is_interrupted_and_exits() {
    let dir = record_dir("claude");
    let argv = claude::argv(Some("claude-opus-5-5"), &Start::New { id: CLAUDE_SESSION.into() }).unwrap();
    let mut driver = spawn(&argv, &dir, Claude::new());
    let (first, second) = two_turns(&mut driver);

    let started = Event::Started {
        session: Some(CLAUDE_SESSION.into()),
        model: Some("claude-opus-5-5".into()),
        mode: Some("default".into()),
    };
    assert_eq!(first[0], started);
    let (call, permission) = (first.iter().find_map(tool_start), first.iter().find_map(permission));
    assert_eq!(call.as_deref(), Some("Bash git status"));
    assert_eq!(permission.as_deref(), Some("Bash git status: command: git status --short"));
    assert!(first.iter().any(|event| matches!(event, Event::ToolEnd { failed: false, .. })));
    assert_eq!(
        texts(&first),
        [
            "+Let me look ",
            "+at the **status**.",
            "=Let me look at the **status**.",
            "=One file changed: `src/main.rs`. See [the docs](https://example.com/docs)."
        ]
    );
    let usage = Event::Usage { context: None, window: Some(1_000_000), cost_micro_usd: Some(12_300), output: None };
    assert!(first.contains(&usage), "{first:#?}");
    assert!(first.contains(&Event::Usage { context: Some(2322), window: None, cost_micro_usd: None, output: None }));
    let Some(Event::Exited { code, signal, stderr }) = second.last() else { panic!() };
    assert_eq!((*code, *signal, stderr.text()), (Some(3), None, "fake claude: stdin closed\n"));

    // argv is the table's, and no prompt is in it.
    let recorded = std::fs::read_to_string(dir.join("argv")).unwrap();
    assert_eq!(recorded.lines().collect::<Vec<_>>(), argv.args);
    assert!(!recorded.contains("Say hi"));
    // stdin: the message, the answer to the CLI's own request id, the next message, the interrupt.
    let sent = lines(&dir.join("stdin"));
    assert_eq!(sent.len(), 4, "{sent:#?}");
    assert_eq!(sent[0]["message"]["content"][0]["text"], "Say hi");
    assert_eq!(sent[1]["response"]["request_id"], "req-fixture-1");
    assert_eq!(sent[1]["response"]["response"]["behavior"], "allow");
    assert_eq!(sent[1]["response"]["response"]["updatedInput"]["command"], "git status --short");
    assert_eq!(sent[3]["request"]["subtype"], "interrupt");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn codex_asks_is_allowed_is_interrupted_and_exits() {
    let dir = record_dir("codex");
    let codex = Codex::new(&dir, Some("gpt-6-astra"), &Start::New { id: String::new() }).unwrap();
    let mut driver = spawn(&codex::argv(), &dir, codex);
    let (first, second) = two_turns(&mut driver);

    let started = Event::Started {
        session: Some(CODEX_THREAD.into()),
        model: Some("gpt-6-astra".into()),
        mode: Some("acceptEdits".into()),
    };
    assert_eq!(first[0], started, "{first:#?}");
    assert_eq!(first.iter().find_map(tool_start).as_deref(), Some("exec cargo test"));
    assert_eq!(
        first.iter().find_map(permission).as_deref(),
        Some("exec cargo test: command: cargo test\ncwd: /work/app")
    );
    assert!(first.iter().any(|event| matches!(event, Event::PermissionClosed { .. })));
    assert!(first.iter().any(|event| matches!(event, Event::ToolEnd { failed: false, .. })));
    assert_eq!(texts(&first), ["+Checking ", "+the tests.", "=Checking the tests."]);
    assert!(first.contains(&Event::Usage {
        context: Some(12_300),
        window: Some(272_000),
        cost_micro_usd: None,
        output: Some(300)
    }));
    let Some(Event::Exited { code, stderr, .. }) = second.last() else { panic!() };
    assert_eq!((*code, stderr.text()), (Some(4), "fake codex: stdin closed\n"));

    assert_eq!(std::fs::read_to_string(dir.join("argv")).unwrap(), "app-server\n");
    let sent = lines(&dir.join("stdin"));
    let methods: Vec<&str> = sent.iter().map(|line| line["method"].as_str().unwrap_or("(answer)")).collect();
    assert_eq!(
        methods,
        ["initialize", "initialized", "thread/start", "turn/start", "(answer)", "turn/start", "turn/interrupt"]
    );
    assert_eq!(sent[2]["params"]["cwd"], dir.to_str().unwrap());
    assert_eq!(sent[4], serde_json::json!({"id": "srv-fixture-1", "result": {"decision": "accept"}}));
    assert_eq!(sent[6]["params"], serde_json::json!({"threadId": CODEX_THREAD, "turnId": "turn-fixture-2"}));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A CLI that is not there: spawning fails, nothing hangs.
#[test]
fn a_missing_cli_is_an_error() {
    let command = Command::new("/nonexistent/claude");
    assert!(Driver::spawn(command, Claude::new()).is_err());
}

/// What the CLI started (a background command holding its stdout) ends with it, whether the CLI
/// is killed or exits by itself, and `Exited` still comes.
#[cfg(unix)]
#[test]
fn what_the_cli_started_ends_with_it() {
    for (name, script, killed) in [("kill", "exec cat", true), ("exit", "exit 5", false)] {
        let dir = record_dir(name);
        let mut command = Command::new("/bin/sh");
        let script = format!("sleep 1000 & echo $! >\"$FAKE_DIR/pid\"; {script}");
        command.args(["-c", &script]).env("FAKE_DIR", &*dir);
        let mut driver = Driver::spawn(command, Claude::new()).unwrap();
        let pid_file = dir.join("pid");
        while std::fs::read_to_string(&pid_file).map_or(true, |pid| !pid.ends_with('\n')) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let pid = std::fs::read_to_string(&pid_file).unwrap().trim().to_string();
        if killed {
            driver.kill().unwrap();
        }
        let events = until(&driver, |event| matches!(event, Event::Exited { .. }));
        let Some(Event::Exited { code, signal, .. }) = events.last() else { unreachable!() };
        assert_eq!((*code, *signal), if killed { (None, Some(libc::SIGKILL)) } else { (Some(5), None) });
        // Killed, it is a zombie until its new parent reaps it, which `kill -0` still finds (CI's Linux).
        // Nothing listed: gone, unless `ps` failed to read it and `kill -0` still finds it.
        let running = || {
            let stat = Command::new("ps").args(["-o", "stat=", "-p", &pid]).output().unwrap().stdout;
            match String::from_utf8_lossy(&stat).trim_start().chars().next() {
                Some(state) => state != 'Z',
                None => Command::new("/bin/kill")
                    .args(["-0", &pid])
                    .stderr(std::process::Stdio::null())
                    .status()
                    .unwrap()
                    .success(),
            }
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while running() {
            assert!(std::time::Instant::now() < deadline, "{name}: the background command {pid} still runs");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// As above, on Windows: its job ends what it started. Killed, it has no code (unix: a signal).
#[cfg(windows)]
#[test]
fn what_the_cli_started_ends_with_it() {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    for (name, then, killed) in [("kill", "cat", true), ("exit", "exit", false)] {
        let dir = record_dir(name);
        let mut command = fake("spawn");
        command.env("FAKE_DIR", &*dir).env("FAKE_THEN", then);
        let mut driver = Driver::spawn(command, Claude::new()).unwrap();
        let pid_file = dir.join("pid");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::fs::read_to_string(&pid_file).map_or(true, |pid| !pid.ends_with('\n')) {
            assert!(std::time::Instant::now() < deadline, "{name}: no pid from the fake");
            std::thread::sleep(Duration::from_millis(10));
        }
        let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        // SAFETY: a handle to wait on, closed below; null if the process is gone.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        assert!(!process.is_null(), "{name}: the child {pid} is not running");
        if killed {
            driver.kill().unwrap();
        } else {
            std::fs::write(dir.join("go"), "").unwrap();
        }
        let events = until(&driver, |event| matches!(event, Event::Exited { .. }));
        let Some(Event::Exited { code, signal, .. }) = events.last() else { unreachable!() };
        assert_eq!((*code, *signal), if killed { (None, None) } else { (Some(5), None) });
        // SAFETY: the handle opened above.
        let running = unsafe { WaitForSingleObject(process, 10_000) } == WAIT_TIMEOUT;
        unsafe { CloseHandle(process) };
        assert!(!running, "{name}: the child {pid} still runs");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// The CLI's exit is known when it is reaped, though a process it left in a group of its own
/// still holds stdout open, so `Exited` waits. Not on Windows: no descendant leaves its job.
#[cfg(unix)]
#[test]
fn the_cli_is_known_gone_before_its_stdout_closes() {
    let dir = record_dir("reaped");
    let mut command = Command::new("/bin/sh");
    // The child writes its pid once in its own group; the CLI exits only then, or its group's
    // kill would take the child first.
    let script = r#"perl -e 'setpgrp(0, 0); open(F, ">", "$ENV{FAKE_DIR}/pid.new"); print F "$$\n"; close F;
        rename("$ENV{FAKE_DIR}/pid.new", "$ENV{FAKE_DIR}/pid"); exec @ARGV' sleep 1000 </dev/null &
        while [ ! -e "$FAKE_DIR/pid" ]; do sleep 0.01; done; exit 0"#;
    command.args(["-c", script]).env("FAKE_DIR", &*dir);
    let driver = Driver::spawn(command, Claude::new()).unwrap();
    let mut waited = 0;
    while !driver.reaped() && waited < 500 {
        std::thread::sleep(Duration::from_millis(10));
        waited += 1;
    }
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap().trim().to_string();
    let exited = driver.events().try_iter().any(|event| matches!(event, Event::Exited { .. }));
    let _ = Command::new("/bin/kill").args(["-9", &pid]).status();
    assert!(driver.reaped() && !exited, "reaped after {waited} waits, Exited {exited}");
}

/// The CLI has no controlling terminal, even when ottospace was started from one: an
/// interactive login shell before it cannot take that terminal (`zsh -i` would).
#[cfg(unix)]
#[test]
fn the_cli_runs_in_a_session_of_its_own() {
    let dir = record_dir("session");
    let mut command = Command::new("/bin/sh");
    let script = r#"if (exec </dev/tty) 2>/dev/null; then echo tty; else echo none; fi >"$FAKE_DIR/tty""#;
    command.args(["-c", script]).env("FAKE_DIR", &*dir);
    let driver = Driver::spawn(command, Claude::new()).unwrap();
    until(&driver, |event| matches!(event, Event::Exited { .. }));
    assert_eq!(std::fs::read_to_string(dir.join("tty")).unwrap(), "none\n");
}

/// A permission request too long to read cannot be answered: the session ends, not hangs.
#[test]
fn an_unreadable_request_ends_the_session() {
    let driver = Driver::spawn(fake("huge-request"), Claude::new()).unwrap();
    let events = until(&driver, |event| matches!(event, Event::Exited { .. }));
    let error = Event::Error { kind: "oversized_request".into(), retrying: false };
    assert!(events.contains(&error), "{events:#?}");
    assert!(matches!(events.last(), Some(Event::Exited { code: None, .. })), "killed: {events:#?}");
}

/// A CLI that does not read its stdin never blocks a send: writes queue on their own thread.
#[test]
fn a_send_never_waits_on_the_cli() {
    #[cfg(unix)]
    let command = {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec sleep 1000"]);
        command
    };
    #[cfg(windows)]
    let command = fake("sleep");
    let mut driver = Driver::spawn(command, Claude::new()).unwrap();
    assert_eq!(driver.machine(), None);
    let big = "x".repeat(1 << 20);
    for _ in 0..8 {
        driver.send(Input::Send { text: big.clone(), images: vec![] }).unwrap();
    }
    driver.kill().unwrap();
    until(&driver, |event| matches!(event, Event::Exited { .. }));
}

/// Hands each line read back as an event, and sends text as a line: to see a line go through.
#[cfg(unix)]
struct Echo;

#[cfg(unix)]
impl Wire for Echo {
    fn opening(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn read(&mut self, line: &str) -> ottospace_agents::Output {
        ottospace_agents::Output { events: vec![Event::Unknown { kind: line.into() }], replies: vec![] }
    }
    fn write(&mut self, input: Input) -> Result<Vec<String>, ottospace_agents::Refused> {
        match input {
            Input::Send { text, .. } => Ok(vec![text]),
            _ => Ok(vec![]),
        }
    }
    fn awaits_answer(&self, _: &str) -> bool {
        false
    }
}

/// The bug of 0.1.0: started from a terminal, ottospace has a controlling terminal, and an
/// interactive login shell (`zsh -lic`, as the shell runs the CLI) in a process group of its
/// own was stopped over it before it ran the CLI, which never read its prompt. Here a helper
/// (this test binary again) runs with a pseudo-terminal as its controlling terminal and spawns
/// `zsh -lic 'exec "$@"' x /bin/cat` by `Driver::spawn`: a line sent must come back.
#[cfg(unix)]
#[test]
fn an_interactive_login_shell_runs_the_cli_when_ottospace_has_a_terminal() {
    use std::os::unix::process::CommandExt;
    if !Path::new("/bin/zsh").exists() {
        return;
    }
    let (mut master, mut slave) = (0, 0);
    // SAFETY: `openpty` writes two descriptors into the integers given; the rest are null.
    let opened = unsafe {
        libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    let dir = record_dir("pty");
    let mut helper = Command::new(std::env::current_exe().unwrap());
    helper.args(["--exact", "pty_helper", "--ignored", "--nocapture"]).env("OTTOSPACE_PTY_HELPER", &*dir);
    helper.stdin(std::process::Stdio::null());
    // SAFETY: `setsid` and `ioctl` are async-signal-safe; `slave` is a descriptor this process holds.
    unsafe {
        helper.pre_exec(move || {
            libc::setsid();
            if libc::ioctl(slave, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let status = helper.status().unwrap();
    // SAFETY: closing descriptors this process opened.
    unsafe {
        libc::close(master);
        libc::close(slave);
    }
    let said = std::fs::read_to_string(dir.join("said")).unwrap_or_default();
    assert!(status.success() && said == "echoed", "status {status}, said {said:?}");
}

/// The helper of the test above: a process with a controlling terminal. Runs only from it.
#[cfg(unix)]
#[test]
#[ignore = "run by an_interactive_login_shell_runs_the_cli_when_ottospace_has_a_terminal"]
fn pty_helper() {
    let Some(dir) = std::env::var_os("OTTOSPACE_PTY_HELPER").map(PathBuf::from) else { return };
    let tty = std::fs::OpenOptions::new().read(true).open("/dev/tty").is_ok();
    // No rc files of the user's: an empty `ZDOTDIR`, and a home of its own.
    let mut command = Command::new("/bin/zsh");
    command.args(["-lic", "exec \"$@\"", "x", "/bin/cat"]).env("ZDOTDIR", &dir).env("HOME", &dir);
    let driver = Driver::spawn(command, Echo).unwrap();
    driver.send(Input::Send { text: "ping".into(), images: vec![] }).unwrap();
    let seen = loop {
        match driver.events().recv_timeout(Duration::from_secs(15)) {
            Ok(Event::Unknown { kind }) if kind == "ping" => break "echoed",
            Ok(Event::Exited { .. }) => break "exited",
            Ok(_) => continue,
            Err(_) => break "timed out",
        }
    };
    let said = if tty { seen } else { "no controlling terminal in the helper" };
    std::fs::write(dir.join("said"), said).unwrap();
}

fn tool_start(event: &Event) -> Option<String> {
    match event {
        Event::ToolStart { tool, label, .. } => Some(format!("{tool} {label}")),
        _ => None,
    }
}

fn permission(event: &Event) -> Option<String> {
    match event {
        Event::Permission { tool, label, detail, .. } => Some(format!("{tool} {label}: {}", detail.text())),
        _ => None,
    }
}

/// Everything the driver sends until `Exited`, whose code and signal it gives.
#[cfg(unix)]
fn exit_of(command: Command) -> (Option<i32>, Option<i32>) {
    let driver = Driver::spawn(command, Echo).unwrap();
    match until(&driver, |event| matches!(event, Event::Exited { .. })).last() {
        Some(Event::Exited { code, signal, .. }) => (*code, *signal),
        _ => unreachable!(),
    }
}

#[cfg(unix)]
#[test]
fn the_cli_leads_its_session_and_group() {
    let driver = Driver::spawn(Command::new("/bin/cat"), Echo).unwrap();
    let pid = driver.pid() as i32;
    // SAFETY: plain integers.
    assert_eq!(unsafe { (libc::getsid(pid), libc::getpgid(pid)) }, (pid, pid));
}

/// SIGPIPE too, which Rust ignores in this process: the CLI has the default.
#[cfg(unix)]
#[test]
fn a_cli_a_signal_ended_says_which() {
    for (name, signal) in [("TERM", libc::SIGTERM), ("PIPE", libc::SIGPIPE)] {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &format!("kill -{name} $$; exit 3")]);
        assert_eq!(exit_of(command), (None, Some(signal)));
    }
}

#[cfg(unix)]
#[test]
fn what_cannot_start_is_an_error() {
    let mut command = Command::new("/bin/cat");
    command.current_dir("/nonexistent");
    let kind = |command| Driver::spawn(command, Echo).err().map(|error| error.kind());
    assert_eq!(kind(command), Some(std::io::ErrorKind::NotFound));
    assert_eq!(kind(Command::new("/etc/hosts")), Some(std::io::ErrorKind::PermissionDenied));
    let mut command = Command::new("/bin/cat");
    command.arg("a\0b");
    assert_eq!(kind(command), Some(std::io::ErrorKind::InvalidInput));
}

/// Its arguments as given, its folder, its variables over this process's, one of them removed.
#[cfg(unix)]
#[test]
fn the_cli_gets_its_arguments_folder_and_variables() {
    let dir = record_dir("given");
    let mut command = Command::new("/bin/sh");
    let script = r#"printf '%s|' "$1" "$2" "$PWD" "$GIVEN" "${CARGO_MANIFEST_DIR-none}" "${PATH:+path}" >out"#;
    command.args(["-c", script, "sh", "a b", ""]).current_dir(&*dir);
    command.env("GIVEN", "x=y").env_remove("CARGO_MANIFEST_DIR");
    assert_eq!(exit_of(command), (Some(0), None));
    let out = std::fs::read_to_string(dir.join("out")).unwrap();
    assert_eq!(out, format!("a b||{}|x=y|none|path|", dir.canonicalize().unwrap().display()));
}

/// One CLI does not hold another's pipes: closing the first's stdin ends it while the second runs.
#[cfg(unix)]
#[test]
fn a_cli_holds_no_pipe_of_another() {
    let mut first = Driver::spawn(Command::new("/bin/cat"), Echo).unwrap();
    let _second = Driver::spawn(Command::new("/bin/cat"), Echo).unwrap();
    first.stop();
    until(&first, |event| matches!(event, Event::Exited { .. }));
}

/// The app starts agents without `fork`: with Chromium loaded, the fork handlers can crash the child.
/// `pthread_atfork`'s first handler runs on the thread that forks, so other tests' forks count nothing here.
#[cfg(target_os = "macos")]
#[test]
fn starting_a_cli_does_not_fork() {
    thread_local!(static FORKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    extern "C" fn forking() {
        FORKS.with(|forks| forks.set(forks.get() + 1));
    }
    // SAFETY: the handler only counts, in a thread-local with no destructor.
    assert_eq!(unsafe { libc::pthread_atfork(Some(forking), None, None) }, 0);
    drop(Driver::spawn_std(Command::new("/bin/cat"), Echo).unwrap());
    assert_eq!(FORKS.get(), 1, "the count sees std's fork");
    drop(Driver::spawn(Command::new("/bin/cat"), Echo).unwrap());
    assert_eq!(FORKS.get(), 1);
}
