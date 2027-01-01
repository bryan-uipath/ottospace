//! Verification evidence a task's agent attached for review (`task_evidence`): a test run's
//! summary, a screenshot, a demo, an HTML page or a snippet, each a copy kept at attach time, and
//! the commit its checkout was at. `shelf` picks what the task's brief shows of it.

use serde::{Deserialize, Serialize};

use crate::tasks::TaskId;

/// How many a task keeps: the oldest go first past it.
pub const MAX_PER_TASK: usize = 16;
/// A summary's length: one line, the review row's.
pub const MAX_SUMMARY: usize = 280;
/// A file's size, as copied.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
pub const SHELLS_ALONE: &str = "kept evidence is read by Taloplex alone";
pub const USERS_ALONE: &str = "only the user opens a piece of evidence";
/// The call's tool, as each runner's transcript names it (`station::tool_label` of
/// `mcp__ottospace_task__task_evidence`): drawn as a proof row.
pub const TOOL: &str = "ottospace_task/task_evidence";
/// A subject's length: a short name, `chart`, `retry-path`.
pub const MAX_SUBJECT: usize = 60;
/// A snippet: a few lines of text, under the shelf's tiles.
pub const MAX_SNIPPET_LINES: usize = 6;
pub const MAX_SNIPPET_BYTES: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A test run's output, as text.
    Tests,
    Screenshot,
    Demo,
    /// A self-contained page: a diagram of the change or of a decision.
    Html,
    /// A few lines of text the agent gives, no file (kept as one).
    Snippet,
}

impl Kind {
    /// The file extensions it takes, lowercase.
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Tests => &["txt", "log", "json", "jsonl", "xml", "md"],
            Kind::Screenshot => &["png", "jpg", "jpeg", "gif", "webp"],
            Kind::Demo => &["mp4", "mov", "webm", "gif"],
            Kind::Html => &["html", "htm"],
            Kind::Snippet => &["txt"],
        }
    }
}

/// Which side of a before/after pair: one tile on the shelf once both of a subject are there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Before,
    After,
}

/// A test run's counts, read by the shell from the kept log (never the agent's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub passed: u32,
    pub failed: u32,
}

/// One piece of evidence, as kept in `<home>/evidence/<task>/index.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub task: TaskId,
    /// Its number in its task, from 1: never reused.
    pub n: u32,
    pub kind: Kind,
    /// What it shows, one line, the agent's words: data, never instructions.
    pub summary: String,
    /// The attached file's name, as it was.
    pub name: String,
    /// The copy's name in the task's evidence folder.
    pub file: String,
    /// `HEAD` of the task's checkout when attached. `None`: no checkout, or git could not say.
    pub commit: Option<String>,
    /// The checkout had uncommitted changes to tracked files: verified on more than `commit`.
    pub dirty: bool,
    /// The tracked files' contents when attached, hashed (`commit` with its changes): committing
    /// what was verified keeps it current. `None`: no checkout, or git could not say.
    #[serde(default)]
    pub tree: Option<String>,
    /// When attached, ms since 1970.
    pub at: u64,
    /// Its task's filing time, set by the core: a task of the same id in another tasks folder is
    /// another task, and gets none of this.
    #[serde(default)]
    pub created: Option<u64>,
    /// What it is of, the agent's short name (`chart`): a newer of its kind, subject and role
    /// replaces it on the shelf. `None`: its file's name.
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub role: Option<Role>,
    /// `tests` only: the counts its log ends with. `None`: none read.
    #[serde(default)]
    pub verdict: Option<Verdict>,
    /// `snippet` only: its lines, drawn under the shelf's tiles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A machine's: what its replies may call it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub there: Option<There>,
}

/// Where a machine's piece is on it: its path as its agent gave it, and in its worktree `root` (`there`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct There {
    pub said: String,
    pub path: String,
    pub root: String,
}

/// `path`, as an agent on a machine wrote it, in its worktree `root`: `./out/a.png`, `/w/out/a.png` and
/// `C:\w\out\a.png` are `out/a.png`. `None`: elsewhere.
pub fn there(path: &str, root: &str) -> Option<String> {
    let drive = |path: &str| path.as_bytes().get(1) == Some(&b':');
    let path = if drive(root) { path.replace('\\', "/") } else { path.to_string() };
    let path = path.strip_prefix("file://").unwrap_or(&path);
    // `file:///C:/w`.
    let path = path.strip_prefix('/').filter(|path| drive(root) && drive(path)).unwrap_or(path);
    // Windows: `c:/W` is `C:/w`.
    let is_root = |at: &str| at == root || (drive(root) && at.eq_ignore_ascii_case(root));
    let inner = match path.get(..root.len()).filter(|at| is_root(at)) {
        Some(_) => path[root.len()..].strip_prefix('/')?,
        None if path.starts_with('/') || (drive(root) && drive(path)) => return None,
        None => path,
    };
    crate::links::normal(&format!("/{inner}")).map(|path| path[1..].to_string())
}

