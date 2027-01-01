//! Speaks to agent CLIs in their structured modes: starts one, sends it messages and answers,
//! reads its events. Claude Code: `claude -p` with stream-json in and out. Codex: `codex
//! app-server`, JSON-RPC over stdio. Both map into one `Event` stream.
//!
//! The parsers (`claude::Claude`, `codex::Codex`) are pure and total: any line gives events, never a
//! panic. `driver::Driver` runs the process. Everything a model or a tool wrote is `Untrusted`:
//! shown in the drawer, never in the control socket's state. Design: `docs/ai/agent-runners.md`.

pub mod apps;
pub mod attach;
pub mod build;
pub mod claude;
pub mod codex;
pub mod driver;
pub mod lines;
pub mod lookups;
mod mcp;
pub mod payload;
pub mod say;
#[cfg(target_os = "macos")]
pub mod session;
pub mod summarize;
pub mod thread;
pub mod translate;

use std::fmt;
use std::io::{self, Read};
use std::path::Path;
use std::sync::mpsc::Receiver;

use ottospace_core::activity::Station;
use ottospace_core::limits::Window;
use ottospace_core::runner::RunnerId;
use ottospace_core::transcript::Outcome;
use ottospace_core::workers::Access;
use ottospace_core::workers::WorkerId;
use serde_json::Value;

/// Text a model, a tool or the CLI wrote: a reply, a command line, a path, stderr. Shown to the
/// user as text, never as an instruction, never fetched or run. `Debug` prints its length only,
/// so a log or the socket's state cannot carry it by accident.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Untrusted(String);

impl Untrusted {
    /// At most `max` bytes of `text`, cut at a character boundary.
    pub fn new(text: &str, max: usize) -> Self {
        let mut end = text.len().min(max);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Self(text[..end].to_string())
    }

    /// `value` as JSON, pretty-printed (an expanded row wraps it) if that fits in `max` bytes,
    /// else compact: the indentation never cuts what would have fit.
    pub(crate) fn json(value: &Value, max: usize) -> Self {
        let pretty = serde_json::to_string_pretty(value).unwrap_or_default();
        Self::new(&if pretty.len() <= max { pretty } else { value.to_string() }, max)
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// A worker's text as its link carried it (`ottospace-link`), at most `max` bytes.
    pub fn carried(text: &str, max: usize) -> Self {
        Self::new(text, max)
    }
}

impl fmt::Debug for Untrusted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Untrusted({} bytes)", self.0.len())
    }
}

/// The most of one tool call's or permission request's detail kept: a command line, a path.
pub const MAX_DETAIL: usize = ottospace_core::glance::MAX_DETAIL;
/// The most of one message's text kept.
pub const MAX_TEXT: usize = 1 << 20;

/// The longest payload a permission request may have: the most a user can be shown in full.
/// A longer request is denied unseen (`Event::AutoDenied`).
pub const MAX_APPROVABLE: usize = 1 << 20;

/// A permission request, to be answered once. Only a parser makes one, so an answer names a
/// request the CLI really asked. `Debug` shows nothing of it.
#[derive(Clone)]
pub struct Ticket {
    /// The CLI's own request id, echoed back as it came.
    id: Value,
    kind: TicketKind,
    /// Everything the request asks to do, sanitised. At most `MAX_APPROVABLE` bytes.
    full: Untrusted,
    /// The act in another app it asks for (`apps`), if it is one.
    act: Option<apps::Act>,
}

impl Ticket {
    fn new(id: Value, kind: TicketKind) -> Self {
        Self { id, kind, full: Untrusted::default(), act: None }
    }

    /// The whole payload the user approves, when `Event::Permission` said `cut`: a UI shows it
    /// before it offers Allow.
    pub fn full(&self) -> &Untrusted {
        &self.full
    }

    /// The act in another app it asks for: done once, if allowed.
    pub fn act(&self) -> Option<&apps::Act> {
        self.act.as_ref()
    }

    /// A worker's request, relayed (`id`: the main's number for it): the worker checks the answer.
    pub fn relayed(id: u64) -> Self {
        Self::new(Value::from(id), TicketKind::Relayed)
    }

    /// A relayed request's number.
    pub fn relayed_id(&self) -> Option<u64> {
        matches!(self.kind, TicketKind::Relayed).then(|| self.id.as_u64()).flatten()
    }
}

