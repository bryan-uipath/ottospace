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

/// Whether another app's ordinary window lies over this process's window `under`.
pub fn covered(under: u32) -> bool {
    let me = std::process::id() as i32;
    let listed = windows();
    let Some(at) = listed.iter().position(|w| w.id == under) else { return false };
    let own = listed[at].frame;
    let over = |w: &Listed| {
        let on = w.frame.clip(&own);
        w.layer == 0 && w.pid != me && on.w >= 2. && on.h >= 2.
    };
    listed[..at].iter().any(over)
}

/// Those of `listed` that are the desktop's: an app's ordinary windows (layer 0), and its floating ones
/// (Zoom's popped-out chat), but no strip or tooltip. Above `TOP_LAYER` are the Dock's and the menu bar's
/// too: there only an app with an ordinary window.
fn of_desktop(mut listed: Vec<Listed>) -> Vec<Listed> {
    let own = |w: &Listed| w.layer == 0 && w.frame.w >= 2. && w.frame.h >= 2.;
    let apps: std::collections::HashSet<i32> = listed.iter().filter(|w| own(w)).map(|w| w.pid).collect();
    let app = |w: &Listed| w.layer <= ottospace_core::block::TOP_LAYER || apps.contains(&w.pid);
    listed.retain(|w| own(w) || w.layer > 0 && w.frame.w.min(w.frame.h) >= 100. && app(w));
    listed
}

/// The desktop's windows, front to back: an app's own (`of_desktop`), not this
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
    // `only`: no other process is asked anything (an app-window test run's canary).
    let ours = |w: &Listed| w.pid == me || skip.contains(&w.id) || only.is_some_and(|pid| pid != w.pid);
    for listed in of_desktop(windows().into_iter().filter(|w| !ours(w)).collect()) {
        let floats = listed.layer > 0;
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
        let is_front = !floats && !fronted && front == Some(listed.pid);
        fronted |= is_front;
        // Each granted app's windows asked once, briefly: a hung app stalls no read.
        let title = (!floats && titled(&app))
            .then(|| titles.entry(listed.pid).or_insert_with(|| by_id(listed.pid, crate::ax::Window::title)).get(&listed.id).cloned())
            .flatten()
            .unwrap_or_default();
        let (id, pid, frame) = (listed.id, listed.pid, listed.frame);
        desktop.push(ottospace_core::model::desktop::Window { id, pid, app, name, frame, title, front: is_front, floats });
    }
    desktop
}

/// `desktop`, each with its title and `AXIdentifier` as its app says, briefly: floating ones too.
pub fn listed(skip: &[u32], only: Option<i32>) -> Vec<ottospace_core::model::desktop::Listed> {
    let mut said = std::collections::HashMap::new();
    let windows = desktop(skip, only, |_| false).into_iter().map(|window| {
        let of = said.entry(window.pid).or_insert_with(|| by_id(window.pid, |w| Some((w.title(), w.identifier()))));
        let (title, identifier) = of.remove(&window.id).unwrap_or_default();
        let listed = ottospace_core::model::desktop::Listed::from(window);
        ottospace_core::model::desktop::Listed { title: title.unwrap_or_default(), identifier, ..listed }
    });
    windows.collect()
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

/// What `read` says of each window, by its id, as `pid` says, briefly.
fn by_id<T>(pid: i32, read: impl Fn(&crate::ax::Window) -> Option<T>) -> std::collections::HashMap<u32, T> {
    crate::ax::Window::all_quick(pid).iter().filter_map(|w| Some((w.id()?, read(w)?))).collect()
}

/// Moves and sizes window `id` of `pid` to `frame` (global points), never raising it; each call
/// brief. A window gone, or an app that will not, says why. `insist` (the user asked): one that keeps
/// its size still moves, one in full screen leaves it first, and an app that does not answer or will not
/// yet (it is starting) is asked again for a second.
pub fn place(pid: i32, id: u32, frame: ottospace_core::ax::Frame, insist: bool) -> Result<(), Refused> {
    use objc2_core_foundation::{CGPoint, CGSize};
    use std::time::Duration;
    let (at, size) = (CGPoint::new(frame.x, frame.y), CGSize::new(frame.w, frame.h));
    let put = || {
        let window = crate::ax::Window::all_quick(pid).into_iter().find(|w| w.id() == Some(id));
        let window = window.ok_or(Refused::Gone)?;
        if insist && window.full_screen() {
            window.leave_full_screen();
            // macOS sets the window's old frame as its animation ends: after that.
            std::thread::sleep(Duration::from_millis(1200));
        }
        // Sized, moved, sized again: a window too big for where it goes is cut to fit there.
        let sized = window.set_size(size);
        let moved = if insist { Ok(()) } else { sized }.and_then(|()| window.set_position(at));
        let sized = moved.and_then(|_| window.set_size(size));
        if insist { moved.map(|_| ()) } else { sized }.map_err(|err| Refused::Error(format!("{err:?}")))
    };
    let mut placed = put();
    for _ in 0..if insist { 4 } else { 0 } {
        if placed.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        placed = put();
    }
    placed
}

/// Why a window was not moved.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// Its app does not list it: closed, or the app does not answer.
    Gone,
    Error(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Refused::Gone => write!(f, "the window is gone"),
            Refused::Error(err) => write!(f, "the app would not move it ({err})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use ottospace_core::ax::Frame;
    use ottospace_core::block::Listed;

    #[test]
    fn an_apps_floating_window_is_the_desktops_but_no_menu_bar_apps_nor_a_strip() {
        let of = |id, pid, layer, w, h| Listed { id, pid, layer, frame: Frame::new(0., 0., w, h) };
        let listed = vec![
            of(1, 7, 3, 400., 500.), // Zoom's chat
            of(2, 7, 3, 961., 58.),  // its toolbar
            of(3, 8, 25, 300., 300.), // an app with no ordinary window
            of(4, 9, 3, 400., 500.),  // one whose ordinary windows are minimized
            of(5, 7, 0, 800., 600.),
            of(6, 7, 0, 1., 1.),
        ];
        let found: Vec<_> = super::of_desktop(listed).iter().map(|w| w.id).collect();
        assert_eq!(found, [1, 4, 5]);
    }

    /// No title is read of an app not named, and ottospace's own windows are never listed.
    #[test]
    fn the_desktop_lists_no_title_unasked_and_none_of_ours() {
        let me = std::process::id() as i32;
        let desktop = super::desktop(&[], None, |_| false);
        eprintln!("{} windows on the desktop", desktop.len());
        assert!(desktop.iter().all(|w| w.title.is_empty() && w.pid != me && !w.app.is_empty()));
        assert!(desktop.iter().filter(|w| w.front).count() <= 1);
    }

    /// The same windows, whichever app answers; how many say a title and a name of their own, never which.
    #[test]
    #[ignore = "reads the titles of the windows open on this Mac: run by hand"]
    fn the_windows_listed_with_titles_are_the_desktops() {
        let ids = |all: &mut dyn Iterator<Item = u32>| all.collect::<std::collections::BTreeSet<_>>();
        // A window may come or go between two reads.
        let same = (0..5).any(|_| {
            let desktop = super::desktop(&[], None, |_| false);
            let listed = super::listed(&[], None);
            let titled = listed.iter().filter(|w| !w.title.is_empty()).count();
            let named = listed.iter().filter(|w| w.identifier.is_some()).count();
            eprintln!("{} windows, {titled} with a title, {named} with an identifier", listed.len());
            ids(&mut desktop.iter().map(|w| w.id)) == ids(&mut listed.iter().map(|w| w.id))
        });
        assert!(same);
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
