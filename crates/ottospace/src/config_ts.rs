//! The user's `config.ts` (`config_ts`), read and run: `<home>/config.ts`, and the text of it they turned on, kept in
//! `<home>/config-on/config.ts`. What runs is that text, never the file as it is now. It runs in bun, once, in a
//! folder of its own that goes after; `ottospace config check` runs the file itself, asked by hand.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::config_ts::{Step, counted};
use ottospace_core::{Action, Effect, Origin};
use ottospace_routines::hash;
use serde::Deserialize;

use crate::config::Stamp;
use crate::{Workspace, child, config};

const FILE: &str = "config.ts";
const HOST: &str = include_str!("../assets/config-ts/host.ts");
const TALOPLEX: &str = include_str!("../assets/config-ts/taloplex.ts");
/// The most read of what a run says.
const MAX_SAID: u64 = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(5);
const NO_BUN: &str = "bun is not installed (https://bun.sh)";

type Stamps = (Option<Stamp>, Option<Stamp>);

pub(crate) struct ConfigTs {
    /// The file and the text turned on at the last look, and as last read into the core.
    looked: Stamps,
    pub(crate) read: Option<Stamps>,
    ran: (Sender<Step>, Receiver<Step>),
    /// The last run, to end with ottospace.
    run: Option<JoinHandle<()>>,
    quits: Arc<AtomicBool>,
}

impl Default for ConfigTs {
    fn default() -> Self {
        Self { looked: Default::default(), read: None, ran: channel(), run: None, quits: Default::default() }
    }
}

impl ConfigTs {
    /// Ends a run with all it started, and its folder.
    pub(crate) fn quit(&mut self) {
        self.quits.store(true, Relaxed);
        let _ = self.run.take().map(JoinHandle::join);
    }
}

/// The folder of the text turned on.
fn on_dir(home: &Path) -> PathBuf {
    home.join("config-on")
}

/// The text of `config.ts` in `dir`, if it is a small plain file.
fn text(dir: &Path) -> Option<String> {
    config::stamp(&dir.join(FILE))?;
    std::fs::read_to_string(dir.join(FILE)).ok()
}

/// Keeps the file's text as the one turned on, if it still is that of `asked`.
fn turn_on(home: &Path, asked: &str) -> Result<(), String> {
    let text = text(home).filter(|text| hash(text) == asked).ok_or("config.ts changed meanwhile: turn it on again")?;
    config::write_private(&on_dir(home), FILE, text.as_bytes()).map_err(|err| format!("config.ts is not on: {err}"))
}

fn turn_off(home: &Path) -> Result<(), String> {
    config::removed(std::fs::remove_file(on_dir(home).join(FILE)))
        .map_err(|err| format!("config.ts could not be turned off: {err}"))
}

/// bun; a test run uses only `OTTOSPACE_BUN`, never the user's.
fn bun() -> Result<PathBuf, String> {
    let found = match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => {
            std::env::var_os("OTTOSPACE_BUN").map(PathBuf::from).filter(|bun| bun.is_absolute() && bun.is_file())
        }
        None => child::installed("bun", &[Path::new(&config::user_home()).join(".bun/bin")]),
    };
    found.ok_or_else(|| NO_BUN.into())
}

/// A folder of one run's, gone on drop.
struct RunDir(PathBuf);

