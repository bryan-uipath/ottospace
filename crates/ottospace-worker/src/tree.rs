//! Ending a job's every process on macOS and Linux, which have no Job Object (plan §1, "Stopping
//! reaches every descendant"). A job's processes are found three ways: its mark, a file each holds
//! open on fd 4 (`MARK_FD`; inherited across fork, exec and a new session; read back with
//! `proc_pidfdinfo`, on Linux `/proc/<pid>/fd`); its leader's process group and session; and the parent links from any
//! process found. (An environment variable would not do: macOS shows no other process's
//! environment.) Each is stopped (`SIGSTOP`) as found, so it cannot fork while the search goes on;
//! once a full pass finds no more, all are killed, the leader last, then looked for again.
//!
//! Not found, so not ended: a process with none of the three, i.e. one that both left the tree
//! (its parent gone, a session of its own) and closed the mark (Python's `subprocess` closes
//! inherited files by default; a daemon may close them all), or one launchd started (`open`,
//! `launchctl`, an XPC service), or one forked after a pass's list that leaves the tree just as
//! its parent ends. On Linux the guard is the job's subreaper (`guard.rs`): what leaves the tree
//! becomes its child, so only what another service started (`systemd-run`, `at`) is not found while
//! the guard lives. A process found but not ended (another user's: setuid, `sudo`) is a
//! survivor: listed, never called stopped.

use std::collections::BTreeSet;
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

/// The fd each of a job's processes holds its mark on.
pub(crate) const MARK_FD: i32 = 4;

/// A job's mark: the file its processes hold open, by device and inode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    dev: u32,
    ino: u64,
    /// Its mount, as `fdinfo` says it: told without asking a filesystem.
    #[cfg(target_os = "linux")]
    mnt: u64,
}

impl Mark {
    pub(crate) fn of(path: &Path) -> Option<Self> {
        Self::at(std::fs::File::open(path).ok()?.as_raw_fd())
    }

    /// The mark this process holds on `MARK_FD`, if any.
    pub(crate) fn held() -> Option<Self> {
        Self::at(MARK_FD)
    }

    fn at(fd: i32) -> Option<Self> {
        // SAFETY: `fstat` only writes the buffer it is given.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        (unsafe { libc::fstat(fd, &mut st) } == 0).then_some(())?;
        Some(Self {
            dev: st.st_dev as u32,
            ino: st.st_ino,
            #[cfg(target_os = "linux")]
            mnt: fd_field(&std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok()?, "mnt_id:")?,
        })
    }
}

