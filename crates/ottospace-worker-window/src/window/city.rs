//! A repository's code city as a picture, by the app's own renderer: what `site-src/city-wasm` does
//! on a page, read back for GPUI to paint. Runs off the window's thread.

use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;
use ottospace_core::atlas::Atlas;
use ottospace_core::city_colours::{self, FolderColours};
use ottospace_core::city_layers::Rest;
use ottospace_core::scene::{self, Kind, Layout, Scene};
use ottospace_core::space::{self, View};
use ottospace_core::theme;
use ottospace_core::{city_kinds, city_walls, lod};

use crate::boxes_gpu::{Gpu, rgb};
use crate::city_gpu::Boxes;
use crate::city_text::Label;

/// What a picture is of.
#[derive(Clone)]
pub(crate) struct Ask {
    pub(crate) plan: Arc<Atlas>,
    /// Files lit, each its path and colour.
    pub(crate) lit: Vec<(String, u32)>,
    pub(crate) view: View,
    /// In pixels, `scale` of them a point.
    pub(crate) size: (u32, u32),
    pub(crate) scale: f32,
    /// Its big folders' names on their plinths.
    pub(crate) named: bool,
}

impl Ask {
    fn same_city(&self, other: &Ask) -> bool {
        Arc::ptr_eq(&self.plan, &other.plan) && self.lit == other.lit && self.size == other.size
    }

    pub(crate) fn same(&self, other: &Ask) -> bool {
        self.same_city(other) && self.view == other.view && self.scale == other.scale
    }
}

struct Laid {
    of: Ask,
    layout: Layout,
    boxes: Boxes,
    tree: lod::Tree,
    detail: Option<lod::Detail>,
}

pub(crate) struct Renderer {
    gpu: Gpu,
    laid: Option<Laid>,
    since: Instant,
}

impl Renderer {
    pub(crate) fn new() -> Result<Self, String> {
        Ok(Self { gpu: Gpu::new().map_err(|e| e.to_string())?, laid: None, since: Instant::now() })
    }

    pub(crate) fn picture(&mut self, ask: &Ask) -> Result<Arc<RenderImage>, String> {
        if self.laid.as_ref().is_none_or(|laid| !laid.of.same_city(ask)) {
            self.laid = Some(lay(ask));
        }
        let laid = self.laid.as_mut().ok_or("no city")?;
        let mut scene = laid.layout.scene(&ask.view);
        let camera = scene.camera.ok_or("no camera")?;
        // No fade: the dashboard draws when something changed, not each frame.
        let now = self.since.elapsed().as_millis() as u64;
        let (detail, _) = laid.tree.select(&camera, ask.size.1 as f32, now, laid.detail.as_ref());
        (scene.shown, scene.glow) = laid.tree.apply(&mut scene.blocks, &detail, now, 0);
        laid.detail = Some(detail);
        let labels = if ask.named { labels(&self.gpu, &scene, ask) } else { Vec::new() };
        let (w, h) = ask.size;
        let picture = self.gpu.render_boxes(&scene, &laid.boxes, w, h, 1., false, &labels)?;
        let image = image::RgbaImage::from_raw(picture.width, picture.height, picture.bgra);
        let image = image.ok_or("a picture of the wrong size")?;
        Ok(Arc::new(RenderImage::new([image::Frame::new(image)])))
    }
}

fn lay(ask: &Ask) -> Laid {
    let lit: Vec<(&str, u32)> = ask.lit.iter().map(|(path, colour)| (path.as_str(), *colour)).collect();
    let layout = scene::layout(&ask.plan, &lit, ask.size.0 as f32 / ask.size.1 as f32, space::LOWER);
    let mut scene = layout.scene(&View::default());
    scene.tints = city_colours::tints(&ask.plan, &layout.blocks, &FolderColours::built_in());
    scene.caps = city_kinds::caps(&ask.plan, &scene.blocks);
    let boxes =
        Boxes::for_city(&scene, (true, Rest::Glass, false), &ask.plan, &Default::default(), &layout.blocks, true);
    let tree = lod::Tree::new(&ask.plan, &layout.blocks).with_files(&ask.plan, &layout.blocks, &[]);
    Laid { of: ask.clone(), layout, boxes, tree, detail: None }
}

/// The big folders' names on their plinths.
fn labels(gpu: &Gpu, scene: &Scene, ask: &Ask) -> Vec<Label> {
    let name = |place: usize| Some(ask.plan.places.get(place)?.label.to_uppercase());
    let wide = |place| gpu.measure(&name(place)?);
    let size = [ask.size.0 as f32, ask.size.1 as f32];
    let signs = city_walls::signs(scene, wide, size, ask.scale).into_iter();
    let label = |s: city_walls::Sign| {
        let [r, g, b] = rgb(crate::look::hex(theme::TEXT));
        let a = if matches!(scene.blocks[s.block].kind, Kind::Plate(1)) { 0.95 } else { 0.8 };
        let (origin, across, up, em) = (s.origin, s.across, s.up, s.em);
        Some(Label { text: name(s.place)?, origin, across, up, em, colour: [r, g, b, a], on_top: false, backing: None })
    };
    signs.filter_map(label).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This machine's own GPU (Windows: WARP where there is none) draws a city that is not one flat colour.
    #[test]
    fn a_city_is_drawn() {
        let files = [("src/a.rs".to_string(), 900), ("src/b.rs".to_string(), 200), ("docs/c.md".to_string(), 80)];
        let plan = Arc::new(ottospace_core::atlas::atlas(&ottospace_core::atlas::repo(&files)));
        let ask = Ask {
            plan,
            lit: vec![("src/a.rs".into(), 0xffb900)],
            view: View::default(),
            size: (320, 200),
            scale: 1.,
            named: true,
        };
        let mut renderer = match Renderer::new() {
            Ok(renderer) => renderer,
            Err(why) => return eprintln!("no GPU here: {why}"),
        };
        let image = renderer.picture(&ask).unwrap();
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 320 * 200 * 4);
        assert!(bytes.chunks(4).any(|pixel| pixel != &bytes[..4]));
    }
}
