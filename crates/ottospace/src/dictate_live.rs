//! Dictation's real sound: the microphone (`ottospace_mac::mic`) fed to the recogniser the
//! settings choose (`ear.rs`), as transcripts feed an app's sound (`listen_live.rs`).
//! What it says and the sound's level wait here, on the audio and recogniser threads, until the
//! shell's loop takes them (`wake::post`). Never in a test run: there the words are a fixture.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ottospace_mac::mic::Mic;
use ottospace_mac::speech;
use serde_json::json;

use crate::dictate_media::Paused;
use crate::ear::{Ear, Recogniser};
use crate::{listen_live, listen_meter};

/// The level wakes the loop at most this often (ms); words and the end wake it at once.
const LEVEL_EVERY_MS: u64 = 50;
/// How long a start waits for the system's answer about the model.
const INSTALL_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
/// How long a cold Whisper or Parakeet model may load, the mic open and heard meanwhile.
pub(crate) const LOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
/// Kept, the mic hears this long past the release: a word's end is said as the key goes up, and
/// the last buffer (about 100 ms) is not in yet. Cut by 200 ms, "ls" comes back another word.
pub(crate) const TAIL: std::time::Duration = std::time::Duration::from_millis(150);
/// Why an open let go of before it finished says nothing: the user's own stop.
pub(crate) const STOPPED: &str = "stopped while opening";

/// What came since the loop last looked.
#[derive(Default)]
pub(crate) struct Taken {
    /// Each result: settled words (a final line), or the guess (a volatile one), as
    /// `Action::DictateHeard` takes them.
    pub(crate) said: Vec<(String, String)>,
    /// The last buffer's level (RMS).
    pub(crate) level: Option<f32>,
    pub(crate) failed: Option<String>,
    /// The recogniser's last word: after the mic closed, nothing more comes.
    pub(crate) finished: bool,
}

type Shared = Arc<Mutex<Taken>>;

/// What a closed mic leaves: its last words, then `finished`.
pub(crate) struct Closing {
    pub(crate) id: String,
    taken: Shared,
    pub(crate) making: Making,
}

impl Closing {
    pub(crate) fn take(&self) -> Taken {
        take(&self.taken)
    }
}

/// The recogniser still being made (a cold model loading), and that model's name.
#[derive(Clone)]
pub(crate) struct Making {
    pub(crate) on: Arc<AtomicBool>,
    model: Option<&'static str>,
    /// What the mic heard before a recogniser made after the close, in ms (`hear`).
    backlog_ms: Arc<AtomicU64>,
}

impl Making {
    /// The sound a recogniser made after the close was fed at once, at most `LOAD_WAIT`'s worth.
    pub(crate) fn backlog(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.backlog_ms.load(Ordering::Relaxed)).min(LOAD_WAIT)
    }

    /// The model loading, while it does: `Parakeet`.
    pub(crate) fn loading(&self) -> Option<&'static str> {
        self.model.filter(|_| self.on.load(Ordering::Relaxed))
    }
}

/// The mic open for dictation `id`; its recogniser fed once made (`hear`).
pub(crate) struct LiveMic {
    pub(crate) id: String,
    taken: Shared,
    mic: Mic,
    /// Dropped after the mic: what played plays again.
    paused: Option<Paused>,
    fed: Arc<Mutex<Fed>>,
    /// Set, under `fed`'s lock, when the mic closes: a recogniser made after it ends at once.
    closed: Arc<AtomicBool>,
    pub(crate) making: Making,
}

fn take(taken: &Shared) -> Taken {
    taken.lock().map(|mut taken| std::mem::take(&mut *taken)).unwrap_or_default()
}

