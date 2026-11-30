//! Chromium's child processes for web panes (renderer, GPU, utility): each helper app in the
//! web bundle runs this (`scripts/web-bundle`).
use cef::{args::Args, *};

fn main() {
    let args = Args::new();
    // A helper sits at Frameworks/<name> Helper.app/Contents/MacOS: the framework is three up.
    let Ok(exe) = std::env::current_exe() else { std::process::exit(1) };
    let loader = library_loader::LibraryLoader::new(&exe, true);
    if !loader.load() {
        std::process::exit(1);
    }
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    std::process::exit(execute_process(Some(args.as_main_args()), None::<&mut App>, std::ptr::null_mut()));
}
