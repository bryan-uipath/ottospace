//! `task_evidence`: a task's agent attaches a file as verification evidence, or lists its task's.
//! The shell checks where the file is, copies it into `<home>/evidence/<task>/` and reads the
//! checkout's commit; the core keeps the record (`ottospace_core::evidence`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;

use gpui::{Context, Window};
use ottospace_core::evidence::{self, Kind, Proof};
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::{Action, Origin};
use serde_json::{Value, json};

use crate::{Workspace, child, collect, config, control, now_ms};

/// A `task_evidence` request's fields.
pub(crate) struct Ask {
    pub(crate) id: Option<TaskId>,
    pub(crate) path: Option<String>,
    pub(crate) kind: Option<Kind>,
    pub(crate) summary: Option<String>,
}

/// What an attach found: the copy's name and the checkout's commit and tree.
struct Copied {
    name: String,
    file: String,
    commit: Option<String>,
    dirty: bool,
    tree: Option<String>,
}

impl Workspace {
    pub(crate) fn serve_evidence(
        &mut self,
        ask: Ask,
        pass: Option<&crate::pass::Pass>,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let task = match (ask.id, self.caller(pass)) {
            (_, Caller::Unknown) => Err("this pass is no running agent's: no evidence attached"),
            (Some(id), Caller::Task(own)) if id != own => {
                Err("a task's agent attaches and lists its own task's evidence")
            }
            (_, Caller::Task(own)) | (Some(own), Caller::Anyone) => Ok(own),
            (None, Caller::Anyone) => Err("name a task: {\"cmd\":\"task_evidence\",\"id\":7}"),
        };
        let task = task.and_then(|id| self.model.tasks.get(id).map(|_| id).ok_or("no such task"));
        let dir = config::evidence_dir().ok_or("no folder to keep evidence in (a test run names OTTOSPACE_HOME)");
        let (task, dir) = match task.and_then(|task| Ok((task, dir?.join(task.to_string())))) {
            Ok(found) => found,
            Err(why) => return drop(reply.send(control::error(why))),
        };
        let checkout = self.model.task_worktree(task).map(PathBuf::from);
        let Some(path) = ask.path else {
            let kept: Vec<Proof> = self.model.evidence.of(task).cloned().collect();
            let list = cx.background_executor().spawn(async move { list(task, &kept, checkout.as_deref(), &dir) });
            cx.background_executor().spawn(async move { drop(reply.send(list.await)) }).detach();
            return;
        };
        let (Some(kind), Some(summary)) = (ask.kind, ask.summary) else {
            return drop(reply.send(control::error("attaching takes kind and summary with path")));
        };
        let name = Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if let Some(why) = evidence::refusal(kind, &name, &summary) {
            return drop(reply.send(control::error(&why)));
        }
        let home = config::get().home.clone();
        let at = now_ms();
        let work = cx.background_executor().spawn(async move {
            let copied = attach(&path, checkout.as_deref(), home.as_deref(), &dir, at)?;
            let (commit, dirty) = checkout.as_deref().map(commit).unwrap_or_default();
            let tree = checkout.as_deref().and_then(tree);
            Ok::<_, String>(Copied { commit, dirty, tree, ..copied })
        });
        cx.spawn_in(window, async move |this, cx| {
            let copied = match work.await {
                Ok(copied) => copied,
                Err(why) => return drop(reply.send(control::error(&why))),
            };
            let proof = Proof {
                task,
                n: 0,
                kind,
                summary,
                name: copied.name,
                file: copied.file,
                commit: copied.commit,
                dirty: copied.dirty,
                tree: copied.tree,
                at,
                created: None,
            };
            let file = proof.file.clone();
            let answer = this.update_in(cx, |this, window, cx| {
                let error = this.error.clone();
                this.dispatch(Action::EvidenceAdd { proof: Box::new(proof) }, Origin::Socket, window, cx);
                let kept = this.model.evidence.of(task).find(|p| p.file == file).cloned();
                let dir = config::evidence_dir().map(|dir| dir.join(task.to_string())).unwrap_or_default();
                // Its index not written: kept for now, gone after a restart. Say so.
                let unsaved = this.error.as_ref().filter(|e| this.error != error && e.starts_with("evidence:"));
                match (kept, unsaved) {
                    (Some(_), Some(why)) => control::error(&format!("{why}: kept until ottospace quits, not saved")),
                    (Some(p), None) => json!({ "ok": true, "evidence": row(&p, &dir, None, true) }).to_string(),
                    // Refused (its task gone meanwhile): its copy goes.
                    (None, _) => {
                        let _ = std::fs::remove_file(dir.join(&file));
                        control::error("the evidence was not kept: its task is gone")
                    }
                }
            });
            let _ = reply.send(answer.unwrap_or_else(|_| control::error("ottospace closed")));
        })
        .detach();
    }
}

