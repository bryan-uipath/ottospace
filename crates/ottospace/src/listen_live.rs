//! A transcript's real sound: the source pane's app's audio by ScreenCaptureKit
//! (`ottospace_mac::app_audio`), and with `transcribe_mic` the user's microphone
//! (`ottospace_mac::mic`, its lines `me`), each fed to its own recogniser the settings choose (`ear.rs`): Apple's
//! on-device one (`ottospace_mac::speech`), or Whisper (`whisper.rs`).
//! What the recogniser says and the sound's level wait here, on SCK's and the recogniser's
//! threads, until the shell's next frame takes them (`listen.rs`): lines in its fixed-tick batch,
//! the level for the meter alone.
//!
//! In a test run only the app `OTTOSPACE_HOST_ONLY` names (the canary) is ever heard, and the
//! speech model is never downloaded.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::listen::{Heard, MicLost, Speaker};
use ottospace_mac::app_audio::{self, AppAudio};
use ottospace_mac::mic::{Mic, NotOpened};
use ottospace_mac::speech::{self, Status};

use crate::dictate_live::Fed;
use crate::ear::{Ear, Recogniser};
use crate::{event_log, listen_meter, whisper};

/// How often the log counts what the stream gave; no sound in the first, from an app that was
/// playing, is a `listen_quiet`.
const COUNTS: Duration = Duration::from_secs(10);
/// How often the app's helpers are looked for again (Zoom starts `aomhost` with a meeting).
const REFRESH: Duration = Duration::from_secs(5);

/// What the streams gave since the last frame.
#[derive(Default)]
pub(crate) struct Taken {
    pub(crate) lines: Vec<Heard>,
    /// The sound's level (RMS) of the last buffer, if one came.
    pub(crate) level: Option<f32>,
    /// Why the sound stopped coming, if it did.
    pub(crate) failed: Option<String>,
    /// Why the mic stopped being heard, if it did: the app's lines go on.
    pub(crate) mic_lost: Option<MicLost>,
}

/// The streams of one run (a start or a resume): its times count from 0.
pub(crate) struct Live {
    taken: Arc<Mutex<Taken>>,
    /// Dropped first: no more samples, then the recogniser's input ends.
    audio: Arc<AppAudio>,
    _recogniser: Arc<Recogniser>,
    /// The user's voice, its own recogniser: closed before it (field order).
    _mic: Option<(Mic, Arc<Recogniser>)>,
    counts: Arc<Counts>,
    /// When `counts` were last logged, and whether they ever were.
    counted: (Instant, bool),
    refreshed: Instant,
}

/// What came since the last `COUNTS`: buffers, those with sound, the recogniser's final lines.
#[derive(Default)]
struct Counts {
    buffers: AtomicUsize,
    loud: AtomicUsize,
    lines: AtomicUsize,
}

impl Drop for Live {
    /// The stream stops here, though a refresh still holds it.
    fn drop(&mut self) {
        self.audio.stop();
    }
}

/// The log's line for a stream that started: the app's bundle id and how many pids it hears.
fn log_start(audio: &AppAudio) {
    let fields = serde_json::json!({
        "bundle": audio.bundle, "pids": audio.heard(), "playing": audio.playing, "unoffered": audio.unoffered,
    });
    event_log::event("listen_audio", fields);
}

/// `fields` with the app's age and its Mach ports: a speech service unreachable after hours
/// (`speech::NotStarted::Unreachable`) may be a leak.
fn process_fields(mut fields: serde_json::Value) -> serde_json::Value {
    fields["up_min"] = (crate::loop_ms() / 60_000).into();
    fields["ports"] = speech::ports().into();
    fields
}

/// Why `pid` may not be heard in this run: a test run hears only the app it names.
pub(crate) fn refusal(pid: i32) -> Option<&'static str> {
    let host_only: Option<i32> = std::env::var("OTTOSPACE_HOST_ONLY").ok().and_then(|pid| pid.parse().ok());
    let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
    (test_run && host_only != Some(pid)).then_some("a test run hears only the app OTTOSPACE_HOST_ONLY names")
}

