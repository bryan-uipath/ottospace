//! The ghost cursor (docs/ai/ghost-cursor.md): a replay of an agent's act on a
//! pane. The shell sends `ActStarted` and `ActEnded` once the act is over (a script's as it starts and ends); the model keeps one act a pane, a newer one replacing it. Where the cursor is and what it
//! marks at a moment is `ghost`, pure: the shell passes the time and where it drew the robot and
//! the header's address, in the pane's points (the page's top left at 0, 0).

use crate::Rect;
use crate::agent_mode::AppUse;
use crate::seal::ease_out;
use crate::tasks::TaskId;

/// Who may say an act started or ended.
pub(crate) const SHELLS_ALONE: &str = "only Taloplex shows an agent's act";

/// The glide from where the cursor was to the target, the mark's stay once the act ended, how
/// long the cursor then waits there for the task's next use of the pane, and its fade, in ms.
pub(crate) const GLIDE_MS: u64 = 300;
pub(crate) const HOLD_MS: u64 = 700;
pub(crate) const LINGER_MS: u64 = 4_000;
pub(crate) const FADE_MS: u64 = 300;

/// A gliding cursor's trail reaches back to where it was this long before, in ms, while that is this many
/// points or more behind it.
const TRAIL_MS: u64 = 110;
const TRAIL: f32 = 9.;

/// A mark comes in, and goes, in ms.
pub(crate) const MARK_IN_MS: u64 = 160;
pub(crate) const MARK_OUT_MS: u64 = 220;
/// A wait's mark stays this long after its last look (`ActKept`, a second or so apart).
const WAIT_HOLD_MS: u64 = 2_500;

/// The wash across a field once typed into, and a reaction's float, in ms.
pub(crate) const WASH_MS: u64 = 500;
pub(crate) const FLOAT_MS: u64 = 1_200;

/// The most characters shown of what was typed (`typed_line`).
const MAX_TYPED: usize = 40;

/// The most characters of an agent's status, and how long one is said: then the act's words are.
pub(crate) const MAX_STATUS: usize = 60;
pub(crate) const STATUS_MS: u64 = 30_000;

/// A point in the pane, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Where the cursor comes from or is bound: the robot, the act's target, the header's address, or the
/// page's top corner, for a use of the whole page with no cursor there yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Robot,
    Target(Rect),
    Header,
    Corner,
}

/// An agent's act on a pane: whose, what, where it was aimed when sent (none: no box to aim at,
/// or it vanished), when, where the cursor came from, and how and when it ended.
///
/// `from`: places and their shares, one unless it was gliding: e.g. a quarter of the way from the
/// robot to the header is `[(Robot, 0.75), (Header, 0.25)]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// Its number: a lower one never replaces it.
    pub id: u64,
    pub task: TaskId,
    pub kind: AppUse,
    /// A click of the right button.
    pub right: bool,
    pub target: Option<Rect>,
    /// Where it is bound with no target.
    pub rest: Place,
    pub at: u64,
    pub from: Vec<(Place, f32)>,
    /// How much of it showed as it set out, 0 to 1: the rest fades in as it glides.
    pub shows: f32,
    /// The task's last use of the pane since (a read too): the cursor waits from then.
    pub used: u64,
    /// A wait's last look: its mark stays a while after.
    pub held: u64,
    /// Done (`true`) or failed, at.
    pub ended: Option<(bool, u64)>,
    /// What it typed or set, as its tag shows it (`typed_line`), unless it failed. On the user's screen alone.
    pub typed: Option<String>,
    /// What its agent says it is doing (`status_line`), and when it said so. On the user's screen alone.
    pub said: Option<(String, u64)>,
    /// The reactions floating off the cursor one after another, each from when.
    pub floats: Vec<(Float, u64)>,
    /// The mark its task's last act still showed as this began: it goes as the cursor leaves.
    pub left: Option<Marked>,
    /// Another task's cursor, and when this one's task took over: it fades where it was.
    pub other: Option<(Box<Act>, u64)>,
}

/// A reaction, a small delight: hello as a task's cursor first comes to a pane, cheers as its
/// turn ends well with the cursor still there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Float {
    Hello,
    Cheers,
}

impl Float {
    pub fn text(self) -> &'static str {
        match self {
            Float::Hello => "👋",
            Float::Cheers => "🥂",
        }
    }
}

