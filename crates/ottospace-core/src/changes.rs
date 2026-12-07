//! The Changes section (`changes` flag): the workspace's checkout, its uncommitted files as `git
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
    /// Rows opened, by area and path: dimmed and ticked.
    pub read: std::collections::BTreeSet<(Area, String)>,
}

/// A row of the section: a file, by area and path.
pub type Row = (Area, String);

/// The section's rows in the state: each one's area and status, never a path.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateRow {
    pub area: Area,
    pub status: Status,
    pub read: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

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
