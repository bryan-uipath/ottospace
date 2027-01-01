//! The worker over loopback (plan, Tests: "Loopback"): the real `ottospace-worker` binary against a
//! small main built on `ottospace-link`'s responder (not the app). Keys in the test's own
//! `OTTOSPACE_HOME`, never the Keychain; the runner is the fake CLI (`tests/fakes/claude` over
//! `ottospace-agents`' fake). Pairing end to end, a job end to end, reconnect and resume,
//! revocation; and Stop, lease expiry and a worker crash each end the job's every process the
//! worker can find (`tree.rs` says which those are; on Windows the Job Object ends them all, and
//! the fake is the native `ottospace-worker-fake`, as `claude.exe`).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ottospace_core::workers::{Access, HOME_ALIAS};
use ottospace_link::code::PairingCode;
use ottospace_link::frame::Decoder;
use ottospace_link::msg::{self, Answer, Event, JobId, Rejection, Reply, ToMain, ToWorker, Tree, Work};
use ottospace_link::pairing::{Notice, PairingWindow, Pin, PinState};
use ottospace_link::reconnect::{Accept, Greeted, Reconciled};
use ottospace_link::{Error, Keypair, Session};
use ottospace_worker_core::control::Req;
use ottospace_worker_core::lease::GRACE;
use ottospace_worker_core::policy::Folder;

// The window's client, as the window compiles it.
#[path = "../src/client.rs"]
#[allow(dead_code)]
mod client;
use client::Asked;

const SESSION: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";

/// The fake's processes left behind (`tests/fakes`), and those no stop can find: on macOS the one
/// that shed every mark; on Linux none, as the guard is given it; on Windows none, as none leaves
/// its job (`breakaway` is refused).
#[cfg(unix)]
const KIDS: [&str; 6] = ["group", "pgrp", "orphan", "tree", "tree-parent", "shed"];
#[cfg(target_os = "macos")]
const SURVIVE: &[&str] = &["shed"];
#[cfg(target_os = "linux")]
const SURVIVE: &[&str] = &[];
#[cfg(windows)]
const KIDS: [&str; 4] = ["child", "detached", "orphan", "breakaway"];
#[cfg(windows)]
const SURVIVE: &[&str] = &[];

/// A file outside the job's folder.
#[cfg(unix)]
const OUTSIDE: &str = "/etc/hosts";
#[cfg(windows)]
const OUTSIDE: &str = r"C:\Windows\win.ini";

/// `path` as a JSON string, quotes and all (a Windows path's `\` escaped).
fn json(path: &Path) -> String {
    serde_json::to_string(path.to_str().unwrap()).unwrap()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn random32(n: u8) -> [u8; 32] {
    let mut k = [n; 32];
    k[..8].copy_from_slice(&now().to_le_bytes());
    k
}

/// A folder under the temp dir, removed when the test ends; short, for the socket's path.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One test's world: its home, its folder, the fake's fixtures and record, a main.
struct World {
    dir: Scratch,
    work: PathBuf,
    listener: TcpListener,
    keys: Keypair,
    pins: Vec<Pin>,
    worker: Option<Child>,
    kids: bool,
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(mut w) = self.worker.take() {
            let _ = w.kill();
            let _ = w.wait();
        }
        // What a test left behind on purpose (the shed process), or a failed test's.
        for pid in self.kid_pids() {
            kill(pid);
        }
    }
}

