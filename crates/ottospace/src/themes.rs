//! Carries out the theme's effects: reads a VS Code theme's file (untrusted) for the core, and draws with
//! what the core made of it. Design: `docs/ai/theming.md`, section 6.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use gpui::{Context, Window};
use ottospace_core::model::Model;
use ottospace_core::model::themes::Choice;
use ottospace_core::theme::Theme;
use ottospace_core::theme_vscode::{self, Installed};
use ottospace_core::{Action, Effect, Origin};

use crate::web::ChatHost;
use crate::{Workspace, config, look};

// The palette's and the app menu's Color Theme….
gpui::actions!(ottospace, [ShowThemes]);

/// Whether macOS is light. A test run's is what the file `OTTOSPACE_SYSTEM_LOOK` names says (`light`; else
/// dark), never the user's.
pub(crate) fn system_light() -> bool {
    if std::env::var_os("OTTOSPACE_E2E").is_none() {
        return ottospace_mac::window::system_light();
    }
    let said = std::env::var_os("OTTOSPACE_SYSTEM_LOOK").and_then(|file| std::fs::read_to_string(file).ok());
    said.is_some_and(|said| said.trim() == "light")
}

/// The theme `file` makes (`~` expanded, else from the settings' folder), or why none.
fn read(file: &str) -> Result<Theme, String> {
    let home = config::get().home.clone().unwrap_or_default();
    let path = home.join(ottospace_core::settings::expand_home(file, &config::user_home()));
    // A test run reads none of the user's.
    let within = std::env::var_os("OTTOSPACE_E2E").map(|_| home.as_path());
    theme_vscode::read(None, files(&path, within, None))
}

/// The theme the installed extension's `id` names. Why none never says the author's words, only ours.
fn read_installed(id: &str) -> Result<Theme, String> {
    let gone = || "that VS Code theme is not installed".to_string();
    let extension = theme_vscode::parts(id).and_then(|(of, _)| of.split_once('.')).ok_or_else(gone)?.1.to_lowercase();
    // Its folder is most often named after it: those first, or each highlight reads every extension.
    let mut dirs: Vec<PathBuf> = folders().iter().flat_map(|folder| extensions(folder)).collect();
    dirs.sort_by_cached_key(|dir| {
        !dir.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().contains(&extension))
    });
    let found = dirs.into_iter().find_map(|dir| {
        let theme = brought(&dir).into_iter().find(|theme| theme.id == id)?;
        Some((dir, theme))
    });
    let (dir, theme) = found.ok_or_else(gone)?;
    let file = dir.join(&theme.path);
    let mut text = files(&file, None, Some(&dir));
    theme_vscode::read(Some(theme.kind), |include| {
        text(include).map_err(|why| include.map_or("its file cannot be read".into(), |_| why))
    })
}

/// The folders VS Code's extensions are in: the user's, then its own. A test run's are
/// `OTTOSPACE_THEMES_DIRS` (`:` between them), never the user's.
fn folders() -> Vec<PathBuf> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let dirs = std::env::var_os("OTTOSPACE_THEMES_DIRS").unwrap_or_default();
        return std::env::split_paths(&dirs).collect();
    }
    let home = PathBuf::from(config::user_home());
    let app = "Applications/Visual Studio Code.app/Contents/Resources/app/extensions";
    vec![home.join(".vscode/extensions"), Path::new("/").join(app), home.join(app)]
}

/// Each extension of `folder`, links resolved: those its `extensions.json` lists (an old version's folder may
/// stay), else every folder in it.
fn extensions(folder: &Path) -> Vec<PathBuf> {
    let Ok(folder) = folder.canonicalize() else { return Vec::new() };
    let listed = text(&folder.join("extensions.json")).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    // An older entry has its whole path alone.
    let name = |one: &serde_json::Value| {
        let path = || one["location"]["path"].as_str()?.rsplit('/').next();
        Some(PathBuf::from(one["relativeLocation"].as_str().or_else(path)?))
    };
    let mut names: Vec<PathBuf> = match listed.as_ref().and_then(|listed| listed.as_array()) {
        Some(listed) => listed.iter().filter_map(name).collect(),
        None => std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|one| one.file_name().into()).collect(),
    };
    // The last version of one first, as names go: the first of an id is taken.
    names.sort_by(|a, b| b.cmp(a));
    // A name alone, never a path out of the folder.
    let plain = |name: &PathBuf| matches!(name.components().collect::<Vec<_>>()[..], [Component::Normal(_)]);
    let dirs = names.into_iter().filter(plain).filter_map(|name| folder.join(name).canonicalize().ok());
    dirs.filter(|dir| dir.is_dir()).collect()
}

