//! A factory's past over its city (the core's `model::factory_past`): the time bar, its play, and the cards that say how
//! a packet came about and which are done with.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, ElementId, MouseButton, MouseDownEvent, Pixels, Window, canvas, div, fill, point,
    prelude::*, px, relative, size,
};
use ottospace_core::factories::{Factory, Kind, Station};
use ottospace_core::factory_city::Step;
use ottospace_core::factory_log::{Event, Packet, PacketId};
use ottospace_core::factory_work::{Rides, Work};
use ottospace_core::model::factory_past::Line;
use ottospace_core::motion::Anim;
use ottospace_core::{Action, Origin, PaneId, progress, theme};

use crate::city::ranges;
use crate::factory_floor::card;
use crate::look::rgb;
use crate::motion::Clock;
use crate::{Workspace, ui};

/// Times faster than as it happened (`Rides`).
const FASTER: f32 = 2.;
/// How long what moves nothing is looked at.
const STILL: f32 = 0.9;
/// So many of the packets done with are listed, the last first.
const MOST_DONE: usize = 50;

#[derive(Default)]
pub struct Pasts {
    plays: RefCell<HashMap<PaneId, Replay>>,
    /// The entries played to their end.
    over: RefCell<Vec<(PaneId, u64)>>,
    /// Where each time bar is.
    bars: RefCell<HashMap<PaneId, Bounds<Pixels>>>,
}

/// One entry, played again.
struct Replay {
    n: u64,
    ride: Option<Rides>,
    clock: Clock,
    /// How far those before rolled each belt.
    rolled: Vec<f32>,
}

/// `at`'s day and hour, on this Mac's clock.
fn when(at: u64) -> (String, String) {
    let local = ranges::local(at / 1000);
    (ranges::day(local), ottospace_core::calendar::clock(local * 1000, 0))
}

impl Workspace {
    /// The work `id`'s city shows of its past. None: it shows what is so.
    pub(crate) fn floor_then(&self, id: PaneId, factory: &Factory, window: &Window) -> Option<Work> {
        let canvas = self.model.factory_canvas(id);
        let mut plays = self.floors.past.plays.borrow_mut();
        let Some(then) = canvas.then.as_deref() else {
            plays.remove(&id);
            return None;
        };
        // Whose turn it was then is not known: each agent sent one was at work.
        let mut work = Work::now(factory, Some(then), |_| false, |_| true, |_, _| false);
        if !canvas.plays {
            plays.remove(&id);
            return Some(work);
        }
        let n = then.last_entry();
        if plays.get(&id).is_none_or(|play| play.n != n) {
            let ride = self.model.factory_moves(id, factory);
            let seconds = ride.as_ref().map_or(STILL, |ride| ride.seconds() / FASTER + STILL / 2.);
            let mut clock = Clock::new(Anim::FactoryReplay, Some(id), Duration::from_secs_f32(seconds));
            clock.begin(Instant::now());
            let rolled = plays.remove(&id).map(|play| play.rolled).unwrap_or_default();
            plays.insert(id, Replay { n, ride, clock, rolled });
        }
        let play = plays.get_mut(&id)?;
        let share = play.clock.frame(window);
        work.run = play.rolled.clone();
        if let (Some(share), Some(ride)) = (share, &play.ride) {
            // There a moment before the next sets off.
            let seconds = share * (ride.seconds() + STILL / 2. * FASTER);
            match seconds < ride.seconds() {
                true => ride.on(seconds, &mut work),
                false => ride.roll(ride.seconds(), &mut work.run),
            }
        }
        if share.is_none() {
            if let Some(ride) = play.ride.take() {
                ride.roll(ride.seconds(), &mut play.rolled);
                work.run = play.rolled.clone();
            }
            self.floors.past.over.borrow_mut().push((id, n));
        }
        Some(work)
    }

    /// What was played to its end goes on to the next. Under Reduce Motion ▶ goes one on, and holds.
    pub(crate) fn play_on(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (pane, n) in self.floors.past.over.take() {
            let step = if crate::dial::calm() { Step::Play(false) } else { Step::Next(n) };
            self.dispatch(Action::FactoryStep { pane, step }, Origin::System, window, cx);
            cx.notify();
        }
        let shown = |id: &PaneId| self.model.factory_shown(*id).is_some();
        self.floors.past.plays.borrow_mut().retain(|id, _| shown(id));
        self.floors.past.bars.borrow_mut().retain(|id, _| shown(id));
    }

