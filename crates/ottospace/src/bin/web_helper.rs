//! Chromium's child processes for web panes (renderer, GPU, utility): each helper app in the
//! web bundle runs this (`scripts/web-bundle`).
use cef::{args::Args, *};

#[path = "../web_scheme.rs"]
mod web_scheme;

wrap_app! {
    struct HelperApp;

    impl App {
        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            web_scheme::register(registrar);
        }
    }
}

fn main() {
    let args = Args::new();
    // Seatbelt first, before Chromium loads: a renderer runs untrusted pages. Held to exit.
    let mut sandbox = sandbox::Sandbox::new();
    sandbox.initialize(args.as_main_args());
    // A helper sits at Frameworks/<name> Helper.app/Contents/MacOS: the framework is three up.
    let Ok(exe) = std::env::current_exe() else { std::process::exit(1) };
    let loader = library_loader::LibraryLoader::new(&exe, true);
    if !loader.load() {
        std::process::exit(1);
    }
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    std::process::exit(execute_process(Some(args.as_main_args()), Some(&mut HelperApp::new()), std::ptr::null_mut()));
}
