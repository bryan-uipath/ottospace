//! Changes to ottospace's own window that GPUI does not expose.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, Ordering};

use objc2::ffi::{class_addMethod, class_getInstanceMethod, method_getImplementation};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua,     NSApplication, NSApplicationActivationPolicy, NSApplicationPresentationOptions, NSAutoresizingMaskOptions, NSEvent, NSEventModifierFlags,
    NSEventType, NSFloatingWindowLevel, NSImage, NSNormalWindowLevel, NSScreen, NSScreenSaverWindowLevel, NSView,
    NSWindow, NSWindowCollectionBehavior, NSWindowOcclusionState,
};
use objc2_core_foundation::{CFBoolean, CFString, CFType, CGPoint};
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventType, CGMouseButton, CGScrollEventUnit, CGSessionCopyCurrentDictionary};
use objc2_foundation::{NSPoint, NSRect, NSRectFromString, NSString, NSUserDefaults, ns_string};
use ottospace_core::ax::Frame;

/// One pointer event for `send_mouse`. `x`, `y`: points from the top-left of the view.
#[derive(Clone, Copy, Debug)]
pub struct Mouse {
    pub kind: MouseKind,
    pub x: f64,
    pub y: f64,
    pub clicks: isize,
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseKind {
    Down,
    Up,
    /// A move with no button held.
    Move,
    /// A move with the button held.
    Drag,
    /// The right button: a press, a release.
    RightDown,
    RightUp,
    /// The middle button (a mouse's wheel, pressed): a press, a move held, a release.
    MiddleDown,
    MiddleDrag,
    MiddleUp,
    /// The scroll wheel, by `dx`, `dy`: points if `precise` (a trackpad), else lines (a mouse
    /// wheel); both in whole numbers, rounded. Positive `dy` scrolls back, as AppKit counts.
    Wheel {
        dx: f64,
        dy: f64,
        precise: bool,
    },
    /// The pointer leaves the window, or comes back into it.
    Exit,
    Enter,
}

/// AppKit's menus, sheets and pickers light (`light`), else as the system's.
pub fn appearance(light: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: a constant of AppKit's; none while it has no such name.
    let look = light.then(|| NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua })).flatten();
    NSApplication::sharedApplication(mtm).setAppearance(look.as_deref());
}

/// Whether macOS is light now. Its own setting, as `appearance` sets what AppKit says of the app.
pub fn system_light() -> bool {
    let style = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleInterfaceStyle"));
    style.is_none_or(|style| style.to_string() != "Dark")
}

/// Set GPUI's backing layer only. Return the actual setting if it changed.
///
/// # Safety
/// `ns_view` must point to a live GPUI `NSView`, on the main thread.
pub unsafe fn set_display_sync(ns_view: *mut c_void, enabled: bool) -> Option<bool> {
    let view = unsafe { &*(ns_view as *const NSView) };
    let layer = view.layer()?.downcast::<objc2_quartz_core::CAMetalLayer>().ok()?;
    if layer.displaySyncEnabled() == enabled {
        return None;
    }
    layer.setDisplaySyncEnabled(enabled);
    Some(layer.displaySyncEnabled())
}

/// The window server's number for the view's window (a `CGWindowID`), or 0 if it has none.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread.
pub unsafe fn number(ns_view: *mut c_void) -> isize {
    let view = unsafe { &*(ns_view as *const NSView) };
    view.window().map_or(0, |window| window.windowNumber())
}

/// True while some of the view's window shows on a screen: GPUI draws it only then.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread.
pub unsafe fn visible(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    view.window().is_some_and(|window| window.occlusionState().contains(NSWindowOcclusionState::Visible))
}

/// Whether the screen is locked, or another user's is on show, as the login session says. The rule is the worker's
/// (`ottospace-worker`'s `screen.rs`): in doubt, locked.
pub fn screen_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return true };
    let says = |key: &'static str| {
        let key = CFString::from_static_str(key);
        // SAFETY: a dictionary of CF objects by CFString; what it gives lives as long as it does.
        let value = unsafe { (session.value(std::ptr::from_ref::<CFString>(&key).cast()) as *const CFType).as_ref() };
        value.map(|value| value.downcast_ref::<CFBoolean>().map(CFBoolean::value))
    };
    says("kCGSSessionOnConsoleKey") != Some(Some(true))
        || !matches!(says("CGSSessionScreenIsLocked"), None | Some(Some(false)))
}

/// True while the view has the keyboard: its window's first responder.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread.
pub unsafe fn first_responder(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    view.window().and_then(|window| window.firstResponder()).is_some_and(|r| std::ptr::addr_eq(&*r, view))
}

/// Makes GPUI draw its window again when frames stopped coming, as after a display went away.
/// GPUI 0.2 draws on a CVDisplayLink of the window's display, made again only by its own
/// `windowDidChangeScreen:`, occlusion and activation handlers; made while the displays change,
/// it may be for a display that is gone, or fail and be none. Two of GPUI's own paths, as AppKit
/// would take them: its delegate's `windowDidChangeScreen:` (the window is its own delegate)
/// makes a new link for the screen the window is on now; the layer marked for display has
/// GPUI's `displayLayer:` draw a frame at the next commit, link or none, and start a link if none.
/// False: the window lacks one of them (not GPUI 0.2's), and what it has was still done.
///
/// # Safety
/// `ns_view` must point to a live GPUI `NSView`, on the main thread, outside GPUI's window lock:
/// not inside one of its platform callbacks (an `App` update from a task or timer is fine).
pub unsafe fn redraw(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return false };
    let delegate: *mut AnyObject = unsafe { msg_send![&*window, delegate] };
    let relinks =
        !delegate.is_null() && unsafe { msg_send![delegate, respondsToSelector: sel!(windowDidChangeScreen:)] };
    if relinks {
        let _: () = unsafe { msg_send![delegate, windowDidChangeScreen: std::ptr::null_mut::<AnyObject>()] };
    }
    relinks & unsafe { display_soon(ns_view) }
}

