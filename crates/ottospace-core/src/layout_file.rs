//! The layout file, `layout.json`: the top row's spaces (hidden ones too), the tabs in row order
//! (each with its space, and its task, if any), their splits and panes, the tab on show, the
//! section and the drawer, kept between runs. Session restore's layer 1 (`docs/ai/session-restore.md`). A pane is kept as a workbook
//! keeps one (`marks::PaneRecord`, `workbook::History`), by the same rules. The shell reads and
//! writes the file; read, it is untrusted input and is checked here.

use serde::{Deserialize, Serialize};

use crate::marks::{self, Extra, PaneRecord, RecordKind, TabRecord, Target};
use crate::model::kept_comments::{SavedComment, SavedReply, number};
use crate::model::{Effect, HOME_TAB, Kind, Model, Owner, PaneId, Section, Space};
use crate::sidebar;
use crate::talk::{self, Talk};
use crate::tasks::TaskId;
use crate::workbook::{self, History};

/// The `version` of `layout.json` this build reads and writes.
pub const VERSION: u32 = 1;
/// The largest file read.
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
/// The most tabs kept.
pub const MAX_TABS: usize = 256;
/// The most spaces kept, Home's too: written and read.
pub const MAX_SPACES: usize = MAX_TABS + 1;
/// The most marks one tab names.
const MAX_LINKS: usize = 64;
/// The most folded repositories kept.
const MAX_FOLDED: usize = 256;

/// Why a client's request does nothing: Start Fresh, or an app a restored pane names.
pub const USERS_ALONE: &str = "only the user starts fresh or opens a restored pane's app";

/// Why no one else says the file is written.
pub const SHELLS_ALONE: &str = "only Taloplex writes the layout";

/// `layout.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub version: u32,
    /// The tab on show, by its place in `tabs`.
    #[serde(default)]
    pub selected: Option<usize>,
    /// Home was on show: no tab of `tabs` is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home: bool,
    /// The left section that was open.
    #[serde(default, deserialize_with = "known_section")]
    pub section: Option<Section>,
    #[serde(default)]
    pub drawer: Drawer,
    /// The sidebar's width in points, as last dragged.
    #[serde(default = "sidebar_width")]
    pub sidebar_width: f32,
    /// The sidebar was pinned beside the panes: it opens again with its section.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sidebar_pinned: bool,
    /// The tabs, in row order. A task with no tab has none here: that is normal.
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    /// The top row in order, hidden spaces too. None in an older build's file: its tabs go by
    /// their `task`, the others to the first space. The first, `workspace`, is Home: it has no
    /// tab. An older build's had: read, they are a kept workspace's, "Workspace".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<SavedSpace>,
    /// The Repos section's repositories folded under their name, by path.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos_folded: Vec<String>,
    /// The Agents section's agents folded under their heading, by name in lowercase.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents_folded: Vec<String>,
    /// The Machines section's workers whose rows show their tasks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines_open: Vec<crate::workers::WorkerId>,
    /// The repositories open in their Repos. An older build's null, its Repos open, is dropped: they always are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machine_repos_open: Vec<(crate::workers::WorkerId, Option<String>)>,
    /// The window filled its display (`Action::FillDisplay`): it does again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fill: bool,
    /// Each code city's camera the user moved, by its checkout (`code_city`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cameras: Vec<SavedCamera>,
    /// The last comment's number: an agent may still answer one by it, so none is given twice.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "number")]
    pub last_comment: Option<u32>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A code city's camera as the user left it: its checkout and its view (`space::View`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedCamera {
    pub folder: String,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    /// A file of a build before it: none.
    #[serde(default)]
    pub lift: f32,
    #[serde(default)]
    pub elevation: f32,
}

/// At most this many cameras kept: the most recent folders' are enough.
const MAX_CAMERAS: usize = 64;

/// A space of the top row. Of a `kind` this build does not know, or a task or workbook gone, its
/// tabs are of no space, as a session's, which is not kept: read, they go to the workspace
/// selected last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSpace {
    /// `workspace`, `task` or `workbook`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// A workbook's id (`Workbook::uid`): a `workbook` space's, or the one bound to a `task` space's task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workbook: Option<String>,
    /// That workbook's name. None in an older build's file, for a kept one: named as + names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// That workbook's default worktree (`Workbook::worktree`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Its tab shown last, by place in `tabs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<usize>,
    /// The other tasks in a task's space, in the order they joined it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TaskId>,
    /// The task in front there, when not its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<TaskId>,
    /// Its zoomed-out canvas's camera as the user left it (`zoom_out`): scale, then centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<[f32; 3]>,
    /// How many tiles it was kept over (none in an older file: fitted again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_tiles: Option<usize>,
    /// A task's space made for it (`Space::from_task`). None in an older file: one with no
    /// workspace bound to its task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_task: Option<bool>,
    /// Its workspace's place in the user's dragged order (`Workbook::order`). None while by name,
    /// and in an older file: then the row says (`Workbooks::arrange`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    /// Its comments on files and diffs, and its answers to a pull request's threads not posted.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::tasks::valid_each")]
    pub comments: Vec<SavedComment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::tasks::valid_each")]
    pub replies: Vec<SavedReply>,
}

/// The right drawer. Its conversation is shown, to go on with; agents that ran are in `running`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawer {
    /// The task whose conversation it was on. A session's that is no task's is not kept.
    #[serde(default)]
    pub task: Option<TaskId>,
    #[serde(default)]
    pub open: bool,
    #[serde(default = "width")]
    pub width: f32,
    #[serde(default)]
    pub wide: bool,
    /// The view each task's conversation was switched to (Chat or Terminal), where the user picked one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<(TaskId, crate::transcript::View)>,
    /// Each task's dial as the user left it: collapsed (true) or open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dials: Vec<(TaskId, bool)>,
    /// The tasks the user put away (Done, Later): off the rail and out of front until opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub away: Vec<TaskId>,
    /// The tasks whose agent ran in the drawer: gone on with at the next start (`resume_agents`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running: Vec<TaskId>,
    /// The tasks snoozed in their header for a time, and when they are back (ms since 1970).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snoozed: Vec<(TaskId, u64)>,
}

fn width() -> f32 {
    talk::WIDTH
}

fn sidebar_width() -> f32 {
    sidebar::WIDTH
}

/// A width asked for (a drag, `layout.json`) within `min..=max`; not a number: `default`.
pub(crate) fn bounded(asked: f32, min: f32, max: f32, default: f32) -> f32 {
    if asked.is_finite() { asked.clamp(min, max) } else { default }
}

impl Default for Drawer {
    fn default() -> Self {
        Drawer {
            task: None,
            open: false,
            width: talk::WIDTH,
            wide: false,
            views: Vec::new(),
            dials: Vec::new(),
            away: Vec::new(),
            running: Vec::new(),
            snoozed: Vec::new(),
        }
    }
}

/// A tab: as a workbook keeps one (with its `task`), and what pointed at it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    #[serde(flatten)]
    pub tab: TabRecord,
    /// The marks that stood for it, or for one of its panes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MarkLink>,
    /// The pane, by its id in the record, that Open Settings opened: ⌘, brings it forward again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<u32>,
    /// Its space, by place in `spaces`. None: a session's, which is not kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<usize>,
    /// Where the user placed its tile on the zoomed-out canvas (`zoom_out`): its corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed: Option<[f32; 2]>,
    /// Named by the user: its title is their name, and this the automatic one under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<String>,
}

/// A mark by its id for good (`Mark::uid`); `pane`: a pane mark's pane, by its id in the tab's record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarkLink {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<u32>,
    /// A tab mark's `Mark::panes`: each its record's pane id and the tab's record's. A file
    /// without: none, its levels kept only once the mark is opened again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panes: Vec<(u32, u32)>,
}

/// A restored tab mark's `Mark::panes`: by its link's `panes` (a file without: by place, the
/// apps matching). `live`: the panes rebuilt from `saved`, in `held` order. The file keeps no
/// window titles, so two windows of one app are not told apart: neither is mapped (#592).
fn restored_panes(mark: &TabRecord, saved: &TabRecord, link: &[(u32, u32)], live: &[PaneId]) -> Vec<(u32, PaneId)> {
    let (held, kept) = (saved.held(), mark.held());
    let pane_of = |id: u32| held.iter().position(|pane| pane.id == id).and_then(|at| live.get(at).copied());
    let app = |pane: &PaneRecord| match &pane.kind {
        RecordKind::App { bundle, name, .. } => Some((bundle.clone(), name.clone())),
        _ => None,
    };
    let same = |a: &PaneRecord, b: &PaneRecord| match (app(a), app(b)) {
        (Some(a), Some(b)) => marks::same_app((a.0.as_deref(), &a.1), (b.0.as_deref(), &b.1)),
        _ => false,
    };
    let pairs: Vec<(u32, PaneId)> = match link.is_empty() {
        false => link.iter().filter_map(|(id, pane)| Some((*id, pane_of(*pane)?))).collect(),
        true if held.len() == kept.len() => (kept.iter().zip(&held).zip(live))
            .filter(|((a, b), _)| same(a, b))
            .map(|((a, _), pane)| (a.id, *pane))
            .collect(),
        true => Vec::new(),
    };
    let recorded = |id: u32| mark.panes.iter().find(|pane| pane.id == id);
    let alone = |pane: &PaneRecord| mark.panes.iter().filter(|other| same(pane, other)).count() == 1;
    let once = |pairs: &[(u32, PaneId)], (id, pane): (u32, PaneId)| {
        pairs.iter().filter(|(other, now)| *other == id || *now == pane).count() == 1
    };
    // A terminal is its own again, by its link: nothing else fills its pane.
    let shell = |pane: &PaneRecord| !link.is_empty() && pane.kind == RecordKind::Terminal;
    (pairs.iter().copied())
        .filter(|(id, _)| recorded(*id).is_some_and(|pane| shell(pane) || alone(pane)))
        .filter(|pair| once(&pairs, *pair))
        .collect()
}

/// Why a file is not read.
#[derive(Debug, PartialEq)]
pub enum Unread {
    /// A newer build wrote it: left as it is, and not written this run.
    Newer(u32),
    /// It does not read, or does not pass the checks: set aside.
    Bad(String),
}

#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// Reads `layout.json`. Histories are cleaned and capped as a workbook's are.
pub fn parse(text: &str) -> Result<Layout, Unread> {
    let versioned: Versioned = serde_json::from_str(text).map_err(|err| Unread::Bad(err.to_string()))?;
    match versioned.version {
        VERSION => {}
        newer if newer > VERSION => return Err(Unread::Newer(newer)),
        old => return Err(Unread::Bad(format!("version {old} is not one this build reads"))),
    }
    let mut value: serde_json::Value = serde_json::from_str(text).map_err(|err| Unread::Bad(err.to_string()))?;
    empty_unknown_kinds(&mut value);
    // A saved workspace's tab an older build linked (`workbook`): saved workspaces are gone.
    let tabs = value.get_mut("tabs").and_then(serde_json::Value::as_array_mut);
    tabs.into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_object_mut)
        .for_each(|tab| drop(tab.remove("workbook")));
    // A removed section's (`apps`) opens none, not an unread file.
    if value.get("section").and_then(serde_json::Value::as_str) == Some("apps") {
        value["section"] = serde_json::Value::Null;
    }
    let mut layout: Layout = serde_json::from_value(value).map_err(|err| Unread::Bad(err.to_string()))?;
    let mut records: Vec<TabRecord> = layout.tabs.iter().map(|saved| saved.tab.clone()).collect();
    workbook::fit_history(&mut records);
    for (saved, record) in layout.tabs.iter_mut().zip(records) {
        saved.tab = record;
    }
    match layout.unsound() {
        Some(wrong) => Err(Unread::Bad(wrong.into())),
        None => Ok(layout),
    }
}

/// A pane of a kind this build does not know (a newer build's) is an empty pane, not an unread
/// file. Here only: `marks.json` and workbooks leave such a file alone, so nothing of it is lost.
fn empty_unknown_kinds(value: &mut serde_json::Value) {
    let tabs = value.get_mut("tabs").and_then(serde_json::Value::as_array_mut);
    let panes = tabs.into_iter().flatten().filter_map(|tab| tab.get_mut("panes")?.as_array_mut()).flatten();
    for pane in panes {
        let Some(kind) = pane.get_mut("kind") else { continue };
        let known = kind.get("type").and_then(serde_json::Value::as_str);
        if !matches!(known, Some("empty" | "terminal" | "app" | "file" | "explorer")) {
            *kind = serde_json::json!({ "type": "empty" });
        }
    }
}

/// The open section: `workbook` (the Workspaces section, since removed) is none; anything else unknown fails.
fn known_section<'de, D: serde::Deserializer<'de>>(read: D) -> Result<Option<Section>, D::Error> {
    match serde_json::Value::deserialize(read)? {
        serde_json::Value::String(name) if name == "workbook" => Ok(None),
        value => serde_json::from_value(value).map_err(serde::de::Error::custom),
    }
}

/// The text of `layout.json`.
pub fn write(layout: &Layout) -> String {
    crate::pretty_json(layout)
}

/// A mark's id for good as the file may name it: short and one line.
/// A folded repository's path as kept: absolute, one line, not huge.
/// An agent as a fold keeps it (`Persona::key`): `worker`, `@bob`, as long as a file name may be.
fn folded_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && !name.chars().any(|c| c.is_control() || c == '/')
}

fn folded_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= 4096 && !path.chars().any(char::is_control)
}

fn plain_uid(uid: &str) -> bool {
    !uid.is_empty() && marks::plain(uid, 64)
}

impl Layout {
    /// What is wrong with it as read, if anything: the caps and checks of a workbook's tabs.
    pub fn unsound(&self) -> Option<&'static str> {
        if self.version != VERSION {
            return Some("its version is not this build's");
        }
        if self.tabs.len() > MAX_TABS {
            return Some("it has too many tabs");
        }
        if self.spaces.len() > MAX_SPACES {
            return Some("it has too many spaces");
        }
        if self.repos_folded.len() > MAX_FOLDED || !self.repos_folded.iter().all(|p| folded_path(p)) {
            return Some("it folds too many repositories, or one by what is not a path");
        }
        if self.agents_folded.len() > MAX_FOLDED || !self.agents_folded.iter().all(|name| folded_name(name)) {
            return Some("it folds too many agents, or one by what is not a name");
        }
        if self.machines_open.len() > MAX_FOLDED {
            return Some("it opens too many machines");
        }
        let named = |repo: &Option<String>| repo.as_deref().is_none_or(folded_name);
        if self.machine_repos_open.len() > MAX_FOLDED || !self.machine_repos_open.iter().all(|(_, repo)| named(repo)) {
            return Some("it opens too many machines' repositories, or one by what is not a name");
        }
        if self.cameras.len() > MAX_CAMERAS || !self.cameras.iter().all(|camera| folded_path(&camera.folder)) {
            return Some("it keeps too many cameras, or one of what is not a path");
        }
        if self.spaces.iter().any(|space| space.workbook.as_ref().is_some_and(|uid| !workbook::valid_uid(uid))) {
            return Some("a space names a workbook by what is not an id");
        }
        self.tabs.iter().find_map(|saved| {
            match saved.marks.len() > MAX_LINKS || !saved.marks.iter().all(|link| plain_uid(&link.id)) {
                true => Some("a tab names too many marks, or one that is not an id"),
                false => saved.tab.unsound(),
            }
        })
    }

    /// The directories its terminals start in, each once: the shell looks for them.
    pub fn dirs(&self) -> Vec<String> {
        let mut dirs: Vec<String> = Vec::new();
        let records = self.tabs.iter().flat_map(|saved| saved.tab.held());
        for dir in records.filter(|pane| pane.kind == RecordKind::Terminal).filter_map(|pane| pane.cwd.clone()) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        dirs
    }
}

