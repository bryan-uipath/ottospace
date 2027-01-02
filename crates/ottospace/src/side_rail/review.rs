//! Reading a change over the side rail's code backdrop (`ottospace_core::model::rail_review`): its files,
//! as a tree or a list, one's diff beside them, and the city over them as a map.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Pixels, StyledText, UniformListScrollHandle, Window, div, prelude::*, px, svg, uniform_list,
};
use ottospace_core::changes::Area;
use ottospace_core::model::city::At;
use ottospace_core::model::rail_commits::CommitLine;
use ottospace_core::model::rail_history::StandsPr;
use ottospace_core::model::rail_review::{Line, Page, RAIL, Reads, Step};
use ottospace_core::model::side_rail::{Act, Side, WIDTH};
use ottospace_core::motion::{Anim, Why};
use ottospace_core::review::{File, Listing, Page as Sheet, Pick, Status};
use ottospace_core::viewer::{Read, Viewer};
use ottospace_core::{Action, Origin, theme};

use crate::ask_panel::test_run;
use crate::look::rgb;
use crate::motion::{Clock, Slide};
use crate::scrollbar::Fade;
use crate::ui::{self, dialog};
use crate::viewer::{self, Drawn, LINE, RailRead, Whole};
use crate::{Workspace, cut_text};

/// The files' column, beside the city or a diff; the map over it there.
pub(super) const COLUMN: f32 = 360.;
const MAP: f32 = 250.;
const HEAD: f32 = 34.;
pub(super) const ROW: f32 = 26.;

/// The diff drawn there.
#[derive(Default)]
pub(super) struct Diff {
    /// What it was read of (`Model::rail_reads`).
    of: Option<Reads>,
    reading: Option<Reading>,
    pub(super) rows: Option<Drawn>,
    /// The checkout and its open file whose row the list last scrolled to: another (`]f`), and it scrolls again.
    pub(super) listed: Option<(String, (String, bool))>,
    /// Where its viewer was scrolled as last drawn.
    list: UniformListScrollHandle,
    /// Files likely next, read ahead of their click, the newest last.
    ahead: Vec<Ahead>,
    /// The last one asked for that has to wait its turn; whether the open one was read ahead.
    due: Option<(Area, String)>,
    early: bool,
    /// The whole change `Model::rail_change_id` names, one read for every file's moved code.
    whole: (u64, Whole),
    /// Held by each read ahead on its way: a pointer over many files starts few.
    busy: Arc<()>,
    /// The file before, as drawn: it fades while the next is read.
    was: Option<(Viewer, Drawn, UniformListScrollHandle)>,
    /// As last drawn.
    view: Option<Viewer>,
    /// Since the file was clicked, until it is read; then its rows come on.
    wait: Option<Clock>,
    /// The click its wait is logged from; none once the user left it unread.
    asked: Option<Instant>,
    come: Option<Clock>,
}

/// A diff read before its click, of the whole change `change` (`Model::rail_change_id`).
struct Ahead {
    of: Reads,
    change: u64,
    read: Reading,
}

/// With how long it took.
type Reading = Receiver<((Read, Option<RailRead>), Duration)>;

/// The city's way between the display and the map.
const MAP_MS: f32 = 420.;
/// The longest it waits for its image.
const HELD: Duration = Duration::from_millis(250);
/// The file before fades over this long; past `RAIN_MS` the wait shows. Its clock's length: no read's.
const FADE_MS: f32 = 160.;
const RAIN_MS: f32 = 280.;
const WAIT: Duration = Duration::from_secs(60);
const COME: Duration = Duration::from_millis(160);
/// The files read ahead at most, and at once.
const AHEAD: usize = 4;
const AT_ONCE: usize = 2;

fn count(says: String, colour: theme::Token) -> gpui::Div {
    div().flex_none().text_xs().text_color(rgb(colour)).child(says)
}

/// `+12 −3`, less one that is none.
pub(super) fn counts(added: u32, removed: u32) -> gpui::Div {
    let added = (added > 0).then(|| count(format!("+{added}"), theme::ADDED));
    let removed = (removed > 0).then(|| count(format!("−{removed}"), theme::REMOVED));
    div().flex_none().flex().gap_1().children(added).children(removed)
}

/// The heading over the uncommitted files, or the committed ones.
fn rail_group(at: usize, local: bool, files: usize, added: u32, removed: u32) -> gpui::Stateful<gpui::Div> {
    let row = div().id(("side-rail-file", at)).h(px(ROW)).w_full().px_3().flex().items_center().gap_2().text_xs();
    row.text_color(rgb(theme::MUTED))
        .child(if local { "Uncommitted" } else { "Committed" })
        .child(div().flex_1().child(files.to_string()))
        .child(counts(added, removed))
}

/// `of`'s diff, read off the main thread.
fn read_of(of: Reads, roots: Vec<String>, whole: Whole, busy: Arc<()>) -> Reading {
    let (send, read) = channel();
    std::thread::spawn(move || {
        let start = Instant::now();
        let read = viewer::read_rail(&of, &roots, &whole);
        let _ = send.send((read, start.elapsed()));
        drop(busy);
        ottospace_mac::wake::post();
    });
    read
}

