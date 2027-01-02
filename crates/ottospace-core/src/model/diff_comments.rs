//! Comments on a diff's rows or a file's lines: `V` picks rows in a viewer
//! and moves extend them, `c` writes a comment on them, `]n` and `[n` go between comments, `dc`
//! deletes one. Each is its workspace's, in memory. ⌘↵ sends the agent's to it as one message
//! (none: the new-task box), × discards those not sent; a thread (`threads`) then stays until closed.

use serde::Serialize;

use super::pr_comments::Of;
use super::pr_post::{On, Reply, Spot, counted, same_pr};
use super::spaces::Owner;
use super::threads::Audience;
use super::{Effect, Kind, Mode, Model, PaneId};
use crate::buffer::{Splice, moved_rows};
use crate::edit::Field;
use crate::inline_input::InlineInput;
use crate::insets::Insets;
use crate::review::Base;
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::transcript::clean;
use crate::viewer::{CONTEXT, Landing, Viewer};
use crate::vim::{self, Motion, Press};

/// Why a client may not send, discard or bring back the user's comments.
pub const USERS_ALONE: &str = "only the user sends or discards review comments";
/// Why a client may not say what a viewer's rows are.
pub const SHELLS_ALONE: &str = "only Taloplex reads a viewer's rows";

/// Why Send waits: the new-task box holds another draft.
pub const BOX_OPEN: &str = "the new-task box is open: start or close it, then send the comments";
/// Why Send waits: the comments are more than the new-task box holds.
pub const TOO_LONG: &str = "too many comments for the new-task box: delete some, then send";

/// Why an agent may not answer a comment.
pub const NOT_ASKED: &str = "no open comment by that number was sent to this task: the user may have closed it";
/// Why only an agent answers with `comment_reply`.
pub const AGENTS_ALONE: &str = "only a task's agent answers with comment_reply";

/// The longest comment, in characters.
pub const MAX_COMMENT: usize = 4000;

/// A comment on rows of one view of a file. In the state: its id and rows, never its words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiffComment {
    pub id: u32,
    #[serde(skip)]
    pub space: Owner,
    /// The file, as its viewer's pane names it.
    #[serde(skip)]
    pub path: String,
    /// The file as the agent reads it: from its checkout's top (`src/store.rs`), else in full.
    #[serde(skip)]
    pub shown: String,
    /// On a diff (rows) or the file (lines); a diff's from its review base, if any (`#684`, `main`).
    pub diff: bool,
    #[serde(skip)]
    pub base: Option<String>,
    /// That base whole, to open the diff again: with its commit, a rename's old path.
    #[serde(skip)]
    pub compared: Option<Base>,
    /// Its first and last row, from 0.
    pub rows: [u32; 2],
    /// Its words, then each answer. In the state: how many.
    #[serde(serialize_with = "crate::tasks::count")]
    pub said: Vec<String>,
    /// How many of them were sent, or are the agent's.
    pub sent: usize,
    /// Which of them the agent wrote (`comment_reply`), by place: each within `sent`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<usize>,
    /// The task whose agent it was last sent to: it alone answers.
    #[serde(skip)]
    pub asked: Option<TaskId>,
    pub to: Audience,
    /// A chip on its line, no inset.
    pub folded: bool,
    /// Its rows as drawn when written (a diff's with their `+`, `-` or ` `): found again by them
    /// after a read (`anchor`), and quoted to the agent.
    #[serde(skip)]
    pub quote: Vec<String>,
    /// The file's lines its rows are, from 1, if any (a hunk's header is none).
    #[serde(skip)]
    pub lines: Option<[u32; 2]>,
    /// Its rows are no longer in the file as quoted: drawn where they were, said so, as it is sent.
    pub outdated: bool,
    /// A tour's stop (`tour`): gone once left, unless answered.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tour: bool,
    /// A pull request's thread (`pr_comments`).
    #[serde(skip)]
    pub github: Option<super::pr_comments::Remote>,
    /// Where it would be posted (`pr_post`), if its diff is a pull request's.
    #[serde(skip)]
    pub spot: Option<Spot>,
    /// Each pull request it could be: `spot` is the one it is for. As last found.
    #[serde(skip)]
    pub spots: Vec<Spot>,
}

/// The shell's quote of a viewer's selection (`Effect::CommentQuote`), for the comment written on it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quote {
    pub(super) pane: PaneId,
    pub(super) rows: [u32; 2],
    quote: Vec<String>,
    lines: Option<[u32; 2]>,
    /// Where it could be posted, the one it is for first.
    pub(super) spots: Vec<Spot>,
}

/// Where a comment is after its file was read again (`Effect::CommentsAnchor`).
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Anchored {
    pub id: u32,
    /// `None`: its quote is nowhere in the file now.
    pub rows: Option<[u32; 2]>,
    pub lines: Option<[u32; 2]>,
    /// Those as a pull request's (`comment_spots`).
    pub on: Option<On>,
    /// What those rows read, of one placed by its line alone (a tour's stop).
    pub quote: Vec<String>,
}

/// The tray's × a moment ago: Undo brings them back until `until`. In the state: how many.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Discarded {
    #[serde(skip)]
    pub(crate) space: Owner,
    #[serde(skip)]
    comments: Vec<DiffComment>,
    /// Answers to a pull request's threads.
    #[serde(skip)]
    replies: Vec<Reply>,
    pub count: usize,
    pub until: u64,
}

/// Where `quote` is in `rows` now, written on `was`: there still, else the place nearest it.
/// `None`: nowhere. An empty quote (none read) stays.
pub fn anchor(quote: &[String], rows: &[String], was: [u32; 2]) -> Option<[u32; 2]> {
    let n = quote.len();
    if n == 0 {
        return Some(was);
    }
    // A row as quoted: at most a comment's length (`comment_quote`).
    let same = |row: &String, quoted: &String| row.chars().take(MAX_COMMENT).eq(quoted.chars());
    let at = |i: usize| rows.get(i..i + n).is_some_and(|run| run.iter().zip(quote).all(|(r, q)| same(r, q)));
    let start = was[0] as usize;
    if at(start) {
        return Some(was);
    }
    let found = (0..=rows.len().saturating_sub(n)).filter(|i| at(*i)).min_by_key(|i| i.abs_diff(start));
    found.map(|i| [i as u32, (i + n - 1) as u32])
}

/// As `anchor`, only where `quote` is in `rows` once: a comment others will see is never put on
/// another line that reads the same.
pub fn anchor_alone(quote: &[String], rows: &[String]) -> Option<[u32; 2]> {
    let at = anchor(quote, rows, [0, 0]).filter(|_| !quote.is_empty())?;
    let next = at[0] as usize + 1;
    anchor(quote, rows.get(next..)?, [0, 0]).is_none().then_some(at)
}

/// A row as a comment quotes it: at most a comment's length.
pub fn quoted(row: &str) -> String {
    row.chars().take(MAX_COMMENT).collect()
}

/// What a diff is from, as the agent reads it.
fn from(base: Option<&str>) -> String {
    match base {
        None => "diff vs HEAD".into(),
        Some(crate::review::STAGED) => "staged diff".into(),
        Some(crate::review::UNSTAGED) => "unstaged diff".into(),
        Some(crate::review::CONFLICTED) => "conflicted diff".into(),
        Some(crate::review::UNCOMMITTED) => "uncommitted diff".into(),
        Some(crate::review::ARMED) => "diff since armed".into(),
        Some(base) => format!("diff vs {base}"),
    }
}

/// A comment's number, as the message says it.
fn number(id: u32) -> String {
    format!("[comment {id}]")
}

/// The one message `comments` go as: each its place, its quoted rows and its words. To a task's
/// agent (`answers`), its number too, for `comment_reply`.
pub(crate) fn message(comments: &[&DiffComment], answers: bool) -> String {
    let mut text = format!("Review comments ({}):", comments.len());
    for (n, c) in comments.iter().enumerate() {
        let lines = match c.lines {
            Some([a, b]) if a == b => format!(":{a}"),
            Some([a, b]) => format!(":{a}-{b}"),
            None => String::new(),
        };
        let mut said = Vec::new();
        if c.diff {
            said.push(from(c.base.as_deref()));
        }
        if c.sent > 0 {
            said.push("more on a comment sent before".into());
        }
        if c.outdated {
            said.push("outdated: these lines changed since".into());
        }
        let said = if said.is_empty() { String::new() } else { format!(" ({})", said.join(", ")) };
        let number = if answers { format!(" {}", number(c.id)) } else { String::new() };
        text += &format!("\n\n{}. {}{lines}{number}{said}", n + 1, c.shown);
        for row in &c.quote {
            text += &format!("\n> {row}");
        }
        for words in &c.said[c.sent.min(c.said.len())..] {
            text += &format!("\n{words}");
        }
    }
    if answers {
        text += "\n\nIf you have comment_reply, answer each in its thread with it, by its number.";
    }
    text
}

impl DiffComment {
    /// ⌘↵ would send some of it.
    pub fn waits(&self) -> bool {
        self.to == Audience::Agent && self.sent < self.said.len()
    }

    /// The user's own words that no other has: to an agent, a pull request or no one.
    pub fn unsent(&self) -> bool {
        self.waits() || self.for_pr() || self.to == Audience::Me
    }

    /// What it is on, in the order `]n` goes through them: the file, itself or its diff, and from what.
    fn place(&self) -> (&str, bool, Option<&str>) {
        (&self.path, self.diff, self.base.as_deref())
    }

    /// Its checkout's top, if it is in one.
    fn root(&self) -> Option<&str> {
        let compared = self.compared.as_ref().map(|base| base.root.trim_end_matches('/'));
        compared.or_else(|| self.path.strip_suffix(&self.shown)?.strip_suffix('/')).filter(|root| !root.is_empty())
    }

    /// What to open its diff again from, if not from the last commit. One kept before `compared` was: from its
    /// base's name, unless that is of another's commit.
    fn reopens(&self) -> Option<Base> {
        self.compared.clone().or_else(|| {
            let base = self.base.clone().filter(|base| !elsewhere(base))?;
            Some(Base { root: self.root()?.into(), base, from: None, ..Default::default() })
        })
    }

    /// Whether it is on its checkout's own files, whose pull request is `pr`: not on another's diff, read
    /// there with none of it checked out.
    pub(super) fn on_checkout(&self, pr: Option<&super::pr_comments::Of>) -> bool {
        match self.spot.as_ref().filter(|_| !self.on_stack()) {
            Some(spot) => pr.is_some_and(|pr| same_pr(&spot.of, pr)),
            None => !self.base.as_deref().is_some_and(elsewhere),
        }
    }

    /// A tour's stop the user has not answered: gone once left, never kept.
    pub(super) fn passing(&self) -> bool {
        self.tour && self.said.len() == self.agents.len()
    }

    /// Its last words are the agent's.
    pub fn answered_by_agent(&self) -> bool {
        self.agents.last().is_some_and(|at| at + 1 == self.said.len())
    }

    /// Its rows are a whole stack's.
    pub(super) fn on_stack(&self) -> bool {
        self.compared.as_ref().is_some_and(|base| !base.layers.is_empty())
    }

    /// For pull request `number` from now on, if it may be; none: for the one it was.
    pub(super) fn aim(&mut self, number: Option<u32>) {
        if let Some(spot) = self.spots.iter().find(|spot| Some(spot.of.number) == number) {
            self.spot = Some(spot.clone());
        }
    }

    /// Seen by `to`, pull request `number` where that is one's: on no line of one, the user's note.
    fn keep_for(&mut self, to: Audience, number: Option<u32>) {
        self.aim(number);
        let posts = self.spot.as_ref().is_some_and(|spot| spot.lines.is_some());
        self.to = if to == Audience::Pr && !posts { Audience::Me } else { to };
    }

    /// Written again on `rows`, it goes there: not a pull request's already on them.
    pub(super) fn moves_to(&self, rows: [u32; 2]) -> bool {
        let stays = self.for_pr() && self.rows == rows && (!self.outdated || self.on_stack());
        !stays && !self.shared() && self.said.len() < 2
    }

    /// Its `spot` and `spots` once found at `spots`. A pull request's stays that one's, and on its lines there while
    /// they are of the same commit: another view may show fewer of them, or none.
    pub fn found_at(&self, mut spots: Vec<Spot>) -> (Option<Spot>, Vec<Spot>) {
        let Some(was) = self.spot.as_ref().filter(|_| self.for_pr()) else { return (spots.first().cloned(), spots) };
        spots.retain(|spot| spot.lines.is_some());
        let at = spots.iter().position(|spot| same_pr(&spot.of, &was.of)).unwrap_or_else(|| {
            spots.insert(0, was.clone());
            0
        });
        if spots[at].of.head == was.of.head && was.lines.is_some() {
            spots[at] = was.clone();
        }
        (Some(spots[at].clone()), spots)
    }

