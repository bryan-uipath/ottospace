//! A factory's file as its city (`factories` flag; the core's `factory_city` says where each thing stands):
//! its picture, made on a thread of its own with the code city's GPU, names and a card over it, and the
//! pointer. Its repository's own code city stands where the work ends, drawn by the code city's boxes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Corners, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    RenderImage, ScrollDelta, ScrollWheelEvent, Window, canvas, div, point, prelude::*, px, relative, svg,
};
use ottospace_core::atlas::Atlas;
use ottospace_core::city_colours::{self, FolderColours};
use ottospace_core::city_layers::Rest;
use ottospace_core::factories::{Decision, Factory, Kind, Role, Station};
use ottospace_core::factory_city::{Belt, Canvas, FLAT, Plan, Site, Step};
use ottospace_core::factory_log::{Entry, How, Packet, PacketId, Run};
use ottospace_core::factory_work::{Demo, Held, Rides, Tone, Work};
use ottospace_core::inline_input::InlineInput;
use ottospace_core::model::factory_run::Power;
use ottospace_core::motion::Anim;
use ottospace_core::palette::dim;
use ottospace_core::pr_links::Link;
use ottospace_core::progress;
use ottospace_core::space::{Camera, Solid, View, WIDE};
use ottospace_core::theme::Token;
use ottospace_core::{Action, Origin, PaneId, city_kinds, lod, scene, theme, transcript};

use crate::boxes_gpu::{Gpu, Instance, Look, Shown, Standing};
use crate::city::{
    CLICK_SLOP, ORBIT_PER_POINT, SharedGpu, ZOOM_PER_LINE, ZOOM_PER_POINT, latest_each, shares, synthwave,
};
use crate::city_gpu::Boxes;
use crate::look::{hex, rgb};
use crate::motion::Clock;
use crate::{Workspace, ui};

/// Lines from -1 to 1 (right, up).
type Sign = Vec<Vec<[f32; 2]>>;

/// What a picture is of: another one is asked for when this differs.
#[derive(Clone, PartialEq)]
struct Key {
    plan: Plan,
    /// Each station's sign.
    signs: Vec<Sign>,
    canvas: Canvas,
    work: Work,
    /// The stations something is wrong with, and the one picked.
    broken: Vec<usize>,
    picked: Option<usize>,
    /// In device pixels.
    size: (u32, u32),
    theme: usize,
    synthwave: bool,
    folders: Vec<(String, String)>,
    glass: bool,
    /// Its repository's plan, by address: another once its files change.
    code: Option<usize>,
}

impl Key {
    /// Its plan as drawn: with what its stations hold, and flat from above.
    fn drawn(&self) -> Plan {
        let plan = self.plan.clone().holding(&self.work);
        if self.canvas.flat { plan.flat() } else { plan }
    }
}

struct Job {
    pane: PaneId,
    key: Key,
    code: Option<Arc<Atlas>>,
}

type Made = (Job, Option<Result<Arc<RenderImage>, String>>);

struct Painter {
    jobs: Sender<Job>,
    made: Receiver<Made>,
}

/// A pane's city as last drawn.
#[derive(Default)]
struct Floor {
    asked: Option<Key>,
    /// The picture, what it is of, and its camera.
    shown: Option<(Arc<RenderImage>, Key, Camera)>,
    failed: bool,
    bounds: Bounds<Pixels>,
}

/// A press on a city, held.
#[derive(Clone, Copy)]
struct Drag {
    pane: PaneId,
    button: MouseButton,
    from: Point<Pixels>,
    last: Point<Pixels>,
    moving: bool,
    /// On its time bar, not over the city.
    time: bool,
}

#[derive(Default)]
pub struct Floors {
    /// Started at the first city drawn.
    painter: RefCell<Option<Painter>>,
    drawn: RefCell<HashMap<PaneId, Floor>>,
    drag: Option<Drag>,
    opens: u64,
    /// The made-up work playing, a pane's each, and the panes where it is over.
    demos: RefCell<HashMap<PaneId, Play>>,
    over: RefCell<Vec<PaneId>>,
    rides: RefCell<HashMap<PaneId, Riding>>,
    pub(crate) past: crate::factory_past::Pasts,
}

/// The packets on their way over a pane's city.
#[derive(Default)]
struct Riding {
    /// The factory's file and its hash: another's has other belts.
    of: (String, String),
    rides: Vec<(Rides, Clock)>,
    /// How far those before rolled each belt: its arrows stay where they came to.
    rolled: Vec<f32>,
}

fn rides_of(factory: &Factory) -> (String, String) {
    (factory.file.clone(), factory.hash.clone())
}

struct Play {
    demo: Demo,
    seconds: f32,
    /// When most waits: its still, under Reduce Motion.
    fullest: f32,
    clock: Clock,
}

fn painter(gpu: SharedGpu, bell: Arc<ottospace_mac::wake::Bell>) -> Painter {
    // Its repository's city as last laid out: a turn of the camera lays out none.
    let mut town = None;
    let make = move |job: &Job| {
        gpu.with(|gpu| {
            let key = &job.key;
            let of = (key.code, key.glass, key.theme, key.folders.clone());
            if town.as_ref().is_none_or(|(was, _)| *was != of) {
                town = job.code.as_ref().map(|atlas| (of, Town::of(atlas, key)));
            }
            let town = town.as_ref().map(|(_, town)| town);
            picture(gpu, key, town)
        })
    };
    let (jobs, made) = latest_each(
        |job: &Job| job.pane,
        make,
        move || {
            ottospace_mac::wake::post();
            bell.ring();
        },
    );
    Painter { jobs, made }
}

/// The repository's code city, laid out and coloured as its own pane's.
struct Town {
    layout: scene::Layout,
    boxes: Boxes,
    tree: lod::Tree,
    /// Its boxes as last stood: work moves past it many times a second, the camera at rest.
    stood: RefCell<Option<(Stand, (usize, Vec<Instance>))>>,
}

/// What a town's boxes stand by: its site, the camera, from above, synthwave, the picture's height.
type Stand = (Solid, Camera, bool, bool, u32);

impl Town {
    fn of(atlas: &Arc<Atlas>, key: &Key) -> Town {
        let layout = scene::layout(atlas, &[], 1.6, 0.);
        let rule = FolderColours::new(&key.folders.iter().cloned().collect());
        let rule = rule.unwrap_or_else(|_| FolderColours::built_in());
        let mut scene = layout.scene(&View::default());
        scene.tints = city_colours::tints(atlas, &layout.blocks, &rule);
        scene.caps = city_kinds::caps(atlas, &scene.blocks);
        let changes = Default::default();
        let boxes = Boxes::for_city(&scene, (key.glass, Rest::Glass, false), atlas, &changes, &layout.blocks, false);
        Town { boxes, tree: lod::Tree::new(atlas, &layout.blocks), layout, stood: RefCell::default() }
    }

    /// Its boxes standing on `site`, as `camera` sees them from there: how many are solid, and all.
    fn on(&self, site: &Solid, camera: &Camera, flat: bool, look: &Look, height: u32) -> (usize, Vec<Instance>) {
        let by = (*site, *camera, flat, look.synthwave, height);
        if let Some((_, stood)) = self.stood.borrow().as_ref().filter(|(was, _)| *was == by) {
            return stood.clone();
        }
        // The city's own plan is `WIDE` by 1: as large as fits, in the site's middle.
        let (wide, deep) = (site.max[0] - site.min[0], site.max[2] - site.min[2]);
        let scale = (wide / WIDE).min(deep) * 0.94;
        let [x, y, z] = site.top();
        let foot = [x - WIDE / 2. * scale, y, z - 0.5 * scale];
        let there = |p: [f32; 3]| std::array::from_fn(|i| (p[i] - foot[i]) / scale);
        let seen = Camera {
            eye: there(camera.eye),
            target: there(camera.target),
            near: camera.near / scale,
            far: camera.far / scale,
            ..*camera
        };
        let mut scene = self.layout.scene(&View::default());
        scene.camera = Some(seen);
        // Boxes too small to see here stand for what is in them, as in its own pane.
        let (detail, _) = self.tree.select(&seen, height as f32, 0, None);
        (scene.shown, scene.glow) = self.tree.apply(&mut scene.blocks, &detail, 0, 0);
        let shown = self.boxes.shown(&scene, &Look { camera: seen, ..*look }, height);
        let tall = scale * if flat { FLAT } else { 1. };
        let mut all = shown.instances;
        for one in &mut all {
            for at in [0, 3] {
                one[at] = foot[0] + one[at] * scale;
                one[at + 1] = foot[1] + one[at + 1] * tall;
                one[at + 2] = foot[2] + one[at + 2] * scale;
            }
            one[16] = foot[1] + one[16] * tall;
            one[20] *= tall;
        }
        let stood = (shown.solid as usize, all);
        self.stood.replace(Some((by, stood.clone())));
        stood
    }
}

