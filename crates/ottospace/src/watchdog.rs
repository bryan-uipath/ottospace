//! A main thread that stops answering. `stall` runs on the main thread's tick, so a main thread
//! held by one long update logs nothing. A thread of its own pings the main run loop
//! (`ottospace_mac::thread::on_main`) and logs `main_stalled` when a ping waits `STALLED`,
//! `main_resumed` when it runs. A ping waiting `SAMPLE_AT` starts `/usr/bin/sample` (function
//! names only), so it sees the stall itself, not its end; kept as `<home>/stall-<secs>.txt` (the
//! newest `KEEP`) only if that wait became a stall, then `stall_sampled`. Each hour, `main_waits`
//! counts the pings that waited past each of `WAITS`: the hitches under a stall.

use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::{config, event_log};

/// How often the watchdog looks: a ping's wait is known to this, and a sample starts this soon.
const EVERY: Duration = Duration::from_millis(50);
/// A ping waiting this long starts a sample: a stall (most last 0.8 to 1.5 s) is still on.
const SAMPLE_AT: Duration = Duration::from_millis(250);
/// The least time between two samples' starts: `sample` reads the process each millisecond.
const SAMPLE_GAP: Duration = Duration::from_secs(10);
/// Stall samples kept, the newest.
const KEEP: usize = 5;
/// The waits `main_waits` counts past, in ms: a few frames, a felt hitch, a stall.
const WAITS: [u64; 4] = [50, 100, 250, 750];
/// How often `main_waits` is written.
const HOUR: Duration = Duration::from_secs(3600);
/// A ping waiting this long: the main thread is held. Under `stall::STALL`'s 750 ms too: a frame
/// that waits for a drawable (`-[CAMetalLayer nextDrawable]`) gives up after 1 s, then the next waits.
const STALLED: Duration = Duration::from_millis(750);
/// The watchdog's own look this late: the whole process was held (App Nap, load), not the main
/// thread alone, so that time is not counted.
const LATE: Duration = Duration::from_secs(1);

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

