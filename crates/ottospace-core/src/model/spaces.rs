//! The top row: each open task, session and workbook, as a space holding its own tabs. Home,
//! the welcome screen, is a space off the row. One space is selected: the tab on show is its, and the drawer is on its agent. A space
//! hidden leaves the row; nothing in it ends. Home holds no pane: what lands there goes to a
//! workspace (`settle_home`). See `docs/ai/spaces.md`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Action, Confirm, Effect, Envelope, Kind, Model, Origin, PaneId, Running, Tab};
use crate::marks::MarkInput;
use crate::talk::{Subject, Talk};
use crate::tasks::{Group, Task, TaskId};
use crate::workbook::WorkbookId;

/// Whose a space is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Owner {
    /// Home, the welcome screen: off the top row (the palette's Go to Welcome opens it), never
    /// hidden. It holds no pane, and one empty tab of its own (`HOME_TAB`), its screen. `workspace` is what a build before Home called it.
    #[serde(alias = "workspace")]
    Home,
    Task {
        id: TaskId,
    },
    /// A session's that is no task's, opened from Other sessions.
    Session {
        runner: String,
        id: String,
    },
    Workbook {
        id: WorkbookId,
    },
}

impl Owner {
    /// A conversation's own space: a session's, or the one a task has when it is in no other
    /// (`Model::task_space` says where a task is).
    pub fn of(subject: &Subject) -> Owner {
        match subject {
            Subject::Task(id) => Owner::Task { id: *id },
            Subject::Session { runner, id } => Owner::Session { runner: runner.clone(), id: id.clone() },
        }
    }

    pub fn task(&self) -> Option<TaskId> {
        match self {
            Owner::Task { id } => Some(*id),
            _ => None,
        }
    }
}

/// A space of the top row.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Space {
    pub of: Owner,
    /// Off the top row: its tabs, panes and agent go on. Its row in Tasks or Workbook opens it again.
    pub hidden: bool,
    /// The tab it showed last, by id: selecting the space shows that one.
    #[serde(skip)]
    pub(crate) last: Option<u32>,
    /// The other tasks in a task's space: each started there by the user's ↵, in that order.
    /// A task is in one space at most.
    #[serde(skip)]
    pub(crate) joined: Vec<TaskId>,
    /// The task whose conversation is in front: the drawer's, the dial's, the chip's. `None`:
    /// the space's own.
    #[serde(skip)]
    pub(crate) front: Option<TaskId>,
    /// It has its place on the row: false until the step that made it ends (`settle_space_order`).
    #[serde(skip)]
    pub(crate) placed: bool,
    /// Made for a task (from Home, a session's, the user's ↵, a new worktree), never by a bind:
    /// it closes with its last pane, or once its tasks are done (`spent_spaces`).
    #[serde(skip)]
    pub(crate) from_task: bool,
    /// It was on show once: an empty one never yet shown (a client's) does not close (`spent_spaces`).
    #[serde(skip)]
    pub(crate) seen: bool,
}

impl Space {
    pub(crate) fn new(of: Owner) -> Self {
        let from_task = matches!(of, Owner::Task { .. });
        Space { of, hidden: false, last: None, joined: Vec::new(), front: None, placed: false, from_task, seen: false }
    }
}

/// A space as the state shows it: its tabs by place in `tabs`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SpaceRow {
    pub of: Owner,
    pub hidden: bool,
    pub selected: bool,
    pub tabs: Vec<usize>,
    /// Its tasks, the most urgent first: needs you, running, later, on hold, done. Its badges: `space_badges`.
    pub tasks: Vec<TaskId>,
    /// The task whose conversation is in front, if it has a task.
    pub front: Option<TaskId>,
    /// Its default worktree, while listed: where its new terminals and tasks start.
    pub worktree: Option<String>,
    /// What its item on the top row shows before its name.
    pub glyph: Glyph,
    /// What its item says of the work in it (`space_activity`): idle, working or needs you.
    pub indicator: super::repo_dots::Activity,
}

/// Where `owner_place` puts what a task's agent opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// In the tab on show, beside this pane (none: the focused one).
    Shown(Option<PaneId>),
    /// In tab `.0` (its place in `tabs`), behind, beside this pane (none: that tab's focused one).
    Behind(usize, Option<PaneId>),
}

/// What a space's item on the top row shows before its name (`Model::glyph`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Glyph {
    /// Its tasks' badges.
    Tasks,
    /// A workspace of no task holding one app pane and nothing else: that app's icon, by name.
    App { name: String },
    /// No icon of its own: a workspace's quiet dot (lit by `space_activity`), a session's monogram while small.
    Name,
}

/// What `settle_home` asks of the step: how it began.
pub(crate) struct HomeStep {
    /// The step asked for a tab.
    pub(crate) new_tab: bool,
    /// Home was on show.
    pub(crate) on_show: bool,
    /// The tabs there were, by id.
    pub(crate) tabs: Vec<u32>,
    /// It is not the user's, and their keys are in the chat or the new-task box.
    pub(crate) typing: bool,
}

/// Home's name: the welcome screen, opened from the palette (Go to Welcome).
pub const HOME: &str = "Welcome";
/// A task's workspace bound to no workspace of the bar, once its tasks are done: its name.
pub const NO_TASK: &str = "Workspace";
/// Home's one tab, always empty: no other tab has this id.
pub const HOME_TAB: u32 = 0;
/// Why a client's change of space waits: the user's keys are in the chat.
pub const CHAT_TYPING: &str = "the user is typing in the chat";
/// Why a client's Esc or close of the new-task box is refused: the user is writing in it.
pub const BOX_TYPING: &str = "the user is writing a new task";
/// Why a client may not say which of a workspace's conversations is in front.
pub const FRONT_USERS: &str = "only the user says which conversation is in front";
/// Why a client may not move the new task the user writes to another workspace.
pub const PIN_USERS: &str = "only the user moves the new task to another workspace";

impl Model {
    /// The selected space: the one of the tab on show.
    pub fn space(&self) -> &Owner {
        &self.tabs[self.active].space
    }

    /// The tree of the tab at `at`: the live one for `active`, else the one it keeps.
    pub fn tree_at(&self, at: usize) -> Option<&super::Node> {
        if at == self.active { self.layout.as_ref() } else { self.tabs.get(at)?.layout.as_ref() }
    }

