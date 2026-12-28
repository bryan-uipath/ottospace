//! A repository the user chose, cloned with their gh (`Effect::Clone`) on a thread of its own:
//! a fixed argv, no shell, no prompt, no hook, into a hidden staging folder this clone makes and
//! only that one removes, then renamed into place, never over anything there. What the clone
//! means and what is said of it are the core's (`ottospace_core::clone`).

use std::collections::HashMap;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{Context, KeyDownEvent, Window, div, prelude::*, px};
use ottospace_core::clone::{Dialog, Failure, Provider, Remote, STAGING, Standing, after_gh};
use ottospace_core::hosts::Gh;
use ottospace_core::keys::FilterKey;
use ottospace_core::repos::Repo;
use ottospace_core::{Action, Origin, theme};

use crate::look::rgb;
use crate::{Workspace, dialog};

/// The longest a clone may run before it is stopped as a failure.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How often gh's last line is passed on, at most.
const LINE_EVERY: Duration = Duration::from_millis(200);
/// How much of gh's error output is kept for the failure.
const MOST_SAID: usize = 4096;

/// What a clone says: its last line, or its end (the folder it made, or why not).
pub enum News {
    Line {
        id: u64,
        line: String,
    },
    Done {
        id: u64,
        result: Result<String, Failure>,
    },
    /// This Mac's repositories on GitHub, for a machine's list.
    Offers(Vec<Remote>),
}

/// What a provider runs to clone a repository: a second provider (GitLab, a plain URL) is a
/// second one of these, its variant in `Provider`.
trait Source {
    /// The argv that clones `remote` into `dest`, an empty folder this clone made.
    fn clone_argv(&self, gh: &Path, remote: &Remote, dest: &Path) -> Command;
}

struct GitHub;

impl Source for GitHub {
    /// `gh repo clone <owner>/<name> <dest> -- --progress --no-recurse-submodules`: both
    /// positionals checked (no `-` first, `dest` absolute); after `--` only git's flags.
    fn clone_argv(&self, gh: &Path, remote: &Remote, dest: &Path) -> Command {
        let mut command = crate::prs::command(gh);
        command.args(["repo", "clone"]).arg(remote.slug()).arg(dest);
        command.args(["--", "--progress", "--no-recurse-submodules"]);
        command
    }
}

fn source(provider: Provider) -> &'static dyn Source {
    match provider {
        Provider::GitHub => &GitHub,
    }
}

/// The clones on their way, each with its stop flag, and their news.
pub struct Cloner {
    news_in: Sender<News>,
    pub news: Receiver<News>,
    stops: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

/// Where the checkout at `path` comes from, on GitHub.
pub(crate) fn origin_of(path: &str) -> Option<Remote> {
    // A linked worktree's is its main repository's.
    let main = crate::repos::repository_of(Path::new(path))?;
    let config = crate::repos::small_text(&main.join(".git/config"), 64 * 1024)?;
    ottospace_core::clone::parse(ottospace_core::prs::origin(&config)?)
}

impl Cloner {
    pub fn new() -> Self {
        let (news_in, news) = channel();
        Self { news_in, news, stops: Arc::default() }
    }

    /// Reads where each listed repository comes from; those on GitHub are offered for a machine. Listed
    /// anew: the model's list may be older while no view shows it.
    pub fn offer(&self) {
        let news = self.news_in.clone();
        std::thread::spawn(move || {
            let origin = |repo: Repo| origin_of(&repo.path);
            let _ = news.send(News::Offers(crate::repos::scan().into_iter().filter_map(origin).collect()));
            ottospace_mac::wake::post();
        });
    }

    /// Starts clone `id` of `remote` into `staging`, then `dest`, on a thread of its own.
    pub fn start(&self, id: u64, provider: Provider, remote: Remote, staging: String, dest: String, make_dir: bool) {
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut stops) = self.stops.lock() {
            stops.insert(id, stop.clone());
        }
        let (news, stops) = (self.news_in.clone(), self.stops.clone());
        std::thread::spawn(move || {
            let line = |line: String| drop(news.send(News::Line { id, line }));
            let paths = (Path::new(&staging), Path::new(&dest));
            let result = run(source(provider), &remote, paths, make_dir, &stop, line);
            if let Ok(mut stops) = stops.lock() {
                stops.remove(&id);
            }
            let _ = news.send(News::Done { id, result: result.map(|()| dest) });
            ottospace_mac::wake::post();
        });
    }

