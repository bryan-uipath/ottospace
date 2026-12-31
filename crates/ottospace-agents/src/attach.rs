//! `task_evidence` for a worker's job (`docs/ai/remote-workers/plan.md` §12): its agent attaches a file by name,
//! over the pipes the worker holds to the CLI (`mcp`). Claude Code alone; probed with 2.1.358 under the worker's
//! flags: the one tool added, never asked about, calls side by side. What a call names is the worker's to check.

use ottospace_core::evidence::{Kind, Role};
use serde_json::{Value, json};

use crate::mcp::{self, Served};

/// Named as this Mac's own server and tool are: a transcript draws its row as a proof's (`evidence::TOOL`).
pub(crate) const SERVER: &str = "ottospace_task";
const TOOL: &str = "task_evidence";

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

/// The call that attached it, answered once by `Input::Attached`.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    request: Value,
    id: Value,
}

pub(crate) enum Heard {
    Reply(String),
    Attach(Call, Attach),
}

/// `argv` with this server and its tool, allowed.
pub(crate) fn allow(argv: crate::Argv) -> crate::Argv {
    mcp::allow(argv, SERVER, &[TOOL])
}

/// What control request `request`'s `message` asks. A call that is not the tool's is refused here.
pub(crate) fn heard(request: &Value, message: &Value) -> Heard {
    let asked = match mcp::serve(request, message, SERVER, json!([tool()])) {
        Served::Reply(line) => return Heard::Reply(line),
        Served::Call(asked) => asked,
    };
    let call = Call { request: asked.request, id: asked.id };
    let attach = match asked.name == TOOL {
        true => {
            read(&asked.arguments).ok_or_else(|| "not attached: it takes path, kind, summary, subject and role".into())
        }
        false => Err(format!("refused: only {TOOL}")),
    };
    match attach {
        Ok(attach) => Heard::Attach(call, attach),
        Err(why) => Heard::Reply(told(&call, &Err(why))),
    }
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

fn tool() -> Value {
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

    fn call(name: &str, arguments: Value) -> Heard {
        let params = json!({ "name": name, "arguments": arguments });
        heard(&json!("r1"), &json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": params }))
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
            ("task_new", json!({})),
            (TOOL, json!({})),
            (TOOL, json!({ "path": "a.png", "kind": "secret", "summary": "s" })),
            (TOOL, json!({ "path": "a.png", "kind": "demo", "summary": "s", "text": "t" })),
        ] {
            let Heard::Reply(line) = call(name, arguments.clone()) else { panic!("{name} {arguments}") };
            assert!(line.contains(r#""isError":true"#), "{line}");
        }
    }
}
