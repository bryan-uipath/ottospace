//! Taloplex's own file from a checkout (`ottospace_core::model::own_checkout`), in the shell: the text the user said yes
//! to is kept in `<home>/config-checkout/kept.json`, and that runs, never the checkout's as it is now; where they chose
//! each save, one that ran without an error is kept in its place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::model::config_ts::Step;
use ottospace_core::model::own_checkout::{Checkout, FAILED, FOLDER};
use ottospace_core::{Action, Effect, Origin};
use ottospace_routines::hash;
use serde::{Deserialize, Serialize};

use super::{BUILT_INS, For, Text};
use crate::Workspace;
use crate::config::{self, Stamp};

const KEPT: &str = "kept.json";
const MAIN: &str = "config.builtins.ts";
/// The files it may have beside it, which it imports: `<name>.builtins.ts`.
const OURS: &str = ".builtins.ts";
/// The most of all its files: ours have some 20 KB.
const MOST: usize = 400_000;

/// Its files by name, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Files(Vec<(String, String)>);

impl Files {
    fn read(checkout: &Path) -> Option<Self> {
        let dir = checkout.join(FOLDER);
        let read = |(name, _): (String, Stamp)| {
            let text = std::fs::read_to_string(dir.join(&name)).ok()?;
            Some((name, text))
        };
        let all = stamps(checkout).into_iter().map(read).collect::<Option<Vec<_>>>()?;
        let small = all.iter().map(|(_, text)| text.len()).sum::<usize>() <= MOST;
        (small && all.iter().any(|(name, _)| name == MAIN)).then_some(Self(all))
    }

    /// As JSON, for the main thread and for `hash`.
    pub(super) fn said(&self) -> String {
        serde_json::json!(self).to_string()
    }

    fn hash(&self) -> String {
        hash(&self.said())
    }

    pub(super) fn text(&self) -> Text {
        let (main, beside) = self.0.iter().cloned().partition::<Vec<_>, _>(|(name, _)| name == MAIN);
        Text { main: main.into_iter().map(|(_, text)| text).collect(), beside }
    }
}

/// Each of its files that is small and plain, as it was last written.
fn stamps(checkout: &Path) -> Vec<(String, Stamp)> {
    let Ok(dir) = std::fs::read_dir(checkout.join(FOLDER)) else { return Vec::new() };
    let of = |entry: std::fs::DirEntry| {
        let name = entry.file_name().into_string().ok().filter(|name| name.ends_with(OURS))?;
        Some((name, config::stamp(&entry.path())?))
    };
    let mut all: Vec<_> = dir.flatten().filter_map(of).collect();
    all.sort();
    all
}

#[derive(Serialize, Deserialize)]
struct Kept {
    folder: String,
    each_save: bool,
    files: Files,
}

impl Kept {
    fn of(home: &Path) -> Option<Self> {
        let file = folder(home).join(KEPT);
        config::stamp(&file)?;
        serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
    }

    fn keep(&self, home: &Path) -> Result<(), String> {
        let text = serde_json::json!(self).to_string();
        config::write_private(&folder(home), KEPT, text.as_bytes())
            .map_err(|err| format!("the checkout's built-ins are not kept: {err}"))
    }
}

fn folder(home: &Path) -> PathBuf {
    home.join("config-checkout")
}

/// The files of the hash `asked`: those kept, or the checkout's as saved since.
pub(super) fn asked(home: &Path, asked: &str) -> Option<Files> {
    let kept = Kept::of(home)?;
    let is = |files: &Files| files.hash() == asked;
    Some(kept.files).filter(is).or_else(|| Files::read(Path::new(&kept.folder)).filter(is))
}

/// What runs as ours now; none: the app's own. The live process reads it from its thread.
#[derive(Clone, Default)]
pub(crate) struct Ours(Arc<Mutex<Option<Files>>>);

impl Ours {
    fn set(&self, files: Option<Files>) {
        *self.0.lock().unwrap_or_else(|held| held.into_inner()) = files;
    }

    fn files(&self) -> Option<Files> {
        self.0.lock().unwrap_or_else(|held| held.into_inner()).clone()
    }

    /// The text, and the folder of its store: a checkout's touches none of the app's own.
    pub(super) fn now(&self) -> (Text, &'static str) {
        match self.files() {
            Some(files) => (files.text(), "config-checkout-data"),
            None => (BUILT_INS.into(), "config-builtins-data"),
        }
    }

    /// Another text is another file to the live process.
    pub(crate) fn hash(&self) -> String {
        self.files().map(|files| files.hash()).unwrap_or_default()
    }
}

/// What was kept, and the checkout's files.
type Look = (Option<Stamp>, Vec<(String, Stamp)>);

#[derive(Default)]
pub(crate) struct Watch {
    folder: Option<PathBuf>,
    looked: Look,
    /// As last read into the core; none: to be read again.
    pub(super) read: Option<Look>,
}

impl Watch {
    fn look(&self, home: &Path) -> Look {
        (config::stamp(&folder(home).join(KEPT)), self.folder.as_deref().map(stamps).unwrap_or_default())
    }

    /// The checkout's files are others than as last read: not known yet.
    pub(super) fn saved_since(&self) -> bool {
        config::settings_dir().is_some_and(|home| self.read.as_ref() != Some(&self.look(&home)))
    }
}

