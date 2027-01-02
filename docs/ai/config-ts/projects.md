# Projects as an extension, and tags anyone can contribute

2026-12-31. Proposed; nothing is built. The second version: the first kept the notes, their order, Archive and Trash in Rust.

Bryan: "i'd like for the config.ts / extension to handle archive, trash, and the order - the main thing that should be baked in is the 'projects' primitive for
tagging, and this pane can contribute projects"; "like todos dont need to belong in core at all"; "a project provider could contribute some extra context when
tagged"; "maybe that could just be generalized further to a tag provider"; "what we might want is for an extension like this project/to-do provider to be able to
provide mcp tools to agents".

What the section does today: [reference.md](../../reference.md), "Projects" and "To-dos". What Skills taught: [section.md](section.md).

## The answer

| Taloplex keeps | The extension has (`config.builtins.ts`) |
|---|---|
| **Tags**: `#name` on a task, its place in the new-task box, Tasks by project, the week's focus | **Where the names come from**: the notes folder, read by the file |
| What an agent is told, and that it is marked as data | **What is said** of a tagged project |
| Rows, keys, folding, fields, menus, drags, drawn | Which rows, their order, pins, priority, due dates |
| Giving agents the tools, and a card for what one offers | **Tools of its own for agents**: `todos` |
| Moving and writing a file safely: never over unsaved text | Archive, Trash, new projects, front matter, to-dos |

So Rust knows no notes, no to-dos, no archive. About 5,300 lines go (with their tests); what comes is general.

**To-dos: agreed, none in core.** Two things outside the section use them, and need a way in: Ask ("remind me to …") and agents. See "Tools" and "To-dos".

## 1. A tag provider

```ts
type Tag = {
  name: string;                     // what follows the mark: `offline-sync`
  title?: string;                   // `Offline sync`
  kind?: string;                    // a word for people and agents: "project", "area", "ticket"
  folder?: string;                  // its own: a task with no repository works there; with a note alone, in the note's
  note?: string;                    // the file an agent is pointed to
  links?: { text: string; open: string }[];   // as written, and where it is; the first that is a repository in Repos is where a task starts
  about?: Record<string, string>;   // given to an agent that asks for the projects: { due: "2027-01-15" }
};

declare function tags(title: string, how: {
  mark: "#" | "^";
  list: () => Tag[] | Promise<Tag[]>;                                              // in the order they are offered
  context?: (tag: Tag) => string | null | Promise<string | null>;                  // as a task with it starts
  every?: string;                                                                  // `5m`, for a list from the network; 10 s if left out
}): void;
```

**One provider, two marks**, as the marks mean different things to Taloplex:

| | `#` | `^` |
|---|---|---|
| Means | what the task is part of | something it points at |
| A task has | one | up to 20 |
| Taloplex does with it | groups Tasks, the week's focus, a place to work, counts open tasks | keeps it, and gives its context |
| A name nobody lists | is a new project, as today | stays in the title |
| e.g. | the notes' projects, Linear's | Jira tickets, a customer, past conversations |

- **Not `@`, `>`, `$` or `%`**: those choose what runs and where. Nor a mark of its own: a typed `!word` would change its meaning as a file is turned on.
- Two providers may share a mark. Of two of one name the first has it, as today; what is open (a tab, a pane) comes before any.
- **A `^` is kept with who gave it.** A tab's `^MST-1234` whose tab has closed since never becomes Jira's: only the provider it was taken from gives its context.
- **Tickets become useful**: today a `^` is stored and nothing reads it. `context` is what it lacked.
- **Only a name its list gives now** has its `context` run: a task's file may be shared, and `context` may put the name in a
  command line. Any other `^` is told by name alone.
- **Late or failed**, a card says so, as well as the context dot.

**Context.** Run once, as the task starts, 5 s at most.

- Its text (8,000 characters at most) goes into the first message, fenced and named as data from that provider, never as the person's words: a ticket may quote anyone.
- The dot that lists what Taloplex added to a message lists it. Late or failed, the task starts without it, and the dot says so.
- None for a routine's run, a draft or a task on another machine, as today.
- An agent gets today's one line, where the note is, with a `context` or without.