/// Has GPUI draw and present its window at this run loop pass's commit (its `displayLayer:`), not
/// at the next display-link tick: a frame ready mid-refresh shows a refresh sooner. False: the view
/// has no `displayLayer:` (not GPUI 0.2's), and nothing was asked.
///
/// # Safety
/// `ns_view` must point to a live GPUI `NSView`, on the main thread.
unsafe fn display_soon(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let layer: *mut AnyObject = unsafe { msg_send![view, layer] };
    let draws = !layer.is_null() && unsafe { msg_send![view, respondsToSelector: sel!(displayLayer:)] };
    if draws {
        let _: () = unsafe { msg_send![layer, setNeedsDisplay] };
    }
    draws
}

/// Hands the view a pointer event as AppKit would, by calling its own handler (`mouseDown:` and
/// the like). The event is made here and never posted: the window server, other apps and the
/// real pointer do not see it. The handler runs before this returns.
///
/// `false`: the event could not be made, and nothing was sent.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread, outside any
/// borrow the view's handler takes (for a GPUI view: not inside an `App` update).
pub unsafe fn send_mouse(ns_view: *mut c_void, mouse: Mouse) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let mut flags = NSEventModifierFlags::empty();
    for (held, flag) in [
        (mouse.cmd, NSEventModifierFlags::Command),
        (mouse.ctrl, NSEventModifierFlags::Control),
        (mouse.alt, NSEventModifierFlags::Option),
        (mouse.shift, NSEventModifierFlags::Shift),
    ] {
        if held {
            flags |= flag;
        }
    }
    // AppKit measures from the bottom-left.
    let at = NSPoint::new(mouse.x, view.frame().size.height - mouse.y);
    let number = view.window().map_or(0, |window| window.windowNumber());
    let kind = match mouse.kind {
        MouseKind::Down => NSEventType::LeftMouseDown,
        MouseKind::Up => NSEventType::LeftMouseUp,
        MouseKind::Move => NSEventType::MouseMoved,
        MouseKind::Drag => NSEventType::LeftMouseDragged,
        // AppKit's own constructor leaves the button number 0, which GPUI reads as the left one.
        MouseKind::RightDown | MouseKind::RightUp => {
            let down = mouse.kind == MouseKind::RightDown;
            let event = right(at, down, flags);
            match &event {
                Some(event) if down => view.rightMouseDown(event),
                Some(event) => view.rightMouseUp(event),
                None => {}
            }
            return event.is_some();
        }
        MouseKind::MiddleDown | MouseKind::MiddleDrag | MouseKind::MiddleUp => {
            let event = middle(at, mouse.kind, flags);
            match (&event, mouse.kind) {
                (Some(event), MouseKind::MiddleDown) => view.otherMouseDown(event),
                (Some(event), MouseKind::MiddleUp) => view.otherMouseUp(event),
                (Some(event), _) => view.otherMouseDragged(event),
                (None, _) => {}
            }
            return event.is_some();
        }
        MouseKind::Wheel { dx, dy, precise } => {
            let event = wheel(at, dx, dy, precise, flags);
            if let Some(event) = &event {
                view.scrollWheel(event);
            }
            return event.is_some();
        }
        MouseKind::Exit | MouseKind::Enter => {
            let exit = mouse.kind == MouseKind::Exit;
            let kind = if exit { NSEventType::MouseExited } else { NSEventType::MouseEntered };
            let event = unsafe {
                NSEvent::enterExitEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_trackingNumber_userData(
                    kind, at, flags, 0.0, number, None, 0, 0, std::ptr::null_mut(),
                )
            };
            match &event {
                Some(event) if exit => view.mouseExited(event),
                Some(event) => view.mouseEntered(event),
                None => {}
            }
            return event.is_some();
        }
    };
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, at, flags, 0.0, number, None, 0, mouse.clicks, 1.0,
    );
    let Some(event) = event else { return false };
    match mouse.kind {
        MouseKind::Down => view.mouseDown(&event),
        MouseKind::Up => view.mouseUp(&event),
        MouseKind::Move => view.mouseMoved(&event),
        _ => view.mouseDragged(&event),
    }
    true
}

/// A scroll-wheel event whose `locationInWindow` is `at`. AppKit makes none itself, so it is
/// Quartz's, converted. It belongs to no window, so AppKit reads its place as a screen point,
/// from the bottom-left of the main screen: Quartz counts from the top-left of that screen.
fn wheel(at: NSPoint, dx: f64, dy: f64, precise: bool, flags: NSEventModifierFlags) -> Option<Retained<NSEvent>> {
    let units = if precise { CGScrollEventUnit::Pixel } else { CGScrollEventUnit::Line };
    let event = CGEvent::new_scroll_wheel_event2(None, units, 2, dy.round() as i32, dx.round() as i32, 0)?;
    let screen = NSScreen::screens(MainThreadMarker::new()?).firstObject()?.frame().size.height;
    CGEvent::set_location(Some(&event), CGPoint::new(at.x, screen - at.y));
    CGEvent::set_flags(Some(&event), CGEventFlags(flags.0 as u64));
    NSEvent::eventWithCGEvent(&event)
}

/// A right-button press or release whose `locationInWindow` is `at`, its button number 1: made
/// by Quartz as `wheel`'s is, and placed the same way.
fn right(at: NSPoint, down: bool, flags: NSEventModifierFlags) -> Option<Retained<NSEvent>> {
    let kind = if down { CGEventType::RightMouseDown } else { CGEventType::RightMouseUp };
    let screen = NSScreen::screens(MainThreadMarker::new()?).firstObject()?.frame().size.height;
    let event = CGEvent::new_mouse_event(None, kind, CGPoint::new(at.x, screen - at.y), CGMouseButton::Right)?;
    CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, 1);
    CGEvent::set_flags(Some(&event), CGEventFlags(flags.0 as u64));
    NSEvent::eventWithCGEvent(&event)
}

