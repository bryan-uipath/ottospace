//! A factory's file as its city (`factories` flag; the core's `factory_city` says where each thing stands):
//! its picture, made on a thread of its own with the code city's GPU, names and a card over it, and the
//! pointer. Its repository's own code city stands where the work ends, drawn by the code city's boxes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use gpui::{
    AnyElement, Bounds, Context, Corners, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    RenderImage, ScrollDelta, ScrollWheelEvent, Window, canvas, div, point, prelude::*, px, relative, svg,
};
use ottospace_core::atlas::Atlas;
use ottospace_core::city_colours::{self, FolderColours};
use ottospace_core::city_layers::Rest;
use ottospace_core::factories::{Factory, Kind, Role, Station};
use ottospace_core::factory_city::{Belt, Canvas, FLAT, Plan, Site, Step};
use ottospace_core::space::{Camera, Solid, View, WIDE};
use ottospace_core::theme::Token;
use ottospace_core::viewer::Lines;
use ottospace_core::{Action, Axis, Origin, PaneId, city_kinds, lod, scene, theme};

use crate::boxes_gpu::{Gpu, Instance, Look, Shown, Standing};
use crate::city::{
    CLICK_SLOP, ORBIT_PER_POINT, SharedGpu, ZOOM_PER_LINE, ZOOM_PER_POINT, latest_each, shares, synthwave,
};
use crate::city_gpu::Boxes;
use crate::look::{hex, rgb};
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
}

#[derive(Default)]
pub struct Floors {
    /// Started at the first city drawn.
    painter: RefCell<Option<Painter>>,
    drawn: RefCell<HashMap<PaneId, Floor>>,
    drag: Option<Drag>,
    opens: u64,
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
}

impl Town {
    fn of(atlas: &Arc<Atlas>, key: &Key) -> Town {
        let layout = scene::layout(atlas, &[], 1.6, 0.);
        let rule = FolderColours::new(&key.folders.iter().cloned().collect());
        let rule = rule.unwrap_or_else(|_| FolderColours::built_in());
        let mut scene = layout.scene(&View::default());
        scene.tints = city_colours::tints(atlas, &layout.blocks, &rule);
        scene.caps = city_kinds::caps(atlas, &scene.blocks);
        let changes = Default::default();
        let boxes = Boxes::for_city(&scene, (key.glass, Rest::Glass), atlas, &changes, &layout.blocks, false);
        Town { boxes, tree: lod::Tree::new(atlas, &layout.blocks), layout }
    }

