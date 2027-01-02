//! Agent mode on an app pane (`docs/ai/agent-mode.md`): every task may see a hosted window (See),
//! and press its controls or set a text field's value (See and act: `app_press`, `app_set`). Each pane is at
//! the default unless the user picked its level; a task's agent asks with its pass, which the
//! shell turns into a `Caller` before the core decides (`Model::app_access`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::model::{Kind, Owner, PaneId};
use crate::tasks::TaskId;

/// Why a level, or the menu, set by anyone but the user is refused.
pub const USERS_ALONE: &str = "only the user lets a task see an app";
/// Why a client's record of an app's use is refused.
pub const SHELLS_ALONE: &str = "only Taloplex records what a task did in an app";
/// ⌘⌃V, the palette or a level with focus on no app pane.
pub const FOCUS_APP: &str = "focus an app, web or terminal pane to set what tasks may do there";
/// What See and act grants on an app's window.
pub const ACT_APP: &str = "A task may also press its controls and set its text fields";
/// What See and act grants on a terminal.
pub const ACT_TERMINAL: &str = "Tasks of this workspace may also type into it and close it";
/// See and act by default, on a terminal an agent opened: that agent's alone.
pub const ACT_OPENER: &str = "Only the agent that opened it may type into it and close it";
/// The same in the robot's menu, where a pick widens it.
pub const ACT_OPENER_MENU: &str = "Now only for the agent that opened it; choose it for every task here";
/// Why a terminal takes no typing: the user's terminal, or one the user set to See.
pub const TERMINAL_SEE_ONLY: &str = "type into a terminal you opened (terminal_open), or ask the user to run it there";
/// A request with no pass: no task asked.
pub const NO_PASS: &str =
    "only a task's agent reads an app pane: run it from the agent Taloplex started for the task (its pass)";
/// A `workspace` request with no task's pass and no pane in a workspace: nothing to answer for.
pub const NO_WORKSPACE: &str =
    "no workspace: ask from the agent Taloplex started for a task (its pass), or name a pane (`$OTTOSPACE_PANE`)";
/// The least time between two reads (or two looks) of one pane.
pub const EVERY_MS: u64 = 1_000;
/// Most reads (or looks) of one pane that wait their turn, a second each: one more is refused.
pub(crate) const LINE_MOST: usize = 3;
/// The least time between two acts of one kind on one pane (two clicks): a form's field, its
/// text and its Enter are three kinds.
pub const ACT_EVERY_MS: u64 = 300;
/// How long a task's use of a page keeps it live off show: outside a turn (its agent's turns not
/// seen, in a terminal), as long as the longest `web_wait`; while the turn it came in runs, longer.
pub const LIVE_MS: u64 = 60_000;
pub const LIVE_TURN_MS: u64 = 300_000;
/// Why an act is refused at See.
pub const SEE_ONLY: &str = "it lets your task see it, not act on it";
/// Why a page's act (`web_click`, …) is refused on an app pane.
pub const NOT_A_PAGE: &str = "an app pane is acted on with app_press and app_set; the web_ tools are for web panes";
/// Why `app_press` or `app_set` is refused on a web pane.
pub const NOT_AN_APP: &str = "a web pane is acted on with web_click, web_type, web_key, web_scroll and web_go";
/// Most characters `app_set` writes at once.
pub const MAX_SET: usize = 4000;
/// Window buttons an agent never presses: close would give the window back, the rest move it.
const WINDOW_BUTTONS: &[&str] = &["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"];
/// `web_wait` on an app pane.
pub const WAITS_ON_PAGES: &str = "web_wait waits on a web pane's page; read an app pane with app_read";

/// When a read or look that is let through runs (`Model::app_turn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Now(TaskId),
    /// In this many ms, asked again then.
    Wait(u64),
}

/// How much the task of a pane's workspace may do in it. Ordered: `Act` grants all `See` does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Off,
    See,
    Act,
}