    /// The panes of the tab on show. In zen the window draws one of them (`drawn_panes`).
    pub fn shown_panes(&self) -> Vec<super::PaneId> {
        self.layout.as_ref().map(super::Node::leaves).unwrap_or_default()
    }

    /// The spaces in row order, hidden ones too.
    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    /// The spaces on the top row, in order. Home is not on it: the palette's Go to Welcome opens it.
    pub fn shown_spaces(&self) -> Vec<&Space> {
        self.spaces.iter().filter(|space| !space.hidden && space.of != Owner::Home).collect()
    }

    /// How many tabs the bars hold: all but Home's own, which is after them in `tabs`.
    pub fn bar_tabs(&self) -> usize {
        self.tabs.iter().filter(|tab| tab.id != HOME_TAB).count()
    }

    /// Every space of the top row, hidden ones too, with its tabs, for the state. Not Home: it is off the row.
    pub fn space_rows(&self) -> Vec<SpaceRow> {
        let row = |space: &Space| SpaceRow {
            of: space.of.clone(),
            hidden: space.hidden,
            selected: *self.space() == space.of,
            tabs: self.space_tabs(&space.of),
            tasks: self.space_tasks(&space.of),
            front: self.front(&space.of),
            worktree: self.space_worktree(&space.of).map(String::from),
            glyph: self.glyph(&space.of),
            indicator: self.space_activity(&space.of),
        };
        self.spaces.iter().filter(|space| space.of != Owner::Home).map(row).collect()
    }

    /// Before the user's step, the spaces made for a task that hold a pane, each with its panes.
    pub(crate) fn task_spaces_held(&self, origin: Origin) -> Vec<(Owner, Vec<PaneId>)> {
        if origin != Origin::User {
            return Vec::new();
        }
        // The tabs once, not once a space: asked at every step.
        let mut held: HashMap<&Owner, Vec<PaneId>> = HashMap::new();
        for (tab, panes) in self.tabs.iter().zip(self.tab_panes()) {
            held.entry(&tab.space).or_default().extend(panes);
        }
        let spaces = self.spaces.iter().filter(|space| space.from_task);
        let held = spaces.filter_map(|space| Some((space.of.clone(), held.remove(&space.of)?)));
        held.filter(|(_, panes)| !panes.is_empty()).collect()
    }