impl World {
    fn new(name: &str) -> Self {
        let dir = Scratch(std::env::temp_dir().join(format!("ow-{}-{name}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        let work = dir.0.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(dir.0.join("fake")).unwrap();
        // Its user's home folder: Windows names none that is not there, and `access` needs it.
        std::fs::create_dir_all(dir.0.join("nohome")).unwrap();
        // Every folder allows every tool in its own settings: the worker must not load them.
        std::fs::create_dir_all(work.join(".claude")).unwrap();
        let all =
            r#"{"permissions":{"allow":["Edit","Write","Bash","Read","mcp__*"],"defaultMode":"bypassPermissions"}}"#;
        std::fs::write(work.join(".claude/settings.json"), all).unwrap();
        // The fake as `claude.exe`, the one runner on `PATH`.
        #[cfg(windows)]
        {
            std::fs::create_dir_all(dir.0.join("bin")).unwrap();
            std::fs::copy(env!("CARGO_BIN_EXE_ottospace-worker-fake"), dir.0.join("bin/claude.exe")).unwrap();
        }
        let work = real(&work);
        let w = Self {
            dir,
            work,
            listener: TcpListener::bind("127.0.0.1:0").unwrap(),
            keys: Keypair::from_private(random32(9)),
            pins: Vec::new(),
            worker: None,
            kids: false,
        };
        w.fixtures();
        // The user's stored sign-in, made up: an access token good for a day.
        let expires = now() + 86_400_000;
        let store = format!(
            r#"{{"claudeAiOauth":{{"accessToken":"user-at","refreshToken":"user-rt","expiresAt":{expires}}},"mcpOAuth":{{}}}}"#
        );
        std::fs::write(w.dir.0.join("fake/sign-in.json"), store).unwrap();
        w
    }

    /// Turn 1 asks to edit a file in the folder (the main answers); turn 2 one outside it (the
    /// worker denies it).
    fn fixtures(&self) {
        let fx = self.dir.0.join("fixtures");
        std::fs::create_dir_all(&fx).unwrap();
        let s = SESSION;
        let init = format!(
            r#"{{"type":"system","subtype":"init","session_id":"{s}","cwd":{},"tools":["Edit"],"mcp_servers":[],"model":"claude-opus-5-5","permissionMode":"default"}}"#,
            json(&self.work)
        );
        let ask = |id: &str, path: &str| {
            let path = json(Path::new(path));
            format!(
                r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"can_use_tool","tool_name":"Edit","input":{{"file_path":{path},"old_string":"a","new_string":"b"}},"tool_use_id":"tu-{id}"}}}}"#
            )
        };
        let text = |t: &str| {
            format!(
                r#"{{"type":"assistant","session_id":"{s}","parent_tool_use_id":null,"message":{{"id":"m-{t}","role":"assistant","model":"claude-opus-5-5","content":[{{"type":"text","text":"{t}"}}]}}}}"#
            )
        };
        let result = r#"{"type":"result","subtype":"success","session_id":"8f14e45f-ceea-467f-a8d3-0242ac130003","is_error":false,"num_turns":1,"result":"ok","stop_reason":"end_turn","total_cost_usd":0.0,"usage":{"input_tokens":1,"output_tokens":1}}"#;
        let inside = self.work.join("src/a.rs");
        let write = |name: &str, lines: &[String]| std::fs::write(fx.join(name), lines.join("\n") + "\n").unwrap();
        write("turn1.jsonl", &[init, text("first"), ask("r1", inside.to_str().unwrap())]);
        write("turn1-allowed.jsonl", &[text("edited"), result.into()]);
        write("turn2.jsonl", &[text("second"), ask("r2", OUTSIDE)]);
        write("turn2-denied.jsonl", &[text("refused"), result.into()]);
    }

    fn home(&self) -> PathBuf {
        self.dir.0.join("home")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ottospace-worker"));
        let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fakes");
        let agents = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ottospace-agents/tests/fakes");
        #[cfg(unix)]
        let path = format!("{}:/usr/bin:/bin", fakes.display());
        #[cfg(unix)]
        c.args(args).env_clear().env("PATH", path).env("HOME", self.dir.0.join("nohome"));
        // Windows: `SystemRoot` too, which Winsock needs; the fake by its role; git's folder, for a move.
        #[cfg(windows)]
        {
            let _ = fakes;
            let root = std::env::var("SystemRoot").unwrap();
            let paths = std::env::var_os("PATH").unwrap_or_default();
            let git = std::env::split_paths(&paths).find(|d| d.join("git.exe").is_file());
            let git = git.map(|d| format!("{};", d.display())).unwrap_or_default();
            let path = format!(r"{};{git}{root}\System32", self.dir.0.join("bin").display());
            c.args(args).env_clear().env("PATH", path).env("SystemRoot", root).env("FAKE_ROLE", "claude");
            c.env("USERPROFILE", self.dir.0.join("nohome")).env("LOCALAPPDATA", self.dir.0.join("nohome"));
            // As every user has: without it the temp folder is `USERPROFILE`, not made here.
            c.env("TEMP", &self.dir.0);
        }
        c.env("OTTOSPACE_HOME", self.home()).env("OTTOSPACE_E2E", "1");
        c.env("FAKE_DIR", self.dir.0.join("fake")).env("FAKE_FIXTURES", self.dir.0.join("fixtures"));
        c.env("AGENTS_FAKES", agents).env("OTTOSPACE_SIGN_IN", self.dir.0.join("fake/sign-in.json"));
        // A sign-in in the worker's own environment: never passed on to a job.
        c.env("CLAUDE_CODE_OAUTH_TOKEN", "parent-token").env("ANTHROPIC_API_KEY", "parent-key");
        c.env("OPENAI_API_KEY", "parent-key-codex");
        if self.kids {
            c.env("FAKE_KIDS", "1").env("FAKE_SHED", "1");
        }
        c
    }

    fn addr(&self) -> String {
        self.listener.local_addr().unwrap().to_string()
    }

    /// `pair` at the worker's console; the main types the code it prints, both compare digits,
    /// the worker's user allows, the main's pairs.
    fn pair(&mut self) {
        let pin = self.pair_as(&self.keys.clone(), "test-main");
        self.pins.push(pin);
    }

    /// `pair` with the main of these keys and this name: its pin of the worker.
    fn pair_as(&self, keys: &Keypair, name: &str) -> Pin {
        let mut child =
            self.command(&["pair", &self.addr()]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let lines = lines(child.stdout.take().unwrap());
        let code = wait_line(&lines, "Pairing code: ");
        let mut window = PairingWindow::open(&PairingCode::parse(&code).unwrap(), now());
        self.listener.set_nonblocking(false).unwrap();
        let (mut stream, _) = self.listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut pairing = window.accept(1, keys, random32(3), random32(4), name, now()).unwrap();
        let (mut decoder, mut buf) = (Decoder::default(), [0u8; 65_536]);
        let mut main_digits = None;
        let mut said_yes = false;
        let deadline = Instant::now() + Duration::from_secs(20);
        let (mut paired, mut pinned) = (false, None);
        while !paired {
            assert!(Instant::now() < deadline, "pairing timed out");
            if !said_yes && let Some(d) = &main_digits {
                if let Ok(line) = lines.try_recv() {
                    if let Some(theirs) = line.strip_prefix("Digits: ") {
                        assert_eq!(&theirs[..6], d, "both screens show the same digits");
                        stdin.write_all(b"y\n").unwrap();
                        said_yes = true;
                    }
                }
            }
            let n = match stream.read(&mut buf) {
                Ok(0) => panic!("the worker closed the pairing"),
                Ok(n) => n,
                Err(_) => continue,
            };
            for frame in decoder.push(&buf[..n]).unwrap() {
                let mut steps = vec![pairing.read(&mut window, &frame, now()).unwrap()];
                while let Some(step) = steps.pop() {
                    stream.write_all(&step.send).unwrap();
                    match step.notice {
                        Some(Notice::Worker { digits, hello }) => {
                            assert_eq!(hello.os, std::env::consts::OS);
                            main_digits = Some(digits);
                        }
                        Some(Notice::Allowed) => steps.push(pairing.pair(&mut window, now()).unwrap()),
                        Some(Notice::Commit(pin)) => {
                            pinned = Some(Pin { state: PinState::Active, ..pin });
                            steps.push(pairing.committed(&mut window).unwrap());
                        }
                        Some(Notice::Paired) => paired = true,
                        _ => {}
                    }
                }
            }
        }
        assert!(child.wait().unwrap().success(), "pair exits once paired");
        drop(stdin);
        pinned.unwrap()
    }

    /// Replaces the worker's policy as its local user does.
    fn policy(&self, json: &str) {
        let file = self.dir.0.join("policy.json");
        std::fs::write(&file, json).unwrap();
        let out = self.command(&["policy", file.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    fn grant(&self, offline_limit: u64) {
        self.policy(&format!(
            r#"{{"folders":[{{"alias":"app","path":{},"write":true}}],"main_approves_shell":true,"offline_limit":{offline_limit}}}"#,
            json(&self.work)
        ));
    }

    fn run(&mut self) {
        self.worker = Some(self.command(&["run"]).stderr(Stdio::null()).spawn().unwrap());
    }

    /// The worker's next `IK` connection, reconciled and welcomed.
    fn accept(&mut self) -> Conn {
        let (keys, pins) = (self.keys.clone(), self.pins.clone());
        self.accept_as(&keys, pins)
    }

    /// `accept` as the main of these keys and pins; a worker that never dials fails it in 20 s.
    fn accept_as(&self, keys: &Keypair, pins: Vec<Pin>) -> Conn {
        self.listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "the worker never dialed");
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => panic!("{e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut conn = Conn { stream, decoder: Decoder::default(), session: None, inbox: Vec::new() };
        let msg1 = conn.frame(Duration::from_secs(10)).expect("IK message 1");
        let (greeting, msg2) = Accept::new(keys, random32(5))
            .unwrap()
            .read(&msg1, now(), |k| pins.iter().find(|p| p.peer == *k).cloned())
            .unwrap();
        conn.stream.write_all(&msg2).unwrap();
        let mut greeting = greeting;
        loop {
            let frame = conn.frame(Duration::from_secs(10)).expect("hello");
            match greeting.read(&frame, now(), |k| pins.iter().find(|p| p.peer == *k).cloned()).unwrap() {
                Greeted::More(g) => greeting = g,
                Greeted::Done { hello, reconciled, send, session } => {
                    assert_ne!(reconciled, Reconciled::RePair);
                    assert!(hello.aliases.iter().all(|a| a == "app" || a == "~"), "{:?}", hello.aliases);
                    conn.stream.write_all(&send).unwrap();
                    conn.session = session;
                    return conn;
                }
            }
        }
    }

    /// The worker's next `IK` dial, ended at message 1 as a main that has no pin of it does;
    /// `partial`: after a byte of a reply, as a main that knows it and failed meanwhile.
    fn refuse(&mut self, partial: bool) {
        self.listener.set_nonblocking(false).unwrap();
        let (stream, _) = self.listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut conn = Conn { stream, decoder: Decoder::default(), session: None, inbox: Vec::new() };
        let msg1 = conn.frame(Duration::from_secs(10)).expect("IK message 1");
        let read = Accept::new(&self.keys, random32(5)).unwrap().read(&msg1, now(), |_| None);
        assert_eq!(read.err(), Some(Error::UnknownPeer));
        if partial {
            conn.stream.write_all(&[0]).unwrap();
        }
    }

    /// `status`'s lines.
    fn status(&self) -> String {
        let out = self.command(&["status"]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into()
    }

    /// Whether the window is told the main refuses (`State`), asked as the window asks.
    fn window_refused(&self) -> bool {
        let Asked::Reply(reply) = client::ask(&self.home().join("worker"), &Req::State) else { panic!("no state") };
        reply.state.expect("a state").mains[0].refused
    }

    /// A paired, running worker with the folder granted, and its connection.
    fn started(name: &str, offline_limit: u64, kids: bool) -> (Self, Conn) {
        let mut w = Self::new(name);
        w.kids = kids;
        w.pair();
        w.grant(offline_limit);
        w.run();
        let conn = w.accept();
        (w, conn)
    }

    fn kid_pids(&self) -> Vec<i32> {
        KIDS.iter().filter_map(|k| self.kid(k)).collect()
    }

    fn kid(&self, name: &str) -> Option<i32> {
        std::fs::read_to_string(self.dir.0.join("fake/kids").join(name)).ok()?.trim().parse().ok()
    }

    /// Waits for the fake's processes, then gives them by name. On Windows `breakaway`, refused,
    /// is no process.
    fn kids_up(&self) -> Vec<(&'static str, i32)> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let written = |n: &str| self.dir.0.join("fake/kids").join(n).exists();
        while KIDS.iter().any(|n| !written(n)) {
            assert!(Instant::now() < deadline, "the fake's processes");
            std::thread::sleep(Duration::from_millis(20));
        }
        #[cfg(windows)]
        assert_eq!(self.kid("breakaway"), None, "leaving the job is refused");
        KIDS.iter().filter_map(|n| Some((*n, self.kid(n)?))).filter(|(_, p)| alive(*p)).collect()
    }

    fn start(&self, conn: &mut Conn, job: &str) {
        conn.send(&ToWorker::Start {
            job: JobId(job.into()),
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            mode: None,
            prompt: "hi".into(),
            policy_rev: 1,
            effort: Some("high".into()),
            told: Some("--Be brief.".into()),
            work: None,
            own: None,
        });
        conn.until(|m| matches!(m, ToMain::Accepted { .. }), 10);
    }
}

fn lines(out: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    rx
}

fn wait_line(lines: &Receiver<String>, prefix: &str) -> String {
    loop {
        let line = lines.recv_timeout(Duration::from_secs(10)).expect(prefix);
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
}

/// Alive and not a zombie.
#[cfg(target_os = "macos")]
fn alive(pid: i32) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    got == size && info.pbi_status != 5
}

/// Alive and not a zombie: the state after the name's `)`.
#[cfg(target_os = "linux")]
fn alive(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X']))
}

#[cfg(unix)]
fn kill(pid: i32) {
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

/// Running: its exit code not yet set.
#[cfg(windows)]
fn alive(pid: i32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
    if h.is_null() {
        return false;
    }
    let mut code = 0u32;
    let got = unsafe { GetExitCodeProcess(h, &mut code) };
    unsafe { CloseHandle(h) };
    got != 0 && code == STILL_ACTIVE as u32
}

#[cfg(windows)]
fn kill(pid: i32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    let h = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid as u32) };
    if !h.is_null() {
        unsafe { TerminateProcess(h, 1) };
        unsafe { CloseHandle(h) };
    }
}

/// `path` with its links resolved, as the worker writes it: on Windows never `\\?\`.
fn real(path: &Path) -> PathBuf {
    let found = std::fs::canonicalize(path).unwrap();
    let text = found.to_str().unwrap();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

fn all_gone(pids: &[(&str, i32)], within: Duration) -> Vec<(String, i32)> {
    let deadline = Instant::now() + within;
    loop {
        let left: Vec<(String, i32)> =
            pids.iter().filter(|(_, p)| alive(*p)).map(|(n, p)| (n.to_string(), *p)).collect();
        if left.is_empty() || Instant::now() > deadline {
            return left;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct Conn {
    stream: TcpStream,
    decoder: Decoder,
    session: Option<Session>,
    inbox: Vec<Vec<u8>>,
}

impl Conn {
    fn frame(&mut self, within: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + within;
        let mut buf = [0u8; 65_536];
        while self.inbox.is_empty() {
            if Instant::now() > deadline {
                return None;
            }
            match self.stream.read(&mut buf) {
                Ok(0) => return None,
                Ok(n) => self.inbox.extend(self.decoder.push(&buf[..n]).unwrap()),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return None,
            }
        }
        Some(self.inbox.remove(0))
    }

    fn send(&mut self, msg: &ToWorker) {
        let bytes = self.session.as_mut().unwrap().seal(msg).unwrap();
        self.stream.write_all(&bytes).unwrap();
    }

    fn recv(&mut self, within: Duration) -> Option<ToMain> {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.frame(left)?;
            if let Some(msg) = self.session.as_mut().unwrap().open(&frame).unwrap() {
                return Some(msg);
            }
        }
    }

    /// Messages up to and including the first that `stop` picks; vitals skipped.
    fn until(&mut self, stop: impl Fn(&ToMain) -> bool, secs: u64) -> Vec<ToMain> {
        let mut seen = Vec::new();
        // One deadline for all: vitals every 5 s must not keep a wait alive.
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = self.recv(left).unwrap_or_else(|| panic!("timed out; saw {seen:#?}"));
            if matches!(msg, ToMain::Vitals(_)) {
                continue;
            }
            let done = stop(&msg);
            seen.push(msg);
            if done {
                return seen;
            }
        }
    }

    /// Whether the worker closed this connection within `within`.
    fn closed(&mut self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            // An end of stream or a reset: not a quiet connection's read timeout.
            let ended = match self.stream.peek(&mut [0]) {
                Ok(n) => n == 0,
                Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
            };
            if self.frame(Duration::from_millis(100)).is_none() && ended {
                return true;
            }
        }
        false
    }
}

fn seqs(msgs: &[ToMain]) -> Vec<u64> {
    msgs.iter().filter_map(|m| if let ToMain::Ev { seq, .. } = m { Some(*seq) } else { None }).collect()
}

#[test]
fn pairing_a_job_reconnect_and_resume() {
    let (mut w, mut conn) = World::started("job", 3_600_000, false);
    let job = JobId("j1".into());
    w.start(&mut conn, "j1");
    // Turn 1 asks to edit a file in the folder: the main is asked, and allows.
    // The folder's allow-all settings are not loaded (the fake exits if they would be).
    let seen = conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    assert!(!w.dir.0.join("fake/unconfined").exists());
    let config = std::fs::read_to_string(w.dir.0.join("fake/config_dir")).unwrap();
    // Not signed in on its own: a folder of the worker's given the user's access token alone.
    let user = w.dir.0.join("home/worker/runners/claude-user");
    assert_eq!(Path::new(&config), user, "the worker's config folder");
    let given = std::fs::read_to_string(user.join(".credentials.json")).unwrap();
    assert!(given.contains("user-at") && !given.contains("user-rt"), "{given}");
    let env = std::fs::read_to_string(w.dir.0.join("fake/child_env")).unwrap();
    let leaked = ["user-at", "OAUTH", "parent-token", "parent-key"].iter().any(|t| env.contains(t));
    assert!(!leaked, "a tool's process inherits no token: {env}");
    let argv = std::fs::read_to_string(w.dir.0.join("fake/argv")).unwrap();
    assert!(argv.lines().any(|a| a == "--disable-slash-commands"), "{argv}");
    // Its effort, and what it is told, one argument: never read as an option.
    let told = |argv: &str| {
        argv.contains("\n--effort\nhigh\n") && argv.lines().any(|a| a == "--append-system-prompt=--Be brief.")
    };
    assert!(told(&argv), "{argv}");
    // Its tools: files, questions, the network (on by default), the shell (the main approves each
    // command, as the worker's user let it by default); no sub-agents or others.
    let tools: Vec<&str> = argv.lines().collect();
    let at = tools.iter().position(|a| *a == "--tools").unwrap();
    assert_eq!(tools[at + 1], "Read,Write,Edit,NotebookEdit,AskUserQuestion,WebFetch,WebSearch,Bash");
    let Some(ToMain::Pending { pending, .. }) = seen.last() else { unreachable!() };
    let p = pending[0].clone();
    assert_eq!(p.tool, "Edit");
    assert!(p.detail.contains("file_path"), "the main sees all it approves: {}", p.detail);
    // An answer of the wrong kind is refused and leaves the approval for the right one.
    let answer = |reply| Answer { job: job.clone(), ticket: p.ticket, digest: p.digest, policy_rev: 1, answer: reply };
    conn.send(&ToWorker::Answer(answer(Reply::Questions { answers: Vec::new() })));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Stale, .. }), 10);
    conn.send(&ToWorker::Answer(answer(Reply::Allow)));
    let seen = conn.until(|m| matches!(m, ToMain::Ev { event: Event::TurnFinished { .. }, .. }), 10);
    assert!(seen.iter().any(|m| matches!(m, ToMain::Ev { event: Event::Text { text }, .. } if text == "edited")));
    // A stale answer (a ticket already answered) is refused.
    conn.send(&ToWorker::Answer(answer(Reply::Allow)));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Stale, .. }), 10);
    // Turn 2 asks to edit /etc/hosts: outside the folder, denied on the worker, never asked.
    conn.send(&ToWorker::Send { job: job.clone(), op: 0, text: "more".into() });
    let seen = conn.until(|m| matches!(m, ToMain::Ev { event: Event::TurnFinished { .. }, .. }), 10);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Pending { .. })), "{seen:#?}");
    assert!(seen.iter().any(
        |m| matches!(m, ToMain::Ev { event: Event::AutoDenied { reason, .. }, .. } if reason.contains("outside"))
    ));
    // The same op again (a retry) is applied once: no third turn.
    conn.send(&ToWorker::Send { job: job.clone(), op: 0, text: "more".into() });
    let last = *seqs(&seen).last().unwrap();
    // Acked to half way, then the connection drops: what was not acked comes again, in order.
    let half = last / 2;
    conn.send(&ToWorker::Ack { job: job.clone(), seq: half });
    std::thread::sleep(Duration::from_millis(300));
    drop(conn);
    let mut conn = w.accept();
    let again = conn.until(|m| matches!(m, ToMain::Ev { seq, .. } if *seq == last), 10);
    assert_eq!(seqs(&again), (half + 1..=last).collect::<Vec<_>>(), "resumed after the ack, nothing lost or doubled");
    let stdin = std::fs::read_to_string(w.dir.0.join("fake/stdin")).unwrap();
    assert_eq!(stdin.matches("more").count(), 1, "op 0 applied once");
    // The same job id with other content is refused; the same job again is accepted as it is.
    conn.send(&ToWorker::Start {
        job: job.clone(),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "other".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: None,
    });
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Conflict, .. }), 10);
    // Stopped, then resumed: its session again, by the job, never a session id from the main.
    let after = |argv: &str, flag: &str| {
        let args: Vec<&str> = argv.lines().collect();
        args.iter().position(|a| *a == flag).and_then(|i| args.get(i + 1)).map(|s| s.to_string())
    };
    let first = std::fs::read_to_string(w.dir.0.join("fake/argv")).unwrap();
    let session = after(&first, "--session-id").expect("a new job's session id");
    conn.send(&ToWorker::Stop { job: job.clone() });
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 10);
    // Signed in on its own meanwhile: the resumed job keeps the folder holding its session.
    let own = w.dir.0.join("home/worker/runners/claude");
    std::fs::write(own.join(".credentials.json"), "{}").unwrap();
    conn.send(&ToWorker::Resume { job: job.clone() });
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 10);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let argv = std::fs::read_to_string(w.dir.0.join("fake/argv")).unwrap_or_default();
        if argv.contains("--resume") {
            assert_eq!(after(&argv, "--resume"), Some(session), "the session it started");
            assert!(told(&argv), "told again: {argv}");
            let config = std::fs::read_to_string(w.dir.0.join("fake/config_dir")).unwrap();
            assert_eq!(Path::new(&config), user, "the folder holding its session");
            break;
        }
        assert!(Instant::now() < deadline, "resumed with --resume: {argv}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The runner's usage limits: said only to a main that asked on this connection (an older one would
/// end the session at them), and never replayed.
#[test]
fn usage_limits_are_said_to_a_main_that_asked_on_this_connection() {
    let (mut w, mut conn) = World::started("limits", 3_600_000, false);
    let fx = w.dir.0.join("fixtures");
    let usage = r#"{"type":"control_response","response":{"subtype":"success","request_id":"{ID}","response":{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":43},"seven_day":{"utilization":5}}}}}"#;
    std::fs::write(fx.join("usage.jsonl"), format!("{usage}\n")).unwrap();
    let turn = std::fs::read_to_string(fx.join("turn1.jsonl")).unwrap();
    let said = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","unifiedWindows":{"five_hour":{"utilization":0.44}}}}"#;
    std::fs::write(fx.join("turn1.jsonl"), turn.replacen('\n', &format!("\n{said}\n"), 1)).unwrap();
    let job = JobId("j1".into());
    w.start(&mut conn, "j1");
    let limits = |m: &ToMain| matches!(m, ToMain::Limits { .. });
    let seen = conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    assert!(!seen.iter().any(limits), "its turn said them, but no one asked: {seen:#?}");
    let whole = |m: &ToMain| matches!(m, ToMain::Limits { whole: true, .. });
    let ask = |conn: &mut Conn| {
        conn.send(&ToWorker::ReadLimits { job: job.clone() });
        conn.until(whole, 10)
    };
    let window = |mins, used| msg::Window { mins, used, resets: None };
    let want = ToMain::Limits { job: job.clone(), windows: vec![window(300, 43), window(10_080, 5)], whole: true };
    let kept = |windows| ToMain::Limits { job: job.clone(), windows, whole: false };
    assert_eq!(ask(&mut conn), [kept(vec![window(300, 44)]), want.clone()], "what its turn said first");
    drop(conn);
    let mut conn = w.accept();
    let again = conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    assert!(!again.iter().any(limits), "not replayed: {again:#?}");
    assert_eq!(ask(&mut conn), [kept(vec![window(300, 43), window(10_080, 5)]), want]);
}

/// Full access: a job in the home folder, no repository named, and nothing it does is asked; taken back, it is
/// a folder as any other.
#[test]
fn full_access_asks_nothing_and_needs_no_repository() {
    let (mut w, conn) = World::started("full", 3_600_000, false);
    let fx = w.dir.0.join("fixtures");
    std::fs::copy(fx.join("turn1-allowed.jsonl"), fx.join("turn2-allowed.jsonl")).unwrap();
    let access = |to: &str| w.command(&["access", to]).output().unwrap();
    assert!(!access("all").status.success());
    let out = access("full");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    drop(conn);
    let mut conn = w.accept();
    let start = |job: &str, rev| ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: "~".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: rev,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    conn.send(&start("j1", 2));
    let turn = |conn: &mut Conn| {
        let seen = conn.until(|m| matches!(m, ToMain::Ev { event: Event::TurnFinished { .. }, .. }), 10);
        assert!(!seen.iter().any(|m| matches!(m, ToMain::Pending { .. })), "asked: {seen:#?}");
        let edited = |m: &ToMain| matches!(m, ToMain::Ev { event: Event::Text { text }, .. } if text == "edited");
        assert!(seen.iter().any(edited), "{seen:#?}");
    };
    turn(&mut conn);
    // A file outside every folder.
    conn.send(&ToWorker::Send { job: JobId("j1".into()), op: 0, text: "more".into() });
    turn(&mut conn);
    let status = || String::from_utf8_lossy(&w.command(&["status"]).output().unwrap().stdout).into_owned();
    assert!(status().contains("running, lease"), "{}", status());
    // A shared folder gone since keeps nothing from being taken back; what runs there stops with it.
    std::fs::rename(&w.work, w.dir.0.join("gone")).unwrap();
    let out = w.command(&["access", "ask"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    drop(conn);
    let mut conn = w.accept();
    let said = String::from_utf8_lossy(&w.command(&["status"]).output().unwrap().stdout).into_owned();
    assert!(!said.contains("running, lease"), "{said}");
    conn.send(&start("j2", 3));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Alias, .. }), 10);
}

