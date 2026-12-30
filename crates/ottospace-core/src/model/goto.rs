//! Go to (⌘P) in the model: the places listed, and what a choice, ⌘P again, Tab, `/` and Back do. Every
//! choice goes as its section's own row does (`ListChoose`). Design: `crate::goto`.

use std::cmp::Reverse;

use super::{Action, Effect, Kind, MAX_FILTER, Model, Owner, TaskPlace, short};
use crate::edit::Field;
use crate::goto::{Drill, Files, GoTo, Place, PlaceRow, Said, What};
use crate::layout::Axis;
use crate::repos::name_of;
use crate::sessions::Found;
use crate::talk::Subject;
use crate::tasks::{Group, Heading, Made, State, Task, TaskId};

/// Why a place's folder has no files listed: git runs only where the Repos section lists a checkout.
pub const NOT_LISTED: &str = "not a checkout listed in Repos";
/// Why a client's `GoToFiles` is refused: only the shell's own read fills the list.
pub const SHELLS_READ: &str = "only the shell lists a folder's files";
/// Why a listed checkout has no files listed: git failed or took too long.
pub const NOT_READ: &str = "git could not list its files";

/// What a pane shows, in words go-to finds its task by. None: nothing of its own.
fn pane_words(kind: &Kind) -> Option<String> {
    match kind {
        Kind::Web { url, .. } => Some(url.clone()),
        Kind::File { path } => Some(path.clone()),
        Kind::App { name, title, .. } => Some(format!("{name} {title}")),
        _ => None,
    }
}

