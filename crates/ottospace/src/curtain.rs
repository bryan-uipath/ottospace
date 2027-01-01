//! The Curtain, drawn (`docs/ai/curtain/proposals.md`): ottospace's window covered
//! while the person is away. Their keys and clicks open its prompt and ask macOS for Touch ID or
//! the password; the answer, the system's, lifts it. A test run asks macOS nothing: it counts the
//! asks (`counts.auth_asks`) and answers with `auth_answer`. Over the screens, a window of its own
//! on each display (`float_panel`, raised by `ottospace_mac::window::curtain_panel`), what is
//! behind blurred under 75% black; a test run opens none (but with `OTTOSPACE_CURTAIN_COVERS`) and draws it inside its window.
//! While it is up, ⌘Tab, the Dock and the menu bar are kept away (presentation options), and
//! ottospace is brought back when another app comes forward; a test run sets none and brings
//! nothing forward: the state's `curtain_guard` and `counts.curtain_fronts` say what it would.
//! Its face (`rules::face`): where it is at a moment is the core's; this draws it on the prompt's
//! display and asks for a frame only when the core says (`face::wake`), on a timer, at most 30 a
//! second (`counts.curtain_frames`; a city's slow turn has its own, `counts.curtain_steps`). With an agent in a listed repository it shows that repository's
//! code city instead (`Model::curtain_shown`), named, on the prompt's display. A lift's
//! wink, or its city, fades over the workspace, letting input through.

mod board;
mod hosted;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, PathBuilder, Styled, Window,
    WindowBackgroundAppearance, canvas, div, point, px, rgba,
};
use ottospace_core::ax::Frame;
use ottospace_core::curtain::face::{self, Face};
use ottospace_core::curtain::{self as rules, Cover, Curtain};
use ottospace_core::model::city::At;
use ottospace_core::{Action, Origin, theme};

use crate::home::Floor;
use crate::look::on_dark::rgb;
use crate::{Workspace, float_panel, now_ms};

/// How dark a window over a display is, over the blur of what is behind it: shapes show, no text
/// reads. Opaque under Reduce Transparency (no blur).
const OVER_BLUR: u32 = 0x0b0c0e_bf;
/// The same with no blur behind it.
const GROUND: u32 = 0x0b0c0e;
/// A city's repository's name, its agents' counts, and the room to the display's edges, in points.
const NAME: f32 = 56.;
const COUNTS: f32 = 20.;
const EDGE: f32 = 72.;
const NOTE: &str = "The Curtain is not a lock: Force Quit gets past it · ⌃⌘Q locks your Mac";
/// The eyes' warm ivory (the mockup's).
const IVORY: u32 = 0xecebe8;

/// Lifted (`Effect::CurtainLift`): since when (monotonic: a clock set back never holds it), what it last drew (its words' place), and
/// the windows it had, kept open and letting clicks through while it fades.
struct Lifting {
    at: Instant,
    shows: Shows,
    covers: Vec<Cover>,
    /// The Curtain as it was, and its city's folder, if it showed one: that fades, in place of the wink.
    city: Option<(Curtain, String)>,
}

/// What the Curtain draws besides the counts and the prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shows {
    /// The first one: it is not a lock (`Curtain::note`).
    note: bool,
    /// Its hold let go on a low battery: `⌃⌘Q locks it` (`Model::curtain_low_battery`).
    low: bool,
    /// Where its words sit from the middle (`rules::drift`), in points.
    drift: (f32, f32),
    /// A city, in place of the face.
    city: bool,
}

/// The system's answers, from LocalAuthentication's thread to the loop.
pub struct Answers {
    /// Each answer with the `since` of the Curtain it was asked for.
    send: Sender<(u64, bool)>,
    take: Receiver<(u64, bool)>,
    /// Each shown repository's name, by its folder: empty until read.
    names: HashMap<String, String>,
    /// How far its city has turned: in the turn begun when, by how many degrees, as last drawn when.
    spun: Cell<(u64, f32, Option<Instant>)>,
    /// Every repository with an agent, for the other displays.
    board: board::Board,
    /// This Mac's worker, asked what it runs.
    hosted: hosted::Reader,
    /// Its steps drawn (`counts.curtain_steps`).
    pub steps: Cell<u64>,
    /// Its next step is on a timer.
    spinning: Cell<bool>,
    /// Asks made (`counts.auth_asks`).
    pub asks: u64,
    /// Its windows over the displays, by place in `Model::curtain_covers`.
    pub covers: Vec<float_panel::Panel>,
    /// The level last set (`rules::cover_level`), over how many open windows.
    level: (i64, usize),
    /// While macOS asks: since when, and its sheet's level as last read (`auth::sheet_level`).
    asked: Option<(Instant, Option<i64>)>,
    /// Whether the guard's presentation options are set (`Model::curtain_guarded`).
    guarded: bool,
    /// When ottospace was last brought forward for another app's (`CurtainFrontLost`).
    told_lost: Option<Instant>,
    /// Times brought back in front (`counts.curtain_fronts`); a test run brings none.
    pub fronts: u64,
    /// What the windows last drew: the counts and prompt, which has them, the blur, the rest, and whether what
    /// is behind draws on (`Model::keeps_behind`).
    drawn: Option<(String, bool, Vec<bool>, bool, Shows, bool)>,
    /// What the window's own curtain last drew besides the counts and prompt.
    shown: Option<Shows>,
    /// The windows last wanted over the displays: a lift fades them.
    wanted: Vec<Cover>,
    lifting: Option<Lifting>,
    /// When the face's timer is set for (`face::wake`).
    face_due: Option<u64>,
    /// The face's and fades' frames asked for (`counts.curtain_frames`): none at rest.
    pub frames: u64,
    /// Where the face's middle was last painted, in its window's points.
    face_at: Rc<Cell<Option<(f32, f32)>>>,
    /// The pointer's last move told to the core, and one held back until a frame has passed.
    pointed: Option<Instant>,
    held_point: Option<(i32, i32)>,
    /// A timer is set to tell the held move.
    point_timer: bool,
}

