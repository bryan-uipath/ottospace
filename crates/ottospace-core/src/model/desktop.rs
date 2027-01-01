//! Desktop tools: the desktop's windows as the shell read them, what each
//! app grants agents (Off, See, Act), the arrange switch, and placing, tiling and undoing.
//! Design: `docs/ai/desktop-tools.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Action, Confirm, Effect, Kind, Model, Origin, STALE_PASS};
use crate::agent_mode::{self, AppUse, Level};
use crate::ax::Frame;
use crate::features::Feature;
use crate::tasks::{Caller, TaskId};

/// Why a client may not say what the desktop's windows are.
pub const SHELLS_ALONE: &str = "only Taloplex reads the desktop's windows";
/// Why anyone but the user may not grant an app.
pub const USERS_ALONE: &str = "only the user grants an app";
/// After See and act in an app's menu while `desktop_act` is off.
pub(crate) const ACT_LATER: &str = " (only sees, for now)";
/// Why an agent may not arrange: `desktop_arrange` is off.
pub const ARRANGE_OFF: &str = "arranging windows is off in settings (desktop_arrange)";
/// Why an agent may not move the window the user is in.
pub const FRONTMOST: &str = "that is the window the user is in: only the user moves it";
/// Why a place or tile names a window ottospace has not seen.
pub const NO_WINDOW: &str = "no such window";
/// Why a place or tile names a display that is not there.
pub const NO_DISPLAY: &str = "no such display";
/// Why an agent may not undo the user's own arrangement.
pub const USERS_UNDO: &str = "the last arrangement was the user's: only the user undoes it";
/// Why a rect is refused: it needs a size.
pub const BAD_RECT: &str = "a rect needs a width and height of 1 or more";
/// Why an agent's undo does nothing: none to undo, or the user moved those windows since.
pub const NOTHING_TO_UNDO: &str = "nothing to undo: no arrangement, or the user has moved those windows since";
/// Why a tile names no window.
pub const NO_WINDOWS: &str = "name one window or more";
/// Why `app_open` is refused: an app's name or bundle id is no path or flag.
pub const BAD_APP: &str = "give an app's name or bundle id: not empty, no `/`, no leading `-`";

/// A running process of the app `open_app` names, and the window its name would mean (none: none may go in a pane).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Running {
    pub pid: i32,
    pub window: Option<u32>,
}

/// The process `open_app` means by `name` alone: the only one, else the only one with a window. Several: refused,
/// each one's window named, never one picked silently.
pub fn one_running(name: &str, running: &[Running]) -> Result<Running, String> {
    let shown: Vec<(Running, u32)> = running.iter().filter_map(|r| Some((*r, r.window?))).collect();
    match (running, &shown[..]) {
        ([], _) => Err(format!("{name} is not running")),
        (_, [(only, _)]) => Ok(*only),
        // None may go in a pane: the shell says why of the first.
        ([first, ..], []) => Ok(*first),
        (_, several) => {
            let each: Vec<String> = several.iter().map(|(r, id)| format!("{id} (pid {})", r.pid)).collect();
            let (n, each) = (several.len(), each.join(", "));
            Err(format!("{name} runs {n} times: name a `window`, an id from `windows`. Their main ones: {each}"))
        }
    }
}

/// Why a window is not read or acted on: the user cannot see the window (`in_view`).
pub const NOT_IN_VIEW: &str = "that window is not in view: it is covered, minimized, on another Space, or the screen is locked. Ask the user to bring it up";
/// Why no window is read or acted on with no task's pass.
pub const NO_PASS: &str =
    "only a task's agent reads or acts on a window: run it from the agent Taloplex started for the task (its pass)";
/// Why `window_press` and `window_set` are refused: the user is in the window (`users`).
pub const USER_IN: &str = "the user is in that window, or in one of its app's over it: only they act there. Wait, or ask them to leave it to you";
/// Why they are refused: something is over the control.
pub const COVERED: &str = "that control is covered or off screen: ask the user to bring it into view";
/// How much of a window must show for the user to have it in view: half.
const IN_VIEW: f64 = 0.5;

/// How many arrangements Undo goes back over.
const UNDO_DEPTH: usize = 20;
/// How many reads of the windows an opened app's placement waits for its new window: an app
/// already open may make none. 40 s, at the reads' pace while one waits.
const PENDING_READS: u8 = 80;
/// Reads (10 s) an app opened from the side rail is followed once a window of it is placed: its first may
/// be a splash, and its own comes after.
const SETTLE_READS: u8 = 20;
/// Reads (a second or so) in which a placed window found elsewhere was put back by its app as it started, not moved
/// by the user.
const RESTORE_READS: u8 = 3;

/// A window on the desktop, as the shell read it. Its title is the user's data: never in the state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: u32,
    pub pid: i32,
    /// Its app's bundle id, else its name.
    pub app: String,
    /// Its app's name, as the Dock shows it: `Slack`.
    pub name: String,
    pub frame: Frame,
    pub title: String,
    /// The window the user is in: the front app's front window.
    pub front: bool,
    /// It floats over ordinary windows (Zoom's popped-out chat): a layout's to place, no tool's.
    #[serde(default)]
    pub floats: bool,
}

/// A window as `taloplex.windows.list` gives it (`AppWindow` in `api.ts`): to whom the user let see titles.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listed {
    pub id: u32,
    /// macOS's own name for it (`AXIdentifier`).
    pub identifier: Option<String>,
    pub app: String,
    pub title: String,
    pub frame: Frame,
    pub front: bool,
}

impl From<Window> for Listed {
    fn from(w: Window) -> Self {
        Self { id: w.id, identifier: None, app: w.app, title: w.title, frame: w.frame, front: w.front }
    }
}

/// Where on a display's usable area (`Display::usable`) a window goes: a half, all of it, or a
/// rect from its top left, clamped to it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Left,
    Right,
    Full,
    Rect(Frame),
}

/// A window to `frame`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub window: u32,
    pub pid: i32,
    pub frame: Frame,
}

/// A window as an agent's `windows` gives it: its title only while its app grants See or more.
#[derive(Debug, PartialEq, Serialize)]
pub struct WindowView {
    pub id: u32,
    pub app: String,
    pub name: String,
    /// The display under its middle, as `displays` numbers them.
    pub display: Option<usize>,
    pub frame: Frame,
    /// The window the user is in: only the user moves it.
    pub front: bool,
    /// What its app grants agents.
    pub level: Level,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A display as `displays` gives it: windows are placed by its index.
#[derive(Debug, PartialEq, Serialize)]
pub struct DisplayView {
    pub index: usize,
    pub frame: Frame,
    /// Where windows go: below the menu bar, beside the Dock.
    pub visible: Frame,
    pub main: bool,
}

/// The desktop as the core knows it.
#[derive(Clone, Debug)]
pub struct Desktop {
    pub(crate) windows: Vec<Window>,
    /// Those that float (`Window::floats`), apart: only layouts and Undo know them.
    floating: Vec<Window>,
    /// Each app's level, by `Window::app`. An app not here is Off.
    pub(crate) grants: BTreeMap<String, Level>,
    /// Agents may arrange (`desktop_arrange`).
    pub(crate) arrange: bool,
    /// Each arrangement's windows as they were, the last at the end.
    undo: Vec<Undone>,
    /// Apps opened to go in a region: each one's first new window goes there.
    pending: Vec<Pending>,
    /// The apps' menu's list as it opened: a window that comes meanwhile never shifts a row.
    pub(crate) listed: Vec<(String, String)>,
    /// When each window was last read and looked at for a task (`window_read`, `window_look`).
    pub(crate) read: BTreeMap<(u32, AppUse), u64>,
    /// The task that last acted on each window, and when its turn there ends. Not the cursor's: another task's
    /// read takes that.
    pub(crate) acted: BTreeMap<u32, (TaskId, u64)>,
    /// The used windows the user went into since: no task's until its next use.
    pub(crate) taken: BTreeSet<u32>,
}

/// Where a window is now, as the window server lists it: its frame, and those of the windows in
/// front of it (ottospace's own too).
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub frame: Frame,
    pub over: Vec<Frame>,
}

/// How far a task's use of a desktop window is.
#[derive(Clone, Debug, PartialEq)]
pub enum UseStep {
    /// Let through: its time counts for the limit. No row yet.
    Started,
    Served,
    /// As it started or as it ended: why.
    Refused(String),
    /// An act that reached the app: where it was aimed in the window, what it set, what its agent says it
    /// is doing, and why it failed, if it did.
    Acted {
        /// When it was asked: its step's time in the audit, and its row's.
        asked: u64,
        target: Option<crate::Rect>,
        typed: Option<String>,
        status: Option<String>,
        failed: Option<String>,
    },
}

/// Whether half or more of a window shows on `displays`, under the windows over it.
pub fn in_view(seen: &Seen, displays: &[Frame]) -> bool {
    share_shown(seen.frame, seen, displays) >= IN_VIEW
}

/// Whether an agent may act at `at` in the window by what is on screen: the window in view, and the control
/// whole, in the window and under nothing. `displays`: each one's frame, and its area clear of the Dock and
/// menu bar, which counts but for a full-screen window.
pub fn act_shows(seen: &Seen, at: Frame, displays: &[(Frame, Frame)]) -> bool {
    let frames: Vec<Frame> = displays.iter().map(|(frame, _)| *frame).collect();
    let clear: Vec<Frame> =
        (displays.iter()).map(|(frame, usable)| if seen.frame.holds(frame) { *frame } else { *usable }).collect();
    let control = Frame::new(seen.frame.x + at.x, seen.frame.y + at.y, at.w, at.h);
    let within = control.clip(&seen.frame);
    // An app's frames are off by up to a point; the cells' sum is rounded.
    let whole = within.w >= control.w - 1. && within.h >= control.h - 1.;
    whole && in_view(seen, &frames) && share_shown(within, seen, &clear) >= 0.999
}

/// Whether the user is in window `of` when `front` is the front one, each its id, process and frame: that
/// window, or one of its app's over it (a sheet is a window of its own).
pub fn users(front: (u32, i32, Frame), of: (u32, i32, Frame)) -> bool {
    front.0 == of.0 || front.1 == of.1 && front.2.intersects(&of.2)
}

/// Where a cursor is drawn over the window, so never over another: the largest part with nothing over it that
/// holds `target` (in the window's points), if any.
fn clear_part(seen: &Seen, target: Option<Frame>, displays: &[Frame]) -> Option<Frame> {
    let target = target.map(|t| {
        let t = Frame::new(seen.frame.x + t.x, seen.frame.y + t.y, t.w, t.h).clip(&seen.frame);
        // Less a point a side: an app's frames are rounded.
        Frame::new(t.x + 1., t.y + 1., (t.w - 2.).max(0.), (t.h - 2.).max(0.))
    });
    let (xs, ys, shown) = cells(seen.frame, seen, displays);
    let mut best: Option<Frame> = None;
    for top in 0..shown.len() {
        // The columns clear from `top` down to `bottom`: each run of them is a clear part.
        let mut clear = vec![true; xs.len() - 1];
        for (bottom, row) in shown.iter().enumerate().skip(top) {
            clear.iter_mut().zip(row).for_each(|(clear, shown)| *clear &= shown);
            let mut left = 0;
            for col in 0..=clear.len() {
                if clear.get(col) == Some(&true) {
                    continue;
                }
                let part = Frame::new(xs[left], ys[top], xs[col] - xs[left], ys[bottom + 1] - ys[top]);
                let larger = best.is_none_or(|best| part.w * part.h > best.w * best.h);
                if col > left && larger && target.is_none_or(|target| part.holds(&target)) {
                    best = Some(part);
                }
                left = col + 1;
            }
        }
    }
    best
}

