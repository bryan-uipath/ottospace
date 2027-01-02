//! The side rail (`side_rail` flag): a thin rail of ottospace's on a display its main window is
//! not on, always at the edge far from that window. A sliver at rest; the pointer resting at the
//! edge brings it out. ottospace and the rail never share a display: one put on the other's
//! swaps them. With one display, `rail_one_display` has it there, at the right edge. The rules; the shell draws it and reads the pointer. Design: `docs/ai/side-rail/plan.md`.

use serde::{Deserialize, Serialize};

use super::displays::Display;
use super::rail_review::{Reading, Reads, Step};
use super::{Action, Effect, Kind, Model, Origin};
use crate::ax::Frame;
use crate::features::Feature;
use crate::row_menu::MenuOf;
use crate::settings::Installed;
use crate::slot::{Look, Seen};
use crate::window_layout::{self, Layout, Layouts, Plan};

/// Why anyone but the user may not pin or move the rail.
pub const USERS_ALONE: &str = "only the user pins or moves the side rail";
/// Why anyone but the shell may not say where the pointer is.
pub const SHELLS_ALONE: &str = "only Taloplex reads the pointer";

/// The rail's width, and the sliver's at rest, in points.
pub const WIDTH: f64 = 52.;
pub const SLIVER: f64 = 5.;
/// The pointer this near the edge is at it. The far edge stops the pointer: it need not be wide.
const EDGE: f64 = 2.;
/// The grid of every app: its columns, a cell, the room round them, how far from the rail it is and how
/// far down, and the most of the display's height it takes.
pub const GRID_COLUMNS: usize = 5;
pub const GRID_CELL: (f64, f64) = (76., 72.);
pub const GRID_PAD: f64 = 8.;
/// A heading of it: `Recent`, `All apps`.
pub const GRID_HEAD: f64 = 24.;
const GRID_OFF: f64 = 8.;
const GRID_DOWN: f64 = 24.;
const GRID_MOST: f64 = 0.7;
/// A cell of the rail: an app's icon, a button.
pub const CELL: f64 = 38.;
/// A pinned app's panel: its width, the room of its words, a row's height, and its edges.
const MENU_WIDTH: f64 = 320.;
pub const MENU_ROW: f64 = 30.;
pub const MENU_WORDS: f64 = 46.;
pub const MENU_PAD: f64 = 8.;
/// Its map of the display, the room under it, a placed window's row, and the windows left alone: their heading,
/// each one's line, and the most lines.
pub const MENU_MAP: f64 = 140.;
pub const MENU_GAP: f64 = 8.;
/// The line between what it says and its rows, with the room round it.
pub const MENU_RULE: f64 = 17.;
pub const MENU_WINDOW: f64 = 30.;
pub const MENU_HEAD: f64 = 24.;
pub const MENU_LEFT: f64 = 20.;
pub const MENU_LEFT_MOST: usize = 3;
/// At the edge this long, the rail comes out: a pointer passing by does not call it.
pub const DWELL_MS: u64 = 150;
/// Off the rail this long, it goes back in.
pub const LEAVE_MS: u64 = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    #[default]
    Right,
}

/// What happens to the rail. One action (`Action::SideRail`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// Where the pointer is (global, top left origin), at `now` ms of the shell's clock, a button down (`held`)
    /// or not. System's.
    Pointer {
        x: f64,
        y: f64,
        now: u64,
        #[serde(default)]
        held: bool,
    },
    /// Kept out, or let go. The user's.
    Pin,
    /// The open new-task box is drawn on the rail's display, where it was asked for, or back in ottospace's
    /// window. The user's.
    Box { beside: bool },
    /// A pinned app's icon: `app` as `rail_apps` names it, opened if it is not, brought to the front, its
    /// front window filling the rail's display. `bundle`: its id, as installed (`Visual Studio Code` runs as
    /// `Code`). The user's.
    App { app: String, bundle: Option<String> },
    /// As `App`, its windows (`look`) found: by the saved layout nearest them. The user's.
    Snap { app: String, bundle: Option<String>, look: Look },
    /// A pinned app's panel opens beside its icon, `y` down the rail, or closes. The user's.
    Menu { app: String, bundle: Option<String>, y: f64, look: Look },
    /// The open panel's app has these windows now: one opened or closed since. The shell's.
    Seen { look: Look },
    /// Its windows on the rail's display (`look`) are a layout of it, as they lie. The user's.
    Keep { app: String, bundle: Option<String>, look: Look },
    /// Its windows go back where they were before the last click. The user's.
    Back { app: String, bundle: Option<String> },
    /// The layout its open panel shows is gone. The user's.
    Forget { app: String, bundle: Option<String> },
    /// The grid of every app opens beside the rail, or closes. The user's.
    Grid {
        /// The apps last used, by path, the last one first.
        recent: Vec<String>,
    },
    /// The code backdrop (the front workspace's city and changes, over the rail's display, apps on top of it)
    /// opens, comes over the apps on it, or closes. With one display, the panes turn over to it (`code_flip`). The user's.
    Code,
    /// A pane goes to the rail's display, in place of the code, or comes back (`stage`): the one named, else the
    /// focused one. The user's.
    Move { pane: Option<super::PaneId> },
    /// The change read on the code backdrop. The user's.
    Review(Step),
    /// The diff open there was read. The shell's.
    Read { of: Reads, read: crate::viewer::Read },
    /// The uncommitted files of `root` were read (`Model::rail_local_asked`), `head` checked out; none: git
    /// could not. The shell's.
    Local { root: String, head: Option<String>, files: Option<Vec<crate::review::File>>, cut: bool },
    /// The commits of `root`'s change were read (`Model::rail_commits_asked`), for its ask `asking`; none: git could
    /// not. The shell's.
    Commits { root: String, asking: u64, commits: Option<Vec<crate::review::Commit>>, cut: bool, by_pr: bool },
    /// The history was read (`Model::rail_history_asked`); none: git could not. The shell's.
    History { of: super::rail_history::Asked, found: Option<super::rail_history::Found> },
    /// The end of its list is in sight. The shell's.
    HistoryMore,
    /// Task `task`'s machine was looked at (`Model::look_asked`): the commit its worktree is at, here now, and the one
    /// its change is from; or why not. The shell's.
    Looked { task: crate::tasks::TaskId, look: Result<(String, Option<String>), String> },
    /// The callers of its caret's function were found (`Model::rail_links_asked`); none: no such one. The shell's.
    Linked { of: super::rail_uses::Of, change: u64, links: Option<super::rail_uses::Links> },
    /// A checkout's change was read for the list of them (`Model::rail_places_asked`). The shell's.
    Counted { path: String, lines: Option<super::rail_places::Lines> },
    /// An app's window is over the code backdrop, as the shell sees them lie: that is under them all from then on.
    Covered,
    /// The grid or a menu was opened by a key, the pointer elsewhere: it stays until the pointer was on it.
    Kept,
    /// `app` pinned to the rail, or unpinned. The user's.
    PinApp { app: String },
    /// A pinned app dragged to place `to` among them: the top ones show on a rail too short for all. The user's.
    MoveApp { app: String, to: usize },
    /// The rail dropped at a point, ottospace's main window being at `window`. The user's.
    Drop { x: f64, y: f64, window: Frame },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideRail {
    /// Its display's uid; none with one display.
    display: Option<String>,
    /// With one display it is there too (`rail_one_display`).
    one: bool,
    side: Side,
    out: bool,
    pinned: bool,
    /// The open new-task box is beside it (`compose_reset` ends it).
    pub(super) boxed: bool,
    /// Since when the pointer is at the edge (in), or off the rail (out).
    since: Option<u64>,
    /// `Act::Kept`.
    kept: bool,
    /// The displays as last read with their bars shown: while ottospace fills its own, macOS says no
    /// display has any (`docs/ai/fill-display.md`).
    areas: Vec<Display>,
    /// The pinned apps, by name or bundle id (`rail_apps`).
    apps: Vec<String>,
    /// The grid is open, and its apps.
    grid: bool,
    listed: Vec<(Installed, bool)>,
    /// The code backdrop is open, and over the apps on its display.
    pub(super) code: bool,
    pub(super) code_front: bool,
    /// The pane there in its place (`stage`): the code is as closed.
    pub(super) stage: Option<super::PaneId>,
    /// The workspaces whose panes are turned over to it, with no display for a rail (`code_flip`).
    pub(super) here: Vec<super::spaces::Owner>,
    /// This step of the user's goes to a pane (`code_went`).
    pub(super) went: bool,
    /// The change read on it.
    pub(super) reading: Reading,
    /// A pinned app's menu is open.
    menu: Option<Menu>,
    /// Where the user saved each app's windows (`window_layouts`).
    pub(super) layouts: Layouts,
    /// The apps last used as the grid opened, by path; and how many of `listed` they are, its first.
    recent: (Vec<String>, usize),
}

/// A pinned app's menu, open.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub app: String,
    pub bundle: Option<String>,
    /// Its icon's top, down the rail.
    y: f64,
    look: Look,
    /// How many are on the rail's display: what a save goes by.
    pub windows: usize,
    /// They were saved from it.
    pub saved: bool,
}

impl Menu {
    /// Its windows, as last seen.
    pub fn look(&self) -> &Look {
        &self.look
    }
}

/// A row of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuRow {
    /// As a click on its icon.
    Snap,
    /// Their places, as they lie.
    Keep,
    /// Its windows back where they were before the last click.
    Back,
    Forget,
    Unpin,
}

/// The rail as the shell draws it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Shown {
    /// Its display, as `displays` numbers them.
    pub display: usize,
    /// That is the only one, Taloplex's too: no pin, no code or pane of its own under it, no drag.
    pub alone: bool,
    pub side: Side,
    pub out: bool,
    pub pinned: bool,
    /// The new-task box is drawn on its display: it stays out.
    pub boxed: bool,
    /// The grid of every app is open beside it: pinned too, it follows the pointer until that closes.
    pub grid: bool,
    /// A pinned app's menu is open beside it, as the grid.
    pub menu: bool,
    /// The code backdrop is open, and over the apps on its display.
    pub code: bool,
    pub code_front: bool,
    /// The pane there in the code's place (`Act::Move`).
    pub stage: Option<super::PaneId>,
    /// Where it is while out.
    pub frame: Frame,
}

impl Shown {
    /// What is there lies among the apps' windows: a pane stays over those behind it as one comes over it; the code
    /// goes under them all.
    pub fn among(&self) -> bool {
        self.code_front || self.stage.is_some()
    }
}

impl Shown {
    /// It comes and goes with the pointer.
    fn follows(&self) -> bool {
        !self.boxed && (!self.pinned || self.grid || self.menu)
    }
}

/// Where a drop at a point takes the rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Its place in `displays`.
    pub display: usize,
    /// The display's area.
    pub frame: Frame,
    /// ottospace is there: the two swap.
    pub swap: bool,
}

/// The rail's side of display `rail`: the one far from `main`. One above the other, no side is
/// far: it keeps `was`.
fn far_side(rail: Frame, main: Frame, was: Side) -> Side {
    if rail.x + rail.w <= main.x + 1. {
        Side::Left
    } else if main.x + main.w <= rail.x + 1. {
        Side::Right
    } else {
        was
    }
}

