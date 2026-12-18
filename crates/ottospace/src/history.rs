//! The History section in the shell (`history` flag): the listed repositories' past sessions, read
//! on a thread of its own while the section is open (the poller's listing, `sessions::list`), and
//! drawn newest first. Read-only; a row opens nothing yet (`docs/ai/history.md`).

use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, rgb};
use ottospace_core::features::Feature;
use ottospace_core::history::Row;
use ottospace_core::sessions::Found;
use ottospace_core::{Action, Origin, Section, projects, theme};
use ottospace_sessions::SessionReader;

use crate::{Mark, Workspace, config, cut_text, home, mark, now_ms, progress, rect, repos, row_meta, sidebar_row};

/// The reader thread, and when it was last asked.
pub struct Reader {
    /// `None`: no session is read (`"sessions": false`, or a test run that names no folder).
    asks: Option<Sender<u64>>,
    reads: Receiver<Vec<Found>>,
    last: Option<u64>,
    open: bool,
}

impl Reader {
    pub fn new() -> Self {
        let (done, reads) = channel();
        let asks = config::session_dirs().map(|dirs| {
            let (asks, inbox) = channel::<u64>();
            std::thread::spawn(move || {
                // Kept across reads: each runner caches the heads it read.
                let readers = ottospace_sessions::readers(&dirs);
                let runners: Vec<&dyn SessionReader> = readers.iter().map(|r| r.as_ref()).collect();
                while let Ok(mut now) = inbox.recv() {
                    // Only the latest ask: a slow listing is not read once per tick behind.
                    while let Ok(newer) = inbox.try_recv() {
                        now = newer;
                    }
                    if done.send(read(&runners, now)).is_err() {
                        return;
                    }
                    ottospace_mac::wake::post();
                }
            });
            asks
        });
        Self { asks, reads, last: None, open: false }
    }
}

/// Every session of the listed repositories and worktrees, newest first, with its title and model
/// for the first `MAX_HISTORY` (each read from its file's end, again only when it changed).
fn read(runners: &[&dyn SessionReader], now: u64) -> Vec<Found> {
    let (checkouts, sessions) = crate::sessions::list(runners, &repos::scan());
    let placed = sessions.iter().filter_map(|(runner, session)| {
        let repo = crate::sessions::repo_of(&checkouts, session)?;
        Some((*runner, session, repo))
    });
    let found = placed.take(ottospace_core::history::MAX_HISTORY).map(|(runner, session, repo)| Found {
        title: runner.title(session),
        model: runner.model(session),
        ..crate::sessions::as_found(session, repo, now)
    });
    found.collect()
}

impl Workspace {
    /// Whether sessions are read to the core, and a read while the section is open: on its
    /// opening, then every 10 s (`projects::due`).
    pub(crate) fn tick_history(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let on = self.history.asks.is_some();
        if on != self.model.history.on {
            self.dispatch(Action::SetHistory { on, listed: Vec::new() }, Origin::System, window, cx);
        }
        let open = self.model.sidebar == Some(Section::History);
        let opened = open && !self.history.open;
        self.history.open = open;
        let now = now_ms();
        if let Some(asks) = self.history.asks.as_ref().filter(|_| projects::due(open, opened, self.history.last, now)) {
            self.history.last = Some(now);
            let _ = asks.send(now);
        }
        let reads: Vec<Vec<Found>> = self.history.reads.try_iter().collect();
        if let Some(listed) = reads.into_iter().last() {
            self.dispatch(Action::SetHistory { on, listed }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The History section: one row a session, newest first: a dot (lit while it works), its title
    /// (else its repository) and how long ago. The rest is in its hover card, as Elsewhere's.
    pub(crate) fn render_history_section(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.model.history_rows();
        let empty = rows.is_empty().then(|| {
            let hint = "No sessions yet: Claude Code and Codex sessions in your listed repositories show here.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let drawn = rows.into_iter().enumerate().map(|(at, row)| {
            let color =
                if row.active { theme::task(ottospace_core::tasks::Group::Running) } else { theme::BORDER_STRONG };
            let card = row.clone();
            sidebar_row(("past", at), self.model.list == Some(at))
                .child(home::dot(color))
                // The title may be text a model wrote: drawn as it is, on one line.
                .child(cut_text(row.title().to_string()).flex_1())
                .children(row.age.clone().map(row_meta))
                .child(mark(&self.marks, Mark::Past(at)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| progress::SessionCard(card.clone()))))
        });
        let list = div().id("history").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(drawn);
        self.bars.tracked("history", list, &self.list_scroll, theme::RAISED).min_h(gpui::px(0.))
    }

    /// The section as the state gives it: no title, model or path, only each row's runner, when it
    /// was last active, whether it has a title, and where it was drawn (`row`).
    pub(crate) fn history_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let on = self.on(Feature::History) && self.model.history.on;
        let shown = self.model.history_shown();
        let row = |(at, session): (usize, &&Found)| {
            let mut row = serde_json::json!(Row::of(session));
            row["row"] = serde_json::json!(marks.get(&Mark::Past(at)).copied().map(rect));
            row
        };
        let rows: Vec<serde_json::Value> = shown.iter().enumerate().filter(|_| on).map(row).collect();
        serde_json::json!({ "on": on, "rows": rows })
    }
}
