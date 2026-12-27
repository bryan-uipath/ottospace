//! The dispatcher on Codex. Ask's router: its app server (JSON-RPC lines, pure here), a new isolated thread an ask, so
//! none hears an earlier one. Held to the two look-ups three times: `isolatedDynamicTools` leaves the
//! model no other tool and reads no instructions, MCP server or hook of the user's (refused unless the
//! answer says it is on: an older Codex ignores it); here every other request is refused; and an item
//! of any other kind ends the ask. Wire checked with codex-cli 0.179.0-alpha.3 (`docs/ai/desktop-tools.md`).
//!
//! A job with tools (`job`) is one thread as a task's agent has it (`codex.rs`): the user's own settings, no
//! sandbox or approval policy of ours, and what they would ask about refused, as nobody is there to answer.

use ottospace_core::runner::RunnerId;
use serde_json::{Value, json};

use crate::lookups::{self, Back, Call};

const INITIALIZE: u64 = 1;
const ACCOUNT: u64 = 2;

/// All an ask's turn may hold: words, thought, and the look-ups answered here.
const ITEMS: [&str; 4] = ["userMessage", "reasoning", "agentMessage", "dynamicToolCall"];

/// Why an older Codex, or one that changed, is not run.
pub const NOT_HELD: &str = "this Codex cannot be held to the two look-ups: update it";
const SIGNED_OUT: &str = "Codex is not signed in: run `codex login`";

/// What its threads are.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// Isolated: the two look-ups (`looks`), or no tool at all.
    Held { looks: bool },
    /// The user's own settings, in `folder`, told `system`; `kept` on disk, to go on with.
    Job { folder: String, system: String, kept: bool },
}

/// What a line asks of the host.
#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// To send back.
    Send(String),
    Look(Call),
    /// The ask's end.
    Answered(Result<String, String>),
}

/// One app server's asks, one at a time.
#[derive(Debug)]
pub struct Threads {
    kind: Kind,
    model: String,
    effort: Option<String>,
    /// The last request's id.
    id: u64,
    /// The `thread/start` not answered yet.
    opening: Option<u64>,
    /// A thread opened ahead, for the next ask.
    ready: Option<String>,
    /// An ask that came before its thread.
    waiting: Option<String>,
    /// The ask's thread and its `turn/start`.
    turn: Option<(String, u64)>,
    /// Its newest message.
    said: String,
    /// It wrote a line: it is there.
    heard: bool,
    /// A tool was called.
    ran: bool,
    /// A kept job's thread.
    session: Option<String>,
}

/// `codex app-server`, its asks, and the lines it is sent at once: a thread is ready when the words come.
/// `looks`: the two look-ups (Ask's), else no tool at all (a say's).
pub fn asked(model: &str, effort: Option<&str>, looks: bool) -> (crate::Argv, Threads, Vec<String>) {
    opened(Kind::Held { looks }, model, effort)
}

/// `asked`, for one job with tools in `folder`, told `system`: under the user's Codex settings. `kept`: a
/// session on disk; else none is written.
pub fn job(
    model: &str,
    effort: Option<&str>,
    folder: &str,
    system: &str,
    kept: bool,
) -> (crate::Argv, Threads, Vec<String>) {
    opened(Kind::Job { folder: folder.into(), system: system.into(), kept }, model, effort)
}

fn opened(kind: Kind, model: &str, effort: Option<&str>) -> (crate::Argv, Threads, Vec<String>) {
    let mut threads = Threads {
        kind,
        model: model.into(),
        effort: effort.map(String::from),
        id: ACCOUNT,
        opening: None,
        ready: None,
        waiting: None,
        turn: None,
        said: String::new(),
        heard: false,
        ran: false,
        session: None,
    };
    let mut hello = crate::codex::client_info();
    hello["capabilities"] = json!({ "experimentalApi": true });
    let opening = vec![
        request(INITIALIZE, "initialize", hello),
        json!({ "method": "initialized" }).to_string(),
        request(ACCOUNT, "account/read", json!({})),
        threads.open(),
    ];
    (crate::codex::argv(), threads, opening)
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({ "id": id, "method": method, "params": params }).to_string()
}

