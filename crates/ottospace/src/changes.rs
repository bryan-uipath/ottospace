//! The Changes section in the shell: the workspace checkout's `git status` read on
//! a thread of its own (hardened, only in a checkout Repos lists), and the rows drawn under a
//! heading per area. Read-only: a row opens its diff in the viewer beside. Never a path in the
//! state.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use gpui::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px};
use ottospace_core::changes::{Area, Local, Locals, Row, Tree, parse_status, short_path, trees};
use ottospace_core::review::{Listing, Status};
use ottospace_core::{Action, Origin, Section, projects, theme};

use crate::look::{hex, rgb};
use crate::{Mark, Workspace, cut_text, now_ms, rect, sidebar_row};

/// How long `git status` may take, and how much of what it says is read.
const STATUS_TIME: Duration = Duration::from_secs(5);
const STATUS_BYTES: u64 = 4 << 20;

/// What to read: the checkout, and the folders Repos lists.
type Ask = (String, Vec<String>);

/// What one read found: none, git could not say.
pub struct Read {
    root: String,
    locals: Option<Vec<Local>>,
}

/// The reader thread, and when it was last asked.
pub struct Reader {
    asks: Sender<Ask>,
    reads: Receiver<Read>,
    last: Option<u64>,
    open: bool,
    of: Option<String>,
}

