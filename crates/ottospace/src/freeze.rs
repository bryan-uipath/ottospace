//! A window that froze, told afterwards. The tick keeps the last `KEEP_MS` of what the window
//! did (`Sample`: counts and ages, numbers only; at most each `EVERY_MS`, only while it ticks, so a
//! gap is an idle app or a held main thread), and a file of it goes in `<home>/freezes/` when
//! the user mends a freeze (a resize, a move, the window made key again after nothing showed), when
//! the watchdog says the main thread stalled, or when `ottospace freeze` asks from a terminal while
//! the window is still frozen. `ottospace freeze` also samples the process, and with `--picture`
//! takes a picture of the window into that folder alone. Ages in ms; flags 1 or 0.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;

use crate::{config, event_log};

/// The history kept, and the least time between two samples.
const KEEP_MS: u64 = 10_000;
const EVERY_MS: u64 = 250;
/// Files kept, the newest; the least time between two saved for one reason.
const FILES: usize = 20;
const GAP: Duration = Duration::from_secs(30);
/// A freeze, at a mend: nothing shown for `STILL_MS` while input came in the last `INPUT_MS`.
const STILL_MS: u64 = 1_000;
const INPUT_MS: u64 = 2_000;
/// What `ottospace freeze` leaves in `<home>/freezes/` for the app to answer.
const ASK: &str = "ask";

/// The clock every stamp here counts from.
fn base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(Instant::now)
}

/// When a page last painted, last had Chromium's work pumped, and was last asked for a frame
/// (`web.rs`), in ms after `base()`, plus one; 0: never.
pub(crate) static PAGE_PAINT: AtomicU64 = AtomicU64::new(0);
pub(crate) static PAGE_PUMP: AtomicU64 = AtomicU64::new(0);
pub(crate) static PAGE_BEGIN: AtomicU64 = AtomicU64::new(0);

/// Stamps `at` now. Any thread.
#[cfg_attr(not(feature = "web"), allow(dead_code))] // Only web panes stamp.
pub(crate) fn stamp(at: &AtomicU64) {
    at.store(base().elapsed().as_millis() as u64 + 1, Relaxed);
}

/// How long ago `at` was stamped, as of `now` (ms after `base()`).
fn ago(at: &AtomicU64, now: u64) -> Option<u64> {
    match at.load(Relaxed) {
        0 => None,
        at => Some(now.saturating_sub(at - 1)),
    }
}

/// An `Instant`'s age in ms, as of `now`.
pub(crate) fn age(at: Option<Instant>, now: Instant) -> Option<u64> {
    at.map(|at| now.saturating_duration_since(at).as_millis() as u64)
}

/// The window at a tick: counts so far and ages in ms.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub(crate) struct Sample {
    /// Ms after `base()`; in a saved file, how long before it was saved.
    pub(crate) t: u64,
    /// Frames ottospace rendered; display-link steps; drawables handed to Metal, shown on the
    /// screen and dropped; asks for a drawable that got none; time waiting for drawables (µs).
    pub(crate) renders: u64,
    pub(crate) steps: u64,
    pub(crate) handed: u64,
    pub(crate) shown: u64,
    pub(crate) dropped: u64,
    pub(crate) no_drawable: u64,
    pub(crate) drawable_wait_us: u64,
    /// Since a frame was shown; the link stepped; a key reached GPUI's view; a key and a click
    /// reached the window (AppKit's, before GPUI).
    pub(crate) shown_ms: Option<u64>,
    pub(crate) step_ms: Option<u64>,
    pub(crate) key_ms: Option<u64>,
    pub(crate) app_key_ms: Option<u64>,
    pub(crate) app_click_ms: Option<u64>,
    /// Since a page painted, had its work pumped, was asked for a frame.
    pub(crate) paint_ms: Option<u64>,
    pub(crate) pump_ms: Option<u64>,
    pub(crate) begin_ms: Option<u64>,
    /// A frame owed; the window on a screen; key; GPUI's view has the keyboard; a display link.
    pub(crate) wants: u8,
    pub(crate) visible: u8,
    pub(crate) key: u8,
    pub(crate) responder: u8,
    pub(crate) link: u8,
    /// The main run loop's mode (`mode_code`).
    pub(crate) mode: u8,
}

/// The last `KEEP_MS` of samples, oldest first.
static HISTORY: Mutex<VecDeque<Sample>> = Mutex::new(VecDeque::new());

/// Ms after `base()`, now.
pub(crate) fn now() -> u64 {
    base().elapsed().as_millis() as u64
}

/// Whether a sample is due at `now`: `EVERY_MS` after the last.
pub(crate) fn due(now: u64) -> bool {
    HISTORY.lock().is_ok_and(|history| history.back().is_none_or(|last| now >= last.t + EVERY_MS))
}