/// `text` as the tag's second line quotes it: its first characters on one line, e.g.
/// `Hi Ana, the kickoff moved to Tuesday at…`. None if nothing shows.
pub(crate) fn typed_line(text: &str) -> Option<String> {
    shown_line(text, MAX_TYPED)
}

/// `text` on one line of at most `most` characters that show; none if empty.
fn shown_line(text: &str, most: usize) -> Option<String> {
    let line = crate::capture::plain(text, most);
    (!line.is_empty()).then_some(line)
}

/// A mark, what it is round (none: the whole page, or the header), and how much of it shows, 0 to 1.
pub type Marked = (Mark, Option<Rect>, f32);

/// What the cursor marks once there: a ring for a press, a wash for typing, the whole page for a read, a
/// wait, a scroll, a key cap for a key, the header's address for a navigation; nothing for
/// a target it could not aim at (its tag says the act); a cross for a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Ring,
    Wash,
    Whole,
    KeyCap,
    Address,
    Words,
    Cross,
}

impl Mark {
    pub fn name(self) -> &'static str {
        match self {
            Mark::Ring => "ring",
            Mark::Wash => "wash",
            Mark::Whole => "whole",
            Mark::KeyCap => "key_cap",
            Mark::Address => "address",
            Mark::Words => "words",
            Mark::Cross => "cross",
        }
    }
}

/// `text` as an agent's status is kept: one line of at most `MAX_STATUS` characters that show; none if empty.
pub(crate) fn status_line(text: &str) -> Option<String> {
    shown_line(text, MAX_STATUS)
}

/// The cursor at a moment: its tip, its mark (none while it moves or waits), and whether it moves or fades (the shell asks for frames only then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub at: Point,
    pub mark: Option<Mark>,
    /// How much of the mark shows, 0 to 1.
    pub lit: f32,
    /// Where its trail ends, while it glides and just after.
    pub trail: Option<Point>,
    /// The last act's mark, going, and where the cursor was with it.
    pub left: Option<(Marked, Point)>,
    pub moving: bool,
    /// How much of it shows, 0 to 1.
    pub alpha: f32,
    /// How far the wash is across the field, 0 to 1; none once over.
    pub wash: Option<f32>,
    /// The reaction floating, and how far it is on its way, 0 to 1.
    pub float: Option<(Float, f32)>,
    /// When the picture next changes by itself, at rest: the shell wakes then. None: not until
    /// an action.
    pub wake: Option<u64>,
}

/// Where the shell drew the robot and the header's address, and the page's top corner, in the pane's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    pub robot: Point,
    pub header: Point,
    pub corner: Point,
}

/// A target the cursor can aim at: finite, of no negative size. Anything else is none.
pub(crate) fn aimable(target: Option<Rect>) -> Option<Rect> {
    target.filter(|r| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w >= 0. && r.h >= 0.)
}

/// An act in a word or two, e.g. for its row in the conversation.
pub(crate) fn words(kind: AppUse) -> &'static str {
    match kind {
        AppUse::Click => "clicked",
        AppUse::Hover => "pointed",
        AppUse::Drag => "dragged",
        AppUse::Type => "typed",
        AppUse::Select => "chose an option",
        AppUse::Key => "pressed a key",
        AppUse::Scroll => "scrolled",
        AppUse::Go => "went to an address",
        AppUse::Read => "read",
        AppUse::Look => "looked",
        AppUse::Press => "pressed",
        AppUse::Set => "filled in a field",
        AppUse::Console => "read the console",
        AppUse::Wait => "waited",
        AppUse::Open => "opened",
        AppUse::Network => "listed its requests",
        AppUse::Eval => "ran script",
    }
}

impl Act {
    /// Where it is bound: its target, else where it rests.
    pub fn to(&self) -> Place {
        self.target.map_or(self.rest, Place::Target)
    }

    /// When its mark goes: its stay after the end, never before it arrived. None while the act runs.
    pub(crate) fn marked_until(&self) -> Option<u64> {
        let (_, end) = self.ended?;
        let held = end.max(self.at.saturating_add(GLIDE_MS)).saturating_add(HOLD_MS);
        let waits = self.kind == AppUse::Wait;
        Some(if waits { held.max(self.held.saturating_add(WAIT_HOLD_MS)) } else { held })
    }

