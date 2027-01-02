//! Codex. Rollouts: `<codex home>/sessions/<yyyy>/<mm>/<dd>/rollout-<time>-<id>.jsonl`.
//! Schema seen in codex-cli 0.166.0 and in rollouts from earlier 2026 versions.

use ottospace_core::model::call_rows;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ottospace_core::runner::RunnerId;
use serde_json::Value;

use crate::cache::Cache;
use crate::station;
use crate::{
    Batch, Cursor, Event, MAX_OPEN, Refined, SessionReader, SessionRef, Usage, What, id_of, jsonl, recorded_cwd, track,
};
use ottospace_core::activity::Station;

/// The values of an error event's `codex_error_info`: Codex's error kinds, in the snake case it
/// writes. One (`usage_limit_exceeded`) was seen in a rollout; the rest are from Codex's source
/// as remembered, not checked against 0.166. Anything else is shown as `error`.
const ERRORS: &[&str] = &[
    "context_window_exceeded",
    "usage_limit_exceeded",
    "http_connection_failed",
    "response_stream_connection_failed",
    "response_stream_disconnected",
    "response_too_many_failed_attempts",
    "internal_server_error",
    "unauthorized",
    "bad_request",
    "sandbox_error",
    "thread_rollback_failed",
    "other",
];

/// The reasons of an aborted turn. `interrupted` (Esc) is no error. Anything else is shown as `aborted`.
const ABORTS: &[&str] = &["replaced", "review_ended"];

pub struct Codex {
    home: PathBuf,
    /// How many rollouts `sessions` looks at, newest day first. Rollouts have no index by directory.
    pub max_files: usize,
    heads: Cache<Head>,
    /// Thread names by session id, from `session_index.jsonl`: read again only when it changed.
    names: Cache<Arc<HashMap<String, String>>>,
    /// The last turn's model by rollout: read again only when the rollout changed.
    models: Cache<Option<String>>,
}

/// What a rollout's first records say. They do not change as the file grows.
#[derive(Clone)]
struct Head {
    id: String,
    cwd: PathBuf,
    started: Option<u64>,
    model: Option<String>,
    parent: Option<String>,
}

impl Codex {
    /// A relative or empty `home` has no sessions.
    pub fn new(home: PathBuf) -> Self {
        Self { home, max_files: 1000, heads: Cache::default(), names: Cache::default(), models: Cache::default() }
    }

    /// Session `id`'s rollout, of any day: `rollout-2026-01-02T03-04-05-<id>.jsonl`.
    fn rollout(&self, id: &str) -> Option<PathBuf> {
        let mut rollouts = Vec::new();
        if self.home.is_absolute() {
            newest_first(&self.home.join("sessions"), 3, usize::MAX, &mut rollouts);
        }
        let ends = format!("-{id}.jsonl");
        let named = |path: &PathBuf| path.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.ends_with(&ends));
        rollouts.into_iter().find(|path| named(path) && head(path).is_some_and(|head| head.id == id))
    }

    fn name(&self, id: &str) -> Option<String> {
        let index = Some(self.home.join("session_index.jsonl")).filter(|_| self.home.is_absolute())?;
        let (names, ..) = self.names.get(&index, || Some(Arc::new(thread_names(&index))))?;
        names.get(id).cloned()
    }
}

impl SessionReader for Codex {
    fn runner(&self) -> RunnerId {
        RunnerId::Codex
    }

    fn sessions(&self, dirs: &[PathBuf]) -> io::Result<Vec<SessionRef>> {
        crate::absolute(dirs)?;
        let mut rollouts = Vec::new();
        if self.home.is_absolute() {
            newest_first(&self.home.join("sessions"), 3, self.max_files, &mut rollouts);
        }
        let mut sessions = Vec::new();
        for path in &rollouts {
            let Some((head, modified, len)) = self.heads.get(path, || head(path)) else { continue };
            if dirs.iter().any(|dir| head.cwd.starts_with(dir)) {
                let (runner, path, last_activity) = (RunnerId::Codex, path.clone(), Some(modified));
                let Head { id, cwd, started, model, parent } = head;
                let (pid, busy, holders) = (None, None, Vec::new());
                let session = SessionRef {
                    runner,
                    id,
                    cwd,
                    path,
                    started,
                    last_activity,
                    len: Some(len),
                    model,
                    pid,
                    busy,
                    holders,
                    parent,
                };
                sessions.push(session);
            }
        }
        let rollouts = rollouts.into_iter().collect::<HashSet<_>>();
        self.heads.keep(&rollouts);
        self.models.keep(&rollouts);
        sessions.sort_by_key(|s| std::cmp::Reverse(s.last_activity));
        Ok(sessions)
    }

    /// The model of the last turn near the end of the rollout, else the first turn's.
    fn model(&self, session: &SessionRef) -> Option<String> {
        let last = self.models.get(&session.path, || Some(last_model(&session.path)));
        last.and_then(|(model, ..)| model).or(session.model.clone())
    }

