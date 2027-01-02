//! Shell half of remote workers (`workers` flag; `docs/ai/remote-workers/plan.md` §2 to §4): this
//! Mac's listener, each worker's connection, pairing with the code the user typed, and reconnects
//! from pinned keys. The link's rules are `ottospace-link`'s; what a worker says goes to the core
//! as `Origin::Worker`. Open only while the flag is on and a worker is paired or pairing.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::hosts::{Ask, Gh, Host, HostId, Login, Step, VarsDo};
use ottospace_core::model::side_rail::Act;
use ottospace_core::model::trees::Tree;
use ottospace_core::runner::RunnerId;
use ottospace_core::settings::Provider;
use ottospace_core::tasks::TaskId;
use ottospace_core::workers::{
    self as core_workers, Access, AccessMap, Link as WorkerLink, Os, PairStep, Peer, Said, Vitals, Worker, WorkerId,
};
use ottospace_core::{Action, Origin};
use ottospace_link::code::PairingCode;
use ottospace_link::frame::Decoder;
use ottospace_link::limits::{ConnId, Gate, Limits};
use ottospace_link::msg::{ToMain, ToWorker, WorkerHello};
use ottospace_link::pairing::{MainPairing, Notice, PairingWindow, Pin, PinState, Step as PairingStep, WINDOW_MS};
use ottospace_link::reconnect::{Accept, Greeted, Greeting, Reconciled};
use ottospace_link::{Key, Keypair, Session};
use ottospace_worker_core::variables;

use crate::{Workspace, config, now_ms};

pub(crate) mod back;
pub(crate) mod briefs;
pub(crate) mod desktop;
mod hosts;
pub(crate) mod job;
pub(crate) mod keys;
mod looks;
pub(crate) mod proof;
pub(crate) mod query;
mod there;
mod work;

use keys::{Book, Paired};

/// `XXpsk3`'s first message, in bytes.
const PAIR_MSG1: usize = 48;
/// The threads' news waiting for the UI thread: past it, readers and accepts wait (the kernel's
/// backlog then refuses), so a flood holds no more sockets or bytes than this.
const NEWS: usize = 256;
/// After the user's Pair, how long the worker has to finish.
const COMMIT_WAIT: Duration = Duration::from_secs(30);
/// How often the interfaces' addresses are read again.
const ADDRESSES_EVERY: Duration = Duration::from_secs(5);
/// How often each worker's jobs' lease is renewed: well inside the shortest offline limit (1 s).
const RENEW_EVERY: Duration = Duration::from_millis(250);
/// A worker says its load every 5 s (a sign-in check or a stop may hold it 25 s more). No byte for this long: its
/// network died without a word (TCP alone may take minutes to say so), and its link is dropped.
const QUIET: Duration = Duration::from_secs(40);
/// A refused key is asked for again this long after, or at the user's Pair.
const KEY_RETRY: Duration = Duration::from_secs(10 * 60);

/// What the threads tell the link.
enum In {
    Accepted(TcpStream, SocketAddr),
    Bytes(ConnId, Vec<u8>),
    /// Nothing read for `QUIET`, the last byte at this time; still open.
    Quiet(ConnId, u64),
    Closed(ConnId),
}

/// One listening address's thread, stopped when dropped.
struct Acceptor {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Drop for Acceptor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

enum State {
    /// No frame yet: the first says whether it pairs (`XXpsk3`) or reconnects (`IK`).
    New,
    /// `frames`: read so far; the handshake has passed after the second. `name`: the tag the
    /// worker will have, once it has said its own; `key`: its pin's, once written.
    Pairing {
        pairing: Box<MainPairing>,
        frames: u32,
        name: Option<(String, WorkerHello)>,
        key: Option<Key>,
    },
    Greeting(Box<Greeting>),
    Up {
        key: Key,
        worker: WorkerId,
        session: Box<Session>,
    },
}

struct Conn {
    stream: TcpStream,
    out: Sender<Vec<u8>>,
    decoder: Decoder,
    state: State,
}

/// The link while the flag is on.
pub(crate) struct Link {
    tx: SyncSender<In>,
    rx: Receiver<In>,
    listening: Vec<Acceptor>,
    conns: HashMap<ConnId, Conn>,
    next: ConnId,
    gate: Gate,
    /// This Mac's key, loaded at start or on the user's Pair, never on a peer's connection.
    keys: Option<Keypair>,
    /// Its load on its way, on a thread (a Keychain prompt may hold it): one at a time, so two never
    /// each make a key.
    key_load: Option<Receiver<Result<Keypair, String>>>,
    /// What the user asked that waits for the key: the code entered, the machine to set up.
    pub(crate) pair_waits: Option<PairingCode>,
    host_waits: Option<Host>,
    /// When loading it last failed: tried again on the user's Pair, or after `KEY_RETRY`.
    key_failed: Option<Instant>,
    book: Option<Book>,
    /// The tasks' jobs as `workers/jobs.json` holds them.
    kept: Vec<(TaskId, core_workers::Job)>,
    /// The window the user's code opened, and the connection holding it once one does.
    window: Option<PairingWindow>,
    held: Option<ConnId>,
    /// The code as typed, and the digits to compare: the shell's alone, never the model's or the state's.
    pub(crate) code: String,
    pub(crate) digits: Option<String>,
    /// When the user pressed Pair: the worker finishes within `COMMIT_WAIT`.
    confirmed: Option<Instant>,
    /// The pane last redrawn for its clocks: a lost worker's age, a lease's.
    drawn: Option<Instant>,
    /// The pairing dialog's disclosure open: every line the worker allows.
    pub(crate) details: bool,
    /// A test run's made-up pairing (`OTTOSPACE_PAIRING`) played, once a field opened.
    played: bool,
    /// The interfaces as last read for the pane, and when.
    nics: Option<(Instant, Vec<Nic>)>,
    /// The tasks running on workers.
    pub(crate) jobs: job::Jobs,
    /// Tasks' work on its way to them.
    moves: work::Moves,
    backs: back::Backs,
    /// The machine's worktree the code view shows.
    looks: looks::Looks,
    /// Evidence on its way from them.
    pub(crate) proofs: proof::Proofs,
    renewed: Option<Instant>,
    /// The providers' machines set up as workers, and their links' forwards.
    pub(crate) hosts: hosts::Machines,
    pub(crate) desks: desktop::Desks,
}

impl Default for Link {
    fn default() -> Self {
        let (tx, rx) = sync_channel(NEWS);
        Self {
            tx,
            rx,
            listening: Vec::new(),
            conns: HashMap::new(),
            next: 0,
            // A pinned worker's hello may list 64 aliases: more than a stranger's 4 KiB.
            gate: Gate::new(Limits { handshake_bytes: 64 * 1024, ..Limits::default() }),
            keys: None,
            key_load: None,
            pair_waits: None,
            host_waits: None,
            key_failed: None,
            book: None,
            kept: Vec::new(),
            window: None,
            held: None,
            code: String::new(),
            digits: None,
            confirmed: None,
            drawn: None,
            details: false,
            played: false,
            nics: None,
            jobs: job::Jobs::default(),
            moves: work::Moves::new(),
            backs: back::Backs::new(),
            looks: looks::Looks::new(config::get().home.clone().unwrap_or_default().join("looks")),
            proofs: proof::Proofs::default(),
            renewed: None,
            hosts: hosts::Machines::default(),
            desks: Default::default(),
        }
    }
}

/// Whether to load this Mac's key now: not loaded, and the user asked or the last refusal is old.
fn key_due(loaded: bool, failed: Option<Instant>, asked: bool) -> bool {
    !loaded && (asked || failed.is_none_or(|at| at.elapsed() >= KEY_RETRY))
}

/// A worker's id: its key's first bytes, below 2^53 (a JavaScript number).
pub(crate) fn worker_id(key: &Key) -> WorkerId {
    let mut first = [0u8; 8];
    first.copy_from_slice(&key[..8]);
    WorkerId(u64::from_le_bytes(first) & ((1 << 53) - 1))
}

fn os_of(name: &str) -> Os {
    match name {
        "macos" => Os::Mac,
        "windows" => Os::Windows,
        _ => Os::Linux,
    }
}

/// A network interface a worker may reach this Mac on: `en0` (Wi-Fi) at `192.168.1.20`. No `ip`:
/// named in the settings, down now.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub(crate) struct Nic {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) ip: Option<Ipv4Addr>,
    /// Its hardware port (`Wi-Fi`, `Ethernet`), or `tailnet` for a tailnet's address.
    #[serde(default)]
    pub(crate) kind: Option<String>,
}

/// Each up interface's IPv4 addresses but loopback, one `Nic` each. A test run reads
/// `OTTOSPACE_INTERFACES` (made-up JSON, `Nic`'s fields) instead, never the Mac's.
fn read_nics() -> Vec<Nic> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let json = std::env::var("OTTOSPACE_INTERFACES").ok();
        return json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    }
    let ports = hardware_ports();
    let mut nics: Vec<Nic> = Vec::new();
    for (name, ip) in crate::remote::interface_ips() {
        if ip.is_loopback() {
            continue;
        }
        // Its hardware port's name; else 100.64.0.0/10 on a tunnel: Tailscale's addresses.
        let tailnet = ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]) && name.starts_with("utun");
        let port = ports.and_then(|p| p.get(&name).cloned());
        let kind = port.or_else(|| tailnet.then(|| "tailnet".into()));
        nics.push(Nic { name, ip: Some(ip), kind });
    }
    nics
}

/// Each interface's hardware port (`en0` → `Wi-Fi`), from `networksetup -listallhardwareports`,
/// read once off the UI thread: `None` until then.
fn hardware_ports() -> Option<&'static HashMap<String, String>> {
    static PORTS: OnceLock<HashMap<String, String>> = OnceLock::new();
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::Relaxed) {
        std::thread::spawn(|| {
            let out = std::process::Command::new("/usr/sbin/networksetup").arg("-listallhardwareports").output();
            let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            let _ = PORTS.set(hardware_ports_of(&text));
        });
    }
    PORTS.get()
}

/// `Hardware Port: Wi-Fi` then `Device: en0`, as `networksetup` lists them.
fn hardware_ports_of(text: &str) -> HashMap<String, String> {
    let mut ports = HashMap::new();
    let mut port = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Hardware Port: ") {
            port = Some(p.trim().to_string());
        } else if let (Some(device), Some(p)) = (line.strip_prefix("Device: "), port.take()) {
            ports.insert(device.trim().to_string(), p);
        }
    }
    ports
}

