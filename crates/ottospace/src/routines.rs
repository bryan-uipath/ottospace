//! The Routines section in the shell (`routines` flag): `<home>/routines` read on a thread of its
//! own while the section is open or a routine is armed (`ottospace-routines`), its rows drawn,
//! and the armed routines kept in `<home>/routines.json`. Nothing here runs a routine: what is
//! listed, in which order, and what fires, is the core's.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use gpui::{AnyView, Context, IntoElement, ParentElement, Styled, div, prelude::*, px, rgb};
use ottospace_core::features::Feature;
use ottospace_core::routines::{Armed, Broken, Entry, Group, Kept, Level, Report, Routine, Trigger, Verdict};
use ottospace_core::tasks::{State, TaskId};
use ottospace_core::{Action, Origin, Section, routines, theme};

use crate::{Mark, Tooltip, Workspace, config, cut_text, mark, now_ms, rect, row_meta, sidebar_row, ui, well};

/// What one read of the folders found.
pub struct Read {
    dir: PathBuf,
    /// The repositories read: a read of others is dropped.
    repos: Vec<String>,
    listed: Vec<Routine>,
    broken: Vec<Broken>,
}

/// The reader thread, and when the folder was last asked for.
pub struct Reader {
    /// The routines folder and the listed repositories' paths.
    asks: Sender<(PathBuf, Vec<String>)>,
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
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<(PathBuf, Vec<String>)>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut ask) = inbox.recv() {
                // Only the latest ask: a slow folder is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    ask = newer;
                }
                let (dir, repos) = ask;
                let (listed, broken) = ottospace_routines::read(&dir, &repos, now_ms());
                if done.send(Read { dir, repos, listed, broken }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        let (written, changed) = (None, false);
        Self {
            asks,
            reads,
            last: None,
            open: false,
            dir: None,
            arms_told: false,
            written,
            changed,
            drawn: Default::default(),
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
        let open = self.model.sidebar == Some(Section::Routines);
        let opened = open && !self.routines.open;
        self.routines.open = open;
        let now = now_ms();
        let armed = self.on(Feature::Routines) && !self.model.routines.arms.is_empty();
        if let Some(dir) = dir.clone().filter(|_| routines::read_due(open, opened, armed, self.routines.last, now)) {
            self.routines.last = Some(now);
            let repos = self.model.repos.iter().map(|repo| repo.path.clone()).collect();
            let _ = self.routines.asks.send((dir, repos));
            self.routines.changed |= self.routines.written_elsewhere();
        }
        if std::mem::take(&mut self.routines.changed) {
            self.dispatch(Action::RoutineArmsChanged, Origin::System, window, cx);
        }
        let reads: Vec<Read> = self.routines.reads.try_iter().collect();
        // A read of a folder no longer named, or of repositories no longer listed, is dropped.
        let repos: Vec<String> = self.model.repos.iter().map(|repo| repo.path.clone()).collect();
        let fresh = |read: &Read| Some(&read.dir) == dir.as_ref() && read.repos == repos;
        let reads: Vec<Read> = reads.into_iter().filter(fresh).collect();
        for read in reads {
            let set = Action::SetRoutines { dir: Some(named(&read.dir)), listed: read.listed, broken: read.broken };
            self.dispatch(set, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The Routines section, a heading over each group (global, then each repository's): each
    /// routine's name and when it next fires (`bypass` if its file asks for it), or its run at
    /// work; a file that did not read first, in red, its reason on hover. Its hover says its file.
    /// A click shows its latest run; ▶ runs it now.
    pub(crate) fn render_routines_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let ordered = self.model.routines.ordered();
        // None yet: one row, the header's + by another name.
        let empty = (ordered.is_empty() && self.model.routines.dir.is_some()).then(|| {
            let row = sidebar_row("routine-new", false).text_color(rgb(theme::MUTED));
            row.child(div().flex_none().child("+"))
                .child(div().flex_1().child("New routine"))
                .child(self.controls.mark("routines-empty:add"))
                .on_click(cx.listener(|this, _, window, cx| this.bar_add(Section::Routines, window, cx)))
        });
        let (mut children, mut rows) = (Vec::new(), Vec::new());
        let drawn = ordered.iter().map(|entry| match entry {
            Entry::Routine(routine) => Some(routine.name.clone()),
            Entry::Broken(_) => None,
        });
        *self.routines.drawn.borrow_mut() = drawn.collect();
        let home = config::user_home();
        let dir = self.model.routines.dir.clone().unwrap_or_default();
        for (at, entry) in ordered.iter().enumerate() {
            if at == 0 || ordered[at - 1].repo() != entry.repo() {
                let count = ordered.iter().filter(|e| e.repo() == entry.repo()).count();
                children.push(heading(entry.repo(), count, &dir, &home).into_any_element());
            }
            let row = sidebar_row(("routine", at), self.model.list == Some(at));
            let (row, tip) = match *entry {
                Entry::Broken(broken) => {
                    let file = broken.file.rsplit('/').next().unwrap_or(&broken.file).to_string();
                    let name = div().flex_1().text_color(rgb(theme::ERROR)).child(cut_text(file));
                    (
                        row.child(name).child(row_meta("can't read")),
                        format!("{}\n{}", broken.why, short(&broken.file, &home)),
                    )
                }
                Entry::Routine(routine) => {
                    let bypass = routine
                        .bypasses()
                        .then(|| div().flex_none().text_xs().text_color(rgb(theme::SNEAK)).child("bypass"));
                    let row = row.child(cut_text(routine.label().to_string()).flex_1()).children(bypass);
                    let last = self.model.routine_last(&routine.name);
                    let state = last.map(|run| run.state);
                    let verdict = last.and_then(|run| run.verdict.clone());
                    let armed = self.model.routines.armed(routine);
                    // Paused and armed: said first, also over its run's state.
                    let paused = self.model.routines.paused && armed == Armed::On;
                    let said = |what: &str| if paused { format!("paused · {what}") } else { what.to_string() };
                    let meta = match state {
                        Some(State::Running) => row_meta(said("running")).text_color(rgb(theme::PRIMARY)),
                        // Its verdict says why: immediate, critical, or none valid.
                        Some(State::NeedsYou) => match verdict.as_ref().map(|v| v.level) {
                            Some(Level::Immediate) => row_meta(said("immediate")).text_color(rgb(theme::ERROR)),
                            Some(Level::Critical) => row_meta(said("critical")).text_color(rgb(theme::SNEAK)),
                            Some(Level::Unassessed) => row_meta(said("no verdict")).text_color(rgb(theme::SNEAK)),
                            _ => row_meta(said("needs you")).text_color(rgb(theme::SNEAK)),
                        },
                        _ if paused => row_meta("paused"),
                        _ if self.model.routines.missed(routine) => {
                            row_meta(format!("missed · {}", routine.when(now))).text_color(rgb(theme::SNEAK))
                        }
                        _ => row_meta(routine.when(now)),
                    };
                    let cron = matches!(routine.trigger, Trigger::Cron { .. });
                    // ● fires by itself, ◐ its file changed since armed (fires nothing), ○ only by ▶.
                    let (glyph, color) = match armed {
                        Armed::On => ("●", theme::PRIMARY),
                        Armed::Changed => ("◐", theme::SNEAK),
                        Armed::Off => ("○", theme::MUTED),
                    };
                    let name = routine.name.clone();
                    let arm = cron.then(|| {
                        div()
                            .id(("routine-arm", at))
                            .relative()
                            .flex_none()
                            .w(px(16.))
                            .flex()
                            .justify_center()
                            .rounded_sm()
                            .text_xs()
                            .text_color(rgb(color))
                            .hover(|s| s.bg(rgb(theme::BACKGROUND)))
                            .child(glyph)
                            .child(self.controls.mark(format!("routine-arm:{at}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                // Only ○ arms: a changed file is disarmed first, never armed unread.
                                let arm = Action::RoutineArm { name: name.clone(), on: armed == Armed::Off };
                                this.dispatch(arm, this.input, window, cx);
                            }))
                    });
                    // No arm (an event trigger): its column, empty.
                    let arm = arm.map(IntoElement::into_any_element).unwrap_or_else(|| slot().into_any_element());
                    let row = row.child(arm).child(cut_text(routine.name.clone()).flex_1()).children(bypass);
                    let (open, run) = (routine.name.clone(), routine.name.clone());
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
                    let report = self.model.routine_report(&routine.name).is_some().then(|| {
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
                            .child(self.controls.mark(format!("routine-report:{at}")))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.dispatch(Action::RoutineReport { name: name.clone() }, this.input, window, cx);
                            }))
                    });
                    let row = row.child(meta).children(report).child(play).on_click(cx.listener(
                        move |this, _, window, cx| {
                            let open = Action::RoutineOpen { name: open.clone() };
                            this.dispatch(open, this.input, window, cx);
                        },
                    ));
                    (row, tip(routine, armed, paused, verdict.as_ref(), &home))
                }
            };
            let row = row
                .child(mark(&self.marks, Mark::Routine(at)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))));
            rows.push(row.into_any_element());
        }
        children.extend(well(rows, 0.));
        let list = div().id("routines").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(empty).children(children);
        self.bars.tracked("routines", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// A heading of the section: a chevron, its name and how many; a click folds it.
    /// `listed`: its place among the list's rows.
    fn routine_heading(&self, group: Group, count: usize, listed: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let (open, selected) = (!self.model.routines.folded.contains(&group), self.model.list == Some(listed));
        let name = serde_json::json!(group).as_str().unwrap_or_default().to_string();
        let id = gpui::ElementId::Name(format!("routine-group:{name}").into());
        ui::section_heading(id, open, group.title(), count, None, ui::State::focus(selected))
            .when(listed > 0, |d| d.mt_1())
            .mb_1()
            .child(self.controls.mark(format!("routine-group:{name}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::RoutineGroupFold { group }, this.input, window, cx);
            }))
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
        serde_json::json!({ "on": on, "paused": on && self.model.routines.paused, "rows": rows })
    }

    /// The Routines header's Pause or Resume, as one button.
    pub(crate) fn routines_pause_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, tip) = match self.model.routines.paused {
            true => ("Resume", "Resume routines: times passed while paused are not made up"),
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
        let mark = div().absolute().bottom(px(6.)).right(px(8.)).text_xs().text_color(rgb(theme::SNEAK)).child("⏸");
        self.model.routines.paused.then_some(mark)
    }
}