/// A middle-button press, move or release whose `locationInWindow` is `at`, its button number 2:
/// made by Quartz as `right`'s is.
fn middle(at: NSPoint, kind: MouseKind, flags: NSEventModifierFlags) -> Option<Retained<NSEvent>> {
    let kind = match kind {
        MouseKind::MiddleDown => CGEventType::OtherMouseDown,
        MouseKind::MiddleUp => CGEventType::OtherMouseUp,
        _ => CGEventType::OtherMouseDragged,
    };
    let screen = NSScreen::screens(MainThreadMarker::new()?).firstObject()?.frame().size.height;
    let event = CGEvent::new_mouse_event(None, kind, CGPoint::new(at.x, screen - at.y), CGMouseButton::Center)?;
    CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, 1);
    CGEvent::set_flags(Some(&event), CGEventFlags(flags.0 as u64));
    NSEvent::eventWithCGEvent(&event)
}

/// Makes a middle-button drag reach the view's `mouseDragged:`: GPUI 0.2's view takes
/// `otherMouseDown:` and `otherMouseUp:` but not `otherMouseDragged:`, which AppKit then passes up
/// the responder chain, so a held wheel's moves never came. Its `mouseDragged:` already reads a
/// drag of any button. False: the class has its own, left alone.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn other_drags(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let class = AnyObject::class(view) as *const AnyClass as *mut AnyClass;
    let dragged = unsafe { class_getInstanceMethod(class, sel!(mouseDragged:)) };
    let Some(imp) = (!dragged.is_null()).then(|| unsafe { method_getImplementation(dragged) }).flatten() else {
        return false;
    };
    // Adds only: NO if the class defines `otherMouseDragged:` itself.
    unsafe { class_addMethod(class, sel!(otherMouseDragged:), imp, c"v@:@".as_ptr()) }.as_bool()
}

/// Set while a test's held key is handled: `key_repeating` reads the app's current event,
/// which an event that was never queued is not.
static HELD: AtomicBool = AtomicBool::new(false);

/// Runs `f` as while a key is held down and repeats: `key_repeating` is true in it.
pub fn while_held<R>(f: impl FnOnce() -> R) -> R {
    // Cleared also if `f` unwinds.
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            HELD.store(false, Ordering::Relaxed);
        }
    }
    HELD.store(true, Ordering::Relaxed);
    let _clear = Clear;
    f()
}

/// Hands the view a key that is held down and repeating, as AppKit would, by calling its own
/// `keyDown:`. As `send_mouse`: made here, never posted. `key`: `enter`, `tab`, `space`, or a
/// character the keyboard layout in use types with no modifier on one of the key codes 0 to 50
/// (letters, digits, punctuation: `a`, not `A`). `false`: no such key.
///
/// Not for a key that types nothing (a ⌘ shortcut, Esc, an arrow): the view hands those to the
/// input method first, which takes no event that the system did not queue.
///
/// # Safety
/// As `send_mouse`.
pub unsafe fn send_held_key(ns_view: *mut c_void, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let mut flags = CGEventFlags(0);
    for (held, flag) in
        [(ctrl, CGEventFlags::MaskControl), (alt, CGEventFlags::MaskAlternate), (shift, CGEventFlags::MaskShift)]
    {
        if held {
            flags |= flag;
        }
    }
    let made = |code: u16, flags: CGEventFlags, repeat: i64| {
        let event = CGEvent::new_keyboard_event(None, code, true)?;
        CGEvent::set_flags(Some(&event), flags);
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, repeat);
        NSEvent::eventWithCGEvent(&event)
    };
    // The key's code: fixed for a named key; for a character, the key the layout types it with.
    let types = |code: &u16| {
        let typed = made(*code, CGEventFlags(0), 0).and_then(|event| event.charactersIgnoringModifiers());
        typed.is_some_and(|typed| typed.to_string() == key)
    };
    let code = match key {
        "enter" => Some(36),
        "tab" => Some(48),
        "space" => Some(49),
        _ => (0..=50).find(types),
    };
    let Some(event) = code.and_then(|code| made(code, flags, 1)) else { return false };
    while_held(|| view.keyDown(&event));
    true
}

/// Makes the green button zoom the window instead of entering native fullscreen.
/// Native fullscreen moves the window to its own Space, where other apps' windows cannot follow,
/// so no app window could be hosted there.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn zoom_instead_of_fullscreen(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        let behavior = window.collectionBehavior() & !NSWindowCollectionBehavior::FullScreenPrimary;
        // DisallowsTiling: Split View would also put the window in a fullscreen Space.
        window.setCollectionBehavior(
            behavior
                | NSWindowCollectionBehavior::FullScreenNone
                | NSWindowCollectionBehavior::FullScreenDisallowsTiling,
        );
    }
}

/// The number of the window last zoomed (the green button, Window ▸ Zoom, a title bar
/// double-click), taken by `take_zoom`; 0: none. Every window of the class shares `zoom:`.
static ZOOMED: AtomicIsize = AtomicIsize::new(0);

/// `zoom:`: no zoom; the shell fills the receiver's display instead.
extern "C-unwind" fn zoom_instead(this: &AnyObject, _: Sel, _: *mut AnyObject) {
    // SAFETY: `zoom:` is added to an NSWindow subclass: the receiver is a window.
    let window = unsafe { &*(this as *const AnyObject as *const NSWindow) };
    ZOOMED.store(window.windowNumber(), Ordering::SeqCst);
    crate::wake::post();
}

/// Makes a zoom of the window ask the shell (`take_zoom`) instead of resizing it: `zoom:` is
/// added to the window's class (GPUI's `GPUIWindow`, which inherits NSWindow's), not calling
/// NSWindow's. Every zoom goes through it: the button's `performZoom:`, a menu item's, GPUI's
/// `zoom_window` and title bar double-click. Not the delegate's `windowShouldZoom:toFrame:`:
/// on the CI runner `zoom:` resized the window without asking it. False: the class has a
/// `zoom:` of its own, left alone, and zooms as before.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn zoom_asks(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return false };
    let class = AnyObject::class(&window) as *const AnyClass as *mut AnyClass;
    // SAFETY: `zoom_instead` takes the receiver, the selector and the sender, and returns nothing.
    let imp: Imp = unsafe { std::mem::transmute(zoom_instead as extern "C-unwind" fn(_, _, _)) };
    // Adds only: NO if the class defines `zoom:` itself.
    unsafe { class_addMethod(class, sel!(zoom:), imp, c"v@:@".as_ptr()) }.as_bool()
}