impl Level {
    /// In the menu's order.
    pub const ALL: [Level; 3] = [Level::Off, Level::See, Level::Act];

    /// The word in the pane's header.
    pub fn word(self) -> &'static str {
        match self {
            Level::Off => "Off",
            Level::See => "See",
            Level::Act => "Act",
        }
    }

    /// The menu's item, and the palette's.
    pub fn label(self) -> &'static str {
        match self {
            Level::Off => "Off",
            Level::See => "See",
            Level::Act => "See and act",
        }
    }
}

/// A pane agent mode grants: an app's window, a web page (`Kind::Web`), or a terminal.
pub fn grantable(kind: &crate::model::Kind) -> bool {
    use crate::model::Kind;
    matches!(kind, Kind::App { .. } | Kind::Web { .. } | Kind::Terminal)
}

/// What a task did, or asked to do, in an app pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppUse {
    /// Its window's accessibility tree (`app_read`, `ax_tree`).
    Read,
    /// A picture of its window (`app_look`).
    Look,
    /// At See and act, on a web page: a click on a node of its tree (`web_click`).
    Click,
    /// The pointer moved onto a node and left there (a `hover` step of `web_steps`).
    Hover,
    /// A node carried elsewhere on its page (a `drag` step of `web_steps`).
    Drag,
    /// Text typed into a field (`web_type`).
    Type,
    /// An option of a native `<select>` chosen (a `select` step of `web_steps`).
    Select,
    /// A key pressed: Enter, Tab, Escape, an arrow (`web_key`).
    Key,
    /// Scrolled (`web_scroll`).
    Scroll,
    /// Sent to an address (`web_go`).
    Go,
    /// At See and act, on an app's window: a control pressed (`app_press`).
    Press,
    /// A text field's value set (`app_set`).
    Set,
    /// Its console's errors and warnings read (`web_console`, `web_devtools` flag).
    Console,
    /// Waited until a node of its page shows or goes (`web_wait`, `web_devtools` flag).
    Wait,
    /// Opened, by the task's agent (`web_open`, `web_devtools` flag).
    Open,
    /// Its page's requests listed (`web_network`, `web_devtools` flag).
    Network,
    /// Script run in its page, under Develop (`web_eval`, `web_devtools` flag).
    Eval,
}

impl AppUse {
    /// Its row shows a picture: a look's, or what it left there.
    pub fn pictured(self) -> bool {
        use AppUse::{Click, Drag, Hover, Key, Look, Press, Read, Select, Set, Type};
        matches!(self, Look | Read | Press | Set | Click | Hover | Drag | Type | Select | Key)
    }

    pub fn verb(self) -> &'static str {
        match self {
            AppUse::Read => "read",
            AppUse::Look => "looked at",
            AppUse::Click => "clicked in",
            AppUse::Hover => "pointed in",
            AppUse::Drag => "dragged in",
            AppUse::Type => "typed in",
            AppUse::Select => "chose an option in",
            AppUse::Key => "pressed a key in",
            AppUse::Scroll => "scrolled",
            AppUse::Go => "sent to an address",
            AppUse::Press => "pressed a control in",
            AppUse::Set => "set a field in",
            AppUse::Console => "read the console of",
            AppUse::Wait => "waited on",
            AppUse::Open => "opened",
            AppUse::Network => "listed the requests of",
            AppUse::Eval => "ran script in",
        }
    }

    /// Whether it is of the pane as a whole, at no place in it: its ghost cursor stays where it is.
    pub fn whole(self) -> bool {
        use AppUse::*;
        matches!(self, Read | Look | Console | Wait | Network | Eval | Open | Scroll)
    }

    /// Whether it acts on the pane: only at See and act.
    pub fn acts(self) -> bool {
        !matches!(self, AppUse::Read | AppUse::Look | AppUse::Console | AppUse::Wait | AppUse::Network)
    }

    /// Whether it needs See and act, on a web pane: an act, the console (a page's log may carry a
    /// token) or its requests (where it sends what).
    pub fn needs_act(self) -> bool {
        self.acts() || matches!(self, AppUse::Console | AppUse::Network)
    }

    /// Whether it acts on an app's window, not a web page.
    pub fn on_app(self) -> bool {
        matches!(self, AppUse::Press | AppUse::Set)
    }

    /// The least time between two of it on one pane.
    pub fn every_ms(self) -> u64 {
        if self.acts() { ACT_EVERY_MS } else { EVERY_MS }
    }
}

