//! The commits of the code view's change (`ottospace_core::model::rail_commits`): read off the main thread,
//! once for each time the change is, and listed under its files.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use gpui::{Context, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use ottospace_core::model::rail_commits::{CommitLine, MAX_COMMITS};
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::side_rail::Act;
use ottospace_core::review::{self, COMMITS_FORMAT, Commit, commit_prs, parse_commits};
use ottospace_core::{Action, Origin, theme};

use super::review::{ROW, counts};
use crate::look::rgb;
use crate::scrollbar::Fade;
use crate::{Workspace, child, cut_text, ui};

const TIME: Duration = Duration::from_secs(10);
const MOST: u64 = 4 << 20;
/// The rows on show at once.
const ROWS: usize = 6;

/// None: git could not say. `true`: more than are kept; and each one's pull request is known.
type Found = Option<(Vec<Commit>, bool, bool)>;

#[derive(Default)]
pub(super) struct Commits {
    /// On its way: for which checkout and ask.
    read: Option<(String, u64, Receiver<Found>)>,
    list: UniformListScrollHandle,
    /// The commit its list last scrolled to.
    at: Option<String>,
}

/// The commits from its base to where it ends, merges left out, each with its files, and in the whole stack its
/// pull request: only where Repos lists the checkout, local objects only.
fn read(of: &review::Base, roots: &[String]) -> Found {
    let (root, base, head) = (of.root.as_str(), of.base.as_str(), of.head.as_deref());
    let top = crate::explorer_pane::listed_top(root, roots)?;
    let sound = (review::base_ref(base) || base == review::LAST_COMMIT) && head.is_none_or(review::commit_id);
    if !sound {
        return None;
    }
    let from = head.map_or(base.to_string(), |head| review::moved_base(base, head));
    let mut git = child::git_read(&top);
    git.env("GIT_NO_LAZY_FETCH", "1");
    git.args(["log", "--no-show-signature", "--no-color", "--no-ext-diff", "--no-textconv", "--no-merges"]);
    git.args(["-M", "--raw", "--no-abbrev", "--numstat", "-z", COMMITS_FORMAT]);
    // One more than are kept: there are more.
    git.arg(format!("--max-count={}", MAX_COMMITS + 1)).arg(format!("{from}..{}", head.unwrap_or("HEAD"))).arg("--");
    let said = child::run(git, TIME, MOST).ok()?;
    let long = said.out.len() as u64 >= MOST;
    if !said.ok && !long {
        return None;
    }
    let (mut commits, short) = parse_commits(&said.out);
    if long {
        // Cut short: the last one's files may not be all.
        commits.pop();
    }
    let parents = parents(&top, &from, &of.layers);
    if let Some(parents) = &parents {
        let prs = commit_prs(parents, &of.layers);
        commits.iter_mut().for_each(|commit| commit.pr = prs.get(commit.id.as_str()).copied());
    }
    Some((commits, long || short, parents.is_some()))
}

/// Each commit from `from` to each of `layers`, with its parents (`commit_prs`). None: one alone, or
/// one of the stack is not here, and whose a commit is cannot be said.
fn parents(top: &std::path::Path, from: &str, layers: &[(u32, String)]) -> Option<String> {
    if layers.is_empty() || !layers.iter().all(|(_, id)| review::commit_id(id)) {
        return None;
    }
    let mut git = crate::stack_fetch::read(top);
    git.args(["rev-list", "--parents"]).args(layers.iter().map(|(_, id)| id)).arg(format!("^{from}")).arg("--");
    let said = child::run(git, TIME, MOST).ok()?;
    (said.ok && (said.out.len() as u64) < MOST).then_some(said.out)
}

