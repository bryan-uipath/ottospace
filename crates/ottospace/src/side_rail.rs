//! The side rail (`side_rail` flag, `ottospace_core::model::side_rail`): a panel over other apps on
//! the display ottospace is not on. Always as wide as the rail, clear and click-through but for its
//! sliver until the pointer calls it: nothing is resized as it slides. In a test run the window
//! draws it: no panel opens on the user's screen, and ottospace's window is never moved.

mod commits;
mod here;
mod history;
mod in_use;
pub(crate) use here::{CHANGES_KEY, CODE_KEY};
pub(crate) mod links;
mod local;
mod panel;
mod places;
mod review;
mod stage;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use gpui::{
    AnyElement, App, Bounds, Context, MouseButton, Pixels, ScrollHandle, SharedString, UniformListScrollHandle, Window,
    div, img, point, prelude::*, px, svg,
};
use ottospace_core::ax::Frame;
use ottospace_core::model::city::At;
use ottospace_core::model::overlay::SLIDE_MS;
use ottospace_core::model::rail_review::{RAIL, Step};
use ottospace_core::model::side_rail::{
    self, Act, GRID_CELL, GRID_HEAD, GRID_PAD, MenuRow, SLIVER, Shown, Side, WIDTH,
};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::review::File;
use ottospace_core::settings::Installed;
use ottospace_core::{Action, Origin, theme};
use ottospace_mac::{icon, input, wheel};

use crate::ask_panel::test_run;
use crate::look::rgb;
use crate::motion::Slide;
use crate::scrollbar::{Bars, Fade};
use crate::surge::Surge;
use crate::{Workspace, apps, float_panel, fly, loop_ms, ns_view};

/// A press on the rail, carried out on the next tick in the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    /// ottospace's own window, to the front.
    Home,
    /// The code backdrop.
    Code,
    /// A pinned app, by its place in the list.
    App(usize),
    /// Its menu, and a row of that.
    Menu(usize),
    Row(MenuRow),
    Grid,
    Comment,
    NewTask,
    /// An app an agent uses, from the foot up.
    Agent(usize),
    Pin,
}

