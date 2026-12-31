# Projects, rebuilt on `config.ts`

2026-12-31. Proposed; nothing is built. Bryan: "i think the 'projects' pane (with todos, notes, etc) would be another good candidate to bring over".
What it does today: [reference.md](../../reference.md), "Projects" and "To-dos". What Skills taught: [section.md](section.md).

## The answer

1. **The file says what is there; Rust does it.** `config.builtins.ts` gives the headings, what goes under each and what a row says. The reader, the order,
   writes to notes, Archive, Trash and Undo stay in Rust, which the new-task box, the week's focus and Tasks use with the section closed.
2. **What a row does is data, not a function**: `{ call: "todos.tick", with: [id, true] }`. A press starts no bun, so a tick shows in the next frame.
3. **Two kinds of row Taloplex draws by itself**: a folder's files, and a task. They are live, and a folder is read only once unfolded.
4. **To-dos are built first, dragging last**, all in one section beside today's, which you alone see until it is as good.

## The API

Added to `Row` and to `section`'s options; what is there today keeps its meaning.

```ts
type Row = {
  title: string; key?: string; hover?: string; detail?: string; tone?: "dim" | "error"; runners?: string[]; folded?: boolean;
  icon?: "link" | "web" | "folder" | { emoji: string } | { file: string };   // file: the icon of that name's kind
  open?: string;               // a file; new: an https page, or a folder (a terminal there; one in Repos: its workspace)
  press?: Act;                 // a click or ↵, where `open` does not say it
  check?: boolean;             // a box before the title; true: struck through. A press flips it at once
  facts?: Fact[];              // at the row's end, three at most; `detail` is one with no tone
  actions?: Action[];          // those with an icon show on hover, two at most; all are in its ⋯ and right click
  drag?: Drag;                 // the last step: "Dragging"
  rows?: (Row | Files | TaskRow)[];
};
type Fact = { text?: string; icon?: "pin"; tone?: "warning" | "needs_you" | "error" };

type Files = { files: string };    // a folder's entries, in place: read once on show, unfolding in turn
type TaskRow = { task: number };   // a task, as Tasks has it: its title, its state now, a click goes to it

type Action = { title: string; icon?: "plus" | "file" } & (
  | { press: Act }
  | { input: { hint: string; text?: string; again?: boolean }; then: Typed }   // a line typed in the row first; again: then the next one
  | { choices: Action[] }                                                      // a menu of its own: Priority…
);

type SectionOptions = {
  icon: "book" | "clock" | "folder" | "list" | "robot" | "web";
  rows: () => Promise<(Row | Files | TaskRow)[]>;
  empty?: string;
  actions?: Action[];                                                  // its header's +; rows too, while it is empty
  run?: Record<string, (key: string, typed?: string) => unknown>;      // functions of your own, for `{ run: name }`
  preview?: boolean;                                                   // a built-in shown only with `config_ts` on
};
```

An act is a call of the API by its name, or a function of the section's `run`. Both are checked against the call's own type:

```ts
type Acts = {
  "open.file": [path: string];
  "tasks.new": [how: { project: string }];                    // the new-task box, filled in: it starts nothing
  "todos.tick": [todo: string, done: boolean];
  "todos.add": [words: string];
  "projects.new": [kind: "project" | "area", title: string];
  "projects.set": [path: string, key: "icon" | "due" | "priority" | "link", value: string];   // "": taken out
  "projects.place": [path: string, before: string | null];
  "projects.unpin": [path: string];
  "projects.promote": [idea: string];
  "ideas.new": [];
  "notes.archive": [path: string];                            // with Undo, as today
  "notes.trash": [path: string];                              // asks first, always
  "notes.pick": [];                                           // Change notes folder…
};
type Call<A> = { [K in keyof A]: { call: K; with: Readonly<A[K]> } }[keyof A];
type Act = Call<Acts> | { run: string };
type Typed = Call<{ [K in keyof Acts as Acts[K] extends [...any[], string] ? K : never]: Acts[K] extends [...infer First, string] ? First : never }>
  | { run: string };                                          // what was typed is the last argument
type Drag = { call: "projects.place"; with: [path: string] };

type Todo = { id: string; words: string; done: boolean; under: string | null };
type Project = {
  kind: "project" | "area" | "resource" | "idea";
  path: string; title: string; note: string | null; folder: boolean;
  active: boolean; pinned: boolean; used: number;             // ms
  icon: string | null; priority: 1 | 2 | 3 | null; due: string | null;   // 2027-01-15
  links: { title: string; text: string; kind: "web" | "folder" | "file"; open: string | null }[];   // null: nothing is there
  tasks: { id: number; needsYou: boolean }[];                 // open ones, what needs you first
  unread: string[];                                           // front matter that could not be read
};
declare const todos: { list(): Promise<{ note: string | null; todos: Todo[] }> };
declare const projects: { list(): Promise<Project[]> };       // in Taloplex's order
```