impl Default for Answers {
    fn default() -> Self {
        let (send, take) = channel();
        Self {
            send,
            take,
            names: HashMap::new(),
            spun: Cell::default(),
            board: board::Board::default(),
            hosted: hosted::Reader::default(),
            steps: Cell::new(0),
            spinning: Cell::new(false),
            asks: 0,
            covers: Vec::new(),
            level: (rules::COVER_LEVEL, 0),
            asked: None,
            guarded: false,
            told_lost: None,
            fronts: 0,
            drawn: None,
            shown: None,
            wanted: Vec::new(),
            lifting: None,
            face_due: None,
            frames: 0,
            face_at: Rc::default(),
            pointed: None,
            held_point: None,
            point_timer: false,
        }
    }
}

impl Workspace {
    /// `Effect::CurtainAsk`: macOS asks for Touch ID or the password. A test run only counts it.
    pub(crate) fn curtain_ask(&mut self, since: u64) {
        self.curtain.asks += 1;
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        let send = self.curtain.send.clone();
        ottospace_mac::auth::ask("lift the Curtain", move |ok| {
            let _ = send.send((since, ok));
            ottospace_mac::wake::post();
        });
    }

    /// The system's answers come to the core as the system's.
    pub(crate) fn take_curtain_answers(&mut self, window: &Window, cx: &mut Context<Self>) {
        let answers: Vec<(u64, bool)> = self.curtain.take.try_iter().collect();
        for (since, ok) in answers {
            self.curtain_answered(since, ok, window, cx);
        }
    }

