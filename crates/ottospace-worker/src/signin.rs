//! A job's runner signed in (`plan.md` §2, "Logins"). Its config folder is always the worker's,
//! so the user's settings, hooks, skills and MCP servers never load. First the worker's own sign-in
//! (`ottospace-worker login`, in `runners/<program>`); else the user's: their stored access token
//! alone, copied at each start into `runners/<program>-user/<file>`, which the CLI reads itself.
//! Never in the job's environment (a tool's process would inherit it), never the refresh token.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ottospace_core::runner::{Confined, Lent, RunnerId, SignIn};

use crate::home::{self, Home};

/// A token this close to its end is not handed to a job: it would end mid-turn.
const MARGIN_MS: u64 = 10 * 60_000;

/// What Codex keeps in its config folder and a resume or another job running needs, besides its databases and locks.
const KEPT: [&str; 6] = ["sessions", "thread-writer-locks", "installation_id", "models_cache.json", "tmp", ".tmp"];

/// Settings, rules, skills and instructions out of a runner's config folder before each job: one with full
/// access could have left some there for the next.
fn shed(dir: &Path, sign_in: &str) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == sign_in || KEPT.contains(&&*name) || name.contains(".sqlite") || name.ends_with(".lock") {
            continue;
        }
        let gone = match entry.file_type()?.is_dir() {
            true => std::fs::remove_dir_all(entry.path()),
            false => std::fs::remove_file(entry.path()),
        };
        // Another job starting may have taken it first.
        gone.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
    }
    Ok(())
}

/// How long `auth status` or the Keychain may take: the worker's loop waits on them.
const PROBE: Duration = Duration::from_secs(10);

/// The config folder a job of `r` runs with, signed in, and the variable naming it. A resumed job
/// (`session`) keeps the folder that holds its session.
pub(crate) fn config(
    home: &Home,
    r: RunnerId,
    now: u64,
    session: Option<&str>,
) -> Result<(&'static str, PathBuf), String> {
    let c = r.spec().confined.ok_or("not a runner the worker can confine")?;
    let program = r.spec().terminal.program;
    let own = dir(home, program)?;
    let Some(lent) = c.sign_in.lent else {
        shed(&own, c.sign_in.file).map_err(|e| format!("{}: {e}", own.display()))?;
        let no = format!(
            "no {} sign-in here: Sign in to {0}…, on its row in Machines, or `ottospace-worker login {program}` on this machine",
            r.spec().display
        );
        return if signed_in(r, c.config_env, &own) { Ok((c.config_env, own)) } else { Err(no) };
    };
    let user = dir(home, &format!("{program}-user"))?;
    let ours = session.is_some_and(|id| holds(&own, id));
    let theirs = session.is_some_and(|id| holds(&user, id)) && !ours;
    if !theirs && signed_in(r, c.config_env, &own) {
        return Ok((c.config_env, own));
    }
    // Its session is in the worker's folder: the user's folder would not find it.
    if ours {
        return Err(format!("the worker's own sign-in has lapsed: `ottospace-worker login {program}`"));
    }
    let s = c.sign_in;
    let token = users(&s, &lent, c.config_env, now).ok_or(
        "no Claude sign-in here: run `claude` on this machine (its sign-in lasts 8 h), or `ottospace-worker login claude`",
    )?;
    home::write_json(&user.join(s.file), &token)?;
    Ok((c.config_env, user))
}

/// Whether a new job of `r` would find a sign-in, as `config` looks; nothing is written, as a job may be
/// starting.
pub(crate) fn ready(home: &Home, r: RunnerId, now: u64) -> Result<bool, String> {
    let c = r.spec().confined.ok_or("not a runner the worker can confine")?;
    let own = dir(home, r.spec().terminal.program)?;
    let lent = || c.sign_in.lent.is_some_and(|lent| users(&c.sign_in, &lent, c.config_env, now).is_some());
    Ok(signed_in(r, c.config_env, &own) || lent())
}

/// The user's own sign-in, as a job is given it.
fn users(s: &SignIn, lent: &Lent, config_env: &str, now: u64) -> Option<serde_json::Value> {
    stored(s, lent, config_env).and_then(|json| token(&json, lent, now))
}

