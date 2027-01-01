//! What runs in a terminal: the foreground process group of a PTY, and a process's name, parent
//! and children.

use std::ffi::{c_int, c_void};
use std::os::fd::{AsRawFd, BorrowedFd};

unsafe extern "C" {
    fn tcgetpgrp(fd: c_int) -> c_int;
    fn proc_name(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
    fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buffer: *mut c_void, size: c_int) -> c_int;
    fn proc_listchildpids(parent: c_int, buffer: *mut c_void, size: c_int) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
    fn mach_absolute_time() -> u64;
    fn getsockopt(socket: c_int, level: c_int, name: c_int, value: *mut c_void, size: *mut u32) -> c_int;
    fn sysctl(
        name: *const c_int,
        len: u32,
        old: *mut c_void,
        oldlen: *mut usize,
        new: *const c_void,
        newlen: usize,
    ) -> c_int;
}

/// `CTL_KERN`, `KERN_PROCARGS2` (`<sys/sysctl.h>`): a process's argument count, path and arguments.
const KERN_PROCARGS: [c_int; 2] = [1, 49];

/// The most bytes of arguments read: the system's `ARG_MAX`.
const ARG_MAX: usize = 1024 * 1024;

/// `PROC_PIDT_SHORTBSDINFO` and its `struct proc_bsdshortinfo` (`<sys/proc_info.h>`).
const SHORT_INFO: c_int = 13;

#[repr(C)]
#[derive(Default)]
struct ShortInfo {
    pid: u32,
    parent: u32,
    group: u32,
    status: u32,
    name: [u8; 16],
    flags: u32,
    ids: [u32; 6],
    reserved: u32,
}

/// The foreground process group of the terminal behind `pty` (its master side). At a prompt it
/// is the shell's own pid. `None`: it could not be read.
pub fn foreground(pty: BorrowedFd) -> Option<i32> {
    let group = unsafe { tcgetpgrp(pty.as_raw_fd()) };
    (group > 0).then_some(group)
}

