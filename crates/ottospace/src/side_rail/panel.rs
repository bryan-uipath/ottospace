//! A pinned app's layout panel: a map of the display, the app's roles by rank with the window each has now, and
//! what to do. And its projector: each place at full size on the display, lit from the app's icon. Both draw
//! what a click on the icon would do (`side_rail_menu_plan`). Design: `docs/ai/side-rail/layouts.md`.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Hsla, MouseButton, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels,
    Point, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, relative, size,
};
use ottospace_core::ax::Frame;
use ottospace_core::model::side_rail::{
    Act, MENU_GAP, MENU_HEAD, MENU_LEFT, MENU_LEFT_MOST, MENU_MAP, MENU_PAD, MENU_ROLE, MENU_ROW, MENU_WORDS, MenuRow,
    Side,
};
use ottospace_core::motion::Anim;
use ottospace_core::projector::{self, ON_MS};
use ottospace_core::window_layout::{Change, Place, Plan};
use ottospace_core::{Action, Origin, theme};

use super::{Pinned, Press};
use crate::Workspace;
use crate::ask_panel::test_run;
use crate::dial::{colour, stroke};
use crate::look::rgb;
use crate::motion::Clock;

/// The panels open meanwhile.
const OPENS: Duration = Duration::from_millis(60);
/// The blueprint's squares, and how far in from its place a window's outline is drawn.
const SQUARE: f32 = 32.;
const IN: f32 = 6.;

/// What the user holds in the panel.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Role(&'static str),
    Divider,
}

/// What the shell holds of the open panel.
#[derive(Default)]
pub(super) struct Panel {
    /// The role under the pointer: its window and its place are lit.
    lit: Option<&'static str>,
    held: Option<Held>,
    /// It moved since it was taken: a click alone changes nothing.
    moved: bool,
    /// Changes to carry out at the next tick, and whether each is the last of its drag.
    changes: Vec<(Change, bool)>,
    lamp: Option<Clock>,
}

impl Panel {
    pub(super) fn busy(&self) -> bool {
        self.held.is_some() || !self.changes.is_empty()
    }

    /// The pointer is the drag's: off the panel, that stays.
    pub(super) fn held(&self) -> bool {
        self.held.is_some()
    }
}

/// The area a plan's places fill.
fn whole(places: &[Place]) -> Option<Frame> {
    let (first, last) = (places.first()?.to, places.last()?.to);
    Some(Frame { w: last.x + last.w - first.x, ..first })
}

fn number(n: usize) -> gpui::Div {
    let tile = div().flex_none().size(px(17.)).rounded(px(5.)).bg(rgb(theme::BORDER_STRONG)).text_size(px(11.));
    tile.flex().items_center().justify_center().child(n.to_string())
}

/// A row's name in its control's id: `side-rail:menu-keep`.
pub(super) fn menu_id(row: MenuRow) -> &'static str {
    match row {
        MenuRow::Snap => "snap",
        MenuRow::Back => "back",
        MenuRow::Keep => "keep",
        MenuRow::Forget => "forget",
        MenuRow::Unpin => "unpin",
    }
}

