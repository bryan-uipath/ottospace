//! A VS Code colour theme's file as a `Theme`. Untrusted: anyone can publish one. Only its colours are
//! taken; what ottospace means by a colour (needs you, running, whose task) stays ours, moved in
//! lightness where the theme's ground needs it. Design: `docs/ai/theming.md`, sections 3 and 4.

use std::collections::HashMap;

use serde_json::Value;

use crate::strata::mix;
use crate::theme::{self, Theme, Token};

/// The largest file read, in bytes, its deepest nesting and its most `tokenColors`.
pub const MAX_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 64;
const MAX_RULES: usize = 2000;
/// The most `include`s followed, one after another.
const MAX_INCLUDES: usize = 4;

/// Contrast (WCAG) of words, of the marks that recede, and of code, whose colours are the author's.
const WORDS: f32 = 4.5;
const FAINT: f32 = 2.;
const CODE: f32 = 2.;
/// `TEXT` on the ground: above `WORDS`, so that a selected row has room to be lighter.
/// More where that leaves none beside the sidebar too: Solarized Light's.
const TEXT_ON_GROUND: [f32; 3] = [5.5, 6.25, 7.];
/// A row's fill is seen beside its ground.
const SEEN: f32 = 1.08;
/// A button's outline or a meter's track is seen on the ground and the sidebar: Dracula's hardly is.
const OUTLINE: f32 = 1.2;
/// A line drawn dozens of times stays quiet: Dracula's is bright purple.
const LOUD: f32 = 2.;
/// The least OKLab distance between the accent and a state it must not pass for.
const APART: f32 = 0.08;
/// How much of their distance in our own theme two states or identities keep: less, and one passes for the other.
const KEPT: f32 = 0.5;

/// VS Code's own defaults (MIT), which many themes leave out: black, red, green, yellow, blue, magenta, cyan, white.
const ANSI: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, //
    0x666666, 0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
];
/// The same under its light themes.
const LIGHT_ANSI: [u32; 16] = [
    0x000000, 0xcd3131, 0x107c10, 0x949800, 0x0451a5, 0xbc05bc, 0x0598bc, 0x555555, //
    0x666666, 0xf14c4c, 0x14ce14, 0xb5ba00, 0x3b8eea, 0xd670d6, 0x29b8db, 0xa5a5a5,
];
const ANSI_KEYS: [&str; 8] = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];

/// The states a person tells apart at a glance.
const STATES: [Token; 4] = [theme::NEEDS_YOU, theme::RUNNING, theme::DONE, theme::ERROR];

/// What an extension's `package.json` says a theme is (`uiTheme`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dark,
    Light,
    HighContrast,
}

impl Kind {
    pub fn named(ui_theme: &str) -> Option<Kind> {
        match ui_theme {
            "vs-dark" => Some(Kind::Dark),
            "vs" => Some(Kind::Light),
            "hc-black" | "hc-light" => Some(Kind::HighContrast),
            _ => None,
        }
    }
}

/// A theme an installed extension brings (`contributes.themes` of its `package.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// `publisher.extension/theme`, as the settings name it.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Its file, a path from the extension's folder. Its author's: checked where it is opened.
    pub path: String,
}

/// The longest id or name taken, in characters, and the most themes of one extension.
const MAX_NAME: usize = 120;
const MAX_THEMES: usize = 100;

/// `publisher.extension` and the theme of an installed one's id; none for what is no id.
pub fn parts(id: &str) -> Option<(&str, &str)> {
    let (extension, theme) = id.split_once('/')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let good = extension.contains('.') && extension.chars().all(plain) && !theme.trim().is_empty();
    good.then_some((extension, theme))
}