    /// When the cursor starts to fade: `LINGER_MS` after its mark went or the task's last use.
    pub(crate) fn leaves(&self) -> Option<u64> {
        Some(self.marked_until()?.max(self.used).saturating_add(LINGER_MS))
    }

    /// The task used the pane again at `at` (a read, a wait): a cursor still there waits longer.
    pub(crate) fn touch(&mut self, at: u64) {
        if self.kind == AppUse::Wait && self.marked_until().is_none_or(|until| at < until) {
            self.held = self.held.max(at);
        }
        if self.leaves().is_none_or(|leaves| at < leaves) {
            self.used = self.used.max(at);
        }
    }

    /// `other` still to fade at `at`, for its task's next act.
    pub(crate) fn others(&self, at: u64) -> Option<(Box<Act>, u64)> {
        self.other.clone().filter(|(_, since)| at < since.saturating_add(FADE_MS))
    }

    /// The mark that goes as the next act begins at `at`: its own, else one still going.
    pub(crate) fn leaves_mark(&self, at: u64) -> Option<Marked> {
        let going = |(mark, of, lit): Marked| {
            let far = at.saturating_sub(self.at) as f32 / MARK_IN_MS as f32;
            (far < 1.).then_some((mark, of, lit * (1. - far)))
        };
        self.marked(at).or_else(|| self.left.and_then(going))
    }

    /// The act failed or landed at `at`. Failed: what it was to type is not shown, it may be a password.
    pub(crate) fn end(&mut self, ok: bool, at: u64) {
        self.ended = Some((ok, at));
        self.typed = self.typed.take().filter(|_| ok);
    }

    /// Its agent's status at `now`, while one holds.
    pub fn said(&self, now: u64) -> Option<&str> {
        self.said.as_ref().filter(|(_, at)| now < at.saturating_add(STATUS_MS)).map(|(text, _)| text.as_str())
    }

    /// What it did in `place` (`pane`, `window`), its tag's second line: `clicked`, `typed “Lisbon”`,
    /// `click failed`.
    pub fn doing(&self, place: &str) -> String {
        let whole = format!("{} this {place}", words(self.kind));
        let looked = format!("looked at this {place}");
        let (did, name) = match self.kind {
            AppUse::Click if self.right => ("right-clicked", "right-click"),
            AppUse::Click => (words(self.kind), "click"),
            AppUse::Hover => (words(self.kind), "hover"),
            AppUse::Drag => (words(self.kind), "drag"),
            AppUse::Type => (words(self.kind), "typing"),
            AppUse::Select => ("chose", "choosing"),
            AppUse::Key => (words(self.kind), "key press"),
            AppUse::Scroll => (words(self.kind), "scroll"),
            AppUse::Go => (words(self.kind), "going there"),
            AppUse::Press => (words(self.kind), "press"),
            AppUse::Set => ("filled in", "filling in"),
            AppUse::Read => (whole.as_str(), "read"),
            AppUse::Look => (looked.as_str(), "look"),
            AppUse::Wait => ("waiting", "wait"),
            other => (words(other), words(other)),
        };
        match (self.ended, &self.typed) {
            (Some((false, _)), _) => format!("{name} failed"),
            (_, Some(typed)) => format!("{did} “{typed}”"),
            _ => did.to_string(),
        }
    }

    /// How much of it shows at `now`, 0 to 1: it fades in as it glides, and out as it leaves.
    fn alpha(&self, now: u64) -> f32 {
        let left = self.leaves().map_or(0, |leaves| now.saturating_sub(leaves));
        let out = 1. - (left as f32 / FADE_MS as f32).min(1.);
        out * (self.shows + (1. - self.shows) * glided(self.at, now))
    }

    /// Where its task's next act on the pane starts from at `now`, and how much of the cursor shows
    /// then: where this one's is, mid-glide too, or was as it went.
    pub(crate) fn onward(&self, now: u64) -> (Vec<(Place, f32)>, f32) {
        let t = glided(self.at, now);
        let mut from: Vec<(Place, f32)> = self.from.iter().map(|(place, share)| (*place, share * (1. - t))).collect();
        from.push((self.to(), t));
        // A share too small to see goes, so a long run of cut glides stays short.
        from.retain(|(_, share)| *share > 0.01);
        let whole: f32 = from.iter().map(|(_, share)| share).sum();
        from.iter_mut().for_each(|(_, share)| *share /= whole);
        (from, self.alpha(now))
    }

