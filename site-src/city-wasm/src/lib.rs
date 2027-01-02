//! The app's code city on a page's canvas: its layout, levels of detail and shaders are the
//! app's own (`ottospace-core`, `boxes_gpu.rs`, `city_gpu.rs`, `city_text.rs`); this file does what `city.rs` does.
#![allow(dead_code, unused_unsafe, clippy::all)]

use ottospace_core::atlas::{self, Atlas};
use ottospace_core::city_colours::{self, FolderColours};
use ottospace_core::city_layers::Rest;
use ottospace_core::city_walls;
use ottospace_core::scene::{self, Kind, Layout, Scene};
use ottospace_core::space::{self, View};
use ottospace_core::theme::{self, Token};
use ottospace_core::{city_kinds, lod, strata};
use wasm_bindgen::prelude::*;

/// Inter, semibold, ASCII: the app reads macOS's own font, which a page may not carry.
static FONT: &[u8] = include_bytes!("../font/inter-600.ttf");

mod boxes_gpu {
    include!(concat!(env!("OUT_DIR"), "/boxes_gpu.rs"));
}
mod city_gpu {
    include!(concat!(env!("OUT_DIR"), "/city_gpu.rs"));
}
mod city_text {
    include!(concat!(env!("OUT_DIR"), "/city_text.rs"));
}

/// The app's `look`, on its dark theme.
mod look {
    use super::Token;
    use ottospace_core::review::Status;
    use ottospace_core::theme::Theme;
    pub struct Rgba {
        pub r: f32,
        pub g: f32,
        pub b: f32,
    }
    pub fn hex(token: Token) -> u32 {
        theme().hex(token)
    }
    pub fn theme() -> &'static Theme {
        &Theme::DARK
    }
    /// A changed file's colour, and a colour as the theme shows it: as they are, on the dark one.
    pub fn change(status: Status) -> u32 {
        status.colour()
    }
    pub fn by_day(hex: u32) -> u32 {
        hex
    }
    pub fn rgb(hex: u32) -> Rgba {
        let c = |shift: u32| (hex >> shift & 0xff) as f32 / 255.;
        Rgba { r: c(16), g: c(8), b: c(0) }
    }
    /// The app keeps its city dark under a light theme; here there is only the dark one.
    pub mod on_dark {
        pub use super::hex;
    }
}

/// The app's review layer: files by path, sorted.
mod city {
    use ottospace_core::review::File;
    #[derive(Default)]
    pub struct Changes(pub Vec<File>);
    impl Changes {
        pub fn file(&self, id: &str) -> Option<&File> {
            let path = id.strip_suffix('/').unwrap_or(id);
            self.0.iter().find(|f| f.path == path)
        }

        /// No change here: every folder whole.
        pub fn kept(&self, _: &str, _: ottospace_core::city_layers::Rest) -> f32 {
            1.
        }
    }
}

use boxes_gpu::{Gpu, rgb};
use city_gpu::Boxes;
use city_text::Label;

#[wasm_bindgen]
pub struct City {
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    plan: Atlas,
    size: (u32, u32),
    scale: f32,
    view: View,
    flight: Option<(View, View)>,
    lit: Vec<(String, u32)>,
    laid: Option<Laid>,
    detail: Option<lod::Detail>,
    scene: Option<Scene>,
}

struct Laid {
    layout: Layout,
    boxes: Boxes,
    tree: lod::Tree,
}

/// `data`: each file as `path\tlines`, a blank line, then each commit as `time\ttype\tfile numbers`.
fn plan(data: &str) -> Option<Atlas> {
    let (files, commits) = data.split_once("\n\n")?;
    let files: Vec<(String, u64)> = files
        .lines()
        .filter_map(|l| l.split_once('\t').and_then(|(path, n)| Some((path.to_string(), n.parse().ok()?))))
        .collect();
    // Back to `git log`'s words, so the app's own reader makes the strata.
    let mut log = String::new();
    for line in commits.lines() {
        let mut part = line.split('\t');
        let (at, kind, touched) = (part.next()?, part.next()?, part.next()?);
        log += &format!("\x01{at}\t{kind}: \0\n");
        for i in touched.split(',').filter_map(|i| i.parse::<usize>().ok()) {
            log += &files.get(i)?.0;
            log.push('\0');
        }
    }
    Some(atlas::atlas(&atlas::repo_with(&files, &strata::history(&log))))
}

