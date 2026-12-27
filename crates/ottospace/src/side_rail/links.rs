//! The function the open diff's caret is in: who calls it and what it uses, in the files' place
//! (`ottospace_core::model::rail_uses`). Their arcs are the city's (`city/arcs.rs`).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, UniformListScrollHandle, Window, div, prelude::*, px, svg, uniform_list};
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::rail_uses::{CALLERS, End, LinkLine, Links, Of, Picked, Show, USES};
use ottospace_core::model::side_rail::Act;
use ottospace_core::uses::reads;
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::review_pane::file_name;
use crate::scrollbar::{Bars, Fade};
use crate::ui::{self, dialog};
use crate::uses::{self, Kept};
use crate::{Workspace, cut_text};

const ROW: f32 = 26.;
/// How long the caret rests in a function before its callers are looked for.
const REST: Duration = Duration::from_millis(150);

/// One at a time, off the main thread: the next begins once it ends.
struct Finding {
    of: Of,
    change: u64,
    found: Receiver<Option<Links>>,
    since: Instant,
}

#[derive(Default)]
pub(super) struct Asked {
    now: Option<Finding>,
    /// The function to find next, and since when the caret is in it.
    next: Option<(Of, Instant)>,
    /// The checkout's files, each parsed once.
    kept: Arc<Mutex<Kept>>,
    list: UniformListScrollHandle,
    bars: Bars,
}

pub(crate) fn hue(uses: bool) -> gpui::Rgba {
    rgb(crate::look::by_day(if uses { USES } else { CALLERS }))
}

impl Workspace {
    /// Each tick: who calls the caret's function, found off the main thread, again once the change moved.
    pub(super) fn rail_links_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(now) = &self.side_rail.links.now {
            let links = match now.found.try_recv() {
                Ok(links) => links,
                Err(TryRecvError::Empty) => return,
                // Its thread failed: as not found, never asked for ever.
                Err(TryRecvError::Disconnected) => None,
            };
            let Some(Finding { of, change, since, .. }) = self.side_rail.links.now.take() else { return };
            let count = links.as_ref().map_or(0, |links| links.callers.len() + links.uses.len());
            let ms = since.elapsed().as_millis() as u64;
            crate::event_log::event("rail_links", serde_json::json!({ "ms": ms, "links": count }));
            // The caret in another meanwhile: the model takes it not.
            self.dispatch(Action::SideRail(Act::Linked { of, change, links }), Origin::System, window, cx);
            cx.notify();
        }
        let Some((of, change)) = self.model.rail_links_asked() else {
            self.side_rail.links.next = None;
            return;
        };
        let asked = &mut self.side_rail.links;
        // The caret on its way past: only where it rests.
        match &asked.next {
            Some((next, since)) if *next == of && since.elapsed() >= REST => asked.next = None,
            Some((next, _)) if *next == of => return,
            _ => {
                asked.next = Some((of, Instant::now()));
                return;
            }
        }
        // Found again as the change moves, the list stays where it is.
        if self.model.rail_function().is_some_and(|picked| picked.links.is_none()) {
            asked.list = Default::default();
        }
        let (send, found) = channel();
        let (picked, roots, kept) = (of.clone(), self.model.checkout_roots(), asked.kept.clone());
        std::thread::spawn(move || {
            let _ = send.send(uses::linked(&picked, &roots, &kept));
            ottospace_mac::wake::post();
        });
        asked.now = Some(Finding { of, change, found, since: Instant::now() });
    }

    /// When the caret has rested in its function: the main loop sleeps until then.
    pub(crate) fn rail_links_due(&self) -> Option<Instant> {
        let asked = &self.side_rail.links;
        asked.next.as_ref().filter(|_| asked.now.is_none()).map(|(_, since)| *since + REST)
    }

    /// The function the diff's caret is in, over the files: how many call it and how many it uses, the arcs' legend
    /// and a way to their list (listed, its head says it). A line there as long as such a diff is open: nothing moves as the
    /// caret does.
    pub(super) fn rail_function_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (picked, reads) = (self.model.rail_function(), self.model.rail_diff().map(|(path, _)| reads(path)));
        if self.model.rail_callers_listed() || picked.is_none() && reads != Some(true) {
            return None;
        }
        let line = div().id("side-rail-function").flex_none().h(px(28.)).px_3().flex().items_center().gap_2();
        let line = line.text_xs().text_color(rgb(theme::MUTED)).border_b_1().border_color(rgb(theme::BORDER));
        let Some(picked) = picked else { return Some(line.child("No function at the cursor")) };
        let name = div().flex_1().min_w_0().truncate().font_family(crate::terminal::font_family());
        let name = name.text_color(rgb(theme::TEXT)).child(picked.of.name.clone());
        let says = |uses: bool, words: String| div().flex_none().text_color(hue(uses)).child(words);
        let found = picked.links.as_ref().map(|links| {
            let [callers, used] = [&links.callers, &links.uses].map(|ends| listed(ends));
            let noun = if callers == 1 { "caller" } else { "callers" };
            [says(false, format!("{callers} {noun}")), says(true, format!("uses {used}"))]
        });
        let waits = picked.links.is_none().then_some(if picked.missed { "not found" } else { "…" });
        let line = line.cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER))).child(name);
        let line = line.children(found.into_iter().flatten()).children(waits);
        let line = line.children(self.rail_mark("function".into())).tooltip(|_, cx| {
            gpui::AnyView::from(cx.new(|_| crate::Tooltip("List who calls it, and what it uses".into())))
        });
        Some(line.on_click(cx.listener(|this, _, window, cx| this.rail_step(Step::Callers { on: true }, window, cx))))
    }

    /// The caret's function, and who calls it and what it uses: in the files' place while listed.
    pub(super) fn rail_links_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.model.rail_callers_listed() {
            return None;
        }
        let picked = self.model.rail_function();
        let at = |picked: &Picked| format!("{}:{}", file_name(&picked.of.path), picked.of.line + 1);
        let (name, at) = picked.map(|picked| (picked.of.name.clone(), at(picked))).unwrap_or_default();
        let (none, missed) = (picked.is_none(), picked.is_some_and(|picked| picked.missed));
        let links = picked.and_then(|picked| picked.links.as_ref());
        let show = self.model.rail_links_shown();
        let counts = links.map(|links| [listed(&links.callers), listed(&links.uses)]);
        let links = links.is_some();
        let [callers, uses] = counts.map_or([None; 2], |counts| counts.map(Some));
        let close = div().id("side-rail-function-close").flex_none().size(px(22.)).rounded(px(5.));
        let close = close.flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER)));
        let close = close
            .child(svg().path("icons/dismiss.svg").size(px(11.)).text_color(rgb(theme::MUTED)))
            .children(self.rail_mark("function-close".into()))
            .tooltip(|_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip("Back to the files".into()))))
            .on_click(cx.listener(|this, _, window, cx| this.rail_step(Step::Callers { on: false }, window, cx)));
        let head = div().flex_none().h(px(34.)).px_3().flex().items_center().gap_2().text_sm();
        let mono = div().flex_none().max_w(gpui::relative(0.65)).truncate().font_family(crate::terminal::font_family());
        let head = head
            .child(mono.text_color(rgb(theme::PRIMARY)).child(name))
            .child(cut_text(at).flex_1().text_xs().text_color(rgb(theme::MUTED)))
            .child(close);
        let option = |id: &'static str, label: &str, count: Option<usize>, to: Show| {
            let label = count.map_or_else(|| label.to_string(), |n| format!("{label} {n}"));
            dialog::segment(id, label, None, show == to, ui::State::Rest)
                .children(self.rail_mark(id.into()))
                .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::Links { show: to }, window, cx)))
        };
        let options = [
            option("links-both", "Both", None, Show::Both),
            option("links-callers", "Callers", callers, Show::Callers),
            option("links-uses", "Uses", uses, Show::Uses),
        ];
        let options = div().flex_none().px_3().pb_2().flex().child(dialog::segments(options, false));
        let said = |says: &'static str| {
            div().px_3().py_2().text_sm().text_color(rgb(theme::MUTED)).child(says).into_any_element()
        };
        let body = match links {
            false if none => said("No function at the cursor"),
            false if missed => said("Not found in this checkout's files as they are now"),
            false => said("Finding who calls it…"),
            true => {
                let lines: Rc<[LinkLine]> = self.model.rail_link_lines().into();
                let count = lines.len();
                let rows = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut gpui::App| {
                    range.map(|at| link_row(&lines[at])).collect::<Vec<_>>()
                };
                let asked = &mut self.side_rail.links;
                let list = uniform_list("side-rail-links", count, rows).track_scroll(asked.list.clone()).size_full();
                let handle = asked.list.0.borrow().base_handle.clone();
                asked.bars.begin();
                let list = asked.bars.tracked_fade("side-rail-links", list, &handle, Fade::to(theme::RAISED));
                div().flex_1().min_h_0().flex().flex_col().child(list).into_any_element()
            }
        };
        Some(div().size_full().flex().flex_col().child(head).child(options).child(body).into_any_element())
    }
}