impl Workspace {
    /// Each tick: the commits read when the change was, and what was read since, to the core.
    pub(super) fn rail_commits_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((asked, asking)) = self.model.rail_commits_asked() else { return };
        let root = asked.root.clone();
        let reader = &mut self.side_rail.commits;
        if !reader.read.as_ref().is_some_and(|(of, ask, _)| (of, *ask) == (&root, asking)) {
            let (send, read_there) = channel();
            let roots = self.model.checkout_roots();
            reader.read = Some((root.clone(), asking, read_there));
            std::thread::spawn(move || {
                let _ = send.send(read(&asked, &roots));
                ottospace_mac::wake::post();
            });
        }
        let Some(Ok(found)) = reader.read.as_ref().map(|(.., read)| read.try_recv()) else { return };
        reader.read = None;
        let (commits, cut, by_pr) =
            found.map_or((None, false, false), |(commits, cut, by_pr)| (Some(commits), cut, by_pr));
        self.dispatch(Action::SideRail(Act::Commits { root, asking, commits, cut, by_pr }), Origin::System, window, cx);
        cx.notify();
    }

    /// Under the files: of a commit of the history, the others; else the whole change, then its commits, the newest first, the whole stack's by pull request.
    /// None while there is none.
    pub(super) fn rail_commits_view(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let count = self.model.rail_commits().len();
        if count == 0 {
            return None;
        }
        let picked = self.model.rail_commit().map(|commit| commit.id.clone());
        let open = self.model.rail_commits_open();
        let past = self.model.rail_past().is_some();
        let cut = match past {
            true => self.model.rail_history_has_more(),
            false => self.model.city_change(ottospace_core::model::city::At::Rail)?.commits.as_ref()?.1,
        };
        let step = |id: &'static str, icon, tip: &'static str, forward: bool| {
            let to = self.model.rail_commit_next(forward).map(String::from);
            let there = to.is_some();
            let button = div().id(id).size(px(20.)).flex().items_center().justify_center().rounded(px(4.));
            button
                .child(gpui::svg().path(icon).size(px(10.)).text_color(rgb(theme::MUTED)))
                .when(!there, |button| button.opacity(0.35))
                .when(there, |button| button.cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER))))
                .child(self.rail_mark(id.into()))
                .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if to.is_some() {
                        this.rail_step(Step::Commit { id: to.clone() }, window, cx);
                    }
                }))
        };
        let says = format!("{count}{}", if cut { "+" } else { "" });
        let head = div().id("side-rail-commits").flex_none().h(px(ROW + 4.)).px_3().flex().items_center().gap_2();
        let head = head
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .child(ui::fold_mark(open).text_color(rgb(theme::MUTED)))
            .child(if past { "History" } else { "Commits" })
            .child(div().flex_1().child(says))
            .child(self.rail_mark("commits".into()))
            .child(step("commit-before", "icons/go-back.svg", "The commit before ([k)", false))
            .child(step("commit-after", "icons/go-forward.svg", "The commit after (]k)", true))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::Commits { on: !open }, window, cx)));
        let lines = std::rc::Rc::new(self.model.rail_commit_lines());
        let rows = lines.len();
        let list = open.then(|| {
            let mine = &mut self.side_rail.commits;
            if mine.at != picked {
                let commits = self.model.rail_commits();
                let on = |line: &CommitLine| matches!(line, CommitLine::Commit(at) if Some(&commits[*at].id) == picked.as_ref());
                let at = lines.iter().position(on).unwrap_or(0);
                mine.list.scroll_to_item(at, gpui::ScrollStrategy::Center);
                mine.at = picked;
            }
            let handle = mine.list.clone();
            let row = cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                if past {
                    this.rail_history_seen(range.end, rows);
                }
                range.map(|at| this.rail_commit_line(&lines[at], cx)).collect()
            });
            let list = uniform_list("side-rail-commits-list", rows, row).track_scroll(handle.clone()).size_full();
            let handle = handle.0.borrow().base_handle.clone();
            let bars = &mut self.side_rail.code_bars;
            let list = bars.tracked_fade("side-rail-commits-list", list, &handle, Fade::to(theme::RAISED));
            let list = div().id("side-rail-commits-points").size_full().flex().flex_col().child(list);
            let list = self.rail_points_end(list, cx);
            div().flex_none().h(px(rows.min(ROWS) as f32 * ROW)).flex().flex_col().child(list)
        });
        Some(div().flex_none().border_t_1().border_color(rgb(theme::BORDER)).pb_1().child(head).children(list))
    }

    fn rail_commit_line(&self, line: &CommitLine, cx: &mut Context<Self>) -> gpui::AnyElement {
        let (number, title, commits, shut, picked) = match line {
            CommitLine::All => return self.rail_commit_row(0, cx).into_any_element(),
            CommitLine::Commit(at) => return self.rail_commit_row(at + 1, cx).into_any_element(),
            CommitLine::Pr { number, title, commits, shut, picked } => (*number, title, commits, *shut, *picked),
        };
        // 0: over those of none.
        let id = number.unwrap_or(0);
        let says = number.map_or("Not in a pull request".into(), |number| format!("#{number} {title}"));
        let row = div().id(("side-rail-commits-pr", id as usize)).h(px(ROW)).w_full().px_3().flex().items_center();
        // As a folder of the files over them.
        row.gap_2()
            .text_sm()
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .when(picked, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .child(ui::fold_mark(!shut).text_color(rgb(theme::MUTED)))
            .child(cut_text(says).flex_1())
            .child(div().flex_none().text_xs().child(commits.to_string()))
            .child(self.rail_mark(format!("commits-pr-{id}")))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::CommitsPr { number }, window, cx)))
            .into_any_element()
    }

    /// The whole change's (0), or a commit's.
    fn rail_commit_row(&self, at: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let commit = at.checked_sub(1).and_then(|at| self.model.rail_commits().get(at));
        let id = commit.map(|commit| commit.id.clone());
        let by_pr =
            self.model.city_change(ottospace_core::model::city::At::Rail).is_some_and(|change| change.commits_by_pr);
        let shown = id.as_ref() == self.model.rail_commit().map(|commit| &commit.id);
        let row = div().id(("side-rail-commit", at)).h(px(ROW)).w_full().px_3().flex().items_center().gap_2().text_sm();
        let row = row
            .cursor_pointer()
            .when(shown, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            // Under its pull request's heading, where there are headings.
            .when(commit.is_some() && by_pr, |row| row.pl(px(12. + 2. * 14.)))
            .child(self.rail_mark(format!("commit-{at}")));
        let row = match commit {
            None => row.child(div().flex_1().child("All changes")),
            Some(commit) => {
                let sum = |of: fn(&review::File) -> u32| commit.files.iter().map(of).fold(0, u32::saturating_add);
                let age = ottospace_core::tasks::age(commit.at, crate::now_ms());
                // One of the history as it is listed there.
                let title = match self.model.rail_past() {
                    Some(_) => commit.told().title.to_string(),
                    None => commit.subject.clone(),
                };
                row.child(cut_text(title).flex_1())
                    .child(counts(sum(|file| file.added), sum(|file| file.removed)))
                    .child(div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(age))
            }
        };
        let over = id.clone();
        let row =
            row.on_mouse_move(cx.listener(move |this, _, window, cx| this.rail_points(over.as_deref(), window, cx)));
        row.on_click(
            cx.listener(move |this, _, window, cx| this.rail_step(Step::Commit { id: id.clone() }, window, cx)),
        )
    }

    /// The pointer on a commit's row (`id`), or on none: the city lights what it changed. By its moves: a row
    /// scrolled away under it never says that it left.
    pub(super) fn rail_points(&mut self, id: Option<&str>, window: &Window, cx: &mut Context<Self>) {
        if !self.model.rail_points_at(id) {
            self.rail_step(Step::Point { id: id.map(String::from) }, window, cx);
        }
    }

    /// `list` of commits: off it, or scrolled, none is pointed at until the pointer moves.
    pub(super) fn rail_points_end(
        &self,
        list: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        list.on_hover(cx.listener(|this, on: &bool, window, cx| {
            if !on {
                this.rail_points(None, window, cx)
            }
        }))
        .on_scroll_wheel(cx.listener(|this, _, window, cx| this.rail_points(None, window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branchs_commits_come_each_with_its_own_files_and_no_merge() {
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = std::env::temp_dir().join(format!("ottospace-commits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let _gone = Gone(dir.clone());
        let top = dir.canonicalize().expect("resolved");
        let git = |args: &[&str]| {
            let mut git = std::process::Command::new("git");
            git.arg("-C").arg(&top).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args);
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
            assert!(git.output().expect("git runs").status.success(), "{args:?}");
        };
        let write = |path: &str, text: &str| std::fs::write(top.join(path), text).expect("a file");
        let commit = |says: &str| {
            git(&["add", "-A"]);
            git(&["commit", "-qm", says]);
        };
        git(&["init", "-q", "-b", "main"]);
        write("a.rs", "one\n");
        commit("base");
        git(&["checkout", "-q", "-b", "feature"]);
        write("a.rs", "one\ntwo\n");
        commit("Add two");
        git(&["mv", "a.rs", "b.rs"]);
        write("c.rs", "one\n");
        commit("Move it");
        git(&["checkout", "-q", "main"]);
        write("z.rs", "one\n");
        commit("theirs");
        git(&["checkout", "-q", "feature"]);
        git(&["merge", "-q", "--no-edit", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Nothing"]);

        let root = top.to_string_lossy().into_owned();
        let read = |base: &str, head: Option<&str>, layers: &[(u32, String)], roots: &[String]| {
            let (root, base, head) = (root.clone(), base.into(), head.map(String::from));
            read(&review::Base { root, base, from: None, head, layers: layers.to_vec() }, roots)
        };
        assert_eq!(read("main", None, &[], &[]), None, "Repos does not list it");
        let roots = std::slice::from_ref(&root);
        assert_eq!(read("--output=x", None, &[], roots), None);
        let (commits, cut, _) = read("main", None, &[], roots).expect("read");
        let says = |commit: &Commit| {
            let files = commit.files.iter().map(|f| (f.path.clone(), f.from.clone(), f.added)).collect::<Vec<_>>();
            (commit.subject.clone(), files)
        };
        let all: Vec<_> = commits.iter().map(says).collect();
        let moved = vec![("b.rs".into(), Some("a.rs".into()), 0), ("c.rs".into(), None, 1)];
        let first = vec![("a.rs".into(), None, 1)];
        assert_eq!(all, [("Nothing".into(), vec![]), ("Move it".into(), moved), ("Add two".into(), first)]);
        assert!(!cut && commits[1].parent == commits[2].id);
        // To another commit than the one checked out.
        assert_eq!(read("main", Some(&commits[2].id), &[], roots).expect("read").0.len(), 1);
        // The whole stack: each of the lowest pull request that has it. One not here, none is said.
        let prs = |layers: &[(u32, String)]| {
            let (commits, _, by_pr) = read("main", None, layers, roots).expect("read");
            (commits.iter().map(|commit| commit.pr).collect::<Vec<_>>(), by_pr)
        };
        let (low, high) = ((1, commits[2].id.clone()), (2, commits[1].id.clone()));
        assert_eq!(prs(&[low.clone(), high.clone()]), (vec![None, Some(2), Some(1)], true));
        assert_eq!(prs(&[(1, String::new()), high.clone()]), (vec![None; 3], false));
        assert_eq!(prs(&[(1, "9".repeat(40)), high]), (vec![None; 3], false));
        // All of it made again since: known, and of none.
        git(&["checkout", "-q", "-B", "feature", "main"]);
        write("d.rs", "one\n");
        commit("Again");
        assert_eq!(prs(&[low]), (vec![None], true));
    }
}
