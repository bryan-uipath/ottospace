//! A pane and a tab as they are kept on disk (`layout.json`, workbooks), and built again: a record says what to open,
//! never a window id or a pid, which do not survive a restart. And a name being typed (`MarkInput`).

use std::collections::BTreeMap;

use crate::viewer::Shows;
use serde::{Deserialize, Serialize};

use crate::layout::{Axis, MIN_SHARE, Node};
use crate::model::{Effect, Kind, Mode, Model, Owner, Pane, PaneId};
use crate::tasks::TaskId;
use crate::workbook::WorkbookId;

/// The longest name a workbook, a tab or a task may be given, in characters.
pub const MAX_NAME: usize = 40;

/// Why a socket client's request is refused while a name is typed.
pub const INPUT_ON: &str = "a name is being typed";

/// Keys of a record this build does not know. Kept, so a newer build's file loses nothing here.
pub type Extra = BTreeMap<String, serde_json::Value>;

/// What a recorded pane shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecordKind {
    Empty,
    Terminal,
    /// An app's window: the app by bundle id (else by name), the window by its title.
    App {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<String>,
        name: String,
        /// A hint: titles change. e.g. "general - Slack". A workbook keeps none.
        #[serde(default)]
        title: String,
        #[serde(flatten)]
        extra: Extra,
    },
    /// A file in a viewer, and the line on show (`Viewer::top`).
    File {
        path: String,
        #[serde(default)]
        top: u32,
        /// Markdown shown as its source, to type into, not drawn.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        source: bool,
    },
    /// An explorer of a checkout.
    Explorer {
        root: String,
    },
}

fn is_zero(id: &u32) -> bool {
    *id == 0
}

