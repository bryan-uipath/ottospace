//! The code city's picture: the core's scene (`ottospace_core::scene`) rendered offscreen on
//! the GPU (wgpu, whichever backend the platform has), with a depth buffer, 4× multisampling, a
//! light from above, edge lines and fog into the background, then read back as BGRA for GPUI to
//! paint. Run
//! on a thread of its own; a still picture, made again only when the scene or its size changes.

use std::collections::HashMap;

use ottospace_core::city_layers::Rest;
use ottospace_core::ranges::{At, Bar, TURNS, Tone};
use ottospace_core::scene::{Block, Camera, Kind, Layer, ROWS, Row, RowOf, Scene};
use ottospace_core::theme::{self, Token};

use crate::city_text::{self, Label, Text};

/// The picture, `width` × `height` pixels, BGRA, rows packed.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Microseconds the GPU took (drawn and copied to the read buffer, waited on), then the copy
    /// out of it into `bgra`.
    pub gpu_us: u64,
    pub copy_us: u64,
    /// Before the GPU: its boxes, buffers and textures made.
    pub prep_us: u64,
    /// Of it: the boxes' instances ordered and placed, and textures and buffers made.
    pub boxes_us: u64,
    pub alloc_us: u64,
}

const SAMPLES: u32 = 4;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Per box: its corners (min, max), its top's colour, 1 if it glows (lit), its edges' colour,
/// when it starts to rise (`Scene::rise_delays`; below 0: it stands from the start), how bright
/// its sides' edges are, a share of its top's, how opaque its faces are, and the floor it rises
/// from (a stratum's is its building's), then its roof cap's colour and height (0: none).
const STRIDE: u64 = 21 * 4;
/// How opaque a glass building's faces are (the original city's are 0.92; the owner asked for a
/// little more see-through): its edges are whole.
const GLASS: f32 = 0.8;
/// An unchanged building under the changes layer (`review`): glass this see-through, its colours
/// most of the way to the ground's, so the changed ones stand out.
const DIMMED_GLASS: f32 = 0.35;
/// One the change leaves alone, as the user picked (`city_layers::Rest`). Below `Glass` its edges fade too
/// (`fs`): whole, a thousand of them hide what changed.
fn rest_glass(rest: Rest) -> f32 {
    match rest {
        Rest::Solid => 1.,
        Rest::Glass => DIMMED_GLASS,
        Rest::Faint => 0.1,
        Rest::Outlines => 0.,
    }
}
/// The ground's grid, drawn in place of the ground: a line each this many plan units (the plan is
/// 1 deep: 8 cells), in the empty place's lattice's colour, this opaque near the camera.
const CELL: f32 = 0.125;
const GRID_ALPHA: f32 = 0.55;

const SHADER: &str = r#"
struct Frame { matrix: mat4x4<f32>, eye: vec4<f32>, fog: vec4<f32>, background: vec4<f32>, light: vec4<f32>, grid: vec4<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
// `scene::STAGGER`, written in at start.
const STAGGER: f32 = {STAGGER};
// `scene::APPEAR`, written in at start.
const APPEAR: f32 = {APPEAR};

struct Out {
    @builtin(position) at: vec4<f32>,
    @location(0) colour: vec3<f32>,
    @location(1) world: vec3<f32>,
    @location(2) lit: f32,
    @location(3) @interpolate(flat) lo: vec3<f32>,
    @location(4) @interpolate(flat) hi: vec3<f32>,
    @location(5) @interpolate(flat) edge: vec3<f32>,
    // The axis the face is across: 0 x, 1 y, 2 z.
    @location(6) @interpolate(flat) axis: u32,
    @location(7) @interpolate(flat) sides: f32,
    @location(8) @interpolate(flat) alpha: f32,
    @location(9) @interpolate(flat) cap: vec4<f32>,
    @location(10) @interpolate(flat) appear: f32,
};

// A cube's 36 corners (two triangles a face) and each face's normal: -x, +x, -y, +y, -z, +z.
const CORNERS = array<vec3<f32>, 8>(
    vec3(0., 0., 0.), vec3(1., 0., 0.), vec3(0., 1., 0.), vec3(1., 1., 0.),
    vec3(0., 0., 1.), vec3(1., 0., 1.), vec3(0., 1., 1.), vec3(1., 1., 1.),
);
const FACES = array<u32, 36>(
    0u, 4u, 6u, 0u, 6u, 2u,   1u, 3u, 7u, 1u, 7u, 5u,
    0u, 1u, 5u, 0u, 5u, 4u,   2u, 6u, 7u, 2u, 7u, 3u,
    0u, 2u, 3u, 0u, 3u, 1u,   4u, 5u, 7u, 4u, 7u, 6u,
);
const NORMALS = array<vec3<f32>, 6>(
    vec3(-1., 0., 0.), vec3(1., 0., 0.), vec3(0., -1., 0.), vec3(0., 1., 0.), vec3(0., 0., -1.), vec3(0., 0., 1.),
);

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) lo: vec3<f32>, @location(1) hi: vec3<f32>, @location(2) top: vec4<f32>, @location(3) edge: vec3<f32>, @location(4) delay: f32, @location(5) sides: f32, @location(6) alpha: f32, @location(7) base: f32, @location(8) cap: vec4<f32>) -> Out {
    // Rising (`frame.light.w`: the share of the rise, 1 at rest): where `scene::risen_span` says,
    // grown from its base (a district's: the ground; a stratum's: its building's floor, so a stack
    // grows as one), that base rising with the districts (delay 0): nothing floats.
    let at = clamp((frame.light.w - delay) / (1. - STAGGER), 0., 1.);
    let grown = select(1. - (1. - at) * (1. - at) * (1. - at), 1., delay < 0.);
    let first = clamp(frame.light.w / (1. - STAGGER), 0., 1.);
    let floor = select(base * (1. - (1. - first) * (1. - first) * (1. - first)), base, delay < 0.);
    let low_y = floor + (lo.y - base) * grown;
    let top_y = floor + (hi.y - base) * grown;
    let corner = CORNERS[FACES[i]];
    let world = vec3(lo.x + (hi.x - lo.x) * corner.x, low_y + (top_y - low_y) * corner.y, lo.z + (hi.z - lo.z) * corner.z);
    let normal = NORMALS[i / 6u];
    // Sides darker than the top: ambient, and a light from above to one side.
    // By day (`frame.background.w`) a shade does it: a pale box half black is no longer pale.
    let ambient = mix(0.3, 0.72, frame.background.w);
    let light = ambient + (1. - ambient) * max(dot(normal, normalize(frame.light.xyz)), 0.);
    var out: Out;
    out.at = frame.matrix * vec4(world, 1.);
    // A lit building glows: its own colour on every face, a step darker on the sides.
    out.colour = mix(top.rgb * light, top.rgb * (0.75 + 0.25 * normal.y), top.a);
    out.lit = top.a;
    out.world = world;
    out.lo = vec3(lo.x, low_y, lo.z);
    out.hi = vec3(hi.x, top_y, hi.z);
    out.edge = edge;
    out.axis = i / 12u;
    out.sides = sides;
    out.alpha = alpha;
    // Its cap grows with it.
    out.cap = vec4(cap.rgb * light, cap.w * grown);
    // `scene::appeared`: from the background's colour to its own as it starts.
    out.appear = select(smoothstep(0., APPEAR, frame.light.w - delay), 1., delay < 0.);
    return out;
}

// The streets and buildings share a palette. The grid fades across a wider span.
fn synthwave(p: vec2<f32>, span: f32) -> vec3<f32> {
    let hue = smoothstep(-span, span, p.x - 0.32 * p.y);
    return mix(vec3(0.24, 0.48, 0.62), vec3(0.57, 0.27, 0.47), hue);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // Edges: on the face's two axes, pixels to its nearest edge and its size in pixels. A face
    // draws two thirds of a device pixel of line (two meeting: a little over one), at any
    // distance and scale; none on a face too small to hold one.
    let step = fwidth(in.world);
    var to_edge = 1e6;
    var size = 1e6;
    for (var k = 0u; k < 3u; k++) {
        if (k != in.axis) {
            let px = max(step[k], 1e-7);
            to_edge = min(to_edge, min(in.world[k] - in.lo[k], in.hi[k] - in.world[k]) / px);
            size = min(size, (in.hi[k] - in.lo[k]) / px);
        }
    }
    let line = (1. - smoothstep(0.25, 1.1, to_edge)) * smoothstep(4., 10., size);
    // A side's edges (any face but the top and bottom) dimmed: a plinth's lit rim.
    let dimmed = mix(in.edge * in.sides, mix(in.colour, in.edge, in.sides), frame.background.w);
    let edge = select(dimmed, in.edge, in.axis == 1u);
    // A roof cap (`city_kinds`): the box's top `cap.w` in its kind's colour.
    let capped = in.cap.w > 0. && in.world.y >= in.hi.y - in.cap.w;
    var colour = mix(select(in.colour, in.cap.rgb, capped), edge, line);
    // A folder's plinth: solid, its `alpha` how much of itself it keeps (`rest_folder`).
    let plinth = in.sides < 1. && in.lit == 0.;
    // Light pools around the corners of the dark terraces. File hues still identify their folders.
    if frame.fog.w > 0. && in.lit == 0. && (plinth || in.alpha >= 0.75) {
        let tint = synthwave(in.world.xz - vec2(0.8, 0.5), 0.50);
        let rim = 1. - smoothstep(0., 5., to_edge);
        let roof = in.axis == 1u;
        if in.sides < 1. {
            let dist = min(in.world.xz - in.lo.xz, in.hi.xz - in.world.xz) / max(step.xz, vec2(1e-6));
            let corner = select(min(dist.x + dist.y + to_edge, 100.), max(dist.x, dist.y), roof);
            let lamp = 1. - smoothstep(1.2, 3.2, corner);
            let spill = 1. / (1. + 0.024 * corner * corner);
            let strip = 1. - smoothstep(0.35, 1.7, to_edge);
            let lit = select(0.45, 1., roof);
            colour = in.colour * vec3(0.27, 0.18, 0.55)
                + tint * (strip * 0.65 + rim * 0.24 + 0.48 * spill) * lit
                + vec3(0.55 * lamp) * lit;
        } else if roof && capped {
            // Keep the file kind legible even when the rim spans most of a small roof.
            let base = in.cap.rgb;
            let grey = dot(base, vec3(0.2126, 0.7152, 0.0722));
            let vivid = max(vec3(0.), mix(vec3(grey), base, 1.55));
            // Scaled so its strongest channel stays at 1: clipped, a test file's pink went magenta.
            let lit = vivid * (1.12 + 0.22 * rim) + vec3(0.15 * line);
            colour = lit / max(1., max(lit.r, max(lit.g, lit.b)));
        } else {
            let accent = mix(in.edge, tint, 0.55);
            colour = select(in.colour * 0.78, in.cap.rgb, capped)
                + accent * (line * 0.85 + 0.20 * rim * smoothstep(5., 20., size));
        }
    }
    // Fog: from nothing at `fog.x` from the eye to `fog.z` at `fog.y`.
    let far = clamp((distance(in.world, frame.eye.xyz) - frame.fog.x) / (frame.fog.y - frame.fog.x), 0., 1.);
    // Glass: the faces see-through, the edges whole; fainter than a change's own glass, its edges too.
    let edged = select(line, line * (0.22 + 1.6 * in.alpha), in.alpha < 0.3);
    let fogged = mix(colour, frame.background.rgb, far * frame.fog.z * (1. - in.lit));
    let kept = select(1., in.alpha, plinth);
    return vec4(mix(frame.background.rgb, fogged, in.appear * kept), select(max(in.alpha, edged), 1., plinth));
}

// The ground's grid: a square of the ground round the point under the eye (`frame.eye.w`: the
// eye's distance from what it looks at), drawn under the boxes, the city standing on it.
const CELL: f32 = {CELL};
const QUAD = array<vec2<f32>, 6>(vec2(-1., -1.), vec2(1., -1.), vec2(1., 1.), vec2(-1., -1.), vec2(1., 1.), vec2(-1., 1.));