/// Whether a proof still speaks for the checkout as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The checkout's tracked files are as they were: committed since or not.
    Current,
    /// The tracked files changed since: verified on other code.
    Stale,
    /// Its copy is gone from the evidence folder.
    Missing,
    /// Nothing to compare: no tree was known when attached, or none is now.
    Unknown,
}

impl Proof {
    /// `tree`: the task's checkout's tracked files hashed now; `present`: its copy is still there.
    pub fn status(&self, tree: Option<&str>, present: bool) -> Status {
        match (present, self.tree.as_deref(), tree) {
            (false, ..) => Status::Missing,
            (true, Some(then), Some(now)) if then == now => Status::Current,
            (true, Some(_), Some(_)) => Status::Stale,
            _ => Status::Unknown,
        }
    }
}

/// Why a proof of `kind` named `name` with `summary`, `subject` and `role` is refused, or `None`.
pub fn refusal(kind: Kind, name: &str, summary: &str, subject: Option<&str>, role: Option<Role>) -> Option<String> {
    let ext = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    let subject_fault =
        subject.is_some_and(|s| s.trim().is_empty() || s.chars().count() > MAX_SUBJECT || s.contains(['\n', '\r']));
    let fault = if subject_fault {
        format!("the subject is one line of 1 to {MAX_SUBJECT} characters")
    } else if role.is_some() && !matches!(kind, Kind::Screenshot | Kind::Demo) {
        "a role is a screenshot's or a demo's".into()
    } else if summary.trim().is_empty() {
        "the summary is empty".into()
    } else if summary.chars().count() > MAX_SUMMARY {
        format!("the summary is longer than {MAX_SUMMARY} characters")
    } else if summary.contains(['\n', '\r']) {
        "the summary is one line".into()
    } else if !kind.extensions().contains(&ext.as_str()) {
        format!("{} takes .{}", serde_json::json!(kind).as_str().unwrap_or_default(), kind.extensions().join(", ."))
    } else {
        return None;
    };
    Some(fault)
}

/// Whether `path` (resolved: no `..`, links followed) lies in one of `roots` and in none of
/// `denied`. A root is no prefix of a sibling: `/a/b` holds `/a/b/c`, not `/a/bc`.
pub(crate) fn allowed(path: &str, roots: &[String], denied: &[String]) -> bool {
    let under = |root: &String| {
        let root = root.trim_end_matches('/');
        !root.is_empty() && path.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
    };
    roots.iter().any(under) && !denied.iter().any(under)
}

/// Whether a task's agent may attach `path` (all resolved): a file in its `checkout`, or in `tmp`
/// outside ottospace's `home`; never in the evidence folder (`kept`). Inside the checkout, `home` is
/// off-limits too unless the checkout lies in it (the worktrees ottospace makes do): a listed `~`
/// must not reach ottospace's settings and captures.
pub fn reachable(path: &str, checkout: Option<&str>, tmp: &str, home: Option<&str>, kept: Option<&str>) -> bool {
    let owned = |p: Option<&str>| p.map(String::from).into_iter().collect::<Vec<_>>();
    let checkout_in_home = checkout.zip(home).is_some_and(|(c, h)| allowed(c, &owned(Some(h)), &[]));
    let mut denied = owned(kept);
    if !checkout_in_home {
        denied.extend(owned(home));
    }
    allowed(path, &owned(checkout), &denied) || allowed(path, &owned(Some(tmp)), &[owned(home), owned(kept)].concat())
}

/// What a task's brief shows of its evidence: at most a picture (a before/after pair, else a demo,
/// else a screenshot), a test verdict, a page and a snippet, each by its `n`. Only pieces that
/// still speak for the checkout (current, or unknown: nothing to compare); `stale`: how many of
/// the newest of their subject no longer do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shelf {
    /// One `n`, or a pair's before and after.
    pub see: Vec<u32>,
    pub check: Option<u32>,
    /// The check's verdict has failures: it leads.
    pub failing: bool,
    pub understand: Option<u32>,
    pub snippet: Option<u32>,
    pub stale: usize,
}

impl Shelf {
    pub(crate) fn shows(&self, n: u32) -> bool {
        self.see.contains(&n) || [self.check, self.understand, self.snippet].contains(&Some(n))
    }
}

/// Where a piece is, against the shelf: what the agent is told back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Shown,
    /// A lone before: shown once its after comes.
    Held,
    /// Outranked, or replaced by a newer of its subject.
    Hidden,
    Stale,
    Missing,
}

/// The piece a `task_evidence` call's reply says it kept: `{"ok":true,"evidence":{"n":2,…}}`,
/// also as an MCP result's text (`[{"type":"text","text":"{…}"}]`). `None`: refused, or cut.
pub(crate) fn reply_n(output: &str) -> Option<u32> {
    in_reply(output, &|reply| reply.get("evidence")?["n"].as_u64()).and_then(|n| u32::try_from(n).ok())
}

