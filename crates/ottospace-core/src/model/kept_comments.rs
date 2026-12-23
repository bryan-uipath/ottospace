//! A workspace's comments and unposted answers as `layout.json` keeps them with it: back after a
//! restart, each found again by its quoted lines once its file is read. The file is untrusted: what
//! could not have been written is left out.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use super::Model;
use super::diff_comments::{DiffComment, MAX_COMMENT};
use super::pr_comments::Of;
use super::pr_post::{Reply, Spot};
use super::spaces::Owner;
use super::threads::Audience;
use crate::tasks::TaskId;

/// A comment as kept: a `DiffComment` but its workspace, which holds it. GitHub's are read again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedComment {
    pub id: u32,
    pub path: String,
    pub shown: String,
    pub diff: bool,
    #[serde(default)]
    pub base: Option<String>,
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

/// Those that read: one that does not is no reason to lose the layout.
pub fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(read: D) -> Result<Vec<T>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(read)?;
    Ok(all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect())
}

fn words(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_COMMENT
}

/// A pull request's place as this app writes one: `gh` is asked by it.
fn sound(of: &Of) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let slug = of.slug.split_once('/').is_some_and(|(owner, name)| plain(owner) && plain(name));
    of.root.starts_with('/') && slug && !of.head.is_empty() && of.head.chars().all(|c| c.is_ascii_hexdigit())
}

impl SavedComment {
    fn sound(&self) -> bool {
        let sent = self.sent <= self.said.len() && (self.sent == 0 || self.to == Audience::Agent);
        let agents = self.agents.windows(2).all(|two| two[0] < two[1]) && self.agents.iter().all(|at| *at < self.sent);
        // `u32::MAX` leaves no number for the next.
        let placed = self.path.starts_with('/') && self.rows[0] <= self.rows[1] && self.id < u32::MAX;
        let said = !self.said.is_empty() && self.said.iter().all(|said| words(said));
        placed && said && sent && agents && self.spot.as_ref().is_none_or(|spot| sound(&spot.of))
    }
}

impl Model {
    /// The comments and unposted answers workspace `of` keeps in the file.
    pub(crate) fn saved_comments(&self, of: &Owner) -> (Vec<SavedComment>, Vec<SavedReply>) {
        let own = self.diff_comments.iter().filter(|c| c.space == *of && c.github.is_none());
        let comments = own.cloned().map(|c| SavedComment {
            id: c.id,
            path: c.path,
            shown: c.shown,
            diff: c.diff,
            base: c.base,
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
        let replies = self.pr_replies.iter().filter(|reply| reply.space == *of).cloned();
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
                github: None,
                spot: c.spot,
            });
        }
        for r in replies.iter().filter(|r| words(&r.words) && sound(&r.of) && !r.thread.is_empty()).cloned() {
            self.pr_replies.push(Reply {
                space: space.clone(),
                of: r.of,
                path: r.path,
                thread: r.thread,
                words: r.words,
            });
        }
    }

    /// Its comments come back at the next start: nothing to ask about at a quit.
    pub(crate) fn comments_kept(&self, of: &Owner) -> bool {
        self.layout_saved && self.layout_kept && !matches!(of, Owner::Session { .. } | Owner::Home)
    }
}