/// Once after each zoom `zoom_asks` turned away: the number of the window zoomed (as `number`).
pub fn take_zoom() -> Option<isize> {
    Some(ZOOMED.swap(0, Ordering::SeqCst)).filter(|n| *n != 0)
}

define_class!(
    // Holds a part of the title bar: AppKit drags a transparent title bar's window by every part
    // no view claims (the private `_opaqueRectForWindowMoveWhenInTitlebar`: one rect a view). It
    // draws nothing, and the press goes to the view under it.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "OttospaceTitlebarHold"]
    struct Hold;

    impl Hold {
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(_opaqueRectForWindowMoveWhenInTitlebar))]
        fn held(&self) -> NSRect {
            self.bounds()
        }
    }
);

thread_local! {
    /// The holds in the main window's view, and the rects they were last given.
    static HOLDS: RefCell<(Vec<Retained<Hold>>, Vec<[f64; 4]>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// Makes a press in any of `rects` the view's, never a move of the window: `[x, y, w, h]`, points
/// from the view's top-left. For one window, the main one.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread.
pub unsafe fn hold_titlebar(ns_view: *mut c_void, rects: &[[f64; 4]]) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(mtm) = MainThreadMarker::new() else { return };
    HOLDS.with_borrow_mut(|(holds, given)| {
        if given == rects {
            return;
        }
        *given = rects.to_vec();
        while holds.len() < rects.len() {
            let hold: Retained<Hold> = unsafe { msg_send![Hold::alloc(mtm), init] };
            // Kept at the top as the window's height changes: `rects`, from the top, stay equal.
            hold.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinYMargin);
            view.addSubview(&hold);
            holds.push(hold);
        }
        for (n, hold) in holds.iter().enumerate() {
            // AppKit asks again only when a view hides or shows, not when it moves.
            hold.setHidden(true);
            if let Some(rect) = rects.get(n) {
                hold.setFrame(frame_in(view, *rect));
                hold.setHidden(false);
            }
        }
    });
}

/// The parts of the title bar AppKit moves the window by, as last given to the window server:
/// `[x, y, w, h]`, points from the view's top-left. For tests. None: this macOS does not say.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread.
pub unsafe fn drag_region(ns_view: *mut c_void) -> Option<Vec<[f64; 4]>> {
    let view = unsafe { &*(ns_view as *const NSView) };
    let window = view.window()?;
    let says: bool = unsafe { msg_send![&*window, respondsToSelector: sel!(_lastDragRegionDataDescription)] };
    if !says {
        return None;
    }
    // A line a rect: `{{0, 268}, {80, 9}}`, from the bottom-left.
    let said: Option<Retained<NSString>> = unsafe { msg_send![&*window, _lastDragRegionDataDescription] };
    let height = view.bounds().size.height;
    let rect = |line: &str| {
        let NSRect { origin, size } = NSRectFromString(&NSString::from_str(line.trim()));
        [origin.x, height - origin.y - size.height, size.width, size.height]
    };
    Some(said?.to_string().lines().filter(|line| line.trim().starts_with("{{")).map(rect).collect())
}

/// Presses the window's zoom as its green button does (`performZoom:`). True if `zoom_asks`
/// took it, as `take_zoom` will say.
///
/// # Safety
/// As `zoom_asks`.
pub unsafe fn press_zoom(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.performZoom(None);
    }
    ZOOMED.load(Ordering::SeqCst) != 0
}

/// Keeps a test run's window drawn wherever the user is: above ordinary windows, and on every
/// Space, a fullscreen app's included. GPUI does not draw a window that nobody can see, and a
/// test that waits for layout would then time out. With `click_through`, clicks pass to what is
/// under it, so a stray click cannot bring the test app forward or close its window; and its
/// sliver is above the user's Curtain (`curtain_panel`) too, which would hide all of it.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn keep_on_top(ns_view: *mut c_void, click_through: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setLevel(if click_through { NSScreenSaverWindowLevel + 1 } else { NSFloatingWindowLevel });
        // Auxiliary, not None: only an auxiliary window may sit over a fullscreen Space.
        let behavior = window.collectionBehavior() & !NSWindowCollectionBehavior::FullScreenNone;
        window.setCollectionBehavior(
            behavior | NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        window.setIgnoresMouseEvents(click_through);
    }
}

/// Makes the view's panel (GPUI's pop-up, non-activating) float over other apps' ordinary
/// windows, as a hosted app's is, while this app is not the front one: kept when it deactivates,
/// on the one Space it was shown on (not every Space), out of ⌘` and Mission Control.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn float_panel(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setLevel(NSFloatingWindowLevel);
        window.setHidesOnDeactivate(false);
        // A click does not make it key: the keys stay with the app in front.
        let _: () = unsafe { msg_send![&*window, setBecomesKeyOnlyIfNeeded: true] };
        // Managed, not Transient (which floats to the Space on show): it stays on its own.
        let behavior = window.collectionBehavior()
            & !(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Transient);
        window.setCollectionBehavior(
            behavior | NSWindowCollectionBehavior::Managed | NSWindowCollectionBehavior::IgnoresCycle,
        );
    }
}

/// A `float_panel` with nothing of macOS's round it: no shadow (it outlines the room round Ask's card), no
/// fade as it goes out and back (`give_keys`).
///
/// # Safety
/// As `float_panel`.
pub unsafe fn bare_panel(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setHasShadow(false);
        window.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
    }
}

