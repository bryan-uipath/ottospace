//! Draws the lattice: the home screen, and the one empty state of an empty tab and an empty
//! pane. Where tasks sit, and what an empty place shows, are the core's (`ottospace_core::home`,
//! `ottospace_core::empty`); this file only draws.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Context, Div, EntityId, FontWeight, Hsla, Modifiers, Path, PathBuilder, Pixels, Point,
    SharedString, Window, canvas, div, point, prelude::*, px, relative, rgb, svg,
};
use ottospace_core::empty::{self, Surface};
use ottospace_core::home::{HOME, Home, NEAR, View};
use ottospace_core::model::HOME as HOME_NAME;
use ottospace_core::model::city::At;
use ottospace_core::tasks::{Group, TaskId};
use ottospace_core::{PaneId, Rect, theme};

use crate::{HOME_ICON, Workspace, open_task, rect, task_tags_cell, task_title_cells};

/// Where the new-task box starts, as a part of the height.
const BOX_TOP: f32 = 0.18;
/// The room kept under an empty place's key caps, a share of its height, so they sit above the
/// floor: 160 points of a window's 846. (A padding's share is of the width: a box's height.)
const FLOOR_ROOM: f32 = 0.19;
/// The new-task box at an empty place's foot (`place_box`): its width at most, its margin, and
/// the room the city keeps clear over the bottom for it.
const FOOT_WIDTH: f32 = 680.;
const FOOT_MARGIN: f32 = 24.;
pub(crate) const FOOT_ROOM: f32 = 160.;
/// Lines are cut into pieces about this long, in points, so each can fade by itself.
const PIECE: f32 = 24.;
/// Half the side of a node's click target, and the room kept between a node and the text.
const TARGET: f32 = 14.;
const ROOM: f32 = TARGET + 4.;
/// Where the text is until a first frame has measured it: the box, then the legend.
const FIRST_GUESS: [Rect; 2] = [Rect { x: 0.26, y: 0., w: 0.48, h: 0.63 }, Rect { x: 0., y: 0.9, w: 0.36, h: 0.1 }];

/// Where a lattice is drawn: the tab on show (Home, or an empty tab), or an empty pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Floor {
    Main,
    Pane(PaneId),
}

impl Floor {
    /// The empty place it draws (`empty::empty`): a pane alone in its tab is as the tab.
    pub(crate) fn surface(self, model: &ottospace_core::Model) -> Surface {
        match self {
            Floor::Pane(id) => model.empty_surface(id),
            Floor::Main => Surface::Tab,
        }
    }
}

/// What a lattice's lines were built for: its bounds, and the text the lines fade behind.
type Key = (Bounds<Pixels>, [Bounds<Pixels>; 2]);
/// A lattice's lines, built: each path with its colour.
type Lines = Rc<Vec<(Path<Pixels>, Hsla)>>;

/// What the last frame drew of the home screen, and the lattices kept between frames.
#[derive(Default)]
pub struct Drawn {
    /// The home screen's area, the new-task box with its list, and the legend (empty: none).
    area: Bounds<Pixels>,
    /// The heading drawn over the key caps: Home's name, none in an empty tab.
    heading: Option<&'static str>,
    panel: Bounds<Pixels>,
    /// An empty place's key caps, by where: apart from Home's, whose nodes keep clear of its text.
    bare: HashMap<Floor, Bounds<Pixels>>,
    legend: Bounds<Pixels>,
    /// Each node's click target.
    nodes: Vec<(TaskId, Bounds<Pixels>)>,
    /// Built lines by where they are drawn (`None`: the home screen), with the bounds and
    /// text they were built for. Building is the costly part; a frame that changes neither
    /// paints the kept paths.
    lattices: HashMap<Floor, (Key, Lines)>,
    builds: usize,
    paints: usize,
}

pub type Shared = Rc<RefCell<Drawn>>;

impl Drawn {
    /// Forgets the key caps of empty panes no longer there.
    pub(crate) fn keep_floors(&mut self, there: impl Fn(Floor) -> bool) {
        self.bare.retain(|floor, _| there(*floor));
    }