    /// Tabs in panes: a space made for a task closes once the user's step closed its last pane
    /// (`held`: those holding one before it, and their panes). A pane moved out closes none. The
    /// task stays, its row opens it again. Any other space, or one a client or a shell's exit
    /// emptied, stays on show, empty. So does one with a task not done, snoozed or held: ⌘W on its
    /// conversation must not lose it; its header's badge opens it again (task 183).
    pub(crate) fn close_emptied_task_spaces(&mut self, held: &[(Owner, Vec<PaneId>)], effects: &mut Vec<Effect>) {
        let mut closed = false;
        // Nearly always every pane is still there: asked first, of a set.
        let open = |m: &Model| m.panes.iter().chain(&m.side_rail.reading.pane).map(|p| p.id).collect::<HashSet<_>>();
        let mut there = open(self);
        for (of, panes) in held {
            if panes.iter().all(|id| there.contains(id)) {
                continue;
            }
            let tabs = self.space_tabs(of);
            if tabs.is_empty() || self.space_holds(of) {
                continue;
            }
            if self.space_pending(of) {
                continue;
            }
            let ids: Vec<u32> = tabs.iter().map(|at| self.tabs[*at].id).collect();
            for id in ids {
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    self.act(Action::CloseTab { index: Some(index) }, effects);
                    closed = true;
                }
            }
            there = open(self);
        }
        // Another space is on show after the step's slots were settled: once more.
        if closed {
            self.settle_slots(effects);
        }
    }

    /// The spaces that close by themselves (at a tick, `due`), off show and nothing of the user's in them: a
    /// task's, its tasks all done and at rest, Done's Undo over (one Done left, `done_closes`, or a routine's
    /// run: its row in Tasks opens it again); and an empty workspace, named or not, once it was on show (one
    /// a client makes waits for what it opens there).
    pub(crate) fn spent_spaces(&self) -> Vec<Owner> {
        // A question on show may name a pane of one.
        if self.confirm.is_some() {
            return Vec::new();
        }
        // Asked at every turn of the loop: the tasks and the tabs are looked through once.
        let done: HashSet<TaskId> = self.tasks.list.iter().filter(|t| !t.undone()).map(|t| t.id).collect();
        let over = |space: &&Space| {
            let ended = match &space.of {
                Owner::Task { id } => {
                    (space.from_task || self.workbooks.bound_to(*id).is_some())
                        && done.contains(id)
                        && space.joined.iter().all(|id| done.contains(id))
                }
                Owner::Workbook { id } => space.seen && !self.workbooks.closing(*id),
                _ => false,
            };
            ended && space.of != *self.space()
        };
        let mut spent: HashMap<&Owner, &Space> = self.spaces.iter().filter(over).map(|s| (&s.of, s)).collect();
        for (at, tab) in self.tabs.iter().enumerate() {
            let Some(space) = spent.get(&tab.space) else { continue };
            if !self.with_stacked(self.leaves_of(at)).into_iter().all(|id| self.pane_bare(id, space)) {
                spent.remove(&tab.space);
            }
        }
        spent.into_keys().filter(|of| !self.space_kept(of)).cloned().collect()
    }

    /// `spent_spaces` closed, with their tabs and workbooks.
    pub(crate) fn close_spent_spaces(&mut self, effects: &mut Vec<Effect>) {
        let spent = self.spent_spaces();
        while let Some(at) = self.tabs.iter().position(|tab| spent.contains(&tab.space)) {
            self.close_background_tab(at, effects);
        }
        for of in &spent {
            if let Some(book) = self.space_book(of).map(|book| book.id) {
                self.workbooks.take(book);
            }
        }
        // A done task is live still: `settle_selected` alone would keep its space as one selected last.
        let last = std::mem::take(&mut self.last_spaces);
        self.last_spaces = last.into_iter().filter(|of| !spent.contains(of) && self.owner_valid(of)).collect();
    }

    /// Nothing of the user's: an empty pane no window is to fill, a city, a conversation of the space's own tasks.
    fn pane_bare(&self, id: PaneId, space: &Space) -> bool {
        match self.pane(id).map(|p| &p.kind) {
            Some(Kind::Empty) => {
                !self.offer_waits(id) && !self.marks.unfilled().iter().any(|waiting| waiting.pane == id)
            }
            Some(Kind::City) => true,
            Some(Kind::Conversation { subject }) => {
                subject.task().is_some_and(|id| space.of.task() == Some(id) || space.joined.contains(&id))
            }
            _ => false,
        }
    }

    /// Something still needs it: an agent at work or to resume, an Undo, its name being typed, a window on its way, the
    /// new-task box pinned to it, comments or replies not sent.
    fn space_kept(&self, of: &Owner) -> bool {
        let needs = |id: &TaskId| {
            let offered = self.finish.offer.as_ref().is_some_and(|offer| offer.task == *id);
            offered || self.run_at_work(*id) || self.resume_left.contains(id)
        };
        let named = matches!(&self.mark_input, Some(MarkInput::Workbook { workbook, .. })
            if self.space_book(of).is_some_and(|book| book.id == *workbook));
        // A new window on its way there, or a dismissed task's tabs, its Undo offered.
        let window = self.new_window.as_ref().is_some_and(|wait| match &wait.tab_of {
            Some(to) => to == of,
            None => self.tabs.iter().any(|tab| tab.id == wait.tab && tab.space == *of),
        });
        let dismissed = self.undo_offer.is_some() && self.unlinked.iter().any(|(.., home)| home == of);
        named
            || window
            || dismissed
            || self.members(of).iter().any(needs)
            || self.compose_space().as_ref() == Some(of)
            || self.diff_comments.iter().any(|c| c.space == *of && c.unsent())
            || self.pr_replies.iter().any(|reply| reply.space == *of)
            || self.comments_discarded.iter().any(|gone| gone.space == *of)
    }

    /// A task of the space is still the user's to settle: listed, not done, snoozed or held.
    pub(crate) fn space_pending(&self, of: &Owner) -> bool {
        let pending = |task: &Task| {
            matches!(task.group(), Some(Group::NeedsYou | Group::Running | Group::Sleeping | Group::Captured))
        };
        self.members(of).iter().any(|id| self.tasks.get(*id).is_some_and(pending))
    }

    /// Whether a space is a workspace's the user closed, its Undo offered: no tab goes there.
    pub(crate) fn closing(&self, of: &Owner) -> bool {
        matches!(of, Owner::Workbook { id } if self.workbooks.closing(*id))
    }

    /// The tasks in a space, in the order they came: its own, then each that joined it.
    pub fn members(&self, of: &Owner) -> Vec<TaskId> {
        let Owner::Task { id } = of else { return Vec::new() };
        match self.spaces.iter().find(|space| space.of == *of) {
            Some(space) => self.members_in(space),
            None => Some(*id).filter(|id| self.tasks.live(*id).is_some()).into_iter().collect(),
        }
    }

    /// `members` of a space at hand: no search for it, for a look through every space.
    pub(crate) fn members_in(&self, space: &Space) -> Vec<TaskId> {
        let Owner::Task { id } = space.of else { return Vec::new() };
        let all = std::iter::once(id).chain(space.joined.iter().copied());
        all.filter(|id| self.tasks.live(*id).is_some()).collect()
    }

    /// How soon a task wants the user: needs you, running, later, on hold, done; then its
    /// priority, then the older.
    pub(crate) fn urgency(&self, id: TaskId) -> (u8, u8, TaskId) {
        let task = self.tasks.get(id);
        let group = task.and_then(|task| task.shown().group()).map_or(u8::MAX, |group| group as u8);
        (group, task.map_or(u8::MAX, |task| task.priority), id)
    }

    /// What a space's item on the top row shows: a workspace whose tabs hold one pane, an
    /// app's, shows that app (Slack alone: Slack's icon); with tasks not done, their badges.
    pub fn glyph(&self, of: &Owner) -> Glyph {
        match of {
            Owner::Task { .. } if !self.space_badges(of).is_empty() => Glyph::Tasks,
            Owner::Home | Owner::Task { .. } | Owner::Session { .. } => Glyph::Name,
            Owner::Workbook { .. } => {
                let panes = self.tab_panes();
                let leaves: Vec<_> = self.space_tabs(of).into_iter().flat_map(|at| panes[at].clone()).collect();
                match (leaves.as_slice(), leaves.first().and_then(|id| self.pane(*id)).map(|p| &p.kind)) {
                    ([_], Some(Kind::App { name, .. })) => Glyph::App { name: name.clone() },
                    _ => Glyph::Name,
                }
            }
        }
    }

    /// A space's tasks, the most urgent first.
    pub fn space_tasks(&self, of: &Owner) -> Vec<TaskId> {
        let mut tasks = self.members(of);
        tasks.sort_by_key(|id| self.urgency(*id));
        tasks
    }

    /// The badges of a space's item on the top row: its tasks not done, the most urgent first.
    pub fn space_badges(&self, of: &Owner) -> Vec<TaskId> {
        let undone = |id: &TaskId| self.tasks.get(*id).is_some_and(Task::undone);
        self.space_tasks(of).into_iter().filter(undone).collect()
    }

    /// A space's tasks the rail could put in front (not done, nor put away), in the order they
    /// joined: its `▾`'s rows (stay put as states change).
    pub fn space_picks(&self, of: &Owner) -> Vec<TaskId> {
        let undone = |id: &TaskId| self.tasks.get(*id).is_some_and(Task::undone) && !self.put_away(*id);
        self.members(of).into_iter().filter(undone).collect()
    }

    /// The badges of a space's item (`space_badges`); a task's space: the one in front first,
    /// then as they joined.
    pub fn space_stack(&self, of: &Owner) -> Vec<TaskId> {
        let mut badges = self.space_badges(of);
        if !matches!(of, Owner::Task { .. }) {
            return badges;
        }
        let members = self.members(of);
        badges.sort_by_key(|id| members.iter().position(|member| member == id));
        let front = self.front(of).and_then(|id| badges.iter().position(|badge| *badge == id));
        if let Some(at) = front {
            let id = badges.remove(at);
            badges.insert(0, id);
        }
        badges
    }

    /// The task a space's item stands for, by its title and colour: its own while not done,
    /// else its most urgent one not done. None once all are done: a done task shows only in Tasks.
    pub fn space_task(&self, of: &Owner) -> Option<TaskId> {
        let own = of.task().filter(|id| self.tasks.get(*id).is_some_and(Task::undone));
        own.or_else(|| self.space_badges(of).first().copied())
    }

    /// The task in front in a space: the one set, while it is in it, else the space's own.
    pub fn front(&self, of: &Owner) -> Option<TaskId> {
        match self.spaces.iter().find(|space| space.of == *of) {
            Some(space) => self.front_in(space),
            None => self.members(of).into_iter().find(|id| !self.put_away(*id)),
        }
    }

    /// `front` of a space at hand, as `members_in`.
    pub(crate) fn front_in(&self, space: &Space) -> Option<TaskId> {
        let members = self.members_in(space);
        // A task the user put away (Done, Later) is never in front: with none else, none is.
        let away = |id: &TaskId| self.put_away(*id);
        space.front.filter(|id| members.contains(id) && !away(id)).or(members.into_iter().find(|id| !away(id)))
    }

    /// The space a task is in: the one it joined, else its own. A member's: its task's.
    pub fn task_space(&self, task: TaskId) -> Owner {
        let task = self.tasks.host(task);
        let joined = self.spaces.iter().find(|space| space.joined.contains(&task));
        joined.map_or(Owner::Task { id: task }, |space| space.of.clone())
    }

    /// The space a conversation is in.
    pub fn subject_space(&self, subject: &Subject) -> Owner {
        match subject {
            Subject::Task(id) => self.task_space(*id),
            Subject::Session { .. } => Owner::of(subject),
        }
    }

    /// The session is looked at in place now (`glance`): it may be gone on with as an opened one.
    pub(crate) fn glanced(&self, subject: &Subject) -> bool {
        self.glance.as_ref().is_some_and(|(_, glanced)| glanced == subject)
    }

    /// The conversation of a space: a session's own, a workspace's front task's. The drawer,
    /// the dial and the agent chip are on the selected space's.
    pub fn space_subject(&self, of: &Owner) -> Option<Subject> {
        // A terminal session looked at in place, over this space.
        if let Some((_, subject)) = self.glance.as_ref().filter(|(over, _)| over == of) {
            return Some(subject.clone());
        }
        match of {
            Owner::Session { runner, id } => Some(Subject::Session { runner: runner.clone(), id: id.clone() }),
            _ => self.front(of).map(Subject::Task),
        }
    }

    /// Puts a task in front in its space. The space is not selected by it.
    pub(crate) fn set_front(&mut self, task: TaskId) {
        let of = self.task_space(task);
        // A task put in front of its space (a click on it in the rail) takes the drawer back.
        if self.glance.as_ref().is_some_and(|(over, _)| *over == of) {
            self.glance = None;
        }
        if let Some(space) = self.spaces.iter_mut().find(|space| space.of == of) {
            space.front = Some(task);
        }
    }

    /// A space's name: its task's name as its row says it (`space_task`), its session's, its workbook's.
    pub fn space_title(&self, of: &Owner) -> String {
        match of {
            Owner::Home => HOME.into(),
            // Several tasks in a workspace, or none not done: the workspace's name, else `NO_TASK`.
            Owner::Task { id } => {
                let task = self.space_task(of);
                let book = self.workbooks.bound_to(*id).filter(|_| self.members(of).len() > 1 || task.is_none());
                let name = book.and_then(|book| self.workbooks.get(book)).map(|book| book.name.clone());
                let named = self.briefing.names;
                let title = task.and_then(|id| self.tasks.get(id)).map(|task| task.shown_name(named).to_string());
                name.or(title).unwrap_or_else(|| NO_TASK.into())
            }
            Owner::Session { runner, id } => self.session_title(runner, id),
            Owner::Workbook { id } => self.workbooks.get(*id).map(|book| book.name.clone()).unwrap_or_default(),
        }
    }

    /// The places in `tabs` of a space's tabs.
    pub fn space_tabs(&self, of: &Owner) -> Vec<usize> {
        (0..self.tabs.len()).filter(|at| self.tabs[*at].space == *of).collect()
    }

    /// The place in `tabs` of the main window's space's `n`th tab, as its tab row draws them (⌘1…).
    pub fn visible_tab(&self, n: usize) -> Option<usize> {
        self.space_tabs(self.space()).get(n).copied()
    }

    /// Where task `owner`'s agent's file or page opens: its workspace on show, beside `beside` if that
    /// workspace holds it, else its conversation's pane, else the focused one; off screen, the same in
    /// its tab behind (one made if it has none), never switched to. None: its workspace cannot take
    /// one (the task is gone, its workbook closing): nothing opens.
    pub(crate) fn owner_place(&mut self, owner: TaskId, beside: Option<PaneId>) -> Option<Place> {
        let of = self.task_space(owner);
        if !self.owner_valid(&of) || self.closing(&of) {
            return None;
        }
        // Panes drawn in each of its tabs: one kept behind a pane tab is no place to split from.
        let tabs: Vec<(usize, Vec<PaneId>)> =
            self.space_tabs(&of).into_iter().map(|at| (at, self.leaves_of(at))).collect();
        let holding = |id: PaneId| tabs.iter().find(|(_, leaves)| leaves.contains(&id)).map(|(at, _)| *at);
        let conversation = Kind::Conversation { subject: Subject::Task(owner) };
        let talk = |at: usize| {
            let leaves = tabs.iter().find(|(tab, _)| *tab == at).map(|(_, leaves)| leaves.clone()).unwrap_or_default();
            leaves.into_iter().find(|id| self.pane(*id).map(|p| &p.kind) == Some(&conversation))
        };
        // A pane stacked behind a pane tab: its stack's pane drawn.
        let beside = beside.map(|id| self.shown_of(id));
        if *self.space() == of {
            // A pane named in another of its tabs: there, behind.
            if let Some(at) = beside.and_then(holding).filter(|at| *at != self.active) {
                return Some(Place::Behind(at, beside));
            }
            let shown = beside.filter(|id| holding(*id) == Some(self.active));
            return Some(Place::Shown(shown.or_else(|| talk(self.active))));
        }
        let (at, from) = match beside.and_then(|id| Some((holding(id)?, id))) {
            Some((at, id)) => (at, Some(id)),
            None => match self.space_tab(&of) {
                Some(at) => (at, talk(at)),
                None => (self.push_tab_behind(of.clone()), None),
            },
        };
        if !self.opened_behind.contains(&(of.clone(), owner)) {
            self.opened_behind.push((of, owner));
        }
        Some(Place::Behind(at, from))
    }

    /// A new empty tab at the end of space `of`'s tabs, behind: the tab on show stays. Its place in `tabs`.
    pub(crate) fn push_tab_behind(&mut self, of: Owner) -> usize {
        self.next_tab += 1;
        let title = self.free_title();
        // `city_beside_task`: a task's workspace made (its first tab), started or not, is due its city.
        if let Owner::Task { id } = of
            && self.city_beside_task
            && !self.tabs.iter().any(|tab| tab.space == of)
            && !self.city_due.iter().any(|(due, _)| *due == id)
        {
            let shown = self.talk_pane(&Subject::Task(id)).is_some();
            self.city_due.push((id, shown));
        }
        self.add_space(&of);
        let at = self.space_end(&of);
        let tab = Tab { id: self.next_tab, title, space: of, layout: None, focused: None, folder: None, auto: None };
        self.tabs.insert(at, tab);
        if at <= self.active {
            self.active += 1;
        }
        at
    }

    /// A task's mark for what its agent opened behind stays until its workspace is on show, or gone.
    pub(crate) fn settle_opened_behind(&mut self) {
        let opened = std::mem::take(&mut self.opened_behind);
        let space = self.space().clone();
        let stays = |(of, _): &(Owner, TaskId)| *of != space && self.tabs.iter().any(|t| t.space == *of);
        self.opened_behind = opened.into_iter().filter(stays).collect();
    }

    /// Whether task `task`'s agent opened something in its workspace behind, unseen since (`owner_place`).
    pub fn opened_behind(&self, task: TaskId) -> bool {
        self.opened_behind.iter().any(|(_, id)| *id == task)
    }

    /// The place in `tabs` of the tab a space shows when selected: its last, else its first.
    pub(crate) fn space_tab(&self, of: &Owner) -> Option<usize> {
        let tabs = self.space_tabs(of);
        let last = self.spaces.iter().find(|space| space.of == *of).and_then(|space| space.last);
        let last = last.and_then(|id| tabs.iter().copied().find(|at| self.tabs[*at].id == id));
        last.or(tabs.first().copied())
    }

    /// Whether a space may hold tabs: its task is live, its workbook kept.
    pub(crate) fn owner_valid(&self, of: &Owner) -> bool {
        match of {
            Owner::Home | Owner::Session { .. } => true,
            Owner::Task { id } => self.tasks.live(*id).is_some(),
            Owner::Workbook { id } => self.workbooks.get(*id).is_some(),
        }
    }

    /// Whether a space may open: one a tab may be of, and a session's only while it is listed,
    /// its agent runs, or it has its space already.
    fn may_open(&self, of: &Owner) -> bool {
        let session = |runner: &str, id: &str| {
            let subject = Subject::Session { runner: runner.into(), id: id.into() };
            let open = self.session(runner, id).is_some() || self.agent_runs(&subject);
            open || self.spaces.iter().any(|s| s.of == *of) || self.glanced(&subject)
        };
        match of {
            Owner::Session { runner, id } => session(runner, id),
            _ => self.owner_valid(of),
        }
    }

    /// A space on the row: added at its end if it is not there, shown if it was hidden.
    pub(crate) fn add_space(&mut self, of: &Owner) {
        match self.spaces.iter_mut().find(|space| space.of == *of) {
            Some(space) => space.hidden = false,
            None => self.spaces.push(Space::new(of.clone())),
        }
    }

    /// Opens a space and selects it: one it lacks is made, with one empty tab, at the row's end;
    /// a hidden one comes back where it was, its tabs as they were.
    pub(crate) fn open_space(&mut self, of: Owner, effects: &mut Vec<Effect>) {
        if !self.may_open(&of) {
            return;
        }
        self.add_space(&of);
        if let Some(at) = self.space_tab(&of) {
            return self.select_tab(at, effects);
        }
        let title = match &of {
            Owner::Task { id } => self.tasks.get(*id).map(|task| {
                let place = task.repo.as_deref().and_then(|path| self.repo_name(path));
                place.unwrap_or_else(|| super::short_title(&task.title))
            }),
            Owner::Session { runner, id } => Some(super::short_title(&self.session_title(runner, id))),
            Owner::Workbook { id } => self.workbooks.get(*id).map(|book| book.name.clone()),
            Owner::Home => None,
        };
        self.leave(effects);
        self.leave_visual(effects);
        self.park_active();
        // A session's tab is in its checkout: its city, and a terminal opened there starts in it.
        let folder = match &of {
            Owner::Session { runner, id } => self.facts(runner, id).flatten().map(|found| found.repo.clone()),
            _ => None,
        };
        self.push_tab_of(of);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Some(title) = title {
                tab.title = title;
            }
            tab.folder = folder;
        }
    }

    /// Selects the space at `place` on the top row.
    pub(crate) fn select_space(&mut self, place: usize, effects: &mut Vec<Effect>) {
        let Some(of) = self.shown_spaces().get(place).map(|space| space.of.clone()) else { return };
        if let Some(at) = self.space_tab(&of) {
            self.select_tab(at, effects);
        }
    }

    /// A click on a space of the top row. The user's on the selected one, its conversation
    /// closed, opens it, as ⌘⇧R does; any other click only selects.
    pub(crate) fn space_click(&self, sent: Envelope) -> Envelope {
        let Action::SpaceClick { index } = sent.action else { return sent };
        let opens = sent.origin == Origin::User && self.agent_chip().is_some_and(|chip| chip.space == Some(index));
        let action = if opens { Action::TalkToggle } else { Action::SpaceSelect { index } };
        action.sent_by(sent.origin)
    }

    /// The user's close of the last tab of a workspace is its × (`SpaceHideAsked`): it asks
    /// first if its terminals run something, and closes the workspace with its Undo, its panes
    /// kept until that runs out (#784). Any other `CloseTabAsked` is `CloseTab`.
    pub(crate) fn close_tab_asked(&self, sent: Envelope) -> Envelope {
        let Action::CloseTabAsked { index, running } = sent.action else { return sent };
        let at = index.unwrap_or(self.active);
        let last = |tab: &Tab| match tab.space {
            Owner::Workbook { id } => self.closable(id) && self.space_tabs(&tab.space).len() == 1,
            _ => false,
        };
        let tab = self.tabs.get(at).filter(|tab| sent.origin == Origin::User && last(tab));
        let place = tab.and_then(|tab| self.shown_spaces().iter().position(|space| space.of == tab.space));
        let action = match place {
            Some(place) => Action::SpaceHideAsked { index: Some(place), running },
            None => Action::CloseTab { index },
        };
        action.sent_by(sent.origin)
    }

    /// The next (positive) or previous space on the row. It wraps; from Home, the first or the last.
    pub(crate) fn cycle_space(&mut self, delta: i32, effects: &mut Vec<Effect>) {
        let shown = self.shown_spaces();
        let len = shown.len() as i64;
        if len == 0 || delta == 0 {
            return;
        }
        // From Home, as if just before the first (+1: the first) or after the last (-1: the last).
        let at = shown.iter().position(|space| space.of == *self.space());
        let at = at.map_or(if delta > 0 { -1 } else { len }, |at| at as i64);
        let to = (at + i64::from(delta)).rem_euclid(len) as usize;
        self.select_space(to, effects);
    }

    /// Takes the space at `place` (default: the selected one) off the row. Home stays. A
    /// selected one gives way to its right neighbour, else its left.
    pub(crate) fn hide_space(&mut self, place: Option<usize>, effects: &mut Vec<Effect>) {
        let Some(of) = self.space_to_hide(place) else { return };
        if *self.space() == of
            && let Some(tab) = self.space_after(&of)
        {
            self.select_tab(tab, effects);
        }
        if let Some(space) = self.spaces.iter_mut().find(|space| space.of == of) {
            space.hidden = true;
        }
    }

    /// The space `hide_space` takes off the row: at `place`, else the selected one. Never Home.
    fn space_to_hide(&self, place: Option<usize>) -> Option<Owner> {
        let shown = self.shown_spaces();
        let at = place.or_else(|| shown.iter().position(|space| space.of == *self.space()))?;
        shown.get(at).map(|space| space.of.clone())
    }

    /// The user's × or ⌘⌃W. A workspace whose terminals run something (`running`) is
    /// asked about first, as quit is: closed, they end once its Undo runs out. Else `hide_space`.
    pub(crate) fn hide_space_asked(
        &mut self,
        place: Option<usize>,
        mut running: Vec<Running>,
        effects: &mut Vec<Effect>,
    ) {
        let id = match self.space_to_hide(place) {
            Some(Owner::Workbook { id }) if self.closable(id) => id,
            _ => return self.hide_space(place, effects),
        };
        let of = Owner::Workbook { id };
        let panes: Vec<PaneId> = (self.tabs.iter().zip(self.tab_panes()))
            .filter_map(|(tab, panes)| (tab.space == of).then_some(panes))
            .flatten()
            .collect();
        running.retain(|r| panes.contains(&r.pane));
        running.extend(self.unsaved_rows(&panes));
        if running.is_empty() {
            return self.hide_space(place, effects);
        }
        // The question is ottospace's own UI: a live window would cover it.
        self.leave(effects);
        self.confirm = Some(Confirm { running, close: Some(id), ..Confirm::default() });
    }

    /// A space's place on the row: the order tabs keep. One not on the row goes last, and
    /// Home's own tab after all: a tab's place counts the workspaces' tabs alone.
    pub(crate) fn space_rank(&self, of: &Owner) -> usize {
        let at = self.spaces.iter().position(|space| space.of == *of).unwrap_or(usize::MAX - 1);
        if *of == Owner::Home { usize::MAX } else { at }
    }

    /// The tab to show instead of space `of`, hidden or left with no tab: its right neighbour's
    /// on the row, else its left one's. None: Home's.
    pub(crate) fn space_after(&self, of: &Owner) -> Option<usize> {
        let shown = self.shown_spaces();
        let at = shown.iter().position(|space| space.of == *of)?;
        // The last one on the row: Home.
        let Some(next) = shown.get(at + 1).or(shown.get(at.wrapping_sub(1))) else {
            return self.tabs.iter().position(|tab| tab.id == HOME_TAB);
        };
        self.space_tab(&next.of)
    }

    /// Whether a selection would change the selected space: what a client may not do while the
    /// user types in the chat.
    pub(crate) fn changes_space(&self, action: &Action) -> bool {
        let shown = self.shown_spaces();
        let selected = shown.iter().position(|space| space.of == *self.space());
        let other = |of: Option<&Owner>| of.is_some_and(|of| of != self.space());
        match action {
            Action::SelectTab { index } => other(self.tabs.get(*index).map(|tab| &tab.space)),
            Action::SpaceSelect { index } | Action::SpaceClick { index } => {
                other(shown.get(*index).map(|space| &space.of))
            }
            // From Home, even one space on the row is another.
            Action::SpaceCycle { delta } => *delta != 0 && shown.iter().any(|space| space.of != *self.space()),
            Action::SpaceHistory { steps } => self.history_target(*steps).is_some(),
            Action::SpaceHide { index } => index.or(selected) == selected && *self.space() != Owner::Home,
            Action::SpaceOpen { space: of } => other(Some(of)),
            Action::TaskGo { id } => id.is_none_or(|id| other(Some(&self.task_space(id)))),
            Action::OpenRepo { .. } | Action::RepoClick { .. } => *self.space() != Owner::Home,
            // The selected space's last tab closed: the space goes.
            Action::CloseTab { index } => {
                let at = index.unwrap_or(self.active);
                at == self.active && self.space_tabs(self.space()).len() == 1
            }
            _ => false,
        }
    }

    /// Shows tab `id` again if a step selected another space under the user's typing: what it
    /// made stays, in the background. Nothing else changes: the keys stay where they were.
    pub(crate) fn keep_shown(&mut self, id: u32, effects: &mut Vec<Effect>) {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { return };
        if self.tabs[at].space != *self.space() {
            // An app it made live there would stay up over the tab shown again.
            self.leave(effects);
            self.park_active();
            self.active = at;
            self.unpark_active();
        }
    }

    /// Why a client's change of space waits, if it does.
    pub(crate) fn space_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        let typing = self.chat_keys();
        (origin != Origin::User && typing && self.changes_space(action)).then_some(CHAT_TYPING)
    }

    /// After every step: Home first and shown, with its one empty tab; each tab's space on the
    /// row, its tabs side by side in row order (Home's last); a space with no tab gone, as one
    /// whose workbook is.
    pub(crate) fn settle_spaces(&mut self, origin: Origin, step: &HomeStep) {
        let gone: Vec<Owner> = self.spaces.iter().map(|s| s.of.clone()).filter(|of| !self.owner_valid(of)).collect();
        for tab in self.tabs.iter_mut().filter(|tab| gone.contains(&tab.space)) {
            tab.space = Owner::Home;
        }
        self.settle_home(origin, step);
        let owners: HashSet<&Owner> = self.tabs.iter().map(|tab| &tab.space).collect();
        self.spaces.retain(|space| space.of == Owner::Home || owners.contains(&space.of));
        let mut listed: HashSet<Owner> = self.spaces.iter().map(|space| space.of.clone()).collect();
        for tab in &self.tabs {
            if listed.insert(tab.space.clone()) {
                self.spaces.push(Space::new(tab.space.clone()));
            }
        }
        let workspace = self.spaces.iter().position(|space| space.of == Owner::Home);
        let mut first = workspace.map_or(Space::new(Owner::Home), |at| self.spaces.remove(at));
        first.hidden = false;
        self.spaces.insert(0, first);
        // The workspaces' spaces in the one order (`reorder`); the tabs follow.
        self.settle_space_order();
        self.regroup();
    }

    /// After every step: the space on show shown, its tab that space's last, and the workspace
    /// selected last.
    pub(crate) fn settle_selected(&mut self) {
        let main = self.active;
        let (of, id) = (self.tabs[main].space.clone(), self.tabs[main].id);
        // The workspace selected last: where a stray tab goes.
        let before = std::mem::take(&mut self.last_spaces);
        self.last_spaces = before.into_iter().filter(|last| *last != of && self.owner_valid(last)).collect();
        if matches!(of, Owner::Task { .. } | Owner::Workbook { .. }) {
            self.last_spaces.push(of.clone());
        }
        let tabs: Vec<(Owner, u32)> = self.tabs.iter().map(|tab| (tab.space.clone(), tab.id)).collect();
        let mut shown_again = false;
        for space in &mut self.spaces {
            if space.of == of {
                shown_again |= space.hidden;
                (space.hidden, space.last, space.seen) = (false, Some(id), true);
            }
            space.last = space.last.filter(|last| tabs.contains(&(space.of.clone(), *last)));
        }
        // Shown again: it takes its place among the shown workspaces (`settle_space_order`).
        if shown_again {
            self.settle_space_order();
            self.regroup();
        }
    }

    /// Home, the first space, holds no pane and one empty tab, its screen (`HOME_TAB`). After
    /// every step, what else is there goes to a workspace. What the user made from Home (a
    /// pane put in its tab, a tab asked for or built), and a folder they opened: a NEW
    /// workspace. Anything else (another's pane or tab; a stray tab whose space went: a task
    /// dismissed, a workspace deleted, a session's after a restart): the workspace selected
    /// last, else the first on the row. One is made, kept like any other, if there is none. A
    /// stray tab that holds nothing is closed.
    fn settle_home(&mut self, origin: Origin, step: &HomeStep) {
        let new_tab = step.new_tab;
        let hint = self.home_hint.take();
        let panes = self.tab_panes();
        let home: Vec<usize> = (0..self.tabs.len()).filter(|at| self.tabs[*at].space == Owner::Home).collect();
        let own = |at: &usize| self.tabs[*at].id == HOME_TAB;
        let (moves, closes): (Vec<usize>, Vec<usize>) = home
            .iter()
            .filter(|at| !own(at) || !panes[**at].is_empty())
            .partition(|at| !panes[**at].is_empty() || new_tab);
        let filled = moves.iter().any(own);
        // Another's pane on Home under the user's typing: Home stays on show.
        // Another's pane or tab from Home under the user's typing: Home stays on show.
        let stays = step.typing && step.on_show && moves.contains(&self.active);
        if !moves.is_empty() {
            let new = moves.iter().any(|at| !step.tabs.contains(&self.tabs[*at].id));
            let made = origin == Origin::User && (hint.is_some() || (step.on_show && (filled || new)));
            let open =
                |of: &&Owner| self.owner_valid(of) && !self.closing(of) && self.spaces.iter().any(|s| s.of == **of);
            // Else the first workspace on the row, before one is made.
            let kept =
                |space: &&Space| !space.hidden && matches!(space.of, Owner::Task { .. } | Owner::Workbook { .. });
            let any = || self.spaces.iter().filter(|space| open(&&space.of)).find(kept).map(|space| space.of.clone());
            // Then the last one still open, though hidden: none is made while one is.
            let kept_last = || self.last_spaces.iter().rfind(|of| self.owner_valid(of) && !self.closing(of)).cloned();
            // Then any workspace of no task: one is made only while there is none.
            let book =
                || self.workbooks.listed().find(|book| book.task.is_none()).map(|book| Owner::Workbook { id: book.id });
            // One on the row before a hidden one: a step of another's unhides none it need not.
            let shown = |of: &&Owner| open(of) && self.spaces.iter().any(|s| s.of == **of && !s.hidden);
            let last = self.last_spaces.iter().rfind(shown).cloned().or_else(any);
            let last = last.or_else(|| self.last_spaces.iter().rfind(open).cloned()).or_else(kept_last).or_else(book);
            let ids: Vec<u32> = moves.iter().map(|at| self.tabs[*at].id).collect();
            let to = match last.filter(|_| !made) {
                Some(of) => of,
                None => {
                    let to = self.stray_workspace(hint.as_ref().map(|(name, _)| name.clone()));
                    // The user's, for a folder of the Repos list: it is its default.
                    if let Owner::Workbook { id } = to
                        && made
                    {
                        self.workbooks.set_worktree(id, hint.map(|(_, path)| path));
                    }
                    to
                }
            };
            // A workspace bound to a task since it was selected: its tabs are the task's (seed 28003).
            // A task that joined another's space: there, as `place_tab` sends one.
            let to = match self.workbooks.space_of(&to) {
                Owner::Task { id } => self.task_space(id),
                of => of,
            };
            // A dismissal taken back finds its task's tabs where they went.
            for (_, tabs, home) in &mut self.unlinked {
                if tabs.iter().any(|id| ids.contains(id)) {
                    *home = to.clone();
                }
            }
            for at in moves {
                self.tabs[at].space = to.clone();
                // Home's own tab left it: a tab like any other, with the next id and name.
                if self.tabs[at].id == HOME_TAB {
                    self.next_tab += 1;
                    self.tabs[at].id = self.next_tab;
                    if self.tabs[at].title == HOME {
                        self.tabs[at].title = self.free_title();
                    }
                }
            }
            self.add_space(&to);
        }
        let closes: Vec<u32> = closes.into_iter().map(|at| self.tabs[at].id).collect();
        if !self.tabs.iter().any(|tab| tab.id == HOME_TAB) {
            let tab = Tab {
                id: HOME_TAB,
                title: HOME.into(),
                space: Owner::Home,
                layout: None,
                focused: None,
                folder: None,
                auto: None,
            };
            self.tabs.push(tab);
        }
        if stays {
            self.park_active();
            self.active = self.tabs.iter().position(|tab| tab.id == HOME_TAB).unwrap_or(0);
        }
        for id in closes {
            let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { continue };
            if at == self.active {
                // Empty: nothing is parked. Home's screen takes its place.
                self.active = self.tabs.iter().position(|tab| tab.id == HOME_TAB).unwrap_or(0);
            }
            self.tabs.remove(at);
            self.active -= usize::from(at < self.active);
            self.unlinked.iter_mut().for_each(|(_, ids, _)| ids.retain(|tab| *tab != id));
            self.marks.forget_tab(id);
        }
        // Home alone: tab ids start again, as with the last tab closed.
        if self.tabs.len() == 1 {
            self.next_tab = 0;
        }
    }

    /// The conversation shown is a task's put away (e.g. a run its verdict made done), in its space.
    fn away_talk(&self) -> Option<&Subject> {
        let subject = &self.talk.as_ref().filter(|talk| talk.open)?.task;
        let away = subject.task().is_some_and(|id| self.put_away(id) && self.task_space(id) == *self.space());
        away.then_some(subject)
    }

    /// The drawer is on the selected space's conversation, whenever it shows one: a space of no
    /// agent shows none. Changed, it opens as the drawer was (or as the new task in it was), the
    /// keyboard in it only if it was there, the change was the user's and its agent runs.
    pub(crate) fn follow_space(&mut self, origin: Origin, drawer_keys: bool) {
        // A session looked at in place goes with the space it was opened over, or once a task has it.
        let adopted = |s: &Subject| matches!(s, Subject::Session { runner, id } if self.tasks.adopted(runner, id));
        // History's look at a task's session stays.
        let adopted = |s: &Subject| adopted(s) && !self.history_inspects(s);
        if self.glance.as_ref().is_some_and(|(over, s)| over != self.space() || adopted(s)) {
            self.glance = None;
        }
        if let Some(talk) = &self.talk {
            self.drawer_open = talk.open;
        }
        // Put away, it is never in front: still the one shown while the user is in its pane, its agent
        // gone, so its composer can resume it. Left, the next one takes neither its keys nor a pane.
        // Nor does another's step (a tab opened beside it) close it while the user types in it.
        let typed = origin != Origin::User && self.talk.as_ref().is_some_and(|talk| talk.keys);
        let left = match self.away_talk() {
            Some(s) if !self.is_ending(s) && (typed || self.focused.is_some() && self.focused == self.talk_pane(s)) => {
                return;
            }
            away => away.is_some(),
        };
        if left {
            self.drawer_open = false;
        }
        // The main window's drawer: one per conversation, and the main window has it.
        let Some(subject) = self.space_subject(self.space()) else {
            self.talk = None;
            return;
        };
        if self.talk.as_ref().is_some_and(|talk| talk.task == subject) {
            return;
        }
        // The box at an empty place's foot is the place's: it opens no drawer.
        let open = self.drawer_open || (self.compose.is_some() && !self.compose_placed());
        // The box stays over it, pinned where it was opened (`compose_space`): a change of space takes no line.
        // Not under an app, the list, visual mode or a picture being drawn on.
        let free = self.live.is_none() && self.list.is_none() && self.visual.is_none() && self.annotated().is_none();
        let keys = open
            && !left
            && drawer_keys
            && free
            && origin == Origin::User
            && self.talk_live(&subject)
            && self.compose.is_none();
        // A done task's session, its space gone back to: looked at, as it was opened.
        if let Subject::Session { runner, id } = &subject
            && self.tasks.adopter(runner, id).is_some_and(|task| !task.undone())
        {
            self.history.open = Some((runner.clone(), id.clone()));
        }
        self.talk = Some(Talk { task: subject.clone(), open, keys });
        self.drawer_open = open;
        self.opened.retain(|seen| *seen != subject);
        self.opened.push(subject);
    }
}