    /// `pane`'s city as of `x` on its time bar.
    pub(crate) fn time_to(&mut self, pane: PaneId, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        let bar = self.floors.past.bars.borrow().get(&pane).copied();
        let last = self.model.factory_shown(pane).map_or(0, |factory| self.model.factory_entries(factory).len());
        let Some(bar) = bar.filter(|bar| bar.size.width > px(0.) && last > 0) else { return };
        let share = ((x - bar.origin.x) / bar.size.width).clamp(0., 1.);
        let to = (share * last as f32).round() as u64;
        self.floor_step(pane, Step::Moment(Some(to)), window, cx);
    }

    /// At the city's foot: ▶, all that was written of it with what shows lit, and in its past when that is and what it was.
    /// An entry each has the same room: nights are not empty.
    pub(crate) fn time_bar(&self, id: PaneId, factory: &Factory, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entries = self.model.factory_entries(factory);
        let seen = self.model.factory_canvas(id);
        let last = entries.last()?.n;
        let at = seen.at();
        let trail = seen.trail.map(|packet| self.model.factory_trail(factory, packet));
        let shown = at.unwrap_or(last);
        let marks: Vec<(f32, theme::Token)> = entries
            .iter()
            .filter_map(|entry| {
                let on = match &trail {
                    Some(lines) => lines.binary_search_by_key(&entry.n, |line| line.n).is_ok(),
                    None => matches!(entry.event, Event::Found { .. } | Event::Added { .. } | Event::Merged { .. }),
                };
                let color = match &entry.event {
                    _ if !on => return None,
                    Event::Merged { .. } => theme::DONE,
                    _ => theme::MUTED,
                };
                Some((entry.n as f32 / last as f32, color))
            })
            .collect();
        let bars = cx.entity();
        let share = shown as f32 / last as f32;
        let past = at.is_some();
        let line = canvas(
            move |bounds, _, cx| {
                bars.read(cx).floors.past.bars.borrow_mut().insert(id, bounds);
            },
            move |bounds, (), window, _| {
                let (left, wide) = (bounds.origin.x, bounds.size.width);
                let middle = bounds.origin.y + bounds.size.height / 2.;
                let mut bar = |from: f32, width: Pixels, high: f32, color: theme::Token| {
                    let at = point(left + wide * from, middle - px(high / 2.));
                    window.paint_quad(fill(Bounds::new(at, size(width, px(high))), rgb(color)));
                };
                bar(0., wide, 2., theme::BORDER_STRONG);
                bar(0., wide * share, 2., if past { theme::WARNING } else { theme::MUTED });
                // A pixel each, however many there are.
                let mut before = None;
                for (at, color) in marks {
                    let pixel = (f32::from(wide) * at) as i32;
                    if before.replace((pixel, color)) != Some((pixel, color)) {
                        bar(at, px(1.), 8., color);
                    }
                }
                if past {
                    bar(share, px(3.), 14., theme::WARNING);
                }
            },
        );
        let track = format!("factory-time:{id}");
        let press = cx.listener(move |this: &mut Self, e: &MouseDownEvent, window: &mut Window, cx| {
            cx.stop_propagation();
            if this.input == Origin::User {
                this.time_press(id, e.position, window, cx);
            }
        });
        let track = div()
            .id(ElementId::Name(track.clone().into()))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(20.))
            .cursor_pointer()
            .child(line.absolute().size_full())
            .child(self.controls.mark(track))
            .on_mouse_down(MouseButton::Left, press);
        let button = |mark: String, face: ui::Face, tip: &'static str, step: Step, cx: &mut Context<Self>| {
            let click = cx.listener(move |this, _, window, cx| this.floor_step(id, step.clone(), window, cx));
            ui::button(ElementId::Name(mark.clone().into()), ui::Button::Ghost(face), ui::State::Rest)
                .child(self.controls.mark(mark))
                .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(click)
        };
        let (face, tip) = match seen.plays {
            true => ("⏸", "Hold"),
            false if trail.is_some() => ("▶", "Replay this packet"),
            false => ("▶", if past { "Play on" } else { "Replay since the last find" }),
        };
        let play = button(format!("factory-play:{id}"), ui::Face::Label(face.into()), tip, Step::Play(!seen.plays), cx);
        let now = past.then(|| {
            let face = ui::Face::Label("Now".into());
            button(format!("factory-now:{id}"), face, "Back to now", Step::Moment(None), cx)
        });
        let said = self.model.factory_moment(id, factory).map(|(line, title)| {
            let (day, hour) = when(line.at);
            let words = title.map_or(line.said.clone(), |title| format!("{} · {title}", line.said));
            let words = ottospace_core::transcript::clean(&words);
            let time = div().flex_none().text_color(rgb(theme::WARNING)).child(format!("Past · {day}, {hour}"));
            div().flex().gap_2().px_1().child(time).child(div().flex_1().min_w_0().truncate().child(words))
        });
        let row = div().flex().items_center().gap_2().child(play).child(track).children(now);
        let bar = div().absolute().bottom_2().left_2().right_2().flex().flex_col().text_xs();
        Some(bar.text_color(rgb(theme::TEXT)).children(said).child(row).into_any_element())
    }

    /// When something was, as `id` shows it: so long ago, or in its past the day and hour.
    pub(crate) fn past_when(&self, id: PaneId, at: u64) -> String {
        if self.model.factory_canvas(id).then.is_some() {
            let (day, hour) = when(at);
            return format!("{day}, {hour}");
        }
        format!("{} ago", progress::duration(self.model.now().saturating_sub(at)))
    }

    /// `3 landed`: a click lists them.
    pub(crate) fn landed_word(&self, id: PaneId, landed: usize, cx: &Context<Self>) -> AnyElement {
        let mark = format!("factory-landed:{id}");
        let on = !self.model.factory_canvas(id).done;
        div()
            .id(ElementId::Name(mark.clone().into()))
            .relative()
            .child(self.controls.mark(mark))
            .child(format!("· {landed} landed"))
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Past(on), window, cx)))
            .into_any_element()
    }

    /// The packets that were at `station` then.
    pub(crate) fn past_rows(
        &self,
        id: PaneId,
        factory: &Factory,
        station: &Station,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let then = self.model.factory_seen(id, factory)?;
        let sent = then.sent(factory, &station.id).into_iter().map(|(packet, _)| (packet, "at work"));
        let waits = if matches!(station.kind, Kind::Queue { .. }) { "" } else { "waiting" };
        let queued = then.queued(factory, &station.id).into_iter().map(|packet| (packet, waits));
        let rows: Vec<(&Packet, &str)> = sent.chain(queued).collect();
        self.packet_list(id, &format!("factory-then:{id}:{}", station.id), rows, cx)
    }

    /// `rows`, each packet's title and a word of it.
    fn packet_list(
        &self,
        id: PaneId,
        area: &str,
        rows: Vec<(&Packet, &str)>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let row = |(packet, word): (&Packet, &str)| {
            let word = div().flex_none().text_color(rgb(theme::MUTED)).child(word.to_string());
            div().flex().gap_1().child(self.packet_title(id, packet, cx)).child(word)
        };
        let rows: Vec<_> = rows.into_iter().map(row).collect();
        let list = div().id(ElementId::Name(area.to_string().into())).max_h(px(260.)).overflow_y_scroll();
        let some = !rows.is_empty();
        some.then(|| self.bars.area(area, list.children(rows), theme::RAISED).pt_1().into_any_element())
    }

    /// The open card of its past: a packet's trail, or the packets done with.
    pub(crate) fn past_card(&self, id: PaneId, factory: &Factory, cx: &mut Context<Self>) -> Option<AnyElement> {
        let seen = self.model.factory_canvas(id);
        if let Some(packet) = seen.trail {
            return self.trail_card(id, factory, packet, cx);
        }
        let log = self.model.factory_seen(id, factory).filter(|_| seen.done)?;
        let mut done: Vec<&Packet> = log.packets().filter(|packet| !packet.open()).collect();
        // The last merged first, then what was taken out.
        done.sort_by_key(|packet| std::cmp::Reverse((packet.merged, packet.id)));
        let word = |packet: &Packet| match packet {
            Packet { merged: Some(_), .. } => "landed",
            Packet { rejected: true, .. } => "refused",
            _ => "taken out",
        };
        let more = done.len().saturating_sub(MOST_DONE);
        let rows = done.into_iter().take(MOST_DONE).map(|packet| (packet, word(packet))).collect();
        let own = format!("factory-done:{id}");
        let card = card(own.clone()).child(self.controls.mark(own)).child(div().text_sm().child("Done with"));
        let more = (more > 0).then(|| div().text_color(rgb(theme::MUTED)).child(format!("and {more} more")));
        Some(
            card.children(self.packet_list(id, &format!("factory-dones:{id}"), rows, cx))
                .children(more)
                .into_any_element(),
        )
    }

    /// How packet `n` came about: a line for each entry, the one on show open. A click goes there.
    fn trail_card(&self, id: PaneId, factory: &Factory, n: PacketId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let packet = self.model.factory_log(factory)?.packet(n)?;
        let lines = self.model.factory_trail(factory, n);
        let at = self.model.factory_canvas(id).at();
        // The last of its own by then.
        let open = lines.iter().rposition(|line| at.is_none_or(|at| line.n <= at));
        let mut day = String::new();
        let rows = lines.iter().enumerate().flat_map(|(i, line)| {
            let (on, hour) = when(line.at);
            let new =
                (on != day).then(|| div().pt_1().text_color(rgb(theme::MUTED)).child(on.clone()).into_any_element());
            day = on;
            let row =
                self.trail_row(id, factory, n, (line, &hour), (open == Some(i), open.is_some_and(|open| i > open)), cx);
            new.into_iter().chain([row])
        });
        let rows: Vec<AnyElement> = rows.collect();
        let own = format!("factory-trail:{id}");
        let body = div()
            .id(ElementId::Name(format!("{own}-body").into()))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .child(div().text_sm().child(ottospace_core::transcript::clean(&packet.title)))
            .children(rows);
        let body = self.bars.area(&format!("{own}:{n}"), body.pr(px(10.)), theme::RAISED).mr(px(-10.));
        Some(card(own.clone()).max_h(relative(0.8)).child(self.controls.mark(own)).child(body).into_any_element())
    }

    fn trail_row(
        &self,
        id: PaneId,
        factory: &Factory,
        packet: PacketId,
        (line, hour): (&Line, &str),
        (open, later): (bool, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (n, color) = (line.n, if later { theme::MUTED } else { theme::TEXT });
        let mark = format!("factory-step:{id}:{n}");
        let go = cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Moment(Some(n)), window, cx));
        let time = div().flex_none().w(px(38.)).text_color(rgb(theme::MUTED)).child(hour.to_string());
        let talk =
            line.attempt.filter(|attempt| open && self.model.packet_try(&factory.file, packet, *attempt).is_some());
        let talk = talk.map(|attempt| {
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.floor_step(id, Step::Try { packet, attempt }, window, cx);
            };
            let tip = ("icons/go.svg", "Open its conversation");
            self.quiet_icon_word(format!("factory-try:{id}:{n}"), tip, ("factory-step", false), click, cx)
        });
        let head = div()
            .id(ElementId::Name(mark.clone().into()))
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .cursor_pointer()
            .text_color(rgb(color))
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(self.controls.mark(mark))
            .child(time)
            .child(div().flex_1().min_w_0().child(line.said.clone()))
            .on_click(go);
        let more = (open && !line.more.is_empty()).then(|| {
            let text = self.told_text(format!("factory-more:{id}:{n}"), &line.more);
            div().pl(px(42.)).pb_1().text_color(rgb(theme::MUTED)).child(text)
        });
        let head = div().flex().items_center().py_0p5().child(head).children(talk);
        div()
            .group("factory-step")
            .when(open, |row| row.bg(rgb(theme::SELECTED)))
            .child(head)
            .children(more)
            .into_any_element()
    }
}