/// Every part of the window under nothing, in its points: none over another.
fn clear_parts(seen: &Seen, displays: &[Frame]) -> Vec<Frame> {
    let (xs, ys, shown) = cells(seen.frame, seen, displays);
    let mut parts = Vec::new();
    for (y, row) in ys.windows(2).zip(&shown) {
        let mut left = 0;
        for col in 0..=row.len() {
            if row.get(col) != Some(&true) {
                if col > left {
                    parts.push(Frame::new(
                        xs[left] - seen.frame.x,
                        y[0] - seen.frame.y,
                        xs[col] - xs[left],
                        y[1] - y[0],
                    ));
                }
                left = col + 1;
            }
        }
    }
    parts
}

/// How much of `whole` (a part of the window `seen`) shows on `displays`, 0 to 1.
fn share_shown(whole: Frame, seen: &Seen, displays: &[Frame]) -> f64 {
    if !(whole.w > 0. && whole.h > 0.) {
        return 0.;
    }
    let (xs, ys, shown) = cells(whole, seen, displays);
    let mut area = 0.;
    for (y, row) in ys.windows(2).zip(&shown) {
        for (x, _) in xs.windows(2).zip(row).filter(|(_, shown)| **shown) {
            area += (x[1] - x[0]) * (y[1] - y[0]);
        }
    }
    area / (whole.w * whole.h)
}

/// `whole` cut in cells by every edge over it, each wholly covered or not: the cuts across and down, and
/// whether each cell shows, by row.
fn cells(whole: Frame, seen: &Seen, displays: &[Frame]) -> (Vec<f64>, Vec<f64>, Vec<Vec<bool>>) {
    let cuts = |from: f64, to: f64, edges: fn(&Frame) -> [f64; 2]| {
        let mut cuts: Vec<f64> = seen.over.iter().chain(displays).flat_map(edges).chain([from, to]).collect();
        cuts.retain(|at| (from..=to).contains(at));
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        cuts
    };
    let xs = cuts(whole.x, whole.x + whole.w, |f| [f.x, f.x + f.w]);
    let ys = cuts(whole.y, whole.y + whole.h, |f| [f.y, f.y + f.h]);
    let shows = |x: &[f64], y: &[f64]| {
        let (cx, cy) = ((x[0] + x[1]) / 2., (y[0] + y[1]) / 2.);
        let on = |f: &Frame| cx > f.x && cx < f.x + f.w && cy > f.y && cy < f.y + f.h;
        displays.iter().any(on) && !seen.over.iter().any(on)
    };
    let shown = ys.windows(2).map(|y| xs.windows(2).map(|x| shows(x, y)).collect()).collect();
    (xs, ys, shown)
}

/// An arrangement's windows as they were, and whether the user made it.
#[derive(Clone, Debug)]
struct Undone {
    by_user: bool,
    moves: Vec<Move>,
    /// Where each went: a window the user moved since is not an agent's to put back.
    placed: Vec<Move>,
}

/// An app as asked for: by a name or bundle id, and its bundle id where known.
#[derive(Clone, Debug)]
struct AppId {
    named: String,
    bundle: Option<String>,
}

impl AppId {
    /// Its bundle id settles it: another app may have its name.
    fn owns(&self, window: &Window) -> bool {
        match &self.bundle {
            Some(bundle) => window.app.eq_ignore_ascii_case(bundle),
            None => names(window, &self.named),
        }
    }

    fn same(&self, other: &AppId) -> bool {
        let ids = |app: &AppId| [Some(app.named.to_lowercase()), app.bundle.as_ref().map(|b| b.to_lowercase())];
        ids(self).iter().flatten().any(|id| ids(other).iter().flatten().any(|o| o == id))
    }
}

#[derive(Clone, Debug)]
struct Pending {
    app: AppId,
    /// None: it fills the side rail's display, wherever that is by then.
    region: Option<Region>,
    /// The app's windows when it was asked for: a new one is not among them.
    seen: Vec<u32>,
    by_user: bool,
    /// Reads of the windows since.
    reads: u8,
    /// The side rail's: the window placed last.
    placed: Option<Placed>,
}

#[derive(Clone, Debug)]
struct Placed {
    window: u32,
    /// Before it was placed.
    area: f64,
    /// Reads in a row that saw it since.
    reads: u8,
    /// Its app moved it as it started, and it was brought back: once.
    put_back: bool,
}

impl Default for Desktop {
    fn default() -> Self {
        Desktop {
            windows: Vec::new(),
            grants: BTreeMap::new(),
            arrange: true,
            floating: Vec::new(),
            undo: Vec::new(),
            pending: Vec::new(),
            listed: Vec::new(),
            read: BTreeMap::new(),
            acted: BTreeMap::new(),
            taken: BTreeSet::new(),
        }
    }
}

impl Desktop {
    /// The windows as last read.
    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    /// Whether `read` is what is known already.
    pub fn reads(&self, read: &[Window]) -> bool {
        let of = |floats| read.iter().filter(move |w| w.floats == floats);
        of(false).eq(&self.windows) && of(true).eq(&self.floating)
    }

    /// Window `id`, one that floats too.
    pub(super) fn window(&self, id: u32) -> Option<&Window> {
        self.windows.iter().chain(&self.floating).find(|w| w.id == id)
    }

    /// Whether an opened app's placement waits on the next reads.
    pub fn waits(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// The grants as the settings say: an Off one is no grant.
pub(super) fn grants_read(grants: Option<&BTreeMap<String, Level>>) -> BTreeMap<String, Level> {
    grants.into_iter().flatten().filter(|(_, level)| **level != Level::Off).map(|(a, l)| (a.clone(), *l)).collect()
}

/// Whether `app` names `window`'s app: its bundle id or its name, in any case.
pub(super) fn names(window: &Window, app: &str) -> bool {
    window.app.eq_ignore_ascii_case(app) || window.name.eq_ignore_ascii_case(app)
}

/// `region` of `display`.
pub(crate) fn region_frame(display: Frame, region: Region) -> Frame {
    let half = (display.w / 2.).floor();
    match region {
        Region::Left => Frame::new(display.x, display.y, half, display.h),
        Region::Right => Frame::new(display.x + half, display.y, display.w - half, display.h),
        Region::Full => display,
        // Clamped: 3000 wide on a 1600 area is 1600 wide at its left; x 1500 of 800 wide, x 800.
        Region::Rect(r) => {
            let (w, h) = (r.w.min(display.w), r.h.min(display.h));
            Frame::new(display.x + r.x.clamp(0., display.w - w), display.y + r.y.clamp(0., display.h - h), w, h)
        }
    }
}

/// Whether a window at `a` is where `b` says: a point or two of rounding apart at most.
pub fn near(a: Frame, b: Frame) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().all(|d| d.abs() <= 2.)
}

/// Whether a window at `a` was put at `b`: a size its app would not take is no move of the user's.
fn put_at(a: Frame, b: Frame) -> bool {
    (a.x - b.x).abs() <= 2. && (a.y - b.y).abs() <= 2.
}

/// Whether `app` can be an app's name or bundle id: never a path or a flag.
pub(super) fn app_named(app: &str) -> bool {
    !(app.trim().is_empty() || app.contains('/') || app.starts_with('-'))
}

/// Whether `region` is one a window can go to: a rect needs a size.
fn sized(region: Region) -> bool {
    match region {
        Region::Rect(r) => [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w >= 1. && r.h >= 1.,
        _ => true,
    }
}

/// `n` columns of `display`, left to right, the last taking what rounding left.
pub(crate) fn columns(display: Frame, n: usize) -> Vec<Frame> {
    let w = (display.w / n.max(1) as f64).floor();
    (0..n)
        .map(|i| {
            let x = display.x + w * i as f64;
            let w = if i + 1 == n { display.x + display.w - x } else { w };
            Frame::new(x, display.y, w, display.h)
        })
        .collect()
}

/// Whether `action` is the desktop's: carried out by `desktop_act`.
pub(super) fn acts_on(action: &Action) -> bool {
    matches!(
        action,
        Action::DesktopWindows { .. }
            | Action::DesktopGrant { .. }
            | Action::WindowPlace { .. }
            | Action::WindowTile { .. }
            | Action::AppOpen { .. }
            | Action::LayoutUndo
            | Action::WindowUsed { .. }
            | Action::AuditsRead { .. }
            | Action::AuditDelete { .. }
    )
}

/// How long a window stays its task's, and its app in use, after the last use, in ms: agents think between acts.
const IN_USE_MS: u64 = 60_000;
/// As many apps in use as the side rail has room for.
const IN_USE_MOST: usize = 4;

/// An app a task's agent uses in no pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InUse {
    /// Its bundle id, and its name.
    pub app: String,
    pub name: String,
    pub task: TaskId,
    /// `Slack · T1 Sending it · pressed`.
    pub says: String,
    /// Its cursor shows, or the window is still the task's (`window_claimed`).
    pub live: bool,
}

impl Model {
    /// The desktop's windows, the grants and the switch.
    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// How many apps grant agents See or Act.
    pub fn desktop_granted(&self) -> usize {
        self.desktop.grants.len()
    }

    /// The level `app` grants agents: Off until the user grants it.
    pub fn desktop_level(&self, app: &str) -> Level {
        self.desktop.grants.get(app).copied().unwrap_or(Level::Off)
    }

    /// The desktop's windows for `caller`, front to back: a title only to a task's agent, of an
    /// app at See or more; a dead pass nothing.
    pub fn windows_view(&self, caller: Caller) -> Result<Vec<WindowView>, &'static str> {
        if caller == Caller::Unknown {
            return Err(STALE_PASS);
        }
        let task = matches!(caller, Caller::Task(_));
        let view = |w: &Window| {
            let level = self.desktop_level(&w.app);
            WindowView {
                id: w.id,
                app: w.app.clone(),
                name: w.name.clone(),
                display: self.display_under(w.frame),
                frame: w.frame,
                front: w.front,
                level,
                title: (task && level >= Level::See).then(|| w.title.clone()),
            }
        };
        Ok(self.desktop.windows.iter().filter(|w| !self.holds(w.id)).map(view).collect())
    }

    /// The task that may read or look at desktop window `id` now, else why not: its app at See or more, and the
    /// window in view. `seen`: where it is (none: not on screen).
    pub fn window_may(&self, caller: Caller, id: u32, seen: Option<&Seen>) -> Result<TaskId, String> {
        let task = match caller {
            Caller::Anyone => return Err(NO_PASS.into()),
            Caller::Unknown => return Err(STALE_PASS.into()),
            Caller::Task(task) => task,
        };
        if !self.features.on(Feature::DesktopApps) {
            return Err(Feature::DesktopApps.off().into());
        }
        if let Some(pane) = self.pane_holding(id) {
            return Err(format!("pane {pane} holds that window: app_read or app_look it"));
        }
        let Some(window) = self.desktop.windows.iter().find(|w| w.id == id) else { return Err(NO_WINDOW.into()) };
        if self.desktop_level(&window.app) < Level::See {
            let name = crate::capture::plain(&window.name, 60);
            return Err(format!(
                "{name} is Off for agents: ask the user to choose See for it (the robot in the status bar)"
            ));
        }
        let displays: Vec<Frame> = self.displays.iter().map(|d| d.frame).collect();
        // Under the Curtain too: what counts is the desktop behind it (`looks_behind`).
        if !seen.is_some_and(|seen| in_view(seen, &displays)) {
            return Err(NOT_IN_VIEW.into());
        }
        Ok(task)
    }