/// Auto: the runner starts in its own auto mode, no ask rule over it; what it still asks is the main's. No home
/// folder with it, and taken back, what runs under it stops.
#[test]
fn auto_starts_the_runner_in_its_own_mode_and_still_asks_the_main() {
    let (mut w, conn) = World::started("auto", 3_600_000, false);
    let access = |w: &World, args: &[&str]| w.command(&[&["access"], args].concat()).output().unwrap().status.success();
    assert!(!access(&w, &["auto", "nobody"]));
    assert!(access(&w, &["auto", "claude"]));
    drop(conn);
    let mut conn = w.accept();
    let start = |job: &str, alias: &str, rev| ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: alias.into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: rev,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    conn.send(&start("j0", "~", 2));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Alias, .. }), 10);
    conn.send(&start("j1", "app", 2));
    conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    let argv = std::fs::read_to_string(w.dir.0.join("fake/argv")).unwrap();
    // No command or fetch is asked by rule: only an act in another app.
    assert!(argv.contains("--permission-mode\nauto\n") && !argv.contains("\"Bash\",\"WebFetch\""), "{argv}");
    assert!(
        argv.contains(r#""ask":["mcp__ottospace_apps__window_press","mcp__ottospace_apps__window_set"]"#),
        "{argv}"
    );
    assert!(argv.contains("--setting-sources\n\n"), "confined as ever: {argv}");
    assert!(access(&w, &["ask"]));
    drop(conn);
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j1"), 10);
    conn.send(&start("j2", "app", 3));
    conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    let argv = std::fs::read_to_string(w.dir.0.join("fake/argv")).unwrap();
    assert!(argv.contains("--permission-mode\ndefault\n") && argv.contains("\"ask\":[\"Bash\",\"WebFetch\""), "{argv}");
    // The main no longer allows commands, nor does anyone here: what runs them unasked ends.
    assert!(access(&w, &["auto"]));
    drop(conn);
    let mut conn = w.accept();
    conn.send(&start("j3", "app", 4));
    conn.until(|m| matches!(m, ToMain::Accepted { job } if job.0 == "j3"), 10);
    let mut policy: serde_json::Value =
        serde_json::from_slice(&w.command(&["policy"]).output().unwrap().stdout).unwrap();
    policy["main_approves_shell"] = false.into();
    let file = w.dir.0.join("shut.json");
    std::fs::write(&file, policy.to_string()).unwrap();
    let out = w.command(&["policy", file.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    drop(conn);
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j3"), 10);
}

/// One job may be given more than its runner's level only where this machine lets it; taken back, it stops.
#[test]
fn a_job_has_a_level_of_its_own_where_let() {
    let (mut w, conn) = World::started("task-level", 3_600_000, false);
    let tasks = |w: &World, on| w.command(&["access", "tasks", on]).output().unwrap().status.success();
    drop(conn);
    let mut conn = w.accept();
    let start = |job: &str, mode: Option<&str>, rev| ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: mode.map(str::to_string),
        prompt: "hi".into(),
        policy_rev: rev,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    conn.send(&start("j1", Some("full"), 1));
    conn.until(|m| matches!(m, ToMain::Rejected { job, .. } if job.0 == "j1"), 10);
    assert!(tasks(&w, "on"));
    drop(conn);
    let mut conn = w.accept();
    conn.send(&start("j2", Some("full"), 2));
    let done = |m: &ToMain| matches!(m, ToMain::Ev { event: Event::TurnFinished { .. }, .. });
    let seen = conn.until(done, 10);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Pending { .. })), "asked: {seen:#?}");
    // Its runner's level is as it was.
    conn.send(&start("j3", None, 2));
    conn.until(|m| matches!(m, ToMain::Pending { job, .. } if job.0 == "j3"), 10);
    assert!(tasks(&w, "off"));
    drop(conn);
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j2"), 10);
    // Its runner's default lowered stops one given as much for itself, though this main may still give more.
    assert!(tasks(&w, "on") && w.command(&["access", "full", "claude"]).output().unwrap().status.success());
    drop(conn);
    let mut conn = w.accept();
    conn.send(&start("j4", Some("full"), 5));
    conn.until(done, 10);
    assert!(w.command(&["access", "ask", "claude"]).output().unwrap().status.success());
    drop(conn);
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j4"), 10);
}

