//! The Changes section: the workspace's checkout, its uncommitted files as `git
//! status` splits them (staged, unstaged, untracked), above its branch's change from its base
//! (`review::Change`, the review list's read). Read-only. Pure: the shell runs git; the state has
//! counts, never a path. Design: `docs/ai/review/plan.md`.

use serde::{Deserialize, Serialize};

use crate::explorer::{listable, natural};
use crate::review::Status;

/// The most local files kept: past them the rest is not listed.
pub const MAX_LOCAL: usize = 2000;

/// Where a row's change is: in the index, in the working tree, untracked, or committed on the branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Staged,
    Unstaged,
    Untracked,
    Branch,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Area::Staged => "Staged",
            Area::Unstaged => "Unstaged",
            Area::Untracked => "Untracked",
            Area::Branch => "Branch",
        }
    }
}

/// An uncommitted file: its path from the checkout's top, where, and what was done to it; a
/// rename's old path (`from`), so its diff reads as a rename; whether it is a merge's conflict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    pub path: String,
    pub area: Area,
    pub status: Status,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub conflict: bool,
    /// The file as it was then (its time and size): another once it is saved again.
    #[serde(default)]
    pub stamp: Option<u64>,
}

/// `git status --porcelain=v1 -z`: `XY path`, a rename's old path after it. `X` is the index's
/// (staged), `Y` the working tree's (unstaged); `??` untracked. A file staged and changed again
/// is in both. A conflict is unstaged. Only plain paths; at most `MAX_LOCAL`, by area then name.
pub fn parse_status(out: &str) -> Vec<Local> {
    let letter = |c: u8| match c {
        b'A' | b'C' => Some(Status::Added),
        b'D' => Some(Status::Removed),
        b'R' => Some(Status::Renamed),
        b'M' | b'T' | b'U' => Some(Status::Modified),
        _ => None,
    };
    let mut files = Vec::new();
    let mut parts = out.split('\0');
    while let Some(record) = parts.next() {
        let (Some(&[x, y]), Some(path)) = (record.as_bytes().get(..2), record.get(3..)) else { continue };
        // Either side's rename or copy (` R` an intent-to-add's) has its old path next.
        let from = [x, y].iter().any(|c| matches!(c, b'R' | b'C')).then(|| parts.next()).flatten();
        let from = from.filter(|from| from.split('/').all(listable)).map(str::to_string);
        let path = path.trim_end_matches('/');
        if path.is_empty() || !path.split('/').all(listable) {
            continue;
        }
        // The old path is the renaming side's alone (`RM`: the staged row's).
        let local = |area, status, side: u8| Local {
            path: path.to_string(),
            area,
            status,
            from: from.clone().filter(|_| matches!(side, b'R' | b'C')),
            conflict: false,
            stamp: None,
        };
        if (x, y) == (b'?', b'?') {
            files.push(local(Area::Untracked, Status::Added, y));
            continue;
        }
        // A conflict (`UU`, `AA`, `DD`, or a `U` on either side) is the working tree's to settle.
        if x == b'U' || y == b'U' || (x, y) == (b'A', b'A') || (x, y) == (b'D', b'D') {
            files.push(Local { conflict: true, ..local(Area::Unstaged, Status::Modified, y) });
            continue;
        }
        files.extend(letter(x).map(|status| local(Area::Staged, status, x)));
        files.extend(letter(y).map(|status| local(Area::Unstaged, status, y)));
    }
    files.sort_by(|a, b| a.area.cmp(&b.area).then_with(|| natural(&a.path, &b.path)));
    files.truncate(MAX_LOCAL);
    files
}

/// The section's uncommitted files, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Locals {
    /// Not read yet for this checkout.
    #[default]
    Reading,
    Read(Vec<Local>),
    /// git could not say.
    Unread,
}

/// The Changes section's model: the checkout it is of, its local files, its rows' ticks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// The workspace's checkout the locals were read in.
    pub root: Option<String>,
    pub locals: Locals,
    /// Rows the user marked done, by area and path, each as it was then: changed since, it is not
    /// (`Model::changes_done`).
    pub done: std::collections::BTreeMap<Row, Seen>,
    /// The base the user picked for the branch group (`Model::changes_choices`), while its branch
    /// is checked out; the change read from it, the section's own (review lists keep theirs).
    pub pick: Option<Picked>,
    pub own: Option<std::sync::Arc<crate::review::Change>>,
    /// The pick that went (its parent merged): the default again, said while its branch is out.
    pub gone: Option<Picked>,
    /// Another of the task's pull requests the branch group shows (`Model::changes_prs`), by number:
    /// its change read from its commit, not checked out.
    pub pr: Option<u32>,
}

