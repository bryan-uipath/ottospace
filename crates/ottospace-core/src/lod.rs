//! Level of detail for the code city: which boxes stand for their contents and which open to
//! show them. One ladder, any depth: a box with children (a folder's plinth today; a file's
//! building once its insides are parts) opens when its children would be large enough on
//! screen, and closes when they would not. Nothing is laid out again: a level only shows or
//! hides boxes inside an outline that was there already, and raises a closed box to stand for
//! what it hides. Design: `docs/ai/code-city/zoom-detail.md`.

use crate::atlas::Atlas;
use crate::review::Status;
use crate::scene::{Block, Kind, Scene};
use crate::space::Camera;

/// A box opens when its children's lots would be this many pixels a side on screen, and closes
/// again below `CLOSE_PX`: between the two it keeps its level (hysteresis).
pub const OPEN_PX: f32 = 3.;
pub const CLOSE_PX: f32 = 2.;
/// A box's level never changes again within this long of its last change: no flicker.
pub const HOLD_MS: u64 = 300;
/// A level change grows children out of (or sinks them into) their box over this long; at once
/// under Reduce Motion.
pub const FADE_MS: u64 = 200;
/// A changed file's own highlight shows once its footprint is this many points across on screen (its inset and glow are seen):
/// smaller, or inside a closed box, it is a dot (`Tree::change_dots`).
pub const DOT_HIDE_PT: f32 = 9.;
/// A dot fades from this size of its footprint on screen (points) to none at `DOT_HIDE_PT`: as
/// its building comes near, the building's own highlight takes over.
pub const DOT_FADE_PT: f32 = 3.;
/// A dot fainter than this is none.
const DOT_GONE: f32 = 0.1;
/// Dots closer than this many points merge into one, the strongest change's.
pub const DOT_MERGE_PT: f32 = 8.;

/// A changed file, or several merged, too small to see: where (shares of the picture), the
/// strongest change among them (`Status::strength`), how many files, and their lines changed
/// (added and removed: its size).
#[derive(Clone, Debug, PartialEq)]
pub struct Dot {
    pub at: [f32; 2],
    pub status: Status,
    pub files: usize,
    pub lines: u32,
    /// The files it stands for, strongest first: a hover names them.
    pub members: Vec<Member>,
    /// How much of it shows, 1 to 0, as its building comes near (`DOT_FADE_PT`); merged, the
    /// most of any.
    pub fade: f32,
}

/// A file a dot stands for: a changed file's block, or a removed file (`Tree::removed_path`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Member {
    File(usize),
    Removed(usize),
}

/// The ladder of a laid-out city: each box's parent (the box it stands in), and for each box
/// with children what it needs to open and to stand for them closed.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    parent: Vec<Option<usize>>,
    /// Plan units a side of its children's lots, on average; 0: no children (a leaf).
    child_side: Vec<f32>,
    centre: Vec<[f32; 2]>,
    /// Closed, how far above its own top it stands: its leaves' heights above it, mean by area.
    merged: Vec<f32>,
    /// Closed, the colour of a lit leaf in it (the first), if any.
    lit: Vec<Option<u32>>,
    /// Closed, the strongest change of the leaves in it (`with_changes`), if any.
    changed: Vec<Option<Status>>,
    /// Each changed file's lines added and removed, by block (`with_files`): its dot's size.
    lines: Vec<u32>,
    /// Each removed file's nearest folder still there, by block (none: the top, the city's
    /// middle), its lines and path (`with_files`): it has no building of its own, so its dot
    /// stands at that folder's middle.
    removed: Vec<(Vec<usize>, u32, String)>,
}

/// Each box's level: open or not, and when it last changed (ms; none: settled long ago).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub open: Vec<bool>,
    pub since: Vec<Option<u64>>,
}

/// The box round `blocks`, if any.
fn span<'a>(mut blocks: impl Iterator<Item = &'a Block>) -> Option<Block> {
    let first = *blocks.next()?;
    Some(blocks.fold(first, |a, b| Block {
        min: std::array::from_fn(|k| a.min[k].min(b.min[k])),
        max: std::array::from_fn(|k| a.max[k].max(b.max[k])),
        ..a
    }))
}

/// `points` that stand as one, the first the strongest: each joins the first group whose first is under `apart` from it,
/// else makes its own.
pub fn merge(points: &[[f32; 2]], apart: f32) -> Vec<Vec<usize>> {
    let cell = |p: [f32; 2]| ((p[0] / apart).floor() as i64, (p[1] / apart).floor() as i64);
    // Each cell's groups: one under `apart` away is in its own cell or one beside it.
    let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let (cx, cy) = cell(p);
        let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy))).find_map(|c| {
            cells.get(&c)?.iter().copied().find(|&g| {
                let q = points[groups[g][0]];
                (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) < apart * apart
            })
        });
        match near {
            Some(g) => groups[g].push(i),
            None => {
                cells.entry((cx, cy)).or_default().push(groups.len());
                groups.push(vec![i]);
            }
        }
    }
    groups
}