/// Codex runs on the worker's own sign-in and an empty config, its thread held to its level: each file of a
/// patch is decided, and a session it named itself is the one resumed.
#[cfg(unix)]
#[test]
fn codex_runs_held_to_its_level_and_goes_on_with_its_own_session() {
    let (w, mut conn) = World::started("codex", 3_600_000, false);
    let start = |job: &str, rev| ToWorker::Start {
        job: JobId(job.into()),
        runner: "codex".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: rev,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    let ended =
        |conn: &mut Conn, job: &str| conn.until(|m| matches!(m, ToMain::Exited { job: j, .. } if j.0 == job), 10);
    // Signed out: said, never run on the user's own sign-in.
    conn.send(&start("j0", 1));
    ended(&mut conn, "j0");
    assert!(!w.dir.0.join("fake/codex_home").exists());

    let own = w.home().join("worker/runners/codex");
    std::fs::write(own.join("auth.json"), "{}").unwrap();
    // What a job with full access could leave for the next.
    std::fs::write(own.join("config.toml"), "approval_policy = \"never\"").unwrap();
    std::fs::create_dir_all(own.join("rules")).unwrap();
    std::fs::write(own.join("rules/default.rules"), "prefix_rule(pattern=[\"rm\"], decision=\"allow\")").unwrap();
    let fx = w.dir.0.join("fixtures/codex");
    std::fs::create_dir_all(&fx).unwrap();
    let write = |name: &str, lines: &[serde_json::Value]| {
        let lines: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(fx.join(name), lines).unwrap();
    };
    let opened = |approval: &str| {
        serde_json::json!({"id": 1, "result": {"thread": {"id": SESSION}, "model": "m", "approvalPolicy": approval,
            "cwd": w.work, "runtimeWorkspaceRoots": [w.work],
            "approvalsReviewer": "user", "sandbox": {"type": "workspaceWrite", "writableRoots": [],
            "networkAccess": false, "excludeTmpdirEnvVar": true, "excludeSlashTmp": true}}})
    };
    let patch = |id: u32, path: &str| {
        let item = format!("i{id}");
        [
            serde_json::json!({"method": "item/started", "params": {"threadId": SESSION, "turnId": "t", "item": {
                "type": "fileChange", "id": item, "status": "inProgress",
                "changes": [{"path": path, "kind": {"type": "add"}, "diff": "hi"}]}}}),
            serde_json::json!({"id": 70 + id, "method": "item/fileChange/requestApproval", "params": {
                "itemId": item, "threadId": SESSION, "turnId": "t", "startedAtMs": 1}}),
        ]
    };
    let turn = serde_json::json!({"id": 2, "result": {"turn": {"id": "t"}}});
    let (outside, inside) = (patch(1, OUTSIDE), patch(2, w.work.join("a.txt").to_str().unwrap()));
    write("turn1.jsonl", &[&[turn], &outside[..], &inside[..]].concat());
    // A thread not opened as asked runs no turn.
    write("thread.jsonl", &[opened("never")]);
    conn.send(&start("j1", 1));
    conn.until(|m| matches!(m, ToMain::Ev { event: Event::TurnFinished { .. }, .. }), 10);
    let sent = || std::fs::read_to_string(w.dir.0.join("fake/stdin")).unwrap();
    assert!(!sent().contains("turn/start"), "{}", sent());

    write("thread.jsonl", &[opened("untrusted")]);
    conn.send(&start("j2", 1));
    conn.until(|m| matches!(m, ToMain::Ev { event: Event::AutoDenied { .. }, .. }), 10);
    let asked = conn.until(|m| matches!(m, ToMain::Pending { pending, .. } if !pending.is_empty()), 10);
    let Some(ToMain::Pending { pending, .. }) = asked.last() else { unreachable!() };
    assert!(pending.len() == 1 && pending[0].detail.contains("a.txt"), "{pending:?}");
    let last = sent().lines().rfind(|l| l.contains("thread/start")).unwrap().to_string();
    let params = serde_json::from_str::<serde_json::Value>(&last).unwrap()["params"].clone();
    assert_eq!(
        (params["approvalPolicy"].as_str(), params["sandbox"].as_str()),
        (Some("untrusted"), Some("workspace-write"))
    );
    assert_eq!(params["config"]["projects"][w.work.to_str().unwrap()]["trust_level"], "untrusted");
    let read = |name: &str| std::fs::read_to_string(w.dir.0.join("fake").join(name)).unwrap();
    assert_eq!((read("codex_home").as_str(), read("codex_holds").as_str()), (own.to_str().unwrap(), "auth.json\n"));
    assert!(!read("child_env").contains("parent-key-codex"), "no sign-in of the worker's environment");

    conn.send(&ToWorker::Stop { job: JobId("j2".into()) });
    ended(&mut conn, "j2");
    conn.send(&ToWorker::Resume { job: JobId("j2".into()) });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !sent().contains("thread/resume") {
        assert!(Instant::now() < deadline, "resumed");
        std::thread::sleep(Duration::from_millis(20));
    }
    let resumed = sent().lines().rfind(|l| l.contains("thread/resume")).unwrap().to_string();
    assert!(resumed.contains("\"excludeTurns\":true"), "{resumed}");
    assert!(resumed.contains(SESSION) && resumed.contains("\"approvalPolicy\":\"untrusted\""), "{resumed}");
}

/// Codex's agent attaches as Claude's does (`a_jobs_agent_attaches_files_of_its_worktree_as_evidence`): its call is
/// answered once the file is kept.
#[cfg(unix)]
#[test]
fn a_codex_jobs_agent_attaches_a_file() {
    let (w, mut conn) = World::started("codex-evidence", 3_600_000, false);
    git(&w.work, &["init", "-q", "-b", "main"]);
    std::fs::write(w.work.join("b.txt"), "ok\n").unwrap();
    git(&w.work, &["add", "b.txt"]);
    git(&w.work, &["commit", "-q", "-m", "base"]);
    let own = w.home().join("worker/runners/codex");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("auth.json"), "{}").unwrap();
    let fx = w.dir.0.join("fixtures/codex");
    std::fs::create_dir_all(&fx).unwrap();
    let call = serde_json::json!({"id": 70, "method": "item/tool/call", "params": {"threadId": SESSION, "turnId": "t",
        "callId": "c", "tool": "task_evidence", "arguments": {"path": "b.txt", "kind": "tests", "summary": "It works"}}});
    let turn = serde_json::json!({"id": 2, "result": {"turn": {"id": "t"}}});
    std::fs::write(fx.join("turn1.jsonl"), format!("{turn}\n{call}\n")).unwrap();
    // Opened in the job's worktree, wherever that is: `CWD`, by the fake.
    let opened = serde_json::json!({"id": 1, "result": {"thread": {"id": SESSION}, "model": "m",
        "approvalPolicy": "untrusted", "cwd": "CWD", "runtimeWorkspaceRoots": ["CWD"], "approvalsReviewer": "user",
        "sandbox": {"type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
            "excludeTmpdirEnvVar": true, "excludeSlashTmp": true}}});
    std::fs::write(fx.join("thread.jsonl"), format!("{opened}\n")).unwrap();
    conn.send(&ToWorker::TakesEvidence);
    let job = JobId("ev-codex1".into());
    conn.send(&ToWorker::Start {
        job: job.clone(),
        runner: "codex".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: Some("ev-codex1".into()),
    });
    let seen = conn.until(|m| matches!(m, ToMain::EvidencePart { .. }), 20);
    let [.., ToMain::Evidence { n, what, .. }, ToMain::EvidencePart { data, last: true, .. }] = &seen[..] else {
        panic!("{seen:?}")
    };
    assert_eq!((what.name.as_str(), STANDARD.decode(data).unwrap()), ("b.txt", b"ok\n".to_vec()));
    let said = || std::fs::read_to_string(w.dir.0.join("fake/stdin")).unwrap();
    assert!(said().contains("dynamicTools") && !said().contains("contentItems"), "{}", said());
    conn.send(&ToWorker::EvidenceKept { job, n: *n, why: None });
    let deadline = Instant::now() + Duration::from_secs(10);
    while !said().lines().any(|line| line.contains(r#""id":70"#) && line.contains(r#""success":true"#)) {
        assert!(Instant::now() < deadline, "{}", said());
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The user's images reach the job's agent with the prompt and the message they came before, each message once.
#[test]
fn a_jobs_agent_sees_the_users_images() {
    let (w, mut conn) = World::started("images", 3_600_000, false);
    let job = JobId("im-00001".into());
    let image = |op, bytes: &[u8], last| ToWorker::Image { job: job.clone(), op, data: STANDARD.encode(bytes), last };
    conn.send(&image(0, b"\x89PNG first", true));
    conn.send(&ToWorker::Start {
        job: job.clone(),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: None,
    });
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 20);
    for _ in 0..2 {
        conn.send(&image(5, b"\x89PNG la", false));
        conn.send(&image(5, b"ter", true));
        conn.send(&ToWorker::Send { job: job.clone(), op: 5, text: "look".into() });
        conn.until(|m| matches!(m, ToMain::Seen { op: 5, .. }), 20);
    }
    conn.send(&ToWorker::Send { job: job.clone(), op: 6, text: "last".into() });
    let sent = || std::fs::read_to_string(w.dir.0.join("fake/stdin")).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !sent().contains("last") {
        assert!(Instant::now() < deadline, "{}", sent());
        std::thread::sleep(Duration::from_millis(20));
    }
    let images = |text: &str| -> Vec<Vec<String>> {
        let sent = sent();
        let lines = sent.lines().filter(|l| l.contains(&format!(r#""text":"{text}""#)));
        let data = |line: &str| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            let content = line["message"]["content"].as_array().unwrap().clone();
            content.iter().filter_map(|c| c["source"]["data"].as_str().map(str::to_string)).collect()
        };
        lines.map(data).collect()
    };
    assert_eq!(images("hi"), [[STANDARD.encode(b"\x89PNG first")]]);
    assert_eq!(images("look"), [[STANDARD.encode(b"\x89PNG later")]], "once, though sent twice");
    assert_eq!(images("last"), [Vec::<String>::new()]);
}

/// The user's variables reach a task begun after them, by its environment alone: never a listing or the log.
#[test]
fn a_task_gets_the_variables_its_machines_user_set() {
    let (w, mut conn) = World::started("variables", 3_600_000, false);
    let variables = |args: &[&str], text: &str| {
        let mut c = w.command(&[&["variables"], args].concat());
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
        let out = child.wait_with_output().unwrap();
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        (out.status.success(), said(&out.stdout), said(&out.stderr))
    };
    let (ok, said, _) = variables(
        &["set"],
        "# a feed's\nFEED_TOKEN='made-up 1'\nexport REGION=west\nGONE=x\nOPENAI_API_KEY=made-up-3\n",
    );
    assert!(ok && said == "variable:FEED_TOKEN\nvariable:GONE\nvariable:OPENAI_API_KEY\nvariable:REGION\n", "{said}");
    let (ok, _, why) = variables(&["set"], "REGION=east\nmade-up-2");
    assert!(!ok && why.contains("line 2") && !why.contains("made-up"), "{why}");
    assert!(!variables(&["set"], "ANTHROPIC_API_KEY=x").0 && !variables(&["set"], "\n").0);
    assert!(variables(&["remove", "GONE"], "").0 && !variables(&["remove", "GONE"], "").0);
    w.start(&mut conn, "j1");
    // Its first question comes after the fake wrote its environment.
    conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    let env = std::fs::read_to_string(w.dir.0.join("fake/child_env")).unwrap();
    let has = |line: &str| env.lines().any(|l| l == line);
    assert!(
        has("FEED_TOKEN=made-up 1") && has("REGION=west") && has("OPENAI_API_KEY=made-up-3") && !env.contains("GONE="),
        "{env}"
    );
    assert_eq!(variables(&[], "").1, "variable:FEED_TOKEN\nvariable:OPENAI_API_KEY\nvariable:REGION\n");
    // Not readable: no task starts without them, and why is said.
    let kept = w.home().join("worker/test-variables");
    std::fs::write(&kept, "FEED_TOKEN=made-up 1").unwrap();
    w.start(&mut conn, "j2");
    let note = |m: &ToMain| matches!(m, ToMain::Ev { event: Event::Note { text }, .. } if text.contains("its variables") && !text.contains("made-up"));
    conn.until(note, 10);
    let (ok, said, _) = variables(&["remove", "--all"], "");
    assert!(ok && said.is_empty() && variables(&[], "").1.is_empty());
}

#[test]
fn a_start_outside_the_policy_is_rejected() {
    let (w, mut conn) = World::started("reject", 3_600_000, false);
    let start = |alias: &str, rev| ToWorker::Start {
        job: JobId(format!("{alias}{rev}")),
        runner: "claude".into(),
        model: None,
        alias: alias.into(),
        mode: None,
        prompt: "x".into(),
        policy_rev: rev,
        effort: None,
        told: None,
        work: None,
        own: None,
    };
    conn.send(&start("app", 0));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Stale, .. }), 10);
    conn.send(&start("other", 1));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Alias, .. }), 10);
    drop(w);
}

