//! The ghost cursor (`ghost_cursor` flag; docs/ai/remote-workers/plan.md §6): a replay of an
//! agent's act on a pane. The shell sends `ActStarted` once the act is sent and `ActEnded` once it
//! lands; the model keeps one act a pane, a newer one replacing it. Where the cursor is and what it
//! marks at a moment is `ghost`, pure: the shell passes the time and where it drew the robot and
//! the header's address, in the pane's points (the page's top left at 0, 0).

use crate::Rect;
use crate::agent_mode::AppUse;
use crate::seal::ease_out;
use crate::tasks::TaskId;

/// Who may say an act started or ended.
pub(crate) const SHELLS_ALONE: &str = "only ottospace shows an agent's act";

/// The glide from where the cursor was to the target, the mark's stay once the act ended, how
/// long the cursor then waits there for the task's next use of the pane, and its fade, in ms.
pub(crate) const GLIDE_MS: u64 = 300;
pub(crate) const HOLD_MS: u64 = 700;
pub(crate) const LINGER_MS: u64 = 4_000;
pub(crate) const FADE_MS: u64 = 300;

/// The wash across a field once typed into, and a reaction's float, in ms.
pub(crate) const WASH_MS: u64 = 500;
pub(crate) const FLOAT_MS: u64 = 1_200;

/// The most characters shown of what was typed (`typed_line`).
const MAX_TYPED: usize = 40;

/// The most characters of an agent's status, and how long one is said: then the act's words are.
pub(crate) const MAX_STATUS: usize = 60;
pub(crate) const STATUS_MS: u64 = 30_000;

/// How much of the glide a late act still shows: its events reach the model only after the act
/// and the target's lookup, which may take seconds.
pub(crate) const LATE_MS: u64 = 100;

/// The times an act's events carry, given when it was sent, when it ended and when they are
/// dispatched (`now`): a dispatch later than `LATE_MS` after the send glides from `now - LATE_MS`
/// and ends no earlier, so a slow act or lookup still glides and holds, never drawn already gone.
pub fn late(sent: u64, ended: u64, now: u64) -> (u64, u64) {
    let at = sent.max(now.saturating_sub(LATE_MS));
    (at, ended.max(at))
}

/// A point in the pane, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Where the cursor comes from or is bound: the robot, the act's target, or the header's address.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Robot,
    Target(Rect),
    Header,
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
    pub target: Option<Rect>,
    pub at: u64,
    pub from: Vec<(Place, f32)>,
    /// It was not on screen: it fades in at `from` as it glides.
    pub unseen: bool,
    /// The task's last use of the pane since (a read too): the cursor waits from then.
    pub used: u64,
    /// Done (`true`) or failed, at.
    pub ended: Option<(bool, u64)>,
    /// What it typed or set, as its tag shows it (`typed_line`). On the user's screen alone.
    pub typed: Option<String>,
    /// The reaction floating off the cursor, from when.
    pub float: Option<(Float, u64)>,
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

/// `text` as the tag's second line shows it: its first characters on one line, e.g.
/// `Hi Ana, the kickoff moved to Tuesday at…`. None if nothing shows.
pub(crate) fn typed_line(text: &str) -> Option<String> {
    let line = crate::capture::plain(text, MAX_TYPED);
    (!line.is_empty()).then_some(line)
}

/// What the cursor marks once there: a ring for a press, a wash for typing, a sweep for a scroll,
/// a key cap for a key, the header's address for a navigation; the act's words at the header for
/// a target it could not aim at; a cross for a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Ring,
    Wash,
    Sweep,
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
            Mark::Sweep => "sweep",
            Mark::KeyCap => "key_cap",
            Mark::Address => "address",
            Mark::Words => "words",
            Mark::Cross => "cross",
        }
    }
}

/// What a task's agent says it is doing on a pane (`status` of an act), and when.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub task: TaskId,
    pub text: String,
    pub at: u64,
}

impl Said {
    /// `text` as kept: one line of at most `MAX_STATUS` characters that show; none if empty.
    pub(crate) fn new(task: TaskId, text: &str, at: u64) -> Option<Self> {
        let text = crate::capture::plain(text, MAX_STATUS);
        (!text.is_empty()).then_some(Self { task, text, at })
    }

    pub(crate) fn holds(&self, task: TaskId, now: u64) -> bool {
        self.task == task && now < self.at.saturating_add(STATUS_MS)
    }
}

/// The cursor at a moment: its tip, its mark (none while it moves or waits), where it is bound,
/// and whether it moves or fades (the shell asks for frames only then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub at: Point,
    pub mark: Option<Mark>,
    pub to: Place,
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

/// Where the shell drew the robot and the header's address, in the pane's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spots {
    pub robot: Point,
    pub header: Point,
}