/// A station's colour: what it does with work.
fn colour(role: Role) -> u32 {
    hex(match role {
        Role::Produce => Token::FactoryProduce,
        Role::Queue => Token::FactoryQueue,
        Role::Act => Token::FactoryAct,
        Role::Inspect => Token::FactoryInspect,
    })
}

/// A standing box: `top` its colour, `edge` its lines', `cap` its roof's colour and how thick.
fn slab(solid: &Solid, top: u32, edge: u32, sides: f32, lit: f32, cap: Option<(u32, f32)>) -> Instance {
    let c = crate::boxes_gpu::rgb;
    let ([r, g, b], [er, eg, eb]) = (c(top), c(edge));
    let ([x0, y0, z0], [x1, y1, z1]) = (solid.min, solid.max);
    let ([cr, cg, cb], high) = cap.map_or(([0.; 3], 0.), |(hex, high)| (c(hex), high));
    [x0, y0, z0, x1, y1, z1, r, g, b, lit, er, eg, eb, -1., sides, 1., y0, cr, cg, cb, high]
}

/// A stroke on the ground plane at height `y`, from `a` to `b`, `wide` across.
fn stroke(a: [f32; 2], b: [f32; 2], y: f32, wide: f32, hex: u32) -> Standing {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let long = dx.hypot(dz).max(1e-6);
    // Longer at each end, so two that meet leave no notch; a curve's short ones barely.
    let more = (wide / 2.).min(long * 0.15);
    let (ux, uz) = (dx / long * wide / 2., dz / long * wide / 2.);
    let (ex, ez) = (dx / long * more, dz / long * more);
    let [r, g, b_] = crate::boxes_gpu::rgb(hex);
    [a[0] - ex + uz, y, a[1] - ez - ux, dx + 2. * ex, 0., dz + 2. * ez, -2. * uz, 0., 2. * ux, r, g, b_, 1., 5., 0., 1.]
}

/// The sign on a station's roof.
fn sign(kind: &Kind, role: Role) -> Sign {
    let ring = |x: f32, y: f32, r: f32| -> Vec<[f32; 2]> {
        (0..=32)
            .map(|i| (i as f32 / 32. * std::f32::consts::TAU).sin_cos())
            .map(|(s, c)| [x + r * s, y + r * c])
            .collect()
    };
    match (kind, role) {
        // A clock: it runs on its own time.
        (Kind::Routine { .. }, _) => vec![ring(0., 0., 0.85), vec![[0., 0.5], [0., 0.], [0.4, -0.15]]],
        // What waits, one over another.
        (Kind::Queue { .. }, _) => [0.6, 0., -0.6].map(|y| vec![[-0.8, y], [0.8, y]]).to_vec(),
        // Into what is there: landed.
        (Kind::Gate { .. }, _) => {
            vec![
                vec![[0., 0.85], [0., -0.25]],
                vec![[-0.45, 0.15], [0., -0.3], [0.45, 0.15]],
                vec![[-0.8, -0.8], [0.8, -0.8]],
            ]
        }
        // A glass over it.
        (_, Role::Inspect) => vec![ring(-0.2, 0.2, 0.6), vec![[0.25, -0.25], [0.85, -0.85]]],
        // Code.
        _ => vec![vec![[-0.4, 0.55], [-0.95, 0.], [-0.4, -0.55]], vec![[0.4, 0.55], [0.95, 0.], [0.4, -0.55]]],
    }
}

/// `site`'s boxes: its pad, its own block, lit while it works, a layer for each item it holds
/// (those worked on first), and its roof in its colour.
fn building(site: &Site, held: Held, picked: bool, broken: bool, flat: bool) -> Vec<Instance> {
    let own = if broken { hex(theme::ERROR) } else { colour(site.role) };
    let edge = if picked { hex(theme::TEXT) } else { dim(own, hex(Token::FactoryPad)) };
    let mut out = vec![slab(&site.pad, hex(Token::FactoryPad), edge, 0.9, 0., None)];
    let (low, high) = (site.body.min[1], site.body.max[1]);
    let wall = hex(Token::FactoryWall);
    // A held item's layer is as high as the core made room for; its own block has the rest.
    let own_high = high - low - site.held_high;
    let roof_high = (site.body.max[0] - site.body.min[0]) * 0.05 * if flat { FLAT } else { 1. };
    let floor_high = site.held_high / site.floors.max(1) as f32;
    let mut y = low;
    for i in 0..=site.floors {
        let tall = if i == 0 { own_high } else { floor_high };
        let mut one = site.body;
        (one.min[1], one.max[1]) = (y, y + tall);
        y += tall;
        let state = match i.checked_sub(1) {
            None => held.running.then_some(theme::RUNNING),
            Some(item) => Some(held_colour(held, item)),
        };
        let (face, line) = match state {
            Some(state) => (dim(wall, hex(state)), hex(state)),
            None => (wall, dim(own, wall)),
        };
        let roof = (i == site.floors).then_some((own, roof_high));
        out.push(slab(&one, face, line, 1., 0., roof));
    }
    // From above a tower shows no height: a mark for each floor, along the pad's far edge.
    if flat {
        let edge = site.pad.max[2] - site.body.max[2];
        let gap = (site.body.max[0] - site.body.min[0]) / ottospace_core::factory_city::MOST as f32;
        let (wide, y) = (gap * 0.6, site.pad.max[1]);
        for i in 0..site.floors {
            let (x, z) = (site.body.min[0] + gap * i as f32, site.body.max[2] + edge * 0.25);
            let mark = Solid { min: [x, y, z], max: [x + wide, y + edge * 0.02, z + edge * 0.5] };
            let own = hex(held_colour(held, i));
            out.push(slab(&mark, own, own, 1., 1., None));
        }
    }
    out
}

/// The `i`th held item's: being worked on, waiting for the user, or in line.
fn held_colour(held: Held, i: usize) -> Token {
    match held {
        _ if i < held.working => theme::RUNNING,
        // The user's under those in line.
        _ if i < held.working + held.yours => theme::NEEDS_YOU,
        _ => Token::FactoryQueue,
    }
}

/// The arrows on a belt, the way work goes, clear of its stations.
/// `run`: how far it has run, which its arrows moved with.
fn arrows(belt: &Belt, plan: &Plan, run: f32) -> Vec<Standing> {
    let cell = plan.cell;
    let covered = |p: [f32; 2]| {
        let within = |s: &Solid| p[0] > s.min[0] && p[0] < s.max[0] && p[1] > s.min[2] && p[1] < s.max[2];
        plan.sites.iter().any(|site| within(&site.pad)) || plan.code.is_some_and(|code| within(&code))
    };
    let mut out = Vec::new();
    for (ends, laid) in belt.way.windows(2).zip(&belt.laid) {
        let ([ax, az], [bx, bz]) = (ends[0], ends[1]);
        let long = (bx - ax).hypot(bz - az);
        let (ux, uz) = ((bx - ax) / long.max(1e-6), (bz - az) / long.max(1e-6));
        let (y, size) = (laid.max[1] + cell * 0.004, cell * 0.035);
        let n = (long / (cell * 0.17)).floor();
        let gap = long / n.max(1.);
        for i in 0..n as usize {
            let at = gap * i as f32 + run % gap;
            let tip = [ax + ux * (at + size), az + uz * (at + size)];
            let back = |side: f32| [ax + ux * at - uz * size * side, az + uz * at + ux * size * side];
            if !covered(tip) && !covered([ax + ux * at, az + uz * at]) {
                out.extend([1., -1.].map(|side| stroke(back(side), tip, y, cell * 0.013, hex(Token::FactoryArrow))));
            }
        }
    }
    out
}

