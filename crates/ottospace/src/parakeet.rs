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

/// A recogniser of `rate` Hz mono samples, of faint speech too (`whisper::speech_level`). Waits on the load: off the main thread.
pub(crate) fn recogniser(
    rate: f64,
    faint: bool,
    on: impl Fn(Heard) + Send + Sync + 'static,
) -> Result<whisper::Recogniser, String> {
    whisper::Recogniser::with(loaded, faint, rate, on, |parakeet| {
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
        whisper::tests::hears_a_said_sentence(files, |rate, on| recogniser(rate, false, on));
    }

    /// "ls" as held and let go, loud and faint, in a quiet room and filling the whole hold, comes to the
    /// prompt as `ls`. Run by hand, as `parakeet_hears_a_said_sentence`.
    #[test]
    #[ignore]
    fn parakeet_hears_a_short_word_said_low() {
        use ottospace_core::dictation::{Runs, typed_for};
        let home = std::path::PathBuf::from(std::env::var_os("OTTOSPACE_HOME").expect("OTTOSPACE_HOME"));
        model_files::download(&files()).expect("the model");
        let hears = |sound: &[f32]| {
            let (send, heard) = std::sync::mpsc::channel();
            let ear = recogniser(48_000., true, move |line| drop(send.send(line))).expect("a recogniser");
            sound.chunks(480).for_each(|buffer| ear.feed(buffer));
            drop(ear);
            let finals = heard.iter().filter_map(|line| match line {
                Heard::Line { text, is_final: true, .. } => Some(text),
                Heard::Failed(why) => panic!("{why}"),
                _ => None,
            });
            finals.collect::<Vec<_>>().join(" ")
        };
        let room = |ms: usize| (0..ms * 48).map(|n| if n / 24 % 2 == 0 { 0.0006 } else { -0.0006 });
        let (mut missed, mut silent) = (Vec::new(), 0);
        for voice in ["Samantha", "Daniel", "Karen", "Fred", "Moira"] {
            let said = whisper::tests::spoken(&home, voice, "ls");
            let loud = |s: &f32| s.abs() > 0.01;
            let word = &said[said.iter().position(loud).unwrap()..=said.iter().rposition(loud).unwrap()];
            for gain in [1., 0.1, 0.05, 0.03, 0.02] {
                let word = || word.iter().map(|s| s * gain);
                let sounds = [
                    ("a room", room(300).chain(word()).chain(room(150)).collect::<Vec<_>>()),
                    ("alone", word().collect()),
                ];
                for (around, sound) in sounds {
                    let heard = hears(&sound);
                    let typed = typed_for(&heard, Runs::Shell, false);
                    eprintln!("{voice:9} x{gain:<4} {around:6} heard {heard:?}, typed {typed:?}");
                    silent += usize::from(heard.is_empty());
                    if typed != "ls" {
                        missed.push(format!("{voice} x{gain} {around}: {heard:?}"));
                    }
                }
            }
        }
        // Synthetic voices, some mangled: most of 50, and never silence.
        assert!(missed.len() <= 12 && silent == 0, "{missed:#?}");
    }
}