/// The interfaces the pane lists, one row each (its first address not link-local, else its
/// first): those up, then those checked but down.
pub(crate) fn nics_listed(up: &[Nic], chosen: &[String]) -> Vec<Nic> {
    let mut out: Vec<Nic> = Vec::new();
    for nic in up {
        let link_local = |n: &Nic| n.ip.is_some_and(|ip| ip.is_link_local());
        match out.iter_mut().find(|n| n.name == nic.name) {
            Some(row) if link_local(row) && !link_local(nic) => *row = nic.clone(),
            Some(_) => {}
            None => out.push(nic.clone()),
        }
    }
    for name in chosen.iter().filter(|c| !up.iter().any(|n| &n.name == *c)) {
        out.push(Nic { name: name.clone(), ip: None, kind: None });
    }
    out
}

/// Where workers reach this Mac: loopback (an SSH forward's), then each checked interface's addresses.
fn reach_addrs(port: u16, chosen: &[String], nics: &[Nic]) -> Vec<SocketAddr> {
    let mut addrs = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)];
    let ips = nics.iter().filter(|n| chosen.contains(&n.name)).filter_map(|n| n.ip);
    addrs.extend(ips.map(|ip| SocketAddr::new(IpAddr::V4(ip), port)));
    addrs
}

/// This Mac's name, as the worker's screen shows it: its host name without `.local`.
fn this_mac() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most `len` bytes into `buf`.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let name = ok.then(|| std::ffi::CStr::from_bytes_until_nul(&buf).ok()).flatten();
    let name = name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = name.trim_end_matches(".local");
    if name.is_empty() { "this Mac".into() } else { name.into() }
}

fn listen(addr: SocketAddr, tx: SyncSender<In>) -> std::io::Result<Acceptor> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, peer)) => {
                    // macOS hands the listener's non-blocking mode on: the reader thread blocks.
                    if stream.set_nonblocking(false).is_err() {
                        continue;
                    }
                    if tx.send(In::Accepted(stream, peer)).is_err() {
                        return;
                    }
                    ottospace_mac::wake::post();
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    });
    Ok(Acceptor { addr, stop })
}

/// A reader thread, whose bytes (or `quiet` without any) come to the link, and a writer thread fed
/// by the returned sender.
fn spawn_conn(id: ConnId, stream: &TcpStream, quiet: Duration, tx: SyncSender<In>) -> std::io::Result<Sender<Vec<u8>>> {
    let (mut reader, mut writer) = (stream.try_clone()?, stream.try_clone()?);
    reader.set_read_timeout(Some(quiet))?;
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65_536];
        let mut heard = now_ms();
        loop {
            let read = match reader.read(&mut buf) {
                // Not `TimedOut`: that is TCP itself giving up.
                Err(e) if e.kind() == ErrorKind::WouldBlock => In::Quiet(id, heard),
                Ok(0) | Err(_) => In::Closed(id),
                Ok(n) => {
                    heard = now_ms();
                    In::Bytes(id, buf[..n].to_vec())
                }
            };
            let closed = matches!(read, In::Closed(_));
            if tx.send(read).is_err() || closed {
                ottospace_mac::wake::post();
                return;
            }
            ottospace_mac::wake::post();
        }
    });
    let (out, sends) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        for bytes in sends {
            if writer.write_all(&bytes).is_err() {
                break;
            }
        }
        // Its sender dropped (`Link::close_sent`): what was queued is written, then it closes.
        let _ = writer.shutdown(Shutdown::Both);
    });
    Ok(out)
}

impl Link {
    /// This Mac's key, `load`ed on a thread when due (`key_due`) and not on its way already.
    fn ask_key(&mut self, asked: bool, load: impl FnOnce() -> Result<Keypair, String> + Send + 'static) {
        if self.key_load.is_some() || !key_due(self.keys.is_some(), self.key_failed, asked) {
            return;
        }
        let (tx, rx) = channel();
        self.key_load = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(load());
            ottospace_mac::wake::post();
        });
    }

    /// The load that just ended, its key kept; `Err`: why not (the Keychain's prompt denied).
    fn key_loaded(&mut self) -> Option<Result<(), String>> {
        let loaded = match self.key_load.as_ref()?.try_recv() {
            Ok(loaded) => loaded,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("its load ended early".into()),
        };
        self.key_load = None;
        self.key_failed = loaded.is_err().then(Instant::now);
        Some(loaded.map(|keys| self.keys = Some(keys)))
    }

    /// Whether anything needs the port: a worker paired, or a pairing. A removed one is told when
    /// it next reaches an open port. Without this Mac's key it stays closed.
    fn wanted(&self) -> bool {
        self.keys.is_some() && (self.window.is_some() || self.paired())
    }

    fn paired(&self) -> bool {
        self.book.as_ref().is_some_and(|b| b.paired.iter().any(|p| !p.revoked))
    }

    /// The interfaces as last read: the pane's and the listener's.
    pub(crate) fn nics(&self) -> &[Nic] {
        self.nics.as_ref().map_or(&[], |(_, nics)| nics)
    }

    /// The addresses a worker types (`192.168.1.20:7879`): each checked interface's that is up.
    pub(crate) fn reach(&self, settings: &ottospace_core::settings::Workers) -> Vec<SocketAddr> {
        let addrs = reach_addrs(settings.port(), &settings.interfaces, self.nics());
        addrs.into_iter().filter(|a| !a.ip().is_loopback()).collect()
    }

    /// Whether it listens now, on `addr` (`None`: on any address).
    pub(crate) fn listens(&self, addr: Option<SocketAddr>) -> bool {
        self.listening.iter().any(|a| addr.is_none_or(|addr| a.addr == addr))
    }

    fn send(&self, conn: ConnId, bytes: Vec<u8>) {
        if let Some(c) = self.conns.get(&conn).filter(|_| !bytes.is_empty()) {
            let _ = c.out.send(bytes);
        }
    }

    /// Closed once what was sent to it is written: a `Revoke` reaches the worker first.
    fn close_sent(&mut self, conn: ConnId) {
        self.conns.remove(&conn);
    }

    fn close(&mut self, conn: ConnId) -> Option<Conn> {
        let gone = self.conns.remove(&conn)?;
        let _ = gone.stream.shutdown(Shutdown::Both);
        Some(gone)
    }
}

const JOBS: &str = "jobs.json";

/// The tasks' jobs, kept in the user's own folder: never in a task's file, which another may
/// write, so no task file sends a prompt to a worker.
fn read_jobs(home: &std::path::Path) -> Vec<(TaskId, core_workers::Job)> {
    // Room for hundreds, each told `MAX_TOLD` besides its prompt: one not read is lost at the next write.
    let text = crate::collect::read_plain(&home.join("workers").join(JOBS), 64 << 20);
    text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn write_jobs(home: &std::path::Path, jobs: &[(TaskId, core_workers::Job)]) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(jobs).map_err(std::io::Error::other)?;
    crate::config::write_private(&home.join("workers"), JOBS, &text)
}