/// What each control known by its place in a list stands for: its kind (`file`), and each in order.
type Rows = Vec<(&'static str, Vec<String>)>;

/// Whether `id` (`side-rail:file-2`, `side-rail:grid-pin-3`) stands for another in `now` than in `was`.
fn row_moved(id: &str, was: &Rows, now: &Rows) -> bool {
    let Some(name) = id.strip_prefix("side-rail:") else { return false };
    // Another stack: each of its places may be another pull request.
    let kind = if name.starts_with("stack:") { "stack" } else { name.split('-').next().unwrap_or(name) };
    let kind = if kind == "done" { "file" } else { kind };
    let of = |rows: &Rows| rows.iter().find(|(of, _)| *of == kind).map(|(_, rows)| rows.clone());
    let (Some(was), Some(now)) = (of(was), of(now)) else { return false };
    if kind == "stack" {
        return was != now;
    }
    let at = name.rsplit('-').next().and_then(|at| at.parse::<usize>().ok());
    at.is_some_and(|at| was.get(at) != now.get(at))
}

/// Its panels whose controls sneak mode labels: the rail, its grid, the code view, an app's menu.
const LABELLED: [usize; 4] = [0, 5, 6, 8];
/// The code view's.
const CODE: usize = 6;

/// ottospace is the app in front: its window has the keyboard, and labels the rail's display as well.
fn ottospace_front() -> bool {
    ottospace_mac::ax::is_active(std::process::id() as i32)
}

/// A cell's side, the room above and below the cells, the grip's height, and the gap under each.
const CELL: f32 = side_rail::CELL as f32;
const PAD: f32 = 8.;
const GRIP: f32 = 14.;
const GAP: f32 = 4.;
/// The room of the line under the apps.
const LINE: f32 = 9.;
/// ottospace's own icon, as `Assets` knows it.
pub(crate) const HOME_ICON: &str = "icon.svg";
/// An app's icon: macOS draws one with a margin of its own.
const APP_ICON: f32 = 30.;
/// The strip beside the rail: its shadow, and the tooltip of the cell under the pointer.
const BESIDE: f32 = 260.;
/// The list of checkouts, alone on the display.
const PLACES: f32 = 560.;
const SHADOW: f32 = 28.;

/// The new-task box on the rail's display: the clear margin its shadow has in its panel, and that
/// panel's height, with room for its lists.
const BOX_MARGIN: f32 = 12.;
const BOX_HIGH: f64 = 540.;

/// The box's panel on a display `screen`, the rail's: centred, its top as far down as the box's over
/// the panes (`fly.rs`).
fn box_frame(rail: Shown, screen: Frame) -> Frame {
    let (f, w) = (rail.frame, f64::from(fly::WIDTH + 2. * BOX_MARGIN).min(screen.w));
    let down = (f.h * 0.4).round();
    let (x, y) = (screen.x + ((screen.w - w) / 2.).round(), f.y + down - f64::from(BOX_MARGIN));
    Frame { x, y, w, h: BOX_HIGH.min(f.h - down) }
}

/// A press on the rail moved this far is a drag. The room its label has.
const DRAG: f64 = 4.;
const CHIP_WIDTH: f64 = 220.;
const CHIP_HIGH: f64 = 32.;

/// From one cell's top to the next's, and the first app's top.
const STEP: f32 = CELL + GAP;
const APPS_TOP: f32 = PAD + GRIP + GAP + 2. * STEP;
/// A carried app this near an end of the apps' room scrolls them, so far a tick.
const NEAR: f32 = 20.;
const SCROLL: f32 = 4.;

/// How tall the apps' room is, on a rail `height` tall: all of them, or what the buttons and the `used` apps
/// at its foot leave.
fn apps_high(height: f32, used: usize, apps: usize) -> f32 {
    // Under it: the grid, the line, Comment, New task, the stretch and the pin.
    let rest = GAP + STEP + LINE + GAP + 2. * STEP + GAP + used as f32 * STEP + CELL + PAD;
    (apps as f32 * STEP - GAP).min(height - APPS_TOP - rest).max(CELL)
}

/// A pinned app under the pressed button: a click, or carried to another place once it has moved.
struct Carry {
    app: String,
    /// Where it was pressed, and where the pointer is, down the window.
    from: f32,
    y: f32,
    moved: bool,
    /// Let go: the next tick moves it.
    dropped: bool,
    /// The last tick saw the button up, its release not heard yet.
    up: bool,
}

impl Press {
    /// The middle of its cell, down a rail this tall with `used` apps at its foot and `apps` pinned, `scrolled` so far.
    fn middle(self, height: f32, used: usize, apps: usize, scrolled: f32) -> f32 {
        let under = if apps > 0 { APPS_TOP + apps_high(height, used, apps) + GAP } else { APPS_TOP };
        let top = match self {
            Press::Home => APPS_TOP - 2. * STEP,
            Press::Code => APPS_TOP - STEP,
            Press::App(at) | Press::Menu(at) => APPS_TOP + at as f32 * STEP - scrolled,
            Press::Grid => under,
            Press::Comment => under + STEP + LINE + GAP,
            Press::NewTask => under + 2. * STEP + LINE + GAP,
            Press::Agent(at) => height - PAD - CELL - (at + 1) as f32 * STEP,
            Press::Pin | Press::Row(_) => height - PAD - CELL,
        };
        top + CELL / 2.
    }

    fn says(self, pinned: bool, apps: &[Pinned]) -> SharedString {
        let says = match self {
            Press::App(at) | Press::Menu(at) => return apps.get(at).map(Pinned::says).unwrap_or_default(),
            Press::Row(_) | Press::Agent(_) => "",
            Press::Home => "Taloplex",
            Press::Code => "Code: this workspace's city and changes",
            Press::Grid if apps.is_empty() => "Apps",
            Press::Grid => "More apps",
            Press::Comment => "Comment on something on screen",
            Press::NewTask => "New task",
            Press::Pin if pinned => "Unpin the rail",
            Press::Pin => "Keep the rail open",
        };
        says.into()
    }
}

/// A pinned app as drawn: as the settings name it, where it is installed, and its icon.
#[derive(Clone)]
struct Pinned {
    app: String,
    path: Option<PathBuf>,
    icon: Option<Arc<gpui::Image>>,
    /// Looked for: until then no path does not mean it is missing.
    read: bool,
}

impl Pinned {
    fn unread(app: &str) -> Pinned {
        Pinned { app: app.into(), path: None, icon: None, read: false }
    }

    /// Slow (macOS's icon service): not for the main thread. Its AppKit calls are safe off it.
    fn read(app: &str) -> Pinned {
        let path = apps::installed(app);
        let png = path.as_ref().and_then(|path| icon::png_of_app(path, 2 * APP_ICON as u8));
        Pinned { app: app.into(), path, icon: png.map(crate::collect::png_image), read: true }
    }

    /// `Slack`, also when named by its bundle id.
    fn name(&self) -> String {
        let stem = self.path.as_ref().and_then(|path| path.file_stem());
        stem.map_or_else(|| self.app.clone(), |stem| stem.to_string_lossy().into_owned())
    }

    /// Its icon, else the first letter of `name`.
    fn tile(&self, name: &str) -> AnyElement {
        if let Some(icon) = &self.icon {
            return img(icon.clone()).size(px(APP_ICON)).into_any_element();
        }
        let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        let tile = div().size(px(APP_ICON - 5.)).rounded(px(6.)).bg(rgb(theme::RAISED)).text_color(rgb(theme::MUTED));
        tile.flex().items_center().justify_center().child(letter).into_any_element()
    }

    fn says(&self) -> SharedString {
        if !self.read {
            self.name().into()
        } else if self.path.is_some() {
            format!("{} · right-click for its layout", self.name()).into()
        } else {
            format!("{}: not found on this Mac. Click to unpin", self.app).into()
        }
    }
}

/// The last read of the pinned apps, on a thread of its own. A new one drops the one before.
#[derive(Default)]
struct PinRead(Option<Receiver<Vec<Pinned>>>);

impl PinRead {
    fn start(&mut self, named: Vec<String>, read: impl Fn(&str) -> Pinned + Send + 'static) {
        let (done, reads) = channel();
        self.0 = Some(reads);
        std::thread::spawn(move || {
            if done.send(named.iter().map(|app| read(app)).collect()).is_ok() {
                ottospace_mac::wake::post();
            }
        });
    }

    fn running(&self) -> bool {
        self.0.is_some()
    }

    /// What it read, once done; dropped if the pins are no longer `named`.
    fn take(&mut self, named: &[String]) -> Option<Vec<Pinned>> {
        let apps = self.0.as_ref()?.try_recv().ok()?;
        self.0 = None;
        apps.iter().map(|app| &app.app).eq(named).then_some(apps)
    }
}

/// The pins to show until they are read: those of `had` that were found, the rest unread (a missing
/// one may be installed since).
fn until_read(had: &[Pinned], named: &[String]) -> Vec<Pinned> {
    let found = |app: &String| had.iter().find(|pin| pin.app == *app && pin.path.is_some()).cloned();
    named.iter().map(|app| found(app).unwrap_or_else(|| Pinned::unread(app))).collect()
}

/// Whether a press that waited is still carried out: not on an app now found missing (a click would
/// unpin it before the rail says so), nor a menu once the rail is in (it would come out again).
fn still_meant(press: Press, apps: &[Pinned], out: bool) -> bool {
    match press {
        Press::App(at) => apps.get(at).is_some_and(|app| app.path.is_some()),
        _ => out,
    }
}

/// A window's number, as the window server has it. Not for one being updated.
fn number_of(handle: gpui::AnyWindowHandle, cx: &mut App) -> Option<u32> {
    handle.update(cx, |_, window, _| crate::comment::own_window(window)).ok().flatten()
}

/// A click in the grid: an app to open, or to pin or unpin.
struct Chosen {
    app: String,
    path: PathBuf,
    pin: bool,
}

/// An app's icon in the grid, and how many are drawn a tick: a hundred at once would hold the window.
const GRID_ICON: f32 = 38.;
const ICONS_A_TICK: usize = 4;

/// What the shell holds of the rail.
#[derive(Default)]
pub(crate) struct SideRail {
    /// What the numbered controls stood for as sneak mode started.
    rows: Rows,
    /// The rail, the display it would be dropped on, and what is beside it (clicks go through).
    /// Then the new-task box, what a drag of the rail carries, the grid, the code backdrop, the projector,
    /// an app's layout panel over that, and a saved layout's surge.
    panels: [float_panel::Panel; 10],
    panel: panel::Panel,
    surge: Option<Surge>,
    /// The last save of a layout was written.
    pub(crate) saved: bool,
    /// Test runs: how many there were.
    pub(crate) surges: usize,
    /// Whether the backdrop is over the apps, and among their windows, as last set.
    front: Option<(bool, bool)>,
    chosen: Vec<Chosen>,
    /// The grid's icons, by where the app is; none: it has none.
    icons: HashMap<String, Option<Arc<gpui::Image>>>,
    /// The grid's scroll, and the code backdrop's.
    bars: Bars,
    code_bars: Bars,
    code_list: UniformListScrollHandle,
    diff: review::Diff,
    links: links::Asked,
    counts: places::Counts,
    local: local::Reader,
    commits: commits::Commits,
    history: history::History,
    /// Some of them are still to be read.
    icons_due: bool,
    /// The box's panel has the keyboard, taken from this app (its pid; none: ottospace's).
    keys: Option<Option<i32>>,
    /// The box is to take the keyboard: it opened, or was clicked.
    take: bool,
    /// The diff has the keyboard, taken from this app, as `keys`; and it is to take it, whoever
    /// is in front: it was clicked, or ⌃⌘C pressed.
    diff_keys: Option<Option<i32>>,
    diff_take: bool,
    /// The code view was clicked, no matter where: it is to take it, unless ottospace is in front.
    code_take: bool,
    /// Its diff was open at the last tick.
    diff_was: bool,
    /// The grid or an app's menu has the keyboard, as `keys`, and whether it was the code view's; and it is to
    /// take it: it was opened.
    float_keys: Option<(Option<i32>, bool)>,
    float_take: bool,
    /// Esc there: it gives it back.
    diff_give: bool,
    /// Where the box is, or was until its keyboard is given back.
    box_at: Option<Frame>,
    /// It was on the rail's display at the last tick.
    beside: bool,
    /// The pinned apps, read as the rail comes out.
    apps: Vec<Pinned>,
    /// Their scroll, for more than the rail has room for, and the one the user carries.
    pub(crate) apps_bars: Bars,
    apps_scroll: ScrollHandle,
    carry: Option<Carry>,
    /// The apps agents use outside the panes.
    in_use: in_use::InUses,
    pin_read: PinRead,
    /// A press on one not read yet: carried out once it is, unless another press came.
    waits: Option<Press>,
    /// It was out at the last tick.
    was_out: bool,
    /// The cell under the pointer.
    hovered: Option<Press>,
    /// How far out it is drawn, 0 to 1.
    share: f32,
    slide: Slide,
    /// A pane was on its display at the last tick (`stage`).
    staged: bool,
    /// Its window had the keyboard then; the app it took it from; the user acted since.
    pub(crate) stage_has: bool,
    /// A pane is there, and its window or ottospace's own had the keyboard.
    pub(crate) ours_has: bool,
    stage_from: Option<i32>,
    pub(crate) stage_user: bool,
    /// The code backdrop's city, on its way between its display and the map; none: at rest there.
    map: Option<Slide>,
    /// While it waits for an image of its city to glide.
    map_held: Option<crate::motion::Clock>,
    /// It slides: each tick looks.
    moves: bool,
    /// Whether its panel lets clicks through, as last set.
    through: Option<bool>,
    /// In the order they came.
    pressed: Vec<Press>,
    /// The user holds the rail, and where the pointer is.
    held: Option<[f64; 2]>,
    /// Where it was taken, and whether it has moved from there: a drag, not a click.
    from: [f64; 2],
    dragged: bool,
    /// Where it was let go: the pointer may be elsewhere by the next tick.
    released: Option<[f64; 2]>,
    /// The top row's Code button has room for its words.
    button_whole: std::cell::Cell<bool>,
    /// The pointer's moves are heard.
    listens: bool,
    drawn: String,
    /// Test runs: the times ottospace's window would have moved.
    pub(crate) main_moves: usize,
    /// Test runs: the times it would have come to the front.
    pub(crate) main_fronts: usize,
}

impl Workspace {
    /// The rail needs each frame: it slides, is held, or waits on the pointer.
    pub(crate) fn side_rail_busy(&self) -> bool {
        let rail = &self.side_rail;
        rail.keys.is_some()
            || rail.beside
            || rail.take
            || rail.moves
            || rail.held.is_some()
            || rail.carry.is_some()
            || !rail.pressed.is_empty()
            || !rail.chosen.is_empty()
            || rail.icons_due
            || !test_run() && self.model.side_rail_waits()
            || rail.surge.is_some()
            // The backdrop opens, then goes where it belongs among the apps.
            || !test_run() && self.model.side_rail_backdrop().is_some() && self.side_rail.front.is_none()
    }

    /// The code backdrop, drawn again at once, typing or not.
    pub(crate) fn redraw_backdrop(&self, cx: &mut Context<Self>) {
        self.side_rail.panels[6].redraw(cx);
    }

    /// Each tick: what was pressed, where the pointer is, then the panels.
    pub(crate) fn side_rail_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        // With no rail (the Curtain, a display gone) what was pressed or slid is over.
        if self.model.side_rail().is_none() {
            let rail = &mut self.side_rail;
            (rail.held, rail.released, rail.moves, rail.hovered, rail.share) = (None, None, false, None, 0.);
            rail.pressed.clear();
            rail.waits = None;
            rail.carry = None;
            rail.chosen.clear();
            rail.surge = None;
        }
        // Its display went while it was dragged: with one there is nowhere to drop it.
        if self.model.side_rail().is_some_and(|rail| rail.alone) {
            (self.side_rail.held, self.side_rail.released) = (None, None);
        }
        if self.side_rail.surge.as_mut().is_some_and(Surge::over) {
            self.side_rail.surge = None;
            cx.notify();
        }
        self.side_rail_carry_lost();
        self.side_rail_carry_scrolls(cx);
        if let Some(carry) = self.side_rail.carry.take_if(|carry| carry.dropped)
            && let Some((_, to)) = self.side_rail_carried(&carry)
        {
            self.dispatch(Action::SideRail(Act::MoveApp { app: carry.app, to }), Origin::User, window, cx);
        }
        // Before a press may open another app's.
        self.layout_panel_tick();
        for press in std::mem::take(&mut self.side_rail.pressed) {
            self.side_rail_press(press, window, cx);
        }
        for Chosen { app, path, pin } in std::mem::take(&mut self.side_rail.chosen) {
            self.side_rail.waits = None;
            if pin {
                // By its name, unless that is not found again (`Editor .app`): then by its bundle id.
                let pinned = self.side_rail.apps.iter().any(|pin| pin.app == app);
                let found = pinned || apps::installed(app.trim()).is_some_and(|at| at == path);
                let app = if found { app } else { icon::bundle_id(&path).unwrap_or(app) };
                self.dispatch(Action::SideRail(Act::PinApp { app }), Origin::User, window, cx);
                if !pinned {
                    // The new one is last: in view.
                    self.side_rail.apps_scroll.scroll_to_item(self.model.side_rail_apps().len().saturating_sub(1));
                }
                self.side_rail.drawn.clear();
            } else {
                self.side_rail_open(app, Some(&path), window, cx);
            }
        }
        // Its box's page too: ottospace's window, covered, draws no frame that would (`box_page_sync`).
        if self.model.side_rail_box() {
            self.box_page_sync(cx);
        }
        self.side_rail_apps_seen(cx);
        self.rail_in_use_tick(cx);
        self.side_rail_icons(cx);
        self.rail_diff_tick(window, cx);
        self.rail_links_tick(window, cx);
        self.rail_places_tick(window, cx);
        self.rail_local_tick(window, cx);
        self.rail_commits_tick(window, cx);
        self.rail_history_tick(window, cx);
        if test_run() {
            return;
        }
        if self.model.side_rail().is_some() {
            self.side_rail_pointer(window, cx);
        }
        self.side_rail_keys(window, cx);
        self.rail_diff_keys(window, cx);
        self.rail_float_keys(cx);
        self.sync_side_rail(cx);
    }

    /// The pinned apps with their icons: read as the rail comes out (an app may be installed since), or
    /// as the settings change while it is. Shown at once with what is known.
    fn side_rail_apps_seen(&mut self, cx: &mut Context<Self>) {
        let out = self.model.side_rail().is_some_and(|rail| rail.out);
        let came = out && !self.side_rail.was_out;
        self.side_rail.was_out = out;
        let named = self.model.side_rail_apps();
        if let Some(apps) = self.side_rail.pin_read.take(named) {
            self.side_rail.apps = apps;
            let waited = self.side_rail.waits.take().filter(|press| still_meant(*press, &self.side_rail.apps, out));
            self.side_rail.pressed.extend(waited);
            self.side_rail.drawn.clear();
            cx.notify();
        }
        if came {
            // The top ones first, wherever it was left.
            self.side_rail.apps_scroll.set_offset(point(px(0.), px(0.)));
        }
        let other = !self.side_rail.apps.iter().map(|app| &app.app).eq(named);
        if came || out && other {
            if other {
                // Its place in the list may be another app's now.
                self.side_rail.waits = None;
            }
            self.side_rail.apps = until_read(&self.side_rail.apps, named);
            // Out again during a slow read of the same pins: that one will do, not a thread each time.
            if other || !self.side_rail.pin_read.running() {
                self.side_rail.pin_read.start(named.to_vec(), Pinned::read);
            }
            self.side_rail.drawn.clear();
            cx.notify();
        }
    }

    fn side_rail_press(&mut self, press: Press, window: &Window, cx: &mut Context<Self>) {
        self.side_rail.waits = None;
        if let Press::App(at) | Press::Menu(at) = press
            && self.side_rail.apps.get(at).is_some_and(|app| !app.read)
        {
            self.side_rail.waits = Some(press);
            return;
        }
        match press {
            Press::App(at) => {
                // As drawn: the settings may name others by now.
                let Some(app) = self.side_rail.apps.get(at) else { return };
                let (named, path) = (app.app.clone(), app.path.clone());
                // Not on this Mac: the grid has no pin of it to click.
                if path.is_none() && self.model.side_rail_app_unseen(&named) {
                    self.dispatch(Action::SideRail(Act::PinApp { app: named }), Origin::User, window, cx);
                    return;
                }
                self.side_rail_open(named, path.as_deref(), window, cx);
            }
            Press::Menu(at) => {
                let Some(app) = self.side_rail.apps.get(at).filter(|app| app.path.is_some()) else { return };
                let (named, bundle) = (app.app.clone(), app.path.as_deref().and_then(icon::bundle_id));
                self.read_desktop_now(window, cx);
                let look = self.look_at(bundle.as_deref(), &named, None);
                let y = f64::from(press.middle(0., 0, 0, self.side_rail_scrolled()) - CELL / 2.);
                self.dispatch(Action::SideRail(Act::Menu { app: named, bundle, y, look }), Origin::User, window, cx);
                self.side_rail_floats(window, cx);
            }
            Press::Row(row) => {
                let Some((menu, _)) = self.model.side_rail_menu().filter(|(_, rows)| rows.contains(&row)) else {
                    return;
                };
                let (app, bundle) = (menu.app.clone(), menu.bundle.clone());
                let action = match row {
                    MenuRow::Snap => {
                        let path =
                            self.side_rail.apps.iter().find(|pin| pin.app == app).and_then(|pin| pin.path.clone());
                        return self.side_rail_open(app, path.as_deref(), window, cx);
                    }
                    MenuRow::Keep => {
                        let look = self.look_at(bundle.as_deref(), &app, None);
                        Action::SideRail(Act::Keep { app, bundle, look })
                    }
                    MenuRow::Back => Action::SideRail(Act::Back { app, bundle }),
                    MenuRow::Forget => Action::SideRail(Act::Forget { app, bundle }),
                    MenuRow::Unpin => Action::SideRail(Act::PinApp { app }),
                };
                self.dispatch(action, Origin::User, window, cx);
                self.side_rail.drawn.clear();
            }
            Press::Home => self.side_rail_to_main(window, cx),
            Press::Code => {
                // With one display the code is in ottospace's window: that comes forward with it.
                let alone = self.model.side_rail().is_some_and(|rail| rail.alone);
                // Open there, but behind another app: seen first, not closed.
                if alone && self.model.code_here() && !test_run() && !ottospace_front() {
                    return self.side_rail_to_main(window, cx);
                }
                self.code_opens(window, cx);
                self.dispatch(Action::SideRail(Act::Code), Origin::User, window, cx);
                self.side_rail.code_take = true;
                if alone {
                    self.side_rail_to_main(window, cx);
                }
            }
            Press::Grid => {
                let mut recent = Vec::new();
                if !self.model.side_rail().is_some_and(|rail| rail.grid) {
                    self.side_rail.bars = Bars::default();
                    self.offer_installed(cx);
                    recent = crate::apps::recent_bundles();
                }
                self.dispatch(Action::SideRail(Act::Grid { recent }), Origin::User, window, cx);
                self.side_rail_floats(window, cx);
            }
            Press::Comment => {
                self.error = self.comment_start(Origin::User, false, window, cx).err();
                cx.notify();
            }
            Press::NewTask => {
                // Open already, its line is kept: it comes here, or takes the keyboard again.
                if !self.model.compose_modal() {
                    self.with_origin(Origin::User, |this| this.new_task(window, cx));
                }
                self.dispatch(Action::SideRail(Act::Box { beside: true }), Origin::User, window, cx);
                self.side_rail.take = self.model.side_rail_box();
                // Refused a place there, the box is in ottospace's window.
                if !self.side_rail.take {
                    self.side_rail_to_main(window, cx);
                }
            }
            Press::Agent(at) => self.rail_in_use_pressed(at, cx),
            Press::Pin => {
                self.dispatch(Action::SideRail(Act::Pin), Origin::User, window, cx);
            }
        }
    }

    /// The grid or a menu opened: it is to take the keyboard, and opened by a key stays though the pointer is
    /// not on it.
    fn side_rail_floats(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.side_rail.float_take = true;
        let at = wheel::pointer();
        if !test_run() && self.model.side_rail_minds(at.x, at.y) {
            self.dispatch(Action::SideRail(Act::Kept), Origin::System, window, cx);
        }
    }

    /// Looks whether an app's window came over the code backdrop.
    pub(crate) fn side_rail_covered(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.model.side_rail().is_some_and(|rail| rail.code_front) || self.side_rail.front != Some((true, true)) {
            return;
        }
        let Some(handle) = self.side_rail.panels[6].handle() else { return };
        if number_of(handle, cx).is_some_and(ottospace_mac::on_screen::covered) {
            self.dispatch(Action::SideRail(Act::Covered), Origin::System, window, cx);
        }
    }

    /// The open panel's app looked at again: someone started to share, a window closed.
    pub(crate) fn side_rail_looks(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((menu, _)) = self.model.side_rail_menu() else { return };
        let look = self.look_at(menu.bundle.as_deref(), &menu.app, None);
        if look != *menu.look() {
            self.dispatch(Action::SideRail(Act::Seen { look }), Origin::System, window, cx);
        }
    }

    /// The user's click on an app, `app` as named and `path` where it is.
    fn side_rail_open(&mut self, app: String, path: Option<&Path>, window: &Window, cx: &mut Context<Self>) {
        // The keyboard will be its, not the last app's again as the grid closes.
        self.side_rail.float_keys = None;
        // Which of its windows is in front may be news since the last read.
        if !self.desktop_moving() {
            self.read_desktop_now(window, cx);
        }
        let action = match self.model.side_rail_app(app, path.and_then(icon::bundle_id)) {
            Action::SideRail(Act::App { app, bundle }) => {
                let look = self.look_at(bundle.as_deref(), &app, None);
                Action::SideRail(Act::Snap { app, bundle, look })
            }
            action => action,
        };
        self.dispatch(action.clone(), Origin::User, window, cx);
        // Its window is in a pane: ottospace is where it shows.
        if matches!(action, Action::Focus { .. }) {
            // Chosen from the grid: that is done with.
            if self.model.side_rail().is_some_and(|rail| rail.grid) {
                self.dispatch(Action::SideRail(Act::Grid { recent: Vec::new() }), Origin::User, window, cx);
            }
            self.side_rail_to_main(window, cx);
        }
    }

    /// The open grid's icons, a few a tick, in the order shown.
    fn side_rail_icons(&mut self, cx: &mut Context<Self>) {
        self.side_rail.icons_due = false;
        if self.model.side_rail_grid_frame().is_none() {
            return;
        }
        let known = &self.side_rail.icons;
        let due = self.model.side_rail_grid().iter().map(|(app, _)| app.path.clone());
        let due: Vec<String> = due.filter(|path| !known.contains_key(path)).take(ICONS_A_TICK).collect();
        if due.is_empty() {
            return;
        }
        for path in due {
            let png = icon::png_of_app(Path::new(&path), 2 * GRID_ICON as u8);
            self.side_rail.icons.insert(path, png.map(crate::collect::png_image));
        }
        self.side_rail.icons_due = true;
        self.side_rail.drawn.clear();
        cx.notify();
    }

    /// The pointer, read while it matters: near the edge, off the rail, or holding it.
    fn side_rail_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.side_rail.listens, true) {
            wheel::listen_moves();
        }
        let at = wheel::pointer();
        if self.side_rail.held.is_some() {
            let released = self.side_rail.released.take();
            if released.is_none() && input::left_button_down() {
                self.side_rail.held = Some([at.x, at.y]);
                let [x, y] = self.side_rail.from;
                self.side_rail.dragged |= (at.x - x).hypot(at.y - y) >= DRAG;
                return;
            }
            self.side_rail.held = None;
            let [x, y] = released.unwrap_or([at.x, at.y]);
            // SAFETY: GPUI's own view, on the main thread.
            let placed = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::placement(view) });
            if let Some(placed) = placed {
                let drop = Act::Drop { x, y, window: placed.window };
                self.dispatch(Action::SideRail(drop), Origin::User, window, cx);
            }
        } else if self.side_rail.carry.is_none() && self.model.side_rail_minds(at.x, at.y) {
            let act = Act::Pointer { x: at.x, y: at.y, now: loop_ms(), held: input::any_button_down() };
            self.dispatch(Action::SideRail(act), Origin::System, window, cx);
        }
    }

    /// Where the strip beside the rail is: a shadow and words, seen through.
    fn side_rail_strip(&self) -> Option<Frame> {
        let rail = self.model.side_rail().filter(|rail| rail.out || self.side_rail.moves)?;
        let (f, w) = (rail.frame, f64::from(BESIDE));
        Some(Frame { x: if rail.side == Side::Left { f.x + f.w } else { f.x - w }, w, ..f })
    }

    /// Its panel that is seen through: the strip, or once in, the rail's own but for its sliver.
    pub(crate) fn side_rail_clear(&self) -> Option<Frame> {
        self.side_rail_strip().or_else(|| self.model.side_rail().map(|rail| rail.frame))
    }

    fn sync_side_rail(&mut self, cx: &mut Context<Self>) {
        let shown = self.model.side_rail();
        wheel::wake_on(self.model.side_rail_wakes());
        let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
        if !shown.is_some_and(|rail| rail.out) {
            self.side_rail.hovered = None;
        }
        let (hovered, share) = (self.side_rail.hovered, self.side_rail.share);
        let drawn = format!(
            "{:?} {shown:?} {target:?} {} {hovered:?} {share:.2} {} {} {:?} {:?} {:?} {}",
            self.model.sneak.as_ref().map(|sneak| {
                let here = sneak.targets.iter().filter(|t| t.target.beside);
                (&sneak.typed, here.map(|t| (&t.label, t.pill)).collect::<Vec<_>>())
            }),
            self.model.comment.is_some(),
            self.side_rail.held.is_some(),
            self.layout_panel_drawn(),
            self.model.side_rail_code_room(),
            self.model.row_menu().map(|(menu, _)| menu.selected),
            self.side_rail.carry.as_ref().and_then(|carry| self.side_rail_carried(carry)),
            self.side_rail_scrolled(),
        );
        let beside = self.side_rail_strip();
        let code = self.model.side_rail_backdrop();
        let redraw = drawn != self.side_rail.drawn;
        self.side_rail.drawn = drawn;
        let slot: float_panel::Slot = |ws, at| &mut ws.side_rail.panels[at];
        // The box's stays, empty, until ↵ is up, its display gone too: its repeats never reach the app
        // under it.
        let screen = |rail: &Shown| self.model.displays()[rail.display].frame;
        let now = shown.filter(|rail| rail.boxed).map(|rail| box_frame(rail, screen(&rail)));
        self.side_rail.box_at = now.or(self.side_rail.box_at.filter(|_| self.side_rail.keys.is_some()));
        let boxed = self.side_rail.box_at;
        // Just off the pointer, as a dragged pane's.
        let chip = self.side_rail.held.filter(|_| self.side_rail.dragged && shown.is_some());
        let chip = chip.map(|[x, y]| Frame { x: x + 12., y: y + 10., w: CHIP_WIDTH, h: CHIP_HIGH });
        let grid = self.model.side_rail_grid_frame();
        let menu = self.model.side_rail_menu_frame();
        // Before the panel, with nothing to show too: opened after it, it would lie over it.
        let shines = self.model.side_rail_projector().map(|(over, _)| over);
        let surge = self.side_rail.surge.as_ref().map(|surge| surge.over);
        let [at, to] = [shown.map(|rail| rail.frame), target.map(|target| target.frame)];
        let frames = [at, to, beside, boxed, chip, grid, code, shines, menu, surge];
        self.side_rail.panels[5].typed = Some(Self::rail_diff_typed);
        self.side_rail.panels[8].typed = Some(Self::rail_diff_typed);
        self.side_rail.panels[6].backdrop = true;
        self.side_rail.panels[3].typed = Some(Self::side_rail_typed);
        self.side_rail.panels[6].typed = Some(Self::rail_diff_typed);
        for (at, frame) in frames.into_iter().enumerate() {
            self.side_rail.panels[at].rail = true;
            self.side_rail.panels[at].sync(frame, redraw, at, Self::draw_side_rail, slot, cx);
        }
        let front = shown.map_or((false, false), |rail| (rail.code_front, rail.among()));
        match self.side_rail.panels[6].handle() {
            None => self.side_rail.front = None,
            Some(handle) if self.side_rail.front != Some(front) => {
                self.side_rail.front = Some(front);
                cx.defer(move |cx: &mut App| {
                    let _ = handle.update(cx, |_, window, _| {
                        if let Some(view) = ns_view(window) {
                            // SAFETY: GPUI's own view of a live window, on the main thread.
                            unsafe { ottospace_mac::window::backdrop_front(view, front.0, front.1) };
                        }
                    });
                });
            }
            Some(_) => {}
        }
        let Some(handle) = self.side_rail.panels[0].handle() else {
            self.side_rail.through = None;
            return;
        };
        // On its way back in, a button still seen still takes its click.
        let through = !shown.is_some_and(|rail| rail.out) && !self.side_rail.moves;
        if self.side_rail.through != Some(through) {
            self.side_rail.through = Some(through);
            cx.defer(move |cx: &mut App| {
                let _ = handle.update(cx, |_, window, _| {
                    if let Some(view) = ns_view(window) {
                        // SAFETY: GPUI's own view of a live window, on the main thread.
                        unsafe { ottospace_mac::window::click_through(view, through) };
                    }
                });
            });
        }
    }

    fn draw_side_rail(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if at == 1 {
            let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
            let says = if target.is_some_and(|t| t.swap) { "Swap with Taloplex" } else { "Move the rail here" };
            let area = div().size_full().flex().items_center().justify_center().border_2();
            let area = area.border_color(rgb(theme::PRIMARY)).bg(gpui::Hsla::from(rgb(theme::PRIMARY)).opacity(0.15));
            let says = div().px_4().py_2().rounded_md().bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT)).child(says);
            return area.child(says).into_any_element();
        }
        // An agent's cursor over a moved pane: where its header was is last frame's, read before it is cleared.
        if at == CODE && self.model.stage().is_some() {
            self.render_ghosts(window, cx);
        }
        if LABELLED.contains(&at) {
            let open = LABELLED.iter().filter_map(|at| Some(self.side_rail.panels[*at].handle()?.window_id()));
            self.controls.begin_beside(window, &open.collect::<Vec<_>>());
        }
        let view = match at {
            2 => self.side_rail_beside(f32::from(window.viewport_size().height)),
            3 => self.side_rail_box_view(window, cx),
            4 => Some(self.side_rail_chip()),
            5 => self.side_rail_grid_view(cx),
            6 => self.model.side_rail_code_room().and_then(|room| {
                let of = |x: f64| px(x as f32);
                let room = Bounds::new(point(of(room.x), of(room.y)), gpui::size(of(room.w), of(room.h)));
                match self.model.stage() {
                    Some(pane) => self.stage_view(pane, room, window, cx),
                    None => self.side_rail_code_view(room, window, cx),
                }
            }),
            7 => self.projector_view(window),
            8 => self.layout_panel_view(cx),
            9 => self.side_rail.surge.as_mut().and_then(|surge| surge.view(window)),
            _ => self.side_rail_view(f32::from(window.viewport_size().height), window, cx),
        };
        let window_id = window.window_handle().window_id();
        let place = self.side_rail_labelled().into_iter().find(|(of, _)| *of == window_id);
        let labels = self.model.sneak.as_ref().zip(place).map(|(sneak, (_, at))| crate::sneak::labels(sneak, Some(at)));
        // A panel has no workspace around it to take the colour of its text from: it would be black.
        let root = div().size_full().text_color(rgb(theme::TEXT)).children(view).children(labels);
        let root = root.capture_any_mouse_down(cx.listener(Self::side_rail_pressed_first));
        if !matches!(at, 5 | 6 | 8) {
            return root.into_any_element();
        }
        // As the workspace's root: the diff's keys, and a comment's field, while it has the focus.
        window.focus(&self.focus);
        let keys = cx.listener(move |this, event, window, cx| match at {
            6 if this.model.stage().is_some() => this.stage_key(event, window, cx),
            6 => this.rail_diff_key(event, window, cx),
            _ => this.rail_float_key(event, window, cx),
        });
        // A page moved there hears a key let go, as in ottospace's window.
        let up = cx.listener(move |this, event: &gpui::KeyUpEvent, _, _| {
            if at == CODE && this.model.stage_keys() {
                this.web_key_up(event);
            }
        });
        root.track_focus(&self.focus).on_key_down(keys).on_key_up(up).into_any_element()
    }

    /// Its windows whose controls sneak mode labels, while the user sees them: each and its top left on the
    /// display. The rail itself, out; its grid or an app's menu; else the code view, no app over it.
    pub(crate) fn side_rail_labelled(&self) -> Vec<(gpui::WindowId, [f64; 2])> {
        let Some(rail) = self.model.side_rail() else { return Vec::new() };
        let screen = self.model.displays()[rail.display].frame;
        let floats = rail.grid || rail.menu;
        let seen = |at: usize| match at {
            6 => !floats && self.model.side_rail_code_seen(),
            _ => rail.out,
        };
        let place = |at: usize| {
            let panel = &self.side_rail.panels[at];
            let (handle, frame) = panel.handle().zip(panel.frame())?;
            Some((handle.window_id(), [frame.x - screen.x, frame.y - screen.y]))
        };
        LABELLED.into_iter().filter(|at| seen(*at)).filter_map(place).collect()
    }

    /// Its open windows as the window server numbers them, for comment mode: those it points at (the rail out,
    /// the grid, an app's menu, the code view), then those clicks go through, which it looks through.
    pub(crate) fn side_rail_numbers(&self, cx: &mut Context<Self>) -> (Vec<u32>, Vec<u32>) {
        let out = self.model.side_rail().is_some_and(|rail| rail.out);
        let (mut picked, mut through) = (Vec::new(), Vec::new());
        for (at, panel) in self.side_rail.panels.iter().enumerate() {
            let Some(number) = panel.handle().and_then(|handle| number_of(handle, cx)) else { continue };
            match at {
                // The new-task box: neither.
                3 => {}
                0 if !out => through.push(number),
                _ if LABELLED.contains(&at) => picked.push(number),
                _ => through.push(number),
            }
        }
        (picked, through)
    }

    /// The window `number` of the side rail's, and whether it is the code view's.
    pub(crate) fn side_rail_numbered(&self, number: u32, cx: &mut Context<Self>) -> Option<(gpui::WindowId, bool)> {
        LABELLED.into_iter().find_map(|at| {
            let handle = self.side_rail.panels[at].handle()?;
            (number_of(handle, cx) == Some(number)).then(|| (handle.window_id(), at == CODE))
        })
    }

    /// The code view's window on the second display: its number, its size in points and its controls. A test
    /// run draws it in ottospace's window, `main`: that one stands for it.
    pub(crate) fn side_rail_code_drawn(
        &self,
        main: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(u32, gpui::Size<Pixels>, std::collections::BTreeMap<String, Bounds<Pixels>>)> {
        self.model.side_rail().filter(|rail| rail.code)?;
        if test_run() {
            let number = crate::comment::own_window(main)?;
            return Some((number, main.viewport_size(), self.controls.drawn_with("side-rail:")));
        }
        let handle = self.side_rail.panels[CODE].handle()?;
        let size = handle.update(cx, |_, window, _| window.viewport_size()).ok()?;
        Some((number_of(handle, cx)?, size, self.controls.drawn_beside(handle.window_id())))
    }

    /// Next: ottospace forward, then its control `id` as chosen there.
    pub(crate) fn side_rail_activate(&mut self, id: String, cx: &mut Context<Self>) {
        self.side_rail_main_forward(cx);
        self.next_in_main(cx, move |ws, window, cx| ws.activate(&id, window, cx));
    }

    /// Next, `run` in ottospace's window, as the user's.
    pub(crate) fn next_in_main(
        &self,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &Window, &mut Context<Self>) + 'static,
    ) {
        let (main, ws) = (self.main_window, cx.entity());
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                ws.update(cx, |ws, cx| ws.with_origin(Origin::User, |ws| run(ws, window, cx)))
            });
        });
    }

    /// A press in a labelled window: the click is the choice, as in ottospace's (`press_first`).
    fn side_rail_pressed_first(&mut self, _: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.sneak.is_some() {
            self.dispatch(Action::LeaveSneak, Origin::User, window, cx);
        }
        if self.side_rail_code_window(window) {
            self.side_rail.code_take = true;
            ottospace_mac::wake::post();
        }
    }

    /// In a test run: the rail over the window, at its side.
    pub(crate) fn render_side_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !test_run() {
            return None;
        }
        let side = self.model.side_rail()?.side;
        let height = f32::from(window.viewport_size().height) - crate::TOP_BAR;
        let view = self.side_rail_view(height, window, cx)?;
        let beside = self.side_rail_beside(height);
        let from_edge = |x: f32, w: f32| {
            let at = div().absolute().top(px(crate::TOP_BAR)).bottom_0().w(px(w));
            if side == Side::Left { at.left(px(x)) } else { at.right(px(x)) }
        };
        let rail = from_edge(0., WIDTH as f32).child(view);
        let beside = beside.map(|beside| from_edge(WIDTH as f32, BESIDE).child(beside));
        let boxed = self.model.side_rail_box().then(|| {
            let down = f32::from(window.viewport_size().height) * 0.4;
            let place = div().absolute().inset_0().flex().justify_center().items_start().pt(px(down));
            place.child(div().w(px(fly::WIDTH)).child(self.box_page(cx)))
        });
        let mut floats = Vec::new();
        for (frame, menu) in [(self.model.side_rail_grid_frame(), false), (self.model.side_rail_menu_frame(), true)] {
            let Some((grid, rail)) = frame.zip(self.model.side_rail()) else { continue };
            let (at, off) = (rail.frame, grid.x - rail.frame.x);
            let x = if side == Side::Left { off } else { at.w - off - grid.w };
            let view = if menu { self.layout_panel_view(cx) } else { self.side_rail_grid_view(cx) };
            floats.push(
                from_edge(x as f32, grid.w as f32)
                    .child(div().mt(px((grid.y - at.y) as f32)).h(px(grid.h as f32)).children(view)),
            );
        }
        // Under an app it is not seen: this window has none over it.
        let shown = self.model.side_rail().filter(|rail| rail.code_front);
        let code = shown.and_then(|rail| {
            let inset = px(if rail.pinned { WIDTH as f32 } else { 0. });
            // A window of its own, but here: no click goes on to the one under it.
            let at = div().occlude().absolute().top(px(crate::TOP_BAR)).bottom_0().left_0().right_0();
            let at = if side == Side::Left { at.left(inset) } else { at.right(inset) };
            let area = window.viewport_size() - gpui::size(inset, px(crate::TOP_BAR));
            let room = Bounds::new(point(px(0.), px(0.)), area);
            Some(at.child(match rail.stage {
                Some(pane) => self.stage_view(pane, room, window, cx)?,
                None => self.side_rail_code_view(room, window, cx)?,
            }))
        });
        let shines = self.projector_view(window).map(|view| {
            let at = div().absolute().top(px(crate::TOP_BAR)).bottom_0().left_0().right_0();
            let at = if side == Side::Left { at.left(px(WIDTH as f32)) } else { at.right(px(WIDTH as f32)) };
            at.child(view)
        });
        let surge = self.side_rail.surge.as_mut().and_then(|surge| surge.view(window));
        let view = div().absolute().inset_0().children(code).children(shines).child(rail).children(beside);
        let view = view.children(floats).children(boxed).children(surge);
        Some(view.into_any_element())
    }

    /// The front workspace's code: its checkout's city, and the files of its change (`review`), in `room` of
    /// the panel (`side_rail_code_room`).
    fn side_rail_code_view(
        &mut self,
        room: Bounds<gpui::Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = self.model.code_side()?;
        self.side_rail.code_bars.begin();
        let muted = |says: String| div().text_xs().text_color(rgb(theme::MUTED)).child(says);
        let panel = div().id("side-rail-code").relative().size_full().overflow_hidden();
        // Open where its city is on a live layer, under this window's content.
        let panel = match self.rail_background(window) {
            Some(around) => panel.child(around),
            // The main window's background is round its layers already.
            None if self.model.code_here() => panel,
            None => panel.bg(rgb(theme::BACKGROUND)),
        };
        // As the workspace's root: the city's hover and drags follow the pointer.
        let panel = panel
            .on_mouse_move(cx.listener(|this, e: &gpui::MouseMoveEvent, window, cx| {
                this.city_hover(e.position, window, cx);
                this.city_drag_move(e, window, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| this.city_release(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, window, cx| this.city_release(window, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(|this, _, window, cx| this.city_release(window, cx)))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(|this, _, window, cx| this.city_release(window, cx)));
        let Some((dir, files)): Option<(String, Rc<[File]>)> = self.city_for(At::Rail).map(|city| {
            // The change's own: its city may not light them (`city_layers`).
            let files = self.model.rail_files().into_iter().cloned().collect();
            (city.dir.to_string(), files)
        }) else {
            let list = self.rail_places_view(theme::BACKGROUND, cx).map(|list| {
                let says = muted("This workspace has no checkout. Pick one to show here.".into());
                let column = div().w(px(PLACES)).max_w_full().h_full().flex().flex_col().gap_2().py_4();
                let at = div().absolute().left(room.origin.x).top(room.origin.y).w(room.size.width).h(room.size.height);
                at.flex().justify_center().child(column.child(says.px_3()).child(list))
            });
            let none = list.is_none().then(|| {
                let says = "This workspace has no checkout: its city shows here once you open one from Repos.";
                div().size_full().flex().items_center().justify_center().p_4().child(muted(says.into()))
            });
            return Some(panel.children(list).children(none).into_any_element());
        };
        let page = self.rail_page_view(side, room.size, &dir, files, window, cx);
        let at = div().absolute().left(room.origin.x).top(room.origin.y).w(room.size.width).h(room.size.height);
        // The files are between a city and a rail on its left.
        let beside = if side == Side::Left { review::COLUMN } else { 0. };
        let layers = self.rail_layers_view(beside + self.rail_tools_off(), room.size.height.into(), cx);
        Some(panel.child(at.child(page).children(layers)).into_any_element())
    }

    /// Every app, those running first (a dot under each, as in the Dock); its pin at its corner.
    fn side_rail_grid_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.model.side_rail_grid_frame()?;
        let mut cells: Vec<AnyElement> = (self.model.side_rail_grid().iter().enumerate())
            .map(|(at, (app, runs))| self.side_rail_grid_cell(at, app, *runs, cx).into_any_element())
            .collect();
        let none =
            cells.is_empty().then(|| div().p_3().text_sm().text_color(rgb(theme::MUTED)).child("Looking for apps…"));
        self.side_rail.bars.begin();
        // Its edge is of its padding.
        let grid = div().id("side-rail-grid").size_full().overflow_y_scroll().p(px(GRID_PAD as f32 - 1.));
        let rest = cells.split_off(self.model.side_rail_recent());
        let head = |says: &'static str| {
            let head = div().h(px(GRID_HEAD as f32)).flex_none().flex().items_center().justify_between().px(px(6.));
            head.text_size(px(11.)).text_color(rgb(theme::MUTED)).child(says)
        };
        let recent = (!cells.is_empty()).then(|| [head("Recent"), div().flex().flex_wrap().children(cells)]);
        let grid = grid.children(recent.into_iter().flatten());
        let grid = grid.child(head("All apps").child("Pin to the rail, then drag there to reorder"));
        let grid = grid.child(div().flex().flex_wrap().children(rest)).children(none);
        let fade = Fade { radius: (8., 8.), ..Fade::to(theme::RAISED) };
        let panel = div().size_full().flex().flex_col().overflow_hidden().rounded(px(9.)).border_1();
        let panel = panel.border_color(rgb(theme::BORDER_STRONG)).bg(rgb(theme::RAISED));
        Some(panel.child(self.side_rail.bars.rounded("side-rail-grid", grid, fade)).into_any_element())
    }

    /// Carried out at the next tick. The user's alone: never a client's click (a test run's).
    fn side_rail_pressed(&mut self, press: Press) {
        if self.input == Origin::User {
            self.side_rail.pressed.push(press);
            ottospace_mac::wake::post();
        }
    }

    fn side_rail_grid_cell(
        &self,
        at: usize,
        app: &Installed,
        runs: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = PathBuf::from(&app.path);
        let lit = self.side_rail.apps.iter().any(|pin| pin.path.as_ref() == Some(&path));
        // By its path: the list may be another by the click.
        let choose = |pin: bool| {
            let path = app.path.clone();
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                if let Some(at) = this.model.side_rail_grid().iter().position(|(app, _)| app.path == path) {
                    this.side_rail_choose(at, pin);
                }
            })
        };
        let group = SharedString::from(format!("grid-app-{at}"));
        let icon = match self.side_rail.icons.get(&app.path) {
            Some(Some(icon)) => img(icon.clone()).size(px(GRID_ICON)).into_any_element(),
            _ => div().size(px(GRID_ICON - 8.)).m(px(4.)).rounded(px(7.)).bg(rgb(theme::SELECTED)).into_any_element(),
        };
        // No pin to click until it is known which apps are pinned: a bundle id is matched by its path.
        let known = self.side_rail.apps.iter().all(|pin| pin.read);
        let mark = svg().path("icons/pin.svg").size(px(12.));
        let mark = mark.text_color(rgb(if lit { theme::PRIMARY } else { theme::MUTED }));
        let mark = div()
            .id("pin")
            .absolute()
            .top(px(2.))
            .right(px(2.))
            .p(px(4.))
            .rounded(px(5.))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .when(!lit, |d| d.opacity(0.35).group_hover(group.clone(), |s| s.opacity(1.)))
            .child(mark)
            .child(self.controls.mark(format!("side-rail:grid-pin-{at}")))
            .on_click(choose(true));
        let name = div().w_full().flex().justify_center().text_size(px(11.));
        let name = name.child(crate::cut_text(app.name.clone()).min_w_0());
        let dot = div().size(px(3.)).rounded_full().when(runs, |d| d.bg(rgb(theme::MUTED)));
        div()
            .id(group.clone())
            .group(group)
            .relative()
            .flex_none()
            .w(px(GRID_CELL.0 as f32))
            .h(px(GRID_CELL.1 as f32))
            .pt(px(5.))
            .px(px(3.))
            .rounded(px(7.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(icon)
            .child(dot)
            .child(name)
            .children(known.then_some(mark))
            .child(self.controls.mark(format!("side-rail:grid-{at}")))
            .on_click(choose(false))
    }

    /// The grid's app `at` opened, or its pin put on or taken off, at the next tick.
    fn side_rail_choose(&mut self, at: usize, pin: bool) {
        // As the rail's own: never a client's click.
        let Some((app, _)) = self.model.side_rail_grid().get(at).filter(|_| self.input == Origin::User) else { return };
        let path = PathBuf::from(&app.path);
        // Unpinned by what it was pinned by, its name or bundle id.
        let pinned = self.side_rail.apps.iter().find(|of| pin && of.path.as_ref() == Some(&path));
        let app = pinned.map_or_else(|| app.name.clone(), |of| of.app.clone());
        self.side_rail.chosen.push(Chosen { app, path, pin });
        ottospace_mac::wake::post();
    }

    /// The new-task box in its panel, at the top; a click on the clear room under it (its lists' room)
    /// is a click outside the box: it closes, as over the panes.
    fn side_rail_box_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model.side_rail_box() {
            return None;
        }
        // As the workspace's root: the field takes text while it has the focus.
        window.focus(&self.focus);
        let root = div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, window, cx| this.compose_key(event, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| drop(this.dispatch(Action::CloseCompose, Origin::User, window, cx))),
            );
        // Any click in it takes the keyboard back; heard here, as the box hides the root from the pointer.
        let ws = cx.weak_entity();
        let clicks = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |_: &gpui::MouseDownEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = ws.update(cx, |ws, _| ws.side_rail.take = true);
                        ottospace_mac::wake::post();
                    }
                });
            },
        );
        let margin = px(BOX_MARGIN);
        let root = root.child(clicks.absolute().size_0());
        Some(root.px(margin).pt(margin).child(self.box_page(cx)).into_any_element())
    }

    /// What a drag carries: what a drop here does.
    fn side_rail_chip(&self) -> AnyElement {
        let target = self.side_rail.held.and_then(|[x, y]| self.model.side_rail_target(x, y));
        let says = match target {
            Some(target) if target.swap => "Swap with Taloplex",
            Some(_) => "Move the rail here",
            None => "Drag to the other display",
        };
        div()
            .size_full()
            .flex()
            .items_start()
            .child(crate::ui::tooltip(says.into(), crate::ui::Tip::Drag))
            .into_any_element()
    }

    /// A ⌘ key in the box's panel: the box's own; no binding of ottospace's window runs there.
    fn side_rail_typed(&mut self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let event = gpui::KeyDownEvent { keystroke: keystroke.clone(), is_held: false, native_key_code: None };
        self.compose_key(&event, window, cx);
    }

    /// The rail's diff or a file of it was clicked: it has the keyboard, without bringing ottospace forward.
    pub(super) fn rail_take(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.model.rail_rows_came() {
            self.rail_step(Step::Rows { on: false }, window, cx);
        }
        self.rail_window_take(window, cx);
    }

    /// The code view gets the keyboard: its own window at the next tick.
    fn rail_window_take(&mut self, window: &Window, cx: &mut Context<Self>) {
        let here = self.model.code_here();
        if test_run() || here {
            self.dispatch(Action::SideRail(Act::Review(Step::Keys { on: true })), Origin::System, window, cx);
        }
        self.side_rail.diff_take = !test_run() && !here;
        ottospace_mac::wake::post();
    }

    /// Each tick: the diff's window takes the keyboard as it is clicked, and gives it back at Esc; the core is told
    /// whether it has it, however it went (another window clicked).
    fn rail_diff_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        // In ottospace's window its keys are the core's to say (`code_flip`). A pane's go with it.
        if self.model.code_here() || self.stage_keys_follow(window, cx) {
            return;
        }
        let handle = self.side_rail.panels[6].handle();
        let view = handle.and_then(|handle| handle.update(cx, |_, w, _| ns_view(w)).ok()).flatten();
        // SAFETY: GPUI's own view of a live window, on the main thread.
        let is_key = |view| unsafe { ottospace_mac::window::is_key(view) };
        let mut has = view.is_some_and(is_key);
        let gives = std::mem::take(&mut self.side_rail.diff_give);
        let open = self.model.rail_diff().is_some();
        let closed = std::mem::replace(&mut self.side_rail.diff_was, open) && !open;
        // Both wait for its window to open. A click anywhere in it from another app: for ⌘;, though no diff is open.
        let asked = view.is_some() && std::mem::take(&mut self.side_rail.diff_take);
        let clicked = view.is_some() && std::mem::take(&mut self.side_rail.code_take);
        let shown = self.model.side_rail().is_some_and(|rail| rail.code);
        self.side_rail.code_take &= shown;
        self.side_rail.diff_take &= shown;
        let takes = asked || clicked && !ottospace_front();
        // A click may have made it the key window by itself: the app before it is still in front.
        if let Some(view) = view.filter(|_| takes && (!has || self.side_rail.diff_keys.is_none())) {
            // SAFETY: as above.
            self.side_rail.diff_keys = Some(unsafe { ottospace_mac::window::take_keys(view) });
            // The grid, closing now, gives it to nobody else.
            self.side_rail.float_keys = None;
            has = true;
        }
        // Esc, or its diff gone, not opened from its files; or a click made it the key window by itself.
        if has && (gives || closed && !self.model.rail_rows_came() || !open && self.side_rail.diff_keys.is_none()) {
            return self.rail_give(view, window, cx);
        }
        // Another app has it for now: a comment half typed waits for the user to come back.
        if !has && self.model.rail_writing() && !ns_view(window).is_some_and(is_key) {
            return;
        }
        if !has {
            let from = self.side_rail.diff_keys.take().flatten().filter(|_| view.is_none());
            // Closed with it: back to the app before, if that is in front still.
            self.keys_back(None, from);
        }
        if self.model.rail_window_keys() != has {
            self.rail_keys_told(has, window, cx);
            // Its row was nobody's before.
            self.rail_row_shown();
        }
    }

    /// Each tick: the grid, or an app's menu, opened from another app has the keyboard while it is open (⌘;, Esc).
    fn rail_float_keys(&mut self, cx: &mut Context<Self>) {
        let (grid, menu) = self.model.side_rail().map_or((false, false), |rail| (rail.grid, rail.menu));
        if !(grid || menu) {
            self.side_rail.float_take = false;
            match self.side_rail.float_keys.take() {
                // The new-task box's by now, opened over it.
                _ if self.side_rail.keys.is_some() => {}
                Some((_, true)) if self.model.side_rail_code_seen() || self.model.stage().is_some() => {
                    self.side_rail.code_take = true;
                    ottospace_mac::wake::post();
                }
                Some((pid, _)) => self.keys_back(None, pid),
                None => {}
            }
            return;
        }
        let mut view =
            |at: usize| self.side_rail.panels[at].handle()?.update(cx, |_, window, _| ns_view(window)).ok().flatten();
        let Some(float) = view(if menu { 8 } else { 5 }).filter(|_| self.side_rail.float_take) else { return };
        // SAFETY: GPUI's own views of live windows, on the main thread.
        let is_key = |view| unsafe { ottospace_mac::window::is_key(view) };
        let code = view(6).is_some_and(is_key);
        self.side_rail.float_take = false;
        // ottospace's window labels it as well.
        if !ottospace_front() && !is_key(float) {
            // SAFETY: as above.
            let from = unsafe { ottospace_mac::window::take_keys(float) };
            self.side_rail.float_keys.get_or_insert((from, code));
        }
    }

    /// A key in the grid's window, or an app's menu's: a label's letter, or Esc, which closes it.
    fn rail_float_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.sneak_spent && event.is_held {
            return;
        }
        self.sneak_spent = false;
        if self.model.sneak.is_some() {
            return self.sneak_key(event, window, cx);
        }
        if event.keystroke.key == "escape" && !event.is_held {
            let menu = self.model.side_rail_menu().map(|(menu, _)| menu.app.clone());
            let of = menu.map(|app| self.side_rail.apps.iter().position(|pin| pin.app == app).map(Press::Menu));
            of.unwrap_or(Some(Press::Grid)).into_iter().for_each(|press| self.side_rail_pressed(press));
        }
    }

    /// Not the user's own step: it ends no field of ottospace's window.
    pub(crate) fn rail_keys_told(&mut self, on: bool, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::SideRail(Act::Review(Step::Keys { on })), Origin::System, window, cx);
        cx.notify();
    }

    /// The keyboard from the panel of `view` (none: closed) back to the app `pid`: under the Curtain, none is
    /// brought forward.
    pub(crate) fn keys_back(&self, view: Option<*mut std::ffi::c_void>, pid: Option<i32>) {
        let pid = pid.filter(|_| self.model.curtain.is_none());
        // SAFETY: GPUI's own view of a live window, if any, on the main thread.
        unsafe { ottospace_mac::window::give_keys(view, pid) };
    }

    /// The keyboard back to the app it was taken from; else to ottospace's window.
    fn rail_give(&mut self, view: Option<*mut std::ffi::c_void>, window: &Window, cx: &mut Context<Self>) {
        self.rail_keys_told(false, window, cx);
        let pid = self.side_rail.diff_keys.take().flatten();
        self.keys_back(view, pid);
        if pid.is_none() {
            self.side_rail_main_forward(cx);
        }
    }

    /// Who in the diff's window has the keyboard: a comment's field (true), or a view (the diff; a comment's
    /// bigger field). None: neither, so a key there reaches nothing, never ottospace's window (`key_down`).
    fn rail_field_keys(&self) -> Option<bool> {
        let writing = self.model.rail_writing();
        if writing && !self.model.editor_keys() {
            return Some(true);
        }
        self.model.keyboard_viewer().filter(|id| writing || *id == RAIL).map(|_| false)
    }

    /// A key in the diff's window; Esc with nothing to end gives the keyboard back, at the next tick: not one
    /// held since it closed a field.
    fn rail_diff_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Its display's labels, and ottospace's window's; or a menu one of them opened here.
        if (self.sneak_spent || self.row_menu_spent) && event.is_held {
            return;
        }
        (self.sneak_spent, self.row_menu_spent) = (false, false);
        if self.model.sneak.is_some() {
            return self.sneak_key(event, window, cx);
        }
        let menu = self.model.row_menu().is_some_and(|(menu, _)| crate::row_menu::on_rail(&menu.row));
        let held = event.keystroke.modifiers;
        let plain = !(held.platform || held.control || held.alt);
        if menu && plain && self.row_menu_key(&event.keystroke.key, window, cx) {
            return;
        }
        if self.rail_rows_key(&event.keystroke, event.is_held, window, cx)
            || self.rail_escape_key(&event.keystroke, event.is_held, window, cx)
        {
            return cx.stop_propagation();
        }
        let field = self.rail_field_keys();
        if field == Some(true) {
            return self.inline_key(event, window, cx);
        }
        let ends = field.is_none() || !self.model.rail_writing() && !self.model.viewer_takes("escape");
        if event.keystroke.key == "escape" && ends {
            self.side_rail.diff_give |= !event.is_held;
            return ottospace_mac::wake::post();
        }
        if field.is_some() && self.viewer_key(event, window, cx) {
            cx.stop_propagation();
        }
    }

    /// A ⌘ key there: ⌘C, ⌘↵ and the like; no binding of ottospace's window runs there.
    fn rail_diff_typed(&mut self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.stage().is_some() {
            return self.stage_typed(keystroke, cx);
        }
        if crate::sneak::is_own(keystroke) {
            return self.toggle_sneak(window, cx);
        }
        self.shortcut_leaves_sneak(keystroke, window, cx);
        // Pressed there, it closes.
        let is = |own: gpui::Keystroke| own.modifiers == keystroke.modifiers && own.key == keystroke.key;
        if [CODE_KEY, CHANGES_KEY].iter().any(|key| gpui::Keystroke::parse(key).is_ok_and(is)) {
            return self.code_key(window, cx);
        }
        let Some(field) = self.rail_field_keys() else { return };
        let alone = keystroke.modifiers == gpui::Modifiers::command();
        match keystroke.key.as_str() {
            "c" if alone && !field => drop(self.viewer_copy(cx)),
            "v" if alone && !field => {
                let text = self.clipboard.text(cx);
                self.viewer_paste(text, window, cx);
            }
            "x" if alone && !field => drop(self.viewer_cut(window, cx)),
            "a" if alone && !field => drop(self.viewer_select_all(window, cx)),
            "enter" if alone && self.comments_go(Origin::User, window, cx) => {}
            _ => {
                let event = gpui::KeyDownEvent { keystroke: keystroke.clone(), is_held: false, native_key_code: None };
                self.rail_diff_key(&event, window, cx)
            }
        }
    }

    /// `window` is the box's panel, or a moved pane's.
    pub(crate) fn side_rail_box_window(&self, window: &Window) -> bool {
        self.side_rail.panels[3].handle().is_some_and(|handle| handle == Window::window_handle(window))
            || self.stage_window(window)
    }

    /// An action sent from the box's panel, carried out in ottospace's window, which its effects are
    /// about: next, in the order they came. What it did is not known here.
    pub(crate) fn dispatch_in_main(
        &self,
        action: Action,
        origin: Origin,
        cx: &mut Context<Self>,
    ) -> Vec<ottospace_core::Effect> {
        let (main, ws) = (self.main_window, cx.entity());
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                ws.update(cx, |ws, cx| {
                    ws.dispatch(action, origin, window, cx);
                    cx.notify();
                })
            });
        });
        Vec::new()
    }

    /// A layout of `windows` was saved.
    pub(crate) fn side_rail_surge(&mut self, over: Frame, windows: &[Frame], cx: &mut Context<Self>) {
        self.side_rail.surge = Some(Surge::new(over, windows, crate::dial::colour(theme::PRIMARY)));
        self.side_rail.surges += 1;
        cx.notify();
    }

    /// `window` is the code view's, on the rail's display.
    fn side_rail_code_window(&self, window: &Window) -> bool {
        self.side_rail.panels[6].handle() == Some(Window::window_handle(window))
    }

    /// Something done in `window` asks in ottospace's: forward, if `window` is the code view's.
    pub(crate) fn side_rail_asked(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.side_rail_code_window(window) {
            self.side_rail_main_forward(cx);
        }
    }

    /// From the code backdrop, `action` opens something in ottospace's window: a file, a task.
    pub(crate) fn side_rail_opens(&self, action: &Action, window: &Window) -> bool {
        self.side_rail_code_window(window)
            && matches!(action, Action::CityOpen { .. } | Action::TaskGo { .. } | Action::SessionOpen { .. })
    }

    /// Next, after what `dispatch_in_main` sent: ottospace forward, to show what was opened.
    pub(crate) fn side_rail_main_forward(&mut self, cx: &mut Context<Self>) {
        // A click's own take of the keyboard, not yet carried out, would have it back.
        (self.side_rail.diff_take, self.side_rail.code_take) = (false, false);
        let (main, ws) = (self.main_window, cx.entity());
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| ws.update(cx, |ws, cx| ws.side_rail_to_main(window, cx)));
        });
    }

    /// ottospace's window forward, from the Dock too, with the keyboard.
    fn side_rail_to_main(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.side_rail.main_fronts += usize::from(test_run());
        if test_run() || self.model.curtain.is_some() {
            return;
        }
        if let Some(view) = ns_view(window) {
            // SAFETY: GPUI's own view, on the main thread.
            unsafe { ottospace_mac::window::unminimize(view) };
        }
        cx.activate(true);
        window.activate_window();
    }

    /// The keyboard: the box's panel takes it as it opens or is clicked, without bringing ottospace
    /// forward (as Ask's), and gives it back once the box is closed and ↵ is up. A box still open but
    /// not here (⌃G's editor, ✎, the rail gone) is ottospace's window's from then on, keyboard and all.
    fn side_rail_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        let handle = self.side_rail.panels[3].handle();
        let view = handle.and_then(|handle| handle.update(cx, |_, w, _| ns_view(w)).ok()).flatten();
        // The user went to ottospace's window: what they type there is never the box's, unseen.
        let main = ns_view(window);
        // SAFETY: GPUI's own view, on the main thread.
        let in_main = main.is_some_and(|main| unsafe { ottospace_mac::window::is_key(main) });
        let went = self.model.side_rail_box() && in_main && self.side_rail.keys.is_some() && !self.side_rail.take;
        let was = std::mem::replace(&mut self.side_rail.beside, self.model.side_rail_box());
        let left = was && !self.side_rail.beside && self.model.compose.is_some();
        if went || left {
            self.dispatch(Action::SideRail(Act::Box { beside: false }), Origin::User, window, cx);
            (self.side_rail.beside, self.side_rail.take) = (false, false);
            if self.side_rail.keys.take().is_some() && !went {
                self.side_rail_to_main(window, cx);
            }
            return;
        }
        let open = self.side_rail.beside;
        self.side_rail.take &= open;
        if let Some(view) = view.filter(|_| self.side_rail.take) {
            self.side_rail.take = false;
            // SAFETY: GPUI's own view of a live window, on the main thread.
            if !unsafe { ottospace_mac::window::is_key(view) } {
                // SAFETY: as above.
                self.side_rail.keys = Some(unsafe { ottospace_mac::window::take_keys(view) });
            }
        }
        if !open
            && !ottospace_mac::window::return_down()
            && let Some(pid) = self.side_rail.keys.take()
        {
            self.keys_back(view, pid);
        }
    }

    /// Beside the rail, `height` tall: its shadow over the app there, and the hovered cell's words.
    fn side_rail_beside(&self, height: f32) -> Option<AnyElement> {
        let (rail, share) = (self.model.side_rail()?, self.side_rail.share);
        let left = rail.side == Side::Left;
        let stop = |alpha: f32, at: f32| gpui::linear_color_stop(crate::look::veil().opacity(alpha * share), at);
        let shade = gpui::linear_gradient(if left { 90. } else { 270. }, stop(0.7, 0.), stop(0., 1.));
        let shadow = div().absolute().top_0().h_full().w(px(SHADOW)).bg(shade);
        let (apps, used) = (&self.side_rail.apps, self.side_rail.in_use.apps.len());
        let middle = |press: Press| press.middle(height, used, apps.len(), self.side_rail_scrolled());
        // An app scrolled from under the pointer, or carried, says nothing.
        let room = APPS_TOP..APPS_TOP + apps_high(height, used, apps.len());
        let still = |press: &Press| {
            let carried = self.side_rail.carry.as_ref().is_some_and(|carry| carry.moved);
            !carried && (!matches!(press, Press::App(_)) || room.contains(&middle(*press)))
        };
        let alone = rail.out && !rail.boxed && !rail.grid && !rail.menu && share == 1.;
        let tip = self.side_rail.hovered.filter(|press| alone && still(press)).map(|press| {
            let row = div().absolute().top(px(middle(press) - CELL / 2.)).h(px(CELL)).flex().items_center();
            let row = if left { row.left(px(6.)) } else { row.right(px(6.)) };
            let says = match press {
                Press::Agent(at) => self.rail_in_use_says(at),
                _ => press.says(rail.pinned, apps),
            };
            // Long words (an app's in use) wrap: the strip beside the rail is only so wide.
            row.child(crate::ui::tooltip(says, crate::ui::Tip::Hint).max_w(px(BESIDE - 12.)))
        });
        let shadow = if left { shadow.left_0() } else { shadow.right_0() };
        Some(div().relative().size_full().child(shadow).children(tip).into_any_element())
    }

    /// The rail as far out as it has slid, over its sliver.
    fn side_rail_view(&mut self, height: f32, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rail = self.model.side_rail()?;
        let calm = crate::dial::calm().then_some(Why::ReduceMotion);
        let (share, moves) = self.side_rail.slide.frame(Anim::SideRail, rail.out, calm, SLIDE_MS, window);
        self.side_rail.share = share;
        // In at last: the next tick lets clicks through.
        if std::mem::replace(&mut self.side_rail.moves, moves) && !moves {
            ottospace_mac::wake::post();
        }
        let left = rail.side == Side::Left;
        let (width, hidden) = (WIDTH as f32, (1. - share) * WIDTH as f32);
        // Taken, it says so before it moves: its grip and edge lit, the hand closed.
        let held = self.side_rail.held.is_some();
        let (lines, edge) =
            if held { (theme::PRIMARY, theme::PRIMARY) } else { (theme::SCROLL_THUMB_HELD, theme::BORDER) };
        let grip = div().w(px(18.)).h(px(4.)).border_t_1().border_b_1().border_color(rgb(lines));
        let comment = self.model.comment.is_some();
        // Alone, its code view is in ottospace's window.
        let code = if rail.alone { self.model.code_open() } else { rail.code };
        let apps = self.side_rail_apps_view(height, cx);
        // Named so, not by its path alone: `icon.svg` would be taken for a web address.
        let home = img(gpui::ImageSource::Resource(gpui::Resource::Embedded(HOME_ICON.into()))).size(px(APP_ICON));
        let line = div().flex_none().h(px(LINE)).flex().items_center();
        let line = line.child(div().w(px(24.)).h(px(1.)).bg(rgb(theme::BORDER)));
        let column = div()
            .id("side-rail")
            .absolute()
            .top_0()
            .left(px(if left { -hidden } else { hidden }))
            .w(px(width))
            .h_full()
            .py(px(PAD))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(GAP))
            .bg(rgb(theme::BACKGROUND))
            .border_color(rgb(edge))
            .map(|d| if left { d.border_r_1() } else { d.border_l_1() })
            .map(|d| if held { d.cursor_grabbing() } else { d.when(!rail.alone, |d| d.cursor_grab()) })
            // Held anywhere but on a button, it is dragged: the tick follows the pointer.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| {
                    // No other display to take it to.
                    if rail.alone {
                        return;
                    }
                    let at = wheel::pointer();
                    (this.side_rail.released, this.side_rail.dragged) = (None, false);
                    this.side_rail.from = [at.x, at.y];
                    this.side_rail.held = (!test_run()).then_some([at.x, at.y]);
                    ottospace_mac::wake::post();
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.side_rail_let_go()))
            .child(div().h(px(GRIP)).flex_none().flex().items_center().children((!rail.alone).then_some(grip)))
            .child(self.side_rail_cell("home".into(), home.into_any_element(), false, Press::Home, cx))
            .child(self.side_rail_button("code", "icons/city.svg", code, Press::Code, cx))
            .children(apps)
            .child(self.side_rail_button("grid", "icons/apps.svg", rail.grid, Press::Grid, cx))
            .child(line)
            .child(self.side_rail_button("comment", "icons/comment.svg", comment, Press::Comment, cx))
            .child(self.side_rail_button("new-task", "icons/plus.svg", rail.boxed, Press::NewTask, cx))
            .child(div().flex_1())
            .children(self.rail_in_use_view(cx))
            .map(|d| match rail.alone {
                // Its room stays: the apps in use are over it.
                true => d.child(div().flex_none().size(px(CELL))),
                false => d.child(self.side_rail_button("pin", "icons/pin.svg", rail.pinned, Press::Pin, cx)),
            });
        let sliver = div().absolute().top_0().h_full().w(px(SLIVER as f32)).bg(rgb(theme::BORDER_STRONG));
        let sliver = if left { sliver.left_0() } else { sliver.right_0() };
        let view = div().relative().size_full().overflow_hidden().child(sliver.opacity(0.8 * (1. - share)));
        // Out of sight it takes no click.
        Some(view.when(share > 0., |view| view.child(column)).into_any_element())
    }

    /// How far down the pinned apps are scrolled.
    fn side_rail_scrolled(&self) -> f32 {
        -f32::from(self.side_rail.apps_scroll.offset().y)
    }

    /// The place in the list of the app carried, and the one it is over; none before it has moved.
    fn side_rail_carried(&self, carry: &Carry) -> Option<(usize, usize)> {
        let apps = &self.side_rail.apps;
        let from = apps.iter().position(|pin| pin.app == carry.app).filter(|_| carry.moved)?;
        // Past the icons shown it is at the last of them: never at a place out of sight.
        let room = self.side_rail.apps_scroll.bounds();
        let (top, high) = (f32::from(room.top()), f32::from(room.size.height));
        let down = (carry.y - top).clamp(0., (high - 1.).max(0.)) + self.side_rail_scrolled();
        Some((from, ((down / STEP) as usize).min(apps.len() - 1)))
    }

    /// A carry whose release never comes (⌃ held, the rail gone in, no app left) ends: else the rail would
    /// wait on it for good. A tick later than the button is seen up: its release may be on its way.
    fn side_rail_carry_lost(&mut self) {
        let shown = self.model.side_rail().is_some_and(|rail| rail.out) && !self.side_rail.apps.is_empty();
        let up = !test_run() && !input::left_button_down();
        self.side_rail.carry.take_if(|_| !shown);
        if let Some(carry) = &mut self.side_rail.carry {
            carry.dropped |= up && carry.up;
            carry.up = up;
        }
    }

    /// An app carried near an end of a longer list scrolls it.
    fn side_rail_carry_scrolls(&self, cx: &mut Context<Self>) {
        let handle = &self.side_rail.apps_scroll;
        if let Some(carry) = self.side_rail.carry.as_ref().filter(|carry| carry.moved && !carry.dropped) {
            let (room, now) = (handle.bounds(), handle.offset().y);
            let by = if carry.y < f32::from(room.top()) + NEAR {
                SCROLL
            } else if carry.y > f32::from(room.bottom()) - NEAR {
                -SCROLL
            } else {
                0.
            };
            let to = (now + px(by)).clamp(-handle.max_offset().height, px(0.));
            if to != now {
                handle.set_offset(point(px(0.), to));
                cx.notify();
            }
        }
    }

    /// The pinned apps, top first: more than there is room for scroll. The one carried is drawn where it
    /// would go, the others making room.
    fn side_rail_apps_view(&mut self, height: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.side_rail.apps_bars.begin();
        let count = self.side_rail.apps.len();
        if count == 0 {
            return None;
        }
        let handle = self.side_rail.apps_scroll.clone();
        let carried = self.side_rail.carry.as_ref().and_then(|carry| self.side_rail_carried(carry));
        let mut cells: Vec<AnyElement> = (self.side_rail.apps.iter().enumerate())
            .map(|(at, app)| {
                let lit = carried.is_some_and(|(from, _)| from == at);
                self.side_rail_app(at, app, lit, cx).into_any_element()
            })
            .collect();
        if let Some((from, to)) = carried {
            let cell = cells.remove(from);
            cells.insert(to, cell);
        }
        let list = div().id("side-rail-apps").size_full().flex().flex_col().items_center().gap(px(GAP));
        let list = list.overflow_y_scroll().track_scroll(&handle).children(cells);
        // The words beside the rail are in another panel: a scroll moves them too.
        let list = list.on_scroll_wheel(|_, _, _| ottospace_mac::wake::post());
        let list = self.side_rail.apps_bars.tracked("side-rail-apps", list, &handle, theme::BACKGROUND);
        let room = div()
            .flex_none()
            .w_full()
            .h(px(apps_high(height, self.side_rail.in_use.apps.len(), count)))
            .flex()
            .flex_col();
        Some(room.child(list).child(self.side_rail_carries(cx)).into_any_element())
    }

    /// Hears the pointer wherever it goes while an app is held, past the rail's edge too.
    fn side_rail_carries(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (moves, ups) = (cx.weak_entity(), cx.weak_entity());
        let listen = move |_: Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut App| {
            window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    let _ = moves.update(cx, |this, _| {
                        // The user's alone, as the press: never a client's move or release.
                        let user = this.input == Origin::User;
                        if let Some(carry) = this.side_rail.carry.as_mut().filter(|carry| user && !carry.dropped) {
                            // Let go where no release was seen.
                            carry.dropped = e.pressed_button != Some(MouseButton::Left);
                            carry.y = f32::from(e.position.y);
                            carry.moved |= f64::from((carry.y - carry.from).abs()) >= DRAG;
                            window.refresh();
                        }
                    });
                }
            });
            window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                if phase == gpui::DispatchPhase::Capture && e.button == MouseButton::Left {
                    let _ = ups.update(cx, |this, _| {
                        let user = this.input == Origin::User;
                        if let Some(carry) = this.side_rail.carry.as_mut().filter(|_| user) {
                            (carry.y, carry.dropped) = (f32::from(e.position.y), true);
                            ottospace_mac::wake::post();
                        }
                    });
                }
            });
        };
        gpui::canvas(|_, _, _| {}, listen).absolute().size_0()
    }

    fn side_rail_let_go(&mut self) {
        if self.side_rail.held.is_some() {
            let at = wheel::pointer();
            self.side_rail.released = Some([at.x, at.y]);
            ottospace_mac::wake::post();
        }
    }

    fn side_rail_button(
        &self,
        id: &'static str,
        icon: &'static str,
        lit: bool,
        press: Press,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let color = if lit { theme::TEXT } else { theme::MUTED };
        let icon = svg().path(icon).size(px(theme::ICON)).text_color(rgb(color));
        let icon = icon.group_hover(id, |s| s.text_color(rgb(theme::TEXT)));
        self.side_rail_cell(id.into(), icon.into_any_element(), lit, press, cx)
    }

    /// Its own icon, else its first letter; dim if it is not on this Mac.
    fn side_rail_app(
        &self,
        at: usize,
        app: &Pinned,
        carried: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let icon = app.tile(&app.name());
        let named = app.app.clone();
        self.side_rail_cell(format!("app-{at}").into(), icon, carried, Press::App(at), cx).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| {
                // The user's alone, as a press.
                let (app, y) = (named.clone(), f32::from(e.position.y));
                let carry = Carry { app, from: y, y, moved: false, dropped: false, up: false };
                this.side_rail.carry = (this.input == Origin::User).then_some(carry);
            }),
        )
    }

    /// Its words are in the strip beside the rail: a tooltip would be cut at the panel's edge.
    fn side_rail_cell(
        &self,
        id: SharedString,
        icon: AnyElement,
        lit: bool,
        press: Press,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let fill = if lit { theme::SELECTED } else { theme::RAISED };
        div()
            .id(id.clone())
            .group(id.clone())
            .relative()
            .flex_none()
            .size(px(CELL))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(lit, |d| d.bg(rgb(fill)))
            .hover(|s| s.bg(rgb(fill)))
            .child(icon)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                let hovered = &mut this.side_rail.hovered;
                // The next cell's enter may come before this one's leave.
                if *over || *hovered == Some(press) {
                    *hovered = over.then_some(press);
                    cx.notify();
                    ottospace_mac::wake::post();
                }
            }))
            .child(self.controls.mark(format!("side-rail:{id}")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, _| {
                // Carried, and back where it was: no click.
                if !this.side_rail.carry.as_ref().is_some_and(|carry| carry.moved) {
                    this.side_rail_pressed(press);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, _| {
                    if let Press::App(at) = press {
                        this.side_rail_pressed(Press::Menu(at));
                    }
                }),
            )
    }

    /// `Effect::MoveMain`: ottospace's window to `to`. Outside this update, as `fill_display`, and after
    /// its own if it just ended the fill.
    pub(crate) fn move_main(&mut self, to: Frame, window: &Window, cx: &mut Context<Self>) {
        if test_run() {
            self.side_rail.main_moves += 1;
            return;
        }
        let Some(view) = ns_view(window).map(|view| view as usize) else { return };
        cx.spawn(async move |this, cx| {
            // SAFETY: the window's own view, alive while its workspace is; the main thread.
            unsafe { ottospace_mac::window::set_frame(view as *mut std::ffi::c_void, to) };
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Test runs only: a drop at a point, ottospace filling its made-up display's area.
    pub(crate) fn side_rail_dropped(&mut self, [x, y]: [f64; 2], window: &Window, cx: &mut Context<Self>) {
        let main = self.model.main_display().map(|at| self.model.displays()[at].usable());
        if let Some(main) = main {
            self.dispatch(Action::SideRail(Act::Drop { x, y, window: main }), Origin::User, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn found(app: &str) -> Pinned {
        Pinned { path: Some(format!("/Apps/{app}.app").into()), read: true, ..Pinned::unread(app) }
    }

    /// Asks until the read is done, as the tick does.
    fn taken(read: &mut PinRead, named: &[String]) -> Option<Vec<Pinned>> {
        for _ in 0..500 {
            let apps = read.take(named);
            if apps.is_some() || read.0.is_none() {
                return apps;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never read")
    }

    #[test]
    fn a_numbered_control_moved_only_if_its_own_place_holds_another() {
        let rows = |files: &[&str], stack: &[&str]| -> Rows {
            let all = |rows: &[&str]| rows.iter().map(|row| row.to_string()).collect();
            vec![("file", all(files)), ("app", all(&["Slack"])), ("stack", all(stack))]
        };
        let was = rows(&["a.rs", "c.rs"], &["1", "2"]);
        let now = rows(&["a.rs", "b.rs", "c.rs"], &["2"]);
        let moved = |id: &str| row_moved(&format!("side-rail:{id}"), &was, &now);
        assert!(moved("file-1") && moved("done-1") && moved("stack:pr:0"));
        assert!(!moved("file-0") && !moved("app-0") && !moved("grid") && !moved("tree"));
        assert!(!row_moved("tab:1", &was, &now));
    }

    #[test]
    fn apps_take_the_room_the_buttons_leave_and_scroll_under_it() {
        let middle = |press: Press, height, apps, scrolled| press.middle(height, 0, apps, scrolled);
        // Room for all: each right under the one before.
        assert_eq!(middle(Press::Grid, 1000., 4, 0.) - middle(Press::App(3), 1000., 4, 0.), STEP);
        assert_eq!(middle(Press::Grid, 1000., 0, 0.) - middle(Press::Code, 1000., 0, 0.), STEP);
        // Too many: the last button stays above the rail's own pin, and the last app is reached by a scroll.
        let (new, pin) = (middle(Press::NewTask, 600., 40, 0.), middle(Press::Pin, 600., 40, 0.));
        assert!(pin - new >= STEP, "{new} {pin}");
        let most = 40. * STEP - GAP - apps_high(600., 0, 40);
        assert!(middle(Press::App(39), 600., 40, most) < middle(Press::Grid, 600., 40, most));
        // The apps agents use are at its foot, over the pin, and the buttons still clear them.
        let foot = |press: Press| press.middle(600., 2, 40, 0.);
        assert_eq!(foot(Press::Pin) - foot(Press::Agent(0)), STEP);
        assert!(foot(Press::Agent(1)) - foot(Press::NewTask) >= STEP);
    }

    /// Its size is set in the file's own words: changed there, the icon would be drawn at 1024 points.
    #[test]
    fn taloplexs_icon_is_built_in_at_a_buttons_size() {
        let icon = gpui::AssetSource::load(&crate::Assets, HOME_ICON).unwrap().unwrap();
        assert!(std::str::from_utf8(&icon).unwrap().contains(r#"width="30" height="30" viewBox="0 0 1024 1024""#));
    }

    #[test]
    fn a_slow_icon_read_holds_no_caller() {
        // The read ends only when told to: a caller that waited for it would never get here.
        let (go, held) = channel::<()>();
        let (mut read, pins) = (PinRead::default(), names(&["Mail"]));
        read.start(pins.clone(), move |app| {
            held.recv().ok();
            found(app)
        });
        assert!(read.take(&pins).is_none(), "not read yet");
        go.send(()).unwrap();
        let apps = taken(&mut read, &pins).expect("read");
        assert_eq!(apps[0].path.as_deref(), Some(Path::new("/Apps/Mail.app")));
    }

    #[test]
    fn a_late_read_of_old_pins_is_dropped() {
        let (mut read, old, new) = (PinRead::default(), names(&["Mail"]), names(&["Notes"]));
        // The pins changed with no new read (the rail is in).
        read.start(old.clone(), found);
        assert!(taken(&mut read, &new).is_none());
        // And with one: the old one, done last, reaches nobody.
        let (go, held) = channel::<()>();
        read.start(old, move |app| {
            held.recv().ok();
            found(app)
        });
        read.start(new.clone(), found);
        go.send(()).unwrap();
        assert_eq!(taken(&mut read, &new).expect("read")[0].app, "Notes");
    }

    #[test]
    fn until_read_a_found_app_keeps_its_place_and_a_missing_one_is_not_said_missing() {
        let missing = Pinned { read: true, ..Pinned::unread("Gone") };
        assert!(missing.says().contains("not found"));
        let apps = until_read(&[found("Mail"), missing], &names(&["Gone", "New", "Mail"]));
        assert_eq!(apps.iter().map(|app| app.read).collect::<Vec<_>>(), [false, false, true]);
        assert_eq!((apps[0].says().as_ref(), apps[2].app.as_str()), ("Gone", "Mail"));
    }

    #[test]
    fn a_press_that_waited_unpins_nothing_and_opens_no_menu_with_the_rail_in() {
        let apps = [found("Mail"), Pinned { read: true, ..Pinned::unread("Gone") }];
        assert!(still_meant(Press::App(0), &apps, false), "clicked, then the pointer left");
        assert!(!still_meant(Press::App(1), &apps, true));
        assert!(still_meant(Press::Menu(0), &apps, true));
        assert!(!still_meant(Press::Menu(0), &apps, false));
    }
}
