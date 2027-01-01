//! `ottospace-worker run`: dials every paired main with `IK` (plan §4) and runs their jobs. One
//! loop owns the state; threads only carry bytes in (a dialer and reader per main, the control
//! socket). Every decision is `ottospace-worker-core`'s: the policy, the journal's table, leases,
//! approvals. Jobs outlive a connection until their lease runs out.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_agents::attach::{Attach, Call, Tools};
use ottospace_agents::driver::{Driver, lock};
use ottospace_agents::{self as agents, Input, Process};
use ottospace_core::activity::Station;
use ottospace_core::paths::inside;
use ottospace_core::runner::RunnerId;
use ottospace_core::workers::{Access, HOME_ALIAS};
use ottospace_link::frame::Decoder;
use ottospace_link::msg::{self, Hello, JobId, Rejection, Ticket, ToMain, ToWorker};
use ottospace_link::pairing::PinState;
use ottospace_link::reconnect::{Dial, Welcomed};
use ottospace_link::{Key, Keypair, Session};
use ottospace_moves::disk::disk;
use ottospace_moves::land::{self, Incoming};
use ottospace_moves::take::{self, Snapshot};
use ottospace_worker_core::Origin;
use ottospace_worker_core::approvals::{self, Approvals, Pending, Who};
use ottospace_worker_core::jobs::{Bind, Job, Jobs, Record, Spec, Start, State};
use ottospace_worker_core::lease::{Due, Lease};
use ottospace_worker_core::policy::{Decision, Host, Policy, Request, Tool, Why, hex};

use crate::attach::{self, Sending};
use crate::control::{self, Reply, Req};
use crate::convert::{self, Carried};
#[cfg(unix)]
use crate::guard::LIFELINE;
use crate::home::{self, Home};
use crate::journal::Journal;
use crate::keys::Store;
use crate::load::{self, Load};
use crate::moves::{Making, Move, Stage};
use crate::paths;
use crate::pictures::Pictures;
use crate::query::Queries;
use crate::signin;
#[cfg(unix)]
use crate::tree::{self, Procs};
use crate::variables;
use ottospace_worker_core::control::{JobRow, MainRow, State as Shown};

/// Events a job keeps for a main that has not acked them.
const RING: usize = 4096;
const TICK: Duration = Duration::from_millis(25);
const VITALS: Duration = Duration::from_secs(5);
/// The most reads of other apps' windows at once, all jobs'.
const SEEING: usize = 4;
/// How long a write to a main may block before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// The most of a request the main is asked to approve: it sees all it approves.
const SHOWN_MAX: usize = 32 * 1024;
/// Dials in a row a main ends at message 1 before the worker says "pair again": a restarting main
/// may end one or two; five (~8 s of back-off) is a main that no longer knows this key.
const REFUSALS: u32 = 5;

const READ_ONLY: &str = "that folder is read only there";
const MOVING: &str = "another task is moving there: try again";
const NO_REPOSITORY: &str = "it works in the home folder there, not in a repository: only one's work moves";

/// Whether a main's list of commits is one.
fn offerable(commits: &[String]) -> bool {
    commits.len() <= msg::MAX_OFFER && commits.iter().all(|id| ottospace_core::review::commit_id(id))
}

/// The folder of the worktree `name` in the shared `path`, as `Job::cwd` says it.
fn tree_at(path: &str, name: &str) -> String {
    let at = land::rel(name).split('/').fold(PathBuf::from(path), |at, part| at.join(part));
    at.to_string_lossy().into_owned()
}

/// A landed worktree no job began in, taken away. On a thread: git may take a while.
fn discard(path: String, dir: String) {
    let _ = std::thread::Builder::new().spawn(move || land::discard(Path::new(&path), &dir));
}

/// The signal a stopped job is said to end by: none on Windows, which has no signals.
#[cfg(unix)]
const KILLED: Option<i32> = Some(libc::SIGKILL);
#[cfg(windows)]
const KILLED: Option<i32> = None;

/// The lifeline's read end, put on each guard's fd 3 (`guard.rs`). Windows needs none: a job's
/// Job Object closes with the worker, and `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` ends its tree.
#[cfg(unix)]
type Lifeline = i32;
#[cfg(windows)]
type Lifeline = ();

/// What the threads hand the loop.
pub(crate) enum In {
    /// A job's read of other apps' windows ended; `rev`: the policy it was let under.
    Seen {
        main: Key,
        job: JobId,
        call: agents::apps::Call,
        rev: u64,
        said: Result<(agents::apps::Said, Option<crate::apps::Marks>), String>,
        /// It acted: its answer is given whatever changed since, as it may be done.
        acted: bool,
    },
    Up {
        main: Key,
        link: u64,
        /// The policy revision its `Hello` said, and the pairing it dialed under.
        rev: u64,
        pairing: Key,
        session: Session,
        stream: TcpStream,
        frames: Vec<Vec<u8>>,
    },
    Frame {
        main: Key,
        link: u64,
        frame: Vec<u8>,
    },
    Down {
        main: Key,
        link: u64,
    },
    /// The main has another pairing than `pairing` (or it lapsed): discard that pin, if still ours.
    RePair {
        main: Key,
        pairing: Key,
    },
    Control(Req, Sender<Reply>),
    /// Which of move `n`'s commits are here.
    Has {
        main: Key,
        n: u64,
        found: Result<Vec<String>, String>,
    },
    /// A new task's own worktree is made in `path`, the shared folder, or why not.
    Made {
        main: Key,
        job: JobId,
        n: u64,
        path: String,
        dir: Result<String, String>,
    },
    /// Move `n`'s work landed (its folder, from `path`, the shared one), or not.
    Landed {
        main: Key,
        n: u64,
        path: String,
        dir: Result<String, String>,
    },
    /// Move `n`'s work taken from its worktree, its pack and how many commits that is, or why not. `base`: a look's.
    Taken {
        main: Key,
        n: u64,
        work: Result<(Snapshot, Vec<u8>, usize), String>,
        base: Option<String>,
    },
    /// The worktrees in each shared folder (alias, path), and why the one asked to go stayed.
    Trees {
        main: Key,
        found: Vec<(String, String, land::Found)>,
        why: Option<String>,
    },
}

/// What dialers read: the key, each main's pin and address, the hello to send.
struct Shared {
    keys: Keypair,
    mains: BTreeMap<Key, home::Main>,
    hello: Hello,
    /// The one in force: whose main may raise a job (`Hello.raises`).
    policy: Policy,
    /// Mains that refused `REFUSALS` dials in a row (`Failed::Refused`), with the pairing they
    /// refused: shown "pair again" while it is still theirs.
    refused: BTreeMap<Key, Key>,
    /// The mains a `dial` thread is for: one each, so a main paired again is never dialed twice.
    dialing: BTreeSet<Key>,
}

struct Conn {
    link: u64,
    session: Session,
    stream: TcpStream,
    /// It asked for usage limits: it knows `ToMain::Limits`.
    limits: bool,
    /// It said it takes evidence.
    evidence: bool,
    /// It said it answers `Query`.
    queries: bool,
    /// It said it keeps notes on this machine.
    notes: bool,
    /// The user's images, until their message.
    pictures: Pictures,
}

/// A job the worker knows this run: running (`driver`), or ended and not yet acked.
struct Live {
    driver: Option<Driver>,
    lease: Lease,
    ring: VecDeque<(u64, msg::Event)>,
    seq: u64,
    acked: u64,
    /// The link's tickets: the runner's own, and what the main was sent.
    tickets: BTreeMap<Ticket, (agents::Ticket, msg::Pending)>,
    last_text: String,
    /// Its agent is in a turn, as its events say.
    turn: bool,
    exit: Option<(Option<i32>, Option<i32>)>,
    /// Its usage windows as last said, for a main that asks later.
    limits: Vec<msg::Window>,
    /// What its last read of each other app's window numbered.
    marks: BTreeMap<u64, Vec<crate::apps::Mark>>,
    /// Acts in other apps allowed and not done yet: each is done once.
    allowed: Vec<agents::apps::Act>,
}

impl Live {
    fn new(driver: Option<Driver>, now: u64) -> Self {
        Self {
            driver,
            lease: Lease::new(now),
            ring: VecDeque::new(),
            seq: 0,
            acked: 0,
            tickets: BTreeMap::new(),
            last_text: String::new(),
            turn: false,
            exit: None,
            limits: Vec::new(),
            marks: BTreeMap::new(),
            allowed: Vec::new(),
        }
    }
}

struct Worker<'h> {
    home: &'h Home,
    shared: Arc<Mutex<Shared>>,
    policy: Policy,
    host: Host,
    load: Load,
    jobs: Jobs,
    journal: Journal,
    approvals: Approvals,
    live: BTreeMap<(Key, JobId), Live>,
    conns: BTreeMap<Key, Conn>,
    /// Each main's task moving here, one at a time, and how many there were.
    moves: BTreeMap<Key, Move>,
    moved: u64,
    /// Each main's look (`Move::n`) whose git runs, stopped for a move or not: one a main.
    looking: BTreeMap<Key, u64>,
    /// Files jobs' agents attached, each job's first on its way, and how many there were.
    attached: BTreeMap<(Key, JobId), VecDeque<Sending>>,
    attaches: u64,
    /// Reads of other apps' windows under way.
    seeing: usize,
    /// What jobs' agents asked of their mains, not answered yet.
    queries: Queries,
    /// Images of prompts not given to their agents yet.
    first: BTreeMap<(Key, JobId), Vec<agents::Image>>,
    /// New tasks' own worktrees being made.
    making: BTreeMap<(Key, JobId), Making>,
    /// Mains whose worktrees are read on a thread, one at a time each, and the folder one removes first.
    reading: BTreeMap<Key, Option<String>>,
    /// The lifeline's read end, put on each guard's fd 3. Its write end is held, never written.
    #[cfg_attr(windows, allow(dead_code, reason = "Windows has no lifeline: the Job Object is it"))]
    lifeline: Lifeline,
    /// Random per run, in every approval's digest.
    nonce: [u8; 16],
    /// Reads the console's lock now (`screen::locked`; a test's own in tests).
    screen: fn() -> bool,
    /// Pairings forgotten this run, by main: never taken back from `mains.json`, even if it kept
    /// them. A new pairing with the same main is taken.
    forgotten: BTreeMap<Key, Key>,
    /// The loop's sender, for dialers of mains paired while it runs.
    tx: Sender<In>,
}

