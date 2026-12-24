//! Which theme is in use (`themes` flag, the `theme` setting): one of ours or a bundled one at once, a
//! file or an installed VS Code extension's once the shell has read it. One that cannot be used keeps the theme in use and is said as a
//! problem of `settings.json`. Design: `docs/ai/theming.md`.

use super::{Effect, Model};
use crate::commands::ThemeChoice;
use crate::features::Feature;
use crate::theme::Theme;
use crate::theme_vscode::{self, File, Installed, Kind};

/// Its own name for the theme it ships with.
const OURS: &str = "ottospace";

/// Our own on white.
const LIGHT: &str = "ottospace light";

/// How the ids of VS Code's own start.
const VSCODE: &str = "vscode.";

/// The most installed themes listed.
const MAX_INSTALLED: usize = 1000;

/// The themes that come with ottospace, from VS Code's (`assets/themes/LICENSES.md`).
const BUNDLED: [(&str, &str); 3] = [
    ("Dark Modern", include_str!("../../assets/themes/dark-modern.json")),
    ("Dracula", include_str!("../../assets/themes/dracula.json")),
    ("GitHub Light", include_str!("../../assets/themes/github-light.json")),
];

/// A theme as the settings name it: a name, `{ "file": … }`, a VS Code theme's file, or an installed one's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Named(&'static str),
    File(String),
    /// `publisher.extension/theme` (`theme_vscode::Installed`).
    Installed(String),
}

impl Choice {
    /// As the settings name it.
    pub fn name(&self) -> &str {
        match self {
            Choice::Named(name) => name,
            Choice::File(name) | Choice::Installed(name) => name,
        }
    }

    /// As the settings write it.
    pub(crate) fn json(&self) -> serde_json::Value {
        match self {
            Choice::File(file) => serde_json::json!({ "file": file }),
            _ => serde_json::json!(self.name()),
        }
    }
}

/// The `theme` setting: one theme, or `{ "dark": …, "light": … }`, the one that is as macOS is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    One(Choice),
    System { dark: Choice, light: Choice },
}

impl Setting {
    /// The one to use while macOS is `light`.
    fn now(&self, light: bool) -> &Choice {
        match self {
            Setting::System { light: theme, .. } if light => theme,
            Setting::One(theme) | Setting::System { dark: theme, .. } => theme,
        }
    }
}

impl<'de> serde::Deserialize<'de> for Setting {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Setting, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(d)?;
        let Some(both) = value.as_object().filter(|o| o.contains_key("dark") || o.contains_key("light")) else {
            return serde_json::from_value(value).map(Setting::One).map_err(D::Error::custom);
        };
        if both.len() != 2 {
            return Err(D::Error::custom("follows macOS with both \"dark\" and \"light\", and nothing else"));
        }
        let half = |key: &str| {
            let theme = both.get(key).cloned().unwrap_or_default();
            serde_json::from_value(theme).map_err(|why| D::Error::custom(format!("{key}: {why}")))
        };
        Ok(Setting::System { dark: half("dark")?, light: half("light")? })
    }
}

/// The themes that come with ottospace, ours first.
fn names() -> impl Iterator<Item = &'static str> {
    [OURS, LIGHT].into_iter().chain(BUNDLED.map(|(name, _)| name))
}

/// A theme of ours by its name.
fn named(name: &str) -> Theme {
    if name == LIGHT {
        return Theme::LIGHT;
    }
    let bundled = BUNDLED.iter().find(|(known, _)| *known == name);
    bundled.and_then(|(_, text)| File::parse(text).ok()?.theme(None).ok()).unwrap_or(Theme::DARK)
}

impl<'de> serde::Deserialize<'de> for Choice {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Choice, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        if let Some(name) = names().find(|name| value.as_str() == Some(name)) {
            return Ok(Choice::Named(name));
        }
        if let Some(id) = value.as_str().filter(|id| theme_vscode::parts(id).is_some()) {
            return Ok(Choice::Installed(id.into()));
        }
        match value.as_object().filter(|o| o.len() == 1).and_then(|o| o.get("file")?.as_str()) {
            Some(file) if !file.trim().is_empty() => Ok(Choice::File(file.into())),
            _ => {
                let names: Vec<String> = names().map(|name| format!("{name:?}")).collect();
                Err(serde::de::Error::custom(format!(
                    "must be {}, {{ \"file\": a path }} or an installed VS Code theme, \"publisher.extension/theme\"",
                    names.join(", ")
                )))
            }
        }
    }
}

