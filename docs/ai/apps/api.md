# What an app can call: `otto`

A proposal, 2026-12-24; built: `ready`, `store`, `theme.kind` and `on("theme")`. Bryan: "we'll need to define the apis (like otto.ai.ask,
otto.windows or something, etc)". Permissions, `fetch`, `open`, a pull request to `propose` and the widget's view: 2026-12-29,
not built. The rest of the design is in [plan.md](plan.md).

## Rules

- An app lists what it uses in `app.json`; with nothing listed it has only the calls that need no approval. Listing asks, it
  never grants: see [Permissions](#permissions).
- Every call returns a promise. It fails with a `code`: `not_approved`, `unavailable`, `too_big`, `busy`, `bad_input`.
- ottospace makes the calls, never the page. The set is closed and parsed in the core.
- Nothing here presses or types in another app. Only `fetch` can post, to a host you let it write to. A task
  starts only when you send it.
- A new call needs two apps that want it. One app's need is a source. (`fetch`, `open`: PR Dashboard and the team
  review stats. `propose`: PR Dashboard and `ff-matrix`.)

```json
{ "name": "Example",
  "uses": {
    "network": { "api.github.com": { "login": "gh", "access": "read" } },
    "links": ["github.com"],
    "tasks": "propose",
    "ai": true,
    "windows": ["us.zoom.xos"],
    "sources": { "flags": { "run": ["python3", "~/code/ff-matrix/build.py", "{service}", "--json"],
                            "choices": { "service": ["web", "billing"] }, "every": "5m" } },
    "run": { "test": ["node", "--test", "{file}"] }
  },
  "widget": { "name": "Example, this week", "size": "wide" } }
```

## Permissions

Bryan, 2026-12-29: "a set of permissions for apps too (network, agent, etc)".

| `uses` | Lets the app | Levels |
|---|---|---|
| `network` | `otto.fetch` | by host: `read`, or `write` (reads too); with a `login` or none |
| `links` | `otto.open` | by site |
| `tasks` | `otto.tasks.propose` | `"propose"` alone |
| `ai` | `otto.ai.ask` | yes or no |
| `sources`, `run` | `otto.source`, ▶ | by command |
| `windows` | `otto.windows` | by app, read only |

- **Asked at first use**, by the call that needs it, for that line alone: Allow, or Don't allow. The call waits; refused, it fails
  with `not_approved` and does not ask again until you change it. Only you answer, never a client.
- **Kept in `~/.ottospace/apps.json`**, outside the app's folder: neither its page nor its builder can grant anything.
- **Editing your own app's page never asks again.** A new or changed line does, for that line. A line taken out ends its grant.
- **A repository's app** may be someone else's page. Its grants are its checkout's (as its id is), and end when its
  page or `app.json` changes, by a pull too; the card says which changed. Your own Keep there ends none.
- **The row's ⋯** lists what an app may do; each can be taken back, at once.
- **A draft** reads with the grants the app has, and asks for a new line as the app would. It cannot write over the network or
  propose a task: `unavailable`. Neither that nor a call waiting for your answer makes it a draft that failed. (Its
  `otto.store` is still the app's own: [plan.md](plan.md), "Design as built".)
- **A widget** has the same grants, but does less with them: see `otto.view`.

**Not in v1: an app that starts a task.** Its words may hold someone else's (a pull request's title), and an agent
runs as you. Decided 2026-12-29: the box opens filled in, and you send it. Starting from the app's own
button can come later, if that step gets in the way.

## The calls

```ts
// Always there, no approval
otto.ready(): Promise<void>                      // it has drawn; a draft without it is not shown
otto.view: "full" | "widget"                     // "widget": the same page, pinned to Home
otto.theme: { kind: "dark" | "light" }           // colours are CSS variables, switched live
otto.on("theme" | "source" | "ran", fn)
otto.store.get(key): Promise<Json | null>        // kept over restarts, per app
otto.store.set(key, value): Promise<void>

// The network, only the hosts listed
otto.fetch(url, { method?, headers?, body? }): Promise<{ status: number, body: string, at: string }>
otto.open(url): Promise<void>                    // in your browser; only the sites listed, only as you click

// Data from a command you approved
otto.source(name, choices?): Promise<{ data: Json, at: string, stale: boolean }>

// Other apps' windows, only the apps listed. Reads, never acts
otto.windows.list(): Promise<{ id, app, title, frame, front }[]>
otto.windows.read(id): Promise<{ role, title, value, description, children }>

// Agents
otto.ai.ask({ prompt, data, schema }): Promise<Json>       // one answer, no tools
otto.tasks.propose({ title, body, repo?, pr?, skill? }): Promise<{ task: number } | null>  // fills the new-task box; null: you closed it

// The native editor
otto.editor.open(file, { starter? }): Promise<void>        // beside the app; the app's own files only
otto.files.read(file): Promise<string>                     // the same files
otto.on("ran", ({ name, exit, out }) => …)                 // you pressed ▶
```

