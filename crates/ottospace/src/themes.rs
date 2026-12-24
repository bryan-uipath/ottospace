//! Carries out the theme's effects: reads a VS Code theme's file (untrusted) for the core, and draws with
//! what the core made of it. Design: `docs/ai/theming.md`, section 6.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use ottospace_core::model::Model;
use ottospace_core::{Action, Effect, Origin};

use crate::web::ChatHost;
use crate::{Workspace, config, look};

/// The theme's file `file` (`~` expanded, else from the settings' folder), or the last of `includes`, each
/// a path from the one before's folder and inside `file`'s: its text, or why not.
fn read(file: &str, includes: &[String]) -> Result<String, String> {
    let home = config::get().home.clone().unwrap_or_default();
    read_from(&home.join(ottospace_core::settings::expand_home(file, &config::user_home())), includes)
}

fn read_from(file: &Path, includes: &[String]) -> Result<String, String> {
    // Only the user's own file is named: what a theme includes is its author's words, and an agent may
    // be told why (`SettingsDispatch`).
    let mine = || file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut at = file.canonicalize().map_err(|_| format!("no file {:?}", mine()))?;
    let folder = at.parent().map(Path::to_path_buf).unwrap_or_default();
    for include in includes {
        let next = at.parent().unwrap_or(&folder).join(include);
        at = next.canonicalize().map_err(|_| "a file it includes is not there".to_string())?;
        if !at.starts_with(&folder) {
            return Err("it includes a file outside its folder".into());
        }
    }
    let most = ottospace_core::theme_vscode::MAX_BYTES as u64;
    // Its links are resolved above: one put on the way since is refused, a pipe does not hang.
    let flags = libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK;
    let cannot = || match includes {
        [] => format!("{:?} cannot be read", mine()),
        _ => "a file it includes cannot be read".into(),
    };
    let opened = OpenOptions::new().read(true).custom_flags(flags).open(&at).map_err(|_| cannot())?;
    if !opened.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(cannot());
    }
    let mut text = String::new();
    // One byte more: the core refuses what is over.
    opened.take(most + 1).read_to_string(&mut text).map_err(|_| cannot())?;
    Ok(text)
}

/// Carries out the theme's effects of `effects`, and those they lead to. Whether the theme changed.
pub(crate) fn carry_out(model: &mut Model, effects: &[Effect]) -> bool {
    let mut changed = false;
    for effect in effects {
        match effect {
            Effect::ApplyTheme { theme } => {
                look::set(theme.as_ref().clone());
                changed = true;
            }
            Effect::ReadThemeFile { file, includes } => {
                let (file, includes) = (file.clone(), includes.clone());
                let text = read(&file, &includes);
                let then = model.update(Action::ThemeRead { file, includes, text }.sent_by(Origin::System));
                changed |= carry_out(model, &then);
            }
            _ => {}
        }
    }
    changed
}

impl Workspace {
    /// As `carry_out`; the pages open then take the new colours, an idle one too.
    pub(crate) fn theme_effects(&mut self, effects: &[Effect]) {
        if carry_out(&mut self.model, effects) {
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
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_theme_is_read_with_its_includes_from_its_own_folder_alone() {
        struct Gone(PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let gone = Gone(std::env::temp_dir().join(format!("ottospace-themes-{}", std::process::id())));
        let root = &gone.0;
        std::fs::create_dir_all(root.join("mine/base")).unwrap();
        for (file, text) in [("mine/a.json", "a"), ("mine/base/b.json", "b"), ("mine/c.json", "c"), ("out.json", "out")]
        {
            std::fs::write(root.join(file), text).unwrap();
        }
        std::os::unix::fs::symlink(root.join("out.json"), root.join("mine/link.json")).unwrap();
        std::os::unix::fs::symlink(root.join("mine/a.json"), root.join("picked.json")).unwrap();
        let read = |file: &str, includes: &[&str]| {
            read_from(&root.join(file), &includes.iter().map(|s| s.to_string()).collect::<Vec<_>>())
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
    }
}
