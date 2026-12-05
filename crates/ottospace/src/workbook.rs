//! Workbooks in the shell (the user reads "workspace"): the files in `~/.ottospace/workbooks`.
//! What one holds and what opening it does are the core's (`ottospace_core::workbook`).

use gpui::{Context, Window};
use ottospace_core::model::Owner;
use ottospace_core::workbook::{self, History};
use ottospace_core::{Action, Origin, PaneId};

use crate::{Workspace, config, marks, now_ms};

/// What the workbooks folder and this run last said, kept between frames.
#[derive(Default)]
pub struct Kept {
    /// Each file as last read or written: id and text. Only these are ever written or removed.
    stored: Vec<(String, String)>,
    /// Why a workbook could not be written or removed, until that succeeds.
    pub unsaved: Option<String>,
    /// What was wrong with the folder at start.
    pub notice: Option<String>,
}

/// What a temporary workspace's name says on hover on the top row.
pub(crate) const TEMPORARY_TIP: &str = "Temporary: closes without saving · ⋯ Keep";

impl Workspace {
    /// Reads the workbooks folder at start. A file that does not read is left as it is, and
    /// counted in the status bar: no other workbook's write touches it.
    pub(crate) fn restore_workbooks(&mut self) {
        let kept = config::load_workbooks();
        let read = |(uid, text): &(String, String)| workbook::parse(text, uid).ok();
        let workbooks: Vec<workbook::Workbook> = kept.files.iter().filter_map(read).collect();
        let unread = kept.unread + kept.files.len() - workbooks.len();
        let unread = (unread > 0).then(|| format!("workspaces: {unread} file(s) could not be read; left as they are"));
        self.kept_workbooks.notice = kept.error.or(unread);
        self.model.update(Action::RestoreWorkbooks { workbooks }.sent_by(Origin::System));
        // What was read needs no writing back: a stage 1 file is written as version 2 at its next change.
        self.kept_workbooks.stored = self.workbook_files();
    }

    /// Each terminal's last lines (`workbook_scrollback_lines`) and the command in front, for a
    /// workbook the user saves. Read only then: the text goes into the action, never the state.
    pub(crate) fn histories(&self) -> Vec<(PaneId, History)> {
        let (most, saved) = (config::workbook_lines(), now_ms());
        let history = |(id, terminal): (&PaneId, &crate::terminal::Terminal)| {
            // 0: no terminal text at all, the command line included.
            let command = (most > 0).then(|| terminal.foreground_command().or_else(|| terminal.offered())).flatten();
            (*id, History { command, ..terminal.history(saved, most) }.kept(most))
        };
        self.terminals.iter().map(history).collect()
    }

    /// Each kept workbook as its file would hold it now. A temporary one has no file.
    fn workbook_files(&self) -> Vec<(String, String)> {
        self.model.workbooks.stored().map(|book| (book.uid.clone(), workbook::write(book))).collect()
    }

    /// Writes the files of the workbooks that changed, and removes those of the ones deleted.
    /// One that failed counts as changed still: the next change to anything tries it again.
    pub(crate) fn store_workbooks(&mut self) {
        let now = self.workbook_files();
        if now == self.kept_workbooks.stored {
            return;
        }
        let before = std::mem::take(&mut self.kept_workbooks.stored);
        let was = |uid: &str| before.iter().find(|(known, _)| known == uid);
        let (mut stored, mut failed) = (Vec::with_capacity(now.len()), None);
        for (uid, text) in &now {
            if was(uid).is_some_and(|(_, kept)| kept == text) {
                stored.push((uid.clone(), text.clone()));
                continue;
            }
            match config::save_workbook(uid, text) {
                Ok(()) => stored.push((uid.clone(), text.clone())),
                Err(err) => {
                    failed = Some(format!("workspaces: could not save one: {err}"));
                    stored.extend(was(uid).cloned()); // what the file still holds, if there is one
                }
            }
        }
        for (uid, text) in before.iter().filter(|(uid, _)| !now.iter().any(|(kept, _)| kept == uid)) {
            if let Err(err) = config::remove_workbook(uid) {
                failed = Some(format!("workspaces: could not delete one: {err}"));
                stored.push((uid.clone(), text.clone()));
            }
        }
        (self.kept_workbooks.stored, self.kept_workbooks.unsaved) = (stored, failed);
    }

