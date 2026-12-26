//! A program in a terminal waits for the user to edit a file (`terminal_editor`): `git commit` or
//! ⌃G in an agent's CLI runs `ottospace edit --wait <file>`, which asks here. The file opens beside
//! that terminal, and the program goes on once the user is done: ⌘↵ or the pane closed. Cancel, or
//! closing over unsaved text, ends it with an error, so git aborts.

use serde::Serialize;

use super::{Effect, Kind, Model, Origin, PaneId};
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
    /// `program` in terminal `terminal` asks for `path`, as wait `ticket`. None: not what runs in front
    /// there, as the system says (in the background, or an agent's child), so refused.
    Ask { ticket: u64, terminal: PaneId, path: String, program: Option<String> },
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
    /// Done was pressed, on this version of the text: it ends once that is written.
    #[serde(skip)]
    finishing: Option<u64>,
    /// Its text was not all on disk after the last step: a pane closed then dropped it.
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
            Step::Ask { ticket, terminal, path, program } => {
                if let Some(program) = program.filter(|_| !self.program_waits(ticket)) {
                    self.program_ask(ticket, terminal, path, program, effects);
                }
            }
            Step::Done { pane } => {
                // Not read yet: it may be no text, the user's own editor's.
                let Some(version) = self.doc(pane).map(|doc| doc.buffer.version()) else { return };
                let Some(wait) = self.program_edits.iter_mut().find(|wait| wait.pane == pane) else { return };
                wait.finishing = Some(version);
                self.save(pane, false, effects);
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
        // An agent's terminal: its file is that agent's too (`apart`).
        self.agent.asker = self.agent.made.get(&terminal).copied();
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
        let wait = ProgramEdit { ticket, terminal, pane, program, path, finishing: None, unsaved: false };
        self.program_edits.push(wait);
    }

    /// After Done, and after each save: a wait whose text is on disk ends. A ⌘S on its way at Done may
    /// have written less: saved again. One whose save failed or found the file changed stays, its foot
    /// asking; so does one typed in since Done.
    pub(super) fn program_saved(&mut self, effects: &mut Vec<Effect>) {
        let finishing = |wait: &ProgramEdit| Some((wait.pane, wait.finishing?));
        for (pane, version) in self.program_edits.iter().filter_map(finishing).collect::<Vec<_>>() {
            let Some(doc) = self.doc(pane) else { continue };
            if doc.settled() {
                self.program_end(pane, End::Done, effects);
                continue;
            }
            if doc.saving.is_none() && doc.buffer.version() == version && doc.failed != Some(version) {
                self.save(pane, false, effects);
            }
            if self.doc(pane).is_none_or(|doc| doc.saving.is_none()) {
                self.program_edits.iter_mut().filter(|w| w.pane == pane).for_each(|w| w.finishing = None);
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

    /// After every step: a wait whose pane or terminal closed is over. Only the user's close of its
    /// pane alone is Done. Any other end is a cancel: text dropped with the pane, its terminal gone
    /// too (a tab closed), a client's step, another file shown there.
    pub(super) fn settle_program_edits(&mut self, origin: Origin, effects: &mut Vec<Effect>) {
        for mut wait in std::mem::take(&mut self.program_edits) {
            let (pane, terminal) = (self.pane(wait.pane), self.pane(wait.terminal).is_some());
            if terminal && pane.is_some_and(|p| p.kind == Kind::File { path: wait.path.clone() }) {
                // Not `viewer_unsaved`: another pane on the file keeps its text, the program would not get it.
                wait.unsaved = self.doc(wait.pane).is_some_and(|doc| !doc.settled());
                self.program_edits.push(wait);
                continue;
            }
            let done = terminal && pane.is_none() && origin == Origin::User && !wait.unsaved;
            let end = if done { End::Done } else { End::Cancelled };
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
        let step = Step::Ask { ticket: 7, terminal, path: path.into(), program: front.then(|| "git".into()) };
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
            assert!(m.program_edits[0].finishing.is_none());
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

    /// Nor by closing its pane, or its tab: a clean file would read as done.
    #[test]
    fn no_client_closes_it_and_a_tab_closed_with_its_terminal_is_a_cancel() {
        let (mut m, _, pane) = waiting();
        for close in [Action::Close { pane: Some(pane) }, Action::CloseTab { index: None }] {
            assert!(m.refusal(&close, Origin::Socket).is_some());
            assert!(ends(&m.update(close.sent_by(Origin::Socket))).is_empty() && m.program_waits(7));
        }
        let mut effects = m.update(Action::CloseTab { index: None });
        if m.confirm.is_some() {
            effects = m.update(Action::QuitConfirm);
        }
        assert_eq!((ends(&effects), m.pane(pane).is_none()), (vec![End::Cancelled], true));
    }

    #[test]
    fn another_file_opens_beside_it_never_in_its_place() {
        let (mut m, _, pane) = waiting();
        let path = "/w/app/other.txt".to_string();
        let open = Action::OpenFile {
            path,
            axis: Axis::Right,
            beside: Some(pane),
            at: None,
            reuse: true,
            owner: None,
            tab: false,
        };
        assert!(ends(&m.update(open)).is_empty());
        assert_eq!((m.program_waits(7), m.panes.len()), (true, 3));
    }

    #[test]
    fn done_waits_for_the_read_and_saves_what_an_earlier_save_missed() {
        let (mut m, shell) = terminal();
        ask(&mut m, shell, PATH, true);
        let pane = m.program_edits[0].pane;
        assert!(ends(&done(&mut m, pane)).is_empty());
        assert_eq!(ends(&read(&mut m, pane, Read::Binary)), [End::Own]);

        // ⌘S, a key, then ⌘↵ before the first write lands.
        let (mut m, _, pane) = waiting();
        typed(&mut m);
        m.update(Action::ViewerKey { key: "cmd-s".into() });
        typed(&mut m);
        assert!(ends(&done(&mut m, pane)).is_empty());
        let effects = saved(&mut m, Saved::Written { stamp: Some([2, 2, 2]) });
        let again = |e: &Effect| matches!(e, Effect::SaveFile { text, .. } if text.matches("made-up").count() == 2);
        assert!(ends(&effects).is_empty() && effects.iter().any(again), "{effects:?}");
        assert_eq!(ends(&saved(&mut m, Saved::Written { stamp: Some([3, 3, 3]) })), [End::Done]);
    }

    /// Undone to what the file was, the write on its way still puts the other text there.
    #[test]
    fn closed_while_a_save_is_on_its_way_is_a_cancel() {
        let (mut m, _, pane) = waiting();
        typed(&mut m);
        m.update(Action::ViewerKey { key: "cmd-s".into() });
        m.update(Action::ViewerKey { key: "cmd-z".into() });
        let effects = m.update(Action::Close { pane: Some(pane) });
        assert_eq!((m.confirm.is_none(), ends(&effects)), (true, vec![End::Cancelled]));
    }

    #[test]
    fn the_flag_turned_off_leaves_a_wait_its_way_out() {
        for (step, end) in [(Step::Done { pane: 2 }, End::Done), (Step::Cancel { pane: 2 }, End::Cancelled)] {
            let (mut m, ..) = waiting();
            m.update(Action::SetFeatures { features: Features::default().with(Feature::TerminalEditor, false) });
            assert_eq!(ends(&m.update(Action::ProgramEdit { wait: step })), [end]);
        }
    }
}
