# Agents as personas

The request: an Agents section in the rail, before Routines. Each agent is a runner, a model and
instructions. You can tag one with `@` and pick it in the new-task box's agent picker. The built-in
personas are the worker (the default agent) and the briefer (today's hard-coded haiku). You can
also make your own (`@bob`, a deep-diver for pull request reviews). The section shows what each
agent works on, and each agent has an icon. Later: a "call" with several agents, and `@bob @alice`
talking in parallel while the main conversation distills them.

The plan was chosen from three independent briefs and one cross-talk round: Claude Opus, Claude
Fable and Codex gpt-6.3-astra. All three converged on it.

## Decisions

Built: steps 1, 2, 4, 5, 6 and 3a. An alias model; `briefer.md` picking the unattended jobs'
model (`Model::briefer`) and `dispatcher.md` the user's (`Model::dispatcher`), each asked as its job starts.

Renamed: the secretary is the briefer, the assistant the dispatcher (the old names read as a person's
role). The shell renames a `secretary.md` to `briefer.md` where there is none, and new agents may not
take the old name; the setting is `dispatcher.permission_mode`, `assistant` still read.

| Question | Decision | Why |
|---|---|---|
| File | `~/.ottospace/agents/<name>.md`: YAML frontmatter (`runner`, `model`, later `icon`, `description`), body = instructions. Not a `.yml` | Already read (`ottospace-routines/src/agents.rs`), the same format as routines and ottobot skills. A long prompt reads and diffs better as markdown than as a YAML block scalar |
| Built-ins | `worker` and `briefer` are built into the core, never seeded on disk. A file with the same name replaces the built-in as a whole. Customize writes the whole file the first time; deleting it restores the default | A seeded copy drifts on upgrade and would be a write the user never made. With one file, what you see is what runs |
| Briefer | The core resolves it, and the four effects carry it (`NameTask`, `SummarizeNeeds`, `SummarizeTask`, `Translate`). The shell stops reading `summarize.model` and `dictation.translate_model` | Decisions go in the core. One file edit reaches every caller |
| Precedence | `briefer.md`, then the legacy setting for that job, then haiku | Settings that are already set keep working |
| Briefer's body | Not added to the job prompts in v1. It applies only when a task is tagged `@briefer` | The job prompts hold the untrusted-input fences and strict output formats (JSON) |
| Codex as briefer | Refused, with its reason, until `RunnerSpec` declares a verified tool-free one-shot run. Never a silent fallback | Today only Claude summarizes because `--tools ""` runs nothing. A read-only Codex sandbox can still read files |
| Briefer and dispatcher | Two built-ins, split by whether the user is there. The briefer runs unattended jobs (names, needs lines, briefs) with no tools: nobody is there to approve a call, and they need none. The dispatcher runs what the user asked of ottospace itself (a remote device's say, dictation's commands), under a task's rules (3b): the user's Claude permission settings, their allowlist running, what they would ask about refused (no card can show mid-call). No `dispatcher.md`: the briefer, as it would run that job | The risk is untrusted text + private data + a way out together. Unattended, only no tools removes it; with the user there, a permission card does, as for any task |
| What a persona may do | Fixed by its role in the core, never a field of its file (no `tools:`) | An agent writes these files (step 6's ✎): a poisoned draft must not turn tools on |
| Identity | `Task.persona`, set when the task is filed. A model pick changes `Task.agent` only | Picking a model rewrites `Task.agent` (`chat.rs`, `set_agent`), so `@bob` would drop off Bob's row |
| Many agents | `@bob @alice` keeps "last `@` wins" for now. Later: a parent conversation with one child per persona and a distiller turn | Identity is the persona's name, not a runner/model pair, so a call can be a view over personas |

## Stack

1. `fix(agents): a saved agent keeps a Claude alias as its model`. Before this, `runner: claude` with
   `model: haiku` ran Claude's default model, so a `briefer.md` could not choose haiku or sonnet.
2. `feat(agents): the briefer persona picks the summarizer's and translator's model`. Adds
   `agents::OneShot`, `Model::briefer`, and a `by` field on the four effects.
3. Step 3, revised (the briefer split in two, see Decisions):
   - 3a. `feat(agents): a dispatcher persona runs a device's say and dictation`. Adds
     `agents::DISPATCHER`, `Model::dispatcher` (its file, else the briefer), its row in the section
     (`Kind::Dispatcher`). Still with no tools, Claude alone.
   - 3b. `feat(agents): the dispatcher runs under a task's rules`. Its `claude -p` drops `--tools ""`
     (`translate::as_a_task`): the user's settings' allow and deny and default mode, as a task's agent;
     what they would ask about is refused, since a one-shot call has no card. Its mode is
     `dispatcher.permission_mode` in settings (`default` unless set; `acceptEdits`; `inherit` the
     user's `defaultMode`), never in its file. Its prompts say who wrote what: the user's words
     (transcribed speech, read for intent) apart from what agents and others wrote (quoted, never a
     reason for a tool). The briefer keeps `no_tools`. Review (#1008): the say router has tools
     only for a device with `control` and `start` and never for a preview; each call starts in a new
     private folder, removed after; a yes to dictation's card from before (`translate`, "no tools")
     asks once more (`translate_tools`).
   - 3b′. Each dispatcher job that runs a tool is recorded as a task done at once (`stream-json`), its
     calls readable under the dispatcher's row. Done: the call keeps its Claude session
     (`--session-id`, `translate::kept`) and runs in `<home>/dispatcher/<session>` (0700), kept for a
     job that ran a tool (`Action::DispatcherJob`: a done task, its title the words, that session
     its conversation, continued as any task's), else removed. Its group in Tasks is Dispatcher
     (folded, after Done); the dispatcher's row lists its latest 10. A call with no tools, or a test
     run with no home, keeps nothing.
   - 3c. More decisions the dispatcher may return: answer from what it was given, ask which task,
     snooze, file under a project. Done: `reply` already answers; `ask` (a question and 2 to 5 open
     tasks: a pick says the words again, that task looked at), `snooze` (at once for the task looked
     at, else proposed), `new_task`'s `project` (one a task already names).
   - 3d. Codex as either, only through a PreToolUse hook that denies all but an allowlist
     (`onFailure="block"`, the hook trusted per run, a gate that denies by default), web search off in
     config, and a canary probe before each job: a refused probe keeps Claude and says why. Verified on
     codex-cli 0.177.4; version-fragile (an untrusted hook is skipped silently).
4. `feat(agents): an Agents section in the rail`, behind the `agents` flag (retired 2026-12-20: stable). Adds
   `Model::personas`: each persona and its undone tasks (by `@agent` until step 5's `Task.persona`).
   The briefer's jobs in flight are not shown yet.
5. `feat(agents): a task keeps its persona`. Adds `Task.persona`: the saved agent a task was filed
   for, kept when a model pick rewrites its `@agent`, so it stays on that agent's row and keeps its
   instructions. Personas come first in the agent picker (#977). Then `feat(agents): a saved agent
   may be the default`: `default_agent` may name one; the worker's row says which.
6. `feat(agents): customize an agent, or make one, drafted by an agent`: `Action::AgentDraft`
   (the header's + or a row's ✎, as `RoutineNew`) opens the box; the task it files, in the agents
   folder, carries `Task.agent_draft` and its agent is told how to write that file. The agent writes
   it, not the core: no `Effect::WriteAgent`. Reset is deleting a built-in's file (a later step may
   add ↺).
   6b. `feat(agents): a row's ✎ opens its file`: `Action::AgentOpen` opens the file as its source in
   a viewer; comments on it and ⌘↵ open its draft's box, the comments its line (one more ↵ files
   it, the box showing what goes). A built-in with no file gets one first (`Effect::AgentSeed`, never
   over one there): the only file the core writes, of what it runs now. The worker with no saved
   default has no file: ✎ is its draft's box, as before.
7. `feat(agents): an icon per agent that shows its work`.
8. `chore(settings): retire summarize.model and dictation.translate_model`.

## Usability (task 467)

The request: the section styled as the others; a colour per agent, the user's choice; an agent
picked in the conversation's model menu and tagged with `@` there; and several agents on one
question: each answers alone, they talk a round or two on a shared board, and the selected agent
mediates them to one refined answer. Each agent's conversation is visible in the task.

9. `feat(agents): rows as the other sections', a colour per agent`. Built-in, then Yours, in one
   well; each agent a row (chevron, colour, name, task count, what it runs); ✎ and ⋯ on hover. ⋯
   picks one of the tasks' eight colours, written to `agent_colors` (settings, not the agent's file:
   the core writes no agent file but a seed). With none picked, each takes the first no other has.
10. `feat(agents): hand a task to another agent or runner from the model menu`. The menu lists the
    worker and the saved agents first, in their colours, then its runner's models (switched in
    place) and the other runner's, each named with its runner (`Model::talk_agents`); never the dispatcher or
    briefer (ottospace's own short jobs), no heading. A pick of a handover (`HandoffContinue
    { agent }`) waits for the user's next message (`Model::handing`): that message is held, the
    task's agent asked to save a handoff (`task_handoff`); once saved and its turn over, it ends,
    the one picked starts told the checkpoint, then gets the message. Its own agent's row takes the
    pick back. A long native menu scrolls. The new-task picker's default row says `worker`.
10b. `feat(agents): a bar over an agent's file picks its runner, model and effort`. Over a viewer of
    `<agents folder>/<name>.md`, three chips (`Model::agent_front`), each a row menu
    (`MenuOf::Front`): runner, its models, the levels its model takes, `default` removing the key.
    A pick writes its key (`front::apply`; a model's, its runner too), the rest byte for byte;
    another runner drops a model it lacks, a model a level it does not take. Only plain
    frontmatter (`front::plain`: `key: value` lines, no list or comment on those keys, `\n` ends). Editable (`editor`): one undo step in the
    buffer, unsaved; else `Effect::AgentFront` writes the file. The user's alone.
11. `feat(agents): @ in the conversation's composer hands the task over` (built). `@` in a running
    task's composer opens a dropdown of the model menu's agents (worker, saved agents, the other
    runner's models; never the dispatcher or the briefer), each in its colour; ↑ ↓ move, ↵ ⇥ or a
    click take one, Esc closes it (`model/mention.rs`, `Action::TalkMention`). On the user's ↵:
    - One tag, not the task's own agent: step 10's handover, as the menu's pick. The message is
      held, the agent saves a handoff, the tagged one starts from it and gets the message; a tag
      that leads the message is dropped (`@bob fix it` → `fix it`), one mid-sentence kept.
      Refused, the draft kept, while another agent's handover holds a message already, or while
      its agent stops; a message the queue refuses leaves the draft and any pick as they were.
    - Its own agent's tag: a message as any; a pick of another waiting is taken back.
    - Two tags or more: no handover yet. Sent as typed; the composer's hint says, until the next
      key, that a call of several agents comes later (step 12).
    A client's ↵ hands nothing over: `HandoffContinue` is the user's.
12. Several agents: a call. Decided (task 467): only a message that tags two or more agents is
    special; one tag is step 11's handover. Proposed, to settle before code:
    - Two or more tags on a message (`@bob @ana`) start a call. The mediator is the agent selected
      in the picker: the new-task box's agent for a new task, the task's own agent (step 10's pick)
      in a running conversation. Each tagged agent is a worker: they iterate and cross-talk until
      the mediator comes up with the result.
    - Round 0, apart: each member gets the question and the task's brief, in its own session, and
      answers without seeing the others (no anchoring).
    - Cross-talk, at most 2 rounds: a board (a task-scoped channel) through the task's MCP server:
      `board_post` (`to`: an agent or all; `text`) and `board_read` (`since`). Each member reads the
      others' answers, critiques, revises, and posts. The mediator ends a round early when they agree.
    - The mediator's synthesis is the reply the user sees: one answer, where they disagreed, its
      recommendation.
    - The task view: the mediator's conversation as now, a lane per member (its own conversation,
      in its colour) and the board, each readable; the members are read-only from there.
    - The board drawn as itself, never as a tool call: a `board_post` is a message in its author's
      colour (name, to whom, the text), as a chat's; a `board_read` a quiet line ("read 3 from Ana,
      Bob"). The same in each lane, the mediator's conversation and the board's own view.
    - Core: `Task.call` (mediator, members, round, the board's posts); `Action::CallPost`,
      `Action::CallRound`; `Effect`s start or message each member. A post is agent-written:
      quoted and labelled untrusted to every other agent, never a reason for a tool.
    - Members write and run code: each in a worktree of its own, branched from the task's, so it
      may prototype and test without touching another's. The mediator's is the task's checkout; its
      synthesis takes what it chooses from theirs (a member's branch, named on the board). The
      member worktrees go when the call ends, as the task's do; their branches stay until then.
    - At most 4 members a call (decided). Open: a cap on turns per round, for cost; whether the
      board outlives the call (proposal: kept in the task, read with `board_read`).
    - A post shares `session_send`'s message record, fence and look (`docs/ai/session-send.md`
      §5, #1339); its gate (a member of the active call, in a cross-talk round) and its delivery (stored,
      pulled with `board_read`, turns started by `CallRound` alone) are the board's own.
13. Later: a call view, as a video call's: every agent of a task in one place, a tile each in its
    colour (what it does now, its last words), and one line that talks to them all at once, or to
    one by its tile. Built on step 12's call and board.
14. `feat(agents): each agent keeps its own memory`. Answers "each agent builds its own memory
    store" (the user: general and per repository; saved by the agent itself). A markdown file per
    agent beside its instructions, `~/.ottospace/agents/<name>.memory.md` (`worker.memory.md` for
    the worker; the dispatcher and briefer keep none), `## General` and a `## <repo path>` section per
    repository. The agent saves, replaces (a `key`) or forgets a note through the MCP tool
    `agent_memory` (`Action::AgentMemory`, its task's pass), never by writing the file; the shell
    applies it to the file as it reads then, so the user's edits stay, and replies once it is on disk.
    Every note has a key (to replace or forget it); a replaced one moves to the newest. A new session (not a resumed
    one; not a routine's run, a remote worker's job or a dispatcher's) is given the general notes and its repository's, newest first within 8 KB each, fenced in
    `<memory>` in its first message, labelled data, never in its instructions (a security review: a
    note planted by text the agent read must not become a later session's system prompt). The tool
    is auto-approved (the user's choice: saved by itself); each save is a tool row of the conversation
    and the file is the user's to read and edit. Never in the state. Then: each call is a quiet row of
    its own, never in a group of calls, `Remembered · General` or `Remembered · <repo>` (`Forgot · …`
    for a key alone; `Not remembered` when refused), the repository its section's (a worktree's owner),
    the note's words when opened, also read again from a session's file (`memory::row`); Memory on an agent's row (hover,
    not the dispatcher's or briefer's) opens its memory's file as source, written with its heading
    first if none (`AgentOpen` with `memory`).
