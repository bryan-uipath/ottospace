//! What crosses the link, inside a session. Our own types: `ottospace-agents`' `Event` and `Input`
//! are converted to and from these by a `match` with no wildcard (the adapter, a later slice), so
//! a new variant there fails to compile until it is carried here. Changes only by adding, and a
//! peer that reads a message it does not know ends the session: a new message needs `Hello.version`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Key;
use crate::pairing::PinState;

/// The main's id for a job: random, from the shell. The worker keys its journal by it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JobId(pub String);

/// The worker's number for one pending approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Ticket(pub u64);

/// The worker, during pairing: what the main's screen shows beside the digits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerHello {
    pub name: String,
    pub os: String,
    pub arch: String,
    /// What it will allow, one line each, as its screen shows it.
    pub policy: Vec<String>,
}

/// Pairing, worker to main.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PairToMain {
    Request {
        hello: WorkerHello,
    },
    /// The worker's nonce, sent after the main's commitment.
    Nonce {
        nonce: Key,
    },
    /// The worker's user pressed Allow. `hash`: the handshake's.
    Confirm {
        hash: Key,
    },
    /// Its pin is written (pending).
    Paired,
    Reject,
}

/// Pairing, main to worker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PairToWorker {
    /// `commit`: to the main's nonce, revealed after the worker's.
    Hello {
        name: String,
        commit: Key,
    },
    Reveal {
        nonce: Key,
    },
    /// The main's user pressed Pair, after the worker's Allow.
    Confirm {
        hash: Key,
    },
    Paired,
    Reject,
}

/// `Hello.version` of a worker built now.
pub const VERSION: u32 = 14;
/// The first version whose `Start` takes `effort` and `told`: an older worker drops them unsaid.
pub const TELLS: u32 = 2;
/// The first version that takes a task's work (`Offer`, `Part`, `Start.work`).
pub const MOVES: u32 = 3;
/// The first version that takes `ReadLimits`: an older worker would end the session.
pub const LIMITS: u32 = 4;
/// The first version that gives a job's work back (`Fetch`, `Got`).
pub const GIVES: u32 = 5;
/// The first version that gives a job a worktree of its own (`Start.own`).
pub const OWNS: u32 = 6;
/// The first version that lists its worktrees and removes one (`ReadTrees`, `DropTree`).
pub const TREES: u32 = 7;
/// The first version whose user gives each runner a level (`Hello.access`).
pub const LEVELS: u32 = 8;
/// The first version whose `Start` takes a level for its job alone (`mode`: `ask`, `auto`, `full`).
pub const TASKS: u32 = 9;
/// The first version whose jobs' agents attach evidence (`TakesEvidence`).
pub const ATTACHES: u32 = 10;
/// The first version that gives a job's work to look at while its agent runs (`Fetch.look`).
pub const LOOKS: u32 = 11;
/// The first version whose jobs' agents list machines and file tasks (`TakesQueries`).
pub const QUERIES: u32 = 12;
/// The first version that takes the user's images (`Image`).
pub const SEES: u32 = 13;
/// The first version whose jobs' agents save notes on their machine (`TakesNotes`).
pub const NOTES: u32 = 14;
/// The most worktrees a `Trees` lists.
pub const MAX_TREES: usize = 200;
/// The most bytes of a moved task's pack, and of one `Part` of it (before base64).
pub const MAX_PACK: u64 = 64 * 1024 * 1024;
pub const PART: usize = 1024 * 1024;
/// The most commits an `Offer` or a `Fetch` names.
pub const MAX_OFFER: usize = 256;

/// What a moved task's agent works on, its commits by their whole hex names. `commit`: the checkout as it
/// was, changes not committed included; `head`: the commit under those (`commit` itself with none).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// Names its branch and folder there: untrusted.
    pub name: String,
    pub commit: String,
    pub head: String,
}

/// A worktree a task got in a shared folder. Its texts are untrusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    pub alias: String,
    /// Its folder's name.
    pub name: String,
    /// None: on no branch.
    pub branch: Option<String>,
    /// The main's job that worked there last; none it knows of.
    pub job: Option<JobId>,
    /// An agent works there now.
    pub busy: bool,
    /// Files not committed; none: git could not say.
    pub changes: Option<u32>,
    /// Commits on no other branch, a remote's included.
    pub commits: u32,
}

/// A file a job's agent attached (`ottospace_core::evidence`): `kind` and `role` its words for them, `name` the
/// file's, never a path. Untrusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: String,
    pub name: String,
    pub summary: String,
    pub subject: Option<String>,
    pub role: Option<String>,
    /// In bytes: its parts are that many.
    pub size: u64,
    /// What a reply may call it by. Absent: an older worker.
    #[serde(default)]
    pub there: Option<There>,
}

