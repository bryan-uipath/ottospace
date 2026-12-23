//! What the user writes for a pull request (`pr_post`): answers to its threads and new comments,
//! kept here until Submit review, which asks, then posts all of them as one review. Posted by the
//! shell (`review_post`). Never an agent's or a client's act. Design: `docs/ai/editor/plan.md`.

use serde::{Serialize, Serializer};

use super::diff_comments::DiffComment;
use super::pr_comments::Of;
use super::spaces::Owner;
use super::threads::Audience;
use super::{Confirm, Effect, Model, PaneId};
use crate::features::Feature;
use crate::pr_threads::Lines;

/// Why a client may not submit the user's review, nor answer its question.
pub const USERS_ALONE: &str = "only the user submits a review";
/// Why a client may not say what was posted.
pub const SHELLS_ALONE: &str = "only ottospace posts a review";

/// Where a comment is on a pull request's diff.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub of: Of,
    /// The file, from the repository's top.
    pub path: String,
    /// None: its rows are not lines of the diff at the pull request's commit.
    pub lines: Option<Lines>,
}

/// The user's answer to a thread, not posted.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub(crate) space: Owner,
    pub of: Of,
    pub path: String,
    /// GitHub's id of the thread.
    pub thread: String,
    pub words: String,
}

/// A new comment as it is posted.
#[derive(Clone, Debug, PartialEq)]
pub struct Fresh {
    pub id: u32,
    pub path: String,
    pub lines: Lines,
    pub words: String,
}

/// One review: everything the user wrote for a pull request in a workspace. In the state: its
/// number and how many comments, never their words.
#[derive(Clone, Debug, PartialEq)]
pub struct Submission {
    pub of: Of,
    pub fresh: Vec<Fresh>,
    pub replies: Vec<Reply>,
}

impl Submission {
    pub fn count(&self) -> usize {
        self.fresh.len() + self.replies.len()
    }

    /// `3 comments`.
    pub fn counted(&self) -> String {
        counted(self.count())
    }
}

impl Serialize for Submission {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde_json::json!({ "number": self.of.number, "comments": self.count() }).serialize(serializer)
    }
}

/// A review of ours GitHub may still hold, unsubmitted, or have taken without saying so: looked at
/// before the next one is posted, so none is posted twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub review: String,
    pub submission: Submission,
}

/// What came of posting a review.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Posted,
    /// The one left before had gone through after all: nothing else was posted.
    Earlier,
    /// Nothing is known to show on GitHub. `left`: the review that may be there.
    Failed {
        why: String,
        left: Option<String>,
    },
}

/// What the user wrote for one pull request, as the tray counts it.
pub struct Drafts<'a> {
    pub of: Of,
    pub fresh: Vec<&'a DiffComment>,
    pub replies: Vec<&'a Reply>,
}

impl Drafts<'_> {
    pub fn count(&self) -> usize {
        self.fresh.len() + self.replies.len()
    }
}

fn counted(n: usize) -> String {
    format!("{n} comment{}", if n == 1 { "" } else { "s" })
}

/// Two commits of one pull request.
pub(super) fn same_pr(a: &Of, b: &Of) -> bool {
    (a.number, &a.slug) == (b.number, &b.slug)
}

impl DiffComment {
    /// The user's own for a pull request, not posted.
    pub fn for_pr(&self) -> bool {
        self.to == Audience::Pr && self.github.is_none()
    }

    /// The user's answer under a pull request's thread, not posted.
    pub fn answered(&self) -> bool {
        self.github.as_ref().is_some_and(|on| self.said.len() > on.by.len())
    }
}

impl Model {
    /// The pull request comments in viewer `pane` may go to: its threads were read there.
    fn viewer_posts(&self, pane: PaneId) -> Option<(Of, bool)> {
        let of = self.viewer_pr(pane).filter(|_| self.features.on(Feature::PrPost))?;
        self.pr_threads.iter().find(|(read, ..)| *read == of).map(|(of, _, mine)| (of.clone(), *mine))
    }