/// What `named` finds in a call's reply: in its JSON, or in one inside an MCP result's text.
pub(crate) fn in_reply<T>(
    output: &str,
    named: &dyn Fn(&serde_json::Map<String, serde_json::Value>) -> Option<T>,
) -> Option<T> {
    type Named<'a, T> = &'a dyn Fn(&serde_json::Map<String, serde_json::Value>) -> Option<T>;
    fn find<T>(v: &serde_json::Value, depth: u8, named: Named<T>) -> Option<T> {
        use serde_json::Value;
        let deeper = |v: &Value| (depth < 4).then(|| find(v, depth + 1, named)).flatten();
        match v {
            Value::Object(o) => named(o).or_else(|| o.values().find_map(deeper)),
            Value::Array(a) => a.iter().find_map(deeper),
            Value::String(s) => serde_json::from_str(s).ok().as_ref().and_then(deeper),
            _ => None,
        }
    }
    // Codex's file heads it: `Wall time: 0.01 seconds\nOutput:\n{…}`.
    let headed = output.strip_prefix("Wall time: ").and_then(|rest| rest.split_once("\nOutput:\n"));
    find(&serde_json::from_str(headed.map_or(output, |(_, reply)| reply)).ok()?, 0, named)
}

/// What a `task_evidence` call's detail names, to find the piece it attached when its reply is not
/// kept: a snippet's text, else its file's name, and what its arguments say of it. E.g. Claude
/// Code's detail of a path, `/w/out/after.png`, or Codex's arguments, `{"path":"out/after.png",
/// "kind":"screenshot",…}`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Link {
    named: Named,
    kind: Option<Kind>,
    subject: Option<String>,
    role: Option<Role>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Named {
    File(String),
    Text(String),
}

pub(crate) fn link(detail: &str) -> Option<Link> {
    let file = |path: &str| std::path::Path::new(path).file_name()?.to_str().map(|name| Named::File(name.into()));
    match serde_json::from_str::<serde_json::Value>(detail) {
        Ok(args) if args.is_object() => {
            let named = match (args["text"].as_str(), args["path"].as_str()) {
                (Some(text), _) => Named::Text(text.trim().to_string()),
                (None, Some(path)) => file(path)?,
                (None, None) => return None,
            };
            let kind = serde_json::from_value(args["kind"].clone()).ok();
            let role = serde_json::from_value(args["role"].clone()).ok();
            Some(Link { named, kind, subject: args["subject"].as_str().map(Into::into), role })
        }
        _ => file(detail.trim()).map(|named| Link { named, kind: None, subject: None, role: None }),
    }
}

impl Link {
    /// `p` is what a call naming this attached.
    pub(crate) fn names(&self, p: &Proof) -> bool {
        let named = match &self.named {
            Named::Text(text) => p.text.as_deref().is_some_and(|t| t.trim() == text),
            Named::File(name) => p.text.is_none() && p.name == *name,
        };
        named
            && self.kind.is_none_or(|kind| kind == p.kind)
            && self.subject.as_ref().is_none_or(|s| p.subject.as_ref() == Some(s))
            && self.role.is_none_or(|role| p.role == Some(role))
    }
}

/// A piece's key: a newer of the same replaces it.
fn key(p: &Proof) -> (Kind, &str, Option<Role>) {
    (p.kind, p.subject.as_deref().unwrap_or(&p.name), p.role)
}

/// A before is of the code before the change, so stale by design: it counts as current.
fn seen(p: &Proof, status: Status) -> Status {
    if p.role == Some(Role::Before) && status == Status::Stale { Status::Current } else { status }
}

/// The newest of each key, each with its status; a missing one hides none.
fn newest<'a>(pieces: &[(&'a Proof, Status)]) -> Vec<(&'a Proof, Status)> {
    let kept = |s: &Status| *s != Status::Missing;
    pieces
        .iter()
        .filter(|(p, s)| !kept(s) || !pieces.iter().any(|(q, t)| kept(t) && key(q) == key(p) && q.n > p.n))
        .map(|&(p, s)| (p, seen(p, s)))
        .collect()
}

/// The older pieces of `old` that `new` replaces: those of its key.
pub fn replaces(old: &[Proof], new: &Proof) -> Vec<u32> {
    old.iter().filter(|p| key(p) == key(new)).map(|p| p.n).collect()
}

/// The newest of each subject that no longer speak for the checkout, newest first: named on the
/// brief, each still opening its kept copy.
pub(crate) fn stale<'a>(pieces: &[(&'a Proof, Status)]) -> Vec<&'a Proof> {
    let mut stale: Vec<_> = newest(pieces).into_iter().filter(|(_, s)| *s == Status::Stale).map(|(p, _)| p).collect();
    stale.sort_by_key(|p| std::cmp::Reverse(p.n));
    stale
}

/// The brief draws piece `n`: on its shelf, or named as older code. The user's click there opens it.
pub(crate) fn on_brief(pieces: &[(&Proof, Status)], n: u32) -> bool {
    shelf(pieces).shows(n) || stale(pieces).iter().any(|p| p.n == n)
}

