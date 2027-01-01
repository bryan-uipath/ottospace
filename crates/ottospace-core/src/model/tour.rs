//! The tour of a review: the few changes its agent says matter, a stop each, its words an inset on
//! their line (a comment the agent starts). The user asks (`gt`, the list's button) and steps (`]t`,
//! `[t`); the agent answers with `review_tour`. Nothing opens until they do.
//! Design: `docs/ai/editor/review-mockup.html`.

use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use super::city::At;
use super::diff_comments::DiffComment;
use super::rail_review::RAIL;
use super::spaces::Owner;
use super::{Effect, Kind, Model, PaneId};
use crate::review::{Change, File, Listing, Pick};
use crate::tasks::TaskId;
use crate::transcript::clean;
use crate::viewer::{Read, Viewer};

/// The most stops: past it, it is the review again.
pub const MAX_STOPS: usize = 12;
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 2000;

/// Why an agent's tour goes nowhere.
pub const NO_REVIEW: &str =
    "no review of that checkout is open in your task's workspace: the user opens one with Review or Code";
/// Why a new tour waits: nothing goes from under the user's eyes.
pub const ON_ONE: &str = "the user is on the tour you gave: send another once they ended it";
/// Why only a task's agent gives a tour, and only the user asks for one.
pub(super) const AGENTS_ALONE: &str = "only a task's agent gives a tour";
pub(super) const USERS_ALONE: &str = "only the user asks for a tour";
/// Said when a new task could not join the review's workspace.
pub(super) const NO_AGENT: &str = "A tour comes from the workspace's agent: open the review in a task's workspace";
/// Said when the conversation there has no `review_tour`.
pub(super) const NO_TOOL: &str = "Only a task's agent on this Mac gives a tour";
pub(super) const BOX_OPEN: &str = "The new-task box is open: start or close it, then ask for the tour";
pub(super) const COMING: &str = "The tour is on its way";

/// A stop as the agent gives it: a line of the file as the change leaves it (a deleted file's: as it was).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// From the checkout's top.
    pub file: String,
    pub line: u32,
    pub title: String,
    pub text: String,
}

/// The tour of a review list, or of a change the code view shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tour {
    /// Asked for, and none came since.
    pub asked: bool,
    pub stops: Vec<Stop>,
    /// The stop the user is at.
    pub at: Option<usize>,
    by: Option<TaskId>,
    /// Each stop's comment, once gone to.
    comments: Vec<Option<u32>>,
    /// Its comment is not on show yet: its file is being read.
    going: bool,
    /// The change's files when it was asked for in the code view, which may show another since.
    files: Vec<File>,
    /// The change (`change_id`) as it was when the code view's last ended.
    taken: Option<u64>,
    /// The user moved the city's camera on this tour: it follows no more (`city_stop_at`).
    pub(super) city_left: bool,
}

/// Whose a tour is: a review list's, or the code view's of a workspace and its checkout.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Of {
    List(PaneId),
    Code((Owner, String)),
}

/// The change as listed, to tell it from another.
fn change_id(change: &Change) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    change.lit.iter().for_each(|file| (&file.path, &file.seen).hash(&mut hasher));
    hasher.finish()
}

/// Where the tour of a diff's review list, or of the code view, is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touring {
    None,
    Asked,
    /// Ready, not started or ended: how many stops.
    Ready(usize),
    /// At stop `.0`, from 1, of `.1`.
    At(usize, usize),
}

impl Tour {
    pub fn touring(&self) -> Touring {
        match (self.at, self.stops.len()) {
            (Some(at), of) => Touring::At(at + 1, of),
            (None, 0) if self.asked => Touring::Asked,
            (None, 0) => Touring::None,
            (None, of) => Touring::Ready(of),
        }
    }

    fn comment(&self) -> Option<u32> {
        *self.comments.get(self.at?)?
    }
}

/// A base in words an agent can ask git for: one of ours by its branch and commit.
fn said_base(base: &str) -> String {
    match crate::review::ours_of(base) {
        Some((oid, branch)) => format!("{branch} (at commit {oid})"),
        None => base.to_string(),
    }
}

/// What the agent is asked of the checkout at `root`, `base` what its change is from, `head` another pull
/// request's commit it ends at (not checked out).
fn ask(root: &str, base: &str, head: Option<&str>) -> String {
    let diff = match head {
        Some(head) => {
            // In words, never a command: a branch's name may hold `$(…)` or `;`.
            let base = said_base(&crate::review::moved_base(base, head));
            format!(
                "commit {head}'s diff vs {base}, from where they meet: another pull request's, not checked out, so \
                 read its files at that commit"
            )
        }
        None => format!("its diff vs {}", said_base(base)),
    };
    format!(
        "Give me a tour of the change in the checkout {root} ({diff}): the few places that matter most, in \
         the order to read them. Read the change first, then call review_tour once with that checkout and 3 to 8 stops: each a file, a \
         line of it as the change leaves it, a short title, and in two or three sentences what changed, why, and \
         what could go wrong. Leave out what the diff already says by itself. Change no file."
    )
}

impl Model {
    /// The tour of the review list that opened diff `id`, and that list.
    pub fn diff_tour(&self, id: PaneId) -> Option<(PaneId, Touring)> {
        let list = if id == RAIL { RAIL } else { self.review_page(id)?.0 };
        Some((list, self.touring(list)?))
    }

    /// Where the tour of review `list` is; `RAIL`: of the change the Code view shows.
    pub fn touring(&self, list: PaneId) -> Option<Touring> {
        if list != RAIL {
            return Some(self.reviews.get(&list)?.tour.touring());
        }
        self.rail_change().filter(|(_, files)| self.code_open() && !files.is_empty())?;
        let (change, Some(tour)) = (self.city_change(At::Rail)?, self.tour_in(RAIL)) else {
            return Some(Touring::None);
        };
        // Another branch is checked out since, or it was taken and the change moved on: another is asked for.
        let on = |stop: &Stop| change.lit.iter().any(|file| file.path == stop.file);
        let past = !tour.stops.is_empty() && !tour.stops.iter().any(on)
            || tour.taken.is_some_and(|taken| taken != change_id(change));
        Some(if tour.at.is_none() && past { Touring::None } else { tour.touring() })
    }

    /// The code view's: its workspace and checkout.
    fn code_tour(&self) -> Option<(Owner, String)> {
        Some((self.pane_space(RAIL)?.clone(), self.empty_folder(At::Rail)?.trim_end_matches('/').to_string()))
    }

    /// The same, if the city at `at` is of that checkout.
    pub(super) fn code_tour_at(&self, at: At) -> Option<Of> {
        let there = self.empty_folder(at)? == self.empty_folder(At::Rail)?;
        self.code_tour().filter(|of| there && self.side_rail.reading.tours.contains_key(of)).map(Of::Code)
    }

    pub(super) fn tour_of(&self, list: PaneId) -> Option<Of> {
        if list == RAIL { self.code_tour().map(Of::Code) } else { Some(Of::List(list)) }
    }

    pub(super) fn tour_at(&self, of: &Of) -> Option<&Tour> {
        match of {
            Of::List(list) => self.reviews.get(list).map(|review| &review.tour),
            Of::Code(of) => self.side_rail.reading.tours.get(of),
        }
    }

