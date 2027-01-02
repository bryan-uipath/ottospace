//! The Routines section in the shell: `<home>/routines` read on a thread of its
//! own while the section is open or a routine is armed (`ottospace-routines`), its rows drawn,
//! and the armed routines kept in `<home>/routines.json`. Nothing here runs a routine: what is
//! listed, in which order, and what fires, is the core's.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, px};
use ottospace_core::chat_page::RowAct;
use ottospace_core::drafts::Status;
use ottospace_core::inline_input::InlineInput;
use ottospace_core::list::ListRow;
use ottospace_core::routine_board::{Note, Stage};
use ottospace_core::routines::{Armed, Broken, Entry, Kept, Level, Notes, Report, Routine, Trigger, Verdict};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::tasks::{Caller, Group, State, TaskId};
use ottospace_core::viewer::{RoutineTab, RoutineTabs};
use ottospace_core::{Action, Origin, Section, routines, theme};

use crate::look::rgb;
use crate::{Mark, Tooltip, Workspace, config, cut_text, mark, now_ms, rect, row_meta, sidebar_row, ui, well};

/// What one read of the folders found.
pub struct Read {
    dir: PathBuf,
    /// The repositories read: a read of others is dropped.
    repos: Vec<String>,
    listed: Vec<Routine>,
    broken: Vec<Broken>,
    /// The listed routines' notes (`notes_of`).
    notes: Vec<Notes>,
    /// `Reader::epoch` when asked.
    epoch: u64,
}

/// What a read is asked for: the routines folder, the listed repositories' paths, `epoch` when
/// asked, and the arms' hashes (`keep_armed`).
type Ask = (PathBuf, Vec<String>, u64, Vec<String>);

/// The reader thread, and when the folder was last asked for.
pub struct Reader {
    asks: Sender<Ask>,
    /// The arms' hashes last asked with: others are read for at once, so an armed text is kept
    /// before its file changes.
    hashes: Vec<String>,
    reads: Receiver<Read>,
    last: Option<u64>,
    open: bool,
    /// The folder the list is of: another one empties it.
    dir: Option<PathBuf>,
    /// `routines.json` was read and told to the core: once, at start.
    arms_told: bool,
    /// `routines.json` as ottospace last read or wrote it (None: no file). Another content is
    /// something else's write, never read: the arms in memory are the record.
    written: Option<Vec<u8>>,
    /// Found changed, to tell the core on the next tick.
    changed: bool,
    /// Each row's routine as last drawn, by place (a file that did not read: none): a sneak
    /// label runs the routine it was drawn on, not whatever a read moved there since.
    pub(crate) drawn: std::cell::RefCell<Vec<Option<String>>>,
    /// An agent named a routine not listed: the folder is read at the next tick, though nothing else asks.
    wanted: bool,
    /// Counts files trashed: a read asked before one is dropped, or the routine would be listed again.
    epoch: u64,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Ask>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            let mut texts = HashMap::new();
            while let Ok(mut ask) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    ask = newer;
                }
                let (dir, repos, epoch, hashes) = ask;
                let (listed, broken) = ottospace_routines::read(&dir, &repos, now_ms());
                let notes = notes_of(&listed);
                if let Some(kept) = config::armed_dir() {
                    keep_armed(&kept, &listed, &hashes, &mut texts);
                }
                if done.send(Read { dir, repos, listed, broken, notes, epoch }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let (written, changed) = (None, false);
        Self {
            asks,
            hashes: Vec::new(),
            reads,
            last: None,
            open: false,
            dir: None,
            arms_told: false,
            written,
            changed,
            drawn: Default::default(),
            wanted: false,
            epoch: 0,
        }
    }
}

impl Workspace {
    /// The folder to the core, and a read of it while the section is open or a routine is armed
    /// (`routines::read_due`).
    pub(crate) fn tick_routines(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        if !self.routines.arms_told {
            self.routines.arms_told = true;
            self.routines.written = config::routine_arms_bytes();
            let kept = self.routines.written.as_deref().map(Kept::read).unwrap_or_default();
            if kept != Kept::default() {
                self.dispatch(Action::SetRoutineArms { kept }, Origin::System, window, cx);
            }
        }
        let dir = config::routines_dir();
        let named = |dir: &PathBuf| dir.to_string_lossy().into_owned();
        if dir != self.routines.dir || dir.is_some() != self.model.routines.on() {
            let set = Action::SetRoutines { dir: dir.as_ref().map(named), listed: Vec::new(), broken: Vec::new() };
            self.dispatch(set, Origin::System, window, cx);
            (self.routines.last, self.routines.dir) = (None, dir.clone());
        }
        let shown = self.model.sidebar() == Some(Section::Routines);
        // A device following them reads them as the open section does.
        let open = shown || self.model.remote_routines_followed();
        let opened = open && !self.routines.open;
        self.routines.open = open;
        let now = now_ms();
        // An armed routine, or a routine's viewer open (its notes' header and dot), reads on a cadence.
        let viewing = self.model.viewers.values().any(|view| view.routine.is_some());
        let armed = !self.model.routines.arms.is_empty() || viewing;
        let hashes: Vec<String> = self.model.routines.arms.iter().map(|arm| arm.hash.clone()).collect();
        let wanted = std::mem::take(&mut self.routines.wanted);
        let due = wanted
            || hashes != self.routines.hashes
            || routines::read_due(open, opened, armed, self.routines.last, now);
        if let Some(dir) = dir.clone().filter(|_| due) {
            self.routines.last = Some(now);
            self.routines.hashes = hashes.clone();
            let repos = self.model.repos.iter().map(|repo| repo.path.clone()).collect();
            let _ = self.routines.asks.send((dir, repos, self.routines.epoch, hashes));
            // The arms file is checked on the Mac's own cadence only: a device's read writes nothing.
            if shown || armed {
                self.routines.changed |= self.routines.written_elsewhere();
            }
        }
        if std::mem::take(&mut self.routines.changed) {
            self.dispatch(Action::RoutineArmsChanged, Origin::System, window, cx);
        }
        let reads: Vec<Read> = self.routines.reads.try_iter().collect();
        // A read of a folder no longer named, or of repositories no longer listed, is dropped.
        let repos: Vec<String> = self.model.repos.iter().map(|repo| repo.path.clone()).collect();
        let epoch = self.routines.epoch;
        let fresh = |read: &Read| Some(&read.dir) == dir.as_ref() && read.repos == repos && read.epoch == epoch;
        let reads: Vec<Read> = reads.into_iter().filter(fresh).collect();
        for read in reads {
            let set = Action::SetRoutines { dir: Some(named(&read.dir)), listed: read.listed, broken: read.broken };
            self.dispatch(set, Origin::System, window, cx);
            if read.notes != self.model.routines.notes {
                self.dispatch(Action::SetRoutineNotes { notes: read.notes }, Origin::System, window, cx);
            }
            cx.notify();
        }
    }