/// Adds `sample`, dropping those older than `KEEP_MS`.
pub(crate) fn record(sample: Sample) {
    let Ok(mut history) = HISTORY.lock() else { return };
    push(&mut history, sample);
}

fn push(history: &mut VecDeque<Sample>, sample: Sample) {
    let t = sample.t;
    history.push_back(sample);
    while history.front().is_some_and(|first| t.saturating_sub(first.t) > KEEP_MS) {
        history.pop_front();
    }
}

/// Fills a sample's page ages, as of its `t`.
pub(crate) fn page_ages(sample: &mut Sample) {
    sample.paint_ms = ago(&PAGE_PAINT, sample.t);
    sample.pump_ms = ago(&PAGE_PUMP, sample.t);
    sample.begin_ms = ago(&PAGE_BEGIN, sample.t);
}

/// The main run loop's mode as a number: 0 default, 1 event tracking (a drag, a menu), 2 a modal
/// panel, 3 none (between turns), 4 another. Any thread.
pub(crate) fn main_mode() -> u8 {
    mode_code(core_foundation::runloop::CFRunLoop::get_main().current_mode().as_deref())
}

fn mode_code(mode: Option<&str>) -> u8 {
    match mode {
        Some("kCFRunLoopDefaultMode") => 0,
        Some("NSEventTrackingRunLoopMode") => 1,
        Some("NSModalPanelRunLoopMode") => 2,
        None => 3,
        Some(_) => 4,
    }
}

/// Why a file was saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Why {
    Resized,
    Moved,
    Key,
    MainStalled,
    Asked,
}

impl Why {
    fn name(self) -> &'static str {
        match self {
            Why::Resized => "resized",
            Why::Moved => "moved",
            Why::Key => "key",
            Why::MainStalled => "main_stalled",
            Why::Asked => "asked",
        }
    }
}

