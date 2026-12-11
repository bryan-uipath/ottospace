//! Which speech to text hears transcripts and dictation: Apple's (`SpeechAnalyzer`) or Whisper's
//! (whisper.cpp, `whisper` flag), and Whisper's models, each downloaded once by the user's own start.

use serde::Deserialize;

use crate::features::{Feature, Features};

/// The settings' `speech`: `{"engine": "whisper", "whisper_model": "large-v3-turbo-q5_0"}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speech {
    /// `apple` (default) or `whisper` (only with the `whisper` flag on).
    #[serde(default)]
    pub engine: Option<Engine>,
    /// A name of `MODELS`. Default: `DEFAULT_MODEL`.
    #[serde(default)]
    pub whisper_model: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    #[default]
    Apple,
    Whisper,
}

/// A Whisper model ottospace may download: its file on Hugging Face and the file's SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

impl Model {
    /// `ggml-base.en.bin`.
    pub fn file(&self) -> String {
        format!("ggml-{}.bin", self.name)
    }

    pub fn url(&self) -> String {
        format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}", self.file())
    }

    /// English only: told the language, it detects none.
    pub fn english(&self) -> bool {
        self.name.ends_with(".en")
    }
}

/// Multilingual and fast on Apple silicon: large-v3-turbo, quantised.
pub const DEFAULT_MODEL: &str = "large-v3-turbo-q5_0";

/// Read from Hugging Face's listing, 2026-12-10.
pub const MODELS: [Model; 8] = [
    Model {
        name: "base.en",
        bytes: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
    },
    Model {
        name: "base",
        bytes: 147_951_465,
        sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    },
    Model {
        name: "small.en",
        bytes: 487_614_201,
        sha256: "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
    },
    Model {
        name: "small",
        bytes: 487_601_967,
        sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    },
    Model {
        name: "medium.en",
        bytes: 1_533_774_781,
        sha256: "cc37e93478338ec7700281a7ac30a10128929eb8f427dda2e865faa8f6da4356",
    },
    Model {
        name: "large-v3-turbo-q5_0",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
    Model {
        name: "large-v3-turbo-q8_0",
        bytes: 874_188_075,
        sha256: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
    },
    Model {
        name: "large-v3-turbo",
        bytes: 1_624_555_275,
        sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    },
];

pub fn model(name: &str) -> Option<Model> {
    MODELS.into_iter().find(|model| model.name == name)
}

/// What hears speech: Whisper only while its flag is on and the settings ask for it.
pub fn engine(speech: Option<&Speech>, features: &Features) -> Engine {
    let asked = speech.and_then(|speech| speech.engine).unwrap_or_default();
    if asked == Engine::Whisper && features.on(Feature::Whisper) { Engine::Whisper } else { Engine::Apple }
}

/// The Whisper model the settings name, or the default.
pub fn whisper_model(speech: Option<&Speech>) -> Result<Model, String> {
    let name = speech.and_then(|speech| speech.whisper_model.as_deref()).unwrap_or(DEFAULT_MODEL);
    model(name).ok_or_else(|| {
        let names: Vec<&str> = MODELS.iter().map(|model| model.name).collect();
        format!("speech.whisper_model: {name:?} is not a model: the models are {}", names.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(engine: Engine) -> Speech {
        Speech { engine: Some(engine), whisper_model: None }
    }

    #[test]
    fn whisper_hears_only_with_its_flag_on_and_asked_for() {
        let on = Features::all();
        let off = on.with(Feature::Whisper, false);
        assert_eq!(engine(Some(&asks(Engine::Whisper)), &on), Engine::Whisper);
        assert_eq!(engine(Some(&asks(Engine::Whisper)), &off), Engine::Apple);
        assert_eq!(engine(Some(&asks(Engine::Apple)), &on), Engine::Apple);
        assert_eq!(engine(None, &on), Engine::Apple);
    }

    #[test]
    fn the_model_is_the_default_or_a_named_one() {
        assert_eq!(whisper_model(None).map(|model| model.name), Ok(DEFAULT_MODEL));
        let named = Speech { engine: None, whisper_model: Some("base.en".into()) };
        let model = whisper_model(Some(&named)).expect("a model");
        assert!(model.english());
        assert_eq!(model.url(), "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin");
        let wrong = Speech { engine: None, whisper_model: Some("huge".into()) };
        assert!(whisper_model(Some(&wrong)).is_err_and(|why| why.contains("base.en")));
    }

    #[test]
    fn every_model_has_a_checksum() {
        for model in MODELS {
            assert_eq!(model.sha256.len(), 64, "{}", model.name);
            assert!(model.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
