//! Terminal colours as `0xRRGGBB`, matched to the future-dark UI theme.

use crate::theme::{self, Theme};

impl Theme {
    /// xterm 256-colour index → colour. 0-15 the theme's, 16-231 a 6×6×6 cube, 232-255 a grey ramp.
    pub fn xterm(&self, index: u8) -> u32 {
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let i = index as u32 - 16;
                let level = |n: u32| if n == 0 { 0 } else { 55 + 40 * n };
                level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
            }
            232..=255 => {
                let grey = 8 + 10 * (index as u32 - 232);
                grey << 16 | grey << 8 | grey
            }
        }
    }

    /// The colour a program's query names (OSC 4 an index 0-255, OSC 10, 11 and 12 the text, the
    /// background and the cursor: 256, 257, 258), as `0xRRGGBB`. Others (dim names) are the text's.
    pub fn queried(&self, index: usize) -> u32 {
        match u8::try_from(index) {
            Ok(index) => self.xterm(index),
            Err(_) if index == 257 => self.hex(theme::BACKGROUND),
            Err(_) => self.hex(theme::TEXT),
        }
    }
}

/// Faint text (SGR 2): its colour two thirds of the way from `bg` to `fg`, e.g. white on black
/// `0xaaaaaa`. Toward the cell's own background, so dim text on a coloured one stays readable.
pub fn dim(fg: u32, bg: u32) -> u32 {
    let mix = |shift: u32| ((fg >> shift & 0xff) * 2 + (bg >> shift & 0xff)) / 3 << shift;
    mix(16) | mix(8) | mix(0)
}

/// `hex`, a grey picked against our own ground, as far from `ground`: `0x111115` is 8 over ours, so it
/// is 8 over any other.
pub fn on_ground(hex: u32, ground: u32) -> u32 {
    let ours = Theme::DARK.hex(theme::BACKGROUND);
    [16, 8, 0].into_iter().fold(0, |out, at| {
        let part = |hex: u32| (hex >> at & 0xff) as i32;
        out | ((part(hex) + part(ground) - part(ours)).clamp(0, 255) as u32) << at
    })
}

#[cfg(test)]
mod tests {
    use super::{dim, on_ground};
    use crate::theme::{BACKGROUND, TEXT, Theme};

    #[test]
    fn a_grey_is_as_far_from_another_ground_as_from_ours() {
        assert_eq!(on_ground(0x111115, 0x09090b), 0x111115, "ours is as it was");
        assert_eq!(on_ground(0x111115, 0x282a36), 0x303240);
        assert_eq!((on_ground(0, 0x09090b), on_ground(0xf0f0f0, 0x282a36)), (0, 0xffffff), "within bounds");
    }

    #[test]
    fn a_query_is_answered_with_the_colours_drawn() {
        let mut theme = Theme::DARK;
        theme.ansi = [0x123456; 16];
        assert_eq!((theme.queried(1), theme.queried(196)), (0x123456, 0xff0000));
        let [text, ground] = [TEXT, BACKGROUND].map(|token| theme.hex(token));
        assert_eq!((theme.queried(256), theme.queried(257), theme.queried(258)), (text, ground, text));
    }

    #[test]
    fn dim_text_is_two_thirds_of_the_way_to_its_background() {
        assert_eq!(dim(0xffffff, 0x000000), 0xaaaaaa);
        assert_eq!(dim(0x00ff00, 0x0000ff), 0x00aa55);
        assert_eq!(dim(0x123456, 0x123456), 0x123456);
    }

    #[test]
    fn cube_and_grey_ramp_match_xterm() {
        assert_eq!(Theme::DARK.xterm(16), 0x000000);
        assert_eq!(Theme::DARK.xterm(196), 0xff0000); // pure red corner
        assert_eq!(Theme::DARK.xterm(110), 0x87afd7);
        assert_eq!(Theme::DARK.xterm(231), 0xffffff);
        assert_eq!(Theme::DARK.xterm(232), 0x080808);
        assert_eq!(Theme::DARK.xterm(255), 0xeeeeee);
    }
}