    pub(super) fn tour_at_mut(&mut self, of: &Of) -> Option<&mut Tour> {
        match of {
            Of::List(list) => self.reviews.get_mut(list).map(|review| &mut review.tour),
            Of::Code(of) => Some(self.side_rail.reading.tours.entry(of.clone()).or_default()),
        }
    }

    fn tour_in(&self, list: PaneId) -> Option<&Tour> {
        self.tour_at(&self.tour_of(list)?)
    }

    fn tour_mut(&mut self, list: PaneId) -> Option<&mut Tour> {
        self.tour_at_mut(&self.tour_of(list)?)
    }

    fn tours(&self) -> impl Iterator<Item = &Tour> {
        self.reviews.values().map(|review| &review.tour).chain(self.side_rail.reading.tours.values())
    }

    /// Comment `id` is a tour's stop: its place, from 1, and how many, while the user is there.
    pub fn tour_stop(&self, id: u32) -> Option<(usize, usize)> {
        let tour = self.tours().find(|tour| tour.comment() == Some(id))?;
        Some((tour.at? + 1, tour.stops.len()))
    }

    /// `gt` in the focused diff or list would ask the agent for one: the user's alone, as a message is.
    pub(super) fn tour_asks(&self, key: &str) -> bool {
        let list = self.tour_keyed(key).and_then(|id| Some(self.diff_tour(id)?.0)).or_else(|| self.tour_listed(key));
        list.and_then(|list| self.touring(list)).is_some_and(|at| matches!(at, Touring::None | Touring::Asked))
    }

    /// The focused review list `key` tours, as `tour_keyed`.
    pub(super) fn tour_listed(&self, key: &str) -> Option<PaneId> {
        let id = self.keyboard_review().filter(|_| key == "t")?;
        let review = self.reviews.get(&id)?;
        let there = matches!(review.tour.touring(), Touring::Ready(_) | Touring::At(..));
        (review.after_g || (review.bracket.is_some() && there)).then_some(id)
    }

    /// The list whose tour Esc in the focused diff ends: the user is on it, and nothing else there is Esc's.
    pub(super) fn tour_left(&self, key: &str) -> Option<PaneId> {
        let id = self.keyboard_viewer().filter(|_| key == "escape")?;
        let view = self.viewers.get(&id)?;
        let vim = view.vim_waits() || view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
        let free = view.marked.is_none() && view.select.is_none() && view.bracket.is_none() && !vim;
        let (list, touring) = self.diff_tour(id)?;
        (free && !view.pending.takes(key) && matches!(touring, Touring::At(..))).then_some(list)
    }

    /// The focused diff `key` tours: the `t` of `gt`, or of `]t` and `[t` once a tour is there.
    pub(super) fn tour_keyed(&self, key: &str) -> Option<PaneId> {
        let id = self.keyboard_viewer().filter(|_| key == "t")?;
        let (view, (_, touring)) = (self.viewers.get(&id)?, self.diff_tour(id)?);
        let there = matches!(touring, Touring::Ready(_) | Touring::At(..));
        (view.pending.after_g() || (view.bracket.is_some() && there)).then_some(id)
    }

    /// That key, taken.
    pub(super) fn tour_key(&mut self, id: PaneId, effects: &mut Vec<Effect>) {
        let Some((list, _)) = self.diff_tour(id) else { return };
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let bracket = view.bracket;
        view.drop_typed();
        self.tour_turn(list, bracket, effects);
    }

    /// `gt` on review `list`: asked for, or started; `]t` (`Some(true)`) and `[t`: a step.
    pub(super) fn tour_turn(&mut self, list: PaneId, bracket: Option<bool>, effects: &mut Vec<Effect>) {
        match (bracket, self.touring(list)) {
            (Some(forward), _) => self.tour_step(list, forward, effects),
            (None, Some(Touring::Ready(_) | Touring::At(..))) => {
                // Started again: the city goes along again.
                if self.by_user
                    && let Some(tour) = self.tour_mut(list)
                {
                    tour.city_left = false;
                }
                self.tour_go(list, 0, true, effects)
            }
            (None, _) => self.tour_ask(list, effects),
        }
    }

    /// A click on the tour's button of review `list`: asked for, started, or on to the next stop.
    pub(super) fn review_tour(&mut self, list: PaneId, effects: &mut Vec<Effect>) {
        if list != RAIL && !self.shown_panes().contains(&list) {
            return;
        }
        match self.touring(list) {
            Some(Touring::None | Touring::Asked) => self.tour_ask(list, effects),
            Some(_) => self.tour_step(list, true, effects),
            None => {}
        }
    }

    /// The workspace's agent asked for a tour of review `list`; none there: the new-task box with the ask.
    fn tour_ask(&mut self, list: PaneId, effects: &mut Vec<Effect>) {
        let Some((root, text, files)) = self.tour_words(list) else { return };
        let Some(space) = self.pane_space(list).cloned() else { return };
        // The other view's of this checkout too: one answer is told from the other by who waits.
        let other = match self.tour_list(&space, &root).filter(|_| list == RAIL) {
            Some(id) => Of::List(id),
            None => Of::Code((space.clone(), root)),
        };
        let asked = [self.tour_in(list), self.tour_at(&other)].into_iter().flatten().any(|tour| tour.asked);
        let notice = |text: &str| Effect::Notice { text: text.into() };
        match self.space_agent(&space) {
            Some(subject) if !self.has_tools(&subject) => effects.push(notice(NO_TOOL)),
            Some(subject) => {
                if asked && self.chat(&subject).is_some_and(|chat| chat.transcript.busy()) {
                    return effects.push(notice(COMING));
                }
                if !self.send_message(&subject, text, effects) {
                    return;
                }
                let to = self.named(&subject);
                effects.push(Effect::Told { text: format!("Asked {to} for a tour") });
                if self.tour_at(&other).is_some_and(|tour| tour.asked)
                    && let Some(tour) = self.tour_at_mut(&other)
                {
                    tour.asked = false;
                }
                if let Some(tour) = self.tour_mut(list) {
                    *tour = Tour { asked: true, files, ..Default::default() };
                }
            }
            None if self.compose.is_some() => effects.push(notice(BOX_OPEN)),
            // The box joins the workspace on show alone.
            None if self.joins().is_none() || space != *self.space() => effects.push(notice(NO_AGENT)),
            None => {
                self.open_box(text, false, effects);
                // Its task gives the tour here: never in a workspace of its own.
                self.compose_worktree = false;
                // Its agent may answer with the code view closed.
                if list == RAIL
                    && let Some(tour) = self.tour_mut(RAIL)
                {
                    *tour = Tour { files, ..Default::default() };
                }
            }
        }
    }

    /// What is asked for the tour of review `list`: of which checkout, the words, and the change's files; the code
    /// view's with what is not committed.
    fn tour_words(&self, list: PaneId) -> Option<(String, String, Vec<File>)> {
        let (change, root, files) = if list == RAIL {
            let change = self.city_change(At::Rail)?;
            (change, self.empty_folder(At::Rail)?, &change.lit[..])
        } else {
            let (change, Kind::Review { root }) = (&*self.reviews.get(&list)?.change, &self.pane(list)?.kind) else {
                return None;
            };
            (change, root.as_str(), change.files())
        };
        if files.is_empty() {
            return None;
        }
        let mut text = match &change.listing {
            Listing::Read { base, .. } => ask(root, base, change.head.as_deref()),
            _ => ask(root, "HEAD", None),
        };
        if list == RAIL && !change.local_files().is_empty() {
            text.push_str(" What is not committed is part of it.");
        }
        Some((root.trim_end_matches('/').to_string(), text, files.to_vec()))
    }

