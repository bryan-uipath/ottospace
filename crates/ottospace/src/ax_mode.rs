//! The extended accessibility mode in the shell (`ottospace_core::ax_mode`): a hosted window's
//! facts, the checks and writes the core asks for (on one worker thread, so a write off never
//! overtakes the write on before it), the crash record `<home>/ax_mode.json`, and the icon in an
//! app pane's header. When to write is the core's.

use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use gpui::{AnyElement, AnyView, Context, Window, div, prelude::*, px, rgb, svg};
use ottospace_core::ax_mode::{self, Attribute, By, Entry};
use ottospace_core::features::Feature;
use ottospace_core::{Action, Origin, PaneId, theme};
use ottospace_mac::ax_mode as mac;

use crate::{Tooltip, Workspace, config, give_back};

const RECORD: &str = "ax_mode.json";
/// An `ax_mode_fixture` pane's made-up process: past any real pid, never written to.
const FIXTURE_PID: i32 = 4_000_000;

/// A made-up app's answers, in a test run (`ax_mode_fixture`): its mode already on, its tree fills.
#[derive(Clone, Copy)]
struct Fixture {
    already: bool,
    filled: bool,
}

enum Job {
    Check { pid: i32, attribute: Attribute, full_nodes: usize, fixture: Option<Fixture> },
    Write { pid: i32, attribute: Attribute, on: bool, settle_ms: u64, fixture: Option<Fixture> },
}

/// The worker's answers, taken each tick as the system's.
enum Answer {
    Checked { pid: i32, already: bool },
    Filled { pid: i32, filled: bool },
}

/// The worker, its queue and its answers; the test run's fixtures and the writes asked for.
pub(crate) struct AxModes {
    jobs: Option<Sender<Job>>,
    answers: Receiver<Answer>,
    worker: Option<JoinHandle<()>>,
    /// Set at a quit: a tree still watched stops waiting, so the quit is not held.
    quitting: Arc<AtomicBool>,
    /// Jobs queued and not yet taken: a tree still watched stops waiting for the next one (a
    /// write off as sneak mode ends is not held up by the watch of its write on).
    queued: Arc<AtomicUsize>,
    fixtures: HashMap<i32, Fixture>,
    /// Test runs only: each write asked for, as `(pid, on)`, counted in the state's `counts.ax_mode_ons` and `ax_mode_offs`.
    pub(crate) writes: Vec<(i32, bool)>,
}

impl Default for AxModes {
    fn default() -> Self {
        let (jobs, queue) = channel::<Job>();
        let (tell, answers) = channel();
        let quitting = Arc::new(AtomicBool::new(false));
        let queued = Arc::new(AtomicUsize::new(0));
        let (stop, waiting) = (quitting.clone(), queued.clone());
        let worker = std::thread::Builder::new()
            .name("ax-mode".into())
            .spawn(move || {
                for job in queue {
                    waiting.fetch_sub(1, SeqCst);
                    let next = || stop.load(SeqCst) || waiting.load(SeqCst) > 0;
                    if let Some(answer) = run(job, &next) {
                        let _ = tell.send(answer);
                    }
                }
            })
            .ok();
        Self { jobs: Some(jobs), answers, worker, quitting, queued, fixtures: HashMap::new(), writes: Vec::new() }
    }
}

impl AxModes {
    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            self.queued.fetch_add(1, SeqCst);
            if jobs.send(job).is_err() {
                self.queued.fetch_sub(1, SeqCst);
            }
        }
    }
}