#[wasm_bindgen]
impl City {
    /// The city of `data` on `canvas`, or why there is none.
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: web_sys::HtmlCanvasElement, data: &str) -> Result<City, JsError> {
        console_error_panic_hook::set_once();
        let plan = plan(data).ok_or_else(|| JsError::new("no city in the data"))?;
        let (gpu, surface) = Gpu::open(canvas).map_err(|e| JsError::new(&e.to_string()))?;
        Ok(City {
            gpu,
            surface,
            plan,
            size: (0, 0),
            scale: 1.,
            view: View::default(),
            flight: None,
            lit: Vec::new(),
            laid: None,
            detail: None,
            scene: None,
        })
    }

    /// `w` by `h` pixels, `scale` of them a point.
    pub fn resize(&mut self, w: u32, h: u32, scale: f32) {
        if (w, h, scale) != (self.size.0, self.size.1, self.scale) && w > 0 && h > 0 {
            (self.size, self.scale, self.laid) = ((w, h), scale, None);
            self.gpu.configure(&self.surface, w, h);
        }
    }

    /// Pan is `x`, `z`.
    pub fn set_view(&mut self, yaw: f32, pitch: f32, zoom: f32, x: f32, z: f32, lift: f32, elevation: f32) {
        self.view = View { yaw, pitch, zoom, pan: [x, z], lift, elevation }.clamped();
    }

    pub fn orbit(&mut self, yaw: f32, pitch: f32) {
        self.view = self.view.orbited(yaw, pitch);
    }

    /// Nearer or farther about the point of the city under `x`, `y` (shares of the picture).
    pub fn zoom(&mut self, factor: f32, x: f32, y: f32) {
        let Some((scene, fit)) = self.scene.as_ref().and_then(|s| Some((s, s.fit?))) else { return };
        let Some(camera) = scene.camera else { return };
        let struck = scene.struck(&camera, x, y).map(|(_, at)| at);
        let ground = || camera.ground(x, y).map(|[x, z]| [x, camera.target[1], z]);
        let at = struck.or_else(ground).unwrap_or(camera.target);
        self.view = self.view.zoomed(factor, [at[0] - fit.target[0], at[1], at[2] - fit.target[2]]);
    }

    /// Aims at `path`'s building (or folder) from where the camera is, `zoom` near; an empty path: the
    /// whole city. `fly` then goes there.
    pub fn aim(&mut self, path: &str, zoom: f32, yaw: f32, pitch: f32) -> bool {
        self.lay();
        let Some(laid) = &self.laid else { return false };
        let to = if path.is_empty() {
            View { yaw, pitch, ..View::default() }
        } else {
            let scene = laid.layout.scene(&self.view);
            let block = self.plan.index(path).and_then(|p| scene.blocks.iter().find(|b| b.place == Some(p)));
            let (Some(block), Some(fit)) = (block, scene.fit) else { return false };
            let [x, y, z] = block.top();
            View { yaw, pitch, zoom, pan: [x - fit.target[0], z - fit.target[2]], lift: 0., elevation: y }
        };
        self.flight = Some((self.view, to.clamped()));
        true
    }

    /// The camera at share `t` of the way `aim` set.
    pub fn fly(&mut self, t: f32) {
        if let Some((from, to)) = self.flight {
            self.view = from.towards(to, t);
        }
    }

    /// Buildings lit, each a path and its colour.
    pub fn light(&mut self, paths: Vec<String>, colours: Vec<u32>) {
        let lit: Vec<_> = paths.into_iter().zip(colours).collect();
        if lit != self.lit {
            (self.lit, self.laid) = (lit, None);
        }
    }

    /// Where `path`'s building's top is in the picture (shares of it) and 1 if it is
    /// inside it (it may stand behind another); its closed folder's top while that stands for it.
    pub fn project(&self, path: &str) -> Vec<f32> {
        let none = || vec![0., 0., 0.];
        let (Some(scene), Some(laid)) = (&self.scene, &self.laid) else { return none() };
        let Some(camera) = scene.camera else { return none() };
        let found = self.plan.index(path).and_then(|p| scene.blocks.iter().position(|b| b.place == Some(p)));
        let Some(mut i) = found else { return none() };
        while !scene.is_shown(i) {
            let Some(up) = laid.tree.parent(i) else { return none() };
            i = up;
        }
        let Some((x, y)) = camera.project(scene.blocks[i].top()) else { return none() };
        let inside = (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y);
        vec![x, y, if inside { 1. } else { 0. }]
    }

    /// The path of the building or folder under a point of the picture (shares of it).
    pub fn pick(&self, x: f32, y: f32) -> Option<String> {
        let scene = self.scene.as_ref()?;
        let place = scene.blocks[scene.hit(x, y)?].place?;
        Some(self.plan.places.get(place)?.id.clone())
    }

    /// Draws one picture at `now` ms: whether it changes on its own yet.
    pub fn render(&mut self, now: f64, calm: bool) -> Result<bool, JsError> {
        if self.size.0 == 0 {
            return Ok(false);
        }
        self.lay();
        let Some(laid) = &self.laid else { return Ok(false) };
        let h = self.size.1 as f32;
        let mut scene = laid.layout.scene(&self.view);
        let (now, fade) = (now as u64, if calm { 0 } else { lod::FADE_MS });
        let camera = scene.camera.ok_or_else(|| JsError::new("no camera"))?;
        let (detail, waits) = laid.tree.select(&camera, h, now, self.detail.as_ref());
        (scene.shown, scene.glow) = laid.tree.apply(&mut scene.blocks, &detail, now, fade);
        let settling = waits || laid.tree.changing(&detail, now, fade);
        let labels = self.labels(&scene);
        self.gpu
            .render_into(&self.surface, &scene, &laid.boxes, 1., true, &labels)
            .map_err(|e| JsError::new(&e))?;
        (self.detail, self.scene) = (Some(detail), Some(scene));
        Ok(settling)
    }
}

