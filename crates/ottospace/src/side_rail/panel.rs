//! A pinned app's layout panel: a map of the display, the windows a click places there, and what to do. And its projector: each place at full size on the display, lit from the app's icon. Both draw
//! what a click on the icon would do (`side_rail_menu_plan`). Design: `docs/ai/side-rail/layouts.md`.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Hsla, PathBuilder, Pixels, Point, Window, canvas, div, fill, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, size,
};
use ottospace_core::ax::Frame;
use ottospace_core::model::side_rail::{
    MENU_GAP, MENU_HEAD, MENU_LEFT, MENU_LEFT_MOST, MENU_MAP, MENU_PAD, MENU_ROW, MENU_RULE, MENU_WINDOW, MENU_WORDS,
    MenuRow, Side,
};
use ottospace_core::motion::Anim;
use ottospace_core::projector::{self, ON_MS};
use ottospace_core::same_title::{self, Listed};
use ottospace_core::theme;
use ottospace_core::window_layout::{Place, Plan};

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

/// What the shell holds of the open panel.
#[derive(Default)]
pub(super) struct Panel {
    /// The window whose row is under the pointer: it and its place are lit.
    lit: Option<u32>,
    lamp: Option<Clock>,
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
    /// The panel's lamp: on once with it.
    pub(super) fn layout_panel_tick(&mut self) {
        if self.model.side_rail_menu().is_none() {
            self.side_rail.panel = Panel::default();
        } else if self.side_rail.panel.lamp.is_none() {
            let mut lamp = Clock::new(Anim::Projector, None, Duration::from_secs_f32(ON_MS / 1000.));
            lamp.begin(Instant::now() + OPENS);
            self.side_rail.panel.lamp = Some(lamp);
        }
    }

    /// What the panel and the projector draw, to see whether it is news.
    pub(super) fn layout_panel_drawn(&self) -> String {
        self.model
            .side_rail_menu_plan()
            .map(|plan| format!("{plan:?} {:?}", self.side_rail.panel.lit))
            .unwrap_or_default()
    }

