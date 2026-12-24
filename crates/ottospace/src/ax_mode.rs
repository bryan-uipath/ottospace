//! The extended accessibility mode in the shell (`ottospace_core::ax_mode`): a hosted window's
//! facts, the checks and writes the core asks for (on one worker thread, so a write off never
//! overtakes the write on before it), the crash record `<home>/ax_mode.json`, and the icon in an
//! app pane's header. When to write is the core's.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::{AnyElement, AnyView, Context, Window, div, prelude::*, px, svg};
use ottospace_core::ax_mode::{self, Attribute, By, Entry};
use ottospace_core::{Action, PaneId, theme};
use ottospace_core::{Effect, Origin};
use ottospace_mac::ax_mode as mac;

use crate::look::rgb;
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
    Check { pid: i32, check: u64, attribute: Attribute, count: bool, fixture: Option<Fixture> },
    Write { pid: i32, attribute: Attribute, on: bool, settle_ms: u64, fixture: Option<Fixture> },
}

/// The worker's answers, taken each tick as the system's. `wrote`: the write on was made (its
/// record kept first), so moves of its windows may turn it off around them.
enum Answer {
    Checked {
        pid: i32,
        check: u64,
        already: bool,
    },
    /// `nodes`: its main window's before the write and at the watch's end; `ms`: the watch's length.
    Filled {
        pid: i32,
        filled: bool,
        wrote: bool,
        nodes: [usize; 2],
        ms: u64,
    },
}

/// A write on made, its tree watched until it fills or `ends`. Beside the queue, never holding it:
/// the pointer going over another app is no end of this one's (its page would be read too soon).
struct Watch {
    pid: i32,
    before: usize,
    started: Instant,
    ends: Instant,
}

/// Between two looks at the trees watched.
const LOOK: Duration = Duration::from_millis(250);

/// A tree with its page in it and not growing is done by now: Chrome may have kept it from the last time.
const STAYS: Duration = Duration::from_millis(2300);

impl Watch {
    /// One look at its tree: the answer once it filled, or its time is over.
    fn look(&self) -> Option<Answer> {
        let (now, built) = mac::look(self.pid).unwrap_or((self.before, false));
        let filled = ax_mode::filled(self.before, now);
        let waited = self.started.elapsed();
        let over = filled || Instant::now() >= self.ends || (built && waited >= STAYS);
        let (nodes, ms) = ([self.before, now], waited.as_millis() as u64);
        over.then_some(Answer::Filled { pid: self.pid, filled, wrote: true, nodes, ms })
    }
}

/// The worker, its queue and its answers; the test run's fixtures and the writes asked for.
pub(crate) struct AxModes {
    jobs: Option<Sender<Job>>,
    answers: Receiver<Answer>,
    worker: Option<JoinHandle<()>>,
    /// Set at a quit: trees still watched are not looked at again, so the quit is not held.
    quitting: Arc<AtomicBool>,
    /// Processes whose write on was not made (its record could not be kept): their write off is
    /// not made either.
    unwritten: Arc<Mutex<HashSet<i32>>>,
    /// The attribute of each process whose app animates moves with its mode on: set once its write
    /// on is made and recorded, so a park or move turns it off around it.
    moves_asked: HashMap<i32, Attribute>,
    pub(crate) moves: HashMap<i32, Attribute>,
    fixtures: HashMap<i32, Fixture>,
    /// Test runs only: each write asked for, as `(pid, on)`, counted in the state's `counts.ax_mode_ons` and `ax_mode_offs`.
    pub(crate) writes: Vec<(i32, bool)>,
}

