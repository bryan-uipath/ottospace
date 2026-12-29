//! A repository cloned from a provider into `clone_dir`: the user's paste read as `owner/name`,
//! checked by the provider's own rules, the folder it goes to, and what a failure means. A
//! remote's name is data: it is checked here before it is ever an argument or a path.

use serde::Serialize;

use crate::edit::Field;

/// Why a client's request opens, types in, takes from or closes no clone dialog.
pub const USERS_ALONE: &str = "only the user clones a repository";
/// Why what is behind the dialog waits.
pub const OPEN: &str = "the clone dialog is open";
/// Why a client says nothing of a clone's progress or end.
pub const SHELLS_ALONE: &str = "only Taloplex says how a clone went";
/// Why ↵ starts no second clone.
pub const ONE_AT_A_TIME: &str = "A clone is running: wait for it, or Esc to cancel it";
/// Why ↵ clones nothing: no `clone_dir`, as in a test run with no folder of its own.
pub const NO_DIR: &str = "No folder to clone into in this run (`clone_dir`)";
/// Why ↵ on a line that is no repository clones nothing.
pub const NOT_A_REPO: &str = "Paste owner/name, or a GitHub link";

/// GitHub's longest login, and its longest repository name.
pub const MAX_OWNER: usize = 39;
pub const MAX_NAME: usize = 100;
/// The longest line of gh's that is shown.
const MAX_SAID: usize = 200;

/// Where a repository is cloned from. A second provider is a second variant, and its runner in
/// the shell (`clone.rs`): nothing else here asks which one it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[default]
    GitHub,
}

/// A repository of a provider: `owner/name`, each checked (`valid_owner`, `valid_name`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Remote {
    pub owner: String,
    pub name: String,
}

impl Remote {
    /// Both parts checked, else none.
    pub fn new(owner: &str, name: &str) -> Option<Remote> {
        (valid_owner(owner) && valid_name(name)).then(|| Remote { owner: owner.into(), name: name.into() })
    }

    /// The same repository: GitHub ignores case.
    pub fn is(&self, other: &Remote) -> bool {
        self.owner.eq_ignore_ascii_case(&other.owner) && self.name.eq_ignore_ascii_case(&other.name)
    }

