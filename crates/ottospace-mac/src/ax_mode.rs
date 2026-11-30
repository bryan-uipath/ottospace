//! An app's extended accessibility mode: the attribute an Electron or Chromium app reads to build
//! its full tree (`ottospace_core::ax_mode`). Reads and writes only; when to write is the core's.
//! Every call is synchronous IPC to the app: run them off the UI thread.

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFBoolean, CFString, CFType};
use ottospace_core::ax::Limits;
use ottospace_core::ax_mode::Attribute;

use crate::ax::Window;
use crate::ax_tree::{self, Fetch};

/// The folder names under the app's `Contents/Frameworks`, for its family. Empty: none, or no bundle.
pub fn frameworks(pid: i32) -> Vec<String> {
    let path = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleURL())
        .and_then(|url| url.path())
        .map(|path| std::path::PathBuf::from(path.to_string()).join("Contents/Frameworks"));
    let Some(entries) = path.and_then(|path| std::fs::read_dir(path).ok()) else { return Vec::new() };
    entries.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}

/// The attribute as the app answers it: `Some(true)` on, `Some(false)` off, `None` no answer
/// (Chrome answers nothing; VS Code reads 0 right after a write that worked).
fn read(pid: i32, attribute: Attribute) -> Option<bool> {
    let app = unsafe { AXUIElement::new_application(pid) };
    let name = CFString::from_str(attribute.name());
    let mut out: *const CFType = std::ptr::null();
    let err = unsafe { app.copy_attribute_value(&name, std::ptr::NonNull::from(&mut out)) };
    if err != AXError::Success || out.is_null() {
        return None;
    }
    let value = unsafe { objc2_core_foundation::CFRetained::from_raw(std::ptr::NonNull::new(out.cast_mut())?) };
    value.downcast::<CFBoolean>().ok().map(|on| on.as_bool())
}

/// Nodes in the app's main window's tree, within the reader's limits. `None`: no window answers.
pub fn nodes(pid: i32) -> Option<usize> {
    let window = Window::main_of(pid).or_else(|| Window::standard_of(pid).into_iter().next())?;
    let limits = Limits { millis: Some(500), ..Limits::default() };
    Some(ax_tree::read(&window, limits, Fetch::Batched).count)
}

/// Whether the mode is on already, before ottospace writes: the attribute reads on, or the tree
/// has `full_nodes` or more. A tree that cannot be read counts as on: ottospace then never writes.
pub fn already(pid: i32, attribute: Attribute, full_nodes: usize) -> bool {
    if read(pid, attribute) == Some(true) {
        return true;
    }
    nodes(pid).is_none_or(|count| count >= full_nodes)
}

/// Writes the attribute. The app's answer is not trusted (Chrome answers -25208 and fills its
/// tree anyway): success is the tree growing (`ax_mode::filled`).
pub fn write(pid: i32, attribute: Attribute, on: bool) -> Result<(), AXError> {
    let app = unsafe { AXUIElement::new_application(pid) };
    let name = CFString::from_str(attribute.name());
    let value: &CFType = CFBoolean::new(on);
    match unsafe { app.set_attribute_value(&name, value) } {
        AXError::Success => Ok(()),
        err => Err(err),
    }
}