/// The theme the settings ask for, and the one in use.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Themes {
    pub(super) set: Option<Setting>,
    /// macOS is light now (`Action::SystemLook`).
    system_light: bool,
    /// What was last followed: that of `set` for now, or none with the flag off.
    followed: Option<Choice>,
    /// In use, and its name: a file's as the settings write it.
    theme: Theme,
    name: String,
    /// Highlighted in Color Theme…: drawn in place of the one in use.
    preview: Option<Choice>,
    /// What the installed extensions bring, as last listed.
    installed: Vec<Installed>,
    /// The installed ones read for the preview since the list opened. None: it makes no theme.
    read: Vec<(Choice, Option<Theme>)>,
    /// As the shell draws now.
    drawn: Theme,
    /// Why the file named is not in use, as the settings' toast says it.
    pub(super) problem: Option<String>,
}

impl Default for Themes {
    fn default() -> Self {
        Self {
            set: None,
            system_light: false,
            followed: None,
            theme: Theme::DARK,
            name: OURS.into(),
            preview: None,
            installed: Vec::new(),
            read: Vec::new(),
            drawn: Theme::DARK,
            problem: None,
        }
    }
}

impl Model {
    /// Whether what is drawn is light.
    pub(super) fn theme_light(&self) -> bool {
        self.themes.drawn.is_light()
    }

    /// The name of the theme in use, or its file as the settings write it.
    pub fn theme_name(&self) -> &str {
        &self.themes.name
    }

    /// Whether macOS is light, as last told.
    pub fn system_light(&self) -> bool {
        self.themes.system_light
    }

    /// macOS turned light or dark: the theme set for that is used.
    pub(super) fn system_look(&mut self, light: bool, effects: &mut Vec<Effect>) {
        // Color Theme… on the one in use stays on it: ↵ then changes nothing.
        let on = |m: &Model| m.palette.as_ref()?.theme_matches().iter().position(|choice| choice.on);
        let was_on = on(self).is_some_and(|at| self.palette.as_ref().is_some_and(|p| p.selected == at));
        self.themes.system_light = light;
        self.theme_follow(false, effects);
        if let Some(at) = on(self).filter(|_| was_on)
            && let Some(palette) = self.palette.as_mut()
        {
            palette.selected = at;
        }
    }

    /// Uses the theme the settings name, after a good read of them (`read`: its file is read again, it may
    /// be another now) or a flag's turn.
    pub(super) fn theme_follow(&mut self, read: bool, effects: &mut Vec<Effect>) {
        let set = self.themes.set.as_ref().filter(|_| self.features.on(Feature::Themes));
        let wanted = set.map(|set| set.now(self.themes.system_light).clone());
        let same = wanted == self.themes.followed;
        self.themes.followed.clone_from(&wanted);
        if !same {
            self.theme_relist();
        }
        match wanted {
            // What is wrong with it stays said until it is read.
            Some(Choice::Named(name)) => self.theme_use(named(name), name.into(), effects),
            Some(theme) => {
                if read || !same {
                    effects.push(Effect::ReadTheme { theme });
                }
            }
            None => self.theme_use(Theme::DARK, OURS.into(), effects),
        }
    }

    fn theme_use(&mut self, theme: Theme, name: String, effects: &mut Vec<Effect>) {
        self.theme_problem(None);
        self.themes.name = name;
        self.themes.theme = theme;
        self.theme_draw(effects);
    }