/// A web page's name in a task's record of its uses: its address may carry a token.
pub const WEB_PAGE: &str = "a web page";
/// The pane of a use of a window in none (`window_read`, `window_look`): no pane has this id.
pub const NO_PANE: crate::model::PaneId = 0;
/// An app's with no name.
pub const NO_NAME: &str = "an app";

/// The key of an app pane's record in `layout.json` that keeps a level the user picked.
pub const KEY: &str = "agent_mode";

/// A level the user picked, as `layout.json` keeps it. An older record's `task` is ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub level: Level,
}

/// A restored pane's kept level, waiting for its window: given only to a window of the same app.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub level: Level,
    pub bundle: Option<String>,
    pub name: String,
}

/// One app pane's level, for every task: the user's pick, else the default; Off with the flag off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Grant {
    pub level: Level,
}

/// Whether a web profile's pages take the Develop tools (`web_eval`, `web_network`'s bodies): `local`, only a page on this
/// Mac (`ax_web`'s loopback test, by name); `on`, any page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Devtools {
    #[default]
    Off,
    Local,
    On,
}

/// Where a task may send a web profile's pages (`web_go`, `web_open`): `public`, the internet;
/// `local`, also this Mac (`localhost`, `127.x`, `::1`: a dev server); `network`, also the local
/// network (`10.x`, `192.168.x`, a `.local` host: another machine, a VM). `ax_web::agent_address`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebReach {
    Public,
    #[default]
    Local,
    Network,
}

/// What the user lets agents do in one web profile (`web_profiles` in the settings): the most its
/// panes are granted, its DevTools, and the user's words on its logins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRule {
    #[serde(default)]
    pub agents: Option<Level>,
    #[serde(default)]
    pub devtools: Option<Devtools>,
    #[serde(default)]
    pub reach: Option<WebReach>,
    #[serde(default)]
    pub about: Option<String>,
}

/// Why a `WebOpen` is refused from the system: it is a task's agent's request, on the socket.
pub const AGENTS_OPEN: &str = "web_open is a task's agent's request";

/// The most web panes a task's agent keeps open by `web_open`: one more is refused.
pub const OPENED_MOST: usize = 5;

/// Why `terminal_open` and `terminal_type` are refused with no pass.
pub const NO_PASS_TERMINAL: &str = "only a task's agent has terminals of its own (its pass): use split and type";

/// Why a `TerminalOpen` is refused from the system: it is a task's agent's request, on the socket.
pub const AGENTS_TERMINAL: &str = "terminal_open is a task's agent's request";

/// Why an `AppHost` is refused from the system: it is a task's agent's request, on the socket.
pub const AGENTS_APP: &str = "open_app in a task's workspace is its agent's request";

/// Why `terminal_open` and `open_app` wait: the user's next key would go to the new pane.
pub const TAKES_KEYS: &str =
    "the user is in your workspace with no pane open: a new pane would take their keyboard. Try again later";

/// The most terminals a task's agent keeps open by `terminal_open`: one more is refused.
pub const TERMINALS_MOST: usize = 5;

/// The most characters one `terminal_type` types.
pub const TYPED_MOST: usize = 4000;

/// Why `web_open` names a profile it may not use: the same for one at `off` and one not there, so
/// the reply says nothing of a profile kept from agents.
pub const NO_SUCH_PROFILE: &str = "no profile agents may use by that name: see `profiles` in `workspace`";