impl Workspace {
    /// The panel's changes, and its lamp: on once with it.
    pub(super) fn layout_panel_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let menu = self.model.side_rail_menu().map(|(menu, _)| (menu.app.clone(), menu.bundle.clone()));
        let Some((app, bundle)) = menu else {
            self.side_rail.panel = Panel::default();
            return;
        };
        if self.side_rail.panel.lamp.is_none() {
            let mut lamp = Clock::new(Anim::Projector, None, Duration::from_secs_f32(ON_MS / 1000.));
            lamp.begin(Instant::now() + OPENS);
            self.side_rail.panel.lamp = Some(lamp);
        }
        // The windows it divided are gone, and with them what hears it let go.
        let divides = self.model.side_rail_menu_plan().is_some_and(|plan| plan.places.len() > 1);
        self.side_rail.panel.held.take_if(|held| *held == Held::Divider && !divides);
        for (change, done) in std::mem::take(&mut self.side_rail.panel.changes) {
            let act = Act::Shape { app: app.clone(), bundle: bundle.clone(), change, done };
            self.dispatch(Action::SideRail(act), Origin::User, window, cx);
            cx.notify();
        }
    }

    /// What the panel and the projector draw, to see whether it is news.
    pub(super) fn layout_panel_drawn(&self) -> String {
        self.model
            .side_rail_menu_plan()
            .map(|plan| format!("{plan:?} {:?}", self.side_rail.panel.lit))
            .unwrap_or_default()
    }

    fn layout_take(&mut self, held: Held, cx: &mut Context<Self>) {
        if self.input == Origin::User {
            (self.side_rail.panel.held, self.side_rail.panel.moved) = (Some(held), false);
            cx.notify();
            ottospace_mac::wake::post();
        }
    }

    /// The pointer moved with something held, or let it go: `change` is where it is by now.
    fn layout_held(&mut self, change: Change, let_go: bool, cx: &mut Context<Self>) {
        let panel = &mut self.side_rail.panel;
        if panel.held.is_none() || self.input != Origin::User {
            return;
        }
        panel.moved |= !let_go;
        if panel.moved {
            // Only where it is now matters.
            panel.changes.retain(|(_, done)| *done);
            panel.changes.push((change, let_go));
        }
        if let_go {
            panel.held = None;
        }
        cx.notify();
        ottospace_mac::wake::post();
    }

    /// Over what a drag is measured by: `change` is what one of its own is at a point, off the panel too. It listens
    /// before one starts: let go at once, that is heard.
    fn layout_follows(
        &self,
        change: impl Fn(&Self, Point<Pixels>, Bounds<Pixels>) -> Option<Change> + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ws = cx.entity().downgrade();
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            let (moves, ends) = ((ws.clone(), change.clone()), (ws, change));
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    let let_go = event.pressed_button != Some(MouseButton::Left);
                    let _ = moves.0.update(cx, |this, cx| {
                        if let Some(change) = (moves.1)(this, event.position, bounds) {
                            this.layout_held(change, let_go, cx);
                        }
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    let _ = ends.0.update(cx, |this, cx| {
                        if let Some(change) = (ends.1)(this, event.position, bounds) {
                            this.layout_held(change, true, cx);
                        }
                    });
                }
            });
        };
        canvas(|_, _, _| {}, paint).absolute().inset_0().into_any_element()
    }

    pub(super) fn layout_panel_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, rows) = self.model.side_rail_menu()?;
        let plan = self.model.side_rail_menu_plan()?;
        let pinned = self.side_rail.apps.iter().find(|app| app.app == menu.app);
        let name = pinned.map_or_else(|| menu.app.clone(), Pinned::name);
        let placed = self.model.side_rail_layout(&menu.app, menu.bundle.as_deref());
        let (saved, n) = (menu.saved, menu.windows);
        let says = match () {
            _ if saved => "Saved. A click on the icon goes by it.",
            _ if plan.places.is_empty() => "No window open. A click on the icon opens one.",
            _ if !placed && plan.left.is_empty() => "A click on the icon fills the display.",
            _ if !placed => "Fills the display. Save a layout to place them all.",
            _ => "The highest one open is the big one. Drag to rank.",
        };
        let words = div().h(px(MENU_WORDS as f32)).flex_none().px_1().flex().flex_col().gap(px(2.));
        let words = words.child(div().flex_none().h(px(20.)).child(crate::cut_text(name).text_sm()));
        let words = words.child(div().text_xs().text_color(rgb(theme::MUTED)).child(crate::cut_text(says.to_string())));
        let rows = rows.into_iter().map(|row| {
            let id = menu_id(row);
            let label = match row {
                MenuRow::Snap => "Put them there now".to_string(),
                MenuRow::Back => "Put windows back".into(),
                MenuRow::Keep if n == 1 => "Save layout from the window here".into(),
                MenuRow::Keep => format!("Save layout from the {n} windows here"),
                MenuRow::Forget => "Reset layout".into(),
                MenuRow::Unpin => "Unpin from the rail".into(),
            };
            div()
                .id(id)
                .h(px(MENU_ROW as f32))
                .flex_none()
                .px_1()
                .flex()
                .items_center()
                .rounded(px(5.))
                .text_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(label)
                .child(self.controls.mark(format!("side-rail:menu-{id}")))
                .on_click(cx.listener(move |this, _, _, _| this.side_rail_pressed(Press::Row(row))))
        });
        let rows: Vec<_> = rows.collect();
        let map = self.layout_map(&plan, cx);
        let roles = self.layout_roles(&plan, cx);
        let panel = div().size_full().flex().flex_col().overflow_hidden().rounded(px(9.)).border_1();
        let panel = panel.p(px(MENU_PAD as f32 - 1.)).border_color(rgb(theme::BORDER_STRONG)).bg(rgb(theme::RAISED));
        let gap = || div().flex_none().h(px(MENU_GAP as f32));
        let panel = panel.child(words).children(map.map(|map| div().flex_none().child(map).child(gap())));
        Some(panel.child(roles).children(left_alone(&plan)).child(gap()).children(rows).into_any_element())
    }

    /// The display, each window where it would go, and the big area's edge to drag.
    fn layout_map(&self, plan: &Plan, cx: &mut Context<Self>) -> Option<AnyElement> {
        let area = whole(&plan.places)?;
        let several = plan.places.len() > 1;
        let cells = plan.places.iter().enumerate().map(|(at, place)| {
            let [x, y, w, h] = place.to.share(area);
            let lit = self.side_rail.panel.lit == Some(place.role.id);
            let (line, back) = match (lit, at == 0 && several) {
                (true, _) => (colour(theme::PRIMARY), colour(theme::PRIMARY).opacity(0.3)),
                (_, true) => (colour(theme::PRIMARY).opacity(0.55), colour(theme::PRIMARY).opacity(0.12)),
                _ => (colour(theme::BORDER_STRONG), colour(theme::RAISED)),
            };
            let cell = div().size_full().rounded(px(5.)).border_1().border_color(line).bg(back).overflow_hidden();
            let cell = cell.flex().items_center().justify_center().gap_1().text_xs().child(number(at + 1));
            // A low one has room for its number alone.
            let cell = cell.when(h > 0.25, |cell| cell.child(place.role.name));
            let at = div().absolute().left(relative(x)).top(relative(y)).w(relative(w)).h(relative(h));
            at.p(px(2.)).child(cell)
        });
        let map = div().relative().h(px(MENU_MAP as f32)).rounded(px(7.)).border_1().overflow_hidden();
        let map = map.border_color(rgb(theme::BORDER)).bg(rgb(theme::BACKGROUND)).children(cells.collect::<Vec<_>>());
        if !several {
            return Some(map.into_any_element());
        }
        let divides = self.side_rail.panel.held == Some(Held::Divider);
        let grip = div().w(px(3.)).h(px(30.)).rounded_full();
        let grip = grip.bg(rgb(if divides { theme::PRIMARY } else { theme::MUTED }));
        let divider = div()
            .id("layout-divider")
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(plan.big as f32))
            .ml(px(-7.))
            .w(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .child(grip)
            .children(test_run().then(|| self.controls.mark("side-rail:divider")))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.layout_take(Held::Divider, cx)));
        let follows = self.layout_follows(
            |this, at, map| {
                let held = this.side_rail.panel.held == Some(Held::Divider);
                held.then(|| Change::Big(f64::from((at.x - map.origin.x) / map.size.width)))
            },
            cx,
        );
        Some(map.child(divider).child(follows).into_any_element())
    }

    /// The roles, the highest first, each with its windows: dragged to rank them.
    fn layout_roles(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let ranks = plan.roles.len() > 1;
        let rows = plan.roles.iter().map(|role| {
            let id = role.id;
            let own: Vec<_> = plan.places.iter().enumerate().filter(|(_, place)| place.role.id == id).collect();
            let titles: Vec<&str> = own.iter().map(|(_, place)| titled(&place.title)).collect();
            let number = own.first().map(|(at, _)| number(at + 1));
            let none = number.is_none();
            let number = number.unwrap_or_else(|| div().flex_none().size(px(17.)));
            let titles = if none { "Not open".to_string() } else { titles.join(", ") };
            let words = div().flex_1().min_w_0().flex().flex_col();
            let words = words.child(div().text_sm().line_height(px(18.)).child(role.name));
            let words = words.child(
                div().text_xs().line_height(px(15.)).text_color(rgb(theme::MUTED)).child(crate::cut_text(titles)),
            );
            let held = self.side_rail.panel.held == Some(Held::Role(id));
            div()
                .id(id)
                .relative()
                .h(px(MENU_ROLE as f32))
                .flex_none()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(6.))
                .when(held, |row| row.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .when(ranks, |row| if held { row.cursor_grabbing() } else { row.cursor_grab() })
                .when(none, |row| row.text_color(rgb(theme::MUTED)))
                .child(number)
                .child(words)
                .when(ranks, |row| row.child(grip()))
                .children(test_run().then(|| self.controls.mark(format!("side-rail:role-{id}"))))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    let lit = &mut this.side_rail.panel.lit;
                    if *over || *lit == Some(id) {
                        *lit = over.then_some(id);
                        cx.notify();
                        ottospace_mac::wake::post();
                    }
                }))
                .when(ranks, |row| {
                    row.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.layout_take(Held::Role(id), cx)),
                    )
                })
        });
        let rows: Vec<_> = rows.collect();
        let follows = self.layout_follows(
            |this, at, list| {
                let Some(Held::Role(role)) = this.side_rail.panel.held else { return None };
                let to = (f32::from(at.y - list.origin.y) / MENU_ROLE as f32).max(0.) as usize;
                Some(Change::Rank { role: role.into(), to })
            },
            cx,
        );
        div().relative().flex_none().flex().flex_col().children(rows).child(follows).into_any_element()
    }

    /// The blueprint over the rail's display, or over this window in a test run.
    pub(super) fn projector_view(&mut self, window: &Window) -> Option<AnyElement> {
        let (over, lamp) = self.model.side_rail_projector()?;
        let plan = self.model.side_rail_menu_plan()?;
        if plan.places.is_empty() {
            return None;
        }
        let left = self.model.side_rail()?.side == Side::Left;
        let clock = self.side_rail.panel.lamp.as_mut();
        let alpha = projector::alpha(clock.map_or(Some(0.), |lamp| lamp.frame(window)).unwrap_or(1.));
        let lit = self.side_rail.panel.lit.filter(|id| plan.places.iter().any(|place| place.role.id == *id));
        let bright = |place: &Place| lit.is_none_or(|id| id == place.role.id);
        let labels = plan.places.iter().enumerate().map(|(at, place)| {
            let [x, y, w, h] = place.to.clip(&over).share(over);
            let label = div().absolute().left(px(IN + 14.)).bottom(px(IN + 10.)).flex().flex_col();
            let label = label.child(div().text_xl().child(format!("{} {}", at + 1, place.role.name)));
            let sized = format!("{:.0} × {:.0}", place.to.w, place.to.h);
            let label = label.child(div().text_xs().opacity(0.8).child(sized));
            let mark = test_run().then(|| self.controls.mark(format!("side-rail:place-{}", place.role.id)));
            let at =
                div().absolute().left(relative(x)).top(relative(y)).w(relative(w)).h(relative(h)).overflow_hidden();
            at.opacity(if bright(place) { 1. } else { 0.45 }).child(label).children(mark)
        });
        let labels: Vec<_> = labels.collect();
        let shines = plan.places.iter().map(|place| Shine {
            to: place.to.clip(&over),
            from: (lit == Some(place.role.id)).then(|| place.from.clip(&over)).filter(|f| f.w > 1. && f.h > 1.),
            lit: lit == Some(place.role.id),
            alpha: alpha * if bright(place) { 1. } else { 0.4 },
        });
        let shines: Vec<_> = shines.collect();
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut gpui::App| {
            paint_paper(bounds, left, alpha, window);
            let scale = (f32::from(bounds.size.width) / over.w as f32, f32::from(bounds.size.height) / over.h as f32);
            let at = |(x, y): (f64, f64)| {
                bounds.origin + point(px((x - over.x) as f32 * scale.0), px((y - over.y) as f32 * scale.1))
            };
            let rect = |f: Frame| Bounds::from_corners(at((f.x, f.y)), at((f.x + f.w, f.y + f.h)));
            for shine in &shines {
                paint_beam(at(lamp), projector::beam(lamp, shine.to).map(at), left, shine.alpha, window);
            }
            for shine in &shines {
                paint_place(rect(shine.to), shine.lit, shine.alpha, window);
                if let Some(from) = shine.from {
                    stroke(window, outline(rect(from), 3., None), hue().opacity(0.8 * shine.alpha));
                }
            }
        };
        let view = div().relative().size_full().overflow_hidden().text_color(rgb(theme::TEXT));
        let paper = canvas(|_, _, _| {}, paint).absolute().size_full();
        Some(view.child(paper).child(div().absolute().inset_0().opacity(alpha).children(labels)).into_any_element())
    }
}

