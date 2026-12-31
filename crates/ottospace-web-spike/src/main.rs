//! Chromium (CEF) in a GPUI window on Windows: `ottospace-web-spike [<url>]`. `--test <png>`: a page of its own with
//! no window, pressed and typed in through the same calls, and its picture. This program is Chromium's child
//! processes too.

#[cfg(windows)]
mod web;

fn main() {
    #[cfg(windows)]
    std::process::exit(web::main());
    #[cfg(not(windows))]
    eprintln!("Windows only: the app has web panes here");
}