/// A job's mark file: `<home>/marks/<token>`. Made before its launch, removed after its sweep.
pub(crate) fn mark_path(home: &crate::home::Home, token: &str) -> std::path::PathBuf {
    home.path(&format!("marks/{token}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proc {
    pub(crate) pid: i32,
    pub(crate) ppid: i32,
    pub(crate) pgid: i32,
    pub(crate) sid: i32,
    pub(crate) zombie: bool,
    /// It holds the job's mark open.
    pub(crate) marked: bool,
}

/// The system's processes and signals; a fake in the tests.
pub(crate) trait Procs {
    /// This user's processes (Linux: everyone's), `marked` for `mark`.
    fn list(&self, mark: Option<Mark>) -> Vec<Proc>;
    /// False if it could not be signalled (gone, or not ours).
    fn signal(&self, pid: i32, signal: i32) -> bool;
}

/// Ends the job of `mark` (none: its mark is gone); `leader`: its group's and session's id while
/// the leader is known to be its own (not yet reaped). `between`: called once every process found
/// but the leader is killed (the driver's own `killpg`). Never touches `me`. Returns the
/// survivors.
pub(crate) fn sweep(
    procs: &impl Procs,
    mark: Option<Mark>,
    leader: Option<i32>,
    me: i32,
    between: impl FnOnce(),
) -> Vec<i32> {
    let ours = |p: &Proc, found: &BTreeSet<i32>| {
        p.pid != me
            && p.pid > 1
            && !p.zombie
            && (p.marked
                || found.contains(&p.ppid)
                // `ppid`: Linux gives the guard, `me` in its own sweep, what left the tree.
                || leader.is_some_and(|l| p.pid == l || p.ppid == l || p.pgid == l || p.sid == l))
    };
    let mut found = BTreeSet::new();
    // Bounded: each pass stops what it finds, and stopped processes start nothing.
    for _ in 0..64 {
        // The whole tree from one list, before any is stopped: stopping a group's member makes
        // a later `setsid` in it, or an exit, send the group `SIGHUP` (an orphaned group with a
        // stopped member), which can end a parent before its child is found through it.
        let list = procs.list(mark);
        let mut new = found.clone();
        loop {
            let more: Vec<i32> =
                list.iter().filter(|p| !new.contains(&p.pid) && ours(p, &new)).map(|p| p.pid).collect();
            if more.is_empty() {
                break;
            }
            new.extend(more);
        }
        let new: Vec<i32> = new.difference(&found).copied().collect();
        if new.is_empty() {
            break;
        }
        for pid in new {
            procs.signal(pid, libc::SIGSTOP);
            found.insert(pid);
        }
    }
    // All but the leader first: on Linux it is the guard, and what leaves the tree becomes its child
    // only while it lives. Until none left can be signalled.
    for _ in 0..40 {
        let left: Vec<i32> =
            procs.list(mark).iter().filter(|p| Some(p.pid) != leader && ours(p, &found)).map(|p| p.pid).collect();
        found.extend(&left);
        if left.into_iter().filter(|pid| procs.signal(*pid, libc::SIGKILL)).count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    between();
    for _ in 0..40 {
        for pid in &found {
            procs.signal(*pid, libc::SIGKILL);
        }
        let left: Vec<Proc> =
            procs.list(mark).into_iter().filter(|p| ours(p, &found) || (found.contains(&p.pid) && !p.zombie)).collect();
        if left.is_empty() {
            return Vec::new();
        }
        // A latecomer (being made as the search ended): killed too.
        found.extend(left.iter().map(|p| p.pid));
        std::thread::sleep(Duration::from_millis(25));
    }
    let left = procs.list(mark);
    found.into_iter().filter(|pid| left.iter().any(|p| p.pid == *pid && !p.zombie)).collect()
}

/// This machine's processes.
pub(crate) struct System;

impl Procs for System {
    #[cfg(target_os = "macos")]
    fn list(&self, mark: Option<Mark>) -> Vec<Proc> {
        // SAFETY: plain calls; each buffer is ours and sized as passed.
        unsafe {
            let n = libc::proc_listallpids(std::ptr::null_mut(), 0);
            let mut pids = vec![0i32; usize::try_from(n).unwrap_or(0) + 64];
            let bytes = i32::try_from(pids.len() * 4).unwrap_or(i32::MAX);
            let n = libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes);
            pids.truncate(usize::try_from(n).unwrap_or(0));
            let uid = libc::getuid();
            pids.into_iter()
                .filter_map(|pid| {
                    let mut info: libc::proc_bsdinfo = std::mem::zeroed();
                    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
                    let got = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size);
                    // The real uid: a setuid descendant (effective uid root) is still listed, and a
                    // survivor when it cannot be killed.
                    (got == size && info.pbi_ruid == uid).then(|| Proc {
                        pid,
                        ppid: info.pbi_ppid as i32,
                        pgid: info.pbi_pgid as i32,
                        sid: libc::getsid(pid),
                        // SZOMB
                        zombie: info.pbi_status == 5,
                        marked: mark.is_some_and(|m| holds(pid, m)),
                    })
                })
                .collect()
        }
    }

    /// Every user's, by bytes: a name may be no UTF-8, and a `sudo` in the job's tree is a survivor,
    /// never missed.
    #[cfg(target_os = "linux")]
    fn list(&self, mark: Option<Mark>) -> Vec<Proc> {
        let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|e| {
                let pid: i32 = e.file_name().to_str()?.parse().ok()?;
                let p = parse_stat(pid, &std::fs::read(e.path().join("stat")).ok()?)?;
                Some(Proc { marked: mark.is_some_and(|m| holds(pid, m)), ..p })
            })
            .collect()
    }

    fn signal(&self, pid: i32, signal: i32) -> bool {
        // SAFETY: plain integers.
        unsafe { libc::kill(pid, signal) == 0 }
    }
}

