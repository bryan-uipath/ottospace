//! While comment mode's panels let a scroll through to the app under them, a click must not follow
//! it there (on a Force Quit button): an event tap hears the buttons first and keeps them.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopDefaultMode};
use objc2_core_graphics::{
    CGEvent, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

/// What was heard; global points, top-left origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    LeftDown([f64; 2]),
    LeftUp([f64; 2]),
    RightDown,
    /// Passed on to the app.
    Scroll,
    /// macOS switched the tap off for a moment: a click may have gone past it.
    Lapsed,
}

/// Not asked what was heard for this long, ottospace hangs: the user's clicks are let by, not kept from
/// every app.
const HANGS_MS: u64 = 2000;

const BUTTONS: [CGEventType; 6] = [
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
];

fn sort(kind: CGEventType, at: [f64; 2]) -> Option<Heard> {
    match kind {
        CGEventType::LeftMouseDown => Some(Heard::LeftDown(at)),
        CGEventType::LeftMouseUp => Some(Heard::LeftUp(at)),
        CGEventType::RightMouseDown => Some(Heard::RightDown),
        CGEventType::ScrollWheel => Some(Heard::Scroll),
        _ => None,
    }
}

/// Whether an event is kept from the app: a button is, unless ottospace `hangs`. A release goes where its
/// press went (`by`: the buttons let by, a bit each).
fn keeps(kind: CGEventType, hangs: bool, by: &Cell<u8>) -> bool {
    let Some(at) = BUTTONS.iter().position(|button| *button == kind) else { return false };
    let (bit, down, was) = (1 << (at / 2), at % 2 == 0, by.get());
    by.set(if down && hangs { was | bit } else { was & !bit });
    if down { !hangs } else { was & bit == 0 }
}

struct Tap {
    heard: Sender<Heard>,
    port: Option<CFRetained<CFMachPort>>,
    by: Cell<u8>,
    shared: Arc<Shared>,
}

/// Between the tap's thread and the one that asks.
struct Shared {
    started: Instant,
    /// When it was last asked what was heard, in milliseconds since `started`.
    asked: AtomicU64,
    over: AtomicBool,
}

impl Shared {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

/// The tap, on its own thread (a busy main thread must not hold the user's mouse); gone when dropped.
pub struct Guard {
    heard: Receiver<Heard>,
    shared: Arc<Shared>,
}

impl Guard {
    /// `None`: macOS gives no tap (Accessibility is off).
    pub fn start() -> Option<Guard> {
        let (tell, heard) = channel();
        let (ready, is_ready) = channel();
        let shared = Shared { started: Instant::now(), asked: AtomicU64::new(0), over: AtomicBool::new(false) };
        let shared = Arc::new(shared);
        let theirs = shared.clone();
        std::thread::Builder::new().name("comment-guard".into()).spawn(move || listen(tell, theirs, &ready)).ok()?;
        is_ready.recv().ok()?.then_some(Guard { heard, shared })
    }

    /// What was heard since. Asked each tick.
    pub fn heard(&self) -> Vec<Heard> {
        self.shared.asked.store(self.shared.now(), SeqCst);
        self.heard.try_iter().collect()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.shared.over.store(true, SeqCst);
    }
}

fn listen(heard: Sender<Heard>, shared: Arc<Shared>, ready: &Sender<bool>) {
    let mask = BUTTONS.iter().chain([&CGEventType::ScrollWheel]).fold(0u64, |mask, kind| mask | 1 << kind.0);
    let mut tap = Box::new(Tap { heard, port: None, by: Cell::new(0), shared: shared.clone() });
    let info: *mut Tap = &mut *tap;
    // SAFETY: `tap` outlives the port: the port is made invalid below, on this thread, which alone
    // calls `hear`.
    let port = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(hear),
            info.cast(),
        )
    };
    let source = port.as_ref().and_then(|port| CFMachPort::new_run_loop_source(None, Some(port), 0));
    let (Some(port), Some(source), Some(run_loop)) = (port, source, CFRunLoop::current()) else {
        let _ = ready.send(false);
        return;
    };
    // SAFETY: as above; nothing is heard before the loop runs.
    unsafe { (*info).port = Some(port.clone()) };
    // SAFETY: a constant of CoreFoundation's.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);
    let _ = ready.send(true);
    // Looked at often, not stopped from outside: a stop before the loop runs is lost, and the
    // user's clicks with it.
    while !shared.over.load(SeqCst) {
        CFRunLoop::run_in_mode(mode, 0.1, false);
    }
    port.invalidate();
    drop(tap);
}

unsafe extern "C-unwind" fn hear(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `listen`'s box, alive while its loop runs.
    let tap = unsafe { &*info.cast::<Tap>() };
    if tap.shared.over.load(SeqCst) {
        return event.as_ptr();
    }
    if matches!(kind, CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput) {
        let _ = tap.heard.send(Heard::Lapsed);
        crate::wake::post();
        if let Some(port) = &tap.port {
            CGEvent::tap_enable(port, true);
        }
        return event.as_ptr();
    }
    // SAFETY: macOS's event, alive for the call.
    let at = CGEvent::location(Some(unsafe { event.as_ref() }));
    let hangs = tap.shared.now().saturating_sub(tap.shared.asked.load(SeqCst)) > HANGS_MS;
    let keep = keeps(kind, hangs, &tap.by);
    if let Some(heard) = sort(kind, [at.x, at.y]).filter(|heard| keep || *heard == Heard::Scroll) {
        let _ = tap.heard.send(heard);
        crate::wake::post();
    }
    if keep { null_mut() } else { event.as_ptr() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_kept_and_a_scroll_never() {
        let by = Cell::new(0);
        assert!(BUTTONS.iter().all(|button| keeps(*button, false, &by)));
        assert!(!keeps(CGEventType::ScrollWheel, false, &by));
        assert_eq!(sort(CGEventType::LeftMouseDown, [3., 4.]), Some(Heard::LeftDown([3., 4.])));
        assert_eq!(sort(CGEventType::OtherMouseDown, [3., 4.]), None);
    }

    #[test]
    fn while_ottospace_hangs_clicks_go_by_and_a_release_follows_its_press() {
        let by = Cell::new(0);
        let (down, up) = (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp);
        // Let by as it hung: its release too, though it answers again.
        assert!(!keeps(down, true, &by) && !keeps(up, false, &by));
        // Kept before it hung: its release is kept too.
        assert!(keeps(down, false, &by) && keeps(up, true, &by));
        // Another button's is its own.
        assert!(!keeps(down, true, &by) && keeps(CGEventType::RightMouseDown, false, &by));
        assert!(!keeps(up, false, &by));
    }
}