    /// Where an empty place's key caps were drawn last: the code city keeps clear of them.
    pub(crate) fn hints_at(&self, floor: Floor) -> Bounds<Pixels> {
        self.bare.get(&floor).copied().unwrap_or_default()
    }

    /// Where the text is, with room for a node beside it, in fractions of the area: the core
    /// puts no node there.
    pub fn keep_out(&self) -> Vec<Rect> {
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        if w < 1. || h < 1. || self.panel.size.width < px(1.) {
            return FIRST_GUESS.to_vec();
        }
        let part = |b: Bounds<Pixels>| {
            let [x, y, bw, bh] = rect(b);
            let (x, y) = (x - f32::from(self.area.origin.x), y - f32::from(self.area.origin.y));
            Rect { x: (x - ROOM) / w, y: (y - ROOM) / h, w: (bw + 2. * ROOM) / w, h: (bh + 2. * ROOM) / h }
        };
        [self.panel, self.legend].into_iter().filter(|b| b.size.width >= px(1.)).map(part).collect()
    }

    /// For the state snapshot: what was drawn, in window points, and how often lines were
    /// built and painted.
    pub fn snapshot(&self) -> serde_json::Value {
        let nodes: BTreeMap<TaskId, [f32; 4]> = self.nodes.iter().map(|(id, b)| (*id, rect(*b))).collect();
        serde_json::json!({
            "area": rect(self.area), "panel": rect(self.panel), "nodes": nodes, "heading": self.heading,
            "lattice_builds": self.builds, "lattice_paints": self.paints,
        })
    }
}

/// An invisible layer over its parent that notes the parent's bounds. If `note` returns true,
/// the layout changed something the next frame needs: the view is drawn again.
fn measure(
    drawn: &Shared,
    view: EntityId,
    note: impl FnOnce(&mut Drawn, Bounds<Pixels>) -> bool + 'static,
) -> AnyElement {
    let drawn = drawn.clone();
    let prepaint = move |bounds, _: &mut Window, cx: &mut App| {
        if note(&mut drawn.borrow_mut(), bounds) {
            // A notify during a draw is dropped, so send it after.
            cx.defer(move |cx| cx.notify(view));
        }
    };
    canvas(prepaint, |_, _, _, _| {}).absolute().size_full().into_any_element()
}

/// A place where the lines fade: an ellipse, and how much of a line is left at its centre.
struct Quiet {
    centre: Point<Pixels>,
    radius: (f32, f32),
    left: f32,
}

impl Quiet {
    /// 0 at the centre to 1 at the edge and beyond.
    fn reach(&self, at: Point<Pixels>) -> f32 {
        let (dx, dy) =
            (f32::from(at.x - self.centre.x) / self.radius.0, f32::from(at.y - self.centre.y) / self.radius.1);
        (dx * dx + dy * dy).sqrt().min(1.)
    }

    /// How much of a line shows at `at`: `left` in the middle, all of it from the edge on.
    fn keep(&self, at: Point<Pixels>) -> f32 {
        let reach = self.reach(at);
        self.left + (1. - self.left) * ((reach - 0.55) / 0.45).max(0.)
    }
}