/// A pane as it is kept on disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaneRecord {
    /// The pane's id when it was recorded: what a tab's `layout` calls it. A new pane gets a new id.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u32,
    pub kind: RecordKind,
    /// A terminal's directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A tab as it is kept on disk: its split tree, whose leaves are the `id`s of `panes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabRecord {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<u32>,
    #[serde(default)]
    pub layout: Option<Node>,
    #[serde(default)]
    pub panes: Vec<PaneRecord>,
    /// The checkout the tab keeps of its own (`Tab::folder`): its city, where its terminals
    /// start. A file without it: none, as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Tabs in panes: each pane's tabs in order, by id; the one `layout` shows is on show, the
    /// others are in `panes` and no tree. An older build reads none and opens the shown alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<Vec<u32>>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A name, or a line, that has the keyboard.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MarkInput {
    /// A workbook's name is being typed, in a text field as any other (in JSON: its text). ↵ keeps it.
    Workbook { workbook: WorkbookId, text: crate::edit::Field },
    /// An open tab's name is being typed in the tab itself (`tab`: its id). The user's alone.
    Tab { tab: u32, text: crate::edit::Field },
    /// A task's name is being typed in its row (Rename on its menu). The user's alone.
    Task { task: crate::tasks::TaskId, text: crate::edit::Field },
    /// A new worktree's branch is being typed in the rows of the repository at `repo`, as a
    /// workbook's name is. The user's alone.
    Worktree { repo: String, text: crate::edit::Field },
    /// A new project's (or area's) name is being typed in the Projects section; or `set`: a key of the
    /// project at that path, in its row. The user's alone. Its text and path are never in the state, as a
    /// project's title.
    Project {
        area: bool,
        #[serde(skip)]
        set: Option<(String, crate::note_front::Key)>,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A new to-do is being typed in the Projects section. The user's alone; its words are never in the state.
    Todo {
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A web pane's address is being typed in its header (`model::web`). The user's alone. Its
    /// text is never in the state: an address may carry a token.
    Address {
        pane: PaneId,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A comment on viewer `pane`'s selection is being typed (`model::diff_comments`), `comment`'s
    /// if it writes one again. Its words are never in the state.
    Comment {
        pane: PaneId,
        comment: Option<u32>,
        /// It answers `comment`'s thread.
        reply: bool,
        /// Who will see it.
        to: crate::model::threads::Audience,
        /// The pull request picked, where that is one's; none: the one its lines are for.
        #[serde(skip)]
        pr: Option<u32>,
        /// Its field is the bigger one (⌃G).
        tall: bool,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A change to the app in pane `pane` is being typed in Design's line (`model::design`). The user's
    /// alone; its words are never in the state.
    Design {
        pane: PaneId,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A work packet for queue `station` is being typed in its card, on the city in `pane` (`factory_log`).
    /// The user's alone; its words are never in the state.
    Packet {
        pane: PaneId,
        #[serde(skip)]
        station: String,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// The user's own note for `routine`'s next run is being typed on its board, in viewer `pane`
    /// (`routine_board`). Theirs alone; its words are never in the state.
    Board {
        pane: PaneId,
        #[serde(skip)]
        routine: String,
        #[serde(skip)]
        text: crate::edit::Field,
    },
    /// A new app's, routine's or agent's name is being typed, over its box (`Model::compose_name`). The user's alone; its words are never
    /// in the state.
    Name {
        #[serde(skip)]
        text: crate::edit::Field,
    },
}

impl MarkInput {
    /// The text being typed.
    pub fn text(&self) -> &crate::edit::Field {
        match self {
            MarkInput::Workbook { text, .. }
            | MarkInput::Tab { text, .. }
            | MarkInput::Task { text, .. }
            | MarkInput::Worktree { text, .. }
            | MarkInput::Project { text, .. }
            | MarkInput::Address { text, .. }
            | MarkInput::Comment { text, .. }
            | MarkInput::Design { text, .. }
            | MarkInput::Packet { text, .. }
            | MarkInput::Board { text, .. }
            | MarkInput::Todo { text }
            | MarkInput::Name { text } => text,
        }
    }

    pub(crate) fn text_mut(&mut self) -> &mut crate::edit::Field {
        match self {
            MarkInput::Workbook { text, .. }
            | MarkInput::Tab { text, .. }
            | MarkInput::Task { text, .. }
            | MarkInput::Worktree { text, .. }
            | MarkInput::Project { text, .. }
            | MarkInput::Address { text, .. }
            | MarkInput::Comment { text, .. }
            | MarkInput::Design { text, .. }
            | MarkInput::Packet { text, .. }
            | MarkInput::Board { text, .. }
            | MarkInput::Todo { text }
            | MarkInput::Name { text } => text,
        }
    }
}

/// A pane of a rebuilt tab that could not be given what its record names. It is an
/// empty pane, and says why.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Unfilled {
    pub pane: PaneId,
    #[serde(skip)]
    pub record: PaneRecord,
    pub why: String,
}

/// A window of the app a record names, as the shell sees it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub id: u32,
    pub title: String,
    /// The app says it is its main window.
    pub main: bool,
    /// The pane that holds it already.
    pub pane: Option<PaneId>,
    /// A slot that waits selects it (`Model::slot_selects`): no other pane takes it.
    pub slot: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Put this window in a pane.
    Host(u32),
    /// Its window is in this pane already: go there.
    Focus(PaneId),
    None,
}

/// Which window a recorded app pane gets. Among the windows no pane holds: the one titled
/// `title`, else the only one, else the app's main one. A window in a pane is never taken for
/// another pane; with no free window, the pane that holds the titled one (else the only one).
pub fn pick_window(title: &str, windows: &[Window]) -> Pick {
    fn titled<'a>(list: &[&'a Window], title: &str) -> Option<&'a Window> {
        list.iter().find(|w| !title.is_empty() && w.title == title).copied()
    }
    fn only<'a>(list: &[&'a Window]) -> Option<&'a Window> {
        if list.len() == 1 { list.first().copied() } else { None }
    }
    let free: Vec<&Window> = windows.iter().filter(|w| w.pane.is_none() && !w.slot).collect();
    let held: Vec<&Window> = windows.iter().filter(|w| w.pane.is_some()).collect();
    if let Some(window) = titled(&free, title).or(only(&free)).or(free.iter().find(|w| w.main).copied()) {
        return Pick::Host(window.id);
    }
    match titled(&held, title).or(only(&held)).and_then(|w| w.pane) {
        Some(pane) => Pick::Focus(pane),
        None => Pick::None,
    }
}