    /// Whether a read or act looks past Taloplex's main window: the Curtain is up, or it fills its display. Any other
    /// window still covers.
    pub fn looks_behind(&self) -> bool {
        self.hidden_behind().is_some()
    }

    /// Whether it and the Curtain let what is behind them draw (macOS pauses a page under an opaque one): only
    /// while a task's agent works and an app it may see has a window, so nothing else is kept awake.
    pub fn keeps_behind(&self) -> bool {
        self.looks_behind()
            && self.features.on(Feature::DesktopApps)
            && self.desktop.windows.iter().any(|w| self.desktop_level(&w.app) >= Level::See)
            && self.running_here() > 0
    }

    /// As `window_may`, for a new read or look (`what`) at `now`: one of each a second a window.
    pub fn window_turn(
        &self,
        caller: Caller,
        (id, what): (u32, AppUse),
        seen: Option<&Seen>,
        now: u64,
    ) -> Result<TaskId, String> {
        let task = self.window_may(caller, id, seen)?;
        let last = self.desktop.read.get(&(id, what)).and_then(|at| now.checked_sub(*at));
        if last.is_some_and(|since| since < what.every_ms()) {
            return Err(format!("window {id} was {} less than a second ago: try again in a moment", what.verb()));
        }
        Ok(task)
    }

    /// Where on screen `act`'s cursor is drawn over its window, seen as `seen`: a part of it under nothing, with
    /// the act's control. None: hidden.
    pub fn window_part(&self, seen: &Seen, act: &crate::act::Act) -> Option<Frame> {
        let target = act.target.map(|r| Frame::new(r.x.into(), r.y.into(), r.w.into(), r.h.into()));
        self.window_shows(seen).then(|| clear_part(seen, target, &self.display_frames())).flatten()
    }

    /// Where the frame round a task's window is drawn, in the window's points: all of it but what is under another.
    pub fn window_clear(&self, seen: &Seen) -> Vec<Frame> {
        if self.curtain.is_some() { Vec::new() } else { clear_parts(seen, &self.display_frames()) }
    }

    /// Whether the user sees a desktop window where `seen` says: never under the Curtain.
    fn window_shows(&self, seen: &Seen) -> bool {
        self.curtain.is_none() && in_view(seen, &self.display_frames())
    }

    fn display_frames(&self) -> Vec<Frame> {
        self.displays.iter().map(|d| d.frame).collect()
    }

    /// The displays as `act_shows` takes them.
    pub fn display_areas(&self) -> Vec<(Frame, Frame)> {
        self.displays.iter().map(|d| (d.frame, d.usable())).collect()
    }

    /// Why nothing acts on desktop window `id` now, wherever in it: a flag off, its app below See and act, or
    /// the user in it.
    pub fn window_barred(&self, id: u32) -> Option<String> {
        let Some(window) = self.desktop.windows.iter().find(|w| w.id == id) else { return Some(NO_WINDOW.into()) };
        if let Some(off) = [Feature::DesktopApps, Feature::DesktopAct].into_iter().find(|f| !self.features.on(*f)) {
            return Some(off.off().into());
        }
        if self.desktop_level(&window.app) < Level::Act {
            let name = crate::capture::plain(&window.name, 60);
            return Some(format!(
                "{name} only lets agents see: ask the user to choose See and act for it (the robot in the status bar)"
            ));
        }
        if self.holds(id) {
            return Some(NO_WINDOW.into());
        }
        self.user_in(id).then(|| USER_IN.into())
    }

    /// Whether the user is in desktop window `id`, or in one of its app's over it.
    pub(super) fn user_in(&self, id: u32) -> bool {
        let place = |w: &Window| (w.id, w.pid, w.frame);
        let window = self.desktop.windows.iter().find(|w| w.id == id);
        let front = self.desktop.windows.iter().find(|w| w.front);
        window.zip(front).is_some_and(|(window, front)| users(place(front), place(window)))
    }

    /// A task's use of the window makes it the task's again, unless the user is in it.
    fn window_claim(&mut self, id: u32) {
        if !self.user_in(id) {
            self.desktop.taken.remove(&id);
        }
    }

    /// Whether an act on window `id` goes no further. `unseen`: it began behind Taloplex (`looks_behind`). Once that
    /// changes it stops: it has no picture from before, or Taloplex's window covers again.
    pub fn window_act_stops(&self, id: u32, unseen: bool) -> bool {
        self.window_barred(id).is_some() || self.looks_behind() != unseen
    }

    /// The task that may act at `at` (in the window's points) on desktop window `id` at `now`, else why not:
    /// `window_may`, its app at See and act, the user not in it, the control uncovered, and no other
    /// task's turn there: one task a window.
    pub fn window_act_may(
        &self,
        caller: Caller,
        id: u32,
        seen: Option<&Seen>,
        at: Frame,
        now: u64,
    ) -> Result<TaskId, String> {
        let task = self.window_may(caller, id, seen)?;
        if let Some(why) = self.window_barred(id) {
            return Err(why);
        }
        if self.desktop.acted.get(&id).is_some_and(|(by, until)| *by != task && now < *until) {
            return Err("another task is acting in that window: try again in a few seconds".into());
        }
        let shows = seen.is_some_and(|seen| act_shows(seen, at, &self.display_areas()));
        if shows { Ok(task) } else { Err(COVERED.into()) }
    }

    /// A task's use of a desktop window: its start is stamped, its end a row in the conversation.
    fn window_used(&mut self, task: TaskId, window: u32, what: AppUse, step: UseStep, at: u64) {
        let mut told = at;
        let refused = match step {
            UseStep::Started => {
                self.desktop.read.retain(|_, last| at.saturating_sub(*last) < what.every_ms());
                self.desktop.read.insert((window, what), at);
                self.window_claim(window);
                self.window_acted(window, task, what, (None, None, None), true, at);
                return;
            }
            UseStep::Served => {
                // Outlined as it started; it stays from its end.
                if let Some(act) = self.window_acts.get_mut(&window).filter(|act| act.task == task) {
                    act.touch(at);
                }
                None
            }
            UseStep::Refused(why) => Some(why),
            UseStep::Acted { asked, target, typed, status, failed } => {
                self.window_claim(window);
                self.window_acted(window, task, what, (target, typed, status), failed.is_none(), at);
                // Its turn lasts as long as its cursor would.
                let until = self.window_acts.get(&window).and_then(|act| act.leaves()).unwrap_or(at);
                self.desktop.acted.retain(|_, (_, until)| *until > at);
                self.desktop.acted.insert(window, (task, until));
                told = asked;
                failed
            }
        };
        let name = self.desktop.windows.iter().find(|w| w.id == window).map(|w| crate::capture::plain(&w.name, 60));
        let app = name.filter(|name| !name.is_empty()).unwrap_or_else(|| agent_mode::NO_NAME.into());
        self.audits.insert(self.audit_name(task));
        self.use_told(task, (app, agent_mode::NO_PANE), what, refused, told);
    }

    /// Whether a picture taken of a window of `app` may stay: the app at See or more.
    pub fn window_picture_stays(&self, app: &str) -> bool {
        self.features.on(Feature::DesktopApps) && self.desktop_level(app) >= Level::See
    }

    /// The displays, numbered as `window_place` takes them.
    pub fn displays_view(&self) -> Vec<DisplayView> {
        let main = self.main_display();
        let view = |(index, d): (usize, &crate::model::displays::Display)| DisplayView {
            index,
            frame: d.frame,
            visible: d.usable(),
            main: main == Some(index),
        };
        self.displays.iter().enumerate().map(view).collect()
    }

    /// Whether desktop window `id` is still the task's that last used it, its frame round it: for `IN_USE_MS`,
    /// at See too. The user going into it takes it back, until a task's next use.
    pub fn window_claimed(&self, id: u32, now: u64) -> bool {
        let act = self.window_acts.get(&id);
        act.is_some_and(|act| now < act.used.saturating_add(IN_USE_MS))
            && !self.holds(id)
            && !self.desktop.taken.contains(&id)
    }

    /// The apps tasks use in no pane now, by app: each its last use, for `IN_USE_MS` after it. For the user's
    /// screen alone: the `IN_USE_MOST` last used, in an order that holds.
    pub fn apps_in_use(&self, now: u64) -> Vec<InUse> {
        let mut last: BTreeMap<&str, (&Window, &crate::act::Act)> = BTreeMap::new();
        for (id, act) in &self.window_acts {
            let Some(window) = self.desktop.windows.iter().find(|w| w.id == *id && !self.holds(*id)) else { continue };
            let newer = last.get(window.app.as_str()).is_none_or(|(_, was)| was.used < act.used);
            if newer && now < act.used.saturating_add(IN_USE_MS) {
                last.insert(&window.app, (window, act));
            }
        }
        let used = |(window, act): (&Window, &crate::act::Act)| {
            let name = crate::capture::plain(&window.name, 60);
            let title = self.tasks.get(act.task).map(|task| crate::capture::plain(&task.title, 60));
            let about = act.said(now).map(str::to_string).or(title).unwrap_or_default();
            let says = format!("{name} · {} {about} · {}", crate::tasks::number(act.task), act.doing("window"));
            let live = act.leaves().is_none_or(|leaves| now < leaves) || self.window_claimed(window.id, now);
            InUse { app: window.app.clone(), name, task: act.task, says, live }
        };
        let mut last: Vec<_> = last.into_values().collect();
        last.sort_by_key(|(_, act)| std::cmp::Reverse(act.used));
        last.truncate(IN_USE_MOST);
        last.sort_by(|(a, _), (b, _)| a.app.cmp(&b.app));
        last.into_iter().map(used).collect()
    }

    /// Whether an app pane holds window `id`: a pane's, not the desktop's.
    pub(super) fn holds(&self, id: u32) -> bool {
        self.panes.iter().any(|pane| matches!(pane.kind, Kind::App { window, .. } if window == id))
    }

    /// The apps granted See or more: only their windows' titles are read.
    pub fn titled_apps(&self) -> Vec<String> {
        (self.desktop.grants.iter()).filter(|(_, level)| **level >= Level::See).map(|(app, _)| app.clone()).collect()
    }

    /// The display under `frame`'s middle.
    pub fn display_under(&self, frame: Frame) -> Option<usize> {
        let (x, y) = (frame.x + frame.w / 2., frame.y + frame.h / 2.);
        self.displays.iter().position(|d| {
            let f = d.frame;
            (f.x..f.x + f.w).contains(&x) && (f.y..f.y + f.h).contains(&y)
        })
    }

