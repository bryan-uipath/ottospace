//! The ghost cursor in the shell (`ghost_cursor`; `ottospace_core::act`): drawn over each shown
//! pane with an act, a web page's or an app's, from where it was to what the act aimed at, with a
//! tag: its agent's icon, the task's number and what it is doing. Where it is and what it marks is
//! the core's; this keeps the clock, draws, and asks for frames only while it moves. It takes no click and never moves the real pointer or takes the keyboard.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use gpui::{AnyElement, Bounds, Context, Hsla, PathBuilder, Pixels, Window, canvas, div, point, prelude::*, px, svg};
use ottospace_core::act::{self, Ghost, Mark, Place, Point, Spots};
use ottospace_core::{PaneId, theme};

use crate::Workspace;
use crate::dial::colour;
use crate::look::rgb;

/// The cursor's triangle, in points from its tip: no tail, so it is not taken for the user's pointer.
const TRIANGLE: [(f32, f32); 3] = [(0., 0.), (5., 16.), (16., 5.)];
/// The tag under it: where from the tip, a line's height, its icon's side and its words' most width.
const TAG: (f32, f32) = (10., 18.);
const TAG_LINE: f32 = 18.;
const TAG_ICON: f32 = 11.;
const TAG_WORDS: f32 = 240.;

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
}

impl Ghosts {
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

fn place_name(place: Place) -> &'static str {
    match place {
        Place::Robot => "robot",
        Place::Target(_) => "target",
        Place::Header => "header",
    }
}

