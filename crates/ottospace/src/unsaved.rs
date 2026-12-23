//! Unsaved text of the files in viewers, kept in `<home>/unsaved` in case this run ends without a
//! quit: written a moment after a change, gone once saved, closed or quit over by the user's
//! answer. The next read of the file has it back (`Action::ViewerRecovered`). Only in the instance
//! that holds `routines.lock`: another on the same home would take this one's.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ottospace_core::caret::Stamp;
use ottospace_core::viewer::MAX_BYTES;
use serde::{Deserialize, Serialize};

use crate::{Workspace, config};

/// How long after a change it is written: a run of typing makes a few writes, not one a key.
const SETTLE: Duration = Duration::from_secs(2);
/// A file never opened again: its text is let go after this long.
const OLD: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// A file's unsaved text, as it is on disk.
#[derive(Serialize, Deserialize)]
struct Text {
    file: String,
    text: String,
    stamp: Stamp,
}

enum Job {
    Write(Text),
    Remove(String),
}

/// What of each file is kept, and the thread that writes it.
#[derive(Default)]
pub struct Unsaved {
    /// None: nothing is kept.
    dir: Option<PathBuf>,
    /// The files a run that ended without a quit left, by their names there.
    left: HashSet<String>,
    /// Each file kept, and what it was then (`Model::unsaved_texts`); none: only that it is there.
    kept: BTreeMap<String, Option<(Stamp, u64)>>,
    pub(crate) due: Option<Instant>,
    /// The user quits, and said what is unsaved may go.
    pub(crate) dropped: bool,
    writer: Option<(Sender<Job>, Receiver<io::Error>, JoinHandle<()>)>,
}

fn name(file: &str) -> String {
    format!("{}.json", crate::workers::hosts::sha256(file.as_bytes()))
}

impl Unsaved {
    pub fn new() -> Self {
        Self::in_dir(config::unsaved_dir())
    }

    fn in_dir(dir: Option<PathBuf>) -> Self {
        let mut left = HashSet::new();
        for entry in dir.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            let old = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
            let name = entry.file_name().to_string_lossy().into_owned();
            // A draft (`.<name>.<pid>.tmp`) is of a write cut short: this instance alone writes here.
            if name.ends_with(".tmp") || old.is_some_and(|age| age > OLD) {
                let _ = std::fs::remove_file(entry.path());
            } else {
                left.insert(name);
            }
        }
        Unsaved { dir, left, ..Unsaved::default() }
    }

    /// File `file`'s text a run before left, once.
    pub fn take(&mut self, file: &str) -> Option<(String, Stamp)> {
        let name = name(file);
        if !self.left.remove(&name) {
            return None;
        }
        // Kept until the text it is in now is written, saved or closed.
        self.kept.insert(file.to_string(), None);
        // JSON may write a byte as six.
        let bytes = crate::collect::read_plain(&self.dir.as_ref()?.join(name), 6 * MAX_BYTES + 65536)?;
        let read: Text = serde_json::from_slice(&bytes).ok()?;
        (read.file == file).then_some((read.text, read.stamp))
    }

    fn send(&mut self, job: Job) {
        let Some(dir) = self.dir.clone() else { return };
        let (send, ..) = self.writer.get_or_insert_with(|| {
            let (send, jobs) = channel();
            let (fail, failed) = channel();
            let thread = std::thread::spawn(move || {
                for job in jobs {
                    if let Err(err) = carry_out(&dir, job) {
                        let _ = fail.send(err);
                        ottospace_mac::wake::nudge();
                    }
                }
            });
            (send, failed, thread)
        });
        let _ = send.send(job);
    }

    /// `now`: each file with unsaved text. Written once due, or at once with `quitting`.
    fn keep<'a>(&mut self, now: impl Iterator<Item = (&'a str, &'a str, Stamp, u64)>, quitting: bool) {
        if self.dir.is_none() {
            return;
        }
        let now: Vec<_> = now.filter(|_| !self.dropped).collect();
        let gone = |file: &String| !now.iter().any(|(on, ..)| on == file);
        for file in self.kept.keys().filter(|file| gone(file)).cloned().collect::<Vec<_>>() {
            self.kept.remove(&file);
            self.send(Job::Remove(file));
        }
        let moved =
            |(file, _, stamp, at): &&(&str, &str, Stamp, u64)| self.kept.get(*file) != Some(&Some((*stamp, *at)));
        let moved: Vec<_> = now.iter().filter(moved).collect();
        if moved.is_empty() {
            self.due = None;
        } else if quitting || *self.due.get_or_insert_with(|| Instant::now() + SETTLE) <= Instant::now() {
            self.due = None;
            for (file, text, stamp, at) in moved {
                self.kept.insert(file.to_string(), Some((*stamp, *at)));
                self.send(Job::Write(Text { file: file.to_string(), text: text.to_string(), stamp: *stamp }));
            }
        }
    }

    /// Waits for what is being written.
    fn finish(&mut self) {
        if let Some((send, _, thread)) = self.writer.take() {
            drop(send);
            let _ = thread.join();
        }
    }
}

