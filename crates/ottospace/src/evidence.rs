//! `task_evidence`: a task's agent attaches a file as verification evidence, or lists its task's.
//! The shell checks where the file is, copies it into `<home>/evidence/<task>/` and reads the
//! checkout's commit; the core keeps the record (`ottospace_core::evidence`).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;

use gpui::{Context, Window};
use ottospace_core::evidence::{self, Kind, Proof, Role};
use ottospace_core::model::web;
use ottospace_core::tasks::{Caller, TaskId};
use ottospace_core::{Action, Origin};
use ottospace_link::msg::ToWorker;
use serde_json::{Value, json};

use crate::workers::proof::Sent;
use crate::{Workspace, child, collect, config, control, now_ms};

/// A `task_evidence` request's fields.
pub(crate) struct Ask {
    pub(crate) id: Option<TaskId>,
    pub(crate) path: Option<String>,
    pub(crate) kind: Option<Kind>,
    pub(crate) summary: Option<String>,
    pub(crate) subject: Option<String>,
    pub(crate) role: Option<Role>,
    /// A snippet's lines, in place of a path.
    pub(crate) text: Option<String>,
}

/// What an attach found: the copy's name and the checkout's commit and tree.
struct Copied {
    name: String,
    file: String,
    commit: Option<String>,
    dirty: bool,
    tree: Option<String>,
    verdict: Option<evidence::Verdict>,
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
        let (path, text) = (ask.path, ask.text);
        if path.is_none() && text.is_none() {
            let kept: Vec<Proof> = self.model.evidence.of(task).cloned().collect();
            let list = cx.background_executor().spawn(async move { list(task, &kept, checkout.as_deref(), &dir) });
            cx.background_executor().spawn(async move { drop(reply.send(list.await)) }).detach();
            return;
        }
        let (Some(kind), Some(summary)) = (ask.kind, ask.summary) else {
            return drop(
                reply.send(control::error("attaching takes kind and summary with path (or a snippet's text)")),
            );
        };
        // A snippet is its text, kept as a file; anything else a file.
        let source = match (kind, path, text) {
            (Kind::Snippet, None, Some(text)) => snippet_refusal(&text).map_or(Ok(Source::Text(text)), Err),
            (Kind::Snippet, ..) => Err("a snippet is its text, no path".to_string()),
            (_, Some(path), None) => Ok(Source::File(path)),
            _ => Err(format!("{} takes a path, no text", json!(kind).as_str().unwrap_or_default())),
        };
        let source = match source {
            Ok(source) => source,
            Err(why) => return drop(reply.send(control::error(&why))),
        };
        let name = match &source {
            Source::File(path) => Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
            Source::Text(_) => "snippet.txt".into(),
        };
        let (subject, role) = (ask.subject, ask.role);
        if let Some(why) = evidence::refusal(kind, &name, &summary, subject.as_deref(), role) {
            return drop(reply.send(control::error(&why)));
        }
        let text = match &source {
            Source::Text(text) => Some(text.clone()),
            Source::File(_) => None,
        };
        let home = config::get().home.clone();
        let at = now_ms();
        // Pieces of its kind, subject and role: one of the same bytes, on the same tree (or none
        // known either time), is this one again (a before and its after alike stay two).
        let alike: Vec<(u32, String, Option<String>)> = (self.model.evidence.of(task))
            .filter(|p| p.kind == kind && p.subject == subject && p.role == role)
            .map(|p| (p.n, p.file.clone(), p.tree.clone()))
            .collect();
        let work = cx.background_executor().spawn(async move {
            let mut copied = match source {
                Source::File(path) => attach(&path, checkout.as_deref(), home.as_deref(), &dir, at)?,
                Source::Text(text) => keep_text(&text, &dir, at)?,
            };
            if kind == Kind::Tests {
                copied.verdict = verdict_of(&dir.join(&copied.file));
            }
            let (commit, dirty) = checkout.as_deref().map(commit).unwrap_or_default();
            let tree = checkout.as_deref().and_then(tree);
            let same =
                alike.iter().find(|(_, file, was)| *was == tree && identical(&dir.join(file), &dir.join(&copied.file)));
            let same = same.map(|(n, ..)| *n);
            if same.is_some() {
                let _ = std::fs::remove_file(dir.join(&copied.file));
            }
            Ok::<_, String>((Copied { commit, dirty, tree, ..copied }, same))
        });
        cx.spawn_in(window, async move |this, cx| {
            let (copied, same) = match work.await {
                Ok(found) => found,
                Err(why) => return drop(reply.send(control::error(&why))),
            };
            // The same bytes as a piece kept, on the same code: that piece, no second copy.
            if let Some(n) = same {
                let answer = this.update(cx, |this, _| match placed(&this.model, task, n, copied.tree.as_deref()) {
                    Some(mut row) => {
                        (row["replaced"], row["same"]) = (json!([]), json!(true));
                        json!({ "ok": true, "evidence": row }).to_string()
                    }
                    None => control::error("the evidence was not kept: the same piece is gone"),
                });
                return drop(reply.send(answer.unwrap_or_else(|_| control::error("Taloplex closed"))));
            }
            let proof = Proof {
                task,
                n: 0,
                kind,
                summary,
                name: copied.name,
                file: copied.file,
                commit: copied.commit,
                dirty: copied.dirty,
                tree: copied.tree.clone(),
                at,
                created: None,
                subject,
                role,
                verdict: copied.verdict,
                text,
                there: None,
            };
            let answer = this.update_in(cx, |this, window, cx| match this.add_proof(proof, window, cx) {
                Ok((n, replaced)) => {
                    let mut row = placed(&this.model, task, n, copied.tree.as_deref()).unwrap_or_default();
                    (row["replaced"], row["same"]) = (json!(replaced), json!(false));
                    json!({ "ok": true, "evidence": row }).to_string()
                }
                Err(why) => control::error(&why),
            });
            let _ = reply.send(answer.unwrap_or_else(|_| control::error("Taloplex closed")));
        })
        .detach();
    }

    /// `proof`, its copy in its task's folder, added to the record: its number and those it replaces, or why not.
    fn add_proof(&mut self, proof: Proof, window: &Window, cx: &mut Context<Self>) -> Result<(u32, Vec<u32>), String> {
        let (task, file, error) = (proof.task, proof.file.clone(), self.error.clone());
        // Before it is added: the oldest may go to make room.
        let old: Vec<Proof> = self.model.evidence.of(task).cloned().collect();
        let replaced = evidence::replaces(&old, &proof);
        self.dispatch(Action::EvidenceAdd { proof: Box::new(proof) }, Origin::Socket, window, cx);
        let Some(n) = self.model.evidence.of(task).find(|p| p.file == file).map(|p| p.n) else {
            // Refused (its task gone meanwhile): its copy goes.
            let dir = config::evidence_dir().map(|dir| dir.join(task.to_string())).unwrap_or_default();
            let _ = std::fs::remove_file(dir.join(&file));
            return Err("the evidence was not kept: its task is gone".into());
        };
        // Its index not written: kept for now, gone after a restart. Say so.
        match self.error.as_ref().filter(|e| self.error != error && e.starts_with("evidence:")) {
            Some(why) => Err(format!("{why}: kept until Taloplex quits, not saved")),
            None => Ok((n, replaced)),
        }
    }

    /// A piece a job's agent attached on its worker, all of it here: kept as one attached here is, and the worker
    /// told. The newest of its subject again, name and bytes: that piece (its answer was lost on the way).
    pub(crate) fn keep_sent(&mut self, sent: Sent, window: &Window, cx: &mut Context<Self>) {
        let Sent { from, n, proof, mut file } = sent;
        let dir = config::evidence_dir().map(|dir| dir.join(proof.task.to_string()));
        let at = now_ms();
        let old: Vec<Proof> = self.model.evidence.of(proof.task).cloned().collect();
        let newest = evidence::replaces(&old, &proof).into_iter().max();
        let page = proof.kind == Kind::Html;
        // A page of this Mac's own is not sealed: never taken for a machine's.
        let same = |p: &Proof| {
            p.name == proof.name && p.there == proof.there && p.tree.is_none() && web::sealed(&p.file) == page
        };
        // Another attached by its path since: a reply names this one by a number of its own.
        let since = |p: &Proof| p.there.is_some() && old.iter().any(|later| later.n > p.n && later.there == p.there);
        let newest = old.iter().find(|p| Some(p.n) == newest && same(p) && !since(p)).cloned();
        let (kind, kept) = (proof.kind, copy_name(&proof.name, at));
        let kept = if page { web::seal(&kept) } else { kept };
        let work = cx.background_executor().spawn(async move {
            let dir = dir.ok_or("no folder to keep evidence in")?;
            copy(&mut file, &dir, &kept).map_err(|err| format!("it could not be written: {err}"))?;
            if newest.is_some_and(|p| identical(&dir.join(p.file), &dir.join(&kept))) {
                let _ = std::fs::remove_file(dir.join(&kept));
                return Ok(None);
            }
            let verdict = (kind == Kind::Tests).then(|| verdict_of(&dir.join(&kept))).flatten();
            Ok::<_, String>(Some((kept, verdict)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            this.update_in(cx, |this, window, cx| {
                let added = made.and_then(|made| match made {
                    Some((file, verdict)) => this.add_proof(Proof { file, verdict, at, ..proof }, window, cx).map(drop),
                    None => Ok(()),
                });
                this.workers.proofs.kept(&from);
                let (worker, job) = from;
                this.send_to(worker, vec![ToWorker::EvidenceKept { job, n, why: added.err() }]);
            })
        })
        .detach();
    }
}

impl Workspace {
    /// `Effect::CheckEvidence`: task `task`'s checkout's tree now and the copies gone, read off the
    /// main thread, told back as `Action::EvidenceChecked`.
    pub(crate) fn check_evidence(&mut self, task: TaskId, check: u64, window: &Window, cx: &mut Context<Self>) {
        let checkout = self.model.task_worktree(task).map(PathBuf::from);
        let dir = config::evidence_dir().map(|dir| dir.join(task.to_string())).unwrap_or_default();
        let kept: Vec<(u32, String)> = self.model.evidence.of(task).map(|p| (p.n, p.file.clone())).collect();
        let work = cx.background_executor().spawn(async move {
            let tree = checkout.as_deref().and_then(tree);
            let gone = kept.into_iter().filter(|(_, file)| !dir.join(file).is_file()).map(|(n, _)| n).collect();
            (tree, gone)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (tree, gone) = work.await;
            this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::EvidenceChecked { task, check, tree, gone }, Origin::System, window, cx);
            })
        })
        .detach();
    }

    /// `Effect::OpenEvidence`: piece `n`'s kept copy beside the brief, in the one viewer the last
    /// click opened; an HTML page as a page of ours (no Chromium: its source); a video
    /// in the browser, which plays it. The user's click asked for it.
    pub(crate) fn open_evidence(&mut self, task: TaskId, n: u32, window: &Window, cx: &mut Context<Self>) {
        let Some(p) = self.model.evidence.of(task).find(|p| p.n == n) else { return };
        let Some(path) = kept_copy(&self.model, task, n) else { return };
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let path = path.to_string_lossy().into_owned();
        let video = p.kind == Kind::Demo && !p.file.to_ascii_lowercase().ends_with(".gif");
        if video {
            match std::env::var_os("OTTOSPACE_E2E") {
                Some(_) => self.browser_opens += 1,
                None => drop(ottospace_mac::meeting::open_in_browser(&path)),
            }
            return;
        }
        // A viewer an earlier piece of this task opened takes this one, by its opener or itself; only
        // in the tab on show, so no other workspace (and its conversation) comes forward.
        let shown = self.model.drawn_panes();
        let beside = self.model.viewers.iter().filter(|(id, _)| shown.contains(id)).find_map(|(id, view)| {
            let shows = |pane: &ottospace_core::Pane| {
                matches!(&pane.kind, ottospace_core::Kind::File { path } if Path::new(path).starts_with(&folder))
            };
            self.model.pane(*id).is_some_and(shows).then(|| view.opener.filter(|o| shown.contains(o)).unwrap_or(*id))
        });
        let viewer = |path| Action::OpenFile {
            path,
            axis: ottospace_core::layout::Axis::Right,
            beside,
            reuse: true,
            at: None,
            owner: None,
            tab: false,
        };
        let open = match p.kind {
            // Without Chromium its source, in a viewer.
            Kind::Html if self.web.running() => Action::OpenPage { path, beside: None, owner: Some(task), tab: false },
            _ => viewer(path),
        };
        cx.spawn_in(window, async move |this, cx| {
            this.update_in(cx, |this, window, cx| this.dispatch(open, Origin::User, window, cx))
        })
        .detach();
    }
}

