//! The code view in ottospace's own window, and the top row's Code button that opens it here or on the
//! second display (`ottospace_core::model::code_flip`).

use gpui::{
    AnyElement, AnyView, AppContext, Bounds, Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, point, px, svg,
};
use ottospace_core::ax::{Shortcut, Source, Target};
use ottospace_core::list::{ListKey, list_key};
use ottospace_core::model::city::At;
use ottospace_core::model::rail_review::{Line, Step, area};
use ottospace_core::model::rail_uses::Show;
use ottospace_core::{Action, Origin, theme};

use super::panel::menu_id;
use super::review::counts;
use super::{Act, Press, Rows, row_moved};
use crate::look::rgb;
use crate::{Tooltip, Workspace, commands};

/// The button's room in the top row: whole (`Code +1234 −567`), and its icon alone.
const WHOLE: f32 = 150.;
const ICON: f32 = 32.;
/// The header keeps this for a workspace's place and title, or the button is its icon alone.
const HEADER: f32 = 640.;

/// The code view's keys, in its own window too: its own, and the Changes section's, whose place it takes.
pub(crate) const CODE_KEY: &str = "cmd-ctrl-c";
pub(crate) const CHANGES_KEY: &str = "cmd-shift-g";

impl Workspace {
    /// The room the top row's Code button takes of `free`: words and all, only where the header keeps its own.
    pub(crate) fn code_button_room(&self, free: f32) -> f32 {
        let whole = free - WHOLE >= HEADER;
        self.side_rail.button_whole.set(whole);
        self.model.code_button().map_or(0., |_| if whole { WHOLE } else { ICON })
    }

    /// Opens the code view as the side rail's own button does; with one display, in the panes' place.
    pub(crate) fn code_press(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input == Origin::User {
            self.side_rail_press(Press::Code, window, cx);
        } else {
            self.dispatch(Action::SideRail(Act::Code), self.input, window, cx);
        }
        cx.notify();
    }

    /// The code view is about to open: drawn from its start, over what is on its display now.
    pub(super) fn code_opens(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.side_rail.map = None;
        self.side_rail.code_bars = super::Bars::default();
        self.side_rail.code_list = gpui::UniformListScrollHandle::default();
        self.side_rail.diff.listed = None;
        // Whether an app is over it, and which is in front, may be news.
        if !self.desktop_moving() {
            self.read_desktop_now(window, cx);
        }
        self.side_rail_covered(window, cx);
        // Put where it belongs again: an app may be over it since.
        self.side_rail.front = None;
    }

    /// Review Changes is about to open the code view, if it does.
    pub(crate) fn review_opens(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input == Origin::User && self.model.reviews_in_code() && !self.model.code_seen() {
            self.code_opens(window, cx);
        }
    }

    /// Its files take the keyboard, their row in sight.
    pub(crate) fn code_keys(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.rail_window_take(window, cx);
        self.rail_row_shown();
    }

    /// ⌃⌘C, and ⌘⇧G in place of the Changes section: the user's alone.
    pub(crate) fn show_code(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input == Origin::User {
            self.code_key(window, cx);
        }
    }

    /// ⌃⌘C or ⌘⇧G: the code view, its files with the keyboard; in its own window, which has it, it closes.
    pub(crate) fn code_key(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Held down, it does not flicker.
        if ottospace_mac::window::key_repeating() {
            return;
        }
        if self.model.code_key() == Act::Code {
            self.code_press(window, cx);
        }
        if self.model.code_open() {
            self.rail_step(Step::Rows { on: true }, window, cx);
            self.code_keys(window, cx);
        }
    }

    /// A key while its files have the keyboard: `j` `k` or the arrows, ↵, space (read, or not). False: not theirs.
    pub(crate) fn rail_rows_key(
        &mut self,
        key: &gpui::Keystroke,
        held: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.model.rail_rows_keys() || key.modifiers.modified() {
            return false;
        }
        match list_key(&key.key, false) {
            Some(ListKey::Move(delta)) => self.rail_step(Step::Row { down: delta > 0 }, window, cx),
            Some(ListKey::Open { .. }) if held => return true,
            _ if key.key == "space" => self.rail_step(Step::RowDone, window, cx),
            Some(ListKey::Open { .. }) => self.rail_step(Step::RowOpen, window, cx),
            _ => return false,
        }
        self.rail_row_shown();
        true
    }

    /// Esc in the diff opened from its files, with nothing of its own to end: back to them. False: not that.
    pub(crate) fn rail_escape_key(
        &mut self,
        key: &gpui::Keystroke,
        held: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.key != "escape" || self.model.rail_writing() || self.model.viewer_takes("escape") {
            return false;
        }
        let Some(back) = self.model.rail_escape() else { return false };
        if !held {
            self.dispatch(Action::SideRail(back), self.input, window, cx);
        }
        cx.notify();
        true
    }

