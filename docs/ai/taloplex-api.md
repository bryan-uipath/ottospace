# One API: `taloplex`, for apps and `config.ts`

2026-12-30, agreed; little of it is built (see the table). Bryan: "i'd also like to make sure its coalesced with the API surface we're
building for apps, and that we can use the same API for config". It answers the question in [language-support](language-support/plan.md):
one API with several ways in, not several.

**One set of names, two places to call them from.** A call both have is the same in both: name, arguments, answer, error.

```ts
taloplex.store.get("seen");            // an app: the page's global
import { store } from "taloplex";      // config.ts: the same call, by import
store.get("seen");
```

The calls themselves, and what each asks of an app: [apps/api.md](apps/api.md). `config.ts`: [config-ts/plan.md](config-ts/plan.md). This page says who has which.
The types of what is built: [api.ts](../../crates/ottospace-core/assets/api.ts), told to an app's builder and put where an editor of `config.ts` looks.

## Who has what

`config.ts` here is a command you ran, an offered action you pressed, the `rows` of a section that is open, or the `pins` or `heat` of a city layer that is on: those have what a command has but `open.file`, as nobody pressed anything. A rule (`when`) has `windows.list` alone.
The file's top level has `command`, `section`, `cityLayer` and `shell.cmd` alone: it also runs where no command was chosen, by a client's `ottospace config check` too.

| Call | An app | `config.ts` | Built |
|---|---|---|---|
| `command` | no: it shows no row while it is closed | yes | `config.ts` |
| `shell.cmd` | never: a page runs no command | yes | `config.ts` |
| `source`, `on("source")` | a command you approved | no: it has `shell.cmd` | no |
| `ready`, `theme`, `on("theme")` | yes | no: it has no page | apps |
| `view` | yes | no: it has no page | no |
| `store` | yes, the app's own | yes, `config.ts`'s own | both |
| `fetch` | a host you allowed, to read or to write | any host; `login: "gh"` for `api.github.com` alone, as in apps | no: apps' in #1888, #1889 |
| `open` | a site you allowed, as you click | any `https:` site | no |
| `windows.list` | the apps you allowed | any app | `config.ts` |
| `runners.list`, with their models | not yet: names alone, so no yes would be asked | yes | `config.ts` |
| `skills.list` | not yet: once allowed, as names and paths are yours | yes | `config.ts` |
| `windows.read` | the apps you allowed | not yet | no |
| `tasks.propose` | as you click; never a draft or a widget | yes | no |
| `ai.ask` | once allowed | yes | no |
| `editor.open`, `files.read`, `on("ran")` | the app's own files | no: it has your files, and `shell.cmd` | no |
| `section` | no: its place is its pane, and its page would have to run while it is closed | yes | `config.ts` |
| `cityLayer` ([design](code-city/layers/plan.md)) | no: as `section` | yes | `pins`, `heat` |
| `review.tour(folder)` (proposed there) | not yet: once allowed, as its paths and words are yours | yes | no |
| `open.file` | not yet: `editor.open` has its own files | yes, in a command alone | `config.ts` |
| `workspace.current` | not yet: once allowed, as a path is yours | yes | `config.ts` |
| `open.html` | no: it is a page | yes | no |
| `windows.place` | not yet | yes, as you run a command | no |
| `when` | no: it shows only in its pane | yes | no |

- A window is `{ id, identifier, app, title, frame, front }` in both: `id` is what `windows.read` takes, `identifier` macOS's own name for it
  (`zm.meeting.window.main`; may be null), `app` the bundle id. Not Taloplex's own windows, nor one in a pane of it.
- `fetch` answers `{ status, body }`, not the `Response` of bun's own, which `config.ts` has as well.

## Rules

- **A call is added once**, in `api.ts` first, for both, or its row says why one lacks it. Never a second name or shape for the same thing. (`otto` stays as the
  old name of the apps' global, for the apps there are.)
- **One parser in the core**, whichever place asked, and the action says which: a page is held to what you allowed in its `uses`,
  `config.ts` to the text you turned on. Errors are the apps' (`Failure`, by its `code`); `shell.cmd` adds `failed` and `timeout`.
- **Trust stays apart.** An app is in a box and asks line by line. `config.ts` runs as you once turned on, so asking again would guard
  nothing. That yes also gives it window titles, which the control socket withholds. Neither does what only the user may: send a task,
  answer a card, turn itself on.

## Order

1. **One file of types** for both (`api.ts`), told to the apps' builder in place of its prompt's own list, and an e2e test in which the app's
   bun checks the page's script against it. A `code` on `shell.cmd`'s errors. No new power. Built.
2. **The pipe, with the first call `config.ts` cannot do for itself**, `windows.list`, and `store`. The pipe is a socket used both ways, bun's
   alone: what a command starts has no end of it, and its stdin is empty. A line asks, a line answers, one at a time, while a command runs. What it keeps: `~/.ottospace/config-data`. An app's
   `windows.list` waits for its permissions (`uses`). Built.
3. **The rest**, each once apps have it.

Extensions, if they come, are a third place to call from, and a third column here.
