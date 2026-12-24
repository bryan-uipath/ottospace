//! The open pull requests over a repository's own city, as the original code-city drew them: each a disc
//! over the files it changes, its light on the ground there, ringed by its state. Its files, tied to it, and
//! its name under the user's pointer alone. Still: no frame of its own.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};
use ottospace_core::atlas::Atlas;
use ottospace_core::prs::{Look, Pr};
use ottospace_core::theme;

use super::{Made, box_of, glass, shine, shown_for};
use crate::look::on_dark::rgb;
use crate::rect;

/// A pull request's disc across, in points: smaller than an agent's.
const DISC: f32 = 25.;
/// Its mark's, on its rim.
const MARK: f32 = 12.;
/// How seen one is at rest, a draft, and the others while one is pointed at.
const REST: f32 = 0.85;
const DRAFT: f32 = 0.45;
const ASIDE: f32 = 0.3;
/// The most files one is tied to while pointed at.
const TIES: usize = 40;

/// A repository's pull requests to draw, and each one's boxes in the plan they were found in.
#[derive(Default)]
pub(crate) struct Pulls {
    prs: Vec<Pr>,
    boxes: std::cell::RefCell<(usize, Rc<Vec<Vec<usize>>>)>,
}

impl Pulls {
    /// The core's `prs`, the copy kept if it is of them: their boxes are found once a plan.
    pub(super) fn of(prs: &[&Pr], kept: Option<&Rc<Pulls>>) -> Rc<Pulls> {
        match kept {
            Some(kept) if kept.prs.iter().eq(prs.iter().copied()) => kept.clone(),
            _ => Rc::new(Pulls { prs: prs.iter().map(|pr| (*pr).clone()).collect(), boxes: Default::default() }),
        }
    }

    /// The boxes of each one's files: a file not in the city stands at its nearest folder that is.
    fn boxes(&self, made: &Made) -> Rc<Vec<Vec<usize>>> {
        let plan = Arc::as_ptr(&made.plan) as *const Atlas as usize;
        let mut kept = self.boxes.borrow_mut();
        if kept.0 != plan {
            let at = |path: &str| {
                std::iter::successors(Some(path), |p| Some(p.rsplit_once('/')?.0)).find_map(|p| box_of(made, p))
            };
            let of = |pr: &Pr| {
                let mut boxes: Vec<usize> = pr.files.iter().flatten().filter_map(|file| at(&file.path)).collect();
                boxes.sort_unstable();
                boxes.dedup();
                boxes
            };
            *kept = (plan, Rc::new(self.prs.iter().map(of).collect()));
        }
        kept.1.clone()
    }
}

/// A pull request's disc as a paint drew it: its number, its box, its look, and the files tied to it.
pub(super) struct PullIcon {
    pub(super) number: u32,
    pub(super) rect: Bounds<Pixels>,
    look: Look,
    ties: usize,
    pub(super) hovered: bool,
}

impl PullIcon {
    /// For a test run's state: never its title or its files.
    pub(super) fn said(&self) -> serde_json::Value {
        serde_json::json!({ "rect": rect(self.rect), "look": self.look, "ties": self.ties, "hovered": self.hovered })
    }
}

/// The disc under `at`, the last painted first.
pub(super) fn under(pulls: &[PullIcon], at: Point<Pixels>) -> Option<usize> {
    pulls.iter().rposition(|pull| pull.rect.contains(&at))
}

/// A look's colour. Never amber: over a city that says an agent needs you.
fn hue(look: Look) -> theme::Token {
    match look {
        Look::Ready => theme::DONE,
        Look::Pending => theme::PRIMARY,
        Look::Failing => theme::ERROR,
        Look::Draft | Look::Open => theme::MUTED,
    }
}

