//! A program in a terminal waits for the user to edit a file (`terminal_editor`): `git commit` or
//! ⌃G in an agent's CLI runs `ottospace edit --wait <file>`, which asks here. The file opens beside
//! that terminal, and the program goes on once the user is done: ⌘↵ or the pane closed. Cancel, or
//! closing over unsaved text, ends it with an error, so git aborts.

use serde::Serialize;

use super::{Effect, Kind, Model, PaneId};
use crate::layout::Axis;
use crate::viewer::{Read, Shows, Viewer};

/// Why a client may not finish or cancel what a program waits for.
pub(crate) const USERS_ALONE: &str = "only the user finishes or cancels what a program waits for";
/// Why a client may not say that a waiting program went away.
pub(crate) const SHELLS_ALONE: &str = "only ottospace says that a waiting program is gone";

/// What happens to a program's wait (`Action::ProgramEdit`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// `program` in terminal `terminal` asks for `path`, as wait `ticket`. `front`: it is what runs
    /// in front there, as the system says; one in the background, or an agent's child, is refused.
    Ask { ticket: u64, terminal: PaneId, path: String, program: String, front: bool },
    /// ⌘↵ or Done in viewer `pane`: saved, then the program goes on.
    Done { pane: PaneId },
    /// Cancel in viewer `pane`: the program is told so. Unsaved text asks first, as a close.
    Cancel { pane: PaneId },
    /// The program went away (⌃C): its file stays open.
    Gone { ticket: u64 },
}

/// How a wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Cancelled,
    /// The viewer cannot edit it (too large, not text): the program takes the user's own editor.
    Own,
}

/// A program waiting for the user to edit a file in viewer `pane`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProgramEdit {
    pub ticket: u64,
    pub terminal: PaneId,
    pub pane: PaneId,
    /// What runs in front of its terminal, e.g. "git".
    pub program: String,
    #[serde(skip)]
    path: String,
    /// Done was pressed: it ends once the save on its way is written.
    #[serde(skip)]
    finishing: bool,
    /// Its text was unsaved after the last step: a pane closed then dropped it.
    #[serde(skip)]
    unsaved: bool,
}

impl Model {
    /// The program that waits for viewer `pane`'s file.
    pub fn program_edit(&self, pane: PaneId) -> Option<&ProgramEdit> {
        self.program_edits.iter().find(|wait| wait.pane == pane)
    }

    /// Wait `ticket` was taken and is not over.
    pub fn program_waits(&self, ticket: u64) -> bool {
        self.program_edits.iter().any(|wait| wait.ticket == ticket)
    }

    /// The viewer with the keyboard that a program waits for: ⌘↵ is its Done.
    pub fn program_done_takes(&self) -> Option<PaneId> {
        self.keyboard_viewer().filter(|pane| self.program_edit(*pane).is_some())
    }

    /// A program waits for file `file` (a real path): saved in place, never swapped for a new one.
    /// `crontab -e` refuses a file that is not the one it made.
    pub(super) fn program_holds(&self, file: &str) -> bool {
        self.file_viewers(file).iter().any(|pane| self.program_edit(*pane).is_some())
    }

