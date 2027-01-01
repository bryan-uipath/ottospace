//! Claude Code in print mode with stream-json in and out. Pure.
//!
//! Out (stdout), from the Agent SDK's TypeScript reference: `system/init`, `stream_event` (raw
//! API stream events), `assistant`, `user`, `result`, `system/api_retry`,
//! `system/compact_boundary`. Permission prompts and interrupts go by `control_request` and
//! `control_response` lines, whose shape the docs do not print: UNVERIFIED, see the design note.

use ottospace_core::agents::Found;
use ottospace_core::ask::{self, Choice, Chosen, Question};
use ottospace_core::limits::Window;
use ottospace_core::runner::{RunnerId, SessionId};
use ottospace_core::transcript::{By, Outcome, Status, Text, WAKEUP};
use ottospace_sessions::claude::{describe, message_id};
use ottospace_sessions::station;
use serde_json::{Value, json};

use crate::payload::Payload;
use crate::{
    Answer, Argv, Event, Input, MAX_DETAIL, MAX_TEXT, Output, Race, Refused, Start, Ticket, TicketKind, Untrusted,
    Wire, kind_of, model_of, opaque, session_of,
};
use crate::{apps, attach};

/// Flags every session gets. Streams in and out, partial text, and permission prompts to us.
/// `--verbose` is required for stream-json output in print mode. `--replay-user-messages`: without
/// it another session's message (`SendMessage`) starts a turn or joins one with no line that says so.
const FLAGS: [&str; 10] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--replay-user-messages",
    "--permission-prompt-tool",
    "stdio",
];

/// `claude -p … [--model <id>] --session-id <uuid>`, or `--resume <uuid>`. No prompt: it goes on
/// stdin. `None`: the model is not a name or the id not a UUID.
pub fn argv(model: Option<&str>, start: &Start) -> Option<Argv> {
    if model.is_some_and(|id| !ottospace_core::agents::is_name(id)) {
        return None;
    }
    let cli = &RunnerId::Claude.spec().terminal;
    let chosen = match cli.session {
        SessionId::Chosen { flag } => flag,
        SessionId::Found { .. } => return None,
    };
    let (flag, id) = match start {
        Start::New { id } => (chosen, id),
        Start::Resume { id } => (cli.resume, id),
    };
    if !ottospace_core::agents::is_uuid(id) {
        return None;
    }
    let model = model.into_iter().flat_map(|id| [cli.model_flag.to_string(), id.to_string()]);
    let args = FLAGS.iter().map(|flag| flag.to_string()).chain(model).chain([flag.to_string(), id.clone()]);
    Some(Argv { program: cli.program, args: args.collect() })
}

/// The models' `initialize`: no tools, hooks, MCP servers or commands; nothing saved. Probe
/// 2026-12-21 (2.1.354): answered in under a second, no API call; the account's own list.
pub(crate) fn models_ask() -> crate::ModelsAsk {
    let flags = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--disable-slash-commands",
        "--no-session-persistence",
    ];
    let argv = Argv { program: RunnerId::Claude.spec().terminal.program, args: flags.map(String::from).to_vec() };
    let ask = json!({"type": "control_request", "request_id": MODELS, "request": {"subtype": "initialize"}});
    crate::ModelsAsk { argv, lines: vec![ask.to_string()], read: models_of }
}

/// The windows: as the models, then `get_usage`, which a turn's `ReadLimits` asks too.
pub(crate) fn usage_ask() -> crate::UsageAsk {
    let models = models_ask();
    let usage = json!({"type": "control_request", "request_id": USAGE, "request": {"subtype": "get_usage", "skip_behaviors": true}});
    let lines = models.lines.into_iter().chain([usage.to_string()]).collect();
    crate::UsageAsk { argv: models.argv, lines, read: usage_of }
}

/// The `get_usage` request id.
const USAGE: &str = "ottospace-usage";

/// The windows a `get_usage` answer says. `None`: another line.
fn usage_of(line: &str) -> Option<Vec<Window>> {
    let record: Value = serde_json::from_str(line).ok()?;
    let response = record.get("response").filter(|_| record["type"] == "control_response")?;
    (response["request_id"] == USAGE).then(|| windows(&response["response"]["rate_limits"], 1.))
}

/// The models' `initialize` request id.
const MODELS: &str = "ottospace-models";

/// The models an `initialize` answer lists: each `resolvedModel` not under `overflow` (older ones),
/// in order, once; not `default`'s (it repeats one); with its `supportedEffortLevels` where it
/// `supportsEffort`. `None`: another line.
pub(crate) fn models_of(line: &str) -> Option<Vec<Found>> {
    let record: Value = serde_json::from_str(line).ok()?;
    let response = record.get("response").filter(|_| record["type"] == "control_response")?;
    (response["request_id"] == MODELS).then_some(())?;
    let listed = response["response"]["models"].as_array().into_iter().flatten();
    let offered = listed.filter(|m| m["overflow"] != true && m["value"] != "default");
    let mut models: Vec<Found> = Vec::new();
    for m in offered {
        let Some(id) = m["resolvedModel"].as_str() else { continue };
        let levels = m["supportedEffortLevels"].as_array().filter(|_| m["supportsEffort"] == true);
        let efforts = levels.into_iter().flatten().filter_map(|level| level.as_str().map(String::from)).collect();
        if !models.iter().any(|seen| seen.id == id) {
            models.push(Found { id: id.to_string(), efforts });
        }
    }
    Some(models)
}

/// Error codes of `system/api_retry` and an assistant message's `error`, from the headless docs.
const ERRORS: &[&str] = &[
    "authentication_failed",
    "oauth_org_not_allowed",
    "account_on_hold",
    "billing_error",
    "rate_limit",
    "overloaded",
    "invalid_request",
    "model_not_found",
    "server_error",
    "max_output_tokens",
    "cloud_credential_error",
];

/// A `result`'s error subtypes, from the Agent SDK's TypeScript reference.
const FAILURES: &[&str] =
    &["error_max_turns", "error_during_execution", "error_max_budget_usd", "error_max_structured_output_retries"];

/// What a denial tells the model. Fixed words.
const DENIED: &str = "The user denied this tool call.";

/// One Claude Code session's protocol state.
#[derive(Debug, Default)]
pub struct Claude {
    /// An interrupt was sent and its turn has not finished: that turn ends interrupted.
    interrupting: bool,
    /// Messages sent, or a turn running, with no `result` since: with none, nothing to interrupt.
    pending: usize,
    /// `TurnStarted` was said for the turn running now.
    announced: bool,
    /// A message sent while another was pending: it may run as a turn of its own after the
    /// `result` (probe 2026-12-07).
    steered: bool,
    /// The last turn ended `steered`, and none has started since: the next may be the steer's.
    after_steer: bool,
    /// An interrupt sent while `steered`: the steer's turn is the user's stop's too.
    stopping: bool,
    /// A stop for a steered message's turn, sent as it starts (#525). `true`: asked between turns.
    held: Option<bool>,
    /// What a write saw, said with the next line read.
    noted: Vec<Event>,
    /// Our own control requests are numbered.
    next: u64,
    /// The error code an assistant message of this turn carried: a failed `result` names it.
    error: Option<String>,
    /// Side questions sent and not answered yet, by our id: only their lines are read as side events.
    sides: Vec<u64>,
    /// Model changes sent and not answered yet, by their request id: `ottospace-3`.
    models: Vec<String>,
    /// The usage read sent and not answered yet, by its request id.
    limits: Option<String>,
    /// As `models`, of the mode changes asked.
    modes: Vec<String>,
    /// This turn's output tokens, by model message: sub-agents' count too, as Claude Code's own.
    tally: Tally,
    /// The main agent's calls that set or end a wake, not answered yet: at most `MOST_WAKES`.
    wakes: Vec<(String, WakeCall)>,
    /// A thought's `thinking_tokens` was said, and nothing whole has come since.
    thinking: bool,
    /// The tools of ours it was started with.
    tools: crate::Tools,
}

/// A call whose result says when the agent wakes. Seen in 2.1.356: `ScheduleWakeup`'s
/// `tool_use_result` {scheduledFor, stopped, …}, `CronCreate`'s {id, recurring, nextFireAt, …},
/// `CronDelete`'s {id}.
#[derive(Debug)]
enum WakeCall {
    Wakeup { reason: Untrusted },
    Cron { reason: Untrusted },
    CronDelete,
}

const MOST_WAKES: usize = 16;

/// A turn's model messages, for its output tokens. Each counts its usage's `output_tokens`; while
/// it streams, at least its streamed chars over 4 (an estimate its final usage corrects).
#[derive(Debug, Default)]
struct Tally {
    messages: Vec<Message>,
    /// Messages dropped past `MOST_MESSAGES`, their count kept.
    spent: u64,
    /// The total last said.
    said: Option<u64>,
}

#[derive(Debug)]
struct Message {
    id: String,
    /// The sub-agent's call that streams it (`parent_tool_use_id`): its deltas name no message.
    parent: Option<String>,
    usage: u64,
    chars: u64,
    /// Its `message_delta` came: `usage` is final.
    done: bool,
}

/// Messages a turn keeps apart; older ones fold into `Tally::spent`.
const MOST_MESSAGES: usize = 64;

impl Message {
    fn tokens(&self) -> u64 {
        if self.done { self.usage } else { self.usage.max(self.chars / 4) }
    }
}

impl Tally {
    /// Reads one record; the turn's new total, if it changed.
    fn read(&mut self, record: &Value) -> Option<u64> {
        let parent = opaque(&record["parent_tool_use_id"]);
        let usage = |usage: &Value| usage["output_tokens"].as_u64();
        let event = &record["event"];
        match (record["type"].as_str(), event["type"].as_str()) {
            (Some("stream_event"), Some("message_start")) => {
                // A stream its agent left unfinished (an API retry) estimates nothing more.
                if let Some(left) = self.streaming(&parent) {
                    left.chars = 0;
                }
                self.message(&event["message"]["id"], parent, usage(&event["message"]["usage"]))
            }
            (Some("assistant"), _) => {
                self.message(&record["message"]["id"], parent, usage(&record["message"]["usage"]))
            }
            (Some("stream_event"), Some("content_block_delta")) => {
                let delta = &event["delta"];
                let text = ["text", "thinking", "partial_json"].iter().find_map(|key| delta[*key].as_str());
                if let (Some(text), Some(message)) = (text, self.streaming(&parent)) {
                    message.chars = message.chars.saturating_add(text.chars().count() as u64);
                }
            }
            (Some("stream_event"), Some("message_delta")) => {
                if let (Some(n), Some(message)) = (usage(&event["usage"]), self.streaming(&parent)) {
                    (message.usage, message.done) = (message.usage.max(n), true);
                }
            }
            _ => {}
        }
        let total = self.messages.iter().map(Message::tokens).fold(self.spent, u64::saturating_add);
        // Nothing said until a count: a message with no usage yet is no `0 tokens`.
        let counted = total > 0;
        (counted && self.said != Some(total)).then(|| *self.said.insert(total))
    }