/// The themes the extension of `manifest` brings. `nls`: its `package.nls.json`, the words its `%names%` stand
/// for. One with a word missing, too long or not one line is left out.
pub fn installed(manifest: &str, nls: Option<&str>) -> Vec<Installed> {
    let json = |text: &str| Some(text).filter(|t| t.len() <= MAX_BYTES).and_then(|t| serde_json::from_str(t).ok());
    let Some::<Value>(manifest) = json(manifest) else { return Vec::new() };
    let nls: Value = nls.and_then(json).unwrap_or_default();
    let line = |text: &str| {
        let text = text.trim();
        (!text.is_empty() && crate::capture::plain(text, MAX_NAME) == text).then(|| text.to_string())
    };
    let words = |text: &str| match text.strip_prefix('%').and_then(|t| t.strip_suffix('%')) {
        // A word is its text, or `{ "message": … }`.
        Some(key) => nls[key].as_str().or(nls[key]["message"].as_str()).and_then(line),
        None => line(text),
    };
    let (Some(publisher), Some(extension)) = (manifest["publisher"].as_str(), manifest["name"].as_str()) else {
        return Vec::new();
    };
    let themes = manifest["contributes"]["themes"].as_array();
    let made = |theme: &Value| {
        let name = words(theme["label"].as_str()?)?;
        let own = theme["id"].as_str().unwrap_or(&name);
        Some(Installed {
            id: line(&format!("{publisher}.{extension}/{own}")).filter(|id| parts(id).is_some())?,
            kind: Kind::named(theme["uiTheme"].as_str()?)?,
            path: theme["path"].as_str()?.into(),
            name,
        })
    };
    themes.into_iter().flatten().take(MAX_THEMES).filter_map(made).collect()
}

/// One file's colours, not yet judged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    /// The file it builds on, as written: a path from its own folder.
    pub include: Option<String>,
    colors: HashMap<String, Rgba>,
    /// Each selector's text colour, in the file's order.
    code: Vec<(String, Rgba)>,
}

/// `0xRRGGBB` and how opaque, 0 to 255.
type Rgba = (u32, u8);

/// The theme of a file and those it includes, one after another. `text` gives the file's own (`None`),
/// then that of each include, a path from the folder of the file before it. `kind`: as `File::theme`.
pub fn read(kind: Option<Kind>, mut text: impl FnMut(Option<&str>) -> Result<String, String>) -> Result<Theme, String> {
    let mut whole = File::parse(&text(None)?)?;
    for _ in 0..MAX_INCLUDES {
        let Some(include) = whole.include.take() else { break };
        let mut next = File::parse(&text(Some(&include))?)?;
        let deeper = next.include.take();
        whole = whole.over(next);
        whole.include = deeper;
    }
    match whole.include {
        Some(_) => Err("over 4 files include one another".into()),
        None => whole.theme(kind),
    }
}

impl File {
    /// Reads `text`: JSON with comments and trailing commas. A wrong value drops its key.
    pub fn parse(text: &str) -> Result<File, String> {
        if text.len() > MAX_BYTES {
            return Err("the theme's file is over 1 MB".into());
        }
        if text.trim_start_matches('\u{feff}').trim_start().starts_with('<') {
            return Err("a .tmTheme file is not read".into());
        }
        let json = plain_json(text)?;
        let json: Value = serde_json::from_str(&json).map_err(|e| format!("not JSON: line {}", e.line()))?;
        let Value::Object(json) = json else { return Err("not a theme: no object".into()) };
        let colors = json.get("colors").and_then(Value::as_object);
        let colors = colors.into_iter().flatten().filter_map(|(key, value)| Some((key.clone(), hex(value)?))).collect();
        let mut code = Vec::new();
        match json.get("tokenColors") {
            Some(Value::String(_)) => return Err("its tokenColors is a .tmTheme file, which is not read".into()),
            Some(Value::Array(rules)) if rules.len() > MAX_RULES => return Err("over 2,000 tokenColors".into()),
            Some(Value::Array(rules)) => rules.iter().for_each(|rule| {
                if let Some(colour) = rule.pointer("/settings/foreground").and_then(hex) {
                    code.extend(selectors(&rule["scope"]).into_iter().map(|selector| (selector, colour)));
                }
            }),
            _ => {}
        }
        let include = json.get("include").and_then(Value::as_str).map(String::from);
        Ok(File { include, colors, code })
    }

    /// This file over `base`, the one it includes: its own colours win.
    pub fn over(self, mut base: File) -> File {
        base.colors.extend(self.colors);
        base.code.extend(self.code);
        base
    }

