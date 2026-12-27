//! The microphone, for dictation (`ottospace_core::dictation`): its samples by the Swift shim in
//! `swift/listen` (`Mic.swift`, AVAudioEngine's input). Opened only by the user's act; what it
//! hears goes to the recogniser on this Mac (`speech`), nowhere else.

use std::ffi::c_void;

/// Each buffer's samples and rate; the input changed and heard again, from this rate; the input gone: no more come.
struct Sink {
    samples: Box<dyn Fn(&[f32], f64) + Send + Sync>,
    again: Box<dyn Fn(f64, u64) + Send + Sync>,
    gone: Box<dyn Fn() + Send + Sync>,
}
type Samples = extern "C" fn(*mut c_void, *const f32, isize, f64);

unsafe extern "C" {
    fn ottospace_mic_start(samples: Samples, context: *mut c_void, rate: *mut f64, why: *mut i32) -> *mut c_void;
    fn ottospace_mic_stop(handle: *mut c_void);
}

/// Why the microphone did not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotOpened {
    /// The user said no, or System Settings does (Privacy & Security, Microphone).
    Denied,
    /// A test run (`OTTOSPACE_E2E`) never opens it.
    TestRun,
    NoInput,
    Failed,
}

impl std::fmt::Display for NotOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Denied => "ottospace may not use the microphone: System Settings, Privacy & Security, Microphone",
            Self::TestRun => "no microphone in a test run",
            Self::NoInput => "no microphone to hear",
            Self::Failed => "the microphone did not start",
        })
    }
}

extern "C" fn samples(context: *mut c_void, samples: *const f32, n: isize, rate: f64) {
    let sink = unsafe { &*context.cast::<Sink>() };
    if n <= -2 {
        (sink.again)(rate, (-2 - n) as u64);
    } else if n < 0 {
        (sink.gone)();
    } else if !samples.is_null() && n > 0 {
        (sink.samples)(unsafe { std::slice::from_raw_parts(samples, n as usize) }, rate);
    }
}

/// The open microphone. Dropped: closed, no samples after.
pub struct Mic {
    /// Its samples' rate, Hz.
    pub rate: f64,
    handle: *mut c_void,
    sink: *mut Sink,
}

// The shim's engine is used from one thread at a time: opened, then closed.
unsafe impl Send for Mic {}

impl Mic {
    /// Opens it: `on` gets each buffer's samples and their rate, on the audio thread. The input
    /// changed under it (a headset going to call mode): `again` with its new rate and the ms without once it hears
    /// again, `on`'s staying the first; `gone`, once, if it cannot (it then hears nothing). None may drop the `Mic`: they run under its lock. Asks the user the first time and
    /// waits for the answer: off the main thread.
    pub fn open(
        on: impl Fn(&[f32], f64) + Send + Sync + 'static,
        again: impl Fn(f64, u64) + Send + Sync + 'static,
        gone: impl Fn() + Send + Sync + 'static,
    ) -> Result<Mic, NotOpened> {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return Err(NotOpened::TestRun);
        }
        let sink = Sink { samples: Box::new(on), again: Box::new(again), gone: Box::new(gone) };
        let sink: *mut Sink = Box::into_raw(Box::new(sink));
        let (mut rate, mut why) = (0., 0);
        let handle = unsafe { ottospace_mic_start(samples, sink.cast(), &mut rate, &mut why) };
        if handle.is_null() {
            drop(unsafe { Box::from_raw(sink) });
            return Err(match why {
                1 => NotOpened::Denied,
                2 => NotOpened::NoInput,
                _ => NotOpened::Failed,
            });
        }
        Ok(Mic { rate, handle, sink })
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        unsafe { ottospace_mic_stop(self.handle) };
        // No callback after the stop (the shim's lock): its context goes.
        drop(unsafe { Box::from_raw(self.sink) });
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    /// `Mic.swift`'s restarts (`swift/listen/Tests/mic`), with a made-up engine: no microphone.
    #[test]
    fn the_mic_hears_again_after_its_input_changes_or_says_it_is_gone() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("swift/listen");
        let dir = std::env::temp_dir().join(format!("ottospace-mic-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("mic");
        let files = [root.join("Tests/mic/main.swift"), root.join("Sources/Mic.swift")];
        let built = Command::new("/usr/bin/xcrun").arg("swiftc").arg("-o").arg(&bin).args(files).output();
        let ran = Command::new(&bin).output();
        let _ = std::fs::remove_dir_all(&dir);
        let built = built.unwrap();
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let ran = ran.unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    }
}
