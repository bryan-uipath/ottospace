//! Shell half of the review list (`ottospace_core::review`, `model::review`): reads a checkout's
//! change from the first base git has (`git diff --merge-base <base> HEAD --raw --numstat -z`,
//! hardened, only in a checkout Repos lists) on a thread of its own, and draws the rows. Never a
//! path in the state outside a test run.

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, ElementId, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use ottospace_core::model::city::At;
use ottospace_core::model::rail_review::RAIL;
use ottospace_core::model::tour::Touring;
use ottospace_core::review::{self, BRIEF_NAME, Entry, File, LAST_COMMIT, Listing, Page, commit_id, parse_change};
use ottospace_core::{Action, Origin, PaneId, theme};

use crate::Workspace;
use crate::look::rgb;

/// How long git may take over a change, and how much of what it says is read.
const DIFF_TIME: Duration = Duration::from_secs(10);
const DIFF_BYTES: u64 = 8 << 20;
/// How long git may take to count each file's commits: past it, the change shows without them.
const COMMITS_TIME: Duration = Duration::from_secs(1);
/// How often the commit each checkout is at is read: a checkout or pull in a clean tree says nothing else.
const HEADS_EVERY: Duration = Duration::from_secs(5);
/// One row, in points.
const ROW: f32 = 22.;

