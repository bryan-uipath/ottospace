//! The Curtain's face (`docs/ai/curtain/proposals.md`, Decided 7): two eye shapes, no pupils,
//! mostly hidden. Every 45 to 90 s a peek: in, look left, look right, blink, out. The user's key or
//! click: in at once, squinting, with the prompt; out again with it. Drawn: the curtain fades in;
//! lifted: the eyes wink and it fades over a model that has already lifted. Under Reduce Motion
//! (`still`) all at once, no peeks: the face shows only with the prompt. The user's pointer moving
//! brings the eyes in calm (`Phase::Look`), following it; each eye's lids lean by where it is
//! (`biased`). Pure: the shell keeps the clock, draws, and asks for a frame only when `wake` says.

use serde::Serialize;

use super::Curtain;
use crate::seal::part;

/// The curtain fades in over this long when drawn.
pub const FADE_IN_MS: u64 = 700;
/// The first peek, this long after it is drawn: it says it is watching.
pub const FIRST_PEEK_MS: u64 = 1_500;
/// Then one each slot, somewhere in its first `JITTER_MS` (`Curtain::seed`): 45 to 90 s apart.
const SLOT_MS: u64 = 67_500;
const JITTER_MS: u64 = 22_500;
/// After the prompt closes, the next peek waits at least this long.
pub const QUIET_MS: u64 = 45_000;
/// A peek: in (to 500 ms), left (500), right (1300), back (2100), blink (2300), out (2900 on).
pub const PEEK_MS: u64 = 3_400;
const GAZE_MS: f32 = 250.;
const BLINK_AT: f32 = 2_300.;
const BLINK_MS: f32 = 150.;
/// The prompt closed: the face fades out with it in this long.
pub const OUT_MS: u64 = 500;
/// Lifted: the wink (to 300 ms), the eyes out (300 to 550), the curtain out (200 to 600).
pub const LIFT_MS: u64 = 600;
/// While it moves, a frame each this often: under 30 a second (33 ms would allow 31).
pub const FRAME_MS: u64 = 34;
/// A pointer move: the eyes look this long after it, fading in over `LOOK_IN_MS`.
pub const LOOK_MS: u64 = 5_000;
const LOOK_IN_MS: u64 = 250;
/// The gaze eases to a new pointer place in this long.
const POINT_MS: u64 = 150;
/// How far the pointer is, in points across and down, for the eyes to look all the way.
const REACH: (f32, f32) = (400., 300.);
/// An eye's radius, and its middle from the face's, in points: the face about 220 wide.
pub const EYE_R: f32 = 44.;
pub const EYE_GAP: f32 = 66.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Hidden,
    Peek,
    /// The prompt is open: squinting.
    Prompt,
    /// The prompt closed: fading out.
    Out,
    /// Lifted: the wink.
    Wink,
    /// The user's pointer moved: calm, following it.
    Look,
}

/// Where the user's pointer last moved: the gaze eases `from` the one shown then `to` its place,
/// in thousandths (-1000 left or up, 1000 right or down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// Shown since then; until `until`, then out over `OUT_MS`.
    pub since: u64,
    pub until: u64,
    /// The last move.
    pub at: u64,
    pub from: (i32, i32),
    pub to: (i32, i32),
}

impl Look {
    /// A move at `now`, `dx`, `dy` points from the face: eased from the face shown (a peek's, a
    /// look's, the prompt's), as much of it showing as did.
    pub(crate) fn moved(c: &Curtain, now: u64, dx: i32, dy: i32) -> Look {
        let toward = |d: i32, reach: f32| ((d as f32 / reach).clamp(-1., 1.) * 1000.) as i32;
        let to = (toward(dx, REACH.0), toward(dy, REACH.1));
        let shown = face(c, now, false);
        let milli = |g: f32| (g * 1000.).round() as i32;
        let from = if shown.alpha > 0. || c.prompt(now) { (milli(shown.gaze.0), milli(shown.gaze.1)) } else { to };
        // A face half faded in or out goes on in from there: never a jump.
        let shown_for = match shown.phase {
            Phase::Look | Phase::Peek | Phase::Out => (shown.alpha * LOOK_IN_MS as f32) as u64,
            _ => 0,
        };
        Look { since: now.saturating_sub(shown_for), until: now.saturating_add(LOOK_MS), at: now, from, to }
    }

