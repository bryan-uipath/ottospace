//! The local control socket, `<worker home>/control.sock` (the folder is 0700): `status`, `stop`,
//! `forget` and `policy` reach a running worker through it, one JSON line each way. With no worker
//! running, `forget` and `policy` change the files themselves, and `forget` ends what the journal
//! says still runs.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Sender};

use ottospace_worker_core::Origin;
use ottospace_worker_core::policy::{Host, Policy};
use serde::{Deserialize, Serialize};

use crate::home::{self, Home};
use crate::{journal, paths};

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum Req {
    Status,
    /// One job, or every one.
    Stop {
        job: Option<String>,
    },
    Forget {
        main: String,
    },
    /// Show it, or replace it.
    Policy {
        policy: Option<Box<Policy>>,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Reply {
    ok: bool,
    text: String,
}

impl Reply {
    pub(crate) fn ok(text: impl Into<String>) -> Self {
        Self { ok: true, text: text.into() }
    }

    pub(crate) fn err(text: impl Into<String>) -> Self {
        Self { ok: false, text: text.into() }
    }

    /// What a stop says: never "ended" while a process the worker found is alive.
    pub(crate) fn ended(survivors: &[i32]) -> Self {
        if survivors.is_empty() {
            Self::ok(
                "ended: no process the worker can find is left (one started through launchd, or one that left the tree and closed its inherited files, cannot be found)",
            )
        } else {
            Self::err(format!("NOT stopped: {} processes survive: {survivors:?}", survivors.len()))
        }
    }
}

const SOCKET: &str = "control.sock";

/// Serves the socket: each request goes to the loop, its reply back.
pub(crate) fn serve(home: &Home, tx: Sender<crate::run::In>) -> Result<(), String> {
    let path = home.path(SOCKET);
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || answer(stream, &tx));
        }
    });
    Ok(())
}

fn answer(stream: UnixStream, tx: &Sender<crate::run::In>) {
    let mut line = String::new();
    let Ok(mut writer) = stream.try_clone() else { return };
    if BufReader::new(stream).read_line(&mut line).is_err() {
        return;
    }
    let reply = match serde_json::from_str::<Req>(&line) {
        Ok(req) => {
            let (back, reply) = mpsc::channel();
            let _ = tx.send(crate::run::In::Control(req, back));
            reply.recv().unwrap_or_else(|_| Reply::err("the worker is stopping"))
        }
        Err(e) => Reply::err(format!("not a request: {e}")),
    };
    let _ = writeln!(writer, "{}", serde_json::to_string(&reply).unwrap_or_default());
}

/// The running worker's reply; `None` if none runs.
fn ask(home: &Home, req: &Req) -> Option<Reply> {
    let mut stream = UnixStream::connect(home.path(SOCKET)).ok()?;
    writeln!(stream, "{}", serde_json::to_string(req).ok()?).ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn print(reply: Reply) -> Result<(), String> {
    if reply.ok {
        println!("{}", reply.text);
        Ok(())
    } else {
        Err(reply.text)
    }
}

pub(crate) fn status(home: &Home) -> Result<(), String> {
    if let Some(reply) = ask(home, &Req::Status) {
        return print(reply);
    }
    println!("not running");
    for m in home.mains()? {
        println!("main {} [fp:{}] ({}): pin {:?}", m.name, home::fingerprint(&m.pin.peer), m.addr, m.pin.state);
    }
    Ok(())
}

pub(crate) fn stop(home: &Home, job: Option<&str>) -> Result<(), String> {
    if let Some(reply) = ask(home, &Req::Stop { job: job.map(str::to_string) }) {
        return print(reply);
    }
    // Not running: end what the journal says runs (a worker that died), each exit journalled.
    let _held = home.lock()?;
    let (mut journal, jobs) = journal::Journal::open(home).map_err(|e| e.to_string())?;
    let running: Vec<_> = jobs.running().filter(|j| job.is_none_or(|want| j.id.0 == want)).collect();
    if running.is_empty() {
        return Err("the worker is not running, and the journal has no such job running".into());
    }
    let mut survivors = Vec::new();
    for j in running {
        survivors.extend(crate::run::sweep(home, &j.token, || ()));
        if let Some(record) = jobs.exited(j.main, j.id.clone(), None, None, home::now()) {
            journal.append(&record).map_err(|e| e.to_string())?;
        }
    }
    print(Reply::ended(&survivors))
}

pub(crate) fn forget(home: &Home, main: &str) -> Result<(), String> {
    if let Some(reply) = ask(home, &Req::Forget { main: main.into() }) {
        return print(reply);
    }
    // Not running: end what the journal says runs, then forget, then drop the pin.
    let _held = home.lock()?;
    let mains = home.mains()?;
    let key = home::find_main(&mains, main)?;
    let (mut journal, jobs) = journal::Journal::open(home).map_err(|e| e.to_string())?;
    let mut survivors = Vec::new();
    for j in jobs.running().filter(|j| j.main == key) {
        survivors.extend(crate::run::sweep(home, &j.token, || ()));
    }
    let (_, record) = jobs.forget(key, home::now());
    journal.append(&record).map_err(|e| e.to_string())?;
    home.update_main(&key, None)?;
    print(Reply::ended(&survivors))
}

/// Shows the policy, or replaces it from a JSON file: this machine's user's change (`Local`),
/// each folder made canonical first, the revision bumped.
pub(crate) fn policy(home: &Home, file: Option<&str>) -> Result<(), String> {
    let Some(file) = file else {
        let reply = ask(home, &Req::Policy { policy: None });
        return match reply {
            Some(reply) => print(reply),
            None => print(Reply::ok(serde_json::to_string_pretty(&home.policy()?).unwrap_or_default())),
        };
    };
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let mut new: Policy = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
    for f in &mut new.folders {
        // A relative path is no folder: never one read from `/` (`tmp` is not `/tmp`).
        let absolute = Some(f.path.as_str()).filter(|p| std::path::Path::new(p).is_absolute());
        f.path = absolute
            .and_then(|p| paths::canonical("/", p))
            .filter(|p| std::path::Path::new(p).is_dir() && home.may_grant(p))
            .ok_or_else(|| format!("{}: not a folder a job may have (or the worker's home is in it)", f.path))?;
    }
    if let Some(reply) = ask(home, &Req::Policy { policy: Some(Box::new(new.clone())) }) {
        return print(reply);
    }
    let _held = home.lock()?;
    let mut policy = home.policy()?;
    let host = Host { sandbox: false, locked: false, local_ui: false };
    let rev = policy.change(new, Origin::Local, host, &home.data()).map_err(|why| why.text().to_string())?;
    home.save_policy(&policy)?;
    print(Reply::ok(format!("policy revision {rev}")))
}