/// A task's evidence, each with its status against the checkout's tracked files now.
fn list(task: TaskId, kept: &[Proof], checkout: Option<&Path>, dir: &Path) -> String {
    let head = checkout.and_then(child::git_head);
    let now = kept.iter().any(|p| p.tree.is_some()).then(|| checkout.and_then(tree)).flatten();
    let pieces = statuses(kept, dir, now.as_deref());
    let rows: Vec<Value> = pieces.iter().map(|&(p, status)| row(p, dir, Some(status))).collect();
    let shelf = evidence::shelf(&pieces);
    json!({ "ok": true, "task": task, "head": head, "evidence": rows, "shelf": shelf }).to_string()
}

/// Each piece with its status against `tree`.
fn statuses<'a>(kept: &'a [Proof], dir: &Path, tree: Option<&str>) -> Vec<(&'a Proof, evidence::Status)> {
    kept.iter().map(|p| (p, p.status(tree, dir.join(&p.file).is_file()))).collect()
}

/// Where an attach's bytes come from.
enum Source {
    File(String),
    Text(String),
}

/// Why a snippet's text is refused: a few lines, not a file's worth.
fn snippet_refusal(text: &str) -> Option<String> {
    let (lines, bytes) = (text.lines().count(), text.len());
    let too_much = lines > evidence::MAX_SNIPPET_LINES || bytes > evidence::MAX_SNIPPET_BYTES;
    let fault = if text.trim().is_empty() {
        "the snippet is empty".to_string()
    } else if too_much {
        format!(
            "a snippet is at most {} lines and {} bytes: attach a file as tests",
            evidence::MAX_SNIPPET_LINES,
            evidence::MAX_SNIPPET_BYTES
        )
    } else {
        return None;
    };
    Some(fault)
}