impl Workspace {
    /// The checkout turned on to the core, as it or what is kept of it changed.
    pub(super) fn sync_checkout(&mut self, home: &Path, window: &Window, cx: &mut Context<Self>) {
        let watch = &mut self.config_ts.checkout;
        let now = watch.look(home);
        // A file an editor is still writing is not read: it must hold for one look.
        if std::mem::replace(&mut watch.looked, now.clone()) != now || watch.read.as_ref() == Some(&now) {
            return;
        }
        let saved = watch.read.as_ref().is_some_and(|last| last.1 != now.1);
        let kept = Kept::of(home);
        watch.folder = kept.as_ref().map(|kept| kept.folder.clone().into());
        // Before its files are read, and with those of a checkout only just known: else the next look finds a save.
        watch.looked = watch.look(home);
        watch.read = Some(watch.looked.clone());
        let checkout = kept.map(|Kept { folder, each_save, files }| Checkout {
            now: Files::read(Path::new(&folder)).map(|files| files.hash()),
            on: files.hash(),
            folder,
            each_save,
        });
        self.dispatch(Action::ConfigTs(Step::CheckoutRead { checkout, saved }), Origin::System, window, cx);
        cx.notify();
    }

    /// The flag changed: the checkout's are read again, and with it off the app's own run at once.
    pub(crate) fn checkout_flag(&mut self) {
        self.config_ts.checkout.read = None;
        let off = !self.model.features.on(Feature::ConfigTs);
        if let Some(home) = config::settings_dir()
            && off
            && self.config_ts.ours.files().is_some()
        {
            self.config_ts.ours.set(None);
            self.run_config_ts(home, For::BuiltIns(None));
        }
    }

    /// Asks whether to run the built-ins of the checkout the workspace is in.
    pub(crate) fn checkout_ask(&mut self, window: &Window, cx: &mut Context<Self>) {
        let at = self.model.workspace_folder().map(PathBuf::from);
        let found = at.iter().flat_map(|at| at.ancestors()).find(|dir| dir.join(FOLDER).join(MAIN).is_file());
        let files = found.map(|dir| (dir, Files::read(dir)));
        let (dir, files) = match files {
            Some((dir, Some(files))) => (dir.to_string_lossy().into_owned(), files),
            Some(_) => {
                self.error = Some(format!("{FOLDER}/{MAIN} cannot be read, or it and its files are over 400 KB"));
                return cx.notify();
            }
            None => {
                self.error = Some("This workspace is not in a checkout of Taloplex: go to one and ask again".into());
                return cx.notify();
            }
        };
        let ask = Step::CheckoutAsk { folder: dir, hash: files.hash() };
        self.dispatch(Action::ConfigTs(ask), self.input, window, cx);
    }

    pub(super) fn checkout_effect(&mut self, home: &Path, effect: &Effect) {
        self.config_ts.failed.retain(|(of, _)| of.as_deref() != Some(FAILED));
        let done = match effect {
            Effect::ConfigTsCheckoutOn { folder, hash, each_save } => {
                let files = Files::read(Path::new(folder)).filter(|files| files.hash() == *hash);
                let files = files.ok_or("the checkout's built-ins changed meanwhile: ask again".to_string());
                files.and_then(|files| Kept { folder: folder.clone(), each_save: *each_save, files }.keep(home))
            }
            Effect::ConfigTsCheckoutOff => config::removed(std::fs::remove_file(folder(home).join(KEPT)))
                .map_err(|err| format!("the checkout's built-ins could not be turned off: {err}")),
            Effect::ConfigTsCheckoutRun { hash } => {
                return self.run_config_ts(home.into(), For::BuiltIns(hash.clone()));
            }
            Effect::ConfigTsCheckoutRuns { hash } => {
                // What ran, not the files as they are by now.
                let ran = hash.as_ref().and_then(|_| serde_json::from_str::<Files>(&self.config_ts.saved).ok());
                self.config_ts.ours.set(ran.clone());
                match ran.zip(Kept::of(home)) {
                    Some((files, kept)) if kept.files != files => Kept { files, ..kept }.keep(home),
                    _ => return,
                }
            }
            _ => return,
        };
        // Told again at the next look, whichever way it went.
        self.config_ts.checkout.read = None;
        if let Err(why) = done {
            self.error = Some(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn what_is_kept_runs_until_what_was_saved_since_is_asked_for() {
        let home = Scratch::dir(&format!("ottospace-config-checkout-{}", std::process::id()));
        let checkout = home.join("code");
        let put = |name: &str, text: &str| {
            config::write_private(&checkout.join(FOLDER), name, text.as_bytes()).unwrap();
        };
        assert!(Files::read(&checkout).is_none());
        put("projects.builtins.ts", "// projects");
        assert!(Files::read(&checkout).is_none(), "the one that imports it is not there");
        put(MAIN, "one()");
        put("host.ts", "// not one of them");
        let one = Files::read(&checkout).unwrap();
        let text = one.text();
        assert_eq!((text.main.as_str(), text.beside.len()), ("one()", 1));
        let folder = checkout.to_string_lossy().into_owned();
        Kept { folder, each_save: false, files: one.clone() }.keep(&home).unwrap();
        put("projects.builtins.ts", "// saved");
        let two = Files::read(&checkout).unwrap();
        assert!(one.hash() != two.hash(), "one it imports counts");
        assert!(asked(&home, &one.hash()) == Some(one) && asked(&home, &two.hash()) == Some(two));
        assert!(asked(&home, "other").is_none());
    }

    #[test]
    fn this_checkouts_run_as_the_apps_own() {
        let Ok(bun) = crate::config_ts::bun() else { return eprintln!("skipped: no bun") };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
        let count = |text: Text| {
            let all = crate::config_ts::run(&bun, text, None, None).unwrap();
            (all.commands.len(), all.sections.len(), all.statuses.len())
        };
        assert_eq!(count(Files::read(root).unwrap().text()), count(BUILT_INS.into()));
    }
}
