//! A row's menu: … on a row of the left bar opens a short list of what may be done to it. One
//! at a time, the user's alone; any other move of the user's closes it, and so does its … moving
//! (the list under it changed). It holds the keyboard: ↓ ↑ move, ↵ takes, any other key closes.
//! No item has a letter: a key meant for what is behind the menu must never delete.
//! Today a workspace's item on the top row has one (Rename), a task's row (Rename, its priority), and a linked worktree's
//! row of the Repos section (a right click: Delete worktree…, Lock or Unlock worktree), and the Repos section's + (Local
//! folder…, From GitHub…), and an app pane's or a slot's ⋯ (`slots` on: Create slot…, or Edit
//! slot…, Offer again, Give back the window and Clear slot), and the conversation's model (its
//! runner's models, `Model::talk_models`), and the left rail's … (its folded tools), and a routine's ⋯ (Open file, Delete routine…) and its run's (Discuss), and a machine's row in Machines (Unpair…, or Delete machine…) and its agent's level (Ask first, Auto, Full access…); another row gets one by naming its
//! items in `row_items`.

use crate::agent_mode::Level;
use crate::hosts::Ask;
use serde::Serialize;

use crate::agents::Permission;
use crate::layout::{Axis, Rect};
use crate::links::Target;
use crate::list::ListRow;
use crate::model::city::At;
use crate::model::config_ts::Step;
use crate::model::rail_review::Page;
use crate::model::room::limit_picks;
use crate::model::start_picks::StartPick;
use crate::model::{Action, HOME_TAB, Kind, Model, Owner, Section};
use crate::note_front::{Key, Set};
use crate::projects::Add;
use crate::workbook::WorkbookId;

/// Why a client's request that takes the keyboard waits: the user's keys are in a row's menu.
pub const MENU_OPEN: &str = "a row's menu is open";

/// After a pick that waits for the turn to end: `opus-5.5 · next turn`.
pub(crate) const NEXT_TURN: &str = " · next turn";

/// `No task limit`, `1 task at once`, `3 tasks at once`.
fn at_once(most: usize) -> String {
    match most {
        0 => "No task limit".into(),
        1 => "1 task at once".into(),
        _ => format!("{most} tasks at once"),
    }
}

/// Why a client may not use a file pane's title menu: it copies, reveals and opens outside the sandbox.
pub const TITLE_USERS: &str = "a file pane's title menu is the user's alone";

/// What a row's menu offers. In the state by its name (`Item::name`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Rename,
    /// On an explorer's folder, or its blank part: a new file's name is typed in it, or a folder's.
    NewFile,
    NewFolder,
    /// An explorer's file or folder to the Trash, at once: the user can put it back.
    Trash,
    /// A linked worktree's directory, after a question (`Confirm::delete`). Its branch stays.
    DeleteWorktree,
    /// A linked worktree `git worktree lock`ed, or unlocked: a locked one is never deleted.
    LockWorktree,
    UnlockWorktree,
    /// A repository's name: a worktree of it, its branch typed in its rows.
    NewWorktree,
    /// A repository's name: at most this many of its tasks at once on this Mac; 0, no limit (`Model::repo_most`).
    RepoLimit(usize),
    /// The status bar's task limits: at most this many at once on this Mac; 0, no limit (`Model::here_limit`).
    HereLimit(usize),
    /// There: a repository with a limit or a task of its own, by its place in Repos, to its limits.
    LimitsOf(u16),
    /// There: the Curtain's limit and the machines', which the settings file alone sets.
    LimitSettings,
    /// The Repos section's +: the folder picker, as before; or a repository cloned from GitHub.
    LocalFolder,
    FromGitHub,
    /// The Projects section's +.
    ProjectsAdd(Add),
    /// An app pane's ⋯: the slot dialog, to keep this place for its app's windows.
    SlotKeep,
    /// A pane goes to the side rail's display, or comes back (`Act::Move`).
    Stage {
        back: bool,
    },
    /// A slot's ⋯: the dialog on its rule; the windows passed over offered again (while there
    /// are any); its window given back (while filled); or Clear slot.
    SlotEdit,
    SlotLookAgain,
    SlotGiveBack,
    /// Swap with…: another slot of its app on the tab on show, by pane.
    SlotSwap(crate::model::PaneId),
    /// Re-sort by size: its app's slots there pair their windows again.
    SlotResort,
    SlotClear,
    /// A tab closed, as its × does.
    Close,
    /// A Repos row: an explorer of that checkout.
    ExplorerHere,
    /// A Repos row: its change from its base, as a list (`review`).
    Review,
    /// An explorer's row: the file in the viewer beside, or below; shown in Finder; its full
    /// path copied; a terminal in the folder.
    Open,
    /// A changed file's diff in the viewer beside (`review`).
    OpenDiff,
    OpenBelow,
    Reveal,
    CopyPath,
    TerminalHere,
    /// A link in a reply: opened as its click does, or its address copied.
    OpenLink,
    CopyLink,
    /// The shown conversation's agent on another model: the runner's listed model at this place.
    Model(u8),
    /// The shown task's agent at another effort: 0 none (its own), else the level at this place
    /// less one (`Model::talk_efforts`).
    Effort(u8),
    /// The shown conversation's agent in another permission mode: its place in `Permission::ALL`.
    Permission(u8),
    /// The Changes section's branch group read from another base: the choice at this place
    /// (`Model::base_choices`).
    Base(u8),
    /// The Changes section's branch group showing another pull request of `Model::stack_prs`,
    /// by its number: a refresh that replaces it closes the menu.
    Pr(u32),
    /// The pull requests' whole stack, as one change.
    WholeStack,
    /// A tool of the left rail's … (`Section::tool`): its section, as its cell's click.
    Tool(Section),
    /// The left rail's … with tabs in panes: the transcript shown or hidden, as its cell's click.
    TranscriptShow,
    /// A routine's ⋯: its file in the viewer (`OpenDiff` too once changed since armed); or moved to the Trash, after a question.
    RoutineFile,
    DeleteRoutine,
    /// A project's or area's row: a key of its note typed there (`Model::project_key_edit`); its priorities' menu.
    NoteSet(Key),
    NotePriority,
    /// A Projects row the user placed: back among the rest.
    Unpin,
    /// An idea's row: its page becomes a project's note (`Model::idea_promote`).
    Promote,
    /// A Projects row: its file or folder into the notes' archive; or moved to the Trash, after a question.
    Archive,
    DeleteNote,
    /// An app's ⋯, the user's own: moved to the Trash, after a question.
    DeleteApplet,
    /// An app's row, or its pane's ⋯: the user's answer at this place in `Apps::answered`, taken back.
    AppletLine(usize),
    /// An app's row, or its pane's ⋯: its file of errors in a viewer (`applets::log::FILE`).
    AppletErrors,
    /// A routine run's or an app's ⋯: a new task to talk about it (`Action::RoutineDiscuss`, `AppletDiscuss`).
    Discuss,
    /// A page an agent opened (its title's menu): its file in the default browser.
    OpenInBrowser,
    /// A conversation header's Snooze: until it needs the user, or for a time.
    Snooze(For),
    /// A web pane's ⋯: its page's DevTools in a pane right of or below it (⌥⌘I, ⌥⌘⇧I).
    Devtools(Axis),
    /// A web pane's ⋯: the sites of a Chrome profile imported into its profile (`cookie_import`).
    CookieImport,
    /// A web pane's ⋯: what agents may do in its profile (`web_profiles`).
    ProfileRules,
    /// A web pane's ⋯, while its site has an answer kept (`local_access`): it asks again.
    LocalForget,
    /// A row of the ☕ menu: a mode, or Keep screen unlocked.
    Awake(crate::awake::Pick),
    /// A row of the call menu.
    CallMode(crate::call_mode::Mode),
    /// Slowed work pushed to full speed, or back: its `full_speed::Work::id`.
    FullSpeed(u32),
    /// A task's commands slowed by the user, or no longer (`full_speed`).
    RunSlower,
    /// A row of a city's layers menu.
    CityLayer(crate::city_layers::Pick),
    /// There, the repository's own `config.ts`, which fails: why, and a click opens it.
    RepoConfig,
    /// There, a layer of `config.ts`, by its number (`own_layers`).
    OwnLayer(u16),
    /// One of `MenuOf::Own`'s, by its place.
    Own(u8),
    /// One of `MenuOf::CityPins`, by its place in the read.
    CityPin(u16),
    /// A notice said before, by its number (`notice::Log`): ↵ copies its words.
    Notice(u32),
    /// A task of the space's `▾`: its conversation in front, its workspace on show.
    Task(crate::tasks::TaskId),
    /// An agent's ⋯ in the Agents section: its colour, a place in `theme::IDENTITY`.
    AgentColour(u8),
    /// The conversation's model menu: the task is handed, at the user's next message, to the one
    /// at this place of `Model::talk_agents` (another runner's model, an agent), from a handoff.
    Persona(u8),
    /// The task goes on on the machine at this place of `Model::movers`, its work with it.
    MoveTo(u8),
    /// A worker's task goes on here, its work with it.
    BringBack,
    /// A second agent beside this one: the new-task box, a brief of the task in it (`new_brief`).
    Brief,
    /// A task row's: off the list, never started (`Model::cancels`); or its running agent stopped.
    CancelTask,
    StopAgent,
    /// What its agent did in the desktop's windows (`audit`).
    Steps,
    /// A task that waits to start by itself, at a time or for room: started now.
    StartNow,
    /// A task not started: started on that paired machine.
    StartOn(crate::workers::WorkerId),
    /// A choice of the bar over an agent's file: a place in `Model::front_choices`.
    Front(u8),
    /// The ‹ button's list: the space that many places back, 0 the nearest (`SpaceHistory`).
    Back(u8),
    /// A task row's Set project…: its projects' menu, in the same place.
    SetProject,
    /// Set repository…: opens `MenuOf::TaskRepo`, or `HeadRepo`.
    SetRepo,
    /// A choice there: its place in `Model::project_picks`, and that row's key (as `Start`'s).
    Project(u16, u64),
    /// A task row's priority, 1 most urgent: the inbox sorts by it.
    Priority(u8),
    /// An app of the status bar's apps, at this place of `Model::desktop_apps`:
    /// its levels' menu.
    DesktopApp(u16),
    /// A level of an app's menu: what it grants agents on the desktop.
    Grant(crate::agent_mode::Level),
    /// A paired machine's ⋯: its pairing forgotten, after a question.
    RemoveMachine,
    /// The worker on a provider's machine updated: its row asks.
    SetUpAgain,
    /// A provider's machine's ⋯: it is deleted, after a question.
    DeleteMachine,
    /// The new-task box, that machine picked.
    MachineTask,
    /// What every task on a machine gets in its environment.
    Variables,
    /// A machine's notes, in a viewer: what every task there is told of it.
    MachineMemory,
    /// A machine's desktop, in a pane.
    Desktop,
    /// A login shell on a machine.
    Terminal,
    /// The user's editor on a machine, by its provider's command.
    Editor,
    /// A level of an agent's menu there: what it may do unasked.
    Level(crate::workers::Access),
    /// A choice of a task not started: its place in `Model::start_rows`, and that row's key (another
    /// row at its place closes the menu).
    Start(u16, u64),
    /// A breadcrumb's: a part of the file, by its place in the outline; a changed file, in its review.
    CrumbPart(u16),
    CrumbFile(u16),
}

/// A task row's priorities offered: `P1` to `P5`, and its own past them (`p9` when filed).
pub(crate) const PRIORITIES: std::ops::RangeInclusive<u8> = 1..=5;

/// The levels a task's menu offers: `PRIORITIES`, and its own past them (`p9` when filed).
fn priority_items(own: u8) -> impl Iterator<Item = Item> {
    PRIORITIES.chain((own > *PRIORITIES.end()).then_some(own)).map(Item::Priority)
}

/// How long Snooze's menu snoozes a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// Until its agent's news, as Snooze did alone.
    NeedsYou,
    Hour,
    Hours3,
    /// 09:00 tomorrow, the local clock's.
    Tomorrow,
}

/// Snooze's menu, in its order.
pub const SNOOZE_FOR: [For; 4] = [For::NeedsYou, For::Hour, For::Hours3, For::Tomorrow];

/// A row's Snooze menu: times alone (a row's snooze always has one).
pub const ROW_SNOOZE_FOR: [For; 3] = [For::Hour, For::Hours3, For::Tomorrow];

impl Serialize for Item {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl Item {
    /// Its name in the state: `slot_swap`.
    pub fn name(self) -> &'static str {
        match self {
            Item::Rename => "rename",
            Item::NewFile => "new_file",
            Item::NewFolder => "new_folder",
            Item::Trash => "trash",
            Item::DeleteWorktree => "delete_worktree",
            Item::RemoveMachine => "remove_machine",
            Item::SetUpAgain => "set_up_again",
            Item::DeleteMachine => "delete_machine",
            Item::MachineTask => "machine_task",
            Item::Variables => "variables",
            Item::MachineMemory => "machine_memory",
            Item::Desktop => "desktop",
            Item::Terminal => "terminal",
            Item::Editor => "editor",
            Item::Level(_) => "level",
            Item::LockWorktree => "lock_worktree",
            Item::UnlockWorktree => "unlock_worktree",
            Item::NewWorktree => "new_worktree",
            Item::RepoLimit(_) => "repo_limit",
            Item::HereLimit(_) => "here_limit",
            Item::LimitsOf(_) => "limits_of",
            Item::LimitSettings => "limit_settings",
            Item::LocalFolder => "local_folder",
            Item::FromGitHub => "from_github",
            Item::ProjectsAdd(Add::Project) => "new_project",
            Item::ProjectsAdd(Add::Area) => "new_area",
            Item::ProjectsAdd(Add::Idea) => "new_idea",
            Item::ProjectsAdd(Add::Todo) => "new_todo",
            Item::ProjectsAdd(Add::Folder) => "notes_folder",
            Item::SlotKeep => "slot_keep",
            Item::Stage { back: false } => "to_display_two",
            Item::Stage { back: true } => "from_display_two",
            Item::SlotEdit => "slot_edit",
            Item::SlotLookAgain => "slot_look_again",
            Item::SlotGiveBack => "slot_give_back",
            Item::SlotSwap(_) => "slot_swap",
            Item::SlotResort => "slot_resort",
            Item::SlotClear => "slot_clear",
            Item::Close => "close",
            Item::ExplorerHere => "explorer_here",
            Item::Review => "review",
            Item::Open => "open",
            Item::OpenDiff => "open_diff",
            Item::OpenBelow => "open_below",
            Item::Reveal => "reveal",
            Item::CopyPath => "copy_path",
            Item::TerminalHere => "terminal_here",
            Item::OpenLink => "open_link",
            Item::CopyLink => "copy_link",
            Item::Model(_) => "model",
            Item::Effort(_) => "effort",
            Item::Permission(_) => "permission",
            Item::Base(_) => "base",
            Item::Pr(_) => "pr",
            Item::WholeStack => "whole_stack",
            Item::Tool(section) => section.name(),
            Item::TranscriptShow => "transcript",
            Item::RoutineFile => "routine_file",
            Item::DeleteRoutine => "delete_routine",
            Item::Unpin => "unpin",
            Item::Promote => "promote",
            Item::Archive => "archive",
            Item::DeleteNote => "delete_note",
            Item::DeleteApplet => "delete_app",
            Item::AppletLine(_) => "app_line",
            Item::AppletErrors => "app_errors",
            Item::Discuss => "discuss",
            Item::OpenInBrowser => "open_in_browser",
            Item::Snooze(For::NeedsYou) => "snooze_needs_you",
            Item::Snooze(For::Hour) => "snooze_hour",
            Item::Snooze(For::Hours3) => "snooze_3_hours",
            Item::Snooze(For::Tomorrow) => "snooze_tomorrow",
            Item::Devtools(Axis::Right) => "devtools_right",
            Item::Devtools(Axis::Down) => "devtools_below",
            Item::CookieImport => "cookie_import",
            Item::ProfileRules => "profile_rules",
            Item::LocalForget => "local_forget",
            Item::Awake(_) => "awake",
            Item::CallMode(_) => "call_mode",
            Item::FullSpeed(_) => "full_speed",
            Item::RunSlower => "run_slower",
            Item::CityLayer(_) => "city_layer",
            Item::RepoConfig => "repo_config",
            Item::OwnLayer(_) => "own_layer",
            Item::CityPin(_) => "city_pin",
            Item::Own(_) => "own",
            Item::Notice(_) => "notice",
            Item::Task(_) => "task",
            Item::AgentColour(_) => "agent_colour",
            Item::Persona(_) => "agent",
            Item::MoveTo(_) => "move_to",
            Item::BringBack => "bring_back",
            Item::Brief => "brief",
            Item::CancelTask => "cancel_task",
            Item::StopAgent => "stop_agent",
            Item::Steps => "what_it_did",
            Item::StartNow => "start_now",
            Item::StartOn(_) => "start_on",
            Item::Front(_) => "front",
            Item::CrumbPart(_) => "crumb_part",
            Item::CrumbFile(_) => "crumb_file",
            Item::Back(_) => "back",
            Item::SetProject => "set_project",
            Item::SetRepo => "set_repository",
            Item::NoteSet(Key::Icon) => "note_icon",
            Item::NoteSet(Key::Due) => "note_due",
            Item::NoteSet(Key::Link) => "note_link",
            Item::NotePriority => "note_priority",
            Item::Project(..) => "project",
            Item::Priority(_) => "priority",
            Item::DesktopApp(_) => "desktop_app",
            Item::Grant(_) => "grant",
            Item::Start(..) => "start",
        }
    }

