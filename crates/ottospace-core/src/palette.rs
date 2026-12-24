//! Terminal colours as `0xRRGGBB`, matched to the future-dark UI theme.

use crate::theme::{self, Theme};
use crate::theme_vscode::{contrast, in_gamut, oklab};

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

/// Lines, blocks (also the mosaics image viewers draw with) and powerline separators: a drawing, not
/// words. A branch or a lock (`U+E0A0` on) is read as a word is.
pub fn is_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{e0b0}'..='\u{e0d7}' | '\u{1fb00}'..='\u{1fbaf}')
}

/// `fg` in a light terminal: moved in lightness until it reads on `bg` at 4.5:1 (faint text half that),
/// as VS Code does. A program set to dark prints near-white text, and one that fills its own black
/// leaves our dark text on it.
pub fn readable(fg: u32, bg: u32, faint: bool) -> u32 {
    let least = if faint { 2.25 } else { 4.5 };
    if contrast(fg, bg) >= least {
        return fg;
    }
    // Lighter than its ground stays so, where white reads: one of white and black does on any colour.
    let [l, a, b] = oklab(fg);
    let (white, black) = (contrast(0xffffff, bg) >= least, contrast(0, bg) >= least);
    let end = if white && (l >= oklab(bg)[0] || !black) { 1. } else { 0. };
    // Halved, not stepped: a picture in 24-bit colours has thousands of pairs.
    let (mut short, mut reads) = (l, end);
    for _ in 0..8 {
        let mid = (short + reads) / 2.;
        if contrast(in_gamut(mid, a, b), bg) >= least { reads = mid } else { short = mid }
    }
    in_gamut(reads, a, b)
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

/// `hex`, picked for the code city on our own dark ground, as a city on the light `ground` has it: its hue
/// kept, as dark as it was light. The ground's own grey is the ground, and near-greys take its tint.
pub fn by_day(hex: u32, ground: u32) -> u32 {
    let [night, day, colour] = [Theme::DARK.hex(theme::BACKGROUND), ground, hex].map(oklab);
    let up = ((colour[0] - night[0]) / (1. - night[0])).clamp(0., 1.);
    let tint = (1. - (colour[1] - night[1]).hypot(colour[2] - night[2]) / GREY).max(0.) * (1. - up);
    let [a, b] = [1, 2].map(|i| colour[i] + (day[i] - night[i]) * tint);
    in_gamut(day[0] - up * (day[0] - DUSK), a, b)
}

/// How far from the ground's own grey (OKLab) a colour is one of its own, with none of the ground's tint.
const GREY: f32 = 0.03;

/// The lightness (OKLab) white has by day.
const DUSK: f32 = 0.38;

#[cfg(test)]
mod tests {
    use super::{by_day, dim, is_drawing, on_ground, readable};
    use crate::theme::{BACKGROUND, SELECTION, TEXT, Theme};
    use crate::theme_vscode::{contrast, oklab};

    #[test]
    fn a_grey_is_as_far_from_another_ground_as_from_ours() {
        assert_eq!(on_ground(0x111115, 0x09090b), 0x111115, "ours is as it was");
        assert_eq!(on_ground(0x111115, 0x282a36), 0x303240);
        assert_eq!((on_ground(0, 0x09090b), on_ground(0xf0f0f0, 0x282a36)), (0, 0xffffff), "within bounds");
    }

    #[test]
    fn a_city_by_day_is_its_ground_and_as_dark_as_it_was_light() {
        for ground in [0xffffff, 0xfdf6e3, 0xffff80] {
            assert_eq!(by_day(0x09090b, ground), ground, "the ground is the ground");
            let l = |hex| oklab(by_day(hex, ground))[0];
            let steps = [0x09090b, 0x1f2632, 0x50505e, 0x9a9aac, 0xffffff].map(l);
            assert!(steps.is_sorted_by(|a, b| a > b), "{steps:?}");
            let hue = |hex| oklab(hex)[2].atan2(oklab(hex)[1]);
            for lit in [0xff6467, 0x51a2ff, 0x394f74] {
                assert!((hue(by_day(lit, ground)) - hue(lit)).abs() < 0.15, "{lit:06x} keeps its hue");
            }
        }
    }

    #[test]
    fn text_is_read_in_a_light_terminal_on_any_ground() {
        let light = &Theme::LIGHT;
        let [ink, ground, selected] = [TEXT, BACKGROUND, SELECTION].map(|token| light.hex(token));
        assert_eq!(readable(ink, ground, false), ink, "it reads: as it was");
        // Near-white on white, our dark text on a program's black, and every colour on every other.
        let mut all: Vec<u32> = (0..=255).step_by(5).map(|n| light.xterm(n)).collect();
        all.extend([0xf5f5f5, ink, ground, selected, 0x777777, 0]);
        for (fg, bg) in all.iter().flat_map(|fg| all.iter().map(move |bg| (*fg, *bg))) {
            let (plain, faint) = (readable(fg, bg, false), readable(fg, bg, true));
            assert!(contrast(plain, bg) >= 4.5, "{fg:06x} on {bg:06x}: {plain:06x}");
            assert!(contrast(faint, bg) >= 2.25, "{fg:06x} on {bg:06x}, faint: {faint:06x}");
        }
    }

    #[test]
    fn text_moved_stays_on_its_side_of_the_ground() {
        assert!(readable(0xc8c8c8, 0x909090, true) > 0xc8c8c8, "faint, lighter than its ground");
        assert!(readable(0xdfc00c, 0x767676, false) > 0xf0f000, "yellow on grey is no near-black");
        assert!(readable(0x707070, 0x909090, true) < 0x707070);
        // A branch's mark is read; a separator, a half block and a mosaic's are drawn.
        assert_eq!(['\u{e0a0}', 'a', '\u{e0b0}', '▀', '\u{1fb00}'].map(is_drawing), [false, false, true, true, true]);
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
