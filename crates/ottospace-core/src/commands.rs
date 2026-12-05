//! The command palette: every command that needs no argument, by name, and how a typed query
//! ranks them. The shell runs a command as its menu item does; its key is the shell's binding.

use serde::{Deserialize, Serialize};

use crate::edit::Field;
use crate::features::Feature;
use crate::goto::GoTo;
use crate::model::Owner;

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
    Workbook,
    Marks,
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
            Group::Workbook => "Workspace",
            Group::Marks => "Marks",
            Group::View => "View",
            Group::Developer => "Developer",
            Group::App => "App",
        }
    }
}

/// One list makes the enum, `ALL` and the names: a command cannot be left out of the palette.
macro_rules! commands {
    ($($variant:ident: $name:literal, $group:ident;)*) => {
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

            /// The flag it is behind: off, it is not listed, nor is its menu item.
            pub fn feature(self) -> Option<Feature> {
                match (self, self.group()) {
                    (_, Group::Marks) => Some(Feature::Marks),
                    (Command::Transcribe | Command::PauseTranscript, _) => Some(Feature::Transcripts),
                    (Command::NewWebPage | Command::NewWebPageBelow | Command::WebTools | Command::WebToolsBelow, _) => {
                        Some(Feature::WebPanes)
                    }
                    (Command::ZoomOut, _) => Some(Feature::ZoomOut),
                    (Command::Decisions, _) => Some(Feature::Decisions),
                    (Command::WeekFocus, _) => Some(Feature::DecisionSources),
                    (Command::CitySpin, _) => Some(Feature::CodeCity),
                    (Command::ReviewChanges, _) => Some(Feature::Review),
                    (Command::CommentAnywhere, _) => Some(Feature::CommentAnywhere),
                    (Command::PauseRoutines, _) => Some(Feature::Routines),
                    (Command::AgentMenu | Command::AgentOff | Command::AgentSee | Command::AgentAct, _) => {
                        Some(Feature::AgentMode)
                    }
                    _ => None,
                }
            }

            /// The flag that retires it: on, it is not listed, nor is its menu item.
            pub fn retired_by(self) -> Option<Feature> {
                match self {
                    // Workspaces are switched with ⌘P and the Tasks tab (`docs/ai/pane-tabs.md`).
                    Command::NextSpace | Command::PrevSpace => Some(Feature::PaneTabs),
                    _ => None,
                }
            }
        }
    };
}

commands! {
    SplitRight: "Terminal Right", Panes;
    SplitDown: "Terminal Below", Panes;
    PickPane: "New Pane…", Panes;
    PickPaneDown: "New Pane Below…", Panes;
    NewWebPage: "New Web Page", Panes;
    NewWebPageBelow: "New Web Page Below", Panes;
    WebTools: "Inspect Page", Panes;
    WebToolsBelow: "Inspect Page Below", Panes;
    ClosePane: "Close Pane", Panes;
    FocusLeft: "Focus Left", Panes;
    FocusRight: "Focus Right", Panes;
    FocusUp: "Focus Up", Panes;
    FocusDown: "Focus Down", Panes;
    FocusNext: "Next Pane", Panes;
    FocusPrev: "Previous Pane", Panes;
    ResizeLeft: "Resize Left", Panes;
    ResizeRight: "Resize Right", Panes;
    ResizeUp: "Resize Up", Panes;
    ResizeDown: "Resize Down", Panes;
    Equalize: "Even Out the Splits", Panes;
    FitPane: "Fit to the App's Window", Panes;
    SwapLeft: "Swap Left", Panes;
    SwapRight: "Swap Right", Panes;
    SwapUp: "Swap Up", Panes;
    SwapDown: "Swap Down", Panes;
    NewTab: "New Tab", Tabs;
    NextTab: "Next Tab", Tabs;
    PrevTab: "Previous Tab", Tabs;
    CloseTab: "Close Tab", Tabs;
    RenameTab: "Rename Tab", Tabs;
    FileExplorer: "File Explorer", Panes;
    ReviewChanges: "Review Changes", Panes;
    ZoomOut: "Zoom Out or In", View;
    NewTask: "New Task", Tasks;
    QuickNote: "Quick Note", Tasks;
    // After New Task: a query of a name ranks a later tie lower.
    MoveTabToTask: "Move Tab to…", Tabs;
    NextNeedsYou: "Next Task", Tasks;
    Decisions: "Decisions", Tasks;
    WeekFocus: "This Week's Focus…", Tasks;
    // After Next Task: a query of its name ranks a later tie lower.
    NextSpace: "Next Tab Group", Tabs;
    PrevSpace: "Previous Tab Group", Tabs;
    NextChat: "Next in the Drawer's Rail", Tabs;
    PrevChat: "Previous in the Drawer's Rail", Tabs;
    HideSpace: "Hide", Tabs;
    GoHome: "Go to Home", Tabs;
    CapturePane: "Capture the Pane", Tasks;
    CommentAnywhere: "Comment on Any Window", Tasks;
    TalkFocus: "Type in the Conversation", Tasks;
    EditMessage: "Edit Message in Editor", Tasks;
    DrawerToggle: "Open or Collapse the Drawer", Tasks;
    DrawerWide: "Pull the Drawer Out or Back", Tasks;
    StopAgent: "Stop the Agent", Tasks;
    DialToggle: "Toggle Agent Dial", Tasks;
    SaveWorkbook: "Save Tab as Workspace", Workbook;
    AddTabToWorkbook: "Add Tab to Workspace…", Workbook;
    SaveAllWorkbook: "Save All Tabs as Workspace", Workbook;
    KeepWorkbook: "Keep Workspace", Workbook;
    AddToRepos: "Add Folder to Repos", Panes;
    StartFresh: "Start Fresh", App;
    Features: "Features…", App;
    MarkPane: "Mark Pane", Marks;
    MarkTab: "Mark Tab", Marks;
    MarkJump: "Go to Mark…", Marks;
    SidebarToggle: "Open or Collapse the Sidebar", View;
    SidebarPin: "Pin or Float the Sidebar", View;
    ListMode: "Drive the Bar with the Keyboard", View;
    SneakMode: "Label the Controls", View;
    VisualMode: "Select with the Keyboard", View;
    FillDisplay: "Fill the Whole Display", View;
    ShowKeys: "Keys", View;
    ResetKeyCounts: "Reset Key Counts", View;
    CalendarBack: "Previous Day in Calendar", View;
    CalendarForward: "Next Day in Calendar", View;
    CalendarToday: "Today in Calendar", View;
    PauseRoutines: "Pause or Resume Routines", View;
    Transcribe: "Start or Stop Transcribing", View;
    AgentMenu: "Agent Mode…", Panes;
    AgentOff: "Agent Mode: Off", Panes;
    AgentSee: "Agent Mode: See", Panes;
    AgentAct: "Agent Mode: See and Act", Panes;
    PauseTranscript: "Pause or Resume Transcribing", View;
    AxOverlay: "Accessibility Overlay", Developer;
    AxInspector: "Accessibility Inspector", Developer;
    InspectorFilter: "Filter the Accessibility Inspector", Developer;
    InspectorRefresh: "Read the Inspected App Again", Developer;
    CopyState: "Copy State as JSON", Developer;
    CitySpin: "Spin the City and Time Its Frames", Developer;
    TypingTime: "Time Typing in This Terminal", Developer;
    // Before the Developer one: a tie of "Open Settings" goes to the earlier.
    EditSettings: "Open Settings", App;
    OpenSettings: "Open the Settings File", Developer;
    OpenFolder: "Open the ottospace Folder", Developer;
    BringBack: "Bring All Windows Back", Developer;
    About: "About ottospace", App;
    Hide: "Hide ottospace", App;
    Quit: "Quit ottospace", App;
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
    /// The commands of features that are off, or retired by one on: not listed.
    #[serde(skip)]
    pub hidden: Vec<Command>,
    /// Go to (⌘P): places, then a file; a query starting `>` lists the commands. Never in the state.
    #[serde(skip)]
    pub goto: Option<GoTo>,
}