/// Apple's model, in or not. Not in by its status (also one on disk, at times): the system is
/// asked for it, and a quick answer settles it. A download under way fails at once; `stop` set
/// meanwhile (a chord) fails as the user's own stop.
pub(crate) fn model_in(stop: &AtomicBool, ear: Ear) -> Result<(), String> {
    const DOWNLOADING: &str = "Apple's speech model is downloading: dictate again once it is in";
    if listen_live::ready(ear)? {
        return Ok(());
    }
    // Whisper's or Parakeet's: the user's press downloads it, on a thread of its own; this press says so.
    if let Some(files) = ear.files() {
        return Err(crate::model_files::fetch(files));
    }
    // A new process's answers: this one's can go stale (`speech_helper`).
    if crate::speech_helper::status()? == speech::Status::Downloading {
        return Err(DOWNLOADING.into());
    }
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || drop(send.send(crate::speech_helper::install())));
    let until = std::time::Instant::now() + INSTALL_WAIT;
    loop {
        match answer.recv_timeout(std::time::Duration::from_millis(50)) {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(why)) => return Err(format!("Apple's speech model did not install: {why}")),
            Err(_) if stop.load(Ordering::Relaxed) => return Err(STOPPED.into()),
            Err(_) if std::time::Instant::now() < until => {}
            Err(_) => return Err(DOWNLOADING.into()),
        }
    }
}

/// Until the recogniser is made (it needs the mic's rate), the samples wait.
pub(crate) enum Fed {
    Waiting(Vec<f32>),
    To(Arc<Recogniser>),
}

/// Dictation's mic in the event log: opened, heard again after its input changed, lost or not opened. Never a word.
fn mic_event(fields: serde_json::Value) {
    crate::event_log::event("dictate_mic", fields);
}

impl LiveMic {
    /// Opens the mic for dictation `id`, or says why not, and starts its recogniser (`hear`). The
    /// model missing: the system is asked to download it, and this start fails saying so. `stop`
    /// set meanwhile (the key let go): nothing heard after it is kept. Off the main thread: the
    /// permission's question waits on the system.
    pub(crate) fn open(id: String, stop: Arc<AtomicBool>, ear: Ear) -> Result<LiveMic, String> {
        let taken = Shared::default();
        let fed = Arc::new(Mutex::new(Fed::Waiting(Vec::new())));
        let (into, feed) = (taken.clone(), fed.clone());
        let posted = AtomicU64::new(0);
        let gone = taken.clone();
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let stopped = stop.clone();
        let asked = std::time::Instant::now();
        let mic = Mic::open(
            move |samples, _| {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                match feed.lock().as_deref_mut() {
                    Ok(Fed::To(recogniser)) => recogniser.feed(samples),
                    Ok(Fed::Waiting(waiting)) => waiting.extend_from_slice(samples),
                    Err(_) => {}
                }
                if let Ok(mut taken) = into.lock() {
                    taken.level = Some(listen_meter::rms(samples));
                }
                let now = crate::now_ms();
                if now.saturating_sub(posted.load(Ordering::Relaxed)) >= LEVEL_EVERY_MS {
                    posted.store(now, Ordering::Relaxed);
                    ottospace_mac::wake::post();
                }
            },
            |rate, ms| mic_event(json!({ "step": "again", "rate": rate as u64, "ms": ms })),
            move || {
                mic_event(json!({ "step": "lost" }));
                if let Ok(mut taken) = gone.lock() {
                    taken.failed = Some("the microphone changed: dictate again".into());
                }
                ottospace_mac::wake::post();
            },
        )
        .map_err(|why| {
            mic_event(json!({ "step": "failed", "why": format!("{why:?}") }));
            why.to_string()
        })?;
        let ms = asked.elapsed().as_millis() as u64;
        mic_event(json!({ "step": "open", "rate": mic.rate as u64, "ms": ms }));
        // Let go while macOS asked for the mic: nothing to pause for.
        let paused = if stop.load(Ordering::Relaxed) { None } else { Paused::start() };
        // After the mic: it hears while the model is checked.
        model_in(&stop, ear)?;
        let into = taken.clone();
        let heard = move |said: speech::Heard| {
            if let Ok(mut taken) = into.lock() {
                match said {
                    speech::Heard::Line { text, is_final: true, .. } => taken.said.push((text, String::new())),
                    speech::Heard::Line { text, .. } => taken.said.push((String::new(), text)),
                    speech::Heard::Failed(why) => taken.failed = Some(format!("the recogniser: {why}")),
                    speech::Heard::Finished => taken.finished = true,
                }
            }
            ottospace_mac::wake::post();
        };
        // A cold model loads for seconds: the mic hears meanwhile, its samples kept for the recogniser.
        let model = ear.files().filter(|_| ear.cold()).map(|files| files.name);
        let making = Making { on: Arc::new(AtomicBool::new(true)), model, backlog_ms: Arc::default() };
        let closed = Arc::new(AtomicBool::new(false));
        let (rate, fed_to, closed_to, made, failed) =
            (mic.rate, fed.clone(), closed.clone(), making.clone(), taken.clone());
        std::thread::Builder::new()
            .name("dictate-ear".into())
            .spawn(move || {
                if let Err(why) = hear(ear, rate, heard, &fed_to, &closed_to, &made.backlog_ms)
                    && let Ok(mut taken) = failed.lock()
                {
                    // No recogniser: nothing more comes.
                    taken.failed = Some(why);
                    taken.finished = true;
                }
                made.on.store(false, Ordering::Relaxed);
                ottospace_mac::wake::post();
            })
            .map_err(|why| format!("the recogniser's thread did not start: {why}"))?;
        Ok(LiveMic { id, taken, mic, paused, fed, closed, making })
    }

