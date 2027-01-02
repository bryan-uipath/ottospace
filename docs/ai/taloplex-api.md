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

`config.ts` here is a command you ran, an offered action you pressed, the `rows` of a section that is open, the `item` of a status item, the `list` of `tags`, the `context` of a tag as a task with it starts, or the `pins`, `heat` or a pressed button (`actions`) of a city layer that is on, what a pressed row of a section runs (`press`), or the `run` of a service that is up: all but the first two and a pressed row have what a command has but `open.file` and `files.write`. A rule (`when`) has `windows.list` alone.
The file's top level has `command`, `section`, `status`, `tags`, `cityLayer`, `service`, `forRepo` and `shell.cmd` alone: it also runs where no command was chosen, by a client's `ottospace config check` too.

| Call | An app | `config.ts` | Built |
|---|---|---|---|
| `command` | no: it shows no row while it is closed | yes | `config.ts` |
| `shell.cmd` | never: a page runs no command | yes | `config.ts` |
| `source`, `on("source")` | a command you approved | no: it has `shell.cmd` | no |
| `ready`, `theme`, `on("theme")` | yes | no: it has no page | apps |
| `log` | names and numbers, never text | not yet | apps |
| `view` | yes | no: it has no page | no |
| `store` | yes, the app's own | yes, `config.ts`'s own | both |
| `fetch` | a host you allowed, to read or to write | any host; `login: "gh"` for `api.github.com` alone, as in apps | apps |
| `open` | a site you allowed, as you click | any `https:` site | apps |
| `windows.list` | the apps you allowed | any app | `config.ts` |
| `tasks.list` | not yet: once allowed, as titles are yours | yes | `config.ts` |
| `tasks.conversation` | not yet: once allowed, as what is said is yours | yes | `config.ts` |
| `events.follow`, what is new of the tasks as it happens | not yet: an app runs while its pane is open | yes, in a `service` alone | `config.ts` |
| `repos.list`, `agents.list`, `cards.list` | not yet: once allowed, as paths, files and questions are yours | yes | `config.ts` |
| `machines.list`, `routines.list`, `prs.list` | not yet: once allowed, as names, titles and folders are yours | yes | `config.ts` |
| `runners.list`, with their models | not yet: names alone, so no yes would be asked | yes | `config.ts` |
| `projects.list` | not yet: your projects' names are yours; it needs a yes of its own | yes | `config.ts` |
| `settings.get` (`notes_dir`, `todo_note`) | not yet: where your notes are is yours | yes | `config.ts` |
| `skills.list` | not yet: once allowed, as names and paths are yours | yes | `config.ts` |
| `windows.read` | the apps you allowed | not yet | no |
| `tasks.propose` | as you click; never a draft or a widget | yes | no |
| `ai.ask` | once allowed | yes | no |
| `editor.open`, `files.read`, `on("ran")` | the app's own files | no: it has your files, and `shell.cmd` | no |
| `section` | no: its place is its pane, and its page would have to run while it is closed | yes | `config.ts` |
| `status`, on a timer ([status.md](config-ts/status.md)); live: a plan | no: it shows only in its pane | yes | `config.ts` |
| `tags`, for `#` and `^` | no: it is closed as you type, and its names would be an agent's to read | yes | `config.ts` |
| `cityLayer` ([design](code-city/layers/plan.md)) | no: as `section` | yes | `pins`, `heat`, `actions` |
| `service` ([design](remote-extension/plan.md)) | no: an app runs while its pane is open | yes | `config.ts` |
| `review.tour(folder)` (proposed there) | not yet: once allowed, as its paths and words are yours | yes | no |
| `open.file` | not yet: `editor.open` has its own files | yes, in a command or what a row's `press` runs | `config.ts` |
| `tasks.new`, by name in a row's `press` | not yet: `tasks.propose` is its | yes: the new-task box opens with a project and text, and you start it | `config.ts` |
| `explorer.open`, by name in a row's `press` | not yet | yes: the files of a checkout Repos lists or a folder of your notes, in a workspace of their own if it names one | `config.ts` |
| `repo.files()`, `repo.read(paths)`, of what a city layer is given | no: an app has no city | yes, a repository's own too, of the checkout on show: what git tracks | `config.ts` |
| `files.write(path, text, { was, in })` | no: an app keeps to `store` and its own files | yes, in a command or what a row's `press` runs: never as something is read | `config.ts` |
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
- **Trust stays apart.** **To change (agreed 2027-01-01): [permissions.md](permissions.md).** An app is in a box and asks line by line. `config.ts` runs as you once turned on, so asking again would guard
  nothing. That yes also gives it window titles, which the control socket withholds. Neither does what only the user may: send a task,
  answer a card, turn itself on.