/// Makes the view's window the side rail's: over other apps, on every Space of its display, a full
/// screen app's too. Click-through until `click_through` says otherwise.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn rail_panel(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return };
    // No title bar: macOS rounds the corners of a window with one. A new mask drops the first responder.
    window.setStyleMask(window.styleMask() & !objc2_app_kit::NSWindowStyleMask::Titled);
    window.makeFirstResponder(Some(view));
    window.setLevel(NSFloatingWindowLevel);
    window.setHidesOnDeactivate(false);
    window.setHasShadow(false);
    window.setIgnoresMouseEvents(true);
    let _: () = unsafe { msg_send![&*window, setBecomesKeyOnlyIfNeeded: true] };
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
}

/// Makes a `rail_panel` the desktop's backdrop instead: under every app's window, on no full screen
/// app's Space.
///
/// # Safety
/// As `rail_panel`.
pub unsafe fn backdrop_panel(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return };
    window.setLevel(NSNormalWindowLevel - 1);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
}

/// The backdrop over the apps on its display (`front`), a full screen one too, until one comes to the front. Then
/// left where it is `among` their windows, or under them all again.
///
/// # Safety
/// As `rail_panel`.
pub unsafe fn backdrop_front(ns_view: *mut c_void, front: bool, among: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return };
    // Only a change: setting its level may move it over its peers.
    let level = if among { NSNormalWindowLevel } else { NSNormalWindowLevel - 1 };
    if window.level() != level {
        window.setLevel(level);
    }
    let full_screen = NSWindowCollectionBehavior::FullScreenAuxiliary;
    let behavior = window.collectionBehavior() & !full_screen;
    window.setCollectionBehavior(if front { behavior | full_screen } else { behavior });
    if front {
        window.orderFrontRegardless();
    }
}

/// The view's window back from the Dock, if it is minimized there.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn unminimize(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window().filter(|window| window.isMiniaturized()) {
        window.deminiaturize(None);
    }
}

/// Whether the view's window lets every click through to what is under it.
///
/// # Safety
/// As `rail_panel`.
pub unsafe fn click_through(ns_view: *mut c_void, on: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setIgnoresMouseEvents(on);
    }
}

/// Makes a `float_panel` key without activating ottospace (a non-activating panel, as Spotlight's):
/// its keys come to it, the main window stays where it is. The app in front before it, to give
/// the keyboard back to (`give_keys`); none if ottospace was.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn take_keys(ns_view: *mut c_void) -> Option<i32> {
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let pid = front.map(|app| app.processIdentifier()).filter(|pid| *pid != std::process::id() as i32);
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.makeKeyAndOrderFront(None);
    }
    pid
}

/// The panel (`ns_view`, if still open) key no more, still on show (out and back); the keyboard
/// back to `pid`, the app `take_keys` found in front, while it still is: not if the user went to
/// another app, or to ottospace, meanwhile.
///
/// # Safety
/// `ns_view`, if given, must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn give_keys(ns_view: Option<*mut c_void>, pid: Option<i32>) {
    let window = ns_view.and_then(|view| unsafe { &*(view as *const NSView) }.window());
    if let Some(window) = window.filter(|window| window.isKeyWindow()) {
        window.orderOut(None);
        window.orderFrontRegardless();
    }
    if let Some(pid) = pid.filter(|pid| crate::ax::is_active(*pid))
        && let Some(app) = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
    {
        app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
    }
}

/// Whether ↵ (or the keypad's enter) is held down now, whichever app its press went to: the
/// keyboard is given back only once it is up, so its repeats never reach that app.
pub fn return_down() -> bool {
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
    [36, 76].iter().any(|key| CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, *key))
}

/// Whether the window of `ns_view` has the keyboard.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn is_key(ns_view: *mut c_void) -> bool {
    unsafe { &*(ns_view as *const NSView) }.window().is_some_and(|window| window.isKeyWindow())
}

/// A window of the Curtain's: over every app, the menu bar, full-screen apps and
/// every Space; out of the window cycle; a click never makes it key, so the keys stay with
/// ottospace's window. Its blur is GPUI's (`WindowBackgroundAppearance::Blurred`).
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn curtain_panel(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return };
    window.setLevel(NSScreenSaverWindowLevel);
    window.setHidesOnDeactivate(false);
    // The pointer's moves come to it while ottospace is not in front: the eyes follow them.
    window.setAcceptsMouseMovedEvents(true);
    let _: () = unsafe { msg_send![&*window, setBecomesKeyOnlyIfNeeded: true] };
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
}

/// The main window's Spaces before the Curtain, while it is up: set again when it lifts.
static SPACES_KEPT: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);

/// While the Curtain is up, the main window is on every Space, so a Space switched to still has it
/// (and the keys); off, its Spaces as they were. Ends with the window.
///
/// # Safety
/// As `curtain_panel`.
pub unsafe fn curtain_spaces(ns_view: *mut c_void, on: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    let Some(window) = view.window() else { return };
    let mut kept = SPACES_KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match (on, *kept) {
        (true, None) => {
            let was = window.collectionBehavior();
            *kept = Some(was.0);
            // AppKit refuses both: joining every Space replaces moving to the active one.
            let all = (was & !NSWindowCollectionBehavior::MoveToActiveSpace) | NSWindowCollectionBehavior::CanJoinAllSpaces;
            window.setCollectionBehavior(all);
        }
        (false, Some(was)) => {
            *kept = None;
            window.setCollectionBehavior(NSWindowCollectionBehavior(was));
        }
        _ => {}
    }
}

/// A panel's window level: comment mode's overlay's, or a Curtain window's
/// (`ottospace_core::curtain::cover_level`: under macOS's sheet while it asks, else screen-saver level).
///
/// # Safety
/// As `curtain_panel`.
pub unsafe fn curtain_level(ns_view: *mut c_void, level: i64) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setLevel(level as isize);
    }
}

/// A Curtain window's whole picture, its blur too, as much as shows (0 to 1); `through`: clicks
/// pass to what is under it (its lift fading over the workspace).
///
/// # Safety
/// As `curtain_panel`.
pub unsafe fn curtain_alpha(ns_view: *mut c_void, alpha: f64, through: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setAlphaValue(alpha.clamp(0., 1.));
        window.setIgnoresMouseEvents(through);
    }
}