/// A target the cursor can aim at: finite, of no negative size. Anything else is none.
pub(crate) fn aimable(target: Option<Rect>) -> Option<Rect> {
    target.filter(|r| [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w >= 0. && r.h >= 0.)
}

/// The act's words beside the cursor, unless its agent said a status.
pub fn words(kind: AppUse) -> &'static str {
    match kind {
        AppUse::Click => "clicked",
        AppUse::Type => "typed",
        AppUse::Key => "pressed a key",
        AppUse::Scroll => "scrolled",
        AppUse::Go => "went to an address",
        AppUse::Read => "read",
        AppUse::Look => "looked",
        AppUse::Press => "pressed",
        AppUse::Set => "set a field",
        AppUse::Console => "read the console",
        AppUse::Wait => "waited",
        AppUse::Open => "opened",
        AppUse::Network => "listed its requests",
        AppUse::Eval => "ran script",
    }
}

impl Act {
    /// Where it is bound: its target, else the header.
    pub fn to(&self) -> Place {
        self.target.map_or(Place::Header, Place::Target)
    }

    /// When its mark goes: its stay after the end, never before it arrived. None while the act runs.
    fn marked_until(&self) -> Option<u64> {
        let (_, end) = self.ended?;
        Some(end.max(self.at.saturating_add(GLIDE_MS)).saturating_add(HOLD_MS))
    }

    /// When the cursor starts to fade: `LINGER_MS` after its mark went or the task's last use.
    fn leaves(&self) -> Option<u64> {
        Some(self.marked_until()?.max(self.used).saturating_add(LINGER_MS))
    }

    /// The task used the pane again at `at` (a read, a wait): a cursor still there waits longer.
    pub(crate) fn touch(&mut self, at: u64) {
        if self.leaves().is_none_or(|leaves| at < leaves) {
            self.used = self.used.max(at);
        }
    }

    /// Where `task`'s next act on the pane starts from at `now`, and whether the cursor is off
    /// screen then: where this one's is, mid-glide too, or was as it went. Another task's: the robot.
    pub(crate) fn onward(&self, task: TaskId, now: u64) -> (Vec<(Place, f32)>, bool) {
        if task != self.task {
            return (vec![(Place::Robot, 1.)], false);
        }
        let gone = self.leaves().is_some_and(|leaves| now >= leaves);
        let t = glided(self.at, now);
        let mut from: Vec<(Place, f32)> = self.from.iter().map(|(place, share)| (*place, share * (1. - t))).collect();
        from.push((self.to(), t));
        // A share too small to see goes, so a long run of cut glides stays short.
        from.retain(|(_, share)| *share > 0.01);
        let whole: f32 = from.iter().map(|(_, share)| share).sum();
        from.iter_mut().for_each(|(_, share)| *share /= whole);
        (from, gone)
    }

    /// A reaction starts at `at`, or once the cursor is there.
    pub(crate) fn react(&mut self, float: Float, at: u64) {
        self.float = Some((float, at.max(self.at.saturating_add(GLIDE_MS))));
    }

    /// The task's turn ended well at `at`: cheers, if the cursor is still there and the act did not fail.
    pub(crate) fn cheer(&mut self, at: u64) {
        let here = self.leaves().is_some_and(|leaves| at < leaves);
        if here && self.ended.is_some_and(|(ok, _)| ok) {
            self.touch(at);
            self.react(Float::Cheers, at);
        }
    }

    fn mark(&self) -> Mark {
        match (self.ended, self.target, self.kind) {
            (Some((false, _)), ..) => Mark::Cross,
            (_, None, AppUse::Go) => Mark::Address,
            (_, None, _) => Mark::Words,
            (_, Some(_), AppUse::Type | AppUse::Set) => Mark::Wash,
            (_, Some(_), AppUse::Key) => Mark::KeyCap,
            (_, Some(_), AppUse::Scroll) => Mark::Sweep,
            (_, Some(_), _) => Mark::Ring,
        }
    }
}