    /// The theme it makes, on our light one or our dark one by its ground, whatever `kind`, its extension's
    /// word, says.
    pub fn theme(&self, kind: Option<Kind>) -> Result<Theme, String> {
        if kind == Some(Kind::HighContrast) {
            return Err("high-contrast themes are not supported".into());
        }
        let ground = match self.colors.get("editor.background") {
            Some((ground, 255)) => *ground,
            _ => return Err("it has no editor.background".into()),
        };
        // Where black and white read as well.
        let (ours, defaults) =
            if luminance(ground) > 0.18 { (&Theme::LIGHT, LIGHT_ANSI) } else { (&Theme::DARK, ANSI) };
        let mut made = TEXT_ON_GROUND.into_iter().map(|least| self.over_ours(ours, defaults, ground, least));
        made.find_map(|made| made)
            .ok_or_else(|| "its background is too close to mid-grey: our colours are not told apart on it".into())
    }

    /// Those of `keys` there, in order, laid over `ground`.
    fn laid(&self, keys: &[&str], ground: u32) -> impl Iterator<Item = u32> {
        keys.iter().filter_map(|key| self.colors.get(*key)).map(move |colour| over(*colour, ground))
    }

    /// `ours` with this file's colours, `defaults` for the terminal colours it leaves out; its text at `least`.
    fn over_ours(&self, ours: &Theme, defaults: [u32; 16], ground: u32, least: f32) -> Option<Theme> {
        // Away from the text.
        let far = if ours.is_light() { 0xffffff } else { 0 };
        let text = self.laid(&["foreground", "editor.foreground"], ground).next().unwrap_or(ours.hex(theme::TEXT));
        let text = readable(text, &[ground], least)?;
        let read = |fill: u32| contrast(text, fill) >= WORDS;
        // A ground: words are read on it, and our colours, moved to be read there, still tell what they tell.
        // On a mid-grey ground the states alone: a red task's colour nears an error's there.
        let all: Vec<Token> = STATES.into_iter().chain(theme::IDENTITY).collect();
        let told = [&all[..], &STATES].into_iter().find(|tokens| told_apart(ours, tokens, ground))?;
        let holds = |fill: &u32| read(*fill) && told_apart(ours, told, *fill);
        // A fill of our own: `share` of the text over the ground, or less, or away from it.
        let fills = |share: f32| {
            let nearer = (0..20).map(move |n| mix(ground, text, share * (1. - n as f32 / 20.)));
            nearer.chain((1..20).map(move |n| mix(ground, far, n as f32 / 20.)))
        };
        let raised = self.laid(&["sideBar.background", "editorWidget.background"], ground);
        let raised = raised.chain(fills(0.05)).find(holds)?;
        let seen = |fill: &u32| contrast(*fill, ground) >= SEEN;
        let rows = ["list.inactiveSelectionBackground", "list.hoverBackground", "list.activeSelectionBackground"];
        // A larger share too: at 12 % it may be the sidebar's very colour.
        let ours_on = fills(0.12).chain([0.16, 0.2, 0.24].map(|share| mix(ground, text, share)));
        let selected = self.laid(&rows, ground).chain(ours_on);
        let selected = selected.filter(|fill| seen(fill) && contrast(*fill, raised) >= SEEN).find(holds)?;
        let grounds = [ground, raised, mix(raised, ground, 0.5), selected];
        let words = |colour: u32| readable(colour, &grounds, WORDS);

        let quiet = |line: &u32| contrast(*line, ground) < LOUD;
        // Also a hovered button's fill, under words.
        let under_words = |line: &u32| quiet(line) && read(*line);
        let outlines = |line: &u32| [ground, raised].iter().all(|on| contrast(*line, *on) >= OUTLINE);
        let border = ["sideBar.border", "panel.border", "editorGroup.border"];
        let strong = ["input.border", "dropdown.border", "editorWidget.border"];
        let muted = ["descriptionForeground", "sideBar.foreground", "tab.inactiveForeground"];
        let selection = ["terminal.selectionBackground", "editor.selectionBackground"];
        let accent = ["textLink.foreground", "focusBorder", "button.background"];

        let mut made = ours.clone();
        // Ours, on its grounds: words are read, what recedes is seen.
        for token in theme::ALL {
            let least = match token {
                Token::Captured | Token::OnHold | Token::Sleeping => FAINT,
                _ => WORDS,
            };
            made.set(token, readable(ours.hex(token), &grounds, least)?);
        }
        let state = |c: u32| [theme::NEEDS_YOU, theme::ERROR].iter().any(|s| distance(c, made.hex(*s)) < APART);
        let mut accents = self.laid(&accent, ground).filter_map(words);
        let primary = accents.find(|c| !state(*c)).unwrap_or(made.hex(theme::PRIMARY));
        let selection = self.laid(&selection, ground).chain(fills(0.25)).find(|fill| seen(fill) && read(*fill))?;
        let lines = [0.25, 0.3, 0.2, 0.35, 0.15, 0.4].map(|share| mix(ground, text, share));
        let strong = self.laid(&strong, ground).chain(lines).filter(under_words).find(outlines);
        // Where none is seen on both, ours all the same.
        let strong = strong.or_else(|| fills(0.25).find(under_words))?;
        let its = [
            (theme::BACKGROUND, ground),
            (theme::RAISED, raised),
            (theme::WELL, grounds[2]),
            (theme::SELECTED, selected),
            (theme::SELECTION, selection),
            (theme::BORDER, self.laid(&border, ground).find(quiet).unwrap_or_else(|| mix(ground, text, 0.12))),
            (theme::BORDER_STRONG, strong),
            (theme::SCROLL_THUMB_HOVER, mix(ground, text, 0.35)),
            (theme::SCROLL_THUMB_HELD, mix(ground, text, 0.5)),
            (theme::TEXT, text),
            (Token::TextSoft, words(mix(ground, text, 0.85))?),
            (theme::MUTED, words(self.laid(&muted, ground).next().unwrap_or(mix(ground, text, 0.65)))?),
            (Token::Subtle, readable(mix(ground, text, 0.35), &grounds, FAINT)?),
            (theme::PRIMARY, primary),
            // Each filled button's colour is read on the ground, so the ground is read on it.
            (theme::ON_ACCENT, ground),
        ];
        its.into_iter().for_each(|(token, colour)| made.set(token, colour));
        for (token, scope) in SCOPES {
            let colour = self.scoped(scope).map_or(Some(text), |c| readable(over(c, ground), &[ground], CODE))?;
            made.set(token, colour);
        }
        for (n, colour) in made.ansi.iter_mut().enumerate() {
            let key = format!("terminal.ansi{}{}", if n < 8 { "" } else { "Bright" }, ANSI_KEYS[n % 8]);
            *colour = self.laid(&[&key], ground).next().unwrap_or(defaults[n]);
        }
        Some(made)
    }

