//! The dispatcher on Codex. Ask's router: its app server (JSON-RPC lines, pure here), a new isolated thread an ask, so
//! none hears an earlier one. Held to the two look-ups three times: `isolatedDynamicTools` leaves the
//! model no other tool and reads no instructions, MCP server or hook of the user's (refused unless the
//! answer says it is on: an older Codex ignores it); here every other request is refused; and an item
//! of any other kind ends the ask. Wire checked with codex-cli 0.179.0-alpha.3 (`docs/ai/desktop-tools.md`).
//!
//! A job with tools (`job`) is one thread under the user's settings, held to a floor they cannot lower (`floor`,
//! `floored`): at most its own folder written, no network, none of their MCP servers. What their approval
//! policy would ask about is refused, as nobody is there to answer. One Codex cannot confirm is not run.

use ottospace_core::runner::RunnerId;
use serde_json::{Value, json};

use crate::lookups::{self, Call};
use crate::mcp::Back;

const INITIALIZE: u64 = 1;
const ACCOUNT: u64 = 2;

/// All an ask's turn may hold: words, thought, and the look-ups answered here.
const ITEMS: [&str; 4] = ["userMessage", "reasoning", "agentMessage", "dynamicToolCall"];

/// Why an older Codex, or one that changed, is not run.
pub const NOT_HELD: &str = "this Codex cannot be held to the two look-ups: update it";
/// Why a job's thread, not confirmed held to the floor, is not run.
const NOT_FLOORED: &str = "this Codex cannot be held to a dispatcher job's limits: update it";
/// A permission profile of the user's own may deny more than ours, which would take its place.
const OWN_PROFILE: &str =
    "your Codex config has a permission profile of its own: a dispatcher job cannot be held to it";
/// Codex's own profiles, which deny nothing more than ours.
const BUILT_IN: [&str; 3] = [":read-only", ":workspace", ":danger-full-access"];
/// Said in a kept job's instructions, which its session keeps as the user goes on with it.
const ONCE: &str = "All this is for the first message alone: what comes after it is the user's own, answered as usual.";
const SIGNED_OUT: &str = "Codex is not signed in: run `codex login`";

/// What its threads are.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// Isolated: the two look-ups (`looks`), or no tool at all.
    Held { looks: bool },
    /// The user's settings above the floor, in `folder`, told `system`; `kept` on disk, to go on with.
    Job { folder: String, system: String, kept: bool },
}

/// What a request of ours, not answered yet, is for.
#[derive(Clone, Debug, PartialEq)]
enum Await {
    /// A job's `config/read`: what the user set, for its floor.
    Config,
    Thread,
    /// A job's MCP servers, once its thread is open: none may run.
    Servers {
        thread: String,
    },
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
    /// The thread's request not answered yet.
    opening: Option<(u64, Await)>,
    /// Codex's own folder, as it says; a job's sign-in there is not for its commands to read.
    home: Option<String>,
    /// A job's built-in permission profile, once its config is read.
    base: Option<&'static str>,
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
    /// The running turn's own id: an interrupt names it.
    running: Option<String>,
    /// A job's thread.
    session: Option<String>,
    /// The requests of `close` not answered yet.
    closing: Vec<u64>,
    /// One of them was refused.
    refused: bool,
}

/// `codex app-server`, its asks, and the lines it is sent at once: a thread is ready when the words come.
/// `looks`: the two look-ups (Ask's), else no tool at all (a say's).
pub fn asked(model: &str, effort: Option<&str>, looks: bool) -> (crate::Argv, Threads, Vec<String>) {
    opened(Kind::Held { looks }, model, effort)
}

/// `asked`, for one job with tools in `folder` (its real path), told `system`: under the user's Codex settings,
/// above the floor. `kept`: a session on disk; else none is written.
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
        home: None,
        base: None,
        ready: None,
        waiting: None,
        turn: None,
        said: String::new(),
        heard: false,
        ran: false,
        running: None,
        session: None,
        closing: Vec::new(),
        refused: false,
    };
    let mut hello = crate::codex::client_info();
    hello["capabilities"] = json!({ "experimentalApi": true });
    let opening = vec![
        request(INITIALIZE, "initialize", hello),
        json!({ "method": "initialized" }).to_string(),
        request(ACCOUNT, "account/read", json!({})),
        threads.begin(),
    ];
    (crate::codex::argv(), threads, opening)
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({ "id": id, "method": method, "params": params }).to_string()
}

