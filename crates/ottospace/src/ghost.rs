//! The ghost cursor in the shell (`ottospace_core::act`): drawn over each shown
//! pane with an act, a web page's or an app's, from where it was to what the act aimed at, with a
//! tag: its agent's icon, the task's number and what it is doing. Where it is and what it marks is
//! the core's; this keeps the clock, draws, and asks for frames only while it moves. It takes no click and never moves the real pointer or takes the keyboard.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::{AnyElement, Bounds, Context, Hsla, PathBuilder, Pixels, Window, canvas, div, point, prelude::*, px, svg};
use ottospace_core::act::{self, Ghost, Mark, Marked, Place, Point, Spots};
use ottospace_core::ax::Frame;
use ottospace_core::{PaneId, theme};

use crate::Workspace;
use crate::dial::colour;
use crate::dialog;
use crate::float_panel::{Panel, Slot};
use crate::look::rgb;
use crate::surge::Surge;

/// The cursor's triangle, in points from its tip, each corner with how far it is rounded: no tail, so it
/// is not taken for the user's pointer. Its middle, which its tag is centred under.
const TRIANGLE: [((f32, f32), f32); 3] = [((0., 0.), 2.), ((5.5, 17.), 3.), ((17., 5.5), 3.)];
const MIDDLE: f32 = 7.5;
/// Its tag: how far under the tip (over it, where the pane ends), a line's height, its padding, its
/// icon's side and a line's most width.
const TAG_UNDER: f32 = 22.;
const TAG_OVER: f32 = 8.;
const TAG_LINE: f32 = 16.;
const TAG_PAD: (f32, f32) = (9., 4.);
const TAG_HIGH: f32 = 2. * (TAG_LINE + TAG_PAD.1);
const TAG_ICON: f32 = 11.;
const TAG_WORDS: f32 = 220.;
/// A window's corners, about as macOS rounds them.
const WINDOW_ROUND: f32 = 14.;
/// The tag's words, width and side of the cursor change over this long, in ms.
const TAG_MS: f32 = 200.;

/// The frames the cursors asked for (`counts.ghost_frames`: none at rest or under Reduce Motion),
/// the wake asked for at rest, what each pane's cursor drew this frame (test runs' state), and
/// the acts sent (each act's number), and each pane's cursor layer for `render_pane` to take.
#[derive(Default)]
pub(crate) struct Ghosts {
    pub(crate) frames: Cell<u64>,
    pub(crate) layers: RefCell<HashMap<PaneId, AnyElement>>,
    wake: Cell<Option<u64>>,
    pub(crate) drawn: RefCell<BTreeMap<PaneId, serde_json::Value>>,
    sent: Cell<u64>,
    tags: RefCell<HashMap<PaneId, TagMotion>>,
    /// The cursors over desktop windows in no pane.
    windows: Vec<OverWindow>,
    /// Their clock runs (`ghost_windows`).
    ticks: bool,
    /// Panes with a cursor and no place yet, a frame asked for each: a new pane is laid out by then.
    unplaced: RefCell<HashSet<PaneId>>,
}

/// A desktop window's cursor and frame: a click-through panel over it, open while it is its task's or the cursor
/// shows. A run that moves no real window draws it in ottospace's own (`render_ghost_windows`).
#[derive(Default)]
struct OverWindow {
    id: u32,
    panel: Panel,
    /// The window, while anything is drawn.
    frame: Option<Frame>,
    /// As last drawn: at rest nothing is drawn again.
    last: Option<Drawn>,
    tag: Option<TagMotion>,
    drawn: serde_json::Value,
    /// Sparks run round it as a task takes it, once while it is that task's.
    surge: Option<(ottospace_core::tasks::TaskId, Surge)>,
    /// Test runs: how many there were.
    surges: usize,
}

/// What is drawn over a window, in its points.
#[derive(Clone, PartialEq)]
struct Drawn {
    /// Every part of it under nothing: where its frame shows.
    clear: Vec<Frame>,
    /// The part its cursor is drawn in (`Model::window_part`), and the cursor. None: the frame alone.
    cursor: Option<(Frame, Ghost)>,
    task: ottospace_core::tasks::TaskId,
    /// Its task's still: the frame goes round it.
    claimed: bool,
    words: String,
}

/// How often a used window is looked for: moved, covered or gone, its frame and cursor follow. Less often
/// while none shows (covered, on another Space).
const WINDOW_TICK: std::time::Duration = std::time::Duration::from_millis(100);
const HIDDEN_TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// The spots of a cursor in the part of a desktop window from `part`, `wide` points across: it comes from the
/// top right, and rests at the top.
fn window_spots(part: Point, wide: f32) -> Spots {
    let spot = |p: Point| Point { x: part.x + p.x, y: part.y + p.y };
    let top = |x: f32| spot(Point { x, y: 14. });
    Spots { robot: top(wide - 24.), header: top(wide / 2.), corner: spot(corner(wide)) }
}

