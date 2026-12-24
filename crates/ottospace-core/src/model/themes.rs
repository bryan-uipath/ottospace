//! Which theme is in use (`themes` flag, the `theme` setting): one of ours or a bundled one at once, a
//! file once the shell has read it and what it includes. One that cannot be used keeps the theme in
//! use and is said as a problem of `settings.json`. Design: `docs/ai/theming.md`.

use super::{Effect, Model};
use crate::features::Feature;
use crate::theme::Theme;
use crate::theme_vscode::{File, MAX_INCLUDES};

/// Its own name for the theme it ships with.
const OURS: &str = "ottospace";

/// The themes that come with ottospace, from VS Code's (`assets/themes/LICENSES.md`).
const BUNDLED: [(&str, &str); 2] = [
    ("Dark Modern", include_str!("../../assets/themes/dark-modern.json")),
    ("Dracula", include_str!("../../assets/themes/dracula.json")),
];

/// The `theme` setting: a name, or `{ "file": … }`, a VS Code theme's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Named(&'static str),
    File(String),
}

impl<'de> serde::Deserialize<'de> for Choice {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Choice, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let names = [OURS].into_iter().chain(BUNDLED.map(|(name, _)| name));
        if let Some(name) = names.clone().find(|name| value.as_str() == Some(name)) {
            return Ok(Choice::Named(name));
        }
        match value.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("file")?.as_str()) {
            Some(file) if !file.trim().is_empty() => Ok(Choice::File(file.into())),
            _ => {
                let names: Vec<String> = names.map(|name| format!("{name:?}")).collect();
                Err(serde::de::Error::custom(format!("must be {} or {{ \"file\": a path }}", names.join(", "))))
            }
        }
    }
}

/// The theme the settings ask for, and what is in use for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Themes {
    pub(super) set: Option<Choice>,
    /// What was last carried out: `set`, or none with the flag off.
    followed: Option<Choice>,
    /// The theme's name in use; none: ours.
    name: Option<String>,
    reading: Option<Reading>,
}

/// A theme's file being read: what is read of it, and the files it includes, one after another.
#[derive(Clone, Debug, PartialEq)]
struct Reading {
    file: String,
    includes: Vec<String>,
    read: Option<File>,
}

impl Themes {
    /// The name of the theme in use, or a file's as written.
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(OURS)
    }
}

impl Model {
    pub fn themes(&self) -> &Themes {
        &self.themes
    }

    /// Uses the theme the settings name, if it is not in use: also after the flag turned.
    pub(super) fn theme_follow(&mut self, effects: &mut Vec<Effect>) {
        let wanted = self.themes.set.clone().filter(|_| self.features.on(Feature::Themes));
        if wanted == self.themes.followed {
            return;
        }
        self.themes.followed.clone_from(&wanted);
        self.themes.reading = None;
        match wanted {
            Some(Choice::File(file)) => {
                self.themes.reading = Some(Reading { file: file.clone(), includes: vec![], read: None });
                effects.push(Effect::ReadThemeFile { file, includes: vec![] });
            }
            Some(Choice::Named(name)) => {
                let bundled = BUNDLED.iter().find(|(known, _)| *known == name);
                let theme = bundled.and_then(|(_, text)| File::parse(text).ok()?.theme(None).ok());
                self.theme_use(theme.unwrap_or(Theme::DARK), Some(name.into()), effects);
            }
            None => self.theme_use(Theme::DARK, None, effects),
        }
    }

    fn theme_use(&mut self, theme: Theme, name: Option<String>, effects: &mut Vec<Effect>) {
        self.themes.name = name;
        effects.push(Effect::ApplyTheme { theme: Box::new(theme) });
    }