    /// The row the keyboard is on in view; its diff read ahead, as under the pointer.
    pub(super) fn rail_row_shown(&mut self) {
        if self.rail_history_shown() {
            return;
        }
        let lines = self.model.rail_lines();
        let Some(at) = self.model.rail_row(&lines) else { return };
        self.side_rail.code_list.scroll_to_item(at, gpui::ScrollStrategy::Center);
        if let Line::File { at, local, .. } = lines[at] {
            let path = self.model.rail_files().get(at).map(|file| file.path.clone());
            path.into_iter().for_each(|path| self.rail_ahead(area(local), path));
        }
    }

    /// A sneak label of the rail or its code view: what its control's click does.
    pub(crate) fn code_click(&mut self, name: &str, window: &Window, cx: &mut Context<Self>) {
        let press = match name {
            "home" => Some(Press::Home),
            "code" => Some(Press::Code),
            "grid" => Some(Press::Grid),
            "comment" => Some(Press::Comment),
            "new-task" => Some(Press::NewTask),
            "pin" => Some(Press::Pin),
            _ => match name.strip_prefix("agent-") {
                Some(at) => at.parse().ok().map(Press::Agent),
                None => name.strip_prefix("app-").and_then(|at| at.parse().ok()).map(Press::App),
            },
        };
        if let Some(press) = press {
            return self.side_rail_pressed(press);
        }
        if name == "pr" {
            return self.rail_pr_open(false, window, cx);
        }
        if name == "refresh" {
            return self.rail_refresh_press(window, cx);
        }
        // Its grid's: `grid-3`, `grid-pin-3`; an app's menu's: `menu-keep`.
        if let Some(app) = name.strip_prefix("grid-") {
            let (at, pin) = app.strip_prefix("pin-").map_or((app, false), |at| (at, true));
            return at.parse().into_iter().for_each(|at| self.side_rail_choose(at, pin));
        }
        if let Some(name) = name.strip_prefix("menu-") {
            let rows = self.model.side_rail_menu().map(|(_, rows)| rows).unwrap_or_default();
            let row = rows.into_iter().find(|row| menu_id(*row) == name);
            return row.into_iter().for_each(|row| self.side_rail_pressed(Press::Row(row)));
        }
        if let Some(part) = name.strip_prefix("stack:") {
            let root = self.model.empty_folder(At::Rail).map(String::from);
            return root.into_iter().for_each(|root| self.stack_click(root, At::Rail, part, window, cx));
        }
        let at = |kind: &str| name.strip_prefix(kind)?.parse::<usize>().ok();
        let line = |at: usize| self.rail_row_paths().into_iter().nth(at)?;
        let brief =
            |kind| at(kind).is_some_and(|at| matches!(self.model.rail_lines().get(at), Some(Line::Brief { .. })));
        if brief("file-") {
            return self.rail_brief(window, cx);
        }
        if brief("done-") {
            return self.rail_step(Step::BriefDone, window, cx);
        }
        if let Some((path, folder, local)) = at("file-").and_then(line) {
            return match folder {
                true => self.rail_step(Step::Folder { path, local }, window, cx),
                false => self.rail_file(path, local, window, cx),
            };
        }
        let step = match name {
            "tree" => Step::Tree { on: true },
            "list" => Step::Tree { on: false },
            "city-show" => Step::City { on: true },
            "city-hide" => Step::City { on: false },
            "city-expand" => Step::Expand,
            "places" => Step::Places { on: !self.model.rail_places_shown() },
            "keep" => Step::Keep { on: self.model.rail_pick_kept() == Some(false) },
            "function" => Step::Callers { on: true },
            "function-close" => Step::Callers { on: false },
            "links-both" => Step::Links { show: Show::Both },
            "links-callers" => Step::Links { show: Show::Callers },
            "links-uses" => Step::Links { show: Show::Uses },
            "diff-done" => Step::DoneShown,
            "commits" => Step::Commits { on: !self.model.rail_commits_open() },
            "commit-0" | "history" => Step::Commit { id: None },
            "commit-before" | "commit-after" => match self.model.rail_commit_next(name == "commit-after") {
                Some(id) => Step::Commit { id: Some(id.into()) },
                None => return,
            },
            _ => {
                let done = at("done-").and_then(line).map(|(path, folder, local)| Step::Done { path, folder, local });
                let place = || Some(self.model.rail_places()?.into_iter().nth(at("place-")?)?.path);
                let commit = || self.model.rail_commits().get(at("commit-")?.checked_sub(1)?);
                let commit = commit().map(|commit| Step::Commit { id: Some(commit.id.clone()) });
                let pr = at("commits-pr-").map(|n| Step::CommitsPr { number: (n > 0).then_some(n as u32) });
                match done.or(commit).or(pr).or_else(|| place().map(|path| Step::Show { path })) {
                    Some(step) => step,
                    None => return,
                }
            }
        };
        self.rail_step(step, window, cx);
    }

