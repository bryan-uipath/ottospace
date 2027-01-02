//! The file explorer pane (`Kind::Explorer { root }`): a checkout's tree, folders opened and
//! closed, a row selected, vim's keys moving it and `/` finding a name. Pure: the shell lists one folder at a
//! time (`Effect::ListDir`), off the main thread, never outside the root nor through a link, and
//! says git's marks; the state has the shape only, never a name. Design: `docs/ai/file-viewer.md` (D).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The most entries of one folder listed: past it, the first ones, and the folder says so.
pub const MAX_ENTRIES: usize = 5000;

/// A name in a folder, as the shell read it: never followed if a link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// A symbolic link: listed, never opened as a folder nor read through.
    #[serde(default)]
    pub link: bool,
    /// Git ignores it (shown only while ignored files are).
    #[serde(default)]
    pub ignored: bool,
}

/// What git says of a file: changed, new to it, or added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Modified,
    Added,
    Untracked,
    Conflicted,
}

/// A folder's listing: being read, read (`cut`: more than `MAX_ENTRIES`), not read, or (the
/// root's) waiting for Repos to list the checkout.
#[derive(Clone, Debug, PartialEq)]
pub enum Listing {
    Reading,
    Read { entries: Vec<Entry>, cut: bool },
    Unread,
    Unlisted,
}

/// One row as drawn: a path from the root (`src/main.rs`), its depth, what it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub path: String,
    pub depth: usize,
    pub dir: bool,
    pub open: bool,
    pub link: bool,
    pub ignored: bool,
    pub mark: Option<Mark>,
    /// Lines added and removed since the last commit: a file's own, a folder's those under it.
    pub lines: Option<(u32, u32)>,
    /// A folder open whose listing stops at `MAX_ENTRIES`: it says so.
    pub cut: bool,
}

/// A file git says is changed since the last commit, or added: it has a diff to show (`review`).
pub fn diffable(row: &Row) -> bool {
    !row.dir && !row.link && matches!(row.mark, Some(Mark::Modified | Mark::Added))
}

impl Row {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// What the user does to the files of an explorer, for the shell. Every path is from its root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// An empty file, or a folder, `name` in `dir`.
    Make {
        dir: String,
        name: String,
        folder: bool,
    },
    Rename {
        path: String,
        name: String,
    },
    /// To the Trash: the user can put it back.
    Trash {
        path: String,
    },
    /// Copies of the files and folders `from` (full paths, dropped from Finder) into `dir`.
    Bring {
        dir: String,
        from: Vec<String>,
    },
}

impl Change {
    /// The folder it is in.
    pub fn dir(&self) -> &str {
        match self {
            Change::Make { dir, .. } | Change::Bring { dir, .. } => dir,
            Change::Rename { path, .. } | Change::Trash { path } => split(path).0,
        }
    }
}

/// What a name is typed for: a new file (a `folder`) in `dir`, or what `was` is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Naming {
    pub dir: String,
    pub was: Option<String>,
    pub folder: bool,
}

/// `name` in the folder `dir`, both from the root.
pub fn within(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

/// The folder `path` is in, from the root, and its name.
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub const TAKEN: &str = "There is something of that name";

/// A name the user typed for a file, or why it is none.
pub fn named(typed: &str) -> Result<String, &'static str> {
    let name = typed.trim();
    match listable(name) && !name.contains(':') && name.len() <= 255 {
        true => Ok(name.to_string()),
        false => Err("A name has no / or :, and is not . or .git"),
    }
}