/// How many of `ends` are listed, and have an arc.
fn listed(ends: &[End]) -> usize {
    ends.iter().filter(|end| end.listed()).count()
}

/// `● rail_step ×2   review.rs:61`: the dot full where the change leaves its file alone.
fn link_row(line: &LinkLine) -> AnyElement {
    let row = div().h(px(ROW)).w_full().px_3().flex().items_center().gap_2().text_xs();
    match line {
        LinkLine::Head { uses, count } => {
            let says = match (uses, count) {
                (false, 0) => "Nothing calls it".to_string(),
                (true, 0) => "Uses nothing of this checkout".into(),
                (false, 1) => "1 function calls it".into(),
                (false, n) => format!("{n} functions call it"),
                (true, n) => format!("It uses {n}"),
            };
            row.font_weight(gpui::FontWeight::SEMIBOLD).text_color(hue(*uses)).child(says).into_any_element()
        }
        LinkLine::End { uses, end, touched } => {
            let dot = div().flex_none().size(px(8.)).rounded_full().border_1().border_color(hue(*uses));
            let dot = if *touched { dot } else { dot.bg(hue(*uses)) };
            let name = end.name.clone().unwrap_or_else(|| "top level".into());
            let times = (end.times > 1).then(|| format!("×{}", end.times));
            let muted = || div().flex_none().text_color(rgb(theme::MUTED));
            row.child(dot)
                .child(div().flex_1().min_w_0().truncate().font_family(crate::terminal::font_family()).child(name))
                .children(times.map(|times| muted().child(times)))
                .child(muted().max_w(gpui::relative(0.45)).truncate().child(format!(
                    "{}:{}",
                    file_name(&end.path),
                    end.line + 1
                )))
                .into_any_element()
        }
        LinkLine::Rest { tests, perhaps } => {
            let tests = (*tests > 0).then(|| format!("{tests} in tests"));
            let perhaps = (*perhaps > 0).then(|| format!("{perhaps} perhaps, by name alone"));
            let says = tests.into_iter().chain(perhaps).collect::<Vec<_>>().join(" · ");
            row.text_color(rgb(theme::MUTED)).child(format!("Not listed: {says}")).into_any_element()
        }
    }
}
