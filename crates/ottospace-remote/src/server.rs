//! The listener: one thread accepting on each address, one a connection, and a ticker that has
//! the shell observe its digest while anyone waits for a change. Every read and write is a
//! `Call` the shell answers on its own thread; nothing here touches the model.

use std::io::{self, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::feed::Feed;
use crate::http;
use crate::route::{Route, route};
use crate::wav;
use crate::ws::{self, Message};

mod say;
pub use say::{ROUTE_TIMEOUT, SayContext};

/// What a device asks the shell for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Machine,
    Tasks,
    Cards,
    /// Each listed repository's pull requests, as the model holds them.
    Prs,
    Agents,
    /// The Routines section's rows.
    Routines,
    Conversation(u32),
    /// One `tools` row's calls.
    ToolCalls {
        task: u32,
        group: u64,
    },
    Workspace(u32),
    /// A task's code city, as boxes.
    City(u32),
    Terminal(u32),
    Status,
    /// A task's changed files; one of them's diff, by its path from the checkout's top.
    TaskChanges(u32),
    TaskChangesFile {
        task: u32,
        path: String,
    },
    /// A question card's answers: each question's options, by index. `run`: which run of its
    /// agent asked it (a ticket is counted again in each).
    Answer {
        task: u32,
        ticket: u64,
        run: u64,
        answers: Vec<Vec<usize>>,
    },
    /// Text typed into a terminal, as keys.
    Input {
        pane: u32,
        text: String,
    },
    /// A message to a task's agent, as its composer sends one. `{"sent": true}`.
    Message {
        task: u32,
        text: String,
    },
    /// A task's running turn stopped. `{"stopped": true}`.
    Stop(u32),
    /// A task's queued messages sent now. `{"sent": true}`.
    QueueSend(u32),
    /// A task snoozed for `minutes` (1 to 10,080). `{"snoozed": true, "until": <ms>}`.
    Snooze {
        task: u32,
        minutes: u32,
    },
    /// A new task from `text` (and the repository named `repo`), as the new-task box files one.
    /// `{"task": <id>}`.
    NewTask {
        text: String,
        repo: Option<String>,
    },
    /// What a device said (`POST say`), to route: `{"decision": {...}}` (a new task's with its
    /// `line`), or `403` with it. Answered once the router has (`say::ROUTE_TIMEOUT`).
    Say {
        text: String,
        context: SayContext,
        propose: bool,
    },
    /// A task's summarized name, needs line and brief.
    Brief(u32),
    /// The digest now (`Feed::observe`).
    Observe,
}

/// The shell's answer: a status and its JSON, or the digest.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Json(u16, Value),
    Digest(Vec<(String, u64)>),
}

pub struct Call {
    pub ask: Ask,
    pub reply: Sender<Reply>,
    asked: Instant,
}

impl Call {
    /// Asked so long ago that the device has been told 503: an answer or input is not carried
    /// out late (a device that retries would type twice).
    pub fn expired(&self) -> bool {
        self.asked.elapsed() >= EXPIRES
    }

    /// How long ago it was asked.
    pub fn age(&self) -> Duration {
        self.asked.elapsed()
    }
}

/// Turns a spoken clip's samples (16 kHz mono) into its words, or says why it cannot. Called on
/// the connection's thread: it may take seconds. The flag is set when the listener stops: give up.
pub type Transcribe = Arc<dyn Fn(&[i16], &AtomicBool) -> Result<String, String> + Send + Sync>;

pub struct Config {
    /// Where to listen: loopback and the interfaces the user named.
    pub addrs: Vec<SocketAddr>,
    pub token: String,
    /// Made anew each time the listener starts: a device that saw another starts over.
    pub epoch: String,
    pub transcribe: Transcribe,
}

/// The most connections at once, a WebSocket's included.
pub const MAX_CONNECTIONS: usize = 32;
/// How often a waiting device's changes are looked for: the most a terminal's screen is pushed, 10 a second.
pub const TICK: Duration = Duration::from_millis(100);
/// How long a request's head may take to arrive.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the shell may take to answer before the device is told 503.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);
/// A call this old is dropped unanswered (`Call::expired`): before the device gives up on it.
const EXPIRES: Duration = Duration::from_secs(4);
/// How long a reply (or one socket message) may take to write, all of it: a device that reads
/// slowly holds no slot past it.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// A WebSocket is pinged this often; one that sends nothing (no pong) for two is closed.
const PING_EVERY: Duration = Duration::from_secs(20);

