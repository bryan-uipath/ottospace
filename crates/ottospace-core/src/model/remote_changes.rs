//! A task's changes for a remote device (dev transport, `GET tasks/<id>/changes`): which checkout
//! and bases the shell reads them from (the review list's reader), and the plain views of the list
//! and of one file's diff. Pure: the shell runs git.

use serde::Serialize;

use super::Model;
use crate::diff::Sign;
use crate::review::{File, Patch, Row, Status, bases, order};
use crate::tasks::TaskId;

/// The most lines of one file's diff a device gets: past them it is `truncated`.
pub const MAX_LINES: usize = 2000;

/// What the shell reads a task's change from: its checkout, and the bases to try in turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeAsk {
    pub root: String,
    pub bases: Vec<String>,
}

/// A task's change from its base, in the review list's reading order.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Changes {
    pub task: TaskId,
    /// The base it is read from (`origin/main`); null: none git has, and no files.
    pub base: Option<String>,
    pub files: Vec<Changed>,
    pub totals: Totals,
    /// More files than the review list keeps (`review::MAX_FILES`).
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Changed {
    /// From the checkout's top.
    pub path: String,
    /// A rename's old path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// `added`, `modified`, `renamed`, `removed`.
    pub kind: Status,
    pub added: u32,
    pub removed: u32,
    /// Git says it differs as bytes: no lines.
    pub binary: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Totals {
    pub files: usize,
    pub added: u32,
    pub removed: u32,
}

/// One file's diff as hunks of lines.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FileDiff {
    pub task: TaskId,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub kind: Status,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    /// `MAX_LINES`, said so a device knows where a cut falls.
    pub max_lines: usize,
    /// Lines past `MAX_LINES`, or past what the viewer reads, are left out.
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hunk {
    /// The unchanged lines before it, folded.
    pub skipped: u32,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiffLine {
    /// `context`, `add`, `remove`.
    pub kind: &'static str,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

impl Model {
    /// Where task `task`'s change is read: its listed checkout (`task_worktree`), from its pull
    /// request's base, else the default branch, as the review list reads one. `None`: no such
    /// task, or no listed checkout.
    pub fn remote_change_ask(&self, task: TaskId) -> Option<ChangeAsk> {
        self.tasks.get(task)?;
        let root = self.task_worktree(task).filter(|root| crate::viewer::sound(root))?;
        let pr = self.checkout_pr(root).and_then(|pr| pr.base_ref_name.as_deref());
        Some(ChangeAsk { root: root.to_string(), bases: bases(pr) })
    }
}

/// Task `task`'s change as read (`base`, `files`; `cut` past `MAX_FILES`), in reading order: by
/// folder, a test after its code, generated files last.
pub fn changes(task: TaskId, base: Option<String>, files: &[File], cut: bool) -> Changes {
    let (groups, made) = order(files);
    let at = groups.into_iter().flat_map(|(_, at)| at).chain(made);
    let files: Vec<Changed> = at
        .map(|at| &files[at])
        .map(|f| Changed {
            path: f.path.clone(),
            from: f.from.clone(),
            kind: f.status,
            added: f.added,
            removed: f.removed,
            binary: f.binary,
        })
        .collect();
    let totals = Totals {
        files: files.len(),
        added: files.iter().map(|f| f.added).sum(),
        removed: files.iter().map(|f| f.removed).sum(),
    };
    Changes { task, base, files, totals, truncated: cut }
}

/// The file of `files` at `path`, exactly: a device names only a file of the list (never an
/// absolute path, `..`, or one not changed).
pub fn listed<'a>(files: &'a [File], path: &str) -> Option<&'a File> {
    let plain = !path.is_empty() && path.split('/').all(crate::explorer::listable);
    files.iter().find(|f| plain && f.path == path)
}

/// `file`'s diff from `patch` (none: binary, or no line changed); `cut`: git said more than the
/// viewer reads.
pub fn file_diff(task: TaskId, file: &File, patch: Option<&Patch>, cut: bool) -> FileDiff {
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut lines, mut truncated) = (0, cut || patch.is_some_and(|p| p.cut));
    for row in patch.map_or(&[][..], |p| &p.rows) {
        match row {
            Row::Hunk { skipped, old, new } => {
                hunks.push(Hunk { skipped: *skipped, old_start: *old, new_start: *new, lines: Vec::new() })
            }
            Row::Line { sign, old, new, text } => {
                if lines == MAX_LINES {
                    truncated = true;
                    break;
                }
                let kind = match sign {
                    Sign::Added => "add",
                    Sign::Removed => "remove",
                    _ => "context",
                };
                let line = DiffLine { kind, old: *old, new: *new, text: text.clone() };
                if let Some(hunk) = hunks.last_mut() {
                    hunk.lines.push(line);
                    lines += 1;
                }
            }
        }
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    let binary = file.binary || patch.is_some_and(|p| p.binary);
    FileDiff {
        task,
        path: file.path.clone(),
        from: file.from.clone(),
        kind: file.status,
        binary,
        hunks,
        max_lines: MAX_LINES,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Repo};
    use crate::tasks::State;

    const ROOT: &str = "/code/app";

    fn file(path: &str, status: Status, added: u32, removed: u32) -> File {
        File {
            path: path.into(),
            from: None,
            status,
            added,
            removed,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        }
    }

    /// Task 1, in listed checkout `ROOT`.
    fn model() -> Model {
        let mut m = Model::default();
        let repo = Repo { name: "app".into(), path: ROOT.into(), branch: Some("feature".into()), worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] });
        m.update(Action::TaskAdd {
            title: "Fix it".into(),
            priority: 3,
            state: State::Triaged,
            tab: None,
            assign: Default::default(),
        });
        m
    }

    #[test]
    fn a_tasks_change_is_read_from_its_listed_checkout_only() {
        let mut m = model();
        assert_eq!(m.remote_change_ask(1), None, "no folder: no checkout");
        m.tasks.list[0].repo = Some(format!("{ROOT}/src"));
        assert_eq!(m.remote_change_ask(1), Some(ChangeAsk { root: ROOT.into(), bases: bases(None) }));
        m.tasks.list[0].repo = Some("/elsewhere".into());
        assert_eq!(m.remote_change_ask(1), None, "a folder Repos does not list");
        assert_eq!(m.remote_change_ask(9), None);
    }

    #[test]
    fn the_list_is_in_reading_order_with_totals() {
        let files = [
            file("Cargo.lock", Status::Modified, 300, 20),
            file("src/store_test.rs", Status::Added, 5, 0),
            File { from: Some("old.md".into()), ..file("README.md", Status::Renamed, 2, 1) },
            file("src/store.rs", Status::Modified, 40, 3),
        ];
        let view = changes(1, Some("main".into()), &files, false);
        let paths: Vec<&str> = view.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["README.md", "src/store.rs", "src/store_test.rs", "Cargo.lock"]);
        assert_eq!(view.totals, Totals { files: 4, added: 347, removed: 24 });
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["files"][0]["kind"], "renamed");
        assert_eq!(json["files"][0]["from"], "old.md");
        assert!(json["files"][1].get("from").is_none());
    }

    #[test]
    fn only_a_listed_path_is_read() {
        let files = [file("src/a.rs", Status::Modified, 1, 1)];
        assert!(listed(&files, "src/a.rs").is_some());
        for bad in ["/code/app/src/a.rs", "../src/a.rs", "src/../src/a.rs", "src/b.rs", "", "src/a.rs/"] {
            assert_eq!(listed(&files, bad), None, "{bad}");
        }
    }

    #[test]
    fn a_files_diff_is_hunks_of_lines_cut_at_the_cap() {
        let patch = crate::review::parse(
            "diff --git a/a.rs b/a.rs\n@@ -1,2 +1,2 @@\n keep\n-old\n+new\n@@ -40 +40,2 @@\n x\n+y\n",
        );
        let f = file("a.rs", Status::Modified, 2, 1);
        let diff = file_diff(1, &f, Some(&patch), false);
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!((diff.hunks[0].old_start, diff.hunks[0].new_start, diff.hunks[1].skipped), (1, 1, 37));
        let kinds: Vec<&str> = diff.hunks[0].lines.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, ["context", "remove", "add"]);
        assert_eq!(diff.hunks[0].lines[1], DiffLine { kind: "remove", old: Some(2), new: None, text: "old".into() });
        assert!(!diff.truncated);
        // Past the cap: cut, and said.
        let long: String = (0..MAX_LINES + 5).map(|n| format!("+{n}\n")).collect();
        let patch = crate::review::parse(&format!("@@ -0,0 +1,{} @@\n{long}", MAX_LINES + 5));
        let diff = file_diff(1, &f, Some(&patch), false);
        assert_eq!((diff.hunks[0].lines.len(), diff.truncated, diff.max_lines), (MAX_LINES, true, MAX_LINES));
        // Binary, or no lines: no hunks.
        let bytes = File { binary: true, ..f.clone() };
        assert_eq!((file_diff(1, &bytes, None, false).binary, file_diff(1, &f, None, false).hunks.len()), (true, 0));
    }
}
