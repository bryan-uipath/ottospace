//! A job's runner signed in (`plan.md` §2, "Logins"). Its config folder is always the worker's,
//! so the user's settings, hooks, skills and MCP servers never load. First the worker's own sign-in
//! (`ottospace-worker login`, in `runners/<program>`); else the user's: their stored access token
//! alone, copied at each start into `runners/<program>-user/<file>`, which the CLI reads itself.
//! Never in the job's environment (a tool's process would inherit it), never the refresh token.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ottospace_core::runner::{RunnerId, SignIn};

use crate::home::{self, Home};

/// A token this close to its end is not handed to a job: it would end mid-turn.
const MARGIN_MS: u64 = 10 * 60_000;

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
    let user = dir(home, &format!("{program}-user"))?;
    let theirs = session.is_some_and(|id| holds(&user, id) && !holds(&own, id));
    if !theirs && signed_in(r, c.config_env, &own) {
        return Ok((c.config_env, own));
    }
    let s = c.sign_in;
    let token = stored(&s).and_then(|json| token(&json, &s, now)).ok_or(
        "no Claude sign-in here: run `claude` on this machine (its sign-in lasts 8 h), or `ottospace-worker login claude`",
    )?;
    home::write_json(&user.join(s.file), &token)?;
    Ok((c.config_env, user))
}

/// Removes every variable that carries a sign-in from `command` (`SignIn::env`).
pub(crate) fn scrub(command: &mut Command, r: RunnerId) {
    for var in r.spec().confined.map_or(&[][..], |c| c.sign_in.env) {
        command.env_remove(var);
    }
}

/// `<home>/runners/<name>`, made 0700.
pub(crate) fn dir(home: &Home, name: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = home.path(&format!("runners/{name}"));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// Whether the config folder `dir` holds session `id` (`projects/<folder>/<id>.jsonl`).
fn holds(dir: &Path, id: &str) -> bool {
    let Ok(folders) = std::fs::read_dir(dir.join("projects")) else { return false };
    folders.flatten().any(|f| f.path().join(format!("{id}.jsonl")).is_file())
}

/// Whether `<program> auth status`, its config folder `dir`, says `loggedIn`.
fn signed_in(r: RunnerId, var: &str, dir: &Path) -> bool {
    let mut command = Command::new(r.spec().terminal.program);
    command.args(["auth", "status", "--json"]).env(var, dir).current_dir(dir);
    scrub(&mut command, r);
    let Some((ok, out)) = output_within(command) else { return false };
    let status: Option<serde_json::Value> = serde_json::from_slice(&out).ok();
    ok && status.and_then(|v| v.get("loggedIn")?.as_bool()) == Some(true)
}

/// Its exit and output, if it ends within `PROBE`; else killed. Output past a pipe's buffer
/// (64 kB) would stall it: these are a few kB.
fn output_within(mut command: Command) -> Option<(bool, Vec<u8>)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let deadline = Instant::now() + PROBE;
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
    let mut out = Vec::new();
    child.stdout.take()?.read_to_end(&mut out).ok()?;
    Some((status.success(), out))
}

/// The store's JSON. A test run reads only `OTTOSPACE_SIGN_IN` (a made-up store), never the user's.
fn stored(s: &SignIn) -> Option<Vec<u8>> {
    if Home::test_run() {
        return std::fs::read(std::env::var_os("OTTOSPACE_SIGN_IN")?).ok();
    }
    // As the CLI reads it, through `/usr/bin/security`, which the item's access list trusts: no
    // Keychain prompt. The secret goes to this pipe only.
    let user = std::env::var("USER").ok()?;
    let mut command = Command::new("/usr/bin/security");
    command.args(["find-generic-password", "-s", s.keychain_service, "-a", &user, "-w"]);
    let (ok, out) = output_within(command)?;
    ok.then_some(out)
}

/// What the worker's config folder is given from the store: `{<key>: {accessToken, expiresAt,
/// scopes, subscriptionType}}`, if it outlives `now` by `MARGIN_MS`. No refresh token.
fn token(json: &[u8], s: &SignIn, now: u64) -> Option<serde_json::Value> {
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

    fn claude() -> SignIn {
        RunnerId::Claude.spec().confined.unwrap().sign_in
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
