//! A main thread that stops answering. `stall` runs on the main thread's tick, so a main thread
//! held by one long update logs nothing. A thread of its own pings the main run loop
//! (`ottospace_mac::thread::on_main`) and logs `main_stalled` when a ping waits `STALLED`,
//! `main_resumed` when it runs. A ping waiting `SAMPLE_AT` starts `/usr/bin/sample` (function
//! names only), so it sees the stall itself, not its end; kept as `<home>/stall-<secs>.txt` (the
//! newest `KEEP`) only if that wait became a stall, then `stall_sampled`. `sample` takes a while to
//! start, often past the hold: so from `SAMPLE_AT` each look also reads the main thread's stack
//! itself (`Hold`), kept as `<home>/stall-stacks-<ms>-<pid>.txt` if it stalled. Each hour, `main_waits`
//! counts the pings that waited past each of `WAITS`: the hitches under a stall. It looks every
//! `FAST` while the window shows (`shown`), every `SLOW` while it does not: an idle, hidden app
//! wakes its main thread 4 times a second, not 20.

use std::collections::HashMap;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::{config, event_log};

/// How often the watchdog looks while the window shows: a ping's wait is known to this, and a
/// sample starts this soon. `SLOW` while it does not.
const FAST: Duration = Duration::from_millis(50);
const SLOW: Duration = Duration::from_millis(250);
/// A ping waiting this long starts a sample: a stall (most last 0.8 to 1.5 s) is still on.
const SAMPLE_AT: Duration = Duration::from_millis(250);
/// The least time between two samples' starts (`sample` reads the process each millisecond), and
/// after a kept one: a hitch's sample, dropped, never keeps the stall after it from its own.
const SAMPLE_GAP: Duration = Duration::from_secs(2);
const KEPT_GAP: Duration = Duration::from_secs(10);
/// How long a finished sample waits for its ping's end before it is kept anyway (a long hold).
const OUTCOME_WAIT: Duration = Duration::from_secs(10);
/// Stall samples kept, the newest.
const KEEP: usize = 5;
/// Stacks read of one hold: 30 s of looks.
const STACKS: usize = 600;
/// A stall's file is written again each this many looks: one that never ends is force-quit.
const AGAIN: usize = 20;
/// Files of a hold's stacks kept, the newest: hours of a bad spell (tens of KB each).
const KEEP_STACKS: usize = 100;
/// The waits `main_waits` counts past, in ms: a few frames, a felt hitch, a stall.
const WAITS: [u64; 4] = [50, 100, 250, 750];
/// How often `main_waits` is written.
const HOUR: Duration = Duration::from_secs(3600);
/// How often `memory` is written: a leak shows beside what was on show then (`workspace_frames`).
const MEMORY: Duration = Duration::from_secs(300);
/// A ping waiting this long: the main thread is held. Under `stall::STALL`'s 750 ms too: a frame
/// that waits for a drawable (`-[CAMetalLayer nextDrawable]`) gives up after 1 s, then the next waits.
const STALLED: Duration = Duration::from_millis(750);
/// Two looks this far apart: the whole process was held (App Nap, load), not the main thread
/// alone, so that time (past the look's own wait) is not counted.
const LATE: Duration = Duration::from_millis(1250);

/// The window shows (`window_state`'s `visible`): the watchdog looks `FAST`.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// The window shows, or no longer does.
pub(crate) fn shown(on: bool) {
    SHOWN.store(on, Ordering::SeqCst);
}

#[derive(Debug, PartialEq)]
pub(crate) enum Verdict {
    /// Send a ping.
    Ping,
    /// A ping has waited `SAMPLE_AT`: a stall may be starting.
    Sample,
    /// A ping has waited this long: first said.
    Stalled(Duration),
    /// The ping of a stall ran, after this long.
    Resumed(Duration),
}

#[derive(Default)]
pub(crate) struct Watch {
    /// When the waiting ping was sent (moved later by time the process itself was held).
    sent: Option<Instant>,
    said: bool,
    last: Option<Instant>,
    /// A ping has run: the first waits for the app's start, its window and first frame.
    warm: bool,
    /// The waiting ping's `Sample` was said.
    sampled: bool,
    /// Pings sent: the waiting one's number, the one a `Sample` or `Stalled` is of.
    pub(crate) ping: u64,
    /// Each ping's wait since `main_waits` was last written.
    pub(crate) waits: Waits,
}

