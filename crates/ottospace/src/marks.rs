//! Rebuilt tabs in the shell: hosting the app window an empty pane waits for, and the keys of a name
//! being typed. The rules are the core's (`ottospace_core::marks`).

use std::hash::{BuildHasher, Hasher};

use gpui::{Context, KeyDownEvent, Window};
use ottospace_core::marks::{self, MarkInput, Pick};
use ottospace_core::settings::Installed;
use ottospace_core::{Action, Axis, Kind, Origin, PaneId};
use ottospace_mac::{ax, capture, icon};

use crate::{Hosted, Workspace, window_managed};

/// An app window the core asked for (`Effect::HostWindow`).
#[derive(Clone)]
pub struct Wanted {
    pub bundle: Option<String>,
    pub name: String,
    pub title: String,
    /// The empty pane it fills.
    pub into: PaneId,
    /// An app that is not running may be started.
    pub launch: bool,
}

/// A name for good for something new: 16 hex digits nobody else has.
pub(crate) fn new_uid() -> String {
    format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())
}

impl Workspace {
    /// Each terminal's directory now: the core records it when a tab is kept.
    pub(crate) fn cwds(&self) -> Vec<(PaneId, String)> {
        self.terminals.iter().filter_map(|(id, terminal)| Some((*id, terminal.cwd()?))).collect()
    }

    /// While a name is typed it takes every key: its text, ⌫, ↵ and Esc.
    pub(crate) fn mark_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // A comment's ⇥: who sees it; ⌃G: a bigger field, or back.
        let tall = key.key == "g" && key.modifiers.control;
        if (key.key == "tab" || tall)
            && let Some(MarkInput::Comment { pane, .. }) = self.model.mark_input
            && let Some(typed) = self.model.typed_comment(pane)
        {
            cx.stop_propagation();
            use ottospace_core::model::threads::ThreadAct;
            let next = self.model.seen_next(pane, typed.id, typed.to, typed.pr);
            let act = if tall { ThreadAct::Tall } else { next };
            self.dispatch(Action::Thread { pane, thread: typed.id, act }, self.input, window, cx);
            return cx.notify();
        }
        // The box's name: ⇥ and ⇧⇥ go to its next picker, as from the line.
        if key.key == "tab" && matches!(self.model.mark_input, Some(MarkInput::Name { .. })) {
            cx.stop_propagation();
            let delta = if key.modifiers.shift { -1 } else { 1 };
            self.dispatch(Action::ComposePickerStep { delta }, self.input, window, cx);
            return cx.notify();
        }
        // A name is a text field: it edits as the others do, and what types text is left to
        // the input method.
        if !matches!(key.key.as_str(), "escape" | "enter") {
            if self.field_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        cx.stop_propagation();
        let action = match key.key.as_str() {
            "escape" => Action::MarkCancel,
            "enter"
                if key.modifiers.shift
                    && matches!(self.model.mark_input, Some(MarkInput::Comment { .. } | MarkInput::Board { .. })) =>
            {
                Action::FieldEdit { edit: ottospace_core::edit::Edit::Insert("\n".into()) }
            }
            "enter" if !event.is_held => Action::MarkSubmit,
            _ => return,
        };
        self.dispatch(action, self.input, window, cx);
        // The key that ended the wait is still down: its repeats are for nothing else. A held ↵
        // after a rename must not run what sits at the shell's prompt.
        self.sneak_spent = self.model.mark_input.is_none();
        // From a moved page's window its address is still to be sent.
        if self.stage_window(window) {
            let ws = cx.entity();
            cx.defer(move |cx| ws.update(cx, |ws, _| ws.sneak_spent = ws.model.mark_input.is_none()));
        }
    }