/// Code falling down the pane while a diff takes its time, `s` seconds in: each column a bright head and
/// its tail. The letters stay, their light moves: no line is shaped again.
fn rain(s: f32, window: &Window) -> gpui::Div {
    const LETTERS: &[u8] = b"{}[]()<>=+-*/&|;:._01fnletmutmatchifselfOkErr";
    const TAIL: f32 = 14.;
    const LEVELS: f32 = 6.;
    let mix = |n: usize| (n as u32).wrapping_mul(0x9E37_79B1).rotate_left(13).wrapping_mul(0x85EB_CA6B) >> 8;
    let size = window.viewport_size();
    let rows = ((f32::from(size.height) / LINE) as usize).min(120);
    let columns = (((f32::from(size.width) - COLUMN) / 7.2) as usize).clamp(1, 220);
    let light = |row: usize, column: usize| {
        let seed = mix(column + 1);
        // Two columns in five, each at its own pace.
        if seed % 5 > 1 {
            return 0;
        }
        let (pace, round) = (16. + (seed % 17) as f32, rows as f32 + TAIL);
        let head = (s * pace + (seed / 5 % 97) as f32 / 97. * round) % round;
        let behind = head - row as f32;
        if (0. ..TAIL).contains(&behind) { ((1. - behind / TAIL) * LEVELS).ceil() as u8 } else { 0 }
    };
    let line = |row: usize| {
        let text: String =
            (0..columns).map(|at| LETTERS[mix(row * 251 + at) as usize % LETTERS.len()] as char).collect();
        let mut runs: Vec<(std::ops::Range<usize>, u8)> = Vec::new();
        for column in 0..columns {
            let level = light(row, column);
            match runs.last_mut() {
                Some((run, last)) if *last == level => run.end = column + 1,
                _ => runs.push((column..column + 1, level)),
            }
        }
        let styles = runs.into_iter().map(|(run, level)| {
            let colour = gpui::Hsla::from(rgb(theme::ADDED)).opacity(f32::from(level) / LEVELS * 0.7);
            (run, gpui::HighlightStyle { color: Some(colour), ..Default::default() })
        });
        div().h(px(LINE)).whitespace_nowrap().child(StyledText::new(text).with_highlights(styles))
    };
    // GPUI mixes a run's light with its line's own colour: the pane's, so an unlit letter is not seen.
    let rain = div()
        .size_full()
        .overflow_hidden()
        .text_color(rgb(theme::BACKGROUND))
        .font_family(crate::terminal::font_family())
        .text_xs();
    rain.opacity((s / 0.25).min(1.)).children((0..rows).map(line))
}

fn checks_color(checks: ottospace_core::prs::Checks) -> theme::Token {
    use ottospace_core::prs::Checks;
    match checks {
        Checks::Passing => theme::DONE,
        Checks::Running => theme::WARNING,
        Checks::Failing => theme::ERROR,
        Checks::None | Checks::NotRead => theme::MUTED,
    }
}

