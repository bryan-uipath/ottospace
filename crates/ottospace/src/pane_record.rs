//! A task's agent's recording of a terminal of its own workspace (`pane_record_start`): the shell
//! half. The core says when one runs (`Model::recordings`, `model/pane_record.rs`); here its frames
//! are drawn from the terminal's rows (a live pass hidden, as `pane_snapshot`), at most `FPS` a
//! second and only when its output moved (once a second regardless), and written into an mp4 on a
//! thread of its own (`ottospace_mac::mp4`). Nothing on screen is captured. While it runs the pane's
//! header shows a red dot, the time and ■ (the user's stop).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, rgb};
use ottospace_core::model::pane_record::Stopped;
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::pass::Pass;
use crate::terminal::Screen;
use crate::{Workspace, control};

/// Frames a second at most, and the longest a still terminal goes without one.
const FPS: u64 = 15;
const STILL: Duration = Duration::from_secs(1);
/// A video's longer side at most, in pixels.
const VIDEO_MOST: f64 = 1600.;

/// The shell's recordings: each running one's writer, a stop waiting for its file, and each task's
/// last finished one (a stop after its cap or the user's ■ gets that).
#[derive(Default)]
pub(crate) struct Recordings {
    running: HashMap<PaneId, Recorder>,
    waiting: HashMap<PaneId, Sender<String>>,
    finished: HashMap<TaskId, String>,
    /// Stops asked while a task's file is still being finished: each hears it once written.
    ending: HashMap<TaskId, Vec<Sender<String>>>,
    /// Why the last start could not open its file.
    failed: Option<String>,
}

struct Recorder {
    task: TaskId,
    path: PathBuf,
    jobs: Sender<Job>,
    started: Instant,
    /// The output last drawn, and when.
    seq: Option<u64>,
    sent: Instant,
}

enum Job {
    Frame(Screen, u64),
    Finish(u64, Sender<Result<u64, String>>),
}

/// The frames' sizes: the grid's in points, a cell's, pixels a point, and the canvas in pixels.
#[derive(Clone, Copy)]
struct Sizes {
    grid: [f64; 2],
    cell: [f64; 2],
    scale: f64,
}