/// A snippet kept as its own file, as an attached one is.
fn keep_text(text: &str, dir: &Path, at: u64) -> Result<Copied, String> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let file = format!("{at}-s{}.txt", SEQ.fetch_add(1, Ordering::Relaxed));
    copy(&mut text.as_bytes(), dir, &file).map_err(|err| format!("evidence: could not keep the snippet: {err}"))?;
    Ok(Copied { name: "snippet.txt".into(), file, commit: None, dirty: false, tree: None, verdict: None })
}

/// The counts a test log ends with, read from its last 64 KB: cargo's `test result: ok. 812 passed;
/// 0 failed` (each binary's, added up) or nextest's `Summary [..] 812 tests run: 810 passed, 2 failed`.
fn verdict_of(log: &Path) -> Option<evidence::Verdict> {
    use std::io::{Seek, SeekFrom};
    let mut file = std::fs::File::open(log).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(64 << 10))).ok()?;
    let mut tail = Vec::new();
    file.take(64 << 10).read_to_end(&mut tail).ok()?;
    verdict_in(&String::from_utf8_lossy(&tail))
}

fn verdict_in(tail: &str) -> Option<evidence::Verdict> {
    // Colour codes out: `\x1b[32m812\x1b[0m passed` reads as `812 passed`.
    let mut plain = String::with_capacity(tail.len());
    let mut chars = tail.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            plain.push(c);
        }
    }
    // "12 passed" in "…; 12 passed; 0 failed": the number before each word.
    let count = |line: &str, word: &str| -> Option<u32> {
        let at = line.find(&format!(" {word}"))?;
        line[..at].rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    };
    // nextest's summary, the last one, says it all: `1 test run` or `812 tests run`, and a test
    // that timed out or could not start failed too.
    let summary = |l: &&str| l.contains("Summary [") && (l.contains(" test run:") || l.contains(" tests run:"));
    if let Some(line) = plain.lines().rev().find(summary) {
        let passed = count(line, "passed")?;
        let mut failed = ["failed", "timed out", "exec failed"].iter().filter_map(|w| count(line, w));
        let failed = failed.try_fold(0u32, |sum, n| sum.checked_add(n))?;
        return Some(evidence::Verdict { passed, failed });
    }
    // cargo's, each binary's, added up; a line cut short or not cargo's says nothing.
    let mut sum = evidence::Verdict { passed: 0, failed: 0 };
    let mut any = false;
    for line in plain.lines().filter(|l| l.trim_start().starts_with("test result: ")) {
        let (passed, failed) = (count(line, "passed")?, count(line, "failed")?);
        sum = evidence::Verdict { passed: sum.passed.checked_add(passed)?, failed: sum.failed.checked_add(failed)? };
        any = true;
    }
    any.then_some(sum)
}

