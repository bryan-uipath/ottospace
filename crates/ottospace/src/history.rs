//! The History section in the shell: the listed repositories' past sessions, read
//! on a thread of its own while the section is open (the poller's listing, `sessions::list`), and
//! drawn newest first. Read-only; a row opens nothing yet (`docs/ai/history.md`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*};
use ottospace_core::history::Row;
use ottospace_core::sessions::Found;
use ottospace_core::tasks::Group;
use ottospace_core::{Action, Origin, Section, projects, theme};
use ottospace_sessions::{ConfigDirs, SessionReader};

use crate::look::rgb;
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
    /// A read came: nothing listed before is no empty section.
    seen: bool,
    /// The tokens of the session History's look shows, tallied on a thread of its own.
    tally: Option<Tally>,
}

/// A session's files tallied (`ottospace_sessions::tally`), again as they grow, until dropped.
struct Tally {
    key: (String, String),
    read: Receiver<ottospace_core::history::Tokens>,
    stop: Arc<AtomicBool>,
}

/// How often a shown session's files are tallied again, and how much of each at once.
const TALLY_MS: u64 = 2000;
const TALLY_BUDGET: u64 = 8 << 20;

impl Drop for Tally {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Tally {
    fn start(found: &Found, dirs: ConfigDirs) -> Option<Self> {
        let runner = ottospace_core::runner::RunnerId::named(&found.runner)?;
        let (key, cwd) = ((found.runner.clone(), found.id.clone()), std::path::PathBuf::from(&found.cwd));
        let (send, read) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, id) = (stop.clone(), found.id.clone());
        std::thread::spawn(move || {
            let Some(reader) = ottospace_sessions::reader(runner, &dirs) else { return };
            let (mut session, mut tally) = (None, ottospace_sessions::tally::Reader::default());
            let mut sent = None;
            while !stopped.load(Ordering::Relaxed) {
                let find = || reader.sessions(std::slice::from_ref(&cwd)).ok()?.into_iter().find(|s| s.id == id);
                session = session.or_else(find);
                let mut more = false;
                if let Some(at) = &session {
                    match tally.advance(reader.as_ref(), at, TALLY_BUDGET) {
                        Ok(read) => {
                            more = !read.caught_up;
                            // Sent once whole, then on each change (over batches, compactions too).
                            let now = (!more).then(|| usage(&tally.tally)).filter(|now| sent.as_ref() != Some(now));
                            if let Some(now) = now {
                                if send.send(now.clone()).is_err() {
                                    return;
                                }
                                sent = Some(now);
                                ottospace_mac::wake::post();
                            }
                        }
                        // Its file moved: found again at the next look.
                        Err(_) => session = None,
                    }
                }
                if !more {
                    std::thread::sleep(std::time::Duration::from_millis(TALLY_MS));
                }
            }
        });
        Some(Self { key, read, stop })
    }
}

/// A tally as the core keeps it.
fn usage(tally: &ottospace_sessions::tally::Tally) -> ottospace_core::history::Tokens {
    use ottospace_core::history::{ModelTokens, Tokens};
    let models = tally.models.iter().map(|((model, sub), u)| ModelTokens {
        model: model.clone(),
        sub: *sub,
        input: u.input,
        cached: u.cached,
        cache_write: u.cache_write,
        output: u.output,
    });
    let mut skills: Vec<(String, u32)> = tally.skills.iter().map(|(name, n)| (name.clone(), *n)).collect();
    skills.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let compactions = tally.compactions.clone();
    let (steps, context, window) = (tally.steps.clone(), tally.context, tally.window);
    Tokens { models: models.collect(), steps, compactions, skills, context, window }
}

impl Reader {
    pub fn new() -> Self {
        let shown = Arc::new(AtomicBool::new(false));
        let dirs = config::session_dirs();
        Self {
            on: dirs.is_some(),
            dirs,
            asks: None,
            reads: None,
            shown,
            last: None,
            open: false,
            seen: false,
            tally: None,
        }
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
            self.history.seen = true;
            cx.notify();
        }
        self.tick_history_tally(window, cx);
    }

    /// Tallies the session History's look shows, while it does; gives the core each tally.
    fn tick_history_tally(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let looked = self.model.history_looked().filter(|_| self.history.on).cloned();
        let key = looked.as_ref().map(|found| (found.runner.clone(), found.id.clone()));
        if self.history.tally.as_ref().map(|tally| &tally.key) != key.as_ref() {
            // Its config folders, read for each new tally (`ConfigDirs` is no `Clone`).
            self.history.tally = looked.and_then(|found| Tally::start(&found, config::session_dirs()?));
        }
        let Some(tally) = &self.history.tally else { return };
        if let Some(usage) = tally.read.try_iter().last() {
            let (runner, id) = tally.key.clone();
            self.dispatch(Action::HistoryUsage { runner, id, usage }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The History section: one row a session, newest first: a dot (lit while it works), its title
    /// (else its repository) and how long ago. The rest is in its hover card, as Elsewhere's.
    pub(crate) fn render_history_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.model.history_rows();
        let empty = (rows.is_empty() && self.history.seen)
            .then(|| self.empty_section(Section::History, Some("No sessions yet"), &[], cx));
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

    /// Over History's look: each model's tokens, the context of each request as bars (a
    /// compaction a mark before the bar it came before), the context used, the skills called.
    pub(crate) fn history_usage_strip(&self, subject: &ottospace_core::talk::Subject) -> Option<gpui::Div> {
        let usage = self.model.history.open_usage()?;
        // The most bars: more requests fold into them, a bucket's most (`Usage::bars`).
        const BARS: usize = 120;
        const HIGH: f32 = 24.;
        let (bars, marks) = usage.bars(BARS);
        let mut row = div().w_full().flex().items_end().gap(gpui::px(1.)).h(gpui::px(HIGH));
        let cut = || div().w(gpui::px(2.)).h_full().bg(rgb(theme::SNEAK));
        let len = bars.len();
        for (at, bar) in bars.into_iter().enumerate() {
            row = row.children(marks.contains(&at).then(cut));
            let high = (bar * HIGH).max(1.);
            row = row.child(div().flex_1().max_w(gpui::px(10.)).h(gpui::px(high)).bg(rgb(theme::PRIMARY)).opacity(0.7));
        }
        row = row.children(marks.contains(&len).then(cut));
        let estimated = self.model.runner_of(subject).is_some_and(|runner| !runner.spec().disk.window);
        let text = |line: String| div().w_full().child(line);
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .children(usage.lines().into_iter().map(text))
                .child(row)
                .children(usage.context_line(estimated).map(text))
                .children(usage.skills_line().map(text))
                .child(mark(&self.marks, Mark::HistoryUsage)),
        )
    }

    /// History's look's tokens as the state gives them: numbers only, and where the strip was drawn.
    pub(crate) fn history_usage(&self) -> serde_json::Value {
        // Null once the look closes (the drawer folded): its tally stops.
        let looked = self.model.history_looked().is_some();
        let Some(usage) = self.model.history.open_usage().filter(|_| looked) else { return serde_json::Value::Null };
        let mut state = serde_json::json!(usage.state());
        state["rect"] = serde_json::json!(self.marks.borrow().get(&Mark::HistoryUsage).copied().map(rect));
        state
    }

    /// The section as the state gives it: no title, model or path, only each row's runner, when it
    /// was last active, whether it has a title, and where it was drawn (`row`).
    pub(crate) fn history_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let on = self.model.history.on;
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
