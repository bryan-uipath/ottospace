//! Boxes on a ground and the camera that looks at them: what the code city's scene (`scene`) and any
//! other picture of boxes share. No folder, file or colour here. The ground is `WIDE` by 1: x across it,
//! z into it, y up.

/// The plan is this much wider than deep, as the atlas cuts it.
pub const WIDE: f32 = 1.6;
/// The camera looks down this much (degrees) and from this side of the plan (degrees from its
/// front, toward its left), with this vertical field of view.
const PITCH: f32 = 38.;
pub(crate) const YAW: f32 = 34.;
const FOV: f32 = 30.;
/// Room kept round the city in the picture, a share of each side.
pub(crate) const MARGIN: f32 = 0.04;
/// The camera's shift stops here, up or down: the point looked at stays in the picture.
const SHIFT_MOST: f32 = 0.5 - MARGIN;
/// The fitted city's middle sits this far below the picture's (a share of its height: 0.66 of the
/// way down), so the room over it holds the sky, beams, names and agents' icons.
pub const LOWER: f32 = 0.16;
/// Over the new-task box's room, the city sits lower in what is left (0.72 of the way down): its
/// front's names hang into that room, not off the picture.
pub const FOOT_LOWER: f32 = 0.22;

/// A box standing on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Solid {
    /// The middle of its top: what of a lit building must be seen, where a beacon stands.
    pub fn top(&self) -> [f32; 3] {
        [(self.min[0] + self.max[0]) / 2., self.max[1], (self.min[2] + self.max[2]) / 2.]
    }

    pub(crate) fn corners(self) -> impl Iterator<Item = [f32; 3]> + Clone {
        (0..8).map(move |i| {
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
pub(crate) const WHOLE: f32 = 0.95;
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

    pub(crate) fn nearest(&self) -> f32 {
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

    /// The fitted view of what `all` bounds in a picture `aspect` wide to 1 tall: looking down `PITCH` from
    /// `YAW` off the plan's front, as near as leaves `MARGIN` round it, and `room` (shares of
    /// the height) clear over the top and bottom: a tall tab's hints, the new-task box.
    pub(crate) fn around(all: Solid, aspect: f32, lower: f32, [head, foot]: [f32; 2]) -> Option<Fit> {
        if aspect.is_nan() || aspect <= 0. {
            return None;
        }
        let (lo, hi) = (all.min, all.max);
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

    /// The fitted view from straight above of what `all` bounds, in a picture `aspect` wide to 1 tall.
    pub(crate) fn above(all: Solid, aspect: f32, lower: f32) -> Option<Fit> {
        if aspect.is_nan() || aspect <= 0. {
            return None;
        }
        let (lo, hi) = (all.min, all.max);
        let half = ((hi[2] - lo[2]) / 2.).max((hi[0] - lo[0]) / 2. / aspect);
        let distance = hi[1] + half / (1. - 2. * MARGIN) / (FOV.to_radians() / 2.).tan();
        Some(Fit { distance, target: [(lo[0] + hi[0]) / 2., 0., (lo[2] + hi[2]) / 2.], lower })
    }

    /// `self` at the least distance from which every one of `corners` is inside its margins, at each of
    /// 24 turns all round. A corner's place in the picture is over its depth, so each asks one distance.
    pub(crate) fn closest(
        self,
        corners: impl Iterator<Item = [f32; 3]> + Clone,
        aspect: f32,
        [head, foot]: [f32; 2],
    ) -> Option<Fit> {
        let tall = 1. / (FOV.to_radians() / 2.).tan();
        let mut distance = 0f32;
        for turn in 0..24 {
            let camera = self.camera(&View { yaw: YAW + turn as f32 * 15., ..View::default() }, aspect);
            let (right, up, forward) = camera.axes();
            // How far from the middle a corner may be, as shares of half the picture: down, up.
            let end = |y: f32| 1. - 2. * y + 2. * camera.shift;
            let (down, above) = (end(1. - MARGIN - foot), end(MARGIN + head));
            if down >= 0. || above <= 0. {
                return None;
            }
            for p in corners.clone() {
                let p = sub(p, self.target);
                let (x, y) = (tall / aspect * dot(p, right).abs() / (1. - 2. * MARGIN), tall * dot(p, up));
                let depth = x.max(y / if y > 0. { above } else { down });
                distance = distance.max(depth - dot(p, forward));
            }
        }
        (distance > 0.).then_some(Fit { distance, ..self })
    }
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
    pub fn bounds(&self, block: impl Into<Solid>) -> Option<[f32; 4]> {
        self.bounds_of(&self.matrix(), block.into().corners())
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

/// How far below the picture's middle the city's is (`lower`), its middle `middle` of the way
/// down the room between `head` and `foot` (shares of the height kept clear), and that room. Both
/// together keep at most 0.8, the head first: the city always has somewhere to stand.
pub fn framed(middle: f32, head: f32, foot: f32) -> (f32, [f32; 2]) {
    let head = head.clamp(0., 0.8);
    let foot = foot.clamp(0., 0.8 - head);
    (head + middle * (1. - head - foot) - 0.5, [head, foot])
}