    /// Draws the highlighted theme, or the one in use. One not read yet is asked for: what is drawn stays.
    fn theme_draw(&mut self, effects: &mut Vec<Effect>) {
        let theme = match &self.themes.preview {
            Some(Choice::Named(name)) => named(name),
            Some(lit @ Choice::Installed(_)) if self.themes.followed.as_ref() != Some(lit) => {
                match self.themes.read.iter().find(|(read, _)| read == lit) {
                    Some((_, theme)) => theme.as_ref().unwrap_or(&self.themes.theme).clone(),
                    None => return effects.push(Effect::ReadTheme { theme: lit.clone() }),
                }
            }
            _ => self.themes.theme.clone(),
        };
        if theme != self.themes.drawn {
            self.themes.drawn = theme.clone();
            effects.push(Effect::ApplyTheme { theme: Box::new(theme) });
        }
    }

    /// After every step: the theme highlighted is drawn while Color Theme… is open, the one in use once it
    /// is closed, however it was.
    pub(super) fn settle_theme(&mut self, effects: &mut Vec<Effect>) {
        let palette = self.palette.as_ref();
        let lit = palette.and_then(|p| p.theme_matches().get(p.selected).map(|choice| choice.theme.clone()));
        if lit != self.themes.preview {
            self.themes.preview = lit;
            self.theme_draw(effects);
        }
    }

    /// Whether a theme is drawn that is not in use.
    #[cfg(test)]
    pub(super) fn theme_previewed(&self) -> bool {
        self.themes.preview.is_some() || self.themes.drawn != self.themes.theme
    }

    /// Color Theme… opens: its files are read again, they may be others now.
    pub(super) fn themes_open(&mut self, effects: &mut Vec<Effect>) -> Vec<ThemeChoice> {
        self.themes.read.clear();
        effects.push(Effect::ListThemes);
        self.theme_choices()
    }

    /// The settings ask for another theme while Color Theme… is open: its rows say so, the highlight
    /// stays on its theme, or goes to the one in use if that is listed no more.
    fn theme_relist(&mut self) {
        let listed = self.theme_choices();
        let Some(palette) = self.palette.as_mut().filter(|p| p.themes.is_some()) else { return };
        let lit = palette.theme_matches().get(palette.selected).map(|choice| choice.theme.clone());
        palette.themes = Some(listed);
        let rows = palette.theme_matches();
        let at = rows.iter().position(|c| Some(&c.theme) == lit.as_ref()).or_else(|| rows.iter().position(|c| c.on));
        palette.selected = at.unwrap_or(0);
    }

    /// The installed ones, read as the list opens: not VS Code's own of those bundled.
    pub(super) fn themes_listed(&mut self, mut themes: Vec<Installed>) {
        // The first of an id is the one its reader finds.
        let mut seen = std::collections::HashSet::new();
        themes.retain(|theme| seen.insert(theme.id.clone()));
        let again = |theme: &Installed| theme.id.starts_with(VSCODE) && names().any(|name| name == theme.name);
        themes.retain(|theme| theme.kind != Kind::HighContrast && !again(theme));
        themes.truncate(MAX_INSTALLED);
        themes.sort_by_cached_key(|theme| (theme.name.to_lowercase(), theme.id.clone()));
        self.themes.installed = themes;
        self.theme_relist();
    }

    /// What Color Theme… lists: ours, those bundled, the installed ones, and the one the settings name.
    pub(super) fn theme_choices(&self) -> Vec<ThemeChoice> {
        let on = self.themes.followed.clone().unwrap_or(Choice::Named(OURS));
        let choice = |theme: Choice, name: &str, from: Option<&str>| {
            let on = theme == on;
            let failed = self.themes.read.iter().any(|(read, made)| *read == theme && made.is_none());
            let broken = if on { self.themes.problem.is_some() } else { failed };
            ThemeChoice { on, broken, name: name.into(), from: from.map(String::from), theme }
        };
        let extension = |id| theme_vscode::parts(id).map(|(extension, _)| extension);
        let ours = names().map(|name| choice(Choice::Named(name), name, None));
        let installed = self.themes.installed.iter().map(|theme| {
            let from = if theme.id.starts_with(VSCODE) { Some("VS Code") } else { extension(&theme.id) };
            choice(Choice::Installed(theme.id.clone()), &theme.name, from)
        });
        let mut rows: Vec<ThemeChoice> = ours.chain(installed).collect();
        if rows.iter().all(|row| !row.on) {
            rows.insert(names().count(), choice(on.clone(), on.name(), None));
        }
        rows
    }