#[derive(Clone)]
enum TicketKind {
    /// Claude's `can_use_tool`: the tool's input, sent back as it came.
    Claude { input: Value },
    /// Codex's command and file-change approvals: the decision is all the answer says.
    Codex,
    /// Codex's async question (an `agentMessage` with `questions`): each question's title and
    /// options, as it asked them. Answered as a message into its turn (`turn/steer`).
    CodexAsk { asked: Vec<(String, Vec<String>)> },
    /// A request the CLI withdrew: equal to the one it closes, answered by nothing.
    Closed,
    /// A worker's request (remote workers): its answer goes back over the link.
    Relayed,
}

impl PartialEq for Ticket {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Ticket")
    }
}

/// The user's answer to a permission request: this one request, as shown, or not. No answer
/// grants more (no "always", no rule, no policy): see "Later: session grants" in the design note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    /// Deny; the agent goes on without it. `message`: the user's words to the agent (Claude
    /// only; Codex's answer carries none).
    Deny {
        message: Option<String>,
    },
    /// A question request's answers, one per question in order (`Event::Permission`'s
    /// `questions`): allowed with them.
    Questions(Vec<ottospace_core::ask::Chosen>),
}

/// An image file's type, read from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Media {
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(Self::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Self::Webp),
            _ => None,
        }
    }

    /// Its width and height, from its header alone (nothing decoded): `None` if they cannot be
    /// read. e.g. a PNG's IHDR, a GIF's screen, a JPEG's first SOF, a WebP's VP8/VP8L/VP8X.
    pub fn size(self, bytes: &[u8]) -> Option<(u32, u32)> {
        let be16 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as u32);
        let le16 = |at: usize| Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as u32);
        let le24 = |at: usize| Some(u32::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?, *bytes.get(at + 2)?, 0]));
        let be32 = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        match self {
            Self::Png => Some((be32(16)?, be32(20)?)),
            Self::Gif => Some((le16(6)?, le16(8)?)),
            Self::Webp => match bytes.get(12..16)? {
                b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
                b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
                b"VP8L" => {
                    let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                    Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
                }
                _ => None,
            },
            // The first start-of-frame marker (not a DHT, JPG or DAC one) holds the size.
            Self::Jpeg => {
                let mut at = 2;
                while at + 9 < bytes.len() {
                    if bytes[at] != 0xff {
                        return None;
                    }
                    let marker = bytes[at + 1];
                    let sof = (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
                    if sof {
                        return Some((be16(at + 7)?, be16(at + 5)?));
                    }
                    at += 2 + be16(at + 2)? as usize;
                }
                None
            }
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

/// An image the user attached: its agent is sent its bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    pub media: Media,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Image({:?}, {} bytes)", self.media, self.bytes.len())
    }
}

/// The largest image attached.
pub const MAX_IMAGE: u64 = 20 << 20;

impl Image {
    /// Reads an image the user picked: a regular file of at most `MAX_IMAGE` bytes whose first
    /// bytes say PNG, JPEG, GIF or WebP.
    pub fn load(path: &Path) -> io::Result<Self> {
        let invalid = |what: &str| io::Error::new(io::ErrorKind::InvalidInput, what.to_string());
        // Checked before opening too: opening a FIFO would wait for a writer.
        if !std::fs::metadata(path)?.is_file() {
            return Err(invalid("not a regular file"));
        }
        let file = std::fs::File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_IMAGE {
            return Err(invalid("not a regular file of at most 20 MB"));
        }
        let mut bytes = Vec::new();
        file.take(MAX_IMAGE + 1).read_to_end(&mut bytes)?;
        let media = Media::sniff(&bytes).ok_or_else(|| invalid("not a PNG, JPEG, GIF or WebP image"))?;
        Ok(Self { media, bytes })
    }
}

/// What goes into a runner.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A user message: text and images. Sent on stdin, never in argv.
    Send {
        text: String,
        images: Vec<Image>,
    },
    Answer {
        ticket: Ticket,
        answer: Answer,
    },
    /// End the current turn. The session goes on.
    Interrupt,
    /// Go on with another model, from its next model call (`RunnerSpec::structured.set_model`).
    SetModel {
        model: String,
    },
    /// Ask for the account's usage windows, with no turn: answered by `Event::Windows`.
    ReadLimits,
    /// Go on in another permission mode, from now (`RunnerSpec::structured.set_mode`).
    SetPermission {
        mode: ottospace_core::agents::Permission,
    },
    /// The answer to `Event::Attach` or `Event::Query`, or why not.
    Attached {
        call: attach::Call,
        said: Result<String, String>,
    },
    /// The answer to `Event::Apps`, or why there is none.
    AppsTold {
        call: apps::Call,
        said: Result<apps::Said, String>,
    },
    /// A side question ("btw", `RunnerSpec::structured.side_question`): answered from the
    /// session's context with no tools, never written to it. `history`: the earlier questions
    /// and answers of the same side thread, in order. `id` pairs it with its `Side*` events.
    SideQuestion {
        id: u64,
        question: String,
        history: Vec<(String, String)>,
    },
}

