//! An app's extended accessibility mode: the attribute an Electron or Chromium app reads to build
//! its full tree (`ottospace_core::ax_mode`). Reads and writes only; when to write is the core's.
//! Every call is synchronous IPC to the app: run them off the UI thread.

use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::CFBoolean;
use ottospace_core::ax::{Limits, Tree};
use ottospace_core::ax_mode::{Attribute, built};

use crate::ax::{Window, copy_attr, write_attr};
use crate::ax_tree::{self, Fetch};

/// The folder names under the app's `Contents/Frameworks`, for its family. Empty: none, or no bundle.
pub fn frameworks(pid: i32) -> Vec<String> {
    let path = crate::icon::bundle_of(pid).map(|bundle| bundle.join("Contents/Frameworks"));
    let Some(entries) = path.and_then(|path| std::fs::read_dir(path).ok()) else { return Vec::new() };
    entries.filter_map(Result::ok).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}

/// The attribute as the app answers it: `Some(true)` on, `Some(false)` off, `None` no answer
/// (Chrome answers nothing; VS Code reads 0 right after a write that worked).
fn read(pid: i32, attribute: Attribute) -> Option<bool> {
    let app = unsafe { AXUIElement::new_application(pid) };
    copy_attr(&app, attribute.name()).and_then(|v| v.downcast::<CFBoolean>().ok()).map(|on| on.as_bool())
}

/// Nodes in the app's main window's tree, within the reader's limits, and whether its page is in it
/// (`built`). `None`: no window answers.
pub fn look(pid: i32) -> Option<(usize, bool)> {
    tree(pid).map(|tree| (tree.count, built(&tree.root)))
}

fn tree(pid: i32) -> Option<Tree> {
    let window = Window::main_of(pid).or_else(|| Window::standard_of(pid).into_iter().next())?;
    let limits = Limits { millis: Some(500), ..Limits::default() };
    Some(ax_tree::read(&window, limits, Fetch::Batched))
}

/// Whether the mode is on already, before ottospace writes: the attribute reads on, or (with
/// `count`) the tree has its page (`built`). A tree that cannot be read, or not all of it (a
/// busy app, a limit), counts as on: ottospace then never writes over another tool's.
pub fn already(pid: i32, attribute: Attribute, count: bool) -> bool {
    if read(pid, attribute) == Some(true) {
        return true;
    }
    tree(pid).is_none_or(|tree| {
        let cut = tree.truncated.timeout || tree.truncated.nodes || tree.truncated.depth;
        cut || (count && built(&tree.root))
    })
}

/// Writes the attribute. The app's answer is not trusted (Chrome answers -25208 and fills its
/// tree anyway): success is the tree growing (`ax_mode::filled`).
pub fn write(pid: i32, attribute: Attribute, on: bool) -> Result<(), AXError> {
    let app = unsafe { AXUIElement::new_application(pid) };
    write_attr(&app, attribute.name(), CFBoolean::new(on))
}

/// Writes the attribute off. False: Accessibility is refused (`APIDisabled`), so it may still be
/// on: keep its record and try again. Any other answer counts as done (Chrome's is not trusted).
pub fn turn_off(pid: i32, attribute: Attribute) -> bool {
    write(pid, attribute, false) != Err(AXError::APIDisabled)
}