    /// The user's Esc: clone `id` stops, and its staging folder goes.
    pub fn cancel(&self, id: u64) {
        if let Some(stop) = self.stops.lock().ok().and_then(|stops| stops.get(&id).cloned()) {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Which folder this clone made: its device and inode, so only that one is ever removed.
type Made = (u64, u64);

/// One clone: the checks, the staging folder, gh, the rename. Nothing is made before the checks
/// pass; the staging folder goes again unless it was renamed to `dest`.
fn run(
    source: &dyn Source,
    remote: &Remote,
    (staging, dest): (&Path, &Path),
    make_dir: bool,
    stop: &AtomicBool,
    line: impl Fn(String),
) -> Result<(), Failure> {
    let dir = dest.parent().filter(|dir| dir.is_absolute()).ok_or(Failure::DirMissing)?;
    // The core checked the name; checked again at the door: one plain name inside `dir`, staged beside it.
    let beside = staging.parent() == Some(dir)
        && staging.file_name().and_then(|name| name.to_str()) == Some(&format!("{STAGING}{}", remote.name));
    if dest.file_name().and_then(|name| name.to_str()) != Some(remote.name.as_str()) || !dest.is_absolute() || !beside {
        return Err(Failure::Said("the destination is not one name inside clone_dir".into()));
    }
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(Failure::Said(format!("{} is not a folder", dir.display()))),
        Err(_) if make_dir => {
            std::fs::create_dir_all(dir).map_err(|err| Failure::Said(format!("{}: {err}", dir.display())))?
        }
        Err(_) => return Err(Failure::DirMissing),
    }
    // Anything there, a link too, even to nowhere: refused before any process runs.
    if std::fs::symlink_metadata(dest).is_ok() {
        return Err(Failure::Exists);
    }
    let gh = crate::prs::gh().map_err(|why| match why {
        crate::prs::NO_GH => Failure::NoGh,
        why => Failure::Said(why.into()),
    })?;
    staged(source, &gh, remote, (staging, dest), stop, line)
}

/// The clone proper: into a fresh staging folder, then renamed to `dest`.
fn staged(
    source: &dyn Source,
    gh: &Path,
    remote: &Remote,
    (staging, dest): (&Path, &Path),
    stop: &AtomicBool,
    line: impl Fn(String),
) -> Result<(), Failure> {
    clear_stale(staging)?;
    let made = make(staging)?;
    let gh = clone(source, gh, remote, staging, stop, line);
    // Only the folder this clone made, with a repository in it, is moved into place.
    let has_repo = is_made(staging, made) && staging.join(".git").is_dir();
    let result = after_gh(gh, stop.load(Ordering::Relaxed), has_repo).and_then(|()| rename_new(staging, dest));
    if result.is_err() {
        remove_made(staging, made);
    }
    result
}

/// A crashed run's staging folder goes before this one is made; anything else of that name (a
/// link, a file) is not ours: refused, left.
fn clear_stale(staging: &Path) -> Result<(), Failure> {
    let said = |err: std::io::Error| Failure::Said(format!("{}: {err}", staging.display()));
    match std::fs::symlink_metadata(staging) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(staging).map_err(said),
        Ok(_) => Err(Failure::Said(format!("{} is in the way", staging.display()))),
        Err(err) => Err(said(err)),
    }
}

/// Makes `path`, empty, atomically: one made meanwhile by anything else is refused, never cloned into.
fn make(path: &Path) -> Result<Made, Failure> {
    std::fs::create_dir(path).map_err(|err| Failure::Said(format!("{}: {err}", path.display())))?;
    let meta = std::fs::symlink_metadata(path).map_err(|err| Failure::Said(err.to_string()))?;
    Ok((meta.dev(), meta.ino()))
}

/// Renames `from` to `to` in one step, never over anything at `to` (`RENAME_EXCL`): `Exists` if
/// something came there meanwhile.
fn rename_new(from: &Path, to: &Path) -> Result<(), Failure> {
    match crate::worktree::rename_new(from, to) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(Failure::Exists),
        Err(err) => Err(Failure::Said(format!("moving the clone into place: {err}"))),
    }
}

