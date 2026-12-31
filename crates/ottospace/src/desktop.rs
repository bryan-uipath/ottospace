//! Desktop tools: the desktop's windows, read for the core every two
//! seconds; the `windows` and `displays` requests; and placing, tiling,
//! undoing and opening apps for agents. A test run reads and moves none (`desktop_fixture` stands
//! for them), but an app-window run (`OTTOSPACE_HOST_ONLY`) its canary's. Design:
//! `docs/ai/desktop-tools.md`.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::agent_mode::{self, AppUse, ReadOf};
use ottospace_core::audit::Behind;
use ottospace_core::ax::{Frame, Node, Pick, Tree};
use ottospace_core::block::{self, Listed};
use ottospace_core::model::STALE_PASS;
use ottospace_core::model::desktop::{self, UseStep};
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::{Action, Effect, Origin};
use ottospace_mac::{ax_press, display};

use crate::agent_mode::{answered, picked, show_use};
use crate::pass::Pass;
use crate::{Workspace, control};

/// How often the windows are read again.
const READ_EVERY: Duration = Duration::from_secs(2);
/// While an opened app's window is waited for.
const READ_WAITING: Duration = Duration::from_millis(500);
/// How long the window server may take to list a window where it was moved.
const SHOWN_WITHIN: Duration = Duration::from_millis(500);

/// The reads of the desktop's windows.
#[derive(Default)]
pub(crate) struct Reads {
    /// When the last one started.
    last: Option<Instant>,
    /// One is on its way.
    busy: bool,
    /// Moves waiting their turn: one batch at a time, in the order sent (a place, then its undo).
    queue: VecDeque<(Vec<desktop::Move>, bool)>,
    moving: bool,
    /// The main window lets what is behind it draw (`sync_behind`).
    behind: bool,
}

/// The process whose windows a test run may read and move: none, but an app-window run's canary.
/// Outside a test run, every one.
pub(crate) fn movable(host_only: Option<i32>) -> Option<Option<i32>> {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => host_only.map(Some),
        None => Some(None),
    }
}

/// Whether the window server lists each window where `moves` sent it.
fn shown(moves: &[desktop::Move]) -> bool {
    let windows = ottospace_mac::on_screen::windows();
    moves.iter().all(|m| windows.iter().any(|w| w.id == m.window && desktop::near(w.frame, m.frame)))
}

/// Window `id`, at `frame`, for the user's audit: never brings up macOS's Screen Recording prompt.
fn audit_shot(id: u32, frame: Frame, real: bool) -> crate::audit::Shot {
    if !real {
        return crate::agent_mode::window_png(id, frame, real);
    }
    if !ottospace_mac::capture::allowed() {
        return Err("Taloplex has no Screen Recording".to_string());
    }
    // macOS's capture may not answer for a minute: an act does not wait that long.
    let (made, picture) = std::sync::mpsc::channel();
    std::thread::spawn(move || made.send(crate::agent_mode::window_png(id, frame, real)));
    picture.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| Err("macOS did not give one in time".into()))
}

/// Where window `id` is in `listed` (front to back), and what is over it.
fn seen_in(listed: &[(u32, Frame)], id: u32) -> Option<desktop::Seen> {
    let at = listed.iter().position(|(of, _)| *of == id)?;
    Some(desktop::Seen { frame: listed[at].1, over: listed[..at].iter().map(|(_, frame)| *frame).collect() })
}

/// As `seen_in`, on the screen now; none while it is locked. `displays`: their usable areas. `acting`: the Dock, a
/// menu and a notification are over it too. `main`: a window that covers nothing. `clear`: ottospace's own
/// see-through panel, no cover for what is only seen or drawn; an act never lands under it, words may be there.
fn seen_on_screen(
    id: u32,
    (main, clear): (Option<u32>, Option<Frame>),
    displays: &[Frame],
    acting: bool,
) -> Option<desktop::Seen> {
    if ottospace_mac::auth::system_in_front() {
        return None;
    }
    let own = std::process::id() as i32;
    let strip = |w: &Listed| w.pid == own && w.layer > 0 && clear == Some(w.frame);
    let over =
        |w: &Listed| !strip(w) && if acting { block::hides(w, own, displays) } else { block::solid(w, displays) };
    let windows = ottospace_mac::on_screen::windows().into_iter().filter(|w| Some(w.id) != main);
    let over: Vec<_> = windows.filter(|w| w.id == id || over(w)).map(|w| (w.id, w.frame)).collect();
    seen_in(&over, id)
}