/// Removes every variable that carries a sign-in, any runner's, from `command` (`SignIn::env`).
pub(crate) fn scrub(command: &mut Command) {
    for var in RunnerId::ALL.iter().filter_map(|r| r.spec().confined).flat_map(|c| c.sign_in.env) {
        command.env_remove(var);
    }
}

/// `<home>/runners/<name>`, made 0700 (Windows: under the home's protected DACL).
pub(crate) fn dir(home: &Home, name: &str) -> Result<PathBuf, String> {
    let dir = home.path("runners").join(name);
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Whether the config folder `dir` holds session `id` (`projects/<folder>/<id>.jsonl`).
fn holds(dir: &Path, id: &str) -> bool {
    let Ok(folders) = std::fs::read_dir(dir.join("projects")) else { return false };
    folders.flatten().any(|f| f.path().join(format!("{id}.jsonl")).is_file())
}

/// Whether the CLI says it is signed in, its config folder `dir`: by its exit, and Claude's `loggedIn`.
fn signed_in(r: RunnerId, var: &str, dir: &Path) -> bool {
    let mut command = Command::new(r.spec().terminal.program);
    let args = r.spec().confined.map_or(&[][..], |c| c.sign_in.status);
    command.args(args).env(var, dir).current_dir(dir);
    scrub(&mut command);
    let Some((ok, out)) = output_within(command) else { return false };
    if r == RunnerId::Codex {
        return ok;
    }
    let status: Option<serde_json::Value> = serde_json::from_slice(&out).ok();
    ok && status.and_then(|v| v.get("loggedIn")?.as_bool()) == Some(true)
}

/// Its exit and output, if both come within `PROBE`; else killed. Read on a thread: a process it
/// left holding the pipe never blocks the worker past the deadline.
pub(crate) fn output_within(mut command: Command) -> Option<(bool, Vec<u8>)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let deadline = Instant::now() + PROBE;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out).map(|_| tx.send(out));
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
    Some((status.success(), out))
}

/// The store's JSON. A test run reads only `OTTOSPACE_SIGN_IN` (a made-up store), never the user's.
fn stored(s: &SignIn, lent: &Lent, config_env: &str) -> Option<Vec<u8>> {
    if Home::test_run() {
        return std::fs::read(std::env::var_os("OTTOSPACE_SIGN_IN")?).ok();
    }
    user_store(s, lent, config_env)
}

/// As the CLI reads it, through `/usr/bin/security`, which the item's access list trusts: no
/// Keychain prompt. The secret goes to this pipe only.
#[cfg(target_os = "macos")]
fn user_store(_: &SignIn, lent: &Lent, _: &str) -> Option<Vec<u8>> {
    let user = std::env::var("USER").ok()?;
    let mut command = Command::new("/usr/bin/security");
    command.args(["find-generic-password", "-s", lent.keychain_service, "-a", &user, "-w"]);
    let (ok, out) = output_within(command)?;
    ok.then_some(out)
}

/// `<file>` in the user's config folder (Windows, Linux).
#[cfg(not(target_os = "macos"))]
fn user_store(s: &SignIn, _: &Lent, config_env: &str) -> Option<Vec<u8>> {
    std::fs::read(user_dir(s, config_env)?.join(s.file)).ok()
}

/// The user's config folders: the one they name (`config_env`, not empty), and `~/<config_dir>`,
/// as `ottospace_sessions::config_dirs` reads them. The first is the runner's.
fn user_dir_list(s: &SignIn, config_env: &str) -> Vec<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let default = set(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|home| home.join(s.config_dir));
    set(config_env).into_iter().chain(default).collect()
}

#[cfg(not(target_os = "macos"))]
fn user_dir(s: &SignIn, config_env: &str) -> Option<PathBuf> {
    user_dir_list(s, config_env).into_iter().next()
}

/// Every confined runner's config folder of the user's, the default too (it may still hold a
/// sign-in), and the sign-in's file, which may be a link elsewhere: no job's folder holds one or is
/// in one.
pub(crate) fn user_dirs() -> Vec<PathBuf> {
    // On a Mac a lent sign-in is in the keychain, no file.
    let filed = |c: &Confined| !cfg!(target_os = "macos") || c.sign_in.lent.is_none();
    let dirs = RunnerId::ALL.iter().filter_map(|r| r.spec().confined).filter(filed);
    dirs.flat_map(|c| {
        let dirs = user_dir_list(&c.sign_in, c.config_env);
        dirs.into_iter().flat_map(move |d| [d.join(c.sign_in.file), d])
    })
    .collect()
}

