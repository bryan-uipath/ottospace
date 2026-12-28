//! The code city in 3D: an atlas's plan as boxes on a ground (districts as stepped plinths,
//! files as buildings), and a perspective camera that frames all of it in a picture of a given
//! shape. The shell renders it; the core decides what stands where, how tall, and where the
//! camera is. Design: `docs/ai/code-city/plan.md`, "Drawing".

use std::sync::Arc;

use crate::atlas::Atlas;
use crate::review::Status;
use crate::transcript::Work;

/// The plan is this much wider than deep, as the atlas cuts it.
const WIDE: f32 = 1.6;
/// A tower of lines in the owner's city at its tallest, in plan units (the plan is `WIDE` by
/// 1): the unit of a building's height.
const TALLEST: f32 = 0.12;
/// The owner's strata (in `TALLEST`s): the most levels a file stacks, each one commit; a level's
/// height, and its slab's (the rest a gap, so the strata read apart); the stub a file stands on.
pub(crate) const LEVELS: u32 = 120;
const LEVEL: f32 = 1.6 / 60.;
const SLAB: f32 = 1.15 / 60.;
const STUB: f32 = 0.4 / 60.;
/// The rise from a district to the one inside it, by depth, then `LIFT_MIN`: the owner's city's
/// terraces (`TIER_LIFT`, in its units where a tower is at most 60), in ours.
const LIFTS: [f32; 5] = [13., 8., 4.6, 2.6, 1.7];
const LIFT_MIN: f32 = 1.1;
/// Plan units per unit of the owner's city: its tallest tower (60) is our `TALLEST`, at three
/// quarters for terraces, so a backdrop's districts step without towering.
const UNIT: f32 = TALLEST / 60. * 0.75;
/// A district is a plinth this many times its terrace's lift (up to half as much again in a city
/// of few tall towers), so a folder reads as a block standing on its parent.
const PLINTH: f32 = 3.;
/// The gap round a district and round a building, at most, in plan units.
const STREET: f32 = 0.0035;
/// A folder whose lot's shorter side is under this (plan units, far below a pixel) is no
/// district: its insets would run a deep chain of folders down to nothing.
const LEAST_DISTRICT: f32 = 1e-3;
/// Districts are this many streets apart, so a folder reads as a block of its own.
const DISTRICT_STREET: f32 = 1.5;
/// The ground a district keeps free inside its own edge, a share of its shorter side at most
/// (and at most a street): a district inside it never reaches it.
const KERB: f32 = 0.125;
/// A building's footprint is its lot less this share on each side (at most `STREET`).
const SETBACK: f32 = 0.12;
/// In a city of few files (large lots), the tallest building is at least this many typical lot
/// sides tall, and a street at least this share of one: towers on streets, not slabs.
const TOWER: f32 = 2.5;
const LOT_STREET: f32 = 0.12;
/// A lit building's top stands at least this far above the highest terrace, so no terrace in
/// front of it hides it.
const LIT_ABOVE: f32 = 0.02;
/// The camera looks down this much (degrees) and from this side of the plan (degrees from its
/// front, toward its left), with this vertical field of view.
const PITCH: f32 = 38.;
const YAW: f32 = 34.;
const FOV: f32 = 30.;
/// Room kept round the city in the picture, a share of each side.
const MARGIN: f32 = 0.04;
/// The camera's shift stops here, up or down: the point looked at stays in the picture.
const SHIFT_MOST: f32 = 0.5 - MARGIN;
/// The fitted city's middle sits this far below the picture's (a share of its height: 0.66 of the
/// way down), so the room over it holds the sky, beams, names and agents' icons.
pub const LOWER: f32 = 0.16;
/// Over the new-task box's room, the city sits lower in what is left (0.72 of the way down): its
/// front's names hang into that room, not off the picture.
pub const FOOT_LOWER: f32 = 0.22;
/// A beam rises above a box's top as high as the city's highest top stands, and at least this
/// (plan units: the plan is 1 deep): in a city of few files towers are tall, and so are beams.
const BEAM: f32 = 0.2;
/// And on screen at least this share of the picture's height, where the picture's top allows.
const BEAM_SHARE: f32 = 0.22;
const AGENT_SHARE: f32 = 0.06;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The ground under everything.
    Ground,
    /// A district: a folder, its tier (1 for the outermost). A folder with one child is no
    /// district of its own: its child stands where it would, at its tier.
    Plate(usize),
    Building,
    /// A building an agent is at, in its task's colour.
    Lit(u32),
}

/// A box standing on the ground plane: x across the plan, z into it, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub kind: Kind,
    /// The atlas place it stands for (an index into `Atlas::places`); none for the ground.
    pub place: Option<usize>,
    /// The top-level district it is (or stands in), counted from 0; none outside every district.
    pub district: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical, in radians.
    pub fov: f32,
    /// The picture's width over its height.
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
    /// How far below the picture's middle the target is drawn, a share of its height (a lens
    /// shift: the view's perspective is kept).
    pub shift: f32,
}

/// Where an agent's icon floats: over box `over` (its cone falls on that box's top) or, with
/// none, at the city's edge; at `at` in the world; `fan`: its place among the icons there
/// (`k` of `n`), spread side by side as drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub over: Option<usize>,
    pub at: [f32; 3],
    pub fan: (usize, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub blocks: Vec<Block>,
    pub camera: Option<Camera>,
    /// The fitted view's distance and target, for the camera of any other view (`Fit::camera`).
    pub fit: Option<Fit>,
    /// Each block's top and edge colours by its folder (`city_colours::tints`); none: its kind's.
    pub tints: Vec<Option<(u32, u32)>>,
    /// Each block's roof cap by its file's kind (`city_kinds::caps`). Empty: none.
    pub caps: Vec<Option<crate::city_kinds::FileKind>>,
    /// Which blocks are drawn (`lod::Tree::apply`): a box inside a closed one is not. Empty: all.
    pub shown: Vec<bool>,
    /// The colour a closed box glows in for a lit file it hides (`lod::Tree::apply`). Empty: none.
    pub glow: Vec<Option<u32>>,
    /// Each block's change from its checkout's base (`review::block_changes`): the changes layer
    /// lights these and dims the rest to glass. Empty: no layer.
    pub changes: Vec<Option<crate::review::Status>>,
    /// The strata a building is drawn as, in place of its box (`Layer`), by block. Shared with
    /// its layout: a camera move copies none.
    pub layers: Arc<[Layer]>,
    /// The blocks agents are over and their colours: each drawn tinted, its roof
    /// glowing (the shell's `city_gpu::perch`). Empty: none.
    pub perched: Vec<(usize, u32)>,
    /// Minimum room for the badge and its sub-agent row, as a share of the picture.
    pub agent_room: f32,
    /// The blocks whose files agents work on, each once with its agent's colour: rows of code on
    /// their roofs (`roof_rows`).
    pub worked: Vec<Worked>,
    /// The least a worked roof's page is on screen, along each side, as a share of the picture's height.
    pub rows_room: f32,
    /// The roof whose file's own lines are drawn (`Open`).
    pub open: Option<Open>,
    /// The commits behind the city, and where they stand.
    pub ranges: Option<(Arc<crate::ranges::Ranges>, crate::ranges::Ring)>,
}

/// A roof near enough to read: its block, its file's lines, and the picture's height in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub block: usize,
    pub lines: Arc<[Bar]>,
    pub height: f32,
}

/// A run of a line of code on a roof's page: where it is across the page and down it (0 to 1), and
/// its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub across: [f32; 2],
    pub down: [f32; 2],
    pub colour: u32,
}

/// A roof's shorter side on screen, in points: its file's lines start to show, and show whole.
pub const FAINT: f32 = 90.;
pub const FULL: f32 = 140.;

/// A row on a worked roof: its ends and near and far edges on the ground plan, and what it stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub of: RowOf,
}

/// What a row stands for: lines added or removed; none, code.
pub type RowOf = Option<Status>;
/// A block worked on, its agent's colour and what its rows stand for.
pub type Worked = (usize, u32, [RowOf; ROWS]);

/// Rows on a roof, and each one's indent and length as shares of the roof (made up: a page of code).
pub const ROWS: usize = 6;
const PAGE: [(f32, f32); ROWS] = [(0., 0.7), (0.12, 0.8), (0.12, 0.55), (0.24, 0.6), (0.12, 0.7), (0., 0.4)];

/// A page's side seen on edge is grown as if no shorter on screen than the other over this.
const TURNED: f32 = 2.5;

/// What each row stands for: a read, code alone; an edit, red then green rows, more for a larger
/// one, shared as its lines are, each colour it has at least once, and a row of code left either side.
pub fn row_kinds(work: Work) -> [RowOf; ROWS] {
    let mut rows = [None; ROWS];
    let Work::Edit { added, removed } = work else { return rows };
    let total = added + removed;
    if total == 0 {
        return rows;
    }
    let both = usize::from(added > 0) + usize::from(removed > 0);
    let n = (total.ilog2() as usize + 1).clamp(both, ROWS - 2);
    let red = (n * removed + total / 2) / total;
    let red = red.clamp(usize::from(removed > 0), n - usize::from(added > 0));
    rows[1..1 + red].fill(Some(Status::Removed));
    rows[1 + red..1 + n].fill(Some(Status::Added));
    rows
}

/// A slice of building `block`'s box, drawn in place of it: from `y[0]` up to `y[1]` (no higher
/// than the box, which a lit building's sight line may have cut), in `colour`, or with none in the
/// box's own (its stub, in its folder's colour).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub block: usize,
    pub y: [f32; 2],
    pub colour: Option<u32>,
}

/// Where the user has turned, moved and zoomed the camera, from the fitted view: degrees round
/// the plan from its front (yaw) and down from level (pitch), the distance as a share of the
/// fitted one, the point looked at, moved over the plan from the city's middle (plan units), and
/// the picture slid up by `lift`, a share of its height (a vertical pan: the perspective kept).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub lift: f32,
    /// The plane a close camera turns and zooms about.
    pub elevation: f32,
}

/// Pitch is kept between these (degrees): never under the ground, never straight down.
pub const PITCH_RANGE: (f32, f32) = (12., 80.);
/// Zoom is kept between these: near enough that a building of a small city fills the tab, and
/// the fitted view (the whole city with its margin).
pub const ZOOM_RANGE: (f32, f32) = (0.05, 1.);
/// From this zoom out the whole city is in view: it turns about its own middle, wherever it was
/// panned. Nearer, about the point looked at (e.g. a folder gone to: a large one frames at 0.9).
const WHOLE: f32 = 0.95;
/// Lift is kept up to this: the point looked at stays in the picture.
pub const LIFT_MAX: f32 = 0.5;
/// And down no further than the camera's shift goes (`Fit::camera`): past it a drag down moved
/// nothing, and a drag back nothing until it came back (e.g. -0.5 with the shift stopped at -0.3).
/// A pan stops at its place's own limit (`View::held`).
pub const LIFT_LOWEST: f32 = LOWER - SHIFT_MOST;

impl Default for View {
    fn default() -> Self {
        View { yaw: YAW, pitch: PITCH, zoom: 1., pan: [0., 0.], elevation: 0., lift: 0. }
    }
}

impl View {
    /// Whether the whole city is in view.
    pub fn is_whole(&self) -> bool {
        self.zoom >= WHOLE
    }

    /// Inside its clamps: yaw from 0 to 360, pitch and zoom in their ranges, the point looked
    /// at over the plan (the whole city in view: as far as the plan's corner, any way round, so a
    /// turn keeps its pan). Not finite: the fitted view's.
    pub fn clamped(self) -> View {
        let fitted = View::default();
        let or = |v: f32, d: f32| if v.is_finite() { v } else { d };
        let zoom = or(self.zoom, 1.).clamp(self.nearest(), ZOOM_RANGE.1);
        let [x, z] = self.pan.map(|v| or(v, 0.));
        let pan = if zoom >= WHOLE {
            let (far, most) = (x.hypot(z), (WIDE / 2.).hypot(0.5));
            // A hair of slack: clamped again, it stays the same.
            let k = if far > most * 1.0001 { most / far } else { 1. };
            [x * k, z * k]
        } else {
            [x.clamp(-WIDE / 2., WIDE / 2.), z.clamp(-0.5, 0.5)]
        };
        View {
            yaw: or(self.yaw, fitted.yaw).rem_euclid(360.),
            pitch: or(self.pitch, fitted.pitch).clamp(PITCH_RANGE.0, PITCH_RANGE.1),
            zoom,
            pan,
            elevation: or(self.elevation, 0.).clamp(0., 8.),
            lift: or(self.lift, 0.).clamp(LIFT_LOWEST, LIFT_MAX),
        }
    }

    fn nearest(&self) -> f32 {
        if self.elevation > 0. { 0.002 } else { ZOOM_RANGE.0 }
    }

    /// A continuous flight with a constant ratio of scales and the shorter turn.
    pub fn towards(self, to: View, t: f32) -> View {
        if t <= 0. {
            return self;
        }
        if t >= 1. {
            return to;
        }
        let k = t * t * (3. - 2. * t);
        let turn = (to.yaw - self.yaw + 540.).rem_euclid(360.) - 180.;
        let lerp = |a: f32, b: f32| a + (b - a) * k;
        let zoom = self.zoom * (to.zoom / self.zoom).powf(k);
        // Cover more ground when far away. This keeps the target from sliding at arrival.
        let f = if (to.zoom - self.zoom).abs() < 0.0001 { k } else { (zoom - self.zoom) / (to.zoom - self.zoom) };
        View {
            yaw: self.yaw + turn * k,
            pitch: lerp(self.pitch, to.pitch),
            zoom,
            pan: std::array::from_fn(|i| self.pan[i] + (to.pan[i] - self.pan[i]) * f),
            lift: lerp(self.lift, to.lift),
            elevation: self.elevation + (to.elevation - self.elevation) * f,
        }
        .clamped()
    }

    /// Turned by `yaw` and tilted by `pitch` degrees: round the point looked at or, with the whole
    /// city in view (`WHOLE`), round its middle.
    pub fn orbited(self, yaw: f32, pitch: f32) -> View {
        // The pan turned with the camera: the city's middle keeps its place in the picture.
        let pan = if self.zoom >= WHOLE {
            let ([x, z], (sin, cos)) = (self.pan, yaw.to_radians().sin_cos());
            [x * cos + z * sin, z * cos - x * sin]
        } else {
            self.pan
        };
        View { yaw: self.yaw + yaw, pitch: self.pitch + pitch, pan, ..self }.clamped()
    }

    /// The point looked at moved by `dx`, `dz` over the plan, and the picture slid up by `up`.
    pub fn panned(self, dx: f32, dz: f32, up: f32) -> View {
        View { pan: [self.pan[0] + dx, self.pan[1] + dz], lift: self.lift + up, ..self }.clamped()
    }

    /// Its lift held to what moves the picture of a place framed at `lower` (`Fit::camera`), e.g. in
    /// a tall pane it stops at -0.18: past that a drag back moved nothing at first.
    pub fn held(self, lower: f32) -> View {
        // Not `clamp`, which panics on a NaN bound.
        View { lift: self.lift.max(lower - SHIFT_MOST).min(lower + SHIFT_MOST), ..self }.clamped()
    }