    /// A message seen by its id: its usage so far, the most any of its records said.
    fn message(&mut self, id: &Value, parent: Option<String>, usage: Option<u64>) {
        let Some(id) = opaque(id) else { return };
        let usage = usage.unwrap_or(0);
        match self.messages.iter_mut().find(|message| message.id == id) {
            Some(message) => message.usage = message.usage.max(usage),
            None => {
                if self.messages.len() == MOST_MESSAGES {
                    // The oldest no stream reaches goes (finished, or its agent's on to the next):
                    // one still streaming awaits its final usage.
                    let messages = &self.messages;
                    let past = |at: usize| messages[at + 1..].iter().any(|later| later.parent == messages[at].parent);
                    let oldest = (0..messages.len()).find(|&at| messages[at].done || past(at)).unwrap_or(0);
                    let oldest = self.messages.remove(oldest);
                    self.spent = self.spent.saturating_add(oldest.tokens());
                }
                self.messages.push(Message { id, parent, usage, chars: 0, done: false });
            }
        }
    }

    /// The message streaming now for this agent (main or a sub-agent's call).
    fn streaming(&mut self, parent: &Option<String>) -> Option<&mut Message> {
        self.messages.iter_mut().rev().find(|message| message.parent == *parent && !message.done)
    }
}

/// A permission mode's name, if `value` is one.
fn mode_of(value: &Value) -> Option<String> {
    value.as_str().filter(|mode| station::is_name(mode)).map(str::to_string)
}

impl Claude {
    pub fn new() -> Self {
        Self::default()
    }

    /// One started with `tools` allowed (`confined`).
    pub(crate) fn with(tools: crate::Tools) -> Self {
        Self { tools, ..Self::default() }
    }

    fn record(&mut self, record: &Value, out: &mut Output) {
        let kind = record["type"].as_str();
        let main = record["parent_tool_use_id"].is_null();
        let emit = &mut out.events;
        // Claude names no turn start: the first of its output after a `result` is one.
        // A wake fired ({state, wakeup_source, scheduled_for}) starts one too, seconds before its first
        // output, or the agent would look idle between.
        let fired = record["wakeup_source"]
            .as_str()
            .filter(|_| kind == Some("command_lifecycle") && record["state"] == "started");
        if let Some(source) = fired {
            emit.push(Event::WakeOver { slot: (source == "loop_wakeup").then(|| WAKEUP.to_string()) });
        }
        let starts = (fired.is_some() || matches!(kind, Some("stream_event" | "assistant")))
            && !std::mem::replace(&mut self.announced, true);
        if starts {
            // A message sent mid-turn may run as a turn of its own, after the `result`.
            self.pending = self.pending.max(1);
            self.after_steer = false;
            emit.push(Event::TurnStarted);
        }
        // The CLI runs a message sent before a stop after it (races 1 and 3): stopped as its turn
        // starts, at its `init` (2.1.337 says one each turn) or its first output.
        let init = kind == Some("system") && record["subtype"] == "init";
        if (starts || init)
            && let Some(between) = self.held.take()
        {
            out.replies.push(self.interrupt());
            emit.push(Event::Race(Race::StopCarried { between }));
        }
        if let Some(output) = self.tally.read(record) {
            emit.push(Event::Usage { context: None, window: None, cost_micro_usd: None, output: Some(output) });
        }
        // A sub-agent's messages do not end the main agent's thought.
        if main && matches!(kind, Some("assistant" | "user" | "result")) {
            self.thinking = false;
        }
        match kind {
            Some("system") => match record["subtype"].as_str() {
                // The same check, over; the same thought, longer: said at its start.
                Some("permission_check_status") if record["status"] == "done" => {}
                Some("thinking_tokens") if std::mem::replace(&mut self.thinking, true) => {}
                Some("init") => emit.push(Event::Started {
                    session: session_of(&record["session_id"]),
                    model: model_of(&record["model"]),
                    mode: mode_of(&record["permissionMode"]),
                }),
                // A mode it went on to by itself (a plan approved), or by a request of ours.
                Some("status") if let Some(mode) = mode_of(&record["permissionMode"]) => {
                    emit.push(Event::Started { session: None, model: None, mode: Some(mode) })
                }
                Some("compact_boundary") => emit.push(Event::Compaction),
                Some("api_retry") => {
                    emit.push(Event::Error { kind: code(&record["error"], "api_error"), retrying: true })
                }
                // Seen in 2.1.326's own code: `task_started` {task_id, tool_use_id, description,
                // task_type, …}, `task_notification` {task_id, tool_use_id, status, summary, …},
                // `permission_denied` {tool_name, tool_use_id, decision_reason_type, …},
                // `notification` {key, text, priority, color}.
                Some("task_started") => emit.push(Event::Subtask {
                    id: opaque(&record["tool_use_id"]),
                    description: Untrusted::new(record["description"].as_str().unwrap_or(""), MAX_DETAIL),
                }),
                Some("task_notification") => emit.push(Event::SubtaskEnded {
                    id: opaque(&record["tool_use_id"]),
                    status: Status::named(record["status"].as_str()),
                    summary: Untrusted::new(record["summary"].as_str().unwrap_or(""), MAX_DETAIL),
                }),
                Some("permission_denied") => {
                    if let Some(by) = By::claude(record["decision_reason_type"].as_str()) {
                        let tool = station::tool_label(record["tool_name"].as_str().unwrap_or(""));
                        emit.push(Event::DeniedBy { tool, by });
                    }
                }
                Some("notification") if record["text"].is_string() => {
                    emit.push(Event::Note { text: Untrusted::new(record["text"].as_str().unwrap_or(""), MAX_DETAIL) })
                }
                Some("model_fallback" | "model_refusal_fallback" | "model_consent_fallback") => {
                    let name = |a: &str, b: &str| model_of(&record[a]).or_else(|| model_of(&record[b]));
                    match name("fallbackModel", "fallback_model") {
                        Some(to) => {
                            emit.push(Event::ModelFallback { from: name("originalModel", "original_model"), to })
                        }
                        None => emit
                            .push(Event::Unknown { kind: format!("system.{}", kind_of(record["subtype"].as_str())) }),
                    }
                }
                // A side question's progress: `started`, or `api_retry` (the CLI retries by itself).
                Some("control_request_progress") if let Some(id) = self.side_of(record) => {
                    if record["status"] == "started" {
                        emit.push(Event::SideStarted { id });
                    }
                }
                other => emit.push(unread(record, format!("system.{}", kind_of(other)))),
            },
            // Raw API stream events. Only text deltas are read: the whole message follows.
            Some("stream_event") => {
                let event = &record["event"];
                let delta = &event["delta"];
                if main && event["type"] == "content_block_delta" && delta["type"] == "text_delta" {
                    let text = delta["text"].as_str().unwrap_or("");
                    emit.push(Event::TextDelta { text: Untrusted::new(text, MAX_TEXT) });
                }
            }
            Some("assistant") => {
                if main {
                    self.wake_calls(&record["message"]["content"]);
                }
                if let Some(kind) = assistant(record, main, emit) {
                    self.error = Some(kind);
                }
            }
            Some("user") => {
                // A replayed message: the user's own is on show already, another session's is not.
                // One with a `senderTaskId` is a sub-agent of this session handing back: its call says so.
                let origin = &record["origin"];
                if main
                    && origin["kind"] == "peer"
                    && origin["senderTaskId"].is_null()
                    && let Some(body) = origin["body"].as_str()
                {
                    let name = Untrusted::new(origin["name"].as_str().unwrap_or_default(), MAX_DETAIL);
                    emit.push(Event::Peer { name, text: Untrusted::new(body, MAX_TEXT), msg: message_id(origin) });
                }
                for block in record["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result"
                        && let Some(id) = opaque(&block["tool_use_id"])
                    {
                        let output = ottospace_core::gist::output(&block["content"]);
                        let output = Untrusted::new(output.text(), ottospace_core::gist::MAX_OUTPUT);
                        let failed = block["is_error"] == true;
                        let call = self.wakes.iter().position(|(of, _)| *of == id).map(|at| self.wakes.remove(at).1);
                        emit.push(Event::ToolEnd { id, failed, output });
                        emit.extend(call.filter(|_| !failed).and_then(|c| wake(c, &record["tool_use_result"])));
                    }
                }
            }
            Some("result") => {
                let window = record["modelUsage"].as_object().into_iter().flatten();
                let window = window.filter_map(|(_, usage)| usage["contextWindow"].as_u64()).max();
                let cost = record["total_cost_usd"].as_f64().filter(|usd| usd.is_finite() && *usd >= 0.0);
                let cost_micro_usd = cost.map(|usd| (usd * 1e6) as u64);
                emit.push(Event::Usage { context: None, window, cost_micro_usd, output: None });
                // Messages sent mid-turn were folded in, or start a turn of their own (above).
                self.pending = 0;
                self.after_steer = std::mem::take(&mut self.steered);
                if std::mem::take(&mut self.stopping) {
                    self.held = Some(false);
                }
                self.tally = Tally::default();
                self.announced = false;
                // The CLI says a turn was cut short: `terminal_reason: aborted_streaming` (seen
                // after an interrupt). Our own interrupt counts only if the turn did not succeed:
                // one that arrives as the turn ends leaves it completed.
                let aborted = record["terminal_reason"].as_str().is_some_and(|reason| reason.starts_with("aborted"));
                let interrupted = std::mem::take(&mut self.interrupting) && record["subtype"] != "success";
                let error = self.error.take();
                let subtype = record["subtype"].as_str().unwrap_or("");
                let outcome = if aborted || interrupted {
                    Outcome::Interrupted
                } else if subtype == "success" && record["is_error"] != true {
                    Outcome::Completed
                } else if FAILURES.contains(&subtype) {
                    Outcome::Failed { kind: subtype.to_string() }
                } else if subtype == "success" {
                    // `is_error` on a "success": the CLI's own failure (an API key, say), named by
                    // the assistant message's `error` if it had one.
                    Outcome::Failed { kind: error.unwrap_or_else(|| "error".into()) }
                } else {
                    // A subtype no table has: its name, if it is one, so it is never silent.
                    Outcome::Failed { kind: kind_of(Some(subtype)) }
                };
                emit.push(Event::TurnFinished { outcome });
            }
            Some("rate_limit_event") => {
                let info = &record["rate_limit_info"];
                emit.push(Event::Limit { resets: limit_resets(info) });
                let windows = windows(&info["unifiedWindows"], 100.);
                if !windows.is_empty() {
                    emit.push(Event::Windows { windows, whole: false });
                }
            }
            // A wake's is read above; every other command's start and end is said by its turn.
            Some("command_lifecycle") => {}
            Some("control_request") => self.control(record, out),
            Some("control_cancel_request") => {
                if let Some(id) = request_id(record) {
                    emit.push(Event::PermissionClosed { ticket: Ticket::new(id, TicketKind::Closed) });
                }
            }
            Some("control_response") if self.limits_read(&record["response"], emit) => {}
            Some("control_response") if self.model_set(&record["response"], emit) => {}
            Some("control_response") if self.mode_set(&record["response"], emit) => {}
            Some("control_response") => self.side_answer(&record["response"], emit),
            other => emit.push(unread(record, kind_of(other))),
        }
    }

    /// Remembers the calls that set or end a wake: their results say when.
    fn wake_calls(&mut self, content: &Value) {
        for block in content.as_array().into_iter().flatten().filter(|block| block["type"] == "tool_use") {
            let reason = |key: &str| Untrusted::new(block["input"][key].as_str().unwrap_or(""), MAX_DETAIL);
            let call = match block["name"].as_str() {
                Some("ScheduleWakeup") => WakeCall::Wakeup { reason: reason("reason") },
                Some("CronCreate") => WakeCall::Cron { reason: reason("prompt") },
                Some("CronDelete") => WakeCall::CronDelete,
                _ => continue,
            };
            let Some(id) = opaque(&block["id"]) else { continue };
            self.wakes.push((id, call));
            let over = self.wakes.len().saturating_sub(MOST_WAKES);
            self.wakes.drain(..over);
        }
    }

