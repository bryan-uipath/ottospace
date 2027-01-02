# What an app can call: `taloplex`

A proposal, 2026-12-24; built: `ready`, `store`, `theme.kind`, `on("theme")`, `fetch`, `open` and their permissions. Bryan: "we'll need to define the apis (like otto.ai.ask,
otto.windows or something, etc)". A pull request to `propose` and the widget's view: 2026-12-29,
not built. The rest of the design is in [plan.md](plan.md).

**The name** (decided 2026-12-29; the code follows): `taloplex`. It was `otto`: that global, and the twelve colour variables that shipped
(`--otto-ground` and the rest), keep working for the apps there are. The new classes never had the old name, so no alias.

## Rules

- An app lists what it uses in `app.json`; with nothing listed it has only the calls that need no approval. Listing asks, it
  never grants: see [Permissions](#permissions).
- Every call returns a promise. It fails with a `code`: `not_approved`, `unavailable`, `too_big`, `busy`, `bad_input`.
- ottospace makes the calls, never the page. The set is closed and parsed in the core.
- Nothing here presses or types in another app. Only `fetch`, to a host you let it write to, and a command you
  approved can post. A task starts only when you send it.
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
| `network` | `taloplex.fetch` | by host: `read`, or `write` (reads too); with a `login` or none |
| `links` | `taloplex.open` | by site |
| `tasks` | `taloplex.tasks.propose` | `"propose"` alone |
| `reviews` | `taloplex.reviews.open` | yes or no |
| `ai` | `taloplex.ai.ask` | yes or no |
| `sources`, `run` | `taloplex.source`, ▶ | by command |
| `windows` | `taloplex.windows` | by app, read only |

**One mechanism for every kind** (Bryan, 2026-12-30: "a general permission mechanism … is it ok that it: fetches, uses gh,
can read app windows or web panes, can read tasks, etc"). Built today for `network`, its login too, and `links`:
the list in `app.json`, the dialog, the answers in `apps.json`, the row's hover, Take back. A kind adds a line to those, never
a dialog or a file of its own.

| Kind | Asked for each | Levels | What it gives away |
|---|---|---|---|
| `network` | host | `read`, `write`; with your `gh` or without | sends out what the app has |
| `links` | site | open | an address can carry data out |
| `windows` | app, by bundle id | `list` (titles), `read` (what is in them) | what is on your screen |
| `web` | site | `read`: that site's web panes, as you see them | pages you are signed in to |
| `tasks` | none | `read` (titles, states, repositories), `propose` | what you work on |
| `reviews` | none | open | nothing: it makes a worktree |
| `ai` | none | ask | sends the prompt to the model |
| `sources`, `run` | command | run | whatever the command can reach |

- **Each kind says two things of itself: whether it reads what is yours, and whether it can send it out.** The dialog warns when
  the app would then have both, whichever comes second: "PR Dashboard could send what it reads in Zoom to api.github.com".
- **A higher level is a new question.** `list` allowed is not `read`, nor `read` `write`.
- **No grant for everything**, and no `*` for a host, a site or an app.
- **One place shows every answer**: the app's row, its ⋯, and a page in Settings with all apps, each line to take back.
- **Each use is in the log** as its kind and target, never what was read.
- **Not offered to an app**: a terminal's text, a conversation's, another app's data, and clicking or typing in a window or page.
  Each needs its own decision.
- **For apps alone.** `config.ts` runs as you once turned on ([taloplex-api.md](../taloplex-api.md), "Trust stays apart").

- **Asked as the app opens, all in one dialog** (Bryan, 2026-12-31: "we should just be presented with the full list when we
  start the app"). It lists every line of `uses` not answered
  yet: what it lets the app do, a switch for each, then one line for where what it reads could go, all of them together.
  - Block all, or Allow selected: a line left off is blocked. × is "not now": nothing is kept, and it asks as the app next
    opens.
  - A line that changes things as you or runs code starts switched off. Writing to a host without a login starts on: it
    is no act of yours.
  - What carries your login is listed first. Allow works once every line was whole on show; a pane with no room for one line
    and the buttons asks for a larger one. A host is whole in its own row; the last line names three, then how many more.
  - One line alone is the plain card: Block, Allow.
  - A line the app adds later is asked alone, as it next opens.
  - The page draws behind it. A fetch that needs a line not answered waits, and a link opens nothing until clicked again; a blocked one fails with `not_approved`, and is
    not asked again until you change it. Only you answer, never a client, and by a click.
- **Kept in `~/.ottospace/apps.json`**, outside the app's folder: neither its page nor its builder can grant anything.
- **Editing your own app's page never asks again.** A new or changed line does, for that line. A line taken out ends its
  grant; the app's folder gone, all of them, so a later app of that name starts with none.
- **A repository's app** may be someone else's page (decided 2026-12-31; built):
  - **Your answers are the repository's, for those files.** The same app with the same files in another worktree of it asks
    nothing. Another repository's asks for itself, whatever its files.
  - **To change (agreed 2027-01-01): [permissions.md](../permissions.md).** **Changed files ask again** as it opens, and the dialog says they changed since you allowed them. The answers for the
    files before stay, for the worktrees that still have them: the last 8 versions answered.
  - **Taking one back** does so in every worktree of the repository, for any files.
  - **The dialog and the row's hover name the repository**: "from flow-workbench"; one of your own says "yours".
  - Its files list what it needs, and never grant it.
  - **One repository** is one git common directory, by its path and which folder it is, as Taloplex reads it: a worktree's
    `.git` file counts only if git's record there names that worktree back (`repos::shared_git`). Never a name or a remote.
    Anything else is its checkout's alone, and asks.
  - Answers kept by checkout before this are dropped, and asked once more: they say nothing of the repository.
  - Your own Keep there ends none. `sources` and `run` end at each
  new commit of the checkout as well: a pull may change the program and not the line.
- **What it keeps, too.** A repository's app has one store for all its checkouts today: a branch with no grant could
  read what another read with yours. One that lists anything here keeps its data by checkout.
- **What it reads can leave** by a host or a site it lists. So a card for `network`, `links`, `windows` or `sources`
  names all of those the app has, and says it can send anything the app saves: a yes outlasts the dialog, so whether
  something is saved yet is not asked. For a repository's app, in any worktree: the yes is for the same files in each.
- **A card takes no ↵ from typing already under way**, nor does the new-task box a proposal opens.
- **Resting the pointer on an app's row shows it** (Bryan, 2026-12-31: "hovering over the app should show what permissions it
  needs"): each line it lists, and whether you allowed it, blocked it or were not asked yet. The same for the row in list
  mode, by key.
- **The row's ⋯** takes each back, at once.
- **A draft** reads with the grants the app has, and asks for a new line as the app would. It cannot write over the network or
  propose a task (`unavailable`), and `taloplex.source` gives it the last output, running nothing: a command may write.

**Not in v1: an app that starts a task.** Its words may hold someone else's (a pull request's title), and an agent
runs as you. Decided 2026-12-29: the box opens filled in, and you send it. Starting from the app's own
button can come later, if that step gets in the way.

## The calls

```ts
// Always there, no approval
taloplex.ready(): Promise<void>                      // it has drawn; a draft without it is not shown
taloplex.view: "full" | "widget"                     // "widget": the same page, pinned to Home
taloplex.theme: { kind: "dark" | "light" }           // colours are CSS variables, switched live
taloplex.on("theme" | "source" | "ran", fn)
taloplex.store.get(key): Promise<Json | null>        // kept over restarts, per app
taloplex.store.set(key, value): Promise<void>

// The network, only the hosts listed
taloplex.fetch(url, { method?, headers?, body? }): Promise<{ status: number, body: string }>
taloplex.open(url): Promise<void>                    // a web pane beside; ⌘click: your browser. Only the sites listed, only as you click

// Data from a command you approved
taloplex.source(name, choices?): Promise<{ data: Json, at: string, stale: boolean }>

// Other apps' windows, only the apps listed. Reads, never acts
// id: what read takes. identifier: macOS's own name for the window, may be null. app: its bundle id
taloplex.windows.list(): Promise<{ id, identifier, app, title, frame, front }[]>
taloplex.windows.read(id): Promise<{ role, title, value, description, children }>

// Agents
taloplex.ai.ask({ prompt, data, schema }): Promise<Json>       // one answer, no tools
taloplex.tasks.propose({ title, body, repo?, pr?, skill? }): Promise<{ task: number } | null>  // fills the new-task box; null: you closed it
taloplex.reviews.open({ repo, pr }): Promise<void>             // its worktree, code city and changes; no agent

// The native editor
taloplex.editor.open(file, { starter? }): Promise<void>        // beside the app; the app's own files only
taloplex.files.read(file): Promise<string>                     // the same files
taloplex.on("ran", ({ name, exit, out }) => …)                 // you pressed ▶
```

## The ones that need care

**`taloplex.view`.** `"widget"` when the page is drawn on Home ([plan.md](plan.md), "Home"), with the app's grants. There a
call that would write over the network, open a link, propose a task or raise a permission's card fails with
`unavailable`, and `taloplex.source` gives the last output, as in a draft. `taloplex.store.set` works.

**`taloplex.fetch`.** Bryan, 2026-12-29: "we should allow apps to write network requests". The page's own `fetch` stays shut
(its policy lets it connect nowhere); ottospace asks for it, by the rules of the calendar's feed (`calendar::curl_config`).

- `https:` only, to a host listed whole: `github.com` is not `api.github.com`, and there is no `*`.
- No redirect is followed: a 3xx is the answer. A host that resolves to this Mac or its network is refused, and the
  addresses checked are the ones used (`may_pin`). Behind your `https_proxy` it is the proxy that looks the host up: not
  checked.
- The method is from a fixed set; a header with a control character is refused; the page's words are escaped in curl's
  config, and the body is never in it.
- `login` names one of a closed set: `gh` alone at first, for `api.github.com` alone. The page never sees a token, and may
  not set `Authorization`, `Cookie` or `Host`. The request goes through your `gh`, a fixed argv, the body on stdin: ottospace
  holds no token either.
- `read` is `GET` and `HEAD`, and for `gh` a `POST` to `/graphql` whose document is parsed and holds queries alone. GraphQL
  reads by `POST`, so the method does not tell. A document with one `mutation` or `subscription` in it is refused, whichever
  `operationName` it names, and so is one that does not parse, or whose address has a query (`/graphql?query=…`).
- For any other host `read` goes by the method: a `GET` that changes something there is not stopped.
- `write` is its own grant. Its card says what the login can do with it: merge, comment, delete.
- To settle in the build: how a request through `gh` is held to no redirect and to checked addresses. curl's options do
  not reach it.
- 1 MB out, 5 MB back, 30 s, 4 at a time; only while the app shows.

**`taloplex.open`** (built). Opens a site listed in `links`, `https:` only: a click in a web
pane beside the app, a ⌘click in your browser (decided 2026-12-30), in your default profile.

- **An app's links share one web pane** (`Apps.beside`, by the app's pane): a click goes there, in place of the page it showed,
  until you close it or make it yours (`web::used`: typed, clicked, pasted, dropped a file, went elsewhere; or moved it, opened DevTools on it, or
  changed its profile). Then the next gets its own. A page's own redirect is not yours. A pane already on that very address is
  shown as it is. The page can't name a pane, nor learn what is in one.

- Only as you click or press ↵ in the page, by ottospace's own record of your input, never the page's word nor an
  agent's click. One opening a click, within 2 s of it (`Pages::applet_clicked`). Never in a draft.
- An `<a href>` to a listed site does the same. Any other link still opens nothing.
- ottospace reads ⌘ from its own record of the click too. The app does not choose where it opens.
- An address can carry data out, and the site may send your browser on to another. The list holds the first step alone.

**`taloplex.tasks.propose`.** `pr` is a pull request's number in `repo` (`owner/name`): the task's worktree is made at
its head. Only as you click, as `taloplex.open`.

- To build: a worktree is made from a branch today (`worktree.rs`, `add`). A fork's has none on `origin`, so its head is
  fetched by number (`refs/pull/<n>/head`).
- The worktree's branch is new, with no upstream, unless the pull request is yours: an agent's plain `git push` then reaches
  nobody else's.
- **Another's head is untrusted**, before any review of it. Today `git` runs its hooks there (a `core.hooksPath` inside
  the repository is the branch's own), and an agent loads the project settings it finds. So: no hook or filter runs as
  it is made, and its agent loads no settings, hooks or MCP servers from it. Until that is built, another's pull request
  fails with `unavailable`.
- What an `xreview` it starts finds, and when you see it: [plan.md](plan.md), "The review itself".
- `taloplex.reviews.open` makes the same worktree by the same rules, and starts no agent.
- `repo` is one the Repos section lists; else it fails with `unavailable`, and the app says so.
- The app's words fill the box as text: a `$skill`, `/path` or `>repo` in them is no tag. `skill` names one to load, shown as
  its chip, for you to take out. The box says which app wrote it.

**`taloplex.windows`.** All three brainstorms, and the plan's first draft, kept accessibility away from
pages. Changed at Bryan's ask: a page with no network, reading only apps you named, is a small risk.
With `network` or `links` too it could send what it read: the card says so.

- Its own approval, by app, apart from the agents' `desktop_grants`. No press, no value set.
- A password field gives no value, as for agents.
- One read a second for each window, with a size cap.
- What it read can still reach a model or a task through `taloplex.ai` and `taloplex.tasks`: the first shows what is
  sent on its first use, the second you send yourself.
- Exists: the window list (`on_screen::desktop`, the `windows` request) and a tree reader for panes. To
  build: that read for a window no pane holds (`window_read` in [desktop-tools.md](../desktop-tools.md)),
  which agents need too.

**`taloplex.source`.** For a program on this Mac; a web API is `taloplex.fetch`'s. The page picks from `choices`, which
are part of what you approve; free text never reaches a command. A program outside the app's folder (your `ff-matrix`)
is approved by its path, so a later change to that file does not ask.

**Running code.** If a page could write a file and run it, the box would be open. So it can do neither alone:

- ▶ is ottospace's own button on the editor's header. Only your press runs `run.test`.
- `starter` fills a file that is not there yet, and you see it in the editor. After that only you write it.
- The page is told the exit code and the output. The code runs as you, as in a terminal; a macOS
  sandbox with no network is worth trying.