/// Builds the grid lines of `view` over `bounds` as vector paths, so they are sharp at any size.
/// A line fades with distance (gone at `far`) and by `keep`, a factor for each screen point.
fn build_lattice(
    view: &View,
    bounds: Bounds<Pixels>,
    (base, far): (f32, f32),
    keep: impl Fn(Point<Pixels>) -> f32,
) -> Vec<(Path<Pixels>, Hsla)> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let screen = |(x, y): (f32, f32)| (x * w, y * h);
    // Pieces of one opacity and width go into one path: about thirty paths, not a thousand.
    let mut paths: BTreeMap<(u8, u8), PathBuilder> = BTreeMap::new();
    let mut line = |a: (f32, f32), b: (f32, f32)| {
        // Keep the part in front of the camera. Depth is linear along the line.
        let (da, db) = (view.depth(a.0, a.1), view.depth(b.0, b.1));
        let cut = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let (a, b, da, db) = match (da > NEAR, db > NEAR) {
            (true, true) => (a, b, da, db),
            (true, false) => (a, cut((da - NEAR) / (da - db)), da, NEAR),
            (false, true) => (cut((da - NEAR) / (da - db)), b, NEAR, db),
            (false, false) => return,
        };
        let (p, q) = (screen(view.project(a.0, a.1)), screen(view.project(b.0, b.1)));
        // Keep the part inside the bounds (Liang-Barsky), with room for the line's width.
        let (mut t0, mut t1) = (0f32, 1f32);
        for (start, delta, max) in [(p.0, q.0 - p.0, w), (p.1, q.1 - p.1, h)] {
            for (dir, room) in [(-delta, start + 4.), (delta, max + 4. - start)] {
                if dir == 0. && room < 0. {
                    return;
                } else if dir < 0. {
                    t0 = t0.max(room / dir);
                } else if dir > 0. {
                    t1 = t1.min(room / dir);
                }
            }
        }
        if t0 >= t1 {
            return;
        }
        let length = ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt() * (t1 - t0);
        let pieces = (length / PIECE).ceil().clamp(1., 400.) as usize;
        let at = |t: f32| bounds.origin + point(px(p.0 + (q.0 - p.0) * t), px(p.1 + (q.1 - p.1) * t));
        let mut last = None;
        for i in 0..pieces {
            let (s0, s1) = (t0 + (t1 - t0) * i as f32 / pieces as f32, t0 + (t1 - t0) * (i + 1) as f32 / pieces as f32);
            let middle = (s0 + s1) / 2.;
            // 1/depth is linear on screen.
            let depth = 1. / (1. / da + (1. / db - 1. / da) * middle);
            let opacity = base * (1. - depth / far).max(0.).powf(1.6) * keep(at(middle));
            let key = ((opacity * 40.).round() as u8, (3.2 / depth).clamp(0.5, 2.2).mul_add(4., 0.5) as u8);
            if key.0 == 0 {
                last = None;
                continue;
            }
            let path = paths.entry(key).or_insert_with(|| PathBuilder::stroke(px(f32::from(key.1) / 4.)));
            if last != Some(key) {
                path.move_to(at(s0));
            }
            path.line_to(at(s1));
            last = Some(key);
        }
    };
    let (lo, hi) = (view.lo as f32, view.hi as f32);
    for k in view.lo..=view.hi {
        line((k as f32, lo), (k as f32, hi));
        line((lo, k as f32), (hi, k as f32));
    }
    let color = |opacity: u8| Hsla::from(rgb(theme::PRIMARY)).opacity(f32::from(opacity) / 40.);
    paths.into_iter().filter_map(|((opacity, _), path)| Some((path.build().ok()?, color(opacity)))).collect()
}

/// Paints the lines kept for `slot`, building them first if the bounds or the text moved.
fn paint_lattice(
    drawn: &Shared,
    slot: Floor,
    key: Key,
    build: impl FnOnce() -> Vec<(Path<Pixels>, Hsla)>,
    window: &mut Window,
) {
    let lines = {
        let mut drawn = drawn.borrow_mut();
        drawn.paints += 1;
        match drawn.lattices.get(&slot) {
            Some((kept, lines)) if *kept == key => lines.clone(),
            _ => {
                // Closed panes leave their lines behind: start over before they pile up.
                if drawn.lattices.len() > 32 {
                    drawn.lattices.clear();
                }
                let lines: Lines = Rc::new(build());
                drawn.builds += 1;
                drawn.lattices.insert(slot, (key, lines.clone()));
                lines
            }
        }
    };
    for (path, color) in lines.iter() {
        window.paint_path(path.clone(), *color);
    }
}

/// A disc centred on its parent's top-left corner.
fn disc(radius: f32, color: Hsla) -> Div {
    div().absolute().left(px(-radius)).top(px(-radius)).size(px(radius * 2.)).rounded_full().bg(color)
}

