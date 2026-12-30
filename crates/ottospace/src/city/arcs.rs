//! Who calls a picked function and what it uses, over the city (`model::rail_uses`): beams to its file from
//! each file that calls it, and from it to those it uses. The files of one folder share a beam, from the
//! folder lit under it. They grow once, as they come: no frame at rest.

use std::time::{Duration, Instant};

use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};
use ottospace_core::model::rail_uses::Arc;
use ottospace_core::motion::Anim;
use ottospace_core::theme;

use super::{Made, block_of, building_of, fill_face, shown_for};
use crate::look::rgb;
use crate::motion::Clock;
use crate::side_rail::links::hue;

const GROW: Duration = Duration::from_millis(850);
/// The points a beam is drawn through.
const POINTS: usize = 28;
/// A folder's files each have a strand to its beam, up to this many in all.
const STRANDS: usize = 40;

/// The arcs on show, and the file they are of.
#[derive(Default)]
pub(super) struct Arcs {
    of: String,
    all: Vec<Arc>,
    grow: Option<Clock>,
    /// As last drawn: how many, for the state of a test run.
    pub(super) drawn: usize,
}

impl Arcs {
    /// These from now on: others than before grow.
    pub(super) fn set(&mut self, of: &str, all: Vec<Arc>) {
        if self.of == of && self.all == all {
            return;
        }
        let mut grow = Clock::new(Anim::RailArcs, None, GROW);
        grow.begin(Instant::now());
        (self.of, self.grow, self.drawn) = (of.to_string(), (!all.is_empty()).then_some(grow), 0);
        self.all = all;
    }
}

type Shape<'a> = &'a dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine;

/// A beam's points in the scene, from the other end to the function: up and over.
fn bow(from: [f32; 3], to: [f32; 3], lift: f32) -> Vec<[f32; 3]> {
    let at = |n: usize| {
        let t = n as f32 / (POINTS - 1) as f32;
        let mut p = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * t);
        p[1] += lift * 4. * t * (1. - t);
        p
    };
    (0..POINTS).map(at).collect()
}

fn line(window: &mut Window, points: &[Point<Pixels>], wide: f32, colour: Hsla) {
    let [first, rest @ ..] = points else { return };
    if rest.is_empty() {
        return;
    }
    let mut path = PathBuilder::stroke(px(wide));
    path.move_to(*first);
    rest.iter().for_each(|p| path.line_to(*p));
    crate::dial::stroke(window, path, colour);
}

/// A beam along `points`, brighter toward the one called: at the end, or the start (`uses`). `shown`: how far it
/// has grown, from the one that calls.
fn beam(window: &mut Window, points: &[Point<Pixels>], uses: bool, wide: f32, hue: Hsla, shown: f32) {
    let on = ((points.len() as f32 * shown).ceil() as usize).min(points.len());
    // What it uses grows out of the function, the last point.
    let points = if uses { &points[points.len() - on..] } else { &points[..on] };
    for (more, alpha) in [(12., 0.07), (6., 0.16)] {
        line(window, points, wide + more, hue.opacity(alpha));
    }
    let hot = Hsla::from(rgb(theme::TEXT));
    let steps = points.len().saturating_sub(1).max(1) as f32;
    for (n, pair) in points.windows(2).enumerate() {
        let t = n as f32 / steps;
        let bright = 0.4 + 0.6 * if uses { 1. - t } else { t };
        line(window, pair, wide, hue.opacity(0.85 * bright));
        line(window, pair, (wide * 0.4).max(0.7), hot.opacity(0.7 * bright));
    }
    // Its head, while it grows.
    if shown < 1.
        && let Some(head) = if uses { points.first() } else { points.last() }
    {
        crate::dial::disc(window, *head, 7., hue.opacity(0.3));
        crate::dial::disc(window, *head, 2.6, hot);
    }
}

/// Small arrows along a beam at rest, from the one that calls to the one called.
fn arrows(window: &mut Window, points: &[Point<Pixels>], wide: f32) {
    let hot = Hsla::from(rgb(theme::TEXT)).opacity(0.85);
    for share in [0.35, 0.68] {
        let at = ((points.len() - 1) as f32 * share) as usize;
        let Some([a, b]) = points.get(at..at + 2).and_then(|pair| <[_; 2]>::try_from(pair).ok()) else { continue };
        let along = [f32::from(b.x - a.x), f32::from(b.y - a.y)];
        let long = along[0].hypot(along[1]);
        if long < 0.5 {
            continue;
        }
        let ([x, y], size) = ([along[0] / long, along[1] / long], 3.2 + wide * 0.5);
        let back = |side: f32| a + point(px((-x - y * side) * size), px((-y + x * side) * size));
        line(window, &[back(1.), a, back(-1.)], 1.4, hot);
    }
}

/// The box that stands for the folder `arc` is of: itself, or the one inside it that its files share (a folder
/// alone in another has the other's place).
fn folder(made: &Made, arc: &Arc) -> Option<usize> {
    let first = arc.files.first()?;
    let shared = |to: &str| arc.files.iter().all(|file| file.strip_prefix(to).is_some_and(|f| f.starts_with('/')));
    let within = first.match_indices('/').map(|(at, _)| &first[..at]).filter(|to| to.len() >= arc.path.len());
    within.take_while(|to| shared(to)).find_map(|to| block_of(made, to))
}