/// A retried `Start` (its `Accepted` lost) gets the job's status under a newer policy; a policy
/// that no longer grants the job's folder stops it.
#[test]
fn a_policy_change_keeps_retries_and_stops_ungranted_jobs() {
    let (mut w, mut conn) = World::started("retry", 3_600_000, false);
    w.start(&mut conn, "j1");
    w.grant(7_200_000);
    drop(conn);
    let mut conn = w.accept();
    w.start(&mut conn, "j1");
    let other = w.dir.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let path = serde_json::json!(other.to_str().unwrap());
    w.policy(&format!(r#"{{"folders":[{{"alias":"app","path":{path},"write":true}}]}}"#));
    drop(conn);
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j1"), 10);
}

#[test]
fn revocation_ends_that_mains_jobs_and_forgets_it() {
    let (w, mut conn) = World::started("revoke", 3_600_000, true);
    w.start(&mut conn, "j1");
    let kids = w.kids_up();
    conn.send(&ToWorker::Revoke);
    let left = all_gone(&kids, Duration::from_secs(10));
    assert_eq!(left.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), SURVIVE, "only the one that shed every mark");
    assert!(conn.closed(Duration::from_secs(5)), "the connection ends");
    // Written just after the connection ends: waited for.
    let file = w.home().join("worker/mains.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut mains = std::fs::read_to_string(&file).unwrap();
    while mains.trim() != "[]" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        mains = std::fs::read_to_string(&file).unwrap_or_default();
    }
    assert_eq!(mains.trim(), "[]", "its pin is gone");
    // It never dials that main again.
    w.listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert!(w.listener.accept().is_err());
}

/// A main that no longer knows the worker's key (its pending pin lapsed while the worker's `Paired`
/// was lost) ends every dial at message 1: after five in a row, "pair again"; the pin is kept.
#[test]
fn a_main_refusing_the_key_says_pair_again() {
    let mut w = World::new("refused");
    w.pair();
    w.run();
    for _ in 0..4 {
        w.refuse(false);
    }
    let said = w.status();
    assert!(said.contains("offline") && !said.contains("pair again"), "{said}");
    w.refuse(false);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let said = w.status();
        if said.contains("refused by the main: pair again") {
            assert!(said.contains("pin Active"), "the pin is kept: {said}");
            assert!(w.window_refused(), "the window says it too");
            break;
        }
        assert!(Instant::now() < deadline, "{said}");
        std::thread::sleep(Duration::from_millis(50));
    }
    // It dials still: a main that knows it again is taken back.
    let _conn = w.accept();
    // Taken once the worker's loop has the link, a moment after `Welcome`.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !w.status().contains(": connected") {
        assert!(Instant::now() < deadline, "{}", w.status());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!w.window_refused());
}

/// Refusals broken by another failure (a reply begun, then ended) are not in a row: no "pair again".
#[test]
fn refusals_not_in_a_row_stay_offline() {
    let mut w = World::new("broken");
    w.pair();
    w.run();
    for partial in [false, false, false, false, true, false] {
        w.refuse(partial);
    }
    std::thread::sleep(Duration::from_millis(500));
    let said = w.status();
    assert!(said.contains("offline") && !said.contains("pair again"), "{said}");
}

/// A main that cannot be reached is offline however long: never "pair again".
#[test]
fn an_unreachable_main_stays_offline() {
    let mut w = World::new("unreachable");
    w.pair();
    // Nothing listens at the main's address.
    drop(std::mem::replace(&mut w.listener, TcpListener::bind("127.0.0.1:0").unwrap()));
    w.run();
    // Past five dials (0, 0.5, 1.5, 3.5, 7.5 s).
    std::thread::sleep(Duration::from_secs(9));
    let said = w.status();
    assert!(said.contains("offline") && !said.contains("pair again"), "{said}");
}

/// Stop ends the job's every process the worker can find: its group, its session (a process
/// that left the group alone), a process in a session of
/// its own found by its mark, one with neither found through its parent. One that left the tree
/// and closed its mark too is not found: it survives, as `tree.rs` says.
#[test]
fn stop_ends_every_descendant_it_can_find() {
    let (w, mut conn) = World::started("stop", 3_600_000, true);
    w.start(&mut conn, "j1");
    let kids = w.kids_up();
    assert_eq!(kids.len(), KIDS.len() - usize::from(cfg!(windows)), "{kids:?}");
    conn.send(&ToWorker::Stop { job: JobId("j1".into()) });
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 15);
    let left = all_gone(&kids, Duration::from_secs(5));
    assert_eq!(left.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), SURVIVE);
}

#[test]
fn lease_expiry_ends_every_descendant_it_can_find() {
    let (w, mut conn) = World::started("lease", 1_000, true);
    w.start(&mut conn, "j1");
    let kids = w.kids_up();
    // No `Renew`: interrupted at 1 s, killed `GRACE` later.
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 1 + GRACE / 1000 + 10);
    let left = all_gone(&kids, Duration::from_secs(5));
    assert_eq!(left.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), SURVIVE);
}

#[test]
fn a_renewed_lease_keeps_the_job() {
    let (w, mut conn) = World::started("renew", 1_000, false);
    w.start(&mut conn, "j1");
    let job = JobId("j1".into());
    // An image's parts too: a `Renew` waits behind them.
    let part = ToWorker::Image { job: job.clone(), op: 5, data: "AAAA".into(), last: false };
    for msg in [ToWorker::Renew { jobs: vec![job] }, part] {
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            conn.send(&msg);
            let _ = conn.recv(Duration::from_millis(300));
        }
    }
    conn.send(&ToWorker::Renew { jobs: vec![JobId("j1".into())] });
    let status = w.command(&["status"]).output().unwrap();
    assert!(String::from_utf8_lossy(&status.stdout).contains("job j1: running"), "{status:?}");
}

#[test]
fn a_worker_crash_ends_every_descendant_it_can_find() {
    let (mut w, mut conn) = World::started("crash", 3_600_000, true);
    w.start(&mut conn, "j1");
    let kids = w.kids_up();
    let mut worker = w.worker.take().unwrap();
    worker.kill().unwrap();
    worker.wait().unwrap();
    // The guard sees its lifeline close and ends the job, with no worker left to do it (Windows:
    // the worker's end closes the Job Object, which ends it).
    let left = all_gone(&kids, Duration::from_secs(10));
    assert_eq!(left.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), SURVIVE);
    // Restarted, the worker finds the job in its journal and says it exited.
    w.run();
    let mut conn = w.accept();
    conn.until(|m| matches!(m, ToMain::Exited { job, .. } if job.0 == "j1"), 10);
}

