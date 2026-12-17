//! A right-click menu of AppKit's own (`NSMenu`), for a web pane's page: its entries are the
//! page's (Chromium's), and the one chosen is handed back.

use std::cell::Cell;
use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSControlStateValueOn, NSEvent, NSMenu, NSMenuItem, NSTextField, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// One row of the menu.
pub enum Entry {
    Item { id: i32, title: String, enabled: bool, checked: bool },
    Separator,
}

thread_local! {
    /// The id of the row chosen while the menu was open.
    static CHOSEN: Cell<Option<i32>> = const { Cell::new(None) };
}

define_class!(
    // The rows' target.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OttospaceContextMenuTarget"]
    struct Target;

    impl Target {
        #[unsafe(method(chose:))]
        fn chose(&self, sender: Option<&NSMenuItem>) {
            CHOSEN.set(sender.map(|item| item.tag() as i32));
        }
    }
);

/// Shows `entries` at `x`, `y` (points from the view's top-left) and waits while the user
/// chooses: the id chosen, or none (Esc, a click elsewhere). Only the user's own mouse or keys
/// choose: no event of a socket's reaches a menu that AppKit tracks.
///
/// # Safety
/// `ns_view` must point to a live `NSView`, on the main thread, outside any borrow its handlers take.
pub unsafe fn pop_up(ns_view: *mut c_void, x: f64, y: f64, entries: &[Entry]) -> Option<i32> {
    let mtm = MainThreadMarker::new()?;
    let view = unsafe { &*(ns_view as *const NSView) };
    let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for entry in entries {
        match entry {
            Entry::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Entry::Item { id, title, enabled, checked } => {
                let item = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(title),
                        Some(sel!(chose:)),
                        &NSString::from_str(""),
                    )
                };
                unsafe { item.setTarget(Some(&target)) };
                item.setTag(*id as isize);
                item.setEnabled(*enabled);
                if *checked {
                    item.setState(NSControlStateValueOn);
                }
                menu.addItem(&item);
            }
        }
    }
    CHOSEN.set(None);
    // AppKit measures from the bottom-left.
    let at = NSPoint::new(x, view.frame().size.height - y);
    let none: Option<&NSMenuItem> = None;
    let _: bool = unsafe { msg_send![&menu, popUpMenuPositioningItem: none, atLocation: at, inView: view] };
    CHOSEN.take()
}

/// The right mouse button is down now.
pub fn right_button_down() -> bool {
    NSEvent::pressedMouseButtons() & 2 != 0
}

/// Asks for a name in AppKit's own dialog (`title`, a field, OK and Cancel) and waits: what was
/// typed, or none (Cancel, Esc). Only the user's keys type in a dialog AppKit runs.
///
/// Main thread, outside any borrow a handler takes (a GPUI update).
pub fn ask_name(title: &str, info: &str) -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(info));
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let field =
        NSTextField::initWithFrame(NSTextField::alloc(mtm), NSRect::new(NSPoint::new(0., 0.), NSSize::new(240., 24.)));
    alert.setAccessoryView(Some(&field));
    alert.window().setInitialFirstResponder(Some(&field));
    let answer = alert.runModal();
    (answer == NSAlertFirstButtonReturn).then(|| field.stringValue().to_string())
}