fn carry_out(dir: &Path, job: Job) -> io::Result<()> {
    match job {
        Job::Write(text) => config::write_private(dir, &name(&text.file), &serde_json::to_vec(&text)?),
        Job::Remove(file) => config::removed(std::fs::remove_file(dir.join(name(&file)))),
    }
}

impl Workspace {
    /// Each tick, and at the end of the run (`quitting`): what is unsaved now is kept.
    pub(crate) fn keep_unsaved(&mut self, quitting: bool) {
        self.unsaved_texts.keep(self.model.unsaved_texts(), quitting);
        if let Some(err) = self.unsaved_texts.writer.as_ref().and_then(|(_, failed, _)| failed.try_recv().ok()) {
            self.error = Some(format!("Unsaved changes are not kept if ottospace crashes: {err}"));
        }
        if quitting {
            self.unsaved_texts.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_kept_until_saved_and_the_next_run_has_it_once() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-unsaved-{}", std::process::id()));
        let dir = scratch.join("unsaved");
        let on = || Unsaved::in_dir(Some(dir.clone()));
        let count = || std::fs::read_dir(&dir).map_or(0, |all| all.count());
        let (a, b) = (("/w/a.rs", "one", Some([1, 2, 3]), 4), ("/w/b.rs", "two", None, 1));
        let mut run = on();
        // Not at once; at the run's end at once.
        run.keep([a].into_iter(), false);
        assert!(run.due.is_some() && run.writer.is_none());
        run.keep([a, b].into_iter(), true);
        run.finish();
        assert_eq!(count(), 2);
        // `b` saved: gone.
        run.keep([a].into_iter(), false);
        run.finish();
        assert_eq!((count(), run.due), (1, None));
        // A draft of a write cut short goes.
        std::fs::write(dir.join(".x.json.1.tmp"), "half").unwrap();
        let mut next = on();
        assert_eq!((count(), next.take("/w/b.rs")), (1, None));
        assert_eq!(next.take("/w/a.rs"), Some(("one".into(), Some([1, 2, 3]))));
        assert_eq!(next.take("/w/a.rs"), None);
        // There until it is saved, closed, or the user quits over it.
        next.keep([a].into_iter(), true);
        next.finish();
        assert_eq!(count(), 1);
        next.dropped = true;
        next.keep([a].into_iter(), true);
        next.finish();
        assert_eq!(count(), 0);
        // Not one it can read: nothing.
        std::fs::write(dir.join(name("/w/a.rs")), "{").unwrap();
        assert_eq!(on().take("/w/a.rs"), None);
        // With no folder nothing is kept.
        let mut none = Unsaved::in_dir(None);
        none.keep([a].into_iter(), true);
        assert!(none.writer.is_none());
    }
}