/// Where a job's file is: its path as the agent gave it (`said`), a whole one with its links resolved (`path`), and
/// the worktree a relative one is in. With `/`s.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct There {
    pub said: String,
    pub path: String,
    pub root: String,
}

/// What a job's agent asks of its main (`docs/ai/remote-workers/plan.md` §14). Its texts are untrusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "q", rename_all = "snake_case")]
pub enum Query {
    /// The workers a task may be suggested for.
    Machines,
    /// Files an unstarted task; `machine` is only a suggestion.
    TaskNew { line: String, body: Option<String>, machine: Option<String> },
    /// Saves `note` in the notes on the machine the job runs on, in place of `key`'s; none: forgets it.
    Note { key: String, note: Option<String> },
}

/// The worker's first message after `IK`. `pairing` and `pin`: its pin, for reconciliation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub pairing: Key,
    pub pin: PinState,
    pub version: u32,
    pub os: String,
    pub arch: String,
    pub runners: Vec<String>,
    pub aliases: Vec<String>,
    pub apps: Vec<String>,
    pub policy_rev: u64,
    /// The policy's offline limit (ms): a job runs this long with the main gone. 0: not said.
    #[serde(default)]
    pub offline_limit: u64,
    /// Agents there may do anything its user can, in its home folder too (`HOME_ALIAS`).
    #[serde(default)]
    pub full: bool,
    /// What each runner, by its name, does unasked (`auto`, `full`); one not in it asks. From `LEVELS` on.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub access: BTreeMap<String, String>,
    /// A job may be given more than its runner's level (`Start.mode`). From `TASKS` on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub raises: bool,
}

/// A user's answer to a pending approval. Bound to the request: a stale one is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub job: JobId,
    pub ticket: Ticket,
    /// The request's digest, as the worker sent it in `Pending`.
    pub digest: Key,
    pub policy_rev: u64,
    pub answer: Reply,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Reply {
    Allow,
    Deny {
        message: Option<String>,
    },
    /// One answer per question, in order.
    Questions {
        answers: Vec<Chosen>,
    },
}

/// `ottospace_core::ask::Chosen`: the options picked, by index, and any words under "Other…".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub options: Vec<usize>,
    pub other: Option<String>,
}

/// `ottospace_core::ask::Question`, its text untrusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub header: String,
    pub question: String,
    /// Each option's label and description.
    pub options: Vec<(String, String)>,
    pub multi: bool,
}

