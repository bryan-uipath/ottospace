//! The toast: the app's one place for what is transient. Cards in the window's bottom right, over
//! the panes, just above the status bar (and the timeline's band): it takes no room, so nothing moves for it.
//! The first card is nearest the status bar; the others stack upward. Each card
//! has a level's edge and glyph, an optional title, one line of text, up to three actions and ×.
//! Pointed at, a card shows its whole text, wrapped, and grows upward as tall as that takes.
//! Generic: what a card says is its caller's (`notices` for the app's notices).
//! A card's line is `ui::notice_line` (open over its buttons, `ui::notice_frame`). Over a live app's window
//! each card is drawn in a floating panel of its own instead (`float_panel`), so a click between two goes to the app.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, BoxShadow, DispatchPhase, Div, ElementId, MouseButton, MouseExitEvent, MouseMoveEvent};
use gpui::{SharedString, Stateful, Window, canvas, div, point, prelude::*, px};

use ottospace_core::{notice, theme};

use crate::look::rgb;
use crate::ui;

/// How wide a card is, and the gap to the window's edge and between cards, in points.
const WIDTH: f32 = 380.;
const GAP: f32 = 8.;
/// The narrowest card that holds a settings problem's two buttons beside its glyph and ×.
pub(crate) const TWO: f32 = 320.;
/// How far a card slides in from the right as it comes.
const SLIDE: f32 = 24.;
/// A card's height, and a title's line on top of it; "+N more"'s.
const CARD: f32 = 34.;
const TITLE: f32 = 16.;
pub(crate) const MORE: f32 = 20.;
const MORE_WIDTH: f32 = 72.;
/// At most this many lines of a card's text while it is pointed at, and the room over and under them.
const LINES: usize = 8;
const OPEN_PAD: f32 = 6.;
/// A card's bar: how thick, and how far in from the card's round corners.
const BAR: f32 = 2.;
const BAR_IN: f32 = 6.;
/// The stack's pieces at most: the cards and "+N more". Over an app each has its own panel.
pub(crate) const PIECES: usize = notice::CARDS + 1;
/// At most this many actions on a card.
pub(crate) const ACTIONS: usize = 3;

/// The least time between two frames of a bar: about 60 a second, also on a faster display (a little
/// under a 60 Hz frame, so none is missed there).
const BAR_FRAME: Duration = Duration::from_millis(15);

/// How much of a card's time was left at `at`, 1 to 0, and in how long a whole bar runs out.
#[derive(Clone, Copy)]
pub(crate) struct Left {
    pub(crate) share: f32,
    pub(crate) at: Instant,
    /// None: it waits.
    pub(crate) over: Option<Duration>,
}

impl Left {
    /// What is left at `now`. As the clocks, it takes off a second at most: a stall is no jump back.
    pub(crate) fn on(&self, now: Instant) -> f32 {
        let passed = now.saturating_duration_since(self.at).min(Duration::from_millis(notice::LOOK_MS));
        let gone = |over: Duration| passed.as_secs_f32() / over.as_secs_f32();
        (self.share - self.over.map_or(0., gone)).max(0.)
    }
}

/// What the bars of one place in the stack share, frame to frame.
#[derive(Clone, Default)]
pub(crate) struct Pace {
    /// Its paints: a wait for a frame from an earlier one is off.
    paints: Rc<Cell<u64>>,
    /// The frames it asked for.
    pub(crate) frames: Rc<Cell<u64>>,
}

/// A card's bar, as wide as what is left when painted. While it runs it is drawn again each time it
/// is a pixel shorter, so it moves by the clock, evenly, whatever else draws.
fn bar(left: Left, color: gpui::Hsla, Pace { paints, frames }: Pace) -> impl IntoElement {
    let paint = move |mut bounds: gpui::Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (whole, scale, painted) = (f32::from(bounds.size.width), window.scale_factor(), Instant::now());
        let pixels = move |now| (whole * scale * left.on(now)).round();
        let drawn = pixels(painted);
        bounds.size.width = px(drawn / scale);
        window.paint_quad(gpui::fill(bounds, color));
        paints.set(paints.get() + 1);
        let paint = paints.get();
        if left.over.is_some() && drawn > 0. {
            crate::motion::again_once(window, move || {
                let moved = painted.elapsed() >= BAR_FRAME && pixels(Instant::now()) != drawn;
                (paints.get() == paint).then(|| {
                    frames.set(frames.get() + u64::from(moved));
                    moved
                })
            });
        }
    };
    canvas(|_, _, _| {}, paint).size_full()
}