    /// Sends a workbook action as whoever is acting. `false`: the core would drop it, for who
    /// sent it or behind what has the keyboard, and the status bar says which.
    fn workbook_act(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) -> bool {
        if let Some(why) = self.model.refusal(&action, self.input).or(self.model.waits_for(&action, self.input)) {
            self.error = Some(why.into());
            cx.notify();
            return false;
        }
        // The offer to take a delete or an update back counts its seconds from now.
        self.tick_now();
        self.dispatch(action, self.input, window, cx);
        true
    }

    /// + on the top row: a new workbook of no tab, its space open with one empty tab. Never the
    /// tab on show.
    pub(crate) fn new_workspace(&mut self, window: &Window, cx: &mut Context<Self>) {
        let _ = self.workbook_act(Action::WorkbookNew { uid: marks::new_uid() }, window, cx);
    }

    /// File ▸ Keep Workspace and the palette: the selected space's workspace, if temporary, is kept.
    pub(crate) fn keep_workspace(&mut self, window: &Window, cx: &mut Context<Self>) {
        match self.model.shown_space().clone() {
            Owner::Workbook { id } if !self.model.workbooks.is_kept(id) => {
                let _ = self.workbook_act(Action::WorkbookKeep { workbook: id }, window, cx);
            }
            _ => {
                self.error = Some("no temporary workspace is selected".into());
                cx.notify();
            }
        }
    }

    /// After a save: why it did nothing, or what it kept (information, under an Undo it offers).
    fn say_saved(&mut self, refused: Option<String>) {
        match refused {
            Some(why) => self.error = Some(why),
            None => {
                self.error = None;
                // An update's offer says the note already: a second copy would stay after × or Undo.
                let note = self.model.workbook_saved_note();
                if let Some(note) = note.filter(|note| self.model.workbooks.notice().is_none_or(|n| n.text != *note)) {
                    self.told = Some((note, std::time::Instant::now()));
                }
            }
        }
    }

    /// ⌘⇧S and the menu: saves the tab on show, or updates the workbook it came from.
    pub(crate) fn save_workbook(&mut self, window: &Window, cx: &mut Context<Self>) {
        let refused = self.model.workbook_save_refusal();
        let action = Action::WorkbookSave { uid: marks::new_uid(), cwds: self.cwds(), histories: self.histories() };
        if self.workbook_act(action, window, cx) {
            self.say_saved(refused);
        }
    }

    /// File ▸ Save All Tabs as Workbook: the tabs on the bar, as one new workbook.
    pub(crate) fn save_all_workbook(&mut self, window: &Window, cx: &mut Context<Self>) {
        let refused = self.model.workbook_save_all_refusal();
        let (uid, cwds, histories) = (marks::new_uid(), self.cwds(), self.histories());
        let action = Action::WorkbookSaveAll { uid, cwds, histories };
        if self.workbook_act(action, window, cx) {
            self.say_saved(refused);
        }
    }

    /// The workbooks as the state lists them.
    pub(crate) fn workbooks_json(&self) -> Vec<serde_json::Value> {
        self.model.workbook_rows().into_iter().map(|row| serde_json::json!(row)).collect()
    }

    /// The closing temporary workspaces as the state lists them: each one's id and name.
    pub(crate) fn closing_json(&self) -> Vec<serde_json::Value> {
        self.model.workbooks.closing_rows().into_iter().map(|row| serde_json::json!(row)).collect()
    }

    /// The name of the workbook open tab `tab` stands for: the tab bar marks it.
    pub(crate) fn workbook_of(&self, tab: u32) -> Option<String> {
        let (id, _) = self.model.workbooks.entry_of(tab)?;
        self.model.workbooks.get(id).map(|book| book.name.clone())
    }
}
