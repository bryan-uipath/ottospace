//! A scroll that reached ottospace, sent again as real (HID-level) input once the app's window
//! it was for is up under the pointer. Posting to the app's process is ignored by Chrome.

use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask};
use objc2_core_foundation::CGPoint;
use ottospace_core::ax::Frame;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventTapLocation, CGEventType, CGMouseButton, CGScrollEventUnit};

/// Where the pointer is now: global, top-left origin.
pub fn pointer() -> CGPoint {
    CGEvent::new(None).map_or(CGPoint::ZERO, |event| CGEvent::location(Some(&event)))
}

/// Where a move of the pointer wakes the main loop: in the area, or out of it (`false`).
static WAKES: Mutex<Option<(Frame, bool)>> = Mutex::new(None);

pub fn wake_on(area: Option<(Frame, bool)>) {
    if let Ok(mut wakes) = WAKES.lock() {
        *wakes = area;
    }
}

fn moved() {
    let Some((area, within)) = WAKES.lock().ok().and_then(|wakes| *wakes) else { return };
    let at = pointer();
    if area.contains(at.x, at.y) == within {
        crate::wake::post();
    }
}

/// Hears the pointer's moves for `wake_on`: over other apps, and those AppKit hands to ottospace's own
/// windows (a global monitor hears none of them). Moves need no permission. Call once, on the main
/// thread; with a monitor refused, the loop is just not woken.
pub fn listen_moves() {
    let others = RcBlock::new(|_: NonNull<NSEvent>| moved());
    let own = RcBlock::new(|event: NonNull<NSEvent>| {
        moved();
        event.as_ptr()
    });
    // Kept for the app's life: the monitors are never removed.
    std::mem::forget(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::MouseMoved, &others));
    // SAFETY: the block hands back the event it was given.
    std::mem::forget(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::MouseMoved, &own) });
}

/// Marks a scroll sent again, in its event's user data.
const SENT: i64 = 0x6f74_746f;

/// Whether the event AppKit is handling is a scroll sent again (`scroll`): sent once more, it could
/// come back for ever.
pub fn sent_again() -> bool {
    let event = MainThreadMarker::new().and_then(|main| NSApplication::sharedApplication(main).currentEvent());
    let event = event.and_then(|event| event.CGEvent());
    event.is_some_and(|e| CGEvent::integer_value_field(Some(&e), CGEventField::EventSourceUserData) == SENT)
}

/// A scroll of `dx, dy` points at `at`, to the window under it. A move there first: without it the
/// window server sent a scroll again to ottospace's window, under the app's, on CI.
pub fn scroll(at: CGPoint, dx: i32, dy: i32) {
    let moved = CGEvent::new_mouse_event(None, CGEventType::MouseMoved, at, CGMouseButton::Left);
    CGEvent::post(CGEventTapLocation::HIDEventTap, moved.as_deref());
    let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0);
    CGEvent::set_location(event.as_deref(), at);
    CGEvent::set_integer_value_field(event.as_deref(), CGEventField::EventSourceUserData, SENT);
    CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
}