/// One card as drawn.
pub(crate) struct Card {
    /// Its edge's and glyph's colour (`ui::notice_line`).
    pub(crate) level: notice::Level,
    pub(crate) glyph: &'static str,
    pub(crate) title: Option<SharedString>,
    /// One line, cut with "…"; all of it, wrapped, while `open`.
    pub(crate) text: SharedString,
    /// The pointer is over it.
    pub(crate) open: bool,
    /// Whether the pointer is over it, told at each move and when it leaves the window.
    pub(crate) on_hover: Rc<dyn Fn(&bool, &mut Window, &mut App)>,
    /// Its time left: a bar along its foot. None: it does not go by itself.
    pub(crate) bar: Option<Left>,
    pub(crate) pace: Pace,
    /// Up to `ACTIONS` buttons, made with `button`.
    pub(crate) actions: Vec<Stateful<Div>>,
    /// Open, its text lies over its buttons, as wide as the card: two long ones leave no room beside them.
    pub(crate) over: bool,
    /// Its ×, made with `button`.
    pub(crate) close: Stateful<Div>,
    /// Invisible children that note where it is drawn.
    pub(crate) marks: Vec<AnyElement>,
}

/// A card's button: `id` unique per card, e.g. `("toast-close", 1)`. The click is the card's: it
/// does not also leave a mode, as one on the workspace would.
pub(crate) fn button(id: impl Into<ElementId>, kind: ui::Button) -> Stateful<Div> {
    ui::button(id, kind, ui::State::Rest).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A card: glyph, title over text, actions, ×; the level's edge and a soft shadow, so it floats.
fn card(card: Card) -> Div {
    let height = px(rest(card.title.is_some()));
    let line = if card.open { div().line_clamp(LINES).child(card.text) } else { crate::cut_text(card.text) };
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .children(card.title.map(|title| crate::cut_text(title).font_weight(gpui::FontWeight::SEMIBOLD)));
    let mut actions = card.actions;
    actions.truncate(ACTIONS);
    let words = words.child(line);
    let drawn = if card.open && card.over {
        // The buttons stay in a row at the foot, where they are at rest: a resting card less its border.
        let foot = div().h(height - px(2.)).flex().items_center().gap(px(theme::SPACE_2));
        let foot = foot.child(ui::notice_mark(card.level, card.glyph)).child(div().flex_1());
        ui::notice_frame(card.level)
            .flex_col()
            .child(words.flex_none().pt(px(OPEN_PAD)))
            .child(foot.children(actions).child(card.close))
    } else {
        ui::notice_line(card.level, card.glyph, words)
            // Open, it grows upward: its glyph and buttons stay at the foot, where they are at rest.
            .map(|this| if card.open { this.min_h(height).items_end().py(px(OPEN_PAD)) } else { this.h(height) })
            .children(actions)
            .child(card.close)
    };
    // Occluded: a click on its body does not reach the pane under it.
    let drawn = drawn
        .occlude()
        .w_full()
        .child(pointed(card.on_hover))
        .shadow(vec![BoxShadow {
            color: crate::look::veil().opacity(0.55),
            offset: point(px(0.), px(6.)),
            blur_radius: px(18.),
            spread_radius: px(-4.),
        }])
        .children(card.bar.map(|left| {
            let bar = bar(left, gpui::Hsla::from(rgb(theme::notice(card.level))).opacity(0.7), card.pace);
            div().absolute().bottom_0().left(px(BAR_IN)).right(px(BAR_IN)).h(px(BAR)).child(bar)
        }));
    // Marked from outside its border: its panel is as tall as its mark, else the border is cut off.
    div().relative().w_full().child(drawn).children(card.marks)
}

/// An invisible child that tells `over` whether the pointer is over its parent. Not `on_hover`:
/// that hears no leave when the pointer goes out of the window, as it does from a panel.
pub(crate) fn pointed(over: Rc<dyn Fn(&bool, &mut Window, &mut App)>) -> impl IntoElement {
    let listen = move |bounds: gpui::Bounds<gpui::Pixels>, _: (), window: &mut Window, _: &mut App| {
        let moved = over.clone();
        // Measured from the window's foot, where the card sits: a panel grown since this paint (to
        // fit its card, opened upward) moved the card down by as much. Else it reads as left, and closes.
        let painted = window.bounds().size.height;
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let at = event.position - point(px(0.), window.bounds().size.height - painted);
                moved(&bounds.contains(&at), window, cx);
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                over(&false, window, cx);
            }
        });
    };
    canvas(|_, _, _| {}, listen).absolute().top_0().left_0().size_full()
}

/// How wide the cards are in `room` (the panes' width), less a gap each side.
pub(crate) fn width(room: f32) -> f32 {
    WIDTH.min(room - 2. * GAP).max(0.)
}

/// A card's height at rest: taller with a title.
pub(crate) fn rest(titled: bool) -> f32 {
    CARD + if titled { TITLE } else { 0. }
}