impl Threads {
    fn next(&mut self) -> u64 {
        self.id += 1;
        self.id
    }

    /// Opens the next ask's thread, before its words come. A job has the one.
    pub fn ahead(&mut self) -> Option<String> {
        matches!(self.kind, Kind::Held { .. }).then(|| self.open())
    }

    fn open(&mut self) -> String {
        let id = self.next();
        self.opening = Some(id);
        let looks = match &self.kind {
            Kind::Held { looks } => *looks,
            Kind::Job { folder, system, kept } => {
                // As `codex.rs` starts a task's: its sandbox and approvals are the user's, never named here.
                let params = json!({ "cwd": folder, "model": self.model, "developerInstructions": system,
                                     "ephemeral": !kept });
                return request(id, "thread/start", params);
            }
        };
        let tools = lookups::tools().map(|tool| {
            json!({ "type": "function", "name": tool["name"], "description": tool["description"],
                    "inputSchema": tool["inputSchema"] })
        });
        let tools = if looks { tools.to_vec() } else { Vec::new() };
        let params = json!({
            "model": self.model,
            "baseInstructions": crate::say::asked_system(looks),
            "developerInstructions": "",
            "ephemeral": true,
            "isolatedDynamicTools": true,
            "dynamicTools": tools,
            // No environment: nothing for a shell or a file tool to run in, were there one.
            "environments": [],
            "sandbox": "read-only",
            "approvalPolicy": "never",
        });
        request(id, "thread/start", params)
    }

    /// An ask's `input`: its line, or `None` until its thread is open (`heard` sends it then).
    pub fn ask(&mut self, input: &str) -> Option<String> {
        (self.turn, self.waiting) = (None, Some(input.to_string()));
        self.said.clear();
        self.start()
    }

    fn start(&mut self) -> Option<String> {
        // Neither is taken until both are there.
        let thread = self.ready.take_if(|_| self.waiting.is_some())?;
        let input = self.waiting.take()?;
        let id = self.next();
        let mut params = json!({ "threadId": thread, "input": [{ "type": "text", "text": input }] });
        if let Some(effort) = &self.effort {
            params["effort"] = effort.as_str().into();
        }
        self.turn = Some((thread, id));
        Some(request(id, "turn/start", params))
    }

