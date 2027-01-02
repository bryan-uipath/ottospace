//! The live process (`ottospace_core::live`), in the shell: one bun that stays up on a thread of its own, told what is to be live
//! and the newest value, which it hands the files' live items; what they say goes to the loop as a run's end does. It runs only
//! while something is live and the screen is not locked. The bun side: `assets/config-ts/live.ts`.

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use ottospace_core::live::{Do, File, Heard, Keeper, OURS};
use ottospace_core::model::own_status::Item;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::child::Lined;
use crate::config_ts::RunDir;

/// How long until the next look at the process: while a call is out, and at rest.
const BUSY: Duration = Duration::from_millis(20);
const REST: Duration = Duration::from_secs(1);
/// How often what it holds is looked at while a call is out.
const WEIGH: Duration = Duration::from_millis(200);

/// The most characters of an error the loop is handed.
const MOST_WHY: usize = 2_000;

/// What a live item said, for the loop.
#[derive(Debug, PartialEq)]
pub(crate) enum Said {
    Item {
        file: File,
        id: String,
        said: Result<Option<Item>, String>,
    },
    /// It froze too often: it is not called any more.
    Off {
        file: File,
        id: String,
    },
}

enum Tell {
    /// Together: a call is made with both, or a file just let go would have one more.
    Now(Vec<File>, Value),
    Again {
        file: String,
        id: String,
    },
}

/// Where a file's text is, by its name and hash; `Err`: why it is not.
pub(crate) type Texts = Box<dyn Fn(&str, &str) -> Result<crate::config_ts::Text, String> + Send>;

/// The thread that keeps the process. Dropped, both end.
pub(crate) struct Live {
    tell: Option<Sender<Tell>>,
    run: Option<JoinHandle<()>>,
    /// As last told: each is told once.
    want: Vec<File>,
    value: Value,
}

impl Live {
    /// `locked`: whether the screen is, looked at now and then. `say`: hears what an item said, on that thread.
    pub(crate) fn new(
        bun: impl Fn() -> Result<std::path::PathBuf, String> + Send + 'static,
        texts: Texts,
        locked: fn() -> bool,
        say: impl Fn(Said) + Send + 'static,
    ) -> Self {
        let (tell, told) = channel();
        let run = std::thread::spawn(move || {
            let mut kept = Kept {
                keeper: Keeper::default(),
                began: Instant::now(),
                process: None,
                started: None,
                clocks: (Instant::now(), SystemTime::now()),
                repeats: false,
                want: Vec::new(),
                locked: false,
                value: Value::Null,
                last: BTreeMap::new(),
                bun: Box::new(bun),
                texts,
                say: Box::new(say),
            };
            kept.run(&told, locked);
        });
        Self { tell: Some(tell), run: Some(run), want: Vec::new(), value: Value::Null }
    }

    fn tell(&self, tell: Tell) {
        let _ = self.tell.as_ref().map(|to| to.send(tell));
    }

    /// What is to be live, and what its items are given.
    pub(crate) fn now(&mut self, want: Vec<File>, value: Value) {
        if self.want != want || self.value != value {
            (self.want, self.value) = (want.clone(), value.clone());
            self.tell(Tell::Now(want, value));
        }
    }

    pub(crate) fn rest(&mut self) {
        self.now(Vec::new(), self.value.clone());
    }

    pub(crate) fn again(&self, file: String, id: String) {
        self.tell(Tell::Again { file, id });
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.tell = None;
        let _ = self.run.take().map(JoinHandle::join);
    }
}

/// The process, and the folder it runs in: gone after it.
struct Process {
    lined: Lined,
    dir: RunDir,
    weighed: Option<Instant>,
    bytes: u64,
}

struct Kept {
    keeper: Keeper,
    began: Instant,
    process: Option<Process>,
    /// When it started, or the Mac woke, until its first answer after.
    started: Option<Instant>,
    /// Both clocks as last looked at: the first stands still while the Mac sleeps.
    clocks: (Instant, SystemTime),
    /// What froze before is only said again: no news for the log.
    repeats: bool,
    want: Vec<File>,
    locked: bool,
    value: Value,
    /// What each said last, by file and id: said again only once it differs.
    last: BTreeMap<(String, String), Result<Option<Item>, String>>,
    bun: Box<dyn Fn() -> Result<std::path::PathBuf, String> + Send>,
    texts: Texts,
    say: Box<dyn Fn(Said) + Send>,
}