/// The name of process `pid`, e.g. "cargo". `None`: it is gone.
pub fn name(pid: i32) -> Option<String> {
    let mut buffer = [0u8; 64];
    let length = unsafe { proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let long = usize::try_from(length).ok().and_then(|length| buffer.get(..length));
    // `proc_name` gives nothing for another user's process, e.g. `login`, which runs as root.
    // The short record does: the first 15 bytes of the name.
    let short = short_info(pid).map(|info| info.name);
    let short = short.iter().map(|name| name.split(|byte| *byte == 0).next().unwrap_or_default());
    let name = long.into_iter().chain(short).find(|name| !name.is_empty())?;
    Some(String::from_utf8_lossy(name).into_owned())
}

fn short_info(pid: i32) -> Option<ShortInfo> {
    let mut info = ShortInfo::default();
    let size = size_of::<ShortInfo>() as c_int;
    let read = unsafe { proc_pidinfo(pid, SHORT_INFO, 0, (&raw mut info).cast(), size) };
    (read == size).then_some(info)
}

/// `PROC_PIDVNODEPATHINFO` and the size of its `struct proc_vnodepathinfo`: two `vnode_info_path`,
/// each a 152-byte `vnode_info` and a 1024-byte path. The first is the working directory.
const VNODE_PATHS: c_int = 9;
const VNODE_PATHS_SIZE: usize = 2 * (152 + 1024);

/// The working directory of process `pid`, resolved (`/private/tmp`, not `/tmp`). `None`: it is
/// gone, or another user's.
pub fn cwd(pid: i32) -> Option<String> {
    let mut info = [0u8; VNODE_PATHS_SIZE];
    let size = VNODE_PATHS_SIZE as c_int;
    let read = unsafe { proc_pidinfo(pid, VNODE_PATHS, 0, info.as_mut_ptr().cast(), size) };
    let path = info.get(152..152 + 1024).filter(|_| read == size)?;
    let path = path.split(|byte| *byte == 0).next().filter(|path| !path.is_empty())?;
    String::from_utf8(path.to_vec()).ok()
}

/// True while process `pid` exists, ours or another user's.
pub fn alive(pid: i32) -> bool {
    unsafe extern "C" {
        fn kill(pid: c_int, signal: c_int) -> c_int;
    }
    // 0 and negative pids name process groups, not one process.
    // SAFETY: signal 0 sends nothing; it only checks that the process exists.
    pid > 0 && (unsafe { kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(1)) // EPERM
}

/// The size of `struct kinfo_proc` (`<sys/sysctl.h>`): the start, a `timeval` (`i64` seconds, `i32` microseconds), is its first field.
const KINFO_PROC_SIZE: usize = 648;

/// When process `pid` started, in milliseconds since 1970, another user's too (`login`, root's:
/// `proc_pidinfo` refuses it, and a session's record with its reused pid was believed). `None`: it is gone.
pub fn started(pid: i32) -> Option<u64> {
    let mut info = [0u8; KINFO_PROC_SIZE];
    // `CTL_KERN`, `KERN_PROC`, `KERN_PROC_PID`.
    let (name, mut size) = ([1, 14, 1, pid], info.len());
    // SAFETY: the name and buffer are as long as the sizes passed; the kernel writes no more.
    let read = unsafe { sysctl(name.as_ptr(), 4, info.as_mut_ptr().cast(), &mut size, std::ptr::null(), 0) };
    let secs = info.get(..8).and_then(|bytes| bytes.try_into().ok()).map(u64::from_ne_bytes)?;
    let micros = info.get(8..12).and_then(|bytes| bytes.try_into().ok()).map(u32::from_ne_bytes)?;
    (pid > 0 && read == 0 && size == KINFO_PROC_SIZE)
        .then(|| secs.saturating_mul(1000).saturating_add(u64::from(micros) / 1000))
}

/// The parent of process `pid`. `None`: it is gone.
pub fn parent(pid: i32) -> Option<i32> {
    short_info(pid).map(|info| info.parent as i32)
}

/// `PRIO_DARWIN_PROCESS` and `PRIO_DARWIN_BG` (`<sys/resource.h>`).
const DARWIN_PROCESS: c_int = 4;
const DARWIN_BG: c_int = 0x1000;
/// `PROC_FLAG_EXT_DARWINBG` (`<sys/proc_info.h>`): put in the background from outside. A process's own
/// ask (`taskpolicy -b`) is another flag, which `set_background` never clears.
const EXT_BACKGROUND: u32 = 0x10000;

/// Whether `pid` was put in the background from outside, or was started by one that was.
pub fn in_background(pid: i32) -> bool {
    short_info(pid).is_some_and(|info| info.flags & EXT_BACKGROUND != 0)
}

/// Puts `pid` in the background (efficiency cores, throttled disk), or back. What it starts from then
/// on follows it; what it had started does not. False: it is gone, or another user's.
pub fn set_background(pid: i32, on: bool) -> bool {
    unsafe extern "C" {
        fn setpriority(which: c_int, who: u32, priority: c_int) -> c_int;
    }
    // 0 is this process.
    // SAFETY: plain integers.
    pid > 0 && unsafe { setpriority(DARWIN_PROCESS, pid as u32, if on { DARWIN_BG } else { 0 }) } == 0
}

/// The process group of `pid`. `None`: it is gone.
pub fn group(pid: i32) -> Option<i32> {
    short_info(pid).map(|info| info.group as i32)
}

/// The process at the other end of a Unix socket, as the system says (`LOCAL_PEERPID`).
pub fn peer(socket: &std::os::unix::net::UnixStream) -> Option<i32> {
    const SOL_LOCAL: c_int = 0;
    const LOCAL_PEERPID: c_int = 2;
    let (mut pid, mut size): (c_int, u32) = (0, size_of::<c_int>() as u32);
    // SAFETY: a live socket, and an int with its size to write to.
    let read = unsafe { getsockopt(socket.as_raw_fd(), SOL_LOCAL, LOCAL_PEERPID, (&raw mut pid).cast(), &mut size) };
    (read == 0 && pid > 0).then_some(pid)
}

/// The arguments process `pid` was started with, e.g. `["sleep", "300"]`. `None`: it is gone,
/// another user's, or they do not read (`parse_args`). As the process holds them now: one that
/// set its title (Node) has rewritten them.
pub fn args(pid: i32) -> Option<Vec<String>> {
    parse_args(&procargs(pid)?)
}

/// Process `pid`'s `KERN_PROCARGS2` buffer. `None`: it is gone or another user's.
fn procargs(pid: i32) -> Option<Vec<u8>> {
    let name = [KERN_PROCARGS[0], KERN_PROCARGS[1], pid];
    let mut size = ARG_MAX;
    let mut buffer = vec![0u8; size];
    let read = unsafe { sysctl(name.as_ptr(), 3, buffer.as_mut_ptr().cast(), &raw mut size, std::ptr::null(), 0) };
    buffer.truncate(size);
    (read == 0 && pid > 0).then_some(buffer)
}

/// The most arguments believed: more is a buffer read wrong.
const MAX_ARGS: usize = 4096;

/// The arguments in a `KERN_PROCARGS2` buffer: an `int` count, the executable's path, NULs to
/// the next multiple of 8 bytes from the path's start, then exactly that many NUL-ended
/// arguments (the environment follows; it is never read). `None` for anything off the layout:
/// a short buffer, a count out of bounds, padding that is not NULs, an argument with no NUL,
/// one that is not UTF-8, or an empty first one (as with `exec -a ""`).
pub fn parse_args(buffer: &[u8]) -> Option<Vec<String>> {
    parse_procargs(buffer).map(|(args, _)| args)
}

/// The environment process `pid` was started with, `NAME=value` each. `None`: as `args`.
pub fn env(pid: i32) -> Option<Vec<String>> {
    parse_env(&procargs(pid)?)
}

/// The environment in a `KERN_PROCARGS2` buffer, after its arguments (`parse_args`).
fn parse_env(buffer: &[u8]) -> Option<Vec<String>> {
    let (_, mut rest) = parse_procargs(buffer)?;
    // NUL-ended strings to an empty one or the end; what is not UTF-8 is skipped.
    let mut env = Vec::new();
    while let Some(end) = rest.iter().position(|byte| *byte == 0).filter(|end| *end > 0) {
        env.extend(std::str::from_utf8(&rest[..end]).ok().map(str::to_string));
        rest = &rest[end + 1..];
    }
    Some(env)
}

/// `parse_args`, and what follows the arguments: the environment.
fn parse_procargs(buffer: &[u8]) -> Option<(Vec<String>, &[u8])> {
    let count = usize::try_from(i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?)).ok()?;
    if !(1..=MAX_ARGS).contains(&count) {
        return None;
    }
    let area = buffer.get(4..)?;
    let path = area.iter().position(|byte| *byte == 0)?;
    let start = (path + 1).div_ceil(8) * 8;
    if !area.get(path..start)?.iter().all(|byte| *byte == 0) {
        return None;
    }
    let mut rest = area.get(start..)?;
    let mut args = Vec::with_capacity(count);
    for _ in 0..count {
        let end = rest.iter().position(|byte| *byte == 0)?;
        args.push(String::from_utf8(rest[..end].to_vec()).ok()?);
        rest = &rest[end + 1..];
    }
    (!args[0].is_empty()).then_some((args, rest))
}

/// The children of process `pid`: a shell's jobs. Empty: none, or they could not be read.
pub fn children(pid: i32) -> Vec<i32> {
    // A full buffer may have left some out: read again into one twice as large, up to 8192.
    let mut room = 256;
    loop {
        let mut pids = vec![0 as c_int; room];
        let size = (room * size_of::<c_int>()) as c_int;
        // SAFETY: the buffer is `size` bytes; the kernel writes no more.
        let count = unsafe { proc_listchildpids(pid, pids.as_mut_ptr().cast(), size) };
        let count = usize::try_from(count).unwrap_or(0).min(room);
        if count < room || room >= 8192 {
            pids.truncate(count);
            pids.retain(|pid| *pid > 0);
            return pids;
        }
        room *= 2;
    }
}

/// `RUSAGE_INFO_V0` and its `struct rusage_info_v0` (`<sys/resource.h>`). `phys_footprint` is what
/// Activity Monitor's Memory and jetsam count (compressed pages too, unlike RSS).
const RUSAGE_V0: c_int = 0;

#[repr(C)]
#[derive(Default)]
struct RusageV0 {
    uuid: [u8; 16],
    times: [u64; 2],
    wakeups: [u64; 2],
    pageins: u64,
    wired: u64,
    resident: u64,
    phys_footprint: u64,
    start_end: [u64; 2],
}
const _: () = assert!(size_of::<RusageV0>() == 96);

/// What process `pid` uses. `None`: it is gone, or another user's.
fn rusage(pid: i32) -> Option<RusageV0> {
    if pid <= 0 {
        return None;
    }
    let mut info = RusageV0::default();
    // SAFETY: the buffer is a whole `rusage_info_v0`, all the kernel writes for this flavor.
    let read = unsafe { proc_pid_rusage(pid, RUSAGE_V0, (&raw mut info).cast()) };
    (read == 0).then_some(info)
}

/// This process's physical footprint, in bytes.
pub fn footprint() -> Option<u64> {
    rusage(std::process::id() as i32).map(|info| info.phys_footprint)
}

/// The most processes `tree` reads: a fork bomb's tree is not walked to its end.
const TREE_MAX: usize = 2000;

/// A process as `tree` found it.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: i32,
    pub name: String,
    /// Its physical footprint.
    pub bytes: u64,
    /// When it started and the CPU it has used since, both in Mach ticks (`ticks`).
    pub began: u64,
    pub cpu: u64,
}

