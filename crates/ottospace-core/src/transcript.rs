//! A native conversation's transcript: what the agent runner's events built, bounded. The
//! shell translates `ottospace_agents::Event` into `Event` and the core folds it. Everything a
//! model or tool wrote is `Text`: drawn in the drawer, never serialised into the socket's state.
//! Design: `docs/ai/agent-runners.md`.

use std::collections::VecDeque;
use std::fmt;

use serde::Serialize;

use crate::activity::{Activity, Dial, FileAct, Is, Pulse, Station};
use crate::ask::{Chosen, Form, FormShape, Question};
use crate::diff::{Diff, DiffShape};
use crate::gist::{self, Gist};
use crate::glance::Glances;
use crate::model::call_rows::{Keeps, special};
use crate::tasks::Pasted;

/// Text a model, a tool or the CLI wrote. Never `Serialize`; `Debug` prints its length only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Text(String);

/// The most of one entry's text kept.
pub const MAX_TEXT: usize = 256 << 10;
/// The most entries kept, and the most bytes of text: past either the oldest go from memory.
pub const MAX_ITEMS: usize = 400;
pub const MAX_BYTES: usize = 4 << 20;
/// The most requests waiting at once. The shell denies one past it before the core sees it.
pub const MAX_CARDS: usize = 32;

impl Text {
    /// At most `MAX_TEXT` bytes of `text`, cut at a character.
    pub fn new(text: &str) -> Self {
        Self(cut(text, MAX_TEXT).to_string())
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn push(&mut self, more: &str) {
        let room = MAX_TEXT.saturating_sub(self.0.len());
        self.0.push_str(cut(more, room));
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Text({} bytes)", self.0.len())
    }
}

/// `text`'s first `max` bytes, at a character boundary.
pub fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Text as drawn: terminal escape sequences and other control characters out (a tab is four
/// spaces), marks that hide or reorder text written out (`\u{202e}`).
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => crate::workbook::skip_escape(&mut chars),
            '\n' => out.push('\n'),
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            // Hidden or reordering marks (`capture::shows`) and line separators, written out.
            c if !crate::capture::shows(c) || matches!(c, '\u{2028}' | '\u{2029}') => out.extend(c.escape_unicode()),
            c => out.push(c),
        }
    }
    out
}

/// The end of an agent's stderr as the drawer shows it on the user's click: cleaned as any
/// text (`clean`), then each line with its credential-shaped parts hidden (`secrets`). Empty:
/// nothing worth showing. Never kept in the model or the state.
pub fn details(stderr: &str) -> String {
    let lines = clean(stderr).lines().map(str::to_string).collect();
    crate::secrets::hide_lines(lines).join("\n").trim().to_string()
}

/// How the drawer shows a conversation: drawn natively, or the agent's own TUI in a terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    #[default]
    Native,
    Terminal,
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Interrupted,
    /// `kind`: a code from the runner's table.
    Failed {
        kind: String,
    },
}

/// One runner event, as the core keeps it. Names (`tool`, `label`, `kind`, `model`, `mode`,
/// `session`) are labels by `docs/ai/sessions.md`'s rules; `Text` is for the drawer alone.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `mode`: the CLI's permission mode (`default`, `auto`, …), the user's own.
    Started {
        session: Option<String>,
        model: Option<String>,
        mode: Option<String>,
    },
    TurnStarted,
    TextDelta {
        text: Text,
    },
    Text {
        text: Text,
    },
    /// `diff`: an edit's change, from the call's input (`diff::claude`, `diff::codex_*`).
    /// `station`: where it goes (`ottospace_sessions::station::classify`). `gist`: what its row
    /// shows (`gist::claude`).
    ToolStart {
        id: String,
        /// The sub-agent call it runs under (`parent_tool_use_id`); `Some("")`: a sub-agent's, its
        /// parent unknown (a watched session's file).
        parent: Option<String>,
        tool: String,
        station: Station,
        label: String,
        detail: Text,
        diff: Option<Diff>,
        gist: Option<Gist>,
    },
    /// `output`: what the call gave back (`gist::output`), kept only for a command's row.
    ToolEnd {
        id: String,
        failed: bool,
        output: Option<Text>,
    },
    /// A sub-agent or a background task started (Claude's `system/task_started`). `id`: the call
    /// that started it, whose row then says so; with none, a row of its own.
    Subtask {
        id: Option<String>,
        description: Text,
    },
    /// A sub-agent or background task ended, and what it said of it (`system/task_notification`).
    /// `id`: the call that started it.
    SubtaskEnded {
        id: Option<String>,
        status: Status,
        summary: Text,
    },
    /// Its agent will be woken at `at`, in place of any wake of the same `slot` (`"wakeup"`, or a
    /// schedule's id). `reason`: its words, for the drawer alone.
    Wakes {
        slot: String,
        at: u64,
        reason: Text,
    },
    /// That wake was cancelled, or fired (its turn starts next). `None`: a schedule's, the one due.
    WakeOver {
        slot: Option<String>,
    },
    /// The CLI's own notification (`system/notification`): its text.
    Note {
        text: Text,
    },
    /// A call denied without asking the user (`system/permission_denied`): `by` what.
    DeniedBy {
        tool: String,
        by: By,
    },
    /// The CLI went on with another model (`system/model_fallback` and its kin).
    ModelFallback {
        from: Option<String>,
        to: String,
    },
    /// `ticket`: the shell's number for the runner's request. `cut`: `detail` is the first part.
    /// `questions`: the agent asks the user (`RunnerSpec::structured.asks`): a question card.
    Permission {
        ticket: u64,
        tool: String,
        label: String,
        detail: Text,
        len: usize,
        cut: bool,
        claim: Text,
        questions: Vec<Question>,
    },
    PermissionClosed {
        ticket: u64,
    },
    AutoDenied {
        tool: String,
        label: String,
        reason: String,
        detail: Text,
    },
    Usage {
        context: Option<u64>,
        window: Option<u64>,
        cost_micro_usd: Option<u64>,
        /// The running turn's output tokens so far, sub-agents' too (the runner sums them).
        output: Option<u64>,
    },
    Compaction,
    /// The account's usage read again: when the window that refuses turns resets (ms since 1970);
    /// `None`: none refuses.
    Limit {
        resets: Option<u64>,
    },
    /// The account's usage windows, read again. Whole and empty: the agent, asked, cannot say.
    Windows {
        windows: Vec<crate::limits::Window>,
        /// All its plan has; else those a turn said, the others as they were.
        whole: bool,
    },
    TurnFinished {
        outcome: Outcome,
    },
    Error {
        kind: String,
        retrying: bool,
    },
    /// Its process ended: by its code, or a signal. `details`: the shell keeps its stderr's end,
    /// shown on the user's click (never here: it may hold tokens).
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
        details: bool,
    },
    /// A line the runner sent that no rule reads, and not one known to be quiet: its kind, a
    /// label. A row says so, never silent.
    Unknown {
        kind: String,
    },
    /// The runner did or noticed something that is no row of its own (`Did`): `Git state changed`.
    Did {
        what: String,
    },
    /// One of the user's hooks ran (`system.hook_started`): the dial's Hooks station, and a `Did`.
    Hook,
    /// A watched session's file says a message was sent there: its words stay in the file.
    MessageElsewhere,
    /// A watched session's file says what the user wrote there: shown as a message of theirs,
    /// with the images it carried (the shell's copies in its images folder, `tasks::Pasted`).
    UserText {
        text: Text,
        images: Vec<Pasted>,
    },
    /// Another session's message, sent by the runner's own tool (Claude Code's `SendMessage`), not
    /// ottospace's `session_send`: the name that session goes by, its words, and the runner's id
    /// for the message, by which its sender is found.
    Peer {
        name: Text,
        text: Text,
        msg: Option<String>,
    },
    /// A watched session's file is read again from its start: what was built from it goes.
    WatchFromStart,
    /// A watched session's file read to its end for the first time: what came before was its
    /// history (no clock, nothing to play), what comes after happens now.
    CaughtUp,
    /// The events after it are a session file's record of `at` (ms since 1970; 0: none): a call's
    /// time is the record's, not the read's. Folding a file's lines at once would time them all 0s.
    Recorded {
        at: u64,
    },
}

impl Event {
    /// True if a watched session's transcript shows it: what happened, never a turn to stop or
    /// a request to answer here.
    pub fn shows_when_watched(&self) -> bool {
        matches!(
            self,
            Event::Started { .. }
                | Event::ToolStart { .. }
                | Event::ToolEnd { .. }
                | Event::Usage { .. }
                | Event::Compaction
                | Event::Error { .. }
                | Event::MessageElsewhere
                | Event::UserText { .. }
                | Event::Peer { .. }
                | Event::Text { .. }
                | Event::SubtaskEnded { .. }
                | Event::Note { .. }
                | Event::WatchFromStart
                | Event::CaughtUp
                | Event::Recorded { .. }
        )
    }
}

/// A tool call's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    Running,
    Done,
    Failed,
}

/// The subtask a call started (a sub-agent, a background shell): its row's state, not a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Runs,
    Ended(Status),
}

impl Call {
    /// The state its row shows: its task's end, once it has one, wins over its call's (a turn cut
    /// before the call's result fails the call, not a task that completed).
    pub fn with(self, task: Option<Task>) -> Call {
        match (self, task) {
            (_, Some(Task::Ended(Status::Failed))) => Call::Failed,
            (_, Some(Task::Ended(_))) => Call::Done,
            (Call::Failed, _) => Call::Failed,
            (_, Some(Task::Runs)) => Call::Running,
            (state, None) => state,
        }
    }
}

/// Fixed words a transcript says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "notice")]
pub enum Notice {
    Interrupted,
    /// The wake its agent set did not come: its time passed (`LATE_MS`), or its process `ended` first.
    NoWake {
        ended: bool,
    },
    Failed {
        kind: String,
    },
    Error {
        kind: String,
        retrying: bool,
    },
    Compacted,
    /// A permission answered: by the user, as shown. `said`: what it asked, drawn only.
    Allowed {
        tool: String,
        label: String,
        #[serde(skip)]
        said: Said,
    },
    /// `message`: the user's words to the agent with the Deny, drawn only.
    Denied {
        tool: String,
        label: String,
        #[serde(skip)]
        said: Said,
        #[serde(skip)]
        message: Option<String>,
    },
    /// A card the CLI took back before the user answered (it stopped waiting): `question`, a
    /// question card's.
    Withdrawn {
        tool: String,
        label: String,
        question: bool,
        #[serde(skip)]
        said: Said,
    },
    /// A question card declined by the user.
    Declined,
    /// A call the CLI denied without asking the user, `by` what (its settings, its mode, …).
    DeniedBy {
        tool: String,
        by: By,
    },
    /// The CLI went on with another model.
    ModelFallback {
        from: Option<String>,
        to: String,
    },
    /// The session was gone on with. `here`: its earlier turns are on show above, and this is a
    /// quiet divider, which takes the place of the end before it (`ended`); else they are in its
    /// file, not here, and it says so.
    Resumed {
        here: bool,
        ended: Option<End>,
    },
    /// Its task is not started yet: under its first message, drawn before it is sent (`Transcript::preview`).
    Paused,
    /// Its task goes to another machine with its work (`Model::task_move`). `to`: its name, drawn only.
    Move {
        #[serde(skip)]
        to: String,
        stage: MoveStage,
    },
    /// A message was sent in the terminal that runs the watched session.
    MessageElsewhere,
    /// A message of before, as its session's file has it (`Transcript::past`).
    MessageBefore,
    /// ottospace served (or refused) the task's read of an app pane (agent mode): its record,
    /// not the agent's account. `app`: the app's name, cleaned.
    AppUsed {
        what: crate::agent_mode::AppUse,
        app: String,
        pane: crate::model::PaneId,
        refused: Option<String>,
        /// When, as the shell said, one use a time: which a picture is of (`Transcript::pictured`), and a desktop
        /// window's step in the audit. 0: its record was deleted.
        #[serde(skip)]
        at: u64,
        /// Its picture (a look's, or what a read or an act left there), kept as a message's image is; drawn only.
        #[serde(skip)]
        picture: Option<Pasted>,
    },
    /// Its process ended. `replied`: anything came back from it since it started; `details`:
    /// its stderr's end can be shown.
    /// `by_user`: the user stopped it; no error, a quiet divider.
    Ended {
        code: Option<i32>,
        signal: Option<i32>,
        replied: bool,
        details: bool,
        by_user: bool,
    },
}

impl Notice {
    /// The words an answered card's row keeps, toward the transcript's cap.
    fn bytes(&self) -> usize {
        match self {
            Notice::Allowed { said, .. } | Notice::Withdrawn { said, .. } => said.bytes(),
            Notice::Denied { said, message, .. } => said.bytes() + message.as_ref().map_or(0, String::len),
            _ => 0,
        }
    }
}

/// What denied a call without asking the user: from Claude's `decision_reason_type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// A rule in the user's settings (`rule`, `subcommandResults`).
    Settings,
    /// The permission mode (`mode`).
    Mode,
    /// Auto mode's classifier (`classifier`).
    AutoMode,
    /// One of the user's hooks (`hook`).
    Hook,
    /// Outside the folders the session may touch (`workingDir`).
    Folder,
    /// A safety check (`safetyCheck`).
    Safety,
    /// The sandbox (`sandboxOverride`).
    Sandbox,
    /// Nobody could be asked (`asyncAgent`).
    Nobody,
    /// Anything else.
    Other,
}

impl By {
    /// Each: `By::named` reads their serde names back.
    const ALL: [By; 9] =
        [By::Settings, By::Mode, By::AutoMode, By::Hook, By::Folder, By::Safety, By::Sandbox, By::Nobody, By::Other];

    /// By its serde name (`auto_mode`), as a worker's link carries it; another is `Other`.
    pub fn named(name: &str) -> By {
        let of = |by: &By| serde_json::to_value(by).ok().is_some_and(|v| v.as_str() == Some(name));
        By::ALL.into_iter().find(of).unwrap_or(By::Other)
    }

    /// Claude's `decision_reason_type`. `None`: `permissionPromptTool`, the user's own answer
    /// here, which the card's notice already says.
    pub fn claude(reason: Option<&str>) -> Option<Self> {
        Some(match reason {
            Some("rule" | "subcommandResults") => By::Settings,
            Some("mode") => By::Mode,
            Some("classifier") => By::AutoMode,
            Some("hook") => By::Hook,
            Some("workingDir") => By::Folder,
            Some("safetyCheck") => By::Safety,
            Some("sandboxOverride") => By::Sandbox,
            Some("asyncAgent") => By::Nobody,
            Some("permissionPromptTool") => return None,
            _ => By::Other,
        })
    }
}

/// How far a task's move to another machine is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "at")]
pub enum MoveStage {
    /// Its agent saves a handoff first.
    Asking,
    Sending,
    /// `commits`: those the machine lacked. `files`: changed, not committed. `branch`: there, once it says.
    Moved {
        commits: usize,
        files: usize,
        #[serde(skip)]
        branch: Option<String>,
    },
    Failed {
        #[serde(skip)]
        why: String,
    },
    /// The same from that machine, back here.
    BackAsking,
    BackSending,
    /// `branch`: here.
    Back {
        commits: usize,
        files: usize,
        #[serde(skip)]
        branch: Option<String>,
        /// `workers::Back.loads`: its agent here waits for the user.
        #[serde(skip)]
        loads: Vec<String>,
    },
    BackFailed {
        #[serde(skip)]
        why: String,
    },
}

/// A move's row in words: `Moved to atlas · 2 commits, 3 uncommitted files · on branch ottospace/fix`.
pub fn move_text(to: &str, stage: &MoveStage) -> String {
    let some = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    match stage {
        MoveStage::Asking => format!("Moving to {to}: the agent here saves a handoff first."),
        MoveStage::Sending => format!("Moving to {to}: sending its work…"),
        MoveStage::Failed { why } => format!("Not moved to {to}: {why}. It is still here: Resume goes on."),
        MoveStage::BackAsking => format!("Coming back from {to}: the agent there says its handoff first."),
        MoveStage::BackSending => format!("Coming back from {to}: taking its work…"),
        MoveStage::BackFailed { why } => format!("Not brought back from {to}: {why}. Its work is still there."),
        MoveStage::Moved { commits, files, branch } | MoveStage::Back { commits, files, branch, .. } => {
            let back = matches!(stage, MoveStage::Back { .. });
            let went: Vec<String> =
                [some(*commits, "commit"), some(*files, "uncommitted file")].into_iter().flatten().collect();
            let went = match went.is_empty() {
                true => format!("nothing was changed {}", if back { "there" } else { "here" }),
                false => went.join(", "),
            };
            let on = branch.as_ref().map_or(String::new(), |branch| format!(" · on branch {branch}"));
            match stage {
                MoveStage::Back { loads, .. } => {
                    let which = match &loads[..] {
                        [] => None,
                        [one] => Some(one.clone()),
                        [one, more @ ..] => Some(format!("{one} and {} more", more.len())),
                    };
                    let waits = which.map_or(String::new(), |which| {
                        format!(" · its changes reach what an agent here runs by itself ({which}): look, then start it")
                    });
                    format!("Back from {to} · {went}{on}, in a new worktree · ignored files stay there{waits}")
                }
                _ => format!("Moved to {to} · {went}{on} · ignored files and this checkout stay here"),
            }
        }
    }
}

/// How an agent ended, when its program said: `exit 1`, `signal 9`.
pub fn how(code: Option<i32>, signal: Option<i32>) -> Option<String> {
    match (code, signal) {
        (_, Some(signal)) => Some(format!("signal {signal}")),
        (Some(code), None) => Some(format!("exit {code}")),
        (None, None) => None,
    }
}

/// The fixed words a notice says.
pub fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::Interrupted => "Stopped. The session goes on.".into(),
        Notice::Failed { kind } => format!("The agent reported: {kind}. The turn failed."),
        Notice::Error { kind, retrying: true } => format!("{kind}: trying again."),
        Notice::Error { kind, .. } => format!("The agent reported: {kind}."),
        Notice::Compacted => "The context was compacted.".into(),
        Notice::NoWake { ended: false } => "The agent did not wake at its time. Tell it to go on.".into(),
        Notice::NoWake { ended: true } => "The agent's wake-up was lost: its process ended.".into(),
        Notice::Allowed { tool, label, .. } => {
            format!("You allowed {}.", crate::chat_page::tool_line(tool, label))
        }
        Notice::Denied { tool, label, .. } => {
            format!("You denied {}.", crate::chat_page::tool_line(tool, label))
        }
        Notice::Withdrawn { question: true, .. } => "The agent went on without your answer.".into(),
        Notice::Withdrawn { tool, label, .. } => {
            format!("Withdrawn: {}. The agent stopped waiting.", crate::chat_page::tool_line(tool, label))
        }
        Notice::Declined => "You declined to answer.".into(),
        Notice::DeniedBy { tool, by } => {
            let by = match by {
                By::Settings => " by your settings",
                By::Mode => " by the permission mode",
                By::AutoMode => " by auto mode",
                By::Hook => " by a hook",
                By::Folder => ": outside the folders it may use",
                By::Safety => " by a safety check",
                By::Sandbox => " by the sandbox",
                By::Nobody => ": nobody could be asked",
                By::Other => "",
            };
            format!("Denied: {tool}{by}.")
        }
        Notice::ModelFallback { from: Some(from), to } => format!("The model changed: {from} → {to}."),
        Notice::ModelFallback { from: None, to } => format!("The model changed to {to}."),
        Notice::Resumed { here: true, .. } => "Resumed.".into(),
        Notice::Resumed { here: false, .. } => {
            "Session resumed. Earlier turns are in its file: Terminal shows them.".into()
        }
        Notice::Paused => "Paused.".into(),
        Notice::Move { to, stage } => move_text(to, stage),
        Notice::MessageElsewhere => "A message, in the other terminal.".into(),
        Notice::MessageBefore => "A message. Its words are in the session's file: Terminal shows them.".into(),
        // Drawn as a row of its own (`uses_row`), never by these words.
        Notice::AppUsed { what, app, refused: Some(why), .. } => {
            format!("The task {} {app}: refused. {why}", what.verb())
        }
        Notice::AppUsed { what, app, .. } => format!("The task {} {app}.", what.verb()),
        Notice::Ended { by_user: true, .. } => "Stopped.".into(),
        Notice::Ended { code, signal, replied, .. } => {
            let how = how(*code, *signal).map_or(String::new(), |how| format!(" ({how})"));
            match replied {
                true => format!("The agent ended{how}."),
                false => format!("The agent ended before replying{how}. Terminal view may show why."),
            }
        }
    }
}

