//! Runs an agent CLI as a child process and speaks its protocol: one thread reads stdout into
//! events and replies, one writes stdin from a queue (so neither a send nor a reply waits on the
//! other), one keeps the end of stderr, one waits for the exit.

use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::process::{CommandExt, ExitStatusExt};
#[cfg(not(target_os = "macos"))]
use std::process::Child;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::lines::{Line, Lines, MAX_LINE};
#[cfg(target_os = "macos")]
use crate::session::Child;
use crate::{Event, Input, Process, Untrusted, Wire};

/// How much of stderr is kept for `Exited`.
const STDERR_TAIL: usize = 4096;

/// A lock that a panicked thread left behind is still the state: take it.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lines for stdin, in order. `None` closes it.
type Writes = Sender<Option<Vec<String>>>;

/// Writes what is queued to the child's stdin until `None` or a write fails. A CLI that stops
/// reading stdin stalls only this thread: stdout is still read, a send still returns.
fn write(mut stdin: ChildStdin, queue: Receiver<Option<Vec<String>>>) {
    for lines in queue {
        let Some(lines) = lines else { return };
        for line in lines {
            let written = stdin.write_all(line.as_bytes()).and_then(|()| stdin.write_all(b"\n"));
            if written.and_then(|()| stdin.flush()).is_err() {
                return;
            }
        }
    }
}

/// What ends the CLI with everything it started: its process group (its id) on unix, a Job
/// Object on Windows.
#[cfg(unix)]
type Group = i32;
#[cfg(windows)]
type Group = Arc<windows::Job>;

/// Kills the CLI's process group, unless the CLI was reaped: its id may then name another group.
#[cfg(unix)]
fn kill_group(group: &i32, reaped: &Mutex<bool>) -> io::Result<()> {
    // Held while killing, so the CLI is not reaped (and its id freed) in between.
    let reaped = lock(reaped);
    // SAFETY: `killpg` takes plain integers and touches no memory of ours.
    if *reaped || unsafe { libc::killpg(*group, libc::SIGKILL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A child with everything it started, killed as one.
#[derive(Clone)]
pub struct Tree {
    /// Its process group: its own id. Killing it ends the tools and servers it started too.
    group: Group,
    /// True once it is reaped: its id may then name another group, so nothing is killed.
    reaped: Arc<Mutex<bool>>,
}

impl Tree {
    pub fn kill(&self) -> io::Result<()> {
        kill_group(&self.group, &self.reaped)
    }

    /// True once it has exited and nothing more can be killed.
    pub fn reaped(&self) -> bool {
        *lock(&self.reaped)
    }
}

/// How a child ends: its code or signal, and the end of its stderr.
pub struct Ending {
    exit: Receiver<(Option<i32>, Option<i32>)>,
    /// Read after the exit, not joined: a process that kept stderr open must not hold the end back.
    tail: Arc<Mutex<Vec<u8>>>,
    tailing: Option<thread::JoinHandle<()>>,
}

impl Ending {
    /// Waits for the exit: the code, the signal, stderr's last words.
    pub fn wait(self) -> (Option<i32>, Option<i32>, Untrusted) {
        let (code, signal) = self.exit.recv().unwrap_or_default();
        // Given half a second to arrive: a process left behind may hold stderr open.
        for _ in 0..50 {
            if self.tailing.as_ref().is_none_or(thread::JoinHandle::is_finished) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        (code, signal, Untrusted::new(&String::from_utf8_lossy(&lock(&self.tail)), STDERR_TAIL))
    }
}

/// A child started for any protocol: the driver's, or a language server's (`ottospace-lsp`).
pub struct Launched {
    pub pid: u32,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub tree: Tree,
    pub ending: Ending,
}

/// Starts `command` as `Driver::spawn` does, and leaves its stdin and stdout to the caller.
pub fn launch(command: Command) -> io::Result<Launched> {
    #[cfg(target_os = "macos")]
    return watch(crate::session::spawn(&command, true)?);
    #[cfg(not(target_os = "macos"))]
    watch(spawn_std(command)?)
}

/// `command` started by std, in a group of its own.
fn spawn_std(mut command: Command) -> io::Result<Child> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A session of its own, so its group too, and no controlling terminal: an interactive
    // login shell (`zsh -i`) cannot take the terminal ottospace was started from.
    // SAFETY: `setsid` is async-signal-safe and touches no memory of ours.
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| if libc::setsid() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) });
    }
    #[cfg(windows)]
    windows::prepare(&mut command);
    let child = command.spawn()?;
    #[cfg(target_os = "macos")]
    let child = Child::from(child);
    Ok(child)
}

