//! The commits of the code view's change (`ottospace_core::model::rail_commits`): read off the main thread,
//! once for each time the change is, and listed under its files.

use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use gpui::{Context, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list};
use ottospace_core::model::rail_commits::MAX_COMMITS;
use ottospace_core::model::rail_review::Step;
use ottospace_core::model::side_rail::Act;
use ottospace_core::review::{self, COMMITS_FORMAT, Commit, parse_commits};
use ottospace_core::{Action, Origin, theme};

use super::review::{ROW, counts};
use crate::look::rgb;
use crate::scrollbar::Fade;
use crate::{Workspace, child, cut_text, ui};

const TIME: Duration = Duration::from_secs(10);
const MOST: u64 = 4 << 20;
/// The rows on show at once.
const ROWS: usize = 6;

/// None: git could not say. `true`: more than are kept.
type Found = Option<(Vec<Commit>, bool)>;

#[derive(Default)]
pub(super) struct Commits {
    /// The checkout and the ask on its way, or read last.
    of: Option<(String, u64)>,
    read: Option<Receiver<Found>>,
    list: UniformListScrollHandle,
    /// The commit its list last scrolled to.
    at: Option<String>,
}

/// The commits from `base` to `head` (none: `HEAD`) of the checkout at `root`, merges left out, each with its
/// files: only where Repos lists it, local objects only.
fn read(root: &str, base: &str, head: Option<&str>, roots: &[String]) -> Found {
    let top = crate::explorer_pane::listed_top(root, roots)?;
    let sound = (review::base_ref(base) || base == review::LAST_COMMIT) && head.is_none_or(review::commit_id);
    if !sound {
        return None;
    }
    let from = head.map_or(base.to_string(), |head| review::moved_base(base, head));
    log(&top, &format!("{from}..{}", head.unwrap_or("HEAD")))
}

fn log(top: &Path, range: &str) -> Found {
    let mut git = child::git_read(top);
    git.env("GIT_NO_LAZY_FETCH", "1");
    git.args(["log", "--no-show-signature", "--no-color", "--no-ext-diff", "--no-textconv", "--no-merges"]);
    git.args(["-M", "--raw", "--no-abbrev", "--numstat", "-z", COMMITS_FORMAT]);
    // One more than are kept: there are more.
    git.arg(format!("--max-count={}", MAX_COMMITS + 1)).args([range, "--"]);
    let said = child::run(git, TIME, MOST).ok()?;
    let long = said.out.len() as u64 >= MOST;
    if !said.ok && !long {
        return None;
    }
    let mut commits = parse_commits(&said.out);
    if long {
        // Cut short: the last one's files may not be all.
        commits.pop();
    }
    Some((commits, long))
}

