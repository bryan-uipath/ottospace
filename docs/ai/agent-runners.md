# Agent runners: a native conversation in the drawer

Stage 1 (`task-conversation.md`, PR #84) puts the agent's own TUI in a docked terminal on the
right. The user asks for more: "a non-terminal" conversation, "easy to copy and paste,
potentially visualize images, make links clickable, render markdown or code snippets properly",
an activity view, and "a Rust abstraction over agent runners". This note picks how, and
`crates/ottospace-agents` is the non-UI part of it. Stages 2a and 2b are built for Claude Code: see
"Native view: what is built".

Written 2026-11-13 against Claude Code 2.1.323 and codex-cli 0.166.0 on macOS.

## Decision

**Drive each CLI's structured mode ourselves and render natively (option a). Keep the terminal
as a tab for what only the TUI does (option c's fallback).**

| | Claude Code | Codex |
|---|---|---|
| Process | `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio` and `--session-id <uuid>` or `--resume <uuid>` | `codex app-server` (stdio, JSON-RPC, experimental) |
| Messages in | a `user` line on stdin | `turn/start` |
| Text out | `stream_event` text deltas, then the whole `assistant` message | `item/agentMessage/delta`, then `item/completed` |
| Approvals | `control_request` `can_use_tool` → our `control_response` | server requests `item/commandExecution/requestApproval`, `item/fileChange/requestApproval` → our response |
| Interrupt | `control_request` `interrupt` | `turn/interrupt` |
| Side question (btw) | `control_request` `side_question` (undocumented) | none yet |
| Model mid-flight | `control_request` `set_model` | none yet (`turn/start`'s `model`) |
| Resume | `--resume <uuid>` | `thread/resume` |

Not `codex exec --json`: it has no approval channel. Its docs offer a read-only sandbox,
`--sandbox workspace-write` or `--approve-for-me` (automatic review). The drawer's crux is that
the user answers, so Codex goes through the app server. `exec --json` stays a fallback for a
read-only run if the app server proves too unstable.

### The options

| | (a) Structured mode, native view | (b) Hidden TUI in a PTY, mirror the session file | (c) Hybrid |
|---|---|---|---|
| Send a message | a JSON line; text and images exact | type into the PTY: bracketed paste, races the TUI's own editor | (a) |
| Streaming text | token deltas | the file has whole messages only, written late | (a) |
| Tool calls, results | in the stream, with ids | in the file (`ottospace-sessions` reads them) | both |
| **Permission prompts** | a request we answer; the drawer draws it | drawn by the TUI in a hidden terminal: we would have to screen-scrape it and type keys | (a) |
| Interrupt | a control message, the session stays | Esc into the PTY | (a) |
| Resume | flag or request | the TUI's flag | (a) |
| Images | base64 (Claude), a path (Codex) | paste or a path in text | (a) |
| Sub-agents | Claude: `parent_tool_use_id`; Codex: other threads' items | session file and sub-agent files | (a), plus files for history |
| Slash commands | Claude: skills and `/model` etc. work in `-p`, TUI-only ones (`/login`, `/config` UI, `/resume` picker) do not. Codex: no slash commands in the protocol | all | terminal tab |
| Cost, context | Claude: `result.total_cost_usd`, `modelUsage[*].contextWindow`, per-message `usage`. Codex: `thread/tokenUsage/updated` with `modelContextWindow` | from the file, window estimated for Claude | (a) |
| Breaks when | the stream format changes (documented for Claude; experimental for Codex) | the TUI's drawing changes (not an interface at all) | |

(b) fails at the crux: answering a permission prompt means reading a hidden TUI's screen. It
is a worse terminal, not a better conversation.

**When the drawer falls back to the terminal tab:** the user asks for it (a "Terminal" toggle
in the drawer header), a TUI-only command (`/login`, interactive pickers, `/config` UI,
plugin/MCP setup flows), a request the native client refuses (Codex
`item/tool/requestUserInput`, MCP elicitation, auth refresh; Claude control requests other than
`can_use_tool`), or the structured process exits with a startup error. The fallback runs the
stage 1 command with `--resume <id>`: the same session, in the TUI. Never both at once on one
session: the drawer stops its structured process first.

### Who answers a permission, and what an answer grants

- Only the user answers: `Origin::User` in the core, as stage 1 does for `TaskTalk`. A socket
  client's request to answer is refused (`agents::USERS_ALONE`), and `capture_start`'s
  test-only gate is the precedent for an E2E-only way in. A `Ticket` is made only by a parser,
  so an answer always names a request the CLI really asked; the shell maps it to an index.
- **An answer is Allow (this one request, exactly as displayed) or Deny (with an optional
  message to the agent). Nothing else: no "always", no session rule, no policy or amendment.**
  Claude: `allow` with the input sent back as it came, or `deny`; never `updatedPermissions`,
  and the CLI's `permission_suggestions` are never read. Codex: `accept` or `decline`; never
  `acceptForSession`, `acceptWithExecpolicyAmendment` or `applyNetworkPolicyAmendment`.
- **What the user approves is derived from the request's payload, never from text the model
  describes it with. What cannot be shown in full is not approvable in one step. A grant is
  never wider than what was displayed.**
  - The payload is one line per field, `label: value`, built only by `Payload::field`
    (`payload.rs`), which escapes every value: `\` `\n` `\r` `\t` written out, other control
    characters, Unicode line separators and bidirectional controls as `\u{…}`. So no value can
    forge a line or hide text (`rm x\u{202e}gnp.y`). The labels are fixed words. A test asserts
    the runners never write a payload any other way; property tests assert that for any strings
    the payload has exactly one line per field, each starting with its label.
  - Claude Bash/PowerShell: `command:`, then `option: key = value` for every input field but
    `description`; any other Claude tool: `input:` its whole input as JSON (a `Write`'s content
    included); then `blocked path:` if the request has one. A `blocked_path` that is not text is
    denied. Codex command: `command:`, `cwd:`, then `field: key = value` for every other field
    of the request but its ids (`approvalId`, `itemId`, `threadId`, `turnId`, `startedAtMs`)
    and `reason`, `unknown field: …` for one not in the schema. Codex file change: a line per
    change, `update|add|delete|change: <path>` with a move's destination (`-> <path>`) and
    `[outside the working directory]`; `grant root:` if asked; the other fields; then a `diff:`
    line per change (kept from `item/started` and `item/fileChange/patchUpdated`).
  - Allowed only when Allow provably grants this one action, per the protocol schema. Codex
    `accept` is "User approved the command" / "the file changes"; proposed amendments apply
    only through decisions we never send, so a request that merely proposes one may be allowed
    (and shows it). Declined, shown, with a reason pointing to the terminal view
    (`Event::AutoDenied`): a field the client does not know (not in the 0.166 schema); a
    `networkApprovalContext` (a managed-network approval may let the host in past this one
    command); a `grantRoot` (writes under a root for the rest of the session).
  - `Event::Permission.detail` is the payload whole, or its first 4 KB and `… [N more bytes]`
    with `cut: true`; `ticket.full()` holds all of it. **UI rule: no one-click Allow on a cut
    request.** The drawer shows the full text (scrollable) first; Allow is enabled after it.
  - Over 1 MB (`MAX_APPROVABLE`) a request is denied (`Event::AutoDenied`, its start shown), as
    is a Codex approval with no command or for changes never announced.
  - The model's description (Claude's `description`, Codex's `reason`) is `claim`: shown apart,
    smaller, labelled as the agent's words, never as what is approved.
- The drawer shows the request in the transcript where the call is: tool, label, the payload as
  untrusted text, the claim, and two answers: **Allow** (↵) and **Deny** (⎋, with an optional
  message). Stopping the turn is the separate Stop. A request the CLI withdraws
  (`control_cancel_request`, `serverRequest/resolved`) disappears. Granting more than one call
  stays a TUI or settings act until the stage below.
- Neither CLI times out a prompt: the task shows "Needs you" while one waits.
- The permission mode and approval policy are the user's own settings, as in the TUI, until they pick a mode
  (see "Permission modes").

### Later: session grants ("always allow")

Not built, on purpose: three review rounds found a grant wider than what was shown (forwarded
CLI suggestions that could `setMode` or add directories; file rules that are gitignore patterns
covering a directory and every edit tool; host rules covering every URL; a Codex
`acceptForSession` summary built beside the payload that understated a `grantRoot` or a path
with a newline, and an exec "always" labelled with the command that granted network access).
A later stage may add them only under these requirements:

- A grant is never wider than what was displayed.
- The grant's text is generated from the exact payload sent back (the rule or decision
  itself), never from a parallel summary.
- Runner-proposed rules and policies (Claude's `permission_suggestions`, Codex's
  `proposedExecpolicyAmendment`, `proposedNetworkPolicyAmendments`) are never forwarded.
- Network/host and directory-root grants each need their own explicit prompt, never folded
  into a command or file approval.
- Each grant kind proven exact from the runner's documented rule grammar, with a test that a
  near-miss (a directory, a pattern character, an alias, a wrapper) is refused.

### The session file still matters

Both CLIs still write their session files in these modes. `ottospace-sessions` stays the source
for history (a session started elsewhere, or before Taloplex), the activity view's counts
after a restart, and sub-agents' own calls. The live stream is the source for the drawer while
Taloplex runs the process. One rule: a live session's view folds stream events; on reopen it
folds the file, then follows the stream.

### After a restart: whose session is it

The bug (2026-11-15): after quitting and reopening, every task talked to before said "its
session is live in another terminal: go on with it there", for good. Cause: a task's link keeps
the state it last took from its session (`Link.state`), and `agent_start` refuses a link that
says `running`. `AgentStarted` sets it to `running`; only `AgentExited` sets it back. While the
agent runs the stream moves the task's own state (`chat_state`) and leaves the link. A quit
sends no `AgentExited`, so the task file kept `"state":"needs_you"` with
`"session":{"state":"running"}`. At the next start that read as "at work elsewhere", and since
the link no longer matched the task's state, `sessions::follow` never corrected it. No process
held anything.

What says a session is in use, and what is believed after a restart:

| Signal | Source | After a restart |
|---|---|---|
| `Link.state == running` | the task file: the last run's word | not believed: `RestoreTasks` sets it (and a task still `running`) to needs-you (`Model::settle_links`); the task follows its session again |
| `Found.active` | the session file changed in the last 30 s | for a link kept as running: a file not written since this run began is no work of now (`Model::ours_at`, `left`): our agent's last words. Written after: at work elsewhere. Any other link: as before (a session adopted from another terminal, written just before the start, is at work) |
| `Found.held` | a `sessions/<pid>.json` of it names a live process (Claude Code only; `claude -p` writes one too: Probes, 4) | believed, unless that process started more than a minute after the record was last written (`sessions::holds`): a pid used again by another program. Every record of a session is read (`SessionRef.holders`): one of a killed process hides no live one |

The cases:

- **Taloplex quit and its agent ended.** Every quit ends its agents first (`on_app_quit`): a
  native one's process group is killed (as Stop does), a terminal one is hung up on. On
  restart: not live. The drawer shows what the session's file has (`Model::watch_target`, a
  task's past: calls, diff cards, the user's messages and the model's replies as a chat shows
  them (`Cursor::with_words`); `Transcript.past`, not
  read-only), the composer offers Resume, and a message goes on with `--resume <id>`.
- **Taloplex died (crash, `kill -9`) and its agent lives on.** Its stdin closed with us: the
  CLI ends by itself, at once when idle, after its turn otherwise. While it lives it holds the
  session and may write to it: the refusal stands, as for any holder, and is gone with the
  process. Taloplex keeps no record of the pids it started, so it never signals a process
  after a restart: a pid alone does not say the process is ours. Not built: a record of our
  agents (pid and start time) to stop one left over.
- **Another terminal runs `claude --resume <id>`.** Held (its record, its live process) or
  written since the start: the refusal stands, the session is watched, Take over once idle.
  The note does not say which terminal: `Found` has `held`, not the pid. Not built.
- **A killed agent's record.** `SIGKILL` leaves `sessions/<pid>.json` behind. The pid is gone
  (not held); once another program has it, its start time is after the record (not held).
- **Stopped, then quit within 30 s.** The link says needs-you, so the file's last writes read
  as work for what is left of the 30 s: the refusal shows, and goes by itself. Not fixed: the
  core does not keep, across a restart, which agents ended lately.

Known gap, as before: Codex records no process. A Codex session at work elsewhere that wrote
nothing since Taloplex started reads idle for its first 30 s; `codex resume` then joins it
through its daemon or is refused by the thread's lock (Probes, 1), it does not branch.

## One description per runner (`ottospace-core::runner`)

The runners are a closed enum, `RunnerId { Claude, Codex }`, and each has one `RunnerSpec`: a
`const` struct of plain data. Code asks the spec, never the name: no `match "claude"` outside
the spec. On the wire (task files, the socket, the settings) a runner stays its name, a string,
read with `RunnerId::named` where a decision needs it.

- **Identity.** `name` (the `@` tag and the wire name), `display`, the default `models`, and
  `ids_named` (Claude's model ids start with its name, so `claude-opus-5-5` is tag and id both).
- **Terminal.** `program`, `model_flag`, `resume` (a flag or a subcommand), and `session`:
  `Chosen { flag }` (we pick the id: `--session-id`) or `Found { how: NewInFolder }` (the CLI
  names it; `agents::find_sessions` finds it). `chooses_session()` asks which.
- **Structured.** `status` (`Verified | Experimental | None`), `answers` (`AllowOnce`, `Deny`;
  never a session grant), `interrupt`, `asks`, `side_question` (a btw: see "Side questions"), `set_model` (see "Model mid-flight").
- **Disk.** `held` (the files name the live process) and `cwd` (the files record where it started).
- **Attach.** `watch`, `take_over_when_idle` (`Yes | No`) and `attach_live`
  (`No | ViaOwnTerminal | ViaDaemon`), stated even where the answer is no.

The id type lives in the core (pure). `ottospace-sessions` and `ottospace-agents` depend on the
core for it and are looked up by it: `ottospace_sessions::reader(id, &dirs)` gives a
`SessionReader`; `ottospace_agents::structured(id, ..)` gives the argv and a `Wire`.

The table, written by a test from the specs (`runner::tests`): every capability of every runner.

|  | Claude Code | Codex |
| --- | --- | --- |
| name | `claude` | `codex` |
| model ids carry the name | true | false |
| session id at start | chosen (`--session-id`) | found: new in its folder |
| resume | `claude --resume <id>` | `codex resume <id>` |
| structured mode | Verified | Verified |
| permission answers | [AllowOnce, Deny] | [AllowOnce, Deny] |
| interrupt | true | true |
| asks the user | Some("AskUserQuestion") | Some("async questions") |
| side question (btw) | true | false |
| model set mid-flight | true | false |
| permission mode set mid-flight | Now | NextTurn |
| effort | Some(Flag("--effort")) | Some(Config { flag: "-c", key: "model_reasoning_effort" }) |
| held (live holder on disk) | true | false |
| cwd on disk | true | true |
| cwd moves with the agent | true | false |
| watch | Yes | Yes |
| take over when idle | Yes | Yes |
| attach live | ViaOwnTerminal | ViaDaemon |
| told of Taloplex | SystemPrompt { flag: "--append-system-prompt" } | ServerOnly |
| Taloplex's MCP server | Some(ConfigJson) | Some(Overrides) |

What is verified, and how:

- Session ids, resume and model flags: `claude --help` (2.1.323) and `codex --help` (0.166.0),
  and the stage 1 terminal mode, which uses them (`task-conversation.md`).
- Structured mode: Claude's permission envelope, allow and interrupt seen in the real probe
  (below); Codex's app server is experimental by its own `--help`, and its command approval and
  interrupt were seen in the probe, and a file-change approval in the attach probes (below);
  `grantRoot` and `networkApprovalContext` were not.
- Held: Claude Code's `sessions/<pid>.json` (`sessions.md`); Codex records no process, though a
  held `thread-writer-locks/<id>.lock` refuses a `flock` (Probes, 1; not read yet).
- Take over when idle: both continue the same id once the holder is gone (Probes, 5). A Codex
  thread the daemon holds is refused to a private `codex app-server` for minutes after its
  clients leave; through the daemon (the TUI's `codex resume`) it is not.
- Watch: both files grow a record at a time while the session runs, and a tool call's start
  is on disk before its result (Probes, 3 and 4). Neither file has text deltas.
- Attach live: Claude: an interactive or `-p` session is live only in the terminal running it;
  `--resume` from elsewhere does not join it, it branches the same file (Probes, 4). Only a
  `--bg` session is joined, by `claude attach <id>`. Codex: a thread on the shared app-server
  daemon (where the TUI runs by default) is joined by a second daemon client, live (Probes, 1).
- Asks the user: Claude Code 2.1.327, `claude -p` against a stand-in API that called
  `AskUserQuestion`: its `can_use_tool` request carries `input.questions`; allowed with
  `updatedInput` = that input plus `answers` (question text → the label; several labels joined
  by `", "`, one that holds `", "` or `"` quoted as JSON; or the user's own words), the tool
  result reads "Your questions have been answered: …". Allowed unchanged it reads "The user did
  not answer the questions." A question left out of `answers` is no answer: the CLI lists only
  the others (its tool result skips a question with no entry), and with none says the user did
  not answer. Codex: codex-cli 0.179.0-alpha.3 (2026-12-18, `gpt-6.2-sol`, a `codex app-server`
  told to ask before acting, with no collaboration mode, `default` and `plan`) never sent
  `item/tool/requestUserInput`. It asked with an `agentMessage` of `delivery: "async"` and
  `questions` (each a `title` and plain-string `options`), then held its turn open with `sleep`
  items of 60 s, past 4 minutes. A `turn/steer` with the answer as text ended the sleep, and it
  replied and completed the turn. So the wire reads that message as a question card
  (`Ticket` `CodexAsk`) and sends the user's pick into the turn: one question's label or words
  alone, several a `title: answer` line each, Esc `ask::DECLINED`. Its turn ending (Codex gave
  up, or a stop) closes the card. A message typed meanwhile is queued, as with Claude's card.
  `requestUserInput` is still refused.

Where the UI asks the spec today: a new session's id (`chooses_session`: the task is linked at
once, or its session is sought), the sessions sought and read (`reader`), the held check
(`disk.held`), and a resume (`take_over_when_idle`). Seams not wired, on purpose:

- `attach.attach_live`: joining a running session (Claude's background attach, Codex's daemon).
- `structured.answers` and `interrupt`: the card always offers Allow (once) and Deny, and Stop; both
  runners' specs say so.
- `display`: the drawer header and rows still show `name`, as before.

Wired with the native view: `structured.asks` (a request for that tool is a question card,
`ask::Form`), `structured.status` (`Verified` → the drawer may draw it natively,
`Model::drawable`), `attach.watch` (`Yes` → a
session at work elsewhere is watched read-only, `Model::watch_target`) and
`take_over_when_idle` (`Yes` → Take over once it is idle, `Model::take_over_ready`).

### Adding a third runner

1. A variant in `RunnerId`, in `ALL`, and its `RunnerSpec` const in `runner.rs`; every field
   stated, from its `--help`, with `No` where nothing was seen to work.
2. The per-runner fields of the settings: `settings::AgentModels`, `settings::SessionDirs`,
   `ottospace_sessions::ConfigDirs`, `agents::Models` (and `Models::of`), `Action::SetAgents`,
   and `config::session_dirs` for its default folder.
3. A `SessionReader` in `ottospace-sessions` and its arm in `reader`; fixtures for it.
4. If it has a structured mode: a `Wire` in `ottospace-agents` and its arm in `structured`.
5. The table above (the test prints the rows to paste), and the guide's list of runners.

## The common model (`crates/ottospace-agents`)

```rust
pub trait Wire: Send + 'static {          // pure: lines in, lines and events out
    fn opening(&mut self) -> Vec<String>;
    fn read(&mut self, line: &str) -> Output;          // events + replies to write at once
    fn write(&mut self, input: Input) -> Result<Vec<String>, Refused>;
    fn awaits_answer(&self, head: &str) -> bool;       // may an unreadable line be a request?
}
pub trait Process {                         // driver::Driver implements it
    fn send(&self, input: Input) -> io::Result<()>;
    fn events(&self) -> &Receiver<Event>;               // ends with Exited
    fn stop(&mut self);                                  // close stdin
    fn kill(&mut self) -> io::Result<()>;
}
enum Input { Send { text, images }, Answer { ticket, answer }, Interrupt }
enum Answer { Allow, Deny { message } }                // this one request, or not
enum Event {
    Started { session, model, mode }, TurnStarted,
    TextDelta { text: Untrusted }, Text { text: Untrusted },
    ToolStart { id, parent, tool, station, label, detail: Untrusted }, ToolEnd { id, failed },
    Permission { ticket, tool, station, label, detail: Untrusted, len, cut, claim: Untrusted },
    PermissionClosed { ticket }, AutoDenied { tool, label, reason, detail: Untrusted },
    Usage { context, window, cost_micro_usd }, Compaction,
    TurnFinished { outcome }, Error { kind, retrying }, Unknown { kind },
    Exited { code, stderr: Untrusted },
}
// By runner id: `claude -p …` or `codex app-server`, and its wire.
fn structured(runner: RunnerId, cwd: &Path, model: Option<&str>, start: &Start) -> Option<(Argv, Box<dyn Wire>)>;
```

- `claude::argv(model, start)` and `codex::argv()` are fixed tables. A model id passes the core's
  `agents::is_name`, a session id is a UUID (`is_uuid`, mirrored from `task-start`'s
  `agents.rs`: whichever PR merges second calls the core's). The prompt is never in argv.
- Text deltas and `Text`: deltas build the live block; `Text` is that block whole and replaces
  it. Both runners fit this without ids.
- Labels reuse `ottospace-sessions`: `claude::describe` (now `pub`) and `station::*`. A command's
  label comes from the program tables; a path shows its last two parts; ids are FNV hashes.
- A control or server request nobody will answer gets an error reply at once, so a CLI never
  waits on a question the drawer cannot show.
- Lines are capped at 32 MB (Claude's tool results carry images as base64); a longer one is
  dropped as it streams and reported as `Unknown { kind: "oversized" }`. If its first 1 KB says
  it may be a request the CLI waits on (`awaits_answer`), it cannot be answered, so the driver
  kills the session with `Error { kind: "oversized_request" }` rather than leave it waiting.
- The driver: piped stdio, the CLI in a process group of its own. One thread reads stdout
  (→ protocol → events, replies), one writes stdin from a queue (a CLI that stops reading
  stdin never blocks a send or a reply), one keeps stderr's last 4 KB, one waits for the exit
  (`waitid` with `WNOWAIT`), kills what the CLI left in its group (a background command, an MCP
  server) while the group's id is still held, then reaps it. `kill` and dropping a driver kill
  the whole group. No clock decisions: the one sleep gives stderr up to half a second to finish.
- Turns: Claude names no turn start, so its first output after a `result` is `TurnStarted`. An
  interrupt with no turn running sends nothing; a Codex interrupt before the turn has an id is
  sent when the id comes. A Codex thread or turn that fails to start ends as a failed turn.

Tests: 32 unit (incl. the approval rules: an answer grants this call alone, a blocked path
shown and an unreadable one denied, one escaped line per field for any strings, cut and
auto-deny, every changed path, move and escaped newline, every exec field, and the declines of
an unknown field, a network approval and a `grantRoot`), 6 driver tests against fake
`claude` and `codex` scripts (`tests/fakes`) that replay hand-written fixtures and record argv
and stdin (a turn with a permission asked and allowed, a turn interrupted, stdin closed; a
background command ended with its CLI; an unreadable request; a send to a CLI that reads
nothing), and 4 property tests (every fixture value swapped
for 15 other values and types, every line cut at every character, random bytes; a sentinel never
reaches a label or `Debug`). Two ignored probes of the real CLIs (`tests/real.rs`, below).

## Trust rules

Everything in the stream is model- or tool-written, including what looks like the CLI's own
words (a tool result, a file the model read, a web page it fetched). The four that sum them up,
each held by code named here:

- **A grant is never wider than what was displayed.** The card shows the payload `Payload::field`
  built, and Allow sends that one request back as it came (`Answer::Allow`). A request cut at
  4 KB cannot be allowed until it was shown whole (`Card::allowable`, `TalkExpand`); past 1 MB it
  is denied unseen. No "always", no session rule.
- **Nothing is fetched.** No `img()` of model text: a web image is a link, a local one a thumbnail
  read by us (`conversation::read_thumb`). The watch view reads only the session's own file.
- **Nothing opens without the user's click.** `links::target` is the one judge; the shell opens
  only what it gave, only for `Origin::User` (`open_link`), and checks a file again with its links
  resolved. A test run opens nothing (`drawer.native.opened` records it).
- **Only the user answers.** Sends, answers, Show all, the Deny's message, Esc, interrupts and the
  Chat | Terminal switch are `Origin::User` only (`chat::USERS_ALONE`), and only for the
  conversation shown; the composer's text too (`FieldEdit` on `talk`). `AgentEvents` comes from
  the shell's runner (`System`); a client's is refused (`chat::RUNNERS_ALONE`). The property test
  checks each.

1. **Untrusted is a type.** Text, command lines, paths, tool input and stderr are `Untrusted`:
   no `Serialize`, and `Debug` prints a length. Only labels (`tool`, `label`, `station`, `kind`,
   `model`, `session`) may reach the control socket's state, by `sessions.md`'s rules, and the
   guide marks the name-shaped ones as untrusted data. Transcript text never goes into the
   socket's state; an agent reading the socket sees that a call ran, not what it said.
2. **The markdown renderer** (stage 2a) builds GPUI elements from a parsed tree, never HTML.
   - No remote fetch, ever: an image whose source is a URL is drawn as a link, not loaded
     (an image URL is an exfiltration channel: the model can encode secrets into it). GPUI's
     `img()` fetches any string that parses as a URI, so the renderer never passes it model text:
     only `ImageSource::Image` from bytes we read.
   - Local images only from the task's repository or from what the user attached, read by us
     (`Image::load`: regular file, 20 MB, sniffed PNG/JPEG/GIF/WebP; no SVG).
   - Links: shown with their real target on hover; opened only on the user's click; only
     `https` and `http` (scheme checked case-insensitively, as written and after
     percent-decoding; a plain host, no user name; no control, space or bidi character),
     everything else drawn as text (`mailto` too, for now). A link's text that looks like a URL
     but differs from its target shows both.
   - A link to a path becomes a link only inside the task's repository (`..` resolved, then
     links resolved again before the click acts); a click reveals it in Finder (`reveal_path`),
     never opens or runs it. Bare paths in text are not made links.
   - No HTML blocks or inline HTML rendered: shown as text. No autolinking of bare hosts.
   - Code blocks: monospace, a copy button, no execution affordance. Terminal escapes in text
     are stripped before drawing.
3. **Answers and sends are the user's.** Permission answers, interrupts, stop, and the message
   text come only from `Origin::User`. One exception: a resume after a usage limit the user chose
   (`TalkResume`, `docs/ai/later.md`) sends `continue`, alone, as `System` once the window resets,
   only while nothing was said since. A socket client may read a conversation's labels; whether
   it may ever send a message is a separate trust decision (as `type` is today) and not in this
   plan.
4. **Argv.** A fixed table plus a name-shaped model and a UUID. The shell runs it through the
   login shell for `PATH` as stage 1 does (`"$SHELL" -lic 'exec "$@"' -- claude …`).
5. **Data exposure.** stderr may hold tokens: it is `Untrusted`, never logged, never in the
   core, the state, the trace or a failure folder. Once the agent has ended, its last 4 KB is kept
   in the shell (`Drawer::details`), cleaned (`transcript::clean`) and its token-shaped parts
   hidden (`secrets::hide_lines`, through `transcript::details`), and drawn only after the
   user's click on Show details. The state says only `details: true` and the exit code.
   Copy of a message or block goes to the clipboard, never to the state's `copied` (a test
   run's clipboard is `copied` itself). Images the user attaches are read once and sent; nothing
   is cached on disk by Taloplex.
6. **Prompt injection** cannot be prevented here; the defence is the approval step being a real
   human act with the real command shown, and nothing auto-approved by Taloplex.

## Native view: what is built

- **Core** (`transcript.rs`, `model/chat.rs`, `links.rs`): a transcript per conversation folded
  from the runner's events (user messages, streamed text replaced by the whole block, tool rows
  with label and state, sub-agent calls marked, auto-denials, notices, usage), capped at 400
  entries or 4 MB (256 KB an entry); the oldest are counted and dropped from memory, the session
  file keeps them; scroll-back does not read them again. A draft, a Deny's message and Esc's
  state per conversation, so the conversation shown can change at any time. Cards queue in
  order and are answered once. Task state follows the stream: Running while a turn runs, Needs
  you while a card waits or once it ends; the rail's live line is the stream's current call.
  The view (`Model::talk_view`): the user's pick, else `conversation_view` where the spec's
  structured mode is verified, else Terminal; kept in `layout.json` (`drawer.views`).
- **Shell** (`conversation.rs`, `markdown.rs`): `structured(...)` from the spec, through the
  login shell, the first prompt on stdin; events translated, tickets numbered; markdown blocks
  (pulldown-cmark 0.13.6, no `html` feature) drawn with `StyledText`/`InteractiveText`; code
  blocks with Copy; Copy and Copy as Markdown per message; a working row; the card; a multi-line
  composer (`field.rs`, up to 8 lines). Keys (`chat::key`): on a card ↵ does nothing, `a` `d`
  `s` `m`; in the composer ↵ sends (or denies with the message), ⇧↵ a new line, Esc leaves, Esc
  Esc interrupts. While a turn runs (or a card waits) ↵ queues the draft (`Chat.queue`, kept
  with its task as `Task.queued`, a count in the state): each goes alone, in order, once the
  conversation is idle (`Model::send_queued`); the user's Stop holds them until their ↵. ⌘↵
  (`TalkSendNow`) sends now: into the turn where `Structured::mid_turn` (Codex: `turn/steer`
  with `expectedTurnId`), else the turn is stopped and it goes first.
- **Mid-turn messages, Claude Code (`mid_turn: true`).** Probe 2026-11-25 (2.1.332, `claude -p
  --input-format stream-json`): a user line written while a `sleep 10` call ran reached the model
  at the call's end, and one `result` closed both ("done BANANA"). With no call left (a long
  text reply), the line ran as a turn of its own after the `result` (`init`, reply, `result`). No
  `priority` needed. The wire (`claude.rs`) counts what runs: a `result` clears it, a turn's first
  output sets it, so an interrupt reaches whichever turn runs.
- **Stop while a steer waits (#525).** Probe 2026-12-07 (2.1.337, same flags, `--model haiku`,
  a temp folder): an interrupt with a steered line not yet run ends the turn (`result`
  `error_during_execution`, `aborted_tools` mid-`sleep`, `aborted_streaming` mid-reply), then the
  CLI runs the line as a turn of its own (`init`, reply, `result`): mid-`sleep` it ran the
  `sleep` again. An interrupt written just after a `result`, before the steer's turn says
  anything, stops that turn. A line written there (`send_queued`'s moment) got a turn of its
  own, not folded (one run). So the wire holds a stop asked while a steer waits, during the turn
  (race 3) or after its `result` (race 1), and sends it as the steer's turn starts (its `init`
  or first output), unless a message was sent after the stop. A message written after a steered
  turn's `result`, before the next turn, counts as a steer too. Logged (`event_log`, ids only): `steer_stop_carried` (`race`
  1 or 3) when a held stop is sent; `steer_queue_early` (race 2) when a message is written after
  a steered turn's `result` before another turn starts: the moment a fold could happen, also
  after a steer that folded in.
