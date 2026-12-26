//! Parakeet TDT v3 as a recogniser in place of Apple's: Whisper's worker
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
    // The default encoder an earlier build downloaded (445 MB), replaced by `Encoder_v2`: gone
    // before the download, so a full disk has its room.
    if let Some(folder) = &folder {
        let _ = std::fs::remove_dir_all(folder.join("Encoder.mlmodelc"));
    }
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

/// It is loaded: a start does not wait on it. Never waits: a load under way holds the lock.
pub(crate) fn is_loaded() -> bool {
    LOADED.try_lock().is_ok_and(|loaded| loaded.is_some())
}

/// Loads it and keeps it. Waits: off the main thread.
pub(crate) fn warm() -> Result<(), String> {
    loaded().map(drop)
}

fn loaded() -> Result<Arc<Parakeet>, String> {
    let mut loaded = LOADED.lock().map_err(|_| "the parakeet model's lock is poisoned".to_string())?;
    if let Some(parakeet) = loaded.as_ref() {
        return Ok(parakeet.clone());
    }
    let folder = model_files::folder().ok_or("the parakeet model has no folder: no OTTOSPACE_HOME")?;
    // Each file checked before the first load (a second, once): one not its SHA-256 goes, and the
    // next start downloads it again.
    let files = files();
    files.drop_corrupt();
    if !files.present() {
        return Err("a Parakeet model file was damaged: start again to download it again".into());
    }
    let parakeet = Arc::new(Parakeet::load(&folder.join(PARAKEET_FOLDER))?);
    *loaded = Some(parakeet.clone());
    Ok(parakeet)
}

/// A recogniser of `rate` Hz mono samples. Waits on the load: off the main thread.
pub(crate) fn recogniser(rate: f64, on: impl Fn(Heard) + Send + Sync + 'static) -> Result<whisper::Recogniser, String> {
    whisper::Recogniser::with(loaded, true, rate, on, |parakeet| {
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

    /// A load under way (its lock held) is cold at once: a dictation's start never waits on it.
    #[test]
    fn a_load_under_way_is_cold_without_waiting() {
        let held = LOADED.lock().expect("the lock");
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(is_loaded()).ok());
        assert_eq!(answer.recv_timeout(std::time::Duration::from_secs(2)), Ok(false));
        drop(held);
    }

    /// Parakeet hears a sentence `say` speaks, through Whisper's worker. Run by hand: it downloads
    /// its 632 MB into `OTTOSPACE_HOME/models`, never `~/.ottospace`.
    /// `OTTOSPACE_HOME=$TMPDIR/p cargo test -p ottospace --bin ottospace -- --ignored parakeet_hears`
    #[test]
    #[ignore]
    fn parakeet_hears_a_said_sentence() {
        whisper::tests::hears_a_said_sentence(files, |rate, on| recogniser(rate, on));
    }

    /// "ls" as held and let go: every voice's, loud to faint, comes to the prompt as `ls`; a room
    /// with no word gives none. Run by hand, as `parakeet_hears_a_said_sentence`.
    #[test]
    #[ignore]
    fn parakeet_hears_a_short_word_said_low_and_nothing_in_a_quiet_room() {
        use ottospace_core::dictation::{Runs, typed_for};
        let home = std::path::PathBuf::from(std::env::var_os("OTTOSPACE_HOME").expect("OTTOSPACE_HOME"));
        model_files::download(&files()).expect("the model");
        let hears = |sound: &[f32]| {
            let (send, heard) = std::sync::mpsc::channel();
            let ear = recogniser(48_000., move |line| drop(send.send(line))).expect("a recogniser");
            sound.chunks(480).for_each(|buffer| ear.feed(buffer));
            drop(ear);
            let finals = heard.iter().filter_map(|line| match line {
                Heard::Line { text, is_final: true, .. } => Some(text),
                Heard::Failed(why) => panic!("{why}"),
                _ => None,
            });
            finals.collect::<Vec<_>>().join(" ")
        };
        // A quiet room: steady made-up noise (xorshift), about 0.0006 RMS.
        let mut seed = 1u32;
        let mut room = |ms: usize| -> Vec<f32> {
            let mut next = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 - 0.5) * 0.002
            };
            (0..ms * 48).map(|_| next()).collect()
        };
        for ms in [400, 800, 2000] {
            assert_eq!(hears(&room(ms)), "", "{ms} ms of a quiet room");
        }
        let mut missed = Vec::new();
        for voice in ["Samantha", "Daniel", "Karen", "Fred", "Moira"] {
            let said = whisper::tests::spoken(&home, voice, "ls");
            for gain in [1., 0.1, 0.05, 0.03, 0.02] {
                let mut sound = room(300);
                sound.extend(said.iter().map(|s| s * gain));
                sound.extend(room(150));
                let heard = hears(&sound);
                let typed = typed_for(&heard, Runs::Shell);
                eprintln!("{voice:9} x{gain:<4} heard {heard:?}, typed {typed:?}");
                if typed != "ls" {
                    missed.push(format!("{voice} x{gain}: {heard:?}"));
                }
            }
        }
        // Synthetic voices, some mangled: most, and never silence.
        assert!(missed.len() <= 5 && !missed.iter().any(|miss| miss.ends_with("\"\"")), "{missed:#?}");
    }
}