/// `/proc/<pid>/stat`: `pid (name) state ppid pgrp session …`. Read from the last `)`: the name is
/// the process's own, any bytes, a `)` too.
#[cfg(target_os = "linux")]
fn parse_stat(pid: i32, stat: &[u8]) -> Option<Proc> {
    let after = stat.iter().rposition(|b| *b == b')')? + 1;
    let mut fields = std::str::from_utf8(&stat[after..]).ok()?.split_whitespace();
    let state = fields.next()?;
    let mut id = || fields.next()?.parse().ok();
    let (ppid, pgid, sid) = (id()?, id()?, id()?);
    // `num_threads`, the 20th field. A first thread that ended is `Z` while the others run on.
    let threads: i32 = fields.nth(13)?.parse().ok()?;
    Some(Proc { pid, ppid, pgid, sid, zombie: matches!(state, "Z" | "X") && threads <= 1, marked: false })
}

/// Whether `pid` holds `mark` open, on any fd of any thread: a first thread that ended has none,
/// the others keep theirs. Unreadable (it ended, or is another user's): no.
#[cfg(target_os = "linux")]
fn holds(pid: i32, mark: Mark) -> bool {
    let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return false };
    threads.flatten().any(|t| {
        let Ok(fds) = std::fs::read_dir(t.path().join("fd")) else { return false };
        fds.flatten().any(|fd| {
            // `fdinfo` first: it asks no filesystem, and a stat of a hung mount's file never returns.
            let info = std::fs::read_to_string(t.path().join("fdinfo").join(fd.file_name())).unwrap_or_default();
            fd_field(&info, "mnt_id:") == Some(mark.mnt)
                && fd_field(&info, "ino:").is_none_or(|ino| ino == mark.ino)
                && std::fs::metadata(fd.path()).is_ok_and(|m| m.dev() as u32 == mark.dev && m.ino() == mark.ino)
        })
    })
}

/// A number in `/proc/<pid>/fdinfo/<fd>` (`ino:` from Linux 5.14).
#[cfg(target_os = "linux")]
fn fd_field(info: &str, name: &str) -> Option<u64> {
    info.lines().find_map(|l| l.strip_prefix(name))?.trim().parse().ok()
}

/// `proc_fileinfo` then `vnode_info`: `<sys/proc_info.h>`'s `vnode_fdinfo`, which libc lacks.
#[cfg(target_os = "macos")]
#[repr(C)]
struct VnodeFdInfo {
    openflags: u32,
    status: u32,
    offset: libc::off_t,
    kind: i32,
    guardflags: u32,
    vnode: libc::vnode_info,
}

/// `PROC_PIDFDVNODEINFO`.
#[cfg(target_os = "macos")]
const PIDFD_VNODE: i32 = 1;