/// What comes out of a runner. Ids are opaque (a hash), good only to pair a start with its end.
/// `tool`, `label`, `kind`, `model` and `session` follow `docs/ai/sessions.md`'s label rules: may
/// reach the socket. Everything `Untrusted` is for the drawer alone.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The session is known. `session` is a UUID, `model` a name; else `None`. `mode`: the
    /// permission mode the CLI runs in (Claude's `permissionMode`), a name, the user's own.
    Started {
        session: Option<String>,
        model: Option<String>,
        mode: Option<String>,
    },
    TurnStarted,
    /// More of the reply being written.
    TextDelta {
        text: Untrusted,
    },
    /// A reply block, whole: it replaces what the deltas since the last `Text` built.
    Text {
        text: Untrusted,
    },
    /// `parent`: the sub-agent call this call runs under. `diff`: an edit's change, from its input.
    /// `gist`: what its row shows (`ottospace_core::gist`).
    ToolStart {
        id: String,
        parent: Option<String>,
        tool: String,
        station: Station,
        label: String,
        detail: Untrusted,
        diff: Option<ottospace_core::diff::Diff>,
        gist: Option<ottospace_core::gist::Gist>,
    },
    /// `output`: the result's text, at most `gist::MAX_OUTPUT` bytes.
    ToolEnd {
        id: String,
        failed: bool,
        output: Untrusted,
    },
    /// A sub-agent or background task started. `id`: the call that started it, if named.
    Subtask {
        id: Option<String>,
        description: Untrusted,
    },
    /// A sub-agent or background task ended: how, and its summary. `id`: the call that started it.
    SubtaskEnded {
        id: Option<String>,
        status: ottospace_core::transcript::Status,
        summary: Untrusted,
    },
    /// The agent will be woken at `at` (ms since 1970), in place of any wake of the same `slot`
    /// (`"wakeup"`, or a schedule's id). `reason`: its words.
    Wakes {
        slot: String,
        at: u64,
        reason: Untrusted,
    },
    /// That wake was cancelled, or fired. `None`: a schedule fired, which one not said.
    WakeOver {
        slot: Option<String>,
    },
    /// The CLI's own notification: its text.
    Note {
        text: Untrusted,
    },
    /// Another session's message, by the CLI's own tool: the name that session goes by, its words.
    Peer {
        name: Untrusted,
        text: Untrusted,
        /// The CLI's id for it, in its sender's session file too.
        msg: Option<String>,
    },
    /// A call the CLI denied without asking. `tool` a label, `by` from a fixed table.
    DeniedBy {
        tool: String,
        by: ottospace_core::transcript::By,
    },
    /// The CLI went on with another model. Both names, else `None`.
    ModelFallback {
        from: Option<String>,
        to: String,
    },
    /// The CLI waits for the user. Only `Origin::User` answers it. `detail` is what is approved,
    /// from the request's payload: whole, or when `cut`, its first `MAX_DETAIL` bytes and
    /// `… [N more bytes]` (`len`: the whole payload's bytes; `ticket.full()` has all of it).
    /// `claim` is the model's own description of why: secondary, never what is approved.
    /// `questions`: the agent asks the user (`RunnerSpec::structured.asks`), answered by
    /// `Answer::Questions`; else empty.
    Permission {
        ticket: Ticket,
        tool: String,
        station: Station,
        label: String,
        detail: Untrusted,
        len: usize,
        cut: bool,
        claim: Untrusted,
        questions: Vec<ottospace_core::ask::Question>,
    },
    /// A request denied without asking (`reason`, fixed words): too long to show, nothing to
    /// show, or Allow would grant more than this one action. `detail` as in `Permission`.
    AutoDenied {
        tool: String,
        label: String,
        reason: &'static str,
        detail: Untrusted,
    },
    /// A worker's job attaches a file (`confined`'s `tools`): answered by `Input::Attached`.
    Attach {
        call: attach::Call,
        file: attach::Attach,
    },
    /// A worker's job reads other apps' windows (`Tools::apps`): answered by `Input::AppsTold`.
    Apps {
        call: apps::Call,
        ask: apps::Ask,
    },
    /// A worker's job asks something of its main (`confined`'s `tools`): answered by `Input::Attached`.
    Query {
        call: attach::Call,
        query: attach::Query,
    },
    /// The CLI no longer waits for that answer.
    PermissionClosed {
        ticket: Ticket,
    },
    /// Tokens in the context now, the context window, the session's cost so far and the running
    /// turn's output tokens so far (sub-agents' too), when known.
    Usage {
        context: Option<u64>,
        window: Option<u64>,
        cost_micro_usd: Option<u64>,
        output: Option<u64>,
    },
    Compaction,
    /// The account's usage, read again: `resets` is when the window that refuses turns resets (ms
    /// since 1970); `None`: none refuses. Claude's `rate_limit_event`, Codex's `account/rateLimits/updated`.
    Limit {
        resets: Option<u64>,
    },
    /// The account's usage windows as last read. Whole and empty: asked (`Input::ReadLimits`), it
    /// cannot say; a read that failed says nothing.
    Windows {
        windows: Vec<Window>,
        /// All its plan has; else those a turn said, the others as they were.
        whole: bool,
    },
    TurnFinished {
        outcome: Outcome,
    },
    /// The CLI took side question `id` (`Input::SideQuestion`) and is working on it.
    SideStarted {
        id: u64,
    },
    /// Its answer. `synthetic`: the CLI's own words (an API error, say), not the model's.
    SideAnswer {
        id: u64,
        text: Untrusted,
        synthetic: bool,
    },
    /// The CLI refused it or its answer could not be read.
    SideFailed {
        id: u64,
    },
    /// `kind` from a table. `retrying`: the CLI tries again by itself.
    Error {
        kind: String,
        retrying: bool,
    },
    /// A steering timing race met (#525), for the event log alone.
    Race(Race),
    /// A record no rule reads: its type if it is a name, else `unknown`.
    Unknown {
        kind: String,
    },
    /// The process ended: its exit code, or the signal that ended it. `stderr`: its last few KB.
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
        stderr: Untrusted,
    },
}

