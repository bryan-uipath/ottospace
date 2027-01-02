//! The history on the code view (`ottospace_core::model::rail_history`): read off the main thread a page at a time,
//! and listed in the files' place while there is no change to read.

use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use ottospace_core::model::rail_history::{Asked, Found, HistoryLine, PAGE};
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::side_rail::Act;
use ottospace_core::review::{self, Commit, HISTORY_FORMAT, parse_history};
use ottospace_core::{Action, Origin, theme};

use super::review::{ROW, counts};
use crate::look::rgb;
use crate::scrollbar::Fade;
use crate::{Workspace, child, cut_text, ui};

const TIME: Duration = Duration::from_secs(20);
const MOST: u64 = 16 << 20;
/// How often its count is read again: a fetch may have moved the base.
const RECOUNT: Duration = Duration::from_secs(60);
/// A commit's two lines.
const TALL: f32 = 44.;
/// With this many rows left under those on show, older ones are read.
const NEAR: usize = 12;

#[derive(Default)]
pub(super) struct History {
    read: Option<(Asked, Receiver<Option<Found>>)>,
    counted: Option<Instant>,
    /// Its end came in sight.
    end: bool,
    list: UniformListScrollHandle,
}

/// The first-parent commits, each with its files; a merge's are what it brought. Local objects only, and only where
/// Repos lists the checkout.
fn read(of: &Asked, roots: &[String]) -> Option<Found> {
    let top = crate::explorer_pane::listed_top(&of.root, roots)?;
    if !review::commit_id(&of.head) {
        return None;
    }
    let git = || {
        let mut git = child::git_read(&top);
        git.env("GIT_NO_LAZY_FETCH", "1");
        git
    };
    let behind = of.base.as_ref().filter(|base| review::base_ref(base)).and_then(|base| {
        let mut count = git();
        count.args(["rev-list", "--count", &format!("{}..{base}", of.head), "--"]);
        child::run(count, TIME, 64).ok().filter(|said| said.ok)?.out.trim().parse().ok()
    });
    // By the branch it is: `HEAD` alone would be the checkout's own.
    let named = of.base.as_ref().filter(|base| *base == "origin/HEAD").and_then(|base| {
        let mut name = git();
        name.args(["rev-parse", "--abbrev-ref", base]);
        let said = child::run(name, TIME, 1024).ok().filter(|said| said.ok)?;
        Some(said.out.trim().to_string()).filter(|name| !name.is_empty())
    });
    if of.count {
        return Some(Found { behind, named, ..Found::default() });
    }
    let mut log = git();
    // The first commit's files too, whatever the user's config says.
    log.args([
        "-c",
        "log.showRoot=true",
        "log",
        "--first-parent",
        "--diff-merges=first-parent",
        "--no-show-signature",
        "--no-color",
    ]);
    log.args(["--no-ext-diff", "--no-textconv", "-M", "--raw", "--no-abbrev", "--numstat", "-z", HISTORY_FORMAT]);
    log.arg(format!("--max-count={PAGE}")).arg(format!("--skip={}", of.skip)).args([&of.head, "--"]);
    let said = child::run(log, TIME, MOST).ok()?;
    let long = said.out.len() as u64 >= MOST;
    if !said.ok && !long {
        return None;
    }
    let (mut commits, short) = parse_history(&said.out);
    if long {
        // Cut short: the last one's files may not be all.
        commits.pop();
    }
    let more = !short && commits.len() == PAGE || long && !commits.is_empty();
    Some(Found { commits, more, behind, named })
}

fn lines(commit: &Commit) -> gpui::Div {
    let sum = |of: fn(&review::File) -> u32| commit.files.iter().map(of).fold(0, u32::saturating_add);
    counts(sum(|file| file.added), sum(|file| file.removed))
}

fn age(commit: &Commit) -> gpui::Div {
    let age = ottospace_core::tasks::age(commit.at, crate::now_ms());
    div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(age)
}

fn files(commit: &Commit) -> String {
    let (n, more) = (commit.files.len(), if commit.cut { "+" } else { "" });
    format!("{n}{more} file{}", if n == 1 { "" } else { "s" })
}