impl Workspace {
    /// Each frame: the listener kept to the flag and the settings, the threads' news handled, the
    /// pairing's time checked.
    pub(crate) fn tick_workers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let on = self.model.features.on(Feature::Workers);
        self.workers.moves.keep(|task| self.model.work_goes(task));
        self.workers.backs.keep(|task| self.model.work_comes(task));
        self.workers.proofs.keep(|worker, job| on && self.workers.jobs.task(worker, job).is_some());
        let Some(home) = config::get().home.clone().filter(|_| on) else {
            if !self.workers.listening.is_empty() || !self.workers.conns.is_empty() {
                let ids: Vec<ConnId> = self.workers.conns.keys().copied().collect();
                ids.into_iter().for_each(|id| drop(self.workers.close(id)));
                (self.workers.listening, self.workers.window) = (Vec::new(), None);
            }
            self.workers.hosts.drop_forwards();
            self.workers.desks.keep(Vec::new(), |_| false);
            return;
        };
        if self.workers.book.is_none() {
            let mut book = Book::read(&home);
            let now = now_ms();
            // A pairing cut off before its last word, ten minutes gone: pair again.
            if book.paired.iter().any(|p| p.pin.lapsed(now)) {
                book.paired.retain(|p| !p.pin.lapsed(now));
                let _ = book.save();
            }
            let workers = book.paired.iter().filter(|p| !p.revoked).map(|p| restored(p, now)).collect();
            self.workers.book = Some(book);
            let jobs = read_jobs(&home);
            self.workers.kept = jobs.clone();
            self.dispatch(Action::WorkersRestore { workers, jobs }, Origin::System, window, cx);
        }
        // A worker paired: the key now, not on a peer's connection (a stranger's can't prompt).
        if self.workers.paired() {
            let why = if self.workers.key_failed.is_some() { "retry" } else { "worker_paired" };
            let home = home.clone();
            self.workers.ask_key(false, move || keys::load(&home, why));
        }
        if let Some(loaded) = self.workers.key_loaded() {
            self.key_ready(loaded, window, cx);
        }
        // The interfaces, read again while the pane shows or the port is wanted: a new Wi-Fi
        // address shows, and is listened on.
        let shown = self.model.sidebar() == Some(ottospace_core::Section::Machines);
        if (shown || self.workers.wanted())
            && self.workers.nics.as_ref().is_none_or(|(at, _)| at.elapsed() >= ADDRESSES_EVERY)
        {
            let nics = read_nics();
            if self.workers.nics() != nics.as_slice() {
                cx.notify();
            }
            self.workers.nics = Some((Instant::now(), nics));
        }
        self.keep_listening();
        self.tick_hosts(window, cx);
        let news: Vec<In> = self.workers.rx.try_iter().collect();
        for news in news {
            match news {
                In::Accepted(stream, peer) => self.accepted(stream, peer),
                In::Bytes(conn, bytes) => self.bytes(conn, &bytes, window, cx),
                In::Quiet(conn, heard) => self.quiet(conn, heard, window, cx),
                In::Closed(conn) => self.closed(conn, window, cx),
            }
        }
        self.flush_jobs();
        let (out, ended) = self.workers.moves.step();
        out.into_iter().for_each(|(worker, msg)| self.send_to(worker, vec![msg]));
        self.work_ended(ended, window, cx);
        let (out, ended) = self.workers.backs.step();
        out.into_iter().for_each(|(worker, msg)| self.send_to(worker, vec![msg]));
        self.back_ended(ended, window, cx);
        self.look_step(window, cx);
        // What each task keeps of its job: a `Start` written, answered, refused, ended.
        for (task, job) in self.workers.jobs.take_changes() {
            self.dispatch(Action::TaskJob { task, job }, Origin::System, window, cx);
        }
        // On disk before any `Start` they name is written (`Jobs::saved`); a failed write is tried again.
        let jobs: Vec<_> = self.model.tasks.all().filter_map(|t| Some((t.id, t.job.clone()?))).collect();
        if jobs == self.workers.kept || write_jobs(&home, &jobs).is_ok() {
            self.workers.kept = jobs;
            self.workers.jobs.saved();
        }
        let now = now_ms();
        for conn in self.workers.gate.expired(now) {
            self.workers.close(conn);
        }
        // The window ran out before both confirms: the code is spent.
        let confirmed = matches!(self.model.pairing, Some(core_workers::Pairing::Confirmed { .. }));
        if let Some(w) = &self.workers.window
            && w.is_spent(now)
            && !confirmed
        {
            self.pair_end(Some("The code ran out: pair again."), window, cx);
        }
        if confirmed && self.workers.confirmed.is_some_and(|at| at.elapsed() >= COMMIT_WAIT) {
            self.pair_end(Some("The worker did not finish pairing: pair again."), window, cx);
        }
        // The field closed: what was typed goes.
        if !matches!(self.model.pairing, Some(core_workers::Pairing::Code { .. })) {
            self.workers.code.clear();
            self.workers.pair_waits = None;
        }
        // The dialog closed: its disclosure shut for the next.
        if self.model.pairing.is_none() {
            self.workers.details = false;
        }
        let shown = self.model.sidebar() == Some(ottospace_core::Section::Machines);
        self.play_pairing(window, cx);
        // A worker not up ages in the pane (`offline · 12m`): redrawn once a second while it shows.
        let clocks = self.model.workers.iter().any(|w| w.link != WorkerLink::Up);
        if shown && clocks && self.workers.drawn.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            self.workers.drawn = Some(Instant::now());
            cx.notify();
        }
    }

    /// The listener on the wanted addresses (the checked networks the pane shows): started, moved
    /// or stopped.
    fn keep_listening(&mut self) {
        let link = &mut self.workers;
        if !link.wanted() {
            link.listening.clear();
            return;
        }
        let reach = &self.model.workers_reach;
        let want = reach_addrs(reach.port(), &reach.interfaces, link.nics());
        link.listening.retain(|a| want.contains(&a.addr));
        for addr in want {
            if !link.listening.iter().any(|a| a.addr == addr)
                && let Ok(acceptor) = listen(addr, link.tx.clone())
            {
                link.listening.push(acceptor);
            }
        }
    }

    fn accepted(&mut self, stream: TcpStream, peer: SocketAddr) {
        let link = &mut self.workers;
        let id = link.next;
        link.next += 1;
        // A peer with this Mac's own address on another interface, or beyond the limits: dropped.
        if link.gate.admit(id, peer.ip(), now_ms()).is_err() {
            return drop(stream.shutdown(Shutdown::Both));
        }
        let _ = stream.set_nodelay(true);
        match spawn_conn(id, &stream, QUIET, link.tx.clone()) {
            Ok(out) => {
                drop(link.conns.insert(id, Conn { stream, out, decoder: Decoder::default(), state: State::New }))
            }
            Err(_) => link.gate.failed(id, now_ms()),
        }
    }

    fn bytes(&mut self, conn: ConnId, bytes: &[u8], window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let Some(up) = self.workers.conns.get(&conn).map(|c| matches!(c.state, State::Up { .. })) else { return };
        // Pairing past its handshake waits on the users: no longer the gate's.
        let held = self.workers.held == Some(conn);
        if !up && !held && self.workers.gate.read(conn, bytes.len(), now).is_err() {
            self.workers.close(conn);
            return;
        }
        let Some(c) = self.workers.conns.get_mut(&conn) else { return };
        let frames = match c.decoder.push(bytes) {
            Ok(frames) => frames,
            Err(_) => return self.failed(conn, window, cx),
        };
        for frame in frames {
            if !self.workers.conns.contains_key(&conn) {
                return;
            }
            self.frame(conn, &frame, window, cx);
        }
    }

    /// One frame of `conn`, by where it stands.
    fn frame(&mut self, conn: ConnId, frame: &[u8], window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let Some(c) = self.workers.conns.get_mut(&conn) else { return };
        match std::mem::replace(&mut c.state, State::New) {
            State::New => {
                // The listener is closed without a key; the key is never loaded here.
                let (Some(keys), Some(ephemeral), Some(nonce)) =
                    (self.workers.keys.clone(), keys::random(), keys::random())
                else {
                    return self.failed(conn, window, cx);
                };
                // `XXpsk3`'s first message: its ephemeral key and an empty payload's tag (a PSK
                // handshake keys from `e` on), 48 bytes. `IK`'s also carries its static key: 96.
                if frame.len() == PAIR_MSG1 {
                    let open =
                        self.workers.window.as_ref().is_some_and(|w| w.is_open(now) && self.workers.held.is_none());
                    let accepted = (self.workers.window.as_ref())
                        .filter(|_| open)
                        .map(|w| w.accept(conn, &keys, ephemeral, nonce, &this_mac(), now));
                    let Some(Ok(pairing)) = accepted else {
                        // No window yet: the worker tries again, unpenalized, its source's back-off kept.
                        self.workers.gate.release(conn);
                        return drop(self.workers.close(conn));
                    };
                    let pairing = Box::new(pairing);
                    self.set_state(conn, State::Pairing { pairing, frames: 0, name: None, key: None });
                    return self.frame(conn, frame, window, cx);
                }
                let book = self.workers.book.as_ref();
                let read = Accept::new(&keys, ephemeral)
                    .and_then(|accept| accept.read(frame, now, |k| book.and_then(|b| b.pin(k))));
                match read {
                    Ok((greeting, msg2)) => {
                        self.set_state(conn, State::Greeting(Box::new(greeting)));
                        self.workers.send(conn, msg2);
                    }
                    Err(_) => self.failed(conn, window, cx),
                }
            }
            State::Pairing { mut pairing, frames, name, key } => {
                let Some(w) = self.workers.window.as_mut() else { return self.failed(conn, window, cx) };
                match pairing.read(w, frame, now) {
                    Ok(step) => {
                        if frames == 1 {
                            // Message 3 passed: this candidate holds the code.
                            self.workers.gate.passed(conn);
                            self.workers.held = Some(conn);
                        }
                        self.set_state(conn, State::Pairing { pairing, frames: frames + 1, name, key });
                        self.pair_steps(conn, step, window, cx);
                    }
                    Err(e) if self.workers.held == Some(conn) => self.pair_end(Some(&pair_failure(e)), window, cx),
                    Err(_) => self.failed(conn, window, cx),
                }
            }
            State::Greeting(greeting) => {
                let book = self.workers.book.as_ref();
                match greeting.read(frame, now, |k| book.and_then(|b| b.pin(k))) {
                    Ok(Greeted::More(g)) => self.set_state(conn, State::Greeting(Box::new(g))),
                    Ok(Greeted::Done { hello, reconciled, send, session }) => {
                        self.workers.gate.passed(conn);
                        self.workers.send(conn, send);
                        // Another pairing, or a pin that lapsed: the worker forgets it; Remove here.
                        let Some(mut session) = session else { return self.workers.close_sent(conn) };
                        let key = session.remote();
                        let revoked = self.workers.book.as_ref().and_then(|b| b.find(&key)).is_none_or(|p| p.revoked);
                        if revoked {
                            if let Ok(bytes) = session.seal(&ToWorker::Revoke) {
                                self.workers.send(conn, bytes);
                            }
                            if let Some(book) = self.workers.book.as_mut() {
                                book.remove(&key);
                                let _ = book.save();
                            }
                            return self.workers.close_sent(conn);
                        }
                        if let Some(book) = self.workers.book.as_mut().filter(|_| reconciled == Reconciled::Activate) {
                            book.activate(&key);
                            let _ = book.save();
                        }
                        let worker = worker_id(&key);
                        // A pairing cut off after both pins: its worker joins the list now.
                        if !self.model.workers.iter().any(|w| w.id == worker)
                            && let Some(p) = self.workers.book.as_ref().and_then(|b| b.find(&key))
                        {
                            let mut workers = self.model.workers.clone();
                            workers.push(restored(p, now));
                            let jobs = Vec::new();
                            self.dispatch(Action::WorkersRestore { workers, jobs }, Origin::System, window, cx);
                        }
                        // One connection a worker: an older one is gone.
                        let older: Vec<ConnId> = (self.workers.conns.iter())
                            .filter(|(id, c)| **id != conn && matches!(c.state, State::Up { key: k, .. } if k == key))
                            .map(|(id, _)| *id)
                            .collect();
                        older.into_iter().for_each(|id| drop(self.workers.close(id)));
                        // Nothing begun on that one goes on here.
                        self.workers.looks.lost(worker);
                        self.workers.proofs.keep(|of, _| of != worker);
                        self.set_state(conn, State::Up { key, worker, session: Box::new(session) });
                        let (rev, version) = (hello.policy_rev, hello.version);
                        let said = Said::Hello {
                            os: os_of(&hello.os),
                            arch: hello.arch,
                            runners: hello.runners.iter().filter_map(|r| RunnerId::named(r)).collect(),
                            aliases: hello.aliases,
                            levels: hello.version >= ottospace_link::msg::LEVELS,
                            raises: (hello.version >= ottospace_link::msg::TASKS).then_some(hello.raises),
                            access: access_said(&hello.access, hello.full),
                            policy_rev: hello.policy_rev,
                            offline_limit: hello.offline_limit,
                            moves: hello.version >= ottospace_link::msg::MOVES,
                            limits: hello.version >= ottospace_link::msg::LIMITS,
                            gives: hello.version >= ottospace_link::msg::GIVES,
                        };
                        // Back after it was offline: its tasks' conversations say so.
                        let back = self.model.workers.iter().find(|w| w.id == worker).and_then(|w| w.back(now));
                        if let Some(back) = back {
                            self.workers.jobs.note_all(worker, &back);
                        }
                        // Its jobs: an unanswered `Start` again; answers bound to its policy now.
                        self.workers.jobs.hello(worker, rev, version);
                        self.dispatch(Action::WorkerSaid { worker, said }, Origin::Worker(worker), window, cx);
                        // Before its `Start`s: a job started without it has no tool to attach any.
                        if version >= ottospace_link::msg::ATTACHES {
                            self.send_to(worker, vec![ToWorker::TakesEvidence]);
                        }
                        if version >= ottospace_link::msg::QUERIES {
                            self.send_to(worker, vec![ToWorker::TakesQueries]);
                        }
                        if version >= ottospace_link::msg::NOTES {
                            self.send_to(worker, vec![ToWorker::TakesNotes]);
                        }
                        let out = self.workers.jobs.outgoing(worker, true);
                        self.send_to(worker, out);
                    }
                    Err(_) => self.failed(conn, window, cx),
                }
            }
            State::Up { key, worker, mut session } => {
                let msg = session.open::<ToMain>(frame);
                self.set_state(conn, State::Up { key, worker, session });
                match msg {
                    Ok(None) => {}
                    Ok(Some(msg)) => self.worker_message(worker, msg, window, cx),
                    Err(_) => {
                        self.workers.close(conn);
                        self.worker_lost(worker, now_ms(), window, cx);
                    }
                }
            }
        }
    }

    /// What the conversations asked of their workers, sent to those whose link is up; and,
    /// every `RENEW_EVERY`, each worker's jobs' lease renewed.
    fn flush_jobs(&mut self) {
        self.workers.jobs.take_asked();
        let up: Vec<WorkerId> = (self.workers.conns.values())
            .filter_map(|c| match c.state {
                State::Up { worker, .. } => Some(worker),
                _ => None,
            })
            .collect();
        let renew = self.workers.renewed.is_none_or(|at| at.elapsed() >= RENEW_EVERY);
        if renew {
            self.workers.renewed = Some(Instant::now());
        }
        for worker in up {
            let mut out = self.workers.jobs.outgoing(worker, false);
            let jobs = self.workers.jobs.of(worker);
            if renew && !jobs.is_empty() {
                out.push(ToWorker::Renew { jobs });
            }
            self.send_to(worker, out);
        }
    }

    /// A task's checkout to `worker` (`Effect::WorkSend`), under the policy it said last.
    pub(crate) fn work_send(
        &mut self,
        (task, worker): (TaskId, WorkerId),
        (alias, dir, name): (&str, &str, &str),
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let rev = self.model.workers.iter().find(|w| w.id == worker).map_or(0, |w| w.policy_rev);
        let ended = self.workers.moves.start((task, worker, rev), alias, dir, name);
        self.work_ended(ended.into_iter().collect(), window, cx);
    }

    fn work_ended(&mut self, ended: Vec<work::Ended>, window: &Window, cx: &mut Context<Self>) {
        for (task, sent) in ended {
            self.dispatch(Action::WorkSent { task, sent }, Origin::System, window, cx);
        }
    }

    /// A task's work asked of its worker (`Effect::WorkFetch`).
    pub(crate) fn work_fetch(&mut self, ask: back::Ask) {
        self.workers.backs.start(ask);
    }

    fn back_ended(&mut self, ended: Vec<back::Ended>, window: &Window, cx: &mut Context<Self>) {
        for (task, back) in ended {
            self.dispatch(Action::WorkBack { task, back }, Origin::System, window, cx);
        }
    }

    /// The machine's worktree on show looked at again, when it is due.
    fn look_step(&mut self, window: &Window, cx: &mut Context<Self>) {
        let away = self.model.tasks.all().filter(|task| task.machine.is_some());
        self.workers.looks.keep(away.filter_map(|task| Some((task.id, task.job.as_ref()?.id.clone()))).collect());
        let asked = self.model.look_asked();
        let version = asked.as_ref().map_or(0, |of| self.workers.jobs.version(of.worker));
        let (out, looked) = self.workers.looks.step(asked, version, |worker| self.model.look_free(worker));
        out.into_iter().for_each(|(worker, msg)| self.send_to(worker, vec![msg]));
        self.looked(looked, window, cx);
    }

    fn looked(&mut self, looked: Vec<looks::Looked>, window: &Window, cx: &mut Context<Self>) {
        for (task, look) in looked {
            self.dispatch(Action::SideRail(Act::Looked { task, look }), Origin::System, window, cx);
            cx.notify();
        }
    }

    /// Its worktrees asked for, one removed first (`Effect::TreesRead`): an older worker cannot say.
    pub(crate) fn trees_read(
        &mut self,
        worker: WorkerId,
        gone: Option<(String, String, u32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.workers.jobs.version(worker) < ottospace_link::msg::TREES {
            let why = Some("Its worker is older: set it up again to see the worktrees of its tasks".into());
            let said = Action::TreesSaid { worker, list: None, why };
            return drop(self.dispatch(said, Origin::System, window, cx));
        }
        let ask = match gone {
            Some((alias, name, changes)) => ToWorker::DropTree { alias, name, changes },
            None => ToWorker::ReadTrees,
        };
        self.send_to(worker, vec![ask]);
    }

    /// Its link dropped: a task's work on its way there or back is not gone on with.
    fn worker_lost(&mut self, worker: WorkerId, at: u64, window: &Window, cx: &mut Context<Self>) {
        let ended = self.workers.moves.lost(worker);
        self.work_ended(ended.into_iter().collect(), window, cx);
        let ended = self.workers.backs.lost(worker);
        self.back_ended(ended.into_iter().collect(), window, cx);
        self.workers.looks.lost(worker);
        self.workers.proofs.keep(|of, _| of != worker);
        self.dispatch(Action::WorkerLost { worker, at }, Origin::System, window, cx);
    }

    /// `worker`'s connection now, once up.
    fn conn_of(&self, worker: WorkerId) -> Option<ConnId> {
        let up = |c: &Conn| matches!(&c.state, State::Up { worker: w, .. } if *w == worker);
        self.workers.conns.iter().find(|(_, c)| up(c)).map(|(id, _)| *id)
    }

    /// Sealed and sent to `worker`, if its link is up.
    pub(crate) fn send_to(&mut self, worker: WorkerId, msgs: Vec<ToWorker>) {
        let up = self
            .workers
            .conns
            .iter_mut()
            .find(|(_, c)| matches!(&c.state, State::Up { worker: w, .. } if *w == worker));
        let Some((id, Conn { state: State::Up { session, .. }, .. })) = up else { return };
        let id = *id;
        let sealed: Vec<Vec<u8>> = msgs.iter().filter_map(|m| session.seal(m).ok()).collect();
        sealed.into_iter().for_each(|bytes| self.workers.send(id, bytes));
    }

    fn set_state(&mut self, conn: ConnId, state: State) {
        if let Some(c) = self.workers.conns.get_mut(&conn) {
            c.state = state;
        }
    }

    /// A worker's message after its `Hello`: its load now. Jobs' messages come with sending tasks.
    fn worker_message(&mut self, worker: WorkerId, msg: ToMain, window: &Window, cx: &mut Context<Self>) {
        if let ToMain::Trees { trees, why } = msg {
            let tree = |t: ottospace_link::msg::Tree| Tree {
                alias: t.alias,
                name: t.name,
                branch: t.branch,
                job: t.job.map(|job| job.0),
                busy: t.busy,
                changes: t.changes,
                commits: t.commits,
            };
            let said = Action::TreesSaid { worker, list: Some(trees.into_iter().map(tree).collect()), why };
            return drop(self.dispatch(said, Origin::System, window, cx));
        }
        if let ToMain::Query { job, n, query } = msg {
            return self.worker_asks((worker, job), n, query, window, cx);
        }
        if matches!(msg, ToMain::Evidence { .. } | ToMain::EvidencePart { .. }) {
            let (back, sent) = self.workers.proofs.heard(worker, &msg, |job| self.workers.jobs.task(worker, job));
            if let Some(sent) = sent {
                self.keep_sent(sent, window, cx);
            }
            return self.send_to(worker, back.into_iter().collect());
        }
        if !matches!(msg, ToMain::Vitals(_)) {
            let (next, ended) = self.workers.moves.heard(worker, &msg);
            self.send_to(worker, next.into_iter().collect());
            self.work_ended(ended.into_iter().collect(), window, cx);
            let (next, ended) = self.workers.backs.heard(worker, &msg);
            self.send_to(worker, next.into_iter().collect());
            self.back_ended(ended.into_iter().collect(), window, cx);
            let (next, looked) = self.workers.looks.heard(worker, &msg);
            self.send_to(worker, next.into_iter().collect());
            self.looked(looked.into_iter().collect(), window, cx);
            let back = self.workers.jobs.heard(worker, msg);
            let refused = std::mem::take(&mut self.workers.jobs.unmoved);
            self.work_ended(refused.into_iter().map(|(task, why)| (task, Err(why))).collect(), window, cx);
            return self.send_to(worker, back);
        }
        if let ToMain::Vitals(v) = msg {
            self.workers.jobs.vitals(worker, &v.jobs);
            let vitals = Vitals {
                cpu: v.cpu.min(100),
                cores: v.cores,
                memory: v.memory.min(100),
                ram: Some(v.ram),
                disk: Some(v.disk),
                on_battery: v.on_battery,
                jobs: v.jobs.len().try_into().unwrap_or(u32::MAX),
                at: now_ms(),
            };
            self.dispatch(
                Action::WorkerSaid { worker, said: Said::Vitals(vitals) },
                Origin::Worker(worker),
                window,
                cx,
            );
        }
    }

    /// The pairing's steps: what to send, what the pane shows, the pin to write.
    fn pair_steps(&mut self, conn: ConnId, step: PairingStep, window: &Window, cx: &mut Context<Self>) {
        let mut steps = vec![step];
        while let Some(step) = steps.pop() {
            self.workers.send(conn, step.send);
            match step.notice {
                Some(Notice::Worker { digits, hello }) => {
                    let mut taken: Vec<&str> = self.model.workers.iter().map(|w| w.name.as_str()).collect();
                    let book = self.workers.book.as_ref();
                    let kept = book.iter().flat_map(|b| b.paired.iter().filter(|p| !p.revoked));
                    taken.extend(kept.map(|p| p.name.as_str()));
                    self.workers.digits = Some(digits);
                    let name = core_workers::unique_name(&core_workers::tag_name(&hello.name), &taken);
                    let peer = Peer {
                        name: name.clone(),
                        os: os_of(&hello.os),
                        arch: hello.arch.clone(),
                        policy: hello.policy.clone(),
                    };
                    if let Some(Conn { state: State::Pairing { name: kept, .. }, .. }) =
                        self.workers.conns.get_mut(&conn)
                    {
                        *kept = Some((name, hello));
                    }
                    self.dispatch(
                        Action::MachinesPairing { pair: PairStep::Compare { peer } },
                        Origin::System,
                        window,
                        cx,
                    );
                }
                Some(Notice::Allowed) => {
                    self.dispatch(Action::MachinesPairing { pair: PairStep::Allowed }, Origin::System, window, cx);
                }
                Some(Notice::Commit(pin)) => {
                    let Some(Conn { state: State::Pairing { name: Some((name, hello)), key, .. }, .. }) =
                        self.workers.conns.get_mut(&conn)
                    else {
                        return self.pair_end(Some("The worker said nothing of itself."), window, cx);
                    };
                    *key = Some(pin.peer);
                    // Paired again (its user forgot this Mac): it keeps its name, so its `%` tag.
                    let old = self.workers.book.as_ref().and_then(|b| b.find(&pin.peer)).filter(|p| !p.revoked);
                    let name = old.map_or_else(|| name.clone(), |p| p.name.clone());
                    let paired = Paired {
                        name,
                        os: hello.os.clone(),
                        arch: hello.arch.clone(),
                        pin,
                        revoked: false,
                        host: None,
                    };
                    let Some(book) = self.workers.book.as_mut() else { return };
                    let before = book.paired.clone();
                    book.remove(&paired.pin.peer);
                    book.paired.push(paired);
                    if book.save().is_err() {
                        book.paired = before;
                        return self.pair_end(Some("This Mac could not keep the worker's key."), window, cx);
                    }
                    let (Some(w), Some(Conn { state: State::Pairing { pairing, .. }, .. })) =
                        (self.workers.window.as_mut(), self.workers.conns.get_mut(&conn))
                    else {
                        return;
                    };
                    match pairing.committed(w) {
                        Ok(next) => steps.push(next),
                        Err(e) => return self.pair_end(Some(&pair_failure(e)), window, cx),
                    }
                }
                Some(Notice::Paired) => {
                    let Some(Conn { state: State::Pairing { key: Some(key), .. }, .. }) = self.workers.conns.get(&conn)
                    else {
                        return;
                    };
                    let key = *key;
                    if let Some(book) = self.workers.book.as_mut() {
                        book.activate(&key);
                        let _ = book.save();
                    }
                    let worker = self.workers.book.as_ref().and_then(|b| b.find(&key)).map(|p| restored(p, now_ms()));
                    (self.workers.window, self.workers.held) = (None, None);
                    (self.workers.digits, self.workers.confirmed) = (None, None);
                    if let Some(worker) = worker {
                        let step = PairStep::Paired { worker };
                        self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx);
                    }
                }
                Some(Notice::Main { .. }) | None => {}
            }
        }
    }

    /// A test run's pairing, no worker: `OTTOSPACE_PAIRING` (`waiting`, `compare`, `allowed`,
    /// `failed`) played once the user opened the field, a made-up worker and digits. Pictures each
    /// step (`scripts/shots/machines-pairing`).
    fn play_pairing(&mut self, window: &Window, cx: &mut Context<Self>) {
        let open = matches!(self.model.pairing, Some(core_workers::Pairing::Code { .. }));
        if !open || self.workers.played || std::env::var_os("OTTOSPACE_E2E").is_none() {
            return;
        }
        let Ok(to) = std::env::var("OTTOSPACE_PAIRING") else { return };
        self.workers.played = true;
        let peer = core_workers::Peer {
            name: "atlas".into(),
            os: Os::Windows,
            arch: "x86_64".into(),
            policy: {
                use ottospace_worker_core::policy::{Folder, Policy};
                let folder = |alias: &str, write| Folder {
                    alias: alias.into(),
                    path: format!("C:\\work\\{alias}"),
                    write,
                    bypass: false,
                };
                let folders = vec![folder("app", true), folder("docs", false)];
                Policy { folders, offline_limit: 30 * 60_000, ..Policy::default() }.lines()
            },
        };
        let mut steps = vec![PairStep::Waiting { closes: now_ms() + WINDOW_MS }];
        match to.as_str() {
            "compare" => steps.push(PairStep::Compare { peer }),
            "allowed" => steps.extend([PairStep::Compare { peer }, PairStep::Allowed]),
            "failed" => steps.push(PairStep::Failed { why: "The code ran out: pair again.".into() }),
            _ => {}
        }
        self.workers.digits = Some("482913".into());
        for step in steps {
            self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx);
        }
    }

    /// The user's Enter in the code field: the code parsed, the window opened.
    pub(crate) fn pair_code_enter(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The user's alone, whoever calls (a click, ↵, a socket's sneak).
        if self.input != Origin::User {
            return;
        }
        cx.notify();
        // A typo keeps what was typed, to mend.
        let Ok(code) = PairingCode::parse(&self.workers.code) else {
            let step = PairStep::Mistyped { why: "That code has a typo: check the 21 characters.".into() };
            return drop(self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx));
        };
        // This Mac's key first: a Keychain prompt now, when the user asked, and its refusal said.
        if self.workers.keys.is_none()
            && let Some(home) = config::get().home.clone()
        {
            self.workers.pair_waits = Some(code);
            return self.workers.ask_key(true, move || keys::load(&home, "pair_code"));
        }
        self.pair_open(&code, window, cx);
    }

    /// The code entered and this Mac's key there: the window opened.
    fn pair_open(&mut self, code: &PairingCode, window: &Window, cx: &mut Context<Self>) {
        self.workers.code.clear();
        let now = now_ms();
        (self.workers.window, self.workers.held) = (Some(PairingWindow::open(code, now)), None);
        let step = PairStep::Waiting { closes: now + WINDOW_MS };
        self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx);
    }

    /// This Mac's key came, or was refused: what waited for it goes on, or says why not. One the user
    /// closed meanwhile is dropped.
    fn key_ready(&mut self, loaded: Result<(), String>, window: &Window, cx: &mut Context<Self>) {
        cx.notify();
        let why = loaded.err().map(|e| format!("This Mac's key: {e}"));
        let typing = matches!(self.model.pairing, Some(core_workers::Pairing::Code { .. }));
        if let Some(code) = self.workers.pair_waits.take().filter(|_| typing) {
            match why.clone() {
                None => self.pair_open(&code, window, cx),
                Some(why) => {
                    let step = PairStep::Failed { why };
                    self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx);
                }
            }
        }
        let connecting = self.model.hosts.connecting.as_ref().map(|(id, _)| id);
        if let Some(host) = self.workers.host_waits.take().filter(|host| connecting == Some(&host.id)) {
            match why {
                None => self.host_set_up(host, window, cx),
                Some(why) => self.host_failed(host.id, why, window, cx),
            }
        }
    }

    /// `Effect::WorkerPairConfirm`: the user's Pair, sent.
    pub(crate) fn pair_confirm(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(conn) = self.workers.held else { return };
        let (Some(w), Some(Conn { state: State::Pairing { pairing, .. }, .. })) =
            (self.workers.window.as_mut(), self.workers.conns.get_mut(&conn))
        else {
            return self.pair_end(Some("The worker is gone."), window, cx);
        };
        match pairing.pair(w, now_ms()) {
            Ok(step) => {
                self.workers.confirmed = Some(Instant::now());
                self.pair_steps(conn, step, window, cx)
            }
            Err(e) => self.pair_end(Some(&pair_failure(e)), window, cx),
        }
    }

    /// `Effect::WorkerPairCancel`: rejected, the code burned, the candidate's connection closed.
    pub(crate) fn pair_cancel(&mut self) {
        if let Some(conn) = self.workers.held.take()
            && let (Some(w), Some(Conn { state: State::Pairing { pairing, .. }, .. })) =
                (self.workers.window.as_mut(), self.workers.conns.get_mut(&conn))
        {
            let bytes = pairing.reject(w);
            self.workers.send(conn, bytes);
            self.workers.close_sent(conn);
        }
        if let Some(w) = self.workers.window.as_mut() {
            w.close();
        }
        self.workers.window = None;
        self.workers.code.clear();
        (self.workers.digits, self.workers.confirmed) = (None, None);
    }

    /// The pairing ended without the user: the pane says why.
    fn pair_end(&mut self, why: Option<&str>, window: &Window, cx: &mut Context<Self>) {
        self.pair_cancel();
        if let Some(why) = why {
            let step = PairStep::Failed { why: why.into() };
            self.dispatch(Action::MachinesPairing { pair: step }, Origin::System, window, cx);
        }
    }

    /// The providers' news, and a forward for each machine set up, while the port it leads to is open.
    fn tick_hosts(&mut self, window: &Window, cx: &mut Context<Self>) {
        let paired = self.workers.book.iter().flat_map(|b| b.paired.iter().filter(|p| !p.revoked));
        let providers = &self.model.workers_reach.providers;
        let with = |p: &keys::Paired| {
            let (host, os) = (p.host.as_ref()?, os_of(&p.os));
            Some((host.clone(), hosts::Reach { provider: providers.get(&host.provider)?.clone(), os }))
        };
        let wanted: Vec<_> = paired.filter_map(with).collect();
        match &self.workers.keys {
            // This Mac's own port, never another program's.
            Some(keys) if self.workers.listens(Some(loopback(self.model.workers_reach.port()))) => {
                let (port, main) = (self.model.workers_reach.port(), keys.public());
                self.workers.hosts.keep(&wanted, port, main);
            }
            _ => self.workers.hosts.drop_forwards(),
        }
        // The desktops in panes: started over a link that is up, kept while the pane and the worker are.
        let desktops = self.model.desktop_panes();
        let desktops = desktops.filter_map(|(_, host)| wanted.iter().find(|(id, _)| id == host).cloned()).collect();
        if self.workers.desks.keep(desktops, |host| self.model.host_desktop(host)) {
            cx.notify();
        }
        // A sign-in's code, as its terminal says it, or that it failed.
        let said = self.model.hosts.signing.as_ref().filter(|s| !s.failed).and_then(|s| {
            let text = self.terminals.get(&s.pane)?.text(true);
            let failed = text.lines().any(|l| l.trim_end() == ottospace_core::hosts::NOT_SIGNED_IN);
            let asks = !failed && s.login == Login::GitHub && s.code.is_none();
            let code = asks.then(|| ottospace_core::hosts::device_code(&text)).flatten();
            (failed || code.is_some()).then_some((s.pane, code))
        });
        if let Some((pane, code)) = said {
            self.dispatch(Action::HostSignCode { pane, code }, Origin::System, window, cx);
            cx.notify();
        }
        for news in self.workers.hosts.news() {
            let action = match news {
                hosts::News::Listed(provider, by, result) => Action::HostsSaid { provider, by, result },
                hosts::News::Signed(host, ask, runners, github) => Action::HostSigned { host, ask, runners, github },
                hosts::News::Cloned(host, result) => Action::HostCloned { host, result },
                hosts::News::CloneSaid(host, remote, line) => Action::HostCloneSaid { host, remote, line },
                hosts::News::Vars(ask, result) => Action::HostVarsSaid { ask, result: Some(result) },
                hosts::News::Done(ask, result) => Action::HostDone { ask, result },
                hosts::News::SetUp(host, ssh, news) => {
                    // Given up meanwhile (the flag off, its settings changed): no pin is kept.
                    let now = self.model.workers_reach.providers.get(&host.provider);
                    if now.is_none_or(|p| p.ssh != ssh)
                        || self.model.hosts.connecting.as_ref().is_none_or(|(id, _)| *id != host)
                    {
                        continue;
                    }
                    let step = match news {
                        hosts::SetUp::At(stage) => Step::At(stage),
                        hosts::SetUp::Failed(why) => Step::Failed { why },
                        hosts::SetUp::Joined(joined) => match self.host_joined(*joined) {
                            Ok(worker) => Step::Joined { worker },
                            Err(why) => Step::Failed { why },
                        },
                    };
                    Action::HostStepped { host, step }
                }
            };
            self.dispatch(action, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// `Effect::HostVars`: a value goes from the clipboard or the file straight to the machine, once it reads
    /// as `NAME=value` lines: what else was copied never leaves this Mac.
    pub(crate) fn host_vars(&mut self, of: (HostId, u64), does: VarsDo, window: &Window, cx: &mut Context<Self>) {
        let does = match does {
            VarsDo::List => Ok(hosts::Vars::List),
            VarsDo::Remove(name) => match variables::refused(&name) {
                None => Ok(hosts::Vars::Remove(name)),
                Some(why) => Err(why),
            },
            VarsDo::Paste => match self.clipboard.text(cx) {
                Some(text) => env_text(&text),
                None => Err("The clipboard has no text".into()),
            },
            VarsDo::Import => return self.host_vars_file(of, window, cx),
        };
        self.host_vars_go(of, does, window, cx);
    }

    /// How the machine set up as a worker is reached. `None`: its provider is gone, or its worker.
    pub(crate) fn host_reach(&self, host: &HostId) -> Option<hosts::Reach> {
        let provider = self.model.workers_reach.providers.get(&host.provider)?.clone();
        Some(hosts::Reach { provider, os: self.model.host_worker(host)?.os })
    }

    fn host_vars_go(
        &mut self,
        (host, ask): (HostId, u64),
        does: Result<hosts::Vars, String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let reach = self.host_reach(&host);
        match does.and_then(|does| Ok((does, reach.ok_or("Its provider is gone")?))) {
            Ok((does, reach)) => self.workers.hosts.variables(host, ask, does, reach),
            Err(why) => {
                self.dispatch(Action::HostVarsSaid { ask, result: Some(Err(why)) }, Origin::System, window, cx);
            }
        }
    }

    /// The system's file picker. Not in a test run: nothing could answer the panel.
    fn host_vars_file(&mut self, of: (HostId, u64), window: &Window, cx: &mut Context<Self>) {
        let options =
            gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Import".into()) };
        let chosen = std::env::var_os("OTTOSPACE_E2E").is_none().then(|| cx.prompt_for_paths(options));
        cx.spawn_in(window, async move |this, cx| {
            let path = match chosen {
                Some(chosen) => {
                    chosen.await.ok().and_then(Result::ok).flatten().and_then(|paths| paths.into_iter().next())
                }
                None => None,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                // Closed, or the machine changed, while the panel was up: nothing is sent.
                let path = path.filter(|_| this.model.hosts.vars.as_ref().is_some_and(|v| v.ask == of.1));
                match path {
                    Some(path) => this.host_vars_go(of, env_file(&path), window, cx),
                    None => {
                        this.dispatch(Action::HostVarsSaid { ask: of.1, result: None }, Origin::System, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// A machine's worker pinned here, as it pinned this Mac over SSH: a name of its own, or, set up
    /// again, the one it had. Another worker this machine was (made anew) goes.
    fn host_joined(&mut self, joined: hosts::Joined) -> Result<Worker, String> {
        let now = now_ms();
        let book = self.workers.book.as_mut().ok_or("the paired workers were not read")?;
        let old = book.find(&joined.key).filter(|p| !p.revoked).map(|p| p.name.clone());
        // The name of the worker it was (another key) is free: the core removes that one.
        let id = Some(&joined.host.id);
        let others = book.paired.iter().filter(|p| !p.revoked && p.host.as_ref() != id);
        let mut taken: Vec<&str> = others.map(|p| p.name.as_str()).collect();
        taken.extend(self.model.workers.iter().filter(|w| w.host.as_ref() != id).map(|w| w.name.as_str()));
        let name = old.unwrap_or_else(|| core_workers::unique_name(&core_workers::tag_name(&joined.host.name), &taken));
        let pin = Pin { peer: joined.key, pairing: joined.pairing, state: PinState::Active, written: now };
        let host = Some(joined.host.id);
        let paired = Paired { name, os: joined.os, arch: joined.arch, pin, revoked: false, host };
        let before = book.paired.clone();
        book.remove(&joined.key);
        let worker = restored(&paired, now);
        book.paired.push(paired);
        if book.save().is_err() {
            book.paired = before;
            return Err("this Mac could not keep the worker's key".into());
        }
        Ok(worker)
    }

    /// `Effect::HostConnect`: this Mac's key first (a Keychain prompt now, when the user asked), then
    /// the machine set up over SSH.
    pub(crate) fn host_connect(&mut self, host: Host, window: &Window, cx: &mut Context<Self>) {
        if self.workers.keys.is_some() {
            return self.host_set_up(host, window, cx);
        }
        let Some(home) = config::get().home.clone() else {
            return self.host_failed(host.id, "This Mac's key: no home folder".into(), window, cx);
        };
        self.workers.host_waits = Some(host);
        self.workers.ask_key(true, move || keys::load(&home, "host_setup"));
    }

    /// The machine set up over SSH, this Mac's key there.
    fn host_set_up(&mut self, host: Host, window: &Window, cx: &mut Context<Self>) {
        let main = self.workers.keys.as_ref().map(Keypair::public);
        let provider = self.model.workers_reach.providers.get(&host.id.provider).cloned();
        match main.zip(provider) {
            Some((main, provider)) => {
                self.workers.hosts.connect(hosts::Setup { host, provider, main, name: this_mac() })
            }
            None => self.host_failed(host.id, "Its provider is gone".into(), window, cx),
        }
    }

    fn host_failed(&mut self, host: HostId, why: String, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::HostStepped { host, step: Step::Failed { why } }, Origin::System, window, cx);
    }

    /// `Effect::HostSignIn`: the sign-in there, in a terminal of the user's.
    pub(crate) fn sign_in_terminal(
        &self,
        host: &HostId,
        login: Login,
        vars: &[(&str, String)],
    ) -> std::io::Result<crate::Terminal> {
        let login_as;
        let there = match login {
            Login::Runner(runner) => {
                login_as = format!("login {}", runner.spec().terminal.program);
                there::There::Worker(&login_as)
            }
            Login::GitHub => there::There::SignInGitHub,
        };
        self.host_terminal(host, &there, ottospace_core::hosts::NOT_SIGNED_IN, vars)
    }

    /// `Effect::HostShell`: a login shell there.
    pub(crate) fn shell_terminal(&self, host: &HostId, vars: &[(&str, String)]) -> std::io::Result<crate::Terminal> {
        self.host_terminal(host, &there::There::Shell, ottospace_core::hosts::SHELL_ENDED, vars)
    }

    /// A terminal at `there` on `host`; ended by an error, `ended` is said under its words, which stay to be read.
    fn host_terminal(
        &self,
        host: &HostId,
        there: &there::There,
        ended: &str,
        vars: &[(&str, String)],
    ) -> std::io::Result<crate::Terminal> {
        // The program's folder first on the login shell's `PATH`; each word a parameter.
        const RUN: &str = r#"export PATH="$1:$PATH"; no="$2"; shift 2; "$@" || { echo; echo "$no"; read -r _; }"#;
        let reach = self.host_reach(host).ok_or_else(|| "its provider is gone".to_string());
        let argv = reach.and_then(|reach| hosts::terminal(&reach, host, there));
        let failed = |why: String| ["/bin", "/bin/sh", "-c", r#"echo "$0"; exit 1"#, &why].map(String::from).to_vec();
        let mut argv = argv.unwrap_or_else(failed);
        argv.insert(1, ended.into());
        crate::Terminal::run(RUN, argv, vars, None).map(crate::Terminal::elsewhere)
    }

    /// `Effect::WorkerForget`: revoked now if connected, else at its next connection.
    pub(crate) fn forget_worker(&mut self, worker: WorkerId) {
        self.workers.jobs.forget(worker);
        let Some(book) = self.workers.book.as_mut() else { return };
        let Some(key) = book.paired.iter().find(|p| worker_id(&p.pin.peer) == worker).map(|p| p.pin.peer) else {
            return;
        };
        book.paired.iter_mut().filter(|p| p.pin.peer == key).for_each(|p| p.revoked = true);
        let up = self.workers.conns.iter_mut().find(|(_, c)| matches!(&c.state, State::Up { key: k, .. } if *k == key));
        let told = match up {
            Some((id, Conn { state: State::Up { session, .. }, .. })) => {
                Some((*id, session.seal(&ToWorker::Revoke).ok()))
            }
            _ => None,
        };
        if let Some((id, revoke)) = told {
            if let Some(bytes) = revoke {
                self.workers.send(id, bytes);
                if let Some(b) = self.workers.book.as_mut() {
                    b.remove(&key);
                }
            }
            self.workers.close_sent(id);
        }
        if let Some(book) = &self.workers.book {
            let _ = book.save();
        }
    }

    /// A connection that broke a rule or a handshake: closed, its source backed off.
    fn failed(&mut self, conn: ConnId, window: &Window, cx: &mut Context<Self>) {
        self.workers.gate.failed(conn, now_ms());
        self.closed(conn, window, cx);
    }

    /// A worker's link gone quiet: lost since it last spoke. Pairing waits on its users: not dropped.
    fn quiet(&mut self, conn: ConnId, heard: u64, window: &Window, cx: &mut Context<Self>) {
        let Some(&Conn { state: State::Up { worker, .. }, .. }) = self.workers.conns.get(&conn) else { return };
        self.workers.close(conn);
        self.worker_lost(worker, heard, window, cx);
    }

    fn closed(&mut self, conn: ConnId, window: &Window, cx: &mut Context<Self>) {
        let Some(gone) = self.workers.close(conn) else { return };
        match gone.state {
            State::Up { worker, .. } => {
                self.worker_lost(worker, now_ms(), window, cx);
            }
            State::Pairing { .. } if self.workers.held == Some(conn) => {
                self.workers.held = None;
                let paired = matches!(self.model.pairing, None | Some(core_workers::Pairing::Failed { .. }));
                if !paired {
                    self.pair_end(Some("The worker left the pairing."), window, cx);
                }
            }
            _ => {}
        }
    }

    /// The code field's keys (the user's alone, while the Machines section has the keyboard):
    /// Crockford characters, ⌫, ↵ to pair, Esc to cancel, ⌘V its pasted text. True: taken.
    /// The pairing dialog has the keyboard: Machines shows in list mode (not a pane's keys), no
    /// key reference over it. Drawn only then (sneak mode labels it; its keys are sneak's).
    pub(crate) fn pairing_has_keys(&self) -> bool {
        let m = &self.model;
        m.sidebar() == Some(ottospace_core::Section::Machines) && m.list.is_some() && !m.keys
    }

    /// What a key gives is in front of the user (`Model::keys_seen`), while a window of ours is active. A test's never is.
    pub(crate) fn keys_seen(&mut self, active: bool) {
        let front = active || std::env::var_os("OTTOSPACE_E2E").is_some();
        self.model.keys_seen(front.then(crate::loop_ms));
    }

    /// The dialog takes the user's keys: nothing over it, nor a field of theirs in a pane beside it.
    fn pairing_takes_keys(&self) -> bool {
        self.pairing_has_keys() && self.model.mode() == ottospace_core::model::Mode::List && !self.model.ask_covered()
    }

    /// ⌘↵ over the digits: Pair, once the worker allowed it (`pair_key`). True: taken, as it is while they show
    /// with nothing over them.
    pub(crate) fn pair_confirm_key(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let compares = matches!(self.model.pairing, Some(core_workers::Pairing::Compare { .. }));
        if !compares || !self.pairing_takes_keys() {
            return false;
        }
        if self.input == Origin::User && self.model.pair_key(crate::loop_ms()) {
            drop(self.dispatch(Action::MachinesPairConfirm, Origin::User, window, cx));
            cx.notify();
        }
        true
    }

    pub(crate) fn pair_code_key(
        &mut self,
        key: &str,
        ch: Option<&str>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let typing = matches!(self.model.pairing, Some(core_workers::Pairing::Code { .. }));
        if self.model.pairing.is_none() || self.input != Origin::User || !self.pairing_takes_keys() {
            return false;
        }
        // Pair pressed, both saving the key: esc cancels nothing (it would leave it paired).
        if matches!(self.model.pairing, Some(core_workers::Pairing::Confirmed { .. })) {
            return key == "escape" || key == "enter";
        }
        // Past the field: esc cancels (Doesn't match), ↵ only pairs again after a failure; Pair is ⌘↵
        // (`pair_confirm_key`), never ↵ alone.
        if !typing {
            let failed = matches!(self.model.pairing, Some(core_workers::Pairing::Failed { .. }));
            match key {
                "escape" => drop(self.dispatch(Action::MachinesPairCancel, Origin::User, window, cx)),
                "enter" if failed => drop(self.dispatch(Action::MachinesPair, Origin::User, window, cx)),
                "enter" => {}
                _ => return false,
            }
            cx.notify();
            return true;
        }
        // Entered, waiting for this Mac's key: the code stays as it was; esc still cancels.
        if self.workers.pair_waits.is_some() && key != "escape" {
            return true;
        }
        let pasted = (key == "paste").then(|| cx.read_from_clipboard().and_then(|item| item.text())).flatten();
        // A paste is the whole code: it replaces what was typed (a typo kept).
        if pasted.is_some() {
            self.workers.code.clear();
        }
        let ch = pasted.as_deref().or(ch);
        match key {
            "enter" => self.pair_code_enter(window, cx),
            "escape" => drop(self.dispatch(Action::MachinesPairCancel, Origin::User, window, cx)),
            "backspace" => drop(self.workers.code.pop()),
            _ => {
                let typed = ch.unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric());
                // The code's 21 at most (the boxes show no more): what is past it is a mistake anyway.
                for c in typed.take(ottospace_link::code::LEN.saturating_sub(self.workers.code.len())) {
                    self.workers.code.push(c.to_ascii_uppercase());
                }
            }
        }
        cx.notify();
        true
    }

    /// The Machines pane in the state: whether it listens, its networks (each interface's name,
    /// kind, whether up and checked) and whether one checked is up (`reachable`), the pairing's
    /// step, each worker's `%` tag name and state. Never an address, the code or the digits.
    pub(crate) fn machines_state(&self) -> serde_json::Value {
        use core_workers::Pairing;
        let pairing = self.model.pairing.as_ref().map(|p| match p {
            Pairing::Code { error } => {
                if error.is_some() && self.workers.pair_waits.is_none() {
                    "mistyped"
                } else {
                    "code"
                }
            }
            Pairing::Waiting { .. } => "waiting",
            Pairing::Compare { allowed: false, .. } => "compare",
            Pairing::Compare { allowed: true, .. } => "allowed",
            Pairing::Confirmed { .. } => "confirmed",
            Pairing::Failed { .. } => "failed",
        });
        let now = now_ms();
        let workers: Vec<serde_json::Value> = (self.model.workers.iter())
            .map(|w| {
                let tasks = self.model.worker_tasks(w.id).len();
                let run_here: Vec<u32> =
                    self.model.worker_tasks(w.id).iter().map(|t| t.id).filter(|id| self.model.run_here(*id)).collect();
                // Its load while up only: the last reading is stale once its link is lost.
                let up = w.vitals.as_ref().filter(|_| w.link == WorkerLink::Up);
                serde_json::json!({
                    "name": w.name,
                    "state": crate::machines::state_word(w, now),
                    "cpu": up.map(|v| v.cpu),
                    "cores": up.map(|v| crate::status_bar::heats(&v.cores)),
                    "memory": up.map(|v| v.memory),
                    "ram": up.and_then(|v| v.ram).map(|(used, total)| serde_json::json!({"used": used, "total": total})),
                    "disk": up.and_then(|v| v.disk).map(|(free, total)| serde_json::json!({"free": free, "total": total})),
                    "lease_left": w.lease_left(now),
                    "open": self.model.machines_open.contains(&w.id),
                    "tasks": tasks,
                    "counts": self.model.machine_counts(w.id),
                    "worktrees": self.trees_state(w.id),
                    "run_here": run_here,
                })
            })
            .collect();
        let chosen = &self.model.workers_reach.interfaces;
        let networks: Vec<serde_json::Value> = (nics_listed(self.workers.nics(), chosen).iter())
            .map(|n| serde_json::json!({"name": n.name, "kind": n.kind, "up": n.ip.is_some(), "on": chosen.contains(&n.name)}))
            .collect();
        serde_json::json!({
            "listening": !self.workers.listening.is_empty(),
            "networks": networks,
            "reachable": !self.workers.reach(&self.model.workers_reach).is_empty(),
            "pairing": pairing,
            "hosts": self.hosts_state(),
            "typed": self.workers.code.len(),
            "workers": workers,
        })
    }
}

impl Workspace {
    /// A worker's worktrees in the state, once its row was opened.
    fn trees_state(&self, worker: WorkerId) -> serde_json::Value {
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let Some(trees) = self.model.trees.get(&worker).filter(|_| test) else { return serde_json::Value::Null };
        let row = |t: &Tree| {
            serde_json::json!({ "repo": t.alias, "name": t.name, "branch": t.branch, "changes": t.changes,
                "commits": t.commits, "says": self.model.tree_words(worker, t),
                "task": self.model.tree_task(worker, t).map(|t| t.id) })
        };
        serde_json::json!({ "list": trees.list.as_ref().map(|l| l.iter().map(row).collect::<Vec<_>>()),
            "reading": trees.reading, "why": trees.why })
    }

    /// The providers' machines in the state, a test run's alone: their names are the user's.
    fn hosts_state(&self) -> serde_json::Value {
        let providers = &self.model.workers_reach.providers;
        if std::env::var_os("OTTOSPACE_E2E").is_none() || providers.is_empty() {
            return serde_json::Value::Null;
        }
        let h = &self.model.hosts;
        let row = |a: &Host| {
            let worker = self.model.host_worker(&a.id).map(|w| w.name.clone());
            let signed = h.signed.get(&a.id).cloned().unwrap_or_default();
            let github = signed.github.filter(|gh| *gh != Gh::Absent).map(|gh| gh == Gh::In);
            serde_json::json!({ "name": a.name, "ready": a.ready, "worker": worker, "signed_in": signed.runners.get(&RunnerId::Claude),
                "codex": signed.runners.get(&RunnerId::Codex), "github": github })
        };
        let provider = |(key, provider): (&String, &Provider)| {
            let of = h.of.get(key).cloned().unwrap_or_default();
            let list: Option<Vec<_>> = of.list.map(|list| list.iter().map(row).collect());
            serde_json::json!({ "name": provider.title(key), "list": list, "reading": of.reading, "making": h.making.contains(key),
                    "unmade": h.unmade.get(key), "why": of.why })
        };
        serde_json::json!({
            "providers": providers.iter().map(provider).collect::<Vec<_>>(),
            "asked": h.asked.as_ref().map(|ask| match ask {
                Ask::Connect(_) => "connect",
                Ask::Create(_) => "create",
                Ask::Delete(_) => "delete",
                Ask::Access(..) => "access",
                Ask::Editor(_) => "editor",
                Ask::Remove(_) => "remove",
                Ask::Tree(..) => "tree",
            }),
            "deleting": h.deleting.is_some(),
            "opening": h.opening.is_some(),
            // Whether its code is known, never the code.
            "signing": h.signing.as_ref().map(|s| s.code.is_some()),
            "connecting": h.connecting.as_ref().map(|(_, stage)| stage.words()),
            "cloning": h.cloning.as_ref().and_then(|id| self.model.host_known(id)).map(|a| a.name),
            "clone_said": [h.clone_said.command, h.clone_said.line],
            "clones": h.clones.iter().map(|r| r.slug()).collect::<Vec<_>>(),
            "failed": h.failed.as_ref().map(|(_, why)| why),
            // Names alone: no value is ever here.
            "vars": h.vars.as_ref().map(|v| serde_json::json!({ "names": v.names, "busy": v.busy, "why": v.why })),
            // Each desktop's pane: whether its page is up, or why not. Never its address: its secret is in it.
            "desktops": self.model.desktop_panes().map(|(_, host)| match self.workers.desks.shown(host) {
                Some(desktop::Shown::Up(_)) => "up".to_string(),
                Some(desktop::Shown::Opening(why)) => why.unwrap_or_else(|| "opening".into()),
                None => "not connected".into(),
            }).collect::<Vec<_>>(),
            "unclonable": h.unclonable.as_ref().map(|(_, why)| why),
            "cloned": h.cloned.as_ref().map(|(_, names)| names),
        })
    }
}

/// What `text` sets, if it is `NAME=value` lines: no comment or replaced value leaves this Mac. Why not never
/// quotes it.
fn env_text(text: &str) -> Result<hosts::Vars, String> {
    match variables::parse(text) {
        _ if text.len() > variables::TEXT_MOST => Err("Not set: it is too long".into()),
        Ok(found) if found.is_empty() => Err("No NAME=value line in it".into()),
        Ok(found) => Ok(hosts::Vars::Set(found)),
        Err(why) => Err(format!("Not set: {why}")),
    }
}

/// A `.env` file's, a link to one followed.
fn env_file(path: &std::path::Path) -> Result<hosts::Vars, String> {
    let read = |path: std::path::PathBuf| crate::collect::read_plain(&path, variables::TEXT_MOST as u64);
    let bytes = path.canonicalize().ok().and_then(read).ok_or("Not set: the file is too large, or cannot be read")?;
    env_text(&String::from_utf8(bytes).map_err(|_| "Not set: the file is not text")?)
}

/// Where a machine's forward leads.
pub(crate) fn loopback(port: u16) -> SocketAddr {
    (std::net::Ipv4Addr::LOCALHOST, port).into()
}

/// A kept worker as the core lists it: its link not up yet.
fn restored(p: &Paired, now: u64) -> Worker {
    Worker {
        id: worker_id(&p.pin.peer),
        name: p.name.clone(),
        os: os_of(&p.os),
        arch: p.arch.clone(),
        link: WorkerLink::New { since: now },
        runners: Vec::new(),
        aliases: Vec::new(),
        folders: 0,
        policy_rev: 0,
        vitals: None,
        offline_limit: 0,
        moves: false,
        limits: false,
        gives: false,
        access: Default::default(),
        levels: false,
        raises: None,
        host: p.host.clone(),
    }
}

/// What each runner does there unasked, as its hello says. `full`: an older worker's one word, for the one runner it runs.
fn access_said(said: &std::collections::BTreeMap<String, String>, full: bool) -> AccessMap {
    if said.is_empty() && full {
        return AccessMap::from([(RunnerId::Claude, Access::Full)]);
    }
    said.iter().filter_map(|(name, access)| Some((RunnerId::named(name)?, Access::named(access)?))).collect()
}

/// What the pane says of a pairing that failed.
fn pair_failure(e: ottospace_link::Error) -> String {
    use ottospace_link::Error;
    match e {
        Error::Rejected => "The worker's user rejected it.".into(),
        Error::Expired => "The code ran out: pair again.".into(),
        Error::Noise => "The worker's code is not the one typed here.".into(),
        Error::HashMismatch => "The two sides saw different handshakes: pair again.".into(),
        _ => "The pairing failed: pair again.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_set_is_sent_of_a_text_or_a_linked_file() {
        let set = |of| match of {
            Ok(hosts::Vars::Set(all)) => variables::write(&all),
            Err(why) => why,
            Ok(_) => unreachable!(),
        };
        assert_eq!(set(env_text("# TOKEN=old\nA=1\nA=2")), "A=\"2\"\n");
        assert_eq!(set(env_text("# none")), "No NAME=value line in it");
        assert!(set(env_text(&"#".repeat(variables::TEXT_MOST + 1))).ends_with("too long"));
        let dir = std::env::temp_dir().join(format!("ottospace-env-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, link) = (dir.join("app.env"), dir.join(".env"));
        std::fs::write(&file, "B=3\n").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let found = (set(env_file(&link)), set(env_file(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.0, "B=\"3\"\n");
        assert!(found.1.contains("cannot be read"), "a folder");
    }

    #[test]
    fn the_key_is_loaded_once_and_a_refusal_waits_for_the_user_or_the_retry() {
        assert!(key_due(false, None, false));
        assert!(!key_due(true, None, true));
        let refused = Some(Instant::now());
        assert!(!key_due(false, refused, false));
        assert!(key_due(false, refused, true));
        let old = Instant::now().checked_sub(KEY_RETRY);
        assert!(old.is_none() || key_due(false, old, false));
    }

    /// A key load as slow as a Keychain prompt never holds the caller; asked again it is still one
    /// load; the port opens once the key is there.
    #[test]
    fn a_slow_key_load_holds_nothing_and_runs_once() {
        let code = PairingCode::from_random([1; 13]);
        let mut link = Link { window: Some(PairingWindow::open(&code, 0)), ..Link::default() };
        let (answer, prompt) = channel::<Result<Keypair, String>>();
        link.ask_key(false, move || prompt.recv().unwrap());
        // Were it run here, this would wait for ever.
        assert!(link.key_loaded().is_none() && !link.wanted());
        link.ask_key(true, || panic!("a second load"));
        answer.send(Ok(Keypair::from_private([7; 32]))).unwrap();
        assert_eq!(ended(&mut link), Ok(()));
        assert!(link.wanted());
        link.ask_key(true, || panic!("loaded already"));
        assert!(link.key_load.is_none());
    }

    #[test]
    fn a_refused_key_load_says_why_and_the_user_may_ask_again() {
        let mut link = Link::default();
        link.ask_key(false, || Err("denied".into()));
        assert_eq!(ended(&mut link), Err("denied".into()));
        link.ask_key(false, || panic!("before KEY_RETRY"));
        assert!(link.key_load.is_none());
        link.ask_key(true, || Ok(Keypair::from_private([7; 32])));
        assert_eq!(ended(&mut link), Ok(()));
    }

    fn ended(link: &mut Link) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if let Some(loaded) = link.key_loaded() {
                return loaded;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the load never ended");
    }

    #[test]
    fn workers_reach_loopback_and_each_checked_interface_that_is_up() {
        let nic = |name: &str, ip: Option<[u8; 4]>| Nic { name: name.into(), ip: ip.map(Ipv4Addr::from), kind: None };
        let up = [nic("en0", Some([192, 168, 1, 20])), nic("utun4", Some([100, 101, 1, 2]))];
        let chosen = ["utun4".to_string(), "en5".to_string()];
        let addrs: Vec<String> = reach_addrs(7879, &chosen, &up).iter().map(ToString::to_string).collect();
        assert_eq!(addrs, ["127.0.0.1:7879", "100.101.1.2:7879"], "en5 is down: no address");
        assert_eq!(nics_listed(&up, &chosen).last(), Some(&nic("en5", None)), "checked but down: listed");
        // Every address of a checked interface is bound; its row shows the one not link-local.
        let two = [nic("en0", Some([169, 254, 1, 2])), nic("en0", Some([192, 168, 1, 20]))];
        assert_eq!(reach_addrs(7879, &["en0".into()], &two).len(), 3);
        assert_eq!(nics_listed(&two, &[]), [nic("en0", Some([192, 168, 1, 20]))]);
        let text = "Hardware Port: Wi-Fi\nDevice: en0\nEthernet Address: x\n\nHardware Port: Thunderbolt Bridge\nDevice: bridge0\n";
        let ports = hardware_ports_of(text);
        assert_eq!((ports["en0"].as_str(), ports["bridge0"].as_str(), ports.len()), ("Wi-Fi", "Thunderbolt Bridge", 2));
    }

    #[test]
    fn a_silent_peer_is_quiet_not_closed_and_any_byte_is_heard() {
        let listener = TcpListener::bind(loopback(0)).unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let (tx, rx) = sync_channel(NEWS);
        let before = now_ms();
        let _out = spawn_conn(1, &stream, Duration::from_millis(50), tx).unwrap();
        let next = || rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let In::Quiet(1, first) = next() else { panic!("not quiet") };
        assert!(first >= before && first < now_ms(), "since it last spoke, not since it was missed");
        peer.write_all(b"a").unwrap();
        let heard = std::iter::repeat_with(next).find(|n| !matches!(n, In::Quiet(..)));
        assert!(matches!(heard, Some(In::Bytes(1, b)) if b == b"a"));
        drop(peer);
        let ended = std::iter::repeat_with(next).find(|n| !matches!(n, In::Quiet(..)));
        assert!(matches!(ended, Some(In::Closed(1))));
    }

    #[test]
    fn without_this_macs_key_the_port_stays_closed() {
        let code = PairingCode::from_random([1; 13]);
        let mut link = Link { window: Some(PairingWindow::open(&code, 0)), ..Link::default() };
        assert!(link.window.is_some());
        assert!(!link.wanted());
        link.keys = Some(Keypair::from_private([7; 32]));
        assert!(link.wanted());
    }
}