fn titled(title: &str) -> &str {
    if title.trim().is_empty() { "Untitled" } else { title }
}

/// Two columns of dots: what is dragged.
fn grip() -> impl IntoElement {
    let dots = || {
        let dot = || div().size(px(2.)).rounded_full().bg(rgb(theme::SCROLL_THUMB_HELD));
        div().flex().flex_col().gap(px(2.)).children([dot(), dot(), dot()])
    };
    div().flex_none().flex().gap(px(2.)).pr_1().child(dots()).child(dots())
}

/// The windows a click leaves where they are.
fn left_alone(plan: &Plan) -> Option<impl IntoElement + use<>> {
    let (n, most) = (plan.left.len(), MENU_LEFT_MOST);
    let named = if n > most { most - 1 } else { n };
    let mut lines: Vec<String> = plan.left[..named].iter().map(|title| titled(title).to_string()).collect();
    if n > most {
        lines.push(format!("and {} more", n - named));
    }
    let line = |text| div().h(px(MENU_LEFT as f32)).flex_none().px_1().text_xs().child(crate::cut_text(text));
    let head = div().h(px(MENU_HEAD as f32)).flex_none().px_1().pt(px(6.)).text_xs().child("Left alone");
    let list = div().flex_none().flex().flex_col().text_color(rgb(theme::MUTED));
    (n > 0).then(|| list.child(head).children(lines.into_iter().map(line)))
}

