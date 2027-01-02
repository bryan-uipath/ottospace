//! Comment anywhere, the shell's half (`docs/ai/comment-anywhere.md`): a clear panel over every
//! display while the core's comment mode is on, the window under the pointer and its tree, the
//! outline of the block the core chose, and the picture of the window a click took. Nothing in another
//! app is pressed, set or moved; a scroll goes on to it. In a test run no panel opens and no real
//! window is read: `comment_fixture` stands for the screen, `comment_input` for the user's hand.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollWheelEvent, Window,
    actions, div, prelude::*, px, rgba,
};
use ottospace_core::applets::Part;
use ottospace_core::ax::{Frame, Node};
use ottospace_core::ax_mode::{self, Family};
use ottospace_core::block::{self, Listed};
use ottospace_core::capture::Source;
use ottospace_core::model::comment::ScreenWindow;
use ottospace_core::model::rail_review::RAIL;
use ottospace_core::model::web::Page;
use ottospace_core::talk::Subject;
use ottospace_core::tasks::Pasted;
use ottospace_core::{Action, Kind, Origin, PaneId, bug, rules, theme};
use ottospace_mac::guard::{Guard, Heard};
use ottospace_mac::hotkey::{self, CommentKey};
use ottospace_mac::{ax, on_screen as screen};
use serde::Deserialize;

use crate::look::rgb;
use crate::{Mark, Workspace, ax_debug, collect, config, float_panel, ns_view, rect, viewer};

actions!(ottospace, [CommentAnywhere]);

/// A made-up window on screen in a test run (`comment_fixture`), frontmost first.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct FixtureWindow {
    pub(crate) id: u32,
    pub(crate) frame: Frame,
    pub(crate) app: String,
    #[serde(default)]
    pub(crate) title: String,
    pub(crate) tree: Node,
    /// Its tree once its accessibility mode is on and filled: an Electron app's (Slack's). With
    /// one the window is an Electron app's, and its made-up mode fills after the write.
    #[serde(default)]
    pub(crate) filled: Option<Node>,
}