/// What the worker's config folder is given from the store: `{<key>: {accessToken, expiresAt,
/// scopes, subscriptionType}}`, if it outlives `now` by `MARGIN_MS`. No refresh token.
fn token(json: &[u8], s: &Lent, now: u64) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let entry = v.get(s.key)?;
    let token = entry.get("accessToken")?.as_str()?;
    let expires = entry.get("expiresAt")?.as_u64()?;
    let plain = !token.is_empty() && !token.chars().any(char::is_control);
    (plain && expires > now.saturating_add(MARGIN_MS)).then(|| {
        let mut kept = serde_json::json!({ "accessToken": token, "refreshToken": null, "expiresAt": expires });
        for k in ["scopes", "subscriptionType"] {
            if let Some(x) = entry.get(k) {
                kept[k] = x.clone();
            }
        }
        serde_json::json!({ s.key: kept })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codex's sign-in is a file on every system: no job is given its folder, nor one that holds it.
    #[test]
    fn codexs_config_folder_is_kept_from_jobs() {
        assert!(user_dirs().iter().any(|dir| dir.ends_with(".codex")));
        assert!(user_dirs().iter().any(|dir| dir.ends_with(".codex/auth.json")));
    }

    /// The sign-in's file may be a link into a folder that would be granted.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_sign_ins_file_is_kept_from_jobs_too() {
        assert!(user_dirs().iter().any(|d| d.ends_with(".claude/.credentials.json")));
    }

    /// `sh` for a child that outlives it: unix only.
    #[cfg(unix)]
    #[test]
    fn a_probe_ends_at_its_deadline_though_a_child_holds_its_output() {
        let mut command = Command::new("/bin/sh");
        // The shell exits; its background child keeps stdout open past the deadline.
        command.args(["-c", "echo hi; sleep 30 &"]);
        let started = Instant::now();
        assert_eq!(output_within(command), None);
        assert!(started.elapsed() < PROBE + Duration::from_secs(2), "{:?}", started.elapsed());
        let mut quick = Command::new("/bin/sh");
        quick.args(["-c", "echo hi"]);
        assert_eq!(output_within(quick), Some((true, b"hi\n".to_vec())));
    }

    fn claude() -> Lent {
        RunnerId::Claude.spec().confined.unwrap().sign_in.lent.unwrap()
    }

    #[test]
    fn only_a_fresh_access_token_is_taken() {
        let store = |expires: u64| {
            format!(
                r#"{{"claudeAiOauth":{{"accessToken":"at","refreshToken":"rt","expiresAt":{expires},"scopes":["user:inference"]}},"mcpOAuth":{{"x":{{"accessToken":"mcp"}}}}}}"#
            )
        };
        let now = 1_000_000_000;
        let kept = token(store(now + 3_600_000).as_bytes(), &claude(), now).unwrap();
        let want = format!(
            r#"{{"claudeAiOauth":{{"accessToken":"at","expiresAt":{},"refreshToken":null,"scopes":["user:inference"]}}}}"#,
            now + 3_600_000
        );
        let want: serde_json::Value = serde_json::from_str(&want).unwrap();
        assert_eq!(kept, want, "no refresh token, no MCP tokens");
        assert_eq!(token(store(now + 60_000).as_bytes(), &claude(), now), None, "ends within the margin");
        assert_eq!(token(store(now - 1).as_bytes(), &claude(), now), None, "expired");
        for bad in [r#"{"mcpOAuth":{}}"#, r#"{"claudeAiOauth":{"accessToken":"at"}}"#, "not json", ""] {
            assert_eq!(token(bad.as_bytes(), &claude(), now), None, "{bad}");
        }
        let forged = format!(r#"{{"claudeAiOauth":{{"accessToken":"a\nb","expiresAt":{}}}}}"#, now + 3_600_000);
        assert_eq!(token(forged.as_bytes(), &claude(), now), None, "a control character");
    }
}
