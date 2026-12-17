//! Parakeet TDT v3 (`parakeet` flag) as a recogniser in place of Apple's: Whisper's worker
//! (`whisper::Recogniser::with`) decoding with `ottospace_mac::parakeet`. Its files are downloaded
//! once, by the user's own start, each checked against its SHA-256 (`speech::PARAKEET`).

use std::sync::{Arc, Mutex};

use ottospace_core::speech::{PARAKEET, PARAKEET_FOLDER};
use ottospace_mac::parakeet::Parakeet;
use ottospace_mac::speech::Heard;

use crate::model_files;
use crate::whisper::{self, Segment};

/// Its files, to download into `<home>/models/parakeet-tdt-0.6b-v3`.
pub(crate) fn files() -> model_files::Model {
    let folder = model_files::folder().map(|folder| folder.join(PARAKEET_FOLDER));
    let files = folder.map(|folder| {
        let file = |file: &ottospace_core::speech::File| model_files::File {
            url: file.url(),
            path: folder.join(file.path),
            bytes: file.bytes,
            sha256: file.sha256,
        };
        PARAKEET.iter().map(file).collect()
    });
    model_files::Model { name: "Parakeet", files }
}

/// Loaded once and kept: a cold load compiles for the Neural Engine, seconds.
static LOADED: Mutex<Option<Arc<Parakeet>>> = Mutex::new(None);

fn loaded() -> Result<Arc<Parakeet>, String> {
    let mut loaded = LOADED.lock().map_err(|_| "the parakeet model's lock is poisoned".to_string())?;
    if let Some(parakeet) = loaded.as_ref() {
        return Ok(parakeet.clone());
    }
    let folder = model_files::folder().ok_or("the parakeet model has no folder: no OTTOSPACE_HOME")?;
    // A file that does not load is ours to drop: each not its checksum goes, and the next start downloads it.
    let parakeet = Arc::new(Parakeet::load(&folder.join(PARAKEET_FOLDER)).inspect_err(|_| files().drop_corrupt())?);
    *loaded = Some(parakeet.clone());
    Ok(parakeet)
}

/// A recogniser of `rate` Hz mono samples. Waits on the load: off the main thread.
pub(crate) fn recogniser(rate: f64, on: impl Fn(Heard) + Send + Sync + 'static) -> Result<whisper::Recogniser, String> {
    whisper::Recogniser::with(loaded, rate, on, |parakeet| {
        Ok(Box::new(move |sound: &[f32]| {
            // A segment a sentence: a line cut mid-speech keeps its last for the rest of its words.
            let said = parakeet.decode(sound)?;
            Ok(said
                .into_iter()
                .map(|said| Segment { text: said.text, start_ms: said.start_ms, end_ms: said.end_ms })
                .collect())
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parakeet hears a sentence `say` speaks, through Whisper's worker. Run by hand: it downloads
    /// its 483 MB into `OTTOSPACE_HOME/models`, never `~/.ottospace`.
    /// `OTTOSPACE_HOME=$TMPDIR/p cargo test -p ottospace --bin ottospace -- --ignored parakeet_hears`
    #[test]
    #[ignore]
    fn parakeet_hears_a_said_sentence() {
        whisper::tests::hears_a_said_sentence(files(), |rate, on| recogniser(rate, on));
    }
}