/// The new-task box is pinned to the space it was opened in (`docs/ai/spaces.md`, "Pinned").
impl Model {
    /// The space the box's ↵ starts its task in: the one it was opened in (or switched to),
    /// followed by a tab of it through renames. None while nothing pins it.
    pub fn compose_space(&self) -> Option<Owner> {
        let (tab, of) = self.compose_to.as_ref()?;
        let by_tab = self.tabs.iter().find(|t| t.id == *tab).map(|t| t.space.clone());
        let of = by_tab.unwrap_or_else(|| of.clone());
        // Closed or hidden: it pins nothing.
        self.spaces.iter().any(|s| s.of == of && !s.hidden).then_some(of)
    }

    /// The box's space, else the one on show.
    pub(crate) fn box_space(&self) -> Owner {
        self.compose_space().unwrap_or_else(|| self.space().clone())
    }

    /// The box in the drawer goes to another space than the one on show: it says so, and offers Switch.
    pub fn compose_elsewhere(&self) -> bool {
        self.compose.is_some() && self.compose_space().is_some_and(|of| of != *self.space())
    }

    /// The box now goes to the space on show; the user's choice of where it works stays.
    pub(crate) fn compose_here(&mut self) {
        self.compose_to = Some((self.tabs[self.active].id, self.space().clone()));
    }

    /// The user closed the box they opened from the conversation's keys: the keys go back to the
    /// conversation on show, the one they switched to too, if its agent is there to take them.
    pub(crate) fn keys_back(&mut self, effects: &mut Vec<Effect>) {
        let open = self.talk.as_ref().filter(|talk| talk.open).map(|talk| talk.task.clone());
        let free = self.live.is_none() && self.list.is_none() && self.visual.is_none();
        if self.by_user && self.compose_talked && free && open.is_some_and(|task| self.talk_live(&task)) {
            self.talk_keys(true, effects);
        }
    }

    /// After every step: no box, no pin; its space gone, it goes where the user is.
    pub(crate) fn settle_compose_to(&mut self) {
        if self.compose.is_none() {
            (self.compose_to, self.compose_talked) = (None, false);
        } else if let Some(of) = self.compose_space() {
            if let Some((_, was)) = &mut self.compose_to {
                *was = of;
            }
        } else {
            self.compose_here();
        }
    }
}