struct GridOut {
    @builtin(position) at: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_grid(@builtin(vertex_index) i: u32) -> GridOut {
    let r = frame.eye.w * 3.;
    let world = vec3(frame.eye.x + QUAD[i].x * r, 0., frame.eye.z + QUAD[i].y * r);
    var out: GridOut;
    out.at = frame.matrix * vec4(world, 1.);
    out.world = world;
    return out;
}

@fragment
fn fs_grid(in: GridOut) -> @location(0) vec4<f32> {
    // A line about a device pixel wide at any distance; gone where the lines crowd (far off) and
    // fading with distance, as the lattice's do.
    let cell = in.world.xz / CELL;
    let step = max(fwidth(cell), vec2(1e-6));
    let to = abs(fract(cell - 0.5) - 0.5) / step;
    let line = 1. - min(min(to.x, to.y), 1.);
    let crowd = 1. - smoothstep(0.15, 0.4, max(step.x, step.y));
    let far = pow(max(1. - distance(in.world, frame.eye.xyz) / (frame.eye.w * 2.5), 0.), 1.6);
    if frame.fog.w > 0. {
        // Tint only the lattice so the space between buildings stays dark.
        let tint = synthwave(in.world.xz - vec2(0.8, 0.5), 1.05);
        return vec4(tint, line * crowd * far * 0.682);
    }
    return vec4(frame.grid.rgb, frame.grid.a * line * crowd * far);
}
"#;

/// Text in the world (`city_text`): a glyph's quad from its corner and sides, its field sampled,
/// its edge smoothed over a screen pixel, fogged as the boxes are. A label's backing pill is a quad
/// too (its `uv.x` below 0: `uv.y` its width over its height, `uv.z` its corners' radius), a
/// rounded rectangle worked out from its corner. Walls' names over the solid boxes, depth tested,
/// writing none, under the glass; labels last, on top.
const TEXT_SHADER: &str = r#"
struct Frame { matrix: mat4x4<f32>, eye: vec4<f32>, fog: vec4<f32>, background: vec4<f32>, light: vec4<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var sampled: sampler;

struct Out {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) @interpolate(flat) pill: vec3<f32>,
};

const QUAD = array<vec2<f32>, 6>(vec2(0., 0.), vec2(1., 0.), vec2(1., 1.), vec2(0., 0.), vec2(1., 1.), vec2(0., 1.));

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) corner: vec3<f32>, @location(1) across: vec3<f32>, @location(2) up: vec3<f32>, @location(3) uv: vec4<f32>, @location(4) colour: vec4<f32>) -> Out {
    let c = QUAD[i];
    let world = corner + across * c.x + up * c.y;
    var out: Out;
    out.at = frame.matrix * vec4(world, 1.);
    // The atlas's rows run down: a glyph's bottom is its rect's.
    let pill = uv.x < 0.;
    out.uv = select(vec2(mix(uv.x, uv.z, c.x), mix(uv.w, uv.y, c.y)), c, pill);
    out.pill = select(vec3(0.), vec3(1., uv.y, uv.z), pill);
    out.world = world;
    out.colour = colour;
    return out;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let d = textureSample(atlas, sampled, in.uv).r;
    let w = max(fwidth(d) * 0.7, 1e-4);
    // A pill: how far outside its rounded rectangle, in its height, smoothed over a pixel.
    let p = vec2(in.uv.x * in.pill.y, in.uv.y);
    let half = vec2(in.pill.y * 0.5, 0.5);
    let q = abs(p - half) - (half - vec2(in.pill.z));
    let e = length(max(q, vec2(0.))) + min(max(q.x, q.y), 0.) - in.pill.z;
    let f = max(fwidth(e), 1e-4);
    let shown = select(smoothstep(0.5 - w, 0.5 + w, d), 1. - smoothstep(-f, f, e), in.pill.x > 0.5);
    let far = clamp((distance(in.world, frame.eye.xyz) - frame.fog.x) / (frame.fog.y - frame.fog.x), 0., 1.);
    // By day dark names fade sooner than their pale walls: less fog.
    let fog = far * frame.fog.z * mix(1., 0.4, frame.background.w);
    return vec4(mix(in.colour.rgb, frame.background.rgb, fog), shown * in.colour.a);
}
"#;

/// The commits round the city (`ottospace_core::ranges`): blocks on the ground, their quads blended back to
/// front and depth tested, so the city stands before them. `look`: what it is (1 a bar's front, 2 the
/// repository's mark, 3 a bar's side, 4 its roof), its top, as a share of the tallest bar, and how much it
/// shows; `colour.a` its strength.
const RANGES_SHADER: &str = r#"
struct Frame { matrix: mat4x4<f32>, eye: vec4<f32>, fog: vec4<f32>, background: vec4<f32>, light: vec4<f32> };
@group(0) @binding(0) var<uniform> frame: Frame;

struct Out {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) @interpolate(flat) look: vec3<f32>,
};

const QUAD = array<vec2<f32>, 6>(vec2(0., 0.), vec2(1., 0.), vec2(1., 1.), vec2(0., 0.), vec2(1., 1.), vec2(0., 1.));

@vertex
fn vs(@builtin(vertex_index) i: u32, @location(0) corner: vec3<f32>, @location(1) across: vec3<f32>, @location(2) up: vec3<f32>, @location(3) colour: vec4<f32>, @location(4) look: vec3<f32>) -> Out {
    let c = QUAD[i];
    // The bars rise with the city, from the ground.
    let rest = 1. - frame.light.w;
    let grown = select(1. - rest * rest * rest, 1., look.x == 2.);
    let world = corner + across * c.x + up * c.y;
    var out: Out;
    out.at = frame.matrix * vec4(world.x, world.y * grown, world.z, 1.);
    out.uv = c;
    out.colour = colour;
    out.look = look;
    return out;
}

fn segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let t = clamp(dot(p - a, b - a) / dot(b - a, b - a), 0., 1.);
    return distance(p, a + (b - a) * t);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let ground = frame.background.rgb;
    if in.look.x != 2. {
        // How high it is: every bar goes into the haze at its foot. `look.z`: how much it shows.
        let roof = in.look.x == 4.;
        let y = select(in.uv.y, 1., roof);
        let high = y * in.look.y;
        let clear = smoothstep(0., 0.45, high);
        // Bright at its top, dark at its foot; its side in the shade, its roof lit.
        let front = mix(0.16, 0.5, smoothstep(0.45, 1., y)) * mix(0.3, 1., min(y / 0.45, 1.));
        let body = select(front * select(1., 0.45, in.look.x == 3.), 0.62, roof);
        let edge = 1. - smoothstep(1.6, 2.8, (1. - in.uv.y) / max(fwidth(in.uv.y), 1e-6));
        let cap = select(edge, 0., in.look.x > 2.);
        let lit = mix(in.colour.rgb * body, mix(in.colour.rgb, vec3(1.), 0.2) * 0.85, cap) * in.colour.a;
        if frame.background.w > 0. {
            // By day it is ink on the wall, not light.
            let inked = mix(body, 0.85, cap) * in.colour.a * mix(0.35, 1., clear);
            return vec4(mix(ground, in.colour.rgb, inked), in.look.z);
        }
        let haze = vec3(0.055, 0.03, 0.115) * frame.fog.w * (1. - smoothstep(0., 0.7, high));
        return vec4(ground + lit * mix(0.35, 1., clear) + haze * 0.6, in.look.z);
    }
    // A box in lines, as code hosts draw a repository: its outline, and its top's folds.
    let p = (in.uv - 0.5) * 2.6;
    const C = array<vec2<f32>, 6>(vec2(0., 1.), vec2(0.866, 0.5), vec2(0.866, -0.5), vec2(0., -1.), vec2(-0.866, -0.5), vec2(-0.866, 0.5));
    var d = min(segment(p, vec2(0.), C[1]), min(segment(p, vec2(0.), C[3]), segment(p, vec2(0.), C[5])));
    for (var k = 0u; k < 6u; k++) {
        d = min(d, segment(p, C[k], C[(k + 1u) % 6u]));
    }
    let px = max(length(vec2(dpdx(p.x), dpdy(p.x))), 1e-6);
    let line = 1. - smoothstep(1.6, 3., d / px);
    let glow = exp(-d * 7.) * 0.35 * smoothstep(1.3, 1., max(abs(p.x), abs(p.y)));
    let ink = mix(vec3(0.94, 0.64, 0.86), vec3(0.65, 0.86, 0.97), in.uv.x);
    let light = max(line, glow) * in.colour.a * in.look.z * mix(0.45, 1., in.uv.y);
    return vec4(mix(in.colour.rgb, ink, line * (1. - frame.background.w)), light);
}
"#;

/// A bar's colour by what its lines say: green and red as far-off lights, a slate between.
pub(crate) fn tone(tone: Tone) -> Token {
    match tone {
        Tone::Grew => Token::SkylineGrew,
        Tone::Shrank => Token::SkylineShrank,
        Tone::Even => Token::SkylineEven,
    }
}

/// How bright a bar is, of the commits that touched the change on show and of those that did not.
const RELATED: f32 = 1.3;
const UNRELATED: f32 = 0.4;
/// How deep a bar is, in the ring's radii.
const BAR_DEEP: f32 = 0.03;

/// A quad: corner, across, up, colour, look.
type Standing = [f32; 16];

/// The commits' quads, the farthest first: each bar's sides, its front and its top, then the repository's
/// mark over each of the ring's ranges. Slate cities have them quieter.
fn standing(scene: &Scene, synthwave: bool) -> Vec<Standing> {
    let (Some((ranges, ring)), Some(camera)) = (&scene.ranges, scene.camera) else { return Vec::new() };
    let from = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| b[i] - a[i]) };
    // `top`: how high it reaches, in the tallest bar.
    let quad = |[a, b, c]: [[f32; 3]; 3], [r, g, bl]: [f32; 3], strength: f32, kind: f32, top: f32, shown: f32| {
        let ([x, y, z], [ax, ay, az], [ux, uy, uz]) = (a, from(a, b), from(a, c));
        [x, y, z, ax, ay, az, ux, uy, uz, r, g, bl, strength, kind, top, shown]
    };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
    let ink = |token| rgb(crate::look::hex(token));
    let (pink, cyan, violet) = (ink(Token::SkylineOld), ink(Token::SkylineNew), ink(Token::SkylineCommits));
    let quiet = if synthwave { 1. } else { 0.6 };
    let lit = ranges.lines.iter().any(|bar| bar.related > 0);
    let mut bars: Vec<(f32, [Standing; 3])> = Vec::new();
    let mut row = |all: &[Bar], at: At, gap: f32, look: &dyn Fn(f32, &Bar) -> ([f32; 3], f32)| {
        let (step, near) = (1. / all.len() as f32, ring.row(at));
        let deep = near + ring.radius * BAR_DEEP;
        for (turn, (i, bar)) in (0..TURNS).flat_map(|turn| all.iter().enumerate().map(move |bar| (turn, bar))) {
            let foot = ring.point(turn, (i as f32 + 0.5) * step, 0., near);
            let shown = ring.shown(foot, camera.eye);
            if bar.height <= 0. || shown <= 0. {
                continue;
            }
            let (colour, strength) = look(i as f32 * step, bar);
            // With a change on show, the commits that touched it stand out of the rest.
            let strength = quiet
                * match (lit, bar.related > 0) {
                    (false, _) => strength,
                    (true, true) => strength * RELATED,
                    (true, false) => strength * UNRELATED,
                };
            let (left, right) = ((i as f32 + gap) * step, (i as f32 + 1. - gap) * step);
            let p = |along: f32, up: f32, radius: f32| ring.point(turn, along, up, radius);
            let h = bar.height;
            let face = |corners, kind| quad(corners, colour, strength, kind, h, shown);
            // The one of its sides that is seen: of the camera's side of its middle.
            let across = from(p(left, 0., near), p(right, 0., near));
            let to_eye = from(foot, camera.eye);
            let side = if (0..3).map(|k| across[k] * to_eye[k]).sum::<f32>() > 0. { right } else { left };
            let far = to_eye[0].hypot(to_eye[2]);
            bars.push((
                far,
                [
                    face([p(side, 0., near), p(side, 0., deep), p(side, h, near)], 3.),
                    face([p(left, 0., near), p(right, 0., near), p(left, h, near)], 1.),
                    face([p(left, h, near), p(right, h, near), p(left, h, deep)], 4.),
                ],
            ));
        }
    };
    let own = |t: f32| mix(pink, cyan, t);
    row(&ranges.commits, At::Commits(0), 0.07, &|t, _| (mix(own(t), violet, 0.4), 0.7));
    row(&ranges.lines, At::Lines(0), 0.13, &|t, bar| (mix(ink(tone(bar.tone())), own(t), 0.22), 0.75 + 0.35 * t));
    bars.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut quads: Vec<Standing> = bars.into_iter().flat_map(|(_, faces)| faces).collect();
    for turn in (0..TURNS).filter(|_| ring.mark) {
        let foot = ring.point(turn, 0.5, 0., ring.radius);
        let shown = ring.shown(foot, camera.eye);
        // As wide as it is high, square to the city's middle.
        let (left, right) = (ring.point(turn, 0.49, 0.5, ring.radius), ring.point(turn, 0.51, 0.5, ring.radius));
        let wide = from(left, right);
        let wide = wide.map(|v| v * ring.high() / wide[0].hypot(wide[2]));
        let corner: [f32; 3] = std::array::from_fn(|i| foot[i] - wide[i] / 2. + [0., ring.high() / 2., 0.][i]);
        let up = [corner[0], corner[1] + ring.high(), corner[2]];
        let across = std::array::from_fn(|i| corner[i] + wide[i]);
        // Last: the mark is what to see, faint.
        quads.push(quad([corner, across, up], ink(Token::SkylineMark), 0.32 * quiet, 2., 1.5, shown));
    }
    quads
}

