//! The command palette: every command that needs no argument, by name, and how a typed query
//! ranks them. The shell runs a command as its menu item does; its key is the shell's binding.

use serde::{Deserialize, Serialize};

use crate::edit::Field;
use crate::features::Feature;
use crate::goto::GoTo;
use crate::model::Owner;
use crate::model::references::References;

/// Why a client's request to the palette is refused.
pub const USERS_ALONE: &str = "only the user runs the command palette";
/// Why an action waits, or a client's is refused, while the palette is open.
pub const PALETTE_OPEN: &str = "the command palette is open";

/// Where a command is listed, e.g. "Panes".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Panes,
    Tabs,
    Tasks,
    View,
    Developer,
    App,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Panes => "Panes",
            Group::Tabs => "Tabs",
            Group::Tasks => "Tasks",
            Group::View => "View",
            Group::Developer => "Developer",
            Group::App => "App",
        }
    }
}

/// One list makes the enum, `ALL`, the names and descriptions: a command cannot be left out of the palette.
macro_rules! commands {
    ($($variant:ident: $name:literal, $group:ident, $description:literal;)*) => {
        /// A command, as the menu bar names it. The shell maps each to its menu item's action.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Command { $($variant),* }

        /// Every command, in the order the palette lists them with nothing typed.
        pub const ALL: &[Command] = &[$(Command::$variant),*];

        impl Command {
            /// Its menu item's name, e.g. "Terminal Right".
            pub fn name(self) -> &'static str {
                match self { $(Command::$variant => $name),* }
            }

            pub fn group(self) -> Group {
                match self { $(Command::$variant => Group::$group),* }
            }

            /// What it does, in a line: under its name in the palette.
            pub fn description(self) -> &'static str {
                match self { $(Command::$variant => $description),* }
            }
        }
    };
}

