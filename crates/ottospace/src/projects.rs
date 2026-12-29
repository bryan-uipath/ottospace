//! The Projects section in the shell: the notes folder's `projects`, `areas` and `resources` read on a thread of
//! its own at the start and while their names show (`tick_projects`), and the section's rows drawn. What is written: the
//! folders the notes must have (`set_up`), an idea's empty page and a new project's note; no link in them is
//! followed, nor more read than the core's limits.
//! What is listed, under which heading and in which order, is the core's.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::UNIX_EPOCH;

use gpui::{
    AnyElement, AnyView, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px, svg,
};
use ottospace_core::list::ListRow;
use ottospace_core::marks::MarkInput;
use ottospace_core::model::shelve::ARCHIVES;
use ottospace_core::note_front::{self, Front, Near, To};
use ottospace_core::projects::{self, Add, FOLDERS, File, Group, MAX_ENTRIES, MAX_NOTE_BYTES, MAX_PROJECTS, Project};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::tasks::{Caller, Group as State, TaskId};
use ottospace_core::todo::{self, Todo};
use ottospace_core::{Action, Axis, Origin, Section, theme};

use ottospace_core::model::reorder::ReorderItem;

use crate::look::rgb;
use crate::reorder::DraggedItem;
use crate::{Mark, Tooltip, Workspace, config, cut_text, explorer_pane, now_ms, rect, row_meta, sidebar_row, ui, well};

/// Where a row under a project starts: past its chevron.
const UNDER: f32 = 26.;

/// What the reader is asked: make what `dir` lacks, then read it.
struct Ask {
    dir: PathBuf,
    /// ottospace's own folder (no `notes_dir`): made if it is not there.
    own: bool,
    /// The folders unfolded in the section: what they hold is read too.
    open: Vec<String>,
    /// The to-do note, from `dir`; or what is wrong with `todo_note`.
    todo: Result<String, &'static str>,
}

/// One read: the projects, areas, ideas, resources and what the unfolded folders hold.
#[derive(Default)]
struct Found {
    listed: Vec<Project>,
    areas: Vec<Project>,
    ideas: Option<projects::Ideas>,
    resources: Vec<Project>,
    files: BTreeMap<String, Vec<File>>,
    /// The to-do note and its items; or why it could not be read.
    todos: Option<Result<(String, Vec<Todo>), String>>,
}

/// What one read of the folder found, or why it could not be used.
pub struct Read {
    dir: PathBuf,
    found: Result<Found, String>,
}

/// The reader thread, and when the folder was last asked for.
pub struct Reader {
    asks: Sender<Ask>,
    reads: Receiver<Read>,
    last: Option<u64>,
    open: bool,
    /// The folders the last read was asked for: another unfolded is read at once.
    folders: Vec<String>,
    /// Tasks was on show: its Set project… lists them, read once as it opens.
    tasks: bool,
    /// The folder the list is of: another one empties it.
    dir: Option<PathBuf>,
    /// Why the last read found no notes, for the section to say.
    trouble: Option<String>,
    /// `projects` requests, answered by the next read.
    pub(crate) told: Vec<Sender<String>>,
    /// How many of `told` a read was asked for: one more asks for another.
    asked_at: usize,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Ask>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut ask) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    ask = newer;
                }
                let ready = set_up(&ask.dir, ask.own);
                let list = |name: &str| read(&ask.dir.join(name), false);
                let found = ready.map(|()| Found {
                    listed: list("projects"),
                    areas: list("areas"),
                    ideas: ideas(&ask.dir),
                    resources: read(&ask.dir.join("resources"), true),
                    todos: Some(ask.todo.map_err(str::to_string).and_then(|note| todos(&ask.dir, &note))),
                    files: ask.open.into_iter().map(|dir| (dir.clone(), files_in(Path::new(&dir)))).collect(),
                });
                if done.send(Read { dir: ask.dir, found }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self {
            asks,
            reads,
            last: None,
            open: false,
            folders: Vec::new(),
            tasks: false,
            dir: None,
            trouble: None,
            told: Vec::new(),
            asked_at: 0,
        }
    }
}

/// `path` to the Trash. A test run's made-up file or folder is removed instead: never put in the user's Trash.
pub(crate) fn trash(path: &Path) -> Result<(), String> {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) if path.is_dir() => fs::remove_dir_all(path).map_err(|why| why.to_string()),
        Some(_) => fs::remove_file(path).map_err(|why| why.to_string()),
        None => ottospace_mac::trash::trash(path),
    }
}

impl Workspace {
    /// The notes folder to the core, set up once named, and a read of it while its names show
    /// (`projects::due`).
    pub(crate) fn tick_projects(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let notes = config::notes_dir();
        let dir = notes.as_ref().map(|(dir, _)| dir.clone());
        let changed = dir != self.projects.dir || dir.is_some() != self.model.projects.on;
        if changed {
            let set = Action::SetProjects { on: dir.is_some(), listed: Vec::new(), areas: Vec::new(), ideas: None };
            self.dispatch(set, Origin::System, window, cx);
            let none = Action::SetNotesFiles { resources: Vec::new(), files: BTreeMap::new() };
            self.dispatch(none, Origin::System, window, cx);
            self.dispatch(Action::SetTodos { note: None, listed: Vec::new() }, Origin::System, window, cx);
            (self.projects.last, self.projects.dir, self.projects.trouble) = (None, dir.clone(), None);
        }
        // The week's focus editor and the new-task box list the projects too.
        let asked = !self.projects.told.is_empty();
        let open = self.model.sidebar() == Some(Section::Projects)
            || self.model.focus_edit.is_some()
            || self.model.compose_line().is_some();
        let tasks = self.model.sidebar() == Some(Section::Tasks);
        // At the start too: a task that starts before any list shows is told of its project.
        let folders = self.model.projects.folders_open();
        let unfolded = folders.iter().any(|dir| !self.projects.folders.contains(dir));
        let opened = changed || (open && (!self.projects.open || unfolded)) || (tasks && !self.projects.tasks);
        (self.projects.open, self.projects.tasks) = (open, tasks);
        if asked && dir.is_none() {
            self.tell_projects();
        }
        let now = now_ms();
        let opened = opened || asked && self.projects.asked_at != self.projects.told.len();
        if let Some((dir, own)) = notes.filter(|_| projects::due(open || opened, opened, self.projects.last, now)) {
            self.projects.last = Some(now);
            self.projects.asked_at = self.projects.told.len();
            let todo = config::todo_note(crate::local_days(now));
            let _ = self.projects.asks.send(Ask { dir, own, open: folders.clone(), todo });
            self.projects.folders = folders;
        }
        let reads: Vec<Read> = self.projects.reads.try_iter().collect();
        // A read of a folder the settings no longer name is dropped.
        for read in reads.into_iter().filter(|read| Some(&read.dir) == dir.as_ref()) {
            let (Found { listed, areas, ideas, resources, files, todos }, trouble) = match read.found {
                Ok(found) => (found, None),
                Err(why) => (Found::default(), Some(why)),
            };
            let (todos, wrong) = match todos.transpose() {
                Ok(found) => (found, None),
                Err(why) => (None, Some(why)),
            };
            self.projects.trouble = trouble.or(wrong);
            self.dispatch(Action::SetProjects { on: true, listed, areas, ideas }, Origin::System, window, cx);
            self.dispatch(Action::SetNotesFiles { resources, files }, Origin::System, window, cx);
            let (note, listed) = todos.unzip();
            let set = Action::SetTodos { note, listed: listed.unwrap_or_default() };
            self.dispatch(set, Origin::System, window, cx);
            self.tell_projects();
            cx.notify();
        }
    }

    /// The `projects` requests waiting, answered with the notes as just read.
    fn tell_projects(&mut self) {
        let told = serde_json::json!({ "ok": true, "projects": self.model.projects_told() }).to_string();
        self.projects.told.drain(..).for_each(|reply| drop(reply.send(told.clone())));
        self.projects.asked_at = 0;
    }

    /// ⌘I, ⌘⇧I: an empty file made in the notes for an idea, and its page `axis` of the focused pane, or (⌘⌃I) in
    /// a new workspace of uid `workspace`. The user's alone.
    pub(crate) fn new_idea(&mut self, axis: Axis, workspace: Option<String>, window: &Window, cx: &mut Context<Self>) {
        let Some((dir, _)) = config::notes_dir().filter(|_| self.input == Origin::User) else { return };
        let now = now_ms();
        match new_page(&dir, now, crate::calendar::zone_offset(now)) {
            Ok((path, stamp)) => {
                let open = Action::IdeaOpen { path: path.clone(), stamp, axis, workspace };
                let why = self.model.refusal(&open, self.input).or(self.model.waits_for(&open, self.input));
                self.dispatch(open, self.input, window, cx);
                // Refused, e.g. under an open box: nothing is left behind.
                if self.model.file_viewers(&path).is_empty() {
                    drop_empty(Path::new(&path));
                    self.error = why.map(Into::into).or(self.error.take());
                }
            }
            Err(why) => self.error = Some(format!("No page for an idea: {why}")),
        }
        cx.notify();
    }