/// `Unknown` kinds the runners send that are known and read on purpose by nothing: status lines
/// (`docs/ai/agent-runners.md`, "Lines no rule reads"); and the user's hooks, by
/// `is_quiet`. Every other `Unknown` is a line not understood: a row in the chat, and logged.
const QUIET: &[&str] = &[
    "system.status",
    // A subtask's progress and changes: its start and end are rows.
    "system.task_progress",
    "system.task_updated",
    "system.task_summary",
    "system.background_tasks_changed",
    // The session's own bookkeeping.
    "system.session_state_changed",
    "system.session_title_changed",
    "system.session_metadata",
    "system.post_turn_summary",
    // A call still runs, said each 30 s: its row counts the time itself.
    "tool_progress",
    "thread.status.changed",
    "account.updated",
    "remoteControl.status.changed",
    "thread.name.updated",
    "thread.settings.updated",
    // Codex's pieces of an item, which comes whole (`item/completed`), and its hooks.
    "item.commandExecution.outputDelta",
    "item.fileChange.outputDelta",
    "item.mcpToolCall.progress",
    "item.plan.delta",
    "item.reasoning.textDelta",
    "item.reasoning.summaryTextDelta",
    "item.reasoning.summaryPartAdded",
    "hook.completed",
];

/// Quiet kinds that say the runner did or noticed something, and the words for it: counted on the
/// chat's Runner activity row. A hook's start alone, its other lines are the same hook's; Claude's
/// is the core's own event (`transcript::Event::Hook`).
const ACTIVITY: &[(&str, &str)] = &[
    ("system.vcs_state_changed", "Git state changed"),
    ("system.permission_check_status", "Permission checked"),
    ("system.thinking_tokens", "Thought"),
    ("hook.started", "Hook ran"),
    ("turn.plan.updated", "Plan updated"),
    ("turn.diff.updated", "Diff updated"),
    ("mcpServer.startupStatus.updated", "MCP server status changed"),
    ("skills.changed", "Skills changed"),
];

/// What the runner did, by an `Unknown` kind: `Git state changed`. `None`: not one of `ACTIVITY`.
pub fn activity(kind: &str) -> Option<&'static str> {
    ACTIVITY.iter().find(|(of, _)| *of == kind).map(|(_, words)| *words)
}

