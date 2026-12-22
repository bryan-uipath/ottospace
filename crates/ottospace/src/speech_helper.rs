//! Apple's recogniser in a child process (`ottospace speech-helper`), one per start of a transcript
//! (one more for its mic) or a dictation.
//! A process up for hours can read Apple's model as not installed while a new one reads it
//! installed (seen after macOS re-targets its model catalog): a new child each start always
//! reads it fresh, so no restart is needed. `status` and `install` answer once and exit; `listen`
//! takes Float32 LE samples on stdin and writes one JSON line per event on stdout.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use ottospace_mac::speech::{self, Heard, Status};
use serde_json::{Value, json};

/// The child's side: `ottospace speech-helper status | install | listen <rate>`. Never returns.
pub(crate) fn main(args: &[String]) -> ! {
    let code = match args.first().map(String::as_str) {
        Some("status") => {
            say(&json!({ "status": format!("{:?}", speech::status(None)) }));
            0
        }
        Some("install") => {
            let (send, receive) = mpsc::channel();
            speech::install(None, move |done| drop(send.send(done)));
            match receive.recv() {
                Ok(Ok(())) => say(&json!({ "installed": true })),
                Ok(Err(why)) => say(&json!({ "error": why })),
                Err(_) => say(&json!({ "error": "the download did not answer" })),
            }
            0
        }
        Some("listen") => listen(args.get(1).and_then(|rate| rate.parse().ok())),
        _ => {
            eprintln!("usage: ottospace speech-helper status | install | listen <rate>");
            2
        }
    };
    std::process::exit(code)
}