impl Reader {
    pub fn new() -> Self {
        let (asks, inbox) = channel::<Ask>();
        let (done, reads) = channel();
        std::thread::spawn(move || {
            while let Ok(mut ask) = inbox.recv() {
                // Only the latest ask: a slow checkout is not read once per tick behind.
                while let Ok(newer) = inbox.try_recv() {
                    ask = newer;
                }
                let locals = status(&ask.0, &ask.1);
                if done.send(Read { root: ask.0, locals }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
            }
        });
        Self { asks, reads, last: None, open: false, of: None }
    }
}

/// `git status` of the checkout at `root`, hardened (`child::git_read`), only where Repos lists it.
fn status(root: &str, roots: &[String]) -> Option<Vec<Local>> {
    let top = crate::explorer_pane::listed_top(root, roots)?;
    let mut ask = crate::child::git_read(&top);
    ask.env("GIT_NO_LAZY_FETCH", "1");
    ask.args(["status", "--porcelain=v2", "-z", "--untracked-files=all", "--ignore-submodules=dirty"]);
    let said = crate::child::run(ask, STATUS_TIME, STATUS_BYTES).ok()?;
    (said.ok && (said.out.len() as u64) < STATUS_BYTES).then(|| {
        let mut files = parse_status(&said.out);
        // Git has no id of a file as saved: its time and size.
        for file in files.iter_mut().filter(|file| file.area != Area::Staged) {
            let meta = std::fs::symlink_metadata(top.join(&file.path)).ok();
            file.seen += &format!(" {:?}", meta.and_then(crate::repos::stamp));
        }
        files
    })
}

impl Workspace {
    /// The section's checkout read: on its opening, when the workspace's checkout changes, then
    /// every 10 s (the rail's count is of it too).
    pub(crate) fn tick_changes(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let of = self.model.changes_root().map(str::to_string);
        let open = self.model.sidebar() == Some(Section::Changes);
        let opened = open && !self.changes.open;
        self.changes.open = open;
        if of != self.changes.of {
            (self.changes.last, self.changes.of) = (None, of.clone());
        }
        let now = now_ms();
        if let Some(root) = of.clone().filter(|_| projects::due(true, opened, self.changes.last, now)) {
            self.changes.last = Some(now);
            let _ = self.changes.asks.send((root, self.model.checkout_roots()));
        }
        let reads: Vec<Read> = self.changes.reads.try_iter().collect();
        // A read of a checkout no longer on show is dropped.
        for read in reads.into_iter().filter(|read| Some(&read.root) == of.as_ref()) {
            self.dispatch(Action::SetChanges { root: read.root, locals: read.locals }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// The rail cell's count: the section's rows, quiet grey. Never the needs-you dot.
    pub(crate) fn changes_rail_mark(&self) -> Option<gpui::Div> {
        // Counted, not ordered: it draws with every rail.
        let locals = match &self.model.changes_bar.locals {
            Locals::Read(files) if self.model.changes_bar.root.as_deref() == self.model.changes_root() => files.len(),
            _ => 0,
        };
        let n = locals + self.model.changes_branch().map_or(0, |b| b.files().len());
        let text = if n > 99 { "99+".to_string() } else { n.to_string() };
        let count = div().absolute().top(px(5.)).right(px(7.)).px(px(3.)).rounded_full().bg(rgb(theme::BORDER_STRONG));
        let count = count.text_size(px(9.)).line_height(px(13.)).text_color(rgb(theme::TEXT)).child(text);
        (n > 0).then_some(count)
    }

    /// The Changes section: the checkout, then a heading per area over its files. The branch's
    /// heading names its pull request, else its base.
    pub(crate) fn render_changes_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = |text: String| div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let mut children = Vec::new();
        let Some(root) = self.model.changes_root().map(str::to_string) else {
            // Fixed folders with no repository in them: none to open.
            let none = self.model.repo_dirs.fixed && self.model.repos.is_empty();
            let open = (!none).then_some(("changes-empty:open", "Open a repository", None));
            let says = none.then_some("No repositories");
            let empty = self.empty_section(ottospace_core::Section::Changes, says, open.as_slice(), cx);
            return self.changes_list(vec![empty]);
        };
        let name = self.model.repo_names().find(|(_, path)| *path == root).map(|(name, _)| name.to_string());
        let pr = self.model.shown_pr(&root).map(|pr| pr.number);
        children.push(muted(name.unwrap_or_default()).into_any_element());
        let files = std::rc::Rc::new(self.model.changes_files());
        let branch = self.model.changes_branch();
        let counts: std::collections::HashMap<&str, (u32, u32)> = branch
            .map(|b| b.files().iter().map(|f| (f.path.as_str(), (f.added, f.removed))).collect())
            .unwrap_or_default();
        let branch_rows = files.iter().any(|(row, _)| row.0 == Area::Branch);
        let rows: Vec<Row> = files.iter().map(|(row, _)| row.clone()).collect();
        for (area, lines) in trees(&rows) {
            let n = lines.iter().filter(|line| matches!(line, Tree::File { .. })).count();
            if area == Area::Branch {
                children.extend(self.branch_heading(pr, n, cx));
            } else {
                children.push(heading(&self.branch_label(area, pr), n).into_any_element());
            }
            for line in lines {
                let (at, depth) = match line {
                    Tree::Folder { name, depth } => {
                        children
                            .push(self.virtual_row(None, None, crate::ROW, cx, move |_, _| folder_row(name, depth)));
                        continue;
                    }
                    Tree::File { at, depth } => (at, depth),
                };
                let files = files.clone();
                let count = counts.get(files[at].0.1.as_str()).copied();
                children.push(self.virtual_row(Some(at), Some(Mark::Change(at)), crate::ROW, cx, move |this, cx| {
                    let change = &files[at];
                    let ((area, path), status) = change;
                    let done = this.model.changes_done(&change.0);
                    let file = path.rsplit_once('/').map_or(path.as_str(), |(_, file)| file);
                    let lines = count.as_ref().filter(|_| *area == Area::Branch).map(|(add, del)| {
                        let n = |text: String, colour| div().text_xs().text_color(rgb(colour)).child(text);
                        let add = (*add > 0).then(|| n(format!("+{add}"), crate::look::change(Status::Added)));
                        let del = (*del > 0).then(|| n(format!("−{del}"), crate::look::change(Status::Removed)));
                        div().flex_none().flex().gap_1().children(add).children(del)
                    });
                    let tick = crate::review_pane::done_box(("change-done", at), done).on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.dispatch(Action::ChangesDone { row: at }, this.input, window, cx);
                        },
                    ));
                    // A rename's hover names the file it was renamed from.
                    let from = (*status == Status::Renamed)
                        .then(|| this.model.changes_from(&change.0))
                        .flatten()
                        .map(str::to_string);
                    sidebar_row(("change", at), this.model.list == Some(at))
                        .gap_1()
                        .pl(px(indent(depth)))
                        .when(done, |row| row.opacity(0.55))
                        // The icon in the change's colour, as the city's changes layer; a removed file struck out.
                        .child(icon(file, false).text_color(rgb(tint(*area, *status))))
                        .child(
                            cut_text(file.to_string())
                                .flex_1()
                                .when(*status == Status::Removed, |name| name.line_through()),
                        )
                        .children(lines)
                        .child(tick)
                        .when_some(from, |row, from| {
                            row.tooltip(move |window, cx| {
                                let tip = format!("Renamed from {}", fit_path(&from, window));
                                gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into())))
                            })
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.dispatch(Action::ChangesOpen { row: at }, this.input, window, cx);
                        }))
                }));
            }
        }
        // Why the branch group is missing.
        let said = match branch.map(|b| &b.listing) {
            Some(Listing::Reading) | None => Some("Reading the branch's change…".to_string()),
            Some(Listing::NoBase) => Some("No base branch to compare with".into()),
            Some(Listing::Unread) => Some(self.model.unread_why(&root)),
            Some(Listing::Read { .. } | Listing::Unlisted) => None,
        };
        // With no branch row, its heading still holds the base: another may have some.
        if !branch_rows {
            children.extend(self.branch_heading(pr, 0, cx));
        }
        let unread = said.is_some();
        children.extend(said.filter(|_| !branch_rows).map(|said| muted(said).into_any_element()));
        let bar = &self.model.changes_bar;
        let locals = match &bar.locals {
            _ if bar.root.as_deref() != Some(root.as_str()) => Some("Reading the uncommitted files…"),
            Locals::Reading => Some("Reading the uncommitted files…"),
            Locals::Unread => Some("git could not read the uncommitted files"),
            Locals::Read(_) => None,
        };
        children.extend(locals.map(|said| muted(said.into()).into_any_element()));
        if files.is_empty() && !unread && locals.is_none() {
            children.push(muted("No changes".into()).into_any_element());
        }
        self.changes_list(children)
    }

    fn changes_pick(&self) -> Option<&ottospace_core::changes::Pick> {
        self.model.change_pick(self.model.changes_root()?)
    }

    /// The branch group's heading: its pull request's, else its base's. Other areas their label.
    fn branch_label(&self, area: Area, pr: Option<u32>) -> String {
        let branch = self.model.changes_branch();
        // The pull request's when picked, or read from its base, not a fallback.
        let picked = self.changes_pick().is_some_and(|pick| pick.base.is_some());
        let pr = pr.filter(|_| picked || branch.is_some_and(|b| b.from_pr()));
        match (area, pr) {
            (Area::Branch, Some(n)) => format!("Pull request #{n}"),
            _ => area.label().to_string(),
        }
    }

    /// The branch group's heading: its pull request's button (`pr_button`), its base a button (`b`:
    /// its menu), accented while picked; under it a note when the base picked went.
    fn branch_heading(&self, pr: Option<u32>, n: usize, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let picked = self.changes_pick().is_some_and(|pick| pick.base.is_some());
        let colour = if picked { theme::PRIMARY } else { theme::MUTED };
        let base = div()
            .id("changes-base")
            .ml_auto()
            .flex_shrink()
            .flex()
            .gap_1()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_color(rgb(if picked { theme::PRIMARY } else { theme::BORDER_STRONG }))
            .text_xs()
            .text_color(rgb(colour))
            .cursor_pointer()
            .min_w_0()
            .max_w(px(150.))
            .child(
                cut_text(self.model.changes_root().map(|root| self.model.base_label(root)).unwrap_or_default())
                    .min_w_0(),
            )
            .child(div().flex_none().child("▾"))
            .child(self.controls.mark("changes:base"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_row_menu(ottospace_core::row_menu::MenuOf::ChangesBase, false, window, cx);
            }));
        let head = match self.pr_button(pr, n, cx) {
            Some(button) => div().flex().items_center().gap_1().px_2().pt_1().child(button),
            None => heading(&self.branch_label(Area::Branch, pr), n),
        };
        let mut all = vec![head.w_full().pr_2().child(base).into_any_element()];
        if self.changes_pick().is_some_and(|pick| pick.gone) {
            all.push(div().px_2().text_xs().text_color(rgb(theme::MUTED)).child(PICK_GONE).into_any_element());
        }
        let fetch = self.model.changes_root().and_then(|root| self.fetch_row(root, "changes:fetch".into(), cx));
        let behind = self.model.changes_root().and_then(|root| self.behind_row(root));
        all.extend(behind.map(|row| row.px_2().text_xs().into_any_element()));
        all.extend(fetch.map(|row| row.px_2().text_xs().text_color(rgb(theme::MUTED)).into_any_element()));
        all
    }

    /// The branch group's pull request (`pr`, while its heading names one): its icon (a stack's when
    /// stacked, with its place, `2/4`), `#991`, and `▾` with the menu of the task's and its stack's
    /// (`Model::stack_prs`); then the group's count.
    fn pr_button(&self, pr: Option<u32>, n: usize, cx: &mut Context<Self>) -> Option<gpui::Div> {
        // While the menu has rows it stays, whatever the read says (a commit not here, still reading).
        let root = self.model.changes_root()?;
        let menu = !self.model.stack_prs(root).is_empty();
        let named = pr.filter(|_| menu || self.branch_label(Area::Branch, pr) != Area::Branch.label());
        if named.is_none() && !menu {
            return None;
        }
        let place = self.model.stack_place(root);
        // Each of it shows: `Whole stack 4`.
        let whole = self.model.whole_at(root).map(|line| line.len());
        let icon = if place.is_some() || whole.is_some() { "icons/stack.svg" } else { "icons/pull-request.svg" };
        let muted = |text: String| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text);
        let button = div()
            .id("changes-pr")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1()
            .rounded_sm()
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .child(gpui::svg().path(icon).size(px(12.)).flex_none().text_color(rgb(theme::MUTED)))
            .child(match (whole, named) {
                (Some(_), _) => "Whole stack".into(),
                (_, Some(n)) => format!("#{n}"),
                _ => Area::Branch.label().to_string(),
            })
            .children(whole.map(|of| muted(of.to_string())))
            .children(place.map(|(at, of)| muted(format!("{at}/{of}"))))
            .when(menu, |b| {
                b.border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .cursor_pointer()
                    .child(div().flex_none().text_color(rgb(theme::MUTED)).child("▾"))
                    .child(self.controls.mark("changes:pr"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_row_menu(ottospace_core::row_menu::MenuOf::ChangesPr, false, window, cx);
                    }))
            });
        Some(div().flex().items_center().gap_1().child(button).child(muted(format!("· {n}"))))
    }

    fn changes_list(&self, children: Vec<gpui::AnyElement>) -> gpui::Div {
        let list = div().id("changes").flex_1().flex().flex_col().gap_1().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(children);
        self.bars.tracked("changes", list, &self.list_scroll, theme::RAISED).min_h(px(0.))
    }

    /// The section as the state gives it: whether the workspace has a checkout, its pull
    /// request's, the branch's read (`reading`, `read`, `no_base`, `unread`), and each row's area,
    /// status, tick and rect. Never a path or a name.
    pub(crate) fn changes_bar(&self) -> serde_json::Value {
        let root = self.model.changes_root();
        let marks = self.marks.borrow();
        let rows: Vec<serde_json::Value> = (self.model.changes_rows().into_iter().enumerate())
            .filter(|_| root.is_some())
            .map(|(at, row)| {
                let mut row = serde_json::json!(row);
                row["row"] = serde_json::json!(marks.get(&Mark::Change(at)).copied().map(rect));
                row
            })
            .collect();
        let branch = root.and_then(|_| self.model.changes_branch()).map(|b| match &b.listing {
            Listing::Reading | Listing::Unlisted => "reading",
            Listing::Read { .. } => "read",
            Listing::NoBase => "no_base",
            Listing::Unread => "unread",
        });
        let pr = root.is_some_and(|root| self.model.shown_pr(root).is_some());
        // The pull request menu's rows: which is shown, which the task's; never a number.
        let shown = root.and_then(|root| self.model.shown_pr(root)).map(|pr| pr.number);
        let prs: Vec<serde_json::Value> = (root.into_iter())
            .flat_map(|root| self.model.stack_prs(root).into_iter().map(move |pr| (root, pr)))
            .map(|(root, pr)| serde_json::json!({ "shown": Some(pr.number) == shown, "task": self.model.pr_task(root, pr.number) }))
            .collect();
        let pr_button = self.controls.bounds("changes:pr").map(rect).filter(|_| root.is_some());
        // The base: picked or the default, how many choices, the button; the stack's places.
        let chips = root.map(|root| self.model.stack_at(root)).unwrap_or_default();
        let drawn = ottospace_core::changes::stacked(&chips);
        let stack: Vec<serde_json::Value> =
            chips.into_iter().filter(|_| drawn).map(|chip| serde_json::json!({ "place": chip.place })).collect();
        let base = serde_json::json!({
            "picked": self.changes_pick().is_some_and(|pick| pick.base.is_some()),
            "gone": self.changes_pick().is_some_and(|pick| pick.gone),
            "choices": root.map_or(0, |root| self.model.base_choices(root).len()),
            "button": self.controls.bounds("changes:base").map(rect).filter(|_| root.is_some()),
        });
        serde_json::json!({
            "checkout": root.is_some(), "pr": pr, "branch": branch, "rows": rows, "base": base, "stack": stack,
            "prs": prs, "pr_button": pr_button,
        })
    }
}

