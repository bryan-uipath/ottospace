//! The Changes section: the workspace's checkout, its uncommitted files as `git
//! status` splits them (staged, unstaged, untracked), above its branch's change from its base
//! (`review::Change`, the review list's read). Read-only. Pure: the shell runs git; the state has
//! counts, never a path. Design: `docs/ai/review/plan.md`.

use serde::{Deserialize, Serialize};

use crate::explorer::{listable, natural};
use crate::review::Status;

/// The most local files kept: past them the rest is not listed.
pub const MAX_LOCAL: usize = 2000;

/// Where a row's change is: in the index, in the working tree, untracked, any of these since the last commit
/// (the code view's, `rail_review`), or committed on the branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Staged,
    Unstaged,
    Untracked,
    Uncommitted,
    Branch,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Area::Staged => "Staged",
            Area::Unstaged => "Unstaged",
            Area::Untracked => "Untracked",
            Area::Uncommitted => "Uncommitted",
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
    /// What git says it is (its modes and blob ids), then, not staged, the file's time and size (the
    /// shell's): another once the change is.
    #[serde(default)]
    pub seen: String,
}

/// `git status --porcelain=v2 -z`: `1 XY sub mH mI mW hH hI path`; a rename's `2 … hI score path`, its
/// old path after it; a conflict's `u XY sub m1 m2 m3 mW h1 h2 h3 path`; `? path` untracked. `X` is the
/// index's (staged), `Y` the working tree's (unstaged). A file staged and changed again is in both. A
/// conflict is unstaged. Only plain paths; at most `MAX_LOCAL`, by area then name.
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
        let fields = match record.as_bytes().first() {
            Some(b'1') => 9,
            Some(b'2') => 10,
            Some(b'u') => 11,
            Some(b'?') => 2,
            _ => continue,
        };
        let said: Vec<&str> = record.splitn(fields, ' ').collect();
        // Either side's rename or copy (`.R` an intent-to-add's) has its old path next.
        let from = (fields == 10).then(|| parts.next()).flatten();
        if said.len() < fields {
            continue;
        }
        let path = said[fields - 1];
        let (x, y) = match said[1].as_bytes() {
            [x, y] if fields > 2 => (*x, *y),
            _ => (b'?', b'?'),
        };
        let from = from.filter(|from| from.split('/').all(listable)).map(str::to_string);
        let path = path.trim_end_matches('/');
        if path.is_empty() || !path.split('/').all(listable) {
            continue;
        }
        // The old path is the renaming side's alone (`RM`: the staged row's).
        let local = |area, status, side: u8, seen: String| Local {
            path: path.to_string(),
            area,
            status,
            from: from.clone().filter(|_| matches!(side, b'R' | b'C')),
            conflict: false,
            seen,
        };
        if (x, y) == (b'?', b'?') {
            files.push(local(Area::Untracked, Status::Added, y, String::new()));
            continue;
        }
        // A conflict is the working tree's to settle.
        if fields == 11 {
            let seen = said[2..10].join(" ");
            files.push(Local { conflict: true, ..local(Area::Unstaged, Status::Modified, y, seen) });
            continue;
        }
        // Staged: from the commit's blob to the index's. Not: from the index's to the file.
        let [mh, mi, mw, hh, hi] = [said[3], said[4], said[5], said[6], said[7]];
        files.extend(letter(x).map(|status| local(Area::Staged, status, x, [mh, mi, hh, hi].join(" "))));
        files.extend(letter(y).map(|status| local(Area::Unstaged, status, y, [mi, mw, hi].join(" "))));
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

/// The Changes section's model: the checkout it is of, its local files, its branch's base.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// The workspace's checkout the locals were read in.
    pub root: Option<String>,
    pub locals: Locals,
}

/// What the user picked to see of a checkout's change, everywhere it shows (Changes, Review, the city,
/// the second display), while the branch it was picked on is checked out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    pub branch: Option<String>,
    /// Another pull request (`Model::stack_prs`), read from its commit, not checked out.
    pub pr: Option<u32>,
    /// Its base (`Model::base_choices`), a ref (`HEAD~1`: `review::LAST_COMMIT`); none: its own.
    pub base: Option<String>,
    /// The whole stack as one change, from under it to its top; `pr`: the one to go back to.
    pub whole: bool,
    /// What was picked went (merged): the default again, said while its branch is out.
    pub gone: bool,
    /// Picked just now, its change not read yet: then the open diffs of the checkout's change follow it.
    pub(crate) fresh: bool,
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
/// the parents farthest first, `me`, then those over it, each under those based on it. A parent is the one pull request whose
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
    parents.reverse();
    parents.extend(chip(Place::Me, me));
    // Depth first: a fork's one branch whole, then the next.
    let mut over: Vec<&crate::prs::Pr> = children(prs, me);
    over.reverse();
    let mut seen: Vec<u32> = parents.iter().filter_map(|chip| chip.number).collect();
    while let Some(pr) = over.pop() {
        if seen.contains(&pr.number) {
            continue;
        }
        seen.push(pr.number);
        parents.extend(chip(Place::Child, pr));
        over.extend(children(prs, pr).into_iter().rev());
    }
    parents
}