/// Draws them, the ones with most calls on top; `small`: the city is a map, no words nor strands on it.
pub(super) fn paint(
    arcs: &mut Arcs,
    made: &Made,
    small: bool,
    bounds: Bounds<Pixels>,
    clear: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: Shape,
) {
    arcs.drawn = 0;
    let Some(camera) = made.scene.camera.filter(|_| !arcs.all.is_empty()) else { return };
    let share = arcs.grow.as_mut().and_then(|grow| grow.frame(window)).unwrap_or(1.);
    let shown = 1. - (1. - share).powi(3);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let to_window = |p: [f32; 3]| {
        let (x, y) = camera.project(p)?;
        Some(bounds.origin + point(px(x * w), px(y * h)))
    };
    let face = |i: usize| {
        let face = made.scene.outline(i)?;
        Some(face.map(|(x, y)| bounds.origin + point(px(x * w), px(y * h))))
    };
    let top = |i: usize| {
        let b = made.scene.blocks[i];
        [(b.min[0] + b.max[0]) / 2., b.max[1], (b.min[2] + b.max[2]) / 2.]
    };
    let block = |file: &str| shown_for(made, building_of(made, file)?);
    let Some(own) = block(&arcs.of) else { return };
    let to = top(own);
    let rise = made.scene.beam_height();
    let strands =
        !small && arcs.all.iter().filter(|arc| arc.folder).map(|arc| arc.files.len()).sum::<usize>() <= STRANDS;
    let mut words: Vec<(Point<Pixels>, String, Hsla)> = Vec::new();
    for arc in arcs.all.iter().rev() {
        let hue = Hsla::from(hue(arc.uses));
        let tops: Vec<[f32; 3]> =
            arc.files.iter().filter_map(|file| block(file)).filter(|i| *i != own).map(top).collect();
        if tops.is_empty() {
            continue;
        }
        for i in arc.files.iter().filter_map(|file| block(file)).filter(|i| *i != own) {
            if let Some(face) = face(i) {
                fill_face(&face, hue.opacity(0.5 * shown), window);
            }
        }
        let count = tops.len() as f32;
        let mut from = [0, 1, 2].map(|i| tops.iter().map(|top| top[i]).sum::<f32>() / count);
        if arc.folder {
            from[1] = tops.iter().map(|top| top[1]).fold(0., f32::max) + rise * 0.5;
            // Some of the way to the function: clear of its own files' roofs.
            (from[0], from[2]) = (from[0] + (to[0] - from[0]) * 0.12, from[2] + (to[2] - from[2]) * 0.12);
            if let Some(face) = folder(made, arc).and_then(face) {
                fill_face(&face, hue.opacity(0.1 * shown), window);
                let edge = [face[0], face[1], face[2], face[3], face[0]];
                for (wide, alpha) in [(9., 0.08), (4., 0.18), (1.2, 0.8)] {
                    line(window, &edge, wide, hue.opacity(alpha * shown));
                }
            }
            for top in tops.iter().filter(|_| strands) {
                let strand: Option<Vec<_>> = bow(*top, from, rise * 0.1).into_iter().map(to_window).collect();
                if let Some(strand) = strand {
                    line(window, &strand, 3.5, hue.opacity(0.14 * shown));
                    line(window, &strand, 1., hue.opacity(0.75 * shown));
                }
            }
        }
        let far = (from[0] - to[0]).hypot(from[2] - to[2]);
        // What it uses goes over who calls it.
        let lift = far * if arc.uses { 0.3 } else { 0.2 };
        let points: Option<Vec<_>> = bow(from, to, lift).into_iter().map(to_window).collect();
        let Some(points) = points else { continue };
        let wide = (1.3 + (arc.calls as f32).log2() * 0.7).min(6.) * if small { 0.6 } else { 1. };
        beam(window, &points, arc.uses, wide, hue, shown);
        if !small && share >= 1. {
            let mut points = points.clone();
            // To what it uses: away from the function.
            if arc.uses {
                points.reverse();
            }
            arrows(window, &points, wide);
        }
        arcs.drawn += 1;
        let name = arc.path.rsplit('/').next().unwrap_or(&arc.path);
        words.push((points[0], format!("{} {} {name}", arc.calls, if arc.folder { "in" } else { "·" }), hue));
    }
    if let Some(at) = to_window(to) {
        let hue = Hsla::from(rgb(theme::PRIMARY));
        if let Some(face) = face(own) {
            fill_face(&face, hue.opacity(0.75), window);
        }
        crate::dial::disc(window, at, if small { 6. } else { 11. }, hue.opacity(0.25));
        crate::dial::disc(window, at, if small { 2.6 } else { 4. }, hue);
    }
    // Each end's name and calls, the most first, where there is room: over its end, else beside it, else under it.
    let mut taken: Vec<Bounds<Pixels>> = vec![clear];
    // The function's own file, its name over it.
    taken.extend(
        to_window(to).map(|at| Bounds { origin: at - point(px(44.), px(48.)), size: gpui::size(px(88.), px(62.)) }),
    );
    for (at, says, hue) in words.into_iter().rev().filter(|_| !small && share >= 1.) {
        let text = shape(&says, hue, theme::TEXT_2XS, window);
        let size = gpui::size(text.width + px(10.), px(17.));
        let (gap, half) = (px(8.), size.height / 2.);
        let spots = [
            point(-size.width / 2., -size.height - px(6.)),
            point(-size.width - gap, -half),
            point(gap, -half),
            point(-size.width / 2., gap),
        ];
        let free = |label: &Bounds<Pixels>| {
            let inside = bounds.contains(&label.origin) && bounds.contains(&label.bottom_right());
            inside && !taken.iter().any(|other| other.intersects(label))
        };
        let Some(label) = spots.into_iter().map(|by| Bounds { origin: at + by, size }).find(free) else { continue };
        window.paint_quad(gpui::fill(label, Hsla::from(rgb(theme::BACKGROUND)).opacity(0.85)).corner_radii(px(5.)));
        let _ = text.paint(label.origin + point(px(5.), px(1.)), px(15.), window, cx);
        taken.push(label);
    }
}