/// One place as the projector draws it.
struct Shine {
    to: Frame,
    /// Where its window is now, while it is lit.
    from: Option<Frame>,
    lit: bool,
    alpha: f32,
}

fn hue() -> Hsla {
    colour(theme::PRIMARY)
}

/// Brighter at the lamp's side.
fn falls(left: bool, near: Hsla, far: Hsla) -> gpui::Background {
    linear_gradient(if left { 90. } else { 270. }, linear_color_stop(near, 0.), linear_color_stop(far, 1.))
}

fn paint_paper(at: Bounds<Pixels>, left: bool, alpha: f32, window: &mut Window) {
    window.paint_quad(fill(at, falls(left, hue().opacity(0.2 * alpha), hue().opacity(0.06 * alpha))));
    let line = hue().opacity(0.1 * alpha);
    let (w, h) = (f32::from(at.size.width), f32::from(at.size.height));
    for x in (1..(w / SQUARE) as usize + 1).map(|n| n as f32 * SQUARE) {
        window.paint_quad(fill(Bounds::new(at.origin + point(px(x), px(0.)), size(px(1.), px(h))), line));
    }
    for y in (1..(h / SQUARE) as usize + 1).map(|n| n as f32 * SQUARE) {
        window.paint_quad(fill(Bounds::new(at.origin + point(px(0.), px(y)), size(px(w), px(1.))), line));
    }
}

