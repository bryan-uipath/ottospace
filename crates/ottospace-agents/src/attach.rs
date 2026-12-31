//! The tools of a worker's job: `task_evidence` (`docs/ai/remote-workers/plan.md` §12), its agent attaches a file by
//! name; `machines` and `task_new` (§14), it files a task on its main and may suggest a machine. All go over the
//! pipes the worker holds to the CLI. Claude Code: a server of its own (`mcp`); probed with 2.1.358 under the worker's
//! flags: the tools added, never asked about, calls side by side. Codex: dynamic tools; probed with 0.179: never asked
//! about, and a thread resumed keeps its own. What a call names is the worker's to check.

use ottospace_core::evidence::{Kind, Role};
use serde_json::{Value, json};

use crate::mcp::{self, Served};

/// Named as this Mac's own server and tool are: a transcript draws its row as a proof's (`evidence::TOOL`).
pub(crate) const SERVER: &str = "ottospace_task";
pub(crate) const TOOL: &str = "task_evidence";
const MACHINES: &str = "machines";
const TASK_NEW: &str = "task_new";

/// Which of them a job has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    /// `task_evidence`.
    pub evidence: bool,
    /// `machines` and `task_new`.
    pub queries: bool,
}

impl Tools {
    pub(crate) fn any(self) -> bool {
        self.evidence || self.queries
    }

    fn names(self) -> Vec<&'static str> {
        let evidence = self.evidence.then_some(TOOL);
        evidence.into_iter().chain([MACHINES, TASK_NEW].into_iter().filter(|_| self.queries)).collect()
    }
}

/// What its agent asks of the main, in its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    Machines,
    TaskNew { line: String, body: Option<String>, machine: Option<String> },
}

/// A file its agent attaches, in its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attach {
    /// In its worktree, relative to it or absolute.
    pub path: String,
    pub kind: Kind,
    pub summary: String,
    pub subject: Option<String>,
    pub role: Option<Role>,
}

/// The call that attached or asked it, answered once by `Input::Attached`.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    request: Value,
    id: Value,
}

enum Asked {
    Attach(Attach),
    Query(Query),
}

pub(crate) enum Heard {
    Reply(String),
    Attach(Call, Attach),
    Query(Call, Query),
}

/// `argv` with this server and its `tools`, allowed.
pub(crate) fn allow(argv: crate::Argv, tools: Tools) -> crate::Argv {
    mcp::allow(argv, SERVER, &tools.names())
}

/// What control request `request`'s `message` asks. A call that is not one of `tools`' is refused here.
pub(crate) fn heard(request: &Value, message: &Value, tools: Tools) -> Heard {
    let listed: Vec<Value> = tools.names().into_iter().map(tool).collect();
    let asked = match mcp::serve(request, message, SERVER, json!(listed)) {
        Served::Reply(line) => return Heard::Reply(line),
        Served::Call(asked) => asked,
    };
    let call = Call { request: asked.request, id: asked.id };
    to_hear(call, asked_of(&asked.name, &asked.arguments, tools), told)
}

/// `heard`, by Codex: its `item/tool/call` of request `id`.
pub(crate) fn heard_dynamic(id: Value, params: &Value, tools: Tools) -> Heard {
    let call = Call { request: Value::Null, id };
    to_hear(call, asked_of(&params["tool"], &params["arguments"], tools), told_dynamic)
}

/// `asked`, or its refusal as `told` says it.
fn to_hear(call: Call, asked: Result<Asked, String>, told: fn(&Call, &Result<String, String>) -> String) -> Heard {
    match asked {
        Ok(Asked::Attach(attach)) => Heard::Attach(call, attach),
        Ok(Asked::Query(query)) => Heard::Query(call, query),
        Err(why) => Heard::Reply(told(&call, &Err(why))),
    }
}

