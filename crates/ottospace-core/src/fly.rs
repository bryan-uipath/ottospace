//! The centred new-task box leaving (the canvas "NewTaskFly"): on ↵ it grows into
//! the drawer as the task's pane; closed any other way it fades. Where it is `t` ms after: pure, the
//! shell keeps the clock and draws a ghost over a model that has already moved on. Under Reduce
//! Motion (`calm`) nothing plays: the drawer is there at once.

/// The grow: the box moves right, stretches to the drawer's height and squares its corners.
pub const GROW_MS: f32 = 350.;
/// The fade, for Esc, ⇧↵ and ⌘↵.
pub const FADE_MS: f32 = 150.;
/// The box's corner radius at rest, in points.
pub const RADIUS: f32 = 10.;

/// The grow into a new task's pane (`pane_tabs`): quicker, as the pane is where the eye already is.
pub const FILL_MS: f32 = 200.;
/// How long the landed ghost waits at most for the pane's page to paint before fading (a page stuck).
pub const FILL_WAIT_MS: f32 = 1000.;

/// The ghost at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// How far from the box's place to the drawer's: 0 at the box, 1 at the drawer.
    pub at: f32,
    /// How much of the ghost shows.
    pub alpha: f32,
    /// How much of the dim over the panes is left.
    pub dim: f32,
    /// Its corner radius, in points.
    pub radius: f32,
}

/// The ghost `t` ms after the box left; `grow`: into the drawer, else a fade where it was. None once
/// it is over, and always under Reduce Motion.
pub fn frame(t: f32, grow: bool, calm: bool) -> Option<Frame> {
    use crate::seal::part;
    let end = if grow { GROW_MS } else { FADE_MS };
    if calm || !(0. ..end).contains(&t) {
        return None;
    }
    if !grow {
        let left = 1. - part(t, 0., FADE_MS);
        return Some(Frame { at: 0., alpha: left, dim: left, radius: RADIUS });
    }
    // It travels for most of it; it fades into the drawer drawn under it over the last part.
    let at = crate::seal::ease_out(part(t, 0., GROW_MS * 0.8));
    let alpha = 1. - part(t, GROW_MS * 0.6, GROW_MS);
    let dim = 1. - part(t, 0., GROW_MS * 0.6);
    Some(Frame { at, alpha, dim, radius: RADIUS * (1. - at) })
}

/// The ghost `t` ms after a new task's box left, growing into its conversation's pane (`pane_tabs`):
/// it lands by 80%, fading into the pane drawn under it from 50%, or, once landed, from when the
/// pane's page painted (`shown`, ms; None: not yet), `FILL_WAIT_MS` at most: never the native
/// conversation, then the page snapping in. None once over, and under Reduce Motion.
pub fn fill(t: f32, shown: Option<f32>, calm: bool) -> Option<Frame> {
    use crate::seal::part;
    let fade = shown.unwrap_or(f32::INFINITY).clamp(FILL_MS * 0.5, FILL_MS * 0.8 + FILL_WAIT_MS);
    let end = fade + FILL_MS * 0.5;
    if calm || !(0. ..end).contains(&t) {
        return None;
    }
    // A quart's ease out: it leaves fast and settles softly.
    let at = 1. - (1. - part(t, 0., FILL_MS * 0.8)).powi(4);
    let alpha = 1. - part(t, fade, end);
    let dim = 1. - part(t, 0., FILL_MS * 0.5);
    Some(Frame { at, alpha, dim, radius: RADIUS * (1. - at) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grow_travels_to_the_drawer_squares_its_corners_and_ends() {
        let start = frame(0., true, false).expect("plays");
        assert_eq!((start.at, start.alpha, start.dim, start.radius), (0., 1., 1., RADIUS));
        let late = frame(GROW_MS * 0.9, true, false).expect("plays");
        assert_eq!((late.at, late.dim, late.radius), (1., 0., 0.));
        assert!(late.alpha > 0. && late.alpha < 1.);
        assert!(frame(GROW_MS * 0.2, true, false).is_some_and(|f| f.at > 0.4), "most of the way early: eased out");
        assert_eq!(frame(GROW_MS, true, false), None);
    }

    #[test]
    fn the_fade_stays_where_it_was() {
        let mid = frame(FADE_MS / 2., false, false).expect("plays");
        assert_eq!((mid.at, mid.alpha, mid.dim), (0., 0.5, 0.5));
        assert_eq!(frame(FADE_MS, false, false), None);
    }

    #[test]
    fn the_fill_lands_on_the_pane_and_fades_into_it() {
        let shown = Some(0.);
        let start = fill(0., shown, false).expect("plays");
        assert_eq!((start.at, start.alpha, start.dim, start.radius), (0., 1., 1., RADIUS));
        let landed = fill(FILL_MS * 0.8, shown, false).expect("plays");
        assert_eq!((landed.at, landed.dim, landed.radius), (1., 0., 0.));
        assert!(landed.alpha > 0. && landed.alpha < 1.);
        assert!(fill(FILL_MS * 0.2, shown, false).is_some_and(|f| f.at > 0.6), "eased out");
        assert_eq!((fill(FILL_MS, shown, false), fill(-1., shown, false)), (None, None));
    }

    #[test]
    fn the_landed_fill_waits_for_the_page_then_fades_into_it() {
        // Not painted yet: landed and whole, however long, up to the wait.
        let waiting = fill(600., None, false).expect("waits");
        assert_eq!((waiting.at, waiting.alpha, waiting.dim, waiting.radius), (1., 1., 0., 0.));
        // Painted at 600 ms: it fades from there.
        let fading = fill(650., Some(600.), false).expect("fades");
        assert!(fading.alpha > 0. && fading.alpha < 1.);
        assert_eq!(fill(600. + FILL_MS * 0.5, Some(600.), false), None);
        // A page stuck: it fades after the wait all the same.
        let last = FILL_MS * 0.8 + FILL_WAIT_MS + FILL_MS * 0.5;
        assert!(fill(last - 1., None, false).is_some());
        assert_eq!(fill(last, None, false), None);
    }

    #[test]
    fn reduce_motion_plays_nothing() {
        assert_eq!((frame(0., true, true), frame(0., false, true), fill(0., None, true)), (None, None, None));
        assert_eq!(frame(-1., true, false), None);
    }
}
