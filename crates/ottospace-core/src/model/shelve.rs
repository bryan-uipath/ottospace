//! A file or folder of the Projects section put away by the user: archived (moved into the notes'
//! `archives`, with Undo) or moved to the Trash (after a question); or an idea promoted to a project. The shell
//! moves them.

use super::{Confirm, Effect, Model};
use crate::caret::Stamp;
use crate::list::ListRow;
use crate::notice::{Kind, Notice};
use crate::paths::inside;
use crate::projects::{Group, Project, idea_title};
use crate::row_menu::Item;
use crate::talk::Subject;
use crate::tasks::{NOTICE_MS, State, Task, TaskId};

/// The archive's folder in the notes: what goes there keeps its place (`archives/projects/offline-sync`).
pub const ARCHIVES: &str = "archives";

/// Why one is not moved.
const UNSAVED: &str = "It has unsaved changes: save them first";
const AT_WORK: &str = "An agent works on it: stop it first";
const HAS_TASKS: &str = "The project has tasks: it stays one";
/// Why an idea is made no project.
const UNNAMED: &str = "Start the idea's first line with a letter: tasks use it as a tag";

/// The longest name, in characters, of a folder made from an idea's title.
const MAX_FOLDER: usize = 40;

/// What was archived or promoted last, while its Undo is offered.
#[derive(Clone, Debug, PartialEq)]
pub struct Archived {
    pub from: String,
    pub to: String,
    pub until: u64,
    /// An idea made this project (`idea_promote`), `to` its note: Undo makes it an idea again.
    pub project: Option<String>,
}