    /// Nearer by `factor` (under 1: in), keeping `about` (a point of a roof, a wall or the ground, across
    /// the plan from the city's middle) where it is in the picture: the point looked at moves toward it
    /// as much, up too (kept on the ground, it flew into a tall building's wall). Farther:
    /// the point looked at goes back to the city's middle, there once all of it is in view (kept
    /// about `about`, in at one point and out at another left the city off its middle).
    pub fn zoomed(self, factor: f32, about: [f32; 3]) -> View {
        let zoom = (self.zoom * factor).clamp(self.nearest(), ZOOM_RANGE.1);
        if factor > 1. {
            let left = if self.zoom < 1. { (1. - zoom) / (1. - self.zoom) } else { 0. };
            return View { zoom, pan: self.pan.map(|p| p * left), elevation: self.elevation * left, ..self }.clamped();
        }
        let f = zoom / self.zoom;
        let to = |about: f32, was: f32| about + (was - about) * f;
        let (pan, elevation) = ([to(about[0], self.pan[0]), to(about[2], self.pan[1])], to(about[1], self.elevation));
        View { zoom, pan, elevation, ..self }.clamped()
    }

    /// Inside its clamps and finite: for the model's check.
    pub fn sound(&self) -> bool {
        let all = [self.yaw, self.pitch, self.zoom, self.pan[0], self.pan[1], self.lift, self.elevation];
        all.iter().all(|v| v.is_finite()) && *self == self.clamped()
    }
}

/// The fitted view of a scene: its distance, the point it looks at (the city's middle) and how
/// far below the picture's middle that point is drawn (`LOWER`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub distance: f32,
    pub target: [f32; 3],
    pub lower: f32,
}

impl Fit {
    /// The camera of `view` for a picture `aspect` wide to 1 tall.
    pub fn camera(&self, view: &View, aspect: f32) -> Camera {
        let (pitch, yaw) = (view.pitch.to_radians(), view.yaw.to_radians());
        // From the camera to the target: down by the pitch, into the plan turned by the yaw.
        let back = [-yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()];
        let target = [self.target[0] + view.pan[0], view.elevation, self.target[2] + view.pan[1]];
        let distance = self.distance * view.zoom;
        let eye = std::array::from_fn(|i| target[i] + back[i] * distance);
        // The point looked at stays in the picture whatever `lower` is (`developer.city_frame`).
        let shift = (self.lower - view.lift).clamp(-SHIFT_MOST, SHIFT_MOST);
        let (near, far) = (distance / 50., distance + 4.);
        Camera { eye, target, fov: FOV.to_radians(), aspect, near, far, shift }
    }
}

/// A file's height, 0 to 1, from the commits that touched it: a share of `LEVELS`, the most the
/// owner's city stacks (its strata: one level a commit, `MAX_LEVELS`).
pub(crate) fn height(commits: u32) -> f32 {
    commits.min(LEVELS) as f32 / LEVELS as f32
}

/// How tall a place of `height` (0 to 1) stands, in `tallest`s: as the owner's city's strata,
/// its stub (0.4 of its units, where a tower of lines is at most 60) and a level (1.6) for each
/// of `LEVELS`.
fn rise(height: Option<f32>) -> f32 {
    STUB + height.unwrap_or(0.).clamp(0., 1.) * LEVELS as f32 * LEVEL
}

/// The top of a district at `depth` (0: the ground), each lift `lift` times the terraces'.
fn terrace(depth: usize, lift: f32) -> f32 {
    (0..depth).map(|at| LIFTS.get(at).copied().unwrap_or(LIFT_MIN) * UNIT * lift).sum()
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn unit(a: [f32; 3]) -> [f32; 3] {
    let length = dot(a, a).sqrt();
    [a[0] / length, a[1] / length, a[2] / length]
}

impl Block {
    /// The middle of its top: what of a lit building must be seen, where a beacon stands.
    pub fn top(&self) -> [f32; 3] {
        [(self.min[0] + self.max[0]) / 2., self.max[1], (self.min[2] + self.max[2]) / 2.]
    }

    fn corners(&self) -> impl Iterator<Item = [f32; 3]> + '_ {
        (0..8).map(|i| {
            let pick = |axis: usize| if i >> axis & 1 == 0 { self.min[axis] } else { self.max[axis] };
            [pick(0), pick(1), pick(2)]
        })
    }

    /// Where the segment from `a` to `b` is inside this box, as shares of it (slab method).
    pub(crate) fn crossed(&self, a: [f32; 3], b: [f32; 3]) -> Option<(f32, f32)> {
        let (mut t0, mut t1) = (0f32, 1f32);
        for axis in 0..3 {
            let d = b[axis] - a[axis];
            if d.abs() < 1e-9 {
                if a[axis] < self.min[axis] || a[axis] > self.max[axis] {
                    return None;
                }
                continue;
            }
            let (s, e) = ((self.min[axis] - a[axis]) / d, (self.max[axis] - a[axis]) / d);
            (t0, t1) = (t0.max(s.min(e)), t1.min(s.max(e)));
        }
        (t0 < t1).then_some((t0, t1))
    }
}

impl Camera {
    /// The camera's axes: right, up, forward.
    fn axes(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let forward = unit(sub(self.target, self.eye));
        let right = unit(cross(forward, [0., 1., 0.]));
        (right, cross(right, forward), forward)
    }

    /// World to clip space, column-major, for the renderer: x and y from -1 to 1 across the
    /// picture, depth from 0 (near) to 1 (far).
    pub fn matrix(&self) -> [[f32; 4]; 4] {
        let (r, u, f) = self.axes();
        let e = self.eye;
        let sy = 1. / (self.fov / 2.).tan();
        let sx = sy / self.aspect;
        let (a, b) = (self.far / (self.far - self.near), -self.near * self.far / (self.far - self.near));
        // Rows of projection × view, written out.
        let row = |s: f32, axis: [f32; 3]| [s * axis[0], s * axis[1], s * axis[2], -s * dot(axis, e)];
        let x = row(sx, r);
        let z = [a * f[0], a * f[1], a * f[2], -a * dot(f, e) + b];
        let w = [f[0], f[1], f[2], -dot(f, e)];
        // The lens shifted: the target `shift` of the height below the middle.
        let y: [f32; 4] = std::array::from_fn(|i| row(sy, u)[i] - 2. * self.shift * w[i]);
        let rows = [x, y, z, w];
        std::array::from_fn(|col| std::array::from_fn(|row| rows[row][col]))
    }

    /// Where a point is in the picture, as shares of it (0,0 top left; 1,1 bottom right).
    /// `None` behind the camera.
    pub fn project(&self, p: [f32; 3]) -> Option<(f32, f32)> {
        self.project_by(&self.matrix(), p)
    }

    /// `project`, by the camera's matrix made once.
    pub(crate) fn project_by(&self, m: &[[f32; 4]; 4], p: [f32; 3]) -> Option<(f32, f32)> {
        let clip = |row: usize| m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row];
        let w = clip(3);
        (w > self.near * 0.5).then(|| ((clip(0) / w + 1.) / 2., (1. - clip(1) / w) / 2.))
    }

    /// Where a box is in the picture: the bounds of its corners, as shares (x, y, w, h).
    pub fn bounds(&self, block: &Block) -> Option<[f32; 4]> {
        self.bounds_of(&self.matrix(), block.corners())
    }

    /// The bounds of `corners` in the picture, by the camera's matrix made once; none if one is
    /// behind the camera.
    pub(crate) fn bounds_of(&self, m: &[[f32; 4]; 4], corners: impl IntoIterator<Item = [f32; 3]>) -> Option<[f32; 4]> {
        let points: Option<Vec<(f32, f32)>> = corners.into_iter().map(|p| self.project_by(m, p)).collect();
        let points = points?;
        let (x0, y0) = points.iter().fold((f32::MAX, f32::MAX), |(x, y), p| (x.min(p.0), y.min(p.1)));
        let (x1, y1) = points.iter().fold((f32::MIN, f32::MIN), |(x, y), p| (x.max(p.0), y.max(p.1)));
        Some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// The fitted view of `blocks` in a picture `aspect` wide to 1 tall: looking down `PITCH` from
/// `YAW` off the plan's front, as near as leaves `MARGIN` round every box, and `room` (shares of
/// the height) clear over the top and bottom: a tall tab's hints, the new-task box.
fn frame(blocks: &[Block], aspect: f32, lower: f32, [head, foot]: [f32; 2]) -> Option<Fit> {
    let lo = blocks.iter().fold([f32::MAX; 3], |lo, b| std::array::from_fn(|i| lo[i].min(b.min[i])));
    let hi = blocks.iter().fold([f32::MIN; 3], |hi, b| std::array::from_fn(|i| hi[i].max(b.max[i])));
    if blocks.is_empty() || aspect.is_nan() || aspect <= 0. {
        return None;
    }
    let all = Block { min: lo, max: hi, kind: Kind::Ground, place: None, district: None };
    let target = [(lo[0] + hi[0]) / 2., 0., (lo[2] + hi[2]) / 2.];
    let at = |distance: f32| Fit { distance, target, lower }.camera(&View::default(), aspect);
    let fits = |camera: &Camera| {
        all.corners().all(|p| {
            camera.project(p).is_some_and(|(x, y)| {
                (MARGIN..=1. - MARGIN).contains(&x) && (MARGIN + head..=1. - MARGIN - foot).contains(&y)
            })
        })
    };
    // Nearer frames tighter: the nearest distance that still fits.
    // Far enough for any shape: a very narrow picture needs the camera far back.
    let (mut near, mut far) = (0.01f32, 100f32);
    while !fits(&at(far)) {
        if far > 1e6 {
            return None;
        }
        (near, far) = (far, far * 4.);
    }
    for _ in 0..40 {
        let mid = (near + far) / 2.;
        if fits(&at(mid)) { far = mid } else { near = mid }
    }
    Some(Fit { distance: far, target, lower })
}

/// `fit` at the least distance from which every corner of `blocks` is inside its margins, at each of
/// 24 turns all round. A corner's place in the picture is over its depth, so each asks one distance.
fn closest(blocks: &[Block], fit: Fit, aspect: f32, [head, foot]: [f32; 2]) -> Option<Fit> {
    let tall = 1. / (FOV.to_radians() / 2.).tan();
    let mut distance = 0f32;
    for turn in 0..24 {
        let camera = fit.camera(&View { yaw: YAW + turn as f32 * 15., ..View::default() }, aspect);
        let (right, up, forward) = camera.axes();
        // How far from the middle a corner may be, as shares of half the picture: down, up.
        let end = |y: f32| 1. - 2. * y + 2. * camera.shift;
        let (down, above) = (end(1. - MARGIN - foot), end(MARGIN + head));
        if down >= 0. || above <= 0. {
            return None;
        }
        for p in blocks.iter().flat_map(Block::corners) {
            let p = sub(p, fit.target);
            let (x, y) = (tall / aspect * dot(p, right).abs() / (1. - 2. * MARGIN), tall * dot(p, up));
            let depth = x.max(y / if y > 0. { above } else { down });
            distance = distance.max(depth - dot(p, forward));
        }
    }
    (distance > 0.).then_some(Fit { distance, ..fit })
}

/// How far below the picture's middle the city's is (`lower`), its middle `middle` of the way
/// down the room between `head` and `foot` (shares of the height kept clear), and that room. Both
/// together keep at most 0.8, the head first: the city always has somewhere to stand.
pub fn framed(middle: f32, head: f32, foot: f32) -> (f32, [f32; 2]) {
    let head = head.clamp(0., 0.8);
    let foot = foot.clamp(0., 0.8 - head);
    (head + middle * (1. - head - foot) - 0.5, [head, foot])
}

/// An area of the ground: x from `x0` to `x1`, z from `z0` to `z1`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x0: f32,
    z0: f32,
    x1: f32,
    z1: f32,
}

impl Area {
    fn shrunk(self, by: f32) -> Area {
        Area { x0: self.x0 + by, z0: self.z0 + by, x1: self.x1 - by, z1: self.z1 - by }
    }

    fn short(self) -> f32 {
        (self.x1 - self.x0).min(self.z1 - self.z0)
    }

    /// `a`, a part of `self`, as the same part of `to`.
    fn map(self, a: Area, to: Area) -> Area {
        let x = |v: f32| to.x0 + (v - self.x0) / (self.x1 - self.x0) * (to.x1 - to.x0);
        let z = |v: f32| to.z0 + (v - self.z0) / (self.z1 - self.z0) * (to.z1 - to.z0);
        Area { x0: x(a.x0), z0: z(a.z0), x1: x(a.x1), z1: z(a.z1) }
    }
}

/// What a group of the plan leaves for what stands in it: its lot on the plan (`from`), drawn
/// in `to` (its district less a kerb), on which tier.
#[derive(Clone, Copy)]
struct Room {
    depth: usize,
    from: Area,
    to: Area,
    tier: usize,
    district: Option<usize>,
}

/// The city of `atlas` for a picture `aspect` wide to 1 tall, seen from `view`. `lit`: places
/// (by id) an agent is at, each with its task's colour.
///
/// Districts: a folder of more than one child is a plate on its parent's, a tier higher, a
/// street in from its lot (siblings never touch). What stands in it is drawn a kerb in from its
/// edge, the plan's shares kept (scaled, never cut). A
/// building stands on its district, set back in its lot. A lit building stands above every
/// terrace, and from the fitted view any building between the camera and a lit one's top is cut
/// down to below the sight line: a lit building is never hidden. A view the user moved cuts
/// nothing: they look where they choose, and nothing changes height as they turn.
pub fn scene(atlas: &Atlas, lit: &[(&str, u32)], aspect: f32, view: &View) -> Scene {
    scene_lowered(atlas, lit, aspect, view, LOWER)
}

/// `scene`, its fitted middle `lower` of the picture's height below the picture's middle.
pub fn scene_lowered(atlas: &Atlas, lit: &[(&str, u32)], aspect: f32, view: &View, lower: f32) -> Scene {
    layout(atlas, lit, aspect, lower).scene(view)
}

/// A city laid out, before any camera: its boxes (none cut down), its fitted framing, and how
/// low a lit building may be cut. A camera move needs none of it again: `Layout::scene`.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub blocks: Vec<Block>,
    pub layers: Arc<[Layer]>,
    fit: Option<Fit>,
    aspect: f32,
    room: [f32; 2],
    lit_floor: f32,
}

impl Layout {
    /// The same city as near as all of it stays in the picture whichever way it turns: by its own boxes,
    /// where the fitted view keeps the corners of the box round them all, mostly empty.
    pub fn close(self) -> Layout {
        let fit = self.fit.and_then(|fit| closest(&self.blocks, fit, self.aspect, self.room)).or(self.fit);
        Layout { fit, ..self }
    }

    /// The city seen from `view`: its boxes as laid out, cut down only for the fitted view, lifted
    /// or not (a moved one cuts nothing: `clear_sight`). Nothing is laid out again.
    pub fn scene(&self, view: &View) -> Scene {
        self.scene_fitted(view, self.fit)
    }