    /// Another has seen it: who does is fixed.
    pub fn shared(&self) -> bool {
        self.sent > 0 || self.github.is_some()
    }

    /// The words `was` had that it has not, after its own: unsent, as they were.
    fn take_back(&mut self, was: DiffComment) {
        // The agent's words since, the same as the user's taken back, are not theirs.
        let by = |c: &DiffComment, n: usize| c.agents.contains(&n);
        let words = self.said.iter().zip(&was.said).enumerate();
        let same = words.take_while(|(n, (now, then))| now == then && by(self, *n) == by(&was, *n)).count();
        self.said.extend(was.said.into_iter().skip(same));
    }

    /// On the rows `view` of `path` shows, in `space`.
    fn of(&self, space: &Owner, path: &str, view: &Viewer) -> bool {
        self.space == *space && self.path == path && self.diff == view.diff && {
            // One branch, whichever copy of it the diff was read from: `origin/x`, `x`, or ours of `x`.
            let of = |base: &Option<String>| rows_of(base).map(|b| b.strip_prefix("origin/").unwrap_or(b).to_string());
            of(&self.base) == of(&base(view))
        }
    }
}

/// How the base of another pull request's diff ends.
const NOT_CHECKED_OUT: &str = ", not checked out";

/// The base of a machine's worktree's diff (`Viewer::there`): no commit, which each look moves.
const THERE: &str = "its base branch, on its machine";

/// A diff of what is not in the checkout here.
fn elsewhere(base: &str) -> bool {
    base == THERE || base.ends_with(NOT_CHECKED_OUT)
}

/// A diff's base as kept and said; another pull request's commit with it (`main at 1a2b3c4, not
/// checked out`): its rows are that commit's, not the checkout's.
fn base(view: &Viewer) -> Option<String> {
    use crate::review::{base_name, commit_id};
    let short = |id: &str| id[..id.len().min(7)].to_string();
    if view.there {
        return Some(THERE.into());
    }
    view.base.as_ref().map(|base| match base.head.as_deref() {
        // A commit's own change: `9f8e7d6 at 1a2b3c4`, its parent and it.
        Some(head) if commit_id(&base.base) => format!("{} at {}{NOT_CHECKED_OUT}", short(&base.base), short(head)),
        Some(head) => format!("{} at {}{NOT_CHECKED_OUT}", base_name(&base.base), short(head)),
        None => base_name(&base.base).to_string(),
    })
}

/// The base alone: whether it is checked out does not change its rows.
fn rows_of(base: &Option<String>) -> Option<&str> {
    base.as_deref().map(|base| base.strip_suffix(NOT_CHECKED_OUT).unwrap_or(base))
}

pub(super) fn overlaps(rows: [u32; 2], with: [u32; 2]) -> bool {
    rows[0] <= with[1] && with[0] <= rows[1]
}

impl Discarded {
    /// Its workspace is `to` from now on.
    pub(super) fn rename(&mut self, from: &Owner, to: &Owner) {
        let own = self.comments.iter_mut().map(|c| &mut c.space).chain(self.replies.iter_mut().map(|r| &mut r.space));
        own.chain([&mut self.space]).filter(|space| *space == from).for_each(|space| *space = to.clone());
    }
}

impl Model {
    /// The comments viewer `pane` shows, first row first.
    pub fn viewer_comments(&self, pane: PaneId) -> Vec<&DiffComment> {
        let (Some(view), Some(Kind::File { path })) = (self.viewers.get(&pane), self.pane(pane).map(|p| &p.kind))
        else {
            return Vec::new();
        };
        let Some(space) = self.pane_space(pane) else { return Vec::new() };
        // The user's for a pull request, on any commit of it: written on, found again on the next.
        // Never on another's of the same base.
        // On a whole stack, each of its pull requests'.
        let any = self.diff_comments.iter().any(DiffComment::for_pr);
        let shown = if any { self.viewer_prs(pane) } else { Vec::new() };
        let whole = view.base.as_ref().filter(|base| !base.layers.is_empty());
        // By its name in its pull request; in a whole stack, by the one before it was renamed too.
        let named = |c: &DiffComment, spot: &Spot, of: &Of| {
            let from = whole.is_some_and(|base| c.path == *path || base.from.as_ref() == Some(&spot.path));
            from || of.within(path) == Some(&spot.path)
        };
        let here = |c: &DiffComment| match &c.spot {
            Some(spot) if c.for_pr() && !shown.is_empty() => {
                let its = shown.iter().any(|of| same_pr(&spot.of, of) && named(c, spot, of));
                its && view.diff && c.space == *space
            }
            _ => c.of(space, path, view),
        };
        let mut on: Vec<_> = self.diff_comments.iter().filter(|c| here(c)).collect();
        // The user's own before a pull request's on the same rows.
        on.sort_by_key(|c| (c.rows, c.github.is_some()));
        on
    }

    /// The comments of the workspace on show not sent yet, by file and row: what the tray holds
    /// and ⌘↵ sends.
    pub fn space_comments(&self) -> Vec<&DiffComment> {
        let space = self.comments_space();
        let mut on: Vec<_> = self.diff_comments.iter().filter(|c| c.space == *space && c.waits()).collect();
        on.sort_by(|a, b| (&a.path, a.rows).cmp(&(&b.path, b.rows)));
        on
    }

    /// Those of viewer `pane` on rows it has: drawn, and gone to.
    pub fn drawn_comments(&self, pane: PaneId) -> Vec<&DiffComment> {
        let rows = self.viewers.get(&pane).map_or(0, Viewer::rows);
        self.viewer_comments(pane).into_iter().filter(|c| c.rows[1] < rows).collect()
    }

    /// The row viewer `pane`'s caret, else its selection's start, is on.
    pub(super) fn viewer_on(&self, pane: PaneId) -> Option<u32> {
        let view = self.viewers.get(&pane)?;
        let caret = view.caret.as_ref().zip(self.viewer_buffer(pane)).map(|(c, b)| b.line_of(c.head) as u32);
        // A diff's, scrolled off, is not where its keys start.
        let caret = if view.diff { view.caret_shown() } else { caret };
        caret.or(view.selected().map(|[first, _]| first))
    }

    /// The comment viewer `pane`'s selection is on: the thread in focus, else the one on its rows exactly, else the first it
    /// overlaps; the user's own before a pull request's. What the foot shows, `c` writes again and
    /// `dc` deletes.
    pub fn selected_comment(&self, pane: PaneId) -> Option<&DiffComment> {
        let rows = self.viewers.get(&pane)?.selected()?;
        let comments = self.drawn_comments(pane);
        let on = comments.iter().filter(|c| overlaps(c.rows, rows));
        let focused = self.focused_thread(pane).map(|c| c.id);
        on.min_by_key(|c| (c.github.is_some(), Some(c.id) != focused, c.rows != rows)).copied()
    }

    /// The rail's diff has a window of its own: what is open in ottospace's keeps none there from starting.
    pub(super) fn comment_may_start(&self, pane: PaneId) -> bool {
        let asks = matches!(self.mode(), Mode::Confirm | Mode::Sneak | Mode::Annotate);
        self.inline_may_start() || (pane == super::rail_review::RAIL && !asks)
    }

    /// The workspace whose comments the tray and ⌘↵ are about: the one on show, or the rail's diff's while it
    /// has the keyboard.
    pub(super) fn comments_space(&self) -> &Owner {
        if self.rail_keys() { self.rail_space() } else { self.space() }
    }

    /// The workspace the rail's diff is of: the one on show unless its checkout is another's.
    fn rail_space(&self) -> &Owner {
        let at = super::city::At::Rail;
        let root = self.empty_folder(at).filter(|root| self.own_folder(at) != Some(root));
        let of = root.and_then(|root| self.tabs.iter().find(|tab| self.tab_folder(tab) == Some(root)));
        of.map_or(self.space(), |tab| &tab.space)
    }

    /// The workspace of the tab that holds `pane`; the rail's diff is in none.
    pub(super) fn pane_space(&self, pane: PaneId) -> Option<&Owner> {
        if pane == super::rail_review::RAIL {
            return Some(self.rail_space());
        }
        let tab = self.tab_of(pane)?;
        self.tabs.iter().find(|open| open.id == tab).map(|open| &open.space)
    }

    /// A key of the focused viewer `id`: `V`, a move of its selection, Esc,
    /// `c`, `d` `c`. `None`: not a comment's key.
    pub(super) fn viewer_comment_key(&mut self, id: PaneId, key: &str) -> Option<Vec<Effect>> {
        let characters = self.diff_picked(id);
        let view = self.viewers.get_mut(&id).filter(|view| view.selectable())?;
        let last = view.rows().saturating_sub(1);
        if std::mem::take(&mut view.delete) && key == "c" {
            let gone = self.selected_comment(id).map(|c| c.id);
            self.viewers.get_mut(&id)?.select = None;
            let mut effects = Vec::new();
            if let Some(gone) = gone {
                self.thread_act(id, gone, super::threads::ThreadAct::Close, &mut effects);
            }
            return Some(effects);
        }
        // With a caret vim's `V`, Esc, `o` and moves pick the rows.
        if view.caret.is_some() && !matches!(key, "c" | "d") {
            return None;
        }
        let mut effects = Vec::new();
        match (key, view.select) {
            ("d", None) if view.thread.is_some() => view.delete = true,
            // Characters picked (`v`, a drag): their lines.
            ("c", None) if let Some(rows) = characters => {
                (view.select, view.pending) = (Some(rows), vim::Keys::default());
                effects = self.comment_open(id, false);
            }
            ("V", Some(_)) => view.select = None,
            ("V", None) => {
                let at = view.here().min(last);
                (view.select, view.pending) = (Some([at, at]), vim::Keys::default());
            }
            ("escape", Some(_)) => (view.select, view.pending) = (None, vim::Keys::default()),
            ("d", Some(_)) => view.delete = true,
            // Vim's `o`: the other end moves next.
            ("o", Some([anchor, cursor])) => view.select = Some([cursor, anchor]),
            ("c", Some(_)) => effects = self.comment_open(id, false),
            ("c", None) if let Some(rows) = view.change_rows() => {
                (view.select, view.pending) = (Some(rows), vim::Keys::default());
                // One on a part of it stays as it is.
                let old = self.selected_comment(id).filter(|c| c.rows == rows).map(|c| c.id);
                effects = self.comment_write(id, false, old);
            }
            // `gb`, `gw`, `gs` and `gp` leave the thread in focus: not yet known.
            ("g", Some(_)) if view.thread.is_some() && !view.pending.after_g() => return None,
            // A thread in focus is left by a move, never extended from.
            (_, Some(_)) if view.thread.is_some() => {
                (view.select, view.thread) = (None, None);
                return None;
            }
            (_, Some([anchor, cursor])) => match view.pending.press(key) {
                Press::Move { motion, count } => {
                    // Folded lines are stepped over as the one row they show as; a line named is the file's.
                    let folds = Insets::default().folding(view.insets.folds().to_vec());
                    let to = match (motion, count) {
                        (Motion::Top | Motion::Bottom, _) => vim::moved(motion, count, cursor, last, view.page),
                        _ => {
                            let [at, end] = [cursor, last].map(|row| folds.shown(row));
                            folds.row(vim::moved(motion, count, at, end, view.page))
                        }
                    };
                    // On those that end the file, all of them.
                    let ends = folds.fold_of(to).is_some_and(|[_, end]| end == last && to > cursor);
                    let cursor = if ends { last } else { to };
                    (view.select, view.change) = (Some([anchor, cursor]), None);
                    // The cursor stays on show.
                    if let Some(top) = view.follow(cursor, [0, 0]) {
                        effects.push(Effect::ViewerScroll { pane: id, top });
                    }
                }
                Press::Pending | Press::Cleared => {}
                Press::Unbound => return None,
            },
            _ => return None,
        }
        Some(effects)
    }

    /// True if `key` is a comment's in `view`, as `viewer_comment_key` takes it.
    pub(super) fn viewer_comment_takes(view: &Viewer, key: &str) -> bool {
        view.selectable()
            && match view.select {
                None => key == "V" || (key == "c" && view.change_rows().is_some()),
                Some(_) => matches!(key, "V" | "escape" | "c" | "d" | "o") || view.pending.takes(key),
            }
    }

    /// `c` over a selection, or at the change gone to: a field for its comment, the last words of the one it overlaps written
    /// again, or answered once those are sent. By `line`, `gm`'s and the bubble's: on its rows.
    pub(super) fn comment_open(&mut self, id: PaneId, line: bool) -> Vec<Effect> {
        let old = self.selected_comment(id).map(|c| c.id);
        self.comment_write(id, line, old)
    }

