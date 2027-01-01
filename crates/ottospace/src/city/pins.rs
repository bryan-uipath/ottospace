//! The pins of `config.ts`'s city layers (`ottospace_core::model::own_layers`): dots on the roofs of their files, the
//! largest named on a beam, those close by drawn as one; and each layer's line in the city's corner. Still: no frame of
//! its own. A pin's words are the user's or another's: drawn, never in the state.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gpui::{AnyElement, AnyView, Bounds, Context, Hsla, Pixels, Point, Window, div, point, prelude::*, px, svg};
use ottospace_core::atlas::Atlas;
use ottospace_core::model::Origin;
use ottospace_core::model::city::At;
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_layers::{Heat, On, Pin};
use ottospace_core::model::own_sections::Tone;
use ottospace_core::{Action, ax, calendar, city_labels, lod, theme};

use super::{Made, Place, box_at, file_at, paint_beam, place_id, roof, shown_for};
use crate::look::rgb;
use crate::{Workspace, rect, ui};

/// Under this apart (points), pins of one layer are one dot.
const APART: f32 = 10.;
/// A dot's radius, by its value beside its layer's largest.
const SMALL: f32 = 3.5;
const LARGE: f32 = 9.;
/// The most named of each layer, and the most a hover lists of several.
const NAMED: usize = 5;
const LISTED: usize = 5;
/// The longest line of a hover, in characters.
const WIDE: usize = 72;

/// A layer on in a city: its number, the read its pins are of, and them; or its heat, which has no dots (`Key::heat`).
struct Layer {
    id: u16,
    read: u64,
    pins: Arc<Vec<Pin>>,
    heat: Option<Arc<Heat>>,
}

/// A layer's pins in a plan: each one's place, and how many have none (of heat: its files alone).
#[derive(Default)]
struct Found {
    places: Vec<Option<usize>>,
    missing: usize,
    hottest: Option<String>,
}

/// A checkout's layers to draw, and each pin's place in the plan they were found in.
#[derive(Default)]
pub(crate) struct Pins {
    layers: Vec<Layer>,
    places: RefCell<(Weak<Atlas>, Rc<Vec<Found>>)>,
}

impl Pins {
    /// The core's layers, the copy kept if it is of the same reads: their files are found once a plan.
    pub(super) fn of<'a>(on: impl Iterator<Item = (u16, &'a On)>, kept: Option<&Rc<Pins>>) -> Rc<Pins> {
        let layers: Vec<Layer> =
            on.map(|(id, on)| Layer { id, read: on.read, pins: on.pins.clone(), heat: on.heat.clone() }).collect();
        let same = |kept: &&Rc<Pins>| {
            let both = kept.layers.iter().zip(&layers);
            kept.layers.len() == layers.len() && both.into_iter().all(|(a, b)| a.id == b.id && a.read == b.read)
        };
        kept.filter(same).cloned().unwrap_or_else(|| Rc::new(Pins { layers, places: Default::default() }))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Where each layer's files are in the city.
    fn places(&self, plan: &Arc<Atlas>) -> Rc<Vec<Found>> {
        let mut kept = self.places.borrow_mut();
        let now = Arc::downgrade(plan);
        if !kept.0.ptr_eq(&now) {
            let of = |layer: &Layer| match &layer.heat {
                // By the plan's files, not a search for each of up to 20,000.
                Some(heat) => {
                    let files = plan.places.iter().filter(|place| !place.group);
                    let there = files.filter(|place| heat.of(&place.id).is_some()).count();
                    let hottest = heat.hottest(plan).map(|(path, _)| path.to_string());
                    Found { missing: heat.files.len().saturating_sub(there), hottest, ..Found::default() }
                }
                None => {
                    let places: Vec<_> = layer.pins.iter().map(|pin| file_at(plan, &pin.path)).collect();
                    Found { missing: places.iter().filter(|place| place.is_none()).count(), places, hottest: None }
                }
            };
            *kept = (now, Rc::new(self.layers.iter().map(of).collect()));
        }
        kept.1.clone()
    }

    fn hottest(&self, id: u16, plan: &Arc<Atlas>) -> Option<String> {
        let at = self.layers.iter().position(|layer| layer.id == id)?;
        self.places(plan)[at].hottest.clone()
    }

    /// How many of the layer `id`'s pins, or files with heat, are not in the city.
    fn missing(&self, id: u16, plan: &Arc<Atlas>) -> usize {
        let at = self.layers.iter().position(|layer| layer.id == id);
        at.map_or(0, |at| self.places(plan)[at].missing)
    }
}