    /// An idea said to Ask, in the user's words: written as a file of its own in the notes, not opened.
    pub(crate) fn keep_idea(&mut self, ask: u64, text: &str, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let kept = |(dir, _): (PathBuf, bool)| {
            let (path, _) = new_page(&dir, now, crate::calendar::zone_offset(now))?;
            fs::write(&path, format!("{}\n", text.trim())).inspect_err(|_| drop_empty(Path::new(&path)))?;
            Ok::<_, std::io::Error>(path)
        };
        let filed = match config::notes_dir().map(kept) {
            Some(filed) => filed.map_err(|why| why.to_string()),
            None => Err("there is no notes folder".into()),
        };
        // A read begun before it was written does not list it.
        self.projects.last = None;
        self.dispatch(Action::AskIdeaFiled { ask, text: text.into(), filed }, Origin::System, window, cx);
        cx.notify();
    }

    /// The project (an `area`) the user named: its folder and note made in the notes, and the note open.
    pub(crate) fn make_project(
        &mut self,
        area: bool,
        name: &str,
        title: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some((dir, own)) = config::notes_dir() else { return };
        match new_project(&dir, own, area, name, title) {
            Ok((project, stamp)) => {
                self.dispatch(Action::ProjectMade { area, project, stamp }, self.input, window, cx);
                // A read begun before it was made does not list it.
                self.projects.last = None;
            }
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {
                self.error = Some(projects::NAME_TAKEN.into());
            }
            Err(why) => self.error = Some(format!("Not made: {why}")),
        }
        cx.notify();
    }

    /// Archive: `path` into the notes' `archives`; the core offers Undo.
    pub(crate) fn note_archive(&mut self, path: &str, window: &Window, cx: &mut Context<Self>) {
        let Some((dir, _)) = config::notes_dir() else { return };
        if self.note_unsaved(path) {
            return;
        }
        match archive(&dir, Path::new(path)) {
            Ok(to) => {
                self.dispatch(Action::NoteArchived { from: path.into(), to }, self.input, window, cx);
            }
            // No path in the toast: its words reach socket replies.
            Err(why) => self.broke(format!("Not archived: {}", why.kind())),
        }
        self.projects.last = None;
        cx.notify();
    }

    /// A row's icon, priority, date or a link, written in the project's `note`.
    pub(crate) fn note_set(&mut self, note: &str, set: &note_front::Set) {
        if self.note_unsaved(note) {
            return;
        }
        // No path in the toast: its words reach socket replies.
        if let Err(why) = crate::editing::note_set(note, set) {
            self.broke(format!("Not set: {why}"));
        }
        self.projects.last = None;
    }

    /// A to-do ticked or added, in its `note`; its folder made for a first one. Words not written stay in the field.
    pub(crate) fn todo_write(&mut self, note: &str, change: &todo::Change, window: &Window, cx: &mut Context<Self>) {
        let written = !self.note_unsaved(note)
            // No path in the toast: its words reach socket replies.
            && todo_written(note, change).map_err(|why| self.broke(format!("Not in your to-do note: {why}"))).is_ok();
        if !written {
            if let todo::Change::Add { words } = change {
                let edit = ottospace_core::edit::Edit::Insert(words.clone());
                self.dispatch(Action::FieldEdit { edit }, self.input, window, cx);
            }
        }
        // What the note says now, written or not.
        self.projects.last = None;
    }