/// When each reason last saved, for `GAP`.
/// When each reason last saved, and whether that looked frozen.
static SAVED: Mutex<Vec<(&'static str, Instant, bool)>> = Mutex::new(Vec::new());

/// The folder files go in: the app's home, also a test run's own (`OTTOSPACE_HOME`), never the
/// user's from a test run.
fn folder() -> Option<PathBuf> {
    config::get().home.as_ref().map(|home| home.join("freezes"))
}

/// At a mend: saves the history if `last` (the window as of the mend) looked frozen, or always for
/// a resize or a move (rare, and a page that froze shows frames all the same). `GAP` apart.
pub(crate) fn mended(why: Why, last: Sample) {
    let frozen = {
        let Ok(mut history) = HISTORY.lock() else { return };
        let frozen = judge(history.back(), &last);
        // A drag moves the window each frame: the history stays a sample each `EVERY_MS`.
        if history.back().is_none_or(|before| last.t >= before.t + EVERY_MS) {
            push(&mut history, last);
        }
        frozen
    };
    if why == Why::Key && !frozen {
        return;
    }
    save(why, frozen);
}

/// Frozen, judged at a mend (or an ask) from the tick before it, aged to `last`: the mend may
/// draw a frame first (activation does). Input that came `STILL_MS` or more ago with no frame shown
/// since, or a frame owed by a window on screen a moment ago and none shown for `STILL_MS`. Input
/// newer than `STILL_MS` (the click that activated the window) is no sign.
fn judge(before: Option<&Sample>, last: &Sample) -> bool {
    let Some(before) = before else { return false };
    let since = last.t.saturating_sub(before.t);
    let aged = |ms: Option<u64>| ms.map(|ms| ms + since);
    let shown = aged(before.shown_ms).unwrap_or(u64::MAX);
    let inputs = [aged(before.app_key_ms), aged(before.app_click_ms), last.app_key_ms, last.app_click_ms];
    let unanswered = inputs.into_iter().flatten().any(|ms| (STILL_MS..=KEEP_MS).contains(&ms) && shown > ms);
    let owed = before.wants == 1 && before.visible == 1 && since <= INPUT_MS && shown >= STILL_MS;
    unanswered || owed
}

/// Saves the history as `<home>/freezes/<unix ms>-<why>.json`, `GAP` after this reason's last; the
/// newest `FILES` kept. Written on a thread of its own: a write holds neither the window being
/// mended nor the watchdog.
pub(crate) fn save(why: Why, frozen: bool) {
    let _ = std::thread::Builder::new().name("freeze-save".into()).spawn(move || write(why, frozen));
}

fn write(why: Why, frozen: bool) -> Option<()> {
    let at = Instant::now();
    {
        let mut saved = SAVED.lock().ok()?;
        // A frozen one is not held back by a healthy one's gap: a routine resize, then the mending one.
        let held =
            |(name, last, was): &(&str, Instant, bool)| *name == why.name() && at - *last < GAP && (*was || !frozen);
        if why != Why::Asked && saved.iter().any(held) {
            return None;
        }
        saved.retain(|(name, _, _)| *name != why.name());
        saved.push((why.name(), at, frozen));
    }
    let dir = folder()?;
    let samples: Vec<Sample> = HISTORY.lock().map(|history| history.iter().cloned().collect()).unwrap_or_default();
    let body = file_body(why, frozen, now(), samples);
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let name = format!("{unix}-{}.json", why.name());
    config::write_private(&dir, &name, body.to_string().as_bytes()).ok()?;
    prune(&dir);
    event_log::event("freeze_saved", json!({ "why": why.name(), "frozen": u8::from(frozen) }));
    Some(())
}

/// A file's JSON: what is known off the main thread now, and the samples, each `t` made an age.
fn file_body(why: Why, frozen: bool, now: u64, mut samples: Vec<Sample>) -> serde_json::Value {
    for sample in &mut samples {
        sample.t = now.saturating_sub(sample.t);
    }
    json!({
        "why": why.name(),
        "frozen": u8::from(frozen),
        "pid": std::process::id(),
        "window": ottospace_mac::app_input::window(),
        "now": {
            "mode": main_mode(),
            "ping_ms": crate::watchdog::answered_ms(),
            "app_key_ms": age(ottospace_mac::app_input::last(), Instant::now()),
            "app_click_ms": age(ottospace_mac::app_input::last_click(), Instant::now()),
            "paint_ms": ago(&PAGE_PAINT, now),
            "pump_ms": ago(&PAGE_PUMP, now),
            "begin_ms": ago(&PAGE_BEGIN, now),
        },
        "samples": samples,
    })
}

/// All but the newest `FILES` saved files removed; samples and pictures go with theirs.
fn prune(dir: &Path) {
    let names: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    for stem in old_stems(names) {
        for ext in ["json", "sample.txt", "png"] {
            let _ = std::fs::remove_file(dir.join(format!("{stem}.{ext}")));
        }
    }
}

/// The stems of saved files past the newest `FILES` (names start with the time).
fn old_stems(names: Vec<String>) -> Vec<String> {
    let time = |stem: &str| stem.split('-').next().and_then(|t| t.parse::<u128>().ok());
    // Only ours, `<unix ms>-<why>`: a file of the user's there stays.
    let mut stems: Vec<String> = names
        .into_iter()
        .filter_map(|n| n.strip_suffix(".json").map(str::to_owned))
        .filter(|s| time(s).is_some())
        .collect();
    stems.sort_by_key(|stem| std::cmp::Reverse(time(stem)));
    stems.split_off(FILES.min(stems.len()))
}

/// The watchdog's look: `ottospace freeze` left its ask; saved now, off the main thread.
pub(crate) fn answer_ask() {
    let Some(dir) = folder() else { return };
    // Asked of another instance with this home (the running one's pid): left for it.
    let Ok(asked) = std::fs::read_to_string(dir.join(ASK)) else { return };
    if asked.trim().parse::<u32>().is_ok_and(|pid| pid != std::process::id()) {
        return;
    }
    if std::fs::remove_file(dir.join(ASK)).is_ok() {
        let at = Instant::now();
        let input = |last: Option<Instant>| age(last, at);
        let last = Sample {
            t: now(),
            app_key_ms: input(ottospace_mac::app_input::last()),
            app_click_ms: input(ottospace_mac::app_input::last_click()),
            ..Sample::default()
        };
        let frozen = HISTORY.lock().is_ok_and(|history| judge(history.back(), &last));
        save(Why::Asked, frozen);
    }
}

/// `ottospace freeze [--picture]`: asks the running app for its history, samples it for 2 s, and
/// with `--picture` takes a picture of its window, all in `<home>/freezes/`. For a frozen window:
/// run it from another terminal before mending the freeze.
pub(crate) fn command(args: &[String]) -> ! {
    let picture = args.iter().any(|a| a == "--picture");
    let Some(dir) = folder() else { fail("no ottospace home") };
    // The running app's, as `<home>/running` says: another instance with this home leaves it.
    let pid = config::get().home.as_deref().and_then(crate::running::recorded).map_or(String::new(), |p| p.to_string());
    let before = Instant::now();
    if let Err(err) = config::write_private(&dir, ASK, pid.as_bytes()) {
        fail(&format!("cannot ask: {err}"));
    }
    // The watchdog answers within a second, the main thread frozen or not.
    let (saved, body) = loop {
        // The asked instance's answer, by its pid when `running` named one.
        let answer = newest_asked(&dir, before).and_then(|path| {
            let body: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            let theirs = body["pid"].as_u64().map(|p| p.to_string());
            (pid.is_empty() || theirs.as_deref() == Some(pid.as_str())).then_some((path, body))
        });
        if let Some(answer) = answer {
            break answer;
        }
        if before.elapsed() > Duration::from_secs(3) {
            let _ = std::fs::remove_file(dir.join(ASK));
            fail("no ottospace answered: is it running, with this home?");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stem = saved.with_extension("");
    println!("{}", saved.display());
    if let Some(pid) = body["pid"].as_u64() {
        let out = stem.with_extension("sample.txt");
        let ok = std::process::Command::new("/usr/bin/sample")
            .args([pid.to_string().as_str(), "2", "-file"])
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            private(&out);
            println!("{}", out.display());
        } else {
            eprintln!("sample failed");
        }
    }
    if picture && let Some(window) = body["window"].as_i64().filter(|w| *w > 0) {
        let out = stem.with_extension("png");
        let ok = std::process::Command::new("/usr/sbin/screencapture")
            .args(["-x", "-o", &format!("-l{window}")])
            .arg(&out)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            private(&out);
            println!("{}", out.display());
        } else {
            eprintln!("picture failed");
        }
    }
    std::process::exit(0)
}

/// The newest `-asked.json` in `dir` saved since `since`.
fn newest_asked(dir: &Path, since: Instant) -> Option<PathBuf> {
    let since = std::time::SystemTime::now() - since.elapsed();
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with("-asked.json"))
        .filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m >= since))
        .map(|e| e.path())
        .max()
}

