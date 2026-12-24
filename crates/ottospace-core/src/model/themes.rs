//! Which theme is in use (`themes` flag, the `theme` setting): one of ours or a bundled one at once, a
//! file once the shell has read it. One that cannot be used keeps the theme in use and is said as a
//! problem of `settings.json`. Design: `docs/ai/theming.md`.

use super::{Effect, Model};
use crate::features::Feature;
use crate::theme::Theme;
use crate::theme_vscode::File;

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

/// The theme the settings ask for, and the one in use.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Themes {
    pub(super) set: Option<Choice>,
    /// What was last followed: `set`, or none with the flag off.
    followed: Option<Choice>,
    /// In use, and its name: a file's as the settings write it.
    theme: Theme,
    name: String,
    /// Why the file named is not in use, as the settings' toast says it.
    pub(super) problem: Option<String>,
}

impl Default for Themes {
    fn default() -> Self {
        Self { set: None, followed: None, theme: Theme::DARK, name: OURS.into(), problem: None }
    }
}

impl Model {
    /// The name of the theme in use, or its file as the settings write it.
    pub fn theme_name(&self) -> &str {
        &self.themes.name
    }

    /// Uses the theme the settings name, after a good read of them (`read`: its file is read again, it may
    /// be another now) or a flag's turn.
    pub(super) fn theme_follow(&mut self, read: bool, effects: &mut Vec<Effect>) {
        let wanted = self.themes.set.clone().filter(|_| self.features.on(Feature::Themes));
        let same = wanted == self.themes.followed;
        self.themes.followed.clone_from(&wanted);
        match wanted {
            // What is wrong with it stays said until it is read.
            Some(Choice::File(file)) => {
                if read || !same {
                    effects.push(Effect::ReadThemeFile { file });
                }
            }
            Some(Choice::Named(name)) => {
                let bundled = BUNDLED.iter().find(|(known, _)| *known == name);
                let theme = bundled.and_then(|(_, text)| File::parse(text).ok()?.theme(None).ok());
                self.theme_use(theme.unwrap_or(Theme::DARK), name.into(), effects);
            }
            None => self.theme_use(Theme::DARK, OURS.into(), effects),
        }
    }

    fn theme_use(&mut self, theme: Theme, name: String, effects: &mut Vec<Effect>) {
        self.theme_problem(None);
        self.themes.name = name;
        if theme != self.themes.theme {
            self.themes.theme = theme.clone();
            effects.push(Effect::ApplyTheme { theme: Box::new(theme) });
        }
    }

    /// `file` was read (`Effect::ReadThemeFile`). One not asked for now is dropped; one that makes no theme
    /// keeps the one in use.
    pub(super) fn theme_read(&mut self, file: String, theme: Result<Box<Theme>, String>, effects: &mut Vec<Effect>) {
        if self.themes.followed != Some(Choice::File(file.clone())) {
            return;
        }
        match theme {
            Ok(theme) => self.theme_use(*theme, file, effects),
            Err(why) => self.theme_problem(Some(crate::settings::clean(format!("settings.json: theme: {why}")))),
        }
    }

    /// The problem is `now`: the toast of another, put aside, is said again if it comes back.
    fn theme_problem(&mut self, now: Option<String>) {
        let was = std::mem::replace(&mut self.themes.problem, now);
        if was != self.themes.problem {
            self.notice_hidden.retain(|hidden| Some(&hidden.text) != was.as_ref());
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

    fn file(m: &mut Model, theme: Result<&str, &str>) -> Vec<Effect> {
        let theme = theme.map(|text| Box::new(File::parse(text).unwrap().theme(None).unwrap()));
        let theme = theme.map_err(String::from);
        m.update(Action::ThemeRead { file: "~/mine.json".into(), theme }.sent_by(Origin::System))
    }

    fn turn(m: &mut Model, on: bool) -> Vec<Effect> {
        let features = m.features.clone().with(Feature::Themes, on);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System))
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
        assert_eq!(m.theme_name(), "Dark Modern");
        assert_eq!((ground(&turn(&mut m, false)), m.theme_name()), (Some(0x09090b), OURS));
        assert_eq!(ground(&turn(&mut m, true)), Some(0x1f1f1f));
        assert_eq!(ground(&read(&mut m, "{}")), Some(0x09090b));
        assert_eq!(read(&mut m, r#"{"theme": "Drakula"}"#), []);
        let said = m.settings_line().unwrap();
        assert!(said.contains(r#"theme: must be "ottospace", "Dark Modern", "Dracula" or"#), "{said}");
    }

    #[test]
    fn a_file_is_read_at_each_save_and_a_bad_one_keeps_the_theme() {
        let mut m = Model::default();
        read(&mut m, r#"{"theme": "Dracula"}"#);
        let mine = r#"{"theme": {"file": "~/mine.json"}}"#;
        let ask = [Effect::ReadThemeFile { file: "~/mine.json".into() }];
        assert_eq!(read(&mut m, mine), ask);
        let text = r##"{"colors": {"editor.background": "#101820"}}"##;
        assert_eq!((ground(&file(&mut m, Ok(text))), m.theme_name()), (Some(0x101820), "~/mine.json"));
        assert_eq!(read(&mut m, mine), ask, "it may be another now");
        assert_eq!(file(&mut m, Ok(text)), [], "the same");
        assert_eq!(turn(&mut m, true), [], "no read for a flag that did not turn");
        read(&mut m, r#"{"theme": "Dracula"}"#);
        assert_eq!(file(&mut m, Ok(text)), [], "not asked for now");
        assert_eq!(m.theme_name(), "Dracula");
    }

    #[test]
    fn a_bad_files_problem_is_said_once_until_mended_or_not_asked_for() {
        let mine = r#"{"theme": {"file": "~/mine.json"}}"#;
        let said = "settings.json: theme: no such file";
        for undo in ["", "{}", r#"{"theme": "ottospace"}"#] {
            let mut m = Model::default();
            read(&mut m, r#"{"theme": "Dracula"}"#);
            read(&mut m, mine);
            assert_eq!(file(&mut m, Err("no such file")), []);
            assert_eq!((m.theme_name(), m.settings_line().as_deref()), ("Dracula", Some(said)));
            assert_eq!(m.settings_kind(), crate::notice::Kind::SettingsProblem);
            assert_eq!(m.settings_errors(), 0, "the settings themselves apply");
            assert_eq!(m.settings_wrong(), ["theme: no such file"], "what an agent sent to fix it is told");
            // Put aside, it stays so while it is the same.
            m.hide_notice(m.settings_kind(), said.into());
            read(&mut m, mine);
            file(&mut m, Err("no such file"));
            assert_eq!(m.notice_hidden.len(), 1);
            // Named no more, or the flag off: ours again, nothing said.
            let gone = if undo.is_empty() { turn(&mut m, false) } else { read(&mut m, undo) };
            assert_eq!((ground(&gone), m.settings_line()), (Some(0x09090b), None), "{undo}");
            assert!(m.notice_hidden.is_empty());
        }
    }
}