/// The pings' waits since a time: how many, past each of `WAITS`, the longest.
#[derive(Default)]
pub(crate) struct Waits {
    since: Option<Instant>,
    pings: u64,
    past: [u64; WAITS.len()],
    longest: Duration,
}

impl Waits {
    fn add(&mut self, waited: Duration) {
        self.pings += 1;
        for (n, at) in WAITS.iter().enumerate() {
            if waited >= Duration::from_millis(*at) {
                self.past[n] += 1;
            }
        }
        self.longest = self.longest.max(waited);
    }

    /// An hour on from the first look: its counts, `main_waits`'s fields, and a new hour begins.
    pub(crate) fn hour(&mut self, now: Instant) -> Option<serde_json::Value> {
        let since = *self.since.get_or_insert(now);
        if now - since < HOUR {
            return None;
        }
        let waits = std::mem::replace(self, Waits { since: Some(now), ..Waits::default() });
        let mut fields = json!({ "pings": waits.pings, "max_ms": waits.longest.as_millis() as u64 });
        for (n, at) in WAITS.iter().enumerate() {
            fields[format!("over_{at}")] = json!(waits.past[n]);
        }
        Some(fields)
    }
}

/// A held main thread's stacks: how long its ping had waited, and the code addresses.
type Stacks = Vec<(Duration, Vec<u64>)>;

/// The main thread's stacks while one ping waits.
#[derive(Default)]
struct Hold {
    stacks: Stacks,
    /// Its file, once it is a stall.
    name: Option<String>,
}

/// Each different stack in turn, with when it was seen (`450-700 ms, 6 looks`), then its functions,
/// innermost first. `name`: a function's, by address.
fn stacks_text(stacks: &[(Duration, Vec<u64>)], name: impl Fn(u64) -> String) -> String {
    // Looked up once each: the app's symbols are many, and the stacks mostly the same.
    let mut names: HashMap<u64, String> = HashMap::new();
    let mut named: Vec<(u128, Vec<String>)> = Vec::new();
    for (at, stack) in stacks {
        let mut said: Vec<String> =
            stack.iter().map(|at| names.entry(*at).or_insert_with(|| name(*at)).clone()).collect();
        // A function that called another still has itself in `lr`: not a call of itself.
        said.dedup();
        named.push((at.as_millis(), said));
    }
    let mut text = String::from("The main thread's stacks while it was held, innermost first.\n");
    for same in named.chunk_by(|a, b| a.1 == b.1) {
        let (Some((from, names)), Some((to, _))) = (same.first(), same.last()) else { continue };
        text += &format!("\n{from}-{to} ms, {} looks\n", same.len());
        names.iter().for_each(|name| text += &format!("  {name}\n"));
    }
    text
}

/// Writes a hold's stacks, off the watchdog's thread: a slow disk must not blind it.
fn write_stacks((name, stacks): (String, Stacks)) -> std::io::Result<()> {
    let Some(home) = config::get().home.as_ref() else { return Ok(()) };
    let text = stacks_text(&stacks, ottospace_mac::thread::function_at);
    // In place, not by a draft: a force-quit would leave the draft, which nothing removes.
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create(true).truncate(true).mode(0o600).open(home.join(&name))?.write_all(text.as_bytes())?;
    prune(home, &name, "stall-stacks-", KEEP_STACKS);
    Ok(())
}

impl Watch {
    /// Of the time since the last look, what the process itself was held: `every` was due.
    fn paused(&self, now: Instant, every: Duration) -> Duration {
        let gap = self.last.map_or(Duration::ZERO, |last| now - last);
        if gap >= LATE { gap.saturating_sub(every) } else { Duration::ZERO }
    }

    /// How long the waiting ping has at a look not yet taken (`step`), once past `SAMPLE_AT`.
    fn held(&self, now: Instant, every: Duration) -> Option<Duration> {
        let waited = now.saturating_duration_since(self.sent? + self.paused(now, every));
        (self.warm && waited >= SAMPLE_AT).then_some(waited)
    }

