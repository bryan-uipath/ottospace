//! Reading a change over the side rail's code backdrop (`ottospace_core::model::rail_review`): its files,
//! as a tree or a list, one's diff beside them, and the city over them as a map.

use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

use gpui::{AnyElement, Context, UniformListScrollHandle, Window, div, point, prelude::*, px, svg, uniform_list};
use ottospace_core::model::city::At;
use ottospace_core::model::rail_review::{Line, Page, Step};
use ottospace_core::model::side_rail::{Act, Side, WIDTH};
use ottospace_core::review::{Base, File, Listing, Status};
use ottospace_core::viewer::Read;
use ottospace_core::{Action, Origin, theme};

use crate::ask_panel::test_run;
use crate::look::rgb;
use crate::scrollbar::{Bars, Fade};
use crate::ui::{self, dialog};
use crate::viewer::{self, Drawn, RailRead};
use crate::{Workspace, cut_text};

/// The files' card over the city, and their column beside a diff; the map over that.
const CARD: f32 = 380.;
const COLUMN: f32 = 360.;
const MAP: f32 = 250.;
const HEAD: f32 = 34.;
const ROW: f32 = 26.;
/// The most of the card its files take.
const LIST: f32 = 416.;
/// A diff's row, as `viewer` draws it.
const LINE: f32 = 18.;

/// The diff drawn there.
#[derive(Default)]
pub(super) struct Diff {
    /// What it was read of (`Model::rail_reads`).
    of: Option<(String, Base, String)>,
    reading: Option<Receiver<(Read, Option<RailRead>)>>,
    rows: Option<Drawn>,
    list: UniformListScrollHandle,
    bars: Bars,
}