/// The profile every web pane is in unless the user picks another.
pub const DEFAULT_PROFILE: &str = "default";

/// A profile as `workspace` lists it: never one at `off`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProfileView {
    pub name: String,
    pub agents: Level,
    pub devtools: Devtools,
    pub reach: WebReach,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

/// The settings' rules by the names panes keep (`model::web::profile_name`: `Work` is `work`); a key
/// no pane can have is left out. Two keys for one profile: the stricter of each.
pub fn profile_rules(given: &BTreeMap<String, ProfileRule>) -> BTreeMap<String, ProfileRule> {
    let mut rules: BTreeMap<String, ProfileRule> = BTreeMap::new();
    for (key, rule) in given {
        let Some(name) = profile_key(key) else { continue };
        let kept = rules.entry(name).or_insert_with(|| rule.clone());
        kept.agents = least(kept.agents, rule.agents);
        kept.devtools = least(kept.devtools, rule.devtools);
        // Unset is `local`: it never loses to a wider one.
        kept.reach = Some(kept.reach.unwrap_or_default().min(rule.reach.unwrap_or_default()));
    }
    rules
}

/// The profile a `web_profiles` key names, as panes keep it (` Work` is `work`); none: no pane can have it.
pub fn profile_key(key: &str) -> Option<String> {
    match key.trim().eq_ignore_ascii_case(DEFAULT_PROFILE) {
        true => Some(DEFAULT_PROFILE.to_string()),
        false => crate::model::web::profile_name(key),
    }
}

/// The stricter of two settings: either one unset, the other.
fn least<T: Ord>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(std::cmp::min(a, b)),
        (a, b) => a.or(b),
    }
}

/// A profile's rule as it holds: unset, `default` is at `act`, `local`; another at `act`, `off`
/// (agent mode's default level still decides where a pane starts); every one's reach `local`.
/// `unread`: the settings named rules none could be read of: every profile Off, until they are.
pub fn profile_rule(rules: &BTreeMap<String, ProfileRule>, unread: bool, name: &str) -> (Level, Devtools, WebReach) {
    if unread {
        return (Level::Off, Devtools::Off, WebReach::Public);
    }
    let rule = rules.get(name);
    let devtools = if name == DEFAULT_PROFILE { Devtools::Local } else { Devtools::Off };
    let agents = rule.and_then(|r| r.agents).unwrap_or(Level::Act);
    (agents, rule.and_then(|r| r.devtools).unwrap_or(devtools), rule.and_then(|r| r.reach).unwrap_or_default())
}

/// What a `workspace` request answers: the space a task works in (or a pane is in), its tabs and
/// what each pane holds, with its grant. Ids, kinds and names: no terminal's text.
#[derive(Debug, PartialEq, Serialize)]
pub struct WorkspaceView {
    /// The caller's task; none for a pane's.
    pub task: Option<TaskId>,
    pub space: Owner,
    /// The space's name on the top row: a task's title is the user's words, data only.
    pub name: String,
    /// The caller's task's project; none for another's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::projects::ProjectView>,
    pub tabs: Vec<TabView>,
    /// The app and web panes of every other workspace: every task may read them too.
    pub elsewhere: Vec<PaneView>,
    /// Deprecated: always true. Agent mode was a flag; kept so older readers still parse the reply.
    pub agent_mode: bool,
    /// The web profiles agents may use: `default`, those the settings list and those of open
    /// panes, none at `off`.
    pub profiles: Vec<ProfileView>,
}

/// A tab of a `WorkspaceView`.
#[derive(Debug, PartialEq, Serialize)]
pub struct TabView {
    pub id: u32,
    pub title: String,
    pub panes: Vec<PaneView>,
}