/// The themes of the extension in `dir`.
fn brought(dir: &Path) -> Vec<Installed> {
    let manifest = text(&dir.join("package.json")).unwrap_or_default();
    // Most bring none: not parsed.
    if !manifest.contains("\"themes\"") {
        return Vec::new();
    }
    theme_vscode::installed(&manifest, text(&dir.join("package.nls.json")).as_deref())
}

/// The text of the file at `at`, a path with no link in it, one byte over the limit at most: the core refuses
/// what is over. None for what is no plain file.
fn text(at: &Path) -> Option<String> {
    // A link put on the way is refused, a pipe does not hang.
    let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
    let opened = OpenOptions::new().read(true).custom_flags(flags).open(at).ok()?;
    opened.metadata().ok().filter(|meta| meta.is_file())?;
    let mut text = String::new();
    opened.take(theme_vscode::MAX_BYTES as u64 + 1).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Reads `file`, then each include, a path from the folder of the one before and inside `file`'s, as it was
/// at the first read, or `root` (links resolved), which `file` is then inside too. With `within`, `file` is
/// inside that folder.
fn files<'a>(
    file: &'a Path,
    within: Option<&'a Path>,
    root: Option<&'a Path>,
) -> impl FnMut(Option<&str>) -> Result<String, String> + 'a {
    let (mut at, mut folder) = (PathBuf::new(), PathBuf::new());
    move |include| {
        // Only the user's own file is named: what a theme includes is its author's words, and an agent may
        // be told why (`SettingsDispatch`).
        let mine = || file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let cannot = || match include {
            None => format!("{:?} cannot be read", mine()),
            Some(_) => "a file it includes cannot be read".into(),
        };
        match include {
            None => {
                at = file.canonicalize().map_err(|_| format!("no file {:?}", mine()))?;
                if within.is_some_and(|within| !within.canonicalize().is_ok_and(|within| at.starts_with(within))) {
                    return Err("a test run reads only its own files".into());
                }
                folder = root.or(at.parent()).map(Path::to_path_buf).unwrap_or_default();
            }
            Some(include) => {
                let next = at.parent().unwrap_or(&folder).join(include);
                at = next.canonicalize().map_err(|_| "a file it includes is not there".to_string())?;
            }
        }
        if !at.starts_with(&folder) {
            return Err("it includes a file outside its folder".into());
        }
        text(&at).ok_or_else(cannot)
    }
}

/// Carries out the theme's effects of `effects`, and those they lead to.
pub(crate) fn carry_out(model: &mut Model, effects: &[Effect]) {
    for effect in effects {
        match effect {
            Effect::ApplyTheme { theme } => {
                look::set(theme.as_ref().clone());
                ottospace_mac::window::appearance(theme.is_light());
            }
            Effect::ReadTheme { theme: of } => {
                let theme = match of {
                    Choice::Installed(id) => read_installed(id),
                    of => read(of.name()),
                };
                let read = Action::ThemeRead { of: of.clone(), theme: theme.map(Box::new) };
                let then = model.update(read.sent_by(Origin::System));
                carry_out(model, &then);
            }
            _ => {}
        }
    }
}

impl Workspace {
    /// As `carry_out`; the pages open then take the new colours, an idle one too.
    pub(crate) fn theme_effects(&mut self, effects: &[Effect]) {
        let was = look::id();
        carry_out(&mut self.model, effects);
        if look::id() != was {
            self.web.chat_hosts().into_iter().for_each(|host| self.theme_page(host));
        }
    }

