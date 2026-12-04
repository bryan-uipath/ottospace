# Task summaries: where we're at, at the foot of the chat

Status: design note, no code; decided by the owner 2026-12-04. Written 2026-12-03 against `main` 730fb7db, from two independent
designs (Claude Fable, Codex Astra), merged and checked against the code.

The owner: "if a task is idle, run a sonnet/haiku agent just to give a quick brief of where we're
at, what's needed next, and any artifacts (relevant github prs, bug tickets that would be
clickable) - like a small summary box at the base of the chat so i can get into context easily.
that context would be worth sharing."

## Principles it answers to

- **Human attention.** A summary is a digest, never an interruption: it never joins needs-you,
  never badges, never pings. It is there when the person opens the task.
- **Out of the way.** One fixed-height line; expanding floats over the transcript; nothing moves,
  nothing takes focus. Pending is a static `…`, no animation.
- **Joy follows the user.** It marks an outcome (a turn ended), and the person opens it.

## 1. When it runs

- **Idle**: the task is `NeedsYou` with no card waiting and no turn running. The core already
  says so: `chat_state` (`ottospace-core/src/model/chat.rs:1232`) is `Running` while a turn or a
  background subtask runs and there is no card, else `NeedsYou`. A card waiting is not idle: the
  card is already the question. A task adopted from a terminal: `WaitsFor::Turn`
  (`sessions.rs:117`) or the quiet rule (`QUIET_MS`, `sessions.rs:35`); permission, question and
  input waits are not idle.
- **Debounce**: idle for 30 s, checked on `Action::Tick`.
- **Mark**: a summary is of a mark, the session file's length at its last finished exchange. A new
  mark makes the old summary stale at once; a new one is due only then. Never twice for one mark,
  a failure or timeout included.
- **Bounds**: one run in flight app-wide; at most 12 an hour; none for done, dismissed or snoozed
  tasks; input capped at 12 KB; 30 s deadline; answer capped at 8 KB.
- **Flag**: `Feature::TaskSummaries`, Experimental, off by default. Setting
  `summaries: {"model": "haiku", "hosts": []}`, as `translate_model` (`settings.rs:726`). Turning
  it on says that task text goes to the summarizer's model.

## 2. How it runs: one call in print mode, not btw

- **btw does not fit.** It needs a live native process (`btw_offered`, `model/btw.rs:94`), and an
  idle task's agent has often ended or is only watched. Codex has none (`runner.rs:280`). It would
  also spend the task's own model and context.
- **Dictation's translator is the shape** (`ottospace-agents/src/translate.rs:20`): `claude -p`
  with `--tools ""`, `--strict-mcp-config`, `--no-session-persistence`, `--setting-sources user`,
  from an empty folder, its own process group, one deadline (`ottospace/src/dictate_card.rs`).
  It can run nothing; its answer is text. Factor its spawn out for both callers.
- **A runner is its spec.** Add `RunnerSpec::one_shot: Option<OneShot>` (an argv template), not a
  hard-coded `"claude"` as the translator has. Use the task's runner if it has one, else the
  first that does; none: no summaries, said in the setting's help.

## 3. What it reads

- Task title and the user's brief text; branch; the checkout's PR from `checkout_pr`
  (`model.rs:12345`), number and URL.
- The last three user and assistant exchanges up to the mark, from the session file through
  `ottospace-sessions` (`read_all`, `lib.rs:307`): the in-memory transcript drops old entries and
  is empty after a restart. No tool results, thinking, captures or images.
- **Untrusted, both ways.** Every field is fenced as data with `<` and `>` taken out, as the
  translator's input (`translate.rs:45`); the instructions are in the fixed system prompt only.
  The answer is model text, never instructions: its words are never in the state (as btw's,
  `ottospace/src/btw.rs:1`), and the guide says so where agents read it.

## 4. What comes back

One line of JSON, parsed in the core as `Proposal::parse` (`dictation.rs:185`):

```json
{"status":"Fix committed, CI green","next":"Merge #712","needs_you":"Approve the rename?",
 "artifacts":[{"kind":"pr","ref":"#712","url":"https://github.com/o/r/pull/712"}]}
```