    /// The Routines section, a heading over each group (each repository's, then global) that
    /// folds as a repository's name does: each routine's arm first, in a column of its own (the
    /// names line up), its name and when it next fires (`bypass` if its file asks for it), or its run at
    /// work; a file that did not read first, in red, its reason on hover, a click opens it. Its hover says its file.
    /// A click folds its last runs under it (`RUNS_SHOWN`), ⋯ on hover opens its menu (`row_menu`); ▶ runs it now.
    pub(crate) fn render_routines_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let ordered = self.model.routines.ordered();
        let empty = (ordered.is_empty() && self.model.routines.dir.is_some())
            .then(|| self.empty_add(0, "routines-empty:add".into(), "New routine", None, cx));
        let (mut children, mut rows) = (Vec::new(), Vec::new());
        let drawn = ordered.iter().map(|entry| match entry {
            Entry::Routine(routine) => Some(routine.name.clone()),
            Entry::Broken(_) => None,
        });
        *self.routines.drawn.borrow_mut() = drawn.collect();
        let home = config::user_home();
        let dir = self.model.routines.dir.clone().unwrap_or_default();
        // `at`: an entry's place among all (controls, marks, sneak's `drawn`); `listed`: its row's
        // among the list's rows, headings and unfolded rows.
        let mut listed = 0;
        // The routine whose menu is open, once: its ⋯ stays shown and its row's tooltip hidden.
        let menu_row = self.model.row_menu().map(|(menu, _)| menu.row.clone());
        let menu_of = match &menu_row {
            Some(MenuOf::Row(ListRow::Routine(name))) => Some(name.as_str()),
            _ => None,
        };
        // The arm's column: as wide on every row, so the names line up.
        let slot = || div().flex_none().w(px(16.)).flex().justify_center();
        for (at, entry) in ordered.iter().enumerate() {
            let folded = self.model.routines.is_folded(entry.repo());
            if at == 0 || ordered[at - 1].repo() != entry.repo() {
                children.extend(well(std::mem::take(&mut rows), 0.));
                let count = ordered.iter().filter(|e| e.repo() == entry.repo()).count();
                children.push(self.routine_heading(entry.repo(), count, listed, &dir, &home, cx));
                listed += 1;
            }
            if folded {
                continue;
            }
            let row = sidebar_row(("routine", at), self.model.list == Some(listed));
            listed += 1;
            let (row, tip, runs) = match *entry {
                Entry::Broken(broken) => {
                    let file = broken.file.rsplit('/').next().unwrap_or(&broken.file).to_string();
                    let name = div().flex_1().text_color(rgb(theme::ERROR)).child(cut_text(file));
                    // A click opens its file, to fix it (a folder's clash: nothing to open).
                    let path = broken.file.clone();
                    let opens = routines::opens(&path);
                    let open = cx.listener(move |this, _, window, cx| {
                        let path = path.clone();
                        let axis = ottospace_core::Axis::Right;
                        let open = Action::OpenFile {
                            path,
                            axis,
                            beside: None,
                            reuse: false,
                            at: None,
                            owner: None,
                            tab: false,
                        };
                        this.dispatch(open, this.input, window, cx);
                    });
                    (
                        row.child(slot())
                            .child(name)
                            .child(row_meta("can't read"))
                            .when(opens, |row| row.on_click(open)),
                        format!("{}\n{}", broken.why, short(&broken.file, &home)),
                        Vec::new(),
                    )
                }
                Entry::Routine(routine) => {
                    let bypass = routine
                        .bypasses()
                        .then(|| div().flex_none().text_xs().text_color(rgb(theme::WARNING)).child("bypass"));
                    let last = self.model.routine_last(&routine.name);
                    let state = last.map(|run| run.shown());
                    let armed = self.model.routines.armed(routine);
                    // Paused and armed: said first, also over its run's state.
                    let paused = self.model.routines.paused && armed == Armed::On;
                    let cron = matches!(routine.trigger, Trigger::Cron { .. });
                    // Ends in `…` once cut: its time long before the name, `changed` or `paused` only once the name
                    // is gone, so ▶ stays in the row.
                    let word = |text: String, color| cut_text(text).text_xs().text_color(rgb(color));
                    let when = |text, color| {
                        let mut when = word(text, color);
                        when.style().flex_shrink = Some(1_000_000.);
                        when
                    };
                    // ⧗ and a time: a usage limit holds or ended its last run; the words are on hover.
                    let held = |text: String, color| {
                        let icon = last.map(|run| self.run_icon(run));
                        div().min_w_0().flex().items_center().gap_1().children(icon).child(when(text, color))
                    };
                    // Its latest run at work or needing you: its icon (the word on hover), after `state_words`.
                    let meta = match state {
                        // Its usage limit stopped it: when it retries.
                        Some(State::Running) if let Some(at) = last.and_then(|run| run.retries()) => {
                            let text = if at <= now { "due".into() } else { ottospace_core::tasks::back(at, now) };
                            held(text, theme::WARNING)
                        }
                        Some(State::Running | State::NeedsYou) => {
                            div().min_w_0().flex().items_center().children(last.map(|run| self.run_icon(run)))
                        }
                        _ if paused => word("paused".into(), theme::MUTED),
                        // ◐ said in words: its next time would not fire.
                        _ if armed == Armed::Changed && cron => word("changed".into(), theme::WARNING),
                        _ if self.model.routines.missed(routine) => {
                            when(format!("missed · {}", routine.when(now)), theme::WARNING)
                        }
                        // Refused, and done since: never as if it passed. Muted: its next time, no retry.
                        _ if last.is_some_and(|run| run.limited.is_some()) => held(routine.when(now), theme::MUTED),
                        _ => when(routine.when(now), theme::MUTED),
                    };
                    // Before that icon: `paused`, then `running` (not in review, asleep or put away). In the row
                    // itself, so a narrow one cuts `running` before the name.
                    let paused_run = paused && matches!(state, Some(State::Running | State::NeedsYou));
                    let running =
                        state == Some(State::Running) && last.and_then(|run| run.group()) == Some(Group::Running);
                    let state_words = [
                        paused_run.then(|| word("paused".into(), theme::MUTED)),
                        running.then(|| when("running".into(), theme::RUNNING)),
                    ];
                    let state_words = state_words.into_iter().flatten();
                    let state_words = state_words.map(|w| w.group_hover("routine-row", |s| s.invisible()));
                    // ● fires by itself, ◐ its file changed since armed (fires nothing), ○ only by ▶.
                    let (glyph, color) = match armed {
                        Armed::On => ("●", theme::ARMED),
                        Armed::Changed => ("◐", theme::WARNING),
                        Armed::Off => ("○", theme::MUTED),
                    };
                    let name = routine.name.clone();
                    let arm = cron.then(|| {
                        slot()
                            .id(("routine-arm", at))
                            .relative()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(color))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)))
                            .child(glyph)
                            .child(self.controls.mark(format!("routine-arm:{at}")))
                            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(arm_said(armed, paused).into()))))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                // Only ○ arms: a changed file is disarmed first, never armed unread.
                                let arm = Action::RoutineArm { name: name.clone(), on: armed == Armed::Off };
                                this.dispatch(arm, this.input, window, cx);
                            }))
                    });
                    // No arm (an event trigger): its column, empty.
                    let arm = arm.map(IntoElement::into_any_element).unwrap_or_else(|| slot().into_any_element());
                    // Its runs' chevron, in a column of its own: blank with none.
                    let runs = self.model.routine_runs(&routine.name);
                    let shown = !runs.is_empty() && self.model.routines.runs_open(&routine.name);
                    let fold = (!runs.is_empty()).then(|| ui::fold_mark(shown).text_color(rgb(theme::MUTED)));
                    let fold = div().flex_none().w(px(10.)).flex().items_center().children(fold);
                    // A name asks for its own width, up to 56 points (`pr-tidy` beside `bypass`), then takes what is left.
                    let label = gpui::SharedString::from(routine.label().to_string());
                    let room = div().flex().max_w(px(56.)).pr(px(1.)).child(crate::Room(label.clone()));
                    let label = div().absolute().inset_0().truncate().child(label);
                    let mut label = div().relative().flex_grow().min_w_0().overflow_hidden().child(room).child(label);
                    label.style().flex_shrink = Some(1_000.);
                    let row = row.group("routine-row").child(arm).child(fold).child(label).children(bypass);
                    let (open, run, menu) = (routine.name.clone(), routine.name.clone(), routine.name.clone());
                    // ⋯ on hover (always while sneak labels, or its menu open): Open file, Delete routine….
                    let menu_open = menu_of == Some(routine.name.as_str());
                    let row_of = ListRow::Routine(menu);
                    let menu = MenuOf::Row(row_of.clone());
                    let dots = self.row_dots(("routine-menu", at), format!("routine-menu:{at}"), menu, cx);
                    // A run whose agent runs (or is resuming): ■ stops it. Else ▶ runs one now.
                    let at_work = self.model.routine_stoppable(&routine.name);
                    let (glyph, id, control) = match at_work {
                        true => ("■", "routine-stop", format!("routine-stop:{at}")),
                        false => ("▶", "routine-run", format!("routine-run:{at}")),
                    };
                    let play = div()
                        .id((id, at))
                        .relative()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(rgb(theme::MUTED))
                        .hover(|s| s.bg(rgb(theme::BACKGROUND)).text_color(rgb(theme::TEXT)))
                        .child(glyph)
                        .child(self.controls.mark(control))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let name = run.clone();
                            let act = if at_work { Action::RoutineStop { name } } else { Action::RoutineRun { name } };
                            this.dispatch(act, this.input, window, cx);
                        }));
                    // ▤ opens its last report: Markdown beside, HTML in the browser.
                    let has_report = self.model.routine_report(&routine.name).is_some();
                    let report = {
                        let name = routine.name.clone();
                        div()
                            .id(("routine-report", at))
                            .relative()
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(theme::MUTED))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)).text_color(rgb(theme::TEXT)))
                            .child("▤")
                            .when(!has_report, |b| b.invisible())
                            .when(has_report, |b| {
                                b.child(self.controls.mark(format!("routine-report:{at}"))).on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        let act = Action::RoutineReport { name: name.clone() };
                                        this.dispatch(act, this.input, window, cx);
                                    },
                                ))
                            })
                    };
                    // `notes` on hover, once a run kept some: its memory in the viewer.
                    let notes = self.model.routine_notes(&routine.name).map(|_| {
                        let name = routine.name.clone();
                        div()
                            .id(("routine-notes", at))
                            .relative()
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(theme::MUTED))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)).text_color(rgb(theme::TEXT)))
                            .child("notes")
                            .child(self.controls.mark(format!("routine-notes:{at}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Some(view) = view(&name, RoutineTab::Memory) {
                                    this.dispatch(view, this.input, window, cx);
                                }
                            }))
                    });
                    // Notes left for its next run: how many at rest (said on hover), in needs-you's colour while one
                    // waits for the user; `board` on hover opens them, in the place of `notes` (its next tab).
                    let count = |stage| self.model.routines.board_count(&routine.name, stage);
                    let (asked, queued) = (count(Stage::Asked), count(Stage::Queued));
                    let noted = asked + queued > 0;
                    let color = if asked > 0 { theme::NEEDS_YOU } else { theme::MUTED };
                    let left = noted.then(|| {
                        let count = div().flex_none().text_xs().text_color(rgb(color));
                        count.child((asked + queued).to_string()).group_hover("routine-row", |s| s.invisible())
                    });
                    let board = noted.then(|| {
                        let name = routine.name.clone();
                        div()
                            .id(("routine-board", at))
                            .relative()
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(color))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)))
                            .child("board")
                            .child(self.controls.mark(format!("routine-board:{at}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Some(view) = view(&name, RoutineTab::Board) {
                                    this.dispatch(view, this.input, window, cx);
                                }
                            }))
                    });
                    // `diff` on hover, once its file changed since armed: what changed, in a viewer.
                    let diff = (armed == Armed::Changed).then(|| {
                        let name = routine.name.clone();
                        div()
                            .id(("routine-diff", at))
                            .relative()
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(theme::SNEAK))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)))
                            .child("diff")
                            .child(self.controls.mark(format!("routine-diff:{at}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.dispatch(Action::RoutineDiff { name: name.clone() }, this.input, window, cx);
                            }))
                    });
                    // `diff`, `notes` and ⋯ float over the time on hover (the time hidden), taking no room, so
                    // every row's time lines up. Shown at rest while sneak labels or its menu is open.
                    let inline = self.model.sneak.is_some() || menu_open;
                    let hovered = crate::words::words("routine-row", inline)
                        .right(gpui::relative(1.))
                        .top_0()
                        .bottom_0()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .children(diff)
                        .children(board)
                        .children(notes.filter(|_| !noted))
                        .child(dots);
                    let meta = meta.group_hover("routine-row", |s| s.invisible());
                    // ▤ keeps its room when absent, so ▶ and the time line up.
                    let end = div()
                        .relative()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(hovered)
                        .child(report)
                        .child(play);
                    let row = row.children(left).children(state_words);
                    let row = row.child(meta).child(end).on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::RoutineRuns { name: open.clone() }, this.input, window, cx);
                    }));
                    let row = row
                        .child(self.controls.mark(format!("routine-row:{at}")))
                        .on_mouse_down(gpui::MouseButton::Right, Self::right_click_menu(row_of, cx));
                    let runs = if shown { self.routine_run_rows(&runs, &mut listed, now, cx) } else { Vec::new() };
                    let left = board_said(asked, queued);
                    let runner = self.model.routine_runner(routine);
                    (row, tip(routine, left, &runner, armed, paused, last, &home, now), runs)
                }
            };
            // No tooltip while its menu is open: it would cover the menu.
            let menu_open = matches!(entry, Entry::Routine(r) if menu_of == Some(r.name.as_str()));
            let row = row.child(mark(&self.marks, Mark::Routine(at))).when(!menu_open, |row| {
                row.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            });
            rows.push(row.into_any_element());
            rows.extend(runs);
        }
        children.extend(well(rows, 0.));
        let list = div().id("routines").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(children);
        self.bars.tracked("routines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// A routine's runs shown under its row, newest first, each a list row (`listed` counts them):
    /// its state's icon in the tasks' colours (`run_icon`), how long ago, its verdict's headline; its
    /// verdict on hover. A click opens it (`RoutineRunOpen`: its conversation, report, or row in Done).
    fn routine_run_rows(
        &self,
        runs: &[&ottospace_core::tasks::Task],
        listed: &mut usize,
        now: u64,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let slot = || div().flex_none().w(px(16.));
        runs.iter()
            .map(|run| {
                let (id, selected) = (run.id, self.model.list == Some(*listed));
                *listed += 1;
                let icon = self.run_icon(run);
                let when = run.created.map(|then| ottospace_core::tasks::age(then, now)).unwrap_or_default();
                // Its state and verdict in words, on hover: the agent's headline as plain text.
                let tip = run_said(run, now);
                // Its verdict's headline beside its age, the run in one line: `1d  CI green, 2 flaky`.
                let headline = run.verdict.as_ref().map(|v| v.headline.clone());
                let headline = run.limited.map(|limited| limited.said(now)).or(headline).unwrap_or_default();
                let control = format!("routine-runrow:{id}");
                // ⋯ on hover (always while sneak labels, or its menu open): Discuss.
                let row_of = ListRow::RoutineRun(id);
                let menu = MenuOf::Row(row_of.clone());
                let menu_open = self.model.row_menu_of() == Some(&menu);
                let dots = self.row_dots(("routine-runmenu", id as usize), format!("routine-runmenu:{id}"), menu, cx);
                let dots = crate::words::words("routine-runrow", self.model.sneak.is_some() || menu_open)
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .px_1()
                    .child(dots);
                sidebar_row(("routine-runrow", id as usize), selected)
                    .group("routine-runrow")
                    .child(slot())
                    .child(div().flex_none().w(px(16.)).flex().justify_center().child(icon))
                    .child(div().flex_none().min_w(px(28.)).text_color(rgb(theme::MUTED)).child(when))
                    .child(cut_text(headline).flex_1())
                    .child(self.controls.mark(control))
                    .child(dots)
                    .on_mouse_down(gpui::MouseButton::Right, Self::right_click_menu(row_of, cx))
                    // No tooltip while its menu is open: it would cover the menu.
                    .when(!menu_open, |row| {
                        row.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dispatch(Action::RoutineRunOpen { task: id }, this.input, window, cx);
                        // Its row in Done, revealed: scrolled into view, as ↵ would.
                        if this.model.sidebar() == Some(Section::Tasks) {
                            this.reveal_pending.set(true);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// A row's ⋯, `control` its mark: a click opens `menu`, and is no click on the row.
    pub(crate) fn row_dots(
        &self,
        id: (&'static str, usize),
        control: String,
        menu: MenuOf,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id(id)
            .relative()
            .flex_none()
            .px_1()
            .rounded_sm()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.bg(rgb(theme::BACKGROUND)).text_color(rgb(theme::TEXT)))
            .child("⋯")
            .child(self.controls.mark(control))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_row_menu(menu.clone(), false, window, cx);
            }))
    }

    /// A run's state as an icon in the tasks' colours: running the conversation's spinner (still
    /// under Reduce Motion); needing you by its verdict, immediate ⯃ red, critical ▲ amber, none
    /// valid ? amber; done ✓ green; else a muted dot.
    fn run_icon(&self, run: &ottospace_core::tasks::Task) -> gpui::AnyElement {
        let icon = |path: &'static str, color: theme::Token| {
            gpui::svg().path(path).flex_none().size(px(theme::ICON_SM)).text_color(rgb(color)).into_any_element()
        };
        // Put away (dismissed, snoozed, held): muted, as Tasks shows it, never loud again.
        if run.group().is_none() {
            return crate::home::dot(theme::MUTED).size(px(6.)).into_any_element();
        }
        if run.limited.is_some() {
            let asks = run.shown() == State::NeedsYou;
            return icon("icons/run-limited.svg", if asks { theme::NEEDS_YOU } else { theme::WARNING });
        }
        match (run.shown(), run.verdict.as_ref().map(|v| v.level)) {
            (State::Running, _) => {
                self.spinner_glyph(crate::dial::calm()).text_xs().text_color(rgb(theme::RUNNING)).into_any_element()
            }
            (State::NeedsYou, Some(Level::Immediate)) => icon("icons/run-immediate.svg", theme::ERROR),
            (State::NeedsYou, Some(Level::Critical)) => icon("icons/run-critical.svg", theme::NEEDS_YOU),
            (State::NeedsYou, Some(Level::Unassessed)) => icon("icons/run-unassessed.svg", theme::NEEDS_YOU),
            (State::Done, _) => icon("icons/run-done.svg", theme::DONE),
            _ => crate::home::dot(run.group().map_or(theme::MUTED, theme::task)).size(px(6.)).into_any_element(),
        }
    }

    /// A group's heading: a chevron, its repository's name (or Global) and how many; a click or ↵
    /// folds it. Its hover says its folders. `listed`: its place among the list's rows.
    fn routine_heading(
        &self,
        repo: Option<&str>,
        count: usize,
        listed: usize,
        dir: &str,
        home: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (name, tip) = match repo {
            None => ("Global".to_string(), short(dir, home)),
            Some(repo) => {
                let mine = format!("{dir}/{}", routines::repo_folder(repo));
                let name = ottospace_core::repos::name_of(repo);
                (name, format!("{}\n{}", short(&mine, home), short(&format!("{repo}/{}", routines::IN_REPO), home)))
            }
        };
        let control = format!("routine-group:{}", repo.unwrap_or_default());
        let open = !self.model.routines.is_folded(repo);
        let fold = Action::RoutineGroupFold { repo: repo.map(str::to_string) };
        self.group_heading(control, (open, listed), (name, count), Some(tip), fold, cx).into_any_element()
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
        let on = self.model.routines.on();
        let rows = self.model.routines.rows(|name| self.model.routine_run_of(name)).into_iter().enumerate();
        let rows: Vec<serde_json::Value> = rows.filter(|_| on).map(row).collect();
        serde_json::json!({ "on": on, "paused": on && self.model.routines.paused, "rows": rows })
    }

    /// The Routines header's Pause or Resume, as one button.
    pub(crate) fn routines_pause_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, tip) = match self.model.routines.paused {
            true => (
                "Resume",
                "Resume routines: times passed while paused are not made up; runs waiting on a usage limit retry",
            ),
            false => ("Pause", "Pause all routines: none fires; runs at work go on"),
        };
        crate::ui::button(
            "bar-pause",
            crate::ui::Button::Ghost(crate::ui::Face::Label(label.into())),
            crate::ui::State::Rest,
        )
        .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
        .child(self.controls.mark("bar:pause"))
        .on_click(cx.listener(|this, _, window, cx| this.routines_pause(window, cx)))
    }

    /// Pause, or resume, as the model is now: the header's button, its sneak label, the command.
    pub(crate) fn routines_pause(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let pause = Action::RoutinesPause { on: !self.model.routines.paused, now: now_ms() };
        self.dispatch(pause, self.input, window, cx);
    }

    /// The Routines rail cell's mark while all are paused: ⏸ at the icon's corner.
    pub(crate) fn routines_rail_mark(&self) -> Option<gpui::Div> {
        let mark = div().absolute().bottom(px(6.)).right(px(8.)).text_xs().text_color(rgb(theme::WARNING)).child("⏸");
        self.model.routines.paused.then_some(mark)
    }
}