pub(crate) fn rgb(hex: u32) -> [f32; 3] {
    let c = crate::look::rgb(hex);
    [c.r, c.g, c.b]
}

/// A box's top and edge, picked for a dark ground, as this theme's city has them.
fn lit((top, edge): (u32, u32)) -> ([f32; 3], [f32; 3]) {
    (rgb(crate::look::by_day(top)), rgb(crate::look::by_day(edge)))
}

/// `hex`, picked against our own ground, on the theme's (`palette::on_ground`).
pub(crate) fn on_ground(hex: u32) -> u32 {
    ottospace_core::palette::on_ground(hex, crate::look::on_dark::hex(theme::BACKGROUND))
}

/// A box's top colour and its edges'. Four tones, quiet behind the hints: the background, the
/// ground (streets), districts (plinths a step lighter per tier, their top edge lit: dimmed on
/// their sides, `instance`) and buildings (edged lighter).
fn colour(kind: Kind) -> (u32, u32) {
    match kind {
        Kind::Ground => (0x111115, 0x111115),
        Kind::Plate(tier) => (plate(tier), 0x56cde8),
        Kind::Building => (on_ground(0x50505e), on_ground(0x9a9aac)),
        Kind::Lit(hex) => (hex, 0xffffff),
    }
}

fn plate(tier: usize) -> u32 {
    on_ground(0x1f2632 + 0x06080a * (tier.clamp(1, 5) as u32 - 1))
}

/// A district's side that faces away from the light, by day: what its name is read on.
pub(crate) fn shaded(tier: usize) -> u32 {
    let hex = crate::look::by_day(plate(tier));
    [16, 8, 0].into_iter().fold(0, |out, at| out | ((hex >> at & 0xff) * 18 / 25) << at)
}

/// A live layer gave no drawable this time (`render_into`): not a failure of the picture.
pub(crate) const NO_DRAWABLE: &str = "no drawable";

/// The device kept between pictures.
pub struct Gpu {
    /// Kept for surfaces of live layers (`live_surface`).
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    /// For glass buildings: blended over what is drawn, writing no depth, drawn last, far first.
    glass: wgpu::RenderPipeline,
    /// The ground's grid (`vs_grid`): drawn after the solid boxes, under the glass.
    grid: wgpu::RenderPipeline,
    /// The commits behind the city (`standing`): after the grid, under the text and the glass.
    ranges: wgpu::RenderPipeline,
    /// The frame's uniform (camera, eye, fog, background, light, grid: 36 floats), bound once.
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    /// Kept from picture to picture: a camera move makes no texture or buffer.
    kept: std::cell::RefCell<Kept>,
    /// Text's pipeline and atlas, made at the first line measured (`measure`); none: no font.
    text: std::cell::RefCell<Option<Option<TextGpu>>>,
}

/// What draws text: its glyphs (`city_text`), pipeline, atlas and its bind group, and the glyphs'
/// instance buffer, as large as the most yet.
struct TextGpu {
    glyphs: Text,
    pipeline: wgpu::RenderPipeline,
    /// The same, tested against no depth: labels drawn over everything (`Label::on_top`).
    on_top: wgpu::RenderPipeline,
    atlas: wgpu::Texture,
    group: wgpu::BindGroup,
    instances: Option<wgpu::Buffer>,
}

/// The targets and read buffer of the last picture's size, and the instance buffer, as large as
/// the largest city yet.
#[derive(Default)]
struct Kept {
    targets: Option<Targets>,
    instances: Option<wgpu::Buffer>,
    /// The commits' quads.
    standing: Option<wgpu::Buffer>,
}

struct Targets {
    size: (u32, u32),
    samples: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Made at the first picture read back: a live layer's resolve into its drawable need none.
    back: Option<Back>,
}

/// The resolved colour and its read buffer (rows padded to 256 bytes): 63 MB at 4K.
struct Back {
    resolved: wgpu::Texture,
    into: wgpu::TextureView,
    read: wgpu::Buffer,
    row: u32,
}

/// A city's boxes as instances, but for where they stand: their colours, rise delays and how
/// opaque, the solid first, then the glass. Made once a layout (`Boxes::new`); a camera move only
/// orders the glass and copies each box's corners.
pub struct Boxes {
    base: Vec<[f32; 21]>,
    /// Each instance's block, and a stratum's slice of its height (`Scene::layers`).
    owner: Vec<u32>,
    layer: Vec<Option<[f32; 2]>>,
    /// Where the stratum above starts (none: infinity): a cap goes on the highest one shown.
    above: Vec<f32>,
    /// The scene's blocks, for a check that these are its boxes.
    blocks: usize,
    /// Indices into the instances: the solid ones, then the glass.
    solid: Vec<u32>,
    glass: Vec<u32>,
    insets: Vec<(usize, [f32; 21])>,
    /// Each changed building's footprint, a faint glow of its change's colour on the ground round
    /// its foot: new work is at a building's base.
    footprints: Vec<(usize, [f32; 21])>,
    /// `change_dots` on: insets lit and `MIN_INSET_PX` at the least, and footprints.
    dots: bool,
}

impl Boxes {
    pub fn new(scene: &Scene, glass: bool) -> Self {
        Self::for_city(scene, (glass, Rest::Glass), &Default::default(), &Default::default(), &scene.blocks, false)
    }

    pub fn for_city(
        scene: &Scene,
        (glass, rest): (bool, Rest),
        plan: &ottospace_core::atlas::Atlas,
        changes: &crate::city::Changes,
        uncut: &[Block],
        dots: bool,
    ) -> Self {
        let delays = scene.rise_delays();
        let review = !scene.changes.is_empty();
        let changed = |i: usize| scene.changes.get(i).is_some_and(Option::is_some);
        let ground = on_ground(0x111115);
        let tint = |i: usize| {
            let original = scene.tints.get(i).copied().flatten();
            if review && (scene.blocks[i].kind == Kind::Building || changed(i)) {
                original.map(|(top, edge)| {
                    let dim = |c: u32| ottospace_core::palette::dim(ottospace_core::palette::dim(c, ground), ground);
                    (dim(top), dim(edge))
                })
            } else {
                original
            }
        };
        // Each building's strata, by block: they come in the blocks' order.
        let mut strata: HashMap<usize, &[Layer]> = HashMap::new();
        if !review {
            for run in scene.layers.chunk_by(|a, b| a.block == b.block) {
                strata.insert(run[0].block, run);
            }
        }
        let mut boxes = Self {
            base: Vec::new(),
            owner: Vec::new(),
            layer: Vec::new(),
            above: Vec::new(),
            blocks: scene.blocks.len(),
            solid: Vec::new(),
            glass: Vec::new(),
            insets: Vec::new(),
            footprints: Vec::new(),
            dots,
        };
        // The ground is the grid's (`vs_grid`): no box.
        for (i, b) in scene.blocks.iter().enumerate().filter(|(_, b)| b.kind != Kind::Ground) {
            let clear = if review { rest != Rest::Solid } else { glass };
            let see_through = clear && b.kind == Kind::Building || changed(i);
            let alpha = match see_through {
                true if changed(i) => DIMMED_GLASS,
                true if review => rest_glass(rest),
                true => GLASS,
                // A folder's, always solid: how much of itself it keeps (`fs`).
                false if review && matches!(b.kind, Kind::Plate(_)) => {
                    b.place.and_then(|at| plan.places.get(at)).map_or(1., |place| changes.kept(&place.id, rest))
                }
                false => 1.,
            };
            // One solid inset inside the glass envelope. Picking keeps the full building.
            if changed(i)
                && let Some(place) = b.place.and_then(|at| plan.places.get(at))
                && !place.group
                && let Some(file) = changes.file(&place.id)
            {
                // The fitted camera can cut a tower down. Cache its full height and clip on draw.
                let b = &uncut[i];
                let (side, height) = file.inset(place.lines, place.strata.len());
                // Lit (dots on): fog never fades it into the dark.
                let kind = if dots { Kind::Lit(file.status.colour()) } else { Kind::Building };
                let mut inset = Block { kind, ..*b };
                for axis in [0, 2] {
                    let gap = (b.max[axis] - b.min[axis]) * (1. - side) / 2.;
                    inset.min[axis] += gap;
                    inset.max[axis] -= gap;
                }
                inset.max[1] = b.min[1] + (b.max[1] - b.min[1]) * height;
                // Its dot's colour, as it is: not turned again.
                let colour = crate::look::change(file.status);
                let end = if crate::look::theme().is_light() { 0 } else { 0xffffff };
                let tint = (rgb(colour), rgb(ottospace_core::palette::dim(colour, end)));
                boxes.insets.push((i, instance(&inset, delays[i], Some(tint), 1., b.min[1], None)));
                if dots {
                    // A little wider than the building, so it shows round the glass.
                    // Half its colour, half the ground: faint, yet seen once its dot has gone.
                    let ground = crate::look::hex(theme::BACKGROUND);
                    let half = |s: u32| ((colour >> s & 0xff) + (ground >> s & 0xff)) / 2 << s;
                    let faint = half(16) | half(8) | half(0);
                    let mut foot = Block { kind: Kind::Lit(faint), ..*b };
                    for axis in [0, 2] {
                        let margin = (b.max[axis] - b.min[axis]) * FOOTPRINT_MARGIN;
                        (foot.min[axis], foot.max[axis]) = (b.min[axis] - margin, b.max[axis] + margin);
                    }
                    boxes
                        .footprints
                        .push((i, instance(&foot, delays[i], Some((rgb(faint), rgb(faint))), 1., b.min[1], None)));
                }
            }
            // Its cap's colour on each part; its height where it stands (`placed`).
            let cap = scene.caps.get(i).copied().flatten().filter(|_| !changed(i)).map(|kind| {
                let [r, g, b] = rgb(crate::look::by_day(kind.colour()));
                [r, g, b, 1.]
            });
            if review && see_through {
                let shell = Block { kind: Kind::Building, ..*b };
                boxes.glass.push(boxes.base.len() as u32);
                boxes.base.push(instance(&shell, delays[i], tint(i).map(lit), alpha, b.min[1], cap));
                boxes.owner.push(i as u32);
                boxes.layer.push(None);
                boxes.above.push(f32::INFINITY);
                continue;
            }
            let layers = strata.get(&i).copied().unwrap_or_default();
            // A building's strata in place of its box, each in its commit's colour edged a third of
            // the way to white (its stub in the block's own), rising from the building's floor.
            let slices = layers
                .iter()
                .map(|l| (Some(l.y), l.colour.map(|c| (c, ottospace_core::palette::dim(c, 0xffffff))).or(tint(i))));
            let whole = std::iter::once((None, tint(i)));
            let parts: Vec<_> = if layers.is_empty() { whole.collect() } else { slices.collect() };
            let starts = layers.iter().skip(1).map(|l| l.y[0]).chain([f32::INFINITY]);
            let starts: Vec<f32> = if layers.is_empty() { vec![f32::INFINITY] } else { starts.collect() };
            for ((y, colours), above) in parts.into_iter().zip(starts) {
                boxes.above.push(above);
                let at = boxes.base.len() as u32;
                if see_through {
                    boxes.glass.push(at)
                } else {
                    boxes.solid.push(at)
                }
                let base = ottospace_core::scene::rise_base(b.kind, b.min[1]);
                boxes.base.push(instance(b, delays[i], colours.map(lit), alpha, base, cap));
                boxes.owner.push(i as u32);
                boxes.layer.push(y);
            }
        }
        boxes
    }
}

