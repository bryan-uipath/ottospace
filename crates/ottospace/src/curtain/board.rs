//! The Curtain's board, drawn: on every display but the prompt's, while a city shows (`rules::board`).
//! Its rows are counted once a second, not each frame; between blinks it draws nothing.

use std::time::{Duration, Instant};

use gpui::{Context, Div, ParentElement, Styled, div, px};
use ottospace_core::curtain::board::{self, Machine, Row};
use ottospace_core::curtain::{Count, Curtain};
use ottospace_core::load::Heat;
use ottospace_core::theme;

use crate::look::rgb;
use crate::{Workspace, now_ms};

/// The row of the agents in no listed repository.
const ELSEWHERE: &str = "no repository";
const COUNTED: Duration = Duration::from_secs(1);
/// A working agent's block, a shade each blink: green, as the cursor alone is blue.
const SHADES: [f32; 4] = [1., 0.7, 0.4, 0.7];

/// The rows and machines last counted, and the time then: for which city, when.
#[derive(Default)]
pub(super) struct Board {
    pub(super) rows: Vec<Row>,
    /// Empty with the `workers` flag off.
    pub(super) machines: Vec<Machine>,
    /// Counted with the rows, so a task that starts is never in both.
    queued: usize,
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
        let machines = self.model.curtain_machines(&rows, now, &self.status_usage);
        let queued = self.model.agents().queued;
        let clock = ottospace_core::calendar::clock(now, crate::calendar::zone_offset(now));
        let board = &mut self.curtain.board;
        let changed = (&board.rows, &board.machines, board.queued, &board.clock) != (&rows, &machines, queued, &clock);
        (board.rows, board.machines, board.queued, board.clock) = (rows, machines, queued, clock);
        board.at = Some((Instant::now(), city));
        changed
    }

    /// Every repository with an agent, then every machine, over all of `base`, sized by its display's `size` (`board::wide`): read from afar.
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
        let (rows, machines) = (&self.curtain.board.rows, &self.curtain.board.machines);
        let two = !machines.is_empty();
        let look = board::look(curtain.listed, curtain.turn.since, now, two, calm);
        self.curtain_board_wake(curtain, cx);
        let (rows_fit, machines_fit) = board::fit(rows.len(), machines.len());
        let of = |share: f32| px(wide * share / 100.);
        let cursor = || div().flex_none().w(of(1.05)).h(of(1.95)).bg(rgb(theme::PRIMARY));
        // `typed` letters of `text`, its cursor after them while it has one.
        let command = |text: &str, typed: usize, cursor: bool| {
            let typed: String = text.chars().take(typed).collect();
            div()
                .flex()
                .items_center()
                .h(of(3.4))
                .text_size(of(2.9))
                .text_color(rgb(theme::TEXT))
                .child(typed)
                .children(cursor.then(|| div().w(of(1.75)).h(of(3.2)).bg(rgb(theme::PRIMARY))))
        };
        // Closer with machines under them: both lists fit.
        let tall = if two { 3.4 } else { 4.1 };
        let count = |wide: f32, n: usize, words: &str, color: theme::Token| {
            let said = div().flex_none().w(of(wide)).flex().justify_end().text_color(rgb(color));
            said.opacity(if n == 0 { 0.35 } else { 1. }).child(format!("{n} {words}"))
        };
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
            let asks = if row.count.needs_you == 0 { theme::MUTED } else { theme::WARNING };
            div()
                .flex()
                .items_center()
                .h(of(tall))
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
                        .children((0..blocks.background).map(|_| hollow()))
                        .children((0..blocks.needs_you).map(|_| block(theme::WARNING))),
                )
                .child(count(11.2, row.count.working, "working", theme::MUTED))
                .child(count(17.7, row.count.background, "in background", theme::MUTED))
                .child(count(
                    13.7,
                    row.count.needs_you,
                    if row.count.needs_you == 1 { "needs you" } else { "need you" },
                    asks,
                ))
        };
        let agents = |n: usize| count(13.7, n, if n == 1 { "agent" } else { "agents" }, theme::MUTED);
        // In the rows' columns: a dot a core, as in the status bar, then CPU, memory and agents. Not up: its state.
        let machine = |m: &Machine| {
            let dot = |c: &u8| div().flex_none().size(of(1.15)).rounded_full().bg(rgb(theme::heat(Heat::of(*c))));
            let share = |wide: f32, n: Option<u8>, words: &str| {
                let said = div().flex_none().w(of(wide)).flex().justify_end().text_color(rgb(theme::MUTED));
                said.children(n.map(|n| format!("{n}% {words}")))
            };
            let name = div().flex_none().w(of(30.)).overflow_hidden().whitespace_nowrap().child(m.name.clone());
            let load = div().flex().flex_1().min_w_0().whitespace_nowrap().gap(of(0.45));
            div()
                .flex()
                .items_center()
                .h(of(tall))
                .pl(of(1.8))
                .child(name.text_color(rgb(if m.away.is_none() { theme::TEXT } else { theme::MUTED })))
                .child(load.text_color(rgb(theme::MUTED)).children(m.cores.iter().map(dot)).children(m.away.clone()))
                .child(share(9.7, m.cpu, "CPU"))
                .child(share(13.2, m.memory, "memory"))
                .child(agents(m.agents))
        };
        let listed = two.then(|| {
            let (on, off) = board::shown(machines, machines_fit);
            let more = (!off.is_empty()).then(|| {
                let line = div().flex().items_center().justify_between().h(of(tall)).pl(of(1.8));
                let said = div().text_color(rgb(theme::MUTED)).child(format!("{} more", off.len()));
                line.child(said).child(agents(off.iter().map(|m| m.agents).sum()))
            });
            let shown = on.into_iter().map(machine).chain(more).take(look.machines);
            let typing = look.machines == 0 && look.machines_typed > 0;
            let command = command(board::MACHINES, look.machines_typed, typing);
            div().mt(of(2.2)).child(command).child(div().mt(of(1.4)).flex().flex_col().children(shown))
        });
        let shown = board::page(rows, rows_fit).into_iter().take(look.rows).enumerate().map(|(at, row)| line(at, row));
        let sum = |of: fn(&Count) -> usize| rows.iter().map(|row| of(&row.count)).sum::<usize>();
        let (working, needs) = (sum(|n| n.working), sum(|n| n.needs_you));
        let (background, queued) = (sum(|n| n.background), self.curtain.board.queued);
        let repos = rows.iter().filter(|row| row.dir.is_some()).count();
        let many = if repos == 1 { "repository" } else { "repositories" };
        let on = match machines.len() {
            0 => String::new(),
            1 => "1 machine, ".into(),
            n => format!("{n} machines, "),
        };
        // With the rows: nothing is counted before the command has run.
        let foot = div()
            .mt_auto()
            .opacity(if look.rows == 0 { 0. } else { 1. })
            .flex()
            .justify_between()
            .text_size(of(1.35))
            .text_color(rgb(theme::MUTED))
            .child(
                div()
                    .flex()
                    .child(format!(
                        "{repos} {many}, {on}{working} working, {background} in background, {queued} queued, "
                    ))
                    .child(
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
            .child(command(board::COMMAND, look.typed, look.rows == 0))
            .child(div().mt(of(if two { 1.4 } else { 2.6 })).flex().flex_col().children(shown))
            .children(listed)
            .child(foot);
        base.relative().overflow_hidden().bg(super::ground()).child(all)
    }

    /// Its next frame (`board::wake`) on a timer, in its own windows alone. None once lifted: the fade's draw it.
    fn curtain_board_wake(&self, curtain: &Curtain, cx: &mut Context<Self>) {
        let two = !self.curtain.board.machines.is_empty();
        let due = board::wake(curtain.listed, curtain.turn.since, now_ms(), two, crate::dial::calm());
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