impl Model {
    /// The tasks not done and the open workspaces, most recently selected first (`last_spaces`),
    /// then by when each last did something; each listed checkout; then the tasks done or
    /// dismissed, the last first. The one on show last.
    pub(crate) fn goto_places(&self) -> GoTo {
        let home = self.home.as_deref();
        let current = self.tabs[self.active].space.clone();
        let panes = self.tab_panes();
        let open = |of: &Owner| -> Vec<Said> {
            let tabs = self.tabs.iter().zip(&panes).filter(|(tab, _)| tab.space == *of);
            let shown = tabs.flat_map(|(_, panes)| panes).filter_map(|id| pane_words(&self.pane(*id)?.kind));
            shown.map(|words| Said::new(What::Open, &words)).collect()
        };
        let mut rows: Vec<(PlaceRow, Option<Owner>)> = Vec::new();
        // Snoozed, its heading is Later while its mark says it runs: found by both.
        let undone = self.task_places().into_iter().filter(|place| place.task.undone()).map(|place| {
            let TaskPlace { heading, group, task } = place;
            (task, group, format!("{} {}", heading.title(), Heading::from(group).title()))
        });
        // Cleaned: in no list.
        let past = self.tasks.list.iter().filter(|task| !task.undone() && task.state != State::Cleaned);
        let past = past.map(|task| {
            let done = task.state == State::Done;
            (task, Group::Done, if done { "Done" } else { "Dismissed" }.to_string())
        });
        let read = self.prs_by_number();
        for (task, group, state) in undone.chain(past) {
            let of = self.task_space(task.id);
            let mut said = vec![Said::new(What::State, &state)];
            said.extend(task.project.iter().map(|project| Said::new(What::Project, &format!("#{project}"))));
            let folder = self.place_folder(&Place::Task(task.id));
            let (detail, branch) = match self.gone_tree(task) {
                // Still found, and told apart, by it.
                Some(made) => (format!("{} · {}", name_of(&made.repo), name_of(&made.path)), Some(made.branch.clone())),
                None => self.goto_where(folder.as_deref().or(task.dir().map(String::as_str))),
            };
            said.extend(branch.map(|branch| Said::new(What::Branch, &branch)));
            said.extend(folder.as_deref().map(|folder| Said::new(What::Folder, &name_of(folder))));
            said.extend(open(&of));
            let name = task.shown_name(self.briefing.names).to_string();
            let line = task.line.as_deref().unwrap_or(&task.title);
            said.push(Said::new(What::Prompt, &format!("{line} {}", task.body.as_deref().unwrap_or_default())));
            let at = [task.created, task.started_at, task.ended_at, task.finished_at].into_iter().flatten().max();
            let (place, state) = (Place::Task(task.id), Some(group));
            let prs = self.said_prs(task, &read);
            rows.push((PlaceRow { place, name, detail, folder, current: false, state, at, said, prs }, Some(of)));
        }
        let plain = |place, name, detail, folder, said| PlaceRow {
            place,
            name,
            detail,
            folder,
            current: false,
            state: None,
            at: None,
            said,
            prs: Vec::new(),
        };
        for book in self.workbooks.listed() {
            let of = self.workbooks.space_of(&Owner::Workbook { id: book.id });
            if !self.spaces.iter().any(|space| space.of == of) {
                continue;
            }
            let detail = book.worktree.as_deref().map(|folder| short(home, folder)).unwrap_or_default();
            let row = plain(Place::Workspace(book.id), book.name.clone(), detail, book.worktree.clone(), open(&of));
            rows.push((row, Some(of)));
        }
        for repo in &self.repos {
            for checkout in repo.checkouts() {
                let at = if checkout.default { short(home, &repo.path) } else { repo.name.clone() };
                let detail = format!("{at} · {}", checkout.branch);
                let of = self.repo_space(&checkout.path, true).map(|(of, _)| of);
                let (place, folder) = (Place::Checkout(checkout.path.clone()), Some(checkout.path));
                rows.push((plain(place, checkout.label, detail, folder, Vec::new()), of));
            }
        }
        for (row, of) in &mut rows {
            // Of the tasks that share a space, the one in front.
            let front = !matches!(row.place, Place::Task(_)) || self.front(&current) == row.id();
            row.current = of.as_ref() == Some(&current) && front;
        }
        let picked = |of: &Option<Owner>| of.as_ref().map_or(0, |of| self.picked(of));
        // The others of the space on show: right behind the space before it.
        let others = rows.iter().filter(|(row, of)| of.as_ref() != Some(&current) && !row.past());
        let before = others.map(|(_, of)| picked(of)).max();
        rows.sort_by_cached_key(|(row, of)| {
            if row.past() {
                return (row.current, 2, Reverse(0), false, Reverse(row.at));
            }
            let beside = !row.current && of.as_ref() == Some(&current);
            let picked = if beside { before.unwrap_or(0) } else { picked(of) };
            let behind = beside || row.id().is_some_and(|id| of.as_ref().and_then(|of| self.front(of)) != Some(id));
            let kind = u8::from(matches!(row.place, Place::Checkout(_)));
            (row.current, kind, Reverse(picked), behind, Reverse(row.at))
        });
        let places = rows.into_iter().map(|(row, _)| row).collect();
        GoTo { places, recent: self.recent_files.clone(), ..GoTo::default() }
    }

    /// Where a task works, as its row says it: its repository, then its worktree; and that one's branch.
    /// A folder no repository lists: its own name.
    fn goto_where(&self, folder: Option<&str>) -> (String, Option<String>) {
        let Some(folder) = folder else { return Default::default() };
        for repo in &self.repos {
            if let Some(checkout) = repo.checkouts().into_iter().find(|checkout| checkout.path == folder) {
                // Not `main`: every task in a repository's own folder has it.
                let branch = Some(checkout.branch).filter(|branch| !matches!(branch.as_str(), "main" | "master"));
                let own = checkout.default;
                return (if own { repo.name.clone() } else { format!("{} · {}", repo.name, checkout.label) }, branch);
            }
        }
        (name_of(folder), None)
    }