    /// The thread's name in `<codex home>/session_index.jsonl`, for the sessions that have one.
    /// A rollout itself records no title.
    fn title(&self, session: &SessionRef) -> Option<String> {
        self.name(&session.id)
    }

    /// `rollout-<time>-<id>.jsonl`, of any day: not the newest `max_files` alone.
    fn titled(&self, id: &str) -> Option<Option<String>> {
        self.rollout(id).map(|_| self.name(id))
    }

    /// By its id alone: its rollout, of any day, says its folder itself.
    fn path_of(&self, _cwd: &Path, id: &str) -> Option<PathBuf> {
        self.rollout(id)
    }

    /// The rollouts whose `parent_thread_id` is this session's: its sub-agents. Among the
    /// newest `max_files`, as `sessions` looks.
    fn subagents(&self, session: &SessionRef) -> Vec<SessionRef> {
        let mut rollouts = Vec::new();
        if self.home.is_absolute() {
            newest_first(&self.home.join("sessions"), 3, self.max_files, &mut rollouts);
        }
        let mut subs = Vec::new();
        for path in rollouts {
            let Some((head, modified, len)) = self.heads.get(&path, || head(&path)) else { continue };
            if head.parent.as_deref() == Some(session.id.as_str()) {
                let Head { id, cwd, started, model, parent } = head;
                let (runner, last_activity, pid, busy) = (RunnerId::Codex, Some(modified), None, None);
                let holders = Vec::new();
                subs.push(SessionRef {
                    runner,
                    id,
                    cwd,
                    path,
                    started,
                    last_activity,
                    len: Some(len),
                    model,
                    pid,
                    busy,
                    holders,
                    parent,
                });
            }
        }
        subs.sort_by(|a, b| a.path.cmp(&b.path));
        subs
    }

    fn read(&self, session: &SessionRef, after: Cursor, budget: u64) -> io::Result<Batch> {
        let (file, mut cursor, restarted) = crate::open(&session.path, after)?;
        let mut events = Vec::new();
        let mut skipping = cursor.skipping;
        let (offset, more) = jsonl::lines(file, cursor.offset, budget, &mut skipping, |line| {
            if let Ok(record) = serde_json::from_str::<Value>(line) {
                record_events(&record, &mut cursor, &mut events);
            }
            false
        })?;
        (cursor.offset, cursor.skipping) = (offset, skipping);
        Ok(Batch { events, cursor, restarted, more })
    }
}

/// The model of the last `turn_context` in the last 256 KiB of a rollout.
fn last_model(path: &Path) -> Option<String> {
    let lines = jsonl::tail(path, 256 << 10).ok()?;
    let turns = lines.iter().rev().filter(|l| l.contains(r#""type":"turn_context""#));
    let mut turns = turns.filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|r| r["type"] == "turn_context");
    turns.find_map(|r| name_of(&r["payload"]["model"]))
}

/// Thread names by session id: `{"id", "thread_name", "updated_at"}` a line, a later line for an
/// id replacing an earlier one. Only the index's last 1 MiB is read.
fn thread_names(index: &Path) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for line in jsonl::tail(index, 1 << 20).unwrap_or_default() {
        let Ok(record) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = name_of(&record["id"]) else { continue };
        match record["thread_name"].as_str().and_then(crate::title_text) {
            Some(name) => names.insert(id, name),
            None => names.remove(&id),
        };
    }
    names
}