impl Workspace {
    /// Each shown pane's cursor now, a layer its pane draws over itself (under the overlays); none
    /// at rest.
    pub(crate) fn render_ghosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ghosts.drawn.borrow_mut().clear();
        self.ghosts.layers.borrow_mut().clear();
        if self.model.acts.is_empty() {
            return;
        }
        let (now, calm, shown) = (crate::now_ms(), crate::dial::calm(), self.model.shown_panes());
        let (mut moving, mut wake) = (false, None::<u64>);
        for (pane, act) in self.model.acts.iter().filter(|(pane, _)| shown.contains(pane)) {
            let (Some(page), Some(whole), Some(header)) = (
                self.cells.get(pane).map(|c| c.get()),
                self.frames.get(pane).map(|c| c.get()),
                self.controls.bounds(&format!("header:{pane}")),
            ) else {
                continue;
            };
            let origin = page.origin;
            let from = |p: gpui::Point<Pixels>| Point { x: f32::from(p.x - origin.x), y: f32::from(p.y - origin.y) };
            // The robot's middle; none drawn (a narrow header): the header's right end.
            let robot = self.controls.bounds(&crate::agent_mode::robot_control(*pane)).map(|b| b.center());
            let robot = robot.unwrap_or(point(header.right() - px(24.), header.center().y));
            // The address: a third of the way along the header, where a web pane's address is.
            let address = point(header.left() + header.size.width * 0.35, header.center().y);
            let spots = Spots { robot: from(robot), header: from(address) };
            let Some(ghost) = act::ghost(act, now, calm, spots) else { continue };
            moving |= ghost.moving;
            wake = match (wake, ghost.wake) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let target =
                act.target.map(|r| Bounds::new(at(origin, Point { x: r.x, y: r.y }), gpui::size(px(r.w), px(r.h))));
            let tip = at(origin, ghost.at);
            let tag = self.ghost_tag(*pane, act, now);
            if std::env::var_os("OTTOSPACE_E2E").is_some() {
                let rect = |b: Bounds<Pixels>| crate::rect(b);
                let drawn = serde_json::json!({
                    "cursor": [f32::from(tip.x), f32::from(tip.y)],
                    "target": target.map(rect),
                    "to": place_name(ghost.to),
                    "mark": ghost.mark.map(Mark::name),
                    "number": tag.number,
                    "alpha": ghost.alpha,
                    // Whether its agent's status is said, never the words.
                    "status": tag.words != act::words(act.kind),
                    // Whether what it typed is shown, never the text.
                    "typed": tag.typed.is_some(),
                    "wash": ghost.wash,
                    "float": ghost.float.map(|(float, _)| float.text()),
                });
                self.ghosts.drawn.borrow_mut().insert(*pane, drawn);
            }
            let layer = ghost_layer(whole, &ghost, (tip, target, address), tag, window);
            self.ghosts.layers.borrow_mut().insert(*pane, layer);
        }
        if moving {
            self.ghosts.frames.set(self.ghosts.frames.get() + 1);
            window.request_animation_frame();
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

/// What a cursor's tag says: whose it is, by icon, number and colour, and what it is doing.
struct Tag {
    /// A saved agent's own icon (`icon:`), else its runner's picture.
    own: Option<String>,
    picture: Option<&'static str>,
    number: String,
    words: String,
    /// What it typed, the tag's second line.
    typed: Option<String>,
    colour: Hsla,
}

impl Workspace {
    fn ghost_tag(&self, pane: PaneId, act: &act::Act, now: u64) -> Tag {
        let (own, runner) = self.model.act_face(act.task);
        let task = self.model.tasks.get(act.task);
        Tag {
            own: own.map(str::to_string),
            picture: runner.map(|runner| runner.spec().icon),
            number: ottospace_core::tasks::number(act.task),
            words: self.model.act_words(pane, act, now),
            typed: act.typed.clone(),
            colour: colour(theme::identity(task.and_then(|task| task.colour))),
        }
    }
}

/// One pane's cursor and mark, filling and clipped to the pane `whole`; given in window points.
fn ghost_layer(
    whole: Bounds<Pixels>,
    ghost: &Ghost,
    (tip, target, address): (gpui::Point<Pixels>, Option<Bounds<Pixels>>, gpui::Point<Pixels>),
    tag: Tag,
    window: &Window,
) -> AnyElement {
    let local = |p: gpui::Point<Pixels>| p - whole.origin;
    let act_colour = tag.colour;
    let (ring, fill) = match ghost.mark {
        Some(Mark::Cross) => (colour(theme::ERROR), colour(theme::ERROR).opacity(0.12)),
        _ => (act_colour, act_colour.opacity(0.10)),
    };
    let outline = |b: Bounds<Pixels>, colour: Hsla, fill: Hsla| {
        let at = local(b.origin) - point(px(3.), px(3.));
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(b.size.width + px(6.))
            .h(b.size.height + px(6.))
            .rounded(px(4.))
            .border_2()
            .border_color(colour)
            .bg(fill)
    };
    let chip = |p: gpui::Point<Pixels>, text: &'static str, colour: Hsla| {
        let p = local(p);
        div()
            .absolute()
            .left(p.x + px(10.))
            .top(p.y - px(9.))
            .px_1()
            .h(px(18.))
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(colour)
            .bg(rgb(theme::RAISED))
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .whitespace_nowrap()
            .child(text)
    };
    let mut marks: Vec<AnyElement> = Vec::new();
    match (ghost.mark, target) {
        (Some(Mark::Ring), Some(b)) => marks.push(outline(b, ring, fill).into_any_element()),
        // The wash: the task's colour behind an edge that crosses the field once, left to right.
        (Some(Mark::Wash), Some(b)) => {
            marks.push(outline(b, ring, act_colour.opacity(0.)).into_any_element());
            if let Some(far) = ghost.wash {
                let (at, wide) = (local(b.origin), b.size.width * far);
                let (tail, edge) = (act_colour.opacity(0.), act_colour.opacity(0.55 * (1. - far * far)));
                let fade =
                    gpui::linear_gradient(90., gpui::linear_color_stop(tail, 0.), gpui::linear_color_stop(edge, 1.));
                let wash = div().absolute().left(at.x).top(at.y).w(wide).h(b.size.height).bg(fade);
                marks.push(wash.into_any_element());
            }
        }
        (Some(Mark::Sweep), _) => marks.push(chip(tip, "⇅", ring).into_any_element()),
        (Some(Mark::KeyCap), Some(b)) => {
            marks.push(outline(b, ring, fill).into_any_element());
            marks.push(chip(tip, "⌨", ring).into_any_element());
        }
        (Some(Mark::Address), _) => {
            let b = Bounds::centered_at(address, gpui::size(px(160.), px(18.)));
            marks.push(outline(b, ring, fill).into_any_element());
        }
        (Some(Mark::Cross), b) => {
            marks.extend(b.map(|b| outline(b, ring, fill).into_any_element()));
            marks.push(chip(tip, "✕", ring).into_any_element());
        }
        _ => {}
    }
    // The triangle, its tip at the point, in the task's colour edged in the background's.
    let edge = colour(theme::BACKGROUND);
    let pointer = canvas(
        |_, _, _| {},
        move |_, _, window: &mut Window, _| {
            let mut path = PathBuilder::fill();
            path.move_to(tip);
            for (x, y) in TRIANGLE.iter().skip(1) {
                path.line_to(tip + point(px(*x), px(*y)));
            }
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, act_colour);
            }
            let mut rim = PathBuilder::stroke(px(1.));
            rim.move_to(tip);
            for (x, y) in TRIANGLE.iter().skip(1).chain([&(0., 0.)]) {
                rim.line_to(tip + point(px(*x), px(*y)));
            }
            if let Ok(rim) = rim.build() {
                window.paint_path(rim, edge);
            }
        },
    )
    .absolute()
    .size_full();
    // Its tag, kept whole in the pane: it slides along an edge the cursor is near.
    let width = |text: &str| crate::status_bar::width_at(window, text, gpui::rems(0.75));
    let room = (f32::from(whole.size.width) - 8.).max(0.);
    let first = width(&tag.number) + 4. + width(&tag.words).min(TAG_WORDS);
    let second = tag.typed.as_deref().map_or(0., |typed| width(typed).min(TAG_WORDS));
    let wide = (first.max(second) + TAG_ICON + 22.).min(room);
    let high = if tag.typed.is_some() { 2. * TAG_LINE } else { TAG_LINE } + 2.;
    let (p, h) = (local(tip), f32::from(whole.size.height));
    let left = (f32::from(p.x) + TAG.0).min(room + 4. - wide).max(4.);
    let top = (f32::from(p.y) + TAG.1).min(h - high - 4.).max(4.);
    let icon = match (tag.own, tag.picture) {
        (Some(own), _) => Some(div().child(own).into_any_element()),
        (None, Some(path)) => Some(svg().path(path).size(px(TAG_ICON)).flex_none().text_color(edge).into_any_element()),
        (None, None) => None,
    };
    let line = || div().h(px(TAG_LINE)).flex().items_center().gap(px(4.));
    let cut = |text: String| div().min_w_0().max_w(px(TAG_WORDS)).truncate().child(text);
    let number = div().flex_none().font_weight(gpui::FontWeight::SEMIBOLD).child(tag.number);
    // What it typed goes under its number, e.g. `T1 Adding the kickoff` over `Hi Ana, the kickoff…`.
    let lines = div()
        .min_w_0()
        .flex()
        .flex_col()
        .child(line().child(number).child(cut(tag.words)))
        .children(tag.typed.map(|typed| line().child(cut(typed))));
    let pill = div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .h(px(high))
        .max_w(px(room))
        .px(px(6.))
        .py(px(1.))
        .flex()
        .gap(px(4.))
        .rounded(px(6.))
        .bg(tag.colour)
        .text_xs()
        .text_color(edge)
        .whitespace_nowrap()
        .children(icon.map(|icon| line().flex_none().child(icon)))
        .child(lines);
    // A reaction, up off the tip, gone by its end.
    let float = ghost.float.map(|(float, far)| {
        let rise = 14. + 34. * ottospace_core::seal::ease_out(far);
        let left = (f32::from(p.x) - 24.).max(4.);
        let up = div().absolute().left(px(left)).top(px((f32::from(p.y) - rise - 12.).max(4.)));
        up.text_size(px(20.)).opacity(((1. - far) * 2.5).min(1.)).child(float.text())
    });
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(ghost.alpha)
        .children(marks)
        .child(pill)
        .child(pointer)
        .children(float)
        .into_any_element()
}