/// Where each piece of the stack goes in a window `[width, height]`: its foot `bottom` up from the
/// window's foot, `right` in from its right edge, in `room`, a gap between two. `heights`: each
/// piece's, the first (lowest) first; `more`: the last (highest) is "+N more". `[x, y, w, h]` from
/// the window's top left, as `stack` draws them.
pub(crate) fn places(
    [bottom, right, room]: [f32; 3],
    [width_of, height_of]: [f32; 2],
    heights: &[f32],
    more: bool,
) -> Vec<[f32; 4]> {
    let (w, mut foot) = (width(room), height_of - bottom);
    let x = width_of - right - GAP - w;
    let place = |(at, h): (usize, &f32)| {
        let label = more && at + 1 == heights.len();
        let y = foot - h;
        let place = if label { [x + w - MORE_WIDTH.min(w), y, MORE_WIDTH.min(w), *h] } else { [x, y, w, *h] };
        foot = y - GAP;
        place
    };
    heights.iter().enumerate().map(place).collect()
}

/// "+N more", over the cards.
/// Its click, the caller's, is its own as a card's button's.
pub(crate) fn more_label(more: usize) -> Stateful<Div> {
    let label = div().id("toast-more").relative().cursor_pointer().occlude();
    let label = label.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let label = label.h(px(MORE)).w(px(MORE_WIDTH)).max_w_full().flex().items_center().justify_center().rounded_md();
    let label = label.bg(rgb(theme::RAISED)).text_xs();
    label.text_color(rgb(theme::MUTED)).child(format!("+{more} more"))
}

/// The cards, first at the foot, and "+N more" over them: the stack's inside, `mark` noting where.
fn column(cards: Vec<Card>, more: Option<Stateful<Div>>, mark: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col_reverse()
        .items_end()
        .gap(px(GAP))
        .children(cards.into_iter().map(card))
        .children(more)
        .child(mark)
}

/// The stack in the window: its foot `bottom` points up from the window's foot and `right` in from
/// its right edge, at most `room` (the panes' width) less its gaps. `shown`: how far in it is (0 to
/// 1); it slides in from the right and fades.
pub(crate) fn stack(
    [bottom, right, room]: [f32; 3],
    cards: Vec<Card>,
    more: Option<Stateful<Div>>,
    shown: f32,
    mark: impl IntoElement,
) -> Div {
    column(cards, more, mark)
        .absolute()
        .bottom(px(bottom))
        .right(px(right + GAP - SLIDE * (1. - shown)))
        .w(px(width(room)))
        .opacity(shown)
}

/// One card in a floating panel of its own, as wide as the panel and as tall as the card takes.
pub(crate) fn piece(of: Card) -> Div {
    // A column, its card not shrunk and at the foot: taller than the panel, upward, until the panel follows.
    div().size_full().flex().flex_col().justify_end().child(card(of).flex_none())
}

/// "+N more" in a floating panel of its own, `mark` noting where.
pub(crate) fn more_piece(more: Stateful<Div>, mark: impl IntoElement) -> Stateful<Div> {
    more.child(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_runs_down_evenly_by_the_clock_and_waits_where_it_is() {
        let at = Instant::now();
        let runs = Left { share: 0.5, at, over: Some(Duration::from_secs(10)) };
        let on = |ms| runs.on(at + Duration::from_millis(ms));
        assert_eq!((on(0), on(500), on(1_000)), (0.5, 0.45, 0.4));
        // A stalled loop: no further than the clocks will take off.
        assert_eq!(on(3_000), 0.4);
        assert_eq!(Left { share: 0.05, ..runs }.on(at + Duration::from_secs(1)), 0.);
        assert_eq!(Left { over: None, ..runs }.on(at + Duration::from_secs(9)), 0.5);
    }

    #[test]
    fn the_pieces_lie_one_over_another_a_gap_between_at_the_panes_bottom_right() {
        assert_eq!(places([44., 300., 600.], [1000., 800.], &[], false), Vec::<[f32; 4]>::new());
        // A 1000 by 800 window, 300 of drawer: the panes end at 700, less a gap; the foot 44 up.
        let (x, foot) = (1000. - 300. - GAP - WIDTH, 800. - 44.);
        // A card pointed at is taller, upward: the next ends a gap over it.
        let (tall, card) = (rest(false) + 30., rest(false));
        let second = foot - tall - GAP - card;
        assert_eq!(
            places([44., 300., 600.], [1000., 800.], &[tall, card, MORE], true),
            [
                [x, foot - tall, WIDTH, tall],
                [x, second, WIDTH, card],
                [x + WIDTH - MORE_WIDTH, second - GAP - MORE, MORE_WIDTH, MORE]
            ]
        );
        assert_eq!(rest(true), CARD + TITLE);
        // Narrow panes: the cards narrow, never past the panes' left.
        let narrow = places([44., 300., 200.], [500., 400.], &[28.], false);
        assert_eq!(narrow, [[500. - 300. - GAP - 184., 400. - 44. - 28., 184., 28.]]);
    }
}