/// How long a started app's windows must stay the same in number before one is picked: an app
/// that brings its own windows back opens them one by one.
pub const SETTLE_MS: u64 = 1_500;

/// True once a started app's windows have settled: it has one, and their number last changed
/// at least `SETTLE_MS` ago.
pub fn settled(windows: usize, unchanged_ms: u64) -> bool {
    windows > 0 && unchanged_ms >= SETTLE_MS
}

/// True if two app identities name one app: by bundle id when both have one, else by name.
pub fn same_app(a: (Option<&str>, &str), b: (Option<&str>, &str)) -> bool {
    match (a.0, b.0) {
        (Some(a), Some(b)) => a == b,
        _ => a.1 == b.1,
    }
}

/// Why a wanted app's window stays out of its pane when no window of the app is on screen, or
/// `None` to start it with `open` (which, for a running app, asks it for a window). `running`:
/// its process runs (its window minimised, on another Space or closed, as Spotify's often is).
pub fn without_window(name: &str, running: bool, launch: bool) -> Option<String> {
    match (running, launch) {
        (_, true) => None,
        (true, false) => Some(format!("{name} is running with no window on this Space")),
        (false, false) => Some(format!("{name} is not running")),
    }
}

/// A name as it is kept: one line, trimmed, at most `MAX_NAME` characters.
pub(crate) fn clean(name: &str) -> String {
    let line: String = name.chars().filter(|c| !c.is_control()).collect();
    line.trim().chars().take(MAX_NAME).collect::<String>().trim_end().to_string()
}

/// `name` cleaned (`unnamed` if nothing is left), or `name 2`, `name 3`: the first not `taken`.
pub(crate) fn unique_name(name: &str, unnamed: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = Some(clean(name)).filter(|name| !name.is_empty()).unwrap_or_else(|| unnamed.into());
    // The number fits too: a name of `MAX_NAME` characters gives up its last two for " 2".
    let numbered = (2..).map(|n: u32| {
        let number = format!(" {n}");
        let kept: String = name.chars().take(MAX_NAME.saturating_sub(number.len())).collect();
        format!("{}{number}", kept.trim_end())
    });
    std::iter::once(name.clone()).chain(numbered).find(|name| !taken(name)).unwrap_or(name)
}

/// A title as a record keeps it: one line of at most `most` characters. A window's title may
/// be any length and hold line breaks; `layout.json` takes neither (`PaneRecord::unsound`).
pub(crate) fn kept_title(title: &str, most: usize) -> String {
    title.chars().filter(|c| !c.is_control()).take(most).collect()
}

/// The last part of a path, e.g. "notes" for "/Users/me/notes".
pub(crate) fn directory_name(path: &str) -> Option<&str> {
    path.trim_end_matches('/').rsplit('/').next().filter(|name| !name.is_empty())
}

/// The most splits on one path from a tab's root: `serde_json` reads 128 levels at most.
const MAX_DEPTH: usize = 48;

/// The splits on the longest path from `tree` to a leaf.
fn depth(tree: &Node) -> usize {
    match tree {
        Node::Leaf(_) => 0,
        Node::Split { a, b, .. } => 1 + depth(a).max(depth(b)),
    }
}

