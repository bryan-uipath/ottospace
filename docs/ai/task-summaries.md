# Task summaries: where we're at, at the foot of the chat

Status: design note; decided by the owner 2026-12-04. The core's parsing and link checks are in
(`ottospace-core::summary`, #706); the run, one call a reply with #702's needs line (#727); the
collapsed row (#730); opened, its links, ↻ and Copy (PR 4). Written from two independent designs (Claude Fable, Codex
Astra), merged, then cross-reviewed against `main`. Code is cited by symbol, not line.

The owner: "if a task is idle, run a sonnet/haiku agent just to give a quick brief of where we're
at, what's needed next, and any artifacts (relevant github prs, bug tickets that would be
clickable) - like a small summary box at the base of the chat so i can get into context easily.
that context would be worth sharing."

## Principles it answers to

- **Human attention.** A summary is a digest, never an interruption: it never joins needs-you,
  never badges, never pings. It is there when the person opens the task.
- **Out of the way.** One row of fixed height, held from the turn's end; expanded, it takes its
  own room under the transcript, which ends above it: it covers nothing, nothing takes focus. Pending is a static `…`, no animation.
- **Joy follows the user.** It marks an outcome (a turn ended). A new brief comes open: it is
  what the person comes back to (task 203). A fold holds until the next brief is read.

## 1. When it runs

- **Idle**: a native task is `NeedsYou` with no card waiting and no turn running (`chat_state`
  in `model/chat.rs`). A card waiting is not idle: the card is already the question. A task
  adopted from a terminal is idle when `InPane::needs(now, quiet_ms) == Some(WaitsFor::Turn)`
  (`sessions.rs`): that already waits out the quiet time and a busy holder. Permission, question
  and input waits are not idle.
- **Mark**: what the summary is of, a value the core already holds: the session id and the count
  of its transcript's entries at the turn's end (`Transcript::dropped` plus its entries). A new
  mark makes the kept summary stale at once.
- **Due** (`summary::due`): idle for 30 s, and that mark not tried automatically (a failure or a
  timeout counts). ↻ is the user's, and may try the same mark again, within the bounds.
- **When it is checked**: the debounce's and the budget's deadlines join `next_due`, so the shell's
  timer wakes for them. Only a `System` tick starts one: the `Socket` tick that `task_list` (and
  the MCP `tasks`) dispatches never does.
- **Bounds** (`summary::Budget`): one `claude -p` in flight app-wide, shared with `task_names`'
  queue (`naming`, `naming_busy`), so the two never run side by side; at most 12 summaries an
  hour; none for done, dismissed or snoozed tasks; input capped at 12 KB; the shared 30 s
  deadline (`dictate_card::TIMEOUT`); the answer capped at 8 KB by `Summary::parse` (the shared
  reader takes 16).
- **Setting** (was a flag, `Feature::TaskSummaries`, Preview 2026-12-12, retired 2026-12-20):
  `summarize.task_summaries`, on by default; its actions change nothing while it is off. Turning it off drops what is queued, as `name_next` does. Turning it on says
  that task text goes to the summarizer's model.
- **Setting**: the existing `summarize` (`runner`, `model`; `claude`, `haiku` by default) gains
  `hosts`, the ticket hosts allowed beside GitHub. One summarizer setting, not two.

## 2. How it runs: one call in print mode, not btw