- Each text field one line, at most 240 characters, no URL in it (`(link)`); the first four artifacts, one with no name dropped; anything else, the
  attempt failed.
- **Links are checked, never trusted.** An artifact is a link only if its URL is `https`, passes
  `links::target` (`links.rs:21`), is on `github.com` or a host in `summaries.hosts`, and appears
  verbatim in the input (the shell passes the input's URLs with the answer). That last rule stops
  a made-up link, and a link that would carry the transcript out in its query. A `pr` must pass
  `prs::openable` (`prs.rs:261`). Anything else is drawn as plain text. A click is the user's
  `LinkOpen` (`model.rs:1117`) → `Effect::OpenWeb`. No image or remote content is ever loaded.
- **Kept** in `<home>/summaries/<task>.json` (`config::write_private`, `config.rs:354`): the
  summary, its mark, the last mark tried, a schema version. Loaded at start; removed with the
  task. Not on `Task`: `task_list` serialises the whole task, and the tasks folder may be shared.

## 5. The box

- Between `chat_ended` and `chat_composer` in the drawer (`conversation.rs:1116`).
- **Collapsed** (default): one line, `status · next`, in the height `chat_working` leaves when the
  turn ends, so the list does not reflow.
- **Expanded** (the user's click or key only): floats up over the transcript, as dictation's
  strip does. Next step, what it needs from you, artifact chips, Copy, ↻. Scroll, focus and the
  composer stay put; a waiting card is never covered.
- **Stale**: `previous turn · 2h`, muted; the old text stays until replaced.

## 6. Sharing

- **People, v1**: Copy as Markdown (the user's click): escaped text, checked links as
  `[#712](url)`. Ready to paste in Slack; no new trust decision.
- **Agents, v1**: the MCP `tasks` tool takes `summaries: true` and adds each task's kept summary,
  its `at`, `stale`, and `untrusted: true`. One call gives what "summarize my open tasks" needs.
  A read never starts a summarizer: only a `System` tick does.
- **Not v1**: sending to Slack; summaries for terminal sessions that are not tasks.

## 7. Core and shell

| Action | Origin | Does |
|---|---|---|
| `SummariesLoaded { kept }` | System | Kept summaries at start |
| `Summarized { task, mark, answer, seen_urls }` | System only | Parses, checks, keeps; an old mark's is dropped |
| `SummaryToggle { task }` | User only | Expands or collapses |
| `SummaryRefresh { task }` | User only | Due now (still within the hour's budget) |
| `SummaryCopy { task }` | User only | Markdown to the clipboard |

Effects: `Summarize { task, mark }` (from `Tick`), `SaveSummary`, `RemoveSummary`, the clipboard's.

The core decides: due or not, budget, parsing, link checks, staleness, expanded. The shell reads
the tail, spawns the summarizer off the main thread, writes the file, draws.

Tests:

- **Core**: due only after the debounce; not with a card or a turn; one in flight; stale on a new
  mark; an old mark's answer dropped; `Summarized` from `Socket` refused; links refused (`http`,
  not in the input, a bad PR path, an unlisted host).
- **Property**: a maker per action; `check`: at most one in flight, no summary of a missing task.
- **e2e**: `OTTOSPACE_SUMMARIZE=<program>` stands for the summarizer, read only under
  `OTTOSPACE_E2E`; none named, none runs, never the user's `claude`. State: `drawer.summary`
  (`state`, `at`, `stale`, `expanded`, artifact counts by kind; never the words), test-only
  `summary_rects`.

## 8. Pull requests

1. Core: `Summary`, parse and link checks, actions, effects, flag; unit and property tests.
2. Shell: `one_shot`, the spawn, the stand-in, the file, the state field; e2e.
3. The collapsed line (pictures).
4. Expanded, chips, ↻, Copy as Markdown (pictures).
5. MCP `tasks` `summaries: true`, guide, reference.

## Decided (owner, 2026-12-04)

1. **Automatic** on idle, behind the flag, within the bounds; ↻ for now.
2. **Haiku**; the setting changes it.
3. **GitHub only** by default; Jira and other ticket hosts through `summaries.hosts`.
4. **A Codex task's transcript may go to Claude**, said when the flag is turned on.
5. **Never expanded by itself**: explicit over magical.