    /// An answer to the ask out: `auth_answer` in a test run, else LocalAuthentication's.
    pub(crate) fn curtain_answered(&mut self, since: u64, ok: bool, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CurtainAnswer { since, ok }, Origin::System, window, cx);
        cx.notify();
    }

    /// While it is up every key is the curtain's: it opens the prompt, and reaches no pane.
    pub(crate) fn curtain_intercepts(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.model.curtain.is_none() {
            return false;
        }
        self.dispatch(Action::CurtainStir { now: now_ms() }, self.input, window, cx);
        cx.notify();
        self.curtain_face_wake(cx);
        true
    }

    /// The covers' level now (`rules::cover_level`): while macOS asks, its sheet read again each
    /// run (a sheet replaced by another is followed), its level logged when it changes. A test run
    /// reads none.
    pub(crate) fn curtain_level(&mut self) -> i64 {
        let asking = self.model.curtain.is_some_and(|c| c.asking);
        if !asking {
            self.curtain.asked = None;
            return rules::COVER_LEVEL;
        }
        let (since, sheet) = self.curtain.asked.get_or_insert((Instant::now(), None));
        let waited = since.elapsed().as_millis() as u64;
        if std::env::var_os("OTTOSPACE_E2E").is_none() {
            let read = ottospace_mac::auth::sheet_level();
            if let Some(level) = read.filter(|_| read != *sheet) {
                crate::event_log::event("curtain_sheet", serde_json::json!({ "level": level, "after_ms": waited }));
            }
            *sheet = read;
        }
        rules::cover_level(asking, *sheet, waited)
    }

    /// While macOS asks and its sheet is not found yet: the loop runs each frame to find it.
    pub(crate) fn curtain_seeks(&self) -> bool {
        self.curtain.asked.is_some_and(|(since, sheet)| {
            sheet.is_none() && since.elapsed() < Duration::from_millis(rules::SHEET_WAIT_MS + 100)
        })
    }

    /// The guard follows the model (`Model::curtain_guarded`): its presentation options, and the
    /// main window on every Space; set when it is drawn, what was there set again when it lifts.
    /// A test run sets none (`curtain_guard`).
    pub(crate) fn sync_curtain_guard(&mut self, window: &Window) {
        let want = self.model.curtain_guarded();
        if want != self.curtain.guarded {
            self.curtain.guarded = want;
            if std::env::var_os("OTTOSPACE_E2E").is_none() {
                ottospace_mac::window::curtain_guard(want);
                if let Some(view) = crate::ns_view(window) {
                    // SAFETY: GPUI's own view, on the main thread.
                    unsafe { ottospace_mac::window::curtain_spaces(view, want) };
                }
            }
        }
    }

    /// On quit: the presentation options as they were (they end with the process anyway; the
    /// main window's Spaces end with it).
    pub(crate) fn curtain_quit(&mut self) {
        if self.curtain.guarded && std::env::var_os("OTTOSPACE_E2E").is_none() {
            ottospace_mac::window::curtain_guard(false);
        }
    }

    /// While it is up, another app in front (its window is on every Space, so a Space switch is
    /// one too): told to the core, at most twice a second. A test run's window is never in front:
    /// `app_activated`.
    pub(crate) fn watch_curtain_front(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.curtain.guarded || std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        if window.is_window_active() {
            // In front again: the next loss is told at once.
            self.curtain.told_lost = None;
            return;
        }
        let recent = self.curtain.told_lost.is_some_and(|at| at.elapsed() < Duration::from_millis(500));
        // Never over the screen saver or a locked screen: they are the system's, not an app hiding.
        if recent || ottospace_mac::auth::system_in_front() {
            return;
        }
        self.curtain.told_lost = Some(Instant::now());
        self.curtain_front_lost(window, cx);
    }

    /// Another app came forward: the core says whether to bring ottospace back.
    pub(crate) fn curtain_front_lost(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::CurtainFrontLost, Origin::System, window, cx);
    }

    /// `Effect::CurtainFront`: ottospace in front again, its window key, so keys come to the
    /// Curtain. A test run brings nothing forward: it counts.
    pub(crate) fn curtain_front(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.curtain.fronts += 1;
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        cx.activate(true);
        window.activate_window();
    }

    /// What a test run would have set: the guard's presentation options, the covers' level, and
    /// the main window on every Space.
    /// Null while it is down.
    pub(crate) fn curtain_guard_state(&self) -> serde_json::Value {
        if !self.curtain.guarded {
            return serde_json::Value::Null;
        }
        let level = self.curtain.level.0;
        serde_json::json!({ "options": ottospace_mac::window::CURTAIN_GUARD, "level": level, "all_spaces": true })
    }

    /// Its windows follow the model each tick: one over each display, opened, moved or closed; a
    /// test run opens none (`counts`, `curtain_covers` say what it would). While macOS asks, under its sheet.
    pub(crate) fn sync_curtain_covers(&mut self, cx: &mut Context<Self>) {
        // The window's own curtain drawn again when its words move or change.
        let shown = self.model.curtain.map(|c| self.curtain_shows(&c));
        if shown != self.curtain.shown {
            self.curtain.shown = shown;
            cx.notify();
        }
        if self.curtain_board_count() {
            self.curtain.drawn = None;
            cx.notify();
        }
        self.curtain_name(cx);
        let level = self.curtain_level();
        if !opens_covers() {
            self.curtain.level.0 = level;
        }
        // First: a lift just over closes its windows there, before the windows wanted are read.
        self.curtain_face_wake(cx);
        let want = match (opens_covers(), &self.curtain.lifting) {
            (false, _) => Vec::new(),
            (true, Some(lifting)) if self.model.curtain.is_none() => lifting.covers.clone(),
            (true, _) => self.model.curtain_covers(),
        };
        if self.model.curtain.is_some() {
            self.curtain.wanted = want.clone();
        }
        // Nothing to draw or close: no system call each tick.
        if want.is_empty() && !self.covered() {
            return;
        }
        let curtain = self.model.curtain.filter(|_| !want.is_empty());
        let drawn = curtain.map(|c| {
            let prompts = want.iter().map(|cover| cover.prompt).collect();
            let (shows, behind) = (self.curtain_shows(&c), self.model.keeps_behind());
            (self.model.curtain_agents().text(false), c.prompt(now_ms()), prompts, blurred(), shows, behind)
        });
        let redraw = drawn != self.curtain.drawn;
        self.curtain.drawn = drawn;
        let n = want.len().max(self.curtain.covers.len());
        self.curtain.covers.resize_with(n, Default::default);
        for at in 0..n {
            let frame = want.get(at).map(|cover| cover.frame);
            let slot: float_panel::Slot = |ws, at| &mut ws.curtain.covers[at];
            self.curtain.covers[at].cover = true;
            self.curtain.covers[at].sync(frame, redraw, at, Self::draw_cover, slot, cx);
        }
        // Again when a window opens: one opened while macOS asks goes under its sheet too.
        let open = self.curtain.covers.iter().filter_map(float_panel::Panel::handle).count();
        if (level, open) != self.curtain.level {
            self.curtain.level = (level, open);
            for handle in self.curtain.covers.iter().filter_map(float_panel::Panel::handle) {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, _| {
                        if let Some(view) = crate::ns_view(window) {
                            // SAFETY: GPUI's own view, on the main thread.
                            unsafe { ottospace_mac::window::curtain_level(view, level) };
                        }
                    });
                });
            }
        }
    }

    /// Whether its windows cover the displays: the window's own curtain then draws nothing.
    fn covered(&self) -> bool {
        self.curtain.covers.iter().any(|panel| panel.frame().is_some())
    }

    /// The window over display `at`: dark over the blur, the counts and prompt (or a city) on the main one's, its board on the others.
    /// A click anywhere opens the prompt.
    fn draw_cover(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.model.curtain.is_none() {
            return self.draw_lifting_cover(at, window, cx);
        }
        let covers = self.model.curtain_covers();
        let (Some(curtain), Some(cover)) = (self.model.curtain, covers.get(at)) else {
            return div().into_any_element();
        };
        // Fading in as drawn: the whole window, its blur too.
        let veil = face::veil(curtain.since, now_ms(), crate::dial::calm());
        let most = if self.model.keeps_behind() { ottospace_mac::window::LETS_BEHIND_DRAW as f32 } else { 1. };
        cover_alpha(window, veil.min(most), false);
        let moved =
            cx.listener(move |ws, e: &gpui::MouseMoveEvent, window, cx| ws.curtain_moved(Some(at), e, window, cx));
        let base = div().size_full().on_any_mouse_down(cx.listener(stirred)).on_mouse_move(moved);
        if self.cover_city(at) {
            return self.cover_with_city(base, &curtain, window, cx);
        }
        if !cover.prompt && !self.curtain.board.rows.is_empty() {
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            return self
                .curtain_board_drawn(base, &curtain, (cover.frame.w as f32, cover.frame.h as f32), cx)
                .into_any_element();
        }
        // GPUI's behind-window blur; dropped again if Reduce Transparency comes on while drawn.
        let blur = self.curtain.drawn.as_ref().is_none_or(|drawn| drawn.3);
        window.set_background_appearance(match blur {
            true => WindowBackgroundAppearance::Blurred,
            false => WindowBackgroundAppearance::Opaque,
        });
        let bg = if blur { rgba(OVER_BLUR) } else { rgb(GROUND) };
        let base = base.bg(bg);
        let base = if cover.prompt { self.curtain_words(base, &curtain) } else { base };
        base.into_any_element()
    }

    /// Its city is on a live layer under the window's content; opaque round it.
    fn cover_with_city(&self, base: Div, curtain: &Curtain, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        let around = self.rail_background(window);
        self.curtain_city(base.children(around), curtain, cx).into_any_element()
    }

    /// A window of a lifted Curtain while its fade plays: clicks pass through to what is under it.
    fn draw_lifting_cover(&self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((veil, face, shows)) = self.lift_now() else { return div().into_any_element() };
        let Some(cover) = self.curtain.lifting.as_ref().and_then(|lifting| lifting.covers.get(at).copied()) else {
            return div().into_any_element();
        };
        cover_alpha(window, veil, true);
        if let Some((curtain, _)) = self.curtain_lifting_city().filter(|_| cover.prompt) {
            return self.cover_with_city(div().size_full(), curtain, window, cx);
        }
        if let Some((curtain, _)) = self.curtain_lifting_city().filter(|_| !self.curtain.board.rows.is_empty()) {
            let size = (cover.frame.w as f32, cover.frame.h as f32);
            return self.curtain_board_drawn(div().size_full(), curtain, size, cx).into_any_element();
        }
        let bg = if blurred() { rgba(OVER_BLUR) } else { rgb(GROUND) };
        let base = div().size_full().bg(bg);
        let base = if cover.prompt { self.words(base, face, shows, 0.) } else { base };
        base.into_any_element()
    }

    /// `Effect::CurtainLift`: its wink, or its city, fades over the workspace, which already takes input.
    /// None under Reduce Motion: gone at once.
    pub(crate) fn curtain_lift(&mut self, curtain: Curtain, city: Option<String>, cx: &mut Context<Self>) {
        if crate::dial::calm() {
            return;
        }
        let covers = std::mem::take(&mut self.curtain.wanted);
        let drift = rules::drift(curtain.since, now_ms(), false);
        let shows = self.curtain.shown.unwrap_or(Shows { note: false, low: false, drift, city: false });
        self.curtain.lifting =
            Some(Lifting { at: Instant::now(), shows, covers, city: city.map(|dir| (curtain, dir)) });
        // Clicks pass through its windows at once, not from their next paint.
        for handle in self.curtain.covers.iter().filter_map(float_panel::Panel::handle) {
            cx.defer(move |cx| drop(handle.update(cx, |_, window, _| cover_alpha(window, 1., true))));
        }
        self.curtain_face_wake(cx);
    }

    /// The lift playing now: how much of the curtain shows, its face, and what it last drew.
    fn lift_now(&self) -> Option<(f32, Face, Shows)> {
        let lifting = self.curtain.lifting.as_ref().filter(|_| self.model.curtain.is_none())?;
        let t = lifting.at.elapsed().as_millis() as u64;
        face::lift(t, crate::dial::calm()).map(|(veil, f)| (veil, f, lifting.shows))
    }

    /// The face's next frame (`face::wake`), or the lift's, set on a timer: each redraws the
    /// window and its covers, then sets the next. None at rest: no frame between peeks.
    pub(crate) fn curtain_face_wake(&mut self, cx: &mut Context<Self>) {
        let now = now_ms();
        if self.curtain.lifting.is_some() && self.lift_now().is_none() {
            self.curtain.lifting = None;
            // Its windows close now, not at the loop's next look.
            self.sync_curtain_covers(cx);
            cx.notify();
            return;
        }
        let due = match (&self.curtain.lifting, self.model.curtain) {
            (Some(_), _) => Some(now + face::FRAME_MS),
            (None, Some(c)) => face::wake(&c, now, crate::dial::calm()),
            _ => None,
        };
        // A frame's timer already set no later stays: it draws (a fade's last frame too), then sets
        // the next. Set again at each call (the loop's, each 16 ms), it would never fire. A later
        // deadline (a look moved on) replaces an idle one: it would draw a frame for nothing.
        let keep = |t: u64, d: u64| t == d || (t <= d && t <= now + face::FRAME_MS);
        if self.curtain.face_due.is_some_and(|t| keep(t, due.unwrap_or(u64::MAX))) {
            return;
        }
        self.curtain.face_due = due;
        let Some(at) = due else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let _ = this.update(cx, |this, cx| {
                // Set again for another time since: that timer draws.
                if this.curtain.face_due != Some(at) {
                    return;
                }
                this.curtain.face_due = None;
                this.curtain.frames += 1;
                cx.notify();
                // Not a board's: it has its own (`curtain_board_wake`), but for a lift's fade.
                let boards = this.model.curtain.is_some() && !this.curtain.board.rows.is_empty();
                let covers = this.curtain.covers.iter().zip(&this.curtain.wanted);
                for (panel, _) in covers.filter(|(_, cover)| cover.prompt || !boards) {
                    panel.redraw(cx);
                }
                this.curtain_face_wake(cx);
            });
        })
        .detach();
    }

    /// The user's pointer moved over the Curtain (over cover `at`, else the window's own): told to
    /// the core as its place from the face, across displays, at most once a frame; one held back is
    /// told when the frame has passed, so the last place always arrives.
    fn curtain_moved(
        &mut self,
        at: Option<usize>,
        e: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The user's alone: a client's move, held back, would be told as the user's.
        let Some(face) = self.curtain.face_at.get().filter(|_| self.input == Origin::User) else { return };
        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
        // On covers, both in screen points: the cover's frame and the face's (on the prompt's cover).
        let covers = self.model.curtain_covers();
        let origin = |i: usize| covers.get(i).map_or((0., 0.), |c| (c.frame.x as f32, c.frame.y as f32));
        let (from, to) = match at {
            Some(at) => {
                let face_cover = covers.iter().position(|c| c.prompt).unwrap_or(0);
                let (fx, fy) = origin(face_cover);
                let (px, py) = origin(at);
                ((fx + face.0, fy + face.1), (px + x, py + y))
            }
            None => (face, (x, y)),
        };
        let point = ((to.0 - from.0) as i32, (to.1 - from.1) as i32);
        let frame = Duration::from_millis(face::FRAME_MS);
        let wait = self.curtain.pointed.and_then(|t| frame.checked_sub(t.elapsed())).filter(|w| !w.is_zero());
        let Some(wait) = wait else {
            // Told now: one held back is older, never told after it.
            self.curtain.held_point = None;
            self.curtain_point(point, window, cx);
            return;
        };
        self.curtain.held_point = Some(point);
        if !std::mem::replace(&mut self.curtain.point_timer, true) {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.curtain.point_timer = false;
                    if let Some(point) = this.curtain.held_point.take() {
                        this.curtain_point(point, window, cx);
                    }
                });
            })
            .detach();
        }
    }

    fn curtain_point(&mut self, (dx, dy): (i32, i32), window: &Window, cx: &mut Context<Self>) {
        self.curtain.pointed = Some(Instant::now());
        self.dispatch(Action::CurtainPoint { now: now_ms(), dx, dy }, self.input, window, cx);
        self.curtain_face_wake(cx);
    }

    /// What it draws now besides the counts and prompt: its note, the low battery's line, its drift.
    pub(crate) fn curtain_shows(&self, curtain: &Curtain) -> Shows {
        let drift = rules::drift(curtain.since, now_ms(), crate::dial::calm());
        Shows { note: curtain.note, low: self.model.curtain_low_battery(), drift, city: curtain.city }
    }

    /// What a test run's curtain draws besides the counts and prompt; null while it is down.
    pub(crate) fn curtain_drawn_state(&self) -> serde_json::Value {
        match self.model.curtain {
            Some(c) => {
                let shows = self.curtain_shows(&c);
                let city = self.model.curtain_shown().map(|city| {
                    let name = self.curtain_repo(&city);
                    let turn = c.turn.look(now_ms(), name.chars().count(), crate::dial::calm());
                    serde_json::json!({ "name": name, "working": city.count.working, "background": city.count.background, "queued": city.count.queued, "elsewhere": city.others, "needs_you": city.count.needs_you,
                        "typed": turn.typed, "dark": turn.dark })
                });
                let machines = &self.curtain.board.machines;
                let two = !machines.is_empty();
                let look = rules::board::look(c.listed, c.turn.since, now_ms(), two, crate::dial::calm());
                let row = |row: &rules::board::Row| {
                    let name = row.dir.as_ref().and_then(|dir| self.curtain.names.get(dir));
                    serde_json::json!({ "name": name, "working": row.count.working, "background": row.count.background, "queued": row.count.queued, "needs_you": row.count.needs_you, "here": row.here })
                };
                let listed = &self.curtain.board.rows;
                let rows: Vec<_> = listed.iter().map(row).collect();
                let fit = rules::board::fit(listed.len(), machines.len());
                let shown = look.rows.min(rules::board::page(listed, fit.0).len());
                let machine = |m: &rules::board::Machine| serde_json::json!({ "name": m.name, "away": m.away, "cpu": m.cpu, "memory": m.memory, "load": crate::status_bar::heats(&m.cores), "agents": m.agents });
                let machines = two.then(|| serde_json::json!({ "typed": look.machines_typed, "typing": look.machines_typed > 0 && look.machines == 0, "in": look.machines.min(fit.1), "rows": machines.iter().map(machine).collect::<Vec<_>>() }));
                let board = (!rows.is_empty()).then(|| serde_json::json!({ "typed": look.typed, "typing": look.rows == 0, "in": shown, "cursor": look.cursor, "rows": rows, "machines": machines }));
                serde_json::json!({ "board": board, "note": shows.note, "low_battery": shows.low, "drift": [shows.drift.0, shows.drift.1], "city": city })
            }
            None => serde_json::Value::Null,
        }
    }

    /// The face a test run draws: its `phase`, how much shows (`alpha`), the curtain's (`veil`),
    /// where it looks (`gaze`) and how open each eye is (`lids`); while it is up or its lift
    /// plays, else null.
    pub(crate) fn curtain_face_state(&self) -> serde_json::Value {
        let (now, calm) = (now_ms(), crate::dial::calm());
        let shown = match self.model.curtain {
            Some(c) => Some((face::veil(c.since, now, calm), face::face(&c, now, calm))),
            None => self.lift_now().map(|(veil, face, _)| (veil, face)),
        };
        let two = |x: f32| (f64::from(x) * 100.).round() / 100.;
        shown.map_or(serde_json::Value::Null, |(veil, face)| {
            let [l, r] = face::openness(&face);
            serde_json::json!({
                "phase": face.phase,
                "alpha": two(face.alpha),
                "veil": two(veil),
                "gaze": [two(face.gaze.0), two(face.gaze.1)],
                "lids": [two(l), two(r)],
            })
        })
    }

    /// The counts (never a title); the first one's note that it is not a lock; on a low battery,
    /// how to lock; while a key or click asked, Touch ID's prompt. Near the middle of `base`,
    /// moved each minute (`rules::drift`) so nothing burns in.
    fn curtain_words(&self, base: Div, curtain: &Curtain) -> Div {
        let (now, calm) = (now_ms(), crate::dial::calm());
        let prompt = face::prompt_alpha(curtain, now, calm);
        self.words(base, face::face(curtain, now, calm), self.curtain_shows(curtain), prompt)
    }

    /// Whether cover `at` shows a city: the prompt's display's alone.
    pub(crate) fn cover_city(&self, at: usize) -> bool {
        self.model.curtain_dir().is_some() && self.model.curtain_covers().get(at).is_some_and(|cover| cover.prompt)
    }

    /// A lifted Curtain's city while it fades: the Curtain as it was, and the city's folder.
    pub(crate) fn curtain_lifting_city(&self) -> Option<&(Curtain, String)> {
        self.curtain.lifting.as_ref().filter(|_| self.model.curtain.is_none())?.city.as_ref()
    }

    /// The city's repository as its GitHub remote names it, `owner/name`, or by its folder with none;
    /// nothing until read.
    fn curtain_repo(&self, city: &rules::Shown) -> String {
        self.curtain.names.get(city.dir).cloned().unwrap_or_default()
    }

    /// Reads the remote of the shown city's repository, and of each on the board, once, off the main thread.
    fn curtain_name(&mut self, cx: &mut Context<Self>) {
        let listed = self.curtain.board.rows.iter().filter_map(|row| row.dir.as_deref());
        let dirs = self.model.curtain_dir().into_iter().chain(listed);
        let new: Vec<_> = dirs.filter(|dir| !self.curtain.names.contains_key(*dir)).map(String::from).collect();
        for dir in new {
            self.curtain_name_of(dir, cx);
        }
    }

    fn curtain_name_of(&mut self, dir: String, cx: &mut Context<Self>) {
        self.curtain.names.insert(dir.clone(), String::new());
        let read = cx.background_executor().spawn(async move {
            let remote = crate::clone::origin_of(&dir).map(|remote| remote.slug());
            let name = remote.unwrap_or_else(|| ottospace_core::repos::name_of(&dir));
            (dir, name)
        });
        cx.spawn(async move |this, cx| {
            let (dir, name) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.curtain.names.insert(dir, name);
                // The covers too: a board is drawn again only as it changes.
                this.curtain.drawn = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The city over all of `base`, its repository's name typed under it as at a terminal, with its
    /// agents counted, as far as its turn is (`rules::turn`); no face. The prompt dims it.
    fn curtain_city(&self, base: Div, curtain: &Curtain, cx: &mut Context<Self>) -> Div {
        use crate::look::rgb;
        let lifting = self.curtain_lifting_city().map(|(_, dir)| self.model.curtain_counted(dir));
        let Some(city) = self.model.curtain_shown().or(lifting) else { return base };
        // Lifted: as it last drew them.
        let shows = self.lift_now().map_or_else(|| self.curtain_shows(curtain), |(_, _, shows)| shows);
        let name = self.curtain_repo(&city);
        let prompt = face::prompt_alpha(curtain, now_ms(), crate::dial::calm());
        let turn = curtain.turn.look(now_ms(), name.chars().count(), crate::dial::calm());
        let (owner, repo) = name.split_at(name.rfind('/').map_or(0, |at| at + 1));
        let typed = |part: &str, after: usize| part.chars().take(turn.typed.saturating_sub(after)).collect::<String>();
        let (owner, repo) = (typed(owner, 0), typed(repo, owner.chars().count()));
        let (working, needs) = city.parts();
        let dot = (working.is_some() && needs.is_some()).then_some(" · ");
        // The name's counts are its repository's alone.
        let (others, alone) =
            ((city.others > 0).then(|| format!("{} elsewhere", city.others)), working.is_none() && needs.is_none());
        let small = |color: theme::Token| div().text_size(px(theme::TEXT_SM)).text_color(rgb(color));
        let cursor = div().ml(px(3.)).w(px(NAME * 0.55)).h(px(NAME * 1.1)).bg(rgb(theme::PRIMARY));
        let title = div()
            .flex()
            .items_center()
            .font_family(crate::terminal::font_family())
            .text_size(px(NAME))
            .text_color(rgb(theme::TEXT))
            .child(div().text_color(rgb(theme::MUTED)).child(owner))
            .child(repo)
            .child(cursor);
        let counts = div()
            .flex()
            .opacity(turn.counts)
            .text_size(px(COUNTS))
            .text_color(rgb(theme::MUTED))
            .children(working)
            .children(dot)
            .children(needs.map(|needs| div().text_color(rgb(theme::WARNING)).child(needs)))
            .children(others.map(|others| format!("{}{others}", if alone { "" } else { " · " })));
        let words = div()
            .absolute()
            .left(px(EDGE + shows.drift.0))
            .bottom(px(EDGE - shows.drift.1))
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_2))
            .child(title)
            .child(counts)
            .children(shows.note.then(|| small(theme::TEXT).child(NOTE)))
            .children(shows.low.then(|| small(theme::WARNING).child(self.curtain_low_words())));
        let asks = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(prompt)
            .bg(gpui::Hsla::from(rgb(theme::BACKGROUND)).opacity(0.6))
            .child(
                prompt_box()
                    .bg(rgb(theme::BACKGROUND))
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_color(rgb(theme::TEXT)),
            );
        self.curtain_spin(cx);
        let picture = self.render_city(Floor::Curtain, At::Curtain, div().into_any_element(), cx);
        let picture = div().absolute().inset_0().child(picture);
        // Over its live layer too, which is under the window's content.
        // As dark as its ground: a lighter one would brighten it.
        let dark = div().absolute().inset_0().bg(ground().opacity(turn.dark));
        base.relative().child(picture).child(dark).child(words).children((prompt > 0.).then_some(asks))
    }

    /// How far its city has turned by this frame, in degrees: a step each `face::FRAME_MS`, however often
    /// it is drawn; held as it was while it may not turn (`Model::curtain_spins`), or fades.
    pub(crate) fn curtain_yaw(&self) -> f32 {
        let (of, yaw, last) = self.curtain.spun.get();
        let Some(curtain) = self.model.curtain else { return yaw };
        let (yaw, last) = if of == curtain.turn.since { (yaw, last) } else { (0., None) };
        let spins = self.model.curtain_spins(crate::dial::calm());
        let since = last.filter(|_| spins).map(|last| last.elapsed());
        if since.is_some_and(|since| since < Duration::from_millis(face::FRAME_MS)) {
            return yaw;
        }
        // A late frame turns it no further than a short one: never a jump.
        let step = since.map_or(0., |since| since.as_secs_f32().min(0.1));
        let yaw = (yaw + step * rules::turn::SPIN) % 360.;
        self.curtain.spun.set((curtain.turn.since, yaw, spins.then(Instant::now)));
        self.curtain.steps.set(self.curtain.steps.get() + u64::from(since.is_some()));
        yaw
    }

    /// Its next step drawn `face::FRAME_MS` on, in its own window alone: nothing else changed.
    fn curtain_spin(&self, cx: &mut Context<Self>) {
        if !self.model.curtain_spins(crate::dial::calm()) || self.curtain.spinning.replace(true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(face::FRAME_MS)).await;
            let _ = this.update(cx, |this, cx| {
                this.curtain.spinning.set(false);
                // Unplugged, or lifted, since.
                if !this.model.curtain_spins(crate::dial::calm()) {
                    return;
                }
                let at = this.model.curtain_covers().iter().position(|cover| cover.prompt);
                match at.and_then(|at| this.curtain.covers.get(at)).and_then(float_panel::Panel::handle) {
                    Some(handle) => cx.defer(move |cx| drop(handle.update(cx, |_, window, _| window.refresh()))),
                    None => cx.notify(),
                }
            });
        })
        .detach();
    }

    /// Stay awake's hold without Keep screen unlocked: no sleep, but the screen may lock.
    fn curtain_low_words(&self) -> &'static str {
        match self.model.awake.held {
            ottospace_core::awake::Hold::System => "Battery low: your Mac may lock · ⌃⌘Q locks it",
            _ => "Battery low: your Mac may sleep and lock · ⌃⌘Q locks it",
        }
    }

    /// The face, the counts, the note and low battery's line, the prompt as much as shows: its room
    /// kept while hidden, so the face never moves as it comes and goes.
    fn words(&self, base: Div, face: Face, shows: Shows, prompt: f32) -> Div {
        let counts = self.model.curtain_agents().text(false);
        let line =
            |text: String, color: theme::Token| div().text_size(px(theme::TEXT_SM)).text_color(rgb(color)).child(text);
        let words = div()
            .relative()
            .left(px(shows.drift.0))
            .top(px(shows.drift.1))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(theme::SPACE_3))
            .child(face_canvas(face, self.curtain.face_at.clone()))
            .child(line(counts, theme::MUTED))
            .children(shows.note.then(|| line(NOTE.into(), theme::TEXT)))
            .children(shows.low.then(|| line(self.curtain_low_words().into(), theme::WARNING)))
            .child(prompt_box().opacity(prompt));
        base.flex().items_center().justify_center().child(words)
    }

    /// Over the whole window: opaque, the counts and prompt (`curtain_words`); under its windows,
    /// nothing drawn. A click anywhere opens the prompt; nothing under it gets one.
    pub(crate) fn render_curtain(
        &self,
        curtain: &Curtain,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let moved = cx.listener(|ws, e: &gpui::MouseMoveEvent, window, cx| ws.curtain_moved(None, e, window, cx));
        let base = div()
            .id("curtain")
            .absolute()
            .inset_0()
            .occlude()
            .on_any_mouse_down(cx.listener(stirred))
            .on_mouse_move(moved);
        // Under its windows it only takes the clicks: they draw it, blurred.
        let curtain = if self.covered() {
            base
        } else {
            let veil = face::veil(curtain.since, now_ms(), crate::dial::calm());
            let all = div().size_full();
            base.bg(rgb(GROUND)).opacity(veil).child(match self.model.curtain_dir() {
                Some(_) if board::in_window() => self.curtain_board_drawn(all, curtain, size, cx),
                Some(_) => self.curtain_city(all.bg(crate::look::rgb(theme::BACKGROUND)), curtain, cx),
                None => self.curtain_words(all, curtain),
            })
        };
        // After every other deferred element (a picker's list, a dropdown): nothing draws over it.
        gpui::deferred(curtain).with_priority(1)
    }

    /// A lifted Curtain fading over the window, when it had no windows of its own: no click or key
    /// stops at it, the workspace under it already takes them.
    pub(crate) fn render_curtain_lift(&self, size: (f32, f32), cx: &mut Context<Self>) -> Option<AnyElement> {
        let (veil, face, shows) = self.lift_now().filter(|_| !self.covered())?;
        let base = div().absolute().inset_0().bg(rgb(GROUND)).opacity(veil);
        let lifted = match self.curtain_lifting_city() {
            Some((curtain, _)) if board::in_window() => {
                base.child(self.curtain_board_drawn(div().size_full(), curtain, size, cx))
            }
            Some((curtain, _)) => {
                let all = div().size_full().bg(crate::look::rgb(theme::BACKGROUND));
                base.child(self.curtain_city(all, curtain, cx))
            }
            None => self.words(base, face, shows, 0.),
        };
        Some(gpui::deferred(lifted).with_priority(1).into_any_element())
    }
}