/// Waits for `child` on a thread and keeps the end of its stderr.
fn watch(mut child: Child) -> io::Result<Launched> {
    let pid = child.id();
    #[cfg(unix)]
    let group = i32::try_from(pid).map_err(|_| io::Error::other("pid out of range"))?;
    #[cfg(windows)]
    let group = Arc::new(windows::Job::adopt(&mut child)?);
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    let tree = Tree { group, reaped: Arc::new(Mutex::new(false)) };
    let (exit_tx, exit) = mpsc::channel();
    let waiting = tree.clone();
    thread::spawn(move || {
        let _ = exit_tx.send(wait(child, waiting.group, &waiting.reaped));
    });
    let tail = Arc::new(Mutex::new(Vec::new()));
    let keeping = tail.clone();
    let tailing = stderr.map(|stderr| thread::spawn(move || keep_tail(stderr, &keeping)));
    Ok(Launched { pid, stdin, stdout, tree, ending: Ending { exit, tail, tailing } })
}

/// One running agent CLI.
pub struct Driver {
    tree: Tree,
    /// The CLI's process id, as spawned.
    pid: u32,
    /// `None` once stopped.
    writes: Option<Writes>,
    protocol: Arc<Mutex<dyn Wire>>,
    events: Receiver<Event>,
}

impl Driver {
    /// The process it spawned: a survivor's id when killing it failed.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Starts `command` (its program, argv and directory already set) with piped stdio, in a
    /// process group of its own, and writes the protocol's opening lines. On macOS `command` may have
    /// no `pre_exec`: `session::spawn` cannot see it.
    pub fn spawn(command: Command, protocol: impl Wire) -> io::Result<Self> {
        Ok(Self::drive(launch(command)?, protocol))
    }

    /// As `spawn`, through std, which keeps `command`'s own `pre_exec` and so forks: never in the app,
    /// which has Chromium loaded.
    pub fn spawn_std(command: Command, protocol: impl Wire) -> io::Result<Self> {
        Ok(Self::drive(watch(spawn_std(command)?)?, protocol))
    }

    fn drive(child: Launched, protocol: impl Wire) -> Self {
        let Launched { pid, stdin, stdout, tree, ending } = child;
        let (writes, queue) = mpsc::channel();
        if let Some(stdin) = stdin {
            thread::spawn(move || write(stdin, queue));
        }
        let protocol: Arc<Mutex<dyn Wire>> = Arc::new(Mutex::new(protocol));
        let opening = lock(&protocol).opening();
        let (tx, events) = mpsc::channel();
        let _ = writes.send(Some(opening));
        let (reading, replies, killing) = (protocol.clone(), writes.clone(), tree.clone());
        thread::spawn(move || read(stdout, &reading, &replies, &tx, ending, &killing));
        Self { tree, pid, writes: Some(writes), protocol, events }
    }
}