/// The user's hand over the panels, in a test run (`comment_input`): the pointer at, a key, a
/// click, the button down and up (between them the pointer draws a box).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Input {
    At([f64; 2]),
    Key(Key),
    Press([f64; 2]),
    Release([f64; 2]),
    /// `left` takes, `right` ends.
    Click(Click),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Key {
    Escape,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Click {
    Left,
    Right,
}

/// The process a fixture's windows belong to: never ottospace's.
pub(crate) const FIXTURE_PID: i32 = 1;

/// Ticks between two looks at a still pointer: a window may have come or gone under it.
const LOOK_AGAIN: u32 = 15;

/// With no scroll for this long, the panels take the pointer again.
const SCROLLED: Duration = Duration::from_millis(250);

/// A window is read again this often, once its last read came: a page scrolls, loads, moves. Sooner
/// just after a scroll: Chrome tells where things were for up to a second more.
const READ_AGAIN: Duration = Duration::from_millis(1000);
const READ_SOON: Duration = Duration::from_millis(300);
const SETTLES: Duration = Duration::from_secs(2);

/// ottospace's own bundle: another copy's window has no tree to wait for, though it holds Chromium.
const OWN_BUNDLE: &str = "com.bryan-uipath.ottospace";

/// The panels let the pointer through, for the app under them to scroll.
struct Through {
    /// Keeps the clicks meanwhile.
    guard: Guard,
    scrolled: Instant,
    /// The left button is down: heard by the guard, macOS is not told.
    down: bool,
}

impl Through {
    /// What the guard heard since, for `queued`. Whether it lapsed.
    fn hear(&mut self, queued: &mut Vec<Input>) -> bool {
        let mut lapsed = false;
        for heard in self.guard.heard() {
            match heard {
                Heard::Scroll => self.scrolled = Instant::now(),
                Heard::Lapsed => lapsed = true,
                Heard::LeftDown(at) => {
                    self.down = true;
                    queued.push(Input::Press(at));
                }
                Heard::LeftUp(at) => {
                    self.down = false;
                    queued.push(Input::Release(at));
                }
                Heard::RightDown => queued.push(Input::Click(Click::Right)),
            }
        }
        lapsed
    }
}

/// What the shell holds while comment mode is on.
#[derive(Default)]
pub(crate) struct Comments {
    /// One panel a display, over all of it.
    panels: Vec<float_panel::Panel>,
    /// The displays the panels cover, global points.
    covers: Vec<Frame>,
    /// Where the pointer was last looked under, and the ticks since.
    last: Option<[f64; 2]>,
    since: u32,
    /// Where the button went down, while it is: that window stays the one looked at.
    pressed: Option<[f64; 2]>,
    /// The window last found under it, its facts read once while the pointer stays on it.
    known: Option<ScreenWindow>,
    /// The window whose facts are being read (id, frame).
    asking: Option<(u32, Frame)>,
    /// Raised windows (a clear helper, a pill) that cannot be read or a rule ignores: looked through.
    passed: Vec<u32>,
    /// The panels' clicks, carried out on the next tick in the main window: a panel
    /// closes with the take, and what it started must not end with it.
    queued: Vec<Input>,
    /// The wheel turned over the panels, in points: for the app under them.
    wheel: Option<[f32; 2]>,
    through: Option<Through>,
    /// When the last scroll ended, and the last read was asked; the reads not yet answered.
    settled: Option<Instant>,
    asked: Option<Instant>,
    reads: u32,
    /// Counts the modes started: an answer of an earlier one is dropped.
    session: u64,
    /// What the panels last drew: the outline, and whether it read, built or refined.
    drawn: (Option<Frame>, bool, bool, bool, Option<[f64; 2]>),
    pub(crate) fixture: Option<Vec<FixtureWindow>>,
    /// A take of ottospace's own window waits for its picture, taken before the box opens over it.
    taking: bool,
    /// That picture (window id, PNG; none if it failed), for the take's `CommentShot`.
    preshot: Option<(u32, Option<Vec<u8>>)>,
    /// What an app's page said is under the pointer, and its pane.
    parts: Option<(PaneId, Vec<Part>)>,
}

impl Workspace {
    /// The comment button: comment mode, as the user's (`origin`). `Err`: why nothing starts.
    /// `chat`: the shown conversation's 💬, its take joins that draft.
    pub(crate) fn comment_start(
        &mut self,
        origin: Origin,
        chat: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let action = Action::CommentStart {
            draft: collect::draft_name(),
            word: collect::new_word().ok_or("comment: the system's random source could not be read")?,
            images: config::live().capture.keep_images && config::materials_dir().is_some(),
            chat,
        };
        if let Some(why) = self.model.refusal(&action, origin) {
            return Err(why.into());
        }
        self.dispatch(action, origin, window, cx);
        Ok(())
    }

    /// `Effect::CommentOverlay`: the panels and the keys of comment mode, or none.
    pub(crate) fn comment_overlay(&mut self, on: bool, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_none() {
            hotkey::comment_keys(on);
            if !on {
                ottospace_mac::cursor::restore();
            }
        }
        self.comment_through(None, cx);
        let session = self.comments.session + u64::from(on);
        let fixture = self.comments.fixture.take();
        let (panels, preshot) = (std::mem::take(&mut self.comments.panels), self.comments.preshot.take());
        self.comments = Comments { panels, session, fixture, preshot, ..Default::default() };
        self.comments.covers = self.comment_covers();
        self.sync_comment_panels(true, cx);
    }

    /// The displays a panel covers: each while the mode is on; none in a test run.
    fn comment_covers(&self) -> Vec<Frame> {
        match self.model.comment.is_some() && std::env::var_os("OTTOSPACE_E2E").is_none() {
            true => self.model.displays().iter().map(|display| display.frame).collect(),
            false => Vec::new(),
        }
    }

    /// Opens, moves, draws again or closes the panels, as the displays covered say.
    fn sync_comment_panels(&mut self, redraw: bool, cx: &mut Context<Self>) {
        let wanted = self.comments.covers.len().max(self.comments.panels.len());
        self.comments.panels.resize_with(wanted, float_panel::Panel::default);
        for at in 0..wanted {
            let want = self.comments.covers.get(at).copied();
            let slot: float_panel::Slot = |ws, at| &mut ws.comments.panels[at];
            // Over a system dialog too, so its clicks come here.
            self.comments.panels[at].level = Some(block::TOP_LAYER + 1);
            self.comments.panels[at].sync(want, redraw, at, Self::draw_comment_panel, slot, cx);
        }
    }

    /// Each tick of the main window while comment mode is on: the displays, its keys from any app
    /// and the panels' clicks, then the pointer.
    pub(crate) fn comment_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.model.comment.is_none() {
            return;
        }
        let covers = self.comment_covers();
        if covers != self.comments.covers {
            self.comments.covers = covers;
            self.sync_comment_panels(true, cx);
        }
        self.comment_scroll(window, cx);
        let key = hotkey::take_comment_key().map(|key| match key {
            CommentKey::Escape => Key::Escape,
            CommentKey::Up => Key::Up,
            CommentKey::Down => Key::Down,
        });
        let queued = std::mem::take(&mut self.comments.queued);
        for input in key.map(Input::Key).into_iter().chain(queued) {
            self.comment_input(input, window, cx);
        }
        // The panels never make ottospace the active app: their own cursor would not show.
        if self.model.comment.is_some() && std::env::var_os("OTTOSPACE_E2E").is_none() {
            ottospace_mac::cursor::cross();
        }
        // Then where the pointer is: after a button let go (its release may not be here yet), its
        // move since is no drag.
        let down = self.comments.through.as_ref().map(|through| through.down);
        let let_go = self.comments.pressed.is_some() && !down.unwrap_or_else(ottospace_mac::input::left_button_down);
        // What scrolls is outlined once it stops.
        let scrolls = down == Some(false);
        if self.model.comment.is_some() && !let_go && !scrolls && std::env::var_os("OTTOSPACE_E2E").is_none() {
            let at = ottospace_mac::wheel::pointer();
            self.comment_input(Input::At([at.x, at.y]), window, cx);
        }
    }

    /// A scroll goes to the app under the panels: they let the pointer through until it stops, a click
    /// meanwhile still comment mode's.
    fn comment_scroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wheel = self.comments.wheel.take().filter(|_| self.comments.pressed.is_none() && !self.comments.taking);
        if wheel.is_some() && self.comments.through.is_none() {
            // No guard, no way through: a click could press what is under the pointer.
            let Some(guard) = Guard::start() else { return };
            self.comment_through(Some(Through { guard, scrolled: Instant::now(), down: false }), cx);
            // What was outlined moves: looked for and read again after.
            let at = ottospace_mac::wheel::pointer();
            self.dispatch(Action::CommentPoint { at: [at.x, at.y], window: None }, Origin::User, window, cx);
            self.comments.last = None;
            self.comment_drawn(cx);
        }
        let Some(through) = &mut self.comments.through else { return };
        let lapsed = through.hear(&mut self.comments.queued);
        if lapsed || (!through.down && through.scrolled.elapsed() >= SCROLLED) {
            self.comments.settled = Some(Instant::now());
            return self.comment_through(None, cx);
        }
        // This one the panels took: sent again, now that they let it through.
        if let Some([dx, dy]) = wheel {
            cx.defer(move |_| {
                ottospace_mac::wheel::scroll(ottospace_mac::wheel::pointer(), dx.round() as i32, dy.round() as i32)
            });
        }
    }

    /// The panels let the pointer through, or take it again.
    fn comment_through(&mut self, through: Option<Through>, cx: &mut Context<Self>) {
        let on = through.is_some();
        let was = std::mem::replace(&mut self.comments.through, through);
        if was.is_some() == on {
            return;
        }
        let panels: Vec<_> = self.comments.panels.iter().filter_map(|panel| panel.handle()).collect();
        let (ws, session) = (cx.entity().downgrade(), self.comments.session);
        cx.defer(move |cx| {
            for panel in panels {
                let _ = panel.update(cx, |_, window, _| {
                    if let Some(view) = ns_view(window) {
                        // SAFETY: GPUI's own view of a live window, on the main thread.
                        unsafe { ottospace_mac::window::click_through(view, on) };
                    }
                });
            }
            // The guard goes once the panels take clicks again; one it kept meanwhile is not lost.
            let Some(mut was) = was else { return };
            let _ = ws.update(cx, |ws, cx| {
                if ws.comments.session == session && ws.model.comment.is_some() {
                    was.hear(&mut ws.comments.queued);
                    cx.notify();
                }
            });
        });
    }

    /// The user's hand in comment mode: the pointer, a key, a click, a drag.
    pub(crate) fn comment_input(&mut self, input: Input, window: &Window, cx: &mut Context<Self>) {
        // The take under way is of what was let go on: the pointer goes on without it.
        if self.comments.taking && !matches!(input, Input::Key(Key::Escape) | Input::Click(Click::Right)) {
            return;
        }
        match (input, self.comments.pressed) {
            (Input::Press(at), _) => {
                self.comments.pressed = None;
                // A new drag: one whose release was lost holds its window no more.
                self.dispatch(Action::CommentDraw { from: at, to: at }, Origin::User, window, cx);
                self.comment_input(Input::At(at), window, cx);
                self.comments.pressed = Some(at);
                return;
            }
            (Input::At(to) | Input::Release(to), Some(from)) => {
                self.comments.pressed = None;
                self.comment_input(Input::At(from), window, cx);
                self.dispatch(Action::CommentDraw { from, to }, Origin::User, window, cx);
                self.comment_drawn(cx);
                match input {
                    Input::Release(_) => self.comment_input(Input::Click(Click::Left), window, cx),
                    _ => self.comments.pressed = Some(from),
                }
                return;
            }
            _ => {}
        }
        // A click takes what is under it now: a dialog may have come over a still pointer.
        if input == Input::Click(Click::Left)
            && let Some(at) = self.comments.last.take()
        {
            self.comment_input(Input::At(at), window, cx);
        }
        if input == Input::Click(Click::Left)
            && !config::live().capture.ax
            && self.model.comment.as_ref().is_some_and(|c| c.window().is_none())
        {
            self.error = Some("comment: reading other apps' windows is off (\"capture\": {\"ax\": false})".into());
        }
        let action = match input {
            // A drag stays on the window it began on.
            Input::At(_) if self.model.comment.as_ref().is_some_and(|c| c.drawing()) => return,
            Input::At(at) => {
                self.comments.since += 1;
                if self.comments.last == Some(at) && self.comments.since < LOOK_AGAIN && !self.read_due() {
                    return;
                }
                (self.comments.last, self.comments.since) = (Some(at), 0);
                let mut under = self.window_under(at, window, cx);
                if let Some(under) = under.as_mut().filter(|_| !self.comment_designs() && self.read_due()) {
                    under.live = true;
                }
                Action::CommentPoint { at, window: under }
            }
            Input::Key(Key::Escape) | Input::Click(Click::Right) => Action::CommentEnd,
            Input::Key(Key::Up) => Action::CommentWiden,
            Input::Key(Key::Down) => Action::CommentNarrow,
            Input::Press(_) | Input::Release(_) => return,
            // Design's is of ottospace's own window alone: no picture, no rules to ask again.
            Input::Click(Click::Left) if self.comment_designs() => Action::CommentTake,
            Input::Click(Click::Left) => match self.own_outlined() {
                Some(own) if std::env::var_os("OTTOSPACE_E2E").is_none() => return self.own_take(own, window, cx),
                None if std::env::var_os("OTTOSPACE_E2E").is_none() => return self.sure_take(window, cx),
                _ => Action::CommentTake,
            },
        };
        self.dispatch(action, Origin::User, window, cx);
        self.comment_drawn(cx);
    }

    /// Comment mode is Design's: another app's window is never marked `live`, so never read.
    fn comment_designs(&self) -> bool {
        self.model.comment.as_ref().is_some_and(|comment| comment.design.is_some())
    }

    /// Whether the window under the pointer is to be read again. A made-up one never moves.
    fn read_due(&self) -> bool {
        let soon = self.comments.settled.is_some_and(|settled| settled.elapsed() < SETTLES);
        let every = if soon { READ_SOON } else { READ_AGAIN };
        let real = std::env::var_os("OTTOSPACE_E2E").is_none();
        let kept = self.model.comment.as_ref().and_then(|c| c.window()).is_some_and(|under| !under.ignored);
        real && kept && self.comments.reads == 0 && self.comments.asked.is_some_and(|asked| asked.elapsed() >= every)
    }

    /// ottospace's own window, if the outline is on it: its id and size in points.
    fn own_outlined(&self) -> Option<(u32, [f64; 2])> {
        let outline = self.model.comment.as_ref()?.outline.as_ref()?;
        let known = self.comments.known.as_ref().filter(|k| k.id == outline.window && k.live)?;
        Some((known.id, [known.frame.w, known.frame.h]))
    }

    /// A click, or a drag's end, on another app's window: the rules are asked once more, as its title may
    /// be another since it was read; then the take. Ignored now, or not known: nothing is taken.
    fn sure_take(&mut self, window: &Window, cx: &mut Context<Self>) {
        let comment = self.model.comment.as_ref();
        let under = comment.filter(|c| c.outline.is_some()).and_then(|c| c.window()).cloned();
        let Some(under) = under else {
            self.dispatch(Action::CommentTake, Origin::User, window, cx);
            return self.comment_drawn(cx);
        };
        self.comments.taking = true;
        let listed = Listed { id: under.id, pid: under.pid, layer: 0, frame: under.frame };
        let work = cx.background_executor().spawn(async move { allowed(listed) });
        let session = self.comments.session;
        cx.spawn_in(window, async move |this, cx| {
            let now = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.comments.session != session || this.model.comment.is_none() {
                    return;
                }
                this.comments.taking = false;
                let sure = matches!(now, Ok(Some(_)));
                this.comment_now(
                    now.map_or_else(|under| under, |now| now.unwrap_or(ScreenWindow { ignored: true, ..under })),
                    window,
                    cx,
                );
                if sure {
                    this.dispatch(Action::CommentTake, Origin::User, window, cx);
                    this.comment_drawn(cx);
                }
            });
        })
        .detach();
    }

    /// A click on ottospace's own window: its picture first, then the take, so the box that opens
    /// with the take is not in it.
    fn own_take(&mut self, (id, [w, h]): (u32, [f64; 2]), window: &Window, cx: &mut Context<Self>) {
        self.comments.taking = true;
        let scale = f64::from(window.scale_factor());
        let (pw, ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        let work = cx.background_executor().spawn(async move {
            let rgba = ottospace_mac::capture::window_rgba(id, pw, ph).ok()?;
            ottospace_mac::image::png_from_rgba(pw, ph, &rgba)
        });
        let session = self.comments.session;
        cx.spawn_in(window, async move |this, cx| {
            let png = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.comments.session != session || this.model.comment.is_none() {
                    return;
                }
                this.comments.taking = false;
                this.comments.preshot = Some((id, png));
                this.dispatch(Action::CommentTake, Origin::User, window, cx);
                this.comments.preshot = None;
                this.comment_drawn(cx);
            });
        })
        .detach();
    }

    /// The outline moved: the panels draw it again.
    pub(crate) fn comment_drawn(&mut self, cx: &mut Context<Self>) {
        let comment = self.model.comment.as_ref();
        let outline = comment.and_then(|c| c.outline.as_ref()).map(|o| o.frame);
        let state = |f: fn(&ottospace_core::model::comment::Comment) -> bool| comment.is_some_and(f);
        // While refining, the pointer too: its 🧐 follows it.
        let pointer = self.comments.last.filter(|_| state(|c| c.refining));
        let drawn = (outline, state(|c| c.reading), state(|c| c.building), state(|c| c.refining), pointer);
        if drawn != self.comments.drawn && comment.is_some() {
            self.comments.drawn = drawn;
            self.sync_comment_panels(true, cx);
        }
        cx.notify();
    }

    /// The frontmost window, dialog or panel under `at` (ottospace's own main window and those of the second
    /// display too, never another of its own), with its app, title and whether the window rules leave it alone. Another app's
    /// facts are read once while the pointer stays on it, off this thread: none meanwhile.
    fn window_under(&mut self, at: [f64; 2], window: &Window, cx: &mut Context<Self>) -> Option<ScreenWindow> {
        let own = std::process::id() as i32;
        let main = own_window(window);
        // A test run lists no screen: its own window behind the made-up ones, from 0, 0.
        let test = main.map(|id| {
            let size = window.viewport_size();
            let frame = Frame::new(0., 0., f64::from(f32::from(size.width)), f64::from(f32::from(size.height)));
            Listed { id, pid: own, layer: 0, frame }
        });
        let mut listed: Vec<Listed> = match &self.comments.fixture {
            Some(windows) => {
                let listed = |w: &FixtureWindow| Listed { id: w.id, pid: FIXTURE_PID, layer: 0, frame: w.frame };
                windows.iter().map(listed).chain(test).collect()
            }
            None if std::env::var_os("OTTOSPACE_E2E").is_some() => test.into_iter().collect(),
            None => screen::windows(),
        };
        listed.retain(|w| w.layer == 0 || !self.comments.passed.contains(&w.id));
        let displays: Vec<Frame> = self.model.displays().iter().map(|display| display.usable()).collect();
        let (beside, through) = self.side_rail_numbers(cx);
        listed.retain(|w| !through.contains(&w.id));
        let picked: Vec<u32> = main.into_iter().chain(beside).collect();
        let found = block::front_at(&listed, at, own, &picked, &displays);
        // The code backdrop is under its display's menu bar and Dock: a point on those is not on it.
        let backdrop = |w: &Listed| w.pid == own && w.layer <= 0 && main != Some(w.id);
        let found = found.filter(|w| !backdrop(w) || displays.iter().any(|d| d.contains(at[0], at[1])));
        let same = |k: &ScreenWindow| found.is_some_and(|f| k.id == f.id && k.frame == f.frame);
        // Off it, its facts are read again on the way back: its title may have changed.
        if !self.comments.known.as_ref().is_some_and(same) {
            self.comments.known = None;
        }
        let found = found?;
        if let Some(known) = &self.comments.known {
            return Some(known.clone());
        }
        // ottospace's own: its tree is what it drew (`own_tree`), never read through accessibility.
        if found.pid == own {
            let facts = rules::Facts {
                app: "ottospace",
                bundle: None,
                title: "",
                subrole: "AXStandardWindow",
                identifier: None,
            };
            let ignored = rules::ignores(&config::live().windows, &facts);
            // Told apart from the main window in the brief.
            let title = if main == Some(found.id) { "" } else { "The second display" };
            let source = Source::App { name: "ottospace".into(), bundle: None, title: title.into() };
            let (id, frame, family) = (found.id, found.frame, Family::AppKit);
            let under = ScreenWindow { id, pid: own, frame, source, ignored, family, live: true, own: true };
            self.comments.known = Some(under.clone());
            return Some(under);
        }
        // Another app's is read through accessibility: off, only ottospace's own is pointed at.
        if self.comments.fixture.is_none() && !config::live().capture.ax {
            return None;
        }
        if let Some(windows) = &self.comments.fixture {
            let w = windows.iter().find(|w| w.id == found.id)?;
            let source = Source::App { name: w.app.clone(), bundle: None, title: w.title.clone() };
            let family = if w.filled.is_some() { Family::Electron } else { Family::AppKit };
            let under = ScreenWindow {
                id: w.id,
                pid: found.pid,
                frame: w.frame,
                source,
                ignored: false,
                family,
                live: false,
                own: false,
            };
            self.comments.known = Some(under.clone());
            return Some(under);
        }
        if self.comments.asking != Some((found.id, found.frame)) {
            self.comments.asking = Some((found.id, found.frame));
            let session = self.comments.session;
            let work = cx.background_executor().spawn(async move { read_under(found) });
            cx.spawn_in(window, async move |this, cx| {
                let (under, read) = work.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let wanted = this.comments.asking == Some((under.id, under.frame));
                    if this.comments.session != session || !wanted || this.model.comment.is_none() {
                        return;
                    }
                    this.comments.asking = None;
                    match read {
                        // A busy app did not say which window: not taken, nor seen through; asked at the next look.
                        Read::Part if under.ignored => return,
                        _ if found.layer > 0 && (read == Read::No || under.ignored) => {
                            this.comments.passed.push(under.id)
                        }
                        _ => this.comments.known = Some(under),
                    }
                    // Looked at again now, with its facts.
                    this.comments.since = LOOK_AGAIN;
                    if let Some(at) = this.comments.last.take() {
                        this.comment_input(Input::At(at), window, cx);
                    }
                });
            })
            .detach();
        }
        None
    }

    /// `Effect::CommentRead`: the window's tree, read off the main thread with the read-only
    /// reader, answered as `Action::CommentTree`. A failed read answers an empty tree: nothing
    /// to pick, and the mode is not left reading.
    pub(crate) fn comment_read(&mut self, id: u32, pid: i32, read: u64, window: &Window, cx: &mut Context<Self>) {
        // A made-up window's filled tree once its made-up mode filled.
        let filled = self.model.ax_mode.app(pid).is_some_and(|app| app.filled);
        let own = self.comments.known.as_ref().filter(|k| k.id == id && k.live);
        let frame = self.comments.known.as_ref().filter(|k| k.id == id).map_or(Frame::default(), |k| k.frame);
        let listed = Listed { id, pid, layer: 0, frame };
        let fixture = match own {
            Some(known) => Some(Some(match self.side_rail_numbered(id, cx) {
                Some((of, code)) => self.beside_tree(known.frame, of, code),
                None => self.own_tree(known.frame, window),
            })),
            None => self.comments.fixture.as_ref().map(|windows| {
                let w = windows.iter().find(|w| w.id == id)?;
                Some(w.filled.clone().filter(|_| filled).unwrap_or_else(|| w.tree.clone()))
            }),
        };
        // Of one read before: a busy app's part of a tree is no better than the one held.
        let again = self.model.comment.as_ref().is_some_and(|c| c.has_tree());
        let session = self.comments.session;
        self.comments.asked = Some(Instant::now());
        self.comments.reads += 1;
        let work = cx.background_executor().spawn(async move {
            let started = std::time::Instant::now();
            let tree = match fixture {
                Some(tree) => tree.map(|root| (None, root, false)),
                None => {
                    // Its title may be another since it was last looked at (a tab, a chat): the rules are
                    // asked before the read, and after it, or its tree is dropped.
                    if allowed(listed)?.is_none() {
                        return Ok(None);
                    }
                    let read = ax_debug::read_window(pid, id).ok();
                    let cut = read.as_ref().map(|(_, tree)| tree.truncated);
                    let truncated = cut.is_some_and(|cut| cut.depth || cut.nodes || cut.timeout);
                    let fields = serde_json::json!({
                        "ok": read.is_some(),
                        "nodes": read.as_ref().map_or(0, |(_, tree)| tree.count),
                        "ms": started.elapsed().as_millis() as u64,
                        "truncated": truncated,
                    });
                    crate::event_log::event("comment_read", fields);
                    let under = allowed(listed)?;
                    let busy = read.as_ref().is_none_or(|(_, tree)| tree.truncated.timeout);
                    if busy && again {
                        return Ok(None);
                    }
                    under.zip(read).map(|(under, (_, tree))| (Some(under), tree.root, truncated))
                }
            };
            Ok(tree)
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer: Result<Option<(Option<ScreenWindow>, Node, bool)>, ScreenWindow> = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.comments.session != session {
                    return;
                }
                this.comments.reads = this.comments.reads.saturating_sub(1);
                match answer {
                    // Not read again (a busy app): what was read of it before stays.
                    Ok(None) if this.model.comment.as_ref().is_some_and(|c| c.has_tree()) => {}
                    Ok(tree) => {
                        // Not read is not the same as nothing there: a box drawn on it says its text is cut.
                        let (under, root, truncated) = tree.unwrap_or_else(|| (None, Node::default(), true));
                        if let Some(under) = under {
                            this.comment_now(under, window, cx);
                        }
                        let action = Action::CommentTree { window: id, read, root, truncated };
                        this.dispatch(action, Origin::System, window, cx);
                        this.comment_drawn(cx);
                    }
                    Err(under) => this.comment_now(under, window, cx),
                }
            });
        })
        .detach();
    }

    /// The window under the pointer, or a drag's, as it is now: its title may be new. Ignored now, or
    /// it may be, what was read of it goes, a drag on it too, and its facts are asked anew.
    fn comment_now(&mut self, under: ScreenWindow, window: &Window, cx: &mut Context<Self>) {
        let known = self.comments.known.take_if(|k| k.id == under.id);
        if self.model.comment.as_ref().and_then(|c| c.window()).is_none_or(|w| w.id != under.id) {
            return;
        }
        match under.ignored {
            true => (self.comments.pressed, self.comments.since) = (None, LOOK_AGAIN),
            false => self.comments.known = known.map(|_| under.clone()),
        }
        let at = self.comments.last.unwrap_or_default();
        self.dispatch(Action::CommentPoint { at, window: Some(under) }, Origin::User, window, cx);
        self.comment_drawn(cx);
        cx.notify();
    }

    /// App pane `pane`'s page says what is under the pointer: something else, and it is looked at again.
    pub(crate) fn comment_parts(&mut self, pane: PaneId, parts: &[Part], window: &Window, cx: &mut Context<Self>) {
        if self.model.comment.is_none()
            || self.comments.parts.as_ref().is_some_and(|(of, had)| *of == pane && had == parts)
        {
            return;
        }
        self.comments.parts = Some((pane, parts.to_vec()));
        if self.comments.pressed.is_none()
            && let Some(at) = self.comments.last.take()
        {
            self.comment_input(Input::At(at), window, cx);
        }
    }

    /// ottospace's own window's tree, from what it drew last: each pane (not an app's window: that is
    /// its app's), a page of the user's own apps by its elements under the pointer, a viewed file's rows
    /// or blocks on show and a terminal's rows, each with its text, and the controls by id. `frame`: the
    /// window's, global points.
    fn own_tree(&self, frame: Frame, window: &Window) -> Node {
        // Window points from the content's top left; the window's frame may hold a title bar above.
        let top = frame.h - f64::from(f32::from(window.viewport_size().height));
        let part = |role: &str, b, value, description| own_part([frame.x, frame.y + top], role, b, value, description);
        // Panes, then controls, then what panes show: of two the same size, the one listed first holds
        // the other (a pane's own control round its rows).
        let (mut parts, mut inside) = (Vec::new(), Vec::new());
        // Zoomed out, panes' last bounds are stale; an open side overlay hides what is under it.
        let panes = if self.model.zoom.is_some() { Vec::new() } else { self.model.drawn_panes() };
        let marks = self.marks.borrow();
        let covers: Vec<Bounds<Pixels>> = [true, false]
            .into_iter()
            .filter(|left| self.slides.open(*left))
            .filter_map(|left| marks.get(&Mark::Overlay(left)).copied())
            .collect();
        let shows = |b: &Bounds<Pixels>| !covers.iter().any(|c| c.intersects(b));
        let covered = self.comments.last.is_some_and(|[x, y]| {
            self.over_overlay(gpui::point(gpui::px((x - frame.x) as f32), gpui::px((y - frame.y - top) as f32)))
        });
        for id in panes {
            let (Some(pane), Some(cell)) = (self.model.pane(id), self.cells.get(&id)) else { continue };
            let bounds = cell.get();
            let name = match &pane.kind {
                Kind::App { .. } => continue,
                Kind::File { path } => Some(viewer::name_and_dir(path).0),
                _ => None,
            };
            // Under what the pointer is on (a sidebar, the drawer), it is not what is pointed at.
            let mut group = part("AXGroup", bounds, None, (!covered).then(|| format!("pane {id}")));
            group.title = name;
            parts.push(group);
            if let Kind::Page { page: Page::App { id: app } } = &pane.kind
                && let Some([x, y, w, h]) = self.web.applet_bounds(id).map(|b| rect(b).map(f64::from))
                && let Some([px, py]) = self.comments.last
            {
                let page = Frame::new(frame.x + x, frame.y + top + y, w, h);
                if page.contains(px, py) && !covered {
                    // Asked what is there, for the next look (`comment_parts`).
                    self.web.applet_run(id, &format!("window.__ottoAt?.({}, {})", px - page.x, py - page.y));
                    let file = self.applet_file(app);
                    let said = self.comments.parts.as_ref().filter(|(of, _)| *of == id);
                    inside.extend(said.into_iter().flat_map(|(_, said)| said).filter_map(|p| p.node(&file, id, &page)));
                }
            }
            let viewed = self.viewer_parts(id).into_iter().filter(|(_, b, _)| shows(b));
            inside.extend(viewed.map(|(role, b, text)| part(role, b, Some(text), None)));
            if let Some(terminal) = self.terminals.get(&id) {
                inside.push(part("AXList", bounds, None, None));
                let row = self.cell.height;
                for (n, line) in terminal.lines().into_iter().enumerate() {
                    let at = Bounds::new(
                        bounds.origin + gpui::point(px(0.), row * n as f32),
                        gpui::size(bounds.size.width, row),
                    );
                    let at = at.intersect(&bounds);
                    if shows(&at) {
                        inside.push(part("AXRow", at, Some(line), None));
                    }
                }
            }
        }
        // An app's pane is no control round its page's parts: they would never be the one picked.
        let page = self.comments.parts.as_ref().map(|(pane, _)| format!("pane:{pane}"));
        for (id, b) in self.controls.drawn_with("").into_iter().filter(|(id, _)| page.as_ref() != Some(id)) {
            parts.push(own_control([frame.x, frame.y + top], &id, b));
        }
        // The second display's code view, where this window draws it: its diff's rows.
        let code = self.model.code_here() || std::env::var_os("OTTOSPACE_E2E").is_some();
        if code {
            inside.extend(self.rail_diff_rows([frame.x, frame.y + top], shows));
        }
        parts.extend(inside);
        block::nest(Node { role: "AXWindow".into(), frame: Some(frame), ..Node::default() }, parts)
    }

    /// The tree of the second display's window `of`, as `own_tree`: its controls, and the code view's (`code`)
    /// diff by its rows. `frame`: the window's, global points.
    fn beside_tree(&self, frame: Frame, of: gpui::WindowId, code: bool) -> Node {
        let at = [frame.x, frame.y];
        let mut parts = Vec::new();
        // All of it, where nothing smaller is: its city has no parts.
        if let Some(room) = self.model.side_rail_code_room().filter(|_| code) {
            let of = |x: f64| px(x as f32);
            let room = Bounds::new(gpui::point(of(room.x), of(room.y)), gpui::size(of(room.w), of(room.h)));
            // Or the pane moved there.
            let id = self.model.stage().map_or("side-rail:code-view".into(), |pane| format!("pane:{pane}"));
            parts.push(own_control(at, &id, room));
        }
        parts.extend(self.controls.drawn_beside(of).into_iter().map(|(id, b)| own_control(at, &id, b)));
        if code {
            parts.extend(self.rail_diff_rows(at, |_| true));
        }
        block::nest(Node { role: "AXWindow".into(), frame: Some(frame), ..Node::default() }, parts)
    }

    /// The rows of the code view's diff that `shows` lets through, while it is drawn. `at`: its window's top left,
    /// global points.
    fn rail_diff_rows(&self, at: [f64; 2], shows: impl Fn(&Bounds<Pixels>) -> bool) -> Vec<Node> {
        let rows = if self.rail_diff_drawn() { self.viewer_parts(RAIL) } else { Vec::new() };
        let rows = rows.into_iter().filter(|(_, b, _)| shows(b));
        rows.map(|(role, b, text)| own_part(at, role, b, Some(text), None)).collect()
    }

    /// `Effect::CommentShot`: one picture of window `id` (ScreenCaptureKit, that window alone),
    /// held for the box's pill and kept in the draft's folder; answered as `CaptureTaken`. A
    /// test run takes none. If its draft or the capture is gone by then, what was written goes.
    pub(crate) fn comment_shot(
        &mut self,
        draft: &str,
        n: u32,
        id: u32,
        [w, h]: [f64; 2],
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scale = f64::from(window.scale_factor());
        let (pw, ph) = ((w * scale).round().max(1.0) as usize, (h * scale).round().max(1.0) as usize);
        let images = self.model.capture.as_ref().is_some_and(|bar| bar.images);
        let dir = collect::draft_dir(draft).filter(|_| images);
        let real = std::env::var_os("OTTOSPACE_E2E").is_none();
        // ottospace's own window: the picture taken before the box opened over it.
        let pre = self.comments.preshot.take().filter(|(of, _)| *of == id).map(|(_, png)| png);
        let work = cx.background_executor().spawn(async move {
            let png = match pre {
                Some(png) => png?,
                None => real.then(|| picture_of(id, pw, ph)).flatten()?,
            };
            let failed = dir.as_ref().and_then(|dir| config::write_private(dir, &format!("{n}.png"), &png).err());
            Some((png, dir, failed))
        });
        let draft = draft.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let shot = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let current =
                    this.model.capture.as_ref().is_some_and(|bar| bar.draft == draft && bar.material(n).is_some());
                if !current {
                    // Too late: the draft was cancelled or filed, or the capture taken out.
                    if let Some(dir) = shot.and_then(|(_, dir, _)| dir) {
                        let _ = std::fs::remove_file(dir.join(format!("{n}.png")));
                        let _ = std::fs::remove_dir(dir); // only if that left it empty
                    }
                    return;
                }
                let picture = shot.is_some();
                if let Some((png, _, failed)) = shot {
                    let png = Some(collect::png_image(png));
                    this.shots.insert(n, collect::Shot { frozen: collect::Frozen::Blank, png, scale });
                    if let Some(err) = failed {
                        this.error = Some(format!("comment: could not keep the picture: {err}"));
                    }
                }
                let taken = Action::CaptureTaken { draft, material: n, picture, stale: false };
                this.dispatch(taken, Origin::System, window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// `Effect::CommentPicture`: window `id`'s picture (as `comment_shot`, in points: it goes to an
    /// agent, at most `MAX_PASTED`), `rect` boxed on it, kept in the private images folder with
    /// `note` beside it, then offered to the core for `chat`'s draft. A test run's is a blank one.
    pub(crate) fn comment_picture(
        &mut self,
        chat: &Subject,
        id: u32,
        [w, h]: [f64; 2],
        rect: [f64; 4],
        note: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (dir, name) = (crate::conversation::real_images_dir(), crate::conversation::new_image_id());
        let (Some(dir), Some(image)) = (dir, name.and_then(|name| Pasted::comment(&name, "png"))) else {
            return self.comment_pictured(chat.clone(), Err("there is no private images folder"), window, cx);
        };
        let (pw, ph) = (w.round().max(1.0) as usize, h.round().max(1.0) as usize);
        let real = std::env::var_os("OTTOSPACE_E2E").is_none();
        let pre = self.comments.preshot.take().filter(|(of, _)| *of == id).map(|(_, png)| png);
        let (chat, note) = (chat.clone(), note.to_string());
        let work = cx.background_executor().spawn(async move {
            let png = match pre {
                Some(png) => png,
                None if real => picture_of(id, pw, ph),
                None => ottospace_mac::image::png_from_rgba(pw, ph, &vec![0x30; pw * ph * 4]),
            };
            let shape = ottospace_core::capture::Shape::Box { rect };
            let drawn =
                png.and_then(|png| ottospace_mac::image::annotate(&png, &[shape], crate::look::hex(theme::SNEAK), 1.0));
            let drawn =
                drawn.filter(|png| crate::conversation::fitting(png, crate::conversation::MAX_PASTED).is_some());
            let kept = drawn.ok_or("no picture of the window could be taken").and_then(|png| {
                let file = image.note_file().ok_or("no note")?;
                config::write_private(&dir, &file, note.as_bytes()).map_err(|_| "its note could not be kept")?;
                config::write_private(&dir, &image.file(), &png).map_err(|_| {
                    let _ = std::fs::remove_file(dir.join(&file));
                    "its picture could not be kept"
                })
            });
            kept.map(|()| image)
        });
        cx.spawn_in(window, async move |this, cx| {
            let kept = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.comment_pictured(chat, kept, window, cx);
            });
        })
        .detach();
    }

    /// `Effect::CommentPicture`'s answer: the picture kept, or why not; either way its draft stops
    /// waiting for it.
    fn comment_pictured(&mut self, chat: Subject, kept: Result<Pasted, &str>, window: &Window, cx: &mut Context<Self>) {
        if let Err(why) = &kept {
            self.error = Some(format!("comment: {why}"));
        }
        drop(self.dispatch(Action::CommentPictured { chat, image: kept.ok() }, Origin::System, window, cx));
        cx.notify();
    }

    /// The composer's 💬 shows: `subject`'s agent takes images here.
    pub(crate) fn composer_comments(&self, subject: &Subject) -> bool {
        self.model.chat_room(subject) != Err(ottospace_core::model::chat::IMAGES_NOT_HERE)
    }

    /// A panel's click, for the main window's next tick.
    fn comment_queue(&mut self, input: Input, cx: &mut Context<Self>) {
        self.comments.queued.push(input);
        cx.notify();
    }

    /// A panel over display `at`: a faint wash, the outline of the block a click takes, and
    /// on the main display what the keys do. A click takes it, a drag takes the box drawn, a right
    /// click or Esc ends, a scroll is the app's under it.
    fn draw_comment_panel(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(cover) = self.comments.covers.get(at).copied() else { return div().into_any_element() };
        // Drawn from where the panel is, not where it was asked to be: macOS may keep a window
        // below the menu bar, and an outline from the display's top would sit that much low.
        // SAFETY: GPUI's own view of this panel, on the main thread.
        let placed = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::placement(view) });
        let origin = placed.map_or(cover, |placed| placed.window);
        let outline = self.model.comment.as_ref().and_then(|c| c.outline.as_ref()).map(|o| o.frame);
        let outline = outline.filter(|f| f.intersects(&cover)).map(|f| {
            let (x, y) = ((f.x - origin.x) as f32, (f.y - origin.y) as f32);
            div()
                .absolute()
                .left(px(x - 2.))
                .top(px(y - 2.))
                .w(px(f.w as f32 + 4.))
                .h(px(f.h as f32 + 4.))
                .rounded(px(theme::RADIUS_SM))
                .border_2()
                .border_color(rgb(theme::PRIMARY))
                .bg(rgba((crate::look::hex(theme::PRIMARY) << 8) | 0x1a))
        });
        let comment = self.model.comment.as_ref();
        let reading = comment.is_some_and(|c| c.reading);
        let refining = comment.is_some_and(|c| c.refining);
        // Drawn on the user's screen only: the app's name is never in the state.
        let app = self.comments.known.as_ref().map(|known| known.source.name());
        let app = app.unwrap_or_else(|| "the app".into());
        let words: String = match (refining, reading) {
            (true, _) => format!("Comment · 🧐 {app}"),
            (false, true) => "Comment · reading…".into(),
            (false, false) => "Comment · click a block or drag a box · ↑↓ size · Esc".into(),
        };
        // While its tree is refined, in place of an outline that would be wrong: the window under
        // the pointer framed, dashed, and a 🧐 beside the pointer.
        let window = self.comments.known.as_ref().map(|known| known.frame).filter(|_| refining);
        let frame = window.filter(|f| f.intersects(&cover)).map(|f| {
            div()
                .absolute()
                .left(px((f.x - origin.x) as f32))
                .top(px((f.y - origin.y) as f32))
                .w(px(f.w as f32))
                .h(px(f.h as f32))
                .rounded(px(theme::RADIUS_SM))
                .border_2()
                .border_dashed()
                .border_color(rgb(theme::PRIMARY))
        });
        let inside = |[x, y]: [f64; 2]| x >= cover.x && x < cover.x + cover.w && y >= cover.y && y < cover.y + cover.h;
        let monocle = self.comments.last.filter(|at| refining && inside(*at)).map(|[x, y]| {
            // Below right of the pointer; flipped to its other side near the display's edge.
            const ROOM: f64 = 40.;
            let x = (if x + 14. + ROOM > cover.x + cover.w { x - 14. - ROOM } else { x + 14. }) - origin.x;
            let y = (if y + 10. + ROOM > cover.y + cover.h { y - 10. - ROOM } else { y + 10. }) - origin.y;
            div().absolute().left(px(x as f32)).top(px(y as f32)).text_xl().child("🧐")
        });
        let on_screen =
            move |p: Point<Pixels>| [origin.x + f64::from(f32::from(p.x)), origin.y + f64::from(f32::from(p.y))];
        let release = move |this: &mut Self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>| {
            this.comment_queue(Input::Release(on_screen(e.position)), cx)
        };
        let pill = (at == 0).then(|| {
            div().absolute().top(px(12.)).w_full().flex().justify_center().child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(rgb(theme::RAISED))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(theme::TEXT))
                    .child(words),
            )
        });
        div()
            .id(("comment-panel", at))
            .size_full()
            .relative()
            .bg(rgba(0x0000_0008))
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.comment_queue(Input::Press(on_screen(e.position)), cx)
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(release))
            // Let go over another display: macOS still tells the panel pressed.
            .on_mouse_up_out(MouseButton::Left, cx.listener(release))
            // With ⌃ held GPUI calls it the right button's. With no drag it does nothing.
            .on_mouse_up(MouseButton::Right, cx.listener(release))
            .on_mouse_up_out(MouseButton::Right, cx.listener(release))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.comment_queue(Input::Click(Click::Right), cx)),
            )
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                let by = event.delta.pixel_delta(px(16.));
                let (dx, dy) = (f32::from(by.x), f32::from(by.y));
                if (dx, dy) != (0., 0.) && !ottospace_mac::wheel::sent_again() {
                    let [x, y] = this.comments.wheel.unwrap_or_default();
                    this.comments.wheel = Some([x + dx, y + dy]);
                    cx.notify();
                }
            }))
            .children(outline)
            .children(frame)
            .children(monocle)
            .children(pill)
            .into_any_element()
    }
}

