//! The Curtain's board, drawn: on every display but the prompt's, while a city shows (`rules::board`).
//! Its rows are counted once a second, not each frame; between blinks it draws nothing.

use std::time::{Duration, Instant};

use gpui::{Context, Div, ParentElement, Styled, div, px};
use ottospace_core::curtain::board::{self, Row};
use ottospace_core::curtain::{Count, Curtain};
use ottospace_core::theme;

use crate::look::rgb;
use crate::{Workspace, now_ms};

/// The row of the agents in no listed repository.
const ELSEWHERE: &str = "no repository";
const COUNTED: Duration = Duration::from_secs(1);
/// A working agent's block, a shade each blink: green, as the cursor alone is blue.
const SHADES: [f32; 4] = [1., 0.7, 0.4, 0.7];

/// The rows last counted, and the time then: for which city, when.
#[derive(Default)]
pub(super) struct Board {
    pub(super) rows: Vec<Row>,
    clock: String,
    at: Option<(Instant, String)>,
    /// Its next frame is on a timer.
    waits: std::cell::Cell<bool>,
}

/// A test run opens no window over a display: this draws the board in its own, in place of the city.
pub(super) fn in_window() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    set("OTTOSPACE_E2E") && set("OTTOSPACE_CURTAIN_BOARD")
}

impl Workspace {
    /// Its rows and clock read again: each second, and as the city changes. Whether they changed; kept once
    /// lifted: they fade as drawn.
    pub(super) fn curtain_board_count(&mut self) -> bool {
        let Some(city) = self.model.curtain_dir() else {
            let gone = self.model.curtain.is_some() && !self.curtain.board.rows.is_empty();
            if gone {
                self.curtain.board = Board::default();
            }
            return gone;
        };
        let kept = self.curtain.board.at.as_ref().is_some_and(|(at, of)| of == city && at.elapsed() < COUNTED);
        if kept || !(in_window() || self.model.curtain_covers().len() > 1) {
            return false;
        }
        let (city, now) = (city.to_string(), now_ms());
        let rows = self.model.curtain_board(&city);
        let clock = ottospace_core::calendar::clock(now, crate::calendar::zone_offset(now));
        let board = &mut self.curtain.board;
        let changed = (&board.rows, &board.clock) != (&rows, &clock);
        (board.rows, board.clock, board.at) = (rows, clock, Some((Instant::now(), city)));
        changed
    }