/// A line of `live.ts`.
#[derive(Deserialize)]
struct Line {
    file: String,
    #[serde(default)]
    up: bool,
    #[serde(default)]
    closed: bool,
    broke: Option<String>,
    n: Option<u64>,
    froze: Option<String>,
    error: Option<String>,
    line: Option<u32>,
    #[serde(default)]
    item: Option<Item>,
}

impl Kept {
    /// Until its other end is dropped.
    fn run(&mut self, told: &Receiver<Tell>, locked: fn() -> bool) {
        loop {
            // At rest it waits for the next value, and looks at the process between; busy, for the process to answer.
            let first = match (&self.process, self.keeper.busy()) {
                (Some(_), true) => match told.try_recv() {
                    Err(TryRecvError::Disconnected) => return,
                    told => told.ok(),
                },
                (Some(_), false) => match told.recv_timeout(REST) {
                    Err(RecvTimeoutError::Disconnected) => return,
                    told => told.ok(),
                },
                // Locked, it looks for the unlock.
                (None, _) if self.locked => match told.recv_timeout(2 * REST) {
                    Err(RecvTimeoutError::Disconnected) => return,
                    told => told.ok(),
                },
                (None, _) => match told.recv() {
                    Err(_) => return,
                    told => told.ok(),
                },
            };
            self.woke();
            let (mut wants, mut changed, mut again) = (false, false, Vec::new());
            for tell in first.into_iter().chain(told.try_iter()) {
                match tell {
                    Tell::Now(want, value) => {
                        (wants, changed) = (wants || self.want != want, changed || self.value != value);
                        (self.want, self.value) = (want, value);
                    }
                    Tell::Again { file, id } => again.push((file, id)),
                }
            }
            // What may run is settled before anything is called.
            let is = !self.want.is_empty() && locked();
            if std::mem::replace(&mut self.locked, is) != is || wants {
                self.wanted();
            }
            if changed {
                let all = self.keeper.changed(self.now());
                self.carry_out(all);
            }
            for (file, id) in again {
                let all = self.keeper.again(&file, &id, self.now());
                self.carry_out(all);
            }
            self.hear();
            self.look();
        }
    }

    /// A sleep the process lived through is logged, then its first answer.
    fn woke(&mut self) {
        let (up, wall) = std::mem::replace(&mut self.clocks, (Instant::now(), SystemTime::now()));
        let slept = slept(up.elapsed(), wall.elapsed().unwrap_or_default());
        if let Some(secs) = slept.filter(|_| self.process.is_some()) {
            self.started = Some(Instant::now());
            self.log("live_woke", json!({ "slept_s": secs }));
        }
    }

