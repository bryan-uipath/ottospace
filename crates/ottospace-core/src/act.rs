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

/// The glide from where the cursor was to the target, the mark's stay once the act ended, and
/// the glide back to the robot, in ms.
pub(crate) const GLIDE_MS: u64 = 300;
pub(crate) const HOLD_MS: u64 = 700;
pub(crate) const BACK_MS: u64 = 300;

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

/// Where the cursor is at rest: the robot, the act's target, or the header's address.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Robot,
    Target(Rect),
    Header,
}

/// An agent's act on a pane: whose, what, where it was aimed when sent (none: no box to aim at,
/// or it vanished), when, where the cursor came from, and how and when it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    /// Its number: a lower one never replaces it.
    pub id: u64,
    pub task: TaskId,
    pub kind: AppUse,
    pub target: Option<Rect>,
    pub at: u64,
    pub from: Place,
    /// Done (`true`) or failed, at.
    pub ended: Option<(bool, u64)>,
}

/// What the cursor marks once there: a ring for a press, a caret for typing, a sweep for a scroll,
/// a key cap for a key, the header's address for a navigation; the act's words at the header for
/// a target it could not aim at; a cross for a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Ring,
    Caret,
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
            Mark::Caret => "caret",
            Mark::Sweep => "sweep",
            Mark::KeyCap => "key_cap",
            Mark::Address => "address",
            Mark::Words => "words",
            Mark::Cross => "cross",
        }
    }
}

/// The cursor at a moment: its tip, its mark (none while it moves), where it is bound, and
/// whether it moves (the shell asks for frames only then).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    pub at: Point,
    pub mark: Option<Mark>,
    pub to: Place,
    pub moving: bool,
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

/// The act's words at the header, e.g. "clicked" when what it clicked is gone.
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

    /// When the cursor leaves the target to go back: the mark's stay after the end, never before
    /// it arrived. None while the act runs.
    fn leaves(&self) -> Option<u64> {
        let (_, end) = self.ended?;
        Some(end.max(self.at.saturating_add(GLIDE_MS)).saturating_add(HOLD_MS))
    }

    /// Where a newer act on the pane starts from, at `now`: this one's target while it is there
    /// (or bound there), else the robot.
    pub fn place_at(&self, now: u64) -> Place {
        match self.leaves() {
            Some(leaves) if now >= leaves => Place::Robot,
            _ => self.to(),
        }
    }

    fn mark(&self) -> Mark {
        match (self.ended, self.target, self.kind) {
            (Some((false, _)), ..) => Mark::Cross,
            (_, None, AppUse::Go) => Mark::Address,
            (_, None, _) => Mark::Words,
            (_, Some(_), AppUse::Type) => Mark::Caret,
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

fn mix(a: Point, b: Point, at: f32) -> Point {
    Point { x: a.x + (b.x - a.x) * at, y: a.y + (b.y - a.y) * at }
}

/// The cursor of `act` at `now`. It glides from where it came from to the target (`GLIDE_MS`),
/// marks it until `HOLD_MS` after the act ended, glides back to the robot (`BACK_MS`), and is gone.
/// `calm` (Reduce Motion): at the target at once, marked, and gone at once.
pub fn ghost(act: &Act, now: u64, calm: bool, spots: Spots) -> Option<Ghost> {
    let to = act.to();
    let leaves = act.leaves();
    let there = act.at.saturating_add(GLIDE_MS);
    let rest = |wake| Ghost { at: point(to, spots), mark: Some(act.mark()), to, moving: false, wake };
    if calm {
        return match leaves {
            Some(leaves) if now >= leaves => None,
            _ => Some(rest(leaves)),
        };
    }
    if now < there {
        let t = now.saturating_sub(act.at) as f32 / GLIDE_MS as f32;
        let at = mix(point(act.from, spots), point(to, spots), ease_out(t.clamp(0., 1.)));
        return Some(Ghost { at, mark: None, to, moving: true, wake: None });
    }
    match leaves {
        None => Some(rest(None)),
        Some(leaves) if now < leaves => Some(rest(Some(leaves))),
        Some(leaves) if now < leaves.saturating_add(BACK_MS) => {
            let t = (now - leaves) as f32 / BACK_MS as f32;
            let at = mix(point(to, spots), spots.robot, ease_out(t.clamp(0., 1.)));
            Some(Ghost { at, mark: None, to: Place::Robot, moving: true, wake: None })
        }
        Some(_) => None,
    }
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
        Act { id: 1, task: 1, kind, target, at: 1_000, from: Place::Robot, ended: None }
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
        assert_eq!(at(AppUse::Type, Some(BOX)), Mark::Caret);
        assert_eq!(at(AppUse::Key, Some(BOX)), Mark::KeyCap);
        assert_eq!(at(AppUse::Scroll, Some(BOX)), Mark::Sweep);
        assert_eq!(at(AppUse::Go, None), Mark::Address);
        // Nothing to aim at (it vanished): the header, with the act's words.
        assert_eq!(at(AppUse::Type, None), Mark::Words);
        assert_eq!(ghost(&act(AppUse::Click, None), 2_000, false, SPOTS).unwrap().at, SPOTS.header);
    }

    #[test]
    fn once_ended_it_holds_then_goes_back_to_the_robot_and_is_gone() {
        let mut click = act(AppUse::Click, Some(BOX));
        // It landed at once: the glide still plays, then the hold.
        click.ended = Some((true, 1_010));
        let leaves = 1_300 + HOLD_MS;
        assert_eq!(ghost(&click, 1_400, false, SPOTS).unwrap().wake, Some(leaves));
        let back = ghost(&click, leaves + BACK_MS / 2, false, SPOTS).unwrap();
        assert_eq!((back.mark, back.to, back.moving), (None, Place::Robot, true));
        assert_eq!(ghost(&click, leaves + BACK_MS, false, SPOTS), None);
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
        assert_eq!(ghost(&click, 1_300 + HOLD_MS - 1, true, SPOTS).map(|g| g.moving), Some(false));
        assert_eq!(ghost(&click, 1_300 + HOLD_MS, true, SPOTS), None);
    }

    #[test]
    fn a_newer_act_starts_where_the_last_is_bound() {
        let mut click = act(AppUse::Click, Some(BOX));
        assert_eq!(click.place_at(1_100), Place::Target(BOX));
        click.ended = Some((true, 1_010));
        assert_eq!(click.place_at(1_300 + HOLD_MS), Place::Robot);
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
