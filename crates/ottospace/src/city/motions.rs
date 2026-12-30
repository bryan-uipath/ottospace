//! An agent's motions over a city: what each looks like, and how it moves. Core Animation plays them
//! under the window's content (`ottospace_mac::motion_layer`): a call that runs for an hour asks for
//! no frame. Under Reduce Motion the same marks, still. One at a time for an agent: its call's, else
//! its mood's, else that it is busy.
use super::*;
use ottospace_mac::motion_layer::{Colour, Mark, Of, Track};
use std::f32::consts::{PI, TAU};

/// Every motion of a cycle's length keeps one beat with the others of it.
const BREATH: f32 = 2.8;
const FALL: f32 = 1.5;
const WAVE: f32 = 1.8;
const THINK: f32 = 1.4;
/// Shorter than a read's file is held: each row lights once.
const READ: f32 = 1.3;
const TALK: f32 = 2.4;
/// A ping, then a rest: needs-you may wait hours.
const RADAR: f32 = 4.5;

/// An agent's marks: `key` tells them apart, `calm` holds them still.
pub(super) struct Marks<'a> {
    pub(super) out: &'a mut Vec<Mark>,
    pub(super) key: String,
    pub(super) calm: bool,
    /// The live layer's top left, in the window.
    pub(super) origin: Point<Pixels>,
}

fn ring(r: f32, from: f32, sweep: f32) -> Vec<[f32; 2]> {
    let steps = (sweep.abs() / TAU * 48.).ceil().max(2.) as usize;
    (0..=steps).map(|k| from + sweep * k as f32 / steps as f32).map(|a| [r * a.cos(), r * a.sin()]).collect()
}

/// A box of `w` × `h` round its middle, its corners round.
fn rounded(w: f32, h: f32, r: f32) -> Vec<[f32; 2]> {
    let (x, y) = (w / 2. - r, h / 2. - r);
    let corner = |cx: f32, cy: f32, from: f32| ring(r, from, PI / 2.).into_iter().map(move |[a, b]| [cx + a, cy + b]);
    let sides = [(x, y, 0.), (-x, y, PI / 2.), (-x, -y, PI), (x, -y, PI * 1.5)];
    sides.into_iter().flat_map(|(cx, cy, from)| corner(cx, cy, from)).collect()
}

/// `keys` played `late` (a share of the cycle) after the cycle starts, wrapped round its end.
fn late(keys: &[(f32, f32)], late: f32) -> Vec<(f32, f32)> {
    let turned = ottospace_core::seal::keys((1. - late).rem_euclid(1.), keys);
    let mut moved: Vec<_> =
        keys.iter().filter(|key| key.0 < 1.).map(|(t, v)| ((t + late).rem_euclid(1.), *v)).collect();
    moved.sort_by(|a, b| a.0.total_cmp(&b.0));
    if moved.first().is_none_or(|key| key.0 > 0.) {
        moved.insert(0, (0., turned));
    }
    moved.push((1., turned));
    moved
}