    /// The time that stands still while the Mac sleeps: a sleep is no freeze.
    fn now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }

    fn wanted(&mut self) {
        let want = if self.locked { Vec::new() } else { self.want.clone() };
        // The loop may have let go of what they said: each is said again.
        self.last.clear();
        let all = self.keeper.want(want, self.now());
        self.repeats = true;
        self.carry_out(all);
        self.repeats = false;
    }

    /// Hears what the process says, for as long as a call is out: `BUSY` at most, then looks again.
    fn hear(&mut self) {
        let mut wait = if self.keeper.busy() { BUSY } else { Duration::ZERO };
        while let Some(process) = &self.process {
            let line = match process.lined.lines.recv_timeout(wait) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => {
                    self.process = None;
                    self.log("live_gone", json!({}));
                    let all = self.keeper.heard(Heard::Gone, self.now());
                    return self.carry_out(all);
                }
            };
            wait = Duration::ZERO;
            // A file can write there too: what is no answer is none.
            if let Ok(line) = serde_json::from_str(&line) {
                self.line(line);
            }
        }
    }

    fn line(&mut self, line: Line) {
        let Line { file, up, closed, broke, n, froze, error, line, item } = line;
        let heard = match n {
            _ if up => Heard::Up { file },
            _ if closed => Heard::Closed { file },
            Some(n) => {
                // One late, or another file's: dropped.
                let Some((of, id)) = self.keeper.asked(n).filter(|(of, _)| of.name == file) else { return };
                let (of, id) = (of.clone(), id.to_string());
                if froze.is_none() {
                    let said = match (error, line) {
                        (Some(error), Some(line)) => Err(format!("line {line}: {error}")),
                        (Some(error), None) => Err(error),
                        (None, _) => Ok(item),
                    };
                    self.said(of, id, said);
                    if let Some(at) = self.started.take() {
                        self.log("live_up", json!({ "ms": at.elapsed().as_millis() as u64 }));
                    }
                }
                Heard::Answered { n, froze }
            }
            None => match broke {
                Some(why) => Heard::Broke { file, why },
                None => return,
            },
        };
        let all = self.keeper.heard(heard, self.now());
        self.carry_out(all);
    }

    fn said(&mut self, file: File, id: String, said: Result<Option<Item>, String>) {
        // An error can hold a whole page: cut here, not on the loop.
        let said = said.map_err(|why| why.chars().take(MOST_WHY).collect());
        let last = self.last.insert((file.name.clone(), id.clone()), said.clone());
        if last.as_ref() != Some(&said) {
            (self.say)(Said::Item { file, id, said });
        }
    }

    /// For the log, to tell later how a start, a lock or a sleep went: whose file, never an id or a word of it.
    fn log(&self, event: &str, fields: Value) {
        if !cfg!(test) {
            crate::event_log::event(event, fields);
        }
    }

    /// What the process holds, with all it started; and what is late.
    fn look(&mut self) {
        if let Some(process) = &mut self.process
            && process.weighed.is_none_or(|at| at.elapsed() >= WEIGH)
        {
            let tree = ottospace_mac::process::tree(process.lined.id());
            (process.bytes, process.weighed) = (tree.iter().map(|one| one.bytes).sum(), Some(Instant::now()));
        }
        let bytes = self.process.as_ref().map_or(0, |process| process.bytes);
        let all = self.keeper.tick(bytes, self.now());
        self.carry_out(all);
    }

    fn file(&self, name: &str) -> Option<File> {
        self.want.iter().find(|file| file.name == name).cloned()
    }

    fn ask(&self, line: Value) {
        let _ = self.process.as_ref().map(|process| process.lined.asks.send(line.to_string()));
    }

    fn carry_out(&mut self, all: Vec<Do>) {
        for one in all {
            match one {
                Do::Kill => {
                    self.process = None;
                    self.log("live_end", json!({ "locked": u8::from(self.locked) }));
                }
                Do::Start => match self.start() {
                    Ok(process) => {
                        self.process = Some(process);
                        self.started = Some(Instant::now());
                        self.log("live_start", json!({ "files": self.want.len() }));
                    }
                    Err(why) => return self.cannot(&why),
                },
                Do::Load { file, hash } => {
                    let text = (self.texts)(&file, &hash);
                    let put = |text: crate::config_ts::Text| match &self.process {
                        Some(process) => process.dir.put(&file, &text),
                        None => Err("its process is gone".into()),
                    };
                    match text.and_then(put) {
                        Ok(()) => self.ask(json!({ "file": file, "start": true })),
                        Err(why) => {
                            let now = self.now();
                            self.keeper.heard(Heard::Broke { file: file.clone(), why }, now);
                            let all = self.keeper.heard(Heard::Closed { file }, now);
                            self.carry_out(all);
                        }
                    }
                }
                Do::Ask { file, n, id } => {
                    self.ask(json!({ "file": file, "n": n, "id": id, "now": { "load": self.value } }));
                }
                Do::Froze { file, id, why } => {
                    if !self.repeats {
                        self.log("live_froze", json!({ "file": file }));
                    }
                    if let Some(file) = self.file(&file) {
                        self.said(file, id, Err(why));
                    }
                }
                Do::Off { file, id } => {
                    if !self.repeats {
                        self.log("live_off", json!({ "file": file }));
                    }
                    if let Some(file) = self.file(&file) {
                        (self.say)(Said::Off { file, id });
                    }
                }
            }
        }
    }

    /// No process could be started: each says why, until what is wanted changes.
    fn cannot(&mut self, why: &str) {
        self.keeper = Keeper::default();
        for file in self.want.clone() {
            for id in file.ids.clone() {
                self.said(file.clone(), id, Err(why.into()));
            }
        }
    }

    fn start(&self) -> Result<Process, String> {
        let bun = (self.bun)()?;
        let dir = RunDir::live().map_err(|err| format!("it could not be written to run: {err}"))?;
        // It answers on 3: what a file prints is no answer.
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec 3>&1 >/dev/null && exec \"$@\"", "sh"]).arg(bun);
        command.args(["--no-install", "live.ts"]).current_dir(dir.path()).env("NO_COLOR", "1");
        // Else `() => shell.cmd("x")` leaves no frame, so an error there has no line.
        command.env("BUN_JSC_useTailCalls", "0");
        let lined = Lined::start(command).map_err(|err| format!("bun did not start: {err}"))?;
        Ok(Process { lined, dir, weighed: None, bytes: 0 })
    }
}