struct Shared {
    token: String,
    epoch: String,
    transcribe: Transcribe,
    calls: Sender<Call>,
    wake: Box<dyn Fn(bool) + Send + Sync>,
    feed: Mutex<Feed>,
    changed: Condvar,
    /// Requests and sockets waiting for a change: the ticker runs while there are any.
    waiters: AtomicUsize,
    connections: AtomicUsize,
    /// The connections open, each by a number and the address that took it: shut when the
    /// listener stops, or that address goes.
    open: Mutex<Vec<(u64, SocketAddr, TcpStream)>>,
    opened: AtomicU64,
    /// A clip is being heard: one at a time, the rest refused at once.
    hearing: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    fn ask(&self, ask: Ask) -> Option<Reply> {
        self.ask_for(ask, ANSWER_TIMEOUT)
    }

    /// As `ask`, waiting up to `wait`.
    fn ask_for(&self, ask: Ask, wait: Duration) -> Option<Reply> {
        let (reply, answer) = channel();
        let routine = ask == Ask::Observe;
        self.calls.send(Call { ask, reply, asked: Instant::now() }).ok()?;
        (self.wake)(routine);
        answer.recv_timeout(wait).ok()
    }

    fn observe(&self) {
        if let Some(Reply::Digest(digest)) = self.ask(Ask::Observe) {
            let mut feed = self.feed.lock().unwrap_or_else(|e| e.into_inner());
            if feed.observe(&digest) {
                self.changed.notify_all();
            }
        }
    }

    fn seq(&self) -> u64 {
        self.feed.lock().unwrap_or_else(|e| e.into_inner()).seq()
    }
}

/// A running listener. Dropped, it stops: its addresses close, its sockets end within a tick.
pub struct Server {
    shared: Arc<Shared>,
    addrs: Vec<SocketAddr>,
    /// The threads that hold the listeners: joined on drop, so a new server can bind the port.
    accepts: Vec<Accepting>,
}