## The ones that need care

**`otto.view`.** `"widget"` when the page is drawn on Home ([plan.md](plan.md), "Home"). There a call that would write over the
network, open a link, propose a task or raise a permission's card fails with `unavailable`. `otto.store.set` works: a widget
keeps what it last read, so the next one draws at once.

**`otto.fetch`.** Bryan, 2026-12-29: "we should allow apps to write network requests". The page's own `fetch` stays shut
(its policy lets it connect nowhere); ottospace asks for it, by the rules of the calendar's feed (`calendar::curl_config`).

- `https:` only, to a host listed whole: `github.com` is not `api.github.com`, and there is no `*`.
- No redirect is followed: a 3xx is the answer. A host that resolves to this Mac or its network is refused, and the
  addresses checked are the ones used (`may_pin`).
- `login` names one of a closed set: `gh` alone at first, for `api.github.com` alone. The page never sees a token, and may
  not set `Authorization`, `Cookie` or `Host`. The request goes through your `gh`, a fixed argv, the body on stdin: ottospace
  holds no token either.
- `read` is `GET` and `HEAD`, and for `gh` a `POST` to `/graphql` whose document is parsed and holds queries alone. GraphQL
  reads by `POST`, so the method does not tell. A document with one `mutation` or `subscription` in it is refused, whichever
  `operationName` it names, and so is one that does not parse.
- `write` is its own grant. Its card says what the login can do with it: merge, comment, delete.
- To settle in the build: how a request through `gh` is held to no redirect and to checked addresses. curl's options do not reach it.
- 1 MB out, 5 MB back, 30 s, 4 at a time; only while the app shows.
- What it reads can leave by another host the app lists. So the card names every host it has, not the new one alone.

**`otto.open`.** An app's links open nothing today. This opens a site listed in `links`, in your browser, `https:` only.

- Only as you click or press ↵ in the page, by ottospace's own record of the input it passed on, never the page's word. One
  opening a click.
- An `<a href>` to a listed site does the same. Any other link still opens nothing.
- An address can carry data out, to that site alone. Hence the list.

**`otto.tasks.propose`.** `pr` is a pull request's number in `repo` (`owner/name`): the task's worktree is made at its head.

- To build: a worktree is made from a branch today (`worktree.rs`, `add`). A fork's has none on `origin`, so its head is
  fetched by number (`refs/pull/<n>/head`).
- The worktree's branch is new, with no upstream, unless the pull request is yours: an agent's plain `git push` then reaches
  nobody else's.
- `repo` is one the Repos section lists; else it fails with `unavailable`, and the app says so.
- The app's words fill the box as text: a `$skill`, `/path` or `>repo` in them is no tag. `skill` names one to load, shown as
  its chip, for you to take out. The box says which app wrote it.

**`otto.windows`.** All three brainstorms, and the plan's first draft, kept accessibility away from
pages. Changed at Bryan's ask: a page with no network, reading only apps you named, is a small risk.
With `network` too it could send what it read, so the card for either names the other.

- Its own approval, by app, apart from the agents' `desktop_grants`. No press, no value set.
- A password field gives no value, as for agents.
- One read a second for each window, with a size cap.
- What it read can still reach a model or a task through `otto.ai` and `otto.tasks`: the first shows what is
  sent on its first use, the second you send yourself.
- Exists: the window list (`on_screen::desktop`, the `windows` request) and a tree reader for panes. To
  build: that read for a window no pane holds (`window_read` in [desktop-tools.md](../desktop-tools.md)),
  which agents need too.

**`otto.source`.** For a program on this Mac; a web API is `otto.fetch`'s. The page picks from `choices`, which are part of what you approve; free text never
reaches a command. A program outside the app's folder (your `ff-matrix`) is approved by its path, so a
later change to that file does not ask.

**Running code.** If a page could write a file and run it, the box would be open. So it can do neither alone:

- ▶ is ottospace's own button on the editor's header. Only your press runs `run.test`.
- `starter` fills a file that is not there yet, and you see it in the editor. After that only you write it.
- The page is told the exit code and the output. The code runs as you, as in a terminal; a macOS
  sandbox with no network is worth trying.
