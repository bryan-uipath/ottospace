//! The side rail (`side_rail` flag): a thin rail of ottospace's on a display its main window is
//! not on, always at the edge far from that window. A sliver at rest; the pointer resting at the
//! edge brings it out. ottospace and the rail never share a display: one put on the other's
//! swaps them. The rules; the shell draws it and reads the pointer. Design: `docs/ai/side-rail/plan.md`.

use serde::{Deserialize, Serialize};

use super::displays::Display;
use super::{Action, Effect, Kind, Model, Origin};
use crate::ax::Frame;
use crate::features::Feature;

/// Why anyone but the user may not pin or move the rail.
pub const USERS_ALONE: &str = "only the user pins or moves the side rail";
/// Why anyone but the shell may not say where the pointer is.
pub const SHELLS_ALONE: &str = "only ottospace reads the pointer";

/// The rail's width, and the sliver's at rest, in points.
pub const WIDTH: f64 = 52.;
pub const SLIVER: f64 = 5.;
/// The pointer this near the edge is at it. The far edge stops the pointer: it need not be wide.
const EDGE: f64 = 2.;
/// The most apps with an icon of their own on it.
pub const APPS: usize = 4;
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
    /// Where the pointer is (global, top left origin), at `now` ms of the shell's clock. System's.
    Pointer { x: f64, y: f64, now: u64 },
    /// Kept out, or let go. The user's.
    Pin,
    /// The open new-task box is drawn on the rail's display, where it was asked for, or back in ottospace's
    /// window. The user's.
    Box { beside: bool },
    /// A pinned app's icon: `app` as `rail_apps` names it, opened if it is not, brought to the front, its
    /// front window filling the rail's display. `bundle`: its id, as installed (`Visual Studio Code` runs as
    /// `Code`). The user's.
    App { app: String, bundle: Option<String> },
    /// The rail dropped at a point, ottospace's main window being at `window`. The user's.
    Drop { x: f64, y: f64, window: Frame },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideRail {
    /// Its display's uid; none with one display.
    display: Option<String>,
    side: Side,
    out: bool,
    pinned: bool,
    /// The open new-task box is beside it (`compose_reset` ends it).
    pub(super) boxed: bool,
    /// Since when the pointer is at the edge (in), or off the rail (out).
    since: Option<u64>,
    /// The displays as last read with their bars shown: while ottospace fills its own, macOS says no
    /// display has any (`docs/ai/fill-display.md`).
    areas: Vec<Display>,
    /// The pinned apps, by name or bundle id (`rail_apps`).
    apps: Vec<String>,
}

/// The rail as the shell draws it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Shown {
    /// Its display, as `displays` numbers them.
    pub display: usize,
    pub side: Side,
    pub out: bool,
    pub pinned: bool,
    /// The new-task box is drawn on its display: it stays out.
    pub boxed: bool,
    /// Where it is while out.
    pub frame: Frame,
}

