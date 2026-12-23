//! A scroll that reached ottospace, sent again as real (HID-level) input once the app's window
//! it was for is up under the pointer. Posting to the app's process is ignored by Chrome.

use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton, CGScrollEventUnit};

/// Where the pointer is now: global, top-left origin.
pub fn pointer() -> CGPoint {
    CGEvent::new(None).map_or(CGPoint::ZERO, |event| CGEvent::location(Some(&event)))
}

/// Whether the left button is down, anywhere.
pub fn pressed() -> bool {
    NSEvent::pressedMouseButtons() & 1 == 1
}

/// The area (x, y, w, h) where the pointer's moves in other apps wake the main loop.
static WAKES: Mutex<Option<[f64; 4]>> = Mutex::new(None);

pub fn wake_in(area: Option<[f64; 4]>) {
    if let Ok(mut wakes) = WAKES.lock() {
        *wakes = area;
    }
}

/// Hears the pointer's moves over other apps, for `wake_in`: a global monitor of moves only, which
/// needs no permission. Call once, on the main thread; with none given, the loop is just not woken.
pub fn listen_moves() {
    let block = RcBlock::new(|_: NonNull<NSEvent>| {
        let area = WAKES.lock().ok().and_then(|wakes| *wakes);
        let at = pointer();
        if area.is_some_and(|[x, y, w, h]| (x..x + w).contains(&at.x) && (y..y + h).contains(&at.y)) {
            crate::wake::post();
        }
    });
    // Kept for the app's life: the monitor is never removed.
    std::mem::forget(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::MouseMoved, &block));
}

/// A scroll of `dx, dy` points at `at`, to the window under it. A move there first: without it the
/// window server sent a scroll again to ottospace's window, under the app's, on CI.
pub fn scroll(at: CGPoint, dx: i32, dy: i32) {
    let moved = CGEvent::new_mouse_event(None, CGEventType::MouseMoved, at, CGMouseButton::Left);
    CGEvent::post(CGEventTapLocation::HIDEventTap, moved.as_deref());
    let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0);
    CGEvent::set_location(event.as_deref(), at);
    CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
}