    /// The gaze at `now`, in thousandths; `still`: at once where the pointer is.
    fn milli(&self, now: u64) -> (i32, i32) {
        let k = smooth(part(now.saturating_sub(self.at) as f32, 0., POINT_MS as f32));
        let mix = |a: i32, b: i32| a + ((b - a) as f32 * k) as i32;
        (mix(self.from.0, self.to.0), mix(self.from.1, self.to.1))
    }

    fn gaze(&self, now: u64, still: bool) -> (f32, f32) {
        let (x, y) = if still { self.to } else { self.milli(now) };
        (x as f32 / 1000., y as f32 / 1000.)
    }
}

/// An eye's lids, each a share of its height: `top` down from its top (1 shut), `low` up from its
/// bottom; `slant` lowers the top lid's inner end (toward the nose), a share of its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lid {
    pub top: f32,
    pub low: f32,
    pub slant: f32,
}

const OPEN: Lid = Lid { top: 0., low: 0., slant: 0. };
/// At ease, a little hooded, so a pointer above can still lift the lids.
const CALM: Lid = Lid { top: 0.12, low: 0., slant: 0. };
/// Suspicious: the lids narrowed, slanted toward the nose, the right one more.
const SQUINT: [Lid; 2] = [Lid { top: 0.35, low: 0.18, slant: 0.22 }, Lid { top: 0.35, low: 0.18, slant: 0.32 }];

/// The face at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub phase: Phase,
    /// How much of it shows.
    pub alpha: f32,
    /// Where it looks: -1 left or up, 1 right or down.
    pub gaze: (f32, f32),
    /// The left eye's, then the right's.
    pub eyes: [Lid; 2],
}

const HIDDEN: Face = Face { phase: Phase::Hidden, alpha: 0., gaze: (0., 0.), eyes: [OPEN, OPEN] };

/// Each eye's lids leant by the gaze: the eye on its side opens a little, the far one narrows (a
/// side-eye); looking up lifts both lids, down lowers them; a squint's slant tilts toward it.
/// Never shut: a blink alone shuts an eye.
pub fn biased(base: [Lid; 2], (gx, gy): (f32, f32)) -> [Lid; 2] {
    let (gx, gy) = (gx.clamp(-1., 1.), gy.clamp(-1., 1.));
    std::array::from_fn(|i| {
        let sign = if i == 0 { -1. } else { 1. };
        let near = sign * gx;
        let lid = base[i];
        let low = (lid.low + 0.05 * (-near).max(0.)).clamp(0., 0.3);
        let top = lid.top - 0.08 * near.max(0.) + 0.1 * (-near).max(0.) + 0.12 * gy;
        // Toward the pointer: for the left eye (its inner end its right) a pointer right lowers it more.
        let slant = if lid.slant > 0. { (lid.slant - sign * gx * 0.08).max(0.) } else { 0. };
        // At least 30% open: subtle, and never shut but by a blink.
        Lid { top: top.clamp(0., 0.7 - low), low, slant }
    })
}

/// How open each eye is, 0 to 1: what its lids leave.
pub fn openness(face: &Face) -> [f32; 2] {
    face.eyes.map(|l| (1. - l.top - l.low).clamp(0., 1.))
}

/// How much of the curtain shows `now`: fading in from `since`, at once under Reduce Motion.
pub fn veil(since: u64, now: u64, still: bool) -> f32 {
    if still { 1. } else { now.saturating_sub(since) as f32 / FADE_IN_MS as f32 }.min(1.)
}

/// When the prompt closed (or closes), while its fade may still play.
fn closed(c: &Curtain) -> Option<u64> {
    c.prompt_until.or(c.closed)
}

/// How much of the prompt shows `now`: fading out over `OUT_MS` once closed, whatever the eyes do.
pub fn prompt_alpha(c: &Curtain, now: u64, still: bool) -> f32 {
    if c.prompt(now) {
        return 1.;
    }
    match closed(c).filter(|_| !still).map(|at| now.saturating_sub(at)) {
        Some(t) if t < OUT_MS => 1. - t as f32 / OUT_MS as f32,
        _ => 0.,
    }
}

/// Peek `k`'s start: the first at `peeks_from`, then one each slot, jittered by the seed.
fn start(c: &Curtain, k: u64) -> u64 {
    let jitter = if k == 0 { 0 } else { crate::repos::splitmix(c.seed ^ k) % JITTER_MS };
    c.peeks_from.saturating_add(k.saturating_mul(SLOT_MS)).saturating_add(jitter)
}