**When `list` runs.** At the start, then every 10 s while names show (the box, Tasks, the focus editor, a section that asks), and after a run of its section.
The last answer is kept in Taloplex's folder: at the next start names are there at once, and if bun fails they stay. It is dropped as the
file, or a setting the list asked for (`notes_dir`), changes: another folder's `#sync` is another project. As a list runs by itself, one that a save adds waits for a click, as a
status item does.

Names, titles and folders are never in the state, and a client's line is not offered them, as today.

## 2. What a section's rows need

```ts
type Row = {
  title: string; key?: string; hover?: string; detail?: string; tone?: "dim" | "error"; runners?: string[]; folded?: boolean;   // as today
  icon?: "link" | "web" | "folder" | "robot" | { emoji: string } | { file: string };   // file: the icon of that name's kind
  open?: string;              // a file; new: a page, or a folder (a terminal; one in Repos: its workspace)
  edit?: boolean;             // with `open`: to write on, saving itself, as an idea's page
  press?: Act;                // a click or ↵, where `open` does not say it
  check?: boolean;            // a box before the title; a press flips it at once
  facts?: Fact[];             // at the row's end, three at most
  actions?: Action[];         // two with an icon show on hover; all are in its ⋯ and right click
  place?: string;             // rows of one `place` can be dragged among each other
  rows?: Item[] | "later";    // later: it unfolds, and `rows` is run again with its key in `unfolded`
  count?: number;             // a heading's, if not how many rows it has
};
type Item = Row | { task: number };   // a task, drawn by Taloplex: its title, its state now, a click goes to it
type Fact = { text?: string; icon?: "pin"; tone?: "warning" | "needs_you" | "error" };
type Act =
  | { run: string; with?: Json[] }                                       // a function in the section's `run`
  | { call: "tasks.new"; with: [{ project: string }] }                   // the new-task box, filled in: it starts nothing
  | { call: "settings.pickFolder"; with: [key: "notes_dir"] };
type Action = { title: string; icon?: "plus" | "file" } & (
  | { press: Act; asks?: { title: string; detail?: string; yes: string } }                 // a question first, ⌘↵
  | { press: Act; input: { hint: string; text?: string; again?: boolean } }                // a line typed in the row first; again: then another
  | { choices: Action[] }
);
declare function section(title: string, how: {
  icon: "book" | "clock" | "folder" | "list" | "robot" | "web";
  rows: (now: { unfolded: string[] }) => Item[] | Promise<Item[]>;
  empty?: string;
  actions?: Action[];                                   // its header's +; rows too, while it is empty
  run?: Record<string, (...given: any[]) => unknown>;   // given `with`, then what Taloplex adds: below
}): void;
```

| A press on | Adds, after `with` |
|---|---|
| a box | whether it is now ticked |
| an `input` | the line typed |
| a drag's end (`run.placed`) | the row's key, and the key it is now before, or null |

- **What is seen comes first, the work after.** A box flips and a dragged row moves in that frame; then `run`. A run took 53 ms at the median, 104 at most ([marks.md](marks.md)).
  It fails: the row goes back, and a notice says why. An `input` keeps the field and the words.
- **A row whose box you ticked stays, struck through, until the section closes**, though the next read leaves it out: another click unticks it. Taloplex keeps it, not the file.
- **One at a time, in order**, for a section. Two quick clicks on a box are two runs, each told its own state.
- 3,000 rows at most, for 2,000: what is folded, a heading too, is `later`, so all five kinds at 500 fit unfolded.
- **Read again at once** after a run, and when what it asked Taloplex for changes, at most once a second: Bryan's rule for city layers.
- A row's fold goes by its own `key` where it has one, so a project that moves from Quiet to Active stays open.
- `run` acts as a script does (`Origin::Script`), with the person's press behind it. A client's click does nothing, as today.

## 3. Files, safely

The file can use bun's own calls. These know what bun cannot: what you have open and not saved.