/// True if an `Unknown` kind is no row of its own on purpose: one of `QUIET` or `ACTIVITY`, or any
/// `system` line of the user's hooks (`system.hook_started`, `system.hook_progress`, a new `hook_*`).
pub fn is_quiet(kind: &str) -> bool {
    QUIET.contains(&kind) || activity(kind).is_some() || kind.starts_with("system.hook_")
}

/// Why an input was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused(pub &'static str);

/// A steering timing race (#525). Names only: logged, never shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Race {
    /// A stop asked before a steered message's turn started reached that turn as it started.
    /// `between`: asked after the turn before it ended (race 1), else during it (race 3).
    StopCarried { between: bool },
    /// A message written while a steered message's turn may still be starting (race 2): the CLI
    /// may fold it in. Also after a steer folded into its turn, when no turn follows.
    QueueEarly,
}

/// What one line of output gave: events, and lines the protocol must write back at once.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub events: Vec<Event>,
    pub replies: Vec<String>,
}

/// One runner's wire protocol. Pure: lines in, lines and events out.
pub trait Wire: Send + 'static {
    /// Lines to write as soon as the process runs.
    fn opening(&mut self) -> Vec<String>;
    /// One line of the process's stdout, without its newline.
    fn read(&mut self, line: &str) -> Output;
    /// Lines that carry `input` to the process. May be none yet (queued until the session is ready).
    fn write(&mut self, input: Input) -> Result<Vec<String>, Refused>;
    /// True if a line too long to read, of which `head` is the start, may be a request the CLI
    /// waits on: the driver then ends the session rather than leave it waiting.
    fn awaits_answer(&self, head: &str) -> bool;
}

/// A running agent CLI: what the shell talks to. `driver::Driver` runs one here; a worker's job
/// will be another (`docs/ai/remote-workers/plan.md` §1). Dropped, it ends its CLI: the shell's
/// quit relies on that. A worker's asks it to stop if the link is up, else its lease ends it.
pub trait Process {
    fn send(&self, input: Input) -> io::Result<()>;
    /// Events, in order, ending with `Exited`.
    fn events(&self) -> &Receiver<Event>;
    /// Closes stdin: the CLI ends its session and exits.
    fn stop(&mut self);
    fn kill(&mut self) -> io::Result<()>;
    /// True once the CLI has exited: maybe before `Exited`, which waits for the end of its output.
    /// True ends its pass, so it must become true once the CLI is gone or out of reach.
    fn reaped(&self) -> bool;
    /// Where it runs, as `Task::machine` says it: `None`, this machine; else a paired worker.
    fn machine(&self) -> Option<WorkerId>;
}

/// How a session starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// A new session. Claude takes `id` as its session id; Codex names its own and ignores it.
    New {
        id: String,
    },
    Resume {
        id: String,
    },
}

/// A program and its arguments, each one element of argv. Never text for a shell to read, never a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Argv {
    pub program: &'static str,
    pub args: Vec<String>,
}

/// A runner's structured mode: what to run, and the wire to speak to it. `None`: the model is
/// not a name, the id not a UUID, or `cwd` not a plain absolute path (Codex). `added`: what
/// ottospace adds to the run (`agents::run_args`), after its own flags.
pub fn structured(
    runner: RunnerId,
    cwd: &Path,
    model: Option<&str>,
    start: &Start,
    added: Vec<String>,
) -> Option<(Argv, Box<dyn Wire>)> {
    let (mut argv, wire): (Argv, Box<dyn Wire>) = match runner {
        RunnerId::Claude => (claude::argv(model, start)?, Box::new(claude::Claude::new())),
        RunnerId::Codex => (codex::argv(), Box::new(codex::Codex::new(cwd, model, start)?)),
    };
    argv.args.extend(added);
    Some((argv, wire))
}

/// The tools of ours a worker's job has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    /// Those of `attach`'s.
    pub attach: attach::Tools,
    /// `windows` and `window_read` (`apps`; Claude alone as yet).
    pub apps: bool,
}