fn picture(gpu: &Gpu, key: &Key, town: Option<&Town>) -> Result<Arc<RenderImage>, String> {
    let (width, height) = key.size;
    let camera = key.plan.camera(&key.canvas, width as f32 / height as f32).ok_or("no camera")?;
    let plan = key.drawn();
    let look = Look { camera, rise: 1., synthwave: key.synthwave, labels: &[] };
    let shown = |height: u32| {
        let mut instances: Vec<Instance> = Vec::new();
        for solid in plan.belts.iter().flat_map(|belt| &belt.laid) {
            instances.push(slab(solid, hex(Token::FactoryBelt), hex(Token::FactoryBeltEdge), 1., 1., None));
        }
        for (i, site) in plan.sites.iter().enumerate() {
            let (held, picked) = (key.work.held(i), key.picked == Some(i));
            instances.extend(building(site, held, picked, key.broken.contains(&i), key.canvas.flat));
        }
        for moving in &key.work.moving {
            let own = hex(match moving.tone {
                Tone::Onward => theme::TEXT,
                Tone::Back => theme::ERROR,
                Tone::Landing => theme::DONE,
            });
            instances.extend(plan.item(moving).map(|item| slab(&item, own, own, 1., 1., None)));
        }
        instances.extend(
            plan.code.map(|site| slab(&site, hex(Token::FactoryPad), hex(Token::FactoryBeltEdge), 0.9, 0., None)),
        );
        let mut solid = instances.len();
        let code = plan.code.zip(town).map(|(site, town)| town.on(&site, &camera, key.canvas.flat, &look, height));
        if let Some((standing, city)) = code {
            solid += standing;
            instances.extend(city);
        }
        let mut quads: Vec<Standing> = plan
            .belts
            .iter()
            .enumerate()
            .flat_map(|(i, belt)| arrows(belt, &plan, key.work.run.get(i).copied().unwrap_or_default()))
            .collect();
        for (site, lines) in plan.sites.iter().zip(&key.signs) {
            let [x, y, z] = site.body.top();
            let half = (site.body.max[0] - site.body.min[0]) * 0.27;
            let at = |[u, v]: [f32; 2]| [x - u * half, z + v * half];
            for line in lines {
                let y = y + plan.cell * 0.004;
                quads.extend(
                    line.windows(2).map(|w| stroke(at(w[0]), at(w[1]), y, half * 0.26, hex(Token::FactorySign))),
                );
            }
        }
        Shown { instances, solid: solid as u32, quads }
    };
    let picture = gpu.picture(&look, width, height, shown)?;
    let image = image::RgbaImage::from_raw(picture.width, picture.height, picture.bgra);
    Ok(Arc::new(RenderImage::new([image::Frame::new(image.ok_or("a picture of the wrong size")?)])))
}

/// Where in `b` a point of its picture (shares of it) is.
fn within(b: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
    b.origin + point(b.size.width * x, b.size.height * y)
}

/// A row centred on where `camera` sees `p`, for a name or an icon.
fn named_at(camera: &Camera, p: [f32; 3]) -> Option<gpui::Div> {
    let (x, y) = camera.project(p)?;
    let there = div().absolute().left(relative(x)).top(relative(y)).ml(px(-70.)).w(px(140.));
    Some(there.flex().justify_center())
}

/// The stations of `factory` something is wrong with: a problem starts with its station's name.
fn broken(factory: &Factory) -> Vec<usize> {
    (0..factory.stations.len()).filter(|i| factory.wrong_at(&factory.stations[*i].id).next().is_some()).collect()
}

/// What a station does, in a word or two.
fn does(station: &Station) -> &'static str {
    match (&station.kind, station.role()) {
        (Kind::Routine { .. }, _) => "Finds work",
        (Kind::Queue { auto: true }, _) => "Work waits its turn",
        (Kind::Queue { auto: false }, _) => "Work waits for you",
        (Kind::Gate { auto: true }, _) => "Lands it",
        (Kind::Gate { auto: false }, _) => "Lands it when you say so",
        (_, Role::Inspect) => "Checks it",
        _ => "Works on it",
    }
}

impl Workspace {
    /// Asks for `id`'s picture at `size` device pixels, if what it shows is not asked for yet.
    fn floor_ask(&self, id: PaneId, size: (u32, u32), window: &Window) {
        let Some(factory) = self.model.factory_shown(id).filter(|_| size.0 > 0 && size.1 > 0) else { return };
        let Some(plan) = Plan::of(factory) else { return };
        let code = factory.repo.as_deref().and_then(|repo| self.city.plan(repo)).cloned();
        let canvas = self.model.factory_canvas(id);
        let picked = |station: &Station| canvas.picked.as_deref() == Some(&station.id);
        let settings = crate::config::live();
        let key = Key {
            signs: factory.stations.iter().map(|station| sign(&station.kind, station.role())).collect(),
            broken: broken(factory),
            picked: factory.stations.iter().position(picked),
            size,
            theme: crate::look::id(),
            synthwave: synthwave(),
            folders: settings.city_folder_colors.clone().unwrap_or_default().into_iter().collect(),
            glass: !settings.developer.city_opaque,
            code: code.as_ref().map(|code| Arc::as_ptr(code) as usize),
            plan,
            work: self.floor_work(id, factory, canvas.demo, window),
            canvas,
        };
        let mut drawn = self.floors.drawn.borrow_mut();
        let floor = drawn.entry(id).or_default();
        if floor.asked.as_ref() != Some(&key) {
            floor.asked = Some(key.clone());
            let mut painter = self.floors.painter.borrow_mut();
            let made = || self::painter(self.city_painter.shared(), self.city_painter.bell.clone());
            let _ = painter.get_or_insert_with(made).jobs.send(Job { pane: id, key, code });
        }
    }

    /// The work `id`'s city shows: made up while its demo plays, else what is so.
    fn floor_work(&self, id: PaneId, factory: &Factory, demo: bool, window: &Window) -> Work {
        let mut demos = self.floors.demos.borrow_mut();
        // Stopped, or its file changed: over.
        if demos.get(&id).is_some_and(|play| !demo || !play.demo.plays(factory)) {
            demos.remove(&id);
            self.floors.over.borrow_mut().extend(demo.then_some(id));
            return self.floor_now(id, factory, window);
        }
        if demo
            && !demos.contains_key(&id)
            && let Some(demo) = Demo::of(factory)
        {
            let (seconds, fullest) = demo.ends();
            let mut clock = Clock::new(Anim::FactoryDemo, Some(id), Duration::from_secs_f32(seconds));
            clock.begin(Instant::now());
            demos.insert(id, Play { demo, seconds, fullest, clock });
        }
        let Some(play) = demos.get_mut(&id) else { return self.floor_now(id, factory, window) };
        // Under Reduce Motion one still of it, at its fullest.
        if crate::dial::calm() {
            play.demo.to(play.fullest);
        } else if let Some(share) = play.clock.frame(window) {
            play.demo.to(share * play.seconds);
        } else {
            self.floors.over.borrow_mut().push(id);
        }
        play.demo.work().clone()
    }

    /// What is so, the packets just moved still on their way.
    fn floor_now(&self, id: PaneId, factory: &Factory, window: &Window) -> Work {
        if let Some(work) = self.floor_then(id, factory, window) {
            // What moves now is there when its past is left.
            self.floors.rides.borrow_mut().remove(&id);
            return work;
        }
        let mut work = self.model.factory_work(factory);
        let mut all = self.floors.rides.borrow_mut();
        all.retain(|pane, riding| *pane != id || riding.of == rides_of(factory));
        if let Some(Riding { rides, rolled, .. }) = all.get_mut(&id) {
            work.run = rolled.clone();
            rides.retain_mut(|(ride, clock)| {
                let share = clock.frame(window);
                match share {
                    Some(share) => ride.on(share * ride.seconds(), &mut work),
                    None => [&mut *rolled, &mut work.run].into_iter().for_each(|run| ride.roll(ride.seconds(), run)),
                }
                share.is_some()
            });
        }
        work
    }

    /// `entry`, on disk and not yet applied, moves packets: they ride over each city of `file` on show. One not on
    /// show has them there when it is next looked at.
    pub(crate) fn floor_rides(&self, file: &str, entry: &Entry) {
        for id in self.model.drawn_panes() {
            let Some(factory) = self.model.factory_shown(id).filter(|factory| factory.file == file) else { continue };
            if self.model.factory_canvas(id).then.is_some() {
                continue;
            }
            let mut all = self.floors.rides.borrow_mut();
            let of = rides_of(factory);
            let riding = all.entry(id).or_default();
            if riding.of != of {
                *riding = Riding { of, ..Riding::default() };
            }
            riding.rides.iter_mut().for_each(|(ride, _)| ride.leave(factory, entry));
            let Some(ride) = self.model.factory_log(factory).and_then(|log| Rides::of(factory, log, entry)) else {
                continue;
            };
            let mut clock = Clock::new(Anim::FactoryRide, Some(id), Duration::from_secs_f32(ride.seconds()));
            clock.begin(Instant::now());
            riding.rides.push((ride, clock));
        }
    }

    /// Demos played to their end are stopped, and those of panes gone forgotten.
    pub(crate) fn end_demos(&mut self, window: &Window, cx: &mut Context<Self>) {
        for pane in self.floors.over.take() {
            self.dispatch(Action::FactoryStep { pane, step: Step::Demo(false) }, Origin::System, window, cx);
            cx.notify();
        }
        self.play_on(window, cx);
        self.floors.demos.borrow_mut().retain(|id, _| self.model.factory_shown(*id).is_some());
        self.floors.rides.borrow_mut().retain(|id, _| self.model.factory_shown(*id).is_some());
    }