impl RunDir {
    fn new(text: &str) -> std::io::Result<Self> {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let name = format!("ottospace-config-{}-{}", std::process::id(), RUNS.fetch_add(1, Relaxed));
        // Its real path, as bun's errors say it.
        let dir = Self(std::env::temp_dir().canonicalize()?.join(name));
        config::write_private(&dir.0, FILE, text.as_bytes())?;
        config::write_private(&dir.0, "host.ts", HOST.as_bytes())?;
        config::write_private(&dir.0.join("node_modules/taloplex"), "index.ts", TALOPLEX.as_bytes())?;
        Ok(dir)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What `host.ts` says last.
#[derive(Deserialize)]
#[serde(untagged)]
enum Said {
    Commands { commands: Vec<String> },
    Error { error: String, line: Option<u32> },
}

/// Runs `text` for the titles it registers. `Err`: why not, e.g. "line 3: x is not defined". `quits`: the app's,
/// which ends it with all it started; none by hand, where ⌃C must reach it.
fn run(bun: &Path, text: &str, quits: Option<&AtomicBool>) -> Result<Vec<String>, String> {
    let dir = RunDir::new(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    let mut command = Command::new(bun);
    // Its own folder: no `.env` or `bunfig.toml` of another is read. No package is fetched.
    command.args(["--no-install", "host.ts"]).current_dir(&dir.0).env("NO_COLOR", "1");
    let said = match quits {
        Some(quits) => child::run_group(command, TIMEOUT, MAX_SAID, &|| quits.load(Relaxed)),
        None => child::run(command, TIMEOUT, MAX_SAID),
    }?;
    let last = said.out.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let Some(answer) = serde_json::from_str(last).ok().filter(|_| said.ok) else {
        // It ended by itself (`process.exit`), or bun did not start it.
        let why = said.err.lines().find(|line| !line.trim().is_empty()).unwrap_or("it ended before it was read");
        return Err(why.trim().to_string());
    };
    let (error, line) = match answer {
        Said::Commands { commands } => return Ok(commands),
        Said::Error { error, line } => (error, line),
    };
    // e.g. "Cannot find module './x' from '/tmp/…/config.ts'": the file the user knows.
    let error = error.replace(&format!("{}/", dir.0.display()), "");
    Err(match line {
        Some(line) => format!("line {line}: {error}"),
        None => error,
    })
}

/// `ottospace config check [file]`: what the file registers, or why it fails.
pub(crate) fn command(args: &[String]) -> ! {
    let said = match args {
        [check, file @ ..] if check == "check" && file.len() < 2 => check_file(file.first()),
        _ => Err("usage: ottospace config check [file]".into()),
    };
    match said {
        Ok(said) => {
            println!("{said}");
            std::process::exit(0)
        }
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1)
        }
    }
}

fn check_file(file: Option<&String>) -> Result<String, String> {
    let file = match file {
        Some(file) => PathBuf::from(file),
        None => config::settings_dir().ok_or("no Taloplex folder in this run")?.join(FILE),
    };
    let text = std::fs::read_to_string(&file).map_err(|err| format!("{}: {err}", file.display()))?;
    let commands = run(&bun()?, &text, None).map_err(|why| format!("{}: {why}", file.display()))?;
    let rows: String = commands.iter().map(|title| format!("\n  {title}")).collect();
    Ok(format!("{}: {}{rows}", file.display(), counted(commands.len())))
}

impl Workspace {
    /// The file and the text turned on to the core when either changed, and what a run said.
    pub(crate) fn sync_config_ts(&mut self, window: &Window, cx: &mut Context<Self>) {
        for step in self.config_ts.ran.1.try_iter().collect::<Vec<_>>() {
            self.dispatch(Action::ConfigTs(step), Origin::System, window, cx);
            cx.notify();
        }
        if !self.model.features.on(Feature::ConfigTs) {
            return;
        }
        let Some(home) = config::settings_dir() else { return };
        let now = (config::stamp(&home.join(FILE)), config::stamp(&on_dir(&home).join(FILE)));
        // A file an editor is still writing is not read: it must hold for one look, as `settings.json`.
        let held = std::mem::replace(&mut self.config_ts.looked, now) == now;
        if held && self.config_ts.read != Some(now) {
            self.config_ts.read = Some(now);
            let of = |dir: &Path| text(dir).map(|text| hash(&text));
            let (file, on) = (of(&home), of(&on_dir(&home)));
            self.dispatch(Action::ConfigTs(Step::Read { file, on }), Origin::System, window, cx);
            cx.notify();
        }
    }