    /// The colour of a TextMate scope: the longest selector it starts with, of equals the last.
    fn scoped(&self, scope: &str) -> Option<Rgba> {
        let fits = |selector: &str| scope.strip_prefix(selector).is_some_and(|r| r.is_empty() || r.starts_with('.'));
        self.code.iter().filter(|(selector, _)| fits(selector)).max_by_key(|(selector, _)| selector.len()).map(|r| r.1)
    }
}

/// The scope each of our code colours asks for. A diff's stay ours: Dark Modern's added is its number's.
const SCOPES: [(Token, &str); 8] = [
    (Token::SyntaxKeyword, "keyword"),
    (Token::SyntaxType, "entity.name.type"),
    (Token::SyntaxString, "string.quoted"),
    (Token::SyntaxNumber, "constant.numeric"),
    (Token::SyntaxComment, "comment"),
    (Token::SyntaxKey, "support.type.property-name"),
    (Token::SyntaxFunction, "entity.name.function"),
    (Token::SyntaxPunctuation, "punctuation"),
];

/// A rule's selectors: `"a, b"` or `["a", "b"]`. One about what it is inside (`source.json string`) or
/// not (`a - b`) is left out.
fn selectors(scope: &Value) -> Vec<String> {
    let lists: Vec<&str> = match scope {
        Value::String(list) => vec![list],
        Value::Array(lists) => lists.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    let all = lists.into_iter().flat_map(|list| list.split(',')).map(str::trim);
    all.filter(|s| !s.is_empty() && !s.contains(' ')).map(String::from).collect()
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`; nothing else is a colour.
fn hex(value: &Value) -> Option<Rgba> {
    let digits = value.as_str()?.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let long: String = match digits.len() {
        3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => digits.into(),
        _ => return None,
    };
    let alpha = if long.len() == 8 { u8::from_str_radix(&long[6..], 16).ok()? } else { 255 };
    Some((u32::from_str_radix(&long[..6], 16).ok()?, alpha))
}

fn over((colour, alpha): Rgba, ground: u32) -> u32 {
    mix(ground, colour, f32::from(alpha) / 255.)
}

/// JSON with comments and trailing commas as JSON, its lines kept. Refused: nested too deep, a comment with no end.
fn plain_json(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    // Where the last comma is in `out`, while only blanks and comments follow it.
    let (mut comma, mut depth) = (None, 0usize);
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                comma = None;
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
                continue;
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                out.push(' ');
                let (mut last, mut ended) = (' ', false);
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push(c);
                    }
                    ended = (last, c) == ('*', '/');
                    if ended {
                        break;
                    }
                    last = c;
                }
                if !ended {
                    return Err("not JSON: a comment has no end".into());
                }
                continue;
            }
            '{' | '[' => depth += 1,
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                if let Some(at) = comma {
                    out.replace_range(at..at + 1, " ");
                }
            }
            _ => {}
        }
        if depth > MAX_DEPTH {
            return Err("nested over 64 deep".into());
        }
        if c == ',' {
            comma = Some(out.len());
        } else if !c.is_whitespace() {
            comma = None;
        }
        out.push(c);
    }
    Ok(out)
}

/// Whether `theme`'s colours for `tokens`, moved to be read on `ground`, still differ.
fn told_apart(theme: &Theme, tokens: &[Token], ground: u32) -> bool {
    let ours: Vec<u32> = tokens.iter().map(|token| theme.hex(*token)).collect();
    let Some(moved) = ours.iter().map(|c| readable(*c, &[ground], WORDS)).collect::<Option<Vec<u32>>>() else {
        return false;
    };
    let kept = |a: usize, b: usize| distance(moved[a], moved[b]) >= KEPT * distance(ours[a], ours[b]);
    (0..ours.len()).all(|a| (a + 1..ours.len()).all(|b| kept(a, b)))
}

/// `colour` where it reads at `least`:1 on every one of `grounds`: itself, else the nearest lightness
/// that does, its hue kept. None: no lightness does.
fn readable(colour: u32, grounds: &[u32], least: f32) -> Option<u32> {
    let reads = |c: &u32| grounds.iter().all(|ground| contrast(*c, *ground) >= least);
    if reads(&colour) {
        return Some(colour);
    }
    let [l, a, b] = oklab(colour);
    let steps = (1..=100).flat_map(|n| [l + n as f32 / 100., l - n as f32 / 100.]);
    steps.filter(|l| (0. ..=1.).contains(l)).map(|l| in_gamut(l, a, b)).chain([0xffffff, 0]).find(reads)
}

/// The colour of that lightness and hue, as strong as sRGB has it.
pub(crate) fn in_gamut(l: f32, a: f32, b: f32) -> u32 {
    let strengths = (0..20).map(|n| 1. - n as f32 / 20.);
    let linear = |s: f32| from_oklab([l, a * s, b * s]);
    let fits = |rgb: &[f32; 3]| rgb.iter().all(|c| (-0.001..=1.001).contains(c));
    let rgb = strengths.map(linear).find(fits).unwrap_or_else(|| linear(0.));
    rgb.iter().fold(0, |hex, c| {
        let c = c.clamp(0., 1.);
        let c = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 };
        hex << 8 | (c * 255.).round() as u32
    })
}

fn linear(hex: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| {
        let c = (hex >> shift & 0xff) as f32 / 255.;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

/// WCAG's relative luminance, 0 to 1.
fn luminance(hex: u32) -> f32 {
    let [r, g, b] = linear(hex);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG's contrast of two colours, 1 to 21.
pub(crate) fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn distance(a: u32, b: u32) -> f32 {
    let (a, b) = (oklab(a), oklab(b));
    (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f32>().sqrt()
}

/// Björn Ottosson's OKLab: lightness 0 to 1, and two axes of hue and strength.
pub(crate) fn oklab(hex: u32) -> [f32; 3] {
    let [r, g, b] = linear(hex);
    let l = (0.41222147 * r + 0.53633254 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

/// As linear light, out of 0 to 1 where sRGB has no such colour.
fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let z = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    [
        4.0767417 * x - 3.3077116 * y + 0.23096994 * z,
        -1.268438 * x + 2.6097574 * y - 0.34131938 * z,
        -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z,
    ]
}

#[cfg(test)]
mod tests;