/// Waits for the CLI to exit, kills what it left in its group, then reaps it and gives its code.
/// Until it is reaped its id cannot be reused, so the group named by it is still the CLI's.
#[cfg(unix)]
fn wait(mut child: Child, group: i32, reaped: &Mutex<bool>) -> (Option<i32>, Option<i32>) {
    let pid = libc::id_t::try_from(group).unwrap_or_default();
    loop {
        // SAFETY: `info` is a zeroed `siginfo_t` that `waitid` writes into; `WNOWAIT` leaves the child unreaped.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let waited = unsafe { libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT) };
        if waited == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
    let mut reaped = lock(reaped);
    // SAFETY: plain integers. What the CLI left behind (a background command holding its stdout) ends here.
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let status = child.wait().ok();
    *reaped = true;
    (status.and_then(|status| status.code()), status.and_then(|status| status.signal()))
}

/// Keeps the last `STDERR_TAIL` bytes the child wrote to stderr.
fn keep_tail(mut stderr: impl Read, tail: &Mutex<Vec<u8>>) {
    let mut buffer = [0; 4096];
    while let Some(n) = read_some(&mut stderr, &mut buffer) {
        let mut tail = lock(tail);
        tail.extend_from_slice(&buffer[..n]);
        let extra = tail.len().saturating_sub(STDERR_TAIL);
        tail.drain(..extra);
    }
}

/// The next bytes read, retrying when a signal cut a read short. `None` at the end or on an error.
pub fn read_some(from: &mut impl Read, buffer: &mut [u8]) -> Option<usize> {
    loop {
        match from.read(buffer) {
            Ok(0) => return None,
            Ok(n) => return Some(n),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

/// Reads stdout to its end, then takes the exit code from `wait` and sends `Exited`.
fn read(
    stdout: Option<impl Read>,
    protocol: &Mutex<dyn Wire>,
    writes: &Writes,
    tx: &Sender<Event>,
    ending: Ending,
    tree: &Tree,
) {
    let mut lines = Lines::new(MAX_LINE);
    let mut each = |line: Line| {
        let unknown =
            |kind: &str| crate::Output { events: vec![Event::Unknown { kind: kind.into() }], replies: vec![] };
        let out = match line {
            Line::Text(text) => lock(protocol).read(&text),
            // A request too long to read cannot be answered, and the CLI would wait on it for
            // good: the session ends instead.
            Line::Oversized(head) if lock(protocol).awaits_answer(&head) => {
                let _ = tree.kill();
                let error = Event::Error { kind: "oversized_request".into(), retrying: false };
                crate::Output { events: vec![error], replies: vec![] }
            }
            Line::Oversized(_) => unknown("oversized"),
            Line::NotUtf8 => unknown("not_utf8"),
        };
        // Replies first: the CLI may be waiting on one.
        if !out.replies.is_empty() {
            let _ = writes.send(Some(out.replies));
        }
        out.events.into_iter().for_each(|event| drop(tx.send(event)));
    };
    if let Some(mut stdout) = stdout {
        let mut buffer = vec![0; 64 << 10];
        while let Some(n) = read_some(&mut stdout, &mut buffer) {
            lines.push(&buffer[..n]).into_iter().for_each(&mut each);
        }
    }
    lines.finish().into_iter().for_each(&mut each);
    let _ = writes.send(None);
    let (code, signal, stderr) = ending.wait();
    let _ = tx.send(Event::Exited { code, signal, stderr });
}

impl Process for Driver {
    fn send(&self, input: Input) -> io::Result<()> {
        let closed = || io::Error::new(io::ErrorKind::BrokenPipe, "stdin is closed");
        let writes = self.writes.as_ref().ok_or_else(closed)?;
        let lines = lock(&self.protocol)
            .write(input)
            .map_err(|refused| io::Error::new(io::ErrorKind::InvalidInput, refused.0))?;
        writes.send(Some(lines)).map_err(|_| closed())
    }

    fn events(&self) -> &Receiver<Event> {
        &self.events
    }

    /// Closes stdin once what was sent before is written.
    fn stop(&mut self) {
        if let Some(writes) = self.writes.take() {
            let _ = writes.send(None);
        }
    }

    /// Kills the CLI's whole process group: its shell commands and MCP servers with it.
    fn kill(&mut self) -> io::Result<()> {
        self.tree.kill()
    }

    /// True once the CLI has exited and been reaped: maybe before `Exited`, which waits for the end
    /// of stdout, and a process it left in another group may hold that open.
    fn reaped(&self) -> bool {
        self.tree.reaped()
    }

    fn machine(&self) -> Option<ottospace_core::workers::WorkerId> {
        None
    }
}

/// A driver dropped takes its process with it: no CLI is left running unseen.
impl Drop for Driver {
    fn drop(&mut self) {
        let _ = self.kill();
        self.stop();
    }
}

/// Kills the CLI's job (what it started too), unless it was reaped: what it left then ended with it.
#[cfg(windows)]
fn kill_group(job: &Group, reaped: &Mutex<bool>) -> io::Result<()> {
    let reaped = lock(reaped);
    if *reaped { Ok(()) } else { job.kill() }
}

/// Waits for the CLI to exit, ends what it left in its job, and gives its code: none if `kill`
/// ended it (its code then `windows::KILLED`), as a signal leaves none on unix. Windows has no
/// signals. A CLI that exited by itself just before a kill keeps its own code.
#[cfg(windows)]
fn wait(mut child: Child, job: Group, reaped: &Mutex<bool>) -> (Option<i32>, Option<i32>) {
    let status = child.wait().ok();
    let mut reaped = lock(reaped);
    job.end();
    *reaped = true;
    let killed = job.killed.load(std::sync::atomic::Ordering::SeqCst);
    let ours = |code: &i32| killed && code.cast_unsigned() == windows::KILLED;
    (status.and_then(|status| status.code()).filter(|code| !ours(code)), None)
}

/// The Job Object a CLI runs in: the Windows tree `killpg` reaches on unix, and more, as no
/// descendant leaves it. Closed, it kills what is left (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`).
#[cfg(windows)]
mod windows {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    /// Started suspended, so it runs nothing before it is in its job; in a process group of its
    /// own (no Ctrl+C of ottospace's console) and with no console window of its own.
    pub(super) fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }

    /// The exit code `kill` gives what it ends: not one a CLI gives itself ("OTKL").
    pub(super) const KILLED: u32 = 0x4F54_4B4C;

    pub(crate) struct Job {
        handle: HANDLE,
        /// True once `kill` ended it: its exit code is then ours, not the CLI's.
        pub(super) killed: AtomicBool,
    }

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// Puts the suspended `child` in a new job, then lets it run. Killed if that fails.
        pub(super) fn adopt(child: &mut Child) -> io::Result<Self> {
            let job = Self::new().and_then(|job| job.assign(child).map(|()| job));
            if job.is_err() {
                let _ = child.kill();
                let _ = child.wait();
            }
            job
        }

        fn new() -> io::Result<Self> {
            // SAFETY: no attributes, no name; the handle is closed on drop.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self { handle, killed: AtomicBool::new(false) };
            // SAFETY: a zeroed plain struct, its size passed with it.
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(std::mem::size_of_val(&limits)).unwrap_or(u32::MAX);
            let info = (&raw const limits).cast();
            // SAFETY: `info` points at `limits`, of `size` bytes, for the call's length.
            if unsafe { SetInformationJobObject(job.handle, JobObjectExtendedLimitInformation, info, size) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        fn assign(&self, child: &Child) -> io::Result<()> {
            // SAFETY: both handles are open: the job's ours, the process's `child`'s.
            if unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            resume(child.id())
        }

        /// Ends every process in it.
        pub(super) fn kill(&self) -> io::Result<()> {
            self.killed.store(true, Ordering::SeqCst);
            // SAFETY: the job's handle is open until drop.
            if unsafe { TerminateJobObject(self.handle, KILLED) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        /// Ends what the CLI left behind once it exited: its code is already set.
        pub(super) fn end(&self) {
            // SAFETY: as `kill`.
            unsafe { TerminateJobObject(self.handle, 1) };
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: ours, closed once. What still runs in it is killed.
            unsafe { CloseHandle(self.handle) };
        }
    }

    /// Resumes the threads of the process `pid` (a process started suspended has one): std keeps
    /// no handle to its thread.
    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a snapshot of every thread, closed below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a zeroed plain struct with its size set, as `Thread32First` asks.
        let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = u32::try_from(std::mem::size_of::<THREADENTRY32>()).unwrap_or(u32::MAX);
        let mut resumed = false;
        // SAFETY: the snapshot is open and `entry` sized; each thread handle is closed after use.
        let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !thread.is_null() {
                    resumed |= unsafe { ResumeThread(thread) } != u32::MAX;
                    unsafe { CloseHandle(thread) };
                }
            }
            more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
        }
        unsafe { CloseHandle(snapshot) };
        if resumed { Ok(()) } else { Err(io::Error::other("could not resume the process")) }
    }
}