/// Why the GPU did not open: its stage (`adapter`, `device`, `panic`, `test`), wgpu's words, and
/// the adapter found, if one was.
#[derive(Debug)]
pub(crate) struct NoGpu {
    pub(crate) stage: &'static str,
    pub(crate) error: String,
    pub(crate) adapter: Option<wgpu::AdapterInfo>,
}

impl std::fmt::Display for NoGpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.stage {
            "adapter" | "device" => write!(f, "no {}: {}", self.stage, self.error),
            _ => f.write_str(&self.error),
        }
    }
}

impl Gpu {
    /// The platform's GPU, or why there is none.
    pub fn new() -> Result<Self, NoGpu> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .map_err(|e| NoGpu { stage: "adapter", error: e.to_string(), adapter: None })?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| NoGpu { stage: "device", error: e.to_string(), adapter: Some(adapter.get_info()) })?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("city"),
            source: wgpu::ShaderSource::Wgsl(
                SHADER
                    .replace("{STAGGER}", &format!("{:?}", ottospace_core::scene::STAGGER))
                    .replace("{APPEAR}", &format!("{:?}", ottospace_core::scene::APPEAR))
                    .replace("{CELL}", &format!("{CELL:?}"))
                    .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x3, 4 => Float32, 5 => Float32, 6 => Float32,
            7 => Float32, 8 => Float32x4
        ];
        let pipeline = |glass: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("city"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!glass),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: glass.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (glass, pipeline) = (pipeline(true), pipeline(false));
        // The grid: blended, under what stands on it (depth tested), writing no depth.
        let grid = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_grid"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_grid"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ranges"),
            source: wgpu::ShaderSource::Wgsl(RANGES_SHADER.into()),
        });
        let ranges = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ranges"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Standing>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = buffer(&device, &[0.; 36], wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let (kept, text) = Default::default();
        Ok(Self { instance, device, queue, pipeline, glass, grid, ranges, uniform, group, layout, kept, text })
    }

    /// `text`'s width in ems as drawn (`city_text::Text::width`); none if it cannot be drawn.
    pub(crate) fn measure(&self, text: &str) -> Option<f32> {
        let mut made = self.text.borrow_mut();
        let made = made.get_or_insert_with(|| Text::new().map(|glyphs| self.text_gpu(glyphs)));
        made.as_mut()?.glyphs.width(text)
    }

    fn text_gpu(&self, glyphs: Text) -> TextGpu {
        let device = &self.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("city text"),
            source: wgpu::ShaderSource::Wgsl(TEXT_SHADER.into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&self.layout), Some(&atlas_layout)],
            immediate_size: 0,
        });
        let attributes =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Float32x4];
        // Tested against the boxes' depth (a wall's name), or against none (a label, on top).
        let pipeline = |compare| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("city text"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (city_text::QUAD * 4) as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (on_top, pipeline) = (pipeline(wgpu::CompareFunction::Always), pipeline(wgpu::CompareFunction::Less));
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("city glyphs"),
            size: wgpu::Extent3d { width: city_text::ATLAS, height: city_text::ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            // Bound as `D2` (`atlas_layout`).
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let view = atlas.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &atlas_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        TextGpu { glyphs, pipeline, on_top, atlas, group, instances: None }
    }

    /// `labels`' glyphs as instances in the text's buffer, its atlas uploaded if it grew: how many
    /// under the glass, then on top.
    fn text_instances(&self, labels: &[Label]) -> (u32, u32) {
        let mut text = self.text.borrow_mut();
        let Some(Some(text)) = text.as_mut() else { return (0, 0) };
        // None to draw: a full atlas still starts again (`forget`).
        if labels.is_empty() {
            text.glyphs.forget();
            return (0, 0);
        }
        let mut data = Vec::new();
        for label in labels.iter().filter(|l| !l.on_top) {
            text.glyphs.quads(label, &mut data);
        }
        let under = (data.len() / city_text::QUAD) as u32;
        for label in labels.iter().filter(|l| l.on_top) {
            text.glyphs.quads(label, &mut data);
        }
        if text.glyphs.dirty {
            let size = wgpu::Extent3d { width: city_text::ATLAS, height: city_text::ATLAS, depth_or_array_layers: 1 };
            let layout =
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(city_text::ATLAS), rows_per_image: None };
            self.queue.write_texture(text.atlas.as_image_copy(), &text.glyphs.pixels, layout, size);
            text.glyphs.dirty = false;
        }
        let bytes_of = bytes(&data);
        if text.instances.as_ref().is_none_or(|b| b.size() < bytes_of.len() as u64) {
            text.instances =
                Some(buffer(&self.device, &data, wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST));
        }
        if let Some(instances) = &text.instances {
            self.queue.write_buffer(instances, 0, bytes_of);
        }
        text.glyphs.forget();
        (under, (data.len() / city_text::QUAD) as u32 - under)
    }

    /// Calls `lost` when the device is lost: a driver's reset, or its own drop (`Destroyed`).
    pub(crate) fn on_lost(&self, lost: impl Fn(wgpu::DeviceLostReason, String) + Send + 'static) {
        self.device.set_device_lost_callback(lost);
    }

    /// One draw of a one-box city at 16×16, its picture dropped: the first picture shown pays no
    /// first draw's setup (60 ms in the bench). Its failure is no failure of the GPU.
    pub fn warm(&self) {
        let one = ottospace_core::atlas::atlas(&ottospace_core::atlas::repo(&[("a/b.rs".into(), 900)]));
        let scene = ottospace_core::scene::scene(&one, &[], 1., &ottospace_core::scene::View::default());
        let warmed =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.render(&scene, 16, 16, 1., true, &[])));
        drop(warmed);
    }

    /// `scene` as a picture `width` × `height` pixels, `rise` (0 to 1) of the way through its
    /// buildings' rise (1: standing), its buildings of glass or not, `labels` written in it, or why
    /// there is none.
    pub(crate) fn render(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        rise: f32,
        glass: bool,
        labels: &[Label],
    ) -> Result<Picture, String> {
        self.render_boxes(scene, &Boxes::new(scene, glass), width, height, rise, false, labels)
    }

    /// A surface over a live layer's `CAMetalLayer` (`ottospace_mac::live_layer`), to draw to
    /// with `render_into`.
    ///
    /// # Safety
    /// `layer` is a `CAMetalLayer` that outlives the surface.
    pub unsafe fn live_surface(&self, layer: *mut std::ffi::c_void) -> Result<wgpu::Surface<'static>, String> {
        // SAFETY: the caller's layer, kept alive by its view while the surface lives.
        unsafe { self.instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)) }
            .map_err(|e| format!("surface: {e}"))
    }

    /// `surface` set up for pictures `width` × `height`: presented a display refresh each (FIFO).
    pub fn configure(&self, surface: &wgpu::Surface<'static>, width: u32, height: u32) {
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: FORMAT,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&self.device, &config);
    }

    /// `render_boxes`, drawn straight into `surface`'s next drawable and presented: no read back.
    pub(crate) fn render_into(
        &self,
        surface: &wgpu::Surface<'static>,
        scene: &Scene,
        boxes: &Boxes,
        rise: f32,
        synthwave: bool,
        labels: &[Label],
    ) -> Result<Picture, String> {
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            other => return Err(format!("{NO_DRAWABLE}: {other:?}")),
        };
        let (width, height) = (frame.texture.width(), frame.texture.height());
        let view = frame.texture.create_view(&Default::default());
        let picture = self.checked(|| self.draw(scene, boxes, width, height, rise, synthwave, labels, Some(&view)))?;
        self.queue.present(frame);
        Ok(picture)
    }

    /// `render`, of `scene`'s boxes as made already (`Boxes::new`): a camera move's picture.
    pub(crate) fn render_boxes(
        &self,
        scene: &Scene,
        boxes: &Boxes,
        width: u32,
        height: u32,
        rise: f32,
        synthwave: bool,
        labels: &[Label],
    ) -> Result<Picture, String> {
        self.checked(|| self.draw(scene, boxes, width, height, rise, synthwave, labels, None))
    }

    /// `draw` with the GPU's errors caught: a picture fails instead of wgpu panicking.
    fn checked(&self, draw: impl FnOnce() -> Result<Picture, String>) -> Result<Picture, String> {
        // An error of the GPU's (out of memory, a lost device) fails the picture; uncaught, wgpu
        // panics.
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let valid = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let picture = draw();
        let errors = [pollster::block_on(valid.pop()), pollster::block_on(memory.pop())];
        let picture = match errors.into_iter().flatten().next() {
            Some(error) => Err(format!("render: {error}")),
            None => picture,
        };
        // A failed one may leave its read buffer mapped: the next makes its targets again.
        if picture.is_err() {
            self.kept.borrow_mut().targets = None;
        }
        picture
    }

    /// The picture, resolved into `into` (a live layer's drawable) or read back.
    #[allow(clippy::too_many_arguments)] // A picture's scene, size, rise, text and target.
    fn draw(
        &self,
        scene: &Scene,
        boxes: &Boxes,
        width: u32,
        height: u32,
        rise: f32,
        synthwave: bool,
        labels: &[Label],
        into: Option<&wgpu::TextureView>,
    ) -> Result<Picture, String> {
        if boxes.blocks != scene.blocks.len() {
            return Err("boxes of another scene".into());
        }
        let prepared = std::time::Instant::now();
        let camera = scene.camera.ok_or("no camera")?;
        let limit = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > limit || height > limit {
            return Err(format!("no picture of {width}×{height}"));
        }
        let device = &self.device;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let mut kept = self.kept.borrow_mut();
        let allocating = std::time::Instant::now();
        // Made again only when the size changes (a drag's half size, a resize).
        if kept.targets.as_ref().is_none_or(|t| t.size != (width, height)) {
            kept.targets = Some(targets(device, size));
        }
        if let Some(t) = kept.targets.as_mut().filter(|t| into.is_none() && t.back.is_none()) {
            t.back = Some(back(device, size));
        }
        let mut alloc_us = allocating.elapsed().as_micros() as u64;

        // The frame: the camera, the eye, the fog (from a bit before the target to far past it,
        // at most this thick) and the light.
        let d: f32 = (0..3).map(|i| (camera.eye[i] - camera.target[i]).powi(2)).sum::<f32>().sqrt();
        let reach = [d * 0.75, d * 1.6, 0.85, if synthwave { 1. } else { 0. }];
        let bg = rgb(if synthwave { on_ground(0x000000) } else { crate::look::hex(theme::BACKGROUND) });
        let day = if crate::look::theme().is_light() { 1. } else { 0. };
        let mut frame: Vec<f32> = camera.matrix().iter().flatten().copied().collect();
        frame.extend([camera.eye[0], camera.eye[1], camera.eye[2], d]);
        frame.extend(reach);
        frame.extend([bg[0], bg[1], bg[2], day]);
        frame.extend([-0.45, 1., -0.3, rise.clamp(0., 1.)]);
        let [r, g, b] = rgb(crate::look::hex(theme::PRIMARY));
        frame.extend([r, g, b, GRID_ALPHA]);
        self.queue.write_buffer(&self.uniform, 0, bytes(&frame));
        // The solid boxes first; then the glass ones, the farthest first, each over what is behind
        // it. Each as made once (`Boxes`), standing where the scene has it (a lit one's line of
        // sight may cut others down).
        let boxing = std::time::Instant::now();
        let far = |i: &u32| {
            let top = scene.blocks[boxes.owner[*i as usize] as usize].top();
            // Farthest first: a distance's bits order as it does (never negative).
            std::cmp::Reverse((0..3).map(|k| (top[k] - camera.eye[k]).powi(2)).sum::<f32>().to_bits())
        };
        // Only the boxes drawn at this level of detail (`Scene::shown`), and a stratum only below
        // its building's top (a lit building's line of sight may cut it down).
        let shown = |i: &&u32| {
            let block = boxes.owner[**i as usize] as usize;
            let below = boxes.layer[**i as usize].is_none_or(|y| y[0] < scene.blocks[block].max[1]);
            below && scene.is_shown(block)
        };
        let mut clear: Vec<u32> = boxes.glass.iter().filter(shown).copied().collect();
        clear.sort_by_cached_key(far);
        let solid: Vec<u32> = boxes.solid.iter().filter(shown).copied().collect();
        let solid_count = solid.len() as u32;
        // Each occupied building's colour, its first agent's, by block: every box asks.
        let mut there = vec![None; if scene.perched.is_empty() { 0 } else { scene.blocks.len() }];
        for &(at, colour) in &scene.perched {
            there[at].get_or_insert(colour);
        }
        let placed = |i: &u32| {
            let block = boxes.owner[*i as usize] as usize;
            let (b, mut one) = (&scene.blocks[block], boxes.base[*i as usize]);
            // A closed box standing for a lit file glows in its colour.
            let own = |colour: &u32| !ottospace_core::review::change_colour(*colour);
            let lit =
                scene.glows(block).filter(own).or(if let Kind::Lit(colour) = b.kind { Some(colour) } else { None });
            let tenant = there.get(block).copied().flatten().or(lit);
            // What someone is at, or a search found, never fades with the rest; a folder is solid.
            if tenant.is_some() || scene.glows(block).is_some() {
                one[15] = if matches!(b.kind, Kind::Plate(_)) { 1. } else { one[15].max(DIMMED_GLASS) };
            }
            if let Some(colour) = tenant {
                one = inhabited(b, colour, one);
            } else if let Some(colour) = scene.glows(block) {
                one = instance(&Block { kind: Kind::Lit(colour), ..*b }, one[13], None, one[15], one[16], None);
            }
            one[..3].copy_from_slice(&b.min);
            one[3..6].copy_from_slice(&b.max);
            // A stratum: its slice of the building's height.
            if let Some(y) = boxes.layer[*i as usize] {
                (one[1], one[4]) = (y[0], y[1].min(b.max[1]));
            }
            // A cap, on the highest part shown, as thick as the building now stands (a line of sight
            // may cut it).
            if one[20] > 0. {
                one[20] = if boxes.above[*i as usize] >= b.max[1] { cap(b) } else { 0. };
            }
            one
        };
        // The agents' places, solid, after the solid boxes: a glowing roof or a page of code each.
        let mut perches = perches(scene);
        perches.extend(worked(scene));
        perches.extend(boxes.insets.iter().filter_map(|&(i, mut inset)| {
            let block = &scene.blocks[i];
            if !scene.is_shown(i) {
                return None;
            }
            if boxes.dots {
                legible(&mut inset, block, least_units(block, &camera, height));
            } else {
                inset[4] = inset[4].min(block.max[1]);
            }
            (inset[4] > inset[1]).then_some(inset)
        }));
        // A footprint on the ground, a couple of pixels thick at any zoom.
        perches.extend(boxes.footprints.iter().filter_map(|&(i, mut foot)| {
            let block = &scene.blocks[i];
            if !scene.is_shown(i) {
                return None;
            }
            let thick = (least_units(block, &camera, height) / 3.).min(block.max[1] - block.min[1]);
            (foot[1], foot[4]) = (block.min[1], block.min[1] + thick);
            (foot[4] > foot[1]).then_some(foot)
        }));
        let solid_count = solid_count + perches.len() as u32;
        let data: Vec<f32> =
            (solid.iter().map(placed)).chain(perches).chain(clear.iter().map(placed)).flatten().collect();
        let bytes_of = bytes(&data);
        let boxes_us = boxing.elapsed().as_micros() as u64;
        let allocating = std::time::Instant::now();
        if kept.instances.as_ref().is_none_or(|b| b.size() < bytes_of.len() as u64) {
            kept.instances = Some(buffer(device, &data, wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST));
        }
        alloc_us += allocating.elapsed().as_micros() as u64;
        let standing = standing(scene, synthwave);
        if !standing.is_empty() {
            if kept.standing.as_ref().is_none_or(|b| b.size() < size_of_val(&standing[..]) as u64) {
                let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
                kept.standing = Some(buffer(device, standing.as_flattened(), usage));
            }
            if let Some(quads) = &kept.standing {
                self.queue.write_buffer(quads, 0, bytes(standing.as_flattened()));
            }
        }
        let (Some(t), Some(instances)) = (&kept.targets, &kept.instances) else { return Err("no targets".into()) };
        let resolve = into.or(t.back.as_ref().map(|b| &b.into)).ok_or("no target to resolve into")?;
        self.queue.write_buffer(instances, 0, bytes_of);
        let (under, over) = self.text_instances(labels);
        let text = self.text.borrow();
        let text = text.as_ref().and_then(Option::as_ref).filter(|_| under + over > 0);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let [r, g, b] = bg.map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.samples,
                    depth_slice: None,
                    resolve_target: Some(resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1. }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.group, &[]);
            // An empty plan (the grid alone, while a folder is read) has no box: no slice of none.
            let instances_all = (!bytes_of.is_empty()).then(|| instances.slice(..bytes_of.len() as u64));
            if let Some(all) = instances_all {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, all);
                pass.draw(0..36, 0..solid_count);
            }
            pass.set_pipeline(&self.grid);
            pass.draw(0..6, 0..1);
            if let Some(quads) = kept.standing.as_ref().filter(|_| !standing.is_empty()) {
                pass.set_pipeline(&self.ranges);
                pass.set_vertex_buffer(0, quads.slice(..));
                pass.draw(0..6, 0..standing.len() as u32);
            }
            let glass = solid_count..solid_count + clear.len() as u32;
            // Text over the solid boxes, under the glass.
            if let Some(TextGpu { pipeline, group, instances: Some(instances), .. }) = text.filter(|_| under > 0) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(1, group, &[]);
                pass.set_vertex_buffer(0, instances.slice(..));
                pass.draw(0..6, 0..under);
            }
            if let Some(all) = instances_all.filter(|_| !glass.is_empty()) {
                pass.set_pipeline(&self.glass);
                pass.set_vertex_buffer(0, all);
                pass.draw(0..36, glass);
            }
            // Labels last, over everything: no depth test.
            if let Some(TextGpu { on_top, group, instances: Some(instances), .. }) = text.filter(|_| over > 0) {
                pass.set_pipeline(on_top);
                pass.set_bind_group(1, group, &[]);
                pass.set_vertex_buffer(0, instances.slice(..));
                pass.draw(0..6, under..under + over);
            }
        }
        if into.is_some() {
            // Straight to the layer: no read back; presented by the caller.
            drop(kept);
            let prep_us = prepared.elapsed().as_micros() as u64;
            let started = std::time::Instant::now();
            self.queue.submit([encoder.finish()]);
            let gpu_us = started.elapsed().as_micros() as u64;
            let picture = Picture { width, height, bgra: Vec::new(), gpu_us, copy_us: 0, prep_us, boxes_us, alloc_us };
            return Ok(picture);
        }
        let Some(Back { resolved, read, row, .. }) = &t.back else { return Err("no read back".into()) };
        let (row, read) = (*row, read.clone());
        encoder.copy_texture_to_buffer(
            resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
            },
            size,
        );
        drop(kept);
        let prep_us = prepared.elapsed().as_micros() as u64;
        let started = std::time::Instant::now();
        self.queue.submit([encoder.finish()]);
        let (done, mapped) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(done.send(result)));
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| format!("poll: {e}"))?;
        mapped.recv().map_err(|e| e.to_string())?.map_err(|e| format!("map: {e}"))?;
        let gpu_us = started.elapsed().as_micros() as u64;
        let started = std::time::Instant::now();
        let mut bgra = Vec::with_capacity(width as usize * 4 * height as usize);
        {
            let padded = read.slice(..).get_mapped_range().map_err(|e| format!("map: {e}"))?;
            // Row by row, as slices: a byte at a time took 15 ms for a 3200×2000 picture.
            for line in padded.chunks(row as usize) {
                bgra.extend_from_slice(&line[..width as usize * 4]);
            }
        }
        // Unmapped: the next picture copies into it again.
        read.unmap();
        let copy_us = started.elapsed().as_micros() as u64;
        Ok(Picture { width, height, bgra, gpu_us, copy_us, prep_us, boxes_us, alloc_us })
    }
}