impl Model {
    /// Text at or under `path` is not saved, or on its way. `UNSAVED` says so. Buffers go by real path: the shell asks
    /// again with that of a row listed past a link.
    pub fn note_unsaved(&self, path: &str) -> Option<&'static str> {
        self.buffers
            .iter()
            .any(|(file, doc)| inside(path, file) && (doc.unsaved() || doc.saving.is_some()))
            .then_some(UNSAVED)
    }

    /// Why the file or folder at `path` may not move now: text under it is not saved, or an agent is at
    /// work in the project it is or is in (one waiting on the user too).
    fn note_held(&self, path: &str) -> Option<&'static str> {
        let at_work = |id: TaskId, state: State| state == State::Running || self.agent_runs(&Subject::Task(id));
        let mut of = self.projects.listed.iter().chain(&self.projects.areas).filter(|p| inside(&p.path, path));
        let held = of.any(|p| self.project_tasks(&p.path).iter().any(|(_, task)| at_work(task.id, task.state)));
        self.note_unsaved(path).or(held.then_some(AT_WORK))
    }

    /// Unpin, Promote, Archive or Delete… on a row: done at once, or asked about.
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
        if item == Item::Promote {
            return self.idea_promote(path, effects);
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
        self.archived = Some(Archived { from, to, until: self.now.saturating_add(NOTICE_MS), project: None });
    }

    /// Promote to project: the shell moves the idea at `path` to a folder named by its title.
    fn idea_promote(&mut self, path: String, effects: &mut Vec<Effect>) {
        let Some(idea) = self.projects.ideas.iter().find(|p| p.path == path) else { return };
        let Some(name) = crate::projects::folder_of(&idea.title) else {
            return effects.push(Effect::Notice { text: UNNAMED.into() });
        };
        // It is a tag to type: whole words, as many as fit.
        let end = name.char_indices().nth(MAX_FOLDER).map_or(name.len(), |(at, _)| name[..at].rfind('-').unwrap_or(at));
        effects.push(Effect::IdeaPromote { path, name: name[..end].to_string() });
    }

    /// The shell moved an idea's page `from` to `to`, `text` in it: to be `project`'s note, with Undo
    /// offered, or (none) back among the ideas. Its open panes stay, on it where it is now.
    pub(crate) fn idea_moved(
        &mut self,
        [from, to]: [String; 2],
        project: Option<Project>,
        text: &str,
        stamp: Stamp,
        effects: &mut Vec<Effect>,
    ) {
        self.projects.drop_path(&from);
        self.page_moved(&from, &to, text, stamp, effects);
        let Some(project) = project else {
            return self.projects.idea_saved(&to, idea_title(text), self.now);
        };
        // Its first line is the project's title: a heading, as a new project's.
        self.page_titled(&to, effects);
        let until = self.now.saturating_add(NOTICE_MS);
        self.archived = Some(Archived { from, to, until, project: Some(project.path.clone()) });
        self.projects.add(false, project);
    }

    /// Undo: back where it was.
    pub(crate) fn note_undo(&mut self, effects: &mut Vec<Effect>) {
        if let Some(Archived { from, to, project, .. }) = self.archived.take() {
            if let Some(folder) = project {
                // Done ones too: they go by its name.
                let name = crate::focus::project_name(&folder).to_lowercase();
                let tagged = |task: &Task| task.project.as_ref().is_some_and(|project| project.to_lowercase() == name);
                let tasks = self.tasks.all().any(tagged).then_some(HAS_TASKS);
                // By the note's real path too: the notes may be past a link.
                if let Some(why) = self.note_unsaved(&folder).or(self.note_unsaved(&to)).or(tasks) {
                    return effects.push(Effect::Notice { text: why.into() });
                }
                // One with more in it is back at the next read.
                self.projects.drop_path(&folder);
                return effects.push(Effect::IdeaBack { note: to, idea: from });
            }
            effects.push(Effect::NoteBack { from: to, to: from });
        }
    }

    /// "Archived", or "Made a project", while its Undo is offered. No name: the notice is in replies.
    pub fn archived_notice(&self) -> Option<Notice> {
        let text = |gone: &Archived| if gone.project.is_some() { "Made a project" } else { "Archived" };
        self.archived.as_ref().map(|gone| Notice { kind: Kind::Undo, text: text(gone).into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::ListRow;
    use crate::projects::{File, Project};
    use crate::row_menu::MenuOf;
    use crate::{Action, Axis, Origin, Section};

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
        m.update(
            Action::SetProjects { unread: false, on: true, listed, areas: vec![], ideas: None }.sent_by(Origin::System),
        );
        m.update(Action::ToggleSection { section: Section::Projects });
        m
    }

    /// The menu of the project's row, its item at `index` past those that set a key of its note chosen.
    fn choose(m: &mut Model, index: usize) -> Vec<Effect> {
        let row = MenuOf::Row(ListRow::ProjectEntry(SYNC.into()));
        m.update(Action::RowMenu { row, dots: None, keys: false });
        assert_eq!(m.row_menu().map(|(_, items)| items[4..].to_vec()), Some(vec![Item::Archive, Item::DeleteNote]));
        m.update(Action::RowMenuChoose { index: Some(4 + index) })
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

    /// The menu of a row dragged into place says Unpin; of any other, never.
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
        assert_eq!(m.row_menu().map(|(_, items)| items[4]), Some(Item::Unpin));
        let effects = m.update(Action::RowMenuChoose { index: Some(4) });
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
        m.update(
            Action::SetProjects { unread: false, on: true, listed: vec![], areas: vec![], ideas: None }
                .sent_by(Origin::System),
        );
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

    const IDEA: &str = "/n/raw/ideas/a.md";
    const NOTE: &str = "/n/projects/a-quieter-bar/README.md";

    fn project(title: &str) -> Project {
        let path = NOTE.rsplit_once('/').unwrap().0.to_string();
        Project { path, title: title.into(), note: Some(NOTE.into()), modified: 1, front: Default::default() }
    }

    /// The idea's row, its Promote chosen.
    fn promote(m: &mut Model) -> Vec<Effect> {
        if m.sidebar().is_none() {
            m.update(Action::ToggleSection { section: Section::Projects });
        }
        let row = MenuOf::Row(ListRow::ProjectFile(IDEA.into()));
        m.update(Action::RowMenu { row, dots: None, keys: false });
        assert_eq!(m.row_menu().map(|(_, items)| items[0]), Some(Item::Promote));
        m.update(Action::RowMenuChoose { index: Some(0) })
    }

    /// Its page open: saved, promoted, typed on; Undo makes it an idea again.
    #[test]
    fn an_idea_is_promoted_with_its_page_open_and_undo_takes_it_back() {
        let mut m = model();
        let open = Action::IdeaOpen { path: IDEA.into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None };
        m.update(open);
        let pane = m.focused.unwrap();
        let typed = |m: &mut Model, words: &str| {
            let input = crate::caret::Input::Type { text: words.into(), over: None, mark: false };
            m.update(Action::ViewerInput { input, at: 1_000 })
        };
        typed(&mut m, "A bar");
        m.update(Action::IdeasSave.sent_by(Origin::System));
        let saves = |effects: &[Effect]| {
            effects.iter().find_map(|e| match e {
                Effect::SaveFile { file, text, save, .. } => Some((file.clone(), text.to_string(), *save)),
                _ => None,
            })
        };
        let save = m.saves;
        let saved = crate::caret::Saved::Written { stamp: Some([2, 0, 1]) };
        m.update(Action::ViewerSaved { file: IDEA.into(), save, saved: saved.clone() }.sent_by(Origin::System));
        assert_eq!(promote(&mut m), [Effect::IdeaPromote { path: IDEA.into(), name: "a-bar".into() }]);
        // The shell's move: only the user's.
        let moved = Action::IdeaMoved {
            from: IDEA.into(),
            to: NOTE.into(),
            project: Some(project("A bar")),
            text: "A bar".into(),
            stamp: Some([2, 0, 1]),
        };
        assert!(m.update(moved.clone().sent_by(Origin::Socket)).is_empty() && m.projects.is_idea(IDEA));
        let effects = m.update(moved);
        assert!(effects.contains(&Effect::ViewFile { pane }));
        let (file, text, save) = saves(&effects).expect("its title is a heading");
        assert_eq!((file.as_str(), text.as_str()), (NOTE, "# A bar"));
        m.update(Action::ViewerSaved { file: NOTE.into(), save, saved }.sent_by(Origin::System));
        assert!(m.projects.ideas.is_empty() && m.projects.entry(&project("").path).is_some());
        assert_eq!(m.archived_notice().unwrap().text, "Made a project");
        // The caret is still at the end; the words go to the project's note, saved by themselves.
        m.update(Action::Focus { pane });
        typed(&mut m, "s");
        assert_eq!(saves(&m.update(Action::IdeasSave.sent_by(Origin::System))).map(|(file, text, _)| (file, text)), {
            Some((NOTE.into(), "# A bars".into()))
        });
        let save = m.saves;
        let saved = crate::caret::Saved::Written { stamp: Some([3, 0, 1]) };
        m.update(Action::ViewerSaved { file: NOTE.into(), save, saved }.sent_by(Origin::System));
        assert_eq!(m.update(Action::NoteUndo), [Effect::IdeaBack { note: NOTE.into(), idea: IDEA.into() }]);
        m.update(Action::IdeaMoved {
            from: NOTE.into(),
            to: IDEA.into(),
            project: None,
            text: "# A bars".into(),
            stamp: Some([3, 0, 1]),
        });
        assert_eq!((m.projects.ideas[0].title.as_str(), m.file_viewers(IDEA)), ("A bars", vec![pane]));
        assert!(m.projects.entry(&project("").path).is_none() && m.archived_notice().is_none());
    }

    #[test]
    fn a_promoted_ideas_folder_is_short_and_a_tag() {
        let named = |title: &str| {
            let mut m = model();
            let idea = Project { path: IDEA.into(), note: Some(IDEA.into()), ..project(title) };
            let listed = vec![Project { path: SYNC.into(), note: None, ..project("Sync") }];
            let ideas = Some(("/n/raw/ideas".into(), vec![idea]));
            m.update(
                Action::SetProjects { unread: false, on: true, listed, areas: vec![], ideas }.sent_by(Origin::System),
            );
            promote(&mut m).into_iter().find_map(|e| match e {
                Effect::IdeaPromote { name, .. } => Some(name),
                _ => None,
            })
        };
        assert_eq!(named("Less: bar!").as_deref(), Some("less-bar"));
        assert_eq!(named("42"), None, "said, and it stays an idea");
        let long = named("What if the bar said less and the panes said a little more").unwrap();
        assert_eq!(long, "what-if-the-bar-said-less-and-the-panes");
    }

    /// xreview: another program's words, not read into the open page yet, were written over by the title's save.
    #[test]
    fn a_promoted_page_has_what_another_wrote_since() {
        let mut m = model();
        let open = Action::IdeaOpen { path: IDEA.into(), stamp: Some([1, 0, 1]), axis: Axis::Right, workspace: None };
        m.update(open);
        let effects = m.update(Action::IdeaMoved {
            from: IDEA.into(),
            to: NOTE.into(),
            project: Some(project("Theirs")),
            text: "Theirs".into(),
            stamp: Some([2, 0, 1]),
        });
        let saved =
            |e: &Effect| matches!(e, Effect::SaveFile { text, expect: Some([2, 0, 1]), .. } if &**text == "# Theirs");
        assert!(effects.iter().any(saved), "{effects:?}");
        // On its way: not moved until it is written.
        assert!(matches!(m.update(Action::NoteUndo)[..], [Effect::Notice { .. }]));
    }

    /// A project with a task in it, done or not, is no idea again: the task would lose it.
    #[test]
    fn undo_keeps_a_promoted_idea_with_a_task() {
        let mut m = model();
        let project = Some(project("Bar"));
        let (from, to) = (IDEA.to_string(), NOTE.to_string());
        m.update(Action::IdeaMoved { from, to, project, text: "# Bar".into(), stamp: None });
        let task = m.tasks.add("Draw it".into(), 3, State::Captured);
        m.tasks.set_project(task, Some("a-quieter-bar".into()));
        m.update(Action::TaskDone { id: task });
        assert!(matches!(m.update(Action::NoteUndo)[..], [Effect::Notice { .. }]));
    }
}