/// `structured`, held to `access` on the worker's settings alone (`RunnerSpec::confined`): Claude by its
/// flags, in `added`; Codex by its thread's. `write`: it may write in its folder. `tools`: ours it has.
pub fn confined(
    runner: RunnerId,
    cwd: &Path,
    model: Option<&str>,
    start: &Start,
    (access, write): (Access, bool),
    added: Vec<String>,
    tools: Tools,
) -> Option<(Argv, Box<dyn Wire>)> {
    let (argv, wire) = structured(runner, cwd, model, start, added)?;
    match runner {
        RunnerId::Claude if tools == Tools::default() => Some((argv, wire)),
        RunnerId::Claude => {
            let attach = tools.attach.names();
            let mut servers: Vec<(&str, &[&str])> = Vec::new();
            servers.extend(tools.attach.any().then_some((attach::SERVER, &attach[..])));
            servers.extend(tools.apps.then_some((apps::SERVER, &apps::TOOLS[..])));
            Some((mcp::allow_all(argv, &servers), Box::new(claude::Claude::with(tools))))
        }
        RunnerId::Codex => {
            Some((argv, Box::new(codex::Codex::pinned(cwd, model, start, access, write, tools.attach)?)))
        }
    }
}

/// How a runner's CLI is asked one thing, with no turn: what to run, the lines written to it, and
/// the reading of each line it writes back (`None` until the one that answers; `Some` empty: none).
pub struct CliAsk<T> {
    pub argv: Argv,
    pub lines: Vec<String>,
    pub read: fn(&str) -> Option<Vec<T>>,
}

/// Which models it offers.
pub type ModelsAsk = CliAsk<ottospace_core::agents::Found>;

/// How full its account's windows are; none where they are not its to say (a token's account).
pub type UsageAsk = CliAsk<ottospace_core::limits::Window>;

/// `UsageAsk` for `runner`.
pub fn usage_ask(runner: RunnerId) -> UsageAsk {
    match runner {
        RunnerId::Claude => claude::usage_ask(),
        RunnerId::Codex => codex::usage_ask(),
    }
}

/// `ModelsAsk` for `runner`.
pub fn models_ask(runner: RunnerId) -> ModelsAsk {
    match runner {
        RunnerId::Claude => claude::models_ask(),
        RunnerId::Codex => codex::models_ask(),
    }
}

/// A wire found by `structured` is driven as any other.
impl<W: Wire + ?Sized> Wire for Box<W> {
    fn opening(&mut self) -> Vec<String> {
        (**self).opening()
    }
    fn read(&mut self, line: &str) -> Output {
        (**self).read(line)
    }
    fn write(&mut self, input: Input) -> Result<Vec<String>, Refused> {
        (**self).write(input)
    }
    fn awaits_answer(&self, head: &str) -> bool {
        (**self).awaits_answer(head)
    }
}

/// Why a request was denied unseen.
const TOO_LONG: &str = "too long to show in full";

/// The shown part of a payload: all of it, or its first `MAX_DETAIL` bytes and `… [N more bytes]`.
fn excerpt(full: &str) -> (Untrusted, bool) {
    let shown = Untrusted::new(full, MAX_DETAIL);
    match shown.0.len() < full.len() {
        true => (Untrusted(format!("{}… [{} more bytes]", shown.0, full.len() - shown.0.len())), true),
        false => (shown, false),
    }
}

/// A worker's request as a card (`Ticket::relayed`): `full`, all it asks, shown in part as a
/// local request is. Longer than `MAX_APPROVABLE`, or not drawn as it came (an escape, a hidden
/// mark: the worker escapes what it sends): `AutoDenied`, the caller then denies it.
pub fn relayed(
    id: u64,
    tool: String,
    label: String,
    full: &str,
    questions: Vec<ottospace_core::ask::Question>,
) -> Event {
    let reason = match full {
        _ if full.len() > MAX_APPROVABLE => TOO_LONG,
        _ if ottospace_core::transcript::clean(full) != full => UNDRAWN,
        _ => {
            return permission(
                Ticket::relayed(id),
                (tool, Station::Other, label),
                full,
                Untrusted::default(),
                questions,
            );
        }
    };
    let (detail, _) = excerpt(Untrusted::new(full, MAX_APPROVABLE).text());
    Event::AutoDenied { tool, label, reason, detail }
}

/// Why a relayed request is denied when its card would not show it as it came.
const UNDRAWN: &str = "not shown as it came";

/// `Permission` for `full`, all it asks: its excerpt shown, the whole of it on the ticket.
fn permission(
    mut ticket: Ticket,
    (tool, station, label): (String, Station, String),
    full: &str,
    claim: Untrusted,
    questions: Vec<ottospace_core::ask::Question>,
) -> Event {
    let (detail, cut) = excerpt(full);
    ticket.full = Untrusted(full.to_string());
    Event::Permission { ticket, tool, station, label, detail, len: full.len(), cut, claim, questions }
}