/// Collects up to `max` rollout files, walking `depth` levels of date folders with the newest names first.
fn newest_first(dir: &Path, depth: usize, max: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort_by(|a, b| b.cmp(a));
    for path in paths {
        if out.len() >= max {
            return;
        }
        if depth > 0 {
            newest_first(&path, depth - 1, max, out);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

/// A session id or a model, as written, if it is a name (`station::is_name`).
fn name_of(value: &Value) -> Option<String> {
    value.as_str().filter(|text| station::is_name(text)).map(str::to_string)
}

/// What a rollout says about its session. None if its id is not a name or its cwd not a plain path.
fn head(path: &Path) -> Option<Head> {
    // Line 1 is `session_meta` (long: it holds the base instructions); `turn_context` follows soon.
    let head = jsonl::head(path, 16, 4 << 20).ok()?;
    let meta = &head.iter().find(|r| r["type"] == "session_meta")?["payload"];
    let context = head.iter().find(|r| r["type"] == "turn_context");
    Some(Head {
        id: name_of(&meta["id"])?,
        cwd: recorded_cwd(meta["cwd"].as_str()?)?,
        started: meta["timestamp"].as_str().and_then(jsonl::parse_time),
        model: context.and_then(|r| name_of(&r["payload"]["model"])),
        parent: name_of(&meta["parent_thread_id"]),
    })
}

/// A message's text: a string, or its `text` items one after another.
fn text_of(value: &Value) -> String {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let texts = items.iter().filter(|item| item["type"] == "text").filter_map(|item| item["text"].as_str());
    value.as_str().map_or_else(|| texts.collect::<Vec<_>>().join("\n\n"), str::to_string)
}

/// A message item's pictures: each `input_image` a base64 `data:` URL, at most `MAX_IMAGES`.
/// e.g. `{"type":"input_image","image_url":"data:image/png;base64,iVBOR..."}`.
fn pictures_of(content: &Value) -> Vec<crate::Image> {
    let items = content.as_array().map(Vec::as_slice).unwrap_or_default();
    let image = |item: &Value| {
        let url = item["image_url"].as_str().filter(|_| item["type"] == "input_image")?;
        let (media, base64) = url.strip_prefix("data:")?.split_once(";base64,")?;
        crate::Image::of(media, base64)
    };
    items.iter().filter_map(image).take(crate::MAX_IMAGES).collect()
}

fn record_events(record: &Value, cursor: &mut Cursor, events: &mut Vec<Event>) {
    let at = jsonl::time_of(record);
    let mut emit = |what| events.push(Event { at, what });
    let payload = &record["payload"];
    // A message item's pictures go to the user event right after it, or to none: one ottospace
    // never saw an event for (an injected message) gives the next prompt nothing.
    let pictures = std::mem::take(&mut cursor.pictures);
    match (record["type"].as_str().unwrap_or(""), payload["type"].as_str().unwrap_or("")) {
        ("turn_context", _) => {
            if let Some(model) = name_of(&payload["model"])
                && cursor.model.as_ref() != Some(&model)
                && let Some(from) = cursor.model.replace(model.clone())
            {
                emit(What::ModelChange { from, to: model });
            }
        }
        ("compacted", _) => emit(What::Compaction { tokens_after: None }),
        ("event_msg", "user_message") => {
            emit(cursor.said_with(true, || text_of(&payload["message"]), || pictures).unwrap_or(What::UserMessage))
        }
        // The message item the user event follows: its pictures as `data:` URLs.
        ("response_item", "message") if payload["role"] == "user" && cursor.words => {
            cursor.pictures = pictures_of(&payload["content"]);
        }
        ("event_msg", "agent_message") => {
            if let Some(said) = cursor.said(false, || text_of(&payload["message"])) {
                emit(said);
            }
        }
        ("event_msg", "token_count") => {
            // `info` is null on a record that only carries rate limits.
            let info = &payload["info"];
            if let Some(last) = info["last_token_usage"].as_object() {
                let count = |key: &str| last.get(key).and_then(Value::as_u64).unwrap_or(0);
                let (input, output, cached) =
                    (count("input_tokens"), count("output_tokens"), count("cached_input_tokens"));
                let window = info["model_context_window"].as_u64();
                emit(What::ModelStep {
                    model: cursor.model.clone(),
                    usage: Some(Usage { input, output, cached, cache_write: None }),
                    window,
                });
            }
        }
        // Esc is not an error; any other reason is.
        ("event_msg", "turn_aborted") if payload["reason"] != "interrupted" => {
            emit(What::Error { kind: station::code(payload["reason"].as_str().unwrap_or(""), ABORTS, "aborted") })
        }
        ("event_msg", "error" | "stream_error") => emit(What::Error {
            kind: station::code(payload["codex_error_info"].as_str().unwrap_or(""), ERRORS, "error"),
        }),
        // Earlier rollouts name the call the command belongs to.
        ("event_msg", "exec_command_end") => refine(cursor, id_of(&payload["call_id"]), payload),
        ("event_msg", "sub_agent_activity") => subagent(payload, &mut emit),
        ("event_msg", "item_completed") => {
            let item = &payload["item"];
            match item["type"].as_str() {
                Some("UserMessage") => {
                    emit(cursor.said_with(true, || text_of(&item["content"]), || pictures).unwrap_or(What::UserMessage))
                }
                // No call id here: the command is the open `exec` call's, if exactly one is open.
                Some("CommandExecution") => {
                    let only = (cursor.open.len() == 1).then(|| cursor.open.first().cloned()).flatten();
                    refine(cursor, only, item)
                }
                Some("SubAgentActivity") => subagent(item, &mut emit),
                _ => {}
            }
        }
        (
            "response_item",
            "function_call" | "custom_tool_call" | "local_shell_call" | "tool_search_call" | "web_search_call",
        ) => {
            let kind = payload["type"].as_str().unwrap_or("");
            let tool = payload["name"].as_str().unwrap_or(kind);
            let Some(id) = id_of(&payload["call_id"]).or(id_of(&payload["id"])) else { return };
            let (station, summary) = describe(tool, payload);
            let label = mcp(tool, payload).unwrap_or_else(|| station::tool_label(tool));
            let patch = payload["input"].as_str().filter(|_| cursor.edits && tool == "apply_patch");
            let diff = patch.and_then(ottospace_core::diff::codex_patch);
            // Drawn by what they made, which their reply names: a proof, a message to another agent.
            if cursor.edits && ottospace_core::transcript::keeps_reply(&label) {
                track(&mut cursor.proofs, id.clone());
            }
            let special = call_rows::special(&label);
            if special.is_some_and(|special| special.go.is_some()) {
                track(&mut cursor.goes, id.clone());
            }
            // The arguments whole where its row is read from them (`call_rows::SPECIAL`).
            let whole = special.is_some_and(|special| special.keeps == call_rows::Keeps::Input);
            let detail = payload["arguments"].as_str().filter(|_| cursor.words && whole).map(|args| {
                ottospace_core::transcript::Text::new(ottospace_core::transcript::cut(
                    args,
                    ottospace_core::glance::MAX_DETAIL,
                ))
            });
            emit(What::ToolStart { id: id.clone(), tool: label, station, summary, detail, diff, gist: None });
            if station == Station::Shell {
                crate::asked_prs(cursor, &id, &script(payload)).map(&mut emit);
            }
            if kind == "web_search_call" {
                // A web search is written once, when it is over.
                emit(What::ToolEnd { id, failed: false, station: None, summary: None, output: None });
            } else if tool == "exec" {
                track(&mut cursor.open, id);
            }
        }
        (
            "response_item",
            "function_call_output" | "custom_tool_call_output" | "local_shell_call_output" | "tool_search_output",
        ) => {
            let Some(id) = id_of(&payload["call_id"]) else { return };
            cursor.open.remove(&id);
            // What the call's command turned out to be, if a record said.
            let refined = cursor.refined.remove(&id);
            let (failed, station, summary) =
                refined.map_or((false, None, None), |r| (r.failed, Some(r.station), Some(r.summary)));
            // No record says an MCP call failed: `{"ok":true}` is a call done, anything else a refusal.
            // Escaped where the output is a string of JSON.
            let refused = cursor.goes.remove(&id)
                && !ottospace_core::gist::output(&payload["output"]).text().replace('\\', "").contains(r#""ok":true"#);
            let failed = failed || refused;
            // A proof call's reply, which names its piece.
            let output = cursor.proofs.remove(&id).then(|| ottospace_core::gist::output(&payload["output"]));
            let opened = crate::opened_prs(cursor, &id, &payload["output"]);
            emit(What::ToolEnd { id, failed, station, summary, output });
            opened.map(&mut emit);
        }
        _ => {}
    }
}

/// Notes what call `id`'s command was: its station and label, and whether it failed.
/// A call that ran several commands keeps the last one's name, and failed if any did.
fn refine(cursor: &mut Cursor, id: Option<String>, item: &Value) {
    let (Some(id), Some((station, summary))) = (id, command(&item["command"])) else { return };
    let failed = item["status"] == "failed" || item["exit_code"].as_i64().is_some_and(|code| code != 0);
    let failed = failed || cursor.refined.get(&id).is_some_and(|r| r.failed);
    if cursor.refined.len() >= MAX_OPEN {
        cursor.refined.pop_first();
    }
    cursor.refined.insert(id, Refined { station, summary, failed });
}

/// A command's station and label: a string is a command line; an array is its words, used as they are.
fn command(command: &Value) -> Option<(Station, String)> {
    if let Some(line) = command.as_str() {
        return Some((Station::Shell, station::command_label(line)));
    }
    let words: Vec<&str> = command.as_array()?.iter().filter_map(Value::as_str).collect();
    Some((Station::Shell, station::argv_label(&words)))
}

/// `function_call` arguments: a JSON string.
fn arguments(payload: &Value) -> Value {
    payload["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null)
}

/// What a shell call runs: its script (`custom_tool_call`), its command, or what its shell is given
/// (`["bash", "-lc", "gh pr create"]`).
fn script(payload: &Value) -> String {
    if let Some(input) = payload["input"].as_str() {
        return input.into();
    }
    let arguments = arguments(payload);
    let ran = [&arguments["cmd"], &arguments["command"], &payload["action"]["command"]];
    let words = |ran: &Value| match ran {
        Value::String(line) => Some(line.clone()),
        Value::Array(words) => {
            let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
            Some(match words[..] {
                [_, flag, line, ..] if flag.starts_with('-') && flag.ends_with('c') => line.into(),
                _ => words.join(" "),
            })
        }
        _ => None,
    };
    ran.into_iter().find_map(words).unwrap_or_default()
}

fn subagent(activity: &Value, emit: &mut impl FnMut(What)) {
    let Some(id) = id_of(&activity["agent_thread_id"]) else { return };
    match activity["kind"].as_str() {
        Some("started") => {
            // The last part of e.g. `root/reviewer`.
            let last = activity["agent_path"].as_str().and_then(|p| p.rsplit('/').next()).unwrap_or("");
            emit(What::SubAgentStart { id, label: station::name(last, "agent") })
        }
        Some("completed" | "interrupted" | "failed") => emit(What::SubAgentEnd { id }),
        _ => {}
    }
}

/// An MCP call's label, `server/tool` (else `mcp`): its server's tools come in its namespace,
/// e.g. `mcp__github` with `name` `create_issue`. None for any other call.
fn mcp(tool: &str, payload: &Value) -> Option<String> {
    let server = payload["namespace"].as_str()?.strip_prefix("mcp__")?.trim_end_matches("__");
    Some(if station::is_name(server) && station::is_name(tool) { format!("{server}/{tool}") } else { "mcp".into() })
}

/// A tool call's station and label, from its name and the names in its arguments.
fn describe(tool: &str, payload: &Value) -> (Station, String) {
    if payload["namespace"] == "collaboration" {
        return (Station::Agents, station::tool_label(tool));
    }
    if let Some(label) = mcp(tool, payload) {
        // The one table decides: MCP, as for any `mcp__` tool.
        return (station::classify("mcp__", None), label);
    }
    let arguments = arguments(payload);
    let ran = [&arguments["cmd"], &arguments["command"], &payload["action"]["command"]].into_iter().find_map(command);
    let shell = station::classify(tool, None) == Station::Shell;
    match (ran, tool) {
        (Some(ran), _) if shell => ran,
        // The first file a patch names, e.g. `*** Update File: src/main.rs`.
        (_, "apply_patch") => {
            let lines = payload["input"].as_str().unwrap_or("").lines();
            let file = lines.filter_map(|l| l.strip_prefix("*** ")).find_map(|l| l.split_once(" File: "));
            (Station::Files, file.map_or_else(|| tool.to_string(), |(_, path)| station::path_label(path)))
        }
        _ => (station::classify(tool, None), station::tool_label(tool)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn commands_are_named_from_their_words() {
        let cases = [
            (json!("ls -la"), Station::Shell, "ls"),
            (json!(["/bin/zsh", "-lc", "git -C client push"]), Station::Shell, "git push"),
            (json!(["bash", "-c", "ls"]), Station::Shell, "ls"),
            (json!(["git", "status"]), Station::Shell, "git status"),
            (json!(["git", "private-thing"]), Station::Shell, "git"),
            (json!(["private tool", "git", "push"]), Station::Shell, "shell"),
            (json!(["ls", "a; curl private"]), Station::Shell, "ls"),
        ];
        for (words, station, label) in cases {
            assert_eq!(command(&words), Some((station, label.to_string())), "{words}");
        }
        assert_eq!(command(&json!(null)), None);
    }

    #[test]
    fn describes_calls_by_name_only() {
        let cases = [
            (
                json!({"name": "exec_command", "arguments": "{\"cmd\":\"rg secret src\",\"workdir\":\"/w\"}"}),
                Station::Shell,
                "rg",
            ),
            (
                json!({"name": "shell", "arguments": "{\"command\":[\"bash\",\"-lc\",\"curl example.com\"]}"}),
                Station::Shell,
                "curl",
            ),
            (
                json!({"name": "shell", "arguments": "{\"command\":[\"private-tool\",\"--key\",\"abc\"]}"}),
                Station::Shell,
                "shell",
            ),
            (json!({"name": "exec", "input": "text(await run('anything'))"}), Station::Shell, "exec"),
            (
                json!({"name": "apply_patch", "input": "*** Begin Patch\n*** Update File: /w/src/main.rs\n+secret\n"}),
                Station::Files,
                "src/main.rs",
            ),
            (
                json!({"name": "apply_patch", "input": "*** Update File: a private sentence, not a path\n"}),
                Station::Files,
                "file",
            ),
            (json!({"name": "apply_patch", "input": "*** Add File: /tmp/TOKEN=abc/x.txt\n"}), Station::Files, "file"),
            (json!({"name": "apply_patch", "input": "garbage"}), Station::Files, "apply_patch"),
            (
                json!({"name": "spawn_agent", "namespace": "collaboration", "arguments": "{\"message\":\"private\"}"}),
                Station::Agents,
                "spawn_agent",
            ),
            (json!({"name": "private_name", "namespace": "collaboration", "arguments": "{}"}), Station::Agents, "tool"),
            (
                json!({"name": "sleep", "namespace": "clock", "arguments": "{\"duration_ms\":5}"}),
                Station::Other,
                "sleep",
            ),
            (
                json!({"name": "create_issue", "namespace": "mcp__github__", "arguments": "{\"title\":\"private\"}"}),
                Station::Mcp,
                "github/create_issue",
            ),
            (
                json!({"name": "search", "namespace": "mcp__team__east", "arguments": "{}"}),
                Station::Mcp,
                "team__east/search",
            ),
            (json!({"name": "private thing", "namespace": "mcp__my server", "arguments": "{}"}), Station::Mcp, "mcp"),
            (
                json!({"name": "mcp__playwright__browser_click", "arguments": "{}"}),
                Station::Mcp,
                "playwright/browser_click",
            ),
            (json!({"name": "update_plan", "arguments": "not json"}), Station::Other, "update_plan"),
            (json!({"name": "private_tool", "arguments": "{\"cmd\":\"curl x\"}"}), Station::Other, "tool"),
        ];
        for (payload, station, summary) in cases {
            let tool = payload["name"].as_str().unwrap();
            assert_eq!(describe(tool, &payload), (station, summary.to_string()), "{payload}");
        }
    }

    fn record(kind: &str, payload: Value) -> Value {
        json!({"timestamp": "2026-11-12T09:00:00.000Z", "type": kind, "payload": payload})
    }

    /// The words of a message and a reply only for the watch view's cursor.
    #[test]
    fn words_only_for_a_cursor_that_asks() {
        let said = [
            record("event_msg", json!({"type": "user_message", "message": "secret prompt"})),
            record("event_msg", json!({"type": "agent_message", "message": "secret reply"})),
        ];
        let read = |mut cursor: Cursor| {
            let mut events = Vec::new();
            said.iter().for_each(|r| record_events(r, &mut cursor, &mut events));
            events.into_iter().map(|e| e.what).collect::<Vec<_>>()
        };
        assert_eq!(read(Cursor::default()), [What::UserMessage]);
        let text = ottospace_core::transcript::Text::new;
        let words = [
            What::Words { user: true, text: text("secret prompt"), images: vec![] },
            What::Words { user: false, text: text("secret reply"), images: vec![] },
        ];
        assert_eq!(read(Cursor::with_words()), words);
        // A prompt's pictures, in the message item before its event: with its words.
        let url = "data:image/png;base64,aGk=";
        let content = json!([{"type": "input_text", "text": "made-up"}, {"type": "input_image", "image_url": url}]);
        let pictured = [
            record("response_item", json!({"type": "message", "role": "user", "content": content})),
            record("event_msg", json!({"type": "user_message", "message": "secret prompt"})),
            record("event_msg", json!({"type": "user_message", "message": "again"})),
            // An injected message's pictures, then another record: the prompt after gets none.
            record("response_item", json!({"type": "message", "role": "user", "content": content})),
            record("event_msg", json!({"type": "token_count", "info": null})),
            record("event_msg", json!({"type": "user_message", "message": "later"})),
        ];
        let (mut cursor, mut events) = (Cursor::with_words(), Vec::new());
        pictured.iter().for_each(|r| record_events(r, &mut cursor, &mut events));
        let png = crate::Image { media: "image/png".into(), base64: "aGk=".into() };
        let images: Vec<Vec<crate::Image>> = events
            .into_iter()
            .filter_map(|e| match e.what {
                What::Words { images, .. } => Some(images),
                _ => None,
            })
            .collect();
        assert_eq!(images, [vec![png], vec![], vec![]], "once, the next record's alone");
        // The current format (0.166): the prompt in `item_completed`'s `UserMessage` content.
        let item = json!({"type": "UserMessage", "content": [{"type": "text", "text": "secret prompt"}]});
        let (mut cursor, mut events) = (Cursor::with_words(), Vec::new());
        record_events(&record("event_msg", json!({"type": "item_completed", "item": item})), &mut cursor, &mut events);
        assert_eq!(events.into_iter().map(|e| e.what).collect::<Vec<_>>(), [words[0].clone()]);
    }

    fn exec(call: &str) -> Value {
        record("response_item", json!({"type": "custom_tool_call", "call_id": call, "name": "exec", "input": "x"}))
    }

    fn ran(words: Value, status: &str) -> Value {
        let item = json!({"type": "CommandExecution", "id": "i", "command": words, "status": status});
        record("event_msg", json!({"type": "item_completed", "item": item}))
    }

    fn output(call: &str) -> Value {
        record("response_item", json!({"type": "custom_tool_call_output", "call_id": call, "output": []}))
    }

    fn fold(records: &[Value]) -> (Cursor, Vec<Event>) {
        let (mut cursor, mut events) = (Cursor::default(), Vec::new());
        records.iter().for_each(|r| record_events(r, &mut cursor, &mut events));
        (cursor, events)
    }

    /// Each ended call as (the call's name in the test, failed, the label its end brought).
    fn ends(records: &[Value]) -> Vec<(String, bool, Option<String>)> {
        let (cursor, events) = fold(records);
        assert!(cursor.open.is_empty() && cursor.refined.is_empty(), "nothing is kept once every call ended");
        let call =
            |id: &str| ["a", "b"].into_iter().find(|c| crate::opaque(c).as_deref() == Some(id)).unwrap().to_string();
        let ends = events.into_iter().filter_map(|e| match e.what {
            What::ToolEnd { id, failed, summary, .. } => Some((call(&id), failed, summary)),
            _ => None,
        });
        ends.collect()
    }

    /// A `task_evidence` or `session_send` call's reply is kept, for a cursor that keeps outputs: it
    /// names the piece, or the draft, its row draws. Another call's is not.
    #[test]
    fn a_task_evidence_calls_reply_is_kept() {
        let call = |id: &str, name: &str| {
            record(
                "response_item",
                json!({"type": "function_call", "call_id": id, "name": name,
                "namespace": "mcp__ottospace_task__", "arguments": "{}"}),
            )
        };
        let done = |id: &str| {
            record(
                "response_item",
                json!({"type": "function_call_output", "call_id": id,
                "output": "{\"ok\":true,\"evidence\":{\"n\":2}}"}),
            )
        };
        let records = ["task_evidence", "session_send"]
            .map(|name| [call("a", name), call("b", "workspace"), done("a"), done("b")]);
        let records = records.concat();
        let read = |mut cursor: Cursor| {
            let mut events = Vec::new();
            records.iter().for_each(|r| record_events(r, &mut cursor, &mut events));
            assert!(cursor.proofs.is_empty(), "nothing kept once ended");
            let outputs = events.into_iter().filter_map(|e| match e.what {
                What::ToolEnd { output, .. } => Some(output.map(|o| o.text().to_string())),
                _ => None,
            });
            outputs.collect::<Vec<_>>()
        };
        let reply = Some(r#"{"ok":true,"evidence":{"n":2}}"#.to_string());
        assert_eq!(read(Cursor { edits: true, ..Cursor::default() }), [reply.clone(), None, reply, None]);
        assert_eq!(read(Cursor::default()), [None, None, None, None]);
    }

    /// A memory save's arguments are its detail, for a cursor that asks for words: its row reads
    /// its note and scope from them, read again from the file.
    #[test]
    fn a_memory_saves_arguments_are_its_detail() {
        let call = json!({"type": "function_call", "call_id": "m", "name": "agent_memory",
            "namespace": "mcp__ottospace_task__", "arguments": "{\"key\":\"k\",\"note\":\"n\"}"});
        let read = |mut cursor: Cursor| {
            let mut events = Vec::new();
            record_events(&record("response_item", call.clone()), &mut cursor, &mut events);
            events.into_iter().find_map(|e| match e.what {
                What::ToolStart { detail, .. } => Some(detail.map(|d| d.text().to_string())),
                _ => None,
            })
        };
        assert_eq!(read(Cursor::default()), Some(None));
        let words = read(Cursor { words: true, ..Cursor::default() }).flatten();
        let row = words.and_then(|d| ottospace_core::memory::row(&d, ottospace_core::transcript::Call::Done, None));
        assert_eq!(row, Some(("Remembered · General".into(), "n".into())));
    }

    /// A pane's call keeps its arguments, for its row to open it again; one refused is a failed call.
    #[test]
    fn a_call_that_opened_a_pane_keeps_what_it_opened_and_whether_it_did() {
        let call = |id: &str, tool: &str, args: &str| {
            record(
                "response_item",
                json!({"type": "function_call", "call_id": id, "name": tool,
                "namespace": "mcp__ottospace_task__", "arguments": args}),
            )
        };
        let end = |id: &str, said: &str| {
            record(
                "response_item",
                json!({"type": "function_call_output", "call_id": id, "output": [
                    {"type": "input_text", "text": "Wall time: 0.0100 seconds\nOutput:"},
                    {"type": "input_text", "text": said}]}),
            )
        };
        let page = r#"{"url":"https://example.com/a"}"#;
        let records = [
            call("a", "open_file", r#"{"path":"/w/a.html"}"#),
            end("a", r#"{"ok":true}"#),
            call("b", "web_open", page),
            end("b", "no such profile"),
        ];
        let (mut cursor, mut events) = (Cursor { words: true, ..Cursor::default() }, Vec::new());
        records.iter().for_each(|r| record_events(r, &mut cursor, &mut events));
        let mut details = Vec::new();
        let mut failures = Vec::new();
        for event in events {
            match event.what {
                What::ToolStart { detail, .. } => details.push(detail.map(|d| d.text().to_string())),
                What::ToolEnd { failed, .. } => failures.push(failed),
                _ => {}
            }
        }
        assert_eq!(details, [Some(r#"{"path":"/w/a.html"}"#.to_string()), Some(page.to_string())]);
        assert_eq!(failures, [false, true]);
    }

    #[test]
    fn an_mcp_call_is_named_by_its_server_and_tool() {
        let call = json!({"type": "function_call", "call_id": "m", "name": "create_issue", "namespace": "mcp__github", "arguments": "{}"});
        let (_, events) = fold(&[record("response_item", call)]);
        let starts: Vec<_> = events
            .into_iter()
            .filter_map(|e| match e.what {
                What::ToolStart { tool, station, summary, .. } => Some((tool, station, summary)),
                _ => None,
            })
            .collect();
        let label = "github/create_issue".to_string();
        assert_eq!(starts, [(label.clone(), Station::Mcp, label)]);
    }

    #[test]
    fn a_command_belongs_to_the_one_open_call() {
        let records =
            [exec("a"), ran(json!(["ls"]), "completed"), ran(json!(["cargo", "test"]), "failed"), output("a")];
        assert_eq!(ends(&records), [("a".to_string(), true, Some("cargo test".to_string()))]);
    }

    #[test]
    fn parallel_calls_do_not_take_each_others_commands() {
        // Two calls open: nothing says whose command it was, so neither is renamed.
        let records = [exec("a"), exec("b"), ran(json!(["curl", "x"]), "failed"), output("b"), output("a")];
        assert_eq!(ends(&records), [("b".to_string(), false, None), ("a".to_string(), false, None)]);
        // Earlier rollouts name the call: each gets its own, whatever the order.
        let end = |call: &str, words: Value, code: i64| {
            record(
                "event_msg",
                json!({"type": "exec_command_end", "call_id": call, "command": words, "exit_code": code}),
            )
        };
        let call = |id: &str| {
            record(
                "response_item",
                json!({"type": "function_call", "call_id": id, "name": "exec_command", "arguments": "{}"}),
            )
        };
        let done =
            |id: &str| record("response_item", json!({"type": "function_call_output", "call_id": id, "output": ""}));
        let records =
            [call("a"), call("b"), end("b", json!(["curl", "x"]), 0), end("a", json!(["ls"]), 2), done("a"), done("b")];
        let expected =
            [("a".to_string(), true, Some("ls".to_string())), ("b".to_string(), false, Some("curl".to_string()))];
        assert_eq!(ends(&records), expected);
    }

    #[test]
    fn errors_come_from_a_table_and_empty_ids_are_no_ids() {
        let kinds = |records: &[Value]| {
            let kinds = fold(records).1.into_iter().filter_map(|e| match e.what {
                What::Error { kind } => Some(kind),
                _ => None,
            });
            kinds.collect::<Vec<_>>()
        };
        let error =
            |info: &str| record("event_msg", json!({"type": "error", "message": "private", "codex_error_info": info}));
        let aborted = |reason: &str| record("event_msg", json!({"type": "turn_aborted", "reason": reason}));
        let records = [
            error("usage_limit_exceeded"),
            error("zz_private_code"),
            error("Key sk-1 is over its limit"),
            aborted("replaced"),
            aborted("zz_private_reason"),
            aborted("interrupted"),
        ];
        assert_eq!(kinds(&records), ["usage_limit_exceeded", "error", "error", "replaced", "aborted"]);

        let (cursor, events) = fold(&[exec(""), output(""), ran(json!(["ls"]), "completed")]);
        assert!(events.is_empty() && cursor.open.is_empty() && cursor.refined.is_empty(), "{events:?}");
    }

    #[test]
    fn a_cursor_does_not_grow_without_bound() {
        let starts: Vec<Value> = (0..2000).map(|i| exec(&format!("call-{i}"))).collect();
        let (mut cursor, mut events) = fold(&starts);
        assert_eq!(cursor.open.len(), MAX_OPEN);
        let end = |call: usize| {
            let words = json!(["ls"]);
            record("event_msg", json!({"type": "exec_command_end", "call_id": format!("c{call}"), "command": words}))
        };
        (0..2000).for_each(|i| record_events(&end(i), &mut cursor, &mut events));
        assert_eq!(cursor.refined.len(), MAX_OPEN);
    }

    #[test]
    fn a_patch_carries_its_change_only_for_a_cursor_that_asks() {
        let patch = "*** Begin Patch\n*** Update File: /w/a.rs\n@@\n-old\n+new\n*** End Patch\n";
        let call = json!({"type": "custom_tool_call", "call_id": "p", "name": "apply_patch", "input": patch});
        let diff = |mut cursor: Cursor| {
            let mut events = Vec::new();
            record_events(&record("response_item", call.clone()), &mut cursor, &mut events);
            events.into_iter().find_map(|e| match e.what {
                What::ToolStart { diff, .. } => Some(diff),
                _ => None,
            })
        };
        assert_eq!(diff(Cursor::default()), Some(None));
        let shown = diff(Cursor::with_edits()).flatten().expect("a change");
        assert_eq!((shown.files[0].added, shown.files[0].removed), (1, 1));
    }
}
