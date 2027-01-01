//! A tool server of ours in a Claude Code session: MCP over the pipes the app already holds to the CLI
//! (`mcp_message` control lines, an `sdk` server of its `--mcp-config`). No process, socket or file of its own.
//! `lookups`, `attach` and `apps` are its users.

use serde_json::{Value, json};

/// What one message asks of the server.
pub(crate) enum Served {
    /// Answered here: the line to send back.
    Reply(String),
    /// A tool call, to be answered with `told`.
    Call(Asked),
}

/// A tool call, and the control request and JSON-RPC ids its answer names.
pub(crate) struct Asked {
    pub(crate) name: Value,
    pub(crate) arguments: Value,
    pub(crate) request: Value,
    pub(crate) id: Value,
}

/// How a call's answer goes back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Back {
    /// In the control line that asked (Claude Code).
    Control { request: Value, id: Value },
    /// As its JSON-RPC request's result (Codex).
    Rpc { id: Value },
}

/// `argv` with a server of ours named `server`, and its `tools` allowed.
pub(crate) fn allow(argv: crate::Argv, server: &str, tools: &[&str]) -> crate::Argv {
    allow_all(argv, &[(server, tools)])
}

/// `allow` for several, in one config: none, `argv` as it is.
pub(crate) fn allow_all(mut argv: crate::Argv, servers: &[(&str, &[&str])]) -> crate::Argv {
    if servers.is_empty() {
        return argv;
    }
    let named = servers.iter().map(|(name, _)| (name.to_string(), json!({ "type": "sdk", "name": name })));
    let config = json!({ "mcpServers": named.collect::<serde_json::Map<_, _>>() }).to_string();
    let allowed = servers.iter().flat_map(|(server, tools)| tools.iter().map(move |t| format!("mcp__{server}__{t}")));
    let allowed: Vec<String> = allowed.collect();
    argv.args.extend(["--mcp-config".into(), config, "--allowedTools".into(), allowed.join(",")]);
    argv
}

/// Answers control request `request`'s `message` to `server`, whose tools `tools` are.
pub(crate) fn serve(request: &Value, message: &Value, server: &str, tools: Value) -> Served {
    let id = &message["id"];
    let reply = |result: Value| Served::Reply(answer(request, id, "result", result));
    match message["method"].as_str().unwrap_or_default() {
        "initialize" => reply(json!({
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": server, "version": "1" },
        })),
        "tools/list" => reply(json!({ "tools": tools })),
        "ping" => reply(json!({})),
        method if method.starts_with("notifications/") => reply(json!({})),
        "tools/call" => {
            let params = &message["params"];
            Served::Call(Asked {
                name: params["name"].clone(),
                arguments: params["arguments"].clone(),
                request: request.clone(),
                id: id.clone(),
            })
        }
        _ => {
            let error = json!({ "code": -32601, "message": "no such method" });
            Served::Reply(answer(request, id, "error", error))
        }
    }
}

/// The line that gives a call its answer, or why it failed.
pub(crate) fn told(back: &Back, said: &Result<String, String>) -> String {
    let (Ok(text) | Err(text)) = said;
    match back {
        Back::Control { request, id } => {
            told_in(request, id, vec![json!({ "type": "text", "text": text })], said.is_err())
        }
        Back::Rpc { id } => {
            let content = json!([{ "type": "inputText", "text": text }]);
            json!({ "id": id, "result": { "contentItems": content, "success": said.is_ok() } }).to_string()
        }
    }
}

/// `told`, in content blocks, to Claude Code.
pub(crate) fn told_in(request: &Value, id: &Value, content: Vec<Value>, failed: bool) -> String {
    answer(request, id, "result", json!({ "content": content, "isError": failed }))
}

/// A JSON-RPC answer (`part`: `result` or `error`) in the control line that carries it. A notification
/// has no id: the CLI takes any.
fn answer(request: &Value, id: &Value, part: &str, value: Value) -> String {
    let id = if id.is_null() { json!(0) } else { id.clone() };
    let response = json!({ "mcp_response": { "jsonrpc": "2.0", "id": id, part: value } });
    let response = json!({ "subtype": "success", "request_id": request, "response": response });
    json!({ "type": "control_response", "response": response }).to_string()
}