commands! {
    SplitRight: "Terminal Right", Panes, "A new terminal beside this pane";
    SplitDown: "Terminal Below", Panes, "A new terminal under this pane";
    PickPane: "New Pane…", Panes, "Choose what opens beside this one: a terminal, a page, an app, a file";
    PickPaneDown: "New Pane Below…", Panes, "Choose what opens under this one: a terminal, a page, an app, a file";
    NewWebPage: "New Web Page", Panes, "A browser pane beside this one; on a web page, edit its address";
    NewWebPageBelow: "New Web Page Below", Panes, "A browser pane under this one: type its address";
    WebTools: "Inspect Page", Panes, "This web page's DevTools, opened beside it or focused; again, back";
    WebToolsBelow: "Inspect Page Below", Panes, "This web page's DevTools, opened under it or focused; again, back";
    ClosePane: "Close Pane", Panes, "Close the focused pane; the others take its room";
    FocusLeft: "Focus Left", Panes, "The keyboard to the pane on the left, or the sidebar past the last";
    FocusRight: "Focus Right", Panes, "The keyboard to the pane on the right";
    FocusUp: "Focus Up", Panes, "The keyboard to the pane above";
    FocusDown: "Focus Down", Panes, "The keyboard to the pane below";
    FocusNext: "Next Pane", Panes, "The keyboard to the next pane of this tab";
    FocusPrev: "Previous Pane", Panes, "The keyboard to the pane before, in this tab";
    ResizeLeft: "Resize Left", Panes, "Move the split beside this pane to the left";
    ResizeRight: "Resize Right", Panes, "Move the split beside this pane to the right";
    ResizeUp: "Resize Up", Panes, "Move the split above or below this pane up";
    ResizeDown: "Resize Down", Panes, "Move the split above or below this pane down";
    Equalize: "Even Out the Splits", Panes, "Equal widths in each row of panes, equal heights in each column";
    FitPane: "Fit to the App's Window", Panes, "Size this pane to the window of the app in it";
    SwapLeft: "Swap Left", Panes, "Trade places with the pane on the left";
    SwapRight: "Swap Right", Panes, "Trade places with the pane on the right";
    SwapUp: "Swap Up", Panes, "Trade places with the pane above";
    SwapDown: "Swap Down", Panes, "Trade places with the pane below";
    NewTab: "New Tab", Tabs, "An empty tab in the focused pane";
    NextTab: "Next Tab", Tabs, "Show the next tab of the focused pane";
    PrevTab: "Previous Tab", Tabs, "Show the tab before, in the focused pane";
    CloseTab: "Close Tab", Tabs, "Close every pane and tab of this task or workspace";
    RenameTab: "Rename Tab", Tabs, "Type a name for this tab; empty gives the automatic one back";
    FileExplorer: "File Explorer", Panes, "Browse this checkout's files, beside this pane";
    CodeCity: "Code City", Panes, "This checkout drawn as a city, beside this pane";
    FileExplorerBelow: "File Explorer Below", Panes, "Browse this checkout's files, under this pane";
    ReviewChanges: "Review Changes", Panes, "This checkout's changes from its base branch, file by file";
    ShowChanges: "Show Changes", View, "Show or hide the sidebar's list of this checkout's changed files";
    ShowCode: "Show Code", View, "This checkout's city and changes, over the panes or on display two";
    MovePane: "Move Pane to Display Two", Panes, "This pane to the second display, or back";
    ZoomOut: "Zoom Out or In", View, "Every tab of this workspace as tiles, or back to one";
    NewTask: "New Task", Tasks, "Say what needs doing and start an agent on it";
    QuickNote: "Quick Note", Tasks, "File a thought with what is in front: the meeting, the task";
    NewIdea: "New Idea", Tasks, "A blank page beside this, saved in your notes as you type";
    NewIdeaBelow: "New Idea Below", Tasks, "A blank page under this, saved in your notes as you type";
    NewIdeaWorkspace: "New Idea in a Workspace", Tasks, "A blank page alone in a new workspace, saved in your notes as you type";
    NewProject: "New Project", Tasks, "Name it, and its note opens: what the work is for, its tasks beside it";
    NewTodo: "New To-Do", Tasks, "Type a line into your to-do note, and the next";
    // After New Task: a query of a name ranks a later tie lower.
    MoveTabToTask: "Move Tab to…", Tabs, "Send this tab to another task or workspace";
    NextNeedsYou: "Next Task", Tasks, "Open the next task that needs you";
    WeekFocus: "This Week's Focus…", Tasks, "Choose the projects that come first this week";
    // After Next Task: a query of its name ranks a later tie lower.
    NextChat: "Next in the Drawer's Rail", Tabs, "Show the next conversation, or the transcript, in the drawer";
    PrevChat: "Previous in the Drawer's Rail", Tabs, "Show the one before, or the transcript, in the drawer";
    HideSpace: "Hide", Tabs, "Take this task off the top row, still running; close a workspace";
    GoHome: "Go to Welcome", Tabs, "The home screen: what needs you, and what you can open";
    GoBack: "Go Back", Tabs, "The task or workspace you were on before";
    GoForward: "Go Forward", Tabs, "Undo Go Back";
    CapturePane: "Capture the Pane", Tasks, "Freeze this pane as a picture to draw on, for a new task";
    CommentAnywhere: "Comment on Any Window", Tasks, "Point at something in any app's window and write about it";
    TalkFocus: "Type in the Conversation", Tasks, "The keyboard to the conversation in the drawer, or back";
    EditMessage: "Edit Message in Editor", Tasks, "Write the message in your own editor";
    DrawerToggle: "Open or Collapse the Drawer", Tasks, "Show or hide the conversation at the right";
    DrawerWide: "Pull the Drawer Out or Back", Tasks, "Widen the drawer over the panes, or put it back";
    StopAgent: "Stop the Agent", Tasks, "End the agent in the drawer, not its turn alone";
    DialToggle: "Toggle Agent Dial", Tasks, "Show or hide the lights of what the agent is doing";
    RecheckModels: "Recheck Models", Tasks, "Ask Claude Code and Codex again which models they offer";
    AddToRepos: "Add Folder to Repos", Panes, "List this terminal's repository in the sidebar";
    DeleteDoneWorktrees: "Delete Done Worktrees…", Panes, "Remove finished worktrees: merged, or never a pull request; asks first";
    StartFresh: "Start Fresh", App, "Forget the saved layout: the next launch opens empty";
    Features: "Features…", App, "Turn parts that are not finished yet on or off";
    ColorTheme: "Color Theme…", App, "Try the themes and keep one";
    SidebarToggle: "Open or Collapse the Sidebar", View, "Show or hide the sidebar at the left";
    SidebarPin: "Pin or Float the Sidebar", View, "Dock the sidebar beside the panes, or float it over them";
    ListMode: "Drive the Bar with the Keyboard", View, "Move through the sidebar with j, k and ↵";
    SneakMode: "Label the Controls", View, "A short label on each control: type it to click";
    VisualMode: "Select with the Keyboard", View, "Select and copy a terminal's text without the mouse";
    FillDisplay: "Fill the Whole Display", View, "Cover the menu bar and the Dock, or restore the window";
    Zen: "Zen", View, "The focused pane, or ⌃G's editor, alone on the display; again: back";
    ShowKeys: "Keys", View, "Every shortcut, the ones you have not learned first";
    ResetKeyCounts: "Reset Key Counts", View, "Forget which shortcuts you have learned";
    CalendarBack: "Previous Day in Calendar", View, "The day before, in the sidebar's calendar";
    CalendarForward: "Next Day in Calendar", View, "The day after, in the sidebar's calendar";
    CalendarToday: "Today in Calendar", View, "Back to today in the sidebar's calendar";
    PauseRoutines: "Pause or Resume Routines", View, "Stop scheduled routines from starting, or let them again";
    Transcribe: "Start or Stop Transcribing", View, "Write down what the focused app says, on this Mac; again stops";
    AgentMenu: "Agent Mode…", Panes, "Choose what agents may do in this pane";
    AgentOff: "Agent Mode: Off", Panes, "Agents may neither see nor use this pane";
    AgentSee: "Agent Mode: See", Panes, "Agents may read this pane, not use it";
    AgentAct: "Agent Mode: See and Act", Panes, "Agents may read this pane and use it";
    PauseTranscript: "Pause or Resume Transcribing", View, "Hold the transcript that is on, or go on with it";
    AxOverlay: "Accessibility Overlay", Developer, "Outline what the focused app exposes to accessibility";
    AxInspector: "Accessibility Inspector", Developer, "The focused app's accessibility tree, in a panel at the right";
    InspectorFilter: "Filter the Accessibility Inspector", Developer, "Find an element in the inspector's tree";
    InspectorRefresh: "Read the Inspected App Again", Developer, "Update the inspector's tree";
    CopyState: "Copy State as JSON", Developer, "What Taloplex tells agents about itself, to the clipboard";
    CitySpin: "Spin the City and Time Its Frames", Developer, "Turn the code city once round and report its frame times";
    CompareSpeech: "Compare Speech Engines", Developer, "Say something once and see what Apple, Whisper and Parakeet each hear";
    TypingTime: "Time Typing in This Terminal", Developer, "Measure the delay from a key to its letter on screen";
    // Before the Developer one: a tie of "Open Settings" goes to the earlier.
    EditSettings: "Open Settings", App, "Edit settings.json in a tab here";
    ConfigTs: "Turn config.ts On or Off", App, "Your commands, sections, status bar items, city layers";
    WhatRuns: "What Runs…", App, "What config.ts and Taloplex's own file add, and how each last run went";
    CheckoutBuiltIns: "Built-ins From This Checkout…", Developer, "Run config.builtins.ts of the workspace's folder, with no build";
    AppBuiltIns: "Built-ins From the App", Developer, "Run Taloplex's own again, not a checkout's";
    OpenSettings: "Open the Settings File", Developer, "Open settings.json in the Mac's text editor";
    OpenFolder: "Open the Taloplex Folder", Developer, "Show Taloplex's own folder in the Finder";
    BringBack: "Bring All Windows Back", Developer, "Move app windows stranded off screen to the main display";
    About: "About Taloplex", App, "Its version and build";
    DrawCurtain: "Draw the Curtain", App, "Cover every display while agents work; Touch ID or password lifts it";
    ShowNotices: "Past Notices", View, "The last messages Taloplex showed, newest first";
    Hide: "Hide Taloplex", App, "Hide its windows, as any Mac app's";
    Quit: "Quit Taloplex", App, "End Taloplex; asks first while something runs";
}