/// Whether a pull request is stacked: on another's branch, or another on its. Only then a strip.
pub fn stacked(stack: &[Chip]) -> bool {
    stack.iter().any(|chip| matches!(chip.place, Place::Parent | Place::Child))
}

/// A part of the strip on one row: a chip, by its place, or a `…` for those from one place to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bit {
    Chip(usize),
    Fold(usize, usize),
}

/// Chips `widths` wide on one row of `room`: all if they fit (with `spare`, room only a whole row has), else the first, the last, the one that shows (`me`)
/// and its neighbours as far as there is room, a `…` of width `more` for each run left out.
/// e.g. `main › … › #1723 › #1724 › #1725 › … › #1730`.
pub fn fold(widths: &[f32], me: usize, more: f32, room: f32, spare: f32) -> Vec<Bit> {
    let bits = |kept: &[bool]| {
        let mut all: Vec<Bit> = Vec::new();
        for (at, kept) in kept.iter().enumerate() {
            match all.last_mut() {
                _ if *kept => all.push(Bit::Chip(at)),
                Some(Bit::Fold(_, to)) => *to = at,
                _ => all.push(Bit::Fold(at, at)),
            }
        }
        all
    };
    let fits = |kept: &[bool], room: f32| {
        let width = |bit: &Bit| match bit {
            Bit::Chip(at) => widths[*at],
            Bit::Fold(..) => more,
        };
        bits(kept).iter().map(width).sum::<f32>() <= room
    };
    let all = vec![true; widths.len()];
    if fits(&all, room + spare) {
        return bits(&all);
    }
    let mut kept: Vec<bool> = (0..widths.len()).map(|at| at == me).collect();
    let mut keep = |at: usize| {
        // One kept stays: the ends may be `me`, or beside it.
        if !kept[at] {
            kept[at] = true;
            kept[at] = fits(&kept, room);
        }
    };
    let last = widths.len() - 1;
    // Its neighbours before the ends: what it is on, and what is on it.
    let near = (1..=last).flat_map(|by| [me.checked_sub(by), Some(me + by).filter(|at| *at <= last)]).flatten();
    let near: Vec<usize> = near.collect();
    near.iter().take(2).chain(&[last, 0]).chain(near.iter().skip(2)).for_each(|at| keep(*at));
    bits(&kept)
}

/// The pull requests based on `pr`'s branch. A fork's: none, its branch is not `origin`'s.
pub(crate) fn children<'a>(prs: &'a [crate::prs::Pr], pr: &crate::prs::Pr) -> Vec<&'a crate::prs::Pr> {
    let on = |other: &&crate::prs::Pr| {
        let based = other.base_ref_name.is_some() && other.base_ref_name == pr.head_ref_name;
        based && !other.is_cross_repository && other.number != pr.number
    };
    prs.iter().filter(on).filter(|_| !pr.is_cross_repository).collect()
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
/// with each parent in turn, with all under it; then the last commit. With none, the default branch.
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
                all.push(choice(Some(&stack[0].name), "With all under it".into(), why));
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

/// Whether a change read from `base` is from the branch `of`, whichever's copy.
pub(crate) fn reads_from(base: &str, of: &str) -> bool {
    crate::review::ours_branch(base) == Some(of) || pick_bases(of).iter().any(|b| b == base)
}

/// A row of the section: a file, by area and path.
pub type Row = (Area, String);

/// A change the user ticked: its checkout, area and path, and what it was then (`Local::seen`,
/// `File::seen`). Changed since, it is not ticked; changed back, it is.
pub type Done = (String, Area, String, String);

pub(crate) const DONE_USERS: &str = "only the user marks a file done";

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
pub(crate) fn tree(paths: &[&str]) -> Vec<Tree> {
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
        let m = "N... 100644 100644 100644 h1 i1";
        let out = [
            format!("1 M. {m} src/a.rs"),
            format!("1 MM {m} src/b.rs"),
            format!("1 .D {m} old.md"),
            format!("2 RM {m} R100 new.rs\0was.rs"),
            "? notes/".into(),
            "? x y.txt".into(),
            "u UU N... 100644 100644 100644 100644 h1 h2 h3 c.rs".into(),
            format!("1 A. {m} ../up"),
            format!("2 .R {m} R90 y.rs\0MM.txt"),
            "1 M. short".into(),
        ];
        let files = parse_status(&out.join("\0"));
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
                (Area::Untracked, "x y.txt", Status::Added),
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
        // Each side's own ids: staging the rest of b.rs changes both, saving it neither.
        let seen: Vec<&str> = files.iter().filter(|f| f.path == "src/b.rs").map(|f| f.seen.as_str()).collect();
        assert_eq!(seen, ["100644 100644 h1 i1", "100644 100644 i1"]);
    }
}