    /// An interrupt of the turn running: it ends interrupted.
    fn interrupt(&mut self) -> String {
        self.interrupting = true;
        self.next += 1;
        let id = format!("ottospace-{}", self.next);
        json!({"type": "control_request", "request_id": id, "request": {"subtype": "interrupt"}}).to_string()
    }

    /// The side question a line names by its `request_id` (`btw-<id>`), if it is one waiting.
    fn side_of(&self, record: &Value) -> Option<u64> {
        let named = record["request_id"].as_str()?;
        // The whole id as we wrote it: `btw-01` is not `btw-1`.
        self.sides.iter().copied().find(|id| named == format!("{SIDE}{id}"))
    }

    /// The answer to `ReadLimits`: its windows, or none if they are not its to say (a token of
    /// `claude setup-token`: `rate_limits_available` false). One that failed says nothing: the
    /// next read may not. False: not one.
    fn limits_read(&mut self, response: &Value, emit: &mut Vec<Event>) -> bool {
        if self.limits.is_none() || response["request_id"].as_str() != self.limits.as_deref() {
            return false;
        }
        self.limits = None;
        let answer = &response["response"];
        let windows = windows(&answer["rate_limits"], 1.);
        if !windows.is_empty() || answer["rate_limits_available"] == false {
            emit.push(Event::Windows { windows, whole: true });
        }
        true
    }

    /// The answer to a model change of ours: its model, as the next turn's `init` will say it.
    /// Seen in 2.1.333: `{subtype: success, request_id, response: {model}}`. False: not one.
    fn model_set(&mut self, response: &Value, emit: &mut Vec<Event>) -> bool {
        let Some(at) = self.models.iter().position(|id| response["request_id"] == id.as_str()) else { return false };
        self.models.remove(at);
        if response["subtype"] != "success" {
            // Refused (a model the account lacks): said in the conversation, the old model runs on.
            let why = response["error"].as_str().unwrap_or("refused");
            emit.push(Event::Note { text: Untrusted::new(&format!("Model not changed: {why}"), MAX_TEXT) });
        } else if let Some(model) = model_of(&response["response"]["model"]) {
            emit.push(Event::Started { session: None, model: Some(model), mode: None });
        }
        true
    }

    /// The answer to a mode change of ours: the mode it is in now. Seen in 2.1.354: `{subtype:
    /// success, request_id, response: {mode}}`. False: not one.
    fn mode_set(&mut self, response: &Value, emit: &mut Vec<Event>) -> bool {
        let Some(at) = self.modes.iter().position(|id| response["request_id"] == id.as_str()) else { return false };
        self.modes.remove(at);
        if response["subtype"] != "success" {
            // Refused (a mode the account or its settings lack): said in the conversation, the old one stays.
            let why = response["error"].as_str().unwrap_or("refused");
            emit.push(Event::Note { text: Untrusted::new(&format!("Mode not changed: {why}"), MAX_TEXT) });
        } else if let Some(mode) = mode_of(&response["response"]["mode"]) {
            emit.push(Event::Started { session: None, model: None, mode: Some(mode) });
        }
        true
    }

    /// The answer to a request of ours: a side question's, else our interrupt's (nothing to read).
    /// Seen in 2.1.327: `{subtype: success, response: {response, synthetic}}` or `{subtype: error, error}`.
    fn side_answer(&mut self, response: &Value, emit: &mut Vec<Event>) {
        let Some(id) = self.side_of(response) else { return };
        self.sides.retain(|of| *of != id);
        let answer = &response["response"];
        emit.push(match (response["subtype"].as_str(), answer["response"].as_str()) {
            (Some("success"), Some(text)) => {
                Event::SideAnswer { id, text: Untrusted::new(text, MAX_TEXT), synthetic: answer["synthetic"] == true }
            }
            _ => Event::SideFailed { id },
        });
    }

    /// A request from the CLI. A tool's permission is the user's to answer; anything else is
    /// answered at once with an error, so the CLI never waits on what nobody will answer.
    fn control(&mut self, record: &Value, out: &mut Output) {
        let Some(id) = request_id(record) else { return };
        let request = &record["request"];
        if self.tools.attach.any() && request["subtype"] == "mcp_message" && request["server_name"] == attach::SERVER {
            match attach::heard(&record["request_id"], &request["message"], self.tools.attach) {
                attach::Heard::Reply(line) => out.replies.push(line),
                attach::Heard::Attach(call, file) => out.events.push(Event::Attach { call, file }),
                attach::Heard::Query(call, query) => out.events.push(Event::Query { call, query }),
            }
            return;
        }
        if self.tools.apps && request["subtype"] == "mcp_message" && request["server_name"] == apps::SERVER {
            match apps::heard(&record["request_id"], &request["message"]) {
                apps::Heard::Reply(line) => out.replies.push(line),
                apps::Heard::Ask(call, ask) => out.events.push(Event::Apps { call, ask }),
            }
            return;
        }
        if request["subtype"] != "can_use_tool" {
            let error = json!({"type": "control_response",
                "response": {"subtype": "error", "request_id": id, "error": "not supported by this client"}});
            out.replies.push(error.to_string());
            out.events.push(Event::Unknown { kind: format!("control.{}", kind_of(request["subtype"].as_str())) });
            return;
        }
        let tool = request["tool_name"].as_str().unwrap_or("");
        let input = request["input"].clone();
        let act = apps::asked(tool, &input).filter(|_| self.tools.apps);
        // An act in another app is the app's to be decided by.
        let (station, label) = match &act {
            Some(act) => (ottospace_core::activity::Station::Apps, act.app.clone()),
            None => describe(tool, &input),
        };
        // The CLI's `permission_suggestions` are never read: an answer grants this call alone.
        let (payload, claim) = payload(tool, &input, &request["blocked_path"]);
        let tool_label = station::tool_label(tool);
        let unreadable = !request["blocked_path"].is_null() && !request["blocked_path"].is_string();
        let ask = crate::Ask { tool: tool_label, station, label, payload, claim: &claim };
        let asks = RunnerId::Claude.spec().structured.asks == Some(tool);
        let shown = asks.then(|| questions(&input)).flatten();
        let mut event = match unreadable {
            true => ask.denied(UNREADABLE),
            false => ask.event(Ticket { act, ..Ticket::new(id.clone(), TicketKind::Claude { input }) }),
        };
        // The agent asks the user: a question card. One a card cannot show is a permission card.
        if let (Event::Permission { questions, .. }, Some(shown)) = (&mut event, shown) {
            *questions = shown;
        }
        if let Event::AutoDenied { reason, .. } = &event {
            let deny = json!({"behavior": "deny", "message": format!("Taloplex denied this tool call: {reason}.")});
            let reply = json!({"type": "control_response",
                    "response": {"subtype": "success", "request_id": id, "response": deny}});
            out.replies.push(reply.to_string());
        }
        out.events.push(event);
    }
}

/// The start of a side question's `request_id`: `btw-1`.
const SIDE: &str = "btw-";

/// Why a request is denied when a field that says what it does cannot be read.
const UNREADABLE: &str = "a field of it cannot be read";

/// An `AskUserQuestion` input's questions (`question`, `header`, `options` of `label` and
/// `description`, `multiSelect`), as a card shows them. `None`: not one a card can show: no
/// question or too many, too many options, a question or label that is not text or too long
/// to show whole, or two questions alike (its answers are keyed by the question's text). Core
/// `Text` from here, as `Untrusted` is: drawn, never in the state.
fn questions(input: &Value) -> Option<Vec<Question>> {
    let all = input["questions"].as_array().filter(|all| (1..=ask::MAX_QUESTIONS).contains(&all.len()))?;
    // Shown whole or not at all: two labels cut alike could not be told apart.
    let text = |value: &Value| value.as_str().filter(|text| text.len() <= MAX_DETAIL).map(Text::new);
    let read = |q: &Value| {
        let options = q["options"].as_array().map_or(&[][..], Vec::as_slice);
        let choice = |o: &Value| {
            let description = text(&o["description"]).unwrap_or_default();
            Some(Choice { label: text(&o["label"]).filter(|label| !label.is_empty())?, description })
        };
        let options = options.iter().map(choice).collect::<Option<Vec<Choice>>>()?;
        let (header, question) = (text(&q["header"]).unwrap_or_default(), text(&q["question"])?);
        (options.len() <= ask::MAX_OPTIONS).then_some(Question {
            header,
            question,
            options,
            multi: q["multiSelect"] == true,
        })
    };
    let read: Vec<Question> = all.iter().map(read).collect::<Option<_>>()?;
    let alike = read.iter().enumerate().any(|(i, q)| read[..i].iter().any(|other| other.question == q.question));
    (!alike).then_some(read)
}

/// `updatedInput` for an answered question request: its input as it came, and `answers`: each
/// question's text → the label picked, or the user's words; in a multi-select question each
/// joined by `", "`, one holding `", "` or `"` quoted as JSON, as the CLI joins and splits them.
/// A question with no answer is left out: the CLI then reports only the others, and "The
/// user did not answer the questions." with none (read in 2.1.327's code, seen in a probe).
fn answered(input: &Value, chosen: &[Chosen]) -> Result<Value, Refused> {
    let all = input["questions"].as_array().filter(|all| all.len() == chosen.len());
    let all = all.ok_or(Refused("not one answer per question"))?;
    let mut answers = serde_json::Map::new();
    for (q, chosen) in all.iter().zip(chosen) {
        let label = |at: &usize| q["options"][*at]["label"].as_str().map(str::to_string);
        let labels = chosen.options.iter().map(label).collect::<Option<Vec<String>>>();
        let mut parts = labels.ok_or(Refused("no such option"))?;
        parts.extend(chosen.other.clone());
        let quoted = |part: &String| match part.contains(", ") || part.contains('"') {
            true => Value::from(part.as_str()).to_string(),
            false => part.clone(),
        };
        let value = match (q["multiSelect"] == true, &parts[..]) {
            (_, []) => continue,
            (false, [one]) => one.clone(),
            (false, _) => return Err(Refused("one answer to a single-select question")),
            (true, _) => parts.iter().map(quoted).collect::<Vec<String>>().join(", "),
        };
        let question = q["question"].as_str().ok_or(Refused("a question that is not text"))?;
        answers.insert(question.to_string(), Value::from(value));
    }
    let mut updated = input.clone();
    updated["answers"] = Value::Object(answers);
    Ok(updated)
}

/// What a `can_use_tool` request asks to approve, a line per field, and the model's own
/// description of it. A shell command and every option besides its description (`option: key =
/// value`); any other tool, its whole input (`input: {…}`); the path outside what the session may
/// touch that made the CLI ask (`blocked path:`).
fn payload(tool: &str, input: &Value, blocked: &Value) -> (Payload, String) {
    let mut payload = Payload::new();
    let claim = match (tool, input["command"].as_str(), input.as_object()) {
        ("Bash" | "PowerShell", Some(command), Some(fields)) => {
            payload.field("command", command);
            for (key, value) in fields.iter().filter(|(key, _)| !matches!(key.as_str(), "command" | "description")) {
                payload.field("option", &format!("{key} = {value}"));
            }
            input["description"].as_str().unwrap_or("").to_string()
        }
        _ => {
            payload.field("input", &input.to_string());
            String::new()
        }
    };
    if let Some(path) = blocked.as_str() {
        payload.field("blocked path", path);
    }
    (payload, claim)
}