/// A dot as a paint drew it: the pins it stands for (places in the read), largest first.
pub(super) struct PinDot {
    layer: u16,
    read: u64,
    pins: Vec<usize>,
    at: Point<Pixels>,
    r: f32,
    tone: Option<Tone>,
    named: bool,
    hovered: bool,
}

impl PinDot {
    /// For a test run's state: never its words.
    pub(super) fn said(&self) -> serde_json::Value {
        let tone = self.tone.map(|tone| if tone == Tone::Error { "error" } else { "dim" });
        serde_json::json!({ "layer": self.layer, "pins": self.pins.len(), "rect": rect(self.bounds()), "tone": tone,
            "named": self.named, "hovered": self.hovered })
    }

    pub(super) fn hovered(&self) -> bool {
        self.hovered
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::centered_at(self.at, gpui::size(px(2. * self.r), px(2. * self.r)))
    }
}

/// The dot under `at`: the nearest within its reach, 10 points at the least, the last drawn on a tie (`dot_under`).
pub(super) fn under(dots: &[PinDot], at: Point<Pixels>) -> Option<usize> {
    let far = |dot: &PinDot| (at - dot.at).magnitude() as f32;
    let near = dots.iter().enumerate().filter(|(_, dot)| far(dot) <= (dot.r + 6.).max(10.));
    near.min_by(|(i, a), (j, b)| far(a).total_cmp(&far(b)).then(j.cmp(i))).map(|(i, _)| i)
}

/// Never amber: over a city that says an agent needs you.
fn hue(tone: Option<Tone>) -> Hsla {
    Hsla::from(rgb(match tone {
        Some(Tone::Error) => theme::ERROR,
        Some(Tone::Dim) => theme::MUTED,
        None => theme::PRIMARY,
    }))
}