/// `wanted` merged: strongest first, each into the first dot under `DOT_MERGE_PT` from it, by
/// distance on screen (`size` points), else a dot of its own.
fn merge_dots(mut wanted: Vec<(Status, [f32; 2], u32, Member, f32)>, size: [f32; 2]) -> Vec<Dot> {
    wanted.sort_by_key(|(s, ..)| std::cmp::Reverse(s.strength()));
    let points: Vec<[f32; 2]> = wanted.iter().map(|(_, at, ..)| [at[0] * size[0], at[1] * size[1]]).collect();
    let dot = |group: Vec<usize>| {
        let (status, at, ..) = wanted[group[0]];
        Dot {
            at,
            status,
            files: group.len(),
            lines: group.iter().map(|i| wanted[*i].2).sum(),
            members: group.iter().map(|i| wanted[*i].3).collect(),
            fade: group.iter().map(|i| wanted[*i].4).fold(0., f32::max),
        }
    };
    merge(&points, DOT_MERGE_PT).into_iter().map(dot).collect()
}

impl Tree {
    /// The ladder of `blocks` laid out from `atlas`: a box stands in the nearest plinth whose
    /// folder holds it (a folder of one child has none: its child stands in the next one out).
    pub fn new(atlas: &Atlas, blocks: &[Block]) -> Tree {
        let id = |b: &Block| b.place.and_then(|p| atlas.places.get(p)).map(|p| p.id.as_str());
        let plates: std::collections::HashMap<&str, usize> = (blocks.iter().enumerate())
            .filter(|(_, b)| matches!(b.kind, Kind::Plate(_)))
            .filter_map(|(i, b)| Some((id(b)?, i)))
            .collect();
        let parent: Vec<Option<usize>> = (blocks.iter())
            .map(|b| {
                let mut path = id(b)?;
                while let Some((up, _)) = path.rsplit_once('/') {
                    if let Some(&p) = plates.get(up) {
                        return Some(p);
                    }
                    path = up;
                }
                None
            })
            .collect();
        let n = blocks.len();
        let area = |b: &Block| (b.max[0] - b.min[0]) * (b.max[2] - b.min[2]);
        let mut children = vec![0usize; n];
        for p in parent.iter().flatten() {
            children[*p] += 1;
        }
        let child_side = (0..n)
            .map(|i| if children[i] == 0 { 0. } else { (area(&blocks[i]) / children[i] as f32).sqrt() })
            .collect();
        let centre = blocks.iter().map(|b| [(b.min[0] + b.max[0]) / 2., (b.min[2] + b.max[2]) / 2.]).collect();
        // Each leaf counted in every box over it: its height above that box's top, by its area.
        let (mut weighed, mut weight) = (vec![0f32; n], vec![0f32; n]);
        let mut lit = vec![None; n];
        for (i, b) in blocks.iter().enumerate().filter(|(i, _)| children[*i] == 0) {
            let mut up = parent[i];
            while let Some(p) = up {
                weighed[p] += (b.max[1] - blocks[p].max[1]).max(0.) * area(b);
                weight[p] += area(b);
                if let (Kind::Lit(colour), None) = (b.kind, lit[p]) {
                    lit[p] = Some(colour);
                }
                up = parent[p];
            }
        }
        let merged = (0..n).map(|i| if weight[i] > 0. { weighed[i] / weight[i] } else { 0. }).collect();
        let changed = vec![None; n];
        Tree { parent, child_side, centre, merged, lit, changed, lines: Vec::new(), removed: Vec::new() }
    }

    /// The tree with each box that has children glowing, closed, in the strongest change under it
    /// (`review::Status::strength`), by block (`review::block_changes`); a lit leaf's colour first.
    /// Only with `change_dots` off: on, a change is a dot (`change_dots`), never a glow.
    /// `files`' sizes, by block; and their removed ones, each at its nearest folder `atlas` still
    /// has (at the top: the city's middle).
    pub fn with_files(mut self, atlas: &Atlas, blocks: &[Block], files: &[crate::review::File]) -> Tree {
        let size = |f: &crate::review::File| f.added + f.removed;
        let by_path: std::collections::HashMap<&str, u32> = files.iter().map(|f| (f.path.as_str(), size(f))).collect();
        let place = |b: &Block| atlas.places.get(b.place?);
        self.lines = (blocks.iter())
            .map(|b| place(b).filter(|p| !p.group).and_then(|p| by_path.get(p.id.trim_end_matches('/')).copied()))
            .map(Option::unwrap_or_default)
            .collect();
        let folders: std::collections::HashMap<&str, usize> = (blocks.iter().enumerate())
            .filter_map(|(i, b)| Some((place(b).filter(|p| p.group)?.id.trim_end_matches('/'), i)))
            .collect();
        // A folder of one child has no plinth: its place is what stands in it (`Tree::new`).
        let mut under: std::collections::HashMap<&str, Vec<usize>> = Default::default();
        for (i, b) in blocks.iter().enumerate() {
            let Some(mut path) = place(b).filter(|p| !p.group).map(|p| p.id.trim_end_matches('/')) else { continue };
            while let Some((up, _)) = path.rsplit_once('/') {
                path = up;
                if folders.contains_key(path) {
                    break;
                }
                under.entry(path).or_default().push(i);
            }
        }
        self.removed = (files.iter().filter(|f| f.status == Status::Removed))
            .map(|f| {
                let mut path = f.path.as_str();
                let on = std::iter::from_fn(|| {
                    path = path.rsplit_once('/')?.0;
                    Some(path)
                })
                .find_map(|p| folders.get(p).map(|i| vec![*i]).or_else(|| under.get(p).cloned()))
                .unwrap_or_default();
                (on, size(f), f.path.clone())
            })
            .collect();
        self
    }

