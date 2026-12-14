//! A task's changes for a remote device (`model::remote_changes`), read on a thread of their own
//! by the review list's reader (`review_pane::read`) and the viewer's diff (`viewer::base_patch`).
//! A task whose changes a device read is read again every 5 s while one waits: `changes/<task>`.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ottospace_core::model::remote_changes::{self, ChangeAsk};
use ottospace_core::review::Base;
use ottospace_core::viewer::Read;
use ottospace_remote::server::{Ask, Call, Reply};
use serde_json::json;

use super::said;
use crate::Workspace;

/// How often a watched task's list is read again, while a device waits for a change.
const AGAIN: Duration = Duration::from_secs(5);
/// How long a task stays watched after a device last read its list.
const WATCHED: Duration = Duration::from_secs(600);
/// The most device reads git runs at once: one more is 503 at once, not a thread waiting.
const READS: usize = 4;

#[derive(Default)]
pub(super) struct Watch {
    /// Each task a device read the changes of: its list's hash, last read, and when a device did.
    seen: Arc<Mutex<HashMap<u32, (u64, Instant)>>>,
    looked: Cell<Option<Instant>>,
    looking: Arc<AtomicBool>,
    reading: Arc<AtomicUsize>,
}

/// `root` is a checkout of its own: without its `.git`, git would read a repository above it.
fn own(root: &str) -> bool {
    Path::new(root).join(".git").exists()
}

/// The commit `root` is at: the same list from another commit is another change.
fn head(root: &str) -> Option<String> {
    let out = crate::child::git_read(Path::new(root)).args(["rev-parse", "HEAD"]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Task `task`'s changed files. No base git has: none, `base` null.
fn list(task: u32, ask: &ChangeAsk, roots: &[String]) -> Reply {
    match crate::review_pane::read(&ask.root, &ask.bases, None, roots) {
        (Some(_), None, _) => said(503, "git could not read the change"),
        (base, files, cut) => {
            Reply::Json(200, json!(remote_changes::changes(task, base, &files.unwrap_or_default(), cut)))
        }
    }
}

/// One file's diff, only of a file in the list: else 404.
fn file(task: u32, ask: &ChangeAsk, roots: &[String], path: &str) -> Reply {
    let (base, files) = match crate::review_pane::read(&ask.root, &ask.bases, None, roots) {
        (Some(_), None, _) => return said(503, "git could not read the change"),
        (base, files, _) => (base, files.unwrap_or_default()),
    };
    let (Some(base), Some(file)) = (base, remote_changes::listed(&files, path)) else {
        return said(404, "not found");
    };
    let full = format!("{}/{}", ask.root.trim_end_matches('/'), file.path);
    let base = Base { root: ask.root.clone(), base, from: file.from.clone(), head: None };
    match crate::viewer::base_patch(&full, &base, roots) {
        // Another file's patch (a rename's old path is now a folder): not this file's lines.
        Ok(Some(patch)) if patch.from != file.from => said(503, "git could not read the diff"),
        Ok(patch) => Reply::Json(200, json!(remote_changes::file_diff(task, file, patch.as_ref(), false))),
        // Past what the viewer reads: no lines, said cut.
        Err(Read::TooLarge { .. }) => Reply::Json(200, json!(remote_changes::file_diff(task, file, None, true))),
        Err(_) => said(503, "git could not read the diff"),
    }
}

fn hash(reply: &Reply, root: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Reply::Json(status, body) = reply {
        (status, body.to_string(), head(root)).hash(&mut hasher);
    }
    hasher.finish()
}

impl Watch {
    /// A device's read (`ask`: the task's checkout; none, 404), answered off the app's thread. A
    /// list read is watched from then on. Through the replies' one gate (`sealed`), `token` hidden.
    fn answer(&self, call: Call, ask: Option<ChangeAsk>, roots: Vec<String>, token: String) {
        let Some(ask) = ask.filter(|ask| own(&ask.root)) else {
            return drop(call.reply.send(said(404, "not found")));
        };
        if self.reading.fetch_add(1, SeqCst) >= READS {
            self.reading.fetch_sub(1, SeqCst);
            return drop(call.reply.send(said(503, "busy reading changes: ask again")));
        }
        let (seen, reading) = (self.seen.clone(), self.reading.clone());
        std::thread::spawn(move || {
            let reply = match &call.ask {
                Ask::TaskChanges(task) => {
                    let reply = list(*task, &ask, &roots);
                    let read = (hash(&reply, &ask.root), Instant::now());
                    seen.lock().unwrap_or_else(|e| e.into_inner()).insert(*task, read);
                    Some(reply)
                }
                Ask::TaskChangesFile { task, path } => Some(file(*task, &ask, &roots, path)),
                _ => None,
            };
            reading.fetch_sub(1, SeqCst);
            if let Some(reply) = reply {
                let _ = call.reply.send(super::sealed(reply, &token));
            }
        });
    }

    /// Each watched task's topic; a task with no checkout now, or not read for `WATCHED`, goes. Read
    /// again every `AGAIN`.
    fn digest(&self, asks: impl Fn(u32) -> Option<ChangeAsk>, roots: Vec<String>) -> Vec<(String, u64)> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, (_, read)| read.elapsed() < WATCHED);
        let watched: Vec<(u32, ChangeAsk)> =
            seen.keys().filter_map(|task| Some((*task, asks(*task).filter(|ask| own(&ask.root))?))).collect();
        seen.retain(|task, _| watched.iter().any(|(t, _)| t == task));
        let topics = seen.iter().map(|(task, (hash, _))| (format!("changes/{task}"), *hash)).collect();
        drop(seen);
        let due = self.looked.get().is_none_or(|at| at.elapsed() >= AGAIN);
        if due && !watched.is_empty() && !self.looking.swap(true, SeqCst) {
            self.looked.set(Some(Instant::now()));
            let (seen, looking) = (self.seen.clone(), self.looking.clone());
            std::thread::spawn(move || {
                for (task, ask) in watched {
                    let now = hash(&list(task, &ask, &roots), &ask.root);
                    if let Some((hash, _)) = seen.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&task) {
                        *hash = now;
                    }
                }
                looking.store(false, SeqCst);
            });
        }
        topics
    }
}

impl Workspace {
    /// A device's read of a task's changes or one file's diff.
    pub(super) fn remote_changes(&self, call: Call) {
        let (Ask::TaskChanges(task) | Ask::TaskChangesFile { task, .. }) = &call.ask else { return };
        let ask = self.model.remote_change_ask(*task);
        let token = self.remote.running.as_ref().map_or(String::new(), |running| running.token.clone());
        self.remote.changes.answer(call, ask, self.model.checkout_roots(), token);
    }

    /// The watched tasks' `changes/<task>` topics.
    pub(super) fn remote_changes_digest(&self) -> Vec<(String, u64)> {
        self.remote.changes.digest(|task| self.model.remote_change_ask(task), self.model.checkout_roots())
    }
}