/// The open palette: a filter, and the row it highlights.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Palette {
    pub query: Field,
    /// Index into `matches()`, or `task_matches()` while it lists tasks.
    pub selected: usize,
    /// Move Tab to…: the spaces to move the tab on show to, not commands.
    pub tasks: Option<Vec<TaskChoice>>,
    /// Features…: the flags, each with whether it is on, not commands.
    pub features: Option<Vec<FeatureChoice>>,
    /// Color Theme…: the themes to choose from. Never in the state: one may be a file of the user's.
    #[serde(skip)]
    pub themes: Option<Vec<ThemeChoice>>,
    /// What Runs…: what `config.ts` and ours give, and Taloplex's folder, where the files are. Never in the state: they are the user's words.
    #[serde(skip)]
    pub runs: Option<(String, Vec<crate::model::what_runs::Row>)>,
    /// Go to (⌘P): places, then a file; a query starting `>` lists the commands. Never in the state.
    #[serde(skip)]
    pub goto: Option<GoTo>,
    /// Where a name is used (⇧F12). Never in the state: it is the user's code.
    #[serde(skip)]
    pub references: Option<References>,
    /// The user's own commands (`config_ts`), by title, as they were when it opened: no row moves under the highlight. Never in the state: they are the user's words.
    #[serde(skip)]
    pub own: Vec<String>,
    /// Those that come with Taloplex in `config.builtins.ts`, but for a title in `own`: the user's is run in its place.
    #[serde(skip)]
    pub built_in: Vec<String>,
}