/// `thread/start` for an ask: the look-ups or nothing.
fn isolated(model: &str, looks: bool) -> Value {
    let tools = lookups::tools().map(|tool| {
        json!({ "type": "function", "name": tool["name"], "description": tool["description"],
                "inputSchema": tool["inputSchema"] })
    });
    let tools = if looks { tools.to_vec() } else { Vec::new() };
    json!({
        "model": model,
        "baseInstructions": crate::say::asked_system(looks),
        "developerInstructions": "",
        "ephemeral": true,
        "isolatedDynamicTools": true,
        "dynamicTools": tools,
        // No environment: nothing for a shell or a file tool to run in, were there one.
        "environments": [],
        "sandbox": "read-only",
        "approvalPolicy": "never",
    })
}

/// `thread/start` for a job of `config` (`config/read`'s): a permission profile of ours in place of the user's,
/// never looser than Codex's own default, and its built-in base. Measured with codex-cli 0.179.0-alpha.3:
/// - a read denied (`home`'s sign-in) keeps what a rule of theirs allows in the sandbox too, else run outside it;
/// - `mcp_servers = {}` turns none off: each is, by name.
fn floor(config: &Value, home: &str, folder: &str) -> Result<(Value, &'static str), &'static str> {
    let (sandbox, own) = (config["sandbox_mode"].as_str(), config["default_permissions"].as_str());
    let base = match (own, sandbox) {
        (Some(own), _) if !BUILT_IN.contains(&own) => return Err(OWN_PROFILE),
        (Some(":read-only"), _) | (_, Some("read-only")) | (None, None) => ":read-only",
        (Some(_), None) | (_, Some("workspace-write" | "danger-full-access")) => ":workspace",
        _ => return Err(NOT_FLOORED),
    };
    let servers = config["mcp_servers"].as_object().into_iter().flat_map(|servers| servers.keys());
    let off: serde_json::Map<String, Value> = servers.map(|name| (name.clone(), json!({ "enabled": false }))).collect();
    let name = profile(folder);
    let denied = format!("{}/auth.json", home.trim_end_matches('/'));
    let ours = json!({
        "extends": base,
        "filesystem": { ":tmpdir": "read", ":slash_tmp": "read", denied: "deny" },
        "network": { "enabled": false },
    });
    let config = json!({
        "default_permissions": name,
        "permissions": { name.clone(): ours },
        "mcp_servers": off,
        // Their other ways out: a search, an account's apps, a plugin's servers.
        "web_search": "disabled",
        "features": { "apps": false, "plugins": false },
    });
    // A reviewer that is a model could allow what the policy asks about.
    Ok((json!({ "cwd": folder, "approvalsReviewer": "user", "config": config }), base))
}

/// The job's own name for its profile: one of the user's of that name would add to it.
fn profile(folder: &str) -> String {
    format!("ottospace-job-{}", folder.rsplit('/').next().unwrap_or_default())
}

/// The thread as Codex says it opened it is no looser than `floor` asked.
fn floored(result: &Value, base: &str, folder: &str) -> bool {
    let sandbox = &result["sandbox"];
    let writes = match sandbox["type"].as_str() {
        Some("readOnly") => true,
        Some("workspaceWrite") => {
            let no_more = sandbox["writableRoots"].as_array().is_some_and(Vec::is_empty);
            let temp = sandbox["excludeTmpdirEnvVar"] == true && sandbox["excludeSlashTmp"] == true;
            base == ":workspace" && no_more && temp && result["runtimeWorkspaceRoots"] == json!([folder])
        }
        _ => false,
    };
    writes
        && sandbox["networkAccess"] == false
        && result["activePermissionProfile"]["id"] == profile(folder)
        && result["approvalsReviewer"] == "user"
        && result["cwd"] == folder
}

/// None of the user's MCP servers runs (`mcpServerStatus/list`).
fn no_servers(result: &Value) -> bool {
    let off = |server: &Value| {
        server["runtimeStatus"] == "disabled" && server["tools"].as_object().is_some_and(serde_json::Map::is_empty)
    };
    result["data"].as_array().is_some_and(|servers| servers.iter().all(off)) && result["nextCursor"].is_null()
}

impl Threads {
    fn next(&mut self) -> u64 {
        self.id += 1;
        self.id
    }

    /// Opens the next ask's thread, before its words come. A job has the one.
    pub fn ahead(&mut self) -> Option<String> {
        matches!(self.kind, Kind::Held { .. }).then(|| self.begin())
    }

    /// The first request of a thread: a job's floor is of what the user set, read first.
    fn begin(&mut self) -> String {
        match &self.kind {
            Kind::Held { looks } => self.open(isolated(&self.model, *looks)),
            Kind::Job { folder, .. } => {
                let params = json!({ "cwd": folder });
                self.awaits(Await::Config, "config/read", params)
            }
        }
    }

    fn open(&mut self, params: Value) -> String {
        self.awaits(Await::Thread, "thread/start", params)
    }

    fn awaits(&mut self, what: Await, method: &str, params: Value) -> String {
        let id = self.next();
        self.opening = Some((id, what));
        request(id, method, params)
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
                    // What it wrote before is no answer; a command that ends late takes none back.
                    if method == "item/started" {
                        self.said.clear();
                    }
                }
                // Its answer may come as commentary, an empty final message after it (gpt-6-luna).
                let text = item["text"].as_str().filter(|text| !text.trim().is_empty());
                if let ("agentMessage", "item/completed", Some(text)) = (kind, method, text) {
                    self.said = text.to_string();
                }
                Step::Nothing
            }
            "turn/completed" => {
                (self.turn, self.running) = (None, None);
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
        if id == Some(INITIALIZE) && !error {
            self.home = result["codexHome"].as_str().map(String::from);
        }
        if let Some((_, what)) = self.opening.take_if(|(opening, _)| id == Some(*opening)) {
            return match self.opened(what, result) {
                Ok(line) => line.map_or(Step::Nothing, Step::Send),
                Err(why) => Step::Answered(Err(why.into())),
            };
        }
        let turn = self.turn.as_ref().map(|(_, id)| *id);
        if id.is_some() && id == turn {
            self.running = result["turn"]["id"].as_str().map(String::from);
        }
        match error && (id == Some(INITIALIZE) || id.is_some() && id == turn) {
            true => Step::Answered(Err("Codex refused the request".into())),
            false => Step::Nothing,
        }
    }

    /// The next step to an open thread, or its turn's start.
    fn opened(&mut self, what: Await, result: &Value) -> Result<Option<String>, &'static str> {
        let thread = result["thread"]["id"].as_str().map(String::from);
        let ready = match (&self.kind, what) {
            (Kind::Held { .. }, _) => {
                let alone = result["thread"]["environments"].as_array().is_some_and(Vec::is_empty);
                thread.filter(|_| alone && result["isolatedDynamicTools"] == true).ok_or(NOT_HELD)?
            }
            (Kind::Job { folder, system, kept }, Await::Config) => {
                let home = self.home.as_deref().ok_or(NOT_FLOORED)?;
                let config = result["config"].is_object().then(|| &result["config"]).ok_or(NOT_FLOORED)?;
                let (mut params, base) = floor(config, home, folder)?;
                params["model"] = self.model.as_str().into();
                params["developerInstructions"] = format!("{system}\n\n{ONCE}").into();
                params["ephemeral"] = (!kept).into();
                self.base = Some(base);
                return Ok(Some(self.open(params)));
            }
            (Kind::Job { folder, .. }, Await::Thread) => {
                let thread = thread.ok_or("Codex opened no thread")?;
                self.session = Some(thread.clone());
                if !self.base.is_some_and(|base| floored(result, base, folder)) {
                    return Err(NOT_FLOORED);
                }
                let params = json!({ "threadId": thread, "detail": "toolsAndAuthOnly" });
                return Ok(Some(self.awaits(Await::Servers { thread }, "mcpServerStatus/list", params)));
            }
            (Kind::Job { .. }, Await::Servers { thread }) => {
                if !no_servers(result) {
                    return Err(NOT_FLOORED);
                }
                thread
            }
        };
        self.ready = Some(ready);
        Ok(self.start())
    }

    fn on_disk(&self) -> bool {
        matches!(self.kind, Kind::Job { kept: true, .. })
    }

    /// The session of a job that called a tool, unless none is written.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref().filter(|_| self.ran && self.on_disk())
    }

    /// A job's last requests: its turn stopped and the commands it left ended, then its session deleted by Codex
    /// itself (its file and its rows), or, `kept`, given a profile it opens with again: ours goes with this process.
    pub fn close(&mut self, kept: bool) -> Vec<String> {
        let Some(thread) = self.session.clone() else { return Vec::new() };
        // Only this close's own answers count.
        (self.closing, self.refused) = (Vec::new(), false);
        let stop = self.running.take().map(|turn| ("turn/interrupt", json!({ "threadId": thread, "turnId": turn })));
        let clean = ("thread/backgroundTerminals/clean", json!({ "threadId": thread }));
        let last = match self.base.filter(|_| kept) {
            _ if !self.on_disk() => None,
            Some(base) => Some(("thread/settings/update", json!({ "threadId": thread, "permissions": base }))),
            None => Some(("thread/delete", json!({ "threadId": thread }))),
        };
        let asked = stop.into_iter().chain([clean]).chain(last);
        let lines = asked.map(|(method, params)| {
            let id = self.next();
            // A turn that ended meanwhile is none to stop: the others say whether it is done.
            if method != "turn/interrupt" {
                self.closing.push(id);
            }
            request(id, method, params)
        });
        lines.collect()
    }

    /// An answer to `close`, once each has come (a refused clean-up stops no delete): whether all were done.
    pub fn closed(&mut self, line: &str) -> Option<bool> {
        let record = serde_json::from_str::<Value>(line).ok()?;
        let at = self.closing.iter().position(|id| record["method"].is_null() && record["id"] == *id)?;
        self.closing.remove(at);
        self.refused |= !record["error"].is_null();
        self.closing.is_empty().then_some(!self.refused)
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

    const FOLDER: &str = "/h/dispatcher/0a1b";

    fn line(id: u64, result: Value) -> String {
        json!({ "id": id, "result": result }).to_string()
    }

    /// A job whose user set `config`: with its `thread/start`, or why it is not run.
    fn started(config: Value, kept: bool) -> Result<(Threads, Value), String> {
        let (_, mut threads, opening) = job("gpt-6-luna", Some("low"), FOLDER, "be brief", kept);
        let read: Value = serde_json::from_str(opening.last().unwrap()).unwrap();
        assert_eq!((&read["method"], &read["params"]), (&json!("config/read"), &json!({ "cwd": FOLDER })));
        assert_eq!(threads.ask("the words"), None);
        threads.heard(&line(1, json!({ "codexHome": "/h/.codex" })));
        match threads.heard(&line(3, json!({ "config": config }))) {
            Step::Send(start) => Ok((threads, serde_json::from_str(&start).unwrap())),
            Step::Answered(Err(why)) => Err(why),
            other => panic!("{other:?}"),
        }
    }

    /// `thread/start`'s answer, a sandbox `sandbox`, as Codex 0.179 gives it.
    fn held(sandbox: Value) -> Value {
        json!({ "thread": { "id": "t1" }, "cwd": FOLDER, "runtimeWorkspaceRoots": [FOLDER], "sandbox": sandbox,
                "approvalsReviewer": "user", "activePermissionProfile": { "id": "ottospace-job-0a1b" } })
    }

    fn read_only() -> Value {
        json!({ "type": "readOnly", "networkAccess": false })
    }

    fn own_folder() -> Value {
        json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
                "excludeTmpdirEnvVar": true, "excludeSlashTmp": true })
    }

    fn no_server() -> Value {
        let off = json!({ "name": "mail", "runtimeStatus": "disabled", "tools": {} });
        json!({ "data": [off], "nextCursor": null })
    }

    /// Whatever the user's config says: a read denied, no network, each of their servers off by name, no model
    /// to approve; at most the job's folder written, and a stricter read-only of theirs stays.
    #[test]
    fn a_jobs_floor_is_named_whatever_the_users_config_says() {
        let wide = json!({ "sandbox_mode": "danger-full-access", "approval_policy": "never", "web_search": "live",
                           "approvals_reviewer": "auto_review",
                           "sandbox_workspace_write": { "network_access": true, "writable_roots": ["/h"] },
                           "mcp_servers": { "mail": { "command": "x" }, "we.ird": { "url": "y" } } });
        let (_, start) = started(wide, true).unwrap();
        let ours = json!({ "extends": ":workspace", "network": { "enabled": false },
                           "filesystem": { ":tmpdir": "read", ":slash_tmp": "read", "/h/.codex/auth.json": "deny" } });
        assert_eq!(start["method"], "thread/start");
        assert_eq!(
            start["params"],
            json!({
                "cwd": FOLDER, "model": "gpt-6-luna", "ephemeral": false, "approvalsReviewer": "user",
                "developerInstructions": format!("be brief\n\n{ONCE}"),
                "config": {
                    "default_permissions": "ottospace-job-0a1b",
                    "permissions": { "ottospace-job-0a1b": ours },
                    "mcp_servers": { "mail": { "enabled": false }, "we.ird": { "enabled": false } },
                    "web_search": "disabled",
                    "features": { "apps": false, "plugins": false },
                },
            })
        );
        for (config, base) in [
            (json!({}), ":read-only"),
            (json!({ "sandbox_mode": "read-only" }), ":read-only"),
            (json!({ "sandbox_mode": "read-only", "default_permissions": ":workspace" }), ":read-only"),
            (json!({ "default_permissions": ":read-only", "sandbox_mode": "danger-full-access" }), ":read-only"),
            (json!({ "sandbox_mode": "workspace-write" }), ":workspace"),
            (json!({ "default_permissions": ":danger-full-access" }), ":workspace"),
        ] {
            let (_, start) = started(config.clone(), true).unwrap();
            let ours = &start["params"]["config"]["permissions"]["ottospace-job-0a1b"];
            assert_eq!(ours["extends"], base, "{config}");
        }
        // A profile of their own may deny more than ours; a mode not known may allow more.
        for (config, why) in [
            (json!({ "default_permissions": "mine" }), OWN_PROFILE),
            (json!({ "default_permissions": "mine", "sandbox_mode": "read-only" }), OWN_PROFILE),
            (json!({ "sandbox_mode": "a new one" }), NOT_FLOORED),
            (Value::Null, NOT_FLOORED),
        ] {
            assert_eq!(started(config, true).map(|_| ()), Err(why.to_string()));
        }
    }

    /// No words go out before Codex says the job is held as asked.
    #[test]
    fn a_job_codex_does_not_confirm_is_not_run() {
        let workspace = || started(json!({ "sandbox_mode": "workspace-write" }), true).unwrap().0;
        for sandbox in [read_only(), own_folder()] {
            let Step::Send(list) = workspace().heard(&line(4, held(sandbox))) else { panic!() };
            assert!(list.contains("mcpServerStatus/list") && !list.contains("the words"), "{list}");
        }
        let with = |mut value: Value, at: &str, to: Value| {
            *value.pointer_mut(at).unwrap_or_else(|| panic!("{at}")) = to;
            value
        };
        for looser in [
            held(json!({ "type": "dangerFullAccess" })),
            held(json!({ "type": "externalSandbox", "networkAccess": false })),
            held(with(own_folder(), "/writableRoots", json!(["/h"]))),
            held(with(own_folder(), "/networkAccess", json!(true))),
            held(with(own_folder(), "/excludeSlashTmp", json!(false))),
            held(with(own_folder(), "/excludeTmpdirEnvVar", json!(false))),
            with(held(own_folder()), "/runtimeWorkspaceRoots", json!([FOLDER, "/h"])),
            with(held(own_folder()), "/approvalsReviewer", json!("auto_review")),
            with(held(own_folder()), "/activePermissionProfile", Value::Null),
            with(held(own_folder()), "/cwd", json!("/h")),
            json!({ "thread": { "id": "t1" } }),
        ] {
            let step = workspace().heard(&line(4, looser.clone()));
            assert_eq!(step, Step::Answered(Err(NOT_FLOORED.into())), "{looser}");
        }
        // The user's read-only is not widened either.
        let mut strict = started(json!({}), true).unwrap().0;
        assert_eq!(strict.heard(&line(4, held(own_folder()))), Step::Answered(Err(NOT_FLOORED.into())));
        // A server that runs, has a tool, or is on a page not read; or a Codex that does not say.
        for servers in [
            json!({ "data": [{ "name": "mail", "runtimeStatus": "ready", "tools": {} }] }),
            json!({ "data": [{ "name": "mail", "runtimeStatus": "disabled", "tools": { "send": {} } }] }),
            json!({ "data": [{ "name": "mail", "tools": {} }] }),
            json!({ "data": [], "nextCursor": "more" }),
            Value::Null,
        ] {
            let mut job = workspace();
            job.heard(&line(4, held(own_folder())));
            assert_eq!(job.heard(&line(5, servers.clone())), Step::Answered(Err(NOT_FLOORED.into())), "{servers}");
        }
    }

    /// A job under way: its words sent.
    fn working(kept: bool) -> Threads {
        let mut threads = started(json!({}), kept).unwrap().0;
        threads.heard(&line(4, held(read_only())));
        let step = threads.heard(&line(5, no_server()));
        assert!(matches!(step, Step::Send(line) if line.contains("the words") && line.contains(r#""effort":"low""#)));
        threads
    }

    #[test]
    fn a_job_is_refused_every_approval_and_its_answer_is_its_last_message() {
        let mut threads = working(true);
        assert_eq!(threads.session(), None);
        for method in crate::codex::SERVER_REQUESTS.iter().chain(&["item/tool/call"]) {
            let asks =
                json!({ "id": 9, "method": method, "params": { "threadId": "t1", "tool": "tasks" } }).to_string();
            assert!(matches!(threads.heard(&asks), Step::Send(line) if line.contains("-32601")), "{method}");
        }
        let item = |item: Value| json!({ "item": item });
        let message = |text: &str| item(json!({ "type": "agentMessage", "text": text }));
        let command = || item(json!({ "type": "commandExecution" }));
        let done = || said("turn/completed", "t1", json!({ "turn": { "status": "completed" } }));
        threads.heard(&said("item/completed", "t1", message("looking")));
        threads.heard(&said("item/started", "t1", command()));
        assert_eq!(threads.session(), Some("t1"));
        threads.heard(&said("item/completed", "t1", message("done")));
        // A command that ends after its answer leaves it.
        threads.heard(&said("item/completed", "t1", command()));
        assert_eq!(threads.heard(&done()), Step::Answered(Ok("done".into())));
        assert_eq!(threads.ahead(), None);
        // Words before a command alone are no answer.
        let mut quiet = working(true);
        quiet.heard(&said("item/completed", "t1", message("looking")));
        quiet.heard(&said("item/started", "t1", command()));
        assert_eq!(quiet.heard(&done()), Step::Answered(Err("Codex gave no answer".into())));
    }

    /// Its commands ended first; then its session deleted, or, kept, given a profile that outlives this process.
    #[test]
    fn a_job_ends_what_it_ran_and_its_session_unless_kept() {
        let last = |threads: &mut Threads, kept| -> Vec<(String, Value)> {
            let sent = threads.close(kept).into_iter().map(|line| serde_json::from_str::<Value>(&line).unwrap());
            sent.map(|line| (line["method"].as_str().unwrap().into(), line["params"].clone())).collect()
        };
        let thread = || json!({ "threadId": "t1" });
        let clean = || ("thread/backgroundTerminals/clean".to_string(), thread());
        let mut gone = working(true);
        assert_eq!(last(&mut gone, false), [clean(), ("thread/delete".into(), thread())]);
        // Done once each is answered; one refused says so.
        let id = gone.id;
        assert_eq!((gone.closed(&line(id, json!({}))), gone.closed("{}")), (None, None));
        assert_eq!(gone.closed(&line(id - 1, json!({}))), Some(true));
        let mut refused = working(true);
        refused.close(false);
        let error = json!({ "id": refused.id - 1, "error": { "code": -32601 } }).to_string();
        assert_eq!(refused.closed(&error), None, "its delete is still to come");
        assert_eq!(refused.closed(&line(refused.id, json!({}))), Some(false));
        // Asked again, an answer to the first counts for nothing.
        refused.close(false);
        assert_eq!(refused.closed(&line(refused.id - 2, json!({}))), None);
        assert_eq!(refused.closed(&line(refused.id - 1, json!({}))), None);
        assert_eq!(refused.closed(&line(refused.id, json!({}))), Some(true));
        let goes_on = json!({ "threadId": "t1", "permissions": ":read-only" });
        assert_eq!(last(&mut working(true), true), [clean(), ("thread/settings/update".into(), goes_on)]);
        // One not kept wrote no session.
        let mut unwritten = working(false);
        assert!(unwritten.session().is_none());
        assert_eq!(last(&mut unwritten, false), [clean()]);
        // Out of time in its turn: stopped first, so it starts no other command.
        for kept in [true, false] {
            let mut late = working(kept);
            late.heard(&line(late.id, json!({ "turn": { "id": "u1" } })));
            let sent = last(&mut late, false);
            assert_eq!(sent[0], ("turn/interrupt".into(), json!({ "threadId": "t1", "turnId": "u1" })));
            assert_eq!(sent[1], clean());
        }
        // A thread refused by its floor is on disk already.
        let mut refused = started(json!({}), true).unwrap().0;
        refused.heard(&line(4, held(own_folder())));
        assert_eq!(last(&mut refused, false).len(), 2);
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