impl Reader {
    /// The folder read at the next tick, while the section is open: a file just trashed goes from the list.
    pub(crate) fn read_now(&mut self) {
        (self.last, self.epoch) = (None, self.epoch + 1);
    }

    /// `routines.json` is not as ottospace last read or wrote it, noted as it is now: told once,
    /// written back once.
    fn written_elsewhere(&mut self) -> bool {
        let now = config::routine_arms_bytes();
        let elsewhere = self.arms_told && now != self.written;
        if elsewhere {
            self.written = now;
        }
        elsewhere
    }

    /// Writes `kept`, first noting a file something else wrote since (`changed`).
    pub(crate) fn save(&mut self, kept: &Kept) -> std::io::Result<()> {
        self.changed |= self.written_elsewhere();
        self.written = config::save_routine_arms(kept)?;
        Ok(())
    }

    /// At quit: a file something else wrote since is written back, or the next start would read it.
    pub(crate) fn quit(&mut self, kept: &Kept) {
        if self.written_elsewhere() && config::save_routine_arms(kept).is_ok() {
            crate::event_log::event("routine_arms_written_back", serde_json::json!({}));
        }
    }
}

/// The copy in `dir` of the text armed as `hash`. None: no copy, or one something else wrote.
pub(crate) fn armed_copy(dir: &std::path::Path, hash: &str) -> Option<PathBuf> {
    let copy = dir.join(format!("{hash}.md"));
    let text = String::from_utf8(crate::collect::read_plain(&copy, ottospace_routines::MAX_FILE_BYTES)?).ok()?;
    (ottospace_routines::hash(&text) == hash).then_some(copy)
}

