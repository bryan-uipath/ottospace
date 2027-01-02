//! A repository's own `.ottospace/config.ts`, for the city layers it gives: looked at while a city of it is on show, and run
//! in the box alone (`boxed.rs`), at each save and pull, with no question: it reaches nothing.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

/// A file's stamp: none, it has none.
type At = Option<Stamp>;

#[derive(Default)]
pub(super) struct Looks {
    /// By the repository's folder: its file at the last look, and as last read into the core.
    files: BTreeMap<String, (Option<At>, Option<At>)>,
    /// A look that goes on, off the main thread: a disk may be slow.
    looking: Option<Receiver<Vec<Seen>>>,
}

/// A repository, its file's stamp, and once that held for two looks the text's hash, if there is a text.
type Seen = (String, At, Option<Option<String>>);

fn seen(home: &Path, repo: String, (looked, read): (Option<At>, Option<At>)) -> Seen {
    let file = boxed::file(Path::new(&repo), home);
    // One that is there and no text (too large) is a save that fails, not a file that went.
    let now = file.as_deref().map(|file| config::stamp(file).unwrap_or((std::time::UNIX_EPOCH, 0)));
    // An editor may still be writing it, as the user's own.
    let held = looked == Some(now) && read != Some(now);
    (repo, now, held.then(|| Some(text(file?.parent()?).map_or_else(|| "unread".into(), |text| hash(&text)))))
}

/// The text of the file of `repo`, if it still is that of `asked`.
fn now(home: &Path, repo: &str, asked: &str) -> Result<String, String> {
    let file = boxed::file(Path::new(repo), home).ok_or("it is gone")?;
    let text = file.parent().and_then(text).ok_or("it is not a text file of 1 MB or less")?;
    if hash(&text) == asked { Ok(text) } else { Err("it changed meanwhile".into()) }
}

/// The folder of what the repository at `repo` keeps: by its `.git`, which its worktrees share, and not by its path alone,
/// where another may be cloned later.
fn kept_of(repo: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let git = ottospace_sessions::git::common_dir(repo)?;
    let at = std::fs::metadata(&git).ok()?;
    let made = at.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(hash(&format!("{}\n{}\n{made}", git.display(), at.ino())))
}

impl Workspace {
    pub(super) fn sync_repo_configs(&mut self, home: &Path, window: &Window, cx: &mut Context<Self>) {
        let on_show = self.city.on_show().filter_map(|dir| self.model.layers_repo(dir));
        let on_show: BTreeSet<String> = on_show.map(|repo| repo.path.clone()).collect();
        let looks = &mut self.config_ts.repos;
        // Back on show, it is heard of again: the core runs no text twice.
        looks.files.retain(|repo, _| on_show.contains(repo));
        for repo in on_show {
            looks.files.entry(repo).or_default();
        }
        let mut steps = Vec::new();
        if let Some(looking) = &looks.looking {
            let all = match looking.try_recv() {
                Ok(all) => all,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => Vec::new(),
            };
            looks.looking = None;
            for (repo, now, hash) in all {
                let Some(file) = looks.files.get_mut(&repo) else { continue };
                file.0 = Some(now);
                if let Some(hash) = hash {
                    file.1 = Some(now);
                    steps.push(Step::RepoRead { repo, hash });
                }
            }
        }
        if !looks.files.is_empty() {
            let (tx, rx) = channel();
            let (home, files) = (home.to_path_buf(), looks.files.clone());
            looks.looking = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(files.into_iter().map(|(repo, at)| seen(&home, repo, at)).collect());
            });
        }
        for step in steps {
            self.dispatch(Action::ConfigTs(step), Origin::System, window, cx);
            cx.notify();
        }
    }

    /// Runs the own file of `repo`, if it still is that of `asked`, for the layers it gives.
    pub(super) fn run_repo_config(&mut self, home: PathBuf, repo: String, asked: String) {
        self.run_boxed(move |stop| {
            let said = now(&home, &repo, &asked).and_then(|text| boxed::run(&bun()?, &text, stop));
            Step::RepoRan { repo, hash: asked, said: said.map(|all| all.layers) }
        });
    }

    /// Reads its layer `title` for the checkout at `folder`, its button `action` pressed before.
    pub(super) fn run_repo_pins(
        &mut self,
        home: PathBuf,
        (repo, asked): (String, String),
        (title, folder, action): (String, String, Option<String>),
        ask: u64,
    ) {
        let name = self.model.layers_repo(&folder).map(|repo| repo.name.clone()).unwrap_or_default();
        self.run_boxed(move |stop| {
            let read = || {
                let text = now(&home, &repo, &asked)?;
                // Another repository may be where its worktree was.
                let git = |folder: &str| ottospace_sessions::git::common_dir(Path::new(folder));
                if git(&folder) != git(&repo) {
                    return Err("this folder is no checkout of its repository any more".into());
                }
                let data = kept_of(Path::new(&repo)).map(|name| home.join("config-repos-data").join(name));
                let reach = boxed::Reach { data, checkout: Checkout::at(&folder) };
                let of = boxed::Pins { title: &title, repo: [&folder, &name], action: action.as_deref() };
                boxed::pins(&bun()?, &text, of, reach, stop)
            };
            Step::LayerPins { ask, now: crate::now_ms(), said: read() }
        });
    }

    fn run_boxed(&mut self, run: impl FnOnce(&dyn Fn() -> bool) -> Step + Send + 'static) {
        let (tx, quits) = (self.config_ts.ran.0.clone(), self.config_ts.quits.clone());
        self.config_ts.runs.retain(|run| !run.is_finished());
        self.config_ts.runs.push(std::thread::spawn(move || {
            let _ = tx.send((run(&|| quits.load(Relaxed)), String::new()));
            ottospace_mac::wake::post();
        }));
    }
}
