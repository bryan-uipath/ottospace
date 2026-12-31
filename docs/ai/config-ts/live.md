# The live process: what a file has that stays up

2026-12-31. Agreed in outline (Bryan: "great"), not built. First used by [status.md](status.md)'s `live` items; `when()` and events
([plan.md](plan.md), slice 12) come here too, handed what they need as an item is.

It is what the goal ([plan.md](plan.md)) stands on: logic that answers at once, changes as it is saved, and can be looked into. The Mac's load is its
first use, not its reason.

**What Taloplex calls often, or as you type, runs here. What you press, what a timer reads, and what an event sets off, is a short run of its own**, as
today: it may take long, and ends with all it started.

## Two processes

As VS Code's extension host, built-ins and your own together (Bryan), and one more for the project on show:

| | Global | Project |
|---|---|---|
| Files | `config.builtins.ts`, `~/.ottospace/config.ts` | the checkout's `.ottospace/config.ts` |
| Whose code | ours, yours | whoever can commit there; a `git pull` changes it |
| Runs while | the window shows and a file has something live | that workspace is on show; it ends as you leave |
| Costs | about 25 MB of memory | as much again, only for a project that has one |

- **Each file has a thread of its own in its process** (a bun `Worker`), and a `store` of its own. One that hangs, throws, changes a global or calls
  `process.exit` stops itself alone.
- A saved or changed file starts its thread again; items keep their last text meanwhile. What it left running goes with the thread.
- The project is the workspace's, not the focused pane's: moving between panes restarts nothing.
- **A name both have is yours**: a project's title or key never takes the place of one of yours or of a built-in.

Global is built first, as one of several. A project's file starts with short runs alone (commands, sections, timed items), which need no second process;
its own note comes first.

## When a function freezes

In both processes. A live call has a second; short runs keep the limits they have (a section 5 s, an item on a timer 15 s, a command 60 s). A thread
that is late is ended and started again: which file froze is never a guess.

Tried on the bundled bun (1.4.5), two threads, one made to freeze:

| It froze in | The other thread | Ending it | What is shown |
|---|---|---|---|
| A loop | answers in under 3 ms | not needed: `node:vm`'s `timeout` stops the call | **the call stack** |
| A loop after an `await` | the same | at once | the function; its last Taloplex call, with its line |
| `execSync` | the same | at once | the same |
| `process.exit` | the same | gone already | the same |

60 freezes in a row, each ended and started again: none failed, memory did not grow. Not tried: hours of it, and what `execSync` leaves running. Before
it is built on, that is run for some hours, with the profiler on.

- So a live function may be `async`. One call at a time each; a newer value waits in place of an older one, and a late answer is dropped by its number.
- The process itself is the last guard: killed if no thread answers.

**The stack comes from bun's sampling profiler** (`bun:jsc`), read once the call is stopped. For a made-up loop in `smooth`, called by `item`:

```
smooth   config.ts
item     config.ts:9
```

- A function that loops long is compiled, and then its own line is lost; its caller's is there. Earlier samples may have it: to be tried.
- The profiler on: 0.95 ms of CPU a call against 0.26, once each 100 ms, its samples cleared each time. At one call in 2 s, under 0.1 % of a core. To be
  measured over hours, for memory.
- bun's debugger does not do it: asked to pause, it answers when idle, and not at all while a loop runs.
- After three freezes in a row a file's live functions are off until it changes, or you say try again. The other files go on.

Where it is said: the item's hover (`Froze in smooth, config.ts:9 · click to open`), and `ottospace config check --run <title>` for an agent that
fixes it. It runs in the caller's own bun, never through the app. Never a notice. The stack quotes no values, but names are the user's: not in the state, nor in a bug report.

## Looked into, and changed

- **What Runs** (the palette): each command, section, item and live function there is, by file: its source line, when it last ran, how long it took, what
  it failed or froze with. ↵ opens its source.
- **Customize**, on one that came with Taloplex or a project: its code is copied into your `config.ts`, where the same title takes its place. Saved, it is
  live, if you chose reload on save.
- An agent gets the same list by a request of its own, less what is private: kinds, counts, times and lines; never titles, texts or errors. What it was
  asked to fix it runs itself: `ottospace config check --run <title>`.

## Trust, in Repos

Bryan: "we'd want to have a settings / truste setting in our repos pane".

A repository's menu in Repos gets **What It May Run…**: one place for all of a project's code that runs as you.

| Line | Today |
|---|---|
| `config.ts`: off, on, or *changed since you turned it on*; its diff from the text you agreed to | new |
| Language servers | asked at the first hover; taken back only by editing `language_repos` in `settings.json` |
| Turn all off | new |

- **The yes is to the checkout's code, and the question says so**: "Runs as you, with your files and network. It can run anything in this folder, and
  what it runs changes with each pull." The hash is of `config.ts` alone: a script it runs, or a file it imports by full path, may change with no new yes.
- **It is to one checkout**, by its folder, and of `config.ts` it is an exact text, the SHA-256. Another worktree asks again, even with the same text: someone's
  pull request can leave `config.ts` alone and change the script it runs, and opening it to review would run that as you. The language servers' yes, to a
  repository and all its worktrees, has the same hole for one that runs its code.
- **What a project puts on screen says it is the project's**, in its hover and by a mark, with no amber: it could draw `● 1 needs you`. A link's host is in the hover.
- Taken back, what runs is ended and what it was asked is dropped.
- **No reload on save**: pulls and agents write there. Your own file keeps it.
- Found, not on: a small mark on the repository's row, and nothing else. It never asks by itself.
- Only the user's click or key turns one on; a client is refused.
- It is kept in Taloplex's own folder, never in the checkout, which could then say yes for itself.
- A project's apps are not in it: they run in a box and ask line by line.

## Open

1. A project's file in a worktree an agent works in: may that agent's own changes be tried with one yes, or by hand alone? Recommended: by hand.
2. More than one workspace on show, on two displays: the front one's project alone? Recommended: yes.