## Sketched

Not agreed and not built: shapes to start from when something needs one, in `config.ts` first. They come from asking what Marks would need
([config-ts/marks.md](config-ts/marks.md)). `Row` is `section`'s. [config-ts/projects.md](config-ts/projects.md) proposes `tags` (who gives the names of `#` and `^`),
`tool` (one for agents), `files`, `notice`, and another shape for `go`, `actions` and `input`.

| Call | What for | Who else may want it |
|---|---|---|
| `place` | A lasting name for a pane or tab, and going back to it | nothing yet |
| `go` on a row | A click goes there, with no run of bun | Past conversations |
| `actions` on a row | Buttons and list-mode keys, e.g. rename, remove | Items in a task's menu |
| `input` on an action | A line typed in the row first | nothing yet |
| `notice` with `undo` | "Removed · Undo", six seconds | A command that deletes |
| A key bound to a place | A jump with no run of bun; no shape yet | nothing yet |

```ts
type Place = {
  id: string;                // Taloplex's, for good; the same after a restart
  kind: "terminal" | "app" | "file" | "explorer" | "tab";
  name: string;              // what a mark is named by default
  open: boolean;
  gone: string | null;       // why it cannot open: "its directory is gone: …"
};

place.keep(of: "pane" | "tab"): Promise<Place>;   // the focused one; kept already: the same Place
place.list(): Promise<Place[]>;
place.go(id: string): Promise<void>;              // in a command alone
place.forget(id: string): Promise<void>;

notice(text: string, how?: { undo?: () => unknown }): Promise<void>;   // undo runs in a run of its own: how it is found again is open

// On section's Row:
go?: string;                                      // a place's id: data, as `open` is
actions?: { title: string; key?: string; input?: string; run: (typed?: string) => unknown }[];
```

- **Taloplex keeps the record, the file keeps an id.** Handing the record out would mean checking it again on the way back, and it can hold a web
  page's address, which Taloplex never gives out.
- `rows` answers in JSON, so an action's `run` cannot be sent: a press runs the file again and finds the row by its titles, then the action by its own.
- `place.keep` must take the pane focused **as the command was chosen**: bun answers later, and focus may have moved.
- **An open section is read again when a command or an action ends**, not 10 s later.
- `place.keep`, `place.forget` and `notice` are for a command or action the user ran; `place.go`, `go` and a bound key for their own press alone, never in
  `rows`; `place.list` also in `rows`, never in the state, as it has folder names.

## Order

1. **One file of types** for both (`api.ts`), told to the apps' builder in place of its prompt's own list, and an e2e test in which the app's
   bun checks the page's script against it. A `code` on `shell.cmd`'s errors. No new power. Built.
2. **The pipe, with the first call `config.ts` cannot do for itself**, `windows.list`, and `store`. The pipe is a socket used both ways, bun's
   alone: what a command starts has no end of it, and its stdin is empty. A line asks, a line answers, one at a time, while a command runs. What it keeps: `~/.ottospace/config-data`. An app's
   `windows.list` waits for its permissions (`uses`). Built.
3. **The rest**, each once apps have it.

Extensions, if they come, are a third place to call from, and a third column here.
