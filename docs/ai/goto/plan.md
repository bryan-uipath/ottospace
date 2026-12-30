# ⌘P: back to a task

Status: decided 2026-12-24; slices 1 and 2 built. Conversation search and page history: later, by the owner. Brainstormed apart by Opus 5.6, Fable 5.2 and GPT 6.3
astra from one brief, then checked against the code. Mock: `mock.html` beside this (made-up data).

## Why it was not useful

- Done tasks were never listed (`model/goto.rs`, `goto_places`; still so before slice 2): 575 of the owner's 633.
- Only a task's title and heading were matched: not its short name (what Tasks draws), id, prompt,
  repository or worktree.
- It opened on files, so a task was ⌫ away, mixed with workspaces and checkouts.
- Recency (`last_spaces`) starts again at each launch (`layout_file.rs:866`).

## Decisions proposed

| Question | Proposal | Who |
|---|---|---|
| Opens on | Tasks, always; most recently visited first, the one on show left out: ⌘P ↵ goes to the last one | all; ⌘P ↵ astra's |
| Needs you first? | No: ⌘J is that. A row's mark says it | Fable wanted it |
| Files | ⌘P again, or `/` first: the checkout on show's. Tab: the highlighted task's | Opus's; Fable's ⌘⇧O is taken (File explorer below) |
| Workspaces, checkouts | Workspaces among the tasks, by last use; checkouts once typed, behind both | all |
| Commands | `>`, as now | all |
| Done tasks | Listed. ↵ only looks (read-only, as History); ⌘↵ takes it up again | Opus's |
| Query | Words, each matching any field: `ottospace login done`. `#project` strict. No other syntax, no chips | Opus's |
| Why it matched | Its letters lit; matched where the row does not show: one more line, `prompt …`, `open …` | all |
| Conversations | A local index; their own section under the tasks, never moving a row above or the selection | all |
| Not built | Embeddings, an LLM's answer in this box | all |

**The trap:** opening a done task as a live one runs `revive` (`model/finish.rs:368`): it is
needs-you again, its worktree is put back and its session goes on. Looking through old tasks must do none of that.

## Search

Tiers, then how well it matches, then recency. Undone before done only within a tier.

1. Id, whole (`639`).
2. Name, title.
3. Worktree, branch, repository, project, state.
4. What its panes show now: a web page's address, a file, an app's window.
5. Prompt (`line`, `body`).
6. A word's letters apart, in the name (`fxl`).

Letters apart come last, and never in a prompt: scattered through a long one they match nearly
anything.

Pull requests (2026-12-30): its own by number, right after its id; one its agent only named (`gh pr view 7645`),
after its place. Claude Code's own `pr-link` records are not used: it writes one for any link it sees,
a search's output too. Both kinds are read from the commands (`pr_links.rs`).

## Later: conversations

Measured on 150 of the newest 1,500 Claude session files: 514 MB, of which 2.95 MB (0.6 %) is words said. So
about 60 MB for the 10.4 GB on disk, if Codex's are alike (not measured).

- SQLite FTS5 in the shell, `<home>/search.db`, 0600. `rusqlite` is a dependency already and links
  the system's SQLite, which has FTS5 (its CLI says so; the linked library to be tested).
- `What::Words` only. Each file read on from its last offset; replaced or shorter: read again;
  gone: its rows removed. Newest first, on a thread of its own.
- Asked after a pause in typing; a late answer to an old query is dropped. The list says how far
  back the index goes until it is whole.
- Its words never in the state, nor given to agents. A setting turns it off and deletes it.

## Later: pages

None is kept today: a pane has its current address alone (`model/web.rs`). Keep per task the last 50: title, host,
path, when. Never a query or fragment (they carry tokens). It knows only pages opened after it ships.

## Look

- 720 wide (was 560), field 48 high at 16 pt, rows 34 (52 with a reason), inset 6, radius 6.
- A row: state mark, name (14), repository · worktree (12, muted), id, age: each in its own column.
- Gone: the magenta label, instructions as the placeholder, absolute paths, the same icon on each
  row, "Later" as a word.
- A foot with the keys of the highlighted row (`↵ look` or `↵ open`).
- State colours on the mark alone; matches bold.

## Slices

1. Tasks first; name, id, prompt, repository, worktree, state, panes; the reason line; ⌘P ⌘P for files; the look.
2. Done tasks: ↵ looks (read-only), ⌘↵ takes up again.
3. Visits kept over a restart.

Later: pages kept per task; the conversation index, behind a flag; conversations in ⌘P.

Before 2: some 20 remembered queries against the real store; the right task in the first three, or
the ranking is fixed first. (Done 2026-12-24: 28 queries over 655 tasks, each task in the first three, 24 first.)

## Risks

- ⌘P is "file" in every editor: files cost one more key.
- The index is a second copy of private words: deleting and turning off come with it, not later.

## Settled

- "By its filter" was a slip, likely "folder": both are found.
- ↵ on a done task only looks. Files one key further on: fine.