/// The start of the peek playing `now`, and the next one's.
fn peeks(c: &Curtain, now: u64) -> (Option<u64>, u64) {
    if now < c.peeks_from {
        return (None, c.peeks_from);
    }
    let k = (now - c.peeks_from) / SLOT_MS;
    // A peek ends within its own slot (it starts in the slot's first `JITTER_MS`).
    let playing = Some(start(c, k)).filter(|s| (*s..s.saturating_add(PEEK_MS)).contains(&now));
    let next = [k, k.saturating_add(1)].into_iter().map(|k| start(c, k)).find(|s| *s > now).unwrap_or(u64::MAX);
    (playing, next)
}

/// The face `now`.
pub fn face(c: &Curtain, now: u64, still: bool) -> Face {
    // A city shows instead.
    if c.city {
        return HIDDEN;
    }
    // The pointer's place, once moved: the prompt's squint looks at it too.
    let pointed = c.look.map_or((0., 0.), |l| l.gaze(now, still));
    if c.prompt(now) {
        return Face { phase: Phase::Prompt, alpha: 1., gaze: pointed, eyes: biased(SQUINT, pointed) };
    }
    let look = c.look.filter(|l| now < l.until.saturating_add(if still { 0 } else { OUT_MS }));
    let calm = |alpha: f32| Face { phase: Phase::Look, alpha, gaze: pointed, eyes: biased([CALM; 2], pointed) };
    if let Some(l) = look.filter(|l| now < l.until) {
        return calm(if still { 1. } else { part(now.saturating_sub(l.since) as f32, 0., LOOK_IN_MS as f32) });
    }
    // The prompt's squint fades out, unless a look outlived it: then the look's calm eyes do.
    let outlived = |at: u64| look.is_some_and(|l| l.until >= at);
    let alpha = prompt_alpha(c, now, still);
    if closed(c).is_some_and(|at| !outlived(at)) && alpha > 0. {
        return Face { phase: Phase::Out, alpha, gaze: pointed, eyes: biased(SQUINT, pointed) };
    }
    if let Some(l) = look {
        let alpha = part(now.saturating_sub(l.since) as f32, 0., LOOK_IN_MS as f32);
        return calm(alpha.min(1. - part(now.saturating_sub(l.until) as f32, 0., OUT_MS as f32)));
    }
    match peeks(c, now).0.filter(|_| !still) {
        Some(at) => peek((now - at) as f32),
        None => HIDDEN,
    }
}

/// A peek `t` ms in.
fn peek(t: f32) -> Face {
    let alpha = part(t, 0., 500.).min(1. - part(t, 2_900., PEEK_MS as f32));
    let look = |at: f32, from: f32, to: f32| from + (to - from) * smooth(part(t, at, at + GAZE_MS));
    let gx = match t {
        t if t < 1_300. => look(500., 0., -1.),
        t if t < 2_100. => look(1_300., -1., 1.),
        _ => look(2_100., 1., 0.),
    };
    let blink = part(t, BLINK_AT, BLINK_AT + BLINK_MS);
    let shut = if blink > 0. && blink < 1. { (std::f32::consts::PI * blink).sin() } else { 0. };
    let eyes = biased([CALM; 2], (gx, 0.)).map(|l| Lid { top: l.top.max(shut), ..l });
    Face { phase: Phase::Peek, alpha, gaze: (gx, 0.), eyes }
}

/// `t` ms after the system's yes: how much of the curtain shows, and the face winking. None once
/// over, and under Reduce Motion: lifted at once.
pub fn lift(t: u64, still: bool) -> Option<(f32, Face)> {
    if still || t >= LIFT_MS {
        return None;
    }
    let t = t as f32;
    let veil = 1. - part(t, 200., LIFT_MS as f32);
    // From the squint the prompt had: the left eye opens, the right shuts and opens again.
    let open = smooth(part(t, 0., 150.));
    let mix = |a: f32, b: f32| a + (b - a) * open;
    let left = Lid { top: mix(SQUINT[0].top, 0.), low: mix(SQUINT[0].low, 0.), slant: mix(SQUINT[0].slant, 0.) };
    let shut = part(t, 0., 60.).min(1. - part(t, 220., 300.));
    let right = Lid { top: shut, low: mix(SQUINT[1].low, 0.), slant: mix(SQUINT[1].slant, 0.) };
    let alpha = 1. - part(t, 300., 550.);
    Some((veil, Face { phase: Phase::Wink, alpha, gaze: (0., 0.), eyes: [left, right] }))
}