    /// A number for its control's id: stable as a queue moves, and no name in it.
    pub fn key(&self) -> u32 {
        self.slug().to_lowercase().bytes().fold(0x811c_9dc5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
    }

    /// `owner/name`.
    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

/// A GitHub login or organisation: letters, digits and `-`, not first or last, at most 39.
pub fn valid_owner(owner: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (1..=MAX_OWNER).contains(&owner.len()) && owner.chars().all(ok) && !owner.starts_with('-') && !owner.ends_with('-')
}

/// A repository name that is also a plain folder name: letters, digits, `.`, `_`, `-`, at most
/// 100; not `.` first (`..`, a hidden folder), not `-` first (an option), not ending in `.git`.
pub fn valid_name(name: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    (1..=MAX_NAME).contains(&name.len())
        && name.chars().all(ok)
        && !name.starts_with(['.', '-'])
        && !name.ends_with(".git")
}

/// What the user typed or pasted, as a repository: `owner/name(.git)`, or a github.com URL as a
/// remote's (`prs::github_path`: `https://`, `git@`, `ssh://`). Anything else: none.
pub fn parse(text: &str) -> Option<Remote> {
    let text = text.trim();
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (owner, name) = match crate::prs::github_path(text) {
        Some(path) => path,
        None if text.contains(':') => return None,
        None => {
            let path = text.strip_suffix(".git").unwrap_or(text);
            path.split_once('/')?
        }
    };
    Remote::new(owner, name)
}

/// Where `name` is cloned: `<dir>/<name>`. `dir` must be absolute; `name` a checked one, so the
/// folder is always one plain name inside `dir`.
pub fn destination(dir: &str, name: &str) -> Option<String> {
    let parts_ok = !dir.split('/').any(|part| part == "..");
    (dir.starts_with('/') && parts_ok && valid_name(name)).then(|| format!("{}/{name}", dir.trim_end_matches('/')))
}

/// What would point a clone's git at another repository: never inherited.
pub const GIT_PLACES: [&str; 5] =
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"];

/// The prefix of a clone's staging folder: hidden, beside the destination.
pub const STAGING: &str = ".ottospace-clone-";

/// Where `<dir>/<name>` is cloned first: `<dir>/.ottospace-clone-<name>`, on the destination's
/// volume, so the move into place is one rename. Named by the repository: a crashed run's is found again.
pub fn staging(dir: &str, name: &str) -> Option<String> {
    destination(dir, name).map(|_| format!("{}/{STAGING}{name}", dir.trim_end_matches('/')))
}

/// What a clone does once gh ended: `Ok` moves the staged repository into place; an error ends
/// it, and its staging folder goes. A stop wins over gh's end; no `.git` there is no repository.
pub fn after_gh(gh: Result<(), Failure>, stopped: bool, has_repo: bool) -> Result<(), Failure> {
    match gh {
        _ if stopped => Err(Failure::Cancelled),
        Ok(()) if has_repo => Ok(()),
        Ok(()) => Err(Failure::Said("gh ended with no repository there".into())),
        Err(failure) => Err(failure),
    }
}

/// Why a clone ended without a repository. Whatever gh says is `Said`: shown cleaned, one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No gh, or (a test run) no `OTTOSPACE_GH`.
    NoGh,
    /// `clone_dir` is not there, and the user has not said to make it.
    DirMissing,
    /// Something is at the destination already: nothing ran.
    Exists,
    /// The user's Esc: the program was stopped, and the folder it made removed.
    Cancelled,
    /// gh's exit and its standard error.
    Said(String),
}

/// What a toast says of a clone that ended, in the state every reply carries: no name, no path.
pub const CLONED: &str = "Cloned: listed in Repos, its row selected";

impl Failure {
    /// The failure for a toast: no repository's name or path, which are the user's data (the
    /// dialog, drawn only, says them).
    pub fn public(&self) -> String {
        match self {
            Failure::DirMissing => "clone_dir does not exist: From GitHub… makes it on your next ↵".into(),
            Failure::Exists => "Already there: nothing was cloned".into(),
            Failure::Cancelled => "Cancelled the clone: its folder was removed".into(),
            Failure::Said(_) => {
                let plain = self.explain(&Remote { owner: String::new(), name: String::new() }, "");
                match plain.starts_with("Not found") {
                    true => "Not found on GitHub, or not yours to read".into(),
                    false if plain.starts_with("gh: ") => "The clone failed: From GitHub… says why".into(),
                    false => plain,
                }
            }
            Failure::NoGh => self.explain(&Remote { owner: String::new(), name: String::new() }, ""),
        }
    }

    /// The failure in plain words, for the dialog.
    pub fn explain(&self, remote: &Remote, dest: &str) -> String {
        match self {
            Failure::NoGh => "gh is not installed: install it (brew install gh), then gh auth login".into(),
            Failure::DirMissing => format!("{} does not exist: ↵ makes it and clones", parent(dest)),
            Failure::Exists => format!("Already there: {dest}. Nothing was cloned"),
            Failure::Cancelled => format!("Cancelled the clone of {}: its folder was removed", remote.slug()),
            Failure::Said(said) => {
                let lower = said.to_lowercase();
                if lower.contains("gh auth login") || lower.contains("not logged") || lower.contains("authentication") {
                    "gh is not logged in: run gh auth login".into()
                } else if lower.contains("could not resolve to a repository") || lower.contains("not found") {
                    format!("Not found on GitHub, or not yours to read: {}", remote.slug())
                } else if lower.contains("could not resolve host")
                    || lower.contains("network")
                    || lower.contains("timed out")
                {
                    "Could not reach GitHub: check the network".into()
                } else {
                    format!("gh: {}", one_line(last_line(said).unwrap_or("it failed")))
                }
            }
        }
    }
}

/// The folder a destination is in.
fn parent(dest: &str) -> &str {
    dest.rsplit_once('/').map_or(dest, |(dir, _)| if dir.is_empty() { "/" } else { dir })
}

/// How a machine's worker starts a line that says what it runs, and one with git's last line.
pub const RAN: &str = "ran: ";
pub const AT: &str = "at: ";

/// The last line git or gh wrote, by `\r` (its progress) or `\n`.
pub fn last_line(said: &str) -> Option<&str> {
    said.split(['\r', '\n']).map(str::trim).rfind(|line| !line.is_empty())
}

/// How far git's line says its step is: 45 of `Receiving objects:  45% (9/20)`.
pub fn percent(line: &str) -> Option<u8> {
    let before = line.split_once('%')?.0;
    let digits = before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    before[digits..].parse().ok().filter(|n| *n <= 100)
}

/// Another program's text, to show: no escapes or control characters, one line, cut short.
pub fn one_line(text: &str) -> String {
    let clean = crate::transcript::clean(text).replace('\n', " ");
    let mut out: String = clean.trim().chars().take(MAX_SAID).collect();
    if clean.trim().chars().count() > MAX_SAID {
        out.push('…');
    }
    out
}

/// The dialog: what is typed, the row the keys are on, what it says (a refusal or a failure),
/// and the folder the user said may be made (after `Failure::DirMissing`).
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub provider: Provider,
    /// The machine it clones on; `None`: this Mac.
    pub on: Option<crate::hosts::HostId>,
    /// This Mac's repositories on GitHub, offered for that machine: by name, each once.
    pub offers: Vec<Remote>,
    pub query: Field,
    pub selected: usize,
    pub said: Option<String>,
    pub make_dir: Option<String>,
    /// The one said to have a folder of its name there: chosen again, it is asked for all the same.
    pub warned: Option<Remote>,
}

