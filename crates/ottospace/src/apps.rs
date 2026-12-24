//! The apps on this Mac that are not running, for the picker: the folders scanned off the main
//! thread (kept for the session, read again if old). The core decides what is listed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Context;
use ottospace_core::settings::Installed;
use ottospace_core::{Action, Axis, Origin};
use ottospace_mac::icon;

use crate::Workspace;

/// A scan older than this is done again when the picker opens.
const FRESH: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Scan {
    apps: Vec<Installed>,
    /// When the last scan started. `None`: never.
    at: Option<Instant>,
}

/// The folders scanned: `$OTTOSPACE_APPS_DIRS` (separated by `:`), else where apps usually are.
/// An E2E run that names none scans none: a test never lists the user's apps.
fn folders() -> Vec<PathBuf> {
    match std::env::var_os("OTTOSPACE_APPS_DIRS") {
        Some(dirs) => std::env::split_paths(&dirs).filter(|dir| !dir.as_os_str().is_empty()).collect(),
        None if std::env::var_os("OTTOSPACE_E2E").is_some() => Vec::new(),
        None => icon::app_folders(),
    }
}

/// Where `app` (a name or bundle id) is installed. An E2E run looks only in the folders it named.
pub(crate) fn installed(app: &str) -> Option<PathBuf> {
    let user = std::env::var_os("OTTOSPACE_E2E").is_none();
    let known = || icon::app_of_bundle(app).or_else(|| icon::app_named(app));
    icon::app_path_in(app.trim_end_matches(".app"), &folders()).or_else(|| user.then(known).flatten())
}

/// The bundle path of every running app, windows or none: an app with no window on this Space
/// (minimised, on another Space, in the menu bar) is running, not one to start.
pub fn running_bundles() -> Vec<String> {
    icon::running_bundles().into_iter().map(|path| path.to_string_lossy().into_owned()).collect()
}

/// The bundle of each app with a window on screen, the one last used first: the windows' order,
/// front to back. A test run's are `OTTOSPACE_RECENT_APPS` (paths, `:` between them), never the user's.
pub fn recent_bundles() -> Vec<String> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let made_up = std::env::var("OTTOSPACE_RECENT_APPS").unwrap_or_default();
        return made_up.split(':').filter(|path| !path.is_empty()).map(String::from).collect();
    }
    let mut pids: Vec<i32> = Vec::new();
    for w in ottospace_mac::on_screen::windows() {
        if w.layer == 0 && !pids.contains(&w.pid) {
            pids.push(w.pid);
        }
    }
    pids.into_iter().filter_map(icon::bundle_of).map(|path| path.to_string_lossy().into_owned()).collect()
}

impl Workspace {
    /// The picker opened: tells the core what is installed as last scanned, and scans again if
    /// that was a while ago. The answer comes later.
    pub fn offer_installed(&mut self, cx: &mut Context<Self>) {
        self.tell_installed();
        if self.installed.at.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        self.installed.at = Some(Instant::now());
        let read = cx.background_executor().spawn(async move {
            let app = |(name, path): (String, PathBuf)| Installed { name, path: path.to_string_lossy().into_owned() };
            icon::apps_in(&folders()).into_iter().map(app).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let apps = read.await;
            let _ = this.update(cx, |this, cx| {
                this.installed.apps = apps;
                this.tell_installed();
                // The side rail's grid is as tall as its apps.
                ottospace_mac::wake::post();
                cx.notify();
            });
        })
        .detach();
    }

    /// The scan's apps and the bundles running now: the core lists those that are not.
    pub fn tell_installed(&mut self) {
        let (apps, running) = (self.installed.apps.clone(), running_bundles());
        self.model.update(Action::SetInstalled { apps, running }.sent_by(Origin::System));
    }

    /// Starts a listed app that is not running. Only one the scan found, and never in a test
    /// run: a real app would start.
    pub fn launch_picked(&mut self, name: &str, path: &str, axis: Axis, new_tab: bool) {
        let known = self.installed.apps.iter().any(|app| app.path == path);
        let started = if !self.hosting || self.host_only.is_some() {
            Err("window hosting is off in e2e runs".to_string())
        } else if !known {
            Err(format!("{name} is not an app found on this Mac"))
        } else {
            self.launch(Installed { name: name.into(), path: path.into() }, axis, new_tab, None)
        };
        self.error = started.err();
    }

    /// How the status bar starts when a change did not reach the settings file.
    pub(crate) const NOT_WRITTEN: &str = "settings.json was not written: ";

    /// Writes one of the settings' lists by `save`. A file that cannot be read as settings is
    /// left alone, and the status bar says so. Whether it was written.
    pub fn save_list(&mut self, save: impl FnOnce() -> Result<(), String>) -> bool {
        // The lists of a run that hosts only its test app are not the user's.
        if self.host_only.is_some() {
            return false;
        }
        match save() {
            Err(why) => {
                self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                false
            }
            Ok(()) => {
                let not_written = |text: &str| text.starts_with(Self::NOT_WRITTEN);
                if self.error.as_deref().is_some_and(not_written) {
                    self.error = None;
                }
                // The bar may still hold it: a client's line can have taken `error` since.
                if self.bar_line.said.as_ref().is_some_and(|said| not_written(&said.text)) {
                    self.bar_line = Default::default();
                }
                true
            }
        }
    }
}