    /// As `comment_open`: `old` written again or answered, else a new one.
    fn comment_write(&mut self, id: PaneId, line: bool, old: Option<u32>) -> Vec<Effect> {
        let mut old = self.diff_comments.iter().find(|c| Some(c.id) == old);
        // A pull request's: gone to; from there, or over picked rows, a comment of the user's own.
        if let Some(c) = old.filter(|c| c.github.is_some()) {
            if line && self.focused_thread(id).map(|on| on.id) != Some(c.id) {
                let thread = c.id;
                self.thread_focus(id, thread);
                return Vec::new();
            }
            old = None;
        }
        if old.is_some_and(|c| self.being_posted(c)) {
            return Vec::new();
        }
        if let Some(c) = old.filter(|c| c.sent == c.said.len()) {
            let (thread, mut effects) = (c.id, Vec::new());
            self.thread_act(id, thread, super::threads::ThreadAct::Reply, &mut effects);
            return effects;
        }
        let (comment, words) = old.map_or((None, ""), |c| (Some(c.id), c.said.last().map_or("", String::as_str)));
        let (text, to) = (Field::lines_of(words, MAX_COMMENT), old.map_or(Audience::Agent, |c| c.to));
        let on = old.filter(|_| line).map(|c| c.rows);
        if let Some(view) = self.viewers.get_mut(&id).filter(|_| on.is_some()) {
            view.select = on;
        }
        let Some(rows) = self.viewers.get(&id).and_then(Viewer::selected) else { return Vec::new() };
        if !self.comment_may_start(id) {
            return Vec::new();
        }
        self.comment_quote = None;
        self.inline_input =
            Some(InlineInput::Comment { pane: id, comment, reply: false, to, pr: None, tall: false, text });
        let typed = self.typed_comment(id).map(|typed| typed.id);
        if let Some(view) = self.viewers.get_mut(&id) {
            view.reveal = typed;
        }
        vec![Effect::CommentQuote { pane: id, rows }]
    }

    /// Viewer `pane`'s comments looked for again, and where the one typed there could be posted.
    pub(super) fn comments_find(&self, pane: PaneId, effects: &mut Vec<Effect>) {
        effects.push(Effect::CommentsAnchor { pane });
        let quote = self.comment_quote.as_ref().filter(|quote| quote.pane == pane);
        effects.extend(quote.map(|quote| Effect::CommentQuote { pane, rows: quote.rows }));
    }

    /// The shell's quote of `rows` in viewer `pane`, for the comment being written there.
    pub(super) fn comment_quote(
        &mut self,
        pane: PaneId,
        rows: [u32; 2],
        quote: Vec<String>,
        lines: Option<[u32; 2]>,
        on: Option<On>,
    ) {
        let writing = matches!(&self.inline_input, Some(InlineInput::Comment { pane: on, .. }) if *on == pane);
        let picked = self.viewers.get(&pane).and_then(Viewer::selected) == Some(rows);
        // At most a row each, of at most a comment's length: never more of the file than it shows.
        let fits = quote.len() as u64 == u64::from(rows[1] - rows[0]) + 1;
        let spots = self.comment_spots(pane, on.as_ref());
        let on = spots.first().filter(|spot| fits && spot.lines.is_some()).map(|spot| spot.of.clone());
        // Asked again: who it is for is the user's by now.
        let again = self.comment_quote.as_ref().is_some_and(|quote| (quote.pane, quote.rows) == (pane, rows));
        let first = !again && on.as_ref().is_some_and(|of| self.posts_first(pane, of));
        let old = self.typed_on().and_then(|id| self.diff_comments.iter().find(|c| c.id == id));
        let (new, stays) = (old.is_none(), old.is_some_and(|c| !c.moves_to(rows)));
        let was = old.filter(|c| c.for_pr()).and_then(|c| Some(c.spot.as_ref()?.of.number));
        let has = |number: &u32| spots.iter().any(|spot| spot.lines.is_some() && spot.of.number == *number);
        if let Some(InlineInput::Comment { to, pr, .. }) =
            self.inline_input.as_mut().filter(|_| writing && picked && !stays)
        {
            // The one picked, while its lines are in these.
            *pr = pr.or(was).filter(has);
            if new && first {
                *to = Audience::Pr;
            } else if on.is_none() && *to == Audience::Pr {
                // Written up (`gp`), or again, but its rows are not the pull request's alone.
                *to = Audience::Me;
            }
        }
        if writing && picked && fits {
            let quote = quote.iter().map(|row| quoted(row)).collect();
            self.comment_quote = Some(Quote { pane, rows, quote, lines, spots });
        }
    }

    /// Where viewer `pane`'s comments are now that its file was read again.
    pub(super) fn comments_anchored(&mut self, pane: PaneId, moved: Vec<Anchored>) {
        let ids: Vec<u32> = self.viewer_comments(pane).iter().map(|c| c.id).collect();
        let rows = self.viewers.get(&pane).map_or(0, Viewer::rows);
        let place = self.comment_place(pane);
        for to in moved.into_iter().filter(|to| ids.contains(&to.id)) {
            let spots = self.comment_spots(pane, to.on.as_ref());
            let Some(c) = self.diff_comments.iter_mut().find(|c| c.id == to.id) else { continue };
            match to.rows.filter(|[a, b]| a <= b && *b < rows) {
                Some(at) => {
                    (c.rows, c.lines, c.outdated) = (at, to.lines, false);
                    if c.quote.is_empty() {
                        c.quote = to.quote.iter().map(|row| quoted(row)).collect();
                    }
                }
                // A tour's line the diff has not: its words at the top, never lost.
                None if rows > 0 && c.rows[0] == u32::MAX => (c.rows, c.outdated) = ([0, 0], true),
                // Where it was, or the end of a file now shorter.
                None if rows > 0 => (c.rows, c.outdated) = (c.rows.map(|row| row.min(rows - 1)), true),
                None => c.outdated = true,
            }
            (c.spot, c.spots) = c.found_at(spots);
            // A pull request's is on whichever view of it shows.
            if let Some(place) = place.as_ref().filter(|_| c.for_pr()) {
                (c.path, c.shown) = (place.path.clone(), place.shown.clone());
                (c.base, c.compared) = (place.base.clone(), place.compared.clone());
            }
        }
    }

    /// `file` edited: its comments go with their lines, quoting them as they are now. One whose lines
    /// were all taken out is outdated; undo puts each back as it was.
    pub(super) fn comments_moved(&mut self, file: &str, splices: &[Splice]) {
        let panes = self.viewers.iter().filter(|(_, view)| view.file.as_deref() == Some(file) && !view.diff);
        let ids: Vec<u32> = panes.flat_map(|(pane, _)| self.viewer_comments(*pane)).map(|c| c.id).collect();
        let Some(doc) = self.buffers.get_mut(file) else { return };
        let (buffer, before, step) = (&doc.buffer, doc.step, doc.buffer.top());
        doc.step = step;
        let lines = super::editing::counted(buffer);
        let quoted = |[a, b]: [u32; 2]| -> Vec<String> { (a..=b).map(|n| quoted(buffer.line(n as usize))).collect() };
        for c in self.diff_comments.iter_mut().filter(|c| ids.contains(&c.id)) {
            let was = (c.rows, c.outdated);
            if let Some((rows, outdated)) = doc.marks.get(&(step, c.id)).copied().filter(|_| step != before) {
                (c.rows, c.outdated) = (rows, outdated);
                if !outdated && !c.quote.is_empty() {
                    c.quote = quoted(rows);
                }
            } else {
                let (moved, touched) = moved_rows(splices, c.rows);
                if touched && step != before {
                    doc.marks.insert((before, c.id), was);
                }
                // Given way with other lines (their text taken): where it is in what came.
                let found = |[a, b]: [u32; 2]| {
                    let rows: Vec<String> = quoted([a, b]);
                    let at = anchor(&c.quote, &rows, c.rows.map(|row| row.saturating_sub(a)))?;
                    Some(at.map(|row| row + a))
                };
                let moved = moved.or_else(|row| match splices {
                    [one] if !c.outdated && !c.quote.is_empty() => found(one.lines()).ok_or(row),
                    _ => Err(row),
                });
                match moved.map(|[a, b]| [a, b.min(lines.saturating_sub(1))]) {
                    Ok([a, b]) if a <= b => {
                        c.rows = [a, b];
                        match splices {
                            _ if !touched || c.outdated || c.quote.is_empty() => {}
                            // Typing in it: that line alone, however many it is on.
                            [one] if one.level() && c.quote.len() as u32 == b - a + 1 => {
                                let [from, to] = one.lines();
                                for n in from.max(a)..=to.min(b) {
                                    c.quote[(n - a) as usize] = quoted([n, n]).remove(0);
                                }
                            }
                            _ => c.quote = quoted([a, b]),
                        }
                    }
                    Ok([row, _]) | Err(row) => {
                        let row = row.min(lines.saturating_sub(1));
                        (c.rows, c.outdated) = ([row, row], true);
                    }
                }
            }
            c.lines = Some(c.rows.map(|row| row + 1));
        }
    }

    /// ↵ in a comment's field: kept on the selection (`comment`'s last words replaced, or answered),
    /// or with no words, those deleted.
    pub(crate) fn comment_keep(
        &mut self,
        pane: PaneId,
        comment: Option<u32>,
        reply: bool,
        (to, pr): (Audience, Option<u32>),
        words: &str,
    ) {
        self.inline_input = None;
        let text = words.trim();
        if let Some(id) = comment.filter(|id| self.diff_comments.iter().any(|c| c.id == *id && c.github.is_some())) {
            self.reply_keep(id, text);
            return self.thread_kept(pane, id);
        }
        let old = comment.and_then(|id| self.diff_comments.iter_mut().find(|c| c.id == id));
        // A thread's answer: its rows and its first words stay.
        if let Some(c) = old.filter(|c| reply || c.said.len() > 1 || c.sent > 0) {
            // Sent meanwhile: an answer.
            if !reply && c.sent < c.said.len() {
                c.said.pop();
            }
            if !text.is_empty() {
                c.said.push(text.into());
            }
            if !c.shared() {
                c.keep_for(to, pr);
            }
            let id = c.id;
            return self.thread_kept(pane, id);
        }
        let picked = self.viewers.get(&pane).and_then(Viewer::selected);
        let quoted = self.comment_quote.take().filter(|q| q.pane == pane && Some(q.rows) == picked);
        // Written again where it is: its lines and their quote stay.
        let again = comment.and_then(|id| self.diff_comments.iter_mut().find(|c| c.id == id));
        let stays = |c: &DiffComment| quoted.as_ref().is_none_or(|q| !c.moves_to(q.rows));
        if let Some(c) = again.filter(|c| !text.is_empty() && stays(c)) {
            c.said = vec![text.into()];
            c.keep_for(to, pr);
            let id = c.id;
            return self.thread_kept(pane, id);
        }
        let Some(rows) = picked else { return };
        let Some(place) = self.comment_place(pane) else { return };
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        view.select = None;
        self.diff_comments.retain(|c| Some(c.id) != comment);
        if text.is_empty() {
            return;
        }
        self.next_comment += 1;
        let id = comment.unwrap_or(self.next_comment);
        let (quote, lines, spots) = quoted.map_or_else(Default::default, |q| (q.quote, q.lines, q.spots));
        let (said, spot) = (vec![text.into()], spots.first().cloned());
        let mut c = DiffComment { id, rows, said, to, quote, lines, spot, spots, ..place };
        c.keep_for(to, pr);
        self.diff_comments.push(c);
        self.thread_kept(pane, id);
    }

    /// A comment with no rows or words yet, on what viewer `pane` shows.
    pub(crate) fn comment_place(&self, pane: PaneId) -> Option<DiffComment> {
        let (view, path) = (self.viewers.get(&pane)?, self.file_path(pane)?);
        // The agent reads it by its place in the checkout.
        let file = std::path::Path::new(&path);
        let repo = || self.repos.iter().map(|repo| repo.path.clone()).find(|repo| file.starts_with(repo));
        let root = view.base.as_ref().map(|base| base.root.clone()).or_else(repo);
        // One of the branch's own commits is in the checkout.
        let own = view.base.as_ref().is_some_and(|base| {
            let change = self.changes.get(&base.root).filter(|change| change.head.is_none());
            let commits = change.and_then(|change| change.commits.as_ref()).map_or(&[][..], |(commits, _)| commits);
            commits.iter().any(|commit| base.head.as_ref() == Some(&commit.id) && base.base == commit.parent)
        });
        let base = base(view);
        Some(DiffComment {
            id: 0,
            space: self.pane_space(pane)?.clone(),
            shown: crate::diff::shown_path(&path, root.as_deref()),
            path,
            diff: view.diff,
            base: if own { rows_of(&base).map(String::from) } else { base },
            compared: view.base.clone(),
            rows: [0, 0],
            said: Vec::new(),
            sent: 0,
            agents: Vec::new(),
            asked: None,
            to: Audience::Agent,
            folded: false,
            quote: Vec::new(),
            lines: None,
            outdated: false,
            tour: false,
            github: None,
            spot: None,
            spots: Vec::new(),
        })
    }