fn paint_beam(lamp: Point<Pixels>, ends: [Point<Pixels>; 2], left: bool, alpha: f32, window: &mut Window) {
    let mut beam = PathBuilder::fill();
    beam.move_to(lamp);
    ends.iter().for_each(|end| beam.line_to(*end));
    beam.close();
    if let Ok(beam) = beam.build() {
        window.paint_path(beam, falls(left, hue().opacity(0.34 * alpha), hue().opacity(0.02 * alpha)));
    }
    for end in ends {
        let mut edge = PathBuilder::stroke(px(1.));
        edge.move_to(lamp);
        edge.line_to(end);
        stroke(window, edge, hue().opacity(0.4 * alpha));
    }
}

fn outline(at: Bounds<Pixels>, width: f32, dash: Option<f32>) -> PathBuilder {
    let mut path = PathBuilder::stroke(px(width));
    if let Some(dash) = dash {
        path = path.dash_array(&[px(dash), px(dash)]);
    }
    path.move_to(at.origin);
    path.line_to(at.top_right());
    path.line_to(at.bottom_right());
    path.line_to(at.bottom_left());
    path.close();
    path
}

/// A place: dashed, its corners marked; the lit one whole, and glowing.
fn paint_place(at: Bounds<Pixels>, lit: bool, alpha: f32, window: &mut Window) {
    let at = at.dilate(px(-IN));
    window.paint_quad(fill(at, hue().opacity(if lit { 0.24 } else { 0.09 } * alpha)));
    if lit {
        for (width, share) in [(16., 0.1), (9., 0.2), (2.5, 1.)] {
            stroke(window, outline(at, width, None), hue().opacity(share * alpha));
        }
    } else {
        stroke(window, outline(at, 1.5, Some(7.)), hue().opacity(0.85 * alpha));
    }
    let arm = px(16.);
    for (corner, x, y) in
        [(at.origin, 1., 1.), (at.top_right(), -1., 1.), (at.bottom_right(), -1., -1.), (at.bottom_left(), 1., -1.)]
    {
        let mut path = PathBuilder::stroke(px(2.5));
        path.move_to(corner + point(px(0.), arm * y));
        path.line_to(corner);
        path.line_to(corner + point(arm * x, px(0.)));
        stroke(window, path, colour(theme::TEXT).opacity(0.85 * alpha));
    }
}
