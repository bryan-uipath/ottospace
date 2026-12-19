//! The Curtain, drawn (`curtain` flag, `docs/ai/curtain/proposals.md`): ottospace's window covered
//! while the person is away. Their keys and clicks open its prompt and ask macOS for Touch ID or
//! the password; the answer, the system's, lifts it. A test run asks macOS nothing: it counts the
//! asks (`counts.auth_asks`) and answers with `auth_answer`. Over the screens, a window of its own
//! on each display (`float_panel`, raised by `ottospace_mac::window::curtain_panel`), what is
//! behind blurred under 75% black; a test run opens none and draws it inside its window.
//! While it is up, ⌘Tab, the Dock and the menu bar are kept away (presentation options), and
//! ottospace is brought back when another app comes forward; a test run sets none and brings
//! nothing forward: the state's `curtain_guard` and `counts.curtain_fronts` say what it would.

use std::time::{Duration, Instant};

use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window,
    WindowBackgroundAppearance, div, px, rgb, rgba,
};
use ottospace_core::ax::Frame;
use ottospace_core::curtain::{self as rules, Curtain};
use ottospace_core::{Action, Origin, theme};

use crate::{Workspace, float_panel, now_ms};

/// How dark a window over a display is, over the blur of what is behind it: shapes show, no text
/// reads. Opaque under Reduce Transparency (no blur).
const OVER_BLUR: u32 = 0x0b0c0e_bf;

/// What the Curtain draws besides the counts and the prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shows {
    /// The first one: it is not a lock (`Curtain::note`).
    note: bool,
    /// Its hold let go on a low battery: `⌃⌘Q locks it` (`Model::curtain_low_battery`).
    low: bool,
    /// Where its words sit from the middle (`rules::drift`), in points.
    drift: (f32, f32),
}

/// The system's answers, from LocalAuthentication's thread to the loop.
pub struct Answers {
    /// Each answer with the `since` of the Curtain it was asked for.
    send: Sender<(u64, bool)>,
    take: Receiver<(u64, bool)>,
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
    /// What the windows last drew: the counts and prompt, which has them, the blur, and the rest.
    drawn: Option<(String, bool, Vec<bool>, bool, Shows)>,
    /// What the window's own curtain last drew besides the counts and prompt.
    shown: Option<Shows>,
}

impl Default for Answers {
    fn default() -> Self {
        let (send, take) = channel();
        Self {
            send,
            take,
            asks: 0,
            covers: Vec::new(),
            level: (rules::COVER_LEVEL, 0),
            asked: None,
            guarded: false,
            told_lost: None,
            fronts: 0,
            drawn: None,
            shown: None,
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
        let level = self.curtain_level();
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.curtain.level.0 = level;
        }
        let want = if std::env::var_os("OTTOSPACE_E2E").is_some() { Vec::new() } else { self.model.curtain_covers() };
        // Nothing to draw or close: no system call each tick.
        if want.is_empty() && !self.covered() {
            return;
        }
        let curtain = self.model.curtain.filter(|_| !want.is_empty());
        let drawn = curtain.map(|c| {
            let prompts = want.iter().map(|cover| cover.prompt).collect();
            (self.model.agents().text(false), c.prompt(now_ms()), prompts, blurred(), self.curtain_shows(&c))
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

    /// The window over display `at`: dark over the blur, the counts and prompt on the main one's.
    /// A click anywhere opens the prompt.
    fn draw_cover(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let covers = self.model.curtain_covers();
        let (Some(curtain), Some(cover)) = (self.model.curtain, covers.get(at)) else {
            return div().into_any_element();
        };
        // GPUI's behind-window blur; dropped again if Reduce Transparency comes on while drawn.
        let blur = self.curtain.drawn.as_ref().is_none_or(|drawn| drawn.3);
        window.set_background_appearance(match blur {
            true => WindowBackgroundAppearance::Blurred,
            false => WindowBackgroundAppearance::Opaque,
        });
        let bg = if blur { rgba(OVER_BLUR) } else { rgba(0x0b0c0e_ff) };
        let base = div().size_full().bg(bg).on_any_mouse_down(cx.listener(stirred));
        let base = if cover.prompt { self.curtain_words(base, &curtain) } else { base };
        base.into_any_element()
    }

    /// What it draws now besides the counts and prompt: its note, the low battery's line, its drift.
    pub(crate) fn curtain_shows(&self, curtain: &Curtain) -> Shows {
        let drift = rules::drift(curtain.since, now_ms(), crate::dial::calm());
        Shows { note: curtain.note, low: self.model.curtain_low_battery(), drift }
    }

    /// What a test run's curtain draws besides the counts and prompt; null while it is down.
    pub(crate) fn curtain_drawn_state(&self) -> serde_json::Value {
        match self.model.curtain {
            Some(c) => {
                let shows = self.curtain_shows(&c);
                serde_json::json!({ "note": shows.note, "low_battery": shows.low, "drift": [shows.drift.0, shows.drift.1] })
            }
            None => serde_json::Value::Null,
        }
    }

    /// The counts (never a title); the first one's note that it is not a lock; on a low battery,
    /// how to lock; while a key or click asked, Touch ID's prompt. Near the middle of `base`,
    /// moved each minute (`rules::drift`) so nothing burns in.
    fn curtain_words(&self, base: Div, curtain: &Curtain) -> Div {
        let counts = self.model.agents().text(false);
        let prompt = curtain.prompt(now_ms());
        let shows = self.curtain_shows(curtain);
        let line = |text: String, color: u32| div().text_size(px(theme::TEXT_SM)).text_color(rgb(color)).child(text);
        let note = "The Curtain is not a lock: Force Quit gets past it · ⌃⌘Q locks your Mac";
        let low = "Battery low: your Mac may sleep and lock · ⌃⌘Q locks it";
        let words = div()
            .relative()
            .left(px(shows.drift.0))
            .top(px(shows.drift.1))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(theme::SPACE_3))
            .child(line(counts, theme::MUTED))
            .children(shows.note.then(|| line(note.into(), theme::TEXT)))
            .children(shows.low.then(|| line(low.into(), theme::SNEAK)))
            .children(prompt.then(|| {
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_size(px(theme::TEXT_SM))
                    .text_color(rgb(theme::TEXT))
                    .child("Touch ID or your password lifts the Curtain")
            }));
        base.flex().items_center().justify_center().child(words)
    }

    /// Over the whole window: opaque, the counts and prompt (`curtain_words`); under its windows,
    /// nothing drawn. A click anywhere opens the prompt; nothing under it gets one.
    pub(crate) fn render_curtain(&self, curtain: &Curtain, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let base = div().id("curtain").absolute().inset_0().occlude().on_any_mouse_down(cx.listener(stirred));
        // Under its windows it only takes the clicks: they draw it, blurred.
        let curtain = if self.covered() {
            base
        } else {
            base.bg(rgb(0x0b0c0e)).children([self.curtain_words(div().size_full(), curtain)])
        };
        // After every other deferred element (a picker's list, a dropdown): nothing draws over it.
        gpui::deferred(curtain).with_priority(1)
    }
}

/// Whether its windows blur what is behind them: not under Reduce Transparency. A test run's is
/// `OTTOSPACE_REDUCE_TRANSPARENCY`, never the machine's.
pub(crate) fn blurred() -> bool {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => std::env::var_os("OTTOSPACE_REDUCE_TRANSPARENCY").is_none(),
        None => !ottospace_mac::window::reduce_transparency(),
    }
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