/// How a subtask ended (`task_notification`'s `status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Completed,
    Failed,
    Stopped,
    Other,
}

impl Status {
    pub fn named(status: Option<&str>) -> Self {
        match status {
            Some("completed") => Status::Completed,
            Some("failed") => Status::Failed,
            Some("stopped" | "killed") => Status::Stopped,
            _ => Status::Other,
        }
    }
}

/// What a note row says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "note")]
pub enum NoteKind {
    /// "Started a subtask: <description>".
    Subtask,
    /// "Subtask done: <summary>", and the like.
    Ended { status: Status },
    /// The CLI's notification.
    Notification,
    /// "You answered 2 of 3 · <the answers>": a question card, sent.
    Answered { answered: usize, of: usize },
    /// "(unknown output) <kind>": a line no rule reads, `times` of its kind since the user's last message.
    Unknown { times: usize },
}

/// What the runner did since a message of the user's (`Event::Did`), each with how many times: the
/// chat's one Runner activity row, after all else the message led to. Not an `Item`: it would
/// split a run of calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Did {
    /// As an item's: `Item::id` (so after its message's, before the next one's), `rev`, `born`.
    pub id: u64,
    pub rev: u64,
    pub born: u64,
    pub kinds: Vec<(String, usize)>,
}

/// How an agent ended, kept on the divider of the resume that followed: for its hover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct End {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub by_user: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// `images`: the pictures it carried, files in ottospace's images folder, drawn under it.
    User {
        text: Text,
        images: Vec<Pasted>,
    },
    /// Another session's message by the runner's own tool (`Event::Peer`): never the user's words.
    /// `ours`: Taloplex's own (`told`), said here alone: a session may go by any name.
    Peer {
        name: Text,
        text: Text,
        msg: Option<String>,
        ours: bool,
    },
    /// `streaming`: deltas still arrive; the whole block replaces them.
    Assistant {
        text: Text,
        streaming: bool,
    },
    /// `parent`: the sub-agent call it ran under, if a sub-agent made it. `gist`: what its row
    /// shows; `output`: a command's. `task`: the subtask it started; its row shows `state.with(task)`.
    /// `since`, `ended`: when it started and ended (its task's end, if later), ms; `None`: unknown.
    Tool {
        id: String,
        parent: Option<String>,
        tool: String,
        label: String,
        detail: Text,
        state: Call,
        task: Option<Task>,
        diff: Option<Diff>,
        gist: Option<Gist>,
        output: Option<Text>,
        since: Option<u64>,
        ended: Option<u64>,
    },
    /// A compact muted row of what the CLI said: a subtask, how it ended, a notification.
    Note {
        note: NoteKind,
        text: Text,
    },
    /// A request denied without asking, with what it asked.
    AutoDenied {
        tool: String,
        label: String,
        reason: String,
        detail: Text,
    },
    Notice(Notice),
}

impl Entry {
    fn bytes(&self) -> usize {
        match self {
            Entry::User { text, .. } | Entry::Assistant { text, .. } => text.len(),
            Entry::Peer { name, text, .. } => name.len() + text.len(),
            Entry::Tool { detail, diff, gist, output, .. } => {
                let more = gist.as_ref().map_or(0, Gist::bytes) + output.as_ref().map_or(0, Text::len);
                detail.len() + 64 + diff.as_ref().map_or(0, Diff::bytes) + more
            }
            Entry::Note { text, .. } => text.len() + 32,
            Entry::AutoDenied { detail, .. } => detail.len() + 64,
            Entry::Notice(notice) => 32 + notice.bytes(),
        }
    }

    /// The images its row shows: a message's, or a use's picture.
    pub fn images(&self) -> &[Pasted] {
        match self {
            Entry::User { images, .. } => images,
            Entry::Notice(Notice::AppUsed { picture, .. }) => picture.as_slice(),
            _ => &[],
        }
    }

    /// A call's time: how long it took, ms, or with `true` how long it has run by `now`. `None`:
    /// not a call, or a time unknown (a file with no record times, a call cut by a quit).
    pub fn took(&self, now: u64) -> Option<(u64, bool)> {
        let Entry::Tool { state, task, since: Some(since), ended, .. } = self else { return None };
        match state.with(*task) {
            Call::Running => Some((now.saturating_sub(*since), true)),
            _ => Some((ended.as_ref()?.saturating_sub(*since), false)),
        }
    }
}

/// How long something took, as a call's row and a group's head say it: `0s`, `48s`, `1m 12s`,
/// `1h 02m`.
pub fn lasted(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        _ => format!("{}h {:02}m", s / 3600, s / 60 % 60),
    }
}

/// A call's time on its row (`Entry::took`): `41s`, running its clock, `0:41`.
pub fn call_time((ms, running): (u64, bool)) -> String {
    if running { crate::activity::clock(ms) } else { lasted(ms) }
}

/// An entry and its number: the shell's key for what it laid out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    /// The transcript's revision when its content last changed (`Transcript::revision`).
    pub rev: u64,
    /// The revision it was added at: a later one under the same id is another entry (a watched
    /// file read anew).
    pub born: u64,
    /// `Transcript::there` as it was added.
    pub there: Option<u32>,
    /// A reply that stopped before its whole text came: its end may be half a word.
    pub part: bool,
    pub entry: Entry,
}

/// A run of calls drawn as one row (`groups`): its items (`at..end` of those given), each of its
/// own calls' state, its first call's description (`Gist::description`), and whether it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub items: std::ops::Range<usize>,
    pub calls: Vec<Call>,
    pub title: Option<String>,
    pub open: bool,
}

impl Group {
    /// Its first own call's start to its last one's end, or `now` while one runs, ms (`items` as
    /// given to `groups`): the calls its `calls` counts. `None`: a call's time unknown.
    pub fn took(&self, items: &[&Item], now: u64) -> Option<u64> {
        let run = &items[self.items.clone()];
        let (mut first, mut last) = (u64::MAX, 0);
        for (item, _) in run.iter().zip(own(run)).filter(|(_, own)| *own) {
            let Entry::Tool { since: Some(since), .. } = item.entry else { return None };
            let (ms, _) = item.entry.took(now)?;
            (first, last) = (first.min(since), last.max(since + ms));
        }
        (first <= last).then(|| last - first)
    }
}

/// Which of `items` are calls a group counts (`own`): the agent's, and a sub-agent's whose call is
/// not earlier in its run (resumed by SendMessage, that call hours back). A sub-agent's under a
/// call of the run, or a watched file's (its parent unknown, `""`), goes with the run.
fn own(items: &[&Item]) -> Vec<bool> {
    let mut run: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Entry::Tool { id, parent, .. } = &item.entry else {
            run.clear();
            out.push(false);
            continue;
        };
        out.push(parent.as_deref().is_none_or(|of| !of.is_empty() && !run.contains(of)));
        run.insert(id);
    }
    out
}

/// A call drawn by what its reply names, so its reply is kept (`call_rows::SPECIAL`).
pub fn keeps_reply(tool: &str) -> bool {
    special(tool).is_some_and(|special| special.keeps == Keeps::Reply)
}

/// A call that is its own row (`call_rows::SPECIAL`). A refused `session_send` is a call as any other.
fn own_row(tool: &str, output: Option<&Text>) -> bool {
    let drafted = || output.and_then(|output| crate::drafts::reply_id(output.text())).is_some();
    special(tool).is_some() && (tool != crate::drafts::TOOL || drafted())
}

/// Each run of two or more calls it counts (`own`), with only calls between: one group. Other
/// calls in a run go with it; before its first counted call they are rows of their own. Open
/// while any of its rows is `opened` (the user opened it, or a row of it before it was a group):
/// never by itself. Its title: the first sentence of the agent's prose just before it (`lead`),
/// unless that sentence is all of the prose (drawn just above: no repeat), else its first call's description (a resumed sub-agent's: its own, found earlier); none, its
/// count says it.
pub fn groups(items: &[&Item], opened: impl Fn(u64) -> bool) -> Vec<Group> {
    let mut out = Vec::new();
    let mut close = |run: Option<Group>, end: usize| {
        if let Some(group) = run.filter(|group| group.calls.len() > 1) {
            let open = items[group.items.start..end].iter().any(|item| opened(item.id));
            let before = group.items.start.checked_sub(1).map(|n| &items[n].entry);
            let said = match before {
                Some(Entry::Assistant { text, .. }) => lead(text.text()).filter(|(_, all)| !all).map(|(said, _)| said),
                _ => None,
            };
            let title = said.or(group.title);
            out.push(Group { items: group.items.start..end, open, title, ..group });
        }
    };
    // A call's description; a resumed sub-agent's call: its sub-agent's, if its call is here.
    let description = |parent: Option<&str>, gist: &Option<Gist>| {
        let call = |item: &&&Item| matches!(&item.entry, Entry::Tool { id, .. } if Some(id.as_str()) == parent);
        let agent = match parent.and_then(|_| items.iter().find(call)).map(|item| &item.entry) {
            Some(Entry::Tool { gist, .. }) => gist.as_ref().and_then(Gist::description),
            _ => None,
        };
        agent.or_else(|| gist.as_ref().and_then(Gist::description))
    };
    let mut run: Option<Group> = None;
    for ((n, item), counted) in items.iter().enumerate().zip(own(items)) {
        match &item.entry {
            // Drawn as what it did (a proof, a pane opened, a message): never folded away in a run of calls.
            Entry::Tool { tool, output, .. } if own_row(tool, output.as_ref()) => close(run.take(), n),
            Entry::Tool { parent, state, task, gist, .. } if counted => {
                let group = run.get_or_insert_with(|| Group {
                    items: n..n,
                    calls: Vec::new(),
                    title: description(parent.as_deref(), gist),
                    open: false,
                });
                // Led by a call with none (SendMessage): its first resumed sub-agent's.
                if group.title.is_none() && parent.is_some() {
                    group.title = description(parent.as_deref(), gist);
                }
                group.calls.push(state.with(*task));
            }
            Entry::Tool { .. } => {}
            _ => close(run.take(), n),
        }
    }
    close(run, items.len());
    out
}

/// A run of the task's uses of one app pane (`Notice::AppUsed`), drawn as one row: `items`, their
/// places. Refused: alone, with why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uses {
    pub items: std::ops::Range<usize>,
    pub app: String,
    pub pane: crate::model::PaneId,
    pub steps: Vec<Step>,
    pub refused: Option<String>,
    /// Its uses' pictures, oldest first.
    pub looks: Vec<LookPicture>,
}

/// A use's picture, by its own entry (`id`, `born`): a run's place in the row moves as it grows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LookPicture {
    pub id: u64,
    pub born: u64,
    /// The use it shows, e.g. `Clicked`: a repeat has none, so its place in the row does not tell.
    pub said: String,
    #[serde(skip)]
    pub image: Pasted,
}

/// The most uses' pictures a transcript keeps: a new one lets the oldest go.
pub const MAX_LOOKS: usize = 20;

/// One kind of use, `times` in a row: `Clicked ×2`. `acts`: it changed the pane, not only read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Its first use's entry, if its task's audit has it: a desktop window's, until its record is deleted.
    pub opens: Option<u64>,
    pub words: &'static str,
    pub times: usize,
    pub acts: bool,
}

impl Step {
    pub fn said(&self) -> String {
        let words = self.words[..1].to_uppercase() + &self.words[1..];
        if self.times > 1 { format!("{words} ×{}", self.times) } else { words }
    }
}

/// `items` as drawn: in a stretch of calls and uses of app panes alone, the uses after the calls.
/// Each call an agent makes on a pane is followed by its use: in order, neither would be one row.
/// E.g. call, click, call, click: call, call, click, click. `groups` and `uses` are given this.
pub fn drawn(items: Vec<&Item>) -> Vec<&Item> {
    let (mut out, mut held) = (Vec::with_capacity(items.len()), Vec::new());
    for item in items {
        match &item.entry {
            Entry::Notice(Notice::AppUsed { .. }) => held.push(item),
            Entry::Tool { tool, output, .. } if !own_row(tool, output.as_ref()) => out.push(item),
            _ => {
                out.append(&mut held);
                out.push(item);
            }
        }
    }
    out.append(&mut held);
    out
}

/// Each run of uses of one pane with nothing between them, one row: a line for each buried the
/// conversation. E.g. click, click, read of pane 3: `Clicked ×2`, `Read`.
pub fn uses(items: &[&Item]) -> Vec<Uses> {
    let mut out: Vec<Uses> = Vec::new();
    for (n, item) in items.iter().enumerate() {
        let Entry::Notice(Notice::AppUsed { what, app, pane, refused, picture, at }) = &item.entry else { continue };
        let app = match app.as_str() {
            crate::agent_mode::WEB_PAGE => "Web page",
            crate::agent_mode::NO_NAME => "App",
            name => name,
        };
        let opens = (*pane == crate::agent_mode::NO_PANE && *at > 0).then_some(item.id);
        let step = Step { opens, words: crate::act::words(*what), times: 1, acts: what.acts() };
        let look = picture.iter().map(|image| LookPicture {
            id: item.id,
            born: item.born,
            said: step.said(),
            image: image.clone(),
        });
        let look: Vec<_> = look.collect();
        let joins = |run: &&mut Uses| {
            let kept = run.steps.iter().all(|step| step.opens.is_some() == opens.is_some());
            run.items.end == n
                && run.pane == *pane
                && run.app == app
                && run.refused.is_none()
                && refused.is_none()
                && kept
        };
        if let Some(run) = out.last_mut().filter(joins) {
            run.items.end = n + 1;
            run.looks.extend(look);
            match run.steps.last_mut().filter(|last| last.words == step.words) {
                Some(last) => last.times += 1,
                None => run.steps.push(step),
            }
            continue;
        }
        out.push(Uses {
            items: n..n + 1,
            app: app.into(),
            pane: *pane,
            steps: vec![step],
            refused: refused.clone(),
            looks: look,
        });
    }
    out
}

/// The most characters of a group's title taken from prose.
const MAX_LEAD: usize = 72;

/// The first sentence of `prose`, plain and on one line, cut at a word past `MAX_LEAD` (`…`), its
/// end's `.` or `:` dropped: "Let me run the tests:" is `Let me run the tests`; and whether it is all
/// of the prose. None: no words.
fn lead(prose: &str) -> Option<(String, bool)> {
    // Its first paragraph, its lines joined: markdown's soft breaks are spaces.
    let mut lines = prose.lines().map(str::trim).skip_while(|line| line.is_empty()).peekable();
    // A block's start is not a soft break: a list item (`- a`, `2. b`; `**b**` is not one), a
    // fence, heading, quote or table.
    let block = |line: &&str| {
        let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let numbered = digits.len() < line.len() && (digits.starts_with(". ") || digits.starts_with(") "));
        let item = ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark));
        let fence = line.starts_with("```") || line.starts_with("~~~");
        item || numbered || fence || line.starts_with(['#', '>', '|'])
    };
    let mut paragraph = vec![lines.next()?];
    while let Some(line) = lines.next_if(|line| !line.is_empty() && !block(line)) {
        paragraph.push(line);
    }
    let more = lines.any(|line| !line.is_empty());
    let line = paragraph.join(" ");
    // Markdown's marks out: a heading's `#`, a list's `-`, a quote's `>`, emphasis and code. `_`
    // stays: it is in names (`user_id`) more than around words.
    // A fence opens code, not prose: no title from it.
    if line.starts_with("```") || line.starts_with("~~~") {
        return None;
    }
    let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
    // A numbered list's mark: `1. ` or `1) `.
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let line = match line[digits..].strip_prefix(['.', ')']) {
        Some(rest) if digits > 0 && rest.starts_with(' ') => rest.trim_start(),
        _ => line,
    };
    let plain: String = clean(line).chars().filter(|c| !matches!(c, '*' | '`')).collect();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    // A sentence ends at `.`, `!` or `?` before a space; a dot inside a word (`e2e.rs`) does not.
    let end =
        words.char_indices().find(|&(n, c)| matches!(c, '.' | '!' | '?') && words[n + c.len_utf8()..].starts_with(' '));
    let sentence = end.map_or(words.as_str(), |(n, c)| &words[..n + c.len_utf8()]);
    let sentence = sentence.trim_end_matches(['.', ':']);
    if sentence.is_empty() {
        return None;
    }
    // A sentence ends only before more words: none found, and no paragraph after, is all of it.
    let all = end.is_none() && !more;
    if sentence.chars().count() <= MAX_LEAD {
        return Some((sentence.to_string(), all));
    }
    let cut: String = sentence.chars().take(MAX_LEAD).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).trim_end_matches([',', ';', ':']);
    Some((format!("{cut}…"), all))
}

/// Braille cells of `n` dots, eight to a cell, filled in reading order: `dots(10)` is `⣿⠃`.
pub fn dots(n: usize) -> String {
    const BITS: [u32; 8] = [0x01, 0x02, 0x04, 0x40, 0x08, 0x10, 0x20, 0x80];
    let cell = |k: usize| char::from_u32(0x2800 + BITS[..k].iter().sum::<u32>()).unwrap_or(' ');
    (0..n.div_ceil(8)).map(|c| cell((n - c * 8).min(8))).collect()
}

/// A running call's glyph, one a frame.
pub const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// What an answered or withdrawn card asked, for its row: its request's first line (cleaned), and
/// how long after it asked the user answered (ms), if known. Never in the state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub request: String,
    pub after: Option<u64>,
    /// Its whole request, if the card held it uncut: what "the same" compares.
    pub whole: Option<String>,
}

impl Said {
    fn bytes(&self) -> usize {
        self.request.len() + self.whole.as_ref().map_or(0, String::len)
    }

    fn of(card: &Card, at: Option<u64>) -> Self {
        let request = match &card.ask {
            Some(form) => form.questions.first().map(|q| clean(q.question.text())).unwrap_or_default(),
            None => card.request(),
        };
        let after = at.zip(card.asked).map(|(at, asked)| at.saturating_sub(asked));
        let whole = (!card.cut && card.ask.is_none()).then(|| card.detail.text().to_string());
        Said { request, after, whole }
    }
}