/// The ground of a city, and of the board beside it.
fn ground() -> gpui::Hsla {
    if crate::city::synthwave() { gpui::black() } else { crate::look::rgb(theme::BACKGROUND).into() }
}

/// What a key or click asks for, in its box.
fn prompt_box() -> Div {
    div()
        .px(px(14.))
        .py(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(theme::BORDER_STRONG))
        .text_size(px(theme::TEXT_SM))
        .text_color(rgb(theme::TEXT))
        .child("Touch ID or your password lifts the Curtain")
}

/// The face: its two eye shapes (`face::outline`), warm ivory, as much as shows. Its room is kept
/// while hidden, so nothing moves as it shows.
fn face_canvas(face: Face, at: Rc<Cell<Option<(f32, f32)>>>) -> impl IntoElement {
    let paint = move |bounds: gpui::Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
        let c = bounds.center();
        at.set(Some((f32::from(c.x), f32::from(c.y))));
        if face.alpha <= 0. {
            return;
        }
        for side in 0..2 {
            let pts = face::outline(&face, side);
            let mut path = PathBuilder::fill();
            for (i, (x, y)) in pts.iter().enumerate() {
                let p = c + point(px(*x), px(*y));
                if i == 0 { path.move_to(p) } else { path.line_to(p) }
            }
            path.close();
            if pts.len() > 2 {
                crate::dial::stroke(window, path, crate::dial::colour(IVORY).opacity(face.alpha));
            }
        }
    };
    let (w, h) = (2. * (face::EYE_GAP + face::EYE_R) + 8., 2. * face::EYE_R + 8.);
    canvas(|_, _, _| {}, paint).w(px(w)).h(px(h))
}

