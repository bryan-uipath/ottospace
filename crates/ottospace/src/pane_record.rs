//! A task's agent's recording of a terminal or web pane of its own workspace (`pane_record_start`):
//! the shell half. The core says when one runs (`Model::recordings`, `model/pane_record.rs`); here
//! its frames are a terminal's rows as drawn (a live pass hidden, as `pane_snapshot`) or a page's own
//! paint (`web::Pages::latest`), at most `FPS` a second and only when it changed (once a second
//! regardless), written into an mp4 on a thread of its own (`ottospace_mac::mp4`). Nothing on screen
//! is captured. While it runs the pane's
//! header shows a red dot, the time and ■ (the user's stop).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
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
/// Frames waiting for the writer at most: past it a frame waits for the next tick.
const QUEUED: usize = 8;
/// The videos a task's folder keeps: the oldest goes when another starts.
const KEPT: u32 = 5;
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
    /// Each task's videos' folder, and the last one's number. Not a look's: a pane's going keeps them.
    folders: HashMap<TaskId, (PathBuf, u32)>,
    /// Why the last start could not open its file.
    failed: Option<String>,
}

struct Recorder {
    task: TaskId,
    path: PathBuf,
    jobs: SyncSender<Job>,
    started: Instant,
    /// The second the mark last showed.
    shown: u64,
    /// The output last drawn, and when.
    seq: Option<u64>,
    sent: Instant,
}

enum Job {
    Frame(Screen, u64),
    Page(PageFrame, u64),
    Finish(u64, Sender<Result<u64, String>>),
}