/// A permission request waiting for the user. Allow is refused on a `cut` card until it was
/// `expanded`: what cannot be shown in full is not approvable in one step. A question card
/// (`ask`) is never allowed as it came: only answered (`Transcript::reply`) or declined.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub ticket: u64,
    pub tool: String,
    pub label: String,
    pub detail: Text,
    pub len: usize,
    pub cut: bool,
    pub claim: Text,
    pub expanded: bool,
    pub ask: Option<Form>,
    /// When it was asked (ms since 1970), if known.
    pub asked: Option<u64>,
}

impl Card {
    /// What it asks, as its first line says it without its field's name: `git push origin main`
    /// for `command: git push origin main`; a tool's whole input, the file or page it names
    /// (`input: {"file_path": "src/a.rs", …}` is `src/a.rs`). Cleaned.
    pub fn request(&self) -> String {
        let first = self.detail.text().lines().next().unwrap_or("");
        let value = first.split_once(": ").map_or(first, |(_, value)| value);
        let input: Option<serde_json::Value> = serde_json::from_str(value).ok();
        let keys = ["file_path", "notebook_path", "path", "url"];
        let named = input.as_ref().and_then(|input| keys.iter().find_map(|key| input[key].as_str()));
        clean(named.unwrap_or(value))
    }

    /// What it wants, in words: a command as it would run (`command: git push`); any other request, its
    /// tool and label (`Edit · auth.rs`), whose payload is JSON or a change's kind.
    pub fn wants(&self) -> String {
        match self.detail.text().lines().next().unwrap_or_default().strip_prefix("command: ") {
            Some(command) => format!("Wants to run: {}", clean(command)),
            None => format!("Wants to use {} · {}", self.tool, self.label),
        }
    }

    /// True if Allow may be given now.
    pub fn allowable(&self) -> bool {
        (!self.cut || self.expanded) && self.ask.is_none()
    }
}

/// A turn under way: since when (ms since 1970), the call it waits on, and its output tokens
/// once a count arrives.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub since: u64,
    /// Its first entry's id: those from here on are its own.
    pub from: u64,
    pub tool: Option<String>,
    pub tokens: Option<u64>,
}

/// How long after a message is sent its agent shows it (`Transcript::mood`): its ring's length.
pub const SENT_MS: u64 = 600;

/// What an agent does between its calls, for the code city's icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    /// Its turn runs and no call does: the model thinks.
    Thinking,
    /// Its reply streams.
    Talking,
    /// A message was just sent to it.
    Sent,
}

/// One conversation as the drawer draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    items: VecDeque<Item>,
    next: u64,
    /// Its process was started on a machine: the number of the newest piece its agent attached (0: none).
    pub(crate) there: Option<u32>,
    /// Bumped by every change to an entry's content; kept when a watched file is read anew, so a
    /// replaced file's rows never pass for the old ones (ids start again, revisions do not).
    revision: u64,
    bytes: usize,
    /// Entries dropped from memory, oldest first: the session's file still has them.
    pub dropped: usize,
    /// Requests waiting: the first is shown, the rest queue behind it.
    pub cards: VecDeque<Card>,
    pub turn: Option<Turn>,
    /// Where each turn ended: the id its next entry took.
    pub(crate) ends: Vec<u64>,
    pub session: Option<String>,
    /// When the account's refusing window resets (ms since 1970), by its last reading (`Event::Limit`).
    pub limit_resets: Option<u64>,
    /// How full its account's windows are, by its process's readings (`Event::Windows`).
    pub limits: crate::limits::Limits,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub context: Option<u64>,
    pub window: Option<u64>,
    pub cost_micro_usd: Option<u64>,
    /// Its process runs.
    pub live: bool,
    /// Built from a session another program runs (`Model::watch_target`): read-only.
    pub watched: bool,
    /// Built from the file of a session nothing has (a restart since its agent ran): its calls
    /// and edits, to go on with. Not read-only.
    pub past: bool,
    /// A watched file read to its end once (`Event::CaughtUp`): its calls' ends since are seen
    /// as they come, so a file's call held after it ends (`activity::HOLD_MS`).
    pub caught_up: bool,
    /// Something came back from its process since it started: a turn, text, a call, a request.
    pub replied: bool,
    /// How many lines were not understood.
    pub unread: usize,
    /// What its runner did, by the user's message, oldest first.
    did: Vec<Did>,
    /// The user asked its process to stop: its end is theirs, not an error.
    pub stopping: bool,
    /// What its dial draws (`dial`).
    pub activity: Activity,
    /// Its shell calls that run, by id, their command lines: kept apart from the rows, which a
    /// long transcript drops (at most `MOST_SHELLS`, the newest).
    shells: Vec<(String, Text)>,
    /// Its sub-agent calls (`Agent`, `Task`), running or ended: at most `MAX_SUBS`, the newest.
    subs: Vec<Face>,
    /// Subtasks started and not yet ended, by the call that started them: a background shell
    /// outlives its turn, and the agent goes on when it ends. At most `MAX_SUBS`, the newest.
    open: Vec<Open>,
    /// When its agent is woken, by its own timers: they end with its process. At most `MAX_SUBS`.
    wakes: Vec<Wake>,
    /// When its last turn ended: a sleep's length counts from there (`sleeps_long`).
    rested: u64,
    /// What its agent read and searched lately: the code city's brief effects.
    pub glances: Glances,
    /// Where its time went, by station: the header's matrix hover.
    pub spent: crate::spent::Spent,
    /// The time of the session file's record being folded (`Event::Recorded`; 0: none): its
    /// calls' times are its records'. `None`: a live stream's, timed as folded.
    recorded: Option<u64>,
    /// Its items are a task's first message not yet sent, and Paused (`Transcript::preview`): no process's.
    pub preview: bool,
    /// When its last message, the user's or the agent's, came (ms since 1970; its file's record
    /// time when read from one). `None`: none yet, or a time unknown.
    pub said: Option<u64>,
}

/// The most sub-agent calls kept.
const MAX_SUBS: usize = 64;

/// The most characters kept of what a running subtask says it is.
const MAX_WAIT_LABEL: usize = 200;

/// A subtask that runs: the call that started it, what it is (the agent's words, one line, may be
/// empty) and since when. Its words go to the page alone, never in the state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    id: String,
    pub label: String,
    pub since: u64,
    /// A shell's: it works on alone, no agent in it.
    command: bool,
}

/// A wake its agent set: when, and why (its words, one line, may be empty; to the page alone,
/// never in the state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wake {
    slot: String,
    pub at: u64,
    pub reason: String,
    /// When its time was first seen past with no turn running (`wake_tick`).
    due: Option<u64>,
}

/// The slot of the one wake `ScheduleWakeup` sets: a second call replaces it.
pub const WAKEUP: &str = "wakeup";

/// A sleep at least this long is Sleeping; a shorter one stays Running, so a loop that polls
/// every few minutes does not move its row each time.
pub const SLEEP_MS: u64 = 5 * 60_000;

/// A wake this late is not coming: its task needs the user.
pub const LATE_MS: u64 = 2 * 60_000;

/// A sub-agent its agent started, as the header's faces show it: `kind` its type (`Explore`),
/// `about` its description in one line, when it started and ended. Untrusted: never in the state.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub id: String,
    /// The sub-agent that started it; `None`: the agent itself.
    pub parent: Option<String>,
    pub kind: String,
    pub about: String,
    pub since: u64,
    pub ended: Option<u64>,
}

/// The most faces the header shows; the rest are its `+n`.
pub const FACES: usize = 3;

impl Face {
    /// Its type's first letter, as its face shows it.
    pub fn letter(&self) -> String {
        self.kind.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
    }

    /// What it is (`Explore · Find every caller`) and its state at `now` (`running · 4s`).
    pub fn said(&self, now: u64) -> (String, String) {
        let (state, from) = match self.ended {
            None => ("running", self.since),
            Some(at) => ("done", at),
        };
        let time = crate::progress::duration(now.saturating_sub(from));
        (format!("{} · {}", self.kind, self.about), format!("{state} · {time}"))
    }
}

/// A sub-agent at work, for the code city: its call's id, the station of its newest running
/// call, and the file that call is at (its label), if a file's.
#[derive(Clone, Debug, PartialEq)]
pub struct SubAgent<'a> {
    pub id: &'a str,
    pub station: Option<Station>,
    /// What that call does, if on files (none: not known).
    pub act: Option<FileAct>,
    pub at: Option<&'a str>,
    pub work: Option<Work>,
}

/// What a call does to its file, for the rows on its roof in the code city.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// `now`: it runs, or ended less than `HOLD_MS` ago (most reads are too short to see).
    Read { now: bool },
    /// Lines, as its card counts them.
    Edit { added: usize, removed: usize },
}

/// The most running shell calls whose lines are kept.
const MOST_SHELLS: usize = 8;

fn told(words: &str) -> Entry {
    Entry::Peer { name: Text::new(crate::call::TALOPLEX), text: Text::new(words), msg: None, ours: true }
}

impl Transcript {
    /// A task not started: its first message as it will be sent (`text`, `images`), then Paused.
    /// `after`: the revision of the one it replaces, so its rows never pass for the old ones.
    pub fn preview(text: &str, images: Vec<Pasted>, after: u64) -> Self {
        let mut t = Transcript { preview: true, revision: after, ..Default::default() };
        t.push(Entry::User { text: Text::new(text), images });
        t.push(Entry::Notice(Notice::Paused));
        t
    }

    pub fn items(&self) -> impl DoubleEndedIterator<Item = &Item> + ExactSizeIterator {
        self.items.iter()
    }

    /// The images its rows show: their files are kept while it holds them.
    pub fn images(&self) -> impl Iterator<Item = &Pasted> {
        self.items.iter().flat_map(|item| item.entry.images())
    }

    /// The newest of its entries' revisions (`Item::rev`).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The next revision, for an entry whose content changes now.
    fn stamp(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    /// A turn runs or a request waits: nothing is sent, and the view does not switch.
    pub fn busy(&self) -> bool {
        self.turn.is_some() || !self.cards.is_empty()
    }

    /// The call a running turn waits on, for the rail's live line.
    pub fn live_label(&self) -> Option<&str> {
        self.turn.as_ref()?.tool.as_deref()
    }

    fn push(&mut self, entry: Entry) {
        self.bytes += entry.bytes();
        let rev = self.stamp();
        self.items.push_back(Item { id: self.next, rev, born: rev, there: self.there, part: false, entry });
        self.next += 1;
        self.trim();
    }

    /// Drops the oldest entries past `MAX_ITEMS` or `MAX_BYTES`; the newest always stays.
    fn trim(&mut self) {
        while self.items.len() > 1 && (self.items.len() > MAX_ITEMS || self.bytes > MAX_BYTES) {
            if let Some(gone) = self.items.pop_front() {
                self.bytes = self.bytes.saturating_sub(gone.entry.bytes());
                self.dropped += 1;
                // All that came before this message is gone: so is what the runner did then.
                if matches!(gone.entry, Entry::User { .. }) {
                    self.did.retain(|did| did.id > gone.id);
                }
            }
        }
    }

    pub fn did(&self) -> &[Did] {
        &self.did
    }

    /// Counts `what` on the row of the user's last message, made at the first.
    fn note_did(&mut self, what: String) {
        let rev = self.stamp();
        let asked = self.items.iter().rev().find(|item| matches!(item.entry, Entry::User { .. })).map(|item| item.id);
        if self.did.last().is_none_or(|did| asked > Some(did.id)) {
            self.did.push(Did { id: self.next, rev, born: rev, kinds: Vec::new() });
            self.next += 1;
        }
        if let Some(did) = self.did.last_mut() {
            did.rev = rev;
            match did.kinds.iter_mut().find(|(of, _)| *of == what) {
                Some((_, times)) => *times += 1,
                None => did.kinds.push((what, 1)),
            }
        }
    }

    /// The reply block being written is whole as it stands.
    /// A row the CLI says on its own time. Said while a reply streams, it goes before it, so the
    /// reply goes on: `Hel`, a note, `Hello` is one reply.
    fn aside(&mut self, entry: Entry) {
        self.push(entry);
        let n = self.items.len();
        if n >= 2 && matches!(self.items[n - 2].entry, Entry::Assistant { streaming: true, .. }) {
            self.items.swap(n - 2, n - 1);
        }
    }

    fn settle(&mut self) {
        let rev = self.revision + 1;
        if let Some(Item { rev: at, part, entry: Entry::Assistant { streaming: streaming @ true, .. }, .. }) =
            self.items.back_mut()
        {
            (*streaming, *part, *at, self.revision) = (false, true, rev, rev);
        }
    }

    /// The user's message, sent at `at`: a turn runs from now.
    pub fn send(&mut self, text: &str, at: u64) {
        self.send_with(text, Vec::new(), at);
    }

    /// The same, with the images pasted for it: drawn under its words.
    pub fn send_with(&mut self, text: &str, images: Vec<Pasted>, at: u64) {
        self.sends(Entry::User { text: Text::new(text), images }, at);
    }

    /// Taloplex's own words to its agent, no one's message (`call::told`): a turn as any.
    pub(crate) fn send_told(&mut self, words: &str, at: u64) {
        self.sends(told(words), at);
    }

    fn sends(&mut self, entry: Entry, at: u64) {
        if self.turn.is_some() {
            // Into the running turn: its reply streams on (`Hel`, the message, `Hello` is one) and its call stays.
            self.aside(entry);
        } else {
            // A new turn: the last limit's reading is not this one's.
            self.limit_resets = None;
            self.settle();
            self.push(entry);
            self.turn = Some(Turn { since: at, from: self.next, tool: None, tokens: None });
        }
        self.spent.turn(Some(at));
        self.activity.message(at);
        self.said = Some(at);
    }

    fn turn_over(&mut self) {
        if self.turn.take().is_some() {
            self.ends.push(self.next);
        }
    }

    /// Its task's audit was deleted: its uses of desktop windows lead to no step, and their pictures go with it.
    pub(crate) fn uses_forgotten(&mut self) {
        let rev = self.revision + 1;
        for item in &mut self.items {
            if let Entry::Notice(Notice::AppUsed { pane: crate::agent_mode::NO_PANE, at, picture, .. }) =
                &mut item.entry
            {
                (*at, *picture, item.rev, self.revision) = (0, None, rev, rev);
            }
        }
    }

    /// Its dial at `now` (ms since 1970). A watched one steps a message at a time: no clocks.
    pub fn dial(&self, now: u64) -> Dial {
        self.activity.dial(now, &self.is())
    }

    /// Its dial at `now`, a watched session that `ended` (`Model::watched_ended`) at its file's times.
    pub fn dial_ended(&self, now: u64, ended: Option<crate::activity::Ended>) -> Dial {
        let ended = ended.filter(|_| self.watched && !self.live);
        self.activity.dial(now, &Is { ended, ..self.is() })
    }

    /// Its dial's state alone: what the agent chip says while the conversation is closed.
    pub fn pulse(&self) -> Pulse {
        self.activity.pulse(&self.is())
    }

    /// What its agent does between calls, at `now`, while its turn runs: a message just sent to
    /// it (`SENT_MS`), its reply streaming, or thinking (no call running). None while a call
    /// runs, a question waits, or its turn is over.
    pub fn mood(&self, now: u64) -> Option<Mood> {
        let is = self.is();
        // A call running is shown by its call (`Station`), never a mood beside it.
        if self.activity.pulse(&is) != Pulse::Running || self.calling() {
            return None;
        }
        if self.activity.messaged_at().is_some_and(|at| now.saturating_sub(at) < SENT_MS) {
            return Some(Mood::Sent);
        }
        if self.streams() {
            return Some(Mood::Talking);
        }
        self.activity.model_lit(&is).then_some(Mood::Thinking)
    }

    /// When the message its `Mood::Sent` shows was sent.
    pub fn sent_at(&self) -> Option<u64> {
        self.activity.messaged_at()
    }

    /// Its last item is the model's reply, still streaming.
    fn streams(&self) -> bool {
        matches!(self.items.back().map(|item| &item.entry), Some(Entry::Assistant { streaming: true, .. }))
    }

    /// When its `Mood::Sent` ends, while its turn runs: for the shell to look again then.
    pub fn sent_until(&self) -> Option<u64> {
        let at = self.activity.messaged_at()?;
        (self.activity.pulse(&self.is()) == Pulse::Running).then_some(at.saturating_add(SENT_MS))
    }

    /// The share of its context window used and its level, when known (`activity::context_used`).
    pub fn context_used(&self) -> Option<(f32, crate::activity::Level)> {
        let (used, level) = crate::activity::context_used(self.context, self.window);
        used.map(|used| (used, level))
    }

    /// The station of its last call or message, running or not.
    pub fn last_station(&self) -> Option<Station> {
        self.activity.last_station()
    }

    /// The station of its agent's newest call that runs now.
    pub fn calling_station(&self) -> Option<Station> {
        self.activity.running_station()
    }

    /// What that call does, if on files.
    pub fn calling_act(&self) -> Option<FileAct> {
        self.activity.running_act()
    }

    /// A call of its agent runs now.
    pub fn calling(&self) -> bool {
        self.activity.running_label().is_some()
    }

    /// How many sub-agents its agent runs now: its `Agent` or `Task` calls that still run (one
    /// whose end never came is over once its calls are: an interrupt, an exit).
    pub fn subagents(&self) -> usize {
        self.subs.iter().filter(|face| face.parent.is_none() && self.activity.runs(&face.id)).count()
    }

    /// The sub-agents its agent runs now (its own `Agent`/`Task` calls), each with its newest
    /// running call: its station and, a file's, its label (for the code city's small icons).
    pub fn sub_agents(&self, now: u64) -> Vec<SubAgent<'_>> {
        let running = self.subs.iter().filter(|face| face.parent.is_none() && self.activity.runs(&face.id));
        running
            .map(|face| {
                let newest = self.activity.newest_of(Some(&face.id));
                let station = newest.map(|(_, station, _)| station);
                let at = newest.filter(|(_, station, _)| *station == Station::Files).map(|(.., label)| label);
                let work = at.and_then(|at| self.work(at, now, |by| by == Some(&face.id)));
                SubAgent { id: &face.id, station, act: self.activity.act_of(Some(&face.id)), at, work }
            })
            .collect()
    }

    /// What the newest call at the file `label` does to it, of those started by one `by` takes (a
    /// call's parent; none: the agent itself). A call that failed did nothing.
    pub fn work(&self, label: &str, now: u64, by: impl Fn(Option<&str>) -> bool) -> Option<Work> {
        self.items.iter().rev().find_map(|item| match &item.entry {
            Entry::Tool { parent, label: at, tool, state, diff, ended, .. }
                if at == label && *state != Call::Failed && by(parent.as_deref()) =>
            {
                match (diff, tool.as_str()) {
                    // A patch of several files is labelled by its first.
                    (Some(diff), _) => diff.files.first().map(|f| Work::Edit { added: f.added, removed: f.removed }),
                    (None, "Read") => {
                        let held = ended.is_some_and(|at| now < at + crate::activity::HOLD_MS);
                        Some(Work::Read { now: *state == Call::Running || held })
                    }
                    _ => None,
                }
            }
            _ => None,
        })
    }

