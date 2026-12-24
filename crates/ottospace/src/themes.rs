//! Carries out the theme's effects: reads a VS Code theme's file (untrusted) for the core, and draws with
//! what the core made of it. Design: `docs/ai/theming.md`, section 6.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use ottospace_core::model::Model;
use ottospace_core::theme::Theme;
use ottospace_core::{Action, Effect, Origin, theme_vscode};

use crate::web::ChatHost;
use crate::{Workspace, config, look};

// The palette's and the app menu's Color Theme….
gpui::actions!(ottospace, [ShowThemes]);

/// The theme `file` makes (`~` expanded, else from the settings' folder), or why none.
fn read(file: &str) -> Result<Theme, String> {
    let home = config::get().home.clone().unwrap_or_default();
    let path = home.join(ottospace_core::settings::expand_home(file, &config::user_home()));
    // A test run reads none of the user's.
    let within = std::env::var_os("OTTOSPACE_E2E").map(|_| home.as_path());
    theme_vscode::read(files(&path, within))
}

/// Reads `file`, then each include, a path from the folder of the one before and inside `file`'s, as it was
/// at the first read. With `within`, `file` is inside that folder.
fn files<'a>(file: &'a Path, within: Option<&'a Path>) -> impl FnMut(Option<&str>) -> Result<String, String> + 'a {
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
                folder = at.parent().map(Path::to_path_buf).unwrap_or_default();
            }
            Some(include) => {
                let next = at.parent().unwrap_or(&folder).join(include);
                at = next.canonicalize().map_err(|_| "a file it includes is not there".to_string())?;
                if !at.starts_with(&folder) {
                    return Err("it includes a file outside its folder".into());
                }
            }
        }
        // Its links are resolved above: one put on the way since is refused, a pipe does not hang.
        let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
        let opened = OpenOptions::new().read(true).custom_flags(flags).open(&at).map_err(|_| cannot())?;
        if !opened.metadata().is_ok_and(|meta| meta.is_file()) {
            return Err(cannot());
        }
        let mut text = String::new();
        // One byte more: the core refuses what is over.
        let most = theme_vscode::MAX_BYTES as u64 + 1;
        opened.take(most).read_to_string(&mut text).map_err(|_| cannot())?;
        Ok(text)
    }
}

/// Carries out the theme's effects of `effects`, and those they lead to.
pub(crate) fn carry_out(model: &mut Model, effects: &[Effect]) {
    for effect in effects {
        match effect {
            Effect::ApplyTheme { theme } => look::set(theme.as_ref().clone()),
            Effect::ReadThemeFile { file } => {
                let theme = read(file).map(Box::new);
                let then = model.update(Action::ThemeRead { file: file.clone(), theme }.sent_by(Origin::System));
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
        let scratch = Scratch::dir("themes");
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
            let mut text = files(&path, None);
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
        let within = |folder: &str| files(&root.join("mine/a.json"), Some(&root.join(folder)))(None);
        assert_eq!(within("mine").as_deref(), Ok("a"));
        assert_eq!(within("mine/base").unwrap_err(), "a test run reads only its own files");
    }
}