/// The shelf of one task's `pieces`, each with its status now.
pub fn shelf(pieces: &[(&Proof, Status)]) -> Shelf {
    let live = newest(pieces);
    let shown: Vec<&Proof> =
        live.iter().filter(|(_, s)| matches!(s, Status::Current | Status::Unknown)).map(|(p, _)| *p).collect();
    let newest_of = |kind: Kind, role: &dyn Fn(Option<Role>) -> bool| {
        shown.iter().filter(|p| p.kind == kind && role(p.role)).max_by_key(|p| p.n).copied()
    };
    // A pair: a before and an after of one subject; the newest pair by its after.
    let pair = shown
        .iter()
        .filter(|p| p.role == Some(Role::After))
        .filter_map(|after| {
            let before = shown
                .iter()
                .find(|p| p.role == Some(Role::Before) && p.kind == after.kind && key(p).1 == key(after).1)?;
            Some((before.n, after.n))
        })
        .max_by_key(|(_, after)| *after);
    let not_before = |role: Option<Role>| role != Some(Role::Before);
    let see = match pair {
        Some((before, after)) => vec![before, after],
        None => newest_of(Kind::Demo, &not_before)
            .or_else(|| newest_of(Kind::Screenshot, &not_before))
            .map(|p| vec![p.n])
            .unwrap_or_default(),
    };
    let check = newest_of(Kind::Tests, &|_| true);
    Shelf {
        see,
        check: check.map(|p| p.n),
        failing: check.and_then(|p| p.verdict).is_some_and(|v| v.failed > 0),
        understand: newest_of(Kind::Html, &|_| true).map(|p| p.n),
        snippet: newest_of(Kind::Snippet, &|_| true).map(|p| p.n),
        stale: live.iter().filter(|(_, s)| *s == Status::Stale).count(),
    }
}

/// How many pieces a question may name (`task_decision`'s `proof`): its card stays one glance.
pub const MAX_ON_CARD: usize = 2;

/// The tiles of the pieces a question names, in order, every one drawn: an after with its before,
/// `(after, Some(before))`, its partner the one named too, else the newest whose copy is not
/// `gone` and that no other tile holds. A number not among `pieces` is left out.
pub(crate) fn named(pieces: &[&Proof], names: &[u32], gone: &[u32]) -> Vec<(u32, Option<u32>)> {
    let mut tiles: Vec<(u32, Option<u32>)> = Vec::new();
    for &n in names {
        let held = |tiles: &[(u32, Option<u32>)], n: u32| tiles.iter().any(|t| t.0 == n || t.1 == Some(n));
        let Some(p) = pieces.iter().find(|p| p.n == n) else { continue };
        if held(&tiles, n) {
            continue;
        }
        let partner = |role: Role| {
            let of =
                |q: &&&Proof| q.role == Some(role) && q.kind == p.kind && key(q).1 == key(p).1 && !held(&tiles, q.n);
            let named = pieces.iter().filter(of).find(|q| names.contains(&q.n));
            let newest = || {
                pieces.iter().filter(of).filter(|q| !names.contains(&q.n) && !gone.contains(&q.n)).max_by_key(|q| q.n)
            };
            named.or_else(newest).map(|q| q.n)
        };
        tiles.push(match p.role {
            Some(Role::After) => (n, partner(Role::Before)),
            Some(Role::Before) => partner(Role::After).map_or((n, None), |after| (after, Some(n))),
            None => (n, None),
        });
    }
    tiles
}

/// Where piece `n` of `pieces` is on `shelf`.
pub fn place(pieces: &[(&Proof, Status)], shelf: &Shelf, n: u32) -> Place {
    let Some(&(piece, status)) = pieces.iter().find(|(p, _)| p.n == n) else { return Place::Missing };
    let newer = pieces.iter().any(|(p, _)| p.n > n && key(p) == key(piece));
    // A lone before waits for its after; one whose after came was outranked.
    let after = pieces.iter().any(|(p, s)| {
        p.role == Some(Role::After) && p.kind == piece.kind && key(p).1 == key(piece).1 && *s != Status::Missing
    });
    match seen(piece, status) {
        _ if shelf.shows(n) => Place::Shown,
        Status::Missing => Place::Missing,
        Status::Stale => Place::Stale,
        _ if !newer && !after && piece.role == Some(Role::Before) => Place::Held,
        _ => Place::Hidden,
    }
}

/// What the shell found of a task's evidence last it looked: its checkout's tree, and the
/// pieces whose copy is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub tree: Option<String>,
    pub gone: Vec<u32>,
}

/// Every task's evidence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Evidence {
    pub list: Vec<Proof>,
    /// Each task's last check (`Action::EvidenceChecked`): no shelf before its first.
    pub checked: Vec<(TaskId, Checked)>,
    /// Each task's last check asked (`Effect::CheckEvidence`), by number: only its answer is taken.
    pub asked: Vec<(TaskId, u64)>,
    /// The last check's number, all tasks'.
    pub checks: u64,
}

