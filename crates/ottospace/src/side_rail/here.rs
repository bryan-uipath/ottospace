//! The code view in ottospace's own window, and the top row's Code button that opens it here or on the
//! second display (`ottospace_core::model::code_flip`).

use gpui::{
    AnyElement, AnyView, AppContext, Bounds, Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, point, px, svg,
};
use ottospace_core::ax::Shortcut;
use ottospace_core::model::rail_review::{Line, Step};
use ottospace_core::model::rail_uses::Show;
use ottospace_core::{Action, Origin, theme};

use super::review::counts;
use super::{Act, Press};
use crate::look::rgb;
use crate::{Tooltip, Workspace, commands};

/// The button's room in the top row: whole (`Code +1234 −567`), and its icon alone.
const WHOLE: f32 = 150.;
const ICON: f32 = 32.;
/// The header keeps this for a workspace's place and title, or the button is its icon alone.
const HEADER: f32 = 640.;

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

    /// A sneak label of the code view here: what its control's click does.
    pub(crate) fn code_click(&mut self, name: &str, window: &Window, cx: &mut Context<Self>) {
        if !self.model.code_here() {
            return;
        }
        let at = |kind: &str| name.strip_prefix(kind)?.parse::<usize>().ok();
        let line = |at: usize| match self.model.rail_lines().into_iter().nth(at)? {
            Line::Folder { path, local, .. } => Some((path, true, local)),
            Line::File { at, local, .. } => Some((self.model.rail_files().get(at)?.path.clone(), false, local)),
            Line::Group { .. } => None,
        };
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
            "commit-0" => Step::Commit { id: None },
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

    /// A key while the code view is in the panes' place: its diff's; Esc goes back a step. None goes further but
    /// a ⌘ key, to its shortcut.
    pub(crate) fn code_here_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let took = self.model.keyboard_viewer().is_some() && self.viewer_key(event, window, cx);
        if !took && key.key == "escape" && !key.modifiers.modified() && !event.is_held {
            let act = self.model.code_escape();
            self.dispatch(Action::SideRail(act), self.input, window, cx);
        }
        if took || !key.modifiers.platform {
            cx.stop_propagation();
        }
    }
}