/// `place` as a point: a target's middle.
fn point(place: Place, spots: Spots) -> Point {
    match place {
        Place::Robot => spots.robot,
        Place::Header => spots.header,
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

/// The cursor of `act` at `now`. It glides from where it was to the target (`GLIDE_MS`), marks it
/// until `HOLD_MS` after the act ended, waits there for the next (`LINGER_MS`), and fades
/// (`FADE_MS`). `calm` (Reduce Motion): at the target at once, and gone at once.
///
/// Meanwhile a wash crosses a field typed into, and a reaction floats off: neither under `calm`.
pub fn ghost(act: &Act, now: u64, calm: bool, spots: Spots) -> Option<Ghost> {
    let share = |from: u64, ms: u64| (!calm && now >= from && now - from < ms).then(|| (now - from) as f32 / ms as f32);
    let mut ghost = placed(act, now, calm, spots)?;
    if ghost.mark == Some(Mark::Wash) {
        ghost.wash = share(act.at.saturating_add(GLIDE_MS), WASH_MS);
    }
    ghost.float = act.float.and_then(|(float, from)| Some((float, share(from, FLOAT_MS)?)));
    ghost.moving |= ghost.wash.is_some() || ghost.float.is_some();
    Some(ghost)
}

/// `ghost` without its wash and reaction.
fn placed(act: &Act, now: u64, calm: bool, spots: Spots) -> Option<Ghost> {
    let to = act.to();
    let there = act.at.saturating_add(GLIDE_MS);
    if !calm && now < there {
        let t = glided(act.at, now);
        let at = mix(start(&act.from, spots), point(to, spots), t);
        let alpha = if act.unseen { t } else { 1. };
        return Some(Ghost { at, mark: None, to, moving: true, alpha, wash: None, float: None, wake: None });
    }
    let at = point(to, spots);
    let rest = |mark, wake| Ghost { at, mark, to, moving: false, alpha: 1., wash: None, float: None, wake };
    let (Some(marked), Some(leaves)) = (act.marked_until(), act.leaves()) else {
        return Some(rest(Some(act.mark()), None));
    };
    if now < marked {
        return Some(rest(Some(act.mark()), Some(marked)));
    }
    if now < leaves {
        return Some(rest(None, Some(leaves)));
    }
    let gone = now.saturating_sub(leaves) as f32 / FADE_MS as f32;
    (!calm && gone < 1.).then(|| Ghost { moving: true, alpha: 1. - gone, ..rest(None, None) })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An act told 2 s late (a slow page, a slow lookup) still glides and holds.
    #[test]
    fn a_late_act_still_glides_and_holds() {
        assert_eq!(late(1_000, 1_050, 1_080), (1_000, 1_050), "in time: as it was");
        let (at, ended) = late(1_000, 1_900, 3_000);
        assert_eq!((at, ended), (2_900, 2_900));
        let act = Act { at, ended: Some((true, ended)), ..act(AppUse::Click, Some(BOX)) };
        let now = 3_000;
        assert!(ghost(&act, now, false, SPOTS).is_some_and(|g| g.moving), "mid-glide");
        assert!(ghost(&act, at + GLIDE_MS + HOLD_MS - 1, false, SPOTS).is_some());
    }

    const SPOTS: Spots = Spots { robot: Point { x: 300., y: -12. }, header: Point { x: 60., y: -12. } };
    const BOX: Rect = Rect { x: 10., y: 20., w: 100., h: 40. };

    fn act(kind: AppUse, target: Option<Rect>) -> Act {
        Act {
            id: 1,
            task: 1,
            kind,
            target,
            at: 1_000,
            from: vec![(Place::Robot, 1.)],
            unseen: false,
            used: 0,
            ended: None,
            typed: None,
            float: None,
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
            (Point { x: 60., y: 40. }, Some(Mark::Ring), false, None)
        );
    }

    #[test]
    fn each_act_has_its_mark() {
        let at = |kind, target| ghost(&act(kind, target), 2_000, false, SPOTS).unwrap().mark.unwrap();
        assert_eq!(at(AppUse::Type, Some(BOX)), Mark::Wash);
        assert_eq!(at(AppUse::Key, Some(BOX)), Mark::KeyCap);
        assert_eq!(at(AppUse::Scroll, Some(BOX)), Mark::Sweep);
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
        assert_eq!(ghost(&click, 1_400, false, SPOTS).unwrap().wake, Some(marked));
        let waits = ghost(&click, marked, false, SPOTS).unwrap();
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
            let (from, unseen) = click.onward(1, cut);
            click = Act { at: cut, from, unseen, ..act(AppUse::Go, None) };
            let is = ghost(&click, cut, false, SPOTS).unwrap().at;
            assert!((is.x - was.x).abs() < 3. && (is.y - was.y).abs() < 3. && !unseen, "{was:?} then {is:?}");
        }
        // Gone: from its last place, faded in. Another task's: from the robot.
        let mut click = act(AppUse::Click, Some(BOX));
        click.ended = Some((true, 1_010));
        assert_eq!(click.onward(1, 60_000), (vec![(Place::Target(BOX), 1.)], true));
        assert_eq!(click.onward(2, 1_500), (vec![(Place::Robot, 1.)], false));
        let (from, unseen) = click.onward(1, 60_000);
        let next = Act { at: 60_000, from, unseen, ..act(AppUse::Go, None) };
        assert_eq!(ghost(&next, 60_000, false, SPOTS).unwrap().alpha, 0.);
    }

    #[test]
    fn a_status_is_one_short_line_and_said_for_a_while() {
        let said = Said::new(1, " Filling\nthe form\u{7} ", 1_000).unwrap();
        assert_eq!(said.text, "Filling the form");
        assert!(said.holds(1, 1_000 + STATUS_MS - 1) && !said.holds(1, 1_000 + STATUS_MS) && !said.holds(2, 1_000));
        assert_eq!(Said::new(1, " \n", 1_000), None);
        assert!(Said::new(1, &"é".repeat(500), 0).unwrap().text.chars().count() <= MAX_STATUS + 1);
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