/// Whether `pid` holds `mark` open: on `MARK_FD`, else on any fd (it may have moved it).
#[cfg(target_os = "macos")]
fn holds(pid: i32, mark: Mark) -> bool {
    let is = |fd: i32| {
        // SAFETY: a zeroed plain struct and its size.
        let mut info: VnodeFdInfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<VnodeFdInfo>() as i32;
        let got = unsafe { libc::proc_pidfdinfo(pid, fd, PIDFD_VNODE, (&raw mut info).cast(), size) };
        got == size && info.vnode.vi_stat.vst_dev == mark.dev && info.vnode.vi_stat.vst_ino == mark.ino
    };
    if is(MARK_FD) {
        return true;
    }
    // SAFETY: the first call asks the size; the second fills a buffer of it.
    unsafe {
        let bytes = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0);
        let each = std::mem::size_of::<libc::proc_fdinfo>();
        let mut fds: Vec<libc::proc_fdinfo> = vec![std::mem::zeroed(); usize::try_from(bytes).unwrap_or(0) / each + 16];
        let got = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), (fds.len() * each) as i32);
        fds.truncate(usize::try_from(got).unwrap_or(0) / each);
        fds.iter().any(|f| f.proc_fdtype == libc::PROX_FDTYPE_VNODE as u32 && f.proc_fd != MARK_FD && is(f.proc_fd))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Processes that fork when a parent is not stopped, and die when killed.
    struct Fake {
        procs: RefCell<Vec<Proc>>,
        stopped: RefCell<BTreeSet<i32>>,
        /// Not ours to kill: another user's.
        theirs: Vec<i32>,
        /// `(parent, child)`: the child appears the first time the list is read while the parent runs.
        forks: RefCell<Vec<(i32, Proc)>>,
        /// Ended by the first stop (an orphaned group's `SIGHUP`), their children reparented.
        hups: Vec<i32>,
    }

    fn p(pid: i32, ppid: i32, pgid: i32, marked: bool) -> Proc {
        Proc { pid, ppid, pgid, sid: pgid, zombie: false, marked }
    }

    impl Procs for Fake {
        fn list(&self, _: Option<Mark>) -> Vec<Proc> {
            let stopped = self.stopped.borrow();
            let (born, unborn): (Vec<_>, Vec<_>) = self.forks.take().into_iter().partition(|(parent, _)| {
                !stopped.contains(parent) && self.procs.borrow().iter().any(|q| q.pid == *parent)
            });
            *self.forks.borrow_mut() = unborn;
            self.procs.borrow_mut().extend(born.into_iter().map(|(_, c)| c));
            self.procs.borrow().clone()
        }

        fn signal(&self, pid: i32, signal: i32) -> bool {
            if self.theirs.contains(&pid) {
                return false;
            }
            match signal {
                libc::SIGSTOP => {
                    self.stopped.borrow_mut().insert(pid);
                    let mut procs = self.procs.borrow_mut();
                    procs.retain(|q| !self.hups.contains(&q.pid));
                    procs.iter_mut().filter(|q| self.hups.contains(&q.ppid)).for_each(|q| q.ppid = 1);
                }
                _ => self.procs.borrow_mut().retain(|q| q.pid != pid),
            }
            true
        }
    }

    fn fake(procs: Vec<Proc>, theirs: Vec<i32>, forks: Vec<(i32, Proc)>) -> Fake {
        Fake {
            procs: RefCell::new(procs),
            stopped: RefCell::default(),
            theirs,
            forks: RefCell::new(forks),
            hups: vec![],
        }
    }

    #[test]
    fn the_group_the_tree_and_the_marked_end_and_nothing_else() {
        let f = fake(
            vec![
                p(1, 0, 1, false),
                p(10, 1, 10, true),
                p(11, 10, 10, false),
                // Left the group; its parent is ours.
                p(12, 11, 12, false),
                // Reparented to launchd, in its own session: found by its mark.
                p(13, 1, 13, true),
                // Its child, unmarked: found by its parent.
                p(14, 13, 13, false),
                // Someone else's.
                p(20, 1, 20, false),
                p(99, 1, 99, false),
            ],
            vec![],
            vec![],
        );
        assert_eq!(sweep(&f, None, Some(10), 99, || ()), Vec::<i32>::new());
        let left: Vec<i32> = f.procs.borrow().iter().map(|q| q.pid).collect();
        assert_eq!(left, vec![1, 20, 99]);
    }

    /// A parent ended as the first is stopped: its child, in a session of its own, was already
    /// found through it, from the same list.
    #[test]
    fn a_child_is_found_through_a_parent_that_dies_once_the_freeze_starts() {
        let mut f = fake(vec![p(10, 1, 10, true), p(11, 10, 10, false), p(12, 11, 12, false)], vec![], vec![]);
        f.hups = vec![11];
        assert!(sweep(&f, None, None, 99, || ()).is_empty());
        assert!(f.procs.borrow().is_empty());
    }

    #[test]
    fn a_child_forked_during_the_search_is_found_through_its_parent() {
        let f = fake(vec![p(10, 1, 10, true)], vec![], vec![(10, p(30, 10, 30, false))]);
        // 10 forks 30 before it is stopped: the next pass finds 30 by its parent.
        assert!(sweep(&f, None, None, 99, || ()).is_empty());
        assert!(f.procs.borrow().is_empty());
    }

    #[test]
    fn what_cannot_be_ended_is_listed_as_surviving() {
        let f = fake(vec![p(10, 1, 10, true), p(11, 10, 10, false)], vec![11], vec![]);
        assert_eq!(sweep(&f, None, Some(10), 99, || ()), vec![11]);
    }

    /// The guard (Linux's subreaper) outlives the rest: what they leave behind is still given to it.
    #[test]
    fn the_leader_is_the_last_to_end() {
        let f = fake(vec![p(10, 1, 10, true), p(11, 10, 10, false), p(12, 11, 12, false)], vec![], vec![]);
        let left = || f.procs.borrow().iter().map(|q| q.pid).collect::<Vec<_>>();
        assert!(sweep(&f, None, Some(10), 99, || assert_eq!(left(), vec![10])).is_empty());
        assert!(left().is_empty());
    }

    #[test]
    fn without_a_leader_only_marks_and_their_trees_count() {
        let f = fake(vec![p(10, 1, 10, false), p(11, 10, 10, false), p(12, 1, 12, true)], vec![], vec![]);
        assert!(sweep(&f, None, None, 99, || ()).is_empty());
        let left: Vec<i32> = f.procs.borrow().iter().map(|q| q.pid).collect();
        assert_eq!(left, vec![10, 11], "the group is the driver's killpg's, run between");
    }

    /// The guard's own sweep on Linux: `me` is the leader, and a process that left the tree and
    /// shed the mark is its child.
    #[test]
    fn what_was_given_to_the_guard_ends_and_the_guard_does_not() {
        let f = fake(vec![p(10, 1, 10, true), p(13, 10, 13, false), p(14, 13, 14, false)], vec![], vec![]);
        assert!(sweep(&f, None, Some(10), 10, || ()).is_empty());
        let left: Vec<i32> = f.procs.borrow().iter().map(|q| q.pid).collect();
        assert_eq!(left, vec![10]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_is_read_from_proc_whatever_its_name() {
        let stat = |name: &[u8], state: &str, threads: i32| {
            let rest = format!(") {state} 3 5 4 0 -1 0 0 0 0 0 0 0 0 0 20 0 {threads} 0 99");
            parse_stat(7, &[b"7 (", name, rest.as_bytes()].concat())
        };
        let read = |zombie| Some(Proc { pid: 7, ppid: 3, pgid: 5, sid: 4, zombie, marked: false });
        assert_eq!(stat(b"sleep", "S", 1), read(false));
        assert_eq!(stat(b"a) S 1 1 1", "Z", 1), read(true), "its name is not its state");
        assert_eq!(stat(b"\xff\xfe", "S", 1), read(false), "a name of any bytes");
        assert_eq!(stat(b"sleep", "Z", 2), read(false), "its first thread ended, another runs");
        assert_eq!(parse_stat(7, b"7 (sleep) S 3"), None);
    }

    /// The real thing: a process that holds the mark, in a session of its own, its parent gone,
    /// is found and ended.
    #[test]
    fn a_real_marked_orphan_ends() {
        let path = std::env::temp_dir().join(format!("ottospace-worker-mark-{}", std::process::id()));
        let file = std::fs::File::create(&path).unwrap();
        let mark = Mark::of(&path);
        let fd = std::os::fd::AsRawFd::as_raw_fd(&file);
        let mut command = std::process::Command::new("/usr/bin/perl");
        command.args(["-e", "use POSIX; if (fork) { exit } POSIX::setsid(); sleep 60"]);
        // SAFETY: `dup2` is async-signal-safe.
        unsafe {
            // Copied above 10 first: on fd 4 already, `dup2` onto itself would keep close-on-exec.
            std::os::unix::process::CommandExt::pre_exec(&mut command, move || {
                let high = libc::fcntl(fd, libc::F_DUPFD, 10);
                if high == -1 || libc::dup2(high, MARK_FD) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(high);
                Ok(())
            });
        }
        command.spawn().unwrap().wait().unwrap();
        let find = || {
            System
                .list(mark)
                .into_iter()
                .filter(|q| q.marked && !q.zombie && q.pid != std::process::id() as i32)
                .count()
        };
        for _ in 0..100 {
            if find() == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let found = find();
        let survivors = sweep(&System, mark, None, std::process::id() as i32, || ());
        drop(file);
        let _ = std::fs::remove_file(&path);
        assert_eq!(found, 1, "the orphan, by its mark");
        assert!(survivors.is_empty());
        assert_eq!(find(), 0);
    }
}