impl Watch {
    /// Each look, at `now`; `answered`: when the waiting ping ran, if it has since the last look.
    pub(crate) fn step(&mut self, now: Instant, answered: Option<Instant>) -> Vec<Verdict> {
        let held = self.last.map_or(Duration::ZERO, |last| now - last).saturating_sub(EVERY);
        self.last = Some(now);
        if held >= LATE
            && let Some(sent) = self.sent.as_mut()
        {
            *sent += held;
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
            self.sent = Some(now);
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

/// Starts the watchdog.
pub(crate) fn arm() {
    let base = *BASE.get_or_init(Instant::now);
    let spawned = std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        let (mut watch, mut streak) = (Watch::default(), event_log::Streak::default());
        let mut sampled: Option<Instant> = None;
        loop {
            std::thread::sleep(EVERY);
            let now = Instant::now();
            let answered = match ANSWERED.swap(0, Ordering::SeqCst) {
                0 => None,
                ns => Some(base + Duration::from_nanos(ns - 1)),
            };
            for verdict in watch.step(now, answered) {
                match verdict {
                    Verdict::Ping => ottospace_mac::thread::on_main(answer),
                    Verdict::Sample => {
                        if !SAMPLING.load(Ordering::SeqCst) && sampled.is_none_or(|at| now - at >= SAMPLE_GAP) {
                            sampled = Some(now);
                            sample();
                        }
                    }
                    Verdict::Stalled(waited) => {
                        STALL_SEEN.store(true, Ordering::SeqCst);
                        let Some(n) = streak.stall(now) else { continue };
                        event_log::event("main_stalled", json!({ "ms": waited.as_millis() as u64, "n": n }));
                    }
                    Verdict::Resumed(waited) => {
                        if let Some(n) = streak.redrawn() {
                            event_log::event("main_resumed", json!({ "ms": waited.as_millis() as u64, "n": n }));
                        }
                    }
                }
            }
            if let Some(fields) = watch.waits.hour(now) {
                event_log::event("main_waits", fields);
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
}

/// A sample runs; a stall was said since it started.
static SAMPLING: AtomicBool = AtomicBool::new(false);
static STALL_SEEN: AtomicBool = AtomicBool::new(false);

/// `/usr/bin/sample` on this process for 1 s, on a thread of its own so the watchdog sees the
/// stall end. Kept as `<home>/stall-<secs>.txt` if a stall was said meanwhile (else removed: a
/// hitch that passed), the newest `KEEP`; `stall_sampled` says whether it wrote and kept. Not in a
/// test run, nor with no home.
fn sample() {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return;
    }
    let Some(home) = config::get().home.clone() else { return };
    let pid = std::process::id().to_string();
    SAMPLING.store(true, Ordering::SeqCst);
    STALL_SEEN.store(false, Ordering::SeqCst);
    let run = move || {
        let file = home.join("stall-sampling.txt");
        let ok = std::process::Command::new("/usr/bin/sample")
            .args([pid.as_str(), "1", "-file"])
            .arg(&file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        let kept = ok && STALL_SEEN.load(Ordering::SeqCst) && keep(&home, &file);
        if !kept {
            let _ = std::fs::remove_file(&file);
        }
        event_log::event("stall_sampled", json!({ "ok": ok, "kept": kept }));
        SAMPLING.store(false, Ordering::SeqCst);
    };
    if std::thread::Builder::new().name("stall-sample".into()).spawn(run).is_err() {
        SAMPLING.store(false, Ordering::SeqCst);
    }
}

/// `file` renamed `stall-<secs>.txt` in `home`, and all but the newest `KEEP` of those removed.
fn keep(home: &Path, file: &Path) -> bool {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |at| at.as_secs());
    if std::fs::rename(file, home.join(format!("stall-{secs}.txt"))).is_err() {
        return false;
    }
    let names =
        std::fs::read_dir(home).into_iter().flatten().filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    for old in old_samples(names.collect()) {
        let _ = std::fs::remove_file(home.join(old));
    }
    true
}

/// Of the files `names`, the stall samples past the newest `KEEP` (their names sort by time).
fn old_samples(names: Vec<String>) -> Vec<String> {
    let mut samples: Vec<String> = names
        .into_iter()
        .filter(|name| {
            let secs = name.strip_prefix("stall-").and_then(|rest| rest.strip_suffix(".txt"));
            secs.is_some_and(|secs| !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    samples.sort_by(|a, b| b.cmp(a));
    samples.split_off(KEEP.min(samples.len()))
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
        assert_eq!(watch.step(start, None), [Verdict::Ping]);
        assert_eq!(watch.step(start + ms(250), Some(start)), [Verdict::Ping]);
        watch
    }

    #[test]
    fn a_main_thread_that_answers_is_pinged_each_look_and_never_stalled() {
        let start = Instant::now();
        let mut watch = warm(start);
        for n in 2..100u64 {
            let now = start + ms(250 * n);
            assert_eq!(watch.step(now, Some(now - ms(240))), [Verdict::Ping]);
        }
    }

    #[test]
    fn a_held_ping_is_said_once_then_its_end() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let mut said = Vec::new();
        for n in 1..=20u64 {
            said.extend(watch.step(sent + ms(250 * n), None).into_iter().map(|verdict| (n, verdict)));
        }
        assert_eq!(said, [(1, Verdict::Sample), (3, Verdict::Stalled(ms(750)))]);
        let now = sent + ms(5250);
        assert_eq!(watch.step(now, Some(now - ms(10))), [Verdict::Resumed(ms(5240)), Verdict::Ping]);
    }

    #[test]
    fn a_ping_late_between_looks_is_said_with_its_end() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        assert_eq!(watch.step(sent + ms(250), None), [Verdict::Sample]);
        assert_eq!(watch.step(sent + ms(500), None), []);
        // Ran at 755 ms; the look at 750 ms came a little early.
        let said = watch.step(sent + ms(760), Some(sent + ms(755)));
        let stalled = Verdict::Stalled(ms(755));
        assert_eq!(said, [stalled, Verdict::Resumed(ms(755)), Verdict::Ping]);
    }

    #[test]
    fn the_first_ping_waits_for_the_start() {
        let (mut watch, start) = (Watch::default(), Instant::now());
        assert_eq!(watch.step(start, None), [Verdict::Ping]);
        for n in 1..=8u64 {
            assert_eq!(watch.step(start + ms(250 * n), None), []);
        }
        assert_eq!(watch.step(start + ms(2250), Some(start + ms(2200))), [Verdict::Ping]);
    }

    #[test]
    fn a_held_process_is_no_stall() {
        // The process was held 30 s with a ping waiting: the main thread was not the one held.
        let start = Instant::now();
        let mut watch = warm(start);
        assert_eq!(watch.step(start + ms(500), None), [Verdict::Sample]);
        assert_eq!(watch.step(start + ms(30_500), None), []);
        assert_eq!(watch.step(start + ms(30_750), Some(start + ms(30_700))), [Verdict::Ping]);
    }

    #[test]
    fn a_held_process_is_not_counted_in_a_stall() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let said: Vec<_> = (1..=3u64).flat_map(|n| watch.step(sent + ms(250 * n), None)).collect();
        assert_eq!(said, [Verdict::Sample, Verdict::Stalled(ms(750))]);
        // Held 30 s, then the ping runs at the next look: 750 ms before the hold, `EVERY` after.
        let now = sent + ms(750 + 30_000) + EVERY;
        assert_eq!(watch.step(now, Some(now)), [Verdict::Resumed(ms(750) + EVERY), Verdict::Ping]);
    }

    /// A hitch short of a stall starts a sample too (the stall it may become is still on), once a ping.
    #[test]
    fn a_ping_waiting_past_sample_at_is_sampled_once() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let said: Vec<_> = (1..=6u64).flat_map(|n| watch.step(sent + ms(50 * n), None)).collect();
        assert_eq!(said, [Verdict::Sample]);
        let now = sent + ms(350);
        assert_eq!(watch.step(now, Some(now - ms(10))), [Verdict::Ping]);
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
            watch.step(ran + ms(5), Some(ran));
            sent = ran + ms(5);
        }
        assert_eq!(watch.waits.hour(start + ms(1000)), None);
        let fields = watch.waits.hour(start + HOUR).expect("an hour on");
        let want = json!({"pings": 5, "max_ms": 900, "over_50": 4, "over_100": 3, "over_250": 2, "over_750": 1});
        assert_eq!(fields, want);
        assert_eq!(watch.waits.hour(start + HOUR + ms(10)), None, "a new hour begins");
    }

    /// The newest `KEEP` samples stay; one in flight, the old `stall.txt` and other files are not samples.
    #[test]
    fn only_the_newest_samples_are_kept() {
        let mut names: Vec<String> =
            (1_000_000_000..1_000_000_007u64).map(|secs| format!("stall-{secs}.txt")).collect();
        names.extend(["stall-sampling.txt", "stall.txt", "log"].map(str::to_string));
        assert_eq!(old_samples(names), ["stall-1000000001.txt", "stall-1000000000.txt"]);
    }
}