/// A task's evidence, each with its status against the checkout's tracked files now.
fn list(task: TaskId, kept: &[Proof], checkout: Option<&Path>, dir: &Path) -> String {
    let head = checkout.and_then(child::git_head);
    let now = checkout.and_then(tree);
    let rows: Vec<Value> = kept.iter().map(|p| row(p, dir, now.as_deref(), false)).collect();
    json!({ "ok": true, "task": task, "head": head, "evidence": rows }).to_string()
}

/// A record as a reply gives it: where its copy is and, listed, its status.
fn row(p: &Proof, dir: &Path, tree: Option<&str>, attached: bool) -> Value {
    let copy = dir.join(&p.file);
    let mut row = json!({
        "n": p.n, "kind": p.kind, "summary": p.summary, "name": p.name, "path": copy,
        "commit": p.commit, "dirty": p.dirty, "at": p.at,
    });
    if !attached {
        row["status"] = json!(p.status(tree, copy.is_file()));
    }
    row
}

/// Checks `path` and copies it into `dir`: absolute, a regular file of at most `MAX_BYTES`,
/// resolved inside the task's checkout (never the evidence folder), or in `$TMPDIR` outside
/// ottospace's `home` (a test run's is there). A checkout may lie in `home`: its worktrees do.
fn attach(path: &str, checkout: Option<&Path>, home: Option<&Path>, dir: &Path, at: u64) -> Result<Copied, String> {
    if !path.starts_with('/') {
        return Err(format!("{path}: an absolute path"));
    }
    let resolved = std::fs::canonicalize(path).map_err(|_| format!("no file at {path}"))?;
    let real = |p: Option<&Path>| Some(std::fs::canonicalize(p?).ok()?.to_string_lossy().into_owned());
    let (checkout, home, kept) = (real(checkout), real(home), real(config::evidence_dir().as_deref()));
    let tmp = real(Some(&std::env::temp_dir())).unwrap_or_default();
    let at_path = resolved.to_string_lossy();
    if !evidence::reachable(&at_path, checkout.as_deref(), &tmp, home.as_deref(), kept.as_deref()) {
        return Err(format!("{path}: evidence is a file in the task's checkout or $TMPDIR"));
    }
    let (opened, len) = collect::open_plain(&resolved).ok_or_else(|| format!("{path}: not a regular file"))?;
    let too_big = || format!("{path}: larger than {} MB", evidence::MAX_BYTES >> 20);
    if len > evidence::MAX_BYTES {
        return Err(too_big());
    }
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    // Unique in its folder: two attaches in one millisecond get two copies.
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let file = format!("{at}-{}.{ext}", SEQ.fetch_add(1, Ordering::Relaxed));
    // A file still growing (a log being written) stops at the cap, refused.
    let copied = copy(&mut opened.take(evidence::MAX_BYTES + 1), dir, &file);
    match copied.map_err(|err| format!("evidence: could not copy {path}: {err}"))? {
        n if n > evidence::MAX_BYTES => Err(too_big()),
        _ => Ok(Copied { name, file, commit: None, dirty: false, tree: None }),
    }
}

/// Writes `from` into `dir/file` (0600), whole or not at all; past `MAX_BYTES`, not at all. The
/// bytes read.
fn copy(from: &mut impl std::io::Read, dir: &Path, file: &str) -> std::io::Result<u64> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let draft = dir.join(format!(".{file}.tmp"));
    let mut write = || {
        let mut to = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)?;
        let n = std::io::copy(from, &mut to)?;
        to.sync_all()?;
        if n <= evidence::MAX_BYTES {
            std::fs::rename(&draft, dir.join(file))?;
        }
        Ok(n)
    };
    let written = write();
    let _ = std::fs::remove_file(&draft); // gone already once renamed
    written
}