    /// Every repository with an agent over all of `base`, sized by its display's `size` (`board::wide`): read from afar.
    pub(super) fn curtain_board_drawn(
        &self,
        base: Div,
        curtain: &Curtain,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Div {
        let wide = board::wide(size.0, size.1);
        let calm = crate::dial::calm();
        let now = now_ms();
        let look = board::look(curtain.listed, curtain.turn.since, now, calm);
        self.curtain_board_wake(curtain, cx);
        let rows = &self.curtain.board.rows;
        let of = |share: f32| px(wide * share / 100.);
        let cursor = || div().flex_none().w(of(1.05)).h(of(1.95)).bg(rgb(theme::PRIMARY));
        let typed: String = board::COMMAND.chars().take(look.typed).collect();
        let command = div()
            .flex()
            .items_center()
            .h(of(3.4))
            .text_size(of(2.9))
            .text_color(rgb(theme::TEXT))
            .child(typed)
            .children((look.rows == 0).then(|| div().w(of(1.75)).h(of(3.2)).bg(rgb(theme::PRIMARY))));
        let line = |at: usize, row: &Row| {
            let name = row.dir.as_ref().map(|dir| self.curtain.names.get(dir).cloned().unwrap_or_default());
            let name = name.unwrap_or_else(|| ELSEWHERE.into());
            // In no repository: muted whole, as an owner is.
            let from = if row.dir.is_none() { name.len() } else { name.rfind('/').map_or(0, |at| at + 1) };
            let (owner, repo) = name.split_at(from);
            let blocks = row.blocks();
            let size = || div().flex_none().w(of(1.15)).h(of(1.6));
            let block = |color: theme::Token| size().bg(rgb(color));
            // Hollow: there, not at work.
            let hollow = || size().border(of(0.15)).border_color(rgb(theme::Token::SkylineGrew));
            let shade = |n: usize| if calm { 1. } else { SHADES[(look.beat as usize + at * 3 + n * 2) % 4] };
            let count = |wide: f32, n: usize, words: &str, color: theme::Token| {
                let said = div().flex_none().w(of(wide)).flex().justify_end().text_color(rgb(color));
                said.opacity(if n == 0 { 0.35 } else { 1. }).child(format!("{n} {words}"))
            };
            let asks = if row.count.needs_you == 0 { theme::MUTED } else { theme::WARNING };
            div()
                .flex()
                .items_center()
                .h(of(4.1))
                .child(div().flex_none().w(of(1.8)).children((row.here && look.cursor).then(cursor)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(of(30.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(div().text_color(rgb(theme::MUTED)).child(owner.to_string()))
                        .child(repo.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .gap(of(0.45))
                        .children((0..blocks.working).map(|n| block(theme::Token::SkylineGrew).opacity(shade(n))))
                        .children((0..blocks.waiting).map(|_| hollow()))
                        .children((0..blocks.needs_you).map(|_| block(theme::WARNING))),
                )
                .child(count(11.2, row.count.working, "working", theme::MUTED))
                .child(count(11.7, row.count.waiting, "waiting", theme::MUTED))
                .child(count(
                    13.7,
                    row.count.needs_you,
                    if row.count.needs_you == 1 { "needs you" } else { "need you" },
                    asks,
                ))
        };
        let shown = board::page(rows).into_iter().take(look.rows).enumerate().map(|(at, row)| line(at, row));
        let sum = |of: fn(&Count) -> usize| rows.iter().map(|row| of(&row.count)).sum::<usize>();
        let (working, waiting, needs) = (sum(|n| n.working), sum(|n| n.waiting), sum(|n| n.needs_you));
        let repos = rows.iter().filter(|row| row.dir.is_some()).count();
        let many = if repos == 1 { "repository" } else { "repositories" };
        // With the rows: nothing is counted before the command has run.
        let foot = div()
            .mt_auto()
            .opacity(if look.rows == 0 { 0. } else { 1. })
            .flex()
            .justify_between()
            .text_size(of(1.35))
            .text_color(rgb(theme::MUTED))
            .child(
                div().flex().child(format!("{repos} {many}, {working} working, {waiting} waiting, ")).child(
                    div()
                        .text_color(rgb(if needs == 0 { theme::MUTED } else { theme::WARNING }))
                        .child(format!("{needs} {}", if needs == 1 { "needs you" } else { "need you" })),
                ),
            )
            .child(self.curtain.board.clock.clone());
        // Lifted: where it was last drawn.
        let drift = self.lift_now().map_or_else(|| self.curtain_shows(curtain), |(_, _, shows)| shows).drift;
        let all = div()
            .absolute()
            .left(of(6.) + px(drift.0))
            .top(of(5.) + px(drift.1))
            .right(of(6.) - px(drift.0))
            .bottom(of(4.) - px(drift.1))
            .flex()
            .flex_col()
            .font_family(crate::terminal::font_family())
            .text_size(of(1.75))
            .text_color(rgb(theme::TEXT))
            .child(command)
            .child(div().mt(of(2.6)).flex().flex_col().children(shown))
            .child(foot);
        base.relative().overflow_hidden().bg(super::ground()).child(all)
    }

    /// Its next frame (`board::wake`) on a timer, in its own windows alone. None once lifted: the fade's draw it.
    fn curtain_board_wake(&self, curtain: &Curtain, cx: &mut Context<Self>) {
        let due = board::wake(curtain.listed, curtain.turn.since, now_ms(), crate::dial::calm());
        let Some(at) = due.filter(|_| self.model.curtain.is_some()) else { return };
        if self.curtain.board.waits.replace(true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(at.saturating_sub(now_ms()))).await;
            let _ = this.update(cx, |this, cx| {
                this.curtain.board.waits.set(false);
                if in_window() {
                    cx.notify();
                }
                let covers = this.model.curtain_covers();
                let boards = this.curtain.covers.iter().zip(covers).filter(|(_, cover)| !cover.prompt);
                for (panel, _) in boards {
                    panel.redraw(cx);
                }
            });
        })
        .detach();
    }
}