    /// `todos`: the open items as the note has them now, or one suggested, for the user to add.
    pub(crate) fn serve_todos(
        &mut self,
        suggest: Option<String>,
        why: String,
        pass: Option<&crate::pass::Pass>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> String {
        if !config::agents_todos() {
            return crate::control::error(
                "the user has not let agents read their to-dos (`agents_todos` in settings.json)",
            );
        }
        let Some(words) = suggest else {
            return match todos_today() {
                Ok((_, all)) => {
                    let open = all.iter().filter(|todo| !todo.done);
                    let told = open.map(|todo| serde_json::json!({ "text": todo.words, "under": todo.head }));
                    let told: Vec<serde_json::Value> = told.collect();
                    serde_json::json!({ "ok": true, "untrusted": true, "todos": told }).to_string()
                }
                Err(why) => crate::control::error(&why),
            };
        };
        let Caller::Task(task) = self.caller(pass) else {
            return crate::control::error(
                "suggest needs a live task pass: the user answers it in that task's conversation",
            );
        };
        let now = now_ms();
        let asked = self.model.todo_suggestable(task, &words, now);
        // Refused too: it counts in the hour's.
        self.dispatch(Action::TodoSuggest { task, words, why, now }, Origin::Socket, window, cx);
        if let Err(why) = asked {
            return crate::control::error(&why);
        }
        let revision = self.model.todo_ask(task).map(|ask| ask.revision);
        serde_json::json!({ "ok": true, "status": "pending", "revision": revision }).to_string()
    }

    /// An agent's suggestion the user added: `change` made in today's note, by the date now, and its card taken
    /// away. Not written, the card stays.
    pub(crate) fn todo_suggested(
        &mut self,
        revision: u32,
        change: &todo::Change,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        match self.todo_put(None, change) {
            Ok(_) => drop(self.dispatch(Action::TodoAnswer { revision, add: false }, self.input, window, cx)),
            Err(why) => self.broke(format!("Not in your to-do note: {why}")),
        }
        self.projects.last = None;
        cx.notify();
    }

    /// `change` made in `note`, else today's to-do note, with no unsaved words in it: which, and what takes it back.
    fn todo_put(&self, note: Option<&str>, change: &todo::Change) -> Result<(String, Option<todo::Change>), String> {
        let note = match note {
            Some(note) => note.to_string(),
            None => todos_today()?.0,
        };
        self.model.note_unsaved(&note).map_or(Ok(()), |why| Err(why.to_string()))?;
        let undo = todo_written(&note, change)?;
        Ok((note, undo))
    }

    /// A to-do said to Ask: `change` made in `note`, or in today's to-do note, and the core told.
    pub(crate) fn ask_todo(
        &mut self,
        ask: u64,
        note: Option<&str>,
        change: &todo::Change,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (undo, written) = match self.todo_put(note, change) {
            Ok((note, undo)) => (undo, Ok(note)),
            Err(why) => (None, Err(why)),
        };
        self.projects.last = None;
        self.dispatch(
            Action::AskTodoWritten { ask, change: change.clone(), written, undo },
            Origin::System,
            window,
            cx,
        );
        cx.notify();
    }

    /// Text under the real path of `path` (the notes may be past a link) is not saved: said, and it stays.
    fn note_unsaved(&mut self, path: &str) -> bool {
        let real = fs::canonicalize(path).ok();
        let why = real.as_deref().and_then(Path::to_str).and_then(|real| self.model.note_unsaved(real));
        self.error = why.map(str::to_string).or(self.error.take());
        why.is_some()
    }

    /// Undo: `from` the archive back `to` where it was, never over one there now.
    pub(crate) fn note_back(&mut self, from: &str, to: &str) {
        if let Err(why) = move_new(Path::new(from), Path::new(to)) {
            self.broke(format!("Still in the archive: {}", why.kind()));
        }
        self.projects.last = None;
    }

    /// Promote to project: the idea's file becomes `projects/<name>/README.md`, and the new-task box asks how to
    /// start on it.
    pub(crate) fn idea_promote(&mut self, path: &str, name: &str, window: &Window, cx: &mut Context<Self>) {
        let Some((dir, _)) = config::notes_dir() else { return };
        match promote(&dir, Path::new(path), name, |note| self.model.note_unsaved(note).is_some()) {
            Ok((project, to, text, stamp)) => {
                let folder = project.path.clone();
                let moved = Action::IdeaMoved { from: path.into(), to, project: Some(project), text, stamp };
                self.dispatch(moved, self.input, window, cx);
                self.project_new_task(folder, window, cx);
            }
            Err(why) => self.broke(format!("Still an idea: {}", why.kind())),
        }
        self.projects.last = None;
        cx.notify();
    }

    /// Undo: the project's `note` is the `idea` it was, never over one there now.
    pub(crate) fn idea_back(&mut self, note: &str, idea: &str, window: &Window, cx: &mut Context<Self>) {
        let page = page_at(Path::new(note));
        match page.and_then(|page| move_new(Path::new(note), Path::new(idea)).map(|()| page)) {
            Ok((text, stamp)) => {
                // Not with anything else in it.
                let _ = Path::new(note).parent().map(fs::remove_dir);
                let moved = Action::IdeaMoved { from: note.into(), to: idea.into(), project: None, text, stamp };
                self.dispatch(moved, self.input, window, cx);
            }
            Err(why) => self.broke(format!("Still a project: {}", why.kind())),
        }
        self.projects.last = None;
        cx.notify();
    }

    /// The user's yes to Delete…: to the Trash.
    pub(crate) fn note_trash(&mut self, path: &str) {
        if self.note_unsaved(path) {
            return;
        }
        let done = trash(Path::new(path));
        if done.is_err() {
            self.broke("Couldn't move it to the Trash".into());
        }
        self.projects.last = None;
    }

    /// A row's ⋯ (`projects-menu:<listed>`), and whether its menu is open: its words stay then.
    fn note_dots(&self, row: ListRow, listed: usize, cx: &mut Context<Self>) -> (AnyElement, bool) {
        // Its priorities' menu hangs from the same ⋯.
        let open = self.model.row_menu_of().is_some_and(|menu| match menu {
            MenuOf::ProjectPriority(path) => row == ListRow::ProjectEntry(path.clone()),
            menu => *menu == MenuOf::Row(row.clone()),
        });
        let menu = MenuOf::Row(row);
        let dots = self.row_dots(("projects-menu", listed), format!("projects-menu:{listed}"), menu, cx);
        (dots.into_any_element(), open)
    }

    /// A link under its project: a folder, a file or a page by its icon, as written. Dimmed: nothing is there.
    fn project_link_row(
        &self,
        project: &str,
        at: usize,
        link: &note_front::NoteLink,
        listed: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (project, link) = (project.to_string(), link.clone());
        self.virtual_row(Some(listed), None, crate::ROW, cx, move |this, cx| {
            let gone = link.place == To::Gone;
            let icon = match link.place.clone() {
                To::Web(_) => explorer_pane::icon_svg("icons/tool-web.svg"),
                To::Folder(path) => kind_icon(&path, true, false),
                To::File(path) => kind_icon(&path, false, false),
                To::Gone => kind_icon(&link.text, false, false),
            };
            let tip =
                SharedString::from(if gone { format!("{} · nothing is there", link.text) } else { link.text.clone() });
            let project = project.clone();
            sidebar_row(("project-link", listed), this.model.list == Some(listed))
                .pl(px(UNDER))
                .child(div().flex_none().w(px(10.)))
                .child(icon)
                .child(cut_text(link.label().to_string()).flex_1())
                .child(row_meta("↗"))
                .when(gone, |row| row.opacity(0.5))
                .child(this.controls.mark(format!("project-link:{listed}")))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    let axis =
                        if e.modifiers().shift { ottospace_core::Axis::Down } else { ottospace_core::Axis::Right };
                    this.dispatch(Action::ProjectLink { path: project.clone(), at, axis }, this.input, window, cx);
                }))
        })
    }

    /// A right click on `row`: its menu at the pointer.
    fn note_menu(&mut self, row: &ListRow, e: &gpui::MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.open_row_menu_at(MenuOf::Row(row.clone()), e.position, window, cx);
    }

    /// The row drawn for `row`, for a menu whose ⋯ is hidden: a file's by its place in the list, else
    /// a project's by its place under the headings.
    pub(crate) fn note_control(&self, row: &ListRow) -> Option<String> {
        let (ListRow::ProjectEntry(path) | ListRow::ProjectFile(path)) = row else { return None };
        let listed = self.model.list_rows().iter().position(|r| r == row)?;
        let file = format!("project-file:{listed}");
        if self.controls.bounds(&file).is_some() {
            return Some(file);
        }
        let mut tops = self.model.project_headings().into_iter().flat_map(|(_, rows)| rows);
        tops.position(|p| p.path == *path).map(|at| format!("projects-row:{at}"))
    }

    /// Change notes folder…: the system's folder picker, then a question if the folder lacks any of `FOLDERS`.
    pub(crate) fn pick_notes(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.pick_folder("Use", window, cx, |this, dir, window, cx| {
            let lacks: Vec<&str> = FOLDERS.into_iter().filter(|name| !dir.join(name).is_dir()).collect();
            if lacks.is_empty() {
                return this.use_notes(&dir, window, cx);
            }
            let detail = format!("It gets the folders it lacks: {}. Nothing in it changes.", lacks.join(", "));
            let answers = ["Use Folder", "Cancel"];
            let asked = window.prompt(gpui::PromptLevel::Info, "Keep your notes here?", Some(&detail), &answers, cx);
            cx.spawn_in(window, async move |this, cx| {
                if asked.await == Ok(0) {
                    let _ = this.update_in(cx, |this, window, cx| this.use_notes(&dir, window, cx));
                }
            })
            .detach();
        });
    }

    /// `notes_dir` in the settings set to `dir`, once it has its `FOLDERS`: one that cannot leaves the notes
    /// as they were. The section reads it at the next tick.
    fn use_notes(&mut self, dir: &Path, window: &Window, cx: &mut Context<Self>) {
        let named = dir.to_str().map(|dir| tilde(dir));
        match (set_up(dir, false), named) {
            (Err(why), _) => self.error = Some(why),
            (_, None) => self.error = Some("notes: the folder's name is not text".into()),
            (_, Some(named)) => match config::save_value("notes_dir", &named.into()) {
                Ok(()) => self.read_settings_now(true, window, cx),
                Err(why) => self.broke(format!("{}{why}", Self::NOT_WRITTEN)),
            },
        }
        cx.notify();
    }

    /// The section with nothing in it: what it is for, and each way to start.
    fn projects_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let say = |text: &'static str| div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let rows = [
            ("project", "New project", None, Add::Project),
            ("idea", "Jot an idea", Some("⌘I"), Add::Idea),
            ("todo", "New to-do", None, Add::Todo),
            ("folder", "Use my notes folder…", None, Add::Folder),
        ];
        let row = |(id, label, key, add): (&'static str, &'static str, Option<&'static str>, Add)| {
            sidebar_row(SharedString::from(format!("projects-empty-{id}")), false)
                .child(gpui::svg().path("icons/plus.svg").size(px(12.)).flex_none().text_color(rgb(theme::PRIMARY)))
                .child(div().flex_1().child(label))
                .children(key.map(row_meta))
                .child(self.controls.mark(format!("projects-empty:{id}")))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.row_menu_act(Action::ProjectAdd { add }, window, cx)),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(say("A project keeps a note and its tasks together. An area is one with no end.").pb_1())
            .children(rows.map(row))
            .child(say("Each is a folder of Markdown on this Mac, yours to edit anywhere.").pt_1())
            .into_any_element()
    }

    /// The new project's or area's name, or a new to-do, as it is typed, over the list.
    fn project_name_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hint = match &self.model.mark_input {
            Some(MarkInput::Project { area: true, set: None, .. }) => "Area name",
            Some(MarkInput::Project { set: None, .. }) => "Project name",
            Some(MarkInput::Todo { .. }) => "To do",
            _ => return None,
        };
        let field = self.render_field(hint, cx);
        let line = div().flex_none().mx_2().mt_2().px_2().py_0p5().rounded_md().border_1();
        Some(line.border_color(rgb(theme::MARK)).text_size(px(13.)).child(field).into_any_element())
    }

    /// A click on the row at `path`: a folder unfolds; a file opens beside the focused pane, ⇧ below.
    pub(crate) fn project_click(&mut self, path: &str, down: bool, window: &Window, cx: &mut Context<Self>) {
        let axis = if down { ottospace_core::Axis::Down } else { ottospace_core::Axis::Right };
        self.dispatch(self.model.project_act(path.into(), axis), self.input, window, cx);
    }

    fn project_file_open(&mut self, path: &str, down: bool, window: &Window, cx: &mut Context<Self>) {
        let axis = if down { ottospace_core::Axis::Down } else { ottospace_core::Axis::Right };
        self.dispatch(Action::ProjectOpen { path: path.into(), axis }, self.input, window, cx);
    }

    /// The project or area drawn as `Mark::Project(at)`: its place under the headings, folded or not.
    pub(crate) fn project_at(&self, at: usize) -> Option<&Project> {
        self.model.project_headings().into_iter().flat_map(|(_, rows)| rows).nth(at)
    }

    /// The Projects section: the to-dos, then a heading each for the active projects, the quiet ones, the areas, the resources and the ideas;
    /// under it each one's title and what is open in it, a line under the placed ones. A click unfolds
    /// it to its files and open tasks; a drag places it.
    pub(crate) fn render_projects_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let headings = self.model.project_headings();
        // By place, as `at`.
        let counts = self.model.project_rows();
        let typed = self.project_name_field(cx);
        let hint = match &self.projects.trouble {
            Some(why) => {
                Some(div().px_2().text_xs().text_color(rgb(theme::ERROR)).child(why.clone()).into_any_element())
            }
            None => (headings.is_empty() && typed.is_none() && self.model.projects.todos.groups().is_empty())
                .then(|| self.projects_empty(cx)),
        };
        let carried = self.model.reorder().filter(|_| cx.has_active_drag()).and_then(|reorder| match &reorder.item {
            ReorderItem::Project { path } => Some((path.clone(), reorder.to)),
            _ => None,
        });
        let lands = carried.as_ref().map(|(path, _)| {
            let area = self.model.projects.areas.iter().any(|p| &p.path == path);
            if area { Group::Areas } else { Group::Active }
        });
        let landing = || {
            let bar = crate::reorder::bar(&self.controls, false, false);
            div().relative().flex_none().h(px(4.)).child(bar).into_any_element()
        };
        // The to-dos first; `listed` goes on after them.
        let (mut children, listed) = self.todo_rows(cx);
        // Every project quiet: one dropped starts Active, above them.
        if lands == Some(Group::Active) && headings.first().is_some_and(|(group, _)| *group != Group::Active) {
            children.push(landing());
        }
        // `at`: a row's place in every heading's (its mark); `listed`: among list mode's rows.
        let (mut at, mut listed) = (0, listed);
        for (group, projects) in &headings {
            children.push(self.project_heading(*group, projects.len(), listed, cx).into_any_element());
            listed += 1;
            // The row carried is not drawn while the drag lasts; a bar shows where it lands: among the
            // placed, at the top of its kind's first heading, or under that heading folded.
            let here = carried.as_ref().filter(|_| lands == Some(*group));
            if self.model.projects.is_folded(*group) {
                at += projects.len();
                children.extend(here.map(|_| landing()));
                continue;
            }
            let drawn = |path: &str| carried.as_ref().is_none_or(|(c, _)| c != path);
            let others: Vec<&str> = projects.iter().map(|p| p.path.as_str()).filter(|path| drawn(path)).collect();
            let before = here.map(|(_, to)| others.get(*to).map(|path| path.to_string()));
            let mut rows: Vec<AnyElement> = Vec::new();
            for project in projects {
                if drawn(&project.path) {
                    let bar = before.as_ref() == Some(&Some(project.path.clone()));
                    rows.push(self.project_row(project, &counts[at], at, listed, bar, cx));
                }
                (at, listed) = (at + 1, listed + 1);
                if !counts[at - 1].open || !unfolds(&counts[at - 1]) {
                    continue;
                }
                for (place, link) in project.front.links.iter().enumerate() {
                    rows.push(self.project_link_row(&project.path, place, link, listed, cx));
                    listed += 1;
                }
                for under in self.model.projects.under(project) {
                    rows.push(self.project_file(under, listed, cx));
                    listed += 1;
                }
                for (_, task) in self.model.project_tasks(&project.path) {
                    let id = task.id;
                    rows.push(self.virtual_row(Some(listed), None, crate::ROW, cx, move |this, cx| {
                        this.task_under("project-task", id, listed, UNDER, cx)
                            .child(this.controls.mark(format!("project-task:{id}")))
                    }));
                    listed += 1;
                }
            }
            // After the last: the bar below it.
            if before == Some(None) {
                rows.push(landing());
            }
            children.extend(well(rows, 0.));
        }
        let list = div().id("projects").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        // Released over the list: the row carried lands; anything else is put back.
        let list = list.on_drop(cx.listener(|this, dragged: &DraggedItem, window, cx| match dragged.item {
            ReorderItem::Project { .. } => this.reorder_released(dragged, window, cx),
            _ => this.reorder_cancel(window, cx),
        }));
        let list = list.track_scroll(&self.list_scroll).children(hint).children(children);
        let list = self.bars.tracked("projects", list, &self.list_scroll, theme::RAISED).min_h(px(0.));
        // The name over the list, not in it: the list may be scrolled.
        div().flex_1().min_h(px(0.)).flex().flex_col().children(typed).child(list)
    }

    /// A heading, as Routines' and Skills': a click folds it.
    fn project_heading(
        &self,
        group: Group,
        count: usize,
        listed: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let control = format!("project-group:{}", group.name());
        let state = ui::State::focus(self.model.list == Some(listed));
        let open = !self.model.projects.is_folded(group);
        ui::section_heading(SharedString::from(control.clone()), open, group.label(), count, None, state)
            .when(listed > 0, |d| d.mt_1())
            .mb_1()
            .child(self.controls.mark(control))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::ProjectGroupFold { group }, this.input, window, cx);
            }))
    }

    /// The to-do list's heading and rows, and how many of list mode's rows they are.
    fn todo_rows(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, usize) {
        let todos = &self.model.projects.todos;
        let groups = todos.groups();
        if groups.is_empty() {
            return (Vec::new(), 0);
        }
        let new = |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            this.row_menu_act(Action::ProjectAdd { add: Add::Todo }, window, cx);
        };
        let note = |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            if let Some(path) = this.model.projects.todos.note.clone() {
                this.project_file_open(&path, false, window, cx);
            }
        };
        let words = crate::words::words("todo-heading", self.model.list == Some(0) || self.model.sneak.is_some());
        let words = words.top_0().bottom_0().items_center();
        let words =
            words.child(self.icon_word("todo-note:0".into(), ("icons/tool-file.svg", "Open its note"), note, cx));
        let words = words.child(self.icon_word("todo-new:0".into(), ("icons/plus.svg", "New to-do"), new, cx));
        let heading = self.project_heading(Group::Todo, todos.open(), 0, cx).group("todo-heading").relative();
        let mut children = vec![heading.child(words).into_any_element()];
        let mut listed = 1;
        if self.model.projects.is_folded(Group::Todo) {
            return (children, listed);
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (head, items) in groups {
            let folded = head.is_some_and(|head| todos.is_folded(head));
            if let Some(head) = head {
                rows.push(self.todo_head(head, items.iter().filter(|todo| !todo.done).count(), !folded, listed, cx));
                listed += 1;
            }
            for todo in items.into_iter().filter(|_| !folded) {
                rows.push(self.todo_row(todo, head.is_some(), listed, cx));
                listed += 1;
            }
        }
        children.extend(well(rows, 0.));
        (children, listed)
    }

    /// A heading of the to-do note: a click folds its items.
    fn todo_head(&self, head: &str, count: usize, open: bool, listed: usize, cx: &mut Context<Self>) -> AnyElement {
        let head = head.to_string();
        self.virtual_row(Some(listed), None, crate::ROW, cx, move |this, cx| {
            let fold = div().flex_none().w(px(10.)).flex().items_center();
            sidebar_row(("todo-head", listed), this.model.list == Some(listed))
                .child(fold.child(ui::fold_mark(open).text_color(rgb(theme::MUTED))))
                .child(cut_text(head.clone()).flex_1().text_color(rgb(theme::MUTED)))
                .child(row_meta(count.to_string()))
                .child(this.controls.mark(format!("todo-head:{listed}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::TodoFold { head: head.clone() }, this.input, window, cx);
                }))
        })
    }

    /// A to-do: a click ticks it in its note, another unticks it. Its hover has all its words.
    fn todo_row(&self, todo: &Todo, under: bool, listed: usize, cx: &mut Context<Self>) -> AnyElement {
        let (line, done) = (todo.line, todo.done);
        let words = SharedString::from(todo.words.clone());
        self.virtual_row(Some(listed), None, crate::ROW, cx, move |this, cx| {
            let tip = words.clone();
            sidebar_row(("todo", line), this.model.list == Some(listed))
                .when(under, |row| row.pl(px(UNDER)))
                .child(crate::conversation::task_box(done).mt_0())
                .child(cut_text(words).flex_1().when(done, |d| d.line_through().text_color(rgb(theme::MUTED))))
                .child(this.controls.mark(format!("todo:{line}")))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::TodoTick { line }, this.input, window, cx);
                }))
        })
    }

    /// One project, area, resource or idea. `bar`: the row carried lands over it.
    fn project_row(
        &self,
        project: &Project,
        counts: &projects::Row,
        at: usize,
        listed: usize,
        bar: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let project = project.clone();
        let (needs, tasks, open, pinned) = (counts.needs_you, counts.tasks, counts.open, counts.placed);
        // An idea or a resource has no tasks and no place of its own.
        let (idea, page) = (!counts.group.holds_tasks(), counts.group == Group::Ideas);
        let unfolds = unfolds(counts);
        self.virtual_row(Some(listed), Some(Mark::Project(at)), crate::ROW, cx, move |this, cx| {
            let path = project.path.clone();
            let dragged = DraggedItem { item: ReorderItem::Project { path: path.clone() }, place: 0 };
            // What needs the user, and a due date near or past; else what is open, any due date, how long ago it
            // was used.
            let due = project.front.due.map(|due| note_front::due_says(due, crate::local_days(now_ms())));
            let near = due.as_ref().filter(|(_, near)| *near != Near::Later).map(|(says, near)| {
                let color = if *near == Near::Past { theme::ERROR } else { theme::NEEDS_YOU };
                row_meta(says.clone()).text_color(rgb(color))
            });
            // Both beside the title leave no room for `P1`.
            let priority = project.front.priority.filter(|_| needs == 0 || near.is_none());
            let meta = match (needs, tasks) {
                (0, _) if near.is_some() => None,
                (0, 0) if let Some((says, _)) = &due => Some(row_meta(says.clone())),
                (0, 0) => Some(row_meta(ottospace_core::tasks::age(this.model.projects.recent(&project), now_ms()))),
                (0, open) => Some(row_meta(format!("{open} open"))),
                (needs, _) => {
                    let color = theme::task(State::NeedsYou);
                    let says = format!("{needs} need{} you", if needs == 1 { "s" } else { "" });
                    Some(row_meta(says).text_color(rgb(color)))
                }
            };
            let fold = div().flex_none().w(px(10.)).flex().items_center();
            let fold = fold.children(unfolds.then(|| ui::fold_mark(open).text_color(rgb(theme::MUTED))));
            let selected = this.model.list == Some(listed);
            let add = {
                let path = path.clone();
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    this.project_new_task(path.clone(), window, cx);
                };
                this.icon_word(format!("project-new:{at}"), ("icons/plus.svg", "New task in it"), click, cx)
            };
            let row = if page { ListRow::ProjectFile(path.clone()) } else { ListRow::ProjectEntry(path.clone()) };
            let (dots, menu) = this.note_dots(row.clone(), listed, cx);
            let hovered = crate::words::words("project-row", selected || this.model.sneak.is_some() || menu);
            let hovered = hovered.top_0().bottom_0().items_center().children((!idea).then_some(add)).child(dots);
            let mut tip = vec![project.title.clone()];
            tip.extend(project.front.priority.map(|priority| format!("priority {priority}")));
            tip.extend(pinned.then(|| "pinned".into()));
            tip.extend(project.front.due.map(|due| format!("due {}", note_front::due_day(due))));
            tip.extend(
                (!project.front.unread.is_empty()).then(|| format!("cannot read {}", project.front.unread.join(", "))),
            );
            let tip = SharedString::from(format!("{}\n{}", tip.join(" · "), hover_path(&project.path)));
            let icon = match &project.front.icon {
                Some(icon) => div().flex_none().w(px(14.)).text_xs().child(icon.clone()).into_any_element(),
                None => kind_icon(&project.path, !project.alone(), open).into_any_element(),
            };
            sidebar_row(("project", at), selected)
                .group("project-row")
                .relative()
                .children(bar.then(|| crate::reorder::bar(&this.controls, false, false)))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, e: &gpui::MouseDownEvent, _, _| this.reorder_from = Some(e.position)),
                )
                .when(!idea, |row| row.on_drag(dragged, |_, _, _, cx| cx.new(|_| gpui::EmptyView)))
                .child(fold)
                .child(icon)
                .child(match &this.model.mark_input {
                    // A key of its note being typed (its menu's): the field in its title's place.
                    Some(MarkInput::Project { set: Some((of, key)), .. }) if *of == path => {
                        let field = div().flex().flex_1().min_w_0().text_color(rgb(theme::MARK));
                        let field = field.child(this.render_field(key.hint(), cx));
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .child(row_meta(key.label()))
                            .child(field)
                            .into_any_element()
                    }
                    _ => cut_text(project.title.clone()).flex_1().into_any_element(),
                })
                .children(pinned.then(|| {
                    // Dragged into place by the user: it stays above the rest.
                    let pin = svg().path("icons/pin.svg").size(px(10.)).flex_none().text_color(rgb(theme::MUTED));
                    pin.group_hover("project-row", |s| s.invisible())
                }))
                .children(priority.map(|p| row_meta(format!("P{p}")).group_hover("project-row", |s| s.invisible())))
                .children(near.map(|near| near.group_hover("project-row", |s| s.invisible())))
                .children(meta.map(|meta| meta.group_hover("project-row", |s| s.invisible())))
                .child(hovered)
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, e, window, cx| this.note_menu(&row, e, window, cx)),
                )
                .child(this.controls.mark(format!("projects-row:{at}")))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    this.project_click(&path, e.modifiers().shift, window, cx)
                }))
        })
    }

    /// A file or a folder under an unfolded one, by its own name, a step in for each folder it is in.
    fn project_file(
        &self,
        (depth, path, folder): projects::Under,
        listed: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.virtual_row(Some(listed), None, crate::ROW, cx, move |this, cx| {
            let path = path.clone();
            let name = SharedString::from(path.rsplit('/').next().unwrap_or_default().to_string());
            let open = this.model.projects.open.contains(&path);
            let tip = SharedString::from(hover_path(&path));
            let fold = div().flex_none().w(px(10.)).flex().items_center();
            let fold = fold.children(folder.then(|| ui::fold_mark(open).text_color(rgb(theme::MUTED))));
            let selected = this.model.list == Some(listed);
            let row = if folder { ListRow::ProjectEntry(path.clone()) } else { ListRow::ProjectFile(path.clone()) };
            let (dots, menu) = this.note_dots(row.clone(), listed, cx);
            let hovered = crate::words::words("project-file", selected || this.model.sneak.is_some() || menu);
            let hovered = hovered.top_0().bottom_0().items_center().child(dots);
            sidebar_row(("project-file", listed), selected)
                .group("project-file")
                .relative()
                .pl(px(UNDER + 14. * depth.min(8) as f32))
                .child(fold)
                .child(match this.model.projects.by_agent(&path, folder) {
                    true => explorer_pane::icon_svg("icons/robot.svg"),
                    false => kind_icon(&path, folder, open),
                })
                .child(cut_text(name).flex_1())
                .child(hovered)
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |this, e, window, cx| this.note_menu(&row, e, window, cx)),
                )
                .child(this.controls.mark(format!("project-file:{listed}")))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    // A lone file's row has its project's path: the file, not the fold.
                    match folder {
                        true => this.project_click(&path, false, window, cx),
                        false => this.project_file_open(&path, e.modifiers().shift, window, cx),
                    }
                }))
        })
    }

    /// An open task under what it belongs to, an agent or a project: a click goes to it.
    pub(crate) fn task_under(
        &self,
        kind: &'static str,
        id: TaskId,
        listed: usize,
        indent: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let task = self.model.tasks.get(id).expect("task listed this frame");
        let dot = div().flex_none().size(px(6.)).rounded_full();
        let dot = dot.bg(rgb(task.group().map_or(theme::MUTED, theme::task)));
        sidebar_row((kind, id as usize), self.model.list == Some(listed))
            .pl(px(indent))
            .child(dot)
            .children(crate::task_title_cells(task, self.model.briefing().names))
            .on_click(crate::open_task(id, cx))
    }

    /// The section as the state gives it: no title or path, only what each row is, the heading it is
    /// under, how many tasks are open in it and where it was drawn (`row`; null under a folded one). `todo`: how many
    /// to-dos are open. `trouble`: the notes folder
    /// or the to-do note could not be used.
    pub(crate) fn projects_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, row): (usize, projects::Row)| {
            let mut row = serde_json::json!(row);
            row["row"] = serde_json::json!(marks.get(&Mark::Project(at)).copied().map(rect));
            row
        };
        let on = self.model.projects.on;
        let rows: Vec<serde_json::Value> =
            self.model.project_rows().into_iter().enumerate().filter(|_| on).map(row).collect();
        let folded = Group::ALL.into_iter().filter(|group| self.model.projects.is_folded(*group));
        let folded: Vec<Group> = folded.collect();
        let todo = self.model.projects.todos.open();
        serde_json::json!({ "on": on, "folded": folded, "trouble": self.projects.trouble.is_some(), "todo": todo, "rows": rows })
    }
}

