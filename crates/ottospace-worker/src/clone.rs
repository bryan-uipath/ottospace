//! `clone`: a repository the user named on their Mac, cloned on this machine and shared with their mains.
//! It reads one JSON line, `{"repo": "owner/name"}`, on its stdin. By the user's `gh` where it is signed in,
//! else plain `git` (a public one): no prompt, no hook. Staged hidden beside its place, never over anything.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use ottospace_core::clone::{self, Failure, Remote, STAGING};

use crate::home::Home;
use crate::join;

/// The longest a clone may run; the main waits a little longer.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(serde::Deserialize)]
struct Ask {
    repo: String,
}

pub(crate) fn clone(home: &Home) -> Result<(), String> {
    let ask: Ask = join::line(&mut std::io::stdin().lock())?;
    let remote = clone::parse(&ask.repo).ok_or("not a repository's owner/name")?;
    let user = std::env::home_dir().ok_or("no home folder")?;
    let dest = into(&folder(&user), &remote, |to| fetch(&remote, to))?;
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
    let staging = dir.join(format!("{STAGING}{}.{}", remote.name, std::process::id()));
    std::fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let made = fetch(&staging).and_then(|()| match staging.join(".git").is_dir() {
        true => free(),
        false => Err("it ended with no repository there".into()),
    });
    let made = made.and_then(|()| std::fs::rename(&staging, &dest).map_err(|e| e.to_string()));
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    made.map(|()| dest)
}

fn fetch(remote: &Remote, to: &Path) -> Result<(), String> {
    let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let gh = quiet(Command::new("gh").args(["auth", "status"])).is_ok_and(|s| s.success());
    let mut command = Command::new(if gh { "gh" } else { "git" });
    match gh {
        true => command.args(["repo", "clone", &remote.slug()]).arg(to).args(["--", "--no-recurse-submodules"]),
        false => command
            .args(["clone", "--no-recurse-submodules"])
            .arg(format!("https://github.com/{}", remote.slug()))
            .arg(to),
    };
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    command
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.hooksPath")
        .env("GIT_CONFIG_VALUE_0", "/dev/null");
    let child = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn();
    let child = child.map_err(|e| format!("{}: {e}", if gh { "gh" } else { "git" }))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(child.wait_with_output()));
    // Too long: this process ends, and git with its folder gone.
    let out = rx.recv_timeout(TIMEOUT).map_err(|_| "it took longer than 30 minutes")?.map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    if !gh && said.contains("could not read Username") {
        return Err("no such public repository; for a private one, sign gh in there (gh auth login)".into());
    }
    Err(Failure::Said(said).explain(remote, ""))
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
}
