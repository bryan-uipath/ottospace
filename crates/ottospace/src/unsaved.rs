//! Unsaved text of the files in viewers, kept in `<home>/unsaved` in case this run ends without a
//! quit: written a moment after a change, gone once saved, closed, or let go by the user's yes to a
//! quit that named it. Its file open again has it back (`Action::ViewerRecovered`); until its text
//! is in the editor, what is on disk stays. Only in the instance that holds `routines.lock`:
//! another on the same home would take this one's.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ottospace_core::caret::Stamp;
use ottospace_core::{Action, Origin};
use serde::{Deserialize, Serialize};

use gpui::{Context, Window};

use crate::{Workspace, config};

/// How long after a change it is written: a run of typing makes a few writes, not one a key.
const SETTLE: Duration = Duration::from_secs(2);
/// How long after a write failed it is tried again.
const AGAIN: Duration = Duration::from_secs(30);
/// The largest read: a text of the viewer's most, each byte written as six, and room for a paste.
const MOST: u64 = 64 << 20;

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

/// What the writer did with a file's text: why not, if it did not.
type Wrote = (String, io::Result<()>);

/// What of each file is kept, and the thread that writes it.
#[derive(Default)]
pub struct Unsaved {
    /// None: nothing is kept.
    dir: Option<PathBuf>,
    /// What a run that ended without a quit left, by name there: not written over until it is back.
    left: HashSet<String>,
    /// Those whose file is open, read on a thread; none: read, and not yet in the editor.
    reading: HashMap<String, Receiver<Result<Text, String>>>,
    read: HashMap<String, Text>,
    /// Each file kept, and what it was then (`Model::unsaved_texts`); none: to write again.
    kept: BTreeMap<String, Option<(Stamp, u64)>>,
    pub(crate) due: Option<Instant>,
    /// The files the user's yes to the quit question lets go (`Model::quit_loses`).
    pub(crate) agreed: Vec<String>,
    /// What was left and not read, to say.
    unread: Option<String>,
    /// A write failed, and it was said.
    failing: bool,
    writer: Option<(Sender<Job>, Receiver<Wrote>, JoinHandle<()>)>,
}

fn name(file: &str) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(file.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.json")
}

impl Unsaved {
    pub fn new() -> Self {
        Self::in_dir(config::unsaved_dir())
    }

    fn in_dir(dir: Option<PathBuf>) -> Self {
        let mut left = HashSet::new();
        for entry in dir.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ours(&name) {
                left.insert(name);
            } else if name.strip_prefix('.').and_then(|name| name.get(..NAME)).is_some_and(ours)
                && name.ends_with(".tmp")
            {
                // A write cut short: this instance alone writes here.
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Unsaved { dir, left, ..Unsaved::default() }
    }

    /// `open`: each file open with its text as on disk. What was left of one of them, once read:
    /// its text to put back. The same as the file's: nothing to put back.
    fn back<'a>(&mut self, open: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<Text> {
        let mut back = Vec::new();
        let Some(dir) = self.dir.clone().filter(|_| !self.left.is_empty()) else { return back };
        for (file, text) in open {
            let name = name(file);
            if !self.left.contains(&name) {
                continue;
            }
            if let Some(read) = self.read.remove(&name) {
                match read.text == text {
                    true => self.taken(file),
                    false => back.push(read),
                }
                continue;
            }
            let reading = self.reading.entry(name.clone()).or_insert_with(|| {
                let (send, read) = channel();
                let (at, file) = (dir.join(&name), file.to_string());
                std::thread::spawn(move || {
                    let _ = send.send(read_text(&at, &file));
                    ottospace_mac::wake::nudge();
                });
                read
            });
            match reading.try_recv() {
                Ok(Ok(read)) => {
                    self.reading.remove(&name);
                    self.read.insert(name, read);
                    ottospace_mac::wake::nudge();
                }
                // Set aside, so what is typed now is kept.
                Ok(Err(why)) => {
                    let aside = dir.join(format!("{name}.bad"));
                    self.unread = Some(match std::fs::rename(dir.join(&name), &aside) {
                        Ok(()) => format!("Unsaved changes to {file} not read ({why}): in {}", aside.display()),
                        Err(err) => format!("Unsaved changes to {file} not read ({why}), nor set aside: {err}"),
                    });
                    self.taken(file);
                }
                Err(_) => {}
            }
        }
        back
    }