    /// Why `origin` may not send `action`, a desktop one. The user's own may always.
    pub(super) fn desktop_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        let moved: Vec<u32> = match action {
            Action::DesktopWindows { .. } | Action::WindowUsed { .. } | Action::AuditsRead { .. } => {
                return (origin == Origin::Socket).then_some(SHELLS_ALONE);
            }
            Action::DesktopGrant { .. } => return (origin != Origin::User).then_some(USERS_ALONE),
            Action::AuditDelete { .. } => return (origin != Origin::User).then_some(crate::audit::USERS_ALONE),
            Action::WindowPlace { region, .. } if !sized(*region) && origin != Origin::User => {
                return Some(BAD_RECT);
            }
            Action::AppOpen { region: Some(region), .. } if !sized(*region) && origin != Origin::User => {
                return Some(BAD_RECT);
            }
            Action::WindowPlace { window, .. } => vec![*window],
            Action::WindowTile { windows, .. } if windows.is_empty() && origin != Origin::User => {
                return Some(NO_WINDOWS);
            }
            Action::WindowTile { windows, .. } => windows.clone(),
            // What an undo would move back.
            Action::LayoutUndo => self.undoable(origin).iter().map(|m| m.window).collect(),
            Action::AppOpen { app, .. } if origin != Origin::User && !app_named(app) => return Some(BAD_APP),
            Action::AppOpen { .. } => Vec::new(),
            _ => return None,
        };
        // The user's own: a window or display gone meanwhile is a step that does nothing.
        if origin == Origin::User {
            return None;
        }
        if let Action::WindowPlace { display: Some(at), .. } | Action::WindowTile { display: Some(at), .. } = action
            && *at >= self.displays.len()
        {
            return Some(NO_DISPLAY);
        }
        let undo = matches!(action, Action::LayoutUndo);
        // A window a pane took since the last read is the pane's.
        let window = |id: &u32| self.desktop.windows.iter().find(|w| w.id == *id && !self.holds(w.id));
        if !undo && moved.iter().any(|id| window(id).is_none()) {
            return Some(NO_WINDOW);
        }
        if !self.desktop.arrange {
            return Some(ARRANGE_OFF);
        }
        if undo && self.desktop.undo.last().is_some_and(|u| u.by_user) {
            return Some(USERS_UNDO);
        }
        if undo && moved.is_empty() {
            return Some(NOTHING_TO_UNDO);
        }
        moved.iter().filter_map(window).any(|w| w.front).then_some(FRONTMOST)
    }

    /// Carries out a desktop action of `origin`, once `desktop_refusal` let it.
    pub(crate) fn desktop_act(&mut self, action: Action, origin: Origin, effects: &mut Vec<Effect>) {
        let by_user = origin == Origin::User;
        match action {
            Action::DesktopWindows { mut windows } => {
                // A window a pane took meanwhile is the pane's.
                windows.retain(|w| !self.holds(w.id));
                let was = self.side_rail_user_in();
                (self.desktop.floating, self.desktop.windows) = windows.into_iter().partition(|w| w.floats);
                self.side_rail_fronted(was);
                self.place_pending(effects);
            }
            Action::AuditsRead { there } if !by_user => self.audits = there,
            Action::AuditDelete { task } if self.audited(task) => {
                // The question is ottospace's own UI: a live window would cover it.
                self.leave(effects);
                self.confirm = Some(Confirm { audit: Some(task), ..Confirm::default() });
            }
            Action::AuditDelete { .. } => {}
            // The shell's own news, never the user's hand.
            Action::WindowUsed { task, window, what, step, at } if !by_user => {
                self.window_used(task, window, what, step, at);
            }
            // Its level already: nothing written.
            Action::DesktopGrant { app, level } if self.desktop_level(&app) == level => {}
            Action::DesktopGrant { app, level } => {
                if level == Level::Off {
                    self.desktop.grants.remove(&app);
                } else {
                    self.desktop.grants.insert(app.clone(), level);
                }
                // This app alone, into the file as it is now: a grant edited by hand since stays.
                effects.push(Effect::SaveDesktopGrant { app, level });
            }
            // The user's unsized rect is a step that does nothing (`desktop_refusal`).
            Action::WindowPlace { window, display, region } if sized(region) => {
                let own = self.desktop.windows.iter().any(|w| w.id == window);
                if let Some(at) = self.display_of(window, display).filter(|_| own) {
                    self.arrange(vec![(window, region_frame(at, region))], by_user, effects);
                }
            }
            Action::WindowTile { windows, display } => {
                // A window gone meanwhile: no tile with a hole in it.
                if windows.iter().any(|id| !self.desktop.windows.iter().any(|w| w.id == *id)) {
                    return;
                }
                let Some(at) = windows.first().and_then(|first| self.display_of(*first, display)) else { return };
                let mut ids: Vec<u32> = Vec::new();
                for id in windows {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
                let frames = columns(at, ids.len());
                self.arrange(ids.into_iter().zip(frames).collect(), by_user, effects);
            }
            Action::AppOpen { app, region } => {
                // The user's own with a rect of no size: opened, placed nowhere.
                if let Some(region) = region.filter(|region| sized(*region)) {
                    self.place_new(AppId { named: app.clone(), bundle: None }, Some(region), by_user);
                }
                effects.push(Effect::OpenApp { app, front: by_user });
            }
            Action::LayoutUndo => {
                let back = self.undoable(origin);
                // Put back where it was: the rail's app is followed no more.
                let undone = |p: &Pending| p.placed.as_ref().is_some_and(|p| back.iter().any(|m| m.window == p.window));
                self.desktop.pending.retain(|p| !undone(p));
                self.desktop.undo.pop();
                self.desktop_moved(&back);
                if !back.is_empty() {
                    effects.push(Effect::MoveWindows { moves: back, by_user: origin == Origin::User });
                }
            }
            _ => {}
        }
    }

    /// The next new window of `app` goes to `region` (`Pending`). The user's own wait is not an agent's
    /// to replace.
    fn place_new(&mut self, app: AppId, region: Option<Region>, by_user: bool) {
        if !by_user && self.desktop.pending.iter().any(|p| p.by_user && p.app.same(&app)) {
            return;
        }
        let seen = self.desktop.windows.iter().filter(|w| app.owns(w)).map(|w| w.id).collect();
        self.desktop.pending.retain(|p| !p.app.same(&app));
        self.desktop.pending.push(Pending { app, region, seen, by_user, reads: 0, placed: None });
    }

    /// A hidden app's windows (none is in the list of those on screen), as a look read them: to be placed. A look
    /// does not say what floats: until the next read, a dialog does.
    pub(super) fn desktop_unhides(&mut self, look: &crate::slot::Look, windows: &[u32]) {
        let app = look.bundle.clone().unwrap_or_else(|| look.name.clone());
        for seen in look.windows.iter().filter(|seen| windows.contains(&seen.window)) {
            if self.frame_of(seen.window).is_none() {
                let (id, pid, frame) = (seen.window, seen.pid, seen.frame);
                let (app, name) = (app.clone(), look.name.clone());
                let floats = seen.subrole != "AXStandardWindow";
                let known = if floats { &mut self.desktop.floating } else { &mut self.desktop.windows };
                known.push(Window { id, pid, app, name, frame, floats, ..Window::default() });
            }
        }
    }

    /// The front window on the desktop of `app` (`AppId`): they are listed front to back.
    pub(super) fn desktop_window(&self, app: &str, bundle: Option<&str>) -> Option<u32> {
        let app = AppId { named: app.into(), bundle: bundle.map(str::to_string) };
        self.desktop.windows.iter().find(|w| app.owns(w)).map(|w| w.id)
    }

    /// The user's click on `app` in the side rail: to the front, its front window filling the rail's
    /// display, or its first one once it opens.
    pub(super) fn app_to_rail(&mut self, app: String, bundle: Option<String>, effects: &mut Vec<Effect>) {
        let front = self.desktop_window(&app, bundle.as_deref());
        let app = AppId { named: app, bundle };
        effects.push(Effect::OpenApp { app: app.bundle.as_ref().unwrap_or(&app.named).clone(), front: true });
        let (Some(id), Some(to)) = (front, self.side_rail_fill()) else { return self.place_new(app, None, true) };
        // Clicked again as it starts: still followed, this window its placed one.
        let area = self.frame_of(id).map_or(0., |f| f.w * f.h);
        self.desktop.pending.retain(|p| !p.app.same(&app) || p.region.is_none());
        if let Some(p) = self.desktop.pending.iter_mut().find(|p| p.app.same(&app) && !p.seen.contains(&id)) {
            p.seen.push(id);
            p.placed = Some(Placed { window: id, area, reads: 0, put_back: false });
        }
        // Put there by the last click, and not quite the size asked (a terminal's whole rows): undo still
        // goes back to where it was before that.
        let there = self.frame_of(id).is_some_and(|f| put_at(f, to));
        self.arrange_again(vec![(id, to)], there, effects);
    }

    /// The user's click on an app with a layout: to the front, `to` where its windows go.
    pub(super) fn app_snapped(
        &mut self,
        app: String,
        bundle: Option<String>,
        to: Vec<(u32, Frame)>,
        effects: &mut Vec<Effect>,
    ) {
        let app = AppId { named: app, bundle };
        effects.push(Effect::OpenApp { app: app.bundle.as_ref().unwrap_or(&app.named).clone(), front: true });
        // As after the last click, but for a size one would not take.
        let there = to.iter().all(|(id, to)| self.frame_of(*id).is_some_and(|f| put_at(f, *to)));
        // Clicked as it starts: followed no more, it would fill the display.
        self.desktop.pending.retain(|p| !p.app.same(&app));
        self.arrange_again(to, there, effects);
    }

    /// It was opened a moment ago, its window still followed.
    pub(super) fn app_starts(&self, app: &str, bundle: Option<&str>) -> bool {
        let app = AppId { named: app.into(), bundle: bundle.map(str::to_string) };
        self.desktop.pending.iter().any(|p| p.app.same(&app))
    }

    /// The user's last arrangement was of `app`'s windows alone, and each is still where it was put.
    pub(super) fn app_unsnaps(&self, app: &str, bundle: Option<&str>) -> bool {
        let app = AppId { named: app.into(), bundle: bundle.map(str::to_string) };
        let there = |m: &Move| {
            let window = self.desktop.window(m.window).filter(|w| w.pid == m.pid);
            window.is_some_and(|w| app.owns(w) && put_at(w.frame, m.frame))
        };
        self.desktop.undo.last().is_some_and(|u| u.by_user && u.placed.iter().all(there))
    }

    /// The user's windows to their frames, again if `again` (and their last arrangement put them there): Undo
    /// still goes back to before the first time.
    fn arrange_again(&mut self, to: Vec<(u32, Frame)>, again: bool, effects: &mut Vec<Effect>) {
        let first = |u: &mut Undone| {
            again && u.by_user && u.placed.iter().all(|m| to.iter().any(|(id, f)| m.window == *id && m.frame == *f))
        };
        let last = self.desktop.undo.pop_if(first);
        let depth = self.desktop.undo.len();
        self.arrange(to, true, effects);
        if let Some(mut last) = last {
            // And the windows only this time moved, where they were now.
            let now = self.desktop.undo.drain(depth..).next();
            for (before, placed) in now.into_iter().flat_map(|now| now.moves.into_iter().zip(now.placed)) {
                if !last.moves.iter().any(|m| m.window == before.window) {
                    last.moves.push(before);
                    last.placed.push(placed);
                }
            }
            self.desktop.undo.push(last);
        }
    }

    /// The usable area of the display a window goes to: `display`, else the one under the
    /// window's middle, else the main window's, else the first.
    fn display_of(&self, window: u32, display: Option<usize>) -> Option<Frame> {
        if let Some(at) = display {
            return self.displays.get(at).map(|d| d.usable());
        }
        let frame = self.desktop.windows.iter().find(|w| w.id == window)?.frame;
        let at = self.display_under(frame).or_else(|| self.main_display());
        at.and_then(|at| self.displays.get(at)).or(self.displays.first()).map(|d| d.usable())
    }

    /// What the last arrangement's undo moves back: each window still there, of the same process
    /// (an id may be another's by now), in no pane; for an agent, only where it was put: a window
    /// the user moved since is theirs, and one that floats by now.
    fn undoable(&self, origin: Origin) -> Vec<Move> {
        let Some(last) = self.desktop.undo.last() else { return Vec::new() };
        let unmoved = |m: &Move| {
            origin == Origin::User
                || last
                    .placed
                    .iter()
                    .any(|p| p.window == m.window && self.frame_of(m.window).is_some_and(|f| near(f, p.frame)))
        };
        let may = |w: &Window| origin == Origin::User || !w.floats;
        let known = |m: &Move| self.desktop.window(m.window).is_some_and(|w| w.pid == m.pid && may(w));
        let there = |m: &Move| known(m) && !self.holds(m.window);
        last.moves.iter().filter(|m| there(m) && unmoved(m)).cloned().collect()
    }

    pub(super) fn frame_of(&self, id: u32) -> Option<Frame> {
        self.desktop.window(id).map(|w| w.frame)
    }

    /// Moves each window to its frame, keeping where they were for Undo.
    fn arrange(&mut self, to: Vec<(u32, Frame)>, by_user: bool, effects: &mut Vec<Effect>) {
        let mut before = Vec::new();
        let mut moves = Vec::new();
        for (id, frame) in to {
            let Some(w) = self.desktop.window(id) else { continue };
            if w.frame != frame {
                before.push(Move { window: id, pid: w.pid, frame: w.frame });
                moves.push(Move { window: id, pid: w.pid, frame });
            }
        }
        if moves.is_empty() {
            return;
        }
        self.desktop.undo.push(Undone { by_user, moves: before, placed: moves.clone() });
        if self.desktop.undo.len() > UNDO_DEPTH {
            self.desktop.undo.remove(0);
        }
        self.desktop_moved(&moves);
        effects.push(Effect::MoveWindows { moves, by_user });
    }

    /// The apps the status bar's list offers, by name: each with a window on the desktop, and each
    /// granted whose app is not running. Its `app` (bundle id, else name) and name.
    pub fn desktop_apps(&self) -> Vec<(String, String)> {
        let mut apps: Vec<(String, String)> = Vec::new();
        for w in &self.desktop.windows {
            if !apps.iter().any(|(app, _)| *app == w.app) {
                apps.push((w.app.clone(), w.name.clone()));
            }
        }
        for app in self.desktop.grants.keys() {
            if !apps.iter().any(|(listed, _)| listed == app) {
                apps.push((app.clone(), app.clone()));
            }
        }
        // Two apps of one name: each says its id, `Notes (com.example.notes)`.
        let names: Vec<String> = apps.iter().map(|(_, name)| name.to_lowercase()).collect();
        for (app, name) in &mut apps {
            if names.iter().filter(|n| **n == name.to_lowercase()).count() > 1 {
                *name = format!("{name} ({app})");
            }
        }
        apps.sort_by_key(|(app, name)| (name.to_lowercase(), app.clone()));
        apps.truncate(u16::MAX.into());
        apps
    }

    /// The windows where they were sent, until the shell reads them again.
    fn desktop_moved(&mut self, moves: &[Move]) {
        for m in moves {
            let mut known = self.desktop.windows.iter_mut().chain(&mut self.desktop.floating);
            if let Some(w) = known.find(|w| w.id == m.window) {
                w.frame = m.frame;
            }
        }
    }

    /// Each app opened for a region: its first new window goes there, then it is done; with none
    /// after `PENDING_READS` reads, it is given up. An agent's is held to the rules again: not
    /// with arrange off, nor the window the user went to. The side rail's is followed a while
    /// (`place_started`).
    fn place_pending(&mut self, effects: &mut Vec<Effect>) {
        for mut pending in std::mem::take(&mut self.desktop.pending) {
            let Some(region) = pending.region else {
                if self.place_started(&mut pending, effects) {
                    self.desktop.pending.push(pending);
                }
                continue;
            };
            let new = self.desktop.windows.iter().find(|w| pending.app.owns(w) && !pending.seen.contains(&w.id));
            let Some((id, front)) = new.map(|w| (w.id, w.front)) else {
                pending.reads += 1;
                if pending.reads < PENDING_READS {
                    self.desktop.pending.push(pending);
                }
                continue;
            };
            let allowed = pending.by_user || (self.desktop.arrange && !front);
            let to = self.display_of(id, None).map(|at| region_frame(at, region));
            if let Some(to) = to.filter(|_| allowed) {
                self.arrange(vec![(id, to)], pending.by_user, effects);
            }
        }
    }

    /// An app the user opened from the side rail, at a read of the windows: its new window fills the
    /// rail's display, then the one that takes its place (a splash's app window: the splash gone, or a
    /// larger one beside it). True while it is still followed.
    fn place_started(&mut self, pending: &mut Pending, effects: &mut Vec<Effect>) -> bool {
        let Some(to) = self.side_rail_fill() else { return false };
        pending.reads += 1;
        let area = |w: &Window| w.frame.w * w.frame.h;
        let still = pending.placed.as_ref().and_then(|p| self.frame_of(p.window));
        if let Some(placed) = &mut pending.placed {
            // Gone, and back: its wait starts again.
            placed.reads = if still.is_some() { placed.reads + 1 } else { 0 };
        }
        let least = pending.placed.as_ref().filter(|_| still.is_some()).map_or(0., |p| p.area);
        let new = (self.desktop.windows.iter())
            .find(|w| pending.app.owns(w) && !pending.seen.contains(&w.id) && area(w) > least)
            .map(|w| (w.id, area(w)));
        if let Some((window, area)) = new {
            pending.seen.push(window);
            pending.placed = Some(Placed { window, area, reads: 0, put_back: false });
            self.arrange(vec![(window, to)], true, effects);
        } else if let (Some(at), Some(placed)) = (still, &mut pending.placed)
            && placed.reads <= RESTORE_READS
            && !placed.put_back
            && !near(at, to)
        {
            placed.put_back = true;
            self.arrange_again(vec![(placed.window, to)], true, effects);
        }
        let settled = pending.placed.as_ref().is_some_and(|p| p.reads >= SETTLE_READS);
        !settled && pending.reads < PENDING_READS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::displays::Display;

    fn window(id: u32, name: &str, x: f64, front: bool) -> Window {
        let app = format!("com.example.{}", name.to_lowercase());
        let frame = Frame::new(x, 100., 600., 400.);
        let title = format!("{name} window");
        Window { id, pid: id as i32 * 10, app, name: name.into(), frame, title, front, ..Window::default() }
    }

    /// Two displays side by side, and a Slack and a Zoom window on the first; Zoom in front.
    fn model() -> Model {
        let mut m = Model::default();
        let display = |uid: &str, x| Display {
            uid: uid.into(),
            frame: Frame::new(x, 0., 1600., 1000.),
            scale: 2.,
            visible: None,
        };
        let displays = vec![display("a", 0.), display("b", 1600.)];
        m.update(Action::SetDisplays { displays, main: Some("a".into()) }.sent_by(Origin::System));
        let windows = vec![window(1, "Slack", 0., false), window(2, "Zoom", 700., true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        m
    }

    fn frame(m: &Model, id: u32) -> Frame {
        m.desktop().windows.iter().find(|w| w.id == id).map(|w| w.frame).unwrap_or_default()
    }

    #[test]
    fn a_name_two_processes_share_is_refused_with_each_ones_window() {
        let run = |pid, window| Running { pid, window };
        let one = |running: &[Running]| one_running("Studio", running);
        assert_eq!(one(&[]), Err("Studio is not running".into()));
        assert_eq!(one(&[run(12, None)]), Ok(run(12, None)), "alone: the shell says it has no window");
        assert_eq!(one(&[run(12, None), run(34, Some(52))]), Ok(run(34, Some(52))), "only one has a window");
        assert_eq!(one(&[run(12, None), run(34, None)]), Ok(run(12, None)));
        let why = one(&[run(12, Some(41)), run(34, Some(52))]).unwrap_err();
        assert!(why.contains("runs 2 times") && why.contains("41 (pid 12), 52 (pid 34)"), "{why}");
    }

    #[test]
    fn an_agent_sees_every_window_and_a_title_only_of_an_app_at_see() {
        let mut m = model();
        let grant = Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See };
        m.update(grant.sent_by(Origin::User));
        let task = 1;
        let view = m.windows_view(Caller::Task(task)).unwrap_or_default();
        let seen: Vec<_> = view.iter().map(|w| (w.id, w.display, w.front, w.title.as_deref())).collect();
        assert_eq!(seen, [(1, Some(0), false, Some("Slack window")), (2, Some(0), true, None)]);
        let text = serde_json::to_string(&view).unwrap_or_default();
        assert!(!text.contains("Zoom window"), "{text}");
        // No task's pass: no title at all; a dead one: nothing.
        let anyone = m.windows_view(Caller::Anyone).unwrap_or_default();
        assert!(anyone.iter().all(|w| w.title.is_none()) && anyone.len() == 2);
        assert_eq!(m.windows_view(Caller::Unknown), Err(STALE_PASS));
        // A window a pane took is the pane's: not listed, nor kept from the next read.
        let kind = Kind::App { window: 2, title: String::new(), bundle: None, name: "Zoom".into() };
        m.update(Action::Open { kind, axis: crate::layout::Axis::Right, beside: None });
        let ids: Vec<u32> = m.windows_view(Caller::Anyone).unwrap_or_default().iter().map(|w| w.id).collect();
        assert_eq!(ids, [1]);
        let windows = vec![window(1, "Slack", 0., false), window(2, "Zoom", 700., true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(m.desktop().windows().len(), 1);
        let displays = m.displays_view();
        assert_eq!(displays.iter().map(|d| (d.index, d.main)).collect::<Vec<_>>(), [(0, true), (1, false)]);
    }

    /// A window is read for a task alone, its app at See, while half or more of it shows.
    #[test]
    fn a_task_reads_a_granted_window_only_while_it_is_in_view() {
        let mut m = model();
        let (task, slack) = (Caller::Task(1), "com.example.slack".to_string());
        // Slack's window, as `model` puts it: 600 by 400 from (0, 100).
        let whole = Frame::new(0., 100., 600., 400.);
        let seen = |over: &[Frame]| Some(Seen { frame: whole, over: over.to_vec() });
        let may = |m: &Model, caller, over: &[Frame]| m.window_may(caller, 1, seen(over).as_ref());
        assert!(may(&m, task, &[]).is_err_and(|why| why.contains("Slack is Off") && !why.contains("Slack window")));
        m.update(Action::DesktopGrant { app: slack, level: Level::See }.sent_by(Origin::User));
        assert_eq!(may(&m, task, &[]), Ok(1));
        assert_eq!(may(&m, Caller::Anyone, &[]), Err(NO_PASS.into()));
        assert_eq!(may(&m, Caller::Unknown, &[]), Err(STALE_PASS.into()));
        assert_eq!(m.window_may(task, 9, seen(&[]).as_ref()), Err(NO_WINDOW.into()));
        // Not on screen; mostly covered, by one window or two that overlap; a third covered is in view.
        let hidden = Err(NOT_IN_VIEW.to_string());
        assert_eq!(m.window_may(task, 1, None), hidden);
        assert_eq!(may(&m, task, &[Frame::new(-10., 0., 2000., 2000.)]), hidden);
        assert_eq!(may(&m, task, &[Frame::new(0., 0., 200., 900.), Frame::new(100., 0., 250., 900.)]), hidden);
        assert_eq!(may(&m, task, &[Frame::new(0., 0., 200., 900.), Frame::new(0., 0., 200., 900.)]), Ok(1));
        // Mostly off every display.
        let off = Seen { frame: Frame::new(-400., 100., 600., 400.), over: Vec::new() };
        assert_eq!(m.window_may(task, 1, Some(&off)), hidden);
        // Behind the Curtain: as without it, so one another app covers is still refused.
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert!(m.curtain.is_some() && m.looks_behind());
        assert_eq!(m.hidden_behind(), Some(crate::audit::Behind::Curtain));
        assert_eq!(may(&m, task, &[]), Ok(1));
        assert_eq!(may(&m, task, &[whole]), hidden);
        m.curtain = None;
        assert!(!m.looks_behind());
        // Its flag off: no window at all.
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopApps, false) });
        assert_eq!(may(&m, task, &[]), Err(Feature::DesktopApps.off().into()));
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopApps, true) });
        // A window a pane took is read there.
        let kind = Kind::App { window: 1, title: String::new(), bundle: None, name: "Slack".into() };
        m.update(Action::Open { kind, axis: crate::layout::Axis::Right, beside: None });
        assert!(may(&m, task, &[]).is_err_and(|why| why.contains("app_read")));
    }

    /// What is behind Taloplex draws on only for an agent at work, and an app it may see.
    #[test]
    fn what_is_behind_keeps_drawing_only_for_a_working_agent_and_a_granted_app() {
        let mut m = model();
        m.update(Action::OpenCompose { text: "check slack".into() });
        m.update(Action::ComposeEnter);
        assert!(m.running_here() > 0, "its agent starts");
        m.update(Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See }.sent_by(Origin::User));
        assert!(!m.keeps_behind(), "nothing of ours over the desktop");
        m.fill_display = true;
        assert!(m.keeps_behind());
        m.fill_display = false;
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert!(m.keeps_behind());
        m.update(Action::DesktopGrant { app: "com.example.slack".into(), level: Level::Off }.sent_by(Origin::User));
        assert!(!m.keeps_behind(), "no app granted");
        let mut idle = model();
        idle.fill_display = true;
        idle.update(Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See }.sent_by(Origin::User));
        assert!(!idle.keeps_behind(), "no agent at work");
    }

    /// At See and act, only on an uncovered control, never where the user is, one task a window.
    #[test]
    fn a_task_acts_on_an_uncovered_control_of_an_app_at_act() {
        let mut m = model();
        let whole = Frame::new(0., 100., 600., 400.);
        let button = Frame::new(500., 20., 60., 20.);
        let may = |m: &Model, task, over: &[Frame], now| {
            let seen = Seen { frame: whole, over: over.to_vec() };
            m.window_act_may(Caller::Task(task), 1, Some(&seen), button, now)
        };
        let grant = |level| Action::DesktopGrant { app: "com.example.slack".into(), level }.sent_by(Origin::User);
        m.update(grant(Level::See));
        assert!(may(&m, 1, &[], 0).is_err_and(|why| why.contains("Slack only lets agents see")));
        m.update(grant(Level::Act));
        assert_eq!(may(&m, 1, &[], 0), Ok(1));
        // Under the Curtain too: what counts is the desktop behind it.
        m.update(Action::CurtainDraw { now: 0, seed: 0 }.sent_by(Origin::User));
        assert_eq!(may(&m, 1, &[], 0), Ok(1));
        // One begun before it was drawn, so with no picture asked for, stops; as does one begun under it once it lifts.
        assert!(m.window_act_stops(1, false) && !m.window_act_stops(1, true));
        m.curtain = None;
        assert!(m.window_act_stops(1, true) && !m.window_act_stops(1, false));
        // Its flag off: an app at Act only sees, and its menu says so.
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopAct, false) });
        assert_eq!(may(&m, 1, &[], 0), Err(Feature::DesktopAct.off().into()));
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopAct, true) });
        // Mostly in view, a corner of the button covered; a control past the window's edge shows none.
        assert_eq!(may(&m, 1, &[Frame::new(550., 0., 300., 900.)], 0), Err(COVERED.into()));
        assert_eq!(may(&m, 1, &[Frame::new(0., 0., 200., 900.)], 0), Ok(1));
        let seen = Seen { frame: whole, over: Vec::new() };
        for out in [Frame::new(700., 20., 60., 20.), Frame::new(560., 20., 60., 20.)] {
            assert_eq!(m.window_act_may(Caller::Task(1), 1, Some(&seen), out, 0), Err(COVERED.into()));
        }
        // Task 1 acted: task 2 waits until its cursor has gone.
        let target = Some(crate::Rect { x: 500., y: 20., w: 60., h: 20. });
        let step = UseStep::Acted { asked: 1, target, typed: None, status: Some("Sending it".into()), failed: None };
        m.update(
            Action::WindowUsed { task: 1, window: 1, what: AppUse::Press, step, at: 1_000 }.sent_by(Origin::System),
        );
        assert_eq!(m.window_acts.get(&1).map(|act| (act.task, act.target)), Some((1, target)));
        assert_eq!(may(&m, 1, &[], 1_100), Ok(1));
        assert!(may(&m, 2, &[], 1_100).is_err_and(|why| why.contains("another task")));
        // Its read for a ref takes the cursor, not the turn.
        m.update(
            Action::WindowUsed { task: 2, window: 1, what: AppUse::Read, step: UseStep::Started, at: 1_050 }
                .sent_by(Origin::System),
        );
        assert_eq!(m.window_acts.get(&1).map(|act| act.task), Some(2));
        assert!(may(&m, 2, &[], 1_100).is_err_and(|why| why.contains("another task")));
        assert_eq!(may(&m, 2, &[], 60_000), Ok(2));
        // The user goes into it.
        let mut windows = m.desktop.windows.clone();
        windows.iter_mut().for_each(|w| w.front = w.id == 1);
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(may(&m, 1, &[], 1_100), Err(USER_IN.into()));
        // Then into its sheet, a window of its own; one of its app's elsewhere is not in it.
        let sheet = |x| {
            let mut windows = m.desktop.windows.clone();
            windows.iter_mut().for_each(|w| w.front = false);
            windows.push(Window { pid: 10, ..window(5, "Slack", x, true) });
            Action::DesktopWindows { windows }.sent_by(Origin::System)
        };
        let (over, apart) = (sheet(100.), sheet(700.));
        m.update(over);
        assert_eq!(may(&m, 1, &[], 1_100), Err(USER_IN.into()));
        m.update(apart);
        assert_eq!(may(&m, 1, &[], 1_100), Ok(1));
        // Reading off as the control is found: the act goes no further.
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopApps, false) });
        assert_eq!(m.window_barred(1), Some(Feature::DesktopApps.off().into()));
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::DesktopApps, true) });
        // Off: its cursor goes too.
        m.update(grant(Level::Off));
        assert!(m.window_acts.is_empty());
    }

    /// By what is on screen: under the Dock a control is hidden, but not in a full-screen window; the rest of the
    /// window mostly covered, nothing acts.
    #[test]
    fn a_control_shows_whole_or_nothing_acts_on_it() {
        let display = Frame::new(0., 0., 1000., 800.);
        let displays = [(display, Frame::new(0., 25., 1000., 700.))];
        let shows = |frame, over: &[Frame], at| act_shows(&Seen { frame, over: over.to_vec() }, at, &displays);
        let window = Frame::new(0., 100., 600., 700.);
        let (button, low) = (Frame::new(10., 10., 60., 20.), Frame::new(10., 640., 60., 20.));
        assert!(shows(window, &[], button) && !shows(window, &[], low));
        assert!(shows(display, &[], Frame::new(10., 770., 60., 20.)));
        assert!(!shows(window, &[Frame::new(0., 200., 600., 600.)], button));
    }

    /// A cursor is drawn in a part of its window under nothing, with its control in it, else nowhere.
    #[test]
    fn a_cursor_is_never_drawn_over_what_covers_its_window() {
        let window = Frame::new(100., 100., 600., 400.);
        let display = [Frame::new(0., 0., 1600., 1000.)];
        let part = |over: &[Frame], target| clear_part(&Seen { frame: window, over: over.to_vec() }, target, &display);
        let button = Some(Frame::new(500., 20., 60., 20.));
        assert_eq!(part(&[], None), Some(window));
        assert_eq!(part(&[], button), Some(window));
        // Its right third covered: the rest, and no cursor on the button there.
        let right = Frame::new(500., 0., 400., 900.);
        assert_eq!(part(&[right], None), Some(Frame::new(100., 100., 400., 400.)));
        assert_eq!(part(&[right], button), None);
        // Its middle: the side its button is on, though the other is larger.
        let middle = Frame::new(400., 100., 100., 400.);
        assert_eq!(part(&[middle], None), Some(Frame::new(100., 100., 300., 400.)));
        assert_eq!(part(&[middle], button), Some(Frame::new(500., 100., 200., 400.)));
        assert_eq!(part(&[window], None), None);
        // Its frame goes round all of it but there.
        let clear = |over: Frame| clear_parts(&Seen { frame: window, over: vec![over] }, &display);
        assert_eq!(clear(window), []);
        let round = [(0., 0., 600., 100.), (0., 100., 300., 200.), (400., 100., 200., 200.), (0., 300., 600., 100.)];
        assert_eq!(clear(Frame::new(400., 200., 100., 200.)), round.map(|(x, y, w, h)| Frame::new(x, y, w, h)));
    }

    /// An app is in use from a task's act on until a while after, bright while it is its task's; the words are its
    /// agent's, else the task's title.
    #[test]
    fn an_app_a_task_uses_is_told_until_a_while_after() {
        let mut m = model();
        let app = "com.example.slack".to_string();
        m.update(Action::DesktopGrant { app: app.clone(), level: Level::Act }.sent_by(Origin::User));
        assert_eq!(m.apps_in_use(1_000), []);
        let status = Some("Sending it".to_string());
        let step = UseStep::Acted { asked: 1, target: None, typed: None, status, failed: None };
        let used = Action::WindowUsed { task: 1, window: 1, what: AppUse::Press, step, at: 1_000 };
        m.update(used.sent_by(Origin::System));
        let told = |m: &Model, now| m.apps_in_use(now).into_iter().map(|u| (u.app, u.task, u.live)).collect::<Vec<_>>();
        assert_eq!(told(&m, 1_100), [(app.clone(), 1, true)]);
        assert!(m.apps_in_use(1_100)[0].says.ends_with("· T1 Sending it · pressed"), "{:?}", m.apps_in_use(1_100));
        // It thinks: still its window, until the user goes into it.
        assert_eq!((told(&m, 30_000), m.window_claimed(1, 30_000)), (vec![(app.clone(), 1, true)], true));
        let windows = |front| vec![window(1, "Slack", 0., front), window(2, "Zoom", 700., !front)];
        m.update(Action::DesktopWindows { windows: windows(true) }.sent_by(Origin::System));
        assert_eq!((told(&m, 30_000), m.window_claimed(1, 30_000)), (vec![(app.clone(), 1, false)], false));
        // Out of it again: the user's still, until a task's next use, at See too.
        m.update(Action::DesktopWindows { windows: windows(false) }.sent_by(Origin::System));
        assert!(!m.window_claimed(1, 30_000));
        m.update(Action::DesktopGrant { app: app.clone(), level: Level::See }.sent_by(Origin::User));
        let read = |step, at| Action::WindowUsed { task: 1, window: 1, what: AppUse::Read, step, at };
        m.update(read(UseStep::Started, 10_000).sent_by(Origin::System));
        assert!(m.window_claimed(1, 30_000));
        m.update(read(UseStep::Served, 10_000).sent_by(Origin::System));
        assert_eq!(told(&m, 10_000 + IN_USE_MS), []);
        m.update(Action::DesktopGrant { app, level: Level::Off }.sent_by(Origin::User));
        assert_eq!(told(&m, 1_100), [], "Off: no longer in use");
    }

    /// A read outlines the window, after an act only once that act's mark went.
    #[test]
    fn a_window_read_shows_the_tasks_cursor_there() {
        let mut m = model();
        let app = "com.example.slack".to_string();
        m.update(Action::DesktopGrant { app, level: Level::Act }.sent_by(Origin::User));
        let used = |what, step, at| Action::WindowUsed { task: 1, window: 1, what, step, at }.sent_by(Origin::System);
        let kind = |m: &Model| m.window_acts.get(&1).map(|act| act.kind);
        m.update(used(AppUse::Read, UseStep::Started, 900));
        assert_eq!(kind(&m), Some(AppUse::Read), "as it starts");
        let leaves = |m: &Model| m.window_acts[&1].leaves();
        let was = leaves(&m);
        m.update(used(AppUse::Read, UseStep::Served, 2_900));
        assert!(leaves(&m) > was, "it stays from its end");
        let failed = Some("the control moved".to_string());
        let step = UseStep::Acted { asked: 1, target: None, typed: Some("secret".into()), status: None, failed };
        m.update(used(AppUse::Set, step, 3_000));
        let act = m.window_acts[&1].clone();
        assert_eq!((act.doing("window").as_str(), act.typed), ("filling in failed", None));
        m.update(used(AppUse::Read, UseStep::Started, 3_100));
        assert_eq!(kind(&m), Some(AppUse::Set), "its mark still shows");
        m.update(used(AppUse::Read, UseStep::Started, 9_000));
        assert_eq!(m.window_acts[&1].doing("window"), "read this window");
        // Hello once a task: two taking turns wave once each.
        assert!(m.windows_met.contains(&(1, 1)));
        let turn = |task, at| Action::WindowUsed { task, window: 1, what: AppUse::Read, step: UseStep::Started, at };
        m.update(turn(2, 20_000).sent_by(Origin::System));
        let waves = |m: &Model| m.window_acts[&1].floats.iter().any(|(float, _)| *float == crate::act::Float::Hello);
        let waved = waves(&m);
        m.update(turn(1, 40_000).sent_by(Origin::System));
        assert_eq!((waved, waves(&m)), (true, false));
    }

    /// Each read is a row in the task's conversation, as it ended, and one a second a window; one refused at its start counts for none.
    #[test]
    fn a_window_read_is_told_in_the_conversation_and_paced() {
        let mut m = model();
        m.update(Action::OpenCompose { text: "check slack".into() });
        m.update(Action::ComposeEnter);
        let task = m.tasks.list[0].id;
        m.chats.push(crate::model::chat::Chat::new(crate::talk::Subject::Task(task)));
        m.update(Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See }.sent_by(Origin::User));
        let seen = Seen { frame: Frame::new(0., 100., 600., 400.), over: Vec::new() };
        let turn = |m: &Model, now| m.window_turn(Caller::Task(task), (1, AppUse::Read), Some(&seen), now);
        let used = |step, at| Action::WindowUsed { task, window: 1, what: AppUse::Read, step, at };
        let covered = || UseStep::Refused("covered".into());
        assert_eq!(m.refusal(&used(UseStep::Started, 5_000), Origin::Socket), Some(SHELLS_ALONE));
        m.update(used(covered(), 5_000).sent_by(Origin::System));
        assert_eq!(turn(&m, 5_000), Ok(task));
        m.update(used(UseStep::Started, 5_000).sent_by(Origin::System));
        // Off the list for a moment (minimized): its limit stands.
        let windows = m.desktop.windows.clone();
        m.update(Action::DesktopWindows { windows: Vec::new() }.sent_by(Origin::System));
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert!(turn(&m, 5_500).is_err_and(|why| why.contains("less than a second")));
        // A look has a limit of its own.
        assert_eq!(m.window_turn(Caller::Task(task), (1, AppUse::Look), Some(&seen), 5_500), Ok(task));
        m.update(used(UseStep::Served, 5_600).sent_by(Origin::System));
        assert_eq!(turn(&m, 6_000), Ok(task));
        let chat = m.chat(&crate::talk::Subject::Task(task)).expect("its conversation");
        let told: Vec<_> = (chat.transcript.items())
            .filter_map(|item| match &item.entry {
                crate::transcript::Entry::Notice(crate::transcript::Notice::AppUsed { app, pane, refused, .. }) => {
                    Some((app.as_str(), *pane, refused.as_deref()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(told, [("Slack", agent_mode::NO_PANE, Some("covered")), ("Slack", agent_mode::NO_PANE, None)]);
    }

    /// A look's picture is on its row, by its time; one with no such row is dropped. It stays while the app is seen.
    #[test]
    fn a_window_looks_picture_is_on_its_row() {
        let mut m = model();
        m.update(Action::OpenCompose { text: "check slack".into() });
        m.update(Action::ComposeEnter);
        let task = m.tasks.list[0].id;
        m.chats.push(crate::model::chat::Chat::new(crate::talk::Subject::Task(task)));
        let app = "com.example.slack";
        assert!(!m.window_picture_stays(app));
        m.update(Action::DesktopGrant { app: app.into(), level: Level::See }.sent_by(Origin::User));
        assert!(m.window_picture_stays(app));
        let look = Action::WindowUsed { task, window: 1, what: AppUse::Look, step: UseStep::Served, at: 5_000 };
        m.update(look.sent_by(Origin::System));
        let mut pictured = |at, id: &str| {
            let (id, kind) = (id.repeat(16), "png".to_string());
            m.update(Action::AppPictured { task, pane: agent_mode::NO_PANE, at, id, kind }.sent_by(Origin::System))
        };
        assert!(matches!(pictured(4_000, "a")[..], [Effect::ImagesDrop { .. }]));
        pictured(5_000, "b");
        let chat = m.chat(&crate::talk::Subject::Task(task)).expect("its conversation");
        let on_row = |i: &crate::transcript::Item| {
            matches!(
                &i.entry,
                crate::transcript::Entry::Notice(crate::transcript::Notice::AppUsed { picture: Some(_), .. })
            )
        };
        assert_eq!(chat.transcript.items().filter(|i| on_row(i)).count(), 1);
    }

    #[test]
    fn the_user_grants_an_app_from_the_status_bars_menu_and_it_is_kept() {
        use crate::row_menu::MenuOf;
        let mut m = model();
        let open = Action::RowMenu { row: MenuOf::DesktopApps, dots: None, keys: false };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(USERS_ALONE));
        m.update(open.sent_by(Origin::User));
        let labels = |m: &Model| -> Vec<String> {
            m.row_menu().map(|(_, items)| items.iter().map(|i| m.menu_label(*i)).collect()).unwrap_or_default()
        };
        assert_eq!(labels(&m), ["Slack · Off", "Zoom · Off"]);
        // A window that comes while it is open shifts no row: the first is still Slack.
        let windows = vec![window(3, "Asana", 0., false), window(1, "Slack", 0., false), window(2, "Zoom", 700., true)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(labels(&m), ["Slack · Off", "Zoom · Off"]);
        // Slack: its levels, then See.
        m.update(Action::RowMenuChoose { index: Some(0) }.sent_by(Origin::User));
        assert_eq!(m.row_menu_of(), Some(&MenuOf::DesktopApp("com.example.slack".into())));
        assert_eq!(labels(&m), ["✓ Off", "See", "See and act"]);
        assert_eq!(m.refusal(&Action::RowMenuChoose { index: Some(2) }, Origin::Socket), Some(USERS_ALONE));
        let effects = m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::User));
        assert!(effects.contains(&Effect::SaveDesktopGrant { app: "com.example.slack".into(), level: Level::See }));
        // Its level again: nothing written.
        let again = Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See };
        assert!(m.update(again.sent_by(Origin::User)).is_empty());
        assert_eq!(m.desktop_level("com.example.slack"), Level::See);
        let act = Action::RowMenu { row: MenuOf::DesktopApp("com.example.slack".into()), dots: None, keys: false };
        m.update(act.sent_by(Origin::User));
        let effects = m.update(Action::RowMenuChoose { index: Some(2) }.sent_by(Origin::User));
        assert!(effects.contains(&Effect::SaveDesktopGrant { app: "com.example.slack".into(), level: Level::Act }));
        // Read back from the settings: an Off one is none; a granted app not running is listed.
        let text = r#"{"desktop_grants": {"com.example.notes": "act", "com.example.zoom": "off"}}"#;
        m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        assert_eq!(m.desktop_level("com.example.slack"), Level::Off);
        assert_eq!(m.desktop_level("com.example.notes"), Level::Act);
        let names: Vec<String> = m.desktop_apps().into_iter().map(|(_, name)| name).collect();
        assert_eq!(names, ["Asana", "com.example.notes", "Slack", "Zoom"]);
        // Two apps of one name say their ids.
        let mut windows = vec![window(1, "Slack", 0., false), window(4, "Slack", 0., false)];
        windows[1].app = "com.other.slack".into();
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        let names: Vec<String> = m.desktop_apps().into_iter().map(|(_, name)| name).collect();
        assert_eq!(names, ["com.example.notes", "Slack (com.example.slack)", "Slack (com.other.slack)"]);
    }

    #[test]
    fn regions_and_columns_cover_the_display() {
        let d = Frame::new(-1601., 25., 1601., 975.);
        assert_eq!(region_frame(d, Region::Left), Frame::new(-1601., 25., 800., 975.));
        assert_eq!(region_frame(d, Region::Right), Frame::new(-801., 25., 801., 975.));
        assert_eq!(region_frame(d, Region::Full), d);
        let three = columns(d, 3);
        assert_eq!(three.iter().map(|f| f.w).collect::<Vec<_>>(), [533., 533., 535.]);
        assert_eq!((three[0].x, three[2].x + three[2].w), (d.x, d.x + d.w));
    }

    #[test]
    fn an_agent_places_a_window_and_undo_puts_it_back() {
        let mut m = model();
        let was = frame(&m, 1);
        let place = Action::WindowPlace { window: 1, display: Some(1), region: Region::Right };
        let effects = m.update(place.sent_by(Origin::Socket));
        let to = Frame::new(2400., 0., 800., 1000.);
        assert_eq!(
            effects,
            [Effect::MoveWindows { moves: vec![Move { window: 1, pid: 10, frame: to }], by_user: false }]
        );
        assert_eq!(frame(&m, 1), to);
        let effects = m.update(Action::LayoutUndo.sent_by(Origin::Socket));
        assert_eq!(
            effects,
            [Effect::MoveWindows { moves: vec![Move { window: 1, pid: 10, frame: was }], by_user: false }]
        );
        assert_eq!(m.update(Action::LayoutUndo.sent_by(Origin::Socket)), []);
    }

    #[test]
    fn a_rect_is_clamped_to_the_area_below_the_menu_bar() {
        let mut m = model();
        // The first display's menu bar, 25 high, and its Dock, 75.
        let mut displays = m.displays().to_vec();
        displays[0].visible = Some(Frame::new(0., 25., 1600., 900.));
        m.update(Action::SetDisplays { displays, main: Some("a".into()) }.sent_by(Origin::System));
        assert_eq!(m.displays_view()[0].visible, Frame::new(0., 25., 1600., 900.));
        m.update(Action::WindowPlace { window: 1, display: None, region: Region::Left }.sent_by(Origin::Socket));
        assert_eq!(frame(&m, 1), Frame::new(0., 25., 800., 900.));
        // From the area's top left; too wide or too far: inside it.
        let rect = |x, y, w, h| Action::WindowPlace {
            window: 1,
            display: Some(0),
            region: Region::Rect(Frame::new(x, y, w, h)),
        };
        m.update(rect(100., 50., 640., 480.).sent_by(Origin::Socket));
        assert_eq!(frame(&m, 1), Frame::new(100., 75., 640., 480.));
        m.update(rect(1500., -40., 3000., 480.).sent_by(Origin::Socket));
        assert_eq!(frame(&m, 1), Frame::new(0., 25., 1600., 480.));
        m.update(rect(1500., 800., 640., 480.).sent_by(Origin::Socket));
        assert_eq!(frame(&m, 1), Frame::new(960., 445., 640., 480.));
        for bad in [rect(0., 0., 0., 480.), rect(f64::NAN, 0., 640., 480.)] {
            assert_eq!(m.refusal(&bad, Origin::Socket), Some(BAD_RECT));
        }
    }

    #[test]
    fn an_agent_never_undoes_what_the_user_moved_since_nor_moves_a_panes_window() {
        let mut m = model();
        m.update(Action::WindowPlace { window: 1, display: None, region: Region::Right }.sent_by(Origin::Socket));
        // The user drags it away; the next read sees it there.
        let mut windows = m.desktop().windows.clone();
        windows[0].frame = Frame::new(300., 300., 500., 300.);
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::Socket), Some(NOTHING_TO_UNDO));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::User), None);
        // A pane takes window 1 before the next read: an agent's place of it finds none.
        let kind = Kind::App { window: 1, title: String::new(), bundle: None, name: "Slack".into() };
        m.update(Action::Open { kind, axis: crate::layout::Axis::Right, beside: None });
        let place = Action::WindowPlace { window: 1, display: None, region: Region::Left };
        assert_eq!(m.refusal(&place, Origin::Socket), Some(NO_WINDOW));
        let empty = Action::WindowTile { windows: vec![], display: None };
        assert_eq!(m.refusal(&empty, Origin::Socket), Some(NO_WINDOWS));
        for app in ["", "/Applications/X.app", "-n"] {
            let open = Action::AppOpen { app: app.into(), region: None };
            assert_eq!(m.refusal(&open, Origin::Socket), Some(BAD_APP), "{app}");
        }
    }

    #[test]
    fn a_window_goes_to_its_own_display_when_none_is_named() {
        let mut m = model();
        let windows = vec![window(3, "Notes", 2000., false)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        m.update(Action::WindowPlace { window: 3, display: None, region: Region::Left }.sent_by(Origin::Socket));
        assert_eq!(frame(&m, 3), Frame::new(1600., 0., 800., 1000.));
    }

    #[test]
    fn only_the_user_moves_the_window_they_are_in() {
        let mut m = model();
        let place = Action::WindowPlace { window: 2, display: None, region: Region::Full };
        assert_eq!(m.refusal(&place, Origin::Socket), Some(FRONTMOST));
        let tile = Action::WindowTile { windows: vec![1, 2], display: None };
        assert_eq!(m.refusal(&tile, Origin::Socket), Some(FRONTMOST));
        assert_eq!(m.refusal(&tile, Origin::User), None);
        let effects = m.update(tile.sent_by(Origin::User));
        let moves = vec![
            Move { window: 1, pid: 10, frame: Frame::new(0., 0., 800., 1000.) },
            Move { window: 2, pid: 20, frame: Frame::new(800., 0., 800., 1000.) },
        ];
        assert_eq!(effects, [Effect::MoveWindows { moves, by_user: true }]);
    }

    #[test]
    fn arrange_off_stops_agents_and_never_the_user() {
        let mut m = model();
        m.desktop.arrange = false;
        let place = Action::WindowPlace { window: 1, display: None, region: Region::Left };
        for action in [place.clone(), Action::AppOpen { app: "Slack".into(), region: None }, Action::LayoutUndo] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(ARRANGE_OFF), "{action:?}");
            assert_eq!(m.refusal(&action, Origin::User), None, "{action:?}");
        }
        assert_eq!(m.update(place.sent_by(Origin::Socket)), []);
        assert_eq!(frame(&m, 1), window(1, "Slack", 0., false).frame);
    }

    #[test]
    fn an_agent_is_told_a_window_or_display_is_not_there_and_the_user_moves_nothing() {
        let mut m = model();
        let tile = Action::WindowTile { windows: vec![1, 9], display: None };
        assert_eq!(m.refusal(&tile, Origin::Socket), Some(NO_WINDOW));
        let place = Action::WindowPlace { window: 1, display: Some(2), region: Region::Left };
        assert_eq!(m.refusal(&place, Origin::Socket), Some(NO_DISPLAY));
        assert_eq!(m.update(place.sent_by(Origin::User)), []);
    }

    #[test]
    fn an_app_opened_for_a_region_puts_its_first_new_window_there() {
        let mut m = model();
        let open = Action::AppOpen { app: "slack".into(), region: Some(Region::Right) };
        assert_eq!(m.update(open.sent_by(Origin::Socket)), [Effect::OpenApp { app: "slack".into(), front: false }]);
        // The window it had already stays; the new one goes right, once.
        let mut windows = m.desktop().windows.clone();
        windows.push(window(5, "Slack", 300., false));
        let effects = m.update(Action::DesktopWindows { windows: windows.clone() }.sent_by(Origin::System));
        let to = Frame::new(800., 0., 800., 1000.);
        assert_eq!(
            effects,
            [Effect::MoveWindows { moves: vec![Move { window: 5, pid: 50, frame: to }], by_user: false }]
        );
        windows.push(window(6, "Slack", 300., false));
        assert_eq!(m.update(Action::DesktopWindows { windows }.sent_by(Origin::System)), []);
    }

    #[test]
    fn only_the_user_grants_and_only_the_shell_reads_windows() {
        let mut m = model();
        let grant = Action::DesktopGrant { app: "com.example.slack".into(), level: Level::See };
        assert_eq!(m.refusal(&grant, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.desktop_level("com.example.slack"), Level::Off);
        m.update(grant.sent_by(Origin::User));
        assert_eq!(m.desktop_level("com.example.slack"), Level::See);
        m.update(Action::DesktopGrant { app: "com.example.slack".into(), level: Level::Off }.sent_by(Origin::User));
        assert!(m.desktop().grants.is_empty());
        let read = Action::DesktopWindows { windows: Vec::new() };
        assert_eq!(m.refusal(&read, Origin::Socket), Some(SHELLS_ALONE));
    }

    #[test]
    fn an_agent_never_undoes_the_users_arrangement_nor_moves_the_front_window_back() {
        let mut m = model();
        // The user's tile: only the user undoes it.
        m.update(Action::WindowTile { windows: vec![1, 2], display: None }.sent_by(Origin::User));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::Socket), Some(USERS_UNDO));
        assert!(matches!(&m.update(Action::LayoutUndo.sent_by(Origin::User))[..], [Effect::MoveWindows { .. }]));
        // An agent's place of a window the user then went to: its undo would move it.
        m.update(Action::WindowPlace { window: 1, display: None, region: Region::Right }.sent_by(Origin::Socket));
        let mut windows = vec![window(1, "Slack", 800., true), window(2, "Zoom", 700., false)];
        windows[0].frame = Frame::new(800., 0., 800., 1000.);
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::Socket), Some(FRONTMOST));
    }

    #[test]
    fn no_tool_moves_a_window_that_floats() {
        let mut m = model();
        m.desktop.arrange = true;
        let place = |window| Action::WindowPlace { window, display: Some(0), region: Region::Left };
        let moves = |effects: &[Effect]| effects.iter().filter(|e| matches!(e, Effect::MoveWindows { .. })).count();
        assert_eq!(moves(&m.update(place(1).sent_by(Origin::Socket))), 1);
        // Set to stay on top since: not the agent's to put back, the user's still.
        let mut windows = m.desktop.windows.clone();
        windows[0].floats = true;
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::Socket), Some(NOTHING_TO_UNDO));
        assert_eq!(m.refusal(&place(1), Origin::Socket), Some(NO_WINDOW));
        assert_eq!(moves(&m.update(place(1).sent_by(Origin::User))), 0);
        assert_eq!(moves(&m.update(Action::LayoutUndo.sent_by(Origin::User))), 1);
    }

    #[test]
    fn undo_moves_back_only_the_same_window_of_the_same_process() {
        let mut m = model();
        m.update(Action::WindowPlace { window: 1, display: None, region: Region::Right }.sent_by(Origin::Socket));
        let mut other = window(1, "Notes", 0., false);
        other.pid = 99;
        m.update(Action::DesktopWindows { windows: vec![other.clone()] }.sent_by(Origin::System));
        assert_eq!(m.update(Action::LayoutUndo.sent_by(Origin::User)), []);
        assert_eq!(frame(&m, 1), other.frame);
    }

    #[test]
    fn a_tile_with_a_window_gone_moves_nothing() {
        let mut m = model();
        assert_eq!(m.update(Action::WindowTile { windows: vec![1, 9, 2], display: None }.sent_by(Origin::User)), []);
    }

    #[test]
    fn an_agents_opened_app_is_held_to_the_rules_when_its_window_comes() {
        let open = |app: &str| Action::AppOpen { app: app.into(), region: Some(Region::Left) };
        let grown = |m: &mut Model, front| {
            let mut windows = m.desktop().windows.clone();
            windows.push(window(7, "Notes", 300., front));
            m.update(Action::DesktopWindows { windows }.sent_by(Origin::System))
        };
        // The user went to it: not moved.
        let mut m = model();
        m.update(open("notes").sent_by(Origin::Socket));
        assert_eq!(grown(&mut m, true), []);
        // Arrange went off meanwhile: not moved.
        let mut m = model();
        m.update(open("notes").sent_by(Origin::Socket));
        m.desktop.arrange = false;
        assert_eq!(grown(&mut m, false), []);
        // The user's own: moved, in front or not.
        let mut m = model();
        m.update(open("notes").sent_by(Origin::User));
        assert!(matches!(&grown(&mut m, true)[..], [Effect::MoveWindows { .. }]));
        // Another open meanwhile does not cancel it.
        let mut m = model();
        m.update(open("notes").sent_by(Origin::Socket));
        m.update(Action::AppOpen { app: "zoom".into(), region: None }.sent_by(Origin::Socket));
        assert!(matches!(&grown(&mut m, false)[..], [Effect::MoveWindows { .. }]));
    }

    #[test]
    fn an_open_whose_window_never_comes_is_given_up() {
        let mut m = model();
        m.update(Action::AppOpen { app: "slack".into(), region: Some(Region::Left) }.sent_by(Origin::Socket));
        let windows = m.desktop().windows.clone();
        for _ in 0..PENDING_READS {
            m.update(Action::DesktopWindows { windows: windows.clone() }.sent_by(Origin::System));
        }
        assert!(m.desktop().pending.is_empty());
    }

    #[test]
    fn arrange_off_holds_at_start_when_another_key_is_wrong() {
        let mut m = model();
        let text = r#"{"desktop_arrange": false, "opacity": "bad"}"#;
        m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        assert!(!m.desktop().arrange);
    }

    #[test]
    fn the_setting_turns_arrange_off() {
        let mut m = model();
        m.update(
            Action::SettingsRead { text: r#"{"desktop_arrange": false}"#.into(), written: false }
                .sent_by(Origin::System),
        );
        assert!(!m.desktop().arrange);
        m.update(Action::SettingsRead { text: "{}".into(), written: false }.sent_by(Origin::System));
        assert!(m.desktop().arrange);
    }
}