- **A function is found again by name.** `rows` answers in JSON, so a function in a row is lost. `run` is beside `rows`, as a status item's `run` is beside
  its `item`; it gets the row's `key`. It runs as a command does: your press, 60 s, a failure said.
- **After any act the section is read again at once**, not 10 s later.
- **A box flips as it is pressed**, before the note is written. It stays so until a read begun after the write answers. Not written: it flips back, and says why, as today.
- A heading's count leaves out what is ticked.
- **An act that fails while typing keeps the field and the words.**
- `todos.list` gives the open ones and those ticked since the section opened: today's rule, kept by Rust.

## When it is read

As every section, and also **when what it asked Taloplex for has changed**, at most once a second while it is open: Bryan's rule for city layers. A run's calls
are noted, so nothing is declared. A section that asked for `projects.list` or `todos.list` keeps Rust's reader of the notes going, as the open section does today.

Due and age are words the file makes, so they are as old as the last read: 10 s at most.

**The limit.** 2,000 rows is too few: five kinds at 500 are 2,500, before links. It goes to 5,000, measured in step 1. Files and tasks do not count: Taloplex adds them.
(Bryan's notes have 124 entries.)

## Projects on it

Type-checked against the above; about 80 lines in place of some 600 of Rust drawing.

```ts
const DAY = 86_400_000;
function due(date: string, now = new Date()): Fact & { near: boolean } {
  const day = new Date(`${date}T00:00`);
  const left = Math.round((day.getTime() - new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()) / DAY);
  if (left < 0) return { text: `${-left}d late`, tone: "error", near: true };
  if (left < 7) return { text: left ? `due ${day.toLocaleDateString("en", { weekday: "short" })}` : "due today", tone: "needs_you", near: true };
  const year = day.getFullYear() === now.getFullYear();
  return { text: day.toLocaleDateString("en-GB", year ? { day: "numeric", month: "short" } : { month: "short", year: "numeric" }), near: false };
}
const age = (at: number) => {
  const minutes = Math.floor((Date.now() - at) / 60_000);
  return minutes < 1 ? "now" : minutes < 60 ? `${minutes}m` : minutes < 1440 ? `${Math.floor(minutes / 60)}h` : `${Math.floor(minutes / 1440)}d`;
};

const away = (path: string): Action[] => [
  { title: "Archive", press: { call: "notes.archive", with: [path] } },
  { title: "Delete…", press: { call: "notes.trash", with: [path] } },
];
const typed = (path: string, key: "icon" | "due" | "link", title: string, hint: string, text?: string): Action =>
  ({ title, input: { hint, text }, then: { call: "projects.set", with: [path, key] } });

function facts(p: Project): Fact[] {
  const [waiting, date] = [p.tasks.filter((task) => task.needsYou).length, p.due ? due(p.due) : null];
  const near = date?.near ? date : null;
  const last: Fact | null =
    waiting ? { text: `${waiting} need${waiting === 1 ? "s" : ""} you`, tone: "needs_you" }
    : near ? null
    : p.tasks.length ? { text: `${p.tasks.length} open` }
    : (date ?? { text: age(p.used) });
  const priority: Fact | null = p.priority && !(waiting && near) ? { text: `P${p.priority}` } : null;
  return [p.pinned ? { icon: "pin" } satisfies Fact : null, priority, near, last].filter((fact) => fact !== null);
}

function row(p: Project): Row {
  const base: Row = {
    title: p.title, key: p.path, facts: facts(p),
    hover: [p.priority && `priority ${p.priority}`, p.pinned && "pinned", p.due && `due ${p.due}`, p.unread.length && `cannot read ${p.unread.join(", ")}`, p.path].filter(Boolean).join("\n"),
    icon: p.icon ? { emoji: p.icon } : p.folder ? "folder" : { file: p.path },
  };
  if (p.kind === "idea") return { ...base, open: p.path, actions: [{ title: "Promote to project…", press: { call: "projects.promote", with: [p.path] } }, ...away(p.path)] };
  const own = p.kind !== "resource";
  const actions: Action[] = !own ? away(p.path) : [
    { title: "New task in it", icon: "plus", press: { call: "tasks.new", with: [{ project: p.path }] } },
    typed(p.path, "icon", "Icon…", "An emoji", p.icon ?? ""),
    { title: "Priority…", choices: ["1", "2", "3", ""].map((level) => ({ title: level ? `P${level}` : "None", press: { call: "projects.set", with: [p.path, "priority", level] } })) },
    typed(p.path, "due", "Due…", "2027-01-15, fri, tomorrow", p.due ?? ""),
    typed(p.path, "link", "Add link…", "A folder, a file or a page"),
    ...(p.pinned ? [{ title: "Unpin", press: { call: "projects.unpin", with: [p.path] } } as const] : []),
    ...away(p.path),
  ];
  const drag: Drag | undefined = own ? { call: "projects.place", with: [p.path] } : undefined;
  if (!p.folder && !p.tasks.length && !p.links.length) return { ...base, open: p.path, actions, drag };
  const links = p.links.map((link): Row => ({ title: link.title, hover: link.text, icon: link.kind === "file" ? { file: link.text } : link.kind, ...(link.open ? { open: link.open } : { tone: "dim" }) }));
  const inside: Row | Files = p.folder ? { files: p.path } : { title: p.title, open: p.path };
  return { ...base, actions, drag, folded: true, rows: [...links, inside, ...p.tasks.map(({ id }) => ({ task: id }))] };
}

const newTodo: Action = { title: "New to-do", icon: "plus", input: { hint: "To do", again: true }, then: { call: "todos.add", with: [] } };

section("Projects", {
  icon: "folder",
  preview: true,
  empty: "A project keeps a note and its tasks together. An area is one with no end.",
  actions: [
    { title: "New project", input: { hint: "Project name" }, then: { call: "projects.new", with: ["project"] } },
    { title: "New area", input: { hint: "Area name" }, then: { call: "projects.new", with: ["area"] } },
    { title: "New idea", press: { call: "ideas.new", with: [] } },
    newTodo,
    { title: "Change notes folder…", press: { call: "notes.pick", with: [] } },
  ],
  rows: async () => {
    const [{ note, todos: items }, all] = [await todos.list(), await projects.list()];
    const box = (todo: Todo): Row => ({ title: todo.words, key: todo.id, check: todo.done, press: { call: "todos.tick", with: [todo.id, !todo.done] } });
    const under = [...new Set(items.map((todo) => todo.under))].filter((head) => head !== null);
    const list: Row = {
      title: "To do",
      actions: [...(note ? [{ title: "Open its note", icon: "file", press: { call: "open.file", with: [note] } } as const] : []), newTodo],
      rows: [
        ...items.filter((todo) => !todo.under).map(box),
        ...under.map((head) => ({ title: head, folded: /backlog|someday|done/i.test(head), rows: items.filter((todo) => todo.under === head).map(box) })),
      ],
    };
    const group = (title: string, of: Project[], folded = false): Row => ({ title, folded, rows: of.map(row) });
    const kind = (kind: Project["kind"]) => all.filter((p) => p.kind === kind);
    return [
      list,
      group("Active", kind("project").filter((p) => p.active)),
      group("Quiet", kind("project").filter((p) => !p.active), true),
      group("Areas", kind("area")),
      group("Resources", kind("resource"), true),
      group("Ideas", kind("idea")),
    ].filter(({ rows }) => rows?.length);
  },
});
```

## A second use: a section of a person's own

Pull requests that wait for you: a box that hides one, a page on a click, a field, functions of its own. It uses each new piece but files, tasks and dragging.

```ts
type Pull = { url: string; title: string; number: number; isDraft: boolean };

section("Reviews", {
  icon: "web",
  rows: async () => {
    const found: Pull[] = JSON.parse((await shell.cmd("gh search prs --review-requested=@me --state=open --json url,title,number,isDraft")).out);
    const seen = ((await store.get("seen")) ?? {}) as Record<string, string>;
    return found.map((pull): Row => ({
      title: pull.title, key: pull.url, open: pull.url, icon: "web",
      facts: [{ text: `#${pull.number}` }, ...(pull.isDraft ? [{ text: "draft", tone: "warning" } as const] : [])],
      hover: seen[pull.url],
      actions: [{ title: "Note…", icon: "file", input: { hint: "What to look at", text: seen[pull.url] }, then: { run: "note" } }],
    }));
  },
  run: {
    note: async (url, typed = "") => store.set("seen", { ...(((await store.get("seen")) ?? {}) as Record<string, string>), [url]: typed }),
  },
});
```

**And Marks** ([marks.md](marks.md)), if it comes back: rename is an `input`, remove an action, both by `run`; going to one is `press: { call: "place.go", with: [id] }`.
So `go`, `actions` and `input` of `taloplex-api.md`'s "Sketched" are these; `place`, `notice` and a bound key are still to do.

## Dragging

**Recommended: for Projects alone.** `drag` takes one call, `projects.place`; the core has the rule of where a row may land (pinned first, areas among areas), and
the drag there is today. A general one needs each section to say where rows may land, and to answer in the time of a drop; nothing else asks for it.
Marks moved rows by a key, which an action can do.

## Who may

| | |
|---|---|
| A row's `press`, an action, a typed line, a drag | The person's own press alone. A client's does nothing, as today |
| `projects.list`, `todos.list` in `rows` or a command | `config.ts`: it runs as you, and can read those files already |
| The same, for an app | Not yet: once allowed, as they are your titles and words |
| An agent | As today: `projects`, and `todos` only with `agents_todos`. `config.ts` gives it no way round: an agent may write the file, but only you turn it on |
| `notes.trash` | Always asks, whoever's section it is in |

- Titles, paths, words and an act's arguments are never in the state or a bug report. The state has each line's kind, what its press is called, `check`, and where it is drawn.
- An act goes through the same `Action` as today's click, with today's refusals: unsaved text, a line that changed, a running task.

## Shared with other work

| Piece | Who | |
|---|---|---|
| `open` that takes an `https` page | #1989 (status items) | The same word and check; rows use it once it lands |
| Acts with `run` | #1979, step 5 | This is the first of it. `{ call }` or `{ run }` should be what a status item takes too |
| `actions` of a city layer: `{ title: function }` | #1981 and what follows | The same word, another shape. A layer's could take a list of `Action` as well, later |
| Read again as an answer changes | the layers' plan, for Tour | Whichever needs it first builds it for both |
| `tasks.list` | #1979, step 4 | Not needed here: `projects.list` has each one's open tasks, by id |
| What Runs… | #2005 | `run` functions are listed there |

## Steps

Each is a pull request that ships alone. The new section is titled "Projects (config.ts)" and has `preview`, so it shows only with `config_ts` on, until step 7.

1. **To-dos, shown**: `todos.list`, `check`, `facts`, `preview`, read again on a change. → core tests; a picture beside today's; time from a change to its row.
2. **Ticked and added**: `press`, `actions`, `input`, `run`; `todos.tick`, `todos.add`. → e2e: a tick is drawn in the next frame, with bun held back; one that cannot be
   written flips back; a client's click does nothing.
3. **Projects, shown**: `projects.list`, `Files`, `TaskRow`, icons, folder and page links, 5,000 rows. → e2e; first rows and a full list timed against today's.
4. **What a project's row does**: the other calls, ⋯ and right click, `choices`.
5. **Adding**: the header's +, the empty section, and New Project and New To-Do in ⌘P.
6. **Dragging.**
7. **Today's drawing goes**, once each line of the reference holds, in pictures side by side, and Bryan says yes. `projects_bar`, its e2e tests and `scripts/shots/projects*` move with it.

What is not the same after step 7, unless Bryan says otherwise:

- The empty section also offers New area and Change notes folder… by those names (today: four rows, "Jot an idea", "Use my notes folder…").
- If bun does not run, the last rows stay up with a red line over them; at a first start there are none. Notes, tasks and the new-task box go on.
- A change on disk shows up to a bun run later (about 60 ms) than today.

## Questions for Bryan

1. **This API?** Mostly: acts as data with a name, and the two kinds of row Taloplex draws.
2. **To-dos first, inside the new section?** Recommended. They need a box, a field and headings, and prove the tick. Not as a section of their own: that would change today's rail.
3. **Dragging for Projects alone?** Recommended, as above. The other choice is Pin and Unpin in the menu, with no drag.
