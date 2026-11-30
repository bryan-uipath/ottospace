//! Right Option pressed and released alone, in ottospace's own windows: dictation's key
//! (`ottospace_core::dictation`). A local NSEvent monitor of `flagsChanged`, each event passed on
//! unchanged; it sees nothing of other apps. Told from left Option by its key code, which the
//! global ⌘⌘ monitor (`modifiers`) never sees.

use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};

/// Right Option's key code (`kVK_RightOption`).
const RIGHT_OPTION: u16 = 61;
/// Its own bit in the modifier flags (`NX_DEVICERALTKEYMASK`): set while it is down.
const RIGHT_DOWN: usize = 0x40;

/// Right Option went down (alone: no other modifier held) or up, at `at` (ms, the event's clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub down: bool,
    pub at: u64,
}

static CHANGES: Mutex<Vec<Change>> = Mutex::new(Vec::new());

/// Starts listening. Call once, on the main thread. Errors when AppKit gives no monitor.
pub fn listen() -> Result<(), String> {
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        let seen = unsafe { event.as_ref() };
        if seen.keyCode() == RIGHT_OPTION {
            let flags = seen.modifierFlags();
            let down = flags.bits() & RIGHT_DOWN != 0;
            // Pressed with ⌘, ⌃, ⇧ or fn already down: a chord, not dictation.
            let others = NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Shift
                | NSEventModifierFlags::Function;
            if !down || !flags.intersects(others) {
                let change = Change { down, at: (seen.timestamp() * 1000.0) as u64 };
                if let Ok(mut changes) = CHANGES.lock() {
                    changes.push(change);
                }
                crate::wake::post();
            }
        }
        event.as_ptr()
    });
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::FlagsChanged, &block) };
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(monitor.ok_or("AppKit gave no event monitor")?);
    Ok(())
}

/// The changes seen since the last call, oldest first.
pub fn take() -> Vec<Change> {
    CHANGES.lock().map(|mut c| std::mem::take(&mut *c)).unwrap_or_default()
}
