# The live process: what a file has that stays up

2026-12-31. Agreed in outline (Bryan: "great"), not built. First used by [status.md](status.md)'s `on` items; `when()` and events
([plan.md](plan.md), slice 12) come here too, handed what they need as an item is.

**What Taloplex calls often runs here. What you press, and what a timer reads, is a short run of its own**, as today: a command may take 60 s, and
its run ends with all it started.

## Two processes

As VS Code's extension host, built-ins and your own together (Bryan), and one more for the project on show:

| | Global | Project |
|---|---|---|
| Files | `config.builtins.ts`, `~/.ottospace/config.ts` | the checkout's `.ottospace/config.ts` |
| Whose code | ours, yours | whoever can commit there; a `git pull` changes it |
| Runs while | the window shows and a file has something live | that workspace is on show; it ends as you leave |
| Costs | about 25 MB of memory | as much again, only for a project that has one |

- Each file is loaded by itself, ours first, so one that throws as it loads leaves the other's running. Each has a `store` of its own.
- A saved or changed file starts its process again; items keep their last text meanwhile.
- The project is the workspace's, not the focused pane's: moving between panes restarts nothing.
- **A name both have is yours**: a project's title or key never takes the place of one of yours or of a built-in.

Global is built first, as one of several, each with its files, `store` and freeze guard. Project files get a note of their own.

## When a function freezes

Both processes. A live call has a second; short runs keep the limits they have (a section 5 s, an item on a timer 15 s, a command 60 s).

**A live function is never `async`**: it is given all it needs, and says how it looks. Tried on the bundled bun (1.4.5):

| It froze in | What happens | What is shown |
|---|---|---|
| A loop | stopped by `node:vm`'s `timeout` (about 500 ms for 500); **the process goes on** | the call stack |
| A call that cannot be stopped (`execSync`), or work it started and left | Taloplex hears nothing for 2 s: the process is killed and started again | the function called last, no stack |
| A short run, in a loop before its first `await` | the same `timeout` | the call stack |
| A short run, after an `await` | killed at its limit, as today | the function; the line of the Taloplex call it waits for, if one |

Why not `async`: `timeout` does not see past an `await`. A loop after one ran to its end (1.5 s, with a limit of 300 ms) and would hold up the
built-ins too. What needs to wait (`gh`, a file) is an `every` item, in a run of its own.

**The stack comes from bun's sampling profiler** (`bun:jsc`), read once the call is stopped. For a made-up loop in `smooth`, called by `item`:

```
smooth   config.ts
item     config.ts:9
```

- A function that loops long is compiled, and then its own line is lost; its caller's is there. Earlier samples may have it: to be tried.
- The profiler on: 0.95 ms of CPU a call against 0.26, once each 100 ms, its samples cleared each time. At one call in 2 s, under 0.1 % of a core. To be
  measured over hours, for memory.
- bun's debugger does not do it: asked to pause, it answers when idle, and not at all while a loop runs.
- After three freezes in a row a live function is off until its file changes.
- **The process may end by itself** (`process.exit`, a crash), or hang as a file loads. Each unexpected end counts against the file that was loading or
  called last; at three it starts without that file. The built-ins go on.

Where it is said: the item's hover (`Froze in smooth, config.ts:9 · click to open`), and `ottospace config check --run <title>` for an agent that
fixes it. Never a notice. The stack quotes no values, but names are the user's: not in the state, nor in a bug report.

## Trust, in Repos

Bryan: "we'd want to have a settings / truste setting in our repos pane".

A repository's menu in Repos gets **What It May Run…**: one place for all of a project's code that runs as you.

| Line | Today |
|---|---|
| `config.ts`: off, on, or *changed since you turned it on*; its diff from the text you agreed to | new |
| Language servers | asked at the first hover; taken back only by editing `language_repos` in `settings.json` |
| Turn all off | new |

- **The yes is to the repository, and the question says so**: "Runs as you, with your files and network. It can run anything in this repository, and
  what it runs changes with each pull." The hash is of `config.ts` alone: a script it runs, or a file it imports by full path, may change with no new yes.
- Of `config.ts` itself it is an exact text, the SHA-256, as your own. A worktree with the same text needs no new yes; one whose file a pull
  or an agent changed is off until you say so.
- **No reload on save**: pulls and agents write there. Your own file keeps it.
- Found, not on: a small mark on the repository's row, and nothing else. It never asks by itself.
- Only the user's click or key turns one on; a client is refused.
- It is kept in Taloplex's own folder, never in the checkout, which could then say yes for itself.
- A project's apps are not in it: they run in a box and ask line by line.

## Open

1. A project's file in a worktree an agent works in: may that agent's own changes be tried with one yes, or by hand alone? Recommended: by hand.
2. More than one workspace on show, on two displays: the front one's project alone? Recommended: yes.
