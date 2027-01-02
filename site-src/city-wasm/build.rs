//! Copies the app's renderer (`boxes_gpu.rs`, `city_gpu.rs`, `city_text.rs`) and swaps the few lines a browser
//! cannot run. Each swap must still match, so a change to the renderer fails here, not on the page.
use std::{env, fs, path::Path};

fn main() {
    let app = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../crates/ottospace/src");
    let out = env::var("OUT_DIR").unwrap();
    let copy = |name: &str, swaps: &[(&str, &str)]| {
        let from = app.join(name);
        println!("cargo:rerun-if-changed={}", from.display());
        let mut text = fs::read_to_string(&from).unwrap();
        // Its tests stay behind, and its inner docs (this is included, not a file of its own).
        text.truncate(text.find("#[cfg(test)]\nmod tests").unwrap_or(text.len()));
        text = text.lines().filter(|l| !l.starts_with("//!")).collect::<Vec<_>>().join("\n");
        for (old, new) in swaps {
            assert!(text.contains(old), "{name} no longer has: {old}");
            text = text.replace(old, new);
        }
        fs::write(Path::new(&out).join(name), text).unwrap();
    };
    copy(
        "boxes_gpu.rs",
        &[
            ("std::time::Instant", "web_time::Instant"),
            ("wgpu::TextureFormat::Bgra8Unorm", "wgpu::TextureFormat::Rgba8Unorm"),
            // The page's canvas is the surface, and WebGL2 opens an adapter only for one.
            ("pub fn new() -> Result<Self, NoGpu> {", "pub fn open(canvas: web_sys::HtmlCanvasElement) -> Result<(Self, wgpu::Surface<'static>), NoGpu> {"),
            (
                "let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))",
                "let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas)).map_err(|e| NoGpu { stage: \"surface\", error: e.to_string(), adapter: None })?;\n        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() }))",
            ),
            (
                "&wgpu::DeviceDescriptor::default()",
                "&wgpu::DeviceDescriptor { required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()), ..Default::default() }",
            ),
            (
                "Ok(Self { instance, device, queue, pipeline, glass, grid, ranges, uniform, group, layout, kept, text })",
                "Ok((Self { instance, device, queue, pipeline, glass, grid, ranges, uniform, group, layout, kept, text }, surface))",
            ),
            ("wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)", "{ let _ = layer; unreachable!() }"),
        ],
    );
    copy("city_gpu.rs", &[]);
    copy(
        "city_text.rs",
        &[(
            "DATA.get_or_init(|| paths.iter().find_map(|p| std::fs::read(p).ok())).as_deref()",
            "let _ = (&DATA, paths); Some(crate::FONT)",
        )],
    );
}
