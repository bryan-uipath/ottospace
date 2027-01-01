# The extension surface, as of 2027-01-01

> Since this was written, #2001, #2028 and #2045 (the docs of one permission model) landed: read them below as on `main`.

Read from `main` at `b00ff704a` and the eleven open pull requests that touch it. For [plan.md](plan.md), and to settle names before more is built on them.

**In short:** an extension can *show* a lot and *see* almost nothing of Taloplex. Seven ways to put something on screen are built or open; no call reads a task, an agent, a repository or a machine.
An agent, by MCP, sees more of your tasks than your own `config.ts` does.

## What is built

| | `config.ts` (`config_ts`, experimental) | An app's page (`apps`, preview) |
|---|---|---|
| Adds to the screen | `command`, `section`, `status`, `tags` (`#`), `cityLayer` (pins) | its own pane |
| Reads Taloplex | `workspace.current`, `runners.list`, `skills.list` | – |
| Reads the Mac | `windows.list` | – |
| Does | `shell.cmd`, `open.file` (in a command) | `fetch`, by host, with your `gh` if allowed |
| Keeps | `store` | `store` |
| Else | | `ready`, `theme`, `on("theme")`, `log` |
| Runs | bun, once for each press or read, 5 to 120 s, then gone | while its pane is open |
| Held by | one yes to the whole file, which then runs as you | a box; a yes for each host |

## What can reach each primitive

| | `config.ts` | App | Agents (MCP) | A phone |
|---|---|---|---|---|
| Tasks: list | **no** | **no** | yes | yes |
| Tasks: new | **no** | **no** | files one | files and starts |
| A task's conversation | **no** | **no** | its brief; past sessions, by search; drafts a message you send | read, message, stop |
| Cards | **no** | **no** | asks one of its own (`task_decision`) | read, answer |
| Agents at work | **no** | **no** | **no** | yes |
| Repositories | **no** | **no** | **no** | names |
| Machines | **no** | **no** | yes | **no** |
| Routines | **no** | **no** | notes of its own run | yes |
| Projects | gives names; reads none | **no** | yes | **no** |
| Panes | the workspace's folder | **no** | its own workspace | a task's |
| Anything as it happens | **no** | theme | `wait`, on a terminal | names of what changed |

So the first steps of the plan fill a gap every extension has, not only remote's.

## What is coming

| Open | Adds | Waits on |
|---|---|---|
| #2001 → #2028 | `cityLayer`: `heat`, then `actions` | – |
| #2005 → #2031 → #2034 → #2035 | What Runs…; `status({ live })`, `on: ["mac.load"]`; text in parts, `dots`; the Mac's load | – |
| #2044 | `tags` for `^`, with `context` | – |
| #2039 → #2040 → #2041 | an app's permissions in one dialog; kept across worktrees; `open(url)` | – |
| #2045 (docs) | the box, `uses` for `config.ts`, `shell.run` | your answer on `shell.cmd` |
| Merged as a plan, #2014 | rows that act, `tool`, `files`, `projects.list`, `settings.get`, `notice` | the order of things |

**They collide.** Tried with `git merge-tree`:

| | |
|---|---|
| #2035 (the top of its stack) on `main` | conflicts already |
| #2035 with #2044, or with #2028 | 11 files each: `model.rs`, `config_ts.rs`, `host.ts`, `taloplex.ts`… |
| #2028 with #2044 | 5 files |
| #2041 with any of them | clean |

Every new extension point edits the same four files. **Land the three `config.ts` lines one after the other**; smallest first: #2001 and #2028, #2044, then #2005's stack. Step 1 only adds lines, so it need not wait.

## Names and shapes that disagree

"Never a second name or shape for the same thing" ([taloplex-api.md](../taloplex-api.md)) is already bent. Cheap to fix now, as both flags are off by default.

| | Today, or on its way | Proposed |
|---|---|---|
| **`open`** | `config.ts`: an object, `open.file(path)`. An app (#2041): a function, `open(url)` | `open.page(url)` beside `open.file(path)`, before #2041 lands |
| **What a click does** | a layer's `actions: { name: fn }` (#2028); a row's `actions: [{ title, press }]` and `run: { name: fn }` (#2014); `{ title, run }` in two older plans | One `Action`, #2014's: a row's answer is JSON, so it cannot hold a function. #2028's is the odd one |
| **Identity** | a title for commands, sections, layers, tags; `id` for status; `key` for rows | `id?` on all, the title if left out, as [foundation.md](../config-ts/foundation.md) says |
| **`on`** | an app: a function, `on("theme", fn)`. Status: a list, `on: ["workspace"]` | Keep both, but one list of names: `workspace`, `mac.load`, `tasks`, `theme`… The plan's `events` uses them too |
| **Where a click goes** | `open` (a path, or a page too), `url` on a pin, `links[].open` | `open`, which takes either |
| **Tone** | `dim`, `error`; status adds `warning`; #2014 adds `needs_you` | One `Tone` |
| **Icons** | three lists: a section's, an item's, a row's | One `Icon` |
| **`Act`** | #2014: what a press does. The first draft of this plan: what a device may do | The plan has none now |

## Docs behind the code

- `taloplex-api.md:32`: `fetch` is "no: apps' in #1888, #1889". Both merged on 2026-12-31.
- `config-ts/plan.md`, slice 13: `status` is "Proposed". Built in #1989.
- `taloplex-api.md`, "Trust stays apart" and #2045 say opposite things. #2045 changes it, if you agree.

## For the plan

1. **Settle `open`, `Action` and `id`** while both flags are off by default. Step 1 waits for none of them.
2. **`projects.list`** (#2014) uses step 1's path to the model.
3. **Three processes are now planned**: a run for each press, #2031's live one, and a service. They should share one keeper (memory, restart, three failures and off) and one numbered pipe. #2031 is the
   place to make both general, before it lands.
4. **`tool` and `service` overlap**: both let something outside call the file. `tool` keeps #2014's rule: read or offer, never act. A service does each act it has a permission for.

Not checked: whether each open pull request works; the older control-socket requests, one by one.