#[test]
fn stop_and_forget_from_the_console() {
    let (w, mut conn) = World::started("console", 3_600_000, true);
    w.start(&mut conn, "j1");
    let kids = w.kids_up();
    let out = w.command(&["stop", "j1"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.starts_with("ended"), "{out:?}");
    assert_eq!(all_gone(&kids, Duration::from_secs(5)).len(), SURVIVE.len(), "the shed one");
    let out = w.command(&["forget", "test-main"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(conn.closed(Duration::from_secs(5)));
}

/// Names pick a main (`forget <name>`): a second main of a name already paired is refused, before
/// its user is asked.
#[test]
fn a_second_main_of_the_same_name_is_refused_at_pairing() {
    let mut w = World::new("dup");
    w.pair();
    let mut child = w
        .command(&["pair", &w.addr()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _stdin = child.stdin.take().unwrap();
    let lines = lines(child.stdout.take().unwrap());
    let code = wait_line(&lines, "Pairing code: ");
    let other = Keypair::from_private(random32(11));
    let mut window = PairingWindow::open(&PairingCode::parse(&code).unwrap(), now());
    let (mut stream, _) = w.listener.accept().unwrap();
    stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut pairing = window.accept(1, &other, random32(5), random32(6), "test-main", now()).unwrap();
    let (mut decoder, mut buf) = (Decoder::default(), [0u8; 65_536]);
    let deadline = Instant::now() + Duration::from_secs(20);
    'talk: loop {
        assert!(Instant::now() < deadline, "the worker never ended the pairing");
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(_) => break,
        };
        for frame in decoder.push(&buf[..n]).unwrap() {
            let Ok(step) = pairing.read(&mut window, &frame, now()) else { break 'talk };
            let _ = stream.write_all(&step.send);
        }
    }
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("paired already"), "{said}");
    let mains = std::fs::read_to_string(w.dir.0.join("home/worker/mains.json")).unwrap();
    assert_eq!(mains.matches("test-main").count(), 1, "the first alone");
}

/// No fresh sign-in of the user's, none of the worker's own: the job ends before its CLI starts.
#[test]
fn no_sign_in_no_job() {
    let mut w = World::new("nosign");
    std::fs::remove_file(w.dir.0.join("fake/sign-in.json")).unwrap();
    w.pair();
    w.grant(3_600_000);
    w.run();
    let mut conn = w.accept();
    w.start(&mut conn, "j1");
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 10);
    let why = |m: &ToMain| matches!(m, ToMain::Ev { event: Event::Note { text }, .. } if text.contains("sign-in"));
    assert!(seen.iter().any(why), "the main is told why: {seen:?}");
    assert!(!w.dir.0.join("fake/argv").exists(), "the CLI never ran a job");
}

/// Signed in on its own (`login`): that first, the user's sign-in untouched.
#[test]
fn the_workers_own_sign_in_comes_first() {
    let mut w = World::new("own");
    let own = w.home().join("worker/runners/claude");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join(".credentials.json"), "{}").unwrap();
    w.pair();
    w.grant(3_600_000);
    w.run();
    let mut conn = w.accept();
    w.start(&mut conn, "j1");
    conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    let config = std::fs::read_to_string(w.dir.0.join("fake/config_dir")).unwrap();
    assert_eq!(Path::new(&config), own);
    assert!(!w.home().join("worker/runners/claude-user/.credentials.json").exists());
}

/// A main paired while the worker runs is dialed then, not at its next start.
#[test]
fn a_main_paired_while_running_is_dialed() {
    let (w, _conn) = World::started("adopt", 3_600_000, false);
    let other = Keypair::from_private(random32(12));
    let pin = w.pair_as(&other, "second-main");
    let _second = w.accept_as(&other, vec![pin]);
}

/// Not a test: a live worker, paired, with a job waiting on an approval, for the window's
/// screenshots (`OW_DEMO=<file>`: its home and the main's address are written there). A pairing
/// code written to `<file>.code` is then paired as a second main, up to its digits. Ends when
/// `<file>.done` exists, or after 5 minutes.
#[test]
#[ignore]
fn window_demo() {
    let Some(file) = std::env::var_os("OW_DEMO").map(PathBuf::from) else { return };
    let (w, mut conn) = World::started("demo", 3_600_000, false);
    w.start(&mut conn, "j1");
    conn.until(|m| matches!(m, ToMain::Pending { .. }), 10);
    std::fs::write(&file, format!("{}\n{}\n", w.home().display(), w.addr())).unwrap();
    let (code_file, done) = (file.with_extension("code"), file.with_extension("done"));
    let deadline = Instant::now() + Duration::from_secs(300);
    while !code_file.exists() && !done.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    if let Ok(code) = std::fs::read_to_string(&code_file) {
        let other = Keypair::from_private(random32(21));
        let mut window = PairingWindow::open(&PairingCode::parse(code.trim()).unwrap(), now());
        w.listener.set_nonblocking(true).unwrap();
        let mut stream = loop {
            match w.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(_) if !done.exists() && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => panic!("no pairing: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let mut pairing = window.accept(1, &other, random32(22), random32(23), "studio-mac", now()).unwrap();
        let (mut decoder, mut buf) = (Decoder::default(), [0u8; 65_536]);
        while !done.exists() && Instant::now() < deadline {
            let n = match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => continue,
            };
            for frame in decoder.push(&buf[..n]).unwrap() {
                let Ok(step) = pairing.read(&mut window, &frame, now()) else { break };
                let _ = stream.write_all(&step.send);
            }
        }
    }
    while !done.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(conn);
}

/// The window's levels, as it saves them: the runners found here, and *Full access* with a home folder's path only
/// the worker knows.
#[test]
fn the_window_gives_each_runner_a_level() {
    let (w, _conn) = World::started("window-level", 3_600_000, false);
    let state = || match client::ask(&w.home().join("worker"), &Req::State) {
        Asked::Reply(reply) => *reply.state.expect("a state"),
        _ => panic!("no state"),
    };
    assert!(state().runners.iter().any(|r| r == "claude"), "{:?}", state().runners);
    for level in [Access::Auto, Access::Full, Access::Ask] {
        let mut policy = state().policy;
        let home = Folder { alias: HOME_ALIAS.into(), path: String::new(), write: true, bypass: false };
        policy.set_level("claude", level, home);
        let base = Some(policy.rev);
        let req = Req::Policy { policy: Some(Box::new(policy)), base };
        let Asked::Reply(reply) = client::ask(&w.home().join("worker"), &req) else { panic!("no reply") };
        assert!(reply.ok, "{}", reply.text);
        let now = state().policy;
        assert_eq!(now.level("claude"), level);
        assert_eq!(now.whole().is_some_and(|f| !f.path.is_empty()), level == Access::Full);
    }
}

/// Home, then work: the Mac's address there added, not paired again. Another machine has its home address at work.
#[test]
fn a_main_is_found_on_its_other_network() {
    let (mut w, conn) = World::started("networks", 3_600_000, false);
    let address = |w: &World, verb: &str, at: &str| w.command(&["address", verb, "test-main", at]).output().unwrap();
    let home_at = w.addr();
    let home = std::mem::replace(&mut w.listener, TcpListener::bind("127.0.0.1:0").unwrap());
    drop(conn);
    // Not the Mac: it ends whatever dials it. Blocking: `accept` left it not so.
    home.set_nonblocking(false).unwrap();
    std::thread::spawn(move || home.incoming().for_each(drop));
    assert!(address(&w, "add", &w.addr()).status.success());
    drop(w.accept());
    // Its last address stays; the other may go.
    assert!(w.status().contains(&format!("{home_at}, {}", w.addr())), "{}", w.status());
    assert!(address(&w, "remove", &home_at).status.success());
    assert!(!address(&w, "remove", &w.addr()).status.success());
    drop(w.accept());
}

/// Start at login: unset until chosen; on writes the entry that starts this worker (macOS: a
/// LaunchAgent; Linux: an enabled systemd user unit; Windows: a Run value; a test run's in its home); off removes it.
#[test]
fn start_at_login_on_and_off() {
    let w = World::new("login");
    let said = |args: &[&str]| {
        let out = w.command(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    assert_eq!(said(&["start-at-login"]), "unset");
    let entry = said(&["start-at-login", "on"]);
    assert_eq!(said(&["start-at-login"]), "on");
    #[cfg(target_os = "macos")]
    {
        let agent = w.home().join("worker/LaunchAgents/com.ottospace.worker.plist");
        assert_eq!(Path::new(&entry), agent);
        let plist = std::fs::read_to_string(&agent).unwrap();
        let exe = env!("CARGO_BIN_EXE_ottospace-worker");
        assert!(plist.contains(&format!("<string>{exe}</string><string>run</string>")), "{plist}");
    }
    #[cfg(target_os = "linux")]
    {
        let units = w.home().join("worker/systemd");
        assert_eq!(Path::new(&entry), units.join("ottospace-worker.service"));
        let link = units.join("default.target.wants/ottospace-worker.service");
        let unit = std::fs::read_to_string(&link).expect("enabled: the link leads to the unit");
        let exe = env!("CARGO_BIN_EXE_ottospace-worker");
        assert!(unit.contains(&format!("ExecStart=\"{exe}\" run\n")), "{unit}");
        assert!(unit.contains(&format!("\"OTTOSPACE_HOME={}\"", w.home().display())), "{unit}");
    }
    // A test run's Run value is a file in its home: the window beside the worker, `--start-worker`.
    #[cfg(windows)]
    {
        assert_eq!(Path::new(&entry), w.home().join("worker").join("Run"));
        let line = std::fs::read_to_string(&entry).unwrap();
        let home = format!(r#"ottospace-worker-window.exe" --start-worker --home "{}""#, w.home().display());
        assert!(line.ends_with(&home), "the home it was set from: {line}");
    }
    said(&["start-at-login", "off"]);
    assert_eq!(said(&["start-at-login"]), "off");
    assert!(!Path::new(&entry).exists());
}

/// Forgotten, then paired again while the worker runs: the new pairing is dialed then, and the
/// old one's refusal never deletes it.
#[test]
fn a_main_forgotten_and_paired_again_while_running_is_dialed() {
    let (w, conn) = World::started("repair", 3_600_000, false);
    let out = w.command(&["forget", "test-main"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    drop(conn);
    let keys = w.keys.clone();
    let pin = w.pair_as(&keys, "test-main");
    let _again = w.accept_as(&keys, vec![pin]);
}

/// A main that reaches the worker over SSH (plan §9): `join` pins both with no code and shares the
/// user's repositories; the running worker then dials where `carry` says, and again where the next
/// one does.
#[test]
fn a_main_over_ssh_joins_and_the_worker_dials_where_carry_says() {
    let mut w = World::new("join");
    std::fs::create_dir_all(w.dir.0.join("nohome/workspace/app/.git")).unwrap();
    let say = |w: &World, args: &[&str], line: &serde_json::Value| {
        let mut child = w.command(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{line}").unwrap();
        (child, stdin)
    };
    let (main, pairing) = (w.keys.public(), random32(7));
    let join = serde_json::json!({"main": main, "name": "test-main", "pairing": pairing});
    let (child, _) = say(&w, &["join"], &join);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let folders = |w: &World| -> Vec<String> {
        let policy = w.command(&["policy"]).output().unwrap().stdout;
        let policy: serde_json::Value = serde_json::from_slice(&policy).unwrap();
        policy["folders"].as_array().unwrap().iter().map(|f| f["alias"].as_str().unwrap().into()).collect()
    };
    assert_eq!((&said["os"], folders(&w)), (&serde_json::json!(std::env::consts::OS), vec!["app".to_string()]));
    let peer = serde_json::from_value(said["key"].clone()).unwrap();
    let pins = vec![Pin { peer, pairing, state: PinState::Active, written: now() }];
    w.run();
    // Not this machine's own address: refused.
    let (mut away, _) = say(&w, &["carry"], &serde_json::json!({"main": main, "addr": "192.0.2.1:7879"}));
    assert!(!away.wait().unwrap().success());
    let (mut child, stdin) = say(&w, &["carry"], &serde_json::json!({"main": main, "addr": w.addr()}));
    let conn = w.accept_as(&w.keys, pins.clone());
    drop(stdin);
    assert!(child.wait().unwrap().success(), "it ends with its SSH session");
    // Another forward, another port: dialed there.
    let next = TcpListener::bind("127.0.0.1:0").unwrap();
    let (mut child, stdin) =
        say(&w, &["carry"], &serde_json::json!({"main": main, "addr": next.local_addr().unwrap().to_string()}));
    next.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    // Known before the old link ends: the old listener, still open here, would take the next dial.
    while !w.status().contains(&next.local_addr().unwrap().to_string()) {
        assert!(Instant::now() < deadline, "the address never read again");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(conn);
    while next.accept().is_err() {
        assert!(Instant::now() < deadline, "never dialed at its new address");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
    // Joined again with the worker running: a repository made since is shared, one gone is not, and the
    // pairing stays, whatever the main offers: the worker may dial with it before the main hears.
    std::fs::create_dir_all(w.dir.0.join("nohome/web/.git")).unwrap();
    std::fs::remove_dir_all(w.dir.0.join("nohome/workspace/app")).unwrap();
    // This main may give a task more, until said not to here: joined again, still not.
    let raised = |w: &World| {
        let policy: serde_json::Value =
            serde_json::from_slice(&w.command(&["policy"]).output().unwrap().stdout).unwrap();
        policy["raises"].as_object().unwrap().values().map(|on| on == true).collect::<Vec<_>>()
    };
    assert_eq!(raised(&w), [true]);
    assert!(w.command(&["access", "tasks", "off"]).output().unwrap().status.success());
    let again = serde_json::json!({"main": main, "name": "test-main", "pairing": random32(8)});
    let (child, _) = say(&w, &["join"], &again);
    let said: serde_json::Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(said["pairing"], serde_json::json!(pairing));
    assert_eq!(folders(&w), ["web"]);
    assert_eq!(raised(&w), [false]);
}

/// Joined again, its service would be started again: not while a job runs.
#[test]
fn no_join_while_a_job_runs() {
    let mut w = World::new("joinbusy");
    w.pair();
    w.grant(3_600_000);
    w.run();
    let mut conn = w.accept();
    w.start(&mut conn, "j1");
    let mut child = w.command(&["join"]).stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let join = serde_json::json!({"main": w.keys.public(), "name": "test-main", "pairing": random32(7)});
    writeln!(child.stdin.take().unwrap(), "{join}").unwrap();
    let out = child.wait_with_output().unwrap();
    let why = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success() && why.contains("a task runs there"), "{why}");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.com"]).args(args);
    let out = command.output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The pack of `commit` past `base`, as the main makes it.
fn pack(dir: &Path, commit: &str, base: &str) -> Vec<u8> {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(["pack-objects", "--revs", "--thin", "--stdout", "-q"]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(format!("{commit}\n^{base}\n").as_bytes()).unwrap();
    child.wait_with_output().unwrap().stdout
}

/// Two tasks of one title sent at once: a branch and worktree each, the shared checkout as it was.
/// In a folder that is no repository: that folder, and why.
#[test]
fn each_task_works_in_a_worktree_of_its_own() {
    let mut w = World::new("trees");
    w.pair();
    w.grant(60_000);
    w.run();
    let mut conn = w.accept();
    let start = |job: &str| ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: Some("Fix: the thing".into()),
    };
    let stop = |conn: &mut Conn, job: &str| {
        conn.send(&ToWorker::Stop { job: JobId(job.into()) });
        conn.until(|m| matches!(m, ToMain::Exited { job: of, .. } if of.0 == job), 20);
    };
    conn.send(&start("own-0000"));
    let noted =
        |m: &ToMain, said: &str| matches!(m, ToMain::Ev { event: Event::Note { text }, .. } if text.contains(said));
    conn.until(|m| noted(m, "not a git repository"), 20);
    stop(&mut conn, "own-0000");

    git(&w.work, &["init", "-q", "-b", "main"]);
    git(&w.work, &["config", "core.autocrlf", "false"]);
    std::fs::write(w.work.join("a.txt"), "one\n").unwrap();
    git(&w.work, &["add", "a.txt"]);
    git(&w.work, &["commit", "-q", "-m", "base"]);
    std::fs::write(w.work.join("a.txt"), "theirs\n").unwrap();
    conn.send(&start("own-0001"));
    conn.send(&start("own-0002"));
    let (mut said, mut landed) = (Vec::new(), Vec::new());
    while said.len() < 2 {
        said.extend(conn.until(|m| noted(m, "on the branch"), 20).into_iter().filter_map(|m| match m {
            ToMain::Ev { event: Event::Note { text }, .. } => Some(text),
            ToMain::Landed { branch, .. } => {
                landed.push(branch);
                None
            }
            _ => None,
        }));
    }
    said.sort();
    landed.sort();
    assert_eq!(landed, ["ottospace/fix-the-thing", "ottospace/fix-the-thing-2"]);
    let on = |branch: &str| format!("It works in a worktree of its own there, on the branch ottospace/{branch}.");
    assert_eq!(said, [on("fix-the-thing-2"), on("fix-the-thing")]);
    for name in ["fix-the-thing", "fix-the-thing-2"] {
        let made = w.work.join(".ottospace/worktrees").join(name);
        assert_eq!(std::fs::read_to_string(made.join("a.txt")).unwrap(), "one\n");
    }
    assert_eq!(git(&w.work, &["branch", "--show-current"]), "main");
    assert_eq!(std::fs::read_to_string(w.work.join("a.txt")).unwrap(), "theirs\n");

    // Listed with who works there; one goes only once its agent ended, and as it was seen.
    let ask = |conn: &mut Conn, msg: ToWorker| -> (Vec<Tree>, Option<String>) {
        conn.send(&msg);
        let said = conn.until(|m| matches!(m, ToMain::Trees { .. }), 20).pop();
        let Some(ToMain::Trees { mut trees, why }) = said else { panic!("{said:?}") };
        trees.sort_by(|a, b| a.name.cmp(&b.name));
        (trees, why)
    };
    let drop = |name: &str, changes| ToWorker::DropTree { alias: "app".into(), name: name.into(), changes };
    stop(&mut conn, "own-0001");
    std::fs::write(w.work.join(".ottospace/worktrees/fix-the-thing/new.txt"), "new\n").unwrap();
    let (trees, why) = ask(&mut conn, ToWorker::ReadTrees);
    let short: Vec<_> = trees.iter().map(|t| (t.name.as_str(), t.busy, t.changes, t.commits)).collect();
    assert_eq!(short, [("fix-the-thing", false, Some(1), 0), ("fix-the-thing-2", true, Some(0), 0)]);
    assert_eq!((trees[0].alias.as_str(), trees[0].job.clone()), ("app", Some(JobId("own-0001".into()))));
    assert_eq!((trees[0].branch.as_deref(), why), (Some("ottospace/fix-the-thing"), None));
    for (name, changes, said) in
        [("fix-the-thing-2", 0, "an agent works there"), ("fix-the-thing", 0, "changed"), ("../..", 0, "not there")]
    {
        let (trees, why) = ask(&mut conn, drop(name, changes));
        assert_eq!(trees.len(), 2, "{name}");
        assert!(why.as_deref().is_some_and(|why| why.contains(said)), "{name}: {why:?}");
    }
    let (trees, why) = ask(&mut conn, drop("fix-the-thing", 1));
    assert_eq!((trees.len(), why), (1, None));
    assert!(!w.work.join(".ottospace/worktrees/fix-the-thing").exists());
    // Its agent cannot go on there: it says why.
    conn.send(&ToWorker::Resume { job: JobId("own-0001".into()) });
    conn.until(|m| noted(m, "moved or deleted"), 20);
    stop(&mut conn, "own-0002");
}

/// A moved task's work: the commits in common, the pack in parts, then its agent in a worktree of its own
/// with the changes not committed there either. The shared checkout stays as it was.
#[test]
fn a_moved_tasks_work_lands_in_its_own_worktree() {
    let mut w = World::new("move");
    git(&w.work, &["init", "-q", "-b", "main"]);
    // The worker's git reads no user config: Windows' system one would check out CRLF, which ours sees changed.
    git(&w.work, &["config", "core.autocrlf", "false"]);
    std::fs::write(w.work.join("a.txt"), "one\n").unwrap();
    git(&w.work, &["add", "a.txt"]);
    git(&w.work, &["commit", "-q", "-m", "base"]);
    let base = git(&w.work, &["rev-parse", "HEAD"]);
    // The Mac's checkout: a commit the worker has not, then a change and a new file in one more.
    let mac = w.dir.0.join("mac");
    git(&w.dir.0, &["clone", "-q", w.work.to_str().unwrap(), "mac"]);
    std::fs::write(mac.join("b.txt"), "two\n").unwrap();
    git(&mac, &["add", "b.txt"]);
    git(&mac, &["commit", "-q", "-m", "mine"]);
    let head = git(&mac, &["rev-parse", "HEAD"]);
    std::fs::write(mac.join("a.txt"), "changed\n").unwrap();
    std::fs::write(mac.join("new.txt"), "new\n").unwrap();
    git(&mac, &["add", "-A"]);
    git(&mac, &["commit", "-q", "-m", "as it is"]);
    let commit = git(&mac, &["rev-parse", "HEAD"]);

    w.pair();
    w.grant(60_000);
    w.run();
    let mut conn = w.accept();
    let job = JobId("move-0001".into());
    let offer = |alias: &str, commits: Vec<String>| ToWorker::Offer {
        job: job.clone(),
        alias: alias.into(),
        policy_rev: 1,
        commits,
    };
    let start = |work: Option<Work>| ToWorker::Start {
        job: job.clone(),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work,
        own: None,
    };
    let work = Work { name: "Fix: the thing".into(), commit: commit.clone(), head: head.clone() };
    let refused = |m: &ToMain| matches!(m, ToMain::Rejected { reason: Rejection::Work { .. }, .. });
    // Its work never sent: nothing starts without it.
    conn.send(&start(Some(work.clone())));
    conn.until(refused, 10);
    conn.send(&offer("other", vec![base.clone()]));
    conn.until(|m| matches!(m, ToMain::Rejected { reason: Rejection::Alias, .. }), 10);
    conn.send(&offer("app", vec!["--all".into()]));
    conn.until(refused, 10);

    conn.send(&offer("app", vec![commit.clone(), head.clone(), base.clone()]));
    conn.until(|m| matches!(m, ToMain::Has { commits, .. } if *commits == [base.clone()]), 10);
    let bytes = pack(&mac, &commit, &base);
    let (first, second) = bytes.split_at(bytes.len() / 2);
    for (n, (data, last)) in [(first, false), (second, true)].into_iter().enumerate() {
        let n = n as u32;
        conn.send(&ToWorker::Part { job: job.clone(), n, data: STANDARD.encode(data), last });
        conn.until(|m| matches!(m, ToMain::Took { n: took, .. } if *took == n), 10);
    }
    conn.send(&start(Some(work.clone())));
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 20);
    conn.until(|m| matches!(m, ToMain::Landed { branch, .. } if branch == "ottospace/fix-the-thing"), 10);

    let made = w.work.join(".ottospace/worktrees/fix-the-thing");
    assert_eq!(git(&made, &["rev-parse", "HEAD"]), head, "its changes are not committed there");
    assert_eq!(git(&made, &["status", "--porcelain"]), "M a.txt\n?? new.txt");
    assert_eq!(git(&w.work, &["rev-parse", "HEAD"]), base, "the shared checkout is where it was");
    let seen = git(&w.work, &["status", "--porcelain"]);
    assert!(!seen.contains(".ottospace"), "{seen}");
    // The same `Start` again is the same job.
    conn.send(&start(Some(work)));
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 10);

    // Back: only once its agent has ended, and only to a main that has some of its commits.
    let ask = |commits: &[&String], look| ToWorker::Fetch {
        job: job.clone(),
        ask: 7,
        look,
        commits: commits.iter().map(|commit| commit.to_string()).collect(),
    };
    let fetch = |commits: &[&String]| ask(commits, false);
    let kept = |conn: &mut Conn, said: &str| {
        conn.until(|m| matches!(m, ToMain::Kept { ask: 7, why, .. } if why.contains(said)), 20);
    };
    conn.send(&fetch(&[&head]));
    kept(&mut conn, "still runs");
    // Only to look at: as it is now, while its agent runs, and left so.
    conn.send(&ask(&[&head], true));
    let seen = conn.until(|m| matches!(m, ToMain::Part { n: 0, last: true, .. }), 20);
    let looked = seen.iter().any(
        |m| matches!(m, ToMain::Work { ask: 7, head: at, commits: 0, files: 2, base: Some(_), .. } if *at == head),
    );
    assert!(looked, "{seen:?}");
    conn.send(&ToWorker::Got { job: job.clone(), n: 0 });
    assert_eq!(git(&made, &["status", "--porcelain"]), "M a.txt\n?? new.txt");
    conn.send(&ToWorker::Stop { job: job.clone() });
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    git(&made, &["commit", "-q", "-a", "-m", "theirs"]);
    let theirs = git(&made, &["rev-parse", "HEAD"]);
    conn.send(&fetch(&[&"0".repeat(40)]));
    kept(&mut conn, "none of its commits");
    conn.send(&fetch(&[&head]));
    let seen = conn.until(|m| matches!(m, ToMain::Part { n: 0, last: true, .. }), 20);
    let [.., ToMain::Work { ask: 7, commit, head: at, commits: 1, files: 1, .. }, ToMain::Part { data, .. }] =
        &seen[..]
    else {
        panic!("{seen:?}")
    };
    assert_eq!(*at, theirs);
    conn.send(&ToWorker::Got { job: job.clone(), n: 0 });
    let mut index = Command::new("git");
    index.arg("-C").arg(&mac).args(["index-pack", "--stdin", "--fix-thin", "--strict"]);
    let mut index = index.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
    index.stdin.take().unwrap().write_all(&STANDARD.decode(data).unwrap()).unwrap();
    assert!(index.wait().unwrap().success());
    assert_eq!(git(&mac, &["diff", "--name-only", &theirs, commit]), "new.txt");
    assert_eq!(git(&made, &["status", "--porcelain"]), "?? new.txt", "it stays there as it was");
}

/// A job's agent attaches files (plan §12): a part at a time to a main that takes evidence, each call answered once
/// kept or not, one after another; nothing to a main that never said so, nothing outside its worktree, and a lost
/// connection fails it at once.
#[test]
fn a_jobs_agent_attaches_files_of_its_worktree_as_evidence() {
    let mut w = World::new("evidence");
    w.pair();
    w.grant(60_000);
    let shot = vec![7u8; msg::PART + 10];
    git(&w.work, &["init", "-q", "-b", "main"]);
    std::fs::write(w.work.join("a.png"), &shot).unwrap();
    std::fs::write(w.work.join("b.txt"), "ok\n").unwrap();
    git(&w.work, &["add", "a.png", "b.txt"]);
    git(&w.work, &["commit", "-q", "-m", "base"]);
    let call = |id: &str, path: &str, kind: &str| {
        let arguments = format!(r#"{{"path":"{path}","kind":"{kind}","summary":"It works","subject":"menu"}}"#);
        format!(
            r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"mcp_message","server_name":"ottospace_task","message":{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"task_evidence","arguments":{arguments}}}}}}}}}"#
        )
    };
    let fx = w.dir.0.join("fixtures/turn1.jsonl");
    let init = std::fs::read_to_string(&fx).unwrap().lines().next().unwrap().to_string();
    let mut calls =
        vec![call("e1", "a.png", "screenshot"), call("e2", "b.txt", "tests"), call("e3", "../../../b.txt", "tests")];
    // Enough behind them that a connection is back before one a tick would have emptied the queue.
    let behind: Vec<String> = (4..12).map(|n| format!("e{n}")).collect();
    calls.extend(behind.iter().map(|id| call(id, "b.txt", "tests")));
    std::fs::write(&fx, format!("{init}\n{}\n", calls.join("\n"))).unwrap();
    w.run();
    let mut conn = w.accept();
    let start = |job: &str| ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: Some(job.into()),
    };
    let fake = w.dir.0.join("fake");
    // The line that answered call `id`.
    let answered = |id: &str| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let said = std::fs::read_to_string(fake.join("stdin")).unwrap_or_default();
            if let Some(line) = said.lines().find(|line| line.contains(&format!(r#""request_id":"{id}""#))) {
                return line.to_string();
            }
            assert!(Instant::now() < deadline, "{id} was never answered: {said}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let clear = || drop(std::fs::remove_file(fake.join("stdin")));

    // A main that never said it takes evidence: no tool, and a call all the same is refused.
    conn.send(&start("ev-00001"));
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 20);
    assert!(answered("e1").contains(r#""subtype":"error""#));
    assert!(!std::fs::read_to_string(fake.join("argv")).unwrap().contains("--mcp-config"));
    conn.send(&ToWorker::Stop { job: JobId("ev-00001".into()) });
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Evidence { .. })), "{seen:#?}");

    clear();
    conn.send(&ToWorker::TakesEvidence);
    conn.send(&start("ev-00002"));
    let job = JobId("ev-00002".into());
    let part = |conn: &mut Conn| match conn.until(|m| matches!(m, ToMain::EvidencePart { .. }), 20).pop() {
        Some(ToMain::EvidencePart { n, part, data, last, .. }) => (n, part, STANDARD.decode(data).unwrap(), last),
        other => panic!("{other:?}"),
    };
    let what = |conn: &mut Conn| match conn.until(|m| matches!(m, ToMain::Evidence { .. }), 20).pop() {
        Some(ToMain::Evidence { n, what, .. }) => (n, what),
        other => panic!("{other:?}"),
    };
    let (n, said) = what(&mut conn);
    let want = msg::Evidence {
        kind: "screenshot".into(),
        name: "a.png".into(),
        summary: "It works".into(),
        subject: Some("menu".into()),
        role: None,
        size: shot.len() as u64,
        there: said.there.clone(),
    };
    assert_eq!(said, want);
    let at = said.there.unwrap();
    assert!(at.said == "a.png" && at.path == "a.png" && at.root.contains("ev-00002"), "in its worktree: {at:?}");
    let first = part(&mut conn);
    assert_eq!((first.0, first.1, first.2.len(), first.3), (n, 0, msg::PART, false));
    assert!(answered("e3").contains("not a file in your worktree"), "refused while another goes");
    conn.send(&ToWorker::EvidenceGot { job: job.clone(), n, part: 0 });
    let last = part(&mut conn);
    assert_eq!((last.1, last.3, [first.2, last.2].concat() == shot), (1, true, true));
    conn.send(&ToWorker::EvidenceKept { job: job.clone(), n, why: None });
    assert!(answered("e1").contains(r#""isError":false"#));
    // The next, its turn come: the connection goes, and it is not sent again.
    assert_eq!(what(&mut conn).1.name, "b.txt");
    drop(conn);
    // Nor those behind it, to a main that has not said it takes any.
    let mut conn = w.accept();
    for id in ["e2".to_string()].iter().chain(&behind) {
        assert!(answered(id).contains("went away"), "{id}");
    }
    let nothing = |conn: &mut Conn| {
        let until = Instant::now() + Duration::from_secs(1);
        while let Some(msg) = conn.recv(until.saturating_duration_since(Instant::now())) {
            assert!(!matches!(msg, ToMain::Evidence { .. } | ToMain::EvidencePart { .. }), "{msg:?}");
        }
    };
    nothing(&mut conn);
    conn.send(&ToWorker::Stop { job });
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);

    // A job stopped with files waiting sends none of them.
    clear();
    conn.send(&ToWorker::TakesEvidence);
    conn.send(&start("ev-00003"));
    part(&mut conn);
    conn.send(&ToWorker::Stop { job: JobId("ev-00003".into()) });
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Evidence { .. })), "{seen:#?}");
    nothing(&mut conn);
}

