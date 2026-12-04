//! The windows on screen, front to back, as the window server lists them: for comment mode's
//! pointer (`ottospace_core::block::front_at` picks the one under it). Read-only; asks the window
//! server, not the apps.

use std::ffi::c_void;

use ottospace_core::block::Listed;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const c_void;
    fn CGRectMakeWithDictionaryRepresentation(dict: *const c_void, rect: *mut [f64; 4]) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, at: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: i32, out: *mut c_void) -> bool;
    fn CFRelease(object: *const c_void);
    static kCGWindowNumber: *const c_void;
    static kCGWindowOwnerPID: *const c_void;
    static kCGWindowLayer: *const c_void;
    static kCGWindowBounds: *const c_void;
}

/// `kCFNumberSInt64Type`.
const SINT64: i32 = 4;
/// `kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements`.
const ON_SCREEN: u32 = 1 | (1 << 4);

/// Every window on screen, frontmost first: its id, process, layer and frame (global points).
pub fn windows() -> Vec<Listed> {
    let list = unsafe { CGWindowListCopyWindowInfo(ON_SCREEN, 0) };
    if list.is_null() {
        return Vec::new();
    }
    let number = |dict: *const c_void, key: *const c_void| {
        let value = unsafe { CFDictionaryGetValue(dict, key) };
        let mut out = 0i64;
        let read = !value.is_null() && unsafe { CFNumberGetValue(value, SINT64, (&raw mut out).cast()) };
        read.then_some(out)
    };
    let count = unsafe { CFArrayGetCount(list) };
    let mut windows = Vec::new();
    for at in 0..count {
        let dict = unsafe { CFArrayGetValueAtIndex(list, at) };
        let (id, pid, layer) =
            unsafe { (number(dict, kCGWindowNumber), number(dict, kCGWindowOwnerPID), number(dict, kCGWindowLayer)) };
        let bounds = unsafe { CFDictionaryGetValue(dict, kCGWindowBounds) };
        let mut rect = [0.0; 4];
        let framed = !bounds.is_null() && unsafe { CGRectMakeWithDictionaryRepresentation(bounds, &mut rect) };
        if let (Some(id), Some(pid), Some(layer), true) = (id, pid, layer, framed) {
            let frame = ottospace_core::ax::Frame::new(rect[0], rect[1], rect[2], rect[3]);
            windows.push(Listed { id: id as u32, pid: pid as i32, layer, frame });
        }
    }
    unsafe { CFRelease(list) };
    windows
}

/// Where the pointer is, in global points from the main screen's top left (the AX space). Main
/// thread; `None` off it.
pub fn pointer() -> Option<[f64; 2]> {
    let mtm = objc2::MainThreadMarker::new()?;
    let at = objc2_app_kit::NSEvent::mouseLocation();
    // AppKit measures from the main screen's bottom left.
    let height = objc2_app_kit::NSScreen::screens(mtm).firstObject().map(|s| s.frame().size.height)?;
    Some([at.x, height - at.y])
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_window_listed_has_an_id_and_a_process() {
        let windows = super::windows();
        eprintln!("{} windows on screen", windows.len());
        for window in windows {
            assert!(window.id > 0 && window.pid > 0, "{window:?}");
        }
    }
}