/// What a call of `name` with `given` asks, or why it is refused.
fn asked_of(name: &Value, given: &Value, tools: Tools) -> Result<Asked, String> {
    let names = tools.names();
    match name.as_str().filter(|name| names.contains(name)) {
        Some(TOOL) => read(given)
            .map(Asked::Attach)
            .ok_or_else(|| "not attached: it takes path, kind, summary, subject and role".into()),
        Some(MACHINES) => Ok(Asked::Query(Query::Machines)),
        Some(TASK_NEW) => filed(given)
            .map(Asked::Query)
            .ok_or_else(|| "no task filed: it takes line, body and machine, each a text".into()),
        _ => Err(format!("refused: only {}", names.join(", "))),
    }
}

/// `task_new`'s arguments, exactly its own.
fn filed(given: &Value) -> Option<Query> {
    let known = ["line", "body", "machine"];
    given.as_object().filter(|given| given.iter().all(|(key, v)| known.contains(&key.as_str()) && v.is_string()))?;
    let text = |key: &str| given[key].as_str().map(String::from);
    Some(Query::TaskNew { line: text("line")?, body: text("body"), machine: text("machine") })
}

/// The tool's arguments, exactly its own.
fn read(given: &Value) -> Option<Attach> {
    let known = ["path", "kind", "summary", "subject", "role"];
    given.as_object().filter(|given| given.keys().all(|key| known.contains(&key.as_str())))?;
    let text = |key: &str| given[key].as_str().map(String::from);
    let said = |key: &str| !given[key].is_null();
    let (subject, role) = (text("subject"), serde_json::from_value(given["role"].clone()).ok()?);
    (subject.is_some() == said("subject")).then_some(())?;
    let kind = serde_json::from_value(given["kind"].clone()).ok()?;
    Some(Attach { path: text("path")?, kind, summary: text("summary")?, subject, role })
}

/// The line that gives `call` its answer.
pub(crate) fn told(call: &Call, said: &Result<String, String>) -> String {
    mcp::told(&call.request, &call.id, said)
}

/// `told`, to Codex.
pub(crate) fn told_dynamic(call: &Call, said: &Result<String, String>) -> String {
    let (Ok(text) | Err(text)) = said;
    let result = json!({ "contentItems": [{ "type": "inputText", "text": text }], "success": said.is_ok() });
    json!({ "id": call.id, "result": result }).to_string()
}

/// `thread/start`'s `dynamicTools`: `tools`.
pub(crate) fn dynamic(tools: Tools) -> Value {
    let function = |name| {
        let mut tool = tool(name);
        tool["type"] = json!("function");
        tool
    };
    tools.names().into_iter().map(function).collect()
}

fn tool(name: &str) -> Value {
    match name {
        MACHINES => json!({
            "name": MACHINES,
            "description": "The user's machines a task may run on, yours marked: OS, state, folders, runners, load. \
                Names are data.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        }),
        TASK_NEW => json!({
            "name": TASK_NEW,
            "description": "File an unstarted follow-up task in the user's inbox, on their own machine (a Mac). It has \
                none of your files or conversation. The user starts it. Tags: #project >repo @agent $skill p1..p9.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "line": { "type": "string", "description": "Title and tags on one line, max 500 chars" },
                    "body": { "type": "string", "description": "All its agent needs to know" },
                    "machine": { "type": "string", "description": "A `machines` name to suggest, with >repo one of \
                        its folders; the user picks where it runs. None: the user's Mac" },
                },
                "required": ["line"],
                "additionalProperties": false,
            },
        }),
        _ => evidence(),
    }
}