/// Text from the file that is short enough and one line: it is drawn, and looked up on disk.
pub(crate) fn plain(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

impl PaneRecord {
    /// The agent mode level the user picked for it, if one is kept.
    pub(crate) fn kept_level(&self) -> Option<crate::agent_mode::Level> {
        let kept = self.extra.get(crate::agent_mode::KEY)?;
        serde_json::from_value::<crate::agent_mode::Kept>(kept.clone()).ok().map(|kept| kept.level)
    }

    /// That web page's profile (`web_profile`), a name `model::web::profile_name` takes.
    pub(crate) fn web_profile(&self) -> Option<String> {
        self.extra.get("web_profile")?.as_str().and_then(crate::model::web::profile_name)
    }

    /// An empty pane's web page, if it was one (`web`, a web address or a local file's only).
    pub(crate) fn web(&self) -> Option<String> {
        let url = self.extra.get("web")?.as_str()?;
        crate::model::web::page_url(url).filter(|_| self.kind == RecordKind::Empty)
    }

    /// What is wrong with a record read from disk, if anything.
    pub(crate) fn unsound(&self) -> Option<&'static str> {
        match &self.cwd {
            Some(cwd) if !cwd.starts_with('/') => return Some("its directory is not an absolute path"),
            Some(cwd) if !plain(cwd, 1024) => return Some("its directory is too long or not one line"),
            _ => {}
        }
        match &self.kind {
            RecordKind::App { name, .. } if name.is_empty() => Some("its app has no name"),
            RecordKind::App { bundle, name, title, .. } => {
                let fine = plain(name, 256) && plain(title, 512) && bundle.as_deref().is_none_or(|b| plain(b, 256));
                (!fine).then_some("its app or title is too long or not one line")
            }
            RecordKind::File { path, .. } if !crate::viewer::sound(path) => Some("its file is not an absolute path"),
            RecordKind::Explorer { root } if !crate::viewer::sound(root) => Some("its folder is not an absolute path"),
            _ => None,
        }
    }
}

impl TabRecord {
    /// The recorded panes the layout shows, in reading order.
    pub fn shown(&self) -> Vec<&PaneRecord> {
        let leaves = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        leaves.iter().filter_map(|id| self.panes.iter().find(|pane| pane.id == *id)).collect()
    }

    /// Its stacks that hold together, each with its shown id: two or more listed panes, one of
    /// them shown, none in another stack. Others are left out (a file edited by hand).
    pub fn stacked(&self) -> Vec<(Vec<u32>, u32)> {
        let leaves = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        let listed = |id: &u32| self.panes.iter().filter(|pane| pane.id == *id).count() == 1;
        // An id in two stacks: neither is its.
        let shared = |id: &u32| self.stacks.iter().filter(|tabs| tabs.contains(id)).count() > 1;
        let mut stacks = Vec::new();
        for tabs in &self.stacks {
            let shown: Vec<u32> = tabs.iter().copied().filter(|id| leaves.contains(id)).collect();
            let mut unique = tabs.clone();
            unique.sort_unstable();
            unique.dedup();
            let fits = tabs.len() >= 2 && unique.len() == tabs.len() && tabs.iter().all(listed);
            if fits && shown.len() == 1 && !tabs.iter().any(shared) {
                stacks.push((tabs.clone(), shown[0]));
            }
        }
        stacks
    }

    /// The recorded panes it holds: those on show, in reading order, then those kept behind
    /// them, stack by stack.
    pub fn held(&self) -> Vec<&PaneRecord> {
        let behind: Vec<u32> = (self.stacked().into_iter())
            .flat_map(|(tabs, shown)| tabs.into_iter().filter(move |id| *id != shown))
            .collect();
        let behind = behind.into_iter().filter_map(|id| self.panes.iter().find(|pane| pane.id == id));
        self.shown().into_iter().chain(behind).collect()
    }

    /// What is wrong with a record read from disk, if anything.
    pub(crate) fn unsound(&self) -> Option<&'static str> {
        let leaves = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        let mut seen = leaves.clone();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != leaves.len() {
            return Some("its layout shows a pane twice");
        }
        let listed = |id: &u32| self.panes.iter().filter(|pane| pane.id == *id).count() == 1;
        if !leaves.iter().all(listed) {
            return Some("its layout names a pane it does not list once");
        }
        if leaves.len() > 64 || !plain(&self.title, 256) {
            return Some("its title is too long or not one line, or it has too many panes");
        }
        // Each split is two levels of JSON: deeper than this, the file would not read back.
        if self.layout.as_ref().is_some_and(|tree| depth(tree) > MAX_DEPTH) {
            return Some("its splits are nested too deep");
        }
        self.panes.iter().find_map(PaneRecord::unsound)
    }
}

/// A recorded tree with new pane ids (`ids`: old → new), and ratios a hand-written file got wrong
/// brought back in range: `MIN_SHARE`, or less in a tree of more than ten panes, as `Node::remove`.
pub(crate) fn renumber(tree: &Node, ids: &[(u32, PaneId)]) -> Option<Node> {
    renumbered(tree, ids, MIN_SHARE.min(1.0 / tree.leaves().len() as f32))
}

