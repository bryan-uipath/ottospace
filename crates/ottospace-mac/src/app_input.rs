//! When ottospace's workspace window last received a key and a mouse press: a local NSEvent
//! monitor, each event passed on unchanged. Beside GPUI's own (`Window::frame_facts`), it tells
//! input that never reached GPUI from a window that stopped drawing (the `resized` event).

use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::Instant;

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};

/// The workspace window, by number: only its events count (not the toast's panel, say).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// When it last received a key down, and a mouse press.
static LAST: Mutex<(Option<Instant>, Option<Instant>)> = Mutex::new((None, None));

/// Starts listening. Call once, on the main thread. Errors when AppKit gives no monitor.
pub fn listen() -> Result<(), String> {
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        let seen = unsafe { event.as_ref() };
        let window = WINDOW.load(Relaxed);
        if window != 0
            && seen.windowNumber() == window
            && let Ok(mut last) = LAST.lock()
        {
            let at = Some(Instant::now());
            match seen.r#type() {
                NSEventType::KeyDown => last.0 = at,
                _ => last.1 = at,
            }
        }
        event.as_ptr()
    });
    let mask =
        NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(monitor.ok_or("AppKit gave no event monitor")?);
    Ok(())
}

/// The workspace window, by its number (`window::number`).
pub fn watch(number: isize) {
    WINDOW.store(number, Relaxed);
}

/// When the workspace window last received a key down, and a mouse press. None: none yet.
pub fn last() -> (Option<Instant>, Option<Instant>) {
    LAST.lock().map_or((None, None), |last| *last)
}
