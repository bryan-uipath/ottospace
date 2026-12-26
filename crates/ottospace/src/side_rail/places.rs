//! The list of worktrees and repositories the side rail's display may show
//! (`ottospace_core::model::rail_places`), and each one's change, counted off the main thread.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use gpui::{AnyElement, Context, Window, div, prelude::*, px, svg};
use ottospace_core::model::rail_places::{Lines, Part, Place};
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::repo_dots::Activity;
use ottospace_core::model::side_rail::Act;
use ottospace_core::{Action, Origin, theme};

use super::review::counts;
use crate::look::rgb;
use crate::{Workspace, cut_text};

const ROW: f32 = 30.;
/// How many are counted at once: a big repository's git is not cheap.
const AT_ONCE: usize = 3;

/// The changes being counted, for the ask `Model::rail_places_ask` numbers.
#[derive(Default)]
pub(super) struct Counts {
    asked: u64,
    read: Option<Receiver<(String, Option<Lines>)>>,
    /// Held by each thread: an ask waits for the last one's to end.
    busy: Arc<()>,
}

/// Each checkout's change, one by one as it is read; no more once the ear is dropped.
fn count(places: Vec<(String, Vec<String>)>, roots: Vec<String>, busy: &Arc<()>) -> Receiver<(String, Option<Lines>)> {
    let (send, read) = channel();
    let (left, roots) = (Arc::new(Mutex::new(places.into_iter())), Arc::new(roots));
    for _ in 0..AT_ONCE {
        let (left, roots, send, busy) = (left.clone(), roots.clone(), send.clone(), busy.clone());
        std::thread::spawn(move || {
            loop {
                let next = left.lock().ok().and_then(|mut left| left.next());
                let Some((path, bases)) = next else { break };
                let (_, files, cut) = crate::review_pane::read(&path, &bases, None, &roots);
                let lines = files.map(|files| Lines {
                    files: files.len(),
                    added: files.iter().fold(0, |sum, file| sum.saturating_add(file.added)),
                    removed: files.iter().fold(0, |sum, file| sum.saturating_add(file.removed)),
                    cut,
                });
                if send.send((path, lines)).is_err() {
                    break;
                }
                ottospace_mac::wake::post();
            }
            drop(busy);
            ottospace_mac::wake::post();
        });
    }
    read
}

impl Workspace {
    /// Each tick: the changes asked for counted, and what was counted since, to the core.
    pub(super) fn rail_places_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ask = self.model.rail_places_ask();
        let counts = &mut self.side_rail.counts;
        if counts.asked != ask {
            // Not heard any more, those at it stop at their next.
            counts.read = None;
            if Arc::strong_count(&counts.busy) == 1 {
                counts.asked = ask;
                counts.read = Some(count(self.model.rail_places_asked(), self.model.checkout_roots(), &counts.busy));
            }
        }
        let new: Vec<_> = self.side_rail.counts.read.iter().flat_map(Receiver::try_iter).collect();
        for (path, lines) in new {
            self.dispatch(Action::SideRail(Act::Counted { path, lines }), Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The pick stays as the workspace changes, or gives way.
    pub(super) fn rail_keep_button(&self, kept: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tip = if kept { "Follow the workspace again" } else { "Keep this one when you switch workspaces" };
        let ink = if kept { theme::TEXT } else { theme::MUTED };
        let button = div().id("side-rail-keep").flex_none().size(px(24.)).rounded(px(6.)).cursor_pointer();
        button
            .flex()
            .items_center()
            .justify_center()
            .when(kept, |button| button.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(svg().path("icons/pin.svg").size(px(12.)).text_color(rgb(ink)))
            .children(self.rail_mark("keep".into()))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::Keep { on: !kept }, window, cx)))
    }

    /// The list, while it is shown: its parts under their names, `over` this colour.
    pub(super) fn rail_places_view(&mut self, over: theme::Token, cx: &mut Context<Self>) -> Option<AnyElement> {
        let places = self.model.rail_places()?;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut part = None;
        for (at, place) in places.iter().enumerate() {
            if part.replace(place.part) != Some(place.part) {
                let says = match place.part {
                    Part::Agents => "Agents",
                    Part::Changes => "Changes",
                    Part::Repos => "Repositories",
                    Part::Rest => "Worktrees with nothing committed",
                    Part::New => "Just added",
                };
                let head = div().flex_none().h(px(28.)).px_3().pt_2().text_size(px(11.));
                rows.push(head.text_color(rgb(theme::MUTED)).child(says).into_any_element());
            }
            rows.push(self.rail_place(at, place, cx).into_any_element());
        }
        let list = div().id("side-rail-places-list").size_full().overflow_y_scroll().pb_2().children(rows);
        let list = self.side_rail.code_bars.area("side-rail-places-list", list, over);
        Some(div().size_full().flex().flex_col().child(list).into_any_element())
    }

    fn rail_place(&self, at: usize, place: &Place, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = |says: &'static str| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(says);
        let state = match place.dot.activity {
            Activity::NeedsYou => Some(muted("needs you")),
            Activity::Working => Some(muted("working")),
            Activity::Idle => None,
        };
        let changed = place.lines.filter(|lines| lines.files > 0).map(|lines| counts(lines.added, lines.removed));
        let path = place.path.clone();
        div()
            // By its path: a row that goes leaves no press on the next.
            .id(gpui::SharedString::from(format!("side-rail-place:{}", place.path)))
            .flex_none()
            .h(px(ROW))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .cursor_pointer()
            .when(place.shown, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .children(self.rail_mark(format!("place-{at}")))
            .child(self.activity_dot(place.dot))
            .child(cut_text(place.name.clone()))
            .children(place.repo.clone().map(|repo| cut_text(repo).text_xs().text_color(rgb(theme::MUTED))))
            .child(div().flex_1())
            .children(place.own.then(|| muted("this workspace")))
            .children(state)
            .children(changed)
            .children(place.lines.is_some_and(|lines| lines.cut).then(|| muted("or more")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.rail_step(Step::Show { path: path.clone() }, window, cx);
            }))
    }
}