impl Model {
    /// The layout file of the model as it is. `cwds` and `histories`: each terminal's directory
    /// and text as the shell read them; `lines`: how many lines a terminal keeps (the
    /// `workbook_scrollback_lines` setting). 0 keeps no terminal text at all, the command included.
    pub fn layout_file(&self, cwds: &[(PaneId, String)], histories: &[(PaneId, History)], lines: usize) -> Layout {
        let histories: Vec<(PaneId, History)> = match lines {
            0 => Vec::new(),
            most => histories.iter().map(|(pane, history)| (*pane, history.kept(most))).collect(),
        };
        let known = |task: Option<TaskId>| task.filter(|id| self.tasks.get(*id).is_some());
        // A mark is named by its id for good, if no other mark has it.
        let unique = |uid: &str| plain_uid(uid) && self.marks.list.iter().filter(|mark| mark.uid == uid).count() == 1;
        // A machine's sign-in keeps neither its text (a link, a code) nor its pane: a shell here is not it.
        // A terminal there keeps an empty pane (`record`), never its text.
        let signing = self.hosts.signing.as_ref().map(|s| s.pane);
        let there = |pane: PaneId| Some(pane) == signing;
        let histories: Vec<(PaneId, History)> =
            histories.into_iter().filter(|(pane, _)| !there(*pane) && self.shell_host(*pane).is_none()).collect();
        // The row as kept. A session's space is not: its tabs name none. Nor a
        // workspace the user closed: its tabs are not kept either.
        let closing = |of: &Owner| matches!(of, Owner::Workbook { id } if self.workbooks.closing(*id));
        let fit = self.comments_that_fit();
        let kept = |space: &Space| {
            let (kind, task, book) = match &space.of {
                Owner::Home => ("workspace", None, None),
                // Its bound workspace with it: back once the task is dismissed.
                Owner::Task { id } => {
                    ("task", Some(known(Some(*id))?), self.workbooks.bound_to(*id).and_then(|b| self.workbooks.get(b)))
                }
                Owner::Workbook { id } => {
                    ("workbook", None, Some(self.workbooks.get(*id).filter(|book| book.closing.is_none())?))
                }
                Owner::Session { .. } => return None,
            };
            let (workbook, name) = (book.map(|book| book.uid.clone()), book.map(|book| book.name.clone()));
            let worktree = book.and_then(|book| book.worktree.clone());
            let order = book.and_then(|book| book.order);
            let tasks: Vec<TaskId> = space.joined.iter().copied().filter(|id| known(Some(*id)).is_some()).collect();
            let front = self.front(&space.of).filter(|id| tasks.contains(id));
            let hidden = space.hidden;
            let kept = self.canvases.get(&space.of);
            let canvas = kept.map(|(cam, _)| [cam.scale, cam.center[0], cam.center[1]]);
            let canvas_tiles = kept.map(|(_, tabs)| tabs.len());
            let (comments, replies) = self.saved_comments(&space.of, &fit);
            let saved = SavedSpace {
                kind: kind.into(),
                task,
                workbook,
                name,
                worktree,
                hidden,
                tab: None,
                tasks,
                front,
                canvas,
                canvas_tiles,
                from_task: space.of.task().map(|_| space.from_task),
                order,
                comments,
                replies,
            };
            Some((space.of.clone(), space.last, saved))
        };
        let mut spaces: Vec<(Owner, Option<u32>, SavedSpace)> = self.spaces.iter().filter_map(kept).collect();
        // At most what the reader takes, else it reads none: hidden ones go first, from the row's
        // end, with their tabs; never Home or the one on show.
        let mut dropped: Vec<Owner> = Vec::new();
        while spaces.len() > MAX_SPACES {
            let spare = |(of, ..): &(Owner, Option<u32>, SavedSpace)| *of != Owner::Home && of != self.space();
            let hidden = spaces.iter().rposition(|space| spare(space) && space.2.hidden);
            let Some(at) = hidden.or_else(|| spaces.iter().rposition(spare)) else { break };
            dropped.push(spaces.remove(at).0);
        }
        let (mut records, mut links, mut selected) = (Vec::new(), Vec::new(), None);
        // Home's own tab is not kept: it is always there.
        let ephemeral = |of: &Owner| closing(of) || dropped.contains(of);
        let tabs = (self.tabs.iter().enumerate()).filter(|(_, tab)| tab.id != HOME_TAB && !ephemeral(&tab.space));
        // Each tab's record, if the file would read it back.
        let tabs: Vec<(&crate::model::Tab, TabRecord)> = (tabs.filter_map(|(index, tab)| {
            let mut record = self.tab_record(index, cwds, &histories)?;
            if record.panes.iter().all(|pane| there(pane.id)) && !record.panes.is_empty() {
                return None;
            }
            for pane in record.panes.iter_mut().filter(|pane| there(pane.id)) {
                (pane.kind, pane.cwd) = (RecordKind::Empty, None);
            }
            // A pane the file would not read back is kept as what it can be: no directory, or empty.
            for pane in record.panes.iter_mut().filter(|pane| pane.unsound().is_some()) {
                pane.cwd = None;
                if pane.unsound().is_some() {
                    pane.kind = RecordKind::Empty;
                }
            }
            record.unsound().is_none().then_some((tab, record))
        }))
        .collect();
        let shown = self.tabs[self.active].id;
        // Past the cap each space keeps one tab first, the space on show its tab on show, else its
        // last: restore removes a workspace with none (#819).
        let first = |of: &Owner, last: Option<u32>| {
            let own = || tabs.iter().filter(|(tab, _)| tab.space == *of);
            let want = if of == self.space() { Some(shown) } else { last };
            own().find(|(tab, _)| Some(tab.id) == want).or_else(|| own().next()).map(|(tab, _)| tab.id)
        };
        let firsts: Vec<u32> = spaces.iter().filter_map(|(of, last, _)| first(of, *last)).collect();
        let mut room = MAX_TABS.saturating_sub(firsts.len());
        let mut capped = Vec::new();
        for (tab, record) in tabs {
            if firsts.contains(&tab.id) {
                capped.push((tab, record));
            } else if room > 0 {
                room -= 1;
                capped.push((tab, record));
            }
        }
        for (tab, mut record) in capped {
            let space = spaces.iter().position(|(of, ..)| *of == tab.space);
            // An older build reads a tab's task from the record.
            record.task = known(space.and_then(|at| spaces[at].0.task()));
            self.keep_levels(&mut record);
            // Panes by their place in reading order, from 1: the file says nothing of this run's ids.
            let ids: Vec<(u32, PaneId)> = record.panes.iter().zip(1..).map(|(pane, new)| (pane.id, new)).collect();
            let new_id = |old: u32| ids.iter().find(|(from, _)| *from == old).map(|(_, to)| *to);
            record.layout = record.layout.as_ref().and_then(|tree| marks::renumber(tree, &ids));
            record.focused = record.focused.and_then(new_id);
            record.stacks =
                (record.stacks.iter()).filter_map(|tabs| tabs.iter().map(|id| new_id(*id)).collect()).collect();
            record.panes.iter_mut().for_each(|pane| pane.id = new_id(pane.id).unwrap_or(0));
            if tab.id == shown {
                selected = Some(records.len());
            }
            let mut marked: Vec<MarkLink> = Vec::new();
            for mark in self.marks.list.iter().filter(|mark| unique(&mark.uid)) {
                let pane = match (&mark.target, mark.live) {
                    (Target::Tab(_), Some(live)) if live == tab.id => None,
                    (Target::Pane(_), Some(live)) => match new_id(live) {
                        Some(pane) => Some(pane),
                        None => continue,
                    },
                    _ => continue,
                };
                let panes = (mark.panes.iter()).filter_map(|(id, now)| Some((*id, new_id(*now)?))).collect();
                marked.push(MarkLink { id: mark.uid.clone(), pane, panes });
            }
            marked.truncate(MAX_LINKS);
            let settings = self.settings_pane.and_then(new_id);
            let last = space.and_then(|at| spaces.get_mut(at)).filter(|(_, last, _)| *last == Some(tab.id));
            if let Some((_, last, saved)) = last {
                (saved.tab, *last) = (Some(records.len()), None);
            }
            records.push(record);
            let auto = tab.auto.as_deref().map(|title| marks::kept_title(title, 256));
            links.push((marked, settings, space, self.placed.get(&tab.id).copied(), auto));
        }
        workbook::fit_history(&mut records);
        let tabs = records.into_iter().zip(links);
        let tabs = tabs
            .map(|(tab, (marks, settings, space, placed, auto))| SavedTab { tab, marks, settings, space, placed, auto })
            .collect();
        let spaces: Vec<SavedSpace> = spaces.into_iter().map(|(.., saved)| saved).collect();
        let drawer = Drawer {
            task: self.talk.as_ref().and_then(|talk| known(talk.task.task())),
            open: self.talk.as_ref().is_some_and(|talk| talk.open && known(talk.task.task()).is_some()),
            width: self.talk_width,
            wide: self.talk_wide,
            // Of live tasks only, as a restore keeps them: a dismissed task's pick goes with it.
            views: self.saved_views().into_iter().filter(|(task, _)| self.tasks.there(*task).is_some()).collect(),
            dials: self.saved_dials().into_iter().filter(|(task, _)| self.tasks.there(*task).is_some()).collect(),
            // Not a snoozed one: its agent ends with the app, so it is back on the rail.
            away: (self.finish.away.iter().copied())
                .filter(|task| self.tasks.live(*task).is_some() && !self.snoozed(*task))
                .collect(),
            running: self.running_tasks(),
            snoozed: self.timed_snoozes().into_iter().filter(|(task, _)| self.tasks.live(*task).is_some()).collect(),
        };
        // Not the Calendar, Agents, Projects, Routines, Factories, Apps, Skills, Changes or History: a build without it could not read the file back.
        let section = self.sidebar().filter(|s| {
            !matches!(
                s,
                Section::Calendar
                    | Section::Agents
                    | Section::Projects
                    | Section::Routines
                    | Section::Factories
                    | Section::Apps
                    | Section::Skills
                    | Section::Changes
                    | Section::History
                    | Section::Machines
                    | Section::Own(_)
            )
        });
        // Of listed repositories only: one gone from the list takes its fold with it.
        let listed = |path: &&String| folded_path(path) && self.repos.iter().any(|repo| repo.path == **path);
        let repos_folded = self.repos_folded.iter().filter(listed).take(MAX_FOLDED).cloned().collect();
        let agents_folded =
            self.agents_folded.iter().filter(|name| folded_name(name)).take(MAX_FOLDED).cloned().collect();
        let home = *self.space() == Owner::Home;
        let (fill, extra) = (self.layout_fill(), Extra::new());
        // A camera moved from its fitted view, of a folder that is a path.
        let cameras = (self.cameras.views.iter())
            .filter(|(folder, view)| folded_path(folder) && **view != crate::space::View::default())
            .take(MAX_CAMERAS)
            .map(|(folder, v)| SavedCamera {
                folder: folder.clone(),
                yaw: v.yaw,
                pitch: v.pitch,
                zoom: v.zoom,
                pan: v.pan,
                lift: v.lift,
                elevation: v.elevation,
            })
            .collect();
        let mut layout = Layout {
            version: VERSION,
            selected,
            home,
            section,
            drawer,
            sidebar_width: self.sidebar_width,
            sidebar_pinned: self.sidebar_pinned,
            tabs,
            spaces,
            repos_folded,
            agents_folded,
            machines_open: self.machines_open.iter().take(MAX_FOLDED).copied().collect(),
            machine_repos_open: (self.machine_repos_open.iter())
                .filter(|(_, repo)| folded_name(repo))
                .take(MAX_FOLDED)
                .map(|(worker, repo)| (*worker, Some(repo.clone())))
                .collect(),
            fill,
            cameras,
            last_comment: Some(self.next_comment).filter(|last| *last > 0),
            extra,
        };
        // What is written always reads back: the last histories go first, then the last tabs.
        while write(&layout).len() > MAX_FILE_BYTES {
            let held = layout.tabs.iter_mut().flat_map(|saved| saved.tab.panes.iter_mut()).rev();
            match held.into_iter().find(|pane| pane.extra.contains_key("history")) {
                Some(pane) => drop(pane.extra.remove("history")),
                None => drop(layout.tabs.pop()),
            }
        }
        layout.selected = layout.selected.filter(|at| *at < layout.tabs.len());
        let count = layout.tabs.len();
        layout.spaces.iter_mut().for_each(|space| space.tab = space.tab.filter(|at| *at < count));
        layout
    }

    /// True while the model is as it starts: Home alone. Only that is restored into.
    fn fresh(&self) -> bool {
        let empty = |tab: &crate::model::Tab| tab.space == Owner::Home && tab.layout.is_none();
        self.panes.is_empty() && self.layout.is_none() && self.tabs.iter().all(empty) && self.spaces.len() == 1
    }

    /// Whose a kept space is now: its task's, else its workbook's (a gone task's bound one),
    /// else no one's (`Owner::Home`).
    fn owner_of(&self, saved: &SavedSpace) -> Owner {
        let task = saved.task.filter(|id| saved.kind == "task" && self.tasks.live(*id).is_some());
        let book = saved.workbook.as_ref().filter(|_| matches!(saved.kind.as_str(), "workbook" | "task"));
        let book = book.and_then(|uid| self.workbooks.list.iter().find(|book| book.uid == *uid));
        match (task, book) {
            (Some(id), _) => Owner::Task { id },
            (_, Some(book)) => Owner::Workbook { id: book.id },
            _ => Owner::Home,
        }
    }

