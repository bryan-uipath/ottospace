//! The code city's picture: the core's scene (`ottospace_core::scene`) as the boxes and quads the
//! shared renderer draws (`boxes_gpu`), run on a thread of its own; a still picture, made again only
//! when the scene or its size changes.

use std::collections::HashMap;

use ottospace_core::city_layers::Rest;
use ottospace_core::ranges::{At, Bar, TURNS, Tone};
use ottospace_core::scene::{Block, Kind, Layer, ROWS, Row, RowOf, Scene};
use ottospace_core::space::Camera;
use ottospace_core::theme::{self, Token};

use crate::boxes_gpu::{Gpu, Instance, Look, Picture, Shown, Standing, on_ground, rgb};
use crate::city_text::Label;

/// How opaque a glass building's faces are (the original city's are 0.92; the owner asked for a
/// little more see-through): its edges are whole.
const GLASS: f32 = 0.8;
/// An unchanged building under the changes layer (`review`): glass this see-through, its colours
/// most of the way to the ground's, so the changed ones stand out.
const DIMMED_GLASS: f32 = 0.35;
/// One the change leaves alone, as the user picked (`city_layers::Rest`). Below `Glass` its edges fade too
/// (`boxes_gpu`'s `fs`): whole, a thousand of them hide what changed.
fn rest_glass(rest: Rest) -> f32 {
    match rest {
        Rest::Solid => 1.,
        Rest::Glass => DIMMED_GLASS,
        Rest::Faint => 0.1,
        Rest::Outlines => 0.,
    }
}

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
        let deep = near + ring.radius * ottospace_core::ranges::DEEP;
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
            // The nearer of its sides is the one seen.
            let away = |[x, _, z]: [f32; 3]| (x - camera.eye[0]).hypot(z - camera.eye[2]);
            let side = if away(p(left, 0., near)) < away(p(right, 0., near)) { left } else { right };
            // Its roof, from over it only: these quads write no depth.
            let roof = if camera.eye[1] > p(left, h, near)[1] { shown } else { 0. };
            bars.push((
                away(foot),
                [
                    face([p(side, 0., near), p(side, 0., deep), p(side, h, near)], 3.),
                    face([p(left, 0., near), p(right, 0., near), p(left, h, near)], 1.),
                    quad([p(left, h, near), p(right, h, near), p(left, h, deep)], colour, strength, 4., h, roof),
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
        let shown = ring.shown(ring.point(turn, 0.5, 0., ring.radius), camera.eye);
        let half = ring.square() / 2.;
        let p = |along: f32, up: f32| ring.point(turn, along, up, ring.radius);
        let corners = [p(0.5 - half, 0.5), p(0.5 + half, 0.5), p(0.5 - half, 1.5)];
        // Last: the mark is what to see, faint.
        quads.push(quad(corners, ink(Token::SkylineMark), 0.32 * quiet, 2., 1.5, shown));
    }
    quads
}

/// A box's top and edge, picked for a dark ground, as this theme's city has them.
fn lit((top, edge): (u32, u32)) -> ([f32; 3], [f32; 3]) {
    (rgb(crate::look::by_day(top)), rgb(crate::look::by_day(edge)))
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

/// A city's boxes as instances, but for where they stand: their colours, rise delays and how
/// opaque, the solid first, then the glass. Made once a layout (`Boxes::new`); a camera move only
/// orders the glass and copies each box's corners.
pub struct Boxes {
    base: Vec<Instance>,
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
    insets: Vec<(usize, Instance)>,
    /// Each changed building's footprint, a faint glow of its change's colour on the ground round
    /// its foot: new work is at a building's base.
    footprints: Vec<(usize, Instance)>,
    /// `change_dots` on: insets lit and `MIN_INSET_PX` at the least, and footprints.
    dots: bool,
}

impl Boxes {
    pub fn new(scene: &Scene, glass: bool) -> Self {
        Self::for_city(
            scene,
            (glass, Rest::Glass, false),
            &Default::default(),
            &Default::default(),
            &scene.blocks,
            false,
        )
    }

    pub fn for_city(
        scene: &Scene,
        // `heat`: its buildings' colours are a layer's heat, which a change dims in none, solid but where it changed one.
        (glass, rest, heat): (bool, Rest, bool),
        plan: &ottospace_core::atlas::Atlas,
        changes: &crate::city::Changes,
        uncut: &[Block],
        dots: bool,
    ) -> Self {
        let delays = scene.rise_delays();
        let review = !scene.changes.is_empty();
        let rest = if heat { Rest::Solid } else { rest };
        let changed = |i: usize| scene.changes.get(i).is_some_and(Option::is_some);
        let ground = on_ground(0x111115);
        let tint = |i: usize| {
            let original = scene.tints.get(i).copied().flatten();
            if review && !heat && (scene.blocks[i].kind == Kind::Building || changed(i)) {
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
                // A folder's, always solid: how much of itself it keeps (`boxes_gpu`'s `fs`).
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
            // Under heat its heat's: a roof is most of a building seen from above, and brighter than its walls.
            let kind = scene.caps.get(i).copied().flatten().map(|kind| kind.colour());
            let roof = if heat { tint(i).map(|(top, _)| top) } else { kind };
            let cap = roof.filter(|_| !changed(i)).map(|colour| {
                let [r, g, b] = rgb(crate::look::by_day(colour));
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
            // the way to white (its stub, and all under heat, in the block's own), rising from the building's floor.
            let slices = layers.iter().map(|l| {
                (
                    Some(l.y),
                    l.colour.filter(|_| !heat).map(|c| (c, ottospace_core::palette::dim(c, 0xffffff))).or(tint(i)),
                )
            });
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

    /// `scene`'s camera, if these are its boxes.
    fn camera_of(&self, scene: &Scene) -> Result<Camera, String> {
        if self.blocks != scene.blocks.len() {
            return Err("boxes of another scene".into());
        }
        scene.camera.ok_or_else(|| "no camera".into())
    }

    /// `scene`'s boxes and quads as a picture `height` pixels high draws them.
    pub(crate) fn shown(&self, scene: &Scene, look: &Look, height: u32) -> Shown {
        let camera = &look.camera;
        // The solid boxes first; then the glass ones, the farthest first, each over what is behind
        // it. Each as made once (`Boxes`), standing where the scene has it (a lit one's line of
        // sight may cut others down).
        let far = |i: &u32| {
            let top = scene.blocks[self.owner[*i as usize] as usize].top();
            // Farthest first: a distance's bits order as it does (never negative).
            std::cmp::Reverse((0..3).map(|k| (top[k] - camera.eye[k]).powi(2)).sum::<f32>().to_bits())
        };
        // Only the boxes drawn at this level of detail (`Scene::shown`), and a stratum only below
        // its building's top (a lit building's line of sight may cut it down).
        let shown = |i: &&u32| {
            let block = self.owner[**i as usize] as usize;
            let below = self.layer[**i as usize].is_none_or(|y| y[0] < scene.blocks[block].max[1]);
            below && scene.is_shown(block)
        };
        let mut clear: Vec<u32> = self.glass.iter().filter(shown).copied().collect();
        clear.sort_by_cached_key(far);
        let solid: Vec<u32> = self.solid.iter().filter(shown).copied().collect();
        // Each occupied building's colour, its first agent's, by block: every box asks.
        let mut there = vec![None; if scene.perched.is_empty() { 0 } else { scene.blocks.len() }];
        for &(at, colour) in &scene.perched {
            there[at].get_or_insert(colour);
        }
        let placed = |i: &u32| {
            let block = self.owner[*i as usize] as usize;
            let (b, mut one) = (&scene.blocks[block], self.base[*i as usize]);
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
            if let Some(y) = self.layer[*i as usize] {
                (one[1], one[4]) = (y[0], y[1].min(b.max[1]));
            }
            // A cap, on the highest part shown, as thick as the building now stands (a line of sight
            // may cut it).
            if one[20] > 0. {
                one[20] = if self.above[*i as usize] >= b.max[1] { cap(b) } else { 0. };
            }
            one
        };
        // The agents' places, solid, after the solid boxes: a glowing roof or a page of code each.
        let mut perches = perches(scene);
        perches.extend(worked(scene));
        perches.extend(self.insets.iter().filter_map(|&(i, mut inset)| {
            let block = &scene.blocks[i];
            if !scene.is_shown(i) {
                return None;
            }
            if self.dots {
                legible(&mut inset, block, least_units(block, camera, height));
            } else {
                inset[4] = inset[4].min(block.max[1]);
            }
            (inset[4] > inset[1]).then_some(inset)
        }));
        // A footprint on the ground, a couple of pixels thick at any zoom.
        perches.extend(self.footprints.iter().filter_map(|&(i, mut foot)| {
            let block = &scene.blocks[i];
            if !scene.is_shown(i) {
                return None;
            }
            let thick = (least_units(block, camera, height) / 3.).min(block.max[1] - block.min[1]);
            (foot[1], foot[4]) = (block.min[1], block.min[1] + thick);
            (foot[4] > foot[1]).then_some(foot)
        }));
        let count = (solid.len() + perches.len()) as u32;
        let instances = (solid.iter().map(placed)).chain(perches).chain(clear.iter().map(placed)).collect();
        Shown { instances, solid: count, quads: standing(scene, look.synthwave) }
    }
}

impl Gpu {
    /// One draw of a one-box city at 16×16, its picture dropped: the first picture shown pays no
    /// first draw's setup (60 ms in the bench). Its failure is no failure of the GPU.
    pub fn warm(&self) {
        let one = ottospace_core::atlas::atlas(&ottospace_core::atlas::repo(&[("a/b.rs".into(), 900)]));
        let scene = ottospace_core::scene::scene(&one, &[], 1., &ottospace_core::space::View::default());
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
        let look = Look { camera: boxes.camera_of(scene)?, rise, synthwave, labels };
        self.present(surface, &look, |height| boxes.shown(scene, &look, height))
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
        let look = Look { camera: boxes.camera_of(scene)?, rise, synthwave, labels };
        self.picture(&look, width, height, |height| boxes.shown(scene, &look, height))
    }
}

fn instance(
    block: &Block,
    delay: f32,
    tint: Option<([f32; 3], [f32; 3])>,
    alpha: f32,
    base: f32,
    cap: Option<[f32; 4]>,
) -> Instance {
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
fn inhabited(b: &Block, colour: u32, one: Instance) -> Instance {
    let mix = |t| ottospace_core::strata::mix(crate::look::on_dark::hex(Token::CityTenanted), colour, t);
    let body = if matches!(b.kind, Kind::Plate(_)) { mix(0.12) } else { mix(0.32) };
    instance(&Block { kind: Kind::Lit(colour), ..*b }, one[13], Some(lit((body, colour))), one[15], one[16], None)
}

/// The agents' places (`Scene::perched`), each shown once, its first agent's: its roof glowing in
/// its colour (a slab over its top, edged whiter). Lit (unfogged), standing (no rise), depth tested as
/// any box. A folder has none: it is tinted (`inhabited`). Its disc's light is the window's (`city::shine`).
fn perches(scene: &Scene) -> Vec<Instance> {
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
fn worked(scene: &Scene) -> Vec<Instance> {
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
fn legible(inset: &mut Instance, block: &Block, least: f32) {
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ottospace_core::atlas;
    use ottospace_core::space::View;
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
            kept: false,
        };
        scene.changes = ottospace_core::review::block_changes(&plan, &scene.blocks, std::slice::from_ref(&file));
        let changes = crate::city::Changes::of(&[file], None);
        let uncut = scene.blocks.clone();
        for b in &mut scene.blocks {
            b.max[1] = (b.min[1] + b.max[1]) / 2.;
        }
        let boxes = Boxes::for_city(&scene, (false, Rest::Faint, false), &plan, &changes, &uncut, true);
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
            kept: false,
        };
        let moved = crate::city::Changes::of(&[file("a/b.rs", Some("c/b.rs"))], None);
        assert_eq!([moved.kept("a/", Rest::Outlines), moved.kept("c/", Rest::Outlines)], [1., 1.], "left, too");
        let changed = [file("a/b.rs", None)];
        let changes = crate::city::Changes::of(&changed, None);
        assert!(changes.kept("c/", Rest::Outlines) < 1.);

        let mut scene = ottospace_core::scene::scene(&plan, &[], 1.6, &View::default());
        scene.changes = block_changes(&plan, &scene.blocks, &changed);
        // Glass, but under heat, which is their colour: the changed one alone.
        let glass = |heat| {
            Boxes::for_city(&scene, (false, Rest::Outlines, heat), &plan, &changes, &scene.blocks, false).glass.len()
        };
        assert!(glass(false) > 1 && glass(true) == 1, "{} and {}", glass(false), glass(true));
        let Ok(gpu) = Gpu::new() else { return eprintln!("no GPU: skipped") };
        let (w, h) = (320, 200);
        let draw = |scene: &Scene| {
            let boxes = Boxes::for_city(scene, (false, Rest::Outlines, false), &plan, &changes, &scene.blocks, false);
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
        let fit = ottospace_core::space::Fit { distance: 1.5, target: [0.8, 0., 0.5], lower: 0. };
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
        let fit = ottospace_core::space::Fit { distance: 1.5, target: [0.8, 0., 0.5], lower: 0. };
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
