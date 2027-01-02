//! Boxes on a floor, drawn on the GPU (wgpu, whichever backend the platform has): a depth buffer, 4×
//! multisampling, a light from above, edge lines, glass, text and fog into the background, read back as
//! BGRA for GPUI to paint or straight into a live layer. What stands where is the caller's: the code
//! city's is `city_gpu`.

use ottospace_core::space::Camera;
use ottospace_core::theme;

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
    /// Of it: the boxes' instances (and quads) ordered and placed, and textures and buffers made.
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
pub(crate) type Instance = [f32; 21];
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
    // A roof not up yet is a tile on the ground: it comes with the rise.
    out.look = vec3(look.xy, look.z * select(1., smoothstep(0., 0.3, grown), look.x == 4.));
    return out;
}

fn segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let t = clamp(dot(p - a, b - a) / dot(b - a, b - a), 0., 1.);
    return distance(p, a + (b - a) * t);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let ground = frame.background.rgb;
    // Paint, as it is: a sign on a roof, a belt's arrows (`factory_floor`).
    if in.look.x == 5. {
        return vec4(in.colour.rgb, in.colour.a);
    }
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

/// A quad: corner, across, up, colour, look.
pub(crate) type Standing = [f32; 16];

/// What a picture draws: `solid` boxes, then the glass ones, the farthest first; and quads that
/// stand in the world, the farthest first.
pub(crate) struct Shown {
    pub(crate) instances: Vec<Instance>,
    pub(crate) solid: u32,
    pub(crate) quads: Vec<Standing>,
}

/// How a picture is seen: from where, how far through its boxes' rise (1: standing), in which
/// palette, and the text in it.
pub(crate) struct Look<'a> {
    pub(crate) camera: Camera,
    pub(crate) rise: f32,
    pub(crate) synthwave: bool,
    pub(crate) labels: &'a [Label],
}

pub(crate) fn rgb(hex: u32) -> [f32; 3] {
    let c = crate::look::rgb(hex);
    [c.r, c.g, c.b]
}

/// `hex`, picked against our own ground, on the theme's (`palette::on_ground`).
pub(crate) fn on_ground(hex: u32) -> u32 {
    ottospace_core::palette::on_ground(hex, crate::look::on_dark::hex(theme::BACKGROUND))
}

/// A live layer gave no drawable this time (`Gpu::present`): not a failure of the picture.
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
                        array_stride: size_of::<Instance>() as u64,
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

    /// A surface over a live layer's `CAMetalLayer` (`ottospace_mac::live_layer`), to draw to
    /// with `present`.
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

    /// What `shown` gives for a picture's height, drawn straight into `surface`'s next drawable and
    /// presented: no read back.
    pub(crate) fn present(
        &self,
        surface: &wgpu::Surface<'static>,
        look: &Look,
        shown: impl FnOnce(u32) -> Shown,
    ) -> Result<Picture, String> {
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            other => return Err(format!("{NO_DRAWABLE}: {other:?}")),
        };
        let (width, height) = (frame.texture.width(), frame.texture.height());
        let view = frame.texture.create_view(&Default::default());
        let picture = self.checked(|| self.draw(look, width, height, Some(&view), shown))?;
        self.queue.present(frame);
        Ok(picture)
    }

    /// What `shown` gives for `height`, as a picture `width` × `height` pixels read back.
    pub(crate) fn picture(
        &self,
        look: &Look,
        width: u32,
        height: u32,
        shown: impl FnOnce(u32) -> Shown,
    ) -> Result<Picture, String> {
        self.checked(|| self.draw(look, width, height, None, shown))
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
    fn draw(
        &self,
        look: &Look,
        width: u32,
        height: u32,
        into: Option<&wgpu::TextureView>,
        shown: impl FnOnce(u32) -> Shown,
    ) -> Result<Picture, String> {
        let prepared = std::time::Instant::now();
        let &Look { camera, rise, synthwave, labels } = look;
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
        let boxing = std::time::Instant::now();
        let Shown { instances: data, solid: solid_count, quads: standing } = shown(height);
        let bytes_of = bytes(data.as_flattened());
        let boxes_us = boxing.elapsed().as_micros() as u64;
        let allocating = std::time::Instant::now();
        if kept.instances.as_ref().is_none_or(|b| b.size() < bytes_of.len() as u64) {
            kept.instances =
                Some(buffer(device, data.as_flattened(), wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST));
        }
        alloc_us += allocating.elapsed().as_micros() as u64;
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
            let glass = solid_count..data.len() as u32;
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

/// `values` as the GPU reads them, in place: no copy (a byte at a time cost half a dev build's picture).
fn bytes(values: &[f32]) -> &[u8] {
    bytemuck::cast_slice(values)
}

fn buffer(device: &wgpu::Device, values: &[f32], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let size = (values.len() as u64 * 4).max(16);
    device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_gpu::Boxes;
    use ottospace_core::atlas;
    use ottospace_core::space::View;

    /// A picture drawn straight into a target (a live layer's drawable) makes no read back: at 4K
    /// its texture and buffer are 63 MB. The next picture read back makes them, and matches.
    #[test]
    fn a_picture_drawn_into_a_target_makes_no_read_back() {
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let files: Vec<(String, u64)> = (0..300).map(|i| (format!("d{}/f{i}.rs", i % 5), 300 + i * 97)).collect();
        let plan = atlas::atlas(&atlas::repo(&files));
        let scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View::default());
        let boxes = Boxes::new(&scene, true);
        let look = Look { camera: scene.camera.unwrap(), rise: 1., synthwave: false, labels: &[] };
        let size = wgpu::Extent3d { width: 320, height: 200, depth_or_array_layers: 1 };
        let drawable = texture(&gpu.device, size, FORMAT, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let view = drawable.create_view(&Default::default());
        gpu.checked(|| gpu.draw(&look, 320, 200, Some(&view), |height| boxes.shown(&scene, &look, height))).unwrap();
        assert!(gpu.kept.borrow().targets.as_ref().is_some_and(|t| t.back.is_none()), "a read back was made");
        let read = gpu.render_boxes(&scene, &boxes, 320, 200, 1., false, &[]).unwrap();
        assert!(gpu.kept.borrow().targets.as_ref().is_some_and(|t| t.back.is_some()));
        let neon = gpu.render_boxes(&scene, &boxes, 320, 200, 1., true, &[]).unwrap();
        assert!(neon.bgra != read.bgra, "the same geometry takes the new palette");
        assert!(read.bgra == gpu.render(&scene, 320, 200, 1., true, &[]).unwrap().bgra, "the picture differs");
    }
}