    pub(crate) fn config_ts_effect(&mut self, effect: &Effect) {
        let Some(home) = config::settings_dir() else { return };
        let done = match effect {
            Effect::ConfigTsOn { hash } => turn_on(&home, hash),
            Effect::ConfigTsOff => turn_off(&home),
            Effect::ConfigTsRun { hash: asked } => {
                let (asked, tx) = (asked.clone(), self.config_ts.ran.0.clone());
                let quits = self.config_ts.quits.clone();
                self.config_ts.run = Some(std::thread::spawn(move || {
                    let kept = text(&on_dir(&home)).filter(|text| hash(text) == asked);
                    let kept = kept.ok_or_else(|| "its text is gone".to_string());
                    let said = kept.and_then(|text| run(&bun()?, &text, Some(&quits)));
                    let _ = tx.send(Step::Ran { hash: asked, said });
                    ottospace_mac::wake::post();
                }));
                return;
            }
            _ => return,
        };
        // Told again at the next look, whichever way it went.
        self.config_ts.read = None;
        if let Err(why) = done {
            self.error = Some(why);
        }
    }

    /// The state's `config_ts`: no title, no error, as both are the user's words.
    pub(crate) fn config_ts_json(&self) -> serde_json::Value {
        let commands = self.model.config_ts_commands().len();
        serde_json::json!({ "status": self.model.config_ts_status(), "commands": commands })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn only_the_text_asked_about_is_kept_and_off_forgets_it() {
        let home = Scratch::dir(&format!("ottospace-config-ts-{}", std::process::id()));
        std::fs::write(home.join(FILE), "one").unwrap();
        assert!(turn_on(&home, &hash("other")).is_err());
        assert_eq!(text(&on_dir(&home)), None);
        assert_eq!(turn_on(&home, &hash("one")), Ok(()));
        std::fs::write(home.join(FILE), "two").unwrap();
        assert_eq!(text(&on_dir(&home)).as_deref(), Some("one"), "not the file as it is now");
        assert_eq!((turn_off(&home), turn_off(&home)), (Ok(()), Ok(())));
        assert_eq!(text(&on_dir(&home)), None);
    }

    /// Stand-ins for bun: no answer of the host's, one of a run that failed, and one that leaves a child behind.
    #[test]
    fn only_the_hosts_answer_counts_and_what_a_run_started_ends_with_it() {
        let dir = Scratch::dir(&format!("ottospace-config-ts-bun-{}", std::process::id()));
        let says = |script: &str, quits: bool| {
            let bun = dir.join("bun");
            std::fs::write(&bun, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&bun, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            run(&bun, "", Some(&AtomicBool::new(quits)))
        };
        assert!(says("echo '{}'", false).is_err());
        assert!(says("echo '{\"commands\":[\"A\"]}'; exit 1", false).is_err());
        let gone = |file: &str| {
            let pid: i32 = std::fs::read_to_string(dir.join(file)).unwrap().trim().parse().unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                unsafe { libc::kill(pid, 0) != 0 }
            })
        };
        let child = format!("sleep 60 & echo $! > {}/left; echo '{{\"commands\":[\"A\"]}}'", dir.display());
        assert_eq!(says(&child, false), Ok(vec!["A".into()]));
        assert!(gone("left"));
        // ottospace quits: at once, not at the time limit.
        let began = std::time::Instant::now();
        assert!(says("sleep 60", true).is_err() && began.elapsed() < TIMEOUT);
    }

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn bun_says_what_a_file_registers_or_the_line_it_fails_at() {
        let Ok(bun) = bun() else { return eprintln!("skipped: no bun") };
        let import = "import { command } from \"taloplex\";\n";
        let said = |text: &str| run(&bun, text, None);
        let two = "console.log('{}');\ncommand(\"Toggle Dock\", async () => {});\ncommand(\"Two\", () => {});";
        assert_eq!(said(&format!("{import}{two}")), Ok(vec!["Toggle Dock".into(), "Two".into()]));
        let twice = format!("{import}command(\"A\", () => {{}});\ncommand(\"A\", () => {{}});");
        assert_eq!(said(&twice), Err("line 3: command \"A\" is there twice".into()));
        assert!(said("const a = ;").is_err_and(|why| why.starts_with("line 1: ")));
        assert_eq!(said("import x from \"./x\";\nx();"), Err("Cannot find module './x' from 'config.ts'".into()));
        assert!(said("import x from \"left-pad\";\nx();").is_err_and(|why| why.contains("left-pad")));
        assert_eq!(said("process.exit(0)"), Err("it ended before it was read".into()));
    }
}