/// When the shell draws the face again: the next frame while something moves (the fade in, a peek,
/// a fade out, the gaze easing to the pointer), else when the next starts. Under Reduce Motion
/// nothing moves: only a look's end.
pub fn wake(c: &Curtain, now: u64, still: bool) -> Option<u64> {
    let look_ends = c.look.map(|l| l.until).filter(|until| *until > now && !c.city);
    if still {
        return look_ends;
    }
    let turns = c.city.then(|| c.turn.wake(now)).flatten();
    let shown = face(c, now, still);
    let easing = c.look.is_some_and(|l| now < l.at.saturating_add(POINT_MS)) && shown.alpha > 0.;
    // A look's fade only while it is what shows (never under the prompt).
    let fading_look = shown.phase == Phase::Look
        && c.look.is_some_and(|l| {
            now < l.since.saturating_add(LOOK_IN_MS) || (l.until..l.until.saturating_add(OUT_MS)).contains(&now)
        });
    let words_fading = (0.01..1.).contains(&prompt_alpha(c, now, still));
    let fading = now < c.since.saturating_add(FADE_IN_MS) || fading_look || words_fading;
    if fading || easing || matches!(shown.phase, Phase::Peek | Phase::Out) {
        return Some(now.saturating_add(FRAME_MS));
    }
    // The prompt or a look on: their end starts a fade out; peeks wait until after them.
    let next_peek =
        Some(peeks(c, now).1).filter(|at| *at < u64::MAX && c.prompt_until.is_none() && look_ends.is_none() && !c.city);
    [c.prompt_until, look_ends, next_peek, turns].into_iter().flatten().min()
}

/// Eye `side` (0 left, 1 right) as a polygon, in points from the face's middle (y down): a circle
/// slid toward the gaze, cut by its top lid's slanted line and its low lid's; shut, a bar.
pub fn outline(face: &Face, side: usize) -> Vec<(f32, f32)> {
    let sign = if side == 0 { -1. } else { 1. };
    let lid = face.eyes[side.min(1)];
    let (ex, r) = (sign * EYE_GAP + face.gaze.0 * EYE_R * 0.6, EYE_R);
    let ey = face.gaze.1 * EYE_R * 0.3;
    if lid.top >= 0.98 {
        // A bar 4 points high with round ends.
        let ends = (0..=8).map(|i| std::f32::consts::PI * (i as f32 / 8. - 0.5));
        let right = ends.clone().map(|a| (ex + r - 2. + 2. * a.cos(), ey + 2. * a.sin()));
        let left = ends.map(|a| (ex - r + 2. - 2. * a.cos(), ey - 2. * a.sin()));
        return right.chain(left).collect();
    }
    let circle: Vec<(f32, f32)> =
        (0..48).map(|i| std::f32::consts::TAU * i as f32 / 48.).map(|a| (ex + r * a.cos(), ey + r * a.sin())).collect();
    let (top, low) = (ey - r + 2. * r * lid.top, ey + r - 2. * r * lid.low);
    // The top lid: from its inner end (toward the nose), lowered by `slant`, to its outer, raised a little.
    let (inner, outer) = (ex - sign * r, ex + sign * r);
    let (y_in, y_out) = (top + lid.slant * r, top - lid.slant * r * 0.3);
    let lid_y = move |x: f32| y_in + (y_out - y_in) * (x - inner) / (outer - inner);
    let below_lid = clip(&circle, move |(x, y)| y - lid_y(x));
    clip(&below_lid, move |(_, y)| low - y)
}

/// The part of convex `poly` where `inside` is not negative (Sutherland–Hodgman, one edge).
fn clip(poly: &[(f32, f32)], inside: impl Fn((f32, f32)) -> f32) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (da, db) = (inside(a), inside(b));
        if da >= 0. {
            out.push(a);
        }
        if (da >= 0.) != (db >= 0.) {
            let k = da / (da - db);
            out.push((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k));
        }
    }
    out
}

