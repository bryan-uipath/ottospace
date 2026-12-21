//! Where the worker's home is and how its control socket is asked, as the worker and its window
//! both reach them: compiled into each (`#[path]`), so neither drifts from the other.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ottospace_worker_core::control::{Reply, Req};

/// The socket's name in the home.
pub(crate) const SOCKET: &str = "control.sock";

/// `<OTTOSPACE_HOME or ~/.ottospace>/worker`.
pub(crate) fn home_dir() -> Result<PathBuf, String> {
    let root = match std::env::var_os("OTTOSPACE_HOME") {
        Some(home) => PathBuf::from(home),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?).join(".ottospace"),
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

/// The running worker's reply within a minute, through the socket in `home`. Blocking.
pub(crate) fn ask(home: &Path, req: &Req) -> Asked {
    let Ok(mut stream) = UnixStream::connect(home.join(SOCKET)) else { return Asked::NotRunning };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let mut line = String::new();
    let replied = serde_json::to_string(req)
        .ok()
        .and_then(|r| writeln!(stream, "{r}").ok())
        .and_then(|()| BufReader::new(stream).read_line(&mut line).ok())
        .and_then(|_| serde_json::from_str(&line).ok());
    replied.map_or(Asked::NoAnswer, Asked::Reply)
}
