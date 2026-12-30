//! The colours views draw with: a token's value in the theme, or a colour that has no token
//! (a terminal cell's, a city roof's). Design: `docs/ai/theming.md`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, Ordering};

use ottospace_core::review::Status;
use ottospace_core::theme::{self, Theme, Token};

/// What `rgb` takes.
pub(crate) trait Ink {
    fn of(self, theme: &Theme) -> u32;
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
    fn of(self, theme: &Theme) -> u32 {
        theme.hex(self)
    }
}

impl Ink for u32 {
    fn of(self, _: &Theme) -> u32 {
        self
    }
}

/// A token's number, for what mixes it or hands it to another crate.
pub(crate) fn hex(token: Token) -> u32 {
    token.of(theme())
}

/// As `gpui::rgb`, of a token too: `rgb(theme::MUTED)`.
pub(crate) fn rgb(ink: impl Ink) -> gpui::Rgba {
    gpui::rgb(ink.of(theme()))
}

/// Black for a shadow or a dim, thinner on a light ground: `veil().opacity(0.5)`.
pub(crate) fn veil() -> gpui::Hsla {
    gpui::black().opacity(if theme().is_light() { 0.35 } else { 1. })
}

/// The edge light a raised panel catches; on a light ground it is a shade.
pub(crate) fn sheen() -> gpui::Hsla {
    if theme().is_light() { gpui::black() } else { gpui::white() }
}

/// A change's colour in a list: the city's (one change, one colour), but in light, where that is
/// made for a dark ground, the theme's. Modified is blue in both: amber is "needs you", and an
/// accent may be the green of added (Vitesse Light's).
pub(crate) fn change(status: Status) -> u32 {
    match status {
        _ if !theme().is_light() => status.colour(),
        Status::Added => hex(theme::ADDED),
        Status::Modified | Status::Renamed => hex(theme::MARK),
        Status::Removed => hex(theme::REMOVED),
    }
}

/// `hex`, picked for the code city on a dark ground, as this theme's city has it: as it is in a dark one,
/// turned in a light one (`palette::by_day`), where the changes layer's are the theme's (`change`).
pub(crate) fn by_day(hex: u32) -> u32 {
    // Kept for the theme in use: a city has 100,000 boxes and few colours.
    thread_local!(static KEPT: RefCell<(usize, HashMap<u32, u32>)> = Default::default());
    KEPT.with_borrow_mut(|(of, kept)| {
        if *of != id() {
            (*of, *kept) = (id(), HashMap::new());
        }
        *kept.entry(hex).or_insert_with(|| {
            let status = [Status::Added, Status::Modified, Status::Removed].into_iter().find(|s| s.colour() == hex);
            match status {
                _ if !theme().is_light() => hex,
                Some(status) => change(status),
                None => ottospace_core::palette::by_day(hex, self::hex(theme::BACKGROUND)),
            }
        })
    })
}

/// The colours of what is made for a dark ground, ours under a light theme: the Curtain, which stays dark,
/// and the code city's boxes, which `by_day` then turns.
pub(crate) mod on_dark {
    use super::{Ink, Theme, Token};

    fn theme() -> &'static Theme {
        Some(super::theme()).filter(|theme| !theme.is_light()).unwrap_or(&Theme::DARK)
    }

    pub(crate) fn hex(token: Token) -> u32 {
        token.of(theme())
    }

    /// As `look::rgb`.
    pub(crate) fn rgb(ink: impl Ink) -> gpui::Rgba {
        gpui::rgb(ink.of(theme()))
    }
}

#[cfg(test)]
mod tests {
    /// The files that write colours by value (`0x18181b`, `black()`), and how often: a theme cannot
    /// change those. Only ever lowered: a new colour is a `theme::Token`.
    const OWN_COLOURS: &[(&str, usize)] = &[
        ("all_clear.rs", 4),
        ("bin/ottospace-canary.rs", 4),
        ("boxes_gpu.rs", 1),
        ("bug.rs", 2),
        ("calendar.rs", 1),
        ("changes.rs", 1),
        ("city.rs", 3),
        ("city_gpu.rs", 21),
        ("curtain.rs", 4),
        ("field.rs", 1),
        ("home.rs", 1),
        ("main.rs", 1),
        ("seal.rs", 6),
        ("side_rail/panel.rs", 1),
        ("surge.rs", 1),
        ("terminal.rs", 1),
        ("text_runs.rs", 1),
        ("ui/dialog.rs", 3),
        ("ui/mod.rs", 1),
        ("viewer.rs", 1),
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