/// A row of the palette while it lists commands.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Command(Command),
    /// The user's own, by title (`model::config_ts`).
    Own(String),
    /// One of `config.builtins.ts`, by title.
    BuiltIn(String),
}

/// Where the user's own commands are listed, and what is under each one's name.
pub const OWN_GROUP: &str = "config.ts";
pub const OWN_ABOUT: &str = "Your own command";
pub const BUILT_IN_ABOUT: &str = "Comes with Taloplex; a command of yours with this title replaces it";

/// What the palette lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Commands,
    Tasks,
    Features,
    Themes,
    References,
    Runs,
    Places,
    Files,
}

/// A flag Features… lists, and whether it is on: choosing it turns it the other way.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeatureChoice {
    pub feature: Feature,
    pub on: bool,
}

/// A theme Color Theme… lists, and whether it is the one in use.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeChoice {
    pub theme: crate::model::themes::Choice,
    pub name: String,
    /// The extension it is from.
    pub from: Option<String>,
    /// It was read, and makes no theme: it cannot be chosen.
    pub broken: bool,
    pub on: bool,
}

/// A space the tab may move to: a task's or a workbook's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskChoice {
    pub to: Owner,
    pub title: String,
}

impl Palette {
    pub fn view(&self) -> View {
        match (&self.tasks, &self.features, &self.goto) {
            (Some(_), ..) => View::Tasks,
            (_, Some(_), _) => View::Features,
            _ if self.themes.is_some() => View::Themes,
            _ if self.references.is_some() => View::References,
            _ if self.runs.is_some() => View::Runs,
            (.., Some(goto)) if goto.drill.is_some() => View::Files,
            (.., Some(_)) if !self.query.text().starts_with('>') => View::Places,
            _ => View::Commands,
        }
    }

    /// The commands the query matches (in go-to, after its `>`); none while it lists anything else.
    pub fn matches(&self) -> Vec<Row> {
        if self.view() != View::Commands {
            return Vec::new();
        }
        let text = self.query.text();
        let query = if self.goto.is_some() { text.strip_prefix('>').unwrap_or(text) } else { text };
        rank(query, &self.own, &self.built_in)
    }

    /// The flags the query matches, by id, title or description.
    pub fn feature_matches(&self) -> Vec<&FeatureChoice> {
        self.best(&self.features, |c| format!("{} {} {}", c.feature.name(), c.feature.title(), c.feature.description()))
    }

    /// The themes the query matches by name.
    pub fn theme_matches(&self) -> Vec<&ThemeChoice> {
        self.best(&self.themes, |c| c.name.clone())
    }

    /// What runs that the query matches, by its title, its kind or its file.
    pub fn run_matches(&self) -> Vec<&crate::model::what_runs::Row> {
        let query = letters(self.query.text());
        let rows = self.runs.iter().flat_map(|(_, rows)| rows);
        let mut scored: Vec<_> =
            rows.filter_map(|row| Some((score(&query, &format!("{} {}", row.title, row.about()))?, row))).collect();
        scored.sort_by_key(|(score, _)| -score);
        scored.into_iter().map(|(_, row)| row).collect()
    }