    /// A reaction starts at `at`, or once the cursor is there and the one before it is over.
    pub(crate) fn react(&mut self, float: Float, at: u64) {
        self.floats.retain(|(_, from)| at < from.saturating_add(FLOAT_MS));
        let free = self.floats.last().map_or(0, |(_, from)| from.saturating_add(FLOAT_MS));
        self.floats.push((float, at.max(self.at.saturating_add(GLIDE_MS)).max(free)));
    }

    /// The task's turn ended well at `at`: cheers, if the cursor is still there and the act did not fail.
    pub(crate) fn cheer(&mut self, at: u64) {
        let here = self.leaves().is_some_and(|leaves| at < leaves);
        if here && self.ended.is_some_and(|(ok, _)| ok) {
            self.touch(at);
            self.react(Float::Cheers, at);
        }
    }

    /// Its mark at `now` and how much of it shows: it comes in once the cursor is there, and goes after its stay.
    pub(crate) fn marked(&self, now: u64) -> Option<Marked> {
        let since = |from: u64, ms: u64| (now.saturating_sub(from) as f32 / ms as f32).min(1.);
        let there = self.at.saturating_add(GLIDE_MS);
        let lit = since(there, MARK_IN_MS) * (1. - self.marked_until().map_or(0., |until| since(until, MARK_OUT_MS)));
        (now >= there && self.marked_until().is_none_or(|until| now < until.saturating_add(MARK_OUT_MS)))
            .then(|| (self.mark(), self.target, lit))
    }

    /// Another task's cursor at `now`, fading where it was as this act took over: none once gone.
    pub fn leaving(&self, now: u64, calm: bool, spots: Spots) -> Option<(&Act, Ghost)> {
        let (other, since) = self.other.as_ref()?;
        let gone = now.saturating_sub(*since) as f32 / FADE_MS as f32;
        let was = ghost(other, *since, calm, spots).filter(|_| !calm && gone < 1.)?;
        Some((other, Ghost { alpha: was.alpha * (1. - gone), moving: true, float: None, trail: None, ..was }))
    }

    pub(crate) fn mark(&self) -> Mark {
        match (self.ended, self.target, self.kind) {
            (Some((false, _)), ..) => Mark::Cross,
            (_, _, kind) if kind.whole() => Mark::Whole,
            (_, None, AppUse::Go) => Mark::Address,
            (_, None, _) => Mark::Words,
            (_, Some(_), AppUse::Type | AppUse::Select | AppUse::Set) => Mark::Wash,
            (_, Some(_), AppUse::Key) => Mark::KeyCap,
            (_, Some(_), _) => Mark::Ring,
        }
    }
}

/// `place` as a point: a target's middle.
fn point(place: Place, spots: Spots) -> Point {
    match place {
        Place::Robot => spots.robot,
        Place::Header => spots.header,
        Place::Corner => spots.corner,
        Place::Target(r) => Point { x: r.x + r.w / 2., y: r.y + r.h / 2. },
    }
}

/// The point `from` names: its places by their shares.
fn start(from: &[(Place, f32)], spots: Spots) -> Point {
    from.iter().fold(Point { x: 0., y: 0. }, |sum, (place, share)| {
        let p = point(*place, spots);
        Point { x: sum.x + p.x * share, y: sum.y + p.y * share }
    })
}

/// How far a glide begun at `at` is at `now`, eased, 0 to 1.
fn glided(at: u64, now: u64) -> f32 {
    ease_out((now.saturating_sub(at) as f32 / GLIDE_MS as f32).clamp(0., 1.))
}

fn mix(a: Point, b: Point, at: f32) -> Point {
    Point { x: a.x + (b.x - a.x) * at, y: a.y + (b.y - a.y) * at }
}