    /// `]n` or `[n`: the next comment after the selection (else from the change gone to, or the top), or the one before,
    /// selected and on show; `count` of them on, or the last there is. With a caret (vim's), from its line, and it goes there instead.
    /// Past the file's last, or before its first: the user's next in another file (`comment_across`).
    pub(super) fn comment_step(&mut self, id: PaneId, forward: bool, count: u32) -> Vec<Effect> {
        let Some(view) = self.viewers.get(&id) else { return Vec::new() };
        let comments = self.drawn_comments(id);
        // From the thread in focus, by its place: others may start on its row.
        let focused = self.focused_thread(id).and_then(|on| comments.iter().position(|c| c.id == on.id));
        // A diff opens with its caret on a change: a comment there is still the next.
        let picked = |row| (row, !view.diff || view.select.is_some());
        let (at, picked) = self.viewer_on(id).map_or((view.here(), false), picked);
        let next = comments.partition_point(|c| c.rows[0] < at || (picked && c.rows[0] == at));
        let before = comments.partition_point(|c| c.rows[0] < at);
        let count = count.max(1) as usize;
        let to = match forward {
            true => comments
                .get(focused.map_or(next, |on| on + 1)..)
                .filter(|on| !on.is_empty())
                .map(|on| on[(count - 1).min(on.len() - 1)]),
            false => comments
                .get(..focused.unwrap_or(before))
                .filter(|on| !on.is_empty())
                .map(|on| on[on.len().saturating_sub(count)]),
        };
        let Some(comment) = to.map(|c| c.id) else {
            let mut effects = Vec::new();
            self.comment_across(id, forward, &mut effects);
            return effects;
        };
        self.comment_show(id, comment).into_iter().collect()
    }

    /// The user's own comments in `space`, whoever they are for, by file and row: what `]n` goes through.
    fn own_comments(&self, space: &Owner) -> Vec<&DiffComment> {
        // One on a file itself only with vim's keys: without them, `]n` there is text.
        let mine = |c: &DiffComment| c.github.is_none() && !c.tour && !c.said.is_empty() && (c.diff || self.vim);
        let own = |c: &&DiffComment| c.space == *space && mine(c);
        let mut on: Vec<_> = self.diff_comments.iter().filter(own).collect();
        on.sort_by(|a, b| (a.place(), a.rows).cmp(&(b.place(), b.rows)));
        on
    }

    /// Which of the user's comments in its workspace `c` is, from 1, and of how many, if there are more.
    pub fn comment_place_of(&self, c: &DiffComment) -> Option<(usize, usize)> {
        let own = self.own_comments(&c.space);
        let at = own.iter().position(|on| on.id == c.id)?;
        (own.len() > 1).then_some((at + 1, own.len()))
    }

    /// Viewer `id` shows a diff as comment `c`'s, of this file or another: from the same base of the same checkout,
    /// or of its pull request.
    fn same_change(&self, id: PaneId, c: &DiffComment) -> bool {
        let Some(view) = self.viewers.get(&id).filter(|view| view.diff && c.diff) else { return false };
        // Another checkout's is not read from this one.
        let root = view.base.as_ref().map(|base| base.root.trim_end_matches('/'));
        if root.is_some() && root != c.root() {
            return false;
        }
        // With commits not pushed, the diff is no pull request's: by its base then.
        let prs = self.viewer_prs(id);
        match c.spot.as_ref().filter(|_| c.for_pr() && !prs.is_empty()) {
            Some(spot) => prs.iter().any(|of| same_pr(&spot.of, of)),
            None => rows_of(&c.base) == rows_of(&base(view)),
        }
    }

    /// The user's nearest comment in a file after viewer `id`'s (or before): in the viewer on show that has
    /// it, else that file or diff in this one's place, or beside it.
    fn comment_across(&mut self, id: PaneId, forward: bool, effects: &mut Vec<Effect>) {
        let (Some(view), Some(path), Some(space)) = (self.viewers.get(&id), self.file_path(id), self.pane_space(id))
        else {
            return;
        };
        let rail = id == super::rail_review::RAIL;
        let base = base(view);
        let own = self.own_comments(space);
        let next = |at: usize| if forward { own.get(at + 1) } else { own.get(at.checked_sub(1)?) };
        // Still on its way to one: on from that, in the same file or not.
        let coming = view.landing.filter(|landing| landing.at.is_none());
        let coming = coming.and_then(|on| own.iter().position(|c| c.id == on.comment));
        if let Some((to, at)) = coming.and_then(|at| Some((next(at)?, own[at])))
            && to.place() == at.place()
        {
            let landing = Landing { comment: to.id, asked: true, at: None };
            self.viewers.entry(id).and_modify(|view| view.landing = Some(landing));
            return;
        }
        let here = coming.map_or((path.as_str(), view.diff, base.as_deref()), |at| own[at].place());
        let here_all: Vec<u32> = self.viewer_comments(id).iter().map(|c| c.id).collect();
        let shown = |c: &DiffComment| {
            let has = |pane: &PaneId| {
                self.viewer(*pane).is_some_and(Viewer::selectable)
                    && self.drawn_comments(*pane).iter().any(|on| on.id == c.id)
            };
            self.shown_panes().into_iter().filter(|_| !rail).find(has)
        };
        let opens = |c: &DiffComment| match rail {
            true => self.same_change(id, c) && self.rail_lists(&c.path),
            false => {
                !c.diff || self.same_change(id, c) || c.base.is_none() || c.reopens().is_some() || shown(c).is_some()
            }
        };
        let past = |c: &DiffComment| if forward { c.place() > here } else { c.place() < here };
        let mut others = own.iter().filter(|c| past(c) && !here_all.contains(&c.id) && opens(c));
        let Some(to) = (if forward { others.next() } else { others.next_back() }) else { return };
        let (comment, file) = (to.id, to.path.clone());
        if let Some(pane) = shown(to) {
            self.focus(pane, effects);
            effects.extend(self.comment_show(pane, comment));
            return;
        }
        // From the viewer that opened this one, if any: the two take turns, no pane is added for each.
        let from = view.opener.filter(|by| self.viewers.contains_key(by) && self.tab_of(*by) == self.tab_of(id));
        let from = from.unwrap_or(id);
        let turns = [id, from].into_iter().find(|on| self.same_change(*on, to));
        let (base, renamed) = (to.reopens(), to.compared.as_ref().and_then(|base| base.from.clone()));
        let on = if rail {
            self.rail_turn(&file, renamed).then_some(id)
        } else if let Some(on) = turns {
            self.diff_turn(on, file, renamed, effects)
        } else if to.diff {
            self.open_diff(file, Some(from), base, effects);
            self.focused
        } else {
            // At its lines: a page drawn from markdown shows its source.
            let at = crate::viewer::Lines::new(to.rows[0] + 1, to.rows[1] + 1);
            self.open_file(file.clone(), crate::Axis::Right, Some(from), true, at, false, effects);
            self.viewer_of(&file, from)
        };
        let Some(on) = on else { return };
        if self.focused != Some(on) && !rail {
            self.focus(on, effects);
        }
        if let Some(view) = self.viewers.get_mut(&on) {
            (view.landing, view.marked) = (Some(Landing { comment, asked: true, at: None }), None);
        }
    }

    /// After every step: the comment `]n` opened a file for in focus, once that is read, and again as its
    /// lines are found or its text comes; the user's next act ends that.
    pub(super) fn settle_landing(&mut self, by_user: bool, effects: &mut Vec<Effect>) {
        let going = self.viewers.iter().filter_map(|(id, view)| Some((*id, view.landing?)));
        for (id, landing) in going.collect::<Vec<_>>() {
            let on = |c: &&&DiffComment| c.id == landing.comment;
            let rows = self.drawn_comments(id).iter().find(on).map(|c| c.rows);
            let now = rows.map(|rows| (rows, self.viewer_buffer(id).is_some()));
            // Half of another `]n` is not an act yet.
            let typing = self.viewers.get(&id).is_some_and(|view| view.bracket.is_some() || view.vim_waits());
            let ends = by_user && !landing.asked && !typing;
            // Between the two keys of the next `]n` it waits: going there drops the first.
            let now = now.filter(|_| !typing);
            if !ends && now.is_some() && now != landing.at {
                effects.extend(self.comment_show(id, landing.comment));
            }
            if let Some(view) = self.viewers.get_mut(&id) {
                view.landing = (!ends).then_some(Landing { asked: false, at: now.or(landing.at), ..landing });
            }
        }
    }

    /// Comment `comment` of viewer `id` in focus, its lines and words on show.
    pub(super) fn comment_show(&mut self, id: PaneId, comment: u32) -> Option<Effect> {
        let (rows, tour) = self.diff_comments.iter().find(|c| c.id == comment).map(|c| (c.rows, c.tour))?;
        self.thread_focus(id, comment);
        let [lead, _] = self.viewer_clear(id);
        let view = self.viewers.get_mut(&id)?;
        // Its words too, clear of the foot; with no room for its lines and them, from its last line. A
        // caret is on its first: that shows, clear of the edge.
        let [first, line] = rows.map(|row| view.insets.shown(row));
        let last = view.insets.span(comment).map_or(line, |[_, last]| last);
        let clear = view.clear();
        let caret = view.caret.is_some();
        // A tour's stop: some of the code before it too.
        let start = first.saturating_sub(if caret {
            lead
        } else if tour {
            CONTEXT
        } else {
            0
        });
        if start < view.top || last >= view.top.saturating_add(clear) {
            // A stop's is one line, also in a view just opened, not measured yet.
            let to = if caret || tour || line - first + 1 < clear { start } else { line };
            view.top = view.most.map_or(to, |most| to.min(most));
            return Some(Effect::ViewerScroll { pane: id, top: view.top });
        }
        None
    }

    /// The conversation the workspace on show's comments go to: its session's, or its front
    /// task's, while its agent runs. A watched or ended one takes none.
    pub(super) fn comments_agent(&self) -> Option<Subject> {
        self.space_agent(self.comments_space())
    }

    /// The agent of workspace `space`, if it takes a message.
    pub(super) fn space_agent(&self, space: &Owner) -> Option<Subject> {
        let subject = match space.clone() {
            Owner::Session { runner, id } => Subject::Session { runner, id },
            space => Subject::Task(self.front(&space)?),
        };
        let writable = self.chat(&subject).is_some_and(|chat| chat.transcript.live && !chat.transcript.watched);
        (writable && self.talk_live(&subject)).then_some(subject)
    }

    /// `to` has ottospace's task tools: not a session's agent, nor a worker's.
    pub(super) fn has_tools(&self, to: &Subject) -> bool {
        to.task().is_some() && !self.on_worker(to)
    }

    /// ⌘↵ is Send's: a viewer has the keyboard, and the workspace has comments. Not while one is typed.
    pub fn comments_send_takes(&self) -> bool {
        self.keyboard_viewer().is_some() && !self.edits_comment() && !self.space_comments().is_empty()
    }

    /// ⌘↵ in a viewer or a comment's field there: the one typed alone, else all of them.
    pub fn comments_go(&self) -> Option<super::Action> {
        if self.comment_field().is_some() {
            return Some(super::Action::DiffCommentNow);
        }
        self.comments_send_takes().then_some(super::Action::DiffCommentsSend)
    }

    /// The viewer whose comment's field has the keyboard. Not the other window's, left half typed, nor
    /// one typed in the editor: its words are not back in the field yet.
    fn comment_field(&self) -> Option<PaneId> {
        let Some(InlineInput::Comment { pane, .. }) = self.inline_input else { return None };
        let here = (pane == super::rail_review::RAIL) == self.rail_keys();
        (here && !self.edits_comment()).then_some(pane)
    }

    /// ⌘↵ in a comment's field: kept, and sent alone if it is the agent's.
    pub(super) fn comment_now(&mut self, effects: &mut Vec<Effect>) {
        let Some(typed) = self.comment_field().and_then(|pane| self.typed_comment(pane)) else { return };
        let said = self.inline_input.as_ref().is_some_and(|input| !input.text().text().trim().is_empty());
        self.inline_submit(effects);
        // No words: what its thread kept before still waits.
        if said {
            self.comments_give(&[typed.id], effects);
        }
    }

