//! Copies the app's city renderer (`boxes_gpu.rs`, `city_gpu.rs`, `city_text.rs`) for the dashboard, as
//! `site-src/city-wasm` does for the home page. Each swap must still match: a change to the renderer fails here.
use std::{env, fs, path::Path};

fn main() {
    let app = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../ottospace/src");
    let out = env::var("OUT_DIR").unwrap();
    let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let copy = |name: &str, swaps: &[(&str, &str)]| {
        let from = app.join(name);
        println!("cargo:rerun-if-changed={}", from.display());
        let mut text = fs::read_to_string(&from).unwrap().replace("\r\n", "\n");
        // Its tests stay behind, and its inner docs (this is included, not a file of its own).
        text.truncate(text.find("\n#[cfg(test)]\n").map_or(text.len(), |at| at + 1));
        text = text.lines().filter(|l| !l.starts_with("//!")).collect::<Vec<_>>().join("\n");
        for (old, new) in swaps.iter().filter(|_| windows) {
            assert!(text.contains(old), "{name} no longer has: {old}");
            text = text.replace(old, new);
        }
        fs::write(Path::new(&out).join(name), text).unwrap();
    };
    // The dashboard's pictures are read back: no live layer, which only macOS has.
    let layer = ("wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer)", "{ let _ = layer; unreachable!() }");
    copy("boxes_gpu.rs", &[layer]);
    copy("city_gpu.rs", &[]);
    let fonts = r#"["/System/Library/Fonts/SFCompact.ttf", "/System/Library/Fonts/HelveticaNeue.ttc"]"#;
    copy("city_text.rs", &[(fonts, r#"[r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\segoeui.ttf"]"#)]);
}
