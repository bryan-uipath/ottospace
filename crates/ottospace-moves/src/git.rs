//! git by a fixed argv, with no hook and no monitor. Each blocks: called on a thread.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ottospace_core::clone::GIT_PLACES;
use ottospace_core::repos::git_said;

/// The longest one git command that lands work may run: a large checkout is written by one.
pub(crate) const WITHIN: Duration = Duration::from_secs(300);
/// How long what an ended git said may take to be read.
const READ: Duration = Duration::from_secs(60);
/// The most of git's output read: a line each of a million files.
const MOST_SAID: u64 = 256 * 1024 * 1024;

/// `git -C <dir>` that runs no program of the repository's: no hook, no monitor, and none of `off`: what its
/// config names (`programs`), filters the moved files' `.gitattributes` could pick and git 2.54's own hooks.
pub(crate) fn git(dir: &Path, off: &[String]) -> Command {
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
    for name in off {
        let set: &[(&str, &str)] = match name.starts_with("filter.") {
            true => &[("clean", ""), ("smudge", ""), ("process", ""), ("required", "false")],
            false => &[("enabled", "false")],
        };
        settings.extend(set.iter().map(|(key, value)| (format!("{name}.{key}"), *value)));
    }
    // By the environment, not `-c`: a driver's name may hold a `=`.
    command.env("GIT_CONFIG_COUNT", settings.len().to_string());
    for (n, (key, value)) in settings.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{n}"), key).env(format!("GIT_CONFIG_VALUE_{n}"), value);
    }
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_LAZY_FETCH", "1").stdin(Stdio::null());
    command
}

/// The filter drivers and the hooks the config names: `filter.<name>`, `hook.<name>`. Refused: a repository's own
/// `includeIf`, which could name more in a worktree not made yet.
pub(crate) fn programs(dir: &Path, within: Duration) -> Result<Vec<String>, String> {
    let mut command = git(dir, &[]);
    command.args(["config", "-z", "--name-only", "--show-scope", "--list"]);
    let all = run(command, None, within)?;
    // Read as text: one not in UTF-8 would be turned off under another name.
    if all.contains(char::REPLACEMENT_CHARACTER) {
        return Err("its git config is not all text".into());
    }
    let (mut names, mut said) = (std::collections::BTreeSet::new(), all.split('\0'));
    while let (Some(scope), Some(key)) = (said.next(), said.next()) {
        if key.starts_with("includeif.") && matches!(scope, "local" | "worktree") {
            return Err("its git config includes another by a condition (includeIf)".into());
        }
        if key.starts_with("filter.") || key.starts_with("hook.") {
            names.extend(key.rsplit_once('.').map(|(name, _)| name.to_string()));
        }
    }
    Ok(names.into_iter().collect())
}

/// `command`'s output, `text` its stdin (none: as set). `Err`: the end of what it said, failed, late or past the
/// most read.
pub(crate) fn run(command: Command, text: Option<String>, within: Duration) -> Result<String, String> {
    said(command, text, within).map(|(out, _)| out)
}

/// `run`, and what it warned of.
pub(crate) fn said(mut command: Command, text: Option<String>, within: Duration) -> Result<(String, String), String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if text.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git: {e}"))?;
    if let (Some(text), Some(mut stdin)) = (text, child.stdin.take()) {
        std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            // Past the most, the pipe closes: git ends, failed or not.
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
        // Not read yet is not empty: a busy machine's answer must not pass for "nothing changed".
        let whole = |rx: mpsc::Receiver<String>| {
            rx.recv_timeout(READ).map_err(|_| "git's answer could not be read in time".to_string())
        };
        let (out, err) = (whole(out)?, whole(err)?);
        return if out.len() as u64 >= MOST_SAID { Err("it has too many files".into()) } else { Ok((out, err)) };
    }
    Err(git_said(&err.recv_timeout(last).unwrap_or_default()))
}

pub(crate) fn ask(dir: &Path, args: &[&str]) -> Result<String, String> {
    ask_past(dir, &[], args)
}

pub(crate) fn ask_past(dir: &Path, off: &[String], args: &[&str]) -> Result<String, String> {
    let mut command = git(dir, off);
    command.args(args);
    run(command, None, WITHIN).map(|out| out.trim().to_string())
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// What comes after the program ended is waited for, never taken as nothing said.
    #[test]
    fn a_late_answer_is_not_an_empty_one() {
        let mut late = Command::new("/bin/sh");
        late.args(["-c", "(sleep 3; echo hi) &"]).stdin(Stdio::null());
        assert_eq!(run(late, None, WITHIN).unwrap(), "hi\n");
    }
}