/// One job, off the UI thread. A write on is recorded before it is made and a write off forgotten
/// after, so a crash between them leaves it to the guardian. `next`: stop watching a tree (a quit,
/// or another job waits).
fn run(job: Job, next: &dyn Fn() -> bool) -> Option<Answer> {
    match job {
        Job::Check { pid, fixture: Some(fixture), .. } => Some(Answer::Checked { pid, already: fixture.already }),
        Job::Check { pid, attribute, full_nodes, fixture: None } => {
            Some(Answer::Checked { pid, already: mac::already(pid, attribute, full_nodes) })
        }
        Job::Write { pid, on: true, fixture: Some(fixture), .. } => {
            Some(Answer::Filled { pid, filled: fixture.filled })
        }
        Job::Write { fixture: Some(_), .. } => None,
        Job::Write { pid, attribute, on: true, settle_ms, fixture: None } => {
            let before = mac::nodes(pid).unwrap_or(0);
            remember(pid, attribute);
            let _ = mac::write(pid, attribute, true);
            // Watched in short steps: a quit or the next job ends the wait.
            let mut filled = false;
            for _ in 0..settle_ms.div_ceil(250).max(1) {
                if next() {
                    break;
                }
                if mac::nodes(pid).is_some_and(|now| ax_mode::filled(before, now)) {
                    filled = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Some(Answer::Filled { pid, filled })
        }
        Job::Write { pid, attribute, on: false, fixture: None, .. } => {
            let _ = mac::write(pid, attribute, false);
            forget(pid);
            None
        }
    }
}

fn read_record(home: &std::path::Path) -> Vec<Entry> {
    fs::read_to_string(home.join(RECORD)).map(|text| ax_mode::parse(&text)).unwrap_or_default()
}

fn change_record(change: impl FnOnce(&mut Vec<Entry>)) {
    give_back::locked(|home| {
        let mut entries = read_record(home);
        let before = entries.clone();
        change(&mut entries);
        if entries != before {
            let _ = config::write_private(home, RECORD, ottospace_core::restore::to_text(&entries).as_bytes());
        }
    });
}

fn remember(pid: i32, attribute: Attribute) {
    change_record(|entries| {
        entries.retain(|entry| !(entry.owner == give_back::me() && entry.pid == pid));
        entries.push(Entry { owner: give_back::me(), pid, attribute });
    });
}

fn forget(pid: i32) {
    change_record(|entries| entries.retain(|entry| !(entry.owner == give_back::me() && entry.pid == pid)));
}

/// Whether the record has a mode the ottospace `owner` turned on: its guardian then stays to
/// turn it off.
pub(crate) fn left_by(owner: u32) -> bool {
    let mut left = false;
    give_back::locked(|home| left = read_record(home).iter().any(|entry| entry.owner == owner));
    left
}

/// Turns off each mode the record has that `ended` picks (a run that crashed: the guardian, or the
/// next start), while its process runs, and forgets it. A process that is gone took it with it.
pub(crate) fn reset_left(ended: impl Fn(&Entry) -> bool) {
    change_record(|entries| {
        entries.retain(|entry| {
            if entry.owner == give_back::me() || !ended(entry) {
                return true;
            }
            if ottospace_mac::process::alive(entry.pid) {
                let _ = mac::write(entry.pid, entry.attribute, false);
            }
            false
        });
    });
}

fn icon_control(pane: PaneId) -> String {
    format!("ax-mode:{pane}")
}

impl Workspace {
    /// A window just hosted in `pane`: its process's facts for the core, read off the UI thread.
    /// In an app-window test run, `OTTOSPACE_E2E_ELECTRON` makes the canary an Electron app's.
    pub(crate) fn ax_facts(&mut self, pane: PaneId, pid: i32, window: &Window, cx: &mut Context<Self>) {
        let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
        let electron = test_run && std::env::var_os("OTTOSPACE_E2E_ELECTRON").is_some();
        cx.spawn_in(window, async move |this, cx| {
            let frameworks = match electron {
                true => vec!["Electron Framework.framework".to_string()],
                false => cx.background_executor().spawn(async move { mac::frameworks(pid) }).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::AxFacts { pane, pid, frameworks }, Origin::System, window, cx);
            });
        })
        .detach();
    }

    /// `Effect::AxModeCheck`: queued for the worker.
    pub(crate) fn ax_mode_check(&mut self, pid: i32, attribute: Attribute, full_nodes: usize) {
        let fixture = self.ax_modes.fixtures.get(&pid).copied();
        self.ax_modes.send(Job::Check { pid, attribute, full_nodes, fixture });
    }

    /// `Effect::AxModeWrite`: queued for the worker, in order. Its windows' moves turn it off
    /// around them while it is on, if its app animates them.
    pub(crate) fn ax_mode_write(&mut self, pid: i32, attribute: Attribute, on: bool, settle_ms: u64, moves: bool) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.ax_modes.writes.push((pid, on));
        }
        for hosted in self.hosted.values_mut().filter(|hosted| hosted.pid == pid) {
            hosted.ax_moves = (on && moves).then_some(attribute);
        }
        let fixture = self.ax_modes.fixtures.get(&pid).copied();
        self.ax_modes.send(Job::Write { pid, attribute, on, settle_ms, fixture });
    }

    /// Every tick: the worker's answers, as the system's news.
    pub(crate) fn take_ax_mode(&mut self, window: &Window, cx: &mut Context<Self>) {
        while let Ok(answer) = self.ax_modes.answers.try_recv() {
            let action = match answer {
                Answer::Checked { pid, already } => Action::AxModeChecked { pid, already },
                Answer::Filled { pid, filled } => Action::AxModeFilled { pid, filled },
            };
            self.dispatch(action, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// At a quit: the queue finishes, then every mode ottospace turned on goes off, before any
    /// window is given back (Chrome's moves animate with it on).
    pub(crate) fn ax_mode_quit(&mut self) {
        self.ax_modes.quitting.store(true, SeqCst);
        self.ax_modes.jobs = None;
        if let Some(worker) = self.ax_modes.worker.take() {
            let _ = worker.join();
        }
        for (pid, attribute) in self.model.ax_mode.ours() {
            if !self.ax_modes.fixtures.contains_key(&pid) {
                let _ = mac::write(pid, attribute, false);
                forget(pid);
            }
        }
    }

    /// The test-only `ax_mode_fixture`: `pane` (an `app_fixture` pane, with no window) as an
    /// Electron app's, its mode `already` on or not, its tree filling after a write or not.
    pub(crate) fn serve_ax_mode_fixture(
        &mut self,
        pane: PaneId,
        already: bool,
        filled: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<serde_json::Value, String> {
        let pid = FIXTURE_PID + pane as i32;
        self.ax_modes.fixtures.insert(pid, Fixture { already, filled });
        let frameworks = vec!["Electron Framework.framework".to_string()];
        self.dispatch(Action::AxFacts { pane, pid, frameworks }, Origin::System, window, cx);
        Ok(serde_json::json!({ "ok": true, "pid": pid }))
    }

    /// The accessibility icon in an app pane's header, while its app's mode is on: ottospace's
    /// (a click turns it off) or already someone's (a click does nothing). None with the flag off.
    pub(crate) fn ax_header(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = self.model.ax_mode.of_pane(pane).filter(|_| self.on(Feature::AxMode))?;
        if app.by == By::Checking {
            return None;
        }
        let ours = app.ours();
        let colour = if ours { theme::AGENT_SEE } else { theme::MUTED };
        let tip = ax_mode::tooltip(app);
        Some(
            div()
                .id(("ax-mode", pane as usize))
                .flex_none()
                .flex()
                .items_center()
                .px_1()
                .rounded_sm()
                .when(ours, |d| d.cursor_pointer().hover(|s| s.bg(rgb(theme::SELECTED))))
                .child(svg().path("icons/accessibility.svg").size(px(13.)).text_color(rgb(colour)))
                .child(self.controls.mark(icon_control(pane)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.ax_mode_off(pane, window, cx)))
                .into_any_element(),
        )
    }

    /// The user's click on the icon (`ax-mode:<pane>`): refused from anyone else, and said why.
    fn ax_mode_off(&mut self, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        let action = Action::AxModeOff { pane };
        if let Some(why) = self.model.refusal(&action, self.input) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.dispatch(action, self.input, window, cx);
        cx.notify();
    }

    /// A sneak label (or a click) on the icon. False: not it.
    pub(crate) fn click_ax_mode(&mut self, kind: &str, name: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        match (kind, name.parse::<PaneId>()) {
            ("ax-mode", Ok(pane)) => self.ax_mode_off(pane, window, cx),
            _ => return false,
        }
        true
    }
}