/// A changed file's box, the user's to tick and clear, its hover saying what a click does.
pub(crate) fn done_box(id: (&'static str, usize), done: bool) -> gpui::Stateful<gpui::Div> {
    done_mark(id, done, if done { "Done: click to clear · Space" } else { "Mark as done · Space" })
}

/// The same, `tip` its hover.
pub(crate) fn done_mark(id: (&'static str, usize), done: bool, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    crate::conversation::task_box(done)
        .mt_0()
        .cursor_pointer()
        .id(id)
        .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
}

/// The least a file's piece of the progress bar takes, its gap too; under it, one bar for all.
const PIECE: f32 = 5.;
/// The most changes the meter has a mark each for, and the most its marks take together.
const MARKS: usize = 20;
const MARKS_WIDTH: f32 = 110.;

/// A bar filled to `share` of it.
fn filled(share: f32, colour: theme::Token) -> gpui::Div {
    div().h_full().w(gpui::relative(share)).rounded_full().bg(rgb(colour))
}

/// What Space does in a review's diff, `next` the page after it; all read: what the `tour` does.
fn space_hint(done: bool, next: Option<&str>, unseen: usize, tour: Option<&str>) -> String {
    let next = next.map(file_name);
    if done {
        return match next {
            Some(next) => format!("space goes on to {next}"),
            None => tour.map_or("all read".into(), |tour| format!("all read · {tour}")),
        };
    }
    let next = next.map(|next| format!(", on to {next}")).unwrap_or_default();
    let unseen = match unseen {
        0 => String::new(),
        1 => " · 1 change not seen yet".into(),
        n => format!(" · {n} changes not seen yet"),
    };
    format!("space marks it read{next}{unseen}")
}

/// What the keys do on a tour's stop.
fn on_tour(touring: Touring) -> Option<String> {
    let Touring::At(at, of) = touring else { return None };
    let next = if at == of { "ends it" } else { "next" };
    Some(format!("tour {at} of {of} · ]t {next} · r asks · esc ends"))
}

/// A tour as the state has it.
pub(crate) fn tour_state(touring: Touring) -> Option<serde_json::Value> {
    let (stops, at) = match touring {
        Touring::None => return None,
        Touring::Asked => (0, None),
        Touring::Ready(n) => (n, None),
        Touring::At(at, of) => (of, Some(at)),
    };
    Some(serde_json::json!({ "asked": touring == Touring::Asked, "stops": stops, "at": at }))
}

fn tour_does(touring: Touring) -> String {
    match touring {
        Touring::None => "gt asks for a tour".into(),
        Touring::Asked => "the tour is on its way".into(),
        Touring::Ready(n) | Touring::At(_, n) => {
            format!("gt takes the tour, {n} stop{}", if n == 1 { "" } else { "s" })
        }
    }
}

pub struct Job {
    root: String,
    asking: u64,
    bases: Vec<String>,
    head: Option<String>,
    roots: Vec<String>,
}

pub struct Read {
    root: String,
    asking: u64,
    /// The commit checked out, that it was read to. None: `head`'s, or git could not say.
    at: Option<String>,
    asked: Vec<String>,
    head: Option<String>,
    base: Option<String>,
    files: Option<Vec<File>>,
    cut: bool,
}

/// Reads each change asked, in turn, on a thread of its own: one checkout's ask does not drop another's.
pub struct Reader {
    jobs: Sender<Job>,
    reads: Receiver<Read>,
    /// The asks sent, by number (`Model::changes_asked`).
    sent: std::collections::HashSet<u64>,
    heads: Heads,
}

/// Reads the commit checked out in each checkout a change is held of, on a thread of its own: no diff holds it up.
#[derive(Default)]
struct Heads {
    /// The one under way: each checkout's git could say.
    read: Option<Receiver<Vec<(String, String)>>>,
    /// When the last ended.
    last: Option<Instant>,
}

fn head_of(root: &str, roots: &[String]) -> Option<String> {
    crate::child::git_head(&crate::explorer_pane::listed_top(root, roots)?)
}

impl Reader {
    pub fn new() -> Self {
        let (jobs, inbox) = std::sync::mpsc::channel::<Job>();
        let (done, reads) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for job in inbox {
                let read = read_job(job, || ());
                if done.send(read).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { jobs, reads, sent: Default::default(), heads: Default::default() }
    }
}

/// What `job` asks, `looked` run once the commit checked out is known (a test moves it there).
fn read_job(job: Job, looked: impl FnOnce()) -> Read {
    let at = if job.head.is_none() { head_of(&job.root, &job.roots) } else { None };
    looked();
    // To that commit, not `HEAD`: another may be checked out by now, and this one again at the next look.
    let to = job.head.as_deref().or(at.as_deref());
    let (base, files, cut) = read_change(&job.root, &job.bases, to, &job.roots, Some(COMMITS_TIME));
    Read { root: job.root, asking: job.asking, at, asked: job.bases, head: job.head, base, files, cut }
}

/// The change of the checkout at `root` to `head` (none: `HEAD`), from the first of `bases` git has:
/// that base, the files (none: git failed, said too much, or has no `head`), and whether they were
/// cut. Only where Repos lists it.
pub(crate) fn read(
    root: &str,
    bases: &[String],
    head: Option<&str>,
    roots: &[String],
) -> (Option<String>, Option<Vec<File>>, bool) {
    read_change(root, bases, head, roots, None)
}

fn read_change(
    root: &str,
    bases: &[String],
    head: Option<&str>,
    roots: &[String],
    count_commits: Option<Duration>,
) -> (Option<String>, Option<Vec<File>>, bool) {
    let Some(top) = crate::explorer_pane::listed_top(root, roots) else { return (None, None, false) };
    let has = |base: &str| {
        let mut ask = crate::child::git_read(&top);
        // Local objects only: a partial clone never fetches what it lacks.
        ask.env("GIT_NO_LAZY_FETCH", "1");
        ask.args(["rev-parse", "--verify", "--quiet", "--end-of-options"]).arg(format!("{base}^{{commit}}"));
        crate::child::run(ask, DIFF_TIME, 4096).is_ok_and(|said| said.ok)
    };
    // A commit only if this checkout has it: never fetched.
    let head = match head {
        None => "HEAD".to_string(),
        Some(id) if commit_id(id) && has(id) => id.to_string(),
        Some(_) => return (bases.first().cloned(), None, false),
    };
    // Each base as read to that commit: the last commit's is its parent.
    let moved = |base: &String| if head == "HEAD" { base.clone() } else { review::moved_base(base, &head) };
    let found = bases.iter().filter(|base| review::base_ref(base) || *base == LAST_COMMIT).find(|b| has(&moved(b)));
    let Some(base) = found else { return (None, None, false) };
    let from = moved(base);
    let mut diff = crate::child::git_read(&top);
    diff.env("GIT_NO_LAZY_FETCH", "1");
    diff.args([
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "-M",
        "--raw",
        "--no-abbrev",
        "--numstat",
        "-z",
    ]);
    // `--`: a base that is also a folder's name is still the base.
    diff.args(["--merge-base", &from, &head, "--"]);
    let mut files = match crate::child::run(diff, DIFF_TIME, DIFF_BYTES) {
        Ok(said) if said.ok && (said.out.len() as u64) < DIFF_BYTES => Some(parse_change(&said.out)),
        _ => None,
    };
    // One bounded local log per comparison. A missing log still leaves the net diff.
    if let Some(time) = count_commits
        && let Some((files, _)) = files.as_mut().filter(|(files, _)| !files.is_empty())
    {
        let mut log = crate::child::git_read(&top);
        log.env("GIT_NO_LAZY_FETCH", "1");
        log.args([
            "log",
            "--no-show-signature",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-merges",
            "--no-renames",
            "--format=",
            "--name-only",
            "-z",
        ])
        .arg(format!("{from}..{head}"))
        .arg("--");
        if let Ok(said) = crate::child::run(log, time, DIFF_BYTES)
            && said.ok
            && (said.out.len() as u64) < DIFF_BYTES
        {
            let mut counts: std::collections::HashMap<_, _> =
                files.iter_mut().map(|f| (f.path.as_str(), &mut f.commits)).collect();
            for path in said.out.split_terminator('\0') {
                if let Some(n) = counts.get_mut(path) {
                    **n += 1;
                }
            }
        }
    }
    let cut = files.as_ref().is_some_and(|(_, cut)| *cut);
    (Some(base.clone()), files.map(|(files, _)| files), cut)
}

impl Workspace {
    /// Each tick: each change the core asks for and was not sent yet read, and what the reader read
    /// since, to the core.
    pub(crate) fn take_review_reads(&mut self, window: &Window, cx: &mut Context<Self>) {
        let asked = self.model.changes_asks();
        let reader = &mut self.review_reader;
        reader.sent.retain(|sent| asked.iter().any(|(_, change)| change.asking == *sent));
        let fresh: Vec<_> = asked.into_iter().filter(|(_, change)| !reader.sent.contains(&change.asking)).collect();
        if !fresh.is_empty() {
            let roots = self.model.checkout_roots();
            for (root, change) in fresh {
                reader.sent.insert(change.asking);
                let (bases, head) = (change.asked.clone(), change.head.clone());
                let _ = reader.jobs.send(Job {
                    root: root.into(),
                    asking: change.asking,
                    bases,
                    head,
                    roots: roots.clone(),
                });
            }
        }
        self.take_review_heads(window, cx);
        let came: Vec<Read> = self.review_reader.reads.try_iter().collect();
        for Read { root, asking, at, asked, head, base, files, cut } in came {
            // Asked again since: that answer is on its way.
            if !self.model.changes_asks().iter().any(|(_, change)| change.asking == asking) {
                continue;
            }
            if head.is_none() {
                let read_at = Action::ReviewHead { root: root.clone(), head: at, listed: true };
                self.dispatch(read_at, Origin::System, window, cx);
            }
            self.dispatch(Action::ReviewListed { root, asked, base, files, cut, head }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The commit each checkout is at, every `HEADS_EVERY`: to the core when its change was read at another.
    fn take_review_heads(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(Ok(came)) = self.review_reader.heads.read.as_ref().map(Receiver::try_recv) {
            self.review_reader.heads = Heads { read: None, last: Some(Instant::now()) };
            for (root, head) in came {
                if !self.model.review_head_known(&root, &head) {
                    let seen = Action::ReviewHead { root, head: Some(head), listed: false };
                    self.dispatch(seen, Origin::System, window, cx);
                }
            }
        }
        let heads = &mut self.review_reader.heads;
        if heads.read.is_some() || heads.last.is_some_and(|last| last.elapsed() < HEADS_EVERY) {
            return;
        }
        // The code view's is read with its uncommitted files, both of one moment (`side_rail::local`).
        let rails = self.model.rail_local_asked();
        let asks = self.model.changes_asks().into_iter().map(|(root, _)| root);
        let of: Vec<String> = asks.filter(|root| Some(*root) != rails).map(String::from).collect();
        if of.is_empty() {
            return;
        }
        let roots = self.model.checkout_roots();
        let (send, read) = std::sync::mpsc::channel();
        heads.read = Some(read);
        std::thread::spawn(move || {
            let head = |root: String| head_of(&root, &roots).map(|head| (root, head));
            let _ = send.send(of.into_iter().filter_map(head).collect());
            ottospace_mac::wake::post();
        });
    }

    /// A key while the focused review list has the keyboard. True: it was the list's.
    pub(crate) fn review_key(&mut self, event: &gpui::KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let (key, m) = (&event.keystroke, event.keystroke.modifiers);
        if m.platform || m.control || m.alt || m.function {
            return false;
        }
        // Held, Space marks a file once.
        if event.is_held && key.key == "space" {
            return true;
        }
        let name = match key.key.as_str() {
            "up" | "down" | "enter" | "space" => key.key.clone(),
            _ => match key.key_char.as_deref() {
                Some(typed) if typed.chars().count() == 1 => typed.to_string(),
                _ => return false,
            },
        };
        if !self.model.review_takes(&name) {
            return false;
        }
        self.dispatch(Action::ReviewKey { key: name }, self.input, window, cx);
        cx.notify();
        true
    }

    /// How far review `id` is (`progress_bar`).
    fn review_progress(&self, id: PaneId, pages: &[Page], shown: Option<usize>, cx: &Context<Self>) -> gpui::Div {
        let width = self.frames.get(&id).map_or(0., |frame| f32::from(frame.get().size.width));
        let piece = |page: &Page| (format!("review-piece:{id}:{}", page.row), shown == Some(page.row));
        self.progress_bar(width, pages, piece, cx, move |this, page, window, cx| {
            this.dispatch(Action::ReviewClick { pane: id, row: page.row }, this.input, window, cx);
        })
    }

    /// How far a review is: each page a piece as wide as its change is long, full once read, else as far as its
    /// changes were seen; a click opens it. No room for each: one bar. `piece`: its control, and whether it is open.
    pub(crate) fn progress_bar(
        &self,
        width: f32,
        pages: &[Page],
        piece: impl Fn(&Page) -> (String, bool),
        cx: &Context<Self>,
        open: impl Fn(&mut Self, &Page, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> gpui::Div {
        let bar =
            div().flex_none().h(px(if pages.is_empty() { 1. } else { 8. })).px_2().flex().items_center().gap(px(2.));
        let bar = bar.border_b_1().border_color(rgb(theme::BORDER));
        if pages.len() as f32 * PIECE + 16. > width {
            let share = pages.iter().filter(|page| page.done).count() as f32 / pages.len() as f32;
            let whole = div().w_full().h(px(3.)).rounded_full().bg(rgb(theme::SELECTED));
            return bar.child(whole.child(filled(share, theme::PRIMARY)));
        }
        bar.children(pages.iter().map(|page| {
            let (control, at) = piece(page);
            let (share, colour) = match page.done {
                true => (1., theme::PRIMARY),
                false => (page.seen() as f32 / page.seen.len().max(1) as f32, theme::MUTED),
            };
            let mut piece = div()
                .id(ElementId::Name(control.clone().into()))
                .relative()
                .h_full()
                .min_w(px(3.))
                .flex()
                .items_center()
                .cursor_pointer()
                .tooltip({
                    let name = gpui::SharedString::from(page.name().to_string());
                    move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(name.clone())))
                })
                .child(self.controls.mark(control))
                .on_click(cx.listener({
                    let (page, open) = (page.clone(), open.clone());
                    move |this, _, window, cx| open(this, &page, window, cx)
                }));
            // As wide as it is long, by the square root: one long file leaves the rest to be seen.
            piece.style().flex_grow = Some((page.size as f32).sqrt());
            piece.style().flex_basis = Some(px(0.).into());
            piece.child(
                div()
                    .w_full()
                    .h(px(if at { 5. } else { 3. }))
                    .rounded_full()
                    .bg(rgb(if at { theme::BORDER_STRONG } else { theme::SELECTED }))
                    .child(filled(share, colour)),
            )
        }))
    }

    /// How many of diff `id`'s changes have a mark in its header, and each one's width with its gap: none
    /// where they would push its buttons out.
    pub(crate) fn meter_marks(&self, id: PaneId) -> (usize, f32) {
        let changes = self.model.viewer(id).map_or(0, |view| view.changes().len());
        let each = (MARKS_WIDTH / changes.max(1) as f32).min(11.);
        let least = 440. + changes as f32 * each;
        let narrow = if id == RAIL { self.rail_diff_under(least) } else { self.header_under(id, least) };
        match changes > MARKS || narrow {
            true => (0, 0.),
            false => (changes, each),
        }
    }

    /// In the header of a diff a review list opened: its file's box, and its changes, a mark each,
    /// lit once seen (`Model::viewer_rested`); a click goes to one.
    pub(crate) fn review_meter(&self, id: PaneId, cx: &Context<Self>) -> Option<gpui::Div> {
        let (list, page, _) = self.model.review_page(id)?;
        let row = page.row;
        let tick = done_box(("review-read", id as usize), page.done)
            .relative()
            .child(self.controls.mark(format!("review-read:{id}")))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::ReviewDone { pane: list, row }, this.input, window, cx);
            }));
        let meter = div().flex().flex_none().items_center().gap(px(6.)).child(tick);
        Some(meter.children(self.change_marks(id, &page.seen, cx)))
    }

    /// Diff `id`'s changes, a mark each, lit once `seen`; a click goes to one. None without a change.
    pub(crate) fn change_marks(&self, id: PaneId, seen: &[bool], cx: &Context<Self>) -> Option<gpui::Div> {
        let changes = self.model.viewer(id)?.changes().len();
        if changes == 0 {
            return None;
        }
        let lit = |n: usize| seen.get(n).copied().unwrap_or_default();
        let (marks, each) = self.meter_marks(id);
        let marks = div().flex().flex_none().children((0..marks).map(|n| {
            let control = format!("diff-change:{id}:{n}");
            let colour = if lit(n) { theme::MUTED } else { theme::BORDER_STRONG };
            div()
                .id(ElementId::Name(control.clone().into()))
                .relative()
                .py(px(5.))
                .pr(px(2.))
                .cursor_pointer()
                .child(div().w(px(each - 2.)).h(px(4.)).rounded_full().bg(rgb(colour)))
                .child(self.controls.mark(control))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::DiffChange { pane: id, n }, this.input, window, cx);
                }))
        }));
        let seen = seen.iter().filter(|seen| **seen).count();
        let tip = gpui::SharedString::from(format!("{seen} of {changes} changes seen"));
        let count = div()
            .id(("review-seen", id as usize))
            .text_color(rgb(theme::MUTED))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone()))))
            .child(format!("{seen}/{changes}"));
        Some(div().flex().flex_none().items_center().gap(px(6.)).child(marks).child(count))
    }

    /// What Space does in the focused diff of a review, for the status bar.
    pub(crate) fn review_hint(&self) -> Option<String> {
        let id = self.model.keyboard_viewer()?;
        if id == RAIL {
            let (marks, next) = (self.model.rail_marks(), self.model.rail_next_page());
            let seen = self.model.rail_seen_changes();
            let unseen = seen.iter().filter(|seen| !**seen).count();
            let touring = self.model.touring(RAIL)?;
            if let Some(on) = on_tour(touring) {
                return Some(on);
            }
            // One it does not mark: only on, if there is another.
            let done = self.model.rail_shown_done() || !marks;
            return (marks || next.is_some()).then(|| space_hint(done, next, unseen, Some(&tour_does(touring))));
        }
        let (list, page, next) = self.model.review_page(id)?;
        let touring = self.model.touring(list)?;
        if let Some(on) = on_tour(touring) {
            return Some(on);
        }
        let tour = tour_does(touring);
        let next = next.as_ref().map(Page::name);
        Some(space_hint(page.done, next, page.seen.len() - page.seen(), Some(&tour)))
    }

    /// The tour of review `id`: a click asks the agent for it, starts it, or goes on to its next stop.
    pub(crate) fn tour_button(&self, id: PaneId, cx: &Context<Self>) -> Option<impl IntoElement> {
        if id != RAIL {
            self.model.review(id).filter(|review| !review.files().is_empty())?;
        }
        let touring = self.model.touring(id)?;
        let (said, tip): (gpui::SharedString, _) = match touring {
            Touring::None => ("Tour".into(), "Ask the agent for a tour of the changes that matter most (gt)"),
            Touring::Asked => ("Tour asked".into(), "The agent is making the tour"),
            Touring::Ready(n) => (format!("Tour · {n}").into(), "Take the tour (gt)"),
            Touring::At(at, of) => {
                (format!("Tour {at} of {of} ›").into(), "The next stop (]t); past the last, it ends")
            }
        };
        let lit = matches!(touring, Touring::Ready(_) | Touring::At(..));
        let control = if id == RAIL { "side-rail:tour".into() } else { format!("review-tour:{id}") };
        Some(
            crate::ui::button(
                ElementId::Name(control.clone().into()),
                crate::ui::Button::Ghost(crate::ui::Face::Label(said)),
                crate::ui::State::Rest,
            )
            .ml_2()
            .when(lit, |d| d.text_color(rgb(theme::PRIMARY)))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
            .child(self.controls.mark(control))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::ReviewTour { pane: id }, this.input, window, cx);
                // At a stop, its keys are the diff's.
                if id == RAIL && matches!(this.model.touring(RAIL), Some(Touring::At(..))) {
                    this.rail_take(window, cx);
                }
                cx.notify();
            })),
        )
    }

    /// A review list's body: a header with the checkout, its base and its counts; the rows.
    pub(crate) fn review_body(&self, id: PaneId, root: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(review) = self.model.review(id) else { return div().into_any_element() };
        let rows = std::rc::Rc::new(review.rows());
        let files = std::rc::Rc::new(review.files().to_vec());
        let done = std::rc::Rc::new(self.model.review_files_done(id));
        let selected = review.selected_at(&rows);
        let said = match &review.change.listing {
            Listing::Reading => Some("Reading the change…".to_string()),
            Listing::Unread => Some(self.model.unread_why(root)),
            Listing::NoBase => {
                Some("No base to compare with: no pull request base, origin/HEAD, main or master".into())
            }
            Listing::Unlisted => Some("Not a checkout Repos lists: add it to Repos to review it".into()),
            Listing::Read { files, base, .. } if files.is_empty() => {
                Some(format!("No change from {}", review::base_name(base)))
            }
            Listing::Read { .. } => None,
        };
        let handle: UniformListScrollHandle = self.review_scroll.borrow_mut().entry(id).or_default().clone();
        if let Some(at) = selected
            && self.review_shown.borrow_mut().insert(id, at) != Some(at)
        {
            handle.scroll_to_item(at, gpui::ScrollStrategy::Center);
        }
        let name = root.trim_end_matches('/').rsplit('/').next().unwrap_or(root).to_string();
        let head = match &review.change.listing {
            Listing::Read { files, base, cut } => {
                let (added, removed) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
                let more = if *cut { "+" } else { "" };
                let done = match done.len() {
                    0 => String::new(),
                    n => format!(" · {n} done"),
                };
                format!(
                    "{name} · from {} · {}{more} files · +{added} −{removed}{done}",
                    review::base_name(base),
                    files.len()
                )
            }
            _ => name,
        };
        let header = div()
            .flex_none()
            .h(px(ROW))
            .px_2()
            .flex()
            .items_center()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_1().min_w_0().truncate().child(head))
            .children(self.tour_button(id, cx));
        let focused = self.model.focused == Some(id);
        let pages = self.model.review_pages(id);
        let brief = self.model.review_brief_done(id);
        let progress = self.review_progress(id, &pages, selected, cx);
        let list = uniform_list(
            ElementId::Name(format!("review:{id}").into()),
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|at| {
                        let control = format!("review-row:{id}:{at}");
                        let on = selected == Some(at);
                        let row = div()
                            .id(ElementId::Name(control.clone().into()))
                            .relative()
                            .w_full()
                            .h(px(ROW))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_2();
                        let tick = |done| {
                            done_box(("review-done", at), done).on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.dispatch(Action::ReviewDone { pane: id, row: at }, this.input, window, cx);
                            }))
                        };
                        let row = match &rows[at] {
                            Entry::Folder(dir) => {
                                return row
                                    .pt_1()
                                    .text_xs()
                                    .text_color(rgb(theme::MUTED))
                                    .child(crate::cut_text(format!("{dir}/")))
                                    .into_any_element();
                            }
                            Entry::Brief => row
                                .text_color(rgb(if brief { theme::MUTED } else { theme::TEXT }))
                                .child(tick(brief))
                                .child(div().flex_1().child(BRIEF_NAME)),
                            Entry::Generated { count, open } => row
                                .text_color(rgb(theme::MUTED))
                                .child(div().flex_none().w(px(10.)).child(if *open { "▾" } else { "▸" }))
                                .child(format!("{count} generated {}", if *count == 1 { "file" } else { "files" })),
                            Entry::File { at: file, away } => {
                                let file = &files[*file];
                                let done = done.contains(&file.path);
                                let shown = if *away { file.path.clone() } else { file_name(&file.path).into() };
                                let letter = file.status.letter();
                                // In the city's colours: one change, one colour.
                                let colour = crate::look::change(file.status);
                                let counts = if file.binary {
                                    div().text_color(rgb(theme::MUTED)).child("binary")
                                } else {
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(div().text_color(rgb(theme::ADDED)).child(format!("+{}", file.added)))
                                        .child(
                                            div().text_color(rgb(theme::REMOVED)).child(format!("−{}", file.removed)),
                                        )
                                };
                                row.text_color(rgb(if done { theme::MUTED } else { theme::TEXT }))
                                    .child(tick(done))
                                    .child(div().flex_none().w(px(10.)).text_xs().text_color(rgb(colour)).child(letter))
                                    .child(crate::cut_text(shown).flex_1())
                                    .child(counts.flex_none().text_xs())
                            }
                        };
                        row.cursor_pointer()
                            .when(on && focused, |d| d.bg(rgb(theme::SELECTED)))
                            .when(on && !focused, |d| d.bg(rgb(theme::RAISED)))
                            .hover(|s| s.bg(rgb(theme::RAISED)))
                            .child(this.controls.mark(control))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch(Action::ReviewClick { pane: id, row: at }, this.input, window, cx);
                            }))
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(handle)
        .flex_1()
        .text_sm();
        let body = match said {
            Some(said) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .text_sm()
                .text_color(rgb(theme::MUTED))
                .child(said)
                .into_any_element(),
            None => list.into_any_element(),
        };
        div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::BACKGROUND))
            .child(header)
            .children(self.stack_strip(root, At::Pane(id), cx))
            .child(progress)
            .child(body)
            .into_any_element()
    }

    /// The review lists for the state: their shape, never a path. A test run's adds each file row's path.
    pub(crate) fn reviews_snapshot(&self) -> serde_json::Value {
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        let shape = |id: PaneId, review: &ottospace_core::review::Review| {
            let (rows, done) = (review.rows(), self.model.review_files_done(id));
            let files = review.files();
            let brief = self.model.review_brief_done(id);
            let status = match &review.change.listing {
                Listing::Reading => "reading",
                Listing::Read { .. } => "read",
                Listing::NoBase => "no_base",
                Listing::Unread => "unread",
                Listing::Unlisted => "unlisted",
            };
            // The base by where it came from, never its name: the pull request's or the default branch's.
            let base = match &review.change.listing {
                Listing::Read { .. } => Some(if review.change.from_pr() { "pr" } else { "default" }),
                _ => None,
            };
            let row = |row: &Entry| match row {
                Entry::Brief => serde_json::json!({ "row": "brief", "done": brief }),
                Entry::Folder(_) => serde_json::json!({ "row": "folder" }),
                Entry::Generated { count, open } => {
                    serde_json::json!({ "row": "generated", "count": count, "open": open })
                }
                Entry::File { at, away } => {
                    let file = &files[*at];
                    serde_json::json!({
                        "row": "file",
                        "status": file.status,
                        "added": file.added,
                        "removed": file.removed,
                        "binary": file.binary,
                        "away": away,
                        "done": done.contains(&file.path),
                        "path": test.then(|| file.path.clone()),
                    })
                }
            };
            serde_json::json!({
                "status": status,
                "base": base,
                "files": files.len(),
                "rows": rows.iter().map(row).collect::<Vec<_>>(),
                "selected": review.selected_at(&rows),
                "done": done.len(),
                "stack": match self.model.pane(id).map(|pane| &pane.kind) {
                    Some(ottospace_core::Kind::Review { root }) => self.stack_json(root, At::Pane(id)),
                    _ => serde_json::Value::Null,
                },
                "tour": tour_state(review.tour.touring()),
            })
        };
        let all: serde_json::Map<String, serde_json::Value> = (self.model.panes.iter())
            .filter_map(|pane| Some((pane.id.to_string(), shape(pane.id, self.model.review(pane.id)?))))
            .collect();
        serde_json::Value::Object(all)
    }
}

