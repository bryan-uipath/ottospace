//! A device's `POST say`, routed on the Mac: the core writes the router's input
//! (`Model::remote_say_input`), the router (the dispatcher's: with tools for a device as strong as the user,
//! else with none; on Claude `claude -p`, `ottospace_agents::say`) answers off the main thread, and the core checks its decision
//! (`remote_say_decide`). The transport then carries it out as the device's own request. In a test
//! run, the stand-in `OTTOSPACE_SAY` names answers, or none. Neither words nor answer are logged.
//!
//! A say with no tools goes to one process kept between says (`Kept`), the
//! dispatcher's model with no tools; one with tools starts its own, to keep its job. Each say a line in,
//! its answer a line out, the says before it still in its context. Started again after
//! `KEPT_SAYS` says, `KEPT_IDLE`, a brief read, or another model, grants or token; a say it fails goes to a
//! router started for it. In a test run its stand-in is `OTTOSPACE_SAY_WARM`.
//!
//! Ask shares that one process: started as ⌘⌘ listens (`Effect::AskWarm`), so the
//! words find it warm. An ask never waits behind a device's say: busy, it starts a router of its
//! own. That one is started with the dispatcher's two look-ups (`ottospace_agents::lookups`), answered by
//! the model on the main thread as they come; a device's, and a router started for one ask, have none.
//! Its key differs from any device's, so one never hears the other's context: a turn from the
//! other side starts it again.
//!
//! On a runner that asks by threads (`RunnerSpec::asked`, `ottospace_agents::thread`) each ask has a new
//! one, a say with no tools too; one it fails may go to a second process of the same kind, never to another
//! runner. A job with tools is a process and thread of its own there (`thread_job`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_agents::lookups;
use ottospace_agents::thread::{self, Step, Threads};
use ottospace_core::dispatch::{Looks, Sought, Want};
use ottospace_core::model::remote_say;
use ottospace_core::{Action, Origin};
use ottospace_remote::server::{Ask, Call, ROUTE_TIMEOUT, Reply};
use serde_json::json;

use crate::Workspace;
use crate::child::Lined;
use crate::dictate_card::{Fresh, Job, answer, dispatcher_answer, in_folder, one_shot_answer, stand_in_answer};
use ottospace_core::agents::OneShot;

/// A router runs: another `say` is refused at once, never queued.
static ROUTING: AtomicBool = AtomicBool::new(false);

/// Lets the next `say` route once this one's router is done, however it ends.
struct Routing;

impl Drop for Routing {
    fn drop(&mut self) {
        ROUTING.store(false, SeqCst);
    }
}

/// The most says one kept router answers: its context grows with each.
const KEPT_SAYS: u32 = 20;
/// A kept router nobody asked for this long is ended.
const KEPT_IDLE: Duration = Duration::from_secs(600);

/// Counts each time the kept router was unwanted (`sweep`): one started before is never kept on.
static UNWANTED: AtomicU64 = AtomicU64::new(0);

/// Counts the listener's stops (`sweep`): a device's router started under an earlier listener, its
/// context that listener's, is never kept on (its key names the count).
static LISTENER_STOPS: AtomicU64 = AtomicU64::new(0);
/// The listener ran at the last `sweep`.
static LISTENING: AtomicBool = AtomicBool::new(false);

/// A router run with no settings files failed other than by time (a login or provider set in the
/// user's settings): routers start under the user's settings from then on.
static BARE_FAILED: AtomicBool = AtomicBool::new(false);

/// An error that is only the deadline: no sign the settings were wanted.
fn timed_out(why: &str) -> bool {
    why.contains("took too long")
}

