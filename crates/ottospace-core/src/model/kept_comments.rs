//! A workspace's comments and unposted answers as `layout.json` keeps them with it: back after a
//! restart, each found again by its quoted lines once its file is read. The file is untrusted: what
//! could not have been written is left out.

use serde::{Deserialize, Deserializer, Serialize};

use super::Model;
use super::diff_comments::{DiffComment, MAX_COMMENT};
use super::pr_comments::Of;
use super::pr_post::{Reply, Spot, same_pr};
use super::spaces::Owner;
use super::threads::Audience;
use crate::layout_file::SavedSpace;
use crate::prs::plain;
use crate::review::commit_id;
use crate::tasks::TaskId;
use crate::viewer;

/// A comment as kept: a `DiffComment` but its workspace, which holds it. GitHub's are read again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedComment {
    pub id: u32,
    pub path: String,
    pub shown: String,
    pub diff: bool,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub compared: Option<crate::review::Base>,
    pub rows: [u32; 2],
    pub said: Vec<String>,
    pub sent: usize,
    #[serde(default)]
    pub agents: Vec<usize>,
    #[serde(default)]
    pub asked: Option<TaskId>,
    pub to: Audience,
    #[serde(default)]
    pub folded: bool,
    #[serde(default)]
    pub quote: Vec<String>,
    #[serde(default)]
    pub lines: Option<[u32; 2]>,
    #[serde(default)]
    pub outdated: bool,
    #[serde(default)]
    pub spot: Option<Spot>,
}

/// The user's answer to a pull request's thread, not posted (`Reply`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedReply {
    pub of: Of,
    pub path: String,
    pub thread: String,
    pub words: String,
}

/// How much of the file comments may take, so that they never cost it a tab: one that quotes a
/// whole log is not kept.
const MAX_KEPT: usize = 1024 * 1024;

/// The highest number read back: far from where the next would overflow.
pub const MAX_ID: u32 = i32::MAX as u32;

/// `last_comment`: one that does not read is none.
pub fn number<'de, D: Deserializer<'de>>(read: D) -> Result<Option<u32>, D::Error> {
    let last = serde_json::Value::deserialize(read)?.as_u64();
    Ok(last.and_then(|last| u32::try_from(last).ok()).filter(|last| *last <= MAX_ID))
}

/// At most the bytes `text` takes in the file, on its own line.
fn weight(text: &str) -> usize {
    let escaped = |b: u8| match b {
        0..=31 => 6,
        b'"' | b'\\' => 2,
        _ => 1,
    };
    text.bytes().map(escaped).sum::<usize>() + 16
}

fn words(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_COMMENT
}

/// A pull request's place as this app writes one: `gh` is asked by it.
fn sound(of: &Of) -> bool {
    let slug = of.slug.split_once('/').is_some_and(|(owner, name)| plain(owner) && plain(name));
    viewer::sound(&of.root) && slug && commit_id(&of.head)
}

impl SavedComment {
    fn sound(&self) -> bool {
        let sent = self.sent <= self.said.len() && (self.sent == 0 || self.to == Audience::Agent);
        let agents = self.agents.windows(2).all(|two| two[0] < two[1]) && self.agents.iter().all(|at| *at < self.sent);
        // A file has no more rows than bytes.
        let rows = self.rows[0] <= self.rows[1] && u64::from(self.rows[1]) < viewer::MAX_BYTES;
        let placed = viewer::sound(&self.path) && rows && self.id <= MAX_ID;
        let said = !self.said.is_empty() && self.said.iter().all(|said| words(said));
        placed && said && sent && agents && self.spot.as_ref().is_none_or(|spot| sound(&spot.of))
    }
}

impl Model {
    /// The comments and answers the file has room for, the oldest first, by their places in the
    /// lists. None of a pull request whose review is on its way or may be there: back after a
    /// restart, they would be posted twice.
    pub(crate) fn comments_that_fit(&self) -> [Vec<usize>; 2] {
        // One that waits behind it is not on its way yet.
        let going = self.posting.first().into_iter().chain(self.review_left.iter().map(|left| &left.submission));
        let going: Vec<&Of> = going.map(|submission| &submission.of).collect();
        let free = |of: Option<&Of>| of.is_none_or(|of| !going.iter().any(|on| same_pr(on, of)));
        let kept = |space: &Owner| !matches!(space, Owner::Session { .. } | Owner::Home);
        let mut left = MAX_KEPT;
        let mut fits = |texts: &mut dyn Iterator<Item = &String>| {
            let size = 1024 + texts.map(|text| weight(text)).sum::<usize>();
            let fits = size <= left;
            left -= if fits { size } else { 0 };
            fits
        };
        let comments = self.diff_comments.iter().enumerate().filter(|(_, c)| {
            let spot = c.spot.as_ref();
            let place = spot.iter().flat_map(|spot| [&spot.of.root, &spot.of.slug, &spot.path]);
            let mut texts = c.said.iter().chain(&c.quote).chain([&c.path, &c.shown]).chain(&c.base).chain(place);
            // A tour's stop goes with the tour, unless answered.
            kept(&c.space) && !c.passing() && c.github.is_none() && free(spot.map(|spot| &spot.of)) && fits(&mut texts)
        });
        let comments = comments.map(|(at, _)| at).collect();
        let replies = self.pr_replies.iter().enumerate().filter(|(_, r)| {
            let mut texts = [&r.words, &r.thread, &r.path, &r.of.root, &r.of.slug].into_iter();
            kept(&r.space) && free(Some(&r.of)) && fits(&mut texts)
        });
        [comments, replies.map(|(at, _)| at).collect()]
    }