- **A session no task owns** keeps no queue: while its turn runs ↵ sends into the turn; where
  it cannot (a card waits, the agent stops) the words stay in the box.
- **Switch.** Chat → Terminal is refused while a turn runs or a card waits; Terminal → Chat at
  any time (the TUI is hung up on, as Stop). The core marks the switch and stops the agent; the
  shell kills the native group or hangs up on the TUI (SIGKILL after 3 s) and says
  `AgentExited` only once the process is gone; then the core resumes the session in the other
  view. Never two processes on one session.
- **Watch.** A session at work or held elsewhere, whose spec says `watch: Yes`, is followed from
  its file (`ottospace-sessions`, read each second): its calls, their edits' diff cards,
  sub-agents, errors and a notice per message, never its text; no turn, no card. The header
  says "Watching · updates per message": the file has whole records, never deltas (Probes, 3
  and 4). Its text stays out by the sessions crate's rule, "names, never content": the file is
  another process's conversation, and its output feeds rows, the rail and `ottospace sessions`.
  An edit's change is the one exception, and only for the watch view's cursor
  (`Cursor::with_edits`).
- **Diff cards** (`diff.rs`). A call that edits a file carries its change, built from the call's
  input by the core from borrowed JSON: Claude `Edit` (old/new: the lines both share at start
  and end as two lines of context around the ones that differ; `replace_all` shown),
  `MultiEdit` (one file, a break between edits), `Write` (all added), `NotebookEdit`
  (`new_source` added; a cell's `delete`: no card); Codex's `fileChange` item (`changes[].kind.type` `add`:
  its `diff` is the content, `delete`, `update` with `move_path`: a unified diff) and
  `apply_patch` in a rollout (`*** Add/Update/Delete File:`, `*** Move to:`). At most 40 lines a
  card, 240 bytes a line, 8 files; the rest counted, never copied. Each line goes through
  `transcript::clean` (the markdown model's rule), drawn as plain monospaced text: no
  markdown, no links. The path shows relative to the repository; a click reveals it only by
  `links::target`, for an absolute path, on the user's click. The state has counts only
  (`entries[].diff`: changes, added, removed, lines kept, more). Take over, when `take_over_when_idle` and it is
  idle, is the user's open of it (a resume).
- **Never silent.** An agent that ends says how (exit code or signal), and whether anything
  came back since it started: "The agent ended before replying (exit 0). Terminal view may show
  why." Show details opens its stderr (above). A failed turn and an error say "The agent
  reported: <kind>": a `result` with `is_error` names the assistant message's `error` code (an
  API key's `authentication_failed`); a `result` subtype or a record no table has still gives
  its kind, and a record that looks like an error (`is_error`, an `error` field, "error" in its
  kind) is an error. Every other line no rule reads, but for the known quiet ones
  (`ottospace_agents::is_quiet`: hooks, status, a call's 30 s heartbeat), is a row where it first
  came: "(unknown output) <kind>", its kind again before the user's next message counted on it (`× 3`). The state has
  the count alone (`not_understood`); the event log its kind (`unknown_output`, a `WARN`, at its 1st, 2nd,
  4th, 8th.. time; a quiet one's as `quiet_output`, no `WARN`). A quiet one that says the runner did or
  noticed something (`ottospace_agents::ACTIVITY`: git state, a hook's start, a thought, a permission check,
  Codex's plan and diff, MCP servers, skills) is counted on one closed row at the end of its turn,
  "Runner activity · 4", each kind under it (setting `runner_activity`). Not on a phone.
- **Not built:** images attached from the composer (the runner takes them; no picker
  yet), syntax colouring, drag selection, other rich tool results, the
  radial activity view (2c), mailto links, bare paths as links.
- **Unverified against the real CLI:** that `claude -p --session-id` writes the session file
  as the TUI does (the docs' `--no-session-persistence`, "only works with --print", implies it
  does; the driver tests use a fake), so time and tokens per model, the resume after a switch
  and the watch view depend on it; the shape of `permissionMode` in `system/init` beyond the
  probe's `default`/`auto`.

### The stages as planned

- **2a. Transcript and composer.** Markdown via `pulldown-cmark` (pure Rust, no I/O; already in
  the local cargo registry as 0.13.x, not yet a dependency) into GPUI elements. GPUI 0.2.2 (the
  repo's version) has `StyledText` (runs of styles), `InteractiveText` (click and hover on
  character ranges: links), `img` with `ImageSource`, `list`/`uniform_list` for long transcripts,
  and `App::write_to_clipboard` / `App::open_url`. It has **no markdown element and no text
  selection** on `StyledText`: Zed's `markdown` crate is not published on crates.io. So: copy
  buttons per message and per code block first; drag-selection is its own piece of work later.
  Syntax colouring: none at first (monospace), a later choice.
- **2b. Permissions and quick answers.** The request card in the transcript, keys for the four
  answers, "Needs you" on the task while one waits; the core gets `Action::AgentEvent` (labels
  only) and `Effect::AnswerPermission`, both from `Origin::User` only.
- **2c. Activity view.** The radial view from the same events: `station` per call, sub-agents
  (`parent`), context ring from `Usage { context, window }`. The same fold as
  `ottospace-sessions`'s `Snapshot`, fed by stream events while live.

## Verified and UNVERIFIED

Sources: `claude --help` (2.1.323); code.claude.com/docs `headless`, `cli-reference`,
`agent-sdk/typescript` (message types, `CanUseTool`, `PermissionResult`, `PermissionUpdate`,
`ModelUsage`), `permissions` (rule grammar: exact Bash rules, gitignore file rules, `Edit` covering
every edit tool, `domain:` rules); `codex exec --help`, `codex exec resume --help`, `codex app-server --help`, and
`codex app-server generate-json-schema --out <dir>` (0.166.0, offline); learn.chatgpt.com/docs
`non-interactive-mode` (exec's JSONL events).

Verified from those sources: every flag above exists; stream-json output needs `--verbose`;
the shapes of `system/init`, `stream_event`, `assistant`, `user`, `result` (incl.
`total_cost_usd`, `modelUsage[*].contextWindow`), `system/api_retry` error codes; every Codex
request, notification and approval shape and decision value used (from the generated schema).

Verified by the real probes (`tests/real.rs`, run 2026-11-13 with the user's approval, Claude
Code 2.1.323 on `haiku`, codex-cli 0.166.0 on the user's default model, each in a new empty
folder; they print protocol names and key names, never text):

| What | Seen |
|---|---|
| Claude's permission envelope | stdout `{type: control_request, request_id, request: {subtype: can_use_tool, tool_name, input, tool_use_id, permission_suggestions, description, display_name, blocked_path}}`; our `{type: control_response, response: {subtype: success, request_id, response: {behavior: allow, updatedInput}}}` is accepted: the file did not exist when the request came and existed after Allow |
| `--permission-prompt-tool stdio` | accepted by 2.1.323: prompts come to us as above |
| Why the first Claude run asked nothing | the user's settings set the permission mode to `auto` (`system/init.permissionMode`): the classifier approved the `touch`. With `--setting-sources project` (probe only: the user's settings not loaded, in an empty folder) the mode is `default` and the request came. Taloplex keeps the user's mode: the drawer sees only what falls to a prompt |
| `system/init` | sent after each user message, after any `SessionStart` hook events: `Started` comes once per turn |
| Claude interrupt | our `control_request {subtype: interrupt}` is answered `control_response {subtype: success}`; the turn ends `result {subtype: error_during_execution, is_error: true, stop_reason: null, terminal_reason: aborted_streaming}` with no text after. The parser now reads `terminal_reason` (`aborted*`); its own flag counts only when the turn did not succeed |
| Codex order and JSON-RPC | `initialize` → result → `initialized` + `thread/start` → result works without `"jsonrpc"`; in a folder that is not a git repository |
| Codex approval | asked under the user's config. `item/started` (commandExecution) comes before `item/commandExecution/requestApproval`, whose params carry `availableDecisions` (not in the plain schema; in `--experimental`'s: "decisions the client may present") — that alone made the first run decline. It grants nothing, so it is now known; Allow is offered only when it lists `accept`. `additionalPermissions` (also experimental) declines as wider. After Allow: `serverRequest/resolved`, the item completes, the file exists |
| Codex interrupt | `turn/interrupt` → `turn/completed` with `turn.status: interrupted` |

### Rows (2026-11-17, Claude Code 2.1.326)

The event names and fields below were read from the CLI's own bundled code (its record
builders; the binary was read, never run), and fixed in
`tests/fixtures/claude/synthetic-2.1.326-rows.jsonl`:

| Line | Fields read | Row |
|---|---|---|
| `system.task_started` | `tool_use_id`, `description` | none when its call has a row (a sub-agent's, a background shell's): that row runs until the task ends; else "Started a subtask: <description>" |
| `system.task_notification` | `status` (`completed`, `failed`, `stopped`/`killed`), `summary`, `tool_use_id` | when its call has a row, the row is done, or failed, and only a completed one says nothing; else, and for a failure or a stop, "Subtask done: <summary>" (failed, stopped, ended). A task still running when its process ends: failed. The task runs while one started by `tool_use_id` has not ended |
| `system.permission_denied` | `tool_name`, `decision_reason_type` | "Denied: <tool> by your settings" (`rule`, `subcommandResults`), "by the permission mode", "by auto mode", "by a hook", …; none for `permissionPromptTool` (the user's own Deny here, already a notice) |
| `system.permission_check_status` | none | none: its `status` is `checking` or `done`, a check under way; what it decided comes as `permission_denied` or as a `can_use_tool` request (the card, then "You allowed/denied …") |
| `system.notification` | `text` | "Claude Code: <text>" |
| `system.model_fallback`, `model_refusal_fallback`, `model_consent_fallback` | `originalModel`/`original_model`, `fallbackModel`/`fallback_model` (names) | "The model changed: A → B"; the header's model follows |

Quiet now (known, nothing to show): `system.task_progress`, `task_updated`, `task_summary`,
`background_tasks_changed`, `session_state_changed`, `session_title_changed`,
`session_metadata`, `post_turn_summary`, `permission_check_status`. Others the code names and
the parser still counts as not understood (seen in the binary, never in a recording):
`turn_preempted`, `late_allow_not_run`, `session_writes_lost`, `elicitation_complete`,
`memory_recall`, `tool_host_result`, `file_attachments_missing`, `instruction_size_warning`,
`mirror_error`. The session file's own `system` records (`informational`, `local_command`,
`turn_duration`, `api_error`, `stop_hook_summary`, `away_summary`, …) are not read by the watch
view.

A call's row shows its gist (`ottospace_core::gist::claude`, from its input): Bash and PowerShell
the command's first line in monospace, `…` if more lines follow, its `description` on a muted
second line; Read, Edit, Write, MultiEdit, NotebookEdit the path relative to the task's
repository (else as written); Grep and Glob the pattern, and `in <path>` if given; WebFetch the
host (no port, path or query), and for a URL whose authority is not plain (a user name, `\`,
`%`, non-ASCII, an invalid IPv6 address or port, longer than a host and port can be) "unclear
host · " and the URL as written; WebSearch the query; Agent and Task "Started a subtask:"
and the description; any other tool its first string argument, by key name, of at most 80
characters on one line, not credential-shaped; nothing to show: `tool · label` as before. Every word is cleaned
(`transcript::clean`, after control characters are written out, `\u{1b}`, so an escape left
open hides nothing after it), credential-shaped parts hidden (`secrets::hide`), on one line,
cut at 400 bytes and again to the row with an ellipsis; no markup, no link. A command longer
than the 16 KB kept ends in `…`. A click (or its sneak label) opens a command's row: the command
whole and its output (the tool result's text, at most 16 KB, kept only for a command), both
drawn with credential-shaped parts hidden. A row the CLI says on its own time (a note, a
subtask's end, a denial, a fallback) goes before a reply that is streaming, so the reply stays
one. A sub-agent's calls are indented, in the order they came: with
two sub-agents at once, their calls interleave. The state has the gist's shape alone (`summary`: kind, lines, note) and
`expanded`; a watched session gets the same rows from its file (`Cursor::with_edits` carries the
gist and the output, as it carries an edit's change). Not built: Codex gists, ↵ on a focused row
(the drawer has no row focus: a click or a sneak label opens it).

A run of two or more of the agent's own calls, with only calls between, is one group
(`transcript::groups`): a sub-agent's calls inside a run go with its call. A resumed sub-agent's
(SendMessage), its call not in the run, count as the agent's own: a run of them is a group, titled
by its sub-agent's description when its call is earlier in the transcript. Its head: the first call's description (`Gist::description`: a command's
note, a sub-agent's description), else `<n> calls`; a braille dot a call (`transcript::dots`, eight
to a cell), done ones green, failed ones their own red cells and `<n> failed`, and a spinner
(`transcript::SPINNER`, a frame each 100 ms on the working line's frames, `counts.shimmer_frames`;
still while the working line is: Reduce Motion, waiting on the user, no turn) while one runs. A call's own mark is the same cell: `⠿` dim green
done, red failed, the spinner running. Closed until the user's click or its sneak label
(`chat-group:<key>:<first row's id>`) opens it, never by itself, a failure included; a row the user opened before the next call made it a group keeps it open, and closing a group closes its rows. Drawn as a raised card, its rows under a rule. The state's
`transcript.groups`: each one's `at`, `entries`, `calls`, `running`, `failed` and `expanded`,
never its title. Not built: icons for a call's kind, a group's duration (the transcript keeps no
call times).

Lines no rule reads (`Unknown`), and what becomes of them:

| Runner | Kind | Decision |
|---|---|---|
| Claude | `system.hook_started`, `system.hook_response` (the user's hooks) | a start: on the Runner activity row; the rest quiet; later the activity view's Hooks station |
| Claude | `system.status` | stay `Unknown` (turn events say the same) |
| Claude | `rate_limit_event` | `Limit`: when the refusing window resets (Resume after a limit) |
| Claude | `command_lifecycle` with a `wakeup_source` | `WakeOver`: a wake the agent set fired; its time is `Wakes`, from the `tool_use_result` of `ScheduleWakeup` (`scheduledFor`) or a one-off `CronCreate` (`nextFireAt`). Seen in 2.1.356. A repeating schedule's later times are never said: not read |
| Claude | `system.vcs_state_changed` | on the Runner activity row (`ACTIVITY`). Seen in 2.1.358; its fields not recorded |
| Claude | `system.thinking_tokens` | on the Runner activity row, once a thought; later a "thinking" indicator (stage 2a) |
| Codex | `thread.status.changed`, `account.updated`, `remoteControl.status.changed` | stay `Unknown` |
| Codex | `mcpServer.startupStatus.updated` | on the Runner activity row; later an event: MCP servers on the activity view (stage 2c) |
| Codex | `account.rateLimits.updated` | `Limit`, by quota (`limitId`), as Claude's |

Still UNVERIFIED:

| What | Why it matters |
|---|---|
| Whether `updatedInput` is required on allow | We send the original input back, which works either way |
| Codex `grantRoot`, `networkApprovalContext` | Not triggered by any probe; declines are built from the schema |
| Which client a daemon thread's approval goes to when two are subscribed | Not triggered: the daemon probe ran no tool |
| The Claude `control_cancel_request` | Not seen; `PermissionClosed` relies on the SDK's shape |

The probes, each one short model session on the user's account (approval needed each time):

```
OTTOSPACE_REAL_CLI=1 cargo test -p ottospace-agents --test real -- --ignored --nocapture claude_real
OTTOSPACE_PROBE_ISOLATED=1 OTTOSPACE_REAL_CLI=1 cargo test -p ottospace-agents --test real -- --ignored --nocapture claude_real
OTTOSPACE_REAL_CLI=1 cargo test -p ottospace-agents --test real -- --ignored --nocapture codex_real
```

## Side questions (btw)

A question on the side while the agent works or waits on a card: answered from its context,
never in the main conversation, never an interrupt. Opt-in per runner:
`RunnerSpec::structured.side_question`. Every btw control and action asks it; Codex says no, and
nothing is offered.

**Claude Code** (probed on 2.1.327 against a local stand-in API, no real call; undocumented, so
`real-2.1.327-side.jsonl` pins it). A control request on the drawer's own `claude -p` process:

```
→ {"type":"control_request","request_id":"btw-1","request":{"subtype":"side_question","question":"…","history":[{"question":"…","response":"…"}]}}
← {"type":"system","subtype":"control_request_progress","request_id":"btw-1","status":"started"}
← {"type":"control_response","response":{"subtype":"success","request_id":"btw-1","response":{"response":"…","synthetic":false}}}
```

- Works mid-turn and while a `can_use_tool` waits; the model sees a pending call as still in
  progress. It uses no tools and writes nothing to the session file.
- The CLI keeps no thread: the caller passes the earlier answers back in `history` (omitted
  when empty). Only the model's own answers go there, never a `synthetic` one.
- `synthetic: true`: the CLI's own words, such as `(API error: 400 …)`. Shown, marked.
- A refused one is `control_response` `{subtype: error, error}`: `SideFailed`. A progress
  `status: api_retry` is the CLI retrying: nothing shown.
- The wire (`claude.rs`) numbers requests `btw-<id>` and reads a progress or response line only
  for an id it sent and has not had answered: `SideStarted`, `SideAnswer { text: Untrusted,
  synthetic }`, `SideFailed`. One question at a time per thread (the CLI has a
  `side_question_busy`).

**Core** (`model/btw.rs`). A thread per conversation (`Chat::btw`): question/answer pairs, the one
in flight, its input. `BtwOpen`, `BtwKeys`, `BtwAsk`, `BtwUse` and `BtwClose` are the user's
alone (`btw::USERS_ALONE`); `BtwAnswered` and `BtwFailed` the shell's runner's (`System`). Answer
text is `Text`, never in the state. The thread ends with the agent's process (`AgentExited`, or a
new start), with its conversation (the task closed), or on ×. Interrupting the main turn leaves
it. "Use as my answer" fills the open question card's "Other…" as plain text (the shell's
`markdown::plain_line`, sent with the answer in `BtwAnswered`), else the composer as markdown:
never sent.
The property check holds that a btw step sends no message, answers no card, interrupts nothing
and leaves the transcript as it was.

**Shell** (`btw.rs`). ⌘⇧K in the conversation (a key of the
conversation's own, `btw::is_key`, not a binding), opens the column left of the conversation; the
drawer widens by its width. Headed "btw · read-only", ×, the thread (answers as markdown, as a
reply is drawn), its input. The state has `drawer.native.chats.<key>.btw`: `offered`, `open`,
`keys` and counts, never a question or an answer.

**Codex: none yet.** Its app server's `thread/fork`, read-only and ephemeral, is the possible
later route: a fork answers, the main thread never sees it.

## Model mid-flight

The model at the drawer's foot opens a menu (`MenuOf::Model`) of its runner's listed models
(`Model::talk_models`), the one it runs on checked, while its agent runs in the native view.
Opt-in per runner: `RunnerSpec::structured.set_model`. A pick is `Action::TalkModel` (the user's
alone, as the menu is) → `Effect::AgentSetModel` → `Input::SetModel`.

**Claude Code** (probed on 2.1.333, 2026-12-01):

```
→ {"type":"control_request","request_id":"ottospace-1","request":{"subtype":"set_model","model":"claude-haiku-5-5"}}
← {"type":"control_response","response":{"subtype":"success","request_id":"ottospace-1","response":{"model":"claude-haiku-5-5"}}}
```

- Before a turn, between turns and mid-turn: mid-turn, the next model call uses it (that turn's
  `result` lists both models in `modelUsage`). Each later turn's `system/init` names it.
- The wire reads the answer to its own request as `Started { model }`: the foot says the new
  model at once.
- Kept for its resume: a task's pick rewrites its `@agent` tag (on disk), a session no task owns
  keeps it in memory (`session_models`). `Start::Resume { model }` passes `--model <id>` (both
  CLIs take it on a resume; Codex's app server in `thread/resume`). A task's tag that named a
  model when it was filed resumes on it too.

**Codex**: `turn/start` takes a `model` for its turn; not sent yet.

## Permission modes

`agents::Permission`, picked by the user alone (the box's picker, a conversation's chip). Claude Code's are its own
`--permission-mode`. Codex's (`Terminal::modes`; each `approval_policy="on-request"`):

| Mode | Sandbox | Who answers what it stops |
| --- | --- | --- |
| manual | read-only | the user |
| accept edits | workspace-write | the user |
| plan | read-only, in Codex's plan mode | the user |
| auto | workspace-write | Codex's reviewer (`approvals_reviewer="auto_review"`); what it refuses is a row |

Probed 2027-01-01 (codex-cli 0.179.0-alpha.3, real turns):

- `thread/resume` ignores `-c`: a thread stays in the mode it was left in, plan mode too. So the mode goes in each
  `turn/start`, with `collaborationMode` (`plan` or `default`, its model and effort the thread's; `experimentalApi`). A
  saved agent's `developer_instructions` stand in both.
- A thread opened with `workspace-write`, by its field or `-c`, makes Codex write `trust_level = "trusted"` for the folder
  in the user's `config.toml`; a turn's `sandboxPolicy` does not. So with a mode picked the thread opens read-only, and
  only its turns write. The TUI asks for trust itself.
- Set mid-turn, that turn ends as it began. The chip says `auto → plan` until then (`SetMode::NextTurn`).
- A plan is an item of its own (`plan`), drawn as the reply. To carry it out, pick another mode and say so.
- `sandboxPolicy` replaces the user's `sandbox_workspace_write` (folders, network): read by
  `config/read` as the thread opens and as a mode is picked; a message sent meanwhile waits for it.
- No config key starts the TUI in plan mode: in Terminal, `plan` is read-only and asks; ⇧⇥ there for Plan.

With none picked, a new thread's chip says which of these the user's own settings are; else `mode`.

## Real-CLI check

0.1.0 shipped the native view as the default, tested only against the fake `claude`, and it
never got a reply from the real one (the CLI was stopped over the terminal Taloplex was
started from; see the driver's `setsid`). Until this check passed, `conversation_view`
defaulted to `terminal` (`settings::DEFAULT_VIEW`).

On 2026-12-18, `codex_real` passed with codex-cli 0.179.0-alpha.3. The file appeared only
after approval and the second turn ended interrupted. Both runners now default to native chat.

2026-11-14: `real_cli_native_smoke` passed on Claude Code, and the user's own build drew the
native chat. The default returned to `native` for Claude Code. Run the check again, with the user's approval (one short model session
on their account, on `claude-haiku-5-5`), before a change to the driver or the native view
ships:

```
OTTOSPACE_REAL_CLI=1 cargo test -p ottospace --test e2e -- --ignored --nocapture real_cli_native_smoke
```

It drives a private instance (`OTTOSPACE_HOME` and the socket under temp, a scratch repository)
and fails unless each step holds. By hand, the same shape, with Taloplex started from a
terminal (the case that failed) and once from Finder, `"conversation_view": "native"`:

1. A new task with a trivial prompt ("Reply with the single word ok"), ↵: the reply shows,
   the header names the model and the folder the agent runs in.
2. A second message: its reply shows; no "(unknown output)" row.
3. Chat → Terminal: the TUI opens on the same session; Terminal → Chat: the transcript is
   back, "Session resumed".
4. Its session file exists: `<config dir>/projects/<repo slug>/<session id>.jsonl`.
5. Another task's row, then this one's, its rail cell, its tab: no bubble is added, nothing
   starts again, nothing flickers.
6. Stop, then type a message and ↵: it starts again and the message is sent.
7. A broken start (`PATH` without `claude`, say): the chat says how it ended, and Show details
   shows the CLI's words.

## Fixtures

`crates/ottospace-agents/tests/fixtures/claude`: what the fake `claude` (`tests/fakes/claude`)
replays and the parser tests read. Each file starts with a `_fixture` line that says where it
came from, and the CLI version if recorded.

| File | Source |
|---|---|
| `turn1*.jsonl`, `turn2*.jsonl` | hand-written from the SDK reference and the probes above |
| `real-2.1.325-turn.jsonl` | recorded: one turn of 2.1.325 that answers "ok" (hooks, `system/init`, `system/status`, the stream events with the whole `assistant` before `content_block_stop`, `rate_limit_event`, `result/success`) |
| `real-2.1.327-side.jsonl` | recorded against a stand-in API: four `side_question` requests while a `can_use_tool` waits (an answer, a follow-up with `history`, a `synthetic` API error, an `error` for a malformed history), then the turn completes. Its `sent` lines are what the client wrote; `tests/side.rs` writes the same |
| `real-2.1.325-no-reply.jsonl` | its hook lines alone: all a run prints when stdin closes before a message; it then exits 0 |
| `synthetic-auth-failure.jsonl` | SYNTHETIC: an API key's failure as the docs describe it, never recorded |
| `synthetic-error-result.jsonl` | SYNTHETIC: a retry, failed turns, a subtype and a record type no table has |

A recording is scrubbed before it is written: structure, order and keys as they came; ids,
paths, text, hook output, counts and account fields made up; protocol names (`type`,
`subtype`, …) kept. Re-record when the CLI's version changes (one short model session on the
user's account, with their approval), read the files through, and commit them:

```
OTTOSPACE_REAL_CLI=1 cargo test -p ottospace-agents --test real -- --ignored --nocapture claude_record
```

## Probes: attach, watch and take-over (2026-11-13)

Run with the user's approval, each in a new `mktemp -d` folder (a `git init` with one file), on
sessions the probe made: Claude Code 2.1.325 (`--model haiku`), codex-cli 0.166.0 (the user's
default model, `effort: low`), whose shared daemon was app-server 0.169.0 (already running, the
user's; not stopped). Python drivers over the CLIs' stdio, a PTY for the TUIs. 14 model turns.
The Claude TUI runs were started without the `CLAUDE*` variables of the Claude Code session
running the probe: inherited, they turn session persistence off.

**1. Codex daemon and attach.** `codex agents` is a TUI browser of the daemon's sessions;
`codex queue --thread <id> --message <text> [--resume]` queues a message (neither run). The TUI
uses the daemon unless `--no-daemon`. The daemon's socket
(`~/.codex/app-server-control/app-server-control.sock`) speaks JSON-RPC over WebSocket;
`codex app-server proxy` pipes stdio to it (send an HTTP upgrade first: `101 Switching Protocols`).

| Run | Seen |
|---|---|
| Private `codex app-server` A holds thread T (idle); a second private server B: `thread/resume T` | `-32600 thread T already has an active writer`; B's `thread/loaded/list` lacks T |
| A killed (`SIGKILL`); B: `thread/resume T` | ok: `~/.codex/thread-writer-locks/T.lock` stays on disk but the lock is released. A file there is not "held"; a held one refuses a non-blocking `flock` (`EAGAIN`) |
| Daemon clients P1, P2 (`app-server proxy`). P1 `thread/start`, `turn/start`; P2 `thread/resume T` mid-turn | ok, `status: {type: active}`; P2 got the rest of P1's turn live (65 of its 79 deltas, then `turn/completed`) |
| P2 `turn/start` | ok; P1 got every event of P2's turn. Both clients saw `thread/status/changed` (active / idle) even before P2 resumed |
| Both `thread/unsubscribe` (`unsubscribed`), clients gone; a private server: `thread/resume T` | 3 s later: `already has an active writer` (the daemon keeps it loaded); about 12 minutes later: ok |

So: a session on the daemon can be watched and joined live by another daemon client; a session
in a private `codex app-server` (what `ottospace-agents` starts) cannot be joined by anyone, and a
resume in another server is refused, not forked (through the same daemon it joins). Live/held: `thread/resume` is refused; on disk, the lock
file's `flock`; on the daemon, `thread/loaded/list` and `thread/status/changed`.

**2. Codex file-change approval** (private server, `thread/start {sandbox: read-only,
approvalPolicy: on-request}`, prompt "create a.txt containing 1 with apply_patch"):

```
item/started   {item: {type: fileChange, id: "exec-<uuid>", changes: [{path: "<cwd>/a.txt",
                kind: {type: add}, diff: "1\n"}], status: inProgress, startedAtMs, completedAtMs: null},
                threadId, turnId, startedAtMs}
item/fileChange/requestApproval  id 0  {threadId, turnId, itemId: "exec-<uuid>", startedAtMs,
                reason: null, grantRoot: null}
← {"id":0,"result":{"decision":"accept"}}
serverRequest/resolved {requestId: 0}; item/completed {status: completed}; turn/diff/updated; a.txt written
```

No `availableDecisions` and no `item/fileChange/patchUpdated`. The schema's answers: `accept`,
`acceptForSession`, `decline`, `cancel`; Taloplex sends only the first and third. It matches
`codex.rs`: every field is an id, `reason` or a null `grantRoot`, the change was announced by
`item/started`, so the request is offered. The real lines are now a unit test
(`a_real_file_change_approval_is_offered_and_accepted`).

**3. Codex watch.** The rollout (`thread.path`, `~/.codex/sessions/YYYY/MM/DD/rollout-*-<id>.jsonl`)
is created at the first turn and grows a record or a few at a time, within ~20 ms of the matching
event: `response_item/custom_tool_call` (the patch) was on disk 170 ms *before* `item/started` and
the approval, `custom_tool_call_output` after `item/completed`. Agent text is on disk as the whole
message at `item/completed`; deltas are never written. The first write is large (~175 KB of
instructions and tool lists).

**4. Claude.** `claude --help` (2.1.325): `--bg` ("Start the session in the background … With
--resume <session-id>, continues that session in the background under the same ID, or starts a
copy and says so when the session is already running"), `claude agents [--json] [--cwd <path>]`,
`claude attach <id>`, `logs`, `stop`, `rm`, `respawn`, `--fork-session`, `--remote-control`,
`--cloud`, `--teleport`.

| Run | Seen |
|---|---|
| A: `claude -p --input-format stream-json … --session-id U`, one turn, idle, alive | `sessions/<A pid>.json` with `sessionId: U`, `kind: interactive`, `status: idle`; `claude agents --json --cwd <dir>` lists it |
| B: `claude -p --resume U "Reply with the word two."` while A lives | not refused: exit 0, `session_id` U, appends to U's file |
| A's next turn: "the word you replied before this" | `one`, not `two`: A never saw B. In the file B's turn and A's both hang off A's first reply: a silent branch in one file |
| A exits; C: `claude -p --resume U` | same id, same file, continues A's branch (B's is left aside) |
| Interactive TUI A (PTY, `--session-id V`), idle; `-p --resume V` | as above: not refused, same id |
| A second TUI `claude --resume V` while A lives | opens normally with both turns; `claude agents` lists two `interactive` holders of V |
| `claude --bg --model haiku "Reply with the word one."` | ignores `--session-id` ("--bg manages the session id"), prints `backgrounded · <short id>`; starts `claude daemon run --origin transient`, which exited by itself once the sessions were stopped |
| `claude -p --resume <bg id>` while it runs | refused: `That session is running in the background (<id>). Run claude attach <id> to open it, or claude stop <id> first to resume it here. Add --fork-session to branch off a copy instead.` |
| `claude --bg --resume <bg id>` | `session <id> is already running in the background, so this started a copy as <new id>` |
| `claude attach <bg id>` (PTY) | the live session's TUI: transcript and composer |

Watch: the file grows a record at a time: the `tool_use` message ~1 s after the stream showed
it and before its `tool_result`; text as whole messages ~30 ms after the stream's. No deltas.

**5. Take over when idle.** Codex: after the holder exits (cleanly or killed) `thread/resume`
continues the same id and file. A thread the daemon holds stays refused to a private server for
a while after its clients leave: take it over through the daemon. Claude: after the holder exits
`--resume` continues the same id; while one lives, `--resume` (but of a `--bg` session) is *not*
refused and branches the file, so the `held` check (`sessions/<pid>.json`) must come first.

What watch mode can rely on:

| | Claude Code | Codex |
|---|---|---|
| Tail the file live | yes, a record at a time; a call's start before its end | yes, a record at a time; a call's start before its end |
| Text deltas | no (stream only) | no (stream only) |
| Live holder | `sessions/<pid>.json`, `claude agents --json --cwd` | lock file `flock`; daemon `thread/loaded/list`, `thread/status/changed` |
| Join live | only `--bg` sessions, by `claude attach` in a terminal | daemon sessions, by a daemon client; never a private `app-server`'s |
| Resume while held | not refused (branches the file) but for `--bg` (refused) | refused by another server (`active writer`); joined through the same daemon |

Left on disk: the probe's session files (Claude: `projects/<scratch>/…jsonl`; Codex: two rollouts
under `sessions/2026/11/13/`), the scratch folder's trust entry in Claude's `.claude.json`, and
the three stopped, removed `--bg` sessions' records (`claude rm` keeps the conversation).

## Project MCP servers (spike, 2026-11-18)

The report: flow-workbench's `.mcp.json` declares `playwright`. The TUI asks once per project
whether to use it; the native chat never asks, and the question first shows on a switch to the
Terminal view. The ask was a card in the chat that saves the answer where the CLI keeps it.

Run against Claude Code 2.1.328, `claude -p` with Taloplex's flags, `HOME` and
`CLAUDE_CONFIG_DIR` in a new `mktemp -d`, `ANTHROPIC_BASE_URL` at a local stand-in API (no real
API call), a temp git project whose `.mcp.json` declares two stdio servers, `harmless` and
`other`: a Python script that logs each start and request and answers `initialize` and
`tools/list`. "Seen" is a run; "code" is the CLI's bundled code, read, never run.

**1. Headless, nothing approved: the servers start.** Seen. Both started (`initialize`,
`tools/list` in their logs) and `system/init` listed
`mcp_servers: [{name: "harmless", status: "connected", source: "project"}, …]`, their tools
`mcp__harmless__ping` in `tools`. Code: the approval check (`status`, then `by`) answers a server
neither enabled nor disabled `{status: "approved", by: "non_interactive"}` when the session is
non-interactive and the project setting source is on. `system/init` and `mcp_status` carry no
per-server approval reason (`by` reaches only a telemetry count): the stream does not tell a
server the user approved from one the CLI approved for being headless. **So the native chat runs
every project server not disabled, unasked, as it stands.** The TUI asks first; `-p` also skips
the workspace-trust dialog. In headless mode only a rejection matters: an approval changes
nothing a run can see.

| Start | `system/init.mcp_servers` | Started |
|---|---|---|
| nothing in the settings | both, `connected`, `source: project` | both |
| `.claude/settings.local.json` `disabledMcpjsonServers: ["harmless"]` | `other` only: a rejected server is left out, not reported | `other` |
| `--settings '{"disabledMcpjsonServers":["harmless","other"]}'` (a flag, nothing written) | `[]` | none |
| local `enabledMcpjsonServers: ["harmless"]`, flag disables `other` | `harmless` | `harmless` (as with no approval) |
| cwd two folders below the `.mcp.json` | both | both: ancestors' `.mcp.json` count |
| `--ignore-persisted-trust` or `CLAUDE_CODE_IGNORE_PERSISTED_TRUST=1` | `[]`, even with `enabledMcpjsonServers` or `enableAllProjectMcpServers` in local settings | none: local approvals are not believed either |
| `--setting-sources user` | `[]` | none (and the project's own settings are dropped) |

A pending server is never reported in headless mode: it is started (above), or, held back by a
flag or by `--ignore-persisted-trust`, absent from `init` and from `mcp_status`.
`claude mcp list` does print `⏸ Pending approval (run \`claude\` to approve)` for one, without
starting it (seen), and `claude mcp get <name>` its scope, command and args; but both are text
for a person, and `list` health-checks, so can start, every approved server not disabled for
the project.

**2. Where approval is kept.** Code (the TUI's dialog "New MCP server found in this project:
<name>", one pending server): the project's local settings, `<project>/.claude/settings.local.json`,
by the CLI's settings writer, merged:

| Choice | Written |
|---|---|
| Use this MCP server | `enabledMcpjsonServers`: the name appended if absent |
| Use this and all future MCP servers in this project | the same, and `enableAllProjectMcpServers: true` |
| Continue without using this MCP server (also Esc) | `disabledMcpjsonServers`: the name appended |
| "N new MCP servers found in this project", Enable selected (two or more pending; Esc rejects all) | the picked names to `enabledMcpjsonServers`, the rest to `disabledMcpjsonServers`; no "all future" |

Plus an in-memory approval for the running session. The check reads `enabledMcpjsonServers` and
`enableAllProjectMcpServers` from every setting source (user, project, local, flag; project and
local only under conditions on trust), `disabledMcpjsonServers` first: a rejection wins (code;
no run set both on one name). **A choice saved to local settings may not last:** in a workspace
not explicitly trusted, with `settings.local.json` gated, the TUI says "your MCP server choices
apply to this session only … to persist, add them to enabledMcpjsonServers in
~/.claude/settings.json" (code). Headless runs never record trust. The dialog's candidates
include servers from the repository's plugins (`pluginServerNames`), not only `.mcp.json`.
`claude mcp reset-project-choices` clears the choices. Not driven: the TUI dialog itself (a temp
`HOME` first needs onboarding and the trust dialog).

**3. Headless control requests.** Seen, each on a running session:

| Request | Result |
|---|---|
| `mcp_status` | `mcpServers[]`: `name`, `status`, `serverInfo`, `config` (`type`, `command`, `args`), `transport`, `scope`, `source`, `tools`. Only servers it loaded |
| held back by the flag: `mcp_reconnect {serverName}` | `error: "Server not found: harmless"` |
| held back by the flag: a local approval written mid-session, `mcp_status`, a new turn | still absent (the flag's rejection wins either way) |
| held back by local `disabledMcpjsonServers`: the file rewritten without it, then `mcp_status` 1.5 s later | still absent |
| … then `mcp_reconnect {serverName: harmless}` | success; `harmless` `connected`, `scope: project`: no restart |
| … then `mcp_toggle {serverName: other, enabled: true}` | success; `other` connected by the next `init` |
| `mcp_set_servers {servers: {other: {type: stdio, command, args}}}` | `added: ["other"]`, connected at once, `scope: dynamic`; `ping` in `mcp_status.tools` |

So a server held back by a rejection in a file comes back with `mcp_reconnect` once the rejection
is gone; one held back by the flag needs a restart (`--resume <id>`, without it in the flag) or
`mcp_set_servers`. The latter hands the CLI a command line Taloplex read from `.mcp.json`,
skipping the CLI's own reading of it (its docs' `${VAR}` expansion, `env`, `headers`), and
replaces the whole host-supplied set (`authoritative`, code): a restart is the faithful one.

**4. Codex: differs.** From `codex --help`, `codex mcp --help` and the app server's schema
(0.169.0, offline): a project's MCP servers live in its `.codex/config.toml` (`mcp_servers`), a
config layer (`ConfigLayerSource` `project`, one per `.codex/` folder between cwd and the
project/repo root) loaded only for a trusted project: `projects."<path>".trust_level` in
`~/.codex/config.toml`. One trust decision for the layer's servers and config, not per server
(hooks carry their own trust, `hooks.state.<key>.trusted_hash`); a layer not loaded carries
`disabledReason`. `mcpServerStatus/list` and
`config/mcpServer/reload` exist. No per-server approval to ask.

### What it means

The premise was wrong: headless mode does not leave the servers waiting, it runs them. The card
would ask about programs that are already running. A running `-p` session gives no structured,
side-effect-free list of pending servers (only `claude mcp list`'s text, which may start the
approved ones): the spike's stop condition, so nothing is built. Options, the
owner's call:

- **A. Hold back, then ask.** Taloplex works out the pending set itself: the names in every
  `.mcp.json` from the agent's cwd up, minus those the settings enable (user, project, local) or
  disable; `enableAllProjectMcpServers` empties it. It starts the CLI with
  `--settings '{"disabledMcpjsonServers":[…pending]}'` (seen: nothing starts, nothing written),
  draws the card with each name and its command line from `.mcp.json`, and on Use writes
  `settings.local.json` as the TUI does, then restarts on `--resume` (that a resumed session
  reads the new settings: seen only for a new start). Not now writes nothing and keeps the
  flag. Costs: the CLI's approval rules duplicated (name matching, trust conditions, managed
  settings); a rule missed either asks again (safe) or lets the CLI start a server unasked
  (today's state). A check after `init` (a `source: project` server Taloplex did not count as
  approved) catches the second and says so. Servers from the repository's plugins
  (`source: plugin`) are outside A unless it reads plugins too. A saved Use lasts only where the
  CLI believes local settings (above); else `~/.claude/settings.json`, which covers that name in
  every project.
- **B. Tell, then save.** Keep the CLI's behaviour; the chat shows "This project's MCP servers
  are running: <names, commands>" with Save (writes `enabledMcpjsonServers`; the TUI stops
  asking where it believes local settings) and Turn off (writes `disabledMcpjsonServers`; then
  the server's process must be stopped, not tested). Honest about today, but
  the first run is still unasked.
- **C. Upstream.** Ask Claude Code for pending servers in `system/init` (`status: "pending"`)
  and a flag that keeps headless from approving them. Then a `RunnerSpec` capability reads the
  CLI's own answer; nothing is duplicated.

Recommend A behind a feature flag, with C asked for, A's rule set dropped once C ships.

## Open questions

1. **Codex through the experimental app server, or Claude-only native first?** Recommend:
   both behind the same trait, Claude first in the UI; Codex's native view ships once the probe
   passes, with the terminal tab as its fallback.
2. **Should a task started natively be resumable in the terminal tab, and vice versa?**
   Recommend yes, one at a time: the drawer stops one process before starting the other.
3. **Session grants ("always allow") in the drawer at all?** Recommend not until the later stage
   above, and then one grant kind at a time (an exact Bash command first), each with its own
   prompt; meanwhile the terminal view or the user's settings grant more.
4. **May a socket client send a message to a task's agent?** Recommend no for now, as stage 1;
   revisit with the agent-to-agent work.
5. **Text selection.** Copy buttons first, or build drag-selection over `StyledText` before 2a
   ships? Recommend copy buttons first; selection as 2a's follow-up.
6. **Sub-agent text.** Claude's `--forward-subagent-text` would show sub-agents' prose too.
   Recommend off: the activity view shows their calls; their text stays in the files.
