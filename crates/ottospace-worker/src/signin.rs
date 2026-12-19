//! A job's runner signed in (`plan.md` §2, "Logins"). Its config folder is always the worker's,
//! so the user's settings, hooks, skills and MCP servers never load. First the worker's own sign-in
//! (`ottospace-worker login`, in `runners/<program>`); else the user's: their stored access token
//! alone, copied at each start into `runners/<program>-user/<file>`, which the CLI reads itself.
//! Never in the job's environment (a tool's process would inherit it), never the refresh token.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ottospace_core::runner::{RunnerId, SignIn};

use crate::home::{self, Home};

/// A token this close to its end is not handed to a job: it would end mid-turn.
const MARGIN_MS: u64 = 10 * 60_000;

/// The config folder a job of `r` runs with, signed in, and the variable naming it.
pub(crate) fn config(home: &Home, r: RunnerId, now: u64) -> Result<(&'static str, PathBuf), String> {
    let c = r.spec().confined.ok_or("not a runner the worker can confine")?;
    let program = r.spec().terminal.program;
    let own = dir(home, program)?;
    if signed_in(r, c.config_env, &own) {
        return Ok((c.config_env, own));
    }
    let s = c.sign_in;
    let token = stored(&s, c.config_env).and_then(|json| token(&json, &s, now)).ok_or(
        "no Claude sign-in here: run `claude` on this machine (its sign-in lasts 8 h), or `ottospace-worker login claude`",
    )?;
    let user = dir(home, &format!("{program}-user"))?;
    home::write_json(&user.join(s.file), &token)?;
    Ok((c.config_env, user))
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

/// Whether `<program> auth status`, its config folder `dir`, says `loggedIn`.
fn signed_in(r: RunnerId, var: &str, dir: &Path) -> bool {
    let out = Command::new(r.spec().terminal.program)
        .args(["auth", "status", "--json"])
        .env(var, dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else { return false };
    let status: Option<serde_json::Value> = serde_json::from_slice(&out.stdout).ok();
    out.status.success() && status.and_then(|v| v.get("loggedIn")?.as_bool()) == Some(true)
}

/// The store's JSON. A test run reads only `OTTOSPACE_SIGN_IN` (a made-up store), never the user's.
fn stored(s: &SignIn, config_env: &str) -> Option<Vec<u8>> {
    if Home::test_run() {
        return std::fs::read(std::env::var_os("OTTOSPACE_SIGN_IN")?).ok();
    }
    user_store(s, config_env)
}

/// As the CLI reads it, through `/usr/bin/security`, which the item's access list trusts: no
/// Keychain prompt. The secret goes to this pipe only.
#[cfg(target_os = "macos")]
fn user_store(s: &SignIn, _: &str) -> Option<Vec<u8>> {
    let user = std::env::var("USER").ok()?;
    let out = Command::new("/usr/bin/security")
        .args(["find-generic-password", "-s", s.keychain_service, "-a", &user, "-w"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// `<file>` in the user's config folder: the one they name (`config_env`), else `~\<config_dir>`.
#[cfg(windows)]
fn user_store(s: &SignIn, config_env: &str) -> Option<Vec<u8>> {
    let named = std::env::var_os(config_env).map(PathBuf::from);
    let dir = named.or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(s.config_dir)))?;
    std::fs::read(dir.join(s.file)).ok()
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