/// Keeps in `dir` a copy of each armed text (`hashes`), and removes the copies of those armed no
/// more: what a changed routine's diff is from. `texts`: the listed files' texts by hash, this
/// read's and the last's, as one may change between the read it was armed from and this one.
fn keep_armed(dir: &std::path::Path, listed: &[Routine], hashes: &[String], texts: &mut HashMap<String, String>) {
    let mut now = HashMap::new();
    for routine in listed {
        let read = || {
            let bytes = crate::collect::read_plain(routine.file.as_ref(), ottospace_routines::MAX_FILE_BYTES)?;
            // Changed since it was listed: not the text of that hash.
            String::from_utf8(bytes).ok().filter(|text| ottospace_routines::hash(text) == routine.hash)
        };
        if let Some(text) = texts.get(&routine.hash).cloned().or_else(read) {
            now.insert(routine.hash.clone(), text);
        }
    }
    for hash in hashes.iter().filter(|hash| armed_copy(dir, hash).is_none()) {
        if let Some(text) = now.get(hash).or_else(|| texts.get(hash)) {
            let _ = config::write_private(dir, &format!("{hash}.md"), text.as_bytes());
        }
    }
    *texts = now;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Only its own copies, never another file someone put there.
        let hash = name.strip_suffix(".md").filter(|hash| hash.len() == 64 && ottospace_core::review::commit_id(hash));
        if hash.is_some_and(|hash| !hashes.iter().any(|kept| kept == hash)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Each listed routine's notes (`config::memory_file`): its folder itself and its `notes.md` a
/// plain file, neither a link; when it changed and its size.
fn notes_of(listed: &[Routine]) -> Vec<Notes> {
    let plain = |path: &std::path::Path| std::fs::symlink_metadata(path).ok().filter(|meta| !meta.is_symlink());
    let read = |routine: &Routine| {
        let name = routines::qualified(routine);
        let file = config::memory_file(&name)?;
        plain(file.parent()?).filter(std::fs::Metadata::is_dir)?;
        let meta = plain(&file).filter(std::fs::Metadata::is_file)?;
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
        Some(Notes { name, modified, bytes: meta.len() })
    };
    listed.iter().filter_map(read).collect()
}

/// What a routine run writes, in its folder (`config::run_dir`): its verdict, and its report as HTML
/// or markdown, each with the variable ottobot names it by.
const RUN_FILES: [(&str, &str); 3] =
    [("OTTO_VERDICT", "verdict.json"), ("OTTO_REPORT", "report.html"), ("OTTO_REPORT_MD", "report.md")];

impl Workspace {
    /// The variables task `id`'s agent gets if it is a routine's run: `RUN_FILES` in its folder,
    /// made if missing (0700). A new session (`fresh`) first removes what an earlier start left,
    /// so the verdict read at its turn's end is its own. None: no run, or no folder.
    pub(crate) fn run_vars(&self, id: Option<TaskId>, fresh: bool) -> Vec<(&'static str, String)> {
        use std::os::unix::fs::DirBuilderExt;
        use std::os::unix::fs::PermissionsExt;
        let run = id.and_then(|id| self.model.tasks.get(id)).filter(|task| task.routine.is_some());
        // Its folder itself, never a link to another one (whose files a fresh start would remove).
        let made = |dir: &std::path::Path| {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_ok() && plain_dir(dir)
        };
        let dir = run.and_then(config::run_dir).filter(|dir| made(dir));
        let files = dir.iter().flat_map(|dir| RUN_FILES.iter().map(|(var, file)| (*var, dir.join(file))));
        let mut vars: Vec<_> = files
            .map(|(var, path)| {
                if fresh {
                    let _ = std::fs::remove_file(&path);
                }
                (var, path.to_string_lossy().into_owned())
            })
            .collect();
        // Its notes, kept between runs (never removed), apart from the run's files: its folder made
        // and kept 0700 (one made before keeps its mode otherwise), itself, not a link.
        let memory = run.and_then(|task| task.routine.as_deref()).and_then(config::memory_file);
        let kept = memory.as_ref().and_then(|file| file.parent()).is_some_and(|folder| {
            made(folder) && std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).is_ok()
        });
        // Its notes a plain file or none yet: never written through a link to another.
        let plain = |file: &PathBuf| std::fs::symlink_metadata(file).map_or(true, |meta| meta.is_file());
        if let Some(file) = memory.filter(|file| kept && plain(file)) {
            vars.push(("OTTO_MEMORY", file.to_string_lossy().into_owned()));
        }
        vars
    }
}

/// Run `task`'s verdict file's text, then the file removed: each turn's end reads its own, never
/// an earlier turn's. At most `MAX_VERDICT` bytes, a plain file, never through a link. None: no
/// file, or not one to read.
pub(crate) fn read_verdict(task: &ottospace_core::tasks::Task) -> Option<String> {
    let dir = config::run_dir(task).filter(|dir| plain_dir(dir))?;
    let path = dir.join(RUN_FILES[0].1);
    let bytes = crate::collect::read_plain(&path, routines::MAX_VERDICT as u64);
    let _ = std::fs::remove_file(&path);
    String::from_utf8(bytes?).ok()
}

/// The report run `task` wrote, HTML first: a plain file with something in it, never a link.
pub(crate) fn report_found(task: &ottospace_core::tasks::Task) -> Option<Report> {
    [Report::Html, Report::Markdown].into_iter().find(|report| report_path(task, *report).is_some())
}

/// Where run `task`'s `report` is, checked as `read_verdict` reads. None: not there, or not plain.
pub(crate) fn report_path(task: &ottospace_core::tasks::Task, report: Report) -> Option<PathBuf> {
    let dir = config::run_dir(task).filter(|dir| plain_dir(dir))?;
    let file = match report {
        Report::Html => RUN_FILES[1].1,
        Report::Markdown => RUN_FILES[2].1,
    };
    let path = dir.join(file);
    let plain = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() > 0);
    plain.then_some(path)
}