    /// What each line of the files is: its path, whether it is a folder, and whether it is of what is not
    /// committed yet.
    fn rail_row_paths(&self) -> Vec<Option<(String, bool, bool)>> {
        let files = self.model.rail_files();
        let path = |line| match line {
            Line::Folder { path, local, .. } => Some((path, true, local)),
            Line::File { at, local, .. } => Some((files.get(at)?.path.clone(), false, local)),
            Line::Group { .. } | Line::Brief { .. } => None,
        };
        self.model.rail_lines().into_iter().map(path).collect()
    }

    /// What its numbered controls stand for now (`row_moved`).
    fn side_rail_rows(&self) -> Rows {
        let files = self.rail_row_paths().into_iter().map(|row| format!("{row:?}")).collect();
        let places = self.model.rail_places().unwrap_or_default().into_iter().map(|place| place.path).collect();
        let apps = self.side_rail.apps.iter().map(|app| app.app.clone()).collect();
        let grid = self.model.side_rail_grid().iter().map(|(app, _)| app.path.clone()).collect();
        let agents = self.side_rail.in_use.apps.iter().map(|used| format!("{} {}", used.app, used.task)).collect();
        // The first is the whole change.
        let commits = self.model.rail_commits().iter().map(|commit| commit.id.clone());
        let commits = std::iter::once(String::new()).chain(commits).collect();
        let root = self.model.empty_folder(At::Rail);
        let stack = root.map(|root| self.model.stack_strip(root)).unwrap_or_default();
        let stack = root.map(String::from).into_iter().chain(stack.iter().map(|chip| format!("{:?}", chip.number)));
        vec![
            ("file", files),
            ("place", places),
            ("app", apps),
            ("agent", agents),
            ("grid", grid),
            ("commit", commits),
            ("stack", stack.collect()),
        ]
    }

    /// Sneak mode starts: its labels are for these.
    pub(crate) fn side_rail_label_rows(&mut self) {
        self.side_rail.rows = self.side_rail_rows();
    }

    /// Without the controls that stand for something else than when sneak mode started: a label's letters must
    /// not reach that.
    pub(crate) fn side_rail_unmoved(&self, mut targets: Vec<Target>) -> Vec<Target> {
        let now = self.side_rail_rows();
        let moved = |id: &str| row_moved(id, &self.side_rail.rows, &now);
        targets.retain(|t| !matches!(&t.source, Source::Own { id } if moved(id)));
        targets
    }

    pub(crate) fn render_code_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let button = self.model.code_button()?;
        let whole = self.side_rail.button_whole.get();
        let key = commands::action_key(&cx.key_bindings().borrow(), &commands::ShowCode).map(Shortcut::Key);
        let does = if button.on { "Close the code view" } else { "This workspace's code city and changes" };
        let lines = button.lines.map(|(added, removed)| format!("  +{added} −{removed}")).unwrap_or_default();
        let tip = format!("{does}{lines}  ⌃⌘C");
        let colour = if button.on { theme::PRIMARY } else { theme::MUTED };
        let view = div().id("top-code").relative().flex_none().h(px(22.)).rounded_md().flex().items_center();
        let view = if whole { view.px_1p5().gap_1p5() } else { view.w(px(28.)).justify_center() };
        let words = whole.then(|| {
            let counts = button.lines.map(|(added, removed)| counts(added, removed));
            div().flex().items_center().gap_1p5().text_xs().text_color(rgb(colour)).child("Code").children(counts)
        });
        let view = view
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(svg().flex_none().path("icons/city.svg").size(px(16.)).text_color(rgb(colour)))
            .children(words)
            .child(self.controls.mark_key("top:code", key))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(|this, _, window, cx| this.code_press(window, cx)));
        Some(view.into_any_element())
    }

    /// The state's `code_button`, in a test run.
    pub(crate) fn code_button_state(&self) -> Option<serde_json::Value> {
        let button = self.model.code_button().filter(|_| super::test_run())?;
        let (here, added) = (self.model.code_here(), button.lines.map(|(added, _)| added));
        Some(serde_json::json!({ "on": button.on, "here": here, "added": added }))
    }

    /// The code view over the panes' area, while the workspace is turned over to it.
    pub(crate) fn render_code_here(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model.code_here() {
            return None;
        }
        // As laid out by the frame before; another size draws again (`zoom_area`).
        let size = self.panes_area().size;
        let view = self.side_rail_code_view(Bounds::new(point(px(0.), px(0.)), size), window, cx)?;
        Some(div().absolute().inset_0().child(view).into_any_element())
    }

    /// A key while the code view is in the panes' place: its files' or its diff's; Esc goes back a step. None goes further but
    /// a ⌘ key, to its shortcut.
    pub(crate) fn code_here_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let took = self.rail_rows_key(key, event.is_held, window, cx)
            || self.model.keyboard_viewer().is_some() && self.viewer_key(event, window, cx);
        if !took && key.key == "escape" && !key.modifiers.modified() && !event.is_held {
            let act = self.model.code_escape();
            self.dispatch(Action::SideRail(act), self.input, window, cx);
        }
        if took || !key.modifiers.platform {
            cx.stop_propagation();
        }
    }
}
