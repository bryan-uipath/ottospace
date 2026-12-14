//! When ottospace last received a key or click, in any of its windows: a local NSEvent monitor,
//! each event passed on unchanged. Beside GPUI's own time (`Window::frame_facts`), it tells input
//! that never reached GPUI's window from a window that stopped drawing (the `resized` event).

use std::ptr::NonNull;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask};

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Starts listening. Call once, on the main thread. Errors when AppKit gives no monitor.
pub fn listen() -> Result<(), String> {
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        if let Ok(mut last) = LAST.lock() {
            *last = Some(Instant::now());
        }
        event.as_ptr()
    });
    let mask = NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(monitor.ok_or("AppKit gave no event monitor")?);
    Ok(())
}

/// Since the app last received a key or click. None: none yet.
pub fn since() -> Option<Duration> {
    LAST.lock().ok()?.map(|at| at.elapsed())
}