    /// Carries out `Effect::HostWindow`: hosts the app's window, or starts the app first.
    pub(crate) fn host_window(
        &mut self,
        wanted: Wanted,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.hosting {
            return Err("window hosting is off in e2e runs".into());
        }
        let app = (wanted.bundle.as_deref(), wanted.name.as_str());
        let same = |running: &capture::App| {
            let (bundle, _) = ax::app_identity(running.pid);
            marks::same_app(app, (bundle.as_deref(), &running.name))
        };
        let only = |pid: i32| self.host_only.is_none_or(|only| only == pid);
        // Apps with a window on screen; a test run's as the user's, with no stand-in by name.
        if let Some(running) = capture::apps().into_iter().filter(|app| only(app.pid)).find(same) {
            return self.host_window_of(running.pid, &wanted, window, cx);
        }
        // Running, though none of its windows is on screen: minimised, on another Space, closed.
        let pid = ax::running()
            .into_iter()
            .filter(|(pid, ..)| only(*pid))
            .find_map(|(pid, bundle, name)| marks::same_app(app, (bundle.as_deref(), &name)).then_some(pid));
        let shown = |pid: i32| ax::Window::all_of(pid).iter().any(hostable);
        if let Some(pid) = pid.filter(|pid| shown(*pid)) {
            return self.host_window_of(pid, &wanted, window, cx);
        }
        // A restored pane waits for the user's "Open": no app is started at start by itself.
        if let Some(why) = marks::without_window(&wanted.name, pid.is_some(), wanted.launch) {
            return Err(why);
        }
        if self.host_only.is_some() {
            return Err("this test run may host only the app it started".into());
        }
        // Where the system has it: nothing written in `layout.json` is ever run.
        let path = icon::installed(wanted.bundle.as_deref(), &wanted.name);
        let path = path.ok_or_else(|| format!("{} is not installed", wanted.name))?;
        let app = Installed { name: wanted.name.clone(), path: path.to_string_lossy().into_owned() };
        let why = format!("{} is starting", wanted.name);
        self.model.update(Action::Unfilled { pane: wanted.into, why }.sent_by(Origin::System));
        self.launch(app, Axis::Right, false, Some(wanted))
    }

    /// Hosts the window of the running app `pid` that the core picks for `wanted`.
    pub(crate) fn host_window_of(
        &mut self,
        pid: i32,
        wanted: &Wanted,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let main = ax::Window::main_id(pid);
        let windows: Vec<ax::Window> = ax::Window::all_of(pid).into_iter().filter(hostable).collect();
        let held = |id: u32| self.hosted.iter().find(|(_, hosted)| hosted.window_id == id).map(|(pane, _)| *pane);
        let fact = |window: &ax::Window| {
            let id = window.id()?;
            let title = window.title().unwrap_or_default();
            Some(marks::Window { id, title, main: Some(id) == main, pane: held(id), slot: self.model.slot_selects(id) })
        };
        let facts: Vec<marks::Window> = windows.iter().filter_map(fact).collect();
        match marks::pick_window(&wanted.title, &facts) {
            Pick::Host(id) => {
                // The pane to fill was closed while the app started: nothing to do.
                let pane = wanted.into;
                if self.model.pane(pane).is_none_or(|p| p.kind != Kind::Empty) {
                    return Ok(());
                }
                let found = windows.into_iter().find(|window| window.id() == Some(id));
                let hosted = capture::target(found.ok_or("the window is gone")?).and_then(Hosted::new)?;
                let action = Action::Fill { pane, kind: hosted.kind() };
                // No pane: the window is back where it was, and a launch tries again.
                let opened = self.attach(hosted, action, window, cx);
                opened.map(drop).ok_or_else(|| format!("{}: no pane could be opened for its window", wanted.name))
            }
            Pick::Focus(pane) => Err(format!("{}: its window is in pane {pane} already", wanted.name)),
            Pick::None if facts.is_empty() => Err(format!("{} has no window yet", wanted.name)),
            Pick::None => Err(format!("{}: no window titled {:?}", wanted.name, wanted.title)),
        }
    }

    /// The app a waiting pane names, for its "Open <App>".
    pub(crate) fn unfilled_app(&self, pane: PaneId) -> Option<String> {
        let empty = self.model.marks.unfilled().iter().find(|empty| empty.pane == pane)?;
        match &empty.record.kind {
            marks::RecordKind::App { name, .. } => Some(name.clone()),
            _ => None,
        }
    }

    /// Why an empty pane is empty, if a rebuilt tab left it so: drawn in the pane.
    pub(crate) fn unfilled_why(&self, pane: PaneId) -> Option<String> {
        let empty = self.model.marks.unfilled().iter().find(|empty| empty.pane == pane)?;
        Some(empty.why.clone())
    }
}

/// A window that may go in a pane: one the rules let in, not minimised (its stream would draw
/// nothing), not a sheet or child window (macOS keeps it on its parent).
pub(crate) fn hostable(window: &ax::Window) -> bool {
    !window.minimized() && window_managed(window) && !window.quick(ax::Window::sheet)
}
