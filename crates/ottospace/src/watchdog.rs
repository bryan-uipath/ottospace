//! A main thread that stops answering. `stall` runs on the main thread's tick, so a main thread
//! held by one long update logs nothing. A thread of its own pings the main queue
//! (`ottospace_mac::thread::on_main`) and logs `main_stalled` when a ping waits `STALLED`,
//! `main_resumed` when it runs; the first of a streak also writes `<home>/stall.txt`, the
//! process's stacks as `/usr/bin/sample` reads them (function names only).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::{config, event_log};

/// How often the watchdog looks.
const EVERY: Duration = Duration::from_millis(250);
/// A ping waiting this long: the main thread is held. Under `stall::STALL`'s 750 ms too: a frame
/// that waits for a drawable (`-[CAMetalLayer nextDrawable]`) gives up after 1 s, then the next waits.
const STALLED: Duration = Duration::from_millis(750);
/// The watchdog's own look this late: the whole process was held (App Nap, sleep), not the main
/// thread alone, so that time is not counted.
const LATE: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub(crate) enum Verdict {
    Nothing,
    /// Send a ping.
    Ping,
    /// The ping has waited this long: first said.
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
}

impl Watch {
    /// Each look, at `now`; `answered`: the waiting ping ran since the last look.
    pub(crate) fn step(&mut self, now: Instant, answered: bool) -> Verdict {
        let held = self.last.map_or(Duration::ZERO, |last| now - last).saturating_sub(EVERY);
        self.last = Some(now);
        if answered {
            let waited = self.sent.take().map_or(Duration::ZERO, |sent| now.saturating_duration_since(sent));
            return if std::mem::take(&mut self.said) { Verdict::Resumed(waited) } else { Verdict::Nothing };
        }
        let Some(sent) = self.sent else {
            self.sent = Some(now);
            return Verdict::Ping;
        };
        let sent = if held >= LATE { sent + held } else { sent };
        self.sent = Some(sent);
        let waited = now.saturating_duration_since(sent);
        if !self.said && waited >= STALLED {
            self.said = true;
            return Verdict::Stalled(waited);
        }
        Verdict::Nothing
    }
}

static ANSWERED: AtomicBool = AtomicBool::new(false);

/// Starts the watchdog. Called once the main run loop runs: before, every ping would wait.
pub(crate) fn arm() {
    let spawned = std::thread::Builder::new().name("watchdog".into()).spawn(|| {
        let (mut watch, mut streak) = (Watch::default(), event_log::Streak::default());
        loop {
            std::thread::sleep(EVERY);
            let now = Instant::now();
            match watch.step(now, ANSWERED.swap(false, Ordering::SeqCst)) {
                Verdict::Nothing => {}
                Verdict::Ping => ottospace_mac::thread::on_main(|| ANSWERED.store(true, Ordering::SeqCst)),
                Verdict::Stalled(waited) => {
                    let Some(n) = streak.stall(now) else { continue };
                    let sampled = n == 1 && sample();
                    let ms = waited.as_millis() as u64;
                    event_log::event("main_stalled", json!({ "ms": ms, "n": n, "sampled": sampled }));
                }
                Verdict::Resumed(waited) => {
                    if let Some(n) = streak.redrawn() {
                        event_log::event("main_resumed", json!({ "ms": waited.as_millis() as u64, "n": n }));
                    }
                }
            }
        }
    });
    if spawned.is_err() {
        event_log::event("watchdog_failed", json!({}));
    }
}

/// Starts `/usr/bin/sample` on this process for 1 s, into `<home>/stall.txt`, on a thread of its
/// own so the watchdog sees the stall end. Not in a test run, nor with no home.
fn sample() -> bool {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return false;
    }
    let Some(home) = config::get().home.clone() else { return false };
    let pid = std::process::id().to_string();
    let file = home.join("stall.txt");
    let run = move || {
        let _ = std::process::Command::new("/usr/bin/sample")
            .args([pid.as_str(), "1", "-file"])
            .arg(&file)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    };
    std::thread::Builder::new().name("stall-sample".into()).spawn(run).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_main_thread_that_answers_is_never_stalled() {
        let (mut watch, start) = (Watch::default(), Instant::now());
        assert_eq!(watch.step(start, false), Verdict::Ping);
        for n in 1..100u64 {
            let verdict = watch.step(start + ms(250 * n), n % 2 == 1);
            assert!(matches!(verdict, Verdict::Nothing | Verdict::Ping), "{verdict:?}");
        }
    }

    #[test]
    fn a_held_ping_is_said_once_then_its_end() {
        let (mut watch, start) = (Watch::default(), Instant::now());
        assert_eq!(watch.step(start, false), Verdict::Ping);
        let mut said = Vec::new();
        for n in 1..=20u64 {
            let verdict = watch.step(start + ms(250 * n), false);
            if verdict != Verdict::Nothing {
                said.push((n, verdict));
            }
        }
        assert_eq!(said, [(3, Verdict::Stalled(ms(750)))]);
        assert_eq!(watch.step(start + ms(5250), true), Verdict::Resumed(ms(5250)));
        assert_eq!(watch.step(start + ms(5500), false), Verdict::Ping);
    }

    #[test]
    fn a_held_process_is_no_stall() {
        // The Mac slept 30 s with a ping waiting: the main thread was not the one held.
        let (mut watch, start) = (Watch::default(), Instant::now());
        assert_eq!(watch.step(start, false), Verdict::Ping);
        assert_eq!(watch.step(start + ms(250), false), Verdict::Nothing);
        assert_eq!(watch.step(start + ms(30_250), false), Verdict::Nothing);
        assert_eq!(watch.step(start + ms(30_500), true), Verdict::Nothing);
    }
}