impl Dialog {
    pub fn new(provider: Provider) -> Dialog {
        let query = Field::new("", crate::model::MAX_FILTER);
        Dialog { provider, on: None, offers: Vec::new(), query, selected: 0, said: None, make_dir: None, warned: None }
    }

    /// Its rows: the repository the line names, if it names one.
    pub fn rows(&self) -> Vec<Remote> {
        parse(self.query.text()).into_iter().collect()
    }
}

/// How a repository stands on a machine, in Add repo…'s list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// ↵ clones it there.
    New,
    /// ↵ takes it off the queue.
    Waiting,
    Cloning,
    /// A folder of its name is shared there.
    There,
}

/// A clone on its way: which ask it is, of what, to where, and gh's last line.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: u64,
    pub remote: Remote,
    pub dest: String,
    pub line: String,
    /// The user's Esc stopped it: its end says so, whatever the program said.
    pub cancelled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slug(text: &str) -> Option<String> {
        parse(text).map(|remote| remote.slug())
    }

    #[test]
    fn a_paste_is_owner_and_name_or_a_github_link() {
        for text in [
            "octo/hello",
            " octo/hello ",
            "octo/hello.git",
            "https://github.com/octo/hello",
            "https://github.com/octo/hello/",
            "https://github.com/octo/hello.git",
            "git@github.com:octo/hello.git",
            "git@github.com:octo/hello",
            "ssh://git@github.com/octo/hello",
        ] {
            assert_eq!(slug(text).as_deref(), Some("octo/hello"), "{text}");
        }
        assert_eq!(slug("my-org/a.b_c-d").as_deref(), Some("my-org/a.b_c-d"));
    }

    #[test]
    fn gits_progress_is_its_last_line_and_its_percent() {
        let said = "Cloning into 'x'...\nReceiving objects:   9% (1/11)\rReceiving objects:  45% (5/11), 2 MiB\r";
        let last = last_line(said).unwrap();
        assert_eq!((last, percent(last)), ("Receiving objects:  45% (5/11), 2 MiB", Some(45)));
        assert_eq!(last_line(" \r\n"), None);
        // Why it failed, not the progress before it.
        let failed = Failure::Said(format!("{said}fatal: oops\n"));
        assert_eq!(failed.explain(&Remote::new("octo", "x").unwrap(), ""), "gh: fatal: oops");
        for (line, is) in [("done: 100%", Some(100)), ("Cloning into 'x'...", None), ("%", None), ("é 999%", None)] {
            assert_eq!(percent(line), is, "{line}");
        }
    }

    /// A name from a paste or from gh becomes a folder and an argument: nothing that is a path,
    /// an option, a host or a line of its own gets through.
    #[test]
    fn a_hostile_paste_is_no_repository() {
        let long = format!("o/{}", "a".repeat(MAX_NAME + 1));
        let hostile = [
            "",
            "hello",
            "../x",
            "o/../x",
            "o/..",
            "o/.",
            "o/.hidden",
            "a/b/c",
            "/etc/passwd",
            "o/-rf",
            "-o/x",
            "o-/x",
            "o/x\ny",
            "o/x y",
            "o/x;rm",
            "o/$(id)",
            "o/`id`",
            "o/x|y",
            "o/x%2e%2e",
            "o/~",
            "o/x\u{202e}",
            "o/é",
            "o/.git",
            "o/x.git.git",
            "http://github.com/o/x",
            "https://evil.com/o/x",
            "https://github.com.evil.com/o/x",
            "https://github.com/o/x/tree/main",
            "https://github.com/o",
            "git@evil.com:o/x.git",
            "file:///tmp/x",
            "ext::sh -c id",
            "o:x/y",
            &long,
        ];
        for text in hostile {
            assert_eq!(slug(text), None, "{text:?}");
        }
        assert!(!valid_owner(&"a".repeat(MAX_OWNER + 1)));
        assert!(valid_name(&"a".repeat(MAX_NAME)));
    }

    #[test]
    fn the_destination_is_one_plain_name_inside_an_absolute_folder() {
        assert_eq!(destination("/Users/me/code", "hello").as_deref(), Some("/Users/me/code/hello"));
        assert_eq!(destination("/Users/me/code/", "hello").as_deref(), Some("/Users/me/code/hello"));
        for (dir, name) in [
            ("code", "hello"),
            ("~/code", "hello"),
            ("", "hello"),
            ("/a/../b", "hello"),
            ("/code", "../x"),
            ("/code", "a/b"),
            ("/code", ".."),
            ("/code", "-rf"),
            ("/code", "x\n"),
        ] {
            assert_eq!(destination(dir, name), None, "{dir:?} {name:?}");
        }
    }

    #[test]
    fn a_clone_is_staged_hidden_beside_its_destination_and_moved_only_once_gh_made_a_repository() {
        assert_eq!(staging("/Users/me/code/", "hello").as_deref(), Some("/Users/me/code/.ottospace-clone-hello"));
        assert_eq!(staging("/code", "../x"), None);
        assert_eq!(staging("code", "hello"), None);
        let said = || Failure::Said("fatal: x".into());
        assert_eq!(after_gh(Ok(()), false, true), Ok(()));
        assert_eq!(after_gh(Ok(()), true, true), Err(Failure::Cancelled));
        assert_eq!(after_gh(Err(said()), true, false), Err(Failure::Cancelled));
        assert_eq!(after_gh(Err(said()), false, true), Err(said()));
        assert_eq!(after_gh(Ok(()), false, false), Err(Failure::Said("gh ended with no repository there".into())));
    }

    #[test]
    fn a_failure_is_said_in_plain_words_and_gh_text_is_one_clean_line() {
        let remote = Remote::new("octo", "hello").unwrap();
        let dest = "/Users/me/code/hello";
        let said = |text: &str| Failure::Said(text.into()).explain(&remote, dest);
        assert_eq!(
            said("To get started with GitHub CLI, please run:  gh auth login"),
            "gh is not logged in: run gh auth login"
        );
        assert_eq!(
            said("GraphQL: Could not resolve to a Repository with the name 'octo/hello'."),
            "Not found on GitHub, or not yours to read: octo/hello"
        );
        assert_eq!(
            said("fatal: unable to access: Could not resolve host: github.com"),
            "Could not reach GitHub: check the network"
        );
        assert_eq!(said("warming\n\x1b[31mfatal: odd\x07 thing\x1b[0m\n"), "gh: fatal: odd thing");
        assert_eq!(said(""), "gh: it failed");
        assert_eq!(Failure::Exists.explain(&remote, dest), "Already there: /Users/me/code/hello. Nothing was cloned");
        assert_eq!(Failure::DirMissing.explain(&remote, dest), "/Users/me/code does not exist: ↵ makes it and clones");
        let long = one_line(&"x".repeat(500));
        assert_eq!(long.chars().count(), MAX_SAID + 1);
    }
}