fn renumbered(tree: &Node, ids: &[(u32, PaneId)], least: f32) -> Option<Node> {
    Some(match tree {
        Node::Leaf(old) => Node::Leaf(ids.iter().find(|(from, _)| from == old)?.1),
        Node::Split { axis, ratio, a, b } => {
            let ratio = if ratio.is_finite() { ratio.clamp(least, 1.0 - least) } else { 0.5 };
            let (a, b) = (renumbered(a, ids, least)?, renumbered(b, ids, least)?);
            Node::Split { axis: *axis, ratio, a: Box::new(a), b: Box::new(b) }
        }
    })
}

/// Panes of rebuilt tabs that are still empty.
#[derive(Debug, Default)]
pub struct Marks {
    pub(crate) unfilled: Vec<Unfilled>,
}

impl Marks {
    /// The panes of rebuilt tabs that are still empty.
    pub fn unfilled(&self) -> &[Unfilled] {
        &self.unfilled
    }
}

impl Model {
    pub(crate) fn record(&self, pane: &Pane, cwds: &[(PaneId, String)]) -> PaneRecord {
        // A slot is an app pane's record with a `slot` key: an older build reads a plain app pane.
        let extra: Extra = self.slot_record(pane.id).map(|slot| ("slot".to_string(), slot)).into_iter().collect();
        let kind = match &pane.kind {
            // A review list is read again from Repos, a web page
            // (for now) ends with the app, its DevTools with its page, a page of ours with the app, a conversation comes back with
            // the drawer's (`settle_talk_pane`): nothing to keep.
            Kind::Empty
            | Kind::Review { .. }
            | Kind::Web { .. }
            | Kind::WebTools { .. }
            | Kind::Page { .. }
            | Kind::Conversation { .. }
            | Kind::Inspector { .. }
            // Restored as an empty pane: it draws the same city, with its hints.
            | Kind::City => RecordKind::Empty,
            // On a machine: a shell of this Mac's is not it.
            Kind::Terminal if self.shell_host(pane.id).is_some() => RecordKind::Empty,
            Kind::Terminal => RecordKind::Terminal,
            Kind::App { title, bundle, name, .. } => {
                let (bundle, name, title) = (bundle.clone(), name.clone(), kept_title(title, 512));
                RecordKind::App { bundle, name, title, extra }
            }
            Kind::Slot { name, bundle } => {
                RecordKind::App { bundle: bundle.clone(), name: name.clone(), title: String::new(), extra }
            }
            // No file's: read again from its list.
            Kind::File { .. } if self.viewer(pane.id).is_some_and(crate::viewer::Viewer::is_brief) => RecordKind::Empty,
            Kind::File { path } => {
                // A diff view's top is a row, no line of its file: kept as its file, at the top.
                let top = self.viewer(pane.id).filter(|v| !v.diff).map_or(0, |v| v.insets.row(v.top));
                let source = self.viewer(pane.id).is_some_and(|v| {
                    // Or its Preview, unsaved: a run ended without a quit gives that back to its source alone.
                    (v.shows == Shows::Code || v.dirty) && crate::viewer::shows(path) == Shows::Markdown
                });
                RecordKind::File { path: path.clone(), top, source }
            }
            Kind::Explorer { root } => RecordKind::Explorer { root: root.clone() },
        };
        // Where the shell is now, as the shell crate read it; else where it started.
        let now = cwds.iter().find(|(id, _)| *id == pane.id).map(|(_, cwd)| cwd.clone());
        let cwd = now.or_else(|| pane.cwd.clone()).filter(|_| kind == RecordKind::Terminal);
        // A web page's address, on disk alone (never in the state): an empty pane's `web`, which a
        // build without web panes reads as an empty pane. None known (a new pane's): none.
        let (web, profile) = match &pane.kind {
            Kind::Web { url, profile } => (crate::model::web::page_url(url), profile.clone()),
            _ => (None, None),
        };
        let profile = profile.filter(|_| web.is_some()).map(|name| ("web_profile".to_string(), name.into()));
        let extra: Extra = web.map(|url| ("web".to_string(), url.into())).into_iter().chain(profile).collect();
        PaneRecord { id: pane.id, kind, cwd, extra }
    }