/// A picked base: its ref (`HEAD~1`: `review::LAST_COMMIT`), and the branch it was picked on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub base: String,
    pub branch: Option<String>,
}

/// A chip of the stack strip: the stack's base branch, a parent pull request, this checkout's, or
/// one stacked on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Root,
    Parent,
    Me,
    Child,
}

/// A chip: its place, its pull request's number (none: the root), its branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub place: Place,
    pub number: Option<u32>,
    pub name: String,
}

/// `me`'s stack among `prs` (the repository's open ones; a fork's is none of it): the root branch,
/// the parents farthest first, `me`, then those based on it. A parent is the one pull request whose
/// branch is the base; two, or a loop, end the walk. A fork's has no children: its branch is not
/// `origin`'s. e.g. #685 on #684's branch, #684 on main: `main › #684 › #685`.
pub(crate) fn stack(prs: &[crate::prs::Pr], me: &crate::prs::Pr) -> Vec<Chip> {
    let own = |pr: &&crate::prs::Pr| !pr.is_cross_repository && pr.number != me.number;
    let chip =
        |place, pr: &crate::prs::Pr| Some(Chip { place, number: Some(pr.number), name: pr.head_ref_name.clone()? });
    let mut parents = Vec::new();
    let mut base = me.base_ref_name.clone();
    while let Some(name) = base.take() {
        let on: Vec<&crate::prs::Pr> =
            prs.iter().filter(own).filter(|pr| pr.head_ref_name.as_deref() == Some(name.as_str())).collect();
        match on[..] {
            [parent] if !parents.iter().any(|p: &Chip| p.number == Some(parent.number)) => {
                parents.extend(chip(Place::Parent, parent));
                base = parent.base_ref_name.clone();
            }
            _ => {
                parents.push(Chip { place: Place::Root, number: None, name });
                break;
            }
        }
    }
    let on_me = |pr: &&crate::prs::Pr| pr.base_ref_name.is_some() && pr.base_ref_name == me.head_ref_name;
    let children = prs.iter().filter(own).filter(on_me).filter(|_| !me.is_cross_repository);
    parents.reverse();
    parents.into_iter().chain(chip(Place::Me, me)).chain(children.filter_map(|pr| chip(Place::Child, pr))).collect()
}

/// A base the branch group may be read from: its ref (none: the default, the pull request's base
/// or the default branch), its words, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub base: Option<String>,
    pub label: String,
    pub why: String,
}

/// The bases a branch may be read from, the default first. With a pull request (`stack`): it alone,
/// with each parent in turn, the whole stack; then the last commit. With none, the default branch.
pub(crate) fn choices(stack: &[Chip]) -> Vec<Choice> {
    let choice = |base: Option<&str>, label: String, why: String| Choice { base: base.map(String::from), label, why };
    let mut all = Vec::new();
    let me = stack.iter().position(|chip| chip.place == Place::Me);
    let number = |chip: &Chip| chip.number.map_or(chip.name.clone(), |n| format!("#{n}"));
    match me {
        Some(me) if me > 0 => {
            all.push(choice(None, "This pull request".into(), format!("vs {} · default", number(&stack[me - 1]))));
            // With the nearest parent, then down to each farther one: vs that one's base.
            for from in (1..me - 1).rev() {
                let with = if from + 1 == me - 1 {
                    number(&stack[from + 1])
                } else {
                    format!("{}–{}", number(&stack[from + 1]), number(&stack[me - 1]))
                };
                all.push(choice(
                    Some(&stack[from].name),
                    format!("With {with}"),
                    format!("vs {}", number(&stack[from])),
                ));
            }
            if me > 1 {
                let why = format!("{}–{} vs {}", number(&stack[1]), number(&stack[me]), stack[0].name);
                all.push(choice(Some(&stack[0].name), "The whole stack".into(), why));
            }
        }
        _ => all.push(choice(None, "The default branch".into(), "default".into())),
    }
    all.push(choice(Some(crate::review::LAST_COMMIT), "The last commit".into(), crate::review::LAST_COMMIT.into()));
    all
}