/// The kept router: its process (a group of its own), and what it was started for.
struct Kept {
    router: Lined,
    /// Its asks, where they are threads of their own (`RunnerSpec::asked`); else print mode's lines.
    threads: Option<Threads>,
    unwanted: u64,
    /// The model, the grants and the token it was started under: another, and its context
    /// (titles, conversation rows) is no longer this device's to hear from.
    key: String,
    says: u32,
    /// What it looked up: in its context as its says are.
    looks: u32,
    /// A brief's words are in its context, read by it or in an answer it was told (`Context::read`): not kept,
    /// or a plain ask after it could be steered by them.
    read: bool,
    asked: Instant,
    /// Run with no settings files (`BARE_FAILED`).
    bare: bool,
    /// The empty folder it runs from, removed after it ends (`Drop` runs before the fields').
    _folder: Option<Fresh>,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

impl Kept {
    /// Run by the dispatcher `by` (`Model::dispatcher`), as a say's router started for it is.
    fn start(key: &str, by: &OneShot) -> Result<Kept, String> {
        let unwanted = UNWANTED.load(SeqCst);
        let (asks, bare) = (key.ends_with(ASK), !BARE_FAILED.load(SeqCst));
        let (argv, threads, opening) = if threaded(by) {
            let (argv, threads, opening) = thread::asked(&by.model, by.effort.as_deref(), asks);
            (argv, Some(threads), opening)
        } else {
            let start = if asks { ottospace_agents::say::asked } else { ottospace_agents::say::kept };
            (start(&by.model, bare).ok_or("the dispatcher's model is no model")?, None, Vec::new())
        };
        let (command, folder) = if std::env::var_os("OTTOSPACE_E2E").is_some() {
            let stand_in = std::env::var("OTTOSPACE_SAY_WARM").map_err(|_| "no kept router in a test run")?;
            (crate::task_names::stand_in_for(stand_in, by), None)
        } else {
            let empty = Fresh::new("ottospace-say")?;
            (in_folder(&argv, "ottospace-say", &empty.0)?, Some(empty))
        };
        // The server's own lines are answered as they come: its start is not held up until an ask.
        let bare = bare && threads.is_none();
        Kept::run(command, threads, opening, folder, key, bare, unwanted)
    }

    fn run(
        command: std::process::Command,
        threads: Option<Threads>,
        opening: Vec<String>,
        folder: Option<Fresh>,
        key: &str,
        bare: bool,
        unwanted: u64,
    ) -> Result<Kept, String> {
        let router = Lined::start_answering(command, |line| match lookups::heard(line) {
            Some(lookups::Heard::Reply(reply)) => Some(reply),
            _ => None,
        });
        let router = router.map_err(|why| format!("the router did not start: {why}"))?;
        for line in opening {
            router.asks.send(line).map_err(|_| "the router ended")?;
        }
        let (key, asked) = (key.into(), Instant::now());
        Ok(Kept { router, threads, unwanted, key, says: 0, looks: 0, read: false, asked, bare, _folder: folder })
    }

    /// A job's last words with Codex (`Threads::close`): done. Waits, `CLOSES` at most: off the main thread.
    fn close(&mut self, kept: bool) -> bool {
        let until = Instant::now() + CLOSES;
        let Some(threads) = &mut self.threads else { return true };
        let last = threads.close(kept);
        let mut done = last.is_empty();
        for line in last {
            let _ = self.router.asks.send(line);
        }
        while !done && Instant::now() < until {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(line) = self.router.lines.recv_timeout(left) else { break };
            if let Some(closed) = threads.closed(&line) {
                done = closed;
                break;
            }
        }
        if !done {
            crate::event_log::event("dispatcher_job_not_closed", json!({ "kept": kept }));
        }
        done
    }

    /// Still the router for `key`: alive, not full, not idle too long.
    fn fits(&self, key: &str) -> bool {
        let wanted = self.unwanted == UNWANTED.load(SeqCst) && self.key == key;
        self.router.alive() && wanted && self.says + self.looks < KEPT_SAYS && self.asked.elapsed() < KEPT_IDLE
    }

