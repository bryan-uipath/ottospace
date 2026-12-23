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

#[cfg(test)]
mod tests {
    /// The files that write colours by value (`0x18181b`, `black()`), and how often: a theme cannot
    /// change those. Only ever lowered: a new colour is a `theme::Token`.
    const OWN_COLOURS: &[(&str, usize)] = &[
        ("calendar.rs", 1),
        ("changes.rs", 1),
        ("city.rs", 3),
        ("city/roof.rs", 1),
        ("city_gpu.rs", 21),
        ("curtain.rs", 6),
        ("dialog.rs", 2),
        ("field.rs", 1),
        ("home.rs", 1),
        ("machines.rs", 1),
        ("main.rs", 6),
        ("side_rail.rs", 1),
        ("sneak.rs", 1),
        ("terminal.rs", 1),
        ("toast.rs", 1),
        ("ui/dialog.rs", 3),
        ("ui/mod.rs", 6),
        ("viewer.rs", 2),
        ("zoom.rs", 1),
    ];

    /// How many colours `text` writes by value.
    fn literals(text: &str) -> usize {
        let hex = |rest: &str| rest.bytes().take_while(u8::is_ascii_hexdigit).count() == 6;
        let named: usize = ["black()", "white()"].iter().map(|name| text.matches(name).count()).sum();
        text.split("0x").skip(1).filter(|rest| hex(rest)).count() + named
    }

    #[test]
    fn a_new_colour_is_a_token() {
        assert_eq!(literals("rgb(0x18181b) 0x1f 0x18181bff black()"), 2);
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                match path.is_dir() {
                    // The canary and the helpers draw nothing of ottospace's.
                    true if path.ends_with("src/bin") => {}
                    true => files(&path, out),
                    false if path.extension().is_some_and(|e| e == "rs") => out.push(path),
                    false => {}
                }
            }
        }
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        files(&src, &mut paths);
        assert!(paths.len() > 50, "the scan is broken");
        let mut over = Vec::new();
        for path in paths {
            let file = path.strip_prefix(&src).unwrap().to_string_lossy().into_owned();
            let found = literals(&std::fs::read_to_string(&path).unwrap());
            let most = OWN_COLOURS.iter().find(|(of, _)| *of == file).map_or(0, |(_, most)| *most);
            if found > most && file != "look.rs" {
                over.push(format!("(\"{file}\", {found}), was {most}"));
            }
        }
        assert!(over.is_empty(), "name a new colour in `theme::Token` (docs/ai/ui.md): {over:#?}");
    }
}