/// What a picked base is read from: the last commit, or a branch, `origin`'s first.
pub(crate) fn pick_bases(base: &str) -> Vec<String> {
    if base == crate::review::LAST_COMMIT {
        return vec![base.into()];
    }
    vec![format!("origin/{base}"), base.into()]
}

/// A row of the section: a file, by area and path.
pub type Row = (Area, String);

/// A row's change as it was marked done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Local(Local),
    Branch(crate::review::File),
}

/// The section's rows in the state: each one's area and status, never a path.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateRow {
    pub area: Area,
    pub status: Status,
    pub done: bool,
}

/// A line of an area's tree: a folder, or a file (its index among the paths given), each with its depth.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Folder { name: String, depth: usize },
    File { at: usize, depth: usize },
}

/// `paths` as a tree, as GitHub draws a change's: folders first, then files, each by name;
/// a folder with one folder and no file in it shares its line (`crates/app/src`).
fn tree(paths: &[&str]) -> Vec<Tree> {
    #[derive(Default)]
    struct Node<'a> {
        dirs: Vec<(&'a str, Node<'a>)>,
        files: Vec<(&'a str, usize)>,
        // A folder's place in `dirs`, by name: a wide folder is no linear search.
        by_name: std::collections::HashMap<&'a str, usize>,
    }
    let mut top = Node::default();
    for (at, path) in paths.iter().enumerate() {
        let (dirs, name) = path.rsplit_once('/').map_or((None, *path), |(d, n)| (Some(d), n));
        let mut node = &mut top;
        for part in dirs.into_iter().flat_map(|d| d.split('/')) {
            let i = match node.by_name.get(part) {
                Some(i) => *i,
                None => {
                    node.dirs.push((part, Node::default()));
                    node.by_name.insert(part, node.dirs.len() - 1);
                    node.dirs.len() - 1
                }
            };
            node = &mut node.dirs[i].1;
        }
        node.files.push((name, at));
    }
    fn walk(node: &mut Node, depth: usize, out: &mut Vec<Tree>) {
        node.dirs.sort_by(|a, b| natural(a.0, b.0));
        node.files.sort_by(|a, b| natural(a.0, b.0));
        for (name, dir) in &mut node.dirs {
            let mut name = name.to_string();
            let mut dir = dir;
            while dir.files.is_empty() && dir.dirs.len() == 1 {
                let (part, only) = &mut dir.dirs[0];
                name = format!("{name}/{part}");
                dir = only;
            }
            out.push(Tree::Folder { name, depth });
            walk(dir, depth + 1, out);
        }
        out.extend(node.files.iter().map(|(_, at)| Tree::File { at: *at, depth }));
    }
    let mut out = Vec::new();
    walk(&mut top, 0, &mut out);
    out
}

/// Each area's run of `rows` as its tree, a file's `at` its index in `rows`.
pub fn trees(rows: &[Row]) -> Vec<(Area, Vec<Tree>)> {
    let (mut out, mut start) = (Vec::new(), 0);
    for run in rows.chunk_by(|a, b| a.0 == b.0) {
        let paths: Vec<&str> = run.iter().map(|row| row.1.as_str()).collect();
        let lines = tree(&paths).into_iter().map(|line| match line {
            Tree::File { at, depth } => Tree::File { at: start + at, depth },
            folder => folder,
        });
        out.push((run[0].0, lines.collect()));
        start += run.len();
    }
    out
}