impl Shown {
    /// It comes and goes with the pointer.
    fn follows(&self) -> bool {
        !self.pinned && !self.boxed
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
    /// The settings' `rail_apps`: the first `APPS`, each once, none that is no app's name.
    pub(super) fn pin_apps(&mut self, named: &[String]) {
        let mut apps: Vec<String> = Vec::new();
        for app in named.iter().map(|app| app.trim()).filter(|app| super::desktop::app_named(app)) {
            if apps.len() < APPS && !apps.iter().any(|a| a.eq_ignore_ascii_case(app)) {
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

    /// Where an app fills the rail's display: beside the rail while that is pinned.
    pub(super) fn side_rail_fill(&self) -> Option<Frame> {
        let rail = self.side_rail()?;
        let area = self.side_rail_area(rail.display);
        let inset = if rail.pinned { WIDTH } else { 0. };
        let x = area.x + if rail.side == Side::Left { inset } else { 0. };
        Some(Frame { x, w: area.w - inset, ..area })
    }

    fn side_rail_display(&self) -> Option<usize> {
        let uid = self.side_rail.display.as_ref()?;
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
    }

    /// The rail, while its flag is on and a display is free for it. None under the Curtain.
    pub fn side_rail(&self) -> Option<Shown> {
        if !self.features.on(Feature::SideRail) || self.curtain.is_some() {
            return None;
        }
        let display = self.side_rail_display()?;
        let SideRail { side, pinned, .. } = self.side_rail;
        let boxed = self.side_rail.boxed && self.compose_modal() && !self.edits_compose();
        let out = self.side_rail.out || boxed;
        let area = self.side_rail_area(display);
        let x = match side {
            Side::Left => area.x,
            Side::Right => area.x + area.w - WIDTH,
        };
        Some(Shown { display, side, out, pinned, boxed, frame: Frame { x, w: WIDTH, ..area } })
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
            rail.follows() && (self.side_rail.since.is_some() || self.side_rail_at(rail, x, y) != rail.out)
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
        self.side_rail_zone(rail).contains(x, y)
    }

    /// Where the rail goes if dropped at a point; none on its own display, or off them all.
    pub fn side_rail_target(&self, x: f64, y: f64) -> Option<Target> {
        let rail = self.side_rail()?.display;
        let at = self.displays.iter().position(|d| d.frame.contains(x, y)).filter(|at| *at != rail)?;
        Some(Target { display: at, frame: self.side_rail_area(at), swap: self.main_display() == Some(at) })
    }

    pub(super) fn side_rail_refusal(&self, act: &Act, origin: Origin) -> Option<&'static str> {
        match act {
            Act::Pointer { .. } => (origin != Origin::System).then_some(SHELLS_ALONE),
            Act::Pin | Act::Box { .. } | Act::App { .. } | Act::Drop { .. } => {
                (origin != Origin::User).then_some(USERS_ALONE)
            }
        }
    }

    pub(super) fn side_rail_act(&mut self, act: Act, effects: &mut Vec<Effect>) {
        match act {
            Act::Pointer { x, y, now } => {
                let Some(rail) = self.side_rail().filter(Shown::follows) else { return };
                // At its edge while in, or off it while out: the wait runs. Else none does.
                if self.side_rail_at(rail, x, y) == rail.out {
                    self.side_rail.since = None;
                    return;
                }
                let since = *self.side_rail.since.get_or_insert(now);
                if now.saturating_sub(since) >= if rail.out { LEAVE_MS } else { DWELL_MS } {
                    (self.side_rail.out, self.side_rail.since) = (!rail.out, None);
                }
            }
            Act::Pin => {
                if self.side_rail().is_some() {
                    let pinned = !self.side_rail.pinned;
                    self.side_rail.pinned = pinned;
                    (self.side_rail.out, self.side_rail.since) = (true, None);
                }
            }
            Act::App { app, bundle } => {
                // Unpinned since it was drawn: nothing.
                if self.side_rail().is_some() && self.side_rail.apps.contains(&app) {
                    self.app_to_rail(app, bundle, effects);
                }
            }
            Act::Box { beside: false } => self.side_rail.boxed = false,
            Act::Box { beside: true } => {
                if self.side_rail().is_some() && self.compose_modal() {
                    (self.side_rail.boxed, self.side_rail.out, self.side_rail.since) = (true, true, None);
                }
            }
            Act::Drop { x, y, window } => {
                let (Some(target), Some(rail)) = (self.side_rail_target(x, y), self.side_rail()) else { return };
                if !target.swap {
                    self.side_rail.display = Some(self.displays[target.display].uid.clone());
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
                let SideRail { pinned, ref mut areas, ref mut apps, .. } = self.side_rail;
                let (areas, apps) = (std::mem::take(areas), std::mem::take(apps));
                self.side_rail = SideRail { pinned, areas, apps, ..SideRail::default() };
            }
            return;
        };
        let free = |uid: &str| uid != main && self.displays.iter().any(|d| d.uid == uid);
        let kept = self.side_rail.display.as_deref().filter(|uid| free(uid));
        let left = kept.or(was.filter(|uid| free(uid)));
        let any = || self.displays.iter().map(|d| d.uid.as_str()).find(|uid| *uid != main);
        let to = left.or_else(any).map(str::to_string);
        if to != self.side_rail.display {
            self.side_rail.out = self.side_rail.pinned && to.is_some();
            (self.side_rail.display, self.side_rail.since) = (to, None);
        }
        self.side_rail_side();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        m.update(Action::SideRail(Act::Pointer { x, y: 500., now }).sent_by(Origin::System));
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
        crate::model::desktop::Window { id, pid: 7, app, name: name.into(), frame, title: String::new(), front: false }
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
        assert_eq!(user(&mut m, app("Mail")), []);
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
        assert_eq!(why(Act::Pointer { x: 0., y: 0., now: 0 }, Origin::Socket), Some(SHELLS_ALONE));
        let off = crate::features::Features::default();
        let mut m = m;
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.side_rail(), None);
    }
}
