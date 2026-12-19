//! Right Option pressed and released alone, in ottospace's own windows: dictation's key
//! (`ottospace_core::dictation`). A local NSEvent monitor of `flagsChanged` and `keyDown`, each
//! event passed on unchanged; it sees nothing of other apps. Told from left Option by its key
//! code, which the global ⌘⌘ monitor (`modifiers`) never sees. A key or another modifier while it
//! is down makes a chord (⌥B, ⌘⌥R), said in the events' own order: GPUI may act on that key
//! before the app's loop reads these.

use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventType};

/// Right Option's key code (`kVK_RightOption`).
const RIGHT_OPTION: u16 = 61;
/// Each Option's own bit in the modifier flags (`NX_DEVICERALTKEYMASK`, `NX_DEVICELALTKEYMASK`).
const RIGHT_DOWN: usize = 0x40;
const LEFT_DOWN: usize = 0x20;

/// What Right Option did, at `at` (ms, the event's clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Down, with no other modifier held but ⇧ (`shift`: as said, never translated).
    Down { at: u64, shift: bool },
    /// Up, after a `Down` that no chord spoiled.
    Up { at: u64 },
    /// A key or another modifier went down while it was: not dictation after all.
    Chord,
}

static CHANGES: Mutex<Vec<Change>> = Mutex::new(Vec::new());
/// Down alone, and no chord since.
static HELD: AtomicBool = AtomicBool::new(false);

/// What `event` says of Right Option, if anything.
fn change(event: &NSEvent) -> Option<Change> {
    let at = (event.timestamp() * 1000.0) as u64;
    if event.r#type() == NSEventType::KeyDown {
        return HELD.swap(false, Relaxed).then_some(Change::Chord);
    }
    let flags = event.modifierFlags();
    // ⌘, ⌃, ⇧, fn or left ⌥ down.
    let others = NSEventModifierFlags::Command
        | NSEventModifierFlags::Control
        | NSEventModifierFlags::Shift
        | NSEventModifierFlags::Function;
    let others = flags.intersects(others) || flags.bits() & LEFT_DOWN != 0;
    if event.keyCode() != RIGHT_OPTION {
        // Another modifier down while it is held (⇧ after it): a chord. One going up is not.
        return (others && HELD.swap(false, Relaxed)).then_some(Change::Chord);
    }
    if flags.bits() & RIGHT_DOWN == 0 {
        return HELD.swap(false, Relaxed).then_some(Change::Up { at });
    }
    // Pressed with another modifier already down: a chord from the start. ⇧ alone is dictation's
    // own: as said.
    let shift = flags.contains(NSEventModifierFlags::Shift);
    let others = NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Function;
    let alone = !flags.intersects(others) && flags.bits() & LEFT_DOWN == 0;
    HELD.store(alone, Relaxed);
    alone.then_some(Change::Down { at, shift })
}

/// Starts listening. Call once, on the main thread. Errors when AppKit gives no monitor.
pub fn listen() -> Result<(), String> {
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // ⌘⌘ in ottospace's own windows, which the global monitor never hears.
        if unsafe { event.as_ref() }.r#type() == NSEventType::FlagsChanged {
            crate::modifiers::here(unsafe { event.as_ref() });
        }
        if let Some(change) = change(unsafe { event.as_ref() }) {
            if let Ok(mut changes) = CHANGES.lock() {
                changes.push(change);
            }
            crate::wake::post();
        }
        event.as_ptr()
    });
    let mask = NSEventMask::FlagsChanged | NSEventMask::KeyDown;
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(monitor.ok_or("AppKit gave no event monitor")?);
    Ok(())
}

/// The changes seen since the last call, oldest first.
pub fn take() -> Vec<Change> {
    crate::modifiers::drain(&CHANGES)
}