/// Removes `dest` only if it is still the folder this clone made: not a link, the same inode.
fn remove_made(dest: &Path, made: Made) {
    if is_made(dest, made) {
        let _ = std::fs::remove_dir_all(dest);
    }
}

/// Whether `path` is still the folder this clone made: not a link, the same inode.
fn is_made(path: &Path, made: Made) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == made)
}

/// gh, run to its end in a process group of its own (so a stop ends git too), its error output
/// read line by line: `\r` ends git's progress lines.
fn clone(
    source: &dyn Source,
    gh: &Path,
    remote: &Remote,
    dest: &Path,
    stop: &AtomicBool,
    line: impl Fn(String),
) -> Result<(), Failure> {
    let mut command = source.clone_argv(gh, remote, dest);
    // No prompt, no other repository, no hook of the user's or the clone's: for this run only,
    // never written into the new repository's config.
    command.env("GIT_TERMINAL_PROMPT", "0").env("GIT_CONFIG_COUNT", "1");
    command.env("GIT_CONFIG_KEY_0", "core.hooksPath").env("GIT_CONFIG_VALUE_0", "/dev/null");
    for name in ottospace_core::clone::GIT_PLACES {
        command.env_remove(name);
    }
    command.current_dir(dest).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn().map_err(|err| Failure::Said(format!("gh: {err}")))?;
    let said = Arc::new(Mutex::new(String::new()));
    let reader = child.stderr.take().map(|mut pipe| {
        let said = said.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 1024];
            while let Ok(n @ 1..) = pipe.read(&mut buf) {
                if let Ok(mut said) = said.lock() {
                    said.push_str(&String::from_utf8_lossy(&buf[..n]));
                    let cut = said.len().saturating_sub(MOST_SAID);
                    let cut = (cut..said.len()).find(|at| said.is_char_boundary(*at)).unwrap_or(said.len());
                    said.drain(..cut);
                }
            }
        })
    });
    let (start, mut shown) = (Instant::now(), Instant::now());
    let pid = child.id() as i32;
    let status = loop {
        if stop.load(Ordering::Relaxed) || start.elapsed() > TIMEOUT {
            // The group: gh and the git it started.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
            let _ = child.wait();
            let _ = reader.map(std::thread::JoinHandle::join);
            return Err(if stop.load(Ordering::Relaxed) {
                Failure::Cancelled
            } else {
                Failure::Said("the clone took longer than 30 minutes".into())
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(err) => return Err(Failure::Said(format!("gh: {err}"))),
        }
        if shown.elapsed() >= LINE_EVERY {
            shown = Instant::now();
            let last = said.lock().ok().and_then(|said| last_line(&said));
            if let Some(last) = last {
                line(last);
                ottospace_mac::wake::post();
            }
        }
    };
    let _ = reader.map(std::thread::JoinHandle::join);
    let said = said.lock().map(|said| said.clone()).unwrap_or_default();
    if status.success() { Ok(()) } else { Err(Failure::Said(said)) }
}

/// The last line git or gh wrote, by `\r` or `\n`.
fn last_line(said: &str) -> Option<String> {
    said.split(['\r', '\n']).map(str::trim).rfind(|line| !line.is_empty()).map(str::to_string)
}

impl Workspace {
    /// News of the clones, to the core as the shell's: a made one is read and listed as Local's
    /// add is (`change_repos`).
    pub(crate) fn take_clones(&mut self, window: &Window, cx: &mut Context<Self>) {
        let news: Vec<News> = self.cloner.news.try_iter().collect();
        for news in news {
            match news {
                News::Offers(remotes) => {
                    drop(self.dispatch(Action::HostOffers { remotes }, Origin::System, window, cx))
                }
                News::Line { id, line } => {
                    drop(self.dispatch(Action::CloneProgress { id, line }, Origin::System, window, cx))
                }
                News::Done { id, result: Ok(dest) } => {
                    let found = crate::repos::found_in(Path::new(&dest));
                    self.change_repos(Action::CloneDone { id, result: Ok(found) }, Origin::System, window, cx);
                }
                News::Done { id, result: Err(failure) } => {
                    drop(self.dispatch(Action::CloneDone { id, result: Err(failure) }, Origin::System, window, cx))
                }
            }
            cx.notify();
        }
    }

    /// A key while the dialog is open: Esc closes it (and stops a clone on its way), ↵ clones the
    /// row the keys are on, ↑↓ move; the rest types.
    pub(crate) fn clone_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let action = |key| match key {
            FilterKey::Close => Action::CloneClose { cancel: true },
            FilterKey::Choose => Action::CloneChoose { index: None },
            FilterKey::Move(delta) => Action::CloneMove { delta },
        };
        self.filtered_list_key(event, action, window, cx);
    }

    /// The dialog: the line, the repository it names, where it goes in full, what it says, and
    /// gh's last line while it clones. A click outside hides it; a clone on its way goes on.
    pub(crate) fn render_clone(&self, dialog: &Dialog, cx: &mut Context<Self>) -> impl IntoElement {
        // The row the keys are on comes into view when it or the line changes.
        thread_local!(static SHOWN: std::cell::RefCell<Option<(String, usize)>> = const { std::cell::RefCell::new(None) });
        let now = Some((dialog.query.text().to_string(), dialog.selected));
        if SHOWN.replace(now.clone()) != now {
            match dialog.selected {
                0 => self.bars.step("clone", ottospace_core::scrollbar::Step::Top),
                at => self.bars.scroll_to_item("clone", at),
            }
        }
        let mut rows = Vec::new();
        for (i, (remote, standing)) in self.model.clone_rows().into_iter().enumerate() {
            let (mark, color) = match standing {
                Standing::New => ("", theme::MUTED),
                Standing::Waiting => ("next · ↵ takes it off", theme::MUTED),
                Standing::Cloning => ("◌ cloning…", theme::TEXT),
                Standing::There => ("✓ there", theme::MUTED),
            };
            let row = dialog::filter_row(("clone", i), i == dialog.selected)
                .child(crate::cut_text(remote.slug()).flex_1())
                .child(div().flex_none().text_xs().text_color(rgb(color)).child(mark))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::CloneChoose { index: Some(i) }, this.input, window, cx);
                }));
            rows.push(row.into_any_element());
        }
        let header = div()
            .h(px(40.))
            .child(div().flex_none().text_xs().text_color(rgb(theme::COMMAND)).child(match dialog.on {
                Some(_) => "Add repo",
                None => "Clone",
            }))
            .child(self.render_field("owner/name, or a GitHub link", cx));
        let panel = dialog::floating(560.).max_w_full().max_h(px(440.));
        let panel = self.list_panel(panel, header, "clone", rows, "Paste owner/name, or a GitHub link");
        let line = |text: String, color: theme::Token| div().px_3().py_1().text_xs().text_color(rgb(color)).child(text);
        let job = self.model.cloning.as_ref();
        let on = dialog.on.as_ref();
        let name = on.and_then(|on| self.model.host_known(on)).map(|host| host.name);
        let job = job.filter(|_| on.is_none());
        let dest = match (self.model.clone_destination(), self.model.repo_dirs.clone.is_some()) {
            _ if on.is_some() => Some(format!("Clones on {}", name.as_deref().unwrap_or("that machine"))),
            (Some(dest), _) => Some(format!("Clones into {dest}")),
            (None, false) => Some(ottospace_core::clone::NO_DIR.to_string()),
            _ => None,
        };
        let busy = job.map(|job| {
            let said = if job.line.is_empty() { "starting gh…" } else { job.line.as_str() };
            line(format!("◌ Cloning {} · {said}", job.remote.slug()), theme::TEXT)
        });
        let said = dialog.said.clone().map(|said| line(said, theme::ERROR));
        // Said before a private one is refused there.
        let signed = on.and_then(|on| self.model.hosts.signed.get(on)).and_then(|signed| signed.github);
        let private = (signed == Some(Gh::Out))
            .then_some("Private repositories need GitHub signed in there first: Sign in to GitHub… on its row");
        let hint = match (on, job) {
            (Some(_), _) => "↵ clone, several one after another · esc close, clones go on",
            (None, Some(_)) => "esc stops the clone · click outside hides it",
            (None, None) => "↵ clone · esc close",
        };
        let panel = panel
            .children(dest.filter(|_| job.is_none()).map(|dest| line(dest, theme::MUTED)))
            .children(private.map(|text| line(text.into(), theme::MUTED)))
            .children(busy)
            .children(said)
            .child(dialog::hint(hint));
        dialog::backdrop("clone-backdrop", crate::ui::dialog::DIM, Action::CloneClose { cancel: false }, cx)
            .pt(px(72.))
            .px_4()
            .flex()
            .flex_col()
            .items_center()
            .child(panel)
    }

    /// The dialog and the clone on its way, for a test run's state: names are the user's data,
    /// never in an ordinary reply.
    pub(crate) fn clone_json(&self) -> serde_json::Value {
        let dialog = self.model.clone.as_ref().map(|dialog| {
            let rows = self.model.clone_rows().into_iter().map(|(remote, standing)| (remote.slug(), standing));
            let (rows, standing): (Vec<_>, Vec<_>) = rows.unzip();
            serde_json::json!({
                "rows": rows, "standing": standing, "selected": dialog.selected, "destination": self.model.clone_destination(),
                "said": dialog.said,
            })
        });
        let job = self.model.cloning.as_ref().map(|job| {
            serde_json::json!({"repo": job.remote.slug(), "dest": job.dest, "line": job.line, "cancelled": job.cancelled})
        });
        serde_json::json!({"dialog": dialog, "job": job})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A folder of the test's own, removed when the test ends, and its path with links resolved.
    fn temp(name: &str) -> (crate::scratch::Scratch, PathBuf) {
        let scratch = crate::scratch::Scratch::dir(&format!("ottospace-clone-{name}-{}", std::process::id()));
        let path = scratch.canonicalize().unwrap();
        (scratch, path)
    }

    /// A stand-in that runs `body`, as if gh.
    struct Script(PathBuf);

    impl Source for Script {
        fn clone_argv(&self, _: &Path, _: &Remote, _: &Path) -> Command {
            Command::new(&self.0)
        }
    }

    fn script(dir: &Path, body: &str) -> Script {
        let path = dir.join("stand-in");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Script(path)
    }

    fn hello() -> Remote {
        Remote::new("octo", "hello").unwrap()
    }

    #[test]
    fn a_failed_or_stopped_clone_removes_only_the_folder_it_made() {
        let (_scratch, root) = temp("remove");
        let code = root.join("code");
        std::fs::create_dir(&code).unwrap();
        let dest = code.join("hello");
        let gh = Path::new("/usr/bin/true");
        // It wrote into its folder, then failed: the folder goes, and what is beside it stays.
        std::fs::write(code.join("beside"), "x").unwrap();
        let failing = script(&root, "mkdir .git; echo 'fatal: oops' >&2; exit 1");
        let made = make(&dest).unwrap();
        let ended = clone(&failing, gh, &hello(), &dest, &AtomicBool::new(false), |_| {});
        assert_eq!(ended, Err(Failure::Said("fatal: oops\n".into())));
        remove_made(&dest, made);
        assert!(!dest.exists() && code.join("beside").exists());
        // Stopped: the program is killed, and says Cancelled.
        let slow = script(&root, "sleep 30");
        std::fs::create_dir(&dest).unwrap();
        let stop = AtomicBool::new(true);
        let started = Instant::now();
        assert_eq!(clone(&slow, gh, &hello(), &dest, &stop, |_| {}), Err(Failure::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(5));
        // A folder put in its place (not the one made) is never removed.
        std::fs::remove_dir(&dest).unwrap();
        let other = make(&dest).unwrap();
        std::fs::remove_dir(&dest).unwrap();
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join("theirs"), "x").unwrap();
        let replaced = std::fs::symlink_metadata(&dest).map(|m| (m.dev(), m.ino())).unwrap();
        if replaced != other {
            remove_made(&dest, other);
            assert!(dest.join("theirs").exists());
        }
        // Nor a link where it was: the link stays, and what it points at.
        std::fs::remove_dir_all(&dest).unwrap();
        let made = make(&dest).unwrap();
        std::fs::remove_dir(&dest).unwrap();
        std::os::unix::fs::symlink(&code, &dest).unwrap();
        remove_made(&dest, made);
        assert!(std::fs::symlink_metadata(&dest).is_ok() && code.join("beside").exists());
    }

    #[test]
    fn nothing_runs_where_something_is_already_or_the_folder_is_missing() {
        let (_scratch, root) = temp("exists");
        let code = root.join("code");
        let dest = code.join("hello");
        let never = script(&root, &format!("touch '{}'", root.join("ran").display()));
        let stop = AtomicBool::new(false);
        let staging = code.join(".ottospace-clone-hello");
        assert_eq!(run(&never, &hello(), (&staging, &dest), false, &stop, |_| {}), Err(Failure::DirMissing));
        std::fs::create_dir(&code).unwrap();
        std::os::unix::fs::symlink("/nowhere", &dest).unwrap();
        assert_eq!(run(&never, &hello(), (&staging, &dest), false, &stop, |_| {}), Err(Failure::Exists));
        // A destination that is not the remote's name, or staged elsewhere, is refused at the door.
        let elsewhere = code.join("other");
        assert!(matches!(run(&never, &hello(), (&staging, &elsewhere), false, &stop, |_| {}), Err(Failure::Said(_))));
        let away = root.join(".ottospace-clone-hello");
        std::fs::remove_file(&dest).unwrap();
        assert!(matches!(run(&never, &hello(), (&away, &dest), false, &stop, |_| {}), Err(Failure::Said(_))));
        assert!(!root.join("ran").exists() && !staging.exists() && !away.exists());
        assert!(make(&code).is_err());
    }

    #[test]
    fn a_clone_is_staged_then_renamed_into_place_never_over_what_came_there_meanwhile() {
        let (_scratch, root) = temp("staged");
        let code = root.join("code");
        std::fs::create_dir(&code).unwrap();
        let (staging, dest) = (code.join(".ottospace-clone-hello"), code.join("hello"));
        let gh = Path::new("/usr/bin/true");
        let stop = AtomicBool::new(false);
        // A crashed run's staging folder goes; gh clones into a fresh one; nothing is at `dest`
        // until the rename, and no staging folder after it.
        std::fs::create_dir_all(staging.join("half")).unwrap();
        let probe = root.join("dest-seen");
        let body = format!(
            "[ -e half ] && exit 1; mkdir .git; [ -e '{}' ] && touch '{}'; exit 0",
            dest.display(),
            probe.display()
        );
        let git = script(&root, &body);
        assert_eq!(staged(&git, gh, &hello(), (&staging, &dest), &stop, |_| {}), Ok(()));
        assert!(dest.join(".git").is_dir() && !staging.exists() && !probe.exists());
        // Something at `dest` by the end: refused, never overwritten, and the staging folder goes.
        std::fs::remove_dir_all(&dest).unwrap();
        let racing = script(&root, &format!("mkdir .git '{}'; touch '{}/theirs'", dest.display(), dest.display()));
        assert_eq!(staged(&racing, gh, &hello(), (&staging, &dest), &stop, |_| {}), Err(Failure::Exists));
        assert!(dest.join("theirs").exists() && !dest.join(".git").exists() && !staging.exists());
        // gh made no repository, or failed: nothing at `dest`, no staging folder.
        std::fs::remove_dir_all(&dest).unwrap();
        for body in ["exit 0", "mkdir .git; exit 1"] {
            let failing = script(&root, body);
            assert!(staged(&failing, gh, &hello(), (&staging, &dest), &stop, |_| {}).is_err(), "{body}");
            assert!(!dest.exists() && !staging.exists(), "{body}");
        }
        // A link in the staging folder's place is not ours: refused and left, as what it points at.
        std::os::unix::fs::symlink(&code, &staging).unwrap();
        assert!(matches!(staged(&git, gh, &hello(), (&staging, &dest), &stop, |_| {}), Err(Failure::Said(_))));
        assert!(std::fs::symlink_metadata(&staging).is_ok() && !dest.exists());
        // A clone on its way is not read as a repository of `clone_dir`.
        std::fs::remove_file(&staging).unwrap();
        std::fs::create_dir_all(staging.join(".git")).unwrap();
        assert!(crate::repos::found_in(&code).is_empty());
    }

    #[test]
    fn the_last_line_is_gits_progress_or_its_last_message() {
        assert_eq!(
            last_line("Cloning into 'x'...\nReceiving objects:  10%\rReceiving objects:  42%\r").unwrap(),
            "Receiving objects:  42%"
        );
        assert_eq!(last_line("\n\r \n"), None);
    }
}