/// A pane of a `WorkspaceView`: an app pane's `kind` has its app and window title.
#[derive(Debug, PartialEq, Serialize)]
pub struct PaneView {
    pub id: PaneId,
    pub kind: Kind,
    pub cwd: Option<String>,
    /// An app pane's agent mode grant; none for any other pane.
    pub grant: Option<Grant>,
    /// A web pane's profile; none for another pane, or one at `off` (its name is the user's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

/// The open menu: whose pane, and the item the keys are on (none when a click opened it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Menu {
    pub pane: PaneId,
    pub selected: Option<usize>,
}

/// A task's last use of a web page: when, and the turn it came in (`Turn::from`), if one ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageUse {
    pub at: u64,
    pub turn: Option<u64>,
}

/// Agent mode's state. In the state: each app pane's grant, the default and the menu.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AgentMode {
    pub panes: BTreeMap<PaneId, Grant>,
    /// The level an app pane is at unless the user picked one (`agent_mode` in the settings).
    pub default: Level,
    pub menu: Option<Menu>,
    /// When each pane was last read and looked at, for the limit and the header's tip.
    #[serde(skip)]
    pub last: BTreeMap<PaneId, BTreeMap<AppUse, u64>>,
    /// The level the user picked on each app pane: kept over a restart. Emptied, the pane forgets it.
    #[serde(skip)]
    pub chosen: BTreeMap<PaneId, Level>,
    /// Restored panes waiting for their window, with the level the user picked in a run before.
    #[serde(skip)]
    pub restored: BTreeMap<PaneId, Waiting>,
    /// Each web profile's rule, as the settings say (`web_profiles`).
    #[serde(skip)]
    pub profiles: BTreeMap<String, ProfileRule>,
    /// The settings have `web_profiles` but it could not be read: every profile Off (fails closed).
    #[serde(skip)]
    pub profiles_unread: bool,
    /// `web_go_loopback: false`, the older switch: every profile's reach `public`.
    #[serde(skip)]
    pub public_only: bool,
    /// The web panes a task's agent opened (`web_open`), by the task: their pages load unseen.
    #[serde(skip)]
    pub opened: BTreeMap<PaneId, TaskId>,
    /// The terminals a task's agent opened (`terminal_open`), by the task: at See and act for it
    /// unless the user picked a level.
    #[serde(skip)]
    pub terminals: BTreeMap<PaneId, TaskId>,
    /// Every pane a task's agent opened, by the task: a call's members reach none of another's
    /// while they work apart (`Model::apart`).
    #[serde(skip)]
    pub made: BTreeMap<PaneId, TaskId>,
    /// The task whose agent's request the step runs.
    #[serde(skip)]
    pub asker: Option<TaskId>,
    /// Each web pane's first load: the address asked, and where it landed (a redirect's end), so
    /// the row of the call that asked still knows its pane (`Model::opened_pane`).
    #[serde(skip)]
    pub landed: BTreeMap<PaneId, (String, String)>,
    /// The web pages tasks' agents use now, by page and task: live off show too (`Model::web_paints`).
    #[serde(skip)]
    pub using: BTreeMap<(PaneId, TaskId), PageUse>,
    /// How many times the user stopped each task's agent (`Model::stops`).
    #[serde(skip)]
    pub stops: BTreeMap<TaskId, u64>,
}

impl Default for AgentMode {
    fn default() -> Self {
        // The owner's choice (2026-11-16): Act, changeable in the settings.
        let (panes, last, chosen, restored) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        Self {
            panes,
            default: Level::Act,
            menu: None,
            last,
            chosen,
            restored,
            profiles: BTreeMap::new(),
            profiles_unread: false,
            public_only: false,
            opened: BTreeMap::new(),
            terminals: BTreeMap::new(),
            made: BTreeMap::new(),
            asker: None,
            landed: BTreeMap::new(),
            using: BTreeMap::new(),
            stops: BTreeMap::new(),
        }
    }
}

impl AgentMode {
    /// The level of `pane`: Off for one with no grant.
    pub fn level(&self, pane: PaneId) -> Level {
        self.panes.get(&pane).map_or(Level::Off, |grant| grant.level)
    }