    /// Takes the pictures made, and forgets the panes gone.
    pub(crate) fn take_floors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let made: Vec<Made> = self.floors.painter.borrow().iter().flat_map(|p| p.made.try_iter()).collect();
        let mut drawn = self.floors.drawn.borrow_mut();
        let mut retired = Vec::new();
        for (job, picture) in made {
            let (Some(floor), Some(picture)) = (drawn.get_mut(&job.pane), picture) else { continue };
            floor.failed = picture.is_err();
            let (w, h) = job.key.size;
            let camera = job.key.plan.camera(&job.key.canvas, w as f32 / h as f32);
            if let Some((image, camera)) = picture.ok().zip(camera) {
                retired.extend(floor.shown.replace((image, job.key, camera)).map(|(old, ..)| old));
            }
            cx.notify();
        }
        drawn.retain(|id, floor| {
            let kept = self.model.factory_shown(*id).is_some();
            retired.extend(floor.shown.take_if(|_| !kept).map(|(old, ..)| old));
            kept
        });
        // A GPU that failed to open, or was lost, is asked again once it may open.
        let failed = drawn.values().any(|floor| floor.failed);
        if failed && self.city_painter.retry(Instant::now(), &mut self.floors.opens) {
            drawn.values_mut().filter(|floor| floor.failed).for_each(|floor| floor.asked = None);
            cx.notify();
        }
        drop(drawn);
        for image in retired {
            // This window too, as `read_city`: a playing factory left 20 textures a second.
            cx.drop_image(image, Some(&mut *window));
        }
    }

    /// Pane `id`'s factory as its city: the picture, each station's name, and the card of the one picked.
    pub(crate) fn factory_floor(&self, id: PaneId, factory: &Factory, cx: &mut Context<Self>) -> AnyElement {
        let (this, view) = (cx.entity(), cx.entity());
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let px = |v: Pixels| (f32::from(v) * scale).round().max(0.) as u32;
                let this = this.read(cx);
                this.floors.drawn.borrow_mut().entry(id).or_default().bounds = bounds;
                this.floor_ask(id, (px(bounds.size.width), px(bounds.size.height)), window);
            },
            move |bounds, (), window, cx| {
                let this = view.read(cx);
                let drawn = this.floors.drawn.borrow();
                if let Some((image, ..)) = drawn.get(&id).and_then(|floor| floor.shown.as_ref()) {
                    let _ = window.paint_image(bounds, Corners::default(), image.clone(), 0, false);
                }
            },
        );
        let picked = self.model.factory_canvas(id);
        let drawn = self.floors.drawn.borrow();
        let floor = drawn.get(&id);
        let failed = floor.is_some_and(|floor| floor.failed && floor.shown.is_none());
        // The names go with the picture shown, not with one still being made.
        let shown = floor.and_then(|floor| floor.shown.as_ref());
        let names = shown.into_iter().flat_map(|(_, key, camera)| {
            let plan = key.drawn();
            let name = |(i, station): (usize, &Station)| {
                self.station_name(id, (&plan, i, key.canvas.flat), key.work.held(i), station, camera, cx)
            };
            let code = key.plan.code.zip(factory.repo.as_deref()).and_then(|(site, repo)| {
                let there = named_at(camera, [site.top()[0], 0., site.min[2]])?;
                let name = div().mt_1().text_xs().text_color(rgb(theme::MUTED));
                // Only a listed repository's files are read.
                let listed = self.model.repos.iter().any(|listed| listed.path == repo);
                let said = ottospace_core::repos::name_of(repo);
                let said = if listed { said } else { format!("{said}: add it in Repos to see its code") };
                let landed = self.done_word(id, factory, key.work.landed, cx);
                let name = name.flex().gap_1().child(said).children(landed);
                Some(there.child(name).into_any_element())
            });
            factory.stations.iter().enumerate().take(plan.sites.len()).flat_map(name).chain(code).collect::<Vec<_>>()
        });
        let names: Vec<AnyElement> = names.collect();
        let press = |button| {
            cx.listener(move |this: &mut Self, e: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>| {
                if this.input == Origin::User {
                    let (from, last) = (e.position, e.position);
                    this.floors.drag = Some(Drag { pane: id, button, from, last, moving: false, time: false });
                }
            })
        };
        let (left, middle) = (press(MouseButton::Left), press(MouseButton::Middle));
        let flat = picked.flat;
        let step = move |step: Step| Action::FactoryStep { pane: id, step };
        let way = |word: &'static str, to: bool| {
            let mark = format!("factory-{}:{id}", if to { "2d" } else { "3d" });
            ui::dialog::segment(ElementId::Name(mark.clone().into()), word, None, flat == to, ui::State::Rest)
                .child(self.controls.mark(mark))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(step(Step::Flat(to)), this.input, window, cx);
                }))
        };
        let ways = ui::dialog::segments([way("3D", false), way("2D", true)], false);
        let moved = picked.view != View::default();
        let reset = moved.then(|| {
            let mark = format!("factory-reset:{id}");
            ui::button(
                ElementId::Name(mark.clone().into()),
                ui::Button::Secondary("Reset view".into()),
                ui::State::Rest,
            )
            .child(self.controls.mark(mark))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(step(Step::Reset), this.input, window, cx);
            }))
        });
        let demo = {
            let mark = format!("factory-demo:{id}");
            let word = if picked.demo { "Stop demo" } else { "Play demo" };
            ui::button(ElementId::Name(mark.clone().into()), ui::Button::Secondary(word.into()), ui::State::Rest)
                .child(self.controls.mark(mark))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(step(Step::Demo(!picked.demo)), this.input, window, cx);
                }))
        };
        let power = self.power_button(id, factory, cx);
        // Never taken for real work: as long as the picture shows any.
        let made_up = shown
            .is_some_and(|(_, key, _)| key.canvas.demo)
            .then(|| div().text_xs().text_color(rgb(theme::MUTED)).child("Made-up work"));
        let tools = div().absolute().top_2().left_2().flex().items_center().gap_2();
        let tools = tools.child(power).child(ways).child(demo).children(reset).children(made_up);
        // Under the tools: they stay where they are.
        let changed = self.model.factory_changed(factory).filter(|_| picked.then.is_none()).map(|what| {
            let said = div().absolute().top(px(38.)).left_2().text_xs().text_color(rgb(theme::WARNING));
            said.child(format!("{what} changed"))
        });
        let open = factory.stations.iter().find(|station| picked.picked.as_deref() == Some(&station.id));
        let trail = picked.trail.map(|packet| self.model.factory_trail(id, factory, packet));
        let past = self.past_card(id, factory, trail.as_deref(), cx);
        let card = match open {
            _ if past.is_some() => past,
            Some(station) => Some(self.station_card(id, factory, station, cx)),
            None => (!factory.problems.is_empty()).then(|| wrong(factory)),
        };
        div()
            .id(ElementId::Name(format!("factory-floor:{id}").into()))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, left)
            .on_mouse_down(MouseButton::Middle, middle)
            .on_scroll_wheel(
                cx.listener(move |this, e: &ScrollWheelEvent, window, cx| this.floor_wheel(id, e, window, cx)),
            )
            .child(picture.absolute().size_full())
            .children(names)
            .children(failed.then(|| {
                let said = "The city could not be drawn. Edit shows the file.";
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(rgb(theme::MUTED))
                    .child(said)
            }))
            .child(tools)
            .children(self.time_bar(id, factory, trail.as_deref(), cx))
            .children(changed)
            .children(card)
            .into_any_element()
    }

    /// Station `station`'s name under it, more on hover, and over an agent's the icon of what runs it.
    fn station_name(
        &self,
        id: PaneId,
        (plan, i, flat): (&Plan, usize, bool),
        held: Held,
        station: &Station,
        camera: &Camera,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let (site, cell) = (&plan.sites[i], plan.cell);
        let top = site.body.top();
        let foot = [top[0], 0., site.pad.min[2]];
        // Behind another's tower, a name at its foot would read as the tower's: over its roof instead.
        let behind = plan.covered(camera, foot, i);
        let at = |p| named_at(camera, p);
        let picked = station.id.clone();
        let mark = format!("factory-station:{id}:{}", station.id);
        let hover = format!("{}\n{}", does(station), station.said());
        let name = div()
            .id(ElementId::Name(mark.clone().into()))
            .relative()
            .flex()
            .gap_1()
            .mt(px(if behind { -34. } else { 4. }))
            .h(px(18.))
            .items_center()
            .px_1p5()
            .rounded(px(theme::RADIUS_SM))
            .bg(gpui::Rgba { a: 0.72, ..rgb(theme::BACKGROUND) })
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .child(station.id.clone())
            .children(
                match held {
                    Held { yours: 1.., .. } => Some((theme::NEEDS_YOU, held.count().to_string())),
                    Held { working: 1.., .. } => Some((theme::RUNNING, held.count().to_string())),
                    Held { waiting: 1.., .. } => Some((theme::TEXT, held.count().to_string())),
                    Held { running: true, .. } => Some((theme::RUNNING, "working".into())),
                    _ => None,
                }
                .map(|(own, said)| div().text_color(rgb(own)).child(said)),
            )
            .children(
                station.machine().map(|machine| div().text_color(rgb(theme::MUTED)).child(format!("on {machine}"))),
            )
            .child(self.controls.mark(mark))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.floor_step(id, Step::Pick(Some(picked.clone())), window, cx);
            }))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(hover.clone().into()))));
        let runner = match &station.kind {
            Kind::Agent(agent) => self.model.factory_agent(agent).0.runner,
            _ => None,
        };
        // Clear of the roof's sign: over it, or from above at the pad's corner.
        let over = match flat {
            true => [site.pad.min[0], 0., site.pad.max[2]],
            false => [top[0], top[1] + cell * 0.3, top[2]],
        };
        // Someone works here.
        let icon = runner.zip(at(over)).map(|(runner, there)| {
            let icon = svg().path(runner.spec().icon).size(px(16.)).text_color(rgb(theme::TEXT));
            let disc = div().mt(px(-13.)).size(px(26.)).flex().items_center().justify_center().rounded_full();
            let disc = disc.bg(gpui::Rgba { a: 0.72, ..rgb(theme::BACKGROUND) }).child(icon);
            there.child(disc).into_any_element()
        });
        at(if behind { over } else { foot })
            .map(|there| there.child(name).into_any_element())
            .into_iter()
            .chain(icon)
            .collect()
    }

    /// What the picked station is: who works there and what they are told, where its work goes, what is wrong.
    fn station_card(&self, id: PaneId, factory: &Factory, station: &Station, cx: &mut Context<Self>) -> AnyElement {
        let row = |what: &'static str, said: String| {
            let what = div().w(px(56.)).flex_none().text_color(rgb(theme::MUTED)).child(what);
            div().flex().gap_2().child(what).child(div().flex_1().min_w(px(0.)).child(said))
        };
        let mut rows = Vec::new();
        let mut told = None;
        match &station.kind {
            Kind::Agent(agent) => {
                let (who, own) = self.model.factory_agent(agent);
                rows.extend(agent.name.clone().map(|name| row("Agent", name)));
                rows.extend(who.runner.map(|runner| row("Runs", runner.spec().display.into())));
                rows.push(row("On", agent.machine.clone().unwrap_or_else(|| "this Mac".into())));
                rows.extend(who.runner.map(|_| {
                    let model = who.model.unwrap_or_else(|| "its default".into());
                    row("Model", who.effort.map_or(model.clone(), |effort| format!("{model} · {effort}")))
                }));
                rows.extend(agent.unasked.then(|| row("Prompts", "none".into()).text_color(rgb(theme::WARNING))));
                told = own;
            }
            Kind::Routine { name, .. } => {
                rows.push(row("Routine", name.clone()));
                let found = self.model.factory_seen(id, factory).and_then(|log| log.found.get(&station.id));
                rows.extend(found.map(|found| {
                    let some = |n: usize, what: &str| (n > 0).then(|| format!("{n} {what}"));
                    let new = Some(if found.failed {
                        "could not look".into()
                    } else if found.new == 0 {
                        "nothing new".into()
                    } else {
                        format!("{} new", found.new)
                    });
                    let said = [new, some(found.known, "known"), some(found.over, "left out: the queue is full")];
                    let when = self.past_when(id, found.at);
                    row("Found", format!("{} · {when}", said.into_iter().flatten().collect::<Vec<_>>().join(" · ")))
                }));
                let why = found.filter(|found| found.failed).map(|found| transcript::clean(&found.said));
                rows.extend(why.map(|why| div().text_color(rgb(theme::WARNING)).child(why)));
                let off = self.model.factory_power(factory) != Power::On && !factory.own;
                let queue = station.to.first().map_or("", |(_, to)| to);
                let said = format!("Its finds go to {queue} once the factory is on");
                rows.extend(off.then(|| div().text_color(rgb(theme::MUTED)).child(said)));
            }
            _ => {}
        }
        rows.extend((!station.output.is_empty()).then(|| {
            let (some, more) = station.output.split_at(station.output.len().min(4));
            let more = if more.is_empty() { String::new() } else { format!(" and {} more", more.len()) };
            row("Output", format!("{}{more}", some.join(", ")))
        }));
        rows.extend(
            station.to.iter().map(|(answer, to)| row(answer.map_or("Then", |answer| answer.name()), to.clone())),
        );
        let prompt = station.prompt.as_ref().map(|said| {
            let open = self.told_open(id, ("factory-prompt-open", "Open in the factory's file"), Step::Text, cx);
            told_part(div().child("Prompt"), open)
                .child(self.told_text(format!("factory-prompt:{id}:{}", station.id), said))
        });
        // Folded under the station's own prompt; with none, it is what the station is told.
        let told = told.map(|said| {
            let folds = prompt.is_some();
            let shown = !folds || self.model.factory_canvas(id).told;
            let mark = format!("factory-told-fold:{id}");
            let title = div().id(ElementId::Name(mark.clone().into())).flex_1().flex().items_center().gap_1();
            let title = title.when(folds, |title| {
                let fold = cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Told(!shown), window, cx));
                title
                    .child(self.controls.mark(mark))
                    .child(ui::fold_cell(shown))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(theme::TEXT)))
                    .on_click(fold)
            });
            let open = self.told_open(id, ("factory-told-open", "Open the agent's file"), Step::Agent, cx);
            told_part(title.child("Instructions"), open)
                .children(shown.then(|| self.told_text(format!("factory-told:{id}:{}", station.id), said)))
        });
        let wrong = factory.wrong_at(&station.id);
        let wrong = wrong.map(|said| div().text_color(rgb(theme::ERROR)).child(said.to_string()));
        // As it was then, with nothing to press.
        let work: Vec<AnyElement> = if self.model.factory_canvas(id).then.is_some() {
            self.past_rows(id, factory, station, cx).into_iter().collect()
        } else {
            let queue = matches!(station.kind, Kind::Queue { .. }).then(|| self.queue_rows(id, factory, station, cx));
            queue.into_iter().chain(self.packet_rows(id, factory, station, cx)).collect()
        };
        let own = format!("factory-card:{id}");
        let body = div()
            .id(ElementId::Name(format!("{own}-body").into()))
            .flex()
            .flex_col()
            .gap_1()
            .overflow_y_scroll()
            .child(div().text_sm().text_color(rgb(theme::TEXT)).child(station.id.clone()))
            .child(div().text_color(rgb(theme::MUTED)).child(does(station)))
            .children(wrong)
            .children(rows)
            .children(work)
            .children(prompt)
            .children(told);
        // No taller than its pane: it scrolls there, its bar in the card's margin, clear of the arrows.
        let body = self.bars.area(&format!("{own}:{}", station.id), body.pr(px(10.)), theme::RAISED).mr(px(-10.));
        card(own.clone()).max_h(relative(0.88)).child(self.controls.mark(own)).child(body).into_any_element()
    }

    /// → at a text's right: its file.
    fn told_open(
        &self,
        id: PaneId,
        (control, tip): (&str, &'static str),
        step: Step,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
            this.floor_step(id, step.clone(), window, cx);
        };
        self.quiet_icon_word(format!("{control}:{id}"), ("icons/go.svg", tip), ("factory-told", false), click, cx)
    }

    /// A text of a station's card, scrolled when long. A clone's may hide or reorder text: such marks are written out.
    pub(crate) fn told_text(&self, area: String, said: &str) -> gpui::Div {
        let text = div().id(ElementId::Name(format!("{area}-text").into())).max_h(px(160.)).overflow_y_scroll();
        self.bars.area(&area, text.child(transcript::clean(said)), theme::RAISED)
    }

    /// The packets that wait in queue `station`, the next to go first, and the line a new one is written in.
    fn queue_rows(&self, id: PaneId, factory: &Factory, station: &Station, cx: &mut Context<Self>) -> AnyElement {
        let log = match self.model.factories.logs.get(&factory.file) {
            Some(Ok(log)) => log,
            Some(Err(why)) => {
                return div().text_color(rgb(theme::ERROR)).child(format!("Its work can't be read: {why}")).into_any();
            }
            None => return div().into_any(),
        };
        let act = |mark, face, tip: &str, step, cx: &mut Context<Self>| {
            self.packet_act(id, (mark, face, true), tip, step, cx)
        };
        let rows = log.queued(factory, &station.id).into_iter().map(|packet| {
            let (n, on) = (packet.id, !packet.urgent);
            let title = self.packet_title(id, packet, cx);
            // Whose words these are, before it is sent. Amber: they may be an outsider's.
            let from = packet.found.as_ref().map(|found| {
                let (color, said) = match found.external {
                    true => (theme::WARNING, "It read what others wrote: read this before you send it\n\n"),
                    false => (theme::MUTED, ""),
                };
                let tip = gpui::SharedString::from(format!("{said}{}", found.about));
                div()
                    .id(ElementId::Name(format!("factory-from:{id}:{n}").into()))
                    .flex_none()
                    .text_color(rgb(color))
                    .child(found.from.clone())
                    .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone()))))
            });
            let urgent = ui::Face::Label(if packet.urgent { "Urgent" } else { "Next" }.into());
            let tip = if packet.urgent { "Back in its turn" } else { "Before the others" };
            let urgent = act(format!("factory-urgent:{id}:{n}"), urgent, tip, Step::Urgent { packet: n, on }, cx);
            let reject = ui::Face::Icon("icons/dismiss.svg");
            let reject = act(format!("factory-reject:{id}:{n}"), reject, "Don't do it", Step::Reject { packet: n }, cx);
            let urgent = urgent.text_color(rgb(if packet.urgent { theme::NEEDS_YOU } else { theme::MUTED }));
            // Why not, on hover: the limits, off, or changed since.
            let way = self.model.packet_way(factory, n);
            let tip =
                way.as_ref().map_or_else(|why| format!("Can't start: {why}"), |to| format!("Send it to {}", to.id));
            let start = (format!("factory-start:{id}:{n}"), ui::Face::Label("▶".into()), way.is_ok());
            let start = self.packet_act(id, start, &tip, Step::Start(n), cx);
            // Its title has the whole width.
            let acts = div().flex().items_center().gap_1().children(from).child(div().flex_1());
            let acts = acts.child(urgent).child(reject).child(start);
            // One its queue would send by itself, and does not: why.
            let auto = matches!(station.kind, Kind::Queue { auto: true });
            let holds = auto.then(|| self.model.packet_holds(factory, station, packet)).flatten();
            let holds = holds.map(|why| div().text_color(rgb(theme::NEEDS_YOU)).child(why));
            // A try that came back says why.
            let why = packet.last.as_ref().map(|last| packet_said(("factory-why", n as usize), "", last, ""));
            div().flex().flex_col().pb_1().child(div().flex().child(title)).child(acts).children(holds).children(why)
        });
        let rows: Vec<_> = rows.collect();
        let list = div()
            .id(ElementId::Name(format!("factory-queue:{id}").into()))
            .max_h(px(200.))
            .overflow_y_scroll()
            .children(rows);
        let list = self.bars.area(&format!("factory-queue:{id}:{}", station.id), list, theme::RAISED);
        let typed =
            matches!(&self.model.inline_input, Some(InlineInput::Packet { pane, back: None, .. }) if *pane == id);
        let write = match typed {
            true => {
                let line =
                    div().px_2().py_0p5().rounded(px(theme::RADIUS_SM)).border_1().border_color(rgb(theme::MARK));
                line.child(self.render_field("What needs doing?", cx)).into_any_element()
            }
            false => {
                let mark = format!("factory-write:{id}");
                let step = Step::Write(station.id.clone());
                let add = ui::button(
                    ElementId::Name(mark.clone().into()),
                    ui::Button::Secondary("Add work".into()),
                    ui::State::Rest,
                );
                let add = add.child(self.controls.mark(mark));
                let add = add.on_click(cx.listener(move |this, _, window, cx| {
                    this.floor_step(id, step.clone(), window, cx);
                }));
                div().flex().child(add).into_any_element()
            }
        };
        div().pt_1().flex().flex_col().gap_1().child(list).child(write).into_any_element()
    }

    /// A small button of a packet's row.
    pub(crate) fn packet_act(
        &self,
        id: PaneId,
        (mark, face, can): (String, ui::Face, bool),
        tip: &str,
        step: Step,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let tip = gpui::SharedString::from(tip.to_string());
        let state = if can { ui::State::Rest } else { ui::State::Disabled };
        let click = cx.listener(move |this, _, window, cx| this.floor_step(id, step.clone(), window, cx));
        ui::button(ElementId::Name(mark.clone().into()), ui::Button::Ghost(face), state)
            .child(self.controls.mark(mark))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone()))))
            .when(can, |button| button.on_click(click))
    }

    /// A packet's title: a click shows how it came about.
    pub(crate) fn packet_title(&self, id: PaneId, packet: &Packet, cx: &mut Context<Self>) -> AnyElement {
        let n = packet.id;
        let about = packet.found.as_ref().map(|found| format!("\n\n{}", found.about)).unwrap_or_default();
        let tip = format!("{}\nHow it came about{about}", packet.title);
        let open = cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Trail(Some(n)), window, cx));
        let mark = format!("factory-packet:{id}:{n}");
        div()
            .id(ElementId::Name(mark.clone().into()))
            .relative()
            .flex_1()
            .min_w(px(0.))
            .child(self.controls.mark(mark))
            .child(crate::cut_text(packet.title.clone()))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))))
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(open)
            .into_any_element()
    }

    /// `#12`, its repository on hover: a click shows it, if that is known.
    fn packet_pr(&self, id: PaneId, n: PacketId, pr: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let link = Link::parse(pr)?;
        let url = link.repo.map(|repo| format!("https://github.com/{repo}/pull/{}", link.number));
        let tip = gpui::SharedString::from(pr.to_string());
        let pr = div()
            .id(ElementId::Name(format!("factory-pr:{id}:{n}").into()))
            .flex_none()
            .text_color(rgb(theme::MUTED))
            .child(format!("#{}", link.number))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone()))));
        let pr = match url {
            Some(url) => pr.cursor_pointer().hover(|s| s.text_color(rgb(theme::TEXT))).on_click(cx.listener(
                move |this, e: &gpui::ClickEvent, window, cx| {
                    let browser = e.modifiers().platform;
                    this.dispatch(
                        Action::LinkOpen { url: url.clone(), pane: Some(id), browser },
                        this.input,
                        window,
                        cx,
                    );
                },
            )),
            None => pr,
        };
        Some(pr.into_any_element())
    }

    /// The packets an agent was sent, at its station or, that gone from the file, in the first queue; past a queue
    /// those that came to it too.
    fn packet_rows(
        &self,
        id: PaneId,
        factory: &Factory,
        station: &Station,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let log = self.model.factory_log(factory)?;
        let sent = log.sent(factory, &station.id).into_iter().map(|(packet, run)| (packet, Some(run)));
        let queue = matches!(station.kind, Kind::Queue { .. });
        let here = if queue { Vec::new() } else { log.queued(factory, &station.id) };
        let here = here.into_iter().map(|packet| (packet, None));
        let gate = matches!(station.kind, Kind::Gate { .. });
        let row = |(packet, run): (&Packet, Option<&Run>)| {
            let n = packet.id;
            let (said, needs) = match run {
                Some(run) if self.model.packet_at_work(factory, n) => {
                    (progress::duration(self.model.now().saturating_sub(run.since)), false)
                }
                Some(_) => ("Needs you".to_string(), true),
                None => (String::new(), false),
            };
            let title = self.packet_title(id, packet, cx);
            let pr = packet.pr.as_ref().filter(|_| run.is_none()).and_then(|pr| self.packet_pr(id, n, pr, cx));
            // Its conversation: where it is answered.
            let color = if needs { theme::NEEDS_YOU } else { theme::MUTED };
            let opens = self.model.packet_task(&factory.file, n).filter(|_| run.is_some()).is_some();
            let mark = format!("factory-open:{id}:{n}");
            let open = cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Open(n), window, cx));
            let said = div().id(ElementId::Name(mark.clone().into())).flex_none().text_color(rgb(color)).child(said);
            let said = said.when(opens, |said| {
                let tip = |_: &mut Window, cx: &mut gpui::App| {
                    gpui::AnyView::from(cx.new(|_| crate::Tooltip("Open its conversation".into())))
                };
                let said = said.relative().child(self.controls.mark(mark)).tooltip(tip);
                said.cursor_pointer().hover(|s| s.underline()).on_click(open)
            });
            let act = match run {
                Some(_) => {
                    let stop = (format!("factory-stop:{id}:{n}"), ui::Face::Label("Stop".into()), true);
                    self.packet_act(id, stop, "Stop its agent: back in its queue", Step::Stop(n), cx)
                }
                None => {
                    let face = if gate { ui::Face::Icon("icons/dismiss.svg") } else { ui::Face::Label("Done".into()) };
                    let done = (format!("factory-finish:{id}:{n}"), face, true);
                    self.packet_act(id, done, "Take it out: it goes no further", Step::Finish(n), cx)
                }
            };
            // At an agent it came to: why it does not go on, and ▶.
            let agent = station.agent().filter(|_| run.is_none());
            let at_gate = gate && run.is_none();
            // Its buttons say that it waits for the user's word.
            let asks = at_gate && self.model.packet_lands(factory, packet) && packet.held.is_none();
            let holds = (agent.is_some() || at_gate && !asks)
                .then(|| self.model.packet_holds(factory, station, packet))
                .flatten();
            let holds = holds.map(|why| div().text_color(rgb(theme::NEEDS_YOU)).child(why));
            let start = agent.map(|_| {
                let way = self.model.packet_way(factory, n);
                let tip = way.as_ref().map_or_else(|why| format!("Can't start: {why}"), |_| "Start it now".into());
                let start = (format!("factory-start:{id}:{n}"), ui::Face::Label("▶".into()), way.is_ok());
                self.packet_act(id, start, &tip, Step::Start(n), cx)
            });
            // Back from its gate: why, not its reviewer's yes.
            let back = packet.review.as_ref().filter(|_| run.is_none());
            let back = back.and_then(|review| review.gate.as_ref().zip(review.findings.first()));
            let back = back.map(|(gate, why)| {
                let (word, last) = (format!("Back from {gate}:"), (How::Stopped, why.clone()));
                packet_said(("factory-back", n as usize), &word, &last, "")
            });
            let last = packet.last.as_ref().filter(|_| run.is_none() && back.is_none() && !at_gate);
            let why = last.map(|(how, said)| {
                // A reviewer's word: of which commit, and what it found, on its hover.
                let review = packet.review.as_ref();
                let (word, found) = review.map_or((String::new(), String::new()), |review| {
                    let word = match review.decision {
                        Decision::Approve => "Approved",
                        Decision::Changes => "Sent back",
                        Decision::Escalate => "Your call",
                    };
                    let commit = review.commit.as_deref().and_then(|commit| commit.get(..7));
                    let at = commit.map(|commit| format!(" {commit}")).unwrap_or_default();
                    let found = review.findings.iter().map(|one| format!("\n- {one}")).collect();
                    (format!("{word}{at}"), found)
                });
                packet_said(("factory-said", n as usize), &word, &(*how, said.clone()), &found)
            });
            let lands = at_gate.then(|| self.packet_gate(id, factory, packet, cx));
            let row =
                div().flex().items_center().gap_1().child(title).child(said).children(pr).children(start).child(act);
            div()
                .flex()
                .flex_col()
                .child(row)
                .children(holds)
                .children(back)
                .children(why)
                .children(lands)
                .into_any_element()
        };
        let rows: Vec<AnyElement> = sent.chain(here).map(row).collect();
        if rows.is_empty() {
            return None;
        }
        let area = format!("factory-packets:{id}:{}", station.id);
        let list = div().id(ElementId::Name(area.clone().into())).max_h(px(200.)).overflow_y_scroll().children(rows);
        let list = self.bars.area(&area, list, theme::RAISED);
        Some(div().pt_1().flex().flex_col().gap_1().child(list).into_any_element())
    }

    /// A packet at its gate: what GitHub says of its pull request, and what the user may do with it.
    fn packet_gate(&self, id: PaneId, factory: &Factory, packet: &Packet, cx: &mut Context<Self>) -> AnyElement {
        let n = packet.id;
        let said = self.model.packet_landing(factory, packet).into_iter().map(|(is, said)| {
            let (mark, color) = match is {
                Some(true) => ("✓", theme::DONE),
                Some(false) => ("✕", theme::ERROR),
                None => ("•", theme::MUTED),
            };
            let mark = div().flex_none().w(px(12.)).text_color(rgb(color)).child(mark);
            div().flex().gap_1().child(mark).child(div().flex_1().min_w_0().child(said))
        });
        let typed = matches!(&self.model.inline_input,
            Some(InlineInput::Packet { pane, back: Some(back), .. }) if *pane == id && *back == n);
        if typed {
            let line = div().px_2().py_0p5().rounded(px(theme::RADIUS_SM)).border_1().border_color(rgb(theme::MARK));
            let line = line.child(self.render_field("What should change?", cx));
            return div().flex().flex_col().children(said).child(line).into_any_element();
        }
        let button = |name: &str, kind, step: Step, cx: &mut Context<Self>| {
            let mark = format!("{name}:{id}:{n}");
            let click = cx.listener(move |this, _, window, cx| this.floor_step(id, step.clone(), window, cx));
            ui::button(ElementId::Name(mark.clone().into()), kind, ui::State::Rest)
                .child(self.controls.mark(mark))
                .on_click(click)
        };
        let back = ui::Button::Secondary("Send back".into());
        let back = (!packet.landing && self.model.packet_returns(factory, packet))
            .then(|| button("factory-return", back, Step::Return(n), cx));
        let take = ui::Button::Secondary("Take it back".into());
        let take = packet.landing.then(|| button("factory-unland", take, Step::Unland(n), cx));
        let land = ui::Button::Primary("Land".into());
        let land = self.model.packet_lands(factory, packet).then(|| button("factory-land", land, Step::Land(n), cx));
        let acts = div().flex().justify_end().gap_1().pt_1().children(back).children(take).children(land);
        div().flex().flex_col().children(said).child(acts).into_any_element()
    }

    /// Turns the factory on, asked first (`confirm.rs`), or off.
    fn power_button(&self, id: PaneId, factory: &Factory, cx: &mut Context<Self>) -> AnyElement {
        let power = self.model.factory_power(factory);
        let unable = self.model.factory_unable(factory).filter(|_| power != Power::On);
        let (word, tip) = match power {
            Power::Off => ("Turn on", "You start each packet from its queue"),
            Power::On => ("Turn off", "No more work starts. What runs goes on"),
            Power::Changed => ("Turn on again", "Nothing starts until you do"),
        };
        let tip = unable.map_or_else(|| tip.to_string(), |why| format!("Can't turn it on: {why}"));
        let kind = match power {
            Power::On => ui::Button::Secondary(word.into()),
            _ => ui::Button::Primary(word.into()),
        };
        let mark = format!("factory-power:{id}");
        let on = power != Power::On;
        let state = if unable.is_some() { ui::State::Disabled } else { ui::State::Rest };
        let click = cx.listener(move |this, _, window, cx| this.floor_step(id, Step::Power(on), window, cx));
        let button = ui::button(ElementId::Name(mark.clone().into()), kind, state)
            .child(self.controls.mark(mark))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(tip.clone().into()))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(unable.is_none(), |button| button.on_click(click));
        button.into_any_element()
    }

    /// `id`'s city as last drawn: its camera, where it is, its plan and how it was seen.
    fn floor_camera(&self, id: PaneId) -> Option<(Camera, Bounds<Pixels>, Plan, View)> {
        let drawn = self.floors.drawn.borrow();
        let floor = drawn.get(&id)?;
        let (_, key, camera) = floor.shown.as_ref()?;
        let plan = key.drawn();
        Some((*camera, floor.bounds, plan, key.canvas.view))
    }

    pub(crate) fn floor_step(&mut self, pane: PaneId, step: Step, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::FactoryStep { pane, step }, self.input, window, cx);
        cx.notify();
    }

    /// The left button went down on `pane`'s time bar: until it goes up, it moves through its past.
    pub(crate) fn time_press(&mut self, pane: PaneId, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let button = MouseButton::Left;
        self.floors.drag = Some(Drag { pane, button, from: at, last: at, moving: false, time: true });
        self.time_to(pane, at.x, window, cx);
    }

    /// As over the code city: across, the ground under the pointer follows it; up and down, the picture slides.
    fn floor_pan(&self, id: PaneId, from: Point<Pixels>, by: Point<Pixels>) -> Option<Step> {
        let (camera, b, ..) = self.floor_camera(id)?;
        let on = |p| {
            let [x, y] = shares(b, p);
            camera.ground(x, y)
        };
        let [dx, dz] =
            on(from).zip(on(from + point(by.x, px(0.)))).map_or([0.; 2], |(a, b)| [a[0] - b[0], a[1] - b[1]]);
        Some(Step::Pan { dx, dz, up: -f32::from(by.y) / f32::from(b.size.height) })
    }

    /// Zoomed about what is under `at`; over the horizon, about what it looks at.
    fn floor_zoom(&self, id: PaneId, at: Point<Pixels>, factor: f32) -> Option<Step> {
        let (camera, b, _, view) = self.floor_camera(id)?;
        let [x, y] = shares(b, at);
        let [x, z] = camera.ground(x, y).unwrap_or([camera.target[0], camera.target[2]]);
        // From what the fitted view looks at.
        let about = [x - camera.target[0] + view.pan[0], 0., z - camera.target[2] + view.pan[1]];
        Some(Step::Zoom { factor, about })
    }

    /// A pinch at `at` over a factory's city, `nearer` times nearer: whether it was on one.
    pub(crate) fn floor_pinch(
        &mut self,
        at: Point<Pixels>,
        nearer: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let over = |id: &PaneId| {
            self.model.factory_shown(*id).is_some() && self.floor_camera(*id).is_some_and(|(_, b, ..)| b.contains(&at))
        };
        let Some(id) = self.model.drawn_panes().into_iter().find(over) else { return false };
        if self.input == Origin::User
            && let Some(step) = self.floor_zoom(id, at, nearer.recip())
        {
            self.floor_step(id, step, window, cx);
        }
        true
    }

    /// The pointer moved with a city's press held: past a click, a left drag turns it (from above: moves
    /// it), a middle one moves it.
    pub(crate) fn floor_drag_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.floors.drag else { return };
        if e.pressed_button != Some(drag.button) {
            self.floors.drag = None;
            return;
        }
        if drag.time {
            return self.time_to(drag.pane, e.position.x, window, cx);
        }
        drag.moving |= (e.position - drag.from).magnitude() as f32 > CLICK_SLOP;
        let by = e.position - drag.last;
        if drag.moving {
            let turns = drag.button == MouseButton::Left && !self.model.factory_canvas(drag.pane).flat;
            let (yaw, pitch) = (-f32::from(by.x) * ORBIT_PER_POINT, f32::from(by.y) * ORBIT_PER_POINT);
            let step = if turns { Some(Step::Orbit { yaw, pitch }) } else { self.floor_pan(drag.pane, drag.last, by) };
            if let Some(step) = step {
                self.floor_step(drag.pane, step, window, cx);
            }
            drag.last = e.position;
        }
        self.floors.drag = Some(drag);
    }

    /// The button went up: a click opens the card of the station under it, or closes the one open.
    pub(crate) fn floor_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) =
            self.floors.drag.take().filter(|drag| !drag.moving && !drag.time && drag.button == MouseButton::Left)
        else {
            return;
        };
        let Some((camera, b, plan, _)) = self.floor_camera(drag.pane) else { return };
        let [x, y] = shares(b, drag.from);
        let stations = self.model.factory_shown(drag.pane).map(|factory| &factory.stations);
        let station = plan.under(&camera, x, y).and_then(|i| Some(stations?.get(i)?.id.clone()));
        self.floor_step(drag.pane, Step::Pick(station), window, cx);
    }

    /// As over the code city: a wheel's lines zoom, a trackpad moves it, with ⌥ turns it, with ⌘ zooms.
    fn floor_wheel(&mut self, id: PaneId, e: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            return;
        }
        let zoom = |factor: f32| self.floor_zoom(id, e.position, factor);
        let step = match e.delta {
            ScrollDelta::Lines(d) => zoom(ZOOM_PER_LINE.powf(-d.y)),
            ScrollDelta::Pixels(d) if e.modifiers.alt => {
                let (yaw, pitch) = (-f32::from(d.x) * ORBIT_PER_POINT, f32::from(d.y) * ORBIT_PER_POINT);
                Some(Step::Orbit { yaw, pitch })
            }
            ScrollDelta::Pixels(d) if e.modifiers.platform => zoom(ZOOM_PER_POINT.powf(-f32::from(d.y))),
            ScrollDelta::Pixels(d) => self.floor_pan(id, e.position, d),
        };
        if let Some(step) = step {
            self.floor_step(id, step, window, cx);
            cx.stop_propagation();
        }
    }

    /// What comment mode picks over a city: each belt and station, told by the file, its lines and their text.
    pub(crate) fn floor_parts(
        &self,
        id: PaneId,
        factory: &Factory,
        text: &[String],
    ) -> Vec<(&'static str, Bounds<Pixels>, String)> {
        let Some((camera, b, plan, _)) = self.floor_camera(id) else { return Vec::new() };
        let part = |solids: &[Solid], said: String| {
            let all = solids
                .iter()
                .filter_map(|solid| camera.bounds(*solid))
                .map(|[x, y, w, h]| Bounds::from_corners(within(b, (x, y)), within(b, (x + w, y + h))));
            Some(("AXGroup", all.reduce(|a, b| a.union(&b))?.intersect(&b), said))
        };
        let lines = |station: &Station| {
            let said = station.lines.and_then(|[a, z]| Some((a, z, text.get(a as usize - 1..z as usize)?.join("\n"))));
            match said {
                Some((a, z, said)) => format!("{}:{a}-{z}\n{said}", factory.file),
                None => format!("{}, station {}", factory.file, station.id),
            }
        };
        // A stretch at a time: round a bend there is ground, not belt.
        let belts = plan.belts.iter().filter_map(|belt| {
            let from = factory.stations.get(belt.from)?;
            let to = belt.to.map_or(Some("the repository"), |to| Some(&factory.stations.get(to)?.id))?;
            let said = format!("The way from {} to {to}, {}", from.id, lines(from));
            Some(plan.seen(belt).filter_map(move |laid| part(&[laid], said.clone())))
        });
        let belts = belts.flatten();
        let stations = plan.sites.iter().zip(&factory.stations);
        let stations = stations.filter_map(|(site, station)| part(&[site.pad, site.body], lines(station)));
        std::iter::once(("AXList", b, String::new())).chain(belts).chain(stations).collect()
    }

    /// A viewer's city as the state gives it, for tests: how it is seen, and how many stations are drawn.
    pub(crate) fn floor_state(&self, id: PaneId) -> serde_json::Value {
        let canvas = self.model.factory_canvas(id);
        let drawn = self.floors.drawn.borrow();
        let shown = drawn.get(&id).filter(|floor| floor.shown.as_ref().map(|(_, key, _)| key) == floor.asked.as_ref());
        let key = shown.and_then(|floor| Some(&floor.shown.as_ref()?.1));
        serde_json::json!({
            "flat": canvas.flat,
            "picked": canvas.picked.is_some(),
            "told": canvas.told,
            "moved": canvas.view != View::default(),
            "stations": key.map(|key| key.plan.sites.len()),
            "broken": key.map(|key| key.broken.len()),
            "code": key.is_some_and(|key| key.code.is_some()),
            "demo": canvas.demo,
            "at": canvas.at(),
            "plays": canvas.plays,
            "trail": canvas.trail.is_some(),
            "written": self.model.factory_shown(id).map(|factory| self.model.factory_entries(factory).len()),
            "power": self.model.factory_shown(id).map(|factory| format!("{:?}", self.model.factory_power(factory))),
            "landed": key.map(|key| key.work.landed),
            "moving": key.map(|key| key.work.moving.len()),
            "held": key.map(|key| key.work.held.iter().map(Held::count).collect::<Vec<_>>()),
            "running": key.map(|key| key.work.held.iter().filter(|held| held.running).count()),
        })
    }
}

