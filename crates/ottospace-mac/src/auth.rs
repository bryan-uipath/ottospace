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

/// Whether the app in front is the system's own screen: the screen saver or the login window (a
/// locked screen). Under the Curtain ottospace is not brought in front of it.
pub fn system_in_front() -> bool {
    const SYSTEM: [&str; 2] = ["com.apple.ScreenSaver.Engine", "com.apple.loginwindow"];
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let id = front.and_then(|app| app.bundleIdentifier()).map(|id| id.to_string());
    id.is_some_and(|id| SYSTEM.contains(&id.as_str()))
}

/// The app that draws LocalAuthentication's sheet (`coreautha`): it comes to the front while it asks.
const SHEET_APP: &str = "com.apple.LocalAuthentication.UIAgent";

/// The level of macOS's Touch ID or password sheet while it is on screen: its app's lowest window
/// layer, so covers under it are under all of that app's windows (a helper window higher up never
/// hides the sheet). None while it shows none. Asks the window server, never the app.
pub fn sheet_level() -> Option<i64> {
    let id = NSString::from_str(SHEET_APP);
    let apps = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    let pids: Vec<i32> = apps.iter().map(|app| app.processIdentifier()).collect();
    if pids.is_empty() {
        return None;
    }
    crate::on_screen::windows().into_iter().filter(|w| pids.contains(&w.pid)).map(|w| w.layer).min()
}
