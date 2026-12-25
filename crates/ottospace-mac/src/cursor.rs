//! The pointer's picture over any app, while ottospace may not be the active one: macOS takes a
//! cursor from the active app alone, unless the window server is told otherwise.

use objc2_app_kit::NSCursor;
use objc2_core_foundation::{CFBoolean, CFString, CFType};

// Private, as `_AXUIElementGetWindow` is: there is no public way to set a cursor from behind.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGSMainConnectionID() -> i32;
    fn CGSSetConnectionProperty(connection: i32, target: i32, key: &CFString, value: &CFType) -> i32;
}

/// ottospace's cursor shows over any app (`on`), or only while it is active, as macOS has it.
fn from_behind(on: bool) {
    let key = CFString::from_static_str("SetsCursorInBackground");
    // SAFETY: this process's own connection; the key and the value outlive the call.
    unsafe {
        let own = CGSMainConnectionID();
        CGSSetConnectionProperty(own, own, &key, CFBoolean::new(on));
    }
}

/// A cross, for pointing at a place on screen. Again each tick: another window's cursor may have
/// come since.
pub fn cross() {
    from_behind(true);
    NSCursor::crosshairCursor().set();
}

/// The arrow back, and the cursor the active app's again.
pub fn restore() {
    NSCursor::arrowCursor().set();
    from_behind(false);
}