pub(crate) fn run(home: &Home) -> Result<(), String> {
    // One worker a home: a second would compact this one's journal and take its socket.
    let _held = home.lock()?;
    let keys = Store::of(home).load(false).map_err(|why| format!("offline: {why}"))?;
    let now = home::now();
    let kept = home.edit_mains(|all| {
        for m in all.iter().filter(|m| m.pin.lapsed(now)) {
            eprintln!("the pairing with {} lapsed before it completed: pair again", m.name);
        }
        all.retain(|m| !m.pin.lapsed(now));
        Ok(all.clone())
    })?;
    let mains: BTreeMap<Key, home::Main> = kept.into_iter().map(|m| (m.pin.peer, m)).collect();
    let policy = home.policy()?;
    let (journal, jobs) = Journal::open(home).map_err(|e| format!("journal: {e}"))?;
    let (tx, rx) = mpsc::channel();
    #[cfg(unix)]
    let lifeline = {
        let mut fds = [0i32; 2];
        // SAFETY: two ints for the pipe; both ends close on exec (the guard's copy is dup2'd).
        unsafe {
            if libc::pipe(fds.as_mut_ptr()) != 0 {
                return Err("pipe".into());
            }
            libc::fcntl(fds[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
        }
        fds[0]
    };
    #[cfg(windows)]
    let lifeline = ();
    let hello = Hello {
        pairing: [0; 32],
        pin: PinState::Pending,
        version: msg::VERSION,
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        runners: runners(),
        aliases: Vec::new(),
        apps: Vec::new(),
        policy_rev: 0,
        offline_limit: 0,
        full: false,
        access: BTreeMap::new(),
        raises: false,
    };
    let dialing = mains.keys().copied().collect();
    let shared = Arc::new(Mutex::new(Shared {
        keys,
        mains,
        hello,
        policy: Policy::default(),
        refused: BTreeMap::new(),
        dialing,
    }));
    let mut w = Worker::new(home, shared.clone(), policy, (journal, jobs), lifeline, crate::screen::locked, tx.clone());
    w.hello_changed();
    w.recover();
    control::serve(home, tx.clone())?;
    let peers: Vec<Key> = lock(&shared).mains.keys().copied().collect();
    for main in peers {
        let (shared, tx) = (shared.clone(), tx.clone());
        std::thread::spawn(move || dial(main, &shared, &tx));
    }
    eprintln!("worker running: {} main(s) paired", lock(&shared).mains.len());
    w.serve(&rx);
    Ok(())
}

impl<'h> Worker<'h> {
    fn new(
        home: &'h Home,
        shared: Arc<Mutex<Shared>>,
        policy: Policy,
        (journal, jobs): (Journal, Jobs),
        lifeline: Lifeline,
        screen: fn() -> bool,
        tx: Sender<In>,
    ) -> Self {
        let mut w = Self {
            home,
            shared,
            policy,
            // Locked until read: nothing of app control is open before the first read.
            host: Host { sandbox: false, locked: true, local_ui: false },
            jobs,
            journal,
            load: Load::default(),
            approvals: Approvals::default(),
            live: BTreeMap::new(),
            conns: BTreeMap::new(),
            moves: BTreeMap::new(),
            attached: BTreeMap::new(),
            attaches: 0,
            seeing: 0,
            queries: Queries::default(),
            first: BTreeMap::new(),
            making: BTreeMap::new(),
            reading: BTreeMap::new(),
            moved: 0,
            looking: BTreeMap::new(),
            lifeline,
            nonce: home::random(),
            screen,
            forgotten: BTreeMap::new(),
            tx,
        };
        w.read_lock();
        w
    }

    /// Mains paired (`pair`) since this run began: dialed now, not at the next start. A main
    /// paired again replaces its old pin, its link redialed.
    fn adopt_mains(&mut self, now: u64) {
        let Ok(mains) = self.home.mains() else { return };
        let mut s = lock(&self.shared);
        let (mut new, mut replaced) = (Vec::new(), Vec::new());
        for m in mains {
            let key = m.pin.peer;
            if m.pin.lapsed(now) || self.forgotten.get(&key) == Some(&m.pin.pairing) {
                continue;
            }
            match s.mains.get(&key).map(|known| known.pin.pairing) {
                // The same pairing: kept as written now (its pin made active by `pair`).
                Some(pairing) if pairing == m.pin.pairing => {}
                Some(_) => replaced.push(key),
                // A dialer still asleep from before a forget takes it up: never a second.
                None if s.dialing.insert(key) => new.push(key),
                None => {}
            }
            s.mains.insert(key, m);
        }
        drop(s);
        for main in replaced {
            if let Some(conn) = self.conns.remove(&main) {
                let _ = conn.stream.shutdown(Shutdown::Both);
            }
        }
        for main in new {
            let (shared, tx) = (self.shared.clone(), self.tx.clone());
            std::thread::spawn(move || dial(main, &shared, &tx));
        }
    }

    /// The lock as it is now, not as last polled; a change applied (`lock_changed`).
    fn read_lock(&mut self) {
        let locked = (self.screen)();
        self.lock_changed(locked);
    }
}

/// The runner CLIs on this machine's `PATH`, by program name.
/// Windows: `claude.exe` (the native installer's), never npm's `claude.cmd`, a batch file.
fn runners() -> Vec<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    RunnerId::ALL
        .iter()
        .filter(|r| r.spec().confined.is_some())
        .map(|r| r.spec().terminal.program)
        .filter(|p| {
            let exe = format!("{p}{}", std::env::consts::EXE_SUFFIX);
            std::env::split_paths(&path).any(|dir| dir.join(&exe).is_file())
        })
        .map(str::to_string)
        .collect()
}

/// Dials one main until it is forgotten: `IK`, then frames to the loop. Backs off to 30 s.
fn dial(main: Key, shared: &Mutex<Shared>, tx: &Sender<In>) {
    // One count for every dialer: a link's number is never another's.
    static LINKS: AtomicU64 = AtomicU64::new(0);
    let mut wait = 500;
    // The pairing dialed, and how many dials in a row its main refused: a new pairing counts anew.
    let mut refusals = (Key::default(), 0);
    // The address it was last reached at: tried first.
    let mut last = None;
    loop {
        let Some((keys, entry, hello)) = ({
            let mut s = lock(shared);
            let raises = s.policy.raised(Origin::Main(main));
            let hello = || Hello { raises, ..s.hello.clone() };
            let found = s.mains.get(&main).map(|m| (s.keys.clone(), m.clone(), hello()));
            if found.is_none() {
                s.dialing.remove(&main);
            }
            found
        }) else {
            return;
        };
        let hello = Hello { pairing: entry.pin.pairing, pin: entry.pin.state, ..hello };
        let link = LINKS.fetch_add(1, Ordering::Relaxed) + 1;
        match connect_any(&keys, &entry, &hello, &mut last) {
            Ok(Some((session, stream, frames, decoder))) => {
                wait = 500;
                refusals.1 = 0;
                lock(shared).refused.remove(&main);
                let Ok(reading) = stream.try_clone() else { continue };
                let rev = hello.policy_rev;
                let pairing = entry.pin.pairing;
                let _ = tx.send(In::Up { main, link, rev, pairing, session, stream, frames });
                read_frames(main, link, reading, decoder, tx);
                let _ = tx.send(In::Down { main, link });
            }
            // Discarded by the loop unless paired again meanwhile: then the next try dials that.
            Ok(None) => {
                let _ = tx.send(In::RePair { main, pairing: entry.pin.pairing });
            }
            // The pin is kept and dialed still: only the user removes it, or pairs again.
            Err(Failed::Refused) => {
                let pairing = entry.pin.pairing;
                refusals = (pairing, if refusals.0 == pairing { refusals.1 + 1 } else { 1 });
                if refusals.1 == REFUSALS {
                    lock(shared).refused.insert(main, pairing);
                    eprintln!("main {} refuses this worker: pair again", entry.name);
                }
            }
            // Unreachable, or ended later: dialed again, as it was; refusals no longer in a row.
            Err(Failed::Other) => refusals.1 = 0,
        }
        // A new address (`carry`: another SSH forward) is dialed at once.
        let until = Instant::now() + Duration::from_millis(wait);
        let moved = || lock(shared).mains.get(&main).is_some_and(|m| !m.addrs().eq(entry.addrs()));
        while Instant::now() < until && !moved() {
            std::thread::sleep(Duration::from_millis(100));
        }
        wait = if moved() { 500 } else { (wait * 2).min(30_000) };
    }
}

/// An address of another network answers nothing: not waited for long, the next may be the one.
const CONNECT: Duration = Duration::from_secs(5);

type Connected = (Session, TcpStream, Vec<Vec<u8>>, Decoder);

enum Failed {
    /// Reached, then ended by the main before message 2: it ends a key it has not pinned there
    /// (`UnknownPeer`), e.g. its pending pin lapsed while the worker's `Paired` was lost.
    Refused,
    /// Unreachable, timed out, or ended at another step.
    Other,
}

impl From<String> for Failed {
    fn from(_: String) -> Self {
        Self::Other
    }
}

/// `connect` at each of the main's addresses until one is it, `last` first. Another machine may have its address
/// on this network: only the main's key passes, so the next is tried.
fn connect_any(
    keys: &Keypair,
    main: &home::Main,
    hello: &Hello,
    last: &mut Option<String>,
) -> Result<Option<Connected>, Failed> {
    let mut addrs: Vec<&String> = main.addrs().collect();
    addrs.sort_by_key(|a| last.as_ref() != Some(*a));
    let mut failed = Failed::Other;
    for addr in addrs {
        match connect(keys, main, addr, hello) {
            Err(Failed::Refused) => failed = Failed::Refused,
            Err(Failed::Other) => {}
            done => {
                *last = Some(addr.clone());
                return done;
            }
        }
    }
    Err(failed)
}

/// A connection to `addr`: each address its name has, `CONNECT` long.
fn reach(addr: &str) -> std::io::Result<TcpStream> {
    let mut failed = std::io::ErrorKind::AddrNotAvailable.into();
    for at in addr.to_socket_addrs()? {
        match TcpStream::connect_timeout(&at, CONNECT) {
            Ok(stream) => return Ok(stream),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

/// `Ok(None)`: the main has another pairing, or the pin lapsed unconfirmed.
fn connect(keys: &Keypair, main: &home::Main, addr: &str, hello: &Hello) -> Result<Option<Connected>, Failed> {
    if main.pin.lapsed(home::now()) {
        return Ok(None);
    }
    let mut stream = reach(addr).map_err(|e| e.to_string())?;
    let _ = stream.set_nodelay(true);
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let (dial, msg1) = Dial::start(keys, &main.pin, home::random(), home::now()).map_err(|e| format!("{e:?}"))?;
    stream.write_all(&msg1).map_err(|e| e.to_string())?;
    let mut decoder = Decoder::default();
    let mut frames = VecDeque::new();
    let mut replied = false;
    let mut next = |stream: &mut TcpStream, frames: &mut VecDeque<Vec<u8>>| -> std::io::Result<Vec<u8>> {
        let mut buf = [0u8; 65_536];
        loop {
            if let Some(f) = frames.pop_front() {
                return Ok(f);
            }
            let n = stream
                .read(&mut buf)
                .and_then(|n| if n == 0 { Err(std::io::ErrorKind::UnexpectedEof.into()) } else { Ok(n) })
                // Ended after the main began a reply: not a refusal.
                .map_err(|e| if replied { std::io::Error::other(e) } else { e })?;
            replied = true;
            frames.extend(decoder.push(&buf[..n]).map_err(|e| std::io::Error::other(format!("{e:?}")))?);
        }
    };
    let msg2 = next(&mut stream, &mut frames).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset => Failed::Refused,
        _ => Failed::Other,
    })?;
    let (mut dialed, send) = dial.finish(&msg2, hello).map_err(|e| format!("{e:?}"))?;
    stream.write_all(&send).map_err(|e| e.to_string())?;
    loop {
        let frame = next(&mut stream, &mut frames).map_err(|e| e.to_string())?;
        match dialed.read(&frame, &main.pin, home::now()).map_err(|e| format!("{e:?}"))? {
            Welcomed::More(d) => dialed = d,
            Welcomed::RePair => return Ok(None),
            Welcomed::Paired(session) => {
                stream.set_read_timeout(None).map_err(|e| e.to_string())?;
                // A main that stops reading is dropped, never left to block the worker's loop.
                stream.set_write_timeout(Some(WRITE_TIMEOUT)).map_err(|e| e.to_string())?;
                return Ok(Some((session, stream, frames.into(), decoder)));
            }
        }
    }
}

fn read_frames(main: Key, link: u64, mut stream: TcpStream, mut decoder: Decoder, tx: &Sender<In>) {
    let mut buf = vec![0u8; 65_536];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let Ok(frames) = decoder.push(&buf[..n]) else { return };
        for frame in frames {
            if tx.send(In::Frame { main, link, frame }).is_err() {
                return;
            }
        }
    }
}

impl Worker<'_> {
    fn serve(&mut self, rx: &Receiver<In>) {
        let (mut last_lease, mut last_lock) = (0, 0);
        // By no wall clock: one set back would silence it, and the main drops a silent worker.
        let mut last_vitals: Option<Instant> = None;
        loop {
            match rx.recv_timeout(TICK) {
                Ok(msg) => {
                    // Every message meets the lock as it is.
                    self.read_lock();
                    self.take(msg);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            self.poll_jobs();
            let now = home::now();
            if now >= last_lease + 250 {
                last_lease = now;
                self.leases(now);
                self.attached_due(now);
                self.queries_due(now);
            }
            if now >= last_lock + 1_000 {
                last_lock = now;
                self.read_lock();
                self.adopt_mains(now);
            }
            if last_vitals.is_none_or(|at| at.elapsed() >= VITALS) {
                last_vitals = Some(Instant::now());
                self.load.read();
                for main in self.conns.keys().copied().collect::<Vec<_>>() {
                    self.vitals(main);
                }
            }
        }
    }

    fn take(&mut self, msg: In) {
        match msg {
            In::Up { main, link, rev, pairing, session, stream, frames } => {
                // Forgotten or paired again while it dialed, or its `Hello` told an older policy:
                // not admitted (it dials again, with the new one).
                let current = lock(&self.shared).mains.get(&main).is_some_and(|m| m.pin.pairing == pairing);
                if !current || rev != self.policy.rev {
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
                if let Some(old) = self.conns.insert(
                    main,
                    Conn {
                        link,
                        session,
                        stream,
                        limits: false,
                        evidence: false,
                        queries: false,
                        notes: false,
                        pictures: Pictures::default(),
                    },
                ) {
                    let _ = old.stream.shutdown(Shutdown::Both);
                }
                self.connected(main);
                for frame in frames {
                    self.frame(main, link, &frame);
                }
            }
            In::Seen { main, job, call, rev, said, acted } => {
                self.seeing -= 1;
                // Locked, or the policy changed, while it was read: what it read is not given.
                let said = match (self.host.locked, rev == self.policy.rev) {
                    _ if acted => said,
                    (true, _) => Err(Why::Locked.text().into()),
                    (_, false) => Err("what may be read changed meanwhile: try again".into()),
                    _ => said,
                };
                let live = self.live.get_mut(&(main, job.clone()));
                let said = said.map(|(said, marks)| {
                    if let Some((live, (window, marks))) = live.zip(marks) {
                        live.marks.insert(window, marks);
                    }
                    said
                });
                self.input(main, &job, Input::AppsTold { call, said });
            }
            In::Frame { main, link, frame } => self.frame(main, link, &frame),
            In::Down { main, link } => {
                // Asked for again, if it comes back.
                self.moves.retain(|m, on| *m != main || !matches!(on.stage, Stage::Giving { .. }));
                if self.conns.get(&main).is_some_and(|c| c.link == link) {
                    self.conns.remove(&main);
                    eprintln!("main {} disconnected", self.name(&main));
                }
            }
            In::RePair { main, pairing } => {
                if lock(&self.shared).mains.get(&main).is_none_or(|m| m.pin.pairing != pairing) {
                    return;
                }
                eprintln!("main {} has another pairing, or ours lapsed: pair again", self.name(&main));
                if let Err(e) = self.forget(main) {
                    eprintln!("forgetting it: {e}");
                }
            }
            In::Has { main, n, found } => {
                let Some(m) = self.moves.remove(&main) else { return };
                match (m.stage, found) {
                    (Stage::Asking(pack), Ok(commits)) if m.n == n => {
                        self.moves.insert(main, Move { stage: Stage::Coming(pack), job: m.job.clone(), ..m });
                        self.send(main, &ToMain::Has { job: m.job, commits });
                    }
                    (Stage::Asking(_), Err(why)) if m.n == n => self.reject(main, m.job, Rejection::Work { why }),
                    // An older one's.
                    (stage, _) => drop(self.moves.insert(main, Move { stage, ..m })),
                }
            }
            In::Landed { main, n, path, dir } => self.landed(main, n, path, dir),
            In::Made { main, job, n, path, dir } => self.made(main, job, n, path, dir),
            In::Taken { main, n, work, base } => self.taken(main, n, work, base),
            In::Trees { main, found, why } => self.said_trees(main, found, why),
            In::Control(req, reply) => {
                let _ = reply.send(self.control(req));
            }
        }
    }

    fn name(&self, main: &Key) -> String {
        lock(&self.shared).mains.get(main).map_or_else(|| "?".into(), |m| m.name.clone())
    }

    /// The main said paired: a pending pin is now active. Then what it missed.
    fn connected(&mut self, main: Key) {
        eprintln!("main {} connected", self.name(&main));
        let changed = {
            let mut s = lock(&self.shared);
            let pending = s.mains.get_mut(&main).filter(|m| m.pin.state == PinState::Pending);
            pending.map(|m| m.pin.state = PinState::Active).is_some()
        };
        if changed {
            let pairing = lock(&self.shared).mains.get(&main).map(|m| m.pin.pairing).unwrap_or_default();
            // Its state alone, on the entry as on disk: an address added meanwhile stays.
            let activated = self.home.edit_mains(|mains| {
                let this = |m: &&mut home::Main| m.pin.peer == main && m.pin.pairing == pairing;
                mains.iter_mut().filter(this).for_each(|m| m.pin.state = PinState::Active);
                Ok(())
            });
            if let Err(e) = activated {
                eprintln!("mains.json: {e}");
            }
        }
        self.vitals(main);
        let ids: Vec<JobId> = self.live.keys().filter(|(m, _)| *m == main).map(|(_, j)| j.clone()).collect();
        for job in ids {
            self.replay(main, &job);
        }
    }

    /// A job's events the main has not acked (a `Gap` and `Snapshot` first if some are gone),
    /// its pending approvals, and its exit.
    fn replay(&mut self, main: Key, job: &JobId) {
        let Some(live) = self.live.get(&(main, job.clone())) else { return };
        let mut out = Vec::new();
        let from = live.acked + 1;
        if let Some((front, _)) = live.ring.front()
            && *front > from
        {
            out.push(ToMain::Gap { job: job.clone(), from, to: front - 1 });
            out.push(ToMain::Snapshot {
                job: job.clone(),
                seq: live.seq,
                running: live.driver.is_some(),
                last_turn: live.last_text.clone(),
            });
        }
        out.extend(live.ring.iter().filter(|(s, _)| *s >= from).map(|(seq, event)| ToMain::Ev {
            job: job.clone(),
            seq: *seq,
            event: event.clone(),
        }));
        // While it runs, the whole list, even empty: a request closed while away (its closing
        // gone from the ring) leaves the main's card too.
        if !live.tickets.is_empty() || live.driver.is_some() {
            out.push(ToMain::Pending {
                job: job.clone(),
                pending: live.tickets.values().map(|(_, p)| p.clone()).collect(),
            });
        }
        if let Some((code, signal)) = live.exit {
            out.push(ToMain::Exited { job: job.clone(), code, signal });
        }
        out.iter().for_each(|m| self.send(main, m));
    }

    fn send(&mut self, main: Key, msg: &ToMain) {
        let Some(conn) = self.conns.get_mut(&main) else { return };
        let sent = conn.session.seal(msg).ok().and_then(|bytes| conn.stream.write_all(&bytes).ok());
        if sent.is_none() {
            let _ = conn.stream.shutdown(Shutdown::Both);
            self.conns.remove(&main);
        }
    }

    fn frame(&mut self, main: Key, link: u64, frame: &[u8]) {
        let Some(conn) = self.conns.get_mut(&main).filter(|c| c.link == link) else { return };
        match conn.session.open::<ToWorker>(frame) {
            Ok(None) => {}
            Ok(Some(msg)) => self.message(main, msg),
            Err(_) => {
                let _ = conn.stream.shutdown(Shutdown::Both);
                self.conns.remove(&main);
            }
        }
    }

    fn message(&mut self, main: Key, msg: ToWorker) {
        let now = home::now();
        match msg {
            ToWorker::Welcome { .. } => {}
            ToWorker::Start { job, runner, model, alias, mode, prompt, policy_rev, effort, told, work, own } => {
                let spec = Spec { runner, model, alias, mode, prompt, policy_rev, effort, told, work, own };
                let images = self.pictures(main, &job, 0);
                if !images.is_empty() {
                    self.first.insert((main, job.clone()), images);
                }
                self.start(main, job, spec);
            }
            ToWorker::Offer { job, alias, policy_rev, commits } => self.offered(main, job, &alias, policy_rev, commits),
            ToWorker::Part { job, n, data, last } => {
                let taken = match self.moves.get_mut(&main) {
                    Some(Move { job: of, stage: Stage::Coming(pack), .. }) if *of == job => pack.part(n, &data, last),
                    _ => false,
                };
                if taken {
                    return self.send(main, &ToMain::Took { job, n });
                }
                self.moves.retain(|m, on| *m != main || !matches!(on.stage, Stage::Coming(_)));
                self.reject(main, job, Rejection::Work { why: "its work did not arrive whole".into() });
            }
            ToWorker::Fetch { job, ask, commits, look } => {
                if let Err(why) = self.fetched(main, &job, ask, commits, look) {
                    self.send(main, &ToMain::Kept { job, ask, why });
                }
            }
            ToWorker::Got { job, n } => self.got(main, job, n),
            ToWorker::Resume { job } => self.resume(main, job),
            ToWorker::Image { job, op, data, last } => {
                if let Some(conn) = self.conns.get_mut(&main) {
                    conn.pictures.part((job, op), &data, last);
                }
                // A `Renew` waits behind the parts: over a slow link, past a short offline limit.
                self.live.iter_mut().filter(|((of, _), _)| *of == main).for_each(|(_, live)| live.lease.renew(now));
            }
            ToWorker::Send { job, op, text } => {
                let images = self.pictures(main, &job, op);
                let record = self.jobs.op(main, job.clone(), op);
                // Not on disk: it is sent again, its images too.
                if record.as_ref().is_some_and(|record| self.journal.append(record).is_err()) {
                    return;
                }
                if !images.is_empty() {
                    self.send(main, &ToMain::Seen { job: job.clone(), op });
                }
                if let Some(record) = record {
                    self.jobs.apply(&record);
                    self.input(main, &job, Input::Send { text, images });
                }
            }
            ToWorker::Answer(answer) => self.answer(main, answer),
            ToWorker::ReadLimits { job } => {
                if let Some(conn) = self.conns.get_mut(&main) {
                    conn.limits = true;
                }
                // What its turns said before it was asked, or while the main was away.
                let said = self.live.get(&(main, job.clone())).map(|live| live.limits.clone()).unwrap_or_default();
                if !said.is_empty() {
                    self.send(main, &ToMain::Limits { job: job.clone(), windows: said, whole: false });
                }
                self.input(main, &job, Input::ReadLimits);
            }
            ToWorker::TakesEvidence => {
                if let Some(conn) = self.conns.get_mut(&main) {
                    conn.evidence = true;
                }
            }
            ToWorker::TakesQueries => {
                if let Some(conn) = self.conns.get_mut(&main) {
                    conn.queries = true;
                }
            }
            ToWorker::TakesNotes => {
                if let Some(conn) = self.conns.get_mut(&main) {
                    conn.notes = true;
                }
            }
            ToWorker::Queried { job, n, said, failed } => {
                let link = self.conns.get(&main).map(|conn| conn.link);
                if let Some(call) = link.and_then(|link| self.queries.answered(&(main, job.clone()), n, link)) {
                    let said = if failed { Err(said) } else { Ok(said) };
                    self.input(main, &job, Input::Attached { call, said });
                }
            }
            ToWorker::EvidenceGot { job, n, part } => self.attached_got(main, job, n, part),
            ToWorker::EvidenceKept { job, n, why } => {
                let Some(first) = self.attached_first(main, &job).filter(|s| s.n == n) else { return };
                // Kept before all of it went: not as it is here.
                let whole = first.sent.is_some_and(|(part, _)| first.last(part));
                let why = why.or_else(|| (!whole).then(|| "it did not arrive whole".into()));
                self.attached_end(main, job, why);
            }
            ToWorker::ReadTrees => self.read_trees(main, None, None),
            ToWorker::DropTree { alias, name, changes } => match self.droppable(main, &alias, &name) {
                Ok((path, cwd)) => self.read_trees(main, Some((path, name, changes, cwd)), None),
                Err(why) => self.read_trees(main, None, Some(why)),
            },
            ToWorker::Interrupt { job } => self.input(main, &job, Input::Interrupt),
            ToWorker::Stop { job } => {
                self.stop(main, &job);
            }
            ToWorker::Ack { job, seq } => {
                let done = match self.live.get_mut(&(main, job.clone())) {
                    Some(live) => {
                        live.acked = live.acked.max(seq.min(live.seq));
                        while live.ring.front().is_some_and(|(s, _)| *s <= live.acked) {
                            live.ring.pop_front();
                        }
                        live.exit.is_some() && live.acked == live.seq
                    }
                    None => false,
                };
                if done {
                    self.live.remove(&(main, job));
                }
            }
            ToWorker::Renew { jobs } => {
                for job in jobs {
                    if let Some(live) = self.live.get_mut(&(main, job)) {
                        live.lease.renew(now);
                    }
                }
            }
            ToWorker::Revoke => {
                eprintln!("main {} revoked this worker", self.name(&main));
                if let Err(e) = self.forget(main) {
                    eprintln!("forgetting it: {e}");
                }
            }
        }
    }

    /// The images that came for `job`'s message `op` (0: its prompt).
    fn pictures(&mut self, main: Key, job: &JobId, op: u64) -> Vec<agents::Image> {
        self.conns.get_mut(&main).map(|conn| conn.pictures.take(&(job.clone(), op))).unwrap_or_default()
    }

    fn reject(&mut self, main: Key, job: JobId, reason: Rejection) {
        self.first.remove(&(main, job.clone()));
        self.send(main, &ToMain::Rejected { job, reason });
    }

    /// What the policy says of a job starting in `alias`: `None`, it may.
    fn unstartable(
        &self,
        main: Key,
        runner: &str,
        alias: &str,
        mode: Option<&str>,
        policy_rev: u64,
    ) -> Option<Rejection> {
        let request = Request::Start { runner, alias, mode, policy_rev, data: &self.home.data() };
        match self.policy.decide(&request, Origin::Main(main), self.host) {
            Decision::Allow => None,
            Decision::Deny(Why::Alias) => Some(Rejection::Alias),
            Decision::Deny(Why::Stale) => Some(Rejection::Stale),
            _ => Some(Rejection::Policy),
        }
    }

    /// A task's work to come: only where a job may write, as it adds a branch and a worktree there.
    fn offered(&mut self, main: Key, job: JobId, alias: &str, policy_rev: u64, commits: Vec<String>) {
        let no = |why: &str| Rejection::Work { why: why.into() };
        // The home folder is no repository, whatever a runner may do there.
        if alias == HOME_ALIAS {
            return self.reject(main, job, no(NO_REPOSITORY));
        }
        // Its runner is not known yet: a shared folder is any runner's.
        if let Some(reason) = self.unstartable(main, "", alias, None, policy_rev) {
            return self.reject(main, job, reason);
        }
        self.look_away(main);
        // One git a main: many `Offer`s never start many.
        if self.moves.get(&main).is_some_and(|m| m.stage.busy()) {
            return self.reject(main, job, no(MOVING));
        }
        self.give_way(main, &job);
        let Some(folder) = self.policy.folder(alias) else { return self.reject(main, job, Rejection::Alias) };
        if !folder.write {
            return self.reject(main, job, no(READ_ONLY));
        }
        if !offerable(&commits) {
            return self.reject(main, job, no("not a list of commits"));
        }
        let path = folder.path.clone();
        if !still_granted(&path) || !self.home.may_grant(&path) {
            return self.reject(main, job, no("that folder was moved or deleted there"));
        }
        let pack = match Incoming::new(&self.home.pack(&main)) {
            Ok(pack) => pack,
            Err(e) => return self.reject(main, job, no(&format!("no room for its work: {e}"))),
        };
        self.moved += 1;
        let (n, tx, at) = (self.moved, self.tx.clone(), path.clone());
        let asked = std::thread::Builder::new().spawn(move || {
            let found = land::has(Path::new(&at), &commits);
            let _ = tx.send(In::Has { main, n, found });
        });
        match asked {
            Ok(_) => drop(self.moves.insert(main, Move { n, job, path, stage: Stage::Asking(pack) })),
            Err(e) => self.reject(main, job, no(&format!("no room for its work: {e}"))),
        }
    }

    /// A moved task's work is in its worktree: the job starts there, or the worktree goes.
    fn landed(&mut self, main: Key, n: u64, path: String, dir: Result<String, String>) {
        // None of that number: its main was removed meanwhile.
        let found = self.moves.remove(&main);
        let (job, spec, stopped) = match found {
            Some(Move { n: of, job, stage: Stage::Landing { spec, stopped }, .. }) if of == n => (job, spec, stopped),
            other => {
                self.moves.extend(other.map(|m| (main, m)));
                return dir.into_iter().for_each(|dir| discard(path.clone(), dir));
            }
        };
        let dir = match dir {
            Ok(dir) => dir,
            Err(why) => return self.reject(main, job, Rejection::Work { why }),
        };
        match stopped {
            true => self.reject(main, job.clone(), Rejection::Work { why: "stopped before it started".into() }),
            // Every check of a `Start` again: the policy may have changed meanwhile.
            false => self.start_in(main, job.clone(), *spec, Some((path.clone(), Some(dir.clone())))),
        }
        match self.jobs.get(&main, &job) {
            Some(_) => self.send(main, &ToMain::Landed { job, branch: land::branch_at(&dir) }),
            None => discard(path, dir),
        }
    }

    /// A new task's worktree is made: the job starts there, or in the shared folder if none could be. Which is
    /// said as one of its events, so again after a lost connection.
    fn made(&mut self, main: Key, job: JobId, n: u64, path: String, dir: Result<String, String>) {
        let key = (main, job.clone());
        // Another number, or none: its main was removed meanwhile.
        let ours = self.making.get(&key).is_some_and(|m| m.n == n);
        let Some(Making { spec, stopped, .. }) = ours.then(|| self.making.remove(&key)).flatten() else {
            return dir.into_iter().for_each(|dir| discard(path.clone(), dir));
        };
        if stopped {
            // Kept as ended: the same `Start` again never runs it.
            if self.accept(main, job.clone(), spec, path.clone(), None) {
                self.not_started(main, job, false, "stopped before it started");
            }
        } else {
            // Every check of a `Start` again: the policy may have changed meanwhile.
            self.start_in(main, job.clone(), spec, Some((path.clone(), dir.clone().ok())));
            if self.live.get(&key).is_some_and(|live| live.driver.is_some()) {
                let text = match &dir {
                    Ok(dir) => {
                        let branch = land::branch_at(dir);
                        self.send(main, &ToMain::Landed { job: job.clone(), branch: branch.clone() });
                        format!("It works in a worktree of its own there, on the branch {branch}.")
                    }
                    Err(why) => format!("It works in the shared folder itself, with no worktree of its own: {why}."),
                };
                return self.emit(main, &job, msg::Event::Note { text });
            }
        }
        // It never began.
        dir.into_iter().for_each(|dir| discard(path.clone(), dir));
    }

    /// The folder of the worktree `name`, and the shared one it is in, if it may go now.
    fn droppable(&self, main: Key, alias: &str, name: &str) -> Result<(String, String), String> {
        let folder = self.policy.folder(alias).filter(|f| f.alias != HOME_ALIAS).ok_or("its folder is not shared")?;
        if !folder.write {
            return Err(READ_ONLY.into());
        }
        if !still_granted(&folder.path) || !self.home.may_grant(&folder.path) {
            return Err("that folder was moved or deleted there".into());
        }
        if self.making.values().any(|m| m.spec.alias.eq_ignore_ascii_case(alias)) {
            return Err("a task is starting there: try again".into());
        }
        if self.moves.values().any(|m| m.path == folder.path && matches!(m.stage, Stage::Landing { .. })) {
            return Err("a task is landing there: try again".into());
        }
        if self.anothers(main, &folder.path, name) {
            return Err("it is another main's".into());
        }
        let cwd = tree_at(&folder.path, name);
        if self.works_in(&cwd) {
            return Err("an agent works there".into());
        }
        let there = |(main, on): (&Key, &Move)| self.jobs.get(main, &on.job).is_some_and(|j| j.cwd() == cwd);
        if self.moves.iter().any(there) {
            return Err("its work is on its way back: try again".into());
        }
        Ok((folder.path.clone(), cwd))
    }

    /// Whether the worktree `name` in `path` was last another paired main's.
    fn anothers(&self, main: Key, path: &str, name: &str) -> bool {
        let last = self.jobs.last_in(path, &land::rel(name));
        last.is_some_and(|j| j.main != main && lock(&self.shared).mains.contains_key(&j.main))
    }

    /// Whether an agent works in the folder `at`, by whichever shared folder it came.
    fn works_in(&self, at: &str) -> bool {
        self.jobs.running().any(|j| inside(at, &j.cwd()))
    }

    /// Its worktrees read on a thread, one removed first (its shared folder, name, changes and own folder).
    /// Asked again meanwhile: the answer on its way is the answer.
    fn read_trees(&mut self, main: Key, gone: Option<(String, String, u32, String)>, why: Option<String>) {
        if self.reading.contains_key(&main) {
            return;
        }
        let folders = self.policy.folders.iter().filter(|f| still_granted(&f.path) && self.home.may_grant(&f.path));
        let skip = |path: &str| {
            let name = |dir: &String| dir.rsplit('/').next().is_some_and(|name| self.anothers(main, path, name));
            self.jobs.dirs(path).into_iter().filter(name).collect::<Vec<String>>()
        };
        let folders: Vec<_> = folders.map(|f| (f.alias.clone(), f.path.clone(), skip(&f.path))).collect();
        self.reading.insert(main, gone.as_ref().map(|(.., cwd)| cwd.clone()));
        let tx = self.tx.clone();
        let read = std::thread::Builder::new().spawn(move || {
            let gone = gone.and_then(|(path, name, changes, _)| land::remove(Path::new(&path), &name, changes).err());
            let mut found = Vec::new();
            for (alias, path, skip) in folders {
                let made = land::made(Path::new(&path), &skip, msg::MAX_TREES - found.len());
                found.extend(made.into_iter().map(|tree| (alias.clone(), path.clone(), tree)));
            }
            let _ = tx.send(In::Trees { main, found, why: why.or(gone) });
        });
        if let Err(e) = read {
            self.reading.remove(&main);
            self.send(main, &ToMain::Trees { trees: Vec::new(), why: Some(e.to_string()) });
        }
    }

    /// Said to `main`, another paired main's left out.
    fn said_trees(&mut self, main: Key, found: Vec<(String, String, land::Found)>, why: Option<String>) {
        self.reading.remove(&main);
        let mut trees = Vec::new();
        for (alias, path, land::Found { name, branch, changes, commits }) in found {
            if self.anothers(main, &path, &name) {
                continue;
            }
            let busy = self.works_in(&tree_at(&path, &name));
            let job = self.jobs.last_in(&path, &land::rel(&name)).filter(|j| j.main == main).map(|j| j.id.clone());
            trees.push(msg::Tree { alias, name, branch, job, busy, changes, commits });
        }
        self.send(main, &ToMain::Trees { trees, why });
    }

    /// `main` asks for `job`'s move: one half sent either way gives way, said if it was another's.
    fn give_way(&mut self, main: Key, job: &JobId) {
        if let Some(Move { job: of, stage: Stage::Giving { ask, .. }, .. }) = self.moves.remove(&main)
            && of != *job
        {
            self.send(main, &ToMain::Kept { job: of, ask, why: "another task moved meanwhile: try again".into() });
        }
    }

    /// A task moves: a look under way stops for it, whatever git still reads.
    fn look_away(&mut self, main: Key) {
        if self.moves.get(&main).is_some_and(|on| on.stage.looks())
            && let Some(Move { job, stage: Stage::Taking { ask, .. } | Stage::Giving { ask, .. }, .. }) =
                self.moves.remove(&main)
        {
            self.send(main, &ToMain::Kept { job, ask, why: MOVING.into() });
        }
    }

    /// Whether `job`'s work may go to its main now, where it is: its agent ended, no other at work in that
    /// folder, which is granted as when it ran. One only looked at (`look`) is read while they work.
    fn givable(&self, main: Key, job: &JobId, look: bool) -> Result<(String, String), String> {
        let Some(j) = self.jobs.get(&main, job) else { return Err("that job is not known there".into()) };
        if look {
            // As evidence (plan §12): the shared folder holds the user's own files too.
            return match j.dir {
                Some(_) => self.granted(main, job),
                None => Err("it has no worktree of its own there".into()),
            };
        }
        if j.state == State::Accepted {
            return Err("its agent still runs there".into());
        }
        let cwd = j.cwd();
        if self.jobs.running().any(|other| other.cwd() == cwd) {
            return Err("another agent works in that folder there: try again once it has ended".into());
        }
        self.granted(main, job)
    }

    /// Where `job` ran, its folder and its own in it, while granted as when it ran.
    fn granted(&self, main: Key, job: &JobId) -> Result<(String, String), String> {
        let Some(j) = self.jobs.get(&main, job) else { return Err("that job is not known there".into()) };
        let cwd = j.cwd();
        if j.spec.alias == HOME_ALIAS {
            return Err(NO_REPOSITORY.into());
        }
        let Some(folder) = self.policy.folder(&j.spec.alias).filter(|f| f.path == j.path) else {
            return Err("its folder is not shared there any more".into());
        };
        // Its worktree as it was made, not a link in its place.
        if !still_granted(&j.path) || !self.home.may_grant(&j.path) || !still_granted(&cwd) {
            return Err("that folder was moved or deleted there".into());
        }
        if !folder.write {
            return Err(READ_ONLY.into());
        }
        Ok((j.path.clone(), cwd))
    }

    /// A job's work is asked for, once ended or (`look`) as it is now: taken on a thread. It stays here whatever
    /// comes of it.
    fn fetched(&mut self, main: Key, job: &JobId, ask: u64, commits: Vec<String>, look: bool) -> Result<(), String> {
        let link = self.conns.get(&main).map_or(0, |c| c.link);
        match look {
            // Never in the way of a move, one half sent either.
            true if self.moves.get(&main).is_some_and(|on| !on.stage.looks()) => return Err(MOVING.into()),
            // One stopped for a move has its git still: many never run.
            true if self.looking.contains_key(&main) && !self.moves.contains_key(&main) => return Err(MOVING.into()),
            true => {}
            false => self.look_away(main),
        }
        match self.moves.get_mut(&main).map(|m| (m.job == *job, &mut m.stage)) {
            // Asked again once connected again: the one under way answers it.
            Some((true, Stage::Taking { ask: last, link: of, commits: past, stale, .. })) => {
                (*last, *of) = (ask, link);
                // A look asked again is of now, not of when git began.
                *stale |= look || *past != commits;
                return Ok(());
            }
            Some((_, stage)) if stage.busy() => return Err(MOVING.into()),
            _ => self.give_way(main, job),
        }
        if !offerable(&commits) {
            return Err("not a list of commits".into());
        }
        let (path, cwd) = self.givable(main, job, look)?;
        self.moved += 1;
        let (n, tx, at, past) = (self.moved, self.tx.clone(), path.clone(), commits.clone());
        let taking = std::thread::Builder::new().spawn(move || {
            let work = take::give(Path::new(&at), Path::new(&cwd), &past);
            let base = work.as_ref().ok().filter(|_| look).and_then(|work| take::base(Path::new(&cwd), &work.0.head));
            let _ = tx.send(In::Taken { main, n, work, base });
        });
        taking.map_err(|e| format!("no room to take it: {e}"))?;
        if look {
            self.looking.insert(main, n);
        }
        self.moves.insert(
            main,
            Move { n, job: job.clone(), path, stage: Stage::Taking { ask, link, commits, stale: false, look } },
        );
        Ok(())
    }

    /// A job's work is taken: said, then its first part.
    fn taken(&mut self, main: Key, n: u64, work: Result<(Snapshot, Vec<u8>, usize), String>, base: Option<String>) {
        self.looking.retain(|of, look| (*of, *look) != (main, n));
        // None of that number: its main was removed meanwhile, or a move stopped it.
        if self.moves.get(&main).is_none_or(|m| m.n != n) {
            return;
        }
        let Some(Move { job, path, stage: Stage::Taking { ask, link, stale, look, .. }, .. }) =
            self.moves.remove(&main)
        else {
            return;
        };
        // Asked on a connection gone since, and not again on this one.
        if self.conns.get(&main).is_none_or(|c| c.link != link) {
            return;
        }
        // Every check again: the policy may have changed meanwhile, or an agent begun there.
        let work = work.and_then(|work| match stale {
            true => Err("it changed there meanwhile: try again".into()),
            false => self.givable(main, &job, look).map(|_| work),
        });
        match work {
            Ok((Snapshot { commit, head, files, .. }, pack, commits)) => {
                let (data, last) = take::part(&pack, 0);
                self.moves
                    .insert(main, Move { n, job: job.clone(), path, stage: Stage::Giving { ask, look, pack, n: 0 } });
                self.send(main, &ToMain::Work { job: job.clone(), ask, commit, head, commits, files, base });
                self.send(main, &ToMain::Part { job, n: 0, data, last });
            }
            Err(why) => self.send(main, &ToMain::Kept { job, ask, why }),
        }
    }

    /// An agent begins in `cwd`: work being taken of it is of two moments, and what is on its way is old.
    fn stale(&mut self, cwd: &str) {
        let there = |main: &Key, on: &Move| self.jobs.get(main, &on.job).is_some_and(|j| j.cwd() == cwd);
        let of = self
            .moves
            .iter()
            .filter(|(main, on)| !on.stage.looks() && there(main, on))
            .map(|(main, _)| *main)
            .collect();
        self.unmove(of, "an agent began there meanwhile: try again");
    }

    /// The work these mains asked for no longer goes: once git is done, or now if its pack is on its way.
    fn unmove(&mut self, mains: Vec<Key>, why: &str) {
        for main in mains {
            match self.moves.get_mut(&main).map(|on| &mut on.stage) {
                Some(Stage::Taking { stale, .. }) => *stale = true,
                Some(Stage::Giving { ask, .. }) => {
                    let ask = *ask;
                    let Some(on) = self.moves.remove(&main) else { continue };
                    self.send(main, &ToMain::Kept { job: on.job, ask, why: why.into() });
                }
                _ => {}
            }
        }
    }

    /// The main has part `n`: the next, or no more to give. One out of turn changes nothing.
    fn got(&mut self, main: Key, job: JobId, n: u32) {
        let Some(Move { job: of, stage: Stage::Giving { pack, n: at, .. }, .. }) = self.moves.get_mut(&main) else {
            return;
        };
        if *of != job || *at != n {
            return;
        }
        if take::part(pack, n).1 {
            self.moves.remove(&main);
            return;
        }
        *at += 1;
        let (n, (data, last)) = (*at, take::part(pack, *at));
        self.send(main, &ToMain::Part { job, n, data, last });
    }

    /// A job's agent reads other apps' windows: each app decided by the policy, read off this thread, as an app
    /// may be slow to say.
    fn see(&mut self, main: Key, job: JobId, call: agents::apps::Call, ask: agents::apps::Ask) {
        // An act is one that was allowed, word for word, and once. `auto` asks for it too (`Flags::auto`).
        let mut marks = Vec::new();
        let acted = matches!(ask, agents::apps::Ask::Act(_));
        if let agents::apps::Ask::Act(act) = &ask {
            self.read_lock();
            let live = self.live.get_mut(&(main, job.clone()));
            let allowed = live.is_some_and(|live| {
                // The next one needs a read of what this one changed.
                marks = live.marks.remove(&act.window).unwrap_or_default();
                let at = live.allowed.iter().position(|allowed| allowed == act);
                at.map(|at| live.allowed.remove(at)).is_some()
            });
            if !allowed {
                let said = Err("not done: it was not approved".into());
                return self.input(main, &job, Input::AppsTold { call, said });
            }
        }
        let refused = match self.jobs.get(&main, &job).cloned() {
            None => "that job is not known there",
            Some(_) if self.seeing >= SEEING => "too many reads at once: try again",
            Some(_) if self.host.locked => Why::Locked.text(),
            Some(j) => {
                self.seeing += 1;
                let (policy, host, tx) = (of_job(&self.policy, &j), self.host, self.tx.clone());
                let rev = self.policy.rev;
                std::thread::spawn(move || {
                    let may = |app: &str| {
                        let tool = if acted { Tool::App(app) } else { Tool::See(app) };
                        let request =
                            Request::Tool { runner: &j.spec.runner, alias: &j.spec.alias, bound: &j.path, tool };
                        match policy.decide(&request, Origin::Main(main), host) {
                            Decision::Allow => Ok(()),
                            Decision::Deny(why) => Err(why.text().to_string()),
                            // Asked, and allowed: `allowed`, above.
                            Decision::AskMain if acted => Ok(()),
                            Decision::AskMain | Decision::AskLocal => Err(Why::NobodyHere.text().to_string()),
                        }
                    };
                    let said = crate::apps::answer(&ask, &marks, &may);
                    let _ = tx.send(In::Seen { main, job, call, rev, said, acted });
                });
                return;
            }
        };
        self.input(main, &job, Input::AppsTold { call, said: Err(refused.into()) });
    }

    /// A job's agent attaches a file: checked here, sent once those before it are kept. Refused at once with no
    /// main to take it: nothing waits for one.
    fn attach(&mut self, main: Key, job: JobId, call: Call, file: Attach) {
        self.attaches += 1;
        let n = self.attaches;
        let link = self.conns.get(&main).filter(|conn| conn.evidence).map(|conn| conn.link);
        let own = self.jobs.get(&main, &job).is_some_and(|j| j.dir.is_some());
        let key = (main, job.clone());
        let made = match link {
            None => Err("not attached: the user's machine is not connected now. Try again later, or go on".into()),
            Some(_) if !own => Err("not attached: this task has no worktree of its own".into()),
            Some(_) if self.attached.get(&key).is_some_and(|all| all.len() >= attach::MOST) => {
                Err("not attached: too many at once".into())
            }
            Some(link) => {
                self.granted(main, &job).and_then(|(_, cwd)| Sending::new(&cwd, file, call.clone(), (link, n)))
            }
        };
        match made {
            Ok(sending) => {
                self.attached.entry(key).or_default().push_back(sending);
                self.attached_next(main, job);
            }
            Err(why) => self.input(main, &job, Input::Attached { call, said: Err(why) }),
        }
    }

    /// The job's first file, on the connection it was attached on: no other is sent any of it.
    fn attached_first(&mut self, main: Key, job: &JobId) -> Option<&mut Sending> {
        let link = self.conns.get(&main)?.link;
        self.attached.get_mut(&(main, job.clone()))?.front_mut().filter(|first| first.link == link)
    }

    /// The job's first file begins, if it has not.
    fn attached_next(&mut self, main: Key, job: JobId) {
        let first = self.attached_first(main, &job).filter(|s| s.sent.is_none());
        let Some(said) = first.map(|s| s.said(&job)) else { return };
        self.send(main, &said);
        self.attached_part(main, job, 0);
    }

    fn attached_part(&mut self, main: Key, job: JobId, part: u32) {
        let Some(first) = self.attached_first(main, &job) else { return };
        first.sent = Some((part, home::now()));
        match first.part(&job, part) {
            Ok(msg) => self.send(main, &msg),
            Err(why) => self.attached_end(main, job, Some(why)),
        }
    }

    /// The main has part `part` of piece `n`: the next. One out of turn changes nothing.
    fn attached_got(&mut self, main: Key, job: JobId, n: u64, part: u32) {
        let first = self.attached_first(main, &job);
        if first.is_some_and(|s| s.n == n && s.sent.is_some_and(|(at, _)| at == part) && !s.last(part)) {
            self.attached_part(main, job, part + 1);
        }
    }

    /// The job's first file is kept, or `why` not: its call is answered, and the next begins.
    fn attached_end(&mut self, main: Key, job: JobId, why: Option<String>) {
        let key = (main, job.clone());
        let Some(all) = self.attached.get_mut(&key) else { return };
        let ended = all.pop_front();
        if all.is_empty() {
            self.attached.remove(&key);
        }
        if let Some(Sending { call, .. }) = ended {
            let said = why.map_or(Ok("attached: the user sees it".into()), |why| Err(format!("not attached: {why}")));
            self.input(main, &job, Input::Attached { call, said });
        }
        self.attached_next(main, job);
    }

    /// Every file of a job whose main is gone, came back on another connection, or takes too long, fails at once:
    /// none is sent again by itself, and none waits its own minute.
    fn attached_due(&mut self, now: u64) {
        let mut due = Vec::new();
        for ((main, job), all) in &mut self.attached {
            let here = self.conns.get(main).map(|conn| conn.link);
            let first = all.front().filter(|s| here == Some(s.link));
            let late = first.and_then(|s| s.sent).is_some_and(|(_, at)| now.saturating_sub(at) > attach::WITHIN_MS);
            all.retain(|s| {
                let why = match here == Some(s.link) {
                    true if !late => return true,
                    true => "the user's machine did not answer",
                    false => "the user's machine went away meanwhile. Try again later, or go on",
                };
                due.push((*main, job.clone(), s.call.clone(), format!("not attached: {why}")));
                false
            });
        }
        self.attached.retain(|_, all| !all.is_empty());
        for (main, job, call, why) in due {
            self.input(main, &job, Input::Attached { call, said: Err(why) });
            self.attached_next(main, job);
        }
    }

    /// A job's agent asks something of its main: refused at once with none to answer.
    fn query(&mut self, main: Key, job: JobId, call: Call, query: msg::Query) {
        let takes = |conn: &&Conn| match query {
            msg::Query::Note { .. } => conn.notes,
            msg::Query::Machines | msg::Query::TaskNew { .. } => conn.queries,
        };
        let link = self.conns.get(&main).filter(takes).map(|conn| conn.link);
        match self.queries.asked((main, job.clone()), &query, call.clone(), link, home::now()) {
            Ok(n) => self.send(main, &ToMain::Query { job, n, query }),
            Err(why) => self.input(main, &job, Input::Attached { call, said: Err(why) }),
        }
    }

    /// Those whose main went away, or takes too long, fail: none is asked again by itself.
    fn queries_due(&mut self, now: u64) {
        let conns = &self.conns;
        let due = self.queries.due(now, |main| conns.get(main).map(|conn| conn.link));
        for ((main, job), call, why) in due {
            self.input(main, &job, Input::Attached { call, said: Err(why) });
        }
    }

    fn start(&mut self, main: Key, job: JobId, spec: Spec) {
        // Its worktree is on its way: it starts once it is there. Another under its id is refused, as below.
        let pending = match self.moves.get(&main) {
            Some(Move { job: of, stage: Stage::Landing { spec, .. }, .. }) if *of == job => Some(&**spec),
            _ => self.making.get(&(main, job.clone())).map(|making| &making.spec),
        };
        match pending.map(|pending| *pending == spec) {
            Some(true) => return,
            Some(false) => return self.reject(main, job, Rejection::Conflict),
            None => {}
        }
        self.start_in(main, job, spec, None);
    }

    /// `landed`: this shared folder, and the worktree made in it for the job (none could be: it works in the folder).
    fn start_in(&mut self, main: Key, job: JobId, spec: Spec, landed: Option<(String, Option<String>)>) {
        // A retry (its `Accepted` lost) gets the job's status, whatever the policy says now.
        if let Some(j) = self.jobs.get(&main, &job) {
            return match (j.spec == spec, j.state) {
                (true, state) => self.again(main, job, state),
                (false, _) => self.reject(main, job, Rejection::Conflict),
            };
        }
        if let Some(reason) = self.unstartable(main, &spec.runner, &spec.alias, spec.mode.as_deref(), spec.policy_rev) {
            return self.reject(main, job, reason);
        }
        if runner(&spec.runner).is_none() {
            return self.reject(main, job, Rejection::Runner);
        }
        // The main keeps to it: more may not fit a command line.
        use ottospace_core::workers::{MAX_TOLD, told_len};
        if spec.told.as_deref().is_some_and(|told| told_len(told) > MAX_TOLD) {
            return self.reject(main, job, Rejection::Policy);
        }
        let Some(path) = self.policy.folder(&spec.alias).map(|f| f.path.clone()) else {
            return self.reject(main, job, Rejection::Alias);
        };
        let no = |why: &str| Rejection::Work { why: why.into() };
        if spec.work.is_some() && self.policy.folder(&spec.alias).is_none_or(|f| !f.write) {
            return self.reject(main, job, no(READ_ONLY));
        }
        let dir = match (&spec.work, landed) {
            // The alias names another folder since: what landed is not in it.
            (_, Some((at, _))) if at != path => return self.reject(main, job, Rejection::Stale),
            (_, Some((_, dir))) => dir,
            // A folder no longer as granted: `launch` says so, and no git runs there.
            (None, None) => match spec.own.clone().filter(|_| spec.alias != HOME_ALIAS && still_granted(&path)) {
                Some(name) if self.home.may_grant(&path) => return self.make(main, job, spec, path, name),
                _ => None,
            },
            (Some(work), None) => {
                // Only into the folder its commits were asked of.
                let n = match self.moves.get(&main) {
                    Some(m) if m.job == job && m.path == path && matches!(m.stage, Stage::Coming(_)) => m.n,
                    _ => return self.reject(main, job, no("its work is not there: move it again")),
                };
                let pack = match self.moves.remove(&main).map(|m| m.stage) {
                    Some(Stage::Coming(pack)) => pack.pack(),
                    _ => None,
                };
                let Some(pack) = pack else {
                    return self.reject(main, job, no("its work did not arrive whole"));
                };
                let (tx, work, at, taken) = (self.tx.clone(), work.clone(), path.clone(), self.jobs.dirs(&path));
                let landing = std::thread::Builder::new().spawn(move || {
                    let dir = land::land(Path::new(&at), &work, pack, &taken);
                    let _ = tx.send(In::Landed { main, n, path: at, dir });
                });
                return match landing {
                    Ok(_) => {
                        let stage = Stage::Landing { spec: Box::new(spec), stopped: false };
                        self.moves.insert(main, Move { n, job, path, stage });
                    }
                    Err(e) => self.reject(main, job, no(&format!("no room for its work: {e}"))),
                };
            }
        };
        if self.accept(main, job.clone(), spec, path, dir) {
            self.launch(main, job, false);
        }
    }

    /// Journals a new job: whether it is one, to run now.
    fn accept(&mut self, main: Key, job: JobId, spec: Spec, path: String, dir: Option<String>) -> bool {
        let bind = Bind { path, dir, session: home::uuid(), token: hex(&home::random::<16>()) };
        match self.jobs.start(main, job.clone(), spec, bind, home::now()) {
            Start::Conflict => self.reject(main, job, Rejection::Conflict),
            Start::Again(state) => self.again(main, job, state),
            Start::New(record) => {
                // Journalled before it runs: a crash after this finds it and ends what it left.
                if self.journal.append(&record).is_err() {
                    self.reject(main, job, Rejection::Policy);
                    return false;
                }
                self.jobs.apply(&record);
                return true;
            }
        }
        false
    }

    /// Its worktree, made on a thread: the job starts once it is, or once none could be (`made`).
    fn make(&mut self, main: Key, job: JobId, spec: Spec, path: String, name: String) {
        self.moved += 1;
        let n = self.moved;
        let made = |dir| In::Made { main, job: job.clone(), n, path: path.clone(), dir };
        if self.policy.folder(&spec.alias).is_none_or(|f| !f.write) {
            let _ = self.tx.send(made(Err(READ_ONLY.into())));
        } else {
            let (tx, of, at, taken) = (self.tx.clone(), job.clone(), path.clone(), self.jobs.dirs(&path));
            let making = std::thread::Builder::new().spawn(move || {
                let dir = land::fresh(Path::new(&at), &name, &taken);
                let _ = tx.send(In::Made { main, job: of, n, path: at, dir });
            });
            if let Err(e) = making {
                let _ = self.tx.send(made(Err(e.to_string())));
            }
        }
        self.making.insert((main, job), Making { n, spec, stopped: false });
    }

    fn again(&mut self, main: Key, job: JobId, state: State) {
        self.first.remove(&(main, job.clone()));
        self.send(main, &ToMain::Accepted { job: job.clone() });
        if let State::Exited { code, signal } = state {
            self.send(main, &ToMain::Exited { job, code, signal });
        }
    }

    fn resume(&mut self, main: Key, job: JobId) {
        if self.live.get(&(main, job.clone())).is_some_and(|l| l.driver.is_some()) {
            return self.replay(main, &job);
        }
        let Some(j) = self.jobs.get(&main, &job) else { return self.reject(main, job, Rejection::Conflict) };
        let request = Request::Start {
            runner: &j.spec.runner,
            alias: &j.spec.alias,
            mode: j.spec.mode.as_deref(),
            policy_rev: self.policy.rev,
            data: &self.home.data(),
        };
        let bound = self.policy.folder(&j.spec.alias).is_some_and(|f| f.path == j.path);
        if !bound || self.policy.decide(&request, Origin::Main(main), self.host) != Decision::Allow {
            return self.reject(main, job, Rejection::Policy);
        }
        if let Some(record) = self.jobs.resume(main, job.clone(), home::now())
            && self.journal.append(&record).is_ok()
        {
            self.jobs.apply(&record);
            self.launch(main, job, true);
        }
    }

    /// Runs an accepted job's CLI under its guard, then sends the prompt (not on a resume).
    fn launch(&mut self, main: Key, job: JobId, resume: bool) {
        let Some(j) = self.jobs.get(&main, &job).cloned() else { return };
        // Nor one that now holds, or is in, the user's runner config (moved since it was granted).
        let level = of_job(&self.policy, &j).level(&j.spec.runner);
        let whole = j.spec.alias == HOME_ALIAS && level == Access::Full;
        if !still_granted(&j.path) || !(whole || self.home.may_grant(&j.path)) {
            eprintln!("job {}: {} is no longer the granted folder", job.0, j.path);
            return self.not_started(main, job, resume, "that folder was moved or deleted here");
        }
        // Its own worktree, by no link out of the shared folder.
        let cwd = j.cwd();
        self.stale(&cwd);
        // Nor one being removed.
        let going = self.reading.values().flatten().any(|at| inside(at, &cwd));
        if going || (j.dir.is_some() && !still_granted(&cwd)) {
            return self.not_started(main, job, resume, "its worktree was moved or deleted here");
        }
        let now = home::now();
        let start = if resume {
            agents::Start::Resume { id: j.session.clone() }
        } else {
            agents::Start::New { id: j.session.clone() }
        };
        let spawned = runner(&j.spec.runner)
            .and_then(|r| {
                // The worker's settings alone: a folder's allow rules, MCP servers or hooks never
                // reach past `Policy::decide`.
                let c = r.spec().confined?;
                let mut args = Vec::new();
                if let Some(f) = c.flags {
                    // Full access is told to the runner as asking: the answers are this worker's (`Policy::decide`).
                    let mode = f.auto.filter(|_| level == Access::Auto).unwrap_or(f.ask);
                    args.extend(f.args.iter().chain(mode).map(|f| f.to_string()));
                    args.extend([f.tools_flag.to_string(), self.tools(&j, f).join(",")]);
                }
                args.extend(ottospace_core::agents::effort_args(r, j.spec.effort.as_deref()));
                args.extend(j.spec.told.iter().flat_map(|text| ottospace_core::agents::told_args(r, text)));
                let write = whole || self.policy.folder(&j.spec.alias).is_some_and(|f| f.write);
                let conn = self.conns.get(&main);
                let attach = Tools {
                    // Only where a file may go and there is a main to take it (§12).
                    evidence: j.dir.is_some() && conn.is_some_and(|conn| conn.evidence),
                    queries: conn.is_some_and(|conn| conn.queries),
                    notes: conn.is_some_and(|conn| conn.notes),
                };
                let apps = crate::apps::CAN && !self.policy.apps.is_empty();
                let tools = agents::Tools { attach, apps };
                agents::confined(r, Path::new(&cwd), j.spec.model.as_deref(), &start, (level, write), args, tools)
            })
            .ok_or_else(|| std::io::Error::other("no structured mode"))
            .and_then(|(argv, wire)| {
                // macOS, Linux: under the guard (`guard.rs`); Windows: the CLI itself, in its Job Object.
                #[cfg(target_os = "macos")]
                let mut command = Command::new(std::env::current_exe()?);
                // This very binary, though an upgrade replaced its file (`current_exe` then names none).
                #[cfg(target_os = "linux")]
                let mut command = Command::new("/proc/self/exe");
                #[cfg(unix)]
                command.arg("guard").arg("--").arg(argv.program);
                #[cfg(windows)]
                let mut command = Command::new(argv.program);
                command.args(&argv.args);
                command.current_dir(&cwd);
                // Its config folder the worker's own, signed in (`signin`): never the user's
                // settings, never a token in the job's environment.
                let r = runner(&j.spec.runner).ok_or_else(|| std::io::Error::other("no runner"))?;
                let session = resume.then_some(j.session.as_str());
                let (var, dir) = signin::config(self.home, r, now, session).map_err(std::io::Error::other)?;
                // The user's own, first: none is ever the runner's sign-in or its config folder.
                let given =
                    variables::load(self.home).map_err(|e| std::io::Error::other(format!("its variables: {e}")))?;
                signin::scrub(&mut command);
                command.envs(given.into_iter().map(|v| (v.name, v.value)));
                // One given for another runner's service (`OPENAI_API_KEY`, for tests) stays.
                r.spec().confined.iter().flat_map(|c| c.sign_in.env).for_each(|var| drop(command.env_remove(var)));
                command.env(var, dir);
                self.spawn(&j, command, wire)
            });
        match spawned {
            Ok(driver) => {
                eprintln!("job {} started in {}", job.0, j.spec.alias);
                self.send(main, &ToMain::Accepted { job: job.clone() });
                if !resume {
                    let images = self.first.remove(&(main, job.clone())).unwrap_or_default();
                    let _ = driver.send(Input::Send { text: j.spec.prompt.clone(), images });
                }
                // A resumed job's events go on from its old numbers. Gone (acked, or a restart):
                // from above any this job had, its start time ×1000, so the main never takes a
                // new event for one it has.
                let mut live = Live::new(Some(driver), now);
                // A run ended by a restart's recovery numbered nothing here: as gone.
                match self.live.remove(&(main, job.clone())) {
                    Some(old) if old.seq > 0 || !resume => {
                        (live.seq, live.acked, live.ring) = (old.seq, old.acked, old.ring)
                    }
                    _ if resume => (live.seq, live.acked) = (now.saturating_mul(1000), now.saturating_mul(1000)),
                    _ => {}
                }
                self.live.insert((main, job), live);
            }
            Err(e) => {
                eprintln!("job {} failed to start: {e}", job.0);
                self.not_started(main, job, resume, &e.to_string());
            }
        }
    }

    /// A job that ends before it began, and why in its conversation: signed out, say. Numbered above a
    /// resumed job's old events.
    fn not_started(&mut self, main: Key, job: JobId, resume: bool, why: &str) {
        self.first.remove(&(main, job.clone()));
        self.send(main, &ToMain::Accepted { job: job.clone() });
        let now = home::now();
        let live = self.live.entry((main, job.clone())).or_insert_with(|| Live::new(None, now));
        if resume && live.seq == 0 {
            (live.seq, live.acked) = (now.saturating_mul(1000), now.saturating_mul(1000));
        }
        self.emit(main, &job, msg::Event::Note { text: format!("Not started. The worker says: {why}") });
        self.exited(main, job, None, None);
    }

    /// The job's process under its mark: every process it starts inherits it on fd 4 (`tree`). The
    /// worker holds it only until the spawn, so no sweep of the job finds the worker.
    #[cfg(unix)]
    fn spawn(&self, j: &Job, mut command: Command, wire: Box<dyn agents::Wire>) -> std::io::Result<Driver> {
        let path = tree::mark_path(self.home, &j.token);
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let mark = home::private().write(true).create(true).truncate(false).open(&path)?;
        let (lifeline, fd) = (self.lifeline, mark.as_raw_fd());
        // SAFETY: `fcntl`, `dup2` and `close` are async-signal-safe. Both are copied above
        // 10 first: either may already sit on fd 3 or 4 (a `dup2` would clobber the other,
        // or, onto itself, keep close-on-exec); `dup2` clears close-on-exec on the copy.
        unsafe {
            command.pre_exec(move || {
                let high = [libc::fcntl(lifeline, libc::F_DUPFD, 10), libc::fcntl(fd, libc::F_DUPFD, 10)];
                for (from, to) in high.into_iter().zip([LIFELINE, tree::MARK_FD]) {
                    if from == -1 || libc::dup2(from, to) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    libc::close(from);
                }
                Ok(())
            });
        }
        // Not `spawn`: it would lose the `pre_exec` above on macOS. No Chromium here, so a fork is safe.
        let driver = Driver::spawn_std(command, wire);
        drop(mark);
        driver
    }

    /// The job's process in a Job Object of its own (`ottospace-agents`' driver): no descendant
    /// leaves it, `kill` ends them all, and the worker's end (a crash too) closes it, which ends
    /// them (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
    #[cfg(windows)]
    fn spawn(&self, _: &Job, command: Command, wire: Box<dyn agents::Wire>) -> std::io::Result<Driver> {
        Driver::spawn(command, wire)
    }

    /// The runner's tools for a job: its file tools and questions, the network's and the shell's
    /// only when the policy could let one through. Each request is still decided as it comes.
    fn tools(&self, j: &Job, c: ottospace_core::runner::Flags) -> Vec<&'static str> {
        let open = |tool| {
            let request = Request::Tool { runner: &j.spec.runner, alias: &j.spec.alias, bound: &j.path, tool };
            !matches!(of_job(&self.policy, j).decide(&request, Origin::Main(j.main), self.host), Decision::Deny(_))
        };
        let mut tools: Vec<&'static str> = c.files.iter().chain(c.asks).copied().collect();
        if open(Tool::Network) {
            tools.extend(c.web);
        }
        if open(Tool::Shell) {
            tools.extend(c.shell);
        }
        tools
    }

    fn input(&mut self, main: Key, job: &JobId, input: Input) {
        if let Some(driver) = self.live.get(&(main, job.clone())).and_then(|l| l.driver.as_ref()) {
            let _ = driver.send(input);
        }
    }

    fn poll_jobs(&mut self) {
        let mut events = Vec::new();
        for ((main, job), live) in &self.live {
            if let Some(driver) = &live.driver {
                while let Ok(e) = driver.events().try_recv() {
                    events.push((*main, job.clone(), e));
                }
            }
        }
        for (main, job, event) in events {
            self.event(main, job, event);
        }
    }

    fn event(&mut self, main: Key, job: JobId, event: agents::Event) {
        // A session the runner named itself: a resume goes on with that one.
        if let agents::Event::Started { session: Some(session), .. } = &event
            && self.jobs.get(&main, &job).is_some_and(|j| {
                runner(&j.spec.runner).is_some_and(|r| !r.spec().chooses_session()) && j.session != *session
            })
        {
            let record = Record::Session { main, job: job.clone(), session: session.clone() };
            if self.journal.append(&record).is_ok() {
                self.jobs.apply(&record);
            }
        }
        match convert::carry(event) {
            Carried::Ev(ev) => self.emit(main, &job, ev),
            Carried::Dropped => {}
            Carried::Limits { windows, whole } => {
                if let Some(live) = self.live.get_mut(&(main, job.clone())) {
                    live.limits.retain(|w| !windows.iter().any(|new| new.mins == w.mins));
                    live.limits.extend(windows.iter().cloned());
                }
                if self.conns.get(&main).is_some_and(|conn| conn.limits) {
                    self.send(main, &ToMain::Limits { job, windows, whole });
                }
            }
            Carried::Ask { ticket, tool, station, label, detail, questions } => {
                self.ask(main, job, ticket, (tool, station, label, detail, questions));
            }
            Carried::Apps(call, ask) => self.see(main, job, call, ask),
            Carried::Attach(call, file) => self.attach(main, job, call, file),
            Carried::Query(call, query) => self.query(main, job, call, query),
            Carried::Closed(ticket) => {
                let Some(live) = self.live.get_mut(&(main, job.clone())) else { return };
                let closed: Vec<Ticket> =
                    live.tickets.iter().filter(|(_, (t, _))| *t == ticket).map(|(k, _)| *k).collect();
                closed.iter().for_each(|t| drop(live.tickets.remove(t)));
                for t in closed {
                    self.approvals.close(t);
                    self.emit(main, &job, msg::Event::PermissionClosed { ticket: t });
                }
            }
            Carried::Exited { code, signal } => self.exited(main, job, code, signal),
        }
    }

    fn emit(&mut self, main: Key, job: &JobId, event: msg::Event) {
        let Some(live) = self.live.get_mut(&(main, job.clone())) else { return };
        live.seq += 1;
        if let msg::Event::Text { text } = &event {
            live.last_text = text.clone();
        }
        match event {
            msg::Event::TurnStarted | msg::Event::TextDelta { .. } | msg::Event::ToolStart { .. } => live.turn = true,
            msg::Event::TurnFinished { .. } => live.turn = false,
            _ => {}
        }
        live.ring.push_back((live.seq, event.clone()));
        if live.ring.len() > RING {
            live.ring.pop_front();
        }
        let seq = live.seq;
        self.send(main, &ToMain::Ev { job: job.clone(), seq, event });
    }

    /// A permission request: the policy says who answers. The main is asked only what the
    /// policy lets it allow; the rest is denied here, and the runner told why.
    fn ask(
        &mut self,
        main: Key,
        job: JobId,
        ticket: agents::Ticket,
        what: (String, Station, String, String, Vec<msg::Question>),
    ) {
        let (tool, station, label, detail, questions) = what;
        let Some(j) = self.jobs.get(&main, &job).cloned() else { return };
        let policy = of_job(&self.policy, &j);
        let full = ticket.full().text().to_string();
        // Its station's own decision (a command is the shell's, whatever paths it names), then
        // each path's: the worst stands.
        let tool_of = match station {
            Station::Files => None,
            Station::Shell => Some(Tool::Shell),
            Station::Network => Some(Tool::Network),
            Station::Apps => Some(Tool::App(&label)),
            _ => Some(Tool::Other),
        };
        let mut worst = (Decision::Allow, None);
        let mut fold = |d: (Decision, Option<&'static str>)| {
            if worst.0.worst(d.0) != worst.0 {
                worst = d;
            }
        };
        if let Some(tool) = tool_of {
            if station == Station::Apps {
                self.read_lock();
            }
            let request = Request::Tool { runner: &j.spec.runner, alias: &j.spec.alias, bound: &j.path, tool };
            fold((policy.decide(&request, Origin::Main(main), self.host), None));
        }
        // Every request's input is looked at for paths, whatever its station. Not under full access, where a
        // command reaches any file unasked.
        let named = match policy.level(&j.spec.runner) {
            Access::Full => paths::Files::None,
            // What is typed in another app may be a path: the app's to open, and shown to who approves it.
            _ if ticket.act().is_some() => paths::Files::None,
            _ => paths::files(&tool, &full, station == Station::Files),
        };
        match named {
            paths::Files::Unchecked => fold((Decision::Deny(Why::OutsideFolder), None)),
            paths::Files::None => {}
            paths::Files::Paths(list, write) => {
                let cwd = j.cwd();
                for path in list {
                    let d = match paths::canonical(&cwd, &path) {
                        None => (Decision::Deny(Why::OutsideFolder), None),
                        // A moved task keeps to its own worktree, not the checkout around it.
                        Some(p) if j.dir.is_some() && !ottospace_core::paths::inside(&cwd, &p) => {
                            (Decision::Deny(Why::OutsideFolder), None)
                        }
                        // The worker's own files (keys, pins, journal, policy, runner config).
                        Some(p) if self.home.holds(&p) => {
                            (Decision::Deny(Why::OutsideFolder), Some("the worker's own files are not a job's"))
                        }
                        // The runner's own settings: a job that rewrote them would widen its next run.
                        Some(p) if write && paths::runner_config(&j.path, &p) => {
                            (Decision::Deny(Why::ReadOnly), Some("runner settings and instructions are the worker's"))
                        }
                        Some(p) => {
                            let tool = Tool::Files { path: &p, write };
                            let request =
                                Request::Tool { runner: &j.spec.runner, alias: &j.spec.alias, bound: &j.path, tool };
                            (policy.decide(&request, Origin::Main(main), self.host), None)
                        }
                    };
                    fold(d);
                }
            }
        }
        let (mut decision, mut reason) = worst;
        if decision == Decision::AskMain && full.len() > SHOWN_MAX {
            (decision, reason) = (Decision::Deny(Why::Invalid("too long to show the main")), None);
        }
        match decision {
            Decision::Allow => self.allow(main, &job, ticket),
            Decision::AskMain => {
                // This run's nonce in it: an answer from before a restart (whose tickets restart
                // at 1) matches nothing now.
                let digest = ottospace_link::digest(&[&self.nonce[..], full.as_bytes()].concat());
                let app = station == Station::Apps;
                let pending =
                    Pending { main, job: job.clone(), digest, policy_rev: self.policy.rev, who: Who::Main, app };
                let t = self.approvals.raise(pending);
                // The whole request, as digested: the main approves what it sees.
                let shown = msg::Pending { ticket: t, digest, tool, label, detail: full, questions };
                let Some(live) = self.live.get_mut(&(main, job.clone())) else { return };
                live.tickets.insert(t, (ticket, shown));
                let pending = live.tickets.values().map(|(_, p)| p.clone()).collect();
                self.emit(main, &job, msg::Event::Permission { ticket: t });
                self.send(main, &ToMain::Pending { job, pending });
            }
            // Headless: a local question has nobody to answer it (`NobodyHere`).
            Decision::AskLocal | Decision::Deny(_) => {
                let why = match decision {
                    Decision::Deny(why) => why,
                    _ => Why::NobodyHere,
                };
                let text = reason.unwrap_or(why.text());
                let message = Some(format!("The worker's policy denied this: {text}."));
                self.input(main, &job, Input::Answer { ticket, answer: agents::Answer::Deny { message } });
                let reason = text.into();
                self.emit(main, &job, msg::Event::AutoDenied { tool, label, reason, detail });
            }
        }
    }

    /// `ticket` allowed: an act in another app is noted, for its call to be done.
    fn allow(&mut self, main: Key, job: &JobId, ticket: agents::Ticket) {
        if let Some((live, act)) = self.live.get_mut(&(main, job.clone())).zip(ticket.act()) {
            live.allowed.push(act.clone());
        }
        self.input(main, job, Input::Answer { ticket, answer: agents::Answer::Allow });
    }

    fn answer(&mut self, main: Key, a: msg::Answer) {
        // Of its kind (a question's answers, one each), checked before the ticket is spent.
        let shown = self.live.get(&(main, a.job.clone())).and_then(|l| l.tickets.get(&a.ticket)).map(|(_, p)| p);
        let fits = shown.is_some_and(|p| match &a.answer {
            msg::Reply::Allow => p.questions.is_empty(),
            msg::Reply::Deny { .. } => true,
            // Each of its question's options, one alone unless it takes several.
            msg::Reply::Questions { answers } => {
                let chosen = |(q, c): (&msg::Question, &msg::Chosen)| {
                    c.options.iter().all(|o| *o < q.options.len()) && (q.multi || c.options.len() <= 1)
                };
                !p.questions.is_empty()
                    && answers.len() == p.questions.len()
                    && p.questions.iter().zip(answers).all(chosen)
            }
        });
        if !fits || !self.admits(main, &a) {
            return self.reject(main, a.job, Rejection::Stale);
        }
        let Some((ticket, _)) = self.live.get_mut(&(main, a.job.clone())).and_then(|l| l.tickets.remove(&a.ticket))
        else {
            return;
        };
        let answer = match a.answer {
            msg::Reply::Allow => return self.allow(main, &a.job, ticket),
            msg::Reply::Deny { message } => agents::Answer::Deny { message },
            msg::Reply::Questions { answers } => agents::Answer::Questions(
                answers
                    .into_iter()
                    .map(|c| ottospace_core::ask::Chosen { options: c.options, other: c.other })
                    .collect(),
            ),
        };
        self.input(main, &a.job, Input::Answer { ticket, answer });
    }

    /// Whether an answer stands, its ticket then spent: bound to its request, and an app tool's
    /// never while locked (read now: `lock_changed` voids it).
    fn admits(&mut self, main: Key, a: &msg::Answer) -> bool {
        if self.approvals.get(a.ticket).is_some_and(|p| p.main == main && p.app) {
            self.read_lock();
        }
        if self.approvals.get(a.ticket).is_some_and(|p| p.main == main)
            && !self.approvals.open(a.ticket, self.host.locked)
        {
            self.void(main, a.ticket, "The screen is locked: app control is paused.");
            return false;
        }
        let bound = approvals::Answer { ticket: a.ticket, job: &a.job, digest: &a.digest, policy_rev: a.policy_rev };
        self.approvals.answer(Origin::Main(main), &bound, self.policy.rev).is_ok()
    }

    /// The job's process ended: journalled, its approvals void, the main told.
    fn exited(&mut self, main: Key, job: JobId, code: Option<i32>, signal: Option<i32>) {
        // Swept before the exit is journalled: a crash in between leaves it running in the
        // journal, so the next start sweeps it again.
        let token = self.jobs.get(&main, &job).filter(|j| j.state == State::Accepted).map(|j| j.token.clone());
        let survivors = token.map(|token| sweep(self.home, &token, || ())).unwrap_or_default();
        if let Some(record) = self.jobs.exited(main, job.clone(), code, signal, home::now()) {
            let _ = self.journal.append(&record);
            self.jobs.apply(&record);
        }
        self.approvals.end_job(&main, &job);
        // Its files go no further, and no agent waits for their answers.
        self.attached.remove(&(main, job.clone()));
        self.queries.keep(|of| *of != (main, job.clone()));
        let live = self.live.entry((main, job.clone())).or_insert_with(|| Live::new(None, 0));
        live.driver = None;
        live.tickets.clear();
        live.exit = Some((code, signal));
        // What the guard left, if the guard itself was killed.
        if !survivors.is_empty() {
            let pids = survivors.iter().map(|p| *p as u32).collect();
            self.send(main, &ToMain::Survivors { job: job.clone(), pids });
        }
        eprintln!("job {} exited ({code:?}, {signal:?})", job.0);
        self.send(main, &ToMain::Exited { job, code, signal });
    }

    /// Ends a job's every process the worker can find. Returns the survivors: never "stopped"
    /// while one is listed.
    fn stop(&mut self, main: Key, job: &JobId) -> Vec<i32> {
        // Its work is landing: it never starts (`landed`).
        if let Some(Move { job: of, stage: Stage::Landing { stopped, .. }, .. }) = self.moves.get_mut(&main)
            && of == job
        {
            *stopped = true;
        }
        if let Some(making) = self.making.get_mut(&(main, job.clone())) {
            making.stopped = true;
        }
        let Some(token) = self.jobs.get(&main, job).filter(|j| j.state == State::Accepted).map(|j| j.token.clone())
        else {
            return Vec::new();
        };
        let mut driver = self.live.get_mut(&(main, job.clone())).and_then(|l| l.driver.take());
        let mut unkilled = None;
        let mut survivors = sweep(self.home, &token, || {
            if let Some(d) = driver.as_mut()
                && d.kill().is_err()
                && !d.reaped()
            {
                unkilled = Some(d.pid() as i32);
            }
        });
        // Its kill failed: never said stopped (on Windows the sweep finds no marked process).
        survivors.extend(unkilled.filter(|p| !survivors.contains(p)));
        // Its last events, then its exit, as the driver reports them.
        if let Some(d) = driver {
            let mut events = Vec::new();
            while let Ok(e) = d.events().recv_timeout(Duration::from_secs(5)) {
                let last = matches!(e, agents::Event::Exited { .. });
                events.push(e);
                if last {
                    break;
                }
            }
            if let Some(live) = self.live.get_mut(&(main, job.clone())) {
                live.driver = Some(d);
            }
            for e in events {
                self.event(main, job.clone(), e);
            }
        }
        if self.jobs.get(&main, job).is_some_and(|j| j.state == State::Accepted) {
            self.exited(main, job.clone(), None, KILLED);
        }
        if !survivors.is_empty() {
            eprintln!("job {}: {} processes survive: {survivors:?}", job.0, survivors.len());
            self.send(
                main,
                &ToMain::Survivors { job: job.clone(), pids: survivors.iter().map(|p| *p as u32).collect() },
            );
        }
        survivors
    }

    fn leases(&mut self, now: u64) {
        let limit = self.policy.offline_limit;
        let mut due = Vec::new();
        for (key, live) in &mut self.live {
            if live.driver.is_some()
                && let Some(d) = live.lease.due(now, limit)
            {
                due.push((key.clone(), d));
            }
        }
        for ((main, job), d) in due {
            match d {
                Due::Interrupt => {
                    eprintln!("job {}: no renewal for the offline limit: interrupted", job.0);
                    self.input(main, &job, Input::Interrupt);
                }
                Due::Kill => {
                    eprintln!("job {}: lease expired: ended", job.0);
                    self.stop(main, &job);
                }
            }
        }
    }

    fn vitals(&mut self, main: Key) {
        let jobs = self
            .live
            .iter()
            .filter(|((m, _), l)| *m == main && l.driver.is_some())
            .map(|((_, j), _)| j.clone())
            .collect();
        let ram = load::ram();
        // A test run's own figure: how busy the machine it runs on is decides nothing in it.
        let given = std::env::var("OTTOSPACE_E2E_LOAD").ok().filter(|_| Home::test_run());
        let given = given.and_then(|percent| percent.parse().ok());
        let v = msg::Vitals {
            cpu: given.unwrap_or(self.load.cpu),
            cores: self.load.cores.clone(),
            memory: given.unwrap_or_else(|| ottospace_core::load::share(ram.0, ram.1)),
            ram,
            disk: shared_disk(&self.policy),
            on_battery: false,
            locked: self.host.locked,
            jobs,
        };
        self.send(main, &ToMain::Vitals(v));
    }

    /// Ends the main's jobs, voids its approvals, then journals it and drops its pin. `Err`: not
    /// on disk, so a restart would dial it again.
    fn forget(&mut self, main: Key) -> Result<Vec<i32>, String> {
        let (running, record) = self.jobs.forget(main, home::now());
        let mut survivors = Vec::new();
        for job in running {
            survivors.extend(self.stop(main, &job));
        }
        self.approvals.forget(&main);
        self.moves.remove(&main);
        self.making.retain(|(m, _), _| *m != main);
        self.live.retain(|(m, _), _| *m != main);
        self.attached.retain(|(m, _), _| *m != main);
        self.queries.keep(|(m, _)| *m != main);
        self.first.retain(|(m, _), _| *m != main);
        let journalled = self.journal.append(&record).map_err(|e| format!("journal: {e}"));
        self.jobs.apply(&record);
        if let Some(conn) = self.conns.remove(&main) {
            let _ = conn.stream.shutdown(Shutdown::Both);
        }
        let mut s = lock(&self.shared);
        let pairing = s.mains.remove(&main).map(|m| m.pin.pairing).unwrap_or_default();
        s.refused.remove(&main);
        drop(s);
        self.forgotten.insert(main, pairing);
        journalled?;
        self.home.remove_main(&main, &pairing)?;
        Ok(survivors)
    }

    /// Jobs the journal says run: their processes outlived a worker that died. Ended now.
    fn recover(&mut self) {
        let running: Vec<(Key, JobId, String)> =
            self.jobs.running().map(|j| (j.main, j.id.clone(), j.token.clone())).collect();
        for (main, job, token) in running {
            let survivors = sweep(self.home, &token, || ());
            if !survivors.is_empty() {
                eprintln!("job {}: {} processes from before survive: {survivors:?}", job.0, survivors.len());
            }
            self.exited(main, job, None, None);
        }
    }

    /// Locked: app control paused (`Policy::decide` denies app tools); shell jobs go on, as a
    /// dedicated worker's must. The mains hear it in `Vitals`.
    fn lock_changed(&mut self, locked: bool) {
        if locked == self.host.locked {
            return;
        }
        self.host.locked = locked;
        if locked {
            for t in self.approvals.lock() {
                self.close_ticket(t, "The screen locked: app control is paused.");
            }
        }
        let (screen, apps) = if locked { ("locked", "paused") } else { ("unlocked", "resumed") };
        eprintln!("screen {screen}: app control {apps}");
        for main in self.conns.keys().copied().collect::<Vec<_>>() {
            self.vitals(main);
        }
    }

    fn hello_changed(&mut self) {
        let mut s = lock(&self.shared);
        s.hello.aliases = self.policy.folders.iter().map(|f| f.alias.clone()).collect();
        s.hello.access = self.policy.access.iter().map(|(r, a)| (r.clone(), a.id().to_string())).collect();
        s.policy = self.policy.clone();
        // An older main knows this alone, and one runner.
        s.hello.full = self.policy.level("claude") == Access::Full;
        s.hello.apps = self.policy.apps.clone();
        s.hello.policy_rev = self.policy.rev;
        s.hello.offline_limit = self.policy.offline_limit;
    }

    fn control(&mut self, req: Req) -> Reply {
        match req {
            Req::Status => {
                let s = lock(&self.shared);
                let mut lines: Vec<String> = s
                    .mains
                    .iter()
                    .map(|(k, m)| {
                        let up = if self.conns.contains_key(k) {
                            "connected"
                        } else if s.refused.get(k) == Some(&m.pin.pairing) {
                            "refused by the main: pair again"
                        } else {
                            "offline"
                        };
                        format!(
                            "main {} [fp:{}] ({}): {up}, pin {:?}",
                            m.name,
                            home::fingerprint(&m.pin.peer),
                            m.listed(),
                            m.pin.state
                        )
                    })
                    .collect();
                let now = home::now();
                for ((_, job), live) in &self.live {
                    let state = if live.driver.is_some() {
                        format!("running, lease {} s left", live.lease.left(now, self.policy.offline_limit) / 1000)
                    } else {
                        "exited".into()
                    };
                    lines.push(format!("job {}: {state}", job.0));
                }
                Reply::ok(lines.join("\n"))
            }
            Req::State => {
                let s = lock(&self.shared);
                let mains = s
                    .mains
                    .iter()
                    .map(|(k, m)| MainRow {
                        name: m.name.clone(),
                        fingerprint: home::fingerprint(k),
                        key: hex(k),
                        addr: m.addr.clone(),
                        others: m.others.clone(),
                        connected: self.conns.contains_key(k),
                        refused: s.refused.get(k) == Some(&m.pin.pairing),
                        pending: m.pin.state == PinState::Pending,
                    })
                    .collect();
                let now = home::now();
                let jobs = self
                    .live
                    .iter()
                    .map(|((main, job), live)| JobRow {
                        cwd: self.jobs.get(main, job).map(|j| j.cwd()).unwrap_or_default(),
                        waiting: live.tickets.len(),
                        turn: live.turn,
                        id: job.0.clone(),
                        main: s.mains.get(main).map_or_else(|| "?".into(), |m| m.name.clone()),
                        main_key: hex(main),
                        alias: self.jobs.get(main, job).map(|j| j.spec.alias.clone()).unwrap_or_default(),
                        running: live.driver.is_some(),
                        lease_left: live.driver.is_some().then(|| live.lease.left(now, self.policy.offline_limit)),
                    })
                    .collect();
                let runners = s.hello.runners.clone();
                let state = Shown { mains, jobs, policy: self.policy.clone(), locked: self.host.locked, runners };
                Reply { state: Some(Box::new(state)), ..Reply::ok("") }
            }
            Req::Stop { job, main } => {
                let of = match main.map(|m| home::find_main(lock(&self.shared).mains.values(), &m)).transpose() {
                    Ok(of) => of,
                    Err(e) => return Reply::err(e),
                };
                let running = self.live.iter().filter(|(_, l)| l.driver.is_some()).map(|(k, _)| k.clone());
                let landing = self.moves.iter().filter(|(_, m)| matches!(m.stage, Stage::Landing { .. }));
                let targets: Vec<(Key, JobId)> = running
                    .chain(landing.map(|(main, m)| (*main, m.job.clone())))
                    .chain(self.making.keys().cloned())
                    .filter(|(m, j)| job.as_ref().is_none_or(|want| j.0 == *want) && of.is_none_or(|of| *m == of))
                    .collect();
                if targets.is_empty() {
                    return Reply::err("no such running job");
                }
                let mut survivors = Vec::new();
                for (main, j) in targets {
                    survivors.extend(self.stop(main, &j));
                }
                Reply::ended(&survivors)
            }
            Req::Forget { main } => {
                let found = home::find_main(lock(&self.shared).mains.values(), &main);
                match found {
                    Ok(key) => match self.forget(key) {
                        Ok(survivors) => Reply::ended(&survivors),
                        Err(e) => Reply::err(format!("its jobs ended, but it is not forgotten on disk: {e}")),
                    },
                    Err(e) => Reply::err(e),
                }
            }
            Req::Policy { policy, base } => {
                let Some(policy) = policy else {
                    return Reply::ok(serde_json::to_string_pretty(&self.policy).unwrap_or_default());
                };
                if base.is_some_and(|b| b != self.policy.rev) {
                    let rev = self.policy.rev;
                    return Reply::err(format!(
                        "the policy changed meanwhile (revision {rev}): not saved; edit it again"
                    ));
                }
                let policy = match control::checked(&self.home, *policy, &self.policy) {
                    Ok(policy) => policy,
                    Err(why) => return Reply::err(why),
                };
                // Saved before it applies: a restart never comes back to the old one.
                let mut next = self.policy.clone();
                match next.change(policy, Origin::Local, self.host, &self.home.data()) {
                    Ok(rev) => {
                        if let Err(e) = self.home.save_policy(&next) {
                            return Reply::err(format!("not saved, not applied: {e}"));
                        }
                        if next.only_adds(&self.policy) {
                            self.approvals.rebase(next.rev);
                        }
                        let was = std::mem::replace(&mut self.policy, next);
                        self.hello_changed();
                        let survivors = self.policy_changed(&was);
                        // Connected mains hear the new aliases and revision on their next `Hello`.
                        for (_, conn) in std::mem::take(&mut self.conns) {
                            let _ = conn.stream.shutdown(Shutdown::Both);
                        }
                        match survivors.is_empty() {
                            true => Reply::ok(format!("policy revision {rev}")),
                            false => Reply::err(format!(
                                "saved as policy revision {rev}, but {} processes of the tasks it ends survive: {survivors:?}",
                                survivors.len()
                            )),
                        }
                    }
                    Err(why) => Reply::err(why.text()),
                }
            }
        }
    }

    /// An approval voided here: the runner told no, the main that it closed.
    fn void(&mut self, main: Key, t: Ticket, why: &str) {
        if self.approvals.get(t).is_some_and(|p| p.main == main) {
            self.approvals.close(t);
        }
        self.close_ticket(t, why);
    }

    /// A ticket already out of `approvals`: its runner request denied, `PermissionClosed` sent.
    fn close_ticket(&mut self, t: Ticket, why: &str) {
        let found = self.live.iter_mut().find_map(|(k, l)| l.tickets.remove(&t).map(|(ticket, _)| (k.clone(), ticket)));
        let Some(((main, job), ticket)) = found else { return };
        let message = Some(why.to_string());
        self.input(main, &job, Input::Answer { ticket, answer: agents::Answer::Deny { message } });
        self.emit(main, &job, msg::Event::PermissionClosed { ticket: t });
    }

    /// Answers raised under the old policy are stale: each is denied, and the runner told. A
    /// running job whose folder is no longer granted as it was bound is stopped; with its runner's
    /// level lower than it `was`, too, or one that runs unasked when the shell or the network was.
    /// Those that could not be.
    fn policy_changed(&mut self, was: &Policy) -> Vec<i32> {
        // Nor does work go whose folder is no longer granted.
        let of = self.moves.iter().filter(|(main, on)| self.granted(**main, &on.job).is_err());
        let of = of.map(|(main, _)| *main).collect();
        self.unmove(of, "its folder is no longer shared there, or is read only");
        // The shell or the network let nothing through now: a job that runs unasked would not hear of it.
        let shut = |j: &Job| {
            let open = |policy: &Policy, tool| {
                let request = Request::Tool { runner: &j.spec.runner, alias: &j.spec.alias, bound: &j.path, tool };
                !matches!(of_job(policy, j).decide(&request, Origin::Main(j.main), self.host), Decision::Deny(_))
            };
            [Tool::Shell, Tool::Network].into_iter().any(|tool| open(was, tool) && !open(&self.policy, tool))
        };
        let unbound: Vec<(Key, JobId)> = self
            .jobs
            .running()
            .filter(|j| {
                let runner = &j.spec.runner;
                let level = of_job(was, j).level(runner);
                // Its runner's default lowered: a level of its own picked before that goes with it.
                let lowered = self.policy.level(runner) < was.level(runner) && self.policy.level(runner) < level;
                lowered
                    || of_job(&self.policy, j).level(runner) < level
                    || (level != Access::Ask && shut(j))
                    || self.policy.folder(&j.spec.alias).is_none_or(|f| f.path != j.path)
            })
            .map(|j| (j.main, j.id.clone()))
            .collect();
        let mut survivors = Vec::new();
        for (main, job) in unbound {
            eprintln!("job {}: what it ran under is no longer granted: stopped", job.0);
            survivors.extend(self.stop(main, &job));
        }
        for t in self.approvals.stale(self.policy.rev) {
            let Some(p) = self.approvals.close(t) else { continue };
            let Some((ticket, _)) = self.live.get_mut(&(p.main, p.job.clone())).and_then(|l| l.tickets.remove(&t))
            else {
                continue;
            };
            let message = Some("The worker's policy changed: ask again.".to_string());
            self.input(p.main, &p.job, Input::Answer { ticket, answer: agents::Answer::Deny { message } });
            self.emit(p.main, &p.job, msg::Event::PermissionClosed { ticket: t });
        }
        survivors
    }
}

/// `login claude`: the runner's own sign-in (`SignIn::login`), run with its config folder the
/// worker's: jobs use it first, the user's own sign-in (`signin`) only without it. Once per runner.
pub(crate) fn login(home: &Home, name: &str) -> Result<(), String> {
    let r = runner(name).ok_or_else(|| format!("{name}: not a runner the worker can confine"))?;
    let c = r.spec().confined.ok_or("not confined")?;
    let args = c.sign_in.login;
    let program = r.spec().terminal.program;
    let dir = signin::dir(home, program)?;
    let status =
        Command::new(program).args(args).env(c.config_env, &dir).status().map_err(|e| format!("{program}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{program} {}: {status}", args.join(" "))) }
}

/// `signed-in claude`: whether a job started now finds a sign-in, as a job looks for it.
pub(crate) fn signed_in(home: &Home, name: &str) -> Result<(), String> {
    let r = runner(name).ok_or_else(|| format!("{name}: not a runner the worker can confine"))?;
    let yes = signin::ready(home, r, home::now())?;
    println!("signed-in:{}", if yes { "yes" } else { "no" });
    Ok(())
}

/// `policy` as `j` has it: at the level it was started with (`Policy::of_job`).
fn of_job(policy: &Policy, j: &Job) -> Policy {
    policy.of_job(&j.spec.runner, j.spec.mode.as_deref(), Origin::Main(j.main))
}

/// A runner the worker can confine (`RunnerSpec::confined`): others are refused.
pub(crate) fn runner(name: &str) -> Option<RunnerId> {
    RunnerId::ALL.into_iter().find(|r| r.spec().terminal.program == name && r.spec().confined.is_some())
}

/// The folder as granted, not something swapped in since (a link put in its place). Windows:
/// `folder`, which reaches no share on the way (a junction to one put above it).
fn still_granted(path: &str) -> bool {
    #[cfg(windows)]
    let found = paths::folder(path);
    #[cfg(unix)]
    let found = ottospace_moves::disk::real(Path::new(path));
    found.as_deref() == Some(path)
}

/// Free and total bytes where the shared folders are: the volume with the least free, as the
/// one a job may fill first; `(0, 0)`: none shared or read. Read on a thread of its own, one at a
/// time, so a hung network mount never holds this loop (Stop, leases): the last reading.
fn shared_disk(policy: &Policy) -> (u64, u64) {
    static LAST: Mutex<((u64, u64), bool)> = Mutex::new(((0, 0), false));
    let mut last = lock(&LAST);
    if !last.1 {
        last.1 = true;
        let paths: Vec<String> = policy.folders.iter().chain(policy.whole()).map(|f| f.path.clone()).collect();
        std::thread::spawn(move || {
            let read = paths.iter().filter(|p| still_granted(p)).map(|p| disk(Path::new(p)));
            *lock(&LAST) = (tightest(read).unwrap_or((0, 0)), false);
        });
    }
    last.0
}

/// The reading with the least free bytes; one not read (`(0, 0)`) is skipped.
fn tightest(read: impl Iterator<Item = (u64, u64)>) -> Option<(u64, u64)> {
    read.filter(|(_, total)| *total > 0).min_by_key(|(free, _)| *free)
}

/// Windows: the Job Object ended the job's every process when it was killed (`between`), when
/// the CLI exited (the driver ends what it left) or when a worker that crashed closed it. No
/// process leaves its job (breakaway is not allowed), so none survives one: never listed. Not
/// in it, so not ended: what the agent had another service start (Task Scheduler, WMI, a COM
/// server), as `tree.rs` says of launchd on macOS.
#[cfg(windows)]
pub(crate) fn sweep(_: &Home, _: &str, between: impl FnOnce()) -> Vec<i32> {
    between();
    Vec::new()
}

/// Ends every process holding the job's mark, and their trees; the mark file goes once none is
/// left (kept while one survives, for the next sweep). Returns the survivors.
#[cfg(unix)]
pub(crate) fn sweep(home: &Home, token: &str, between: impl FnOnce()) -> Vec<i32> {
    let path = tree::mark_path(home, token);
    let (mark, me) = (tree::Mark::of(&path), std::process::id() as i32);
    // The job's guard while unreaped: our child, marked, leading its own session. Its group and
    // session count too (a process that left the group but not the session).
    let guard = mark.and_then(|m| {
        tree::System.list(Some(m)).into_iter().find(|p| p.marked && p.ppid == me && p.pid == p.sid && !p.zombie)
    });
    let survivors = tree::sweep(&tree::System, mark, guard.map(|g| g.pid), me, between);
    if survivors.is_empty() {
        let _ = std::fs::remove_file(&path);
    }
    survivors
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    static LOCKED: AtomicBool = AtomicBool::new(false);

    fn screen() -> bool {
        LOCKED.load(Ordering::SeqCst)
    }

    fn shared() -> Arc<Mutex<Shared>> {
        let hello = Hello {
            full: false,
            access: BTreeMap::new(),
            raises: false,
            pairing: [0; 32],
            pin: PinState::Pending,
            version: msg::VERSION,
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            runners: Vec::new(),
            aliases: Vec::new(),
            apps: Vec::new(),
            policy_rev: 0,
            offline_limit: 0,
        };
        Arc::new(Mutex::new(Shared {
            keys: Keypair::from_private([7; 32]),
            policy: Policy::default(),
            mains: BTreeMap::new(),
            hello,
            refused: BTreeMap::new(),
            dialing: BTreeSet::new(),
        }))
    }

    /// Work landing while Stop comes, or its main goes: no job, and its worktree goes. The same `Start`
    /// meanwhile waits; another under its id changes nothing.
    #[test]
    fn a_stop_while_work_lands_starts_nothing() {
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-land-{}", std::process::id())));
        let app = scratch.0.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let app = ottospace_moves::disk::real(&app).unwrap();
        let home = Home::at(scratch.0.clone());
        let journal = Journal::open(&home).unwrap();
        let mut w =
            Worker::new(&home, shared(), Policy::default(), journal, Lifeline::default(), screen, mpsc::channel().0);
        let (main, job) = ([1; 32], JobId("j".into()));
        let id = "a".repeat(40);
        let work = msg::Work { name: "x".into(), commit: id.clone(), head: id };
        let spec = Spec {
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            mode: None,
            prompt: "hi".into(),
            policy_rev: w.policy.rev,
            effort: None,
            told: None,
            work: Some(work),
            own: None,
        };
        let landing = |w: &mut Worker, n| {
            let stage = Stage::Landing { spec: Box::new(spec.clone()), stopped: false };
            w.moves.insert(main, Move { n, job: job.clone(), path: app.clone(), stage });
        };
        let stopped =
            |w: &Worker| matches!(w.moves.get(&main).map(|m| &m.stage), Some(Stage::Landing { stopped: true, .. }));
        landing(&mut w, 1);
        w.start(main, job.clone(), spec.clone());
        w.start(main, job.clone(), Spec { prompt: "other".into(), ..spec.clone() });
        assert!(w.moves.contains_key(&main) && !stopped(&w), "still landing");
        // An older move's end is not this one's.
        w.landed(main, 0, app.clone(), Err("late".into()));
        assert!(w.moves.contains_key(&main));
        w.stop(main, &job);
        assert!(stopped(&w));
        w.landed(main, 1, app.clone(), Ok(".ottospace/worktrees/x".into()));
        assert!(w.moves.is_empty() && w.jobs.get(&main, &job).is_none());
        // The console's Stop finds it too.
        landing(&mut w, 2);
        w.control(Req::Stop { job: None, main: None });
        assert!(stopped(&w));
        w.moves.clear();
        w.landed(main, 2, app.clone(), Ok(".ottospace/worktrees/x".into()));
        assert!(w.jobs.get(&main, &job).is_none(), "its main went");
    }

    /// Its own worktree on its way: the same `Start` waits, another under its id is refused, Stop or its main
    /// gone starts nothing. A second task's is made meanwhile.
    #[test]
    fn a_stop_while_its_worktree_is_made_starts_nothing() {
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-own-{}", std::process::id())));
        let app = scratch.0.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let app = ottospace_moves::disk::real(&app).unwrap();
        let home = Home::at(scratch.0.join("home"));
        std::fs::create_dir_all(scratch.0.join("home")).unwrap();
        let journal = Journal::open(&home).unwrap();
        let mut policy = Policy::default();
        policy.folders.push(ottospace_worker_core::policy::Folder {
            alias: "app".into(),
            path: app.clone(),
            write: true,
            bypass: false,
        });
        let (tx, rx) = mpsc::channel();
        let mut w = Worker::new(&home, shared(), policy, journal, Lifeline::default(), screen, tx);
        let main = [1; 32];
        let id = |name: &str| JobId(name.into());
        let spec = Spec {
            runner: "claude".into(),
            model: None,
            alias: "app".into(),
            mode: None,
            prompt: "hi".into(),
            policy_rev: w.policy.rev,
            effort: None,
            told: None,
            work: None,
            own: Some("x".into()),
        };
        let made = |w: &mut Worker, name: &str, n| {
            w.made(main, id(name), n, app.clone(), Ok(".ottospace/worktrees/x".into()));
        };
        for name in ["j", "k", "l"] {
            w.start(main, id(name), spec.clone());
        }
        assert_eq!((w.making.len(), w.moved), (3, 3), "at once");
        w.start(main, id("j"), spec.clone());
        w.start(main, id("j"), Spec { prompt: "other".into(), ..spec.clone() });
        assert_eq!((w.making.len(), w.moved), (3, 3), "still the first");
        made(&mut w, "j", 9);
        assert_eq!(w.making.len(), 3, "another number is not this one's");
        w.stop(main, &id("j"));
        made(&mut w, "j", 1);
        // The console's Stop finds it too.
        w.control(Req::Stop { job: Some("k".into()), main: None });
        made(&mut w, "k", 2);
        assert_eq!(w.making.len(), 1);
        // Asked again, its answer lost: it stays stopped.
        for name in ["j", "k"] {
            w.start(main, id(name), spec.clone());
            let job = w.jobs.get(&main, &id(name)).unwrap();
            assert!(matches!(job.state, State::Exited { .. }) && job.dir.is_none(), "{name}");
        }
        assert_eq!(w.moved, 3);
        // Read only: no git, and why.
        w.policy.folders[0].write = false;
        w.policy.shell = ottospace_worker_core::policy::Shell::Off;
        w.start(main, id("m"), spec.clone());
        let Some(In::Made { dir: Err(why), .. }) = rx.try_iter().find(|i| matches!(i, In::Made { n: 4, .. })) else {
            panic!("said at once")
        };
        assert_eq!(why, READ_ONLY);
        w.forget(main).unwrap();
        assert!(w.making.is_empty());
        made(&mut w, "l", 3);
        for name in ["j", "k", "l"] {
            assert!(w.jobs.get(&main, &id(name)).is_none(), "{name}");
        }
    }

    /// An ended job's work goes only where nothing else is at work, while its folder is still granted; asked
    /// again, the git under way answers it, and one its main left is dropped.
    #[test]
    fn work_is_given_only_while_it_may_go() {
        use ottospace_worker_core::jobs::Record;
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-give-{}", std::process::id())));
        let app = scratch.0.join("app");
        std::fs::create_dir_all(&app).unwrap();
        let app = ottospace_moves::disk::real(&app).unwrap();
        let home = Home::at(scratch.0.join("home"));
        std::fs::create_dir_all(scratch.0.join("home")).unwrap();
        let journal = Journal::open(&home).unwrap();
        let mut policy = Policy::default();
        policy.folders.push(ottospace_worker_core::policy::Folder {
            alias: "app".into(),
            path: app.clone(),
            write: true,
            bypass: false,
        });
        let mut w = Worker::new(&home, shared(), policy, journal, Lifeline::default(), screen, mpsc::channel().0);
        let main = [1; 32];
        let id = |name: &str| JobId(name.into());
        let began = |w: &mut Worker, name: &str| {
            let spec = Spec {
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
            };
            let (path, session, token) = (app.clone(), "s".into(), "t".into());
            w.jobs.apply(&Record::Accepted { main, job: id(name), spec, path, dir: None, session, token, at: 1 });
        };
        let ended = |w: &mut Worker, name: &str| {
            w.jobs.apply(&Record::Exited { main, job: id(name), code: Some(0), signal: None, at: 2 });
        };
        let said = |w: &Worker, name: &str| w.givable(main, &id(name), false).err().unwrap_or_default();
        assert!(said(&w, "j").contains("not known"));
        began(&mut w, "j");
        assert!(said(&w, "j").contains("still runs"));
        ended(&mut w, "j");
        assert_eq!(said(&w, "j"), "");
        began(&mut w, "other");
        assert!(said(&w, "j").contains("another agent"));
        ended(&mut w, "other");
        assert!(w.fetched(main, &id("j"), 1, vec!["--all".into()], false).is_err());
        let commits = vec!["a".repeat(40)];
        w.fetched(main, &id("j"), 1, commits.clone(), false).unwrap();
        w.fetched(main, &id("j"), 1, commits.clone(), false).unwrap();
        assert_eq!(w.moved, 1, "one git");
        assert!(w.fetched(main, &id("other"), 1, commits, false).unwrap_err().contains("another task"));
        w.taken(main, 0, Err("an older one's".into()), None);
        assert!(w.moves.contains_key(&main));
        w.taken(main, 1, Err("its main left".into()), None);
        assert!(w.moves.is_empty());
        // One is under way; what makes it stale: another list of commits, or an agent begun there.
        let taking = |w: &mut Worker, n: &str| {
            let commits = vec![n.repeat(40)];
            w.fetched(main, &id("j"), 1, commits, false).unwrap();
            matches!(w.moves[&main].stage, Stage::Taking { stale: true, .. })
        };
        assert!(!taking(&mut w, "a") && !taking(&mut w, "a"));
        assert!(taking(&mut w, "b"));
        w.moves.clear();
        assert!(!taking(&mut w, "a"));
        w.stale("/elsewhere");
        assert!(!taking(&mut w, "a"));
        w.stale(&app);
        assert!(taking(&mut w, "a"));
        // The rest of a pack stops with its folder's grant, or an agent begun there.
        let giving = |w: &mut Worker, look| {
            let stage = Stage::Giving { ask: 1, look, pack: Vec::new(), n: 0 };
            w.moves.insert(main, Move { n: 9, job: id("j"), path: app.clone(), stage });
        };
        giving(&mut w, false);
        w.stale(&app);
        assert!(w.moves.is_empty());
        // One only looked at goes on past an agent begun there, not past its grant.
        let looks = |w: &Worker| w.givable(main, &id("j"), true).err().unwrap_or_default();
        assert!(looks(&w).contains("no worktree of its own"));
        giving(&mut w, true);
        w.stale(&app);
        assert!(w.moves.contains_key(&main));
        // A move stops it, and it stops none.
        assert!(!taking(&mut w, "a") && !w.moves[&main].stage.looks());
        assert_eq!(w.fetched(main, &id("j"), 2, vec!["a".repeat(40)], true).unwrap_err(), MOVING);
        // Nor does another begin while the one it stopped has its git.
        let last = w.moves.remove(&main).map(|on| on.n).unwrap();
        w.looking.insert(main, last);
        assert_eq!(w.fetched(main, &id("j"), 2, vec!["a".repeat(40)], true).unwrap_err(), MOVING);
        w.taken(main, last, Err("stopped".into()), None);
        assert!(w.looking.is_empty());
        giving(&mut w, true);
        let was = w.policy.clone();
        w.policy_changed(&was);
        assert!(w.moves.contains_key(&main));
        w.policy.folders[0].write = false;
        let was = w.policy.clone();
        w.policy_changed(&was);
        assert!(w.moves.is_empty());
        assert_eq!(said(&w, "j"), READ_ONLY);
        w.policy.folders.clear();
        assert!(said(&w, "j").contains("not shared"));
    }

    /// The shared folders' volume with the least free is the one said; one not read is skipped.
    #[test]
    fn the_disk_said_is_the_shared_volume_with_the_least_free() {
        let read = [(500, 1_000), (0, 0), (20, 2_000), (900, 1_000)];
        assert_eq!(tightest(read.into_iter()), Some((20, 2_000)));
        assert_eq!(tightest([(0, 0)].into_iter()), None);
        // A real folder reads its volume: something free, never more than its size.
        let (free, total) = disk(&std::env::temp_dir());
        assert!(total > 0 && free <= total, "{free} of {total}");
    }

    /// An app approval answered after the screen locked, before any poll saw it: refused, as the
    /// lock is read at the answer.
    #[test]
    fn an_app_answer_meets_the_lock_as_it_is_now() {
        let scratch =
            crate::paths::Scratch(std::env::temp_dir().join(format!("ottospace-worker-run-{}", std::process::id())));
        let dir = scratch.0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        let home = Home::at(dir.clone());
        let shared = shared();
        let opened = Journal::open(&home);
        let outcome = opened.map(|journal| {
            let mut w =
                Worker::new(&home, shared, Policy::default(), journal, Lifeline::default(), screen, mpsc::channel().0);
            let (main, job) = ([1; 32], JobId("j".into()));
            let answer = |w: &mut Worker, app: bool| {
                let pending =
                    Pending { main, job: job.clone(), digest: [2; 32], policy_rev: w.policy.rev, who: Who::Main, app };
                let ticket = w.approvals.raise(pending);
                let a = msg::Answer {
                    job: job.clone(),
                    ticket,
                    digest: [2; 32],
                    policy_rev: w.policy.rev,
                    answer: msg::Reply::Allow,
                };
                w.admits(main, &a)
            };
            let unlocked = answer(&mut w, true);
            LOCKED.store(true, Ordering::SeqCst);
            // Not polled since: the cache still says unlocked.
            let stale_cache = !w.host.locked;
            (unlocked, stale_cache, answer(&mut w, true), answer(&mut w, false))
        });
        let (unlocked, stale_cache, app_locked, other_locked) = outcome.unwrap();
        assert!(unlocked, "unlocked: an app answer stands");
        assert!(stale_cache);
        assert!(!app_locked, "locked since the last poll: refused");
        assert!(other_locked, "a file or shell answer stands while locked");
    }
}
