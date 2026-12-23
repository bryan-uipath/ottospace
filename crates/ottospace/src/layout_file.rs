//! `layout.json` in the shell: read and restored at start, written a second after a change and
//! at quit. What it holds and how it is restored are the core's (`ottospace_core::layout_file`).

use std::io;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::layout_file::{self, Unread};
use ottospace_core::{Action, Origin};

use crate::{Workspace, config};

/// How long after a change the file is written: a burst of changes makes one write.
const SETTLE: Duration = Duration::from_secs(1);

/// What `layout.json` and this run last said, kept between frames.
#[derive(Default)]
pub struct Kept {
    /// False: the file is not written this run (nothing is kept, a newer build's file, Start Fresh).
    pub(crate) writing: bool,
    /// When the next write is due.
    pub(crate) due: Option<Instant>,
    /// The text last read or written: the same text is not written again.
    stored: String,
    pending: Option<Receiver<io::Result<String>>>,
    /// The last write failed. Not `unsaved`, which its card's × clears.
    failed: bool,
    /// What the core was last told (`Action::LayoutSaved`).
    said: Option<bool>,
    /// What was wrong with the file at start.
    pub notice: Option<String>,
    /// Why it could not be written, until a write succeeds.
    pub unsaved: Option<String>,
}

impl Kept {
    pub(crate) fn next_write(&self) -> Option<Instant> {
        self.due.filter(|_| self.writing && self.pending.is_none())
    }

    fn saved(&mut self, result: io::Result<String>) {
        self.failed = result.is_err();
        match result {
            Ok(text) => (self.stored, self.unsaved) = (text, None),
            Err(err) => self.unsaved = Some(format!("layout.json: could not save: {err}")),
        }
    }

    // Only quit and Start Fresh must wait: an older rename must never follow either.
    fn finish(&mut self, wait: bool) {
        let Some(rx) = &self.pending else { return };
        let result = if wait {
            rx.recv().ok()
        } else {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                result => result.ok(),
            }
        };
        self.pending = None;
        self.saved(result.unwrap_or_else(|| Err(io::Error::other("layout writer stopped"))));
    }
}

impl Workspace {
    /// Reads `layout.json` at start and builds what it holds. A file that does not read is set
    /// aside as `layout.json.bad` and the start is empty; a newer build's is left as it is and
    /// not written this run. True if a tab was restored.
    pub(crate) fn restore_layout(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        self.kept_layout.writing = config::keeps_layout();
        let text = match config::read_layout() {
            Ok(Some(text)) => text,
            Ok(None) => return false,
            Err(why) => return self.layout_unread(why),
        };
        let layout = match layout_file::parse(&text) {
            Ok(layout) => layout,
            Err(Unread::Newer(version)) => {
                self.kept_layout.writing = false;
                let why = format!("layout.json is a newer build's (version {version}): left as it is, not written");
                self.kept_layout.notice = Some(why);
                return false;
            }
            Err(Unread::Bad(why)) => return self.layout_unread(why),
        };
        let home = Some(config::user_home()).filter(|home| home.starts_with('/'));
        // Checked by the core to be absolute and one line; looked for once, here.
        let gone: Vec<String> = layout.dirs().into_iter().filter(|dir| !Path::new(dir).is_dir()).collect();
        // A file of one empty tab restores nothing: the welcome still shows.
        let restored = layout.tabs.iter().any(|saved| !saved.tab.shown().is_empty());
        let launch = config::restores_apps();
        let action = Action::RestoreLayout { layout: Box::new(layout), gone: gone.clone(), home, launch };
        self.dispatch(action, Origin::System, window, cx);
        if !gone.is_empty() {
            let gone = format!("layout: {} is gone; its terminal starts in your home folder", gone.join(", "));
            self.kept_layout.notice = Some(gone);
        }
        self.kept_layout.stored = text;
        restored
    }

    /// The core is told whether the file is written: what it keeps is not asked about at a quit.
    fn say_layout_saved(&mut self) {
        let on = self.kept_layout.writing && !self.kept_layout.failed;
        if self.kept_layout.said != Some(on) {
            self.kept_layout.said = Some(on);
            self.model.update(Action::LayoutSaved { on }.sent_by(Origin::System));
        }
    }

    /// The file does not read: it goes aside, and this run starts empty.
    fn layout_unread(&mut self, why: String) -> bool {
        self.kept_layout.notice = Some(match config::layout_aside(Some("bad")) {
            Ok(()) => format!("layout.json: {why}; set aside as layout.json.bad"),
            Err(err) => {
                self.kept_layout.writing = false;
                format!("layout.json: {why}; it could not be set aside ({err}) and is not written")
            }
        });
        false
    }

    /// After an action: a change to what the file holds is written a moment later.
    pub(crate) fn layout_changed(&mut self) {
        if self.kept_layout.writing && self.model.layout_moved() {
            self.kept_layout.due.get_or_insert_with(|| Instant::now() + SETTLE);
        }
    }

    /// Writes the file when a write is due, or with `quitting` at once: each terminal's directory
    /// and text change with no action, so the quit reads them again.
    pub(crate) fn store_layout(&mut self, quitting: bool) {
        self.kept_layout.finish(quitting);
        self.say_layout_saved();
        let due = self.kept_layout.next_write().is_some_and(|at| at <= Instant::now());
        if !self.kept_layout.writing || !(due || quitting) {
            return;
        }
        self.kept_layout.due = None;
        let layout = self.model.layout_file(&self.cwds(), &self.histories(), config::workbook_lines());
        let text = layout_file::write(&layout);
        if text == self.kept_layout.stored {
            return;
        }
        let write = move || config::save_layout(&text).map(|_| text);
        if quitting {
            self.kept_layout.saved(write());
            self.say_layout_saved();
            return;
        }
        // sync_all can take seconds. Keep one writer and leave later changes due until it finishes.
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new().name("layout-save".into()).spawn(move || {
            let _ = tx.send(write());
            ottospace_mac::wake::nudge();
        }) {
            Ok(_) => self.kept_layout.pending = Some(rx),
            Err(err) => self.kept_layout.saved(Err(err)),
        }
    }

    /// Start Fresh: the file goes, and none is written for the rest of the run.
    pub(crate) fn forget_layout(&mut self) {
        self.kept_layout.finish(true);
        (self.kept_layout.writing, self.kept_layout.due) = (false, None);
        self.error = Some(match config::layout_aside(None) {
            Ok(()) => "Start Fresh: the next start is empty; the layout is not kept this run".into(),
            Err(err) => format!("layout.json: could not remove it: {err}"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_save_leaves_the_next_layout_due_without_blocking_the_tick() {
        let (tx, rx) = mpsc::channel();
        let due = Instant::now();
        let mut kept = Kept { writing: true, pending: Some(rx), due: Some(due), ..Kept::default() };
        kept.finish(false);
        assert_eq!(kept.next_write(), None);
        assert_eq!(kept.stored, "");

        tx.send(Ok("first".into())).unwrap();
        kept.finish(false);
        assert_eq!(kept.stored, "first");
        assert_eq!(kept.next_write(), Some(due));
    }

    #[test]
    fn a_failed_save_does_not_replace_the_last_successful_layout() {
        let (tx, rx) = mpsc::channel();
        let mut kept = Kept { pending: Some(rx), stored: "first".into(), ..Kept::default() };
        tx.send(Err(io::Error::other("disk full"))).unwrap();
        kept.finish(true);
        assert!(kept.pending.is_none());
        assert_eq!(kept.stored, "first");
        assert!(kept.unsaved.unwrap().contains("disk full"));
    }
}