    pub(super) fn layout_panel_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, rows) = self.model.side_rail_menu()?;
        let plan = self.model.side_rail_menu_plan()?;
        let pinned = self.side_rail.apps.iter().find(|app| app.app == menu.app);
        let name = pinned.map_or_else(|| menu.app.clone(), Pinned::name);
        let (saved, n) = (menu.saved, menu.windows);
        let says = match () {
            _ if saved => "Saved. A click on the icon goes by it.",
            _ if plan.places.is_empty() => "No window open. A click on the icon opens one.",
            _ if plan.saved.is_some() => "A click puts these where you saved them.",
            _ if plan.left.is_empty() => "A click on the icon fills the display.",
            _ => "No layout yet. Arrange windows, then save.",
        };
        let words = div().h(px(MENU_WORDS as f32)).flex_none().px_1().flex().flex_col().gap(px(2.));
        let words = words.child(div().flex_none().h(px(20.)).child(crate::cut_text(name).text_sm()));
        let words = words.child(div().text_xs().text_color(rgb(theme::MUTED)).child(crate::cut_text(says.to_string())));
        let rows = rows.into_iter().map(|row| {
            let id = menu_id(row);
            let (icon, label) = match row {
                MenuRow::Snap if plan.saved.is_some() => ("icons/layout.svg", "Apply saved layout".to_string()),
                MenuRow::Snap => ("icons/fill-expand.svg", "Fill the display".into()),
                MenuRow::Back => ("icons/undo.svg", "Undo last move".into()),
                MenuRow::Keep if n == 1 => ("icons/save-layout.svg", "Save current layout (1 window)".into()),
                MenuRow::Keep => ("icons/save-layout.svg", format!("Save current layout ({n} windows)")),
                MenuRow::Forget => ("icons/trash.svg", "Delete saved layout".into()),
                MenuRow::Unpin => ("icons/pin.svg", "Unpin from the rail".into()),
            };
            let icon = gpui::svg().path(icon).flex_none().size(px(16.)).text_color(rgb(theme::MUTED));
            div()
                .id(id)
                .h(px(MENU_ROW as f32))
                .flex_none()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(5.))
                .text_sm()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(icon)
                .child(label)
                .child(self.controls.mark(format!("side-rail:menu-{id}")))
                .on_click(cx.listener(move |this, _, _, _| this.side_rail_pressed(Press::Row(row))))
        });
        let rows: Vec<_> = rows.collect();
        let map = self.layout_map(&plan);
        let list = self.layout_windows(&plan, cx);
        let panel = div().size_full().flex().flex_col().overflow_hidden().rounded(px(9.)).border_1();
        let panel = panel.p(px(MENU_PAD as f32 - 1.)).border_color(rgb(theme::BORDER_STRONG)).bg(rgb(theme::RAISED));
        let gap = || div().flex_none().h(px(MENU_GAP as f32));
        // What a click does above, what else can be done below.
        let line = div().w_full().h(px(1.)).bg(rgb(theme::BORDER_STRONG));
        let rule = div().flex_none().h(px(MENU_RULE as f32)).flex().items_center().child(line);
        let panel = panel.child(words).children(map.map(|map| div().flex_none().child(map).child(gap())));
        Some(panel.child(list).children(left_alone(&plan)).child(rule).children(rows).into_any_element())
    }

    /// The display, each window where it would go.
    fn layout_map(&self, plan: &Plan) -> Option<AnyElement> {
        let several = plan.places.len() > 1;
        let cells = plan.places.iter().enumerate().map(|(at, place)| {
            let [x, y, w, h] = place.to.share(plan.area);
            let lit = self.side_rail.panel.lit == Some(place.window);
            let (line, back) = match (lit, at == 0 && several) {
                (true, _) => (colour(theme::PRIMARY), colour(theme::PRIMARY).opacity(0.3)),
                (_, true) => (colour(theme::PRIMARY).opacity(0.55), colour(theme::PRIMARY).opacity(0.12)),
                _ => (colour(theme::BORDER_STRONG), colour(theme::RAISED)),
            };
            let cell = div().size_full().rounded(px(5.)).border_1().border_color(line).bg(back).overflow_hidden();
            let cell = cell.px_1().flex().items_center().justify_center().gap_1().text_xs().child(number(at + 1));
            // A narrow one has room for its number alone.
            let named = || div().min_w_0().child(crate::cut_text(titled(&place.title).to_string()));
            let cell = cell.when(w > 0.4 && h > 0.25, |cell| cell.child(named()));
            let at = div().absolute().left(relative(x)).top(relative(y)).w(relative(w)).h(relative(h));
            at.p(px(2.)).child(cell)
        });
        let map = div().relative().h(px(MENU_MAP as f32)).rounded(px(7.)).border_1().overflow_hidden();
        let map = map.border_color(rgb(theme::BORDER)).bg(rgb(theme::BACKGROUND)).children(cells.collect::<Vec<_>>());
        (!plan.places.is_empty()).then(|| map.into_any_element())
    }

    /// The windows a click places, numbered as on the map; those of one title told apart.
    fn layout_windows(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let mut listed = Vec::new();
        for p in &plan.places {
            listed.push(Listed { window: p.window, title: titled(&p.title), frame: p.from, subrole: &p.kind });
        }
        let rows =
            plan.places.iter().zip(same_title::details(&listed, &[])).enumerate().map(|(at, (place, detail))| {
                let window = place.window;
                let detail = detail.map(|d| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(d));
                div()
                    .id(at)
                    .relative()
                    .h(px(MENU_WINDOW as f32))
                    .flex_none()
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .hover(|s| s.bg(rgb(theme::SELECTED)))
                    .child(number(at + 1))
                    .child(div().flex_1().min_w_0().text_sm().child(crate::cut_text(titled(&place.title).to_string())))
                    .children(detail)
                    .children(test_run().then(|| self.controls.mark(format!("side-rail:window-{at}"))))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        let lit = &mut this.side_rail.panel.lit;
                        if *over || *lit == Some(window) {
                            *lit = over.then_some(window);
                            cx.notify();
                            ottospace_mac::wake::post();
                        }
                    }))
            });
        div().flex_none().flex().flex_col().children(rows.collect::<Vec<_>>()).into_any_element()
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
        let lit = self.side_rail.panel.lit.filter(|id| plan.places.iter().any(|place| place.window == *id));
        let bright = |place: &Place| lit.is_none_or(|id| id == place.window);
        let labels = plan.places.iter().enumerate().map(|(at, place)| {
            let [x, y, w, h] = place.to.clip(&over).share(over);
            let label = div().absolute().left(px(IN + 14.)).bottom(px(IN + 10.)).flex().flex_col();
            let label = label.child(div().text_xl().child(format!("{} {}", at + 1, titled(&place.title))));
            let sized = format!("{:.0} × {:.0}", place.to.w, place.to.h);
            let label = label.child(div().text_xs().opacity(0.8).child(sized));
            let at =
                div().absolute().left(relative(x)).top(relative(y)).w(relative(w)).h(relative(h)).overflow_hidden();
            at.opacity(if bright(place) { 1. } else { 0.45 }).child(label)
        });
        let labels: Vec<_> = labels.collect();
        let shines = plan.places.iter().map(|place| Shine {
            to: place.to.clip(&over),
            from: (lit == Some(place.window)).then(|| place.from.clip(&over)).filter(|f| f.w > 1. && f.h > 1.),
            lit: lit == Some(place.window),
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

/// The windows a click leaves where they are.
fn left_alone(plan: &Plan) -> Option<impl IntoElement + use<>> {
    let (n, most) = (plan.left.len(), MENU_LEFT_MOST);
    let named = if n > most { most - 1 } else { n };
    let mut lines: Vec<String> = plan.left[..named].iter().map(|title| titled(title).to_string()).collect();
    if n > most {
        lines.push(format!("and {} more", n - named));
    }
    let line = |text| div().h(px(MENU_LEFT as f32)).flex_none().px_1().text_xs().child(crate::cut_text(text));
    // Nothing saved, a click places one window alone.
    let why = if plan.saved.is_some() { "Not in this layout" } else { "Also open" };
    let head = div().h(px(MENU_HEAD as f32)).flex_none().px_1().pt(px(6.)).text_xs().child(why);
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
