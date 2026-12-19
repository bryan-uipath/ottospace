//! When ottospace's workspace window last received a key down or a click: a local NSEvent monitor, each
//! event passed on unchanged. Beside GPUI's own (`Window::frame_facts`), it tells
//! input that never reached GPUI from a window that stopped drawing (the `resized` event).

use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::Instant;

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};

/// The workspace window, by number: only its events count (not the toast's panel, say).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// When it last received a key down, and a click.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
static LAST_CLICK: Mutex<Option<Instant>> = Mutex::new(None);

/// Starts listening. Call once, on the main thread. Errors when AppKit gives no monitor.
pub fn listen() -> Result<(), String> {
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        let window = WINDOW.load(Relaxed);
        let event_ref = unsafe { event.as_ref() };
        let last = if event_ref.r#type() == NSEventType::KeyDown { &LAST } else { &LAST_CLICK };
        if window != 0
            && event_ref.windowNumber() == window
            && let Ok(mut last) = last.lock()
        {
            *last = Some(Instant::now());
        }
        event.as_ptr()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown,
            &block,
        )
    };
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(monitor.ok_or("AppKit gave no event monitor")?);
    Ok(())
}

/// The workspace window, by its number (`window::number`).
pub fn watch(number: isize) {
    WINDOW.store(number, Relaxed);
}

/// When the workspace window last received a key down. None: none yet.
pub fn last() -> Option<Instant> {
    LAST.lock().ok().and_then(|last| *last)
}

/// When the workspace window last received a click.
pub fn last_click() -> Option<Instant> {
    LAST_CLICK.lock().ok().and_then(|last| *last)
}

/// The workspace window's number; 0: none yet.
pub fn window() -> isize {
    WINDOW.load(Relaxed)
}
