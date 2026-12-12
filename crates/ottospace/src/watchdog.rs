//! A main thread that stops answering. `stall` runs on the main thread's tick, so a main thread
//! held by one long update logs nothing. A thread of its own pings the main run loop
//! (`ottospace_mac::thread::on_main`) and logs `main_stalled` when a ping waits `STALLED`,
//! `main_resumed` when it runs; the first of a streak also writes `<home>/stall.txt`, the
//! process's stacks as `/usr/bin/sample` reads them (function names only), then `stall_sampled`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::{config, event_log};

/// How often the watchdog looks.
const EVERY: Duration = Duration::from_millis(250);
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
    /// A ping has waited this long: first said. `waiting`: it still waits (a sample can see why).
    Stalled { waited: Duration, waiting: bool },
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
            // Ran past `STALLED` between two looks: both said, late.
            if self.warm && !self.said && waited >= STALLED {
                said.push(Verdict::Stalled { waited, waiting: false });
            }
            if self.warm && (self.said || waited >= STALLED) {
                said.push(Verdict::Resumed(waited));
            }
            (self.said, self.warm) = (false, true);
        }
        let Some(sent) = self.sent else {
            self.sent = Some(now);
            said.push(Verdict::Ping);
            return said;
        };
        let waited = now.saturating_duration_since(sent);
        if self.warm && !self.said && waited >= STALLED {
            self.said = true;
            said.push(Verdict::Stalled { waited, waiting: true });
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
                    Verdict::Stalled { waited, waiting } => {
                        let Some(n) = streak.stall(now) else { continue };
                        event_log::event("main_stalled", json!({ "ms": waited.as_millis() as u64, "n": n }));
                        if n == 1 && waiting {
                            sample();
                        }
                    }
                    Verdict::Resumed(waited) => {
                        if let Some(n) = streak.redrawn() {
                            event_log::event("main_resumed", json!({ "ms": waited.as_millis() as u64, "n": n }));
                        }
                    }
                }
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

/// `/usr/bin/sample` on this process for 1 s, into `<home>/stall.txt`, on a thread of its own so
/// the watchdog sees the stall end; `stall_sampled` says whether it wrote. Not in a test run, nor
/// with no home.
fn sample() {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        return;
    }
    let Some(home) = config::get().home.clone() else { return };
    let pid = std::process::id().to_string();
    let run = move || {
        let ok = std::process::Command::new("/usr/bin/sample")
            .args([pid.as_str(), "1", "-file"])
            .arg(home.join("stall.txt"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        event_log::event("stall_sampled", json!({ "ok": ok }));
    };
    let _ = std::thread::Builder::new().name("stall-sample".into()).spawn(run);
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
        assert_eq!(said, [(3, Verdict::Stalled { waited: ms(750), waiting: true })]);
        let now = sent + ms(5250);
        assert_eq!(watch.step(now, Some(now - ms(10))), [Verdict::Resumed(ms(5240)), Verdict::Ping]);
    }

    #[test]
    fn a_ping_late_between_looks_is_said_with_its_end() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        assert_eq!(watch.step(sent + ms(250), None), []);
        assert_eq!(watch.step(sent + ms(500), None), []);
        // Ran at 755 ms; the look at 750 ms came a little early.
        let said = watch.step(sent + ms(760), Some(sent + ms(755)));
        let stalled = Verdict::Stalled { waited: ms(755), waiting: false };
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
        assert_eq!(watch.step(start + ms(500), None), []);
        assert_eq!(watch.step(start + ms(30_500), None), []);
        assert_eq!(watch.step(start + ms(30_750), Some(start + ms(30_700))), [Verdict::Ping]);
    }

    #[test]
    fn a_held_process_is_not_counted_in_a_stall() {
        let start = Instant::now();
        let mut watch = warm(start);
        let sent = start + ms(250);
        let said: Vec<_> = (1..=3u64).flat_map(|n| watch.step(sent + ms(250 * n), None)).collect();
        assert_eq!(said, [Verdict::Stalled { waited: ms(750), waiting: true }]);
        // Held 30 s, then the ping runs at once.
        let now = sent + ms(30_750 + 250);
        assert_eq!(watch.step(now, Some(now)), [Verdict::Resumed(ms(1000)), Verdict::Ping]);
    }
}
