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

/// The desktop's windows for desktop tools, front to back: an app's own (layer 0), not this
/// process's nor one in `skip` (ottospace's hosted ones). A title is read, from its app, only of
/// an app `titled` names; the user is in the front app's first window.
pub fn desktop(
    skip: &[u32],
    only: Option<i32>,
    titled: impl Fn(&str) -> bool,
) -> Vec<ottospace_core::model::desktop::Window> {
    let me = std::process::id() as i32;
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier());
    let mut apps: std::collections::HashMap<i32, (String, String)> = std::collections::HashMap::new();
    let mut titles: std::collections::HashMap<i32, std::collections::HashMap<u32, String>> =
        std::collections::HashMap::new();
    let mut fronted = false;
    let mut desktop = Vec::new();
    for listed in windows() {
        let tiny = listed.frame.w < 2. || listed.frame.h < 2.;
        // `only`: no other process is asked anything (an app-window test run's canary).
        let other = only.is_some_and(|pid| pid != listed.pid);
        if listed.layer != 0 || listed.pid == me || skip.contains(&listed.id) || tiny || other {
            continue;
        }
        // Its bundle id, else its name: `com.tinyspeck.slackmacgap`, `Slack`.
        let (app, name) = (apps.entry(listed.pid))
            .or_insert_with(|| {
                let (bundle, name) = crate::ax::app_identity(listed.pid);
                let name = name.unwrap_or_default();
                (bundle.unwrap_or_else(|| name.clone()), name)
            })
            .clone();
        if app.is_empty() {
            continue;
        }
        let is_front = !fronted && front == Some(listed.pid);
        fronted |= is_front;
        // Each granted app's windows asked once, briefly: a hung app stalls no read.
        let title = (titled(&app))
            .then(|| titles.entry(listed.pid).or_insert_with(|| titles_of(listed.pid)).get(&listed.id).cloned())
            .flatten()
            .unwrap_or_default();
        let (id, pid, frame) = (listed.id, listed.pid, listed.frame);
        desktop.push(ottospace_core::model::desktop::Window { id, pid, app, name, frame, title, front: is_front });
    }
    desktop
}

/// The window the user is in now, as `desktop` marks `front`: the front app's frontmost window,
/// none while ottospace is in front. No app is asked anything: the window server's list alone.
pub fn front_window(skip: &[u32]) -> Option<u32> {
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
    if front == std::process::id() as i32 {
        return None;
    }
    let mine = |w: &&Listed| w.pid == front && w.layer == 0 && !skip.contains(&w.id) && w.frame.w >= 2. && w.frame.h >= 2.;
    windows().iter().find(mine).map(|w| w.id)
}

/// Each window's title, by its id, as `pid` says, briefly.
fn titles_of(pid: i32) -> std::collections::HashMap<u32, String> {
    let titled = |w: crate::ax::Window| Some((w.id()?, w.title()?));
    crate::ax::Window::all_quick(pid).into_iter().filter_map(titled).collect()
}

/// Moves and sizes window `id` of `pid` to `frame` (global points), never raising it; each call
/// brief. One that keeps its size still moves. `insist` (the user asked): it leaves full screen
/// first, and an app that will not at once is asked again for a second. A window gone, or an app
/// that will not, says why.
pub fn place(pid: i32, id: u32, frame: ottospace_core::ax::Frame, insist: bool) -> Result<(), String> {
    use std::time::Duration;
    use objc2_core_foundation::{CGPoint, CGSize};
    let window = crate::ax::Window::all_quick(pid).into_iter().find(|w| w.id() == Some(id));
    let window = window.ok_or("the window is gone")?;
    let (at, size) = (CGPoint::new(frame.x, frame.y), CGSize::new(frame.w, frame.h));
    if insist && window.full_screen() {
        window.leave_full_screen();
        // macOS sets the window's old frame as its animation ends: after that.
        std::thread::sleep(Duration::from_millis(1200));
    }
    // Sized, moved, sized again: a window too big for where it goes is cut to fit there.
    let put = || {
        let _ = window.set_size(size);
        let moved = window.set_position(at);
        let _ = window.set_size(size);
        moved
    };
    let mut moved = put();
    for _ in 0..if insist { 4 } else { 0 } {
        if moved.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        moved = put();
    }
    moved.map(|_| ()).map_err(|err| format!("the app would not move it ({err:?})"))
}

#[cfg(test)]
mod tests {
    /// No title is read of an app not named, and ottospace's own windows are never listed.
    #[test]
    fn the_desktop_lists_no_title_unasked_and_none_of_ours() {
        let me = std::process::id() as i32;
        let desktop = super::desktop(&[], None, |_| false);
        eprintln!("{} windows on the desktop", desktop.len());
        assert!(desktop.iter().all(|w| w.title.is_empty() && w.pid != me && !w.app.is_empty()));
        assert!(desktop.iter().filter(|w| w.front).count() <= 1);
    }

    /// By hand, on a window of the tester's own: `PLACE=<pid>,<window>,<x>,<y>,<w>,<h>`.
    #[test]
    #[ignore = "moves the window it is given"]
    fn a_window_given_moves() {
        let given = std::env::var("PLACE").unwrap();
        let n: Vec<f64> = given.split(',').map(|n| n.parse().unwrap()).collect();
        let frame = ottospace_core::ax::Frame::new(n[2], n[3], n[4], n[5]);
        assert_eq!(super::place(n[0] as i32, n[1] as u32, frame, true), Ok(()));
    }

    #[test]
    fn every_window_listed_has_an_id_and_a_process() {
        let windows = super::windows();
        eprintln!("{} windows on screen", windows.len());
        for window in windows {
            assert!(window.id > 0 && window.pid > 0, "{window:?}");
        }
    }
}