/// Its tag, centred under it, just fits beside the page's edge.
fn corner(wide: f32) -> Point {
    Point { x: (wide - 130.).max(wide / 2.), y: 24. }
}

/// How a tag is to be drawn: its two lines, its width, and whether over the cursor (1) or under (0).
struct TagLook {
    task: ottospace_core::tasks::TaskId,
    words: [String; 2],
    place: [f32; 2],
}

/// A value on its way to its next, since when.
struct Turn<T> {
    from: T,
    to: T,
    since: u64,
}

impl<T: Clone + PartialEq> Turn<T> {
    fn still(at: T) -> Self {
        Turn { from: at.clone(), to: at, since: 0 }
    }

    /// How far it is, eased, 0 to 1.
    fn far(&self, now: u64) -> f32 {
        ottospace_core::seal::ease_out((now.saturating_sub(self.since) as f32 / TAG_MS).min(1.))
    }

    /// Bound for `to` from `is`, what is drawn at `now`; one already bound there goes on.
    fn turn(&mut self, to: T, is: T, now: u64) {
        if self.to != to {
            *self = Turn { from: is, to, since: now };
        }
    }
}

/// A pane's tag: its words, each line's cross-fading by itself, and its width and side, eased.
struct TagMotion {
    task: ottospace_core::tasks::TaskId,
    words: [Turn<String>; 2],
    place: Turn<[f32; 2]>,
}

impl TagMotion {
    fn still(look: TagLook) -> Self {
        TagMotion { task: look.task, words: look.words.map(Turn::still), place: Turn::still(look.place) }
    }

    /// Its width and side at `now`.
    fn placed(&self, now: u64) -> [f32; 2] {
        let far = self.place.far(now);
        [0, 1].map(|n| self.place.from[n] + (self.place.to[n] - self.place.from[n]) * far)
    }

    fn turn(&mut self, look: TagLook, now: u64) {
        let is = self.placed(now);
        self.place.turn(look.place, is, now);
        for (line, to) in self.words.iter_mut().zip(look.words) {
            // Mid-fade: from the words that show more.
            let is = if line.far(now) < 0.5 { line.from.clone() } else { line.to.clone() };
            line.turn(to, is, now);
        }
    }

    fn moving(&self, now: u64) -> bool {
        self.place.far(now) < 1. || self.words.iter().any(|line| line.far(now) < 1.)
    }
}

impl Ghosts {
    /// What each desktop window's cursor drew last, by its window's id: while it shows.
    pub(crate) fn windows_drawn(&self) -> BTreeMap<String, serde_json::Value> {
        let shown = self.windows.iter().filter(|over| over.frame.is_some());
        shown.map(|over| (over.id.to_string(), over.drawn.clone())).collect()
    }

    /// The next frame of `window`, for a cursor in it.
    fn next_frame(&self, moving: bool, window: &Window) {
        // One to draw a new pane's once it is laid out is no animation's.
        self.frames.set(self.frames.get() + u64::from(moving));
        window.request_animation_frame();
    }

    /// The next act's number: a later one replaces an earlier one told late.
    pub(crate) fn next_act(&self) -> u64 {
        self.sent.set(self.sent.get() + 1);
        self.sent.get()
    }
}

/// `p` of the page whose top left is at `origin`, in the window.
fn at(origin: gpui::Point<Pixels>, p: Point) -> gpui::Point<Pixels> {
    origin + point(px(p.x), px(p.y))
}