/// The alpha at which a window over others looks opaque, yet macOS does not call them hidden: under one at
/// 1, a covered app's web pages stop (tried on macOS 26, 2026-12-30: 0.999 is enough, over all that cover).
pub const LETS_BEHIND_DRAW: f64 = 0.999;

/// Whether what is under the view's window draws on while it covers it (`LETS_BEHIND_DRAW`).
///
/// # Safety
/// As `curtain_panel`.
pub unsafe fn let_behind_draw(ns_view: *mut c_void, on: bool) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.setAlphaValue(if on { LETS_BEHIND_DRAW } else { 1. });
    }
}

/// The view's window's alpha.
///
/// # Safety
/// As `curtain_panel`.
pub unsafe fn alpha(ns_view: *mut c_void) -> Option<f64> {
    let view = unsafe { &*(ns_view as *const NSView) };
    view.window().map(|window| window.alphaValue())
}

/// The system's Reduce Transparency.
pub fn reduce_transparency() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}

/// Whether the view's window is on the Space shown.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn on_active_space(ns_view: *mut c_void) -> bool {
    let view = unsafe { &*(ns_view as *const NSView) };
    view.window().is_some_and(|window| window.isOnActiveSpace())
}

/// Puts the window in front of other apps' windows without making this app the front app.
/// For when another app is to keep the keyboard, with ottospace visible under its window.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn order_front(ns_view: *mut c_void) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        window.orderFrontRegardless();
    }
}

/// `at` (x, y, width, height in points from the view's top left) as a frame in `view`: AppKit
/// measures from the bottom left, unless the view says it is flipped (GPUI's is).
fn frame_in(view: &NSView, at: [f64; 4]) -> objc2_foundation::NSRect {
    let y = if view.isFlipped() { at[1] } else { view.frame().size.height - at[1] - at[3] };
    objc2_foundation::NSRect::new(NSPoint::new(at[0], y), objc2_foundation::NSSize::new(at[2], at[3]))
}

/// Adds a native push button titled `title` to the view, `at` points from its top left: a
/// control with a label in the window's accessibility tree, which a GPUI view has none of.
/// For the canary, so a test can circle something an app's tree names.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn add_button(ns_view: *mut c_void, title: &str, at: [f64; 4]) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let view = unsafe { &*(ns_view as *const NSView) };
    let button = unsafe {
        objc2_app_kit::NSButton::buttonWithTitle_target_action(
            &objc2_foundation::NSString::from_str(title),
            None,
            None,
            mtm,
        )
    };
    button.setFrame(frame_in(view, at));
    view.addSubview(&button);
}

/// Gives the view's window the accessibility subrole `subrole` (`AXDialog`): what another app
/// reads of it. For the canary, whose GPUI windows are all standard.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn set_subrole(ns_view: *mut c_void, subrole: &str) {
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        let subrole = objc2_foundation::NSString::from_str(subrole);
        let _: () = unsafe { msg_send![&*window, setAccessibilitySubrole: &*subrole] };
    }
}

/// Moves the view's window so its top left is at `x`, `y`, in Accessibility's coordinates
/// (global, from the main screen's top left). Unconstrained: off screen if asked. For the canary.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn move_to(ns_view: *mut c_void, x: f64, y: f64) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let view = unsafe { &*(ns_view as *const NSView) };
    let height = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    if let Some(window) = view.window() {
        window.setFrameTopLeftPoint(NSPoint::new(x, height - y));
    }
}

/// The view's window frame `[x, y, w, h]` in Accessibility's coordinates. For the canary.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn frame(ns_view: *mut c_void) -> Option<[f64; 4]> {
    let mtm = MainThreadMarker::new()?;
    let view = unsafe { &*(ns_view as *const NSView) };
    let height = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    let f = view.window()?.frame();
    Some([f.origin.x, height - f.origin.y - f.size.height, f.size.width, f.size.height])
}

/// An AppKit rect (from the main screen's bottom left) in Accessibility's coordinates.
pub(crate) fn flipped(r: objc2_foundation::NSRect, mtm: MainThreadMarker) -> Frame {
    let height = NSScreen::screens(mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
    Frame::new(r.origin.x, height - r.origin.y - r.size.height, r.size.width, r.size.height)
}

/// Where the view's window is, in Accessibility's coordinates.
pub struct Placement {
    pub window: Frame,
    /// The whole of the screen the window is on.
    pub screen: Frame,
    /// What the menu bar and the Dock leave of it, as they are now.
    pub visible: Frame,
    /// How tall the strip is that the camera housing cuts into, at the screen's top. 0: none.
    pub safe_top: f64,
}

/// # Safety
/// `ns_view` must point to a live `NSView`, and this must run on the main thread.
pub unsafe fn placement(ns_view: *mut c_void) -> Option<Placement> {
    let mtm = MainThreadMarker::new()?;
    let view = unsafe { &*(ns_view as *const NSView) };
    let window = view.window()?;
    let screen = window.screen()?;
    Some(Placement {
        window: flipped(window.frame(), mtm),
        screen: flipped(screen.frame(), mtm),
        visible: flipped(screen.visibleFrame(), mtm),
        safe_top: screen.safeAreaInsets().top,
    })
}

/// Moves and sizes the view's window to `frame` (Accessibility's coordinates). Unconstrained:
/// over the menu bar if asked.
///
/// # Safety
/// As `placement`.
pub unsafe fn set_frame(ns_view: *mut c_void, frame: Frame) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let view = unsafe { &*(ns_view as *const NSView) };
    if let Some(window) = view.window() {
        // AppKit measures from the main screen's bottom left.
        let screens = NSScreen::screens(mtm);
        let height = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
        let origin = NSPoint::new(frame.x, height - frame.y - frame.h);
        // Off every screen, a window has none, and GPUI aborts on that: it stays where it is.
        // e.g. the dragged rail's chip, the pointer at the last display's right edge.
        let to = Frame { y: origin.y, ..frame };
        let on = |s: objc2_foundation::NSRect| Frame::new(s.origin.x, s.origin.y, s.size.width, s.size.height);
        if !screens.iter().any(|screen| on(screen.frame()).intersects(&to)) {
            return;
        }
        window.setFrame_display(
            objc2_foundation::NSRect::new(origin, objc2_foundation::NSSize::new(frame.w, frame.h)),
            true,
        );
    }
}

