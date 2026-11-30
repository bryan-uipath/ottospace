//! The microphone, for dictation (`ottospace_core::dictation`): its samples by the Swift shim in
//! `swift/listen` (`Mic.swift`, AVAudioEngine's input). Opened only by the user's act; what it
//! hears goes to the recogniser on this Mac (`speech`), nowhere else.

use std::ffi::c_void;

type Sink = Box<dyn Fn(&[f32], f64) + Send + Sync>;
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
    NoInput,
    Failed,
}

impl std::fmt::Display for NotOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Denied => "ottospace may not use the microphone: System Settings, Privacy & Security, Microphone",
            Self::NoInput => "no microphone to hear",
            Self::Failed => "the microphone did not start",
        })
    }
}

extern "C" fn samples(context: *mut c_void, samples: *const f32, n: isize, rate: f64) {
    if samples.is_null() || n <= 0 {
        return;
    }
    let sink = unsafe { &*context.cast::<Sink>() };
    sink(unsafe { std::slice::from_raw_parts(samples, n as usize) }, rate);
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
    /// Opens it: `on` gets each buffer's samples and their rate, on the audio thread. Asks the user
    /// the first time and waits for the answer: off the main thread.
    pub fn open(on: impl Fn(&[f32], f64) + Send + Sync + 'static) -> Result<Mic, NotOpened> {
        let sink: *mut Sink = Box::into_raw(Box::new(Box::new(on)));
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
        // No callback after the stop: its context goes.
        drop(unsafe { Box::from_raw(self.sink) });
    }
}