/// `~/notes/projects/sync`.
fn tilde(path: &str) -> String {
    ottospace_core::talk::tilde(path, Some(&config::user_home()))
}

/// A path in a hover: a long one keeps its start and its end.
fn hover_path(path: &str) -> String {
    ottospace_core::changes::short_path(&tilde(path), 100)
}

/// Whether a row unfolds, as `Model::project_unfolds`, by its counts: asked for every row each frame.
fn unfolds(row: &projects::Row) -> bool {
    !row.file || row.tasks > 0 || row.links > 0
}

/// A row's icon: a folder, open or closed, or its file's kind, as the explorer draws them.
fn kind_icon(path: &str, folder: bool, open: bool) -> gpui::Svg {
    let name = path.rsplit('/').next().unwrap_or_default();
    explorer_pane::icon_svg(explorer_pane::icon(name, folder, open, false))
}

/// Where `path` is in the notes `dir`: an idea is listed by its real path.
pub(crate) fn place(dir: &Path, path: &Path) -> Option<PathBuf> {
    let real = || path.strip_prefix(dir.canonicalize().ok()?).ok();
    path.strip_prefix(dir).ok().or_else(real).map(Path::to_path_buf)
}

/// Moves `path` of the notes `dir` into its `archives`, at the same place there (`projects/sync` →
/// `archives/projects/sync`; taken: `sync-2`). Where it is now.
fn archive(dir: &Path, path: &Path) -> std::io::Result<String> {
    use std::io::ErrorKind::{AlreadyExists, InvalidFilename, InvalidInput};
    let place = place(dir, path).ok_or(InvalidInput)?;
    let to = dir.join(ARCHIVES).join(&place);
    let name = place.file_name().and_then(|name| name.to_str()).ok_or(InvalidFilename)?;
    let (stem, end) = match path.is_dir() {
        true => (name, ""),
        false => name.rfind('.').map_or((name, ""), |dot| name.split_at(dot)),
    };
    for n in 1..100 {
        let to = if n == 1 { to.clone() } else { to.with_file_name(format!("{stem}-{n}{end}")) };
        match move_new(path, &to) {
            Err(why) if why.kind() == AlreadyExists => continue,
            moved => return moved.and_then(|()| to.to_str().map(str::to_string).ok_or(InvalidFilename.into())),
        }
    }
    Err(AlreadyExists.into())
}