impl Marks<'_> {
    fn mark(&mut self, name: &str, at: Point<Pixels>, points: Vec<[f32; 2]>, secs: f32) -> &mut Mark {
        let at = at - self.origin;
        self.out.push(Mark {
            key: format!("{}:{name}", self.key),
            at: [at.x.into(), at.y.into()],
            points,
            closed: false,
            line: None,
            fill: None,
            opacity: 1.,
            tracks: Vec::new(),
            secs,
            once: false,
        });
        self.out.last_mut().expect("just pushed")
    }

    /// Moves the last mark, unless still.
    fn plays(&mut self, tracks: Vec<Track>) {
        if let Some(mark) = self.out.last_mut().filter(|_| !self.calm) {
            mark.tracks = tracks;
        }
    }

    /// Busy, no call or mood to show: a ring round its icon (`side` wide) breathes.
    pub(super) fn busy(&mut self, at: Point<Pixels>, side: f32, colour: Hsla) {
        let mark = self.mark("busy", at, ring(side / 2. + 3.5, 0., TAU), BREATH);
        (mark.closed, mark.line, mark.opacity) = (true, Some((rgba(colour), 1.5)), 0.35);
        self.plays(vec![
            Track(Of::Opacity, vec![(0., 0.1), (0.5, 0.6), (1., 0.1)]),
            Track(Of::Scale, vec![(0., 0.97), (0.5, 1.05), (1., 0.97)]),
        ]);
    }

    /// A shell line runs: a drop of light falls from its icon to its building or the ground and rings
    /// there. None of it when there is no room to fall.
    pub(super) fn beam(&mut self, from: Point<Pixels>, to: Point<Pixels>, colour: Hsla) -> bool {
        let way = [f32::from(to.x - from.x), f32::from(to.y - from.y)];
        if way[1] < 12. {
            return false;
        }
        let line = vec![[0., 0.], way];
        self.mark("way", from, line.clone(), FALL).line = Some((rgba(colour.opacity(0.28)), 1.));
        // Its glow, wide and faint, then the drop. Both about 26 points long whatever the way's length.
        let long = (26. / way[0].hypot(way[1])).min(0.6);
        // Still, the way alone shows.
        let falls = [("glow", 6., 0.22), ("drop", 2., 1.)];
        for (name, width, alpha) in falls.into_iter().take(if self.calm { 0 } else { 2 }) {
            self.mark(name, from, line.clone(), FALL).line = Some((rgba(colour.opacity(alpha)), width));
            self.plays(vec![
                Track(Of::Start, vec![(0., 0.), (long * 0.6, 0.), (0.62, 1.), (1., 1.)]),
                Track(Of::End, vec![(0., 0.), (0.62 * (1. - long * 0.6), 1.), (1., 1.)]),
                Track(Of::Opacity, vec![(0., 0.), (0.08, 1.), (0.6, 1.), (0.64, 0.), (1., 0.)]),
            ]);
        }
        // Where it lands: a flat ring on the roof.
        let flat = ring(11., 0., TAU).into_iter().map(|[x, y]| [x, y * 0.5]).collect();
        let mark = self.mark("land", to, flat, FALL);
        (mark.closed, mark.line) = (true, Some((rgba(colour), 1.5)));
        mark.opacity = 0.5;
        self.plays(vec![
            Track(Of::Scale, vec![(0., 0.2), (0.5, 0.2), (1., 1.25)]),
            Track(Of::Opacity, vec![(0., 0.), (0.5, 0.), (0.58, 0.9), (1., 0.)]),
        ]);
        true
    }

    /// A network or MCP call runs: three arcs over its icon light outward in turn.
    pub(super) fn waves(&mut self, top: Point<Pixels>, colour: Hsla) {
        for k in 0..3 {
            let r = 5. + (WAVES - 5.) * k as f32 / 2.;
            let sweep = PI * 0.5;
            let arc = ring(r, -PI / 2. - sweep / 2., sweep);
            let mark = self.mark(&format!("wave{k}"), top + point(px(0.), px(2.)), arc, WAVE);
            (mark.line, mark.opacity) = (Some((rgba(colour), 1.75)), 0.9 - 0.25 * k as f32);
            self.plays(vec![Track(
                Of::Opacity,
                late(&[(0., 0.18), (0.18, 1.), (0.55, 0.18), (1., 0.18)], k as f32 * 0.16),
            )]);
        }
    }

    /// Thinking: three dots over its icon, each lifting in turn.
    pub(super) fn thinks(&mut self, at: Point<Pixels>, colour: Hsla) {
        for k in 0..3 {
            let mark =
                self.mark(&format!("dot{k}"), at + point(px((k as f32 - 1.) * 5.), px(0.)), ring(1.6, 0., TAU), THINK);
            (mark.fill, mark.opacity) = (Some(rgba(colour)), 0.7);
            let turn = k as f32 * 0.13;
            self.plays(vec![
                Track(Of::Drop, late(&[(0., 0.), (0.18, -3.), (0.4, 0.), (1., 0.)], turn)),
                Track(Of::Opacity, late(&[(0., 0.35), (0.18, 1.), (0.4, 0.35), (1., 0.35)], turn)),
            ]);
        }
    }

    /// Its reply streams: a bubble beside it, two lines of it being written.
    pub(super) fn talks(&mut self, at: Point<Pixels>, colour: Hsla) {
        let middle = at + point(px(9.), px(-3.));
        let mark = self.mark("bubble", middle, rounded(18., 13., 4.), TALK);
        (mark.closed, mark.fill) = (true, Some(rgba(Hsla::from(rgb(theme::SELECTED)))));
        mark.line = Some((rgba(colour.opacity(0.55)), 1.));
        for (k, (y, long)) in [(-2., 10.), (2., 6.)].into_iter().enumerate() {
            let mark = self.mark(&format!("said{k}"), middle + point(px(-5.), px(y)), vec![[0., 0.], [long, 0.]], TALK);
            mark.line = Some((rgba(colour), 1.5));
            let from = 0.05 + 0.35 * k as f32;
            self.plays(vec![
                Track(Of::End, vec![(0., 0.), (from, 0.), (from + 0.33, 1.), (1., 1.)]),
                // Not a dot before it starts, and gone before the next.
                Track(Of::Opacity, vec![(0., 0.), (from, 0.), (from + 0.02, 1.), (0.9, 1.), (1., 0.)]),
            ]);
        }
    }

    /// It reads its file: each row of code on its roof (`rows`, their tops in the window) lights in
    /// turn. Still, the picture's own rows say it. `who` tells its sub-agents' apart.
    pub(super) fn reads(&mut self, who: &str, rows: &[[Point<Pixels>; 4]], colour: Hsla) {
        for (k, face) in rows.iter().enumerate().take(if self.calm { 0 } else { rows.len() }) {
            let points = face.iter().map(|p| [(p.x - face[0].x).into(), (p.y - face[0].y).into()]).collect();
            let mark = self.mark(&format!("row{k}{who}"), face[0], points, READ);
            (mark.closed, mark.fill, mark.opacity) = (true, Some(rgba(colour)), 0.);
            let turn = k as f32 / rows.len() as f32;
            self.plays(vec![Track(Of::Opacity, late(&[(0., 0.), (0.08, 0.95), (0.3, 0.), (1., 0.)], turn))]);
        }
    }

    /// A message just sent to it: a ring draws in to its icon, once. `at` names the message.
    pub(super) fn sent(&mut self, middle: Point<Pixels>, side: f32, colour: Hsla, at: u64) {
        if self.calm {
            return;
        }
        let mark = self.mark(&format!("sent{at}"), middle, ring(side / 2. + 4., 0., TAU), MOOD_SENT.as_secs_f32());
        (mark.closed, mark.line, mark.opacity, mark.once) = (true, Some((rgba(colour), 1.75)), 0., true);
        self.plays(vec![
            Track(Of::Scale, vec![(0., 2.), (1., 1.)]),
            Track(Of::Opacity, vec![(0., 0.), (0.25, 0.9), (0.8, 0.9), (1., 0.)]),
        ]);
    }

    /// It needs the person: an amber ring stays (on its roof, `ring` seen through the camera; else
    /// round its icon), and every few seconds one wave leaves it.
    pub(super) fn radar(&mut self, at: Point<Pixels>, ring: Vec<[f32; 2]>, colour: Hsla) {
        for (name, opacity) in [("still", 1.), ("ping", 0.)] {
            if self.calm && name == "ping" {
                return;
            }
            let mark = self.mark(name, at, ring.clone(), RADAR);
            (mark.closed, mark.line, mark.opacity) = (true, Some((rgba(colour), beacon::RING)), opacity);
        }
        self.plays(vec![
            Track(Of::Scale, vec![(0., 1.), (0.4, 1.9), (1., 1.9)]),
            Track(Of::Opacity, vec![(0., 0.8), (0.4, 0.), (1., 0.)]),
        ]);
    }
}