/// A window of ottospace's, by its window-server id.
pub(crate) fn own_window(window: &Window) -> Option<u32> {
    let id = ns_view(window).map(|view| unsafe { ottospace_mac::window::number(view) })?;
    u32::try_from(id).ok().filter(|id| *id > 0)
}

/// A part of ottospace's own window, for its tree: `b` in the window, whose content's top left is `at`.
fn own_part(at: [f64; 2], role: &str, b: Bounds<Pixels>, value: Option<String>, description: Option<String>) -> Node {
    let [x, y, w, h] = rect(b).map(f64::from);
    Node {
        role: role.into(),
        value: value.filter(|v| !v.trim().is_empty()),
        description,
        frame: Some(Frame::new(at[0] + x, at[1] + y, w, h)),
        ..Node::default()
    }
}

/// A control of ottospace's own window, by its id without text.
fn own_control(at: [f64; 2], id: &str, b: Bounds<Pixels>) -> Node {
    own_part(at, "AXButton", b, None, Some(format!("control {}", bug::control_id(id))))
}

/// How much of a window's title, subrole and identifier its app told.
#[derive(Clone, Copy, PartialEq)]
enum Read {
    Whole,
    /// The window is there, but one got no answer in time: which rule is for it is not known.
    Part,
    No,
}