    /// Those of workspace `of`, of the ones that `fit`, as the file keeps them.
    pub(crate) fn saved_comments(&self, of: &Owner, fit: &[Vec<usize>; 2]) -> (Vec<SavedComment>, Vec<SavedReply>) {
        let own = fit[0].iter().map(|at| &self.diff_comments[*at]).filter(|c| c.space == *of);
        let comments = own.cloned().map(|c| SavedComment {
            id: c.id,
            path: c.path,
            shown: c.shown,
            diff: c.diff,
            base: c.base,
            compared: c.compared,
            rows: c.rows,
            said: c.said,
            sent: c.sent,
            agents: c.agents,
            asked: c.asked,
            to: c.to,
            folded: c.folded,
            quote: c.quote,
            lines: c.lines,
            outdated: c.outdated,
            spot: c.spot,
        });
        let replies = fit[1].iter().map(|at| &self.pr_replies[*at]).filter(|reply| reply.space == *of).cloned();
        let replies = replies.map(|r| SavedReply { of: r.of, path: r.path, thread: r.thread, words: r.words });
        (comments.collect(), replies.collect())
    }

    /// Workspace `space`'s, back from the file.
    pub(crate) fn restore_comments(&mut self, space: &Owner, comments: &[SavedComment], replies: &[SavedReply]) {
        if *space == Owner::Home {
            return;
        }
        for c in comments.iter().filter(|c| c.sound()).cloned() {
            if self.diff_comments.iter().any(|on| on.id == c.id) {
                continue;
            }
            self.next_comment = self.next_comment.max(c.id);
            self.diff_comments.push(DiffComment {
                id: c.id,
                space: space.clone(),
                path: c.path,
                shown: c.shown,
                diff: c.diff,
                base: c.base,
                compared: c.compared,
                rows: c.rows,
                said: c.said,
                sent: c.sent,
                agents: c.agents,
                // A task gone answers none.
                asked: c.asked.filter(|task| self.tasks.there(*task).is_some()),
                to: c.to,
                folded: c.folded,
                quote: c.quote,
                lines: c.lines,
                outdated: c.outdated,
                tour: false,
                github: None,
                spots: c.spot.iter().cloned().collect(),
                spot: c.spot,
            });
        }
        for r in replies.iter().filter(|r| words(&r.words) && sound(&r.of) && !r.thread.is_empty()).cloned() {
            // One a thread, as `reply_keep` has it: a second would be posted too.
            if self.pr_replies.iter().any(|on| on.space == *space && on.thread == r.thread) {
                continue;
            }
            self.pr_replies.push(Reply {
                space: space.clone(),
                of: r.of,
                path: r.path,
                thread: r.thread,
                words: r.words,
            });
        }
    }

    /// The workspaces with a comment or an answer of the user's that the file, as written now, would
    /// not bring back: a quit asks about them.
    pub(crate) fn comments_lost(&self) -> Vec<&Owner> {
        let file = (self.layout_saved && self.layout_kept).then(|| self.layout_file(&[], &[], 0));
        // One with no tab in the file does not come back.
        let spaces = file.iter().flat_map(|file| {
            let tabbed = |at: usize| file.tabs.iter().any(|tab| tab.space == Some(at));
            file.spaces.iter().enumerate().filter(move |(at, _)| tabbed(*at)).map(|(_, space)| space)
        });
        let spaces: Vec<&SavedSpace> = spaces.collect();
        let comment =
            |c: &&DiffComment| c.unsent() && !spaces.iter().any(|space| space.comments.iter().any(|on| on.id == c.id));
        let reply = |r: &&Reply| {
            let same = |on: &SavedReply| (&on.thread, &on.words, &on.of) == (&r.thread, &r.words, &r.of);
            !spaces.iter().any(|space| space.replies.iter().any(same))
        };
        let own = self.diff_comments.iter().filter(comment).map(|c| &c.space);
        let mut lost: Vec<&Owner> = Vec::new();
        for space in own.chain(self.pr_replies.iter().filter(reply).map(|r| &r.space)) {
            if !lost.contains(&space) {
                lost.push(space);
            }
        }
        lost
    }
}