    /// The path of the removed file a dot's `Member::Removed` names.
    pub fn removed_path(&self, k: usize) -> Option<&str> {
        self.removed.get(k).map(|(.., path)| path.as_str())
    }

    /// Where a removed file's dot stands (`Member::Removed`): its nearest folder's box (at the
    /// top, the city's).
    pub fn removed_ground(&self, scene: &Scene, k: usize) -> Option<Block> {
        let on = &self.removed.get(k)?.0;
        if on.is_empty() { span(scene.blocks.iter()) } else { span(on.iter().filter_map(|i| scene.blocks.get(*i))) }
    }

    pub fn with_changes(mut self, changes: &[Option<Status>]) -> Tree {
        let n = self.parent.len();
        let mut up: Vec<Option<Status>> = vec![None; n];
        // Children come after their parents: from the last, each hands its own up.
        for i in (0..n).rev() {
            let own = if self.child_side[i] > 0. { up[i] } else { changes.get(i).copied().flatten() };
            if let (Some(p), Some(status)) = (self.parent[i], own)
                && up[p].is_none_or(|was| was.strength() < status.strength())
            {
                up[p] = Some(status);
            }
        }
        self.changed = (0..n).map(|i| up[i].filter(|_| self.child_side[i] > 0.)).collect();
        self
    }

    /// The dots of `scene`'s changes (`Scene::changes`), the picture `size` points: one for each
    /// changed file inside a closed box, or whose footprint is under `DOT_HIDE_PT` across, at its
    /// footprint's middle on the ground; open and large enough, its own
    /// highlight shows and it has none. Dots under `DOT_MERGE_PT` apart merge, strongest first.
    /// The same file is at the same place open or closed: zooming never moves or drops one. Only
    /// those in the picture.
    pub fn change_dots(&self, scene: &Scene, size: [f32; 2]) -> Vec<Dot> {
        self.changes_at(scene, size, true)
    }

    /// Every changed file's place in the picture, as `change_dots` but large ones too: where its
    /// name's beam rises from, at any zoom.
    pub fn change_pins(&self, scene: &Scene, size: [f32; 2]) -> Vec<Dot> {
        self.changes_at(scene, size, false)
    }

