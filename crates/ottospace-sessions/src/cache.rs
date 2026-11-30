//! What listing learned from each session file, kept until the file changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// Per file: (modification time, length, when its length last changed, what was read from it).
type Entries<T> = HashMap<PathBuf, (u64, u64, u64, Option<T>)>;

pub(crate) struct Cache<T>(Mutex<Entries<T>>);

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
}

impl<T: Clone> Cache<T> {
    /// What `load` read from `path`, with when the file last grew in Unix milliseconds: its
    /// modification time when first seen or its length changed. A touch that writes nothing (Claude
    /// Code bumps an idle session's file hours later) is not activity. `load` runs only when the
    /// file's time or length changed since the last call, and never with the lock held. `None` for
    /// anything but a regular file (a FIFO would block a reader).
    pub(crate) fn get(&self, path: &Path, load: impl FnOnce() -> Option<T>) -> Option<(T, u64)> {
        let meta = path.metadata().ok().filter(|m| m.is_file())?;
        let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
        let stamp = (modified, meta.len());
        let before = self.entries(|entries| entries.get(path).map(|e| (e.0, e.1, e.2, e.3.clone())));
        let grew = before.as_ref().filter(|e| e.1 == stamp.1).map_or(modified, |e| e.2);
        let value = match before {
            Some((at, len, _, value)) if (at, len) == stamp => value,
            _ => {
                let value = load();
                self.entries(|entries| entries.insert(path.to_path_buf(), (stamp.0, stamp.1, grew, value.clone())));
                value
            }
        };
        value.map(|v| (v, grew))
    }

    /// Forgets every file not in `seen`, e.g. deleted sessions.
    pub(crate) fn keep(&self, seen: &HashSet<PathBuf>) {
        self.entries(|entries| entries.retain(|path, _| seen.contains(path)));
    }

    fn entries<R>(&self, with: impl FnOnce(&mut Entries<T>) -> R) -> R {
        with(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    // A touch keeps the time the file last grew; an append moves it (an idle session hidden stays so).
    #[test]
    fn a_touch_is_no_activity_and_a_write_is() {
        let file = Scratch(std::env::temp_dir().join(format!("ottospace-cache-{}-touch", std::process::id())));
        std::fs::write(&file.0, "{}\n").unwrap();
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        File::options().write(true).open(&file.0).unwrap().set_modified(at(1_000)).unwrap();
        let cache: Cache<()> = Cache::default();
        let read = || cache.get(&file.0, || Some(())).map(|(_, grew)| grew);
        assert_eq!(read(), Some(1_000_000));
        File::options().write(true).open(&file.0).unwrap().set_modified(at(2_000)).unwrap();
        assert_eq!(read(), Some(1_000_000), "touched, not written");
        let mut appended = OpenOptions::new().append(true).open(&file.0).unwrap();
        appended.write_all(b"{}\n").unwrap();
        appended.set_modified(at(3_000)).unwrap();
        assert_eq!(read(), Some(3_000_000), "written");
    }
}