    /// What a line it wrote asks for.
    pub fn heard(&mut self, line: &str) -> Step {
        let Ok(record) = serde_json::from_str::<Value>(line) else { return Step::Nothing };
        self.heard = true;
        let params = &record["params"];
        let ours = |params: &Value| self.turn.as_ref().is_some_and(|(thread, _)| params["threadId"] == thread.as_str());
        let Some(method) = record["method"].as_str() else { return self.answered(&record) };
        let held = matches!(self.kind, Kind::Held { .. });
        if !record["id"].is_null() {
            if held && method == "item/tool/call" && ours(params) {
                // A name of another namespace is another's tool.
                let named = if params["namespace"].is_null() { &params["tool"] } else { &Value::Null };
                let want = lookups::wanted(named, &params["arguments"]);
                // What it wrote before it looked is no answer.
                self.said.clear();
                return Step::Look(Call { want, back: Back::Rpc { id: record["id"].clone() } });
            }
            let error = json!({ "code": -32601, "message": "refused: nobody is there to allow it" });
            return Step::Send(json!({ "id": record["id"], "error": error }).to_string());
        }
        if !ours(params) {
            return Step::Nothing;
        }
        match method {
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let kind = item["type"].as_str().unwrap_or_default();
                if held && !ITEMS.contains(&kind) {
                    return Step::Answered(Err(NOT_HELD.into()));
                }
                if !held && crate::codex::describe(item).is_some() {
                    self.ran = true;
                    self.said.clear();
                }
                // Its answer may come as commentary, an empty final message after it (gpt-6-luna).
                let text = item["text"].as_str().filter(|text| !text.trim().is_empty());
                if let ("agentMessage", "item/completed", Some(text)) = (kind, method, text) {
                    self.said = text.to_string();
                }
                Step::Nothing
            }
            "turn/completed" => {
                self.turn = None;
                let turn = &params["turn"];
                Step::Answered(match turn["status"] == "completed" {
                    true if self.said.is_empty() => Err("Codex gave no answer".into()),
                    true => Ok(std::mem::take(&mut self.said)),
                    false => Err(failed(&turn["error"])),
                })
            }
            _ => Step::Nothing,
        }
    }

    /// An answer to a request of ours.
    fn answered(&mut self, record: &Value) -> Step {
        let (id, result) = (record["id"].as_u64(), &record["result"]);
        let error = !record["error"].is_null();
        if id == Some(ACCOUNT) {
            let out = result["account"].is_null() && result["requiresOpenaiAuth"] == true;
            return if out { Step::Answered(Err(SIGNED_OUT.into())) } else { Step::Nothing };
        }
        if id.is_some() && id == self.opening {
            self.opening = None;
            let none = |list: &Value| list.as_array().is_some_and(Vec::is_empty);
            let held = result["isolatedDynamicTools"] == true && none(&result["thread"]["environments"]);
            let (held, why) = match self.kind {
                Kind::Held { .. } => (held, NOT_HELD),
                Kind::Job { .. } => (true, "Codex opened no thread"),
            };
            let Some(thread) = result["thread"]["id"].as_str().filter(|_| held) else {
                return Step::Answered(Err(why.into()));
            };
            if let Kind::Job { kept: true, .. } = self.kind {
                self.session = Some(thread.to_string());
            }
            self.ready = Some(thread.to_string());
            return self.start().map_or(Step::Nothing, Step::Send);
        }
        let turn = self.turn.as_ref().map(|(_, id)| *id);
        match error && (id == Some(INITIALIZE) || id.is_some() && id == turn) {
            true => Step::Answered(Err("Codex refused the request".into())),
            false => Step::Nothing,
        }
    }

    /// A kept job's session, and whether it called a tool.
    pub fn session(&self) -> Option<(&str, bool)> {
        self.session.as_deref().map(|session| (session, self.ran))
    }

    /// Codex's own delete of a kept job's thread: its file, and its rows. `deleted` reads the answer.
    pub fn delete(&mut self) -> Option<String> {
        let thread = self.session.take()?;
        let id = self.next();
        Some(request(id, "thread/delete", json!({ "threadId": thread })))
    }

    pub fn deleted(&self, line: &str) -> bool {
        serde_json::from_str::<Value>(line).is_ok_and(|record| record["method"].is_null() && record["id"] == self.id)
    }

    /// Why it ended with no answer.
    pub fn ended(&self) -> &'static str {
        if self.heard { "Codex ended" } else { "Codex did not start: is it installed?" }
    }
}

/// Why a turn failed: by its kind, never the error's own words.
fn failed(error: &Value) -> String {
    let info = &error["codexErrorInfo"];
    let limited = RunnerId::Codex.spec().structured.limited;
    if info.as_str().is_some_and(|kind| limited.contains(&kind)) {
        return "Codex's usage limit is reached".into();
    }
    if info == "unauthorized" {
        return SIGNED_OUT.into();
    }
    let status = info.as_object().into_iter().flat_map(|kinds| kinds.values());
    match status.filter_map(|kind| kind["httpStatusCode"].as_u64()).next() {
        Some(401) => SIGNED_OUT.into(),
        Some(status) => format!("Codex's request failed (HTTP {status})"),
        None => "Codex's turn failed".into(),
    }
}

#[cfg(test)]
mod tests {
    use ottospace_core::dispatch::Want;

    use super::*;

    fn threads() -> Threads {
        asked("gpt-6-luna", Some("low"), true).1
    }

