//! Keeps one service of `config.ts` (`ottospace_core::model::own_service`) in the shell: a thread that runs it in a bun of its own,
//! answers what it asks, and runs it again once it ends. The bun side: `assets/config-ts/service.ts`.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::applets::Refused;
use ottospace_core::live::MOST_BYTES;
use ottospace_core::model::config_ts::{Ask, ask};
use ottospace_core::model::follow::Whose;
use ottospace_core::model::own_service::{End, Runs};
use ottospace_core::model::what_runs::Last;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::child::Group;
use crate::config;
use crate::config_ts::{Answers, RunDir, hide};
use crate::follows::{Asked, Token};

/// How often its thread looks whether to end it, and at what it holds.
const LOOK: Duration = Duration::from_millis(100);
const WEIGH: Duration = Duration::from_secs(1);
/// It says every 5 s that it answers: silent for this long, it froze.
const SILENT: Duration = Duration::from_secs(30);
/// The most characters of an error the loop is handed.
const MOST_WHY: usize = 2_000;
/// The most threads that answer at once, of all: one that a disk holds outlives its run, and a service tried again makes another.
const ANSWERERS: usize = 16;
static ANSWER: AtomicUsize = AtomicUsize::new(0);

/// A service that is kept up, by its text's hash and its id.
pub(crate) struct Service {
    pub(crate) of: (String, String),
    quits: Arc<AtomicBool>,
    over: Over,
}

/// Whether one has ended, with all it started.
pub(crate) type Over = Arc<AtomicBool>;

impl Service {
    /// `after`: those that must have ended first, e.g. as they hold its port. `text`: of its file, and whether that is still there to run. `kept`: what it may ask; `fresh`: what
    /// answers the ask it is given, as it is now. `say`: hears that a run ended, and whether that was the last.
    pub(crate) fn start(
        of: (String, String),
        after: Vec<Over>,
        bun: fn() -> Result<PathBuf, String>,
        (text, there): (
            impl Fn() -> Result<String, String> + Send + 'static,
            impl Fn() -> bool + Clone + Send + 'static,
        ),
        kept: Answers,
        fresh: impl Fn(&Ask) -> Option<Answers> + Clone + Send + 'static,
        say: impl Fn((String, String), Last, bool) + Send + 'static,
    ) -> Self {
        let (quits, over) = (Arc::new(AtomicBool::new(false)), Over::default());
        let (quit, ends, named, kept) = (quits.clone(), over.clone(), of.clone(), Arc::new(Mutex::new(kept)));
        std::thread::spawn(move || {
            let _ends = Ends(ends);
            // Told to end meanwhile: what comes next waits for those too.
            while !after.iter().all(|over| over.load(Relaxed)) {
                if quit.load(Relaxed) {
                    return;
                }
                std::thread::sleep(LOOK);
            }
            let (mut runs, began) = (Runs::default(), Instant::now());
            while !quit.load(Relaxed) {
                let at = Instant::now();
                log("service_start", json!({}));
                let ended = text().and_then(|text| Ok((bun()?, text)));
                let ended = match ended {
                    Ok((bun, text)) => once(&bun, &text, &named.1, (kept.clone(), fresh.clone(), there.clone()), &quit),
                    Err(why) => Some((End::Done, Some(why))),
                };
                // Told to end as it ended: no news, as another may be up by now.
                let Some((end, why)) = ended.filter(|_| !quit.load(Relaxed)) else { return };
                let took = at.elapsed().as_millis() as u64;
                log("service_end", json!({ "ms": took, "crashed": u8::from(end == End::Crashed) }));
                let wait = runs.ended(end, took, began.elapsed().as_millis() as u64);
                say(named.clone(), Last { at: crate::now_ms(), took, failed: why }, wait.is_none());
                let Some(wait) = wait else { return };
                let until = Instant::now() + Duration::from_millis(wait);
                while Instant::now() < until && !quit.load(Relaxed) {
                    std::thread::sleep(LOOK);
                }
            }
        });
        Self { of, quits, over }
    }