    /// Where a comment on `lines` of viewer `pane`'s diff would be posted.
    pub fn comment_spot(&self, pane: PaneId, lines: Option<Lines>) -> Option<Spot> {
        let (of, _) = self.viewer_posts(pane)?;
        let path = self.file_path(pane)?.strip_prefix(of.root.trim_end_matches('/'))?.strip_prefix('/')?.to_string();
        Some(Spot { of, path, lines })
    }

    /// A new comment in viewer `pane` is the pull request's unless told otherwise: another's.
    pub(super) fn posts_first(&self, pane: PaneId) -> bool {
        self.viewer_posts(pane).is_some_and(|(_, mine)| !mine)
    }

    /// Who may see thread `id` of viewer `pane`, or the new comment typed there: ⇥ goes round them.
    pub fn audiences(&self, pane: PaneId, id: u32) -> Vec<Audience> {
        let on = |spot: &Option<Spot>| spot.as_ref().is_some_and(|spot| spot.lines.is_some());
        let posts = self.viewer_posts(pane).is_some()
            && match self.diff_comments.iter().find(|c| c.id == id) {
                Some(c) => c.github.is_none() && c.said.len() < 2 && on(&c.spot),
                None => self.comment_quote.as_ref().is_some_and(|quote| on(&quote.spot)),
            };
        let all = [Audience::Agent, Audience::Me, Audience::Pr];
        all.into_iter().filter(|to| *to != Audience::Pr || posts).collect()
    }

    /// The pull request a comment typed in viewer `pane` goes to, if that is who sees it.
    pub fn viewer_posts_to(&self, pane: PaneId) -> Option<u32> {
        self.viewer_posts(pane).map(|(of, _)| of.number)
    }

    /// The answer to a thread, in the workspace of `c`, its comment.
    pub(super) fn reply_on(&self, c: &DiffComment) -> Option<&Reply> {
        let on = c.github.as_ref()?;
        self.pr_replies.iter().find(|reply| reply.space == c.space && reply.thread == on.thread)
    }

    /// `c`'s thread answered with `words`, or with none, its answer gone.
    pub(super) fn reply_keep(&mut self, id: u32, words: &str) {
        let Some(c) = self.diff_comments.iter().find(|c| c.id == id) else { return };
        let Some(on) = &c.github else { return };
        let (space, of, thread) = (c.space.clone(), on.of.clone(), on.thread.clone());
        let path = c.path.strip_prefix(of.root.trim_end_matches('/')).unwrap_or(&c.path);
        let path = path.trim_start_matches('/').to_string();
        self.pr_replies.retain(|reply| reply.space != space || reply.thread != thread);
        if !words.is_empty() {
            self.pr_replies.push(Reply { space, of, path, thread, words: words.into() });
        }
        self.redraw_replies();
    }

    /// Each pull request's thread with the user's answer after its own words.
    pub(super) fn redraw_replies(&mut self) {
        for at in 0..self.diff_comments.len() {
            let c = &self.diff_comments[at];
            let Some(on) = &c.github else { continue };
            let (n, words) = (on.by.len(), self.reply_on(c).map(|reply| reply.words.clone()));
            let said = &mut self.diff_comments[at].said;
            said.truncate(n);
            said.extend(words);
        }
    }

    /// It is on its way to GitHub: not the user's to change until that ends.
    pub fn being_posted(&self, c: &DiffComment) -> bool {
        self.posting.as_ref().is_some_and(|going| match &c.github {
            Some(on) => self.reply_on(c).is_some() && going.replies.iter().any(|reply| reply.thread == on.thread),
            None => going.fresh.iter().any(|fresh| fresh.id == c.id),
        })
    }

