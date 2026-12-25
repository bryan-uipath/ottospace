//! A child process in a session of its own, started without `fork` (macOS): with Chromium loaded,
//! macOS's fork handlers can crash the child before it runs the program.

use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::ExitStatusExt;
use std::process::{ChildStderr, ChildStdin, ChildStdout, ExitStatus};

/// As `std::process::Child`, which only std can make.
pub struct Child {
    pid: u32,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
}

impl From<std::process::Child> for Child {
    fn from(child: std::process::Child) -> Self {
        Self { pid: child.id(), stdin: child.stdin, stdout: child.stdout, stderr: child.stderr }
    }
}

impl Child {
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Reaps it once it exits. Call it once: the id may name another process after.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let mut status = 0;
        // SAFETY: `status` is an integer `waitpid` writes into.
        while unsafe { libc::waitpid(self.pid.cast_signed(), &mut status, 0) } == -1 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(ExitStatus::from_raw(status))
    }
}

/// Starts `command` with piped stdin and stdout, and stderr piped or `/dev/null`. Give it an absolute
/// program. Its stdio, `env_clear`, `arg0` and `pre_exec` are not seen: `Command` has no way to read them.
pub fn spawn(command: &std::process::Command, pipe_stderr: bool) -> io::Result<Child> {
    /// `<spawn.h>`'s, not in the libc crate.
    const POSIX_SPAWN_SETSID: libc::c_int = 0x0400;

    let text = |text: &OsStr| match text.as_bytes() {
        // What `Command` holds in place of a text with a NUL, which std's own `spawn` refuses.
        b"<string-with-nul>" => Err(io::Error::new(io::ErrorKind::InvalidInput, "nul byte found in provided data")),
        bytes => CString::new(bytes).map_err(io::Error::from),
    };
    let args = std::iter::once(command.get_program()).chain(command.get_args());
    let args = args.map(text).collect::<io::Result<Vec<_>>>()?;
    let mut vars: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => drop(vars.insert(name.into(), value.into())),
            None => drop(vars.remove(name)),
        }
    }
    let vars = vars
        .into_iter()
        .map(|(name, value)| CString::new([name.into_vec(), value.into_vec()].join(&b'=')).map_err(io::Error::from));
    let vars = vars.collect::<io::Result<Vec<_>>>()?;
    let dir = command.get_current_dir().map(|dir| text(dir.as_os_str())).transpose()?;
    let pointers = |list: &[CString]| -> Vec<*mut libc::c_char> {
        list.iter().map(|s| s.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect()
    };
    let (argv, envp) = (pointers(&args), pointers(&vars));

    // Close-on-exec, all of them: the child has only the copies on 0, 1 and 2.
    let (stdin_read, stdin) = io::pipe()?;
    let (stdout, stdout_write) = io::pipe()?;
    let (stderr, stderr_write) = if pipe_stderr { Some(io::pipe()?) } else { None }.unzip();

    let check = |code: libc::c_int| if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code)) };
    let mut pid = 0;
    // SAFETY: `actions` and `attrs` are made before use and destroyed after; every pointer given is
    // to a value that outlives the call, `argv` and `envp` ending in null.
    unsafe {
        let mut actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
        check(libc::posix_spawn_file_actions_init(&mut actions))?;
        let mut attrs: libc::posix_spawnattr_t = std::mem::zeroed();
        if let Err(error) = check(libc::posix_spawnattr_init(&mut attrs)) {
            libc::posix_spawn_file_actions_destroy(&mut actions);
            return Err(error);
        }
        let spawned = (|| {
            check(libc::posix_spawn_file_actions_adddup2(&mut actions, stdin_read.as_raw_fd(), 0))?;
            check(libc::posix_spawn_file_actions_adddup2(&mut actions, stdout_write.as_raw_fd(), 1))?;
            check(match &stderr_write {
                Some(pipe) => libc::posix_spawn_file_actions_adddup2(&mut actions, pipe.as_raw_fd(), 2),
                None => {
                    libc::posix_spawn_file_actions_addopen(&mut actions, 2, c"/dev/null".as_ptr(), libc::O_WRONLY, 0)
                }
            })?;
            if let Some(dir) = &dir {
                check(libc::posix_spawn_file_actions_addchdir_np(&mut actions, dir.as_ptr()))?;
            }
            // As std: Rust ignores SIGPIPE, which the child must not inherit; the signal mask it does.
            let mut defaults: libc::sigset_t = 0;
            libc::sigemptyset(&mut defaults);
            libc::sigaddset(&mut defaults, libc::SIGPIPE);
            check(libc::posix_spawnattr_setsigdefault(&mut attrs, &defaults))?;
            let flags = POSIX_SPAWN_SETSID | libc::POSIX_SPAWN_SETSIGDEF;
            check(libc::posix_spawnattr_setflags(&mut attrs, flags as libc::c_short))?;
            check(libc::posix_spawnp(&mut pid, argv[0], &actions, &attrs, argv.as_ptr(), envp.as_ptr()))
        })();
        libc::posix_spawnattr_destroy(&mut attrs);
        libc::posix_spawn_file_actions_destroy(&mut actions);
        spawned?;
    }
    Ok(Child {
        pid: pid.cast_unsigned(),
        stdin: Some(OwnedFd::from(stdin).into()),
        stdout: Some(OwnedFd::from(stdout).into()),
        stderr: stderr.map(|pipe| OwnedFd::from(pipe).into()),
    })
}
