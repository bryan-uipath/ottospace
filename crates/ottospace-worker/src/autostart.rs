//! Start at login (`plan.md` §2): per user, no admin. macOS: a LaunchAgent that runs
//! `ottospace-worker run` at the user's login, in their session. The choice is kept in
//! `<home>/start-at-login` (`on`, `off`; none: not chosen yet, the window offers it checked).

use std::path::PathBuf;

use crate::home::{self, Home};

const LABEL: &str = "com.ottospace.worker";

/// `start-at-login [on|off]`: sets it, or prints `on`, `off` or `unset`.
pub(crate) fn command(home: &Home, set: Option<&str>) -> Result<(), String> {
    match set {
        None => {
            let choice = std::fs::read_to_string(home.path("start-at-login")).unwrap_or_default();
            println!("{}", if matches!(choice.trim(), "on" | "off") { choice.trim() } else { "unset" });
            Ok(())
        }
        Some(on @ ("on" | "off")) => {
            let entry = agent(home)?;
            if on == "on" {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                home::write_private(&entry, plist(home, &exe).as_bytes())
                    .map_err(|e| format!("{}: {e}", entry.display()))?;
            } else if let Err(e) = std::fs::remove_file(&entry)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("{}: {e}", entry.display()));
            }
            home::write_private(&home.path("start-at-login"), on.as_bytes()).map_err(|e| e.to_string())
        }
        Some(other) => Err(format!("start-at-login {other}: on or off")),
    }
}

/// `~/Library/LaunchAgents/<LABEL>.plist`; a test run's in its home, never the user's.
fn agent(home: &Home) -> Result<PathBuf, String> {
    let dir = if Home::test_run() {
        home.path("LaunchAgents")
    } else {
        PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?).join("Library/LaunchAgents")
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir.join(format!("{LABEL}.plist")))
}

/// Runs `<exe> run` at load, its output to `worker.log`; the home it was set from kept.
fn plist(home: &Home, exe: &std::path::Path) -> String {
    let x = |p: &std::path::Path| escape(&p.to_string_lossy());
    let env = std::env::var_os("OTTOSPACE_HOME").map_or(String::new(), |h| {
        format!(
            "<key>EnvironmentVariables</key><dict><key>OTTOSPACE_HOME</key><string>{}</string></dict>",
            x(std::path::Path::new(&h))
        )
    });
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

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_runs_the_worker_and_escapes_its_path() {
        let home = Home::at(PathBuf::from("/h/worker"));
        let p = plist(&home, std::path::Path::new("/Apps/a&b <x>/ottospace-worker"));
        assert!(p.contains("<string>/Apps/a&amp;b &lt;x&gt;/ottospace-worker</string><string>run</string>"), "{p}");
        assert!(p.contains("<key>RunAtLoad</key><true/>"));
        assert!(p.contains("<string>/h/worker/worker.log</string>"));
    }
}