/// A node on a crossing of `view`: a soft glow, the body, a bright core. Nearer nodes are larger.
fn node(view: &View, crossing: (i32, i32), color: u32) -> Div {
    let (x, z) = (crossing.0 as f32, crossing.1 as f32);
    let (left, top) = view.project(x, z);
    // A far task is still a dot you can see.
    let radius = (5. * (3.4 / view.depth(x, z)).min(2.4)).max(2.3);
    let color = Hsla::from(rgb(color));
    div()
        .absolute()
        .left(relative(left))
        .top(relative(top))
        .size_0()
        .child(disc(radius * 4.2, color.opacity(0.10)))
        .child(disc(radius * 2.2, color.opacity(0.22)))
        .child(disc(radius, color))
        .child(disc(radius * 0.38, gpui::white().opacity(0.75)).left(px(-radius * 0.63)).top(px(-radius * 0.63)))
}

/// A coloured dot before a label.
pub fn dot(color: u32) -> Div {
    div().size(px(8.)).flex_none().rounded_full().bg(rgb(color))
}

/// The lattice of an empty place, faded behind its key caps (`panel`) and Home's legend, and in
/// a haze just under the horizon, where the lines would run together.
fn build_floor(
    bounds: Bounds<Pixels>,
    panel: Bounds<Pixels>,
    legend: Option<Bounds<Pixels>>,
) -> Vec<(Path<Pixels>, Hsla)> {
    let around = |b: Bounds<Pixels>, room: (f32, f32), left: f32| Quiet {
        centre: b.center(),
        radius: (f32::from(b.size.width) / 2. + room.0, f32::from(b.size.height) / 2. + room.1),
        left,
    };
    // No hints drawn (a city pane): no quiet ground around them.
    let text = (panel.size.width > px(0.)).then(|| around(panel, (150., 120.), 0.05));
    let legend = legend.map(|legend| around(legend, (110., 40.), 0.));
    let horizon = bounds.origin.y + bounds.size.height * HOME.horizon;
    let haze = |at: Point<Pixels>| (f32::from(at.y - horizon) / 120.).clamp(0., 1.);
    let keep = |at| {
        text.as_ref().map_or(1., |text| text.keep(at)) * legend.as_ref().map_or(1., |legend| legend.keep(at)) * haze(at)
    };
    build_lattice(&HOME, bounds, (0.6, 19.), keep)
}

/// The rows of Home's list, or an empty tab's; `folder`: the tab has a checkout (its explorer).
fn empty_hints(on_home: bool, folder: bool) -> &'static [empty::Hint] {
    empty::empty(if on_home { Surface::Home } else { Surface::Tab }, (0., 0.), false, folder).hints
}

impl Workspace {
    /// An empty pane: the one empty state, as an empty tab's.
    /// Its key caps just above the middle, `above` over them (why a mark left it empty), and the
    /// lattice behind, none in a pane too small for it (`empty::SMALL`). `held`: the modifiers
    /// down now.
    pub(crate) fn render_empty(
        &self,
        floor: Floor,
        above: Option<AnyElement>,
        held: Modifiers,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface = floor.surface(&self.model);
        let (prefix, pane) = match floor {
            Floor::Pane(id) => (format!("empty:{id}"), Some(id)),
            Floor::Main => ("home".to_string(), None),
        };
        let (view, drawn) = (cx.entity_id(), &self.home);
        let folder = self.model.empty_folder(self.at_of(floor)).is_some();
        let hints = self.foot_hints(empty::empty(surface, (f32::MAX, f32::MAX), false, folder).hints, floor, surface);
        let hide_hints = above.is_none() && self.inspecting_city(floor);
        let list = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(measure(drawn, view, move |drawn, bounds| {
                std::mem::replace(drawn.bare.entry(floor).or_default(), bounds) != bounds
            }))
            .children(above)
            .child(self.hint_list(&hints, &prefix, pane, held, cx));
        let lines = self.lattice(floor);
        let place = div().absolute().top_0().left_0().w_full().h(relative(1. - FLOOR_ROOM));
        let place = place.px_4().flex().items_center().justify_center();
        let at = self.at_of(floor);
        // With a folder: its city, where the lattice was.
        let backdrop = self.render_city(floor, at, lines, cx);
        let foot = self.place_box(floor, held, cx);
        let place = if hide_hints {
            drawn.borrow_mut().bare.remove(&floor);
            place
        } else {
            place.child(list)
        };
        div().relative().size_full().overflow_hidden().child(backdrop).child(place).children(foot).into_any_element()
    }