/// The cursor of `act` at `now`. It glides from where it was to the target (`GLIDE_MS`), marks it (the
/// mark comes in and goes smoothly) until `HOLD_MS` after the act ended, waits there for the next (`LINGER_MS`), and fades
/// (`FADE_MS`). `calm` (Reduce Motion): at the target at once, and gone at once.
///
/// Meanwhile a wash crosses a field typed into, and a reaction floats off: neither under `calm`.
pub fn ghost(act: &Act, now: u64, calm: bool, spots: Spots) -> Option<Ghost> {
    let share = |from: u64, ms: u64| (!calm && now >= from && now - from < ms).then(|| (now - from) as f32 / ms as f32);
    let mut ghost = placed(act, now, calm, spots)?;
    if ghost.mark == Some(Mark::Wash) {
        ghost.wash = share(act.at.saturating_add(GLIDE_MS), WASH_MS);
    }
    ghost.float = act.floats.iter().find_map(|(float, from)| Some((*float, share(*from, FLOAT_MS)?)));
    let left = share(act.at, MARK_IN_MS).and_then(|far| act.left.map(|(mark, r, lit)| (mark, r, lit * (1. - far))));
    let left = left.map(|marked| (marked, start(&act.from, spots)));
    ghost.left = left;
    let tail = mix(start(&act.from, spots), point(act.to(), spots), glided(act.at, now.saturating_sub(TRAIL_MS)));
    let behind = (ghost.at.x - tail.x).hypot(ghost.at.y - tail.y);
    ghost.trail = (!calm && behind >= TRAIL).then_some(tail);
    ghost.moving |= ghost.trail.is_some() || ghost.wash.is_some() || ghost.float.is_some() || left.is_some();
    // A status that is no longer said changes the tag, at rest too.
    let unsaid = act.said.as_ref().map(|(_, at)| at.saturating_add(STATUS_MS)).filter(|until| now < *until);
    if !ghost.moving {
        ghost.wake = ghost.wake.into_iter().chain(unsaid).min();
    }
    Some(ghost)
}