/// A picture's targets: multisampled colour and depth.
fn targets(device: &wgpu::Device, size: wgpu::Extent3d) -> Targets {
    let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
    Targets {
        size: (size.width, size.height),
        samples: texture(device, size, FORMAT, SAMPLES, target).create_view(&Default::default()),
        depth: texture(device, size, DEPTH, SAMPLES, target).create_view(&Default::default()),
        back: None,
    }
}

/// A picture's resolved colour and its read buffer, for a picture read back.
fn back(device: &wgpu::Device, size: wgpu::Extent3d) -> Back {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let resolved = texture(device, size, FORMAT, 1, usage);
    let row = (size.width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    Back { into: resolved.create_view(&Default::default()), resolved, read, row }
}

fn texture(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    samples: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        // Never bound for sampling: render targets and a copy source.
        texture_binding_view_dimension: None,
    })
}

fn instance(
    block: &Block,
    delay: f32,
    tint: Option<([f32; 3], [f32; 3])>,
    alpha: f32,
    base: f32,
    cap: Option<[f32; 4]>,
) -> [f32; 21] {
    let ([r, g, b], edge) = tint.unwrap_or_else(|| lit(colour(block.kind)));
    let (lo, hi) = (block.min, block.max);
    let glows = if matches!(block.kind, Kind::Lit(_)) { 1. } else { 0. };
    let sides = if matches!(block.kind, Kind::Plate(_)) { 0.25 } else { 1. };
    let [cr, cg, cb, ch] = cap.unwrap_or_default();
    [
        lo[0], lo[1], lo[2], hi[0], hi[1], hi[2], r, g, b, glows, edge[0], edge[1], edge[2], delay, sides, alpha, base,
        cr, cg, cb, ch,
    ]
}

/// Box `b` (made as `one`) an agent is at: its walls and floors drawn in the agent's colour, the box itself
/// only tinted, so what it is still shows; a folder a search covers fainter.
fn inhabited(b: &Block, colour: u32, one: [f32; 21]) -> [f32; 21] {
    let mix = |t| ottospace_core::strata::mix(crate::look::on_dark::hex(Token::CityTenanted), colour, t);
    let body = if matches!(b.kind, Kind::Plate(_)) { mix(0.12) } else { mix(0.32) };
    instance(&Block { kind: Kind::Lit(colour), ..*b }, one[13], Some(lit((body, colour))), one[15], one[16], None)
}