/// Said once what was picked merged, or left the stack.
pub(crate) const PICK_GONE: &str = "What you picked is gone: back to the default";

/// An area's heading and how many files it has.
fn heading(label: &str, count: usize) -> gpui::Div {
    let muted = |text: String| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text);
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .pt_1()
        .child(div().text_xs().text_color(rgb(theme::TEXT)).child(label.to_string()))
        .child(muted(format!("· {count}")))
}

/// `path` cut (`short_path`) to the most letters whose tooltip, measured as drawn, fits the window.
fn fit_path(path: &str, window: &mut gpui::Window) -> String {
    // The window, less a margin each side and the tooltip's padding and border.
    let room = window.viewport_size().width - px(2. * theme::SPACE_4 + 2. * theme::SPACE_2 + 2.);
    let font = window.text_style().font();
    let fits = |text: String| {
        let tip = format!("Renamed from {text}");
        let run = gpui::TextRun {
            len: tip.len(),
            font: font.clone(),
            color: rgb(theme::TEXT).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window.text_system().shape_line(tip.into(), px(theme::TEXT_XS), &[run], None).width <= room
    };
    // The most letters that fit: a binary search, a shorter cut never wider. Chars bound the letters.
    let (mut lo, mut hi): (usize, usize) = (0, path.chars().count());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(short_path(path, mid)) { lo = mid } else { hi = mid - 1 }
    }
    short_path(path, lo)
}