    /// The tasks the query matches; none while it lists commands.
    pub fn task_matches(&self) -> Vec<&TaskChoice> {
        self.best(&self.tasks, |c| c.title.clone())
    }

    /// The choices the query matches by their `text`, best first, ties in their order.
    fn best<'a, T>(&self, list: &'a Option<Vec<T>>, text: impl Fn(&T) -> String) -> Vec<&'a T> {
        let query = letters(self.query.text());
        let mut scored: Vec<(i64, &T)> =
            list.iter().flatten().filter_map(|choice| Some((score(&query, &text(choice))?, choice))).collect();
        scored.sort_by_key(|(score, _)| -score);
        scored.into_iter().map(|(_, choice)| choice).collect()
    }

    /// How many rows it shows.
    pub fn count(&self) -> usize {
        match (self.view(), &self.goto) {
            (View::Tasks, _) => self.task_matches().len(),
            (View::Features, _) => self.feature_matches().len(),
            (View::Themes, _) => self.theme_matches().len(),
            (View::References, _) => self.references.as_ref().map_or(0, |list| list.matches(self.query.text()).0.len()),
            (View::Runs, _) => self.run_matches().len(),
            (View::Places, Some(goto)) => goto.place_matches(self.query.text()).len(),
            (View::Files, Some(goto)) => goto.rows.len(),
            _ => self.matches().len(),
        }
    }
}

/// The commands `query` matches, best first: its letters in order, ignoring case, in the
/// command's name, else in its group and name ("dev" finds every Developer command). Nothing
/// typed: all of them, the user's `own` first, then in `ALL`'s order, then `built_in`. Ties keep that order.
pub fn rank(query: &str, own: &[String], built_in: &[String]) -> Vec<Row> {
    let query = letters(query);
    let own = own.iter().map(|title| (OWN_GROUP, title.as_str(), Row::Own(title.clone())));
    let all = ALL.iter().map(|&command| (command.group().label(), command.name(), Row::Command(command)));
    let built_in = built_in.iter().map(|title| (Group::App.label(), title.as_str(), Row::BuiltIn(title.clone())));
    let mut scored: Vec<(i64, Row)> = own
        .chain(all)
        .chain(built_in)
        .filter_map(|(group, name, row)| {
            let named = score(&query, name);
            // Behind every match of the name alone.
            let grouped = || score(&query, &format!("{group} {name}")).map(|s| s - 1000);
            named.or_else(grouped).map(|score| (score, row))
        })
        .collect();
    // Stable: ties keep their order.
    scored.sort_by_key(|(score, _)| -score);
    scored.into_iter().map(|(_, row)| row).collect()
}

/// A query as `score` takes it: lowercase, no spaces.
pub(crate) fn letters(query: &str) -> Vec<char> {
    query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// How well `query` (lowercase, no spaces) runs through `text` in order: higher is better.
/// `None`: it does not. A letter at the start of a word, or right after the one before it,
/// counts for more, the latter most, so "tr" ranks "Terminal Right" above "Next Tab". Spaces in `text` are
/// skipped as `query` has none.
pub fn score(query: &[char], text: &str) -> Option<i64> {
    let chars: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let starts: Vec<bool> = (0..chars.len()).map(|i| i == 0 || !chars[i - 1].is_alphanumeric()).collect();
    // best[j]: the best score of the query so far with its last letter at `j`. None: no way.
    let mut best: Vec<Option<i64>> = vec![Some(0); chars.len() + 1];
    let mut first = true;
    for &q in query {
        let mut next = vec![None; chars.len() + 1];
        // The best of `best` before each place, and whether the letter just before was matched.
        let mut before: Option<i64> = if first { Some(0) } else { None };
        for j in 0..chars.len() {
            let adjacent = if first { None } else { best[j] };
            if chars[j] == q {
                let word = if starts[j] { 8 } else { 0 };
                let run = adjacent.map(|s| s + 1 + word + 10);
                let gap = before.map(|s| s + 1 + word);
                next[j + 1] = run.max(gap);
            }
            if !first {
                before = before.max(best[j]);
            }
        }
        best = next;
        first = false;
    }
    if query.is_empty() { Some(0) } else { best.into_iter().flatten().max() }
}

/// `text`'s letters lowercased, each with the char of `text` it came from (`İ` lowers to two).
pub(crate) fn lowered(text: &str) -> (Vec<char>, Vec<usize>) {
    text.chars().enumerate().flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i))).unzip()
}