    /// The user's choice in Color Theme…, its list closed: written in the settings, and used as they are
    /// read back. So a write that fails leaves the one in use, and choosing again tries again. Of two that
    /// follow macOS, the one in use now is changed.
    pub(super) fn theme_choose(&mut self, choice: ThemeChoice, effects: &mut Vec<Effect>) {
        if choice.on {
            return;
        }
        // The preview ends first: the shell reads the settings back within the write.
        self.settle_theme(effects);
        effects.push(Effect::SaveTheme { theme: choice.theme, light: self.themes.system_light });
    }

    /// `of` was read (`Effect::ReadTheme`): the settings' or the highlighted one. One not asked for now is
    /// dropped; one that makes no theme keeps the one in use.
    pub(super) fn theme_read(&mut self, of: Choice, theme: Result<Box<Theme>, String>, effects: &mut Vec<Effect>) {
        if self.themes.followed.as_ref() != Some(&of) {
            if self.themes.preview.as_ref() == Some(&of) {
                self.themes.read.push((of, theme.ok().map(|theme| *theme)));
                self.theme_relist();
                self.theme_draw(effects);
            }
            return;
        }
        match theme {
            Ok(theme) => self.theme_use(*theme, of.name().into(), effects),
            Err(why) => {
                // Of two, which: the other's may be the same words.
                let half = match self.themes.set {
                    Some(Setting::System { .. }) if self.themes.system_light => "light: ",
                    Some(Setting::System { .. }) => "dark: ",
                    _ => "",
                };
                self.theme_problem(Some(crate::settings::clean(format!("settings.json: theme: {half}{why}"))));
            }
        }
    }