/// Draws the layers' dots over the picture and the largest's names, clear of `taken` (rectangles from the picture's
/// corner). Returns the dots.
#[allow(clippy::too_many_arguments)] // As `paint`.
pub(super) fn paint(
    place: Option<&Place>,
    made: &Made,
    pins: &Pins,
    pointer: Option<Point<Pixels>>,
    taken: &[[f32; 4]],
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> Vec<PinDot> {
    let Some(camera) = made.scene.camera.filter(|_| !pins.is_empty()) else { return Vec::new() };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let places = pins.places(&made.plan);
    let mut dots: Vec<PinDot> = Vec::new();
    // How many of the layers before have a pin on a file: the next one's stands beside theirs.
    let mut before: HashMap<usize, u8> = HashMap::new();
    for (n, layer) in pins.layers.iter().enumerate().filter(|(_, layer)| layer.heat.is_none()) {
        let on_roof = |pin: &Pin, at: Option<usize>| -> Option<[f32; 2]> {
            let i = box_at(made, at?)?;
            // On an open roof, at its line.
            let line = pin.line.filter(|_| made.scene.opened(i) >= 1.);
            if let Some(at) = line.and_then(|line| roof::line_at(place?, made, i, line as usize - 1)) {
                return Some(at);
            }
            let (own, top) = (made.scene.blocks.get(i)?, made.scene.blocks.get(shown_for(made, i)?)?.top()[1]);
            let middle = [(own.min[0] + own.max[0]) / 2., top, (own.min[2] + own.max[2]) / 2.];
            camera.project(middle).map(|(x, y)| [x * w, y * h])
        };
        let inside = |p: &[f32; 2]| (0. ..=w).contains(&p[0]) && (0. ..=h).contains(&p[1]);
        let mut shown: Vec<(usize, [f32; 2])> = (layer.pins.iter().zip(&places[n].places).enumerate())
            .filter_map(|(k, (pin, at))| Some((k, on_roof(pin, *at).filter(inside)?)))
            .collect();
        // As shares of the largest: a sum of any stays finite.
        let largest = layer.pins.iter().map(|pin| pin.value.unwrap_or(1.)).fold(0., f64::max).max(f64::MIN_POSITIVE);
        let value = |k: usize| layer.pins[k].value.unwrap_or(1.) / largest;
        shown.sort_by(|a, b| value(b.0).total_cmp(&value(a.0)));
        let points: Vec<[f32; 2]> = shown.iter().map(|(_, at)| *at).collect();
        let groups = lod::merge(&points, APART);
        let sum = |group: &[usize]| group.iter().map(|i| value(shown[*i].0)).sum::<f64>();
        let most = groups.iter().map(|group| sum(group)).fold(0., f64::max);
        for group in groups {
            let share = if most > 0. { sum(&group) / most } else { 0. };
            let place = places[n].places[shown[group[0]].0];
            let beside = place.and_then(|place| before.get(&place)).copied().unwrap_or_default();
            let (x, off) = (points[group[0]][0], f32::from(beside) * APART);
            let x = if x + off <= w { x + off } else { x - off };
            let at = bounds.origin + point(px(x), px(points[group[0]][1]));
            let all: Vec<usize> = group.iter().map(|i| shown[*i].0).collect();
            let tones = || all.iter().map(|k| layer.pins[*k].tone);
            let tone = match () {
                _ if tones().any(|tone| tone == Some(Tone::Error)) => Some(Tone::Error),
                _ if tones().all(|tone| tone == Some(Tone::Dim)) => Some(Tone::Dim),
                _ => None,
            };
            let r = SMALL + (LARGE - SMALL) * (share as f32).sqrt();
            dots.push(PinDot {
                layer: layer.id,
                read: layer.read,
                pins: all,
                at,
                r,
                tone,
                named: false,
                hovered: false,
            });
        }
        let own: HashSet<usize> = places[n].places.iter().flatten().copied().collect();
        own.into_iter().for_each(|place| *before.entry(place).or_default() += 1);
    }
    let over = pointer.and_then(|at| under(&dots, at));
    for (n, dot) in dots.iter_mut().enumerate() {
        dot.hovered = over == Some(n);
        let colour = hue(dot.tone);
        // The larger, the more see-through, as the change's dots.
        let alpha = if dot.hovered { 1. } else { 0.95 - (dot.r - SMALL) / (LARGE - SMALL) * 0.3 };
        crate::dial::disc(window, dot.at, dot.r * 2.2, colour.opacity(0.2 * alpha));
        crate::dial::disc(window, dot.at, dot.r, colour.opacity(alpha));
    }
    let pin = |dot: &PinDot, k: usize| pins.layers.iter().find(|l| l.id == dot.layer).and_then(|l| l.pins.get(k));
    // The largest of each layer, all placed in one pass: no name over another's.
    let mut wanted: Vec<usize> = Vec::new();
    for layer in &pins.layers {
        let mut own: Vec<usize> = (0..dots.len()).filter(|i| dots[*i].layer == layer.id).collect();
        own.sort_by(|a, b| dots[*b].r.total_cmp(&dots[*a].r));
        wanted.extend(own.into_iter().take(NAMED));
    }
    wanted.sort_by(|a, b| dots[*b].r.total_cmp(&dots[*a].r));
    let lines: Vec<gpui::ShapedLine> = (wanted.iter())
        .map(|i| {
            let dot = &dots[*i];
            let name = dot.pins.first().and_then(|k| pin(dot, *k)).map(Pin::name).unwrap_or_default();
            let more = if dot.pins.len() > 1 { format!(" +{}", dot.pins.len() - 1) } else { String::new() };
            let text = format!("{}{more}", ax::truncate(name, super::NAMED / 2));
            shape(&text, rgb(theme::TEXT).into(), theme::TEXT_2XS, window)
        })
        .collect();
    let local = |at: Point<Pixels>| [f32::from(at.x - bounds.origin.x), f32::from(at.y - bounds.origin.y)];
    let anchors: Vec<([f32; 2], [f32; 2])> = (wanted.iter().zip(&lines))
        .map(|(i, line)| (local(dots[*i].at), [f32::from(line.width) + 8., theme::TEXT_2XS + 4.]))
        .collect();
    let own = dots.iter().map(|dot| {
        let [x, y] = local(dot.at);
        [x - dot.r, y - dot.r, 2. * dot.r, 2. * dot.r]
    });
    let taken: Vec<[f32; 4]> = taken.iter().copied().chain(own).collect();
    let placed: Vec<_> = (wanted.iter().zip(&lines).zip(city_labels::pins(&anchors, [w, h], &taken)))
        .filter_map(|((i, line), r)| Some((*i, line, r?)))
        .collect();
    // Every beam under every name.
    for (i, _, r) in &placed {
        let end = bounds.origin + point(px(r[0] + r[2] / 2.), px(r[1] + r[3]));
        paint_beam(window, dots[*i].at, end, hue(dots[*i].tone).opacity(0.7), 1., 0., false);
        dots[*i].named = true;
    }
    for (_, line, r) in &placed {
        let label = Bounds { origin: bounds.origin + point(px(r[0]), px(r[1])), size: gpui::size(px(r[2]), px(r[3])) };
        window.paint_quad(backing(label, 0.8));
        let _ = line.paint(label.origin + point(px(4.), px(1.)), px(r[3] - 2.), window, cx);
    }
    dots
}

fn backing(at: Bounds<Pixels>, seen: f32) -> gpui::PaintQuad {
    gpui::fill(at, Hsla::from(rgb(theme::BACKGROUND)).opacity(seen)).corner_radii(px(theme::RADIUS_MD))
}

/// What the pointed dot is of, beside it: a pin's name, its file and the host a click opens, then, apart, its hover: a
/// layer's own words are not Taloplex's. Of several, their names.
pub(super) fn name(
    pins: &Pins,
    dot: &PinDot,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) {
    let Some(layer) = pins.layers.iter().find(|layer| layer.id == dot.layer) else { return };
    let all: Vec<&Pin> = dot.pins.iter().filter_map(|k| layer.pins.get(*k)).collect();
    let mut words: Vec<(String, theme::Token)> = Vec::new();
    // The first line of its hover.
    let mut apart = usize::MAX;
    match all[..] {
        [] => return,
        [pin] => {
            words.push((pin.name().into(), theme::TEXT));
            words.push((pin.place(), theme::MUTED));
            words.extend(pin.host().map(|host| (format!("Opens {host}"), theme::MUTED)));
            apart = words.len();
            words.extend(pin.hover.iter().flat_map(|hover| hover.lines()).map(|line| (line.into(), theme::TEXT)));
        }
        _ => {
            words.extend(all.iter().take(LISTED).map(|pin| (pin.told(all.iter().copied()), theme::TEXT)));
            let more = all.len().saturating_sub(LISTED);
            words.extend((more > 0).then(|| (format!("and {more} more"), theme::MUTED)));
        }
    }
    let lines: Vec<gpui::ShapedLine> = (words.iter())
        .map(|(text, colour)| shape(&ax::truncate(text, WIDE), rgb(*colour).into(), theme::TEXT_XS, window))
        .collect();
    let wide = lines.iter().map(|line| line.width).fold(px(0.), Pixels::max);
    let gone = |n: usize| if n >= apart { 9. } else { 0. };
    let size = gpui::size(wide + px(12.), px(16. * lines.len() as f32 + 6. + gone(lines.len() - 1)));
    let gap = px(dot.r + 6.);
    let right = dot.at.x + gap;
    let x = if right + size.width <= bounds.right() { right } else { dot.at.x - gap - size.width };
    let room = |low: Pixels, high: Pixels, at: Pixels| at.min(high).max(low);
    let origin = point(
        room(bounds.left(), bounds.right() - size.width, x),
        room(bounds.top(), bounds.bottom() - size.height, dot.at.y - px(11.)),
    );
    window.paint_quad(backing(Bounds { origin, size }, 0.92));
    if apart < lines.len() {
        let rule = Bounds::new(origin + point(px(6.), px(7. + 16. * apart as f32)), gpui::size(wide, px(1.)));
        window.paint_quad(gpui::fill(rule, rgb(theme::BORDER)));
    }
    for (n, line) in lines.iter().enumerate() {
        let _ = line.paint(origin + point(px(6.), px(3. + 16. * n as f32 + gone(n))), px(16.), window, cx);
    }
}

/// A line's tooltip, clear of the line above and below: its buttons are beside the pointer, and GPUI puts one right at it.
struct LineTip(gpui::SharedString);

impl Render for LineTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().py(px(24.)).child(ui::tooltip(self.0.clone(), ui::Tip::Hint))
    }
}

