//! `clone`: a repository the user named on their Mac, cloned on this machine and shared with their mains.
//! It reads one JSON line, `{"repo": "owner/name", "progress": true}`, on its stdin. By the user's `gh` where it is signed in,
//! else plain `git`, its command and progress printed if the main asked: no prompt, no hook. Staged hidden beside its place, never over anything. Stdin's end
//! (the main's SSH session gone) or its time up ends it, with every process it started.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::clone::{self, Failure, Remote, STAGING};

use crate::control;
use crate::home::Home;
use crate::{join, signin};

/// The longest a clone may run; the main waits a little longer.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How often git's last line is passed on, at most.
const LINE_EVERY: Duration = Duration::from_millis(500);
/// How much of the error output is kept for the failure.
const MOST_SAID: usize = 4096;

#[derive(serde::Deserialize)]
struct Ask {
    repo: String,
    /// A main that reads the lines before the last: an older one keeps only so much.
    #[serde(default)]
    progress: bool,
}

pub(crate) fn clone(home: &Home) -> Result<(), String> {
    let ask: Ask = join::line(&mut std::io::stdin().lock())?;
    let remote = clone::parse(&ask.repo).ok_or("not a repository's owner/name")?;
    let user = std::env::home_dir().ok_or("no home folder")?;
    // Known before a long download, not after.
    if control::current(home)?.folders.iter().filter(|f| Path::new(&f.path).is_dir()).count() >= join::MOST {
        return Err(format!("{} folders are shared there already, the most there may be", join::MOST));
    }
    let gone = Arc::new(AtomicBool::new(false));
    let ended = gone.clone();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        ended.store(true, Ordering::Relaxed);
    });
    // Its main gone, nobody reads: no failure of the clone's.
    let say = |line: String| {
        if ask.progress {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}").and_then(|()| out.flush());
        }
    };
    let dest = into(&folder(&user), &remote, |to| fetch(&remote, to, &gone, &say))?;
    let path = dest.to_str().and_then(crate::paths::folder).ok_or("its path cannot be shared")?;
    join::grant(home, path).map_err(|why| format!("cloned, but not shared: {why}"))?;
    println!("cloned");
    Ok(())
}

/// Where the user's repositories are: `~/workspace` if there is one, else `~`; both are shared by `join`.
fn folder(user: &Path) -> PathBuf {
    let workspace = user.join("workspace");
    if workspace.is_dir() { workspace } else { user.to_path_buf() }
}

/// `<dir>/<name>`, made by `fetch` in a hidden folder of this run's own, then renamed.
fn into(dir: &Path, remote: &Remote, fetch: impl Fn(&Path) -> Result<(), String>) -> Result<PathBuf, String> {
    let dest = dir.join(&remote.name);
    let free = || match std::fs::symlink_metadata(&dest) {
        Ok(_) => Err(format!("{} is there already", dest.display())),
        Err(_) => Ok(()),
    };
    free()?;
    let prefix = format!("{STAGING}{}.", remote.name);
    clear_dead(dir, &prefix);
    let staging = dir.join(format!("{prefix}{}", std::process::id()));
    std::fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let made = fetch(&staging).and_then(|()| match staging.join(".git").is_dir() {
        true => free(),
        false => Err("it ended with no repository there".into()),
    });
    let made = made.and_then(|()| place(&staging, &dest));
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    made.map(|()| dest)
}

/// `staging` moved to `dest`, over nothing: on Unix onto an empty folder this just made, which fails if one
/// is there; a rename onto one no longer empty fails too.
fn place(staging: &Path, dest: &Path) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", dest.display());
    if cfg!(unix) {
        std::fs::create_dir(dest).map_err(said)?;
    }
    std::fs::rename(staging, dest).map_err(|e| {
        if cfg!(unix) {
            let _ = std::fs::remove_dir(dest);
        }
        said(e)
    })
}