/// Moves `from` to `to`, making its folder; never over one there.
fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    crate::worktree::rename_new(from, to)
}

/// Makes what the notes folder lacks: its `FOLDERS`, and itself when it is ottospace's `own`, a git
/// repository of its own then (no remote; ottospace commits nothing). A named one that is not there
/// is not made: a typo or a disk not mounted. `Err`: what is wrong, said in the section.
fn set_up(dir: &Path, own: bool) -> Result<(), String> {
    if !dir.is_dir() {
        if !own {
            return Err("notes_dir is no folder".into());
        }
        fs::create_dir_all(dir).map_err(|why| format!("notes: {why}"))?;
    }
    // Without git the notes work the same, with no history; tried again at the next start.
    if own && !dir.join(".git").exists() {
        let mut git = crate::child::git(dir);
        git.args(["init", "--quiet"]);
        let _ = crate::child::run(git, std::time::Duration::from_secs(10), 1024);
    }
    for name in FOLDERS {
        let folder = dir.join(name);
        if !folder.is_dir() {
            // A first project may have made it meanwhile.
            fs::create_dir_all(&folder).map_err(|why| format!("notes, {name}: {why}"))?;
        }
    }
    Ok(())
}

/// The projects in `dir`: each folder (its note `projects::note_of`) and each `.md` file (`any`: each file), by
/// name, past hidden names and links. At most `MAX_PROJECTS`, of the first `4 * MAX_PROJECTS`
/// entries looked at. Nothing could be listed: none.
pub fn read(dir: &Path, any: bool) -> Vec<Project> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let entries = entries.flatten().take(4 * MAX_PROJECTS);
    let projects = entries.filter_map(|entry| project(&entry.path(), any));
    projects.take(MAX_PROJECTS).collect()
}