/// Whether this Mac has the recogniser, asked of the system (it waits: off the main thread).
/// None in a test run that hears no app.
pub(crate) fn available() -> Option<bool> {
    let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
    if test_run && std::env::var_os("OTTOSPACE_HOST_ONLY").is_none() {
        return None;
    }
    Some(speech::status(None) != Status::Absent)
}

/// The model is ready, or why not: `Ok(false)` when it must be downloaded first. Off the main thread.
pub(crate) fn ready(ear: Ear) -> Result<bool, String> {
    if let Ear::Whisper(model) = ear {
        let present = whisper::present(model);
        if std::env::var_os("OTTOSPACE_E2E").is_some() && !present {
            return Err("the whisper model is not here (a test run downloads none)".into());
        }
        return Ok(present);
    }
    let status = speech::status(None);
    event_log::event("speech_ready", process_fields(serde_json::json!({ "status": format!("{status:?}") })));
    match status {
        Status::Installed => Ok(true),
        Status::NotInstalled | Status::Downloading => {
            if std::env::var_os("OTTOSPACE_E2E").is_some() {
                Err("the speech model is not installed (a test run downloads none)".into())
            } else {
                Ok(false)
            }
        }
        Status::Unsupported => Err("the system's language has no speech model".into()),
        Status::Unavailable => Err("this Mac cannot run Apple's speech recogniser".into()),
        Status::Absent => Err(ottospace_core::listen::NO_SOURCE.into()),
    }
}

/// Asks the system to download the model (Whisper's: downloads it), and waits for it. Off the main thread.
pub(crate) fn install(ear: Ear) -> Result<(), String> {
    if let Ear::Whisper(model) = ear {
        return whisper::download(model);
    }
    let (send, receive) = std::sync::mpsc::channel();
    speech::install(None, move |done| {
        let _ = send.send(done);
    });
    receive.recv().map_err(|_| "the download did not answer".to_string())?
}

impl Live {
    /// Hears the app of `pid`: its audio to the recogniser; with `mic`, the user's microphone to a
    /// second one. Off the main thread: both wait on the system.
    pub(crate) fn start(pid: i32, ear: Ear, mic: bool) -> Result<Live, String> {
        let taken = Arc::new(Mutex::new(Taken::default()));
        let counts = Arc::new(Counts::default());
        let rate = f64::from(app_audio::RATE);
        let log = |why: speech::NotStarted| {
            event_log::event("listen_failed", process_fields(serde_json::json!({ "why": why.code() })));
        };
        // The mic first: its permission's question waits, and would shift the app's clock.
        let (mic_began, shift) = (Instant::now(), Arc::new(AtomicU64::new(0)));
        // The mic failing keeps the app's lines: the core is told, the transcript goes on without `me`.
        let mic = mic.then(|| hear_mic(ear, taken.clone(), counts.clone(), shift.clone())).and_then(|mic| {
            let lost = |why: &MicLost| lose_mic(&taken, *why);
            mic.inspect_err(lost).ok()
        });
        let heard = said(Speaker::Them, taken.clone(), counts.clone(), Arc::default());
        let recogniser = Recogniser::new(ear, rate, heard, log)?;
        let recogniser = Arc::new(recogniser);
        let (into, fed) = (taken.clone(), recogniser.clone());
        let counted = counts.clone();
        let samples = move |samples: &[f32], _: Option<f64>| {
            fed.feed(samples);
            let level = listen_meter::rms(samples);
            counted.buffers.fetch_add(1, Ordering::Relaxed);
            if level >= listen_meter::SOUND {
                counted.loud.fetch_add(1, Ordering::Relaxed);
            }
            if let Ok(mut taken) = into.lock() {
                taken.level = Some(level);
            }
        };
        let into = taken.clone();
        let stopped = move |why: String| {
            if let Ok(mut taken) = into.lock() {
                taken.failed = Some(why);
            }
        };
        let audio = AppAudio::start(pid, samples, stopped)?;
        log_start(&audio);
        let (audio, began) = (Arc::new(audio), Instant::now());
        // `me`'s clock started this much before `them`'s: its lines count from the app's start.
        shift.store(began.saturating_duration_since(mic_began).as_millis() as u64, Ordering::Relaxed);
        let counted = (began, false);
        Ok(Live { taken, audio, _recogniser: recogniser, _mic: mic, counts, counted, refreshed: began })
    }