/// What a crashed run left (the machine restarted): its folder names its process, gone now.
fn clear_dead(dir: &Path, prefix: &str) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let pid = entry.file_name().to_str().and_then(|n| n.strip_prefix(prefix)?.parse::<u32>().ok());
        if pid.is_some_and(|pid| !alive(pid)) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 asks only. Another user's is alive too (EPERM).
    let found = unsafe { libc::kill(pid as i32, 0) } == 0;
    found || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Not asked on Windows: left.
#[cfg(not(unix))]
fn alive(_: u32) -> bool {
    true
}

fn fetch(remote: &Remote, to: &Path, gone: &AtomicBool, say: &dyn Fn(String)) -> Result<(), String> {
    // As the main asks (its `SIGNED`): the account in use alone, and no token renewed, as this may be cut
    // off. A `gh` that does not know the flag renews none.
    let gh = [&["--no-refresh"][..], &[]].iter().any(|flag| {
        let mut token = Command::new("gh");
        token.args(["auth", "token", "--hostname", "github.com"]).args(*flag).env_remove("GH_HOST");
        signin::output_within(token).is_some_and(|(ok, _)| ok)
    });
    let mut command = Command::new(if gh { "gh" } else { "git" });
    match gh {
        true => {
            say(format!("{}gh repo clone {}", clone::RAN, remote.slug()));
            let flags = ["--", "--progress", "--no-recurse-submodules"];
            command.args(["repo", "clone", &remote.slug()]).arg(to).args(flags)
        }
        false => {
            let url = format!("https://github.com/{}", remote.slug());
            say(format!("{}git clone {url}", clone::RAN));
            command.args(["clone", "--progress", "--no-recurse-submodules"]).arg(url).arg(to)
        }
    };
    command.env_remove("GH_HOST").env("GIT_TERMINAL_PROMPT", "0").env("GIT_ASKPASS", "false");
    command.env("GIT_CONFIG_COUNT", "1");
    command.env("GIT_CONFIG_KEY_0", "core.hooksPath").env("GIT_CONFIG_VALUE_0", "/dev/null");
    clone::GIT_PLACES.iter().for_each(|name| drop(command.env_remove(name)));
    let Err(said) = finish(command, gone, TIMEOUT, say)? else { return Ok(()) };
    if !gh && (said.contains("could not read Username") || said.contains("could not read Password")) {
        return Err(
            "no such public repository; for a private one, sign in to GitHub there first (gh auth login)".into()
        );
    }
    Err(Failure::Said(said).explain(remote, ""))
}