impl Workspace {
    /// `pane_record_start`: the asking task's agent records a terminal of its workspace (default:
    /// the focused pane) for `max_s` seconds (default 60, at most 300). The reply says where the mp4 goes.
    pub(crate) fn serve_record_start(
        &mut self,
        pane: Option<PaneId>,
        max_s: Option<u64>,
        pass: Option<Pass>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> String {
        let Some(pane) = pane.or(self.model.focused) else { return control::error("no pane to record") };
        let task = match self.recording_task(pane, pass.as_ref()) {
            Ok(task) => task,
            Err(why) => return control::error(&why),
        };
        if let Err(why) = self.model.pane_record_check(pane, task) {
            return control::error(&why);
        }
        let ms = max_s.map(|s| s.saturating_mul(1000));
        self.dispatch(Action::PaneRecordStart { pane, task, ms }, Origin::Socket, window, cx);
        match (self.recordings.running.get(&pane), self.model.recordings.get(&pane)) {
            (Some(rec), Some(held)) => serde_json::json!({
                "ok": true, "pane": pane, "task": task, "until": held.until,
                "path": rec.path.to_string_lossy(),
            })
            .to_string(),
            _ => control::error(&format!(
                "the recording could not start: {}",
                self.recordings.failed.take().unwrap_or_else(|| "refused".into())
            )),
        }
    }

    /// `pane_record_stop`: the asking task's recording stops; the reply, once its mp4 is whole,
    /// says where it is. Stopped already (its cap, the user's ■, its pane gone): that one's.
    pub(crate) fn serve_record_stop(
        &mut self,
        pane: Option<PaneId>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let task = match self.caller(pass.as_ref()) {
            Caller::Task(task) => task,
            _ => return drop(reply.send(control::error(NOT_AN_AGENT))),
        };
        let own = self.model.recordings.iter().find(|(_, r)| r.task == task).map(|(pane, _)| *pane);
        let at = match (own, pane) {
            (Some(at), Some(pane)) if pane != at => {
                return drop(reply.send(control::error(&format!("task {task} records pane {at}, not {pane}"))));
            }
            (Some(at), _) => at,
            // Stopped, its file not yet written: told once it is.
            (None, _) if self.recordings.ending.contains_key(&task) => {
                return self.recordings.ending.entry(task).or_default().push(reply);
            }
            // Stopped already: its last, if any.
            (None, _) => {
                let none = || control::error(&format!("task {task} records nothing"));
                return drop(reply.send(self.recordings.finished.get(&task).cloned().unwrap_or_else(none)));
            }
        };
        self.recordings.waiting.insert(at, reply);
        self.dispatch(
            Action::PaneRecordStop { pane: at, why: Stopped::Agent, task: Some(task) },
            Origin::Socket,
            window,
            cx,
        );
    }

    /// The asking task, if `pane` is of its workspace; with no pass, none.
    fn recording_task(&self, pane: PaneId, pass: Option<&Pass>) -> Result<TaskId, String> {
        let caller = self.caller(pass);
        self.model.pane_access(pane, caller)?;
        match caller {
            Caller::Task(task) => Ok(task),
            _ => Err(NOT_AN_AGENT.into()),
        }
    }

    /// `Effect::PaneRecord`: its writer, its first frame, and its pump.
    pub(crate) fn record_begin(&mut self, pane: PaneId, task: TaskId, window: &Window, cx: &mut Context<Self>) {
        match self.record_open(pane, task, window) {
            Ok(recorder) => {
                self.recordings.running.insert(pane, recorder);
                self.record_frame(pane);
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(1000 / FPS)).await;
                        let on = this.update(cx, |this, cx| this.record_tick(pane, cx)).unwrap_or(false);
                        if !on {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(why) => {
                self.recordings.failed = Some(why);
                self.dispatch(
                    Action::PaneRecordStop { pane, why: Stopped::Gone, task: None },
                    Origin::System,
                    window,
                    cx,
                );
            }
        }
    }

    fn record_open(&mut self, pane: PaneId, task: TaskId, window: &Window) -> Result<Recorder, String> {
        let terminal = self.terminals.get(&pane).ok_or("no terminal in that pane")?;
        let (cols, rows) = terminal.grid_size();
        let cell = [f64::from(f32::from(self.cell.width)), f64::from(f32::from(self.cell.height))];
        let grid = [cols as f64 * cell[0], rows as f64 * cell[1]];
        let scale = f64::from(window.scale_factor()).min(VIDEO_MOST / grid[0].max(grid[1]).max(1.));
        // H.264 takes even sides.
        let even = |v: f64| ((v * scale) as usize / 2 * 2).max(2);
        let canvas = (even(grid[0]), even(grid[1]));
        let (dir, n) = self.look_dir(pane, task).ok_or("no folder to keep the video in")?;
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| format!("its folder: {e}"))?;
        let path = dir.join(format!("record-{n}.mp4"));
        let mp4 = ottospace_mac::mp4::Mp4::create(&path, canvas)?;
        let (jobs, taken) = mpsc::channel();
        let sizes = Sizes { grid, cell, scale };
        std::thread::Builder::new()
            .name("pane-record".into())
            .spawn(move || write(mp4, taken, sizes))
            .map_err(|e| e.to_string())?;
        let now = Instant::now();
        Ok(Recorder { task, path, jobs, started: now, seq: None, sent: now })
    }

    /// Each frame's time: a frame if the output moved or a second went by; the mark's time once a
    /// second. False once it stopped.
    fn record_tick(&mut self, pane: PaneId, cx: &mut Context<Self>) -> bool {
        let Some(rec) = self.recordings.running.get(&pane) else { return false };
        let second = rec.started.elapsed().as_secs();
        self.record_frame(pane);
        if self.recordings.running.get(&pane).is_some_and(|rec| rec.started.elapsed().as_secs() != second) {
            cx.notify();
        }
        true
    }

    fn record_frame(&mut self, pane: PaneId) {
        let Some(terminal) = self.terminals.get(&pane) else { return };
        let Some(rec) = self.recordings.running.get_mut(&pane) else { return };
        let seq = terminal.output_seq();
        if rec.seq == Some(seq) && rec.sent.elapsed() < STILL {
            return;
        }
        let ms = rec.started.elapsed().as_millis() as u64;
        let _ = rec.jobs.send(Job::Frame(terminal.screen_hiding(), ms));
        (rec.seq, rec.sent) = (Some(seq), Instant::now());
    }

    /// `Effect::PaneRecordEnd`: its file is finished off the UI thread; then a stop waiting hears
    /// where it is, and the task's last is kept for a later stop.
    pub(crate) fn record_end(&mut self, pane: PaneId, task: TaskId, why: Stopped, cx: &mut Context<Self>) {
        let waiting = self.recordings.waiting.remove(&pane);
        let Some(rec) = self.recordings.running.remove(&pane) else {
            if let Some(reply) = waiting {
                let _ = reply.send(control::error("the recording could not start"));
            }
            return;
        };
        let ms = rec.started.elapsed().as_millis() as u64;
        self.recordings.ending.entry(task).or_default().extend(waiting);
        let (done, finished) = mpsc::channel();
        let _ = rec.jobs.send(Job::Finish(ms, done));
        let path = rec.path.clone();
        let wait = cx.background_executor().spawn(async move { finished.recv_timeout(Duration::from_secs(30)) });
        cx.spawn(async move |this, cx| {
            let answer = match wait.await {
                Ok(Ok(frames)) => {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
                    let captured = serde_json::json!({
                        "untrusted": true, "warning": ottospace_core::capture::WARNING,
                        "path": path.to_string_lossy(), "ms": ms, "frames": frames,
                    });
                    serde_json::json!({ "ok": true, "pane": pane, "task": task, "why": why, "captured": captured })
                        .to_string()
                }
                Ok(Err(why)) => control::error(&format!("the recording could not be finished: {why}")),
                Err(_) => control::error("the recording took too long to finish"),
            };
            let _ = this.update(cx, |this, cx| {
                this.recordings.finished.insert(task, answer.clone());
                for reply in this.recordings.ending.remove(&task).unwrap_or_default() {
                    let _ = reply.send(answer.clone());
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pane's header while it is recorded: a red dot, the time, and ■, the user's stop.
    pub(crate) fn record_header(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rec = self.recordings.running.get(&pane)?;
        let secs = rec.started.elapsed().as_secs();
        let tip = format!("Task {}'s agent is recording this terminal", rec.task);
        let stop = div()
            .id(("record-stop", pane as usize))
            .flex_none()
            .px_1()
            .rounded_sm()
            .cursor_pointer()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.text_color(rgb(theme::TEXT)).bg(rgb(theme::SELECTED)))
            .child("■")
            .child(self.controls.mark(format!("record-stop:{pane}")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                let stop = Action::PaneRecordStop { pane, why: Stopped::User, task: None };
                drop(this.dispatch(stop, this.input, window, cx));
            }));
        let mark = div()
            .id(("record-mark", pane as usize))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .child(div().size(px(7.)).rounded_full().bg(rgb(theme::RECORDING)))
            // A narrow header keeps the dot and ■ alone: the time would push ■ out of sight.
            .when(!self.header_narrow(pane), |mark| {
                mark.child(div().text_color(rgb(theme::RECORDING)).child(format!("REC {}:{:02}", secs / 60, secs % 60)))
            })
            .child(self.controls.mark(format!("record-mark:{pane}")))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))));
        Some(div().flex().flex_none().items_center().gap_1().child(mark).child(stop).into_any_element())
    }
}

/// Why a request with no task's pass is refused.
const NOT_AN_AGENT: &str = "recording is for a task's agent: its pass says whose panes it may record";

/// The writer's thread: each frame drawn and written, until the finish (or the sender went: the
/// file is finished at its last frame).
fn write(mut mp4: ottospace_mac::mp4::Mp4, jobs: mpsc::Receiver<Job>, sizes: Sizes) {
    let mut frames = 0;
    for job in jobs {
        match job {
            Job::Frame(screen, ms) => {
                let drawn = screen.frame(sizes.grid, sizes.cell, sizes.scale, mp4.size());
                if drawn.is_some_and(|rgba| mp4.frame(&rgba, ms).is_ok()) {
                    frames += 1;
                }
            }
            Job::Finish(ms, done) => {
                let _ = done.send(mp4.finish(ms).map(|()| frames));
                return;
            }
        }
    }
}
