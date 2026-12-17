//! Which speech to text hears transcripts and dictation: Apple's (`SpeechAnalyzer`), Whisper's
//! (whisper.cpp, `whisper` flag) or Parakeet's (FluidAudio, `parakeet` flag), and their models, each
//! downloaded once by the user's own start.

use serde::Deserialize;

use crate::features::{Feature, Features};

/// The settings' `speech`: `{"engine": "whisper", "whisper_model": "large-v3-turbo-q5_0"}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speech {
    /// `apple` (default), `whisper` or `parakeet` (each only with its flag on).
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
    Parakeet,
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

/// What hears speech: Whisper or Parakeet only while its flag is on and the settings ask for it.
pub fn engine(speech: Option<&Speech>, features: &Features) -> Engine {
    match speech.and_then(|speech| speech.engine).unwrap_or_default() {
        Engine::Whisper if features.on(Feature::Whisper) => Engine::Whisper,
        Engine::Parakeet if features.on(Feature::Parakeet) => Engine::Parakeet,
        _ => Engine::Apple,
    }
}

/// A file of Parakeet's: its path in `PARAKEET_FOLDER`, its size and SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// The folder FluidAudio loads Parakeet TDT v3 from (its name is FluidAudio's).
pub const PARAKEET_FOLDER: &str = "parakeet-tdt-0.6b-v3";

/// The commit of `FluidInference/parakeet-tdt-0.6b-v3-coreml` the files are read from.
const PARAKEET_REVISION: &str = "7dd20fe6b1797d35f5e3307e8b1732d9a178edfe";

impl File {
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/{PARAKEET_REVISION}/{}",
            self.path
        )
    }
}

/// What FluidAudio 0.18.6 loads for v3 (int8 encoder, `JointDecisionv3`), read from Hugging Face, 2026-12-17.
pub const PARAKEET: [File; 21] = [
    File {
        path: "Decoder.mlmodelc/analytics/coremldata.bin",
        bytes: 243,
        sha256: "4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350",
    },
    File {
        path: "Decoder.mlmodelc/coremldata.bin",
        bytes: 554,
        sha256: "18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99",
    },
    File {
        path: "Decoder.mlmodelc/metadata.json",
        bytes: 3_427,
        sha256: "a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9",
    },
    File {
        path: "Decoder.mlmodelc/model.mil",
        bytes: 13_110,
        sha256: "ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35",
    },
    File {
        path: "Decoder.mlmodelc/weights/weight.bin",
        bytes: 23_604_992,
        sha256: "48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41",
    },
    File {
        path: "Encoder.mlmodelc/analytics/coremldata.bin",
        bytes: 243,
        sha256: "42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105",
    },
    File {
        path: "Encoder.mlmodelc/coremldata.bin",
        bytes: 485,
        sha256: "d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86",
    },
    File {
        path: "Encoder.mlmodelc/metadata.json",
        bytes: 2_921,
        sha256: "da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9",
    },
    File {
        path: "Encoder.mlmodelc/model.mil",
        bytes: 959_769,
        sha256: "ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808",
    },
    File {
        path: "Encoder.mlmodelc/weights/weight.bin",
        bytes: 445_187_200,
        sha256: "e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421",
    },
    File {
        path: "JointDecisionv3.mlmodelc/analytics/coremldata.bin",
        bytes: 243,
        sha256: "26def4bf73dd56d29dee21c8ef97cb8969e62f6120ed1adc91e46828e2737b6c",
    },
    File {
        path: "JointDecisionv3.mlmodelc/coremldata.bin",
        bytes: 521,
        sha256: "f5fc08b741400f0088492c9e839418b1e18522f19cba28d361dd030c5f398342",
    },
    File {
        path: "JointDecisionv3.mlmodelc/metadata.json",
        bytes: 3_453,
        sha256: "d9307211b9a37e0f0ac260c7660b1571a3de25841035cfdf9b58fd40425f890f",
    },
    File {
        path: "JointDecisionv3.mlmodelc/model.mil",
        bytes: 11_775,
        sha256: "be60732943389a047175111a83f8839f3eb39d4803adafa828a0871b2f39818d",
    },
    File {
        path: "JointDecisionv3.mlmodelc/weights/weight.bin",
        bytes: 12_642_764,
        sha256: "4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e",
    },
    File {
        path: "Preprocessor.mlmodelc/analytics/coremldata.bin",
        bytes: 243,
        sha256: "c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d",
    },
    File {
        path: "Preprocessor.mlmodelc/coremldata.bin",
        bytes: 486,
        sha256: "dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d",
    },
    File {
        path: "Preprocessor.mlmodelc/metadata.json",
        bytes: 2_841,
        sha256: "2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf",
    },
    File {
        path: "Preprocessor.mlmodelc/model.mil",
        bytes: 28_181,
        sha256: "4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93",
    },
    File {
        path: "Preprocessor.mlmodelc/weights/weight.bin",
        bytes: 491_072,
        sha256: "129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea",
    },
    File {
        path: "parakeet_vocab.json",
        bytes: 151_122,
        sha256: "7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735",
    },
];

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
    fn parakeet_hears_only_with_its_flag_on_and_asked_for() {
        let on = Features::all();
        assert_eq!(engine(Some(&asks(Engine::Parakeet)), &on), Engine::Parakeet);
        assert_eq!(engine(Some(&asks(Engine::Parakeet)), &on.with(Feature::Parakeet, false)), Engine::Apple);
        // Whisper's flag alone is not Parakeet's.
        let whisper = Features::default().with(Feature::Whisper, true);
        assert_eq!(engine(Some(&asks(Engine::Parakeet)), &whisper), Engine::Apple);
    }

    #[test]
    fn parakeets_files_are_its_four_bundles_and_vocabulary_each_checked() {
        for file in PARAKEET {
            assert_eq!(file.sha256.len(), 64, "{}", file.path);
            assert!(file.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(!file.path.contains("..") && !file.path.starts_with('/'), "{}", file.path);
        }
        for bundle in ["Preprocessor", "Encoder", "Decoder", "JointDecisionv3"] {
            let weights = format!("{bundle}.mlmodelc/weights/weight.bin");
            assert!(PARAKEET.iter().any(|file| file.path == weights), "{bundle}");
        }
        assert!(PARAKEET.iter().any(|file| file.path == "parakeet_vocab.json"));
        let total: u64 = PARAKEET.iter().map(|file| file.bytes).sum();
        assert_eq!(total / 1_000_000, 483);
        assert!(PARAKEET[0].url().starts_with("https://huggingface.co/FluidInference/"));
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