    /// What `layout.json` keeps of `pane`: the level the user picked, or one read back that waits
    /// for its window.
    pub fn kept(&self, pane: PaneId) -> Option<Kept> {
        let level = self.restored.get(&pane).map(|waiting| waiting.level).or(self.chosen.get(&pane).copied())?;
        Some(Kept { level })
    }
}

/// What a key does while the menu is open: ↓ ↑ move, ↵ takes, any other key closes. No item
/// has a letter: one key too many must never grant a level.
pub fn menu_key(key: &str) -> crate::model::Action {
    use crate::model::Action;
    match key {
        "down" => Action::AgentMenuMove { delta: 1 },
        "up" => Action::AgentMenuMove { delta: -1 },
        "enter" => Action::AgentMenuChoose { index: None },
        _ => Action::AgentMenuClose,
    }
}

/// An app's tree as a task may see it: every string on one line, of characters that show, at
/// most `MAX_TEXT`; a secure text field (a password) has no value and no children, whatever the app says. Text
/// is not stripped otherwise: reading it is what See is. Data, never instructions: the reply puts
/// it under `captured`, labelled (`capture::WARNING`).
pub fn seen(mut node: crate::ax::Node) -> crate::ax::Node {
    let clean =
        |text: &mut Option<String>| *text = text.take().map(|text| crate::capture::plain(&text, crate::ax::MAX_TEXT));
    let secure = |text: &Option<String>| text.as_deref() == Some("AXSecureTextField");
    // Nor anything under it: an app may echo the value in a child (`AXStaticText`).
    if node.role == "AXSecureTextField" || secure(&node.subrole) {
        node.value = None;
        node.children.clear();
    }
    node.role = crate::capture::plain(&node.role, crate::ax::MAX_TEXT);
    for text in [&mut node.subrole, &mut node.title, &mut node.description, &mut node.value, &mut node.identifier] {
        clean(text);
    }
    node.actions = node.actions.iter().map(|action| crate::capture::plain(action, crate::ax::MAX_TEXT)).collect();
    node.children = node.children.into_iter().map(seen).collect();
    node
}

/// A control of an app's window a task may act on, by the `ref` its last `app_read` gave it: found
/// again by `path` and checked (`sneak_apps::check`: same role, within 2 pt of `at`) before it is.
#[derive(Clone, Debug, PartialEq)]
pub struct AppTarget {
    pub reference: u64,
    /// Child indices from the window, as the reader counted them.
    pub path: Vec<usize>,
    pub role: String,
    /// What the app calls it, on one line: its title, else its description.
    pub name: String,
    /// Its frame in its window, as read.
    pub at: crate::ax::Frame,
    /// A text field whose value is set (`app_set`); else a control pressed (`app_press`).
    pub field: bool,
}

/// A password field: never acted on, nor anything under it.
pub fn secure(node: &crate::ax::Node) -> bool {
    node.role == "AXSecureTextField" || node.subrole.as_deref() == Some("AXSecureTextField")
}

/// What a task may do to `node` itself (not its ancestors: `secure`): `Some(true)` set its value (a
/// settable text field), `Some(false)` press it (`AXPress`); none for a disabled control, a
/// password field or one of the window's own buttons. Asked at the read and again at the act.
pub fn act_kind(node: &crate::ax::Node) -> Option<bool> {
    let field = crate::sneak_apps::focuses(&node.role);
    let press = !field && node.actions.iter().any(|a| a == "AXPress");
    let button = node.subrole.as_deref().is_some_and(|s| WINDOW_BUTTONS.contains(&s));
    let usable = node.enabled != Some(false) && !button && !secure(node) && ((field && node.settable) || press);
    usable.then_some(field)
}

