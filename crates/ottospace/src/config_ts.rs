//! The user's `config.ts` (`config_ts`), read and run: `<home>/config.ts`, and the text of it they turned on, kept in
//! `<home>/config-on/config.ts`. What runs is that text, never the file as it is now. It runs in bun, once, in a
//! folder of its own that goes after; `ottospace config check` runs the file itself, asked by hand.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::config_ts::{Step, counted};
use ottospace_core::{Action, Effect, Origin};
use serde::Deserialize;

use crate::config::Stamp;
use crate::{Workspace, child, config};

const FILE: &str = "config.ts";
const HOST: &str = include_str!("../assets/config-ts/host.ts");
const TALOPLEX: &str = include_str!("../assets/config-ts/taloplex.ts");
/// A file larger is not read.
const MAX_FILE: u64 = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(5);
const NO_BUN: &str = "bun is not installed (https://bun.sh)";

type Stamps = (Option<Stamp>, Option<Stamp>);

pub(crate) struct ConfigTs {
    /// The file and the text turned on at the last look, and as last read into the core.
    looked: Stamps,
    read: Option<Stamps>,
    ran: (Sender<Step>, Receiver<Step>),
}

impl Default for ConfigTs {
    fn default() -> Self {
        Self { looked: Default::default(), read: None, ran: channel() }
    }
}

/// The folder of the text turned on.
fn on_dir(home: &Path) -> PathBuf {
    home.join("config-on")
}

/// `config.ts` in `dir`, if it is a small plain file (a pipe would hang the read).
fn stamp(dir: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(dir.join(FILE)).ok()?;
    (meta.is_file() && meta.len() <= MAX_FILE).then(|| meta.modified().ok().map(|at| (at, meta.len()))).flatten()
}

fn text(dir: &Path) -> Option<String> {
    stamp(dir)?;
    std::fs::read_to_string(dir.join(FILE)).ok()
}

fn hash(text: &str) -> String {
    ottospace_routines::hash(text)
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
        Some(_) => std::env::var_os("OTTOSPACE_BUN").map(PathBuf::from).filter(|bun| bun.is_absolute()),
        None => child::installed("bun", &[Path::new(&config::user_home()).join(".bun/bin")]),
    };
    found.ok_or_else(|| NO_BUN.into())
}

/// A folder of one run's, gone on drop.
struct RunDir(PathBuf);

impl RunDir {
    fn new(text: &str) -> std::io::Result<Self> {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let name = format!("ottospace-config-{}-{}", std::process::id(), RUNS.fetch_add(1, Relaxed));
        let dir = Self(std::env::temp_dir().join(name));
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
struct Said {
    #[serde(default)]
    commands: Vec<String>,
    error: Option<String>,
    line: Option<u32>,
}

/// Runs `text` for the titles it registers. `Err`: why not, e.g. "line 3: x is not defined".
fn run(bun: &Path, text: &str) -> Result<Vec<String>, String> {
    let dir = RunDir::new(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    let mut command = Command::new(bun);
    // Its own folder: no `.env` or `bunfig.toml` of another is read. No package is fetched.
    command.args(["--no-install", "host.ts"]).current_dir(&dir.0).env("NO_COLOR", "1");
    let said = child::run(command, TIMEOUT, MAX_FILE)?;
    let last = said.out.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let Ok(answer) = serde_json::from_str::<Said>(last) else {
        // It ended by itself (`process.exit`), or bun did not start it.
        let why = said.err.lines().find(|line| !line.trim().is_empty()).unwrap_or("it ended before it was read");
        return Err(why.trim().to_string());
    };
    let Some(error) = answer.error else { return Ok(answer.commands) };
    // e.g. "Cannot find module './x' from '/tmp/…/config.ts'": the file the user knows.
    let real = dir.0.canonicalize().unwrap_or_else(|_| dir.0.clone());
    let error = [real, dir.0.clone()].iter().fold(error, |said, dir| said.replace(&format!("{}/", dir.display()), ""));
    Err(match answer.line {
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
    let commands = run(&bun()?, &text).map_err(|why| format!("{}: {why}", file.display()))?;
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
            self.config_ts.read = None;
            return;
        }
        let Some(home) = config::settings_dir() else { return };
        let now = (stamp(&home), stamp(&on_dir(&home)));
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
                std::thread::spawn(move || {
                    let kept = text(&on_dir(&home)).filter(|text| hash(text) == asked);
                    let said = kept.ok_or_else(|| "its text is gone".into()).and_then(|text| run(&bun()?, &text));
                    let _ = tx.send(Step::Ran { hash: asked, said });
                    ottospace_mac::wake::post();
                });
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
        serde_json::json!({ "status": self.model.config_ts_status().name(), "commands": commands })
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

    /// With the bun of this machine; nothing where there is none.
    #[test]
    fn bun_says_what_a_file_registers_or_the_line_it_fails_at() {
        let Some(bun) = child::installed("bun", &[Path::new(&config::user_home()).join(".bun/bin")]) else {
            return eprintln!("skipped: no bun");
        };
        let import = "import { command } from \"taloplex\";\n";
        let said = |text: &str| run(&bun, text);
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
