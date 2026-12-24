use super::*;
use crate::fuzz::Rng;

fn read(text: &str) -> Theme {
    File::parse(text).unwrap().theme(None).unwrap()
}

/// Every word on what it is drawn on, what recedes seen, the states apart.
fn holds(made: &Theme) {
    let hex = |token| made.hex(token);
    let grounds = [theme::BACKGROUND, theme::RAISED, theme::WELL, theme::SELECTED];
    let fills =
        [theme::SELECTION, theme::BORDER, theme::BORDER_STRONG, theme::SCROLL_THUMB_HOVER, theme::SCROLL_THUMB_HELD];
    let code = SCOPES.map(|(token, _)| token);
    for token in theme::ALL.into_iter().filter(|t| !grounds.contains(t) && !fills.contains(t) && *t != theme::ON_ACCENT)
    {
        let faint = [Token::Captured, Token::OnHold, Token::Sleeping, Token::Subtle];
        let least = if faint.contains(&token) { FAINT } else { WORDS };
        for ground in if code.contains(&token) { &grounds[..1] } else { &grounds[..] } {
            let least = if code.contains(&token) { CODE } else { least };
            let got = contrast(hex(token), hex(*ground));
            assert!(got >= least, "{token:?} on {ground:?}: {got}");
        }
    }
    assert!(contrast(hex(theme::TEXT), hex(theme::SELECTION)) >= WORDS);
    assert!(contrast(hex(theme::ON_ACCENT), hex(theme::PRIMARY)) >= WORDS);
    assert!(contrast(hex(theme::TEXT), hex(theme::BORDER_STRONG)) >= WORDS);
    for ground in [theme::BACKGROUND, theme::RAISED] {
        assert!(contrast(hex(theme::SELECTED), hex(ground)) >= SEEN, "a selected row on {ground:?}");
    }
    let mut ours: Vec<Token> = STATES.into_iter().chain(theme::IDENTITY).collect();
    let own = if made.is_light() { Theme::LIGHT } else { Theme::DARK };
    if !told_apart(&own, &ours, hex(theme::BACKGROUND)) {
        ours.truncate(STATES.len());
    }
    for (n, a) in ours.iter().enumerate() {
        for b in &ours[n + 1..] {
            let was = distance(own.hex(*a), own.hex(*b));
            // A step of lightness less: the grounds are judged one by one.
            assert!(distance(hex(*a), hex(*b)) >= KEPT * was - 0.01, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_themes_colours_take_their_places() {
    let made = read(
        r##"{
        // A made-up theme.
        "colors": {
            "editor.background": "#202030", "foreground": "#eee", "sideBar.background": "#181828",
            "list.hoverBackground": "#ffffff14", "sideBar.border": "#303040", "input.border": "#44445a",
            "descriptionForeground": "#b0b0c8", "textLink.foreground": "#60b0ff",
            "terminal.ansiRed": "#ff5060", /* the rest are VS Code's */
        },
        "tokenColors": [
            { "settings": { "foreground": "#010203" } },
            { "scope": "keyword, storage", "settings": { "foreground": "#ff80c0" } },
            { "scope": ["string", "source.json string.quoted"], "settings": { "foreground": "#f0f080" } },
            { "scope": "entity.name", "settings": { "foreground": "#80ff80" } },
            { "scope": "entity.name.type", "settings": { "foreground": "#80e0ff" } },
            { "scope": "comment", "settings": { "fontStyle": "italic" } },
        ],
    }"##,
    );
    holds(&made);
    let hex = |token| made.hex(token);
    assert_eq!([theme::BACKGROUND, theme::RAISED, theme::TEXT].map(hex), [0x202030, 0x181828, 0xeeeeee]);
    assert_eq!([theme::BORDER, theme::BORDER_STRONG, theme::MUTED].map(hex), [0x303040, 0x44445a, 0xb0b0c8]);
    assert_eq!(hex(theme::SELECTED), over((0xffffff, 0x14), 0x202030), "laid over the ground");
    assert_eq!((hex(theme::PRIMARY), hex(theme::ON_ACCENT)), (0x60b0ff, 0x202030));
    let code = [Token::SyntaxKeyword, Token::SyntaxString, Token::SyntaxFunction, Token::SyntaxType].map(hex);
    assert_eq!(code, [0xff80c0, 0xf0f080, 0x80ff80, 0x80e0ff], "the longest selector");
    assert_eq!(hex(Token::SyntaxComment), 0xeeeeee, "none said: the text's");
    assert_eq!((made.ansi[1], made.ansi[2]), (0xff5060, ANSI[2]));
}

/// It cannot say what a state, an error or a task's identity looks like, nor hide words.
#[test]
fn what_ottospace_means_stays_ours() {
    let made = read(
        r##"{ "colors": { "editor.background": "#101014", "foreground": "#111115", "errorForeground": "#00ff00",
            "descriptionForeground": "#101014", "textLink.foreground": "#ffb900", "focusBorder": "#ff8484",
            "sideBar.background": "#ffffff", "panel.border": "#bd93f9" },
            "tokenColors": [{ "scope": "comment", "settings": { "foreground": "#101014" } }] }"##,
    );
    holds(&made);
    for token in STATES.into_iter().chain(theme::IDENTITY) {
        assert_eq!(made.hex(token), Theme::DARK.hex(token), "{token:?}");
    }
    assert_eq!(made.hex(theme::PRIMARY), Theme::DARK.hex(theme::PRIMARY), "an accent that reads as a state");
    assert!(contrast(made.hex(theme::BORDER), 0x101014) < LOUD, "a loud line");
}

/// One light fill neither refuses a dark theme nor washes our colours out: that fill is ours instead.
#[test]
fn a_fill_our_colours_do_not_hold_on_is_left() {
    for (key, fill, token) in [
        ("list.hoverBackground", "#686868", theme::SELECTED),
        ("list.activeSelectionBackground", "#0078d4", theme::SELECTED),
        ("sideBar.background", "#707070", theme::RAISED),
    ] {
        let text = format!(
            r##"{{ "colors": {{ "editor.background": "#1e1e1e", "foreground": "#fff", "{key}": "{fill}" }} }}"##
        );
        let made = read(&text);
        holds(&made);
        assert!(contrast(made.hex(token), 0x1e1e1e) < 2., "{key}");
    }
    // Zenburn's grey.
    holds(&read(r##"{ "colors": { "editor.background": "#3f3f3f", "foreground": "#dcdccc" } }"##));
    // The sidebar is just what a selected row would be.
    holds(&read(
        r##"{ "colors": { "editor.background": "#1f1f1f", "foreground": "#ccc", "sideBar.background": "#343434" } }"##,
    ));
}

#[test]
fn an_included_file_is_under_the_one_that_includes_it() {
    let base = File::parse(
        r##"{ "colors": { "editor.background": "#101010", "foreground": "#dddddd" },
            "tokenColors": [{ "scope": "keyword", "settings": { "foreground": "#aaaaff" } }] }"##,
    );
    let top = File::parse(
        r##"{ "include": "./base.json", "colors": { "editor.background": "#1f1f1f" },
            "tokenColors": [{ "scope": "keyword", "settings": { "foreground": "#ffaaaa" } }] }"##,
    );
    let top = top.unwrap();
    assert_eq!(top.include.as_deref(), Some("./base.json"));
    let made = top.over(base.unwrap()).theme(Some(Kind::Dark)).unwrap();
    let hex = [theme::BACKGROUND, theme::TEXT, Token::SyntaxKeyword].map(|t| made.hex(t));
    assert_eq!(hex, [0x1f1f1f, 0xdddddd, 0xffaaaa]);
}

#[test]
fn a_file_is_read_with_what_it_includes_four_deep() {
    let mut asked = vec![];
    let made = super::read(None, |include| {
        asked.push(include.map(String::from));
        Ok(match include {
            None => r##"{"include": "./a.json", "colors": {"foreground": "#eeeeee"}}"##,
            Some("./a.json") => r##"{"include": "b.json", "colors": {"foreground": "#aaaaaa"}}"##,
            _ => r##"{"colors": {"editor.background": "#101820", "foreground": "#bbbbbb"}}"##,
        }
        .into())
    });
    let made = made.unwrap();
    assert_eq!((made.hex(theme::BACKGROUND), made.hex(theme::TEXT)), (0x101820, 0xeeeeee));
    assert_eq!(asked, [None, Some("./a.json".into()), Some("b.json".into())]);
    let mut reads = 0;
    let itself = super::read(None, |_| {
        reads += 1;
        Ok(r#"{"include": "a.json"}"#.into())
    });
    assert_eq!((itself.unwrap_err().as_str(), reads), ("over 4 files include one another", 1 + MAX_INCLUDES));
}

#[test]
fn what_is_not_read_says_why() {
    let why = |text: &str, kind| File::parse(text).and_then(|file| file.theme(kind)).unwrap_err();
    let dark = r##"{ "colors": { "editor.background": "#101010" } }"##;
    assert_eq!(why("[]", None), "not a theme: no object");
    assert_eq!(why("{\n\"colors\": {]}", None), "not JSON: line 2");
    assert_eq!(why("{}", None), "it has no editor.background");
    assert_eq!(why(r##"{ "colors": { "editor.background": "#10101080" } }"##, None), "it has no editor.background");
    assert_eq!(why("<?xml version=\"1.0\"?><plist/>", None), "a .tmTheme file is not read");
    assert_eq!(why("{} /* no end", None), "not JSON: a comment has no end");
    assert_eq!(why(dark, Kind::named("hc-black")), "high-contrast themes are not supported");
    assert_eq!(
        why(r#"{ "tokenColors": "./a.tmTheme" }"#, None),
        "its tokenColors is a .tmTheme file, which is not read"
    );
    assert_eq!(why(&format!("{}{}", "[".repeat(65), "]".repeat(65)), None), "nested over 64 deep");
    assert_eq!(why(&" ".repeat(MAX_BYTES + 1), None), "the theme's file is over 1 MB");
    let rules = vec!["{}"; MAX_RULES + 1].join(",");
    assert_eq!(why(&format!(r#"{{ "tokenColors": [{rules}] }}"#), None), "over 2,000 tokenColors");
    let grey = r##"{ "colors": { "editor.background": "#707070" } }"##;
    let mid = "its background is too close to mid-grey: our colours are not told apart on it";
    assert_eq!(why(grey, Some(Kind::Dark)), mid);
}

/// Light by its ground, whatever its extension says, on our light theme and VS Code's light terminal colours.
#[test]
fn a_light_theme_is_made_on_ours() {
    let text = r##"{ "colors": { "editor.background": "#fdf6e3", "terminal.ansiRed": "#dc322f" } }"##;
    let [made, said_dark] = [None, Some(Kind::Dark)].map(|kind| File::parse(text).unwrap().theme(kind).unwrap());
    assert_eq!(made, said_dark);
    assert!(made.is_light());
    holds(&made);
    assert_eq!(made.hex(theme::BACKGROUND), 0xfdf6e3);
    assert_eq!((made.ansi[1], made.ansi[2]), (0xdc322f, 0x107c10));
    let hue = |c: u32| oklab(c)[2].atan2(oklab(c)[1]);
    let amber = [made.hex(theme::NEEDS_YOU), Theme::LIGHT.hex(theme::NEEDS_YOU)].map(hue);
    assert!((amber[0] - amber[1]).abs() < 0.1, "amber stays needs you");
    let dark = read(r##"{ "colors": { "editor.background": "#101010" } }"##);
    assert!(!dark.is_light());
}

#[test]
fn comments_and_trailing_commas_are_json_no_more() {
    let plain = |text: &str| plain_json(text).unwrap();
    assert_eq!(plain("{\"a\": [1, 2, ], } // end"), "{\"a\": [1, 2  ]  } ");
    assert!(serde_json::from_str::<serde_json::Value>(&plain("[tr/**/ue]")).is_err(), "a comment parts words");
    assert_eq!(plain("[1, /* , */ // x\n]"), "[1    \n]");
    assert_eq!(plain(r#"{"u": "https://a/*b*/, \"]"}"#), r#"{"u": "https://a/*b*/, \"]"}"#, "text is left alone");
    assert_eq!(plain("\u{feff}[/* a\nb */1]"), "[ \n1]", "its lines are kept");
}

/// Any colours at all: every word is read on what it is drawn on and the states are told apart, or it is refused.
#[test]
fn any_theme_holds_or_is_refused() {
    let keys = [
        "foreground",
        "editor.foreground",
        "sideBar.background",
        "editorWidget.background",
        "sideBar.border",
        "list.inactiveSelectionBackground",
        "list.hoverBackground",
        "list.activeSelectionBackground",
        "input.border",
        "terminal.selectionBackground",
        "editor.selectionBackground",
        "descriptionForeground",
        "sideBar.foreground",
        "textLink.foreground",
        "focusBorder",
        "button.background",
    ];
    let mut rng = Rng::new(5);
    let mut made = [0; 2];
    for n in 0..800 {
        // Grounds of all lightnesses a dark theme may have, or a light one, and some they may not.
        let light = n % 2;
        let ground = [0; 3].map(|_| light * 0xa0 + rng.below(0x60)).iter().fold(0, |hex, c| hex << 8 | c);
        let mut colors = serde_json::json!({ "editor.background": format!("#{ground:06x}") });
        for key in keys {
            if rng.below(3) > 0 {
                let alpha = if rng.below(3) == 0 { format!("{:02x}", rng.below(256)) } else { String::new() };
                colors[key] = format!("#{:06x}{alpha}", rng.below(1 << 24)).into();
            }
        }
        let scopes = SCOPES.map(|(_, scope)| {
            serde_json::json!({ "scope": scope, "settings": { "foreground": format!("#{:06x}", rng.below(1 << 24)) } })
        });
        let text = serde_json::json!({ "colors": colors, "tokenColors": scopes }).to_string();
        if let Ok(theme) = File::parse(&text).unwrap().theme(Some(Kind::Dark)) {
            holds(&theme);
            made[light] += 1;
        }
    }
    assert!(made.iter().all(|made| *made > 200), "dark and light, of 400 each: {made:?}");
}

#[test]
fn an_extensions_themes_are_those_its_manifest_names() {
    let manifest = r#"{"publisher": "vscode", "name": "theme-defaults", "contributes": {"themes": [
        {"id": "Dark+", "label": "%darkPlus%", "uiTheme": "vs-dark", "path": "./themes/dark_plus.json"},
        {"label": "Snow", "uiTheme": "vs", "path": "snow.json"},
        {"label": "%gone%", "uiTheme": "vs-dark", "path": "a.json"},
        {"label": "two\nlines", "uiTheme": "vs-dark", "path": "a.json"},
        {"label": "No file", "uiTheme": "vs-dark"},
        {"label": "Turned \u202e round", "uiTheme": "vs-dark", "path": "a.json"},
        {"id": " ", "label": "No id", "uiTheme": "vs-dark", "path": "a.json"},
        {"label": "Odd", "uiTheme": "odd", "path": "a.json"}, 7]}}"#;
    let made = |themes: Vec<Installed>| themes.into_iter().map(|t| (t.id, t.name, t.kind, t.path)).collect::<Vec<_>>();
    let one = |id: &str, name: &str, kind, path: &str| (id.to_string(), name.to_string(), kind, path.to_string());
    let snow = one("vscode.theme-defaults/Snow", "Snow", Kind::Light, "snow.json");
    let plus = one("vscode.theme-defaults/Dark+", "Dark (Plus)", Kind::Dark, "./themes/dark_plus.json");
    let nls = r#"{"darkPlus": {"message": "Dark (Plus)"}}"#;
    assert_eq!(made(installed(manifest, Some(nls))), [plus, snow.clone()]);
    assert_eq!(made(installed(manifest, None)), [snow]);
    let slashed = manifest.replace(r#""publisher": "vscode""#, r#""publisher": "a/b""#);
    for none in
        ["", "[]", &slashed, r#"{"name": "a", "contributes": {"themes": []}}"#, r#"{"publisher": "a", "name": "b"}"#]
    {
        assert!(installed(none, None).is_empty(), "{none}");
    }
}

#[test]
fn our_light_theme_is_read_on_its_grounds_and_its_colours_are_told_apart() {
    use crate::theme::{
        BACKGROUND, BORDER_STRONG, DONE, ERROR, MUTED, NEEDS_YOU, ON_ACCENT, RAISED, SELECTED, TEXT, WELL,
    };
    let hex = |token| Theme::LIGHT.hex(token);
    for token in theme::ALL {
        let least = match token {
            Token::Selection | Token::OnAccent => continue,
            // Grounds and lines; the city's skyline, dark until slice 10.
            _ if token as usize <= Token::ScrollThumbHeld as usize => continue,
            _ if token as usize >= Token::SkylineGrew as usize => continue,
            Token::Subtle | Token::Sleeping | Token::Captured | Token::OnHold => FAINT,
            _ => WORDS,
        };
        for ground in [BACKGROUND, RAISED, WELL, SELECTED] {
            let got = contrast(hex(token), hex(ground));
            assert!(got >= least, "{token:?} on {ground:?}: {got}");
        }
    }
    // A button's or a pill's words are the ground: read on each fill that is read on it.
    assert_eq!(hex(ON_ACCENT), hex(BACKGROUND));
    // A hovered button's fill, and a chosen picker's.
    for word in [TEXT, Token::TextSoft, MUTED, theme::COMPOSE] {
        assert!(contrast(hex(word), hex(BORDER_STRONG)) >= WORDS, "{word:?} on a button");
    }
    for ground in [BACKGROUND, RAISED] {
        assert!(contrast(hex(BORDER_STRONG), hex(ground)) >= OUTLINE && contrast(hex(SELECTED), hex(ground)) >= SEEN);
    }
    assert!(contrast(hex(TEXT), hex(Token::Selection)) >= WORDS);
    for (at, ansi) in Theme::LIGHT.ansi.into_iter().enumerate() {
        assert!(contrast(ansi, hex(BACKGROUND)) >= WORDS, "terminal colour {at}");
    }

    let apart = |a: Token, b: Token, least: f32| {
        let got = distance(hex(a), hex(b));
        assert!(got >= least, "{a:?} and {b:?}: {got}");
    };
    // A session with no task is `MUTED` beside those with one.
    let told: Vec<Token> = STATES.into_iter().chain(theme::IDENTITY).chain([MUTED]).collect();
    for (at, a) in told.iter().enumerate() {
        told[..at].iter().for_each(|b| apart(*a, *b, 0.095));
    }
    // Drawn side by side, by one more sign: an armed routine and a done run, an app's keys and an agent that may
    // act there, away and a block, a dial idle, ended and asleep.
    for (a, b) in [
        (theme::ARMED, DONE),
        (theme::APP, NEEDS_YOU),
        (theme::APP, ERROR),
        (theme::MEETING_AWAY, MUTED),
        (Token::Captured, Token::OnHold),
        (Token::Sleeping, Token::OnHold),
    ] {
        apart(a, b, 0.07);
    }
}
/// Solarized Light's: at the least contrast its text leaves no row's fill that is seen beside its sidebar.
#[test]
fn a_pale_text_is_made_stronger_where_a_row_needs_it() {
    let text = r##"{"colors": {"editor.background": "#fdf6e3", "editor.foreground": "#657b83",
        "sideBar.background": "#eee8d5"}}"##;
    let theme = File::parse(text).unwrap().theme(None).unwrap();
    assert_eq!((theme.hex(theme::BACKGROUND), theme.hex(theme::RAISED)), (0xfdf6e3, 0xeee8d5));
    holds(&theme);
}