    /// Builds the spaces of `layout` in row order, hidden ones hidden, and their tabs, each as a
    /// workbook's (`rebuild_tab`); then puts back the tab on show (or Home), each space's last,
    /// the section, the drawer, the window filling its display, and what marks and workbooks
    /// stood for. A file with no spaces (an older build's) puts a tab in its task's space, the
    /// others in the first. The first space's tabs (an older build's: Home has none) are a kept
    /// workspace's, "Workspace", made here if one of them holds a pane; a tab of no space (its
    /// task gone, its workbook not kept, a session's) goes to the workspace selected last at the step's end (`settle_home`).
    /// Terminals in a directory of `gone` start in `home`; each shows its history, its command
    /// typed and not run. App panes ask for their windows; `launch`: an app that is not running
    /// may be started. No conversation starts. Only into a fresh model, and only a sound file.
    pub(crate) fn layout_restore(
        &mut self,
        layout: Layout,
        gone: &[String],
        home: Option<String>,
        launch: bool,
        effects: &mut Vec<Effect>,
    ) {
        if !self.fresh() || layout.unsound().is_some() {
            return;
        }
        self.repos_folded.clone_from(&layout.repos_folded);
        self.agents_folded.clone_from(&layout.agents_folded);
        // Before the workers are read, which drops one no longer paired (`prune_open`).
        for id in &layout.machines_open {
            if !self.machines_open.contains(id) {
                self.machines_open.push(*id);
            }
        }
        for (worker, repo) in &layout.machine_repos_open {
            let Some(open) = repo.clone().map(|repo| (*worker, repo)) else { continue };
            if !self.machine_repos_open.contains(&open) {
                self.machine_repos_open.push(open);
            }
        }
        // A camera out of its clamps (a file edited by hand) is not kept.
        for c in &layout.cameras {
            let view = crate::space::View {
                yaw: c.yaw,
                pitch: c.pitch,
                zoom: c.zoom,
                pan: c.pan,
                lift: c.lift,
                elevation: c.elevation,
            };
            if view.sound() {
                self.cameras.views.insert(c.folder.clone(), view);
            }
        }
        // The user's own choice of a run before: the shell fills again once its window is there.
        if layout.fill {
            self.fill_display = true;
            effects.push(Effect::FillDisplay { on: true });
        }
        // Each workspace that was open, with its default worktree; a live task's, bound to it.
        // Named ones first, so an older file's nameless one takes a name none of them has.
        let mut saved: Vec<(usize, &SavedSpace)> = layout.spaces.iter().enumerate().collect();
        saved.sort_by_key(|(_, saved)| saved.name.is_none());
        let mut books = Vec::new();
        for (at, saved) in saved.into_iter().filter(|(_, saved)| matches!(saved.kind.as_str(), "workbook" | "task")) {
            let Some(id) =
                saved.workbook.as_deref().and_then(|uid| self.restored_workspace(uid, saved.name.as_deref()))
            else {
                continue;
            };
            books.push((at, id, saved.order));
            self.workbooks.set_worktree(id, saved.worktree.clone());
            let task = saved.task.filter(|task| saved.kind == "task" && self.tasks.live(*task).is_some());
            if let Some(task) = task.filter(|task| self.workbooks.bound_to(*task).is_none()) {
                self.workbooks.bind(id, Some(task));
            }
        }
        books.sort();
        self.workbooks.arrange(&books.into_iter().map(|(_, id, order)| (id, order)).collect::<Vec<_>>());
        let mut owners: Vec<Owner> = layout.spaces.iter().map(|saved| self.owner_of(saved)).collect();
        // The first space's tabs, by place: all of it that is named, and in a file with no
        // spaces every tab of no live task.
        let named = |saved: &SavedTab| saved.space.and_then(|at| layout.spaces.get(at));
        let first = |saved: &SavedTab| match named(saved) {
            Some(space) => space.kind == "workspace",
            None => layout.spaces.is_empty() && saved.tab.task.is_none_or(|id| self.tasks.live(id).is_none()),
        };
        // They are a workspace's from now on, if there is anything in them.
        let holds = |saved: &SavedTab| !saved.tab.shown().is_empty();
        let upgraded = layout.tabs.iter().any(|saved| first(saved) && holds(saved));
        let firsts: Vec<bool> = layout.tabs.iter().map(first).collect();
        let upgraded = upgraded.then(|| self.stray_workspace(Some("Workspace".into())));
        // Where the first space was on the row: after Home.
        if let Some(of) = &upgraded {
            self.spaces.insert(1, Space::new(of.clone()));
        }
        let task_of = |model: &Model, saved: &SavedTab| {
            let task = saved.tab.task.filter(|id| model.tasks.live(*id).is_some());
            task.map_or(Owner::Home, |id| Owner::Task { id })
        };
        let of_tab = |model: &Model, at: usize, saved: &SavedTab| match (&upgraded, firsts[at]) {
            (Some(of), true) => of.clone(),
            _ => saved.space.and_then(|at| owners.get(at).cloned()).unwrap_or_else(|| task_of(model, saved)),
        };
        let of_tab: Vec<Owner> = layout.tabs.iter().enumerate().map(|(at, saved)| of_tab(self, at, saved)).collect();
        // Nothing may stand for Home's tab (a mark), as on close.
        self.marks.forget_tab(HOME_TAB);
        // The upgraded workspace is where the first space was on the row.
        for (owner, saved) in owners.iter_mut().zip(&layout.spaces) {
            if let Some(of) = upgraded.as_ref().filter(|_| saved.kind == "workspace") {
                *owner = of.clone();
            }
        }
        for of in &owners {
            self.add_space(of);
        }
        let mut built: Vec<(u32, Vec<PaneId>)> = Vec::new();
        let mut waits: Vec<(PaneId, &PaneRecord)> = Vec::new();
        // A task's workspace restored is not made now: due no city (its empty pane draws it).
        let due = self.city_due.len();
        for (saved, of) in layout.tabs.iter().zip(of_tab) {
            let mut record = saved.tab.clone();
            for pane in record.panes.iter_mut().filter(|pane| pane.kind == RecordKind::Terminal) {
                if pane.cwd.as_ref().is_some_and(|dir| gone.contains(dir)) {
                    pane.cwd = home.clone();
                }
            }
            let (base, at) = (self.next_id, effects.len());
            let tab = self.rebuild_tab(&record, of, effects);
            for effect in &mut effects[at..] {
                if let Effect::HostWindow { launch: may, .. } = effect {
                    *may = launch;
                }
            }
            // As a workbook's: each terminal that started shows its history, typed command and all.
            let panes: Vec<PaneId> = (base + 1..).take(record.held().len()).collect();
            // A level the user picked: it waits for the window, once every tab is built.
            waits.extend(panes.iter().copied().zip(saved.tab.held()));
            for (pane, kept) in panes.iter().zip(record.held()) {
                let open = self.pane(*pane).map(|open| &open.kind);
                // The Settings tab's file. A terminal, as an older build kept it, is a shell now.
                let (started, file) = (open == Some(&Kind::Terminal), matches!(open, Some(Kind::File { .. })));
                if file && saved.settings == Some(kept.id) && self.settings_pane.is_none() {
                    self.settings_pane = Some(*pane);
                }
                if let Some(history) = workbook::history_of(kept).filter(|_| started) {
                    effects.push(Effect::History { pane: *pane, history });
                }
            }
            // Its tile where the user placed it; a corner not snapped is not read.
            if let Some(at) = saved.placed.filter(|at| crate::model::canvas::snapped(*at) == Some(*at)) {
                self.placed.insert(tab, at);
            }
            // The user's name stays theirs: the automatic title goes back under it.
            let auto = saved.auto.as_deref().map(|title| marks::kept_title(title, 256));
            if let Some(open) = self.tabs.iter_mut().find(|open| open.id == tab) {
                open.auto = auto;
            }
            built.push((tab, panes));
        }
        self.city_due.truncate(due);
        self.wait_for_kept(&waits);
        // Each space's last tab, as kept, else it shows its first; and hidden as it was.
        for space in &mut self.spaces {
            space.last = None;
        }
        self.next_comment = layout.last_comment.unwrap_or(0);
        for (of, saved) in owners.iter().zip(&layout.spaces) {
            self.restore_comments(of, &saved.comments, &saved.replies);
            let live = |id: &TaskId| self.tasks.live(*id).is_some();
            let joined: Vec<TaskId> = saved.tasks.iter().copied().filter(live).collect();
            // Its canvas's camera, over its tabs as restored if as many were kept over (a tab id
            // is this run's); else none, and it is fitted again. Kept inside its bounds when
            // zoomed out (`Camera::clamped`).
            if let Some([scale, x, y]) = saved.canvas.filter(|_| *of != Owner::Home) {
                let camera = crate::model::canvas::Camera { scale, center: [x, y] };
                let tabs: Vec<u32> = self.space_tabs(of).into_iter().map(|at| self.tabs[at].id).collect();
                let tabs: Vec<u32> = tabs.into_iter().filter(|id| *id != HOME_TAB).collect();
                let tabs = if saved.canvas_tiles == Some(tabs.len()) { tabs } else { Vec::new() };
                self.canvases.insert(of.clone(), (camera, tabs));
            }
            let unbound = of.task().is_some_and(|task| self.workbooks.bound_to(task).is_none());
            if let Some(space) = self.spaces.iter_mut().find(|space| space.of == *of && *of != Owner::Home) {
                space.hidden = saved.hidden;
                // A task's space only; what is unsound of it (a task twice, one with a space
                // of its own) goes at the step's end (`settle_joined`).
                if of.task().is_some() {
                    (space.joined, space.front) = (joined, saved.front);
                    space.from_task = saved.from_task.unwrap_or(unbound);
                }
            }
            let id = saved.tab.and_then(|at| built.get(at)).map(|(id, _)| *id);
            let id = id.filter(|id| self.tabs.iter().any(|tab| tab.id == *id && tab.space == *of));
            if let Some(space) = self.spaces.iter_mut().find(|space| space.of == *of).filter(|_| id.is_some()) {
                (space.last, space.seen) = (id, true);
            }
        }
        self.restore_selected(layout.selected.filter(|_| !layout.home), &built, effects);
        // Home was on show; and it is, with nothing else to show.
        if layout.home
            && let Some(at) = self.tabs.iter().position(|tab| tab.id == HOME_TAB)
        {
            self.select_tab(at, effects);
        }
        // The row as the file has it: no space here is new (`settle_space_order`).
        self.spaces.iter_mut().for_each(|space| space.placed = true);
        // A tab of no space goes to the selected workspace.
        self.last_spaces = vec![self.space().clone()];
        self.last_spaces.retain(|of| matches!(of, Owner::Task { .. } | Owner::Workbook { .. }));
        // A Calendar left open by a run that had a feed: none without one.
        // Not a section that is not on the rail: Calendar with no feed, one behind a flag that is off.
        self.set_sidebar(layout.section.filter(|s| self.sections().contains(s)));
        self.talk_width = talk::width(layout.drawer.width);
        self.sidebar_width = sidebar::width(layout.sidebar_width);
        self.sidebar_pinned = layout.sidebar_pinned;
        self.talk_wide = layout.drawer.wide;
        let live = |task: &TaskId| self.tasks.live(*task).is_some();
        // A member's too: its agent goes on after a restart.
        let there = |task: &TaskId| self.tasks.there(*task).is_some();
        let views = layout.drawer.views.iter().filter(|(task, _)| there(task)).map(|(task, view)| (*task, *view));
        let views: Vec<_> = views.collect();
        let dials = layout.drawer.dials.iter().filter(|(task, _)| there(task)).map(|(task, c)| (*task, *c));
        let dials: Vec<_> = dials.collect();
        let away: Vec<TaskId> = layout.drawer.away.iter().copied().filter(live).collect();
        let running: Vec<TaskId> = layout.drawer.running.iter().copied().filter(there).collect();
        let snoozed: Vec<(TaskId, u64)> =
            layout.drawer.snoozed.iter().copied().filter(|(task, _)| live(task)).collect();
        self.restore_views(views);
        self.restore_dials(dials);
        self.finish.away = away;
        self.restore_snoozes(snoozed);
        self.resume_left = running;
        // The selected space's conversation, shown to go on with: never started here.
        self.drawer_open = layout.drawer.open;
        if let Some(subject) = self.space_subject(self.space()) {
            self.talk = Some(Talk { task: subject.clone(), open: layout.drawer.open, keys: false });
            // Once: the user may have opened it already this run.
            self.opened.retain(|opened| *opened != subject);
            self.opened.push(subject);
        }
        self.restore_links(&layout, &built);
    }

    /// The tab that was on show, else the first.
    fn restore_selected(&mut self, selected: Option<usize>, built: &[(u32, Vec<PaneId>)], effects: &mut Vec<Effect>) {
        let id = selected.and_then(|at| built.get(at)).or(built.first()).map(|(tab, _)| *tab);
        if let Some(at) = id.and_then(|id| self.tabs.iter().position(|tab| tab.id == id)) {
            self.select_tab(at, effects);
        }
    }

    /// Marks stand again for the tabs and panes they stood for.
    fn restore_links(&mut self, layout: &Layout, built: &[(u32, Vec<PaneId>)]) {
        for (saved, (tab, panes)) in layout.tabs.iter().zip(built) {
            let pane_of = |id: u32| saved.tab.held().iter().position(|pane| pane.id == id).map(|at| panes[at]);
            for link in &saved.marks {
                let mut named = self.marks.list.iter().filter(|mark| mark.uid == link.id);
                let (Some(mark), None) = (named.next(), named.next()) else { continue };
                let live = match (&mark.target, link.pane) {
                    (Target::Tab(_), None) => Some(*tab),
                    (Target::Pane(_), Some(pane)) => pane_of(pane),
                    _ => None,
                };
                if let Some(live) = live {
                    let id = mark.id;
                    let panes = match &mark.target {
                        Target::Tab(record) => restored_panes(record, &saved.tab, &link.panes, panes),
                        Target::Pane(_) => Vec::new(),
                    };
                    self.marks.bind(id, live);
                    self.marks.bind_panes(id, panes);
                }
            }
        }
    }

    /// "Open <App>" on a restored app pane that waits: its app's window is hosted there, the
    /// app started if it is not running.
    pub(crate) fn unfilled_open(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(empty) = self.marks.unfilled().iter().find(|empty| empty.pane == pane) else { return };
        if let RecordKind::App { bundle, name, .. } = &empty.record.kind {
            let (bundle, name) = (bundle.clone(), name.clone());
            let axis = crate::Axis::Right;
            effects.push(Effect::HostWindow {
                mark: None,
                bundle,
                name,
                title: String::new(),
                into: Some(pane),
                axis,
                launch: true,
            });
        }
    }

