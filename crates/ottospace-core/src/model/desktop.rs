//! Desktop tools (`desktop_tools` flag): the desktop's windows as the shell read them, what each
//! app grants agents (Off, See, Act), the arrange switch, and placing, tiling and undoing.
//! Design: `docs/ai/desktop-tools.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Action, Effect, Model, Origin};
use crate::agent_mode::Level;
use crate::ax::Frame;

/// Why a client may not say what the desktop's windows are.
pub const SHELLS_ALONE: &str = "only ottospace reads the desktop's windows";
/// Why anyone but the user may not grant an app.
pub const USERS_ALONE: &str = "only the user grants an app";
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

/// How many arrangements Undo goes back over.
const UNDO_DEPTH: usize = 20;
/// How many reads of the windows an opened app's placement waits for its new window: an app
/// already open may make none.
const PENDING_READS: u8 = 20;

/// A window on the desktop, as the shell read it. Its title is the user's data: never in the state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
}

/// Where on a display a window goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Left,
    Right,
    Full,
}

/// A window to `frame`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub window: u32,
    pub pid: i32,
    pub frame: Frame,
}

/// The desktop as the core knows it.
#[derive(Clone, Debug)]
pub struct Desktop {
    pub(crate) windows: Vec<Window>,
    /// Each app's level, by `Window::app`. An app not here is Off.
    pub(crate) grants: BTreeMap<String, Level>,
    /// Agents may arrange (`desktop_arrange`).
    pub(crate) arrange: bool,
    /// Each arrangement's windows as they were, the last at the end.
    undo: Vec<Undone>,
    /// Apps opened to go in a region: each one's first new window goes there.
    pending: Vec<Pending>,
}

/// An arrangement's windows as they were, and whether the user made it.
#[derive(Clone, Debug)]
struct Undone {
    by_user: bool,
    moves: Vec<Move>,
}

#[derive(Clone, Debug)]
struct Pending {
    app: String,
    region: Region,
    /// The app's windows when it was asked for: a new one is not among them.
    seen: Vec<u32>,
    by_user: bool,
    /// Reads of the windows since.
    reads: u8,
}

impl Default for Desktop {
    fn default() -> Self {
        Desktop { windows: Vec::new(), grants: BTreeMap::new(), arrange: true, undo: Vec::new(), pending: Vec::new() }
    }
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

impl Model {
    /// The desktop's windows, the grants and the switch.
    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// The level `app` grants agents: Off until the user grants it.
    pub fn desktop_level(&self, app: &str) -> Level {
        self.desktop.grants.get(app).copied().unwrap_or(Level::Off)
    }

    /// Why `origin` may not send `action`, a desktop one. The user's own may always.
    pub(super) fn desktop_refusal(&self, action: &Action, origin: Origin) -> Option<&'static str> {
        let moved: Vec<u32> = match action {
            Action::DesktopWindows { .. } => {
                return (origin == Origin::Socket).then_some(SHELLS_ALONE);
            }
            Action::DesktopGrant { .. } => return (origin != Origin::User).then_some(USERS_ALONE),
            Action::WindowPlace { window, .. } => vec![*window],
            Action::WindowTile { windows, .. } => windows.clone(),
            // What an undo would move back.
            Action::LayoutUndo => {
                self.desktop.undo.last().map(|u| u.moves.iter().map(|m| m.window).collect()).unwrap_or_default()
            }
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
        let window = |id: &u32| self.desktop.windows.iter().find(|w| w.id == *id);
        if !undo && moved.iter().any(|id| window(id).is_none()) {
            return Some(NO_WINDOW);
        }
        if !self.desktop.arrange {
            return Some(ARRANGE_OFF);
        }
        if undo && self.desktop.undo.last().is_some_and(|u| u.by_user) {
            return Some(USERS_UNDO);
        }
        moved.iter().filter_map(window).any(|w| w.front).then_some(FRONTMOST)
    }

