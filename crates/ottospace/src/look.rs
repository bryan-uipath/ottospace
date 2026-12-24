//! The colours views draw with: a token's value in the theme, or a colour that has no token
//! (a terminal cell's, a city roof's). Design: `docs/ai/theming.md`.

use std::sync::atomic::{AtomicPtr, Ordering};

use ottospace_core::theme::{Theme, Token};

/// What `rgb` takes.
pub(crate) trait Ink {
    fn hex(self) -> u32;
}

static LIVE: AtomicPtr<Theme> = AtomicPtr::new(std::ptr::null_mut());

/// The theme in use, on any thread.
pub(crate) fn theme() -> &'static Theme {
    // Null, or a theme `set` leaked: never freed, never written again.
    unsafe { LIVE.load(Ordering::Acquire).as_ref() }.unwrap_or(&Theme::DARK)
}

/// Draws with `theme` from now on. The last one is kept, some 500 bytes: a thread may still read it.
pub(crate) fn set(theme: Theme) {
    LIVE.store(Box::leak(Box::new(theme)), Ordering::Release);
}

/// Which theme is in use: another after each `set`. For what keeps a colour, to make it again.
pub(crate) fn id() -> usize {
    theme() as *const Theme as usize
}

impl Ink for Token {
    fn hex(self) -> u32 {
        theme().hex(self)
    }
}

impl Ink for u32 {
    fn hex(self) -> u32 {
        self
    }
}

/// A token's number, for what mixes it or hands it to another crate.
pub(crate) fn hex(token: Token) -> u32 {
    token.hex()
}

/// As `gpui::rgb`, of a token too: `rgb(theme::MUTED)`.
pub(crate) fn rgb(ink: impl Ink) -> gpui::Rgba {
    gpui::rgb(ink.hex())
}

#[cfg(test)]
mod tests {
    /// The files that write colours by value (`0x18181b`, `black()`), and how often: a theme cannot
    /// change those. Only ever lowered: a new colour is a `theme::Token`.
    const OWN_COLOURS: &[(&str, usize)] = &[
        ("all_clear.rs", 4),
        ("bin/ottospace-canary.rs", 4),
        ("bug.rs", 2),
        ("calendar.rs", 1),
        ("changes.rs", 1),
        ("city.rs", 3),
        ("city/roof.rs", 2),
        ("city_gpu.rs", 22),
        ("curtain.rs", 6),
        ("dialog.rs", 2),
        ("field.rs", 1),
        ("fly.rs", 2),
        ("home.rs", 1),
        ("machines.rs", 1),
        ("main.rs", 6),
        ("seal.rs", 6),
        ("side_rail.rs", 1),
        ("side_rail/panel.rs", 1),
        ("sneak.rs", 1),
        ("surge.rs", 1),
        ("terminal.rs", 1),
        ("text_runs.rs", 1),
        ("toast.rs", 1),
        ("ui/dialog.rs", 3),
        ("ui/mod.rs", 6),
        ("viewer.rs", 2),
        ("zoom.rs", 1),
    ];

    /// How many colours `text` writes by value: `0xRRGGBB`, `0xRRGGBBAA`, `hsla(0.5, ..)`, `black()`.
    fn literals(text: &str) -> usize {
        let hex = |rest: &&str| [6, 8].contains(&rest.bytes().take_while(u8::is_ascii_hexdigit).count());
        let hsla = |rest: &&str| rest.starts_with(|c: char| c.is_ascii_digit());
        let named: usize = ["black()", "white()"].iter().map(|name| text.matches(name).count()).sum();
        text.split("0x").skip(1).filter(hex).count() + text.split("hsla(").skip(1).filter(hsla).count() + named
    }

    #[test]
    fn a_new_colour_is_a_token() {
        assert_eq!(literals("rgb(0x18181b) 0x1f rgba(0x18181bff) hsla(0., 0., 0., 1.) hsla(c, x) black()"), 4);
        let over = crate::scratch::over(OWN_COLOURS, "look.rs", literals);
        assert!(over.is_empty(), "name a new colour in `theme::Token` (docs/ai/ui.md): {over:#?}");
    }
}