/// A tree line's left padding, as the explorer pane's; deep lines stop stepping, so a name keeps room.
fn indent(depth: usize) -> f32 {
    crate::explorer_pane::indent(depth.min(8))
}

/// A file's or folder's Codicon, as the explorer pane draws it.
fn icon(name: &str, dir: bool) -> gpui::Svg {
    crate::explorer_pane::icon_svg(crate::explorer_pane::icon(name, dir, true, false))
}

/// A folder's line: always open, not a row list mode stops on.
fn folder_row(name: String, depth: usize) -> gpui::Div {
    let row = div().flex_none().min_h(px(crate::ROW)).flex().items_center().gap_1().pr_2().pl(px(indent(depth)));
    // The row's border and text size, so a folder lines up with the files under it.
    let row = row.border_1().border_color(gpui::transparent_black()).text_size(px(theme::TEXT_ROW));
    row.text_color(rgb(theme::MUTED)).child(icon(&name, true)).child(cut_text(name).flex_1())
}

/// A file's icon colour: its status's; a rename violet (the city's blue is a modification's), untracked its own.
fn tint(area: Area, status: Status) -> u32 {
    match (area, status) {
        (Area::Untracked, _) => hex(theme::COMPOSE),
        (_, Status::Renamed) => hex(theme::VISUAL),
        _ => crate::look::change(status),
    }
}
