//! The recogniser a start uses, as the core chooses it (`speech::engine`): Apple's or Whisper's
//! (`whisper.rs`), fed alike and answering alike. Transcripts and dictation both start one.

use ottospace_core::features::Features;
use ottospace_core::speech::{self, Engine, Model};
use ottospace_mac::speech::{self as apple, Heard};

use crate::{event_log, speech_helper, whisper};

/// Which recogniser: read on the main thread at a start, then carried to the threads that wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ear {
    Apple,
    Whisper(Model),
}

impl Ear {
    /// The one the settings and the flags choose now.
    pub(crate) fn chosen(features: &Features) -> Result<Ear, String> {
        let settings = crate::config::live();
        match speech::engine(settings.speech.as_ref(), features) {
            Engine::Apple => Ok(Ear::Apple),
            Engine::Whisper => speech::whisper_model(settings.speech.as_ref()).map(Ear::Whisper),
        }
    }
}

pub(crate) enum Recogniser {
    Apple(apple::Recogniser),
    /// Apple's, in a child process of its own (`speech_helper`).
    Helper(speech_helper::Recogniser),
    Whisper(whisper::Recogniser),
}

impl Recogniser {
    /// A recogniser of `rate` Hz mono samples, or why not. Waits on the system or the model's
    /// load: off the main thread. `log` gets the code of a failed Apple start (`NotStarted::code`).
    pub(crate) fn new(
        ear: Ear,
        rate: f64,
        on: impl Fn(Heard) + Send + Sync + 'static,
        log: impl FnOnce(String),
    ) -> Result<Self, String> {
        match ear {
            Ear::Apple => apple::Recogniser::new(None, rate, on).map(Recogniser::Apple).map_err(|why| {
                log(why.code());
                format!("the recogniser did not start: {why}")
            }),
            Ear::Whisper(model) => {
                whisper::Recogniser::new(model, rate, on).map(Recogniser::Whisper).inspect_err(|why| {
                    event_log::event("whisper_failed", serde_json::json!({ "model": model.name, "why": why }));
                })
            }
        }
    }

    /// As `new`, but Apple's runs in a child process (`speech_helper`): a transcript's.
    pub(crate) fn apart(
        ear: Ear,
        rate: f64,
        on: impl Fn(Heard) + Send + Sync + 'static,
        log: impl FnOnce(String),
    ) -> Result<Self, String> {
        match ear {
            Ear::Apple => speech_helper::Recogniser::new(rate, on, log).map(Recogniser::Helper),
            Ear::Whisper(_) => Self::new(ear, rate, on, log),
        }
    }

    pub(crate) fn feed(&self, samples: &[f32]) {
        match self {
            Recogniser::Apple(apple) => apple.feed(samples),
            Recogniser::Helper(helper) => helper.feed(samples),
            Recogniser::Whisper(whisper) => whisper.feed(samples),
        }
    }
}