impl Reader {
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
        let run = id.and_then(|id| self.model.tasks.get(id)).filter(|task| task.routine.is_some());
        let Some(dir) = run.and_then(config::run_dir) else { return Vec::new() };
        // Its folder itself, never a link to another one (whose files a fresh start would remove).
        let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).is_ok();
        if !made || !plain_dir(&dir) {
            return Vec::new();
        }
        let files = RUN_FILES.iter().map(|(var, file)| (*var, dir.join(file)));
        files
            .map(|(var, path)| {
                if fresh {
                    let _ = std::fs::remove_file(&path);
                }
                (var, path.to_string_lossy().into_owned())
            })
            .collect()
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

/// The headings drawn among the routines above row `at`: one each time the group changes.
pub(crate) fn headings_to(ordered: &[Entry], at: usize) -> usize {
    let changes = (1..=at.min(ordered.len().saturating_sub(1))).filter(|&n| ordered[n - 1].repo() != ordered[n].repo());
    usize::from(!ordered.is_empty()) + changes.count()
}

/// A group's heading: `Global` or its repository's name, and how many rows it has; its hover says
/// where its files are read from.
fn heading(repo: Option<&str>, count: usize, dir: &str, home: &str) -> impl IntoElement {
    let muted = |text: String| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text);
    let (name, tip) = match repo {
        None => ("Global".to_string(), short(dir, home)),
        Some(repo) => {
            let mine = format!("{dir}/{}", routines::repo_folder(repo));
            let name = ottospace_core::repos::name_of(repo);
            (name, format!("{}\n{}", short(&mine, home), short(&format!("{repo}/{}", routines::IN_REPO), home)))
        }
    };
    div()
        .id(gpui::SharedString::from(format!("routine-group:{}", repo.unwrap_or_default())))
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .pt_1()
        .child(div().text_xs().text_color(rgb(theme::TEXT)).child(name))
        .child(muted(format!("· {count}")))
        .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
}

