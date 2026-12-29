//! A pull request's review threads in a viewer of its diff: comments (`diff_comments`) from GitHub,
//! gone to and folded as the user's, answered with `pr_post`. Read and placed by the shell: `pr_threads`.

use super::diff_comments::DiffComment;
use super::threads::Audience;
use super::{Effect, Model, PaneId};
use crate::features::Feature;
use crate::layers::Off;
use crate::pr_threads::Thread;

/// Why a client may not say what is on GitHub.
pub const SHELLS_ALONE: &str = "only Taloplex reads a pull request's threads";

/// A pull request at the commit a viewer's diff of it ends at.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Of {
    /// The checkout the diff is read in.
    pub root: String,
    pub number: u32,
    /// `owner/name` on github.com.
    pub slug: String,
    pub head: String,
}

impl Of {
    /// Open pull request `pr` in the checkout at `root`. None: not on github.com, or its commit is not known.
    pub(super) fn new(root: &str, pr: &crate::prs::Pr) -> Option<Self> {
        let head = pr.head_ref_oid.clone().filter(|head| crate::review::commit_id(head))?;
        Some(Of { root: root.into(), number: pr.number, slug: pr.base_slug()?, head })
    }

    /// `path` from the repository's top.
    pub(super) fn within<'a>(&self, path: &'a str) -> Option<&'a str> {
        path.strip_prefix(self.root.trim_end_matches('/'))?.strip_prefix('/')
    }
}

/// What gh gave of a pull request.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub of: Of,
    pub threads: Vec<Thread>,
    /// The user opened it.
    pub mine: bool,
    /// Its title and description (`pr_threads::Page`).
    pub brief: std::sync::Arc<str>,
    /// Those words' hash: others are another page to read.
    pub(super) record: String,
}

impl Read {
    pub(super) fn new(of: Of, threads: Vec<Thread>, mine: bool, brief: String) -> Self {
        let record = format!("{:x}", super::remote::hash(&brief));
        Read { of, threads, mine, brief: brief.into(), record }
    }
}

/// What a comment from GitHub has besides its rows and words.
#[derive(Clone, Debug, PartialEq)]
pub struct Remote {
    pub of: Of,
    /// GitHub's id of its thread.
    pub thread: String,
    /// The file it is on there: another name than here, in a stack that renames it.
    pub path: String,
    /// Who wrote each of its words; none: a deleted account.
    pub by: Vec<Option<String>>,
    pub resolved: bool,
    /// The user may resolve it, or reopen it once it is.
    pub turns: bool,
    /// In the user's review, not submitted yet.
    pub pending: bool,
    /// Comments of it past those read.
    pub more: usize,
    /// On a whole stack, why it is beside its line.
    pub off: Option<Off>,
}

/// Where a thread is on a viewer's diff.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub thread: String,
    pub rows: [u32; 2],
    pub lines: Option<[u32; 2]>,
    pub off: Option<Off>,
}

/// One pull request in one checkout, at whichever commit.
fn same(a: &Of, b: &Of) -> bool {
    a.root == b.root && super::pr_post::same_pr(a, b)
}

impl Model {
    /// The open pull request viewer `pane`'s diff is the whole change of: from its base to its head.
    pub fn viewer_pr(&self, pane: PaneId) -> Option<Of> {
        let view = self.viewers.get(&pane).filter(|view| view.diff && self.features.on(Feature::PrThreads))?;
        // A whole stack's is no one pull request's, though another may go from its base to its head.
        let base = view.base.as_ref().filter(|base| base.layers.is_empty())?;
        let to_base = |pr: &&crate::prs::Pr| {
            pr.base_ref_name.as_deref().is_some_and(|of| crate::changes::reads_from(&base.base, of))
        };
        let pr = match &base.head {
            Some(head) => {
                let on = |pr: &&crate::prs::Pr| pr.head_ref_oid.as_ref() == Some(head) && to_base(pr);
                let all: Vec<_> = self.checkout_open_prs(&base.root)?.iter().filter(on).collect();
                // Two of one commit: the one picked.
                let picked =
                    all.iter().find(|pr| Some(pr.number) == self.change_pick(&base.root).and_then(|pick| pick.pr));
                *picked.or(all.first())?
            }
            None => {
                let branch = self.checkout_branch(&base.root)?;
                self.checkout_pr(&base.root).filter(|pr| crate::prs::at_head(pr, branch) && to_base(pr))?
            }
        };
        Of::new(&base.root, pr)
    }

