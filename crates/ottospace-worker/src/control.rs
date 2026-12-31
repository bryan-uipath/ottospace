//! The local control socket, `<worker home>/control.sock` (the folder is 0700; on Windows a named
//! pipe, `pipe.rs`): `status`, `stop`, `forget` and `policy` reach a running worker through it, one
//! JSON line each way. With no worker running, `forget` and `policy` change the files themselves,
//! and `forget` ends what the journal says still runs.

use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream as Stream};
use std::sync::mpsc::{self, Sender};

use ottospace_worker_core::Origin;
pub(crate) use ottospace_worker_core::control::{Reply, Req};
use ottospace_worker_core::policy::{Host, Policy};

#[cfg(unix)]
use crate::client::SOCKET;
use crate::client::{self, Asked};
use crate::home::{self, Home};
use crate::{journal, paths};

#[cfg(windows)]
type Stream = std::fs::File;

/// Serves the socket: each request goes to the loop, its reply back.
pub(crate) fn serve(home: &Home, tx: Sender<crate::run::In>) -> Result<(), String> {
    #[cfg(unix)]
    let listener = {
        let path = home.path(SOCKET);
        let _ = std::fs::remove_file(&path);
        UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?
    };
    #[cfg(windows)]
    let listener = crate::pipe::Listener::new(home)?;
    std::thread::spawn(move || {
        #[cfg(unix)]
        let incoming = listener.incoming().flatten();
        #[cfg(windows)]
        let incoming = listener;
        for stream in incoming {
            let tx = tx.clone();
            std::thread::spawn(move || answer(stream, &tx));
        }
    });
    Ok(())
}

fn answer(stream: Stream, tx: &Sender<crate::run::In>) {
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
    // A pipe's end closed before its client read would lose the reply: wait until it has.
    #[cfg(windows)]
    let _ = writer.sync_all();
}

/// The running worker's reply; `None` if none runs.
fn ask(home: &Home, req: &Req) -> Option<Reply> {
    match client::ask(&home.path(""), req) {
        Asked::Reply(reply) => Some(reply),
        Asked::NotRunning => None,
        Asked::NoAnswer => Some(Reply::err("the worker did not answer in time; it may still be doing it")),
    }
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
        println!("main {} [fp:{}] ({}): pin {:?}", m.name, home::fingerprint(&m.pin.peer), m.listed(), m.pin.state);
    }
    Ok(())
}

pub(crate) fn stop(home: &Home, job: Option<&str>) -> Result<(), String> {
    if let Some(reply) = ask(home, &Req::Stop { job: job.map(str::to_string), main: None }) {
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
    let pairing = mains.iter().find(|m| m.pin.peer == key).map(|m| m.pin.pairing).unwrap_or_default();
    let (mut journal, jobs) = journal::Journal::open(home).map_err(|e| e.to_string())?;
    let mut survivors = Vec::new();
    for j in jobs.running().filter(|j| j.main == key) {
        survivors.extend(crate::run::sweep(home, &j.token, || ()));
    }
    let (_, record) = jobs.forget(key, home::now());
    journal.append(&record).map_err(|e| e.to_string())?;
    home.update_main(&key, &pairing, None)?;
    print(Reply::ended(&survivors))
}

/// `address add|remove <main> <host:port>`: where a main is dialed. A running worker takes it up within a second.
pub(crate) fn address(home: &Home, main: &str, addr: &str, add: bool) -> Result<(), String> {
    home.edit_mains(|mains| {
        let key = home::find_main(mains.iter(), main)?;
        let main = mains.iter_mut().find(|m| m.pin.peer == key).ok_or("this main is not paired here")?;
        if add { main.add_addr(addr) } else { main.drop_addr(addr) }
    })?;
    println!("{addr}: {}", if add { "added" } else { "removed" });
    Ok(())
}

/// Shows the policy, or replaces it from a JSON file: this machine's user's change (`Local`),
/// each folder made canonical first, the revision bumped.
pub(crate) fn policy(home: &Home, file: Option<&str>) -> Result<(), String> {
    let Some(file) = file else {
        let reply = ask(home, &Req::Policy { policy: None, base: None });
        return match reply {
            Some(reply) => print(reply),
            None => print(Reply::ok(serde_json::to_string_pretty(&home.policy()?).unwrap_or_default())),
        };
    };
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let new: Policy = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
    print(Reply::ok(replace(home, new, None)?))
}

/// The policy in force: a running worker's, else the file's.
pub(crate) fn current(home: &Home) -> Result<Policy, String> {
    match ask(home, &Req::Policy { policy: None, base: None }) {
        Some(reply) if reply.ok => serde_json::from_str(&reply.text).map_err(|e| e.to_string()),
        Some(reply) => Err(reply.text),
        None => home.policy(),
    }
}

/// What a running worker's window is shown; none runs: `None`.
pub(crate) fn state(home: &Home) -> Option<ottospace_worker_core::control::State> {
    ask(home, &Req::State)?.state.map(|state| *state)
}

/// `new` as it may be put in force after `was`, whoever sent it: each folder canonical, never in the worker's
/// home nor holding it, and full access this user's own home, whatever path was sent. One granted already
/// stays as it is, though gone since: it must not keep another grant from being taken back.
pub(crate) fn checked(home: &Home, mut new: Policy, was: &Policy) -> Result<Policy, String> {
    for f in new.folders.iter_mut().filter(|f| !was.folders.contains(f)) {
        f.path = paths::folder(&f.path)
            .filter(|p| std::path::Path::new(p).is_dir() && home.may_grant(p))
            .ok_or_else(|| format!("{}: not a folder a job may have (or the worker's home is in it)", f.path))?;
    }
    match new.gives_all() {
        true => new.give_home(crate::join::whole()?),
        false => (new.full, new.home) = (None, None),
    }
    Ok(new)
}

/// `new` in force: by the running worker, else in the file. `base`: the
/// revision it was made from, refused if that changed meanwhile.
pub(crate) fn replace(home: &Home, new: Policy, base: Option<u64>) -> Result<String, String> {
    if let Some(reply) = ask(home, &Req::Policy { policy: Some(Box::new(new.clone())), base }) {
        return if reply.ok { Ok(reply.text) } else { Err(reply.text) };
    }
    let _held = home.lock()?;
    let mut policy = home.policy()?;
    if base.is_some_and(|b| b != policy.rev) {
        return Err("the policy changed meanwhile: not saved; try again".into());
    }
    let new = checked(home, new, &policy)?;
    let host = Host { sandbox: false, locked: false, local_ui: false };
    let rev = policy.change(new, Origin::Local, host, &home.data()).map_err(|why| why.text().to_string())?;
    home.save_policy(&policy)?;
    Ok(format!("policy revision {rev}"))
}
