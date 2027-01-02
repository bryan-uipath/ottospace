# One permission model for everything that extends Taloplex

Agreed 2027-01-01; built: the apps' `network`, and the box for `ottospace config check` of a repository's file (`config_ts/boxed.rs`). Bryan: "ideally all our extensibility points would have the same model as apps - we allow
certain permissions for it and once approved those stick. if it changes and needs a _new_ permission than we'd prompt".

**You approve what code may do, not the code.** An app, your `config.ts` and a repository's are the same in this: each lists what it needs, you answer each line once, and
the answer stays as the code changes. A line it did not have before is asked, that line alone.

| | Today | Here |
|---|---|---|
| Your app | asks line by line; an edit never asks again | the same |
| A repository's app | the same, but any changed file, by a pull too, asks it all again | only a new line asks |
| Your `config.ts` | runs as you, whole, once turned on: this text, or each save | runs in a box; asks line by line |
| A repository's `config.ts` | not built | runs in a box; asks line by line |

## The box

A yes to "may run `gh`" means nothing while the code can start any program by itself, as `config.ts` can now. So its bun runs in macOS's sandbox (`sandbox-exec`, as Codex's
commands do), which refuses all but what it needs to start. What is beyond it goes through the pipe there is to Taloplex, which checks the answer and does it: one
place, as for an app's page.

Tried on 2027-01-01 with the app's own bun (1.4.5), `host.ts` and a city layer:

| In the box | |
|---|---|
| Reads the repository it is for; gives its pins | works |
| Writes there; reads the home folder, `~/.ssh`, `~/.ottospace` | refused |
| Starts a program; the network; a server on this Mac; a Unix socket | refused |
| The environment (tokens) | only what Taloplex gives it |

That was with its environment emptied by hand. What the build must do, as today's launcher does not:

- **The environment is made, not inherited**: a `GH_TOKEN` Taloplex was started with never gets in, and bun reads no `.env`.
- **The pipe refuses by default.** Today it answers `windows.list`, `workspace.current`, `skills.list` and `runners.list` for any `config.ts`. Each call is checked in Rust against whose
  code asks and its answers, as it registers too. Nothing said in the box about itself is believed.
- **Its answer comes by a pipe**, with a limit, and its folder is read-only. Today it writes `said.json`, which Taloplex then reads: a link there would have Taloplex read what the box cannot.
- **Reading the repository is its source**: the files git tracks. Not `.git` (a remote's address may hold a password), nor what git ignores (`.env`, a build), nor a link that leads
  out. Read through the pipe, not by Seatbelt: the box is given no file of the repository, and Taloplex reads the one asked for if git tracks it. The rest of the folder is a line.

Why the pipe, tried on 2027-01-01 on this repository (5,508 tracked files and folders):

| How | |
|---|---|
| Seatbelt allows each tracked file | does not start: "data object length 76581 exceeds maximum (65535)", after 7 s |
| Seatbelt allows the folder, refuses `.git` and each file git does not track | starts in 0.02 s, but a file made during the run (a new `.env`) is read |
| Through the pipe | refused unless tracked, as each is asked; `node:fs` does not read the repository, so the calls take many paths at once |

Apple calls `sandbox-exec` deprecated, but it is what there is. If it cannot start, the code does not run: never without the box.

## What it asks

`config.ts` says it in the file, in the shape of `app.json`'s `uses`, with the kinds of [apps/api.md](apps/api.md) ("Permissions"):

```ts
uses({
  network: { "sentry.io": { access: "read" } },
  run: { event: { argv: ["sentry", "api", "organizations/acme/issues/{id}/events/latest/"], id: "digits" } },  // shell.run("event", { id })
});
```

- **With no yes at all** it may read its own repository, keep things in its own `store`, and register. So the file can be run to hear what it asks, at each save and pull, with no question:
  Reload on save and This version only go away.
- **Asked as you first use it** (a layer picked, a command run, a section opened), all its lines in the apps' one dialog. Never by itself.
- **While you are not there** (a layer read again by itself, a status item's timer) a line you allowed is used, and one you have not answered fails as `not_approved`, said on its own row: no
  dialog. That something runs by itself is a line too (`alone`), in place of the status items' own question. An app's ▶ stays a press each time.
- **Kept outside the repository**, by extension: a repository's are for it and all its worktrees. The dialog and the row say whose it is: "from flow-workbench".
- **Which repository** is its shared `.git` folder on this Mac, which already tells a worktree from a folder that only claims to be one (`git::common_dir`). Another clone asks for
  itself, and so does one put later in the same place. A name or a remote is never enough.
- **Each worktree may use only the lines its own file lists.** One that lists fewer takes none away: an answer, a Block too, ends when you take it back or the repository is unlisted.
- **Answers given before this** were for the files as they were: they end as they said they would, and the next question says the new terms.
- **Taken back** in the same place as an app's, and in the repository's menu in Repos (What It May Run…, [config-ts/live.md](config-ts/live.md)).
- **Only you answer**, by a click: no client, no agent.

## What a kept yes still lets through

The price of not asking again, to be said in the dialog:

- **What is saved later** can leave by it too, and for a repository's app what any worktree saves: the apps' dialog says so, whether or not something is saved yet.
- **New code may use an old yes for something else**: with `sentry.io` allowed, a later version can send it what it reads in the repository.
- **`run` is as wide as the command.** `gh` can write as well as read. A script of the repository's own (`scripts/…`) is whatever the last pull made it, and runs outside
  the box: the line says "runs code from this repository, as it is then". It is never on by default.
- **`run` names a program, its arguments and what may fill each gap** (`digits`, a word of a list, a file of the repository), not a shell line. A program that runs what it is given (`sh`, `node`,
  `python`, a test runner) is the line "runs code from this repository", whatever its arguments.

## What this changes

- [apps/api.md](apps/api.md): "Changed files ask again", and `sources` and `run` ending at each commit, both decided 2026-12-31, go.
- [taloplex-api.md](taloplex-api.md): "Trust stays apart" goes. `shell.cmd` takes a shell line, so it stays only under the line below ("Decided").
- [config-ts/live.md](config-ts/live.md): a repository's yes is to lines, for all its worktrees, not to one text in one checkout. The live process is in the box too.
- [code-city/layers/plan.md](code-city/layers/plan.md): a repository's layers need no yes to draw from its own files.

## Steps

1. **The box, and a repository's `config.ts` in it** (built: the box, and `config check` in it), `cityLayer` alone, with no kinds and no calls but its own `store`: pins, heat and roads from the repository's own files. No question is needed, as it can reach nothing.
2. **`uses`, its dialog and its record**, shared with apps: `network`, then `run`. A repository's Sentry layer works, its example in the docs rewritten for `shell.run`.
3. **Your own `config.ts`** moves into the box, and its question goes.
4. **A repository's app** keeps its answers as its files change.
5. **The rest**: a repository's language servers ("runs code from this repository"), then routines. A routine is words to an agent, which no box holds to a line: until an agent's own
   permissions are lines too, one that changed still asks.

## Decided

**A `config.ts` may ask to "Run any command as you"**, yours or a repository's (Bryan, 2027-01-01: "i might have a repository that i'm working on that i want to run commands"). A line of its
own, so one yes keeps `shell.cmd` and what you have working. Without it, a file is held to what it lists.

- With it the box holds nothing back, as a command runs outside it, and the dialog says so.
- A repository's is for that repository alone. Its line also says what the yes is to: "whatever its files say, also after a pull". It starts switched off, and is never in an Allow all.
