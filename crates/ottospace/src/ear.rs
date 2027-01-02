//! The recogniser a start uses, as the core chooses it (`speech::engine`): Apple's, Whisper's
//! (`whisper.rs`) or Parakeet's (`parakeet.rs`), fed alike and answering alike. Transcripts and dictation both start one.

use ottospace_core::features::Features;
use ottospace_core::speech::{self, Engine, Model};
use ottospace_mac::speech::Heard;

use crate::{event_log, model_files, parakeet, speech_helper, whisper};

/// Which recogniser: read on the main thread at a start, then carried to the threads that wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ear {
    Apple,
    Whisper(Model),
    Parakeet,
}

impl Ear {
    /// The one the settings and the flags choose now.
    pub(crate) fn chosen(features: &Features) -> Result<Ear, String> {
        Ear::of(speech::engine(crate::config::live().speech.as_ref(), features))
    }

    /// `engine`'s, with the settings' model.
    pub(crate) fn of(engine: Engine) -> Result<Ear, String> {
        match engine {
            Engine::Apple => Ok(Ear::Apple),
            Engine::Whisper => speech::whisper_model(crate::config::live().speech.as_ref()).map(Ear::Whisper),
            // Checked before its 632 MB download: a build before Swift 6.2 has a stub.
            Engine::Parakeet if !ottospace_mac::parakeet::available() => {
                Err("this build has no Parakeet: it needs Swift 6.2 (Xcode 26) to build".into())
            }
            Engine::Parakeet => Ok(Ear::Parakeet),
        }
    }

    /// Its model is not loaded yet: a start would wait on it for seconds. Apple's is the system's.
    pub(crate) fn cold(self) -> bool {
        match self {
            Ear::Apple => false,
            Ear::Whisper(model) => !whisper::loaded(model),
            Ear::Parakeet => !parakeet::is_loaded(),
        }
    }

    /// Loads its model and keeps it. Waits: off the main thread.
    pub(crate) fn warm(self) -> Result<(), String> {
        match self {
            Ear::Apple => Ok(()),
            Ear::Whisper(model) => whisper::warm(model),
            Ear::Parakeet => parakeet::warm(),
        }
    }

    /// The model ottospace downloads for it; Apple's is the system's.
    pub(crate) fn files(self) -> Option<model_files::Model> {
        match self {
            Ear::Apple => None,
            Ear::Whisper(model) => Some(whisper::files(model)),
            Ear::Parakeet => Some(parakeet::files()),
        }
    }
}

pub(crate) enum Recogniser {
    /// Apple's, in a child process of its own (`speech_helper`): this one's view of the model can go stale.
    Apple(speech_helper::Recogniser),
    Whisper(whisper::Recogniser),
}

impl Recogniser {
    /// A recogniser of `rate` Hz mono samples, or why not. Waits on the system or the model's
    /// load: off the main thread. `dictated`: the user's words alone, so Parakeet gets faint ones too. `log` gets the code of a failed Apple start (`NotStarted::code`).
    pub(crate) fn new(
        ear: Ear,
        rate: f64,
        dictated: bool,
        on: impl Fn(Heard) + Send + Sync + 'static,
        log: impl FnOnce(String),
    ) -> Result<Self, String> {
        match ear {
            Ear::Apple => speech_helper::Recogniser::new(rate, on, log).map(Recogniser::Apple),
            Ear::Whisper(model) => {
                whisper::Recogniser::new(model, rate, on).map(Recogniser::Whisper).inspect_err(|_| {
                    event_log::event("whisper_failed", serde_json::json!({ "model": model.name }));
                })
            }
            // No why: FluidAudio's error may name a path. The user's notice has it.
            Ear::Parakeet => parakeet::recogniser(rate, dictated, on).map(Recogniser::Whisper).inspect_err(|_| {
                event_log::event("parakeet_failed", serde_json::json!({ "model": speech::PARAKEET_FOLDER }))
            }),
        }
    }

    pub(crate) fn feed(&self, samples: &[f32]) {
        match self {
            Recogniser::Apple(apple) => apple.feed(samples),
            Recogniser::Whisper(whisper) => whisper.feed(samples),
        }
    }

    /// `samples` whole, then its input ends.
    pub(crate) fn finish(self, samples: &[f32]) {
        match self {
            Recogniser::Apple(apple) => samples.chunks(4_800).for_each(|buffer| apple.feed(buffer)),
            Recogniser::Whisper(whisper) => whisper.finish(samples),
        }
    }
}