    /// What its agent's newest own file call does, its label, and the lines an edit adds and removes: one that
    /// runs, else (`left`) its last call of any kind if on a file, ended well and less than `HOLD_MS` ago.
    pub(crate) fn on_file(&self, left: bool, now: u64) -> Option<(FileAct, &str, Option<(usize, usize)>)> {
        let mut own = self.items.iter().rev().filter_map(|item| match &item.entry {
            Entry::Tool { parent: None, tool, label, state, diff, ended, .. } => {
                Some((FileAct::of(tool), label.as_str(), *state, diff, *ended))
            }
            _ => None,
        });
        let held = |ended: Option<u64>| ended.is_some_and(|at| now < at + crate::activity::HOLD_MS);
        let (act, label, _, diff, _) = match left {
            true => own.next().filter(|(.., state, _, ended)| *state == Call::Done && held(*ended))?,
            false => own.find(|(act, _, state, ..)| act.is_some() && *state == Call::Running)?,
        };
        let edited = diff.as_ref().and_then(|diff| diff.files.first()).map(|f| (f.added, f.removed));
        // With no path a search is labelled by its tool's name.
        Some((act?, if FileAct::of(label).is_some() { "" } else { label }, edited))
    }

    /// The sub-agents `of` started (`None`: the agent's own) for the header's faces: the running
    /// first, then the most recently active (started or ended last). Empty while none of them
    /// runs: the faces show only then.
    pub fn faces(&self, of: Option<&str>) -> Vec<Face> {
        let mine = || self.subs.iter().filter(|face| face.parent.as_deref() == of);
        if !mine().any(|face| self.activity.runs(&face.id)) {
            return Vec::new();
        }
        // Newest first, so calls of one batch (one time) keep that order through the stable sort.
        let mut faces: Vec<Face> = mine().rev().cloned().collect();
        for face in &mut faces {
            // One whose end never came is over once its calls are (an interrupt, an exit).
            if face.ended.is_none() && !self.activity.runs(&face.id) {
                face.ended = Some(face.since);
            }
        }
        faces.sort_by_key(|face| (face.ended.is_some(), std::cmp::Reverse(face.ended.unwrap_or(face.since))));
        faces
    }

    /// A subtask it started still runs.
    pub fn waits_on_subtasks(&self) -> bool {
        !self.open.is_empty()
    }

    /// Its turn over, only background commands run (a build, a CI watch): no sub-agent or workflow, which works on.
    pub fn waits_on_commands(&self) -> bool {
        self.waiting().is_some() && self.open.iter().all(|open| open.command)
    }

    /// It goes on by itself once its turn is over: a subtask runs, or it wakes later.
    pub fn goes_on(&self) -> bool {
        self.waits_on_subtasks() || self.sleeping().is_some()
    }

    /// Its turn is over, but a background task runs and it goes on when that ends: the newest
    /// such task, and how many more. None while a turn runs or a card waits.
    pub fn waiting(&self) -> Option<(&Open, usize)> {
        let newest = self.open.last().filter(|_| self.live && !self.busy())?;
        Some((newest, self.open.len() - 1))
    }

    /// Its turn is over with nothing running, and it wakes itself: the soonest wake. None while a
    /// background task runs (`waiting`), a card waits, or its last turn failed (the user's to settle).
    pub fn sleeping(&self) -> Option<&Wake> {
        let rests = self.live && !self.busy() && self.open.is_empty() && self.pulse() == Pulse::Idle;
        self.wakes.iter().min_by_key(|wake| wake.at).filter(|_| rests)
    }

    /// When it wakes, if that was `SLEEP_MS` or more away as its turn ended. Judged from there: it
    /// does not change as the time nears.
    pub fn sleeps_long(&self) -> Option<u64> {
        self.sleeping().map(|wake| wake.at).filter(|at| at.saturating_sub(self.rested) >= SLEEP_MS)
    }

    /// When `wake_tick` has something to do next.
    pub(crate) fn wake_due(&self) -> Option<u64> {
        self.sleeping().map(|wake| wake.due.map_or(wake.at, |due| due.saturating_add(LATE_MS)))
    }

    /// Its wake's time came: noted, and `LATE_MS` on with no turn, given up. True if so. Counted
    /// from when it was seen past, so a Mac just out of sleep gives the agent's own timer its time.
    pub(crate) fn wake_tick(&mut self, now: u64) -> bool {
        if self.wake_due().is_none_or(|at| at > now) {
            return false;
        }
        let Some(first) = (0..self.wakes.len()).min_by_key(|&n| self.wakes[n].at) else { return false };
        if self.wakes[first].due.is_none() {
            self.wakes[first].due = Some(now);
            return false;
        }
        // Its other timers are no better trusted: with one left, the task would stay Sleeping.
        self.wakes.clear();
        self.push(Entry::Notice(Notice::NoWake { ended: false }));
        true
    }

    /// How many sub-agents it keeps.

    pub fn faces_kept(&self) -> usize {
        self.subs.len()
    }

    /// A sub-agent it started, at any depth, by its call's id.
    pub fn face(&self, id: &str) -> Option<&Face> {
        self.subs.iter().find(|face| face.id == id)
    }

    /// What a sub-agent does now, in one line: its newest call's label, else whether it ended.
    pub fn sub_status(&self, id: &str) -> Option<String> {
        let face = self.face(id)?;
        let last = self.items.iter().rev().find_map(|item| match &item.entry {
            Entry::Tool { parent: Some(of), label, state, task, .. } if of == id => Some((label, state.with(*task))),
            _ => None,
        });
        // As the chip's line: a label is the model's, cleaned and on one line.
        let last = last.map(|(label, state)| (clean(label).replace('\n', " "), state));
        let running = self.activity.runs(id);
        Some(match last {
            Some((label, Call::Running)) => format!("{} · {label}", face.kind),
            Some((label, _)) if running => format!("{} · last {label}", face.kind),
            _ if running => format!("{} · starting", face.kind),
            _ => format!("{} · done", face.kind),
        })
    }

    /// The command line of its newest shell call that still runs.
    pub fn shell_line(&self) -> Option<&str> {
        self.shell_of(self.activity.running_on(Station::Shell)?)
    }

    fn shell_of(&self, id: &str) -> Option<&str> {
        self.shells.iter().find(|(of, _)| of == id).map(|(_, line)| line.text())
    }

    /// Its agent's own newest call that runs (not a sub-agent's): its station, label and, a
    /// shell's, its line. For the code city, where each sub-agent's calls are its own icon's.
    pub fn own_call(&self) -> Option<(Station, &str, Option<&str>)> {
        let (id, station, label) = self.activity.newest_of(None)?;
        Some((station, label, self.shell_of(id).filter(|_| station == Station::Shell)))
    }

    /// What `own_call`'s reads or searches (`Glance`); a search's a while past its end.
    pub(crate) fn own_glance(&self, now: u64) -> Option<&crate::glance::Glance> {
        let id = self.activity.own_newest(&self.is(), now)?;
        self.glances.iter().find(|glance| glance.id == id)
    }

    /// What `own_call`'s does, if on files.
    pub fn own_act(&self) -> Option<FileAct> {
        self.activity.act_of(None)
    }

    /// A session's file followed for a code city, read-only (`Model::follows`).
    pub(crate) fn followed(n: u64) -> Self {
        Transcript { watched: true, ..Transcript::numbered(n) }
    }

    /// One with nothing in it, its revisions after this one's.
    pub(crate) fn anew(&self) -> Self {
        Transcript { revision: self.revision, ..Transcript::default() }
    }

    /// The `n`th made: its revisions are no other's, so an entry's `born` and `rev` name it among all there ever were.
    pub(crate) fn numbered(n: u64) -> Self {
        Transcript { revision: n << 32, ..Transcript::default() }
    }

    /// A followed session at work or not (`Found::works`): its turn runs while it does, as a
    /// chat's does, so its files held and its glances count.
    pub(crate) fn set_working(&mut self, working: bool, at: u64) {
        match (working, self.turn.is_some()) {
            (true, false) => self.turn = Some(Turn { since: at, from: self.next, tool: None, tokens: None }),
            (false, true) => self.turn_over(),
            _ => {}
        }
    }

    /// The one file its agent is at now (`Activity::at`).
    pub fn file_at(&self) -> Option<&str> {
        self.activity.at(&self.is())
    }

    /// The files its agent was last at, it running or not (`Activity::files_left`).
    pub fn files_left(&self) -> Vec<&str> {
        self.activity.files_left()
    }

    /// The file its agent was last at (`Activity::files_last`).
    pub fn files_last(&self) -> Vec<&str> {
        self.activity.files_last(&self.is())
    }

    /// The labels of the files its agent is at now (`Activity::files`).
    pub fn files(&self) -> Vec<(&str, bool)> {
        self.activity.files(&self.is())
    }

    /// `files`, and those held a while after their calls ended (`Activity::files_held`).
    pub fn files_held(&self, now: u64) -> Vec<(&str, bool)> {
        self.activity.files_held(&self.is(), now)
    }

    /// The newest file held at `now` (`Activity::file_held`).
    pub fn file_held(&self, now: u64) -> Option<&str> {
        self.activity.file_held(&self.is(), now)
    }

    /// When each of its files' holds ends (`Activity::holds_end`).
    pub fn holds_end(&self) -> Vec<u64> {
        self.activity.holds_end(&self.is()).collect()
    }