/// `ghost` without its wash, reaction and the last act's mark.
fn placed(act: &Act, now: u64, calm: bool, spots: Spots) -> Option<Ghost> {
    let to = point(act.to(), spots);
    let leaves = act.leaves();
    let rest = Ghost {
        at: to,
        mark: None,
        lit: 0.,
        trail: None,
        left: None,
        moving: false,
        alpha: 1.,
        wash: None,
        float: None,
        wake: None,
    };
    if calm {
        let mark = act.marked_until().is_none_or(|until| now < until).then(|| act.mark());
        let wake = if mark.is_some() { act.marked_until() } else { leaves };
        return leaves.is_none_or(|leaves| now < leaves).then_some(Ghost { mark, lit: 1., wake, ..rest });
    }
    if leaves.is_some_and(|leaves| now >= leaves.saturating_add(FADE_MS)) {
        return None;
    }
    let there = act.at.saturating_add(GLIDE_MS);
    let at = mix(start(&act.from, spots), to, glided(act.at, now));
    let (mark, lit) = act.marked(now).map_or((None, 0.), |(mark, _, lit)| (Some(mark), lit));
    let fades = leaves.is_some_and(|leaves| now >= leaves);
    let goes = act.marked_until().is_some_and(|until| now >= until);
    let moving = now < there || (mark.is_some() && (lit < 1. || goes)) || fades;
    // Still until its mark goes, then until it fades.
    let next = act.marked_until().filter(|until| now < *until).or(leaves);
    Some(Ghost { at, mark, lit, moving, alpha: act.alpha(now), wake: next.filter(|_| !moving), ..rest })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOTS: Spots = Spots {
        robot: Point { x: 300., y: -12. },
        header: Point { x: 60., y: -12. },
        corner: Point { x: 280., y: 20. },
    };
    const BOX: Rect = Rect { x: 10., y: 20., w: 100., h: 40. };

    fn act(kind: AppUse, target: Option<Rect>) -> Act {
        Act {
            id: 1,
            task: 1,
            kind,
            right: false,
            target,
            rest: Place::Header,
            at: 1_000,
            from: vec![(Place::Robot, 1.)],
            shows: 1.,
            used: 0,
            held: 0,
            ended: None,
            typed: None,
            said: None,
            floats: Vec::new(),
            left: None,
            other: None,
        }
    }

    #[test]
    fn a_wash_crosses_the_field_once_and_none_under_reduce_motion() {
        let typed = Act { ended: Some((true, 1_010)), ..act(AppUse::Type, Some(BOX)) };
        let at = |now, calm| ghost(&typed, now, calm, SPOTS).unwrap();
        let there = 1_000 + GLIDE_MS;
        assert_eq!((at(there, false).wash, at(there, false).moving), (Some(0.), true));
        assert_eq!(at(there + WASH_MS / 2, false).wash, Some(0.5));
        let over = at(there + WASH_MS, false);
        assert_eq!((over.wash, over.mark, over.moving), (None, Some(Mark::Wash), false), "the box stays");
        assert_eq!((at(there, true).wash, at(there, true).moving), (None, false));
        let failed = Act { ended: Some((false, 1_010)), ..typed.clone() };
        assert_eq!(ghost(&failed, there, false, SPOTS).unwrap().wash, None);
    }

    #[test]
    fn a_reaction_floats_once_the_cursor_is_there_and_cheers_only_a_good_end_on_screen() {
        let mut click = act(AppUse::Click, Some(BOX));
        click.react(Float::Hello, 1_000);
        let float = |act: &Act, now, calm| ghost(act, now, calm, SPOTS).and_then(|g| g.float);
        let there = 1_000 + GLIDE_MS;
        assert_eq!(float(&click, there - 1, false), None);
        assert_eq!(float(&click, there + FLOAT_MS / 2, false), Some((Float::Hello, 0.5)));
        assert_eq!((float(&click, there + FLOAT_MS, false), float(&click, there, true)), (None, None));
        for (ended, at, cheers) in
            [((true, 1_010), 3_000, true), ((false, 1_010), 3_000, false), ((true, 1_010), 60_000, false)]
        {
            let mut last = Act { ended: Some(ended), ..act(AppUse::Click, Some(BOX)) };
            last.cheer(at);
            assert_eq!(float(&last, at, false).is_some(), cheers, "{ended:?} at {at}");
        }
    }

    /// A turn over before its hello has played: both show, one after the other.
    #[test]
    fn cheers_wait_for_a_hello_still_to_come() {
        let mut click = Act { ended: Some((true, 1_050)), ..act(AppUse::Click, Some(BOX)) };
        click.react(Float::Hello, 1_000);
        click.cheer(1_100);
        let float = |now| ghost(&click, now, false, SPOTS).and_then(|g| g.float).map(|(float, _)| float);
        let there = 1_000 + GLIDE_MS;
        assert_eq!((float(there), float(there + FLOAT_MS)), (Some(Float::Hello), Some(Float::Cheers)));
        assert_eq!(float(there + 2 * FLOAT_MS), None);
    }

    #[test]
    fn its_second_line_is_what_it_just_did() {
        let set = Act { typed: Some("Lisbon".into()), ..act(AppUse::Set, Some(BOX)) };
        let right = Act { right: true, ..act(AppUse::Click, Some(BOX)) };
        assert_eq!((set.doing("pane"), right.doing("pane")), ("filled in “Lisbon”".into(), "right-clicked".into()));
        let mut click = act(AppUse::Click, Some(BOX));
        assert_eq!(click.doing("pane"), "clicked");
        click.end(false, 1_010);
        assert_eq!(click.doing("pane"), "click failed");
    }

    #[test]
    fn a_failed_act_shows_nothing_typed() {
        for (ok, shown) in [(true, Some("Lisbon")), (false, None)] {
            let mut set = Act { typed: Some("Lisbon".into()), ..act(AppUse::Set, Some(BOX)) };
            set.end(ok, 1_010);
            assert_eq!((set.typed.as_deref(), set.ended), (shown, Some((ok, 1_010))));
        }
    }

    #[test]
    fn what_was_typed_is_one_short_line() {
        assert_eq!(typed_line("Lisbon").as_deref(), Some("Lisbon"));
        assert_eq!(typed_line(" \n"), None);
        let long = typed_line(&format!("Hi Ana,\n{}", "é".repeat(300))).unwrap();
        assert!(long.starts_with("Hi Ana, é") && long.ends_with('…'), "{long}");
        assert!(long.chars().count() <= MAX_TYPED + 1, "{long}");
    }

    #[test]
    fn it_glides_from_the_robot_to_the_targets_middle_then_marks_it() {
        let click = act(AppUse::Click, Some(BOX));
        let start = ghost(&click, 1_000, false, SPOTS).unwrap();
        assert_eq!((start.at, start.mark, start.moving), (SPOTS.robot, None, true));
        let half = ghost(&click, 1_150, false, SPOTS).unwrap();
        assert!(half.at.x < 300. && half.at.x > 60. && half.moving, "{half:?}");
        let there = ghost(&click, 1_300, false, SPOTS).unwrap();
        assert_eq!(
            (there.at, there.mark, there.moving, there.wake),
            (Point { x: 60., y: 40. }, Some(Mark::Ring), true, None)
        );
        // The ring comes in, then all is still.
        let lit = |now| ghost(&click, now, false, SPOTS).map(|g| (g.lit, g.moving)).unwrap();
        assert_eq!((lit(1_300), lit(1_380), lit(1_300 + MARK_IN_MS)), ((0., true), (0.5, true), (1., false)));
    }

    /// Behind it while it glides, caught up soon after; none under Reduce Motion.
    #[test]
    fn a_trail_follows_its_glide() {
        let click = act(AppUse::Click, Some(BOX));
        let tail = |now, calm| ghost(&click, now, calm, SPOTS).unwrap().trail;
        assert_eq!((tail(1_000, false), tail(1_100, true)), (None, None));
        assert_eq!(tail(1_100, false), Some(SPOTS.robot));
        let half = ghost(&click, 1_200, false, SPOTS).unwrap();
        assert!(half.trail.is_some_and(|tail| tail.x > half.at.x && tail.x < SPOTS.robot.x), "{half:?}");
        assert_eq!(tail(1_300 + TRAIL_MS, false), None);
    }

    #[test]
    fn each_act_has_its_mark() {
        let at = |kind, target| ghost(&act(kind, target), 2_000, false, SPOTS).unwrap().mark.unwrap();
        assert_eq!(at(AppUse::Type, Some(BOX)), Mark::Wash);
        assert_eq!(at(AppUse::Key, Some(BOX)), Mark::KeyCap);
        assert_eq!((at(AppUse::Scroll, None), at(AppUse::Read, None)), (Mark::Whole, Mark::Whole));
        assert_eq!(at(AppUse::Go, None), Mark::Address);
        // Nothing to aim at (it vanished): the header, with the act's words.
        assert_eq!(at(AppUse::Type, None), Mark::Words);
        assert_eq!(ghost(&act(AppUse::Click, None), 2_000, false, SPOTS).unwrap().at, SPOTS.header);
    }

    #[test]
    fn once_ended_it_holds_then_waits_unmarked_and_fades_where_it_is() {
        let mut click = act(AppUse::Click, Some(BOX));
        // It landed at once: the glide still plays, then the hold.
        click.ended = Some((true, 1_010));
        let (marked, middle) = (1_300 + HOLD_MS, Point { x: 60., y: 40. });
        assert_eq!(ghost(&click, 1_500, false, SPOTS).unwrap().wake, Some(marked));
        let goes = ghost(&click, marked + MARK_OUT_MS / 2, false, SPOTS).unwrap();
        assert_eq!((goes.mark, goes.lit, goes.moving), (Some(Mark::Ring), 0.5, true));
        let waits = ghost(&click, marked + MARK_OUT_MS, false, SPOTS).unwrap();
        assert_eq!((waits.at, waits.mark, waits.moving, waits.wake), (middle, None, false, Some(marked + LINGER_MS)));
        let fades = ghost(&click, marked + LINGER_MS + FADE_MS / 2, false, SPOTS).unwrap();
        assert_eq!((fades.at, fades.alpha, fades.moving), (middle, 0.5, true));
        assert_eq!(ghost(&click, marked + LINGER_MS + FADE_MS, false, SPOTS), None);
    }

    #[test]
    fn a_read_keeps_a_waiting_cursor_and_brings_no_gone_one_back() {
        let mut click = act(AppUse::Click, Some(BOX));
        click.ended = Some((true, 1_010));
        let leaves = 1_300 + HOLD_MS + LINGER_MS;
        click.touch(leaves - 1);
        assert_eq!(ghost(&click, leaves, false, SPOTS).unwrap().wake, Some(leaves - 1 + LINGER_MS));
        click.touch(leaves + 2 * LINGER_MS);
        assert_eq!(ghost(&click, leaves + 2 * LINGER_MS, false, SPOTS), None);
    }

    /// A wait's outline stays while it looks, goes for good once it is over, and the wake is its status's end if that is sooner.
    #[test]
    fn a_wait_holds_its_mark_and_a_later_use_brings_none_back() {
        let mut wait = act(AppUse::Wait, None);
        wait.end(true, 1_000);
        wait.touch(2_000);
        let lit = |wait: &Act, now| ghost(wait, now, false, SPOTS).map(|g| (g.mark, g.moving)).unwrap();
        assert_eq!(lit(&wait, 4_499), (Some(Mark::Whole), false));
        assert_eq!(lit(&wait, 4_500), (Some(Mark::Whole), true), "it goes from its first moment");
        wait.touch(5_000);
        assert_eq!(lit(&wait, 5_000), (None, false));
        wait.said = Some(("Waiting".into(), 5_200 - STATUS_MS.min(5_200)));
        let unsaid = wait.said.as_ref().map(|(_, at)| at + STATUS_MS);
        assert!(ghost(&wait, 5_000, false, SPOTS).unwrap().wake <= unsaid);
    }

    #[test]
    fn a_failure_is_a_cross() {
        let mut key = act(AppUse::Key, Some(BOX));
        key.ended = Some((false, 1_500));
        assert_eq!(ghost(&key, 1_600, false, SPOTS).unwrap().mark, Some(Mark::Cross));
    }

    #[test]
    fn under_reduce_motion_it_is_at_the_target_at_once_and_never_moves() {
        let mut click = act(AppUse::Click, Some(BOX));
        let now = ghost(&click, 1_000, true, SPOTS).unwrap();
        assert_eq!((now.at, now.mark, now.moving), (Point { x: 60., y: 40. }, Some(Mark::Ring), false));
        click.ended = Some((true, 1_010));
        let leaves = 1_300 + HOLD_MS + LINGER_MS;
        assert_eq!(ghost(&click, leaves - 1, true, SPOTS).map(|g| g.moving), Some(false));
        assert_eq!(ghost(&click, leaves, true, SPOTS), None);
    }

    #[test]
    fn the_next_act_goes_on_from_where_the_cursor_is() {
        let mut click = act(AppUse::Click, Some(BOX));
        // Cut mid-glide, twice: no jump either time.
        for cut in [1_100, 1_250] {
            let was = ghost(&click, cut, false, SPOTS).unwrap().at;
            let (from, shows) = click.onward(cut);
            click = Act { at: cut, from, shows, ..act(AppUse::Go, None) };
            let is = ghost(&click, cut, false, SPOTS).unwrap().at;
            assert!((is.x - was.x).abs() < 3. && (is.y - was.y).abs() < 3. && shows == 1., "{was:?} then {is:?}");
        }
        // Gone: from its last place, faded in; half gone: from half, no blink.
        let mut click = act(AppUse::Click, Some(BOX));
        click.ended = Some((true, 1_010));
        assert_eq!(click.onward(60_000), (vec![(Place::Target(BOX), 1.)], 0.));
        for (now, alpha) in [(60_000, 0.), (1_300 + HOLD_MS + LINGER_MS + FADE_MS / 2, 0.5)] {
            let (from, shows) = click.onward(now);
            let next = Act { at: now, from, shows, ..act(AppUse::Go, None) };
            assert_eq!(ghost(&next, now, false, SPOTS).unwrap().alpha, alpha);
        }
    }

    #[test]
    fn a_status_is_one_short_line_and_said_for_a_while() {
        let said = status_line(" Filling\nthe form\u{7} ");
        assert_eq!(said.as_deref(), Some("Filling the form"));
        let click = Act { said: said.map(|said| (said, 1_000)), ..act(AppUse::Click, Some(BOX)) };
        let end = 1_000 + STATUS_MS;
        assert_eq!((click.said(end - 1), click.said(end)), (Some("Filling the form"), None));
        assert_eq!(status_line(" \n"), None);
        assert!(status_line(&"é".repeat(500)).unwrap().chars().count() <= MAX_STATUS + 1);
    }

    #[test]
    fn times_at_the_ends_of_the_clock_and_bad_boxes_are_safe() {
        let mut click = act(AppUse::Click, Some(BOX));
        click.at = u64::MAX;
        click.ended = Some((true, u64::MAX));
        for now in [0, u64::MAX - 1, u64::MAX] {
            assert!(ghost(&click, now, false, SPOTS).is_none_or(|g| g.at.x.is_finite() && g.at.y.is_finite()));
        }
        let bad = Rect { x: f32::NAN, y: 0., w: 1., h: 1. };
        assert_eq!(aimable(Some(bad)), None);
        assert_eq!(aimable(Some(Rect { w: -1., ..BOX })), None);
        assert_eq!(aimable(Some(BOX)), Some(BOX));
    }
}