    /// `change_dots` (`hide`: none once large enough) or `change_pins`.
    fn changes_at(&self, scene: &Scene, size: [f32; 2], hide: bool) -> Vec<Dot> {
        let Some(camera) = scene.camera else { return Vec::new() };
        // One matrix for every point: a change of thousands of files is projected each frame.
        let m = camera.matrix();
        let project = |p: [f32; 3]| camera.project_by(&m, p);
        let mut wanted: Vec<(Status, [f32; 2], u32, Member, f32)> = Vec::new();
        for (i, status) in scene.changes.iter().enumerate().filter_map(|(i, s)| Some((i, (*s)?))) {
            let Some(b) = scene.blocks.get(i) else { continue };
            let mut on = i;
            while !scene.is_shown(on) {
                let Some(p) = self.parent(on) else { break };
                on = p;
            }
            // At its foot, where new work is (a building grows up from its base). Open, it fades as
            // its footprint grows from `DOT_FADE_PT` across, none from `DOT_HIDE_PT`.
            let y = b.min[1];
            let corners =
                [[b.min[0], y, b.min[2]], [b.max[0], y, b.min[2]], [b.max[0], y, b.max[2]], [b.min[0], y, b.max[2]]];
            let mut fade = 1.;
            if hide
                && on == i
                && let [Some(p0), Some(p1), Some(p2), Some(p3)] = corners.map(project)
            {
                let span = |k: fn(&(f32, f32)) -> f32, s: f32| {
                    let v = [p0, p1, p2, p3].map(|p| k(&p));
                    (v.iter().copied().fold(f32::MIN, f32::max) - v.iter().copied().fold(f32::MAX, f32::min)) * s
                };
                // Its sides' mean (a thin sliver seen edge-on is not seen).
                let side = (span(|p| p.0, size[0]) * span(|p| p.1, size[1])).sqrt();
                if side >= DOT_HIDE_PT {
                    continue;
                }
                fade = ((DOT_HIDE_PT - side) / (DOT_HIDE_PT - DOT_FADE_PT)).clamp(0., 1.);
                // All but gone: none, so no unseen dot takes a hover.
                if fade < DOT_GONE {
                    continue;
                }
            }
            let middle = [(b.min[0] + b.max[0]) / 2., y, (b.min[2] + b.max[2]) / 2.];
            if let Some(at) = project(middle).filter(|(x, y)| (0. ..=1.).contains(x) && (0. ..=1.).contains(y)) {
                wanted.push((
                    status,
                    [at.0, at.1],
                    self.lines.get(i).copied().unwrap_or_default(),
                    Member::File(i),
                    fade,
                ));
            }
        }
        // A removed file: at its folder's middle on the ground, however near.
        // The city's middle on the ground: a removed file at the top has no folder.
        // Once, not per file: a change may remove thousands.
        let whole = std::cell::OnceCell::new();
        for (k, (on, lines, _)) in self.removed.iter().enumerate() {
            let lines = *lines;
            let b = if on.is_empty() {
                *whole.get_or_init(|| span(scene.blocks.iter()))
            } else {
                span(on.iter().filter_map(|i| scene.blocks.get(*i)))
            };
            let Some(b) = b else { continue };
            let middle = [(b.min[0] + b.max[0]) / 2., b.min[1], (b.min[2] + b.max[2]) / 2.];
            if let Some(at) = project(middle).filter(|(x, y)| (0. ..=1.).contains(x) && (0. ..=1.).contains(y)) {
                wanted.push((Status::Removed, [at.0, at.1], lines, Member::Removed(k), 1.));
            }
        }
        if hide {
            return merge_dots(wanted, size);
        }
        // A pin each: close files are named apart, never as one.
        (wanted.into_iter())
            .map(|(status, at, lines, member, fade)| Dot { at, status, files: 1, lines, members: vec![member], fade })
            .collect()
    }

    /// The box `i` stands in, if any.
    pub fn parent(&self, i: usize) -> Option<usize> {
        self.parent.get(i).copied().flatten()
    }

    /// How many pixels a side box `i`'s children's lots would be, `height_px` the picture's
    /// height. By the distance from the eye to the point looked at, widened by how far the box is
    /// from that point on the plan: turning the camera round that point changes no level.
    pub fn child_px(&self, i: usize, camera: &Camera, height_px: f32) -> f32 {
        let d2: f32 = (0..3).map(|k| (camera.eye[k] - camera.target[k]).powi(2)).sum();
        let c = self.centre[i];
        let r2 = (c[0] - camera.target[0]).powi(2) + (c[1] - camera.target[2]).powi(2);
        self.child_side[i] * height_px / (2. * (camera.fov / 2.).tan() * (d2 + r2).sqrt())
    }

    /// The levels for `camera` after `was` (none: the first picture, settled at once): a box
    /// opens past `OPEN_PX`, closes under `CLOSE_PX`, and changes at most once in `HOLD_MS`.
    /// Leaves have no level. Also whether a change waits on its hold (ask again later).
    pub fn select(&self, camera: &Camera, height_px: f32, now_ms: u64, was: Option<&Detail>) -> (Detail, bool) {
        let n = self.parent.len();
        let was = was.filter(|d| d.open.len() == n);
        let mut detail = was.cloned().unwrap_or_else(|| Detail { open: vec![false; n], since: vec![None; n] });
        let mut waits = false;
        for i in (0..n).filter(|i| self.child_side[*i] > 0.) {
            let px = self.child_px(i, camera, height_px);
            let Some(was) = was else {
                detail.open[i] = px >= (OPEN_PX + CLOSE_PX) / 2.;
                continue;
            };
            let want = if was.open[i] { px >= CLOSE_PX } else { px >= OPEN_PX };
            if want == was.open[i] {
                continue;
            }
            if was.since[i].is_some_and(|at| now_ms.saturating_sub(at) < HOLD_MS) {
                waits = true;
                continue;
            }
            (detail.open[i], detail.since[i]) = (want, Some(now_ms));
        }
        (detail, waits)
    }

    /// How open box `i` is at `now_ms`: 1 open, 0 closed, between while it changes over `fade_ms`.
    pub fn openness(&self, detail: &Detail, i: usize, now_ms: u64, fade_ms: u64) -> f32 {
        if self.child_side[i] == 0. {
            return 1.;
        }
        let t = match detail.since[i] {
            Some(at) if fade_ms > 0 => (now_ms.saturating_sub(at) as f32 / fade_ms as f32).min(1.),
            _ => 1.,
        };
        if detail.open[i] { t } else { 1. - t }
    }