impl City {
    /// The city laid out, its boxes and levels of detail made: once a size and a set of lit files.
    fn lay(&mut self) {
        if self.laid.is_some() || self.size.0 == 0 {
            return;
        }
        let lit: Vec<(&str, u32)> = self.lit.iter().map(|(path, colour)| (path.as_str(), *colour)).collect();
        let layout = scene::layout(&self.plan, &lit, self.size.0 as f32 / self.size.1 as f32, space::LOWER);
        let mut scene = layout.scene(&View::default());
        scene.tints = city_colours::tints(&self.plan, &layout.blocks, &FolderColours::built_in());
        scene.caps = city_kinds::caps(&self.plan, &scene.blocks);
        let boxes = Boxes::for_city(&scene, (true, Rest::Glass, false), &self.plan, &Default::default(), &layout.blocks, true);
        let tree = lod::Tree::new(&self.plan, &layout.blocks).with_files(&self.plan, &layout.blocks, &[]);
        self.laid = Some(Laid { layout, boxes, tree });
    }

    /// The big folders' names on their plinths, as `city.rs`'s `make`. Files are not named here.
    fn labels(&self, scene: &Scene) -> Vec<Label> {
        let view = [self.size.0 as f32, self.size.1 as f32];
        let name = |place: usize| Some(self.plan.places.get(place)?.label.to_uppercase());
        let wide = |place| self.gpu.measure(&name(place)?);
        let labels = city_walls::signs(scene, wide, view, self.scale).into_iter().filter_map(|s| {
            let [r, g, b] = rgb(look::hex(theme::TEXT));
            let a = if matches!(scene.blocks[s.block].kind, Kind::Plate(1)) { 0.95 } else { 0.8 };
            let (origin, across, up, em) = (s.origin, s.across, s.up, s.em);
            Some(Label { text: name(s.place)?, origin, across, up, em, colour: [r, g, b, a], on_top: false, backing: None })
        });
        labels.collect()
    }
}