    /// ⌘↵ in the field in viewer `pane` goes to an agent (else the new-task box): what the field says.
    pub fn typed_reaches_agent(&self, pane: PaneId) -> bool {
        let diff = self.viewers.get(&pane).is_some_and(|view| view.diff);
        let saved = match self.pane(pane).map(|p| &p.kind) {
            Some(Kind::File { path }) => self.saved_agent_at(path, diff),
            _ => None,
        };
        self.comments_agent().is_some() && saved.is_none()
    }

    /// Send goes to an agent (else the new-task box): what the tray's button says.
    pub fn comments_reach_agent(&self) -> bool {
        self.comments_agent().is_some() && self.comments_agent_file(&self.space_comments()).is_none()
    }

    /// ⌘↵ or the tray's Send: the workspace's comments in one message to its agent, queued while
    /// it works; with no agent there, the new-task box with them. Sent, each stays until closed.
    pub(super) fn comments_send(&mut self, effects: &mut Vec<Effect>) {
        let all: Vec<u32> = self.space_comments().iter().map(|c| c.id).collect();
        self.comments_give(&all, effects);
    }

    /// Those of `ids` not sent yet, as `comments_send` says.
    fn comments_give(&mut self, ids: &[u32], effects: &mut Vec<Effect>) {
        let comments: Vec<_> = self.space_comments().into_iter().filter(|c| ids.contains(&c.id)).collect();
        if comments.is_empty() {
            return;
        }
        let agent = self.comments_agent();
        // On one agent's file (its ✎, `AgentOpen`): the box for its draft, the comments its line.
        let draft = self.comments_agent_file(&comments);
        // A session's agent, and a worker's, has no `comment_reply`.
        let answers = draft.is_some() || agent.as_ref().is_none_or(|to| self.has_tools(to));
        let (text, n) = (message(&comments, answers), comments.len());
        let space = self.comments_space().clone();
        let asked = agent.as_ref().and_then(Subject::task);
        match agent.filter(|_| draft.is_none()) {
            Some(subject) => {
                if !self.send_message(&subject, text, effects) {
                    return;
                }
                let to = self.named(&subject);
                let said = format!("{} sent to {to}", counted(n));
                effects.push(Effect::Told { text: said });
            }
            // The box holds one draft, of at most `MAX_PROMPT`: never one replaced or cut.
            None if self.compose.is_some() => {
                return effects.push(Effect::Notice { text: BOX_OPEN.into() });
            }
            None if text.chars().count() > crate::tasks::MAX_PROMPT => {
                return effects.push(Effect::Notice { text: TOO_LONG.into() });
            }
            None => {
                let waiting = comments.iter().map(|c| (c.id, c.said.len())).collect();
                self.open_box(text, false, effects);
                if draft.is_some() {
                    self.compose_agent = draft;
                }
                self.compose_comments = waiting;
                return;
            }
        }
        for c in self.diff_comments.iter_mut().filter(|c| c.space == space && c.waits() && ids.contains(&c.id)) {
            (c.sent, c.asked) = (c.said.len(), asked);
        }
    }

