//! Desktop tools (`desktop_tools` flag): the desktop's windows, read for the core every two
//! seconds while the flag is on; the `windows` and `displays` requests; and placing, tiling,
//! undoing and opening apps for agents. A test run reads and moves none (`desktop_fixture` stands
//! for them), but an app-window run (`OTTOSPACE_HOST_ONLY`) its canary's. Design:
//! `docs/ai/desktop-tools.md`.

use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::ax::Frame;
use ottospace_core::features::Feature;
use ottospace_core::model::{STALE_PASS, desktop};
use ottospace_core::tasks::Caller;
use ottospace_core::{Action, Effect, Origin};
use ottospace_mac::display;

use crate::{Workspace, control};

/// How often the windows are read again.
const READ_EVERY: Duration = Duration::from_secs(2);

/// The reads of the desktop's windows.
#[derive(Default)]
pub(crate) struct Reads {
    /// When the last one started.
    last: Option<Instant>,
    /// One is on its way.
    busy: bool,
}

/// The process whose windows a test run may read and move: none, but an app-window run's canary.
/// Outside a test run, every one.
fn movable(host_only: Option<i32>) -> Option<Option<i32>> {
    match std::env::var_os("OTTOSPACE_E2E") {
        Some(_) => host_only.map(Some),
        None => Some(None),
    }
}

impl Workspace {
    /// Reads the desktop's windows when it is time, off this thread, and tells the core when they
    /// changed (or an opened app's placement waits on them). Never in a test run.
    pub(crate) fn poll_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.model.features.on(Feature::DesktopTools);
        let due = self.desktop.last.is_none_or(|at| at.elapsed() >= READ_EVERY);
        let Some(only) = movable(self.host_only) else { return };
        if !on || !due || self.desktop.busy {
            return;
        }
        self.desktop.last = Some(Instant::now());
        self.desktop.busy = true;
        // ottospace's hosted windows are its panes', not the desktop's.
        let skip: Vec<u32> = self.hosted.values().map(|hosted| hosted.window_id).collect();
        let titled = self.model.titled_apps();
        let read = cx
            .background_executor()
            .spawn(async move { ottospace_mac::on_screen::desktop(&skip, |app| titled.iter().any(|t| t == app)) });
        cx.spawn_in(window, async move |this, cx| {
            let mut windows = read.await;
            windows.retain(|w| only.is_none_or(|pid| w.pid == pid));
            let _ = this.update_in(cx, |this, window, cx| {
                this.desktop.busy = false;
                let changed = this.model.desktop().windows() != windows.as_slice();
                if changed || this.model.desktop().waits() {
                    this.dispatch(Action::DesktopWindows { windows }, Origin::System, window, cx);
                }
            });
        })
        .detach();
    }

    /// Moves each window as the core said, off this thread; in a test run only the canary's (its
    /// other windows are made up: a pid there may be a real app's). The next read follows at once.
    pub(crate) fn move_windows(&mut self, mut moves: Vec<desktop::Move>, cx: &mut Context<Self>) {
        let Some(only) = movable(self.host_only) else { return };
        moves.retain(|m| only.is_none_or(|pid| m.pid == pid));
        let moved = cx.background_executor().spawn(async move {
            for m in moves {
                if let Err(why) = ottospace_mac::on_screen::place(m.pid, m.window, m.frame) {
                    crate::event_log::event(
                        "window_move_failed",
                        serde_json::json!({ "window": m.window, "why": why }),
                    );
                }
            }
        });
        cx.spawn(async move |this, cx| {
            moved.await;
            let _ = this.update(cx, |this, _| this.desktop.last = None);
        })
        .detach();
    }

    /// Opens an app for the core, by its name or bundle id, behind the window in front (`open -g`),
    /// never in a test run. A name with a `/` or a leading `-` is no app's: never a path or a flag.
    pub(crate) fn open_desktop_app(&mut self, app: String, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() || app.contains('/') || app.starts_with('-') {
            return;
        }
        // `com.tinyspeck.slackmacgap` is a bundle id; `Slack` a name.
        let by = if app.contains('.') && !app.contains(' ') { "-b" } else { "-a" };
        cx.background_executor()
            .spawn(async move {
                let status = std::process::Command::new("/usr/bin/open").args(["-g", by, &app]).status();
                if !status.is_ok_and(|s| s.success()) {
                    crate::event_log::event("app_open_failed", serde_json::json!({ "by": by }));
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
        if let Some(why) = self.model.refusal(&action, Origin::Socket) {
            return control::error(why);
        }
        let effects = self.dispatch(action, Origin::Socket, window, cx);
        let moves: Vec<_> = (effects.iter())
            .flat_map(|e| match e {
                Effect::MoveWindows { moves } => moves.as_slice(),
                _ => &[],
            })
            .map(|m| serde_json::json!({ "window": m.window, "frame": m.frame }))
            .collect();
        serde_json::json!({ "ok": true, "moves": moves }).to_string()
    }

    /// The `windows` request, for `caller`: what the core holds, never a read of its own.
    pub(crate) fn windows_reply(&self, caller: Caller) -> String {
        let view = self.model.windows_view(caller);
        view.map_or_else(control::error, |v| serde_json::json!({ "ok": true, "windows": v }).to_string())
    }

    /// The `displays` request, and where ottospace's window is: GPUI's bounds are its display's.
    pub(crate) fn displays_reply(&self, window: &Window, cx: &gpui::App) -> String {
        let screen = window.display(cx).map(|d| display::bounds(d.id().into()).origin);
        let b = window.bounds();
        let frame = screen.map(|at| {
            let (x, y): (f32, f32) = (b.origin.x.into(), b.origin.y.into());
            let (w, h): (f32, f32) = (b.size.width.into(), b.size.height.into());
            Frame::new(at.x + x as f64, at.y + y as f64, w as f64, h as f64)
        });
        let own = frame.map(|frame| serde_json::json!({ "display": self.model.display_under(frame), "frame": frame }));
        let view = self.model.displays_view();
        view.map_or_else(control::error, |v| {
            serde_json::json!({ "ok": true, "displays": v, "ottospace": own }).to_string()
        })
    }
}
