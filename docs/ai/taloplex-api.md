# One API: `taloplex`, for apps and `config.ts`

2026-12-30, proposed. Bryan: "i'd also like to make sure its coalesced with the API surface we're building for apps, and that we can use the
same API for config". [language-support](language-support/plan.md) asked for the same: "one API with three ways in, not three".

**One set of names, two places to call them from.** A call is the same in both: name, arguments, answer, error. What differs is what each
place may do, and that is listed here.

```ts
taloplex.store.get("seen");            // an app: the page's global
import { store } from "taloplex";      // config.ts: the same object, by import
store.get("seen");
```

The calls themselves: [apps/api.md](apps/api.md). `config.ts`: [config-ts/plan.md](config-ts/plan.md). This page wins where they differ.

## Who has what

| Call | An app | `config.ts` | Built |
|---|---|---|---|
| `command` | no: an app shows no row while it is closed | yes | config |
| `shell.cmd` | never: a page runs no command | yes | config |
| `source` | a command you approved | no: it has `shell.cmd` | no |
| `ready`, `view`, `theme`, `on("theme")` | yes | no: it has no page | `ready`, `theme`, `on` in apps |
| `store` | yes, the app's own | yes, `config.ts`'s own | apps |
| `fetch` | hosts you allowed | any host; for its `gh` login, as bun has a `fetch` | #1888, #1889 (open) |
| `open` | sites you allowed, as you click | any `https:` site, from a command you ran | no |
| `windows.list`, `windows.read` | the apps you allowed | `list` of any; `read` not yet | no |
| `tasks.propose`, `ai.ask` | as you allowed | yes; you still send the task | no |
| `layout`, `when` | no | yes | no |

## Rules

- **A call is added once**, for both, or its row here says why one lacks it. Never a second name or shape for the same thing.
- **Typed once**: `assets/config-ts/taloplex.ts` holds the types. An app's builder is told of the same file; `otto.js` is held to it by a test.
- **Every call that asks ottospace returns a promise, and fails with a `code`** (`not_approved`, `unavailable`, `too_big`, `busy`,
  `bad_input`). `shell.cmd` too: `failed`, `timeout`.
- **One parser in the core**, a closed set, whichever place asked. The action says which: a page's is held to `uses`, `config.ts`'s to what
  the user turned on.
- **Trust stays apart.** An app is in a box and asks line by line. `config.ts` runs as you once turned on, so asking again would guard nothing.
  Neither does what only the user may: send a task, answer a card, turn itself on.

## What differs today, and what it becomes

| Today | Becomes |
|---|---|
| Rules were to call `windows("us.zoom.xos")`, at once; apps `await taloplex.windows.list()` | `await windows.list()` in both |
| A window's `id` was macOS's name for it to rules (`zm.meeting.window.main`), and what `windows.read` takes to apps | `id` is what `read` takes; `identifier`, macOS's name |
| A rule's action was to be `{ open: url }` | `run: () => open(url)`, the call apps have |
| `shell.cmd` throws an `Error` with no `code` | with one |
| Toggle Dock keeps its own file, as `config.ts` has no `store` | stays: it shares `hide_dock`'s. The next command that keeps something uses `store` |
| `config.ts` only answers, in `said.json`; it can ask ottospace nothing | a two-way pipe to its bun, the app's messages on it |

## Order

1. **The types file and its test**, `code` on `shell.cmd`'s errors. No new power. After #1878, which names the apps' global.
2. **The pipe, and `store`** in `config.ts`: the smallest call that proves it.
3. **`fetch`, `open`, `windows`, `tasks`** in `config.ts`, each once apps have it.

Extensions, if they come, are a third place to call from, and a third column here.
