//! The fakes of `tests/fakes` as one native program, for Windows, which runs no `#!/bin/sh`:
//! `$FAKE_ROLE` picks one. `claude` and `codex` do what their scripts do for `tests/driver.rs`
//! (no sessions, side questions, passes or `ctl`); `huge-request` as its script; `sleep` sleeps;
//! `spawn` starts a `sleep` of itself, writes its pid to `$FAKE_DIR/pid`, then reads stdin to its
//! end (`$FAKE_THEN=cat`) or exits 5 once `$FAKE_DIR/go` is there.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn dir() -> PathBuf {
    PathBuf::from(var("FAKE_DIR"))
}

/// Appends `text` to `$FAKE_DIR/<name>`.
fn append(name: &str, text: &str) {
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir().join(name)).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// Writes a fixture's lines to stdout, but `_fixture` notes; `{"_sleep":1.5}` pauses instead.
fn replay(name: &str) {
    let Ok(text) = std::fs::read_to_string(PathBuf::from(var("FAKE_FIXTURES")).join(name)) else { return };
    let mut out = std::io::stdout().lock();
    for line in text.lines() {
        if line.contains(r#""_fixture""#) {
            continue;
        }
        if line.contains(r#""_sleep""#) {
            let seconds: String = line.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
            out.flush().unwrap();
            std::thread::sleep(Duration::from_secs_f64(seconds.parse().unwrap_or(0.0)));
            continue;
        }
        writeln!(out, "{line}").unwrap();
    }
    out.flush().unwrap();
}

fn exists(name: &str) -> bool {
    PathBuf::from(var("FAKE_FIXTURES")).join(name).exists()
}

/// Each line of stdin, recorded to `$FAKE_DIR/stdin` and handed to `each`.
fn lines(mut each: impl FnMut(&str)) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        append("stdin", &format!("{line}\n"));
        each(&line);
    }
}

fn record_argv() {
    let args: String = std::env::args().skip(1).map(|arg| format!("{arg}\n")).collect();
    std::fs::write(dir().join("argv"), args).unwrap();
}

fn claude() -> i32 {
    record_argv();
    std::fs::write(dir().join("pid"), format!("{}\n", std::process::id())).unwrap();
    append("starts", "start\n");
    if exists("start.jsonl") {
        replay("start.jsonl");
    }
    let mut turn = 0;
    lines(|line| {
        if line.contains(r#""type":"user""#) {
            turn += 1;
            replay(&format!("turn{turn}.jsonl"));
        } else if line.contains(r#""behavior":"allow""#) {
            let allowed = format!("turn{turn}-allowed.jsonl");
            replay(if exists(&allowed) { &allowed } else { "turn1-allowed.jsonl" });
        } else if line.contains(r#""behavior":"deny""#) {
            replay(&format!("turn{turn}-denied.jsonl"));
        } else if line.contains(r#""subtype":"interrupt""#) {
            replay("turn2-interrupted.jsonl");
        } else if line.contains(r#""subtype":"get_usage""#) && exists("usage.jsonl") {
            // Its answer names the request: `{ID}`.
            let id = line.split(r#""request_id":""#).nth(1).and_then(|rest| rest.split('"').next()).unwrap_or("");
            let fixture = std::path::Path::new(&var("FAKE_FIXTURES")).join("usage.jsonl");
            print!("{}", std::fs::read_to_string(fixture).unwrap().replace("{ID}", id));
            std::io::stdout().flush().unwrap();
        }
    });
    eprintln!("fake claude: stdin closed");
    3
}

fn codex() -> i32 {
    record_argv();
    let mut turn = 0;
    lines(|line| {
        if line.contains(r#""method":"initialize""#) {
            println!(r#"{{"id":0,"result":{{"userAgent":"fake"}}}}"#);
        } else if line.contains(r#""method":"thread/start""#) {
            replay("thread.jsonl");
        } else if line.contains(r#""method":"turn/start""#) {
            turn += 1;
            replay(&format!("turn{turn}.jsonl"));
        } else if line.contains(r#""decision":"accept""#) {
            replay("turn1-accepted.jsonl");
        } else if line.contains(r#""method":"turn/interrupt""#) {
            replay("turn2-interrupted.jsonl");
        }
    });
    eprintln!("fake codex: stdin closed");
    4
}

/// A permission asked in a line too long to read (past 32 MB), then stdin echoed.
fn huge_request() -> i32 {
    let mut out = std::io::stdout().lock();
    let head = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","input":{"content":""#;
    let written = out
        .write_all(head.as_bytes())
        .and_then(|()| out.write_all(&vec![b'a'; 34_000_000]))
        .and_then(|()| out.write_all(b"\"}}}\n"))
        .and_then(|()| out.flush());
    drop(out);
    if written.is_ok() {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::stdout().lock());
    }
    0
}

/// A child left behind: a `sleep` of this program, its pid written once it runs.
fn spawn() -> i32 {
    let me = std::env::current_exe().unwrap();
    #[allow(clippy::zombie_processes, reason = "left behind on purpose: the test sees it end with its parent")]
    let child = Command::new(me).env("FAKE_ROLE", "sleep").stdin(Stdio::null()).spawn().unwrap();
    let pid = dir().join("pid");
    std::fs::write(pid.with_extension("new"), format!("{}\n", child.id())).unwrap();
    std::fs::rename(pid.with_extension("new"), pid).unwrap();
    if var("FAKE_THEN") == "cat" {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
    }
    // Else it exits once `$FAKE_DIR/go` is there: the test holds the child by then.
    while var("FAKE_THEN") != "cat" && !dir().join("go").exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
    5
}

pub(crate) fn main() {
    let code = match var("FAKE_ROLE").as_str() {
        "claude" => claude(),
        "codex" => codex(),
        "huge-request" => huge_request(),
        "spawn" => spawn(),
        "sleep" => {
            std::thread::sleep(Duration::from_secs(1000));
            0
        }
        role => {
            eprintln!("fake: no role {role:?}");
            2
        }
    };
    std::process::exit(code);
}