/// `dir` and the `runs` folder above it are folders themselves, not links.
fn plain_dir(dir: &std::path::Path) -> bool {
    let real = |path: &std::path::Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
    real(dir) && dir.parent().is_some_and(real)
}

/// `path` with the home folder as `~`, only at a `/`: home `/Users/ann` does not shorten `/Users/anna`.
pub(crate) fn short(path: &str, home: &str) -> String {
    match path.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    }
}

/// What a cron routine's ○, ● or ◐ means and what a click on it does: its hover.
fn arm_said(armed: Armed, paused: bool) -> &'static str {
    match armed {
        Armed::On if paused => "Armed, but paused. Click to disarm",
        Armed::On => "Armed: fires by itself. Click to disarm",
        Armed::Changed => "Changed, so not armed. Click, then ○ to arm again",
        Armed::Off => "Not armed: runs only by ▶. Click to arm",
    }
}

/// A routine's hover: whether it fires by itself, its trigger, model, who runs it (`runs`),
/// permission and file.
fn tip(
    routine: &Routine,
    left: Option<String>,
    runs: &str,
    armed: Armed,
    paused: bool,
    last: Option<&ottospace_core::tasks::Task>,
    home: &str,
    now: u64,
) -> String {
    let trigger = match &routine.trigger {
        Trigger::Cron { pattern } => format!("cron {pattern}"),
        Trigger::Event { watch: false, .. } => "event: not run by Taloplex yet".into(),
        Trigger::Event { watch: true, .. } => "watch: not run by Taloplex yet".into(),
    };
    let model = routine.model.as_deref().map(|model| format!("model {model}"));
    let mode = match routine.bypasses() {
        true => "permissions: asks nothing while armed and unchanged (bypassPermissions), else asks".to_string(),
        false => format!("permissions: {}", routine.permission.as_deref().unwrap_or("asks")),
    };
    let armed = matches!(routine.trigger, Trigger::Cron { .. }).then_some(match armed {
        Armed::On if paused => "armed, but all are paused: fires nothing until Resume; ● disarms",
        Armed::On => "armed: fires by itself while Taloplex runs; ● disarms",
        Armed::Changed => "changed since armed, see its diff: fires nothing; ◐ disarms, then ○ arms it as it is now",
        Armed::Off => "runs only by ▶; ○ arms it to fire by itself",
    });
    let armed = armed.map(String::from);
    // Its last run's state at work, else its verdict, the agent's words as plain text.
    let last = last.map(|run| format!("last run: {}", run_said(run, now)));
    [left, last, armed, Some(trigger), model, Some(runs.to_string()), Some(mode), Some(short(&routine.file, home))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}

/// A routine's open notes in words, its hover's: `2 notes for its next run, 1 waiting for you`.
fn board_said(asked: usize, queued: usize) -> Option<String> {
    let all = asked + queued;
    let waits = if asked > 0 { format!(", {asked} waiting for you") } else { String::new() };
    (all > 0).then(|| format!("{all} note{} for its next run{waits}", if all == 1 { "" } else { "s" }))
}

/// A run in words, its hover's: at work or needing you said first, then its verdict, if it has one
/// (a reply to a run with a verdict runs again, its verdict kept). e.g. `running · critical · CI red`.
fn run_said(run: &ottospace_core::tasks::Task, now: u64) -> String {
    if let Some(limited) = run.limited {
        let asks = if run.shown() == State::NeedsYou { "needs you · " } else { "" };
        return format!("{asks}{}", limited.said(now));
    }
    let state = match run.shown() {
        State::Running => Some("running"),
        State::NeedsYou if run.verdict.is_none() => Some("needs you"),
        State::Done if run.verdict.is_none() => Some("done"),
        _ => None,
    };
    let state =
        state.map(str::to_string).or_else(|| run.verdict.is_none().then(|| format!("{:?}", run.state).to_lowercase()));
    [state, run.verdict.as_ref().map(said)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// A verdict in words: its level, and its headline if it has one.
fn said(v: &Verdict) -> String {
    match v.headline.is_empty() {
        true => v.level.name().to_string(),
        false => format!("{} · {}", v.level.name(), v.headline),
    }
}

impl Workspace {
    /// A routine's viewer: its File, Memory and Board tabs over the tab on show, the notes' when they
    /// changed and which run wrote them, or why there are none yet.
    pub(crate) fn routine_viewer(
        &self,
        id: ottospace_core::PaneId,
        tabs: &RoutineTabs,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let unseen = tabs.tab != RoutineTab::Memory && self.model.routine_notes_unseen(&tabs.name);
        let count = |stage| self.model.routines.board_count(&tabs.name, stage);
        let (asked, queued) = (count(Stage::Asked), count(Stage::Queued));
        let tab = |tab: RoutineTab| {
            let on = tabs.tab == tab;
            let dot = (tab == RoutineTab::Memory && unseen)
                .then(|| div().size(px(5.)).rounded_full().bg(rgb(theme::PRIMARY)));
            // The board's open notes, counted: one waiting for the user in needs-you's colour.
            let open = (tab == RoutineTab::Board && asked + queued > 0).then(|| {
                let color = if asked > 0 { theme::NEEDS_YOU } else { theme::MUTED };
                div().text_color(rgb(color)).child((asked + queued).to_string())
            });
            div()
                .id((tab.name(), id))
                .relative()
                .flex()
                .items_center()
                .gap_1()
                .px_3()
                .pb(px(5.))
                .pt(px(4.))
                .border_b_2()
                .border_color(rgb(if on { theme::PRIMARY } else { theme::RAISED }))
                .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
                .when(!on, |t| t.cursor_pointer().hover(|s| s.text_color(rgb(theme::TEXT))))
                .child(tab.label())
                .children(dot)
                .children(open)
                .child(self.controls.mark(format!("viewer-tab:{id}:{}", tab.name())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let tab = Action::ViewerTab { pane: Some(id), tab: Some(tab) };
                    this.dispatch(tab, this.input, window, cx);
                }))
        };
        let strip = div()
            .flex_none()
            .flex()
            .items_end()
            .px_2()
            .bg(rgb(theme::RAISED))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .children(RoutineTab::ALL.map(tab))
            .child(div().flex_1())
            .child(div().pb(px(6.)).px_2().text_color(rgb(theme::MUTED)).child("⇥ switches"));
        let notes = self.model.routine_notes(&tabs.name);
        let missing = self.model.viewer(id).is_some_and(|view| view.read == ottospace_core::viewer::Read::Missing);
        let body = match (tabs.tab, notes) {
            (RoutineTab::Board, _) => self.board_body(id, &tabs.name, cx),
            (RoutineTab::Memory, None) => self.notes_none(tabs),
            (RoutineTab::Memory, Some(_)) if missing => self.notes_none(tabs),
            (RoutineTab::Memory, Some(notes)) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.notes_head(&tabs.name, notes, cx))
                .child(div().flex_1().min_h_0().child(self.viewer_body(id, tabs.path(), cx)))
                .into_any_element(),
            (RoutineTab::File, _) => self.viewer_body(id, tabs.path(), cx),
        };
        div().size_full().flex().flex_col().child(strip).child(div().flex_1().min_h_0().child(body)).into_any_element()
    }

    /// Over a routine's notes: when they changed, by which run (a click opens it), their size.
    fn notes_head(&self, name: &str, notes: &Notes, cx: &mut Context<Self>) -> gpui::AnyElement {
        let age = ottospace_core::tasks::age(notes.modified, now_ms());
        let writer = self.model.routine_notes_writer(name);
        let by = writer.map(|_| "by");
        let writer = writer.map(|task| self.run_link("notes-writer", 0, task, cx));
        let size = format!("{:.1} KB of {} KB", notes.bytes as f64 / 1024., routines::NOTES_MOST >> 10);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .mx_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(format!("Updated {age}"))
            .children(by)
            .children(writer)
            .child(div().ml_2().px_1().rounded_md().border_1().border_color(rgb(theme::BORDER)).child(size))
            .child(div().flex_1())
            .child("read-only · written by its runs")
            .into_any_element()
    }

    /// `run #6`, a link that opens it, labelled `<of>:<task>`; one with nothing to open, its words alone.
    /// `at`: which of the pane's links it is.
    fn run_link(&self, of: &'static str, at: u64, task: TaskId, cx: &mut Context<Self>) -> gpui::AnyElement {
        let link = div().id((of, at)).relative().flex_none().child(format!("run #{task}"));
        if !self.model.routine_run_opens(task) {
            return link.into_any_element();
        }
        link.cursor_pointer()
            .text_color(rgb(theme::PRIMARY))
            .hover(|s| s.underline())
            .child(self.controls.mark(format!("{of}:{task}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::RoutineRunOpen { task }, this.input, window, cx);
            }))
            .into_any_element()
    }

    /// A routine's Board tab: the notes left for its next run, those waiting for the user's word first,
    /// then what its runs did about the last ones.
    fn board_body(&self, id: ottospace_core::PaneId, name: &str, cx: &mut Context<Self>) -> gpui::AnyElement {
        let notes = self.model.routines.board_of(name);
        let body = if notes.is_empty() {
            let said = "Write one above, or ask a task's agent to leave one.";
            let title = div().text_base().text_color(rgb(theme::TEXT)).child("No notes for its next run");
            let said = div().text_sm().max_w(px(380.)).text_center().child(said);
            let none = div().size_full().flex().flex_col().items_center().justify_center().gap_2().px_6();
            none.text_color(rgb(theme::MUTED)).child(title).child(said).into_any_element()
        } else {
            let clear = self.board_clear(id, &notes, cx);
            let now = now_ms();
            // One filled button a pane: the first note's that waits (they come first).
            let cards = notes.into_iter().enumerate().map(|(at, n)| self.board_card(n, at == 0, now, cx));
            let cards: Vec<_> = cards.collect();
            let list = div().id(("routine-board-list", id)).size_full().overflow_y_scroll().p_3();
            let list = list.when_some(self.board_scroll(id, cx), |list, handle| list.track_scroll(&handle));
            list.child(div().flex().flex_col().gap_2().child(clear).children(cards)).into_any_element()
        };
        let body = div().flex_1().min_h_0().child(body);
        div().size_full().flex().flex_col().child(self.board_write(id, cx)).child(body).into_any_element()
    }

    /// A press in the pane whose board a note is typed on: the note stays, e.g. on another's Delete.
    pub(crate) fn board_press(&self, at: gpui::Point<gpui::Pixels>) -> bool {
        let Some(InlineInput::Board { pane, .. }) = self.model.inline_input else { return false };
        self.controls.bounds(&format!("pane:{pane}")).is_some_and(|b| b.contains(&at))
    }

    /// The user's own note for the next run, over the others: its field, or where a click starts it.
    fn board_write(&self, id: ottospace_core::PaneId, cx: &mut Context<Self>) -> gpui::AnyElement {
        const SAYS: &str = "Leave a note for its next run";
        let typed = matches!(&self.model.inline_input, Some(InlineInput::Board { pane, .. }) if *pane == id);
        let line =
            div().id(("board-write", id)).flex().px_2().py_1().rounded(px(theme::RADIUS_SM)).border_1().text_sm();
        let line = match typed {
            true => line.border_color(rgb(theme::MARK)).child(self.render_field(SAYS, cx)),
            false => line
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::MUTED))
                .cursor(gpui::CursorStyle::IBeam)
                .hover(|line| line.border_color(rgb(theme::MUTED)))
                .child(SAYS)
                .child(self.controls.mark(format!("board-write:{id}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::RoutineNoteWrite { pane: id }, this.input, window, cx);
                })),
        };
        div().flex_none().px_3().pt_3().child(line).into_any_element()
    }

    /// What clears the board: its handled notes at once, or all of them, asked first: not over words
    /// typed here, which the question would end.
    fn board_clear(&self, id: ottospace_core::PaneId, notes: &[&Note], cx: &mut Context<Self>) -> gpui::Div {
        let typed = matches!(&self.model.inline_input, Some(InlineInput::Board { pane, text, .. }) if *pane == id && !text.text().is_empty());
        let handled = notes.iter().filter(|note| note.stage == Stage::Handled).count();
        let clear = |all: bool, on: bool, tip: &'static str, cx: &mut Context<Self>| {
            let (what, label) = if all { ("all", "Delete all…") } else { ("handled", "Delete handled") };
            let state = if on { ui::State::Rest } else { ui::State::Disabled };
            ui::button((what, id), ui::Button::Danger(label.into()), state)
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
                .when(on, |button| {
                    button.child(self.controls.mark(format!("board-clear:{id}:{what}"))).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.dispatch(Action::RoutineNotesClear { pane: id, all }, this.input, window, cx);
                        },
                    ))
                })
        };
        let some = (handled > 0).then(|| clear(false, true, "Deletes the notes a run handled, at once", cx));
        let tip = if typed { "Leave your note, or Esc, first" } else { "Deletes every note, asking first" };
        let all = (handled < notes.len()).then(|| clear(true, !typed, tip, cx));
        div().flex().justify_end().gap_2().children(some).children(all)
    }

    /// One note on a routine's board: where it stands, its words as plain text, who left it, and what
    /// the user may do with it.
    fn board_card(&self, note: &Note, first: bool, now: u64, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (stands, color) = match note.stage {
            Stage::Asked => (Status::Pending.said(), theme::NEEDS_YOU),
            Stage::Queued => ("For its next run", theme::MUTED),
            Stage::Handled => (if note.run.is_some() { "Handled by" } else { "Handled" }, theme::DONE),
        };
        let run = note.run.map(|run| self.run_link("note-run", note.id, run, cx));
        let age = ottospace_core::tasks::age(note.at, now);
        let from = match note.users() {
            true => format!("You · {age}"),
            false => format!("task {} · {} · {age}", note.from, note.name),
        };
        let head = div()
            .flex()
            .gap_1()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_none().text_color(rgb(color)).child(stands))
            .children(run)
            .child(div().flex_none().w_1())
            .child(div().min_w_0().truncate().child(from));
        let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let act = |act: &'static str, kind: crate::ui::Button, keep: bool, cx: &mut Context<Self>| {
            let note = note.id;
            ui::button((act, note), kind, ui::State::Rest)
                .child(self.controls.mark(format!("routine-note:{note}:{act}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::RoutineNoteAnswer { note, keep }, this.input, window, cx);
                }))
        };
        let acts = div().flex().gap_2().pt_1();
        let acts = match note.stage {
            Stage::Asked => {
                let leave = if first { ui::Button::Primary } else { ui::Button::Secondary };
                let drop = ui::Button::Secondary(RowAct::Drop.label().into());
                acts.child(act("leave", leave(RowAct::Leave.label().into()), true, cx))
                    .child(act("drop", drop, false, cx))
            }
            _ => acts.child(act("drop", ui::Button::Danger("Delete".into()), false, cx)),
        };
        // An agent's words: quoted, as its card in the conversation has them.
        let why = (note.stage == Stage::Asked).then(|| format!("Why: “{}”", note.why));
        let advice = (note.stage == Stage::Asked).then(|| ottospace_core::routine_board::ADVICE.to_string());
        let clean = ottospace_core::transcript::clean;
        let words = div().text_sm().child(clean(&note.text));
        let words = if note.stage == Stage::Handled { words.text_color(rgb(theme::MUTED)) } else { words };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::RAISED))
            .child(head)
            .child(words)
            .children(why.into_iter().chain(advice).map(muted))
            .children((!note.did.is_empty()).then(|| div().text_sm().child(format!("→ “{}”", note.did))))
            .child(acts)
            .into_any_element()
    }

    /// `routine_note`: a task's agent leaves a note for a routine, waiting for the user's word: the reply.
    pub(crate) fn serve_routine_note(
        &mut self,
        routine: String,
        text: String,
        why: String,
        pass: Option<&crate::pass::Pass>,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> String {
        let Caller::Task(from) = self.caller(pass) else {
            return crate::control::error("routine_note requires a live task pass: the user answers it there");
        };
        if let Err(why) = self.model.board_refusal(from, &routine, &text, &why) {
            // Its folder may not have been read since the start: it is, for the try the refusal asks for.
            self.routines.wanted = true;
            return crate::control::error(&why);
        }
        let leave = Action::RoutineNoteLeave { from, routine, text, why, at: now_ms() };
        self.dispatch(leave, Origin::Socket, window, cx);
        let note = self.model.routines.board.last().map(|note| note.id);
        serde_json::json!({ "ok": true, "status": "asked", "note": note }).to_string()
    }

    /// `routine_note_done`: a routine's run handled a note it was given: the reply.
    pub(crate) fn serve_routine_note_done(
        &mut self,
        note: u64,
        did: String,
        pass: Option<&crate::pass::Pass>,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> String {
        let Caller::Task(by) = self.caller(pass) else {
            return crate::control::error("routine_note_done requires a routine's run's pass");
        };
        if let Err(why) = self.model.board_done_refusal(by, note, &did) {
            return crate::control::error(&why);
        }
        self.dispatch(Action::RoutineNoteDone { by, note, did }, Origin::Socket, window, cx);
        serde_json::json!({ "ok": true }).to_string()
    }

    /// A routine's Memory tab before any run wrote notes: what they are, and where they will be.
    fn notes_none(&self, tabs: &RoutineTabs) -> gpui::AnyElement {
        let said = format!(
            "Each run reads $OTTO_MEMORY first and rewrites it at the end. The first run of {} writes them.",
            tabs.name
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .text_color(rgb(theme::MUTED))
            .child(div().text_base().text_color(rgb(theme::TEXT)).child("No notes yet"))
            .child(div().text_sm().max_w(px(380.)).text_center().child(said))
            .child(div().text_xs().child(tabs.notes.clone()))
            .into_any_element()
    }
}

/// A task to talk about routine run `task`: its notes' path, if last read a plain file (`notes_of`),
/// and each report found on disk.
pub(crate) fn discuss(model: &ottospace_core::Model, task: TaskId) -> Option<Action> {
    let notes = model.tasks.get(task)?.routine.as_deref().and_then(|name| model.routine_notes(name));
    let notes =
        notes.and_then(|notes| config::memory_file(&notes.name)).map(|file| file.to_string_lossy().into_owned());
    let found = |run: &ottospace_core::tasks::Task| {
        let path = report_path(run, report_found(run)?)?;
        Some((run.id, path.to_string_lossy().into_owned()))
    };
    let reports = model.routine_discussed(task).into_iter().filter_map(found).collect();
    Some(Action::RoutineDiscuss { task, notes, reports })
}

/// The routine `name` in its viewer beside, on `tab`.
pub(crate) fn view(name: &str, tab: RoutineTab) -> Option<Action> {
    let notes = config::memory_file(name)?.to_string_lossy().into_owned();
    Some(Action::RoutineView { name: name.to_string(), notes, tab })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_armed_text_is_kept_though_its_file_changed_before_the_next_read_and_goes_once_disarmed() {
        let root = std::env::temp_dir().join(format!("ottospace-armed-{}", std::process::id()));
        struct Gone<'a>(&'a std::path::Path);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(self.0);
            }
        }
        let _gone = Gone(&root);
        let (dir, kept) = (root.join("routines"), root.join("kept"));
        std::fs::create_dir_all(&dir).expect("a folder");
        let write = |body: &str| {
            let text = format!("---\nname: ci\ntrigger:\n  cron: \"0 7 * * *\"\n---\n\n{body}\n");
            std::fs::write(dir.join("ci.md"), &text).expect("a routine");
            text
        };
        let list = || ottospace_routines::read(&dir, &[], 0).0;
        let mut texts = HashMap::new();
        let armed = write("As armed.");
        let hash = ottospace_routines::hash(&armed);
        keep_armed(&kept, &list(), &[], &mut texts);
        assert_eq!(armed_copy(&kept, &hash), None, "armed by no one");
        // Armed as that read listed it, then edited before the next.
        write("Edited.");
        keep_armed(&kept, &list(), std::slice::from_ref(&hash), &mut texts);
        let copy = armed_copy(&kept, &hash).expect("its copy");
        assert_eq!(std::fs::read_to_string(copy).expect("its text"), armed);
        std::fs::write(kept.join("mine.md"), "kept").expect("another file");
        keep_armed(&kept, &list(), &[], &mut texts);
        assert_eq!(armed_copy(&kept, &hash), None, "disarmed");
        assert!(kept.join("mine.md").exists(), "not its own: left");
    }
}