    fn is(&self) -> Is<'_> {
        let asking = self.cards.front().map(|card| card.label.as_str());
        let (live, watched, turn) = (self.live, self.watched && !self.live, self.turn.is_some());
        // A file's records came all at once: no clock says when its calls ran.
        let timed = !watched && (live || !self.past);
        let held = timed || (watched && self.caught_up);
        Is { live, watched, turn, asking, context: self.context, window: self.window, timed, held, ended: None }
    }

    /// A process for this conversation started (again). A resume with its earlier turns on show
    /// is one quiet divider, in place of the end just before it: one conversation, not two.
    pub fn started(&mut self, resumed: bool) {
        // Calls its file never ended (cut at a quit) ended with the process that ran them.
        if self.past {
            self.end_calls(None);
        }
        (self.live, self.watched, self.past, self.replied, self.stopping) = (true, false, false, false, false);
        // The mode of the process before: this one says its own.
        self.mode = None;
        // Its stream's events are timed as they come, no longer by its file's records.
        self.recorded = None;
        // Subtasks a past process started end with it, and its timers.
        self.open.clear();
        self.wakes.clear();
        self.stop_tasks(None);
        // Calls a watched file never ended are not this process's.
        self.activity.settle(None, 0);
        // Their time is kept to the newest event, as the hover counted it.
        self.spent.settle(self.spent.last());
        if !resumed {
            return;
        }
        let here = self.items.iter().any(|item| !matches!(item.entry, Entry::Notice(_)));
        // With its turns on show, the end just before gives way; else it stays on the record.
        let ended = match self.items.back().map(|item| &item.entry).filter(|_| here) {
            Some(&Entry::Notice(Notice::Ended { code, signal, by_user, .. })) => Some(End { code, signal, by_user }),
            _ => None,
        };
        if ended.is_some() {
            self.items.pop_back();
        }
        self.push(Entry::Notice(Notice::Resumed { here, ended }));
    }

    /// Its task's move, a row: the one that says it is being sent becomes how that went.
    pub(crate) fn moving(&mut self, to: &str, stage: MoveStage) {
        let entry = Entry::Notice(Notice::Move { to: to.to_string(), stage });
        let sending = |item: &Item| {
            let Entry::Notice(Notice::Move { stage, .. }) = &item.entry else { return false };
            matches!(stage, MoveStage::Sending | MoveStage::BackSending)
        };
        let Some(at) = self.items.iter().rposition(sending) else { return self.push(entry) };
        self.put(at, entry);
    }

    /// The branch its work is on there: on its move's row.
    pub(crate) fn moved_branch(&mut self, name: &str) {
        let moved =
            |item: &Item| matches!(&item.entry, Entry::Notice(Notice::Move { stage: MoveStage::Moved { .. }, .. }));
        let Some(at) = self.items.iter().rposition(moved) else { return };
        let Entry::Notice(Notice::Move { to, stage: MoveStage::Moved { commits, files, branch } }) =
            &self.items[at].entry
        else {
            return;
        };
        if branch.as_deref() != Some(name) {
            let stage = MoveStage::Moved { commits: *commits, files: *files, branch: Some(name.to_string()) };
            let entry = Entry::Notice(Notice::Move { to: to.clone(), stage });
            self.put(at, entry);
        }
    }

    fn put(&mut self, at: usize, entry: Entry) {
        let rev = self.stamp();
        let Some(item) = self.items.get_mut(at) else { return };
        self.bytes = (self.bytes + entry.bytes()).saturating_sub(item.entry.bytes());
        (item.rev, item.entry) = (rev, entry);
    }

    /// A use of an app pane by this conversation's task, as ottospace saw it: a row, and one use
    /// of the dial's Apps station (failed, if refused).
    pub(crate) fn app_used(&mut self, notice: Notice, label: &str, failed: bool, at: u64) {
        self.push(Entry::Notice(notice));
        self.activity.app(label, failed, at);
    }

    /// `image` is the picture of the look at `pane` served at `at`, or of what a read or an act left there: on its row, the oldest past
    /// `MAX_LOOKS` let go. False: not kept (no such look here, its row dropped, or itself the oldest).
    pub(crate) fn pictured(&mut self, pane: crate::model::PaneId, at: u64, image: Pasted) -> bool {
        let rev = self.revision + 1;
        let mut looks = Vec::new();
        let mut found = false;
        for item in &mut self.items {
            let Entry::Notice(Notice::AppUsed { what, pane: of, refused: None, at: when, picture, .. }) =
                &mut item.entry
            else {
                continue;
            };
            if !found && what.pictured() && (*of, *when) == (pane, at) && picture.is_none() {
                (*picture, item.rev, found) = (Some(image.clone()), rev, true);
            }
            if picture.is_some() {
                looks.push((picture, &mut item.rev));
            }
        }
        if !found {
            return false;
        }
        let over = looks.len().saturating_sub(MAX_LOOKS);
        for (picture, was) in looks.into_iter().take(over) {
            (*picture, *was) = (None, rev);
        }
        self.revision = rev;
        self.images().any(|kept| *kept == image)
    }

    /// Opens the first card's whole payload: Allow is possible from now on.
    pub fn expand(&mut self) {
        if let Some(card) = self.cards.front_mut() {
            card.expanded = true;
        }
    }

    /// The user's answer to the first card, at `at` (0: unknown): its ticket, or `None` (no card;
    /// Allow on a cut card not yet expanded). A card is answered once: it is gone after.
    pub fn answer(&mut self, allow: bool, at: u64) -> Option<u64> {
        self.answer_saying(allow, None, at)
    }

    /// `answer`, a Deny carrying the user's `message` to the agent (its row quotes it).
    pub fn answer_saying(&mut self, allow: bool, message: Option<String>, at: u64) -> Option<u64> {
        let card = self.cards.front().filter(|card| !allow || card.allowable())?.clone();
        self.cards.pop_front();
        let at = (at > 0).then_some(at);
        self.prompts_answered(at);
        let said = Said::of(&card, at);
        let (tool, label) = (card.tool, card.label);
        let notice = match (allow, card.ask.is_some()) {
            (_, true) => Notice::Declined,
            (true, false) => Notice::Allowed { tool, label, said },
            (false, false) => Notice::Denied { tool, label, said, message },
        };
        self.push(Entry::Notice(notice));
        Some(card.ticket)
    }

    /// The last card gone: the user's wait on prompts ends (`Spent::answered`).
    fn prompts_answered(&mut self, at: Option<u64>) {
        if self.cards.is_empty() {
            self.spent.answered(at);
        }
    }

    /// The first card's question form, to move or pick in.
    pub fn form_mut(&mut self) -> Option<&mut Form> {
        self.cards.front_mut()?.ask.as_mut()
    }

    /// ↵ on the first card, a question card: its ticket and the answers, once each question has
    /// one; it is gone after. Else `None`, and the cursor on the question unanswered.
    pub fn reply(&mut self, at: u64) -> Option<(u64, Vec<Chosen>)> {
        let chosen = self.form_mut()?.submit()?;
        self.replied_with(chosen, at)
    }

    /// The first card, a question card, answered with `picks` (`Form::choose`): as `reply`.
    /// `None` if they do not fit it.
    pub fn reply_with(&mut self, picks: &[Vec<usize>], at: u64) -> Option<(u64, Vec<Chosen>)> {
        let chosen = self.form_mut()?.choose(picks)?;
        self.replied_with(chosen, at)
    }

    pub(crate) fn replied_with(&mut self, chosen: Vec<Chosen>, at: u64) -> Option<(u64, Vec<Chosen>)> {
        let card = self.cards.pop_front()?;
        self.prompts_answered((at > 0).then_some(at));
        let form = card.ask.as_ref()?;
        // The card folds to a line: how many were answered, and the answers (drawn only).
        let note = NoteKind::Answered { answered: form.answers(), of: form.questions.len() };
        self.push(Entry::Note { note, text: Text::new(&form.summary()) });
        Some((card.ticket, chosen))
    }

    /// Folds one event in, at `at` (ms since 1970).
    pub fn fold(&mut self, event: Event, at: u64) {
        if matches!(
            event,
            Event::TurnStarted
                | Event::TextDelta { .. }
                | Event::Text { .. }
                | Event::ToolStart { .. }
                | Event::Permission { .. }
                | Event::AutoDenied { .. }
                | Event::TurnFinished { .. }
                | Event::Error { .. }
                | Event::Subtask { .. }
                | Event::SubtaskEnded { .. }
                | Event::Note { .. }
                | Event::DeniedBy { .. }
        ) {
            self.replied = true;
        }
        // The model writes: one request on the dial.
        if matches!(event, Event::TextDelta { .. } | Event::Text { .. }) {
            self.activity.step(at);
        }
        if matches!(
            event,
            Event::TextDelta { .. } | Event::Text { .. } | Event::UserText { .. } | Event::MessageElsewhere
        ) {
            self.said = self.time(at);
        }
        match event {
            Event::Started { session, model, mode } => {
                self.session = session.or(self.session.take());
                self.model = model.or(self.model.take());
                self.mode = mode.or(self.mode.take());
            }
            Event::TurnStarted => {
                if self.turn.is_none() {
                    // A reading before this turn is an earlier limit's: only this turn's says when it may go on.
                    self.limit_resets = None;
                    self.activity.turn(at);
                    self.spent.turn(self.time(at));
                    self.glances.clear();
                }
                self.turn.get_or_insert(Turn { since: at, from: self.next, tool: None, tokens: None });
            }
            Event::TextDelta { text } => match self.items.back_mut() {
                // The live reply block: it goes on.
                Some(Item { rev, entry: Entry::Assistant { text: live, streaming: true }, .. }) => {
                    let before = live.len();
                    live.push(text.text());
                    // Changed only if it grew: past `MAX_TEXT` a delta keeps nothing.
                    let grew = live.len() - before;
                    if grew > 0 {
                        self.revision += 1;
                        *rev = self.revision;
                    }
                    self.bytes += grew;
                    self.trim();
                }
                _ => self.push(Entry::Assistant { text, streaming: true }),
            },
            Event::Text { text } => match self.items.back_mut() {
                Some(Item { rev, entry: Entry::Assistant { text: live, streaming: streaming @ true }, .. }) => {
                    self.bytes = (self.bytes + text.len()).saturating_sub(live.len());
                    self.revision += 1;
                    (*live, *streaming, *rev) = (text, false, self.revision);
                    self.trim();
                }
                _ => self.push(Entry::Assistant { text, streaming: false }),
            },
            Event::ToolStart { id, parent, tool, station, label, detail, diff, gist } => {
                self.settle();
                self.activity.start_of(&id, parent.as_deref(), &tool, station, &label, at);
                self.spent.start(&id, parent.as_deref(), station, &label, self.time(at));
                self.glances.start(&id, &tool, station, detail.text());
                // A watched file's sub-agent start names no parent (`Some("")`): no face. One id is
                // one face; a call its own parent has none (no loop to walk).
                let known = self.subs.iter().any(|face| face.id == id);
                if matches!(tool.as_str(), "Agent" | "Task") && parent.as_deref() != Some("") && !known {
                    if self.subs.len() == MAX_SUBS {
                        // The oldest that no longer runs goes first: a long one outlives many short.
                        let activity = &self.activity;
                        let gone = self.subs.iter().position(|face| !activity.runs(&face.id)).unwrap_or(0);
                        self.subs.remove(gone);
                    }
                    let about = gist.as_ref().map(|gist| gist.line(None)).unwrap_or_default();
                    let (kind, mine) = (label.clone(), parent.clone().filter(|of| *of != id));
                    self.subs.push(Face { id: id.clone(), parent: mine, kind, about, since: at, ended: None });
                }
                if station == Station::Shell {
                    if self.shells.len() == MOST_SHELLS {
                        self.shells.remove(0);
                    }
                    self.shells.push((id.clone(), detail.clone()));
                }
                if let Some(turn) = &mut self.turn {
                    turn.tool = Some(label.clone());
                }
                let (state, since) = (Call::Running, self.time(at));
                self.push(Entry::Tool {
                    id,
                    parent,
                    tool,
                    label,
                    detail,
                    state,
                    task: None,
                    diff,
                    gist,
                    output: None,
                    since,
                    ended: None,
                });
            }
            Event::ToolEnd { id, failed, output } => {
                self.activity.end(&id, failed, at);
                self.spent.end(&id, self.time(at));
                self.glances.end(&id, output.as_ref().map(Text::text));
                self.shells.retain(|(of, _)| *of != id);
                if let Some(face) = self.subs.iter_mut().find(|face| face.id == id) {
                    face.ended = Some(at);
                }
                let rev = self.revision + 1;
                let when = self.time(at);
                let call = self.items.iter_mut().rev().find_map(|item| match &mut item.entry {
                    Entry::Tool { id: of, tool, state, gist, output, ended, .. } if *of == id => {
                        Some((&mut item.rev, &*tool, state, gist, output, ended))
                    }
                    _ => None,
                });
                let mut grew = 0;
                if let Some((at, tool, state, gist, kept, ended)) = call {
                    (*at, self.revision) = (rev, rev);
                    *state = if failed { Call::Failed } else { Call::Done };
                    *ended = (*ended).max(when);
                    // Only a command's row opens on what it printed; a proof's reply names its piece,
                    // a message's its draft.
                    let command = gist.as_ref().is_some_and(|gist| gist.kind == gist::Kind::Command);
                    let proof = keeps_reply(tool);
                    let keeps = |output: &Text| (command || proof) && !output.is_empty() && kept.is_none();
                    if let Some(output) = output.filter(keeps) {
                        grew = output.len();
                        *kept = Some(output);
                    }
                }
                // A watched file's Agent call is two rows of one id (its call, its sub-agent): its
                // end ends both, or the first would run, and count, for ever.
                let older = self.items.iter_mut().rev().filter_map(|item| match &mut item.entry {
                    Entry::Tool { id: of, state: state @ Call::Running, ended, .. } if *of == id => {
                        Some((&mut item.rev, state, ended))
                    }
                    _ => None,
                });
                for (at, state, ended) in older {
                    (*state, *ended) = (if failed { Call::Failed } else { Call::Done }, (*ended).max(when));
                    (*at, self.revision) = (rev, rev);
                }
                if grew > 0 {
                    self.bytes += grew;
                    self.trim();
                }
                // Another call that still runs is what the turn waits on now.
                let still = self.activity.running_label().map(str::to_string);
                if let Some(turn) = &mut self.turn {
                    turn.tool = still;
                }
            }
            // The call that started it runs on in its row; with no row, a note says so.
            Event::Subtask { id, description } => {
                if let Some(id) = id.clone().filter(|id| !self.open.iter().any(|open| open.id == *id)) {
                    let label = crate::working::waits_on(Some(description.text())).unwrap_or_default();
                    let label = label.chars().take(MAX_WAIT_LABEL).collect();
                    let command = self.shells.iter().any(|(of, _)| *of == id);
                    self.open.push(Open { id, label, since: self.time(at).unwrap_or(at), command });
                    let over = self.open.len().saturating_sub(MAX_SUBS);
                    self.open.drain(..over);
                }
                if !self.task(id.as_deref(), Task::Runs, None) {
                    self.aside(Entry::Note { note: NoteKind::Subtask, text: description });
                }
            }
            Event::SubtaskEnded { id, status, summary } => {
                self.open.retain(|open| Some(&open.id) != id.as_ref());
                // Only a completed one says nothing more: a failure or a stop keeps its why.
                let when = self.time(at);
                if !self.task(id.as_deref(), Task::Ended(status), when) || status != Status::Completed {
                    self.aside(Entry::Note { note: NoteKind::Ended { status }, text: summary })
                }
            }
            Event::Wakes { slot, at, reason } => {
                self.wakes.retain(|wake| wake.slot != slot);
                let reason = crate::working::waits_on(Some(reason.text())).unwrap_or_default();
                let reason = reason.chars().take(MAX_WAIT_LABEL).collect();
                self.wakes.push(Wake { slot, at, reason, due: None });
                let over = self.wakes.len().saturating_sub(MAX_SUBS);
                self.wakes.drain(..over);
            }
            Event::WakeOver { slot: Some(slot) } => self.wakes.retain(|wake| wake.slot != slot),
            // Not said which: only one already due, or a repeating schedule's fire would end another's.
            Event::WakeOver { slot: None } => {
                let due = |wake: &Wake| wake.slot != WAKEUP && wake.at <= at;
                let first = (0..self.wakes.len()).filter(|&n| due(&self.wakes[n])).min_by_key(|&n| self.wakes[n].at);
                first.map(|n| self.wakes.remove(n));
            }
            // It may come mid-reply: the turn goes on.
            Event::Peer { name, text, msg } => self.aside(Entry::Peer { name, text, msg, ours: false }),
            Event::Note { text } => self.aside(Entry::Note { note: NoteKind::Notification, text }),
            Event::DeniedBy { tool, by } => self.aside(Entry::Notice(Notice::DeniedBy { tool, by })),
            Event::ModelFallback { from, to } => {
                self.model = Some(to.clone());
                self.aside(Entry::Notice(Notice::ModelFallback { from, to }));
            }
            Event::Permission { ticket, tool, label, detail, len, cut, claim, questions } => {
                if !self.cards.iter().any(|card| card.ticket == ticket) && self.cards.len() < MAX_CARDS {
                    self.settle();
                    let ask = Form::new(questions);
                    let asked = self.time(at);
                    let card = Card { ticket, tool, label, detail, len, cut, claim, expanded: false, ask, asked };
                    self.cards.push_back(card);
                    self.spent.ask(asked);
                }
            }
            Event::PermissionClosed { ticket } => {
                // Taken back unanswered: a row says so (the page draws it stale until the turn ends).
                if let Some(at_card) = self.cards.iter().position(|card| card.ticket == ticket)
                    && let Some(card) = self.cards.remove(at_card)
                {
                    let said = Said::of(&card, None);
                    let question = card.ask.is_some();
                    self.push(Entry::Notice(Notice::Withdrawn { tool: card.tool, label: card.label, question, said }));
                }
                self.prompts_answered(self.time(at));
            }
            Event::AutoDenied { tool, label, reason, detail } => {
                self.push(Entry::AutoDenied { tool, label, reason, detail })
            }
            Event::Usage { context, window, cost_micro_usd, output } => {
                // The runner's latest count wins: an estimate gives way to the real one.
                if let (Some(output), Some(turn)) = (output, &mut self.turn) {
                    turn.tokens = Some(output);
                }
                // A watched model request: its file says no more of it. Live, its replies and calls say it.
                if context.is_some() && (self.watched || self.past) {
                    self.activity.step(at);
                }
                self.context = context.or(self.context);
                self.window = window.or(self.window);
                self.cost_micro_usd = cost_micro_usd.or(self.cost_micro_usd);
            }
            Event::Compaction => self.push(Entry::Notice(Notice::Compacted)),
            Event::Limit { resets } => self.limit_resets = resets,
            Event::Windows { windows, whole } => self.limits.read(windows, whole, at),
            Event::TurnFinished { outcome } => {
                self.settle();
                self.end_calls(self.time(at));
                self.turn_over();
                self.cards = VecDeque::new();
                self.rested = at;
                self.wakes.iter_mut().for_each(|wake| wake.due = None);
                let failed = match &outcome {
                    Outcome::Failed { kind } => Some(kind.clone()),
                    _ => None,
                };
                self.activity.settle(failed, at);
                self.spent.settle(self.time(at));
                match outcome {
                    Outcome::Completed => {}
                    Outcome::Interrupted => self.push(Entry::Notice(Notice::Interrupted)),
                    Outcome::Failed { kind } => self.push(Entry::Notice(Notice::Failed { kind })),
                }
            }
            Event::Error { kind, retrying } => {
                if !retrying {
                    self.activity.failed(&kind);
                }
                // Nothing more comes for the reply: whole as it stands (a held table row shows). Tried again, it is another.
                self.settle();
                self.push(Entry::Notice(Notice::Error { kind, retrying }))
            }
            Event::Exited { code, signal, details } => {
                let when = self.time(at);
                self.settle();
                self.end_calls(when);
                // Asked before `live` ends: only one that slept has a wake to miss.
                let slept = self.sleeping().is_some();
                self.turn_over();
                (self.cards, self.live) = (VecDeque::new(), false);
                self.open.clear();
                self.wakes.clear();
                self.stop_tasks(when);
                let by_user = std::mem::take(&mut self.stopping);
                if slept && !by_user {
                    self.push(Entry::Notice(Notice::NoWake { ended: true }));
                }
                // An end the user did not ask for, by a code or a signal, is the dial's error.
                let fault = match (code, signal) {
                    (_, Some(signal)) => Some(format!("signal {signal}")),
                    (Some(code), None) if code != 0 => Some(format!("exit {code}")),
                    _ => None,
                };
                self.activity.settle(fault.filter(|_| !by_user), at);
                self.spent.settle(when);
                self.push(Entry::Notice(Notice::Ended { code, signal, replied: self.replied, details, by_user }));
            }
            Event::Unknown { kind } => {
                self.unread += 1;
                // One row a kind since the user's last message: a chatty one must not push out the chat.
                let rev = self.revision + 1;
                let since = self.items.iter_mut().rev().take_while(|i| !matches!(i.entry, Entry::User { .. }));
                let mut row = since.filter_map(|item| match &mut item.entry {
                    Entry::Note { note: NoteKind::Unknown { times }, text } if text.text() == kind => {
                        Some((&mut item.rev, times))
                    }
                    _ => None,
                });
                match row.next() {
                    Some((at, times)) => {
                        *times += 1;
                        (*at, self.revision) = (rev, rev);
                    }
                    None => self.aside(Entry::Note { note: NoteKind::Unknown { times: 1 }, text: Text::new(&kind) }),
                }
            }
            // Only a watched transcript is rebuilt; a live one is the stream's.
            Event::WatchFromStart if !self.live => {
                *self = Transcript { watched: !self.past, past: self.past, ..self.anew() }
            }
            Event::WatchFromStart => {}
            // Its history played nothing: glances and holds start from here.
            Event::CaughtUp => {
                self.caught_up = true;
                self.glances.clear();
                self.activity.clear_holds();
            }
            Event::Did { what } => self.note_did(what),
            Event::Hook => {
                self.activity.hook(at);
                self.note_did("Hook ran".into());
            }
            Event::Recorded { at } => {
                self.recorded = Some(at);
                // Any record with a time, a reply's too, is as far as a file's open calls count.
                self.spent.seen(self.time(at));
            }
            Event::MessageElsewhere => {
                self.message_there(at);
                self.push(Entry::Notice(if self.past { Notice::MessageBefore } else { Notice::MessageElsewhere }));
            }
            Event::UserText { text, images } => {
                self.message_there(at);
                // A round's (`call::told`): as it was drawn when sent.
                let text = match crate::call::heard(text.text()) {
                    Some(("", words)) => return self.push(told(words)),
                    Some((message, _)) => Text::new(message),
                    None => text,
                };
                // A comment's notes went to the agent after the words: never shown as the user's. An
                // agent's message has none: a heading in it is its own words.
                let whole = crate::drafts::from_agent(text.text());
                let words = if whole { text.text() } else { crate::capture::without_comments(text.text()) };
                let text = if words.len() == text.text().len() { text } else { Text::new(words) };
                self.push(Entry::User { text, images });
            }
        }
    }

    /// When an event folded at `at` happened: its file record's time, else `at`.
    fn time(&self, at: u64) -> Option<u64> {
        match self.recorded {
            Some(0) => None,
            Some(recorded) => Some(recorded),
            None => Some(at),
        }
    }

    /// A new message in a watched session's file: its calls before it are over.
    fn message_there(&mut self, at: u64) {
        self.activity.settle(None, at);
        self.activity.message(at);
        let when = self.time(at);
        self.spent.settle(when);
        self.spent.turn(when);
        self.settle();
    }

    /// Sets the task of the call `id`'s row, and its end `when` it ended; false if no row has that id.
    fn task(&mut self, id: Option<&str>, to: Task, when: Option<u64>) -> bool {
        // The newest row with that id, as `ToolEnd` finds it.
        let rev = self.revision + 1;
        let row = self.items.iter_mut().rev().find_map(|item| match &mut item.entry {
            Entry::Tool { id: of, task, ended, .. } if Some(of.as_str()) == id => Some((&mut item.rev, task, ended)),
            _ => None,
        });
        let Some((at, task, ended)) = row else { return false };
        (*task, *at, self.revision) = (Some(to), rev, rev);
        *ended = (*ended).max(when);
        true
    }

    /// Tasks still running when their process ends never finished: failed, as `end_calls`'s calls,
    /// ended `when` (`None`: unknown).
    fn stop_tasks(&mut self, when: Option<u64>) {
        let rev = self.revision + 1;
        for item in &mut self.items {
            if let Entry::Tool { task: task @ Some(Task::Runs), ended, .. } = &mut item.entry {
                (*task, *ended) = (Some(Task::Ended(Status::Failed)), when);
                (item.rev, self.revision) = (rev, rev);
            }
        }
    }

    /// A watched session that ended (`Model::watched_ended`): calls and subtasks its file never
    /// closed ended with it, as a resume ends them (`started`).
    pub(crate) fn ended_there(&mut self) {
        self.end_calls(None);
        self.stop_tasks(None);
        // Its sub-agents' faces and the dial's running calls with them.
        self.open.clear();
        self.activity.settle(None, 0);
    }

    /// The newest file record's time folded (`Event::Recorded`), if any.
    pub(crate) fn recorded_at(&self) -> Option<u64> {
        self.recorded.filter(|at| *at > 0)
    }

    /// Calls still running when their turn ends never finished: shown as failed, ended `when`
    /// (a task's end, already there, stays: its row shows the task).
    fn end_calls(&mut self, when: Option<u64>) {
        let rev = self.revision + 1;
        for item in &mut self.items {
            if let Entry::Tool { state: state @ Call::Running, ended, .. } = &mut item.entry {
                (*state, *ended) = (Call::Failed, ended.or(when));
                (item.rev, self.revision) = (rev, rev);
            }
        }
    }

    /// What the socket's state says of it: structure, counts and labels, never its text.
    pub fn summary(&self) -> Summary {
        let items = drawn(self.items.iter().collect());
        let entries = items.iter().map(|item| Shape::of(&item.entry)).collect();
        let groups = groups(&items, |_| false).into_iter().map(|group| {
            let running = group.calls.iter().filter(|call| **call == Call::Running).count();
            GroupShape {
                at: group.items.start,
                entries: group.items.len(),
                calls: group.calls.len(),
                running,
                failed: group.calls.iter().filter(|call| **call == Call::Failed).count(),
                took_ms: group.took(&items, 0).filter(|_| running == 0),
            }
        });
        let cards = self.cards.iter().map(|card| CardShape {
            tool: card.tool.clone(),
            label: card.label.clone(),
            cut: card.cut,
            expanded: card.expanded,
            len: card.len,
            ask: card.ask.as_ref().map(Form::shape),
        });
        Summary {
            entries,
            groups: groups.collect(),
            dropped: self.dropped,
            cards: cards.collect(),
            turn: self.turn.as_ref().map(|turn| turn.tool.clone().unwrap_or_default()),
            model: self.model.clone(),
            mode: self.mode.clone(),
            session: self.session.clone(),
            context: self.context,
            window: self.window,
            live: self.live,
            watched: self.watched,
            not_understood: self.unread,
        }
    }
}

/// A transcript as the state reply has it. No text of the model's or a tool's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub entries: Vec<Shape>,
    /// Runs of calls drawn as one row (`groups`), never a title.
    pub groups: Vec<GroupShape>,
    pub dropped: usize,
    pub cards: Vec<CardShape>,
    /// A turn runs: the label of the call it waits on, else empty.
    pub turn: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub session: Option<String>,
    pub context: Option<u64>,
    pub window: Option<u64>,
    pub live: bool,
    pub watched: bool,
    /// Lines the runner sent that no rule reads: a count, never what they said.
    pub not_understood: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Shape {
    User {
        bytes: usize,
    },
    Peer {
        bytes: usize,
    },
    Assistant {
        bytes: usize,
        streaming: bool,
    },
    /// `summary`: what its row shows, by kind and lines (`gist::Shape`), never its words.
    /// `took_ms`: how long it took, once ended and known.
    Tool {
        tool: String,
        label: String,
        state: Call,
        sub: bool,
        diff: Option<DiffShape>,
        summary: Option<gist::Shape>,
        took_ms: Option<u64>,
    },
    Note {
        #[serde(flatten)]
        note: NoteKind,
        bytes: usize,
    },
    AutoDenied {
        tool: String,
        label: String,
        reason: String,
    },
    Notice(Notice),
}

