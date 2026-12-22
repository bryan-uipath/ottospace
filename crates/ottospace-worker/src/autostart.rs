//! Start at login (`plan.md` §2): per user, no admin. macOS: a LaunchAgent that runs
//! `ottospace-worker run` at the user's login, in their session. Windows: a value under
//! `HKCU\…\Run` that runs `ottospace-worker-window --start-worker`, which starts `run` with no
//! console window. Linux: a systemd user unit, enabled, that runs `ottospace-worker run` (at boot
//! too, where the user lingers: `loginctl enable-linger`). The choice is kept in `<home>/start-at-login` (`on`, `off`; none: not chosen
//! yet, the window offers it checked).

#[cfg(unix)]
use std::path::PathBuf;

#[cfg(target_os = "linux")]
use ottospace_core::runner::RunnerId;

use crate::home::{self, Home};

#[cfg(target_os = "macos")]
const LABEL: &str = "com.ottospace.worker";
#[cfg(target_os = "linux")]
const UNIT: &str = "ottospace-worker.service";

/// `start-at-login [on|off]`: sets it (printing its entry), or prints `on`, `off` or `unset`.
pub(crate) fn command(home: &Home, choice: Option<&str>) -> Result<(), String> {
    match choice {
        None => {
            let choice = std::fs::read_to_string(home.path("start-at-login")).unwrap_or_default();
            println!("{}", if matches!(choice.trim(), "on" | "off") { choice.trim() } else { "unset" });
            Ok(())
        }
        Some(on @ ("on" | "off")) => {
            println!("{}", set(home, on == "on")?);
            home::write_private(&home.path("start-at-login"), on.as_bytes()).map_err(|e| e.to_string())
        }
        Some(other) => Err(format!("start-at-login {other}: on or off")),
    }
}

/// The LaunchAgent written or removed; its path.
#[cfg(target_os = "macos")]
fn set(home: &Home, on: bool) -> Result<String, String> {
    let entry = agent(home)?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        home::write_private(&entry, plist(home, &exe).as_bytes()).map_err(|e| format!("{}: {e}", entry.display()))?;
    } else if let Err(e) = std::fs::remove_file(&entry)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("{}: {e}", entry.display()));
    }
    Ok(entry.display().to_string())
}

/// The unit written and enabled (its link in `default.target.wants`, as `systemctl enable` makes),
/// or both removed; the unit's path. It starts at the next login; now: `systemctl --user
/// daemon-reload`, then `start ottospace-worker`.
#[cfg(target_os = "linux")]
fn set(home: &Home, on: bool) -> Result<String, String> {
    let dir = units(home)?;
    let (entry, wants) = (dir.join(UNIT), dir.join("default.target.wants"));
    let link = wants.join(UNIT);
    let said = |path: &std::path::Path, e: std::io::Error| format!("{}: {e}", path.display());
    for old in [&link, &entry] {
        match std::fs::remove_file(old) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(old, e)),
            _ => {}
        }
    }
    if on {
        std::fs::create_dir_all(&wants).map_err(|e| said(&wants, e))?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        home::write_private(
            &entry,
            unit(&exe.to_string_lossy(), kept(|k| std::env::var(k).ok()).into_iter()).as_bytes(),
        )
        .map_err(|e| said(&entry, e))?;
        std::os::unix::fs::symlink(PathBuf::from("..").join(UNIT), &link).map_err(|e| said(&link, e))?;
    }
    Ok(entry.display().to_string())
}

/// The variables the unit keeps: `PATH`, and the folders named for the worker and for each runner
/// (its sign-in is there, and no job may be given it), absolute: a unit starts elsewhere.
#[cfg(target_os = "linux")]
fn kept(var: impl Fn(&str) -> Option<String>) -> Vec<(&'static str, String)> {
    let runners = RunnerId::ALL.iter().filter_map(|r| Some(r.spec().confined?.config_env));
    let folders = std::iter::once("OTTOSPACE_HOME").chain(runners).filter_map(|k| {
        let folder = std::path::absolute(var(k).filter(|v| !v.is_empty())?).ok()?;
        Some((k, folder.to_str()?.to_string()))
    });
    folders.chain(var("PATH").map(|v| ("PATH", v))).collect()
}