/// The ideas' folder in the notes folder `dir`, by its real path, as a page's text is kept, and each
/// plain `.md` file with words in it. None: no folder yet.
fn ideas(dir: &Path) -> Option<projects::Ideas> {
    let dir = dir.join(projects::IDEAS).canonicalize().ok()?;
    let idea = |(name, modified): (String, u64)| {
        let path = dir.join(name);
        // Its start alone: a long page keeps its row.
        let mut text = Vec::new();
        crate::collect::open_plain(&path)?.0.take(MAX_NOTE_BYTES).read_to_end(&mut text).ok()?;
        let title = projects::idea_title(&String::from_utf8_lossy(&text))?;
        let path = path.to_str()?.to_string();
        Some(Project { note: Some(path.clone()), path, title, modified, front: Front::default() })
    };
    let ideas = markdown_in(&dir, 4 * MAX_PROJECTS).into_iter().filter_map(idea).take(MAX_PROJECTS).collect();
    Some((dir.to_str()?.to_string(), ideas))
}

/// Today's to-do note, by its real path, and its items.
fn todos_today() -> Result<(String, Vec<Todo>), String> {
    let (dir, _) = config::notes_dir().ok_or("there is no notes folder")?;
    todos(&dir, &config::todo_note(crate::local_days(now_ms()))?)
}

/// `change` made in the to-do note `note`, its folder made for a first item: what takes an item added back.
/// `Err`: why not, no path in it.
fn todo_written(note: &str, change: &todo::Change) -> Result<Option<todo::Change>, String> {
    let folder = Path::new(note).parent().unwrap_or(Path::new("/"));
    if matches!(change, todo::Change::Add { .. }) {
        fs::create_dir_all(folder).map_err(|why| why.kind().to_string())?;
    }
    let (adds, mut undo) = (matches!(change, todo::Change::Add { .. }), None);
    let made = |text: &str| {
        let now = change.apply(text)?;
        undo = adds.then(|| todo::added(text, &now)).flatten();
        Ok(now)
    };
    // Its real path when it was read: no link put there since is followed.
    match folder.canonicalize() {
        Ok(real) if real == folder => crate::editing::note_change(note, made).map(|()| undo),
        Ok(_) => Err("its folder moved".into()),
        Err(why) => Err(why.kind().to_string()),
    }
}

/// The to-do note `name` of the notes folder `dir`, by its real path, and its items; none before the first is
/// added. `Err`: it is not a plain file in the notes.
fn todos(dir: &Path, name: &str) -> Result<(String, Vec<Todo>), String> {
    let outside = || "todo_note is a link, a folder or outside your notes".to_string();
    let (path, real) = (dir.join(name), dir.canonicalize().map_err(|why| why.kind().to_string())?);
    // The folder nearest it that is there: a link out of the notes is not followed.
    let there = path.ancestors().skip(1).find_map(|at| Some((at, at.canonicalize().ok()?)));
    let (at, folder) = there.filter(|(_, folder)| folder.starts_with(&real)).ok_or_else(outside)?;
    let note = folder.join(path.strip_prefix(at).map_err(|_| outside())?);
    let (note, text) = match fs::symlink_metadata(&note) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => (note, String::new()),
        Ok(meta) if meta.is_file() => {
            // Whole or not at all: an item past a cut would be added to and never shown.
            let text = crate::collect::read_plain(&note, MAX_NOTE_BYTES);
            let text = text.and_then(|text| String::from_utf8(text).ok());
            // By its name on disk, as an open page's.
            (note.canonicalize().unwrap_or(note), text.ok_or("your to-do note is over 256 KB, or no text")?)
        }
        _ => return Err(outside()),
    };
    Ok((note.to_str().ok_or_else(outside)?.to_string(), todo::read(&text)))
}

/// An empty file for an idea made at `at` (ms), never over one there: `raw/ideas/2026-12-24-1432.md`,
/// then `-2`. Its real path, and its stamp.
fn new_page(dir: &Path, at: u64, offset: i64) -> std::io::Result<(String, ottospace_core::caret::Stamp)> {
    let dir = dir.join(projects::IDEAS);
    fs::create_dir_all(&dir)?;
    let dir = dir.canonicalize()?;
    for name in ottospace_core::listen::file::dated(at, offset, "").take(100) {
        let path = dir.join(name);
        match fs::File::create_new(&path) {
            Ok(file) => {
                let path = path.to_str().ok_or(std::io::ErrorKind::InvalidFilename)?.to_string();
                return Ok((path, crate::editing::stamp_of(&file.metadata()?)));
            }
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// A project's (an `area`'s) folder made in the notes `dir`, and its `README.md` titled `title`: as the section
/// reads it, its note by its real path; and the note's stamp. Never over one of that `name`, a project's or
/// an area's, listed yet or not. `own`: the notes may not be set up yet.
fn new_project(
    dir: &Path,
    own: bool,
    area: bool,
    name: &str,
    title: &str,
) -> std::io::Result<(Project, ottospace_core::caret::Stamp)> {
    if name_taken(dir, name) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let kind = dir.join(if area { "areas" } else { "projects" });
    if own {
        fs::create_dir_all(&kind)?;
    }
    let path = kind.join(name);
    fs::create_dir(&path)?;
    let note = path.join("README.md");
    let made = || {
        fs::write(&note, projects::first_note(title))?;
        let meta = fs::metadata(&note)?;
        let text = |path: &Path| path.to_str().map(str::to_string).ok_or(std::io::ErrorKind::InvalidFilename);
        let (path, note) = (text(&path)?, text(&note.canonicalize()?)?);
        let project =
            Project { path, title: title.to_string(), note: Some(note), modified: ms(&meta), front: Front::default() };
        Ok((project, crate::editing::stamp_of(&meta)))
    };
    // Half made (a full disk): nothing left to be in the way of the next try.
    made().inspect_err(|_| {
        let _ = fs::remove_file(&note);
        let _ = fs::remove_dir(&path);
    })
}

/// The idea at `idea` moved to be the note of a new project of the notes `dir`, `name` or the first of `-2`, `-3`…
/// that is free: the project, its note's real path, text and stamp. `held`: unsaved words are kept for that path.
fn promote(
    dir: &Path,
    idea: &Path,
    name: &str,
    held: impl Fn(&str) -> bool,
) -> std::io::Result<(Project, String, String, ottospace_core::caret::Stamp)> {
    use std::io::ErrorKind::{AlreadyExists, InvalidFilename};
    let (text, stamp) = page_at(idea)?;
    let projects = dir.join("projects");
    fs::create_dir_all(&projects)?;
    let real = projects.canonicalize()?;
    let of = |path: &Path| path.to_str().map(str::to_string).ok_or(InvalidFilename);
    for name in (1..100).map(|n| if n == 1 { name.to_string() } else { format!("{name}-{n}") }) {
        let (path, note) = (of(&projects.join(&name))?, of(&real.join(&name).join("README.md"))?);
        if name_taken(dir, &name) || held(&note) {
            continue;
        }
        let title = projects::idea_title(&text).unwrap_or(name);
        // The last that can fail: until then it is an idea.
        move_new(idea, Path::new(&note)).inspect_err(|_| {
            let _ = fs::remove_dir(&path);
        })?;
        let project = Project { path, title, note: Some(note.clone()), modified: now_ms(), front: Front::default() };
        return Ok((project, note, text, stamp));
    }
    Err(AlreadyExists.into())
}

/// A project or an area of the notes `dir` is named `name`, listed yet or not.
fn name_taken(dir: &Path, name: &str) -> bool {
    let named = |kind: &str| [name.to_string(), format!("{name}.md")].map(|name| dir.join(kind).join(name));
    ["projects", "areas"].into_iter().flat_map(named).any(|path| fs::symlink_metadata(path).is_ok())
}

/// The text of the page `file`, and its stamp.
fn page_at(file: &Path) -> std::io::Result<(String, ottospace_core::caret::Stamp)> {
    let text = fs::read_to_string(file)?;
    Ok((text, crate::editing::stamp_of(&fs::metadata(file)?)))
}

/// `file` removed if it has no words. Moved aside first and looked at there, so words another program
/// just wrote are put back, not lost.
pub(crate) fn drop_empty(file: &Path) {
    let blank = |file: &Path| crate::collect::read_plain(file, 1024).is_some_and(|text| text.trim_ascii().is_empty());
    let aside = file.with_extension(format!("md.ottospace-{}", std::process::id()));
    if blank(file) && !aside.exists() && fs::rename(file, &aside).is_ok() {
        let _ = if blank(&aside) { fs::remove_file(&aside) } else { fs::rename(&aside, file) };
    }
}

/// One entry of the folder as a project, if it is one: a file only if it is Markdown, or `any`.
fn project(path: &Path, any: bool) -> Option<Project> {
    let name = path.file_name()?.to_str()?.to_string();
    let meta = fs::symlink_metadata(path).ok()?;
    if name.starts_with('.') || meta.file_type().is_symlink() {
        return None;
    }
    let (note, modified, titled) = if meta.is_dir() {
        let files = markdown_in(path, MAX_ENTRIES);
        let at = projects::note_of(&files);
        let titled = at.is_some_and(|at| projects::titles_folder(&files[at].0));
        let note = at.map(|at| path.join(&files[at].0));
        (note, changed_in(path).max(ms(&meta)), titled)
    } else if meta.is_file()
        && (projects::md_stem(&name).is_some() || (any && ottospace_core::explorer::listable(&name)))
    {
        (Some(path.to_path_buf()), ms(&meta), true)
    } else {
        return None;
    };
    let page = note.as_deref().filter(|note| note.to_str().and_then(projects::md_stem).is_some());
    // Its start alone: a long log keeps its title and front matter.
    let text = page.and_then(|note| {
        let mut text = Vec::new();
        crate::collect::open_plain(note)?.0.take(MAX_NOTE_BYTES).read_to_end(&mut text).ok()?;
        Some(String::from_utf8_lossy(&text).into_owned())
    });
    let stem = projects::md_stem(&name).filter(|_| !meta.is_dir()).unwrap_or(&name);
    // A resource's is its own: it says nothing of a project.
    let front = text.as_deref().filter(|_| !any).map(note_front::read).unwrap_or_default();
    let front = note.as_deref().and_then(Path::parent).map_or(Front::default(), |dir| placed(front, dir));
    Some(Project {
        front,
        path: path.to_string_lossy().into_owned(),
        title: projects::title_of(text.as_deref().filter(|_| titled), stem),
        note: note.map(|note| note.to_string_lossy().into_owned()),
        modified,
    })
}

/// `front`, each of its links looked for: `~/code/app`, or a path from the note's folder `dir`.
fn placed(mut front: Front, dir: &Path) -> Front {
    for link in front.links.iter_mut().filter(|link| link.place == To::Gone) {
        let path = dir.join(ottospace_core::settings::expand_home(&link.text, &config::user_home()));
        // Its real path, as Repos and a viewer know it.
        let Ok(path) = path.canonicalize() else { continue };
        let Some(text) = path.to_str().map(str::to_string) else { continue };
        link.place = match path.is_dir() {
            true => To::Folder(text),
            false => To::File(text),
        };
    }
    front
}

/// What the folder `dir` holds, past links and hidden names: the first `4 * MAX_FILES` of them.
fn files_in(dir: &Path) -> Vec<File> {
    let real = fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir());
    let Some(entries) = real.then(|| fs::read_dir(dir).ok()).flatten() else { return Vec::new() };
    let file = |entry: fs::DirEntry| {
        let (name, kind) = (entry.file_name().into_string().ok()?, entry.file_type().ok()?);
        let listed = !name.starts_with('.') && (kind.is_dir() || kind.is_file());
        listed.then_some(File { name, folder: kind.is_dir() })
    };
    entries.flatten().filter_map(file).take(4 * projects::MAX_FILES).collect()
}

/// A folder's plain `.md` files (no link, no hidden name), by name and when each changed: of
/// its first `most` entries.
fn markdown_in(dir: &Path, most: usize) -> Vec<(String, u64)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let file = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        let meta = fs::symlink_metadata(entry.path()).ok()?;
        let plain = meta.is_file() && !name.starts_with('.') && projects::md_stem(&name).is_some();
        plain.then(|| (name, ms(&meta)))
    };
    entries.flatten().take(most).filter_map(file).collect()
}