impl Workspace {
    /// Each shown pane's cursor now, a layer its pane draws over itself (under the overlays); no
    /// frames at rest.
    pub(crate) fn render_ghosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ghosts.drawn.borrow_mut().clear();
        self.ghosts.layers.borrow_mut().clear();
        if self.model.acts.is_empty() {
            self.ghosts.tags.borrow_mut().clear();
            return;
        }
        let (now, calm, shown) = (crate::now_ms(), crate::dial::calm(), self.model.seen_panes());
        let (mut moving, mut unplaced, mut wake) = (false, false, None::<u64>);
        // A tag no longer drawn starts anew.
        let mut tags = self.ghosts.tags.take();
        for (pane, act) in self.model.acts.iter().filter(|(pane, _)| shown.contains(pane)) {
            let (Some(page), Some(whole), Some(header)) = (
                self.cells.get(pane).map(|c| c.get()),
                self.frames.get(pane).map(|c| c.get()),
                self.controls.bounds(&format!("header:{pane}")),
            ) else {
                unplaced |= self.ghosts.unplaced.borrow_mut().insert(*pane);
                continue;
            };
            self.ghosts.unplaced.borrow_mut().remove(pane);
            let origin = page.origin;
            let from = |p: gpui::Point<Pixels>| Point { x: f32::from(p.x - origin.x), y: f32::from(p.y - origin.y) };
            // The robot's middle; none drawn (a narrow header): the header's right end.
            let robot = self.controls.bounds(&crate::agent_mode::robot_control(*pane)).map(|b| b.center());
            let robot = robot.unwrap_or(point(header.right() - px(24.), header.center().y));
            // The address: a third of the way along the header, where a web pane's address is.
            let address = point(header.left() + header.size.width * 0.35, header.center().y);
            let wide = f32::from(page.size.width);
            let spots = Spots { robot: from(robot), header: from(address), corner: corner(wide) };
            let place = Placed { whole, page, address, framed: false };
            let motion = tags.remove(pane);
            let Some(cursor) = self.cursor(act, "pane", (now, calm), spots, &place, motion, window) else { continue };
            let Cursor { ghost, layer, motion, moving: moves, drawn } = cursor;
            moving |= moves;
            wake = match (wake, ghost.wake) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            if let Some(drawn) = drawn {
                self.ghosts.drawn.borrow_mut().insert(*pane, drawn);
            }
            self.ghosts.tags.borrow_mut().insert(*pane, motion);
            self.ghosts.layers.borrow_mut().insert(*pane, layer);
        }
        if moving || unplaced {
            self.ghosts.next_frame(moving, window);
        } else if let Some(wake) = wake.filter(|wake| self.ghosts.wake.get() != Some(*wake)) {
            // At rest until the mark's stay ends: one wake then, no frames meanwhile.
            self.ghosts.wake.set(Some(wake));
            let wait = std::time::Duration::from_millis(wake.saturating_sub(now) + 1);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }
}

/// One cursor at a moment, drawn.
struct Cursor {
    ghost: Ghost,
    layer: AnyElement,
    motion: TagMotion,
    /// It or its tag moves: another frame.
    moving: bool,
    /// Test runs only: what it drew.
    drawn: Option<serde_json::Value>,
}

impl Workspace {
    /// `act`'s cursor, and another task's still leaving, over what is at `placed`; `of`: what that is, in its
    /// words (`pane`, `window`); `motion`: its tag as last drawn. None once gone.
    #[allow(clippy::too_many_arguments)]
    fn cursor(
        &self,
        act: &act::Act,
        of: &str,
        (now, calm): (u64, bool),
        spots: Spots,
        placed: &Placed,
        motion: Option<TagMotion>,
        window: &Window,
    ) -> Option<Cursor> {
        let ghost = act::ghost(act, now, calm, spots)?;
        let origin = placed.page.origin;
        let bounds =
            |r: ottospace_core::Rect| Bounds::new(at(origin, Point { x: r.x, y: r.y }), gpui::size(px(r.w), px(r.h)));
        let target = act.target.map(bounds);
        let tip = at(origin, ghost.at);
        let tag = self.ghost_tag(act, of, now);
        let leaving = act.leaving(now, calm, spots);
        let drawn = std::env::var_os("OTTOSPACE_E2E").is_some().then(|| {
            let rect = |b: Bounds<Pixels>| crate::rect(b);
            serde_json::json!({
                "cursor": [f32::from(tip.x), f32::from(tip.y)],
                "target": target.map(rect),
                // What a read outlines.
                "page": rect(placed.page.intersect(&placed.whole)),
                "to": match act.to() {
                    Place::Robot => "robot",
                    Place::Target(_) => "target",
                    Place::Header => "header",
                    Place::Corner => "corner",
                },
                "mark": ghost.mark.map(Mark::name),
                "lit": ghost.lit,
                "trail": ghost.trail.is_some(),
                // The last act's mark still going, and another task's cursor.
                "left": ghost.left.map(|((mark, ..), _)| mark.name()),
                "leaving": leaving.is_some(),
                "number": tag.number,
                "alpha": ghost.alpha,
                // Whether its agent's status is said, never the words.
                "status": act.said(now).is_some(),
                // Whether what it typed is shown, never the text.
                "typed": act.typed.is_some(),
                "wash": ghost.wash,
                "float": ghost.float.map(|(float, _)| float.text()),
            })
        });
        let mut layers = Vec::new();
        if let Some((other, ghost)) = &leaving {
            let tag = self.ghost_tag(other, of, now);
            let still = TagMotion::still(tag_look(other.task, &tag, placed, ghost.at, window));
            layers.push(ghost_layer(placed, (ghost, other.target), tag, (&still, now)));
        }
        let look = tag_look(act.task, &tag, placed, ghost.at, window);
        // Another task's tag is another tag; under Reduce Motion each look is at once.
        let motion = match motion.filter(|motion| motion.task == act.task && !calm) {
            Some(mut motion) => {
                motion.turn(look, now);
                motion
            }
            None => TagMotion::still(look),
        };
        let moving = ghost.moving || motion.moving(now);
        layers.push(ghost_layer(placed, (&ghost, act.target), tag, (&motion, now)));
        let layer = div().absolute().top_0().left_0().size_full().children(layers).into_any_element();
        Some(Cursor { ghost, layer, motion, moving, drawn })
    }