impl Workspace {
    /// Each tick: the open file's diff read, again once its change moved.
    pub(super) fn rail_diff_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let of = self.model.rail_reads();
        let unread = self.model.rail_diff().is_some_and(|(_, view)| view.read == Read::Reading);
        let diff = &mut self.side_rail.diff;
        if of != diff.of || unread && diff.reading.is_none() {
            // The same file's stays on show until it is read again.
            if of.as_ref().map(|of| &of.0) != diff.of.as_ref().map(|of| &of.0) {
                (diff.rows, diff.list, diff.bars) = Default::default();
            }
            diff.reading = of.clone().map(|(path, base, _)| {
                let (send, read) = channel();
                let roots = self.model.checkout_roots();
                std::thread::spawn(move || {
                    let _ = send.send(viewer::read_rail(&path, &base, &roots));
                    ottospace_mac::wake::post();
                });
                read
            });
            diff.of = of;
            cx.notify();
        }
        let Some(Ok((read, rows))) = diff.reading.as_ref().map(Receiver::try_recv) else { return };
        diff.reading = None;
        diff.rows = rows.map(|(patch, marks)| (Rc::new(patch), Rc::new(marks)));
        if let Some((path, ..)) = diff.of.clone() {
            self.dispatch(Action::SideRail(Act::Read { path, read }), Origin::System, window, cx);
        }
        cx.notify();
    }

    /// `Effect::RailScroll`.
    pub(crate) fn rail_diff_scroll(&self, row: u32, cx: &mut Context<Self>) {
        let handle = self.side_rail.diff.list.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.), px(row as f32 * -LINE)));
        cx.notify();
    }

    /// `Effect::RailShift`.
    pub(crate) fn rail_diff_shift(&self, by: i64, cx: &mut Context<Self>) {
        let handle = self.side_rail.diff.list.0.borrow().base_handle.clone();
        let at = handle.offset();
        handle.set_offset(point(at.x, (at.y - px(by as f32 * LINE)).min(px(0.))));
        cx.notify();
    }

    /// Test runs: what is read there.
    pub(crate) fn rail_review_state(&self) -> Option<serde_json::Value> {
        let page = self.model.rail_page().filter(|_| test_run())?;
        let (path, view) = self.model.rail_diff().unzip();
        let handle = self.side_rail.diff.list.0.borrow().base_handle.clone();
        Some(serde_json::json!({
            "page": match page { Page::City => "city", Page::Files { map: true } => "map", Page::Files { .. } => "files" },
            "tree": self.model.rail_tree(),
            "lines": self.model.rail_lines().len(),
            "read": self.model.rail_done(),
            "open": path,
            "diff": view.map(|view| &view.read),
            "drawn": self.side_rail.diff.rows.is_some(),
            "top": -f32::from(handle.offset().y) / LINE,
        }))
    }

    fn rail_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Action::SideRail(Act::Review(step)), self.input, window, cx);
        cx.notify();
    }

    fn rail_mark(&self, id: String) -> Option<impl IntoElement + use<>> {
        test_run().then(|| self.controls.mark(format!("side-rail:{id}")))
    }

    /// The city alone with the files' card over it, far from the rail; or the files' column, a diff beside it.
    pub(super) fn rail_page_view(
        &mut self,
        side: Side,
        dir: &str,
        files: Rc<[File]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.model.rail_page().unwrap_or(Page::City);
        let map = match page {
            Page::City | Page::Files { map: true } => {
                let floor = crate::home::Floor::Rail;
                Some(self.render_city(floor, At::Rail, div().into_any_element(), cx))
            }
            Page::Files { map: false } => None,
        };
        let line = |d: gpui::Div| d.border_color(rgb(theme::BORDER));
        if page == Page::City {
            let lines = self.model.rail_lines().len();
            let tall = (lines as f32 * ROW).min(LIST);
            let list = (lines > 0).then(|| div().flex_none().h(px(tall)).child(self.rail_files(files.clone(), cx)));
            let card = div().absolute().top_4().w(px(CARD)).flex().flex_col().occlude().overflow_hidden();
            let card = if side == Side::Left { card.right_4() } else { card.left_4() };
            let card = line(card.rounded(px(9.)).border_1()).bg(rgb(theme::RAISED));
            let card = card.child(self.rail_head(dir, page, cx)).child(self.rail_counts(&files)).children(list);
            return div().absolute().inset_0().child(div().absolute().inset_0().children(map)).child(card).into_any();
        }
        let map = map.map(|city| {
            let button = |id: &'static str, icon, tip: &'static str, step: Step| {
                let click =
                    move |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                        this.rail_step(step.clone(), window, cx)
                    };
                line(div().size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).border_1())
                    .id(id)
                    .bg(rgb(theme::RAISED))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::SELECTED)))
                    .child(svg().path(icon).size(px(12.)).text_color(rgb(theme::TEXT)))
                    .children(self.rail_mark(id.into()))
                    .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                    .on_click(cx.listener(click))
            };
            let buttons = div().absolute().top_2().right_2().flex().gap_1().occlude();
            let buttons = buttons
                .child(button("city-expand", "icons/fill-expand.svg", "The city over the whole display", Step::Expand))
                .child(button("city-hide", "icons/dismiss.svg", "Hide the city", Step::City { on: false }));
            let map = line(div().flex_none().relative().h(px(MAP)).overflow_hidden().border_b_1());
            map.child(div().absolute().inset_0().child(city)).child(buttons)
        });
        let column = line(div().flex_none().w(px(COLUMN)).h_full().flex().flex_col().bg(rgb(theme::RAISED)));
        let column = if side == Side::Left { column.border_l_1() } else { column.border_r_1() };
        let list = div().flex_1().min_h_0().child(self.rail_files(files.clone(), cx));
        let column = column.children(map).child(self.rail_head(dir, page, cx)).child(self.rail_counts(&files));
        let page = div().absolute().inset_0().flex();
        let page = if side == Side::Left { page.flex_row_reverse() } else { page };
        page.child(column.child(list)).child(self.rail_diff_view(side, &files, cx)).into_any_element()
    }

    /// The checkout, a tree or a list, and the city while it is hidden.
    fn rail_head(&self, dir: &str, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tree = self.model.rail_tree();
        let option = |id: &'static str, label: &'static str, on: bool, step: Step| {
            dialog::segment(id, label, None, on, ui::State::Rest)
                .children(self.rail_mark(id.into()))
                .on_click(cx.listener(move |this, _, window, cx| this.rail_step(step.clone(), window, cx)))
        };
        let shapes = [
            option("tree", "Tree", tree, Step::Tree { on: true }),
            option("list", "List", !tree, Step::Tree { on: false }),
        ];
        let city = (page == Page::Files { map: false })
            .then(|| dialog::segments([option("city-show", "City", false, Step::City { on: true })], false));
        let head = div().flex_none().h(px(HEAD + 6.)).px_3().flex().items_center().gap_2().text_sm();
        head.border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(cut_text(ottospace_core::repos::name_of(dir)).flex_1())
            .children(city)
            .child(dialog::segments(shapes, false))
    }

    fn rail_counts(&self, files: &[File]) -> impl IntoElement + use<> {
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let says = match self.model.city_change(At::Rail).map(|change| &change.listing) {
            None | Some(Listing::Reading | Listing::Unlisted) => "Reading the change…".to_string(),
            Some(Listing::NoBase) => "No base branch to compare with".into(),
            Some(Listing::Unread) => "git could not read the change".into(),
            Some(Listing::Read { .. }) if files.is_empty() => "No changes from the base".into(),
            Some(Listing::Read { cut, .. }) => {
                let (n, more) = (files.len(), if *cut { "+" } else { "" });
                let noun = if n == 1 { "file" } else { "files" };
                format!("{} of {n}{more} {noun} read · +{added} −{removed}", self.model.rail_done())
            }
        };
        let line = div().flex_none().h(px(HEAD)).px_3().flex().items_center();
        line.text_xs().text_color(rgb(theme::MUTED)).child(says)
    }

    fn rail_files(&mut self, files: Rc<[File]>, cx: &mut Context<Self>) -> AnyElement {
        let lines: Rc<[Line]> = self.model.rail_lines().into();
        let open = self.model.rail_diff().map(|(path, _)| path.to_string());
        let rows = {
            let lines = lines.clone();
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let row = |at: usize| this.rail_row(at, &lines[at], &files, open.as_deref(), cx).into_any_element();
                range.map(row).collect()
            })
        };
        let handle = self.side_rail.code_list.clone();
        let list = uniform_list("side-rail-files", lines.len(), rows).track_scroll(handle.clone()).size_full();
        let handle = handle.0.borrow().base_handle.clone();
        let list = self.side_rail.code_bars.tracked_fade("side-rail-files", list, &handle, Fade::to(theme::RAISED));
        div().size_full().flex().flex_col().child(list).into_any_element()
    }

    /// A folder, folded by a click; or a file, whose diff a click opens. Each with its lines and its box.
    fn rail_row(
        &self,
        at: usize,
        line: &Line,
        files: &[File],
        open: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let tree = self.model.rail_tree();
        let count = |says: String, colour| div().flex_none().text_xs().text_color(rgb(colour)).child(says);
        let counts = |added: u32, removed: u32| {
            let added = (added > 0).then(|| count(format!("+{added}"), theme::ADDED));
            div()
                .flex_none()
                .flex()
                .gap_1()
                .children(added)
                .children((removed > 0).then(|| count(format!("−{removed}"), theme::REMOVED)))
        };
        let (path, depth, done) = match line {
            Line::Folder { path, depth, done, .. } => (path.clone(), *depth, *done),
            Line::File { at, depth, done } => {
                (files.get(*at).map(|file| file.path.clone()).unwrap_or_default(), *depth, *done)
            }
        };
        let tick = {
            let path = path.clone();
            crate::review_pane::done_box(("side-rail-done", at), done)
                .children(self.rail_mark(format!("done-{at}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.rail_step(Step::Done { path: path.clone() }, window, cx);
                }))
        };
        let shown = matches!(line, Line::File { .. }) && open == Some(path.as_str());
        let row = div().id(("side-rail-file", at)).h(px(ROW)).w_full().pr_3().flex().items_center().gap_2().text_sm();
        let row = row
            .pl(px(12. + depth.min(8) as f32 * 14.))
            .cursor_pointer()
            .when(shown, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .children(self.rail_mark(format!("file-{at}")));
        let faded = |d: gpui::Div| d.flex_1().min_w_0().flex().items_center().gap_2().when(done, |d| d.opacity(0.55));
        match line {
            Line::Folder { name, shut, added, removed, .. } => {
                let says = faded(div())
                    .text_color(rgb(theme::MUTED))
                    .child(ui::fold_mark(!shut).text_color(rgb(theme::MUTED)))
                    .child(cut_text(name.clone()).flex_1());
                row.child(says).children(shut.then(|| counts(*added, *removed))).child(tick).on_click(cx.listener(
                    move |this, _, window, cx| this.rail_step(Step::Folder { path: path.clone() }, window, cx),
                ))
            }
            Line::File { at, .. } => {
                let Some(file) = files.get(*at) else { return row };
                let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                let letter = div().flex_none().w(px(10.)).text_xs().text_color(rgb(file.status.colour()));
                let name = div()
                    .flex_none()
                    .max_w(gpui::relative(if tree { 1. } else { 0.6 }))
                    .truncate()
                    .child(name.to_string());
                let name = name.when(file.status == Status::Removed, |name| name.line_through());
                let dir = (!tree).then(|| cut_text(dir.to_string()).flex_1().text_xs().text_color(rgb(theme::MUTED)));
                let says = faded(div()).child(letter.child(file.status.letter())).child(name).children(dir);
                row.child(says)
                    .children(file.binary.then(|| count("binary".into(), theme::MUTED)))
                    .child(counts(file.added, file.removed))
                    .child(tick)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let diff = Action::CityDiff { at: At::Rail, id: path.clone(), hunk: None };
                        this.dispatch(diff, this.input, window, cx);
                        cx.notify();
                    }))
            }
        }
    }

    /// The open file's name, its lines and its box, over its diff.
    fn rail_diff_view(&mut self, side: Side, files: &[File], cx: &mut Context<Self>) -> AnyElement {
        let pane = div().flex_1().min_w_0().h_full().flex().flex_col().bg(rgb(theme::BACKGROUND));
        let said = |says: &'static str| {
            let place = div().flex_1().flex().items_center().justify_center().p_4().text_sm();
            place.text_color(rgb(theme::MUTED)).child(says)
        };
        let Some((path, view)) = self.model.rail_diff() else {
            let says = if files.is_empty() { "Nothing to read here yet" } else { "Choose a file to read its change" };
            return pane.child(said(says)).into_any_element();
        };
        let (path, view) = (path.to_string(), view.clone());
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let of = self.model.rail_lines();
        let done = of.iter().any(|line| {
            matches!(line, Line::File { at, done: true, .. } if files.get(*at).is_some_and(|file| file.path == path))
        });
        let count = |says: String, colour| div().flex_none().text_color(rgb(colour)).child(says);
        let lines = match &view.read {
            Read::Diff { added, removed, .. } => {
                let added = (*added > 0).then(|| count(format!("+{added}"), theme::ADDED));
                Some([added, (*removed > 0).then(|| count(format!("−{removed}"), theme::REMOVED))])
            }
            _ => None,
        };
        let tick =
            {
                let path = path.clone();
                crate::review_pane::done_box(("side-rail-diff-done", 0), done)
                    .children(self.rail_mark("diff-done".into()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.rail_step(Step::Done { path: path.clone() }, window, cx)
                    }))
            };
        // Clear of the rail, out over it.
        let clear = px(if self.model.side_rail().is_some_and(|rail| rail.pinned) { 16. } else { WIDTH as f32 + 12. });
        let head = div().flex_none().h(px(HEAD + 6.)).px_4().flex().items_center().gap_2().text_sm();
        let head = head
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .map(|head| if side == Side::Left { head.pl(clear) } else { head.pr(clear) })
            .child(div().flex_none().max_w(gpui::relative(0.6)).truncate().child(name.to_string()))
            .child(cut_text(dir.to_string()).flex_1().text_xs().text_color(rgb(theme::MUTED)))
            .children(lines.into_iter().flatten().flatten().map(|count| count.text_xs()))
            .child(tick);
        let body = match (&view.read, self.side_rail.diff.rows.clone()) {
            (Read::Diff { .. }, Some(rows)) => {
                let act = |of: fn(u32) -> Step| -> Rc<dyn Fn(u32, &mut Window, &mut gpui::App)> {
                    let ws = cx.weak_entity();
                    Rc::new(move |at, window, cx| drop(ws.update(cx, |this, cx| this.rail_step(of(at), window, cx))))
                };
                let (turn, go) = (act(|at| Step::Fold { at }), act(|at| Step::Moved { at }));
                let diff = &mut self.side_rail.diff;
                let list =
                    viewer::rail_rows(&view, rows, turn, go, self.controls.clone()).track_scroll(diff.list.clone());
                let handle = diff.list.0.borrow().base_handle.clone();
                diff.bars.begin();
                let list = diff.bars.tracked_fade("side-rail-diff", list, &handle, Fade::to(theme::BACKGROUND));
                div().flex_1().min_h_0().flex().flex_col().child(list)
            }
            (Read::Reading | Read::Diff { .. }, _) => said("Reading the diff…"),
            (Read::NoChange, _) => said("No line of it changed"),
            (Read::Binary, _) => said("A binary file: no lines to show"),
            (Read::TooLarge { .. }, _) => said("Too large to show here"),
            _ => said("git could not read its change"),
        };
        pane.child(head).child(body).into_any_element()
    }
}
