//! A test run's recording of its own window (`record_start`, `record_stop`), for
//! `scripts/shot --record`. ScreenCaptureKit streams the window, all of it though only a sliver
//! is on screen, at up to 60 frames a second; each frame it sends (one per change) is written
//! as raw BGRA, `<n>.bgra`, with a line in `frames.jsonl`: `{"n":0,"ms":..,"w":1400,"h":900}`,
//! and `shown_us`: when the window server showed it, µs since the epoch (`scripts/chat-latency`).

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use objc2_core_foundation::CGSize;
use screencapturekit::prelude::*;

pub struct Recording {
    stream: SCStream,
    frames: Arc<AtomicU64>,
}

struct Writer {
    dir: PathBuf,
    index: Mutex<File>,
    frames: Arc<AtomicU64>,
    size: (usize, usize),
}

impl SCStreamOutputTrait for Writer {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, _: SCStreamOutputType) {
        // Idle samples ("nothing changed") carry no image.
        let Some(buffer) = sample.pixel_buffer() else { return };
        let Ok(guard) = buffer.lock_read_only() else { return };
        let (base, stride) = (guard.base_address(), guard.bytes_per_row());
        let (w, h) = self.size;
        if base.is_null() || guard.width() != w || guard.height() != h || stride < w * 4 {
            return;
        }
        // Rows without their padding: `bytes_per_row` counts it.
        let all = unsafe { std::slice::from_raw_parts(base, stride * h) };
        let pixels: Vec<u8> = all.chunks_exact(stride).flat_map(|row| &row[..w * 4]).copied().collect();
        let n = self.frames.fetch_add(1, Relaxed);
        if fs::write(self.dir.join(format!("{n}.bgra")), pixels).is_err() {
            return;
        }
        let shown_us = sample.display_time().map(epoch_us);
        let line = serde_json::json!({ "n": n, "ms": crate::now_ms(), "w": w, "h": h, "shown_us": shown_us });
        // One write a line: a reader never sees half of one.
        if let Ok(mut index) = self.index.lock() {
            let _ = index.write_all(format!("{line}\n").as_bytes());
        }
    }
}

/// Host time `mach` (`mach_absolute_time`'s ticks) as µs since the epoch, by its distance from now.
// libc points these at the `mach2` crate, not a dependency; they still work.
#[allow(deprecated)]
fn epoch_us(mach: u64) -> f64 {
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: fills the struct it is given.
    unsafe { libc::mach_timebase_info(&mut base) };
    // The epoch's clock read between two host reads, the closest of a few: a pause between them
    // would shift the frame.
    let (now, epoch) = (0..4)
        .map(|_| {
            // SAFETY: no arguments.
            let before = unsafe { libc::mach_absolute_time() };
            let epoch = crate::chat_trace::now_us();
            // SAFETY: no arguments.
            let after = unsafe { libc::mach_absolute_time() };
            (after - before, before / 2 + after / 2, epoch)
        })
        .min_by_key(|read| read.0)
        .map(|(_, now, epoch)| (now, epoch))
        .unwrap_or_default();
    let ago_ns = (now as f64 - mach as f64) * f64::from(base.numer) / f64::from(base.denom.max(1));
    epoch - ago_ns / 1000.
}

/// Starts recording window `id`, `size` points, at one pixel a point, into the folder `dir`.
pub fn start(id: u32, size: CGSize, dir: PathBuf) -> Result<Recording, String> {
    let window = ottospace_mac::capture::sc_window(id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let index = File::create(dir.join("frames.jsonl")).map_err(|e| e.to_string())?;
    let (w, h) = (size.width.round().max(1.0) as usize, size.height.round().max(1.0) as usize);
    let filter = SCContentFilter::create().with_window(&window).build().map_err(|e| format!("{e:?}"))?;
    let config = SCStreamConfiguration::new()
        .with_width(w as u32)
        .with_height(h as u32)
        .with_scales_to_fit(true)
        .with_pixel_format(PixelFormat::BGRA)
        .with_fps(60);
    let frames = Arc::new(AtomicU64::new(0));
    let writer = Writer { dir, index: Mutex::new(index), frames: frames.clone(), size: (w, h) };
    let mut stream = SCStream::new(&filter, &config).map_err(|e| format!("{e:?}"))?;
    stream.add_output_handler(writer, SCStreamOutputType::Screen).map_err(|e| format!("{e:?}"))?;
    stream.start_capture().map_err(|e| format!("{e:?}"))?;
    Ok(Recording { stream, frames })
}

impl Recording {
    /// Stops it; returns how many frames were written.
    pub fn stop(self) -> u64 {
        let _ = self.stream.stop_capture();
        self.frames.load(Relaxed)
    }
}
