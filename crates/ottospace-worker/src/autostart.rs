//! Start at login (`plan.md` §2): per user, no admin. macOS: a LaunchAgent that runs
//! `ottospace-worker run` at the user's login, in their session. Windows: a value under
//! `HKCU\…\Run` that runs `ottospace-worker-window --start-worker`, which starts `run` with no
//! console window. The choice is kept in `<home>/start-at-login` (`on`, `off`; none: not chosen
//! yet, the window offers it checked).

#[cfg(target_os = "macos")]
use std::path::PathBuf;

use crate::home::{self, Home};

#[cfg(target_os = "macos")]
const LABEL: &str = "com.ottospace.worker";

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