/// A window's facts, asked now. `Err`: a rule ignores it. `None`: a busy app did not tell which window
/// it is, and a rule may ignore it.
fn allowed(listed: Listed) -> Result<Option<ScreenWindow>, ScreenWindow> {
    match read_under(listed) {
        (under, Read::Part) if under.ignored => Ok(None),
        (under, _) if under.ignored => Err(under),
        (under, _) => Ok(Some(under)),
    }
}

/// Another app's window's picture. None of one a rule ignores as it is taken: its title may be another
/// since the click.
fn picture_of(id: u32, w: usize, h: usize) -> Option<Vec<u8>> {
    let kept = || screen::windows().into_iter().find(|w| w.id == id).filter(|w| !read_under(*w).0.ignored);
    kept()?;
    let rgba = ottospace_mac::capture::window_rgba(id, w, h).ok()?;
    kept()?;
    ottospace_mac::image::png_from_rgba(w, h, &rgba)
}

/// A real window found under the pointer: its app's name, bundle and family, its title (asked with
/// a short wait), and whether a rule ignores it (or may, if not all was read).
fn read_under(found: Listed) -> (ScreenWindow, Read) {
    let (bundle, name) = ax::app_identity(found.pid);
    let name = name.or_else(|| ottospace_mac::capture::name_of(found.pid)).unwrap_or_default();
    let facts = ax::Window::find(found.pid, found.id).map(|w| {
        w.quick(|w| {
            let subrole = w.subrole_read()?.unwrap_or_else(|| "AXStandardWindow".into());
            Some((w.title_read()?.unwrap_or_default(), subrole, w.identifier_read()?))
        })
    });
    let read = match &facts {
        None => Read::No,
        Some(None) => Read::Part,
        Some(Some(_)) => Read::Whole,
    };
    let facts = facts.flatten();
    let (title, subrole, identifier) = facts.unwrap_or_default();
    let window = rules::Facts {
        app: &name,
        bundle: bundle.as_deref(),
        title: &title,
        subrole: &subrole,
        identifier: identifier.as_deref(),
    };
    let ignores = if read == Read::Whole { rules::ignores } else { rules::may_ignore };
    let ignored = ignores(&config::live().windows, &window);
    let source = Source::App { name: name.clone(), bundle: bundle.clone(), title: title.clone() };
    let family = match bundle.as_deref() {
        Some(OWN_BUNDLE) => Family::AppKit,
        _ => ax_mode::family(&ottospace_mac::ax_mode::frameworks(found.pid)),
    };
    let under = ScreenWindow {
        id: found.id,
        pid: found.pid,
        frame: found.frame,
        source,
        ignored,
        family,
        live: false,
        own: false,
    };
    (under, read)
}
