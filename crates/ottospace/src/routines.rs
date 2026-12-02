//! The Routines section in the shell (`routines` flag): `<home>/routines` read on a thread of its
//! own while the section is open (`ottospace-routines`), and its rows drawn. Read-only: nothing
//! here runs a routine or writes. What is listed, and in which order, is the core's.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb};
use ottospace_core::features::Feature;
use ottospace_core::routines::{Broken, Entry, Routine, Trigger};
use ottospace_core::tasks::State;
use ottospace_core::{Action, Origin, Section, projects, theme};

use crate::{Mark, Tooltip, Workspace, config, cut_text, mark, now_ms, rect, row_meta, sidebar_row};

/// What one read of the folder found.
pub struct Read {
    dir: PathBuf,
    listed: Vec<Routine>,
    broken: Vec<Broken>,
}

/// The reader thread, and when the folder was last asked for.
pub struct Reader {
    asks: Sender<PathBuf>,
    reads: Receiver<Read>,
    last: Option<u64>,
    open: bool,
    /// The folder the list is of: another one empties it.
    dir: Option<PathBuf>,
    /// Each row's routine as last drawn, by place (a file that did not read: none): a sneak
    /// label runs the routine it was drawn on, not whatever a read moved there since.
    pub(crate) drawn: std::cell::RefCell<Vec<Option<String>>>,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<PathBuf>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut dir) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    dir = newer;
                }
                let (listed, broken) = ottospace_routines::read(&dir, now_ms());
                if done.send(Read { dir, listed, broken }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { asks, reads, last: None, open: false, dir: None, drawn: Default::default() }
    }
}

impl Workspace {
    /// The folder to the core, and a read of it while the section is open: on its opening, then
    /// every 10 s (`projects::due`, the same rule).
    pub(crate) fn tick_routines(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let dir = config::routines_dir();
        let named = |dir: &PathBuf| dir.to_string_lossy().into_owned();
        if dir != self.routines.dir || dir.is_some() != self.model.routines.on() {
            let set = Action::SetRoutines { dir: dir.as_ref().map(named), listed: Vec::new(), broken: Vec::new() };
            self.dispatch(set, Origin::System, window, cx);
            (self.routines.last, self.routines.dir) = (None, dir.clone());
        }
        let open = self.model.sidebar == Some(Section::Routines);
        let opened = open && !self.routines.open;
        self.routines.open = open;
        let now = now_ms();
        if let Some(dir) = dir.clone().filter(|_| projects::due(open, opened, self.routines.last, now)) {
            self.routines.last = Some(now);
            let _ = self.routines.asks.send(dir);
        }
        let reads: Vec<Read> = self.routines.reads.try_iter().collect();
        // A read of a folder no longer named is dropped.
        for read in reads.into_iter().filter(|read| Some(&read.dir) == dir.as_ref()) {
            let set = Action::SetRoutines { dir: Some(named(&read.dir)), listed: read.listed, broken: read.broken };
            self.dispatch(set, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The Routines section: each routine's name and when it next fires (`bypass` if its file
    /// asks for it), or its run at work; a file that did not read first, in red, its reason on hover.
    /// A click shows its latest run; ▶ runs it now.
    pub(crate) fn render_routines_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let ordered = self.model.routines.ordered();
        let empty = ordered.is_empty().then(|| {
            let hint =
                "No routines yet: each .md file in ~/.ottospace/routines with a trigger: in its frontmatter is one.";
            div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(hint)
        });
        let mut children = Vec::new();
        let drawn = ordered.iter().map(|entry| match entry {
            Entry::Routine(routine) => Some(routine.name.clone()),
            Entry::Broken(_) => None,
        });
        *self.routines.drawn.borrow_mut() = drawn.collect();
        for (at, entry) in ordered.into_iter().enumerate() {
            let row = sidebar_row(("routine", at), self.model.list == Some(at));
            let (row, tip) = match entry {
                Entry::Broken(broken) => {
                    let name = div().flex_1().text_color(rgb(theme::ERROR)).child(cut_text(broken.file.clone()));
                    (row.child(name).child(row_meta("can't read")), broken.why.clone())
                }
                Entry::Routine(routine) => {
                    let bypass = routine
                        .bypasses()
                        .then(|| div().flex_none().text_xs().text_color(rgb(theme::SNEAK)).child("bypass"));
                    let row = row.child(cut_text(routine.name.clone()).flex_1()).children(bypass);
                    let meta = match self.model.routine_run_of(&routine.name).map(|run| run.state) {
                        Some(State::Running) => row_meta("running").text_color(rgb(theme::PRIMARY)),
                        Some(State::NeedsYou) => row_meta("needs you").text_color(rgb(theme::SNEAK)),
                        _ => row_meta(routine.when(now)),
                    };
                    let (open, run) = (routine.name.clone(), routine.name.clone());
                    let play = div()
                        .id(("routine-run", at))
                        .relative()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(rgb(theme::MUTED))
                        .hover(|s| s.bg(rgb(theme::BACKGROUND)).text_color(rgb(theme::TEXT)))
                        .child("▶")
                        .child(self.controls.mark(format!("routine-run:{at}")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let run = Action::RoutineRun { name: run.clone() };
                            this.dispatch(run, this.input, window, cx);
                        }));
                    let row = row.child(meta).child(play).on_click(cx.listener(move |this, _, window, cx| {
                        let open = Action::RoutineOpen { name: open.clone() };
                        this.dispatch(open, this.input, window, cx);
                    }));
                    (row, tip(routine))
                }
            };
            let row = row
                .child(mark(&self.marks, Mark::Routine(at)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))));
            children.push(row.into_any_element());
        }
        let list = div().id("routines").flex_1().flex().flex_col().gap_1().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(children);
        self.bars.tracked("routines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// The section as the state gives it: no name, file or model, only what each row is and
    /// where it was drawn (`row`).
    pub(crate) fn routines_bar(&self) -> serde_json::Value {
        let marks = self.marks.borrow();
        let row = |(at, row): (usize, ottospace_core::routines::Row)| {
            let mut row = serde_json::json!(row);
            row["row"] = serde_json::json!(marks.get(&Mark::Routine(at)).copied().map(rect));
            row
        };
        let on = self.on(Feature::Routines) && self.model.routines.on();
        let rows = self.model.routines.rows(|name| self.model.routine_run_of(name)).into_iter().enumerate();
        let rows: Vec<serde_json::Value> = rows.filter(|_| on).map(row).collect();
        serde_json::json!({ "on": on, "rows": rows })
    }
}

/// A routine's hover: its trigger, model, permission and file.
fn tip(routine: &Routine) -> String {
    let trigger = match &routine.trigger {
        Trigger::Cron { pattern } => format!("cron {pattern}"),
        Trigger::Event { watch: false, .. } => "event: not run by ottospace yet".into(),
        Trigger::Event { watch: true, .. } => "watch: not run by ottospace yet".into(),
    };
    let model = routine.model.as_deref().map(|model| format!("model {model}"));
    let mode = format!("permissions: {}", routine.permission.as_deref().unwrap_or("asks"));
    [Some(trigger), model, Some(mode), Some(routine.file.clone())].into_iter().flatten().collect::<Vec<_>>().join("\n")
}