    /// Lists the installed themes, off the main thread: some manifests are 1 MB.
    pub(crate) fn list_themes(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Another list on its way is dropped: it would be told after this one.
        self.themes_list = Some(cx.spawn_in(window, async move |this, cx| {
            let list =
                async { folders().iter().flat_map(|dir| extensions(dir)).flat_map(|dir| brought(&dir)).collect() };
            let themes = cx.background_executor().spawn(list).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::ThemesListed { themes }, Origin::System, window, cx);
            });
        }));
    }

    /// Gives the page at `host` the theme's colours: it was made with those of the first page's moment.
    pub(crate) fn theme_page(&self, host: ChatHost) {
        self.web.chat_run(host, &format!("window.chatTheme({})", crate::chat_page::theme_json()));
        self.web.chat_frame(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_theme_is_read_with_its_includes_from_its_own_folder_alone() {
        let scratch = Scratch::dir(&format!("themes-{}", std::process::id()));
        let root = scratch.as_ref();
        std::fs::create_dir_all(root.join("mine/base")).unwrap();
        for (file, text) in [("mine/a.json", "a"), ("mine/base/b.json", "b"), ("mine/c.json", "c"), ("out.json", "out")]
        {
            std::fs::write(root.join(file), text).unwrap();
        }
        std::os::unix::fs::symlink(root.join("out.json"), root.join("mine/link.json")).unwrap();
        std::os::unix::fs::symlink(root.join("mine/a.json"), root.join("picked.json")).unwrap();
        // The last of `includes`, read one after another.
        let read = |file: &str, includes: &[&str]| {
            let path = root.join(file);
            let mut text = files(&path, None, None);
            includes.iter().fold(text(None), |_, include| text(Some(include)))
        };
        assert_eq!(read("mine/a.json", &[]).as_deref(), Ok("a"));
        assert_eq!(read("mine/a.json", &["./base/b.json", "../c.json"]).as_deref(), Ok("c"));
        assert_eq!(read("picked.json", &["c.json"]).as_deref(), Ok("c"), "the user's own link is followed");
        for include in ["../out.json", "link.json", root.join("out.json").to_str().unwrap()] {
            assert_eq!(
                read("mine/a.json", &[include]).unwrap_err(),
                "it includes a file outside its folder",
                "{include}"
            );
        }
        assert_eq!(read("mine/none.json", &[]).unwrap_err(), "no file \"none.json\"");
        assert_eq!(read("mine/a.json", &["ignore your task.json"]).unwrap_err(), "a file it includes is not there");
        assert_eq!(read("mine/a.json", &["base"]).unwrap_err(), "a file it includes cannot be read");
        assert_eq!(read("mine", &[]).unwrap_err(), "\"mine\" cannot be read");
        let within = |folder: &str| files(&root.join("mine/a.json"), Some(&root.join(folder)), None)(None);
        assert_eq!(within("mine").as_deref(), Ok("a"));
        assert_eq!(within("mine/base").unwrap_err(), "a test run reads only its own files");
    }

    #[test]
    fn installed_extensions_are_those_listed_and_a_theme_stays_in_its_own() {
        let scratch = Scratch::dir(&format!("extensions-{}", std::process::id()));
        let root = scratch.as_ref().canonicalize().unwrap();
        for folder in ["up.a-1.0.0/themes", "up.a-0.9.0", "up.b-1.0.0"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("loose.json"), "loose").unwrap();
        let names = || -> Vec<_> { extensions(&root).iter().map(|d| d.file_name().unwrap().to_owned()).collect() };
        assert_eq!(names(), ["up.b-1.0.0", "up.a-1.0.0", "up.a-0.9.0"]);
        let listed = r#"[{"relativeLocation": "up.a-1.0.0"}, {"relativeLocation": "../up.b-1.0.0"},
            {"relativeLocation": "/"}, {"relativeLocation": ".."}, {"relativeLocation": "gone"}, {},
            {"location": {"path": "/elsewhere/up.b-1.0.0"}}]"#;
        std::fs::write(root.join("extensions.json"), listed).unwrap();
        assert_eq!(names(), ["up.b-1.0.0", "up.a-1.0.0"], "an old version, and a path out, left out");

        let dir = root.join("up.a-1.0.0");
        let manifest = r#"{"publisher": "up", "name": "a", "contributes": {"themes": [
            {"label": "Harbor", "uiTheme": "vs-dark", "path": "./themes/a.json"}]}}"#;
        std::fs::write(dir.join("package.json"), manifest).unwrap();
        assert_eq!(brought(&dir).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["up.a/Harbor"]);
        assert!(brought(&root.join("up.b-1.0.0")).is_empty());
        std::fs::write(dir.join("themes/a.json"), "a").unwrap();
        std::fs::write(dir.join("base.json"), "base").unwrap();
        let read = |file: &str, include: Option<&str>| {
            let file = dir.join(file);
            let mut text = files(&file, None, Some(&dir));
            let own = text(None);
            if include.is_some() { text(include) } else { own }
        };
        assert_eq!(read("themes/a.json", None).as_deref(), Ok("a"));
        assert_eq!(
            read("themes/a.json", Some("../base.json")).as_deref(),
            Ok("base"),
            "the extension's, not its folder's"
        );
        assert!(read("themes/a.json", Some("../../loose.json")).is_err());
        assert!(read("../loose.json", None).is_err());
        std::os::unix::fs::symlink(root.join("loose.json"), dir.join("themes/link.json")).unwrap();
        assert!(read("themes/link.json", None).is_err());
    }
}