    /// Whose tour of `checkout` task `task`'s agent gives, and the change's files: its workspace's review list's, or
    /// the code view's, asked for there or on show now.
    fn toured(&self, task: TaskId, checkout: &str) -> Option<(Of, Vec<&File>)> {
        let of = (self.task_space(task), checkout.trim_end_matches('/').to_string());
        let code = self.side_rail.reading.tours.get(&of);
        let shows =
            || self.city_change(At::Rail).filter(|_| self.code_open() && self.code_tour().as_ref() == Some(&of));
        let files = match code.filter(|tour| !tour.files.is_empty()) {
            Some(tour) => &tour.files[..],
            None => shows().map_or(&[][..], |change| &change.lit[..]),
        };
        let list = self.tour_list(&of.0, &of.1).and_then(|id| Some((id, self.reviews.get(&id)?)));
        let (asked, had) = code.map_or((false, false), |tour| (tour.asked, !tour.stops.is_empty()));
        match list {
            // The one that waits; none does: the one that has one already, corrected.
            Some((id, review)) if !asked && (review.tour.asked || !review.tour.stops.is_empty() || !had) => {
                Some((Of::List(id), review.files().iter().collect()))
            }
            _ => (!files.is_empty()).then(|| (Of::Code(of), files.iter().collect())),
        }
    }

    /// The review list of `checkout` that task    /// The review list of the checkout at `root` in workspace `space`, its change read.
    fn tour_list(&self, space: &Owner, root: &str) -> Option<PaneId> {
        let of = |id: PaneId| {
            self.pane_space(id) == Some(space)
                && matches!(self.pane(id).map(|p| &p.kind), Some(Kind::Review { root: of }) if of == root)
        };
        let read = self.reviews.iter().filter(|(id, review)| !review.files().is_empty() && of(**id));
        // The one it was asked about, of two.
        read.max_by_key(|(_, review)| review.tour.asked).map(|(id, _)| *id)
    }

    /// `review_tour` of `checkout` from task `task`'s agent: why `stops` are not taken, if they are not.
    pub fn tour_refused(&self, task: TaskId, checkout: &str, stops: &[Stop]) -> Option<String> {
        let Some((of, files)) = self.toured(task, checkout) else {
            return Some(NO_REVIEW.into());
        };
        // A stop of a code view closed, or on another checkout, is under nobody's eyes.
        let seen = match &of {
            Of::List(_) => true,
            Of::Code(of) => self.code_open() && self.code_tour().as_ref() == Some(of),
        };
        if seen && self.tour_at(&of).is_some_and(|tour| tour.at.is_some()) {
            return Some(ON_ONE.into());
        }
        if stops.is_empty() || stops.len() > MAX_STOPS {
            return Some(format!("a tour has 1 to {MAX_STOPS} stops"));
        }
        let holds = |text: &str, most| (1..=most).contains(&clean(text).trim().chars().count());
        stops.iter().enumerate().find_map(|(n, stop)| {
            let Some(file) = files.iter().find(|file| file.path == stop.file) else {
                return Some(format!("stop {}: its file is not one of the change's, from the checkout's top", n + 1));
            };
            let why = if file.binary || file.added + file.removed == 0 {
                "no line of its file changed".to_string()
            } else if stop.line == 0 {
                "lines count from 1".into()
            } else if !holds(&stop.title, MAX_TITLE) {
                format!("its title is 1 to {MAX_TITLE} characters")
            } else if !holds(&stop.text, MAX_TEXT) {
                format!("its text is 1 to {MAX_TEXT} characters")
            } else {
                return None;
            };
            Some(format!("stop {}: {why}", n + 1))
        })
    }

    /// The agent's tour: kept until the user starts it, said once if they asked. It replaces the one before.
    pub(super) fn tour_offered(&mut self, task: TaskId, checkout: &str, stops: Vec<Stop>, effects: &mut Vec<Effect>) {
        if self.tour_refused(task, checkout, &stops).is_some() {
            return;
        }
        let Some((of, _)) = self.toured(task, checkout) else { return };
        let Some(tour) = self.tour_at_mut(&of) else { return };
        let n = stops.len();
        if std::mem::take(&mut tour.asked) {
            let stops = if n == 1 { "stop" } else { "stops" };
            effects.push(Effect::Told { text: format!("The tour is ready: {n} {stops}. gt takes it") });
        }
        let files = std::mem::take(&mut tour.files);
        *tour = Tour { stops, by: Some(task), comments: vec![None; n], files, ..Default::default() };
    }

    /// The next or previous stop of review `list`; past the last, the tour ends.
    fn tour_step(&mut self, list: PaneId, forward: bool, effects: &mut Vec<Effect>) {
        let Some(tour) = self.tour_in(list) else { return };
        match (tour.at, forward) {
            (None, _) => self.tour_go(list, 0, true, effects),
            (Some(at), true) => self.tour_go(list, at + 1, true, effects),
            (Some(0), false) => {}
            (Some(at), false) => self.tour_go(list, at - 1, false, effects),
        }
    }

