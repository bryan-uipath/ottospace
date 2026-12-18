//! Parakeet TDT v3 (NVIDIA's, through FluidAudio on CoreML) through the Swift shim in
//! `swift/listen`: loads a model folder ottospace downloaded and checked, and decodes 16 kHz mono
//! sound whole. Nothing leaves the Mac: FluidAudio loads that folder alone, and fetches nothing.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;

type Done = extern "C" fn(*mut c_void, bool, *const c_char);

unsafe extern "C" {
    fn ottospace_parakeet_load(dir: *const c_char, done: Done, context: *mut c_void) -> *mut c_void;
    fn ottospace_parakeet_decode(handle: *mut c_void, samples: *const f32, n: isize, done: Done, context: *mut c_void);
    fn ottospace_parakeet_free(handle: *mut c_void);
    fn ottospace_parakeet_available() -> bool;
}

/// This build has Parakeet (the shim was built with FluidAudio: Swift 6.2 or later).
pub fn available() -> bool {
    unsafe { ottospace_parakeet_available() }
}

/// A sentence heard; times in ms from the decoded sound's start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// The shim's lines, `start_ms\tend_ms\ttext`.
fn sentences(lines: &str) -> Vec<Said> {
    let said = |line: &str| {
        let mut parts = line.splitn(3, '\t');
        let (start, end, text) = (parts.next()?, parts.next()?, parts.next()?.trim());
        let ms = |at: &str| at.parse::<u64>().ok();
        let (start_ms, end_ms) = (ms(start)?, ms(end)?);
        (!text.is_empty()).then(|| Said { text: text.to_string(), start_ms, end_ms })
    };
    lines.lines().filter_map(said).collect()
}

/// Parakeet's rate.
pub const RATE: usize = 16_000;
/// FluidAudio refuses less than 300 ms: a shorter sound is padded with silence.
const SHORTEST: usize = RATE * 3 / 10;

/// The shim's answer, written by `answered` before the call returns.
type Answer = Option<Result<String, String>>;

extern "C" fn answered(context: *mut c_void, ok: bool, text: *const c_char) {
    let text = (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned());
    let text = text.unwrap_or_default();
    unsafe { *context.cast::<Answer>() = Some(if ok { Ok(text) } else { Err(text) }) };
}

/// The loaded models.
pub struct Parakeet {
    handle: *mut c_void,
}

// FluidAudio's `AsrManager` is an actor: concurrent decodes are isolated (they may interleave).
unsafe impl Send for Parakeet {}
unsafe impl Sync for Parakeet {}

impl Parakeet {
    /// The models in `dir` (`speech::PARAKEET`'s files). Waits on the load (seconds cold, CoreML
    /// compiling for the Neural Engine): off the main thread.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let dir = CString::new(dir.as_os_str().as_encoded_bytes()).map_err(|_| "a NUL in the model's path")?;
        let mut answer: Answer = None;
        let handle = unsafe { ottospace_parakeet_load(dir.as_ptr(), answered, (&raw mut answer).cast()) };
        if handle.is_null() {
            let why = answer.and_then(Result::err).unwrap_or_else(|| "no answer".into());
            return Err(format!("the parakeet model did not load: {why}"));
        }
        Ok(Parakeet { handle })
    }

    /// What `sound` (16 kHz mono) says, decoded whole, by sentence. Waits: off the main thread.
    pub fn decode(&self, sound: &[f32]) -> Result<Vec<Said>, String> {
        if sound.is_empty() {
            return Ok(Vec::new());
        }
        let mut padded;
        let sound = if sound.len() < SHORTEST {
            padded = sound.to_vec();
            padded.resize(SHORTEST, 0.);
            &padded[..]
        } else {
            sound
        };
        let mut answer: Answer = None;
        unsafe {
            ottospace_parakeet_decode(
                self.handle,
                sound.as_ptr(),
                sound.len() as isize,
                answered,
                (&raw mut answer).cast(),
            )
        };
        let lines = answer.unwrap_or_else(|| Err("no answer".into())).map_err(|why| format!("parakeet: {why}"))?;
        Ok(sentences(&lines))
    }
}

impl Drop for Parakeet {
    fn drop(&mut self) {
        unsafe { ottospace_parakeet_free(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shims_lines_are_sentences_and_a_bad_line_is_none() {
        let lines = "0\t900\tThe quick brown fox.\n950\t2100\tThen it naps.\nx\t1\tbad\n5\t6\t \n";
        let said = sentences(lines);
        assert_eq!(said.len(), 2);
        assert_eq!(said[1], Said { text: "Then it naps.".into(), start_ms: 950, end_ms: 2100 });
    }

    /// Parakeet hears a sentence `say` speaks. Run by hand, with the models in
    /// `OTTOSPACE_PARAKEET_DIR`:
    /// `OTTOSPACE_PARAKEET_DIR=… cargo test -p ottospace-mac -- --ignored parakeet_hears`
    #[test]
    #[ignore]
    fn parakeet_hears_a_said_sentence() {
        let dir = std::env::var_os("OTTOSPACE_PARAKEET_DIR").expect("OTTOSPACE_PARAKEET_DIR: the models' folder");
        let wav = std::env::temp_dir().join(format!("parakeet-said-{}.wav", std::process::id()));
        let said = "The quick brown fox jumps over the lazy dog. Then it takes a long nap in the sun.";
        let spoke = std::process::Command::new("/usr/bin/say")
            .args(["--data-format=LEF32@16000", "-o"])
            .arg(&wav)
            .arg(said)
            .status();
        let bytes = std::fs::read(&wav);
        let _ = std::fs::remove_file(&wav);
        assert!(spoke.is_ok_and(|status| status.success()));
        let bytes = bytes.expect("the wav");
        let data = bytes.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
        let sound: Vec<f32> = bytes[data..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let began = std::time::Instant::now();
        let parakeet = Parakeet::load(Path::new(&dir)).expect("the models");
        let loaded = began.elapsed();
        let said = parakeet.decode(&sound).expect("a decode");
        let text = said.iter().map(|said| said.text.as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
        eprintln!("loaded in {loaded:?}, decoded in {:?}: {text}", began.elapsed() - loaded);
        assert!(text.contains("quick brown fox") && text.contains("nap"), "{text}");
        // Two sentences, in order, within the sound.
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].end_ms <= said[1].start_ms && said[1].end_ms <= (sound.len() * 1000 / RATE) as u64, "{said:?}");
        assert_eq!(parakeet.decode(&[0.; RATE]), Ok(Vec::new()), "silence says nothing");
        // Shorter than FluidAudio takes: padded, never an error.
        assert_eq!(parakeet.decode(&[0.; 100]), Ok(Vec::new()));
        assert_eq!(parakeet.decode(&[]), Ok(Vec::new()));
    }
}