    /// The problem is `now`: the toast of another, put aside, is said again if it comes back.
    fn theme_problem(&mut self, now: Option<String>) {
        let was = std::mem::replace(&mut self.themes.problem, now);
        if was != self.themes.problem {
            self.notice_hidden.retain(|hidden| Some(&hidden.text) != was.as_ref());
            self.theme_relist();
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
        effects.retain(|e| matches!(e, Effect::ApplyTheme { .. } | Effect::ReadTheme { .. }));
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
        m.update(Action::ThemeRead { of: Choice::File("~/mine.json".into()), theme }.sent_by(Origin::System))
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
        assert_eq!(ground(&read(&mut m, r#"{"theme": "ottospace light"}"#)), Some(0xffffff));
        assert!(m.theme_light());
        assert_eq!(ground(&read(&mut m, "{}")), Some(0x09090b));
        assert_eq!(read(&mut m, r#"{"theme": "Drakula"}"#), []);
        let said = m.settings_line().unwrap();
        assert!(
            said.contains(
                r#"theme: must be "ottospace", "ottospace light", "Dark Modern", "Dracula", "GitHub Light", {"#
            ),
            "{said}"
        );
    }

    #[test]
    fn a_file_is_read_at_each_save_and_a_bad_one_keeps_the_theme() {
        let mut m = Model::default();
        read(&mut m, r#"{"theme": "Dracula"}"#);
        let mine = r#"{"theme": {"file": "~/mine.json"}}"#;
        let ask = [Effect::ReadTheme { theme: Choice::File("~/mine.json".into()) }];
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

    #[test]
    fn color_theme_draws_the_highlighted_one_and_only_the_users_choice_writes_it() {
        let user = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::User));
        let mut m = Model::default();
        read(&mut m, r#"{"theme": "Dracula"}"#);
        assert!(m.update(Action::PaletteThemes.sent_by(Origin::Socket)).is_empty() && m.palette.is_none());
        assert_eq!(ground(&user(&mut m, Action::PaletteThemes)), None, "the one in use is highlighted");
        let names: Vec<&str> = m.palette.as_ref().unwrap().theme_matches().iter().map(|c| c.theme.name()).collect();
        assert_eq!(names, [OURS, LIGHT, "Dark Modern", "Dracula", "GitHub Light"]);
        assert_eq!(ground(&user(&mut m, Action::PaletteMove { delta: -1 })), Some(0x1f1f1f));
        assert_eq!(m.theme_name(), "Dracula", "drawn, not in use");
        // Settings saved meanwhile: the highlighted one stays drawn.
        assert_eq!(read(&mut m, r#"{"theme": "ottospace"}"#), []);
        assert_eq!(ground(&user(&mut m, Action::ClosePalette)), Some(0x09090b), "back to the one in use");

        user(&mut m, Action::PaletteThemes);
        let typed = user(&mut m, Action::FieldEdit { edit: crate::edit::Edit::Insert("drac".into()) });
        assert_eq!(ground(&typed), Some(0x282a36), "the first match is drawn");
        let chosen = user(&mut m, Action::PaletteChoose { index: None });
        let write = Effect::SaveTheme { theme: Choice::Named("Dracula"), light: false };
        assert_eq!((ground(&chosen[..1]), &chosen[1..]), (Some(0x09090b), &[write.clone()][..]), "the write is last");
        assert_eq!((m.theme_name(), m.palette.is_none()), (OURS, true), "in use once it is written");
        // Not written (no answer): choosing it again writes it again.
        user(&mut m, Action::PaletteThemes);
        assert!(user(&mut m, Action::PaletteChoose { index: Some(3) }).contains(&write));
        assert_eq!((ground(&read(&mut m, r#"{"theme": "Dracula"}"#)), m.theme_name()), (Some(0x282a36), "Dracula"));

        // The flag off: the list goes with its preview, and opens no more.
        user(&mut m, Action::PaletteThemes);
        user(&mut m, Action::PaletteMove { delta: -1 });
        assert_eq!((ground(&turn(&mut m, false)), m.palette.is_none()), (Some(0x09090b), true));
        user(&mut m, Action::PaletteThemes);
        assert!(m.palette.is_none());
    }

    #[test]
    fn color_theme_follows_settings_saved_while_it_is_open() {
        let user = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::User));
        let rows = |m: &Model| {
            let palette = m.palette.as_ref().unwrap();
            let on = palette.theme_matches().iter().find(|c| c.on).map(|c| c.theme.name().to_string()).unwrap();
            (on, palette.theme_matches()[palette.selected].theme.name().to_string())
        };
        let mut m = Model::default();
        read(&mut m, r#"{"theme": "Dracula"}"#);
        user(&mut m, Action::PaletteThemes);
        read(&mut m, r#"{"theme": "ottospace"}"#);
        assert_eq!(rows(&m), (OURS.into(), "Dracula".into()));
        // ↵ on the highlighted one, in use when the list opened, writes it.
        let chosen = user(&mut m, Action::PaletteChoose { index: None });
        assert!(matches!(chosen.last(), Some(Effect::SaveTheme { theme: Choice::Named("Dracula"), .. })));

        // A file's row is the file the settings name now.
        read(&mut m, r#"{"theme": {"file": "~/old.json"}}"#);
        user(&mut m, Action::PaletteThemes);
        assert_eq!(rows(&m), ("~/old.json".into(), "~/old.json".into()));
        read(&mut m, r#"{"theme": {"file": "~/mine.json"}}"#);
        assert_eq!(rows(&m), ("~/mine.json".into(), "~/mine.json".into()));
        assert_eq!(m.palette.as_ref().unwrap().count(), 6);
        read(&mut m, r#"{"theme": "Dark Modern"}"#);
        assert_eq!(rows(&m), ("Dark Modern".into(), "Dark Modern".into()));
    }

    #[test]
    fn installed_themes_are_listed_read_as_highlighted_and_written_by_id() {
        let user = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::User));
        let ours = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::System));
        let one =
            |id: &str, name: &str, kind| Installed { id: id.into(), name: name.into(), kind, path: "a.json".into() };
        let harbor = Choice::Installed("made.up/Harbor".into());
        let made = |colour: &str| {
            let text = format!(r##"{{"colors": {{"editor.background": "{colour}"}}}}"##);
            Ok(Box::new(File::parse(&text).unwrap().theme(None).unwrap()))
        };
        let rows = |m: &Model| -> Vec<(String, Option<String>)> {
            let rows = m.palette.as_ref().unwrap().theme_matches();
            let note = |c: &ThemeChoice| if c.broken { Some("broken".into()) } else { c.from.clone() };
            rows.into_iter().map(|c| (c.name.clone(), note(c))).collect()
        };
        let mut m = Model::default();
        assert_eq!(user(&mut m, Action::PaletteThemes), [Effect::ListThemes]);
        let themes = vec![
            one("vscode.theme-red/Red", "Red", Kind::Dark),
            one("made.up/Harbor", "Harbor", Kind::Dark),
            one("made.up/Harbor", "Zebra", Kind::Dark),
            one("made.up/Snow", "Snow", Kind::HighContrast),
            one("made.up/Snow", "Snow", Kind::Dark),
            one("vscode.theme-defaults/Dark Modern", "Dark Modern", Kind::Dark),
        ];
        assert_eq!(ours(&mut m, Action::ThemesListed { themes }), []);
        let from = |name: &str, from: &str| (name.to_string(), Some(from.to_string()));
        assert_eq!(rows(&m)[5..], [from("Harbor", "made.up"), from("Red", "VS Code")]);

        // Highlighted: read, then drawn; what is drawn stays till then.
        let read_it = Effect::ReadTheme { theme: harbor.clone() };
        assert_eq!(user(&mut m, Action::PaletteMove { delta: 5 }), [read_it.clone()]);
        let answer = Action::ThemeRead { of: harbor.clone(), theme: made("#101820") };
        assert_eq!(ground(&ours(&mut m, answer.clone())), Some(0x101820));
        assert_eq!(m.theme_name(), OURS);
        // The next cannot be used: said on its row, the one in use drawn, not asked for again.
        assert!(matches!(user(&mut m, Action::PaletteMove { delta: 1 })[..], [Effect::ReadTheme { .. }]));
        assert_eq!(ours(&mut m, answer.clone()), [], "not highlighted now");
        let red = Choice::Installed("vscode.theme-red/Red".into());
        let refused = ours(&mut m, Action::ThemeRead { of: red, theme: Err("not JSON".into()) });
        assert_eq!((ground(&refused), m.settings_line()), (Some(0x09090b), None));
        assert_eq!(rows(&m)[6], from("Red", "broken"));

        // Listed again meanwhile: it still says so. ↵ on it writes nothing, the list stays.
        let red = one("vscode.theme-red/Red", "Red", Kind::Dark);
        ours(&mut m, Action::ThemesListed { themes: vec![red, one("made.up/Harbor", "Harbor", Kind::Dark)] });
        assert_eq!(rows(&m)[6], from("Red", "broken"));
        assert_eq!(user(&mut m, Action::PaletteChoose { index: None }), []);
        assert!(m.palette.is_some());

        // ↵ writes its id, read again as the settings name it.
        user(&mut m, Action::PaletteMove { delta: -1 });
        let chosen = user(&mut m, Action::PaletteChoose { index: None });
        let write = Effect::SaveTheme { theme: harbor.clone(), light: false };
        assert_eq!(chosen.last(), Some(&write));
        assert_eq!(read(&mut m, r#"{"theme": "made.up/Harbor"}"#), [read_it]);
        assert_eq!((ground(&ours(&mut m, answer)), m.theme_name()), (Some(0x101820), "made.up/Harbor"));
        // Uninstalled since: still listed, as the one in use.
        user(&mut m, Action::PaletteThemes);
        ours(&mut m, Action::ThemesListed { themes: Vec::new() });
        assert_eq!(rows(&m)[5], ("made.up/Harbor".into(), None));
        assert!(m.palette.as_ref().unwrap().theme_matches()[5].on);
        read(&mut m, r#"{"theme": "made.up/Harbor"}"#);
        ours(&mut m, Action::ThemeRead { of: harbor.clone(), theme: Err("gone".into()) });
        assert_eq!(rows(&m)[5], from("made.up/Harbor", "broken"), "not in use");
        user(&mut m, Action::ClosePalette);

        // Opened again: read again, it may be another now.
        read(&mut m, "{}");
        for _ in 0..2 {
            user(&mut m, Action::PaletteThemes);
            ours(&mut m, Action::ThemesListed { themes: vec![one("made.up/Harbor", "Harbor", Kind::Dark)] });
            assert!(
                user(&mut m, Action::PaletteMove { delta: -1 }).contains(&Effect::ReadTheme { theme: harbor.clone() })
            );
            ours(&mut m, Action::ThemeRead { of: harbor.clone(), theme: made("#101820") });
            user(&mut m, Action::ClosePalette);
        }
    }

    #[test]
    fn two_themes_follow_macos_and_color_theme_changes_the_one_in_use() {
        let both = r#"{"theme": {"dark": "Dracula", "light": "GitHub Light"}}"#;
        let look = |m: &mut Model, light| m.update(Action::SystemLook { light }.sent_by(Origin::System));
        let mut m = Model::default();
        assert_eq!(ground(&read(&mut m, both)), Some(0x282a36), "dark until told");
        assert_eq!((ground(&look(&mut m, true)), m.theme_name()), (Some(0xffffff), "GitHub Light"));
        assert_eq!(look(&mut m, true), []);
        for light in [true, false] {
            look(&mut m, light);
            let choice = m.theme_choices().into_iter().find(|c| c.name == LIGHT).unwrap();
            let mut effects = Vec::new();
            m.theme_choose(choice, &mut effects);
            assert_eq!(effects, [Effect::SaveTheme { theme: Choice::Named(LIGHT), light }]);
        }
        turn(&mut m, false);
        assert_eq!(look(&mut m, true), [], "the flag is off");
        turn(&mut m, true);
        assert_eq!(m.theme_name(), "GitHub Light");
        // One theme stays as it is.
        read(&mut m, r#"{"theme": "Dracula"}"#);
        assert_eq!(look(&mut m, false), []);
        // A file of the two is read as its turn comes.
        read(&mut m, r#"{"theme": {"dark": "Dracula", "light": {"file": "~/mine.json"}}}"#);
        let mine = Choice::File("~/mine.json".into());
        assert_eq!(look(&mut m, true), [Effect::ReadTheme { theme: mine }]);
    }

    #[test]
    fn a_setting_that_follows_macos_names_both() {
        let why = |text: &str| serde_json::from_str::<Setting>(text).unwrap_err().to_string();
        for text in [r#"{"dark": "Dracula"}"#, r#"{"dark": "Dracula", "light": "GitHub Light", "file": "a.json"}"#] {
            assert_eq!(why(text), "follows macOS with both \"dark\" and \"light\", and nothing else");
        }
        assert!(why(r#"{"dark": "Drakula", "light": "GitHub Light"}"#).starts_with("dark: must be \"ottospace\""));
    }

    #[test]
    fn a_half_that_cannot_be_used_is_named() {
        let mut m = Model::default();
        read(&mut m, r#"{"theme": {"dark": "a.b/One", "light": "c.d/Two"}}"#);
        for (light, of, half) in [(false, "a.b/One", "dark"), (true, "c.d/Two", "light")] {
            m.update(Action::SystemLook { light }.sent_by(Origin::System));
            let gone = Action::ThemeRead { of: Choice::Installed(of.into()), theme: Err("gone".into()) };
            m.update(gone.sent_by(Origin::System));
            assert_eq!(m.themes.problem, Some(format!("settings.json: theme: {half}: gone")));
        }
    }

    #[test]
    fn color_theme_on_the_one_in_use_stays_on_it_as_macos_turns() {
        let mut m = Model::default();
        read(&mut m, r#"{"theme": {"dark": "Dracula", "light": "GitHub Light"}}"#);
        m.update(Action::PaletteThemes.sent_by(Origin::User));
        let lit = |m: &Model| {
            let palette = m.palette.as_ref().unwrap();
            palette.theme_matches()[palette.selected].name.clone()
        };
        assert_eq!(lit(&m), "Dracula");
        m.update(Action::SystemLook { light: true }.sent_by(Origin::System));
        assert_eq!((lit(&m).as_str(), m.theme_light()), ("GitHub Light", true));
        m.palette.as_mut().unwrap().selected = 0;
        m.update(Action::SystemLook { light: false }.sent_by(Origin::System));
        assert_eq!(lit(&m), OURS, "moved by the user: it stays there");
    }
}