/// How a packet's last try ended: a line of it, all on hover. Its agent's words in quotes, never taken for ours; a
/// clone's words may be in them. `word`: ours, before them; `more`: theirs, on hover alone.
fn packet_said(id: impl Into<ElementId>, word: &str, (how, said): &(How, String), more: &str) -> AnyElement {
    let said = transcript::clean(&format!("{said}{more}"));
    let line = said.lines().next().unwrap_or_default();
    let (line, color) = match how {
        How::Done => (format!("“{line}”"), theme::MUTED),
        How::Failed => (format!("“{line}”"), theme::ERROR),
        How::Stopped => (line.to_string(), theme::MUTED),
    };
    let word = (!word.is_empty()).then(|| div().flex_none().text_color(rgb(theme::MUTED)).child(word.to_string()));
    div()
        .id(id)
        .w_full()
        .flex()
        .gap_1()
        .children(word)
        .child(div().flex_1().min_w_0().truncate().text_color(rgb(color)).child(line))
        .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(said.clone().into()))))
        .into_any_element()
}

/// A part of a station's card with a text: its title, and → at its right.
fn told_part(title: impl IntoElement, open: gpui::Stateful<gpui::Div>) -> gpui::Div {
    let head = div().flex().items_center().justify_between().text_color(rgb(theme::MUTED)).child(title).child(open);
    div().group("factory-told").pt_1().border_t_1().border_color(rgb(theme::BORDER)).child(head)
}

/// A card at the city's right, under the tools: in a narrow pane it would cover them.
pub(crate) fn card(id: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(id.into()))
        .absolute()
        .top(px(42.))
        .right_2()
        .w(px(240.))
        .max_w(relative(0.96))
        .p_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(theme::RADIUS_SM))
        .border_1()
        .border_color(rgb(theme::BORDER_STRONG))
        .bg(rgb(theme::RAISED))
        .text_xs()
        .text_color(rgb(theme::TEXT))
        .occlude()
}

/// What is wrong with a factory, while no station's own card is open.
fn wrong(factory: &Factory) -> AnyElement {
    card("factory-wrong".into())
        .child(div().text_color(rgb(theme::ERROR)).child(crate::factories::said(factory)))
        .children(factory.problems.iter().map(|said| div().child(said.clone())))
        .children((factory.more > 0).then(|| div().child(format!("and {} more", factory.more))))
        .into_any_element()
}