impl Shape {
    fn of(entry: &Entry) -> Self {
        match entry {
            Entry::User { text, .. } => Shape::User { bytes: text.len() },
            Entry::Peer { text, .. } => Shape::Peer { bytes: text.len() },
            Entry::Assistant { text, streaming } => Shape::Assistant { bytes: text.len(), streaming: *streaming },
            Entry::Tool { tool, label, state, task, parent, diff, gist, .. } => Shape::Tool {
                tool: tool.clone(),
                label: label.clone(),
                state: state.with(*task),
                sub: parent.is_some(),
                diff: diff.as_ref().map(Diff::shape),
                summary: gist.as_ref().map(Gist::shape),
                took_ms: entry.took(0).filter(|(_, running)| !running).map(|(ms, _)| ms),
            },
            Entry::Note { note, text } => Shape::Note { note: *note, bytes: text.len() },
            Entry::AutoDenied { tool, label, reason, .. } => {
                Shape::AutoDenied { tool: tool.clone(), label: label.clone(), reason: reason.clone() }
            }
            Entry::Notice(notice) => Shape::Notice(notice.clone()),
        }
    }
}

/// A group as the state has it: its first entry (in `entries`), how many entries and calls, of
/// the calls how many run and how many failed, and how long it took once none runs, if known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupShape {
    pub at: usize,
    pub entries: usize,
    pub calls: usize,
    pub running: usize,
    pub failed: usize,
    pub took_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CardShape {
    pub tool: String,
    pub label: String,
    pub cut: bool,
    pub expanded: bool,
    pub len: usize,
    /// A question card's shape: counts, picks and the cursor. Null for a permission.
    pub ask: Option<FormShape>,
}

#[cfg(test)]
mod tests {
    /// `c` a call, `s` a sub-agent's call (its `Agent` call the last `c`), `o` a resumed sub-agent's
    /// (its `Agent` call far back), `x` a failed call, `r` a running one, `t` text.
    fn run(of: &str) -> Vec<Item> {
        let call = |n: usize, parent: Option<&str>, state| Entry::Tool {
            id: format!("t{n}"),
            parent: parent.map(str::to_string),
            tool: "Bash".into(),
            label: "ls".into(),
            detail: Text::default(),
            state,
            task: None,
            diff: None,
            gist: gist::claude("Bash", &serde_json::json!({"command": "ls", "description": format!("Look {n}")})),
            output: None,
            since: None,
            ended: None,
        };
        let entry = |(n, c): (usize, char)| match c {
            'c' => call(n, None, Call::Done),
            'x' => call(n, None, Call::Failed),
            'r' => call(n, None, Call::Running),
            's' => {
                let last = of[..n].rfind('c').map(|at| format!("t{at}"));
                call(n, Some(last.as_deref().unwrap_or("gone")), Call::Done)
            }
            'o' => call(n, Some("gone"), Call::Done),
            _ => Entry::Assistant { text: Text::new("said"), streaming: false },
        };
        of.chars()
            .enumerate()
            .map(|(n, c)| Item { id: n as u64, rev: 0, born: 0, there: None, part: false, entry: entry((n, c)) })
            .collect()
    }

    fn grouped(of: &str) -> Vec<(std::ops::Range<usize>, usize)> {
        let items = run(of);
        let items: Vec<&Item> = items.iter().collect();
        groups(&items, |_| false).into_iter().map(|group| (group.items, group.calls.len())).collect()
    }

    #[test]
    fn a_run_of_two_or_more_calls_is_one_group_and_one_call_a_row() {
        assert_eq!(grouped("tctcct"), [(3..5, 2)]);
        assert_eq!(grouped("ccc"), [(0..3, 3)]);
        assert_eq!(grouped("tcxtrct"), [(1..3, 2), (4..6, 2)]);
        assert!(grouped("tctct").is_empty());
    }

    #[test]
    fn a_run_of_uses_of_one_pane_is_one_row_and_a_refused_one_its_own() {
        use crate::agent_mode::AppUse::{self, Click, Look, Read};
        let used = |what: AppUse, pane, refused: Option<&str>| {
            let (app, refused) = ("a web page".into(), refused.map(String::from));
            Entry::Notice(Notice::AppUsed { what, app, pane, refused, at: 0, picture: None })
        };
        let said = Entry::Assistant { text: Text::new("said"), streaming: false };
        let entries = [
            used(Click, 3, None),
            used(Click, 3, None),
            used(Look, 3, None),
            used(Click, 3, None),
            used(Read, 4, None),
            used(Read, 4, Some("off")),
            used(Read, 4, None),
            said,
            used(Read, 4, None),
        ];
        let items: Vec<Item> = entries
            .into_iter()
            .enumerate()
            .map(|(n, entry)| Item { id: n as u64, rev: 0, born: 0, there: None, part: false, entry })
            .collect();
        let runs = uses(&items.iter().collect::<Vec<_>>());
        let drawn: Vec<_> = runs
            .iter()
            .map(|run| {
                let steps = run.steps.iter().map(Step::said).collect::<Vec<_>>().join(", ");
                (run.items.clone(), run.pane, steps, run.refused.as_deref())
            })
            .collect();
        assert_eq!(
            drawn,
            [
                (0..4, 3, "Clicked ×2, Looked, Clicked".into(), None),
                (4..5, 4, "Read".into(), None),
                (5..6, 4, "Read".into(), Some("off")),
                (6..7, 4, "Read".into(), None),
                (8..9, 4, "Read".into(), None),
            ]
        );
        assert_eq!(runs[0].app, "Web page");
        assert_eq!(runs[0].steps.iter().map(|step| step.acts).collect::<Vec<_>>(), [true, false, true]);
    }

    #[test]
    fn uses_between_an_agents_calls_split_neither_the_calls_nor_themselves() {
        use crate::agent_mode::AppUse::Click;
        // Call, use, call, use, prose, call, use: as an agent that clicks one call at a time.
        let mut items = run("cccctcc");
        for n in [1, 3, 6] {
            let app = crate::agent_mode::WEB_PAGE.into();
            items[n].entry =
                Entry::Notice(Notice::AppUsed { what: Click, app, pane: 3, refused: None, at: 0, picture: None });
        }
        let items = drawn(items.iter().collect());
        assert_eq!(items.iter().map(|item| item.id).collect::<Vec<_>>(), [0, 2, 1, 3, 4, 5, 6]);
        assert_eq!(groups(&items, |_| false).into_iter().map(|group| group.items).collect::<Vec<_>>(), [0..2]);
        let said: Vec<_> = uses(&items).into_iter().map(|run| (run.items, run.steps[0].said())).collect();
        assert_eq!(said, [(2..4, "Clicked ×2".into()), (6..7, "Clicked".into())]);
    }

    #[test]
    fn a_looks_picture_is_on_its_own_look_and_the_oldest_go_past_the_most() {
        use crate::agent_mode::AppUse::{Look, Press, Read, Scroll};
        let image = |n: u64| Pasted::new(&format!("{n:016x}"), "png").expect("a name");
        let mut t = Transcript::default();
        let used = |t: &mut Transcript, what, at, refused: Option<&str>| {
            let (app, refused) = ("Mail".into(), refused.map(String::from));
            t.app_used(Notice::AppUsed { what, app, pane: 3, refused, at, picture: None }, "looked", false, at);
        };
        used(&mut t, Look, 1, None);
        used(&mut t, Scroll, 2, None);
        used(&mut t, Look, 3, None);
        used(&mut t, Look, 4, Some("off"));
        // The second look's came first: each on its own; none for a scroll, a refusal or another pane.
        assert!(t.pictured(3, 3, image(3)) && t.pictured(3, 1, image(1)));
        assert!(![(3, 2), (3, 4), (4, 1), (3, 1)].into_iter().any(|(pane, at)| t.pictured(pane, at, image(9))));
        let ids: Vec<u64> = t.items().map(|item| item.id).collect();
        let runs = uses(&t.items().collect::<Vec<_>>());
        let looks: Vec<_> = runs[0].looks.iter().map(|look| (look.id, look.image.clone())).collect();
        assert_eq!(looks, [(ids[0], image(1)), (ids[2], image(3))]);
        // What a read and an act left there too.
        for at in 10..10 + MAX_LOOKS as u64 {
            used(&mut t, [Read, Press][at as usize % 2], at, None);
            assert!(t.pictured(3, at, image(at)));
        }
        assert_eq!(t.images().count(), MAX_LOOKS);
        assert_eq!(t.images().next(), Some(&image(10)), "the two oldest went");
        // A late one, older than the most kept: let go at once, and said so (its file goes).
        assert!(!t.pictured(3, 1, image(1)));
        assert_eq!(t.images().count(), MAX_LOOKS);
    }

    #[test]
    fn a_sub_agents_calls_go_with_their_run_and_start_none() {
        // Inside a run, and at its end: its members.
        assert_eq!(grouped("tcsscst"), [(1..6, 2)]);
        assert_eq!(grouped("tcss"), []);
    }

    #[test]
    fn a_resumed_sub_agents_calls_group_as_the_agents_own() {
        // Its `Agent` call far back (resumed by SendMessage): its calls count, alone or after one.
        assert_eq!(grouped("toooot"), [(1..5, 4)]);
        assert_eq!(grouped("tcooo"), [(1..5, 4)]);
        assert_eq!(grouped("tocsc"), [(1..5, 3)]);
        assert!(grouped("tot").is_empty());
        // Titled by the sub-agent's description, its call found earlier; else the first call's.
        let mut items = run("ctoo");
        items[1].entry = Entry::User { text: Text::new("go on"), images: Vec::new() };
        let agent = Entry::Tool {
            id: "gone".into(),
            parent: None,
            tool: "Agent".into(),
            label: "Agent".into(),
            detail: Text::default(),
            state: Call::Done,
            task: None,
            diff: None,
            gist: gist::claude("Agent", &serde_json::json!({"description": "Map the city", "prompt": "p"})),
            output: None,
            since: None,
            ended: None,
        };
        items[0].entry = agent.clone();
        let refs: Vec<&Item> = items.iter().collect();
        assert_eq!(groups(&refs, |_| false)[0].title.as_deref(), Some("Map the city"));
        let refs: Vec<&Item> = items[2..].iter().collect();
        assert_eq!(groups(&refs, |_| false)[0].title.as_deref(), Some("Look 2"));
        // Led by a call with no description (SendMessage): the sub-agent's still.
        let mut items = run("ctcoo");
        items[0].entry = agent.clone();
        items[1].entry = Entry::User { text: Text::new("go on"), images: Vec::new() };
        if let Entry::Tool { gist, .. } = &mut items[2].entry {
            *gist = None;
        }
        let refs: Vec<&Item> = items.iter().collect();
        assert_eq!(groups(&refs, |_| false)[0].title.as_deref(), Some("Map the city"));
    }

    #[test]
    fn a_groups_title_is_the_prose_before_it_else_its_first_calls_description() {
        // The prose just before: its first sentence.
        let mut items = run("txrc");
        items[0].entry = Entry::Assistant { text: Text::new("Now the tests. They take long."), streaming: false };
        let refs: Vec<&Item> = items.iter().collect();
        let group = groups(&refs, |_| false).remove(0);
        assert_eq!(group.title.as_deref(), Some("Now the tests"));
        assert_eq!(group.calls, [Call::Failed, Call::Running, Call::Done]);
        // Prose of that one sentence, drawn just above: not said again; the first call's description.
        items[0].entry = Entry::Assistant { text: Text::new("Now the tests."), streaming: false };
        let refs: Vec<&Item> = items.iter().collect();
        assert_eq!(groups(&refs, |_| false)[0].title.as_deref(), Some("Look 1"));
        // No prose just before (a call ends the run before it): the first call's description.
        let items = run("xrc");
        let refs: Vec<&Item> = items.iter().collect();
        assert_eq!(groups(&refs, |_| false)[0].title.as_deref(), Some("Look 0"));
        let mut items = run("cc");
        if let Entry::Tool { gist, .. } = &mut items[0].entry {
            *gist = None;
        }
        let items: Vec<&Item> = items.iter().collect();
        assert_eq!(groups(&items, |_| false)[0].title, None, "no description: the shell says how many");
    }

    #[test]
    fn a_lead_is_the_first_sentence_plain_and_cut_at_a_word() {
        let first = |prose: &str| lead(prose).map(|(said, _)| said);
        assert_eq!(first("Let me run the tests:\n\nmore").as_deref(), Some("Let me run the tests"));
        assert_eq!(first("1. Run the tests\n2. Fix").as_deref(), Some("Run the tests"));
        assert_eq!(first("```bash\nls\n```"), None);
        // A block after it, with no blank line between, is not its words; emphasis is.
        assert_eq!(first("Let me check:\n```bash\nls -la\n```").as_deref(), Some("Let me check"));
        assert_eq!(first("Done\n## Plan").as_deref(), Some("Done"));
        assert_eq!(first("I'll check\n**both** paths.").as_deref(), Some("I'll check both paths"));
        // A soft break is a space; a name keeps its `_`.
        assert_eq!(first("I'll check\n`user_id` first. Then rerun.").as_deref(), Some("I'll check user_id first"));
        assert_eq!(first("## **Checking** `e2e.rs` now. Then more.").as_deref(), Some("Checking e2e.rs now"));
        assert_eq!(first("Done!  Next"), Some("Done!".into()));
        assert_eq!(first("  \n\n"), None);
        assert_eq!(first("..."), None);
        let long = "I'll record the before and after shots of the task fill, then build the PR's pictures from them.";
        let said = first(long).unwrap_or_default();
        assert_eq!(said, "I'll record the before and after shots of the task fill, then build the…");
        assert!(said.chars().count() <= MAX_LEAD + 1);
        // Control characters out, as every drawn text.
        assert_eq!(first("a\u{1b}[31mred").as_deref(), Some("ared"));
        // All of the prose, or more after it.
        assert_eq!(lead("Let me run the tests."), Some(("Let me run the tests".into(), true)));
        assert_eq!(lead("I'll check\nboth paths:"), Some(("I'll check both paths".into(), true)));
        assert_eq!(lead(long).map(|(_, all)| all), Some(true), "cut, still all of it");
        assert_eq!(lead("Now the tests. They take long.").map(|(_, all)| all), Some(false));
        assert_eq!(lead("Let me check:\n```bash\nls\n```").map(|(_, all)| all), Some(false));
    }

    #[test]
    fn a_group_is_open_while_any_of_its_rows_is_opened_and_never_by_itself() {
        let items = run("tcxtcct");
        let items: Vec<&Item> = items.iter().collect();
        let open = |opened: &[u64]| -> Vec<bool> {
            groups(&items, |id| opened.contains(&id)).into_iter().map(|group| group.open).collect()
        };
        // A failure opens nothing.
        assert_eq!(open(&[]), [false, false]);
        // A row the user opened before the next call made it a group keeps its group open.
        assert_eq!(open(&[1]), [true, false]);
        assert_eq!(open(&[5]), [false, true]);
        // Rows outside any group open none.
        assert_eq!(open(&[0, 3, 6]), [false, false]);
    }

    #[test]
    fn dots_fill_cells_of_eight_in_braille_order() {
        assert_eq!(dots(0), "");
        assert_eq!(dots(1), "⠁");
        assert_eq!(dots(3), "⠇");
        assert_eq!(dots(4), "⡇");
        assert_eq!(dots(8), "⣿");
        assert_eq!(dots(10), "⣿⠃");
        assert_eq!(dots(20).chars().count(), 3);
    }

    #[test]
    fn the_summary_has_each_group_by_counts_never_its_title() {
        let mut t = Transcript::default();
        for (n, failed) in [(0, false), (1, true)] {
            let gist = gist::claude("Bash", &serde_json::json!({"command": "ls", "description": "Secret title"}));
            let id = format!("a{n}");
            let start = Event::ToolStart {
                id: id.clone(),
                parent: None,
                tool: "Bash".into(),
                station: crate::activity::Station::Shell,
                label: "ls".into(),
                detail: text("ls"),
                diff: None,
                gist,
            };
            t.fold(start, n);
            t.fold(Event::ToolEnd { id, failed, output: None }, n);
        }
        let summary = serde_json::to_value(t.summary()).unwrap();
        assert_eq!(
            summary["groups"],
            serde_json::json!([{"at": 0, "entries": 2, "calls": 2, "running": 0, "failed": 1, "took_ms": 1}])
        );
        assert_eq!(summary["entries"][0]["took_ms"], 0);
        assert!(!summary.to_string().contains("Secret"));
    }