/// Draws each of `pulls` over the picture: discs and lights, under the agents'. The one under `pointer` whole,
/// tied to its files, the rest stepping back. Returns the discs drawn, and the pointed one's name.
pub(super) fn paint(
    made: &Made,
    pulls: &Pulls,
    pointer: Option<Point<Pixels>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut gpui::App,
    shape: &dyn Fn(&str, Hsla, f32, &mut Window) -> gpui::ShapedLine,
) -> (Vec<PullIcon>, Option<String>) {
    let Some(camera) = made.scene.camera.filter(|_| !pulls.prs.is_empty()) else { return (Vec::new(), None) };
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let to_window = |p: [f32; 3]| camera.project(p).map(|(x, y)| bounds.origin + point(px(x * w), px(y * h)));
    let boxes = pulls.boxes(made);
    // A disc's width and a gap, of a ground most of the picture wide.
    let apart = (DISC * 1.6 / (0.6 * w.min(h * 1.5)).max(1.)).min(0.2);
    let side = gpui::size(px(DISC), px(DISC));
    let stood = made.scene.over_files(&boxes, apart);
    let mut shown: Vec<_> = (pulls.prs.iter().zip(boxes.iter()).zip(stood))
        .filter_map(|((pr, boxes), stood)| {
            let (foot, top) = stood?;
            let rect = Bounds::centered_at(to_window(top)?, side);
            let inside = bounds.contains(&rect.origin) && bounds.contains(&rect.bottom_right());
            inside.then_some((pr, boxes, foot, rect))
        })
        .collect();
    // The farther behind the nearer.
    shown.sort_by(|a, b| a.3.origin.y.partial_cmp(&b.3.origin.y).unwrap_or(std::cmp::Ordering::Equal));
    let over = pointer.and_then(|at| shown.iter().rposition(|(.., rect)| rect.contains(&at)));
    let mut icons = Vec::new();
    let mut name = None;
    for (n, (pr, boxes, foot, rect)) in shown.into_iter().enumerate() {
        let (look, hovered) = (pr.summary().look, over == Some(n));
        let seen = match over {
            Some(_) if hovered => 1.,
            Some(_) => ASIDE,
            None if look == Look::Draft => DRAFT,
            None => REST,
        };
        let colour = Hsla::from(rgb(hue(look)));
        let at = rect.center();
        // Its light on the ground: the wider the more it changes.
        let lines: usize = pr.files.iter().flatten().map(|file| file.additions + file.deletions).sum();
        let wide = 0.012 + 0.012 * (1. + lines as f32).log10();
        let pool = (0..24).filter_map(|k| {
            let (z, x) = (k as f32 / 24. * std::f32::consts::TAU).sin_cos();
            to_window([foot[0] + x * wide, foot[1], foot[2] + z * wide])
        });
        if let Some(ground) = to_window(foot) {
            let pool: Vec<[f32; 2]> = pool.map(|p| [p.x - ground.x, p.y - ground.y].map(f32::from)).collect();
            shine(window, at, DISC / 2., (ground, &pool), colour.opacity(seen * 0.4), 1., true);
        }
        let mut ties = 0;
        if hovered {
            let line = colour.opacity(0.55);
            let mut out = PathBuilder::stroke(px(1.));
            let mut ends: Vec<usize> = boxes.iter().filter_map(|i| shown_for(made, *i)).collect();
            ends.sort_unstable();
            ends.dedup();
            for end in ends.into_iter().filter_map(|i| to_window(made.scene.blocks[i].top())) {
                if ties < TIES && bounds.contains(&end) {
                    out.move_to(at);
                    out.line_to(end);
                    crate::dial::disc(window, end, 2.5, colour);
                    ties += 1;
                }
            }
            if ties > 0 {
                crate::dial::stroke(window, out, line);
            }
            name = Some(format!("#{} {}", pr.number, pr.title.as_deref().unwrap_or_default()));
        }
        glass(window, rect, 1.5, colour, seen);
        let letters = shape(&pr.initials(), Hsla::from(rgb(theme::TEXT)).opacity(seen), DISC * 0.4, window);
        let _ = letters.paint(point(at.x - letters.width / 2., at.y - px(7.)), px(14.), window, cx);
        // A pull request's mark on its rim: an agent's disc has letters too.
        let mark = Bounds::centered_at(rect.bottom_right() - point(px(3.), px(3.)), gpui::size(px(MARK), px(MARK)));
        let back = Hsla::from(rgb(theme::SELECTED)).opacity(seen);
        window.paint_quad(gpui::fill(mark, back).corner_radii(px(MARK / 2.)));
        let sign = Bounds::centered_at(mark.center(), gpui::size(px(MARK * 0.75), px(MARK * 0.75)));
        let _ = window.paint_svg(sign, "icons/pull-request.svg".into(), Default::default(), colour.opacity(seen), cx);
        icons.push(PullIcon { number: pr.number, rect, look, ties, hovered });
    }
    (icons, name)
}
