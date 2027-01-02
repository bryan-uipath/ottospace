# `section`: Skills, rebuilt on `config.ts`

2026-12-30. Slice 9 of [plan.md](plan.md). Built: Skills is a section of `config.builtins.ts`, and the Rust one is gone.

Bryan: "maybe we can delegate a new task to replace our skills viewer with a custom app, primarily as an exercise to extend our API and
pull out 'bespoke' functionality".

## A tree, not an app's page

| | Rows from the file, drawn by Taloplex | An app's page in the sidebar |
|---|---|---|
| List-mode keys, sneak labels, folding, theme | as every section has | each built again in the page |
| At rest | nothing runs | a browser page alive |
| Skill names and paths | `config.ts` has them, as it runs as you | apps have no `skills.list`; it needs a yes of its own |
| Freedom to draw | the row's fields alone | all |

**The tree.** Skills is a list, and "as good" is mostly keys, folding and look, which rows get for nothing. A page in the sidebar waits for
a feature that is no list. (`open.html`, slice 10, is the page, in a pane.)

## The API

```ts
section("Skills", { icon: "book", empty: "No skills yet: …", rows: async () => Row[] });

type Row = {
  title: string;
  key?: string;              // what it is from one read to the next; its title, if left out
  detail?: string;           // small, at the row's end: "can't read"
  hover?: string;            // lines
  icon?: "link";             // a closed set, as `section`'s own
  tone?: "dim" | "error";
  open?: string;             // a file, by full path: a click or ↵ opens it in the viewer
  runners?: string[];        // the agents it is of, by `Runner.name`: their icons
  rows?: Row[];              // a heading over these, which folds; three deep
  folded?: boolean;          // with `rows`: starts closed
};

open.file(path): Promise<void>;   // the same viewer, from a command
```

- `open` on a row is data, not a function: a click starts no bun, so it is as fast as today's.
- `rows` runs when the section opens. At the top level `section` only registers, as `command` does.
- Skills' first heading is the repository's name, which `skills.list` does not give. Added: `workspace.current()`,
  `{ name, folder } | null`, `config.ts` alone at first.
- `open.file` answers in a command, or in what a `press` runs, alone: a read nobody pressed opens nothing. It waits for nothing: under a box, the palette or sneak
  labels no file opens, and a notice says so.
- `rows` may ask what a command may, and is held to 5 s, 2,000 rows and 4 MB, each text cut as a skill's is.

## When it is read again

On opening, when the workspace changes, when `config.ts` is reloaded, then 10 s after the last run ended while it is open: today's rule
(`projects::due`), for any section. Each is one run of bun.

- Measured: a read of `config.builtins.ts` took 61 ms at the median, 162 at most, 205 the first time (bun 1.3.10, 30 runs, the Mac at a load
  of 85; `plan.md` has 20 ms on a quiet one). At one in 10 s that is under 1 % of one core, and none while closed, after the first of Taloplex's own.
- The rows before stay up while it runs, and if it fails, with one line over them that says why. A first opening of one of the user's is empty until it
  answers, the one place it is slower than Rust: 376 ms at the median against 62 (seven starts of a dev build, from the click to rows in the
  state, a Mac at a load of 35 to 75). Opened again, its rows are there at once.
- So Taloplex's own sections are read once as it starts, before one is opened: one run of bun. The user's are not: their code runs as they open it.
- On another workspace the rows of the one before, the global ones too, stay up until the read ends, but open nothing; if it fails, they go.
- Late rows (of another workspace, a file since reloaded, or a section closed since) are dropped, and asked for again.
- An Undo of a reload keeps the open section, with its rows, until the text put back says what it registers.
- Not chosen: running again only when an answer it asked for changed. It cannot see what `shell.cmd` read.

## In the core

- `Section` is a `Copy` enum that some 500 places name. One variant is added, `Own(u16)`: its title's number, the same for as long as Taloplex
  runs, so a reload that reorders sections moves nothing. Never saved in `layout.json` (Skills is not either). A reload that drops the
  one open closes it.
- `Effect::ConfigTsRows { hash, title, ask }` runs it, `Step::SectionRows { ask, now, said }` answers; the core cleans, cuts and holds the rows and
  the list's (`ListRow::Own`, by the keys, else titles, down to it). Headings fold as every section's (`ListGroup::Own`), so a repository's fold is its own.
- The user's section of a built-in's title takes its place, as a command's does.
- The state (`config_ts.sections`) has, for each: built in or not, read, failed, and each line's kind and rect. Never a title, hover or path, nor in a bug report.
- Only the user's opening or the timer runs it. A client may open a section, as today; a user's file runs only while it is on.

## Steps

1. **`section`, `open.file`, `workspace.current`**: `api.ts`, `taloplex.ts`, `host.ts`, the core, the rail and sidebar, `config check` naming sections;
   their rows in [taloplex-api.md](../taloplex-api.md), `docs/reference.md`, the guide's line. → core tests, `prop.rs` makers, one e2e test with a
   made-up section: opens, folds, ↵ opens the file, read again, a failure keeps the rows.
2. **Skills in `config.builtins.ts`**, beside the Rust one, titled "Skills (config.ts)" until step 3. Built. → `scripts/shot` of both on the same made-up
   home, side by side; the time to first rows of each.
3. **The Rust section goes**: `Section::Skills`, `SkillGroup`, `render_skills_section`, `skills_bar`. `ottospace-routines::skills`, `Skill` and what
   `$skill` reads stay. Built. → every line of "As good" below holds.

## As good

| `docs/reference.md` says | By |
|---|---|
| A heading per scope, the workspace's first, folding; a runner's name in each | nested `rows` |
| A linked one dimmed, with its icon (until 2026-12-31, below) | `tone`, `icon` |
| Description, where it really is, file, on hover | `hover` |
| Click or ↵ opens `SKILL.md`; list-mode keys | `open` |
| One that did not read | `tone: "error"`, `detail` |
| Read on opening, on another workspace, each 10 s | above |

## Decided by Bryan

`config_ts` is experimental, off by default; Skills is there for everyone. Deleting the Rust section would take Skills from all who have
not turned the flag on. So **built-in sections run without the flag**, which then guards the user's own file and the built-in commands. Skills now
needs the app's bun. A first run of the file that fails, as on a Mac too busy at login, is tried again every 10 s.

## Skills by who loads them

2026-12-31. Bryan: "the Agents - 75 is a little confusing", "un clear why some are greyed out", "a design that could generalize to more
runners", "maybe a 'common' and then 'runners only'". So groups are by who loads a skill, not by whose folder: Common (two or more), then
`<title> only` for each of `runners.list()`. A new runner in `RunnerId` gets its icon and its group with no change to the file. One row
a name; copies of it that are not alike say `differs` and unfold. A link is no longer dim: its hover names it.
