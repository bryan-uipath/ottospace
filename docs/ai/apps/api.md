# What an app can call: `otto`

A proposal, 2026-12-24; built: `ready`, `store`, `theme.kind` and `on("theme")`. Bryan: "we'll need to define the apis (like otto.ai.ask,
otto.windows or something, etc)". The rest of the design is in [plan.md](plan.md).

## Rules

- An app lists what it uses in `app.json`. You approve that once, on one card. Editing the page never
  asks again; a new or changed line does, for that line alone.
- Every call returns a promise. It fails with a `code`: `not_approved`, `unavailable`, `too_big`, `busy`, `bad_input`.
- ottospace makes the calls, never the page. The set is closed and parsed in the core.
- Nothing here presses, types, sends or posts in another app. A task starts only when you send it.
- A new call needs two apps that want it. One app's need is a source.

```json
{ "name": "Example",
  "uses": {
    "windows": ["us.zoom.xos"],
    "ai": true,
    "tasks": true,
    "sources": { "flags": { "run": ["python3", "~/code/ff-matrix/build.py", "{service}", "--json"],
                            "choices": { "service": ["web", "billing"] }, "every": "5m" } },
    "run": { "test": ["node", "--test", "{file}"] }
  } }
```

## The calls

```ts
// Always there, no approval
otto.ready(): Promise<void>                      // it has drawn; a draft without it is not shown
otto.view: "full" | "widget"
otto.theme: { kind: "dark" | "light" }           // colours are CSS variables, switched live
otto.on("theme" | "source" | "ran", fn)
otto.store.get(key): Promise<Json | null>        // kept over restarts, per app
otto.store.set(key, value): Promise<void>

// Data from a command you approved
otto.source(name, choices?): Promise<{ data: Json, at: string, stale: boolean }>

// Other apps' windows, only the apps listed. Reads, never acts
otto.windows.list(): Promise<{ id, app, title, frame, front }[]>
otto.windows.read(id): Promise<{ role, title, value, description, children }>

// Agents
otto.ai.ask({ prompt, data, schema }): Promise<Json>       // one answer, no tools
otto.tasks.propose({ title, body, repo? }): Promise<{ task: number } | null>  // fills the new-task box; null: you closed it

// The native editor
otto.editor.open(file, { starter? }): Promise<void>        // beside the app; the app's own files only
otto.files.read(file): Promise<string>                     // the same files
otto.on("ran", ({ name, exit, out }) => …)                 // you pressed ▶
```

## The three that need care

**`otto.windows`.** All three brainstorms, and the plan's first draft, kept accessibility away from
pages. Changed at Bryan's ask: a page with no network, reading only apps you named, is a small risk.

- Its own approval, by app, apart from the agents' `desktop_grants`. No press, no value set.
- A password field gives no value, as for agents.
- One read a second for each window, with a size cap.
- What it read can still reach a model or a task through `otto.ai` and `otto.tasks`: the first shows what is
  sent on its first use, the second you send yourself.
- Exists: the window list (`on_screen::desktop`, the `windows` request) and a tree reader for panes. To
  build: that read for a window no pane holds (`window_read` in [desktop-tools.md](../desktop-tools.md)),
  which agents need too.

**`otto.source`.** The page picks from `choices`, which are part of what you approve; free text never
reaches a command. A program outside the app's folder (your `ff-matrix`) is approved by its path, so a
later change to that file does not ask.

**Running code.** If a page could write a file and run it, the box would be open. So it can do neither alone:

- ▶ is ottospace's own button on the editor's header. Only your press runs `run.test`.
- `starter` fills a file that is not there yet, and you see it in the editor. After that only you write it.
- The page is told the exit code and the output. The code runs as you, as in a terminal; a macOS
  sandbox with no network is worth trying.
