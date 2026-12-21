//! Desktop tools (`desktop_tools` flag): the desktop's windows, read for the core every two
//! seconds while the flag is on, and the `windows` and `displays` requests. A test run reads none:
//! `desktop_fixture` stands for them. Design: `docs/ai/desktop-tools.md`.

use std::time::{Duration, Instant};

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::desktop;
use ottospace_core::tasks::Caller;
use ottospace_core::{Action, Origin};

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

impl Workspace {
    /// Reads the desktop's windows when it is time, off this thread, and tells the core when they
    /// changed (or an opened app's placement waits on them). Never in a test run.
    pub(crate) fn poll_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.model.features.on(Feature::DesktopTools);
        let due = self.desktop.last.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if !on || !due || self.desktop.busy || std::env::var_os("OTTOSPACE_E2E").is_some() {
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
            let windows = read.await;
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

    /// Moves each window as the core said, off this thread, never in a test run (its windows are
    /// made up: a pid there may be a real app's). The next read follows at once.
    pub(crate) fn move_windows(&mut self, moves: Vec<desktop::Move>, cx: &mut Context<Self>) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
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

    /// The `windows` (for `caller`) and `displays` requests: what the core holds, never a read of
    /// its own.
    pub(crate) fn desktop_view(&self, windows: Option<Caller>) -> String {
        let view = if let Some(caller) = windows {
            self.model.windows_view(caller).map(|v| serde_json::json!({ "ok": true, "windows": v }))
        } else {
            self.model.displays_view().map(|v| serde_json::json!({ "ok": true, "displays": v }))
        };
        view.map_or_else(control::error, |view| view.to_string())
    }
}
