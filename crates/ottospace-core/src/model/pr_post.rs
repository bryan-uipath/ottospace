//! What the user writes for a pull request (`pr_post`): answers to its threads and new comments,
//! kept here until Submit review, which asks, then posts one review for each pull request. Posted by the
//! shell (`review_post`). Never an agent's or a client's act. Design: `docs/ai/editor/plan.md`.

use serde::{Serialize, Serializer};

use super::diff_comments::DiffComment;
use super::pr_comments::Of;
use super::spaces::Owner;
use super::threads::{Audience, ThreadAct};
use super::{Confirm, Effect, Model, PaneId};
use crate::features::Feature;
use crate::pr_threads::Lines;

/// Why a client may not submit the user's review, nor answer its question.
pub const USERS_ALONE: &str = "only the user submits a review";
/// Why a client may not say what was posted.
pub const SHELLS_ALONE: &str = "only Taloplex posts a review";

/// Where a comment is on a pull request's diff.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Spot {
    pub of: Of,
    /// The file, from the repository's top.
    pub path: String,
    /// At `of.head`. None: its rows are no lines of the diff there.
    pub lines: Option<Lines>,
    /// The text of the last of them, where it may not be the comment's last row: written on a whole stack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A comment's rows as GitHub has them.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    /// In the one pull request the diff is.
    Pr(Lines),
    /// In each of a whole stack that shows them, the one they are for first (`layers::places`).
    Stack(Vec<crate::layers::Place>),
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

impl Reply {
    /// One in no workspace yet.
    pub fn new(of: Of, path: &str, thread: &str, words: &str) -> Self {
        Self { space: Owner::Home, of, path: path.into(), thread: thread.into(), words: words.into() }
    }
}

/// A new comment as it is posted.
#[derive(Clone, Debug, PartialEq)]
pub struct Fresh {
    pub id: u32,
    pub path: String,
    pub lines: Lines,
    /// The text of its last line: what GitHub must have there too.
    pub text: String,
    pub words: String,
}

/// One review: everything the user wrote for a pull request in a workspace. In the state: its
/// number and how many comments, never their words.
#[derive(Clone, Debug, PartialEq)]
pub struct Submission {
    /// The workspace it was written in.
    pub space: Owner,
    pub of: Of,
    pub fresh: Vec<Fresh>,
    pub replies: Vec<Reply>,
    /// The file of each that cannot be posted, and stays the user's.
    pub stays: Vec<String>,
}

impl Submission {
    /// One in no workspace yet.
    pub fn new(of: Of, fresh: Vec<Fresh>, replies: Vec<Reply>) -> Self {
        Self { space: Owner::Home, of, fresh, replies, stays: Vec::new() }
    }

    pub fn count(&self) -> usize {
        self.fresh.len() + self.replies.len()
    }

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
    /// On GitHub, and no more than it: of this one, or of the one left before, which had gone
    /// through after all.
    Posted(Submission),
    /// Nothing is known to show on GitHub. `left`: the review that may be there.
    Failed { why: String, left: Option<String> },
}

/// What the user wrote for one pull request, as the tray counts it.
pub struct Drafts<'a> {
    space: &'a Owner,
    pub of: Of,
    pub fresh: Vec<&'a DiffComment>,
    pub replies: Vec<&'a Reply>,
}

impl Drafts<'_> {
    pub fn count(&self) -> usize {
        self.fresh.len() + self.replies.len()
    }
}

