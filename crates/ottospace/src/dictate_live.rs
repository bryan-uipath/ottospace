//! Dictation's real sound: the microphone (`ottospace_mac::mic`) fed to the recogniser the
//! settings choose (`ear.rs`), as transcripts feed an app's sound (`listen_live.rs`).
//! What it says and the sound's level wait here, on the audio and recogniser threads, until the
//! shell's loop takes them (`wake::post`). Never in a test run: there the words are a fixture.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ottospace_mac::mic::Mic;
use ottospace_mac::speech;

use crate::ear::{Ear, Recogniser};
use crate::{listen_live, listen_meter};

/// The level wakes the loop at most this often (ms); words and the end wake it at once.
const LEVEL_EVERY_MS: u64 = 50;
/// How long a start waits for the system's answer about the model.
const INSTALL_WAIT: std::time::Duration = std::time::Duration::from_secs(3);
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
}

impl Closing {
    pub(crate) fn take(&self) -> Taken {
        take(&self.taken)
    }
}

/// The mic open for dictation `id`.
pub(crate) struct LiveMic {
    pub(crate) id: String,
    taken: Shared,
    mic: Mic,
    recogniser: Arc<Recogniser>,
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

impl LiveMic {
    /// Opens the mic and the recogniser for dictation `id`, or says why not. The model missing:
    /// the system is asked to download it, and this start fails saying so. `stop` set meanwhile
    /// (the key let go): nothing heard after it is kept. Off the main thread: the permission's
    /// question and the recogniser wait on the system.
    pub(crate) fn open(id: String, stop: Arc<AtomicBool>, ear: Ear) -> Result<LiveMic, String> {
        let taken = Shared::default();
        let fed = Arc::new(Mutex::new(Fed::Waiting(Vec::new())));
        let (into, feed) = (taken.clone(), fed.clone());
        let posted = AtomicU64::new(0);
        let gone = taken.clone();
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        // A cold model loads for seconds, never with the mic open: this press starts it and says so.
        if let Some(files) = ear.files().filter(|files| ear.cold() && files.present()) {
            std::thread::spawn(move || drop(ear.warm()));
            return Err(format!("the {} model is loading: dictate again in a moment", files.name));
        }
        let stopped = stop.clone();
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
            move || {
                if let Ok(mut taken) = gone.lock() {
                    taken.failed = Some("the microphone changed: dictate again".into());
                }
                ottospace_mac::wake::post();
            },
        )
        .map_err(|why| why.to_string())?;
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
        let recogniser = Recogniser::new(ear, mic.rate, heard, |_| {})?;
        let recogniser = Arc::new(recogniser);
        if let Ok(mut fed) = fed.lock() {
            if let Fed::Waiting(waiting) = &*fed {
                recogniser.feed(waiting);
            }
            *fed = Fed::To(recogniser.clone());
        }
        Ok(LiveMic { id, taken, mic, recogniser })
    }

    pub(crate) fn take(&self) -> Taken {
        take(&self.taken)
    }

    /// The mic closes, then the recogniser's input ends: its last words come, then `finished`.
    /// Off the main thread: both wait on the system.
    pub(crate) fn close(self, cx: &gpui::App) -> Closing {
        let LiveMic { id, taken, mic, recogniser } = self;
        cx.background_executor()
            .spawn(async move {
                drop(mic);
                drop(recogniser);
            })
            .detach();
        Closing { id, taken }
    }
}