/// Yours alone (0600), as the history beside it.
fn private(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

fn fail(why: &str) -> ! {
    eprintln!("ottospace freeze: {why}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: u64) -> Sample {
        Sample { t, ..Sample::default() }
    }

    #[test]
    fn the_history_keeps_the_last_ten_seconds() {
        let mut history = VecDeque::new();
        for t in (0..=20_000).step_by(250) {
            push(&mut history, at(t));
        }
        assert_eq!(history.front().map(|s| s.t), Some(10_000));
        assert_eq!(history.back().map(|s| s.t), Some(20_000));
    }

    #[test]
    fn a_mend_is_judged_by_the_tick_before_it() {
        // Typed 2 s before ⌘-Tab, nothing shown since; activation then drew a frame.
        let before = Sample { shown_ms: Some(3_000), app_key_ms: Some(1_800), visible: 1, ..at(10_000) };
        let last = Sample { shown_ms: Some(5), ..at(10_200) };
        assert!(judge(Some(&before), &last));
        // A frame came after the key: it drew.
        assert!(!judge(Some(&Sample { shown_ms: Some(1_000), ..before.clone() }), &last));
        // An hour idle, then the click that activates it: no sign.
        let idle = Sample { shown_ms: Some(3_600_000), app_click_ms: Some(3_600_000), ..at(0) };
        assert!(!judge(Some(&idle), &Sample { app_click_ms: Some(5), ..at(3_600_000) }));
        // A hidden window owing a frame (output in a covered pane), brought back: no sign.
        let hidden = Sample { wants: 1, visible: 0, shown_ms: Some(60_000), ..at(0) };
        assert!(!judge(Some(&hidden), &at(300)));
        // Shown, owing a frame, none for a second: frozen.
        assert!(judge(Some(&Sample { visible: 1, ..hidden }), &at(300)));
        assert!(!judge(None, &last));
    }

    #[test]
    fn modes_are_numbers() {
        assert_eq!(mode_code(Some("kCFRunLoopDefaultMode")), 0);
        assert_eq!(mode_code(Some("NSEventTrackingRunLoopMode")), 1);
        assert_eq!(mode_code(None), 3);
        assert_eq!(mode_code(Some("anything")), 4);
    }

    #[test]
    fn a_saved_file_says_each_sample_as_an_age() {
        let body = file_body(Why::Resized, true, 5_000, vec![at(4_000), at(4_750)]);
        assert_eq!(body["why"], "resized");
        assert_eq!(body["samples"][0]["t"], 1_000);
        assert_eq!(body["samples"][1]["t"], 250);
    }

    #[test]
    fn only_the_newest_files_stay() {
        let names: Vec<String> = (0..25).map(|t| format!("{}-resized.json", 1_000 + t)).collect();
        let ours = names.into_iter().chain(["1999-asked.sample.txt".into(), "notes.json".into()]);
        let mut old = old_stems(ours.collect());
        old.sort();
        assert_eq!(old, (0..5).map(|t| format!("{}-resized", 1_000 + t)).collect::<Vec<_>>());
    }
}