    /// Tells it to end: from now on it is told and keeps nothing. It has ended once what this gives says so.
    pub(crate) fn end(self) -> Over {
        self.quits.store(true, Relaxed);
        self.over
    }
}

/// What the thread that answers is handed, in turn.
enum Turn {
    /// May it begin?
    Begin,
    Ask(Result<Ask, Refused>),
    /// It asks what is new for a `follow` of this run, or ends it.
    Follow((u64, u32), Option<Whose>, Sender<Turn>),
    /// What is new for its `follow` of this number.
    New(u32, Vec<Value>, Token),
}

/// The most `follow`s of one run.
const FOLLOWS: usize = 4;

/// Says that its thread is over, however it ended.
struct Ends(Over);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// For the log: never an id or a word of it.
fn log(event: &str, fields: Value) {
    if !cfg!(test) {
        crate::event_log::event(event, fields);
    }
}

enum Heard {
    Lives,
    Ended(Option<String>),
}

/// What `service.ts` says besides its questions.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Line {
    /// Its process is up: may it read the file?
    Begin,
    Alive,
    Ended {
        error: Option<String>,
        line: Option<u32>,
    },
}

/// One of `ANSWERERS`, until it is dropped.
struct Answering;

impl Answering {
    fn new() -> Option<Self> {
        let free = |now: usize| (now < ANSWERERS).then_some(now + 1);
        ANSWER.fetch_update(Relaxed, Relaxed, free).ok().map(|_| Self)
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        ANSWER.fetch_sub(1, Relaxed);
    }
}

/// One run: how it ended, and why if it failed. None: it was told to end. All it started ends with it.
fn once(
    bun: &PathBuf,
    text: &str,
    id: &str,
    (kept, fresh, there): (
        Arc<Mutex<Answers>>,
        impl Fn(&Ask) -> Option<Answers> + Send + 'static,
        impl Fn() -> bool + Send + 'static,
    ),
    quits: &Arc<AtomicBool>,
) -> Option<(End, Option<String>)> {
    let Some(answers) = Answering::new() else {
        return Some((
            End::Done,
            Some("what it asked before is still not answered, e.g. by a disk that is away".into()),
        ));
    };
    let started = start(bun, text, id);
    let (group, life, dir, pipe) = match started {
        Ok(started) => started,
        Err(why) => return Some((End::Done, Some(why))),
    };
    let to = match pipe.try_clone() {
        Ok(to) => to,
        Err(err) => return Some((End::Done, Some(format!("it has no pipe: {err}")))),
    };
    // Two threads: an answer that is slow, or that it does not read, hides neither its end nor that it froze.
    let ((tell, heard), (asks, asked)) = (channel(), channel());
    let (over, off) = (Arc::new(AtomicBool::new(false)), quits.clone());
    let gone = {
        let over = over.clone();
        move || over.load(Relaxed) || off.load(Relaxed)
    };
    std::thread::spawn(move || {
        let _one = answers;
        answer(&to, &asked, &kept, (fresh, there), gone);
    });
    let hears = std::thread::spawn({
        let pipe = pipe.try_clone();
        move || pipe.map(|pipe| hear(&pipe, &asks, &tell))
    });
    let ended = watch(&group, &heard, quits, SILENT);
    over.store(true, Relaxed);
    let leads = group.id();
    drop((group, life));
    left(leads);
    // The one that answers is not waited for: a disk may hold it, and it keeps and tells nothing any more.
    let _ = pipe.shutdown(std::net::Shutdown::Both);
    let _ = hears.join();
    let (end, why) = ended?;
    // e.g. "Cannot find module './x' from '/tmp/…/config.ts'": the file the user knows.
    Some((end, why.map(|why| why.replace(&format!("{}/", dir.path().display()), ""))))
}

/// Ends the group once bun has, or once Taloplex is gone, which closes the other end of 4: nobody else would if it crashed.
const KEEPS: &str = r#"exec 3<&0 4<&2 </dev/null 2>/dev/null
"$@" 4<&- &
bun=$!
exec 3<&-
{ read -r _ <&4; kill -9 0; } &
exec 4<&-
wait $bun
kill -9 0"#;