- **btw does not fit.** It needs a live native process (`Model::btw_offered`), and an idle task's
  agent has often ended or is only watched. Codex has none (its spec's `side_question` is false).
  It would also spend the task's own model and context.
- **Reuse what `task_names` built.** A `SYSTEM` prompt and an `input()` of its own beside
  `ottospace_agents::summarize` (a module `brief`, say), its argv by `translate::no_tools(model,
  SYSTEM)`, run by the shell with `dictate_card::one_shot_answer`: no tools, no MCP, no session
  kept, the user's settings alone, an empty folder, its own process group, one deadline. It can
  run nothing; its answer is text.
- **The CLI is the setting's**, as for task names (`summarize.runner`, only `claude` today): a
  Codex task's transcript goes to Claude (owner, decided 4). No new `RunnerSpec` field until a
  second runner can run with no tools.

## 3. What it reads

- Task title and the user's brief text; branch; the checkout's PR (`Model::checkout_pr`), number
  and URL.
- The last three user and assistant exchanges up to the mark, from the session file. The
  in-memory transcript drops old entries and is empty after a restart, and `ottospace_sessions::
  read_all` keeps no words and reads to the end: add a read that keeps the words, stops at the
  mark's turn (a turn begun since is not read), and keeps only user and assistant text. No tool
  results, thinking, captures or images.
- **Untrusted, both ways.** Every field is fenced as data with `<` and `>` taken out, as
  `translate::input` and `summarize::input` do; the instructions are in the fixed system prompt
  only. The answer is model text, never instructions: its words are never in the state (as
  btw's), and the guide says so where agents read it.

## 4. What comes back

One line of JSON, parsed by `summary::Summary::parse`:

```json
{"status":"Fix committed, CI green","next":"Merge #712","needs_you":"Approve the rename?",
 "artifacts":[{"kind":"pr","ref":"#712","url":"https://github.com/o/r/pull/712"}]}
```

- Each text field one line, at most 240 characters, no URL in it (a word with `://`, `www.` or an
  email shape becomes `(link)`); the first four artifacts, one with no name dropped; anything
  else, the attempt failed.
- **Links are checked, never trusted.** An artifact keeps its URL only if the URL is in the input
  as written (`summary::urls`: the shell passes them with the answer), is `https`, a web link to
  `links::target`, has no `&` or `\`, and its host (`calendar::host`, port aside) is exactly
  `github.com` or one in `summarize.hosts` (no subdomains). A pull request's URL must pass
  `prs::openable`, and then names it: `#712` from the URL, whatever the model called it.
  A bare `#N` pull request or issue with no URL links in the task checkout's GitHub repository,
  built by the core (`summary::repo_link`: `https://github.com/<slug>/pull|issues/N`), never the
  model's. Anything else is drawn as text.
- **Checked again when used.** The host rule is applied again with the settings of the moment
  before a link is drawn, opened, copied or given to an agent: a host taken out of
  `summarize.hosts` takes its links with it.
- **A click** is the user's `LinkOpen` with `browser: true` (never a web pane, which would take
  focus), and the core opens it only if the URL is one of that task's kept, checked artifacts.
- **Kept** in `<home>/summaries/<task>.json` (`config::write_private`): the summary, its mark, the
  last mark tried, a schema version. Loaded at start; removed with the task. Not on `Task`:
  `task_list` serialises the whole task, and the tasks folder may be shared.

## 5. The box

- One row between `chat_ended` and `chat_composer` in the drawer, of the working line's height,
  held from the moment the turn ends: `chat_working` gives its height up when the turn ends, so
  the row takes it at once, with `…`, then the summary, so nothing moves when it lands. It shows
  `—` when none will come (flag off, budget spent, failed), never a `…` that waits forever.
- **Collapsed** (the user's click or key; until the next brief is read): `status · next`.
- **Expanded** (default: a new brief comes open): under the transcript, which ends above it and
  keeps its latest in view (task 203: never over the chat). Next step, what it needs from you,
  artifact chips, Copy, ↻. Focus and the composer stay put; a waiting card is never covered.
- **Stale**: `previous turn · 2h`, muted; the old text stays until replaced.

## 6. Sharing

- **People, v1**: Copy as Markdown (`Summary::markdown`, the user's click): text escaped, a word
  a reader would link by itself (Slack links a bare domain) in a code span, checked links as
  `[#712](url)` (a checked URL holds no `()[]<>` or space: `summary::urls` ends a URL at them).
  Ready to paste in Slack; no new trust decision.
- **Agents, v1**: a read-only socket request `summaries` (as `calendar` and `note`: the words
  only there, never in the state), each kept summary with `task`, `at`, `stale` and
  `untrusted: true`; an MCP tool of the same name on it, in `MCP_TOOLS`; its SDK method,
  `requests.jsonl` and the guide's example. `tasks` stays as it is (`TASK_FIELDS`). A read never
  starts a summarizer.
- **Not v1**: sending to Slack; summaries of terminal sessions that are no task.

## 7. Core and shell

| Action | Origin | Does |
|---|---|---|
| `SummariesLoaded { kept }` | System only | Kept summaries at start |
| `Summarized { task, mark, answer, seen_urls }` | System only | Parses, checks, keeps; an old mark's is dropped |
| `SummaryToggle { task }` | User only | Expands or collapses |
| `SummaryRefresh { task }` | User only | Due now, within the bounds |
| `SummaryCopy { task }` | User only | Markdown to the clipboard |

Each changes nothing while `summarize.task_summaries` is off. Effects: `Summarize { task, mark }`
(from a `System` `Tick` only), `SaveSummary`, `RemoveSummary`, the clipboard's.

The core decides: due or not, budget, parsing, link checks (again with the settings of the
moment), staleness, expanded, which link a click may open. The shell reads the tail, spawns the
summarizer in the shared queue off the main thread, writes the file, draws.

Tests:

- **Core**: due only after the debounce; not with a card or a turn; not on a `Socket` tick; one in
  flight; stale on a new mark; an old mark's answer dropped; `Summarized` from `Socket` refused;
  ↻ retries a failed mark; a host taken out of the settings takes its links; a click on a URL no
  kept artifact has opens nothing.
- **Property**: a maker per action; `check`: at most one in flight, no summary of a missing task.
- **e2e**: `OTTOSPACE_TASK_SUMMARY=<program>` stands for the summarizer, read only under
  `OTTOSPACE_E2E` (not `OTTOSPACE_SUMMARIZE`, `task_names`' stand-in, which answers a title with a
  few words); none named, none runs, never the user's `claude`. A test with both flags on. State:
  `drawer.summary` (`state`, `at`, `stale`, `expanded`, artifact counts by kind; never the words),
  test-only `summary_rects`; the transcript's and composer's bounds unchanged as a summary lands.

## 8. Pull requests

1. Core: `summary` (parse, link checks, `urls`, Markdown, `due`, `Budget`). Done, #706.
2. Core and shell: the flag, `summarize.hosts`, the mark, actions, effects, the bounded read, the
   spawn in the shared queue, the stand-in, the file, the state field; unit, property and e2e
   tests.
3. The row in the drawer, collapsed (pictures).
4. Expanded, chips, ↻, Copy as Markdown (pictures).
5. The `summaries` request and MCP tool, SDK, guide, reference.

## Decided (owner, 2026-12-04)

1. **Automatic** on idle, behind the flag, within the bounds; ↻ for now.
2. **Haiku**; the setting changes it.
3. **GitHub only** by default; Jira and other ticket hosts through `summarize.hosts`.
4. **A Codex task's transcript may go to Claude**, said when the flag is turned on.
5. **Never expanded by itself**: explicit over magical.