impl Default for AxModes {
    fn default() -> Self {
        let (jobs, queue) = channel::<Job>();
        let (tell, answers) = channel();
        let quitting = Arc::new(AtomicBool::new(false));
        let unwritten = Arc::new(Mutex::new(HashSet::new()));
        let (stop, skipped) = (quitting.clone(), unwritten.clone());
        let worker = std::thread::Builder::new()
            .name("ax-mode".into())
            .spawn(move || {
                let mut watched: Vec<Watch> = Vec::new();
                let mut next = Instant::now();
                loop {
                    let job = match watched.is_empty() {
                        true => queue.recv().map_err(|_| RecvTimeoutError::Disconnected),
                        false => queue.recv_timeout(next.saturating_duration_since(Instant::now())),
                    };
                    match job {
                        Ok(job) => {
                            // Written again, on or off: its old watch says nothing.
                            if let Job::Write { pid, .. } = &job {
                                watched.retain(|watch| watch.pid != *pid);
                            }
                            if let Some(answer) = run(job, &mut watched, &skipped) {
                                let _ = tell.send(answer);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    // Looked at when due, however many jobs come.
                    if Instant::now() < next {
                        continue;
                    }
                    watched.retain(|watch| {
                        // A quit is not held by a slow app.
                        let answer = (!stop.load(SeqCst)).then(|| watch.look()).flatten();
                        answer.is_none_or(|answer| {
                            let _ = tell.send(answer);
                            false
                        })
                    });
                    next = Instant::now() + LOOK;
                }
            })
            .ok();
        let (moves_asked, moves, fixtures) = (HashMap::new(), HashMap::new(), HashMap::new());
        Self {
            jobs: Some(jobs),
            answers,
            worker,
            quitting,
            unwritten,
            moves_asked,
            moves,
            fixtures,
            writes: Vec::new(),
        }
    }
}

impl AxModes {
    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

/// One job, off the UI thread. A write on is made only once its record is kept, and a write off
/// forgets it after (unless Accessibility was refused: it is left for the next try), so a crash
/// between them leaves it to the guardian. A write on made is `watched`: its answer comes later.
fn run(job: Job, watched: &mut Vec<Watch>, unwritten: &Mutex<HashSet<i32>>) -> Option<Answer> {
    match job {
        Job::Check { pid, check, fixture: Some(fixture), .. } => {
            Some(Answer::Checked { pid, check, already: fixture.already })
        }
        Job::Check { pid, check, attribute, count, fixture: None } => {
            Some(Answer::Checked { pid, check, already: mac::already(pid, attribute, count) })
        }
        Job::Write { pid, on: true, fixture: Some(fixture), .. } => {
            Some(Answer::Filled { pid, filled: fixture.filled, wrote: true, nodes: [0, 0], ms: 0 })
        }
        Job::Write { fixture: Some(_), .. } => None,
        Job::Write { pid, attribute, on: true, settle_ms, fixture: None } => {
            let before = mac::look(pid).map_or(0, |(nodes, _)| nodes);
            if !remember(pid, attribute) {
                if let Ok(mut unwritten) = unwritten.lock() {
                    unwritten.insert(pid);
                }
                return Some(Answer::Filled { pid, filled: false, wrote: false, nodes: [before, before], ms: 0 });
            }
            let started = Instant::now();
            let _ = mac::write(pid, attribute, true);
            watched.push(Watch { pid, before, started, ends: started + Duration::from_millis(settle_ms) });
            None
        }
        Job::Write { pid, attribute, on: false, fixture: None, .. } => {
            write_off(pid, attribute, unwritten);
            None
        }
    }
}

/// Writes `pid`'s mode off and forgets its record, unless its write on was never made.
fn write_off(pid: i32, attribute: Attribute, unwritten: &Mutex<HashSet<i32>>) {
    if unwritten.lock().is_ok_and(|mut unwritten| unwritten.remove(&pid)) {
        return;
    }
    if mac::turn_off(pid, attribute) {
        forget(pid);
    }
}

fn read_record(home: &std::path::Path) -> Vec<Entry> {
    fs::read_to_string(home.join(RECORD)).map(|text| ax_mode::parse(&text)).unwrap_or_default()
}

/// Changes the record under the lock. False: it could not be locked or written (a full disk).
fn change_record(change: impl FnOnce(&mut Vec<Entry>)) -> bool {
    let mut kept = false;
    give_back::locked(|home| {
        let mut entries = read_record(home);
        let before = entries.clone();
        change(&mut entries);
        kept = entries == before
            || config::write_private(home, RECORD, ottospace_core::restore::to_text(&entries).as_bytes()).is_ok();
    });
    kept
}

/// Keeps a record of the write on about to be made. False: it could not, and none is made. A test
/// run that names no folder keeps none, and writes only to the canary.
fn remember(pid: i32, attribute: Attribute) -> bool {
    let Some(started) = ottospace_mac::process::started(pid) else { return false };
    if config::get().home.is_none() {
        return true;
    }
    change_record(|entries| {
        entries.retain(|entry| !(entry.owner == give_back::me() && entry.pid == pid));
        entries.push(Entry { owner: give_back::me(), pid, started, attribute });
    })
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
/// next start), while the process that started then still runs, and forgets it. A process gone,
/// or one with its pid since, is another's: nothing is written. Only `only`'s, if named (a test's canary).
pub(crate) fn reset_left(only: Option<i32>, ended: impl Fn(&Entry) -> bool) {
    change_record(|entries| {
        entries.retain(|entry| {
            if entry.owner == give_back::me() || !ended(entry) || only.is_some_and(|only| only != entry.pid) {
                return true;
            }
            if ottospace_mac::process::started(entry.pid) == Some(entry.started) {
                return !mac::turn_off(entry.pid, entry.attribute);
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
                true => vec![ax_mode::ELECTRON_FRAMEWORK.to_string()],
                false => cx.background_executor().spawn(async move { mac::frameworks(pid) }).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::AxFacts { pane, pid, frameworks }, Origin::System, window, cx);
            });
        })
        .detach();
    }

    /// `Effect::AxModeCheck`: queued for the worker.
    pub(crate) fn ax_mode_check(&mut self, pid: i32, check: u64, attribute: Attribute, count: bool) {
        let fixture = self.ax_modes.fixtures.get(&pid).copied();
        self.ax_modes.send(Job::Check { pid, check, attribute, count, fixture });
    }

    /// The accessibility checks and writes among `effects` (from outside `dispatch`: a flag turned
    /// on or off, `SetFeatures`).
    pub(crate) fn ax_mode_effects(&mut self, effects: &[Effect]) {
        for effect in effects {
            match *effect {
                Effect::AxModeWrite { pid, attribute, on, settle_ms, animates_moves } => {
                    self.ax_mode_write(pid, attribute, on, settle_ms, animates_moves)
                }
                Effect::AxModeCheck { pid, check, attribute, count } => {
                    self.ax_mode_check(pid, check, attribute, count)
                }
                _ => {}
            }
        }
    }

    /// `Effect::AxModeWrite`: queued for the worker, in order. If its app animates moves, its
    /// windows' moves turn it off around them, once the worker has made (and recorded) the write
    /// on; at a write off, at once.
    pub(crate) fn ax_mode_write(&mut self, pid: i32, attribute: Attribute, on: bool, settle_ms: u64, moves: bool) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.ax_modes.writes.push((pid, on));
        }
        match on && moves {
            true => drop(self.ax_modes.moves_asked.insert(pid, attribute)),
            false => {
                self.ax_modes.moves_asked.remove(&pid);
                self.set_ax_moves(pid, None);
            }
        }
        let fixture = self.ax_modes.fixtures.get(&pid).copied();
        self.ax_modes.send(Job::Write { pid, attribute, on, settle_ms, fixture });
    }

    /// Whether `pid`'s windows turn its mode off around their moves, for each hosted one and any to come.
    fn set_ax_moves(&mut self, pid: i32, moves: Option<Attribute>) {
        match moves {
            Some(attribute) => drop(self.ax_modes.moves.insert(pid, attribute)),
            None => drop(self.ax_modes.moves.remove(&pid)),
        }
        for hosted in self.hosted.values_mut().filter(|hosted| hosted.pid == pid) {
            hosted.ax_moves = moves;
        }
    }

    /// Every tick: the worker's answers, as the system's news.
    pub(crate) fn take_ax_mode(&mut self, window: &Window, cx: &mut Context<Self>) {
        while let Ok(answer) = self.ax_modes.answers.try_recv() {
            let action = match answer {
                Answer::Checked { pid, check, already } => Action::AxModeChecked { pid, check, already },
                Answer::Filled { pid, filled, wrote, nodes: [before, after], ms } => {
                    // Only a write made was watched.
                    if wrote {
                        let fields =
                            serde_json::json!({ "filled": filled, "before": before, "after": after, "ms": ms });
                        crate::event_log::event("ax_mode_fill", fields);
                    }
                    // Made and recorded: from now its moves bracket it, if asked and still on.
                    if let Some(attribute) = self.ax_modes.moves_asked.get(&pid).copied().filter(|_| wrote) {
                        self.set_ax_moves(pid, Some(attribute));
                    }
                    Action::AxModeFilled { pid, filled }
                }
            };
            self.dispatch(action, Origin::System, window, cx);
            // Comment mode's panel says whether the app builds.
            self.comment_drawn(cx);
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
                write_off(pid, attribute, &self.ax_modes.unwritten);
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
        let frameworks = vec![ax_mode::ELECTRON_FRAMEWORK.to_string()];
        self.dispatch(Action::AxFacts { pane, pid, frameworks }, Origin::System, window, cx);
        Ok(serde_json::json!({ "ok": true, "pid": pid }))
    }

    /// A test run's made-up process `pid` (`comment_fixture`): its mode off, its tree filling
    /// after the write; nothing is written to it.
    pub(crate) fn ax_mode_fake(&mut self, pid: i32) {
        self.ax_modes.fixtures.insert(pid, Fixture { already: false, filled: true });
    }

    /// The accessibility icon in an app pane's header, while its app's mode is on: ottospace's
    /// (a click turns it off) or already someone's (a click does nothing).
    pub(crate) fn ax_header(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let app = self.model.ax_mode.of_pane(pane)?;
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
                .when(ours, |d| {
                    d.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| this.ax_mode_off(pane, window, cx)))
                })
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