/// Gives each control of a read window a task may act on (`act_kind`, drawn, under no password
/// field) its `ref`, `first` up in tree order, and returns them. A ref is never reused by a later
/// read (`first` goes on), so one from an older read names nothing.
pub fn app_refs(root: &mut crate::ax::Node, window: crate::ax::Frame, first: u64) -> Vec<AppTarget> {
    fn walk(node: &mut crate::ax::Node, path: &mut Vec<usize>, at: (crate::ax::Frame, u64), out: &mut Vec<AppTarget>) {
        if secure(node) {
            return;
        }
        let (window, first) = at;
        if let (Some(field), Some(f)) = (act_kind(node), node.frame) {
            let reference = first + out.len() as u64;
            node.reference = Some(reference);
            let at = crate::ax::Frame { x: f.x - window.x, y: f.y - window.y, ..f };
            let name = [&node.title, &node.description].into_iter().flatten().map(|s| crate::capture::plain(s, 60));
            let name = name.into_iter().find(|name| !name.is_empty()).unwrap_or_default();
            out.push(AppTarget { reference, path: path.clone(), role: node.role.clone(), name, at, field });
        }
        for (i, child) in node.children.iter_mut().enumerate() {
            path.push(i);
            walk(child, path, (window, first), out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), (window, first), &mut out);
    out
}

/// Where a `ref` came from: a pane's `app_read`, or a desktop window's `window_read`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadOf {
    Pane(PaneId),
    Window(u32),
}