/// A cover window's whole picture, blur too, as much as shows; while a lift fades, clicks pass
/// through it. A test run opens none.
fn cover_alpha(window: &Window, alpha: f32, through: bool) {
    if let Some(view) = crate::ns_view(window) {
        // SAFETY: GPUI's own view, on the main thread.
        unsafe { ottospace_mac::window::curtain_alpha(view, f64::from(alpha), through) };
    }
}

/// Whether it opens windows over the screens: a test run only with `OTTOSPACE_CURTAIN_COVERS` (CI's app-window run).
fn opens_covers() -> bool {
    std::env::var_os("OTTOSPACE_E2E").is_none() || std::env::var_os("OTTOSPACE_CURTAIN_COVERS").is_some()
}

/// Whether its windows blur what is behind them: not under Reduce Transparency. A test run's is
/// `OTTOSPACE_REDUCE_TRANSPARENCY`, never the machine's.
pub(crate) fn blurred() -> bool {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => std::env::var_os("OTTOSPACE_REDUCE_TRANSPARENCY").is_none(),
        None => !ottospace_mac::window::reduce_transparency(),
    }
}

/// A random number for a new Curtain's peeks (`Curtain::seed`): std's per-process random keys.
pub(crate) fn seed() -> u64 {
    use std::hash::BuildHasher;
    std::collections::hash_map::RandomState::new().hash_one(now_ms())
}

/// A cover's frame as the state says it: `[x, y, w, h]`.
pub(crate) fn rect(frame: Frame) -> [f64; 4] {
    [frame.x, frame.y, frame.w, frame.h]
}

/// A click on it, any button: the prompt opens, nothing under it gets the click.
fn stirred(ws: &mut Workspace, _: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Workspace>) {
    ws.curtain_intercepts(window, cx);
    // The covers never take keys: a click brings ottospace forward, so they come to its window.
    cx.activate(true);
    cx.stop_propagation();
}