    /// Carries out a desktop action of `origin`, once `desktop_refusal` let it.
    pub(super) fn desktop_act(&mut self, action: Action, origin: Origin, effects: &mut Vec<Effect>) {
        let by_user = origin == Origin::User;
        match action {
            Action::DesktopWindows { windows } => {
                self.desktop.windows = windows;
                self.place_pending(effects);
            }
            Action::DesktopGrant { app, level } => {
                if level == Level::Off {
                    self.desktop.grants.remove(&app);
                } else {
                    self.desktop.grants.insert(app, level);
                }
            }
            Action::WindowPlace { window, display, region } => {
                if let Some(at) = self.display_of(window, display) {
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
                if let Some(region) = region {
                    let seen = self.desktop.windows.iter().filter(|w| names(w, &app)).map(|w| w.id).collect();
                    self.desktop.pending.retain(|p| !p.app.eq_ignore_ascii_case(&app));
                    self.desktop.pending.push(Pending { app: app.clone(), region, seen, by_user, reads: 0 });
                }
                effects.push(Effect::OpenApp { app });
            }
            Action::LayoutUndo => {
                let Some(back) = self.desktop.undo.pop() else { return };
                // Only a window still there, of the same process: an id may be another's by now.
                let there = |m: &Move| self.desktop.windows.iter().any(|w| w.id == m.window && w.pid == m.pid);
                let back: Vec<Move> = back.moves.into_iter().filter(there).collect();
                self.desktop_moved(&back);
                if !back.is_empty() {
                    effects.push(Effect::MoveWindows { moves: back });
                }
            }
            _ => {}
        }
    }

    /// The frame of the display a window goes to: `display`, else the one under the window's
    /// middle, else the main window's, else the first.
    fn display_of(&self, window: u32, display: Option<usize>) -> Option<Frame> {
        if let Some(at) = display {
            return self.displays.get(at).map(|d| d.frame);
        }
        let frame = self.desktop.windows.iter().find(|w| w.id == window)?.frame;
        let (x, y) = (frame.x + frame.w / 2., frame.y + frame.h / 2.);
        let under = self.displays.iter().find(|d| {
            let f = d.frame;
            (f.x..f.x + f.w).contains(&x) && (f.y..f.y + f.h).contains(&y)
        });
        under.or_else(|| self.main_display().map(|at| &self.displays[at])).or(self.displays.first()).map(|d| d.frame)
    }

    /// Moves each window to its frame, keeping where they were for Undo.
    fn arrange(&mut self, to: Vec<(u32, Frame)>, by_user: bool, effects: &mut Vec<Effect>) {
        let mut before = Vec::new();
        let mut moves = Vec::new();
        for (id, frame) in to {
            let Some(w) = self.desktop.windows.iter().find(|w| w.id == id) else { continue };
            if w.frame != frame {
                before.push(Move { window: id, pid: w.pid, frame: w.frame });
                moves.push(Move { window: id, pid: w.pid, frame });
            }
        }
        if moves.is_empty() {
            return;
        }
        self.desktop.undo.push(Undone { by_user, moves: before });
        if self.desktop.undo.len() > UNDO_DEPTH {
            self.desktop.undo.remove(0);
        }
        self.desktop_moved(&moves);
        effects.push(Effect::MoveWindows { moves });
    }

    /// The windows where they were sent, until the shell reads them again.
    fn desktop_moved(&mut self, moves: &[Move]) {
        for m in moves {
            if let Some(w) = self.desktop.windows.iter_mut().find(|w| w.id == m.window) {
                w.frame = m.frame;
            }
        }
    }

    /// Each app opened for a region: its first new window goes there, then it is done; with none
    /// after `PENDING_READS` reads, it is given up. An agent's is held to the rules again: not
    /// with arrange off, nor the window the user went to.
    fn place_pending(&mut self, effects: &mut Vec<Effect>) {
        for mut pending in std::mem::take(&mut self.desktop.pending) {
            let new = self.desktop.windows.iter().find(|w| names(w, &pending.app) && !pending.seen.contains(&w.id));
            let Some((id, front)) = new.map(|w| (w.id, w.front)) else {
                pending.reads += 1;
                if pending.reads < PENDING_READS {
                    self.desktop.pending.push(pending);
                }
                continue;
            };
            let allowed = pending.by_user || (self.desktop.arrange && !front);
            if let Some(at) = self.display_of(id, None).filter(|_| allowed) {
                self.arrange(vec![(id, region_frame(at, pending.region))], pending.by_user, effects);
            }
        }
    }

    /// The flag went off: no placement waits to come back with it.
    pub(super) fn desktop_off(&mut self) {
        self.desktop.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{Feature, Features};
    use crate::model::displays::Display;

    fn window(id: u32, name: &str, x: f64, front: bool) -> Window {
        let app = format!("com.example.{}", name.to_lowercase());
        let frame = Frame::new(x, 100., 600., 400.);
        Window { id, pid: id as i32 * 10, app, name: name.into(), frame, title: format!("{name} window"), front }
    }

    /// Two displays side by side, and a Slack and a Zoom window on the first; Zoom in front.
    fn model() -> Model {
        let mut m = Model::default();
        let display = |uid: &str, x| Display { uid: uid.into(), frame: Frame::new(x, 0., 1600., 1000.), scale: 2. };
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
        assert_eq!(effects, [Effect::MoveWindows { moves: vec![Move { window: 1, pid: 10, frame: to }] }]);
        assert_eq!(frame(&m, 1), to);
        let effects = m.update(Action::LayoutUndo.sent_by(Origin::Socket));
        assert_eq!(effects, [Effect::MoveWindows { moves: vec![Move { window: 1, pid: 10, frame: was }] }]);
        assert_eq!(m.update(Action::LayoutUndo.sent_by(Origin::Socket)), []);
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
        assert_eq!(effects, [Effect::MoveWindows { moves }]);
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
        assert_eq!(m.update(open.sent_by(Origin::Socket)), [Effect::OpenApp { app: "slack".into() }]);
        // The window it had already stays; the new one goes right, once.
        let mut windows = m.desktop().windows.clone();
        windows.push(window(5, "Slack", 300., false));
        let effects = m.update(Action::DesktopWindows { windows: windows.clone() }.sent_by(Origin::System));
        let to = Frame::new(800., 0., 800., 1000.);
        assert_eq!(effects, [Effect::MoveWindows { moves: vec![Move { window: 5, pid: 50, frame: to }] }]);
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
    fn the_flag_off_refuses_every_desktop_action() {
        let mut m = model();
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::DesktopTools, false) }
                .sent_by(Origin::System),
        );
        let place = Action::WindowPlace { window: 1, display: None, region: Region::Left };
        assert_eq!(m.disabled(&place), Some(Feature::DesktopTools));
        assert_eq!(m.update(place.sent_by(Origin::User)), []);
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
        let windows = vec![window(1, "Slack", 800., true), window(2, "Zoom", 700., false)];
        m.update(Action::DesktopWindows { windows }.sent_by(Origin::System));
        assert_eq!(m.refusal(&Action::LayoutUndo, Origin::Socket), Some(FRONTMOST));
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