impl Workspace {
    /// The layers on in the city of `dir`, to draw.
    pub(super) fn city_pins(&self, dir: &str) -> Rc<Pins> {
        let mut kept = self.city_own.borrow_mut();
        let on = self.model.city_layers_on(dir);
        let pins = Pins::of(on.into_iter().map(|(own, on)| (own.id, on)), kept.get(dir));
        match pins.is_empty() {
            true => kept.remove(dir),
            false => kept.insert(dir.to_string(), pins.clone()),
        };
        pins
    }

    /// Each layer's line in the city's corner: its name and count; pointed at, its own buttons, Refresh and × too.
    pub(super) fn city_pin_lines(
        &self,
        at: At,
        dir: &str,
        pins: &Pins,
        plan: &Arc<Atlas>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let on = self.model.city_layers_on(dir);
        let place = place_id(at);
        let line = |(own, on): &(ottospace_core::model::own_layers::Shown, &On)| {
            let id = own.id;
            let heat = on.heat.as_ref();
            let (count, missing) = (heat.map_or(on.pins.len(), |heat| heat.files.len()), pins.missing(id, plan));
            let (said, colour) = match (&on.failed, on.read_at) {
                (_, Some(_)) if on.reading => (format!("{count} …"), theme::MUTED),
                (_, None) if on.reading => ("…".into(), theme::MUTED),
                (Some(_), _) => ("failed".into(), theme::ERROR),
                (None, _) => (count.to_string(), theme::MUTED),
            };
            let mut tip: Vec<String> = on.failed.iter().map(|why| format!("Can't read: {why}")).collect();
            if let Some(read) = on.read_at {
                let out = if missing > 0 { format!(" · {missing} not in this city") } else { String::new() };
                let clock = calendar::clock(read, self.model.zone.at(read));
                let what = if heat.is_some() { "file" } else { "pin" };
                tip.push(format!("{count} {what}{}{out} · read at {clock}", if count == 1 { "" } else { "s" }));
                tip.extend(pins.hottest(id, plan).map(|path| format!("Hottest: {path}")));
            }
            if on.reading {
                tip.push("Reading…".into());
            }
            let tip = tip.join("\n");
            let group = gpui::SharedString::from(format!("city-own-{place}-{id}"));
            let button = |what: &str, tip, icon: &'static str, cx: &mut Context<Self>| {
                let icon = svg().path(icon).size(px(12.)).text_color(rgb(theme::MUTED));
                let act = format!("{what}-{id}");
                let control = format!("city:{act}:{place}");
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    this.city_button(at, &act, window, cx);
                };
                self.icon_button(control, tip, icon, click, cx)
            };
            // Its own, by name: what one does is the file's to say.
            let named = |(n, name): (usize, &String), cx: &mut Context<Self>| {
                let act = format!("own-act-{n}-{id}");
                let control = format!("city:{act}:{place}");
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    this.city_button(at, &act, window, cx);
                };
                let button = self.row_button(control, "Run it, then read the layer again", click, cx);
                button.px_1().py(px(2.)).child(crate::cut_text(name.clone()).max_w(px(160.)))
            };
            let own_buttons: Vec<_> =
                own.layer.actions.iter().enumerate().map(|named_at| named(named_at, cx)).collect();
            let refresh = button("own-refresh", "Refresh", "icons/refresh.svg", cx);
            let off = button("own-off", "Turn off", "icons/dismiss.svg", cx);
            // Its buttons before its name, which so stays put at the corner. The name alone has the tooltip.
            let ground = gpui::Rgba { a: 0.85, ..rgb(theme::BACKGROUND) };
            let pill = || div().flex().items_center().gap(px(theme::SPACE_1)).rounded(px(theme::RADIUS_MD)).bg(ground);
            let name = pill()
                .id(gpui::SharedString::from(format!("city-own-name-{place}-{id}")))
                .px(px(theme::SPACE_2))
                .py(px(2.))
                .child(crate::cut_text(own.layer.title.clone()).max_w(px(160.)))
                .child(div().flex_none().text_color(rgb(colour)).child(said))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| LineTip(tip.clone().into()))));
            let mark = self.controls.mark(format!("city-own:{place}:{id}"));
            let buttons = pill().p(px(2.)).invisible().group_hover(group.clone(), |s| s.visible());
            div()
                .id(group.clone())
                .group(group.clone())
                .flex()
                .items_center()
                .gap(px(2.))
                .child(buttons.children(own_buttons).child(refresh).child(off))
                .child(div().relative().child(mark).child(name))
        };
        let lines: Vec<_> = on.iter().map(line).collect();
        // Over the layers button, which picks them.
        let right = if at == At::Rail { self.rail_tools_off() } else { 8. };
        let column = div().absolute().bottom(px(42.)).right(px(right)).flex().flex_col().items_end().gap(px(2.));
        let column = column.text_size(px(theme::TEXT_XS)).text_color(rgb(theme::TEXT)).occlude();
        // No press on the city under it.
        let column = column.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        // It hides the city from the root's pointer: on it, the pointer is on nothing of the city's.
        let column = column.on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, window, cx| {
            this.city_hover(point(px(-1.), px(-1.)), window, cx)
        }));
        (!lines.is_empty()).then(|| column.children(lines).into_any_element())
    }

    /// A press on a button of a layer's line: `own-refresh-0`, `own-off-0`, `own-act-1-0` (its second).
    pub(super) fn city_own_button(&mut self, at: At, button: &str, window: &Window, cx: &mut Context<Self>) {
        let of = |what: &str| button.strip_prefix(what).and_then(|id| id.parse().ok());
        let Some(folder) = self.city_for(at).map(|city| city.dir.to_string()) else { return };
        let act = button.strip_prefix("own-act-").and_then(|at| at.split_once('-'));
        let act = act.and_then(|(action, layer)| Some((action.parse().ok()?, layer.parse().ok()?)));
        let step = match (of("own-refresh-"), of("own-off-"), act) {
            (Some(layer), ..) => Step::LayerRefresh { folder, layer },
            (_, Some(layer), _) => Step::Layer { folder, layer },
            (.., Some((action, layer))) => Step::LayerAct { folder, layer, action },
            _ => return,
        };
        // The user's alone: a client's label does nothing here.
        if self.input == Origin::User {
            self.dispatch(Action::ConfigTs(step), self.input, window, cx);
        }
    }

    /// What a press on the city's dot under `at` does, if one is, under no agent's icon.
    pub(super) fn city_pin_click(&self, city: At, at: Point<Pixels>, browser: bool) -> Option<Action> {
        let drawn = self.city_drawn.borrow();
        let place = drawn.places.get(&self.floor_of(city))?;
        let free = !place.icons.iter().any(|icon| icon.hit(at));
        let dot = &place.own_pins[under(&place.own_pins, at).filter(|_| free)?];
        let dir = self.city_for(city)?.dir;
        self.model.city_pins_click(city, dir, dot.layer, dot.read, &dot.pins, browser)
    }

    /// The layers on in the city `at` for a test run's state: numbers and counts, never a word of them.
    pub(super) fn city_layers_json(&self, at: At) -> serde_json::Value {
        let Some(city) = self.city_for(at) else { return serde_json::Value::Null };
        let (pins, plan) = (self.city_pins(city.dir), self.city.held.get(city.dir));
        let line = |id: u16| self.controls.bounds(&format!("city-own:{}:{id}", place_id(at))).map(rect);
        let on = self.model.city_layers_on(city.dir).into_iter().map(|(own, on)| {
            serde_json::json!({ "layer": own.id, "built_in": own.built_in, "reading": on.reading, "failed": on.failed.is_some(),
                "read": on.read_at.is_some(), "pins": on.pins.len(), "heat": on.heat.as_ref().map(|heat| heat.files.len()), "missing": plan.map(|plan| pins.missing(own.id, plan)),
                "line": line(own.id) })
        });
        on.collect()
    }
}