```ts
type In = { in: string };   // the folder it must be in, with no link on the way from there
declare const files: {
  /** Fails if its text is no longer `was` (null: it must not exist), or it has unsaved text. Never half written. Makes the folder. */
  write(path: string, text: string, how: In & { was: string | null }): Promise<void>;
  /** Never over one there; makes the folder. Panes that show it follow. */
  move(from: string, to: string, how: In): Promise<void>;
  trash(path: string, how: In): Promise<void>;
};
declare const projects: {
  /** Each `#` name there is, listed or only on a task, with its open tasks, what needs you first. */
  list(): Promise<{ name: string; listed: boolean; focused: boolean; tasks: { id: number; needsYou: boolean }[] }[]>;
};
declare const settings: { get(key: "notes_dir" | "todo_note"): Promise<string | null> };
declare function notice(text: string, how?: { undo?: Act }): Promise<void>;
```

- `files` and `notice` answer only in what you pressed.
- `open.file(path, { edit: true })` opens it to write on, as a row's `edit`.
- **`move` and `trash` refuse while an agent is at work there**, one that waits for you too: on a task whose `#` has that path as its note, or in its folder. Taloplex looks as it moves, so
  no task can start between a look and the move, and no file has to remember to ask.
- Another program that writes in the same instant can still lose its change, as today: `was` is read again just before the write, but no lock is taken.

## 4. Tools for agents

An extension gives agents a tool, beside Taloplex's own on the same MCP server. By the rule of [#1979](https://github.com/bryan-uipath/taloplex/pull/1979) it **reads or offers, and never acts**: an agent's call is no press of yours.

```ts
type Field = { says: string; optional?: boolean };   // an argument the agent fills in: one plain line, 500 characters; more kinds as one needs them
type Input = Record<string, string>;
type Offer = { title: string; text?: string; choices: { id: string; title: string }[] };   // 1 to 8; the first is the main button

declare function tool(name: string, how: { says: string; input?: Record<string, Field> } & (   // says: what an agent reads of it, 300 characters
  | { offer?: never; onChoose?: never; read: (input: Input) => Json | Promise<Json> }         // answered at once, 5 s at most
  | {
      read?: never;
      offer: (input: Input) => Offer | Promise<Offer>;                                         // a card in its conversation; the agent hears "pending"
      onChoose: (choice: string, input: Input) => unknown;                                     // your press of one, with what the agent gave
    }
)): void;
```

- **What an agent passes is checked before the file sees it**: each `input` one line of plain text, as a suggested to-do is today, or the call is refused. So
  `Call Ana\n## Decisions` never reaches a note. What a card says is made one line likewise.
