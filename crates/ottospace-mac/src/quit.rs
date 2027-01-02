//! A quit that waits: AppKit asks the app's delegate `applicationShouldTerminate:` first, and the
//! answer "later" holds the quit until `let_go`. GPUI's delegate has no such method: `hold` adds one.

use std::sync::OnceLock;

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

/// What a quit does, asked as it starts (`hold`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Now,
    /// Held (AppKit then runs its loop in its modal panel mode) until `let_go`.
    Later,
    /// Not from here: the quit starts again once this turn of the run loop is over.
    Again,
}

/// Asked as a quit starts.
static ASK: OnceLock<fn() -> Answer> = OnceLock::new();

/// From now on a quit asks `ask` first. False: the delegate's class has its own
/// `applicationShouldTerminate:`, left alone, or there is no delegate. Main thread only; once.
pub fn hold(ask: fn() -> Answer) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: NSApp's delegate, an object, or nil.
    let delegate: *mut AnyObject = unsafe { msg_send![&app, delegate] };
    if delegate.is_null() || ASK.set(ask).is_err() {
        return false;
    }
    // SAFETY: a live object's class.
    let class = unsafe { AnyObject::class(&*delegate) } as *const AnyClass as *mut AnyClass;
    // SAFETY: `should_terminate` takes the receiver, the selector and the sender, and returns
    // NSApplicationTerminateReply (an NSUInteger).
    let imp: Imp = unsafe { std::mem::transmute(should_terminate as extern "C-unwind" fn(_, _, _) -> usize) };
    unsafe { class_addMethod(class, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr()) }.as_bool()
}

extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    // NSTerminateNow (1), NSTerminateLater (2) or NSTerminateCancel (0).
    match ASK.get().map_or(Answer::Now, |ask| ask()) {
        Answer::Now => 1,
        Answer::Later => 2,
        Answer::Again => {
            if let Some(mtm) = MainThreadMarker::new() {
                let app = NSApplication::sharedApplication(mtm);
                let none: *mut AnyObject = std::ptr::null_mut();
                // SAFETY: NSApp's `terminate:`, from the run loop's next turn.
                let _: () =
                    unsafe { msg_send![&app, performSelector: sel!(terminate:), withObject: none, afterDelay: 0.0f64] };
            }
            0
        }
    }
}

/// Every window of the app off the screen, still open: a quit looks done while it waits.
/// Main thread only.
pub fn off_screen() {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.windows().iter().for_each(|window| window.orderOut(None));
        // The next app gets the keyboard now; `hide` hands it over only at the run loop's next turn.
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        // Else they go only at the run loop's next turn, which the wait holds off.
        objc2_quartz_core::CATransaction::flush();
    }
}

/// The held quit goes on. Main thread only.
pub fn let_go() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(true);
    }
}