    /// Stop `n` of review `list`, or the next that way whose file is still in the change: its diff
    /// opened, its words on their line once that is read (`settle_tours`).
    fn tour_go(&mut self, list: PaneId, n: usize, forward: bool, effects: &mut Vec<Effect>) {
        // A stop is of the whole change: no commit of it stays picked.
        if list == RAIL {
            self.rail_commit_pick(None, effects);
        }
        let Some(tour) = self.tour_in(list) else { return };
        let files: Vec<&File> = match self.reviews.get(&list) {
            Some(review) => review.files().iter().collect(),
            None => self.rail_files(),
        };
        let there = |n: &usize| tour.stops.get(*n).is_some_and(|stop| files.iter().any(|on| on.path == stop.file));
        let to = if forward { (n..tour.stops.len()).find(there) } else { (0..=n).rev().find(there) };
        let Some(n) = to else {
            if forward {
                self.tour_end(list);
            }
            return;
        };
        let (stop, by, had) = (tour.stops[n].clone(), tour.by, tour.comments[n]);
        let along = self.by_user && !tour.city_left;
        if let Some(tour) = self.tour_mut(list) {
            (tour.at, tour.going) = (Some(n), true);
        }
        let root = match self.pane(list).map(|p| &p.kind) {
            Some(Kind::Review { root }) => Some(root.clone()),
            _ => self.empty_folder(At::Rail).filter(|_| list == RAIL).map(String::from),
        };
        if let Some(root) = root.filter(|_| along) {
            self.city_stop_at(list, &root, n, effects);
        }
        if !self.by_user {
            self.city_stop_missed(list);
        }
        // Its file on show already: the view goes there, never read again.
        let pick = Pick::File(stop.file.clone());
        let shows = |id: &&PaneId| {
            let read = self.viewers.get(id).is_some_and(|view| view.selectable() && !view.again);
            read && self.shown_panes().contains(id) && self.review_diff(**id) == Some((list, pick.clone()))
        };
        if list == RAIL {
            // Not committed first, unless no line of it is (its mode alone).
            let changes = self.rail_change().map(|(_, files)| files).unwrap_or_default();
            let area = changes.iter().find(|(_, file)| file.path == stop.file && file.added + file.removed > 0);
            let Some(area) = area.map(|(area, _)| *area).or_else(|| self.rail_area(&stop.file)) else { return };
            self.rail_file(area, &stop.file, None);
            // Started from the files' rows: its next keys are the diff's.
            self.rail_rows_clicked();
        } else {
            match self.viewers.keys().find(shows).copied() {
                Some(id) => self.focus(id, effects),
                None => self.review_pick(list, &stop.file, effects),
            }
        }
        let Some(pane) = self.tour_diff(list) else { return };
        // The other side has none of its lines; a deleted file's are all before.
        let gone = |view: &Viewer| matches!(view.read, Read::Diff { gone: true, .. });
        if self.viewers.get(&pane).is_some_and(|view| view.before && !gone(view)) {
            self.diff_side(pane, false);
        }
        if !self.diff_comments.iter().any(|c| Some(c.id) == had) {
            let Some(place) = self.comment_place(pane) else { return };
            self.next_comment += 1;
            let id = self.next_comment;
            // Its rows are the shell's to say (`CommentsAnchor`): drawn on none till then.
            self.diff_comments.push(DiffComment {
                id,
                rows: [u32::MAX; 2],
                lines: Some([stop.line; 2]),
                said: vec![format!("{}\n{}", clean(&stop.title).trim(), clean(&stop.text).trim())],
                agents: vec![0],
                sent: 1,
                asked: by,
                tour: true,
                ..place
            });
            if let Some(tour) = self.tour_mut(list) {
                tour.comments[n] = Some(id);
            }
        }
        if self.viewers.get(&pane).is_some_and(|view| view.selectable()) {
            effects.push(Effect::CommentsAnchor { pane });
        }
    }

    /// The diff review `list`'s stop is in: the focused one it opened.
    fn tour_diff(&self, list: PaneId) -> Option<PaneId> {
        if list == RAIL {
            return self.rail_open().filter(|open| !open.brief).map(|_| RAIL);
        }
        self.focused.filter(|id| self.viewers.get(id).is_some_and(|view| view.opener == Some(list)))
    }

    pub(super) fn tour_end(&mut self, list: PaneId) {
        let taken = self.city_change(At::Rail).filter(|_| list == RAIL).map(change_id);
        if let Some(tour) = self.tour_mut(list) {
            (tour.at, tour.city_left, tour.taken) = (None, false, taken);
        }
    }