    /// Its words with no title: Swap's other slot by pane (`Model::menu_label` draws what it holds).
    pub fn label(self) -> &'static str {
        match self {
            Item::Rename => "Rename",
            Item::NewFile => "New file…",
            Item::NewFolder => "New folder…",
            Item::Trash => "Move to Trash",
            Item::DeleteWorktree => "Delete worktree…",
            Item::RemoveMachine => "Unpair…",
            Item::SetUpAgain => "Set up again…",
            Item::DeleteMachine => "Delete machine…",
            Item::MachineTask => "New task…",
            Item::Variables => "Variables…",
            Item::MachineMemory => "Memory",
            Item::Desktop => "Open desktop",
            Item::Terminal => "Open terminal",
            Item::Editor => "Open editor",
            Item::Level(access) => access.title(),
            Item::LockWorktree => "Lock worktree",
            Item::UnlockWorktree => "Unlock worktree",
            Item::NewWorktree => "New worktree…",
            Item::RepoLimit(_) | Item::HereLimit(_) | Item::LimitsOf(_) => "Tasks at once",
            Item::LimitSettings => "In settings…",
            Item::LocalFolder => "Local folder…",
            Item::FromGitHub => "From GitHub…",
            Item::ProjectsAdd(Add::Project) => "New project",
            Item::ProjectsAdd(Add::Area) => "New area",
            Item::ProjectsAdd(Add::Idea) => "New idea",
            Item::ProjectsAdd(Add::Todo) => "New to-do",
            Item::ProjectsAdd(Add::Folder) => "Change notes folder…",
            Item::SlotKeep => "Create slot…",
            Item::Stage { back: false } => "Move to display two",
            Item::Stage { back: true } => "Bring back from display two",
            Item::SlotEdit => "Edit slot…",
            Item::SlotLookAgain => "Offer again",
            Item::SlotGiveBack => "Give back the window",
            Item::SlotSwap(_) => "Swap with…",
            Item::SlotResort => "Re-sort by size",
            Item::SlotClear => "Clear slot",
            Item::Close => "Close",
            Item::ExplorerHere => "Open in explorer",
            Item::Review => "Review changes",
            Item::Open => "Open",
            Item::OpenDiff => "Open diff",
            Item::OpenBelow => "Open below",
            Item::Reveal => "Reveal in Finder",
            Item::CopyPath => "Copy path",
            Item::TerminalHere => "Open terminal here",
            Item::OpenLink => "Open link",
            Item::CopyLink => "Copy link",
            Item::Model(_) => "Model",
            Item::Effort(_) => "Effort",
            Item::Permission(_) => "Permission mode",
            Item::Base(_) => "Base",
            Item::Pr(_) => "Pull request",
            Item::WholeStack => "The whole stack",
            Item::Tool(section) => section.label(),
            Item::TranscriptShow => "Transcript",
            Item::RoutineFile => "Open file",
            Item::DeleteRoutine => "Delete routine…",
            Item::Unpin => "Unpin",
            Item::Promote => "Promote to project…",
            Item::Archive => "Archive",
            Item::DeleteNote => "Delete…",
            Item::DeleteApplet => "Delete app…",
            Item::AppletLine(_) => "Take back",
            Item::AppletErrors => "Show errors",
            Item::Discuss => "Discuss",
            Item::OpenInBrowser => "Open in browser",
            Item::Snooze(For::NeedsYou) => "Until it needs you",
            Item::Snooze(For::Hour) => "1 hour",
            Item::Snooze(For::Hours3) => "3 hours",
            Item::Snooze(For::Tomorrow) => "Tomorrow",
            Item::Devtools(Axis::Right) => "Open DevTools right",
            Item::Devtools(Axis::Down) => "Open DevTools below",
            Item::CookieImport => "Import Sign-in from Chrome…",
            Item::ProfileRules => "Agent Permissions…",
            Item::LocalForget => "Ask Again About Local Access",
            Item::Awake(_) => "Stay awake",
            Item::CallMode(_) => "Call mode",
            Item::FullSpeed(_) => "Full speed",
            Item::RunSlower => "Run slower",
            Item::CityLayer(_) => "Layer",
            Item::RepoConfig => "config.ts failed",
            Item::OwnLayer(_) => "Layer of config.ts",
            Item::CityPin(_) => "Pin",
            Item::Own(_) => "Action of config.ts",
            Item::Notice(_) => "Notice",
            Item::Task(_) => "Task",
            Item::AgentColour(_) => "Colour",
            Item::Persona(_) => "Agent",
            Item::MoveTo(_) => "Move to a machine",
            Item::BringBack => "Bring back to this Mac",
            Item::Brief => "Brief another agent…",
            Item::CancelTask => "Cancel task",
            Item::StopAgent => "Stop agent",
            Item::Steps => "What it did",
            Item::StartNow => "Start now",
            Item::StartOn(_) => "Start on a machine",
            Item::Front(_) => "Front",
            Item::CrumbPart(_) => "Part",
            Item::CrumbFile(_) => "File",
            Item::Back(_) => "Back",
            Item::SetProject => "Set project…",
            Item::SetRepo => "Set repository…",
            Item::NoteSet(Key::Icon) => "Icon…",
            Item::NoteSet(Key::Due) => "Due…",
            Item::NoteSet(Key::Link) => "Add link…",
            Item::NotePriority => "Priority…",
            Item::Project(..) => "Project",
            Item::Priority(_) => "Priority",
            Item::DesktopApp(_) => "App",
            Item::Grant(level) => level.label(),
            Item::Start(..) => "Start with",
        }
    }
}

/// How much of a pull request's title its menu row draws.
pub(crate) const MENU_TITLE: usize = 48;

/// Whose menu it is: a row of the bar's, a workspace's item on the top row, …
#[derive(Clone, Debug, PartialEq)]
pub enum MenuOf {
    Row(ListRow),
    Space(WorkbookId),
    /// The Repos section's +.
    ReposAdd,
    /// The Projects section's +.
    ProjectsAdd,
    /// An app pane's or a slot's ⋯ (`slots` on).
    Pane(crate::model::PaneId),
    /// A tab of the tab row, by its id: a right click on it.
    Tab(u32),
    /// A row of explorer `pane`, by its path from the root: a right click on it.
    Explorer(crate::model::PaneId, String),
    /// A link in a reply or a viewer (its pane): a right click on it.
    Link(Target, Option<crate::model::PaneId>),
    /// A conversation's model, at the drawer's foot: open only while that conversation shows.
    Model(crate::talk::Subject),
    /// A task conversation's effort, beside its model: open only while that conversation shows.
    Effort(crate::talk::Subject),
    /// A task not started: its agent, repository or worktree, at its conversation's foot, while it shows.
    Start(crate::tasks::TaskId, StartPick),
    /// A conversation's permission mode, beside its model: open only while that conversation shows.
    Permission(crate::talk::Subject),
    /// The left rail's …: open only while its tools are folded (`Model::rail_folded`).
    RailTools,
    /// The base button of the Changes section's branch group (`b` in list mode).
    ChangesBase,
    /// The base button of a review list, or of the second display's files.
    ReviewBase(At),
    /// A `…` of the stack's strip there: the pull requests from one place to another (`changes::fold`).
    ReviewStack(At, usize, usize),
    /// The strip's `+2`: the pull requests it does not show (`Model::strip_others`).
    ReviewOthers(At),
    /// The pull request button of the Changes section's branch group: the task's and its stack's.
    ChangesPr,
    /// A file pane's title (a viewer's, or a page an agent opened): a click on it.
    Title(crate::model::PaneId),
    /// A breadcrumb of a file pane, by its place (`Model::crumbs`): what is beside it.
    Crumb(crate::model::PaneId, u16),
    /// A task's conversation header's Snooze: while it offers Snooze (`Model::finish`).
    Snooze(crate::tasks::TaskId),
    /// A task row's Snooze: for a time, while its row is listed.
    RowSnooze(crate::tasks::TaskId),
    /// A task row's projects, chosen from its menu's Set project…, while its row is listed.
    TaskProject(crate::tasks::TaskId),
    /// A task's Set repository…, as its row's menu: the repositories a task not started may start in. From its
    /// conversation's ⋯: `HeadRepo`.
    TaskRepo(crate::tasks::TaskId),
    HeadRepo(crate::tasks::TaskId),
    /// A task's conversation header's ⋯: what its row's right click offers.
    Task(crate::tasks::TaskId),
    /// That menu's Set project.
    HeadProject(crate::tasks::TaskId),
    /// That header's `P3 ▾`: the task's priorities alone.
    HeadPriority(crate::tasks::TaskId),
    /// A project's priorities, chosen from its row's Priority…, by its path.
    ProjectPriority(String),
    /// The status bar's ☕.
    Awake,
    /// The status bar's call mode.
    CallMode,
    /// The status bar's task limits: this Mac's, each repository's, and what the settings say of the others.
    Limits,
    /// A repository's limits, by its path, from there: as its name's menu in Repos.
    RepoLimits(String),
    /// The layers button of the city an empty place draws.
    CityLayers(crate::model::city::At),
    /// The pins `pins` of the read `read` of a layer of `config.ts`, drawn as one there: a click on them.
    CityPins {
        at: At,
        layer: u16,
        read: u64,
        pins: Vec<usize>,
        /// ⌘ was held: a page opens in the browser.
        browser: bool,
    },
    /// The status bar's bell: the notices said before (`notice::Log`).
    Notices,
    /// What the row `key` of a section of `config.ts` offers, or with none the section (its header's +), as it was opened:
    /// closed once it offers other things.
    Own {
        id: u16,
        key: Option<String>,
        offers: Vec<crate::model::own_sections::Offer>,
    },
    /// A space's `· 3 ▾` on the top row: its tasks, to put one in front.
    SpaceTasks(Owner),
    /// The top row's ‹: the spaces back, nearest first.
    Back,
    /// The status bar's apps: what each app grants agents on the desktop.
    DesktopApps,
    /// An app's levels, by its `app` (bundle id, else name), chosen from `DesktopApps`.
    DesktopApp(String),
    /// A picker of the bar over an agent's file in viewer `pane`: its runner, model or effort.
    Front(crate::model::PaneId, crate::front::Field),
    /// A paired machine's row in Machines: its ⋯, or a right click.
    Machine(crate::workers::WorkerId),
    /// A provider's machine's row there.
    Host(crate::hosts::HostId),
    /// What an agent may do unasked on a provider's machine: its row under Coding agents.
    Access(crate::hosts::HostId, crate::runner::RunnerId),
}

impl MenuOf {
    /// The choice of a task not started that this menu holds.
    pub(crate) fn start_pick(&self) -> Option<(crate::tasks::TaskId, StartPick)> {
        match self {
            MenuOf::Start(id, pick) => Some((*id, *pick)),
            MenuOf::TaskRepo(id) | MenuOf::HeadRepo(id) => Some((*id, StartPick::Repo)),
            _ => None,
        }
    }
}

impl From<ListRow> for MenuOf {
    fn from(row: ListRow) -> Self {
        MenuOf::Row(row)
    }
}

/// The open menu: whose row, the item the keys are on (none until a key moves, when a click
/// opened it), and where its … was drawn when it opened.
#[derive(Clone, Debug, PartialEq)]
pub struct RowMenu {
    pub row: MenuOf,
    pub selected: Option<usize>,
    pub dots: Option<Rect>,
    /// Its items when it opened: a change under it (a slot's Offer again going) closes it, so
    /// the keys' place never lands on another item.
    pub items: Vec<Item>,
}

/// What a key does while a menu is open: ↓ ↑ move, ↵ takes the item the keys are on, any other
/// key closes the menu and does nothing else.
pub fn menu_key(key: &str) -> Action {
    match key {
        "down" => Action::RowMenuMove { delta: 1 },
        "up" => Action::RowMenuMove { delta: -1 },
        "enter" => Action::RowMenuChoose { index: None },
        _ => Action::RowMenuClose,
    }
}

/// As `menu_key`, in a breadcrumb's list: vim's keys too, and ← → (`h` `l`) go along the path.
pub fn crumb_key(pane: crate::model::PaneId, at: u16, key: &str) -> Action {
    let along = |at: u16| Action::RowMenu { row: MenuOf::Crumb(pane, at), dots: None, keys: true };
    match key {
        "j" => menu_key("down"),
        "k" => menu_key("up"),
        "h" | "left" if at == 0 => Action::RowMenuMove { delta: 0 },
        "h" | "left" => along(at - 1),
        "l" | "right" => along(at + 1),
        key => menu_key(key),
    }
}