/// The last part of a path.
pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::review::Status;
    use std::process::Command;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(top: &std::path::Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(top)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok, "git {args:?}");
    }

    /// The change from the first base git has, from the merge base (a commit on the base since
    /// is not in it); none from a checkout Repos does not list, nor with no base.
    #[test]
    fn a_change_is_read_from_the_merge_base_of_the_first_base_git_has() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-review-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).expect("a folder");
        let top = dir.0.canonicalize().expect("resolved");
        let git = |args: &[&str]| git(&top, args);
        git(&["init", "-q", "-b", "develop"]);
        std::fs::write(top.join("a.rs"), "one\n").expect("a file");
        // A folder named as the base: still the base (`--`).
        std::fs::create_dir_all(top.join("develop")).expect("a folder");
        std::fs::write(top.join("develop/x"), "x\n").expect("a file");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        git(&["checkout", "-q", "-b", "feature"]);
        std::fs::write(top.join("a.rs"), "one\ntwo\n").expect("a change");
        std::fs::write(top.join("b.rs"), "new\n").expect("a new file");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "two"]);
        std::fs::write(top.join("a.rs"), "one\nthree\n").unwrap();
        git(&["commit", "-qam", "edit again"]);
        // A commit on the base since: not the branch's change.
        git(&["checkout", "-q", "develop"]);
        std::fs::write(top.join("c.rs"), "theirs\n").expect("theirs");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "three"]);
        git(&["checkout", "-q", "feature"]);
        let roots = vec![top.to_string_lossy().into_owned()];
        let root = &roots[0];
        let bases: Vec<String> = ["origin/develop", "develop", "main"].map(String::from).to_vec();
        // Not `COMMITS_TIME`: a loaded machine's git takes longer.
        let (base, files, cut) = read_change(root, &bases, None, &roots, Some(DIFF_TIME));
        let said = |files: Option<Vec<File>>| -> Vec<(String, Status, u32)> {
            files.unwrap_or_default().into_iter().map(|f| (f.path, f.status, f.added)).collect()
        };
        let want: [(String, Status, u32); 2] =
            [("a.rs".into(), Status::Modified, 1), ("b.rs".into(), Status::Added, 1)];
        assert_eq!(base.as_deref(), Some("develop"));
        assert_eq!(files.as_ref().unwrap().iter().map(|f| f.commits).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(said(files), want);
        assert!(!cut);
        assert_eq!(read(root, &bases, None, &[]), (None, None, false), "not listed");
        assert_eq!(read(root, &["nope".into()], None, &roots), (None, None, false), "no base");
        // Another pull request's commit, not checked out: its change all the same; one git lacks, none.
        let out = std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&top).output();
        let feature = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        git(&["checkout", "-q", "develop"]);
        let (base, files, _) = read(root, &bases, Some(&feature), &roots);
        assert!(files.as_ref().unwrap().iter().all(|f| f.commits == 0));
        assert_eq!((base.as_deref(), said(files)), (Some("develop"), want.to_vec()));
        let lacking = "0".repeat(40);
        let said = Some("origin/develop".to_string());
        assert_eq!(read(root, &bases, Some(&lacking), &roots), (said.clone(), None, false), "unread: no commit");
        assert_eq!(read(root, &bases, Some("feature"), &roots), (said, None, false), "an id only");
    }

    /// Another commit checked out while the change is read: the files are still those of the commit it says.
    #[test]
    fn a_checkout_during_the_read_leaves_the_files_of_the_commit_it_says() {
        let dir = Dir(std::env::temp_dir().join(format!("ottospace-review-moved-{}", std::process::id())));
        std::fs::create_dir_all(&dir.0).expect("a folder");
        let top = dir.0.canonicalize().expect("resolved");
        let git = |args: &[&str]| git(&top, args);
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&["checkout", "-q", "-b", "pr"]);
        std::fs::write(top.join("a.rs"), "one\n").expect("a file");
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "two"]);
        let roots = vec![top.to_string_lossy().into_owned()];
        let read = |from: &str, to: &str| {
            git(&["checkout", "-q", from]);
            let at = head_of(&roots[0], &roots);
            let (root, bases, roots) = (roots[0].clone(), vec!["main".to_string()], roots.clone());
            let read = read_job(Job { root, asking: 1, bases, head: None, roots }, || git(&["checkout", "-q", to]));
            assert!(at.is_some() && read.at == at && read.head.is_none());
            read.files.map(|files| files.len())
        };
        assert_eq!(read("main", "pr"), Some(0), "main's");
        assert_eq!(read("pr", "main"), Some(1), "the pull request's");
    }
}
