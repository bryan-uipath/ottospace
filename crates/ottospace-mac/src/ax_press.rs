//! Presses one element of a hosted window for sneak mode: the user typed its label. The element
//! is found again by its path, checked (`ottospace_core::sneak_apps::check`), and that same
//! element is pressed (`AXPress`) or, a text field, focused. A task's agent (`act`) presses or sets
//! a text field's value, never focuses. No event posted.

use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFBoolean, CFRetained, CFString};
use ottospace_core::agent_mode;
use ottospace_core::ax::{Frame, Node};
use ottospace_core::sneak_apps::{self, Press};

use crate::ax::Window;
use crate::ax_tree;

/// What the status bar says when nothing was pressed.
pub const GONE: &str = "the window is gone: nothing was pressed";
const BUSY: &str = "the control is gone or the app did not answer: nothing was pressed";
const REFUSED: &str = "the app refused the press";
/// An agent's act, when the user took the pane or window (or its grant went) while it was found.
const TAKEN: &str = "the user took it, it was covered, agent mode changed, or the Curtain came or went, before the press: nothing was pressed";

/// Finds the element at `path` in the window `id` of `pid` and presses it, if it is still the one
/// labelled (`role`, `at`). Blocking AX IPC with the tree reader's short timeout: off the UI thread.
pub fn press(pid: i32, id: u32, path: &[usize], role: &str, at: Frame) -> Result<Press, &'static str> {
    let (element, press, ..) = found(pid, id, path, role, at)?;
    // The element just checked, not one found again: nothing between the check and the press
    // but the app's own changes in that instant.
    let err = match press {
        Press::Press => unsafe { element.perform_action(&CFString::from_static_str("AXPress")) },
        Press::Focus => unsafe {
            element.set_attribute_value(&CFString::from_static_str("AXFocused"), CFBoolean::new(true))
        },
    };
    answer(err).map(|_| press)
}

/// What a task's agent does to an element (`app_press`, `app_set`).
pub enum Act<'a> {
    /// `AXPress`, never a focus.
    Press,
    /// Its `AXValue` set: a text field's, never a password's. No focus, no key.
    Set(&'a str),
}

/// As `press`, for a task's agent: the element found again and checked, the agent's own rules
/// asked of it again (`agent_mode::act_kind`, no password field above it), then pressed or its
/// value set if `gate`, asked last with its frame on screen now, says the act may go (the user took the pane: it may not); a text
/// field is never focused, so the app never takes the user's keyboard.
pub fn act(
    pid: i32,
    id: u32,
    path: &[usize],
    (role, at): (&str, Frame),
    what: Act,
    gate: impl FnOnce(Frame) -> bool,
) -> Result<(), &'static str> {
    let (element, press, now, secure_above) = found(pid, id, path, role, at)?;
    let set = matches!(what, Act::Set(_));
    if secure_above || agent_mode::act_kind(&now) != Some(set) {
        return Err(sneak_apps::MOVED);
    }
    if !now.frame.is_some_and(gate) {
        return Err(TAKEN);
    }
    let err = match (what, press) {
        (Act::Press, Press::Press) => unsafe { element.perform_action(&CFString::from_static_str("AXPress")) },
        (Act::Set(value), Press::Focus) => unsafe {
            element.set_attribute_value(&CFString::from_static_str("AXValue"), &CFString::from_str(value))
        },
        _ => return Err(sneak_apps::MOVED),
    };
    answer(err)
}

/// The element at `path`, found again; what checking it allows (`sneak_apps::check`); it as read
/// now; and whether a password field is above it.
fn found(
    pid: i32,
    id: u32,
    path: &[usize],
    role: &str,
    at: Frame,
) -> Result<(CFRetained<AXUIElement>, Press, Node, bool), &'static str> {
    let window = Window::find(pid, id).ok_or(GONE)?;
    let f = window.frame().ok_or(GONE)?;
    let frame = Frame { x: f.origin.x, y: f.origin.y, w: f.size.width, h: f.size.height };
    let mut element = window.element();
    let mut secure_above = false;
    for &i in path {
        let (node, children) = ax_tree::node_of(&element).ok_or(BUSY)?;
        secure_above |= agent_mode::secure(&node);
        // As the reader counted them: a child it could not read was left out.
        let mut readable = children.into_iter().filter(|child| ax_tree::node_of(child).is_some());
        element = readable.nth(i).ok_or(sneak_apps::MOVED)?;
    }
    let (now, _) = ax_tree::node_of(&element).ok_or(BUSY)?;
    let press = sneak_apps::check(role, at, frame, &now)?;
    Ok((element, press, now, secure_above))
}

fn answer(err: AXError) -> Result<(), &'static str> {
    match err {
        AXError::Success => Ok(()),
        AXError::CannotComplete => Err(BUSY),
        AXError::InvalidUIElement => Err(sneak_apps::MOVED),
        _ => Err(REFUSED),
    }
}