/// `3 comments`.
pub fn counted(n: usize) -> String {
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
    /// `pr_post`, which needs the threads.
    fn posts(&self) -> bool {
        self.features.on(Feature::PrPost) && self.features.on(Feature::PrThreads)
    }

    /// The pull requests comments in viewer `pane` may go to, as last read: its own, or a whole stack's.
    fn posts_to(&self, pane: PaneId) -> Vec<&super::pr_comments::Read> {
        let all = self.viewer_prs(pane).into_iter();
        all.filter(|_| self.posts()).filter_map(|of| self.pr_threads.iter().find(|read| read.of == of)).collect()
    }

    /// Where a comment on viewer `pane`'s rows, on GitHub `on`, could be posted: the one it is for first.
    pub fn comment_spots(&self, pane: PaneId, on: Option<&On>) -> Vec<Spot> {
        if let Some(On::Stack(places)) = on {
            let to = self.posts_to(pane);
            // Its own not read yet: none, never another in its place.
            if !places.first().is_some_and(|own| to.iter().any(|read| read.of.number == own.number)) {
                return Vec::new();
            }
            let spot = |place: &crate::layers::Place| {
                let of = to.iter().find(|read| read.of.number == place.number)?.of.clone();
                let text = Some(place.text.chars().take(super::diff_comments::MAX_COMMENT - 1).collect());
                Some(Spot { of, path: place.path.clone(), lines: Some(place.lines), text })
            };
            return places.iter().filter_map(spot).collect();
        }
        let lines = on.and_then(|on| if let On::Pr(lines) = on { Some(*lines) } else { None });
        let spot = || {
            let of = self.viewer_pr(pane).and(self.posts_to(pane).first())?.of.clone();
            let path = of.within(&self.file_path(pane)?)?.to_string();
            Some(Spot { of, path, lines, text: None })
        };
        spot().into_iter().collect()
    }

    /// A new comment in viewer `pane` is `of`'s unless told otherwise: another's pull request, and not
    /// a review list's page, where the agent is asked first.
    pub(super) fn posts_first(&self, pane: PaneId, of: &Of) -> bool {
        self.posts_to(pane).iter().any(|read| read.of == *of && !read.mine)
            && self.viewers.get(&pane).is_none_or(|view| view.record.is_none())
    }

    /// A comment at `spot` may be posted from viewer `pane`.
    pub(super) fn posts_on(&self, pane: PaneId, spot: &Spot) -> bool {
        spot.lines.is_some() && self.posts_to(pane).iter().any(|read| same_pr(&read.of, &spot.of))
    }

    /// Where thread `id` of viewer `pane` could be posted, or what is typed there: written again on other rows, theirs.
    pub(super) fn spots_of(&self, pane: PaneId, id: u32) -> &[Spot] {
        let quote = self.comment_quote.as_ref().filter(|quote| quote.pane == pane);
        let quoted = quote.map_or(&[][..], |quote| &quote.spots);
        let moves = |c: &DiffComment| self.typed_on() == Some(id) && quote.is_some_and(|quote| c.moves_to(quote.rows));
        match self.diff_comments.iter().find(|c| c.id == id) {
            Some(c) if !moves(c) => &c.spots,
            _ => quoted,
        }
    }

    /// Who may see thread `id` of viewer `pane`, or the new comment typed there: ⇥ goes round them.
    pub fn audiences(&self, pane: PaneId, id: u32) -> Vec<Audience> {
        let c = self.diff_comments.iter().find(|c| c.id == id);
        let posts = c.is_none_or(|c| c.github.is_none() && c.said.len() < 2)
            && self.spots_of(pane, id).iter().any(|spot| self.posts_on(pane, spot));
        let all = [Audience::Agent, Audience::Me, Audience::Pr];
        all.into_iter().filter(|to| *to != Audience::Pr || posts).collect()
    }

    /// Each who may see it, in the order ⇥ goes round them: a pull request by its number, the one its lines are
    /// for first.
    pub fn seen_by(&self, pane: PaneId, id: u32) -> Vec<ThreadAct> {
        let spots = self.spots_of(pane, id).iter();
        let prs = || spots.clone().filter(|spot| self.posts_on(pane, spot)).map(|spot| ThreadAct::Pr(spot.of.number));
        let each = |to: Audience| match to {
            Audience::Pr => prs().collect(),
            to => vec![ThreadAct::To(to)],
        };
        self.audiences(pane, id).into_iter().flat_map(each).collect()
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
        let path = of.within(&c.path).unwrap_or(&c.path).to_string();
        self.pr_replies.retain(|reply| reply.space != space || reply.thread != thread);
        if !words.is_empty() {
            self.pr_replies.push(Reply { space, ..Reply::new(of, &path, &thread, words) });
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
        self.posting.iter().any(|going| match &c.github {
            Some(on) => self.reply_on(c).is_some() && going.replies.iter().any(|reply| reply.thread == on.thread),
            None => going.fresh.iter().any(|fresh| fresh.id == c.id),
        })
    }

    /// Thread `c` is the user's to write in now.
    pub fn writes(&self, c: &DiffComment) -> bool {
        (c.github.is_none() || self.posts()) && !self.being_posted(c)
    }

    /// Its thread on GitHub is on its way to resolved, or reopened.
    pub fn resolving(&self, c: &DiffComment) -> bool {
        c.github.as_ref().is_some_and(|on| self.resolving.contains(&on.thread))
    }

    /// The user may resolve or reopen `c`'s thread now.
    pub fn resolves(&self, c: &DiffComment) -> bool {
        self.posts()
            && c.github.as_ref().is_some_and(|on| on.turns && !on.pending)
            && self.writes(c)
            && !self.resolving(c)
    }

    /// `R`: the thread of comment `at` resolved on GitHub, or reopened. Nothing changes here until it says so.
    pub(super) fn thread_resolve(&mut self, at: usize, effects: &mut Vec<Effect>) {
        let c = &self.diff_comments[at];
        let Some(on) = c.github.as_ref().filter(|_| self.resolves(c)) else { return };
        let (of, thread, resolved) = (on.of.clone(), on.thread.clone(), !on.resolved);
        self.resolving.push(thread.clone());
        effects.push(Effect::ThreadResolve { of, thread, resolved });
    }

    /// What came of it.
    pub(super) fn thread_resolved(
        &mut self,
        of: Of,
        thread: String,
        resolved: bool,
        turns: Result<bool, String>,
        effects: &mut Vec<Effect>,
    ) {
        let asked = self.resolving.len();
        self.resolving.retain(|on| *on != thread);
        if self.resolving.len() == asked {
            return;
        }
        let turns = match turns {
            Ok(turns) => turns,
            Err(why) => {
                let what = if resolved { "resolved" } else { "reopened" };
                let text = format!("PR #{}'s thread was not {what}: {why}", of.number);
                return effects.push(Effect::Notice { text });
            }
        };
        // As the next read will say, which may fail.
        let read = self.pr_threads.iter_mut().flat_map(|read| &mut read.threads).filter(|t| t.id == thread);
        read.for_each(|t| (t.resolved, t.turns) = (resolved, turns));
        // In focus it stays open, so `R` takes it back.
        let focused: Vec<u32> = self.viewers.values().filter_map(|view| Some(view.thread?.0)).collect();
        for c in &mut self.diff_comments {
            if let Some(on) = c.github.as_mut().filter(|on| on.thread == thread) {
                (on.resolved, on.turns) = (resolved, turns);
                c.folded = resolved && (c.folded || !focused.contains(&c.id));
            }
        }
    }

    /// `review_drafts_in` the viewer with the keyboard.
    pub fn review_drafts(&self) -> Vec<Drafts<'_>> {
        self.review_drafts_in(self.keyboard_viewer())
    }

    /// What the user wrote for the pull request of viewer `on` in the workspace on show, else for the first there is;
    /// for each of the whole stack shown there, the bottom one first.
    pub fn review_drafts_in(&self, on: Option<PaneId>) -> Vec<Drafts<'_>> {
        if !self.posts() {
            return Vec::new();
        }
        let space = self.comments_space();
        let (fresh, replies) = self.drafts_of(space, |_| true);
        let spots = fresh.iter().filter_map(|c| Some(&c.spot.as_ref()?.of));
        let all: Vec<&Of> = spots.chain(replies.iter().map(|reply| &reply.of)).collect();
        let its = |of: &Of| all.iter().copied().find(|on| same_pr(on, of));
        // By its repository too: a folder may have been another's.
        let layer = |root: &str, number: u32| {
            let pr = self.checkout_open_prs(root)?.iter().find(|pr| pr.number == number)?;
            its(&Of::new(root, pr)?)
        };
        let base = on.and_then(|pane| self.viewers.get(&pane)?.base.as_ref());
        let stack =
            base.iter().flat_map(|base| base.layers.iter().filter_map(|(number, _)| layer(&base.root, *number)));
        let mut prs: Vec<&Of> = stack.collect();
        if prs.is_empty() {
            let shown = on.and_then(|pane| self.viewer_pr(pane));
            prs.extend(shown.and_then(|of| its(&of)).or(all.first().copied()));
        }
        prs.into_iter().map(|of| self.drafts_for(space, of)).collect()
    }

    /// The drafts in `space` for each pull request that `its` takes, those on lines in their order.
    fn drafts_of(&self, space: &Owner, its: impl Fn(&Of) -> bool) -> (Vec<&DiffComment>, Vec<&Reply>) {
        let on =
            |c: &&DiffComment| c.space == *space && c.for_pr() && c.spot.as_ref().is_some_and(|spot| its(&spot.of));
        let mut fresh: Vec<&DiffComment> = self.diff_comments.iter().filter(on).collect();
        fresh.sort_by(|a, b| (&a.path, a.rows).cmp(&(&b.path, b.rows)));
        (fresh, self.pr_replies.iter().filter(|reply| reply.space == *space && its(&reply.of)).collect())
    }

    fn drafts_for<'a>(&'a self, space: &'a Owner, of: &Of) -> Drafts<'a> {
        let (fresh, replies) = self.drafts_of(space, |on| same_pr(on, of));
        Drafts { space, of: of.clone(), fresh, replies }
    }

    /// Those as one review of each pull request. `Err`: nothing of any can go, and why.
    pub(super) fn submissions(&self) -> Result<Vec<Submission>, String> {
        let (all, why): (Vec<_>, Vec<_>) = self.review_drafts().into_iter().map(|on| self.submission(on)).unzip();
        match why.into_iter().flatten().next() {
            Some(why) if all.iter().all(|one| one.count() == 0) => Err(why),
            _ => Ok(all),
        }
    }

    /// `asked` is still all the user wrote for its pull request, wherever the keyboard is now.
    pub(super) fn review_stands(&self, asked: &Submission) -> bool {
        self.posts() && self.submission(self.drafts_for(&asked.space, &asked.of)).0 == *asked
    }

    /// `drafts` as a review at the pull request's commit now, less any that cannot go: they stay, and why.
    fn submission(&self, drafts: Drafts) -> (Submission, Option<String>) {
        let mut of = drafts.of.clone();
        let open = self.checkout_open_prs(&of.root).unwrap_or_default().iter().find(|pr| pr.number == of.number);
        if let Some(head) = open.and_then(|pr| pr.head_ref_oid.clone()) {
            of.head = head;
        }
        let file = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
        let (mut stays, mut why) = (Vec::new(), None);
        let mut fresh = Vec::new();
        for c in drafts.fresh {
            // One gone from the whole stack's diff is still on its own pull request's lines.
            let stands = !c.outdated || c.on_stack();
            let spot = c.spot.as_ref().filter(|spot| stands && spot.of.head == of.head);
            if let Some((spot, lines)) = spot.and_then(|spot| Some((spot, spot.lines?))) {
                let quoted = || c.quote.last().map(|row| row.chars().skip(1).collect());
                let text = spot.text.clone().or_else(quoted).unwrap_or_default();
                fresh.push(Fresh { id: c.id, path: spot.path.clone(), lines, text, words: c.said.join("\n\n") });
                continue;
            }
            stays.push(file(&c.shown));
            why.get_or_insert_with(|| {
                let (file, number) = (file(&c.shown), of.number);
                format!("A comment on {file} is not on the lines PR #{number} has now: open its diff, or close it")
            });
        }
        // Those of its threads read last; none: not known. A cut read (`MAX_THREADS`) misses some.
        let read = self.pr_threads.iter().find(|read| same_pr(&read.of, &of)).map(|read| &read.threads);
        let read = read.filter(|threads| threads.len() < crate::pr_threads::MAX_THREADS);
        let there = |reply: &&Reply| read.is_none_or(|threads| threads.iter().any(|t| t.id == reply.thread));
        let (replies, gone): (Vec<&Reply>, Vec<&Reply>) = drafts.replies.into_iter().partition(there);
        for reply in gone {
            stays.push(file(&reply.path));
            why.get_or_insert_with(|| {
                format!("Your reply on {} is to a thread PR #{} no longer has", file(&reply.path), of.number)
            });
        }
        (
            Submission {
                space: drafts.space.clone(),
                of,
                fresh,
                replies: replies.into_iter().cloned().collect(),
                stays,
            },
            why,
        )
    }

    /// Submit review: asked first, with what it would post.
    pub(super) fn review_submit(&mut self, effects: &mut Vec<Effect>) {
        if self.confirm.is_some() || !self.posting.is_empty() || self.mark_input.is_some() {
            return;
        }
        match self.submissions() {
            // Empty, it would ask to quit.
            Ok(review) if review.is_empty() => {}
            Ok(review) => self.confirm = Some(Confirm { review, ..Confirm::default() }),
            Err(text) => effects.push(Effect::Notice { text }),
        }
    }

    /// Yes to "Submit review?": one after another.
    pub(super) fn review_post(&mut self, reviews: Vec<Submission>, effects: &mut Vec<Effect>) {
        self.posting = reviews.into_iter().filter(|one| one.count() > 0).collect();
        self.post_next(effects);
    }

    /// The next review on its way; after the last, what went is told once, and what did not.
    fn post_next(&mut self, effects: &mut Vec<Effect>) {
        if let Some(submission) = self.posting.first().cloned() {
            let left = self.review_left.iter().find(|left| same_pr(&left.submission.of, &submission.of)).cloned();
            return effects.push(Effect::ReviewPost { submission, left });
        }
        let (mut n, mut went, mut failed) = (0, Vec::new(), Vec::new());
        for (number, came) in std::mem::take(&mut self.posted) {
            match came {
                Ok(count) => (n, _) = (n + count, went.push(format!("#{number}"))),
                Err(why) => failed.push(format!("PR #{number}: {why}")),
            }
        }
        if !went.is_empty() {
            effects.push(Effect::Told { text: format!("{} posted to PR {}", counted(n), went.join(", ")) });
        }
        if !failed.is_empty() {
            effects.push(Effect::Failed { text: format!("{}. Your comments are kept", failed.join(" · ")) });
        }
    }

    /// What came of it: what was posted is GitHub's now, its threads read with it (`SetPrThreads`);
    /// what was not stays.
    pub(super) fn review_posted(&mut self, outcome: Outcome, effects: &mut Vec<Effect>) {
        if self.posting.is_empty() {
            return;
        }
        let going = self.posting.remove(0);
        let number = going.of.number;
        let was = self.review_left.iter().position(|left| same_pr(&left.submission.of, &going.of));
        let was = was.map(|at| self.review_left.remove(at));
        let posted = match (outcome, was) {
            (Outcome::Failed { why, left }, was) => {
                if let Some(review) = left {
                    let same = was.filter(|was| was.review == review);
                    self.review_left.push(same.unwrap_or(Left { review, submission: going }));
                }
                self.posted.push((number, Err(why)));
                return self.post_next(effects);
            }
            (Outcome::Posted(posted), _) => posted,
        };
        // Written again since: still the user's to post.
        // Or another's now.
        let its = |c: &DiffComment| c.spot.as_ref().is_none_or(|spot| same_pr(&spot.of, &posted.of));
        let same = |c: &DiffComment| posted.fresh.iter().any(|f| f.id == c.id && f.words == c.said.join("\n\n"));
        let gone = |c: &DiffComment| its(c) && same(c);
        self.diff_comments.retain(|c| !(c.for_pr() && gone(c)));
        self.pr_replies.retain(|reply| {
            !posted
                .replies
                .iter()
                .any(|on| (&on.space, &on.thread, &on.words) == (&reply.space, &reply.thread, &reply.words))
        });
        self.redraw_replies();
        self.posted.push((number, Ok(posted.count())));
        self.post_next(effects);
    }

    /// The tray's Discard: what was written for each pull request it shows gone, Undo offered.
    pub(super) fn review_discard(&mut self) {
        let drafts = self.review_drafts();
        if !self.posting.is_empty() || drafts.is_empty() {
            return;
        }
        let fresh: Vec<DiffComment> = drafts.iter().flat_map(|on| &on.fresh).map(|c| (*c).clone()).collect();
        let replies: Vec<Reply> = drafts.iter().flat_map(|on| &on.replies).map(|on| (*on).clone()).collect();
        let space = self.comments_space().clone();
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
        m.update(Action::SetPrThreads { of, threads, mine, brief: String::new() }.sent_by(Origin::System));
        placed(&mut m, pane, &[("A", [2, 4])]);
        (m, pane)
    }

    fn on(line: u32) -> Option<On> {
        Some(On::Pr([(Side::Right, line); 2]))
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
        assert!(m.confirm.as_ref().is_some_and(|c| !c.review.is_empty()));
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
            assert_eq!(m.review_drafts().first().map(|d| (d.of.number, d.count())), Some((7, 1)));
            // ⇥ goes on to the agent.
            keys(&mut m, "tab");
            assert!(m.review_drafts().is_empty() && m.space_comments().len() == 1);
        }
    }

    /// `]n` from a file's uncommitted change to one for the pull request on another: its whole change.
    #[test]
    fn a_step_to_one_for_the_pull_request_opens_its_change() {
        let (mut m, pane) = posts(true);
        write(&mut m, pane, 9, "hm");
        let id = m.typed_comment(pane).unwrap().id;
        m.update(Action::Thread { pane, thread: id, act: ThreadAct::To(Audience::Pr) });
        m.update(Action::MarkSubmit);
        let c = m.diff_comments.iter_mut().find(|c| c.id == id).unwrap();
        (c.path, c.shown, c.base) = ("/r/src/b.rs".into(), "src/b.rs".into(), Some("origin/main".into()));
        m.viewers.get_mut(&pane).unwrap().base = None;
        keys(&mut m, "escape G ] n");
        let on = m.focused.unwrap();
        assert_eq!(m.file_path(on).as_deref(), Some("/r/src/b.rs"));
        assert_eq!(m.viewer(on).unwrap().base.as_ref().map(|base| base.base.as_str()), Some("origin/main"));
    }

    /// `gp`: the agent's answer, or a note, in a new comment for the pull request; what it came from stays.
    #[test]
    fn an_answer_or_a_note_is_written_up_for_the_pull_request() {
        for to in [Audience::Agent, Audience::Me] {
            let (mut m, pane) = posts(true);
            write(&mut m, pane, 9, "why");
            let id = m.typed_comment(pane).unwrap().id;
            m.update(Action::Thread { pane, thread: id, act: ThreadAct::To(to) });
            m.update(Action::MarkSubmit);
            if to == Audience::Agent {
                keys(&mut m, "g");
                assert!(!m.viewer_takes("p"), "not answered: nothing to write up");
                keys(&mut m, "escape");
                m.thread_focus(pane, id);
                let c = m.diff_comments.iter_mut().find(|c| c.id == id).unwrap();
                (c.said, c.sent, c.agents) = (vec!["why".into(), "it leaks".into()], 2, vec![1]);
            }
            m.update(Action::ViewerKey { key: "g".into() });
            assert!(m.viewer_takes("p"));
            m.update(Action::ViewerKey { key: "p".into() }.sent_by(Origin::Socket));
            assert!(m.mark_input.is_none(), "the user's alone");
            let asked = m.update(Action::ViewerKey { key: "p".into() });
            assert!(asked.contains(&Effect::CommentQuote { pane, rows: [9, 9] }), "{asked:?}");
            let quote = vec!["+row 9".to_string()];
            let quote = Action::DiffCommentQuote { pane, rows: [9, 9], quote, lines: Some([9, 9]), on: on(9) };
            m.update(quote.sent_by(Origin::System));
            assert_eq!(m.typed_comment(pane).map(|typed| (typed.to, typed.adds)), Some((Audience::Pr, true)));
            m.update(Action::MarkSubmit);
            let said = if to == Audience::Agent { "it leaks" } else { "why" };
            let drafts = m.review_drafts().remove(0);
            assert_eq!(drafts.fresh.iter().map(|c| c.said.clone()).collect::<Vec<_>>(), [[said]]);
            assert_eq!(m.diff_comments.iter().find(|c| c.id == id).map(|c| c.to), Some(to), "it stays");
            // In focus, on the note's rows: `dc` takes it, not the note.
            keys(&mut m, "d c");
            assert!(m.review_drafts().is_empty() && m.diff_comments.iter().any(|c| c.id == id));
        }
    }

    /// Rows the shell cannot quote whole (what an edited moved line was): a note, never a draft lost.
    #[test]
    fn a_note_whose_rows_are_not_all_the_pull_requests_is_not_written_up_for_it() {
        let (mut m, pane) = posts(true);
        write(&mut m, pane, 9, "why");
        let id = m.typed_comment(pane).unwrap().id;
        m.update(Action::Thread { pane, thread: id, act: ThreadAct::To(Audience::Me) });
        m.update(Action::MarkSubmit);
        keys(&mut m, "g p");
        let none = Action::DiffCommentQuote { pane, rows: [9, 9], quote: vec![], lines: None, on: on(9) };
        m.update(none.sent_by(Origin::System));
        assert_eq!(m.typed_comment(pane).map(|typed| typed.to), Some(Audience::Me));
        // One too long for a comment is said, never cut.
        keys(&mut m, "escape");
        m.diff_comments.iter_mut().find(|c| c.id == id).unwrap().said = vec!["a".repeat(3000), "b".repeat(1001)];
        m.thread_focus(pane, id);
        keys(&mut m, "g");
        let said = m.update(Action::ViewerKey { key: "p".into() });
        assert_eq!(said, [Effect::Notice { text: crate::model::threads::TOO_LONG.into() }]);
        assert!(m.mark_input.is_none());
    }

    /// Another's pull request read page by page: its comments ask the agent first.
    #[test]
    fn a_reviews_comment_asks_the_agent_first() {
        let (mut m, pane) = posts(false);
        let repo =
            crate::repos::Repo { name: "r".into(), path: "/r".into(), branch: Some("fix".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m.update(Action::ReviewOpen { root: Some("/r".into()) });
        let list = m.focused.filter(|id| m.review(*id).is_some()).unwrap();
        m.update(Action::Focus { pane });
        // Opened from Changes beside the list: no page of it.
        for (record, to) in [(None, Audience::Pr), (Some("a".to_string()), Audience::Agent)] {
            let view = m.viewers.get_mut(&pane).unwrap();
            (view.opener, view.record) = (Some(list), record);
            write(&mut m, pane, 9, "hm");
            let typed = m.typed_comment(pane).unwrap();
            assert_eq!((typed.to, m.audiences(pane, typed.id).len()), (to, 3));
            keys(&mut m, "escape");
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
        assert_eq!(
            (going.fresh[0].path.as_str(), Some(going.fresh[0].lines)),
            ("src/a.rs", Some([(Side::Right, 9); 2]))
        );
        // On its way: no second one, and nothing of it changes.
        keys(&mut m, "x");
        m.update(Action::ReviewSubmit);
        m.update(Action::ReviewDiscard);
        assert!(m.confirm.is_none() && m.review_drafts().first().is_some_and(|d| d.count() == 2));
        let effects = posted(&mut m, Outcome::Posted(going));
        assert_eq!(effects, [Effect::Told { text: "2 comments posted to PR #7".into() }]);
        assert!(m.review_drafts().is_empty() && m.posting.is_empty());
        assert_eq!(m.drawn_comments(pane).iter().map(|c| c.said.len()).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_failed_review_keeps_all_and_one_that_went_through_is_not_posted_twice() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        let (first, _) = submit(&mut m);
        let failed = || Outcome::Failed { why: "GitHub did not answer".into(), left: Some("R1".into()) };
        assert!(matches!(&posted(&mut m, failed())[..], [Effect::Failed { text }] if text.contains("kept")));
        // Another written since: the next try carries what was left, still the first's.
        write(&mut m, pane, 12, "two");
        m.update(Action::MarkSubmit);
        for _ in 0..2 {
            let (_, left) = submit(&mut m);
            assert_eq!(left, Some(Left { review: "R1".into(), submission: first.clone() }));
            posted(&mut m, failed());
        }
        submit(&mut m);
        posted(&mut m, Outcome::Posted(first));
        let words: Vec<_> = m.review_drafts().remove(0).fresh.iter().map(|c| c.said[0].clone()).collect();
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
        assert!(matches!(m.submissions(), Err(why) if why.contains("a.rs is not on the lines PR #7 has now")));
        m.update(Action::ReviewSubmit);
        assert!(m.confirm.is_none());
        // Its diff read at the new commit: found again there, and posted on it.
        m.viewers.get_mut(&pane).unwrap().base.as_mut().unwrap().head = Some(head.clone());
        read(&mut m, pane, Vec::new());
        let id = m.viewer_comments(pane)[0].id;
        let moved = vec![Anchored { id, rows: Some([11, 11]), lines: Some([11, 11]), on: on(11), quote: vec![] }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        let (going, _) = submit(&mut m);
        assert_eq!((going.of.head, Some(going.fresh[0].lines)), (head, Some([(Side::Right, 11); 2])));
    }

    /// The one new comment there is.
    fn draft(m: &Model) -> DiffComment {
        m.diff_comments.iter().find(|c| c.for_pr()).unwrap().clone()
    }

    #[test]
    fn a_draft_written_again_keeps_its_lines() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        let was = draft(&m);
        // `r`, with no new quote.
        m.update(Action::Thread { pane, thread: was.id, act: ThreadAct::Reply });
        m.update(Action::FieldEdit { edit: Edit::Insert(" two".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(draft(&m), DiffComment { said: vec!["one two".into()], ..was });
    }

    #[test]
    fn a_draft_is_never_another_pull_requests() {
        let (mut m, pane) = posts(false);
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        let was = draft(&m);
        // The same diff, another's now.
        let mut spot = was.spot.clone().unwrap();
        spot.of.number = 8;
        m.diff_comments.iter_mut().find(|c| c.id == was.id).unwrap().spot = Some(spot.clone());
        assert!(m.viewer_comments(pane).iter().all(|c| c.id != was.id));
        let moved = vec![Anchored { id: was.id, rows: Some([1, 1]), lines: None, on: on(1), quote: vec![] }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        assert_eq!((draft(&m).spot, draft(&m).rows), (Some(spot), was.rows));
    }

    #[test]
    fn an_answer_typed_while_its_thread_goes_is_kept() {
        for push in [false, true] {
            let (mut m, pane) = posts(true);
            keys(&mut m, "escape ] n r");
            m.update(Action::FieldEdit { edit: Edit::Insert("because".into()) });
            if push {
                m.update(prs(&HEAD.replace('0', "f")).sent_by(Origin::System));
            } else {
                placed(&mut m, pane, &[]);
            }
            m.update(Action::MarkSubmit);
            let kept: Vec<_> = m.pr_replies.iter().map(|on| (on.thread.as_str(), on.words.as_str())).collect();
            assert_eq!(kept, [("A", "because")], "{push}");
            assert!(m.diff_comments.iter().all(|c| c.github.is_some()), "no comment of its own");
        }
    }

    #[test]
    fn what_cannot_be_posted_stays_and_holds_up_nothing() {
        let (mut m, pane) = posts(false);
        reply(&mut m, "because");
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        // Its thread deleted on GitHub.
        read(&mut m, pane, vec![thread("B", false, &["hm"])]);
        let (going, _) = submit(&mut m);
        assert_eq!((going.count(), going.stays.clone()), (1, vec!["a.rs".to_string()]));
        posted(&mut m, Outcome::Posted(going));
        assert_eq!(m.review_drafts().first().map(|d| (d.fresh.len(), d.replies.len())), Some((0, 1)));
        assert!(matches!(m.submissions(), Err(why) if why.contains("no longer has")));
    }

    #[test]
    fn only_what_went_through_is_taken_from_the_drafts() {
        let (mut m, pane) = posts(false);
        reply(&mut m, "because");
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        let (going, _) = submit(&mut m);
        posted(&mut m, Outcome::Posted(Submission { replies: Vec::new(), ..going }));
        assert_eq!(m.review_drafts().first().map(|d| (d.fresh.len(), d.replies.len())), Some((0, 1)));
    }

    #[test]
    fn answers_go_with_their_workspace() {
        let (mut m, pane) = posts(false);
        reply(&mut m, "because");
        write(&mut m, pane, 9, "one");
        m.update(Action::MarkSubmit);
        submit(&mut m);
        let (from, to) = (m.space().clone(), Owner::Task { id: 9 });
        m.comments_stash(from.clone(), Vec::new(), m.pr_replies.clone());
        m.rename_comments(&from, &to);
        let going = m.posting.iter().flat_map(|going| &going.replies);
        assert!(m.pr_replies.iter().chain(going).all(|on| on.space == to) && m.diff_comments[1].space == to);
        assert_eq!(m.comments_discarded[0].space, to);
    }

    #[test]
    fn an_undo_has_a_threads_last_answer() {
        let (mut m, _) = posts(true);
        for words in ["first", "second"] {
            reply(&mut m, words);
            keys(&mut m, "x");
        }
        assert_eq!(m.space_discarded().map(|gone| gone.count), Some(1));
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.pr_replies.iter().map(|on| on.words.as_str()).collect::<Vec<_>>(), ["second"]);
    }

    #[test]
    fn a_thread_is_resolved_once_github_says_so_and_reopened() {
        let (mut m, pane) = posts(true);
        keys(&mut m, "] n");
        let on = |m: &Model| {
            let c = m.drawn_comments(pane)[0];
            (c.github.as_ref().unwrap().resolved, c.folded, m.resolving(c))
        };
        let of = m.viewer_pr(pane).unwrap();
        let asked = |resolved| vec![Effect::ThreadResolve { of: of.clone(), thread: "A".into(), resolved }];
        let ended = |m: &mut Model, resolved, turns: Result<bool, &str>| {
            let turns = turns.map_err(String::from);
            let ended = Action::ThreadResolved { of: of.clone(), thread: "A".into(), resolved, turns };
            m.update(ended.sent_by(Origin::System))
        };
        // The user's alone.
        let key = || Action::ViewerKey { key: "R".into() };
        assert!(m.update(key().sent_by(Origin::Socket)).is_empty() && !on(&m).2);
        assert_eq!((m.update(key()), on(&m)), (asked(true), (false, false, true)));
        assert!(m.update(key()).is_empty(), "once");
        let said = ended(&mut m, true, Err("GitHub refused it"));
        assert!(matches!(&said[..], [Effect::Notice { text }] if text.contains("was not resolved")));
        assert_eq!(on(&m), (false, false, false));
        m.update(key());
        ended(&mut m, true, Ok(true));
        assert_eq!(on(&m), (true, false, false));
        // Unasked, it changes nothing.
        ended(&mut m, false, Ok(true));
        assert_eq!(on(&m), (true, false, false));
        // Read again, still open; the next `R` takes it back.
        read(&mut m, pane, vec![thread("A", true, &["why?"])]);
        placed(&mut m, pane, &[("A", [2, 4])]);
        assert_eq!((on(&m), m.update(key())), ((true, false, false), asked(false)));
        ended(&mut m, false, Ok(true));
        assert_eq!(on(&m), (false, false, false));
        // Left before GitHub answers: folded. And not the user's to reopen, as it said.
        m.update(key());
        keys(&mut m, "escape");
        ended(&mut m, true, Ok(false));
        assert_eq!(on(&m), (true, true, false));
        assert!(!m.resolves(m.drawn_comments(pane)[0]));
    }

    #[test]
    fn a_thread_github_does_not_let_the_user_resolve_has_no_key() {
        let (mut m, pane) = posts(true);
        read(&mut m, pane, vec![crate::pr_threads::Thread { turns: false, ..thread("A", false, &["why?"]) }]);
        placed(&mut m, pane, &[("A", [2, 4])]);
        keys(&mut m, "] n");
        assert!(m.thread_takes(pane, "r") && !m.thread_takes(pane, "R"));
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
        assert!(m.review_drafts().is_empty());
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.review_drafts().first().map(|d| d.count()), Some(1));
    }
}