    /// `scene` at share `t` (0 to 1) of its rise: its camera eased from its ground's fit alone,
    /// the grid shown while its folder was read (an empty plan's), to its own. The grid it grows
    /// from moves back as its towers rise, never in a jump.
    pub fn rising(&self, view: &View, t: f32) -> Scene {
        let ground = self.fit.and_then(|fit| frame(&self.blocks[..1], self.aspect, fit.lower, self.room));
        // As fast as the first buildings grow (`risen`): the camera is back before a tower is up.
        let eased = self.fit.zip(ground).map(|(fit, ground)| {
            let t = risen(t, 0.);
            Fit { distance: ground.distance + (fit.distance - ground.distance) * t, ..fit }
        });
        self.scene_fitted(view, eased.or(self.fit))
    }

    fn scene_fitted(&self, view: &View, fit: Option<Fit>) -> Scene {
        let mut blocks = self.blocks.clone();
        let layers = self.layers.clone();
        let Some(fit) = fit else {
            return Scene {
                blocks,
                camera: None,
                fit: None,
                tints: Vec::new(),
                caps: Vec::new(),
                shown: Vec::new(),
                glow: Vec::new(),
                changes: Vec::new(),
                layers,
                perched: Vec::new(),
                agent_room: 0.,
                worked: Vec::new(),
                rows_room: 0.,
                open: None,
                ranges: None,
            };
        };
        let camera = fit.camera(view, self.aspect);
        // A lift moves no eye: the same lines of sight.
        if (View { lift: 0., ..*view }) == View::default() {
            clear_sight(&mut blocks, camera.eye, self.lit_floor);
        }
        Scene {
            blocks,
            camera: Some(camera),
            fit: Some(fit),
            tints: Vec::new(),
            caps: Vec::new(),
            shown: Vec::new(),
            glow: Vec::new(),
            changes: Vec::new(),
            layers,
            perched: Vec::new(),
            agent_room: 0.,
            worked: Vec::new(),
            rows_room: 0.,
            open: None,
            ranges: None,
        }
    }
}

/// `atlas` laid out as a city for a picture `aspect` wide to 1 tall, its fitted middle `lower`
/// below the picture's (`scene`): what a camera does not change.
pub fn layout(atlas: &Atlas, lit: &[(&str, u32)], aspect: f32, lower: f32) -> Layout {
    layout_over(atlas, lit, aspect, lower, [0., 0.])
}

/// `layout`, `room` (shares of the height) kept clear over the picture's top and bottom: the grid
/// runs under a tall tab's hints and the new-task box, the city stands between.
pub fn layout_over(atlas: &Atlas, lit: &[(&str, u32)], aspect: f32, lower: f32, room: [f32; 2]) -> Layout {
    let ground = Block { min: [0., -0.01, 0.], max: [WIDE, 0., 1.], kind: Kind::Ground, place: None, district: None };
    let mut blocks = vec![ground];
    // A typical lot's side: e.g. 0.24 for 28 files, 0.018 for 5,000 (where the constants rule).
    let lot = (WIDE / atlas.places.iter().filter(|p| !p.group).count().max(1) as f32).sqrt();
    let (tallest, street) = (TALLEST.max(lot * TOWER), STREET.max(lot * LOT_STREET));
    // A plinth keeps its height beside a few tall towers.
    let lift = PLINTH * (tallest / TALLEST).min(1.5);
    let terrace = |tier: usize| terrace(tier, lift);
    // How many children each group has: a group's are the places after it one deeper, up to
    // the next place no deeper than it.
    let mut children = vec![0usize; atlas.places.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, place) in atlas.places.iter().enumerate() {
        while open.last().is_some_and(|&g| atlas.places[g].depth >= place.depth) {
            open.pop();
        }
        if let Some(&g) = open.last() {
            children[g] += 1;
        }
        if place.group {
            open.push(i);
        }
    }
    let whole = Area { x0: 0., z0: 0., x1: WIDE, z1: 1. };
    let root = Room { depth: 0, from: whole, to: whole.shrunk(street), tier: 0, district: None };
    let mut districts = 0;
    let mut rooms = vec![root];
    let mut highest = 0f32;
    let (mut buildings, mut layers) = (Vec::new(), Vec::new());
    for (i, place) in atlas.places.iter().enumerate() {
        while rooms.len() > 1 && rooms.last().is_some_and(|room| room.depth >= place.depth) {
            rooms.pop();
        }
        let Some(&parent) = rooms.last() else { continue };
        let r = place.rect;
        let from = Area { x0: r.x * WIDE, z0: r.y, x1: (r.x + r.w) * WIDE, z1: r.y + r.h };
        let lot = parent.from.map(from, parent.to);
        let floor = terrace(parent.tier);
        if place.group {
            let mut room = Room { depth: place.depth, from, to: lot, tier: parent.tier, district: parent.district };
            if children[i] != 1 && lot.short() >= LEAST_DISTRICT {
                let plate = lot.shrunk((street * DISTRICT_STREET).min(lot.short() / 4.));
                let to = plate.shrunk(street.min(plate.short() * KERB));
                // A district on the ground is a top-level one: the next number.
                let district = parent.district.or_else(|| {
                    districts += 1;
                    Some(districts - 1)
                });
                room = Room { depth: place.depth, from, to, tier: parent.tier + 1, district };
                let top = terrace(room.tier);
                highest = highest.max(top);
                let (min, max) = ([plate.x0, floor, plate.z0], [plate.x1, top, plate.z1]);
                blocks.push(Block { min, max, kind: Kind::Plate(room.tier), place: Some(i), district });
            }
            rooms.push(room);
            continue;
        }
        let set = |side: f32| (side * SETBACK).min(street);
        let (sx, sz) = (set(lot.x1 - lot.x0), set(lot.z1 - lot.z0));
        let colour = lit.iter().find(|(id, _)| *id == place.id).map(|(_, colour)| *colour);
        let top = floor + rise(place.height) * tallest;
        let kind = colour.map_or(Kind::Building, Kind::Lit);
        // A building of commits is its stub and a slab a level, the newest lowest, its roof the
        // top slab's; a lit one is whole.
        let mut top = top;
        if kind == Kind::Building && !place.strata.is_empty() {
            let at = |level: f32| floor + (STUB + level * LEVEL) * tallest;
            layers.push(Layer { block: buildings.len(), y: [floor, at(0.)], colour: None });
            for (level, colour) in place.strata.iter().enumerate() {
                let y = [at(level as f32), at(level as f32) + SLAB * tallest];
                layers.push(Layer { block: buildings.len(), y, colour: Some(*colour) });
                top = y[1];
            }
        }
        buildings.push(Block {
            min: [lot.x0 + sx, floor, lot.z0 + sz],
            max: [lot.x1 - sx, top, lot.z1 - sz],
            kind,
            place: Some(i),
            district: parent.district,
        });
    }
    for block in buildings.iter_mut().filter(|b| matches!(b.kind, Kind::Lit(_))) {
        block.max[1] = block.max[1].max(highest + LIT_ABOVE);
    }
    for layer in &mut layers {
        layer.block += blocks.len();
    }
    blocks.extend(buildings);
    let fit = frame(&blocks, aspect, lower, room);
    Layout { blocks, layers: layers.into(), fit, aspect, room, lit_floor: highest + LIT_ABOVE }
}

impl Camera {
    /// The ray from the eye through a point of the picture (shares of it, 0,0 top left): its
    /// direction, not of unit length.
    pub(crate) fn ray(&self, x: f32, y: f32) -> [f32; 3] {
        let (r, u, f) = self.axes();
        let tan = (self.fov / 2.).tan();
        let (dx, dy) = ((2. * x - 1.) * tan * self.aspect, (1. - 2. * y + 2. * self.shift) * tan);
        std::array::from_fn(|i| f[i] + r[i] * dx + u[i] * dy)
    }

    /// The point on the target plane under a point of the picture, as plan x and z; none above
    /// the horizon.
    pub fn ground(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let d = self.ray(x, y);
        let t = (self.target[1] - self.eye[1]) / d[1];
        (d[1] < 0. && t.is_finite()).then(|| [self.eye[0] + d[0] * t, self.eye[2] + d[2] * t])
    }
}

/// From how near a camera shows an agent's building for its card: the city round it still seen.
const BESIDE_ZOOM: f32 = 0.5;

impl Scene {
    /// `view` moved so box `i` stands at `at` (shares of the picture), near enough to tell it from its
    /// neighbours: room beside it for its agent's card.
    pub fn beside_view(&self, i: usize, view: View, at: [f32; 2]) -> Option<View> {
        let (fit, [x, _, z]) = (self.fit?, self.blocks.get(i)?.top());
        let pan = [x - fit.target[0], z - fit.target[2]];
        let to = View { elevation: 0., pan, zoom: view.zoom.min(BESIDE_ZOOM), ..view }.clamped();
        // The camera moves with the ground under it: what is at `at` now is as far off after.
        let [gx, gz] = fit.camera(&to, self.camera?.aspect).ground(at[0], at[1])?;
        Some(View { pan: [pan[0] + x - gx, pan[1] + z - gz], ..to }.clamped())
    }

    /// Fit a folder in the existing plan, including folders with no plinth.
    pub fn folder_view(&self, plan: &Atlas, folder: &str, view: View) -> Option<View> {
        if folder.is_empty() {
            return Some(View::default());
        }
        let fit = self.fit?;
        let aspect = self.camera?.aspect;
        let prefix = format!("{folder}/");
        let mut matching = self.blocks.iter().filter(|b| {
            b.place.and_then(|i| plan.places.get(i)).is_some_and(|p| p.id.starts_with(&prefix) || p.id == folder)
        });
        let mut area = *matching.next()?;
        for b in matching {
            for i in 0..3 {
                area.min[i] = area.min[i].min(b.min[i]);
                area.max[i] = area.max[i].max(b.max[i]);
            }
        }
        let [x, height, z] = area.top();
        // Face a file squarely from above, turning at most 45 degrees. Keep a district's bearing.
        let file = area.place.and_then(|i| plan.places.get(i)).is_some_and(|p| !p.group && p.id == folder);
        let view = if file { View { yaw: (view.yaw / 90.).round() * 90., pitch: PITCH_RANGE.1, ..view } } else { view };
        if file {
            area.min[1] = height;
        }
        let mut to = View {
            elevation: if file { height } else { 0. },
            pan: [x - fit.target[0], z - fit.target[2]],
            lift: if file { fit.lower } else { 0. },
            ..view
        }
        .clamped();
        let (mut near, mut far) = (to.nearest(), ZOOM_RANGE.1);
        for _ in 0..15 {
            to.zoom = (near + far) / 2.;
            let inside = fit
                .camera(&to, aspect)
                .bounds(&area)
                .is_some_and(|[x, y, w, h]| x >= 0.08 && y >= 0.08 && x + w <= 0.92 && y + h <= 0.92);
            if inside {
                far = to.zoom;
            } else {
                near = to.zoom;
            }
        }
        Some(View { zoom: far, ..to })
    }

    /// Whether block `i` is drawn (`shown`; all when it is empty).
    pub fn is_shown(&self, i: usize) -> bool {
        self.shown.get(i).is_none_or(|shown| *shown)
    }

    /// The colour block `i` glows in, closed over a lit file (`glow`), if it does.
    pub fn glows(&self, i: usize) -> Option<u32> {
        self.glow.get(i).copied().flatten()
    }