    fn opened(id: u64, thread: &str) -> String {
        let thread = json!({ "id": thread, "environments": [] });
        json!({ "id": id, "result": { "isolatedDynamicTools": true, "thread": thread } }).to_string()
    }

    fn said(method: &str, thread: &str, more: Value) -> String {
        let mut params = more;
        params["threadId"] = thread.into();
        json!({ "method": method, "params": params }).to_string()
    }

    /// One with its first ask under way in thread `t1`.
    fn asking() -> Threads {
        let mut threads = threads();
        assert_eq!(threads.heard(&opened(3, "t1")), Step::Nothing);
        assert!(threads.ask("the words").unwrap().contains(r#""method":"turn/start""#));
        threads
    }

    #[test]
    fn asks_thread_is_isolated_with_its_two_look_ups_alone() {
        let (argv, _, opening) = asked("gpt-6-luna", Some("low"), true);
        assert_eq!((argv.program, argv.args), ("codex", vec!["app-server".to_string()]));
        let start: Value = serde_json::from_str(opening.last().unwrap()).unwrap();
        let params = &start["params"];
        assert_eq!((&start["method"], &params["isolatedDynamicTools"]), (&json!("thread/start"), &json!(true)));
        assert_eq!((&params["environments"], &params["ephemeral"]), (&json!([]), &json!(true)));
        assert_eq!((&params["sandbox"], &params["approvalPolicy"]), (&json!("read-only"), &json!("never")));
        let tools: Vec<&str> =
            params["dynamicTools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(tools, ["tasks", "brief"]);
        // A say with no tools: as isolated, nothing offered, no look-up told of.
        let bare: Value = serde_json::from_str(asked("gpt-6-luna", None, false).2.last().unwrap()).unwrap();
        assert_eq!(
            (&bare["params"]["dynamicTools"], &bare["params"]["isolatedDynamicTools"]),
            (&json!([]), &json!(true))
        );
        assert!(!bare["params"]["baseInstructions"].as_str().unwrap().contains(lookups::TOLD));
    }

    #[test]
    fn each_ask_has_a_thread_of_its_own_and_its_last_message_is_the_answer() {
        let mut threads = threads();
        // The words before the thread: sent as it opens.
        assert_eq!(threads.ask("the words"), None);
        let Step::Send(turn) = threads.heard(&opened(3, "t1")) else { panic!() };
        let turn: Value = serde_json::from_str(&turn).unwrap();
        assert_eq!(
            turn["params"],
            json!({ "threadId": "t1", "input": [{ "type": "text", "text": "the words" }], "effort": "low" })
        );
        for text in ["thinking aloud", r#"{"do":"none"}"#, ""] {
            let item = json!({ "item": { "type": "agentMessage", "text": text } });
            assert_eq!(threads.heard(&said("item/completed", "t1", item)), Step::Nothing);
        }
        let done = json!({ "turn": { "status": "completed" } });
        // Another thread's end is not this ask's.
        assert_eq!(threads.heard(&said("turn/completed", "t0", done.clone())), Step::Nothing);
        assert_eq!(
            threads.heard(&said("turn/completed", "t1", done.clone())),
            Step::Answered(Ok(r#"{"do":"none"}"#.into()))
        );
        // The next has its own, opened ahead; the last's answer is not its.
        let open: Value = serde_json::from_str(&threads.ahead().unwrap()).unwrap();
        threads.heard(&opened(open["id"].as_u64().unwrap(), "t2"));
        assert!(threads.ask("more").unwrap().contains(r#""threadId":"t2""#));
        assert_eq!(
            threads.heard(&said("turn/completed", "t2", done)),
            Step::Answered(Err("Codex gave no answer".into()))
        );
    }

    /// Words before a look-up, then an empty final message: no answer, not the words.
    #[test]
    fn what_it_wrote_before_a_look_up_is_not_its_answer() {
        let mut threads = asking();
        threads.heard(&said("item/completed", "t1", json!({ "item": { "type": "agentMessage", "text": "a guess" } })));
        let call = json!({ "id": 9, "method": "item/tool/call",
                           "params": { "tool": "tasks", "arguments": {}, "threadId": "t1" } });
        assert!(matches!(threads.heard(&call.to_string()), Step::Look(_)));
        let done = said("turn/completed", "t1", json!({ "turn": { "status": "completed" } }));
        assert_eq!(threads.heard(&done), Step::Answered(Err("Codex gave no answer".into())));
    }

    #[test]
    fn a_look_up_is_the_cores_and_every_other_request_is_refused() {
        let mut threads = asking();
        let call = |tool: &str, arguments: Value, thread: &str, namespace: Value| {
            json!({ "id": 9, "method": "item/tool/call",
                    "params": { "tool": tool, "arguments": arguments, "threadId": thread, "namespace": namespace } })
            .to_string()
        };
        let Step::Look(look) = threads.heard(&call("brief", json!({ "id": 47 }), "t1", Value::Null)) else { panic!() };
        assert_eq!(look.want, Some(Want::Brief { task: 47 }));
        let told: Value = serde_json::from_str(&lookups::told(&look, &Ok("its brief".into()))).unwrap();
        let content = json!([{ "type": "inputText", "text": "its brief" }]);
        assert_eq!(told, json!({ "id": 9, "result": { "contentItems": content, "success": true } }));
        for (tool, arguments, namespace) in [
            ("exec_command", json!({ "cmd": "ls" }), Value::Null),
            ("task_new", json!({}), Value::Null),
            ("tasks", json!({ "path": "/etc" }), Value::Null),
            ("tasks", json!({}), json!("mcp__other")),
        ] {
            let step = threads.heard(&call(tool, arguments, "t1", namespace));
            assert!(matches!(step, Step::Look(Call { want: None, .. })), "{tool}");
        }
        let refused = |step: Step| matches!(step, Step::Send(line) if line.contains("-32601"));
        assert!(refused(threads.heard(&call("tasks", json!({}), "t0", Value::Null))), "another thread's");
        for method in
            ["item/commandExecution/requestApproval", "item/fileChange/requestApproval", "execCommandApproval"]
        {
            let asks = json!({ "id": 9, "method": method, "params": { "threadId": "t1" } }).to_string();
            assert!(refused(threads.heard(&asks)), "{method}");
        }
    }

    #[test]
    fn a_codex_that_is_not_held_or_ran_something_is_refused() {
        // An older one ignores the field; one with an environment has somewhere to run a shell.
        for result in [
            json!({ "thread": { "id": "t1", "environments": [] } }),
            json!({ "isolatedDynamicTools": true, "thread": { "id": "t1", "environments": [{}] } }),
            json!({ "isolatedDynamicTools": true, "thread": { "id": "t1" } }),
        ] {
            let line = json!({ "id": 3, "result": result }).to_string();
            assert_eq!(threads().heard(&line), Step::Answered(Err(NOT_HELD.into())), "{line}");
        }
        let error = json!({ "id": 3, "error": { "code": -32600 } }).to_string();
        assert_eq!(threads().heard(&error), Step::Answered(Err(NOT_HELD.into())));
        for kind in ["commandExecution", "fileChange", "mcpToolCall", "webSearch", "a new kind"] {
            let item = json!({ "item": { "type": kind } });
            let step = asking().heard(&said("item/started", "t1", item));
            assert_eq!(step, Step::Answered(Err(NOT_HELD.into())), "{kind}");
        }
    }

    /// A job names no sandbox or approval policy (the user's own hold), and every ask of it is refused.
    #[test]
    fn a_job_runs_under_the_users_settings_with_every_approval_refused() {
        let job = |kept| job("gpt-6-luna", Some("low"), "/h/dispatcher/x", "be brief", kept);
        let (_, mut threads, opening) = job(true);
        let start: Value = serde_json::from_str(opening.last().unwrap()).unwrap();
        assert_eq!(
            start["params"],
            json!({ "cwd": "/h/dispatcher/x", "model": "gpt-6-luna", "developerInstructions": "be brief", "ephemeral": false })
        );
        assert_eq!(threads.ask("the words"), None);
        let opened = json!({ "id": 3, "result": { "thread": { "id": "t1", "environments": [{}] } } }).to_string();
        assert!(matches!(threads.heard(&opened), Step::Send(line) if line.contains(r#""effort":"low""#)));
        assert_eq!(threads.session(), Some(("t1", false)));
        for method in crate::codex::SERVER_REQUESTS.iter().chain(&["item/tool/call"]) {
            let asks =
                json!({ "id": 9, "method": method, "params": { "threadId": "t1", "tool": "tasks" } }).to_string();
            assert!(matches!(threads.heard(&asks), Step::Send(line) if line.contains("-32601")), "{method}");
        }
        for item in [json!({ "type": "agentMessage", "text": "looking" }), json!({ "type": "commandExecution" })] {
            assert_eq!(threads.heard(&said("item/completed", "t1", json!({ "item": item }))), Step::Nothing);
        }
        assert_eq!(threads.session(), Some(("t1", true)));
        let answer = json!({ "item": { "type": "agentMessage", "text": "done" } });
        threads.heard(&said("item/completed", "t1", answer));
        let done = said("turn/completed", "t1", json!({ "turn": { "status": "completed" } }));
        assert_eq!(threads.heard(&done), Step::Answered(Ok("done".into())));
        assert_eq!(threads.ahead(), None);
        let delete: Value = serde_json::from_str(&threads.delete().unwrap()).unwrap();
        assert_eq!((&delete["method"], &delete["params"]), (&json!("thread/delete"), &json!({ "threadId": "t1" })));
        assert!(threads.deleted(&json!({ "id": delete["id"], "result": {} }).to_string()) && !threads.deleted("{}"));
        // One not kept writes no session, so has none.
        let (_, mut gone, opening) = job(false);
        assert!(opening.last().unwrap().contains(r#""ephemeral":true"#));
        gone.heard(&opened_job());
        assert!(gone.session().is_none() && gone.delete().is_none());
    }

    fn opened_job() -> String {
        json!({ "id": 3, "result": { "thread": { "id": "t1" } } }).to_string()
    }

    #[test]
    fn a_failure_says_which_and_never_the_errors_words() {
        let out = json!({ "id": 2, "result": { "account": null, "requiresOpenaiAuth": true } }).to_string();
        assert_eq!(threads().heard(&out), Step::Answered(Err(SIGNED_OUT.into())));
        // A provider that needs no sign-in, or one signed in.
        for result in [json!({ "account": null, "requiresOpenaiAuth": false }), json!({ "account": { "type": "x" } })] {
            assert_eq!(threads().heard(&json!({ "id": 2, "result": result }).to_string()), Step::Nothing);
        }
        for (info, why) in [
            (json!("usageLimitExceeded"), "Codex's usage limit is reached"),
            (json!("unauthorized"), SIGNED_OUT),
            (json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }), SIGNED_OUT),
            (json!({ "httpConnectionFailed": { "httpStatusCode": 503 } }), "Codex's request failed (HTTP 503)"),
            (json!("other"), "Codex's turn failed"),
        ] {
            let error = json!({ "message": "secret words", "codexErrorInfo": info });
            let turn = json!({ "turn": { "status": "failed", "error": error } });
            assert_eq!(asking().heard(&said("turn/completed", "t1", turn)), Step::Answered(Err(why.into())));
        }
        let mut threads = threads();
        assert_eq!(threads.ended(), "Codex did not start: is it installed?");
        assert_eq!(threads.heard("command not found"), Step::Nothing);
        assert_eq!(threads.ended(), "Codex did not start: is it installed?");
        threads.heard("{}");
        assert_eq!(threads.ended(), "Codex ended");
    }
}