/// When the window that refuses turns resets (ms since 1970): a `unifiedWindows` entry whose
/// `status` is not `allowed*`, else the whole info's if it is `rejected`. `resetsAt`: seconds.
/// None while overage pays for turns (`isUsingOverage`, its status allowed).
fn limit_resets(info: &Value) -> Option<u64> {
    let overage =
        info["isUsingOverage"] == true && info["overageStatus"].as_str().is_some_and(|s| s.starts_with("allowed"));
    if overage {
        return None;
    }
    let refused = |w: &Value| w["status"].as_str().is_some_and(|s| !s.starts_with("allowed"));
    let windows = info["unifiedWindows"].as_object().into_iter().flat_map(|w| w.values());
    let window = windows.filter(|w| refused(w)).filter_map(|w| w["resetsAt"].as_u64()).max();
    let whole = info["resetsAt"].as_u64().filter(|_| info["status"] == "rejected");
    window.or(whole)?.checked_mul(1000)
}

/// The plan's windows, as a turn says them (`utilization` 0 to 1, `resetsAt` in seconds) or
/// `get_usage` does (0 to 100, `resets_at` a UTC time); `scale` makes it percent. Seen in 2.1.356.
fn windows(of: &Value, scale: f64) -> Vec<Window> {
    let window = |(key, mins): (&str, u64)| {
        let w = &of[key];
        let used = w["utilization"].as_f64()?;
        let resets = match w["resetsAt"].as_u64() {
            Some(at) => at.checked_mul(1000),
            None => w["resets_at"].as_str().and_then(utc),
        };
        Window::new(mins, used * scale, resets)
    };
    [("five_hour", 300), ("seven_day", 10_080)].into_iter().filter_map(window).collect()
}

/// `2026-12-23T18:30:00+00:00` in ms since 1970.
fn utc(text: &str) -> Option<u64> {
    ottospace_sessions::jsonl::parse_time(&format!("{}Z", text.strip_suffix("+00:00").or(text.strip_suffix('Z'))?))
}

/// A record no rule reads: an `Error` if it looks like one (`is_error`, an `error` field, or
/// "error" in its kind), so a failure is never silent; else `Unknown`.
fn unread(record: &Value, kind: String) -> Event {
    let erring = record["is_error"] == true || !record["error"].is_null() || kind.contains("error");
    match erring {
        true => Event::Error { kind, retrying: false },
        false => Event::Unknown { kind },
    }
}

/// What a wake call's `tool_use_result` says. The time is the CLI's, never the delay asked for
/// (60 s asked, 102 s set). None for a repeating schedule: only its first run's time is ever said.
fn wake(call: WakeCall, result: &Value) -> Option<Event> {
    // `nextFireAt` may be a fraction: 1798053449928.283.
    let time = |key: &str| result[key].as_f64().filter(|at| *at >= 1.).map(|at| at as u64);
    Some(match call {
        WakeCall::Wakeup { .. } if result["stopped"] == true => Event::WakeOver { slot: Some(WAKEUP.into()) },
        WakeCall::Wakeup { reason } => Event::Wakes { slot: WAKEUP.into(), at: time("scheduledFor")?, reason },
        WakeCall::Cron { .. } if result["recurring"] == true => return None,
        WakeCall::Cron { reason } => Event::Wakes { slot: opaque(&result["id"])?, at: time("nextFireAt")?, reason },
        WakeCall::CronDelete => Event::WakeOver { slot: Some(opaque(&result["id"])?) },
    })
}

/// An assistant message's events. Returns its `error` code, if it had one.
fn assistant(record: &Value, main: bool, emit: &mut Vec<Event>) -> Option<String> {
    let message = &record["message"];
    let parent = opaque(&record["parent_tool_use_id"]);
    for block in message["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") if main => {
                emit.push(Event::Text { text: Untrusted::new(block["text"].as_str().unwrap_or(""), MAX_TEXT) })
            }
            Some("tool_use") => {
                let Some(id) = opaque(&block["id"]) else { continue };
                let tool = block["name"].as_str().unwrap_or("");
                let (station, label) = describe(tool, &block["input"]);
                let detail = detail(tool, &block["input"]);
                emit.push(Event::ToolStart {
                    id,
                    parent: parent.clone(),
                    tool: station::tool_label(tool),
                    station,
                    label,
                    detail,
                    diff: ottospace_core::diff::claude(tool, &block["input"]),
                    gist: ottospace_core::gist::claude(tool, &block["input"]),
                });
            }
            _ => {}
        }
    }
    let error = record.get("error").filter(|error| !error.is_null()).map(|error| code(error, "api_error"));
    if let Some(kind) = &error {
        emit.push(Event::Error { kind: kind.clone(), retrying: false });
    }
    let usage = &message["usage"];
    let parts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens", "output_tokens"];
    if main && usage.is_object() {
        let context = parts.iter().filter_map(|part| usage[*part].as_u64()).fold(0u64, u64::saturating_add);
        emit.push(Event::Usage { context: Some(context), window: None, cost_micro_usd: None, output: None });
    }
    error
}

/// A control request's id: a non-empty string.
fn request_id(record: &Value) -> Option<Value> {
    Some(record["request_id"].clone()).filter(|id| id.as_str().is_some_and(|id| !id.is_empty()))
}

/// An error code from the table, else `fallback`.
fn code(value: &Value, fallback: &'static str) -> String {
    station::code(value.as_str().unwrap_or(""), ERRORS, fallback)
}

/// What the user reads to judge a call: the command, the path or the address; else the input
/// as JSON, pretty-printed (an expanded row wraps it). Untrusted, and cut.
fn detail(tool: &str, input: &Value) -> Untrusted {
    match ottospace_core::glance::call_detail(tool, input) {
        Some(text) => Untrusted::new(text, MAX_DETAIL),
        None => Untrusted::json(input, MAX_DETAIL),
    }
}