/// The user's own units; a test run's in its home, never the user's.
#[cfg(target_os = "linux")]
fn units(home: &Home) -> Result<PathBuf, String> {
    if Home::test_run() {
        return Ok(home.path("systemd"));
    }
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME").or_else(|| Some(set("HOME")?.join(".config"))).ok_or("no HOME")?;
    Ok(config.join("systemd/user"))
}

/// Runs `<exe> run`, the variables it was set from kept (a user manager's `PATH` lacks where runners
/// install). Started again after a crash, not after an exit of its own (2: no key, say). A job
/// killed for memory does not take the worker with it.
#[cfg(target_os = "linux")]
fn unit<'a>(exe: &str, vars: impl Iterator<Item = (&'a str, String)>) -> String {
    let env: String = vars.map(|(k, v)| format!("Environment={}\n", unit_word(&format!("{k}={v}")))).collect();
    format!(
        "[Unit]\nDescription=ottospace remote worker\n\n[Service]\nExecStart={} run\n{env}Restart=on-failure\n\
         RestartSec=5\nRestartPreventExitStatus=2\nOOMPolicy=continue\n\n[Install]\nWantedBy=default.target\n",
        unit_word(exe)
    )
}

/// `s` as one quoted word of a unit file: `%` is a specifier's, `\` and `"` the quoting's.
#[cfg(target_os = "linux")]
fn unit_word(s: &str) -> String {
    let s = s.replace('\\', r"\\").replace('"', "\\\"").replace('%', "%%").replace('\n', r"\n");
    format!("\"{s}\"")
}

/// The Run value set or deleted; where. A test run's is a file in its home (`Run`), never the
/// user's registry.
#[cfg(windows)]
fn set(home: &Home, on: bool) -> Result<String, String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};

    use crate::win::wide;
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "ottospace-worker";
    // The window beside this binary: no console of its own.
    let window = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("ottospace-worker-window.exe");
    // The home it was set from, as `OTTOSPACE_HOME` named it: the Run value has no environment.
    let home_arg = match std::env::var_os("OTTOSPACE_HOME") {
        Some(h) => format!(" --home {}", quoted(&std::path::absolute(&h).map_err(|e| e.to_string())?)),
        None => String::new(),
    };
    let line = format!("\"{}\" --start-worker{home_arg}", window.display());
    if Home::test_run() {
        let file = home.path("Run");
        let done = if on { home::write_private(&file, line.as_bytes()) } else { std::fs::remove_file(&file) };
        return match done {
            Err(e) if on || e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", file.display())),
            _ => Ok(file.display().to_string()),
        };
    }
    // Never a value that starts nothing at the next login.
    if on && !window.is_file() {
        return Err(format!("{}: not found; start at login needs it beside the worker", window.display()));
    }
    let (key, value) = (wide(RUN), wide(NAME));
    let err = if on {
        let data = wide(&line);
        let len = u32::try_from(data.len() * 2).map_err(|e| e.to_string())?;
        // SAFETY: NUL-terminated strings; `data` and its length in bytes, its NUL included.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr().cast(), len) }
    } else {
        // SAFETY: NUL-terminated strings. `ERROR_FILE_NOT_FOUND` (2): already off.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) } {
            2 => 0,
            err => err,
        }
    };
    if err != 0 {
        return Err(format!(r"HKCU\{RUN}\{NAME}: {}", std::io::Error::from_raw_os_error(err as i32)));
    }
    Ok(format!(r"HKCU\{RUN}\{NAME}"))
}