/// `command` to its end, its last line said as it changes: `Ok(Err(..))` the end of its error output, failed;
/// `Err`: ended here, all it started with it.
fn finish(
    mut command: Command,
    gone: &AtomicBool,
    within: Duration,
    say: &dyn Fn(String),
) -> Result<Result<(), String>, String> {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let name = command.get_program().to_string_lossy().into_owned();
    let child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| format!("{name}: {e}"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let said = Arc::new(Mutex::new(Vec::new()));
    if let Some(mut pipe) = child.stderr.take() {
        let said = said.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n @ 1..) = pipe.read(&mut buf) {
                if let Ok(mut said) = said.lock() {
                    said.extend_from_slice(&buf[..n]);
                    let cut = said.len().saturating_sub(MOST_SAID);
                    said.drain(..cut);
                }
            }
            tx.send(())
        });
    }
    let text = || said.lock().map(|said| String::from_utf8_lossy(&said).into_owned()).unwrap_or_default();
    let (start, mut shown, mut last) = (Instant::now(), Instant::now(), String::new());
    loop {
        if gone.load(Ordering::Relaxed) || start.elapsed() > within {
            ottospace_moves::git::end(&mut child);
            let late = !gone.load(Ordering::Relaxed);
            return Err(if late { "it took longer than 30 minutes" } else { "its SSH session ended" }.into());
        }
        match child.try_wait().map_err(|e| format!("{name}: {e}"))? {
            Some(status) if status.success() => return Ok(Ok(())),
            Some(_) => {
                let _ = rx.recv_timeout(Duration::from_secs(2));
                return Ok(Err(text()));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
        if shown.elapsed() >= LINE_EVERY {
            shown = Instant::now();
            let text = text();
            if let Some(line) = clone::last_line(&text).filter(|line| *line != last) {
                last = line.to_string();
                say(format!("{}{last}", clone::AT));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_is_staged_and_lands_over_nothing() {
        let dir = std::env::temp_dir().join(format!("ottospace-worker-clone-{}", std::process::id()));
        let dir = crate::paths::Scratch(dir);
        std::fs::create_dir_all(dir.0.join("workspace")).unwrap();
        let at = folder(&dir.0);
        assert_eq!(at, dir.0.join("workspace"));
        let remote = Remote::new("octo", "hello").unwrap();
        let names = || std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name()).collect::<Vec<_>>();
        assert_eq!(into(&at, &remote, |_| Err("no".into())), Err("no".into()));
        assert!(into(&at, &remote, |_| Ok(())).unwrap_err().contains("no repository"));
        assert!(names().is_empty(), "nothing left: {:?}", names());
        let git = |to: &Path| std::fs::create_dir(to.join(".git")).map_err(|e| e.to_string());
        assert_eq!(into(&at, &remote, git), Ok(at.join("hello")));
        let again = into(&at, &remote, |_| panic!("nothing runs"));
        assert!(again.unwrap_err().contains("already"));
        assert_eq!(names(), ["hello"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_clones_last_line_is_said_as_it_changes() {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", r"printf 'Receiving:  10%%\rReceiving:  45%%\r' >&2; sleep 2; echo 'fatal: oops' >&2; exit 1"]);
        let said = std::cell::RefCell::new(Vec::new());
        let say = |line| said.borrow_mut().push(line);
        let failed = finish(c, &AtomicBool::new(false), Duration::from_secs(60), &say).unwrap().unwrap_err();
        assert!(failed.ends_with("fatal: oops\n"), "{failed}");
        assert_eq!(said.borrow()[0], "at: Receiving:  45%", "once: {said:?}");
        assert!(said.borrow().iter().filter(|l| l.contains("45%")).count() == 1, "{said:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_clone_out_of_time_or_cut_off_ends_with_all_it_started() {
        let dir = std::env::temp_dir().join(format!("ottospace-worker-clone-end-{}", std::process::id()));
        let dir = crate::paths::Scratch(dir);
        std::fs::create_dir_all(&dir.0).unwrap();
        let slow = |name: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", "sleep 30 & echo $! > \"$0\"; wait"]).arg(dir.0.join(name));
            c
        };
        let child = |name: &str| -> u32 { std::fs::read_to_string(dir.0.join(name)).unwrap().trim().parse().unwrap() };
        let ends = |pid| {
            (0..100).any(|_| {
                !alive(pid) || {
                    std::thread::sleep(Duration::from_millis(50));
                    false
                }
            })
        };
        let late = finish(slow("late"), &AtomicBool::new(false), Duration::from_secs(1), &|_| {});
        assert!(late.unwrap_err().contains("30 minutes") && ends(child("late")));
        let gone = AtomicBool::new(false);
        let cut = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_secs(1));
                gone.store(true, Ordering::Relaxed)
            });
            finish(slow("cut"), &gone, Duration::from_secs(60), &|_| {})
        });
        assert!(cut.unwrap_err().contains("SSH") && ends(child("cut")));
        // Its own folder of a run that crashed goes; a live one's stays.
        let (dead, live) = (child("late"), std::process::id());
        for pid in [dead, live] {
            std::fs::create_dir(dir.0.join(format!("{STAGING}hello.{pid}"))).unwrap();
        }
        clear_dead(&dir.0, &format!("{STAGING}hello."));
        assert!(!dir.0.join(format!("{STAGING}hello.{dead}")).exists());
        assert!(dir.0.join(format!("{STAGING}hello.{live}")).exists());
    }
}