    /// `comment_reply` from task `task`'s agent: why comment `id` takes no `words` of its, if it does not.
    pub fn comment_unanswerable(&self, task: TaskId, id: u32, words: &str) -> Option<&'static str> {
        // The user's words among those sent: a tour's stop has the agent's alone.
        let on = self.diff_comments.iter().any(|c| c.id == id && c.asked == Some(task) && c.sent > c.agents.len());
        match clean(words).trim() {
            _ if !on => Some(NOT_ASKED),
            "" => Some("a reply needs its text"),
            words if words.chars().count() > MAX_COMMENT => Some("a reply is at most 4000 characters"),
            _ => None,
        }
    }

    /// The agent's answer, after what it was sent: the user's words not sent yet stay last.
    pub(super) fn comment_reply(&mut self, task: TaskId, id: u32, words: &str) {
        if self.comment_unanswerable(task, id, words).is_some() {
            return;
        }
        let Some(c) = self.diff_comments.iter_mut().find(|c| c.id == id) else { return };
        c.said.insert(c.sent, clean(words).trim().into());
        c.agents.push(c.sent);
        c.sent += 1;
        // The new-task box counts the words it holds, put aside or not.
        let count = |comments: &mut Vec<(u32, usize)>| {
            comments.iter_mut().filter(|(on, _)| *on == id).for_each(|(_, said)| *said += 1);
        };
        count(&mut self.compose_comments);
        let mut kept = self.compose_kept.as_mut();
        while let Some(draft) = kept {
            count(&mut draft.comments);
            kept = draft.under.as_deref_mut();
        }
    }

    /// The box holding `boxed` was submitted with `line`: those whose words it still has are sent.
    /// Still open (a time that has passed), it holds them on. `task`: the one it filed.
    pub(super) fn comments_boxed(&mut self, boxed: Vec<(u32, usize)>, line: &str, task: Option<TaskId>) {
        if self.compose.is_some() {
            self.compose_comments = boxed;
            return;
        }
        for (id, said) in boxed {
            let Some(c) = self.diff_comments.iter_mut().find(|c| c.id == id) else { continue };
            let said = said.min(c.said.len());
            if said > c.sent && c.said[c.sent..said].iter().all(|words| line.contains(words.as_str())) {
                // Its number cut from the line, no one can answer it.
                (c.to, c.sent, c.asked) = (Audience::Agent, said, task.filter(|_| line.contains(&number(id))));
            }
        }
    }

    /// The saved agent whose file `path` is, open as itself.
    fn saved_agent_at(&self, path: &str, diff: bool) -> Option<String> {
        let file = path.strip_prefix(self.agents_dir.as_deref()?)?.strip_prefix('/').filter(|_| !diff)?;
        self.saved_agents.iter().find(|saved| saved.file == file).map(|saved| saved.name.clone())
    }

    /// The saved agent whose file every comment is on: its name, for its draft.
    fn comments_agent_file(&self, comments: &[&DiffComment]) -> Option<String> {
        let name = |c: &DiffComment| self.saved_agent_at(&c.path, c.diff);
        let first = name(comments.first()?)?;
        comments.iter().all(|c| name(c).as_deref() == Some(first.as_str())).then_some(first)
    }

    /// The tray's ×: what the workspace has not sent gone, Undo offered for a toast's while.
    pub(super) fn comments_discard(&mut self) {
        let space = self.comments_space().clone();
        let gone: Vec<_> = self.space_comments().into_iter().cloned().collect();
        // A thread sent before keeps what was.
        for c in self.diff_comments.iter_mut().filter(|c| c.space == space && c.waits()) {
            c.said.truncate(c.sent);
        }
        self.diff_comments.retain(|c| !c.said.is_empty());
        self.comments_stash(space, gone, Vec::new());
    }

    /// `comments`, gone or cut, as they were: Undo brings them back so.
    pub(super) fn comments_stash(&mut self, space: Owner, mut comments: Vec<DiffComment>, mut replies: Vec<Reply>) {
        if comments.is_empty() && replies.is_empty() {
            return;
        }
        // One Undo for all of a while: a thread with all each act took from it.
        if let Some(at) = self.comments_discarded.iter().position(|gone| gone.space == space) {
            let was = self.comments_discarded.remove(at);
            replies.extend(was.replies);
            for was in was.comments {
                match comments.iter_mut().find(|c| c.id == was.id) {
                    Some(c) => c.take_back(was),
                    None => comments.push(was),
                }
            }
        }
        let until = self.now.saturating_add(crate::tasks::NOTICE_MS);
        // A thread answered again since: the last answer alone.
        for at in (1..replies.len()).rev() {
            if replies[..at].iter().any(|on| on.thread == replies[at].thread) {
                replies.remove(at);
            }
        }
        let count = comments.len() + replies.len();
        self.comments_discarded.push(Discarded { space, count, comments, replies, until });
    }

    /// The tray's Undo: the workspace on show's comments discarded back.
    pub(super) fn comments_undo(&mut self, effects: &mut Vec<Effect>) {
        if let Some(at) = self.comments_discarded.iter().position(|gone| gone.space == *self.comments_space()) {
            let was = self.comments_discarded.remove(at);
            // Answered again since: that answer stays.
            for reply in was.replies {
                if !self.pr_replies.iter().any(|on| (&on.space, &on.thread) == (&reply.space, &reply.thread)) {
                    self.pr_replies.push(reply);
                }
            }
            self.redraw_replies();
            for was in was.comments {
                // Cut, not closed: what was answered or sent since stays.
                match self.diff_comments.iter_mut().find(|c| c.id == was.id) {
                    Some(c) => c.take_back(was),
                    None => self.diff_comments.push(was),
                }
            }
            self.comments_anchor_all(effects);
        }
    }

    /// The workspace on show's × a moment ago, while Undo brings it back.
    pub fn space_discarded(&self) -> Option<&Discarded> {
        self.comments_discarded.iter().find(|gone| gone.space == *self.comments_space())
    }

    /// Each viewer with comments found again by their quotes: a read may have come meanwhile
    /// (while discarded, or while one was written).
    pub(crate) fn comments_anchor_all(&self, effects: &mut Vec<Effect>) {
        for (&pane, view) in &self.viewers {
            // Also a diff with no rows: its comments may be on white space it hides.
            let hides = view.diff && view.read == crate::viewer::Read::NoChange;
            if (view.selectable() || hides) && self.anchors(pane) {
                effects.push(Effect::CommentsAnchor { pane });
            }
        }
    }

    /// Viewer `pane` has comments, or a pull request's threads, to find in what it read.
    pub(super) fn anchors(&self, pane: PaneId) -> bool {
        !self.viewer_comments(pane).is_empty() || self.viewer_pr_threads(pane).iter().any(|(_, all)| !all.is_empty())
    }

    /// Viewer `pane` read again with no rows (a diff now empty): its comments' rows are gone.
    pub(super) fn comments_emptied(&mut self, pane: PaneId) {
        let ids: Vec<u32> = self.viewer_comments(pane).iter().map(|c| c.id).collect();
        for c in self.diff_comments.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.outdated = true;
        }
    }

    pub(super) fn file_path(&self, pane: PaneId) -> Option<String> {
        match &self.pane(pane)?.kind {
            Kind::File { path } => Some(path.clone()),
            _ => None,
        }
    }

    /// A gone workspace's comments go with it; a comment's field with its pane's selection.
    pub(super) fn settle_diff_comments(&mut self, effects: &mut Vec<Effect>) {
        for view in self.viewers.values_mut() {
            let rows = view.rows();
            if !view.selectable() || view.select.is_some_and(|[a, b]| a.max(b) >= rows) {
                (view.select, view.delete) = (None, false);
            }
        }
        if let Some(InlineInput::Comment { pane, .. }) = &self.inline_input
            && (self.pane(*pane).is_none() || self.viewers.get(pane).is_none_or(|view| view.select.is_none()))
        {
            self.inline_input = None;
        }
        self.settle_editor(effects);
        // An editor's lines are picked for the comment being typed alone.
        let typing = self.inline_input.as_ref().and_then(|input| match input {
            InlineInput::Comment { pane, .. } => Some(*pane),
            _ => None,
        });
        for (_, view) in self.viewers.iter_mut().filter(|(pane, v)| v.types() && Some(**pane) != typing) {
            view.select = None;
        }
        let spaces = &self.spaces;
        self.diff_comments.retain(|c| spaces.iter().any(|space| space.of == c.space));
        // Each workspace's Undo lasts its while, shown or not, while the workspace is there.
        let now = self.now;
        self.comments_discarded.retain(|gone| now < gone.until && spaces.iter().any(|space| space.of == gone.space));
        if self
            .comment_quote
            .as_ref()
            .is_some_and(|q| !matches!(&self.inline_input, Some(InlineInput::Comment { pane, .. }) if *pane == q.pane))
        {
            self.comment_quote = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::diff_comments::{Base, DiffComment, NOT_CHECKED_OUT, PaneId};
    use super::{Anchored, anchor, message};
    use crate::edit::Edit;
    use crate::model::{Action, Effect, Model, Origin};
    use crate::talk::Subject;
    use crate::viewer::Read;

    /// A diff of 40 rows on show, 10 a page, focused.
    fn rows_40() -> Read {
        Read::Diff {
            rows: 40,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        }
    }

    fn read(m: &mut Model, pane: PaneId, path: &str, read: Read) {
        assert_eq!(m.file_path(pane).as_deref(), Some(path));
        m.update(Action::ViewerRead { pane, path: path.into(), read }.sent_by(Origin::System));
    }

    /// The user's comment `id`, on rows `rows` of `path` in `/r`, its diff or the file itself.
    fn kept(m: &mut Model, id: u32, path: &str, diff: bool, rows: [u32; 2]) {
        let c = DiffComment {
            id,
            rows,
            diff,
            path: format!("/r/{path}"),
            shown: path.into(),
            said: vec!["x".into()],
            ..m.comment_place(m.focused.unwrap()).unwrap()
        };
        m.diff_comments.push(c);
        m.next_comment = m.next_comment.max(id);
    }

    fn diff() -> (Model, u32) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
        read(&mut m, pane, "/r/a.rs", rows_40());
        m.update(Action::ViewerScrolled { pane, top: 0, most: 30, page: 10 }.sent_by(Origin::System));
        (m, pane)
    }

    fn keys(m: &mut Model, keys: &[&str]) {
        for key in keys {
            m.update(Action::ViewerKey { key: (*key).into() });
        }
    }

    fn write(m: &mut Model, words: &str) {
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
        m.update(Action::InlineSubmit);
    }

    /// Another pull request's diff is its own: its comment says the commit, not the checkout's rows.
    #[test]
    fn a_public_comment_is_found_only_where_nothing_else_reads_the_same() {
        let rows = |all: &str| all.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(super::anchor_alone(&rows("b c"), &rows("a b c d")), Some([1, 2]));
        assert_eq!(super::anchor_alone(&rows("}"), &rows("a } b }")), None);
        assert_eq!(super::anchor_alone(&rows("a"), &rows("b c")), None);
        assert_eq!(super::anchor_alone(&[], &rows("b c")), None);
    }

    #[test]
    fn another_commits_diff_keeps_and_says_its_commit() {
        let (mut m, pane) = diff();
        let head = Some("0123456789abcdef0123456789abcdef01234567".to_string());
        if let Some(view) = m.viewers.get_mut(&pane) {
            view.base = Some(crate::review::Base {
                root: "/r".into(),
                base: "main".into(),
                from: None,
                head,
                ..Default::default()
            });
        }
        keys(&mut m, &["V", "c"]);
        write(&mut m, "why");
        let [c] = m.viewer_comments(pane)[..] else { panic!("one comment") };
        assert_eq!(c.base.as_deref(), Some("main at 0123456, not checked out"));
        assert!(message(&[c], true).contains("(diff vs main at 0123456, not checked out)"));
        // Read from another copy of the branch since (Fetch stack): still on its rows; from another branch, not.
        for (base, there) in
            [("origin/main".into(), 1), (crate::review::ours_pr(&"9".repeat(40), "main"), 1), ("x".into(), 0)]
        {
            if let Some(from) = m.viewers.get_mut(&pane).and_then(|view| view.base.as_mut()) {
                from.base = base;
            }
            assert_eq!(m.viewer_comments(pane).len(), there);
        }
    }

    #[test]
    fn v_picks_rows_moves_extend_them_and_c_keeps_a_comment_on_them() {
        let (mut m, pane) = diff();
        keys(&mut m, &["j", "j", "V", "3", "j"]);
        assert_eq!(m.viewers[&pane].select, Some([2, 5]));
        keys(&mut m, &["c"]);
        write(&mut m, "  rename this  ");
        let [c] = m.viewer_comments(pane)[..] else { panic!("one comment") };
        assert_eq!((c.rows, c.said[0].as_str()), ([2, 5], "rename this"));
        assert_eq!(m.focused_thread(pane).map(|c| c.rows), Some([2, 5]), "kept, in focus");
        keys(&mut m, &["j"]);
        assert_eq!(m.viewers[&pane].select, None, "a move ends it");
    }

    /// `c` with none selected: on the change gone to whole, its first row alone when the page is too small.
    #[test]
    fn c_comments_on_the_change_gone_to() {
        for (page, rows) in [(20, [10, 14]), (3, [10, 10])] {
            let (mut m, pane) = diff();
            let view = m.viewers.get_mut(&pane).unwrap();
            (view.page, view.change) = (page, None);
            if let Read::Diff { hunks, ends, .. } = &mut view.read {
                (*hunks, *ends) = (vec![10], vec![14]);
            }
            assert!(!m.viewer_takes("c"), "none gone to");
            keys(&mut m, &["c"]);
            assert!(m.inline_input.is_none());
            keys(&mut m, &["]", "c"]);
            assert!(m.inline_input.is_none() && m.viewer_takes("c"), "`]c` only goes there");
            assert!(m.thread_keyed("c"), "the user's alone");
            keys(&mut m, &["]"]);
            assert!(!m.thread_keyed("c"), "`]c` is anyone's");
            keys(&mut m, &["c", "c"]);
            write(&mut m, "why");
            assert_eq!(m.viewer_comments(pane)[0].rows, rows);
        }
    }

    /// On to the next change, `c` is on that one, kept or cancelled before; a comment on a part of it stays.
    #[test]
    fn each_change_gets_its_own_comment() {
        let (mut m, pane) = diff();
        let view = m.viewers.get_mut(&pane).unwrap();
        if let Read::Diff { hunks, ends, .. } = &mut view.read {
            (*hunks, *ends) = (vec![2, 10, 20], vec![3, 14, 21]);
        }
        view.change = Some(2);
        keys(&mut m, &["c"]);
        write(&mut m, "one");
        keys(&mut m, &["]", "c", "V", "c"]);
        write(&mut m, "part");
        let part = m.viewer_comments(pane)[1].rows;
        keys(&mut m, &["]", "c", "[", "c", "c"]);
        write(&mut m, "whole");
        keys(&mut m, &["]", "c", "c"]);
        m.update(Action::InlineCancel);
        keys(&mut m, &["[", "c", "c"]);
        m.update(Action::InlineCancel);
        let mut rows: Vec<_> = m.viewer_comments(pane).iter().map(|c| (c.rows, c.said.clone())).collect();
        rows.sort();
        let said = |rows, words: &str| (rows, vec![words.to_string()]);
        let mut want = vec![said([2, 3], "one"), said(part, "part"), said([10, 14], "whole")];
        want.sort();
        assert_eq!(rows, want);
    }

    #[test]
    fn the_cursor_stays_on_show_and_esc_ends_the_selection() {
        let (mut m, pane) = diff();
        keys(&mut m, &["V", "1", "5", "j"]);
        assert_eq!((m.viewers[&pane].select, m.viewers[&pane].top), (Some([0, 15]), 6));
        keys(&mut m, &["o", "3", "j"]);
        assert_eq!(m.viewers[&pane].selected(), Some([3, 15]), "o: the start moves");
        keys(&mut m, &["3", "escape"]);
        assert_eq!(m.viewers[&pane].select, None, "with a count typed too");
    }

    #[test]
    fn bracket_n_goes_between_comments_and_dc_deletes_one() {
        let (mut m, pane) = diff();
        for (at, words) in [(3, "a"), (20, "b")] {
            m.viewers.get_mut(&pane).map(|view| view.select = Some([at, at + 1]));
            keys(&mut m, &["c"]);
            write(&mut m, words);
            keys(&mut m, &["escape"]);
        }
        keys(&mut m, &["]", "n"]);
        keys(&mut m, &["g", "b"]);
        assert_eq!(
            m.viewer(pane).map(|v| (v.before, v.thread.is_some(), v.select.is_some())),
            Some((true, true, true))
        );
        assert_eq!(m.viewers[&pane].select, Some([3, 4]));
        keys(&mut m, &["]", "n"]);
        assert_eq!((m.viewers[&pane].select, m.viewers[&pane].top), (Some([20, 21]), 20));
        keys(&mut m, &["[", "n"]);
        assert_eq!(m.viewers[&pane].select, Some([3, 4]));
        keys(&mut m, &["d", "c"]);
        let left: Vec<_> = m.viewer_comments(pane).iter().map(|c| c.said[0].clone()).collect();
        assert_eq!(left, ["b"]);
    }

    #[test]
    fn dc_deletes_only_the_comment_selected_and_a_step_between_drops_the_d() {
        let (mut m, pane) = diff();
        for at in [2, 5] {
            m.viewers.get_mut(&pane).map(|view| view.select = Some([at, at]));
            keys(&mut m, &["c"]);
            write(&mut m, "x");
        }
        m.viewers.get_mut(&pane).map(|view| view.select = Some([2, 5]));
        keys(&mut m, &["d", "c"]);
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.rows).collect::<Vec<_>>(), [[5, 5]]);
        keys(&mut m, &["]", "n", "d", "[", "n", "c"]);
        assert!(m.field().is_some_and(|(of, _)| of == "comment"), "d dropped: c writes");
        assert_eq!(m.viewer_comments(pane).len(), 1);
    }

    #[test]
    fn c_on_a_comment_writes_it_again_and_no_words_delete_it() {
        let (mut m, pane) = diff();
        keys(&mut m, &["V", "c"]);
        write(&mut m, "first");
        keys(&mut m, &["]", "n", "c"]);
        assert_eq!(m.field().map(|(_, field)| field.text().to_string()), Some("first".into()));
        write(&mut m, " then");
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.said[0].as_str()).collect::<Vec<_>>(), ["first then"]);
        keys(&mut m, &["]", "n", "c"]);
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Cut });
        m.update(Action::InlineSubmit);
        assert!(m.viewer_comments(pane).is_empty());
    }

    #[test]
    fn a_comment_goes_with_its_workspace_when_a_task_starts_in_it() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: "9f3a61c2d4e5b708".into() });
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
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
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        keys(&mut m, &["V", "c"]);
        write(&mut m, "kept");
        assert_eq!(m.viewer_comments(pane).len(), 1);
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeEnter);
        assert!(m.space().task().is_some(), "the workspace is the task's: {:?}", m.space());
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.said[0].as_str()).collect::<Vec<_>>(), ["kept"]);
    }

    /// An inset of `rows` rows under each of `after`, as the shell measures comments there.
    fn open_insets(m: &mut Model, pane: u32, after: &[u32], rows: u32) {
        let inset = |(id, after): (u32, &u32)| crate::insets::Inset { id, after: *after, rows };
        let insets = (1..).zip(after).map(inset).collect();
        m.update(Action::ViewerInsets { pane, insets }.sent_by(Origin::System));
    }

    /// Insets take rows on show, never lines: `V` picks the line at the top, moves count lines, and
    /// the line at the top stays there when one opens over it.
    #[test]
    fn insets_move_the_view_and_never_the_lines_picked() {
        let (mut m, pane) = diff();
        open_insets(&mut m, pane, &[2], 3);
        assert_eq!(m.viewers[&pane].most, Some(33), "its rows scroll too");
        // Row 4 on show is in the inset: the line it opens under.
        keys(&mut m, &["4", "j", "V"]);
        assert_eq!(m.viewers[&pane].select, Some([2, 2]));
        // Line 12 shows at row 15: the view follows by the inset's rows too.
        let moved = m.update(Action::ViewerKey { key: "G".into() });
        assert_eq!(moved, [Effect::ViewerScroll { pane, top: 33 }]);
        keys(&mut m, &["escape", "g", "g"]);
        keys(&mut m, &["1", "0", "j"]);
        open_insets(&mut m, pane, &[2, 4], 3);
        assert_eq!(m.viewers[&pane].top, 13, "line 7 still at the top");
        open_insets(&mut m, pane, &[], 0);
        assert_eq!((m.viewers[&pane].top, m.viewers[&pane].most), (7, Some(30)));
    }

    /// A line named by a count, a file opened at one, and what a restart keeps: the file's lines.
    #[test]
    fn a_line_asked_for_is_the_files_whatever_opens_over_it() {
        let (mut m, pane) = diff();
        open_insets(&mut m, pane, &[2], 3);
        keys(&mut m, &["9", "G"]);
        assert_eq!(m.viewers[&pane].top, 11, "line 9 at the top");
        // Two lines over the marked one an inset opens, taller than the view.
        open_insets(&mut m, pane, &[13], 25);
        let view = m.viewers.get_mut(&pane).unwrap();
        view.mark(crate::viewer::Lines::new(15, 15));
        let at = view.insets.shown(14);
        assert!(view.top <= at && at < view.top + view.page, "row {at}, top {}", view.top);
    }

    /// Kept on the last line on show, its words come into view once laid out, once.
    #[test]
    fn a_comment_kept_shows_its_words() {
        let (mut m, pane) = diff();
        let page = m.viewers[&pane].page;
        comment(&mut m, pane, [page - 1, page - 1], "low");
        let id = m.viewer_comments(pane)[0].id;
        let insets = vec![crate::insets::Inset { id, after: page - 1, rows: 3 }];
        m.update(Action::ViewerInsets { pane, insets }.sent_by(Origin::System));
        let laid = Action::ViewerScrolled { pane, top: 0, most: 33, page };
        let asked = m.update(laid.clone().sent_by(Origin::System));
        let top = 3 + crate::viewer::FOOT_ROWS;
        assert_eq!(asked, [Effect::ViewerScroll { pane, top }]);
        assert_eq!(m.update(laid.sent_by(Origin::System)), [], "the user's scroll back stays");
    }

    #[test]
    fn bracket_n_shows_the_words_of_a_comment_on_the_last_line_on_show() {
        let (mut m, pane) = diff();
        let line = m.viewers[&pane].page - 1;
        comment(&mut m, pane, [line, line], "low");
        let id = m.viewer_comments(pane)[0].id;
        let insets = vec![crate::insets::Inset { id, after: line, rows: 3 }];
        m.update(Action::ViewerInsets { pane, insets }.sent_by(Origin::System));
        let asked = ["]", "n"].map(|key| m.update(Action::ViewerKey { key: key.into() }));
        assert_eq!(asked[1], [Effect::ViewerScroll { pane, top: line }]);
    }

    #[test]
    fn bracket_n_scrolls_to_where_a_comment_shows() {
        let (mut m, pane) = diff();
        comment(&mut m, pane, [1, 1], "first");
        comment(&mut m, pane, [20, 21], "second");
        open_insets(&mut m, pane, &[1, 21], 2);
        let asked = ["]", "n"].map(|key| m.update(Action::ViewerKey { key: key.into() }));
        assert_eq!((asked[1].len(), m.viewers[&pane].select), (0, Some([1, 1])));
        keys(&mut m, &["]"]);
        let asked = m.update(Action::ViewerKey { key: "n".into() });
        assert_eq!(asked, [Effect::ViewerScroll { pane, top: 22 }]);
        assert_eq!(m.viewers[&pane].select, Some([20, 21]));
        assert_eq!(
            m.refusal(&Action::ViewerInsets { pane, insets: vec![] }, Origin::Socket),
            Some(super::super::viewer::SHELLS_ALONE)
        );
    }

    /// A quote of `rows` as the shell sends it, then the comment written there.
    fn comment(m: &mut Model, pane: u32, rows: [u32; 2], words: &str) {
        m.viewers.get_mut(&pane).map(|view| view.select = Some(rows));
        let asked = m.update(Action::ViewerKey { key: "c".into() });
        assert_eq!(asked, [Effect::CommentQuote { pane, rows }]);
        let quote = (rows[0]..=rows[1]).map(|row| format!("+row {row}")).collect();
        let lines = Some([rows[0] + 1, rows[1] + 1]);
        m.update(Action::DiffCommentQuote { pane, rows, quote, lines, on: None }.sent_by(Origin::System));
        write(m, words);
        keys(m, &["escape"]);
    }

    #[test]
    fn a_comment_is_found_again_by_its_quote_or_outdated() {
        let rows: Vec<String> = ["a", "b", "x", "y", "b", "x", "y"].iter().map(|s| s.to_string()).collect();
        let quote = |q: &[&str]| q.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(anchor(&quote(&["x", "y"]), &rows, [2, 3]), Some([2, 3]), "still there");
        assert_eq!(anchor(&quote(&["x", "y"]), &rows, [6, 7]), Some([5, 6]), "the nearest");
        assert_eq!(anchor(&quote(&["z"]), &rows, [0, 0]), None);
        assert_eq!(anchor(&[], &rows, [4, 4]), Some([4, 4]), "no quote: stays");
        // The shell's answer: moved, or outdated: where it was, still gone to and closed.
        let (mut m, pane) = diff();
        comment(&mut m, pane, [3, 4], "first");
        comment(&mut m, pane, [9, 9], "second");
        let ids: Vec<u32> = m.viewer_comments(pane).iter().map(|c| c.id).collect();
        let moved = vec![
            Anchored { id: ids[0], rows: Some([5, 6]), lines: Some([6, 7]), on: None, quote: vec![] },
            Anchored { id: ids[1], rows: None, lines: None, on: None, quote: vec![] },
        ];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        let now: Vec<_> = m.viewer_comments(pane).iter().map(|c| (c.rows, c.outdated)).collect();
        assert_eq!(now, [([5, 6], false), ([9, 9], true)]);
        keys(&mut m, &["]", "n", "]", "n"]);
        assert_eq!(m.focused_thread(pane).map(|c| c.id), Some(ids[1]), "an outdated one is a step");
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
        let effects = m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        assert!(effects.contains(&Effect::CommentsAnchor { pane }), "read again: found again");
        // A file now shorter: at its end.
        let read = Read::Diff {
            rows: 6,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        let moved = vec![Anchored { id: ids[1], rows: None, lines: None, on: None, quote: vec![] }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        assert_eq!(m.drawn_comments(pane).iter().map(|c| c.rows).collect::<Vec<_>>(), [[5, 5]]);
        m.update(Action::Thread { pane, thread: ids[1], act: crate::model::threads::ThreadAct::Close });
        assert_eq!(m.viewer_comments(pane).len(), 1);
    }

    #[test]
    fn the_message_quotes_each_comment_at_its_lines() {
        let (mut m, pane) = diff();
        comment(&mut m, pane, [3, 4], "rename this");
        comment(&mut m, pane, [9, 9], "and this");
        let comments = m.space_comments();
        assert_eq!(
            message(&comments, false),
            "Review comments (2):\n\n1. /r/a.rs:4-5 (diff vs HEAD)\n> +row 3\n> +row 4\nrename this\n\n\
             2. /r/a.rs:10 (diff vs HEAD)\n> +row 9\nand this"
        );
    }

    #[test]
    fn send_gives_the_workspaces_agent_one_message_and_with_none_the_new_task_box() {
        let mut m = crate::model::chat::tests::two_live();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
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
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        comment(&mut m, pane, [1, 1], "one");
        comment(&mut m, pane, [5, 5], "two");
        let Some(id) = m.space().task() else { panic!("a task's space: {:?}", m.space()) };
        assert!(m.update(Action::DiffCommentsSend.sent_by(Origin::Socket)).is_empty(), "the user's alone");
        let effects = m.update(Action::DiffCommentsSend);
        let text = message(&m.space_comments(), true);
        assert!(m.space_comments().is_empty() && m.diff_comments.len() == 2, "sent, and kept: {text}");
        let sent = effects.iter().find_map(|e| match e {
            Effect::AgentSend { task, text } if *task == Subject::Task(id) => Some(text.clone()),
            _ => None,
        });
        assert!(sent.is_some_and(|text| text.starts_with("Review comments (2):") && text.contains("\ntwo")));
        // No agent in Home's workspace of no task: the new-task box holds them.
        let (mut m, pane) = diff();
        comment(&mut m, pane, [1, 1], "boxed");
        m.update(Action::DiffCommentsSend);
        assert!(m.compose.as_ref().is_some_and(|line| line.text().contains("boxed")), "{:?}", m.compose);
        assert_eq!(m.space_comments().len(), 1, "sent only once the box is");
        m.update(Action::ComposeSubmit { open: false });
        assert!(m.space_comments().is_empty());
        // A box already open is never replaced; a message longer than it holds is never cut.
        comment(&mut m, pane, [3, 3], "waits");
        m.update(Action::OpenCompose { text: "a draft".into() });
        let told = m.update(Action::DiffCommentsSend);
        assert!(told.contains(&Effect::Notice { text: super::BOX_OPEN.into() }) && m.space_comments().len() == 1);
        assert!(m.compose.as_ref().is_some_and(|line| line.text() == "a draft"));
        m.compose = None;
        for (n, row) in (5..12).enumerate() {
            comment(&mut m, pane, [row, row], &format!("{n}{}", "x".repeat(3990)));
        }
        let told = m.update(Action::DiffCommentsSend);
        assert!(told.contains(&Effect::Notice { text: super::TOO_LONG.into() }) && m.compose.is_none());
        assert_eq!(m.space_comments().len(), 8);
    }

    /// `]n` past a file's last comment goes to the user's next in another, whoever it is for; `[n` comes back.
    #[test]
    fn comments_are_gone_through_across_files() {
        use crate::model::threads::{Audience, ThreadAct};
        let (mut m, pane) = diff();
        m.vim = true;
        comment(&mut m, pane, [3, 3], "one");
        comment(&mut m, pane, [9, 9], "two");
        // A note in another file's diff, and one on a file itself.
        let mut note = m.diff_comments[1].clone();
        (note.id, note.path, note.shown, note.said) = (7, "/r/b.rs".into(), "b.rs".into(), vec!["note".into()]);
        note.to = Audience::Me;
        let mut plain = note.clone();
        (plain.id, plain.path, plain.diff) = (8, "/r/c.rs".into(), false);
        // Another workspace's is never gone to, nor a pull request's thread of others.
        let mut other = note.clone();
        (other.id, other.path, other.space) =
            (9, "/r/a2.rs".into(), crate::model::Owner::Session { runner: "claude".into(), id: "x".into() });
        m.diff_comments.extend([note, plain, other]);
        let at = |m: &Model, pane| (m.file_path(pane).unwrap(), m.focused_thread(pane).map(|c| c.id));
        let place = |m: &Model, id| m.comment_place_of(m.diff_comments.iter().find(|c| c.id == id).unwrap());
        assert_eq!((place(&m, 1), place(&m, 7), place(&m, 9)), (Some((1, 4)), Some((3, 4)), None));
        m.update(Action::Thread { pane, thread: 2, act: ThreadAct::Focus });
        keys(&mut m, &["]", "n"]);
        // Its diff in the same pane; gone to once read, and again as its lines are found elsewhere.
        assert_eq!((at(&m, pane), m.focused), (("/r/b.rs".into(), None), Some(pane)));
        read(&mut m, pane, "/r/b.rs", rows_40());
        assert_eq!(at(&m, pane).1, Some(7));
        let moved = vec![Anchored { id: 7, rows: Some([20, 20]), lines: None, on: None, quote: vec!["x".into()] }];
        m.update(Action::DiffCommentsAnchored { pane, moved: moved.clone() }.sent_by(Origin::System));
        assert_eq!(m.viewer(pane).unwrap().select, Some([20, 20]));
        // The user went on: it is not gone to again.
        keys(&mut m, &["escape", "j"]);
        let moved = vec![Anchored { rows: Some([30, 30]), ..moved[0].clone() }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        assert_ne!(m.viewer(pane).unwrap().select, Some([30, 30]));
        // Back, to the last of the file before.
        m.update(Action::Thread { pane, thread: 7, act: ThreadAct::Focus });
        keys(&mut m, &["[", "n"]);
        read(&mut m, pane, "/r/a.rs", rows_40());
        assert_eq!(at(&m, pane), ("/r/a.rs".into(), Some(2)));
        // The file itself: beside the diff, which stays; then back to the diff on show.
        keys(&mut m, &["]", "n"]);
        read(&mut m, pane, "/r/b.rs", rows_40());
        keys(&mut m, &["]", "n"]);
        let file = m.focused.unwrap();
        assert!(file != pane && at(&m, pane).0 == "/r/b.rs");
        read(&mut m, file, "/r/c.rs", Read::Shown { lines: 60 });
        assert_eq!(at(&m, file), ("/r/c.rs".into(), Some(8)));
        // Past the last: nothing.
        let panes = m.panes.len();
        keys(&mut m, &["]", "n"]);
        assert_eq!((at(&m, file).1, m.focused, m.panes.len()), (Some(8), Some(file), panes));
        keys(&mut m, &["[", "n"]);
        assert_eq!((m.focused, at(&m, pane).1, m.panes.len()), (Some(pane), Some(7), panes));
    }

    /// What a step opens is what the comment is on, and it never gets stuck there.
    #[test]
    fn a_step_opens_what_the_comment_is_on() {
        let on = |m: &Model, pane| m.focused_thread(pane).map(|c| c.id);
        let step = |m: &mut Model, bracket: &str| keys(m, &[bracket, "n"]);
        // Committed since: no change to show, and the key goes on from there.
        let (mut m, pane) = diff();
        kept(&mut m, 1, "b.rs", true, [80, 80]);
        kept(&mut m, 2, "c.rs", true, [4, 4]);
        kept(&mut m, 3, "c.rs", true, [6, 6]);
        step(&mut m, "]");
        read(&mut m, pane, "/r/b.rs", Read::NoChange);
        keys(&mut m, &["]"]);
        assert!(m.viewer_takes("n"));
        keys(&mut m, &["n"]);
        // Again before it is read: the file's next one.
        step(&mut m, "]");
        read(&mut m, pane, "/r/c.rs", rows_40());
        assert_eq!(on(&m, pane), Some(3));
        // Scrolled, then read again with it elsewhere: the view stays.
        m.update(Action::ViewerScrolled { pane, top: 25, most: 30, page: 10 }.sent_by(Origin::System));
        read(&mut m, pane, "/r/c.rs", rows_40());
        let moved = vec![Anchored { id: 3, rows: Some([7, 7]), lines: None, on: None, quote: vec!["x".into()] }];
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System));
        assert_eq!(m.viewer(pane).unwrap().top, 25);
        // Another act before it is read ends it.
        step(&mut m, "[");
        step(&mut m, "[");
        keys(&mut m, &["escape"]);
        read(&mut m, pane, "/r/b.rs", rows_40());
        assert_eq!(m.viewer(pane).unwrap().landing, None);

        // A markdown file's lines, not its drawn page; files and diffs by turns, in two panes.
        let (mut m, pane) = diff();
        kept(&mut m, 1, "b.md", false, [4, 4]);
        let was = (m.panes.clone(), m.focused);
        step(&mut m, "]");
        assert_eq!((m.panes.clone(), m.focused), was, "without vim's keys `]n` there would be typed");
        m.vim = true;
        kept(&mut m, 2, "c.rs", true, [4, 4]);
        kept(&mut m, 3, "d.rs", false, [4, 4]);
        kept(&mut m, 4, "e.rs", true, [4, 4]);
        step(&mut m, "]");
        let file = m.focused.unwrap();
        assert!(file != pane && m.viewer(file).unwrap().shows == crate::viewer::Shows::Code);
        read(&mut m, file, "/r/b.md", Read::Shown { lines: 60 });
        assert_eq!((on(&m, file), m.viewer(file).unwrap().marked), (Some(1), None));
        let panes = m.panes.len();
        for (id, at, path) in [(2, pane, "/r/c.rs"), (3, file, "/r/d.rs"), (4, pane, "/r/e.rs")] {
            step(&mut m, "]");
            read(&mut m, at, path, if at == pane { rows_40() } else { Read::Shown { lines: 60 } });
            assert_eq!((m.focused, on(&m, at), m.panes.len()), (Some(at), Some(id), panes), "{path}");
        }

        // From another base, or of another checkout from the same: its own diff, a rename's old path with it.
        let (mut m, pane) = diff();
        kept(&mut m, 1, "b.rs", true, [4, 4]);
        let staged = Base {
            root: "/r".into(),
            base: crate::review::STAGED.into(),
            from: Some("old.rs".into()),

            ..Default::default()
        };
        (m.diff_comments[0].base, m.diff_comments[0].compared) = (Some(staged.base.clone()), Some(staged.clone()));
        step(&mut m, "]");
        let base = |m: &Model| m.viewer(m.focused.unwrap()).unwrap().base.clone();
        assert_eq!((base(&m), m.focused == Some(pane)), (Some(staged), false));
        // The same base of another checkout: its own diff beside, this one stays.
        let (mut m, pane) = diff();
        let of = |root: &str| Base { root: root.into(), base: "main".into(), from: None, ..Default::default() };
        m.viewers.get_mut(&pane).unwrap().base = Some(of("/r"));
        kept(&mut m, 1, "b.rs", true, [4, 4]);
        m.diff_comments[0].path = "/w/b.rs".into();
        m.diff_comments[0].compared = Some(of("/w"));
        step(&mut m, "]");
        assert_eq!((base(&m), m.file_path(pane).as_deref()), (Some(of("/w")), Some("/r/a.rs")));
        // Another's commit, kept with no more than its name: not opened.
        let (mut m, _) = diff();
        kept(&mut m, 1, "b.rs", true, [4, 4]);
        m.diff_comments[0].base = Some(format!("main at 1a2b3c4{NOT_CHECKED_OUT}"));
        let was = (m.panes.clone(), m.focused);
        step(&mut m, "]");
        assert_eq!((m.panes.clone(), m.focused), was);
    }

    /// ⌘↵ while one is typed: it alone goes, those kept before wait.
    #[test]
    fn a_comment_typed_is_sent_alone() {
        let write = |m: &mut Model, words: &str| {
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(words.into()) });
            assert_eq!(m.comments_go(), Some(Action::DiffCommentNow));
            m.update(Action::DiffCommentNow)
        };
        let mut m = crate::model::chat::tests::two_live();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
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
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        comment(&mut m, pane, [1, 1], "later");
        assert_eq!(m.comments_go(), Some(Action::DiffCommentsSend));
        let sent = |effects: &[Effect]| {
            effects.iter().find_map(|e| if let Effect::AgentSend { text, .. } = e { Some(text.clone()) } else { None })
        };
        let field = |m: &mut Model, rows| {
            m.viewers.get_mut(&pane).unwrap().select = Some(rows);
            keys(m, &["c"]);
        };
        field(&mut m, [5, 5]);
        assert!(m.update(Action::DiffCommentNow.sent_by(Origin::Socket)).is_empty() && m.inline_input.is_some());
        let effects = write(&mut m, "why?");
        let text = sent(&effects).unwrap();
        assert!(text.starts_with("Review comments (1):") && text.contains("why?") && !text.contains("later"), "{text}");
        let waits = |m: &Model| m.space_comments().iter().map(|c| c.said.join("|")).collect::<Vec<_>>();
        assert!(m.inline_input.is_none() && waits(&m) == ["later"]);
        // Its follow-up too, alone.
        let id = m.diff_comments.iter().find(|c| c.said == ["why?"]).unwrap().id;
        m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Reply });
        // Its agent works: queued.
        write(&mut m, "and here?");
        let c = m.diff_comments.iter().find(|c| c.id == id).unwrap();
        assert_eq!((c.said.join("|"), c.sent), ("why?|and here?".into(), 2));
        assert_eq!(waits(&m), ["later"]);
        // Answered with no words: what that thread kept before is not sent.
        m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Reply });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("one more".into()) });
        m.update(Action::InlineSubmit);
        m.update(Action::Thread { pane, thread: id, act: crate::model::threads::ThreadAct::Reply });
        m.update(Action::DiffCommentNow);
        assert_eq!(waits(&m), ["later", "why?|and here?|one more"]);
        m.diff_comments.iter_mut().find(|c| c.id == id).unwrap().said.pop();
        // A note is kept, never sent.
        field(&mut m, [9, 9]);
        let to = crate::model::threads::ThreadAct::To(crate::model::threads::Audience::Me);
        let typed = m.typed_comment(pane).unwrap().id;
        m.update(Action::Thread { pane, thread: typed, act: to });
        assert_eq!(sent(&write(&mut m, "mine")), None);
        assert!(m.diff_comments.iter().any(|c| c.said == ["mine"] && c.sent == 0) && waits(&m) == ["later"]);
        // With no words, nothing.
        field(&mut m, [12, 12]);
        assert_eq!(sent(&m.update(Action::DiffCommentNow)), None);
        assert_eq!((m.diff_comments.len(), m.inline_input.is_none()), (3, true));
        // No agent: the new-task box, with it alone.
        let (mut m, pane) = diff();
        comment(&mut m, pane, [1, 1], "later");
        m.viewers.get_mut(&pane).unwrap().select = Some([5, 5]);
        keys(&mut m, &["c"]);
        write(&mut m, "why?");
        assert!(m.compose.as_ref().is_some_and(|l| l.text().contains("why?") && !l.text().contains("later")));
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!(waits(&m), ["later"]);
    }

    #[test]
    fn the_agent_it_was_sent_to_answers_a_comment_in_its_thread() {
        let mut m = crate::model::chat::tests::two_live();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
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
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        comment(&mut m, pane, [1, 1], "why?");
        let Some(task) = m.space().task() else { panic!("a task's space") };
        let answer = |m: &mut Model, task, text: &str| {
            m.update(Action::CommentReply { task, comment: 1, text: text.into() }.sent_by(Origin::Socket));
        };
        answer(&mut m, task, "too soon");
        assert_eq!(m.comment_unanswerable(task, 1, "x"), Some(super::NOT_ASKED), "not sent yet");
        assert!(message(&m.space_comments(), true).contains(" [comment 1]"));
        assert!(!message(&m.space_comments(), false).contains("comment 1"), "a session has no tool");
        m.update(Action::DiffCommentsSend);
        answer(&mut m, task + 1, "another's");
        answer(&mut m, task, "  ");
        assert_eq!(m.diff_comments[0].said, ["why?"]);
        // The user's next words, not sent yet, stay after it, theirs to write again.
        m.diff_comments[0].said.push("and this".into());
        answer(&mut m, task, "so that it fits\n");
        let c = &m.diff_comments[0];
        assert_eq!((c.said.join("|"), c.sent, c.agents.clone()), ("why?|so that it fits|and this".into(), 2, vec![1]));
        assert!(c.waits() && !c.answered_by_agent());
        m.update(Action::DiffCommentsSend);
        answer(&mut m, task, "done");
        let c = &m.diff_comments[0];
        assert_eq!((c.said.len(), c.agents.clone(), c.answered_by_agent()), (4, vec![1, 3], true));
        // As drawn: nothing hidden in it. Discarded words like it are still the user's to take back.
        m.diff_comments[0].said.push("ok".into());
        m.update(Action::DiffCommentsDiscard);
        answer(&mut m, task, "o\u{1b}[31mk\u{7}");
        m.update(Action::DiffCommentsUndo);
        let c = &m.diff_comments[0];
        assert_eq!((c.said[4..].join("|"), c.sent, c.waits()), ("ok|ok".into(), 5, true));
        assert!(m.comment_unanswerable(task, 1, "\u{7} ").is_some(), "nothing shows");
        // A box that holds its words counts the answer, however many drafts were put aside over it.
        m.update(Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::OpenCompose { text: "more".into() });
        m.compose_comments = vec![(1, 6)];
        m.put_compose_aside();
        for name in ["Tea", "Clock"] {
            m.update(Action::AppletNew);
            m.compose_name = name.into();
            m.put_compose_aside();
        }
        answer(&mut m, task, "and that");
        let boxed: Vec<_> = m.kept_lines().map(|kept| kept.comments.clone()).collect();
        assert_eq!(boxed, [vec![], vec![], vec![(1, 7)]]);
        m.diff_comments.clear();
        assert_eq!(m.comment_unanswerable(task, 1, "x"), Some(super::NOT_ASKED), "closed");
    }

    #[test]
    fn an_ended_agent_takes_no_comments_and_a_diff_read_empty_outdates_them() {
        let mut m = crate::model::chat::tests::two_live();
        let Some(id) = m.space().task() else { panic!("a task's space") };
        m.update(Action::AgentExited { task: Subject::Task(id) }.sent_by(Origin::System));
        assert!(!m.comments_reach_agent(), "ended: the new-task box");
        let (mut m, pane) = diff();
        comment(&mut m, pane, [1, 1], "gone");
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read: Read::NoChange }.sent_by(Origin::System));
        assert!(m.diff_comments.iter().all(|c| c.outdated));
    }

    #[test]
    fn x_discards_the_workspaces_comments_and_undo_brings_them_back_a_while() {
        let (mut m, pane) = diff();
        comment(&mut m, pane, [1, 1], "kept");
        assert_eq!(m.unsent().iter().map(|row| row.kind).collect::<Vec<_>>(), [crate::model::quit::Kind::Comments]);
        m.update(Action::DiffCommentsDiscard);
        assert!(m.diff_comments.is_empty() && m.unsent().is_empty());
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.viewer_comments(pane).len(), 1);
        m.update(Action::DiffCommentsDiscard);
        let until = m.space_discarded().map_or(0, |gone| gone.until);
        m.update(Action::Tick { now: until });
        m.update(Action::DiffCommentsUndo);
        assert!(m.diff_comments.is_empty(), "too late");
        // A second × adds to the first's Undo; Undo finds them again in the viewer.
        comment(&mut m, pane, [1, 1], "a");
        m.update(Action::DiffCommentsDiscard);
        comment(&mut m, pane, [2, 2], "b");
        m.update(Action::DiffCommentsDiscard);
        assert_eq!(m.space_discarded().map(|gone| gone.count), Some(2));
        assert_eq!(m.update(Action::DiffCommentsUndo), [Effect::CommentsAnchor { pane }]);
        assert_eq!(m.diff_comments.len(), 2);
        // Another workspace shown meanwhile: Undo waits for its own, its while.
        m.update(Action::DiffCommentsDiscard);
        let home = m.space().clone();
        m.update(Action::WorkbookNew { uid: "9f3a61c2d4e5b708".into() });
        assert!(*m.space() != home && m.space_discarded().is_none() && m.comments_discarded.len() == 1);
        m.update(Action::SpaceOpen { space: home });
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.diff_comments.len(), 2);
    }
}