    /// A terminal in `cwd`: it fills the focused pane if that is empty, else splits it along
    /// `axis`.
    pub(crate) fn open_terminal_at(&mut self, axis: Axis, cwd: Option<String>, effects: &mut Vec<Effect>) {
        let pane = self.open(Kind::Terminal, axis, None, effects);
        if let Some(opened) = self.panes.iter_mut().find(|p| p.id == pane) {
            opened.cwd = cwd;
        }
    }

    /// A new tab of space `of` from a record, on show: its splits, a terminal in each recorded
    /// directory, and an empty pane for each app window, which the shell fills. A pane whose
    /// directory is gone or whose app is not installed stays empty and says so. Returns the tab's `id`.
    pub(crate) fn rebuild_tab(&mut self, record: &TabRecord, of: Owner, effects: &mut Vec<Effect>) -> u32 {
        self.list = None;
        self.leave(effects);
        self.park_active();
        self.push_tab_of(of);
        let mut ids = Vec::new();
        // Those kept behind too: their stacks are built below.
        for pane in record.held() {
            self.next_id += 1;
            let id = self.next_id;
            ids.push((pane.id, id));
            self.panes.push(Pane { id, kind: Kind::Empty, cwd: None, fit: None, owned: false });
            // A slot waits for its own look, never for an old window id.
            if self.restore_slot(id, &pane.kind) {
                continue;
            }
            if pane.kind != RecordKind::Empty || pane.web().is_some() {
                let why = "not opened yet".to_string();
                self.marks.unfilled.push(Unfilled { pane: id, record: pane.clone(), why });
            }
        }
        let new_id = |old: u32| ids.iter().find(|(from, _)| *from == old).map(|(_, to)| *to);
        self.layout = record.layout.as_ref().and_then(|tree| renumber(tree, &ids));
        let leaves = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        // A pane on show: a tab kept behind (a file edited by hand) is not focused.
        self.focused = record.focused.and_then(new_id).filter(|id| leaves.contains(id)).or(leaves.first().copied());
        for (tabs, shown) in record.stacked() {
            let (Some(tabs), Some(shown)) = (tabs.into_iter().map(new_id).collect(), new_id(shown)) else { continue };
            self.stacks.push(crate::model::stacks::Stack { tabs, shown });
        }
        self.retry_unfilled(effects);
        let tab = &mut self.tabs[self.active];
        tab.title = record.title.clone();
        tab.folder = record.folder.clone().filter(|path| crate::tasks::folder_fits(path));
        tab.id
    }

    /// Fills the empty panes of the tab on show that its record names: a terminal starts
    /// if its directory is there; the shell is asked for each app's window, terminals first.
    pub(crate) fn retry_unfilled(&mut self, effects: &mut Vec<Effect>) {
        let shown = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        // Tabs kept behind too: an app's window is parked there, as a tab's not on show.
        let shown = self.with_stacked(shown);
        let mut hosts = Vec::new();
        for empty in self.marks.unfilled.clone().into_iter().filter(|empty| shown.contains(&empty.pane)) {
            let pane = empty.pane;
            match &empty.record.kind {
                RecordKind::Terminal => {
                    if let Some(opened) = self.panes.iter_mut().find(|p| p.id == pane) {
                        (opened.kind, opened.cwd) = (Kind::Terminal, empty.record.cwd.clone());
                        effects.push(Effect::Opened(pane));
                    }
                    self.terminal_kept(pane, &empty.record);
                }
                // A slot on show names its app: its first look comes first, so this pane does not
                // take the window the slot is for (`Window::slot`).
                RecordKind::App { bundle, name, .. } if self.waits_for_slot_look((bundle.as_deref(), name)) => {}
                RecordKind::App { bundle, name, title, .. } => {
                    let (bundle, name, title) = (bundle.clone(), name.clone(), title.clone());
                    hosts.push(Effect::HostWindow { bundle, name, title, into: pane, launch: true });
                }
                RecordKind::File { path, top, source } => self.restore_viewer(pane, path, *top, *source, effects),
                // Its folders listed again by the shell; git's marks only of a checkout Repos lists.
                RecordKind::Explorer { root } => {
                    if let Some(open) = self.panes.iter_mut().find(|open| open.id == pane) {
                        open.kind = Kind::Explorer { root: root.clone() };
                        effects.push(Effect::Opened(pane));
                    }
                }
                // A web page's again (`PaneRecord::web`).
                RecordKind::Empty => {
                    if let Some(url) = empty.record.web()
                        && let Some(open) = self.panes.iter_mut().find(|open| open.id == pane)
                    {
                        let profile = empty.record.web_profile();
                        open.kind = Kind::Web { url, profile };
                        effects.push(Effect::Opened(pane));
                    }
                }
            }
        }
        effects.extend(hosts);
        self.prune_unfilled();
    }