    /// Each look, at `now`, `every` after the last was due; `answered`: when the waiting ping ran,
    /// if it has since the last look.
    pub(crate) fn step(&mut self, now: Instant, answered: Option<Instant>, every: Duration) -> Vec<Verdict> {
        let paused = self.paused(now, every);
        self.last = Some(now);
        if let Some(sent) = self.sent.as_mut() {
            *sent += paused;
        }
        let mut said = Vec::new();
        if let Some(at) = answered {
            let waited = self.sent.take().map_or(Duration::ZERO, |sent| at.saturating_duration_since(sent));
            if self.warm {
                self.waits.add(waited);
            }
            // Ran past `STALLED` between two looks: both said, late.
            if self.warm && !self.said && waited >= STALLED {
                said.push(Verdict::Stalled(waited));
            }
            if self.warm && (self.said || waited >= STALLED) {
                said.push(Verdict::Resumed(waited));
            }
            (self.said, self.warm, self.sampled) = (false, true, false);
        }
        let Some(sent) = self.sent else {
            (self.sent, self.ping) = (Some(now), self.ping + 1);
            said.push(Verdict::Ping);
            return said;
        };
        let waited = now.saturating_duration_since(sent);
        if self.warm && !self.sampled && waited >= SAMPLE_AT {
            self.sampled = true;
            said.push(Verdict::Sample);
        }
        if self.warm && !self.said && waited >= STALLED {
            self.said = true;
            said.push(Verdict::Stalled(waited));
        }
        said
    }
}

/// When the last ping ran, in ns after `BASE`, plus one; 0: not since read.
static ANSWERED: AtomicU64 = AtomicU64::new(0);
static BASE: OnceLock<Instant> = OnceLock::new();

/// Starts the watchdog. Called on the main thread, the one it watches.
pub(crate) fn arm() {
    let base = *BASE.get_or_init(Instant::now);
    let main = ottospace_mac::thread::Watched::this();
    // As `sample`: none in a test run.
    let stacks = std::env::var_os("OTTOSPACE_E2E").is_none() && config::get().home.is_some();
    let spawned = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        // Ahead of a build's threads: it must not wait its turn while it holds the main thread.
        ottospace_mac::thread::user_initiated();
        let (mut watch, mut streak) = (Watch::default(), event_log::Streak::default());
        let mut hold = Hold::default();
        let writer = stacks.then(|| event_log::writer::Writer::start("stall stacks", 8, write_stacks));
        let (gpu, mut weighed) = (metal::Device::system_default(), base);
        // The sampled ping, when its sample started, when the last kept one did.
        let (mut sampled, mut started, mut kept): (Option<u64>, Option<Instant>, Option<Instant>) = (None, None, None);
        loop {
            let every = if SHOWN.load(Ordering::SeqCst) { FAST } else { SLOW };
            std::thread::sleep(every);
            let now = Instant::now();
            let answered = match ANSWERED.swap(0, Ordering::SeqCst) {
                0 => None,
                ns => Some(base + Duration::from_nanos(ns - 1)),
            };
            let mut write = false;
            // Before anything slower. Answered meanwhile, it runs on: nothing is read.
            if stacks
                && answered.is_none()
                && hold.stacks.len() < STACKS
                && let Some(waited) = watch.held(now, every)
            {
                let stack = main.stack(|| ANSWERED.load(Ordering::SeqCst) == 0);
                if !stack.is_empty() {
                    hold.stacks.push((waited, stack));
                    write = hold.stacks.len().is_multiple_of(AGAIN);
                }
            }
            // The ping this look's `Sample`, `Stalled` or answer is of.
            let of = watch.ping;
            let free = !SAMPLING.load(Ordering::SeqCst)
                && started.is_none_or(|at| now - at >= SAMPLE_GAP)
                && kept.is_none_or(|at| now - at >= KEPT_GAP);
            for verdict in watch.step(now, answered, every) {
                match verdict {
                    Verdict::Ping => ottospace_mac::thread::on_main(answer),
                    Verdict::Sample if free && sample(Outcome::Pending) => (sampled, started) = (Some(of), Some(now)),
                    Verdict::Sample => {}
                    Verdict::Stalled(waited) => {
                        hold.name = Some(format!("stall-stacks-{}-{}.txt", crate::now_ms(), std::process::id()));
                        write = true;
                        // Its sample is kept; none yet (a hitch's ran): one now, late.
                        if sampled == Some(of) {
                            OUTCOME.store(Outcome::Stall as u8, Ordering::SeqCst);
                            kept = Some(now);
                        } else if free && sample(Outcome::Stall) {
                            (sampled, started, kept) = (Some(of), Some(now), Some(now));
                        }
                        let Some(n) = streak.stall(now) else { continue };
                        crate::freeze::save(crate::freeze::Why::MainStalled, true);
                        event_log::event("main_stalled", json!({ "ms": waited.as_millis() as u64, "n": n }));
                    }
                    Verdict::Resumed(waited) => {
                        write = true;
                        if let Some(n) = streak.redrawn() {
                            event_log::event("main_resumed", json!({ "ms": waited.as_millis() as u64, "n": n }));
                        }
                    }
                }
            }
            if let (true, Some(writer), Some(name), false) = (write, &writer, &hold.name, hold.stacks.is_empty()) {
                writer.push((name.clone(), hold.stacks.clone()));
            }
            if answered.is_some() {
                hold = Hold::default();
            }
            // The sampled ping ran before it stalled: a hitch, its sample dropped.
            if answered.is_some() && sampled == Some(of) {
                let (pending, passed) = (Outcome::Pending as u8, Outcome::Passed as u8);
                let _ = OUTCOME.compare_exchange(pending, passed, Ordering::SeqCst, Ordering::SeqCst);
            }
            crate::freeze::answer_ask();
            if let Some(fields) = watch.waits.hour(now) {
                event_log::event("main_waits", fields);
            }
            if now - weighed >= MEMORY {
                weighed = now;
                let mb = |bytes: u64| bytes >> 20;
                let gpu_mb = gpu.as_ref().map(|gpu| mb(gpu.current_allocated_size()));
                let footprint_mb = ottospace_mac::process::footprint().map(mb);
                event_log::event("memory", json!({ "footprint_mb": footprint_mb, "gpu_mb": gpu_mb }));
            }
        }
    });
    if spawned.is_err() {
        event_log::event("watchdog_failed", json!({}));
    }
}