/// While this app is the one in front, the menu bar and the Dock stay away until the pointer
/// reaches their edge. `false`: as the system has them. Ends with the process. Under the
/// Curtain's guard, kept for when it ends.
pub fn hide_bars(on: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let hidden = NSApplicationPresentationOptions::AutoHideMenuBar | NSApplicationPresentationOptions::AutoHideDock;
    let options = if on { hidden } else { NSApplicationPresentationOptions::Default };
    let mut guarded = GUARDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match guarded.as_mut() {
        Some(kept) => *kept = options.0,
        None => NSApplication::sharedApplication(mtm).setPresentationOptions(options),
    }
}

/// The Curtain's guard while this app is in front: ⌘Tab off, the Dock and the menu bar gone, Hide
/// off, screen corners off (macOS 27; an older macOS drops the bit). AppKit refuses process
/// switching, and a hidden menu bar, without `HideDock`. Force Quit stays.
pub const CURTAIN_GUARD: usize = (1 << 1) | (1 << 3) | (1 << 5) | (1 << 8) | (1 << 15);

/// The options before the Curtain's guard, while it holds: set again when it ends.
static GUARDED: std::sync::Mutex<Option<usize>> = std::sync::Mutex::new(None);

/// The Curtain's guard on (`CURTAIN_GUARD`, what was set kept) or off (what was kept, set again).
/// Ends with the process, as all presentation options.
pub fn curtain_guard(on: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let mut guarded = GUARDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match (on, *guarded) {
        (true, None) => {
            *guarded = Some(app.presentationOptions().0);
            app.setPresentationOptions(NSApplicationPresentationOptions(CURTAIN_GUARD));
        }
        (false, Some(kept)) => {
            *guarded = None;
            app.setPresentationOptions(NSApplicationPresentationOptions(kept));
        }
        _ => {}
    }
}

/// True while the app in front keeps the menu bar or the Dock away: the system's state, the
/// same from any process. For the canary.
pub fn bars_hidden() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    NSApplication::sharedApplication(mtm).currentSystemPresentationOptions()
        != NSApplicationPresentationOptions::Default
}

/// The app's windows shown again after a hide (⌘H), the app in front kept in front. For tests.
pub fn unhide_without_activation() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(mtm).unhideWithoutActivation();
}

/// A native checkbox of the canary's: a press (a click or `AXPress`) turns it on or off.
pub struct Checkbox(Retained<objc2_app_kit::NSButton>);

impl Checkbox {
    pub fn on(&self) -> bool {
        self.0.state() != 0
    }
}

/// Adds a native checkbox titled `title` to the view, `at` points from its top left, enabled or
/// not: a control a test can press through sneak mode and then read. For the canary.
///
/// # Safety
/// As `add_button`.
pub unsafe fn add_checkbox(ns_view: *mut c_void, title: &str, at: [f64; 4], enabled: bool) -> Option<Checkbox> {
    let mtm = MainThreadMarker::new()?;
    let view = unsafe { &*(ns_view as *const NSView) };
    let title = objc2_foundation::NSString::from_str(title);
    let checkbox = unsafe { objc2_app_kit::NSButton::checkboxWithTitle_target_action(&title, None, None, mtm) };
    checkbox.setFrame(frame_in(view, at));
    checkbox.setEnabled(enabled);
    view.addSubview(&checkbox);
    Some(Checkbox(checkbox))
}

/// A text field the canary added (`add_field`).
pub struct Field(Retained<objc2_app_kit::NSTextField>);

impl Field {
    pub fn value(&self) -> String {
        self.0.stringValue().to_string()
    }
}

/// Adds an editable text field to the view, `at` points from its top left: a field a task's
/// `app_set` can write and a test then read. For the canary.
///
/// # Safety
/// As `add_button`.
pub unsafe fn add_field(ns_view: *mut c_void, at: [f64; 4]) -> Option<Field> {
    let mtm = MainThreadMarker::new()?;
    let view = unsafe { &*(ns_view as *const NSView) };
    let field = objc2_app_kit::NSTextField::textFieldWithString(&objc2_foundation::NSString::from_str(""), mtm);
    field.setFrame(frame_in(view, at));
    view.addSubview(&field);
    Some(Field(field))
}

/// Makes this process a background app: no Dock icon, no place in the app switcher, and it does
/// not come to the front when it starts. For test runs, which must not take the user's keyboard.
pub fn stay_in_background() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}

/// True while the event being handled is a key held down, repeating. An action bound to a key
/// does not see this, and a held ⌘Q must not answer its own question.
pub fn key_repeating() -> bool {
    if HELD.load(Ordering::Relaxed) {
        return true;
    }
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let event = NSApplication::sharedApplication(mtm).currentEvent();
    // Only a key event has `isARepeat`: asking another kind raises.
    event.is_some_and(|event| event.r#type() == NSEventType::KeyDown && event.isARepeat())
}

/// Shows `icon` (the bytes of an .icns or image file) in the Dock and the app switcher.
/// A bare binary has no bundle to take an icon from, so without this it gets the generic one.
/// Does nothing off the main thread or if the bytes are not an image.
pub fn set_dock_icon(icon: &[u8]) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let data = objc2_foundation::NSData::with_bytes(icon);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

/// Shows the standard About panel: "Version 0.1.0 (a4a2582c0ffe, 2026-11-12T08:09:00Z)". A bare binary has no
/// Info.plist to read them from. Does nothing off the main thread.
pub fn show_about(version: &str, build: &str) {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionVersion};
    use objc2_foundation::{NSDictionary, NSString};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let (version, build) = (NSString::from_str(version), NSString::from_str(build));
    let values: [&AnyObject; 2] = [version.as_ref(), build.as_ref()];
    // SAFETY: AppKit's own keys, on the main thread.
    let keys = unsafe { [NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionVersion] };
    let options = NSDictionary::from_slices(&keys, &values);
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.orderFrontStandardAboutPanelWithOptions(&options) };
}