/// `window` of display area `from`, at the same place and share of `to`.
fn carried(window: Frame, from: Frame, to: Frame) -> Frame {
    let (sx, sy) = (to.w / from.w, to.h / from.h);
    let (w, h) = ((window.w * sx).clamp(1., to.w), (window.h * sy).clamp(1., to.h));
    let x = (to.x + (window.x - from.x) * sx).clamp(to.x, to.x + to.w - w);
    let y = (to.y + (window.y - from.y) * sy).clamp(to.y, to.y + to.h - h);
    Frame::new(x.round(), y.round(), w.round(), h.round())
}

impl SideRail {
    /// What is open beside it by a click closes.
    fn shut(&mut self) {
        (self.grid, self.menu, self.kept) = (false, None, false);
    }

    /// The settings' `rail_tree`, `rail_city` and `rail_one_display`.
    pub(super) fn read_as(&mut self, settings: &crate::settings::Settings) {
        self.reading.tree = settings.rail_tree.unwrap_or(true);
        self.reading.city = settings.rail_city.unwrap_or(true);
        self.one = settings.rail_one_display.unwrap_or(false);
        // Turned off with the rail out: it is not out the next time.
        if !self.one && self.display.is_none() {
            (self.out, self.since) = (false, None);
            self.shut();
        }
    }

    /// The settings' `rail_apps`: each once, none that is no app's name.
    pub(super) fn pin_apps(&mut self, named: &[String]) {
        let mut apps: Vec<String> = Vec::new();
        for app in named.iter().map(|app| app.trim()).filter(|app| super::desktop::app_named(app)) {
            if !apps.iter().any(|a| a.eq_ignore_ascii_case(app)) {
                apps.push(app.to_string());
            }
        }
        self.apps = apps;
    }
}

impl Model {
    /// The apps pinned to the rail, top first.
    pub fn side_rail_apps(&self) -> &[String] {
        &self.side_rail.apps
    }

    /// What a click on a pinned app's icon does: its window is brought here, or, only panes holding
    /// any, its pane is gone to.
    pub fn side_rail_app(&self, app: String, bundle: Option<String>) -> Action {
        let holds = |kind: &Kind| match (kind, &bundle) {
            (Kind::App { bundle: Some(held), .. }, Some(bundle)) => held.eq_ignore_ascii_case(bundle),
            (Kind::App { bundle, name, .. }, _) => {
                name.eq_ignore_ascii_case(&app) || bundle.as_ref().is_some_and(|b| b.eq_ignore_ascii_case(&app))
            }
            _ => false,
        };
        let held = self.panes.iter().find(|pane| holds(&pane.kind)).map(|pane| pane.id);
        match held.filter(|_| self.desktop_window(&app, bundle.as_deref()).is_none()) {
            Some(pane) => Action::Focus { pane },
            None => Action::SideRail(Act::App { app, bundle }),
        }
    }

    /// The layouts' own spelling of an app: by its bundle id, else as it was named.
    fn side_rail_layout_key(&self, app: &str, bundle: Option<&str>) -> Option<String> {
        let find = |app: &str| self.side_rail.layouts.keys().find(|key| key.eq_ignore_ascii_case(app)).cloned();
        bundle.and_then(find).or_else(|| find(app))
    }

    /// The layouts the user saved of it.
    fn side_rail_layouts(&self, app: &str, bundle: Option<&str>) -> &[Layout] {
        let saved = self.side_rail_layout_key(app, bundle).and_then(|key| self.side_rail.layouts.get(&key));
        saved.map_or(&[], Vec::as_slice)
    }

