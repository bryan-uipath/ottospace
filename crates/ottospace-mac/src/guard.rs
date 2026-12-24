//! While comment mode's panels let a scroll through to the app under them, a click must not follow
//! it there (on a Force Quit button): an event tap hears the buttons first and keeps them.

use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};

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
}

const KEPT: [CGEventType; 6] = [
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::RightMouseDown,
    CGEventType::RightMouseUp,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
];

/// What an event is heard as, and whether it is kept from the app.
fn sort(kind: CGEventType, at: [f64; 2]) -> (Option<Heard>, bool) {
    let heard = match kind {
        CGEventType::LeftMouseDown => Some(Heard::LeftDown(at)),
        CGEventType::LeftMouseUp => Some(Heard::LeftUp(at)),
        CGEventType::RightMouseDown => Some(Heard::RightDown),
        CGEventType::ScrollWheel => Some(Heard::Scroll),
        _ => None,
    };
    (heard, KEPT.contains(&kind))
}

struct Tap {
    heard: Sender<Heard>,
    port: Option<CFRetained<CFMachPort>>,
    lapsed: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
}

/// The tap, on its own thread (a busy main thread must not hold the user's mouse); gone when dropped.
pub struct Guard {
    heard: Receiver<Heard>,
    lapsed: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
}

impl Guard {
    /// `None`: macOS gives no tap (Accessibility is off).
    pub fn start() -> Option<Guard> {
        let (tell, heard) = channel();
        let (ready, is_ready) = channel();
        let (lapsed, over) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (lapses, ends) = (lapsed.clone(), over.clone());
        std::thread::Builder::new()
            .name("comment-guard".into())
            .spawn(move || listen(tell, lapses, ends, &ready))
            .ok()?;
        is_ready.recv().ok()?.then_some(Guard { heard, lapsed, over })
    }

    pub fn heard(&self) -> Vec<Heard> {
        self.heard.try_iter().collect()
    }

    /// macOS switched the tap off for a moment: a click may have gone past it.
    pub fn lapsed(&self) -> bool {
        self.lapsed.load(SeqCst)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.over.store(true, SeqCst);
    }
}

fn listen(heard: Sender<Heard>, lapsed: Arc<AtomicBool>, over: Arc<AtomicBool>, ready: &Sender<bool>) {
    let mask = KEPT.iter().chain([&CGEventType::ScrollWheel]).fold(0u64, |mask, kind| mask | 1 << kind.0);
    let mut tap = Box::new(Tap { heard, port: None, lapsed, over: over.clone() });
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
    while !over.load(SeqCst) {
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
    if tap.over.load(SeqCst) {
        return event.as_ptr();
    }
    if matches!(kind, CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput) {
        tap.lapsed.store(true, SeqCst);
        if let Some(port) = &tap.port {
            CGEvent::tap_enable(port, true);
        }
        return event.as_ptr();
    }
    // SAFETY: macOS's event, alive for the call.
    let at = CGEvent::location(Some(unsafe { event.as_ref() }));
    let (heard, keep) = sort(kind, [at.x, at.y]);
    if let Some(heard) = heard {
        let _ = tap.heard.send(heard);
        crate::wake::post();
    }
    if keep { null_mut() } else { event.as_ptr() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_never_reaches_the_app_and_a_scroll_always_does() {
        let at = [3., 4.];
        assert_eq!(sort(CGEventType::LeftMouseDown, at), (Some(Heard::LeftDown(at)), true));
        assert_eq!(sort(CGEventType::LeftMouseUp, at), (Some(Heard::LeftUp(at)), true));
        assert_eq!(sort(CGEventType::RightMouseDown, at), (Some(Heard::RightDown), true));
        assert_eq!(sort(CGEventType::OtherMouseDown, at), (None, true));
        assert_eq!(sort(CGEventType::ScrollWheel, at), (Some(Heard::Scroll), false));
    }
}