impl Workspace {
    /// Reads the desktop's windows when it is time, off this thread, and tells the core when they
    /// changed (or an opened app's placement waits on them). Never in a test run.
    pub(crate) fn poll_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let every = if self.model.desktop().waits() { READ_WAITING } else { READ_EVERY };
        let due = self.desktop.last.is_none_or(|at| at.elapsed() >= every);
        let Some(only) = movable(self.host_only) else { return };
        if !due || self.desktop.busy {
            return;
        }
        self.desktop.last = Some(Instant::now());
        self.desktop.busy = true;
        // The Dock moved or resized: no display changed, but where windows go did.
        let told = self.displays_told.as_ref().map(|(told, _)| told);
        if !self.displays_made_up && told.is_some_and(|told| *told != display::list()) {
            self.displays_changed.get_or_insert_with(Instant::now);
        }
        let (skip, titled) = self.desktop_skip_titled();
        let read = cx.background_executor().spawn(async move {
            ottospace_mac::on_screen::desktop(&skip, only, |app| titled.iter().any(|t| t == app))
        });
        cx.spawn_in(window, async move |this, cx| {
            let windows = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.desktop.busy = false;
                // A move ran meanwhile (its end clears `last`): these frames may be from before or midway.
                if this.desktop.moving || this.desktop.last.is_none() {
                    return;
                }
                let changed = !this.model.desktop().reads(&windows);
                if changed || this.model.desktop().waits() {
                    this.dispatch(Action::DesktopWindows { windows }, Origin::System, window, cx);
                }
                this.side_rail_covered(window, cx);
                this.side_rail_looks(window, cx);
            });
        })
        .detach();
    }

    /// The main window lets what it covers draw on while an agent works there (`Model::keeps_behind`); the
    /// Curtain's windows do so as they draw.
    pub(crate) fn sync_behind(&mut self, window: &Window) {
        let want = self.model.keeps_behind();
        if want == self.desktop.behind {
            return;
        }
        if let Some(view) = crate::ns_view(window) {
            self.desktop.behind = want;
            // SAFETY: GPUI's own view, on the main thread.
            unsafe { ottospace_mac::window::let_behind_draw(view, want) };
        }
    }

    /// The windows a read passes over (ottospace's hosted ones are its panes', not the desktop's),
    /// and the apps whose titles it reads.
    fn desktop_skip_titled(&self) -> (Vec<u32>, Vec<String>) {
        (self.hosted.values().map(|hosted| hosted.window_id).collect(), self.model.titled_apps())
    }

    /// Moves each window as the core said, off this thread, a batch at a time in the order sent;
    /// in a test run only the canary's (its other windows are made up: a pid there may be a real
    /// app's). The next read follows at once.
    pub(crate) fn move_windows(&mut self, mut moves: Vec<desktop::Move>, by_user: bool, cx: &mut Context<Self>) {
        let Some(only) = movable(self.host_only) else { return };
        moves.retain(|m| only.is_none_or(|pid| m.pid == pid));
        self.desktop.queue.push_back((moves, by_user));
        self.move_next(cx);
    }

    /// The next batch of moves, once the one before is done.
    fn move_next(&mut self, cx: &mut Context<Self>) {
        if self.desktop.moving {
            return;
        }
        let Some((moves, by_user)) = self.desktop.queue.pop_front() else { return };
        self.desktop.moving = true;
        let moved = cx.background_executor().spawn(async move {
            let mut refused = false;
            for m in &moves {
                if let Err(why) = ottospace_mac::on_screen::place(m.pid, m.window, m.frame, by_user) {
                    // A splash gone meanwhile refused nothing.
                    refused |= why != ottospace_mac::on_screen::Refused::Gone;
                    crate::event_log::event(
                        "window_move_failed",
                        serde_json::json!({ "window": m.window, "why": why.to_string() }),
                    );
                }
            }
            // The window server lists a move late, even one whose call timed out: read before then, the
            // old frame would pass for the user's own move, and refuse an undo.
            let until = Instant::now() + SHOWN_WITHIN;
            while !shown(&moves) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            refused
        });
        cx.spawn(async move |this, cx| {
            let refused = moved.await;
            let _ = this.update(cx, |this, cx| {
                (this.desktop.last, this.desktop.moving) = (None, false);
                if refused && by_user {
                    this.broke("The app would not let its window be moved".into());
                }
                this.move_next(cx);
            });
        })
        .detach();
    }

    /// Opens an app for the core, by its name or bundle id: in front if `front` (the user asked),
    /// else behind the window in front (`open -g`); never in a test run. A name with a `/` or a leading `-` is no app's: never a path or a flag.
    pub(crate) fn open_desktop_app(&mut self, app: String, front: bool, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() || app.contains('/') || app.starts_with('-') {
            return;
        }
        // By name (`Slack`, `iTerm.app`), else as a bundle id (`com.tinyspeck.slackmacgap`).
        let flags: &[&str] = if front { &[] } else { &["-g"] };
        cx.background_executor()
            .spawn(async move {
                let open = |by: &str| {
                    std::process::Command::new("/usr/bin/open")
                        .args(flags)
                        .args([by, &app])
                        .stderr(std::process::Stdio::null())
                        .status()
                };
                if !open("-a").is_ok_and(|s| s.success()) && !open("-b").is_ok_and(|s| s.success()) {
                    crate::event_log::event("app_open_failed", serde_json::json!({ "by": "-a -b" }));
                }
            })
            .detach();
    }

    /// An agent's place, tile, undo or open (`pass`: who asks): refused as the core would, else
    /// carried out; the reply names each window moved and its frame.
    pub(crate) fn serve_desktop_act(
        &mut self,
        action: Result<Action, &'static str>,
        pass: Option<&crate::pass::Pass>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> String {
        if self.caller(pass) == Caller::Unknown {
            return control::error(STALE_PASS);
        }
        let action = match action {
            Ok(action) => action,
            Err(why) => return control::error(why),
        };
        self.read_front_now(window, cx);
        if let Some(why) = self.model.refusal(&action, Origin::Socket) {
            return control::error(why);
        }
        let effects = self.dispatch(action, Origin::Socket, window, cx);
        let moves: Vec<_> = (effects.iter())
            .flat_map(|e| match e {
                Effect::MoveWindows { moves, .. } => moves.as_slice(),
                _ => &[],
            })
            .map(|m| serde_json::json!({ "window": m.window, "frame": m.frame }))
            .collect();
        serde_json::json!({ "ok": true, "moves": moves }).to_string()
    }

    /// Reads the desktop again, here, if the window the user is in changed since the last read (up
    /// to two seconds old): an agent never moves the window the user just went to.
    fn read_front_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(only) = movable(self.host_only) else { return };
        let (skip, _) = self.desktop_skip_titled();
        let front = ottospace_mac::on_screen::front_window(&skip).map(|w| w.id).filter(|id| {
            let pid = self.model.desktop().windows().iter().find(|w| w.id == *id).map(|w| w.pid);
            only.is_none_or(|only| pid == Some(only))
        });
        let known = self.model.desktop().windows().iter().find(|w| w.front).map(|w| w.id);
        if front != known {
            self.read_desktop_now(window, cx);
        }
    }

    /// A window is on its way: a read may say its frame midway.
    pub(crate) fn desktop_moving(&self) -> bool {
        self.desktop.moving
    }

    /// Reads the desktop's windows here and now: which of an app's is in front, or whether it has any.
    pub(crate) fn read_desktop_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(only) = movable(self.host_only) else { return };
        let (skip, titled) = self.desktop_skip_titled();
        let windows = ottospace_mac::on_screen::desktop(&skip, only, |app| titled.iter().any(|t| t == app));
        self.dispatch(Action::DesktopWindows { windows }, Origin::System, window, cx);
    }

    /// The `windows` request, for `caller`: what the core holds, never a read of its own.
    pub(crate) fn windows_reply(&self, caller: Caller) -> String {
        let view = self.model.windows_view(caller);
        view.map_or_else(control::error, |v| serde_json::json!({ "ok": true, "windows": v }).to_string())
    }

    /// Reads the desktop's windows with their titles, off this thread, for a command of the user's `config.ts`; in a
    /// test run the made-up ones, but in an app-window run the canary's.
    pub(crate) fn windows_lister(&self) -> Box<dyn Fn() -> Vec<desktop::Listed> + Send> {
        let hosted = self.config_ts.hosted.clone();
        match movable(self.host_only) {
            Some(only) => Box::new(move || {
                let skip = hosted.lock().unwrap_or_else(|held| held.into_inner()).clone();
                ottospace_mac::on_screen::listed(&skip, only)
            }),
            None => {
                let made_up: Vec<desktop::Listed> =
                    self.model.desktop().windows().iter().cloned().map(Into::into).collect();
                Box::new(move || made_up.clone())
            }
        }
    }

    /// Where window `id` is now and what is over it, front to back; in a test run by its made-up windows, but
    /// the canary's in an app-window run. None: not on screen, or the screen is locked. `acting`: as
    /// `seen_on_screen`'s. `past`: a read's or act's, whose main window covers nothing under the Curtain or filling its display.
    pub(crate) fn seen(&self, id: u32, acting: bool, past: Option<&Window>) -> Option<desktop::Seen> {
        if movable(self.host_only).is_some() {
            let main = past.and_then(|window| self.past(window));
            let clear = if acting { None } else { self.side_rail_clear() };
            return seen_on_screen(id, (main, clear), &self.usable_displays(), acting);
        }
        let listed: Vec<_> = self.model.desktop().windows().iter().map(|w| (w.id, w.frame)).collect();
        seen_in(&listed, id)
    }

    /// Taloplex's main window, while a read or act looks past it.
    fn past(&self, window: &Window) -> Option<u32> {
        self.model.looks_behind().then(|| crate::comment::own_window(window)).flatten()
    }

    /// What hides window `id` from the user (its control at `on`, for an act): the Curtain, or Taloplex filling the
    /// display it is on. Not one over Taloplex, or on another display.
    pub(crate) fn window_behind(&self, id: u32, on: Option<Frame>, window: &Window) -> Option<Behind> {
        let displays = self.model.display_areas();
        let frames: Vec<Frame> = displays.iter().map(|(frame, _)| *frame).collect();
        let shows = |past| {
            self.seen(id, on.is_some(), past).is_some_and(|seen| match on {
                Some(at) => desktop::act_shows(&seen, at, &displays),
                None => desktop::in_view(&seen, &frames),
            })
        };
        let behind = self.model.hidden_behind()?;
        (behind == Behind::Curtain || shows(Some(window)) && !shows(None)).then_some(behind)
    }

    fn usable_displays(&self) -> Vec<Frame> {
        self.model.displays().iter().map(|d| d.usable()).collect()
    }

    /// `window_read`: a desktop window's accessibility tree, for the task the user let see its app, while the
    /// window is in view, as it starts and as it ends. Read off this thread; nothing moves or takes the keyboard.
    pub(crate) fn serve_window_read(
        &mut self,
        id: u32,
        pass: Option<Pass>,
        (limits, pick): ((Option<usize>, Option<usize>), Pick),
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (at, caller) = (crate::now_ms(), self.caller(pass.as_ref()));
        let may = pick.check().and_then(|()| {
            self.model.window_turn(caller, (id, AppUse::Read), self.seen(id, false, Some(window)).as_ref(), at)
        });
        let task = match may {
            Ok(task) => task,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    self.window_used(task, (id, AppUse::Read), UseStep::Refused(why.clone()), window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        self.window_used(task, (id, AppUse::Read), UseStep::Started, window, cx);
        let listed = self.model.desktop().windows().iter().find(|w| w.id == id);
        let (app, name) = listed.map(|w| (w.app.clone(), w.name.clone())).unzip();
        let listed = listed.map(|w| (w.pid, w.frame));
        // A test run asks no app of the user's, only its canary: a made-up window's tree is empty.
        let only = movable(self.host_only);
        let (pick, (depth, nodes)) = picked(pick, limits);
        let real = listed.is_some_and(|(pid, _)| only.is_some_and(|only| only.is_none_or(|only| only == pid)));
        // The window about as it was read, for the user's audit alone: the agent does not wait for it.
        let picture = cx.background_executor().spawn(async move {
            let (_, frame) = listed.ok_or(desktop::NO_WINDOW)?;
            audit_shot(id, frame, real)
        });
        let read = cx.background_executor().spawn(async move {
            let (pid, frame) = listed.ok_or(desktop::NO_WINDOW)?;
            match real {
                true => crate::ax_debug::read_within(pid, id, depth, nodes),
                false => Ok((frame, 0., Tree { root: Node::default(), count: 1, truncated: Default::default() })),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let ended = this.update_in(cx, |this, window, cx| {
                let caller = this.caller(pass.as_ref());
                let still = this.model.window_may(caller, id, this.seen(id, false, Some(window)).as_ref());
                let answer = still.and(read).and_then(|mut read| {
                    if let Some((pid, _)) = listed {
                        this.looks.window_read(id, task, pid, read.0, &mut read.2);
                    }
                    let head = serde_json::json!({ "ok": true, "pane": null, "id": id });
                    answered(head, Some(task), read, (None, None), pick)
                });
                let step = answer.as_ref().err().map_or(UseStep::Served, |why| UseStep::Refused(why.clone()));
                let at = this.window_used(task, (id, AppUse::Read), step, window, cx);
                // Kept before its picture is there: a quit in between loses no step.
                let served = answer.is_ok().then_some(at);
                let behind = this.window_behind(id, None, window);
                if served.is_some() {
                    this.audit(task, (id, AppUse::Read, at, behind), name.clone(), None, None, cx);
                }
                let _ = reply.send(answer.unwrap_or_else(|why| control::error(&why)));
                served.map(|at| (at, behind))
            });
            let Ok(Some((at, behind))) = ended else { return };
            let picture = picture.await;
            let shown = this.update(cx, |this, cx| {
                // The user may have set its app to Off meanwhile.
                let stays = app.is_some_and(|app| this.model.window_picture_stays(&app));
                let picture = if stays { picture } else { Err("its app was set to Off".into()) };
                this.audit(task, (id, AppUse::Read, at, behind), name, None, Some(picture.clone()), cx);
                picture.ok()
            });
            if let Ok(Some(png)) = shown {
                show_use(&this, cx, (task, agent_mode::NO_PANE, at), ReadOf::Window(id), png).await;
            }
        })
        .detach();
    }

    /// Tells the core how far `task`'s use (`what`) of window `id` is, and draws its cursor there: when, its row's time.
    pub(crate) fn window_used(
        &mut self,
        task: TaskId,
        (id, what): (u32, AppUse),
        step: UseStep,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let at = self.looks.used_at();
        let told = if let UseStep::Acted { asked, .. } = &step { *asked } else { at };
        // A refusal is in the user's audit from here; what is served, from where its picture is.
        if let UseStep::Refused(why) = &step {
            let name = self.model.desktop().windows().iter().find(|w| w.id == id).map(|w| w.name.clone());
            let behind = self.window_behind(id, None, window);
            self.audit(task, (id, what, at, behind), name, Some(why.clone()), None, cx);
        }
        let used = Action::WindowUsed { task, window: id, what, step, at };
        self.dispatch(used, Origin::System, window, cx);
        self.ghost_windows(cx);
        told
    }

    /// `window_press` (`value` none) and `window_set`: a control of the task's last `window_read` of desktop
    /// window `id`, found again and checked off this thread, then pressed or its value set, if the
    /// core lets it (`Model::window_act_may`) as it is asked and, by what is on screen, right before. One act a
    /// window at a time; no focus, no key, nothing raised. The user's audit has the window right before and after it,
    /// which the reply waits for: the agent's next act is not in this one's picture.
    pub(crate) fn serve_window_act(
        &mut self,
        id: u32,
        reference: u64,
        value: Option<String>,
        status: Option<String>,
        pass: Option<Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // The list may be two seconds old: the user may have gone into the window since.
        self.read_front_now(window, cx);
        let what = if value.is_some() { AppUse::Set } else { AppUse::Press };
        let caller = self.caller(pass.as_ref());
        let may = |this: &Self| {
            let seen = this.seen(id, true, Some(window));
            let task = this.model.window_may(caller, id, seen.as_ref())?;
            if this.looks.window_acting.contains_key(&id) {
                return Err(format!("an act on window {id} is still running: try again in a moment"));
            }
            let (pid, target) = this.looks.window_target((id, task), reference, what, value.as_deref())?;
            this.model.window_act_may(caller, id, seen.as_ref(), target.at, crate::now_ms())?;
            let same = this.model.desktop().windows().iter().any(|w| w.id == id && w.pid == pid);
            // A test run presses nothing of the user's: only its canary's.
            if !same || movable(this.host_only).is_none_or(|only| only.is_some_and(|only| only != pid)) {
                return Err(desktop::NO_WINDOW.into());
            }
            Ok((task, pid, target))
        };
        let (task, pid, target) = match may(self) {
            Ok(got) => got,
            Err(why) => {
                if let Caller::Task(task) = caller {
                    self.window_used(task, (id, what), UseStep::Refused(why.clone()), window, cx);
                }
                return drop(reply.send(control::error(&why)));
            }
        };
        let gate = Arc::new(AtomicBool::new(true));
        let unseen = self.model.looks_behind();
        self.looks.window_acting.insert(id, (gate.clone(), unseen));
        let (at, typed) = (target.at, value.clone());
        let (usable, displays) = (self.usable_displays(), self.model.display_areas());
        let (skip, _) = self.desktop_skip_titled();
        let main = self.past(window);
        let mut audit = self.audit_act(task, (id, what), &target, value.clone(), window);
        let asked = audit.as_ref().map_or_else(|| self.looks.used_at(), |(_, step)| step.at);
        let acted = cx.background_executor().spawn(async move {
            // The screen now, not as last polled.
            let user_in = move |frame: Frame| {
                let front = ottospace_mac::on_screen::front_window(&skip);
                front.is_some_and(|front| desktop::users((front.id, front.pid, front.frame), (id, pid, frame)))
            };
            let listed = move || ottospace_mac::on_screen::windows().into_iter().find(|w| w.id == id).map(|w| w.frame);
            let (user_in_after, gate_after) = (user_in.clone(), gate.clone());
            // Finding the control took a moment: the screen is asked again, last.
            let still = move |now: Frame| {
                let shows = |seen: desktop::Seen| {
                    let at = Frame { x: now.x - seen.frame.x, y: now.y - seen.frame.y, ..now };
                    !user_in(seen.frame) && desktop::act_shows(&seen, at, &displays)
                };
                seen_on_screen(id, (main, None), &usable, true).is_some_and(shows) && gate.load(Ordering::SeqCst)
            };
            // Its size may have changed since the list was read.
            if let (Some((_, step)), Some(now)) = (&mut audit, listed()) {
                step.control.iter_mut().for_each(|control| control.of = [now.w, now.h]);
            }
            let shot = move || audit_shot(id, listed().ok_or(desktop::NO_WINDOW)?, true);
            // An act may close its window: that is not the user's doing.
            let taken = move || {
                let Some(frame) = listed() else { return Some(desktop::NO_WINDOW.to_string()) };
                let theirs = user_in_after(frame)
                    || !gate_after.load(Ordering::SeqCst)
                    || ottospace_mac::auth::system_in_front();
                theirs.then(|| "the user is in the window, its app's level changed, or the Curtain came or went".into())
            };
            let press = move || {
                let act = value.as_deref().map_or(ax_press::Act::Press, ax_press::Act::Set);
                ax_press::act(pid, id, &target.path, (target.role.as_str(), at), act, still)
            };
            crate::audit::around(audit, unseen, shot, press, taken)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (done, rest) = acted.await;
            let failed = done.err();
            // Its cursor as it acts, as on a pane; the reply after the second picture.
            let used = this.update_in(cx, |this, window, cx| {
                let [x, y, w, h] = [at.x, at.y, at.w, at.h].map(|v| v as f32);
                let target = Some(ottospace_core::Rect { x, y, w, h });
                let step = UseStep::Acted { asked, target, typed, status, failed: failed.clone() };
                this.window_used(task, (id, what), step, window, cx)
            });
            let used = used.ok().filter(|_| failed.is_none());
            let after = cx.background_executor().spawn(async move { rest() }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.steps_tell(task, cx);
                this.looks.window_acting.remove(&id);
                let done = if what == AppUse::Set { "set" } else { "press" };
                let answer = match failed {
                    None => serde_json::json!({ "ok": true, "id": id, "task": task, "done": done }).to_string(),
                    Some(why) => control::error(&why),
                };
                let _ = reply.send(answer);
            });
            // What it left there, for the user: the agent does not wait for it.
            if let (Some(at), Some(png)) = (used, after) {
                show_use(&this, cx, (task, agent_mode::NO_PANE, at), ReadOf::Window(id), png).await;
            }
        })
        .detach();
    }

    /// The `displays` request, and where ottospace's window is (none off every display).
    pub(crate) fn displays_reply(&self, window: &Window, cx: &gpui::App) -> String {
        let frame = window.display(cx).map(|_| ottospace_mac::recovery::to_frame(crate::own_frame(window, cx)));
        let own = frame.map(|frame| serde_json::json!({ "display": self.model.display_under(frame), "frame": frame }));
        let v = self.model.displays_view();
        serde_json::json!({ "ok": true, "displays": v, "ottospace": own }).to_string()
    }
}