/// `~/Library/LaunchAgents/<LABEL>.plist`; a test run's in its home, never the user's.
#[cfg(target_os = "macos")]
fn agent(home: &Home) -> Result<PathBuf, String> {
    let dir = if Home::test_run() {
        home.path("LaunchAgents")
    } else {
        PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?).join("Library/LaunchAgents")
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir.join(format!("{LABEL}.plist")))
}

/// Runs `<exe> run` at load, its output to `worker.log`; the home and `PATH` it was set from kept
/// (launchd's own `PATH` lacks where runners install, so none would be found).
#[cfg(target_os = "macos")]
fn plist(home: &Home, exe: &std::path::Path) -> String {
    let x = |p: &std::path::Path| escape(&p.to_string_lossy());
    let vars: String = ["OTTOSPACE_HOME", "PATH"]
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| format!("<key>{k}</key><string>{}</string>", x(v.as_ref()))))
        .collect();
    let env = format!("<key>EnvironmentVariables</key><dict>{vars}</dict>");
    let log = x(&home.path("worker.log"));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{}</string><string>run</string></array>
<key>RunAtLoad</key><true/>
<key>StandardOutPath</key><string>{log}</string>
<key>StandardErrorPath</key><string>{log}</string>
{env}
</dict></plist>
"#,
        x(exe)
    )
}

#[cfg(target_os = "macos")]
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_agent_runs_the_worker_and_escapes_its_path() {
        let home = Home::at(PathBuf::from("/h/worker"));
        let p = plist(&home, std::path::Path::new("/Apps/a&b <x>/ottospace-worker"));
        assert!(p.contains("<string>/Apps/a&amp;b &lt;x&gt;/ottospace-worker</string><string>run</string>"), "{p}");
        assert!(p.contains("<key>RunAtLoad</key><true/>"));
        assert!(p.contains("<string>/h/worker/worker.log</string>"));
        let path = escape(&std::env::var("PATH").unwrap());
        assert!(p.contains(&format!("<key>PATH</key><string>{path}</string>")), "runners found as here: {p}");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod unit_tests {
    use super::*;

    #[test]
    fn the_unit_runs_the_worker_and_escapes_its_words() {
        let u = unit(r#"/opt/a b/50%/"w""#, [("PATH", r"/x\y:/bin".to_string())].into_iter());
        assert!(u.contains("\nExecStart=\"/opt/a b/50%%/\\\"w\\\"\" run\n"), "{u}");
        assert!(u.contains("\nEnvironment=\"PATH=/x\\\\y:/bin\"\n"), "{u}");
        assert_eq!(unit_word("a\nExecStart=x"), r#""a\nExecStart=x""#, "one line, whatever it holds");
    }

    #[test]
    fn the_unit_keeps_the_folders_named_here_absolute() {
        let here = std::env::current_dir().unwrap().join("mine").to_str().unwrap().to_string();
        let kept = kept(|k| match k {
            "OTTOSPACE_HOME" | "CLAUDE_CONFIG_DIR" => Some("mine".into()),
            "PATH" => Some("/bin".into()),
            _ => None,
        });
        assert_eq!(kept, [("OTTOSPACE_HOME", here.clone()), ("CLAUDE_CONFIG_DIR", here), ("PATH", "/bin".into())]);
    }
}

/// `path` as one argument of a command line: quoted, a trailing `\` doubled so it does not escape
/// the closing quote (`"D:\ow\\"` is `D:\ow\`). Absolute: login starts in another folder.
#[cfg(windows)]
fn quoted(path: &std::path::Path) -> String {
    let text = path.display().to_string();
    let tail = if text.ends_with('\\') { "\\" } else { "" };
    format!("\"{text}{tail}\"")
}

#[cfg(all(test, windows))]
mod quoted_tests {
    #[test]
    fn a_trailing_backslash_does_not_escape_the_quote() {
        assert_eq!(super::quoted(std::path::Path::new(r"D:\ow\")), r#""D:\ow\\""#);
        assert_eq!(super::quoted(std::path::Path::new(r"C:\Worker Data")), r#""C:\Worker Data""#);
    }
}