    /// The shell could not fill `pane`: it says why.
    pub(crate) fn unfilled(&mut self, pane: PaneId, why: String) {
        if let Some(empty) = self.marks.unfilled.iter_mut().find(|empty| empty.pane == pane) {
            empty.why = why;
        }
    }

    /// A pane that was filled or closed is no longer waiting.
    pub(crate) fn prune_unfilled(&mut self) {
        let panes = &self.panes;
        self.marks.unfilled.retain(|empty| panes.iter().any(|p| p.id == empty.pane && p.kind == Kind::Empty));
    }

    /// A name may take the keyboard from normal and list mode only, as sneak mode does.
    pub(crate) fn mark_input_may_start(&self) -> bool {
        matches!(self.mode(), Mode::Normal | Mode::List | Mode::Mark | Mode::Code) && !self.keys
    }

    /// ↵: keeps the typed name.
    pub(crate) fn mark_submit(&mut self, effects: &mut Vec<Effect>) {
        // A comment's words only come back from the editor: the next ↵ keeps them.
        if self.edits_comment() {
            return self.editor_done(effects);
        }
        match &self.mark_input {
            Some(MarkInput::Workbook { workbook, text }) => {
                let (workbook, text) = (*workbook, text.text().to_string());
                self.workbook_rename(workbook, &text);
                self.mark_input = None;
            }
            Some(MarkInput::Tab { tab, text }) => {
                let (tab, text) = (*tab, text.text().to_string());
                self.tab_rename(tab, &text);
                self.mark_input = None;
            }
            Some(MarkInput::Task { task, text }) => {
                let (task, text) = (*task, text.text().to_string());
                self.task_rename(task, &text);
                self.mark_input = None;
            }
            Some(MarkInput::Worktree { repo, text }) => {
                let (repo, branch) = (repo.clone(), text.text().trim().to_string());
                self.worktree_submit(repo, branch, effects);
            }
            Some(MarkInput::Project { set: Some((path, key)), text, .. }) => {
                let (path, key, typed) = (path.clone(), *key, text.text().to_string());
                self.project_key_submit(&path, key, &typed, effects);
            }
            Some(MarkInput::Project { area, text, .. }) => {
                let (area, title) = (*area, text.text().to_string());
                self.project_submit(area, &title, effects);
            }
            Some(MarkInput::Todo { text }) => {
                let typed = text.text().to_string();
                self.todo_submit(&typed, effects);
            }
            Some(MarkInput::Address { pane, text }) => {
                let (pane, typed) = (*pane, text.text().to_string());
                self.web_address_submit(pane, &typed, effects);
            }
            Some(MarkInput::Comment { pane, comment, reply, to, pr, text, .. }) => {
                let (pane, comment, reply, to, words) = (*pane, *comment, *reply, (*to, *pr), text.text().to_string());
                self.comment_keep(pane, comment, reply, to, &words);
                // A read while it was written: found again.
                self.comments_anchor_all(effects);
            }
            Some(MarkInput::Design { .. }) => self.design_submit(effects),
            Some(MarkInput::Name { .. }) => self.name_typed(),
            Some(MarkInput::Packet { .. }) => self.packet_submit(effects),
            Some(MarkInput::Board { .. }) => self.board_submit(effects),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn window(id: u32, title: &str, main: bool, pane: Option<PaneId>) -> Window {
        Window { id, title: title.into(), main, pane, slot: false }
    }

    #[test]
    fn a_hosted_window_gets_its_pane_under_the_picker_but_none_in_a_pane_that_is_gone() {
        let app = |window| Kind::App { window, title: "a".into(), bundle: None, name: "Slack".into() };
        let mut m = Model::default();
        m.update(Action::OpenPicker { axis: Axis::Right, new_tab: false, items: Vec::new() });
        // `Open` does not wait: the window is in the shell's hand already.
        let open = Action::Open { kind: app(1), axis: Axis::Right, beside: None };
        assert_eq!(m.update(open.sent_by(Origin::System)), [Effect::Opened(1)]);
        // A pane closed while its app started: nothing opens, so the shell gives the window back.
        assert_eq!(m.update(Action::Fill { pane: 9, kind: app(2) }.sent_by(Origin::System)), []);
        assert_eq!(m.panes.len(), 1);
    }

    #[test]
    fn of_two_slack_windows_the_titled_one_is_hosted_and_one_in_a_pane_is_never_taken() {
        let two = [window(1, "general", true, None), window(2, "random", false, None)];
        assert_eq!(pick_window("random", &two), Pick::Host(2));
        assert_eq!(pick_window("general", &two), Pick::Host(1));
        // No window has the title any more: the main one. With none main: none, not a guess.
        assert_eq!(pick_window("design", &two), Pick::Host(1));
        let neither = [window(1, "general", false, None), window(2, "random", false, None)];
        assert_eq!(pick_window("design", &neither), Pick::None);
        // The only window, whatever its title.
        assert_eq!(pick_window("design", &two[1..]), Pick::Host(2));
        // The titled window is in pane 5 already: the free one is not it, but it is the only
        // free one, so it is hosted. With none free: go to the pane.
        let held = [window(1, "general", true, Some(5)), window(2, "random", false, None)];
        assert_eq!(pick_window("general", &held), Pick::Host(2));
        assert_eq!(pick_window("general", &held[..1]), Pick::Focus(5));
        let both = [window(1, "general", true, Some(5)), window(2, "random", false, Some(6))];
        assert_eq!(pick_window("random", &both), Pick::Focus(6));
        assert_eq!(pick_window("design", &both), Pick::None);
        // Two untitled windows: an empty hint matches neither.
        assert_eq!(pick_window("", &[window(1, "", false, None), window(2, "", false, None)]), Pick::None);
        assert_eq!(pick_window("x", &[]), Pick::None);
    }

    #[test]
    fn a_started_apps_windows_have_settled_once_their_number_stops_changing() {
        assert!(!settled(0, 60_000), "no window yet");
        assert!(!settled(2, SETTLE_MS - 1));
        assert!(settled(2, SETTLE_MS));
    }

    #[test]
    fn a_recorded_app_is_the_running_one_by_bundle_else_by_name() {
        let spotify = (Some("com.spotify.client"), "Spotify");
        // As NSRunningApplication has it: bundle and localized name.
        assert!(same_app(spotify, (Some("com.spotify.client"), "Spotify")));
        // The bundle decides when both have one: a renamed or localized app is still the one.
        assert!(same_app(spotify, (Some("com.spotify.client"), "Spotify Premium")));
        assert!(!same_app(spotify, (Some("com.example.spotify"), "Spotify")));
        // A bare executable has no bundle: by name, exactly.
        assert!(same_app(spotify, (None, "Spotify")));
        assert!(!same_app(spotify, (None, "Spotify Helper")));
        assert!(same_app((None, "Spotify"), (Some("com.spotify.client"), "Spotify")));
    }

    #[test]
    fn a_running_app_with_no_window_on_screen_is_not_called_not_running() {
        let why = |running, launch| without_window("Spotify", running, launch);
        assert_eq!(why(true, false).as_deref(), Some("Spotify is running with no window on this Space"));
        assert_eq!(why(false, false).as_deref(), Some("Spotify is not running"));
        // Asked to: `open` starts it, or asks the running app for its window.
        assert_eq!((why(true, true), why(false, true)), (None, None));
    }
}