    /// `floor`'s lattice, fading behind its hints (none drawn: none to fade behind): what a place
    /// too small for a city, or with no GPU, draws.
    pub(crate) fn lattice(&self, floor: Floor) -> AnyElement {
        let surface = floor.surface(&self.model);
        let shared = self.home.clone();
        let lines = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                if empty::empty(surface, size, false, false).backdrop == empty::Backdrop::None {
                    return;
                }
                let panel = shared.borrow().bare.get(&floor).copied().unwrap_or_default();
                let build = || build_floor(bounds, panel, None);
                paint_lattice(&shared, floor, (bounds, [panel, Bounds::default()]), build, window);
            },
        );
        lines.absolute().size_full().into_any_element()
    }

    /// `floor` keeps the new-task box at its foot (`Model::box_place`).
    pub(crate) fn has_foot(&self, floor: Floor) -> bool {
        self.foot_of(floor, self.model.box_place())
    }

    /// `floor` is the empty place `tab`, by id.
    fn foot_of(&self, floor: Floor, tab: Option<u32>) -> bool {
        let Some(tab) = tab else { return false };
        match floor {
            Floor::Main => self.model.layout.as_ref().is_none(),
            Floor::Pane(id) => self.model.tab_of(id) == Some(tab),
        }
    }

    /// `hints` less New task where the box is at the place's foot: it says the same. A closed
    /// conversation of the workspace in New task's place, before it (`Model::reopens_conversation`).
    fn foot_hints(&self, hints: &[empty::Hint], floor: Floor, surface: Surface) -> Vec<empty::Hint> {
        let foot = self.has_foot(floor);
        let mut hints: Vec<_> = hints.iter().copied().filter(|hint| !(foot && *hint == empty::Hint::NewTask)).collect();
        if self.model.reopens_conversation(surface) {
            let at = hints.iter().position(|hint| *hint == empty::Hint::NewTask).unwrap_or(hints.len());
            hints.insert(at, empty::Hint::Conversation);
        }
        hints
    }

    /// The new-task box at an empty place's foot: the user's box while open there; else blurred,
    /// the line Esc put aside (or the question) and ⌘N, a click away. None while open elsewhere.
    fn place_box(&self, floor: Floor, held: Modifiers, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The flag off: the user's open box alone, over the place; nothing under it moves.
        let open = self.model.compose_at_foot() && self.foot_of(floor, self.model.empty_place());
        if !self.has_foot(floor) && !open {
            return None;
        }
        let shown = if self.model.compose_at_foot() {
            self.render_new_task_centred(relative(1.).into(), cx).into_any_element()
        } else if self.model.compose.is_none() {
            let keymap = cx.key_bindings();
            let stroke = crate::keycaps::stroke(&keymap.borrow(), ottospace_core::commands::Command::NewTask);
            let (text, colour) = match self.model.kept_line() {
                Some(line) => (line.lines().next().unwrap_or_default().to_string(), theme::TEXT),
                None => ("What needs doing?".to_string(), theme::MUTED),
            };
            let line = move |this: &Self, cx: &mut Context<Self>| {
                crate::dialog::panel(theme::BORDER_STRONG)
                    .id("place-box")
                    .relative()
                    .p_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(theme::COMPOSE)))
                    .child(div().flex_1().min_w_0().truncate().text_color(rgb(colour)).child(text))
                    .children(stroke.as_ref().map(|stroke| crate::keycaps::key_caps(&stroke, held, false)))
                    .child(this.controls.mark("place-box"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)))
            };
            // Its page's closed line once that painted (`chat_page::task_box`).
            self.box_page_or(line, cx)
        } else {
            return None;
        };
        let foot = div().absolute().bottom(px(FOOT_MARGIN)).left_0().w_full().px_6().flex().justify_center();
        Some(foot.child(div().w_full().max_w(px(FOOT_WIDTH)).child(shown)).into_any_element())
    }

    /// The home screen: the lattice with a node for each listed task, its heading and key caps
    /// with the tasks that need the user under them, and a legend. `None`: an empty tab of a
    /// workspace, the lattice and the key caps only. `held`: the modifiers down now.
    pub(crate) fn render_home(&self, home: Option<Home<'_>>, held: Modifiers, cx: &mut Context<Self>) -> AnyElement {
        let on_home = home.is_some();
        let folder = !on_home && self.model.empty_folder(self.at_of(Floor::Main)).is_some();
        let home = home.unwrap_or_default();
        let (counts, view, drawn) = (home.counts, cx.entity_id(), &self.home);
        let any = on_home && counts.total() > 0;
        let muted = || div().text_xs().text_color(rgb(theme::MUTED));
        drawn.borrow_mut().nodes.clear();

        // Far nodes first, so a near node's glow lies over them.
        let mut nodes = home.nodes;
        nodes.sort_by(|a, b| {
            let depth = |n: &ottospace_core::home::Node| HOME.depth(n.crossing.0 as f32, n.crossing.1 as f32);
            depth(b).total_cmp(&depth(a))
        });
        let nodes: Vec<Div> = nodes
            .into_iter()
            .filter_map(|n| {
                let (id, title) = (n.task, self.model.tasks.get(n.task)?.title.clone());
                let group: SharedString = format!("home-node-{id}").into();
                // The label opens toward the middle, so it stays inside the window.
                let on_right = HOME.project(n.crossing.0 as f32, n.crossing.1 as f32).0 > 0.6;
                let label = div()
                    .absolute()
                    .top(px(-30.))
                    .when(on_right, |d| d.right(px(TARGET)))
                    .when(!on_right, |d| d.left(px(TARGET)))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(theme::SELECTED))
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_xs()
                    .whitespace_nowrap()
                    .child(title)
                    .invisible()
                    .group_hover(group.clone(), |s| s.visible());
                // Larger than the dot, so a far node is not hard to hit.
                let target = div()
                    .id(("home-node", id as usize))
                    .group(group)
                    .absolute()
                    .left(px(-TARGET))
                    .top(px(-TARGET))
                    .size(px(TARGET * 2.))
                    .cursor_pointer()
                    .on_click(open_task(id, cx))
                    .child(self.controls.mark(format!("home-node:{id}")))
                    .child(measure(drawn, view, move |drawn, bounds| {
                        drawn.nodes.push((id, bounds));
                        false
                    }))
                    .child(div().absolute().left(px(TARGET)).top(px(TARGET)).size_0().child(label));
                Some(node(&HOME, n.crossing, theme::task(n.group)).child(target))
            })
            .collect();

        // Home's house and name over the key caps; an empty tab's caps alone.
        let heading = on_home.then(|| {
            let house = svg().path(HOME_ICON).size(px(16.)).flex_none().text_color(rgb(theme::MUTED));
            div().flex().items_center().gap_2().text_base().child(house).child(HOME_NAME)
        });
        drawn.borrow_mut().heading = heading.as_ref().map(|_| HOME_NAME);
        let line = div()
            .id("home-workspace")
            .occlude()
            // It hides the floor from the root's pointer: moving onto it ends the city's beacon.
            .on_mouse_move(
                cx.listener(|this, e: &gpui::MouseMoveEvent, window, cx| this.city_hover(e.position, window, cx)),
            )
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .children(heading)
            .child(div().pt_2().child(self.hint_list(
                &self.foot_hints(
                    empty_hints(on_home, folder),
                    Floor::Main,
                    if on_home { Surface::Home } else { Surface::Tab },
                ),
                "home",
                None,
                held,
                cx,
            )));

        let rows: Vec<_> = (home.needs_you.iter().enumerate())
            .map(|(i, task)| {
                div()
                    .id(("home-needs-you", task.id as usize))
                    .min_h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(i > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::SELECTED)))
                    .on_click(open_task(task.id, cx))
                    .child(self.controls.mark(format!("home-row:{}", task.id)))
                    .child(dot(theme::task(Group::NeedsYou)))
                    .children(task_title_cells(task, self.on(ottospace_core::features::Feature::TaskNames)))
                    .children(task_tags_cell(self.model.task_tags(task), 140.))
            })
            .collect();
        let needs_you = (!rows.is_empty()).then(|| {
            let title = div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::task(Group::NeedsYou)));
            let heading = div()
                .px_1()
                .flex()
                .items_baseline()
                .gap_2()
                .text_xs()
                .child(title.child(Group::NeedsYou.title()))
                .child(muted().child(counts.needs_you.to_string()))
                .child(div().flex_1())
                .child(muted().child("⌘J next"));
            let list = div()
                .occlude()
                .rounded_lg()
                .bg(rgb(theme::RAISED))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .overflow_hidden();
            div().flex().flex_col().gap_2().child(heading).child(list.children(rows))
        });
        let running = any.then(|| {
            let label = format!("{} · {}", Group::Running.title(), counts.running);
            div().flex().items_center().gap_2().child(dot(theme::task(Group::Running))).child(label)
        });
        let under = muted().px_1().flex().flex_wrap().gap_x_4().children(running);
        let text = div()
            .relative()
            .w(px(560.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(measure(drawn, view, move |drawn, bounds| {
                let panel = if on_home { &mut drawn.panel } else { drawn.bare.entry(Floor::Main).or_default() };
                std::mem::replace(panel, bounds) != bounds
            }))
            .child(line)
            .children(needs_you)
            .child(under);
        // Home's text near the top; an empty tab's caps just above the middle, the floor under them.
        let panel = match on_home {
            true => div().absolute().top(relative(BOX_TOP)).left_0().w_full(),
            false => div().absolute().top_0().left_0().w_full().h(relative(1. - FLOOR_ROOM)).items_center(),
        };
        let panel = panel.px_4().flex().justify_center().child(text);

        if on_home && !any {
            drawn.borrow_mut().legend = Bounds::default();
        }
        let legend = any.then(|| {
            let item = |group: Group, count: usize| {
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(dot(theme::task(group)).size(px(7.)))
                    .child(format!("{} {count}", group.title()))
            };
            div()
                .absolute()
                .left(px(20.))
                .bottom(px(14.))
                .flex()
                .gap_4()
                .text_size(px(11.))
                .text_color(rgb(theme::MUTED))
                .child(measure(drawn, view, |drawn, bounds| std::mem::replace(&mut drawn.legend, bounds) != bounds))
                .child(item(Group::NeedsYou, counts.needs_you))
                .child(item(Group::Running, counts.running))
                .child(item(Group::Captured, counts.captured))
                .children((counts.on_hold > 0).then(|| item(Group::OnHold, counts.on_hold)))
                .child(item(Group::Done, counts.done))
        });

        let shared = drawn.clone();
        let lines = canvas(
            {
                let drawn = drawn.clone();
                move |bounds, _: &mut Window, cx: &mut App| {
                    // Home's area only: Home's nodes keep clear of its text as parts of it.
                    if on_home && std::mem::replace(&mut drawn.borrow_mut().area, bounds) != bounds {
                        cx.defer(move |cx| cx.notify(view));
                    }
                }
            },
            move |bounds, _, window, _| {
                let drawn = shared.borrow();
                let (panel, legend) = if on_home {
                    (drawn.panel, drawn.legend)
                } else {
                    (drawn.bare.get(&Floor::Main).copied().unwrap_or_default(), Bounds::default())
                };
                drop(drawn);
                let build = || build_floor(bounds, panel, any.then_some(legend));
                paint_lattice(&shared, Floor::Main, (bounds, [panel, legend]), build, window);
            },
        );
        // A task's empty tab, its files read: the city is the floor.
        let tab = At::Tab(self.model.tabs[self.model.active].id);
        let panel = if !on_home && self.inspecting_city(Floor::Main) {
            drawn.borrow_mut().bare.remove(&Floor::Main);
            None
        } else {
            Some(panel)
        };
        let floor = self.render_city(Floor::Main, tab, lines.absolute().size_full().into_any_element(), cx);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(floor)
            .children(nodes)
            .children(panel)
            .children(legend)
            .children((!on_home).then(|| self.place_box(Floor::Main, held, cx)).flatten())
            .into_any_element()
    }
}
