//! `task_evidence`: a task's agent attaches a file as verification evidence, or lists its task's.
//! The shell checks where the file is, copies it into `<home>/evidence/<task>/` and reads the
//! checkout's commit; the core keeps the record (`ottospace_core::evidence`). Nothing leaves this
//! Mac: sharing is the user's alone, and only marks a record.

use std::io::Write;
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

/// What an attach found: the copy's name and the checkout's commit.
struct Copied {
    name: String,
    file: String,
    commit: Option<String>,
    dirty: bool,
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
        let roots = checkout.iter().cloned().chain([std::env::temp_dir()]).collect();
        let denied = config::get().home.iter().cloned().collect();
        let at = now_ms();
        let work = cx.background_executor().spawn(async move {
            let copied = attach(&path, roots, denied, &dir, at)?;
            let (commit, dirty) = checkout.as_deref().map(commit).unwrap_or_default();
            Ok::<_, String>(Copied { commit, dirty, ..copied })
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
                at,
                shared: false,
            };
            let answer = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::EvidenceAdd { proof: Box::new(proof) }, Origin::Socket, window, cx);
                let kept = this.model.evidence.of(task).filter(|p| p.at == at).last().cloned();
                let dir = config::evidence_dir().map(|dir| dir.join(task.to_string())).unwrap_or_default();
                match kept {
                    Some(p) => json!({ "ok": true, "evidence": row(&p, &dir, None, true) }).to_string(),
                    None => control::error("the evidence was not kept: its task is gone"),
                }
            });
            let _ = reply.send(answer.unwrap_or_else(|_| control::error("ottospace closed")));
        })
        .detach();
    }
}

/// A task's evidence, each with its status against the checkout's `HEAD` now.
fn list(task: TaskId, kept: &[Proof], checkout: Option<&Path>, dir: &Path) -> String {
    let head = checkout.and_then(|checkout| commit(checkout).0);
    let rows: Vec<Value> = kept.iter().map(|p| row(p, dir, head.as_deref(), false)).collect();
    json!({ "ok": true, "task": task, "head": head, "evidence": rows }).to_string()
}

/// A record as a reply gives it: where its copy is and, listed, its status.
fn row(p: &Proof, dir: &Path, head: Option<&str>, attached: bool) -> Value {
    let copy = dir.join(&p.file);
    let mut row = json!({
        "n": p.n, "kind": p.kind, "summary": p.summary, "name": p.name, "path": copy,
        "commit": p.commit, "dirty": p.dirty, "at": p.at, "shared": p.shared,
    });
    if !attached {
        row["status"] = json!(p.status(head, copy.is_file()));
    }
    row
}

/// Checks `path` and copies it into `dir`: absolute, a regular file of at most `MAX_BYTES`,
/// resolved inside a root and outside what is denied.
fn attach(path: &str, roots: Vec<PathBuf>, denied: Vec<PathBuf>, dir: &Path, at: u64) -> Result<Copied, String> {
    if !path.starts_with('/') {
        return Err(format!("{path}: an absolute path"));
    }
    let resolved = std::fs::canonicalize(path).map_err(|_| format!("no file at {path}"))?;
    let resolve = |paths: Vec<PathBuf>| -> Vec<String> {
        paths.iter().filter_map(|p| std::fs::canonicalize(p).ok()).map(|p| p.to_string_lossy().into_owned()).collect()
    };
    if !evidence::allowed(&resolved.to_string_lossy(), &resolve(roots), &resolve(denied)) {
        return Err(format!("{path}: evidence is a file in the task's checkout or $TMPDIR"));
    }
    let (mut opened, len) = collect::open_plain(&resolved).ok_or_else(|| format!("{path}: not a regular file"))?;
    if len > evidence::MAX_BYTES {
        return Err(format!("{path}: larger than {} MB", evidence::MAX_BYTES >> 20));
    }
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    // Unique in its folder: two attaches in one millisecond get two copies.
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let file = format!("{at}-{}.{ext}", SEQ.fetch_add(1, Ordering::Relaxed));
    copy(&mut opened, dir, &file).map_err(|err| format!("evidence: could not copy {path}: {err}"))?;
    Ok(Copied { name, file, commit: None, dirty: false })
}

/// Writes `from` into `dir/file` (0600), whole or not at all.
fn copy(from: &mut std::fs::File, dir: &Path, file: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let draft = dir.join(format!(".{file}.tmp"));
    let mut to = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)?;
    std::io::copy(from, &mut to)?;
    to.flush()?;
    std::fs::rename(&draft, dir.join(file))
}

/// The checkout's `HEAD` and whether tracked files changed since. `(None, false)`: git could not say.
fn commit(checkout: &Path) -> (Option<String>, bool) {
    let said = |args: &[&str]| child::git_read(checkout).args(args).output().ok().filter(|out| out.status.success());
    let head = said(&["rev-parse", "HEAD"]).map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
    let head = head.filter(|head| head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit()));
    let dirty = said(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|out| !out.stdout.is_empty());
    (head.clone(), head.is_some() && dirty)
}