    /// The pull requests a comment in viewer `pane` may be for: those its diff is. None of a stack out of step, or not
    /// checked yet (`behind`): its lines are not all GitHub's.
    pub(super) fn viewer_prs(&self, pane: PaneId) -> Vec<Of> {
        let whole = self.viewers.get(&pane).and_then(|view| view.base.as_ref()).filter(|base| !base.layers.is_empty());
        let behind = whole.is_some_and(|base| self.behind(&base.root).is_none_or(|behind| !behind.is_empty()));
        if behind { Vec::new() } else { self.viewer_all_prs(pane) }
    }

    /// The pull requests viewer `pane`'s diff is: its one, or a whole stack's, the bottom one first.
    fn viewer_all_prs(&self, pane: PaneId) -> Vec<Of> {
        let view = self.viewers.get(&pane).filter(|view| view.diff && self.features.on(Feature::PrThreads));
        let Some(base) = view.and_then(|view| view.base.as_ref()).filter(|base| !base.layers.is_empty()) else {
            return self.viewer_pr(pane).into_iter().collect();
        };
        let open = self.checkout_open_prs(&base.root).unwrap_or_default();
        let of = |(number, _): &(u32, String)| Of::new(&base.root, open.iter().find(|pr| pr.number == *number)?);
        let of = |layer: &(u32, String)| of(layer).filter(|of| of.head == layer.1);
        base.layers.iter().filter_map(of).collect()
    }

    /// The open pull request that shows at `root`, whose description its review list opens with:
    /// also with commits of the user's not pushed yet.
    pub(super) fn review_pr(&self, root: &str) -> Option<Of> {
        let pr = self.shown_pr(root).filter(|_| self.features.on(Feature::PrThreads))?;
        Of::new(root, pr)
    }

    /// The pull request of the checkout at `root` as last read, its description another's words: also
    /// at the commit before, while a push is read.
    pub fn review_brief(&self, root: &str) -> Option<&Read> {
        let of = self.review_pr(root)?;
        self.pr_threads.iter().find(|read| same(&read.of, &of))
    }

    /// The pull requests whose diffs or briefs are open in viewers, or whose review lists or code view are, each once: whose
    /// threads and description are read.
    pub fn prs_viewed(&self) -> Vec<Of> {
        let mut all: Vec<Of> = Vec::new();
        let lists = self.panes.iter().filter_map(|pane| match &pane.kind {
            super::Kind::Review { root } => self.review_pr(root),
            _ => None,
        });
        let briefs = self.viewers.values().filter_map(|view| view.base.as_ref().filter(|base| base.is_brief()));
        let briefs = briefs.filter_map(|base| self.review_pr(&base.root));
        for of in self
            .viewers
            .keys()
            .flat_map(|pane| self.viewer_all_prs(*pane))
            .chain(lists)
            .chain(briefs)
            .chain(self.rail_brief())
        {
            if !all.contains(&of) {
                all.push(of);
            }
        }
        all
    }

    /// The threads viewer `pane`'s file has on GitHub, as last read, by pull request. A whole stack's: of every file,
    /// which may have another name in each (`layers::Layer::path`).
    pub fn viewer_pr_threads(&self, pane: PaneId) -> Vec<(Of, Vec<&Thread>)> {
        let Some(path) = self.file_path(pane) else { return Vec::new() };
        let whole = self.viewer_pr(pane).is_none();
        let of = |of: Of| {
            let rel = of.within(&path)?;
            let read = self.pr_threads.iter().find(|read| read.of == of)?;
            let threads = read.threads.iter().filter(|t| whole || t.path == rel).collect();
            Some((of, threads))
        };
        self.viewer_all_prs(pane).into_iter().filter_map(of).collect()
    }

    /// A pull request as gh gave it: each viewer of its diff has its threads placed.
    pub(super) fn set_pr_threads(&mut self, read: Read, effects: &mut Vec<Effect>) {
        self.pr_threads.retain(|had| (&had.of.root, had.of.number) != (&read.of.root, read.of.number));
        let on: Vec<_> =
            self.viewers.keys().copied().filter(|pane| self.viewer_all_prs(*pane).contains(&read.of)).collect();
        self.pr_threads.push(read);
        on.into_iter().for_each(|pane| self.comments_find(pane, effects));
    }