    /// What was left of `file` is in the editor, or no different: kept from now on as any text.
    fn taken(&mut self, file: &str) {
        let name = name(file);
        self.left.remove(&name);
        self.reading.remove(&name);
        self.kept.insert(file.to_string(), None);
    }

    fn send(&mut self, job: Job) {
        let Some(dir) = self.dir.clone() else { return };
        let (send, ..) = self.writer.get_or_insert_with(|| {
            let (send, jobs) = channel();
            let (say, wrote) = channel();
            let thread = std::thread::spawn(move || {
                for job in jobs {
                    let _ = say.send(carry_out(&dir, job));
                    ottospace_mac::wake::nudge();
                }
            });
            (send, wrote, thread)
        });
        let _ = send.send(job);
    }

    /// `now`: each file with unsaved text. Written once due, or at once with `quitting`.
    fn keep<'a>(&mut self, now: impl Iterator<Item = (&'a str, &'a str, Stamp, u64)>, quitting: bool) {
        if self.dir.is_none() {
            return;
        }
        let stays = |file: &str| self.agreed.iter().all(|gone| gone != file);
        let waits = |file: &str| !self.left.is_empty() && self.left.contains(&name(file));
        let now: Vec<_> = now.filter(|(file, ..)| stays(file) && !waits(file)).collect();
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

    /// What the writer says it did: a text not written is, later. The first why not of a run.
    fn wrote(&mut self, wrote: Vec<Wrote>) -> Option<io::Error> {
        let mut why = None;
        for (file, wrote) in wrote {
            match wrote {
                Ok(()) => self.failing = false,
                Err(err) => {
                    if let Some(kept) = self.kept.get_mut(&file) {
                        *kept = None;
                    }
                    self.due = Some(Instant::now() + AGAIN);
                    if !std::mem::replace(&mut self.failing, true) {
                        why = Some(err);
                    }
                }
            }
        }
        why
    }

    fn said(&mut self) -> Option<io::Error> {
        let wrote = self.writer.as_ref().map(|(_, wrote, _)| wrote.try_iter().collect()).unwrap_or_default();
        self.wrote(wrote)
    }

    /// Waits for what is being written.
    fn finish(&mut self) {
        if let Some((send, wrote, thread)) = self.writer.take() {
            drop(send);
            let _ = thread.join();
            self.wrote(wrote.try_iter().collect());
        }
    }
}

/// The length of a kept text's name: a SHA-256 and `.json`.
const NAME: usize = 64 + 5;