/// Tells a project from another at its place, once the list under an open menu changed.
fn pick_key(name: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

impl Model {
    /// Whose menu is open, without building its items.
    pub fn row_menu_of(&self) -> Option<&MenuOf> {
        self.row_menu.as_ref().map(|menu| &menu.row)
    }

    /// The open menu and its items.
    pub fn row_menu(&self) -> Option<(&RowMenu, Vec<Item>)> {
        self.row_menu.as_ref().map(|menu| (menu, self.menu_items(&menu.row)))
    }

    /// What a menu offers now: a row's by its kind; the transcript's Pause while it runs, Resume
    /// while paused, none while it starts or with none shown.
    pub fn menu_items(&self, of: &MenuOf) -> Vec<Item> {
        let items: &[Item] = match of {
            // Any checkout: its explorer, and its change (`review`); a linked worktree, never a
            // repository's own folder: lock or unlock it, and, last as in every menu, delete it.
            MenuOf::Row(ListRow::Repo(path)) => {
                let mut items = vec![Item::ExplorerHere, Item::Review];
                if let Some((_, worktree)) = self.linked_worktree(path) {
                    let lock = if worktree.locked { Item::UnlockWorktree } else { Item::LockWorktree };
                    items.extend([lock, Item::DeleteWorktree]);
                }
                return items;
            }
            // Its limit only for one the settings name as itself: a group's, and `OTTOSPACE_REPOS`', have no entry to keep it in.
            MenuOf::Row(ListRow::RepoHead(path)) | MenuOf::RepoLimits(path) => {
                let own = !self.repo_dirs.fixed && self.repo_dirs.dirs.iter().any(|dir| dir.path == *path);
                let picks = if own { limit_picks(self.repo_most(path)) } else { Vec::new() };
                // The limits' own list, from the status bar: no worktree there.
                let new = matches!(of, MenuOf::Row(_)).then_some(Item::NewWorktree);
                return new.into_iter().chain(picks.into_iter().map(Item::RepoLimit)).collect();
            }
            // The explorer's own folder; one in it; a file; a link (shown, never read through).
            MenuOf::Explorer(pane, path) if path.is_empty() => match self.explorer(*pane) {
                Some(_) => &[Item::NewFile, Item::NewFolder, Item::TerminalHere, Item::Reveal, Item::CopyPath],
                None => &[],
            },
            MenuOf::Explorer(pane, path) => {
                let row = self.explorer(*pane).and_then(|e| e.rows().into_iter().find(|row| row.path == *path));
                match row {
                    Some(row) if row.link => &[Item::CopyPath],
                    Some(row) if row.dir => &[
                        Item::NewFile,
                        Item::NewFolder,
                        Item::TerminalHere,
                        Item::Rename,
                        Item::Reveal,
                        Item::CopyPath,
                        Item::Trash,
                    ],
                    // A changed file (`review`): its diff too.
                    Some(row) if crate::explorer::diffable(&row) => &[
                        Item::Open,
                        Item::OpenDiff,
                        Item::OpenBelow,
                        Item::Rename,
                        Item::Reveal,
                        Item::CopyPath,
                        Item::Trash,
                    ],
                    Some(_) => &[Item::Open, Item::OpenBelow, Item::Rename, Item::Reveal, Item::CopyPath, Item::Trash],
                    None => &[],
                }
            }
            // A web page: open or copy; a file: its path copied (its click reveals it).
            MenuOf::Link(Target::Web(_), _) => &[Item::OpenLink, Item::CopyLink],
            MenuOf::Link(Target::File(_) | Target::Page(_), _) => &[Item::CopyPath],
            MenuOf::Row(ListRow::Routine(name)) if self.routines.listed.iter().any(|r| r.name == *name) => {
                match self.routines.changed(name) {
                    Some(_) => &[Item::RoutineFile, Item::OpenDiff, Item::DeleteRoutine],
                    None => &[Item::RoutineFile, Item::DeleteRoutine],
                }
            }
            // A resource's front matter is its own: it has no more than a file.
            MenuOf::Row(ListRow::ProjectEntry(path)) if self.projects.entry(path).is_some() => {
                let sets =
                    [Item::NoteSet(Key::Icon), Item::NotePriority, Item::NoteSet(Key::Due), Item::NoteSet(Key::Link)];
                let unpin = self.projects.placed.contains(path).then_some(Item::Unpin);
                return sets.into_iter().chain(unpin).chain([Item::Archive, Item::DeleteNote]).collect();
            }
            // None last, as a task's levels come first.
            MenuOf::ProjectPriority(_) => return [1, 2, 3, 0].map(Item::Priority).to_vec(),
            MenuOf::Row(ListRow::ProjectFile(path)) if self.projects.is_idea(path) => {
                &[Item::Promote, Item::Archive, Item::DeleteNote]
            }
            MenuOf::Row(ListRow::ProjectEntry(_) | ListRow::ProjectFile(_)) => &[Item::Archive, Item::DeleteNote],
            MenuOf::Row(ListRow::RoutineRun(task)) if self.routine_of_run(*task).is_some() => &[Item::Discuss],
            // A repository's is a file of its checkout: git's to remove.
            MenuOf::Row(ListRow::Applet(id)) if self.applets.listed.iter().any(|app| app.id == *id) => {
                let lines = self.applet_items(id);
                let delete = self.applets.owns(id).then_some(Item::DeleteApplet);
                return std::iter::once(Item::Discuss).chain(lines).chain(delete).collect();
            }
            MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id) if let Some(task) = self.tasks.get(*id) => {
                let levels = priority_items(task.priority);
                let project = (!self.project_picks().is_empty()).then_some(Item::SetProject);
                let repo = (self.start_rows(*id, StartPick::Repo).len() > 1).then_some(Item::SetRepo);
                return (self.waits_to_start(*id).then_some(Item::StartNow).into_iter())
                    .chain(self.starters(*id).into_iter().map(|w| Item::StartOn(w.id)))
                    .chain([Item::Rename])
                    .chain(self.briefable(*id).then_some(Item::Brief))
                    .chain(self.audited(*id).then_some(Item::Steps))
                    .chain(self.full_speed.listed.iter().map(|work| Item::FullSpeed(*work)))
                    .chain(project)
                    .chain(repo)
                    .chain(levels)
                    .chain(self.slowable(*id).then_some(Item::RunSlower))
                    .chain(self.move_items(*id))
                    .chain(self.cancels(*id).then_some(Item::CancelTask))
                    .chain(self.can_stop(*id).then_some(Item::StopAgent))
                    // The conversation's own ⋯: its pane, to the second display and back.
                    .chain(matches!(of, MenuOf::Task(_)).then(|| self.stage_talk(*id)).flatten())
                    .collect();
            }
            MenuOf::HeadPriority(id) => {
                return self.tasks.get(*id).into_iter().flat_map(|task| priority_items(task.priority)).collect();
            }
            // None first, then each.
            MenuOf::TaskProject(_) | MenuOf::HeadProject(_) => {
                let picks = self.project_picks();
                let keys = picks.iter().map(|name| pick_key(name));
                let rows = std::iter::once(0).filter(|_| !picks.is_empty()).chain(keys);
                return (0..=u16::MAX).zip(rows).map(|(at, key)| Item::Project(at, key)).collect();
            }
            MenuOf::Row(ListRow::Agent(_)) => return (0..crate::tasks::COLOURS).map(Item::AgentColour).collect(),
            MenuOf::Row(_) | MenuOf::Task(_) => &[],
            // On the top row: Rename.
            MenuOf::Space(_) => &[Item::Rename],
            MenuOf::Tab(_) => &[Item::Rename, Item::Close],
            MenuOf::ReposAdd => &[Item::LocalFolder, Item::FromGitHub],
            MenuOf::ProjectsAdd => {
                return [Add::Project, Add::Area, Add::Idea, Add::Todo, Add::Folder].map(Item::ProjectsAdd).to_vec();
            }
            // None over a question its row asks: its ⋯ is not drawn then.
            MenuOf::Machine(id) if self.hosts.asked != Some(Ask::Remove(*id)) => match self.takes_new_task(*id) {
                true => &[Item::MachineTask, Item::MachineMemory, Item::RemoveMachine],
                false => &[Item::MachineMemory, Item::RemoveMachine],
            },
            MenuOf::Host(id) if !self.hosts.asks_of(id) => {
                let worker = self.host_worker(id).map(|w| w.id);
                if worker.is_some_and(|w| self.hosts.asked == Some(Ask::Remove(w))) {
                    return Vec::new();
                }
                let acts = [
                    worker.map(|_| (Item::SetUpAgain, Ask::Connect(id.clone()))),
                    worker.map(|w| (Item::RemoveMachine, Ask::Remove(w))),
                    Some((Item::DeleteMachine, Ask::Delete(id.clone()))),
                ];
                let acts = acts.into_iter().flatten().filter(|(_, ask)| self.host_may(ask)).map(|(item, _)| item);
                let first = [
                    worker.is_some_and(|w| self.takes_new_task(w)).then_some(Item::MachineTask),
                    self.host_desktop(id).then_some(Item::Desktop),
                    self.host_runs(id).then_some(Item::Terminal),
                    self.host_may(&Ask::Editor(id.clone())).then_some(Item::Editor),
                    self.host_varies(id).then_some(Item::Variables),
                    worker.map(|_| Item::MachineMemory),
                ];
                return first.into_iter().flatten().chain(acts).collect();
            }
            MenuOf::Access(id, runner) if !self.hosts.asks_of(id) && self.host_levels(id, *runner) => {
                let levels = self.host_worker(id).map(|w| w.offers(*runner));
                return levels.into_iter().flatten().map(Item::Level).collect();
            }
            MenuOf::Machine(_) | MenuOf::Host(_) | MenuOf::Access(..) => &[],
            MenuOf::RailTools => {
                let tools = self.sections().into_iter().filter(|s| s.tool()).map(Item::Tool);
                return tools.chain(self.rail_transcript().then_some(Item::TranscriptShow)).collect();
            }
            MenuOf::ChangesBase | MenuOf::ReviewBase(_) => {
                let Some(root) = self.menu_checkout(of) else { return Vec::new() };
                let count = self.base_choices(root).len().min(u8::MAX.into());
                return (0..count as u8).map(Item::Base).collect();
            }
            MenuOf::ReviewStack(_, from, to) => {
                let chips = self.menu_checkout(of).map(|root| self.stack_strip(root)).unwrap_or_default();
                let folded = chips.iter().take(*to + 1).skip(*from);
                return folded.filter_map(|chip| chip.number).map(Item::Pr).collect();
            }
            MenuOf::ReviewOthers(_) => {
                let Some(root) = self.menu_checkout(of) else { return Vec::new() };
                return self.strip_others(root).iter().map(|pr| Item::Pr(pr.number)).collect();
            }
            MenuOf::ChangesPr => {
                let Some(root) = self.changes_root() else { return Vec::new() };
                let whole = (!self.stack_strip(root).is_empty()).then_some(Item::WholeStack);
                return self.stack_prs(root).iter().map(|pr| Item::Pr(pr.number)).chain(whole).collect();
            }
            MenuOf::Snooze(id) if self.finish(&crate::talk::Subject::Task(*id)).is_some_and(|b| b.snooze) => {
                return SNOOZE_FOR.into_iter().map(Item::Snooze).collect();
            }
            MenuOf::Snooze(_) => &[],
            MenuOf::RowSnooze(id) if self.tasks.get(*id).is_some_and(|task| task.undone()) => {
                return ROW_SNOOZE_FOR.into_iter().map(Item::Snooze).collect();
            }
            MenuOf::RowSnooze(_) => &[],
            MenuOf::Awake => return crate::awake::PICKS.map(Item::Awake).to_vec(),
            MenuOf::Limits => return self.limit_items(),
            MenuOf::CallMode => {
                let works = self.full_speed.listed.iter().map(|id| Item::FullSpeed(*id));
                return crate::call_mode::PICKS.into_iter().map(Item::CallMode).chain(works).collect();
            }
            MenuOf::CityLayers(at) => {
                // Under heat the files a change leaves alone are solid: it is their colour.
                let heated = self.menu_heated(of);
                let picks = self
                    .city_layers
                    .picks()
                    .filter(|pick| !heated || !matches!(pick, crate::city_layers::Pick::Rest(_)));
                let dir = self.empty_folder(*at).unwrap_or_default();
                let own = self.own_layers_at(dir).into_iter().map(|own| Item::OwnLayer(own.id));
                let failed = self.repo_layers_failed(dir).map(|_| Item::RepoConfig);
                return picks.map(Item::CityLayer).chain(own).chain(failed).collect();
            }
            MenuOf::Own { offers, .. } => return (0..offers.len() as u8).map(Item::Own).collect(),
            MenuOf::CityPins { pins, .. } => return pins.iter().map(|pin| Item::CityPin(*pin as u16)).collect(),
            MenuOf::Notices => return self.notice_log.listed().map(Item::Notice).collect(),
            MenuOf::DesktopApps => return (0..self.desktop.listed.len() as u16).map(Item::DesktopApp).collect(),
            MenuOf::DesktopApp(_) => return Level::ALL.map(Item::Grant).to_vec(),
            MenuOf::SpaceTasks(of) => return self.space_picks(of).into_iter().map(Item::Task).collect(),
            MenuOf::Back => return (0..self.history_back().len().min(u8::MAX.into()) as u8).map(Item::Back).collect(),
            MenuOf::Model(subject) => {
                let shown = self.talk_lane().as_ref() == Some(subject);
                let count = if shown { self.talk_models(subject).len().min(u8::MAX.into()) } else { 0 };
                // The agents first (their colours), then its runner's models, then the other runner's.
                let list = if shown { self.talk_agents(subject) } else { Vec::new() };
                let all = list.len().min(u8::MAX.into()) as u8;
                let agents = (list.iter().filter(|to| to.colour.is_some()).count().min(u8::MAX.into()) as u8).min(all);
                return (0..agents)
                    .map(Item::Persona)
                    .chain((0..count as u8).map(Item::Model))
                    .chain((agents..all).map(Item::Persona))
                    .chain(subject.task().filter(|_| shown).into_iter().flat_map(|id| self.move_items(id)))
                    .collect();
            }
            MenuOf::Front(pane, field) => {
                let count = self.front_choices(*pane, *field).len().min(u8::MAX.into());
                return (0..count as u8).map(Item::Front).collect();
            }
            MenuOf::Effort(subject) => {
                let shown = self.talk_lane().as_ref() == Some(subject);
                let levels = if shown { self.talk_efforts(subject).len().min(usize::from(u8::MAX) - 1) } else { 0 };
                let count = if levels == 0 { 0 } else { levels + 1 };
                return (0..count as u8).map(Item::Effort).collect();
            }
            MenuOf::Start(id, pick) => {
                let of = crate::talk::Subject::Task(*id);
                let shown = self.talk.as_ref().is_some_and(|talk| talk.open && talk.task == of);
                let rows = if shown { self.start_rows(*id, *pick) } else { Vec::new() };
                return (0..=u16::MAX).zip(&rows).map(|(at, row)| Item::Start(at, row.key())).collect();
            }
            MenuOf::TaskRepo(id) | MenuOf::HeadRepo(id) => {
                let rows = self.start_rows(*id, StartPick::Repo);
                return (0..=u16::MAX).zip(&rows).map(|(at, row)| Item::Start(at, row.key())).collect();
            }
            MenuOf::Permission(subject) => {
                let shown = self.talk_lane().as_ref() == Some(subject);
                let count = if shown && self.talk_modes(subject) { Permission::ALL.len() } else { 0 };
                return (0..count as u8).map(Item::Permission).collect();
            }
            // A slot's acts, with Swap and Re-sort among its app's; an app pane's: keep it as one.
            MenuOf::Pane(id) if self.slots.contains_key(id) => return self.slot_items(*id),
            MenuOf::Pane(id) => match self.pane(*id).map(|pane| &pane.kind) {
                Some(Kind::App { .. }) => &[Item::SlotKeep],
                // A page with no address yet has no DevTools (`web_tools_of`).
                Some(Kind::Web { url, .. }) if url.is_empty() => &[Item::CookieImport, Item::ProfileRules],
                Some(Kind::Web { .. }) if self.local_kept.contains(id) => &[
                    Item::Devtools(Axis::Right),
                    Item::Devtools(Axis::Down),
                    Item::CookieImport,
                    Item::ProfileRules,
                    Item::LocalForget,
                ],
                Some(Kind::Web { .. }) => {
                    &[Item::Devtools(Axis::Right), Item::Devtools(Axis::Down), Item::CookieImport, Item::ProfileRules]
                }
                _ => {
                    let lines = self.menu_applet(of).into_iter().flat_map(|id| self.applet_items(id));
                    return lines.chain(self.stage_item(*id)).collect();
                }
            },
            MenuOf::Crumb(pane, at) => return self.crumb_items(*pane, *at),
            // Its file's path copied or shown in Finder; a page or a picture also opened in the browser.
            MenuOf::Title(id) => match self.title_path(*id) {
                Some((path, page)) if page || crate::viewer::shows(path) == crate::viewer::Shows::Image => {
                    &[Item::CopyPath, Item::Reveal, Item::OpenInBrowser]
                }
                Some(_) => &[Item::CopyPath, Item::Reveal],
                None => &[],
            },
        };
        let mut items = items.to_vec();
        // To the second display and back.
        if let MenuOf::Pane(id) = of {
            items.extend(self.stage_item(*id));
        }
        items
    }

    /// The app a menu is of: its row's, or its pane's.
    pub fn menu_applet<'a>(&'a self, of: &'a MenuOf) -> Option<&'a str> {
        match of {
            MenuOf::Row(ListRow::Applet(id)) => Some(id),
            MenuOf::Pane(pane) => match &self.pane(*pane)?.kind {
                Kind::Page { page: crate::model::web::Page::App { id } } => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    fn applet_items(&self, id: &str) -> impl Iterator<Item = Item> + use<> {
        let errors = self.applets.listed.iter().any(|app| app.id == id && app.about.errors);
        let lines = (0..self.applets.answered(id).len()).map(Item::AppletLine);
        errors.then_some(Item::AppletErrors).into_iter().chain(lines)
    }

    /// A slot's menu: Edit slot…, Offer again (while it passed over any), Give back the window
    /// (while filled), Swap with… each other slot of its app on the tab on show (one of the two
    /// holds a window), Re-sort by size (when it can: `Model::slot_resorts`), Clear slot.
    fn slot_items(&self, id: crate::model::PaneId) -> Vec<Item> {
        let filled = |id| matches!(self.pane(id).map(|pane| &pane.kind), Some(Kind::App { .. }));
        let passed = self.slots.get(&id).is_some_and(|run| !run.declined.is_empty());
        let group = self.slot_group(id);
        let mut items = vec![Item::SlotEdit];
        items.extend(passed.then_some(Item::SlotLookAgain));
        items.extend(filled(id).then_some(Item::SlotGiveBack));
        let others = group.iter().copied().filter(|other| *other != id && (filled(id) || filled(*other)));
        items.extend(others.map(Item::SlotSwap));
        items.extend(self.slot_resorts(id).then_some(Item::SlotResort));
        items.push(Item::SlotClear);
        items
    }

    /// An item's words as drawn. Swap names what the other slot holds (its window's title: drawn,
    /// never in the state), or `Swap` alone with two slots of the app; Re-sort names the app.
    pub fn menu_label(&self, item: Item) -> String {
        // Its list, up to a review's every file, not read again for each of its items.
        if let Some(MenuOf::Crumb(pane, at)) = self.row_menu.as_ref().map(|menu| &menu.row) {
            return self.crumb_label(*pane, *at, item);
        }
        let Some((menu, items)) = self.row_menu() else { return item.label().into() };
        let swaps = items.iter().filter(|item| matches!(item, Item::SlotSwap(_))).count();
        let app = match menu.row {
            MenuOf::Pane(id) => self.slots.get(&id).map(|run| run.name.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        match item {
            Item::SlotSwap(_) if swaps == 1 => "Swap".into(),
            Item::SlotSwap(other) => match self.pane(other).map(|pane| &pane.kind) {
                Some(Kind::App { title, .. }) => format!("Swap with “{title}”"),
                _ => "Swap with the empty slot".into(),
            },
            // One of `config.ts` by its own title: drawn, never in the state.
            Item::Tool(section) => self.section_title(section).into(),
            Item::SlotResort => format!("Re-sort {app} windows by size"),
            // Its short name; the one it runs on checked: `✓ opus-5.5`.
            Item::Model(at) => {
                let MenuOf::Model(subject) = &menu.row else { return String::new() };
                let Some(id) = self.talk_models(subject).get(usize::from(at)) else { return String::new() };
                let on = self.talk_on(subject, id);
                let next = self.chat(subject).is_some_and(|chat| chat.model_next.as_ref() == Some(id));
                let short = self.model_label(self.runner_of(subject), id);
                match (on, next) {
                    (true, _) => format!("✓ {short}"),
                    (_, true) => format!("{short}{NEXT_TURN}"),
                    _ => short,
                }
            }
            // A mode, the one it is in checked: `✓ auto`.
            Item::Permission(at) => {
                let MenuOf::Permission(subject) = &menu.row else { return String::new() };
                let Some(mode) = Permission::ALL.get(usize::from(at)) else { return String::new() };
                let on = self.talk_mode(subject).as_deref().and_then(Permission::named) == Some(*mode);
                let next = self.mode_next(subject) == Some(*mode);
                format!("{}{}{}", if on { "✓ " } else { "" }, mode.label(), if next { NEXT_TURN } else { "" })
            }
            // A level, the task's pick checked; first its own with no pick: `Default · high`.
            Item::Effort(at) => {
                let MenuOf::Effort(subject) = &menu.row else { return String::new() };
                let (picked, own) = self.talk_effort_picks(subject);
                let level = usize::from(at).checked_sub(1).and_then(|at| self.talk_efforts(subject).get(at).cloned());
                let check = if level == picked { "✓ " } else { "" };
                match level {
                    Some(level) => format!("{check}{level}"),
                    None => format!("{check}Default · {}", own.as_deref().unwrap_or("the CLI's")),
                }
            }
            // Its words and why, the base read now checked: `✓ With all under it · #683–#685 vs main`.
            Item::Base(at) => {
                let Some(root) = self.menu_checkout(&menu.row) else { return String::new() };
                let Some(choice) = self.base_choices(root).into_iter().nth(usize::from(at)) else {
                    return String::new();
                };
                let pick = self.change_pick(root);
                let on = pick.and_then(|pick| pick.base.as_ref()) == choice.base.as_ref();
                let on = on && !pick.is_some_and(|pick| pick.whole);
                let check = if on { "✓ " } else { "" };
                format!("{check}{} · {}", choice.label, choice.why)
            }
            // Its number and title, the one shown checked: `✓ #991 Filling an empty tab closes…`.
            // Its time on the clock: `Tomorrow 09:00`.
            Item::Snooze(For::Tomorrow) => match crate::later::Clock::Tomorrow.at(self.now, &self.zone) {
                Some(at) => format!("Tomorrow {}", crate::calendar::clock(at, self.zone.at(at))),
                None => item.label().into(),
            },
            Item::WholeStack => {
                let whole = self.menu_checkout(&menu.row).is_some_and(|root| self.whole_at(root).is_some());
                format!("{}The whole stack · as one change", if whole { "✓ " } else { "" })
            }
            Item::Pr(number) => {
                let Some(root) = self.menu_checkout(&menu.row) else { return String::new() };
                let Some(pr) = self.stack_prs(root).into_iter().find(|pr| pr.number == number) else {
                    return String::new();
                };
                let whole = self.change_pick(root).is_some_and(|pick| pick.whole);
                let check =
                    if !whole && self.shown_pr(root).map(|shown| shown.number) == Some(number) { "✓ " } else { "" };
                let title = crate::ax::truncate(pr.title.as_deref().unwrap_or_default(), MENU_TITLE);
                format!("{check}#{number} {title}").trim_end().to_string()
            }
            Item::Awake(pick) => {
                let agents = self.agents();
                self.awake.label(pick, self.now, (agents.working, agents.background), self.awake_due())
            }
            Item::CallMode(pick) => self.call_mode.label(pick),
            // By name where it stands beside others.
            Item::FullSpeed(id) => self.pace_label(id, menu.row == MenuOf::CallMode),
            Item::RunSlower if Self::menu_task(&menu.row).is_some_and(|id| self.slower(id)) => {
                format!("✓ {}", item.label())
            }
            // A layer's heat is that city's ground: none of these is.
            Item::CityLayer(pick) if pick.ground() && self.menu_heated(&menu.row) => pick.name().into(),
            Item::CityLayer(pick) => self.city_layers.label(pick),
            // Under no heading here: whose it is, said.
            Item::OwnLayer(id) => {
                let MenuOf::CityLayers(at) = &menu.row else { return String::new() };
                let on = self.empty_folder(*at).is_some_and(|dir| self.city_layer_on(dir, id).is_some());
                let own = self.own_layer(id);
                let title = own.map(|own| own.layer.title.as_str()).unwrap_or_default();
                let of = own.and_then(|own| self.repos.iter().find(|repo| Some(repo.path.as_str()) == own.repo));
                let of = of.map_or("config.ts", |repo| &repo.name);
                format!("{}{of}: {title}", if on { "✓ " } else { "" })
            }
            Item::RepoConfig => {
                let MenuOf::CityLayers(at) = &menu.row else { return String::new() };
                let dir = self.empty_folder(*at).unwrap_or_default();
                let (repo, failed) = (self.layers_repo(dir), self.repo_layers_failed(dir));
                let Some((repo, (_, why))) = repo.zip(failed) else { return String::new() };
                crate::ax::truncate(&format!("{}: failed: {why}", repo.name), MENU_TITLE)
            }
            Item::CityPin(at) => {
                let MenuOf::CityPins { at: city, layer, pins, .. } = &menu.row else { return String::new() };
                let on = self.empty_folder(*city).and_then(|dir| self.city_layer_on(dir, *layer));
                let Some(on) = on else { return String::new() };
                let pin = on.pins.get(usize::from(at));
                let all = || pins.iter().filter_map(|pin| on.pins.get(*pin));
                pin.map(|pin| crate::ax::truncate(&pin.told(all()), MENU_TITLE)).unwrap_or_default()
            }
            // The user's words: drawn, never in the state.
            Item::Own(at) => {
                let MenuOf::Own { offers, .. } = &menu.row else { return String::new() };
                offers.get(usize::from(at)).map(|offer| offer.title.clone()).unwrap_or_default()
            }
            Item::Notice(n) => self.notice_log.get(n).map(|past| past.line(&self.zone)).unwrap_or_default(),
            // Its name and level: `Slack · See`.
            Item::DesktopApp(at) => self
                .desktop
                .listed
                .get(usize::from(at))
                .map(|(app, name)| format!("{name} · {}", self.desktop_level(app).word()))
                .unwrap_or_default(),
            // The agent's own checked, one asked first with its `…`: `✓ Ask first`, `Full access…`.
            Item::Level(to) => {
                let MenuOf::Access(id, runner) = &menu.row else { return String::new() };
                let Some(worker) = self.host_worker(id) else { return String::new() };
                let had = worker.access(*runner) == to;
                let asks = if !had && worker.level_asks(*runner, to).is_some() { "…" } else { "" };
                format!("{}{}{asks}", if had { "✓ " } else { "" }, item.label())
            }
            // The app's own checked: `✓ See`.
            Item::Grant(level) => {
                let MenuOf::DesktopApp(app) = &menu.row else { return String::new() };
                let check = if self.desktop_level(app) == level { "✓ " } else { "" };
                // Without `desktop_act`, Act says it only sees.
                let sees = !self.features.on(crate::features::Feature::DesktopAct);
                let note = if level == Level::Act && sees { crate::model::desktop::ACT_LATER } else { "" };
                format!("{check}{}{note}", item.label())
            }
            // Its title, the one in front checked, its worktree where the space's are apart:
            // `✓ Fix the zoom · swift-robin`.
            Item::Task(id) => {
                let MenuOf::SpaceTasks(of) = &menu.row else { return String::new() };
                let Some(task) = self.tasks.get(id) else { return String::new() };
                let check = if self.front(of) == Some(id) { "✓ " } else { "" };
                let title = crate::ax::truncate(&task.title, MENU_TITLE);
                let place = self.worktree_label(id).map(|name| format!(" · {name}")).unwrap_or_default();
                format!("{check}{title}{place}")
            }
            Item::CrumbPart(_) | Item::CrumbFile(_) => String::new(),
            Item::Front(at) => {
                let MenuOf::Front(pane, field) = &menu.row else { return String::new() };
                self.front_label(*pane, *field, at)
            }
            // Its colour's name, the agent's own checked: `✓ teal`.
            Item::AgentColour(colour) => {
                let MenuOf::Row(ListRow::Agent(key)) = &menu.row else { return String::new() };
                let name = crate::theme::IDENTITY_NAMES.get(usize::from(colour)).copied().unwrap_or_default();
                let on = self.personas().iter().any(|p| p.key() == *key && p.colour == colour);
                if on { format!("✓ {name}") } else { name.to_string() }
            }
            // A handover's name, the task's own checked, one picked waiting: `✓ worker`,
            // `bob · next message`, `codex · gpt-6-astra`.
            Item::Persona(at) => {
                let MenuOf::Model(subject @ crate::talk::Subject::Task(id)) = &menu.row else { return String::new() };
                let Some(to) = self.talk_agents(subject).into_iter().nth(usize::from(at)) else {
                    return String::new();
                };
                let next = self.handing(*id).is_some_and(|handing| handing.to.key == to.key);
                match (self.handover_own(*id, &to.key), next) {
                    (true, _) => format!("✓ {}", to.name),
                    (_, true) => format!("{} · next message", to.name),
                    _ => to.name,
                }
            }
            Item::MoveTo(at) => {
                let to = Self::menu_task(&menu.row).and_then(|id| self.movers(id).into_iter().nth(usize::from(at)));
                to.map(|w| format!("Move to {}", w.name)).unwrap_or_default()
            }
            Item::StartOn(worker) => {
                let on = self.workers.iter().find(|w| w.id == worker);
                on.map(|w| format!("Start on {}", w.name)).unwrap_or_default()
            }
            // Its level, the task's own checked: `✓ P3 · default`.
            Item::Priority(level) if let MenuOf::ProjectPriority(path) = &menu.row => {
                let own = self.projects.entry(path).and_then(|p| p.front.priority).unwrap_or(0);
                let name = if level == 0 { "No priority".into() } else { format!("P{level}") };
                format!("{}{name}", if own == level { "✓ " } else { "" })
            }
            Item::Priority(level) => {
                let Some(id) = Self::menu_task(&menu.row) else { return String::new() };
                let on = self.tasks.get(id).is_some_and(|task| task.priority == level);
                let note = match level {
                    1 => " · urgent",
                    3 => " · default",
                    _ => "",
                };
                format!("{}P{level}{note}", if on { "✓ " } else { "" })
            }
            // `✓ no task limit`, `3 tasks at once`.
            Item::RepoLimit(most) => {
                let (MenuOf::Row(ListRow::RepoHead(path)) | MenuOf::RepoLimits(path)) = &menu.row else {
                    return String::new();
                };
                let on = if self.repo_most(path) == most { "✓ " } else { "" };
                format!("{on}{}", at_once(most))
            }
            Item::HereLimit(most) => {
                let on = if self.limits.working == most { "✓ " } else { "" };
                format!("{on}{}", at_once(most))
            }
            Item::LimitsOf(at) => self.repo_limit_said(at).unwrap_or_default(),
            Item::LimitSettings => self.limits_elsewhere(),
            // Its name, the task's own checked: `✓ atlas`.
            Item::Project(at, _) => {
                let (MenuOf::TaskProject(id) | MenuOf::HeadProject(id)) = &menu.row else { return String::new() };
                let own = self.tasks.get(*id).and_then(|task| task.project.as_deref()).map(str::to_lowercase);
                let name = usize::from(at).checked_sub(1).and_then(|at| self.project_picks().into_iter().nth(at));
                let on = own == name.as_deref().map(str::to_lowercase);
                format!("{}{}", if on { "✓ " } else { "" }, name.as_deref().unwrap_or("no project"))
            }
            // Its name, the task's own checked: `✓ codex`.
            Item::Start(at, _) => {
                let Some((id, pick)) = menu.row.start_pick() else { return String::new() };
                let Some(row) = self.start_rows(id, pick).into_iter().nth(usize::from(at)) else {
                    return String::new();
                };
                format!("{}{}", if row.on { "✓ " } else { "" }, row.name)
            }
            // e.g. `Take back: read api.example.com`; one refused: `Ask again: …`.
            Item::AppletLine(at) => {
                let Some(id) = self.menu_applet(&menu.row) else { return String::new() };
                let answers = self.applets.answered(id);
                let Some(answer) = answers.get(at) else { return String::new() };
                let all = if self.applets.repositories.contains_key(id) { ", all worktrees" } else { "" };
                format!("{}: {}{all}", if answer.allowed { "Take back" } else { "Ask again" }, answer.line.words())
            }
            // The space's name: `bug-we-should-consider`.
            Item::Back(at) => {
                self.history_back().nth(usize::from(at)).map(|of| self.space_title(of)).unwrap_or_default()
            }
            item => item.label().into(),
        }
    }

    /// Whether `of`'s menu can be open: its row is listed, or the transcript is shown; and it offers something.
    fn menu_there(&self, of: &MenuOf) -> bool {
        let there = match of {
            MenuOf::Row(ListRow::Task(id)) | MenuOf::RowSnooze(id) | MenuOf::TaskProject(id) | MenuOf::TaskRepo(id) => {
                self.task_listed(*id)
            }
            MenuOf::Row(row) => self.list_rows().contains(row),
            MenuOf::Task(id) | MenuOf::HeadProject(id) | MenuOf::HeadRepo(id) | MenuOf::HeadPriority(id) => {
                self.talk.as_ref().is_some_and(|talk| talk.open && self.hosted(&talk.task).task() == Some(*id))
            }
            MenuOf::ProjectPriority(path) => {
                self.projects.entry(path).is_some() && self.list_rows().contains(&ListRow::ProjectEntry(path.clone()))
            }
            MenuOf::Space(id) => self.shown_spaces().iter().any(|space| space.of == Owner::Workbook { id: *id }),
            MenuOf::Model(_)
            | MenuOf::Effort(_)
            | MenuOf::Start(..)
            | MenuOf::Permission(_)
            | MenuOf::Snooze(_)
            | MenuOf::Back
            | MenuOf::Awake
            | MenuOf::CallMode
            | MenuOf::Limits
            | MenuOf::RepoLimits(_) => true,
            // Not over the side rail's map.
            MenuOf::CityLayers(At::Rail) => self.rail_page() == Some(Page::City),
            MenuOf::CityLayers(at) => self.empty_places().contains(at) && self.city_at(*at).is_some(),
            // Not once it was read again: its places are other pins'.
            MenuOf::CityPins { at, layer, read, .. } => {
                self.menu_there(&MenuOf::CityLayers(*at))
                    && (self.empty_folder(*at).and_then(|dir| self.city_layer_on(dir, *layer)))
                        .is_some_and(|on| on.read == *read)
            }
            MenuOf::Own { id, key, offers } => {
                let listed = || match key {
                    Some(key) => self.own_lines(*id).iter().any(|line| line.key == *key),
                    None => true,
                };
                self.sidebar() == Some(Section::Own(*id)) && self.own_offers(*id, key.as_deref()) == offers && listed()
            }
            MenuOf::DesktopApps | MenuOf::DesktopApp(_) | MenuOf::Notices => true,
            // A link is not the model's: it may be open over whatever drew it.
            MenuOf::Link(..) => true,
            // `OTTOSPACE_REPOS` names the list: nothing is added to it.
            MenuOf::ReposAdd => self.sidebar() == Some(crate::model::Section::Repos) && !self.repo_dirs.fixed,
            MenuOf::ProjectsAdd => self.sidebar() == Some(Section::Projects),
            MenuOf::RailTools => self.rail_folded(),
            MenuOf::Machine(_) | MenuOf::Host(_) | MenuOf::Access(..) => {
                self.sidebar() == Some(Section::Machines) && !self.menu_items(of).is_empty()
            }
            MenuOf::Front(pane, _) => self.shown_panes().contains(pane) && self.agent_front(*pane).is_some(),
            // The selected space's, as the shell draws it; two tasks or more: one has nothing to pick.
            MenuOf::SpaceTasks(of) => of == self.space() && self.space_picks(of).len() > 1,
            MenuOf::ChangesBase | MenuOf::ChangesPr => {
                self.sidebar() == Some(Section::Changes) && self.changes_root().is_some()
            }
            MenuOf::ReviewBase(At::Rail) | MenuOf::ReviewStack(At::Rail, ..) | MenuOf::ReviewOthers(At::Rail) => {
                self.rail_page().is_some()
            }
            MenuOf::ReviewBase(At::Pane(id))
            | MenuOf::ReviewStack(At::Pane(id), ..)
            | MenuOf::ReviewOthers(At::Pane(id)) => self.shown_panes().contains(id) && self.review(*id).is_some(),
            MenuOf::ReviewBase(_) | MenuOf::ReviewStack(..) | MenuOf::ReviewOthers(_) => false,
            // On the tab on show.
            MenuOf::Pane(id) => self.on_show(*id),
            // A row of an explorer on show; a file pane's title on show.
            MenuOf::Explorer(pane, _) | MenuOf::Title(pane) | MenuOf::Crumb(pane, _) => {
                self.shown_panes().contains(pane)
            }
            // On the row of the space on show; never Home's own.
            MenuOf::Tab(id) => self
                .space_tabs(self.space())
                .iter()
                .any(|at| self.tabs.get(*at).is_some_and(|tab| tab.id == *id && tab.id != HOME_TAB)),
        };
        there && !self.menu_items(of).is_empty()
    }

    /// … on a row: its menu, the keys on its first item if a key opened it (the +'s always: ↵
    /// takes Local folder…, as the + did). On the row whose menu is open: closed. `dots`: where the … is drawn.
    pub(crate) fn row_menu_open(&mut self, row: MenuOf, dots: Option<Rect>, keys: bool) {
        let open = self.row_menu.take().is_some_and(|menu| menu.row == row);
        if row == MenuOf::DesktopApps {
            self.desktop.listed = self.desktop_apps();
        }
        if row == MenuOf::Notices {
            self.notice_log.list();
        }
        self.full_speed.listed = match &row {
            MenuOf::CallMode => self.paced().into_iter().map(|(id, _)| id).collect(),
            MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id) => {
                self.task_pace(*id).map(|(work, _)| work).into_iter().collect()
            }
            _ => Vec::new(),
        };
        let listed = self.menu_there(&row);
        let selected = match row {
            // On the breadcrumb itself, a click's too: the list says where you are.
            MenuOf::Crumb(pane, at) => self.crumb_on(pane, at).or(keys.then_some(0)),
            _ => (keys || matches!(row, MenuOf::ReposAdd | MenuOf::ProjectsAdd | MenuOf::Own { key: None, .. }))
                .then_some(0),
        };
        let items = self.menu_items(&row);
        self.row_menu = (!open && listed).then_some(RowMenu { row, selected, dots, items });
    }

    /// A name about to be typed takes the keyboard from the conversation, until it is (`rename_closed`).
    pub(crate) fn name_over_talk(&mut self, effects: &mut Vec<crate::model::Effect>) {
        if self.mode() == crate::model::Mode::Talk {
            let users = self.keys_are_users();
            self.rename_over_talk = self.talk.as_ref().filter(|_| users).map(|talk| talk.task.clone());
            self.talk_keys(false, effects);
        }
    }

    /// The … of the open menu as last drawn. Elsewhere than when it opened (a row above came or
    /// went, the window changed), or not drawn: the menu closes, rather than hang under another row.
    pub(crate) fn row_menu_drawn(&mut self, dots: Option<Rect>) {
        if self.row_menu.as_ref().is_some_and(|menu| menu.dots != dots) {
            self.row_menu = None;
        }
    }

    /// ↓ or ↑: from no item, the first or the last. It wraps.
    pub(crate) fn row_menu_move(&mut self, delta: i32) {
        let count = self.row_menu().map_or(0, |(_, items)| items.len() as i64);
        if let Some(menu) = &mut self.row_menu
            && count > 0
        {
            let from = menu.selected.map_or(if delta > 0 { -1 } else { count }, |at| at as i64);
            menu.selected = Some((from + i64::from(delta)).rem_euclid(count) as usize);
        }
    }

    /// The checkout whose change a menu of bases, or of its pull requests, is of.
    fn menu_checkout(&self, row: &MenuOf) -> Option<&str> {
        match row {
            MenuOf::ReviewBase(At::Pane(id))
            | MenuOf::ReviewStack(At::Pane(id), ..)
            | MenuOf::ReviewOthers(At::Pane(id)) => match &self.pane(*id)?.kind {
                Kind::Review { root } => Some(root),
                _ => None,
            },
            MenuOf::ReviewBase(at) | MenuOf::ReviewStack(at, ..) | MenuOf::ReviewOthers(at) => self.empty_folder(*at),
            _ => self.changes_root(),
        }
    }

    /// Whether `item` is drawn faded: in Changes, a stacked pull request that is not the task's.
    pub fn menu_faded(&self, item: Item) -> bool {
        let changes = self.row_menu.as_ref().is_some_and(|menu| menu.row == MenuOf::ChangesPr);
        changes
            && matches!(item, Item::Pr(number) if !self.changes_root().is_some_and(|root| self.pr_task(root, number)))
    }

    /// Why the item at `index` of the open menu does nothing now: drawn dimmed, with this.
    pub fn row_menu_why(&self, index: usize) -> Option<String> {
        if self.row_menu.as_ref().is_some_and(|menu| matches!(menu.row, MenuOf::Crumb(..))) {
            return None;
        }
        if let Some((menu, items)) = self.row_menu()
            && let (Some(Item::StartOn(worker)), Some(id)) = (items.get(index), Self::menu_task(&menu.row))
        {
            return self.starts_on(id, *worker).err();
        }
        match self.row_menu_action(Some(index))? {
            Action::TaskMove { task, to } => self.move_fits(task, to).err(),
            Action::TaskBack { task } => self.back_fits(task).err(),
            Action::WorktreeDelete { path } => self.worktree_busy(&path).map(String::from),
            Action::ChangesPr { root, number } if !self.pr_readable(&root, number) => {
                Some("Its commit is unknown: Repos reads it with the pull requests".into())
            }
            _ => None,
        }
    }

    /// The task a menu is of: its row's, or its conversation's.
    fn menu_task(row: &MenuOf) -> Option<crate::tasks::TaskId> {
        match row {
            MenuOf::Row(ListRow::Task(id))
            | MenuOf::Task(id)
            | MenuOf::HeadPriority(id)
            | MenuOf::Model(crate::talk::Subject::Task(id)) => Some(*id),
            _ => None,
        }
    }

    /// The projects a task may be given, as the new-task box lists them.
    fn project_picks(&self) -> Vec<String> {
        self.project_names().into_iter().map(|c| c.name).collect()
    }

    fn move_items(&self, id: crate::tasks::TaskId) -> impl Iterator<Item = Item> + use<> {
        (0..self.movers(id).len().min(u8::MAX.into()) as u8)
            .map(Item::MoveTo)
            .chain(self.backs(id).then_some(Item::BringBack))
    }

    /// When a Snooze of `how` ends, from now: none for Until it needs you.
    fn snooze_at(&self, how: For) -> Option<u64> {
        match how {
            For::NeedsYou => None,
            For::Hour => Some(self.now.saturating_add(crate::sessions::HOUR_MS)),
            For::Hours3 => Some(self.now.saturating_add(3 * crate::sessions::HOUR_MS)),
            For::Tomorrow => crate::later::Clock::Tomorrow.at(self.now, &self.zone),
        }
    }

    /// What taking an item (default: the one the keys are on) does: the action its key in list
    /// mode sends. The shell asks why that would wait, to say so.
    pub fn row_menu_action(&self, index: Option<usize>) -> Option<Action> {
        let (menu, items) = self.row_menu()?;
        let item = items.get(index.or(menu.selected)?)?;
        let at = self.now;
        let workbook = match (&menu.row, item) {
            (_, Item::LocalFolder) => return Some(Action::RepoPickFolder),
            (_, Item::ProjectsAdd(add)) => return Some(Action::ProjectAdd { add: *add }),
            (MenuOf::Model(subject), Item::Model(at)) => {
                let model = self.talk_models(subject).get(usize::from(*at))?.clone();
                return Some(Action::TalkModel { model });
            }
            (MenuOf::Model(subject @ crate::talk::Subject::Task(id)), Item::Persona(at)) => {
                let key = self.talk_agents(subject).get(usize::from(*at))?.key.clone();
                return Some(Action::HandoffContinue { id: *id, agent: Some(key) });
            }
            (MenuOf::Permission(_), Item::Permission(at)) => {
                return Some(Action::TalkPermission { mode: *Permission::ALL.get(usize::from(*at))? });
            }
            (row, Item::BringBack) => return Some(Action::TaskBack { task: Self::menu_task(row)? }),
            (row, Item::MoveTo(at)) => {
                let task = Self::menu_task(row)?;
                let to = self.movers(task).get(usize::from(*at))?.id;
                return Some(Action::TaskMove { task, to });
            }
            (MenuOf::Effort(subject), Item::Effort(at)) => {
                let effort = match usize::from(*at).checked_sub(1) {
                    Some(at) => Some(self.talk_efforts(subject).get(at)?.clone()),
                    None => None,
                };
                return Some(Action::TalkEffort { effort });
            }
            (MenuOf::ChangesBase | MenuOf::ReviewBase(_), Item::Base(at)) => {
                let root = self.menu_checkout(&menu.row)?;
                let base = self.base_choices(root).into_iter().nth(usize::from(*at))?.base;
                return Some(Action::ChangesBase { root: root.into(), base });
            }
            (MenuOf::Snooze(id), Item::Snooze(how)) => {
                let until = match how {
                    For::NeedsYou => None,
                    how => Some(self.snooze_at(*how)?),
                };
                return Some(Action::TaskAwait { id: *id, until });
            }
            (MenuOf::RowSnooze(id), Item::Snooze(how)) => {
                return Some(Action::RowSnooze { id: *id, until: self.snooze_at(*how)? });
            }
            (row @ (MenuOf::ChangesPr | MenuOf::ReviewStack(..) | MenuOf::ReviewOthers(_)), Item::Pr(number)) => {
                let root = self.menu_checkout(row)?.to_string();
                return Some(Action::ChangesPr { root, number: Some(*number) });
            }
            (row @ MenuOf::ChangesPr, Item::WholeStack) => {
                return Some(Action::ChangesWhole { root: self.menu_checkout(row)?.to_string(), whole: true });
            }
            (MenuOf::Notices, Item::Notice(n)) => {
                return Some(Action::CopyPath { path: self.notice_log.get(*n)?.notice.text.clone() });
            }
            (MenuOf::Awake, Item::Awake(pick)) => return Some(self.awake.action(*pick, at)),
            (row, Item::RunSlower) => return Some(Action::TaskSlow { id: Self::menu_task(row)? }),
            (_, Item::FullSpeed(work)) => return Some(Action::WorkPush { work: *work }),
            (MenuOf::Limits, Item::HereLimit(most)) => return Some(Action::HereLimit { most: *most }),
            (MenuOf::Limits, Item::LimitsOf(at)) => {
                let (path, keys) = (self.repos.get(usize::from(*at))?.path.clone(), menu.selected.is_some());
                return Some(Action::RowMenu { row: MenuOf::RepoLimits(path), dots: menu.dots, keys });
            }
            // The shell opens the file: it knows where it is.
            (MenuOf::Limits, Item::LimitSettings) => return Some(Action::RowMenuClose),
            (MenuOf::CallMode, Item::CallMode(mode)) => return Some(Action::CallMode { mode: *mode }),
            (MenuOf::CityLayers(_), Item::CityLayer(pick)) => {
                return Some(Action::CityLayers { layers: self.city_layers.picked(*pick) });
            }
            (MenuOf::CityLayers(at), Item::OwnLayer(layer)) => {
                let folder = self.empty_folder(*at)?.to_string();
                return Some(Action::ConfigTs(Step::Layer { folder, layer: *layer }));
            }
            (MenuOf::Own { key, .. }, Item::Own(at)) => {
                return Some(Action::ConfigTs(Step::RowAct { key: key.clone(), at: *at, axis: Axis::Right }));
            }
            (MenuOf::CityLayers(at), Item::RepoConfig) => {
                let (path, _) = self.repo_layers_failed(self.empty_folder(*at)?)?;
                let (axis, beside) = (crate::layout::Axis::Right, crate::model::own_layers::pane_of(*at));
                return Some(Action::OpenFile { path, axis, beside, reuse: false, at: None, owner: None, tab: false });
            }
            (MenuOf::CityPins { at, layer, read, browser, .. }, Item::CityPin(pin)) => {
                let (folder, pin) = (self.empty_folder(*at)?.to_string(), usize::from(*pin));
                let beside = crate::model::own_layers::pane_of(*at);
                let open = Step::PinOpen { folder, layer: *layer, read: *read, pin, browser: *browser, beside };
                return Some(Action::ConfigTs(open));
            }
            // The app's levels, in the same place, the keys on them if they were here.
            (MenuOf::DesktopApps, Item::DesktopApp(at)) => {
                let app = self.desktop.listed.get(usize::from(*at))?.0.clone();
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::DesktopApp(app), dots: menu.dots, keys });
            }
            (MenuOf::DesktopApp(app), Item::Grant(level)) => {
                return Some(Action::DesktopGrant { app: app.clone(), level: *level });
            }
            // In front, as the rail's click: the picker is the selected space's only (`menu_there`).
            (MenuOf::SpaceTasks(_), Item::Task(id)) => {
                return Some(Action::RailSelect { item: crate::model::rail::RailItem::Task { id: *id } });
            }
            (MenuOf::Back, Item::Back(at)) => return Some(Action::SpaceHistory { steps: -i32::from(*at) - 1 }),
            (_, Item::FromGitHub) => return Some(Action::CloneOpen),
            (MenuOf::Machine(id), Item::MachineTask) => return Some(Action::MachineNewTask { worker: *id }),
            (MenuOf::Host(id), Item::MachineTask) => {
                return Some(Action::MachineNewTask { worker: self.host_worker(id)?.id });
            }
            (MenuOf::Machine(_) | MenuOf::Host(_), Item::MachineMemory) => {
                let w = match &menu.row {
                    MenuOf::Machine(id) => self.workers.iter().find(|w| w.id == *id),
                    MenuOf::Host(id) => self.host_worker(id),
                    _ => None,
                }?;
                return Some(Action::AgentOpen { name: format!("%{}", w.name), memory: true });
            }
            (MenuOf::Machine(id), _) => return Some(Action::HostAsk { ask: Some(Ask::Remove(*id)) }),
            (MenuOf::Host(id), Item::Desktop) => {
                return Some(Action::PageOpen { page: crate::model::web::Page::Desktop { host: id.clone() } });
            }
            (MenuOf::Host(id), Item::Terminal) => return Some(Action::HostShell { host: id.clone() }),
            (MenuOf::Host(id), Item::Editor) => return Some(Action::HostDo { ask: Ask::Editor(id.clone()) }),
            (MenuOf::Host(id), Item::Variables) => {
                return Some(Action::HostVars { host: id.clone(), does: crate::hosts::VarsDo::List });
            }
            (MenuOf::Host(id), _) => {
                let ask = match item {
                    Item::SetUpAgain => Ask::Connect(id.clone()),
                    Item::RemoveMachine => Ask::Remove(self.host_worker(id)?.id),
                    _ => Ask::Delete(id.clone()),
                };
                return Some(Action::HostAsk { ask: Some(ask) });
            }
            (MenuOf::Access(id, runner), Item::Level(to)) => {
                if self.host_worker(id)?.access(*runner) == *to {
                    return Some(Action::RowMenuClose);
                }
                let ask = Ask::Access(id.clone(), *runner, *to);
                return Some(match self.host_asks(&ask) {
                    true => Action::HostAsk { ask: Some(ask) },
                    false => Action::HostDo { ask },
                });
            }
            (_, Item::Tool(section)) => return Some(Action::ToggleSection { section: *section }),
            (_, Item::TranscriptShow) => return Some(Action::ListenShow { on: !self.listen_shown() }),
            (MenuOf::Row(ListRow::Repo(path)), Item::ExplorerHere) => {
                return Some(Action::ExplorerOpen { root: Some(path.clone()), axis: crate::layout::Axis::Right });
            }
            (MenuOf::Row(ListRow::Repo(path)), Item::Review) => {
                return Some(Action::ReviewOpen { root: Some(path.clone()) });
            }
            // The explorer's acts: done as the menu closes (`explorer_act`), none to wait for.
            (MenuOf::Explorer(..), _) => return Some(Action::RowMenuClose),
            (MenuOf::Link(Target::Web(url), pane), Item::OpenLink) => {
                return Some(Action::LinkOpen { url: url.clone(), pane: *pane, browser: false });
            }
            (MenuOf::Link(..), _) => return Some(Action::RowMenuClose),
            // A title's acts: done as the menu closes (`title_act`), none to wait for.
            (MenuOf::Title(_) | MenuOf::Crumb(..), _) => return Some(Action::RowMenuClose),
            (MenuOf::Row(ListRow::RepoHead(path)), Item::NewWorktree) => {
                return Some(Action::WorktreeEdit { repo: path.clone() });
            }
            (MenuOf::Row(ListRow::RepoHead(path)) | MenuOf::RepoLimits(path), Item::RepoLimit(most)) => {
                return Some(Action::RepoLimit { path: path.clone(), most: *most });
            }
            (MenuOf::Row(ListRow::Repo(path)), Item::DeleteWorktree) => {
                return Some(Action::WorktreeDelete { path: path.clone() });
            }
            (MenuOf::Row(ListRow::Repo(path)), Item::LockWorktree | Item::UnlockWorktree) => {
                return Some(Action::WorktreeLock { path: path.clone(), lock: *item == Item::LockWorktree });
            }
            // Keep and Edit stand for the dialog: the shell reads the app's windows for its look.
            (MenuOf::Pane(pane), Item::SlotKeep | Item::SlotEdit) => {
                return Some(Action::SlotDialogOpen { pane: *pane, look: crate::slot::Look::default() });
            }
            (MenuOf::Pane(pane), Item::Stage { .. }) => return Some(crate::model::stage::toggled(*pane)),
            (MenuOf::Task(id), Item::Stage { .. }) => {
                return self.talk_pane(&crate::talk::Subject::Task(*id)).map(crate::model::stage::toggled);
            }
            (MenuOf::Pane(pane), Item::SlotClear) => return Some(Action::SlotClear { pane: *pane }),
            (MenuOf::Pane(pane), Item::SlotLookAgain) => return Some(Action::SlotLookAgain { pane: *pane }),
            (MenuOf::Pane(pane), Item::SlotGiveBack) => return Some(Action::SlotGiveBack { pane: *pane }),
            (MenuOf::Pane(pane), Item::SlotSwap(with)) => return Some(Action::SlotSwap { pane: *pane, with: *with }),
            (MenuOf::Pane(pane), Item::SlotResort) => return Some(Action::SlotResort { pane: *pane }),
            (MenuOf::Pane(_), Item::Devtools(axis)) => return Some(Action::WebTools { axis: *axis }),
            (MenuOf::Pane(pane), Item::CookieImport) => return Some(Action::CookieImportOpen { pane: *pane }),
            (MenuOf::Pane(pane), Item::ProfileRules) => return Some(Action::ProfileRulesOpen { pane: *pane }),
            (MenuOf::Pane(pane), Item::LocalForget) => return Some(Action::LocalForget { pane: *pane }),
            (MenuOf::Tab(tab), Item::Rename) => return Some(Action::TabEdit { tab: Some(*tab) }),
            // As the box opened: it waits for what the box waits for (`new_brief`).
            (_, Item::Brief) => return Some(Action::OpenCompose { text: String::new() }),
            (MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), Item::Rename) => {
                return Some(Action::TaskRename { id: *id });
            }
            (MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), Item::CancelTask) => {
                return Some(Action::RowDismiss { id: *id });
            }
            (MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), Item::Steps) => {
                return Some(Action::PageOpen { page: crate::model::web::Page::Steps { task: *id } });
            }
            (MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), Item::StopAgent) => {
                return Some(Action::TaskStop { id: crate::talk::Subject::Task(*id) });
            }
            // As the apps' menu opens an app's: the keys on it if they were here.
            (MenuOf::Row(ListRow::Task(id)), Item::SetProject) => {
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::TaskProject(*id), dots: menu.dots, keys });
            }
            (MenuOf::Task(id), Item::SetProject) => {
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::HeadProject(*id), dots: menu.dots, keys });
            }
            (MenuOf::Row(ListRow::Task(id)), Item::SetRepo) => {
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::TaskRepo(*id), dots: menu.dots, keys });
            }
            (MenuOf::Task(id), Item::SetRepo) => {
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::HeadRepo(*id), dots: menu.dots, keys });
            }
            (MenuOf::Row(ListRow::ProjectEntry(path)), Item::NotePriority) => {
                let keys = menu.selected.is_some();
                return Some(Action::RowMenu { row: MenuOf::ProjectPriority(path.clone()), dots: menu.dots, keys });
            }
            // The shell closes it as its × does: asking first while a program runs there.
            (MenuOf::Tab(tab), Item::Close) => {
                let index = self.tabs.iter().position(|open| open.id == *tab);
                return Some(Action::CloseTab { index });
            }
            // Moved, or asked about, as the menu closes (`note_put_away`).
            (
                _,
                Item::NoteSet(_)
                | Item::Unpin
                | Item::Promote
                | Item::Archive
                | Item::DeleteNote
                | Item::DeleteApplet
                | Item::AppletLine(_),
            )
            | (MenuOf::ProjectPriority(_), Item::Priority(_)) => return Some(Action::RowMenuClose),
            // Open file: the shell opens its viewer as ≡ did (`RoutineView`: it knows the notes' path). Delete:
            // the question is asked as the menu closes (`routine_delete_ask`). Neither waits.
            (MenuOf::Row(ListRow::Routine(_)), Item::RoutineFile | Item::DeleteRoutine) => {
                return Some(Action::RowMenuClose);
            }
            // The shell starts it as the menu closes (`RoutineDiscuss`, `AppletDiscuss`: it knows the files' paths).
            (MenuOf::Row(ListRow::RoutineRun(_) | ListRow::Applet(_)), Item::Discuss) => {
                return Some(Action::RowMenuClose);
            }
            // As Discuss: the shell knows where the file is.
            (MenuOf::Row(ListRow::Applet(_)) | MenuOf::Pane(_), Item::AppletErrors) => {
                return Some(Action::RowMenuClose);
            }
            // Waits as the row's `diff` does (visual mode).
            (MenuOf::Row(ListRow::Routine(name)), Item::OpenDiff) => {
                return Some(Action::RoutineDiff { name: name.clone() });
            }
            // Taken as the menu closes (`agent_colour`).
            (MenuOf::Row(ListRow::Agent(_)), Item::AgentColour(_)) => return Some(Action::RowMenuClose),
            // Its frontmatter set as the menu closes (`front_pick`).
            (MenuOf::Front(..), Item::Front(_)) => return Some(Action::RowMenuClose),
            // Taken as the menu closes (`row_menu_choose`).
            (
                MenuOf::Row(ListRow::Task(_)) | MenuOf::Task(_),
                Item::Priority(_) | Item::StartNow | Item::StartOn(_),
            )
            | (MenuOf::HeadPriority(_), Item::Priority(_))
            | (MenuOf::TaskProject(_) | MenuOf::HeadProject(_), Item::Project(..))
            | (MenuOf::Start(..) | MenuOf::TaskRepo(_) | MenuOf::HeadRepo(_), Item::Start(..)) => {
                return Some(Action::RowMenuClose);
            }
            (MenuOf::Space(id), Item::Rename) => *id,
            _ => return None,
        };
        Some(Action::WorkbookEdit { workbook })
    }

    /// Whether the item picked is an app's answer to take back.
    pub(crate) fn applet_line_picked(&self, index: Option<usize>) -> bool {
        self.row_menu.as_ref().is_some_and(|menu| {
            matches!(index.or(menu.selected).and_then(|at| menu.items.get(at)), Some(Item::AppletLine(_)))
        })
    }

    /// `row` is the layers menu of a city a layer's heat colours.
    fn menu_heated(&self, row: &MenuOf) -> bool {
        matches!(row, MenuOf::CityLayers(at) if self.empty_folder(*at).is_some_and(|dir| self.city_heated(dir)))
    }

    /// Takes an item: the menu closes, and the row is renamed (its name typed in place) or
    /// deleted. ↵ with the keys on no item: nothing, the menu stays.
    pub(crate) fn row_menu_choose(&mut self, index: Option<usize>, effects: &mut Vec<crate::model::Effect>) {
        let Some(action) = self.row_menu_action(index) else {
            // An item there is not closes it; ↵ on none leaves it.
            self.row_menu = self.row_menu.take().filter(|_| index.is_none());
            return;
        };
        let menu = self.row_menu.take();
        if let Some(RowMenu { row: MenuOf::Explorer(pane, path), selected, items, .. }) = menu {
            if let Some(item) = index.or(selected).and_then(|at| items.get(at)) {
                self.explorer_act(pane, &path, *item, effects);
            }
            return;
        }
        if let Some(RowMenu { row: MenuOf::Crumb(pane, _), selected, items, .. }) = &menu {
            if let Some(item) = index.or(*selected).and_then(|at| items.get(at)) {
                self.crumb_go(*pane, *item, effects);
            }
            return;
        }
        if let Some(RowMenu { row: MenuOf::Title(pane), selected, items, .. }) = &menu {
            if let Some(item) = index.or(*selected).and_then(|at| items.get(at)) {
                self.title_act(*pane, *item, effects);
            }
            return;
        }
        if let Some(RowMenu { row: MenuOf::CityLayers(at), selected, items, .. }) = &menu
            && let Some(Item::CityLayer(pick)) = index.or(*selected).and_then(|at| items.get(at))
            && pick.ground()
            && let Some(folder) = self.empty_folder(*at).map(String::from)
        {
            self.city_heat_off(&folder);
        }
        if let Some(RowMenu { row: MenuOf::Row(ListRow::Routine(name)), selected, items, .. }) = &menu
            && let Some(Item::DeleteRoutine) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.routine_delete_ask(name.clone(), effects);
        }
        if let Some(RowMenu { row: MenuOf::Row(ListRow::Applet(id)), selected, items, .. }) = &menu
            && let Some(Item::DeleteApplet) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.applet_delete_ask(id.clone(), effects);
        }
        if let Some(RowMenu { row, selected, items, .. }) = &menu
            && let Some(Item::AppletLine(at)) = index.or(*selected).and_then(|at| items.get(at))
            && let Some(id) = self.menu_applet(row).map(String::from)
        {
            return self.applet_take_back(&id, *at, effects);
        }
        if let Some(RowMenu { row: MenuOf::Row(row), selected, items, .. }) = &menu
            && let ListRow::ProjectEntry(path) | ListRow::ProjectFile(path) = row
            && let Some(item) = index.or(*selected).and_then(|at| items.get(at)).filter(|i| **i != Item::NotePriority)
        {
            return match item {
                Item::NoteSet(key) => self.project_key_edit(path.clone(), *key, effects),
                item => self.note_put_away(path.clone(), *item, effects),
            };
        }
        if let Some(RowMenu { row: MenuOf::ProjectPriority(path), selected, items, .. }) = &menu
            && let Some(Item::Priority(level)) = index.or(*selected).and_then(|at| items.get(at))
        {
            self.project_set(path, Set::Priority(Some(*level).filter(|level| *level > 0)), effects);
            return;
        }
        if let Some(RowMenu { row: MenuOf::Row(ListRow::Agent(key)), selected, items, .. }) = &menu
            && let Some(Item::AgentColour(colour)) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.agent_colour(key, *colour, effects);
        }
        if let Some(RowMenu { row: MenuOf::Front(pane, field), selected, items, .. }) = &menu
            && let Some(Item::Front(at)) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.front_pick(*pane, *field, *at, effects);
        }
        if let Some(RowMenu { row, selected, items, .. }) = &menu
            && let Some(Item::Brief) = index.or(*selected).and_then(|at| items.get(at))
        {
            return Self::menu_task(row).into_iter().for_each(|id| self.new_brief(id, effects));
        }
        if let Some(RowMenu { row, selected, items, .. }) = &menu
            && let Some(id) = Self::menu_task(row)
            && let Some(Item::Priority(level)) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.tasks.set_priority(id, *level);
        }
        if let Some(RowMenu { row: MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), selected, items, .. }) = &menu
            && let Some(Item::StartNow) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.start_over(*id, effects);
        }
        if let Some(RowMenu { row: MenuOf::Row(ListRow::Task(id)) | MenuOf::Task(id), selected, items, .. }) = &menu
            && let Some(Item::StartOn(worker)) = index.or(*selected).and_then(|at| items.get(at))
        {
            return self.start_on(*id, *worker, effects);
        }
        if let Some(RowMenu { row: MenuOf::TaskProject(id) | MenuOf::HeadProject(id), selected, .. }) = &menu {
            if let Some(at) = index.or(*selected) {
                let name = at.checked_sub(1).and_then(|at| self.project_picks().into_iter().nth(at));
                // A client's pick would put a name of the notes' in the state.
                if self.by_user || self.project_told(name.clone()) == name {
                    self.tasks.set_project(*id, name);
                }
            }
            return;
        }
        if let Some((RowMenu { selected, .. }, (id, pick))) = menu.as_ref().and_then(|m| Some((m, m.row.start_pick()?)))
        {
            if let Some(at) = index.or(*selected) {
                self.start_pick(id, pick, at, effects);
            }
            return;
        }
        if let Some(RowMenu { row: MenuOf::Link(target, _), selected, items, .. }) = &menu
            && let Some(Item::CopyLink | Item::CopyPath) = index.or(*selected).and_then(|at| items.get(at))
        {
            let text = match target {
                Target::Web(url) => url.clone(),
                Target::File(path) | Target::Page(path) => path.clone(),
            };
            effects.push(crate::model::Effect::CopyText { text });
        }
        // Typed in its row: from the header, the Tasks list opens for it.
        if let (Some(MenuOf::Task(id)), Action::TaskRename { .. }) = (menu.as_ref().map(|menu| &menu.row), &action) {
            if self.sidebar() != Some(Section::Tasks) {
                self.open_section(Section::Tasks, effects);
            }
            if !self.list_rows().contains(&ListRow::Task(*id)) {
                return effects.push(crate::model::Effect::Notice { text: "Its row is folded away in Tasks".into() });
            }
        }
        // A name typed from the menu takes the keyboard from the new task: its line goes aside,
        // as for the same act by a click (`beside_box`). A new worktree's branch, a project's name and an idea's page too:
        // other items stay as they were.
        let renames = matches!(
            action,
            Action::TaskRename { .. }
                | Action::TabEdit { .. }
                | Action::WorkbookEdit { .. }
                | Action::WorktreeEdit { .. }
        );
        let makes = matches!(action, Action::ProjectAdd { add: Add::Project | Add::Area | Add::Idea | Add::Todo });
        if (renames || makes) && self.beside_box(&action) == Some(true) {
            self.put_compose_aside();
        }
        if renames {
            self.name_over_talk(effects);
        }
        match action {
            Action::LinkOpen { url, pane, browser } => self.link_open(url, pane, browser, crate::Axis::Right, effects),
            // The repository's own config.ts, which fails.
            Action::OpenFile { path, axis, beside, .. } => {
                self.open_file(path, axis, beside, false, None, false, effects)
            }
            Action::RoutineDiff { name } => self.routine_diff(&name, effects),
            Action::ExplorerOpen { root, axis } => self.explorer_open(root, axis, effects),
            Action::ReviewOpen { root } => self.review_open(root, effects),
            Action::WorkbookEdit { workbook } => self.workbook_edit(workbook),
            Action::TabEdit { tab } => self.tab_edit(tab),
            Action::TaskRename { id } => self.task_rename_edit(id),
            // The shell asks, as the ×'s click does (`ask_close_tab`).
            Action::CloseTab { .. } => {}
            action @ Action::ListenShow { .. } => self.listen_act(action, effects),
            Action::WorktreeEdit { repo } => self.worktree_edit(repo, effects),
            Action::WorktreeDelete { path } => self.worktree_delete_ask(path, effects),
            Action::WorktreeLock { path, lock } => self.worktree_lock(path, lock, effects),
            Action::RepoLimit { path, most } => self.repo_limit(&path, most, effects),
            Action::HereLimit { most } => self.here_limit(most, effects),
            Action::RepoPickFolder => effects.push(crate::model::Effect::PickRepoFolder),
            Action::ProjectAdd { add } => self.project_add(add, effects),
            Action::CloneOpen => self.clone_open(effects),
            action @ (Action::ChangesBase { .. } | Action::ChangesPr { .. } | Action::ChangesWhole { .. }) => {
                self.act(action, effects)
            }
            action @ (Action::TalkModel { .. } | Action::TalkEffort { .. } | Action::TalkPermission { .. }) => {
                self.chat_act(action, effects)
            }
            action @ Action::TaskAwait { .. } => self.finish_act(action, effects),
            // The keyboard goes to the space chosen, as ⌃-'s does: the list gives it up.
            Action::SpaceHistory { steps } => {
                (self.list, self.rail_focus) = (None, None);
                self.travel(steps, effects);
            }
            // ↵ on a tool: its list with the keys, as ↵ on its cell; a click toggles, as its click.
            Action::ToggleSection { section } if index.is_none() => self.open_section(section, effects),
            action @ Action::ToggleSection { .. } => self.act(action, effects),
            // The shell opens the dialog with its look; the core only closed the menu.
            Action::SlotDialogOpen { .. } => {}
            action @ (Action::SlotClear { .. }
            | Action::SlotLookAgain { .. }
            | Action::SlotGiveBack { .. }
            | Action::SlotSwap { .. }
            | Action::SlotResort { .. }) => self.slot_act(action, effects),
            // The menu's own pane: its ⋯ may be clicked while another has the focus.
            Action::WebTools { axis } => {
                if let Some(RowMenu { row: MenuOf::Pane(pane), .. }) = menu {
                    self.web_tools_of(pane, axis, effects);
                }
            }
            Action::CookieImportOpen { pane } => self.cookie_import_open(pane, effects),
            action @ Action::ProfileRulesOpen { .. } => self.profile_rules_act(action, effects),
            Action::LocalForget { pane } => self.local_forget(pane, effects),
            action @ (Action::Awake { .. }
            | Action::AwakeUnlocked { .. }
            | Action::CallMode { .. }
            | Action::WorkPush { .. }
            | Action::TaskSlow { .. }
            | Action::CityLayers { .. }
            | Action::ConfigTs(_)) => self.act(action, effects),
            Action::RowMenu { row, dots, keys } => self.row_menu_open(row, dots, keys),
            // The menu is the user's alone (`Model::refusal`).
            action @ Action::DesktopGrant { .. } => self.desktop_act(action, crate::model::Origin::User, effects),
            action @ (Action::RailSelect { .. } | Action::RowSnooze { .. } | Action::RowDismiss { .. }) => {
                self.act(action, effects)
            }
            // Its members' agents too: a call that is over no longer stops them with its own.
            Action::TaskStop { id: crate::talk::Subject::Task(id) } => self.stop_call(id, effects),
            Action::HandoffContinue { id, agent } => self.handoff_continue(id, agent, effects),
            Action::TaskMove { task, to } => drop(self.task_move(task, to, effects)),
            Action::TaskBack { task } => self.task_back(task, effects),
            action @ (Action::HostAsk { .. }
            | Action::HostDo { .. }
            | Action::HostShell { .. }
            | Action::HostClone { .. }
            | Action::HostVars { .. }
            | Action::MachineNewTask { .. }) => self.worker_act(action, effects),
            // A machine's notes: the user's alone, as the click on an agent's Memory.
            action @ Action::AgentOpen { .. } if self.by_user => self.act(action, effects),
            Action::PageOpen { page } => self.page_open(page, effects),
            Action::SideRail(act) => self.side_rail_act(act, effects),
            // A past notice's words, whole.
            Action::CopyPath { path } => effects.push(crate::model::Effect::Clip { text: path }),
            _ => {}
        }
    }

    /// A file pane's path, and whether it is a page an agent opened (`Page::File`). None: no file's pane, a review's brief.
    pub fn title_path(&self, pane: crate::model::PaneId) -> Option<(&str, bool)> {
        match &self.pane(pane)?.kind {
            Kind::File { .. } if self.viewer(pane).is_some_and(crate::viewer::Viewer::is_brief) => None,
            Kind::File { path } => Some((path, false)),
            Kind::Page { page: crate::model::web::Page::File { path } } => Some((path, true)),
            _ => None,
        }
    }

    /// A title menu's item taken: the path copied, shown in Finder, or a page or picture opened in the browser.
    fn title_act(&mut self, pane: crate::model::PaneId, item: Item, effects: &mut Vec<crate::model::Effect>) {
        use crate::model::Effect;
        let Some(path) = self.title_path(pane).map(|(path, _)| path.to_string()) else { return };
        match item {
            Item::CopyPath => effects.push(Effect::CopyText { text: path }),
            Item::Reveal => effects.push(Effect::Reveal { path }),
            Item::OpenInBrowser => effects.push(Effect::OpenFileInBrowser { path }),
            _ => {}
        }
    }

    /// After every step: the menu is of a row the open section lists, or of the transcript shown,
    /// and offers something.
    pub(crate) fn settle_row_menu(&mut self) {
        if self
            .row_menu
            .as_ref()
            .is_some_and(|menu| !self.menu_there(&menu.row) || self.menu_items(&menu.row) != menu.items)
        {
            self.row_menu = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis::Right;
    use crate::edit::Edit;
    use crate::inline_input::InlineInput;
    use crate::model::{Kind, Origin, PickItem};
    use crate::workbook::USERS_ALONE;

    const UID: &str = "9f3a61c2d4e5b708";
    const UID_2: &str = "1b7c0e9a55d2f346";
    const DOTS: Option<Rect> = Some(Rect { x: 280., y: 150., w: 20., h: 16. });

    /// A workspace of three tasks: its `▾` lists them as they joined, the one in front checked;
    /// taking one puts it in front. Snoozed or done leaves it off; one left, there is nothing to pick.
    #[test]
    fn a_spaces_tasks_menu_puts_the_one_taken_in_front() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        for title in ["one", "two", "three"] {
            m.update(Action::OpenCompose { text: title.into() });
            m.update(Action::ComposeWorktree { new: Some(false) });
            m.update(Action::ComposeSubmit { open: true });
        }
        let of = m.space().clone();
        assert_eq!((m.space_picks(&of), m.space_stack(&of)), (vec![1, 2, 3], vec![3, 1, 2]));
        m.update(Action::RowMenu { row: MenuOf::SpaceTasks(of.clone()), dots: DOTS, keys: true });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items, [Item::Task(1), Item::Task(2), Item::Task(3)]);
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(labels, ["one", "two", "✓ three"]);
        let take = Action::RailSelect { item: crate::model::rail::RailItem::Task { id: 1 } };
        assert_eq!(m.row_menu_action(Some(0)), Some(take));
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert_eq!((m.row_menu.is_none(), m.front(&of), m.space_stack(&of)), (true, Some(1), vec![1, 2, 3]));
        m.update(Action::TaskAwait { id: 2, until: None });
        assert_eq!(m.space_picks(&of), [1, 3], "the rail could not put it in front");
        m.update(Action::TaskDone { id: 3 });
        m.update(Action::RowMenu { row: MenuOf::SpaceTasks(of), dots: DOTS, keys: true });
        assert!(m.row_menu.is_none(), "one task: nothing to pick");
    }

    /// The `▾` is drawn on the selected space only (#1154): another space's picker never opens,
    /// and one open closes when its space leaves the front.
    #[test]
    fn a_spaces_tasks_menu_is_the_selected_spaces_only() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        for title in ["one", "two"] {
            m.update(Action::OpenCompose { text: title.into() });
            m.update(Action::ComposeWorktree { new: Some(false) });
            m.update(Action::ComposeSubmit { open: true });
        }
        let of = m.space().clone();
        m.update(Action::RowMenu { row: MenuOf::SpaceTasks(of.clone()), dots: DOTS, keys: true });
        assert!(m.row_menu.is_some());
        // Not `WorkbookNew`: the user's action closes every menu first.
        m.workbook_make(UID.into(), &mut Vec::new());
        assert_ne!(m.space(), &of);
        assert!(m.shown_spaces().iter().any(|space| space.of == of), "still on the row");
        assert!(m.row_menu.is_some());
        m.settle_row_menu();
        assert!(m.row_menu.is_none(), "its space left the front: closed");
        m.update(Action::RowMenu { row: MenuOf::SpaceTasks(of), dots: DOTS, keys: true });
        assert!(m.row_menu.is_none(), "not the selected space: no picker");
    }

    /// One workspace, "Workspace 2", on the top row.
    fn listed() -> Model {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m
    }

    fn names(m: &Model) -> Vec<&str> {
        m.workbooks.list.iter().map(|book| book.name.as_str()).collect()
    }

    fn open(row: MenuOf, keys: bool) -> Action {
        Action::RowMenu { row, dots: DOTS, keys }
    }

    /// `listed`, the menu of its item on the top row open by a key: the keys on Rename.
    fn opened() -> Model {
        let mut m = listed();
        m.update(open(MenuOf::Space(1), true));
        m
    }

    fn selected(m: &Model) -> Option<Item> {
        m.row_menu().and_then(|(menu, items)| Some(items[menu.selected?]))
    }

    #[test]
    fn a_row_with_no_menu_or_a_space_off_the_row_opens_none() {
        let mut m = listed();
        for row in [MenuOf::Space(9), ListRow::Task(1).into()] {
            m.update(open(row, true));
            assert_eq!(m.row_menu(), None);
        }
    }

    #[test]
    fn a_click_opens_it_on_no_item_and_a_key_on_the_first_and_the_arrows_move_and_enter_takes() {
        let mut m = listed();
        let row = MenuOf::Space(1);
        // By a click: the keys on no item, and ↵ takes none.
        m.update(open(row.clone(), false));
        m.update(menu_key("enter"));
        assert_eq!((selected(&m), m.row_menu().is_some(), names(&m)), (None, true, vec!["Workspace 2"]));
        // ↓ from none is the first, ↑ the last; they wrap.
        m.update(menu_key("down"));
        assert_eq!(selected(&m), Some(Item::Rename));
        m.update(menu_key("up"));
        assert_eq!(selected(&m), Some(Item::Rename));
        m.update(open(row.clone(), false));
        m.update(open(row.clone(), false));
        m.update(menu_key("up"));
        assert_eq!(selected(&m), Some(Item::Rename));
        // By a key: on the first. ↵ on Rename: the menu closes, and the name is typed in its item.
        let mut m = opened();
        assert_eq!(selected(&m), Some(Item::Rename));
        m.update(menu_key("enter"));
        assert_eq!((m.row_menu(), m.field().map(|(of, _)| of)), (None, Some("workbook")));
        m.update(Action::FieldEdit { edit: Edit::Insert("dri".into()) });
        m.update(Action::InlineSubmit);
        assert_eq!(names(&m), ["dri"]);
        // A click on an item takes it by its place; a place there is not closes the menu.
        let mut m = listed();
        m.update(open(row.clone(), false));
        m.update(Action::RowMenuChoose { index: Some(7) });
        assert_eq!((m.row_menu(), m.inline_input.is_none()), (None, true));
        m.update(open(row, false));
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert_eq!(m.field().map(|(of, _)| of), Some("workbook"));
    }

    /// Review: `x` in the menu deleted. A client's picker over the menu, the user typing
    /// "xcode", lost a workspace; a held `x` went on to the rows under it.
    #[test]
    fn no_letter_takes_an_item_any_other_key_only_closes_the_menu() {
        for key in ["x", "r", "j", "k", "escape", "space", "a", "backspace"] {
            let mut m = opened();
            m.update(menu_key(key));
            assert_eq!((m.row_menu(), m.inline_input.is_none()), (None, true), "{key}");
        }
    }

    #[test]
    fn the_menu_closes_on_its_own_dots_and_on_any_other_move_of_the_users() {
        let row = MenuOf::Space(1);
        // The … again.
        let mut m = opened();
        m.update(open(row.clone(), false));
        assert_eq!(m.row_menu(), None);
        // Another move of the user's: a pane opened, the section closed.
        for action in [Action::Open { kind: Kind::Terminal, axis: Right, beside: None }, Action::CloseSidebar] {
            let mut m = opened();
            m.update(action.clone());
            assert_eq!(m.row_menu(), None, "{action:?}");
        }
        // Not a client's move, nor news; sneak mode's labels reach its items.
        let mut m = opened();
        m.update(Action::NewTab.sent_by(Origin::Socket));
        m.update(Action::Tick { now: 5 }.sent_by(Origin::System));
        m.update(Action::Sneak { targets: Vec::new() });
        assert!(m.row_menu().is_some());
        // Its workspace off the row (a client's ×): closed.
        m.update(Action::SpaceHide { index: Some(0) }.sent_by(Origin::Socket));
        assert_eq!(m.row_menu(), None);
    }

    /// Review: the menu was drawn where its … had been. A line above the rows went (the offer to
    /// undo a delete ran out), the rows moved up, and the menu hung under another row's ….
    #[test]
    fn the_menu_closes_when_its_dots_are_drawn_elsewhere_or_not_at_all() {
        let drawn = |dots: Option<Rect>| Action::RowMenuDrawn { dots }.sent_by(Origin::System);
        // Drawn where they were: it stays.
        let mut m = opened();
        m.update(drawn(DOTS));
        assert!(m.row_menu().is_some());
        // Moved: closed, and ↵ after it takes nothing.
        m.update(drawn(DOTS.map(|at| Rect { y: at.y - 30., ..at })));
        m.update(menu_key("enter"));
        assert_eq!((m.row_menu(), names(&m), m.inline_input.is_none()), (None, vec!["Workspace 2"], true));
        // Not drawn any more: closed.
        let mut m = opened();
        m.update(drawn(None));
        assert_eq!(m.row_menu(), None);
        // A client says nothing of what is drawn.
        let mut m = opened();
        let theirs = Action::RowMenuDrawn { dots: None };
        assert_eq!(m.refusal(&theirs, Origin::Socket), Some(USERS_ALONE));
        m.update(theirs.sent_by(Origin::Socket));
        assert!(m.row_menu().is_some());
    }

    #[test]
    fn the_menu_is_the_users_alone() {
        let mut m = listed();
        let row = MenuOf::Space(1);
        let theirs = [
            open(row.clone(), true),
            Action::RowMenuMove { delta: 1 },
            Action::RowMenuChoose { index: Some(1) },
            Action::RowMenuClose,
        ];
        for origin in [Origin::Socket, Origin::System] {
            for action in &theirs {
                assert_eq!(m.refusal(action, origin), Some(USERS_ALONE), "{action:?}");
            }
        }
        // Open for the user: a client neither chooses from it nor closes it.
        m.update(open(row, true));
        for action in theirs {
            m.update(action.sent_by(Origin::Socket));
        }
        assert_eq!((m.row_menu().map(|(menu, _)| menu.selected), m.inline_input.is_none()), (Some(Some(0)), true));
    }

    /// Review: a client's `picker` opened over the user's menu, whose keys the menu still took.
    #[test]
    fn nothing_of_a_clients_takes_the_keyboard_from_under_the_menu() {
        let m = opened();
        let theirs = [
            Action::OpenPicker { axis: Right, new_tab: false, items: vec![PickItem::Terminal] },
            Action::OpenCompose { text: "theirs".into() },
        ];
        for action in theirs {
            for origin in [Origin::Socket, Origin::System] {
                assert!(action.takes_keyboard(), "{action:?}");
                // A timer's draft waits for the drawer first (`drawer_collapsed`).
                let drawer = matches!(action, Action::OpenCompose { .. }) && origin == Origin::System;
                let why = if drawer { crate::model::rail::DRAWER_USERS } else { MENU_OPEN };
                assert_eq!(m.refusal(&action, origin), Some(why), "{action:?}");
                let mut m = opened();
                m.update(action.clone().sent_by(origin));
                assert!(m.row_menu().is_some() && m.picker.is_none() && m.compose.is_none(), "{action:?}");
            }
        }
        // The user's own: it closes the menu and opens.
        let mut m = opened();
        m.update(Action::OpenPicker { axis: Right, new_tab: false, items: vec![PickItem::Terminal] });
        assert!(m.row_menu().is_none() && m.picker.is_some());
    }

    /// A workspace's item on the top row has a menu too: Rename. Off the row, none.
    #[test]
    fn a_workspaces_item_on_the_top_row_offers_rename() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::RowMenu { row: MenuOf::Space(1), dots: DOTS, keys: true });
        let items = |m: &Model| m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        assert_eq!(items(&m), [Item::Rename]);
        // Rename types the name in the item on the top row.
        m.update(Action::RowMenuChoose { index: None });
        assert!(matches!(m.inline_input, Some(InlineInput::Workbook { workbook: 1, .. })));
        m.update(Action::InlineCancel);
        // Off the row (a client's × leaves it listed): no menu there.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::SpaceHide { index: None }.sent_by(Origin::Socket));
        m.update(Action::RowMenu { row: MenuOf::Space(2), dots: DOTS, keys: true });
        assert!(m.row_menu().is_none());
    }

    /// A right click on a task's row: Rename, its name typed in the row.
    #[test]
    fn a_tasks_row_menu_renames_it() {
        let mut m = Model::default();
        let assign = crate::tasks::Assign::default();
        let state = crate::tasks::State::NeedsYou;
        m.update(Action::TaskAdd { title: "Fix login".into(), priority: 3, state, tab: None, assign });
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(open(ListRow::Task(1).into(), true));
        assert_eq!(m.row_menu().map(|(_, items)| items.first().copied()), Some(Some(Item::Rename)));
        m.update(Action::RowMenuChoose { index: None });
        assert!(matches!(m.inline_input, Some(InlineInput::Task { task: 1, .. })));

        // Hover cards stay off while the menu or the name field is open.
        assert!(!m.task_hover());
        m.update(Action::InlineCancel);
        assert!(m.task_hover());
        m.update(open(ListRow::Task(1).into(), false));
        assert!(!m.task_hover());
    }

    /// A task row's menu sets its priority: the current one checked, the inbox sorted by it.
    #[test]
    fn a_tasks_row_menu_sets_its_priority() {
        let mut m = Model::default();
        for title in ["First", "Second"] {
            let (assign, state) = (crate::tasks::Assign::default(), crate::tasks::State::NeedsYou);
            m.update(Action::TaskAdd { title: title.into(), priority: 3, state, tab: None, assign });
        }
        m.update(Action::ToggleSection { section: Section::Tasks });
        let order = |m: &Model| m.list_rows().into_iter().filter(|r| matches!(r, ListRow::Task(_))).collect::<Vec<_>>();
        assert_eq!(order(&m), [ListRow::Task(1), ListRow::Task(2)]);
        m.update(open(ListRow::Task(2).into(), false));
        let items = m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        let want: Vec<Item> =
            std::iter::once(Item::Rename).chain(PRIORITIES.map(Item::Priority)).chain([Item::RunSlower]).collect();
        assert_eq!(items, want);
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(labels, ["Rename", "P1 · urgent", "P2", "✓ P3 · default", "P4", "P5", "Run slower"]);
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert!(m.row_menu().is_none());
        assert_eq!(m.tasks.get(2).map(|task| task.priority), Some(1));
        assert_eq!(order(&m), [ListRow::Task(2), ListRow::Task(1)]);
        // Past P5 (`p9` when filed): its own offered too, checked.
        m.tasks.set_priority(1, 9);
        m.update(open(ListRow::Task(1).into(), false));
        let items = m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        assert!(items.iter().any(|item| m.menu_label(*item) == "✓ P9"));
    }

    /// The header's `P3 ▾`: the levels alone, only while its conversation shows.
    #[test]
    fn a_conversations_header_sets_its_priority() {
        let mut m = Model::default();
        let (assign, state) = (crate::tasks::Assign::default(), crate::tasks::State::Triaged);
        m.update(Action::TaskAdd { title: "Fix login".into(), priority: 3, state, tab: None, assign });
        let head = || Action::RowMenu { row: MenuOf::HeadPriority(1), dots: None, keys: false };
        m.update(head());
        assert!(m.row_menu().is_none(), "no header shows");
        m.update(Action::TaskTalk { id: 1 });
        m.update(head());
        let items = m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
        assert_eq!(labels, ["P1 · urgent", "P2", "✓ P3 · default", "P4", "P5"]);
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert!(m.row_menu().is_none());
        assert_eq!(m.tasks.get(1).map(|task| task.priority), Some(1));
    }

    /// Set project…: offered once there is a project; its menu checks the task's own.
    #[test]
    fn a_tasks_row_menu_sets_its_project() {
        let mut m = Model::default();
        for title in ["First", "Second"] {
            let (assign, state) = (crate::tasks::Assign::default(), crate::tasks::State::NeedsYou);
            m.update(Action::TaskAdd { title: title.into(), priority: 3, state, tab: None, assign });
        }
        m.tasks.tag(1, Some("atlas".into()), Some("app".into()));
        m.update(Action::ToggleSection { section: Section::Tasks });
        let labels = |m: &Model| -> Vec<String> {
            m.row_menu().map(|(_, items)| items.iter().map(|item| m.menu_label(*item)).collect()).unwrap_or_default()
        };
        m.update(open(ListRow::Task(2).into(), false));
        assert_eq!(labels(&m)[1], "Set project…");
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert_eq!(labels(&m), ["✓ no project", "atlas"]);
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert!(m.row_menu().is_none());
        assert_eq!(m.tasks.get(2).and_then(|task| task.project.as_deref()), Some("atlas"));
        // None again; its repository stays.
        m.update(open(ListRow::Task(1).into(), true));
        m.update(Action::RowMenuMove { delta: 1 });
        m.update(Action::RowMenuChoose { index: None });
        assert_eq!(labels(&m), ["no project", "✓ atlas"]);
        m.update(Action::RowMenuChoose { index: None });
        let first = m.tasks.get(1).unwrap();
        assert_eq!((first.project.as_deref(), first.repo.as_deref()), (None, Some("app")));
    }

    /// A waiting task's row menu cancels it, with Undo; a running one's stops its agent, the task kept.
    #[test]
    fn a_tasks_row_menu_cancels_it_or_stops_its_agent() {
        let mut m = Model::default();
        let (assign, state) = (crate::tasks::Assign::default(), crate::tasks::State::Captured);
        m.update(Action::TaskAdd { title: "Later".into(), priority: 3, state, tab: None, assign });
        m.update(Action::ToggleSection { section: Section::Tasks });
        let subject = crate::talk::Subject::Task(1);
        let last = |m: &Model| m.row_menu().and_then(|(_, items)| Some((items.len() - 1, *items.last()?)));
        m.update(open(ListRow::Task(1).into(), false));
        let (at, item) = last(&m).unwrap();
        assert_eq!((item, m.finish(&subject).map(|b| b.cancel)), (Item::CancelTask, Some(true)));
        m.update(Action::RowMenuChoose { index: Some(at) });
        assert!(m.row_menu().is_none() && m.tasks.live(1).is_none());
        assert_eq!(m.undo_offer.map(|offer| offer.moved), Some(crate::tasks::Moved::Cancelled));
        m.update(Action::TaskUndo);
        assert!(m.tasks.live(1).is_some());
        // Its agent up: Stop agent in Cancel's place, and none once asked.
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::TalkStart);
        assert!(m.agent_runs(&subject) && !m.cancels(1));
        if m.sidebar() != Some(Section::Tasks) {
            m.update(Action::ToggleSection { section: Section::Tasks });
        }
        m.update(open(ListRow::Task(1).into(), false));
        let (at, item) = last(&m).unwrap();
        assert_eq!(item, Item::StopAgent);
        let effects = m.update(Action::RowMenuChoose { index: Some(at) });
        assert_eq!(effects, [crate::model::Effect::StopAgent { task: subject }]);
        assert!(m.tasks.live(1).is_some());
        m.update(open(ListRow::Task(1).into(), false));
        assert!(!matches!(last(&m), Some((_, Item::StopAgent | Item::CancelTask))));
    }

    /// Cancelled with Tasks closed: a toast says how to undo it.
    #[test]
    fn a_cancel_with_tasks_closed_says_how_to_undo_it() {
        let mut m = Model::default();
        let (assign, state) = (crate::tasks::Assign::default(), crate::tasks::State::Captured);
        m.update(Action::TaskAdd { title: "Later".into(), priority: 3, state, tab: None, assign });
        let told = crate::model::Effect::Told { text: "Cancelled, U in Tasks undoes it: Later".into() };
        assert!(m.sidebar() != Some(Section::Tasks) && m.update(Action::RowDismiss { id: 1 }).contains(&told));
        // Zen draws no sidebar, a pinned one neither.
        m.update(Action::TaskUndo);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.sidebar_pinned = true;
        m.update(Action::Zen);
        assert!(m.zen.is_some() && m.sidebar() == Some(Section::Tasks));
        assert!(m.update(Action::RowDismiss { id: 1 }).contains(&told));
    }

    /// Review: with the new task open in the drawer, Rename from a menu did nothing (the box held
    /// the keyboard). Its line goes aside, kept, and the name is typed: a tab's, a task's.
    #[test]
    fn rename_from_a_menu_puts_the_new_task_aside() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::NewTab);
        // The box its empty tab opened put aside.
        m.update(Action::ComposeEscape);
        let tab = m.tabs[m.active].id;
        let assign = crate::tasks::Assign::default();
        let state = crate::tasks::State::NeedsYou;
        m.update(Action::TaskAdd { title: "Fix login".into(), priority: 3, state, tab: None, assign });
        m.update(Action::ToggleSection { section: Section::Tasks });
        for row in [MenuOf::Tab(tab), ListRow::Task(1).into()] {
            m.update(Action::OpenCompose { text: "half".into() });
            assert_eq!(m.mode(), crate::model::Mode::Compose);
            m.update(open(row.clone(), false));
            assert!(m.row_menu().is_some(), "{row:?}: no menu");
            m.update(Action::RowMenuChoose { index: Some(0) });
            assert!(m.inline_input.is_some(), "{row:?}: no name typed");
            m.update(Action::InlineCancel);
            m.update(Action::OpenCompose { text: String::new() });
            assert_eq!(m.compose_line().map(String::as_str), Some("half"), "{row:?}: line kept");
            m.update(Action::CloseCompose);
        }
    }

    /// A right click on a tab: Rename, Close as its × does.
    #[test]
    fn a_tabs_menu_renames_or_closes_it() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let first = m.tabs[m.active].id;
        let items = |m: &Model| m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        m.update(Action::RowMenu { row: MenuOf::Tab(first), dots: DOTS, keys: true });
        assert_eq!(items(&m), [Item::Rename, Item::Close]);
        assert_eq!(m.row_menu_action(Some(1)), Some(Action::CloseTab { index: Some(m.active) }));
        m.update(Action::RowMenuChoose { index: None });
        assert!(matches!(m.inline_input, Some(InlineInput::Tab { tab, .. }) if tab == first));
        m.update(Action::InlineCancel);
        // Home's own tab, or one not on the row on show: none.
        m.update(Action::RowMenu { row: MenuOf::Tab(HOME_TAB), dots: DOTS, keys: false });
        assert!(m.row_menu().is_none());
    }

    /// Review: Rename from the menu did nothing, and said nothing, where a name cannot be typed.
    #[test]
    fn what_an_item_stands_for_is_the_action_the_shell_asks_about() {
        let mut m = opened();
        assert_eq!(m.row_menu_action(None), Some(Action::WorkbookEdit { workbook: 1 }));
        assert_eq!(m.row_menu_action(Some(1)), None);
        // By a click the keys are on none: ↵ stands for nothing.
        m.update(open(MenuOf::Space(1), true));
        m.update(open(MenuOf::Space(1), false));
        assert_eq!(m.row_menu_action(None), None);
        // Visual mode on a terminal: a name cannot be typed, and the action says why.
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::SpaceSelect { index: 0 });
        m.update(Action::ToggleVisual);
        assert!(m.visual.is_some());
        m.update(open(MenuOf::Space(1), true));
        let rename = m.row_menu_action(None);
        assert_eq!(rename, Some(Action::WorkbookEdit { workbook: 1 }));
        assert_eq!(rename.and_then(|rename| m.waits(&rename)), Some("visual mode is on"));
    }

    /// A pane's ⋯ is a menu, the user's alone: an app pane's Create slot… (the dialog), a slot's
    /// Edit slot… (the dialog), Offer again, Give back the window and Clear slot. Nothing with
    /// `slots` off.
    #[test]
    fn a_panes_dots_offer_its_slot_acts_by_what_it_is() {
        let app = Kind::App { window: 1, title: "SECRET".into(), bundle: None, name: "Zoom".into() };
        let mut m = Model::default();
        m.update(Action::Open { kind: app, axis: Right, beside: None });
        let menu = |m: &mut Model, origin| {
            m.update(Action::RowMenu { row: MenuOf::Pane(1), dots: DOTS, keys: true }.sent_by(origin));
            m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default()
        };
        assert!(menu(&mut m, Origin::Socket).is_empty(), "a client's");
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotKeep]);
        // Create slot… stands for the dialog, which the shell opens with its look; the menu closes.
        let dialog = Action::SlotDialogOpen { pane: 1, look: crate::slot::Look::default() };
        assert_eq!(m.row_menu_action(None), Some(dialog.clone()));
        assert_eq!(m.refusal(&Action::RowMenuChoose { index: None }, Origin::Socket), Some(crate::slot::USERS_ALONE));
        m.update(Action::RowMenuChoose { index: None });
        assert!(m.row_menu.is_none());
        // A filled slot: Edit slot…, Give back the window, Clear slot.
        m.update(Action::SlotMake { pane: 1, pid: 7, slot: crate::slot::Slot::default() });
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotEdit, Item::SlotGiveBack, Item::SlotClear]);
        assert_eq!(m.row_menu_action(None), Some(dialog));
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert_eq!(m.pane(1).map(|p| matches!(p.kind, Kind::Slot { .. })), Some(true), "given back");
        // Waiting, its window passed over: Offer again forgets that, and leaves the menu. Its
        // items changing under it (the window closed: passed over no more) close it.
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotEdit, Item::SlotLookAgain, Item::SlotClear]);
        m.slots.get_mut(&1).map(|run| run.declined.clear());
        m.update(Action::RowMenuMove { delta: 1 });
        assert!(m.row_menu.is_none(), "closed, not on Clear slot");
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotEdit, Item::SlotClear]);
        m.slots.get_mut(&1).map(|run| run.declined.insert(1));
        m.update(Action::RowMenuMove { delta: 1 });
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotEdit, Item::SlotLookAgain, Item::SlotClear]);
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert!(m.slots[&1].declined.is_empty());
        assert_eq!(menu(&mut m, Origin::User), [Item::SlotEdit, Item::SlotClear]);
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert!(m.slots.is_empty() && m.pane(1).is_some_and(|p| p.kind == Kind::Empty), "cleared");
        // An empty pane has no ⋯ menu.
        assert!(menu(&mut m, Origin::User).is_empty());
    }

    #[test]
    fn a_links_menu_opens_it_or_copies_its_address_and_only_the_users() {
        let url = "https://example.com/a";
        let web = || MenuOf::Link(crate::links::Target::Web(url.into()), None);
        let mut m = Model::default();
        let open = |m: &mut Model, row: MenuOf| m.update(Action::RowMenu { row, dots: DOTS, keys: false });
        // A client opens none.
        let socket = Action::RowMenu { row: web(), dots: DOTS, keys: false };
        assert!(m.refusal(&socket, Origin::Socket).is_some());
        open(&mut m, web());
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::OpenLink, Item::CopyLink]));
        // Copy link: its address on the clipboard, the menu closed.
        let effects = m.update(Action::RowMenuChoose { index: Some(1) });
        assert!(effects.contains(&crate::model::Effect::CopyText { text: url.into() }));
        assert!(m.row_menu.is_none());
        // Open link: as its click (`web_panes` on: a pane).
        open(&mut m, web());
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert!(m.panes.iter().any(|p| p.kind == Kind::Web { url: url.into(), profile: None }));
        // A viewer's: opened beside it, as its click is.
        open(&mut m, MenuOf::Link(crate::links::Target::Web(url.into()), Some(1)));
        assert_eq!(
            m.row_menu_action(Some(0)),
            Some(Action::LinkOpen { url: url.into(), pane: Some(1), browser: false })
        );
        m.update(Action::RowMenuClose);
        // A file's: its path copied.
        open(&mut m, MenuOf::Link(crate::links::Target::File("/code/app/a.rs".into()), None));
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::CopyPath]));
        let effects = m.update(Action::RowMenuChoose { index: Some(0) });
        assert!(effects.contains(&crate::model::Effect::CopyText { text: "/code/app/a.rs".into() }));
    }

    #[test]
    fn a_file_panes_title_copies_reveals_or_opens_its_page_and_only_the_users() {
        use crate::model::Effect;
        let mut m = Model::default();
        let path = "/tmp/brief/index.html";
        m.update(Action::OpenPage { path: path.into(), beside: None, owner: None, tab: false }.sent_by(Origin::Socket));
        // A page pane as a layout saved before agents' pages became web panes keeps it.
        let page = m.panes.iter_mut().find(|p| matches!(p.kind, Kind::Web { .. }));
        let page = page.map(|p| {
            p.kind = Kind::Page { page: crate::model::web::Page::File { path: path.into() } };
            p.id
        });
        let page = page.expect("a page pane");
        let open =
            |m: &mut Model, pane| m.update(Action::RowMenu { row: MenuOf::Title(pane), dots: DOTS, keys: false });
        // A client opens none.
        let socket = Action::RowMenu { row: MenuOf::Title(page), dots: DOTS, keys: false };
        assert_eq!(m.refusal(&socket, Origin::Socket), Some(TITLE_USERS));
        // A page an agent opened: copy, reveal, or the browser, each its full path.
        open(&mut m, page);
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::CopyPath, Item::Reveal, Item::OpenInBrowser]));
        assert!(m.update(Action::RowMenuChoose { index: Some(0) }).contains(&Effect::CopyText { text: path.into() }));
        assert!(m.row_menu.is_none());
        open(&mut m, page);
        assert!(m.update(Action::RowMenuChoose { index: Some(1) }).contains(&Effect::Reveal { path: path.into() }));
        open(&mut m, page);
        let browser = Effect::OpenFileInBrowser { path: path.into() };
        assert!(m.update(Action::RowMenuChoose { index: Some(2) }).contains(&browser));
        // A viewer of text: copy and reveal, no browser. A picture's: the browser too.
        let shot = "/tmp/brief/shot.gif";
        let file = |path: &str| Action::OpenFile {
            path: path.into(),
            axis: Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(file("/tmp/brief/notes.txt"));
        let text = m.focused.expect("a viewer");
        open(&mut m, text);
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::CopyPath, Item::Reveal]));
        m.update(file(shot));
        let viewer =
            m.panes.iter().find(|p| p.kind == Kind::File { path: shot.into() }).map(|p| p.id).expect("a viewer");
        open(&mut m, viewer);
        assert_eq!(m.row_menu().map(|(_, items)| items), Some(vec![Item::CopyPath, Item::Reveal, Item::OpenInBrowser]));
        let browser = Effect::OpenFileInBrowser { path: shot.into() };
        assert!(m.update(Action::RowMenuChoose { index: Some(2) }).contains(&browser));
        // The same from the pane's own button; a text file's has none.
        assert_eq!(m.update(Action::WebPopOut { pane: viewer }), [browser]);
        assert_eq!(m.update(Action::WebPopOut { pane: text }), []);
        open(&mut m, viewer);
        assert!(m.update(Action::RowMenuChoose { index: Some(0) }).contains(&Effect::CopyText { text: shot.into() }));
        // A terminal's title has no menu.
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        let terminal = m.focused.expect("a terminal");
        open(&mut m, terminal);
        assert!(m.row_menu.is_none());
    }
}