/// The checkout's `HEAD` and whether tracked files changed since. No commit when git cannot say
/// either: a proof is never `current` on a guess.
fn commit(checkout: &Path) -> (Option<String>, bool) {
    let Some(head) = child::git_head(checkout) else { return (None, false) };
    let mut diff = child::git_read(checkout);
    diff.args(["diff", "--quiet", "HEAD", "--"]);
    // `--quiet`: 0 clean, 1 changed (nothing said), else an error on stderr.
    match child::run(diff, std::time::Duration::from_secs(30), 4096) {
        Ok(said) if said.ok => (Some(head), false),
        Ok(said) if said.err.trim().is_empty() => (Some(head), true),
        _ => (None, false),
    }
}

/// The tracked files' contents as on disk, hashed: `HEAD`'s with its uncommitted changes. The same
/// files hash the same, committed or not (verified, then committed: still current). `None`: git
/// cannot say.
fn tree(checkout: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let git = |args: &[&str]| {
        let mut git = child::git_read(checkout);
        git.args(args);
        let said = child::run(git, std::time::Duration::from_secs(30), 64 << 20).ok().filter(|said| said.ok)?;
        Some(said.out)
    };
    // Path to blob, `HEAD`'s (`-z`: any name), e.g. "100644 blob 3b18e5\tsrc/a.rs".
    let listed = git(&["ls-tree", "-r", "-z", "HEAD"])?;
    let mut files = std::collections::BTreeMap::new();
    for entry in listed.split('\0').filter(|e| !e.is_empty()) {
        let (meta, path) = entry.split_once('\t')?;
        files.insert(path.to_string(), meta.rsplit(' ').next()?.to_string());
    }
    // Changed since: deleted ones go; the rest hashed as `git add` would (no object written).
    let changed = git(&["diff", "--no-renames", "--name-only", "-z", "HEAD", "--"])?;
    let mut on_disk = Vec::new();
    for path in changed.split('\0').filter(|p| !p.is_empty()) {
        match std::fs::symlink_metadata(checkout.join(path)) {
            Ok(meta) if meta.is_dir() => {} // a submodule: its commit, as `HEAD` has it
            Ok(_) => on_disk.push(path),
            Err(_) => drop(files.remove(path)),
        }
    }
    for some in on_disk.chunks(200) {
        let hashed = git(&[&["hash-object", "--"][..], some].concat())?;
        let blobs: Vec<&str> = hashed.lines().collect();
        if blobs.len() != some.len() {
            return None;
        }
        files.extend(some.iter().zip(blobs).map(|(path, blob)| (path.to_string(), blob.to_string())));
    }
    let mut sum = Sha256::new();
    for (path, blob) in &files {
        sum.update(format!("{path}\0{blob}\n"));
    }
    Some(format!("{:x}", sum.finalize()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let mut git = Command::new("git");
        git.arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args);
        git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        assert!(git.output().unwrap().status.success(), "git {args:?}");
    }

    /// The tree hash follows the tracked files' contents: a commit of them keeps it, an edit, a
    /// deletion or a new tracked file changes it, an untracked file does not.
    #[test]
    fn the_tree_is_the_tracked_files_committed_or_not() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-evidence-tree-{}", std::process::id()));
        let at: &Path = &dir;
        git(at, &["init", "-q", "-b", "main"]);
        std::fs::write(at.join("a.rs"), "one\n").unwrap();
        git(at, &["add", "a.rs"]);
        git(at, &["commit", "-q", "-m", "x"]);
        let first = super::tree(at).unwrap();
        std::fs::write(at.join("untracked.log"), "x").unwrap();
        assert_eq!(super::tree(at).unwrap(), first, "an untracked file is not verified code");
        std::fs::write(at.join("a.rs"), "two\n").unwrap();
        let edited = super::tree(at).unwrap();
        assert_ne!(edited, first);
        git(at, &["commit", "-q", "-am", "y"]);
        assert_eq!(super::tree(at).unwrap(), edited, "committed as verified: the same");
        std::fs::remove_file(at.join("a.rs")).unwrap();
        assert_ne!(super::tree(at).unwrap(), edited);
        git(at, &["checkout", "-q", "--", "a.rs"]);
        std::fs::write(at.join("b.rs"), "new\n").unwrap();
        git(at, &["add", "b.rs"]);
        assert_ne!(super::tree(at).unwrap(), edited);
    }

    #[test]
    fn no_tree_without_a_commit() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-evidence-none-{}", std::process::id()));
        git(&dir, &["init", "-q"]);
        assert_eq!(super::tree(&dir), None);
    }
}