/// Main to worker, after `Welcome`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToWorker {
    /// `paired`: its pin matched ours; else both discard and pair again.
    Welcome {
        paired: bool,
    },
    /// `alias`: one of the worker's folders, never a path. No argv: the worker builds it.
    /// `policy_rev`: the policy the main chose under; another is `Rejected { reason: Stale }`.
    Start {
        job: JobId,
        runner: String,
        model: Option<String>,
        alias: String,
        mode: Option<String>,
        prompt: String,
        policy_rev: u64,
        /// The runner's effort level. This and `told`: only to a worker of `TELLS` or later.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// Added to the runner's system prompt: a saved agent's instructions, a skill's page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        told: Option<String>,
        /// The work it goes on with, its pack sent whole before (`Part`). Only to a worker of `MOVES` or later.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<Work>,
        /// Names a new branch and worktree of its own, made there at the folder's `HEAD` before it is accepted. Its
        /// branch, or why it has none, is a `Note` of its events. Only to a worker of `OWNS` or later.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own: Option<String>,
    },
    /// A task's work is to come for `job`, in the folder `alias`: commits this side has, newest first. Answered
    /// with `Has`, or `Rejected`. A new one drops a pack half sent.
    Offer {
        job: JobId,
        alias: String,
        policy_rev: u64,
        commits: Vec<String>,
    },
    /// Part `n` (from 0) of the pack, base64: each answered with `Took` before the next is sent.
    Part {
        job: JobId,
        n: u32,
        data: String,
        last: bool,
    },
    /// Give an ended job's work back (`GIVES` or later). `commits`: what this side has, newest first. Answered
    /// with `Work` and its pack's parts, or `Kept`, each saying its `ask`: another's is an ask given up. A new one
    /// drops a pack half given: a part before the `Work` that answers it is the dropped one's, never `Got`.
    /// `look` (`LOOKS` or later): only to show it, so its agent may still run.
    Fetch {
        job: JobId,
        ask: u64,
        commits: Vec<String>,
        #[serde(default)]
        look: bool,
    },
    /// The worker's `Part` `n` is written: the next may come.
    Got {
        job: JobId,
        n: u32,
    },
    /// Go on with the job's session. Never a session id: the worker bound it to the job.
    Resume {
        job: JobId,
    },
    /// A part, base64, of an image the user attached to what comes next on this connection (`SEES` or later): the
    /// `Send` of that `op`, or the job's `Start` (0). In order, an image after another; `last`: of its image.
    Image {
        job: JobId,
        op: u64,
        data: String,
        last: bool,
    },
    /// `op`: journalled, so a retry is applied once. Its images come before it.
    Send {
        job: JobId,
        op: u64,
        text: String,
    },
    Answer(Answer),
    Interrupt {
        job: JobId,
    },
    Stop {
        job: JobId,
    },
    /// Ask the job's runner for its account's usage limits (`LIMITS` or later). From then on, on this
    /// connection, the worker says them (`ToMain::Limits`), as turns say them too.
    ReadLimits {
        job: JobId,
    },
    /// List the worktrees tasks got there (`TREES` or later): answered with `Trees`.
    ReadTrees,
    /// Remove one, `changes` its files not committed as the user saw them: refused if that changed. Its branch
    /// goes only if it holds no commit of its own. Answered with `Trees`, `why` if it was not.
    DropTree {
        alias: String,
        name: String,
        changes: u32,
    },
    /// This main keeps evidence (`ATTACHES` or later): said on each connection, before its `Start`s. A job started
    /// without it has no tool to attach any.
    TakesEvidence,
    /// `EvidencePart` `part` of piece `n` is written: the next may come.
    EvidenceGot {
        job: JobId,
        n: u64,
        part: u32,
    },
    /// Piece `n` is kept, or `why` it is not: no more of it is sent.
    EvidenceKept {
        job: JobId,
        n: u64,
        why: Option<String>,
    },
    /// This main answers `Query` (`QUERIES` or later): said on each connection, before its `Start`s. A job started
    /// without it has no tool to ask one.
    TakesQueries,
    /// This main keeps `Query::Note` too (`NOTES` or later): said as `TakesQueries` is.
    TakesNotes,
    /// The answer to query `n`, or why not (`failed`).
    Queried {
        job: JobId,
        n: u64,
        said: String,
        failed: bool,
    },
    /// Events up to `seq` are in.
    Ack {
        job: JobId,
        seq: u64,
    },
    /// The lease goes on for these jobs.
    Renew {
        jobs: Vec<JobId>,
    },
    /// The main forgot the worker: its jobs end.
    Revoke,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Rejection {
    /// The alias is not one of the worker's.
    Alias,
    /// The runner, model or mode is not allowed or not installed.
    Runner,
    /// The same job id came with other content.
    Conflict,
    /// The answer's digest, policy revision or expiry no longer matches.
    Stale,
    Policy,
    /// The work of a moved task: why it cannot land there. Only to a main that sent an `Offer`.
    Work {
        why: String,
    },
}

/// The worker's reading of itself. Percentages; `disk`: free and total bytes of its shared
/// folders' volume with the least free (`(0, 0)`, also absent: not read; before: its home's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vitals {
    pub cpu: u8,
    /// Each core's share busy; empty, also absent: not said (an older worker).
    #[serde(default)]
    pub cores: Vec<u8>,
    pub memory: u8,
    /// Memory used and all there is, in bytes; `(0, 0)`, also absent: not said.
    #[serde(default)]
    pub ram: (u64, u64),
    #[serde(default)]
    pub disk: (u64, u64),
    pub on_battery: bool,
    pub locked: bool,
    pub jobs: Vec<JobId>,
}

/// One window of the runner's plan: its length, percent used, when it starts again (ms since 1970).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub mins: u64,
    pub used: u8,
    pub resets: Option<u64>,
}

/// One pending approval, resent after every reconnect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub ticket: Ticket,
    pub digest: Key,
    pub tool: String,
    pub label: String,
    pub detail: String,
    pub questions: Vec<Question>,
}