impl Workspace {
    /// Each tick: the open file's diff read, again once its change moved.
    pub(super) fn rail_diff_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let id = self.model.rail_change_id();
        if self.model.rail_page().is_some() && self.side_rail.diff.whole.0 != id {
            self.side_rail.diff.whole = (id, Whole::default());
            // Listed: its first file, and with it the change's moved code, ready for the first click.
            if let Some(first) = self.model.rail_next().map(|(area, path)| (area, path.to_string())) {
                self.rail_ahead(first.0, first.1);
            }
        }
        let diff = &mut self.side_rail.diff;
        if Arc::strong_count(&diff.busy) <= AT_ONCE
            && let Some(due) = diff.due.take()
        {
            self.rail_ahead(due.0, due.1);
        }
        // Out of sight, it stays as it is: back again, the user is where they were.
        let Some(of) = self.model.rail_reads() else {
            self.side_rail.diff.asked = None;
            return;
        };
        let unread = self.model.rail_diff().is_some_and(|(_, view)| view.read == Read::Reading);
        let diff = &mut self.side_rail.diff;
        if diff.of.as_ref() != Some(&of) || unread && diff.reading.is_none() {
            // Read again as its change moved, the same file's stays on show; opened, it is waited for.
            if unread {
                if let Some((view, rows)) = diff.view.take().zip(diff.rows.take()) {
                    diff.was = Some((view, rows, std::mem::take(&mut diff.list)));
                }
                diff.list = Default::default();
                let mut wait = Clock::new(Anim::RailWait, None, WAIT);
                wait.begin(Instant::now());
                diff.asked = Some(Instant::now());
                (diff.wait, diff.come) = (Some(wait), None);
            }
            diff.ahead.retain(|ahead| ahead.change == id);
            let ahead = diff.ahead.iter().position(|ahead| ahead.of == of).map(|at| diff.ahead.remove(at).read);
            diff.early = ahead.is_some();
            let read = ahead.unwrap_or_else(|| {
                read_of(of.clone(), self.model.checkout_roots(), diff.whole.1.clone(), Default::default())
            });
            (diff.reading, diff.of) = (Some(read), Some(of.clone()));
            cx.notify();
        }
        let diff = &mut self.side_rail.diff;
        let Some(Ok(((read, rows), took))) = diff.reading.as_ref().map(Receiver::try_recv) else { return };
        // git failed ahead of the click: asked again now.
        let early = std::mem::take(&mut diff.early);
        if early && read == Read::Unreadable {
            diff.reading = Some(read_of(of, self.model.checkout_roots(), diff.whole.1.clone(), Default::default()));
            return;
        }
        diff.reading = None;
        diff.rows = rows.map(|(patch, marks)| (Rc::new(patch), Rc::new(marks)));
        if let Some(mut wait) = diff.wait.take() {
            if let Some(asked) = diff.asked.take() {
                let rows = diff.rows.as_ref().map_or(0, |(patch, _)| patch.rows.len());
                let [ms, read_ms] = [asked.elapsed(), took].map(|time| time.as_millis() as u64);
                let fields = serde_json::json!({ "ms": ms, "read_ms": read_ms, "ahead": early, "rows": rows });
                crate::event_log::event("rail_diff", fields);
            }
            wait.end();
            let mut come = Clock::new(Anim::RailDiff, None, COME);
            come.begin(Instant::now());
            (diff.come, diff.was) = (Some(come), None);
        }
        let rows = diff.rows.clone();
        let tells = self.rail_viewer(&of.path, rows);
        self.dispatch(Action::SideRail(Act::Read { of, read }), Origin::System, window, cx);
        for told in tells {
            self.dispatch(told, Origin::System, window, cx);
        }
        if let Some(next) = self.model.rail_next().map(|(area, path)| (area, path.to_string())) {
            self.rail_ahead(next.0, next.1);
        }
        cx.notify();
    }

    /// File `path`'s diff read before its click; with too many on their way, once one is done.
    pub(super) fn rail_ahead(&mut self, area: Area, path: String) {
        let (of, change) = (self.model.rail_reads_of(area, &path), self.model.rail_change_id());
        let open = self.model.rail_reads();
        let diff = &mut self.side_rail.diff;
        let Some(of) = of.filter(|of| open.as_ref() != Some(of)) else { return };
        if diff.ahead.iter().any(|ahead| ahead.of == of && ahead.change == change) {
            return;
        }
        if Arc::strong_count(&diff.busy) > AT_ONCE {
            diff.due = Some((area, path));
            return;
        }
        let read = read_of(of.clone(), self.model.checkout_roots(), diff.whole.1.clone(), diff.busy.clone());
        diff.ahead.push(Ahead { of, change, read });
        if diff.ahead.len() > AHEAD {
            diff.ahead.remove(0);
        }
    }

    /// Whether its window, on the rail's display, is in sight; none: it is drawn in ottospace's.
    pub(crate) fn rail_diff_seen(&self, cx: &mut Context<Self>) -> Option<bool> {
        if self.model.code_here() {
            return None;
        }
        let view = self.side_rail.panels[6].handle()?.update(cx, |_, window, _| crate::ns_view(window)).ok()??;
        // SAFETY: GPUI's own view of a live window, on the main thread.
        let shows = unsafe { ottospace_mac::window::visible(view) };
        Some(shows && self.model.side_rail_code_seen() && self.model.stage().is_none())
    }

    /// Its rows are on show.
    pub(crate) fn rail_diff_drawn(&self) -> bool {
        self.side_rail.diff.rows.is_some()
            && self.model.rail_diff().is_some_and(|(_, view)| matches!(view.read, Read::Diff { .. }))
    }

    /// Test runs: what is read there.
    pub(crate) fn rail_review_state(&self) -> Option<serde_json::Value> {
        if !test_run() {
            return None;
        }
        let (page, places) = (self.model.rail_page(), self.model.rail_places());
        if page.is_none() && places.is_none() {
            return None;
        }
        let places = places.map(|places| {
            let row = |place: &ottospace_core::model::rail_places::Place| {
                let part = format!("{:?}", place.part).to_lowercase();
                serde_json::json!({ "path": place.path, "part": part, "lines": place.lines, "shown": place.shown })
            };
            places.iter().map(row).collect::<Vec<_>>()
        });
        let (path, view) = self.model.rail_diff().unzip();
        Some(serde_json::json!({
            "page": page.map(|page| match page { Page::City => "city", Page::Files { map: true } => "map", Page::Files { .. } => "files" }),
            "places": places,
            "tree": self.model.rail_tree(),
            "lines": self.model.rail_lines().len(),
            "read": self.model.rail_done(),
            "uncommitted": self.model.city_change(At::Rail).map(|change| change.local_files().len()),
            "commits": self.model.rail_commits().len(),
            "history": self.model.rail_history_listed(),
            "stands": self.model.rail_stands(crate::now_ms()),
            "past": self.model.rail_past().is_some(),
            "commit": self.model.rail_commit().map(|commit| &commit.subject),
            "lights": self.model.rail_lit_commit().map(|commit| &commit.subject),
            "commit_prs": self.model.rail_commit_lines().iter().filter_map(|line| match line {
                CommitLine::Pr { number, commits, shut, .. } => {
                    Some(serde_json::json!({ "number": number, "commits": commits, "shut": shut }))
                }
                _ => None,
            }).collect::<Vec<_>>(),
            "unread": self.model.empty_folder(At::Rail).is_some_and(|root| self.model.prs_unread(root).is_some()),
            "refreshing": self.model.empty_folder(At::Rail).is_some_and(|root| self.model.prs_refreshing(root)),
            "checks": self.model.empty_folder(At::Rail).and_then(|root| self.model.shown_pr(root)?.checks_word()),
            "last": self.model.rail_is_last(),
            "away": self.model.code_away_on(),
            "kept": self.model.rail_pick_kept(),
            "open": path,
            "fate": self.model.rail_shown_file().and_then(|file| file.fate(80)),
            "brief": self.model.rail_brief_shown(),
            "open_uncommitted": self.model.rail_is_local(),
            "function": self.model.rail_function().map(|picked| serde_json::json!({
                "name": picked.of.name,
                "missed": picked.missed,
                "callers": picked.links.as_ref().map(|links| links.callers.len()),
                "uses": picked.links.as_ref().map(|links| links.uses.len()),
                "arcs": self.city_arcs_drawn(),
            })),
            "diff": view.map(|view| &view.read),
            "seen": self.model.rail_seen_changes(),
            "tour": self.model.touring(RAIL).and_then(crate::review_pane::tour_state),
            "keys": self.model.rail_keys(),
            "row": self.model.rail_row(&self.model.rail_lines()),
            "stack": self.model.empty_folder(At::Rail).map(|root| self.stack_json(root, At::Rail)),
            "drawn": self.side_rail.diff.rows.is_some(),
        }))
    }

    pub(super) fn rail_step(&mut self, step: Step, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::SideRail(Act::Review(step)), self.input, window, cx);
        cx.notify();
    }

    /// A changed file's diff there, with the keyboard.
    pub(super) fn rail_file(&mut self, path: String, local: bool, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::SideRail(Act::Review(Step::File { path, local })), self.input, window, cx);
        self.rail_take(window, cx);
        cx.notify();
    }

    /// The user's click on the pull request's title.
    pub(super) fn rail_brief(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.rail_step(Step::Brief, window, cx);
        self.rail_take(window, cx);
    }

    pub(super) fn rail_mark(&self, id: String) -> AnyElement {
        self.controls.mark(format!("side-rail:{id}"))
    }

    /// The files' column, far from the rail, and beside it the city; or a file's diff, the city a map over the
    /// column.
    pub(super) fn rail_page_view(
        &mut self,
        side: Side,
        area: gpui::Size<Pixels>,
        dir: &str,
        files: Rc<[File]>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.model.rail_page().unwrap_or(Page::City);
        let lines: Rc<[Line]> = self.model.rail_lines().into();
        // How far the city is into the map (0: beside the column).
        let calm = crate::dial::calm().then_some(Why::ReduceMotion);
        let files_shown = page != Page::City;
        let hidden = page == Page::Files { map: false };
        let (share, moves) = if hidden {
            self.rail_city_still(window);
            self.side_rail.map = None;
            (1., false)
        } else {
            let new = || if files_shown { Slide::rested(MAP_MS) } else { Slide::default() };
            // Off its live layer first: that shows only where the page leaves room.
            let live = calm.is_none() && self.rail_city_live();
            let (map, held) = (self.side_rail.map.get_or_insert_with(new), &mut self.side_rail.map_held);
            let hold = || {
                let mut hold = Clock::new(Anim::RailMap, None, HELD);
                hold.begin(Instant::now());
                hold
            };
            let waits = live && map.open() != files_shown && held.get_or_insert_with(hold).frame(window).is_some();
            // None in time: there at once, on its layer.
            let mut at_once = calm;
            if !waits && let Some(mut hold) = held.take() {
                hold.end();
                at_once = at_once.or(live.then_some(Why::Late));
            }
            let (share, moves) = map.frame(Anim::RailMap, files_shown != waits, at_once, MAP_MS, window);
            (share, moves || waits)
        };
        let whole = share == 0.;
        // Whole, beside the files' column; as a map, over it.
        let whole_size = gpui::size(area.width - px(COLUMN), area.height);
        // One picture both ways, the whole city's: scaled, never framed anew on its way.
        self.city_goal(moves.then_some(whole_size));
        let (of, arcs) = match self.model.rail_function() {
            // The small map has room for few.
            Some(picked) => (picked.of.path.clone(), self.model.rail_arcs(if files_shown { 6 } else { 14 })),
            None => Default::default(),
        };
        self.city_arcs(&of, arcs);
        let map = (!hidden).then(|| {
            let city = self.render_city(crate::home::Floor::Rail, At::Rail, div().into_any_element(), cx);
            // On its way it takes no click, nor what is under it: neither is where it will be.
            let still = moves.then(|| div().absolute().inset_0().occlude());
            div().absolute().inset_0().child(city).children(still)
        });
        let line = |d: gpui::Div| d.border_color(rgb(theme::BORDER));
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
                    .child(self.rail_mark(id.into()))
                    .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                    .on_click(cx.listener(click))
            };
            let buttons = div().absolute().top_2().right_2().flex().gap_1().occlude();
            let buttons = buttons
                .child(button("city-expand", "icons/fill-expand.svg", "The city over the whole display", Step::Expand))
                .child(button("city-hide", "icons/dismiss.svg", "Hide the city", Step::City { on: false }));
            // From its place beside the column to the room at the column's top.
            let between = |from: Pixels, to: Pixels| from + (to - from) * share;
            let (off, map) = (between(px(COLUMN), px(0.)), div().absolute().top_0().overflow_hidden());
            let map = if side == Side::Left { map.right(off) } else { map.left(off) };
            let map = map.w(between(whole_size.width, px(COLUMN))).h(between(area.height, px(MAP)));
            if whole {
                return map.child(city);
            }
            let map = line(map.border_b_1());
            let map = if side == Side::Left { map.border_l_1() } else { map.border_r_1() };
            map.child(city).child(buttons)
        });
        let column = line(div().flex_none().w(px(COLUMN)).h_full().flex().flex_col());
        let column = if side == Side::Left { column.border_l_1() } else { column.border_r_1() };
        // Opened by the checkout's name, the others are in the files' place.
        let places = self.rail_places_view(theme::RAISED, cx);
        let links = if places.is_none() { self.rail_links_view(cx) } else { None };
        let own = places.is_none() && links.is_none();
        // With no change to read, the branch's history.
        let listed = own && self.model.rail_history_listed();
        let past = own.then(|| self.rail_past_view(cx)).flatten();
        let stands = own.then(|| self.rail_stands_view(dir, cx)).flatten();
        let counts = (own && !listed && past.is_none()).then(|| self.rail_counts(dir, &files, cx));
        let progress = counts.is_some().then(|| self.rail_progress(cx)).flatten();
        // Its branch's here: none of a machine's.
        let strip = (counts.is_some() && self.model.code_away().is_none())
            .then(|| self.stack_strip(dir, At::Rail, cx))
            .flatten();
        let history = listed.then(|| self.rail_history_view(cx));
        let list =
            places.or(links).or(history).unwrap_or_else(|| self.rail_files(dir, files.clone(), lines, moves, cx));
        let list = div().flex_1().min_h_0().child(list);
        let commits = (own && !listed).then(|| self.rail_commits_view(cx)).flatten();
        // The map's room stays open: a live layer shows through it.
        let below = div().flex_1().min_h_0().flex().flex_col().bg(rgb(theme::RAISED));
        let below = below
            .children(self.rail_function_view(cx))
            .child(self.rail_head(dir, page, cx))
            .children(stands)
            .children(strip)
            .children(past)
            .children(counts)
            .children(progress)
            .child(list)
            .children(commits);
        let column = column.children(map.is_some().then(|| div().flex_none().h(px(MAP * share)))).child(below);
        let page = div().absolute().inset_0().flex();
        let page = if side == Side::Left { page.flex_row_reverse() } else { page };
        // The whole city's place stays open for its live layer.
        let diff = (!whole).then(|| self.rail_diff_view(side, &files, window, cx));
        let page = page.child(column).children(diff);
        page.children(map).into_any_element()
    }

    /// How far from its right edge the city has its tools: clear of a rail that comes out over the whole one.
    pub(crate) fn rail_tools_off(&self) -> f32 {
        let over = self.model.side_rail().is_some_and(|rail| rail.side == Side::Right && !rail.pinned);
        if over && self.model.rail_page() == Some(Page::City) { 8. + WIDTH as f32 } else { 8. }
    }

    /// The checkout, a tree or a list, and the city while it is hidden.
    fn rail_head(&self, dir: &str, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tree = self.model.rail_tree();
        let option = |id: &'static str, label: &'static str, on: bool, step: Step| {
            dialog::segment(id, label, None, on, ui::State::Rest)
                .child(self.rail_mark(id.into()))
                .on_click(cx.listener(move |this, _, window, cx| this.rail_step(step.clone(), window, cx)))
        };
        let shapes = [
            option("tree", "Tree", tree, Step::Tree { on: true }),
            option("list", "List", !tree, Step::Tree { on: false }),
        ];
        let city = (page == Page::Files { map: false })
            .then(|| dialog::segments([option("city-show", "City", false, Step::City { on: true })], false));
        let open = self.model.rail_places_shown();
        let name = div().id("side-rail-places").min_w_0().h(px(24.)).px_1p5().ml(px(-6.)).rounded(px(6.));
        let name = name.flex().items_center().gap_1().cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER)));
        let name = name
            .child(cut_text(ottospace_core::repos::name_of(dir)))
            .child(ui::fold_mark(open).flex_none().text_color(rgb(theme::MUTED)))
            .child(self.rail_mark("places".into()))
            .tooltip(|_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip("Your worktrees and repositories".into()))))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::Places { on: !open }, window, cx)));
        let keep = self.model.rail_pick_kept().map(|kept| self.rail_keep_button(kept, cx));
        // The workspace on show has no checkout: whose this is.
        let last = (self.model.rail_is_last())
            .then(|| div().flex_none().child("last workspace").text_xs().text_color(rgb(theme::MUTED)));
        let on = self.model.code_away_on().map(|on| div().flex_none().child(format!("on {on}")));
        let last = last.or(on.map(|on| on.text_xs().text_color(rgb(theme::MUTED))));
        let head = div().flex_none().h(px(HEAD + 6.)).px_3().flex().items_center().gap_2().text_sm();
        head.border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(div().flex_1().min_w_0().flex().items_center().gap_1().child(name).children(last).children(keep))
            .children(city)
            // No files there while the others are listed.
            .children((!open && !self.model.rail_history_listed()).then(|| dialog::segments(shapes, false)))
    }

    fn rail_counts(&self, dir: &str, files: &[File], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let change = self.model.city_change(At::Rail);
        let listing = change.map(|change| &change.listing);
        let cut = matches!(listing, Some(Listing::Read { cut: true, .. }))
            || change.is_some_and(|change| change.head.is_none() && matches!(change.local, Some((_, true))));
        let cut = self.model.rail_commit().map_or(cut, |commit| commit.cut);
        let away = self.model.look_says();
        let says = match listing {
            None | Some(Listing::Unlisted) if let Some(says) = &away => says.clone(),
            None | Some(Listing::Reading | Listing::Unlisted) => "Reading the change…".to_string(),
            Some(Listing::Unread) => self.model.unread_why(dir),
            Some(_) if files.is_empty() && self.model.rail_commit().is_some() => {
                "No file changed in this commit".into()
            }
            // With no base, what is not committed is there all the same.
            Some(_) if !files.is_empty() => {
                let (n, more) = (files.len(), if cut { "+" } else { "" });
                let noun = if n == 1 { "file" } else { "files" };
                format!("{} of {n}{more} {noun} read · +{added} −{removed}", self.model.rail_done())
            }
            Some(Listing::NoBase) => "No base branch to compare with".into(),
            Some(Listing::Read { .. }) => "No changes from the base".into(),
        };
        let line = div().flex_none().h(px(HEAD)).px_3().flex().items_center().gap_2();
        let says = match away {
            Some(old) if !matches!(listing, None | Some(Listing::Unlisted)) => format!("{says} · {old}"),
            _ => says,
        };
        let line = line.text_xs().text_color(rgb(theme::MUTED)).child(cut_text(says).flex_1());
        line.children(self.tour_button(RAIL, cx))
    }

    /// How far the change is read, over its files (`progress_bar`).
    fn rail_progress(&self, cx: &Context<Self>) -> Option<gpui::Div> {
        let (locals, pages) = self.model.rail_pages();
        if pages.is_empty() {
            return None;
        }
        let (brief, local) = (self.model.rail_brief_shown(), self.model.rail_is_local());
        let open = self.model.rail_diff().map(|(path, _)| path);
        let piece = |page: &Sheet| match page.pick {
            Pick::File(_) => {
                let at = !brief && open == Some(page.name()) && local == (page.row < locals);
                (format!("side-rail:piece-{}", page.row), at)
            }
            _ => ("side-rail:piece-brief".into(), brief),
        };
        let bar = self.progress_bar(COLUMN, &pages, piece, cx, move |this, page, window, cx| match &page.pick {
            Pick::File(path) => this.rail_file(path.clone(), page.row < locals, window, cx),
            _ => this.rail_brief(window, cx),
        });
        Some(bar)
    }

    /// `Open as #684 · failing`, `Merged as #684 2h ago`: a click opens it, its card (merged: the branch's own) on hover.
    pub(super) fn rail_pr_mark(&self, dir: &str, pr: StandsPr, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.model.shown_pr(dir);
        let card = shown.map(|pr| (pr.card(), checks_color(pr.summary().checks)));
        let merged = self.model.checkout_history(dir).join("\n");
        let color = if pr.merged() { theme::MUTED } else { card.as_ref().map_or(theme::MUTED, |(_, color)| *color) };
        let word = div().when(pr.merged(), |word| word.text_color(rgb(theme::MERGED))).child(pr.word);
        let mark =
            div().id("side-rail-pr").relative().flex_none().flex().items_center().px_1().ml(px(-4.)).rounded_sm();
        let mark = mark
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .child(word)
            .child(format!(" as #{}", pr.number))
            .children(pr.then.as_ref().map(|_| pr.gap()))
            .children(pr.then.clone().map(|then| div().text_color(rgb(color)).child(then)))
            .child(self.rail_mark("pr".into()))
            .tooltip(move |_, cx| match card.clone() {
                Some((card, color)) => gpui::AnyView::from(cx.new(|_| crate::progress::PrCard(card, color))),
                None => gpui::AnyView::from(cx.new(|_| crate::Tooltip(merged.clone().into()))),
            });
        mark.on_click(cx.listener(|this, e: &gpui::ClickEvent, window, cx| {
            this.rail_pr_open(e.modifiers().platform, window, cx);
        }))
    }

    /// `↻` after the pull request: GitHub asked again now, for its checks and new pushes; lit while it is.
    pub(super) fn rail_refresh(&self, dir: &str, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.model.shown_pr(dir)?;
        let asking = self.model.prs_refreshing(dir);
        let failed = self.model.prs_unread(dir);
        let came = self.model.pr_repo(dir).and_then(|repo| self.prs.came(repo));
        let tip = match came.map(|at| ottospace_core::activity::ago(at, crate::now_ms())) {
            _ if asking => "Checking GitHub…".to_string(),
            _ if let Some(why) = failed => format!("Checking GitHub failed: {why}. Click to try again"),
            Some(ago) => format!("Check GitHub for new pushes · checked {ago}"),
            None => "Check GitHub for new pushes".into(),
        };
        let button =
            div().id("side-rail-refresh").relative().flex_none().w(px(18.)).flex().justify_center().rounded_sm();
        let button = button
            .text_color(rgb(match (asking, failed) {
                (true, _) => theme::PRIMARY,
                (_, Some(_)) => theme::WARNING,
                _ => theme::MUTED,
            }))
            .when(!asking, |button| button.cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER_STRONG))))
            .child("↻")
            .child(self.rail_mark("refresh".into()))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))));
        Some(button.on_click(cx.listener(|this, _, window, cx| this.rail_refresh_press(window, cx))))
    }

    pub(super) fn rail_refresh_press(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(root) = self.model.empty_folder(At::Rail).map(String::from) {
            self.dispatch(Action::PrsRefresh { root }, self.input, window, cx);
            cx.notify();
        }
    }

    pub(super) fn rail_pr_open(&mut self, browser: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.model.empty_folder(At::Rail) else { return };
        let open = match self.model.pr_repo(root).zip(self.model.shown_pr(root)) {
            Some((repo, pr)) => Action::CityPrOpen { repo: repo.to_string(), number: pr.number, browser },
            // Its merged one.
            None => Action::PrOpen { path: root.to_string(), browser },
        };
        self.dispatch(open, self.input, window, cx);
    }

    /// `moves`: the list's room changes, the city on its way.
    fn rail_files(
        &mut self,
        dir: &str,
        files: Rc<[File]>,
        lines: Rc<[Line]>,
        moves: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.model.rail_diff().filter(|_| !self.model.rail_brief_shown());
        let open = open.map(|(path, _)| (path.to_string(), self.model.rail_is_local()));
        let shown = open.clone().map(|open| (dir.to_string(), open));
        if self.side_rail.diff.listed != shown {
            let at = |line: &Line| matches!((line, &open), (Line::File { at, local, .. }, Some((path, of))) if files[*at].path == *path && local == of);
            let row = lines.iter().position(at);
            if let Some(at) = row {
                self.side_rail.code_list.scroll_to_item(at, gpui::ScrollStrategy::Center);
            }
            // Not listed yet, or the map still taking the list's room: again at the next frame.
            if row.is_some() && !moves {
                self.side_rail.diff.listed = shown;
            }
        }
        let on = self.model.rail_row(&lines);
        let rows = {
            let lines = lines.clone();
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let row = |at: usize| {
                    let row = this.rail_row(at, &lines[at], &files, open.as_ref(), cx);
                    // The keyboard's.
                    row.relative().children((on == Some(at)).then(|| ui::ring(0., 4.))).into_any_element()
                };
                range.map(row).collect()
            })
        };
        let handle = self.side_rail.code_list.clone();
        let list = uniform_list("side-rail-files", lines.len(), rows).track_scroll(handle.clone()).size_full();
        let handle = handle.0.borrow().base_handle.clone();
        let list = self.side_rail.code_bars.tracked_fade("side-rail-files", list, &handle, Fade::to(theme::RAISED));
        div().size_full().flex().flex_col().child(list).into_any_element()
    }

    /// What is read there has boxes: not the history, which is not reviewed.
    fn rail_ticks(&self) -> bool {
        self.model.rail_past().is_none()
    }

    /// The pull request's title: a click opens its description.
    fn rail_brief_row(&self, at: usize, done: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let tick = crate::review_pane::done_box(("side-rail-done", at), done)
            .child(self.rail_mark(format!("done-{at}")))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.rail_step(Step::BriefDone, window, cx);
            }));
        let row = div().id(("side-rail-file", at)).h(px(ROW)).w_full().px_3().flex().items_center().gap_2().text_sm();
        row.cursor_pointer()
            .when(self.model.rail_brief_shown(), |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(self.rail_mark(format!("file-{at}")))
            .child(cut_text(self.rail_brief_title()).flex_1().when(done, |d| d.opacity(0.55)))
            .children(self.rail_ticks().then_some(tick))
            .on_click(cx.listener(|this, _, window, cx| this.rail_brief(window, cx)))
    }

    /// `#684 store: next is pub`; a commit of the history's own.
    fn rail_brief_title(&self) -> String {
        if let Some(commit) = self.model.rail_past() {
            return commit.told().title.to_string();
        }
        let pr = self.model.empty_folder(At::Rail).and_then(|root| self.model.shown_pr(root));
        pr.map_or_else(|| ottospace_core::review::BRIEF_NAME.into(), |pr| pr.card().title)
    }

    /// A folder, folded by a click; or a file, whose diff a click opens. Each with its lines and its box.
    fn rail_row(
        &self,
        at: usize,
        line: &Line,
        files: &[File],
        open: Option<&(String, bool)>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let (path, depth, done, local) = match line {
            Line::Group { local, files, added, removed } => return rail_group(at, *local, *files, *added, *removed),
            Line::Brief { done } => return self.rail_brief_row(at, *done, cx),
            Line::Folder { path, depth, done, local, .. } => (path.clone(), *depth, *done, *local),
            Line::File { at, depth, done, local, .. } => {
                (files.get(*at).map(|file| file.path.clone()).unwrap_or_default(), *depth, *done, *local)
            }
        };
        let (folder, ticks) = (matches!(line, Line::Folder { .. }), self.rail_ticks());
        let tick = {
            let path = path.clone();
            crate::review_pane::done_box(("side-rail-done", at), done)
                .child(self.rail_mark(format!("done-{at}")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.rail_step(Step::Done { path: path.clone(), folder, local }, window, cx);
                }))
        };
        let shown = matches!(line, Line::File { .. }) && open.is_some_and(|open| *open == (path.clone(), local));
        let row = div().id(("side-rail-file", at)).h(px(ROW)).w_full().pr_3().flex().items_center().gap_2().text_sm();
        let row = row
            .pl(px(12. + depth.min(8) as f32 * 14.))
            .cursor_pointer()
            .when(shown, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(self.rail_mark(format!("file-{at}")));
        let faded = |d: gpui::Div| d.flex_1().min_w_0().flex().items_center().gap_2().when(done, |d| d.opacity(0.55));
        match line {
            Line::Group { .. } | Line::Brief { .. } => row,
            Line::Folder { name, shut, added, removed, .. } => {
                let says = faded(div())
                    .text_color(rgb(theme::MUTED))
                    .child(ui::fold_mark(!shut).text_color(rgb(theme::MUTED)))
                    .child(cut_text(name.clone()).flex_1());
                row.child(says)
                    .children(shut.then(|| counts(*added, *removed)))
                    .children(ticks.then_some(tick))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.rail_step(Step::Folder { path: path.clone(), local }, window, cx)
                    }))
            }
            Line::File { at, dir: said, .. } => {
                let area = if local { Area::Uncommitted } else { Area::Branch };
                let Some(file) = files.get(*at) else { return row };
                let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
                let letter = div().flex_none().w(px(10.)).text_xs().text_color(rgb(crate::look::change(file.status)));
                let name = div()
                    .flex_none()
                    .max_w(gpui::relative(if *said { 0.6 } else { 1. }))
                    .truncate()
                    .child(name.to_string());
                let name = name.when(file.status == Status::Removed, |name| name.line_through());
                let dir = said.then(|| cut_text(dir.to_string()).flex_1().text_xs().text_color(rgb(theme::MUTED)));
                let says = faded(div()).child(letter.child(file.status.letter())).child(name).children(dir);
                row.child(says)
                    .children(file.binary.then(|| count("binary".into(), theme::MUTED)))
                    .child(counts(file.added, file.removed))
                    .children(ticks.then_some(tick))
                    .on_hover(cx.listener({
                        let path = path.clone();
                        move |this, over: &bool, _, _| {
                            if *over {
                                this.rail_ahead(area, path.clone())
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.rail_file(path.clone(), local, window, cx)))
            }
        }
    }

    /// The open file's name, its lines and its box, over its diff.
    fn rail_diff_view(&mut self, side: Side, files: &[File], window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let pane = div().flex_1().min_w_0().h_full().flex().flex_col().bg(rgb(theme::BACKGROUND));
        // The file's fate over it, where it has one.
        let said = |fate: Option<gpui::Div>, says: &'static str| {
            let place = div().flex_1().flex().flex_col().items_center().justify_center().gap_1().p_4().text_sm();
            place.text_color(rgb(theme::MUTED)).children(fate).child(says)
        };
        let Some((path, view)) = self.model.rail_diff() else {
            // The city on its way over it.
            if self.model.rail_page() == Some(Page::City) {
                return pane.into_any_element();
            }
            let says = match files.is_empty() {
                _ if self.model.rail_history_listed() => "Choose a commit to read what it changed",
                true => "Nothing to read here yet",
                false => "Choose a file to read its change",
            };
            return pane.child(said(None, says)).into_any_element();
        };
        let (path, view) = (path.to_string(), view.clone());
        let brief = self.model.rail_brief_shown();
        let title = if brief { self.rail_brief_title() } else { path.clone() };
        // A title's `/` is none of a path.
        let (dir, name) = title.rsplit_once('/').filter(|_| !brief).unwrap_or(("", &title));
        let done = self.model.rail_shown_done();
        // Deleted or renamed: said in the head over a diff, else in the middle, where its lines would be.
        let file = self.model.rail_shown_file();
        let removed = file.is_some_and(|file| file.status == Status::Removed);
        let gone = file.is_some_and(|file| removed && !file.kept);
        let headed = matches!(view.read, Read::Diff { .. });
        // The head has less room.
        let fate = file.and_then(|file| file.fate(if headed { 36 } else { 80 })).map(|fate| {
            let colour = if gone { theme::REMOVED } else { theme::TEXT };
            div().max_w_full().truncate().text_color(rgb(colour)).child(fate)
        });
        let (headed, fate) = if headed { (fate.map(|fate| fate.flex_none().text_xs()), None) } else { (None, fate) };
        let lines = match &view.read {
            Read::Diff { added, removed, .. } => Some(counts(*added, *removed)),
            _ => None,
        };
        // Space there never clears it.
        let tip = if done { "Done: click to clear" } else { "Mark as done · Space" };
        let tick = crate::review_pane::done_mark(("side-rail-diff-done", 0), done, tip)
            .child(self.rail_mark("diff-done".into()))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::DoneShown, window, cx)));
        let seen = self.model.rail_seen_changes();
        let marks = if seen.is_empty() || !self.rail_ticks() { None } else { self.change_marks(RAIL, &seen, cx) };
        let marks = marks.map(|marks| marks.text_xs());
        // Clear of the rail, out over it.
        let over = self.model.side_rail().is_some_and(|rail| !rail.pinned);
        let clear = px(if over { WIDTH as f32 + 12. } else { 16. });
        let head = div().flex_none().h(px(HEAD + 6.)).px_4().flex().items_center().gap_2().text_sm();
        let head = head
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .map(|head| if side == Side::Left { head.pl(clear) } else { head.pr(clear) })
            .child(div().flex_none().max_w(gpui::relative(0.6)).truncate().child(name.to_string()))
            .child(cut_text(dir.to_string()).flex_1().text_xs().text_color(rgb(theme::MUTED)))
            .children(headed)
            .children(self.model.rail_is_local().then(|| count("uncommitted".into(), theme::MUTED)))
            .children(self.model.rail_commit().map(|commit| count(commit.id[..7].to_string(), theme::MUTED)))
            .children(lines)
            .children(marks)
            .children(self.rail_ticks().then_some(tick));
        // Its rows, threads' buttons and foot too; the file before's the same, so nothing shifts.
        let inset =
            |body: gpui::Div| body.when(over, |body| if side == Side::Left { body.ml(clear) } else { body.mr(clear) });
        let body = match (&view.read, self.side_rail.diff.rows.is_some()) {
            _ if brief => {
                let body = inset(div()).flex_1().min_h_0().child(self.viewer_body(RAIL, &path, cx));
                body.capture_any_mouse_down(cx.listener(|this, _, window, cx| this.rail_take(window, cx)))
            }
            (Read::Diff { .. }, true) => {
                let list = self.rail_list();
                let diff = &mut self.side_rail.diff;
                let shown = diff.come.as_mut().and_then(|come| come.frame(window)).unwrap_or(1.);
                (diff.view, diff.list) = (Some(view.clone()), list);
                let body = self.viewer_body(RAIL, &path, cx);
                let body = inset(div()).relative().flex_1().min_h_0().opacity(shown).child(body);
                // Whatever in it is clicked: a comment's button too.
                body.capture_any_mouse_down(cx.listener(|this, _, window, cx| this.rail_take(window, cx)))
            }
            (Read::Reading | Read::Diff { .. }, _) => {
                let diff = &mut self.side_rail.diff;
                // Clicked, the next tick asks for it: the file before stays until then.
                let ms = match diff.wait.as_mut() {
                    None => Some(0.),
                    Some(wait) => wait.frame(window).map(|share| share * WAIT.as_millis() as f32),
                };
                let kept = || Some((diff.view.clone()?, diff.rows.clone()?, diff.list.clone()));
                let was = diff.was.clone().or_else(kept);
                match ms {
                    None => said(None, "Reading the diff…"),
                    // Read within a blink, most often: nothing says so before it takes longer.
                    Some(ms) => {
                        let was = was.filter(|_| ms < FADE_MS).map(|(was, rows, list)| {
                            viewer::rail_rows(&was, rows).track_scroll(list).opacity(1. - ms / FADE_MS)
                        });
                        let rain = (ms >= RAIN_MS).then(|| rain((ms - RAIN_MS) / 1000., window));
                        inset(div()).flex_1().min_h_0().overflow_hidden().children(was).children(rain)
                    }
                }
            }
            (Read::NoChange, _) if removed => said(fate, "It was empty"),
            (Read::NoChange, _) => said(fate, "No line of it changed"),
            (Read::Binary, _) => said(fate, "A binary file: no lines to show"),
            (Read::TooLarge { .. }, _) => said(fate, "Too large to show here"),
            _ => said(fate, "git could not read its change"),
        };
        pane.child(head).child(body).into_any_element()
    }
}