- **A tool reads or offers, never both**: one with both, or with half of `offer`, is no tool, and the save says so. `offer` only says what the card shows; `onChoose` does it, perhaps an hour later, so Taloplex keeps the agent's input for it.
- **A card is of the text that made it.** Once another text of `config.ts` is on, or you take the tool back, its buttons go and the agent hears so: a press never runs code the card did not speak of.
- **Choices** are 1 to 8, each with an id of its own, or the offer fails. A press counts once.
- **Dismiss is Taloplex's**, on every card, and runs nothing. Over three choices are a list. One is picked, not several.
- **The agent hears how it went** at its next turn, by the number that "pending" gave it: what `onChoose` returned, that it failed, or "dismissed".
- For a question whose answer is all an agent needs, there is `task_decision`.
- **Off until you let agents have it**, each by name, ours too: its answer goes to that agent's model. `agents_todos` becomes the yes for `todos` and `todo_suggest`. A tool that a save adds waits for a click.
- In `read` and `offer`, `files`, `notice` and `open.file` are refused (reading is bun's own); `onChoose` has them, as it is your press. What a file does by `shell.cmd` Taloplex cannot stop.
- The answer is marked as data, never instructions, and is 64 KB at most: over it the call fails and says so. The card is Taloplex's, says which extension it is from; one waits per task, a second
  refused until you answered (today's takes the first one's place), and an agent has so many an hour, as a suggested to-do today.
- A task's own agent alone may call one, known by the task's pass as for our tools (what it starts has the pass too): no other client, no routine's run, none on another machine.
- One list, made as a session starts, says which tools it has: what the MCP server offers, and what Claude and Codex may call unasked, both come of it. A yes taken back counts at the next call.
- A name of Taloplex's own is refused, but for `todos`: from step 5, a session that starts with the extension's let has it in place of ours. 8 at most.

## Projects on it

Checked against the types above, and run on a made-up notes folder. Left out here: links, setting an icon, a priority or a date, Promote, new areas.

```ts
const HOME = process.env.OTTOSPACE_HOME!;
const PINS = `${HOME}/projects.json`;                         // the file there is today: your pins stay
const DAY = 86_400_000;
const read = (path: string) => (existsSync(path) && lstatSync(path).isFile() ? readFileSync(path, "utf8") : null);
const pins = (): string[] => JSON.parse(read(PINS) ?? "{}").placed ?? [];
const notes = async () => (await settings.get("notes_dir"))!;

type Entry = { path: string; name: string; folder: boolean; note: string | null; title: string; changed: number; front: Record<string, string> };

/** What is in one of the notes' folders: each folder, and each `.md` alone. */
function entries(dir: string): Entry[] {
  if (!existsSync(dir)) return [];
  const found = readdirSync(dir, { withFileTypes: true }).filter((e) => !e.name.startsWith(".") && (e.isDirectory() || (e.isFile() && e.name.endsWith(".md"))));
  const plain = (path: string) => existsSync(path) && lstatSync(path).isFile();   // no link: it could lead anywhere
  return found.slice(0, 500).map((e): Entry => {
    const path = `${dir}/${e.name}`;
    const note = e.isFile() ? path : (["README.md", "index.md"].map((name) => `${path}/${name}`).find(plain) ?? null);
    const text = (note && read(note)) || "";
    const [, head = ""] = /^---\n([\s\S]*?)\n---/.exec(text) ?? [];
    const front = Object.fromEntries([...head.matchAll(/^(\w+):[ \t]*([^#\n]*?)[ \t]*(?:#.*)?$/gm)].map(([, key, value]) => [key, value]));
    const name = e.name.replace(/\.md$/, "");
    return { path, name, folder: e.isDirectory(), note, title: /^#{1,6} (.+)$/m.exec(text)?.[1] ?? name, changed: statSync(note ?? path).mtimeMs, front };
  });
}

/** Pinned first, as you placed them; then priority, due date, title. */
function ordered(all: Entry[]): Entry[] {
  const placed = pins();
  const rank = ({ path, front, title }: Entry) => [placed.includes(path) ? placed.indexOf(path) : 1e6, Number(front.priority) || 9, front.due || "9999", title.toLowerCase()] as const;
  const less = (a: readonly (string | number)[], b: readonly (string | number)[]) => { const at = a.findIndex((value, i) => value !== b[i]); return at < 0 ? 0 : a[at] < b[at] ? -1 : 1; };
  return [...all].sort((a, b) => less(rank(a), rank(b)));
}

tags("Projects", {
  mark: "#",
  list: async () => {
    const dir = await notes();
    const of = (kind: string, folder: string) => ordered(entries(`${dir}/${folder}`)).map(({ name, title, path, folder, note, front }): Tag => ({
      name, title, kind, folder: folder ? path : undefined, note: note ?? undefined,
      about: Object.fromEntries(Object.entries(front).filter(([key]) => key === "priority" || key === "due")),
    }));
    return [...of("project", "projects"), ...of("area", "areas")];
  },
});

function due(date: string): Fact & { near: boolean } {
  const [day, now] = [new Date(`${date}T00:00`), new Date()];
  const left = Math.round((day.getTime() - new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()) / DAY);
  if (left < 0) return { text: `${-left}d late`, tone: "error", near: true };
  if (left < 7) return { text: left ? `due ${day.toLocaleDateString("en", { weekday: "short" })}` : "due today", tone: "needs_you", near: true };
  return { text: day.toLocaleDateString("en-GB", day.getFullYear() === now.getFullYear() ? { day: "numeric", month: "short" } : { month: "short", year: "numeric" }), near: false };
}

/** The to-do note: today's, by `todo_note`. */
async function todoNote(): Promise<string> {
  const now = new Date();
  const thursday = new Date(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()));
  thursday.setUTCDate(thursday.getUTCDate() + 4 - (thursday.getUTCDay() || 7));
  const week = Math.ceil(((thursday.getTime() - Date.UTC(thursday.getUTCFullYear(), 0, 1)) / DAY + 1) / 7);
  const pattern = (await settings.get("todo_note")) ?? "todo.md";
  if (!pattern.endsWith(".md") || pattern.split("/").some((part) => !part || part.startsWith("."))) throw new Error("todo_note is a Markdown file inside your notes folder");
  const date = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  const year = pattern.includes("{week}") ? thursday.getUTCFullYear() : now.getFullYear();
  const [dir, name] = [await notes(), pattern.replace("{year}", `${year}`).replace("{week}", String(week).padStart(2, "0")).replace("{date}", date)];
  // A link on the way could lead out of the notes.
  if (existsSync(`${dir}/${name}`) && realpathSync(`${dir}/${name}`) !== `${realpathSync(dir)}/${name}`) throw new Error("todo_note is a link");
  return `${dir}/${name}`;
}

type Todo = { line: number; words: string; done: boolean; under: string; key: string; alike: number };
function todosIn(text: string): Todo[] {
  let [under, code] = ["", ""];   // code: the fence it is in
  const front = /^---\n[\s\S]*?\n---[ \t]*(?=\n|$)/.exec(text)?.[0].split("\n").length ?? 0;
  const seen = new Map<string, number>();
  const all = text.split("\n").flatMap((line, at) => {
    if (at < front) return [];
    const [, fence = "", rest = ""] = /^\s*(`{3,}|~{3,})(.*)$/.exec(line) ?? [];
    if (!code) code = fence;
    else if (fence.startsWith(code) && !rest.trim()) code = "";
    if (fence) return [];
    const head = !code && /^#{1,6} (.+)$/.exec(line);
    if (head) under = /^to-?\s?dos?$/i.test(head[1].trim()) ? "" : head[1].trim();
    const box = !code && /^\s*(?:[-*+]|\d{1,9}[.)])\s+\[([ xX])\]\s+(.+)$/.exec(line);
    if (!box) return [];
    const same = `${under}\n${box[2]}`;
    seen.set(same, (seen.get(same) ?? 0) + 1);
    return [{ line: at, words: box[2].trim(), done: box[1] !== " ", under, key: `${same}\n${seen.get(same)}` }];
  });
  return all.map((todo) => ({ ...todo, alike: all.filter(({ words, under }) => words === todo.words && under === todo.under).length }));
}