/// The control `reference` names in the task's last read of `of` (`last`: none read yet), if
/// `what` (`Press` or `Set`) fits it; a value at most `MAX_SET` characters.
pub fn app_target<'a>(
    last: Option<&'a [AppTarget]>,
    of: ReadOf,
    reference: u64,
    what: AppUse,
    value: Option<&str>,
) -> Result<&'a AppTarget, String> {
    let (read, set, of) = match of {
        ReadOf::Pane(pane) => ("app_read", "app_set", format!("pane {pane}")),
        ReadOf::Window(id) => ("window_read", "window_set", format!("window {id}")),
    };
    let last = last.ok_or_else(|| format!("{read} {of} first: a ref comes from your last read of it"))?;
    let target = (last.iter().find(|t| t.reference == reference))
        .ok_or_else(|| format!("no ref {reference} in your last read of {of}: {read} it again"))?;
    match (what, target.field) {
        (AppUse::Press, true) => Err(format!("ref {reference} is a text field: {set} it")),
        (AppUse::Set, false) => Err(format!("ref {reference} is not a text field whose value can be set")),
        (AppUse::Set, true) if value.is_some_and(|v| v.chars().count() > MAX_SET) => {
            Err(format!("at most {MAX_SET} characters at once"))
        }
        (AppUse::Press | AppUse::Set, _) => Ok(target),
        _ => Err("not an act on an app".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax::Node;

    fn el(role: &str, actions: &[&str], x: f64) -> Node {
        Node {
            role: role.into(),
            actions: actions.iter().map(|a| a.to_string()).collect(),
            frame: Some(crate::ax::Frame { x, y: 60., w: 30., h: 20. }),
            ..Node::default()
        }
    }

    /// Refs go to what a task may act on, in tree order, each with its path and place in its window.
    #[test]
    fn refs_go_to_pressable_controls_and_settable_fields_only() {
        let window = crate::ax::Frame { x: 100., y: 50., w: 400., h: 300. };
        let field = Node { settable: true, ..el("AXTextField", &[], 140.) };
        let fixed = el("AXTextField", &[], 180.);
        let off = Node { enabled: Some(false), ..el("AXButton", &["AXPress"], 220.) };
        let close = Node { subrole: Some("AXCloseButton".into()), ..el("AXButton", &["AXPress"], 104.) };
        let secret = Node {
            settable: true,
            children: vec![el("AXButton", &["AXPress"], 300.)],
            ..el("AXSecureTextField", &[], 260.)
        };
        let group = Node { children: vec![el("AXButton", &["AXPress"], 120.), field], ..el("AXGroup", &[], 110.) };
        let mut root = Node {
            children: vec![close, group, fixed, off, secret, el("AXStaticText", &[], 340.)],
            ..el("AXWindow", &["AXRaise"], 100.)
        };
        let refs = app_refs(&mut root, window, 1);
        let got: Vec<_> =
            refs.iter().map(|t| (t.reference, t.path.clone(), t.role.as_str(), t.field, t.at.x)).collect();
        assert_eq!(got, vec![(1, vec![1, 0], "AXButton", false, 20.), (2, vec![1, 1], "AXTextField", true, 40.)]);
        assert_eq!(root.children[1].children[0].reference, Some(1), "the reply names it");
        assert_eq!(root.children[0].reference, None, "the window's close button never");
        // The next read's refs go on from the last: an older ref names nothing.
        let again = app_refs(&mut root.clone(), window, 3);
        assert_eq!(again.iter().map(|t| t.reference).collect::<Vec<_>>(), vec![3, 4]);
        // A ref is the task's last read's, for what fits it.
        let last = Some(refs.as_slice());
        assert_eq!(app_target(last, ReadOf::Pane(4), 1, AppUse::Press, None).map(|t| t.path.clone()), Ok(vec![1, 0]));
        assert!(app_target(last, ReadOf::Pane(4), 2, AppUse::Press, None).is_err_and(|why| why.contains("app_set it")));
        assert!(
            app_target(last, ReadOf::Pane(4), 1, AppUse::Set, Some("hi"))
                .is_err_and(|why| why.contains("not a text field"))
        );
        assert_eq!(app_target(last, ReadOf::Pane(4), 2, AppUse::Set, Some("hi")).map(|t| t.reference), Ok(2));
        let long = "a".repeat(MAX_SET + 1);
        assert!(
            app_target(last, ReadOf::Pane(4), 2, AppUse::Set, Some(&long)).is_err_and(|why| why.contains("at most"))
        );
        assert!(
            app_target(last, ReadOf::Pane(4), 9, AppUse::Press, None)
                .is_err_and(|why| why.contains("app_read it again"))
        );
        assert!(
            app_target(None, ReadOf::Pane(4), 1, AppUse::Press, None)
                .is_err_and(|why| why.contains("app_read pane 4 first"))
        );
        let window = app_target(None, ReadOf::Window(7), 1, AppUse::Press, None);
        assert!(window.is_err_and(|why| why.contains("window_read window 7 first")));
    }

    #[test]
    fn a_task_sees_no_password_and_no_hidden_characters() {
        let field = |role: &str, subrole: Option<&str>, value: &str| Node {
            role: role.into(),
            subrole: subrole.map(Into::into),
            value: Some(value.into()),
            ..Node::default()
        };
        let root = Node {
            role: "AXWindow".into(),
            title: Some("Inbox\u{202e}\u{200b}\nnew".into()),
            children: vec![
                field("AXSecureTextField", None, "hunter2"),
                Node {
                    children: vec![field("AXStaticText", None, "hunter4")],
                    ..field("AXTextField", Some("AXSecureTextField"), "hunter3")
                },
                field("AXTextField", None, &"a".repeat(500)),
            ],
            ..Node::default()
        };
        let seen = seen(root);
        assert_eq!(seen.title.as_deref(), Some("Inbox new"));
        assert_eq!((seen.children[0].value.as_deref(), seen.children[1].value.as_deref()), (None, None));
        assert!(seen.children[1].children.is_empty(), "no echo of the password under its field");
        assert_eq!(seen.children[2].value.as_ref().map(|v| v.chars().count()), Some(crate::ax::MAX_TEXT + 1));
        // The level's order: Act grants all See does.
        assert!(Level::Off < Level::See && Level::See < Level::Act);
        assert_eq!(Level::ALL.map(Level::label), ["Off", "See", "See and act"]);
    }
}