/// Now, in Mach ticks: the unit of `Proc::began` and `Proc::cpu`.
pub fn ticks() -> u64 {
    // SAFETY: no arguments; it only reads the clock.
    unsafe { mach_absolute_time() }
}

/// Each process's share of the Mac's CPU between two looks.
#[derive(Default)]
pub struct Shares {
    at: Option<u64>,
    /// CPU used at the last look, by pid and start: a pid used again is another process.
    seen: std::collections::HashMap<(i32, u64), u64>,
}

impl Shares {
    /// Each tree's processes by name and CPU since the last look, in millionths of all `cores`.
    /// A process new since counts from its start; one first seen but older, and the first look, 0.
    pub fn since(&mut self, now: u64, cores: usize, trees: &[Vec<Proc>]) -> Vec<Vec<(String, u64)>> {
        let last = self.at.replace(now);
        let room = last.map_or(0, |last| u128::from(now.saturating_sub(last)) * cores as u128);
        let used = |p: &Proc| match self.seen.get(&(p.pid, p.began)) {
            Some(before) => p.cpu.saturating_sub(*before),
            None if last.is_some_and(|last| p.began >= last) => p.cpu,
            None => 0,
        };
        let share = |p: &Proc| (u128::from(used(p)) * 1_000_000).checked_div(room).unwrap_or(0) as u64;
        let shares = trees.iter().map(|tree| tree.iter().map(|p| (p.name.clone(), share(p))).collect()).collect();
        self.seen = trees.iter().flatten().map(|p| ((p.pid, p.began), p.cpu)).collect();
        shares
    }
}

