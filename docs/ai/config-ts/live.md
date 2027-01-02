# The live process: what a file has that stays up

2026-12-31. The global process is built, for `status`'s `live` items (`ottospace-core/src/live.rs` its rules, `ottospace/src/live.rs` its keeper); the project's is not. First used by [status.md](status.md)'s `live` items; `when()` and events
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
| Costs | 80 to 95 MB of memory (the trial, below) | as much again, only for a project that has one |

- **Each file has a thread of its own in its process** (a bun `Worker`), and a `store` of its own, so one that hangs or throws does not hold up the
  others. The process is what can be ended for sure, and its keeper is in Rust (below).
- A live function takes values and says how something looks. What runs a program (`shell.cmd`) is a short run.
- Each question on the pipe has a number, and the thread that asked is said by the process, not by the file.
- A saved or changed file starts its thread again; items keep their last text meanwhile.
- The project is the workspace's, not the focused pane's: moving between panes restarts nothing.
- **A name both have is yours**: a project's title or key never takes the place of one of yours or of a built-in.

Global is built first, as one of several. A project's file starts with short runs alone (commands, sections, timed items), which need no second process;
its own note comes first.

## When a function freezes

In both processes. A live call has a second; short runs keep the limits they have (a section 5 s, an item on a timer 15 s, a command 60 s). A thread
that is late (no answer in 2 s) is told to end. **If it has not closed a second later, or the process has grown past 500 MB, Rust ends the process with all it
started, and starts it again**; the last values are sent again. **As built, what gives no answer in 2 s, ends its
thread, or is saved ends the whole process at once**, and all begins again, in some 0.2 s: a program a thread started outlives the thread, not the process. The file comes back too: what goes is the one
item that froze, after three times. Memory has no name on it: with no call out, all items are blamed.

Tried on the bundled bun (1.4.5), two threads, one made to freeze:

| It froze in | The other thread | Ending it | What is shown |
|---|---|---|---|
| A loop | answers in under 3 ms | not needed: `node:vm`'s `timeout` stops the call | **the call stack** |
| A loop after an `await` | the same | in some 40 ms | the function; its last Taloplex call, with its line |
| `execSync` | the same | **not until the program it runs ends**, which goes on: the process must go | the same |
| `process.exit` | the same | gone already | the same |

So **the stack is there for a loop before any `await` alone**. For the others the file and function are sure, the place is not.

- One call at a time each; a newer value waits in place of an older one, and a late answer is dropped by its number.
- bun calls ending a Worker experimental: the trial is run again at each new bun.

**To prove before anything rests on it** (go or no go): some hours of freezes, saves, sleep and waking with the profiler on; no program left running; a file
that eats memory; each kind of blocked call; the others on time throughout. And a try at the stack after an `await`.

**The trial: go for step 3**, on the conditions below. 2026-12-31, bun 1.4.5, 1 h 57 min, outside the app, a busy Mac (load 50 to 150): one process, a built-in's
Worker asked every 0.2 s, beside a file's that froze in turn.

| | |
|---|---|
| Freezes, a crash of the file, memory eaten | 1,885, each recovered: 837 by ending the Worker, 838 by restarting the process, 210 loops stopped in place |
| Loops with a stack | 210 of 210 (one without, in a short run before) |
| What needs the process restarted | `execSync`, `spawnSync`, a blocked read, memory eaten: always; a loop after an `await`: once in 210 |
| Programs left running | none |
| The built-in's 32,494 answers | 217 lost to a restart of the process; 9 more over 1 s, 8 in the first 7 minutes (the file's own quick answers were late then too), the last 74 minutes none |
| After a freeze, no answer within 3 s | twice, in those first minutes; a second restart cured both |

- **Memory, in one process that stays up** (two Workers, the profiler on), two more runs:

  | | Calls to the built-in | Memory |
  |---|---|---|
  | No freeze, 44 min, ten times as often | 126,900, as many as three days at one in 2 s | 52 to 95 MB in 20 min, then down to 82: no leak seen |
  | 1,466 Workers ended after a freeze, 2 h | 35,647, none late | 68 to 92 MB (15-minute averages), still rising: some 19 KB each, if it is the ends that cost it |

  So it costs **80 to 95 MB, not 25** (a bare item, one thread, no profiler). A rise from freezes is slow, and the 500 MB limit catches it.
- **Not shown:** sleep and waking, saves, a stack after an `await`.
- **bun itself crashed once** (`EXC_BREAKPOINT`), in a try before this run, cause not found: Rust must take the process's own end as a freeze, and start it again.
- **Conditions:** the 500 MB limit is looked at often (looked at each 0.2 s, the file that eats memory still reached 2.1 GB); one late answer on a busy Mac is no freeze. As built: a late answer has a second more than a loop, the text
  stays meanwhile, and it takes three to turn an item off.
- **The bun matters:** 1.3.10 answers no more after a loop is stopped; the app's own, 1.4.5, does. Tail calls are off in the process, or an error in `() => shell.cmd("x")` has no line.

**The stack comes from bun's sampling profiler** (`bun:jsc`), read once the call is stopped. For a made-up loop in `smooth`, called by `item`:

```
smooth   config.ts
item     config.ts:9
```

- A function that loops long is compiled, and then its own line is lost; its caller's is there. Earlier samples may have it: to be tried.
- The profiler on: 0.95 ms of CPU a call against 0.26, once each 100 ms, its samples cleared each time. At one call in 2 s, under 0.1 % of a core. To be
  measured over hours, for memory.
- bun's debugger does not do it: asked to pause, it answers when idle, and not at all while a loop runs.
- After three freezes within ten minutes that one item is off until the file changes, or you click it. The file's others go on.

Where it is said: the item's hover (`Froze in smooth, config.ts:9 · click to open`), and `ottospace config check --run <title>` for an agent that
fixes it. It runs in the caller's own bun, never through the app. Never a notice. The stack quotes no values, but names are the user's: not in the state, nor in a bug report.

What Runs, Customize and what an agent is told: [foundation.md](foundation.md).

## Trust, in Repos

**To change (agreed 2027-01-01): [permissions.md](../permissions.md).**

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
