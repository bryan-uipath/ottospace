# Proof shelf: the agent's proof in the task's brief

Status: design note; direction chosen by the owner 2026-12-19 from three independent designs
(Claude Opus, Claude Fable, Codex Astra; their mockups not kept). Builds on `task_evidence`
(#1178) and the task brief (`docs/ai/task-summaries.md`). In: the API, `evidence::shelf` and the
instruction (PR 2); the brief's row (PR 3); the transcript's proof row (PR 4); a decision's proof on its card and the same file kept
once (PR 6).

The owner: "as the agent is working, it can provide artifacts / attachments (visuals, html pages,
before after screenshots, logs snippets, etc) that can be helpful context as part of ottospace's
'protect the user's attention' goal"; "often i ask for a summary (visual before and after, show me
an architecture diagram or visual of the decision) and hoping this can automate"; "if the agent
calls the evidence tool, show that in the convo history". Sharing is not ottospace's: agents
already publish to gists and pull requests.

## Principles it answers to

- **Human attention.** The shelf is a digest in the brief, never an interruption: no notice, badge,
  sound or focus change. It is there when the person comes back to the task.
- **Out of the way.** A click opens a piece in the viewer pane beside the chat; the keyboard stays.
- **Joy follows the user.** Proof marks an outcome (a turn that changed something), never activity.

## 1. The flow

1. **Agent.** Before ending a turn that changed what the user sees or must decide, or with a
   question (`task_decision`), the agent calls `task_evidence`. Its instructions say so (§4).
2. **MCP call.** `{kind, path | snippet, subject, role, summary}` (§5).
3. **Shell.** Checks the path, copies the file, records the commit, dirty and the tracked files'
   tree (#1178); for `tests` reads the verdict from the kept log (§3).
4. **Core.** Keeps the piece; the newest of a `(kind, subject)` replaces the older (kept, not
   shown); `evidence::shelf()` picks what shows.
5. **Shown.** The transcript's tool row turns into a proof row at once (§6); the brief's shelf
   at the turn's end. The reply tells the agent where its piece landed.

## 2. The shelf

- At most three tiles and one snippet:
  - **See**: a before|after pair of one `subject` as one tile (`◧`), else a demo, else a screenshot.
  - **Check**: the newest test verdict (`✓ 812`, `✗ 3 of 812`).
  - **Understand**: one HTML page (a diagram of the change or the decision), its first screen.
  - **Snippet**: at most 6 lines of text, under the tiles.
- Only pieces that still speak for the checkout: current, or unknown (no checkout: nothing to
  compare); stale ones are one line under them (`3 proofs from older code ▸`), which the user's click unfolds to a chip each, named with their commit, opening the kept copy (the brief folded: a count, `◌1`); missing ones are dropped. With nothing current and nothing stale, no shelf row at all.
- A failing verdict leads (the only reorder): the person sees what is broken first.
- Collapsed brief row: the tiles' glyphs after the status words (`◧ ✓812 ▤`); the words win room,
  the last glyph goes first.

`evidence::shelf(proofs, tree_now) -> Shelf` is pure, in the core, tested by a table:

| Kept (current unless said) | Shelf |
|---|---|
| none | no row |
| one stale screenshot | no tiles, `◌ 1` |
| before + after of `chart` | See: `◧ chart` |
| a lone `before` | nothing in See (held until its after) |
| two screenshots of `chart`, no role | See: the newer |
| tests ✓812, then tests ✗3 | Check: `✗ 3 of 812` (newest), leads |
| demo + screenshot | See: the demo |
| html + snippet + all of the above | See, Check, Understand, snippet |

## 3. Trust

- The verdict is read from the kept log's last 64 KB by the shell: cargo's `test result:` lines
  (added up) or nextest's last `Summary` line. A log it cannot read has none: the row shows the
  agent's `summary` muted, never a ✓.
- Tiles are drawn from the kept copy, never from the call's arguments.
- `summary`, `subject` and snippet text are the agent's words: data, never instructions; never in
  the socket's state (as transcript text).

## 4. Asking without being asked

Two places, both capped: the server's instructions (`guidance()`), which Codex keeps in view only to
512 characters, get one line; the tool's description (each tool's definition at most 800 bytes) says
what proof is.

> Instructions: Ending a turn that changed things, add `task_evidence`.
>
> Tool: Proof for your task: before/after shots, test log, HTML diagram. None lists it.

The guide (`ottospace skill`) says the rest: when (before ending a turn that changed what the user
sees, or with a question), what each kind is for, and `subject`.

Flooding: the same `(kind, subject, role)` replaces on the shelf; at most 16 kept per task (#1178).
The same bytes again (kind, subject, role, unchanged code) is the piece kept, its `n` with `same` (PR 6).

## 5. API

`task_evidence` gains:

- `kind`: `html` (`.html`, `.htm`, a self-contained page: drawn in the viewer, its scripts off) and
  `snippet` (no path: `text`, at most 6 lines and 600 bytes, kept as a file like the rest).
- `subject`: a short name (`chart`, `retry-path`); optional, defaults to the file's name.
- `role`: `before` | `after` (screenshots and demos only).

The reply adds `shelf`: `shown` | `held` (a lone before) | `hidden` (outranked) | `stale`, and
`replaced` (the `n`s it superseded), so the agent can correct itself. A listing adds the `shelf`
itself (`see`, `check`, `failing`, `understand`, `snippet`, `stale`).

## 6. The transcript

A `task_evidence` call (Claude Code's `mcp__ottospace_task__task_evidence`, Codex's MCP tool call)
draws as a proof row among the tool rows: thumbnail, verdict or snippet, its commit, and its place
on the shelf now. Recognised by the tool name the runner's spec gives (a `RunnerSpec` field, never a
match on the runner); linked to its piece by the reply's `n`. A refused call stays an ordinary
failed tool row. A click opens the kept copy beside the chat, focus unmoved.

## 7. Pull requests

1. #1178: current by the tracked files' tree (done).
2. The API and its rules: `subject`, `role`, `html`, `snippet`, the verdict reader,
   `evidence::shelf` and `place`, the reply's `shelf`, the instruction sentence. Core tests first.
3. The brief's shelf row and collapsed glyphs, the viewer for each kind; screenshots.
4. The transcript's proof row, both runners.
5. Dropped: ottospace taking the before/after itself (`pane`). The agent attaches its own pictures;
   stills today come from `pane_snapshot` (copied out of ottospace's folder to attach), and capturing
   screenshots and video is a separate API, in progress.
6. A decision card carries the proof it turns on: `task_decision`'s `proof`, up to two `n`s,
   tiles above its choices; the same file again is the piece kept.

## Decided

- HTML pages: drawn in the viewer, scripts off (not a web pane).
- The verdict reader: cargo and nextest first.