/// The canary's `AXManualAccessibility`, as an Electron app keeps it: what was last written, and
/// how many writes on and off came. For the canary only (`answer_manual_accessibility`).
static MANUAL: AtomicBool = AtomicBool::new(false);
static MANUAL_ONS: AtomicIsize = AtomicIsize::new(0);
static MANUAL_OFFS: AtomicIsize = AtomicIsize::new(0);
/// NSApplication's own methods, for every other attribute.
static APP_SET: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static APP_SETTABLE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static APP_VALUE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

fn is_manual(attribute: *mut AnyObject) -> bool {
    // SAFETY: AppKit passes the attribute's name, an NSString.
    let name = unsafe { attribute.cast::<objc2_foundation::NSString>().as_ref() };
    let manual = ottospace_core::ax_mode::Attribute::ManualAccessibility.name();
    name.is_some_and(|name| name.to_string() == manual)
}

extern "C-unwind" fn manual_set(this: &AnyObject, sel: Sel, value: *mut AnyObject, attribute: *mut AnyObject) {
    if is_manual(attribute) {
        // SAFETY: a write of a boolean attribute brings an NSNumber.
        let on = unsafe { value.cast::<objc2_foundation::NSNumber>().as_ref() }.is_some_and(|n| n.boolValue());
        MANUAL.store(on, Ordering::SeqCst);
        let count = if on { &MANUAL_ONS } else { &MANUAL_OFFS };
        count.fetch_add(1, Ordering::SeqCst);
        return;
    }
    let imp = APP_SET.load(Ordering::SeqCst);
    if !imp.is_null() {
        // SAFETY: NSApplication's own `accessibilitySetValue:forAttribute:`.
        let f: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject, *mut AnyObject) =
            unsafe { std::mem::transmute(imp) };
        f(this, sel, value, attribute);
    }
}

extern "C-unwind" fn manual_settable(this: &AnyObject, sel: Sel, attribute: *mut AnyObject) -> objc2::runtime::Bool {
    if is_manual(attribute) {
        return objc2::runtime::Bool::YES;
    }
    let imp = APP_SETTABLE.load(Ordering::SeqCst);
    if imp.is_null() {
        return objc2::runtime::Bool::NO;
    }
    // SAFETY: NSApplication's own `accessibilityIsAttributeSettable:`.
    let f: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> objc2::runtime::Bool =
        unsafe { std::mem::transmute(imp) };
    f(this, sel, attribute)
}

extern "C-unwind" fn manual_value(this: &AnyObject, sel: Sel, attribute: *mut AnyObject) -> *mut AnyObject {
    if is_manual(attribute) {
        let number = objc2_foundation::NSNumber::new_bool(MANUAL.load(Ordering::SeqCst));
        return Retained::autorelease_return(Retained::into_super(number)).cast();
    }
    let imp = APP_VALUE.load(Ordering::SeqCst);
    if imp.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: NSApplication's own `accessibilityAttributeValue:`.
    let f: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> *mut AnyObject =
        unsafe { std::mem::transmute(imp) };
    f(this, sel, attribute)
}

/// Makes this app answer `AXManualAccessibility` as an Electron app does, starting `on`: settable,
/// read back, and each write counted (`manual_accessibility`). For the canary: a test of
/// ottospace's writes on and off. False: the app's class has these methods itself.
pub fn answer_manual_accessibility(on: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    MANUAL.store(on, Ordering::SeqCst);
    let app = NSApplication::sharedApplication(mtm);
    let class = AnyObject::class(&app) as *const AnyClass as *mut AnyClass;
    let base = AnyClass::get(c"NSApplication").map_or(std::ptr::null_mut(), |c| c as *const AnyClass as *mut AnyClass);
    let original = |sel: Sel, keep: &AtomicPtr<c_void>| {
        let method = unsafe { class_getInstanceMethod(base, sel) };
        let imp = (!method.is_null()).then(|| unsafe { method_getImplementation(method) }).flatten();
        keep.store(imp.map_or(std::ptr::null_mut(), |imp| imp as *mut c_void), Ordering::SeqCst);
    };
    original(sel!(accessibilitySetValue:forAttribute:), &APP_SET);
    original(sel!(accessibilityIsAttributeSettable:), &APP_SETTABLE);
    original(sel!(accessibilityAttributeValue:), &APP_VALUE);
    // SAFETY: each function takes the receiver, the selector and the method's arguments.
    let (set, settable, value): (Imp, Imp, Imp) = unsafe {
        (
            std::mem::transmute(manual_set as extern "C-unwind" fn(_, _, _, _)),
            std::mem::transmute(manual_settable as extern "C-unwind" fn(_, _, _) -> _),
            std::mem::transmute(manual_value as extern "C-unwind" fn(_, _, _) -> _),
        )
    };
    unsafe {
        class_addMethod(class, sel!(accessibilitySetValue:forAttribute:), set, c"v@:@@".as_ptr()).as_bool()
            && class_addMethod(class, sel!(accessibilityIsAttributeSettable:), settable, c"c@:@".as_ptr()).as_bool()
            && class_addMethod(class, sel!(accessibilityAttributeValue:), value, c"@@:@".as_ptr()).as_bool()
    }
}

/// The canary's `AXManualAccessibility` now, and the writes on and off it took.
pub fn manual_accessibility() -> (bool, isize, isize) {
    (MANUAL.load(Ordering::SeqCst), MANUAL_ONS.load(Ordering::SeqCst), MANUAL_OFFS.load(Ordering::SeqCst))
}