    /// Where the threads are on viewer `pane`'s diff: those not there are drawn no more.
    pub(super) fn pr_threads_placed(&mut self, pane: PaneId, placed: Vec<Placed>) {
        let all = self.viewer_pr_threads(pane);
        if all.is_empty() {
            return;
        }
        let find =
            |id: &str| all.iter().find_map(|(of, all)| Some((of.clone(), (*all.iter().find(|t| t.id == id)?).clone())));
        let last = self.viewers.get(&pane).map_or(0, |view| view.rows());
        let each: Vec<(Placed, Of, Thread)> = (placed.into_iter())
            .filter(|at| at.rows[0] <= at.rows[1] && at.rows[1] < last)
            .filter_map(|at| find(&at.thread).map(|(of, thread)| (at, of, thread)))
            .filter(|(.., thread)| !thread.said.is_empty())
            .collect();
        let had = self.viewer_comments(pane).into_iter().filter(|c| c.github.is_some());
        let mut had: Vec<DiffComment> = had.cloned().collect();
        // One left from the diff before, as #685's own then its whole stack's (`ga`): the same thread, folded as it was.
        let shown: Vec<u32> =
            self.viewers.keys().flat_map(|pane| self.viewer_comments(*pane)).map(|comment| comment.id).collect();
        let left = |c: &&DiffComment| {
            let placed = |on: &Remote| each.iter().any(|(at, ..)| at.thread == on.thread);
            self.pane_space(pane) == Some(&c.space) && c.github.as_ref().is_some_and(placed) && !shown.contains(&c.id)
        };
        had.extend(self.diff_comments.iter().filter(left).cloned());
        // One gone while its answer is typed stays until that is kept.
        let typed = self.typed_on().filter(|id| {
            let thread = had.iter().find(|c| c.id == *id).and_then(|c| c.github.as_ref()).map(|on| &on.thread);
            thread.is_some_and(|thread| each.iter().all(|(at, ..)| at.thread != *thread))
        });
        self.diff_comments.retain(|c| typed == Some(c.id) || had.iter().all(|had| had.id != c.id));
        if let Some(c) = self.diff_comments.iter_mut().find(|c| typed == Some(c.id)) {
            c.rows = c.rows.map(|row| row.min(last.saturating_sub(1)));
        }
        let Some(place) = self.comment_place(pane) else { return };
        for (at, of, thread) in each {
            let was = had.iter().find(|c| c.github.as_ref().is_some_and(|g| g.thread == thread.id));
            let id = was.map(|c| c.id).unwrap_or_else(|| {
                self.next_comment += 1;
                self.next_comment
            });
            let said: Vec<String> = thread.said.iter().map(|said| said.words.trim().to_string()).collect();
            self.diff_comments.push(DiffComment {
                id,
                rows: at.rows,
                lines: at.lines,
                said,
                to: Audience::Pr,
                // Settled: a chip, until the user opens it.
                folded: was.map_or(thread.resolved, |c| {
                    let open = c.github.as_ref().is_some_and(|g| !g.resolved);
                    c.folded || (open && thread.resolved)
                }),
                github: Some(Remote {
                    of,
                    off: at.off,
                    resolved: thread.resolved,
                    turns: thread.turns,
                    pending: thread.said.iter().all(|said| said.pending),
                    by: thread.said.into_iter().map(|said| said.by).collect(),
                    thread: thread.id,
                    path: thread.path,
                    more: thread.more,
                }),
                ..place.clone()
            });
        }
        self.redraw_replies();
    }