/// The ping, on the main thread.
fn answer() {
    let ns = BASE.get().map_or(0, |base| base.elapsed().as_nanos() as u64);
    ANSWERED.store(ns + 1, Ordering::SeqCst);
    LAST_ANSWER.store(ns + 1, Ordering::SeqCst);
}

/// As `ANSWERED`, never taken: for `answered_ms`.
static LAST_ANSWER: AtomicU64 = AtomicU64::new(0);

/// How long ago the main thread last answered a ping, in ms. None: never.
pub(crate) fn answered_ms() -> Option<u64> {
    let (base, at) = (BASE.get()?, LAST_ANSWER.load(Ordering::SeqCst).checked_sub(1)?);
    Some((base.elapsed().as_nanos() as u64).saturating_sub(at) / 1_000_000)
}

/// What became of the sampled ping.
#[derive(Clone, Copy)]
enum Outcome {
    Pending,
    Stall,
    Passed,
}

/// A sample runs; its ping's `Outcome`.
static SAMPLING: AtomicBool = AtomicBool::new(false);
static OUTCOME: AtomicU8 = AtomicU8::new(Outcome::Pending as u8);

/// `/usr/bin/sample` on this process for 1 s, on a thread of its own so the watchdog sees the
/// stall end. Once its ping's outcome is known (`OUTCOME_WAIT` at most), kept if it stalled as
/// `<home>/stall-<secs>-<pid>.txt` (the newest `KEEP`), else removed: a hitch that passed.
/// `stall_sampled` says each kept or failed. False when none started: a test run, no home.
fn sample(outcome: Outcome) -> bool {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return false;
    }
    let Some(home) = config::get().home.clone() else { return false };
    let pid = std::process::id();
    SAMPLING.store(true, Ordering::SeqCst);
    OUTCOME.store(outcome as u8, Ordering::SeqCst);
    let run = move || {
        // Its own name: another instance with this home samples too.
        let file = home.join(format!("stall-sampling-{pid}.txt"));
        let ok = std::process::Command::new("/usr/bin/sample")
            .args([pid.to_string().as_str(), "1", "-file"])
            .arg(&file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        let waited = Instant::now();
        while OUTCOME.load(Ordering::SeqCst) == Outcome::Pending as u8 && waited.elapsed() < OUTCOME_WAIT {
            std::thread::sleep(FAST);
        }
        let stalled = OUTCOME.load(Ordering::SeqCst) != Outcome::Passed as u8;
        let kept = ok && stalled && keep(&home, &file, pid);
        if !kept {
            let _ = std::fs::remove_file(&file);
        }
        if kept || !ok {
            event_log::event("stall_sampled", json!({ "ok": ok, "kept": kept }));
        }
        SAMPLING.store(false, Ordering::SeqCst);
    };
    if std::thread::Builder::new().name("stall-sample".into()).spawn(run).is_err() {
        SAMPLING.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

/// `file` renamed `stall-<secs>-<pid>.txt` in `home`; of the others, all but the newest `KEEP` - 1
/// removed (the one just kept stays, a clock set back or not).
fn keep(home: &Path, file: &Path, pid: u32) -> bool {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_secs());
    let name = format!("stall-{secs}-{pid}.txt");
    if std::fs::rename(file, home.join(&name)).is_err() {
        return false;
    }
    prune(home, &name, "stall-", KEEP);
    true
}

/// `old_files` of `home`, removed.
fn prune(home: &Path, new: &str, prefix: &str, keep: usize) {
    let names =
        std::fs::read_dir(home).into_iter().flatten().filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    for old in old_files(names.collect(), new, prefix, keep) {
        let _ = std::fs::remove_file(home.join(old));
    }
}

/// Of the files `names`, those `<prefix><time>-<pid>.txt` but `new` past the newest `keep` - 1 (names sort by time).
fn old_files(names: Vec<String>, new: &str, prefix: &str, keep: usize) -> Vec<String> {
    let mut samples: Vec<String> = names
        .into_iter()
        .filter(|name| name != new)
        .filter(|name| {
            let stamp = name.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(".txt"));
            stamp.is_some_and(|stamp| stamp.split('-').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
        })
        .collect();
    samples.sort_by(|a, b| b.cmp(a));
    samples.split_off((keep - 1).min(samples.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A watch whose first ping, sent at `start`, has run.
    fn warm(start: Instant) -> Watch {
        let mut watch = Watch::default();
        assert_eq!(watch.step(start, None, FAST), [Verdict::Ping]);
        assert_eq!(watch.step(start + ms(250), Some(start), FAST), [Verdict::Ping]);
        watch
    }

    #[test]
    fn a_main_thread_that_answers_is_pinged_each_look_and_never_stalled() {
        let start = Instant::now();
        let mut watch = warm(start);
        for n in 2..100u64 {
            let now = start + ms(250 * n);
            assert_eq!(watch.step(now, Some(now - ms(240)), FAST), [Verdict::Ping]);
        }
    }

    #[test]
    fn a_held_ping_is_said_once_then_its_end() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let mut said = Vec::new();
        for n in 1..=20u64 {
            said.extend(watch.step(sent + ms(250 * n), None, FAST).into_iter().map(|verdict| (n, verdict)));
        }
        assert_eq!(said, [(1, Verdict::Sample), (3, Verdict::Stalled(ms(750)))]);
        let now = sent + ms(5250);
        assert_eq!(watch.step(now, Some(now - ms(10)), FAST), [Verdict::Resumed(ms(5240)), Verdict::Ping]);
    }

    #[test]
    fn a_ping_late_between_looks_is_said_with_its_end() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        assert_eq!(watch.step(sent + ms(250), None, FAST), [Verdict::Sample]);
        assert_eq!(watch.step(sent + ms(500), None, FAST), []);
        // Ran at 755 ms; the look at 750 ms came a little early.
        let said = watch.step(sent + ms(760), Some(sent + ms(755)), FAST);
        let stalled = Verdict::Stalled(ms(755));
        assert_eq!(said, [stalled, Verdict::Resumed(ms(755)), Verdict::Ping]);
    }

    #[test]
    fn the_first_ping_waits_for_the_start() {
        let (mut watch, start) = (Watch::default(), Instant::now());
        assert_eq!(watch.step(start, None, FAST), [Verdict::Ping]);
        for n in 1..=8u64 {
            assert_eq!(watch.step(start + ms(250 * n), None, FAST), []);
        }
        assert_eq!(watch.step(start + ms(2250), Some(start + ms(2200)), FAST), [Verdict::Ping]);
    }

    #[test]
    fn a_held_process_is_no_stall() {
        // The process was held 30 s with a ping waiting: the main thread was not the one held.
        let start = Instant::now();
        let mut watch = warm(start);
        assert_eq!(watch.step(start + ms(500), None, FAST), [Verdict::Sample]);
        assert_eq!(watch.step(start + ms(30_500), None, FAST), []);
        assert_eq!(watch.step(start + ms(30_750), Some(start + ms(30_700)), FAST), [Verdict::Ping]);
    }

    #[test]
    fn a_held_process_is_not_counted_in_a_stall() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let said: Vec<_> = (1..=3u64).flat_map(|n| watch.step(sent + ms(250 * n), None, FAST)).collect();
        assert_eq!(said, [Verdict::Sample, Verdict::Stalled(ms(750))]);
        // Held 30 s, then the ping runs at the next look: 750 ms before the hold, `FAST` after.
        let now = sent + ms(750 + 30_000) + FAST;
        assert_eq!(watch.step(now, Some(now), FAST), [Verdict::Resumed(ms(750) + FAST), Verdict::Ping]);
    }

    /// A hitch short of a stall starts a sample too (the stall it may become is still on), once a ping.
    #[test]
    fn a_ping_waiting_past_sample_at_is_sampled_once() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let said: Vec<_> = (1..=6u64).flat_map(|n| watch.step(sent + ms(50 * n), None, FAST)).collect();
        assert_eq!(said, [Verdict::Sample]);
        let now = sent + ms(350);
        assert_eq!(watch.step(now, Some(now - ms(10)), FAST), [Verdict::Ping]);
    }

    /// Each answered ping's wait is counted past each of `WAITS`; the counts are taken each hour.
    #[test]
    fn the_waits_are_counted_and_taken_each_hour() {
        let start = Instant::now();
        let mut watch = warm(start);
        assert_eq!(watch.waits.hour(start), None);
        let mut sent = start + ms(250);
        for wait in [10, 60, 120, 300, 900] {
            let ran = sent + ms(wait);
            watch.step(ran + ms(5), Some(ran), FAST);
            sent = ran + ms(5);
        }
        assert_eq!(watch.waits.hour(start + ms(1000)), None);
        let fields = watch.waits.hour(start + HOUR).expect("an hour on");
        let want = json!({"pings": 5, "max_ms": 900, "over_50": 4, "over_100": 3, "over_250": 2, "over_750": 1});
        assert_eq!(fields, want);
        assert_eq!(watch.waits.hour(start + HOUR + ms(10)), None, "a new hour begins");
    }

    /// A stack is read only past `SAMPLE_AT`, until the ping runs.
    #[test]
    fn a_ping_is_held_past_sample_at() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        assert_eq!(watch.held(sent + ms(249), FAST), None);
        assert_eq!(watch.held(sent + ms(900), FAST), Some(ms(900)));
        watch.step(sent + ms(950), Some(sent + ms(940)), FAST);
        assert_eq!(watch.held(sent + ms(960), FAST), None, "a new ping");
        // The process itself held 30 s: that time is no wait, as in `step`.
        let sent = sent + ms(950);
        watch.step(sent + ms(100), None, FAST);
        assert_eq!(watch.held(sent + ms(30_100), FAST), None);
    }

    /// The same stack at looks in a row is said once, with its span.
    #[test]
    fn a_holds_stacks_are_said_in_turn() {
        let stacks = [(ms(250), vec![1, 2]), (ms(300), vec![1, 2]), (ms(350), vec![3, 3, 2]), (ms(400), vec![1, 2])];
        let text = stacks_text(&stacks, |at| format!("f{at}"));
        let said =
            "250-300 ms, 2 looks\n  f1\n  f2\n\n350-350 ms, 1 looks\n  f3\n  f2\n\n400-400 ms, 1 looks\n  f1\n  f2\n";
        assert_eq!(text.split_once("\n\n").map(|(_, rest)| rest), Some(said));
    }

    /// The new sample and the newest others, `KEEP` in all, stay; one in flight, the old
    /// `stall.txt` and other files are not samples.
    #[test]
    fn only_the_newest_samples_are_kept() {
        let mut names: Vec<String> =
            (1_000_000_000..1_000_000_006u64).map(|secs| format!("stall-{secs}-7.txt")).collect();
        names.extend(["stall-sampling-7.txt", "stall-stacks-1-7.txt", "stall.txt", "log"].map(str::to_string));
        // Kept after the clock went back: older by its name, still kept.
        names.push("stall-900000000-7.txt".into());
        let old = old_files(names, "stall-900000000-7.txt", "stall-", KEEP);
        assert_eq!(old, ["stall-1000000001-7.txt", "stall-1000000000-7.txt"]);
    }

    /// A watchdog a second late (a loaded Mac) is not the process held: the ping's 900 ms wait is a stall.
    #[test]
    fn a_late_look_still_sees_a_stall() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        assert_eq!(watch.ping, 2);
        // The last look at 100 ms, the next 1.1 s later: the ping ran at 900 ms.
        assert_eq!(watch.step(sent + ms(100), None, FAST), []);
        let said = watch.step(sent + ms(1200), Some(sent + ms(900)), FAST);
        assert_eq!(said, [Verdict::Stalled(ms(900)), Verdict::Resumed(ms(900)), Verdict::Ping]);
        assert_eq!(watch.ping, 3);
    }
}