    /// The box under a point of the picture (shares of it, 0,0 top left), by its index: the
    /// nearest building or district the camera's ray through it meets. Never the ground.
    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        Some(self.struck(&self.camera?, x, y)?.0)
    }

    /// The first box seen by `camera` under a point of its picture, and where on it.
    pub fn struck(&self, camera: &Camera, x: f32, y: f32) -> Option<(usize, [f32; 3])> {
        let d = camera.ray(x, y);
        let to: [f32; 3] = std::array::from_fn(|i| camera.eye[i] + d[i] * camera.far);
        let hits = self.blocks.iter().enumerate().filter(|(i, b)| b.kind != Kind::Ground && self.is_shown(*i));
        let near = hits.filter_map(|(i, b)| Some((b.crossed(camera.eye, to)?.0, i)));
        let (t, i) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((i, std::array::from_fn(|axis| camera.eye[axis] + (to[axis] - camera.eye[axis]) * t)))
    }

    /// Box `i`'s beam: from the middle of its top straight up `beam_height` (vertical in the
    /// world, so under any camera), its end lowered to stay `MARGIN` inside the picture's top.
    /// Never the ground's.
    pub fn beam(&self, i: usize) -> Option<([f32; 3], [f32; 3])> {
        self.beam_at(i, self.beam_height())
    }

    /// `beam` with `beam_height` given: many beams in one frame measure the city once.
    pub fn beam_at(&self, i: usize, height: f32) -> Option<([f32; 3], [f32; 3])> {
        let (camera, block) = (self.camera?, self.blocks.get(i).filter(|b| b.kind != Kind::Ground)?);
        let foot = block.top();
        let up = |h: f32| [foot[0], foot[1] + h, foot[2]];
        let inside = |h: f32| camera.project(up(h)).is_some_and(|(_, y)| y >= MARGIN);
        // Long enough to see: at least `BEAM_SHARE` of the picture (a small city's was a stub).
        let (_, foot_y) = camera.project(foot)?;
        let short = |h: f32| camera.project(up(h)).is_none_or(|(_, y)| foot_y - y < BEAM_SHARE);
        let mut beam = height;
        if short(beam) && inside(beam) {
            let (mut low, mut high) = (beam, beam * 16.);
            for _ in 0..24 {
                let mid = (low + high) / 2.;
                if short(mid) && inside(mid) { low = mid } else { high = mid }
            }
            beam = high;
        }
        Some((foot, up(highest_inside(&inside, beam))))
    }

    /// A short shaft even when zoomed in. Only the roof and camera matter.
    pub fn agent_tip(&self, i: usize) -> Option<[f32; 3]> {
        let camera = self.camera?;
        let roof = self.blocks.get(i).filter(|b| b.kind != Kind::Ground)?.top();
        let matrix = camera.matrix();
        let project = |p| camera.project_by(&matrix, p);
        let (x, y) = project(roof)?;
        let reach = self.agent_room.max(AGENT_SHARE);
        let up = |h| [roof[0], roof[1] + h, roof[2]];
        // At steep pitch the shaft may project sideways, or straight toward the eye.
        let inside = |h| {
            project(up(h)).is_some_and(|(u, v)| {
                v >= MARGIN && ((u - x) * camera.aspect).powi(2) + (v - y).powi(2) <= reach * reach
            })
        };
        let delta = sub(camera.eye, roof);
        Some(up(highest_inside(&inside, dot(delta, delta).sqrt() * 0.25)))
    }

    /// Agents fan out over their roof or, without a file, over the city's middle while the whole
    /// city is in view (`WHOLE`) and its middle in the picture, else over the camera target.
    pub fn marks(&self, at: &[Option<usize>]) -> Vec<Mark> {
        let over: Vec<_> = at.iter().map(|i| i.and_then(|i| Some((i, self.agent_tip(i)?)))).collect();
        let hover = self.camera.filter(|_| over.contains(&None)).map(|camera| {
            let away = sub(camera.eye, camera.target);
            let middle = self.fit.filter(|fit| dot(away, away).sqrt() >= fit.distance * WHOLE);
            let seen = |p: &[f32; 3]| camera.project(*p).is_some_and(|(x, _)| (0. ..=1.).contains(&x));
            let m = middle.map(|fit| fit.target).filter(seen).unwrap_or(camera.target);
            let up = |h: f32| [m[0], m[1] + h, m[2]];
            let inside = |h: f32| camera.project(up(h)).is_some_and(|(_, y)| y >= MARGIN);
            up(highest_inside(&inside, self.beam_height()))
        });
        (over.iter().enumerate())
            .map(|(n, here)| {
                let point = here.map(|(_, end)| end).or(hover).unwrap_or_default();
                let k = over[..n].iter().filter(|other| *other == here).count();
                Mark {
                    over: here.map(|(i, _)| i),
                    at: point,
                    fan: (k, over.iter().filter(|other| *other == here).count()),
                }
            })
            .collect()
    }

    /// Box `i`'s top face on screen (shares of the picture), its corners in turn; none behind
    /// the camera or for the ground.
    pub fn outline(&self, i: usize) -> Option<[(f32, f32); 4]> {
        let (camera, b) = (self.camera?, self.blocks.get(i).filter(|b| b.kind != Kind::Ground)?);
        let y = b.max[1];
        let corners =
            [[b.min[0], y, b.min[2]], [b.max[0], y, b.min[2]], [b.max[0], y, b.max[2]], [b.min[0], y, b.max[2]]];
        let [a, b, c, d] = corners.map(|p| camera.project(p));
        Some([a?, b?, c?, d?])
    }

    /// Says what is worked on: each block once (a closed folder stands for its files), an edit's rows
    /// before a read's.
    pub fn work_on(&mut self, mut all: Vec<Worked>) {
        all.sort_by_key(|(at, _, rows)| (*at, *rows == [None; ROWS]));
        all.dedup_by_key(|(at, ..)| *at);
        self.worked = all;
    }

    /// Box `i`'s top's sides on screen, along x then z, as shares of the picture's height.
    pub fn roof_edges(&self, i: usize) -> Option<[f32; 2]> {
        let (aspect, corners) = (self.camera?.aspect, self.outline(i)?);
        let edge = |j: usize| ((corners[0].0 - corners[j].0) * aspect).hypot(corners[0].1 - corners[j].1);
        Some([edge(1), edge(3)])
    }

    /// How much a roof's lines show at its size, the picture `height` points: 0 up to `FAINT`, 1 from `FULL`.
    pub fn nearness(&self, i: usize, height: f32) -> f32 {
        let side = self.roof_edges(i).map_or(0., |[x, z]| x.min(z) * height);
        ((side - FAINT) / (FULL - FAINT)).clamp(0., 1.)
    }

    /// How much of its file's lines block `i`'s roof shows in place of made-up rows: 0 if it is not `open`.
    pub fn opened(&self, i: usize) -> f32 {
        self.open.as_ref().filter(|open| open.block == i).map_or(0., |open| self.nearness(i, open.height))
    }

    /// Where `u` across and `v` down a page (0 to 1) is on the ground plan, the page from `min` to `max`:
    /// its top away from the camera, by the quarter turn nearest, so its lines read level.
    pub fn on_page(&self, [min, max]: [[f32; 2]; 2], u: f32, v: f32) -> [f32; 2] {
        let back = self.camera.map_or([0.; 3], |c| sub(c.eye, c.target));
        let (a, c) = match ((-back[0]).atan2(-back[2]).to_degrees() / 90.).round().rem_euclid(4.) as u8 {
            0 => (1. - u, 1. - v),
            1 => (1. - v, u),
            2 => (u, v),
            _ => (v, 1. - u),
        };
        [min[0] + (max[0] - min[0]) * a, min[1] + (max[1] - min[1]) * c]
    }

    /// Worked (or open) block `i`'s page: its roof on the ground plan (near and far corners), grown about its
    /// middle to `rows_room` on screen, so a thin tower's rows show. None: not worked on, or not drawn.
    pub fn page(&self, i: usize) -> Option<[[f32; 2]; 2]> {
        if !self.worked.iter().any(|(at, ..)| *at == i) && self.opened(i) <= 0. {
            return None;
        }
        let edges = self.roof_edges(i).filter(|_| self.is_shown(i))?;
        let b = &self.blocks[i];
        let sides = [b.max[0] - b.min[0], b.max[2] - b.min[2]];
        // How long a unit of the plan is on screen along each side; one turned away counts for more
        // than it is, or a flat camera's page would cover the street.
        let units: [f32; 2] = std::array::from_fn(|k| edges[k] / sides[k].max(1e-6));
        let least = units[0].max(units[1]).max(1e-6) / TURNED;
        let [w, d] = std::array::from_fn(|k| sides[k].max(self.rows_room / units[k].max(least)) / 2.);
        let (x, z) = (b.top()[0], b.top()[2]);
        Some([[x - w, z - d], [x + w, z + d]])
    }

    /// The rows on block `i`'s page, down it as its lines are.
    pub fn roof_rows(&self, i: usize) -> Option<[Row; ROWS]> {
        let kinds = self.worked.iter().find(|(at, ..)| *at == i)?.2;
        let page = self.page(i)?;
        Some(std::array::from_fn(|k| {
            let ((indent, long), pitch) = (PAGE[k], 0.8 / ROWS as f32);
            let along = [0.1 + indent * 0.8, 0.1 + (indent + long) * 0.8];
            let across = [0.1 + pitch * (k as f32 + 0.15), 0.1 + pitch * (k as f32 + 0.85)];
            let (a, b) = (self.on_page(page, along[0], across[0]), self.on_page(page, along[1], across[1]));
            let low = |of: fn(f32, f32) -> f32| std::array::from_fn(|k| of(a[k], b[k]));
            Row { min: low(f32::min), max: low(f32::max), of: kinds[k] }
        }))
    }

    /// The top edge of box `i`'s side that faces the camera most, on screen (shares of the
    /// picture), its left end first: where a terrace's name is written.
    pub fn front_edge(&self, i: usize) -> Option<[(f32, f32); 2]> {
        let (camera, b) = (self.camera?, self.blocks.get(i).filter(|b| b.kind != Kind::Ground)?);
        let (y, mid) = (b.max[1], b.top());
        // Each side: its outward direction and its top edge's ends.
        let sides = [
            ([0., 0., -1.], [b.min[0], y, b.min[2]], [b.max[0], y, b.min[2]]),
            ([0., 0., 1.], [b.min[0], y, b.max[2]], [b.max[0], y, b.max[2]]),
            ([-1., 0., 0.], [b.min[0], y, b.min[2]], [b.min[0], y, b.max[2]]),
            ([1., 0., 0.], [b.max[0], y, b.min[2]], [b.max[0], y, b.max[2]]),
        ];
        let facing = |n: [f32; 3]| dot(n, unit(sub(camera.eye, mid)));
        let (_, p, q) = sides.into_iter().max_by(|a, b| facing(a.0).total_cmp(&facing(b.0)))?;
        let (p, q) = (camera.project(p)?, camera.project(q)?);
        Some(if p.0 <= q.0 { [p, q] } else { [q, p] })
    }

    /// How high the boxes' tops reach in the picture (a share of its height from its top, 0 for one
    /// running past it): what an agent at no file floats over. None with no top in it.
    pub fn roofline(&self) -> Option<f32> {
        let camera = self.camera?;
        let matrix = camera.matrix();
        let tops = self.blocks.iter().enumerate().filter(|(i, b)| b.kind != Kind::Ground && self.is_shown(*i));
        let seen = tops.filter_map(|(_, b)| {
            let ([x0, _, z0], [x1, y, z1]) = (b.min, b.max);
            // No list a box: a large city has tens of thousands, each paint.
            let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for p in [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]] {
                let (x, y) = camera.project_by(&matrix, p)?;
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
            (b[0] < 1. && b[2] > 0. && b[1] < 1. && b[3] > 0.).then_some(b[1].max(0.))
        });
        seen.min_by(f32::total_cmp)
    }

    /// Where each pull request stands, by the boxes of the files it changes: over their middle, above the
    /// highest roof (`tall`, `beam_height`; lower where that is off the picture). Pushed apart to
    /// `apart` of the ground's longer side, in the city itself, so a turning camera never shuffles them. None for one with no box here.
    pub fn over_files(&self, files: &[Vec<usize>], apart: f32, tall: f32) -> Vec<Option<[f32; 3]>> {
        let (Some(camera), Some(ground)) = (self.camera, self.blocks.first()) else { return vec![None; files.len()] };
        let middle = |of: &Vec<usize>| {
            let boxes = of.iter().filter_map(|i| self.blocks.get(*i));
            let (n, x, z) = boxes.fold((0., 0., 0.), |(n, x, z), b| {
                (n + 1., x + (b.min[0] + b.max[0]) / 2., z + (b.min[2] + b.max[2]) / 2.)
            });
            (n > 0.).then(|| [x / n, z / n])
        };
        let middles: Vec<Option<[f32; 2]>> = files.iter().map(middle).collect();
        let (low, high) = ([ground.min[0], ground.min[2]], [ground.max[0], ground.max[2]]);
        let longer = (high[0] - low[0]).max(high[1] - low[1]);
        let mut spots = spread(middles.iter().copied().flatten().collect(), longer * apart, low, high).into_iter();
        let height = tall + longer * PULL_LIFT;
        let matrix = camera.matrix();
        let stand = |[x, z]: [f32; 2]| {
            let inside = |h: f32| camera.project_by(&matrix, [x, h, z]).is_some_and(|(_, y)| y >= PULL_MARGIN);
            [x, highest_inside(&inside, height), z]
        };
        middles.iter().map(|at| at.and_then(|_| spots.next()).map(stand)).collect()
    }

    /// How high a beam rises: the city's highest top, at least `BEAM`.
    pub fn beam_height(&self) -> f32 {
        self.blocks.iter().map(|b| b.max[1]).fold(BEAM, f32::max)
    }
}

/// How far over the highest roof pull requests stand (a share of the ground's longer side), how near the
/// picture's top, and the most passes that push them apart.
const PULL_LIFT: f32 = 0.05;
const PULL_MARGIN: f32 = 0.06;
const SPREADS: usize = 60;