/// Process `root` and everything under it: a terminal's shell and its jobs, e.g. `zsh`, `claude`,
/// `tsc`. Those gone or unreadable meanwhile are left out.
pub fn tree(root: i32) -> Vec<Proc> {
    let (mut found, mut queue, mut seen) = (Vec::new(), vec![root], std::collections::HashSet::new());
    while let Some(pid) = queue.pop() {
        if seen.len() >= TREE_MAX || !seen.insert(pid) {
            continue;
        }
        if let (Some(name), Some(info)) = (name(pid), rusage(pid)) {
            let (bytes, [began, _], [user, system]) = (info.phys_footprint, info.start_end, info.times);
            found.push(Proc { pid, name, bytes, began, cpu: user + system });
        }
        queue.extend(children(pid));
    }
    found
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;

    #[test]
    fn a_sockets_other_end_is_a_process_and_its_group() {
        let (ours, _theirs) = std::os::unix::net::UnixStream::pair().expect("a pair");
        let own = std::process::id() as i32;
        assert_eq!(peer(&ours), Some(own));
        assert!(group(own).is_some_and(|group| group > 0));
        assert_eq!(group(i32::MAX), None);
    }

    #[test]
    fn a_process_has_a_name_and_a_file_is_no_terminal() {
        let own = name(std::process::id() as i32).expect("own name");
        assert!(own.starts_with("ottospace_mac"), "{own}");
        assert_eq!(name(i32::MAX), None);
        let here = std::env::current_dir().and_then(|dir| dir.canonicalize()).expect("a directory");
        assert_eq!(cwd(std::process::id() as i32).as_deref(), here.to_str());
        assert_eq!((cwd(i32::MAX), cwd(1)), (None, None), "gone, and root's");
        let file = std::fs::File::open("/dev/null").expect("open");
        assert_eq!(foreground(file.as_fd()), None);
    }

    /// A `KERN_PROCARGS2` buffer: `count`, the path and its padding, then `rest` as it lies.
    fn procargs(count: i32, path: &str, rest: &[u8]) -> Vec<u8> {
        let mut buffer = count.to_ne_bytes().to_vec();
        buffer.extend(path.as_bytes());
        buffer.extend(vec![0; (path.len() + 1).div_ceil(8) * 8 - path.len()]);
        buffer.extend(rest);
        buffer
    }

    #[test]
    fn the_environment_is_what_follows_the_arguments_to_an_empty_string() {
        let env = |list: &[&str]| Some(list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(parse_env(&procargs(2, "/bin/sleep", b"sleep\0300\0HOME=/x\0A=1\0\0junk")), env(&["HOME=/x", "A=1"]));
        assert_eq!(parse_env(&procargs(1, "/bin/sleep", b"sleep\0")), env(&[]));
    }

    #[test]
    fn arguments_are_read_by_the_layout_and_never_past_them() {
        let args = |list: &[&str]| Some(list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>());
        // As the system writes it, the environment after the arguments.
        assert_eq!(parse_args(&procargs(2, "/bin/sleep", b"sleep\0300\0HOME=/x\0")), args(&["sleep", "300"]));
        // An empty argument is one: the environment stays unread.
        assert_eq!(parse_args(&procargs(3, "/bin/echo", b"echo\0\0b\0TOKEN=s\0")), args(&["echo", "", "b"]));
        // An empty first one: the padding and it cannot be told apart. Nothing.
        assert_eq!(parse_args(&procargs(2, "/bin/sleep", b"\0300\0TOKEN=s\0")), None);
        // A count larger than what is there, out of bounds, or a buffer cut short: nothing.
        assert_eq!(parse_args(&procargs(5, "/bin/sleep", b"sleep\0300\0")), None);
        assert_eq!(parse_args(&procargs(0, "/bin/sleep", b"sleep\0")), None);
        assert_eq!(parse_args(&procargs(-1, "/bin/sleep", b"sleep\0")), None);
        assert_eq!(parse_args(&procargs(2, "/bin/sleep", b"sleep\03")), None);
        assert_eq!(parse_args(&[2, 0, 0]), None);
        assert_eq!(parse_args(&procargs(1, "/bin/x", b"\xff\0")), None);
        // Padding that is not NULs is not this layout.
        let mut odd = procargs(1, "/bin/sleep", b"sleep\0");
        odd[4 + 12] = b'x';
        assert_eq!(parse_args(&odd), None);
    }

    #[test]
    fn a_share_is_the_cpu_used_since_the_last_look() {
        let proc = |pid, began, cpu| Proc { pid, name: "tsc".into(), bytes: 0, began, cpu };
        let mut shares = Shares::default();
        let mut look = |now, procs: &[Proc]| {
            shares.since(now, 2, &[procs.to_vec()])[0].iter().map(|(_, share)| *share).collect::<Vec<_>>()
        };
        assert_eq!(look(1_000, &[proc(1, 10, 500)]), [0], "the first look");
        // 100 ticks on 2 cores: 50 used is a quarter. New since: from its start. Older, first seen: 0.
        assert_eq!(look(1_100, &[proc(1, 10, 550), proc(2, 1_050, 20), proc(3, 5, 900)]), [250_000, 100_000, 0]);
        // Pid 1 used again by a new process.
        assert_eq!(look(1_200, &[proc(1, 1_150, 40)]), [200_000]);
    }

    /// The clocks agree: a process spinning on one core reads as about one core's share.
    #[test]
    fn a_spinning_child_uses_about_a_core() {
        let mut child = std::process::Command::new("/usr/bin/yes").stdout(std::process::Stdio::null()).spawn().unwrap();
        let pid = child.id() as i32;
        let mut shares = Shares::default();
        shares.since(ticks(), 1, &[tree(pid)]);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let share = shares.since(ticks(), 1, &[tree(pid)])[0][0].1;
        child.kill().expect("kill");
        child.wait().expect("wait");
        // Low on a loaded Mac; in the wrong units it would be 40 times over.
        assert!((1..1_200_000).contains(&share), "{share}");
    }

    #[test]
    fn a_process_in_the_background_takes_its_new_children_along_and_comes_back() {
        // An agent running this in a call: all of it is in the background already.
        if in_background(std::process::id() as i32) {
            return eprintln!("skipped: call mode slows this test run");
        }
        let mut shell = std::process::Command::new("/bin/sh");
        let mut shell = shell.args(["-c", "read go; sleep 30 & wait"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let pid = shell.id() as i32;
        assert!(!in_background(pid) && set_background(pid, true) && in_background(pid));
        drop(shell.stdin.take());
        let child = (0..200).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            children(pid).first().copied()
        });
        let child = child.expect("its child");
        assert!(in_background(child), "started by one in the background");
        assert!(set_background(pid, false) && !in_background(pid));
        assert!(in_background(child), "each is put back on its own");
        assert!(set_background(child, false) && !in_background(child));
        for pid in [child, pid] {
            std::process::Command::new("/bin/kill").arg(pid.to_string()).status().expect("kill");
        }
        shell.wait().expect("wait");
        assert!(!set_background(i32::MAX, true) && !set_background(0, true) && !set_background(1, true));
    }

    #[test]
    fn a_child_is_listed_with_its_parent_until_it_is_gone() {
        let own = std::process::id() as i32;
        let mut child = std::process::Command::new("/bin/sleep").arg("30").spawn().expect("spawn");
        let pid = child.id() as i32;
        assert_eq!(parent(pid), Some(own));
        assert!(children(own).contains(&pid), "{:?}", children(own));
        assert_eq!(name(pid).as_deref(), Some("sleep"));
        assert_eq!(args(pid), Some(vec!["/bin/sleep".to_string(), "30".to_string()]));
        // It started just now, after this process; one that is gone started never.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        let (began, ours) = (started(pid).expect("its start"), started(own).expect("our start"));
        assert!(ours <= began && began <= now && now - began < 10_000, "{ours} {began} {now}");
        // Root's too: launchd, up before us.
        assert!(started(1).is_some_and(|at| 0 < at && at < ours), "{:?}", started(1));
        assert_eq!(started(i32::MAX), None);
        // An empty first argument (`exec -a ""`): nothing, not the environment.
        // Spawned directly: `spawn` returns after the exec, where `sh -c 'exec -a ""'` raced it.
        let mut empty = std::process::Command::new("/bin/sleep");
        let mut empty = std::os::unix::process::CommandExt::arg0(&mut empty, "").arg("30").spawn().unwrap();
        assert_eq!(args(empty.id() as i32), None);
        empty.kill().expect("kill");
        empty.wait().expect("wait");
        // Its tree from ours: it and us, each named, with its footprint.
        let ours = tree(own);
        assert!(ours.iter().any(|p| p.name == "sleep" && p.pid == pid && p.bytes > 0), "{ours:?}");
        assert!(ours.iter().any(|p| p.name.starts_with("ottospace_mac")), "{ours:?}");
        assert_eq!(tree(i32::MAX), vec![]);
        child.kill().expect("kill");
        child.wait().expect("wait");
        assert!(!children(own).contains(&pid));
        assert_eq!((parent(i32::MAX), children(i32::MAX), args(i32::MAX)), (None, vec![], None));
        // Root's: `proc_name` alone reads nothing of it, as of `login` in a terminal.
        assert_eq!(name(1).as_deref(), Some("launchd"));
    }
}