/// An explorer's state, by pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Explorer {
    /// Each folder's listing, by its path from the root (`""`: the root).
    pub listings: BTreeMap<String, Listing>,
    /// Those read again, how many times: what they hold is on show meanwhile.
    pub again: BTreeMap<String, usize>,
    /// It had the keyboard after the last step: its folders are read again as it gets it.
    pub looked: bool,
    /// The file to select once its folder is read: one just made.
    pub wanted: Option<String>,
    /// The folders opened.
    pub open: BTreeSet<String>,
    /// The row selected, by path: it stays on its file as rows come and go.
    pub selected: Option<String>,
    /// What git ignores is listed (faded) unless hidden: on by default.
    pub show_ignored: bool,
    /// Git's marks, by file path.
    pub marks: BTreeMap<String, Mark>,
    /// Lines added and removed since the last commit, by file path.
    pub lines: BTreeMap<String, (u32, u32)>,
    /// Vim's count and `g` typed so far (`10`, `g`).
    pub keys: crate::vim::Keys,
    /// A find being typed after `/`, and the row selected when it began (Esc goes back to it).
    pub find: Option<(String, Option<String>)>,
    /// The last find, for `n` and `N`.
    pub found: String,
}

impl Default for Explorer {
    fn default() -> Self {
        Self {
            listings: BTreeMap::new(),
            again: BTreeMap::new(),
            looked: false,
            wanted: None,
            open: BTreeSet::new(),
            selected: None,
            show_ignored: true,
            marks: BTreeMap::new(),
            lines: BTreeMap::new(),
            keys: crate::vim::Keys::default(),
            find: None,
            found: String::new(),
        }
    }
}

impl Explorer {
    /// The rows on show, folders first then files, each by name as a person sorts it.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        self.add_rows("", 0, &mut rows);
        rows
    }

    fn add_rows(&self, dir: &str, depth: usize, rows: &mut Vec<Row>) {
        let Some(Listing::Read { entries, .. }) = self.listings.get(dir) else { return };
        let mut shown: Vec<&Entry> = entries.iter().filter(|e| self.show_ignored || !e.ignored).collect();
        shown.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| natural(&a.name, &b.name)));
        for entry in shown {
            let path = if dir.is_empty() { entry.name.clone() } else { format!("{dir}/{}", entry.name) };
            let folder = entry.dir && !entry.link;
            let open = folder && self.open.contains(&path);
            let mark = if folder { self.folder_mark(&path) } else { self.marks.get(&path).copied() };
            let lines = if folder { self.folder_lines(&path) } else { self.lines.get(&path).copied() };
            rows.push(Row {
                path: path.clone(),
                depth,
                dir: folder,
                open,
                link: entry.link,
                ignored: entry.ignored,
                mark,
                lines,
                cut: open && matches!(self.listings.get(&path), Some(Listing::Read { cut: true, .. })),
            });
            if open {
                self.add_rows(&path, depth + 1, rows);
            }
        }
    }

    /// A folder's mark: the strongest of the files under it.
    fn folder_mark(&self, dir: &str) -> Option<Mark> {
        let under = format!("{dir}/");
        self.marks.range(under.clone()..).take_while(|(path, _)| path.starts_with(&under)).map(|(_, m)| *m).max()
    }

    /// A folder's lines: the sum of the files' under it.
    fn folder_lines(&self, dir: &str) -> Option<(u32, u32)> {
        let under = format!("{dir}/");
        let files = self.lines.range(under.clone()..).take_while(|(path, _)| path.starts_with(&under));
        files.map(|(_, n)| *n).reduce(|(a, r), (a2, r2)| (a.saturating_add(a2), r.saturating_add(r2)))
    }

    /// The folder `dir` is gone: closed, with those in it.
    pub(crate) fn forget(&mut self, dir: &str) {
        let under = format!("{dir}/");
        let of = |path: &String| path == dir || path.starts_with(&under);
        self.listings.retain(|path, _| !of(path));
        self.open.retain(|path| !of(path));
        self.again.retain(|path, _| !of(path));
    }

    /// The selected row's place among `rows`.
    pub fn selected_at(&self, rows: &[Row]) -> Option<usize> {
        let selected = self.selected.as_deref()?;
        rows.iter().position(|row| row.path == selected)
    }
}