    /// After every step: threads of a pull request no viewer shows as read are kept no more.
    pub(super) fn settle_pr_threads(&mut self) {
        if self.pr_threads.is_empty() && self.diff_comments.iter().all(|c| c.github.is_none()) {
            return;
        }
        let (viewed, typed) = (self.prs_viewed(), self.typed_on());
        // One of the commit before stays until its next is read: its description is the same.
        self.pr_threads.retain(|read| viewed.iter().any(|of| same(of, &read.of)));
        let stays = |c: &DiffComment| c.github.as_ref().is_none_or(|g| viewed.contains(&g.of));
        self.diff_comments.retain(|c| stays(c) || typed == Some(c.id));
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::model::{Action, Origin};
    use crate::pr_threads::Said;
    use crate::viewer::Read;

    pub(in crate::model) const HEAD: &str = "0123456789012345678901234567890123456789";

    pub(in crate::model) fn prs(head: &str) -> Action {
        let pr = format!(
            r#"[{{"number":7,"title":"t","isDraft":false,"headRefName":"fix","baseRefName":"main","headRefOid":"{head}",
            "headRepositoryOwner":{{"login":"o"}},"headRepository":{{"name":"r"}},"isCrossRepository":false,
            "url":"https://github.com/o/r/pull/7"}}]"#
        );
        let branch = crate::prs::Branch { path: "/r".into(), name: "fix".into(), ..Default::default() };
        Action::SetPrs { repo: "/r".into(), prs: crate::prs::parse(&pr).unwrap(), branches: vec![branch] }
    }

    /// The pull request's diff of `src/a.rs`, 40 rows, read at its head.
    pub(in crate::model) fn viewer() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(prs(HEAD).sent_by(Origin::System));
        m.update(Action::OpenDiff { path: "/r/src/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
        let base = crate::review::Base {
            root: "/r".into(),
            base: "origin/main".into(),
            from: None,
            head: Some(HEAD.into()),
            ..Default::default()
        };
        m.viewers.get_mut(&pane).unwrap().base = Some(base);
        let read = Read::Diff {
            rows: 40,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane, path: "/r/src/a.rs".into(), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane, top: 0, most: 30, page: 10 }.sent_by(Origin::System));
        (m, pane)
    }

    pub(in crate::model) fn thread(id: &str, resolved: bool, words: &[&str]) -> Thread {
        let said = |words: &&str| Said { by: Some("ada".into()), pending: false, words: words.to_string() };
        Thread {
            id: id.into(),
            path: "src/a.rs".into(),
            resolved,
            turns: true,
            lines: None,
            said: words.iter().map(said).collect(),
            more: 0,
            quote: None,
        }
    }

    pub(in crate::model) fn read(m: &mut Model, pane: PaneId, threads: Vec<Thread>) -> Vec<Effect> {
        let of = m.viewer_pr(pane).unwrap();
        m.update(Action::SetPrThreads { of, threads, mine: true, brief: "# t".into() }.sent_by(Origin::System))
    }

    pub(in crate::model) fn placed(m: &mut Model, pane: PaneId, at: &[(&str, [u32; 2])]) {
        let placed = at
            .iter()
            .map(|(id, rows)| Placed { thread: id.to_string(), rows: *rows, lines: None, off: None })
            .collect();
        m.update(Action::PrThreadsPlaced { pane, placed }.sent_by(Origin::System));
    }

    pub(in crate::model) fn keys(m: &mut Model, keys: &str) {
        for key in keys.split(' ') {
            m.update(Action::ViewerKey { key: key.into() });
        }
    }

    #[test]
    fn a_pull_requests_threads_are_drawn_on_its_diff() {
        let (mut m, pane) = viewer();
        assert_eq!(m.prs_viewed().iter().map(|of| (of.number, of.slug.as_str())).collect::<Vec<_>>(), [(7, "o/r")]);
        let effects = read(&mut m, pane, vec![thread("A", false, &["why?", "so"]), thread("B", true, &["done"])]);
        assert!(effects.contains(&Effect::CommentsAnchor { pane }));
        placed(&mut m, pane, &[("A", [2, 4]), ("B", [9, 9]), ("gone", [1, 1])]);
        let drawn = m.drawn_comments(pane);
        assert_eq!(
            drawn.iter().map(|c| (c.rows, c.said.len(), c.folded)).collect::<Vec<_>>(),
            [([2, 4], 2, false), ([9, 9], 1, true)]
        );
        // Read again, one answered and moved, one deleted: the same thread, the user's fold kept.
        let id = drawn[0].id;
        m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Fold });
        read(&mut m, pane, vec![thread("A", false, &["why?", "so", "ok"])]);
        placed(&mut m, pane, &[("A", [3, 5])]);
        let drawn = m.drawn_comments(pane);
        assert_eq!((drawn.len(), drawn[0].id, drawn[0].rows, drawn[0].said.len()), (1, id, [3, 5], 3));
        assert!(drawn[0].folded);
        // Resolved meanwhile: folded; opened by the user then, it stays open.
        m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Focus });
        assert!(!m.drawn_comments(pane)[0].folded);
        for folded in [true, false] {
            read(&mut m, pane, vec![thread("A", true, &["why?"])]);
            placed(&mut m, pane, &[("A", [3, 5])]);
            assert_eq!(m.drawn_comments(pane)[0].folded, folded);
            m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Focus });
        }
    }

    #[test]
    fn each_thread_of_a_line_is_stepped_to() {
        let (mut m, pane) = viewer();
        read(&mut m, pane, vec![thread("A", false, &["a"]), thread("B", false, &["b"]), thread("C", false, &["c"])]);
        placed(&mut m, pane, &[("A", [2, 2]), ("B", [2, 2]), ("C", [5, 5])]);
        let mut on = |keys_: &str| {
            keys(&mut m, keys_);
            m.focused_thread(pane).map(|c| c.said[0].clone()).unwrap_or_default()
        };
        assert_eq!([on("] n"), on("] n"), on("] n"), on("] n")], ["a", "b", "c", "c"]);
        assert_eq!([on("[ n"), on("[ n")], ["b", "a"]);
    }

    #[test]
    fn the_users_own_comment_is_picked_before_a_threads() {
        let (mut m, pane) = viewer();
        m.viewers.get_mut(&pane).unwrap().select = Some([3, 5]);
        keys(&mut m, "c");
        m.update(Action::FieldEdit { edit: Edit::Insert("mine".into()) });
        m.update(Action::MarkSubmit);
        read(&mut m, pane, vec![thread("A", false, &["why?"])]);
        placed(&mut m, pane, &[("A", [4, 4])]);
        keys(&mut m, "escape");
        m.viewers.get_mut(&pane).unwrap().select = Some([4, 4]);
        assert_eq!(m.selected_comment(pane).map(|c| c.said[0].as_str()), Some("mine"));
        keys(&mut m, "d c");
        assert!(m.space_comments().is_empty() && !m.drawn_comments(pane)[0].folded);
    }

    #[test]
    fn a_thread_on_github_is_read_only_with_posting_off() {
        let (mut m, pane) = viewer();
        let features = crate::features::Features::all().with(Feature::PrPost, false);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        read(&mut m, pane, vec![thread("A", false, &["why?"])]);
        placed(&mut m, pane, &[("A", [2, 4])]);
        assert!(m.space_comments().is_empty() && !m.comments_send_takes());
        keys(&mut m, "] n");
        assert_eq!(m.focused_thread(pane).map(|c| c.rows), Some([2, 4]));
        keys(&mut m, "r tab");
        assert!(m.mark_input.is_none());
        assert_eq!(m.drawn_comments(pane)[0].to, Audience::Pr);
        // `x` folds it: it is not the user's to delete, so no Undo either.
        keys(&mut m, "x");
        assert!(m.drawn_comments(pane)[0].folded && m.space_discarded().is_none());
    }

    #[test]
    fn the_user_comments_for_the_agent_on_a_threads_lines() {
        let (mut m, pane) = viewer();
        read(&mut m, pane, vec![thread("A", false, &["why?"])]);
        placed(&mut m, pane, &[("A", [2, 2])]);
        m.viewers.get_mut(&pane).unwrap().select = Some([2, 2]);
        keys(&mut m, "c");
        m.update(Action::FieldEdit { edit: Edit::Insert("mine".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(m.space_comments().iter().map(|c| c.said.clone()).collect::<Vec<_>>(), [vec!["mine".to_string()]]);
        assert_eq!(m.drawn_comments(pane).len(), 2);
        // The bubble there goes to the user's own.
        assert!(m.focused_thread(pane).is_some_and(|c| c.github.is_none()));
    }

    #[test]
    fn another_commit_or_base_has_no_threads() {
        let (mut m, pane) = viewer();
        read(&mut m, pane, vec![thread("A", false, &["why?"])]);
        placed(&mut m, pane, &[("A", [2, 4])]);
        // Pushed to since: the lines are another commit's.
        m.update(prs(&HEAD.replace('0', "f")).sent_by(Origin::System));
        assert!(m.viewer_pr(pane).is_none() && m.diff_comments.is_empty() && m.pr_threads.is_empty());
        m.update(prs(HEAD).sent_by(Origin::System));
        assert!(m.viewer_pr(pane).is_some());
        m.viewers.get_mut(&pane).unwrap().base.as_mut().unwrap().base = "origin/other".into();
        assert!(m.viewer_pr(pane).is_none());
    }
}