fn smooth(x: f32) -> f32 {
    x * x * (3. - 2. * x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curtain::PROMPT_MS;
    use crate::model::{Action, Effect, Model, Origin};

    fn drawn(seed: u64) -> (Model, Curtain) {
        let mut m = Model::default();
        m.update(Action::CurtainDraw { now: 1_000, seed }.sent_by(Origin::User));
        let c = m.curtain.expect("drawn");
        (m, c)
    }

    /// Each peek's start in the first `until` ms.
    fn starts(c: &Curtain, until: u64) -> Vec<u64> {
        let mut at = c.since;
        let mut out = vec![];
        while let Some(next) = wake(c, at, false).filter(|t| *t < until) {
            if face(c, next, false).phase == Phase::Peek && face(c, next.saturating_sub(1), false).phase != Phase::Peek
            {
                out.push(next);
            }
            at = next;
        }
        out
    }

    #[test]
    fn drawn_it_fades_in_and_the_eyes_stay_hidden_until_they_peek() {
        let (_, c) = drawn(7);
        assert_eq!(veil(1_000, 1_000, false), 0.);
        assert!((veil(1_000, 1_350, false) - 0.5).abs() < 1e-6);
        assert_eq!(veil(1_000, 1_000 + FADE_IN_MS, false), 1.);
        assert_eq!(veil(1_000, 1_000, true), 1., "Reduce Motion: at once");
        assert_eq!(face(&c, 1_400, false), HIDDEN);
        assert_eq!(face(&c, 1_000 + FIRST_PEEK_MS - 1, false).phase, Phase::Hidden);
    }

    #[test]
    fn a_peek_fades_in_looks_left_then_right_blinks_and_fades_out() {
        let (_, c) = drawn(7);
        let at = |t: u64| face(&c, 1_000 + FIRST_PEEK_MS + t, false);
        assert_eq!((at(0).phase, at(0).alpha), (Phase::Peek, 0.));
        assert_eq!(at(500).alpha, 1.);
        assert_eq!(at(1_000).gaze, (-1., 0.), "left");
        assert_eq!(at(1_800).gaze, (1., 0.), "right");
        let [left, right] = openness(&at(1_000));
        assert!(left > right, "a side-eye: the eye it looks toward the more open");
        assert!(at(BLINK_AT as u64 + 75).eyes.iter().all(|l| l.top > 0.98), "blinks");
        assert!(at(2_200).eyes.iter().all(|l| l.slant == 0. && l.top < 0.35), "eyes open, no squint");
        assert!(at(3_150).alpha > 0. && at(3_150).alpha < 1., "fading out");
        assert_eq!(at(PEEK_MS), HIDDEN, "hidden again");
        assert_eq!(face(&c, 1_000 + FIRST_PEEK_MS + 1_000, true), HIDDEN, "Reduce Motion: no peek");
    }

    #[test]
    fn peeks_come_every_45_to_90_seconds_as_the_seed_says() {
        let (_, c) = drawn(7);
        let hour = c.since + 3_600_000;
        let seven = starts(&c, hour);
        assert_eq!(seven[0], 1_000 + FIRST_PEEK_MS);
        assert!(seven.len() > 40 && seven.len() < 80, "{}", seven.len());
        for pair in seven.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((45_000..=90_000).contains(&gap), "{gap}");
        }
        let (_, other) = drawn(8);
        assert_ne!(starts(&other, hour), seven, "another seed, another schedule");
        assert_eq!(starts(&c, hour), seven, "the same seed, the same");
    }

    #[test]
    fn at_rest_it_asks_for_no_frame_but_the_next_peek_and_at_most_30_a_second() {
        let (_, c) = drawn(7);
        assert_eq!(wake(&c, 1_000, false), Some(1_000 + FRAME_MS), "fading in");
        assert_eq!(wake(&c, 1_000 + FADE_IN_MS, false), Some(1_000 + FIRST_PEEK_MS), "at rest: the peek's start");
        assert_eq!(wake(&c, 1_000 + FIRST_PEEK_MS + 10, false), Some(1_000 + FIRST_PEEK_MS + 10 + FRAME_MS));
        let after = 1_000 + FIRST_PEEK_MS + PEEK_MS;
        let next = wake(&c, after, false).expect("the next peek");
        assert!(next >= after + 40_000, "nothing between peeks: {next}");
        assert!(FRAME_MS * 30 > 1_000, "under 30 a second");
        for now in [1_000, 2_000, 3_000, 500_000] {
            assert_eq!(wake(&c, now, true), None, "Reduce Motion: no frame");
        }
    }

    #[test]
    fn a_key_squints_at_once_with_the_prompt_and_it_fades_out_with_it() {
        let (mut m, _) = drawn(7);
        // Mid-peek, looking left: the key wins.
        m.update(Action::CurtainStir { now: 3_500 }.sent_by(Origin::User));
        let c = m.curtain.expect("up");
        let squint = face(&c, 3_500, false);
        assert_eq!((squint.phase, squint.alpha, squint.gaze), (Phase::Prompt, 1., (0., 0.)));
        let [left, right] = squint.eyes;
        assert!(left.top > 0. && left.low > 0. && left.slant > 0., "narrowed, slanted to the nose");
        assert!(right.slant > left.slant, "one more");
        assert_eq!(face(&c, 3_500, true), squint, "Reduce Motion: the same, still");
        assert_eq!(wake(&c, 3_600, false), Some(3_500 + PROMPT_MS), "still while it shows: none but its close");
        // 5 s with no input: out over `OUT_MS`, before and after the tick that closes the prompt.
        let close = 3_500 + PROMPT_MS;
        assert_eq!(face(&c, close + 250, false).phase, Phase::Out);
        m.update(Action::Tick { now: close }.sent_by(Origin::System));
        let c = m.curtain.expect("up");
        let out = face(&c, close + 250, false);
        assert!(out.phase == Phase::Out && (out.alpha - 0.5).abs() < 1e-6);
        assert_eq!(wake(&c, close + 250, false), Some(close + 250 + FRAME_MS));
        assert_eq!(face(&c, close + OUT_MS, false), HIDDEN);
        assert_eq!(face(&c, close, true), HIDDEN, "Reduce Motion: gone with the prompt");
        // No peek for a while after.
        let next = wake(&c, close + OUT_MS, false).expect("a peek later");
        assert!(next >= close + OUT_MS + QUIET_MS, "{next}");
    }

    #[test]
    fn lifted_the_model_is_down_at_once_and_the_eyes_wink_over_it() {
        let (mut m, _) = drawn(7);
        m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
        let yes = m.update(Action::CurtainAnswer { since: 1_000, ok: true }.sent_by(Origin::System));
        assert_eq!(m.curtain, None, "input reaches the workspace at once");
        assert!(
            yes.iter().any(|e| matches!(e, Effect::CurtainLift { curtain, city: None } if curtain.since == 1_000)),
            "{yes:?}"
        );
        let no = {
            let (mut m, _) = drawn(7);
            m.update(Action::CurtainStir { now: 2_000 }.sent_by(Origin::User));
            m.update(Action::CurtainAnswer { since: 1_000, ok: false }.sent_by(Origin::System))
        };
        assert!(!no.iter().any(|e| matches!(e, Effect::CurtainLift { .. })), "a no lifts nothing");
        let (veil0, wink) = lift(0, false).expect("plays");
        assert_eq!((veil0, wink.phase, wink.alpha), (1., Phase::Wink, 1.));
        let (_, shut) = lift(150, false).expect("plays");
        assert!(shut.eyes[1].top > 0.98 && shut.eyes[0].top < 0.01, "the right eye shut, the left open");
        let (half, fading) = lift(400, false).expect("plays");
        assert!(half > 0. && half < 1. && fading.alpha < 1.);
        assert_eq!(lift(LIFT_MS, false), None, "over");
        assert_eq!(lift(0, true), None, "Reduce Motion: at once");
    }

    #[test]
    fn its_eyes_are_shapes_cut_by_their_lids() {
        let (_, c) = drawn(7);
        let open = outline(&HIDDEN, 0);
        assert!(open.iter().all(|(x, y)| (x + EYE_GAP).hypot(*y) <= EYE_R + 0.01), "a circle about its middle");
        let squint = face(&Curtain { prompt_until: Some(u64::MAX), ..c }, 0, false);
        // Each eye's highest point is on its outer side: the lid is lower toward the nose.
        let highest =
            |side: usize| outline(&squint, side).into_iter().fold((0., f32::MAX), |a, p| if p.1 < a.1 { p } else { a });
        assert!(highest(0).0 < -EYE_GAP - 10., "left eye: {:?}", highest(0));
        assert!(highest(1).0 > EYE_GAP + 10., "right eye: {:?}", highest(1));
        assert!(highest(1).1 > -EYE_R * 0.6, "narrowed: {:?}", highest(1));
        let low = outline(&squint, 1).iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!(low < EYE_R * 0.7, "the low lid up: {low}");
        let shut = Face { eyes: [Lid { top: 1., ..OPEN }; 2], ..HIDDEN };
        assert!(outline(&shut, 1).iter().all(|p| p.1.abs() <= 2.01), "shut: a bar");
        let left = Face { gaze: (-1., 0.), ..HIDDEN };
        let mid = |pts: Vec<(f32, f32)>| pts.iter().map(|p| p.0).sum::<f32>() / pts.len() as f32;
        assert!(mid(outline(&left, 1)) < EYE_GAP - 20., "looking left: slid left");
    }

    #[test]
    fn a_pointer_move_brings_the_eyes_in_calm_following_it_and_5_s_still_they_go() {
        let (mut m, _) = drawn(7);
        // Left of the face and a little above: in calm, no prompt, nothing asked.
        let moved = m.update(Action::CurtainPoint { now: 10_000, dx: -800, dy: -150 }.sent_by(Origin::User));
        assert!(moved.is_empty(), "{moved:?}");
        let c = m.curtain.expect("up");
        assert!(c.prompt_until.is_none() && !c.asking, "a move opens no prompt");
        assert_eq!(face(&c, 10_000, false).alpha, 0., "fading in");
        let look = face(&c, 10_400, false);
        assert_eq!((look.phase, look.alpha), (Phase::Look, 1.));
        assert_eq!(look.gaze, (-1., -0.5), "toward the pointer, all the way left at its reach");
        assert!(look.eyes.iter().all(|l| l.slant == 0.), "calm: no squint");
        // To the right: eased over, there by `POINT_MS`.
        m.update(Action::CurtainPoint { now: 11_000, dx: 200, dy: 0 }.sent_by(Origin::User));
        let c = m.curtain.expect("up");
        let half = face(&c, 11_075, false).gaze.0;
        assert!(half > -1. && half < 0.5, "easing: {half}");
        assert_eq!(face(&c, 11_000 + POINT_MS, false).gaze, (0.5, 0.));
        assert_eq!(face(&c, 11_000, true).gaze, (0.5, 0.), "Reduce Motion: at once");
        // 5 s with no move: out over `OUT_MS`, then hidden; no peek for a quiet while.
        let end = 11_000 + LOOK_MS;
        assert_eq!(face(&c, end - 1, false).alpha, 1.);
        assert!(face(&c, end + 250, false).alpha < 1.);
        assert_eq!(face(&c, end + OUT_MS, false), HIDDEN);
        assert_eq!(face(&c, end, true), HIDDEN, "Reduce Motion: gone at once");
        assert!(wake(&c, end + OUT_MS, false).expect("a peek later") >= end + OUT_MS + QUIET_MS);
        // A client's move does nothing.
        let mut m2 = drawn(7).0;
        m2.update(Action::CurtainPoint { now: 10_000, dx: 5, dy: 5 }.sent_by(Origin::Socket));
        assert_eq!(m2.curtain.and_then(|c| c.look), None);
    }

    #[test]
    fn over_a_city_it_never_shows_nor_asks_for_frames() {
        // Its city long there.
        let c = Curtain { city: true, since: 100_000, peeks_from: 101_500, ..drawn(7).1 };
        let rest = c.since + FADE_IN_MS;
        assert_eq!(wake(&c, c.since, false), Some(c.since + FRAME_MS), "the curtain still fades in");
        assert_eq!((face(&c, c.peeks_from + 600, false), wake(&c, rest, false)), (HIDDEN, None), "no peek");
        let look = Some(Look { since: rest, until: rest + LOOK_MS, at: rest, from: (0, 0), to: (500, 0) });
        let looked = Curtain { look, ..c };
        assert_eq!((face(&looked, rest + 300, false), wake(&looked, rest + 10, false)), (HIDDEN, None));
        let asked = Curtain { prompt_until: Some(rest + 5_000), ..c };
        assert_eq!((face(&asked, rest, false), wake(&asked, rest, false)), (HIDDEN, asked.prompt_until));
        assert_eq!(wake(&asked, rest + 5_100, false), Some(rest + 5_100 + FRAME_MS), "the prompt fades out");
    }

    #[test]
    fn with_the_prompt_up_the_squint_follows_the_pointer() {
        let (mut m, _) = drawn(7);
        m.update(Action::CurtainStir { now: 10_000 }.sent_by(Origin::User));
        m.update(Action::CurtainPoint { now: 10_100, dx: 400, dy: 0 }.sent_by(Origin::User));
        let c = m.curtain.expect("up");
        let f = face(&c, 10_100 + POINT_MS, false);
        assert_eq!((f.phase, f.gaze), (Phase::Prompt, (1., 0.)));
        assert!(f.eyes[0].slant > 0. && f.eyes[1].slant > 0., "still squinting");
        let [left, right] = openness(&f);
        assert!(right > left, "the far eye the narrower");
        assert_eq!(face(&c, 10_100, true).gaze, (1., 0.), "Reduce Motion: jumps");
    }

    #[test]
    fn each_eye_leans_by_where_the_pointer_is() {
        let open = |gaze| {
            let eyes = biased([CALM; 2], gaze);
            eyes.map(|l| 1. - l.top - l.low)
        };
        let [l, r] = open((0., 0.));
        assert_eq!(l, r, "centred: alike");
        let [l, r] = open((-1., 0.));
        assert!(l > open((0., 0.))[0] && r < open((0., 0.))[1], "left: the left opens, the right narrows");
        let [l, r] = open((1., 0.));
        assert!(r > l, "right: the right the more open");
        assert!(open((0., -1.))[0] > open((0., 0.))[0], "up: lids lifted");
        assert!(open((0., 1.))[0] < open((0., 0.))[0], "down: lids lowered");
        // Never shut outside a blink, at any corner, from calm or the squint.
        for base in [[CALM; 2], SQUINT] {
            for gaze in [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.), (3., 3.)] {
                assert!(biased(base, gaze).iter().all(|l| l.top + l.low <= 0.7 + 1e-6), "{gaze:?}");
            }
        }
        // The squint's slant tilts toward the pointer: right, the left eye's lid lower at its inner end.
        let right = biased(SQUINT, (1., 0.));
        assert!(right[0].slant > SQUINT[0].slant && right[1].slant < SQUINT[1].slant);
    }

    #[test]
    fn a_move_goes_on_from_the_face_shown_never_a_jump() {
        let point = |m: &mut Model, now, dx| m.update(Action::CurtainPoint { now, dx, dy: 0 }.sent_by(Origin::User));
        // Mid-peek, looking left: it stays in, and eases from the left.
        let (mut m, _) = drawn(7);
        point(&mut m, 3_500, 400);
        let c = m.curtain.expect("up");
        assert_eq!((face(&c, 3_500, false).alpha, face(&c, 3_500, false).gaze), (1., (-1., 0.)));
        // Fading out: it comes back from as much as showed.
        point(&mut m, 10_000, -400);
        let fading = face(&m.curtain.expect("up"), 15_350, false).alpha;
        point(&mut m, 15_350, -400);
        let back = face(&m.curtain.expect("up"), 15_350, false).alpha;
        assert!(back > 0. && (back - fading).abs() < 0.05, "{fading} then {back}");
        // The prompt up after the look went: a move eases from where the squint looked, not the middle.
        m.update(Action::CurtainStir { now: 30_000 }.sent_by(Origin::User));
        point(&mut m, 30_100, 0);
        assert_eq!(face(&m.curtain.expect("up"), 30_100, false).gaze, (-1., 0.));
    }

    #[test]
    fn the_prompt_closed_under_a_look_never_comes_back() {
        let (mut m, _) = drawn(7);
        m.update(Action::CurtainStir { now: 10_000 }.sent_by(Origin::User));
        m.update(Action::CurtainPoint { now: 10_200, dx: 0, dy: 0 }.sent_by(Origin::User));
        m.update(Action::Tick { now: 10_000 + PROMPT_MS }.sent_by(Origin::System));
        let c = m.curtain.expect("up");
        // The words fade out as the eyes go calm; once the look ends, its calm fades, not the squint.
        let mut last = 1.;
        for now in (15_000..15_700).step_by(50) {
            let words = prompt_alpha(&c, now, false);
            assert!(words <= last, "the words never come back at {now}");
            last = words;
            assert_ne!(face(&c, now, false).phase, Phase::Out, "at {now}");
        }
    }

    #[test]
    fn under_the_prompt_a_look_ending_asks_for_no_frame() {
        let (mut m, _) = drawn(7);
        m.update(Action::CurtainPoint { now: 10_000, dx: 0, dy: 0 }.sent_by(Origin::User));
        m.update(Action::CurtainStir { now: 11_000 }.sent_by(Origin::User));
        let c = m.curtain.expect("up");
        assert_eq!(wake(&c, 15_100, false), Some(11_000 + PROMPT_MS));
    }

    #[test]
    fn a_still_pointer_asks_for_no_frame() {
        let (mut m, _) = drawn(7);
        m.update(Action::CurtainPoint { now: 10_000, dx: -300, dy: 0 }.sent_by(Origin::User));
        let c = m.curtain.expect("up");
        assert_eq!(wake(&c, 10_100, false), Some(10_100 + FRAME_MS), "fading in, easing");
        assert_eq!(wake(&c, 10_500, false), Some(10_000 + LOOK_MS), "still: none until it goes");
        assert_eq!(wake(&c, 10_500, true), Some(10_000 + LOOK_MS), "Reduce Motion: only its end");
    }
}
