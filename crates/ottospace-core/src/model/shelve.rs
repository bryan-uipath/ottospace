//! A file or folder of the Projects section put away by the user: archived (moved into the notes'
//! `archives`, with Undo) or moved to the Trash (after a question). The shell moves them.

use super::{Confirm, Effect, Model};
use crate::list::ListRow;
use crate::notice::{Kind, Notice};
use crate::paths::inside;
use crate::projects::Group;
use crate::row_menu::Item;
use crate::talk::Subject;
use crate::tasks::{NOTICE_MS, State, TaskId};

/// The archive's folder in the notes: what goes there keeps its place (`archives/projects/offline-sync`).
pub const ARCHIVES: &str = "archives";

/// Why one is not moved.
const UNSAVED: &str = "It has unsaved changes: save them first";
const AT_WORK: &str = "An agent works on it: stop it first";

/// What was archived last, while its Undo is offered.
#[derive(Clone, Debug, PartialEq)]
pub struct Archived {
    pub from: String,
    pub to: String,
    pub until: u64,
}

impl Model {
    /// Text at or under `path` is not saved. `UNSAVED` says so. Buffers go by real path: the shell asks
    /// again with that of a row listed past a link.
    pub fn note_unsaved(&self, path: &str) -> Option<&'static str> {
        self.buffers.iter().any(|(file, doc)| inside(path, file) && doc.unsaved()).then_some(UNSAVED)
    }

    /// Why the file or folder at `path` may not move now: text under it is not saved, or an agent is at
    /// work in the project it is or is in (one waiting on the user too).
    fn note_held(&self, path: &str) -> Option<&'static str> {
        let at_work = |id: TaskId, state: State| state == State::Running || self.agent_runs(&Subject::Task(id));
        let mut of = self.projects.listed.iter().chain(&self.projects.areas).filter(|p| inside(&p.path, path));
        let held = of.any(|p| self.project_tasks(&p.path).iter().any(|(_, task)| at_work(task.id, task.state)));
        self.note_unsaved(path).or(held.then_some(AT_WORK))
    }

    /// Unpin, Archive or Delete… on a row: done at once, or asked about.
    pub(crate) fn note_put_away(&mut self, path: String, item: Item, effects: &mut Vec<Effect>) {
        if !self.projects.lists(&path) {
            return;
        }
        if item == Item::Unpin {
            let selected = self.list_row();
            self.projects.unplace(&path);
            // Gone under Quiet, folded: its heading is selected, not the row that took its place.
            let rows = self.list_rows();
            if selected.is_some_and(|row| !rows.contains(&row)) {
                self.list = rows.iter().position(|row| *row == ListRow::ProjectGroup(Group::Quiet));
            }
            return effects.push(Effect::SaveProjects { kept: self.projects.kept() });
        }
        if let Some(why) = self.note_held(&path) {
            return effects.push(Effect::Notice { text: why.into() });
        }
        if item == Item::Archive {
            return effects.push(Effect::NoteArchive { path });
        }
        // The question is ottospace's own UI: a live window would cover it.
        self.leave(effects);
        self.confirm = Some(Confirm { note: Some(path), ..Confirm::default() });
    }

    /// Yes to "Delete it?": to the Trash, if nothing holds it since.
    pub(crate) fn note_trash(&mut self, path: String, effects: &mut Vec<Effect>) {
        match self.note_held(&path) {
            Some(why) => effects.push(Effect::Notice { text: why.into() }),
            None => effects.push(Effect::NoteTrash { path }),
        }
    }

    /// The shell archived `from`: it leaves the list, and Undo is offered.
    pub(crate) fn note_archived(&mut self, from: String, to: String) {
        self.projects.drop_path(&from);
        self.archived = Some(Archived { from, to, until: self.now.saturating_add(NOTICE_MS) });
    }

    /// Undo: back where it was.
    pub(crate) fn note_undo(&mut self, effects: &mut Vec<Effect>) {
        if let Some(Archived { from, to, .. }) = self.archived.take() {
            effects.push(Effect::NoteBack { from: to, to: from });
        }
    }

    /// "Archived" while its Undo is offered. No name: the notice is in replies.
    pub fn archived_notice(&self) -> Option<Notice> {
        self.archived.as_ref().map(|_| Notice { kind: Kind::Undo, text: "Archived".into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ListRow;
    use crate::projects::{File, Project};
    use crate::row_menu::MenuOf;
    use crate::{Action, Origin, Section};

    const SYNC: &str = "/n/projects/sync";

    fn model() -> Model {
        let mut m = Model::default();
        let listed = vec![Project {
            path: SYNC.into(),
            title: "Sync".into(),
            note: None,
            modified: 1,
            front: Default::default(),
        }];
        m.update(Action::SetProjects { on: true, listed, areas: vec![], ideas: None }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: Section::Projects });
        m
    }

    /// The menu of the project's row, its item at `index` chosen.
    fn choose(m: &mut Model, index: usize) -> Vec<Effect> {
        let row = MenuOf::Row(ListRow::ProjectEntry(SYNC.into()));
        m.update(Action::RowMenu { row, dots: None, keys: false });
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::Archive, Item::DeleteNote]));
        m.update(Action::RowMenuChoose { index: Some(index) })
    }

    #[test]
    fn archive_moves_at_once_and_undo_puts_it_back_for_a_few_seconds() {
        let mut m = model();
        assert_eq!(choose(&mut m, 0), [Effect::NoteArchive { path: SYNC.into() }]);
        let to = "/n/archives/projects/sync";
        m.update(Action::NoteArchived { from: SYNC.into(), to: to.into() });
        assert!(!m.projects.lists(SYNC) && m.archived_notice().is_some());
        // A client takes nothing back.
        m.update(Action::NoteUndo.sent_by(Origin::Socket));
        assert!(m.archived.is_some());
        assert_eq!(m.update(Action::NoteUndo), [Effect::NoteBack { from: to.into(), to: SYNC.into() }]);
        assert!(m.archived_notice().is_none());
        // Its time over, it stays.
        m.update(Action::NoteArchived { from: SYNC.into(), to: to.into() });
        assert_eq!(m.next_due().is_some_and(|at| at <= NOTICE_MS), m.due(NOTICE_MS));
        m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        assert!(m.archived_notice().is_none() && m.update(Action::NoteUndo).is_empty());
    }

    /// The menu of a row dragged into place says Unpin, first; of any other, never.
    #[test]
    fn unpin_puts_a_placed_project_back_among_the_rest() {
        let mut m = model();
        m.projects.place(SYNC, 0);
        // Old, with one changed lately below it.
        let now = 2 * crate::projects::QUIET_AFTER_MS;
        m.update(Action::Tick { now }.sent_by(Origin::System));
        let mut lately = m.projects.listed[0].clone();
        (lately.path, lately.title, lately.modified) = ("/n/projects/z".into(), "Z".into(), now);
        m.projects.listed.push(lately);
        m.list = Some(1);
        let row = ListRow::ProjectEntry(SYNC.into());
        assert_eq!(m.list_row(), Some(row.clone()));
        m.update(Action::RowMenu { row: row.into(), dots: None, keys: false });
        assert_eq!(m.row_menu().map(|(_, items)| items[0]), Some(Item::Unpin));
        let effects = m.update(Action::RowMenuChoose { index: Some(0) });
        assert_eq!(effects, [Effect::SaveProjects { kept: m.projects.kept() }]);
        assert!(m.projects.placed.is_empty() && m.projects.lists(SYNC) && m.row_menu().is_none());
        assert_eq!(m.list_row(), Some(ListRow::ProjectGroup(Group::Quiet)));
    }

    #[test]
    fn delete_asks_first_and_only_the_user_answers() {
        let mut m = model();
        let row = MenuOf::Row(ListRow::ProjectEntry(SYNC.into()));
        assert!(m.refusal(&Action::RowMenu { row, dots: None, keys: false }, Origin::Socket).is_some());
        assert_eq!(choose(&mut m, 1), []);
        let confirm = m.confirm.clone().unwrap_or_default();
        assert!(confirm.destroys() && !confirm.quits());
        // The state says a question is there, never the name.
        assert!(!serde_json::to_string(&m).unwrap().contains("sync"));
        assert!(m.refusal(&Action::QuitConfirm, Origin::Socket).is_some());
        assert_eq!(m.update(Action::QuitConfirm), [Effect::NoteTrash { path: SYNC.into() }]);
        // Gone meanwhile: the question goes too.
        choose(&mut m, 1);
        m.update(Action::SetProjects { on: true, listed: vec![], areas: vec![], ideas: None }.sent_by(Origin::System));
        assert!(m.confirm.is_none());
    }

    #[test]
    fn one_an_agent_works_on_stays() {
        let mut m = model();
        let task = m.tasks.add("try".into(), 1, State::Running);
        m.tasks.tag(task, Some("sync".into()), None);
        for index in [0, 1] {
            assert_eq!(choose(&mut m, index), [Effect::Notice { text: AT_WORK.into() }]);
        }
        assert!(m.confirm.is_none());
        // Nor what is in it: an agent waiting on the user is in the folder too.
        m.projects.files.insert(SYNC.into(), vec![File { name: "plan.md".into(), folder: false }]);
        m.tasks.list[0].state = State::NeedsYou;
        let plan = format!("{SYNC}/plan.md");
        assert_eq!(m.note_held(&plan), None);
        m.agents.push(Subject::Task(task));
        assert_eq!((m.note_held(&plan), m.note_held("/n/projects/synced")), (Some(AT_WORK), None));
    }

    #[test]
    fn one_with_unsaved_text_stays_and_so_does_its_folder() {
        let mut m = model();
        m.update(Action::IdeaOpen {
            path: "/n/raw/ideas/a.md".into(),
            stamp: Some([1, 0, 1]),
            axis: crate::Axis::Right,
            workspace: None,
        });
        assert_eq!(m.note_held("/n/raw"), None);
        m.update(Action::ViewerInput { input: crate::caret::Input::Paste { text: "a".into() }, at: 1 });
        for held in ["/n/raw/ideas/a.md", "/n/raw"] {
            assert_eq!(m.note_held(held), Some(UNSAVED));
        }
        assert_eq!(m.note_held("/n/raw/ideas/a.md.bak"), None);
    }

    /// The new-task box open: the move was made already, so its Undo is offered, and works.
    #[test]
    fn undo_is_offered_and_works_beside_the_new_task_box() {
        let mut m = model();
        m.update(Action::Split { axis: crate::Axis::Right, kind: crate::Kind::Empty });
        m.update(Action::OpenCompose { text: String::new() });
        assert!(m.composing());
        m.update(Action::NoteArchived { from: SYNC.into(), to: "/n/archives/projects/sync".into() });
        assert!(m.archived_notice().is_some());
        assert_eq!(m.update(Action::NoteUndo).len(), 1);
    }
}