/// A permission request, from the payload it asks to approve (built only by `Payload::field`,
/// so every value is escaped) and the model's claim about it.
struct Ask<'a> {
    tool: String,
    station: Station,
    label: String,
    payload: payload::Payload,
    claim: &'a str,
}

impl Ask<'_> {
    /// `Permission`, or `AutoDenied` when the payload is longer than `MAX_APPROVABLE`: the
    /// caller then denies it.
    fn event(self, ticket: Ticket) -> Event {
        if self.payload.len() > MAX_APPROVABLE {
            return self.denied(TOO_LONG);
        }
        let claim = Untrusted::new(&ottospace_core::escape::escaped(self.claim), MAX_DETAIL);
        permission(ticket, (self.tool, self.station, self.label), self.payload.text(), claim, Vec::new())
    }

    /// The request, denied without asking for `reason`; what it asked is still shown.
    fn denied(self, reason: &'static str) -> Event {
        let shown = Untrusted::new(self.payload.text(), MAX_APPROVABLE);
        let (detail, _) = excerpt(shown.text());
        Event::AutoDenied { tool: self.tool, label: self.label, reason, detail }
    }
}

/// An id made opaque by `ottospace-sessions`' hash: the same id pairs the same in both. `None` for none.
fn opaque(id: &Value) -> Option<String> {
    ottospace_sessions::opaque(id.as_str()?)
}

/// A record's type as a label: a name, else `unknown`.
fn kind_of(text: Option<&str>) -> String {
    ottospace_sessions::station::name(text.unwrap_or(""), "unknown")
}

/// A model id as a label: a name in the core's sense (no option-like or credential-like text).
fn model_of(value: &Value) -> Option<String> {
    model_name(value.as_str()?)
}

/// `model_of` for a model id as text: a worker's, as its link carried it.
pub fn model_name(id: &str) -> Option<String> {
    // `[1m]` marks a 1M-token window, as in `ottospace-sessions`: `claude-opus-5-5[1m]`.
    let bare = id.strip_suffix("[1m]").unwrap_or(id);
    // Not credential-shaped (`ghs_…`): a name goes to the state.
    let plain = ottospace_core::secrets::hide(bare) == bare;
    (ottospace_core::agents::is_name(bare) && ottospace_sessions::station::is_name(bare) && plain)
        .then(|| id.to_string())
}