fn ours(name: &str) -> bool {
    name.len() == NAME && name.strip_suffix(".json").is_some_and(|sum| sum.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn read_text(at: &Path, file: &str) -> Result<Text, String> {
    let bytes = crate::collect::read_plain(at, MOST).ok_or("not a plain file it can read")?;
    let text: Text = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    if text.file == file { Ok(text) } else { Err("another file's".into()) }
}

fn carry_out(dir: &Path, job: Job) -> Wrote {
    match job {
        Job::Write(text) => {
            let wrote = serde_json::to_vec(&text).map_err(io::Error::other);
            let wrote = wrote.and_then(|bytes| config::write_mode(dir, &name(&text.file), &bytes, Some(0o600)));
            (text.file, wrote)
        }
        Job::Remove(file) => {
            let gone = config::removed(std::fs::remove_file(dir.join(name(&file))));
            (file, gone)
        }
    }
}

impl Workspace {
    /// Each tick: what a run before left of a file now open is put back, then what is unsaved kept.
    pub(crate) fn sync_unsaved(&mut self, window: &Window, cx: &mut Context<Self>) {
        for Text { file, text, stamp } in self.unsaved_texts.back(self.model.settled_texts()) {
            let recovered = Action::ViewerRecovered { file: file.clone(), text: text.into(), stamp };
            self.dispatch(recovered, Origin::System, window, cx);
            // Not taken, it is read again when the file can take it.
            if self.model.unsaved_texts().any(|(on, ..)| on == file) {
                self.unsaved_texts.taken(&file);
            }
            cx.notify();
        }
        self.unsaved_texts.keep(self.model.unsaved_texts(), false);
        if let Some(unread) = self.unsaved_texts.unread.take() {
            self.error = Some(unread);
            cx.notify();
        }
        if let Some(err) = self.unsaved_texts.said() {
            self.error = Some(format!("Unsaved changes are not kept if ottospace crashes: {err}"));
            cx.notify();
        }
    }

    /// The run ends: what is unsaved is kept, but for what the user agreed to lose.
    pub(crate) fn unsaved_quit(&mut self) {
        // What failed before is known first: written again now.
        self.unsaved_texts.finish();
        self.unsaved_texts.keep(self.model.unsaved_texts(), true);
        self.unsaved_texts.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is put back, once read.
    fn back(run: &mut Unsaved, open: (&str, &str)) -> Vec<(String, Stamp)> {
        for _ in 0..200 {
            let back = run.back([open].into_iter());
            if !back.is_empty() {
                return back.into_iter().map(|text| (text.text, text.stamp)).collect();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Vec::new()
    }

    /// `printf /w/a.rs | shasum -a 256`: another name, and text already on disk is not found.
    #[test]
    fn a_files_name_there_never_changes() {
        assert_eq!(name("/w/a.rs"), "776b148d54585b33043d162ee501dacc23df904f6d083ce696bde95d61a4acbf.json");
    }

    #[test]
    fn text_is_kept_until_saved_and_what_was_left_until_it_is_back() {
        use std::os::unix::fs::PermissionsExt;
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
        // A write cut short goes; what is not this one's stays.
        let left = dir.join(name("/w/a.rs"));
        std::fs::write(dir.join(format!(".{}.1.tmp", name("/w/b.rs"))), "half").unwrap();
        std::fs::write(dir.join("notes.tmp"), "mine").unwrap();
        std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut next = on();
        assert_eq!(count(), 2);
        // There until the editor has it: not written over, not gone, given again.
        assert_eq!(back(&mut next, ("/w/a.rs", "disk")), [("one".into(), Some([1, 2, 3]))]);
        next.keep([("/w/a.rs", "typed", None, 9)].into_iter(), true);
        next.keep([].into_iter(), true);
        next.finish();
        assert_eq!(read_text(&left, "/w/a.rs").unwrap().text, "one");
        let again = std::iter::repeat_with(|| back(&mut next, ("/w/a.rs", "disk"))).find(|back| !back.is_empty());
        assert_eq!(again, Some(vec![("one".into(), Some([1, 2, 3]))]));
        next.taken("/w/a.rs");
        next.keep([a].into_iter(), true);
        next.finish();
        assert_eq!(std::fs::metadata(&left).unwrap().permissions().mode() & 0o777, 0o600);
        // Quit over by a yes that named it: gone; by one that did not: there.
        next.keep([a, b].into_iter(), true);
        next.agreed = vec!["/w/a.rs".into()];
        next.keep([a, b].into_iter(), true);
        next.finish();
        assert!(!left.exists() && dir.join(name("/w/b.rs")).exists());
        // Not one it can read: set aside and said, nothing put back, and new text kept.
        std::fs::write(&left, "{").unwrap();
        let mut bad = on();
        assert_eq!(back(&mut bad, ("/w/a.rs", "disk")), []);
        assert!(!left.exists() && dir.join(format!("{}.bad", name("/w/a.rs"))).exists() && bad.unread.is_some());
        bad.keep([a].into_iter(), true);
        bad.finish();
        assert!(left.exists());
        // With no folder nothing is kept.
        let mut none = Unsaved::in_dir(None);
        none.keep([a].into_iter(), true);
        assert!(none.writer.is_none());
    }

    #[test]
    fn a_text_not_written_is_written_again_and_said_once() {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-unsaved-again-{}", std::process::id()));
        let dir = scratch.join("unsaved");
        std::fs::create_dir_all(&*scratch).unwrap();
        // A file where the folder goes: every write fails.
        std::fs::write(&dir, "").unwrap();
        let mut run = Unsaved::in_dir(Some(dir.clone()));
        let a = ("/w/a.rs", "one", None, 1);
        run.keep([a].into_iter(), true);
        run.finish();
        assert!(run.failing && run.due.is_some() && run.kept["/w/a.rs"].is_none());
        assert!(run.wrote(vec![("/w/a.rs".into(), Err(io::Error::other("full")))]).is_none());
        std::fs::remove_file(&dir).unwrap();
        run.keep([a].into_iter(), true);
        run.finish();
        assert!(!run.failing && dir.join(name("/w/a.rs")).exists());
    }
}