    /// `file`, or the last of `includes`, was read (`Effect::ReadThemeFile`): one not asked for is dropped.
    pub(super) fn theme_read(
        &mut self,
        file: &str,
        includes: &[String],
        text: Result<String, String>,
        effects: &mut Vec<Effect>,
    ) {
        let asked = |r: &mut Reading| r.file == file && r.includes == includes;
        let Some(mut reading) = self.themes.reading.take_if(asked) else { return };
        let read = text.and_then(|text| File::parse(&text)).and_then(|mut next| {
            let include = next.include.take();
            let read = match reading.read.take() {
                Some(over) => over.over(next),
                None => next,
            };
            match include {
                Some(_) if reading.includes.len() == MAX_INCLUDES => Err("over 4 files include one another".into()),
                Some(include) => {
                    reading.includes.push(include);
                    reading.read = Some(read);
                    Ok(None)
                }
                None => read.theme(None).map(Some),
            }
        });
        match read {
            Ok(Some(theme)) => self.theme_use(theme, Some(reading.file), effects),
            Ok(None) => {
                effects.push(Effect::ReadThemeFile { file: reading.file.clone(), includes: reading.includes.clone() });
                self.themes.reading = Some(reading);
            }
            Err(why) => {
                // Tried again at the next good read of the settings: the file may be mended by then.
                self.themes.followed = None;
                self.settings_file.add_problem(format!("settings.json: theme: {why}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::theme;

    fn read(m: &mut Model, text: &str) -> Vec<Effect> {
        let mut effects = m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        effects.retain(|e| matches!(e, Effect::ApplyTheme { .. } | Effect::ReadThemeFile { .. }));
        effects
    }

    fn ground(effects: &[Effect]) -> Option<u32> {
        match effects {
            [Effect::ApplyTheme { theme }] => Some(theme.hex(theme::BACKGROUND)),
            _ => None,
        }
    }

    fn file(m: &mut Model, includes: &[&str], text: Result<&str, &str>) -> Vec<Effect> {
        let includes = includes.iter().map(|s| s.to_string()).collect();
        let text = text.map(String::from).map_err(String::from);
        m.update(Action::ThemeRead { file: "~/mine.json".into(), includes, text }.sent_by(Origin::System))
    }

    #[test]
    fn a_named_theme_is_used_at_once_and_ours_again_without_it_or_its_flag() {
        for (name, text) in BUNDLED {
            let made = File::parse(text).unwrap().theme(None).unwrap();
            for ground in [theme::BACKGROUND, theme::RAISED] {
                let seen = crate::theme_vscode::contrast(made.hex(theme::BORDER_STRONG), made.hex(ground));
                assert!(seen >= 1.2, "{name}: an outline on {ground:?}, {seen}");
            }
        }
        let mut m = Model::default();
        assert_eq!(read(&mut m, "{}"), []);
        assert_eq!(ground(&read(&mut m, r#"{"theme": "Dracula"}"#)), Some(0x282a36));
        assert_eq!(read(&mut m, r#"{"theme": "Dracula", "opacity": 0.9}"#), [], "in use already");
        assert_eq!(ground(&read(&mut m, r#"{"theme": "Dark Modern"}"#)), Some(0x1f1f1f));
        assert_eq!(m.themes().name(), "Dark Modern");
        let off = m.features.clone().with(Feature::Themes, false);
        let on = m.features.clone();
        let turned = m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!((ground(&turned), m.themes().name()), (Some(0x09090b), OURS));
        let turned = m.update(Action::SetFeatures { features: on }.sent_by(Origin::System));
        assert_eq!(ground(&turned), Some(0x1f1f1f));
        assert_eq!(ground(&read(&mut m, "{}")), Some(0x09090b));
        assert_eq!(read(&mut m, r#"{"theme": "Drakula"}"#), []);
        let said = m.settings_line().unwrap();
        assert!(said.contains(r#"theme: must be "ottospace", "Dark Modern", "Dracula" or"#), "{said}");
    }

    #[test]
    fn a_file_is_read_with_what_it_includes_and_a_bad_one_keeps_the_theme() {
        let mut m = Model::default();
        read(&mut m, r#"{"theme": "Dracula"}"#);
        let mine = r#"{"theme": {"file": "~/mine.json"}}"#;
        let ask = |includes: &[&str]| Effect::ReadThemeFile {
            file: "~/mine.json".into(),
            includes: includes.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(read(&mut m, mine), [ask(&[])]);
        let top = r##"{"include": "./base.json", "colors": {"foreground": "#eeeeee"}}"##;
        assert_eq!(file(&mut m, &[], Ok(top)), [ask(&["./base.json"])]);
        assert_eq!(file(&mut m, &[], Ok(top)), [], "not what is asked now");
        let base = r##"{"colors": {"editor.background": "#101820", "foreground": "#aaaaaa"}}"##;
        let done = file(&mut m, &["./base.json"], Ok(base));
        assert_eq!((ground(&done), m.themes().name()), (Some(0x101820), "~/mine.json"));
        assert!(matches!(&done[..], [Effect::ApplyTheme { theme }] if theme.hex(theme::TEXT) == 0xeeeeee));

        // Named again after another, and gone meanwhile: said, the one in use kept, and tried again.
        read(&mut m, r#"{"theme": "Dracula"}"#);
        read(&mut m, mine);
        assert_eq!(file(&mut m, &[], Err("no such file")), []);
        assert_eq!(m.themes().name(), "Dracula");
        assert_eq!(m.settings_line().as_deref(), Some("settings.json: theme: no such file"));
        assert_eq!(read(&mut m, mine), [ask(&[])]);
        assert_eq!(m.settings_line(), None);

        // A file that includes itself ends.
        let mut includes = vec![];
        while !file(&mut m, &includes, Ok(r#"{"include": "a.json"}"#)).is_empty() {
            includes.push("a.json");
        }
        assert_eq!(includes.len(), MAX_INCLUDES);
        assert!(m.settings_line().unwrap().contains("over 4 files"));
    }
}