    /// Its answer to `input`, by `gives_up`. `look` answers what it looks up on the way.
    fn ask(&mut self, input: &str, gives_up: Instant, look: LookUp) -> Result<String, String> {
        let turn = match &mut self.threads {
            Some(threads) => threads.ask(input),
            None => Some(ottospace_agents::say::turn(input)),
        };
        if let Some(turn) = turn {
            self.router.asks.send(turn).map_err(|_| "the router ended")?;
        }
        loop {
            // Checked each line: a router that writes without end still gives up on time.
            if Instant::now() >= gives_up {
                return Err("the router took too long".into());
            }
            let left = gives_up.saturating_duration_since(Instant::now());
            let line = self.router.lines.recv_timeout(left).map_err(|why| match why {
                std::sync::mpsc::RecvTimeoutError::Timeout => "the router took too long",
                std::sync::mpsc::RecvTimeoutError::Disconnected => {
                    self.threads.as_ref().map_or("the router ended", Threads::ended)
                }
            })?;
            let step = match &mut self.threads {
                Some(threads) => threads.heard(&line),
                None => match (lookups::heard(&line), ottospace_agents::say::answered(&line)) {
                    (Some(lookups::Heard::Look(call)), _) => Step::Look(call),
                    (_, Some(answer)) => Step::Answered(answer),
                    _ => Step::Nothing,
                },
            };
            match step {
                Step::Nothing => {}
                Step::Send(line) => self.router.asks.send(line).map_err(|_| "the router ended")?,
                Step::Look(call) => {
                    self.looks += 1;
                    let brief = matches!(call.want, Some(Want::Brief { .. }));
                    let said = look(call.want);
                    self.read |= brief && said.is_ok();
                    if gives_up <= Instant::now() {
                        return Err("the router took too long".into());
                    }
                    self.router.asks.send(lookups::told(&call, &said)).map_err(|_| "the router ended")?;
                }
                Step::Answered(answer) => {
                    (self.says, self.asked) = (self.says + 1, Instant::now());
                    // The next ask's thread, open before its words come.
                    if let (Ok(_), Some(line)) = (&answer, self.threads.as_mut().and_then(Threads::ahead)) {
                        let _ = self.router.asks.send(line);
                    }
                    return answer;
                }
            }
        }
    }
}

/// The longest a job's end is waited for.
const CLOSES: Duration = Duration::from_secs(5);

/// No look-up: a router with none, and a job, which has tools of its own.
fn no_look(_: Option<Want>) -> Result<String, String> {
    Err(lookups::REFUSED.into())
}

/// A dispatcher job on a runner that asks by threads: `by`'s app server in the job's folder, held to its
/// floor (`thread::job`), told `system` and `input`; its answer, and its job when it called a tool. `keep`:
/// false for words kept nowhere (a pass in them): no session is written. It answers by `until`, or `CLOSES`
/// later when filed. In a test run `stand_in` is it.
pub(crate) fn thread_job(
    by: &OneShot,
    system: &str,
    input: &str,
    name: &str,
    stand_in: &str,
    keep: bool,
    until: Instant,
) -> Result<(String, Option<Job>), String> {
    let mut job = Job::new(by.runner).ok_or("no folder of its own for the job")?;
    let start = |folder: &std::path::Path| {
        let cwd = folder.to_str().ok_or("the job's folder has no plain name")?;
        let (argv, threads, opening) = thread::job(&by.model, by.effort.as_deref(), cwd, system, keep);
        let command = if std::env::var_os("OTTOSPACE_E2E").is_some() {
            let program = std::env::var(stand_in).map_err(|_| "no dispatcher in a test run")?;
            crate::task_names::stand_in_for(program, by)
        } else {
            in_folder(&argv, name, folder)?
        };
        Kept::run(command, Some(threads), opening, None, "", false, 0)
    };
    let mut router = match start(&job.folder) {
        Ok(router) => router,
        Err(why) => {
            job.dropped();
            return Err(why);
        }
    };
    let answer = router.ask(input, until, &mut no_look);
    let session = router.threads.as_ref().and_then(Threads::session).map(String::from).filter(|_| answer.is_ok());
    // Filed only once it can be gone on with.
    let session = session.filter(|_| router.close(true));
    let gone = session.is_none().then(|| job.folder.clone());
    // The rest holds no answer up.
    std::thread::spawn(move || {
        if gone.is_some() {
            router.close(false);
        }
        // Codex ends a job's commands, in groups of their own, just after it says it did.
        std::thread::sleep(Duration::from_millis(300));
        drop(router);
        gone.map(std::fs::remove_dir_all)
    });
    let answer = answer.map_err(|why| match timed_out(&why) {
        true => "the agent CLI took too long".into(),
        false => why,
    })?;
    let filed = session.map(|session| {
        job.session = session;
        job
    });
    Ok((answer, filed))
}

/// `by` answers each ask in a thread of its own.
pub(crate) fn threaded(by: &OneShot) -> bool {
    by.runner.spec().asked.is_some()
}

/// Answers one look-up of a kept router's (`Want` none: refused).
type LookUp<'a> = &'a mut dyn FnMut(Option<Want>) -> Result<String, String>;

/// How often an ask under way is looked at for a look-up.
const LOOKED: Duration = Duration::from_millis(20);

/// From an ask under way to the main thread.
enum Asks {
    /// One look-up, and where its answer goes.
    Want(Want, std::sync::mpsc::Sender<(Sought, Result<String, String>)>),
    /// All it looked up so far, for the card.
    Seen(Looks),
}

/// Ask's `LookUp`: the model asked on the main thread (`asks`), each kept in `looks` with its time.
fn look_up(
    looks: &mut Looks,
    started: Instant,
    asks: &std::sync::mpsc::Sender<Asks>,
    want: Option<Want>,
    gives_up: Instant,
) -> Result<String, String> {
    if let Some(why) = looks.full() {
        return Err(why);
    }
    let refused = || (Sought::Refused { why: String::new() }, Err(lookups::REFUSED.to_string()));
    let (sought, said) = want.map_or_else(refused, |want| {
        let (reply, answered) = std::sync::mpsc::channel();
        let _ = asks.send(Asks::Want(want, reply));
        let left = gives_up.saturating_duration_since(Instant::now());
        let late = "Taloplex did not answer in time".to_string();
        answered.recv_timeout(left).unwrap_or_else(|_| (Sought::Refused { why: late.clone() }, Err(late)))
    });
    let text = said.as_ref().unwrap_or_else(|why| why);
    looks.add(sought, started.elapsed().as_millis() as u64, text);
    let _ = asks.send(Asks::Seen(looks.clone()));
    said
}

/// How long an ask waits for the kept router: a start under way (`warm`) takes less, a say more.
const BUSY: Duration = Duration::from_millis(500);
const IS_BUSY: &str = "the kept router is busy";

/// The end of Ask's key for the kept router: the user's, never a device's (its grants and token are in its).
const ASK: &str = " ask";

fn ask_key(by: &Result<OneShot, String>) -> String {
    format!("{by:?}{ASK}")
}

/// The kept router's answer to `input` by `until`, one started if none fits `key`. A failure ends
/// it, and so does a brief's words in `input` (`read`). With it, how many asks before this one its context has. `wait`: for a turn before it, up to `until` (a device's); else for a start under way alone
/// (`BUSY`), never a say (an ask's).
fn route_kept(
    input: &str,
    key: &str,
    by: &Result<OneShot, String>,
    until: Instant,
    wait: bool,
    read: bool,
    look: LookUp,
) -> Result<(String, u32), String> {
    let by = by.as_ref().map_err(Clone::clone)?;
    let waits = if wait { until } else { Instant::now() + BUSY };
    let mut kept = loop {
        match KEPT.try_lock() {
            Ok(kept) => break kept,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
            Err(_) if Instant::now() < waits => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return Err(IS_BUSY.into()),
        }
    };
    // Its time gone while it waited: nothing started for an answer nobody waits for.
    if Instant::now() >= until {
        return Err("no time left for the kept router".into());
    }
    let mut router = match kept.take().map(|router| (router.fits(key), router)) {
        Some((true, router)) => router,
        _ => Kept::start(key, by)?,
    };
    // A thread of its own has none before it.
    let earlier = if router.threads.is_some() { 0 } else { router.says };
    router.read |= read;
    let answer = router.ask(input, until, look);
    if let Err(why) = &answer
        && router.bare
        && !timed_out(why)
    {
        BARE_FAILED.store(true, SeqCst);
    }
    // A brief's words in its one conversation could steer the next ask; a thread of its own holds one ask's alone.
    // Unwanted meanwhile (the flag or the listener went): ended, its context with it.
    if answer.is_ok() && (router.threads.is_some() || !router.read) && router.unwanted == UNWANTED.load(SeqCst) {
        *kept = Some(router);
    }
    answer.map(|answer| (answer, earlier))
}

/// Ask is open or listens: the kept router for its key started now, unless one fits or a say has it.
fn warm(key: &str, by: &Result<OneShot, String>) {
    let Ok(by) = by else { return };
    let Ok(mut kept) = KEPT.try_lock() else { return };
    if !kept.as_ref().is_some_and(|router| router.fits(key)) {
        *kept = None;
        *kept = Kept::start(key, by).ok();
    }
}

/// Ask's one-shot router: no settings read (seconds faster), then, if that failed but for time,
/// under the user's settings (a login or provider set there), as `route` asks.
fn route_ask(input: &str, by: Result<OneShot, String>) -> Result<String, String> {
    let bare = by.as_ref().ok().filter(|_| std::env::var_os("OTTOSPACE_E2E").is_none() && !BARE_FAILED.load(SeqCst));
    let bare = bare.and_then(|by| ottospace_agents::translate::bare(&by.model, ottospace_agents::say::SYSTEM));
    match bare.map(|argv| one_shot_answer(argv, input, "ottospace-say")) {
        Some(Ok(answer)) => Ok(answer),
        Some(Err(why)) if timed_out(&why) => Err(why),
        failed => {
            if failed.is_some() {
                BARE_FAILED.store(true, SeqCst);
            }
            route(input, by, None, false, false, Instant::now() + crate::dictate_card::TIMEOUT)
                .map(|(answer, _)| answer)
        }
    }
}

/// Ends the kept router at quit: its process and folder do not outlive the app.
pub(super) fn quit() {
    sweep(false, false);
}

/// Ends the kept router when it is no longer wanted (`on`: false at quit) or
/// idle; a device's, once no listener runs (`devices`): its context is no one's to hear again.
pub(super) fn sweep(on: bool, devices: bool) {
    if LISTENING.swap(devices, SeqCst) && !devices {
        LISTENER_STOPS.fetch_add(1, SeqCst);
    }
    // One at work now is not kept on either (`route_kept`).
    if !on {
        UNWANTED.fetch_add(1, SeqCst);
    }
    let gone = |router: &Kept| !on || router.asked.elapsed() >= KEPT_IDLE || (!devices && !router.key.ends_with(ASK));
    if let Ok(mut kept) = KEPT.try_lock()
        && kept.as_ref().is_some_and(gone)
    {
        *kept = None;
    }
}

/// The router's raw answer to `input`, from the dispatcher `by` in `mode` (`--permission-mode`).
/// Waits: off the main thread.
/// `tools`: held by the user's rules (`as_a_task`) or a floor (`thread_job`), else none (`no_tools`).
/// With tools, its job too when one ran (`dispatcher_answer`). `keep` as `thread_job`'s.
fn route(
    input: &str,
    by: Result<OneShot, String>,
    mode: Option<&str>,
    tools: bool,
    keep: bool,
    gives_up: Instant,
) -> Result<(String, Option<Job>), String> {
    let by = by?;
    if threaded(&by) {
        let until = Instant::now() + crate::dictate_card::TIMEOUT;
        // Its end and its answer's way are waited for too, before the asker stops waiting.
        let until = gives_up.checked_sub(CLOSES).map_or(until, |last| until.min(last));
        if tools {
            let system = ottospace_agents::say::SYSTEM;
            return thread_job(&by, system, input, "ottospace-say", "OTTOSPACE_SAY", keep, until);
        }
        return Kept::start("", &by)?.ask(input, until, &mut no_look).map(|answer| (answer, None));
    }
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_SAY").map_err(|_| "no router in a test run")?;
        let command = crate::task_names::stand_in_for(stand_in, &by);
        return if tools { stand_in_answer(command, input) } else { answer(command, input).map(|out| (out, None)) };
    }
    let system = ottospace_agents::say::SYSTEM;
    match tools {
        true => {
            let argv = ottospace_agents::translate::as_a_task(&by.model, system, mode);
            dispatcher_answer(argv.ok_or("the dispatcher's model is no model")?, input, "ottospace-say")
        }
        false => {
            let argv = ottospace_agents::translate::no_tools(&by.model, system);
            one_shot_answer(argv.ok_or("the dispatcher's model is no model")?, input, "ottospace-say")
                .map(|out| (out, None))
        }
    }
}