/// One address listened on: as asked, as bound, and its thread with the flag that ends it.
struct Accepting {
    asked: SocketAddr,
    bound: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl Server {
    /// Binds every address (any failing fails the start) and serves. `wake` gets the shell's
    /// thread to answer `calls`; `true`: the ticker's routine `Observe`, which may wake it gently.
    pub fn start(
        config: Config,
        calls: Sender<Call>,
        wake: impl Fn(bool) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let listeners = config.addrs.iter().map(TcpListener::bind).collect::<io::Result<Vec<_>>>()?;
        let addrs = listeners.iter().map(TcpListener::local_addr).collect::<io::Result<Vec<_>>>()?;
        let shared = Arc::new(Shared {
            token: config.token,
            epoch: config.epoch,
            transcribe: config.transcribe,
            calls,
            wake: Box::new(wake),
            feed: Mutex::new(Feed::default()),
            changed: Condvar::new(),
            waiters: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
            open: Mutex::new(Vec::new()),
            opened: AtomicU64::new(0),
            hearing: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        let mut accepts = Vec::new();
        for (asked, listener) in config.addrs.iter().zip(listeners) {
            accepts.push(accepting(*asked, listener, &shared)?);
        }
        let ticker = shared.clone();
        thread::spawn(move || {
            while !ticker.stop.load(SeqCst) {
                if ticker.waiters.load(SeqCst) > 0 {
                    ticker.observe();
                }
                thread::sleep(TICK);
            }
            ticker.changed.notify_all();
        });
        Ok(Server { shared, addrs, accepts })
    }

    /// The addresses bound, a port 0 made real.
    pub fn addrs(&self) -> &[SocketAddr] {
        &self.addrs
    }

    /// Listens on `addrs` from now on: those kept stay as they are (their sockets, the epoch, the
    /// count), those gone close, new ones are bound. The new ones that failed, to try again.
    pub fn rebind(&mut self, addrs: &[SocketAddr]) -> Vec<(SocketAddr, io::Error)> {
        let (kept, gone): (Vec<Accepting>, Vec<Accepting>) =
            self.accepts.drain(..).partition(|accepting| addrs.contains(&accepting.asked));
        for accepting in gone {
            accepting.stop.store(true, SeqCst);
            let _ = accepting.thread.join();
            // What it took goes with it: a network the user removed keeps no poll or socket.
            let mut open = self.shared.open.lock().unwrap_or_else(|e| e.into_inner());
            for (_, _, stream) in open.iter().filter(|(_, at, _)| *at == accepting.bound) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            open.retain(|(_, at, _)| *at != accepting.bound);
        }
        self.accepts = kept;
        let mut failed = Vec::new();
        let new: Vec<SocketAddr> =
            addrs.iter().copied().filter(|addr| !self.accepts.iter().any(|a| a.asked == *addr)).collect();
        for addr in &new {
            match TcpListener::bind(addr).and_then(|listener| accepting(*addr, listener, &self.shared)) {
                Ok(accepting) => self.accepts.push(accepting),
                Err(err) => failed.push((*addr, err)),
            }
        }
        self.addrs = self.accepts.iter().map(|accepting| accepting.bound).collect();
        failed
    }
}

/// `listener`'s thread, accepting until the server or this address stops.
fn accepting(asked: SocketAddr, listener: TcpListener, shared: &Arc<Shared>) -> io::Result<Accepting> {
    listener.set_nonblocking(true)?;
    let (bound, stop, shared) = (listener.local_addr()?, Arc::new(AtomicBool::new(false)), shared.clone());
    let ends = stop.clone();
    let thread = thread::spawn(move || accept(listener, bound, shared, ends));
    Ok(Accepting { asked, bound, stop, thread })
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, SeqCst);
        self.shared.changed.notify_all();
        // Each looks at `stop` every 50 ms.
        for accepting in self.accepts.drain(..) {
            let _ = accepting.thread.join();
        }
        // A long poll, a socket or a clip accepted before: closed, never answered after.
        for (_, _, stream) in self.shared.open.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn accept(listener: TcpListener, bound: SocketAddr, shared: Arc<Shared>, ends: Arc<AtomicBool>) {
    while !shared.stop.load(SeqCst) && !ends.load(SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.connections.fetch_add(1, SeqCst) >= MAX_CONNECTIONS {
                    shared.connections.fetch_sub(1, SeqCst);
                    let _ = (&stream).write_all(&http::error(503));
                    continue;
                }
                let shared = shared.clone();
                let number = shared.opened.fetch_add(1, SeqCst);
                if let Ok(kept) = stream.try_clone() {
                    shared.open.lock().unwrap_or_else(|e| e.into_inner()).push((number, bound, kept));
                }
                thread::spawn(move || {
                    let _ = stream.set_nonblocking(false);
                    serve(stream, &shared);
                    shared.open.lock().unwrap_or_else(|e| e.into_inner()).retain(|(n, _, _)| *n != number);
                    shared.connections.fetch_sub(1, SeqCst);
                });
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
            // e.g. out of file descriptors: wait, do not spin.
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// One connection: one request, or a WebSocket. The path is never logged: it holds the token.
fn serve(stream: TcpStream, shared: &Shared) {
    let Ok(out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(Timed { stream, until: Some(Instant::now() + READ_TIMEOUT) });
    // A spoken clip's body may be a minute of sound; any other, a little JSON.
    let most = |request: &http::Request| match route(&request.method, &request.target, &shared.token) {
        // `say`'s JSON is a little JSON too.
        Ok(Route::Voice { .. }) => wav::MAX_BYTES,
        Ok(Route::Say { .. }) if is_wav(request) => wav::MAX_BYTES,
        _ => http::MAX_BODY,
    };
    let request = match http::read(&mut reader, most) {
        Ok(request) => request,
        Err(status) => return drop(write_reply(&out, &http::error(status))),
    };
    let reply = match route(&request.method, &request.target, &shared.token) {
        Err(status) => http::error(status),
        Ok(Route::Events { since, epoch }) => return events(reader, out, &request, (since, epoch), shared),
        Ok(Route::Voice { task }) => voice(task, &request, shared),
        Ok(Route::Say { propose }) => say::say(propose, &request, shared),
        Ok(route) => respond(route, &request.body, shared),
    };
    // Stopped meanwhile (the flag turned off): nothing is answered after.
    if !shared.stop.load(SeqCst) {
        let _ = write_reply(&out, &reply);
    }
}

/// `bytes` written whole within `WRITE_TIMEOUT` of now, however slowly the device reads.
fn write_reply(stream: &TcpStream, bytes: &[u8]) -> io::Result<()> {
    write_by(stream, bytes, Instant::now() + WRITE_TIMEOUT)
}

/// `bytes` written whole by `until`, each write given only the time left.
fn write_by(mut stream: &TcpStream, bytes: &[u8], until: Instant) -> io::Result<()> {
    let mut at = 0;
    while at < bytes.len() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_write_timeout(Some(left))?;
        match stream.write(&bytes[at..]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => at += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// A connection read with a deadline for the whole request, not each read: a peer that sends a
/// byte a second holds no slot past it. A WebSocket lifts it (`until: None`).
struct Timed {
    stream: TcpStream,
    until: Option<Instant>,
}

impl io::Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

/// A reply's JSON with the count and epoch it is true at.
fn stamped(status: u16, mut body: Value, seq: u64, epoch: &str) -> Vec<u8> {
    if status == 200
        && let Some(object) = body.as_object_mut()
    {
        object.insert("seq".into(), seq.into());
        object.insert("epoch".into(), epoch.into());
    }
    http::response(status, &body.to_string())
}

fn respond(route: Route, body: &[u8], shared: &Shared) -> Vec<u8> {
    let read = |ask: Ask| {
        // The count before the read: a change after it is seen again, never missed.
        let seq = shared.seq();
        match shared.ask(ask) {
            Some(Reply::Json(status, body)) => stamped(status, body, seq, &shared.epoch),
            _ => http::error(503),
        }
    };
    let json: Option<Value> = serde_json::from_slice(body).ok();
    match route {
        Route::Machine => {
            let seq = shared.seq();
            match shared.ask(Ask::Machine) {
                Some(Reply::Json(200, mut body)) => {
                    body["protocol"] = crate::PROTOCOL.into();
                    stamped(200, body, seq, &shared.epoch)
                }
                _ => http::error(503),
            }
        }
        Route::Tasks => read(Ask::Tasks),
        Route::Cards => read(Ask::Cards),
        Route::Prs => read(Ask::Prs),
        Route::Agents => read(Ask::Agents),
        Route::Routines => read(Ask::Routines),
        Route::Conversation(task) => read(Ask::Conversation(task)),
        Route::ToolCalls { task, group } => read(Ask::ToolCalls { task, group }),
        Route::Workspace(task) => read(Ask::Workspace(task)),
        Route::City(task) => read(Ask::City(task)),
        Route::Terminal(pane) => read(Ask::Terminal(pane)),
        Route::Status => read(Ask::Status),
        Route::TaskChanges(task) => read(Ask::TaskChanges(task)),
        Route::TaskChangesFile { task, path } => read(Ask::TaskChangesFile { task, path }),
        Route::Changes { since, wait_ms, epoch } => changes(since, wait_ms, epoch, shared),
        Route::Answer { task } => match json.as_ref().and_then(|v| answer(task, v)) {
            Some(ask) => read(ask),
            None => http::error(400),
        },
        Route::Input { pane } => match json.as_ref().and_then(|v| input(pane, v)) {
            Some(ask) => read(ask),
            None => http::error(400),
        },
        Route::Message { task } => match json.as_ref().and_then(|v| message(task, v)) {
            Some(ask) => read(ask),
            None => http::error(400),
        },
        Route::Stop { task } => read(Ask::Stop(task)),
        Route::QueueSend { task } => read(Ask::QueueSend(task)),
        Route::Snooze { task } => match json.as_ref().and_then(|v| snooze(task, v)) {
            Some(ask) => read(ask),
            None => http::error(400),
        },
        Route::NewTask => match json.as_ref().and_then(new_task) {
            Some(ask) => read(ask),
            None => http::error(400),
        },
        Route::Events { .. } => http::error(426),
        // Served by `voice` and `say`, their body maybe not JSON.
        Route::Voice { .. } | Route::Say { .. } => http::error(400),
        Route::Brief(task) => read(Ask::Brief(task)),
        // Static: no `Ask`, nothing of the model.
        Route::Page => http::page("text/html", PAGE),
        Route::Script => http::page("text/javascript", SCRIPT),
    }
}

/// The phone's page and script, built in.
const PAGE: &str = include_str!("page/index.html");
const SCRIPT: &str = include_str!("page/app.js");

/// `{"error": why}` with its status.
fn said(status: u16, why: &str) -> Vec<u8> {
    http::response(status, &json!({ "error": why }).to_string())
}

/// A spoken clip (`audio/wav`, 16 kHz mono 16-bit, a minute at most): its words, then a message
/// to task `task`, or a new task. `{"text": "...", "task": 7, "created": false}`. Refused after it
/// was heard, the error says the words too, so the device keeps them. The sound is dropped here.
fn voice(task: Option<u32>, request: &http::Request, shared: &Shared) -> Vec<u8> {
    if !is_wav(request) {
        return said(415, "send the clip as audio/wav");
    }
    let text = match heard(request, shared) {
        Ok(text) => text,
        Err(refused) => return refused,
    };
    if shared.stop.load(SeqCst) {
        return said(503, "the listener stopped");
    }
    let ask = match task {
        Some(task) => Ask::Message { task, text: text.clone() },
        None => Ask::NewTask { text: text.clone(), repo: None },
    };
    let seq = shared.seq();
    match shared.ask(ask) {
        Some(Reply::Json(200, body)) => {
            let id = task.map(u64::from).or_else(|| body["task"].as_u64());
            stamped(200, json!({ "text": text, "task": id, "created": task.is_none() }), seq, &shared.epoch)
        }
        Some(Reply::Json(status, mut body)) => {
            body["text"] = text.into();
            http::response(status, &body.to_string())
        }
        _ => http::response(503, &json!({ "error": http::reason(503), "text": text }).to_string()),
    }
}

/// The body is `audio/wav`.
fn is_wav(request: &http::Request) -> bool {
    let kind = request.header("content-type").and_then(|t| t.split(';').next()).map(str::trim);
    kind.is_some_and(|t| ["audio/wav", "audio/x-wav", "audio/wave"].iter().any(|k| t.eq_ignore_ascii_case(k)))
}

/// A WAV body's words, or the reply that refuses it. The sound is dropped here.
fn heard(request: &http::Request, shared: &Shared) -> Result<String, Vec<u8>> {
    let samples = match wav::samples(&request.body) {
        Ok(samples) => samples,
        Err(wav::Refused::Malformed) => return Err(said(400, "not a WAV file, or one cut short")),
        Err(wav::Refused::Format(why)) => return Err(said(422, &why)),
        Err(wav::Refused::TooLong) => return Err(said(413, "the clip is over a minute")),
    };
    // One heard at a time: another waits for none, it is told at once.
    if shared.hearing.swap(true, SeqCst) {
        return Err(said(503, "another clip is being heard: send it again"));
    }
    let heard = match shared.stop.load(SeqCst) {
        true => Err("the listener stopped".into()),
        false => (shared.transcribe)(&samples, &shared.stop),
    };
    shared.hearing.store(false, SeqCst);
    drop(samples);
    let text = heard.map_err(|why| said(503, &why))?.trim().to_string();
    if text.is_empty() {
        return Err(said(422, "heard no words"));
    }
    Ok(text)
}

/// `{"ticket": 7, "run": 2, "answers": [[0], [1, 2]]}`.
fn answer(task: u32, body: &Value) -> Option<Ask> {
    let (ticket, run) = (body.get("ticket")?.as_u64()?, body.get("run")?.as_u64()?);
    let answers = body.get("answers")?.as_array()?;
    let picks = |q: &Value| q.as_array()?.iter().map(|o| o.as_u64().map(|o| o as usize)).collect::<Option<Vec<_>>>();
    Some(Ask::Answer { task, ticket, run, answers: answers.iter().map(picks).collect::<Option<Vec<_>>>()? })
}

/// `{"text": "ls\r"}`.
fn input(pane: u32, body: &Value) -> Option<Ask> {
    Some(Ask::Input { pane, text: body.get("text")?.as_str()?.to_string() })
}

/// `{"text": "rebase it"}`.
fn message(task: u32, body: &Value) -> Option<Ask> {
    Some(Ask::Message { task, text: body.get("text")?.as_str()?.to_string() })
}

/// The longest a device snoozes a task: a week.
const MAX_SNOOZE_MINUTES: u64 = 7 * 24 * 60;

/// `{"minutes": 30}`: 1 to `MAX_SNOOZE_MINUTES`.
fn snooze(task: u32, body: &Value) -> Option<Ask> {
    let minutes = body.get("minutes")?.as_u64().filter(|minutes| (1..=MAX_SNOOZE_MINUTES).contains(minutes))?;
    Some(Ask::Snooze { task, minutes: minutes as u32 })
}

/// `{"text": "fix the login", "repo": "app"}`, `repo` optional.
fn new_task(body: &Value) -> Option<Ask> {
    let repo = match body.get("repo") {
        None | Some(Value::Null) => None,
        Some(repo) => Some(repo.as_str()?.to_string()),
    };
    Some(Ask::NewTask { text: body.get("text")?.as_str()?.to_string(), repo })
}

/// The topics changed after `since`, waiting up to `wait_ms` for one. Another epoch, or a count
/// this run never reached: `resync`, read everything again.
fn changes(since: u64, wait_ms: u64, epoch: Option<String>, shared: &Shared) -> Vec<u8> {
    let resync = |seq: u64| epoch.as_deref().is_some_and(|e| e != shared.epoch) || since > seq;
    shared.waiters.fetch_add(1, SeqCst);
    shared.observe();
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let mut feed = shared.feed.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let (seq, changed) = (feed.seq(), feed.since(since));
        let left = deadline.saturating_duration_since(Instant::now());
        if resync(seq) || !changed.is_empty() || left.is_zero() || shared.stop.load(SeqCst) {
            drop(feed);
            shared.waiters.fetch_sub(1, SeqCst);
            let body = json!({ "seq": seq, "epoch": shared.epoch, "resync": resync(seq), "changed": changed });
            return http::response(200, &body.to_string());
        }
        feed = shared.changed.wait_timeout(feed, left).map(|(f, _)| f).unwrap_or_else(|e| e.into_inner().0);
    }
}

/// A WebSocket: `hello`, then a `changes` message each time the count moves (and a `terminal`
/// message with the screen of each terminal changed), the first at once for those changed after
/// `since` (a snapshot's `seq`); a device's `answer` and `input` messages are answered with `reply`.
fn events(
    mut reader: BufReader<Timed>,
    out: TcpStream,
    request: &http::Request,
    (since, epoch): (Option<u64>, Option<String>),
    shared: &Shared,
) {
    let has = |name: &str, word: &str| {
        request.header(name).is_some_and(|v| v.split(',').any(|w| w.trim().eq_ignore_ascii_case(word)))
    };
    if !has("upgrade", "websocket") || !has("connection", "upgrade") {
        return drop(write_reply(&out, &http::error(426)));
    }
    let (Some(key), true) =
        (request.header("sec-websocket-key"), request.header("sec-websocket-version") == Some("13"))
    else {
        return drop(write_reply(&out, &http::error(400)));
    };
    if write_reply(&out, &ws::upgrade(key)).is_err() {
        return;
    }
    reader.get_mut().until = None;
    let _ = reader.get_ref().stream.set_read_timeout(None);
    let out = Arc::new(Mutex::new(out));
    let frame = |out: &Mutex<TcpStream>, opcode: u8, payload: &[u8]| {
        let out = out.lock().unwrap_or_else(|e| e.into_inner());
        write_reply(&out, &ws::frame(opcode, payload, None)).is_ok()
    };
    let send = |out: &Mutex<TcpStream>, value: Value| frame(out, ws::TEXT, value.to_string().as_bytes());
    shared.waiters.fetch_add(1, SeqCst);
    shared.observe();
    let seq = shared.seq();
    // Another run's epoch or a count past this one's: read everything again. Else from `since`.
    let resync = epoch.is_some_and(|e| e != shared.epoch) || since.is_some_and(|since| since > seq);
    let mut last = since.filter(|_| !resync).unwrap_or(seq);
    let closed = Arc::new(AtomicBool::new(false));
    // The device broke the protocol: the close says so (1002).
    let broke = AtomicBool::new(false);
    // When the device last sent anything (a pong too): one silent past two pings is gone.
    let heard = Mutex::new(Instant::now());
    let hello = json!({ "type": "hello", "protocol": crate::PROTOCOL, "epoch": shared.epoch, "seq": seq });
    let resynced = json!({ "type": "changes", "epoch": shared.epoch, "seq": seq, "resync": true, "changed": [] });
    if send(&out, hello) && (!resync || send(&out, resynced)) {
        thread::scope(|scope| {
            let (writer, done, heard, broke) = (out.clone(), closed.clone(), &heard, &broke);
            scope.spawn(move || {
                let mut reader = ws::Reader::new(reader);
                loop {
                    let message = match reader.read(true) {
                        Ok(message) => message,
                        Err(err) => {
                            broke.store(err.kind() == io::ErrorKind::InvalidData, SeqCst);
                            break;
                        }
                    };
                    *heard.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                    match message {
                        Message::Text(text) => {
                            let reply = device_message(&text, shared);
                            if !send(&writer, reply) {
                                break;
                            }
                        }
                        Message::Ping(payload) => drop(frame(&writer, ws::PONG, &payload)),
                        Message::Close => break,
                        Message::Binary(_) | Message::Pong => {}
                    }
                }
                done.store(true, SeqCst);
                shared.changed.notify_all();
            });
            let mut pinged = Instant::now();
            while !closed.load(SeqCst) && !shared.stop.load(SeqCst) {
                let feed = shared.feed.lock().unwrap_or_else(|e| e.into_inner());
                let feed = match feed.seq() > last {
                    true => feed,
                    false => shared
                        .changed
                        .wait_timeout(feed, Duration::from_secs(1))
                        .map_or_else(|e| e.into_inner().0, |(f, _)| f),
                };
                let (seq, changed) = (feed.seq(), feed.since(last));
                drop(feed);
                if seq > last {
                    last = seq;
                    let terminals: Vec<u32> =
                        changed.iter().filter_map(|t| t.strip_prefix("terminal/")?.parse().ok()).collect();
                    let changes = json!({ "type": "changes", "epoch": shared.epoch, "seq": seq, "resync": false, "changed": changed });
                    if !send(&out, changes) {
                        break;
                    }
                    for pane in terminals {
                        if let Some(Reply::Json(200, screen)) = shared.ask(Ask::Terminal(pane)) {
                            let _ =
                                send(&out, json!({ "type": "terminal", "pane": pane, "seq": seq, "screen": screen }));
                        }
                    }
                }
                if heard.lock().unwrap_or_else(|e| e.into_inner()).elapsed() >= 2 * PING_EVERY {
                    break;
                }
                if pinged.elapsed() >= PING_EVERY {
                    pinged = Instant::now();
                    if !frame(&out, ws::PING, b"") {
                        break;
                    }
                }
            }
            // The reader ends with the connection.
            let code = if broke.load(SeqCst) { &ws::PROTOCOL_ERROR.to_be_bytes()[..] } else { b"" };
            frame(&out, ws::CLOSE, code);
            let _ = out.lock().unwrap_or_else(|e| e.into_inner()).shutdown(std::net::Shutdown::Both);
        });
    }
    shared.waiters.fetch_sub(1, SeqCst);
}

/// A device's message on the socket: `{"op": "answer", "id": 1, "task": 3, "ticket": 7, "run": 2,
/// "answers": [[0]]}`, `{"op": "input", "id": 2, "pane": 5, "text": "ls\r"}`, `{"op": "message",
/// "id": 3, "task": 3, "text": "go on"}` or `{"op": "task", "id": 4, "text": "fix it"}`. Its reply:
/// `{"type": "reply", "id": 1, "status": 200, "body": {...}}`.
fn device_message(text: &str, shared: &Shared) -> Value {
    let message: Value = serde_json::from_str(text).unwrap_or_default();
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let number = |name: &str| message.get(name).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
    let ask = match message.get("op").and_then(Value::as_str) {
        Some("answer") => number("task").and_then(|task| answer(task, &message)),
        Some("input") => number("pane").and_then(|pane| input(pane, &message)),
        Some("message") => number("task").and_then(|task| self::message(task, &message)),
        Some("task") => new_task(&message),
        _ => None,
    };
    let (status, body) = match ask.map(|ask| shared.ask(ask)) {
        None => (400, json!({ "error": http::reason(400) })),
        Some(Some(Reply::Json(status, body))) => (status, body),
        Some(_) => (503, json!({ "error": http::reason(503) })),
    };
    json!({ "type": "reply", "id": id, "status": status, "body": body })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    /// A peer reading a little now and then keeps each write going: the deadline is for all of it.
    #[test]
    fn a_slow_reader_holds_a_reply_no_longer_than_its_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while peer.read(&mut buf).is_ok_and(|n| n > 0) {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let started = Instant::now();
        let wrote = write_by(&stream, &vec![b'x'; 64 << 20], started + Duration::from_millis(400));
        // Windows takes the whole write into its own buffer at once: no slot is held either.
        #[cfg(unix)]
        assert_eq!(wrote.map_err(|e| e.kind()), Err(io::ErrorKind::TimedOut));
        #[cfg(windows)]
        assert!(matches!(wrote.map_err(|e| e.kind()), Ok(()) | Err(io::ErrorKind::TimedOut)));
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }
}
