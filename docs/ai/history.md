# History: past conversations, read-only

Status: decided 2026-12-17; slice 1 (the list) built. The owner: "review past conversations and be
able to see token usage, skill usage, context ... what model was used, messages sent back and forth,
tool calls". Like [claude-conversation-visualizer](https://github.com/UiPath/claude-conversation-visualizer)
(cc-inspect), without its system-prompt reconstruction. Proposed by Fable 5.2, Opus 5.5 and Codex
gpt-6.3-astra, then cross-checked against the code.

## Decisions

| Question | Decision |
|---|---|
| Where | A foot tool of the left rail, `Section::History`, behind the `history` flag. Not a place of work: it never interrupts, badges or joins ⌘J |
| Not Elsewhere | Elsewhere (Tasks) is what's next: unadopted, recent, at most 200, a resume. History is everything of the listed repositories, task-owned too, inspect only. They coexist |
| Not cc-inspect | No web app: the lite build has no Chromium, and words would leave the process behind a listener |
| Which sessions | Of the listed repositories and their worktrees, Claude Code and Codex alike, newest first, at most 500. Hidden ones stay hidden. All of `~/.claude/projects`: later, opt-in |
| Reading | A thread of its own, only while the section is open (on opening, then every 10 s), the poller's listing (`sessions::list`): each file's head, cached. No transcript is read to list |
| Opening | A new `HistoryOpen`, never `SessionOpen` (that focuses a terminal, skips unlisted sessions, may make a space): read-only in the drawer, no composer, no resume, nothing moves |
| Transcript | The watched renderer, fed by the stepped `Follow` with images off (`past_of` writes images and reads the whole file at once). Thinking stays out |
| Usage | Drawn natively above it: totals by model (input, cache write, cache read, output; sub-agents apart), per-turn bars, context with compactions, `Skill` calls (not `ToolSearch`). Tokens only, no cost |
| State | Numbers, runners and times may be in the state; titles, models' names, paths and words never |

## Slices

1. The section and its list (this): flag, rail cell, rows (title, repository, runner, age), list mode.
2. `HistoryOpen`: the read-only transcript in the drawer.
3. `Usage.cache_write`, a per-turn fold in `ottospace-sessions`, the Usage strip.
4. Attachments (skills and deferred tools loaded), sub-agents on demand, all folders (opt-in).

## Slice 1

- `ottospace-core::history`: `History { on, listed }`, the poller's `Found` cleaned by
  `sessions::kept`, then newest first. `Action::SetHistory` (the shell's), `ListRow::Past`.
- Shell `history.rs`: the reader thread; rows drawn; `history_bar` in the state: `on`, and each
  row's `runner`, `last_activity`, `titled` and rect.
- A row opens nothing yet: slice 2.