    /// The worktree made for `task`, once it is gone: removed by its Done, or outside ottospace.
    fn gone_tree<'a>(&self, task: &'a Task) -> Option<&'a Made> {
        let elsewhere = task.worktree.as_deref().is_some_and(|path| self.repo_listed(path));
        task.made.as_ref().filter(|made| !elsewhere && (made.removed || self.unlisted_tree(made)))
    }

    /// The folder a place's files come from now: a workspace's default, a checkout, a task's checkout.
    fn place_folder(&self, place: &Place) -> Option<String> {
        match place {
            Place::Workspace(id) => self.workbooks.get(*id).and_then(|book| book.worktree.clone()),
            Place::Checkout(path) => Some(path.clone()),
            // Its worktree removed, its repository's own files are not its.
            Place::Task(id) => {
                let task = self.tasks.get(*id)?;
                self.task_checkout(task).filter(|_| self.gone_tree(task).is_none()).map(String::from)
            }
        }
    }

    /// Whether a place is still there to go to.
    pub(crate) fn place_exists(&self, place: &Place) -> bool {
        match place {
            Place::Workspace(id) => self.workbooks.listed().any(|book| book.id == *id),
            Place::Checkout(path) => self.repo_listed(path),
            Place::Task(id) => self.tasks.get(*id).is_some(),
        }
    }

    /// The session of a task done or dismissed, as ↵ looks at it: read-only, from its file, the
    /// task left as it is. None: it has none that can be read here, or its agent runs (one stopping does not).
    pub fn past_session(&self, id: TaskId) -> Option<Found> {
        let task = self.tasks.get(id).filter(|task| !task.undone() && task.machine.is_none())?;
        let of = Subject::Task(id);
        let still = self.history.on && (!self.agent_runs(&of) || self.is_ending(&of));
        let link = task.session.as_ref().filter(|_| still)?;
        let known = self.facts(&link.runner, &link.id).flatten().or_else(|| self.history.find(&link.runner, &link.id));
        // Else where its agent was started; its worktree may be gone, its file is not.
        let made = task.made.as_ref().map(|made| &made.path);
        let cwd = known.map(|found| &found.cwd).or(made).or(task.dir()).or(self.home.as_ref())?;
        Some(Found {
            runner: link.runner.clone(),
            id: link.id.clone(),
            cwd: cwd.clone(),
            started: task.started_at,
            last_activity: task.ended_at.max(task.finished_at),
            title: Some(task.shown_name(self.briefing.names).to_string()),
            ..Found::default()
        })
    }

    /// The user goes on with task `id`, done or dismissed. One done is started by `revive`, its
    /// worktree back first; one only dismissed starts here, if it has a session.
    pub(super) fn take_up(&mut self, id: TaskId, effects: &mut Vec<Effect>) {
        let start = self.tasks.get(id).is_some_and(|task| task.state != State::Done && task.session.is_some());
        self.talk_to(Subject::Task(id), start, effects);
    }

    /// Task `id` is taken up again: a space its look opened, with nothing else in it, leaves the row.
    pub(super) fn leave_look(&mut self, id: TaskId) {
        let Some(link) = self.tasks.get(id).and_then(|task| task.session.clone()) else { return };
        let of = Owner::Session { runner: link.runner, id: link.id };
        let tabs = self.tabs.iter().zip(self.tab_panes()).filter(|(tab, _)| tab.space == of);
        let kinds = tabs.flat_map(|(_, panes)| panes).filter_map(|id| self.pane(id).map(|pane| &pane.kind));
        let bare = kinds.into_iter().all(|kind| matches!(kind, Kind::Empty | Kind::Conversation { .. }));
        if let Some(space) = self.spaces.iter_mut().find(|space| bare && space.of == of) {
            space.hidden = true;
        }
    }

    /// The task done or dismissed whose session `subject` is, while it is looked at read-only.
    pub fn looked_task(&self, subject: &Subject) -> Option<TaskId> {
        let Subject::Session { runner, id } = subject else { return None };
        let task = self.tasks.adopter(runner, id).filter(|task| !task.undone())?;
        self.history_inspects(subject).then_some(task.id)
    }

    /// Goes to `place` as its section's row does: a workspace opens, a checkout's row is
    /// clicked, a task's conversation opens (done or dismissed: looked at alone).
    fn goto_go(&mut self, place: Place, effects: &mut Vec<Effect>) {
        match place {
            Place::Workspace(id) => self.workbook_open(id, effects),
            Place::Checkout(path) => self.act(Action::RepoClick { path, axis: Axis::Right }, effects),
            Place::Task(id) => match self.past_session(id) {
                Some(found) => {
                    let (runner, id) = (found.runner.clone(), found.id.clone());
                    self.history.looked = Some(found);
                    self.act(Action::HistoryOpen { runner, id }, effects);
                }
                None => self.talk_to(Subject::Task(id), false, effects),
            },
        }
    }

    /// ⌘P while go-to is open: the files of the checkout on show; on files already, or with no
    /// such checkout, it closes.
    pub(crate) fn goto_again(&mut self, effects: &mut Vec<Effect>) {
        let Some(palette) = &self.palette else { return };
        let files = palette.goto.as_ref().is_some_and(|goto| goto.drill.is_some());
        let back = (palette.query.text().to_string(), palette.selected);
        if files || !self.goto_here(back, "", effects) {
            self.act(Action::ClosePalette, effects);
        }
    }

    /// The checkout on show (the tab's, else its space's: a task's worktree, a workspace's
    /// default), as go-to lists it. None: the Repos section lists no such checkout.
    pub fn goto_checkout(&self) -> Option<&PlaceRow> {
        let folder = self.empty_folder(crate::model::city::At::Tab(self.tabs[self.active].id))?;
        let places = &self.palette.as_ref()?.goto.as_ref()?.places;
        places.iter().find(|row| matches!(&row.place, Place::Checkout(path) if path == folder))
    }

    /// Lists the files of the checkout on show, `query` typed over them, `back` to return to.
    /// False: there is none.
    fn goto_here(&mut self, back: (String, usize), query: &str, effects: &mut Vec<Effect>) -> bool {
        let Some(mut row) = self.goto_checkout().cloned() else { return false };
        // On show: a file opens here without going anywhere.
        row.current = true;
        self.drill_into(row, back, query, effects);
        true
    }

    /// ↵ or a click on row `at` of go-to's places or files. Nothing there: it stays open.
    pub(crate) fn goto_choose(&mut self, at: usize, effects: &mut Vec<Effect>) {
        self.goto_choose_at(at, Axis::Right, effects);
    }

    /// Row `at` chosen; a file opens in a viewer `axis` of the focused pane (`Right`: in it, if
    /// it is empty). `Down` (⌘↵) on a task takes it up again (`revive`).
    pub(crate) fn goto_choose_at(&mut self, at: usize, axis: Axis, effects: &mut Vec<Effect>) {
        let Some(palette) = &self.palette else { return };
        let Some(goto) = &palette.goto else { return };
        let chosen = match &goto.drill {
            Some(drill) => goto.rows.get(at).map(|file| (drill.row.clone(), Some(file.path.clone()))),
            None => goto.place_matches(palette.query.text()).get(at).map(|row| ((*row).clone(), None)),
        };
        let Some((row, file)) = chosen else { return };
        // Not the ⌘E pick: a File… pick cancelled earlier stays stale, never this file's (#776).
        self.slot_pick = None;
        self.palette = None;
        self.palette_closed(effects);
        let past = row.past();
        match row.place {
            Place::Task(id) if file.is_none() && axis == Axis::Down => {
                if past {
                    self.take_up(id, effects);
                } else {
                    self.talk_to(Subject::Task(id), false, effects);
                }
            }
            // A file of a task done opens here: the task stays done.
            Place::Task(_) if file.is_some() && past => {}
            place if file.is_none() || !row.current => self.goto_go(place, effects),
            _ => {}
        }
        if let (Some(file), Some(folder)) = (file, row.folder) {
            let path = format!("{}/{file}", folder.trim_end_matches('/'));
            let open = Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner: None, tab: false };
            self.act(open, effects);
        }
    }

    /// Tab: into the highlighted place's files, if it has a folder.
    pub(crate) fn goto_drill(&mut self, effects: &mut Vec<Effect>) {
        let Some(palette) = &self.palette else { return };
        let Some(goto) = palette.goto.as_ref().filter(|goto| goto.drill.is_none()) else { return };
        let query = palette.query.text().to_string();
        let at = palette.selected;
        let row = goto.place_matches(&query).get(at).map(|row| (*row).clone());
        if let Some(row) = row {
            self.drill_into(row, (query, at), "", effects);
        }
    }

    /// After the user's edit of go-to's query: a `/` typed first lists the files of the checkout
    /// on show (one later is a letter: an address, a path). In a place's files: ranked again.
    pub(crate) fn goto_typed(&mut self, effects: &mut Vec<Effect>) {
        let Some(palette) = &mut self.palette else { return };
        let Some(goto) = &mut palette.goto else { return };
        let text = palette.query.text().to_string();
        // `>` first lists the commands, from the files too.
        if goto.drill.is_some() && text.starts_with('>') {
            (goto.drill, goto.rows, palette.selected) = (None, Vec::new(), 0);
            return;
        }
        if goto.drill.is_some() {
            return goto.refresh(&text);
        }
        if let Some(file) = text.strip_prefix('/') {
            self.goto_here(Default::default(), file, effects);
        }
    }

    /// The place's files listed, `query` typed over them; asked of the shell once a palette.
    fn drill_into(&mut self, mut row: PlaceRow, back: (String, usize), query: &str, effects: &mut Vec<Effect>) {
        // As it is now: a task's agent may have moved since the list was made.
        row.folder = self.place_folder(&row.place);
        let Some(folder) = row.folder.clone() else { return };
        let listed = self.repo_listed(&folder);
        let Some(palette) = &mut self.palette else { return };
        let Some(goto) = &mut palette.goto else { return };
        if goto.files_of(&folder).is_none() {
            let files = if listed { Files::Reading } else { Files::Unread(NOT_LISTED) };
            if listed {
                effects.push(Effect::ListFiles { folder: folder.clone() });
            }
            goto.files.push((folder, files));
        }
        goto.drill = Some(Drill { row, back });
        palette.query = Field::new(query, MAX_FILTER);
        palette.selected = 0;
        goto.refresh(query);
    }

    /// Backspace on an empty query, or Esc, while drilled in: the places again, as they were left.
    pub(crate) fn goto_back(&mut self) {
        let Some(palette) = &mut self.palette else { return };
        let Some(goto) = &mut palette.goto else { return };
        if let Some(drill) = goto.drill.take() {
            palette.query = Field::new(&drill.back.0, MAX_FILTER);
            (palette.selected, goto.rows) = (drill.back.1, Vec::new());
        }
    }

    /// The shell read a folder's files: kept while the palette is open. Only an answer to the
    /// read it waits for: a later one (a read of an earlier palette) changes nothing.
    pub(crate) fn goto_files(&mut self, folder: String, paths: Option<Vec<String>>, cut: bool) {
        let Some(palette) = &mut self.palette else { return };
        let Some(goto) = &mut palette.goto else { return };
        if let Some((_, files)) = goto.files.iter_mut().find(|(of, files)| *of == folder && *files == Files::Reading) {
            *files = paths.map_or(Files::Unread(NOT_READ), |paths| Files::Read { paths, cut });
            goto.refresh(palette.query.text());
        }
    }

    /// After every step: a place that went is no longer listed, and a drill into one ends, as
    /// does one whose place's folder changed. A folder that left the Repos list lists no files.
    pub(crate) fn settle_goto(&mut self) {
        let Some(goto) = self.palette.as_ref().and_then(|palette| palette.goto.as_ref()) else { return };
        let gone: Vec<Place> =
            goto.places.iter().map(|row| row.place.clone()).filter(|place| !self.place_exists(place)).collect();
        let unlisted: Vec<String> = goto
            .files
            .iter()
            .filter(|(folder, files)| *files != Files::Unread(NOT_LISTED) && !self.repo_listed(folder))
            .map(|(folder, _)| folder.clone())
            .collect();
        let moved = |drill: &Drill| drill.row.folder != self.place_folder(&drill.row.place);
        if goto.drill.as_ref().is_some_and(|drill| gone.contains(&drill.row.place) || moved(drill)) {
            self.goto_back();
        }
        let Some(palette) = &mut self.palette else { return };
        if let Some(goto) = &mut palette.goto {
            goto.places.retain(|row| !gone.contains(&row.place));
            for (_, files) in goto.files.iter_mut().filter(|(folder, _)| unlisted.contains(folder)) {
                *files = Files::Unread(NOT_LISTED);
            }
            if !unlisted.is_empty() {
                goto.refresh(palette.query.text());
            }
        }
        palette.selected = palette.selected.min(palette.count().saturating_sub(1));
    }
}