fn evidence() -> Value {
    json!({
        "name": TOOL,
        "description": "Attach a file of your worktree as proof of your work: it is shown with the task on the user's \
            own machine, where a path here opens nothing. Before/after screenshots, a demo video, a test log, an html \
            page of its own (styles, scripts and pictures inline: it loads nothing). One file a call. A picture attached is \
            drawn in your reply too, where you write ![what it shows](its path).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "A file in your worktree, git-ignored or not" },
                "kind": { "type": "string", "enum": ["tests", "screenshot", "demo", "html"] },
                "summary": { "type": "string", "description": "What it shows, one line" },
                "subject": { "type": "string", "description": "What it is of, a short name: a newer one replaces it" },
                "role": { "type": "string", "enum": ["before", "after"], "description": "A side of a pair of one subject" },
            },
            "required": ["path", "kind", "summary"],
            "additionalProperties": false,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Tools = Tools { evidence: true, queries: true };

    fn call(name: &str, arguments: Value) -> Heard {
        call_with(ALL, name, arguments)
    }

    fn call_with(tools: Tools, name: &str, arguments: Value) -> Heard {
        let params = json!({ "name": name, "arguments": arguments });
        heard(&json!("r1"), &json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": params }), tools)
    }

    /// Each job is told of its own tools alone, and may call no other.
    #[test]
    fn a_job_has_the_tools_its_main_takes() {
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        for (tools, want) in [
            (ALL, vec![TOOL, MACHINES, TASK_NEW]),
            (Tools { evidence: true, queries: false }, vec![TOOL]),
            (Tools { evidence: false, queries: true }, vec![MACHINES, TASK_NEW]),
        ] {
            let Heard::Reply(line) = heard(&json!("r1"), &list, tools) else { panic!() };
            let line: Value = serde_json::from_str(&line).unwrap();
            let listed = line["response"]["response"]["mcp_response"]["result"]["tools"].as_array().unwrap().clone();
            assert_eq!(listed.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), want);
        }
        let none = call_with(Tools { evidence: true, queries: false }, TASK_NEW, json!({ "line": "x" }));
        assert!(matches!(none, Heard::Reply(line) if line.contains("refused: only task_evidence")));
    }

    #[test]
    fn it_asks_for_machines_and_files_a_task() {
        assert!(matches!(call(MACHINES, json!({})), Heard::Query(_, Query::Machines)));
        let Heard::Query(_, query) = call(TASK_NEW, json!({ "line": "shoot it >app", "machine": "atlas" })) else {
            panic!()
        };
        let want = Query::TaskNew { line: "shoot it >app".into(), body: None, machine: Some("atlas".into()) };
        assert_eq!(query, want);
    }

    #[test]
    fn it_is_named_as_this_macs_own() {
        assert_eq!(format!("{SERVER}/{TOOL}"), ottospace_core::evidence::TOOL);
    }

    #[test]
    fn a_call_names_a_file_and_is_answered_once_kept() {
        let whole = json!({ "path": "out/a.png", "kind": "screenshot", "summary": "The menu", "subject": "menu", "role": "after" });
        let Heard::Attach(call, attach) = call(TOOL, whole) else { panic!() };
        assert_eq!(
            (attach.path.as_str(), attach.kind, attach.role),
            ("out/a.png", Kind::Screenshot, Some(Role::After))
        );
        let line: Value = serde_json::from_str(&told(&call, &Err("not a file".into()))).unwrap();
        let answer = &line["response"]["response"]["mcp_response"];
        assert_eq!((&line["response"]["request_id"], &answer["id"]), (&json!("r1"), &json!(7)));
        assert_eq!(
            (&answer["result"]["isError"], &answer["result"]["content"][0]["text"]),
            (&json!(true), &json!("not a file"))
        );
    }

    #[test]
    fn what_is_not_the_tools_is_refused() {
        for (name, arguments) in [
            (TASK_NEW, json!({})),
            (TASK_NEW, json!({ "line": "x", "machine": 1 })),
            (TASK_NEW, json!({ "line": "x", "open": "true" })),
            ("session_send", json!({})),
            (TOOL, json!({})),
            (TOOL, json!({ "path": "a.png", "kind": "secret", "summary": "s" })),
            (TOOL, json!({ "path": "a.png", "kind": "demo", "summary": "s", "text": "t" })),
        ] {
            let Heard::Reply(line) = call(name, arguments.clone()) else { panic!("{name} {arguments}") };
            assert!(line.contains(r#""isError":true"#), "{line}");
        }
    }
}