/// `points` pushed `least` apart, two by two, as far as they fit between `low` and `high`: the same each time.
fn spread(mut points: Vec<[f32; 2]>, least: f32, low: [f32; 2], high: [f32; 2]) -> Vec<[f32; 2]> {
    for _ in 0..SPREADS {
        let mut moved = false;
        for i in 0..points.len() {
            for j in i + 1..points.len() {
                let (dx, dz) = (points[j][0] - points[i][0], points[j][1] - points[i][1]);
                let far = dx.hypot(dz);
                if far >= least * 0.999 {
                    continue;
                }
                // Two at one place part in a direction of their own.
                let (ux, uz) = if far > least * 1e-3 { (dx / far, dz / far) } else { (j as f32 * 2.4).sin_cos() };
                let push = (least - far) / 2.;
                for (at, way) in [(i, -push), (j, push)] {
                    points[at][0] = (points[at][0] + ux * way).clamp(low[0], high[0]);
                    points[at][1] = (points[at][1] + uz * way).clamp(low[1], high[1]);
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    points
}

/// `h` if `inside(h)`, else the highest rise below it still inside (none: 0).
fn highest_inside(inside: &dyn Fn(f32) -> bool, h: f32) -> f32 {
    if inside(h) {
        return h;
    }
    let (mut low, mut high) = (0f32, h);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if inside(mid) { low = mid } else { high = mid }
    }
    low
}

/// The share of a city's rise by which its last district's buildings start: the largest
/// district rises first, the others after it by size, the last this far in.
pub const STAGGER: f32 = 0.35;

/// How tall a building stands at share `t` of the city's rise, starting at `delay`, as a share
/// of its height: 0 to 1, eased out (cubic). The renderer's shader computes the same.
pub fn risen(t: f32, delay: f32) -> f32 {
    let at = ((t - delay) / (1. - STAGGER)).clamp(0., 1.);
    1. - (1. - at).powi(3)
}

/// Where a box from `lo` to `hi` (heights) stands at share `t` of the rise: it grows by its own
/// `risen` from `base` (a district's: the ground; a building's or a stratum's: its floor), and
/// that base rises with the districts (delay 0), so nothing floats over a district still growing.
/// `delay` below 0: standing. The renderer's shader computes the same.
pub fn risen_span(lo: f32, hi: f32, base: f32, delay: f32, t: f32) -> [f32; 2] {
    if delay < 0. {
        return [lo, hi];
    }
    let (floor, grown) = (base * risen(t, 0.), risen(t, delay));
    [floor + (lo - base) * grown, floor + (hi - base) * grown]
}

/// How long a rising box takes to appear, a share of the rise (400 ms: 150 ms): from the
/// background's colour to its own, so the districts, all starting at once, do not pop in.
pub const APPEAR: f32 = 0.375;

/// How far a box starting to rise at `delay` has appeared at share `t` of the rise: 0 (the
/// background's colour) to 1 (its own), smoothstep. `delay` below 0: whole. The shader the same.
pub fn appeared(t: f32, delay: f32) -> f32 {
    if delay < 0. {
        return 1.;
    }
    let at = ((t - delay) / APPEAR).clamp(0., 1.);
    at * at * (3. - 2. * at)
}

/// The height a box of `kind` standing on `floor` rises from (`risen_span`): a district's is the
/// ground, so a district on another grows with it.
pub fn rise_base(kind: Kind, floor: f32) -> f32 {
    if matches!(kind, Kind::Plate(_)) { 0. } else { floor }
}

impl Scene {
    /// When each box starts to rise, a share of the rise: buildings by their top-level
    /// district, the one with most buildings first (0), the one with fewest last (`STAGGER`),
    /// those on no district with the first; districts with the first, out of the grid (0); the
    /// ground never (-1: the renderer draws the grid in its place).
    pub fn rise_delays(&self) -> Vec<f32> {
        let mut sizes: Vec<(usize, usize)> = Vec::new();
        let rising = self.blocks.iter().filter(|b| matches!(b.kind, Kind::Building | Kind::Lit(_)));
        for d in rising.filter_map(|b| b.district) {
            match sizes.iter_mut().find(|(of, _)| *of == d) {
                Some((_, n)) => *n += 1,
                None => sizes.push((d, 1)),
            }
        }
        // Most buildings first; ties by number, so the order never depends on hashing.
        sizes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let last = sizes.len().saturating_sub(1).max(1) as f32;
        let rank = |d: usize| sizes.iter().position(|(of, _)| *of == d).unwrap_or(0) as f32;
        (self.blocks.iter())
            .map(|b| match b.kind {
                Kind::Building | Kind::Lit(_) => b.district.map_or(0., |d| rank(d) / last * STAGGER),
                Kind::Plate(_) => 0.,
                Kind::Ground => -1.,
            })
            .collect()
    }
}

/// Cuts down every building that stands in the line from `eye` to a lit building's top, to just
/// below that line; a lit one no lower than `lit_floor`, still above every terrace. A lit one cut
/// has a new line of its own, so again until nothing is cut.
fn clear_sight(blocks: &mut [Block], eye: [f32; 3], lit_floor: f32) {
    let lit = |b: &Block| matches!(b.kind, Kind::Lit(_));
    for _ in 0..8 {
        let mut cut = false;
        for to in blocks.iter().filter(|b| lit(b)).map(Block::top).collect::<Vec<_>>() {
            for block in blocks.iter_mut().filter(|b| b.kind == Kind::Building || lit(b)) {
                // Only where the line comes down to it: the line is lowest where it leaves the box.
                let Some((_, leaves)) = block.crossed(eye, to).filter(|(_, leaves)| *leaves < 0.999) else { continue };
                let floor = if lit(block) { lit_floor } else { block.min[1] };
                let below = (eye[1] + (to[1] - eye[1]) * leaves - 1e-4).max(floor);
                cut |= below < block.max[1];
                block.max[1] = below.min(block.max[1]);
            }
        }
        if !cut {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{atlas, repo_with};

    /// Pull requests stand over their files, apart from each other and in the picture; two of the same files
    /// too. One with no file here stands nowhere.
    #[test]
    fn pull_requests_stand_over_their_files_apart() {
        let plan = city(&[("a/x.rs", 900), ("a/y.rs", 4000), ("b/z.rs", 2000), ("c/w.rs", 7000)]);
        let scene = layout(&plan, &[], 1.5, LOWER).scene(&View::default());
        let leaves: Vec<usize> = (0..scene.blocks.len())
            .filter(|i| !matches!(scene.blocks[*i].kind, Kind::Ground | Kind::Plate(_)))
            .collect();
        let same = vec![leaves[0], leaves[1]];
        let at =
            scene.over_files(&[same.clone(), vec![], same.clone(), same, vec![leaves[3]]], 0.15, scene.beam_height());
        assert_eq!(at.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, true, true, true]);
        let stood: Vec<_> = at.into_iter().flatten().collect();
        let g = scene.blocks[0];
        let least = 0.15 * (g.max[0] - g.min[0]).max(g.max[2] - g.min[2]);
        for (i, top) in stood.iter().enumerate() {
            assert!((g.min[0]..=g.max[0]).contains(&top[0]) && (g.min[2]..=g.max[2]).contains(&top[2]));
            let (_, y) = scene.camera.unwrap().project(*top).unwrap();
            assert!(y >= PULL_MARGIN - 1e-3, "in the picture: {y}");
            for other in &stood[..i] {
                assert!((top[0] - other[0]).hypot(top[2] - other[2]) >= least * 0.95, "{top:?} {other:?}");
            }
        }
    }

    fn city(files: &[(&str, u64)]) -> Atlas {
        let files: Vec<(String, u64)> = files.iter().map(|(p, b)| (p.to_string(), *b)).collect();
        plan(&files)
    }

    /// The plan of `files`, each with its number of lines and a commit for each thousand of them.
    fn plan(files: &[(String, u64)]) -> Atlas {
        let level = crate::strata::Level { at: 0, change: None };
        let levels = |n: &u64| vec![level; (n / 1000).min(200) as usize];
        let files_of = files.iter().map(|(path, n)| (path.clone(), levels(n))).collect();
        atlas(&repo_with(files, &crate::strata::History { files: files_of, ..Default::default() }))
    }

    /// A repository with a tall file in front of a small one, as the camera sees them.
    fn many() -> Atlas {
        let mut files: Vec<(String, u64)> = Vec::new();
        for d in 0..6 {
            for f in 0..30 {
                files.push((format!("d{d}/s{}/f{f}.rs", f % 4), 200 + ((d * 31 + f * 17) % 50) as u64 * 900));
            }
        }
        plan(&files)
    }

    /// As the owner's strata: a stub, and a level a commit on it, up to 120.
    /// The boxes are the ground, the folders, then the buildings, each in the places' order: a place's
    /// box is found by halving.
    #[test]
    fn boxes_are_in_their_places_order_folders_first() {
        let atlas = many();
        let blocks = layout(&atlas, &[], 1.5, 0.).blocks;
        let keys: Vec<_> = blocks.iter().map(|b| (b.place.is_some_and(|p| !atlas.places[p].group), b.place)).collect();
        assert!(keys.is_sorted() && keys.iter().any(|(building, _)| *building));
    }

    #[test]
    fn a_file_is_as_tall_as_its_commits_stack_in_the_owners_city() {
        assert_eq!((height(0), height(60), height(120), height(u32::MAX)), (0., 0.5, 1., 1.));
        assert_eq!((rise(None), rise(Some(0.))), (0.4 / 60., 0.4 / 60.));
        assert!((rise(Some(height(1))) - 2. / 60.).abs() < 1e-7);
        assert!((rise(Some(height(120))) - (0.4 + 120. * 1.6) / 60.).abs() < 1e-5);
    }

    /// A building of commits is drawn as its stub in its own colour and a slab a commit, the
    /// newest lowest, a gap between them, all inside its box; a lit one, and one of no commit,
    /// as its box.
    #[test]
    fn a_building_of_commits_is_drawn_as_its_strata() {
        let log = "\x012\tfeat: a\0\nsrc/a.rs\0\x011\tfix: b\0\nsrc/a.rs\0src/b.rs\0";
        let files: Vec<(String, u64)> = ["src/a.rs", "src/b.rs", "src/c.rs"].map(|p| (p.to_string(), 9)).into();
        let plan = atlas(&crate::atlas::repo_with(&files, &crate::strata::history(log)));
        let s = scene(&plan, &[("src/b.rs", 7)], 1.6, &View::default());
        let block = |id: &str| s.blocks.iter().position(|b| b.place.is_some_and(|p| plan.places[p].id == id)).unwrap();
        let of = |i: usize| s.layers.iter().filter(|l| l.block == i).copied().collect::<Vec<_>>();
        let (a, b, c) = (block("src/a.rs"), block("src/b.rs"), block("src/c.rs"));
        let layers = of(a);
        let colours: Vec<Option<u32>> = layers.iter().map(|l| l.colour).collect();
        let (feat, fix) = (crate::strata::Change::Feat, crate::strata::Change::Fix);
        let want = [None, Some(crate::strata::colour(Some(feat), 1.)), Some(crate::strata::colour(Some(fix), 0.))];
        assert_eq!(colours, want);
        let (bottom, top) = (s.blocks[a].min[1], s.blocks[a].max[1]);
        assert_eq!(layers[0].y[0], bottom);
        for pair in layers.windows(2) {
            assert!(pair[1].y[0] >= pair[0].y[1] && pair[0].y[1] > pair[0].y[0], "{pair:?}");
        }
        assert_eq!(layers[2].y[1], top, "its roof is its top slab's");
        assert!(of(b).is_empty() && of(c).is_empty(), "lit and no commits: whole");
    }

    /// A city of few files has large lots: its buildings are towers on streets, not slabs. A
    /// large one keeps the owner's heights.
    #[test]
    fn a_city_of_few_files_stands_as_towers_on_streets() {
        let files: Vec<(String, u64)> = (0..12).map(|i| (format!("d{}/f{i}.rs", i % 3), 40_000)).collect();
        let s = scene(&plan(&files), &[], 1.6, &View::default());
        let lot = (WIDE / 12.).sqrt();
        let buildings: Vec<&Block> = s.blocks.iter().filter(|b| b.kind == Kind::Building).collect();
        let tallest = buildings.iter().map(|b| b.max[1] - b.min[1]).fold(0., f32::max);
        assert!(tallest >= lot, "{tallest} < {lot}");
        // No two buildings closer than twice a large city's street.
        for (i, a) in buildings.iter().enumerate() {
            for b in &buildings[i + 1..] {
                let gap = |k: usize| (b.min[k] - a.max[k]).max(a.min[k] - b.max[k]);
                assert!(gap(0).max(gap(2)) >= 2. * STREET, "{a:?} {b:?}");
            }
        }
        let big: Vec<(String, u64)> = (0..5_000).map(|i| (format!("d{}/f{i}.rs", i % 7), u64::MAX)).collect();
        let s = scene(&plan(&big), &[], 1.6, &View::default());
        let tallest = s.blocks.iter().filter(|b| b.kind == Kind::Building).map(|b| b.max[1] - b.min[1]);
        // 5,000 files of 120 levels are more than a city draws: 19 each and a stub, the roof the top slab's.
        assert!((tallest.fold(0., f32::max) - TALLEST * (STUB + 18. * LEVEL + SLAB)).abs() < 1e-5);
    }

    #[test]
    fn districts_step_up_and_buildings_stand_on_their_district() {
        let s = scene(
            &city(&[("src/ui/a.rs", 900), ("src/ui/d.rs", 900), ("src/b.rs", 900), ("c.rs", 900)]),
            &[],
            1.6,
            &View::default(),
        );
        let plate = |depth| s.blocks.iter().find(|b| b.kind == Kind::Plate(depth)).unwrap();
        assert_eq!(plate(1).min[1], 0.);
        assert_eq!(plate(2).min[1], plate(1).max[1]);
        assert!(plate(2).max[1] > plate(1).max[1]);
        let floors: Vec<f32> = s.blocks.iter().filter(|b| b.kind == Kind::Building).map(|b| b.min[1]).collect();
        // c.rs on the ground, b.rs on src, a.rs and d.rs on src/ui.
        assert_eq!(floors.len(), 4);
        assert!(floors.contains(&0.) && floors.contains(&plate(1).max[1]) && floors.contains(&plate(2).max[1]));
    }

    /// The plate of a place, by its id.
    fn plate<'a>(s: &'a Scene, atlas: &Atlas, id: &str) -> Option<&'a Block> {
        s.blocks.iter().find(|b| matches!(b.kind, Kind::Plate(_)) && b.place.is_some_and(|p| atlas.places[p].id == id))
    }

    /// Every district lies inside the one it stands on, a kerb in from its edge; no two
    /// districts on one, and no two buildings, touch; a building stands inside its district.
    #[test]
    fn districts_nest_with_a_kerb_and_siblings_never_touch() {
        let mut trees = vec![many(), city(&[("a.rs", 9_000), ("b/c.rs", 10), ("b/d.rs", 10)])];
        for seed in 0..40u64 {
            let files: Vec<(String, u64)> = (0..(5 + seed * 7))
                .map(|i| {
                    let h = (i * 2_654_435_761 + seed * 40_503) % 1_000_003;
                    (format!("d{}/e{}/f{}/g{i}.rs", h % 3, h % 5, h % 2), 100 + h % 60_000)
                })
                .collect();
            trees.push(plan(&files));
        }
        for atlas in &trees {
            let s = scene(atlas, &[], 1.6, &View::default());
            // The district each place stands in: its nearest group ancestor with a plate.
            let parent_plate = |i: usize| {
                let depth = atlas.places[i].depth;
                let mut want = depth;
                atlas.places[..i].iter().rev().find_map(|p| {
                    if p.depth < want {
                        want = p.depth;
                        return plate(&s, atlas, &p.id).filter(|_| p.group);
                    }
                    None
                })
            };
            let inside = |a: &Block, b: &Block, by: f32| {
                a.min[0] >= b.min[0] + by
                    && a.min[2] >= b.min[2] + by
                    && a.max[0] <= b.max[0] - by
                    && a.max[2] <= b.max[2] - by
            };
            let shown: Vec<&Block> = s.blocks.iter().filter(|b| b.kind != Kind::Ground).collect();
            for b in &shown {
                let Some(i) = b.place else { continue };
                if let Some(parent) = parent_plate(i) {
                    assert!(inside(b, parent, 1e-5), "{} in {:?}", atlas.places[i].id, parent);
                    // On it: a district a tier up, a building on its top.
                    assert_eq!(b.min[1], parent.max[1], "{}", atlas.places[i].id);
                    if let (Kind::Plate(t), Kind::Plate(p)) = (b.kind, parent.kind) {
                        assert_eq!(t, p + 1);
                    }
                }
            }
            let is_plate = |b: &&&Block| matches!(b.kind, Kind::Plate(_));
            for kind in [true, false] {
                let some: Vec<&&Block> = shown.iter().filter(|b| is_plate(b) == kind).collect();
                for (n, a) in some.iter().enumerate() {
                    for b in &some[n + 1..] {
                        let apart = |k: usize| (b.min[k] - a.max[k]).max(a.min[k] - b.max[k]);
                        let nested = inside(a, b, 0.) || inside(b, a, 0.);
                        assert!(nested || apart(0).max(apart(2)) > 1e-6, "{a:?} touches {b:?}");
                    }
                }
            }
        }
    }

    /// A chain of 80 folders, each with a file: the outer ones are districts, each inside the
    /// last; the deep ones, too small for a district, are none, and every box keeps a footprint.
    #[test]
    fn a_deep_chain_of_folders_keeps_every_footprint() {
        let files: Vec<(String, u64)> = (1..=80)
            .flat_map(|depth| {
                let dir = vec!["d"; depth].join("/");
                [(format!("{dir}/a.rs"), 1), (format!("{dir}/b.rs"), 1)]
            })
            .collect();
        let atlas = plan(&files);
        let s = scene(&atlas, &[], 1.6, &View::default());
        assert!(s.blocks.iter().filter(|b| matches!(b.kind, Kind::Plate(_))).count() > 3);
        for b in &s.blocks {
            assert!(b.max[0] > b.min[0] && b.max[2] > b.min[2], "{b:?}");
        }
    }

    /// A folder with one child is no district: `a` and `a/b` hold only `a/b/c`, which is the
    /// first tier. Its districts are a tier apart by the owner's lifts.
    #[test]
    fn a_folder_of_one_child_is_no_district() {
        let atlas = city(&[("a/b/c/x.rs", 900), ("a/b/c/y.rs", 900), ("a/b/c/z/w.rs", 900), ("a/b/c/z/v.rs", 900)]);
        let s = scene(&atlas, &[], 1.6, &View::default());
        assert!(plate(&s, &atlas, "a").is_none() && plate(&s, &atlas, "a/b").is_none());
        let (c, z) = (plate(&s, &atlas, "a/b/c").unwrap(), plate(&s, &atlas, "a/b/c/z").unwrap());
        assert_eq!((c.kind, z.kind), (Kind::Plate(1), Kind::Plate(2)));
        // Plinths: each tier 3 to 4.5 times the owner's lift (more beside this city's tall towers).
        let lift = c.max[1] / terrace(1, 1.);
        assert!((PLINTH..=PLINTH * 1.5).contains(&lift), "{lift}");
        assert_eq!(c.min[1], 0.);
        assert!((z.max[1] - terrace(2, lift)).abs() < 1e-6, "{} {}", z.max[1], terrace(2, lift));
    }

    /// The ray through a point of the picture meets what is drawn there: a building's top, a
    /// district's kerb, nothing off the city.
    #[test]
    fn a_point_of_the_picture_hits_what_is_drawn_there() {
        let atlas = many();
        for aspect in [0.7, 1.6, 3.] {
            let s = scene(&atlas, &[], aspect, &View::default());
            let camera = s.camera.unwrap();
            let mut hit = 0;
            for b in s.blocks.iter().filter(|b| b.kind == Kind::Building) {
                let (x, y) = camera.project(b.top()).unwrap();
                // Another building in front may hide it: then the hit is that one, nearer.
                let got = &s.blocks[s.hit(x, y).unwrap()];
                if got == b {
                    hit += 1;
                } else {
                    let d = |b: &Block| (0..3).map(|i| (b.top()[i] - camera.eye[i]).powi(2)).sum::<f32>();
                    assert!(got.crossed(camera.eye, b.top()).is_some() || d(got) <= d(b), "{got:?} for {b:?}");
                }
            }
            assert!(hit > s.blocks.len() / 2, "{hit}");
            assert_eq!(s.hit(0.001, 0.001), None, "off the city");
        }
        // A district's front kerb, where nothing stands.
        let atlas = city(&[("a/x.rs", 900), ("a/y.rs", 900), ("b.rs", 900)]);
        let s = scene(&atlas, &[], 1.6, &View::default());
        let a = plate(&s, &atlas, "a").unwrap();
        let kerb = [(a.min[0] + a.max[0]) / 2., a.max[1], a.min[2] + 1e-4];
        let (x, y) = s.camera.unwrap().project(kerb).unwrap();
        assert_eq!(s.hit(x, y).map(|i| &s.blocks[i]), Some(a));
    }

    /// A beam stands straight up from the middle of a box's top, as tall as the city's highest
    /// top (at least `BEAM`) where the picture has room, lower where it has not, its end never
    /// above the picture's margin. A city of few, tall towers has tall beams.
    #[test]
    fn a_beam_rises_straight_up_and_stays_in_the_picture() {
        let atlas = many();
        for aspect in [0.5, 1.6, 4.] {
            let s = scene(&atlas, &[], aspect, &View::default());
            let camera = s.camera.unwrap();
            let tall = s.blocks.iter().map(|b| b.max[1]).fold(BEAM, f32::max);
            let mut full = 0;
            for (i, b) in s.blocks.iter().enumerate().skip(1) {
                let (foot, end) = s.beam(i).unwrap();
                assert_eq!(foot, b.top());
                assert_eq!((end[0], end[2]), (foot[0], foot[2]), "vertical");
                assert!(end[1] >= foot[1] && end[1] <= foot[1] + 16. * tall + 1e-6, "{foot:?} {end:?}");
                let (_, y) = camera.project(end).unwrap();
                assert!(y >= MARGIN - 1e-4, "{aspect}: {y}");
                let foot_y = camera.project(foot).unwrap().1;
                assert!(y < foot_y || end[1] == foot[1], "up in the picture");
                // A share of the picture tall, unless the picture's top cuts it.
                assert!(foot_y - y >= BEAM_SHARE - 1e-3 || y < MARGIN + 1e-3, "{aspect}: {foot_y} to {y}");
                full += usize::from(end[1] >= foot[1] + tall - 1e-6);
            }
            assert!(full > 0, "{aspect}: some beam has its whole height");
        }
        let few = city(&[("a.rs", 90_000), ("b.rs", 90_000), ("c/d.rs", 9_000), ("c/e.rs", 9_000)]);
        let s = scene(&few, &[], 1.6, &View::default());
        let top = s.blocks.iter().map(|b| b.max[1]).fold(0., f32::max);
        assert!(top > BEAM, "towers taller than the least beam: {top}");
        let (foot, end) = s.beam(s.blocks.len() - 1).unwrap();
        assert!(end[1] - foot[1] > BEAM, "{foot:?} {end:?}");
        assert_eq!(scene(&atlas, &[], 1.6, &View::default()).beam(0), None, "the ground has none");
    }

    /// A district's outline is its top face on screen, and its front edge is the one of those
    /// four edges nearest the camera: lower in the picture than the edge behind it.
    #[test]
    fn a_districts_outline_and_front_edge_are_on_its_top_face() {
        let atlas = many();
        for yaw in [0., 34., 120., 250.] {
            let view = View { yaw, ..View::default() };
            let s = scene(&atlas, &[], 1.6, &view);
            let camera = s.camera.unwrap();
            let (i, b) = s.blocks.iter().enumerate().find(|(_, b)| b.kind == Kind::Plate(1)).unwrap();
            let outline = s.outline(i).unwrap();
            let [x, y, w, h] = camera.bounds(b).unwrap();
            for (px, py) in outline {
                assert!(px >= x - 1e-4 && px <= x + w + 1e-4 && py >= y - 1e-4 && py <= y + h + 1e-4, "{yaw}");
            }
            let [l, r] = s.front_edge(i).unwrap();
            assert!(l.0 <= r.0 && [l, r].iter().all(|p| outline.contains(p)), "{yaw}: {l:?} {r:?} {outline:?}");
            // The far edge: the two corners that are not on the front one.
            let far: Vec<_> = outline.iter().filter(|p| **p != l && **p != r).collect();
            assert!((l.1 + r.1) / 2. > (far[0].1 + far[1].1) / 2., "{yaw}: front {l:?} {r:?}, far {far:?}");
        }
        assert_eq!(scene(&atlas, &[], 1.6, &View::default()).outline(0), None, "the ground has none");
    }

    /// A city rises district by district, the one with most buildings first and the one with
    /// fewest last; districts grow with the first, the ground stands; a building grows from nothing
    /// to its height, eased.
    #[test]
    fn the_largest_district_rises_first_on_standing_footprints() {
        let mut files: Vec<(String, u64)> = (0..9).map(|i| (format!("big/f{i}.rs"), 900)).collect();
        files.extend((0..4).map(|i| (format!("mid/f{i}.rs"), 900)));
        files.extend([("small/a.rs".to_string(), 900), ("small/b.rs".to_string(), 900), ("root.rs".to_string(), 9)]);
        let atlas = plan(&files);
        let s = scene(&atlas, &[], 1.6, &View::default());
        let delays = s.rise_delays();
        let of = |dir: &str| {
            let at = |b: &Block| b.place.is_some_and(|p| atlas.places[p].id.starts_with(dir) && !atlas.places[p].group);
            s.blocks.iter().zip(&delays).filter(|(b, _)| at(b)).map(|(_, d)| *d).collect::<Vec<_>>()
        };
        assert!(of("big/").iter().all(|d| *d == 0.), "{:?}", of("big/"));
        assert!(of("mid/").iter().all(|d| *d > 0. && *d < STAGGER));
        assert!(of("small/").iter().all(|d| *d == STAGGER));
        assert_eq!(of("root.rs"), [0.]);
        for (b, d) in s.blocks.iter().zip(&delays) {
            assert_eq!(*d < 0., b.kind == Kind::Ground, "{b:?}");
            assert!(!matches!(b.kind, Kind::Plate(_)) || *d == 0., "{b:?}");
        }
        assert_eq!((risen(0., 0.), risen(1., STAGGER), risen(STAGGER, STAGGER)), (0., 1., 0.));
        assert!(risen(0.3, 0.) > 0.3, "eased out: fast first");
    }

    /// A rising box appears from the background over `APPEAR` from its own start; a standing
    /// one is whole from the start.
    #[test]
    fn a_rising_box_appears_over_its_first_share() {
        assert_eq!((appeared(0., 0.), appeared(APPEAR, 0.), appeared(1., STAGGER)), (0., 1., 1.));
        assert_eq!(appeared(STAGGER, STAGGER), 0.);
        assert_eq!(appeared(0., -1.), 1.);
        let half = appeared(APPEAR / 2., 0.);
        assert!((half - 0.5).abs() < 1e-6, "{half}");
    }

    /// An agent at a box floats at its beam's end; two at one box share it, fanned; one at
    /// none floats over the ground's leftmost corner in the picture, inside it.
    #[test]
    fn an_agent_floats_at_its_boxes_beam_and_one_at_none_hovers_over_the_city() {
        let s = scene(&many(), &[], 1.6, &View::default());
        let (a, b) = (s.blocks.len() - 1, s.blocks.len() - 5);
        let marks = s.marks(&[Some(a), None, Some(b), Some(a), None, Some(0)]);
        let end = |i: usize| {
            let camera = s.camera.unwrap();
            let roof = s.blocks[i].top();
            let end = s.agent_tip(i).unwrap();
            let (x, y) = camera.project(roof).unwrap();
            let (u, v) = camera.project(end).unwrap();
            let rise = ((u - x) * camera.aspect).hypot(v - y);
            assert!((rise - AGENT_SHARE).abs() < 0.001, "{rise}");
            end
        };
        assert_eq!((marks[0].over, marks[0].at, marks[0].fan), (Some(a), end(a), (0, 2)));
        assert_eq!((marks[3].over, marks[3].at, marks[3].fan), (Some(a), end(a), (1, 2)));
        assert_eq!((marks[2].at, marks[2].fan), (end(b), (0, 1)));
        // At none, and at the ground (no box of a file): hovering, three of them.
        let hover = marks[1].at;
        for (i, k) in [(1, 0), (4, 1), (5, 2)] {
            assert_eq!((marks[i].over, marks[i].at, marks[i].fan), (None, hover, (k, 3)), "{i}");
        }
        // Over the city's middle, as high as a beam, inside the picture.
        let camera = s.camera.unwrap();
        let (x, y) = camera.project(hover).unwrap();
        let (_, middle_y) = camera.project(camera.target).unwrap();
        assert!((x - 0.5).abs() < 0.01 && (MARGIN..middle_y).contains(&y), "{x} {y} {middle_y}");
        assert_eq!((hover[0], hover[2]), (camera.target[0], camera.target[2]));
    }

    #[test]
    fn framing_a_folder_uses_only_its_descendants() {
        let atlas = crate::atlas::atlas(&crate::atlas::repo(&[("a/b/x.rs".into(), 1), ("a/bb/y.rs".into(), 500)]));
        let s = scene(&atlas, &[], 1.6, &View::default());
        let view = s.folder_view(&atlas, "a/b", View::default()).unwrap();
        assert!(view.zoom < 1. && view.pan != [0., 0.]);
        let roof = s.folder_view(&atlas, "a/b/x.rs", View { yaw: 353., ..view }).unwrap();
        assert_eq!((roof.yaw, roof.pitch), (0., PITCH_RANGE.1));
        let lit = scene(&atlas, &[("a/b/x.rs", 0x00ff00)], 1.6, &View::default());
        assert_eq!(lit.folder_view(&atlas, "a/b/x.rs", view).unwrap().pitch, PITCH_RANGE.1);
        assert_eq!(s.folder_view(&atlas, "", view), Some(View::default()));
        assert_eq!(s.folder_view(&atlas, "unknown", view), None);
    }

    /// An agent's building goes to the place asked for, its card's room beside it, nearer but never past it.
    #[test]
    fn a_building_goes_where_its_card_has_room() {
        let atlas = crate::atlas::atlas(&crate::atlas::repo(&[("a/x.rs".into(), 900), ("b/y.rs".into(), 500)]));
        let turned = View { yaw: 30., ..View::default() };
        let s = scene(&atlas, &[], 1.6, &turned);
        let i = s.blocks.iter().position(|b| b.place.is_some_and(|i| atlas.places[i].id == "b/y.rs")).unwrap();
        for at in [[0.5, 0.5], [0.3, 0.5]] {
            let to = s.beside_view(i, turned, at).unwrap();
            assert_eq!((to.yaw, to.pitch, to.zoom), (turned.yaw, turned.pitch, BESIDE_ZOOM));
            let [x, _, z] = s.blocks[i].top();
            let (px, py) = s.fit.unwrap().camera(&to, 1.6).project([x, 0., z]).unwrap();
            assert!((px - at[0]).abs() < 0.01 && (py - at[1]).abs() < 0.01, "{px} {py}, not {at:?}");
        }
        let near = View { zoom: 0.2, ..turned };
        assert_eq!(s.beside_view(i, near, [0.5, 0.5]).unwrap().zoom, 0.2);
    }

    #[test]
    fn focus_fits_a_tall_roof_and_can_be_redirected_mid_turn() {
        let atlas = crate::atlas::atlas(&crate::atlas::repo(&[("a.rs".into(), 1), ("z.rs".into(), 100)]));
        let mut s = scene(&atlas, &[], 1.6, &View::default());
        let b = s.blocks.iter_mut().find(|b| b.place.is_some_and(|i| atlas.places[i].id == "a.rs")).unwrap();
        b.min = [0., 0., 0.];
        b.max = [0.02, 3.2, 0.02];
        let mut roof = *b;
        roof.min[1] = roof.max[1];
        let from = View { yaw: 353., ..View::default() };
        let to = s.folder_view(&atlas, "a.rs", from).unwrap();
        let camera = s.fit.unwrap().camera(&to, 1.6);
        let [_, _, w, h] = camera.bounds(&roof).unwrap();
        assert!(w * 1440. > 140. && h * 900. > 140.);
        let mut prev = from;
        for i in 1..=120 {
            let v = from.towards(to, i as f32 / 120.);
            assert!(v.sound() && (v.zoom / prev.zoom).ln().abs() < 0.09);
            assert!(((v.yaw - prev.yaw + 540.).rem_euclid(360.) - 180.).abs() < 0.2);
            assert_eq!(v.towards(from, 0.), v);
            prev = v;
        }
        assert_eq!(prev, to);
    }

    #[test]
    fn an_edits_rows_are_shared_as_its_lines_are() {
        let of = |added, removed| {
            let rows = row_kinds(Work::Edit { added, removed });
            let count = |kind| rows.iter().filter(|row| **row == kind).count();
            assert_eq!((rows[0], rows[ROWS - 1]), (None, None), "code either side");
            (count(Some(Status::Added)), count(Some(Status::Removed)))
        };
        assert_eq!(row_kinds(Work::Read { now: true }), [None; ROWS]);
        assert_eq!([of(0, 0), of(1, 0), of(0, 1), of(1, 1)], [(0, 0), (1, 0), (0, 1), (1, 1)]);
        assert_eq!([of(900, 0), of(0, 900), of(900, 1), of(1, 900)], [(4, 0), (0, 4), (3, 1), (1, 3)]);
    }

    #[test]
    fn a_worked_roof_has_rows_and_a_small_one_a_larger_page() {
        let mut s = scene(&many(), &[], 1.6, &View::default());
        let i = s.blocks.iter().position(|b| b.kind == Kind::Building).unwrap();
        assert_eq!(s.roof_rows(i), None, "not worked on");
        let (read, edit) = (row_kinds(Work::Read { now: true }), row_kinds(Work::Edit { added: 1, removed: 0 }));
        s.work_on(vec![(i, 1, read), (i, 2, edit), (i, 3, read)]);
        assert_eq!(s.worked, vec![(i, 2, edit)], "each block once, an edit's rows first");
        let b = s.blocks[i];
        let rows = s.roof_rows(i).unwrap();
        for row in rows {
            assert!(row.min[0] > b.min[0] && row.max[0] < b.max[0] && row.min[0] < row.max[0]);
            assert!(row.min[1] >= b.min[2] && row.max[1] <= b.max[2] && row.min[1] < row.max[1]);
        }
        let [min, max] = s.page(i).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(min[0], b.min[0]) && near(max[1], b.max[2]), "its roof");
        // An open one's lines are down the same page, whoever works on it.
        s.work_on(Vec::new());
        assert_eq!(s.page(i), None);
        let near_enough = FULL / s.roof_edges(i).unwrap().into_iter().fold(f32::MAX, f32::min);
        s.open = Some(Open { block: i, lines: Arc::new([]), height: near_enough * 1.01 });
        assert_eq!((s.opened(i), s.page(i).is_some()), (1., true));
        // Seen from the fitted view: its top away from the camera, its left on the left.
        let on = |u: f32, v: f32| {
            let [x, z] = s.on_page([[b.min[0], b.min[2]], [b.max[0], b.max[2]]], u, v);
            s.camera.unwrap().project([x, b.max[1], z]).unwrap()
        };
        assert!(on(0.5, 0.).1 < on(0.5, 1.).1 && on(0., 0.5).0 < on(1., 0.5).0);
        s.work_on(vec![(i, 2, edit)]);
        s.rows_room = 1.;
        let [min, max] = s.page(i).unwrap();
        assert!(min[0] < b.min[0] && max[1] > b.max[2] && near((min[0] + max[0]) / 2., b.top()[0]));
    }

    #[test]
    fn steep_views_keep_agents_near_their_roofs() {
        let mut s = scene(&many(), &[], 1.6, &View { pitch: 80., ..View::default() });
        let camera = s.camera.unwrap();
        for reach in [AGENT_SHARE, 56. / 240.] {
            s.agent_room = reach;
            for (i, b) in s.blocks.iter().enumerate().skip(1) {
                let (x, y) = camera.project(b.top()).unwrap();
                let (u, v) = camera.project(s.agent_tip(i).unwrap()).unwrap();
                assert!(((u - x) * camera.aspect).hypot(v - y) <= reach + 0.001);
            }
        }
    }

    /// The roofline is the highest edge of a top in the picture: a tower's at the back, not one's off
    /// the picture's side; none with the city out of it.
    #[test]
    fn the_roofline_is_the_highest_top_in_the_picture() {
        let mut s = scene(&many(), &[], 1.6, &View::default());
        let flat = s.roofline().unwrap();
        let camera = s.camera.unwrap();
        let shown = |b: &Block| camera.project(b.top()).unwrap().1;
        assert!(s.blocks.iter().filter(|b| b.kind != Kind::Ground).all(|b| flat < shown(b)), "{flat}");
        let tops = s.blocks.iter_mut().filter(|b| b.kind != Kind::Ground);
        let back = tops.min_by(|a, b| shown(a).total_cmp(&shown(b))).unwrap();
        back.max[1] += 0.3;
        let height = back.max[1];
        let top = shown(back);
        let tall = s.roofline().unwrap();
        assert!(tall < flat && (top - 0.05..top).contains(&tall), "{tall} {top} {flat}");
        // The same tower moved off the picture's side.
        let mut aside = s.clone();
        let tower = aside.blocks.iter_mut().find(|b| b.max[1] == height).unwrap();
        (tower.min[0], tower.max[0]) = (tower.min[0] + 9., tower.max[0] + 9.);
        assert!((aside.roofline().unwrap() - flat).abs() < 0.02);
        s.blocks.retain(|b| b.kind == Kind::Ground);
        assert_eq!(s.roofline(), None);
    }

    #[test]
    fn a_hovering_agent_stays_in_the_picture_under_any_camera() {
        let lifts = [LIFT_LOWEST, LIFT_MAX].map(|lift| View { lift, ..View::default() });
        let views =
            [View { zoom: 0.3, ..View::default() }, View { pitch: 80., ..View::default() }].into_iter().chain(lifts);
        let panned = View { pan: [3., -2.], yaw: 70., lift: 0.3, ..View::default() };
        for view in [View::default(), panned].into_iter().chain(views) {
            let s = scene(&many(), &[], 1.6, &view);
            let (x, y) = s.camera.unwrap().project(s.marks(&[None])[0].at).unwrap();
            assert!((x - 0.5).abs() < 0.01 && (MARGIN - 1e-3..=1.).contains(&y), "{view:?}: {x} {y}");
        }
    }

    #[test]
    fn every_box_is_in_the_picture_at_any_shape() {
        let atlas = many();
        for aspect in [0.02, 0.5, 1., 1.6, 3., 40.] {
            let s = scene(&atlas, &[], aspect, &View::default());
            let camera = s.camera.unwrap();
            for block in &s.blocks {
                let [x, y, w, h] = camera.bounds(block).unwrap();
                assert!(x >= 0. && y >= 0. && x + w <= 1. && y + h <= 1., "{aspect}: {block:?}");
            }
        }
    }

    #[test]
    fn the_projection_agrees_with_the_camera() {
        let s = scene(&many(), &[], 1.6, &View::default());
        let camera = s.camera.unwrap();
        // The target is `LOWER` below the picture's centre; a point nearer the camera is lower in it.
        let (x, y) = camera.project(camera.target).unwrap();
        assert!((x - 0.5).abs() < 1e-4 && (y - 0.5 - LOWER).abs() < 1e-4, "{x} {y}");
        let near: [f32; 3] = std::array::from_fn(|i| camera.target[i] + (camera.eye[i] - camera.target[i]) * 0.1);
        let near = [near[0], 0., near[2]];
        assert!(camera.project(near).unwrap().1 > 0.5);
        assert!(camera.project(sub(camera.eye, sub(camera.target, camera.eye))).is_none(), "behind it");
    }

    /// A camera move lays nothing out again: every view of one layout has its boxes, the
    /// fitted one cut down only where they hide a lit building; and it is the scene `scene`
    /// makes for that view.
    #[test]
    fn a_camera_move_rebuilds_no_blocks() {
        let atlas = many();
        let lit_id = atlas.places.iter().rev().find(|p| !p.group).unwrap().id.clone();
        let lit = [(lit_id.as_str(), 0xff0000)];
        let laid = layout(&atlas, &lit, 1.4, LOWER);
        let turned = View::default().orbited(50., -10.).zoomed(0.5, [0.1, 0., 0.]);
        let (a, b) = (laid.scene(&turned), laid.scene(&View::default().panned(0.2, 0.1, 0.)));
        assert_eq!((&a.blocks, &b.blocks), (&laid.blocks, &laid.blocks));
        assert!(a.camera != b.camera);
        assert_eq!(laid.scene(&turned), scene(&atlas, &lit, 1.4, &turned));
        let fitted = laid.scene(&View::default());
        assert_eq!(fitted, scene(&atlas, &lit, 1.4, &View::default()));
        for (cut, whole) in fitted.blocks.iter().zip(&laid.blocks) {
            assert!(cut.max[1] <= whole.max[1] && cut.min == whole.min && cut.kind == whole.kind);
        }
    }

    /// With room kept over the top (a tall tab's hints) and bottom (the new-task box), the fitted
    /// city stands between them, whole: the picture, its grid, still takes all of the floor.
    #[test]
    fn a_close_city_is_nearer_and_whole_whichever_way_it_turns() {
        // A lone tower fills the box round it: nothing to gain, nothing cut off.
        let mut one = plan(&[("only.rs".into(), 9_000)]);
        one.places.iter_mut().for_each(|place| place.height = Some(1.));
        for (atlas, aspect) in [(&many(), 16. / 9.), (&many(), 1.6), (&one, 1.6), (&many(), 0.7)] {
            let laid = layout(atlas, &[], aspect, -0.05);
            let far = laid.fit.unwrap().distance;
            let close = laid.close();
            let near = close.fit.unwrap().distance;
            assert!(atlas.places.len() < 9 || near < far, "{near} of {far}");
            for yaw in 0..36 {
                let s = close.scene(&View::default().orbited(yaw as f32 * 10., 0.));
                for b in &s.blocks {
                    let [x, y, w, h] = s.camera.unwrap().bounds(b).unwrap();
                    assert!(x > 0. && y > 0. && x + w < 1. && y + h < 1., "{yaw}: {x} {y} {w} {h}");
                }
            }
        }
    }

    #[test]
    fn the_fitted_city_keeps_clear_of_its_room() {
        // A wide tab over the box; tall panes under their hints (0.55 of the height), with the
        // box or not; a short tab whose box takes more than half; more room asked than there is.
        let cases = [(1.4, 0., 0.15), (0.6, 0.55, 0.), (0.6, 0.55, 0.15), (2.6, 0., 0.55), (0.6, 0.7, 0.4)];
        for (aspect, head, foot) in cases {
            let middle = 0.5 + if foot > 0. { FOOT_LOWER } else { LOWER };
            let (lower, room) = framed(middle, head, foot);
            assert!(room[0] + room[1] <= 0.8 + 1e-6 && room[0] == head.min(0.8), "{room:?}");
            let s = layout_over(&many(), &[], aspect, lower, room).scene(&View::default());
            let camera = s.camera.unwrap();
            let (_, y) = camera.project(camera.target).unwrap();
            assert!((y - (room[0] + middle * (1. - room[0] - room[1]))).abs() < 1e-4, "{room:?}: {y}");
            for b in &s.blocks {
                let [x, y, w, h] = camera.bounds(b).unwrap();
                assert!(x >= MARGIN - 1e-3 && x + w <= 1. - MARGIN + 1e-3, "{room:?}: {b:?}");
                assert!(y >= MARGIN + room[0] - 1e-3 && y + h <= 1. - MARGIN - room[1] + 1e-3, "{room:?}: {b:?}");
            }
        }
    }

    /// The fitted city sits below the picture's middle and whole, at CI's window and a larger
    /// one, small and large; centred with no shift. The user's view keeps the shift.
    #[test]
    fn the_fitted_city_sits_below_the_middle_and_whole() {
        let small = city(&[("a/x.rs", 900), ("a/y.rs", 4000), ("b/z.rs", 300), ("r.md", 2000)]);
        // CI's 1024×674 window and 1400×900, less the sidebar and bars: about 1.1 and 1.4 wide.
        for (atlas, aspect) in [&small, &many()].into_iter().flat_map(|a| [(a, 1.1), (a, 1.4), (a, 1.6)]) {
            for lower in [0., LOWER, 0.2] {
                let s = scene_lowered(atlas, &[], aspect, &View::default(), lower);
                let camera = s.camera.unwrap();
                let (_, y) = camera.project(camera.target).unwrap();
                assert!((y - 0.5 - lower).abs() < 1e-4, "{aspect} {lower}: {y}");
                for b in &s.blocks {
                    let [x, y, w, h] = camera.bounds(b).unwrap();
                    let inside = |v: f32| (MARGIN - 1e-3..=1. - MARGIN + 1e-3).contains(&v);
                    assert!(inside(x) && inside(y) && inside(x + w) && inside(y + h), "{aspect} {lower}: {b:?}");
                }
            }
        }
        let turned = View::default().orbited(40., -10.);
        let camera = scene(&small, &[], 1.4, &turned).camera.unwrap();
        assert!((camera.project(camera.target).unwrap().1 - 0.5 - LOWER).abs() < 1e-4);
    }

    #[test]
    fn a_lit_building_is_coloured_and_stands_above_every_terrace() {
        let atlas = many();
        let id = atlas.places.iter().find(|p| !p.group && p.depth == 3).unwrap().id.clone();
        let s = scene(&atlas, &[(&id, 0xff6467)], 1.6, &View::default());
        let lit: Vec<&Block> = s.blocks.iter().filter(|b| b.kind == Kind::Lit(0xff6467)).collect();
        assert_eq!(lit.len(), 1);
        let highest = s.blocks.iter().filter(|b| matches!(b.kind, Kind::Plate(_))).map(|b| b.max[1]).fold(0., f32::max);
        assert!(lit[0].max[1] >= highest + LIT_ABOVE - 1e-6);
        assert_eq!(s.blocks.iter().filter(|b| matches!(b.kind, Kind::Lit(_))).count(), 1);
    }

    /// The camera sees every lit building's top: nothing else stands in the line to it.
    #[test]
    fn a_lit_building_is_never_hidden() {
        let atlas = many();
        let leaves: Vec<&str> = atlas.places.iter().filter(|p| !p.group).map(|p| p.id.as_str()).collect();
        let mut cut = 0;
        for aspect in [0.6, 1.6] {
            for (i, id) in leaves.iter().enumerate().step_by(7) {
                // One lit, then two: far apart, and neighbours (one may stand in front of the other).
                let (far, next) = (leaves[(i + 40) % leaves.len()], leaves[(i + 1) % leaves.len()]);
                for lit in [vec![(*id, 1)], vec![(*id, 1), (far, 2)], vec![(*id, 1), (next, 2)]] {
                    let plain = scene(&atlas, &[], aspect, &View::default());
                    let s = scene(&atlas, &lit, aspect, &View::default());
                    let eye = s.camera.unwrap().eye;
                    for to in s.blocks.iter().filter(|b| matches!(b.kind, Kind::Lit(_))).map(Block::top) {
                        let over: Vec<&Block> =
                            s.blocks.iter().filter(|b| b.crossed(eye, to).is_some_and(|(_, t)| t < 0.999)).collect();
                        assert!(over.is_empty(), "{id}: {over:?}");
                    }
                    cut += plain.blocks.iter().zip(&s.blocks).filter(|(a, b)| a.max[1] > b.max[1] + 1e-6).count();
                }
            }
        }
        // Some building somewhere was in the way and cut down: the test reaches the rule.
        assert!(cut > 0);
    }

    #[test]
    fn no_camera_for_a_picture_of_no_width() {
        assert!(scene(&Atlas::default(), &[], 1.6, &View::default()).camera.is_some(), "the ground alone");
        assert!(scene(&many(), &[], 0., &View::default()).camera.is_none());
    }

    /// A view stays in its clamps however far it is turned, moved or zoomed, and a view of no
    /// number is the fitted one's.
    #[test]
    fn a_view_stays_in_its_clamps() {
        let v = View::default().orbited(1000., 500.);
        assert_eq!((v.pitch, (v.yaw - (YAW + 1000.).rem_euclid(360.)).abs() < 1e-3), (PITCH_RANGE.1, true));
        assert_eq!(View::default().orbited(0., -500.).pitch, PITCH_RANGE.0);
        assert_eq!(View::default().zoomed(1e-6, [0., 0., 0.]).zoom, ZOOM_RANGE.0);
        assert_eq!(View::default().zoomed(1e6, [0., 0., 0.]).zoom, ZOOM_RANGE.1);
        let far = View::default().panned(9., -9., 9.).pan;
        assert!((far[0].hypot(far[1]) - (WIDE / 2.).hypot(0.5)).abs() < 1e-3, "{far:?}");
        assert_eq!(View { zoom: 0.5, ..View::default() }.panned(9., -9., 9.).pan, [WIDE / 2., -0.5]);
        assert_eq!(View::default().panned(0., 0., -9.).lift, LIFT_LOWEST);
        let nan = View {
            yaw: f32::NAN,
            pitch: f32::INFINITY,
            zoom: f32::NAN,
            pan: [f32::NAN, 0.5],
            elevation: f32::NAN,
            lift: f32::NAN,
        };
        assert_eq!(nan.clamped(), View { pan: [0., 0.5], ..View::default() });
        for v in [View::default(), v, nan.clamped(), View::default().zoomed(0.3, [0.2, 0., 0.1])] {
            assert!(v.sound(), "{v:?}");
        }
    }

    /// Zooming about a point keeps it where it was in the picture; panning by the ground's
    /// difference under two points moves the city as far.
    #[test]
    fn a_zoom_keeps_its_point_and_a_pan_follows_the_ground() {
        let s = scene(&many(), &[], 1.6, &View::default());
        let fit = s.fit.unwrap();
        let before = fit.camera(&View::default(), 1.6);
        let at = before.ground(0.3, 0.6).unwrap();
        let about = [at[0] - fit.target[0], 0., at[1] - fit.target[2]];
        let near = View::default().zoomed(0.5, about);
        let after = fit.camera(&near, 1.6);
        let (x, y) = after.project([at[0], 0., at[1]]).unwrap();
        assert!((x - 0.3).abs() < 1e-3 && (y - 0.6).abs() < 1e-3, "{x} {y}");
        // The ground under 0.3 moved to 0.5: the city follows the pointer.
        let to = before.ground(0.5, 0.6).unwrap();
        let moved = View::default().panned(at[0] - to[0], at[1] - to[1], 0.);
        let (x, y) = fit.camera(&moved, 1.6).project([at[0], 0., at[1]]).unwrap();
        assert!((x - 0.5).abs() < 1e-3 && (y - 0.6).abs() < 1e-3, "{x} {y}");
    }

    /// All the way in over a tall building's roof: that point of it stays under the pointer, seen from
    /// outside. Out again: the fitted view.
    #[test]
    fn a_zoom_over_a_roof_goes_to_the_roof() {
        let s = scene(&many(), &[], 1.6, &View::default());
        let fit = s.fit.unwrap();
        let tall = (s.blocks.iter().enumerate().filter(|(i, b)| {
            b.place.is_some() && s.camera.unwrap().project(b.top()).and_then(|(x, y)| s.hit(x, y)) == Some(*i)
        }))
        .max_by(|a, b| a.1.max[1].total_cmp(&b.1.max[1]))
        .unwrap()
        .0;
        let (x, y) = s.camera.unwrap().project(s.blocks[tall].top()).unwrap();
        let mut view = View::default();
        for _ in 0..200 {
            let (i, at) = s.struck(&fit.camera(&view, 1.6), x, y).unwrap();
            assert_eq!(i, tall, "{view:?}");
            view = view.zoomed(0.97, [at[0] - fit.target[0], at[1], at[2] - fit.target[2]]);
        }
        assert!(view.zoom < ZOOM_RANGE.0 && view.elevation > 0., "{view:?}");
        assert_eq!(view.zoomed(1e6, [0.; 3]), View::default());
    }

    /// In at one point and out at another: the whole city again, on its middle.
    #[test]
    fn zoomed_all_the_way_out_the_city_is_on_its_middle_again() {
        let near = View::default().zoomed(0.3, [0.6, 0., -0.4]);
        let half = near.zoomed(1.5, [-0.7, 0., 0.4]);
        assert!(half.pan[0] > 0. && half.pan[0] < near.pan[0], "on its way: {half:?}");
        assert_eq!(half.zoomed(9., [-0.7, 0., 0.4]), View::default());
        // Panned with all of it in view (or kept so by an older build): out centres it too.
        assert_eq!(View::default().panned(0.3, 0.2, 0.).zoomed(1.1, [0.5, 0., 0.]), View::default());
    }

    /// The whole city turns in place wherever it was panned, an agent with no file over its
    /// middle; near, the point looked at stays.
    #[test]
    fn a_panned_city_turns_about_its_own_middle() {
        let fit = scene(&many(), &[], 1.6, &View::default()).fit.unwrap();
        let at = |view: &View, p| fit.camera(view, 1.6).project(p).unwrap();
        let panned = View::default().panned(0.3, -0.2, 0.);
        let (x0, y0) = at(&panned, fit.target);
        assert!((x0 - 0.5).abs() > 0.05, "off the picture's middle: {x0}");
        for yaw in [30., 90., 200.] {
            let turned = panned.orbited(yaw, 0.);
            let (x, y) = at(&turned, fit.target);
            assert!((x - x0).abs() < 1e-3 && (y - y0).abs() < 1e-3, "{yaw}: {x} {y}, was {x0} {y0}");
            let agent = scene(&many(), &[], 1.6, &turned).marks(&[None])[0].at;
            assert_eq!([agent[0], agent[2]], [fit.target[0], fit.target[2]], "{yaw}");
        }
        // Panned as far as it goes: there and back, in a drag's small steps, it keeps its pan.
        let far = View::default().panned(WIDE / 2., 0., 0.);
        let there = (0..90).fold(far, |v, _| v.orbited(1., 0.));
        let back = (0..90).fold(there, |v, _| v.orbited(-1., 0.));
        assert!(
            (there.pan[1] + WIDE / 2.).abs() < 1e-3 && (back.pan[0] - WIDE / 2.).abs() < 1e-3,
            "{there:?} {back:?}"
        );
        let near = View::default().zoomed(0.4, [0.3, 0., 0.2]);
        assert_eq!(near.orbited(90., 0.).pan, near.pan);
    }

    /// A lift slides the whole picture straight up by its share of the height, the perspective
    /// kept; a zoom about a point keeps that point with a lift too, and the ground under the
    /// pointer is the lifted picture's.
    #[test]
    fn a_lift_slides_the_picture_up_and_keeps_zoom_and_ground() {
        let s = scene(&many(), &[], 1.6, &View::default());
        let fit = s.fit.unwrap();
        let lifted = View::default().panned(0., 0., 0.25);
        let (before, after) = (fit.camera(&View::default(), 1.6), fit.camera(&lifted, 1.6));
        for p in [[0.1, 0., 0.2], [1.2, 0.1, 0.8], fit.target] {
            let ((x0, y0), (x1, y1)) = (before.project(p).unwrap(), after.project(p).unwrap());
            assert!((x1 - x0).abs() < 1e-4 && (y0 - y1 - 0.25).abs() < 1e-4, "{p:?}: {y0} {y1}");
        }
        let at = after.ground(0.3, 0.4).unwrap();
        let (x, y) = after.project([at[0], 0., at[1]]).unwrap();
        assert!((x - 0.3).abs() < 1e-3 && (y - 0.4).abs() < 1e-3, "{x} {y}");
        let near = lifted.zoomed(0.5, [at[0] - fit.target[0], 0., at[1] - fit.target[2]]);
        let (x, y) = fit.camera(&near, 1.6).project([at[0], 0., at[1]]).unwrap();
        assert!((x - 0.3).abs() < 1e-3 && (y - 0.4).abs() < 1e-3, "{x} {y}");
    }

    /// At either lift, with the city framed high or low (`developer.city_frame`), the point looked
    /// at stays in the picture.
    #[test]
    fn a_lift_keeps_the_point_looked_at_in_the_picture() {
        let fit = scene(&many(), &[], 1.6, &View::default()).fit.unwrap();
        for (lower, lift) in [(-0.2, LIFT_MAX), (0.3, LIFT_LOWEST), (LOWER, LIFT_MAX), (LOWER, LIFT_LOWEST)] {
            let camera = Fit { lower, ..fit }.camera(&View { lift, ..View::default() }, 1.6);
            let (_, y) = camera.project(camera.target).unwrap();
            assert!((MARGIN - 1e-4..=1. - MARGIN + 1e-4).contains(&y), "{lower} {lift}: {y}");
        }
    }

    /// A rising city's camera starts at its ground's fit, the grid's while the folder was read
    /// (an empty plan's), and ends at its own: nearer at first, never past it.
    #[test]
    fn a_rising_citys_camera_eases_from_the_grids_to_its_own() {
        // Few files: tall towers (`TOWER`), in a narrow place.
        let few = city(&[("a/x.rs", 900), ("a/y.rs", 120_000), ("b/z.rs", 60_000), ("r.md", 2000)]);
        let laid = layout(&few, &[], 1.1, LOWER);
        let grid = layout(&Atlas::default(), &[], 1.1, LOWER).scene(&View::default()).fit.unwrap();
        let own = laid.scene(&View::default()).fit.unwrap();
        let at = |t: f32| laid.rising(&View::default(), t).fit.unwrap();
        assert!(
            grid.distance < own.distance,
            "towers need the camera further back: {} {}",
            grid.distance,
            own.distance
        );
        assert!((at(0.).distance - grid.distance).abs() < 1e-5 && at(0.).target == grid.target);
        assert_eq!(at(1.), own);
        let mid = at(0.3).distance;
        assert!(mid > grid.distance && mid < own.distance && mid > (grid.distance + own.distance) / 2., "eased out");
        // Every box as it stands partway up (`risen_span`) is in the picture: the camera is back in time.
        let scene = laid.scene(&View::default());
        let delays = scene.rise_delays();
        for t in [0.05, 0.1, 0.2, 0.3, 0.5, 0.7, 0.9] {
            let camera = laid.rising(&View::default(), t).camera.unwrap();
            for (b, delay) in scene.blocks.iter().zip(&delays) {
                let [lo, hi] = risen_span(b.min[1], b.max[1], rise_base(b.kind, b.min[1]), *delay, t);
                for (x, z) in [(b.min[0], b.min[2]), (b.max[0], b.max[2]), (b.min[0], b.max[2]), (b.max[0], b.min[2])] {
                    for y in [lo, hi] {
                        let (px, py) = camera.project([x, y, z]).unwrap();
                        assert!((0. ..=1.).contains(&px) && (0. ..=1.).contains(&py), "{t}: {b:?} at {px} {py}");
                    }
                }
            }
        }
    }

    /// Partway up, a district stands on its parent as it is then, and a building on its district:
    /// nothing floats.
    #[test]
    fn nothing_floats_while_a_city_rises() {
        let files: Vec<(String, u64)> =
            ["a/b/c/x.rs", "a/b/c/y.rs", "a/b/d/z.rs", "a/b/d/w.rs", "a/e/v.rs", "a/e/u.rs", "f/t.rs", "f/s.rs"]
                .iter()
                .map(|p| (p.to_string(), 30_000))
                .collect();
        let scene = scene(&plan(&files), &[], 1.6, &View::default());
        let delays = scene.rise_delays();
        let span = |i: usize, t: f32| {
            let b = &scene.blocks[i];
            risen_span(b.min[1], b.max[1], rise_base(b.kind, b.min[1]), delays[i], t)
        };
        let over = |a: &Block, b: &Block| {
            a.min[0] >= b.min[0] && a.max[0] <= b.max[0] && a.min[2] >= b.min[2] && a.max[2] <= b.max[2]
        };
        let mut pairs = 0;
        for (i, a) in scene.blocks.iter().enumerate().filter(|(_, b)| b.kind != Kind::Ground) {
            // What it stands on: the box under it whose top is its floor.
            let under = scene
                .blocks
                .iter()
                .position(|b| matches!(b.kind, Kind::Plate(_)) && b.max[1] == a.min[1] && over(a, b));
            let Some(j) = under else { continue };
            pairs += 1;
            for t in [0.05, 0.2, 0.4, 0.7, 1.] {
                assert!((span(i, t)[0] - span(j, t)[1]).abs() < 1e-5, "{t}: {a:?} on {:?}", scene.blocks[j]);
            }
        }
        assert!(pairs > 4, "districts on districts and buildings on them: {pairs}");
    }

    /// At the lowest lift the picture is as low as it goes: a drag back up moves it at once.
    #[test]
    fn a_drag_back_from_the_lowest_lift_moves_the_picture() {
        let fit = scene(&many(), &[], 1.6, &View::default()).fit.unwrap();
        let y = |view: View| {
            let camera = fit.camera(&view, 1.6);
            camera.project(camera.target).unwrap().1
        };
        let lowest = View::default().panned(0., 0., -9.);
        assert!(y(lowest.panned(0., 0., -0.1)) == y(lowest), "already as low as it goes");
        assert!(y(lowest.panned(0., 0., 0.05)) < y(lowest) - 0.04, "the drag back moves it");
    }

    /// Framed low (a tall pane) or high (`developer.city_frame`), a drag past either end and back
    /// moves the picture at its first step; so does a view kept from a place framed otherwise.
    #[test]
    fn a_drag_back_moves_the_picture_wherever_the_city_is_framed() {
        let fit = scene(&many(), &[], 1.6, &View::default()).fit.unwrap();
        for lower in [-0.2, 0., LOWER, 0.279, 0.4] {
            let y = |view: View| {
                let camera = Fit { lower, ..fit }.camera(&view, 1.6);
                camera.project(camera.target).unwrap().1
            };
            let drag = |view: View, up: f32| view.held(lower).panned(0., 0., up).held(lower);
            for (past, back) in [(-0.1, 0.02), (0.1, -0.02)] {
                let end = (0..12).fold(View::default(), |view, _| drag(view, past));
                assert!(end.sound(), "{lower}: {end:?}");
                let moved = y(end) - y(drag(end, back));
                assert!((moved - back).abs() < 1e-3, "{lower} {past}: {moved}");
            }
            let kept = View { lift: LIFT_LOWEST, ..View::default() };
            assert!((y(kept) - y(drag(kept, 0.02)) - 0.02).abs() < 1e-3, "{lower}: a kept view");
        }
    }

    /// The hit test holds from any view; a view the user moved cuts no building down.
    #[test]
    fn a_turned_view_hits_what_it_draws_and_cuts_nothing() {
        let atlas = many();
        let id = atlas.places.iter().find(|p| !p.group && p.depth == 3).unwrap().id.clone();
        let turned = View::default().orbited(120., 15.).zoomed(0.4, [0.1, 0., 0.]);
        let s = scene(&atlas, &[(&id, 1)], 1.6, &turned);
        let camera = s.camera.unwrap();
        let mut hit = 0;
        for b in s.blocks.iter().filter(|b| b.kind == Kind::Building) {
            let Some((x, y)) = camera.project(b.top()).filter(|(x, y)| (0.0..1.).contains(x) && (0.0..1.).contains(y))
            else {
                continue;
            };
            hit += usize::from(s.hit(x, y).map(|i| &s.blocks[i]) == Some(b));
        }
        assert!(hit > 10, "{hit}");
        let plain = scene(&atlas, &[], 1.6, &turned);
        let cut = plain.blocks.iter().zip(&s.blocks).filter(|(a, b)| b.kind == Kind::Building && a.max[1] > b.max[1]);
        assert_eq!(cut.count(), 0);
        // A lift alone moves no eye: what the fitted view cuts for a lit file, it cuts.
        let (fitted, lifted) = (View::default(), View { lift: 0.3, ..View::default() });
        let cuts = |id: &str| {
            let fitted = scene(&atlas, &[(id, 1)], 1.6, &fitted).blocks;
            // Moved a hair, it cuts nothing: any difference is the fitted view's cut.
            let moved = View { pan: [1e-4, 0.], ..View::default() };
            (fitted != scene(&atlas, &[(id, 1)], 1.6, &moved).blocks).then_some(fitted)
        };
        let (id, cut) = (atlas.places.iter().filter(|p| !p.group))
            .find_map(|p| Some((p.id.clone(), cuts(&p.id)?)))
            .expect("a lit file the fitted view cuts for");
        assert_eq!(scene(&atlas, &[(&id, 1)], 1.6, &lifted).blocks, cut);
    }
}