/// What the palette lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Commands,
    Tasks,
    Features,
    Places,
    Files,
}

/// A flag Features… lists, and whether it is on: choosing it turns it the other way.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeatureChoice {
    pub feature: Feature,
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
            (.., Some(goto)) if goto.drill.is_some() => View::Files,
            (.., Some(_)) if !self.query.text().starts_with('>') => View::Places,
            _ => View::Commands,
        }
    }

    /// The commands the query matches (in go-to, after its `>`); none while it lists anything else.
    pub fn matches(&self) -> Vec<Command> {
        if self.view() != View::Commands {
            return Vec::new();
        }
        let text = self.query.text();
        let query = if self.goto.is_some() { text.strip_prefix('>').unwrap_or(text) } else { text };
        rank(query).into_iter().filter(|command| !self.hidden.contains(command)).collect()
    }

    /// The flags the query matches, by id, title or description, best first, ties in their order.
    pub fn feature_matches(&self) -> Vec<&FeatureChoice> {
        let query = letters(self.query.text());
        let named = |c: &FeatureChoice| {
            let f = c.feature;
            score(&query, &format!("{} {} {}", f.name(), f.title(), f.description()))
        };
        let mut scored: Vec<(i64, &FeatureChoice)> =
            self.features.iter().flatten().filter_map(|choice| Some((named(choice)?, choice))).collect();
        scored.sort_by_key(|(score, _)| -score);
        scored.into_iter().map(|(_, choice)| choice).collect()
    }

    /// The tasks the query matches, best first, ties in their order; none while it lists commands.
    pub fn task_matches(&self) -> Vec<&TaskChoice> {
        let query = letters(self.query.text());
        let mut scored: Vec<(i64, &TaskChoice)> =
            self.tasks.iter().flatten().filter_map(|choice| Some((score(&query, &choice.title)?, choice))).collect();
        scored.sort_by_key(|(score, _)| -score);
        scored.into_iter().map(|(_, choice)| choice).collect()
    }

    /// How many rows it shows.
    pub fn count(&self) -> usize {
        match (self.view(), &self.goto) {
            (View::Tasks, _) => self.task_matches().len(),
            (View::Features, _) => self.feature_matches().len(),
            (View::Places, Some(goto)) => goto.place_matches(self.query.text()).len(),
            (View::Files, Some(goto)) => goto.rows.len(),
            _ => self.matches().len(),
        }
    }
}

/// The commands `query` matches, best first: its letters in order, ignoring case, in the
/// command's name, else in its group and name ("dev" finds every Developer command). Nothing
/// typed: all of them, in `ALL`'s order. Ties keep that order.
pub fn rank(query: &str) -> Vec<Command> {
    let query = letters(query);
    let mut scored: Vec<(i64, usize, Command)> = ALL
        .iter()
        .enumerate()
        .filter_map(|(at, &command)| {
            let named = score(&query, command.name());
            // Behind every match of the name alone.
            let grouped =
                || score(&query, &format!("{} {}", command.group().label(), command.name())).map(|s| s - 1000);
            named.or_else(grouped).map(|score| (score, at, command))
        })
        .collect();
    scored.sort_by_key(|(score, at, _)| (-score, *at));
    scored.into_iter().map(|(.., command)| command).collect()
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
        assert_eq!(names("quit")[0], "Quit ottospace");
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