/// Worker to main.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToMain {
    Hello(Hello),
    Vitals(Vitals),
    Accepted {
        job: JobId,
    },
    /// The commits of an `Offer` it has too.
    Has {
        job: JobId,
        commits: Vec<String>,
    },
    /// `Part` `n` is written.
    Took {
        job: JobId,
        n: u32,
    },
    /// A job's work as it is there (`Fetch`), as `msg::Work`'s: its pack follows. `commits`: how many the
    /// main lacks; `files`: changed or new since `head`; `base`: of a look, the commit it left the default branch at.
    Work {
        job: JobId,
        ask: u64,
        commit: String,
        head: String,
        commits: usize,
        files: usize,
        #[serde(default)]
        base: Option<String>,
    },
    /// Part `n` (from 0) of that pack, base64: the next once the main `Got` it.
    Part {
        job: JobId,
        n: u32,
        data: String,
        last: bool,
    },
    /// Its work stays there, and why.
    Kept {
        job: JobId,
        ask: u64,
        why: String,
    },
    /// The branch a `Start`'s work, or a new task with a worktree of its own, is on there, made for it: after its
    /// `Accepted`.
    Landed {
        job: JobId,
        branch: String,
    },
    Rejected {
        job: JobId,
        reason: Rejection,
    },
    Ev {
        job: JobId,
        seq: u64,
        event: Event,
    },
    Pending {
        job: JobId,
        pending: Vec<Pending>,
    },
    /// Events `from..to` are gone from the ring: a `Snapshot` follows.
    Gap {
        job: JobId,
        from: u64,
        to: u64,
    },
    Snapshot {
        job: JobId,
        seq: u64,
        running: bool,
        last_turn: String,
    },
    Exited {
        job: JobId,
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// A stopped job's processes the worker found still alive: it never says such a job stopped.
    Survivors {
        job: JobId,
        pids: Vec<u32>,
    },
    /// The runner's usage limits, only to a main that asked on this connection: an older one ends the
    /// session at it. Not an `Ev`, never replayed: the next read says them again. `whole`: all its
    /// plan has; whole and empty, it cannot say.
    Limits {
        job: JobId,
        windows: Vec<Window>,
        whole: bool,
    },
    /// Its worktrees as they are now, and why the one asked to go stayed. Only to a main that asked.
    Trees {
        trees: Vec<Tree>,
        why: Option<String>,
    },
    /// The `Send` of that `op` came with its images: they need not be sent again.
    Seen {
        job: JobId,
        op: u64,
    },
    /// A file `job`'s agent attached, its parts to follow: only to a main that said `TakesEvidence` on this
    /// connection. `n` numbers it: a new one of the job means the one before was given up.
    Evidence {
        job: JobId,
        n: u64,
        what: Evidence,
    },
    /// Part `part` (from 0) of piece `n`, base64: the next once the main `EvidenceGot` it.
    EvidencePart {
        job: JobId,
        n: u64,
        part: u32,
        data: String,
        last: bool,
    },
    /// `job`'s agent asks something of the main: only to one that said `TakesQueries` on this connection
    /// (a `Note`: `TakesNotes`).
    Query {
        job: JobId,
        n: u64,
        query: Query,
    },
    /// A routine's run, bounded: the main checks them before it writes them.
    Artifacts {
        job: JobId,
        verdict: String,
        report: String,
        notes: String,
    },
}

/// A runner's event, as the link carries it. `ottospace-agents`' `Event`, its text untrusted, with
/// no image: frames stay on the worker. `station`, `status` and `by` are names. No session id:
/// the worker binds it to the job. Side questions come later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Event {
    Started {
        model: Option<String>,
        mode: Option<String>,
    },
    TurnStarted,
    TextDelta {
        text: String,
    },
    Text {
        text: String,
    },
    ToolStart {
        id: String,
        parent: Option<String>,
        tool: String,
        station: String,
        label: String,
        detail: String,
    },
    ToolEnd {
        id: String,
        failed: bool,
        output: String,
    },
    Subtask {
        id: Option<String>,
        description: String,
    },
    SubtaskEnded {
        id: Option<String>,
        status: String,
        summary: String,
    },
    Note {
        text: String,
    },
    DeniedBy {
        tool: String,
        by: String,
    },
    ModelFallback {
        from: Option<String>,
        to: String,
    },
    /// The approval itself comes as `ToMain::Pending`.
    Permission {
        ticket: Ticket,
    },
    AutoDenied {
        tool: String,
        label: String,
        reason: String,
        detail: String,
    },
    PermissionClosed {
        ticket: Ticket,
    },
    Usage {
        context: Option<u64>,
        window: Option<u64>,
        cost_micro_usd: Option<u64>,
        output: Option<u64>,
    },
    Compaction,
    TurnFinished {
        outcome: String,
    },
    Error {
        kind: String,
        retrying: bool,
    },
    Unknown {
        kind: String,
    },
}
