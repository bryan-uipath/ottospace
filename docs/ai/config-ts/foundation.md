# A native core, and the logic around it

2026-12-31. Proposed. The goal is in [plan.md](plan.md); this is how to get there, in small steps. Inspired by Emacs (Bryan), and by three
reviews of the design (Fable 5.2, Opus 5.6, gpt-6.3-astra), which agree on this: what is built and proposed so far lets code **show** things. It
cannot yet see or use Taloplex's own primitives.

The test that it works, none of which can be written today: *"When my review agent finishes, say so in the bar, and a click opens its diff beside my pane."*

## Three kinds of call

| Kind | e.g. | When it may run |
|---|---|---|
| **Read** | `tasks.list`, `agents.list`, `routines.list`, `panes.list` | any time; tells no more than its caller may know |
| **Offer** | an item, a row, a palette command, `tasks.propose` | any time; waits for you |
| **Act** | `panes.open`, `tasks.open`, `routines.run` | only in what you pressed |

- What runs by itself never acts: so no loop of an event that adds a task that fires the event, and nothing moves uninvited.
- An act goes to the core as its own origin (`Origin::Script`), with your press behind it, refused wherever a client is. The core still decides what happens.
- `on: ["tasks"]` says *this changed*, with what it is now; several changes may come as one. Something that happened once (a merge) waits for a use that needs each one.

## From Emacs

| Emacs | Here |
|---|---|
| `C-h k`: what does this do, and where is its source | **What is this?** Point at an item, a row or a button, as in comment mode: what draws it, its file and line, what it replaced. A comment on it gives an agent the same |
| Advice: change one thing in a function, keep the rest | `customize(id, (original) => …)`: it wraps ours, so an update of ours still reaches you |
| Every key and menu is a named command | the acts above, by name and typed arguments: keys, the palette, your code and agents reach the same ones |
| Hooks | `on` |
| Evaluate in what runs | an agent tries a change with a made-up or recorded input, looks, keeps or drops it |
| `emacs -Q` | **Run Without Mine**: built-ins alone, until you say otherwise |

Not taken: one thread for all (a slow package stops Emacs), changing anything from anywhere (only what has an `id` is replaced or wrapped, so it can be
said who changed what), and packages with no question asked.

## What must be settled before people have files

- **An `id`** beside the title, for commands, sections and items; what is there without one keeps its title as its id. A title may then change.
- **When, and where, are two things**: `every` and `on` say when; `live: true` says it runs in the process that stays, handed the values.
- **Many files**: `~/.ottospace/config/*.ts` beside `config.ts`, each with its own yes, thread, Undo and failure. One that breaks, or is changed, turns off itself alone.
- **We only add.** Old sample files are run on each build. A limit passed (a fifth item) leaves that one out and says so; it fails no file.
- `dots`, `drop` and wide items are for the load alone until a second item needs them, and may change.

## Understood and repaired

- **What Runs** (built, to look at only: a page of the palette) comes before the live process: what there is, by file; its source line; what sets it off; last run, time and cost; why it failed; on, off or replaced, and by which.
- **Fix with an agent**: your click hands an agent the error, quoted as untrusted, and the source. By itself an agent sees ids, counts and times.
- `ottospace config check --run <id> --input <json>`: outside the app `mac.load` and `tasks` have no source, so without an input it says so, and does not fail as if the code were wrong.
- **Customize** wraps when it can. When it must copy, it copies one that runs by itself, with its helpers, and keeps the version and text it came from. When ours changes, What
  Runs says so, with a diff: take ours, keep yours, or an agent merges them. No notice.
- Customize of a project's is a yes of its own: it moves their code from one checkout to everywhere.

## Trust, as more is code

- **What a save adds that runs by itself waits for your click**, with reload on save too: a command is only there to be pressed, but an agent misled by a page
  could save an item that runs every 10 seconds. The card that says what came offers it.
- This stops accidents, not malice: a file's top level already runs at each save. The question must say so.
- Threads and processes keep one file's mistakes from another's. They are no wall: all of it runs as you.

## Steps

Each ships alone. The load is a step towards the goal, and step 4 is the first proof of it.

1. **The live process's guard, for some hours**, as a trial outside the app: go or no go ([live.md](live.md)).
2. **`status` with `every`**, `id`, and **What Runs**, to look at only.
3. **The live process, with the Mac's load on it**, at 2 s, beside the one in Rust.
   Then **our own file from a checkout**, so that to change a built-in needs no build and no restart. Only the copy in the app
   needs no yes: one from a checkout has `config.ts`'s trust and a store of its own, and each new text of it waits for the user's yes. Whether
   it may run at each save, which [live.md](live.md) refuses a project's file, is the user's to settle first: whoever can write it could then run code as them.
4. **`tasks.list` and `on: ["tasks"]`**, and one built-in that uses them, e.g. an item for an agent that has waited for you over 10 minutes.
5. **Acts**: a few by name, with `run` on items and rows. The test at the top can be written.
6. **Many files**, wrapping and Customize, Run Without Mine.
7. **What is this?**, by pointing.
8. **What It May Run…** in Repos, then projects' files.

The load's Rust drawing goes only once the new one is as good and has run for some weeks: its own decision, as then a bun that fails takes the monitors with it.