impl Workspace {
    /// Each tick: what the core asks of it read, and what was read since, to the core.
    pub(super) fn rail_history_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.side_rail.history.end) {
            self.dispatch(Action::SideRail(Act::HistoryMore), Origin::System, window, cx);
        }
        let due = self.side_rail.history.counted.is_none_or(|last| last.elapsed() >= RECOUNT);
        let asked = self.model.rail_history_asked();
        let asked = asked.or_else(|| due.then(|| self.model.rail_history_recount()).flatten());
        let reader = &mut self.side_rail.history;
        // One at a time: a read for what is no longer asked is not taken by the core.
        if let Some(of) = asked.filter(|_| reader.read.is_none()) {
            let (send, read_there) = channel();
            let roots = self.model.checkout_roots();
            (reader.read, reader.counted) = (Some((of.clone(), read_there)), Some(Instant::now()));
            std::thread::spawn(move || {
                let _ = send.send(read(&of, &roots));
                ottospace_mac::wake::post();
            });
        }
        let Some(Ok(found)) = reader.read.as_ref().map(|(_, read)| read.try_recv()) else { return };
        let Some((of, _)) = reader.read.take() else { return };
        self.dispatch(Action::SideRail(Act::History { of, found }), Origin::System, window, cx);
        cx.notify();
    }

    /// Rows up to `last` of `rows` are on show: older ones are read before the end.
    pub(super) fn rail_history_seen(&mut self, last: usize, rows: usize) {
        if last + NEAR >= rows && self.model.rail_history_has_more() && !self.side_rail.history.end {
            self.side_rail.history.end = true;
            ottospace_mac::wake::post();
        }
    }

    /// The branch, and its pull request or where it stands: over the files as over the history.
    pub(super) fn rail_stands_view(&self, dir: &str, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let stands = self.model.rail_stands(crate::now_ms())?;
        let line = div().flex().items_center().text_xs().text_color(rgb(theme::MUTED));
        let line = match stands.pr {
            Some(pr) => Some(line.child(self.rail_pr_mark(dir, pr, cx)).children(self.rail_refresh(dir, cx))),
            None if stands.says.is_empty() => None,
            None => {
                let tip = "As of your last git fetch";
                let says = div().id("side-rail-stands").min_w_0().child(cut_text(stands.says));
                let says = says.tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))));
                Some(line.child(says))
            }
        };
        let block = div().flex_none().px_3().py_2().border_b_1().border_color(rgb(theme::BORDER));
        Some(block.children(stands.branch.map(|branch| div().text_sm().child(cut_text(branch)))).children(line))
    }

    /// The history, in the files' place.
    pub(super) fn rail_history_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lines = std::rc::Rc::new(self.model.rail_history_lines(crate::now_ms(), &crate::calendar::zone_offset));
        let (count, on) = (lines.len(), self.model.rail_history_row());
        let shared = self.model.rail_history_shared();
        let rows = cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
            this.rail_history_seen(range.end, count);
            let row = |at: usize| match &lines[at] {
                HistoryLine::Day(day) => {
                    let row = div().h(px(TALL)).px_3().pb_1().flex().items_end();
                    let row = row.on_mouse_move(cx.listener(|this, _, window, cx| this.rail_points(None, window, cx)));
                    row.text_xs().text_color(rgb(theme::MUTED)).child(day.clone()).into_any_element()
                }
                HistoryLine::Commit(at) => this.rail_history_line(*at, shared, on == Some(*at), cx),
            };
            range.map(row).collect()
        });
        let handle = self.side_rail.history.list.clone();
        let list = uniform_list("side-rail-history", count, rows).track_scroll(handle.clone()).size_full();
        let handle = handle.0.borrow().base_handle.clone();
        let list = self.side_rail.code_bars.tracked_fade("side-rail-history", list, &handle, Fade::to(theme::RAISED));
        let list = div().id("side-rail-history-points").size_full().flex().flex_col().child(list);
        self.rail_points_end(list, cx).into_any_element()
    }

    /// A commit: its title; under it its id, the pull request it came by, its area, who made it if not all are
    /// one's; and its lines.
    fn rail_history_line(&self, at: usize, shared: bool, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(commit) = self.model.rail_commits().get(at) else { return div().into_any_element() };
        let (told, id) = (commit.told(), commit.id.clone());
        let by = (shared && !commit.by.is_empty()).then(|| commit.by.clone());
        let pr = told.pr.map(|number| format!("#{number}"));
        let facts = std::iter::once(commit.id[..7].to_string()).chain(pr).chain(told.area.map(String::from)).chain(by);
        // Cut short, its lines are not all: how many files says so.
        let facts = facts.chain(commit.cut.then(|| files(commit)));
        let facts = cut_text(facts.collect::<Vec<_>>().join(" · ")).flex_1().text_xs().text_color(rgb(theme::MUTED));
        let row = div().id(("side-rail-history", at)).relative().h(px(TALL)).w_full().px_3();
        row.flex()
            .flex_col()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(div().text_sm().child(cut_text(told.title.to_string())))
            .child(div().flex().items_center().gap_2().child(facts).child(lines(commit)).child(age(commit)))
            .child(self.rail_mark(format!("commit-{}", at + 1)))
            // The keyboard's.
            .children(on.then(|| ui::ring(0., 4.)))
            .on_mouse_move(cx.listener({
                let id = commit.id.clone();
                move |this, _, window, cx| this.rail_points(Some(&id), window, cx)
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.rail_step(Step::Commit { id: Some(id.clone()) }, window, cx);
                this.rail_take(window, cx);
            }))
            .into_any_element()
    }

    /// Over the files of a commit of it: back to it, and how much the commit changed.
    pub(super) fn rail_past_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let commit = self.model.rail_past()?;
        let back = div().id("side-rail-past").h(px(24.)).px_1p5().ml(px(-6.)).rounded(px(6.)).flex().items_center();
        let back = back
            .gap_1()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(gpui::svg().path("icons/go-back.svg").size(px(10.)).text_color(rgb(theme::TEXT)))
            .child("History")
            .child(self.rail_mark("history".into()))
            .tooltip(|_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip("Back to the history · Esc".into()))))
            .on_click(cx.listener(|this, _, window, cx| this.rail_step(Step::Commit { id: None }, window, cx)));
        let row = div().flex_none().h(px(ROW + 8.)).px_3().flex().items_center().gap_2().text_xs();
        let says = div().flex_1().text_right().text_color(rgb(theme::MUTED)).child(files(commit));
        Some(row.child(back).child(says).child(lines(commit)))
    }

    /// The row the keyboard is on in view.
    pub(super) fn rail_history_shown(&self) -> bool {
        let Some(on) = self.model.rail_history_row() else { return false };
        let lines = self.model.rail_history_lines(crate::now_ms(), &crate::calendar::zone_offset);
        let at = lines.iter().position(|line| *line == HistoryLine::Commit(on)).unwrap_or(0);
        self.side_rail.history.list.scroll_to_item(at, gpui::ScrollStrategy::Center);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branchs_history_has_its_merges_as_one_each_a_page_at_a_time() {
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!("ottospace-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let _gone = Gone(dir.clone());
        let top = dir.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.arg("-C").arg(&top).args(["-c", "user.name=Ann", "-c", "user.email=t@t"]).args(args);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            let said = git.output().expect("git runs");
            assert!(said.status.success(), "{args:?}");
            String::from_utf8_lossy(&said.stdout).trim().to_string()
        };
        let commit = |path: &str, says: &str| {
            std::fs::write(top.join(path), format!("{says}\n")).expect("a file");
            git(&["add", "-A"]);
            git(&["commit", "-qm", says]);
        };
        git(&["init", "-q", "-b", "main"]);
        commit("a.rs", "First");
        commit("a.rs", "feat(ui): rows (#3)\n\nWhy.");
        git(&["checkout", "-q", "-b", "side"]);
        commit("b.rs", "One");
        commit("c.rs", "Two");
        git(&["checkout", "-q", "main"]);
        git(&["merge", "-q", "--no-ff", "-m", "Merge pull request #4 from a/side", "-m", "The side", "side"]);
        let head = git(&["rev-parse", "HEAD"]);
        commit("d.rs", "Later");

        let root = top.to_string_lossy().into_owned();
        let roots = std::slice::from_ref(&root);
        let of = Asked { root: root.clone(), head, base: Some("main".into()), skip: 0, count: false };
        assert_eq!(read(&of, &[]), None, "Repos does not list it");
        assert_eq!(read(&Asked { head: "--all".into(), ..of.clone() }, roots), None);
        let found = read(&of, roots).expect("read");
        let says = |commit: &Commit| {
            let told = commit.told();
            let files = commit.files.iter().map(|file| file.path.clone()).collect::<Vec<_>>();
            (told.title.to_string(), told.pr, files, commit.by.clone())
        };
        let merge = ("The side".into(), Some(4), vec!["b.rs".into(), "c.rs".into()], "Ann".into());
        let rows = ("rows".into(), Some(3), vec!["a.rs".into()], "Ann".into());
        let first = ("First".into(), None, vec!["a.rs".into()], "Ann".into());
        assert_eq!(found.commits.iter().map(says).collect::<Vec<_>>(), [merge, rows, first]);
        assert_eq!(found.commits[2].parent, review::EMPTY_TREE);
        assert_eq!((found.behind, found.more, found.commits[1].body.trim()), (Some(1), false, "Why."));
        assert_eq!(read(&Asked { skip: 1, ..of.clone() }, roots).expect("read").commits.len(), 2);
        let counting = Asked { count: true, ..of };
        let counted = read(&counting, roots).expect("read");
        assert_eq!((counted.commits.len(), counted.behind), (0, Some(1)));
        // The remote's default branch by its name.
        git(&["update-ref", "refs/remotes/origin/main", "main"]);
        git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main"]);
        let counted = read(&Asked { base: Some("origin/HEAD".into()), ..counting }, roots).expect("read");
        assert_eq!((counted.behind, counted.named.as_deref()), (Some(1), Some("origin/main")));
    }
}
