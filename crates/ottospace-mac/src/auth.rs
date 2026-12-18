//! Touch ID, else the login password, as macOS asks it (LocalAuthentication's
//! `deviceOwnerAuthentication`): the Curtain's lift. The answer comes on a system thread.

use std::sync::Mutex;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::NSString;

#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

/// `LAPolicyDeviceOwnerAuthentication`: biometrics or a watch, else the password.
const DEVICE_OWNER: isize = 2;

/// Asks the person to prove it is them, saying `reason`; `done` gets yes or no, once, on a system
/// thread. No: cancelled, failed, or LocalAuthentication missing.
pub fn ask(reason: &str, done: impl FnOnce(bool) + Send + 'static) {
    let Some(class) = AnyClass::get(c"LAContext") else {
        return done(false);
    };
    let context: Option<Retained<AnyObject>> = unsafe { msg_send![class, new] };
    let Some(context) = context else {
        return done(false);
    };
    let done = Mutex::new(Some(done));
    // The context is kept until its reply: the block holds it.
    let held = context.clone();
    let reply = RcBlock::new(move |ok: Bool, _error: *mut AnyObject| {
        let _ = &held;
        if let Some(done) = done.lock().ok().and_then(|mut d| d.take()) {
            done(ok.as_bool());
        }
    });
    let reason = NSString::from_str(reason);
    let _: () =
        unsafe { msg_send![&*context, evaluatePolicy: DEVICE_OWNER, localizedReason: &*reason, reply: &*reply] };
}