    pub(super) fn program_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            Step::Ask { ticket, terminal, path, program, front } => {
                if front && !self.program_waits(ticket) {
                    self.program_ask(ticket, terminal, path, program, effects);
                }
            }
            Step::Done { pane } => {
                let Some(wait) = self.program_edits.iter_mut().find(|wait| wait.pane == pane) else { return };
                wait.finishing = true;
                self.viewer_save(pane, effects);
                self.program_saved(effects);
            }
            Step::Cancel { pane } => {
                if self.program_edit(pane).is_none() {
                    return;
                }
                // Unsaved text: the close's question, whose yes cancels (`settle_program_edits`).
                if self.viewer_unsaved(pane) {
                    return self.act(super::Action::Close { pane: Some(pane) }, effects);
                }
                self.program_end(pane, End::Cancelled, effects);
            }
            Step::Gone { ticket } => self.program_edits.retain(|wait| wait.ticket != ticket),
        }
    }

    /// The file beside `terminal`, with the keyboard only if that terminal has it: else nothing
    /// takes the user from where they are, and a toast says it is there.
    fn program_ask(&mut self, ticket: u64, terminal: PaneId, path: String, program: String, effects: &mut Vec<Effect>) {
        let shell = self.pane(terminal).is_some_and(|pane| pane.kind == Kind::Terminal);
        let tab = self.tab_panes().iter().position(|panes| panes.contains(&terminal));
        let Some(tab) = tab.filter(|_| shell && crate::viewer::sound(&path)) else { return };
        // A workspace closing in its Undo's seconds takes no new pane.
        if self.closing(&self.tabs[tab].space) {
            return;
        }
        let keys = self.focus_terminal(true) == Some(terminal);
        let (kind, was) = (Kind::File { path: path.clone() }, self.focused);
        let pane = if keys {
            self.open(kind, Axis::Right, Some(terminal), effects)
        } else if tab == self.active {
            let pane = self.add(kind, Some(terminal), Axis::Right);
            effects.push(Effect::Opened(pane));
            self.focused = was;
            pane
        } else {
            self.open_in_background(tab, kind, Axis::Right, Some(terminal), false, effects)
        };
        // Its source, to type into: Claude Code's prompt is a `.md`.
        let mut view = Viewer::at(&path, None, None);
        if view.shows == Shows::Markdown {
            view.shows = Shows::Code;
        }
        self.viewers.insert(pane, view);
        effects.push(Effect::ViewFile { pane });
        if !keys {
            let name = path.rsplit('/').next().unwrap_or(&path);
            effects.push(Effect::Told { text: format!("{program} waits for {name}, open beside its terminal") });
        }
        let wait = ProgramEdit { ticket, terminal, pane, program, path, finishing: false, unsaved: false };
        self.program_edits.push(wait);
    }

    /// After Done, and after each save: a wait whose text is on disk ends. One whose save failed or
    /// found the file changed stays, its foot asking; so does one typed in since Done.
    pub(super) fn program_saved(&mut self, effects: &mut Vec<Effect>) {
        let finishing: Vec<PaneId> = self.program_edits.iter().filter(|w| w.finishing).map(|w| w.pane).collect();
        for pane in finishing {
            if self.viewer_saving(pane) {
                continue;
            }
            // Not `viewer_unsaved`: another pane on the file keeps its text, the program would not get it.
            if self.program_unsaved(pane) {
                self.program_edits.iter_mut().filter(|w| w.pane == pane).for_each(|w| w.finishing = false);
            } else {
                self.program_end(pane, End::Done, effects);
            }
        }
    }

    /// What was read of viewer `pane`'s file: one that is no text to edit goes to the user's own editor.
    pub(super) fn program_read(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(view) = self.viewers.get(&pane).filter(|view| view.file.is_none()) else { return };
        if self.program_edit(pane).is_some() && !matches!(view.read, Read::Reading | Read::Shown { .. }) {
            self.program_end(pane, End::Own, effects);
        }
    }

    /// The wait on `pane` is over: its pane closes, and the keyboard it had is its terminal's again.
    fn program_end(&mut self, pane: PaneId, end: End, effects: &mut Vec<Effect>) {
        let Some(at) = self.program_edits.iter().position(|wait| wait.pane == pane) else { return };
        let wait = self.program_edits.remove(at);
        effects.push(Effect::ProgramEdited { ticket: wait.ticket, end });
        let back = self.focused == Some(pane) && self.tab_of(wait.terminal) == self.tab_of(pane);
        self.close_pane(pane, effects);
        if back {
            self.focus(wait.terminal, effects);
        }
    }

    /// Viewer `pane`'s file's text is not all on disk, whichever pane typed it.
    fn program_unsaved(&self, pane: PaneId) -> bool {
        self.doc(pane).is_some_and(|doc| doc.unsaved() || doc.conflict.is_some())
    }

    /// After every step: a wait whose pane or terminal closed is over. Text dropped with the pane
    /// is a cancel: the program never goes on with less than the user saw.
    pub(super) fn settle_program_edits(&mut self, effects: &mut Vec<Effect>) {
        if self.program_edits.is_empty() {
            return;
        }
        for mut wait in std::mem::take(&mut self.program_edits) {
            let shows = self.pane(wait.pane).is_some_and(|p| p.kind == Kind::File { path: wait.path.clone() });
            if shows && self.pane(wait.terminal).is_some() {
                wait.unsaved = self.program_unsaved(wait.pane);
                self.program_edits.push(wait);
                continue;
            }
            let end = if wait.unsaved || shows { End::Cancelled } else { End::Done };
            effects.push(Effect::ProgramEdited { ticket: wait.ticket, end });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::{Input, Saved};
    use crate::features::{Feature, Features};
    use crate::model::{Action, Origin};

    const PATH: &str = "/w/app/.git/COMMIT_EDITMSG";

    fn terminal() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let id = m.focused.unwrap();
        (m, id)
    }

    fn ask(m: &mut Model, terminal: PaneId, path: &str, front: bool) -> Vec<Effect> {
        let step = Step::Ask { ticket: 7, terminal, path: path.into(), program: "git".into(), front };
        m.update(Action::ProgramEdit { wait: step }.sent_by(Origin::Socket))
    }

    fn read(m: &mut Model, pane: PaneId, read: Read) -> Vec<Effect> {
        m.update(Action::ViewerRead { pane, path: PATH.into(), read }.sent_by(Origin::System))
    }

    /// A program waiting for `PATH`, read and focused.
    fn waiting() -> (Model, PaneId, PaneId) {
        let (mut m, shell) = terminal();
        ask(&mut m, shell, PATH, true);
        let pane = m.program_edits[0].pane;
        read(&mut m, pane, Read::Shown { lines: 1 });
        let (path, file) = (PATH.to_string(), PATH.to_string());
        let text = Action::ViewerText { pane, path, file, text: "\n".into(), stamp: Some([1, 1, 1]) };
        m.update(text.sent_by(Origin::System));
        (m, shell, pane)
    }

    fn typed(m: &mut Model) {
        let input = Input::Type { text: "made-up".into(), over: None, mark: false };
        m.update(Action::ViewerInput { input, at: 1 });
    }

    fn done(m: &mut Model, pane: PaneId) -> Vec<Effect> {
        m.update(Action::ProgramEdit { wait: Step::Done { pane } })
    }

    fn saved(m: &mut Model, saved: Saved) -> Vec<Effect> {
        m.update(Action::ViewerSaved { file: PATH.into(), save: m.saves, saved }.sent_by(Origin::System))
    }

    fn ends(effects: &[Effect]) -> Vec<End> {
        let end = |e: &Effect| match e {
            Effect::ProgramEdited { ticket: 7, end } => Some(*end),
            _ => None,
        };
        effects.iter().filter_map(end).collect()
    }

    #[test]
    fn a_programs_file_opens_beside_its_terminal_with_the_keyboard_it_had() {
        let (m, shell, pane) = waiting();
        assert_eq!((m.focused, m.layout.as_ref().unwrap().leaves()), (Some(pane), vec![shell, pane]));
        assert_eq!((m.program_done_takes(), m.program_edit(pane).unwrap().program.as_str()), (Some(pane), "git"));
    }

    #[test]
    fn only_the_program_in_front_of_its_terminal_may_ask_and_only_with_the_flag() {
        let (mut m, shell) = terminal();
        assert!(ask(&mut m, shell, PATH, false).is_empty());
        assert!(ask(&mut m, 99, PATH, true).is_empty());
        m.update(Action::SetFeatures { features: Features::default().with(Feature::TerminalEditor, false) });
        assert!(ask(&mut m, shell, PATH, true).is_empty());
        assert!(!m.program_waits(7) && m.panes.len() == 1);
    }

    /// Its Undo gives it back as it was: the program gets the user's own editor (seed 475).
    #[test]
    fn a_closing_workspace_takes_no_file() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: "00000000000000b1".into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let shell = m.focused.unwrap();
        m.update(Action::SpaceHide { index: None });
        assert!(m.workbooks.closing(1));
        assert!(ask(&mut m, shell, PATH, true).is_empty());
        assert_eq!((m.program_waits(7), m.panes.len()), (false, 1));
    }

    #[test]
    fn a_user_elsewhere_keeps_their_keyboard_and_is_told() {
        // On another pane of the tab, then with its terminal behind an empty pane whose box is open.
        let (mut m, shell) = terminal();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let other = m.focused;
        let effects = ask(&mut m, shell, PATH, true);
        assert_eq!((m.focused, m.panes.len()), (other, 3));
        assert!(effects.iter().any(|e| matches!(e, Effect::Told { text } if text.contains("COMMIT_EDITMSG"))));

        let (mut m, shell) = terminal();
        m.update(Action::NewTab);
        let was = (m.active, m.focused, m.mode());
        ask(&mut m, shell, PATH, true);
        assert_eq!(((m.active, m.focused, m.mode()), m.program_waits(7)), (was, true));

        // In another workspace.
        let (mut m, shell) = terminal();
        m.update(Action::SpaceOpen { space: crate::model::spaces::Owner::Home });
        let was = (m.active, m.focused);
        assert_ne!(m.tab_of(shell), Some(m.tabs[m.active].id));
        ask(&mut m, shell, PATH, true);
        assert_eq!(((m.active, m.focused), m.program_waits(7)), (was, true));
        assert_eq!(m.tab_of(m.program_edits[0].pane), m.tab_of(shell));
    }

    #[test]
    fn markdown_opens_as_its_source() {
        let (mut m, shell) = terminal();
        ask(&mut m, shell, "/tmp/claude-prompt.md", true);
        assert_eq!(m.viewers[&m.program_edits[0].pane].shows, Shows::Code);
    }

    #[test]
    fn done_saves_in_place_then_ends_and_the_terminal_has_the_keyboard() {
        let (mut m, shell, pane) = waiting();
        typed(&mut m);
        let effects = done(&mut m, pane);
        assert!(effects.iter().any(|e| matches!(e, Effect::SaveFile { in_place: true, .. })), "{effects:?}");
        assert!(ends(&effects).is_empty(), "it waits for the write");
        let effects = saved(&mut m, Saved::Written { stamp: Some([2, 2, 2]) });
        assert_eq!((ends(&effects), m.pane(pane).is_none(), m.focused), (vec![End::Done], true, Some(shell)));
    }

    #[test]
    fn done_with_nothing_typed_ends_at_once() {
        let (mut m, _, pane) = waiting();
        assert_eq!(ends(&done(&mut m, pane)), [End::Done]);
    }

    #[test]
    fn a_save_that_fails_or_finds_a_change_keeps_the_program_waiting() {
        for bad in [Saved::Failed { why: "made-up".into() }, Saved::Changed { stamp: Some([3, 3, 3]) }] {
            let (mut m, _, pane) = waiting();
            typed(&mut m);
            done(&mut m, pane);
            assert!(ends(&saved(&mut m, bad)).is_empty());
            assert!(m.program_waits(7) && m.pane(pane).is_some());
            // A later ⌘S alone does not finish it.
            assert!(!m.program_edits[0].finishing);
        }
    }

    #[test]
    fn save_alone_does_not_end_it_and_closing_after_it_does() {
        let (mut m, _, pane) = waiting();
        typed(&mut m);
        m.update(Action::ViewerKey { key: "cmd-s".into() });
        assert!(ends(&saved(&mut m, Saved::Written { stamp: Some([2, 2, 2]) })).is_empty());
        assert_eq!(ends(&m.update(Action::Close { pane: Some(pane) })), [End::Done]);
    }

    #[test]
    fn unsaved_text_closed_over_or_cancelled_asks_and_a_yes_is_a_cancel() {
        for act in [Action::Close { pane: None }, Action::ProgramEdit { wait: Step::Cancel { pane: 2 } }] {
            let (mut m, _, pane) = waiting();
            assert_eq!(pane, 2);
            typed(&mut m);
            assert!(ends(&m.update(act)).is_empty() && m.confirm.is_some());
            assert_eq!(ends(&m.update(Action::QuitConfirm)), [End::Cancelled]);
            assert!(m.pane(pane).is_none());
        }
        let (mut m, _, pane) = waiting();
        assert_eq!(ends(&m.update(Action::ProgramEdit { wait: Step::Cancel { pane } })), [End::Cancelled]);
    }

    #[test]
    fn a_file_the_viewer_cannot_edit_goes_to_the_users_own_editor() {
        for bad in [Read::TooLarge { bytes: 9 }, Read::Binary, Read::Missing] {
            let (mut m, shell) = terminal();
            ask(&mut m, shell, PATH, true);
            let pane = m.program_edits[0].pane;
            assert_eq!(ends(&read(&mut m, pane, bad)), [End::Own]);
            assert_eq!((m.panes.len(), m.focused), (1, Some(shell)));
        }
    }

    #[test]
    fn a_program_that_went_leaves_its_file_open_and_a_closed_terminal_ends_it() {
        let (mut m, _, pane) = waiting();
        typed(&mut m);
        let gone = Action::ProgramEdit { wait: Step::Gone { ticket: 7 } };
        assert!(ends(&m.update(gone.sent_by(Origin::System))).is_empty());
        assert!(m.pane(pane).is_some() && m.viewer_dirty(pane) && !m.program_waits(7));

        let (mut m, shell, pane) = waiting();
        assert_eq!(ends(&m.update(Action::Close { pane: Some(shell) })), [End::Cancelled]);
        assert!(m.pane(pane).is_some());
    }

    #[test]
    fn no_client_finishes_or_cancels_it() {
        let (mut m, _, pane) = waiting();
        for step in [Step::Done { pane }, Step::Cancel { pane }, Step::Gone { ticket: 7 }] {
            let action = Action::ProgramEdit { wait: step };
            assert!(m.refusal(&action, Origin::Socket).is_some());
            assert!(ends(&m.update(action.sent_by(Origin::Socket))).is_empty() && m.program_waits(7));
        }
    }
}