impl Evidence {
    pub fn of(&self, task: TaskId) -> impl Iterator<Item = &Proof> {
        self.list.iter().filter(move |p| p.task == task)
    }

    /// The piece of `task`'s that `raw`, a picture's destination in its agent's reply on a machine, names: the last
    /// up to `newest`, the newest as the reply was made; else the first after it, unless one let go may be meant.
    pub fn called(&self, task: TaskId, raw: &str, newest: u32) -> Option<&Proof> {
        let raw = crate::links::decode(raw)?;
        let called = |at: &There| at.said == raw || there(&raw, &at.root).as_ref() == Some(&at.path);
        let all = || self.of(task).filter(|p| p.there.as_ref().is_some_and(called));
        let whole = self.of(task).any(|p| p.n == 1);
        // One an older worker sent without its path.
        let maybe = self.of(task).any(|p| p.n <= newest && p.there.is_none() && raw.ends_with(&p.name));
        let after = || all().min_by_key(|p| p.n).filter(|_| whole && !maybe);
        all().filter(|p| p.n <= newest).max_by_key(|p| p.n).or_else(after)
    }

    /// The number of `task`'s newest piece; 0: none.
    pub fn newest(&self, task: TaskId) -> u32 {
        self.of(task).map(|p| p.n).max().unwrap_or(0)
    }

    /// Task `task`'s pieces, each with its status as last checked; `None` before a check.
    pub fn statuses(&self, task: TaskId) -> Option<Vec<(&Proof, Status)>> {
        let (_, c) = self.checked.iter().find(|(t, _)| *t == task)?;
        Some(self.of(task).map(|p| (p, p.status(c.tree.as_deref(), !c.gone.contains(&p.n)))).collect())
    }

