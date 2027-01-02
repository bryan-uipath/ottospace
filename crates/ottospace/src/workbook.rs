//! Workbooks in the shell (the user reads "workspace"). What one holds is the core's
//! (`ottospace_core::workbook`); the layout file keeps the open ones.

use gpui::{Context, Window};
use ottospace_core::workbook::History;
use ottospace_core::{Action, PaneId};

use crate::{Workspace, config, host_window, now_ms};

impl Workspace {
    /// Each terminal's last lines (`workbook_scrollback_lines`) and the command in front, for the
    /// layout file. Read only then: the text goes into the file, never the state.
    pub(crate) fn histories(&self) -> Vec<(PaneId, History)> {
        let (most, saved) = (config::workbook_lines(), now_ms());
        let history = |(id, terminal): (&PaneId, &crate::terminal::Terminal)| {
            // 0: no terminal text at all, the command line included.
            let command = (most > 0).then(|| terminal.foreground_command().or_else(|| terminal.offered())).flatten();
            (*id, History { command, ..terminal.history(saved, most) }.kept(most))
        };
        self.terminals.iter().map(history).collect()
    }

    /// + on the top row: a new workbook of no tab, its space open with one empty tab. Never the
    /// tab on show. Refused (for who sent it, or behind what has the keyboard), the status bar says why.
    pub(crate) fn new_workspace(&mut self, window: &Window, cx: &mut Context<Self>) {
        let action = Action::WorkbookNew { uid: host_window::new_uid() };
        if let Some(why) = self.model.refusal(&action, self.input).or(self.model.waits_for(&action, self.input)) {
            self.error = Some(why.into());
            cx.notify();
            return;
        }
        self.tick_now();
        self.dispatch(action, self.input, window, cx);
    }

    /// The workbooks as the state lists them.
    pub(crate) fn workbooks_json(&self) -> Vec<serde_json::Value> {
        self.model.workbook_rows().into_iter().map(|row| serde_json::json!(row)).collect()
    }

    /// The closing workspaces as the state lists them: each one's id and name.
    pub(crate) fn closing_json(&self) -> Vec<serde_json::Value> {
        self.model.workbooks.closing_rows().into_iter().map(|row| serde_json::json!(row)).collect()
    }
}