/// `path` with the home folder as `~`, only at a `/`: home `/Users/ann` does not shorten `/Users/anna`.
pub(crate) fn short(path: &str, home: &str) -> String {
    match path.strip_prefix(home).filter(|rest| !home.is_empty() && rest.starts_with('/')) {
        Some(rest) => format!("~{rest}"),
        None => path.to_string(),
    }
}

/// A routine's hover: whether it fires by itself, its trigger, model, permission and file.
fn tip(routine: &Routine, armed: Armed, paused: bool, verdict: Option<&Verdict>, home: &str) -> String {
    let trigger = match &routine.trigger {
        Trigger::Cron { pattern } => format!("cron {pattern}"),
        Trigger::Event { watch: false, .. } => "event: not run by ottospace yet".into(),
        Trigger::Event { watch: true, .. } => "watch: not run by ottospace yet".into(),
    };
    let model = routine.model.as_deref().map(|model| format!("model {model}"));
    let mode = match routine.bypasses() {
        true => "permissions: asks nothing while armed and unchanged (bypassPermissions), else asks".to_string(),
        false => format!("permissions: {}", routine.permission.as_deref().unwrap_or("asks")),
    };
    let armed = matches!(routine.trigger, Trigger::Cron { .. }).then_some(match armed {
        Armed::On if paused => "armed, but all are paused: fires nothing until Resume; ● disarms",
        Armed::On => "armed: fires by itself while ottospace runs; ● disarms",
        Armed::Changed => "changed since armed: fires nothing; ◐ disarms, then ○ arms it as it is now",
        Armed::Off => "runs only by ▶; ○ arms it to fire by itself",
    });
    let armed = armed.map(String::from);
    // Its last run's verdict, the agent's words as plain text.
    let last = verdict.map(|v| match v.headline.is_empty() {
        true => format!("last run: {}", v.level.name()),
        false => format!("last run: {} · {}", v.level.name(), v.headline),
    });
    [last, armed, Some(trigger), model, Some(mode), Some(short(&routine.file, home))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
}