    /// After every step: the stop gone to in focus once its file is read; the words of one left go,
    /// unless the user answered there.
    pub(super) fn settle_tours(&mut self, effects: &mut Vec<Effect>) {
        let typed = self.typed_on();
        let on: Vec<u32> = self.tours().filter_map(Tour::comment).collect();
        self.diff_comments.retain(|c| !c.passing() || on.contains(&c.id) || typed == Some(c.id));
        let going = self.reviews.keys().copied().chain([RAIL]).filter_map(|list| Some((list, self.tour_in(list)?)));
        let going = going.filter(|(_, tour)| tour.going);
        let going: Vec<_> = going.filter_map(|(list, tour)| Some((list, tour.comment()?))).collect();
        for (list, comment) in going {
            let shown = |id: &PaneId| {
                let view = self.viewers.get(id);
                view.is_some_and(|view| !view.again && matches!(view.read, Read::Diff { .. }))
                    && self.drawn_comments(*id).iter().any(|c| c.id == comment)
            };
            let Some(pane) = self.tour_diff(list).filter(shown) else { continue };
            if let Some(tour) = self.tour_mut(list) {
                tour.going = false;
            }
            effects.extend(self.comment_show(pane, comment));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::diff_comments::Anchored;
    use super::*;
    use crate::model::rail_review::Step;
    use crate::model::side_rail::Act;
    use crate::model::{Action, Origin, Repo};
    use crate::review::{File, bases};
    use crate::talk::Subject;

    const ROOT: &str = "/code/app";

    fn stop(file: &str, line: u32, title: &str) -> Stop {
        Stop { file: file.into(), line, title: title.into(), text: "why it matters".into() }
    }

    /// Another pull request's tour names its commit; a branch's name is never in a command to paste.
    #[test]
    fn a_tour_of_another_pull_request_names_its_commit() {
        let head = "e".repeat(40);
        let said = ask(ROOT, "origin/x;$(id)", Some(&head));
        assert!(
            said.contains(&format!("commit {head}'s diff vs origin/x;$(id),")) && !said.contains("git diff"),
            "{said}"
        );
        assert!(ask(ROOT, crate::review::LAST_COMMIT, Some(&head)).contains(&format!("vs {head}~1,")));
        assert!(ask(ROOT, "main", None).contains("(its diff vs main)"));
    }

    /// The review of a listed checkout in the workspace of a task whose agent waits; the first file's
    /// diff has the keyboard. The list, and the task.
    fn reviewed() -> (Model, PaneId, TaskId) {
        let mut m = crate::model::chat::tests::two_live();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.open_review_list(ROOT);
        let list = m.focused.unwrap_or_default();
        assert!(matches!(m.pane(list).map(|p| &p.kind), Some(Kind::Review { .. })));
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: crate::review::Status::Modified,
            added: 4,
            removed: 1,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let files = Some(vec![file("src/a.rs"), file("src/b.rs")]);
        let (root, asked, base) = (ROOT.to_string(), bases(None), Some("main".into()));
        let read = Action::ReviewListed { root, asked, base, files, cut: false, head: None };
        m.update(read.sent_by(Origin::System));
        m.update(Action::ReviewKey { key: "enter".into() });
        read_diff(&mut m, "src/a.rs");
        let Some(task) = m.space().task() else { panic!("a task's space") };
        (m, list, task)
    }

    fn read_diff(m: &mut Model, file: &str) -> Vec<Effect> {
        let read = Read::Diff {
            rows: 50,
            hunks: vec![5],
            ends: vec![],
            added: 4,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        let pane = m.focused.unwrap_or_default();
        let effects =
            m.update(Action::ViewerRead { pane, path: format!("{ROOT}/{file}"), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane, top: 0, most: 45, page: 10 }.sent_by(Origin::System));
        effects
    }

    /// The shell's answer to `CommentsAnchor`: each comment with no place yet, one row under its line.
    fn place(m: &mut Model) -> Vec<Effect> {
        let pane = m.focused.unwrap_or_default();
        let moved = (m.viewer_comments(pane).iter())
            .filter(|c| c.quote.is_empty())
            .map(|c| {
                let row = c.lines.map_or(0, |[line, _]| line);
                let (rows, quote) = (Some([row, row]), vec![format!("+line {row}")]);
                Anchored { id: c.id, rows, lines: c.lines, on: None, quote }
            })
            .collect();
        m.update(Action::DiffCommentsAnchored { pane, moved }.sent_by(Origin::System))
    }

    fn keys(m: &mut Model, typed: &str) -> Vec<Effect> {
        typed.chars().flat_map(|key| m.update(Action::ViewerKey { key: key.into() })).collect()
    }

    fn touring(m: &Model) -> Touring {
        m.focused.and_then(|id| m.diff_tour(id)).map_or(Touring::None, |(_, touring)| touring)
    }

    fn offer(m: &mut Model, task: TaskId, stops: Vec<Stop>) -> Vec<Effect> {
        m.update(Action::TourOffered { task, checkout: ROOT.into(), stops }.sent_by(Origin::Socket))
    }

    fn two() -> Vec<Stop> {
        vec![stop("src/b.rs", 20, "The limit"), stop("src/a.rs", 7, "The wait")]
    }

    #[test]
    fn gt_asks_the_agent_and_its_tour_waits_until_the_user_starts_it() {
        let (mut m, list, task) = reviewed();
        let asked = |effects: &[Effect]| {
            let to = |e: &&Effect| matches!(e, Effect::AgentSend { task: to, text } if *to == Subject::Task(task) && text.contains("review_tour") && text.contains("vs main") && text.contains(ROOT));
            effects.iter().filter(to).count()
        };
        m.update(Action::ViewerKey { key: "g".into() });
        let by_client = m.update(Action::ViewerKey { key: "t".into() }.sent_by(Origin::Socket));
        assert_eq!((asked(&by_client), touring(&m)), (0, Touring::None), "a message is the user's");
        m.update(Action::ReviewTour { pane: list }.sent_by(Origin::Socket));
        assert_eq!(touring(&m), Touring::None);
        m.update(Action::ViewerKey { key: "escape".into() });
        let effects = keys(&mut m, "gt");
        assert_eq!((asked(&effects), touring(&m)), (1, Touring::Asked), "{effects:?}");
        assert_eq!(asked(&keys(&mut m, "gt")), 0, "asked once while it works");
        let (was, comments) = (m.focused, m.diff_comments.len());
        let told = offer(&mut m, task, two());
        assert!(told.iter().any(|e| matches!(e, Effect::Told { text } if text.contains("2 stops"))), "{told:?}");
        assert_eq!((touring(&m), m.focused, m.diff_comments.len()), (Touring::Ready(2), was, comments));
        assert!(!offer(&mut m, task, two()).iter().any(|e| matches!(e, Effect::Told { .. })), "not asked for: quiet");
    }

    #[test]
    fn stops_open_their_file_with_the_agents_words_on_their_line() {
        let (mut m, list, task) = reviewed();
        offer(&mut m, task, two());
        keys(&mut m, "gt");
        let pane = m.focused.unwrap_or_default();
        assert_eq!(m.review(list).and_then(|r| r.selected.clone()), Some(Pick::File("src/b.rs".into())));
        assert_eq!((touring(&m), m.drawn_comments(pane).len()), (Touring::At(1, 2), 0), "not read yet");
        assert!(read_diff(&mut m, "src/b.rs").contains(&Effect::CommentsAnchor { pane }));
        place(&mut m);
        let at = m.focused_thread(pane).cloned();
        let Some(at) = at else { panic!("the stop has the focus") };
        assert_eq!((at.rows, at.said[0].as_str(), at.quote.len()), ([20, 20], "The limit\nwhy it matters", 1));
        assert_eq!((m.tour_stop(at.id), at.waits()), (Some((1, 2)), false));
        assert_eq!(m.viewer(pane).map(|view| view.top), Some(17), "some of the code before it too");
        // On: the one left goes, and the next is in the other file.
        keys(&mut m, "]t");
        read_diff(&mut m, "src/a.rs");
        place(&mut m);
        let said = |m: &Model| m.diff_comments.iter().map(|c| c.said[0].clone()).collect::<Vec<_>>();
        assert_eq!((said(&m), touring(&m)), (vec!["The wait\nwhy it matters".to_string()], Touring::At(2, 2)));
        keys(&mut m, "[t");
        assert_eq!(touring(&m), Touring::At(1, 2));
        keys(&mut m, "[t");
        assert_eq!(touring(&m), Touring::At(1, 2), "the first stays");
        keys(&mut m, "]t]t");
        assert_eq!((touring(&m), m.diff_comments.len()), (Touring::Ready(2), 0), "past the last it ends");
    }

    #[test]
    fn a_stop_answered_stays_and_goes_to_the_agent_and_esc_ends_the_tour() {
        let (mut m, _, task) = reviewed();
        offer(&mut m, task, vec![stop("src/a.rs", 7, "The wait"), stop("src/a.rs", 30, "The end")]);
        let effects = keys(&mut m, "gt");
        let pane = m.focused.unwrap_or_default();
        assert!(effects.contains(&Effect::CommentsAnchor { pane }), "read already: placed at once");
        place(&mut m);
        keys(&mut m, "r");
        assert!(m.inline_input.is_some());
        crate::model::chat::tests::typed(&mut m, "who else calls it?");
        m.update(Action::InlineSubmit);
        let c = &m.diff_comments[0];
        assert_eq!((c.said.len(), c.waits(), m.space_comments().len()), (2, true, 1));
        keys(&mut m, "]t");
        place(&mut m);
        assert_eq!((touring(&m), m.diff_comments.len()), (Touring::At(2, 2), 2), "the answered one stays");
        m.update(Action::ViewerKey { key: "escape".into() });
        assert_eq!((touring(&m), m.diff_comments.len()), (Touring::Ready(2), 1));
        // Its agent answers there, once the user's words were sent.
        assert!(m.comment_unanswerable(task, m.diff_comments[0].id, "two callers").is_some());
        m.update(Action::DiffCommentsSend);
        let id = m.diff_comments[0].id;
        assert_eq!(m.comment_unanswerable(task, id, "two callers"), None);
    }

    #[test]
    fn a_tour_names_files_of_the_change_and_needs_an_open_review() {
        let (mut m, list, task) = reviewed();
        let why = |m: &Model, stops: &[Stop]| m.tour_refused(task, ROOT, stops).unwrap_or_default();
        assert!(why(&m, &[]).contains("1 to 12"));
        assert!(why(&m, &[stop("src/a.rs", 1, "ok"), stop("/etc/hosts", 1, "x")]).starts_with("stop 2: its file"));
        assert!(why(&m, &[stop("src/a.rs", 0, "x")]).contains("from 1"));
        assert!(why(&m, &[stop("src/a.rs", 1, "\u{7} ")]).contains("title"), "nothing shows");
        assert_eq!(m.tour_refused(task + 1, ROOT, &two()), Some(NO_REVIEW.into()), "another workspace's");
        assert_eq!(m.tour_refused(task, "/code/other", &two()), Some(NO_REVIEW.into()), "another checkout's");
        // A file that left the change since is stepped over.
        offer(&mut m, task, two());
        if let Some(review) = m.reviews.get_mut(&list) {
            let mut change = (*review.change).clone();
            if let Listing::Read { files, .. } = &mut change.listing {
                files.retain(|file| file.path != "src/b.rs");
            }
            review.change = change.clone().into();
            m.changes.insert(ROOT.into(), change.into());
        }
        keys(&mut m, "gt");
        assert_eq!(touring(&m), Touring::At(2, 2));
    }

    #[test]
    fn esc_ends_the_tour_after_the_code_was_read_and_no_new_one_takes_a_stop_away() {
        let (mut m, list, task) = reviewed();
        offer(&mut m, task, vec![stop("src/a.rs", 7, "The wait")]);
        keys(&mut m, "gt");
        place(&mut m);
        // Its own agent cannot keep it by a reply, nor put another in its place.
        assert!(m.comment_unanswerable(task, m.diff_comments[0].id, "more").is_some());
        assert_eq!(m.tour_refused(task, ROOT, &two()), Some(ON_ONE.into()));
        offer(&mut m, task, two());
        assert_eq!((touring(&m), m.diff_comments.len()), (Touring::At(1, 1), 1));
        keys(&mut m, "j");
        assert!(m.focused.is_some_and(|pane| m.focused_thread(pane).is_none()) && m.viewer_takes("escape"));
        m.update(Action::ViewerKey { key: "escape".into() });
        assert_eq!((touring(&m), m.diff_comments.len()), (Touring::Ready(1), 0));
        assert!(!m.viewer_takes("escape"));
        // The list's own keys: `gt` starts it, `]t` steps, Esc ends it.
        m.update(Action::Focus { pane: list });
        let press = |m: &mut Model, key: &str, origin| {
            assert!(m.review_takes(key), "{key}");
            m.update(Action::ReviewKey { key: key.into() }.sent_by(origin));
        };
        press(&mut m, "g", Origin::User);
        press(&mut m, "t", Origin::User);
        assert_eq!(touring(&m), Touring::At(1, 1));
        m.update(Action::Focus { pane: list });
        press(&mut m, "escape", Origin::User);
        assert_eq!(m.review(list).map(|r| r.tour.touring()), Some(Touring::Ready(1)));
        // Asking is the user's, from the list too.
        if let Some(review) = m.reviews.get_mut(&list) {
            review.tour = Tour::default();
        }
        press(&mut m, "g", Origin::Socket);
        press(&mut m, "t", Origin::Socket);
        assert_eq!(m.review(list).map(|r| r.tour.touring()), Some(Touring::None));
        press(&mut m, "t", Origin::User);
        assert_eq!(m.review(list).map(|r| r.tour.touring()), Some(Touring::Asked));
    }

    #[test]
    fn with_no_agent_the_new_task_joins_the_reviews_workspace() {
        let (mut m, _, task) = reviewed();
        m.chats.iter_mut().filter(|chat| chat.subject == Subject::Task(task)).for_each(|c| c.transcript.live = false);
        let space = m.space().clone();
        keys(&mut m, "gt");
        assert!(m.compose.is_some());
        assert_eq!(m.compose_joined(), Some(space));
    }

    #[test]
    fn a_deleted_files_stops_stay_on_the_side_it_has() {
        let (mut m, _, task) = reviewed();
        let pane = m.focused.unwrap_or_default();
        if let Some(view) = m.viewers.get_mut(&pane) {
            if let Read::Diff { gone, .. } = &mut view.read {
                *gone = true;
            }
            view.before = true;
        }
        offer(&mut m, task, vec![stop("src/a.rs", 7, "The wait")]);
        keys(&mut m, "gt");
        assert_eq!((touring(&m), m.viewer(pane).map(|view| view.before)), (Touring::At(1, 1), Some(true)));
    }

    use crate::model::city::{At, CameraStep};
    use crate::space::View;

    /// `reviewed`, its tour of two stops offered, and a city pane of its checkout beside, turned by the
    /// user; the diff has the keyboard. The city, and that view.
    fn beside_a_city() -> (Model, At, View) {
        let (mut m, _, task) = reviewed();
        let diff = m.focused;
        // Its tab was opened in the checkout.
        let tab = m.active;
        m.tabs[tab].folder = Some(ROOT.into());
        m.update(Action::CityPane { axis: crate::layout::Axis::Right });
        let at = At::Pane(m.focused.unwrap_or_default());
        assert!(m.dedicated_city(at) && m.empty_folder(at) == Some(ROOT));
        moved(&mut m, at, CameraStep::Orbit { yaw: 30., pitch: 0. });
        let own = m.city_view(at);
        m.update(Action::Focus { pane: diff.unwrap_or_default() });
        offer(&mut m, task, two());
        (m, at, own)
    }

    fn moved(m: &mut Model, at: At, step: CameraStep) -> Vec<Effect> {
        m.update(Action::CityCamera { at, step }.sent_by(Origin::User))
    }

    /// The shell's answer: the stop's building seen from `zoom`; none: it has no building.
    fn framed(m: &mut Model, at: At, zoom: Option<f32>) {
        let view = zoom.map(|zoom| View { zoom, ..View::default() });
        m.update(Action::CityCamera { at, step: CameraStep::Stop { view } }.sent_by(Origin::System));
    }

    #[test]
    fn the_city_goes_to_each_stop_and_back_once_the_tour_ends() {
        let (mut m, at, own) = beside_a_city();
        assert_eq!((m.city_stop_due(), m.city_view(at)), (None, own), "an offer moves nothing");
        keys(&mut m, "gt");
        assert_eq!((m.city_stop_due(), m.city_stop(at)), (Some((at, "src/b.rs")), Some((1, "src/b.rs"))));
        assert!(m.tour(at).is_none() && !m.can_visit(at, crate::tasks::Caller::Anyone), "no agent's to guide");
        let step = CameraStep::Stop { view: Some(View { zoom: 0.2, ..View::default() }) };
        m.update(Action::CityCamera { at, step }.sent_by(Origin::Socket));
        assert_eq!(m.city_view(at), own, "a client answers for no shell");
        framed(&mut m, at, Some(0.4));
        assert_eq!((m.city_stop_due(), m.city_view(at).zoom), (None, 0.4));
        keys(&mut m, "]t");
        assert_eq!(m.city_stop_due(), Some((at, "src/a.rs")));
        framed(&mut m, at, None);
        assert_eq!((m.city_stop_due(), m.city_view(at).zoom), (None, 0.4), "no building: it stays");
        let from = m.city_view(at);
        let effects = keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_view(at), m.city_stop(at)), (Touring::Ready(2), own, None));
        assert!(effects.contains(&Effect::CityBack { at, from }), "{effects:?}");
        assert!(!keys(&mut m, "]t").iter().any(|e| matches!(e, Effect::CityBack { .. })));
    }

    #[test]
    fn a_city_the_user_moves_leaves_the_tour_until_it_starts_again() {
        let (mut m, at, _) = beside_a_city();
        keys(&mut m, "gt");
        framed(&mut m, at, Some(0.4));
        moved(&mut m, at, CameraStep::Grab);
        moved(&mut m, at, CameraStep::Let);
        assert!(m.city_stop(at).is_some(), "a click moves nothing");
        moved(&mut m, at, CameraStep::Zoom { factor: 0.5, about: [0.; 3] });
        let theirs = m.city_view(at);
        assert_eq!(m.city_stop(at), None);
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_stop_due(), m.city_view(at)), (Touring::At(2, 2), None, theirs));
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_view(at)), (Touring::Ready(2), theirs), "where the user has it");
        keys(&mut m, "gt");
        assert_eq!(m.city_stop_due(), Some((at, "src/b.rs")));
        // Started again with no end between, too.
        moved(&mut m, at, CameraStep::Orbit { yaw: 5., pitch: 0. });
        assert_eq!(m.city_stop_due(), None);
        keys(&mut m, "gt");
        assert_eq!(m.city_stop_due(), Some((at, "src/b.rs")));
    }

    /// Esc on a drag: along again, and still back to the user's own view. A card's glide is no move of theirs.
    #[test]
    fn a_cancelled_drag_and_a_cards_glide_keep_the_tour() {
        let (mut m, at, own) = beside_a_city();
        keys(&mut m, "gt");
        framed(&mut m, at, Some(0.4));
        moved(&mut m, at, CameraStep::Grab);
        moved(&mut m, at, CameraStep::Orbit { yaw: 9., pitch: 0. });
        assert_eq!(m.city_stop(at), None);
        moved(&mut m, at, CameraStep::Cancel);
        assert_eq!((m.city_stop(at), m.city_view(at).zoom), (Some((1, "src/b.rs")), 0.4));
        moved(&mut m, at, CameraStep::Card(View { zoom: 0.3, ..View::default() }));
        keys(&mut m, "]t");
        assert_eq!(m.city_stop_due(), Some((at, "src/a.rs")));
        // Ended with the button down: Esc on it gives the user's own back.
        moved(&mut m, at, CameraStep::Grab);
        moved(&mut m, at, CameraStep::Orbit { yaw: 9., pitch: 0. });
        keys(&mut m, "]t");
        moved(&mut m, at, CameraStep::Cancel);
        assert_eq!((touring(&m), m.city_view(at)), (Touring::Ready(2), own));
    }

    /// A city opened mid-tour and moved before the next step is the user's; one moved while the tour is in
    /// another is no answer to it.
    #[test]
    fn a_city_moved_before_the_tour_reaches_it_is_left() {
        let (mut m, _, task) = reviewed();
        let (diff, tab) = (m.focused.unwrap_or_default(), m.active);
        m.tabs[tab].folder = Some(ROOT.into());
        offer(&mut m, task, two());
        keys(&mut m, "gt");
        m.update(Action::CityPane { axis: crate::layout::Axis::Right });
        let at = At::Pane(m.focused.unwrap_or_default());
        moved(&mut m, at, CameraStep::Orbit { yaw: 30., pitch: 0. });
        m.update(Action::Focus { pane: diff });
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_stop_due()), (Touring::At(2, 2), None));
        keys(&mut m, "gt");
        assert_eq!(m.city_stop_due(), Some((at, "src/b.rs")));
        m.update(Action::CityPane { axis: crate::layout::Axis::Down });
        let other = At::Pane(m.focused.unwrap_or_default());
        moved(&mut m, other, CameraStep::Orbit { yaw: 30., pitch: 0. });
        assert_eq!(m.city_stop_due(), Some((at, "src/b.rs")));
        // An agent's Show in the other: this one goes back.
        framed(&mut m, at, Some(0.4));
        moved(&mut m, other, CameraStep::Tour);
        assert!(m.city_view(at).zoom == 1. && m.city_stop(at).is_none() && m.tour(other).is_some());
    }

    /// The side rail's city is every workspace's of the checkout: moved from another, it is the user's; under an app
    /// it is not on show.
    #[test]
    fn the_rails_city_goes_along_whatever_the_workspace() {
        use crate::model::displays::Display;
        use crate::model::side_rail::Act;
        let (mut m, _, task) = reviewed();
        let tab = m.active;
        m.tabs[tab].folder = Some(ROOT.into());
        let display = |uid: &str, x: f64| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            Display { uid: uid.into(), frame, visible: Some(frame), scale: 2. }
        };
        let displays = vec![display("a", -1920.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Code));
        offer(&mut m, task, two());
        keys(&mut m, "gt");
        assert_eq!(m.city_stop_due(), Some((At::Rail, "src/b.rs")));
        framed(&mut m, At::Rail, Some(0.4));
        let other = m.tasks.all().map(|task| task.id).find(|id| *id != task).unwrap_or_default();
        m.update(Action::SpaceOpen { space: crate::model::Owner::Task { id: other } });
        assert_eq!(m.space().task(), Some(other));
        let shown = m.active;
        m.tabs[shown].folder = Some(ROOT.into());
        assert!(m.city_stop(At::Rail).is_some());
        moved(&mut m, At::Rail, CameraStep::Orbit { yaw: 30., pitch: 0. });
        let theirs = m.city_view(At::Rail);
        m.update(Action::SpaceOpen { space: crate::model::Owner::Task { id: task } });
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_stop_due(), m.city_view(At::Rail)), (Touring::At(2, 2), None, theirs));
        m.update(Action::SideRail(Act::Covered).sent_by(Origin::System));
        keys(&mut m, "gt");
        assert_eq!((touring(&m), m.city_stop_due()), (Touring::At(1, 2), None));
    }

    /// A client's steps away and back do not call the camera to the stop the user was at.
    #[test]
    fn a_clients_steps_leave_no_stop_due() {
        let (mut m, at, _) = beside_a_city();
        keys(&mut m, "gt");
        for key in ["]", "t", "[", "t"] {
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::Socket));
        }
        assert_eq!((touring(&m), m.city_stop_due(), m.city_stop(at).is_some()), (Touring::At(1, 2), None, true));
    }

    #[test]
    fn only_the_users_step_moves_a_city_and_none_is_opened() {
        let (mut m, at, own) = beside_a_city();
        for key in ["]", "t"] {
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::Socket));
        }
        assert_eq!((touring(&m), m.city_stop_due(), m.city_view(at)), (Touring::At(1, 2), None, own));
        // One too small to draw is not on show.
        let At::Pane(small) = at else { return };
        m.update(Action::CitySmall { panes: vec![small] }.sent_by(Origin::System));
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_stop_due()), (Touring::At(2, 2), None));
        let (mut m, _, task) = reviewed();
        offer(&mut m, task, two());
        let panes = m.panes.len();
        keys(&mut m, "gt");
        assert_eq!((m.city_stop_due(), m.panes.len()), (None, panes));
    }

    /// However it ends: its list closed. Its city closed first: nothing to go back.
    #[test]
    fn a_closed_list_gives_the_city_back_and_a_closed_city_is_let_go() {
        let (mut m, at, own) = beside_a_city();
        let list = m.focused.and_then(|id| m.diff_tour(id)).map(|(list, _)| list);
        keys(&mut m, "gt");
        framed(&mut m, at, Some(0.4));
        m.update(Action::Close { pane: list });
        assert_eq!((m.city_view(at), m.city_stop(at)), (own, None));
        let (mut m, at, _) = beside_a_city();
        keys(&mut m, "gt");
        framed(&mut m, at, Some(0.4));
        let At::Pane(pane) = at else { return };
        let effects = m.update(Action::Close { pane: Some(pane) });
        assert!(!effects.iter().any(|e| matches!(e, Effect::CityBack { .. })), "{effects:?}");
        keys(&mut m, "]t");
        assert_eq!((touring(&m), m.city_stop_due()), (Touring::At(2, 2), None));
    }

    /// An agent's tour of that city gives way, its view before still the one to go back to; a follow of
    /// the terminal waits.
    #[test]
    fn a_reviews_tour_takes_the_city_from_an_agents_and_holds_a_follow() {
        let (mut m, at, own) = beside_a_city();
        moved(&mut m, at, CameraStep::Tour);
        let view = View { zoom: 0.3, ..View::default() };
        let visit = CameraStep::Visit { caller: crate::tasks::Caller::Anyone, view, trail: vec![] };
        m.update(Action::CityCamera { at, step: visit }.sent_by(Origin::Socket));
        assert_eq!(m.city_view(at), view);
        keys(&mut m, "gt");
        framed(&mut m, at, Some(0.4));
        keys(&mut m, "]t]t");
        assert_eq!((m.city_view(at), m.tour(at)), (own, None));
        moved(&mut m, at, CameraStep::Follow);
        keys(&mut m, "gt");
        assert_eq!((m.following_city(), m.city_terminal()), (Some(at), None));
    }

    /// The Code view over the same task's checkout, `src/a.rs`'s diff open with the keyboard; no review list.
    fn coded() -> (Model, TaskId) {
        let mut m = crate::model::chat::tests::two_live();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        let space = m.space().clone();
        m.tabs.iter_mut().filter(|tab| tab.space == space).for_each(|tab| tab.folder = Some(ROOT.into()));
        let display = |uid: &str, x| {
            let frame = crate::ax::Frame::new(x, 0., 1920., 1080.);
            crate::model::displays::Display { uid: uid.into(), frame, scale: 2., visible: None }
        };
        let displays = vec![display("a", -1920.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        let file = |path: &str| File {
            path: path.into(),
            from: None,
            status: crate::review::Status::Modified,
            added: 4,
            removed: 1,
            commits: 0,
            seen: "1".into(),
            binary: false,
            kept: false,
        };
        let asked = m.changes_asked().iter().find(|(of, ..)| *of == ROOT).map(|(_, bases, _)| bases.to_vec());
        let head = Action::ReviewHead { root: ROOT.into(), head: Some("1".into()), listed: true };
        m.update(head.sent_by(Origin::System));
        let files = Some(vec![file("src/a.rs"), file("src/b.rs")]);
        let (root, asked, base) = (ROOT.to_string(), asked.unwrap_or_default(), Some("main".into()));
        let read = Action::ReviewListed { root, asked, base, files, cut: false, head: None };
        m.update(read.sent_by(Origin::System));
        m.update(Action::CityDiff { at: At::Rail, id: "src/a.rs".into(), hunk: None }.sent_by(Origin::User));
        code_read(&mut m);
        m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        let Some(task) = m.space().task() else { panic!("a task's space") };
        (m, task)
    }

    /// The shell read the diff open there, and said where its stop is.
    fn code_read(m: &mut Model) -> Vec<Effect> {
        let Some(of) = m.rail_reads() else { return Vec::new() };
        let (hunks, ends) = (vec![5], vec![6]);
        let (folds, moved) = (vec![], vec![]);
        let read = Read::Diff { rows: 50, hunks, ends, added: 4, removed: 1, cut: false, gone: false, folds, moved };
        let effects = m.update(Action::SideRail(Act::Read { of, read }).sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: RAIL, top: 0, most: 45, page: 10 }.sent_by(Origin::System));
        let moved = (m.viewer_comments(RAIL).iter().filter(|c| c.quote.is_empty()))
            .map(|c| {
                let row = c.lines.map_or(0, |[line, _]| line);
                Anchored { id: c.id, rows: Some([row, row]), lines: c.lines, on: None, quote: vec!["+line".into()] }
            })
            .collect();
        m.update(Action::DiffCommentsAnchored { pane: RAIL, moved }.sent_by(Origin::System));
        effects
    }

    #[test]
    fn the_code_view_has_the_tour_too() {
        let (mut m, task) = coded();
        let at = |m: &Model| m.touring(RAIL);
        let file = |m: &Model| m.rail_diff().map(|(path, _)| path.to_string());
        assert_eq!(at(&m), Some(Touring::None));
        m.update(Action::ReviewTour { pane: RAIL }.sent_by(Origin::Socket));
        assert_eq!(at(&m), Some(Touring::None), "the user's alone");
        let effects = keys(&mut m, "gt");
        let sent = |e: &Effect| matches!(e, Effect::AgentSend { text, .. } if text.contains("review_tour") && text.contains(ROOT));
        assert!(effects.iter().any(sent) && at(&m) == Some(Touring::Asked), "{effects:?}");
        // Closed meanwhile: it comes all the same, and opens nothing.
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!(at(&m), None);
        assert_eq!(m.tour_refused(task + 1, ROOT, &two()).as_deref(), Some(NO_REVIEW), "another workspace's agent");
        assert!(m.tour_refused(task, ROOT, &[stop("gone.rs", 1, "x")]).is_some_and(|why| why.starts_with("stop 1:")));
        assert_eq!(m.tour_refused(task, ROOT, &two()), None);
        offer(&mut m, task, two());
        assert!(m.diff_comments.is_empty());
        m.update(Action::SideRail(Act::Code).sent_by(Origin::User));
        assert_eq!(at(&m), Some(Touring::Ready(2)));
        // By its button, the keyboard on the files' rows: its file, its words on their line.
        m.update(Action::SideRail(Act::Review(Step::Rows { on: true })).sent_by(Origin::User));
        m.update(Action::ReviewTour { pane: RAIL }.sent_by(Origin::User));
        assert_eq!((at(&m), file(&m)), (Some(Touring::At(1, 2)), Some("src/b.rs".into())));
        assert_eq!(m.tour_refused(task, ROOT, &two()).as_deref(), Some(ON_ONE));
        code_read(&mut m);
        let on = m.focused_thread(RAIL).map(|c| (c.rows, m.tour_stop(c.id)));
        assert_eq!(on, Some(([20, 20], Some((1, 2)))));
        assert!(!m.rail_rows_keys());
        m.update(Action::SideRail(Act::Review(Step::Keys { on: true })).sent_by(Origin::System));
        keys(&mut m, "]t");
        code_read(&mut m);
        assert_eq!((at(&m), file(&m), m.diff_comments.len()), (Some(Touring::At(2, 2)), Some("src/a.rs".into()), 1));
        keys(&mut m, "]t");
        assert_eq!((at(&m), m.diff_comments.len()), (Some(Touring::Ready(2)), 0), "past the last it ends");
        // Another workspace on the same checkout has none of it, nor a say in it.
        let theirs = Owner::Task { id: task + 1 };
        assert!(m.tour_at(&Of::Code((theirs, ROOT.into()))).is_none());
        // Taken, and the change moved on: another may be asked for.
        let listed = |m: &mut Model, path: &str, seen: &str| {
            let asked = m.changes[ROOT].asked.clone();
            let file = File { seen: seen.into(), path: path.into(), ..m.changes[ROOT].files()[0].clone() };
            let (root, base) = (ROOT.to_string(), Some("main".into()));
            let read = Action::ReviewListed { root, asked, base, files: Some(vec![file]), cut: false, head: None };
            m.update(read.sent_by(Origin::System));
        };
        listed(&mut m, "src/a.rs", "2");
        assert_eq!(at(&m), Some(Touring::None));
        // One not taken yet stays through a commit, not through another branch.
        offer(&mut m, task, vec![stop("src/a.rs", 7, "The wait")]);
        listed(&mut m, "src/a.rs", "3");
        assert_eq!(at(&m), Some(Touring::Ready(1)));
        listed(&mut m, "src/z.rs", "3");
        assert_eq!(at(&m), Some(Touring::None));
    }
}