async function addTodo(words: string): Promise<void> {
  const note = await todoNote();
  const was = read(note);
  const lines = (was ?? "").split("\n");
  const head = lines.findIndex((line) => /^#{1,6} to-?\s?dos?\s*$/i.test(line));
  const next = head < 0 ? -1 : lines.findIndex((line, at) => at > head && /^#{1,6} /.test(line));
  let end = next < 0 ? lines.length : next;
  while (end > 0 && !lines[end - 1].trim()) end--;
  lines.splice(end, 0, ...(head < 0 ? [...(end ? [""] : []), "## To do", ""] : end === head + 1 ? [""] : []), `- [ ] ${words}`);
  const text = `${lines.join("\n").trimEnd()}\n`;
  if (todosIn(text).length !== todosIn(was ?? "").length + 1) throw new Error("it would be in a code block left open");
  await files.write(note, text, { was, in: await notes() });
}

const newTodo: Action = { title: "New to-do", icon: "plus", press: { run: "todo" }, input: { hint: "To do", again: true } };

section("Projects", {
  icon: "folder",
  empty: "A project keeps a note and its tasks together. An area is one with no end.",
  actions: [
    { title: "New project", press: { run: "create", with: ["projects"] }, input: { hint: "Project name" } },
    newTodo,
    { title: "Change notes folder…", press: { call: "settings.pickFolder", with: ["notes_dir"] } },
  ],
  rows: async ({ unfolded }) => {
    const [dir, known, note] = [await notes(), await projects.list(), await todoNote()];
    const away = ({ path, title }: { path: string; title: string }, open = 0): Action[] => [
      { title: "Archive", press: { run: "archive", with: [path] } },
      { title: "Delete…", press: { run: "trash", with: [path] }, asks: { title: `Delete ${title}?`, detail: open ? `${open} open tasks keep its name.` : undefined, yes: "Move to Trash" } },
    ];
    // A folder's files, read only once it is unfolded; so are the folders in it.
    const inside = (folder: string): Row[] => !existsSync(folder) ? [] : readdirSync(folder, { withFileTypes: true }).filter((e) => !e.name.startsWith(".") && (e.isFile() || e.isDirectory())).slice(0, 500)
      .sort((a, b) => Number(b.name === "README.md") - Number(a.name === "README.md") || Number(b.isDirectory()) - Number(a.isDirectory()) || a.name.localeCompare(b.name, "en", { numeric: true }))
      .map((e): Row => {
        const path = `${folder}/${e.name}`;
        const base: Row = { title: e.name, key: path, actions: away({ path, title: e.name }) };
        if (!e.isDirectory()) return { ...base, icon: { file: e.name }, open: path };
        return { ...base, icon: e.name === "ai" ? "robot" : "folder", folded: true, rows: unfolded.includes(path) ? inside(path) : "later" };
      });
    const tasksOf = (p: Entry) => known.find(({ name }) => name.toLowerCase() === p.name.toLowerCase());
    const row = (p: Entry): Row => {
      const [tasks, date] = [tasksOf(p)?.tasks ?? [], p.front.due ? due(p.front.due) : null];
      const waiting = tasks.filter((task) => task.needsYou).length;
      const last: Fact | null =
        waiting ? { text: `${waiting} need${waiting === 1 ? "s" : ""} you`, tone: "needs_you" }
        : date?.near ? null
        : tasks.length ? { text: `${tasks.length} open` }
        : (date ?? { text: `${Math.floor((Date.now() - p.changed) / DAY)}d` });
      const pinned = pins().includes(p.path);
      return {
        title: p.title, key: p.path, hover: p.path, place: "projects",
        icon: p.front.icon ? { emoji: p.front.icon } : p.folder ? "folder" : { file: p.path },
        facts: [pinned && { icon: "pin" as const }, p.front.priority && !(waiting && date?.near) && { text: `P${p.front.priority}` }, date?.near && date, last].filter((fact) => !!fact),
        actions: [
          { title: "New task in it", icon: "plus", press: { call: "tasks.new", with: [{ project: p.name }] } },
          ...(pinned ? [{ title: "Unpin", press: { run: "unpin", with: [p.path] } }] : []),
          ...away(p, tasks.length),
        ],
        ...(p.folder || tasks.length
          ? { folded: true, rows: unfolded.includes(p.path) ? [...(p.folder ? inside(p.path) : [{ title: p.name, open: p.path }]), ...tasks.map(({ id }) => ({ task: id }))] : "later" }
          : { open: p.path }),
      };
    };
    const active = (p: Entry) => pins().includes(p.path) || !!p.front.priority || !!p.front.due || Date.now() - p.changed < 30 * DAY || !!tasksOf(p)?.focused || !!tasksOf(p)?.tasks.length;
    const box = (todo: Todo): Row => ({ title: todo.words, key: todo.key, check: todo.done, press: { run: "tick", with: [note, todo.key, todo.alike] } });
    const open = todosIn(read(note) ?? "").filter(({ done }) => !done);
    const { "": plain = [], ...heads } = Object.groupBy(open, ({ under }) => under);
    const all = ordered(entries(`${dir}/projects`));
    const group = (title: string, rows: Item[] | "later", more: Partial<Row> = {}): Row => ({ title, key: title, rows, count: rows.length, ...more });
    const closed = (title: string, rows: Item[]): Row => group(title, unfolded.includes(title) || !rows.length ? rows : "later", { folded: true, count: rows.length });
    return [
      group("To do", [
        ...plain.map(box),
        ...Object.entries(heads).map(([head, those = []]) => group(head, those.map(box), { folded: /backlog|someday|done/i.test(head) })),
      ], { count: open.length, actions: [{ title: "Open its note", icon: "file", press: { run: "openNote" } }, newTodo] }),
      group("Active", all.filter(active).map(row)),
      closed("Quiet", all.filter((p) => !active(p)).map(row)),
      group("Areas", ordered(entries(`${dir}/areas`)).map(row)),
      closed("Resources", inside(`${dir}/resources`)),
    ].filter(({ rows }) => rows?.length);
  },
  run: {
    // In the note it was drawn from, though today's is another by now; not if one of the same words came or went since.
    tick: async (note: string, key: string, alike: number, done: boolean) => {
      const was = read(note) ?? "";
      const todo = todosIn(was).find((todo) => todo.key === key && todo.alike === alike);
      if (!todo) throw new Error("that line of your to-do note has changed");
      const lines = was.split("\n");
      lines[todo.line] = lines[todo.line].replace(/\[[ xX]\]/, done ? "[x]" : "[ ]");
      await files.write(note, lines.join("\n"), { was, in: await notes() });
    },
    todo: addTodo,
    openNote: async () => open.file(await todoNote()),
    create: async (kind: "projects" | "areas", title: string) => {
      const name = title.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "");
      if (!/^\p{L}/u.test(name)) throw new Error("Start the name with a letter: tasks use it as a tag");
      if ((await projects.list()).some((p) => p.name.toLowerCase() === name && p.listed)) throw new Error("There is a project or area of that name");
      const note = `${await notes()}/${kind}/${name}/README.md`;
      await files.write(note, `# ${title}\n\n`, { was: null, in: await notes() });
      await open.file(note, { edit: true });
    },
    archive: async (path: string) => {
      const to = path.replace(await notes(), `${await notes()}/archives`);
      const [, stem, end] = /^(.*?)(\.[^./]+)?$/.exec(to)!;
      const free = ["", ...Array.from({ length: 98 }, (_, n) => `-${n + 2}`)].map((n) => `${stem}${n}${end ?? ""}`).find((at) => !existsSync(at))!;
      await files.move(path, free, { in: await notes() });
      await notice("Archived", { undo: { run: "move", with: [free, path] } });
    },
    move: async (from: string, to: string) => files.move(from, to, { in: await notes() }),
    trash: async (path: string) => files.trash(path, { in: await notes() }),
    unpin: (path: string) => place(pins().filter((pin) => pin !== path)),
    placed: async (path: string, before: string | null) => {
      const rest = pins().filter((pin) => pin !== path);
      const at = before ? rest.indexOf(before) : -1;
      await place(at < 0 ? [...rest, path] : rest.toSpliced(at, 0, path));
    },
  },
});

tool("todos", {
  says: "The user's open to-dos.",
  read: async () => {
    const open = todosIn(read(await todoNote()) ?? "").filter(({ done }) => !done).map(({ words, under }) => ({ text: words.slice(0, 300), under: under.slice(0, 100) }));
    return { open: open.slice(0, 100), more: Math.max(0, open.length - 100) };
  },
});

tool("todo_suggest", {
  says: "Suggest a to-do: only what the user must do. They add it or not.",
  input: { words: { says: "the to-do, one line" }, why: { says: "one line for the user" } },
  offer: ({ words, why }) => ({ title: `Add to-do: ${words}`, text: why, choices: [{ id: "add", title: "Add to-do" }] }),
  onChoose: (_, { words }) => addTodo(words),
});

async function place(placed: string[]): Promise<void> {
  const was = read(PINS);
  await files.write(PINS, JSON.stringify({ version: 1, used: [], ...JSON.parse(was ?? "{}"), placed }), { was, in: HOME });
}
```

## A second provider: tickets

```ts
type Issue = { key: string; summary: string; status: string; text: string };
const jira = async (jql: string): Promise<Issue[]> => JSON.parse((await shell.cmd(`my-jira search --json ${JSON.stringify(jql)}`)).out);

tags("Tickets", {
  mark: "^",
  every: "5m",
  list: async () => (await jira("assignee = currentUser() AND statusCategory != Done")).map(({ key, summary }) => ({ name: key, title: summary, kind: "ticket" })),
  context: async ({ name }) => {
    const [ticket] = await jira(`key = ${name}`);
    return ticket ? `${ticket.key}: ${ticket.summary} (${ticket.status})\n\n${ticket.text}` : null;
  },
});
```

```ts
tool("ticket", {
  says: "A Jira ticket by its key: summary, status, text.",
  input: { key: { says: "e.g. MST-1234" } },
  read: async ({ key }) => (/^[A-Z]+-\d+$/.test(key) ? await jira(`key = ${key}`) : []),
});
```

`fix the export ^MST-1234 >canvas-app` then starts an agent that has read the ticket. It is the `reference(name, { find, read })` that [marks.md](marks.md) speaks of, under one name.

## To-dos

None in Rust: the note's format, today's note, ticking and adding are the functions above. What reaches them from outside:

- **Ask** ("remind me to …") writes one today. A command may say it hears that: `command("New to-do", add, { hears: "reminder" })`. Ask still finds the words; the command
  gets them. Without one, Ask offers a task.
- **Agents** read open ones and suggest one by the `todos` tool, today built in: it becomes the extension's `todos` and `todo_suggest` ("Tools").
- **⌘I and ideas** stay in Rust for now, though the section can list them: what you type right after ⌘I must land on the page, and a run of bun is too late for the first keys.

## Steps

Each is a pull request that ships alone. Until step 8 the new section is "Projects (config.ts)", shown only with `config_ts` on, and today's stays.

1. **`tags` for `#`, `list` alone**, beside today's reader. → core tests: the box, Tasks, focus and what agents are told are the same from either; names there at a start with no bun.
2. **`context`, and `^`**. → an e2e test: a made-up ticket's text is in the first message, fenced; one that hangs starts the task 5 s later without it, and says so.
3. **Rows that show**: `check`, `facts`, icons, `later`, a task's row, `projects.list`. → pictures beside today's; an unfold timed.
4. (Built in two: `press`, `run`, a box, `files.write`, and `open` of a folder, a full path that ends in `/`, or a page; then `actions`, `input`, `tasks.new` and new to-dos, projects, notes and folders; then Archive and Trash.) **Rows that act**: `press`, `run`, `actions`, `input`, `asks`, `files`, `notice` with Undo. To-dos whole, then new projects, Archive, Trash. → e2e with bun held back: a tick is drawn in the next frame;
   a file with unsaved text is not moved.
5. **`tool`**, and `todos` on it. → e2e: a made-up agent calls it; refused until let; its offer adds a line on your press alone, and it hears which. Also: words of two lines are refused, and a card of an older text runs nothing. Taloplex's own `todos` stays for who has not let the extension's, and goes with step 8.
6. **Dragging** by `place`. From here two sections write `projects.json`, so today's reads it again before it writes.
7. **The rest of today's rows**: links, Icon…, Priority…, Due…, Promote; `hears` for Ask.
8. **Rust's goes**, once each line of the reference holds, in pictures side by side, and Bryan says yes.

A file of its own for it (`builtins/projects.ts`) comes with step 3: `config.builtins.ts` is one file today, and this is as long as all of it.

## What is not as today

- An unfolded folder shows after a run of bun, some 50 to 100 ms, not in the next frame.
- The notes' folders are made with the first file in each, not at the first start; the default folder is no git repository until you make it one.
- A task of a project that is one file works in that file's folder, not at the top of the notes.
- A row's age is its last change; opening one here no longer counts.
- A row dropped below the pinned ones becomes the last pinned one after the read, not under the pointer.
- If bun does not run, names, tags and the last rows stay; nothing can be ticked, added or archived until it does.
- A tick, once pressed, is written some 50 to 100 ms later. A quit waits for it.

## Shared with other work

- **#1981 and what follows (city layers)** has `actions: { title: function }`. The same word, another shape: agree before either is on `main`.
- **#1979, step 5 (acts)**: `{ run, with }` is the first of it, and what a status item (#1989) should take too. Its `tasks.list` is not needed here.
- **#1989's rule**, that what a save adds and runs by itself waits for a click, is what `tags` needs.

## Decided by Bryan (2026-12-31)

1. `#` and `^`, by one `tags` call.
2. A provider's text goes into the first message: "that's the main benefit of the provider".
3. The built-in `todos` tool goes, but agents keep it: an extension can provide tools, each to read or to offer some choices.