/// A circle of radius `r` round nothing's middle: a radar's with no roof.
pub(super) fn round(r: f32) -> Vec<[f32; 2]> {
    ring(r, 0., TAU)
}

fn rgba(colour: Hsla) -> Colour {
    let gpui::Rgba { r, g, b, a } = colour.into();
    [r, g, b, a]
}

/// `marks` painted in the window, as they are at rest: for a place with no live layer.
pub(super) fn paint_still(marks: &[Mark], origin: Point<Pixels>, window: &mut Window) {
    let hsla = |[r, g, b, a]: Colour, opacity: f32| Hsla::from(gpui::Rgba { r, g, b, a: a * opacity });
    for mark in marks {
        let at = origin + point(px(mark.at[0]), px(mark.at[1]));
        let trace = |mut path: PathBuilder, colour, window: &mut Window| {
            for (n, [x, y]) in mark.points.iter().enumerate() {
                let to = at + point(px(*x), px(*y));
                if n == 0 { path.move_to(to) } else { path.line_to(to) }
            }
            if mark.closed {
                path.close();
            }
            crate::dial::stroke(window, path, colour);
        };
        if let Some(colour) = mark.fill {
            trace(PathBuilder::fill(), hsla(colour, mark.opacity), window);
        }
        if let Some((colour, width)) = mark.line {
            trace(PathBuilder::stroke(px(width)), hsla(colour, mark.opacity), window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Core Animation drops an animation whose times are not in order from 0 to 1.
    #[test]
    fn every_track_runs_from_start_to_end_and_joins_up() {
        let mut out = Vec::new();
        let (at, colour) = (point(px(50.), px(50.)), Hsla::from(rgb(theme::TEXT)));
        let mut marks = Marks { out: &mut out, key: "a".into(), calm: false, origin: Point::default() };
        marks.busy(at, ICON, colour);
        for far in [13., 40., 900.] {
            marks.key = format!("{far}");
            assert!(marks.beam(at, at + point(px(3.), px(far)), colour));
        }
        assert!(!marks.beam(at, at + point(px(0.), px(5.)), colour), "no room to fall");
        marks.waves(at, colour);
        marks.thinks(at, colour);
        marks.talks(at, colour);
        marks.radar(at, round(12.), colour);
        marks.reads("", &[[at; 4]; 6], colour);
        for mark in &out {
            for Track(of, keys) in &mark.tracks {
                assert!(*of != Of::Opacity || keys.iter().any(|key| key.1 >= 0.5), "{} never seen", mark.key);
                let times: Vec<f32> = keys.iter().map(|key| key.0).collect();
                assert!(
                    times.is_sorted() && times[0] == 0. && times[times.len() - 1] == 1.,
                    "{} {of:?} {times:?}",
                    mark.key
                );
                let fades = mark
                    .tracks
                    .iter()
                    .any(|Track(of, keys)| *of == Of::Opacity && keys[0].1.min(keys[keys.len() - 1].1) == 0.);
                assert!(fades || (keys[0].1 - keys[keys.len() - 1].1).abs() < 1e-4, "{} {of:?} jumps", mark.key);
            }
        }
        let mut keys: Vec<&str> = out.iter().map(|mark| mark.key.as_str()).collect();
        let all = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all, "each mark its own layer");
    }

    #[test]
    fn under_reduce_motion_nothing_moves() {
        let mut out = Vec::new();
        let (at, colour) = (point(px(50.), px(50.)), Hsla::from(rgb(theme::TEXT)));
        let mut marks = Marks { out: &mut out, key: "a".into(), calm: true, origin: Point::default() };
        marks.sent(at, ICON, colour, 1);
        marks.reads("", &[[at; 4]; 6], colour);
        assert!(marks.out.is_empty(), "only a motion: nothing to hold still");
        marks.busy(at, ICON, colour);
        marks.beam(at, at + point(px(0.), px(90.)), colour);
        marks.waves(at, colour);
        marks.thinks(at, colour);
        marks.talks(at, colour);
        marks.radar(at, round(12.), colour);
        assert!(out.iter().all(|mark| mark.tracks.is_empty() && mark.opacity > 0.), "still, and each seen");
        let of = |name: &str| out.iter().filter(|mark| mark.key == format!("a:{name}")).count();
        assert_eq!(["busy", "way", "drop", "still", "ping"].map(of), [1, 1, 0, 1, 0]);
    }
}