/// Names compared as a person reads them: case aside, numbers by value (`2` before `10`), of
/// any length (by their digits' count, leading zeros aside, then the digits).
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| {
        let mut parts: Vec<(String, (usize, String))> = Vec::new();
        let mut text = String::new();
        let mut digits = String::new();
        let number = |digits: &str| {
            let value = digits.trim_start_matches('0');
            (value.len(), value.to_string())
        };
        for c in s.chars().flat_map(char::to_lowercase) {
            if c.is_ascii_digit() {
                digits.push(c);
            } else {
                if !digits.is_empty() {
                    parts.push((std::mem::take(&mut text), number(&digits)));
                    digits.clear();
                }
                text.push(c);
            }
        }
        parts.push((text, number(&digits)));
        parts
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

/// A name the shell may list: one path part, no control character, not `.git` (git's own).
pub fn listable(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != ".git"
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, dir: bool) -> Entry {
        Entry { name: name.into(), dir, link: false, ignored: false }
    }

    fn read(entries: Vec<Entry>) -> Listing {
        Listing::Read { entries, cut: false }
    }

    #[test]
    fn rows_are_folders_first_by_natural_name_and_open_folders_show_theirs() {
        let mut e = Explorer::default();
        e.listings.insert("".into(), read(vec![entry("b.rs", false), entry("src", true), entry("A.md", false)]));
        e.listings.insert("src".into(), read(vec![entry("f10.rs", false), entry("f2.rs", false)]));
        let names = |e: &Explorer| e.rows().into_iter().map(|row| row.path).collect::<Vec<_>>();
        assert_eq!(names(&e), ["src", "A.md", "b.rs"]);
        e.open.insert("src".into());
        assert_eq!(names(&e), ["src", "src/f2.rs", "src/f10.rs", "A.md", "b.rs"]);
        // A number past any integer still sorts after a small one (review).
        assert_eq!(natural("f18446744073709551616", "f2"), std::cmp::Ordering::Greater);
        assert_eq!(e.rows()[1].depth, 1);
    }

    #[test]
    fn ignored_files_show_until_hidden_and_a_link_never_opens() {
        let mut e = Explorer { show_ignored: false, ..Explorer::default() };
        let mut target = entry("target", true);
        target.ignored = true;
        let mut out = entry("elsewhere", true);
        out.link = true;
        e.listings.insert("".into(), read(vec![target, out, entry("a.rs", false)]));
        e.open.insert("elsewhere".into());
        let rows = e.rows();
        assert_eq!(rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["elsewhere", "a.rs"]);
        assert!(!rows[0].dir && !rows[0].open && rows[0].link);
        e.show_ignored = true;
        assert_eq!(e.rows().len(), 3);
    }

    #[test]
    fn a_folder_carries_the_strongest_mark_under_it() {
        let mut e = Explorer::default();
        e.listings.insert("".into(), read(vec![entry("src", true), entry("srcs.rs", false)]));
        e.marks.insert("src/a.rs".into(), Mark::Untracked);
        e.marks.insert("src/deep/b.rs".into(), Mark::Conflicted);
        e.marks.insert("srcs.rs".into(), Mark::Modified);
        let rows = e.rows();
        assert_eq!((rows[0].mark, rows[1].mark), (Some(Mark::Conflicted), Some(Mark::Modified)));
    }

    #[test]
    fn a_folder_sums_the_lines_changed_under_it() {
        let mut e = Explorer::default();
        e.listings.insert("".into(), read(vec![entry("src", true), entry("srcs.rs", false), entry("a.md", false)]));
        e.lines.insert("src/a.rs".into(), (3, 1));
        e.lines.insert("src/deep/b.rs".into(), (10, 0));
        e.lines.insert("srcs.rs".into(), (0, 4));
        let lines: Vec<_> = e.rows().into_iter().map(|row| row.lines).collect();
        assert_eq!(lines, [Some((13, 1)), None, Some((0, 4))], "src, a.md, srcs.rs");
    }

    #[test]
    fn only_one_plain_name_is_listed() {
        assert!(listable("main.rs") && listable(".env"));
        for bad in ["", ".", "..", ".git", "a/b", "a\nb"] {
            assert!(!listable(bad), "{bad:?}");
        }
    }
}