    /// Whether any box still changes at `now_ms` (more pictures to make): from the moment it
    /// changed (openness still 0 or 1 then) until its fade is over.
    pub fn changing(&self, detail: &Detail, now_ms: u64, fade_ms: u64) -> bool {
        detail.since.iter().flatten().any(|at| now_ms.saturating_sub(*at) < fade_ms)
    }

    /// `blocks` as `detail` shows them at `now_ms`: which are drawn, and the colour a closed box
    /// glows in for a lit leaf it hides; a closed box raised to stand for what it hides, its
    /// children grown out of it as it opens. Only heights change: every box keeps its outline on
    /// the plan, and its kind.
    pub fn apply(
        &self,
        blocks: &mut [Block],
        detail: &Detail,
        now_ms: u64,
        fade_ms: u64,
    ) -> (Vec<bool>, Vec<Option<u32>>) {
        let n = blocks.len().min(self.parent.len());
        let (mut shown, mut glow) = (vec![true; n], vec![None; n]);
        let open: Vec<f32> = (0..n).map(|i| self.openness(detail, i, now_ms, fade_ms)).collect();
        let tops: Vec<f32> = blocks.iter().map(|b| b.max[1]).collect();
        // Each box's own height first: a closed one raised to stand for what it hides.
        let own: Vec<f32> = (0..n).map(|i| tops[i] + self.merged[i] * (1. - open[i])).collect();
        // Parents come before their children (the layout's order): each sees its parent done.
        for i in 0..n {
            let mut top = own[i];
            if let Some(p) = self.parent[i] {
                shown[i] = shown[p] && open[p] > 0.;
                // Grown out of the parent's closed top as it opens: inside it until then.
                let low = top.min(tops[p] + self.merged[p]);
                top = low + (top - low) * open[p];
            }
            blocks[i].max[1] = top;
            if open[i] < 1. {
                glow[i] = self.lit[i].or(self.changed[i].map(Status::colour));
            }
        }
        (shown, glow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas;
    use crate::scene;
    use crate::space::{self, View};

    fn city(files: usize) -> (Atlas, scene::Layout) {
        let files: Vec<(String, u64)> = (0..files)
            .map(|i| (format!("d{}/e{}/g{}/f{i}.rs", i % 7, i % 5, i % 3), 300 + (i as u64 * 7919) % 40_000))
            .collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let layout = scene::layout(&plan, &[], 1.6, space::LOWER);
        (plan, layout)
    }

    fn camera(layout: &scene::Layout, view: View) -> Camera {
        layout.scene(&view).camera.unwrap()
    }

    /// Every box stands inside its parent's outline, and no level moves or resizes any box on
    /// the plan: only heights change, and a hidden box is inside its open ancestor's column.
    #[test]
    fn a_level_moves_nothing_on_the_plan() {
        let (plan, layout) = city(3000);
        let tree = Tree::new(&plan, &layout.blocks);
        for (i, b) in layout.blocks.iter().enumerate() {
            if let Some(p) = tree.parent(i) {
                let q = &layout.blocks[p];
                let inside =
                    b.min[0] >= q.min[0] && b.max[0] <= q.max[0] && b.min[2] >= q.min[2] && b.max[2] <= q.max[2];
                assert!(inside, "box {i} outside its parent {p}");
            }
        }
        for zoom in [1., 0.5, 0.2, 0.08, 0.05] {
            let view = View { zoom, ..View::default() };
            let (detail, _) = tree.select(&camera(&layout, view), 200., 0, None);
            for now in [0, 50, 100, 400] {
                let mut blocks = layout.blocks.clone();
                tree.apply(&mut blocks, &detail, now, FADE_MS);
                for (a, b) in layout.blocks.iter().zip(&blocks) {
                    assert_eq!(
                        [a.min[0], a.min[2], a.max[0], a.max[2], a.min[1]],
                        [b.min[0], b.min[2], b.max[0], b.max[2], b.min[1]]
                    );
                }
            }
        }
    }

    /// Far out, most folders stand closed; near in, they open: fewer boxes drawn far away.
    #[test]
    fn far_out_folders_close_and_near_in_they_open() {
        let (plan, layout) = city(6000);
        let tree = Tree::new(&plan, &layout.blocks);
        let drawn = |zoom: f32| {
            let view = View { zoom, ..View::default() };
            let (detail, _) = tree.select(&camera(&layout, view), 200., 0, None);
            tree.apply(&mut layout.blocks.clone(), &detail, 0, 0).0.iter().filter(|s| **s).count()
        };
        let (far, near) = (drawn(1.), drawn(0.05));
        assert!(far < layout.blocks.len() && near > far, "far {far}, near {near} of {}", layout.blocks.len());
    }

    /// A full turn round the point looked at changes no level: a spin is level-neutral.
    #[test]
    fn a_turn_changes_no_level() {
        let (plan, layout) = city(4000);
        let tree = Tree::new(&plan, &layout.blocks);
        for zoom in [1., 0.3, 0.1] {
            let mut view = View { zoom, ..View::default() };
            let (mut detail, _) = tree.select(&camera(&layout, view), 200., 0, None);
            let open = detail.open.iter().filter(|o| **o).count();
            assert!(zoom < 1. || open < tree.child_side.iter().filter(|s| **s > 0.).count(), "some closed far out");
            for step in 1..=240u64 {
                view = view.orbited(1.5, 0.);
                let (next, _) = tree.select(&camera(&layout, view), 200., step * 16 + 1000, Some(&detail));
                assert_eq!(next.open, detail.open, "zoom {zoom}, step {step}");
                detail = next;
            }
        }
    }

    /// Between the two thresholds a box keeps its level: a camera that wobbles in and out flips
    /// nothing; a box changes at most once within `HOLD_MS`.
    #[test]
    fn a_wobbling_camera_flips_nothing() {
        let (plan, layout) = city(4000);
        let tree = Tree::new(&plan, &layout.blocks);
        let mut view = View::default();
        let (mut detail, _) = tree.select(&camera(&layout, view), 200., 0, None);
        let mut changes: Vec<(usize, u64)> = Vec::new();
        // In slowly to a fifth, wobbling 2% each frame, then back out.
        let steps: Vec<f32> =
            (0..400).map(|k| if k < 200 { 0.992f32.powi(k) } else { 0.992f32.powi(400 - k) }).collect();
        for (k, z) in steps.iter().enumerate() {
            let wobble = if k % 2 == 0 { 1.02 } else { 0.98 };
            view.zoom = z * wobble;
            let now = k as u64 * 16 + 1000;
            let (next, _) = tree.select(&camera(&layout, view), 200., now, Some(&detail));
            changes.extend((0..next.open.len()).filter(|i| next.open[*i] != detail.open[*i]).map(|i| (i, now)));
            detail = next;
        }
        let mut by_box: std::collections::HashMap<usize, Vec<u64>> = Default::default();
        for (i, at) in changes {
            by_box.entry(i).or_default().push(at);
        }
        for (i, at) in by_box {
            // In once and out once at most, never back within the hold.
            assert!(at.len() <= 2, "box {i} changed {} times", at.len());
            assert!(at.windows(2).all(|w| w[1] - w[0] >= HOLD_MS), "box {i}: {at:?}");
        }
    }

    /// A box opening grows its children out of its closed top: at the start they are inside it
    /// (none above it), at the end as laid out; at once with no fade (Reduce Motion).
    #[test]
    fn children_grow_out_of_their_box() {
        let (plan, layout) = city(3000);
        let tree = Tree::new(&plan, &layout.blocks);
        let far = tree.select(&camera(&layout, View::default()), 200., 0, None).0;
        let near_view = View { zoom: 0.05, ..View::default() };
        let (near, _) = tree.select(&camera(&layout, near_view), 200., 1000, Some(&far));
        let opened: Vec<usize> = (0..near.open.len()).filter(|i| near.open[*i] && !far.open[*i]).collect();
        assert!(!opened.is_empty());
        let mut start = layout.blocks.clone();
        tree.apply(&mut start, &near, 1000, FADE_MS);
        let mut end = layout.blocks.clone();
        tree.apply(&mut end, &near, 1000 + FADE_MS, FADE_MS);
        let mut calm = layout.blocks.clone();
        tree.apply(&mut calm, &near, 1000, 0);
        // Still changing at the moment it changed (openness 0 then): more pictures are asked.
        assert!(tree.changing(&near, 1000, FADE_MS) && !tree.changing(&near, 1000 + FADE_MS, FADE_MS));
        // A few ms in, nothing pops out: each child, a closed folder in it too, barely above it.
        let mut soon = layout.blocks.clone();
        tree.apply(&mut soon, &near, 1005, FADE_MS);
        let tallest = layout.blocks.iter().map(|b| b.max[1]).fold(0., f32::max);
        for &p in &opened {
            for i in (0..start.len()).filter(|i| tree.parent(*i) == Some(p)) {
                assert!(soon[i].max[1] <= start[p].max[1] + 0.03 * tallest, "child {i} popped out of {p}");
                assert!(start[i].max[1] <= start[p].max[1] + 1e-6, "child {i} above its closed box {p}");
                assert_eq!(end[i].max[1], layout.blocks[i].max[1]);
                assert_eq!(calm[i].max[1], layout.blocks[i].max[1]);
            }
        }
    }

    /// A closed box hiding a lit file is lit in its colour.
    #[test]
    fn a_closed_box_hiding_a_lit_file_is_lit() {
        let files: Vec<(String, u64)> = (0..400).map(|i| (format!("a/b{}/f{i}.rs", i % 4), 2000)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let layout = scene::layout(&plan, &[("a/b1/f5.rs", 0xff6467)], 1.6, space::LOWER);
        let tree = Tree::new(&plan, &layout.blocks);
        let closed = Detail { open: vec![false; layout.blocks.len()], since: vec![None; layout.blocks.len()] };
        let mut blocks = layout.blocks.clone();
        let (shown, glow) = tree.apply(&mut blocks, &closed, 0, 0);
        let lit = (0..blocks.len()).filter(|i| shown[*i] && glow[*i] == Some(0xff6467));
        assert!(lit.count() >= 1);
        // Still a folder: its label and hover are a folder's.
        assert!((0..blocks.len()).all(|i| blocks[i].kind == layout.blocks[i].kind));
    }

    /// A closed box glows in the strongest change under it (added over modified); a lit file's
    /// colour wins; a box with no change under it, none.
    #[test]
    fn a_closed_box_glows_in_the_strongest_change_under_it() {
        use crate::review::{Status, block_changes};
        let files: Vec<(String, u64)> = (0..400).map(|i| (format!("a/b{}/f{i}.rs", i % 4), 2000)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let layout = scene::layout(&plan, &[], 1.6, space::LOWER);
        let file = |path: &str, status| crate::review::File {
            path: path.into(),
            from: None,
            status,
            added: 1,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let changes = vec![
            file("a/b1/f5.rs", Status::Modified),
            file("a/b1/f9.rs", Status::Added),
            file("a/b2/f6.rs", Status::Modified),
        ];
        let changed = block_changes(&plan, &layout.blocks, &changes);
        assert_eq!(changed.iter().flatten().count(), 3, "one building each");
        let tree = Tree::new(&plan, &layout.blocks).with_changes(&changed);
        let closed = Detail { open: vec![false; layout.blocks.len()], since: vec![None; layout.blocks.len()] };
        let (_, glow) = tree.apply(&mut layout.blocks.clone(), &closed, 0, 0);
        let plate = |id: &str| layout.blocks.iter().position(|b| b.place.is_some_and(|p| plan.places[p].id == id));
        let glow_of = |id: &str| plate(id).and_then(|i| glow[i]);
        assert_eq!((glow_of("a/b1"), glow_of("a/b2")), (Some(Status::Added.colour()), Some(Status::Modified.colour())));
        assert_eq!((glow_of("a/b3"), glow_of("a")), (None, Some(Status::Added.colour())));
        // Open, nothing glows.
        let open = Detail { open: vec![true; layout.blocks.len()], since: vec![None; layout.blocks.len()] };
        assert!(tree.apply(&mut layout.blocks.clone(), &open, 0, 0).1.iter().all(Option::is_none));
    }

    /// A changed file inside a closed box is a dot at its own place, and so is one too small to
    /// see open; open and large enough it has none. Close dots merge, the strongest's colour; a
    /// closed box never glows for a change.
    #[test]
    fn a_changed_file_too_small_to_see_is_a_dot_at_its_own_place() {
        use crate::review::{Status, block_changes};
        let files: Vec<(String, u64)> = (0..400).map(|i| (format!("a/b{}/f{i}.rs", i % 4), 2000)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let layout = scene::layout(&plan, &[], 1.6, space::LOWER);
        let file = |path: &str, status| crate::review::File {
            path: path.into(),
            from: None,
            status,
            added: 1,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let changes = vec![
            file("a/b1/f5.rs", Status::Modified),
            file("a/b1/f9.rs", Status::Added),
            file("a/b2/f6.rs", Status::Modified),
        ];
        let tree = Tree::new(&plan, &layout.blocks);
        let n = layout.blocks.len();
        let dots = |open: bool, size: f32| {
            let mut scene = layout.scene(&View::default());
            scene.changes = block_changes(&plan, &scene.blocks, &changes);
            let detail = Detail { open: vec![open; n], since: vec![None; n] };
            let glow;
            (scene.shown, glow) = tree.apply(&mut scene.blocks, &detail, 0, 0);
            assert!(glow.iter().all(Option::is_none), "no glow for a change");
            tree.change_dots(&scene, [size, size])
        };
        // Small on screen, open or closed: a dot each, at the same places.
        let (closed, open) = (dots(false, 100.), dots(true, 100.));
        let files_of = |d: &[Dot]| d.iter().map(|d| d.files).sum::<usize>();
        assert_eq!((files_of(&closed), files_of(&open)), (3, 3));
        for (a, b) in closed.iter().zip(&open) {
            assert!((a.at[0] - b.at[0]).abs() < 0.02 && a.status == b.status, "{a:?} {b:?}");
        }
        // Large enough on screen, open: each file's own highlight, no dot; its pin stays.
        assert!(dots(true, 100_000.).is_empty());
        // Growing, it fades: whole while small, fainter as it nears, then none (never too faint to see).
        let fades: Vec<f32> = (0..80)
            .map(|k| 100. * 1.1_f32.powi(k))
            .map(|size| dots(true, size).iter().map(|d| d.fade).fold(0., f32::max))
            .collect();
        assert_eq!(fades.first(), Some(&1.));
        assert!(fades.windows(2).all(|w| w[1] <= w[0]), "{fades:?}");
        assert!(fades.iter().any(|f| (0.2..0.9).contains(f)), "{fades:?}");
        assert!(fades.iter().all(|f| *f == 0. || *f >= DOT_GONE), "{fades:?}");
        let mut scene = layout.scene(&View::default());
        scene.changes = block_changes(&plan, &scene.blocks, &changes);
        (scene.shown, _) = tree.apply(&mut scene.blocks, &Detail { open: vec![true; n], since: vec![None; n] }, 0, 0);
        assert_eq!(tree.change_pins(&scene, [100_000., 100_000.]).len(), 3);
        // Closed, each at its own footprint's middle on the ground: new work is at the base.
        let mut scene = layout.scene(&View::default());
        scene.changes = block_changes(&plan, &scene.blocks, &changes);
        (scene.shown, _) = tree.apply(&mut scene.blocks, &Detail { open: vec![false; n], since: vec![None; n] }, 0, 0);
        let camera = scene.camera.unwrap_or_else(|| unreachable!("a scene has a camera"));
        for (i, _) in scene.changes.iter().enumerate().filter(|(_, c)| c.is_some()) {
            let b = &scene.blocks[i];
            let at = camera.project([(b.min[0] + b.max[0]) / 2., b.min[1], (b.min[2] + b.max[2]) / 2.]);
            let at = at.map(|(x, y)| [x, y]);
            assert!(tree.change_dots(&scene, [1000., 1000.]).iter().any(|d| Some(d.at) == at), "file {i}");
        }
        // Tiny: all in one dot, in the strongest change's colour.
        let one = dots(false, 4.);
        assert_eq!((one.len(), one[0].files, one[0].status), (1, 3, Status::Added));
    }

    /// A removed file has no building: its dot is red, at its nearest folder still there's middle,
    /// at any zoom; one at the top at the city's middle.
    #[test]
    fn a_removed_file_is_a_dot_at_its_folder() {
        use crate::review::{File, Status};
        let mut files: Vec<(String, u64)> = (0..400).map(|i| (format!("a/b{}/f{i}.rs", i % 4), 2000)).collect();
        files.push(("solo/keep.rs".into(), 2000));
        let plan = atlas::atlas(&atlas::repo(&files));
        let layout = scene::layout(&plan, &[], 1.6, space::LOWER);
        let gone = |path: &str| File {
            path: path.into(),
            from: None,
            status: Status::Removed,
            added: 0,
            removed: 9,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let changes = [gone("a/b1/old.rs"), gone("a/b9/x/old.rs"), gone("top.rs"), gone("solo/old.rs")];
        let tree = Tree::new(&plan, &layout.blocks).with_files(&plan, &layout.blocks, &changes);
        let folder = |id: &str| {
            layout.blocks.iter().position(|b| b.place.is_some_and(|p| plan.places[p].id.trim_end_matches('/') == id))
        };
        let at: Vec<(Vec<usize>, u32)> = tree.removed.iter().map(|(on, lines, _)| (on.clone(), *lines)).collect();
        let one = |id: &str| folder(id).into_iter().collect::<Vec<_>>();
        // `solo` has one child, no plinth: its dot stands on what it holds still.
        assert_eq!(at, [(one("a/b1"), 9), (one("a"), 9), (vec![], 9), (one("solo/keep.rs"), 9)]);
        assert_eq!(tree.removed_path(1), Some("a/b9/x/old.rs"));
        let n = layout.blocks.len();
        for open in [false, true] {
            let mut scene = layout.scene(&View::default());
            (scene.shown, _) =
                tree.apply(&mut scene.blocks, &Detail { open: vec![open; n], since: vec![None; n] }, 0, 0);
            let dots = tree.change_dots(&scene, [100_000., 100_000.]);
            assert_eq!(dots.iter().filter(|d| d.status == Status::Removed).count(), 4, "open {open}");
        }
    }

    /// Dots merge by distance on screen, never by a grid's lines: 0.2 pt apart across a line
    /// merge, the stronger's colour; 11 pt apart within one cell do not.
    #[test]
    fn dots_merge_by_distance() {
        let at = |x: f32, y: f32| [x / 100., y / 100.];
        let merged = merge_dots(
            vec![
                (Status::Modified, at(8.1, 4.), 3, Member::File(1), 0.5),
                (Status::Added, at(7.9, 4.), 40, Member::File(2), 0.2),
            ],
            [100., 100.],
        );
        assert_eq!(merged.len(), 1);
        assert_eq!((merged[0].status, merged[0].files, merged[0].lines), (Status::Added, 2, 43));
        assert_eq!(merged[0].members, [Member::File(2), Member::File(1)], "strongest first");
        assert_eq!(merged[0].fade, 0.5, "the most of any");
        let apart = merge_dots(
            vec![
                (Status::Added, at(0.1, 0.1), 1, Member::File(1), 1.),
                (Status::Added, at(7.9, 7.9), 1, Member::File(2), 1.),
            ],
            [100., 100.],
        );
        assert_eq!(apart.len(), 2);
    }
}