/// `reply` with the words beside it, so the device keeps them: added before the gate, never after.
fn with_words(mut reply: Reply, words: &str) -> Reply {
    if let Reply::Json(_, body) = &mut reply {
        body["text"] = words.into();
    }
    reply
}

impl Workspace {
    /// Ask's words for the dispatcher (`Effect::AskDispatch`): the router, with no tools (the core
    /// carries out its checked decision), answers off the main thread as `AskBarRouted`. Never
    /// `ROUTING`'s: an ask never makes a device's say busy.
    pub(crate) fn ask_dispatch(
        &mut self,
        id: u64,
        words: &str,
        context: &remote_say::Context,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // A repository cloned since the last scan is a candidate, as a device's say reads them.
        self.model.update(Action::SetRepos { repos: crate::repos::scan() }.sent_by(Origin::System));
        // How busy this Mac is: told to the router, and what may send the task to a worker with room.
        // With the settings it may change, as the file has them now.
        let settings = ottospace_core::model::ask_here::known(&crate::config::settings_text().unwrap_or_default());
        let load = Action::HereLoad { cpu: self.status_usage.cpu, memory: self.status_usage.memory, settings };
        self.model.update(load.sent_by(Origin::System));
        let clean = |row: &str| crate::pass::hide(row).into_owned();
        let mut input = self.model.remote_say_input(words, context, ottospace_core::model::ask_bar::USER, &clean);
        // The tasks the words are about, looked for first: every router that may answer gets them.
        let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
        let fence = crate::collect::new_word();
        let found = self.model.ask_search(words, context, fence.as_deref(), &|text| super::hidden(text, token));
        input.push_str(&found.text);
        let mut looks = found.looks;
        if !looks.found.is_empty() {
            self.model.update(Action::AskBarLooked { id, looks: looks.clone() }.sent_by(Origin::System));
        }
        let by = self.model.dispatcher(false);
        // A brief among them is a brief read.
        let (warm, read) = (ask_key(&by), context.read || looks.read_brief());
        let (asks, asked) = std::sync::mpsc::channel::<Asks>();
        cx.spawn_in(window, async move |this, cx| {
            let routed = cx.background_executor().spawn(async move {
                let started = Instant::now();
                let until = started + crate::dictate_card::TIMEOUT;
                // The kept router; busy with a say, or failed but for time, one started for this ask.
                let (answer, how, earlier) = match route_kept(&input, &warm, &by, until, false, read, &mut |want| {
                    look_up(&mut looks, started, &asks, want, until)
                }) {
                    Ok((answer, earlier)) => (Ok(answer), "kept", earlier),
                    // Its whole time gone: no time for another.
                    Err(why) if timed_out(&why) => (Err(why), "kept", 0),
                    // Codex left its two look-ups, or made some (a second would have its own eight): the ask's end.
                    Err(why)
                        if why == thread::NOT_HELD || !looks.list.is_empty() && by.as_ref().is_ok_and(threaded) =>
                    {
                        (Err(why), "kept", 0)
                    }
                    Err(first) => {
                        // The one that answers saw none of them, but what was found is in its ask.
                        looks.over = 0;
                        if !std::mem::take(&mut looks.list).is_empty() {
                            let _ = asks.send(Asks::Seen(looks.clone()));
                        }
                        let answer = match by {
                            // The same runner again, its look-ups too: never another's one-shot.
                            Ok(by) if threaded(&by) => Kept::start(&warm, &by).and_then(|mut router| {
                                let look = &mut |want| look_up(&mut looks, started, &asks, want, until);
                                // Out of time: why the first failed says more.
                                router.ask(&input, until, look).map_err(|why| {
                                    match timed_out(&why) && first != IS_BUSY {
                                        true => first,
                                        false => why,
                                    }
                                })
                            }),
                            by => route_ask(&input, by),
                        };
                        (answer, "one_shot", 0)
                    }
                };
                let ms = started.elapsed().as_millis() as u64;
                let log = json!({ "ms": ms, "router": how, "ok": answer.is_ok(), "looks": looks.list.len(), "found": looks.found.len() });
                crate::event_log::event("ask_routed", log);
                (answer, ottospace_core::dispatch::Given { text: input, earlier, looks, ms })
            });
            // Beside it, so an answer waits for no timer; ends as the router's end of the channel goes.
            let looks = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    loop {
                        match asked.try_recv() {
                            Ok(Asks::Want(want, reply)) => {
                                let fence = crate::collect::new_word();
                                let said = this.read_with(cx, |this, _| {
                                    let token =
                                        this.remote.running.as_ref().map_or("", |running| running.token.as_str());
                                    this.model.look_up(want, fence.as_deref(), &|text| super::hidden(text, token))
                                });
                                let Ok(said) = said else { break };
                                let _ = reply.send(said);
                            }
                            // On the card as it happens.
                            Ok(Asks::Seen(looks)) => {
                                let _ = this.update_in(cx, |this, window, cx| {
                                    this.dispatch(Action::AskBarLooked { id, looks }, Origin::System, window, cx);
                                    cx.notify();
                                });
                            }
                            Err(TryRecvError::Empty) => cx.background_executor().timer(LOOKED).await,
                            Err(TryRecvError::Disconnected) => break,
                        }
                    }
                }
            });
            let (answer, given) = routed.await;
            drop(looks);
            let _ = this.update_in(cx, |this, window, cx| {
                // What runs now: one that does comes forward with no yes.
                this.tell_installed();
                this.dispatch(Action::AskBarRouted { id, answer, given }, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::AskWarm`: the kept router started off the main thread, for the words to come.
    pub(crate) fn ask_warm(&self, cx: &mut Context<Self>) {
        let by = self.model.dispatcher(false);
        cx.background_executor().spawn(async move { warm(&ask_key(&by), &by) }).detach();
    }

    /// `Ask::Say`: the router asked off the main thread; its checked decision is the reply.
    pub(super) fn remote_say(&mut self, call: Call, window: &Window, cx: &mut Context<Self>) {
        let grants = self.remote.grants();
        if !grants.answer && !grants.start {
            return self.remote.answer(&call.reply, Reply::Json(403, json!({ "error": "this device may not say" })));
        }
        if ROUTING.compare_exchange(false, true, SeqCst, SeqCst).is_err() {
            let busy = json!({ "error": "the router is busy with another say: send it again" });
            // A clip's words are kept: heard once, said again without it.
            let words = if let Ask::Say { text, .. } = &call.ask { text.as_str() } else { "" };
            return self.remote.answer(&call.reply, with_words(Reply::Json(503, busy), words));
        }
        let routing = Routing;
        // The device stops waiting then; a router started later would answer no one.
        let gives_up = Instant::now() + ROUTE_TIMEOUT.saturating_sub(call.age());
        let Ask::Say { text, context, propose } = call.ask else { return };
        let context = remote_say::Context {
            task: context.task,
            pane: context.pane,
            repo: context.repo,
            changes: None,
            note: context.note,
            machines: false,
            before: None,
            read: false,
        };
        // A repository cloned since the last scan is a candidate, as `remote_file` reads them.
        self.model.update(Action::SetRepos { repos: crate::repos::scan() }.sent_by(Origin::System));
        let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
        let input = self.model.remote_say_input(&text, &context, grants, &|row| super::hidden(row, token));
        let said = format!("{text}\n{}", context.note.as_deref().unwrap_or_default());
        // The titles it is given too: a pass in one is in the session as well.
        let keep = [&said, &input].iter().all(|text| super::hidden(text, token) == **text);
        let reply = call.reply;
        let (by, mode) = (self.model.dispatcher(false), self.model.dispatcher_mode().flag());
        // The kept router's key: what its context was gathered under, and which listener's.
        let warm = format!("{by:?} {grants:?} {token} {}", LISTENER_STOPS.load(SeqCst));
        // Tools only for a device as strong as the user (it may start and steer agents), and never
        // for a preview: a proposal acts on nothing.
        let tools = grants.control && grants.start && !propose;
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move {
                    let _routing = routing;
                    if Instant::now() >= gives_up {
                        return Err("the device stopped waiting".into());
                    }
                    // A say with no tools goes to the kept router; one it fails, to one started for it.
                    // What a router started for the say needs is left over: one this fails still answers in time.
                    let until =
                        gives_up.checked_sub(crate::dictate_card::TIMEOUT).filter(|until| *until > Instant::now());
                    let kept = (!tools).then(|| {
                        let until = until.ok_or("no time left for the kept router")?;
                        // Started with no look-up: none is given.
                        route_kept(&input, &warm, &by, until, true, false, &mut no_look)
                    });
                    match kept {
                        Some(Ok((answer, _))) => Ok((answer, None)),
                        Some(Err(_)) if Instant::now() >= gives_up => Err("the device stopped waiting".into()),
                        // A Codex that broke its limits is not asked again.
                        Some(Err(why)) if why == thread::NOT_HELD => Err(why),
                        _ => route(&input, by, mode, tools, keep, gives_up),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (answer, job) = match answer {
                    Ok((answer, job)) => (Ok(answer), job),
                    Err(why) => (Err(why), None),
                };
                // Words or a note holding the device's pass are kept nowhere: neither title nor session.
                let token = this.remote.running.as_ref().map_or("", |running| running.token.as_str());
                match job {
                    Some(job) if super::hidden(&said, token) != said => job.dropped(),
                    Some(job) => drop(this.dispatch(job.filed(&text), Origin::System, window, cx)),
                    None => {}
                }
                // Through the replies' one gate: the words may hold a live pass.
                let routed = this.remote_routed(answer, &text, &context, propose);
                this.remote.answer(&reply, with_words(routed, &text));
            });
        })
        .detach();
    }

    /// The router's answer checked against the model as it is now: `{"decision", "line", "apply"}`,
    /// or 403 with the decision when the device may not carry it out, or 503 when the router failed.
    fn remote_routed(
        &self,
        answer: Result<String, String>,
        words: &str,
        context: &remote_say::Context,
        propose: bool,
    ) -> Reply {
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => return Reply::Json(503, json!({ "error": format!("the router: {why}") })),
        };
        let (decision, apply) = self.model.remote_say_decide(&answer, words, context, self.remote.grants());
        let mut show = self.model.remote_say_shown(&decision, self.remote.grants());
        // A pass in the words is hidden by the gate: a request with `[hidden]` in it is none to send.
        let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
        let body = show.body.as_ref().map(|body| body.to_string());
        if body.is_some_and(|body| super::hidden(&body, token) != body) {
            (show.route, show.body) = (None, None);
        }
        if !propose && apply && !decision.allowed(self.remote.grants()) {
            return Reply::Json(
                403,
                json!({ "error": "this device may not do that", "decision": decision, "show": show }),
            );
        }
        Reply::Json(200, json!({ "decision": decision, "line": decision.line(), "apply": apply, "show": show }))
    }
}
