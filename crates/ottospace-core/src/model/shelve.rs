//! A file or folder of the Projects section put away by the user: archived (moved into the notes'
//! `archives`, with Undo) or moved to the Trash (after a question). The shell moves them.

use super::{Confirm, Effect, Model};
use crate::list::ListRow;
use crate::notice::{Kind, Notice};
use crate::row_menu::Item;
use crate::tasks::{NOTICE_MS, State};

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
    /// The menu of a row of the Projects section: none while its folder's listing is not read.
    pub(crate) fn note_items(row: &ListRow) -> &'static [Item] {
        match row {
            ListRow::ProjectEntry(_) | ListRow::ProjectFile(_) => &[Item::Archive, Item::DeleteNote],
            _ => &[],
        }
    }

    /// The Projects section lists `path`, folded away or not.
    pub(crate) fn note_listed(&self, path: &str) -> bool {
        self.projects.lists(path)
    }

    /// Why the file or folder at `path` may not move now: text under it is not saved, or a task of that
    /// project runs (an agent may be in the folder).
    fn note_held(&self, path: &str) -> Option<&'static str> {
        let under = |file: &str| file.strip_prefix(path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        if self.buffers.iter().any(|(file, doc)| under(file) && doc.unsaved()) {
            return Some(UNSAVED);
        }
        self.project_tasks(path).iter().any(|(_, task)| task.state == State::Running).then_some(AT_WORK)
    }

    /// Archive or Delete… on a row: moved at once, or asked about.
    pub(crate) fn note_put_away(&mut self, path: String, item: Item, effects: &mut Vec<Effect>) {
        if !self.note_listed(&path) {
            return;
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
        let selected = self.list_row();
        self.projects.drop_path(&from);
        self.list_back(selected);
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
    use crate::projects::Project;
    use crate::row_menu::MenuOf;
    use crate::{Action, Origin, Section};

    const SYNC: &str = "/n/projects/sync";

    fn model() -> Model {
        let mut m = Model::default();
        let listed = vec![Project { path: SYNC.into(), title: "Sync".into(), note: None, modified: 1 }];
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
        assert!(!m.note_listed(SYNC) && m.archived_notice().is_some());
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
    }
}