/// The agents' places (`Scene::perched`), each shown once, its first agent's: its roof glowing in
/// its colour (a slab over its top, edged whiter). Lit (unfogged), standing (no rise), depth tested as
/// any box. A folder has none: it is tinted (`inhabited`). Its disc's light is the window's (`city::shine`).
fn perches(scene: &Scene) -> Vec<[f32; 21]> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for &(i, colour) in &scene.perched {
        let Some(b) = scene.blocks.get(i).filter(|_| !seen.contains(&i) && scene.is_shown(i)) else { continue };
        seen.push(i);
        let top = roof_top(b);
        // A page of code is its slab (`worked`).
        if scene.page(i).is_none() && !matches!(b.kind, Kind::Plate(_)) {
            let roof = Block { min: [b.min[0], b.max[1], b.min[2]], max: [b.max[0], top, b.max[2]], ..*b };
            let bright = ottospace_core::palette::dim(ottospace_core::palette::dim(colour, 0xffffff), 0xffffff);
            let edge = ottospace_core::palette::dim(bright, 0xffffff);
            let slab = Block { kind: Kind::Lit(colour), ..roof };
            out.push(instance(&slab, -1., Some(lit((bright, edge))), 1., roof.min[1], None));
        }
    }
    out
}

/// The rows of code on worked block `i`'s roof (`Scene::roof_rows`), low blocks on its glowing slab.
pub(crate) fn row_blocks(scene: &Scene, i: usize) -> Option<[(Block, RowOf); ROWS]> {
    let (rows, b) = (scene.roof_rows(i)?, scene.blocks.get(i)?);
    let block = |row: Row| {
        let tall = (row.max[1] - row.min[1]).min(row.max[0] - row.min[0]) * ROW_TALL;
        let (min, max) = ([row.min[0], roof_top(b), row.min[1]], [row.max[0], roof_top(b) + tall, row.max[1]]);
        (Block { min, max, ..*b }, row.of)
    };
    Some(rows.map(block))
}

/// Every page of code: a dark slab edged in its worker's colour (amber: one there needs the person),
/// and on it rows of code in that colour, dimmer beside an edit's red and green. An open roof's
/// (`Scene::open`) go down into the page as it nears, and its file's own lines rise out of it.
fn worked(scene: &Scene) -> Vec<[f32; 21]> {
    use ottospace_core::{palette::dim, strata::mix};
    let mut out = Vec::new();
    let open = scene.open.as_ref().map(|open| (open.block, scene.opened(open.block))).filter(|(_, shown)| *shown > 0.);
    let idle = open.filter(|(i, _)| scene.worked.iter().all(|(at, ..)| at != i));
    let (page_dark, deep) = (on_ground(PAGE), on_ground(DEEP));
    let rim = dim(crate::look::on_dark::hex(theme::PRIMARY), page_dark);
    let pages = scene.worked.iter().map(|(i, colour, _)| (*i, *colour)).chain(idle.map(|(i, _)| (i, rim)));
    for (i, colour) in pages {
        let Some(page) = scene.page(i) else { continue };
        let b = &scene.blocks[i];
        let shown = open.filter(|(at, _)| *at == i).map_or(0., |(_, shown)| shown);
        let edits = scene.worked.iter().any(|(at, _, rows)| *at == i && rows.iter().any(Option::is_some));
        let colour = scene.perched.iter().find(|(at, _)| *at == i).map_or(colour, |(_, light)| *light);
        // Darker as it opens: its lines' colours stand out.
        let dark = mix((0..4).fold(colour, |c, _| dim(c, page_dark)), deep, 0.85 * shown);
        // No one's page opens from the roof's middle.
        let wide = if idle.is_some_and(|(at, _)| at == i) { shown } else { 1. };
        let page: [[f32; 2]; 2] = std::array::from_fn(|end| {
            std::array::from_fn(|k| (page[0][k] + page[1][k]) / 2. * (1. - wide) + page[end][k] * wide)
        });
        let top = b.max[1] + (roof_top(b) - b.max[1]) * wide;
        let row = |min: [f32; 2], max: [f32; 2], y: [f32; 2], top: u32, edge: u32| {
            let block = Block { min: [min[0], y[0], min[1]], max: [max[0], y[1], max[1]], kind: Kind::Lit(top), ..*b };
            instance(&block, -1., Some(lit((top, edge))), 1., y[0], None)
        };
        out.push(row(page[0], page[1], [b.max[1], top], dark, colour));
        for (block, of) in row_blocks(scene, i).filter(|_| shown < 1.).into_iter().flatten() {
            let own = of.map_or_else(|| dim(colour, if edits { page_dark } else { 0xffffff }), |of| of.colour());
            let own = mix(own, dark, shown);
            let tall = (block.max[1] - block.min[1]) * (1. - shown);
            let flat = |p: [f32; 3]| [p[0], p[2]];
            out.push(row(flat(block.min), flat(block.max), [top, top + tall], own, own));
        }
        let lines = scene.open.as_ref().filter(|_| shown > 0.).map_or(&[][..], |open| &open.lines);
        // Its corner and sides on the plan, turned once for all its lines.
        let [o, u, v] = [[0., 0.], [1., 0.], [0., 1.]].map(|[u, v]| scene.on_page(page, u, v));
        let on = |across: f32, down: f32| -> [f32; 2] {
            std::array::from_fn(|k| o[k] + (u[k] - o[k]) * across + (v[k] - o[k]) * down)
        };
        out.extend(lines.iter().map(|bar| {
            let [[u0, u1], [v0, v1]] = [bar.across, bar.down];
            let (p, q) = (on(u0, v0), on(u1, v1));
            let (min, max) = ([p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]);
            let tall = (max[0] - min[0]).min(max[1] - min[1]) * ROW_TALL * shown;
            let own = mix(dark, bar.colour, shown);
            row(min, max, [top, top + tall], own, own)
        }));
    }
    out
}

/// The dark a worked roof goes toward (`on_ground`), and its rows' height, a share of their depth.
pub(crate) const PAGE: u32 = 0x12141c;
/// An open page's own.
const DEEP: u32 = 0x090a10;
const ROW_TALL: f32 = 0.4;

/// The top of a perched building's glowing slab: where its radar lies (`city::radar`).
pub(crate) fn roof_top(b: &Block) -> f32 {
    b.max[1] + (b.max[0] - b.min[0]).min(b.max[2] - b.min[2]) * ROOF
}

/// A glowing roof's slab, a share of the building's shorter side.
const ROOF: f32 = 0.12;

/// The fewest pixels a side of a change's inset is drawn: smaller, zoomed out, it flickered out.
const MIN_INSET_PX: f32 = 6.;
/// How far a footprint's glow reaches past its building, a share of its side.
const FOOTPRINT_MARGIN: f32 = 0.12;

/// `inset` grown about its middle to `least` plan units a side and high, never past `block`.
fn legible(inset: &mut [f32; 21], block: &Block, least: f32) {
    for axis in [0, 2] {
        let (lo, hi) = (inset[axis], inset[axis + 3]);
        let side = (hi - lo).max(least).min(block.max[axis] - block.min[axis]);
        // Not `clamp`: rounding can put its bounds the wrong way round (a full-width inset) and panic.
        let start = ((lo + hi - side) / 2.).min(block.max[axis] - side).max(block.min[axis]);
        (inset[axis], inset[axis + 3]) = (start, (start + side).min(block.max[axis]));
    }
    inset[4] = inset[4].max(inset[1] + least).min(block.max[1]);
}

/// `MIN_INSET_PX` in plan units at `block`'s top, the picture `height` pixels.
fn least_units(block: &Block, camera: &Camera, height: u32) -> f32 {
    let d: f32 = (0..3).map(|k| (block.top()[k] - camera.eye[k]).powi(2)).sum::<f32>().sqrt();
    MIN_INSET_PX * 2. * (camera.fov / 2.).tan() * d.max(1e-6) / height as f32
}

/// A building's roof cap's height: a thin slab, a tenth of its shorter side thick (it scales
/// with the city's lots), at most a sixth of its height.
fn cap(block: &Block) -> f32 {
    let side = (block.max[0] - block.min[0]).min(block.max[2] - block.min[2]);
    (side * 0.1).min((block.max[1] - block.min[1]) / 6.)
}

/// `values` as the GPU reads them, in place: no copy (a byte at a time cost half a dev build's picture).
fn bytes(values: &[f32]) -> &[u8] {
    bytemuck::cast_slice(values)
}