/// A session id as a label: a UUID, else `None`.
fn session_of(value: &Value) -> Option<String> {
    value.as_str().filter(|id| ottospace_core::agents::is_uuid(id)).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ottospace_core::runner::Status;

    /// SYNTHETIC: no recording has a `hook_progress` line's fields; only `type` and `subtype` are read.
    #[test]
    fn every_hook_line_is_quiet_and_other_system_lines_are_not() {
        let mut claude = claude::Claude::new();
        let kinds = ["hook_progress", "hook_started", "hook_seen_by_no_build_yet", "compact_boundary_v9"].map(|sub| {
            let line = format!(r#"{{"type":"system","subtype":"{sub}","session_id":"s"}}"#);
            claude.read(&line).events.into_iter().find_map(|e| match e {
                Event::Unknown { kind } => Some(kind),
                _ => None,
            })
        });
        let quiet = kinds.clone().map(|kind| kind.as_deref().map(is_quiet));
        assert_eq!(quiet, [Some(true), Some(true), Some(true), Some(false)], "{kinds:?}");
        assert!(!is_quiet("control.hook_callback"), "a request, not a system line");
        // As 2.1.358 says it, 30 s into a call.
        let beat = r#"{"type":"tool_progress","tool_use_id":"toolu_1-heartbeat-0","tool_name":"Bash","parent_tool_use_id":"toolu_1","elapsed_time_seconds":30,"heartbeat":true}"#;
        assert_eq!(claude.read(beat).events, [Event::Unknown { kind: "tool_progress".into() }]);
        assert!(is_quiet("tool_progress"));
        // SYNTHETIC: only its `subtype` was seen (2.1.358).
        let vcs = r#"{"type":"system","subtype":"vcs_state_changed","session_id":"s"}"#;
        assert_eq!(claude.read(vcs).events, [Event::Unknown { kind: "system.vcs_state_changed".into() }]);
        assert!(is_quiet("system.vcs_state_changed"));
        assert_eq!(activity("system.vcs_state_changed"), Some("Git state changed"));
        assert_eq!((activity("tool_progress"), activity("system.hook_progress")), (None, None));
    }

    /// SYNTHETIC. A check says `checking` then `done`, a thought its tokens as they grow: each is one.
    #[test]
    fn a_permission_check_and_a_thought_are_each_said_once() {
        let mut claude = claude::Claude::new();
        let mut said =
            |line: &str| claude.read(line).events.iter().filter(|e| matches!(e, Event::Unknown { .. })).count();
        let system = |sub: &str, status: &str| format!(r#"{{"type":"system","subtype":"{sub}","status":"{status}"}}"#);
        assert_eq!(said(&system("permission_check_status", "checking")), 1);
        assert_eq!(said(&system("permission_check_status", "done")), 0);
        assert_eq!([(); 3].map(|()| said(&system("thinking_tokens", ""))), [1, 0, 0]);
        said(r#"{"type":"assistant","parent_tool_use_id":"toolu_a","message":{"content":[]}}"#);
        assert_eq!(said(&system("thinking_tokens", "")), 0, "a sub-agent's message ends no thought of its caller's");
        said(r#"{"type":"assistant","message":{"content":[]}}"#);
        assert_eq!(said(&system("thinking_tokens", "")), 1, "the next thought");
    }

    #[test]
    fn every_runner_with_a_structured_mode_has_a_wire_and_its_program() {
        let start = Start::New { id: "8f14e45f-ceea-467f-a8d3-0242ac130003".into() };
        for id in RunnerId::ALL {
            let cwd = Path::new(if cfg!(windows) { r"C:\code\app" } else { "/code/app" });
            let found = structured(id, cwd, Some("m-1"), &start, Vec::new());
            assert_eq!(found.is_some(), id.spec().structured.status != Status::None, "{id:?}");
            let program = found.map(|(argv, _)| argv.program);
            assert!(program.is_none_or(|program| program == id.spec().terminal.program), "{id:?}");
        }
    }

    #[test]
    fn untrusted_text_is_cut_at_a_character_and_never_debug_printed() {
        let text = Untrusted::new("héllo", 2);
        assert_eq!(text.text(), "h");
        assert_eq!(format!("{:?}", Untrusted::new("secret", 100)), "Untrusted(6 bytes)");
    }

    #[test]
    fn an_images_size_is_read_from_its_header() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend([0, 0, 0x0c, 0x80, 0, 0, 0x07, 0x08]);
        assert_eq!(Media::Png.size(&png), Some((3200, 1800)));
        assert_eq!(Media::Gif.size(b"GIF89a\x40\x01\xf0\x00"), Some((320, 240)));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8, 0x02, 0x58, 0x03, 0x20, 3];
        assert_eq!(Media::Jpeg.size(&jpeg), Some((800, 600)));
        assert_eq!(Media::Png.size(&png[..20]), None, "cut short");
    }

    #[test]
    fn images_are_known_by_their_first_bytes() {
        assert_eq!(Media::sniff(b"\x89PNG\r\n"), Some(Media::Png));
        assert_eq!(Media::sniff(b"RIFF1234WEBPVP8"), Some(Media::Webp));
        assert_eq!(Media::sniff(b"<svg"), None);
        assert_eq!(Media::sniff(b""), None);
    }

    /// A process that is not a `Driver`, as a worker's job will be.
    struct Remote(Receiver<Event>);

    impl Process for Remote {
        fn send(&self, _: Input) -> io::Result<()> {
            Ok(())
        }
        fn events(&self) -> &Receiver<Event> {
            &self.0
        }
        fn stop(&mut self) {}
        fn kill(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn reaped(&self) -> bool {
            false
        }
        fn machine(&self) -> Option<WorkerId> {
            Some(WorkerId(7))
        }
    }

    #[test]
    fn a_boxed_process_says_where_it_runs() {
        let process: Box<dyn Process> = Box::new(Remote(std::sync::mpsc::channel().1));
        assert_eq!((process.machine(), process.reaped()), (Some(WorkerId(7)), false));
    }

    #[test]
    fn models_may_say_their_1m_window() {
        let model = |id: &str| model_of(&serde_json::json!(id));
        assert_eq!(model("claude-opus-5-5[1m]").as_deref(), Some("claude-opus-5-5[1m]"));
        assert_eq!((model("[1m]"), model("<synthetic>"), model("--yolo")), (None, None, None));
    }
}