    /// True if the layout the file would hold (but for what the shell reads) changed since the
    /// last time this was asked: the shell writes the file a moment later. False after Start Fresh.
    pub fn layout_moved(&mut self) -> bool {
        if !self.layout_kept {
            return false;
        }
        let now = self.layout_file(&[], &[], 0);
        let moved = self.layout_seen.as_ref() != Some(&now);
        self.layout_seen = Some(now);
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis::{Down, Right};
    use crate::layout::{Dir, Node};
    use crate::marks::MarkOf;
    use crate::model::{Action, Origin, Tab};
    use crate::talk::Subject;
    use crate::tasks::{Assign, State};
    use crate::workbook::valid_uid as valid;

    fn task(m: &mut Model, title: &str) {
        let assign = Assign::default();
        m.update(Action::TaskAdd { title: title.into(), priority: 2, state: State::Running, tab: None, assign });
    }

    fn split(m: &mut Model, axis: crate::Axis, kind: Kind) {
        m.update(Action::Split { axis, kind });
    }

    fn restore(layout: Layout) -> Action {
        Action::RestoreLayout { layout: Box::new(layout), gone: Vec::new(), home: None, launch: false }
    }

    /// Two tabs of a workspace ("Workspace 2", made from Home) with splits, a task's space of
    /// one tab, selected, the drawer on its chat, the Tasks section.
    fn workspace() -> Model {
        let mut m = Model::default();
        task(&mut m, "fix zoom");
        split(&mut m, Right, Kind::Terminal);
        split(&mut m, Down, Kind::Terminal);
        m.update(Action::Resize { dir: Dir::Up });
        m.update(Action::NewTab);
        // The box each empty place opens put aside: the next key is the user's.
        m.update(Action::ComposeEscape);
        split(&mut m, Right, Kind::Terminal);
        let title = "alice: the plan".to_string();
        let slack = Kind::App { window: 9, title, bundle: Some("com.slack".into()), name: "Slack".into() };
        m.update(Action::Open { kind: slack, axis: Right, beside: None });
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::ComposeEscape);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::ToggleSection { section: Section::Tasks });
        m
    }

    /// A tab's own checkout (`Tab::folder`) is kept and comes back with it; a file written
    /// before it was kept reads as none.
    #[test]
    fn a_tabs_own_checkout_is_kept() {
        let mut m = workspace();
        let at = m.tabs.iter().position(|tab| matches!(tab.space, Owner::Workbook { .. })).unwrap();
        m.tabs[at].folder = Some("/code/web".into());
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let (back, _) = restored(&m, file, &[], false);
        let folders = |m: &Model| m.tabs.iter().filter_map(|tab| tab.folder.clone()).collect::<Vec<_>>();
        assert_eq!(folders(&back), ["/code/web"]);
        let older: String = (write(&m.layout_file(&[], &[], 0)).lines())
            .filter(|line| !line.contains(r#""folder": "/code/web""#))
            .map(|line| format!("{line}\n"))
            .collect();
        assert!(!older.contains("/code/web"), "{older}");
        let (back, _) = restored(&m, parse(&older).unwrap(), &[], false);
        assert!(folders(&back).is_empty());
    }

    /// A code city's camera the user moved is kept, by its folder, and comes back; a fitted
    /// one is not written; one out of its clamps, or of what is not a path, is not read. One of
    /// a file from before lifts has none.
    #[test]
    fn a_moved_city_camera_is_kept_by_its_folder() {
        let mut m = workspace();
        let moved = crate::space::View::default().orbited(40., -10.).zoomed(0.5, [0.1, 0., 0.]).panned(0., 0., 0.2);
        m.cameras.views.insert("/code/app".into(), moved);
        m.cameras.views.insert("/code/web".into(), crate::space::View::default());
        let file = m.layout_file(&[], &[], 0);
        assert_eq!(file.cameras.iter().map(|c| c.folder.as_str()).collect::<Vec<_>>(), ["/code/app"]);
        let file = parse(&write(&file)).unwrap();
        let (back, _) = restored(&m, file.clone(), &[], false);
        assert_eq!(back.cameras.views.get("/code/app"), Some(&moved));
        let mut odd = file.clone();
        odd.cameras[0].pitch = 200.;
        assert!(restored(&m, odd, &[], false).0.cameras.views.is_empty(), "out of its clamps");
        let mut older: serde_json::Value = serde_json::from_str(&write(&file)).unwrap();
        older["cameras"][0].as_object_mut().unwrap().remove("lift").unwrap();
        let older = parse(&older.to_string()).unwrap();
        assert_eq!(older.cameras[0].lift, 0.);
        let mut odd = file;
        odd.cameras[0].folder = "app".into();
        assert!(odd.unsound().is_some(), "not a path");
    }

    /// An older build's file with the removed Apps section open is read: its tabs kept, no section.
    #[test]
    fn a_file_with_the_removed_apps_section_open_is_read() {
        let m = workspace();
        let mut older: serde_json::Value = serde_json::from_str(&write(&m.layout_file(&[], &[], 0))).unwrap();
        older["section"] = "apps".into();
        let file = parse(&older.to_string()).unwrap();
        assert_eq!((file.section, file.tabs.len()), (None, m.layout_file(&[], &[], 0).tabs.len()));
        assert!(!file.tabs.is_empty());
    }

    /// The canvas camera the user left zoomed out (`zoom_out`) is kept with its space, and comes back.
    #[test]
    fn a_spaces_canvas_camera_is_kept_with_it() {
        use crate::model::canvas::{Camera, CanvasStep};
        let mut m = workspace();
        m.update(Action::SelectTab { index: 0 });
        m.update(Action::ZoomOut);
        m.update(Action::ZoomCamera { step: CanvasStep::Zoom { factor: 0.5, about: [0.2, 0.2] } });
        let camera = m.zoom.as_ref().map(|z| z.camera);
        let of = m.space().clone();
        m.update(Action::ZoomOut);
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.spaces.iter().filter(|s| s.canvas.is_some()).count(), 1, "{:?}", file.spaces);
        let (back, _) = restored(&m, file, &[], false);
        assert_eq!(back.canvases.get(&of).map(|(cam, _)| *cam), camera);
        let count = |m: &Model| m.canvases.get(&of).map(|(_, tabs)| tabs.len());
        assert_eq!(count(&back), count(&m));
        // An older file, with no count: no tabs, so the canvas is fitted again.
        let mut older = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        older.spaces.iter_mut().for_each(|space| space.canvas_tiles = None);
        let (back, _) = restored(&m, older, &[], false);
        assert_eq!(back.canvases.get(&of).map(|(_, tabs)| tabs.len()), Some(0));
        assert!(camera.is_some_and(|c: Camera| c.scale < 0.5));
    }

    /// A tile the user placed zoomed out (`zoom_out`) is kept with its tab, and comes back.
    #[test]
    fn a_workspaces_comments_come_back_with_it_and_a_quit_asks_of_none_kept() {
        use crate::model::pr_comments::Of;
        use crate::model::pr_post::{Reply, Spot};
        use crate::model::threads::Audience;
        use crate::pr_threads::Side;
        let mut m = workspace();
        m.update(Action::SelectTab { index: 0 });
        let space = m.space().clone();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let place = m.comment_place(m.focused.unwrap_or_default()).unwrap();
        let of = Of { root: "/r".into(), number: 5, slug: "o/notes".into(), head: "0123abcd".repeat(5) };
        let spot =
            Spot { of: of.clone(), path: "a.rs".into(), lines: Some([(Side::Left, 3), (Side::Right, 4)]), text: None };
        let one = |id: u32, to, said: &[&str]| crate::model::diff_comments::DiffComment {
            id,
            rows: [2, 3],
            to,
            said: said.iter().map(|said| said.to_string()).collect(),
            quote: vec!["+x".into(), " y".into()],
            lines: Some([3, 4]),
            ..place.clone()
        };
        let mut sent = one(4, Audience::Agent, &["why?", "so", "and this"]);
        (sent.sent, sent.agents, sent.asked) = (2, vec![1], Some(1));
        let posted = crate::model::diff_comments::DiffComment {
            spots: vec![spot.clone()],
            spot: Some(spot),
            ..one(6, Audience::Pr, &["for all"])
        };
        m.diff_comments = vec![sent, one(5, Audience::Me, &["mine"]), posted];
        m.pr_replies = vec![Reply { space: space.clone(), ..Reply::new(of, "a.rs", "T", "yes") }];
        m.next_comment = 8;
        assert!(m.layout_moved());
        let asks = |m: &Model| m.unsent().iter().any(|row| row.kind == crate::model::quit::Kind::Comments);
        assert!(asks(&m), "the file is not written");
        m.update(Action::LayoutSaved { on: true }.sent_by(Origin::System));
        assert!(!asks(&m));
        let text = write(&m.layout_file(&[], &[], 0));
        let (back, _) = restored(&m, parse(&text).unwrap(), &[], false);
        assert_eq!((&back.diff_comments, &back.pr_replies), (&m.diff_comments, &m.pr_replies));
        assert_eq!(back.next_comment, 8, "no number is given twice");
        assert_eq!(back.comment_unanswerable(1, 4, "done"), None);
        // Start Fresh: nothing keeps them.
        m.update(Action::StartFresh);
        assert!(asks(&m));
        // What this build could not have written, or cannot read, is left out; the layout stands.
        for (from, to) in [
            (r#""slug": "o/notes""#, r#""slug": "../x""#),
            (r#""to": "agent""#, r#""to": "me""#),
            (r#""sent": 2"#, r#""sent": 9"#),
            (r#""sent": 2"#, r#""sent": "two""#),
        ] {
            let file = parse(&text.replace(from, to)).unwrap();
            assert!(text.contains(from), "{from}");
            let (back, _) = restored(&m, file, &[], false);
            assert!(back.diff_comments.len() < 3 && back.tabs.len() == m.tabs.len(), "{to}");
        }
        let mut file: serde_json::Value = serde_json::from_str(&text).unwrap();
        let at = file["spaces"].as_array().unwrap().iter().position(|space| space["comments"].is_array()).unwrap();
        let twice = file["spaces"][at]["replies"][0].clone();
        file["spaces"][at]["replies"].as_array_mut().unwrap().push(twice);
        let (back, _) = restored(&m, parse(&file.to_string()).unwrap(), &[], false);
        assert_eq!(back.pr_replies.len(), 1, "one a thread");
        file["spaces"][at]["comments"][0]["rows"] = serde_json::json!([u32::MAX, u32::MAX]);
        file["spaces"][at]["comments"][1]["id"] = u32::MAX.into();
        file["spaces"][at]["replies"] = serde_json::Value::Null;
        file["last_comment"] = u32::MAX.into();
        let (back, _) = restored(&m, parse(&file.to_string()).unwrap(), &[], false);
        assert_eq!((back.diff_comments.len(), back.pr_replies.len(), back.next_comment), (1, 0, 6));
        assert_eq!(back.tabs.len(), m.tabs.len());
    }

    /// One too big for the file, and those of a review that may be on GitHub: not kept, no tab
    /// lost for them, and a quit asks.
    #[test]
    fn a_comment_the_file_does_not_keep_is_asked_about_at_a_quit() {
        use crate::model::diff_comments::DiffComment;
        use crate::model::pr_comments::Of;
        use crate::model::pr_post::{Left, Spot, Submission};
        use crate::model::threads::Audience;
        let mut m = workspace();
        m.update(Action::SelectTab { index: 0 });
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        m.update(Action::LayoutSaved { on: true }.sent_by(Origin::System));
        let place = m.comment_place(m.focused.unwrap_or_default()).unwrap();
        let one = |id: u32, quote: String| DiffComment {
            id,
            to: Audience::Me,
            said: vec!["look".into()],
            quote: vec![quote],
            ..place.clone()
        };
        let kept = |m: &Model| -> Vec<u32> {
            let file = m.layout_file(&[], &[], 0);
            assert!(write(&file).len() <= MAX_FILE_BYTES && file.tabs.len() == m.tabs.len() - 1);
            file.spaces.iter().flat_map(|space| space.comments.iter().map(|c| c.id)).collect()
        };
        m.diff_comments = vec![one(1, "\u{1}".repeat(200_000)), one(2, "x".into())];
        assert_eq!((kept(&m), m.comments_lost().len()), (vec![2], 1));
        m.diff_comments.remove(0);
        assert_eq!((kept(&m), m.comments_lost().len()), (vec![2], 0));
        let of = Of { root: "/r".into(), number: 5, slug: "o/notes".into(), head: "0123abcd".repeat(5) };
        let spot = Some(Spot { of: of.clone(), path: "a.rs".into(), lines: None, text: None });
        m.diff_comments.push(DiffComment { spot, to: Audience::Pr, ..one(3, "y".into()) });
        assert_eq!((kept(&m), m.comments_lost().len()), (vec![2, 3], 0));
        let submission = Submission::new(of, Vec::new(), Vec::new());
        m.review_left = vec![Left { review: "R".into(), submission }];
        assert_eq!((kept(&m), m.comments_lost().len()), (vec![2], 1));
    }

    #[test]
    fn a_placed_tile_is_kept_with_its_tab() {
        let mut m = workspace();
        m.update(Action::SelectTab { index: 0 });
        m.update(Action::ZoomOut);
        let tab = m.tabs[0].id;
        m.update(Action::ZoomPlace { tab, at: [-2., 0.5] });
        m.update(Action::ZoomOut);
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.tabs.iter().filter_map(|t| t.placed).collect::<Vec<_>>(), [[-2., 0.5]]);
        let (back, _) = restored(&m, file, &[], false);
        assert_eq!(back.placed.values().copied().collect::<Vec<_>>(), [[-2., 0.5]]);
    }

    #[test]
    fn a_tab_the_user_named_keeps_its_name_and_its_automatic_title() {
        let mut m = workspace();
        let id = m.tabs[m.active].id;
        let auto = m.tabs[m.active].title.clone();
        m.tab_rename(id, "the plan");
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let (mut back, _) = restored(&m, file, &[], false);
        let at = back.tabs.iter().position(|tab| tab.title == "the plan").expect("named tab restored");
        assert_eq!(back.tabs[at].auto_title(), auto);
        let id = back.tabs[at].id;
        back.tab_rename(id, "");
        assert_eq!(back.tabs[at].title, auto);
    }

    /// A web pane comes back with the page it was on: its address on disk alone, never in the
    /// state; none known, or web panes off, an empty pane.
    #[test]
    fn a_web_pane_comes_back_with_its_page() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let web = m.focused.unwrap_or_default();
        m.update(Action::WebAt { pane: web, url: "https://example.com/b?token=x".into() }.sent_by(Origin::System));
        m.update(Action::WebProfile { pane: web, profile: Some("work".into()) });
        let written = write(&m.layout_file(&[], &[], 0));
        assert!(written.contains("https://example.com/b?token=x"), "{written}");
        // Each tab on show in turn: a tab's panes fill as it shows.
        let shown = |mut m: Model| {
            for index in 0..m.tabs.len() {
                m.update(Action::SelectTab { index });
            }
            m
        };
        let back = shown(restored(&m, parse(&written).unwrap(), &[], false).0);
        let webs = |m: &Model| -> Vec<String> {
            m.panes
                .iter()
                .filter_map(|p| match &p.kind {
                    Kind::Web { url, .. } => Some(url.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(webs(&back), ["https://example.com/b?token=x"]);
        let profiles: Vec<_> = (back.panes.iter())
            .filter_map(|p| match &p.kind {
                Kind::Web { profile, .. } => Some(profile.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(profiles, [Some("work".to_string())], "its profile comes back with it");
        let state = serde_json::to_string(&back.panes).unwrap_or_default();
        assert!(!state.contains("example.com"), "{state}");
        // Not a web address on disk (edited by hand): not read as one.
        let odd = written.replace("https://example.com/b?token=x", "javascript:alert(1)");
        let back = parse(&odd).map(|file| webs(&shown(restored(&m, file, &[], false).0))).unwrap_or_default();
        assert!(back.is_empty(), "{back:?}");
        // A local file the user opened comes back too.
        let file = written.replace("https://example.com/b?token=x", "file:///tmp/m/index.html");
        let back = parse(&file).map(|file| webs(&shown(restored(&m, file, &[], false).0))).unwrap_or_default();
        assert_eq!(back, ["file:///tmp/m/index.html"]);
        m.update(Action::WebAt { pane: web, url: "file:///tmp/m/b.html".into() }.sent_by(Origin::System));
        let written = write(&m.layout_file(&[], &[], 0));
        assert!(written.contains("file:///tmp/m/b.html"), "{written}");
    }

    /// Tabs in panes: a tab kept behind a pane's shown one is kept, and comes back behind it, its
    /// terminal started in its folder. An older build reads no `stacks`: the shown tab alone.
    #[test]
    fn a_tab_kept_behind_comes_back_behind_its_panes_shown_one() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: crate::features::Features::all() });
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        m.update(Action::PaneTabNew);
        assert_eq!((m.layout.as_ref().map(Node::leaves), m.stacks.len()), (Some(vec![1, 3]), 1));
        let written = write(&m.layout_file(&[(1, "/code/a".into()), (2, "/code/b".into())], &[], 0));
        let file = parse(&written).unwrap();
        // Numbered in reading order, those behind last: 1, the empty tab 2, the terminal 3 behind it.
        assert_eq!(file.tabs[0].tab.stacks, [vec![3, 2]]);
        let (r, effects) = restored(&m, file.clone(), &[], false);
        let behind = r.stacks.first().and_then(|stack| stack.tabs.iter().find(|id| **id != stack.shown).copied());
        let cwd = behind.and_then(|id| r.pane(id)?.cwd.clone());
        assert_eq!((r.layout.as_ref().map(Node::leaves).map(|l| l.len()), cwd.as_deref()), (Some(2), Some("/code/b")));
        assert_eq!(effects.iter().filter(|effect| matches!(effect, Effect::Opened(_))).count(), 2, "both terminals");
        // Written again: the same file.
        assert_eq!(write(&r.layout_file(&[(1, "/code/a".into()), (3, "/code/b".into())], &[], 0)), written);
        // An app kept behind asks for its window at once: parked, as a tab's not on show.
        let mut app = file.clone();
        if let Some(pane) = app.tabs[0].tab.panes.iter_mut().find(|pane| pane.id == 3) {
            let name = "Slack".to_string();
            pane.kind = RecordKind::App { bundle: None, name, title: String::new(), extra: Extra::new() };
        }
        let hosts = |effects: &[Effect]| effects.iter().filter(|e| matches!(e, Effect::HostWindow { .. })).count();
        let (r, effects) = restored(&m, app, &[], false);
        let behind = r.stacks.first().and_then(|stack| stack.tabs.iter().find(|id| **id != stack.shown).copied());
        let into = effects.iter().find_map(|e| match e {
            Effect::HostWindow { into, .. } => *into,
            _ => None,
        });
        assert_eq!((hosts(&effects), into), (1, behind));
        // An older build's reading: no stacks, so the tab on show alone.
        let mut older = file.clone();
        older.tabs[0].tab.stacks.clear();
        let (r, _) = restored(&m, older, &[], false);
        assert_eq!((r.panes.len(), r.stacks.len()), (2, 0));
    }

    /// A file edited by hand: a focus on a tab kept behind focuses the one on show; an id in two
    /// stacks is in neither. Fifty tabs in a pane: a file keeps them.
    #[test]
    fn stacks_a_file_gets_wrong_are_left_out_and_fifty_tabs_are_kept() {
        let pane = |id| crate::marks::PaneRecord { id, kind: RecordKind::Terminal, cwd: None, extra: Extra::new() };
        let split = Node::Split { axis: Right, ratio: 0.5, a: Box::new(Node::Leaf(1)), b: Box::new(Node::Leaf(2)) };
        let mut on = Model::default();
        on.update(Action::SetFeatures { features: crate::features::Features::all() });
        let mut file = Model::default().layout_file(&[], &[], 0);
        let tab = |stacks: Vec<Vec<u32>>, focused, n: u32| SavedTab {
            tab: TabRecord {
                title: "t".into(),
                task: None,
                focused: Some(focused),
                folder: None,
                layout: Some(split.clone()),
                panes: (1..=n).map(pane).collect(),
                stacks,
                extra: Extra::new(),
            },
            marks: Vec::new(),
            settings: None,
            space: None,
            placed: None,
            auto: None,
        };
        file.selected = Some(0);
        file.tabs = vec![tab(vec![vec![2, 3]], 3, 3)];
        let (r, _) = restored(&on, file.clone(), &[], false);
        // Its tab, on show or not.
        let at = r.tab_panes().iter().position(|panes| panes.len() == 3).unwrap_or(r.active);
        let (layout, focused) =
            if at == r.active { (&r.layout, r.focused) } else { (&r.tabs[at].layout, r.tabs[at].focused) };
        let leaves = layout.as_ref().map(Node::leaves).unwrap_or_default();
        assert!(focused.is_some_and(|id| leaves.contains(&id)), "{focused:?} in {leaves:?}");
        file.tabs = vec![tab(vec![vec![1, 3], vec![2, 3]], 1, 3)];
        let (r, _) = restored(&on, file.clone(), &[], false);
        assert_eq!((r.stacks.len(), r.panes.len()), (0, 2));
        // Fifty: 2 shown and 49 behind it.
        file.tabs = vec![tab(vec![(2..=51).collect()], 1, 51)];
        let (r, _) = restored(&on, file, &[], false);
        let again = parse(&write(&r.layout_file(&[], &[], 0))).unwrap();
        let saved = again.tabs.first().map(|saved| (saved.tab.shown().len(), saved.tab.stacks.first().map(Vec::len)));
        assert_eq!(saved, Some((2, Some(50))));
    }

    /// A fresh model with `m`'s tasks and workspaces, and the file of `m` restored into it.
    #[test]
    fn a_space_made_for_its_task_is_kept_so_and_an_older_files_is_one_of_no_workspace() {
        let mut m = Model::default();
        m.update(Action::TaskFromLine {
            line: "fix it".into(),
            known: Default::default(),
            open: false,
            body: None,
            by: None,
        });
        let of = Owner::Task { id: 1 };
        m.update(Action::SpaceOpen { space: of.clone() });
        let mut file = m.layout_file(&[], &[], 0);
        let saved = file.spaces.iter().find(|space| space.kind == "task").map(|space| space.from_task);
        assert_eq!(saved, Some(Some(true)));
        let made = |m: &Model| m.spaces.iter().find(|space| space.of == of).map(|space| space.from_task);
        file.spaces.iter_mut().for_each(|space| space.from_task = space.from_task.map(|_| false));
        assert_eq!(made(&restored(&m, file.clone(), &[], false).0), Some(false));
        file.spaces.iter_mut().for_each(|space| space.from_task = None);
        assert_eq!(made(&restored(&m, file, &[], false).0), Some(true));
    }

    fn restored(m: &Model, file: Layout, gone: &[&str], launch: bool) -> (Model, Vec<Effect>) {
        let mut fresh = Model::default();
        fresh.update(Action::SetFeatures { features: m.features.clone() });
        fresh.update(Action::RestoreTasks { tasks: m.tasks.list.clone(), floor: 9 }.sent_by(Origin::System));
        let gone = gone.iter().map(|dir| dir.to_string()).collect();
        let restore = Action::RestoreLayout { layout: Box::new(file), gone, home: Some("/Users/me".into()), launch };
        let effects = fresh.update(restore.sent_by(Origin::System));
        (fresh, effects)
    }

    fn titles(m: &Model) -> Vec<(String, Owner)> {
        m.tabs.iter().map(|tab: &Tab| (tab.title.clone(), tab.space.clone())).collect()
    }

    /// `layout.json` as the build before Home wrote it: its first space, "Workspace", held tabs.
    const BEFORE_HOME: &str = include_str!("fixtures/layout-before-home.json");

    fn row(m: &Model) -> Vec<(String, Vec<usize>)> {
        m.space_rows().into_iter().map(|row| (m.space_title(&row.of), row.tabs)).collect()
    }

    /// `layout.json` alone keeps a workspace: its name and default worktree while it is open, so a
    /// restart brings it back. One the user closed is not kept.
    #[test]
    fn a_workspace_open_at_quit_comes_back_with_its_worktree_and_a_closed_one_never_does() {
        let mut m = Model::default();
        for uid in ["00000000000000a1", "00000000000000a2"] {
            m.update(Action::WorkbookNew { uid: uid.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        }
        m.workbooks.set_worktree(1, Some("/code/app-2".into()));
        m.update(Action::SpaceHide { index: None });
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let books: Vec<(Option<&str>, Option<&str>, Option<&str>)> = file
            .spaces
            .iter()
            .filter(|space| space.kind == "workbook")
            .map(|space| (space.workbook.as_deref(), space.name.as_deref(), space.worktree.as_deref()))
            .collect();
        let kept = vec![(Some("00000000000000a1"), Some("Workspace 2"), Some("/code/app-2"))];
        assert_eq!((books, file.tabs.len()), (kept, 1));
        let mut fresh = Model::default();
        fresh.update(restore(file.clone()).sent_by(Origin::System));
        let books: Vec<(&str, Option<&str>)> =
            fresh.workbooks.list.iter().map(|b| (b.name.as_str(), b.worktree.as_deref())).collect();
        assert_eq!(
            (books, fresh.space(), fresh.panes.len()),
            (vec![("Workspace 2", Some("/code/app-2"))], &Owner::Workbook { id: 1 }, 1)
        );
        // A worktree that could be no folder reads as none.
        let mut file = file;
        file.spaces.iter_mut().for_each(|space| space.worktree = space.worktree.as_ref().map(|_| "relative".into()));
        let mut fresh = Model::default();
        fresh.update(restore(file).sent_by(Origin::System));
        assert_eq!(fresh.workbooks.list.iter().map(|b| b.worktree.clone()).collect::<Vec<_>>(), [None]);
    }

    /// More workspaces than the reader takes (#786): the file still reads back. Hidden ones go
    /// first, with their tabs; every one shown stays.
    #[test]
    fn too_many_workspaces_write_a_file_that_reads_back_hidden_ones_left_out_first() {
        let mut m = Model::default();
        for at in 0..300 {
            m.update(Action::WorkbookNew { uid: format!("{at:016x}") });
            // The box its empty workspace opened put aside.
            m.update(Action::ComposeEscape);
            if at < 50 {
                m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
                // Not the user's: theirs closes it.
                m.update(Action::SpaceHide { index: None }.sent_by(Origin::System));
            }
        }
        let file = parse(&write(&m.layout_file(&[], &[], 0))).expect("reads back");
        let hidden = file.spaces.iter().filter(|space| space.hidden).count();
        assert_eq!((file.spaces.len(), hidden), (MAX_SPACES, MAX_SPACES - 251));
        // A tab of a space left out is left out too: it would land in another.
        assert!(file.tabs.iter().all(|saved| saved.space.is_some()));
    }

    /// More tabs than the reader takes (#819): past the cap every workspace written keeps its one
    /// tab, the one on show among them, so a restart loses none of those it keeps.
    #[test]
    fn too_many_tabs_keep_a_tab_of_each_workspace_and_the_one_on_show() {
        let mut m = Model::default();
        for at in 0..300 {
            m.update(Action::WorkbookNew { uid: format!("{at:016x}") });
            m.update(Action::ComposeEscape);
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        }
        // On show: the last workspace, past the cap.
        let on_show = m.space_title(m.space());
        assert_eq!(m.tabs.iter().filter(|tab| tab.id != HOME_TAB).count(), 300);
        let file = parse(&write(&m.layout_file(&[], &[], 0))).expect("reads back");
        let books = file.spaces.iter().filter(|space| space.kind == "workbook").count();
        assert!(file.tabs.len() <= MAX_TABS && file.tabs.len() == books, "{} tabs, {books}", file.tabs.len());
        let (fresh, _) = restored(&m, file, &[], false);
        assert_eq!((fresh.workbooks.list.len(), fresh.space_title(fresh.space())), (books, on_show));
    }

    /// A workspace bound to a task is kept with the task's space: back after a restart, bound,
    /// and its tabs back in it once the task is dismissed.
    #[test]
    fn a_workspace_bound_to_a_task_comes_back_bound() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        m.workbook_rename(1, "Workspace 3");
        m.workbooks.set_worktree(1, Some("/code/app".into()));
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        assert_eq!((m.space(), m.workbooks.bound_to(1)), (&Owner::Task { id: 1 }, Some(1)));
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let task = file.spaces.iter().find(|space| space.kind == "task");
        let saved = task.map(|space| (space.workbook.as_deref(), space.name.as_deref(), space.worktree.as_deref()));
        assert_eq!(saved, Some((Some("00000000000000a1"), Some("Workspace 3"), Some("/code/app"))));
        let (mut r, _) = restored(&m, file.clone(), &[], false);
        let book = r.workbooks.list.iter().map(|b| (b.name.as_str(), b.task, b.worktree.as_deref())).next();
        assert_eq!((book, r.space()), (Some(("Workspace 3", Some(1), Some("/code/app"))), &Owner::Task { id: 1 }));
        r.update(Action::TaskDismiss { id: 1 });
        assert_eq!((r.space(), r.workbooks.bound_to(1)), (&Owner::Workbook { id: 1 }, None));
        // Its task gone by the next run: the space is the workspace's, unbound.
        let (r, _) = restored(&Model::default(), file, &[], false);
        assert_eq!((r.space(), r.workbooks.list.first().and_then(|b| b.task)), (&Owner::Workbook { id: 1 }, None));
    }

    /// An older build's file: a kept workspace's space names it by id alone (its name was in its
    /// own file, which is not read), and a tab names the saved tab it stood for. It reads; the
    /// workspace comes back named as + names one, its tabs in it.
    #[test]
    fn an_older_files_kept_workspace_comes_back_under_a_free_name() {
        let mut m = Model::default();
        for uid in ["00000000000000a1", "00000000000000a2"] {
            m.update(Action::WorkbookNew { uid: uid.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        }
        // The named one after the nameless one: its name is never taken from it.
        m.workbook_rename(1, "ops");
        m.workbook_rename(2, "Workspace 2");
        let mut value: serde_json::Value = serde_json::from_str(&write(&m.layout_file(&[], &[], 0))).unwrap();
        // As an older build wrote it: the kept one with no name, a tab's link, a key it knew.
        for space in value["spaces"].as_array_mut().unwrap() {
            if space["workbook"] == "00000000000000a1" {
                space.as_object_mut().unwrap().remove("name");
            }
        }
        value["tabs"][1]["workbook"] = serde_json::json!({ "id": "00000000000000a2", "tab": 0 });
        value["tabs"][1]["colour"] = serde_json::json!("red");
        let file = parse(&value.to_string()).expect("it reads");
        let extra = &file.tabs[1].tab.extra;
        assert_eq!((extra.get("workbook"), extra.get("colour")), (None, Some(&serde_json::json!("red"))));
        let mut fresh = Model::default();
        fresh.update(restore(file).sent_by(Origin::System));
        assert_eq!(row(&fresh), [("Workspace 3".into(), vec![0]), ("Workspace 2".into(), vec![1])]);
        // A file that does not read is still refused.
        assert!(matches!(parse(&value.to_string().replace("\"spaces\"", "\"spaces\": 7, \"x\"")), Err(Unread::Bad(_))));
    }

    #[test]
    fn an_older_files_first_space_is_a_kept_workspace_named_workspace_and_nothing_is_lost() {
        let mut m = Model::default();
        task(&mut m, "fix zoom");
        let file = parse(BEFORE_HOME).unwrap();
        let (r, effects) = restored(&m, file.clone(), &[], false);
        // Its tabs are a workspace's, where the first space was, folded into one (the empty one
        // adds nothing); Home holds none.
        assert_eq!(row(&r), [("Workspace".to_string(), vec![0]), ("fix zoom".into(), vec![1])]);
        let book = &r.workbooks.list[0];
        assert_eq!((book.name.as_str(), valid(&book.uid)), ("Workspace", true));
        // Selected, as it was, with its tab, its split and its terminals.
        assert_eq!((r.space(), r.tabs[r.active].title.as_str()), (&Owner::Workbook { id: book.id }, "notes"));
        assert!(matches!(&r.layout, Some(Node::Split { ratio, .. }) if (ratio - 0.4).abs() < 0.01), "{:?}", r.layout);
        assert_eq!((r.panes.len(), r.pane(1).and_then(|pane| pane.cwd.as_deref())), (3, Some("/code/app")));
        assert_eq!(effects.iter().filter(|effect| matches!(effect, Effect::Opened(_))).count(), 3);
        // The section the file had open stays shut: a restore (no user's act) opens no overlay.
        assert_eq!((r.tab_panes()[2].len(), r.sidebar()), (0, None));
        // Written again, it names the workspace; read again, the same: no second one is made.
        let again = parse(&write(&r.layout_file(&[], &[], 0))).unwrap();
        let kinds: Vec<&str> = again.spaces.iter().map(|space| space.kind.as_str()).collect();
        assert_eq!((kinds, again.tabs.len(), again.home), (vec!["workspace", "workbook", "task"], 2, false));
        let (twice, _) = restored(&r, again, &[], false);
        assert_eq!((row(&twice), twice.workbooks.list.len()), (row(&r), 1));
        // The task's tab was on show: it is, and the workspace is there beside it.
        let (r, _) = restored(&m, Layout { selected: Some(2), ..file.clone() }, &[], false);
        assert_eq!((r.space(), r.spaces().len()), (&Owner::Task { id: 1 }, 3));
    }

    #[test]
    fn an_older_files_empty_first_space_is_just_home() {
        let mut file = parse(BEFORE_HOME).unwrap();
        file.tabs.remove(0);
        (file.spaces[0].tab, file.spaces[1].tab, file.selected) = (Some(0), Some(1), Some(0));
        let mut m = Model::default();
        task(&mut m, "fix zoom");
        let (r, _) = restored(&m, file.clone(), &[], false);
        // The empty tab was on show: Home is. No workspace is made for nothing.
        assert_eq!(row(&r), [("fix zoom".to_string(), vec![0])]);
        assert_eq!((r.space(), r.workbooks.list.len(), r.home(&[]).is_some()), (&Owner::Home, 0, true));
        // No tab at all: Home alone.
        let (r, _) = restored(&Model::default(), Layout { tabs: Vec::new(), spaces: Vec::new(), ..file }, &[], false);
        assert_eq!((r.tabs.len(), r.spaces().len(), r.workbooks.list.len()), (1, 1, 0));
    }

    #[test]
    fn home_on_show_comes_back_and_a_tab_of_no_space_goes_to_the_workspace_selected_last() {
        let mut m = workspace();
        m.update(Action::SpaceOpen { space: Owner::Home });
        assert_eq!(m.space(), &Owner::Home);
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        assert_eq!((file.home, file.selected, file.tabs.len()), (true, None, 2));
        let (r, _) = restored(&m, file.clone(), &[], false);
        assert_eq!((r.space(), r.tabs.len(), r.layout.is_none()), (&Owner::Home, 3, true));
        assert_eq!(write(&r.layout_file(&[], &[], 0)), write(&file));
        // The task gone: its tab is the selected workspace's, folded into its one tab, and no
        // workspace is made for it.
        let panes = |m: &Model| m.panes.len();
        let mut gone = Model::default();
        gone.update(restore(Layout { home: false, selected: Some(0), ..file.clone() }).sent_by(Origin::System));
        assert_eq!((row(&gone), panes(&gone)), (vec![("Workspace 2".to_string(), vec![0])], panes(&r)));
        // Home on show and no workspace left either: one is made, kept like any other.
        let mut none = Model::default();
        none.update(restore(file).sent_by(Origin::System));
        assert_eq!(row(&none), [("Workspace 2".to_string(), vec![0])]);
        assert_eq!((none.workbooks.list.len(), none.tab_panes()[1].len()), (1, 0));
    }

    #[test]
    fn an_older_files_tabs_go_to_their_tasks_spaces_and_the_rest_to_a_workspace_first() {
        let mut m = Model::default();
        task(&mut m, "one");
        task(&mut m, "two");
        let mut file = Model::default().layout_file(&[], &[], 0);
        let pane = crate::marks::PaneRecord { id: 1, kind: RecordKind::Terminal, cwd: None, extra: Extra::new() };
        let tab = |title: &str, task, panes: Vec<crate::marks::PaneRecord>| SavedTab {
            tab: TabRecord {
                title: title.into(),
                task,
                focused: None,
                folder: None,
                layout: panes.first().map(|pane| Node::Leaf(pane.id)),
                panes,
                stacks: Vec::new(),
                extra: Extra::new(),
            },
            marks: Vec::new(),
            settings: None,
            space: None,
            placed: None,
            auto: None,
        };
        let none = Vec::new;
        file.tabs = vec![
            tab("b", Some(2), none()),
            tab("c", Some(1), none()),
            tab("d", Some(2), none()),
            tab("a", None, vec![pane]),
            tab("e", Some(7), none()),
        ];
        (file.spaces, file.selected, file.home) = (Vec::new(), Some(2), false);
        let (r, _) = restored(&m, file, &[], false);
        // Each space's tabs fold into one; "d" was on show, so its space is.
        let order: Vec<&str> = r.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!((order, r.space()), (vec!["a", "b", "c", "Welcome"], &Owner::Task { id: 2 }));
        let spaces = [("Workspace", vec![0]), ("two", vec![1]), ("one", vec![2])];
        assert_eq!(row(&r), spaces.map(|(name, tabs)| (name.to_string(), tabs)));
    }

    #[test]
    fn a_workspaces_tasks_and_the_one_in_front_come_back() {
        let mut m = workspace();
        for line in ["second", "third"] {
            m.update(Action::OpenCompose { text: line.into() });
            m.update(Action::ComposeWorktree { new: Some(false) });
            m.update(Action::ComposeEnter);
        }
        m.update(Action::TalkFront { task: 2 });
        let of = Owner::Task { id: 1 };
        assert_eq!((m.members(&of), m.front(&of)), (vec![1, 2, 3], Some(2)));
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        assert_eq!((&file.spaces[2].tasks, file.spaces[2].front), (&vec![2, 3], Some(2)));
        let (r, _) = restored(&m, file.clone(), &[], false);
        assert_eq!((r.members(&of), r.front(&of), r.tab_task()), (vec![1, 2, 3], Some(2), Some(2)));
        assert_eq!(r.talk.as_ref().map(|talk| &talk.task), Some(&Subject::Task(2)));
        // As the file was, the front conversation back in its pane (written empty), focused.
        let mut kept = file.clone();
        kept.tabs[1].tab.focused = Some(1);
        assert_eq!(write(&r.layout_file(&[], &[], 0)), write(&kept));
        // A task of the file that is gone, or in two spaces, is left out.
        let mut odd = file;
        odd.spaces[2].tasks = vec![3, 2, 3, 8, 1, 2];
        let (r, _) = restored(&m, odd, &[], false);
        assert_eq!((r.members(&of), r.front(&of)), (vec![1, 3, 2], Some(2)));
    }

    #[test]
    fn the_row_comes_back_with_its_hidden_spaces_and_each_ones_last_tab() {
        let mut m = workspace();
        m.update(Action::NewTab); // a second tab in the task's focused pane
        m.update(Action::SpaceSelect { index: 0 });
        m.update(Action::SpaceHide { index: Some(1) });
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let kinds: Vec<(&str, bool, Option<usize>)> =
            file.spaces.iter().map(|space| (space.kind.as_str(), space.hidden, space.tab)).collect();
        // Home, which has no tab, the workspace and the task's space.
        assert_eq!(kinds, [("workspace", false, None), ("workbook", false, Some(0)), ("task", true, Some(1))]);
        let (mut r, _) = restored(&m, file.clone(), &[], false);
        assert_eq!(write(&r.layout_file(&[], &[], 0)), write(&file));
        assert_eq!((r.shown_spaces().len(), r.talk.is_none()), (1, true));
        // Opened again, it shows its tab, its pane's tabs kept, its chat open.
        r.update(Action::TaskTalk { id: 1 });
        assert_eq!((r.active, r.talk.as_ref().map(|talk| talk.open)), (1, Some(true)));
        assert_eq!(r.stacks.iter().map(|stack| stack.tabs.len()).collect::<Vec<_>>(), [2, 2]);
        // A space of a kind this build does not know, or a task gone: its tab is the selected
        // workspace's, folded into its one tab, every pane kept.
        let mut odd = file;
        odd.spaces[2].kind = "garden".into();
        let (r, _) = restored(&m, odd, &[], false);
        let books = r.space_tabs(&Owner::Workbook { id: 1 }).len();
        assert_eq!((r.spaces().len(), r.tabs.len(), books, r.panes.len()), (2, 2, 1, m.panes.len()));
    }

    #[test]
    fn a_workspace_comes_back_as_it_was_and_no_conversation_starts() {
        let m = workspace();
        let cwds = vec![(1, "/code/app".to_string()), (2, "/code/web".to_string())];
        let file = parse(&write(&m.layout_file(&cwds, &[], 500))).unwrap();
        assert_eq!((file.tabs.len(), file.selected, file.section), (2, Some(1), Some(Section::Tasks)));
        assert_eq!(file.drawer.task, Some(1));
        let (r, effects) = restored(&m, file, &[], false);
        // The workspace's tab first, its pane's tabs kept; then the task's space; Home's own tab after all.
        let (tab, book) = (|title: &str, of| (title.to_string(), of), Owner::Workbook { id: 1 });
        let task = tab("fix zoom", Owner::Task { id: 1 });
        assert_eq!(titles(&r), [tab("Tab 1", book), task, tab("Welcome", Owner::Home)]);
        assert_eq!(r.stacks.iter().map(|stack| stack.tabs.len()).collect::<Vec<_>>(), [2]);
        // The section stays shut: a restore (no user's act) opens no overlay.
        assert_eq!((r.tab_task(), r.active, r.sidebar()), (Some(1), 1, None));
        // As written, but the section, shut; the conversation back in its pane (written empty), focused.
        let mut shut = m.layout_file(&cwds, &[], 0);
        (shut.section, shut.tabs[1].tab.focused) = (None, Some(1));
        assert_eq!(write(&r.layout_file(&[], &[], 0)), write(&shut));
        // The split's ratio, and each terminal's directory.
        let first = r.tabs[0].layout.as_ref();
        assert!(matches!(first, Some(Node::Split { ratio, .. }) if (ratio - 0.5).abs() > 0.01), "{first:?}");
        let dirs: Vec<&str> = r.panes.iter().filter_map(|pane| pane.cwd.as_deref()).collect();
        assert_eq!(dirs, ["/code/app", "/code/web"]);
        // The task's conversation is in its pane again, with no agent and no keys.
        let talk = r.talk.as_ref().unwrap();
        assert_eq!((&talk.task, talk.open, talk.keys), (&Subject::Task(1), true, false));
        assert!(r.talk_pane(&Subject::Task(1)).is_some());
        assert!(r.agents.is_empty());
        // The view the user picked for its conversation comes back with it.
        let mut picked = workspace();
        picked.restore_views(vec![(1, crate::transcript::View::Terminal), (99, crate::transcript::View::Native)]);
        let file = parse(&write(&picked.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.drawer.views, [(1, crate::transcript::View::Terminal)], "a task that is gone is not kept");
        let (back, _) = restored(&picked, file, &[], false);
        assert_eq!(back.talk_view(&Subject::Task(1)), crate::transcript::View::Terminal);
        // So does the dial the user opened on its ended agent.
        let mut opened = workspace();
        opened.restore_dials(vec![(1, false), (99, true)]);
        let file = parse(&write(&opened.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.drawer.dials, [(1, false)], "a task that is gone is not kept");
        let (back, _) = restored(&opened, file, &[], false);
        assert!(!back.dial_collapsed(&Subject::Task(1)) && workspace().dial_collapsed(&Subject::Task(1)));
        // And a task the user put away stays off the rail and out of front.
        let mut away = workspace();
        away.update(Action::TaskDone { id: 1 });
        let file = parse(&write(&away.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.drawer.away, [1]);
        let (back, _) = restored(&away, file, &[], false);
        assert!(back.put_away(1) && back.rail().is_empty() && back.front(&Owner::Task { id: 1 }).is_none());
        // A snooze for a time keeps its time across a restart: off the rail until then.
        let mut timed = workspace();
        timed.restore_snoozes(vec![(1, 9_000_000), (99, 9_000_000)]);
        let file = parse(&write(&timed.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.drawer.snoozed, [(1, 9_000_000)], "a task that is gone is not kept");
        let (back, _) = restored(&timed, file, &[], false);
        assert_eq!((back.put_away(1), back.snooze_until(1)), (true, Some(9_000_000)));
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::StartAgent { .. } | Effect::ReadSession { .. })));
        // The app pane waits for its window: no app is started for it.
        let hosts: Vec<&Effect> = effects.iter().filter(|e| matches!(e, Effect::HostWindow { .. })).collect();
        assert!(matches!(hosts[..], [Effect::HostWindow { launch: false, into: Some(_), .. }]), "{hosts:?}");
    }

    /// An agent that ran at quit is gone on with at the next start, once nothing else has its
    /// session; one stopped before the quit is not.
    #[test]
    fn an_agent_that_ran_at_quit_is_resumed_at_the_next_start() {
        const ID: &str = "0d6f2c1e-7b1a-4c2e-9f3a-1b2c3d4e5f60";
        let mut m = Model::default();
        task(&mut m, "fix zoom");
        m.update(Action::TaskTalk { id: 1 });
        assert!(m.update(Action::TalkStart).iter().any(|e| matches!(e, Effect::StartAgent { .. })));
        let started = Action::AgentStarted { task: Subject::Task(1), session: Some(ID.into()), at: 1 };
        m.update(started.sent_by(Origin::System));
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        assert_eq!(file.drawer.running, [1]);
        let read = Effect::ReadSession { runner: "claude".into(), id: ID.into(), past: true };
        let found = |held: bool| {
            let at = serde_json::json!({ "runner": "claude", "id": ID, "cwd": "/code/app", "repo": "/code/app", "active": false, "held": held });
            serde_json::from_value::<crate::sessions::Found>(at).unwrap()
        };
        let app = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        let back = |m: &Model| {
            let (mut back, effects) = restored(m, file.clone(), &[], false);
            back.update(Action::SetRepos { repos: vec![app.clone()] });
            (back, effects)
        };
        let answer = |found| {
            Action::SessionRead { runner: "claude".into(), id: ID.into(), found, past: Vec::new() }
                .sent_by(Origin::System)
        };
        // Not on restore: at the first tick, the session read first; idle, it is gone on with.
        let (mut r, effects) = back(&m);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. } | Effect::ReadSession { .. })));
        assert_eq!(r.update(Action::Tick { now: 5_000 }.sent_by(Origin::System)), [read.clone()]);
        assert!(r.update(Action::Tick { now: 6_000 }.sent_by(Origin::System)).is_empty(), "once");
        assert_eq!(r.running_tasks(), [1], "kept while it is read");
        let resumed = r.update(answer(Some(found(false))));
        assert!(
            matches!(&resumed[..], [Effect::StartAgent { start: crate::agents::Start::Resume { session, .. }, cwd: Some(cwd), .. }] if session == ID && cwd == "/code/app"),
            "{resumed:?}"
        );
        // Held by a live process (the user's terminal took it), or not found: left alone.
        for unsure in [Some(found(true)), None] {
            let (mut r, _) = back(&m);
            r.update(Action::Tick { now: 5_000 }.sent_by(Origin::System));
            assert!(r.update(answer(unsure)).is_empty());
        }
        // A Codex task's too: it records no live holder, but the task is ottospace's own.
        let (mut r, _) = back(&m);
        if let Some(link) = r.tasks.list[0].session.as_mut() {
            link.runner = "codex".into();
        }
        let read = Effect::ReadSession { runner: "codex".into(), id: ID.into(), past: true };
        assert_eq!(r.update(Action::Tick { now: 5_000 }.sent_by(Origin::System)), [read]);
        let mut idle = found(false);
        idle.runner = "codex".into();
        let codex = Action::SessionRead { runner: "codex".into(), id: ID.into(), found: Some(idle), past: Vec::new() };
        let resumed = r.update(codex.sent_by(Origin::System));
        assert!(
            matches!(
                &resumed[..],
                [Effect::StartAgent {
                    start: crate::agents::Start::Resume { runner: crate::runner::RunnerId::Codex, .. },
                    ..
                }]
            ),
            "{resumed:?}"
        );
        // Stopped before the quit, exited or not yet: not kept, not resumed.
        m.update(Action::TaskStop { id: Subject::Task(1) });
        assert!(parse(&write(&m.layout_file(&[], &[], 0))).unwrap().drawer.running.is_empty());
        m.update(Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::System));
        assert!(parse(&write(&m.layout_file(&[], &[], 0))).unwrap().drawer.running.is_empty());
    }

    /// Gone on with at the next start, its earlier turns are on show again: read from its file
    /// before the resume, above it, not "in its file".
    #[test]
    fn an_agent_resumed_at_the_next_start_shows_its_earlier_turns() {
        use crate::transcript::{Entry, Event, Notice, Text};
        const ID: &str = "0d6f2c1e-7b1a-4c2e-9f3a-1b2c3d4e5f60";
        let mut m = Model::default();
        task(&mut m, "fix zoom");
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::TalkStart);
        m.update(
            Action::AgentStarted { task: Subject::Task(1), session: Some(ID.into()), at: 1 }.sent_by(Origin::System),
        );
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let (mut r, _) = restored(&m, file, &[], false);
        r.update(Action::SetRepos {
            repos: vec![crate::repos::Repo {
                name: "app".into(),
                path: "/code/app".into(),
                branch: None,
                worktrees: vec![],
            }],
        });
        let read = Effect::ReadSession { runner: "claude".into(), id: ID.into(), past: true };
        assert_eq!(r.update(Action::Tick { now: 5_000 }.sent_by(Origin::System)), [read]);
        let found = serde_json::json!({ "runner": "claude", "id": ID, "cwd": "/code/app", "repo": "/code/app", "active": false, "held": false });
        let found = serde_json::from_value::<crate::sessions::Found>(found).ok();
        let past = vec![
            Event::WatchFromStart,
            Event::UserText { text: Text::new("fix the zoom"), images: Vec::new() },
            Event::Text { text: Text::new("on it") },
            // A call cut at the quit: its file never ended it.
            Event::ToolStart {
                id: "t1".into(),
                parent: None,
                tool: "Bash".into(),
                station: crate::activity::Station::Shell,
                label: "cargo test".into(),
                detail: Text::default(),
                diff: None,
                gist: None,
            },
            Event::CaughtUp,
        ];
        // Only ottospace's own reader says what a file holds.
        let read = Action::SessionRead { runner: "claude".into(), id: ID.into(), found, past };
        assert_eq!(r.update(read.clone().sent_by(Origin::Socket)), []);
        assert!(r.chat(&Subject::Task(1)).is_none_or(|chat| chat.transcript.items().len() == 0));
        let resumed = r.update(read.sent_by(Origin::System));
        assert!(matches!(&resumed[..], [Effect::StartAgent { .. }]), "{resumed:?}");
        r.update(Action::AgentStarted { task: Subject::Task(1), session: None, at: 6_000 }.sent_by(Origin::System));
        let entries: Vec<&Entry> =
            r.chat(&Subject::Task(1)).expect("its chat").transcript.items().map(|i| &i.entry).collect();
        assert!(
            matches!(
                entries[..],
                [
                    Entry::User { .. },
                    Entry::Assistant { .. },
                    Entry::Tool { state: crate::transcript::Call::Failed, .. },
                    Entry::Notice(Notice::Resumed { here: true, .. })
                ]
            ),
            "the cut call ended, not running: {entries:?}"
        );
        // Its turns on show already: not read again.
        r.update(Action::TaskStop { id: Subject::Task(1) });
        r.update(Action::AgentExited { task: Subject::Task(1) }.sent_by(Origin::System));
        assert!(!r.chat_unread(&Subject::Task(1)));
    }

    #[test]
    fn the_file_keeps_no_title_and_no_terminal_text_when_none_is_to_be_kept() {
        let m = workspace();
        let history = History { lines: vec!["TOKEN-ish".into()], command: Some("npm run dev".into()), saved: 1 };
        let none = write(&m.layout_file(&[], &[(1, history.clone())], 0));
        assert!(!none.contains("TOKEN-ish") && !none.contains("npm run dev") && !none.contains("history"), "{none}");
        let kept = write(&m.layout_file(&[], &[(1, history)], 500));
        assert!(kept.contains("TOKEN-ish") && kept.contains("npm run dev"));
        assert!(!kept.contains("alice") && kept.contains("com.slack"));
        // The exception: a slot's pattern, the user's own, cut down from the title (slots.md §4).
        let mut m = m;
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::App { .. })).map(|p| p.id).unwrap_or_default();
        let select = crate::rules::Selector { title: Some("*the plan*".into()), ..Default::default() };
        m.update(Action::SlotMake { pane, pid: 1, slot: crate::slot::Slot { select, ..Default::default() } });
        let slot = write(&m.layout_file(&[], &[], 0));
        assert!(slot.contains("*the plan*") && !slot.contains("alice"), "{slot}");
    }

    /// A done task's workspace closes by itself, not one whose app pane waits for its window.
    #[test]
    fn a_done_tasks_workspace_restored_waits_for_its_app() {
        for app in [false, true] {
            let mut m = Model::default();
            task(&mut m, "fix zoom");
            m.update(Action::TaskTalk { id: 1 });
            if app {
                let (bundle, name) = (Some("com.slack".into()), "Slack".into());
                split(&mut m, Right, Kind::App { window: 9, title: "Slack".into(), bundle, name });
            }
            m.tasks.set_state(1, State::Done);
            m.update(Action::SpaceOpen { space: Owner::Home });
            let (r, _) = restored(&m, m.layout_file(&[], &[], 0), &[], false);
            let of = Owner::Task { id: 1 };
            assert!(r.spaces().iter().any(|space| space.of == of));
            assert_eq!(r.spent_spaces(), if app { vec![] } else { vec![of] });
        }
    }

    #[test]
    fn a_terminal_shows_its_history_and_one_in_a_directory_gone_starts_at_home() {
        let m = workspace();
        let history = History { lines: vec!["built".into()], command: Some("npm run dev".into()), saved: 1 };
        let file = m.layout_file(&[(1, "/gone".into())], &[(1, history)], 500);
        let (r, effects) = restored(&m, file, &["/gone"], false);
        // The workspace's tabs come first: its first terminal is pane 1.
        assert_eq!(r.pane(1).and_then(|pane| pane.cwd.as_deref()), Some("/Users/me"));
        let at = effects.iter().position(|effect| *effect == Effect::Opened(1)).unwrap();
        let shown = effects[at..].iter().find_map(|effect| match effect {
            Effect::History { pane: 1, history } => Some(history.command.clone()),
            _ => None,
        });
        assert_eq!(shown, Some(Some("npm run dev".into())));
    }

    #[test]
    fn a_tampered_file_runs_nothing_and_one_that_is_unsound_or_newer_is_not_read() {
        let m = workspace();
        let mut file = m.layout_file(&[], &[], 0);
        let tampered = serde_json::json!({"lines": ["\u{1b}]0;x\u{7}ok"], "command": "rm -rf ~\nreboot", "saved": 1});
        file.tabs[0].tab.panes[0].extra.insert("history".into(), tampered);
        file.tabs[0].tab.panes[0].extra.insert("command".into(), "reboot".into());
        let read = parse(&write(&file)).unwrap();
        let (_, effects) = restored(&m, read, &[], false);
        let history = effects.iter().find_map(|effect| match effect {
            Effect::History { history, .. } => Some(history.clone()),
            _ => None,
        });
        assert_eq!(history.map(|h| (h.lines, h.command)), Some((vec!["ok".to_string()], None)));
        // A directory that is not absolute, a newer build's file, not JSON, an old version.
        let mut relative = m.layout_file(&[], &[], 0);
        relative.tabs[0].tab.panes[0].cwd = Some("../etc".into());
        assert!(matches!(parse(&write(&relative)), Err(Unread::Bad(_))));
        assert_eq!(parse(r#"{"version": 2, "tabs": "anything"}"#), Err(Unread::Newer(2)));
        assert!(matches!(parse("{"), Err(Unread::Bad(_))));
        assert!(matches!(parse(r#"{"version": 0}"#), Err(Unread::Bad(_))));
    }

    #[test]
    fn a_tab_of_a_task_that_is_gone_is_a_tab_of_no_task_and_restore_goes_only_into_a_fresh_model() {
        let m = workspace();
        let file = m.layout_file(&[], &[], 0);
        let mut fresh = Model::default();
        fresh.update(restore(file.clone()).sent_by(Origin::System));
        // Nor of a workspace that is not kept: both are one new workspace's, one tab, every pane kept.
        assert_eq!(fresh.tabs.iter().filter(|tab| tab.space.task().is_some()).count(), 0);
        assert_eq!(fresh.space_tabs(&Owner::Workbook { id: 1 }).len(), 1);
        let panes = file.tabs.iter().map(|saved| saved.tab.panes.len()).sum::<usize>();
        assert_eq!((fresh.tabs.len(), fresh.talk.is_none(), fresh.panes.len()), (2, true, panes));
        // Not over a workspace in use, nor from a client.
        let mut used = workspace();
        let before = titles(&used);
        used.update(restore(file.clone()).sent_by(Origin::System));
        assert_eq!(titles(&used), before);
        let mut fresh = Model::default();
        fresh.update(restore(file).sent_by(Origin::Socket));
        assert_eq!(fresh.tabs.len(), 1);
    }

    #[test]
    fn a_task_with_no_tab_gets_none_and_the_tab_on_show_comes_back() {
        let mut m = workspace();
        task(&mut m, "later");
        m.update(Action::SelectTab { index: 0 });
        let file = m.layout_file(&[], &[], 0);
        let (r, _) = restored(&m, file, &[], false);
        assert_eq!((r.tabs.len(), r.tabs.iter().any(|tab| tab.space == Owner::Task { id: 2 })), (3, false));
        assert_eq!((r.tabs[r.active].title.as_str(), &r.tabs[r.active].space), ("Tab 1", &Owner::Workbook { id: 1 }));
    }

    /// ⌘T's tab (one empty pane, in the focused pane) comes back as it was; the open section does
    /// not: a restore (no user's act) opens no overlay.
    #[test]
    fn an_empty_tab_comes_back_and_the_open_section_does_not() {
        let mut m = workspace();
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 1 } });
        m.update(Action::NewEmptyTab);
        m.update(Action::ToggleSection { section: Section::Tasks });
        let (r, _) = restored(&m, m.layout_file(&[], &[], 0), &[], false);
        let pane = r.focused.and_then(|id| r.pane(id)).map(|pane| pane.kind.clone());
        let tabs = |m: &Model| m.stacks.iter().map(|stack| stack.tabs.len()).collect::<Vec<_>>();
        assert_eq!((r.tabs.len(), r.active, tabs(&r), pane), (m.tabs.len(), m.active, tabs(&m), Some(Kind::Empty)));
        assert_eq!((m.sidebar(), r.sidebar()), (Some(Section::Tasks), None));
    }

    /// A file of a build with the Workspaces section, open: it reads, with none open.
    #[test]
    fn a_section_this_build_has_not_is_none() {
        let mut file = serde_json::to_value(workspace().layout_file(&[], &[], 0)).expect("json");
        file["section"] = "workbook".into();
        assert_eq!(parse(&file.to_string()).map(|layout| layout.section), Ok(None));
        file["section"] = "tasks".into();
        assert_eq!(parse(&file.to_string()).map(|layout| layout.section), Ok(Some(Section::Tasks)));
        file["section"] = 42.into();
        assert!(parse(&file.to_string()).is_err());
    }

    #[test]
    fn marks_stand_for_their_tabs_and_panes_again() {
        let mut m = workspace();
        let mark = |of, uid: &str| Action::MarkAdd {
            of,
            name: Some(uid.into()),
            key: None,
            uid: uid.into(),
            cwds: Vec::new(),
        };
        m.update(mark(MarkOf::Tab(None), "m1"));
        m.update(mark(MarkOf::Pane(Some(2)), "m2"));
        let file = m.layout_file(&[], &[], 0);
        let mut fresh = Model::default();
        fresh.update(Action::RestoreTasks { tasks: m.tasks.list.clone(), floor: 9 }.sent_by(Origin::System));
        fresh.update(Action::RestoreMarks { marks: m.marks.list.clone(), extra: Extra::new() }.sent_by(Origin::System));
        fresh.update(restore(file).sent_by(Origin::System));
        let open: Vec<(bool, Option<PaneId>)> = fresh.mark_rows().iter().map(|row| (row.open, row.pane)).collect();
        // Pane 2, kept behind a tab, is numbered after the panes on show: 5, the same terminal.
        assert_eq!(open, [(true, None), (true, Some(5))]);
        assert!(fresh.pane(5).is_some_and(|pane| pane.kind == Kind::Terminal) && fresh.stacked_behind(5));
    }

    /// A tab mark's panes stay their own records over a restart, swapped too: a level picked
    /// after it is kept on its window's record. A file of an older build maps them by place. Two
    /// windows of one app, which the file cannot tell apart, keep none (#592).
    #[test]
    fn a_tab_marks_panes_stay_their_records_over_a_restart() {
        use crate::agent_mode::{KEY, Level};
        let app = |window, title: &str, name: &str| Kind::App {
            window,
            title: title.into(),
            bundle: None,
            name: name.into(),
        };
        // (swapped, an older build's file): whether Slack's record keeps the level.
        for (swapped, older, slack) in [(true, false, true), (true, true, false), (false, true, true)] {
            let mut m = Model::default();
            for (window, title, name) in [(1, "Private", "Mail"), (2, "Work", "Mail"), (3, "general", "Slack")] {
                m.update(Action::Open { kind: app(window, title, name), axis: Right, beside: None });
            }
            let uid = "m1".into();
            m.update(Action::MarkAdd { of: MarkOf::Tab(None), name: None, key: None, uid, cwds: Vec::new() });
            if swapped {
                m.update(Action::SwapDir { dir: crate::layout::Dir::Left });
            }
            let mut file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
            if older {
                file.tabs.iter_mut().flat_map(|saved| &mut saved.marks).for_each(|link| link.panes.clear());
            }
            let marks = marks::parse(&marks::write(&m.marks.list, &Extra::new())).unwrap().marks;
            let mut fresh = Model::default();
            fresh.update(Action::RestoreMarks { marks, extra: Extra::new() }.sent_by(Origin::System));
            fresh.update(restore(file).sent_by(Origin::System));
            // Each pane gets the window at its place before the restart, and is set Off.
            let before = m.tab_leaves().swap_remove(0);
            for (pane, was) in fresh.tab_leaves().swap_remove(0).into_iter().zip(before) {
                let kind = m.pane(was).map(|open| open.kind.clone()).unwrap_or(Kind::Empty);
                fresh.update(Action::Fill { pane, kind }.sent_by(Origin::Socket));
                fresh.update(Action::AgentLevel { pane: Some(pane), level: Level::Off });
            }
            let Target::Tab(record) = &fresh.marks.list[0].target else { panic!("a tab mark") };
            let kept: Vec<bool> = record.panes.iter().map(|pane| pane.extra.contains_key(KEY)).collect();
            assert_eq!(kept, [false, false, slack], "swapped {swapped}, older {older}");
        }
    }

    /// A terminal's level the user picked comes back with it over a restart; one not picked is not kept.
    #[test]
    fn a_terminals_kept_level_comes_back() {
        use crate::agent_mode::{KEY, Level};
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let private = m.focused.unwrap_or_default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::AgentLevel { pane: Some(private), level: Level::Off });
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let kept = file.tabs.iter().flat_map(|saved| &saved.tab.panes).filter(|pane| pane.extra.contains_key(KEY));
        assert_eq!(kept.count(), 1);
        let (r, _) = restored(&m, file, &[], false);
        let mut levels: Vec<Level> = r.agent.panes.values().map(|grant| grant.level).collect();
        levels.sort();
        assert_eq!(levels, [Level::Off, Level::See]);
    }

    /// A terminal's level picked after a restart is its tab mark's too.
    #[test]
    fn a_tab_marks_terminal_keeps_a_level_picked_after_a_restart() {
        use crate::agent_mode::Level;
        let mut m = Model::default();
        for _ in 0..2 {
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        }
        m.update(Action::MarkAdd { of: MarkOf::Tab(None), name: None, key: None, uid: "m1".into(), cwds: Vec::new() });
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let marks = marks::parse(&marks::write(&m.marks.list, &Extra::new())).unwrap().marks;
        let mut fresh = Model::default();
        fresh.update(Action::RestoreMarks { marks, extra: Extra::new() }.sent_by(Origin::System));
        fresh.update(restore(file).sent_by(Origin::System));
        let second = fresh.tab_leaves()[0][1];
        fresh.update(Action::AgentLevel { pane: Some(second), level: Level::Off });
        let Target::Tab(record) = &fresh.marks.list[0].target else { panic!("a tab mark") };
        let kept: Vec<Option<Level>> = record.panes.iter().map(|pane| pane.kept_level()).collect();
        assert_eq!(kept, [None, Some(Level::Off)]);
    }

    /// Over a restart only a level the user picked is kept, and read back it is the pane's again
    /// once a window of the same app fills it, whoever fills it. Unpicked panes are at the default.
    #[test]
    fn a_kept_level_comes_back_to_a_window_of_the_same_app() {
        use crate::agent_mode::{KEY, Level};
        let mut m = Model::default();
        let app = |window, name: &str| Kind::App { window, title: String::new(), bundle: None, name: name.into() };
        m.update(Action::Open { kind: app(1, "Mail"), axis: Right, beside: None });
        m.update(Action::Open { kind: app(2, "Slack"), axis: Right, beside: None });
        let slack = m.focused.unwrap_or_default();
        m.update(Action::AgentLevel { pane: Some(slack), level: Level::Off });
        assert_eq!(m.agent.level(1), Level::Act, "the default, not picked");
        let file = parse(&write(&m.layout_file(&[], &[], 0))).unwrap();
        let name = |pane: &marks::PaneRecord| match &pane.kind {
            RecordKind::App { name, .. } => name.clone(),
            _ => String::new(),
        };
        let kept = |file: &Layout| -> Vec<(String, serde_json::Value)> {
            let panes = file.tabs.iter().flat_map(|saved| saved.tab.panes.iter());
            panes.filter_map(|pane| Some((name(pane), pane.extra.get(KEY)?.clone()))).collect()
        };
        let off = serde_json::json!({ "level": "off" });
        assert_eq!(kept(&file), [("Slack".to_string(), off.clone())]);
        let waiting = |effects: &[Effect], app: &str| {
            let into = effects.iter().find_map(|effect| match effect {
                Effect::HostWindow { name, into: Some(pane), .. } if name == app => Some(*pane),
                _ => None,
            });
            into.unwrap_or_default()
        };
        // An older record's `task` is read and ignored.
        let mut older = file.clone();
        for pane in older.tabs.iter_mut().flat_map(|saved| saved.tab.panes.iter_mut()) {
            if pane.extra.contains_key(KEY) {
                pane.extra.insert(KEY.into(), serde_json::json!({ "level": "off", "task": 99 }));
            }
        }
        for file in [file.clone(), older] {
            let (mut r, effects) = restored(&m, file, &[], false);
            let (back, mail) = (waiting(&effects, "Slack"), waiting(&effects, "Mail"));
            assert_eq!(kept(&r.layout_file(&[], &[], 0)), [("Slack".to_string(), off.clone())], "kept while waiting");
            for (name, window, origin) in [("Slack", 12, Origin::Socket), ("Mail", 11, Origin::System)] {
                r.update(Action::Fill { pane: waiting(&effects, name), kind: app(window, name) }.sent_by(origin));
            }
            assert_eq!((r.agent.level(back), r.agent.level(mail)), (Level::Off, Level::Act));
            assert_eq!(kept(&r.layout_file(&[], &[], 0)), [("Slack".to_string(), off.clone())]);
        }
        // Another app's window in the waiting pane: the default, nothing kept.
        let (mut r, effects) = restored(&m, file, &[], false);
        let waits = waiting(&effects, "Slack");
        r.update(Action::Fill { pane: waits, kind: app(13, "Notes") }.sent_by(Origin::System));
        assert_eq!(r.agent.level(waits), Level::Act);
        assert_eq!(kept(&r.layout_file(&[], &[], 0)), []);
    }

    /// The file cannot tell two windows of one app apart, and either may fill either pane: both
    /// come back at the stricter level, never the other's more open one (#820).
    #[test]
    fn two_windows_of_one_app_come_back_at_the_stricter_level() {
        use crate::agent_mode::Level;
        let app = |window, name: &str| Kind::App { window, title: String::new(), bundle: None, name: name.into() };
        // Mail A's pick, Mail B's (None: the default, Act), Slack's.
        for (a, b) in [(Some(Level::Off), Some(Level::Act)), (Some(Level::See), None)] {
            let mut m = Model::default();
            for (window, name) in [(1, "Mail"), (2, "Mail"), (3, "Slack")] {
                m.update(Action::Open { kind: app(window, name), axis: Right, beside: None });
            }
            let panes = m.tab_leaves().swap_remove(0);
            for (pane, level) in panes.iter().zip([a, b, Some(Level::Act)]) {
                if let Some(level) = level {
                    m.update(Action::AgentLevel { pane: Some(*pane), level });
                }
            }
            let (mut r, _) = restored(&m, parse(&write(&m.layout_file(&[], &[], 0))).unwrap(), &[], false);
            // The windows come back the other way round.
            let back = r.tab_leaves().swap_remove(0);
            for (pane, window) in back.iter().zip([12, 11, 13]) {
                let name = if window == 13 { "Slack" } else { "Mail" };
                r.update(Action::Fill { pane: *pane, kind: app(window, name) }.sent_by(Origin::System));
            }
            let levels: Vec<Level> = back.iter().map(|pane| r.agent.level(*pane)).collect();
            let strict = a.unwrap_or(Level::Act).min(b.unwrap_or(Level::Act));
            assert_eq!(levels, [strict, strict, Level::Act], "{a:?} {b:?}");
        }
    }

    /// A later wait (a tab mark opened) and an earlier one (a restore) of one app take the
    /// stricter level together; an unpicked pane beside a pick is held to it too (#820).
    #[test]
    fn waits_of_one_app_from_two_rebuilds_share_the_stricter_level() {
        use crate::agent_mode::{KEY, Level};
        let mut m = Model::default();
        for _ in 0..3 {
            split(&mut m, Right, Kind::Empty);
        }
        let panes = m.tab_leaves().swap_remove(0);
        assert!(panes.iter().all(|pane| m.pane(*pane).is_some_and(|p| p.kind == Kind::Empty)), "{panes:?}");
        let mail = |level: Option<&str>| {
            let kind = RecordKind::App { bundle: None, name: "Mail".into(), title: String::new(), extra: Extra::new() };
            let extra =
                level.map(|level| (KEY.to_string(), serde_json::json!({ "level": level }))).into_iter().collect();
            PaneRecord { id: 0, kind, cwd: None, extra }
        };
        let (act, off, unpicked) = (mail(Some("act")), mail(Some("off")), mail(None));
        m.wait_for_kept(&[(panes[0], &act), (panes[1], &unpicked)]);
        let level = |m: &Model, pane: PaneId| m.agent.restored.get(&pane).map(|waiting| waiting.level);
        assert_eq!((level(&m, panes[0]), level(&m, panes[1])), (Some(Level::Act), Some(Level::Act)));
        m.wait_for_kept(&[(panes[2], &off)]);
        let levels: Vec<Option<Level>> = panes.iter().map(|pane| level(&m, *pane)).collect();
        assert_eq!(levels, [Some(Level::Off); 3]);
    }

    #[test]
    fn open_on_a_waiting_app_pane_starts_its_app_and_only_for_the_user() {
        let m = workspace();
        let (mut r, effects) = restored(&m, m.layout_file(&[], &[], 0), &[], false);
        let pane = effects.iter().find_map(|effect| match effect {
            Effect::HostWindow { into, .. } => *into,
            _ => None,
        });
        let pane = pane.unwrap();
        assert!(r.update(Action::UnfilledOpen { pane }.sent_by(Origin::Socket)).is_empty());
        let effects = r.update(Action::UnfilledOpen { pane }.sent_by(Origin::User));
        assert!(
            matches!(&effects[..], [Effect::HostWindow { launch: true, name, .. }] if name == "Slack"),
            "{effects:?}"
        );
        let (_, launched) = restored(&m, m.layout_file(&[], &[], 0), &[], true);
        assert!(launched.iter().any(|effect| matches!(effect, Effect::HostWindow { launch: true, .. })));
    }

    #[test]
    fn a_long_row_evened_out_keeps_its_shares_under_a_tenth() {
        let mut m = Model::default();
        for _ in 0..12 {
            split(&mut m, Right, Kind::Terminal);
        }
        m.update(Action::Equalize);
        let before = write(&m.layout_file(&[], &[], 0));
        let (r, _) = restored(&m, parse(&before).unwrap(), &[], false);
        assert_eq!(write(&r.layout_file(&[], &[], 0)), before);
    }

    #[test]
    fn a_change_is_told_once_and_never_after_start_fresh() {
        let mut m = Model::default();
        assert!(m.layout_moved());
        assert!(!m.layout_moved());
        split(&mut m, Right, Kind::Terminal);
        assert!(m.layout_moved());
        assert!(m.update(Action::StartFresh.sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.update(Action::StartFresh), [Effect::ForgetLayout]);
        split(&mut m, Right, Kind::Terminal);
        assert!(!m.layout_moved());
    }

    #[test]
    fn the_settings_tab_comes_back_with_its_file_and_is_the_one_opened_again() {
        let settings = || Action::EditSettings { file: "/o/settings.json".into() };
        let mut m = Model::default();
        split(&mut m, Right, Kind::Terminal);
        m.update(settings());
        let file = m.layout_file(&[], &[], 0);
        let text = write(&file);
        assert!(text.contains("\"settings\": 1") && text.contains("/o/settings.json"), "{text}");
        let read = parse(&text).unwrap();
        assert_eq!(read, file);
        let (mut r, effects) = restored(&m, read.clone(), &[], false);
        let again = r.settings_pane.unwrap_or_default();
        assert!(effects.contains(&Effect::ViewFile { pane: again }), "{effects:?}");
        assert_eq!(r.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Settings", "Welcome"]);
        assert_eq!(r.panes.len(), 2);
        // ⌘, brings it forward: no second one.
        r.update(Action::SpaceOpen { space: Owner::Home });
        assert_eq!((r.update(settings()), r.tabs.len(), r.active), (vec![], 2, 0));
        assert_eq!(r.focused, r.settings_pane);
        // A client restores nothing.
        let mut fresh = Model::default();
        assert!(fresh.update(restore(read).sent_by(Origin::Socket)).is_empty());
    }

    /// An older build's Settings tab was a terminal: a shell, and ⌘, opens the file.
    #[test]
    fn a_settings_mark_on_a_terminal_or_on_no_pane_is_no_settings_tab() {
        let mut m = Model::default();
        split(&mut m, Right, Kind::Terminal);
        let mut file = m.layout_file(&[], &[], 0);
        for mark in [Some(1), Some(99)] {
            file.tabs[0].settings = mark;
            let (r, _) = restored(&m, file.clone(), &[], false);
            assert_eq!((r.settings_pane, r.panes.len()), (None, 1), "{mark:?}");
        }
    }

    #[test]
    fn a_kind_this_build_does_not_know_is_an_empty_pane_not_an_unread_file() {
        let text = r#"{"version": 1, "tabs": [{"title": "t", "layout": {"leaf": 1},
            "panes": [{"id": 1, "kind": {"type": "hologram", "size": 3}}]}]}"#;
        let file = parse(text).unwrap();
        assert_eq!(file.tabs[0].tab.panes[0].kind, RecordKind::Empty);
        let (r, _) = restored(&Model::default(), file, &[], false);
        assert_eq!(r.panes.iter().map(|pane| pane.kind.clone()).collect::<Vec<_>>(), [Kind::Empty]);
        // `marks.json` with one is not read, so it is left alone: nothing of it is lost.
        let marks = r#"{"version": 1, "marks": [{"name": "x", "target": {"pane": {"kind": {"type": "hologram"}}}}]}"#;
        assert!(crate::marks::parse(marks).is_err());
    }
}