    /// On the transcript's tick: every `COUNTS`, logs what the stream gave, and after the first
    /// an app that played at the start and gave no sound; every `REFRESH`, the stream to name
    /// the app's helpers again by (`refresh`).
    pub(crate) fn tick(&mut self, now: Instant) -> Option<Arc<AppAudio>> {
        if now.saturating_duration_since(self.counted.0) >= COUNTS {
            let take = |count: &AtomicUsize| count.swap(0, Ordering::Relaxed);
            // `loud` before `buffers`, the samples' order backwards: never more loud than buffers.
            let (loud, buffers, lines) =
                (take(&self.counts.loud), take(&self.counts.buffers), take(&self.counts.lines));
            let bundle = &self.audio.bundle;
            let fields = serde_json::json!({ "bundle": bundle, "buffers": buffers, "loud": loud, "lines": lines });
            event_log::event("listen_counts", fields);
            if !self.counted.1 && self.audio.playing && loud == 0 {
                let fields = serde_json::json!({ "bundle": bundle, "pids": self.audio.heard(), "buffers": buffers });
                event_log::event("listen_quiet", fields);
            }
            self.counted = (now, true);
        }
        (now.saturating_duration_since(self.refreshed) >= REFRESH).then(|| {
            self.refreshed = now;
            self.audio.clone()
        })
    }

    /// What came since the last look.
    pub(crate) fn take(&self) -> Taken {
        self.taken.lock().map(|mut taken| std::mem::take(&mut *taken)).unwrap_or_default()
    }

    /// The lines that came since the last look and the mic's loss, the rest left for it.
    pub(crate) fn take_lines(&self) -> (Vec<Heard>, Option<MicLost>) {
        let take = |taken: &mut Taken| (std::mem::take(&mut taken.lines), taken.mic_lost.take());
        self.taken.lock().map(|mut taken| take(&mut taken)).unwrap_or_default()
    }

    /// The mic and its recogniser, given up: a lost one hears no more (dropped off the main thread).
    pub(crate) fn close_mic(&mut self) -> Option<(Mic, Arc<Recogniser>)> {
        self._mic.take()
    }
}

/// What a recogniser says, into `taken` as `from`'s lines, `shift` ms earlier. The mic's failing
/// is logged: the app's lines go on.
fn said(
    from: Speaker,
    taken: Arc<Mutex<Taken>>,
    counts: Arc<Counts>,
    shift: Arc<AtomicU64>,
) -> impl Fn(speech::Heard) + Send + Sync {
    move |said| {
        let Ok(mut taken) = taken.lock() else { return };
        match said {
            speech::Heard::Line { text, start_ms, is_final, .. } => {
                if is_final {
                    counts.lines.fetch_add(1, Ordering::Relaxed);
                }
                let start_ms = start_ms.saturating_sub(shift.load(Ordering::Relaxed));
                taken.lines.push(Heard { from, start_ms, text, is_final })
            }
            // `lose_mic` would lock `taken` again.
            speech::Heard::Failed(why) if from == Speaker::Me => {
                event_log::event("listen_mic_failed", serde_json::json!({ "why": why.to_string() }));
                event_log::event("listen_mic_lost", serde_json::json!({ "why": "Failed" }));
                taken.mic_lost = Some(MicLost::Failed);
            }
            speech::Heard::Failed(why) => taken.failed = Some(format!("the recogniser: {why}")),
            speech::Heard::Finished => {}
        }
    }
}

