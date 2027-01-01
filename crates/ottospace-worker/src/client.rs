//! Where the worker's home is and how its control socket is asked, as the worker and its window
//! both reach them: compiled into each (`#[path]`), so neither drifts from the other.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ottospace_worker_core::control::{Reply, Req};

/// The socket's name in the home.
#[cfg(unix)]
pub(crate) const SOCKET: &str = "control.sock";

/// On Windows: the file in the home naming the worker's pipe, and every such name's start.
#[cfg(windows)]
pub(crate) const PIPE_FILE: &str = "control.pipe";
#[cfg(windows)]
pub(crate) const PIPE_PREFIX: &str = r"\\.\pipe\ottospace-worker-";

/// How long a reply may take (a stop ending many jobs, say).
const REPLY: Duration = Duration::from_secs(60);

/// `<OTTOSPACE_HOME, else ~/.ottospace or %LOCALAPPDATA%\ottospace>/worker`.
pub(crate) fn home_dir() -> Result<PathBuf, String> {
    #[cfg(unix)]
    let user = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".ottospace"));
    #[cfg(windows)]
    let user = || Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("ottospace"));
    let root = match std::env::var_os("OTTOSPACE_HOME") {
        Some(home) => PathBuf::from(home),
        None => user().ok_or("no home folder (HOME, or LOCALAPPDATA on Windows)")?,
    };
    // Absolute: a job's runner config folder is given from it, and a job runs elsewhere.
    std::path::absolute(root.join("worker")).map_err(|e| e.to_string())
}

/// What the worker's socket gave.
pub(crate) enum Asked {
    Reply(Reply),
    NotRunning,
    /// It runs, but gave no reply in time (busy stopping jobs, say).
    NoAnswer,
}

/// The running worker's reply within `REPLY`, through the socket in `home`. Blocking. Read on a
/// thread: a Windows pipe has no read timeout of its own.
pub(crate) fn ask(home: &Path, req: &Req) -> Asked {
    let Some(mut stream) = connect(home) else { return Asked::NotRunning };
    if serde_json::to_string(req).ok().and_then(|r| writeln!(stream, "{r}").ok()).is_none() {
        return Asked::NoAnswer;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stream).read_line(&mut line).map(|_| tx.send(line));
    });
    let replied = rx.recv_timeout(REPLY).ok().and_then(|line| serde_json::from_str(&line).ok());
    replied.map_or(Asked::NoAnswer, Asked::Reply)
}

#[cfg(unix)]
fn connect(home: &Path) -> Option<std::os::unix::net::UnixStream> {
    let stream = std::os::unix::net::UnixStream::connect(home.join(SOCKET)).ok()?;
    // Ends the reading thread too, where a stuck worker never answers.
    stream.set_read_timeout(Some(REPLY)).ok()?;
    Some(stream)
}

/// The pipe by the name the worker wrote in its home, never letting it impersonate the client
/// beyond identification.
#[cfg(windows)]
fn connect(home: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `SECURITY_IDENTIFICATION`.
    const IDENTIFY: u32 = 0x0001_0000;
    let name = std::fs::read_to_string(home.join(PIPE_FILE)).ok()?;
    // As the worker writes it (`pipe.rs`): the prefix, 32 hex digits.
    let hex = name.strip_prefix(PIPE_PREFIX)?;
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut open = std::fs::OpenOptions::new();
    open.read(true).write(true).security_qos_flags(IDENTIFY);
    // Every instance busy with another client (`ERROR_PIPE_BUSY`): tried again, briefly.
    for _ in 0..40 {
        match open.open(&name) {
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(Duration::from_millis(50)),
            opened => return opened.ok(),
        }
    }
    None
}
