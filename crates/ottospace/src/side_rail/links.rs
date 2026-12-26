//! A function of the change picked over its diff: who calls it and what it uses, in the files' place
//! (`ottospace_core::model::rail_uses`). Their arcs are the city's (`city/arcs.rs`).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::{AnyElement, Context, UniformListScrollHandle, Window, div, prelude::*, px, svg, uniform_list};
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::rail_uses::{CALLERS, LinkLine, Links, Of, Show, USES};
use ottospace_core::model::side_rail::Act;
use ottospace_core::review::{Patch, Row};
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::scrollbar::{Bars, Fade};
use crate::ui::{self, dialog};
use crate::uses::Kept;
use crate::{Workspace, cut_text};

const ROW: f32 = 26.;
/// The functions a file's change is in shown over it, at most.
const FUNCTIONS: usize = 24;

/// What is being found.
#[derive(Default)]
pub(super) struct Asked {
    of: Option<(Of, u64)>,
    found: Option<Receiver<Option<Links>>>,
    since: Option<Instant>,
    /// The checkout's files, each parsed once.
    kept: Arc<Mutex<Kept>>,
    list: UniformListScrollHandle,
    bars: Bars,
}

/// The functions a change is in, each with the line it starts on now (from 0), in the file's order.
fn changed(patch: &Patch) -> Vec<(String, u32)> {
    let outline = &patch.outline[0];
    let parts = (0..outline.len()).filter_map(|at| outline.get(at));
    let function = |kind: &str| matches!(kind, "fn" | "function" | "method" | "constructor");
    let line = |row: u32| match patch.rows.get(row as usize)? {
        Row::Line { new, .. } => new.map(|n| n.saturating_sub(1)),
        Row::Hunk { .. } => None,
    };
    let changed = parts.filter(|part| function(part.kind) && part.changed != [0, 0]);
    changed.filter_map(|part| Some((part.name.clone(), line(part.at)?))).collect()
}