/// The user's microphone to a recogniser of its own, its lines `me`. Asks the user the first time.
fn hear_mic(
    ear: Ear,
    taken: Arc<Mutex<Taken>>,
    counts: Arc<Counts>,
    shift: Arc<AtomicU64>,
) -> Result<(Mic, Arc<Recogniser>), MicLost> {
    let waiting = Arc::new(Mutex::new(Fed::Waiting(Vec::new())));
    let fed = waiting.clone();
    let samples = move |samples: &[f32], _: f64| match fed.lock().as_deref_mut() {
        Ok(Fed::To(recogniser)) => recogniser.feed(samples),
        Ok(Fed::Waiting(kept)) => kept.extend_from_slice(samples),
        Err(_) => {}
    };
    // Another input (a headset plugged in): it hears no more; the app's lines go on.
    let into = taken.clone();
    let gone = move || lose_mic(&into, MicLost::Changed);
    let mic = Mic::open(samples, gone).map_err(|why| match why {
        NotOpened::Denied => MicLost::Denied,
        NotOpened::NoInput => MicLost::NoInput,
        NotOpened::TestRun | NotOpened::Failed => MicLost::Failed,
    })?;
    let recogniser =
        Recogniser::new(ear, mic.rate, said(Speaker::Me, taken, counts, shift), |_| {}).map_err(|why| {
            event_log::event("listen_mic_failed", serde_json::json!({ "why": why }));
            MicLost::Failed
        })?;
    let recogniser = Arc::new(recogniser);
    if let Ok(mut waiting) = waiting.lock() {
        if let Fed::Waiting(kept) = &*waiting {
            recogniser.feed(kept);
        }
        *waiting = Fed::To(recogniser.clone());
    }
    Ok((mic, recogniser))
}

/// The mic is heard no more: logged, and the core told on the next frame.
fn lose_mic(taken: &Mutex<Taken>, why: MicLost) {
    event_log::event("listen_mic_lost", serde_json::json!({ "why": format!("{why:?}") }));
    if let Ok(mut taken) = taken.lock() {
        taken.mic_lost = Some(why);
    }
}

/// Names `audio`'s app's helpers again, and logs a change. Waits on the system: off the main thread.
pub(crate) fn refresh(audio: &AppAudio) {
    if let Ok(Some(pids)) = audio.refresh() {
        event_log::event("listen_audio_filter", serde_json::json!({ "bundle": audio.bundle, "pids": pids }));
    }
}

/// A test run's ear on the app `OTTOSPACE_HOST_ONLY` names (`audio_probe_start`), with no
/// recogniser: each buffer's presentation time, length and level, to see whether an app's silence
/// comes as buffers or as none.
pub(crate) struct Probe {
    buffers: Arc<Mutex<Vec<serde_json::Value>>>,
    /// Why the system stopped the stream, if it did.
    failed: Arc<Mutex<Option<String>>>,
    _audio: AppAudio,
}

impl Probe {
    pub(crate) fn start() -> Result<Probe, String> {
        let pid = std::env::var("OTTOSPACE_HOST_ONLY").ok().and_then(|pid| pid.parse().ok());
        let pid = pid.ok_or("audio_probe_start hears only the app OTTOSPACE_HOST_ONLY names")?;
        let buffers = Arc::new(Mutex::new(Vec::new()));
        let into = buffers.clone();
        let heard = move |samples: &[f32], at: Option<f64>| {
            if let Ok(mut buffers) = into.lock() {
                let pts_ms = at.map(|at| at * 1_000.);
                let rms = listen_meter::rms(samples);
                buffers.push(serde_json::json!({ "pts_ms": pts_ms, "samples": samples.len(), "rms": rms }));
            }
        };
        let failed = Arc::new(Mutex::new(None));
        let why = failed.clone();
        let stopped = move |reason: String| {
            if let Ok(mut why) = why.lock() {
                *why = Some(reason);
            }
        };
        let audio = AppAudio::start(pid, heard, stopped)?;
        log_start(&audio);
        Ok(Probe { buffers, failed, _audio: audio })
    }

    /// Stops it: the buffers heard, in order, and why the system stopped it, if it did.
    pub(crate) fn stop(self) -> (Vec<serde_json::Value>, Option<String>) {
        let Probe { buffers, failed, _audio } = self;
        drop(_audio);
        let buffers = buffers.lock().map(|mut buffers| std::mem::take(&mut *buffers)).unwrap_or_default();
        (buffers, failed.lock().ok().and_then(|mut failed| failed.take()))
    }
}