    pub(crate) fn take(&self) -> Taken {
        take(&self.taken)
    }

    /// The mic closes (`kept`: after `TAIL`), then the recogniser's input ends: its last words come,
    /// then `finished`.
    /// Off the main thread: both wait on the system.
    pub(crate) fn close(self, kept: bool, cx: &gpui::App) -> Closing {
        let LiveMic { id, taken, mic, paused, fed, closed, making } = self;
        cx.background_executor()
            .spawn(async move {
                if kept {
                    std::thread::sleep(TAIL);
                }
                drop(mic);
                drop(paused);
                // The recogniser let go: its input ends.
                let recogniser = fed.lock().ok().and_then(|mut fed| {
                    closed.store(true, Ordering::Relaxed);
                    match std::mem::replace(&mut *fed, Fed::Waiting(Vec::new())) {
                        Fed::To(recogniser) => Some(recogniser),
                        waiting => {
                            *fed = waiting;
                            None
                        }
                    }
                });
                drop(recogniser);
            })
            .detach();
        Closing { id, taken, making }
    }
}

/// Makes the recogniser, a cold model's load waited on at most `LOAD_WAIT`, and feeds it what the
/// mic heard meanwhile. The mic closed already: it ends at once, its last words still to come.
fn hear(
    ear: Ear,
    rate: f64,
    heard: impl Fn(speech::Heard) + Send + Sync + 'static,
    fed: &Mutex<Fed>,
    closed: &AtomicBool,
    backlog_ms: &AtomicU64,
) -> Result<(), String> {
    if let Some(files) = ear.files().filter(|_| ear.cold()) {
        let late = format!("the {} model took too long to load: dictate again in a moment", files.name);
        within(move || ear.warm(), LOAD_WAIT, late)?;
    }
    let recogniser = Arc::new(Recogniser::new(ear, rate, true, heard, |_| {})?);
    let mut fed = fed.lock().map_err(|_| "the microphone's lock is poisoned".to_string())?;
    if let Fed::Waiting(waiting) = std::mem::replace(&mut *fed, Fed::Waiting(Vec::new())) {
        recogniser.feed(&waiting);
        if closed.load(Ordering::Relaxed) {
            backlog_ms.store((waiting.len() as f64 * 1000. / rate) as u64, Ordering::Relaxed);
        }
    }
    if !closed.load(Ordering::Relaxed) {
        *fed = Fed::To(recogniser);
    }
    Ok(())
}

/// `load` on a thread of its own, waited on at most `wait`; past it, `late` (the load goes on).
fn within(
    load: impl FnOnce() -> Result<(), String> + Send + 'static,
    wait: std::time::Duration,
    late: String,
) -> Result<(), String> {
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("dictate-load".into())
        .spawn(move || drop(send.send(load())))
        .map_err(|why| format!("the model's thread did not start: {why}"))?;
    answer.recv_timeout(wait).unwrap_or(Err(late))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_load_is_waited_on_until_it_ends() {
        let loaded = within(|| Ok(()), Duration::from_secs(5), "late".into());
        assert_eq!(loaded, Ok(()));
        let failed = within(|| Err("damaged".into()), Duration::from_secs(5), "late".into());
        assert_eq!(failed, Err("damaged".into()));
    }

    #[test]
    fn a_load_past_its_wait_says_so() {
        let slow = || {
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        };
        assert_eq!(within(slow, Duration::from_millis(20), "late".into()), Err("late".into()));
    }
}