fn hue(uses: bool) -> gpui::Rgba {
    rgb(crate::look::by_day(if uses { USES } else { CALLERS }))
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Workspace {
    /// Each tick: who calls the picked function, found off the main thread, again once the change moved.
    pub(super) fn rail_links_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ask = self.model.rail_links_asked();
        let asked = &mut self.side_rail.links;
        if ask.is_none() {
            (asked.of, asked.found) = (None, None);
            return;
        }
        if asked.of != ask {
            let Some((of, _)) = ask.clone() else { return };
            let (send, found) = channel();
            let (roots, kept) = (self.model.checkout_roots(), asked.kept.clone());
            std::thread::spawn(move || {
                let _ = send.send(crate::uses::linked(&of, &roots, &kept));
                ottospace_mac::wake::post();
            });
            (asked.of, asked.found, asked.since) = (ask, Some(found), Some(Instant::now()));
            asked.list = Default::default();
            cx.notify();
            return;
        }
        let links = match asked.found.as_ref().map(Receiver::try_recv) {
            Some(Ok(links)) => links,
            // Its thread failed: as not found, never asked for ever.
            Some(Err(TryRecvError::Disconnected)) => None,
            _ => return,
        };
        asked.found = None;
        let Some((of, change)) = asked.of.take() else { return };
        if let Some(since) = asked.since.take() {
            let count = links.as_ref().map_or(0, |links| links.callers.len() + links.uses.len());
            let ms = since.elapsed().as_millis() as u64;
            crate::event_log::event("rail_links", serde_json::json!({ "ms": ms, "links": count }));
        }
        self.dispatch(Action::SideRail(Act::Linked { of, change, links }), Origin::System, window, cx);
        cx.notify();
    }

    /// The functions the open diff changes, over it: a click picks one, again lets it go.
    pub(super) fn rail_functions_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (patch, _) = self.side_rail.diff.rows.as_ref()?;
        let functions = changed(patch);
        if functions.is_empty() {
            return None;
        }
        let picked = self.model.rail_function().map(|picked| (picked.of.name.clone(), picked.of.line));
        let more = functions.len().saturating_sub(FUNCTIONS);
        let chips = functions.into_iter().take(FUNCTIONS).enumerate().map(|(n, of)| {
            let on = picked.as_ref() == Some(&of);
            let chip = div().id(("side-rail-function", n)).flex_none().h(px(20.)).px_2().rounded(px(5.));
            let chip = chip.flex().items_center().cursor_pointer().font_family(crate::terminal::font_family());
            let chip = if on {
                chip.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT))
            } else {
                chip.text_color(rgb(theme::MUTED)).hover(|s| s.bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT)))
            };
            chip.child(of.0.clone())
                .children(self.rail_mark(format!("function-{n}")))
                .tooltip(|_, cx| {
                    gpui::AnyView::from(cx.new(|_| crate::Tooltip("Who calls it, and what it uses".into())))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.rail_step(Step::Function { of: Some(of.clone()) }, window, cx)
                }))
        });
        let row = div().id("side-rail-functions").flex_none().h(px(30.)).px_3().flex().items_center().gap_1().text_xs();
        let row = row.overflow_x_scroll().border_b_1().border_color(rgb(theme::BORDER));
        let more = (more > 0).then(|| div().flex_none().text_color(rgb(theme::MUTED)).child(format!("+{more}")));
        Some(row.children(chips).children(more))
    }

    /// The picked function, and who calls it and what it uses: in the files' place while one is picked.
    pub(super) fn rail_links_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picked = self.model.rail_function()?;
        let (name, at) = (picked.of.name.clone(), format!("{}:{}", file_name(&picked.of.path), picked.of.line + 1));
        let (missed, links) = (picked.missed, picked.links.clone().map(Rc::new));
        let show = self.model.rail_links_shown();
        let sure = |ends: &[ottospace_core::model::rail_uses::End]| ends.iter().filter(|e| e.sure && !e.test).count();
        let [callers, uses] = links.as_ref().map_or([None; 2], |l| [Some(sure(&l.callers)), Some(sure(&l.uses))]);
        let close = div().id("side-rail-function-close").flex_none().size(px(22.)).rounded(px(5.));
        let close = close.flex().items_center().justify_center().cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER)));
        let close = close
            .child(svg().path("icons/dismiss.svg").size(px(11.)).text_color(rgb(theme::MUTED)))
            .children(self.rail_mark("function-close".into()))
            .tooltip(|_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip("Back to the files".into()))))
            .on_click(cx.listener(|this, _, window, cx| this.rail_step(Step::Function { of: None }, window, cx)));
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
            None if missed => said("Not found in this checkout's files as they are now"),
            None => said("Finding who calls it…"),
            Some(links) => {
                let lines: Rc<[LinkLine]> = self.model.rail_link_lines().into();
                let count = lines.len();
                let rows = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut gpui::App| {
                    range.map(|at| link_row(&lines[at], &links)).collect::<Vec<_>>()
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

/// `● rail_step ×2   review.rs:61`: the dot full where the change leaves its file alone.
fn link_row(line: &LinkLine, links: &Links) -> AnyElement {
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
        LinkLine::End { uses, at, touched } => {
            let ends = if *uses { &links.uses } else { &links.callers };
            let Some(end) = ends.get(*at) else { return row.into_any_element() };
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
        LinkLine::Rest { tests, perhaps, .. } => {
            let tests = (*tests > 0).then(|| format!("{tests} in tests"));
            let perhaps = (*perhaps > 0).then(|| format!("{perhaps} perhaps, by name alone"));
            let says = tests.into_iter().chain(perhaps).collect::<Vec<_>>().join(" · ");
            row.text_color(rgb(theme::MUTED)).child(format!("Not listed: {says}")).into_any_element()
        }
    }
}
