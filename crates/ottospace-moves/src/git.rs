//! git by a fixed argv, with no hook and no monitor. Each blocks: called on a thread.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ottospace_core::clone::GIT_PLACES;
use ottospace_core::repos::git_said;

/// The longest one git command may run: a large checkout is written by one.
pub(crate) const WITHIN: Duration = Duration::from_secs(300);
/// The most of git's output read: a size a line of a million files.
const MOST_SAID: u64 = 16 * 1024 * 1024;

/// `git -C <dir>` that runs no program of the repository's: no hook, no monitor, and none of `filters`
/// (drivers its config names, which the moved files' `.gitattributes` could pick).
pub(crate) fn git(dir: &Path, filters: &[String]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    for name in GIT_PLACES {
        command.env_remove(name);
    }
    let mut settings: Vec<(String, &str)> = [
        ("core.hooksPath", "/dev/null"),
        ("core.fsmonitor", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("submodule.recurse", "false"),
    ]
    .map(|(key, value)| (key.to_string(), value))
    .to_vec();
    for name in filters {
        let set = [("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")];
        settings.extend(set.map(|(key, value)| (format!("filter.{name}.{key}"), value)));
    }
    // By the environment, not `-c`: a driver's name may hold a `=`.
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (n, (key, value)) in settings.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{n}"), key).env(format!("GIT_CONFIG_VALUE_{n}"), value);
    }
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_LAZY_FETCH", "1");
    command
}

/// The filter drivers the config names, `filter.<name>.<key>` each.
pub(crate) fn filters(dir: &Path) -> Result<Vec<String>, String> {
    let mut command = git(dir, &[]);
    command.args(["config", "-z", "--name-only", "--list"]);
    let all = run(command, Stdio::null(), None)?;
    let names = all.split('\0').filter_map(|key| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0.to_string()));
    Ok(names.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
}

/// `command`'s output, its stdin `input`; `Err`: the end of what it said, failed or late.
pub(crate) fn run(command: Command, input: Stdio, text: Option<String>) -> Result<String, String> {
    run_for(command, input, text, WITHIN)
}

pub(crate) fn run_for(
    mut command: Command,
    input: Stdio,
    text: Option<String>,
    within: Duration,
) -> Result<String, String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .stdin(if text.is_some() { Stdio::piped() } else { input })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (text, child.stdin.take()) {
        std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            // Past the most, the pipe closes: git ends, failed.
            let _ = pipe.map(|pipe| pipe.take(MOST_SAID).read_to_end(&mut out));
            tx.send(String::from_utf8_lossy(&out).into_owned())
        });
        rx
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| format!("git: {e}"))? {
            Some(status) => break status,
            None if start.elapsed() > within => {
                end(&mut child);
                return Err(format!("git took longer than {} s", within.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let last = Duration::from_secs(2);
    if status.success() {
        return Ok(out.recv_timeout(last).unwrap_or_default());
    }
    Err(git_said(&err.recv_timeout(last).unwrap_or_default()))
}

pub(crate) fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    ask_past(dir, &[], args)
}

pub(crate) fn ask_past(dir: &Path, filters: &[String], args: &[&str]) -> Result<String, String> {
    let mut command = git(dir, filters);
    command.args(args);
    run(command, Stdio::null(), None).map(|out| out.trim().to_string())
}

/// `child`, a group of its own, and all it started.
pub fn end(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: its own group, its leader not yet reaped.
    unsafe {
        libc::killpg(child.id() as i32, libc::SIGKILL)
    };
    let _ = child.kill();
    let _ = child.wait();
}