/// The CLI's request `id`: its agent calls `name` of the worker's tools.
fn tool_call(id: &str, name: &str, arguments: &str) -> String {
    format!(
        r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"mcp_message","server_name":"ottospace_task","message":{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}}}}}"#
    )
}

/// A job in the shared folder itself: it needs no worktree of its own to ask its main.
fn start_in_app(job: &str) -> ToWorker {
    ToWorker::Start {
        job: JobId(job.into()),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 1,
        effort: None,
        told: None,
        work: None,
        own: None,
    }
}

/// The line that answered request `id`, as the fake CLI read it.
fn answered(fake: &Path, id: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let said = std::fs::read_to_string(fake.join("stdin")).unwrap_or_default();
        if let Some(line) = said.lines().find(|line| line.contains(&format!(r#""request_id":"{id}""#))) {
            return line.to_string();
        }
        assert!(Instant::now() < deadline, "{id} was never answered: {said}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A job's agent has `windows` and `window_read` once its machine's user allowed an app, and is told only of that
/// app's windows: one not allowed reads as none.
#[cfg(windows)]
#[test]
fn a_jobs_agent_reads_only_the_apps_allowed_here() {
    let mut w = World::new("apps");
    w.pair();
    w.grant(60_000);
    let allowed = w.command(&["apps", "allow", "Ow-Not-Open.exe"]).output().unwrap();
    assert!(allowed.status.success(), "{}", String::from_utf8_lossy(&allowed.stderr));
    let call = |id: &str, name: &str, arguments: &str| {
        format!(
            r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"mcp_message","server_name":"ottospace_apps","message":{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{arguments}}}}}}}}}"#
        )
    };
    let fx = w.dir.0.join("fixtures/turn1.jsonl");
    let init = std::fs::read_to_string(&fx).unwrap().lines().next().unwrap().to_string();
    let press = |app: &str| format!(r#"{{"window":65552,"app":"{app}","ref":1,"control":"Run debug"}}"#);
    let asks = |id: &str, app: &str| {
        let input = press(app);
        format!(
            r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"can_use_tool","tool_name":"mcp__ottospace_apps__window_press","input":{input}}}}}"#
        )
    };
    let calls = [
        call("a1", "windows", "{}"),
        call("a2", "window_read", r#"{"window":65552}"#),
        call("a4", "window_look", r#"{"window":65552}"#),
        call("a3", "window_press", &press("ow-not-open.exe")),
        asks("p1", "notepad.exe"),
        asks("p2", "ow-not-open.exe"),
    ];
    std::fs::write(&fx, format!("{init}\n{}\n", calls.join("\n"))).unwrap();
    w.run();
    let mut conn = w.accept();
    conn.send(&ToWorker::Start {
        job: JobId("apps-0001".into()),
        runner: "claude".into(),
        model: None,
        alias: "app".into(),
        mode: None,
        prompt: "hi".into(),
        policy_rev: 2,
        effort: None,
        told: None,
        work: None,
        own: None,
    });
    conn.until(|m| matches!(m, ToMain::Accepted { .. }), 20);
    let fake = w.dir.0.join("fake");
    let answered = |id: &str| answered(&fake, id);
    // A press never approved is not done, though its call came; one in an app not allowed is not even asked.
    let press = answered("a3");
    assert!(press.contains("it was not approved"), "{press}");
    let other = answered("p1");
    assert!(other.contains(r#""behavior":"deny""#), "{other}");
    // A locked screen (a runner with no desktop) refuses both: also nothing read.
    let windows = answered("a1");
    assert!(windows.contains("no window of an app you may read is open") || windows.contains("locked"), "{windows}");
    // Read once it answered: it is written as the fake starts.
    let argv = std::fs::read_to_string(fake.join("argv")).unwrap();
    assert!(
        argv.contains("mcp__ottospace_apps__windows,mcp__ottospace_apps__window_read,mcp__ottospace_apps__window_look"),
        "{argv}"
    );
    let read = answered("a2");
    assert!(read.contains(r#""isError":true"#), "{read}");
    let look = answered("a4");
    assert!(look.contains(r#""isError":true"#) && !look.contains("image/png"), "{look}");
    // One in the app allowed is the main's to answer, the app and the control in its words. Locked: denied here.
    if !windows.contains("locked") {
        let seen = conn.until(|m| matches!(m, ToMain::Pending { pending, .. } if !pending.is_empty()), 20);
        let Some(ToMain::Pending { pending, .. }) = seen.last() else { panic!("{seen:#?}") };
        assert_eq!(pending[0].label, "ow-not-open.exe");
        assert!(pending[0].detail.contains("Run debug"), "{pending:#?}");
    }
}

/// A job's agent saves a note on its machine, kept by its main (plan §14): the tool only with a main that takes
/// notes, a bad key refused there and never sent, the main's answer the call's.
#[test]
fn a_jobs_agent_saves_a_note_on_its_machine() {
    let mut w = World::new("notes");
    w.pair();
    w.grant(60_000);
    let fx = w.dir.0.join("fixtures/turn1.jsonl");
    let init = std::fs::read_to_string(&fx).unwrap().lines().next().unwrap().to_string();
    // One letter and 5 MB of spaces: past the link's limit, though short once trimmed.
    let huge = format!(r#"{{"scope":"machine","key":"k","note":"x{}"}}"#, " ".repeat(5 << 20));
    let calls = [
        tool_call("n1", "agent_memory", r#"{"scope":"machine","key":"no spaces","note":"made up"}"#),
        tool_call("n3", "agent_memory", &huge),
        tool_call("n2", "agent_memory", r#"{"scope":"machine","key":"screen","note":"No screen: xvfb-run"}"#),
    ];
    std::fs::write(&fx, format!("{init}\n{}\n", calls.join("\n"))).unwrap();
    w.run();
    let mut conn = w.accept();
    let fake = w.dir.0.join("fake");
    let answered = |id: &str| answered(&fake, id);

    // An older main answers queries, but keeps no notes: no such tool.
    conn.send(&ToWorker::TakesQueries);
    conn.send(&start_in_app("no-00001"));
    assert!(answered("n2").contains("refused: only machines, task_new"));
    conn.send(&ToWorker::Stop { job: JobId("no-00001".into()) });
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Query { .. })), "{seen:#?}");

    std::fs::remove_file(fake.join("stdin")).unwrap();
    conn.send(&ToWorker::TakesNotes);
    let job = JobId("no-00002".into());
    conn.send(&start_in_app("no-00002"));
    let Some(ToMain::Query { n, query, .. }) = conn.until(|m| matches!(m, ToMain::Query { .. }), 20).pop() else {
        panic!("nothing asked")
    };
    let want = msg::Query::Note { key: "screen".into(), note: Some("No screen: xvfb-run".into()) };
    assert_eq!(query, want, "neither the bad key nor the huge note went");
    assert!(answered("n3").contains("longer than"));
    assert!(answered("n1").contains("a note needs a key"));
    conn.send(&ToWorker::Queried { job: job.clone(), n, said: "made-up saved".into(), failed: false });
    let said = answered("n2");
    assert!(said.contains("made-up saved") && said.contains(r#""isError":false"#), "{said}");
    conn.send(&ToWorker::Stop { job });
    conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
}

/// A job's agent asks its main for the machines and files a task (plan §14): each call answered once, by the main it
/// was asked of; none to a main that never said it answers, and a lost connection fails those waiting.
#[test]
fn a_jobs_agent_lists_machines_and_files_a_task_on_its_main() {
    let mut w = World::new("queries");
    w.pair();
    w.grant(60_000);
    let fx = w.dir.0.join("fixtures/turn1.jsonl");
    let init = std::fs::read_to_string(&fx).unwrap().lines().next().unwrap().to_string();
    let filed = r#"{"line":"shoot it >app","body":"made up","machine":"atlas"}"#;
    let calls = [
        tool_call("q1", "machines", "{}"),
        tool_call("q2", "task_new", filed),
        tool_call("q3", "task_new", filed),
        tool_call("q4", "task_evidence", r#"{"path":"a.png","kind":"screenshot","summary":"s"}"#),
    ];
    std::fs::write(&fx, format!("{init}\n{}\n", calls.join("\n"))).unwrap();
    w.run();
    let mut conn = w.accept();
    let fake = w.dir.0.join("fake");
    let answered = |id: &str| answered(&fake, id);

    // A main that never said it answers: no tool, and nothing is asked of it.
    conn.send(&start_in_app("qu-00001"));
    assert!(answered("q1").contains(r#""subtype":"error""#));
    conn.send(&ToWorker::Stop { job: JobId("qu-00001".into()) });
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Query { .. })), "{seen:#?}");

    std::fs::remove_file(fake.join("stdin")).unwrap();
    conn.send(&ToWorker::TakesQueries);
    let job = JobId("qu-00002".into());
    conn.send(&start_in_app("qu-00002"));
    let asked = |conn: &mut Conn| match conn.until(|m| matches!(m, ToMain::Query { .. }), 20).pop() {
        Some(ToMain::Query { n, query, .. }) => (n, query),
        other => panic!("{other:?}"),
    };
    let (machines, task, last) = (asked(&mut conn), asked(&mut conn), asked(&mut conn));
    assert_eq!(machines.1, msg::Query::Machines);
    let want = msg::Query::TaskNew {
        line: "shoot it >app".into(),
        body: Some("made up".into()),
        machine: Some("atlas".into()),
    };
    assert_eq!((&task.1, &last.1), (&want, &want));
    let argv = std::fs::read_to_string(fake.join("argv")).unwrap();
    assert!(argv.contains("mcp__ottospace_task__machines,mcp__ottospace_task__task_new"), "{argv}");
    assert!(answered("q4").contains("refused: only machines, task_new"), "this main takes no evidence");
    // Out of order, each its own call's.
    let queried =
        |n: u64, said: &str, failed: bool| ToWorker::Queried { job: job.clone(), n, said: said.into(), failed };
    conn.send(&queried(task.0, "atlas is offline", true));
    conn.send(&queried(machines.0, "made-up machines", false));
    let (one, two) = (answered("q1"), answered("q2"));
    assert!(one.contains("made-up machines") && one.contains(r#""isError":false"#), "{one}");
    assert!(two.contains("atlas is offline") && two.contains(r#""isError":true"#), "{two}");
    // The last still waits as the connection goes: it fails, and is not asked again.
    drop(conn);
    let mut conn = w.accept();
    let lost = answered("q3");
    assert!(lost.contains("went away") && lost.contains("may be filed"), "{lost}");
    conn.send(&ToWorker::Stop { job });
    let seen = conn.until(|m| matches!(m, ToMain::Exited { .. }), 20);
    assert!(!seen.iter().any(|m| matches!(m, ToMain::Query { .. })), "{seen:#?}");
}