/// `path` in at most `max` letters (graphemes), cut as a person reads one: whole folders out of the
/// middle, the first and those nearest the file kept (`crates/…/model/old.rs`); then the first too
/// (`…/old.rs`); then the name alone, whole if it fits, else its middle out (`very_lo…name.rs`).
pub fn short_path(path: &str, max: usize) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let len = |s: &str| s.graphemes(true).count();
    if len(path) <= max {
        return path.to_string();
    }
    let parts: Vec<&str> = path.split('/').collect();
    let (name, folders) = parts.split_last().unwrap_or((&path, &[]));
    // The first folder, `…`, then the most folders nearest the file that fit.
    if let Some((first, middle)) = folders.split_first() {
        for keep in (0..middle.len()).rev() {
            let near = &middle[middle.len() - keep..];
            let cut = [&[*first, "…"][..], near, &[*name]].concat().join("/");
            if len(&cut) <= max {
                return cut;
            }
        }
    }
    let bare = format!("…/{name}");
    if len(&bare) <= max {
        return bare;
    }
    crate::talk::cut_middle(name, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_path_loses_whole_folders_from_its_middle_then_its_names_middle() {
        let path = "crates/ottospace-core/src/model/changes/old.rs";
        assert_eq!(short_path(path, 80), path, "one that fits is whole");
        assert_eq!(short_path(path, 30), "crates/…/model/changes/old.rs");
        assert_eq!(short_path(path, 23), "crates/…/changes/old.rs");
        assert_eq!(short_path(path, 15), "crates/…/old.rs");
        assert_eq!(short_path(path, 10), "…/old.rs");
        let long = "a/a_very_long_file_name_indeed.rs";
        assert_eq!(short_path(long, 11), "a_ver…ed.rs");
        assert_eq!(short_path("old.rs", 4), "o…rs", "no folder: the name's middle");
        assert_eq!(short_path("src/abcdefghijk", 12), "abcdefghijk", "a name that fits stays whole");
        assert_eq!(short_path("old.rs", 0), "", "no room: nothing");
        assert_eq!(short_path("a/ab\u{301}cdef\u{301}gh.rs", 6), "ab\u{301}….rs", "letters, not chars");
    }

    #[test]
    fn paths_make_a_tree_folders_first_a_lone_folder_chain_on_one_line() {
        let paths = ["Cargo.lock", "crates/app/src/web.rs", "crates/app/Cargo.toml", "scripts/a/t.jsonl", "README.md"];
        let got: Vec<String> = tree(&paths)
            .into_iter()
            .map(|line| match line {
                Tree::Folder { name, depth } => format!("{depth} {name}/"),
                Tree::File { at, depth } => format!("{depth} {}", paths[at].rsplit('/').next().unwrap_or_default()),
            })
            .collect();
        let want = [
            "0 crates/app/",
            "1 src/",
            "2 web.rs",
            "1 Cargo.toml",
            "0 scripts/a/",
            "1 t.jsonl",
            "0 Cargo.lock",
            "0 README.md",
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn status_splits_into_staged_unstaged_and_untracked() {
        let out = "M  src/a.rs\0MM src/b.rs\0 D old.md\0RM new.rs\0was.rs\0?? notes/\0?? x.txt\0UU c.rs\0A  ../up\0 R y.rs\0MM.txt\0";
        let files = parse_status(out);
        let got: Vec<(Area, &str, Status)> = files.iter().map(|f| (f.area, f.path.as_str(), f.status)).collect();
        assert_eq!(
            got,
            [
                (Area::Staged, "new.rs", Status::Renamed),
                (Area::Staged, "src/a.rs", Status::Modified),
                (Area::Staged, "src/b.rs", Status::Modified),
                (Area::Unstaged, "c.rs", Status::Modified),
                (Area::Unstaged, "new.rs", Status::Modified),
                (Area::Unstaged, "old.md", Status::Removed),
                (Area::Unstaged, "src/b.rs", Status::Modified),
                (Area::Unstaged, "y.rs", Status::Renamed),
                (Area::Untracked, "notes", Status::Added),
                (Area::Untracked, "x.txt", Status::Added),
            ],
            "a rename's old path is no row (either side's); `..` is no plain path"
        );
        let from = |area| files.iter().find(|f| (f.area, f.path.as_str()) == (area, "new.rs")).map(|f| f.from.clone());
        assert_eq!(from(Area::Staged), Some(Some("was.rs".into())));
        assert_eq!(from(Area::Unstaged), Some(None), "the renaming side's alone");
        let y = files.iter().find(|f| f.path == "y.rs").and_then(|f| f.from.as_deref());
        assert_eq!(y, Some("MM.txt"));
        let conflicts: Vec<&str> = files.iter().filter(|f| f.conflict).map(|f| f.path.as_str()).collect();
        assert_eq!(conflicts, ["c.rs"]);
    }
}