fn buffer(device: &wgpu::Device, values: &[f32], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let size = (values.len() as u64 * 4).max(16);
    device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ottospace_core::atlas;
    use ottospace_core::scene::View;
    use ottospace_core::strata::{Change, History, Level};

    #[test]
    fn a_review_keeps_the_lit_files_glass_around_its_inset() {
        use ottospace_core::review::{File, Status};
        let plan = atlas::atlas(&atlas::repo(&[("a.rs".into(), 100)]));
        let mut scene = ottospace_core::scene::scene(&plan, &[("a.rs", 0xffffff)], 1.6, &View::default());
        let file = File {
            path: "a.rs".into(),
            from: None,
            status: Status::Modified,
            added: 25,
            removed: 0,
            commits: 1,
            seen: String::new(),
            binary: false,
        };
        scene.changes = ottospace_core::review::block_changes(&plan, &scene.blocks, std::slice::from_ref(&file));
        let changes = crate::city::Changes::of(&[file], None);
        let uncut = scene.blocks.clone();
        for b in &mut scene.blocks {
            b.max[1] = (b.min[1] + b.max[1]) / 2.;
        }
        let boxes = Boxes::for_city(&scene, (false, Rest::Faint), &plan, &changes, &uncut, true);
        assert_eq!((boxes.glass.len(), boxes.insets.len()), (1, 1));
        let (i, inset) = boxes.insets[0];
        let b = &scene.blocks[i];
        assert!((inset[3] - inset[0] - (b.max[0] - b.min[0]) / 2.).abs() < 1e-5);
        assert_eq!(inset[1], b.min[1]);
        assert_eq!(inset[4], uncut[i].max[1]);
    }

    /// An agent at what the change leaves alone: its building shows, its folder is no hole in the picture.
    #[test]
    fn someone_at_an_unchanged_place_is_seen_though_the_rest_fades() {
        use ottospace_core::review::{File, Status, block_changes};
        let plan = atlas::atlas(&atlas::repo(&[
            ("a/b.rs".into(), 40_000),
            ("c/d.rs".into(), 40_000),
            ("c/e.rs".into(), 40_000),
        ]));
        let file = |path: &str, from: Option<&str>| File {
            path: path.into(),
            from: from.map(Into::into),
            status: Status::Modified,
            added: 25,
            removed: 0,
            commits: 1,
            seen: String::new(),
            binary: false,
        };
        let moved = crate::city::Changes::of(&[file("a/b.rs", Some("c/b.rs"))], None);
        assert_eq!([moved.kept("a/", Rest::Outlines), moved.kept("c/", Rest::Outlines)], [1., 1.], "left, too");
        let changed = [file("a/b.rs", None)];
        let changes = crate::city::Changes::of(&changed, None);
        assert!(changes.kept("c/", Rest::Outlines) < 1.);

        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let mut scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View::default());
        scene.changes = block_changes(&plan, &scene.blocks, &changed);
        let (w, h) = (320, 200);
        let draw = |scene: &Scene| {
            let boxes = Boxes::for_city(scene, (false, Rest::Outlines), &plan, &changes, &scene.blocks, false);
            gpu.render_boxes(scene, &boxes, w, h, 1., false, &[]).unwrap()
        };
        let at = |id: &str| {
            let place = plan.places.iter().position(|p| p.id.trim_end_matches('/') == id).unwrap();
            scene.blocks.iter().position(|b| b.place == Some(place)).unwrap()
        };
        let (building, folder) = (at("c/d.rs"), at("c"));
        let b = scene.blocks[building];
        let wall = [(b.min[0] + b.max[0]) / 2., (b.min[1] + b.max[1]) / 2., b.min[2]];
        let (x, y) = scene.camera.unwrap().project(wall).unwrap();
        let mid = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
        let red = |p: &Picture| i32::from(p.bgra[mid + 2]);
        let empty = draw(&scene);
        for perched in [building, folder] {
            let mut scene = scene.clone();
            scene.perched = vec![(perched, 0xff4040)];
            let picture = draw(&scene);
            assert!(picture.bgra.chunks_exact(4).all(|p| p[3] == 255), "see-through at {perched}");
            if perched == building {
                assert!(red(&picture) > red(&empty) + 20, "{} by {}", red(&picture), red(&empty));
            }
        }
    }

    /// A change's inset too small to see grows to `least` a side, within its building.
    #[test]
    fn a_tiny_inset_grows_to_be_seen_within_its_building() {
        let block = Block { min: [0., 0., 0.], max: [4., 10., 4.], kind: Kind::Building, place: None, district: None };
        let mut inset = [0f32; 21];
        (inset[0], inset[1], inset[2], inset[3], inset[4], inset[5]) = (1.9, 0., 1.9, 2.1, 0.1, 2.1);
        legible(&mut inset, &block, 1.);
        assert_eq!(inset[..6], [1.5, 0., 1.5, 2.5, 1., 2.5]);
        // Never past its building.
        legible(&mut inset, &block, 20.);
        assert_eq!(inset[..6], [0., 0., 0., 4., 10., 4.]);
        // A full-width inset whose midpoint rounds past its bounds: no panic, still inside.
        let block = Block { min: [0.303578645, 0., 0.0035], max: [1.296421409, 1., 0.025911765], ..block };
        inset[..6].copy_from_slice(&[block.min[0], 0., block.min[2], block.max[0], 1., block.max[2]]);
        legible(&mut inset, &block, 0.01);
        assert!(
            inset[0] >= block.min[0]
                && inset[3] <= block.max[0]
                && inset[2] >= block.min[2]
                && inset[5] <= block.max[2]
        );
    }

    /// Renders made-up repositories and writes each into the folder `CITY_PICTURE` names, as a
    /// BMP, with the time each step took: `CITY_PICTURE=/tmp cargo test -p ottospace --release
    /// -- --ignored a_city_is_rendered --nocapture`. Needs a GPU; no window.
    #[test]
    #[ignore = "needs a GPU; writes a picture and prints timings"]
    fn a_city_is_rendered() {
        let gpu = Gpu::new().expect("a GPU");
        for count in [28, 2_000, 5_000, 20_000] {
            // Nested folders, unevenly: d0 to d6, then up to three deeper by the file's number.
            let files: Vec<(String, u64)> = (0..count)
                .map(|i| {
                    let deep = ["", "e1/", "e1/f2/", "e2/"][(i / 7) % 4];
                    // Sizes as a repository's: most files small, a few large (200 B to about 50 KB).
                    let r = (i as u64 * 7919) % 1000;
                    (format!("d{}/{deep}g{}/f{i}.rs", i % 7, i % 5), 200 + r * r * r / 20_000)
                })
                .collect();
            // A year of 25 commits, of each kind in turn: most files in one, a few in all.
            let kinds = [Some(Change::Feat), Some(Change::Fix), None, Some(Change::Refactor), Some(Change::Docs)];
            let levels = |i: u64| {
                let r = (i * 7919) % 1000;
                (1..=25u64)
                    .rev()
                    .filter(move |c| *c == 1 || r * c < 1000)
                    .map(move |c| Level { at: c, change: kinds[c as usize % 5] })
            };
            let paths = files.iter().enumerate().map(|(i, (path, _))| (path.clone(), levels(i as u64).collect()));
            let history = History { files: paths.collect(), span: (1, 25), ..History::default() };
            let started = std::time::Instant::now();
            let plan = atlas::atlas(&atlas::repo_with(&files, &history));
            let laid = started.elapsed();
            let lit = [(plan.places.iter().rev().find(|p| !p.group).unwrap().id.as_str(), 0xff6467)];
            let started = std::time::Instant::now();
            let scene = ottospace_core::scene::scene(&plan, &lit, 1.6, &View::default());
            let built = started.elapsed();
            let (w, h) = (1600, 1000);
            let started = std::time::Instant::now();
            let picture = gpu.render(&scene, w, h, 1., true, &[]).unwrap();
            let rendered = started.elapsed();
            println!(
                "{count} files: layout {laid:.1?}, scene {built:.1?} ({} boxes), render and read back {w}×{h} {rendered:.1?}",
                scene.blocks.len()
            );
            if let Some(dir) = std::env::var_os("CITY_PICTURE") {
                std::fs::write(std::path::Path::new(&dir).join(format!("city-{count}.bmp")), bmp(&picture)).unwrap();
            }
            // Frames of the rise: each a render of its own, the slowest of them.
            let started = std::time::Instant::now();
            let mut slowest = std::time::Duration::ZERO;
            for step in 0..=12 {
                let frame = std::time::Instant::now();
                let picture = gpu.render(&scene, w, h, step as f32 / 12., true, &[]).unwrap();
                slowest = slowest.max(frame.elapsed());
                if let (6, Some(dir)) = (step, std::env::var_os("CITY_PICTURE")) {
                    std::fs::write(std::path::Path::new(&dir).join(format!("city-{count}-rising.bmp")), bmp(&picture))
                        .unwrap();
                }
            }
            println!("  its rise: 13 frames in {:.1?}, the slowest {slowest:.1?}", started.elapsed());
        }
    }

    /// What a moving camera costs: each frame of a turn, its scene, render and read back, at a
    /// Retina tab's size (2400 × 1500 pixels), for 2,000 and 20,000 files. Prints the mean and
    /// the slowest tenth. `cargo test -p ottospace --release -- --ignored a_moving_camera_is_timed
    /// --nocapture`. Needs a GPU.
    #[test]
    #[ignore = "needs a GPU; prints timings"]
    fn a_moving_camera_is_timed() {
        let gpu = Gpu::new().expect("a GPU");
        for count in [2_000, 20_000] {
            let files: Vec<(String, u64)> = (0..count)
                .map(|i| {
                    let deep = ["", "e1/", "e1/f2/", "e2/"][(i / 7) % 4];
                    let r = (i as u64 * 7919) % 1000;
                    (format!("d{}/{deep}g{}/f{i}.rs", i % 7, i % 5), 200 + r * r * r / 20_000)
                })
                .collect();
            let plan = atlas::atlas(&atlas::repo(&files));
            let (w, h) = (2400, 1500);
            let mut times: Vec<f64> = (0..40)
                .map(|step| {
                    let view = View::default().orbited(step as f32 * 3., (step % 7) as f32).zoomed(0.9, [0.; 3]);
                    let started = std::time::Instant::now();
                    let scene = ottospace_core::scene::scene(&plan, &[], w as f32 / h as f32, &view);
                    drop(gpu.render(&scene, w, h, 1., true, &[]).unwrap());
                    started.elapsed().as_secs_f64() * 1000.
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            println!(
                "{count} files, {w}×{h}: mean {mean:.1} ms, slowest tenth from {:.1} ms",
                times[times.len() * 9 / 10]
            );
        }
    }

    /// An edge line is about one device pixel wide at 1× and at 2×: one box, the same view at
    /// both sizes, the rows brighter than its top face counted down the face's middle column at
    /// its back and front edges. No GPU (a CI runner without one): nothing to check.
    #[test]
    fn an_edge_is_one_device_pixel_at_any_scale() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let plan = atlas::atlas(&atlas::repo(&[("a.rs".into(), 40_000), ("b.rs".into(), 40_000)]));
        // Looking well down (52°): the faces' edges apart, each counted on its own.
        let steep = View { pitch: 52., ..View::default() };
        let scene = ottospace_core::scene::scene(&plan, &[], 1.6, &steep);
        let camera = scene.camera.unwrap();
        let building = scene.blocks.iter().find(|b| b.kind == Kind::Building).unwrap();
        let mid = (building.min[0] + building.max[0]) / 2.;
        let at = |z: f32| camera.project([mid, building.max[1], z]).unwrap();
        let (back, front) = (at(building.max[2]), at(building.min[2]));
        let face = at((building.min[2] + building.max[2]) / 2.);
        for scale in [1, 2] {
            let (w, h) = (320 * scale, 200 * scale);
            let p = gpu.render(&scene, w, h, 1., false, &[]).unwrap();
            let px = |v: f32, n: u32| (v * n as f32) as u32;
            let light = |(x, y): (f32, f32)| {
                let at = ((px(y, h) * w + px(x, w)) * 4) as usize;
                p.bgra[at..at + 3].iter().map(|c| *c as f32 / 255.).sum::<f32>()
            };
            let plain = light(face);
            for (edge, (x, y)) in [("back", back), ("front", front)] {
                let rows = (-4..=4).filter(|d| light((x, y + *d as f32 / h as f32)) > plain + 0.15).count();
                assert!((1..=2).contains(&rows), "{scale}×: the {edge} edge is {rows} rows");
            }
        }
    }

    /// A cap (`city_kinds`) colours a building's roof in its kind's colour and leaves its walls'
    /// foot as they were. No GPU: nothing to check.
    #[test]
    fn a_cap_colours_the_roof_only() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let plan = atlas::atlas(&atlas::repo(&[("a/b.md".into(), 40_000), ("a/c.rs".into(), 40_000)]));
        let mut scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View { pitch: 52., ..View::default() });
        let camera = scene.camera.unwrap();
        let i = scene.blocks.iter().position(|b| b.kind == Kind::Building).unwrap();
        let b = scene.blocks[i];
        let mid = |k: usize| (b.min[k] + b.max[k]) / 2.;
        let (w, h) = (320, 200);
        let pixel = |p: &Picture, at: [f32; 3]| {
            let (x, y) = camera.project(at).unwrap();
            let at = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
            [p.bgra[at + 2], p.bgra[at + 1], p.bgra[at]]
        };
        let (roof, foot) = ([mid(0), b.max[1], mid(2)], [mid(0), b.min[1] + 0.002, b.min[2]]);
        let plain = gpu.render(&scene, w, h, 1., false, &[]).unwrap();
        scene.caps = ottospace_core::city_kinds::caps(&plan, &scene.blocks);
        let kind = scene.caps[i].unwrap();
        let capped = gpu.render(&scene, w, h, 1., false, &[]).unwrap();
        let [r, g, bl] = pixel(&capped, roof).map(i32::from);
        let [cr, cg, cb] = [16, 8, 0].map(|s| (kind.colour() >> s & 0xff) as i32);
        // Shaded and fogged a little: the kind's hue, its strongest channel strongest.
        let strongest = |c: [i32; 3]| (0..3).max_by_key(|k| c[*k]).unwrap();
        assert_eq!(strongest([r, g, bl]), strongest([cr, cg, cb]), "{kind:?}: {:?}", [r, g, bl]);
        assert_ne!(pixel(&plain, roof), pixel(&capped, roof));
        assert_eq!(pixel(&plain, foot), pixel(&capped, foot), "the walls' foot keeps its folder's colour");
        let neon = gpu.render_boxes(&scene, &Boxes::new(&scene, true), w, h, 1., true, &[]).unwrap();
        let hue = pixel(&neon, roof).map(i32::from);
        assert_eq!(strongest(hue), strongest([cr, cg, cb]), "synthwave roof: {hue:?}");
        // Boxes made while a line of sight cut it to its floor still cap it standing whole.
        let mut cut = scene.clone();
        cut.blocks[i].max[1] = b.min[1];
        let kept = gpu.render_boxes(&scene, &Boxes::new(&cut, false), w, h, 1., false, &[]).unwrap();
        assert_eq!(pixel(&kept, roof), pixel(&capped, roof), "its cap as it stands now");
    }

    /// An unfogged synthwave roof keeps its kind's hue where its rim covers it (a small roof): a
    /// test file's pink (red over blue) does not clip to magenta.
    #[test]
    fn a_small_synthwave_roof_keeps_its_hue() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let plan = atlas::atlas(&atlas::repo(&[("a/b_test.rs".into(), 40_000), ("a/c.rs".into(), 40_000)]));
        let mut scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View { pitch: 52., ..View::default() });
        scene.caps = ottospace_core::city_kinds::caps(&plan, &scene.blocks);
        // The target twice as far down the same line of sight: the same picture, the roof unfogged
        // (fog starts at 0.75 of the target's distance), as a front building is.
        let mut camera = scene.camera.unwrap();
        camera.target = std::array::from_fn(|k| 2. * camera.target[k] - camera.eye[k]);
        scene.camera = Some(camera);
        let i = (scene.blocks.iter().enumerate())
            .position(|(i, b)| {
                b.kind == Kind::Building && scene.caps[i] == Some(ottospace_core::city_kinds::FileKind::Test)
            })
            .unwrap();
        let b = scene.blocks[i];
        let roof = [(b.min[0] + b.max[0]) / 2., b.max[1], (b.min[2] + b.max[2]) / 2.];
        // Opaque: glass would blend in the grid behind it.
        for (w, h) in [(320, 200), (64, 40)] {
            let p = gpu.render_boxes(&scene, &Boxes::new(&scene, false), w, h, 1., true, &[]).unwrap();
            let (x, y) = camera.project(roof).unwrap();
            let at = (((y * h as f32) as u32 * w + (x * w as f32) as u32) * 4) as usize;
            let [r, g, bl] = [p.bgra[at + 2], p.bgra[at + 1], p.bgra[at]];
            assert!(r > bl && bl > g, "{w}x{h}: {:?}", [r, g, bl]);
        }
    }

    /// Kept targets and boxes draw what fresh ones do: a view, another size and view, then the
    /// first again from the kept boxes, byte for byte. No GPU: nothing to check.
    #[test]
    fn kept_targets_and_boxes_draw_the_same_picture() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let files: Vec<(String, u64)> =
            (0..300).map(|i| (format!("d{}/e{}/f{i}.rs", i % 5, i % 3), 300 + i * 97)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let turned = View::default().orbited(40., -10.);
        let scene = ottospace_core::scene::scene(&plan, &[], 1.6, &turned);
        let fresh = gpu.render(&scene, 320, 200, 1., true, &[]).unwrap();
        let boxes = Boxes::new(&scene, true);
        let other = ottospace_core::scene::scene(&plan, &[], 1.6, &View::default());
        drop(gpu.render_boxes(&other, &boxes, 160, 100, 1., false, &[]).unwrap());
        let kept = gpu.render_boxes(&scene, &boxes, 320, 200, 1., false, &[]).unwrap();
        assert!(kept.bgra == fresh.bgra, "the kept picture differs");
    }

    /// A plinth's name is drawn on its wall, and a tower between it and the camera hides it: the
    /// depth test. Light pixels (the name is white, fogged a little) over its's rect counted, with and without the tower. No GPU
    /// or no font: nothing to check. `CITY_PICTURE=<dir>` writes both.
    #[test]
    fn a_name_on_a_wall_is_drawn_and_a_tower_in_front_hides_it() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let Some(wide) = gpu.measure("SRC") else { return eprintln!("no font: skipped") };
        let plinth = Block {
            min: [0.4, 0., 0.3],
            max: [1.2, 0.06, 0.7],
            kind: Kind::Plate(1),
            place: Some(0),
            district: Some(0),
        };
        let fit = ottospace_core::scene::Fit { distance: 1.5, target: [0.8, 0., 0.5], lower: 0. };
        let seen = |blocks: Vec<Block>| Scene {
            blocks,
            camera: Some(fit.camera(&View::default(), 1.6)),
            fit: Some(fit),
            ..Scene::default()
        };
        let scene = seen(vec![plinth]);
        let (w, h) = (640, 400);
        let sign = ottospace_core::city_walls::signs(&scene, |_| Some(wide), [w as f32, h as f32], 1.)[0];
        let label = || Label {
            text: "SRC".into(),
            origin: sign.origin,
            across: sign.across,
            up: sign.up,
            em: sign.em,
            colour: [1.; 4],
            on_top: false,
            backing: None,
        };
        let white = |scene: &Scene, name: &str| {
            let p = gpu.render(scene, w, h, 1., false, &[label()]).unwrap();
            if let Some(dir) = std::env::var_os("CITY_PICTURE") {
                std::fs::write(std::path::Path::new(&dir).join(format!("wall-{name}.bmp")), bmp(&p)).unwrap();
            }
            let [x, y, rw, rh] = sign.rect.map(|v| v);
            let (x0, y0) = ((x * w as f32) as u32, (y * h as f32) as u32);
            let (x1, y1) = (((x + rw) * w as f32) as u32, ((y + rh) * h as f32) as u32);
            (y0..y1.min(h))
                .flat_map(|py| (x0..x1.min(w)).map(move |px| (px, py)))
                .filter(|(px, py)| p.bgra[((py * w + px) * 4) as usize..][..3].iter().all(|c| *c > 150))
                .count()
        };
        let drawn = white(&scene, "named");
        assert!(drawn > 40, "the name drawn: {drawn} white pixels");
        let camera = scene.camera.unwrap();
        let middle: [f32; 3] =
            std::array::from_fn(|i| sign.origin[i] + sign.across[i] * sign.width / 2. + [0., sign.em / 2., 0.][i]);
        let to_eye: [f32; 3] = std::array::from_fn(|i| camera.eye[i] - middle[i]);
        let on: [f32; 3] = std::array::from_fn(|i| middle[i] + to_eye[i] * 0.3);
        let tower = Block {
            min: [on[0] - 0.08, 0., on[2] - 0.02],
            max: [on[0] + 0.08, 1., on[2] + 0.02],
            kind: Kind::Building,
            place: Some(1),
            district: None,
        };
        let behind = seen(vec![plinth, tower]);
        assert!(ottospace_core::city_walls::hidden(&behind, &sign));
        assert_eq!(white(&behind, "hidden"), 0, "the tower hides it");
    }

    /// A file's label is drawn on top, on its pill: a tower in front of its box dims it, never
    /// clips it. Pixels over its pill compared with the same picture unlabelled: lighter where its
    /// letters are, darker where its pill is. No GPU or no font: nothing to check.
    /// `CITY_PICTURE=<dir>` writes them.
    #[test]
    fn a_label_is_drawn_on_top_on_its_pill_and_dimmed_behind_a_tower() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let Some(wide) = gpu.measure("SRC") else { return eprintln!("no font: skipped") };
        let low = Block {
            min: [0.74, 0., 0.45],
            max: [0.86, 0.05, 0.55],
            kind: Kind::Building,
            place: Some(0),
            district: Some(0),
        };
        let fit = ottospace_core::scene::Fit { distance: 1.5, target: [0.8, 0., 0.5], lower: 0. };
        let seen = |blocks: Vec<Block>| Scene {
            blocks,
            camera: Some(fit.camera(&View::default(), 1.6)),
            fit: Some(fit),
            ..Scene::default()
        };
        let (w, h) = (640, 400);
        let scene = seen(vec![low]);
        let sign =
            ottospace_core::city_walls::billboards(&scene, |_| Some(wide), [w as f32, h as f32], 1., &[], false, &[])
                [0];
        let camera = scene.camera.unwrap();
        let on: [f32; 3] = std::array::from_fn(|i| sign.anchor[i] + (camera.eye[i] - sign.anchor[i]) * 0.3);
        let tower = Block {
            min: [on[0] - 0.3, 0., on[2] - 0.02],
            max: [on[0] + 0.3, 1., on[2] + 0.02],
            kind: Kind::Building,
            place: Some(1),
            district: None,
        };
        let behind = seen(vec![low, tower]);
        assert!(
            !ottospace_core::city_walls::hidden(&scene, &sign) && ottospace_core::city_walls::hidden(&behind, &sign)
        );
        let label = |dim: f32| Label {
            text: "SRC".into(),
            origin: sign.origin,
            across: sign.across,
            up: sign.up,
            em: sign.em,
            colour: [1., 1., 1., dim],
            on_top: true,
            backing: Some([0., 0., 0., 0.78 * dim]),
        };
        // Over its pill: how many pixels its letters lighten, and its pill darkens.
        let marks = |scene: &Scene, dim: f32, name: &str| {
            let picture = |labels: &[Label]| gpu.render(scene, w, h, 1., true, labels).unwrap();
            let (plain, named) = (picture(&[]), picture(&[label(dim)]));
            if let Some(dir) = std::env::var_os("CITY_PICTURE") {
                std::fs::write(std::path::Path::new(&dir).join(format!("label-{name}.bmp")), bmp(&named)).unwrap();
            }
            let [x, y, rw, rh] = sign.rect;
            let (x0, y0) = ((x * w as f32) as u32, (y * h as f32) as u32);
            let (x1, y1) = (((x + rw) * w as f32) as u32, ((y + rh) * h as f32) as u32);
            let light = |p: &Picture, px: u32, py: u32| -> i32 {
                p.bgra[((py * w + px) * 4) as usize..][..3].iter().map(|c| i32::from(*c)).sum()
            };
            let pixels: Vec<(u32, u32)> =
                (y0..y1.min(h)).flat_map(|py| (x0..x1.min(w)).map(move |px| (px, py))).collect();
            let lighter =
                pixels.iter().filter(|(px, py)| light(&named, *px, *py) > light(&plain, *px, *py) + 120).count();
            let darker =
                pixels.iter().filter(|(px, py)| light(&named, *px, *py) + 20 < light(&plain, *px, *py)).count();
            (lighter, darker)
        };
        let (lit, _) = marks(&scene, 1., "shown");
        let (dimmed, pill) = marks(&behind, crate::city::DIMMED, "dimmed");
        assert!(lit > 30, "drawn: {lit}");
        assert!(dimmed > 10 && dimmed < lit, "drawn behind the tower, dimmed: {dimmed} of {lit}");
        assert!(pill > 30, "its pill darkens the tower behind it: {pill}");
    }

    /// A picture drawn straight into a target (a live layer's drawable) makes no read back: at 4K
    /// its texture and buffer are 63 MB. The next picture read back makes them, and matches.
    #[test]
    fn a_picture_drawn_into_a_target_makes_no_read_back() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let files: Vec<(String, u64)> = (0..300).map(|i| (format!("d{}/f{i}.rs", i % 5), 300 + i * 97)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View::default());
        let boxes = Boxes::new(&scene, true);
        let size = wgpu::Extent3d { width: 320, height: 200, depth_or_array_layers: 1 };
        let drawable = texture(&gpu.device, size, FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let view = drawable.create_view(&Default::default());
        gpu.checked(|| gpu.draw(&scene, &boxes, 320, 200, 1., false, &[], Some(&view))).unwrap();
        assert!(gpu.kept.borrow().targets.as_ref().is_some_and(|t| t.back.is_none()), "a read back was made");
        let read = gpu.render_boxes(&scene, &boxes, 320, 200, 1., false, &[]).unwrap();
        assert!(gpu.kept.borrow().targets.as_ref().is_some_and(|t| t.back.is_some()));
        let neon = gpu.render_boxes(&scene, &boxes, 320, 200, 1., true, &[]).unwrap();
        assert!(neon.bgra != read.bgra, "the same geometry takes the new palette");
        assert!(read.bgra == gpu.render(&scene, 320, 200, 1., true, &[]).unwrap().bgra, "the picture differs");
    }

    /// A 32-bit BMP, top row first: enough to look at a picture.
    pub(crate) fn bmp(p: &Picture) -> Vec<u8> {
        let size = 54 + p.bgra.len() as u32;
        let mut out = b"BM".to_vec();
        for v in [size, 0, 54, 40, p.width, (-(p.height as i32)) as u32] {
            out.extend(v.to_le_bytes());
        }
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        for v in [0u32, p.bgra.len() as u32, 2835, 2835, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        out.extend(&p.bgra);
        out
    }
}