    fn call_start(id: &str) -> Event {
        Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "ls".into(),
            detail: text("ls"),
            diff: None,
            gist: None,
        }
    }

    fn call_end(id: &str) -> Event {
        Event::ToolEnd { id: id.into(), failed: false, output: None }
    }

    fn took(t: &Transcript, now: u64) -> Vec<Option<(u64, bool)>> {
        t.items().map(|item| item.entry.took(now)).collect()
    }

    #[test]
    fn a_time_reads_in_seconds_then_minutes_then_hours() {
        let said = [0, 999, 9_400, 48_000, 72_000, 65_000, 3_599_000, 3_720_000].map(lasted);
        assert_eq!(said, ["0s", "0s", "9s", "48s", "1m 12s", "1m 05s", "59m 59s", "1h 02m"]);
        assert_eq!(call_time((41_000, false)), "41s");
        assert_eq!(call_time((41_000, true)), "0:41", "running: its clock");
    }

    #[test]
    fn a_call_takes_its_start_to_its_end_and_runs_until_then() {
        let mut t = Transcript::default();
        t.fold(call_start("a"), 1_000);
        assert_eq!(took(&t, 42_000), [Some((41_000, true))]);
        t.fold(call_end("a"), 42_000);
        assert_eq!(took(&t, 99_000), [Some((41_000, false))], "ended: no longer counts");
        // Cut by its turn's end: failed, ended then.
        t.fold(call_start("b"), 50_000);
        t.fold(Event::TurnFinished { outcome: Outcome::Interrupted }, 53_000);
        assert_eq!(took(&t, 99_000)[1], Some((3_000, false)));
    }

    #[test]
    fn a_background_call_runs_until_its_task_ends() {
        let mut t = Transcript::default();
        t.fold(call_start("a"), 0);
        t.fold(Event::Subtask { id: Some("a".into()), description: text("tests") }, 100);
        t.fold(call_end("a"), 1_000);
        assert_eq!(took(&t, 5_000), [Some((5_000, true))]);
        let ended = Event::SubtaskEnded { id: Some("a".into()), status: Status::Completed, summary: text("ok") };
        t.fold(ended, 9_000);
        assert_eq!(took(&t, 20_000), [Some((9_000, false))]);
        // One its process outlived ends with it.
        t.fold(call_start("b"), 10_000);
        t.fold(Event::Subtask { id: Some("b".into()), description: text("tail") }, 10_000);
        t.fold(call_end("b"), 10_000);
        t.fold(Event::Exited { code: Some(0), signal: None, details: false }, 12_000);
        assert_eq!(took(&t, 20_000)[1], Some((2_000, false)));
    }

    #[test]
    fn a_files_open_calls_count_to_its_newest_record_and_keep_that_time_on_a_resume() {
        let mut t = Transcript::default();
        let total = |t: &Transcript| t.spent.view(9_000_000, None, false, t.live).and_then(|w| w.total);
        // Read at 9_000_000: a call 1–3 s, two left open from 5 s and 8 s, a reply recorded at 12 s.
        for (at, event) in [(1_000, call_start("a")), (3_000, call_end("a")), (5_000, call_start("b"))] {
            t.fold(Event::Recorded { at }, 9_000_000);
            t.fold(event, 9_000_000);
        }
        t.fold(Event::Recorded { at: 8_000 }, 9_000_000);
        t.fold(call_start("c"), 9_000_000);
        t.fold(Event::Recorded { at: 12_000 }, 9_000_000);
        t.fold(Event::Text { text: Text::new("made-up reply") }, 9_000_000);
        // 2 s, then 5–12 s: the reply's record bounds them, not the read.
        assert_eq!(total(&t).as_deref(), Some("9s"));
        // Resumed: the open calls end at that record, their time kept.
        t.past = true;
        t.started(true);
        assert_eq!(total(&t).as_deref(), Some("9s"));
    }

    #[test]
    fn a_files_calls_take_their_records_times_and_none_without() {
        let mut t = Transcript::default();
        // Read at once at 900_000: the records say when.
        t.fold(Event::Recorded { at: 100 }, 900_000);
        t.fold(call_start("a"), 900_000);
        t.fold(Event::Recorded { at: 2_100 }, 900_000);
        t.fold(call_end("a"), 900_000);
        assert_eq!(took(&t, 900_000), [Some((2_000, false))]);
        // A record with no time: no time shown, never a made-up one.
        t.fold(Event::Recorded { at: 0 }, 900_000);
        t.fold(call_start("b"), 900_000);
        t.fold(call_end("b"), 900_000);
        assert_eq!(took(&t, 900_000)[1], None);
        // Resumed live: its stream's calls are timed as they come; the file's cut one has no end.
        t.fold(call_start("c"), 900_000);
        t.past = true;
        t.started(true);
        t.fold(call_start("d"), 1_000_000);
        t.fold(call_end("d"), 1_004_000);
        let times: Vec<_> = took(&t, 2_000_000).into_iter().filter(Option::is_some).collect();
        assert_eq!(times, [Some((2_000, false)), Some((4_000, false))]);
    }

    #[test]
    fn a_watched_agent_calls_two_rows_end_together() {
        let mut t = Transcript::default();
        let agent = |parent: Option<&str>| Event::ToolStart {
            id: "g".into(),
            parent: parent.map(str::to_string),
            tool: "Agent".into(),
            station: crate::activity::Station::Agents,
            label: "Explore".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        t.fold(Event::Recorded { at: 1_000 }, 0);
        t.fold(agent(None), 0);
        t.fold(agent(Some("")), 0);
        t.fold(Event::Recorded { at: 61_000 }, 0);
        t.fold(call_end("g"), 0);
        assert_eq!(took(&t, 999_999), [Some((60_000, false)), Some((60_000, false))]);
    }

    #[test]
    fn a_tasks_end_stays_when_its_turn_ends_before_its_call() {
        let mut t = Transcript::default();
        t.fold(call_start("a"), 2);
        t.fold(Event::Subtask { id: Some("a".into()), description: text("x") }, 2);
        let ended = Event::SubtaskEnded { id: Some("a".into()), status: Status::Completed, summary: text("ok") };
        t.fold(ended, 4);
        t.fold(Event::TurnFinished { outcome: Outcome::Interrupted }, 5);
        assert_eq!(took(&t, 9)[0], Some((2, false)));
    }

    #[test]
    fn a_groups_time_is_its_first_start_to_its_last_end_or_now() {
        let mut t = Transcript::default();
        t.fold(call_start("a"), 0);
        t.fold(call_end("a"), 1_000);
        t.fold(call_start("b"), 3_000);
        let items: Vec<&Item> = t.items().collect();
        let group = groups(&items, |_| false).remove(0);
        assert_eq!(group.took(&items, 10_000), Some(10_000), "running: until now");
        assert_eq!(t.summary().groups[0].took_ms, None, "the state's: once none runs");
        t.fold(call_end("b"), 48_000);
        let items: Vec<&Item> = t.items().collect();
        assert_eq!(group.took(&items, 99_000), Some(48_000));
        assert_eq!(t.summary().groups[0].took_ms, Some(48_000));
        // A sub-agent's call still running: its calls are not the group's, as its count's are not.
        let sub = Event::ToolStart {
            id: "c".into(),
            parent: Some("b".into()),
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "ls".into(),
            detail: text("ls"),
            diff: None,
            gist: None,
        };
        t.fold(sub, 50_000);
        let items: Vec<&Item> = t.items().collect();
        assert_eq!(groups(&items, |_| false)[0].took(&items, 99_000), Some(48_000));
        // One call's time unknown: the group's too.
        let mut t = Transcript::default();
        for (at, event) in [(1, Event::Recorded { at: 0 }), (1, call_start("a")), (2, call_end("a"))] {
            t.fold(event, at);
        }
        t.fold(Event::Recorded { at: 5 }, 9);
        t.fold(call_start("b"), 9);
        t.fold(call_end("b"), 9);
        let items: Vec<&Item> = t.items().collect();
        assert_eq!(groups(&items, |_| false)[0].took(&items, 9), None);
    }

    use super::*;

    #[test]
    fn a_by_reads_back_by_its_serde_name() {
        for by in By::ALL {
            let name = serde_json::to_value(by).unwrap();
            assert_eq!(By::named(name.as_str().unwrap()), by);
        }
        assert_eq!(By::named("\u{1b}[31m"), By::Other);
    }

    fn text(s: &str) -> Text {
        Text::new(s)
    }

    fn texts(t: &Transcript) -> Vec<String> {
        t.items()
            .map(|item| match &item.entry {
                Entry::User { text, .. } => format!("user:{}", text.text()),
                Entry::Peer { name, text, .. } => format!("peer:{}:{}", name.text(), text.text()),
                Entry::Assistant { text, streaming } => {
                    format!("{}:{}", if *streaming { "live" } else { "done" }, text.text())
                }
                Entry::Tool { label, state, task, .. } => format!("tool:{label}:{:?}", state.with(*task)),
                Entry::AutoDenied { label, .. } => format!("auto:{label}"),
                Entry::Note { note, text } => format!("note:{note:?}:{}", text.text()),
                Entry::Notice(notice) => format!("{notice:?}"),
            })
            .collect()
    }

    fn permission(ticket: u64, cut: bool) -> Event {
        let (tool, label) = ("Bash".into(), "git".into());
        let (detail, claim) = (text("command: git"), Text::default());
        Event::Permission { ticket, tool, label, detail, len: 12, cut, claim, questions: Vec::new() }
    }

    /// Found in review: a message sent into a turn mid-reply split it in two (`Hel`, `Hello`).
    #[test]
    fn a_message_mid_reply_leaves_the_reply_whole() {
        let mut t = Transcript::default();
        t.send("hi", 10);
        t.fold(Event::TurnStarted, 11);
        t.fold(Event::TextDelta { text: text("Hel") }, 12);
        t.send("steer", 13);
        t.fold(Event::TextDelta { text: text("lo") }, 14);
        t.fold(Event::Text { text: text("Hello") }, 15);
        assert_eq!(texts(&t), ["user:hi", "user:steer", "done:Hello"]);
        assert_eq!(t.turn.as_ref().map(|turn| turn.since), Some(10), "the same turn");
    }

    #[test]
    fn deltas_build_a_block_the_whole_text_replaces() {
        let mut t = Transcript::default();
        t.send("hi", 10);
        t.fold(Event::TurnStarted, 11);
        t.fold(Event::TextDelta { text: text("Let me ") }, 12);
        t.fold(Event::TextDelta { text: text("look") }, 13);
        assert_eq!(texts(&t), ["user:hi", "live:Let me look"]);
        t.fold(Event::Text { text: text("Let me look.") }, 14);
        let tool = Event::ToolStart {
            id: "a".into(),
            parent: None,
            tool: "Bash".into(),
            station: crate::activity::Station::Shell,
            label: "git".into(),
            detail: text("git status"),
            diff: None,
            gist: None,
        };
        t.fold(tool, 15);
        assert_eq!(t.live_label(), Some("git"));
        t.fold(Event::ToolEnd { id: "a".into(), failed: false, output: None }, 16);
        t.fold(Event::TextDelta { text: text("Done") }, 17);
        t.fold(Event::TurnFinished { outcome: Outcome::Completed }, 18);
        assert_eq!(texts(&t), ["user:hi", "done:Let me look.", "tool:git:Done", "done:Done"]);
        assert!(!t.busy() && t.turn.is_none());
        // A whole block with no deltas before it is a block of its own.
        t.fold(Event::Text { text: text("Again") }, 19);
        assert_eq!(texts(&t).last().map(String::as_str), Some("done:Again"));
    }

    #[test]
    fn a_turn_cut_short_says_so_and_ends_its_calls() {
        let mut t = Transcript::default();
        t.send("go", 1);
        let tool = Event::ToolStart {
            id: "a".into(),
            parent: Some("p".into()),
            tool: "Read".into(),
            station: crate::activity::Station::Files,
            label: "a.rs".into(),
            detail: text("/a.rs"),
            diff: None,
            gist: None,
        };
        t.fold(tool, 2);
        t.fold(permission(1, false), 3);
        t.fold(Event::TurnFinished { outcome: Outcome::Interrupted }, 4);
        assert_eq!(texts(&t), ["user:go", "tool:a.rs:Failed", "Interrupted"]);
        assert!(t.cards.is_empty(), "no request outlives its turn");
        t.fold(Event::Exited { code: Some(0), signal: None, details: false }, 5);
        assert!(!t.live && matches!(t.items().last().map(|i| &i.entry), Some(Entry::Notice(Notice::Ended { .. }))));
    }

    /// The user's stop and the resume after it, with the turns on show: one quiet divider in
    /// place of the end; "earlier turns are in its file" only when none are on show.
    #[test]
    fn a_stop_then_a_resume_is_one_divider_in_one_conversation() {
        let mut t = Transcript::default();
        t.started(false);
        t.send("Task: plan", 1);
        t.fold(Event::TurnFinished { outcome: Outcome::Completed }, 2);
        t.stopping = true;
        t.fold(Event::Exited { code: None, signal: Some(9), details: false }, 3);
        let stopped = Notice::Ended { code: None, signal: Some(9), replied: true, details: false, by_user: true };
        assert_eq!(texts(&t).last(), Some(&format!("{stopped:?}")));
        t.started(true);
        let end = End { code: None, signal: Some(9), by_user: true };
        let divider = Notice::Resumed { here: true, ended: Some(end) };
        assert_eq!(texts(&t)[1..], [format!("{divider:?}")], "the end gives way: one line, not two");
        assert!(!t.stopping, "a later end is not the user's unless asked again");
        // A resume of a session not shown before: its turns are in its file, and it says so.
        let mut fresh = Transcript::default();
        fresh.started(true);
        let elsewhere = format!("{:?}", Notice::Resumed { here: false, ended: None });
        assert_eq!(texts(&fresh), [elsewhere.clone()]);
        // Stopped and resumed again with still no turns on show: the stop stays on the record.
        fresh.stopping = true;
        fresh.fold(Event::Exited { code: None, signal: None, details: false }, 4);
        fresh.started(true);
        assert_eq!(fresh.items().len(), 3, "{:?}", texts(&fresh));
    }

    /// A running shell call's line outlasts its row: a long transcript drops old rows, never the
    /// line of a call that still runs. Ended, it is gone.
    #[test]
    fn a_running_shell_line_outlasts_its_row() {
        let mut t = Transcript::default();
        t.started(false);
        let bash = Event::ToolStart {
            id: "b".into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: "cat".into(),
            detail: Text::new("cat src/main.rs"),
            diff: None,
            gist: None,
        };
        t.fold(Event::TurnStarted, 1);
        t.fold(bash, 2);
        for n in 0..(MAX_ITEMS + 10) {
            t.fold(Event::Text { text: Text::new(&format!("note {n}")) }, 3);
        }
        assert!(!t.items().any(|item| matches!(&item.entry, Entry::Tool { .. })), "its row is gone");
        assert_eq!(t.shell_line(), Some("cat src/main.rs"));
        t.fold(Event::ToolEnd { id: "b".into(), failed: false, output: None }, 4);
        assert_eq!(t.shell_line(), None);
    }

    /// A running turn keeps its output tokens: none until a count comes, the latest wins (an
    /// estimate gives way to the real count), a message sent into it keeps them, the next starts at none.
    #[test]
    fn a_turn_counts_its_output_tokens_and_the_next_starts_at_none() {
        let usage = |output| Event::Usage { context: None, window: None, cost_micro_usd: None, output: Some(output) };
        let tokens = |t: &Transcript| t.turn.as_ref().and_then(|turn| turn.tokens);
        let mut t = Transcript::default();
        t.started(false);
        t.fold(usage(7), 0);
        assert!(t.turn.is_none(), "no turn: a count starts none");
        t.send("go", 1);
        assert_eq!(tokens(&t), None, "none until a count comes");
        t.fold(Event::Usage { context: Some(9), window: None, cost_micro_usd: None, output: None }, 2);
        assert_eq!(tokens(&t), None, "a usage with no count says nothing of it");
        t.fold(usage(1_250), 3);
        t.fold(usage(1_200), 4);
        assert_eq!(tokens(&t), Some(1_200), "the latest wins");
        t.send("and this", 5);
        assert_eq!(tokens(&t), Some(1_200), "a message into the turn keeps it");
        t.fold(Event::TurnFinished { outcome: Outcome::Completed }, 6);
        t.fold(Event::TurnStarted, 7);
        assert_eq!(tokens(&t), None, "the next turn starts at none");
    }

    /// Live, a usage line after a call is no second model request; a watched call left open is
    /// over at the next message there, and at a start here.
    #[test]
    fn the_dial_counts_a_step_once_and_drops_calls_left_open() {
        let call = |id: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: "ls".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let usage = Event::Usage { context: Some(5), window: None, cost_micro_usd: None, output: None };
        let mut t = Transcript::default();
        t.started(false);
        t.send("go", 0);
        t.fold(call("a"), 1);
        t.fold(Event::ToolEnd { id: "a".into(), failed: false, output: None }, 2);
        t.fold(usage.clone(), 3);
        let model = |t: &Transcript| t.dial(4).spot(Station::Model).map(|spot| spot.calls);
        assert_eq!(model(&t), Some(1));
        let lit = |t: &Transcript| t.dial(9).spot(Station::Shell).is_some_and(|spot| spot.lit);
        let mut w = Transcript { watched: true, ..Transcript::default() };
        w.fold(usage, 1);
        w.fold(call("b"), 2);
        assert!(model(&w) == Some(1) && lit(&w));
        w.fold(Event::MessageElsewhere, 3);
        assert!(!lit(&w), "a new message there");
        w.fold(call("d"), 4);
        w.fold(Event::UserText { text: Text::new("made-up words"), images: Vec::new() }, 5);
        assert!(!lit(&w), "its words too");
        assert!(matches!(&w.items.back().unwrap().entry, Entry::User { text, .. } if text.text() == "made-up words"));
        w.fold(call("c"), 4);
        w.started(true);
        assert!(!lit(&w), "taken over here");
    }

    #[test]
    fn details_are_cleaned_and_tokens_hidden() {
        let stderr = "\u{1b}[31mError:\u{1b}[0m bad key sk-ant-api03-abcdefghijklmnop\nAuthorization: Bearer x\n";
        assert_eq!(details(stderr), "Error: bad key [hidden]\nAuthorization: [hidden]");
        assert_eq!(details("  \n"), "");
    }

    /// An end says whether anything came back since the process started; lines not understood
    /// are counted.
    #[test]
    fn an_end_says_if_it_replied_and_unread_lines_are_counted() {
        let mut t = Transcript::default();
        t.started(false);
        t.send("Task: plan", 1);
        for kind in ["made_up", "made_up", "system.other"] {
            t.fold(Event::Unknown { kind: kind.into() }, 2);
        }
        t.fold(Event::Exited { code: Some(0), signal: None, details: true }, 3);
        let ended = Notice::Ended { code: Some(0), signal: None, replied: false, details: true, by_user: false };
        assert_eq!(texts(&t).last(), Some(&format!("{ended:?}")));
        assert_eq!(t.summary().not_understood, 3);
        // Started again, it replies: the next end says so.
        t.started(true);
        t.fold(Event::TurnStarted, 4);
        t.fold(Event::Exited { code: None, signal: Some(9), details: false }, 5);
        let ended = Notice::Ended { code: None, signal: Some(9), replied: true, details: false, by_user: false };
        assert_eq!(texts(&t).last(), Some(&format!("{ended:?}")));
    }

    /// A line no rule reads is a row where it first came; its kind again counts on that row until
    /// the user's next message, and a reply that streams goes on under it.
    #[test]
    fn unknown_output_is_a_row_and_repeats_count_on_it() {
        let mut t = Transcript::default();
        t.send("go", 0);
        t.fold(Event::TextDelta { text: text("he") }, 1);
        for kind in ["beat", "beat", "other", "beat"] {
            let before = t.revision;
            t.fold(Event::Unknown { kind: kind.into() }, 2);
            assert!(t.revision > before, "drawn again");
        }
        t.fold(Event::TextDelta { text: text("y") }, 3);
        let row = |times, kind: &str| format!("note:{:?}:{kind}", NoteKind::Unknown { times });
        assert_eq!(texts(&t)[1..], [row(3, "beat"), row(1, "other"), "live:hey".into()]);
        assert_eq!(t.summary().not_understood, 4);
        t.send("again", 4);
        t.fold(Event::Unknown { kind: "beat".into() }, 5);
        assert!(texts(&t).contains(&row(1, "beat")), "a new message, a new row");
    }

    /// What the runner did is counted by the user's message, apart from the items, and goes with them.
    #[test]
    fn what_the_runner_did_is_counted_by_message() {
        let did = |what: &str| Event::Did { what: what.into() };
        let mut t = Transcript::default();
        t.send("go", 0);
        for event in [did("Git state changed"), Event::Hook, did("Git state changed")] {
            let before = t.revision;
            t.fold(event, 1);
            assert!(t.revision > before, "drawn again");
        }
        assert_eq!(t.items().len(), 1, "no item");
        t.send("again", 2);
        t.fold(did("Thought"), 3);
        let kinds = |t: &Transcript| t.did().iter().map(|did| did.kinds.clone()).collect::<Vec<_>>();
        let first = vec![("Git state changed".to_string(), 2), ("Hook ran".to_string(), 1)];
        assert_eq!(kinds(&t), [first, vec![("Thought".to_string(), 1)]]);
        // The second message is dropped too: the first's row went, its own stays.
        for _ in 0..MAX_ITEMS {
            t.fold(Event::Unknown { kind: format!("k{}", t.next) }, 4);
        }
        assert_eq!(kinds(&t), [vec![("Thought".to_string(), 1)]]);
    }

    /// A cut request is not allowed until opened in full; each is answered once; a second
    /// request queues behind the first; a withdrawn one goes.
    #[test]
    fn the_time_a_card_waits_is_the_users_in_where_the_time_went() {
        let mut t = Transcript::default();
        t.send("go", 0);
        t.fold(permission(8, false), 1_000);
        t.fold(permission(9, false), 2_000);
        // The first answered at 30 s: the second still waits; the last at 41 s.
        assert_eq!(t.answer(true, 30_000), Some(8));
        assert_eq!(t.answer(true, 41_000), Some(9));
        let w = t.spent.view(50_000, None, false, true).unwrap_or_else(|| panic!("a wait"));
        let you = w.rows.iter().find(|r| r.station == Station::You).map(|r| (r.pct, r.tops.clone()));
        assert_eq!(you, Some((Some(100), "2 prompts".to_string())));
        // No call ran: no total, and no model share beside it.
        assert_eq!((w.total.as_deref(), w.model), (None, None));
    }

    #[test]
    fn cards_are_answered_once_in_order_and_a_cut_one_only_once_expanded() {
        let mut t = Transcript::default();
        t.fold(permission(7, true), 1);
        t.fold(permission(8, false), 2);
        t.fold(permission(7, true), 3);
        assert_eq!(t.cards.len(), 2, "the same request twice is one card");
        assert_eq!(t.answer(true, 0), None, "cut and not opened: no Allow");
        t.expand();
        assert_eq!(t.answer(true, 0), Some(7));
        assert_eq!(t.cards.front().map(|c| c.ticket), Some(8));
        assert_eq!(t.answer(false, 0), Some(8));
        assert_eq!((t.answer(false, 0), t.answer(true, 0)), (None, None), "nothing left to answer");
        t.fold(permission(9, false), 4);
        t.fold(Event::PermissionClosed { ticket: 9 }, 5);
        assert!(t.cards.is_empty());
        let notices: Vec<String> = texts(&t);
        // A cut request keeps no whole one to compare.
        let cut = r#"said: Said { request: "git", after: None, whole: None }"#;
        let said = r#"said: Said { request: "git", after: None, whole: Some("command: git") }"#;
        assert_eq!(
            notices,
            [
                format!(r#"Allowed {{ tool: "Bash", label: "git", {cut} }}"#),
                format!(r#"Denied {{ tool: "Bash", label: "git", {said}, message: None }}"#),
                format!(r#"Withdrawn {{ tool: "Bash", label: "git", question: false, {said} }}"#),
            ],
            "a withdrawn card leaves a row"
        );
    }

    #[test]
    fn the_oldest_entries_go_past_the_caps_and_the_count_says_so() {
        let mut t = Transcript::default();
        for n in 0..MAX_ITEMS + 5 {
            t.send(&n.to_string(), n as u64);
        }
        assert_eq!((t.items().len(), t.dropped), (MAX_ITEMS, 5));
        assert_eq!(t.items().next().map(|item| item.id), Some(5));
        let mut t = Transcript::default();
        let big = "x".repeat(MAX_TEXT * 2);
        for _ in 0..(MAX_BYTES / MAX_TEXT) + 3 {
            t.fold(Event::Text { text: text(&big) }, 0);
        }
        assert!(t.bytes <= MAX_BYTES && t.dropped > 0, "{} bytes", t.bytes);
        // One streamed block grows to its cap and no further.
        let mut t = Transcript::default();
        for _ in 0..3 {
            t.fold(Event::TextDelta { text: text(&big) }, 0);
        }
        assert_eq!(t.items().map(|item| item.entry.bytes()).sum::<usize>(), MAX_TEXT);
        assert_eq!(t.bytes, MAX_TEXT);
    }

    #[test]
    fn text_is_cut_at_a_character_and_never_printed() {
        let t = Text::new(&"é".repeat(MAX_TEXT));
        assert!(t.len() <= MAX_TEXT && t.text().chars().all(|c| c == 'é'));
        assert_eq!(format!("{:?}", Text::new("secret")), "Text(6 bytes)");
        let mut transcript = Transcript::default();
        transcript.send("secret words", 0);
        let summary = serde_json::to_string(&transcript.summary()).unwrap();
        assert!(!summary.contains("secret"), "{summary}");
    }

    #[test]
    fn a_files_work_is_its_newest_calls() {
        let mut t = Transcript { watched: true, ..Transcript::default() };
        let start = |id: &str, parent: Option<&str>, tool: &str, diff| Event::ToolStart {
            id: id.into(),
            parent: parent.map(str::to_string),
            tool: tool.into(),
            station: crate::activity::Station::Files,
            label: "a.rs".into(),
            detail: Text::default(),
            diff,
            gist: None,
        };
        let input = serde_json::json!({"file_path": "/w/a.rs", "old_string": "a", "new_string": "b\nc"});
        let edit = || crate::diff::claude("Edit", &input);
        let any = |_: Option<&str>| true;
        assert_eq!(t.work("a.rs", 0, any), None);
        t.fold(start("r", None, "Read", None), 1);
        assert_eq!((t.work("a.rs", 9, any), t.work("b.rs", 9, any)), (Some(Work::Read { now: true }), None));
        t.fold(start("s", Some("sub"), "Edit", edit()), 2);
        let edited = Some(Work::Edit { added: 2, removed: 1 });
        assert_eq!(t.work("a.rs", 9, |by| by == Some("sub")), edited);
        // The agent's own is still its read.
        assert_eq!(t.work("a.rs", 9, |by| by.is_none()), Some(Work::Read { now: true }));
        // An edit that failed changed nothing.
        t.fold(Event::ToolEnd { id: "s".into(), failed: true, output: None }, 3);
        assert_eq!(t.work("a.rs", 9, any), Some(Work::Read { now: true }));
        assert_eq!(t.work("a.rs", 9, |by| by == Some("sub")), None);
        // A patch of several files: the first's lines alone, the file it is labelled by.
        let mut patch = edit().unwrap();
        patch.files.push(crate::diff::File { removed: 90, ..patch.files[0].clone() });
        t.fold(start("p", None, "Edit", Some(patch)), 4);
        assert_eq!(t.work("a.rs", 9, any), edited);
    }

    #[test]
    fn a_read_plays_until_just_after_it_ends() {
        let mut t = Transcript { live: true, ..Transcript::default() };
        t.fold(
            Event::ToolStart {
                id: "r".into(),
                parent: None,
                tool: "Read".into(),
                station: crate::activity::Station::Files,
                label: "a.rs".into(),
                detail: Text::default(),
                diff: None,
                gist: None,
            },
            1_000,
        );
        t.fold(Event::ToolEnd { id: "r".into(), failed: false, output: None }, 2_000);
        let at = |now| t.work("a.rs", now, |_| true);
        assert_eq!(at(2_000 + crate::activity::HOLD_MS - 1), Some(Work::Read { now: true }));
        assert_eq!(at(2_000 + crate::activity::HOLD_MS), Some(Work::Read { now: false }));
    }

    /// An edit's card stays with its call; the state has its counts, never a line or its path.
    #[test]
    fn an_edit_call_keeps_its_card_and_the_summary_only_its_counts() {
        let input = serde_json::json!({"file_path": "/w/secret.rs", "old_string": "secret a", "new_string": "b\nc"});
        let diff = crate::diff::claude("Edit", &input);
        let mut t = Transcript { watched: true, ..Transcript::default() };
        let start = |diff| Event::ToolStart {
            id: "e".into(),
            parent: None,
            tool: "Edit".into(),
            station: crate::activity::Station::Files,
            label: "secret.rs".into(),
            detail: Text::default(),
            diff,
            gist: None,
        };
        assert!(start(diff.clone()).shows_when_watched());
        // A background agent's end (a session file's `<task-notification>`): its note shows.
        let ended = Event::SubtaskEnded { id: None, status: Status::Completed, summary: Text::default() };
        assert!(ended.shows_when_watched());
        assert!(Event::Note { text: Text::default() }.shows_when_watched());
        t.fold(start(diff.clone()), 1);
        t.fold(start(None), 2);
        let kept: Vec<Option<&Diff>> = t
            .items()
            .map(|item| match &item.entry {
                Entry::Tool { diff, .. } => diff.as_ref(),
                _ => None,
            })
            .collect();
        assert_eq!(kept, [diff.as_ref(), None]);
        let summary = serde_json::to_value(t.summary()).unwrap();
        let shape = &summary["entries"][0]["diff"];
        assert_eq!(shape["changes"], serde_json::json!(["edit"]));
        assert_eq!((&shape["added"], &shape["removed"], &shape["lines"]), (&2.into(), &1.into(), &3.into()));
        assert!(summary["entries"][1]["diff"].is_null(), "{summary}");
        assert!(!summary.to_string().contains("w/secret"), "{summary}");
    }
    /// A command's row keeps what it printed; a row of another kind does not. Its summary in the
    /// state is a shape: no command, no output.
    #[test]
    fn a_command_row_keeps_its_output_and_the_state_only_its_shape() {
        let call = |id: &str, tool: &str, input: serde_json::Value| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: tool.into(),
            station: Station::Shell,
            label: "x".into(),
            detail: Text::default(),
            diff: None,
            gist: crate::gist::claude(tool, &input),
        };
        let end = |id: &str| Event::ToolEnd { id: id.into(), failed: false, output: Some(text("secret out")) };
        let mut t = Transcript::default();
        t.fold(call("b", "Bash", serde_json::json!({"command": "echo secret", "description": "Say"})), 1);
        t.fold(end("b"), 2);
        t.fold(call("r", "Read", serde_json::json!({"file_path": "/w/secret.rs"})), 3);
        t.fold(end("r"), 4);
        let outputs: Vec<Option<&str>> = t
            .items()
            .map(|item| match &item.entry {
                Entry::Tool { output, .. } => output.as_ref().map(Text::text),
                _ => None,
            })
            .collect();
        assert_eq!(outputs, [Some("secret out"), None]);
        let summary = serde_json::to_value(t.summary()).unwrap();
        assert_eq!(summary["entries"][0]["summary"], serde_json::json!({"kind": "command", "lines": 1, "note": true}));
        assert_eq!(summary["entries"][1]["summary"]["kind"], "path");
        assert!(!summary.to_string().contains("secret"), "{summary}");
    }

    /// The faces: none while no sub-agent runs; the running first, newest first, then the ended,
    /// the last to end first; each with its type and description.
    #[test]
    fn faces_put_running_sub_agents_first_then_the_most_recent() {
        let mut t = Transcript::default();
        let start = |t: &mut Transcript, id: &str, kind: &str, about: &str, at| {
            let input = serde_json::json!({"description": about, "subagent_type": kind});
            let gist = crate::gist::claude("Agent", &input);
            let (id, tool, label, detail) = (id.into(), "Agent".into(), kind.into(), Text::default());
            let station = Station::Agents;
            t.fold(Event::ToolStart { id, parent: None, tool, station, label, detail, diff: None, gist }, at);
        };
        let end = |t: &mut Transcript, id: &str, at| {
            t.fold(Event::ToolEnd { id: id.into(), failed: false, output: None }, at)
        };
        start(&mut t, "a", "Explore", "Find every caller", 1);
        start(&mut t, "b", "tests", "Retry backoff tests", 2);
        start(&mut t, "c", "review", "Review queue.ts", 3);
        end(&mut t, "a", 4);
        end(&mut t, "b", 5);
        let ids = |t: &Transcript| t.faces(None).into_iter().map(|f| f.id).collect::<Vec<_>>();
        assert_eq!(ids(&t), ["c", "b", "a"], "running first, then the last to end");
        let c = &t.faces(None)[0];
        assert_eq!((c.kind.as_str(), c.about.as_str(), c.ended), ("review", "Review queue.ts", None));
        // A sub-agent's own sub-agent is its face, not the agent's.
        t.fold(
            Event::ToolStart {
                id: "s".into(),
                parent: Some("c".into()),
                tool: "Agent".into(),
                station: Station::Agents,
                label: "x".into(),
                detail: Text::default(),
                diff: None,
                gist: None,
            },
            6,
        );
        assert_eq!(t.faces(None).len(), 3);
        let nested = t.faces(Some("c"));
        assert_eq!((nested.len(), nested[0].parent.as_deref()), (1, Some("c")));
        assert_eq!(t.subagents(), 1, "the agent's own only");
        end(&mut t, "c", 7);
        assert!(t.faces(None).is_empty(), "none runs: no faces");
        // One long sub-agent outlives `MAX_SUBS` short ones: it is still counted.
        start(&mut t, "long", "Explore", "Long", 8);
        for n in 0..MAX_SUBS as u64 {
            start(&mut t, &format!("short{n}"), "Explore", "Short", 9 + n);
            end(&mut t, &format!("short{n}"), 9 + n);
        }
        assert_eq!(t.subagents(), 1);
        assert_eq!(t.faces(None)[0].id, "long");
        // Started in one batch, at one time: the newest first.
        start(&mut t, "x", "Explore", "X", 100);
        start(&mut t, "y", "Explore", "Y", 100);
        assert_eq!(ids(&t)[..3], ["y", "x", "long"]);
    }

    /// A subtask whose call has a row is that row's state; with none, its start and end are notes.
    /// A notification, a denial by settings and a fallback are rows; the state has their kinds.
    #[test]
    fn subtasks_notes_denials_and_fallbacks_are_rows() {
        let mut t = Transcript::default();
        let agent = serde_json::json!({"description": "Find it", "subagent_type": "Explore"});
        t.fold(
            Event::ToolStart {
                id: "a".into(),
                parent: None,
                tool: "Agent".into(),
                station: Station::Agents,
                label: "Explore".into(),
                detail: Text::default(),
                diff: None,
                gist: crate::gist::claude("Agent", &agent),
            },
            1,
        );
        t.fold(Event::Subtask { id: Some("a".into()), description: text("Find it") }, 2);
        t.fold(Event::Subtask { id: Some("z".into()), description: text("Watch the build") }, 3);
        assert_eq!(texts(&t)[0], "tool:Explore:Running");
        t.fold(Event::ToolEnd { id: "a".into(), failed: false, output: None }, 4);
        t.fold(Event::SubtaskEnded { id: Some("a".into()), status: Status::Completed, summary: text("Found it") }, 4);
        t.fold(Event::SubtaskEnded { id: Some("z".into()), status: Status::Completed, summary: text("Built") }, 4);
        t.fold(Event::Note { text: text("Fast mode is off") }, 5);
        t.fold(Event::DeniedBy { tool: "Bash".into(), by: By::Settings }, 6);
        t.fold(Event::ModelFallback { from: Some("m-1".into()), to: "m-2".into() }, 7);
        assert_eq!(
            texts(&t),
            [
                "tool:Explore:Done",
                "note:Subtask:Watch the build",
                "note:Ended { status: Completed }:Built",
                "note:Notification:Fast mode is off",
                r#"DeniedBy { tool: "Bash", by: Settings }"#,
                r#"ModelFallback { from: Some("m-1"), to: "m-2" }"#,
            ]
        );
        assert_eq!(t.model.as_deref(), Some("m-2"));
        // A background shell: its call ends at once, its row runs until its task ends.
        let shell = serde_json::json!({"command": "cargo build", "run_in_background": true});
        let mut b = Transcript::default();
        b.fold(
            Event::ToolStart {
                id: "s".into(),
                parent: None,
                tool: "Bash".into(),
                station: Station::Shell,
                label: "cargo build".into(),
                detail: Text::default(),
                diff: None,
                gist: crate::gist::claude("Bash", &shell),
            },
            1,
        );
        b.fold(Event::Subtask { id: Some("s".into()), description: text("Build") }, 2);
        b.fold(Event::ToolEnd { id: "s".into(), failed: false, output: None }, 3);
        assert_eq!(texts(&b), ["tool:cargo build:Running"]);
        b.fold(Event::SubtaskEnded { id: Some("s".into()), status: Status::Failed, summary: text("exit 1") }, 4);
        assert_eq!(texts(&b), ["tool:cargo build:Failed", "note:Ended { status: Failed }:exit 1"], "its why stays");
        // One still running when its process ends never finished.
        b.fold(Event::Subtask { id: Some("s".into()), description: text("Build") }, 5);
        b.fold(Event::Exited { code: Some(0), signal: None, details: false }, 6);
        assert_eq!(texts(&b)[0], "tool:cargo build:Failed");
        // A task that completed stays done though its turn is cut before the call's result.
        let mut c = Transcript::default();
        c.fold(Event::TurnStarted, 1);
        c.fold(
            Event::ToolStart {
                id: "s".into(),
                parent: None,
                tool: "Bash".into(),
                station: Station::Shell,
                label: "cargo build".into(),
                detail: Text::default(),
                diff: None,
                gist: crate::gist::claude("Bash", &shell),
            },
            2,
        );
        c.fold(Event::Subtask { id: Some("s".into()), description: text("Build") }, 3);
        c.fold(Event::SubtaskEnded { id: Some("s".into()), status: Status::Completed, summary: text("ok") }, 4);
        c.fold(Event::TurnFinished { outcome: Outcome::Interrupted }, 5);
        assert_eq!(texts(&c)[0], "tool:cargo build:Done", "{:?}", texts(&c));
        // A call id seen twice: its task is the newest row's, as its end is.
        let start = |id: &str| Event::ToolStart {
            id: id.into(),
            parent: None,
            tool: "Bash".into(),
            station: Station::Shell,
            label: "make".into(),
            detail: Text::default(),
            diff: None,
            gist: crate::gist::claude("Bash", &shell),
        };
        let mut d = Transcript::default();
        d.fold(start("a"), 1);
        d.fold(Event::ToolEnd { id: "a".into(), failed: false, output: None }, 2);
        d.fold(start("a"), 3);
        d.fold(Event::Subtask { id: Some("a".into()), description: text("Make") }, 4);
        assert_eq!(texts(&d), ["tool:make:Done", "tool:make:Running"]);
        // A fallback while a reply streams: the reply goes on, whole, after it.
        let mut r = Transcript::default();
        r.fold(Event::TextDelta { text: text("Look") }, 1);
        r.fold(Event::ModelFallback { from: None, to: "m-2".into() }, 2);
        r.fold(Event::Text { text: text("Looked.") }, 3);
        assert_eq!(texts(&r), [r#"ModelFallback { from: None, to: "m-2" }"#, "done:Looked."]);
        // So does a note, a subtask's end or a denial.
        let mut n = Transcript::default();
        n.fold(Event::TextDelta { text: text("Hel") }, 1);
        n.fold(Event::Note { text: text("ready") }, 2);
        n.fold(Event::SubtaskEnded { id: None, status: Status::Failed, summary: text("x") }, 3);
        n.fold(Event::DeniedBy { tool: "Bash".into(), by: By::Hook }, 4);
        n.fold(Event::Text { text: text("Hello") }, 5);
        assert_eq!(texts(&n).last().map(String::as_str), Some("done:Hello"));
        assert_eq!(texts(&n).iter().filter(|t| t.starts_with("done:")).count(), 1, "{:?}", texts(&n));
        let summary = serde_json::to_value(t.summary()).unwrap();
        let ended = &summary["entries"][2];
        assert_eq!(ended, &serde_json::json!({"kind": "note", "note": "ended", "status": "completed", "bytes": 5}));
        assert_eq!(
            summary["entries"][4],
            serde_json::json!({"kind": "notice", "notice": "denied_by", "tool": "Bash", "by": "settings"})
        );
        assert!(!summary.to_string().contains("Built"), "{summary}");
    }

    #[test]
    fn denials_and_ends_are_named_from_fixed_tables() {
        assert_eq!(By::claude(Some("rule")), Some(By::Settings));
        assert_eq!(By::claude(Some("classifier")), Some(By::AutoMode));
        assert_eq!(By::claude(Some("permissionPromptTool")), None, "the user's own answer: its notice says it");
        assert_eq!(By::claude(Some("a private reason")), Some(By::Other));
        assert_eq!(By::claude(None), Some(By::Other));
        assert_eq!(Status::named(Some("killed")), Status::Stopped);
        assert_eq!(Status::named(Some("anything")), Status::Other);
    }
}
