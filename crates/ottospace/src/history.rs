//! The History section in the shell (`history` flag): the listed repositories' past sessions, read
//! on a thread of its own while the section is open (the poller's listing, `sessions::list`), and
//! drawn newest first. Read-only; a row opens nothing yet (`docs/ai/history.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, rgb};
use ottospace_core::features::Feature;
use ottospace_core::history::Row;
use ottospace_core::sessions::Found;
use ottospace_core::tasks::Group;
use ottospace_core::{Action, Origin, Section, projects, theme};
use ottospace_sessions::{ConfigDirs, SessionReader};

use crate::{Mark, Workspace, config, cut_text, home, mark, now_ms, progress, rect, repos, row_meta, sidebar_row};

/// The reader thread (started at the first read), and when it was last asked.
pub struct Reader {
    /// Sessions are read: not with `"sessions": false`, nor in a test run that names no folder.
    on: bool,
    /// Where they are read, until the thread takes them.
    dirs: Option<ConfigDirs>,
    asks: Option<Sender<u64>>,
    reads: Option<Receiver<Vec<Found>>>,
    /// The section is open: an ask queued behind a slow listing is dropped once it closes.
    shown: Arc<AtomicBool>,
    last: Option<u64>,
    open: bool,
}

impl Reader {
    pub fn new() -> Self {
        let shown = Arc::new(AtomicBool::new(false));
        let dirs = config::session_dirs();
        Self { on: dirs.is_some(), dirs, asks: None, reads: None, shown, last: None, open: false }
    }

    /// Asks for a read, starting the thread the first time.
    fn ask(&mut self, now: u64) {
        if self.asks.is_none()
            && let Some(dirs) = self.dirs.take()
        {
            let (asks, inbox) = channel::<u64>();
            let (done, reads) = channel();
            let shown = self.shown.clone();
            std::thread::spawn(move || {
                // Kept across reads: each runner caches the heads it read.
                let readers = ottospace_sessions::readers(&dirs);
                let runners: Vec<&dyn SessionReader> = readers.iter().map(|r| r.as_ref()).collect();
                while let Ok(mut now) = inbox.recv() {
                    // Only the latest ask: a slow listing is not read once per tick behind.
                    while let Ok(newer) = inbox.try_recv() {
                        now = newer;
                    }
                    if !shown.load(Ordering::Relaxed) {
                        continue;
                    }
                    if done.send(read(&runners, now)).is_err() {
                        return;
                    }
                    ottospace_mac::wake::post();
                }
            });
            (self.asks, self.reads) = (Some(asks), Some(reads));
        }
        if let Some(asks) = &self.asks {
            let _ = asks.send(now);
        }
    }
}

/// Every session of the listed repositories and worktrees, newest first, with its title and model
/// for the first `MAX_READ` (each read from its file's end, again only when it changed).
fn read(runners: &[&dyn SessionReader], now: u64) -> Vec<Found> {
    let (checkouts, sessions) = crate::sessions::list(runners, &repos::scan());
    let placed = sessions.iter().filter_map(|(runner, session)| {
        let repo = crate::sessions::repo_of(&checkouts, session)?;
        Some((*runner, session, repo))
    });
    let found = placed.take(ottospace_core::history::MAX_READ).map(|(runner, session, repo)| Found {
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
        let on = self.history.on;
        if on != self.model.history.on {
            self.dispatch(Action::SetHistory { on, listed: Vec::new() }, Origin::System, window, cx);
        }
        let open = self.model.sidebar() == Some(Section::History);
        let opened = open && !self.history.open;
        self.history.open = open;
        self.history.shown.store(open, Ordering::Relaxed);
        let now = now_ms();
        if on && projects::due(open, opened, self.history.last, now) {
            self.history.last = Some(now);
            self.history.ask(now);
        }
        let reads: Vec<Vec<Found>> = self.history.reads.iter().flat_map(|reads| reads.try_iter()).collect();
        if let Some(listed) = reads.into_iter().last() {
            self.dispatch(Action::SetHistory { on, listed }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The History section: one row a session, newest first: a dot (lit while it works), its title
    /// (else its repository) and how long ago. The rest is in its hover card, as Elsewhere's.
    pub(crate) fn render_history_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.model.history_rows();
        let empty = rows.is_empty().then(|| {
            let hint = "No sessions yet: Claude Code and Codex sessions in your listed repositories show here.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let drawn = rows.into_iter().enumerate().map(|(at, row)| {
            // As Elsewhere's: amber while it needs you, lit while it works.
            let color = match (row.waits_for, row.active) {
                (Some(_), _) => theme::task(Group::NeedsYou),
                (None, true) => theme::task(Group::Running),
                (None, false) => theme::BORDER_STRONG,
            };
            let card = row.clone();
            let (runner, id) = (row.runner.clone(), row.id.clone());
            sidebar_row(("past", at), self.model.list == Some(at))
                .child(home::dot(color))
                // The title may be text a model wrote: drawn as it is, on one line.
                .child(cut_text(row.title().to_string()).flex_1())
                .children(row.age.clone().map(row_meta))
                .child(mark(&self.marks, Mark::Past(at)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| progress::SessionCard(card.clone()))))
                // Its transcript in the drawer, read-only.
                .on_click(cx.listener(move |this, _, window, cx| {
                    let open = Action::HistoryOpen { runner: runner.clone(), id: id.clone() };
                    this.dispatch(open, this.input, window, cx);
                }))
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
