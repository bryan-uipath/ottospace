//! A file moved to the Trash, as Finder's Move to Trash: the user can put it back.

use std::path::Path;

use objc2_foundation::{NSFileManager, NSString, NSURL};

/// Moves `path` to the user's Trash. Err: why not (gone, no Trash on its volume).
pub fn trash(path: &Path) -> Result<(), String> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    unsafe { NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None) }
        .map_err(|error| error.localizedDescription().to_string())
}