/// A page's paint handed to the writer: our copy (`web::Pages::latest` gives no other), written by
/// no one once made.
struct PageFrame(core_video::pixel_buffer::CVPixelBuffer);
// SAFETY: a CoreVideo buffer is retained and released from any thread; nothing writes our copy after its paint.
unsafe impl Send for PageFrame {}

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
        // A page not on show paints nothing: its video would hold one frame.
        if self.model.pane(pane).is_some_and(|p| matches!(p.kind, ottospace_core::Kind::Web { .. })) {
            // On show by the model too: a tab switched in this batch is not yet hidden to Chromium.
            let shown = self.model.shown_panes().contains(&pane);
            match (shown && !self.web.hidden(pane), self.web.latest(pane)) {
                (true, Some(_)) => {}
                _ => {
                    return control::error(
                        "the page is not on show, or has painted nothing yet: no frames until it is",
                    );
                }
            }
        }
        // Its last still being written: one at a time, so each stop hears its own.
        if self.recordings.ending.contains_key(&task) {
            return control::error(&format!("task {task}'s last recording is still being written: ask again shortly"));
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
                let started = recorder.started;
                self.recordings.running.insert(pane, recorder);
                self.record_frame(pane);
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_millis(1000 / FPS)).await;
                        let on = this.update(cx, |this, cx| this.record_tick(pane, started, cx)).unwrap_or(false);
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
        // H.264 takes even sides.
        let even = |v: f64| (v as usize / 2 * 2).max(2);
        // A terminal drawn at its grid's size; a page's paints fitted into its first's.
        let (canvas, sizes) = match self.terminals.get(&pane) {
            Some(terminal) => {
                let (grid, cell, scale) = self.grid_sizes(terminal.grid_size(), VIDEO_MOST, window);
                ((even(grid[0] * scale), even(grid[1] * scale)), Some(Sizes { grid, cell, scale }))
            }
            None => {
                let (first, _) = self.web.latest(pane).ok_or("the page has painted nothing yet")?;
                let (w, h) = (first.get_width() as f64, first.get_height() as f64);
                let fit = (VIDEO_MOST / w.max(h).max(1.)).min(1.);
                ((even(w * fit), even(h * fit)), None)
            }
        };
        let (dir, n) = self.record_dir(task).ok_or("no folder to keep the video in")?;
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| format!("its folder: {e}"))?;
        let path = dir.join(format!("record-{n}.mp4"));
        // The KEPT last: each start removes the one KEPT before it.
        if let Some(old) = n.checked_sub(KEPT).filter(|old| *old > 0) {
            let _ = std::fs::remove_file(dir.join(format!("record-{old}.mp4")));
        }
        let mp4 = ottospace_mac::mp4::Mp4::create(&path, canvas)?;
        let (jobs, taken) = mpsc::sync_channel(QUEUED);
        std::thread::Builder::new()
            .name("pane-record".into())
            .spawn(move || write(mp4, taken, sizes))
            .map_err(|e| e.to_string())?;
        let now = Instant::now();
        Ok(Recorder { task, path, jobs, started: now, shown: 0, seq: None, sent: now })
    }

    /// `task`'s videos' folder (`agent-<pid>-<task>-<word>`, swept at the next start, as a look's)
    /// and the next video's number.
    fn record_dir(&mut self, task: TaskId) -> Option<(PathBuf, u32)> {
        if let Some((dir, n)) = self.recordings.folders.get_mut(&task) {
            *n += 1;
            return Some((dir.clone(), *n));
        }
        let word = crate::collect::new_word()?;
        let dir = crate::config::materials_dir()?.join(format!("agent-{}-{task}-{word}", std::process::id()));
        self.recordings.folders.insert(task, (dir.clone(), 1));
        Some((dir, 1))
    }

    /// Each frame's time: a frame if the output moved or a second went by; the mark's time once a
    /// second. False once it stopped.
    fn record_tick(&mut self, pane: PaneId, started: Instant, cx: &mut Context<Self>) -> bool {
        // Another recording of the pane since: that one has its own pump.
        if !self.recordings.running.get(&pane).is_some_and(|rec| rec.started == started) {
            return false;
        }
        self.record_frame(pane);
        if let Some(rec) = self.recordings.running.get_mut(&pane) {
            let second = rec.started.elapsed().as_secs();
            if second != rec.shown {
                rec.shown = second;
                cx.notify();
            }
        }
        true
    }

    fn record_frame(&mut self, pane: PaneId) {
        let Some(rec) = self.recordings.running.get_mut(&pane) else { return };
        let terminal = self.terminals.get(&pane);
        let page = if terminal.is_none() { self.web.latest(pane) } else { None };
        let Some(seq) = terminal.map(|t| t.output_seq()).or(page.as_ref().map(|(_, seq)| *seq)) else { return };
        if rec.seq == Some(seq) && rec.sent.elapsed() < STILL {
            return;
        }
        let ms = rec.started.elapsed().as_millis() as u64;
        let job = match (terminal, page) {
            (Some(terminal), _) => Job::Frame(terminal.screen_hiding(), ms),
            (None, Some((buffer, _))) => Job::Page(PageFrame(buffer), ms),
            (None, None) => return,
        };
        // The writer behind: this frame waits for the next tick, never the UI thread.
        if let Err(TrySendError::Full(_)) = rec.jobs.try_send(job) {
            return;
        }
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
        let (jobs, path) = (rec.jobs, rec.path);
        // Sent off the UI thread: a full queue waits for the writer.
        let wait = cx.background_executor().spawn(async move {
            let _ = jobs.send(Job::Finish(ms, done));
            finished.recv_timeout(Duration::from_secs(30))
        });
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
        let tip = format!("Task {}'s agent is recording this pane", rec.task);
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
fn write(mut mp4: ottospace_mac::mp4::Mp4, jobs: mpsc::Receiver<Job>, sizes: Option<Sizes>) {
    use core_foundation::base::TCFType;
    let mut frames = 0;
    for job in jobs {
        match job {
            Job::Frame(screen, ms) => {
                let drawn = sizes.and_then(|s| screen.frame(s.grid, s.cell, s.scale, mp4.size()));
                if drawn.is_some_and(|rgba| mp4.frame(&rgba, ms).is_ok()) {
                    frames += 1;
                }
            }
            Job::Page(PageFrame(buffer), ms) => {
                let Some(raw) = std::ptr::NonNull::new(buffer.as_concrete_TypeRef() as *mut std::ffi::c_void) else {
                    continue;
                };
                // SAFETY: `buffer` holds it for the call.
                if unsafe { mp4.buffer(raw, ms) }.is_ok() {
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
