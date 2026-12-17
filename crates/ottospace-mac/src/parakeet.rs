//! Parakeet TDT v3 (NVIDIA's, through FluidAudio on CoreML) through the Swift shim in
//! `swift/listen`: loads a model folder ottospace downloaded and checked, and decodes 16 kHz mono
//! sound whole. Nothing leaves the Mac, and FluidAudio fetches nothing (its offline mode).

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;

type Done = extern "C" fn(*mut c_void, bool, *const c_char);

unsafe extern "C" {
    fn ottospace_parakeet_load(dir: *const c_char, done: Done, context: *mut c_void) -> *mut c_void;
    fn ottospace_parakeet_decode(handle: *mut c_void, samples: *const f32, n: isize, done: Done, context: *mut c_void);
    fn ottospace_parakeet_free(handle: *mut c_void);
}

/// Parakeet's rate.
pub const RATE: usize = 16_000;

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

// FluidAudio's `AsrManager` is an actor: its decodes take turns.
unsafe impl Send for Parakeet {}
unsafe impl Sync for Parakeet {}

impl Parakeet {
    /// The models in `dir`, a folder named `parakeet-tdt-0.6b-v3`. Waits on the load (seconds
    /// cold, CoreML compiling for the Neural Engine): off the main thread.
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

    /// What `sound` (16 kHz mono) says, decoded whole. Waits: off the main thread.
    pub fn decode(&self, sound: &[f32]) -> Result<String, String> {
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
        answer.unwrap_or_else(|| Err("no answer".into())).map_err(|why| format!("parakeet: {why}"))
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

    /// Parakeet hears a sentence `say` speaks. Run by hand, with the models in
    /// `OTTOSPACE_PARAKEET_DIR` (a folder named `parakeet-tdt-0.6b-v3`):
    /// `OTTOSPACE_PARAKEET_DIR=… cargo test -p ottospace-mac -- --ignored parakeet_hears`
    #[test]
    #[ignore]
    fn parakeet_hears_a_said_sentence() {
        let Some(dir) = std::env::var_os("OTTOSPACE_PARAKEET_DIR") else { return };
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
        let text = parakeet.decode(&sound).expect("a decode").to_lowercase();
        eprintln!("loaded in {loaded:?}, decoded in {:?}: {text}", began.elapsed() - loaded);
        assert!(text.contains("quick brown fox") && text.contains("nap"), "{text}");
        assert_eq!(parakeet.decode(&[0.; RATE]).map(|text| text.trim().is_empty()), Ok(true), "silence says nothing");
    }
}