    /// The windows of `look` a layout is of: those on the desktop, one that floats too (Zoom's
    /// popped-out chat) after the rest, none a pane's. With none on it the app is hidden: all of them.
    fn side_rail_windows<'a>(&self, look: &'a Look) -> Vec<&'a Seen> {
        let mut all = window_layout::windows(look, &self.window_rules);
        all.retain(|seen| !self.holds(seen.window));
        if look.windows.iter().any(|seen| self.frame_of(seen.window).is_some()) {
            all.retain(|seen| self.frame_of(seen.window).is_some());
        }
        // Nothing saved, the first fills the display: never a note kept on top.
        all.sort_by_key(|seen| self.desktop.window(seen.window).is_some_and(|w| w.floats));
        all
    }

    fn side_rail_lies(&self, seen: &Seen) -> bool {
        self.side_rail().is_some_and(|rail| self.display_under(seen.frame) == Some(rail.display))
    }

    /// How many of them a save has a place for.
    fn side_rail_lying(&self, look: &Look) -> usize {
        self.side_rail_windows(look).into_iter().filter(|seen| self.side_rail_lies(seen)).count()
    }

    /// Where each window of `look` goes at a click.
    fn side_rail_plan(&self, app: &str, bundle: Option<&str>, look: &Look) -> Plan {
        let area = self.side_rail_fill().unwrap_or_default();
        window_layout::plan(self.side_rail_layouts(app, bundle), &self.side_rail_windows(look), area)
    }

    /// The open panel's: what its app's icon would do.
    pub fn side_rail_menu_plan(&self) -> Option<Plan> {
        let (menu, _) = self.side_rail_menu()?;
        Some(self.side_rail_plan(&menu.app, menu.bundle.as_deref(), &menu.look))
    }

    /// Where its projector shines: the rail's display beside the rail. And its lamp, that app's icon at the edge.
    pub fn side_rail_projector(&self) -> Option<(Frame, (f64, f64))> {
        let ((menu, _), rail) = (self.side_rail_menu()?, self.side_rail()?);
        let (area, bar) = (self.side_rail_area(rail.display), rail.frame);
        let left = rail.side == Side::Left;
        let over = Frame { x: if left { bar.x + bar.w } else { area.x }, w: area.w - bar.w, ..area };
        Some((over, (if left { over.x } else { over.x + over.w }, bar.y + menu.y + CELL / 2.)))
    }

    /// The open menu of a pinned app, and its rows.
    pub fn side_rail_menu(&self) -> Option<(&Menu, Vec<MenuRow>)> {
        self.side_rail().filter(|rail| rail.menu)?;
        let menu = self.side_rail.menu.as_ref()?;
        let of = (menu.app.as_str(), menu.bundle.as_deref());
        let rows = [
            (MenuRow::Snap, !self.side_rail_windows(&menu.look).is_empty()),
            (MenuRow::Back, self.app_unsnaps(of.0, of.1)),
            (MenuRow::Keep, menu.windows > 0),
            (MenuRow::Forget, self.side_rail_plan(of.0, of.1, &menu.look).saved.is_some()),
            (MenuRow::Unpin, true),
        ];
        Some((menu, rows.into_iter().filter(|(_, on)| *on).map(|(row, _)| row).collect()))
    }

    /// Where it is: beside its icon.
    pub fn side_rail_menu_frame(&self) -> Option<Frame> {
        let (menu, rows) = self.side_rail_menu()?;
        let rail = self.side_rail()?;
        let plan = self.side_rail_menu_plan()?;
        let map = if plan.places.is_empty() { 0. } else { MENU_MAP + MENU_GAP };
        let left = match plan.left.len().min(MENU_LEFT_MOST) {
            0 => 0.,
            lines => MENU_HEAD + lines as f64 * MENU_LEFT,
        };
        let list = plan.places.len() as f64 * MENU_WINDOW + left + MENU_RULE;
        let (at, h) = (rail.frame, MENU_WORDS + map + list + rows.len() as f64 * MENU_ROW + 2. * MENU_PAD);
        let x = if rail.side == Side::Left { at.x + at.w + GRID_OFF } else { at.x - GRID_OFF - MENU_WIDTH };
        let y = (at.y + menu.y).clamp(at.y, (at.y + at.h - h).max(at.y));
        Some(Frame::new(x, y, MENU_WIDTH, h))
    }

    /// No window of `app` is on the desktop: with none installed either, its icon opens nothing.
    pub fn side_rail_app_unseen(&self, app: &str) -> bool {
        self.desktop_window(app, None).is_none()
    }

    /// Where an app fills the rail's display: beside the rail while that is pinned.
    pub(super) fn side_rail_fill(&self) -> Option<Frame> {
        let rail = self.side_rail()?;
        let area = self.side_rail_area(rail.display);
        let inset = if rail.pinned { WIDTH } else { 0. };
        let x = area.x + if rail.side == Side::Left { inset } else { 0. };
        Some(Frame { x, w: area.w - inset, ..area })
    }

    /// Its display, seen or not. The only one is never its own: ottospace, minimized, is to come back to it.
    pub(super) fn side_rail_display(&self) -> Option<usize> {
        let uid = self.side_rail.display.as_ref().filter(|_| self.displays.len() > 1)?;
        self.displays.iter().position(|d| d.uid == *uid)
    }

    /// Display `at`'s area beside its menu bar and Dock.
    fn side_rail_area(&self, at: usize) -> Frame {
        let display = &self.displays[at];
        let same = |d: &&Display| d.uid == display.uid && d.frame == display.frame;
        self.side_rail.areas.iter().find(same).unwrap_or(display).usable()
    }

    /// The Curtain comes down over it: a wait under way ends.
    pub(crate) fn side_rail_covered(&mut self) {
        self.side_rail.since = None;
        self.side_rail.shut();
    }

    /// The rail on a display of its own.
    pub(super) fn side_rail_apart(&self) -> Option<Shown> {
        self.side_rail().filter(|rail| !rail.alone)
    }

    /// The rail, while its flag is on and a display is free for it, or the only one is to have it. None under the
    /// Curtain.
    pub fn side_rail(&self) -> Option<Shown> {
        if !self.features.on(Feature::SideRail) || self.curtain.is_some() {
            return None;
        }
        let own = self.side_rail_display();
        let alone = own.is_none();
        let display = own.or_else(|| (self.side_rail.one && self.displays.len() == 1).then_some(0))?;
        let SideRail { side, pinned, grid, code, code_front, stage, ref menu, .. } = self.side_rail;
        // Alone: no far edge, and ottospace's own rail is at the left.
        let side = if alone { Side::Right } else { side };
        let (pinned, code_front, stage) = (pinned && !alone, code_front && !alone, stage.filter(|_| !alone));
        let code = code && stage.is_none() && !alone;
        let boxed = self.side_rail.boxed && self.compose_modal() && !self.edits_compose();
        let out = self.side_rail.out || boxed;
        let area = self.side_rail_area(display);
        let x = match side {
            Side::Left => area.x,
            Side::Right => area.x + area.w - WIDTH,
        };
        let (grid, menu) = (grid && out && !boxed, menu.is_some() && out && !boxed);
        let frame = Frame { x, w: WIDTH, ..area };
        Some(Shown { display, alone, side, out, pinned, boxed, grid, menu, code, code_front, stage, frame })
    }

    /// `SetInstalled`: the grid's apps, one of a name (the first folder's, as a name is looked up).
    pub(super) fn side_rail_list(&mut self) {
        let (apps, running) = &self.installed;
        let mut seen = std::collections::HashSet::new();
        let once = apps.iter().filter(|app| seen.insert(app.name.to_lowercase()));
        let mut listed: Vec<_> = once.map(|app| (app.clone(), running.contains(&app.path))).collect();
        let recent = &self.side_rail.recent.0;
        let used = |app: &Installed| recent.iter().position(|path| *path == app.path).unwrap_or(usize::MAX);
        listed.sort_by_cached_key(|(app, runs)| (used(app), !runs, app.name.to_lowercase()));
        // A row of them.
        let row = listed.iter().take(GRID_COLUMNS).filter(|(app, _)| used(app) < usize::MAX).count();
        listed[row..].sort_by_cached_key(|(app, runs)| (!runs, app.name.to_lowercase()));
        self.side_rail.recent.1 = row;
        self.side_rail.listed = listed;
    }

    /// The grid's apps and whether each runs: a row of those last used, then those that run, then by name.
    pub fn side_rail_grid(&self) -> &[(Installed, bool)] {
        &self.side_rail.listed
    }

    /// How many of the grid's first apps are its `Recent`.
    pub fn side_rail_recent(&self) -> usize {
        self.side_rail.recent.1
    }

    /// Where the grid is, while it is open: beside the rail, near its top.
    pub fn side_rail_grid_frame(&self) -> Option<Frame> {
        let rail = self.side_rail().filter(|rail| rail.grid)?;
        let recent = self.side_rail_recent();
        let rows = (recent.div_ceil(GRID_COLUMNS)
            + (self.side_rail_grid().len() - recent).div_ceil(GRID_COLUMNS).max(usize::from(recent == 0)))
            as f64;
        let heads = if recent > 0 { 2. } else { 1. } * GRID_HEAD;
        let at = rail.frame;
        let w = GRID_COLUMNS as f64 * GRID_CELL.0 + 2. * GRID_PAD;
        let h = (rows * GRID_CELL.1 + heads + 2. * GRID_PAD).min((at.h * GRID_MOST).floor());
        let x = match rail.side {
            Side::Left => at.x + at.w + GRID_OFF,
            Side::Right => at.x - GRID_OFF - w,
        };
        Some(Frame::new(x, at.y + GRID_DOWN, w, h))
    }

    /// Where the code backdrop is, while it is open: its whole display, under the menu bar and Dock too.
    pub fn side_rail_code_frame(&self) -> Option<Frame> {
        let rail = self.side_rail().filter(|rail| rail.code)?;
        Some(self.displays[rail.display].frame)
    }

    /// Where on it its page, or the pane in its place, is: clear of the menu bar, the Dock and the pinned rail. From its top left.
    pub fn side_rail_code_room(&self) -> Option<Frame> {
        let (all, room) = (self.side_rail_backdrop()?, self.side_rail_fill()?);
        Some(Frame { x: room.x - all.x, y: room.y - all.y, ..room })
    }

    /// The window the user is in, and whether it is on the rail's display.
    pub(super) fn side_rail_user_in(&self) -> Option<(u32, bool)> {
        let front = self.desktop.windows.iter().find(|w| w.front)?;
        Some((front.id, self.side_rail_has(front.frame)))
    }

    /// The desktop was read; the user was in `was`. In another on the rail's display now, or theirs came there:
    /// it is over the code backdrop.
    pub(super) fn side_rail_fronted(&mut self, was: Option<(u32, bool)>) {
        let now = self.side_rail_user_in();
        if now != was && now.is_some_and(|(_, here)| here) {
            self.side_rail_under();
        }
    }

    /// An app is over the code backdrop. Its layers menu closes: out of sight it would keep the user's keys.
    fn side_rail_under(&mut self) {
        self.side_rail.code_front = false;
        let layers = MenuOf::CityLayers(super::city::At::Rail);
        self.row_menu = self.row_menu.take().filter(|menu| menu.row != layers);
    }

    /// The code backdrop is what the user sees there: over the apps' windows, or none is on its display.
    /// `code_front` alone stays false once the app over it is gone.
    pub fn side_rail_code_seen(&self) -> bool {
        let bare = || !self.desktop.windows.iter().any(|w| self.side_rail_has(w.frame));
        self.side_rail().is_some_and(|rail| rail.code && (rail.code_front || bare()))
    }

    fn side_rail_has(&self, frame: Frame) -> bool {
        self.side_rail_display().is_some_and(|at| self.display_under(frame) == Some(at))
    }

    /// The new-task box is drawn on the rail's display, not in ottospace's window. The rail gone (one display,
    /// the Curtain), or the line in the user's editor: the window has it.
    pub fn side_rail_box(&self) -> bool {
        self.side_rail().is_some_and(|rail| rail.boxed)
    }

    /// The pointer at (`x`, `y`) starts, ends or keeps a wait: the shell says where it is
    /// (`Act::Pointer`) only then.
    pub fn side_rail_minds(&self, x: f64, y: f64) -> bool {
        self.side_rail().is_some_and(|rail| {
            let on = self.side_rail_at(rail, x, y);
            rail.follows() && if self.side_rail.kept { on } else { self.side_rail.since.is_some() || on != rail.out }
        })
    }

    /// A wait runs: it ends with no move of the pointer.
    pub fn side_rail_waits(&self) -> bool {
        self.side_rail.since.is_some() && self.side_rail().is_some_and(|rail| rail.follows())
    }

    /// Where a move of the pointer matters: in the area at rest, out of it (`false`) while out.
    pub fn side_rail_wakes(&self) -> Option<(Frame, bool)> {
        let rail = self.side_rail().filter(Shown::follows)?;
        Some((self.side_rail_zone(rail), !rail.out))
    }

    /// Out, the rail; in, the display's own edge, which stops the pointer. A Dock between them is
    /// the rail's while it is out: called from past it, it does not go back at once.
    fn side_rail_zone(&self, rail: Shown) -> Frame {
        let (edge, at) = (self.displays[rail.display].frame, rail.frame);
        let (from, to) = match rail.side {
            Side::Left => (edge.x, if rail.out { at.x + at.w } else { edge.x + EDGE }),
            Side::Right => (if rail.out { at.x } else { edge.x + edge.w - EDGE }, edge.x + edge.w),
        };
        Frame { x: from, w: to - from, ..at }
    }

    /// Whether the pointer is on the rail (out), or at its edge (in).
    fn side_rail_at(&self, rail: Shown, x: f64, y: f64) -> bool {
        // The grid or a menu, and the way to it.
        let mut open = [self.side_rail_grid_frame(), self.side_rail_menu_frame()].into_iter().flatten();
        let on = open.any(|open| {
            let from = open.x.min(rail.frame.x);
            Frame { x: from, w: (open.x + open.w).max(rail.frame.x) - from, ..open }.contains(x, y)
        });
        on || self.side_rail_zone(rail).contains(x, y)
    }

    /// Where the rail goes if dropped at a point; none on its own display, or off them all.
    pub fn side_rail_target(&self, x: f64, y: f64) -> Option<Target> {
        let rail = self.side_rail()?.display;
        let at = self.displays.iter().position(|d| d.frame.contains(x, y)).filter(|at| *at != rail)?;
        Some(Target { display: at, frame: self.side_rail_area(at), swap: self.main_display() == Some(at) })
    }

    pub(super) fn side_rail_refusal(&self, act: &Act, origin: Origin) -> Option<&'static str> {
        match act {
            // The window system's word: its window has the keyboard, or no longer.
            Act::Review(super::rail_review::Step::Keys { .. }) => (origin == Origin::Socket).then_some(USERS_ALONE),
            Act::Pointer { .. }
            | Act::Covered
            | Act::Kept
            | Act::Seen { .. }
            | Act::Read { .. }
            | Act::Local { .. }
            | Act::Commits { .. }
            | Act::History { .. }
            | Act::HistoryMore
            | Act::Looked { .. }
            | Act::Linked { .. }
            | Act::Counted { .. } => (origin != Origin::System).then_some(SHELLS_ALONE),
            Act::Pin
            | Act::Code
            | Act::Move { .. }
            | Act::Review(_)
            | Act::Box { .. }
            | Act::App { .. }
            | Act::Snap { .. }
            | Act::Menu { .. }
            | Act::Keep { .. }
            | Act::Back { .. }
            | Act::Forget { .. }
            | Act::Grid { .. }
            | Act::PinApp { .. }
            | Act::MoveApp { .. }
            | Act::Drop { .. } => (origin != Origin::User).then_some(USERS_ALONE),
        }
    }

    pub(crate) fn side_rail_act(&mut self, act: Act, effects: &mut Vec<Effect>) {
        match act {
            Act::Pointer { x, y, now, held } => {
                let Some(rail) = self.side_rail().filter(Shown::follows) else { return };
                // A scrollbar or a window's edge dragged at ottospace's own edge does not call it.
                let drags = rail.alone && held && !rail.out;
                // At its edge while in, or off it while out: the wait runs. Else none does.
                if drags || self.side_rail_at(rail, x, y) == rail.out {
                    (self.side_rail.since, self.side_rail.kept) = (None, false);
                    return;
                }
                if self.side_rail.kept {
                    return;
                }
                let since = *self.side_rail.since.get_or_insert(now);
                if now.saturating_sub(since) >= if rail.out { LEAVE_MS } else { DWELL_MS } {
                    // The grid closes with it; under one, a pinned rail stays.
                    (self.side_rail.out, self.side_rail.since) = (!rail.out || rail.pinned, None);
                    self.side_rail.shut();
                }
            }
            Act::Pin => {
                if self.side_rail_apart().is_some() {
                    let pinned = !self.side_rail.pinned;
                    self.side_rail.pinned = pinned;
                    (self.side_rail.out, self.side_rail.since) = (true, None);
                }
            }
            Act::Covered => self.side_rail_under(),
            Act::Kept => self.side_rail.kept = self.side_rail.grid || self.side_rail.menu.is_some(),
            Act::Review(step) => self.rail_step(step, effects),
            Act::Read { of, read } => self.rail_read(of, read),
            Act::Local { root, head, files, cut } => self.rail_local(&root, head, files, cut),
            Act::Commits { root, asking, commits, cut, by_pr } => {
                self.rail_commits_read(&root, asking, commits, cut, by_pr)
            }
            Act::History { of, found } => self.rail_history_read(of, found),
            Act::HistoryMore => self.rail_history_more(),
            Act::Looked { task, look } => self.looked(task, look),
            Act::Linked { of, change, links } => self.rail_linked(&of, change, links),
            Act::Counted { path, lines } => self.rail_counted(path, lines),
            Act::Seen { look } => {
                let windows = self.side_rail_lying(&look);
                if let Some(menu) = self.side_rail.menu.as_mut() {
                    (menu.look, menu.windows) = (look, windows);
                }
            }
            Act::Code => {
                self.rail_rows_end();
                if self.side_rail_apart().is_some() {
                    // Under an app it comes over it; closed only while it is what the user sees.
                    let here = self.desktop.windows.iter().any(|w| self.side_rail_has(w.frame));
                    let under = !self.side_rail.code_front && here;
                    // A pane in its place goes home.
                    let staged = self.side_rail.stage.take().is_some();
                    self.side_rail.code = !self.side_rail.code || under || staged;
                    self.side_rail.code_front = self.side_rail.code;
                    self.side_rail.shut();
                    (self.side_rail.out, self.side_rail.since) = (true, None);
                } else {
                    self.code_flip(effects);
                }
            }
            Act::Move { pane } => self.stage_move(pane, effects),
            Act::App { app, bundle } => {
                if self.side_rail().is_some() && super::desktop::app_named(&app) {
                    self.side_rail.shut();
                    self.side_rail.code_front = false;
                    self.app_to_rail(app, bundle, effects);
                }
            }
            Act::Snap { app, bundle, look } => {
                if self.side_rail().is_none() || !super::desktop::app_named(&app) {
                    return;
                }
                self.side_rail.shut();
                self.side_rail.code_front = false;
                let plan = self.side_rail_plan(&app, bundle.as_deref(), &look);
                let to: Vec<_> = plan.places.iter().map(|place| (place.window, place.to)).collect();
                // No window of it yet: opened, its first fills the display. As it starts, one is still followed: it may
                // be a splash. One the window rules leave alone stays.
                let none = self.desktop_window(&app, bundle.as_deref()).is_none() || look.windows.is_empty();
                let odd = to.is_empty() && !self.side_rail_windows(&look).is_empty();
                let starts = plan.saved.is_none() && self.app_starts(&app, bundle.as_deref());
                if to.is_empty() && none || odd || starts {
                    self.app_to_rail(app, bundle, effects);
                } else {
                    self.desktop_unhides(&look, &to.iter().map(|(id, _)| *id).collect::<Vec<_>>());
                    self.app_snapped(app, bundle, to, effects);
                }
            }
            Act::Menu { app, bundle, y, look } => {
                let Some(rail) = self.side_rail().filter(|rail| !rail.boxed) else { return };
                let again = rail.menu && self.side_rail.menu.as_ref().is_some_and(|menu| menu.app == app);
                self.side_rail.shut();
                if !again {
                    let windows = self.side_rail_lying(&look);
                    self.side_rail.menu = Some(Menu { app, bundle, y, look, windows, saved: false });
                }
                (self.side_rail.out, self.side_rail.since) = (true, None);
            }
            Act::Keep { app, bundle, look } => {
                let Some(rail) = self.side_rail() else { return };
                let all = self.side_rail_windows(&look);
                let lit: Vec<Frame> = all.iter().filter(|seen| self.side_rail_lies(seen)).map(|s| s.frame).collect();
                if lit.is_empty() || !super::desktop::app_named(&app) {
                    return;
                }
                let area = self.side_rail_fill().unwrap_or_default();
                let was = self.side_rail_layouts(&app, bundle.as_deref());
                let layouts = window_layout::keep(was, &all, |seen| self.side_rail_lies(seen), area);
                if let Some(menu) = self.side_rail.menu.as_mut().filter(|menu| menu.app == app) {
                    (menu.windows, menu.saved) = (lit.len(), true);
                    menu.look = look;
                }
                self.side_rail_saves(app, bundle, layouts, effects);
                effects.push(Effect::Surge { over: self.displays[rail.display].frame, windows: lit });
            }
            Act::Back { app, bundle } => {
                // Its row goes with it: a second click is not the next row's.
                self.side_rail.shut();
                if self.app_unsnaps(&app, bundle.as_deref()) {
                    self.desktop_act(Action::LayoutUndo, Origin::User, effects);
                }
            }
            Act::Forget { app, bundle } => {
                let plan = self.side_rail_menu().filter(|(menu, _)| menu.app == app).and(self.side_rail_menu_plan());
                self.side_rail.shut();
                if let Some(at) = plan.and_then(|plan| plan.saved) {
                    let mut layouts = self.side_rail_layouts(&app, bundle.as_deref()).to_vec();
                    layouts.remove(at);
                    self.side_rail_saves(app, bundle, layouts, effects);
                }
            }
            Act::Grid { recent } => {
                if let Some(rail) = self.side_rail().filter(|rail| !rail.boxed) {
                    if !rail.grid {
                        self.side_rail.recent.0 = recent;
                        self.side_rail_list();
                    }
                    self.side_rail.shut();
                    (self.side_rail.grid, self.side_rail.out, self.side_rail.since) = (!rail.grid, true, None);
                }
            }
            Act::PinApp { app } => {
                self.side_rail.menu = None;
                let mut apps = self.side_rail.apps.clone();
                let pinned = apps.len();
                apps.retain(|pin| !pin.eq_ignore_ascii_case(&app));
                if apps.len() == pinned {
                    apps.push(app);
                }
                self.side_rail.pin_apps(&apps);
                if self.side_rail.apps.len() != pinned {
                    effects.push(Effect::SaveRailApps { apps: self.side_rail.apps.clone() });
                }
            }
            Act::MoveApp { app, to } => {
                let apps = &mut self.side_rail.apps;
                let Some(from) = apps.iter().position(|pin| pin.eq_ignore_ascii_case(&app)) else { return };
                let to = to.min(apps.len() - 1);
                if to != from {
                    let app = apps.remove(from);
                    apps.insert(to, app);
                    // Its icon may be elsewhere now.
                    self.side_rail.menu = None;
                    effects.push(Effect::SaveRailApps { apps: apps.clone() });
                }
            }
            Act::Box { beside: false } => self.side_rail.boxed = false,
            Act::Box { beside: true } => {
                if self.side_rail().is_some() && self.compose_modal() {
                    (self.side_rail.boxed, self.side_rail.out, self.side_rail.since) = (true, true, None);
                    self.side_rail.shut();
                }
            }
            Act::Drop { x, y, window } => {
                let (Some(target), Some(rail)) = (self.side_rail_target(x, y), self.side_rail()) else { return };
                if !target.swap {
                    self.side_rail.display = Some(self.displays[target.display].uid.clone());
                    // Over the apps of a display it comes to only when asked.
                    self.side_rail.code_front = false;
                    self.side_rail_side();
                    (self.side_rail.out, self.side_rail.since) = (true, None);
                    return;
                }
                // ottospace goes; the rail takes its display once the shell says it is there
                // (`side_rail_follow`), as when the user drags ottospace over themselves.
                let to = self.side_rail_area(rail.display);
                let filled = self.fill_display;
                self.fill_ended(effects);
                effects.push(Effect::MoveMain { to: if filled { to } else { carried(window, target.frame, to) } });
            }
        }
    }

    /// `layouts` are the app's from now on, written too.
    fn side_rail_saves(
        &mut self,
        app: String,
        bundle: Option<String>,
        layouts: Vec<Layout>,
        effects: &mut Vec<Effect>,
    ) {
        let app = self.side_rail_layout_key(&app, bundle.as_deref()).or(bundle).unwrap_or(app);
        match layouts.is_empty() {
            true => drop(self.side_rail.layouts.remove(&app)),
            false => drop(self.side_rail.layouts.insert(app.clone(), layouts.clone())),
        }
        effects.push(Effect::SaveWindowLayouts { app, layouts });
    }

    fn side_rail_side(&mut self) {
        if let (Some(rail), Some(main)) = (self.side_rail_display(), self.main_display()) {
            let (rail, main) = (self.displays[rail].frame, self.displays[main].frame);
            self.side_rail.side = far_side(rail, main, self.side_rail.side);
        }
    }

    /// The displays changed, or ottospace went to another; it was on `was`. The rail keeps its
    /// display unless ottospace is there now: then it takes the one ottospace left.
    pub(super) fn side_rail_follow(&mut self, was: Option<&str>) {
        let areas = std::mem::take(&mut self.side_rail.areas);
        let kept = |d: &Display| areas.iter().find(|a| self.fill_display && a.uid == d.uid && a.frame == d.frame);
        self.side_rail.areas = self.displays.iter().map(|d| kept(d).unwrap_or(d).clone()).collect();
        // Its window is on none (minimized): nothing to be far from.
        let Some(main) = self.main_display.clone().filter(|_| self.main_display().is_some()) else {
            if self.side_rail_display().is_none() {
                let was = std::mem::take(&mut self.side_rail);
                let (display, side, since) = (None, Side::default(), None);
                self.side_rail = SideRail { display, side, since, out: false, boxed: false, code_front: false, ..was };
                self.side_rail.shut();
            }
            return;
        };
        let free = |uid: &str| uid != main && self.displays.iter().any(|d| d.uid == uid);
        let kept = self.side_rail.display.as_deref().filter(|uid| free(uid));
        let left = kept.or(was.filter(|uid| free(uid)));
        let any = || self.displays.iter().map(|d| d.uid.as_str()).find(|uid| *uid != main);
        let to = left.or_else(any).map(str::to_string);
        if to != self.side_rail.display {
            // Its display unplugged: a pane moved there is home, not on a third.
            if self.side_rail.display.as_ref().is_some_and(|was| self.displays.iter().all(|d| d.uid != *was)) {
                self.side_rail.stage = None;
            }
            self.side_rail.code_front = false;
            self.side_rail.out = self.side_rail.pinned && to.is_some();
            (self.side_rail.display, self.side_rail.since) = (to, None);
            self.side_rail.shut();
        }
        // Here no more once it has a display; its window there gone, that has no keys.
        match self.side_rail_display().is_some() {
            true => self.side_rail.here.clear(),
            false => self.side_rail.reading.keys = false,
        }
        self.side_rail_side();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::city::At;
    use crate::model::displays::Display;

    fn display(uid: &str, x: f64, y: f64) -> Display {
        let visible = Some(Frame::new(x, y + 30., 1920., 1050.));
        Display { uid: uid.into(), frame: Frame::new(x, y, 1920., 1080.), scale: 2., visible }
    }

    fn on(m: &mut Model, displays: &[Display], main: &str) {
        m.update(Action::SetDisplays { displays: displays.to_vec(), main: Some(main.into()) }.sent_by(Origin::System));
    }

    /// Two side by side, ottospace on the right one.
    fn two() -> (Model, [Display; 2]) {
        let mut m = Model::default();
        let displays = [display("a", -1920., 0.), display("b", 0., 0.)];
        on(&mut m, &displays, "b");
        (m, displays)
    }

    fn at(m: &mut Model, x: f64, now: u64) -> bool {
        m.update(Action::SideRail(Act::Pointer { x, y: 500., now, held: false }).sent_by(Origin::System));
        m.side_rail().unwrap().out
    }

    fn user(m: &mut Model, act: Act) -> Vec<Effect> {
        m.update(Action::SideRail(act).sent_by(Origin::User))
    }

    fn place(m: &Model) -> Option<(usize, Side)> {
        m.side_rail().map(|rail| (rail.display, rail.side))
    }

    #[test]
    fn the_rail_is_on_the_other_display_at_the_edge_far_from_ottospace() {
        let (mut m, displays) = two();
        assert_eq!(place(&m), Some((0, Side::Left)));
        assert_eq!(m.side_rail().unwrap().frame, Frame::new(-1920., 30., WIDTH, 1050.));
        // ottospace dragged over to it: the rail takes the display it left, and the far edge there.
        on(&mut m, &displays, "a");
        assert_eq!(place(&m), Some((1, Side::Right)));
        assert_eq!(m.side_rail().unwrap().frame.x, 1920. - WIDTH);
        // One display: no rail. Back with the second.
        on(&mut m, &displays[..1], "a");
        assert_eq!(place(&m), None);
        on(&mut m, &displays, "a");
        assert_eq!(place(&m), Some((1, Side::Right)));
    }

    fn settings(m: &mut Model, text: &str) {
        m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
    }

    /// One display, and the rail asked for there.
    fn one() -> (Model, [Display; 2]) {
        let (mut m, displays) = two();
        settings(&mut m, r#"{"rail_one_display": true}"#);
        on(&mut m, &displays[1..], "b");
        (m, displays)
    }

    #[test]
    fn with_one_display_it_is_there_only_if_asked_at_the_right_edge() {
        let (mut m, displays) = one();
        assert_eq!(place(&m), Some((0, Side::Right)));
        assert!(!at(&mut m, 1919., 0) && at(&mut m, 1919., DWELL_MS));
        assert!(at(&mut m, 500., 1000) && !at(&mut m, 500., 1000 + LEAVE_MS));
        // ottospace minimized: still there, the way back to it.
        m.update(Action::SetDisplays { displays: displays[1..].to_vec(), main: None }.sent_by(Origin::System));
        assert_eq!(place(&m), Some((0, Side::Right)));
        // A second one plugged in: there, as ever. Away again, back here.
        on(&mut m, &displays, "b");
        assert_eq!((place(&m), m.side_rail().unwrap().alone), (Some((0, Side::Left)), false));
        on(&mut m, &displays[1..], "b");
        assert_eq!((place(&m), m.side_rail().unwrap().alone), (Some((0, Side::Right)), true));
        // Turned off while out: gone, and in the next time.
        at(&mut m, 1919., 0);
        assert!(at(&mut m, 1919., DWELL_MS));
        settings(&mut m, "{}");
        assert_eq!(place(&m), None);
        settings(&mut m, r#"{"rail_one_display": true}"#);
        assert!(!m.side_rail().unwrap().out);
    }

    #[test]
    fn alone_it_has_no_pin_and_no_backdrop_and_code_turns_the_panes_over() {
        let (mut m, displays) = two();
        settings(&mut m, r#"{"rail_one_display": true}"#);
        user(&mut m, Act::Pin);
        user(&mut m, Act::Code);
        on(&mut m, &displays[1..], "b");
        let rail = m.side_rail().unwrap();
        assert!(!rail.pinned && !rail.out && !rail.code && !rail.code_front);
        user(&mut m, Act::Code);
        assert!(m.code_here() && m.side_rail_code_frame().is_none());
        user(&mut m, Act::Pin);
        // The second display back: pinned and open there, as it was left.
        on(&mut m, &displays, "b");
        let rail = m.side_rail().unwrap();
        assert!(rail.pinned && rail.out && rail.code);
    }

    #[test]
    fn ottospace_minimized_and_its_display_gone_the_rail_is_alone_on_the_other() {
        let (mut m, displays) = two();
        user(&mut m, Act::Pin);
        user(&mut m, Act::Code);
        let gone = |m: &mut Model| {
            let only = Action::SetDisplays { displays: displays[..1].to_vec(), main: None };
            m.update(only.sent_by(Origin::System));
        };
        gone(&mut m);
        assert_eq!(place(&m), None, "not asked for with one display");
        settings(&mut m, r#"{"rail_one_display": true}"#);
        gone(&mut m);
        let rail = m.side_rail().unwrap();
        assert_eq!((rail.alone, rail.side, rail.pinned, rail.code), (true, Side::Right, false, false));
    }

    #[test]
    fn a_held_button_at_ottospaces_own_edge_does_not_call_it() {
        let (mut m, _) = one();
        let held = |m: &mut Model, now| {
            m.update(Action::SideRail(Act::Pointer { x: 1919., y: 500., now, held: true }).sent_by(Origin::System));
            m.side_rail().unwrap().out
        };
        assert!(!at(&mut m, 1919., 0) && !held(&mut m, 100) && !held(&mut m, 5000));
        // Let go there: the wait starts over.
        assert!(!at(&mut m, 1919., 5010) && at(&mut m, 1919., 5010 + DWELL_MS));
    }

    /// Out over ottospace's window it may cover Copy: its key waits until it is in again.
    #[test]
    fn with_one_display_a_copy_takes_no_key_under_it() {
        for alone in [true, false] {
            let (mut m, displays) = one();
            if !alone {
                on(&mut m, &displays, "b");
            }
            m.update(Action::Split { axis: crate::model::Axis::Right, kind: crate::model::Kind::Terminal });
            let pane = m.focused.unwrap();
            m.update(Action::CopyAsked { pane, text: "x".into(), now: 0 }.sent_by(Origin::System));
            assert!(m.copy_key().is_some());
            let edge = if alone { 1919. } else { m.side_rail().unwrap().frame.x + 1. };
            at(&mut m, edge, 0);
            assert!(at(&mut m, edge, DWELL_MS));
            assert_eq!(m.copy_key().is_none(), alone);
        }
    }

    #[test]
    fn with_one_display_an_app_fills_it() {
        let (mut m, _) = one();
        windows(&mut m, vec![window(2, "Slack")]);
        assert_eq!(moved(&user(&mut m, app("Slack"))), [(2, Frame::new(0., 30., 1920., 1050.))]);
    }

    #[test]
    fn one_display_above_the_other_keeps_the_side() {
        let (mut m, _) = two();
        on(&mut m, &[display("a", 0., -1080.), display("b", 0., 0.)], "b");
        assert_eq!(place(&m), Some((0, Side::Left)));
    }

    #[test]
    fn resting_at_the_edge_brings_it_out_and_leaving_it_puts_it_back() {
        let (mut m, _) = two();
        assert!(!at(&mut m, -1920., 1000) && !at(&mut m, -1920., 1000 + DWELL_MS - 1));
        // Off the edge in time: the wait starts over.
        assert!(!at(&mut m, -1900., 1160) && !at(&mut m, -1920., 1170) && at(&mut m, -1920., 1170 + DWELL_MS));
        // On the rail it stays; off it, not at once.
        assert!(at(&mut m, -1880., 9000) && at(&mut m, -1000., 9100) && at(&mut m, -1880., 9200));
        assert!(at(&mut m, -1000., 9300) && !at(&mut m, -1000., 9300 + LEAVE_MS));
    }

    #[test]
    fn the_shell_speaks_only_when_the_pointer_matters() {
        let (mut m, _) = two();
        assert!(m.side_rail_minds(-1920., 500.) && !m.side_rail_minds(-1000., 500.) && !m.side_rail_waits());
        at(&mut m, -1920., 0);
        assert!(m.side_rail_minds(-1000., 500.) && m.side_rail_waits());
        assert!(at(&mut m, -1920., DWELL_MS));
        // Out with the pointer on it, nothing waits: only a move off it matters.
        assert!(!m.side_rail_minds(-1900., 500.) && m.side_rail_minds(-1000., 500.) && !m.side_rail_waits());
        assert_eq!(m.side_rail_wakes().map(|(area, within)| (area.w, within)), Some((WIDTH, false)));
        user(&mut m, Act::Pin);
        assert!(!m.side_rail_minds(-1000., 500.) && !m.side_rail_waits());
    }

    #[test]
    fn a_dock_at_the_far_edge_is_past_the_rail_and_the_screens_edge_calls_it() {
        let (mut m, mut displays) = two();
        displays[0].visible = Some(Frame::new(-1850., 30., 1850., 1050.));
        on(&mut m, &displays, "b");
        assert_eq!(m.side_rail().unwrap().frame.x, -1850.);
        assert!(!at(&mut m, -1849., 0) && !at(&mut m, -1849., 1000));
        assert!(!at(&mut m, -1920., 2000) && at(&mut m, -1920., 2000 + DWELL_MS));
        assert!(at(&mut m, -1920., 3000) && at(&mut m, -1920., 3000 + LEAVE_MS));
    }

    #[test]
    fn filled_the_rail_keeps_clear_of_the_bars_macos_no_longer_says() {
        let (mut m, mut displays) = two();
        m.fill_display = true;
        displays.iter_mut().for_each(|d| d.visible = Some(d.frame));
        on(&mut m, &displays, "b");
        assert_eq!(m.side_rail().unwrap().frame.y, 30.);
        m.fill_display = false;
        on(&mut m, &displays, "b");
        assert_eq!(m.side_rail().unwrap().frame.y, 0.);
    }

    #[test]
    fn a_new_task_from_the_rail_is_beside_it_and_keeps_it_out() {
        let (mut m, displays) = two();
        let open = |m: &mut Model| {
            m.update(Action::OpenCompose { text: String::new() }.sent_by(Origin::User));
        };
        let beside = |m: &mut Model, beside| drop(user(m, Act::Box { beside }));
        beside(&mut m, true);
        assert!(!m.side_rail().unwrap().out, "no box: nothing");
        open(&mut m);
        assert!(m.compose_centred());
        beside(&mut m, true);
        assert!(m.side_rail_box() && !m.compose_centred() && !m.compose_placed() && m.compose_keys());
        assert!(at(&mut m, 500., 0) && at(&mut m, 500., 9000) && !m.side_rail_waits());
        beside(&mut m, false);
        assert!(!m.side_rail_box() && m.compose_centred());
        beside(&mut m, true);
        // The rail's display gone: the window has the box.
        on(&mut m, &displays[1..], "b");
        assert!(!m.side_rail_box() && m.compose_centred());
        // Closed, the rail goes back in; the next ⌘N is the window's.
        on(&mut m, &displays, "b");
        m.update(Action::CloseCompose.sent_by(Origin::User));
        open(&mut m);
        assert!(!m.side_rail_box() && m.compose_centred());
    }

    #[test]
    fn the_curtain_ends_a_wait() {
        let (mut m, _) = two();
        at(&mut m, -1920., 1000);
        m.side_rail_covered();
        assert!(!at(&mut m, -1920., 9000));
    }

    #[test]
    fn pinned_it_stays_out_wherever_it_goes() {
        let (mut m, displays) = two();
        user(&mut m, Act::Pin);
        assert!(at(&mut m, 500., 0) && at(&mut m, 500., 10_000));
        on(&mut m, &displays, "a");
        let rail = m.side_rail().unwrap();
        assert!(rail.out && rail.pinned && rail.display == 1);
        user(&mut m, Act::Pin);
        assert!(at(&mut m, -500., 0) && !at(&mut m, -500., LEAVE_MS));
    }

    #[test]
    fn dropped_on_ottospaces_display_the_two_swap() {
        let (mut m, displays) = two();
        let window = Frame::new(480., 292.5, 960., 525.);
        let drop = |x| Act::Drop { x, y: 500., window };
        assert_eq!(user(&mut m, drop(-500.)), [], "its own display");
        // The window keeps its share of the display; the rail waits for it to be there.
        assert_eq!(user(&mut m, drop(500.)), [Effect::MoveMain { to: Frame::new(-1440., 293., 960., 525.) }]);
        assert_eq!(place(&m), Some((0, Side::Left)));
        on(&mut m, &displays, "a");
        assert_eq!(place(&m), Some((1, Side::Right)));
        // Filled, it takes the whole of the other.
        user(&mut m, Act::Pin);
        m.update(Action::FillDisplay);
        let effects = user(&mut m, Act::Drop { x: -500., y: 500., window });
        assert_eq!(
            effects,
            [Effect::FillDisplay { on: false }, Effect::MoveMain { to: Frame::new(0., 30., 1920., 1050.) }]
        );
    }

    #[test]
    fn dropped_on_a_third_display_only_the_rail_moves() {
        let (mut m, _) = two();
        on(&mut m, &[display("a", -1920., 0.), display("b", 0., 0.), display("c", 1920., 0.)], "b");
        let window = Frame::new(0., 0., 800., 600.);
        assert_eq!(user(&mut m, Act::Drop { x: 2500., y: 500., window }), []);
        assert_eq!(place(&m), Some((2, Side::Right)));
    }

    fn window(id: u32, name: &str) -> crate::model::desktop::Window {
        let (app, frame) = (format!("com.example.{name}"), Frame::new(100., 100., 600., 400.));
        crate::model::desktop::Window { id, pid: 7, app, name: name.into(), frame, ..Default::default() }
    }

    fn windows(m: &mut Model, windows: Vec<crate::model::desktop::Window>) -> Vec<Effect> {
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System))
    }

    fn app(app: &str) -> Act {
        Act::App { app: app.into(), bundle: None }
    }

    fn moved(effects: &[Effect]) -> Vec<(u32, Frame)> {
        let moves =
            effects.iter().filter_map(|e| if let Effect::MoveWindows { moves, .. } = e { Some(moves) } else { None });
        moves.flatten().map(|m| (m.window, m.frame)).collect()
    }

    #[test]
    fn an_apps_icon_brings_its_front_window_to_fill_the_rails_display() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Slack".into(), "slack".into(), " ".into(), "/bin/sh".into(), "Zoom".into()]);
        assert_eq!(m.side_rail_apps(), ["Slack", "Zoom"]);
        windows(&mut m, vec![window(1, "Zoom"), window(2, "Slack"), window(3, "Slack")]);
        let open = Effect::OpenApp { app: "Slack".into(), front: true };
        let effects = user(&mut m, app("Slack"));
        assert!(effects.contains(&open));
        assert_eq!(moved(&effects), [(2, Frame::new(-1920., 30., 1920., 1050.))]);
        // There already: only brought to the front. Placed once: moved by the user, it stays.
        assert_eq!(user(&mut m, app("Slack")), [open.clone()]);
        assert_eq!(moved(&windows(&mut m, vec![window(2, "Slack")])), []);
        // A pinned rail (at the left here) keeps its room.
        user(&mut m, Act::Pin);
        assert_eq!(moved(&user(&mut m, app("Slack"))), [(2, Frame::new(-1868., 30., 1868., 1050.))]);
        assert_eq!(user(&mut m, app("/bin/sh")), []);
    }

    #[test]
    fn an_app_is_known_by_its_bundle_id_and_one_in_a_pane_is_gone_to() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Visual Studio Code".into()]);
        let id = || Some("com.example.Code".to_string());
        let press = |m: &Model| m.side_rail_app("Visual Studio Code".into(), id());
        let kind = |window, bundle: Option<String>| Kind::App {
            window,
            title: String::new(),
            bundle,
            name: "Visual Studio Code".into(),
        };
        // Another app of its name, in a pane and on the desktop, is not it.
        m.update(Action::NewTab.sent_by(Origin::User));
        m.update(Action::Adopt { kind: kind(4, Some("com.other".into())), beside: None, seen: None });
        let mut other = window(8, "Visual Studio Code");
        other.app = "com.other".into();
        windows(&mut m, vec![other.clone()]);
        let act = Action::SideRail(Act::App { app: "Visual Studio Code".into(), bundle: id() });
        assert_eq!(press(&m), act);
        // Its only window is a pane's: that is not taken.
        m.update(Action::Adopt { kind: kind(5, id()), beside: None, seen: None });
        assert_eq!(press(&m), Action::Focus { pane: m.pane_holding(5).unwrap() });
        // One on the desktop comes first.
        windows(&mut m, vec![other, window(6, "Code")]);
        assert_eq!(press(&m), act);
        let effects = m.update(act.sent_by(Origin::User));
        assert_eq!(moved(&effects), [(6, Frame::new(-1920., 30., 1920., 1050.))]);
        assert!(effects.contains(&Effect::OpenApp { app: "com.example.Code".into(), front: true }));
    }

    #[test]
    fn the_grid_lists_every_app_and_closes_with_the_pointer_gone_or_an_app_chosen() {
        let (mut m, _) = two();
        let app_at = |name: &str| Installed { name: name.into(), path: format!("/Applications/{name}.app") };
        let apps = ["Zoom", "Mail", "notes", "mail"].map(app_at).to_vec();
        m.update(Action::SetInstalled { apps, running: vec!["/Applications/notes.app".into()] });
        let names: Vec<_> = m.side_rail_grid().iter().map(|(app, runs)| (app.name.clone(), *runs)).collect();
        assert_eq!(names, [("notes".into(), true), ("Mail".into(), false), ("Zoom".into(), false)]);
        assert_eq!(m.side_rail_grid_frame(), None);
        // Pinned, the rail stays as the grid goes; on the grid it stays open.
        user(&mut m, Act::Pin);
        user(&mut m, Act::Grid { recent: Vec::new() });
        let grid = m.side_rail_grid_frame().unwrap();
        assert_eq!((grid.x, grid.h), (-1920. + WIDTH + 8., GRID_HEAD + 72. + 16.));
        assert!(at(&mut m, -1900., 0) && m.side_rail().unwrap().grid);
        assert!(at(&mut m, -500., 1000) && at(&mut m, -500., 1000 + LEAVE_MS));
        assert!(!m.side_rail().unwrap().grid);
        user(&mut m, Act::Pin);
        // An app of it goes where a pinned one does.
        user(&mut m, Act::Grid { recent: Vec::new() });
        windows(&mut m, vec![window(3, "Mail")]);
        assert_eq!(moved(&user(&mut m, app("Mail"))), [(3, Frame::new(-1920., 30., 1920., 1050.))]);
        assert_eq!(m.side_rail_grid_frame(), None);
    }

    /// By its sneak label, the pointer on ottospace's display: it waits for the pointer, then goes with it.
    #[test]
    fn a_grid_opened_by_a_key_stays_until_the_pointer_was_on_it() {
        let (mut m, _) = two();
        user(&mut m, Act::Pin);
        user(&mut m, Act::Grid { recent: Vec::new() });
        m.update(Action::SideRail(Act::Kept).sent_by(Origin::System));
        let grid = |m: &Model| m.side_rail().unwrap().grid;
        assert!(!m.side_rail_minds(500., 500.));
        at(&mut m, 500., 0);
        at(&mut m, 500., LEAVE_MS);
        assert!(grid(&m), "never on it");
        assert!(m.side_rail_minds(-1900., 500.));
        at(&mut m, -1900., 1000);
        at(&mut m, 500., 2000);
        at(&mut m, 500., 2000 + LEAVE_MS);
        assert!(!grid(&m), "on it, then off");
    }

    #[test]
    fn the_grid_starts_with_a_row_of_the_apps_last_used() {
        let (mut m, _) = two();
        let path = |name: &str| format!("/Applications/{name}.app");
        let apps = ["A", "B", "C", "D", "E", "F", "G"].map(|name| Installed { name: name.into(), path: path(name) });
        m.update(Action::SetInstalled { apps: apps.to_vec(), running: vec![path("F"), path("G")] });
        let names = |m: &Model| m.side_rail_grid().iter().map(|(app, _)| app.name.clone()).collect::<String>();
        // One not in the grid (Finder) takes no place.
        user(&mut m, Act::Grid { recent: ["G", "Finder", "C"].map(path).to_vec() });
        assert_eq!((names(&m), m.side_rail_recent()), ("GCFABDE".into(), 2));
        assert_eq!(m.side_rail_grid_frame().unwrap().h, 2. * GRID_HEAD + 2. * 72. + 16.);
        user(&mut m, Act::Grid { recent: Vec::new() });
        user(&mut m, Act::Grid { recent: ["F", "E", "D", "C", "B", "A"].map(path).to_vec() });
        assert_eq!((names(&m), m.side_rail_recent()), ("FEDCBGA".into(), 5));
    }

    fn look(at: &[(u32, &str, [f64; 4])]) -> Look {
        let seen = |(window, title, [x, y, w, h]): &(u32, &str, [f64; 4])| Seen {
            pid: 7,
            window: *window,
            title: title.to_string(),
            subrole: "AXStandardWindow".into(),
            frame: Frame::new(*x, *y, *w, *h),
            ..Seen::default()
        };
        Look { name: "Zoom".into(), running: true, windows: at.iter().map(seen).collect(), ..Look::default() }
    }

    #[test]
    fn a_layout_is_the_windows_as_they_lie_and_a_click_puts_them_back_there() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Zoom".into()]);
        let (app, bundle) = (|| "Zoom".to_string(), None::<String>);
        let left = Frame::new(-1920., 30., 1280., 1050.);
        let right = Frame::new(-640., 30., 640., 1050.);
        let frame = |f: Frame| [f.x, f.y, f.w, f.h];
        // The third is on ottospace's display: not of the layout.
        let lies =
            look(&[(1, "Meeting", frame(left)), (2, "Chat", frame(right)), (3, "Home", [100., 100., 600., 400.])]);
        windows(&mut m, (1..=3).map(|id| window(id, "Zoom")).collect());
        user(&mut m, Act::Menu { app: app(), bundle: bundle.clone(), y: 100., look: lies.clone() });
        let rows = |m: &Model| m.side_rail_menu().map(|(menu, rows)| (menu.windows, menu.saved, rows)).unwrap();
        assert_eq!(rows(&m), (2, false, vec![MenuRow::Snap, MenuRow::Keep, MenuRow::Unpin]));
        assert_eq!(m.side_rail_menu_frame().map(|f| (f.x, f.y)), Some((-1920. + WIDTH + GRID_OFF, 130.)));
        assert_eq!(m.side_rail_menu_plan().unwrap().places.len(), 1, "not saved: the front one fills the display");
        let saved = user(&mut m, Act::Keep { app: app(), bundle: bundle.clone(), look: lies });
        let [Effect::SaveWindowLayouts { app: of, layouts }, Effect::Surge { windows: lit, .. }] = &saved[..] else {
            panic!("{saved:?}")
        };
        assert_eq!(lit[..], [left, right]);
        let shares: Vec<_> = layouts[0].iter().map(|spot| (spot.title.as_str(), spot.at)).collect();
        let right_of = Some([0.6667, 0., 0.3333, 1.]);
        assert_eq!(shares, [("Meeting", Some([0., 0., 0.6667, 1.])), ("Chat", right_of), ("Home", None)]);
        assert_eq!(rows(&m), (2, true, vec![MenuRow::Snap, MenuRow::Keep, MenuRow::Forget, MenuRow::Unpin]));
        // Both moved away since; the click puts each back, Undo where it was.
        let away = [[200., 200., 500., 500.], [900., 200., 500., 500.]];
        let at = |id, [x, y, w, h]: [f64; 4]| crate::model::desktop::Window {
            frame: Frame::new(x, y, w, h),
            ..window(id, "Zoom")
        };
        windows(&mut m, vec![at(1, away[0]), at(2, away[1])]);
        let now = look(&[(2, "Chat", away[1]), (1, "Meeting", away[0])]);
        let snap = |look: &Look| Act::Snap { app: "Zoom".into(), bundle: None, look: look.clone() };
        assert_eq!(moved(&user(&mut m, snap(&now))), [(1, left), (2, right)]);
        assert_eq!(m.side_rail_menu(), None, "a click closes it");
        user(&mut m, Act::Menu { app: app(), bundle: bundle.clone(), y: 100., look: Look::default() });
        assert_eq!(rows(&m).2, [MenuRow::Back, MenuRow::Unpin]);
        let back = user(&mut m, Act::Back { app: app(), bundle: bundle.clone() });
        assert_eq!(m.side_rail_menu(), None, "a second click is no other row's");
        assert_eq!(moved(&back), [(1, at(1, away[0]).frame), (2, at(2, away[1]).frame)]);
        user(&mut m, Act::Menu { app: app(), bundle: bundle.clone(), y: 100., look: Look::default() });
        assert!(!rows(&m).2.contains(&MenuRow::Back));
        assert_eq!(moved(&user(&mut m, Act::Back { app: app(), bundle: bundle.clone() })), []);
        // Hidden, none is on the desktop: placed all the same. One narrowed since: both go back.
        windows(&mut m, Vec::new());
        assert_eq!(moved(&user(&mut m, snap(&now))), [(1, left), (2, right)]);
        windows(&mut m, vec![at(1, frame(left)), at(2, [right.x, right.y, 300., right.h])]);
        assert_eq!(moved(&user(&mut m, snap(&now))), [(2, right)]);
        assert_eq!(moved(&user(&mut m, Act::Back { app: app(), bundle: bundle.clone() })).len(), 2);
        // Forgotten: a click fills the display.
        user(&mut m, Act::Menu { app: app(), bundle: bundle.clone(), y: 100., look: now.clone() });
        let gone = user(&mut m, Act::Forget { app: app(), bundle: bundle.clone() });
        assert_eq!(gone, [Effect::SaveWindowLayouts { app: app(), layouts: Vec::new() }]);
        assert_eq!(user(&mut m, Act::Forget { app: app(), bundle }), [], "its panel is shut");
        assert_eq!(moved(&user(&mut m, snap(&now))).len(), 1);
        assert_eq!(of, "Zoom");
    }

    #[test]
    fn a_snap_adds_a_window_to_undo_and_ends_the_wait_of_one_opened() {
        let (mut m, _) = two();
        let half = |x| crate::window_layout::Spot {
            kind: "AXStandardWindow".into(),
            at: Some([x, 0., 0.5, 1.]),
            ..Default::default()
        };
        m.side_rail.layouts = [("Zoom".to_string(), vec![vec![half(0.), half(0.5)]])].into();
        let snap = |look: &Look| Act::Snap { app: "Zoom".into(), bundle: None, look: look.clone() };
        // Not running: opened, and followed until a snap.
        assert_eq!(moved(&user(&mut m, snap(&Look::default()))), []);
        assert!(m.desktop().waits());
        let of = |id, frame| crate::model::desktop::Window { frame, ..window(id, "Zoom") };
        let seen = |id, f: Frame| (id, "", [f.x, f.y, f.w, f.h]);
        let (left, right) = (Frame::new(-1920., 30., 960., 1050.), Frame::new(-960., 30., 960., 1050.));
        let was = window(1, "Zoom").frame;
        m.desktop.windows = vec![of(1, was), of(2, right)];
        assert_eq!(moved(&user(&mut m, snap(&look(&[seen(1, was), seen(2, right)])))), [(1, left)]);
        assert!(!m.desktop().waits());
        // The second is small since: Undo has both.
        let small = Frame { h: 400., ..right };
        windows(&mut m, vec![of(1, left), of(2, small)]);
        assert_eq!(moved(&user(&mut m, snap(&look(&[seen(1, left), seen(2, small)])))), [(2, right)]);
        let back = user(&mut m, Act::Back { app: "Zoom".into(), bundle: None });
        assert_eq!(moved(&back), [(1, was), (2, small)]);
        // Only one a window rule leaves alone: to the front, not moved.
        m.window_rules = vec![serde_json::from_str(r#"{"app": "Zoom", "do": "ignore"}"#).unwrap()];
        assert_eq!(moved(&user(&mut m, snap(&look(&[seen(1, was)])))), []);
    }

    #[test]
    fn a_window_that_floats_is_saved_placed_and_put_back_with_the_rest() {
        let (mut m, _) = two();
        let app = || "Zoom".to_string();
        let (left, right) = ([-1920., 30., 1280., 1050.], [-640., 30., 640., 1050.]);
        let read = |frames: [[f64; 4]; 2]| {
            let of = |id, [x, y, w, h]: [f64; 4]| crate::model::desktop::Window {
                frame: Frame::new(x, y, w, h),
                floats: id == 2,
                ..window(id, "Zoom")
            };
            vec![of(2, frames[1]), of(1, frames[0])]
        };
        // Zoom's popped-out chat is a dialog.
        let look = |frames: [[f64; 4]; 2]| {
            let mut look = look(&[(2, "Meeting chat", frames[1]), (1, "Zoom Meeting", frames[0])]);
            look.windows[0].subrole = "AXSystemDialog".into();
            look
        };
        windows(&mut m, read([left, right]));
        assert!(m.desktop().reads(&read([left, right])) && !m.desktop().reads(&read([left, left])));
        let ids = |m: &Model| m.desktop().windows().iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids(&m), [1], "no tool's");
        user(&mut m, Act::Menu { app: app(), bundle: None, y: 100., look: look([left, right]) });
        assert_eq!(m.side_rail_menu_plan().unwrap().left, ["Meeting chat"], "not saved yet: left alone, and said");
        user(&mut m, Act::Keep { app: app(), bundle: None, look: look([left, right]) });
        assert_eq!(m.side_rail_menu_plan().unwrap().places.len(), 2);
        let away = [[200., 200., 500., 500.], [900., 200., 500., 500.]];
        windows(&mut m, read(away));
        let to = |[x, y, w, h]: [f64; 4]| Frame::new(x, y, w, h);
        let snapped = user(&mut m, Act::Snap { app: app(), bundle: None, look: look(away) });
        assert_eq!(moved(&snapped), [(1, to(left)), (2, to(right))]);
        // Read again where they were put: Undo still knows both.
        windows(&mut m, read([left, right]));
        let back = user(&mut m, Act::Back { app: app(), bundle: None });
        assert_eq!(moved(&back), [(1, to(away[0])), (2, to(away[1]))]);
        // Hidden: placed all the same, the chat still no tool's.
        windows(&mut m, Vec::new());
        assert_eq!(moved(&user(&mut m, Act::Snap { app: app(), bundle: None, look: look(away) })).len(), 2);
        assert_eq!(ids(&m), [1]);
        // Nothing saved, a standard window kept on top in front: the ordinary one fills the display.
        m.side_rail.layouts.clear();
        windows(&mut m, read(away));
        let mut note = look(away);
        note.windows[0].subrole = "AXStandardWindow".into();
        let filled = moved(&user(&mut m, Act::Snap { app: app(), bundle: None, look: note }));
        assert_eq!(filled.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_layout_for_each_set_of_windows_and_the_projector_shines_the_one_a_click_goes_by() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["zoom.us".into()]);
        let (app, bundle) = (|| "zoom.us".to_string(), || Some("us.zoom.xos".to_string()));
        let (big, side) = ([-1920., 30., 1280., 1050.], [-640., 30., 640., 1050.]);
        let (top, low) = ([-640., 30., 640., 525.], [-640., 555., 640., 525.]);
        let two = look(&[(1, "Zoom Meeting", big), (2, "Weekly sync", side)]);
        let three = look(&[(3, "Zoom Workplace", low), (1, "Zoom Meeting", big), (2, "Weekly sync", top)]);
        let is = |n: u32| (1..=n).map(|id| window(id, "zoom.us")).collect::<Vec<_>>();
        let keep = |look: &Look| Act::Keep { app: app(), bundle: bundle(), look: look.clone() };
        let menu = |look: &Look| Act::Menu { app: app(), bundle: bundle(), y: 100., look: look.clone() };
        let snap = |look: &Look| Act::Snap { app: app(), bundle: bundle(), look: look.clone() };
        windows(&mut m, is(3));
        assert_eq!(m.side_rail_projector(), None);
        user(&mut m, menu(&three));
        assert_eq!(m.side_rail_menu_plan().unwrap().saved, None);
        user(&mut m, keep(&three));
        let four = m.side_rail_menu_frame().unwrap().h;
        assert_eq!(
            four,
            MENU_WORDS + MENU_MAP + MENU_GAP + MENU_RULE + 3. * MENU_WINDOW + 4. * MENU_ROW + 2. * MENU_PAD
        );
        let (over, lamp) = m.side_rail_projector().unwrap();
        assert_eq!((over.x, over.w, lamp), (-1920. + WIDTH, 1920. - WIDTH, (-1920. + WIDTH, 149.)));
        // The chat closed, and saved without it: written with the first, by its bundle id.
        windows(&mut m, is(2));
        let written = user(&mut m, keep(&two));
        let Effect::SaveWindowLayouts { app: key, layouts } = &written[0] else { panic!("{written:?}") };
        assert_eq!((key.as_str(), layouts.iter().map(Vec::len).collect::<Vec<_>>()), ("us.zoom.xos", vec![2, 3]));
        // Each set goes by its own, as the panel shows.
        let away = |of: &Look| {
            let mut of = of.clone();
            of.windows.iter_mut().for_each(|s| s.frame = Frame::new(100., 100., 500., 500.));
            of
        };
        for (n, of) in [(2, &two), (3, &three)] {
            windows(&mut m, is(n));
            m.side_rail.shut();
            user(&mut m, menu(&away(of)));
            let shown: Vec<_> = m.side_rail_menu_plan().unwrap().places.iter().map(|p| (p.window, p.to)).collect();
            assert!(of.windows.iter().all(|s| shown.contains(&(s.window, s.frame))), "{shown:?}");
            assert_eq!(moved(&user(&mut m, snap(&away(of)))), shown);
        }
        // Forgotten, the other stays.
        user(&mut m, menu(&three));
        let left = user(&mut m, Act::Forget { app: app(), bundle: bundle() });
        assert!(
            matches!(&left[..], [Effect::SaveWindowLayouts { layouts, .. }] if layouts.len() == 1 && layouts[0].len() == 2)
        );
    }

    #[test]
    fn the_open_panel_follows_its_apps_windows_and_a_save_with_the_rail_pinned_is_as_wide() {
        let (mut m, _) = two();
        user(&mut m, Act::Pin);
        windows(&mut m, (1..=2).map(|id| window(id, "Slack")).collect());
        let (left, right) = ([-1868., 30., 934., 1050.], [-934., 30., 934., 1050.]);
        user(&mut m, Act::Menu { app: "Slack".into(), bundle: None, y: 100., look: look(&[(1, "general", left)]) });
        assert_eq!(m.side_rail_menu().unwrap().0.windows, 1);
        let both = look(&[(2, "Huddle", right), (1, "general", left)]);
        let seen = Act::Seen { look: both.clone() };
        assert!(m.refusal(&Action::SideRail(seen.clone()), Origin::Socket).is_some());
        m.update(Action::SideRail(seen).sent_by(Origin::System));
        assert_eq!(m.side_rail_menu().unwrap().0.windows, 2);
        user(&mut m, Act::Keep { app: "Slack".into(), bundle: None, look: both });
        let to: Vec<_> = m.side_rail_menu_plan().unwrap().places.iter().map(|p| (p.window, p.to)).collect();
        let frame = |[x, y, w, h]: [f64; 4]| Frame::new(x, y, w, h);
        assert_eq!(to, [(1, frame(left)), (2, frame(right))]);
    }

    #[test]
    fn a_click_again_as_an_app_starts_still_follows_it_past_its_splash() {
        let (mut m, _) = two();
        let snap = |look: Look| Act::Snap { app: "Zoom".into(), bundle: None, look };
        user(&mut m, snap(Look::default()));
        windows(&mut m, vec![window(1, "Zoom")]);
        assert!(m.desktop().waits());
        user(&mut m, snap(look(&[(1, "", [100., 100., 500., 500.])])));
        assert!(m.desktop().waits());
    }

    #[test]
    fn the_menu_goes_with_the_pointer_a_client_opens_none_and_no_window_there_saves_nothing() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Zoom".into()]);
        let menu = || Act::Menu { app: "Zoom".into(), bundle: None, y: 100., look: Look::default() };
        assert_eq!(m.refusal(&Action::SideRail(menu()), Origin::Socket), Some(USERS_ALONE));
        user(&mut m, menu());
        assert_eq!(m.side_rail_menu().unwrap().1, [MenuRow::Unpin]);
        assert_eq!(user(&mut m, Act::Keep { app: "Zoom".into(), bundle: None, look: Look::default() }), []);
        assert!(at(&mut m, -500., 0) && !at(&mut m, -500., LEAVE_MS));
        assert_eq!(m.side_rail_menu(), None);
        // Again: closed.
        user(&mut m, menu());
        user(&mut m, menu());
        assert_eq!(m.side_rail_menu(), None);
    }

    #[test]
    fn the_code_backdrop_fills_the_display_under_the_apps_on_it() {
        let (mut m, displays) = two();
        let all = Frame::new(-1920., 30., 1920., 1050.);
        let front = |m: &Model| m.side_rail().map(|rail| (rail.code, rail.code_front));
        let read = |m: &mut Model, x: f64, front: bool| {
            let mut mail = window(3, "Mail");
            (mail.frame.x, mail.front) = (x, front);
            windows(m, vec![mail]);
        };
        read(&mut m, 100., true);
        user(&mut m, Act::Code);
        assert_eq!((m.side_rail_code_frame(), front(&m)), (Some(displays[0].frame), Some((true, true))));
        assert_eq!(m.side_rail_code_room(), Some(Frame { x: 0., y: 30., ..all }));
        // The rail comes and goes over it.
        assert!(at(&mut m, -500., 0) && !at(&mut m, -500., 5000));
        // The user in an app on ottospace's display: nothing covers it. An app brought here does.
        read(&mut m, 200., false);
        read(&mut m, 200., true);
        assert_eq!(front(&m), Some((true, true)));
        assert_eq!(moved(&user(&mut m, app("Mail"))), [(3, all)]);
        assert_eq!(front(&m), Some((true, false)));
        // Its button brings it over that, then closes it.
        read(&mut m, -1000., true);
        user(&mut m, Act::Code);
        assert_eq!(front(&m), Some((true, true)));
        // The same app still in front is under it; the user back in it is over it.
        read(&mut m, -900., true);
        assert_eq!(front(&m), Some((true, true)));
        read(&mut m, -900., false);
        read(&mut m, -900., true);
        assert_eq!(front(&m), Some((true, false)));
        // Over it by their order, or the user's own window brought there: the same.
        user(&mut m, Act::Code);
        m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
        assert_eq!(front(&m), Some((true, false)));
        read(&mut m, 200., true);
        user(&mut m, Act::Code);
        read(&mut m, 200., true);
        assert_eq!(front(&m), Some((false, false)), "nothing there: closed");
        user(&mut m, Act::Code);
        read(&mut m, -900., true);
        assert_eq!(front(&m), Some((true, false)));
        // Its display unplugged and back: under the apps there.
        user(&mut m, Act::Code);
        assert_eq!(front(&m), Some((true, true)));
        on(&mut m, &displays[1..], "b");
        on(&mut m, &displays, "b");
        assert_eq!(front(&m), Some((true, false)));
        // With no app there it is what the user sees: closed.
        windows(&mut m, Vec::new());
        user(&mut m, Act::Code);
        assert_eq!(front(&m), Some((false, false)));
        user(&mut m, Act::Code);
        user(&mut m, Act::Pin);
        assert_eq!(m.side_rail_code_frame(), Some(displays[0].frame));
        assert_eq!(m.side_rail_code_room(), Some(Frame::new(WIDTH, 30., 1920. - WIDTH, 1050.)));
        user(&mut m, Act::Pin);
        // Its city is the front workspace's: a place on show, while there is a rail.
        assert!(m.empty_places().contains(&At::Rail));
        on(&mut m, &displays[1..], "b");
        assert!(!m.empty_places().contains(&At::Rail));
        on(&mut m, &displays, "b");
        user(&mut m, Act::Code);
        assert_eq!(m.side_rail_code_frame(), None);
    }

    #[test]
    fn the_pointer_under_the_grid_is_off_it() {
        let (mut m, _) = two();
        user(&mut m, Act::Grid { recent: Vec::new() });
        let grid = m.side_rail_grid_frame().unwrap();
        let mut to = |x, y, now| {
            m.update(Action::SideRail(Act::Pointer { x, y, now, held: false }).sent_by(Origin::System));
            m.side_rail().unwrap().grid
        };
        let x = grid.x + 20.;
        // Between the two, on it, then just under it.
        assert!(to(grid.x - 2., grid.y + 5., 0) && to(x, grid.y + 5., 2000));
        assert!(to(x, grid.y + grid.h + 5., 3000) && !to(x, grid.y + grid.h + 5., 3000 + LEAVE_MS));
    }

    #[test]
    fn apps_are_pinned_unpinned_and_moved_however_many() {
        let (mut m, _) = two();
        let pin = |m: &mut Model, app: &str| user(m, Act::PinApp { app: app.into() });
        let to = |m: &mut Model, app: &str, to| user(m, Act::MoveApp { app: app.into(), to });
        let saved = |apps: &[&str]| [Effect::SaveRailApps { apps: apps.iter().map(|a| a.to_string()).collect() }];
        assert_eq!(pin(&mut m, "A"), saved(&["A"]));
        for app in ["B", "C", "D"] {
            pin(&mut m, app);
        }
        assert_eq!(pin(&mut m, "E"), saved(&["A", "B", "C", "D", "E"]));
        assert_eq!(pin(&mut m, "b"), saved(&["A", "C", "D", "E"]));
        assert_eq!(pin(&mut m, "/bin/sh"), []);
        // Up, down past the end; where it is, or no pin: nothing written.
        assert_eq!(to(&mut m, "e", 0), saved(&["E", "A", "C", "D"]));
        assert_eq!(to(&mut m, "A", 9), saved(&["E", "C", "D", "A"]));
        assert_eq!(to(&mut m, "A", 3), []);
        assert_eq!(to(&mut m, "B", 0), []);
        m.update(Action::SideRail(Act::MoveApp { app: "A".into(), to: 0 }).sent_by(Origin::Socket));
        assert_eq!(m.side_rail_apps(), ["E", "C", "D", "A"], "the user's alone");
    }

    #[test]
    fn clicked_again_undo_still_puts_the_window_where_it_was() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Slack".into()]);
        windows(&mut m, vec![window(2, "Slack")]);
        user(&mut m, app("Slack"));
        // It took a little less than asked, as a terminal does.
        let mut less = window(2, "Slack");
        less.frame = Frame::new(-1920., 30., 1913., 1041.);
        for _ in 0..30 {
            windows(&mut m, vec![less.clone()]);
            user(&mut m, app("Slack"));
        }
        let undone = m.update(Action::LayoutUndo.sent_by(Origin::User));
        assert_eq!(moved(&undone), [(2, Frame::new(100., 100., 600., 400.))]);
    }

    #[test]
    fn the_users_click_outlasts_an_agents_open_of_the_same_app() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Slack".into()]);
        let id = "com.example.Slack";
        let agents = |app: &str| {
            let region = Some(crate::model::desktop::Region::Left);
            Action::AppOpen { app: app.into(), region }.sent_by(Origin::Socket)
        };
        // Named one way before the click and another after it.
        m.update(agents("Slack"));
        user(&mut m, Act::App { app: "Slack".into(), bundle: Some(id.into()) });
        m.update(agents(id));
        assert_eq!(moved(&windows(&mut m, vec![window(2, "Slack")])), [(2, Frame::new(-1920., 30., 1920., 1050.))]);
        let undone = m.update(Action::LayoutUndo.sent_by(Origin::User));
        assert_eq!(moved(&undone), [(2, Frame::new(100., 100., 600., 400.))]);
    }

    #[test]
    fn an_app_with_no_window_goes_there_once_it_has_one() {
        let (mut m, displays) = two();
        m.side_rail.pin_apps(&["Slack".into()]);
        assert_eq!(user(&mut m, app("Slack")), [Effect::OpenApp { app: "Slack".into(), front: true }]);
        assert_eq!(moved(&windows(&mut m, vec![window(1, "Zoom")])), []);
        let fills = Frame::new(-1920., 30., 1920., 1050.);
        assert_eq!(moved(&windows(&mut m, vec![window(1, "Zoom"), window(2, "Slack")])), [(2, fills)]);
        // The display unplugged: no rail. The pins outlive it.
        on(&mut m, &displays[1..], "b");
        assert_eq!(user(&mut m, app("Slack")), []);
        assert_eq!(m.side_rail_apps(), ["Slack"]);
    }

    #[test]
    fn an_app_that_starts_with_a_splash_has_its_own_window_brought_too() {
        let (mut m, _) = two();
        let to = Frame::new(-1920., 30., 1920., 1050.);
        let sized = |id, w, h| {
            let mut window = window(id, "Zoom");
            (window.frame.w, window.frame.h) = (w, h);
            window
        };
        m.side_rail.pin_apps(&["Zoom".into()]);
        // Clicked again over the splash: it is still followed.
        user(&mut m, app("Zoom"));
        assert_eq!(moved(&windows(&mut m, vec![sized(1, 300., 200.)])), [(1, to)]);
        user(&mut m, app("Zoom"));
        // The splash gone, its window comes; its app then puts it where it last was: brought back.
        assert_eq!(moved(&windows(&mut m, vec![])), []);
        assert_eq!(moved(&windows(&mut m, vec![sized(2, 900., 600.)])), [(2, to)]);
        assert_eq!(moved(&windows(&mut m, vec![sized(2, 900., 600.)])), [(2, to)]);
        // Once: a second time is the user's own.
        assert_eq!(moved(&windows(&mut m, vec![sized(2, 900., 600.)])), []);
        // A dialog of it is left alone; later, so is the window: the user's to move.
        let mut there = sized(2, 900., 600.);
        there.frame = to;
        windows(&mut m, vec![there.clone()]);
        assert_eq!(moved(&windows(&mut m, vec![sized(3, 200., 100.), there])), []);
        assert_eq!(moved(&windows(&mut m, vec![sized(2, 900., 600.)])), []);
        for _ in 0..20 {
            windows(&mut m, vec![sized(2, 900., 600.)]);
        }
        assert!(!m.desktop().waits());
        assert_eq!(moved(&windows(&mut m, vec![sized(4, 1200., 900.)])), []);
    }

    #[test]
    fn undo_puts_a_started_app_back_where_it_came_up_and_follows_it_no_more() {
        let (mut m, _) = two();
        m.side_rail.pin_apps(&["Zoom".into()]);
        user(&mut m, app("Zoom"));
        let up = window(1, "Zoom");
        for _ in 0..2 {
            assert_eq!(moved(&windows(&mut m, vec![up.clone()])).len(), 1);
        }
        let undone = m.update(Action::LayoutUndo.sent_by(Origin::User));
        assert_eq!(moved(&undone), [(1, up.frame)]);
        assert!(!m.desktop().waits());
        assert_eq!(m.update(Action::LayoutUndo.sent_by(Origin::User)), []);
    }

    #[test]
    fn only_the_user_moves_it_and_only_the_shell_says_where_the_pointer_is() {
        let (m, _) = two();
        let why = |act, origin| m.refusal(&Action::SideRail(act), origin);
        let drop = Act::Drop { x: 0., y: 0., window: Frame::new(0., 0., 1., 1.) };
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!((why(Act::Pin, origin), why(drop.clone(), origin)), (Some(USERS_ALONE), Some(USERS_ALONE)));
        }
        assert_eq!(why(Act::Pointer { x: 0., y: 0., now: 0, held: false }, Origin::Socket), Some(SHELLS_ALONE));
        let off = crate::features::Features::default();
        let mut m = m;
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.side_rail(), None);
    }
}