impl Workspace {
    /// Each tick: the commits read when the change was, and what was read since, to the core.
    pub(super) fn rail_commits_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let asked = self.model.rail_commits_asked();
        let asked =
            asked.map(|(root, base, head, ask)| (root.to_string(), base.to_string(), head.map(String::from), ask));
        let Some((root, base, head, asking)) = asked else { return };
        let of = Some((root.clone(), asking));
        let reader = &mut self.side_rail.commits;
        if reader.of != of {
            let (send, read_there) = channel();
            let (at, roots) = (root.clone(), self.model.checkout_roots());
            (reader.of, reader.read) = (of, Some(read_there));
            std::thread::spawn(move || {
                let _ = send.send(read(&at, &base, head.as_deref(), &roots));
                ottospace_mac::wake::post();
            });
        }
        let Some(Ok(found)) = reader.read.as_ref().map(Receiver::try_recv) else { return };
        (reader.read, reader.of) = (None, None);
        let (commits, cut) = found.map_or((None, false), |(commits, cut)| (Some(commits), cut));
        self.dispatch(Action::SideRail(Act::Commits { root, asking, commits, cut }), Origin::System, window, cx);
        cx.notify();
    }

    /// Under the files: the whole change, then its commits, the newest first. None while there is none.
    pub(super) fn rail_commits_view(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let commits: Rc<[Commit]> = self.model.rail_commits().into();
        if commits.is_empty() {
            return None;
        }
        let picked = self.model.rail_commit().map(|commit| commit.id.clone());
        let open = self.model.rail_commits_open();
        let cut = self.model.city_change(ottospace_core::model::city::At::Rail)?.commits.as_ref()?.1;
        let step = |id: &'static str, icon, tip: &'static str, forward: bool| {
            let to = self.model.rail_commit_next(forward).map(String::from);
            let there = to.is_some();
            let button = div().id(id).size(px(20.)).flex().items_center().justify_center().rounded(px(4.));
            button
                .child(gpui::svg().path(icon).size(px(10.)).text_color(rgb(theme::MUTED)))
                .when(!there, |button| button.opacity(0.35))
                .when(there, |button| button.cursor_pointer().hover(|s| s.bg(rgb(theme::BORDER))))
                .children(self.rail_mark(id.into()))
                .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if to.is_some() {
                        this.rail_step(Step::Commit { id: to.clone() }, window, cx);
                    }
                }))
        };
        let count = format!("{}{}", commits.len(), if cut { "+" } else { "" });
        let head = div().id("side-rail-commits").flex_none().h(px(ROW + 4.)).px_3().flex().items_center().gap_2();
        let head = head
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .child(ui::fold_mark(open).text_color(rgb(theme::MUTED)))
            .child("Commits")
            .child(div().flex_1().child(count))
            .children(self.rail_mark("commits".into()))
            .child(step("commit-before", "icons/go-back.svg", "The commit before ([k)", false))
            .child(step("commit-after", "icons/go-forward.svg", "The commit after (]k)", true))
            .on_click(cx.listener(move |this, _, window, cx| this.rail_step(Step::Commits { on: !open }, window, cx)));
        let rows = commits.len() + 1;
        let list = open.then(|| {
            let mine = &mut self.side_rail.commits;
            if mine.at != picked {
                let at = commits.iter().position(|commit| Some(&commit.id) == picked.as_ref()).map_or(0, |at| at + 1);
                mine.list.scroll_to_item(at, gpui::ScrollStrategy::Center);
                mine.at = picked.clone();
            }
            let handle = mine.list.clone();
            let row = cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let row = |at: usize| this.rail_commit_row(at, &commits, picked.as_deref(), cx).into_any_element();
                range.map(row).collect()
            });
            let list = uniform_list("side-rail-commits-list", rows, row).track_scroll(handle.clone()).size_full();
            let handle = handle.0.borrow().base_handle.clone();
            let bars = &mut self.side_rail.code_bars;
            let list = bars.tracked_fade("side-rail-commits-list", list, &handle, Fade::to(theme::RAISED));
            div().flex_none().h(px(rows.min(ROWS) as f32 * ROW)).flex().flex_col().child(list)
        });
        Some(div().flex_none().border_t_1().border_color(rgb(theme::BORDER)).pb_1().child(head).children(list))
    }

    /// The whole change's (0), or a commit's.
    fn rail_commit_row(
        &self,
        at: usize,
        commits: &[Commit],
        picked: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let commit = at.checked_sub(1).and_then(|at| commits.get(at));
        let id = commit.map(|commit| commit.id.clone());
        let shown = id.as_deref() == picked;
        let row = div().id(("side-rail-commit", at)).h(px(ROW)).w_full().px_3().flex().items_center().gap_2().text_sm();
        let row = row
            .cursor_pointer()
            .when(shown, |row| row.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::BORDER)))
            .children(self.rail_mark(format!("commit-{at}")));
        let row = match commit {
            None => row.child(div().flex_1().child("All changes")),
            Some(commit) => {
                let sum = |of: fn(&review::File) -> u32| commit.files.iter().map(of).fold(0, u32::saturating_add);
                let age = ottospace_core::tasks::age(commit.at, crate::now_ms());
                row.child(cut_text(commit.subject.clone()).flex_1())
                    .child(counts(sum(|file| file.added), sum(|file| file.removed)))
                    .child(div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(age))
            }
        };
        row.on_click(
            cx.listener(move |this, _, window, cx| this.rail_step(Step::Commit { id: id.clone() }, window, cx)),
        )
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
        assert_eq!(read(&root, "main", None, &[]), None, "Repos does not list it");
        let roots = std::slice::from_ref(&root);
        assert_eq!(read(&root, "--output=x", None, roots), None);
        let (commits, cut) = read(&root, "main", None, roots).expect("read");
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
        assert_eq!(read(&root, "main", Some(&commits[2].id), roots).expect("read").0.len(), 1);
    }
}