/// How long the Mac slept, in seconds: what the wall clock ran ahead by. Under 5 s is the clock set right, or no sleep to tell of.
fn slept(up: Duration, wall: Duration) -> Option<u64> {
    Some(wall.saturating_sub(up).as_secs()).filter(|secs| *secs >= 5)
}

/// What a file is called in the process: ours, or the user's `config.ts`.
pub(crate) fn name(built_in: bool) -> &'static str {
    if built_in { OURS } else { "yours" }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const HEAD: &str = "import { status } from \"taloplex\";\nconst live = (id, item) => status(id, { live: true, on: [\"mac.load\"], item });\n";

    /// Calls the live items `ids` of `text` with `cpu: 1`, 2, … as each says something, until `done` of all that was said.
    fn hears(text: &str, ids: &[&str], secs: u64, done: impl Fn(&[Said]) -> bool) -> Option<(Vec<Said>, Live)> {
        // The app's, from `scripts/web-bundle`: the user's may be one whose thread says no more after a loop is stopped (1.3.10).
        let bun = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/web/ottospace.app/Contents/Helpers/bun");
        let Ok(bun) = bun.canonicalize() else {
            eprintln!("skipped: no bun, run scripts/web-bundle");
            return None;
        };
        let (tx, rx) = channel();
        let text = format!("{HEAD}{text}");
        let mut live = Live::new(
            move || Ok(bun.clone()),
            Box::new(move |_, _| Ok(text.clone().into())),
            || false,
            move |said| {
                let _ = tx.send(said);
            },
        );
        let ids = ids.iter().map(|id| id.to_string()).collect();
        let want = vec![File { name: name(false).into(), hash: "a".into(), ids }];
        live.now(want.clone(), json!({ "cpu": 1 }));
        let (began, mut all, mut cpu) = (Instant::now(), Vec::new(), 1);
        while !done(&all) {
            assert!(began.elapsed() < Duration::from_secs(secs), "{all:?}");
            all.extend(rx.recv_timeout(Duration::from_millis(100)));
            cpu += 1;
            live.now(want.clone(), json!({ "cpu": cpu }));
        }
        Some((all, live))
    }

    fn said<'a>(all: &'a [Said], of: &str) -> Vec<Result<&'a str, &'a str>> {
        let one = |said: &'a Said| match said {
            Said::Item { id, said, .. } if id == of => {
                Some(said.as_ref().map(|item| item.as_ref().map_or("", |item| &item.text)).map_err(String::as_str))
            }
            _ => None,
        };
        all.iter().filter_map(one).collect()
    }

    #[test]
    fn each_value_is_said_and_a_throw_and_a_call_of_taloplex_say_where() {
        let text = "live(\"load\", ({ load }) => { console.log(\"{}\"); return { text: `CPU ${load.cpu}%` }; });
import { shell, store, tasks } from \"taloplex\";
live(\"cmd\", () => shell.cmd(\"date\"));
live(\"store\", () => store.get(\"a\"));
live(\"throws\", () => { throw new Error(\"no\"); });
live(\"tasks\", () => tasks.list());";
        let ids = ["load", "cmd", "store", "throws", "tasks"];
        let all = |all: &[Said]| said(all, "load").len() > 2 && ids.iter().all(|id| !said(all, id).is_empty());
        let Some((heard, _live)) = hears(text, &ids, 60, all) else { return };
        assert!(said(&heard, "load").iter().all(|said| said.is_ok_and(|text| text.starts_with("CPU "))), "{heard:?}");
        let refused = "not in a live item: read it by `every`";
        assert_eq!(said(&heard, "cmd"), [Err(format!("line 5: shell.cmd: {refused}").as_str())]);
        assert_eq!(said(&heard, "store"), [Err(format!("line 6: store.get: {refused}").as_str())]);
        assert_eq!(said(&heard, "throws"), [Err("line 7: no")], "once, as it stays the same");
        assert_eq!(said(&heard, "tasks"), [Err(format!("line 8: tasks.list: {refused}").as_str())]);
    }

    #[test]
    fn a_loop_says_where_and_is_turned_off_while_the_other_goes_on() {
        let text = "function smooth(x: number): number {
  while (true) x = Math.sin(x) + 1;
}
live(\"loops\", ({ load }) => {
  return { text: String(smooth(load.cpu)) };
});
live(\"load\", ({ load }) => ({ text: String(load.cpu) }));";
        let off = |all: &[Said]| {
            let at = all.iter().position(|said| matches!(said, Said::Off { id, .. } if id == "loops"));
            at.is_some_and(|at| !said(&all[at..], "load").is_empty())
        };
        let Some((heard, _live)) = hears(text, &["loops", "load"], 90, off) else { return };
        let why = said(&heard, "loops")[0].unwrap_err();
        assert!(why.starts_with("it did not end in a second: smooth") && why.contains("config.ts:7"), "{why}");
    }

    /// What gives no answer ends with the program it started, one it waits for or one it does not; then all starts again.
    fn leaves_no_program(mark: u32, starts: &str) {
        let mark = mark + std::process::id() % 1_000;
        let text = format!(
            "import {{ execFile, execSync }} from \"node:child_process\";
live(\"blocks\", ({{ load }}) => {{ if (load.cpu > 1) {{ {} }} return {{ text: \"x\" }}; }});
live(\"load\", ({{ load }}) => ({{ text: String(load.cpu) }}));",
            starts.replace("MARK", &mark.to_string())
        );
        let after = |all: &[Said]| {
            let at = all.iter().position(|said| matches!(said, Said::Item { id, said: Err(_), .. } if id == "blocks"));
            at.is_some_and(|at| !said(&all[at..], "load").is_empty())
        };
        let Some((heard, live)) = hears(&text, &["blocks", "load"], 60, after) else { return };
        assert!(said(&heard, "blocks").contains(&Err("it gave no answer in 2 seconds")), "{heard:?}");
        // The process it ended in is gone; the one that runs now may have started another.
        drop(live);
        let left = Command::new("/usr/bin/pgrep").args(["-f", &format!("^/bin/sleep {mark}")]).output().unwrap();
        assert!(left.stdout.is_empty(), "{left:?}");
    }

    #[test]
    fn a_program_that_blocks_its_thread_ends_with_it() {
        leaves_no_program(90_000, "execSync(\"/bin/sleep MARK\");");
    }

    #[test]
    fn a_program_left_running_by_what_never_answers_ends_with_it() {
        leaves_no_program(92_000, "execFile(\"/bin/sleep\", [\"MARK\"]); return new Promise(() => {});");
    }

    #[test]
    fn a_file_that_ends_itself_is_started_again_and_one_with_no_bun_says_so() {
        let text = "live(\"ends\", ({ load }) => { if (load.cpu > 3) process.exit(0); return { text: \"x\" }; });";
        let off = |all: &[Said]| all.iter().any(|said| matches!(said, Said::Off { .. }));
        if let Some((heard, _live)) = hears(text, &["ends"], 60, off) {
            assert!(said(&heard, "ends").contains(&Err("it ended its thread")), "{heard:?}");
        }
        let (tx, rx) = channel();
        let mut live = Live::new(
            || Err("no bun".into()),
            Box::new(|_, _| Ok(String::new().into())),
            || false,
            move |said| {
                let _ = tx.send(said);
            },
        );
        live.now(vec![File { name: "yours".into(), hash: "a".into(), ids: vec!["a".into()] }], Value::Null);
        let heard = [rx.recv_timeout(Duration::from_secs(5)).unwrap()];
        assert_eq!(said(&heard, "a"), [Err("no bun")]);
    }

    #[test]
    fn a_sleep_is_what_the_wall_clock_ran_ahead_by() {
        let secs = Duration::from_secs;
        assert_eq!(slept(secs(1), secs(301)), Some(300));
        assert_eq!(
            (slept(secs(30), secs(31)), slept(secs(30), secs(2))),
            (None, None),
            "busy, or set back, is no sleep"
        );
    }

    #[test]
    fn a_locked_screen_ends_the_process() {
        static LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let relaxed = std::sync::atomic::Ordering::Relaxed;
        let (tx, rx) = channel();
        let starts = move || {
            let _ = tx.send(());
            Err("no bun".to_string())
        };
        let locked = || LOCKED.load(std::sync::atomic::Ordering::Relaxed);
        let mut live = Live::new(starts, Box::new(|_, _| Ok(String::new().into())), locked, |_| ());
        live.now(vec![File { name: "yours".into(), hash: "a".into(), ids: vec!["a".into()] }], Value::Null);
        assert!(rx.recv_timeout(Duration::from_secs(1)).is_err(), "none starts");
        LOCKED.store(false, relaxed);
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_ok());
    }
}