/// `score`, and the chars of `text` (indices, ascending) its best match takes: to light them.
/// Its score is `score`'s; slower, so for the rows shown, not every candidate.
pub(crate) fn hits(query: &[char], text: &str) -> Option<(i64, Vec<usize>)> {
    let (chars, from) = lowered(text);
    let starts: Vec<bool> = (0..chars.len()).map(|i| i == 0 || !chars[i - 1].is_alphanumeric()).collect();
    // As `score`, and `back[q][j]`: where letter `q - 1` was (as `best`'s index) when `q` ends at `j`.
    let mut best: Vec<Option<i64>> = vec![Some(0); chars.len() + 1];
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(query.len());
    for (n, &q) in query.iter().enumerate() {
        let first = n == 0;
        let mut next = vec![None; chars.len() + 1];
        let mut came = vec![0; chars.len() + 1];
        let (mut before, mut before_at): (Option<i64>, usize) = (if first { Some(0) } else { None }, 0);
        for j in 0..chars.len() {
            let adjacent = if first { None } else { best[j] };
            if chars[j] == q {
                let word = if starts[j] { 8 } else { 0 };
                let run = adjacent.map(|s| s + 1 + word + 10);
                let gap = before.map(|s| s + 1 + word);
                next[j + 1] = run.max(gap);
                came[j + 1] = if run > gap { j } else { before_at };
            }
            if !first && best[j] >= before {
                (before, before_at) = (best[j], j);
            }
        }
        best = next;
        back.push(came);
    }
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let (mut end, score) = best.iter().enumerate().filter_map(|(j, s)| Some((j, (*s)?))).max_by_key(|(_, s)| *s)?;
    let mut taken = Vec::with_capacity(query.len());
    for came in back.iter().rev() {
        taken.push(from[end - 1]);
        end = came[end];
    }
    taken.reverse();
    taken.dedup();
    Some((score, taken))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuzz::Rng;

    /// Ottospace's own commands alone.
    fn rank(query: &str) -> Vec<Command> {
        let command = |row| if let Row::Command(command) = row { command } else { panic!("{row:?}") };
        super::rank(query, &[], &[]).into_iter().map(command).collect()
    }

    #[test]
    fn the_users_own_come_first_and_are_found_by_name_or_file() {
        let own = ["Toggle Dock".to_string(), "Next Tab".to_string()];
        let first = |query: &str| super::rank(query, &own, &[]).swap_remove(0);
        assert_eq!((first(""), first("togdock")), (Row::Own(own[0].clone()), Row::Own(own[0].clone())));
        assert_eq!(first("next tab"), Row::Own(own[1].clone()), "a tie is theirs");
        assert_eq!(first("quit"), Row::Command(Command::Quit));
        assert!(super::rank("config.ts", &own, &[]).contains(&Row::Own(own[0].clone())));
    }

    fn names(query: &str) -> Vec<&'static str> {
        rank(query).into_iter().map(Command::name).collect()
    }

    #[test]
    fn nothing_typed_lists_every_command_in_order() {
        assert_eq!(rank(""), ALL);
        assert_eq!(rank("  "), ALL);
    }

    #[test]
    fn letters_in_order_match_ignoring_case() {
        assert_eq!(names("TERMRIGHT")[0], "Terminal Right");
        assert!(names("thgir").is_empty());
        // Spaces in the query are not letters to find.
        assert_eq!(names("close tab")[0], "Close Tab");
    }

    #[test]
    fn word_starts_and_runs_rank_first() {
        // "tr" runs in "Transcribing": a run beats two word starts.
        assert_eq!(names("tri")[0], "Terminal Right");
        assert_eq!(names("acov")[0], "Accessibility Overlay");
        assert_eq!(names("next")[..2], ["Next Pane", "Next Tab"]);
        assert_eq!(names("quit")[0], "Quit Taloplex");
    }

    #[test]
    fn a_group_name_finds_its_commands_after_name_matches() {
        let developer: Vec<Command> = ALL.iter().copied().filter(|c| c.group() == Group::Developer).collect();
        let found = rank("developer");
        assert!(developer.iter().all(|c| found.contains(c)), "{found:?}");
        // "Dev" matches no name, so it is the group's alone.
        assert_eq!(rank("dev"), developer);
    }

    #[test]
    fn every_command_is_listed_once_with_a_name() {
        for (i, c) in ALL.iter().enumerate() {
            assert!(!ALL[..i].contains(c), "{c:?} twice");
            assert!(!c.name().is_empty());
            // On one line of the palette.
            assert!((1..=70).contains(&c.description().chars().count()), "{c:?}: {}", c.description());
            assert!(!ALL[..i].iter().any(|o| o.name() == c.name()), "two commands named {}", c.name());
        }
    }

    /// A naive check of a subsequence, to hold `score` to.
    fn runs_through(query: &[char], text: &str) -> bool {
        let mut letters = text.chars().flat_map(char::to_lowercase);
        query.iter().all(|q| letters.any(|c| c == *q))
    }

    /// Random queries: letters from the names, and others. Every command matched has the letters
    /// in order; none that does is left out; none is listed twice; and the full name ranks first.
    #[test]
    fn random_queries_match_exactly_the_commands_they_run_through() {
        let seed = std::env::var("OTTOSPACE_PROP_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
        let mut rng = Rng::new(seed);
        let letters: Vec<char> = ALL.iter().flat_map(|c| c.name().chars()).chain("zqXÉ…ß ".chars()).collect();
        for _ in 0..2000 {
            let len = rng.below(6);
            let query: String = (0..len).map(|_| rng.pick(&letters)).collect();
            let wanted: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
            let found = rank(&query);
            for (i, c) in found.iter().enumerate() {
                assert!(!found[..i].contains(c), "{query:?}: {c:?} twice");
            }
            for c in ALL {
                let whole = format!("{} {}", c.group().label(), c.name());
                let expect = runs_through(&wanted, c.name()) || runs_through(&wanted, &whole);
                assert_eq!(found.contains(c), expect, "{query:?} and {:?}", c.name());
            }
        }
        for c in ALL {
            assert_eq!(rank(c.name())[0], *c, "its own name ranks {:?} first", c.name());
        }
    }

    #[test]
    fn hits_are_the_letters_the_best_match_takes() {
        let at = |query: &str, text: &str| hits(&letters(query), text).map(|(_, taken)| taken);
        // A word start and a run beat the first letters seen.
        assert_eq!(at("tr", "Next Tab Terminal Right"), Some(vec![9, 18]));
        assert_eq!(at("main", "src/domain/main.rs"), Some(vec![11, 12, 13, 14]));
        assert_eq!(at("", "abc"), Some(vec![]));
        assert_eq!(at("zz", "abc"), None);
        // Indices are chars, not bytes, and a letter that lowers to two is one char.
        assert_eq!(at("éb", "aÉb"), Some(vec![1, 2]));
        assert_eq!(at("i\u{307}x", "\u{130}x"), Some(vec![0, 1]));
    }

    /// Random queries and texts: `hits` scores as `score`, and takes the query's letters, in order.
    #[test]
    fn hits_score_as_score_does() {
        let seed = std::env::var("OTTOSPACE_PROP_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
        let mut rng = Rng::new(seed);
        let letters: Vec<char> = "abab/_.-AÉéßİ x".chars().collect();
        for _ in 0..5000 {
            let query: Vec<char> = (0..rng.below(5)).map(|_| rng.pick(&letters)).flat_map(char::to_lowercase).collect();
            let text: String = (0..rng.below(14)).map(|_| rng.pick(&letters)).collect();
            let found = hits(&query, &text);
            assert_eq!(found.as_ref().map(|(s, _)| *s), score(&query, &text), "{query:?} in {text:?}");
            if let Some((_, taken)) = found {
                let chars: Vec<char> = text.chars().collect();
                assert!(taken.windows(2).all(|w| w[0] < w[1]), "{query:?} in {text:?}: {taken:?}");
                let lit: Vec<char> = taken.iter().flat_map(|i| chars[*i].to_lowercase()).collect();
                assert!(runs_through(&query, &lit.iter().collect::<String>()), "{query:?} in {text:?}: {taken:?}");
            }
        }
    }
}