/// A record as a reply gives it: where its copy is and, listed, its status.
fn row(p: &Proof, dir: &Path, status: Option<evidence::Status>) -> Value {
    let copy = dir.join(&p.file);
    let mut row = json!({
        "n": p.n, "kind": p.kind, "summary": p.summary, "name": p.name, "path": copy,
        "commit": p.commit, "dirty": p.dirty, "at": p.at,
        "subject": p.subject, "role": p.role, "verdict": p.verdict,
    });
    if let Some(status) = status {
        row["status"] = json!(status);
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
    let file = copy_name(&name, at);
    // A file still growing (a log being written) stops at the cap, refused.
    let copied = copy(&mut opened.take(evidence::MAX_BYTES + 1), dir, &file);
    match copied.map_err(|err| format!("evidence: could not copy {path}: {err}"))? {
        n if n > evidence::MAX_BYTES => Err(too_big()),
        _ => Ok(Copied { name, file, commit: None, dirty: false, tree: None, verdict: None }),
    }
}

/// What `name`'s copy is called, unique in its folder: two attaches in one millisecond get two.
fn copy_name(name: &str, at: u64) -> String {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    format!("{at}-{}.{ext}", SEQ.fetch_add(1, Ordering::Relaxed))
}

/// Piece `n` of task `task` as an attach replies it: its row and where it landed on the shelf,
/// against the tree it was just checked on.
fn placed(model: &ottospace_core::Model, task: TaskId, n: u32, tree: Option<&str>) -> Option<Value> {
    let dir = config::evidence_dir().map(|dir| dir.join(task.to_string())).unwrap_or_default();
    let kept: Vec<Proof> = model.evidence.of(task).cloned().collect();
    let p = kept.iter().find(|p| p.n == n)?;
    let pieces = statuses(&kept, &dir, tree);
    let mut row = row(p, &dir, None);
    row["shelf"] = json!(evidence::place(&pieces, &evidence::shelf(&pieces), n));
    Some(row)
}

/// `a` and `b` hold the same bytes.
fn identical(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
    len(a).is_some() && len(a) == len(b) && std::fs::read(a).ok() == std::fs::read(b).ok()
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

/// The tree `git commit -a` would make now: the same files give the same tree, committed or not (verified,
/// then committed: still current). `None`: no commit, or git cannot say.
pub(crate) fn tree(checkout: &Path) -> Option<String> {
    ottospace_moves::take::tree(checkout, "--update", std::time::Duration::from_secs(30))
}

/// `path` is a kept copy of a piece still kept.
pub(crate) fn keeps(model: &ottospace_core::Model, path: &str) -> bool {
    let path = Path::new(path);
    let task = path.parent().and_then(|dir| dir.file_name()?.to_str()?.parse().ok());
    task.is_some_and(|task: TaskId| model.evidence.of(task).any(|p| path.ends_with(&p.file)))
}

/// Where piece `n` of task `task`'s kept copy is.
pub(crate) fn kept_copy(model: &ottospace_core::Model, task: TaskId, n: u32) -> Option<std::path::PathBuf> {
    let file = &model.evidence.of(task).find(|p| p.n == n)?.file;
    Some(config::evidence_dir()?.join(task.to_string()).join(file))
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

    /// What git stores, not what a file reads: a link's target, a mode, a folder where a file was,
    /// a file taken out of the index. Each, committed as it is, keeps its tree.
    #[test]
    fn the_tree_is_what_git_would_commit() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-evidence-git-{}", std::process::id()));
        let at: &Path = &dir;
        git(at, &["init", "-q", "-b", "main"]);
        for (name, text) in [("a.txt", "same\n"), ("b.txt", "same\n"), ("run.sh", "x\n"), ("gone.rs", "g\n")] {
            std::fs::write(at.join(name), text).unwrap();
        }
        std::os::unix::fs::symlink("a.txt", at.join("link")).unwrap();
        git(at, &["add", "."]);
        git(at, &["commit", "-q", "-m", "x"]);
        let mut seen = vec![super::tree(at).unwrap()];
        let mut step = |change: &dyn Fn()| {
            change();
            let now = super::tree(at).unwrap();
            assert!(!seen.contains(&now), "a change git stores changes the tree");
            git(at, &["commit", "-q", "-am", "y"]);
            assert_eq!(super::tree(at).unwrap(), now, "committed as verified: the same");
            seen.push(now);
        };
        // A link to another file of the same bytes.
        step(&|| {
            std::fs::remove_file(at.join("link")).unwrap();
            std::os::unix::fs::symlink("b.txt", at.join("link")).unwrap();
        });
        step(&|| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(at.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        });
        // A folder where a tracked file was: the file is gone.
        step(&|| {
            std::fs::remove_file(at.join("gone.rs")).unwrap();
            std::fs::create_dir(at.join("gone.rs")).unwrap();
            std::fs::write(at.join("gone.rs/x"), "z").unwrap();
        });
        // Out of the index, still on disk: no longer tracked.
        git(at, &["rm", "-q", "--cached", "b.txt"]);
        let out = super::tree(at).unwrap();
        assert!(!seen.contains(&out));
        git(at, &["commit", "-q", "-m", "z"]);
        assert_eq!(super::tree(at).unwrap(), out);
    }

    #[test]
    fn a_verdict_is_read_from_cargos_or_nextests_summary() {
        use ottospace_core::evidence::Verdict;
        let cargo = "running 3 tests\ntest result: ok. 3 passed; 0 failed; 0 ignored\n\
            test result: FAILED. 9 passed; 2 failed; 1 ignored; 0 measured\n";
        assert_eq!(super::verdict_in(cargo), Some(Verdict { passed: 12, failed: 2 }));
        let nextest = "        PASS [ 0.4s] a\n     Summary [  14.4s] 812 tests run: 810 passed, 2 failed, 3 skipped\n";
        assert_eq!(super::verdict_in(nextest), Some(Verdict { passed: 810, failed: 2 }));
        let clean = "     Summary [  1.0s] 5 tests run: 5 passed, 487 skipped\n";
        assert_eq!(super::verdict_in(clean), Some(Verdict { passed: 5, failed: 0 }));
        assert_eq!(super::verdict_in("all good, 12 passed"), None, "no summary line: no verdict");
        let one = "     Summary [  1.0s] 1 test run: 0 passed, 1 failed, 0 skipped\n";
        assert_eq!(super::verdict_in(one), Some(Verdict { passed: 0, failed: 1 }));
        let hung = "     Summary [  9.0s] 3 tests run: 1 passed, 1 timed out, 1 exec failed, 0 skipped\n";
        assert_eq!(super::verdict_in(hung), Some(Verdict { passed: 1, failed: 2 }));
        let absurd = "     Summary [  9.0s] 3 tests run: 1 passed, 1 timed out, 4294967295 failed, 0 skipped\n";
        assert_eq!(super::verdict_in(absurd), None, "never wrapped to none failed");
        let colour = "     Summary [  1.0s] 2 tests run: \x1b[32m1\x1b[0m passed, \x1b[31m1\x1b[0m failed\n";
        assert_eq!(super::verdict_in(colour), Some(Verdict { passed: 1, failed: 1 }));
        assert_eq!(super::verdict_in("test result: FAILED. 12 passed;\n"), None, "cut short");
        assert_eq!(super::verdict_in("test result: pending\n"), None);
        let huge = "test result: ok. 4294967295 passed; 0 failed\ntest result: ok. 1 passed; 0 failed\n";
        assert_eq!(super::verdict_in(huge), None, "too many to count");
    }

    #[test]
    fn a_snippet_is_a_few_lines() {
        assert_eq!(super::snippet_refusal("if status == 429 {\n  retry()\n}\n"), None);
        assert!(super::snippet_refusal(" \n").is_some());
        assert!(super::snippet_refusal(&"x\n".repeat(7)).is_some());
        assert!(super::snippet_refusal("1\n2\n3\n4\n5\n6\n \n ").is_some(), "blank lines count");
        assert!(super::snippet_refusal(&"x".repeat(601)).is_some());
    }

    #[test]
    fn no_tree_without_a_commit() {
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-evidence-none-{}", std::process::id()));
        git(&dir, &["init", "-q"]);
        assert_eq!(super::tree(&dir), None);
    }
}