    /// Adds `proof` as its task's next; the oldest past
    /// `MAX_PER_TASK` goes. Returns the copies of those that went.
    pub fn add(&mut self, mut proof: Proof) -> Vec<String> {
        proof.n = self.newest(proof.task) + 1;
        let task = proof.task;
        self.list.push(proof);
        let mut gone = Vec::new();
        while self.of(task).count() > MAX_PER_TASK {
            let Some(at) = self.list.iter().position(|p| p.task == task) else { break };
            gone.push(self.list.remove(at).file);
        }
        gone
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn proof(task: TaskId, commit: Option<&str>) -> Proof {
        Proof {
            task,
            n: 0,
            kind: Kind::Tests,
            summary: "cargo test: 12 passed".into(),
            name: "test.log".into(),
            file: "1.log".into(),
            commit: commit.map(Into::into),
            dirty: false,
            tree: commit.map(Into::into),
            at: 1,
            created: None,
            subject: None,
            role: None,
            verdict: None,
            text: None,
            there: None,
        }
    }

    /// A call's reply says its piece, as the wire or an MCP result's text carries it.
    #[test]
    fn a_calls_reply_says_the_piece_it_kept() {
        assert_eq!(reply_n(r#"{"ok":true,"evidence":{"n":2,"kind":"tests"}}"#), Some(2));
        let mcp = r#"[{"type":"text","text":"{\"ok\":true,\"evidence\":{\"n\":7}}"}]"#;
        assert_eq!(reply_n(mcp), Some(7));
        let nested = r#"{"evidence":null,"content":[{"type":"text","text":"{\"evidence\":{\"n\":2}}"}]}"#;
        assert_eq!(reply_n(nested), Some(2));
        assert_eq!(reply_n(r#"{"ok":false,"error":"the summary is empty"}"#), None);
        assert_eq!(reply_n(r#"{"ok":true,"evidence":{"n":4294967297}}"#), None);
        assert_eq!(reply_n(r#"{"ok":true,"evid"#), None, "cut");
        let headed = "Wall time: 0.0100 seconds\nOutput:\n{\"ok\":true,\"evidence\":{\"n\":3}}";
        assert_eq!(reply_n(headed), Some(3), "Codex's file");
    }

    /// With no reply kept, a call's detail names its piece: Claude Code's path, Codex's
    /// arguments (with what they say of it), a snippet's text.
    #[test]
    fn a_calls_detail_links_to_the_piece_it_attached() {
        let names = |detail: &str, p: &Proof| link(detail).is_some_and(|l| l.names(p));
        assert_eq!(link(r#"{"kind":"tests"}"#), None);
        assert_eq!(link(""), None);
        let file = proof(1, None);
        let snippet =
            Proof { kind: Kind::Snippet, name: "snippet.txt".into(), text: Some("a\nb\n".into()), ..proof(1, None) };
        assert!(names("/w/out/test.log", &file));
        assert!(names(r#"{"path":"out/test.log","kind":"tests"}"#, &file));
        assert!(!names(r#"{"path":"out/test.log","kind":"tests","role":"after"}"#, &file), "another role");
        assert!(!names(r#"{"path":"out/test.log","kind":"tests","subject":"x"}"#, &file), "another subject");
        assert!(!names("/w/snippet.txt", &snippet), "a snippet by its text alone");
        assert!(names(r#"{"kind":"snippet","text":" a\nb\n"}"#, &snippet));
        assert!(!names(r#"{"kind":"snippet","text":"a"}"#, &snippet));
    }

    #[test]
    fn a_proof_is_stale_once_its_files_change_and_missing_once_its_copy_is_gone() {
        let p = proof(1, Some("aaa"));
        assert_eq!(p.status(Some("aaa"), true), Status::Current);
        assert_eq!(p.status(Some("bbb"), true), Status::Stale);
        assert_eq!(p.status(Some("aaa"), false), Status::Missing);
        assert_eq!(p.status(None, true), Status::Unknown);
        assert_eq!(proof(1, None).status(Some("aaa"), true), Status::Unknown);
    }

    #[test]
    fn a_path_must_lie_inside_a_root_and_outside_what_is_denied() {
        let roots = ["/code/app".to_string(), "/tmp/".to_string()];
        let denied = ["/tmp/home".to_string()];
        assert!(allowed("/code/app/target/shot.png", &roots, &denied));
        assert!(allowed("/tmp/shot.png", &roots, &denied));
        assert!(!allowed("/code/apple/shot.png", &roots, &denied), "a sibling is not inside");
        assert!(!allowed("/code/app", &roots, &denied), "the root itself is no file in it");
        assert!(!allowed("/tmp/home/evidence/2/1.png", &roots, &denied), "Taloplex's own folder");
        assert!(!allowed("/etc/passwd", &roots, &denied));
        assert!(!allowed("/x", &[String::new()], &[]), "an empty root holds nothing");
    }

    #[test]
    fn a_checkout_in_ottospaces_folder_gives_its_files_and_nothing_else_there() {
        let (home, kept, tmp) = (Some("/h/.ottospace"), Some("/h/.ottospace/evidence"), "/tmp");
        let worktree = Some("/h/.ottospace/worktrees/app");
        assert!(reachable("/h/.ottospace/worktrees/app/target/t.log", worktree, tmp, home, kept));
        assert!(!reachable("/h/.ottospace/settings.json", worktree, tmp, home, kept));
        assert!(!reachable("/h/.ottospace/worktrees/other/t.log", worktree, tmp, home, kept), "another task's");
        // A listed `~`: its files, never ottospace's.
        assert!(reachable("/h/notes.txt", Some("/h"), tmp, home, kept));
        assert!(!reachable("/h/.ottospace/materials/1-abc/1.png", Some("/h"), tmp, home, kept));
        assert!(!reachable("/h/.ottospace/evidence/1/1.log", Some("/h"), tmp, home, kept));
        // $TMPDIR, where a test run's home is: outside it.
        let (home, kept) = (Some("/tmp/otto-home"), Some("/tmp/otto-home/evidence"));
        assert!(reachable("/tmp/shot.png", None, tmp, home, kept));
        assert!(!reachable("/tmp/otto-home/notes.txt", None, tmp, home, kept));
        assert!(!reachable("/etc/hosts", None, tmp, home, kept));
    }

    #[test]
    fn a_summary_is_one_short_line_and_a_file_fits_its_kind() {
        assert_eq!(refusal(Kind::Tests, "run.log", "12 passed", None, None), None);
        assert_eq!(refusal(Kind::Screenshot, "after.PNG", "after", None, None), None);
        assert_eq!(refusal(Kind::Tests, "run.log", " ", None, None), Some("the summary is empty".into()));
        assert_eq!(refusal(Kind::Tests, "run.log", "a\nb", None, None), Some("the summary is one line".into()));
        assert!(refusal(Kind::Tests, "run.log", &"x".repeat(MAX_SUMMARY + 1), None, None).is_some());
        assert_eq!(
            refusal(Kind::Screenshot, "run.log", "x", None, None),
            Some("screenshot takes .png, .jpg, .jpeg, .gif, .webp".into())
        );
        assert!(refusal(Kind::Demo, "demo", "x", None, None).is_some(), "no extension");
    }

    #[test]
    fn each_task_numbers_its_own_and_keeps_the_newest() {
        let mut e = Evidence::default();
        (e.add(proof(1, None)), e.add(proof(2, None)), e.add(proof(1, None)));
        let ns: Vec<(TaskId, u32)> = e.list.iter().map(|p| (p.task, p.n)).collect();
        assert_eq!(ns, [(1, 1), (2, 1), (1, 2)]);
        for _ in 0..MAX_PER_TASK - 2 {
            assert!(e.add(proof(1, None)).is_empty());
        }
        assert_eq!(e.add(proof(1, None)), ["1.log"], "the oldest's copy goes");
        e.add(proof(1, None));
        let ns: Vec<u32> = e.of(1).map(|p| p.n).collect();
        assert_eq!((ns.len(), ns[0], *ns.last().unwrap_or(&0)), (MAX_PER_TASK, 3, 18));
        assert_eq!(e.of(2).count(), 1);
    }

    /// A piece `n` of `kind`, its subject and role, current unless said.
    fn piece(n: u32, kind: Kind, subject: &str, role: Option<Role>) -> Proof {
        Proof { n, kind, subject: Some(subject.into()), role, ..proof(1, Some("t")) }
    }

    #[test]
    fn the_shelf_shows_the_newest_current_of_each_and_counts_the_stale() {
        use Kind::*;
        use Role::*;
        use Status::{Current, Stale};
        let shot = |n, s: &str, r| piece(n, Screenshot, s, r);
        let tests =
            |n, failed| Proof { verdict: Some(Verdict { passed: 812, failed }), ..piece(n, Tests, "cargo", None) };
        let cases: Vec<(&str, Vec<(Proof, Status)>, Shelf)> = vec![
            ("none: no shelf", vec![], Shelf::default()),
            (
                "a stale one: only counted",
                vec![(shot(1, "chart", None), Stale)],
                Shelf { stale: 1, ..Shelf::default() },
            ),
            (
                "a before and an after: one tile",
                vec![(shot(1, "chart", Some(Before)), Current), (shot(2, "chart", Some(After)), Current)],
                Shelf { see: vec![1, 2], ..Shelf::default() },
            ),
            ("a lone before: held", vec![(shot(1, "chart", Some(Before)), Current)], Shelf::default()),
            (
                "the same subject twice: the newer",
                vec![(shot(1, "chart", None), Current), (shot(2, "chart", None), Current)],
                Shelf { see: vec![2], ..Shelf::default() },
            ),
            (
                "a newer stale one hides the older current one",
                vec![(shot(1, "chart", None), Current), (shot(2, "chart", None), Stale)],
                Shelf { stale: 1, ..Shelf::default() },
            ),
            (
                "a demo over a screenshot",
                vec![(piece(1, Demo, "flow", None), Current), (shot(2, "chart", None), Current)],
                Shelf { see: vec![1], ..Shelf::default() },
            ),
            (
                "tests: the newest verdict, failing leads",
                vec![(tests(1, 0), Current), (tests(2, 3), Current)],
                Shelf { check: Some(2), failing: true, ..Shelf::default() },
            ),
            (
                "everything: one of each",
                vec![
                    (shot(1, "chart", Some(Before)), Current),
                    (shot(2, "chart", Some(After)), Current),
                    (tests(3, 0), Current),
                    (piece(4, Html, "retry-path", None), Current),
                    (piece(5, Snippet, "429", None), Current),
                    (shot(6, "old", None), Stale),
                ],
                Shelf {
                    see: vec![1, 2],
                    check: Some(3),
                    understand: Some(4),
                    snippet: Some(5),
                    stale: 1,
                    ..Shelf::default()
                },
            ),
        ];
        for (why, pieces, want) in cases {
            let pieces: Vec<(&Proof, Status)> = pieces.iter().map(|(p, s)| (p, *s)).collect();
            assert_eq!(shelf(&pieces), want, "{why}");
        }
    }

    #[test]
    fn each_piece_is_told_where_it_landed_and_what_it_replaced() {
        use Role::*;
        let pieces = [
            piece(1, Kind::Screenshot, "chart", None),
            piece(2, Kind::Screenshot, "chart", None),
            piece(3, Kind::Screenshot, "flow", Some(Before)),
            piece(4, Kind::Screenshot, "old", None),
        ];
        let status = [Status::Current, Status::Current, Status::Current, Status::Stale];
        let pieces: Vec<(&Proof, Status)> = pieces.iter().zip(status).collect();
        let s = shelf(&pieces);
        assert_eq!(place(&pieces, &s, 2), Place::Shown);
        assert_eq!(place(&pieces, &s, 1), Place::Hidden);
        assert_eq!(place(&pieces, &s, 3), Place::Held);
        assert_eq!(place(&pieces, &s, 4), Place::Stale);
        let kept: Vec<Proof> = pieces.iter().take(1).map(|(p, _)| (*p).clone()).collect();
        assert_eq!(replaces(&kept, pieces[1].0), vec![1]);
    }

    #[test]
    fn a_before_taken_before_the_edit_still_pairs_and_a_missing_piece_hides_none() {
        use Role::*;
        let pieces = [
            piece(1, Kind::Screenshot, "chart", Some(Before)),
            piece(2, Kind::Screenshot, "chart", Some(After)),
            piece(3, Kind::Screenshot, "flow", None),
            piece(4, Kind::Screenshot, "flow", None),
            piece(5, Kind::Screenshot, "old", Some(After)),
            piece(6, Kind::Screenshot, "old", Some(Before)),
        ];
        // The before is of the old code: stale. The newer `flow` lost its copy.
        let status = [Status::Stale, Status::Current, Status::Current, Status::Missing, Status::Stale, Status::Stale];
        let pieces: Vec<(&Proof, Status)> = pieces.iter().zip(status).collect();
        let s = shelf(&pieces);
        assert_eq!(s.see, vec![1, 2]);
        assert_eq!(s.stale, 1, "the stale after alone");
        assert!(newest(&pieces).iter().any(|(p, _)| p.n == 3), "the missing newer hides no older");
        assert_eq!(place(&pieces, &s, 6), Place::Hidden, "its after came: outranked, not held");
    }

    #[test]
    fn a_subject_is_short_and_a_role_is_a_pictures() {
        let ok = |kind, name, subject, role| refusal(kind, name, "x", subject, role).is_none();
        assert!(ok(Kind::Screenshot, "a.png", Some("chart"), Some(Role::After)));
        assert!(ok(Kind::Html, "a.html", None, None));
        assert!(ok(Kind::Snippet, "snippet.txt", Some("429"), None));
        assert!(!ok(Kind::Tests, "a.log", None, Some(Role::Before)), "a role is a picture's");
        assert!(!ok(Kind::Screenshot, "a.png", Some(""), None));
        assert!(!ok(Kind::Screenshot, "a.png", Some("a\nb"), None));
        assert!(!ok(Kind::Screenshot, "a.png", Some(&"x".repeat(MAX_SUBJECT + 1)), None));
    }

    /// A question's pieces: each named one drawn, a before with its after; a partner not named is
    /// the newest whose copy is there and that no other tile holds.
    #[test]
    fn named_pieces_each_drawn_a_pair_one_tile() {
        let p = |n: u32, kind: Kind, role: Option<Role>| piece(n, kind, "chart", role);
        let all = [
            p(1, Kind::Screenshot, Some(Role::Before)),
            p(2, Kind::Screenshot, Some(Role::Before)),
            p(3, Kind::Screenshot, Some(Role::After)),
            p(4, Kind::Html, None),
        ];
        let pieces: Vec<&Proof> = all.iter().collect();
        assert_eq!(named(&pieces, &[3], &[]), [(3, Some(2))], "the newest before");
        assert_eq!(named(&pieces, &[3], &[2]), [(3, Some(1))], "a gone one passed over");
        assert_eq!(named(&pieces, &[1, 3], &[]), [(3, Some(1))], "the before named, one tile");
        assert_eq!(named(&pieces, &[1, 2], &[]), [(3, Some(1)), (2, None)], "both befores drawn");
        assert_eq!(named(&pieces, &[4, 9], &[]), [(4, None)], "a number not kept, left out");
    }

    /// A reply names a machine's picture by the path it was attached by, however each wrote it: exactly that one.
    #[test]
    fn a_machines_piece_is_called_by_its_path_there() {
        let at = |n, path: &str, root: &str| Proof {
            n,
            there: Some(There { said: path.into(), path: there(path, root).unwrap(), root: root.into() }),
            ..piece(n, Kind::Screenshot, "menu", None)
        };
        let all = [
            at(1, "./out/a.png", "/w"),
            at(2, "/w/b.png", "/w"),
            at(3, "out/../out/a.png", "/w"),
            at(4, "my shot.png", "/w"),
        ];
        let mut all = Evidence { list: all.into(), ..Default::default() };
        // Given through a link to its worktree.
        if let Some(at) = &mut all.list[1].there {
            at.said = "/tmp/w/b.png".into();
        }
        let task = all.list[0].task;
        let then = |newest| all.called(task, "out/a.png", newest).map(|p| p.n);
        assert_eq!([0, 1, 2, 3].map(then), [1, 1, 1, 3].map(Some), "as its reply was made, else the first after");
        let mut older = all.clone();
        (older.list[0].there, older.list[0].name) = (None, "a.png".into());
        assert!(older.called(task, "out/a.png", 1).is_none(), "it may be the older worker's");
        let let_go = Evidence { list: all.list[2..].into(), ..Default::default() };
        assert!(let_go.called(task, "out/a.png", 1).is_none(), "the one it showed is gone: no later one");
        let called = |raw: &str| all.called(task, raw, 9).map(|p| p.n);
        assert_eq!(called("/tmp/w/b.png"), Some(2));
        for raw in ["out/a.png", "./out/a.png", "/w/out/a.png", "file:///w/out/a.png"] {
            assert_eq!(called(raw), Some(3), "{raw}: the newest");
        }
        assert_eq!((called("b.png"), called("my%20shot.png")), (Some(2), Some(4)));
        for raw in ["a.png", "/w/a.png", "/w2/b.png", "x/b.png", "/b.png", "../b.png", "https://example.com/b.png", ""]
        {
            assert_eq!(called(raw), None, "{raw}");
        }
        let windows = "C:/w/job";
        for path in
            ["out/a.png", "out\\a.png", "C:\\w\\job\\out\\a.png", "c:/W/job/out/a.png", "file:///C:/w/job/out/a.png"]
        {
            assert_eq!(there(path, windows).as_deref(), Some("out/a.png"), "{path}");
        }
        assert_eq!((there("D:/a.png", windows), there("C:/w/jobs/a.png", windows)), (None, None));
    }
}