/// The process, what its life hangs on, its folder and our end of its pipe.
fn start(bun: &PathBuf, text: &str, id: &str) -> Result<(Group, UnixStream, RunDir, UnixStream), String> {
    let dir = RunDir::service(text).map_err(|err| format!("it could not be written to run: {err}"))?;
    let pair = || UnixStream::pair().map_err(|err| format!("it has no pipe: {err}"));
    let ((ours, theirs), (life, hangs)) = (pair()?, pair()?);
    // The pipe comes as stdin and is moved to 3, as a command's (`config_ts::said`).
    let mut command = Command::new("/bin/sh");
    command.args(["-c", KEEPS, "sh"]).arg(bun);
    command.args(["--no-install", "service.ts", id]).current_dir(dir.path()).env("NO_COLOR", "1");
    command.envs(config::settings_dir().map(|home| ("OTTOSPACE_HOME", home)));
    command.stdin(std::os::fd::OwnedFd::from(theirs)).stdout(Stdio::null()).stderr(std::os::fd::OwnedFd::from(hangs));
    let group = Group::start(command).map_err(|err| format!("bun did not start: {err}"))?;
    Ok((group, life, dir, ours))
}

/// Waits until nothing of the group `leads` led is there: a child may hold a port for a moment after it is killed.
fn left(leads: i32) {
    let until = Instant::now() + Duration::from_secs(5);
    // SAFETY: asks only whether the group is there.
    while unsafe { libc::kill(-leads, 0) } == 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Hears what it says until its process is gone, and hands on what it asks.
fn hear(pipe: &UnixStream, asks: &Sender<Turn>, tell: &Sender<Heard>) {
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let run = RUNS.fetch_add(1, Relaxed);
    for line in BufReader::new(pipe).lines().map_while(Result::ok) {
        let asked = match ask(&line) {
            Ok(Ask::Follow(n, whose)) => Turn::Follow((run, n), whose, asks.clone()),
            Ok(ask) => Turn::Ask(Ok(ask)),
            Err(refused) => match serde_json::from_str(&line) {
                Ok(Line::Ended { error, line }) => {
                    let error = error.map(|error| error.chars().take(MOST_WHY).collect::<String>());
                    let why = error.map(|error| match line {
                        Some(line) => format!("line {line}: {error}"),
                        None => error,
                    });
                    let _ = tell.send(Heard::Ended(why));
                    return;
                }
                Ok(Line::Alive) => {
                    let _ = tell.send(Heard::Lives);
                    continue;
                }
                Ok(Line::Begin) => Turn::Begin,
                Err(_) => Turn::Ask(Err(refused)),
            },
        };
        let _ = tell.send(Heard::Lives);
        let _ = asks.send(asked);
    }
}

/// Answers each thing it asks, in turn, and hands on what is new where it follows. Once it is `gone`, nothing is kept or told.
fn answer(
    mut to: &UnixStream,
    asked: &Receiver<Turn>,
    kept: &Mutex<Answers>,
    (fresh, there): (impl Fn(&Ask) -> Option<Answers>, impl Fn() -> bool),
    gone: impl Fn() -> bool + Clone + Send + 'static,
) {
    let mut follows = BTreeSet::new();
    for asked in asked {
        // Nobody pressed it: it writes and opens nothing.
        let answer = match asked {
            _ if gone() => return,
            Turn::Begin => {
                // Its file was deleted as it started: it waits to be ended, or for an editor that puts it back.
                while !there() && !gone() {
                    std::thread::sleep(LOOK);
                }
                json!({ "value": "null" })
            }
            Turn::New(n, mut new, token) => {
                let token = token();
                new.iter_mut().for_each(|event| hide(event, &token));
                json!({ "follow": n, "new": new })
            }
            Turn::Follow((_, n), Some(_), _) if !follows.contains(&n) && follows.len() == FOLLOWS => {
                json!({ "code": Refused::Unavailable.code() })
            }
            Turn::Follow(of, whose, turns) => {
                if whose.is_some() {
                    follows.insert(of.1)
                } else {
                    follows.remove(&of.1)
                };
                let tell = Box::new(move |new, token| drop(turns.send(Turn::New(of.1, new, token))));
                let asked = Asked { of, whose, tell, gone: Box::new(gone.clone()) };
                let sent = kept.lock().unwrap_or_else(|held| held.into_inner()).follow(asked);
                if sent { json!({ "value": "null" }) } else { json!({ "code": Refused::Unavailable.code() }) }
            }
            // What `kept` has is as it was when the service started.
            Turn::Ask(Ok(
                ask @ (Ask::Windows
                | Ask::Runners
                | Ask::Skills
                | Ask::Projects
                | Ask::Setting(_)
                | Ask::Workspace
                | Ask::Routines(_)),
            )) => match fresh(&ask) {
                Some(now) => now.answer(Ok(ask), false, &gone),
                None => json!({ "code": Refused::Unavailable.code() }),
            },
            Turn::Ask(asked) => kept.lock().unwrap_or_else(|held| held.into_inner()).answer(asked, false, &gone),
        };
        // Gone while it waited: it may have said why, in a line after this.
        if gone() || writeln!(to, "{answer}").is_err() {
            return;
        }
    }
}

/// Waits for its end, and ends it where it froze or holds too much.
fn watch(
    group: &Group,
    heard: &Receiver<Heard>,
    quits: &AtomicBool,
    silent: Duration,
) -> Option<(End, Option<String>)> {
    let crashed = |why: &str| Some((End::Crashed, Some(why.to_string())));
    let (mut lived, mut weighed) = (Instant::now(), Instant::now());
    loop {
        match heard.recv_timeout(LOOK) {
            Ok(Heard::Lives) => lived = Instant::now(),
            Ok(Heard::Ended(why)) => return Some((End::Done, why)),
            Err(RecvTimeoutError::Disconnected) => return crashed("its process ended by itself"),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if quits.load(Relaxed) {
            return None;
        }
        if lived.elapsed() > silent {
            return crashed("it gave no answer in 30 seconds");
        }
        if weighed.elapsed() > WEIGH {
            weighed = Instant::now();
            let bytes: u64 = ottospace_mac::process::tree(group.id()).iter().map(|one| one.bytes).sum();
            if bytes > MOST_BYTES {
                return crashed("it held more than 500 MB");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_ts::bun;
    use crate::scratch::Scratch;

    type Ended = Receiver<(Last, bool)>;

    fn kept(dir: &Scratch, text: &str) -> (Service, Ended) {
        kept_after(dir, text, Vec::new())
    }

    fn kept_after(dir: &Scratch, text: &str, after: Vec<Over>) -> (Service, Ended) {
        let (tx, ends) = channel();
        let (text, data) = (text.to_string(), dir.to_path_buf());
        let kept = Answers::kept_in(data.clone());
        let fresh = move |_: &Ask| Some(Answers::kept_in(data.clone()));
        let say = move |_, last, stops| drop(tx.send((last, stops)));
        let of = ("a".to_string(), "push".to_string());
        (Service::start(of, after, bun, (move || Ok(text.clone()), || true), kept, fresh, say), ends)
    }

    fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
        let late = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(found) = found() {
                return found;
            }
            assert!(Instant::now() < late, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn over(service: Service) {
        let over = service.end();
        until("it is over", || over.load(Relaxed).then_some(()));
    }

    /// SAFETY: asks only whether the process is there.
    fn there(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }

    fn text(run: &str) -> String {
        format!(
            "import {{ service, store }} from \"taloplex\";\nservice(\"Push\", {{ id: \"push\", run: async () => {{\n{run}\n}} }});\n"
        )
    }

    #[test]
    fn it_asks_as_it_runs_and_ends_with_all_it_started() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-ends");
        let said = dir.join("said");
        let run = format!(
            "await Promise.all([1, 2, 3].map((n) => store.set(`n${{n}}`, n)));\n\
             const child = Bun.spawn([\"sleep\", \"300\"]);\nconst held = Bun.serve({{ port: 0, fetch: () => new Response() }});\n\
             await Bun.write(\"{0}.new\", `${{await store.get(\"n3\")}} ${{child.pid}} ${{held.port}}`);\n\
             (await import(\"node:fs\")).renameSync(\"{0}.new\", \"{0}\");\nawait new Promise(() => {{}});",
            said.display()
        );
        let (service, ends) = kept(&dir, &text(&run));
        let said = until("it said", || std::fs::read_to_string(&said).ok());
        let said: Vec<i32> = said.split(' ').map(|n| n.parse().expect("a number")).collect();
        assert_eq!(said[0], 3);
        over(service);
        until("what it started ended", || (!there(said[1])).then_some(()));
        assert!(std::net::TcpListener::bind(("127.0.0.1", said[2] as u16)).is_ok(), "its port is free");
        assert!(ends.try_recv().is_err(), "told to end: no news");
    }

    #[test]
    fn one_that_throws_or_is_done_is_run_again_and_says_where() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-again");
        // The first throws by itself, the second is done, the third stays.
        let run = "const n = ((await store.get(\"n\")) ?? 0) + 1;\nawait store.set(\"n\", n);\n\
                   if (n === 1) setTimeout(() => { throw new Error(\"the relay went\"); });\nif (n !== 2) await new Promise(() => {});";
        let (service, ends) = kept(&dir, &text(run));
        let next = || ends.recv_timeout(Duration::from_secs(20)).expect("it ended");
        let (first, second) = (next(), next());
        assert_eq!((first.0.failed.as_deref(), first.1), (Some("line 5: the relay went"), false));
        assert_eq!((second.0.failed, second.1), (None, false));
        assert!(ends.recv_timeout(Duration::from_secs(4)).is_err(), "the third stays");
        over(service);
    }

    #[test]
    fn one_whose_process_dies_three_times_is_stopped() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-crash");
        let (_service, ends) =
            kept(&dir, &text("process.kill(process.pid, \"SIGKILL\");\nawait new Promise(() => {});"));
        let all: Vec<_> = (0..3).map(|_| ends.recv_timeout(Duration::from_secs(20)).expect("it ended")).collect();
        assert!(all.iter().all(|(last, _)| last.failed.as_deref() == Some("its process ended by itself")));
        assert_eq!(all.iter().map(|(_, stops)| *stops).collect::<Vec<_>>(), [false, false, true]);
        assert!(ends.recv_timeout(Duration::from_secs(6)).is_err(), "no more");
    }

    /// As where Taloplex crashed: nothing but what closes with it ends the service.
    #[test]
    fn one_that_loops_ends_with_all_it_started_once_taloplex_is_gone() {
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir("service-orphan");
        let said = dir.join("said");
        let run = format!(
            "const child = Bun.spawn([\"sleep\", \"300\"]);\nconst fs = await import(\"node:fs\");\n\
             fs.writeFileSync(\"{0}.new\", `${{child.pid}} ${{process.pid}}`);\nfs.renameSync(\"{0}.new\", \"{0}\");\nwhile (true);",
            said.display()
        );
        let (group, life, _dir, mut pipe) = start(&bun, &text(&run), "push").expect("it starts");
        // It may begin.
        writeln!(pipe, "{}", json!({ "value": "null" })).unwrap();
        let said = until("it said", || std::fs::read_to_string(&said).ok());
        let pids: Vec<i32> = said.split(' ').map(|n| n.parse().expect("a number")).collect();
        assert!(pids.iter().all(|pid| there(*pid)));
        drop(life);
        until("all ended", || pids.iter().all(|pid| !there(*pid)).then_some(()));
        drop(group);
    }

    /// Its port is free.
    #[test]
    fn one_saved_anew_starts_once_those_before_have_ended() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-anew");
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).and_then(|one| one.local_addr()).unwrap().port();
        let run = format!(
            "Bun.serve({{ hostname: \"127.0.0.1\", port: {port}, fetch: () => new Response(String(process.pid)) }});\nawait new Promise(() => {{}});"
        );
        let up = || std::net::TcpStream::connect(("127.0.0.1", port)).ok().map(drop);
        let (first, _ends) = kept(&dir, &text(&run));
        until("the first is up", up);
        let before = first.end();
        let (second, ends) = kept_after(&dir, &text(&run), vec![before.clone()]);
        until("the first has ended", || before.load(Relaxed).then_some(()));
        until("the second is up", up);
        assert!(ends.try_recv().is_err(), "its port was free at once");
        over(second);
    }

    #[test]
    fn a_long_error_is_cut() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-long");
        let run = "await store.set(\"n\", \"x\".repeat(200_000));\nconst late = store.get(\"n\");\nvoid late;\nthrow new Error(\"y\".repeat(5_000_000));";
        let (service, ends) = kept(&dir, &text(run));
        let (last, _) = ends.recv_timeout(Duration::from_secs(20)).expect("it ended");
        let why = last.failed.expect("it threw");
        assert!(why.contains("yyy") && why.len() <= MOST_WHY + 20, "{}", why.len());
        over(service);
    }

    /// A run of `run` as `once` makes it, silent for 8 s at most, whose `skills.list()` is never answered: its group, what is heard of
    /// it, and when it asked.
    fn stuck(name: &str, run: &str) -> Option<(Scratch, Group, UnixStream, RunDir, Receiver<Heard>, Receiver<()>)> {
        let (bun, dir) = (bun().ok()?, Scratch::dir(name));
        let (group, life, folder, pipe) = start(&bun, run, "push").unwrap();
        let (kept, (tell, heard), (asks, asked)) =
            (Mutex::new(Answers::kept_in(dir.to_path_buf())), channel(), channel());
        let (told, asked_it) = channel();
        let never = move |_: &Ask| {
            told.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(300));
            None
        };
        let to = pipe.try_clone().unwrap();
        std::thread::spawn(move || answer(&to, &asked, &kept, (never, || true), || false));
        std::thread::spawn(move || hear(&pipe, &asks, &tell));
        Some((dir, group, life, folder, heard, asked_it))
    }

    const ASKS: &str =
        "const { skills } = await import(\"taloplex\");\nconst late = skills.list();\nawait Bun.sleep(500);";

    /// As of a folder on a disk that is gone: it did not freeze, past the time a silent one has.
    #[test]
    fn one_whose_answer_never_comes_still_lives() {
        let run = text(&format!("{ASKS}\nawait late;"));
        let Some((_dir, group, _life, _folder, heard, asked)) = stuck("service-stuck", &run) else { return };
        asked.recv_timeout(Duration::from_secs(20)).expect("it asked");
        let quits = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let (group, quits) = (&group, &quits);
            let ended = scope.spawn(move || watch(group, &heard, quits, Duration::from_secs(8)));
            std::thread::sleep(Duration::from_secs(12));
            assert!(!ended.is_finished());
            quits.store(true, Relaxed);
            assert_eq!(ended.join().unwrap(), None);
        });
    }

    /// Its loop is stuck: it froze, though its process is there and an answer is on its way.
    #[test]
    fn one_that_loops_is_heard_no_more() {
        let run = text(&format!("{ASKS}\nwhile (true);"));
        let Some((_dir, group, _life, _folder, heard, asked)) = stuck("service-loops", &run) else { return };
        asked.recv_timeout(Duration::from_secs(20)).expect("it asked");
        let ended = watch(&group, &heard, &AtomicBool::new(false), Duration::from_secs(8));
        assert_eq!(ended, Some((End::Crashed, Some("it gave no answer in 30 seconds".into()))));
    }

    /// The file waits as it is read, e.g. for a network: no freeze either.
    #[test]
    fn one_whose_file_waits_as_it_is_read_still_lives() {
        let run = format!("await Bun.sleep(12_000);\n{}", text("throw new Error(\"it ran\");"));
        let Some((_dir, group, _life, _folder, heard, _asked)) = stuck("service-waits", &run) else { return };
        let ended = watch(&group, &heard, &AtomicBool::new(false), Duration::from_secs(8)).expect("it ended");
        assert!(ended.0 == End::Done && ended.1.as_deref().is_some_and(|why| why.contains("it ran")), "{ended:?}");
    }

    /// Nor does its end, or the next, wait for that answer.
    #[test]
    fn one_whose_answer_never_comes_ends() {
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir("service-stuck-ends");
        let (told, asked) = channel();
        let never = move |_: &Ask| {
            told.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(300));
            None
        };
        let quits = Arc::new(AtomicBool::new(false));
        let (quit, kept) = (quits.clone(), Arc::new(Mutex::new(Answers::kept_in(dir.to_path_buf()))));
        let run = text(&format!("{ASKS}\nawait late;"));
        let runs = std::thread::spawn(move || once(&bun, &run, "push", (kept, never, || true), &quit));
        asked.recv_timeout(Duration::from_secs(20)).expect("it asked");
        quits.store(true, Relaxed);
        until("it ended", || runs.is_finished().then_some(()));
        assert_eq!(runs.join().unwrap(), None);
    }

    /// Through the pipe and back: all, then what changed, with another call asked while it waits.
    #[test]
    fn one_that_follows_is_told_what_is_new() {
        let Ok(bun) = bun() else { return };
        let dir = Scratch::dir("service-follows");
        let (mut follows, mut m) = (crate::follows::Follows::default(), ottospace_core::model::Model::default());
        let kept = Answers { follows: Some(follows.asks()), ..Answers::kept_in(dir.to_path_buf()) };
        let said = dir.join("said");
        let run = format!(
            "const {{ events }} = await import(\"taloplex\");\nconst {{ appendFileSync }} = await import(\"node:fs\");\n\
             const say = (what) => appendFileSync(\"{}\", `${{what}}\\n`);\nlet n = 0;\n\
             for await (const batch of events.follow({{ tasks: \"open\" }})) {{\n  \
             const tasks = batch.find((event) => event.list === \"tasks\");\n  \
             say(`${{batch.length}} ${{tasks.rows.map((task) => task.title)}}`);\n  \
             if (!n++) setTimeout(async () => {{ await store.set(\"n\", 1); say(\"kept\"); }}, 1);\n  else break;\n}}\n\
             for await (const batch of events.follow()) {{ say(`anew ${{batch.length}}`); break; }}\n\
             for (let round = 0; round < 3; round++) {{\n  \
             const four = [1, 2, 3, 4].map(() => events.follow());\n  \
             await Promise.all(four.map((one) => one.next()));\n  \
             const late = four.map((one) => one.next());\n  await Bun.sleep(20);\n  \
             await Promise.all(four.map((one) => one.return()));\n  \
             say((await Promise.all(late)).every((one) => one.done));\n}}\nawait new Promise(() => {{}});",
            said.display()
        );
        let quits = Arc::new(AtomicBool::new(false));
        let (quit, run) = (quits.clone(), text(&run));
        let runs = std::thread::spawn(move || {
            once(&bun, &run, "push", (Arc::new(Mutex::new(kept)), |_: &Ask| None, || true), &quit)
        });
        let mut heard = |m: &ottospace_core::model::Model, lines: usize| {
            until("it said", || {
                // As replaced since the service started.
                follows.step(m, || Box::new(|| "s3cret".into()), Instant::now());
                let said = std::fs::read_to_string(&said).unwrap_or_default();
                (said.lines().count() == lines).then_some(said)
            })
        };
        assert_eq!(heard(&m, 2), "5 \nkept\n", "the store answers while it waits for what is new");
        m.tasks.add("Made up s3cret".into(), 1, ottospace_core::tasks::State::Captured);
        assert_eq!(heard(&m, 4), "5 \nkept\n2 Made up [hidden]\nanew 5\n", "the list, and its conversation");
        let all = heard(&m, 7);
        assert!(all.ends_with("true\ntrue\ntrue\n"), "one that waits ends at once, and its place is free: {all}");
        quits.store(true, Relaxed);
        assert_eq!(runs.join().unwrap(), None);
    }

    /// Deleted as it started: nothing of it runs until it is back.
    #[test]
    fn one_whose_file_went_does_not_begin() {
        let dir = Scratch::dir("service-went");
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (asks, asked) = channel();
        let back = Arc::new(AtomicBool::new(false));
        let there = {
            let back = back.clone();
            move || back.load(Relaxed)
        };
        let kept = Mutex::new(Answers::kept_in(dir.to_path_buf()));
        std::thread::spawn(move || answer(&ours, &asked, &kept, (|_: &Ask| None, there), || false));
        asks.send(Turn::Begin).unwrap();
        theirs.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let mut said = BufReader::new(theirs);
        assert!(said.read_line(&mut String::new()).is_err(), "not yet");
        back.store(true, Relaxed);
        said.get_ref().set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut line = String::new();
        assert!(said.read_line(&mut line).is_ok() && line.contains("value"), "{line}");
    }

    /// Off: what it asked before and waited its turn is neither kept nor told.
    #[test]
    fn what_it_asked_before_it_was_off_is_not_kept() {
        let dir = Scratch::dir("service-off");
        let kept = Answers::kept_in(dir.to_path_buf());
        let set = || ask(r#"{"op":"set","key":"n","value":"1"}"#);
        assert!(set().is_ok(), "{:?}", set());
        assert_eq!(kept.answer(set(), false, &|| true), json!({ "code": "unavailable" }));
        assert!(std::fs::read_dir(&*dir).unwrap().next().is_none(), "nothing was written");
        assert_eq!(kept.answer(set(), false, &|| false)["code"], Value::Null);
    }

    /// Two at once, one with its port in a program it started: the two after them start once all of that is gone.
    #[test]
    fn two_saved_anew_wait_for_what_both_started() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-two");
        let port = || std::net::TcpListener::bind(("127.0.0.1", 0)).and_then(|one| one.local_addr()).unwrap().port();
        let (a, b) = (port(), port());
        let serve =
            |port: u16| format!("Bun.serve({{ hostname: '127.0.0.1', port: {port}, fetch: () => new Response() }})");
        let here = format!("{};\nawait new Promise(() => {{}});", serve(a));
        // Its child fails to start where the port is taken, and the service then throws.
        let child = format!(
            "const child = Bun.spawn([process.execPath, \"-e\", \"{}\"]);\nthrow new Error(`child ${{await child.exited}}`);",
            serve(b)
        );
        let up = |port: u16| std::net::TcpStream::connect(("127.0.0.1", port)).ok().map(drop);
        let first = [kept(&dir, &text(&here)), kept(&dir, &text(&child))];
        [a, b].iter().for_each(|port| until("the first are up", || up(*port)));
        let before: Vec<Over> = first.into_iter().map(|(service, _)| service.end()).collect();
        let next = [&here, &child].map(|run| kept_after(&dir, &text(run), before.clone()));
        until("the first have ended", || before.iter().all(|over| over.load(Relaxed)).then_some(()));
        [a, b].iter().for_each(|port| until("the next are up", || up(*port)));
        for (service, ends) in next {
            assert!(ends.try_recv().is_err(), "its port was free at once");
            over(service);
        }
    }

    #[test]
    fn one_that_is_silent_too_long_froze() {
        let mut command = Command::new("/bin/sleep");
        command.arg("300");
        let (group, (_tell, heard)) = (Group::start(command).unwrap(), channel());
        let ended = watch(&group, &heard, &AtomicBool::new(false), Duration::from_millis(200));
        assert_eq!(ended, Some((End::Crashed, Some("it gave no answer in 30 seconds".into()))));
    }

    #[test]
    fn it_may_write_and_open_nothing() {
        if bun().is_err() {
            return;
        }
        let dir = Scratch::dir("service-acts");
        let run = "const code = (ask) => ask.then(() => \"went\", (failure) => failure.code);\n\
                   const { files, open } = await import(\"taloplex\");\n\
                   throw new Error(`${await code(files.write(\"/tmp/a\", \"x\", { was: null, in: \"/tmp\" }))} ${await code(open.file(\"/tmp/a\"))}`);";
        let (service, ends) = kept(&dir, &text(run));
        let (last, _) = ends.recv_timeout(Duration::from_secs(20)).expect("it ended");
        assert!(last.failed.as_deref().is_some_and(|why| why.ends_with("unavailable unavailable")), "{last:?}");
        over(service);
    }
}
