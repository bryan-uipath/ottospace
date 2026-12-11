//! A task's changes for a remote device (`model::remote_changes`), read on a thread of their own
//! by the review list's reader (`review_pane::read`) and the viewer's diff (`viewer::base_patch`).
//! A task whose changes a device read is read again every 5 s while one waits: `changes/<task>`.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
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

#[derive(Default)]
pub(super) struct Watch {
    /// Each task a device read the changes of: its list's hash, last read.
    seen: Arc<Mutex<HashMap<u32, u64>>>,
    looked: Cell<Option<Instant>>,
    looking: Arc<AtomicBool>,
}

/// Task `task`'s changed files. No base git has: none, `base` null.
fn list(task: u32, ask: &ChangeAsk, roots: &[String]) -> Reply {
    match crate::review_pane::read(&ask.root, &ask.bases, roots) {
        (Some(_), None, _) => said(503, "git could not read the change"),
        (base, files, cut) => {
            Reply::Json(200, json!(remote_changes::changes(task, base, &files.unwrap_or_default(), cut)))
        }
    }
}

/// One file's diff, only of a file in the list: else 404.
fn file(task: u32, ask: &ChangeAsk, roots: &[String], path: &str) -> Reply {
    let (base, files) = match crate::review_pane::read(&ask.root, &ask.bases, roots) {
        (Some(_), None, _) => return said(503, "git could not read the change"),
        (base, files, _) => (base, files.unwrap_or_default()),
    };
    let (Some(base), Some(file)) = (base, remote_changes::listed(&files, path)) else {
        return said(404, "not found");
    };
    let full = format!("{}/{}", ask.root.trim_end_matches('/'), file.path);
    let base = Base { root: ask.root.clone(), base, from: file.from.clone() };
    match crate::viewer::base_patch(&full, &base, roots) {
        Ok(patch) => Reply::Json(200, json!(remote_changes::file_diff(task, file, patch.as_ref(), false))),
        // Past what the viewer reads: no lines, said cut.
        Err(Read::TooLarge { .. }) => Reply::Json(200, json!(remote_changes::file_diff(task, file, None, true))),
        Err(_) => said(503, "git could not read the diff"),
    }
}

fn hash(reply: &Reply) -> u64 {
    let mut hasher = DefaultHasher::new();
    if let Reply::Json(status, body) = reply {
        (status, body.to_string()).hash(&mut hasher);
    }
    hasher.finish()
}

impl Watch {
    /// A device's read (`ask`: the task's checkout; none, 404), answered off the app's thread. A
    /// list read is watched from then on. Through the replies' one gate (`sealed`), `token` hidden.
    fn answer(&self, call: Call, ask: Option<ChangeAsk>, roots: Vec<String>, token: String) {
        let Some(ask) = ask else { return drop(call.reply.send(said(404, "not found"))) };
        let seen = self.seen.clone();
        std::thread::spawn(move || {
            let reply = match &call.ask {
                Ask::TaskChanges(task) => {
                    let reply = list(*task, &ask, &roots);
                    seen.lock().unwrap_or_else(|e| e.into_inner()).insert(*task, hash(&reply));
                    reply
                }
                Ask::TaskChangesFile { task, path } => file(*task, &ask, &roots, path),
                _ => return,
            };
            let _ = call.reply.send(super::sealed(reply, &token));
        });
    }

    /// Each watched task's topic; a task with no checkout now goes. Read again every `AGAIN`.
    fn digest(&self, asks: impl Fn(u32) -> Option<ChangeAsk>, roots: Vec<String>) -> Vec<(String, u64)> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let watched: Vec<(u32, ChangeAsk)> = seen.keys().filter_map(|task| Some((*task, asks(*task)?))).collect();
        seen.retain(|task, _| watched.iter().any(|(t, _)| t == task));
        let topics = seen.iter().map(|(task, hash)| (format!("changes/{task}"), *hash)).collect();
        drop(seen);
        let due = self.looked.get().is_none_or(|at| at.elapsed() >= AGAIN);
        if due && !watched.is_empty() && !self.looking.swap(true, SeqCst) {
            self.looked.set(Some(Instant::now()));
            let (seen, looking) = (self.seen.clone(), self.looking.clone());
            std::thread::spawn(move || {
                for (task, ask) in watched {
                    let now = hash(&list(task, &ask, &roots));
                    seen.lock().unwrap_or_else(|e| e.into_inner()).insert(task, now);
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