/// One line of JSON on stdout, flushed: the parent reads it at once.
fn say(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

/// Hears stdin's samples until it closes, then waits for the last lines.
fn listen(rate: Option<f64>) -> i32 {
    let Some(rate) = rate else {
        say(&json!({ "error": "no sample rate" }));
        return 2;
    };
    // Callbacks can come before `new` returns: they wait in `heard`, so `ready` is always first.
    let (send, heard) = mpsc::channel::<Heard>();
    let recogniser = match speech::Recogniser::new(None, rate, move |said| drop(send.send(said))) {
        Ok(recogniser) => recogniser,
        Err(why) => {
            say(&json!({ "not_started": why.code(), "why": why.to_string() }));
            return 1;
        }
    };
    say(&json!({ "ready": true }));
    let writer = std::thread::spawn(move || {
        for said in heard {
            match said {
                Heard::Line { text, start_ms, end_ms, is_final } => say(&json!({
                    "line": { "text": text, "start_ms": start_ms, "end_ms": end_ms, "final": is_final }
                })),
                Heard::Failed(why) => say(&json!({ "failed": why })),
                Heard::Finished => break,
            }
        }
    });
    let mut stdin = std::io::stdin().lock();
    let mut bytes = vec![0u8; 16_384];
    let mut samples = Vec::with_capacity(4_096);
    let mut carry = Vec::new();
    loop {
        let n = match stdin.read(&mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        // A read may end mid-sample: its bytes wait for the next.
        carry.extend_from_slice(&bytes[..n]);
        let whole = carry.len() / 4 * 4;
        samples.clear();
        samples.extend(carry[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        carry.drain(..whole);
        recogniser.feed(&samples);
    }
    drop(recogniser);
    let _ = writer.join();
    say(&json!({ "finished": true }));
    0
}

/// Runs `ottospace speech-helper <args>` and reads its one line. Waits: off the main thread.
fn once(args: &[&str]) -> Result<Value, String> {
    let program = std::env::current_exe().map_err(|why| format!("no path to this app: {why}"))?;
    let out = Command::new(program)
        .arg("speech-helper")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|why| format!("the speech helper did not start: {why}"))?;
    let line = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(line.trim()).map_err(|_| "the speech helper said nothing".to_string())
}

/// Apple's model's status, read by a new process.
pub(crate) fn status() -> Result<Status, String> {
    let reply = once(&["status"])?;
    match reply["status"].as_str() {
        Some("Installed") => Ok(Status::Installed),
        Some("NotInstalled") => Ok(Status::NotInstalled),
        Some("Downloading") => Ok(Status::Downloading),
        Some("Unsupported") => Ok(Status::Unsupported),
        Some("Unavailable") => Ok(Status::Unavailable),
        Some("Absent") => Ok(Status::Absent),
        _ => Err("the speech helper's status is unknown".into()),
    }
}

/// Asks the system for Apple's model from a new process, and waits for it.
pub(crate) fn install() -> Result<(), String> {
    let reply = once(&["install"])?;
    match reply["error"].as_str() {
        Some(why) => Err(why.into()),
        None => Ok(()),
    }
}

/// The parent's side of `listen`: fed as `speech::Recogniser` is, answering with the same `Heard`.
/// Dropped: its stdin closes, the child makes its last lines final, then `Finished`.
pub(crate) struct Recogniser {
    /// To the thread writing the child's stdin: the capture callback never waits on the pipe.
    samples: mpsc::SyncSender<Vec<u8>>,
}

/// Over 10 s of a 48 kHz mic's 1024-sample buffers: past it the child is stuck, and samples are dropped.
const QUEUED: usize = 512;

impl Recogniser {
    /// A child hearing `rate` Hz mono samples, or why not: `log` gets the code of a failed start
    /// (`speech::NotStarted::code`). Waits for the child's first line: off the main thread.
    pub(crate) fn new(
        rate: f64,
        on: impl Fn(Heard) + Send + Sync + 'static,
        log: impl FnOnce(String),
    ) -> Result<Self, String> {
        let program = std::env::current_exe().map_err(|why| format!("no path to this app: {why}"))?;
        let mut child = Command::new(program)
            .args(["speech-helper", "listen", &rate.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|why| format!("the speech helper did not start: {why}"))?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            reap(child);
            return Err("the speech helper has no pipes".into());
        };
        let mut lines = BufReader::new(stdout).lines();
        let first = lines.next().and_then(Result::ok).and_then(|line| serde_json::from_str::<Value>(&line).ok());
        let first = first.unwrap_or_default();
        if first["ready"] != true {
            // Its stdin closed first: a child waiting on it ends.
            drop(stdin);
            let _ = child.kill();
            reap(child);
            if let Some(code) = first["not_started"].as_str() {
                log(code.into());
                let why = first["why"].as_str().unwrap_or(code);
                return Err(format!("the recogniser did not start: {why}"));
            }
            return Err(first["error"].as_str().unwrap_or("the speech helper stopped").to_string());
        }
        std::thread::Builder::new()
            .name("speech-helper".into())
            .spawn(move || read(lines, child, on))
            .map_err(|why| format!("no thread for the speech helper: {why}"))?;
        let (samples, queued) = mpsc::sync_channel::<Vec<u8>>(QUEUED);
        // Ends when `Recogniser` drops (its stdin closes with it) or the child is gone.
        std::thread::Builder::new()
            .name("speech-helper-in".into())
            .spawn(move || {
                for bytes in queued {
                    if stdin.write_all(&bytes).is_err() {
                        return;
                    }
                }
            })
            .map_err(|why| format!("no thread for the speech helper: {why}"))?;
        Ok(Recogniser { samples })
    }

    pub(crate) fn feed(&self, samples: &[f32]) {
        let bytes = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        // Full (a stuck child) or gone (the reader says so, `Failed`): dropped.
        let _ = self.samples.try_send(bytes);
    }
}

/// The child's lines as `Heard`, until it finishes or dies; then it is waited for.
fn read(lines: impl Iterator<Item = std::io::Result<String>>, child: Child, on: impl Fn(Heard)) {
    let mut finished = false;
    for line in lines.map_while(Result::ok) {
        let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(said) = value.get("line") {
            on(Heard::Line {
                text: said["text"].as_str().unwrap_or_default().into(),
                start_ms: said["start_ms"].as_u64().unwrap_or(0),
                end_ms: said["end_ms"].as_u64().unwrap_or(0),
                is_final: said["final"] == true,
            });
        } else if let Some(why) = value["failed"].as_str() {
            on(Heard::Failed(why.into()));
        } else if value["finished"] == true {
            finished = true;
            break;
        }
    }
    if !finished {
        on(Heard::Failed("the speech helper stopped".into()));
    }
    on(Heard::Finished);
    reap(child);
}

/// Waits for a child that is ending (its stdin closed), so none is left a zombie.
fn reap(mut child: Child) {
    let _ = child.wait();
}