    /// The frames and cursors over desktop windows follow their windows from now until the last has gone: each
    /// panel opened, moved, closed, and drawn again when its cursor changed. It draws its own frames while it moves.
    pub(crate) fn ghost_windows(&mut self, cx: &mut Context<Self>) {
        if !self.follow_windows(cx) || std::mem::replace(&mut self.ghosts.ticks, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let shows =
                    |this: &mut Self, _: &mut Context<Self>| this.ghosts.windows.iter().any(|w| w.frame.is_some());
                let tick = if this.update(cx, shows).unwrap_or(false) { WINDOW_TICK } else { HIDDEN_TICK };
                cx.background_executor().timer(tick).await;
                let more = this.update(cx, |this, cx| {
                    this.ghosts.ticks = this.follow_windows(cx);
                    this.ghosts.ticks
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// One look at each used window. False: none is in use any more.
    fn follow_windows(&mut self, cx: &mut Context<Self>) -> bool {
        let (now, calm) = (crate::now_ms(), crate::dial::calm());
        let real = crate::desktop::movable(self.host_only).is_some();
        for id in self.model.window_acts.keys() {
            if !self.ghosts.windows.iter().any(|over| over.id == *id) {
                // A gone window's panel serves again.
                let free = self.ghosts.windows.iter().position(|over| !self.model.window_acts.contains_key(&over.id));
                match free {
                    Some(at) => self.ghosts.windows[at].id = *id,
                    None => self.ghosts.windows.push(OverWindow { id: *id, ..OverWindow::default() }),
                }
            }
        }
        let mut any = false;
        for at in 0..self.ghosts.windows.len() {
            let id = self.ghosts.windows[at].id;
            // Its task's no more and past its fade, nothing is asked of the screen. Covered for a moment, it may come
            // back.
            let act = self.model.window_acts.get(&id);
            let claimed = self.model.window_claimed(id, now);
            let shows =
                |act: &&act::Act| act::ghost(act, now, calm, window_spots(Point { x: 0., y: 0. }, 0.)).is_some();
            let live = act.filter(|act| claimed || shows(act));
            any |= live.is_some();
            if !claimed {
                self.ghosts.windows[at].surge = None;
            }
            let shown = live.and_then(|act| {
                let seen = self.seen(id, false, None)?;
                let clear = self.model.window_clear(&seen);
                let cursor = self.model.window_part(&seen, act).and_then(|part| {
                    let part = Frame { x: part.x - seen.frame.x, y: part.y - seen.frame.y, ..part };
                    let from = Point { x: part.x as f32, y: part.y as f32 };
                    Some((part, act::ghost(act, now, calm, window_spots(from, part.w as f32))?))
                });
                let words = format!("{:?}{}", act.said(now), act.doing("window"));
                let drawn = Drawn { clear, cursor, task: act.task, claimed, words };
                (!drawn.clear.is_empty() && (claimed || drawn.cursor.is_some())).then_some((seen.frame, drawn))
            });
            let (frame, last) = shown.unzip();
            let over = &mut self.ghosts.windows[at];
            let redraw = over.last != last;
            let changed = redraw || over.frame != frame;
            (over.last, over.frame) = (last, frame);
            if frame.is_none() {
                over.tag = None;
            }
            if real {
                // The side rail's kind lets clicks through and draws over a full-screen app; one level over what
                // counts as covering a window (`block::solid`): it never hides the window from its own agent.
                over.panel.rail = true;
                over.panel.level = Some(ottospace_core::block::TOP_LAYER + 1);
                let slot: Slot = |ws, at| &mut ws.ghosts.windows[at].panel;
                over.panel.sync(frame, redraw, at, Self::draw_ghost_window, slot, cx);
            } else if changed {
                cx.notify();
            }
        }
        any
    }

    /// The cursor of the desktop window of slot `at`, filling its panel.
    fn draw_ghost_window(&mut self, at: usize, window: &mut Window, _: &mut Context<Self>) -> AnyElement {
        let Some(frame) = self.ghosts.windows.get(at).and_then(|over| over.frame) else {
            return div().into_any_element();
        };
        let layer = self.ghost_window(at, Frame { x: 0., y: 0., ..frame }, window);
        div().relative().size_full().children(layer).into_any_element()
    }

    /// Where no panel may open (a test run), the cursors over made-up windows, in ottospace's own.
    pub(crate) fn render_ghost_windows(&mut self, window: &mut Window) -> Vec<AnyElement> {
        if crate::desktop::movable(self.host_only).is_some() {
            return Vec::new();
        }
        let shown: Vec<_> =
            self.ghosts.windows.iter().enumerate().filter_map(|(at, over)| Some((at, over.frame?))).collect();
        let layer = |(at, frame): (usize, Frame)| {
            let [x, y, w, h] = [frame.x, frame.y, frame.w, frame.h].map(|v| px(v as f32));
            Some(
                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(w)
                    .h(h)
                    .child(self.ghost_window(at, frame, window)?)
                    .into_any_element(),
            )
        };
        shown.into_iter().filter_map(layer).collect()
    }

    /// The cursor of slot `at`, and its task's frame, over its window, which is at `frame` of what draws them.
    fn ghost_window(&mut self, at: usize, frame: Frame, window: &mut Window) -> Option<AnyElement> {
        let bounds = |f: Frame| {
            let [x, y, w, h] = [f.x, f.y, f.w, f.h].map(|v| px(v as f32));
            Bounds::new(point(x, y), gpui::size(w, h))
        };
        let within = |b: Bounds<Pixels>| {
            div().absolute().left(b.origin.x).top(b.origin.y).w(b.size.width).h(b.size.height).overflow_hidden()
        };
        let now = (crate::now_ms(), crate::dial::calm());
        let (id, drawn) = (self.ghosts.windows[at].id, self.ghosts.windows[at].last.clone()?);
        let act = self.model.window_acts.get(&id)?;
        let motion = self.ghosts.windows[at].tag.take();
        let cursor = drawn.cursor.and_then(|(part, _)| {
            let spots = window_spots(Point { x: part.x as f32, y: part.y as f32 }, part.w as f32);
            // Acts are placed from the window's top left. The cursor ends where its part does.
            let page = bounds(frame);
            let whole = bounds(part) + page.origin;
            let address = self::at(page.origin, spots.header);
            let cursor = self.cursor(
                act,
                "window",
                now,
                spots,
                &Placed { whole, page, address, framed: drawn.claimed },
                motion,
                window,
            )?;
            Some((bounds(part), cursor))
        });
        if cursor.as_ref().is_some_and(|(_, cursor)| cursor.moving) {
            self.ghosts.next_frame(true, window);
        }
        let (task, claimed, hue) = (act.task, drawn.claimed, self.task_colours(act.task).0);
        let all = Frame { x: 0., y: 0., ..frame };
        let over = &mut self.ghosts.windows[at];
        if claimed && over.surge.as_ref().is_none_or(|(of, _)| *of != task) {
            over.surge = Some((task, Surge::new(all, &[all], hue)));
            over.surges += 1;
        }
        // Cut to each part of the window that shows: never over another.
        let mut layers = Vec::new();
        for part in drawn.clear.iter().filter(|_| claimed) {
            let sparks = over.surge.as_mut().and_then(|(_, surge)| surge.view(window));
            let whole = within(bounds(Frame { x: -part.x, y: -part.y, ..frame }));
            layers.push(within(bounds(*part)).child(whole.child(taken_layer(hue)).children(sparks)));
        }
        let mut told = serde_json::json!({});
        if let Some((part, cursor)) = cursor {
            layers.push(within(part).child(cursor.layer));
            over.tag = Some(cursor.motion);
            told = cursor.drawn.unwrap_or(told);
        }
        (told["surges"], told["claimed"]) = (over.surges.into(), claimed.into());
        over.drawn = told;
        Some(div().absolute().inset_0().children(layers).into_any_element())
    }
}

/// What a cursor's tag says: whose it is, by icon, number and colour, and what it is doing, e.g.
/// `T1 Finding a flight` over `typed “Lisbon”`.
struct Tag {
    /// A saved agent's own icon (`icon:`), else its runner's picture.
    own: Option<String>,
    picture: Option<&'static str>,
    number: String,
    /// Its agent's status, else its task's title.
    about: String,
    /// What it just did.
    doing: String,
    /// Its ground, the task's colour, and its words'.
    colour: Hsla,
    ink: Hsla,
}

impl Workspace {
    /// A task's colour as a ground that reads here, and its words'.
    pub(crate) fn task_colours(&self, task: ottospace_core::tasks::TaskId) -> (Hsla, Hsla) {
        let own = self.model.tasks.get(task).and_then(|task| task.colour);
        let (ground, ink) = crate::look::theme().light_on(theme::identity(own));
        (colour(ground), colour(ink))
    }

    fn ghost_tag(&self, act: &act::Act, place: &str, now: u64) -> Tag {
        let (own, runner) = self.model.act_face(act.task);
        let task = self.model.tasks.get(act.task);
        let (ground, ink) = self.task_colours(act.task);
        Tag {
            own: own.map(str::to_string),
            picture: runner.map(|runner| runner.spec().icon),
            number: ottospace_core::tasks::number(act.task),
            // On one line: a title filed by a client may hold a break, which cannot be shaped.
            about: act.said(now).or(task.map(|task| task.title.as_str())).unwrap_or_default().replace('\n', " "),
            doing: act.doing(place),
            colour: ground,
            ink,
        }
    }
}

/// A window a task's agent is in: a bold frame in the task's colour, its glow under it.
fn taken_layer(hue: Hsla) -> AnyElement {
    let edge = |width: f32, share: f32| {
        let edge = div().absolute().inset_0().rounded(px(WINDOW_ROUND)).border(px(width));
        edge.border_color(hue.opacity(share))
    };
    let layer = div().absolute().inset_0().child(edge(12., 0.12)).child(edge(8., 0.18));
    layer.child(edge(4., 1.)).into_any_element()
}

/// The cursor's triangle with its tip at `tip`, its corners rounded; `grow`: that many points larger all
/// round, for its shadow.
fn triangle(tip: gpui::Point<Pixels>, grow: f32) -> Option<gpui::Path<Pixels>> {
    let middle = (MIDDLE, MIDDLE);
    let corner = |((x, y), round): ((f32, f32), f32)| {
        let (dx, dy) = (x - middle.0, y - middle.1);
        let far = 1. + 1.6 * grow / dx.hypot(dy);
        (middle.0 + dx * far, middle.1 + dy * far, round + grow)
    };
    let corners = TRIANGLE.map(corner);
    let at = |(x, y): (f32, f32)| tip + point(px(x), px(y));
    // The point `round` along the side from a corner to another.
    let along = |(x, y, round): (f32, f32, f32), (tx, ty, _): (f32, f32, f32)| {
        let share = round / (tx - x).hypot(ty - y);
        at((x + (tx - x) * share, y + (ty - y) * share))
    };
    let mut path = PathBuilder::fill();
    path.move_to(along(corners[0], corners[1]));
    for n in [1, 2, 0] {
        let (from, here, next) = (corners[(n + 2) % 3], corners[n], corners[(n + 1) % 3]);
        path.line_to(along(here, from));
        path.curve_to(along(here, next), at((here.0, here.1)));
    }
    path.close();
    path.build().ok()
}

/// A streak from `from`, thin and faint, to `to`, about as thick as the pointer.
fn paint_trail(from: gpui::Point<Pixels>, to: gpui::Point<Pixels>, colour: Hsla, window: &mut Window) {
    let (dx, dy) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    let length = dx.hypot(dy);
    let steps = (length / 4.).ceil().clamp(2., 32.);
    // A side's point `t` of the way along, half as wide as the streak is there.
    let side = |t: f32, sign: f32| {
        let half = sign * (0.5 + 4.5 * t);
        from + point(px(dx * t - dy / length * half), px(dy * t + dx / length * half))
    };
    for n in 0..steps as usize {
        let (a, b) = (n as f32 / steps, (n + 1) as f32 / steps);
        let mut path = PathBuilder::fill();
        path.add_polygon(&[side(a, 1.), side(b, 1.), side(b, -1.), side(a, -1.)], true);
        if let Ok(path) = path.build() {
            window.paint_path(path, colour.opacity(0.45 * b * b));
        }
    }
}

/// Where a pane is in the window: its whole, its page (whose top left acts are placed from) and its address.
struct Placed {
    whole: Bounds<Pixels>,
    page: Bounds<Pixels>,
    address: gpui::Point<Pixels>,
    /// A desktop window's, in its own frame already: a read outlines nothing more.
    framed: bool,
}

/// How a tag is to be drawn with its cursor's tip at `tip`: as wide as its words, and over the cursor
/// where the pane ends under it.
fn tag_look(task: ottospace_core::tasks::TaskId, tag: &Tag, place: &Placed, tip: Point, window: &Window) -> TagLook {
    let width = |text: &str| crate::status_bar::width_at(window, text, gpui::rems(0.75)).min(TAG_WORDS);
    // A little over the measured: the number is bolder than what was measured.
    let icon = tag.own.as_deref().map_or(TAG_ICON, width);
    let first = icon + 4. + width(&tag.number) + 6. + width(&tag.about);
    let wide = (first.max(width(&tag.doing)) + 2. * TAG_PAD.0 + 2.).ceil();
    let foot = f32::from(at(place.page.origin, tip).y) + TAG_UNDER + TAG_HIGH;
    let over = if foot > f32::from(place.whole.bottom()) - 4. { 1. } else { 0. };
    TagLook { task, words: [tag.about.clone(), tag.doing.clone()], place: [wide, over] }
}

/// A mark round what it is of, in the pane; `lit`: how much of it shows, an outline settling onto its
/// control as it comes.
fn mark_layer(
    place: &Placed,
    ((mark, of, lit), tip): (Marked, Point),
    wash: Option<f32>,
    act_colour: Hsla,
) -> AnyElement {
    let local = |p: gpui::Point<Pixels>| p - place.whole.origin;
    let tip = at(place.page.origin, tip);
    let target = of.map(|r| Bounds::new(at(place.page.origin, Point { x: r.x, y: r.y }), gpui::size(px(r.w), px(r.h))));
    let (ring, fill) = match mark {
        Mark::Cross => (colour(theme::ERROR), colour(theme::ERROR).opacity(0.12)),
        _ => (act_colour, act_colour.opacity(0.10)),
    };
    let outline = |b: Bounds<Pixels>, grow: f32, fill: Hsla| {
        let at = local(b.origin) - point(px(grow), px(grow));
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(b.size.width + px(2. * grow))
            .h(b.size.height + px(2. * grow))
            .rounded(px(4.))
            .border_2()
            .border_color(ring)
            .bg(fill)
            .into_any_element()
    };
    let round = |b: Bounds<Pixels>, fill: Hsla| outline(b, 3. + 6. * (1. - lit), fill);
    let chip = |text: &'static str| {
        let p = local(tip);
        div()
            .absolute()
            .left(p.x + px(20.))
            .top(p.y - px(9.))
            .px_1()
            .h(px(18.))
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(ring)
            .bg(rgb(theme::RAISED))
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .whitespace_nowrap()
            .child(text)
            .into_any_element()
    };
    let mut marks: Vec<AnyElement> = Vec::new();
    match (mark, target) {
        (Mark::Ring, Some(b)) => marks.push(round(b, fill)),
        // The wash: the task's colour behind an edge that crosses the field once, left to right.
        (Mark::Wash, Some(b)) => {
            marks.push(round(b, act_colour.opacity(0.)));
            if let Some(far) = wash {
                let (at, wide) = (local(b.origin), b.size.width * far);
                let (tail, edge) = (act_colour.opacity(0.), act_colour.opacity(0.55 * (1. - far * far)));
                let fade =
                    gpui::linear_gradient(90., gpui::linear_color_stop(tail, 0.), gpui::linear_color_stop(edge, 1.));
                let wash = div().absolute().left(at.x).top(at.y).w(wide).h(b.size.height).bg(fade);
                marks.push(wash.into_any_element());
            }
        }
        // Just inside the page's edge.
        (Mark::Whole, _) if place.framed => {}
        (Mark::Whole, _) => marks.push(outline(place.page.intersect(&place.whole), -3., act_colour.opacity(0.04))),
        (Mark::KeyCap, Some(b)) => marks.extend([round(b, fill), chip("⌨")]),
        (Mark::Address, _) => {
            marks.push(round(Bounds::centered_at(place.address, gpui::size(px(160.), px(18.))), fill))
        }
        (Mark::Cross, b) => {
            marks.extend(b.map(|b| round(b, fill)));
            marks.push(chip("✕"));
        }
        _ => {}
    }
    div().absolute().top_0().left_0().size_full().opacity(lit).children(marks).into_any_element()
}

/// One cursor with its marks and tag, filling and clipped to its pane.
fn ghost_layer(
    place: &Placed,
    (ghost, target): (&Ghost, Option<ottospace_core::Rect>),
    tag: Tag,
    (motion, now): (&TagMotion, u64),
) -> AnyElement {
    let (whole, act_colour) = (place.whole, tag.colour);
    let tip = at(place.page.origin, ghost.at);
    // The last act's mark, going where it was, then this one's.
    let left = ghost.left.map(|left| mark_layer(place, left, None, act_colour));
    let mark = ghost.mark.map(|mark| ((mark, target, ghost.lit), ghost.at));
    let marks = left.into_iter().chain(mark.map(|mark| mark_layer(place, mark, ghost.wash, act_colour)));
    let marks: Vec<AnyElement> = marks.collect();
    // Its trail, as the editor's caret's: a streak from its tail, thin and faint, to the pointer.
    let trail = ghost.trail.map(|tail| {
        let middle = point(px(MIDDLE), px(MIDDLE));
        let (from, to) = (at(place.page.origin, tail) + middle, tip + middle);
        canvas(|_, _, _| {}, move |_, _, window: &mut Window, _| paint_trail(from, to, act_colour, window))
            .absolute()
            .size_full()
    });
    // A faint glow of its colour round it: it stands out on a busy page.
    let shade = |opacity: f32, blur: f32, spread: f32| gpui::BoxShadow {
        color: act_colour.opacity(opacity),
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(spread),
    };
    let glow = tip - whole.origin + point(px(MIDDLE - 1.), px(MIDDLE - 1.));
    let glow = div().absolute().left(glow.x).top(glow.y).size(px(2.)).rounded_full();
    let glow = glow.shadow(vec![shade(0.35, 18., 11.), shade(0.3, 8., 5.)]);
    // The triangle, its tip at the point, over a soft shadow: each layer a little larger and fainter.
    let shade = dialog::lift()[0].color;
    let pointer = canvas(
        |_, _, _| {},
        move |_, _, window: &mut Window, _| {
            for (grow, colour) in [(3., shade.opacity(0.3)), (2., shade.opacity(0.4)), (1., shade.opacity(0.5))] {
                if let Some(path) = triangle(tip + point(px(0.), px(2.)), grow) {
                    window.paint_path(path, colour);
                }
            }
            if let Some(path) = triangle(tip, 0.) {
                window.paint_path(path, act_colour);
            }
        },
    )
    .absolute()
    .size_full();
    // Its tag, centred under it and kept whole in the pane: it slides along a side the cursor is near.
    let [wide, over] = motion.placed(now);
    let p = tip - whole.origin;
    let room = (f32::from(whole.size.width) - 8.).max(0.);
    let wide = wide.min(room);
    let middle = f32::from(p.x) + MIDDLE;
    let left = (middle - wide / 2.).min(room + 4. - wide).max(4.);
    let (under, above) = (f32::from(p.y) + TAG_UNDER, f32::from(p.y) - TAG_OVER - TAG_HIGH);
    let top = (under + (above - under) * over).max(4.);
    let ink = tag.ink;
    // As wide as the wider of its two looks, so no words are cut on the way from one to the other.
    let full = motion.place.from[0].max(motion.place.to[0]).min(room) - 2. * TAG_PAD.0;
    let aside = (wide - 2. * TAG_PAD.0 - full) / 2.;
    let row = |shows: f32| {
        let row = div().absolute().top_0().left(px(aside)).w(px(full)).h_full().flex().items_center().justify_center();
        row.gap(px(4.)).opacity(shows)
    };
    let cut = |text: &str| crate::cut_text(text.to_string()).max_w(px(TAG_WORDS));
    let first = |about: &str, shows: f32| {
        let icon = match (&tag.own, tag.picture) {
            (Some(own), _) => Some(div().child(own.clone()).into_any_element()),
            (None, Some(path)) => {
                Some(svg().path(path).size(px(TAG_ICON)).flex_none().text_color(ink).into_any_element())
            }
            (None, None) => None,
        };
        let number = div().flex_none().font_weight(gpui::FontWeight::SEMIBOLD).child(tag.number.clone());
        row(shows).children(icon).child(number).child(cut(about))
    };
    let second = |doing: &str, shows: f32| row(0.85 * shows).child(cut(doing));
    let line = || div().relative().w_full().h(px(TAG_LINE)).overflow_hidden();
    // A line whose words changed: the old go, then the new come, never one over the other.
    let fades = |line: &Turn<String>| {
        let far = line.far(now);
        ((far < 0.5).then(|| (line.from.clone(), 1. - 2. * far)), (line.to.clone(), (2. * far - 1.).max(0.)))
    };
    let [about, doing] = [0, 1].map(|n| fades(&motion.words[n]));
    let pill = div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(wide))
        .h(px(TAG_HIGH))
        .px(px(TAG_PAD.0))
        .py(px(TAG_PAD.1))
        .flex()
        .flex_col()
        .rounded(px(8.))
        .bg(act_colour)
        .shadow(dialog::lift())
        .text_xs()
        .text_color(ink)
        .whitespace_nowrap()
        .child(line().children(about.0.map(|(was, shows)| first(&was, shows))).child(first(&about.1.0, about.1.1)))
        .child(line().children(doing.0.map(|(was, shows)| second(&was, shows))).child(second(&doing.1.0, doing.1.1)));
    // A reaction, up off the cursor's middle: it pops in, and is gone by its end.
    let float = ghost.float.map(|(float, far)| {
        let rise = 14. + 34. * ottospace_core::seal::ease_out(far);
        let comes = (far * 6.).min(1.);
        let up = div().absolute().left(px(middle - 20.)).w(px(40.)).top(px((f32::from(p.y) - rise - 12.).max(4.)));
        let up = up.flex().justify_center().text_size(px(12. + 8. * comes));
        up.opacity(((1. - far) * 2.5).min(comes)).child(float.text())
    });
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(ghost.alpha)
        .children(marks)
        .children(trail)
        .child(glow)
        .child(pill)
        .child(pointer)
        .children(float)
        .into_any_element()
}
