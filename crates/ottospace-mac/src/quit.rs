//! A quit that waits: AppKit asks the app's delegate `applicationShouldTerminate:` first, and the
//! answer "later" holds the quit until `let_go`. GPUI's delegate has no such method: `hold` adds one.

use std::sync::OnceLock;

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::NSApplication;

/// Asked as a quit starts: true holds it until `let_go`.
static ASK: OnceLock<fn() -> bool> = OnceLock::new();

/// From now on a quit asks `ask` first; true holds it (AppKit then runs its loop in its modal
/// panel mode) until `let_go`. False: the delegate's class has its own `applicationShouldTerminate:`,
/// left alone, or there is no delegate. Main thread only; once.
pub fn hold(ask: fn() -> bool) -> bool {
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
    // NSTerminateLater (2) or NSTerminateNow (1).
    if ASK.get().is_some_and(|ask| ask()) { 2 } else { 1 }
}

/// The held quit goes on. Main thread only.
pub fn let_go() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(true);
    }
}
