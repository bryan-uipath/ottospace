//! The colours views draw with: a token's value in the theme, or a colour that has no token
//! (a terminal cell's, a city roof's). Design: `docs/ai/theming.md`.

use ottospace_core::theme::{Theme, Token};

/// What `rgb` takes.
pub(crate) trait Ink {
    fn hex(self) -> u32;
}

impl Ink for Token {
    fn hex(self) -> u32 {
        Theme::DARK.hex(self)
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