    /// Its boxes standing on `site`, as `camera` sees them from there: how many are solid, and all.
    fn on(&self, site: &Solid, camera: &Camera, flat: bool, look: &Look, height: u32) -> (usize, Vec<Instance>) {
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
        (shown.solid as usize, all)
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

/// `site`'s boxes: its pad, its storeys, and its roof in its colour.
fn building(site: &Site, picked: bool, broken: bool) -> Vec<Instance> {
    let own = if broken { hex(theme::ERROR) } else { colour(site.role) };
    let edge = if picked { hex(theme::TEXT) } else { ottospace_core::palette::dim(own, hex(Token::FactoryPad)) };
    let mut out = vec![slab(&site.pad, hex(Token::FactoryPad), edge, 0.9, 0., None)];
    let (low, high) = (site.body.min[1], site.body.max[1]);
    let storey = (high - low) / site.storeys as f32;
    for i in 0..site.storeys {
        let y = low + storey * i as f32;
        let mut one = site.body;
        (one.min[1], one.max[1]) = (y, y + storey);
        let roof = (i + 1 == site.storeys).then_some((own, storey * 0.3));
        out.push(slab(
            &one,
            hex(Token::FactoryWall),
            ottospace_core::palette::dim(own, hex(Token::FactoryWall)),
            1.,
            0.,
            roof,
        ));
    }
    out
}

/// The arrows on a belt, the way work goes, clear of its stations.
fn arrows(belt: &Belt, plan: &Plan) -> Vec<Standing> {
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
        for i in 1..n as usize {
            let at = long * i as f32 / n;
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
    let plan = if key.canvas.flat { key.plan.clone().flat() } else { key.plan.clone() };
    let look = Look { camera, rise: 1., synthwave: key.synthwave, labels: &[] };
    let shown = |height: u32| {
        let mut instances: Vec<Instance> = Vec::new();
        for solid in plan.belts.iter().flat_map(|belt| &belt.laid) {
            instances.push(slab(solid, hex(Token::FactoryBelt), hex(Token::FactoryBeltEdge), 1., 1., None));
        }
        for (i, site) in plan.sites.iter().enumerate() {
            instances.extend(building(site, key.picked == Some(i), key.broken.contains(&i)));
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
        let mut quads: Vec<Standing> = plan.belts.iter().flat_map(|belt| arrows(belt, &plan)).collect();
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
    fn floor_ask(&self, id: PaneId, size: (u32, u32)) {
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

    /// Takes the pictures made, and forgets the panes gone.
    pub(crate) fn take_floors(&mut self, cx: &mut Context<Self>) {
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
            cx.drop_image(image, None);
        }
    }

    /// Pane `id`'s factory as its city: the picture, each station's name, and the card of the one picked.
    pub(crate) fn factory_floor(&self, id: PaneId, factory: &Factory, cx: &Context<Self>) -> AnyElement {
        let (this, view) = (cx.entity(), cx.entity());
        let picture = canvas(
            move |bounds, window, cx| {
                let scale = window.scale_factor();
                let px = |v: Pixels| (f32::from(v) * scale).round().max(0.) as u32;
                let this = this.read(cx);
                this.floors.drawn.borrow_mut().entry(id).or_default().bounds = bounds;
                this.floor_ask(id, (px(bounds.size.width), px(bounds.size.height)));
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
            let sites = if key.canvas.flat { key.plan.clone().flat().sites } else { key.plan.sites.clone() };
            let name =
                |(site, station): (Site, &Station)| self.station_name(id, &site, station, (camera, key.plan.cell), cx);
            let code = key.plan.code.zip(factory.repo.as_deref()).and_then(|(site, repo)| {
                let there = named_at(camera, [site.top()[0], 0., site.min[2]])?;
                let name = div().mt_1().text_xs().text_color(rgb(theme::MUTED));
                // Only a listed repository's files are read.
                let listed = self.model.repos.iter().any(|listed| listed.path == repo);
                let said = ottospace_core::repos::name_of(repo);
                let said = if listed { said } else { format!("{said}: add it in Repos to see its code") };
                Some(there.child(name.child(said)).into_any_element())
            });
            sites.into_iter().zip(&factory.stations).flat_map(name).chain(code).collect::<Vec<_>>()
        });
        let names: Vec<AnyElement> = names.collect();
        let press = |button| {
            cx.listener(move |this: &mut Self, e: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>| {
                if this.input == Origin::User {
                    let (from, last) = (e.position, e.position);
                    this.floors.drag = Some(Drag { pane: id, button, from, last, moving: false });
                }
            })
        };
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
        let tools = div().absolute().top_2().left_2().flex().items_center().gap_2().child(ways).children(reset);
        let open = factory.stations.iter().find(|station| picked.picked.as_deref() == Some(&station.id));
        let card = match open {
            Some(station) => Some(self.station_card(id, factory, station, cx)),
            None => (!factory.problems.is_empty()).then(|| wrong(factory)),
        };
        div()
            .id(ElementId::Name(format!("factory-floor:{id}").into()))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, press(MouseButton::Left))
            .on_mouse_down(MouseButton::Middle, press(MouseButton::Middle))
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
            .children(card)
            .into_any_element()
    }

    /// Station `station`'s name under it, more on hover, and over an agent's the icon of what runs it.
    fn station_name(
        &self,
        id: PaneId,
        site: &Site,
        station: &Station,
        (camera, cell): (&Camera, f32),
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let top = site.body.top();
        let foot = [top[0], 0., site.pad.min[2]];
        let at = |p| named_at(camera, p);
        let picked = station.id.clone();
        let mark = format!("factory-station:{id}:{}", station.id);
        let hover = format!("{}\n{}", does(station), station.said());
        let name = div()
            .id(ElementId::Name(mark.clone().into()))
            .relative()
            .mt_1()
            .px_1p5()
            .rounded(px(theme::RADIUS_SM))
            .bg(gpui::Rgba { a: 0.72, ..rgb(theme::BACKGROUND) })
            .text_xs()
            .text_color(rgb(theme::TEXT))
            .child(station.id.clone())
            .child(self.controls.mark(mark))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.floor_step(id, Step::Pick(Some(picked.clone())), window, cx);
            }))
            .tooltip(move |_, cx| gpui::AnyView::from(cx.new(|_| crate::Tooltip(hover.clone().into()))));
        let runner = match &station.kind {
            Kind::Agent(agent) => self.model.factory_agent(&agent.name).0.runner,
            _ => None,
        };
        // Clear of the roof's sign: over it, or from above at the pad's corner.
        let over = match top[1] > cell * FLAT {
            true => [top[0], top[1] + cell * 0.3, top[2]],
            false => [site.pad.min[0], 0., site.pad.max[2]],
        };
        // Someone works here: seen over its roof, still, as nothing runs yet.
        let icon = runner.zip(at(over)).map(|(runner, there)| {
            let icon = svg().path(runner.spec().icon).size(px(16.)).text_color(rgb(theme::TEXT));
            let disc = div().mt(px(-13.)).size(px(26.)).flex().items_center().justify_center().rounded_full();
            let disc = disc.bg(gpui::Rgba { a: 0.72, ..rgb(theme::BACKGROUND) }).child(icon);
            there.child(disc).into_any_element()
        });
        at(foot).map(|there| there.child(name).into_any_element()).into_iter().chain(icon).collect()
    }

    /// What the picked station is: who works there and what they are told, where its work goes, what is wrong.
    fn station_card(&self, id: PaneId, factory: &Factory, station: &Station, cx: &Context<Self>) -> AnyElement {
        let row = |what: &'static str, said: String| {
            let what = div().w(px(56.)).flex_none().text_color(rgb(theme::MUTED)).child(what);
            div().flex().gap_2().child(what).child(div().flex_1().min_w(px(0.)).child(said))
        };
        let (mut rows, mut told) = (Vec::new(), None);
        match &station.kind {
            Kind::Agent(agent) => {
                let (who, prompt) = self.model.factory_agent(&agent.name);
                rows.push(row("Agent", agent.name.clone()));
                rows.extend(who.runner.map(|runner| row("Runs", runner.spec().display.into())));
                rows.extend(who.runner.map(|_| row("Model", who.model.unwrap_or_else(|| "its default".into()))));
                told = prompt.map(|prompt| {
                    let prompt = div()
                        .id(ElementId::Name(format!("factory-told:{id}").into()))
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .text_color(rgb(theme::MUTED))
                        .child(prompt.to_string());
                    div().pt_1().border_t_1().border_color(rgb(theme::BORDER)).child(prompt)
                });
            }
            Kind::Routine { name, .. } => rows.push(row("Routine", name.clone())),
            _ => {}
        }
        rows.extend(
            station.to.iter().map(|(answer, to)| row(answer.map_or("Then", |answer| answer.name()), to.clone())),
        );
        let wrong = factory.wrong_at(&station.id);
        let wrong = wrong.map(|said| div().text_color(rgb(theme::ERROR)).child(said.to_string()));
        let mark = format!("factory-lines:{id}");
        let lines = station.lines.map(|[first, last]| {
            let label = ui::Button::Secondary("Show in file".into());
            let path = factory.file.clone();
            ui::button(ElementId::Name(mark.clone().into()), label, ui::State::Rest)
                .child(self.controls.mark(mark))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let open = Action::OpenFile {
                        path: path.clone(),
                        axis: Axis::Right,
                        beside: Some(id),
                        reuse: true,
                        at: Some(Lines { first, last }),
                        owner: None,
                        tab: false,
                    };
                    this.dispatch(open, this.input, window, cx);
                }))
        });
        let own = format!("factory-card:{id}");
        card(own.clone())
            .child(self.controls.mark(own))
            .child(div().text_sm().text_color(rgb(theme::TEXT)).child(station.id.clone()))
            .child(div().text_color(rgb(theme::MUTED)).child(does(station)))
            .children(wrong)
            .children(rows)
            .children(told)
            .children(lines.map(|lines| div().flex().pt_1().child(lines)))
            .into_any_element()
    }

    /// `id`'s city as last drawn: its camera, where it is, its plan and how it was seen.
    fn floor_camera(&self, id: PaneId) -> Option<(Camera, Bounds<Pixels>, Plan, View)> {
        let drawn = self.floors.drawn.borrow();
        let floor = drawn.get(&id)?;
        let (_, key, camera) = floor.shown.as_ref()?;
        let plan = if key.canvas.flat { key.plan.clone().flat() } else { key.plan.clone() };
        Some((*camera, floor.bounds, plan, key.canvas.view))
    }

    fn floor_step(&mut self, pane: PaneId, step: Step, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::FactoryStep { pane, step }, self.input, window, cx);
        cx.notify();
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
        let Some(drag) = self.floors.drag.take().filter(|drag| !drag.moving && drag.button == MouseButton::Left) else {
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
            Some(belt.laid.iter().filter_map(move |laid| part(std::slice::from_ref(laid), said.clone())))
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
            "moved": canvas.view != View::default(),
            "stations": key.map(|key| key.plan.sites.len()),
            "broken": key.map(|key| key.broken.len()),
            "code": key.is_some_and(|key| key.code.is_some()),
        })
    }
}

/// A card at the city's right.
fn card(id: String) -> gpui::Stateful<gpui::Div> {
    div()
        .id(ElementId::Name(id.into()))
        .absolute()
        .top_2()
        .right_2()
        .w(px(240.))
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