    /// Thread `c` is the user's to write in now.
    pub fn writes(&self, c: &DiffComment) -> bool {
        (c.github.is_none() || self.features.on(Feature::PrPost)) && !self.being_posted(c)
    }

    /// What the user wrote for a pull request in the workspace on show: the focused viewer's, else
    /// the first there is.
    pub fn review_drafts(&self) -> Option<Drafts<'_>> {
        if !self.features.on(Feature::PrPost) {
            return None;
        }
        let space = self.space();
        let mut fresh: Vec<(&DiffComment, &Of)> = (self.diff_comments.iter())
            .filter(|c| c.space == *space && c.for_pr())
            .filter_map(|c| Some((c, &c.spot.as_ref()?.of)))
            .collect();
        fresh.sort_by(|(a, _), (b, _)| (&a.path, a.rows).cmp(&(&b.path, b.rows)));
        let replies: Vec<&Reply> = self.pr_replies.iter().filter(|reply| reply.space == *space).collect();
        let shown = self.keyboard_viewer().and_then(|pane| self.viewer_pr(pane));
        let of = || fresh.iter().map(|(_, of)| *of).chain(replies.iter().map(|reply| &reply.of));
        let of = of().find(|of| shown.as_ref().is_some_and(|on| same_pr(on, of))).or(of().next())?.clone();
        let fresh = fresh.into_iter().filter(|(_, on)| same_pr(on, &of)).map(|(c, _)| c).collect();
        let replies = replies.into_iter().filter(|reply| same_pr(&reply.of, &of)).collect();
        Some(Drafts { of, fresh, replies })
    }

    /// Those as one review at the pull request's commit now. `Err`: why it cannot be posted; none:
    /// there are none.
    pub fn submission(&self) -> Option<Result<Submission, String>> {
        let drafts = self.review_drafts()?;
        let mut of = drafts.of.clone();
        let open = self.checkout_open_prs(&of.root).unwrap_or_default().iter().find(|pr| pr.number == of.number);
        if let Some(head) = open.and_then(|pr| pr.head_ref_oid.clone()) {
            of.head = head;
        }
        let fresh = drafts.fresh.iter().map(|c| {
            let spot = c.spot.as_ref().filter(|spot| !c.outdated && spot.of.head == of.head);
            let on = spot.and_then(|spot| Some((spot.path.clone(), spot.lines?)));
            let (path, lines) = on.ok_or_else(|| {
                let file = c.shown.rsplit('/').next().unwrap_or(&c.shown);
                format!("A comment on {file} is not on the lines PR #{} has now: open its diff, or close it", of.number)
            })?;
            Ok(Fresh { id: c.id, path, lines, words: c.said.join("\n\n") })
        });
        let fresh = match fresh.collect::<Result<Vec<_>, String>>() {
            Ok(fresh) => fresh,
            Err(why) => return Some(Err(why)),
        };
        Some(Ok(Submission { of, fresh, replies: drafts.replies.into_iter().cloned().collect() }))
    }

    /// Submit review: asked first, with what it would post.
    pub(super) fn review_submit(&mut self, effects: &mut Vec<Effect>) {
        if self.confirm.is_some() || self.posting.is_some() || self.mark_input.is_some() {
            return;
        }
        match self.submission() {
            Some(Ok(submission)) => self.confirm = Some(Confirm { review: Some(submission), ..Confirm::default() }),
            Some(Err(text)) => effects.push(Effect::Notice { text }),
            None => {}
        }
    }

    /// Yes to "Submit review?".
    pub(super) fn review_post(&mut self, submission: Submission, effects: &mut Vec<Effect>) {
        let left = self.review_left.iter().find(|left| same_pr(&left.submission.of, &submission.of)).cloned();
        self.posting = Some(submission.clone());
        effects.push(Effect::ReviewPost { submission, left });
    }

    /// What came of it: what was posted is GitHub's now, its threads read with it (`SetPrThreads`);
    /// what was not stays.
    pub(super) fn review_posted(&mut self, outcome: Outcome, effects: &mut Vec<Effect>) {
        let Some(going) = self.posting.take() else { return };
        let number = going.of.number;
        let was = self.review_left.iter().position(|left| same_pr(&left.submission.of, &going.of));
        let was = was.map(|at| self.review_left.remove(at));
        let posted = match (outcome, was) {
            (Outcome::Failed { why, left }, was) => {
                if let Some(review) = left {
                    let same = was.filter(|was| was.review == review);
                    self.review_left.push(same.unwrap_or(Left { review, submission: going }));
                }
                let text = format!("PR #{number}: {why}. Your comments are kept");
                return effects.push(Effect::Notice { text });
            }
            (Outcome::Earlier, Some(was)) => was.submission,
            (Outcome::Posted | Outcome::Earlier, _) => going,
        };
        // Written again since: still the user's to post.
        let gone = |c: &DiffComment| posted.fresh.iter().any(|f| f.id == c.id && f.words == c.said.join("\n\n"));
        self.diff_comments.retain(|c| !(c.for_pr() && gone(c)));
        self.pr_replies.retain(|reply| {
            !posted
                .replies
                .iter()
                .any(|on| (&on.space, &on.thread, &on.words) == (&reply.space, &reply.thread, &reply.words))
        });
        self.redraw_replies();
        effects.push(Effect::Told { text: format!("{} posted to PR #{number}", posted.counted()) });
    }

    /// The tray's × for a pull request: what was written for it gone, Undo offered.
    pub(super) fn review_discard(&mut self) {
        if self.posting.is_some() {
            return;
        }
        let Some(drafts) = self.review_drafts() else { return };
        let fresh: Vec<DiffComment> = drafts.fresh.into_iter().cloned().collect();
        let replies: Vec<Reply> = drafts.replies.into_iter().cloned().collect();
        let space = self.space().clone();
        self.diff_comments.retain(|c| fresh.iter().all(|gone| gone.id != c.id));
        self.pr_replies.retain(|reply| !replies.contains(reply));
        self.redraw_replies();
        self.comments_stash(space, fresh, replies);
    }

    /// After every step: a gone workspace's answers go with it.
    pub(super) fn settle_pr_replies(&mut self) {
        if !self.pr_replies.is_empty() {
            let spaces = &self.spaces;
            self.pr_replies.retain(|reply| spaces.iter().any(|space| space.of == reply.space));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pr_comments::tests::{HEAD, keys, placed, prs, read, thread, viewer};
    use super::super::threads::ThreadAct;
    use super::*;
    use crate::edit::Edit;
    use crate::model::Mods;
    use crate::model::diff_comments::Anchored;
    use crate::model::{Action, Origin};
    use crate::pr_threads::Side;

    /// The pull request's diff with thread `A` on rows 2 to 4, opened by the user or another.
    fn posts(mine: bool) -> (Model, PaneId) {
        let (mut m, pane) = viewer();
        let of = m.viewer_pr(pane).unwrap();
        let threads = vec![thread("A", false, &["why?"])];
        m.update(Action::SetPrThreads { of, threads, mine }.sent_by(Origin::System));
        placed(&mut m, pane, &[("A", [2, 4])]);
        (m, pane)
    }

    fn on(line: u32) -> Option<Lines> {
        Some([(Side::Right, line); 2])
    }

    /// `words` typed on row `row`, the shell's quote with it.
    fn write(m: &mut Model, pane: PaneId, row: u32, words: &str) {
        m.viewers.get_mut(&pane).unwrap().select = Some([row, row]);
        keys(m, "c");
        let quote = vec![format!("+row {row}")];
        let quote = Action::DiffCommentQuote { pane, rows: [row, row], quote, lines: Some([row, row]), on: on(row) };
        m.update(quote.sent_by(Origin::System));
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
    }

    fn reply(m: &mut Model, words: &str) {
        keys(m, "escape ] n r");
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
        m.update(Action::MarkSubmit);
    }

    fn posted(m: &mut Model, outcome: Outcome) -> Vec<Effect> {
        m.update(Action::ReviewPosted { outcome }.sent_by(Origin::System))
    }

    /// Submit review and its yes.
    fn submit(m: &mut Model) -> (Submission, Option<Left>) {
        m.update(Action::ReviewSubmit);
        assert!(m.confirm.as_ref().is_some_and(|c| c.review.is_some()));
        match m.update(Action::QuitConfirm).as_slice() {
            [Effect::ReviewPost { submission, left }] => (submission.clone(), left.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_comment_on_anothers_pull_request_is_its_and_on_ones_own_the_agents() {
        for (mine, to) in [(true, Audience::Agent), (false, Audience::Pr)] {
            let (mut m, pane) = posts(mine);
            write(&mut m, pane, 9, "hm");
            assert_eq!(m.typed_comment(pane).map(|typed| typed.to), Some(to));
            let id = m.typed_comment(pane).unwrap().id;
            assert_eq!(m.audiences(pane, id), [Audience::Agent, Audience::Me, Audience::Pr]);
            m.update(Action::Thread { pane, thread: id, act: ThreadAct::To(Audience::Pr) });
            m.update(Action::MarkSubmit);
            // Never the agent's to be sent; the tray offers the review.
            assert!(m.space_comments().is_empty() && m.comment_foot_shows(pane) == m.focused_thread(pane).is_some());
            assert_eq!(m.review_drafts().map(|d| (d.of.number, d.count())), Some((7, 1)));
            // ⇥ goes on to the agent.
            keys(&mut m, "tab");
            assert!(m.review_drafts().is_none() && m.space_comments().len() == 1);
        }
    }

    #[test]
    fn rows_that_are_no_lines_of_the_pull_request_never_go_there() {
        let (mut m, pane) = posts(false);
        m.viewers.get_mut(&pane).unwrap().select = Some([9, 9]);
        keys(&mut m, "c");
        let quote = Action::DiffCommentQuote { pane, rows: [9, 9], quote: vec!["@@".into()], lines: None, on: None };
        m.update(quote.sent_by(Origin::System));
        let typed = m.typed_comment(pane).unwrap();
        assert_eq!((typed.to, m.audiences(pane, typed.id).len()), (Audience::Agent, 2));
    }

    #[test]
    fn a_threads_answer_is_kept_through_reads_and_written_again() {
        let (mut m, pane) = posts(true);
        reply(&mut m, "because");
        let said = |m: &Model| m.drawn_comments(pane)[0].said.clone();
        assert_eq!(said(&m), ["why?", "because"]);
        // Read again with another's answer: the user's stays last. Its viewer shut, it is kept.
        read(&mut m, pane, vec![thread("A", false, &["why?", "well"])]);
        placed(&mut m, pane, &[("A", [2, 4])]);
        assert_eq!(said(&m), ["why?", "well", "because"]);
        reply(&mut m, "it must");
        assert_eq!(said(&m), ["why?", "well", "it must"]);
        // `x` takes the answer back, and Undo brings it; then it folds.
        keys(&mut m, "x");
        assert_eq!((said(&m).len(), m.space_discarded().map(|gone| gone.count)), (2, Some(1)));
        m.update(Action::DiffCommentsUndo);
        assert_eq!(said(&m), ["why?", "well", "it must"]);
        assert_eq!(m.unsent().len(), 1, "quitting says it");
    }

    #[test]
    fn a_review_is_asked_then_posted_whole() {
        let (mut m, pane) = posts(false);
        reply(&mut m, "because");
        write(&mut m, pane, 9, "rename it");
        m.update(Action::MarkSubmit);
        assert!(m.update(Action::ReviewSubmit.sent_by(Origin::Socket)).is_empty() && m.confirm.is_none());
        m.update(Action::ReviewSubmit);
        let confirm = m.confirm.clone().unwrap();
        assert_eq!((confirm.title().as_str(), confirm.quits()), ("Submit review to PR #7?", false));
        assert!(confirm.deliberate() && !confirm.destroys());
        // Its words are in no state; a client answers nothing.
        assert!(!serde_json::to_string(&m).unwrap().contains("rename it"));
        m.update(Action::QuitConfirm.sent_by(Origin::Socket));
        assert!(m.confirm.is_some() && Confirm::answer_delete("enter", Mods::default(), Origin::User).is_none());
        m.update(Action::QuitCancel);
        let (going, left) = submit(&mut m);
        assert_eq!((going.of.head.as_str(), going.count(), left), (HEAD, 2, None));
        assert_eq!((going.fresh[0].path.as_str(), Some(going.fresh[0].lines)), ("src/a.rs", on(9)));
        // On its way: no second one, and nothing of it changes.
        keys(&mut m, "x");
        m.update(Action::ReviewSubmit);
        m.update(Action::ReviewDiscard);
        assert!(m.confirm.is_none() && m.review_drafts().is_some_and(|d| d.count() == 2));
        let effects = posted(&mut m, Outcome::Posted);
        assert_eq!(effects, [Effect::Told { text: "2 comments posted to PR #7".into() }]);
        assert!(m.review_drafts().is_none() && m.posting.is_none());
        assert_eq!(m.drawn_comments(pane).iter().map(|c| c.said.len()).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_failed_review_keeps_all_and_one_that_went_through_is_not_posted_twice() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        let (first, _) = submit(&mut m);
        let failed = || Outcome::Failed { why: "GitHub did not answer".into(), left: Some("R1".into()) };
        assert!(matches!(&posted(&mut m, failed())[..], [Effect::Notice { text }] if text.contains("kept")));
        // Another written since: the next try carries what was left, still the first's.
        write(&mut m, pane, 12, "two");
        m.update(Action::MarkSubmit);
        for _ in 0..2 {
            let (_, left) = submit(&mut m);
            assert_eq!(left, Some(Left { review: "R1".into(), submission: first.clone() }));
            posted(&mut m, failed());
        }
        submit(&mut m);
        posted(&mut m, Outcome::Earlier);
        let words: Vec<_> = m.review_drafts().unwrap().fresh.iter().map(|c| c.said[0].clone()).collect();
        assert_eq!(words, ["two"]);
        assert_eq!(submit(&mut m).1, None);
    }

    #[test]
    fn a_comment_not_on_the_pull_requests_commit_is_not_posted() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        // Pushed to since.
        let head = HEAD.replace('0', "f");
        m.update(prs(&head).sent_by(Origin::System));
        assert!(matches!(m.submission(), Some(Err(why)) if why.contains("a.rs is not on the lines PR #7 has now")));
        m.update(Action::ReviewSubmit);
        assert!(m.confirm.is_none());
        // Its diff read at the new commit: found again there, and posted on it.
        m.viewers.get_mut(&pane).unwrap().base.as_mut().unwrap().head = Some(head.clone());
        read(&mut m, pane, Vec::new());
        let id = m.viewer_comments(pane)[0].id;
        let moved = vec![Anchored { id, rows: Some([11, 11]), lines: Some([11, 11]), on: on(11) }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        let (going, _) = submit(&mut m);
        assert_eq!((going.of.head, Some(going.fresh[0].lines)), (head, on(11)));
    }

    #[test]
    fn a_question_that_no_longer_says_what_it_posts_goes() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        m.update(Action::ReviewSubmit);
        m.update(prs(&HEAD.replace('0', "f")).sent_by(Origin::System));
        assert!(m.confirm.is_none());
        m.update(Action::ReviewDiscard);
        assert!(m.review_drafts().is_none());
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.review_drafts().map(|d| d.count()), Some(1));
    }
}