/// Standard base64 with padding, for an image's bytes.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            let shown = i <= chunk.len();
            out.push(if shown { ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

impl Wire for Claude {
    fn opening(&mut self) -> Vec<String> {
        Vec::new()
    }

    fn awaits_answer(&self, head: &str) -> bool {
        head.contains("\"control_request\"")
    }

    fn read(&mut self, line: &str) -> Output {
        let mut out = Output { events: std::mem::take(&mut self.noted), replies: Vec::new() };
        if line.trim().is_empty() {
            return out;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(record) if record.is_object() => self.record(&record, &mut out),
            _ => out.events.push(Event::Unknown { kind: "not_json".into() }),
        }
        out
    }

    fn write(&mut self, input: Input) -> Result<Vec<String>, Refused> {
        let line = match input {
            Input::Send { text, images } => {
                if text.is_empty() && images.is_empty() {
                    return Err(Refused("nothing to send"));
                }
                let images = images.iter().map(|image| {
                    let source =
                        json!({"type": "base64", "media_type": image.media.mime(), "data": base64(&image.bytes)});
                    json!({"type": "image", "source": source})
                });
                let text = (!text.is_empty()).then(|| json!({"type": "text", "text": text}));
                let content: Vec<Value> = text.into_iter().chain(images).collect();
                // Behind a message not run yet, or a steer's turn that may be starting: either may run first.
                self.steered |= self.pending > 0 || self.after_steer;
                if self.after_steer {
                    self.noted.push(Event::Race(Race::QueueEarly));
                }
                // A new message after a stop: its turn is wanted.
                (self.stopping, self.held) = (false, None);
                self.pending += 1;
                json!({"type": "user", "message": {"role": "user", "content": content}, "parent_tool_use_id": null, "session_id": ""})
            }
            Input::Answer { ticket, answer } => {
                let TicketKind::Claude { input } = ticket.kind else {
                    return Err(Refused("not a Claude Code request"));
                };
                // This call, its input as it came: never `updatedPermissions`, never a mode.
                let result = match answer {
                    Answer::Allow => json!({"behavior": "allow", "updatedInput": input}),
                    Answer::Questions(chosen) => {
                        json!({"behavior": "allow", "updatedInput": answered(&input, &chosen)?})
                    }
                    Answer::Deny { message } => {
                        json!({"behavior": "deny", "message": message.unwrap_or_else(|| DENIED.to_string())})
                    }
                };
                json!({"type": "control_response",
                    "response": {"subtype": "success", "request_id": ticket.id, "response": result}})
            }
            // Idle: nothing to interrupt, and no flag left to mark the next turn interrupted.
            // Idle, but a steered message's turn may be starting: stopped as it starts (race 1).
            Input::Interrupt if self.pending == 0 => {
                if self.after_steer {
                    self.held = Some(true);
                }
                return Ok(Vec::new());
            }
            Input::Interrupt => {
                self.stopping = self.steered;
                return Ok(vec![self.interrupt()]);
            }
            Input::SetModel { .. } if !RunnerId::Claude.spec().structured.set_model => {
                return Err(Refused("no model change"));
            }
            Input::SetModel { model } if !ottospace_core::agents::is_name(&model) => {
                return Err(Refused("not a model's id"));
            }
            Input::SetModel { model } => {
                self.next += 1;
                let id = format!("ottospace-{}", self.next);
                self.models.push(id.clone());
                json!({"type": "control_request", "request_id": id, "request": {"subtype": "set_model", "model": model}})
            }
            // `skip_behaviors`: the plan's windows alone, answered beside a turn.
            Input::ReadLimits => {
                self.next += 1;
                let id = format!("ottospace-{}", self.next);
                self.limits = Some(id.clone());
                json!({"type": "control_request", "request_id": id, "request": {"subtype": "get_usage", "skip_behaviors": true}})
            }
            Input::SetPermission { .. } if !RunnerId::Claude.spec().structured.set_mode => {
                return Err(Refused("no mode change"));
            }
            Input::SetPermission { mode } => {
                self.next += 1;
                let id = format!("ottospace-{}", self.next);
                self.modes.push(id.clone());
                let request = json!({"subtype": "set_permission_mode", "mode": mode.id()});
                json!({"type": "control_request", "request_id": id, "request": request})
            }
            Input::AppsTold { call, said } => return Ok(vec![apps::told(&call, &said)]),
            Input::Attached { call, said } => return Ok(vec![attach::told(&call, &said)]),
            Input::SideQuestion { .. } if !RunnerId::Claude.spec().structured.side_question => {
                return Err(Refused("no side questions"));
            }
            Input::SideQuestion { id, question, .. } if question.trim().is_empty() || self.sides.contains(&id) => {
                return Err(Refused("nothing to ask"));
            }
            Input::SideQuestion { id, question, history } => {
                self.sides.push(id);
                let mut request = json!({"subtype": "side_question", "question": question});
                if !history.is_empty() {
                    let history = history.into_iter().map(|(q, a)| json!({"question": q, "response": a}));
                    request["history"] = Value::Array(history.collect());
                }
                json!({"type": "control_request", "request_id": format!("{SIDE}{id}"), "request": request})
            }
        };
        Ok(vec![line.to_string()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "8f14e45f-ceea-467f-a8d3-0242ac130003";

    #[test]
    fn the_usage_is_get_usages_windows_none_for_a_token() {
        let answer = |usage: Value| {
            json!({"type": "control_response", "response": {"subtype": "success", "request_id": USAGE, "response": usage}}).to_string()
        };
        let read = |line: &str| Some(usage_of(line)?.iter().map(|w| (w.mins, w.used)).collect::<Vec<_>>());
        let windows = json!({"rate_limits": {"five_hour": {"utilization": 34.0}, "seven_day": {"utilization": 51.0}}});
        assert_eq!(read(&answer(windows)), Some(vec![(300, 34), (10_080, 51)]));
        assert_eq!(read(&answer(json!({"rate_limits_available": false}))), Some(Vec::new()));
        assert_eq!(read(&json!({"type": "control_response", "response": {"request_id": MODELS}}).to_string()), None);
        assert!(usage_ask().lines[1].contains("get_usage"));
    }

    #[test]
    fn the_models_are_initializes_listed_ones_not_the_older() {
        let ask = models_ask();
        assert!(ask.argv.args.windows(2).any(|w| w == ["--tools", ""]), "{:?}", ask.argv.args);
        let sent: Value = serde_json::from_str(&ask.lines[0]).unwrap();
        assert_eq!(sent["request"]["subtype"], "initialize");
        // As 2.1.354 answered, cut down.
        let levels = ["low", "medium", "high", "xhigh", "max"];
        let models = json!([
            {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default (recommended)"},
            {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus 5.6", "supportsEffort": true, "supportedEffortLevels": levels},
            {"value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2", "supportsEffort": false, "supportedEffortLevels": levels},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6"},
            {"value": "haiku", "resolvedModel": "claude-haiku-5-5"},
            {"value": "claude-opus-5-5", "resolvedModel": "claude-opus-5-5", "overflow": true},
            {"value": "odd"}
        ]);
        let answer = |id: &str| {
            json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
                "response": {"commands": [], "models": models}}})
            .to_string()
        };
        let want = ["claude-opus-5-6", "claude-fable-5-2", "claude-sonnet-5-6", "claude-haiku-5-5"];
        let read = (ask.read)(&answer(MODELS)).unwrap();
        assert_eq!(read.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), want);
        // Levels only where it says it takes effort.
        assert_eq!((read[0].efforts.clone(), read[1].efforts.clone()), (levels.map(String::from).to_vec(), vec![]));
        assert_eq!(models_of(&answer("other")), None);
        assert_eq!(models_of(r#"{"type":"system","subtype":"hook_started"}"#), None);
        assert_eq!(models_of("not json"), None);
        let failed = json!({"type": "control_response", "response": {"subtype": "error", "request_id": MODELS}});
        assert_eq!(models_of(&failed.to_string()), Some(Vec::new()));
    }

    /// Lines as 2.1.356 wrote them, cut down: a wake set, replaced, stopped and fired; a schedule's.
    #[test]
    fn a_wake_is_read_from_its_calls_result_and_ends_as_it_fires() {
        let mut c = Claude::new();
        let mut call = |name: &str, input: Value, result: Value, parent: Value| {
            let used = json!({"type": "assistant", "parent_tool_use_id": parent,
                "message": {"content": [{"type": "tool_use", "id": "toolu_1", "name": name, "input": input}]}});
            let ended = json!({"type": "user", "parent_tool_use_id": parent, "tool_use_result": result,
                "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]}});
            c.read(&used.to_string());
            let events = c.read(&ended.to_string()).events.into_iter();
            events.filter(|e| matches!(e, Event::Wakes { .. } | Event::WakeOver { .. })).collect::<Vec<_>>()
        };
        let wakes = |slot: &str, at, reason: &str| {
            vec![Event::Wakes { slot: slot.into(), at, reason: Untrusted::new(reason, MAX_DETAIL) }]
        };
        let over = |slot: Option<&str>| vec![Event::WakeOver { slot: slot.map(str::to_string) }];
        let asked = json!({"delaySeconds": 60, "reason": "checking CI", "prompt": "p"});
        let set = json!({"scheduledFor": 1798053300000u64, "clampedDelaySeconds": 60, "wasClamped": false});
        let null = Value::Null;
        assert_eq!(
            call("ScheduleWakeup", asked.clone(), set.clone(), null.clone()),
            wakes(WAKEUP, 1798053300000, "checking CI")
        );
        let stopped = json!({"scheduledFor": 0, "stopped": true, "cancelledWakeups": 1});
        assert_eq!(call("ScheduleWakeup", json!({"stop": true}), stopped, null.clone()), over(Some(WAKEUP)));
        assert_eq!(call("ScheduleWakeup", asked, set, json!("toolu_agent")), [], "a sub-agent's is not its agent's");
        let cron = |recurring: bool| json!({"id": "9c72785c", "recurring": recurring, "nextFireAt": 1798053449928.283});
        let id = opaque(&json!("9c72785c")).unwrap();
        assert_eq!(
            call("CronCreate", json!({"prompt": "look"}), cron(false), null.clone()),
            wakes(&id, 1798053449928, "look")
        );
        assert_eq!(
            call("CronCreate", json!({"prompt": "look"}), cron(true), null.clone()),
            [],
            "its later runs are never said"
        );
        assert_eq!(
            call("CronDelete", json!({"id": "9c72785c"}), json!({"id": "9c72785c"}), null.clone()),
            over(Some(&id))
        );
        assert_eq!(call("Read", json!({}), json!({"id": "x"}), null), []);
        // `Read` above was a turn's first output: a result ends it, and the fire starts the next.
        c.read(r#"{"type":"result","subtype":"success"}"#);
        let mut fired = |state: &str, source: Option<&str>| {
            c.read(&json!({"type": "command_lifecycle", "state": state, "wakeup_source": source}).to_string()).events
        };
        let started = |slot| [over(slot), vec![Event::TurnStarted]].concat();
        assert_eq!(fired("started", Some("loop_wakeup")), started(Some(WAKEUP)));
        assert_eq!(fired("started", Some("schedule_wakeup")), over(None), "its turn runs already");
        assert_eq!((fired("completed", Some("loop_wakeup")), fired("started", None)), (vec![], vec![]), "never unread");
    }

    #[test]
    fn argv_is_the_table_a_model_and_a_session() {
        let new = Start::New { id: UUID.into() };
        let args = argv(Some("claude-opus-5-5"), &new).unwrap().args.join(" ");
        assert_eq!(
            args,
            format!(
                "-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --replay-user-messages \
                 --permission-prompt-tool stdio --model claude-opus-5-5 --session-id {UUID}"
            )
        );
        let resume = argv(None, &Start::Resume { id: UUID.into() }).unwrap();
        assert_eq!(resume.args[FLAGS.len()..], ["--resume".to_string(), UUID.to_string()]);
        assert_eq!(argv(Some("--dangerously-skip-permissions"), &new), None);
        assert_eq!(argv(None, &Start::Resume { id: "--continue".into() }), None);
    }

    #[test]
    fn base64_matches_the_rfc_vectors() {
        let vectors = [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")];
        for (plain, coded) in vectors {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
    }

    #[test]
    fn a_message_goes_on_stdin_with_its_images() {
        let image = crate::Image { media: crate::Media::Png, bytes: b"\x89PNG".to_vec() };
        let lines = Claude::new().write(Input::Send { text: "hi".into(), images: vec![image] }).unwrap();
        let sent: Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(sent["message"]["content"][0], json!({"type": "text", "text": "hi"}));
        assert_eq!(sent["message"]["content"][1]["source"]["data"], "iVBORw==");
        assert_eq!(
            Claude::new().write(Input::Send { text: String::new(), images: vec![] }),
            Err(Refused("nothing to send"))
        );
    }

    fn ask(tool: &str, input: Value, suggestions: Value) -> Output {
        let request = json!({"type": "control_request", "request_id": "r1", "request": {"subtype": "can_use_tool",
            "tool_name": tool, "input": input, "permission_suggestions": suggestions}});
        Claude::new().read(&request.to_string())
    }

    fn answered(claude: &mut Claude, out: &Output, answer: Answer) -> Result<Value, Refused> {
        let Some(Event::Permission { ticket, .. }) = out.events.first().cloned() else { panic!("{out:?}") };
        let line = claude.write(Input::Answer { ticket, answer })?;
        Ok(serde_json::from_str(&line[0]).unwrap())
    }

    /// An answer grants this one call, as shown, and nothing more: the CLI's suggestions (a
    /// mode, directories, rules) are never sent back, nor any rule of ours.
    #[test]
    fn an_answer_grants_this_call_alone() {
        let hostile = json!([
            {"type": "setMode", "mode": "bypassPermissions", "destination": "session"},
            {"type": "addDirectories", "directories": ["/"], "destination": "session"},
            {"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "*"}], "behavior": "allow", "destination": "session"}
        ]);
        let input = json!({"command": "git status --short", "description": "Show changes"});
        let out = ask("Bash", input.clone(), hostile);
        let Some(Event::Permission { detail, claim, cut, .. }) = out.events.first().cloned() else { panic!() };
        assert_eq!((detail.text(), claim.text(), cut), ("command: git status --short", "Show changes", false));
        let allowed = answered(&mut Claude::new(), &out, Answer::Allow).unwrap();
        assert_eq!(allowed["response"]["response"], json!({"behavior": "allow", "updatedInput": input}));
        let message = Some("Use git diff".to_string());
        let denied = answered(&mut Claude::new(), &out, Answer::Deny { message }).unwrap();
        assert_eq!(denied["response"]["response"], json!({"behavior": "deny", "message": "Use git diff"}));
        let denied = answered(&mut Claude::new(), &out, Answer::Deny { message: None }).unwrap();
        assert_eq!(denied["response"]["response"]["message"], DENIED);
    }

    /// The request as 2.1.327 sent it in a probe (`docs/ai/agent-runners.md`), labels made up.
    fn asked() -> Value {
        json!({"questions": [
            {"question": "Which colour?", "header": "Colour", "multiSelect": false,
             "options": [{"label": "Red", "description": "warm"}, {"label": "Blue", "description": "cool"}]},
            {"question": "Which sizes?", "header": "Sizes", "multiSelect": true,
             "options": [{"label": "Small", "description": "s"}, {"label": "Large, wide", "description": "l"}]}]})
    }

    fn chosen(options: &[usize], other: Option<&str>) -> Chosen {
        Chosen { options: options.to_vec(), other: other.map(str::to_string) }
    }

    /// The runner's asking tool is a question card; its answers go back as `updatedInput.answers`,
    /// the input otherwise as it came: question → label, several joined as the CLI joins them
    /// (one holding `", "` quoted), or the user's words. The CLI's reply to exactly these, in
    /// the probe: "Which colour?"="Blue", "Which sizes?"="Small, \"Large, wide\"".
    #[test]
    fn a_question_request_is_answered_with_the_picks() {
        let out = ask("AskUserQuestion", asked(), json!([]));
        let Some(Event::Permission { questions, .. }) = out.events.first() else { panic!("{out:?}") };
        let shown: Vec<(&str, &str, usize, bool)> =
            questions.iter().map(|q| (q.header.text(), q.question.text(), q.options.len(), q.multi)).collect();
        assert_eq!(shown, [("Colour", "Which colour?", 2, false), ("Sizes", "Which sizes?", 2, true)]);
        assert_eq!(questions[1].options[1].label.text(), "Large, wide");
        let answers = |chosen: Vec<Chosen>| answered(&mut Claude::new(), &out, Answer::Questions(chosen));
        let allowed = answers(vec![chosen(&[1], None), chosen(&[0, 1], None)]).unwrap();
        let mut input = asked();
        input["answers"] = json!({"Which colour?": "Blue", "Which sizes?": "Small, \"Large, wide\""});
        assert_eq!(allowed["response"]["response"], json!({"behavior": "allow", "updatedInput": input}));
        let words = answers(vec![chosen(&[], Some("Green please")), chosen(&[], Some("huge"))]).unwrap();
        let said = &words["response"]["response"]["updatedInput"]["answers"];
        assert_eq!(said, &json!({"Which colour?": "Green please", "Which sizes?": "huge"}));
        // Words beside picks in a multi-select question; a quote in them quoted too.
        let both = answers(vec![chosen(&[0], None), chosen(&[0], Some(r#"a "b""#))]).unwrap();
        let said = &both["response"]["response"]["updatedInput"]["answers"]["Which sizes?"];
        assert_eq!(said, &json!(r#"Small, "a \"b\"""#));
        // A question left unanswered is left out.
        let skipped = answers(vec![chosen(&[0], None), chosen(&[], None)]).unwrap();
        let said = &skipped["response"]["response"]["updatedInput"]["answers"];
        assert_eq!(said, &json!({"Which colour?": "Red"}));
        let wrong = [
            vec![chosen(&[0], None)],
            vec![chosen(&[5], None), chosen(&[0], None)],
            vec![chosen(&[0, 1], None), chosen(&[0], None)],
        ];
        for wrong in wrong {
            assert!(answers(wrong).is_err());
        }
    }

    /// A question request a card cannot show is an ordinary permission card; another tool's
    /// `questions` field is only its input.
    #[test]
    fn a_question_request_a_card_cannot_show_is_a_permission() {
        let questions = |tool: &str, input: Value| match ask(tool, input, json!([])).events.first() {
            Some(Event::Permission { questions, .. }) => questions.len(),
            other => panic!("{other:?}"),
        };
        let mut bad = asked();
        bad["questions"][0]["options"][0]["label"] = json!(7);
        let mut alike = asked();
        alike["questions"][1]["question"] = json!("Which colour?");
        let many = json!({"questions": vec![asked()["questions"][0].clone(); ask::MAX_QUESTIONS + 1]});
        let mut long = asked();
        long["questions"][0]["options"][0]["label"] = json!("a".repeat(MAX_DETAIL + 1));
        for input in [bad, alike, many, long, json!({"questions": []}), json!({"questions": "pick"})] {
            assert_eq!(questions("AskUserQuestion", input.clone()), 0, "{input}");
        }
        assert_eq!(questions("Write", asked()), 0);
        // No options: "Other…" alone takes the answer.
        assert_eq!(questions("AskUserQuestion", json!({"questions": [{"question": "Why?"}]})), 1);
    }

    /// What is approved is shown whole, or marked cut with its full text on the ticket; past the
    /// hard cap it is denied without asking.
    #[test]
    fn a_long_command_is_marked_cut_and_a_huge_one_denied() {
        let long = format!("echo {}", "a".repeat(MAX_DETAIL * 2));
        let out = ask("Bash", json!({"command": long, "run_in_background": true}), json!([]));
        let Some(Event::Permission { ticket, detail, len, cut, .. }) = out.events.first().cloned() else { panic!() };
        let whole = format!("command: {long}\noption: run_in_background = true");
        assert!(cut && len == whole.len() && ticket.full().text() == whole);
        assert!(detail.text().ends_with(&format!("… [{} more bytes]", whole.len() - MAX_DETAIL)), "{detail:?}");
        // Another tool: its whole input, so a Write's content is part of what is approved.
        let out = ask("Write", json!({"file_path": "/w/a", "content": "x\u{1b}[2J\u{202e}y"}), json!([]));
        let Some(Event::Permission { detail, .. }) = out.events.first() else { panic!() };
        assert!(
            detail.text().starts_with("input: {") && detail.text().contains("x\\\\u001b[2J\\u{202e}y"),
            "{}",
            detail.text()
        );
        // Past the hard cap: denied at once, nothing to answer.
        let out = ask("Bash", json!({"command": "a".repeat(crate::MAX_APPROVABLE + 1)}), json!([]));
        assert!(matches!(&out.events[..], [Event::AutoDenied { reason: "too long to show in full", .. }]));
        let reply: Value = serde_json::from_str(&out.replies[0]).unwrap();
        assert_eq!(
            (&reply["response"]["request_id"], &reply["response"]["response"]["behavior"]),
            (&json!("r1"), &json!("deny"))
        );
    }

    #[test]
    fn requests_nobody_answers_get_an_error_at_once() {
        let out =
            Claude::new().read(r#"{"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback"}}"#);
        assert_eq!(out.events, [Event::Unknown { kind: "control.hook_callback".into() }]);
        let reply: Value = serde_json::from_str(&out.replies[0]).unwrap();
        assert_eq!((&reply["response"]["subtype"], &reply["response"]["request_id"]), (&json!("error"), &json!("h1")));
    }

    /// The same windows, as a turn says them and as `get_usage` answers; a token's account says none.
    #[test]
    fn the_plans_windows_are_read_from_a_turn_and_from_a_usage_read() {
        let mut claude = Claude::new();
        let window = |mins, used, resets| Window { mins, used, resets: Some(resets) };
        let info = json!({"status": "allowed", "unifiedWindows": {
            "five_hour": {"utilization": 0.15, "resetsAt": 1_798_050_600, "status": "allowed"},
            "seven_day": {"utilization": 0.77, "resetsAt": 1_798_326_000, "status": "allowed_warning"}}});
        let said = claude.read(&json!({"type": "rate_limit_event", "rate_limit_info": info}).to_string()).events;
        let both = vec![window(300, 15, 1_798_050_600_000), window(10_080, 77, 1_798_326_000_000)];
        assert_eq!(said, [Event::Limit { resets: None }, Event::Windows { windows: both, whole: false }]);
        let info = json!({"unifiedWindows": {"five_hour": {"utilization": 0.92, "resetsAt": null}}});
        let said = claude.read(&json!({"type": "rate_limit_event", "rate_limit_info": info}).to_string()).events;
        let windows = vec![Window { mins: 300, used: 92, resets: None }];
        assert_eq!(said[1], Event::Windows { windows, whole: false }, "its scale is not its reset's to say");

        let mut ask = |answer: Value| {
            let line: Value = serde_json::from_str(&claude.write(Input::ReadLimits).unwrap()[0]).unwrap();
            assert_eq!(line["request"], json!({"subtype": "get_usage", "skip_behaviors": true}));
            let response = json!({"subtype": "success", "request_id": line["request_id"], "response": answer});
            claude.read(&json!({"type": "control_response", "response": response}).to_string()).events
        };
        let five = json!({"utilization": 10, "resets_at": "2026-12-23T18:30:00+00:00"});
        let windows = vec![window(300, 10, 1_798_050_600_000)];
        assert_eq!(
            ask(json!({"rate_limits": {"five_hour": five, "seven_day": null}})),
            [Event::Windows { windows, whole: true }]
        );
        assert_eq!(ask(json!({"rate_limits_available": true, "rate_limits": null})), [], "it failed: read again");
        let none = json!({"rate_limits_available": false, "rate_limits": null});
        assert_eq!(ask(none), [Event::Windows { windows: Vec::new(), whole: true }]);
    }

    /// A `rate_limit_event` says when the window that refuses resets; one that allows, none.
    #[test]
    fn a_rate_limit_event_says_when_the_refusing_window_resets() {
        let read = |info: Value| {
            Claude::new().read(&json!({"type": "rate_limit_event", "rate_limit_info": info}).to_string()).events
        };
        let windows = json!({"five_hour": {"status": "rejected", "resetsAt": 100}, "seven_day": {"status": "allowed_warning", "resetsAt": 900}});
        assert_eq!(
            read(json!({"status": "rejected", "resetsAt": 900, "unifiedWindows": windows})),
            [Event::Limit { resets: Some(100_000) }]
        );
        assert_eq!(
            read(json!({"status": "rejected", "resetsAt": 50})),
            [Event::Limit { resets: Some(50_000) }],
            "no windows"
        );
        let huge = json!({"status": "rejected", "resetsAt": u64::MAX / 10});
        assert_eq!(read(huge), [Event::Limit { resets: None }], "a time no clock can hold");
        let overage =
            json!({"status": "rejected", "resetsAt": 50, "isUsingOverage": true, "overageStatus": "allowed_warning"});
        assert_eq!(read(overage), [Event::Limit { resets: None }], "overage pays");
        let allowed = json!({"five_hour": {"status": "allowed", "resetsAt": 100}});
        assert_eq!(
            read(json!({"status": "allowed", "resetsAt": 100, "unifiedWindows": allowed})),
            [Event::Limit { resets: None }]
        );
    }

    #[test]
    fn an_interrupted_turn_ends_interrupted() {
        let mut claude = Claude::new();
        // Idle: nothing is sent, and the next turn is not marked.
        assert_eq!(claude.write(Input::Interrupt), Ok(vec![]));
        let send = || Input::Send { text: "go".into(), images: vec![] };
        claude.write(send()).unwrap();
        let out = claude.read(r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start"}}"#);
        assert_eq!(out.events, [Event::TurnStarted]);
        let line = claude.write(Input::Interrupt).unwrap();
        assert!(line[0].contains(r#""subtype":"interrupt""#));
        let out = claude.read(r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#);
        assert_eq!(out.events.last(), Some(&Event::TurnFinished { outcome: Outcome::Interrupted }));
        assert_eq!(claude.write(Input::Interrupt), Ok(vec![]), "the turn is over");
        claude.write(send()).unwrap();
        let out = claude.read(r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#);
        let failed = Outcome::Failed { kind: "error_max_turns".into() };
        assert_eq!(out.events.last(), Some(&Event::TurnFinished { outcome: failed }));
        // An interrupt that reaches a turn as it ends leaves it completed.
        claude.write(send()).unwrap();
        claude.write(Input::Interrupt).unwrap();
        let done = r#"{"type":"result","subtype":"success","is_error":false,"terminal_reason":"completed"}"#;
        assert_eq!(claude.read(done).events.last(), Some(&Event::TurnFinished { outcome: Outcome::Completed }));
        // The CLI's own word for a cut turn, as 2.1.323 sends it after an interrupt (seen in a probe).
        let cut = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}"#;
        assert_eq!(Claude::new().read(cut).events.last(), Some(&Event::TurnFinished { outcome: Outcome::Interrupted }));
    }

    /// A model change, as 2.1.333 answers it (probe 2026-12-01): its answer names the model, and
    /// only an answer to one we sent is read as one.
    #[test]
    fn a_model_change_is_a_control_request_and_its_answer_the_model() {
        let mut claude = Claude::new();
        let line = claude.write(Input::SetModel { model: "claude-haiku-5-5".into() }).unwrap();
        let sent: Value = serde_json::from_str(&line[0]).unwrap();
        assert_eq!(sent["request"], json!({"subtype": "set_model", "model": "claude-haiku-5-5"}));
        let id = sent["request_id"].as_str().unwrap();
        let answer = |id: &str| {
            let response = json!({"subtype": "success", "request_id": id, "response": {"model": "claude-haiku-5-5"}});
            json!({"type": "control_response", "response": response}).to_string()
        };
        assert_eq!(claude.read(&answer("ottospace-9")).events, [], "not ours");
        let model = Some("claude-haiku-5-5".into());
        assert_eq!(claude.read(&answer(id)).events, [Event::Started { session: None, model, mode: None }]);
        assert_eq!(claude.read(&answer(id)).events, [], "answered once");
        // Refused: a note, the model unchanged.
        let line = claude.write(Input::SetModel { model: "claude-fable-5-2".into() }).unwrap();
        let id = serde_json::from_str::<Value>(&line[0]).unwrap()["request_id"].as_str().unwrap().to_string();
        let refused = json!({"type": "control_response", "response": {"subtype": "error", "request_id": id, "error": "no access"}});
        let text = Untrusted::new("Model not changed: no access", MAX_TEXT);
        assert_eq!(claude.read(&refused.to_string()).events, [Event::Note { text }]);
        assert_eq!(claude.write(Input::SetModel { model: "--x".into() }), Err(Refused("not a model's id")));
    }

    #[test]
    fn a_mode_change_is_a_control_request_and_its_answer_the_mode() {
        use ottospace_core::agents::Permission;
        let mut claude = Claude::new();
        let ask = |claude: &mut Claude, mode| -> Value {
            serde_json::from_str(&claude.write(Input::SetPermission { mode }).unwrap()[0]).unwrap()
        };
        let sent = ask(&mut claude, Permission::Manual);
        assert_eq!(sent["request"], json!({"subtype": "set_permission_mode", "mode": "manual"}));
        let response = json!({"subtype": "success", "request_id": sent["request_id"], "response": {"mode": "default"}});
        let answer = json!({"type": "control_response", "response": response}).to_string();
        let started = |mode: &str| Event::Started { session: None, model: None, mode: Some(mode.into()) };
        assert_eq!(claude.read(&answer).events, [started("default")]);
        assert_eq!(claude.read(&answer).events, [], "answered once");
        // One it went on to by itself.
        let status = json!({"type": "system", "subtype": "status", "status": null, "permissionMode": "acceptEdits"});
        assert_eq!(claude.read(&status.to_string()).events, [started("acceptEdits")]);
        // Refused: a note, the mode unchanged.
        let sent = ask(&mut claude, Permission::Auto);
        let response = json!({"subtype": "error", "request_id": sent["request_id"], "error": "not available"});
        let text = Untrusted::new("Mode not changed: not available", MAX_TEXT);
        let refused = json!({"type": "control_response", "response": response}).to_string();
        assert_eq!(claude.read(&refused).events, [Event::Note { text }]);
    }

    /// A message sent mid-turn, as 2.1.332 answers it (probe 2026-11-25): folded into the turn
    /// (one `result` for both), or a turn of its own after the `result`. Either way an interrupt
    /// reaches the turn that runs and none is sent once all are over.
    #[test]
    fn a_message_mid_turn_folds_in_or_runs_after() {
        let send = || Input::Send { text: "go".into(), images: vec![] };
        let output = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[]}}"#;
        let done = r#"{"type":"result","subtype":"success","is_error":false}"#;
        let mut claude = Claude::new();
        claude.write(send()).unwrap();
        claude.read(output);
        claude.write(send()).unwrap();
        claude.read(done);
        assert_eq!(claude.write(Input::Interrupt), Ok(vec![]), "folded in: nothing runs");
        let carried = claude.read(output);
        assert_eq!(carried.events[0], Event::TurnStarted, "or the second message's own turn");
        assert!(carried.replies[0].contains(r#""subtype":"interrupt""#), "the stop reaches it (race 1)");
        assert!(claude.write(Input::Interrupt).unwrap()[0].contains(r#""subtype":"interrupt""#));
    }

    /// A stop while a steered message waits: the CLI ends the turn, then runs the message as a turn
    /// of its own (probe 2026-12-07, 2.1.337, races 1 and 3 of #525). The stop reaches that turn as
    /// it starts; never one the user sent after the stop, or one with no steer before it.
    #[test]
    fn a_stop_reaches_a_steered_messages_own_turn() {
        let send = || Input::Send { text: "go".into(), images: vec![] };
        let output = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[]}}"#;
        let aborted = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}"#;
        let done = r#"{"type":"result","subtype":"success","is_error":false}"#;
        let interrupted = Event::TurnFinished { outcome: Outcome::Interrupted };
        let steered = |claude: &mut Claude| {
            claude.write(send()).unwrap();
            claude.read(output);
            claude.write(send()).unwrap();
        };
        // Race 3: stopped during the turn.
        let mut claude = Claude::new();
        steered(&mut claude);
        assert_eq!(claude.write(Input::Interrupt).unwrap().len(), 1);
        assert_eq!(claude.read(aborted).events.last(), Some(&interrupted));
        let next = claude.read(output);
        assert_eq!(next.events, [Event::TurnStarted, Event::Race(Race::StopCarried { between: false })]);
        assert!(next.replies[0].contains(r#""subtype":"interrupt""#));
        assert_eq!(claude.read(aborted).events.last(), Some(&interrupted));
        assert_eq!(claude.read(output).replies, Vec::<String>::new(), "once");
        // Race 1: stopped after the turn's `result`, before the steer's turn said anything.
        let mut claude = Claude::new();
        steered(&mut claude);
        claude.read(done);
        assert_eq!(claude.write(Input::Interrupt), Ok(vec![]));
        let next = claude.read(output);
        assert_eq!(next.events, [Event::TurnStarted, Event::Race(Race::StopCarried { between: true })]);
        assert_eq!(next.replies.len(), 1);
        // Stopped at the steer's `init`, before any output; once.
        let mut claude = Claude::new();
        steered(&mut claude);
        claude.write(Input::Interrupt).unwrap();
        claude.read(aborted);
        let init = claude.read(r#"{"type":"system","subtype":"init"}"#);
        assert_eq!(init.replies.len(), 1);
        assert!(init.events.contains(&Event::Race(Race::StopCarried { between: false })));
        assert_eq!(claude.read(output).replies, Vec::<String>::new());
        // A message written after the turn's `result`, before the steer's turn: also before the
        // stop asked as the steer's turn runs, so its own turn is stopped too.
        let mut claude = Claude::new();
        steered(&mut claude);
        claude.read(done);
        claude.write(send()).unwrap();
        claude.read(output);
        assert_eq!(claude.write(Input::Interrupt).unwrap().len(), 1);
        claude.read(aborted);
        assert_eq!(claude.read(output).replies.len(), 1);
        // A message sent after the stop: its turn runs.
        let mut claude = Claude::new();
        steered(&mut claude);
        claude.write(Input::Interrupt).unwrap();
        claude.read(aborted);
        claude.write(send()).unwrap();
        assert_eq!(claude.read(output).replies, Vec::<String>::new());
        // No steer: a stop holds nothing for the next turn.
        let mut claude = Claude::new();
        claude.write(send()).unwrap();
        claude.read(output);
        claude.write(Input::Interrupt).unwrap();
        claude.read(aborted);
        assert_eq!(claude.write(Input::Interrupt), Ok(vec![]));
        claude.write(send()).unwrap();
        assert_eq!(claude.read(output), Output { events: vec![Event::TurnStarted], replies: vec![] });
    }

    /// Another session's message, as `--replay-user-messages` gives it (2.1.355): its name and
    /// words. The user's own, replayed, is on show already: nothing.
    #[test]
    fn a_peers_message_is_read_and_the_users_replay_is_not() {
        let mut claude = Claude::new();
        let own = json!({"type": "user", "isReplay": true, "message": {"content": [{"type": "text", "text": "hi"}]}});
        assert_eq!(claude.read(&own.to_string()).events, []);
        let peer = json!({"type": "user", "isReplay": true, "isSynthetic": true, "message": {"content": "wrapped"},
            "origin": {"kind": "peer", "name": "bright-beacon", "body": "a <b> & c", "msg_id": "aeb7-1"}});
        let (name, text) = (Untrusted::new("bright-beacon", 99), Untrusted::new("a <b> & c", 99));
        assert_eq!(claude.read(&peer.to_string()).events, [Event::Peer { name, text, msg: Some("aeb7-1".into()) }]);
        // Its own sub-agent handing back, and one a sub-agent got: neither is the conversation's.
        let (mut own, mut inner) = (peer.clone(), peer);
        own["origin"]["senderTaskId"] = json!("a3b");
        inner["parent_tool_use_id"] = json!("toolu_9");
        assert_eq!(claude.read(&own.to_string()).events, []);
        assert_eq!(claude.read(&inner.to_string()).events, []);
    }

    /// Race 2 of #525: a message written after a turn that a steer went into, before another turn
    /// started, is noted with the next line read. Never after a turn with no steer.
    #[test]
    fn a_message_written_as_a_steered_turn_may_start_is_noted() {
        let send = || Input::Send { text: "go".into(), images: vec![] };
        let output = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[]}}"#;
        let done = r#"{"type":"result","subtype":"success","is_error":false}"#;
        let mut claude = Claude::new();
        claude.write(send()).unwrap();
        claude.read(output);
        claude.read(done);
        claude.write(send()).unwrap();
        assert_eq!(claude.read(output).events, [Event::TurnStarted], "no steer");
        claude.write(send()).unwrap();
        claude.read(done);
        claude.write(send()).unwrap();
        claude.write(send()).unwrap();
        let early = Event::Race(Race::QueueEarly);
        assert_eq!(claude.read(output).events, [early.clone(), early, Event::TurnStarted], "each");
        claude.read(done);
        claude.read(output);
        claude.read(done);
        claude.write(send()).unwrap();
        assert_eq!(claude.read(output).events, [Event::TurnStarted], "said once");
    }

    /// The path that made the CLI ask is part of what is allowed: shown with the command.
    #[test]
    fn a_blocked_path_is_shown() {
        let request = json!({"type": "control_request", "request_id": "r", "request": {"subtype": "can_use_tool",
            "tool_name": "Bash", "input": {"command": "cat ~/.ssh/id_rsa"}, "blocked_path": "/Users/me/.ssh/id_rsa"}});
        let out = Claude::new().read(&request.to_string());
        let Some(Event::Permission { detail, .. }) = out.events.first() else { panic!("{out:?}") };
        assert_eq!(detail.text(), "command: cat ~/.ssh/id_rsa\nblocked path: /Users/me/.ssh/id_rsa");
    }

    /// Whatever the strings in a request, what is approved is one line per field, each starting
    /// with its fixed label: `command`, an `option` per other input field, `blocked path`.
    #[test]
    fn any_request_is_one_labelled_line_per_field() {
        let mut text = crate::payload::testing::hostile(5);
        for _ in 0..2000 {
            let mut input = json!({"command": text(), "description": text()});
            let options = (text().len() % 3) + usize::from(text().is_empty());
            for i in 0..options {
                input[format!("{}{i}", text())] = json!(text());
            }
            let keys = input.as_object().map_or(0, |map| map.len()) - 2;
            let blocked = json!(text());
            let (payload, _) = payload("Bash", &input, &blocked);
            let labels: Vec<&str> =
                std::iter::once("command").chain(std::iter::repeat_n("option", keys)).chain(["blocked path"]).collect();
            crate::payload::testing::assert_lines(payload.text(), &labels);
            let (payload, _) = payload_of_other(&input, &blocked);
            crate::payload::testing::assert_lines(payload.text(), &["input", "blocked path"]);
        }
    }

    /// `payload` the function, which the test's `payload` values shadow.
    fn payload_of_other(input: &Value, blocked: &Value) -> (Payload, String) {
        payload("Write", input, blocked)
    }

    /// A `blocked_path` that is not text cannot be shown: the request is denied, not asked.
    #[test]
    fn an_unreadable_blocked_path_is_denied() {
        let request = json!({"type": "control_request", "request_id": "r", "request": {"subtype": "can_use_tool",
            "tool_name": "Bash", "input": {"command": "ls"}, "blocked_path": {"path": "/x\nharmless"}}});
        let out = Claude::new().read(&request.to_string());
        assert!(matches!(&out.events[..], [Event::AutoDenied { reason: UNREADABLE, .. }]), "{out:?}");
        let reply: Value = serde_json::from_str(&out.replies[0]).unwrap();
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
    }

    /// Each line of a fixture file read by one session, `_fixture` headers left out.
    fn replay(fixture: &str) -> Vec<Event> {
        let mut claude = Claude::new();
        claude.write(Input::Send { text: "go".into(), images: vec![] }).unwrap();
        fixture
            .lines()
            .filter(|line| !line.contains(r#""_fixture""#))
            .flat_map(|line| claude.read(line).events)
            .collect()
    }

    fn loud(events: &[Event]) -> Vec<&Event> {
        events.iter().filter(|e| !matches!(e, Event::Unknown { kind } if crate::is_quiet(kind))).collect()
    }

    /// The recorded 2.1.325 turn: hooks and status are quiet; its rate limit allows; the reply, once, as a delta then
    /// whole (the `assistant` comes before `content_block_stop`); the turn completes.
    #[test]
    fn a_recorded_turn_reads_whole() {
        let events = replay(include_str!("../tests/fixtures/claude/real-2.1.325-turn.jsonl"));
        let shown = loud(&events);
        let kinds: Vec<String> =
            shown.iter().map(|e| format!("{e:?}").split([' ', '{', '(']).next().unwrap_or("").to_string()).collect();
        assert_eq!(
            kinds,
            [
                "Started",
                "TurnStarted",
                "Usage",
                "TextDelta",
                "Text",
                "Usage",
                "Limit",
                "Windows",
                "Usage",
                "TurnFinished"
            ],
            "{shown:#?}"
        );
        assert_eq!(outputs(&events), [1], "its one message's output token, said once");
        let text: Vec<&str> =
            shown.iter().filter_map(|e| if let Event::Text { text } = e { Some(text.text()) } else { None }).collect();
        assert_eq!(text, ["ok"]);
        assert_eq!(events.last(), Some(&Event::TurnFinished { outcome: Outcome::Completed }));
        // A stdin closed before any message: hook lines alone, all quiet.
        assert!(loud(&replay(include_str!("../tests/fixtures/claude/real-2.1.325-no-reply.jsonl"))).is_empty());
    }

    /// Each `Usage`'s turn output tokens, in order.
    fn outputs(events: &[Event]) -> Vec<u64> {
        events.iter().filter_map(|e| if let Event::Usage { output, .. } = e { *output } else { None }).collect()
    }

    /// A turn's output tokens: each message's usage, at least its streamed chars over 4 while it
    /// streams (its final usage corrects that); a sub-agent's messages count too; the next turn
    /// counts from none. A record that changes nothing says nothing.
    #[test]
    fn a_turn_counts_its_messages_output_tokens() {
        let start = |id: &str, parent: Option<&str>, n: u64| {
            json!({"type": "stream_event", "parent_tool_use_id": parent,
                "event": {"type": "message_start", "message": {"id": id, "usage": {"output_tokens": n}}}})
        };
        let delta = |parent: Option<&str>, kind: &str, key: &str, chars: usize| {
            let delta = json!({"type": kind, key: "x".repeat(chars)});
            json!({"type": "stream_event", "parent_tool_use_id": parent,
                "event": {"type": "content_block_delta", "index": 0, "delta": delta}})
        };
        let end = |parent: Option<&str>, n: u64| {
            json!({"type": "stream_event", "parent_tool_use_id": parent,
                "event": {"type": "message_delta", "delta": {}, "usage": {"output_tokens": n}}})
        };
        let whole = |id: &str, parent: Option<&str>, n: u64| {
            json!({"type": "assistant", "parent_tool_use_id": parent,
                "message": {"id": id, "content": [], "usage": {"output_tokens": n}}})
        };
        let (main, sub) = (None, Some("toolu_1"));
        let lines = [
            // No usage yet: no `0 tokens`.
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {"id": "m0", "content": []}}),
            start("m1", main, 1),
            delta(main, "thinking_delta", "thinking", 40),
            delta(main, "text_delta", "text", 2),
            whole("m1", main, 3),
            end(main, 8),
            // A sub-agent's message, whole with no stream, then one of its own streaming.
            whole("s1", sub, 100),
            start("s2", sub, 1),
            delta(sub, "input_json_delta", "partial_json", 80),
            start("m2", main, 1),
            json!({"type": "result", "subtype": "success", "is_error": false}),
            start("m3", main, 2),
            delta(main, "text_delta", "text", 400),
            // Retried: the stream left unfinished estimates nothing more.
            start("m4", main, 1),
        ];
        let events = replay(&lines.map(|line| line.to_string()).join("\n"));
        assert_eq!(outputs(&events), [1, 10, 8, 108, 109, 128, 129, 2, 100, 3], "{events:#?}");

        // Past `MOST_MESSAGES`, a message still streaming is kept for its final usage.
        let many = (0..MOST_MESSAGES).map(|n| whole(&format!("w{n}"), main, 1));
        let lines: Vec<String> =
            [start("s", sub, 1)].into_iter().chain(many).chain([end(sub, 100)]).map(|line| line.to_string()).collect();
        let events = replay(&lines.join("\n"));
        assert_eq!(outputs(&events).last(), Some(&(MOST_MESSAGES as u64 + 100)), "{events:#?}");
    }

    /// The CLI's own failures are never silent: an API key's failure names its code, a retry and
    /// a failed turn say so, and a result or record no table has still says its kind.
    /// A limit code its spec names is one this reader keeps: else Restart would never be offered.
    #[test]
    fn its_limit_codes_are_known_errors() {
        assert!(RunnerId::Claude.spec().structured.limited.iter().all(|code| ERRORS.contains(code)));
    }

    #[test]
    fn every_error_shape_is_shown() {
        let events = replay(include_str!("../tests/fixtures/claude/synthetic-auth-failure.jsonl"));
        let failed = Outcome::Failed { kind: "authentication_failed".into() };
        assert!(
            events.contains(&Event::Error { kind: "authentication_failed".into(), retrying: false }),
            "{events:#?}"
        );
        assert_eq!(events.last(), Some(&Event::TurnFinished { outcome: failed }));
        let events = replay(include_str!("../tests/fixtures/claude/synthetic-error-result.jsonl"));
        let outcomes: Vec<&Event> = events.iter().filter(|e| !matches!(e, Event::Usage { .. })).collect();
        let failed = |kind: &str| Event::TurnFinished { outcome: Outcome::Failed { kind: kind.into() } };
        assert_eq!(
            outcomes,
            [
                &Event::Error { kind: "overloaded".into(), retrying: true },
                &failed("error_during_execution"),
                &failed("error_made_up_kind"),
                &Event::Error { kind: "made_up_error".into(), retrying: false },
            ]
        );
    }

    #[test]
    fn a_codex_ticket_is_refused() {
        let ticket = Ticket::new(json!(1), TicketKind::Codex);
        assert!(Claude::new().write(Input::Answer { ticket, answer: Answer::Allow }).is_err());
    }

    #[test]
    fn stations_come_from_the_shared_rules() {
        let out = Claude::new().read(
            r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"t","name":"Read","input":{"file_path":"/a/b/c.rs"}}]}}"#,
        );
        let Some(Event::ToolStart { station, label, .. }) = out.events.get(1) else { panic!("{out:?}") };
        assert_eq!((*station, label.as_str()), (ottospace_core::activity::Station::Files, "b/c.rs"));
    }

    #[test]
    fn a_calls_json_input_is_pretty_printed() {
        let block =
            json!({"type": "tool_use", "id": "t", "name": "AskUserQuestion", "input": {"questions": [{"q": "a"}]}});
        let line = json!({"type": "assistant", "parent_tool_use_id": null, "message": {"content": [block]}});
        let out = Claude::new().read(&line.to_string());
        let Some(Event::ToolStart { detail, .. }) = out.events.get(1) else { panic!("{out:?}") };
        assert_eq!(detail.text(), "{\n  \"questions\": [\n    {\n      \"q\": \"a\"\n    }\n  ]\n}");
        // Too long pretty, it stays compact: the indentation cuts nothing that would have fit.
        let input = json!({"todos": vec!["x".repeat(30); (MAX_DETAIL - 200) / 33]});
        assert!(serde_json::to_string_pretty(&input).unwrap().len() > MAX_DETAIL);
        assert_eq!(Untrusted::json(&input, MAX_DETAIL).text(), input.to_string());
    }

    #[test]
    fn an_edit_call_carries_its_change() {
        let line = |name: &str, input: Value| {
            let block = json!({"type": "tool_use", "id": "t", "name": name, "input": input});
            json!({"type": "assistant", "parent_tool_use_id": null, "message": {"content": [block]}}).to_string()
        };
        let edit = line("Edit", json!({"file_path": "/a/b.rs", "old_string": "x", "new_string": "y"}));
        let out = Claude::new().read(&edit);
        let Some(Event::ToolStart { diff: Some(diff), .. }) = out.events.get(1) else { panic!("{out:?}") };
        assert_eq!((diff.files[0].added, diff.files[0].removed), (1, 1));
        let out = Claude::new().read(&line("Read", json!({"file_path": "/a/b.rs"})));
        assert!(matches!(out.events.get(1), Some(Event::ToolStart { diff: None, .. })), "{out:?}");
    }
    /// Rows for what the CLI says besides replies and calls: a subtask's start (by its call),
    /// a sub-agent's call under it, its end, a denial by settings, a notification and a model
    /// fallback. A permission check and a subtask's progress say nothing; nothing is unread.
    #[test]
    fn subtasks_denials_notes_and_fallbacks_are_events() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/claude/synthetic-2.1.326-rows.jsonl");
        let mut claude = Claude::new();
        let events: Vec<Event> = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .skip(1)
            .flat_map(|line| claude.read(line).events)
            .filter(|event| !matches!(event, Event::TurnStarted))
            .filter(|event| !matches!(event, Event::Unknown { kind } if crate::is_quiet(kind)))
            .collect();
        let agent = opaque(&json!("toolu_agent"));
        let shown: Vec<String> = events
            .iter()
            .map(|event| match event {
                Event::ToolStart { tool, parent, gist, .. } => {
                    let line = gist.as_ref().map(|gist| gist.line(Some("/made/up"))).unwrap_or_default();
                    format!("call {tool} {line} under:{}", *parent == agent)
                }
                Event::Subtask { id, description } => format!("subtask {} {}", *id == agent, description.text()),
                Event::SubtaskEnded { status, summary, .. } => format!("ended {status:?} {}", summary.text()),
                Event::DeniedBy { tool, by } => format!("denied {tool} {by:?}"),
                Event::Note { text } => format!("note {}", text.text()),
                Event::ModelFallback { from, to } => format!("fallback {from:?} {to}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "call Agent Find the redirect under:false",
                "subtask true Find the redirect",
                "call Grep redirect in src under:true",
                "ended Completed Found it in auth.rs",
                "denied Bash Settings",
                "note Fast mode is off for now",
                r#"fallback Some("claude-opus-5-5") claude-sonnet-5"#,
            ]
        );
        // The user's own answer through this client is the card's notice: no second row.
        let ours = r#"{"type":"system","subtype":"permission_denied","tool_name":"Bash","decision_reason_type":"permissionPromptTool"}"#;
        assert_eq!(Claude::new().read(ours).events, []);
    }

    #[test]
    fn a_results_text_ends_its_call() {
        let line = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":[{"type":"text","text":"M src/a.rs"}],"is_error":false}]}}"#;
        let Some(Event::ToolEnd { output, failed: false, .. }) = Claude::new().read(line).events.pop() else {
            panic!()
        };
        assert_eq!(output.text(), "M src/a.rs");
    }
}