/// When anything in the folder last changed, e.g. a log beside an old README or an agent's page in `ai/`: of its
/// first `MAX_ENTRIES` entries, the nearest its top first. Links and hidden names are left out.
fn changed_in(dir: &Path) -> u64 {
    let (mut dirs, mut left, mut last) = (VecDeque::from([dir.to_path_buf()]), MAX_ENTRIES, 0);
    while let Some(dir) = dirs.pop_front() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten().take(left) {
            left -= 1;
            let Ok(meta) = fs::symlink_metadata(entry.path()) else { continue };
            if meta.is_symlink() || entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            last = last.max(ms(&meta));
            if meta.is_dir() {
                dirs.push_back(entry.path());
            }
        }
    }
    last
}

/// When it last changed, ms since 1970 (0 if unknown).
fn ms(meta: &fs::Metadata) -> u64 {
    let since = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |since| since.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_folder_lists_its_folders_and_markdown_files_past_links_and_hidden_names() {
        let scratch = Scratch::dir(&format!("ottospace-projects-read-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        fs::create_dir_all(dir.join("offline-sync")).unwrap();
        fs::write(dir.join("offline-sync/README.md"), "---\nk: v\n---\n# Offline sync\n").unwrap();
        fs::write(dir.join("offline-sync/spike.md"), "# Not the note").unwrap();
        // A file in a folder of it changed last (2040): the project was.
        let last = UNIX_EPOCH + std::time::Duration::from_secs(2_208_988_800);
        fs::create_dir_all(dir.join("offline-sync/ai")).unwrap();
        let summary = fs::File::create(dir.join("offline-sync/ai/summary.txt")).unwrap();
        summary.set_modified(last).unwrap();
        fs::create_dir_all(dir.join("hiring-loop")).unwrap();
        fs::write(dir.join("launch-docs.md"), "notes, no heading").unwrap();
        fs::write(dir.join("mock.png"), "").unwrap();
        fs::create_dir_all(dir.join(".hidden")).unwrap();
        // A link out of the folder, to a folder and to a note, is never followed.
        let outside = Scratch::dir(&format!("ottospace-projects-outside-{}", std::process::id()));
        fs::write(outside.as_ref().join("secret.md"), "# Elsewhere").unwrap();
        std::os::unix::fs::symlink(outside.as_ref(), dir.join("linked")).unwrap();
        std::os::unix::fs::symlink(outside.as_ref().join("secret.md"), dir.join("hiring-loop/README.md")).unwrap();
        let mut listed = read(dir, false);
        listed.sort_by(|a, b| a.path.cmp(&b.path));
        let titles: Vec<&str> = listed.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["hiring-loop", "launch-docs", "Offline sync"]);
        assert_eq!(listed[0].note, None);
        assert_eq!(listed[1].note.as_deref(), Some(listed[1].path.as_str()));
        assert!(listed[2].note.as_deref().is_some_and(|note| note.ends_with("offline-sync/README.md")));
        assert!(listed.iter().all(|p| p.modified > 0));
        assert_eq!(listed[2].modified, 2_208_988_800_000);
        assert_eq!(read(&dir.join("none"), false), []);
        // Its newest note is no title of a folder with no README, which goes by its whole name.
        fs::create_dir_all(dir.join("release.md")).unwrap();
        fs::write(dir.join("release.md/log.md"), "# Latest log").unwrap();
        let release = project(&dir.join("release.md"), false).unwrap();
        assert!(release.title == "release.md" && release.note.is_some_and(|note| note.ends_with("log.md")));
        fs::remove_dir_all(dir.join("release.md")).unwrap();
        // A resource may be any file: titled by its name.
        let any = read(dir, true);
        assert!(any.iter().any(|p| p.title == "mock.png" && p.alone()) && any.len() == 4);
    }

    #[test]
    fn a_new_project_is_a_folder_with_its_note_and_never_over_one_there() {
        let scratch = Scratch::dir(&format!("ottospace-new-project-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        let make = |own, area, name: &str| new_project(dir, own, area, name, "Offline sync!");
        // A named notes folder with no `projects` is not made up; ottospace's own may not be set up yet.
        assert!(make(false, false, "offline-sync").is_err());
        let (made, stamp) = make(true, false, "offline-sync").unwrap();
        let note = dir.join("projects/offline-sync/README.md");
        assert_eq!(fs::read_to_string(&note).unwrap(), "# Offline sync!\n\n");
        // As the next read lists it.
        let read = read(&dir.join("projects"), false);
        assert_eq!((read.len(), &read[0].path, &read[0].title), (1, &made.path, &made.title));
        assert!(stamp.is_some() && made.note.is_some_and(|note| note.ends_with("offline-sync/README.md")));
        // One there, not listed yet, is refused and left as it is; so is an area of a project's name.
        fs::write(&note, "mine").unwrap();
        fs::write(dir.join("projects/lone.md"), "").unwrap();
        for (area, name) in [(false, "offline-sync"), (true, "offline-sync"), (true, "lone")] {
            assert_eq!(make(true, area, name).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read_to_string(&note).unwrap(), "mine");
    }

    #[test]
    fn the_notes_folder_gets_what_it_lacks_and_a_named_one_not_there_is_not_made() {
        let scratch = Scratch::dir(&format!("ottospace-notes-set-up-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        // Ours: made whole, a repository.
        let own = dir.join("own/notes");
        set_up(&own, true).unwrap();
        assert!(FOLDERS.iter().all(|name| own.join(name).is_dir()) && own.join(".git").exists());
        // Named: only the folders it lacks, what it holds left alone; no repository made of it.
        let named = dir.join("named");
        fs::create_dir_all(named.join("projects/atlas")).unwrap();
        set_up(&named, false).unwrap();
        assert!(FOLDERS.iter().all(|name| named.join(name).is_dir()) && named.join("projects/atlas").is_dir());
        assert!(!named.join(".git").exists());
        // Not there, or a file where a folder must be: said, nothing made.
        assert!(set_up(&dir.join("typo"), false).is_err() && !dir.join("typo").exists());
        fs::create_dir(dir.join("odd")).unwrap();
        fs::write(dir.join("odd/areas"), "").unwrap();
        assert!(set_up(&dir.join("odd"), false).is_err_and(|why| why.contains("areas")));
    }

    #[test]
    fn a_to_do_note_is_read_inside_the_notes_alone() {
        use crate::editing::note_change;
        let scratch = Scratch::dir(&format!("ottospace-todo-{}", std::process::id()));
        let dir = &scratch.as_ref().join("notes");
        fs::create_dir_all(dir).unwrap();
        let real = dir.canonicalize().unwrap();
        let path = |name: &str| real.join(name).to_str().unwrap().to_string();
        // Not there yet, nor its folder: where it will be.
        assert_eq!(todos(dir, "weekly/a.md"), Ok((path("weekly/a.md"), vec![])));
        assert!(!dir.join("weekly").exists());
        fs::write(dir.join("todo.md"), "- [ ] one\n- [x] two\n").unwrap();
        let (note, listed) = todos(dir, "todo.md").unwrap();
        assert_eq!((note.clone(), listed.len()), (path("todo.md"), 2));
        let tick = todo::Change::Tick { line: 0, words: "one".into(), alike: vec![0], done: true };
        assert_eq!(note_change(&note, |text| tick.apply(text)), Ok(()));
        assert_eq!(fs::read_to_string(&note).unwrap(), "- [x] one\n- [x] two\n");
        // A link, a folder, or a folder that links out of the notes.
        let away = scratch.as_ref().join("away");
        fs::create_dir_all(&away).unwrap();
        fs::write(away.join("a.md"), "- [ ] theirs\n").unwrap();
        std::os::unix::fs::symlink(&away, dir.join("out")).unwrap();
        std::os::unix::fs::symlink(away.join("a.md"), dir.join("link.md")).unwrap();
        fs::create_dir_all(dir.join("folder.md")).unwrap();
        for name in ["out/a.md", "out/new.md", "link.md", "folder.md"] {
            assert!(todos(dir, name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_key_is_set_in_a_note_and_a_folder_without_one_gets_it() {
        use crate::editing::note_set;
        use ottospace_core::note_front::Set;
        let scratch = Scratch::dir(&format!("ottospace-note-set-{}", std::process::id()));
        let note = scratch.as_ref().join("README.md");
        let path = note.to_str().unwrap();
        assert_eq!(note_set(path, &Set::Priority(None)), Ok(()));
        assert!(!note.exists(), "nothing to say makes no note");
        assert_eq!(note_set(path, &Set::Priority(Some(1))), Ok(()));
        assert_eq!(fs::read_to_string(&note).unwrap(), "---\npriority: 1\n---\n");
        // One only its writer knows how to change is left as it is.
        let odd = "---\nlinks: [~/a,\n  ~/b]\n---\n";
        fs::write(&note, odd).unwrap();
        assert!(note_set(path, &Set::Link("~/c".into())).is_err());
        assert_eq!(fs::read_to_string(&note).unwrap(), odd);
        // Nor what a link names, listed nowhere.
        let (away, link) = (scratch.as_ref().join("away.md"), scratch.as_ref().join("link.md"));
        fs::write(&away, "# Away\n").unwrap();
        std::os::unix::fs::symlink(&away, &link).unwrap();
        assert!(note_set(link.to_str().unwrap(), &Set::Priority(Some(1))).is_err());
        assert_eq!(fs::read_to_string(&away).unwrap(), "# Away\n");
    }

    #[test]
    fn a_projects_links_are_looked_for_from_its_note() {
        let scratch = Scratch::dir(&format!("ottospace-links-{}", std::process::id()));
        // As the notes folder is given: no link in its own path.
        let dir = scratch.as_ref().canonicalize().unwrap();
        for folder in ["projects/app", "resources", "code"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("resources/spec.md"), "# Spec\n").unwrap();
        let code = dir.join("code").to_str().unwrap().to_string();
        let links =
            format!("links:\n  - {code}/\n  - ../../resources/spec.md\n  - https://example.com/a\n  - ~/not-there\n");
        fs::write(dir.join("projects/app/README.md"), format!("---\npriority: 2\n{links}---\n# App\n")).unwrap();
        let app = read(&dir.join("projects"), false).remove(0);
        assert_eq!((app.title.as_str(), app.front.priority), ("App", Some(2)));
        let spec = dir.join("resources/spec.md").to_str().unwrap().to_string();
        let places: Vec<To> = app.front.links.into_iter().map(|link| link.place).collect();
        assert_eq!(places, [To::Folder(code), To::File(spec), To::Web("https://example.com/a".into()), To::Gone]);
        // A resource says nothing of a project.
        assert_eq!(read(&dir.join("projects"), true).remove(0).front, Front::default());
    }

    #[test]
    fn an_archived_one_keeps_its_place_and_never_lands_on_another() {
        let scratch = Scratch::dir(&format!("ottospace-archive-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        for folder in ["projects/sync/mocks", "archives/projects/sync"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("projects/sync/plan.md"), "a").unwrap();
        let file = dir.join("projects/sync/plan.md");
        assert_eq!(archive(dir, &file).unwrap(), dir.join("archives/projects/sync/plan.md").to_str().unwrap());
        // Another of its name there: beside it.
        fs::write(&file, "b").unwrap();
        let second = archive(dir, &file).unwrap();
        assert!(second.ends_with("archives/projects/sync/plan-2.md"), "{second}");
        let folder = archive(dir, &dir.join("projects/sync")).unwrap();
        assert!(folder.ends_with("archives/projects/sync-2") && Path::new(&folder).join("mocks").is_dir());
        // Back, but not over a new one; nothing outside the notes moves.
        let back = dir.join("projects/sync");
        fs::create_dir(&back).unwrap();
        assert!(move_new(Path::new(&folder), &back).is_err() && Path::new(&folder).is_dir());
        fs::remove_dir(&back).unwrap();
        move_new(Path::new(&folder), &back).unwrap();
        assert!(back.join("mocks").is_dir());
        assert!(archive(dir, Path::new("/etc/hosts")).is_err());
    }

    #[test]
    fn an_idea_becomes_a_projects_note_and_never_lands_on_another() {
        let scratch = Scratch::dir(&format!("ottospace-promote-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        fs::create_dir_all(dir.join("raw/ideas")).unwrap();
        fs::create_dir_all(dir.join("areas/health")).unwrap();
        fs::create_dir_all(dir.join("projects")).unwrap();
        let idea = dir.join("raw/ideas/a.md");
        fs::write(&idea, "Less bar\nmore").unwrap();
        // An area has the name, a link the next, words not saved the third.
        std::os::unix::fs::symlink("/nowhere", dir.join("projects/health-2")).unwrap();
        let held = |note: &str| note.ends_with("projects/health-3/README.md");
        let (project, note, text, stamp) = promote(dir, &idea, "health", held).unwrap();
        assert_eq!((project.title.as_str(), text.as_str()), ("Less bar", "Less bar\nmore"));
        assert!(!idea.exists() && note.ends_with("projects/health-4/README.md"));
        assert_eq!(page_at(Path::new(&note)).unwrap(), (text, stamp), "the stamp moves with it");
        // One that is no text stays an idea, with no folder made for it.
        fs::write(&idea, [0xff, 0xfe]).unwrap();
        assert!(promote(dir, &idea, "odd", |_| false).is_err() && idea.is_file() && !dir.join("projects/odd").exists());
    }

    #[test]
    fn an_idea_gets_a_page_of_its_own_and_is_listed_once_it_has_words() {
        let scratch = Scratch::dir(&format!("ottospace-ideas-{}", std::process::id()));
        let dir: &Path = scratch.as_ref();
        assert_eq!(ideas(dir), None, "no folder yet");
        // 14:32 in a zone 8 h behind.
        let page = || new_page(dir, 1_798_151_523_000, -8 * 3600).unwrap();
        let ((first, stamp), (second, _)) = (page(), page());
        assert!(first.ends_with("/raw/ideas/2026-12-24-1432.md") && second.ends_with("/2026-12-24-1432-2.md"));
        assert!(stamp.is_some_and(|[_, size, _]| size == 0));
        let (at, none) = ideas(dir).unwrap();
        assert!(first.starts_with(&at) && none.is_empty(), "no words yet");
        fs::write(&first, "\n# A quieter city\nfewer beams").unwrap();
        let listed = ideas(dir).unwrap().1;
        assert_eq!((listed.len(), listed[0].title.as_str(), &listed[0].path), (1, "A quieter city", &first));
        // A long page keeps its row.
        fs::write(&first, format!("A quieter city\n{}", "x".repeat(MAX_NOTE_BYTES as usize))).unwrap();
        assert_eq!(ideas(dir).unwrap().1[0].title, "A quieter city");
        // Only one with no words goes.
        fs::write(&second, "\n").unwrap();
        [&first, &second].iter().for_each(|path| drop_empty(Path::new(path)));
        assert!(Path::new(&first).exists() && !Path::new(&second).exists());
    }
}
