// Your to-dos, projects, areas and resources, read from your notes folder. You tick, add and open here; to pin or
// archive, use Projects, which it is to take the place of.
import { closeSync, lstatSync, mkdirSync, openSync, readFileSync, readSync, readdirSync, realpathSync } from "node:fs";
import { createHash } from "node:crypto";
import { homedir } from "node:os";
import { dirname, resolve } from "node:path";
import { type Entry, type Fact, type Row, type RowAction, type TaskGroup, files, open, projects, section, settings, shell, tasks } from "taloplex";

const DAY = 86_400_000;
const NOTE_BYTES = 256 * 1024;
const short = (path: string) => (path.startsWith(`${homedir()}/`) ? `~${path.slice(homedir().length)}` : path);

const less = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** Names as Taloplex lists them: case aside, `2` before `10`. */
function names(a: string, b: string): number {
  const [x, y] = [a, b].map((name) => name.toLowerCase().split(/([0-9]+)/));
  for (let at = 0; at < Math.min(x.length, y.length); at++) {
    // Every second part is a number, of any length.
    const [p, q] = at % 2 ? [x[at], y[at]].map((digits) => digits.replace(/^0+/, "")) : [x[at], y[at]];
    const found = (at % 2 && p.length - q.length) || less(p, q);
    if (found) return found;
  }
  return x.length - y.length || less(a, b);
}

/** What `path` is itself, links not followed; null: it is not there. */
const stat = (path: string) => lstatSync(path, { throwIfNoEntry: false }) ?? null;

/** What `read` gives; `none` for what cannot be read: one folder no one may open fails no other. */
function tried<T>(read: () => T, none: T): T {
  try { return read(); } catch { return none; }
}

/** What a folder holds, past links and hidden names, of its first `most`. */
const held = (dir: string, most: number) =>
  tried(() => readdirSync(dir, { withFileTypes: true }), [])
    .slice(0, most)
    .filter((e) => !e.name.startsWith(".") && !/\p{Cc}/u.test(e.name) && (e.isFile() || e.isDirectory()));

/** A note's start: a long log keeps its title and front matter. */
function start(path: string): string {
  const [file, bytes] = [openSync(path, "r"), Buffer.alloc(NOTE_BYTES)];
  try {
    return bytes.toString("utf8", 0, readSync(file, bytes, 0, NOTE_BYTES, 0));
  } finally {
    closeSync(file);
  }
}

/** A text's lines past its front matter and outside code blocks, each with its number from 0, and the front matter's own. */
function parts(text: string): { front: string[]; lines: [number, string][] } {
  const all = text.split(/\r?\n/);
  const end = all[0].trimEnd() === "---" ? all.findIndex((line, at) => at > 0 && line.trimEnd() === "---") : -1;
  let fence = "";
  const lines = [...all.entries()].slice(end + 1).filter(([, line]) => {
    const [, mark = "", rest = ""] = /^\s*(`{3,}|~{3,})(.*)$/.exec(line) ?? [];
    if (!fence) fence = mark;
    else if (mark.startsWith(fence) && !rest.trim()) fence = "";
    return !fence && !mark;
  });
  return { front: all.slice(1, Math.max(end, 1)), lines };
}

/** The words of `## Words ##`, none of a bare `##`; null for any other line. */
function heading(line: string): string | null {
  const found = /^\s*#{1,6}(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$/.exec(line);
  return found && (found[1] ?? "");
}

type Note = {
  path: string;
  /** A task's `#` name. */
  name: string;
  folder: boolean;
  title: string;
  /** Its own note: itself, or a folder's readme or index. */
  note?: string;
  /** When it or a note in it last changed (ms). */
  changed: number;
  icon?: string;
  priority?: number;
  /** As its note has it: `2027-01-15`. */
  due?: string;
  /** As its note has them: `~/code/app`, `../plan.md`, `https://…`; 20 at most. */
  links: string[];
  /** The folder they start from. */
  from: string;
  /** The keys of its front matter that do not read. */
  unread: string[];
};

/** `path`'s own time, or a later one of what it holds: the 200 entries nearest its top. */
function changed(path: string, folder: boolean): number {
  let [left, last] = [200, stat(path)?.mtimeMs ?? 0];
  for (const dirs = folder ? [path] : []; dirs.length && left > 0; ) {
    const dir = dirs.shift() ?? "";
    for (const e of held(dir, left)) {
      left--;
      last = Math.max(last, stat(`${dir}/${e.name}`)?.mtimeMs ?? 0);
      if (e.isDirectory()) dirs.push(`${dir}/${e.name}`);
    }
  }
  return last;
}

/** A value without its comment and quotes. */
function plain(value: string): string {
  const [, , quoted] = /^\s*(["'])(.*?)\1/.exec(value) ?? [];
  return quoted ?? value.replace(/(^|\s)#.*$/, "").trim();
}

/** `links:` and what is on its line, `a` or `[a, "b,c"]`, or under it, `- a`. */
function linksOf(lines: string[]): string[] {
  const at = lines.findLastIndex((line) => line.startsWith("links:"));
  if (at < 0) return [];
  const own = lines[at].slice("links:".length).trim();
  const [, list] = /^\[(.*?)(?:\]\s*(?:#.*)?|\s+#.*)?$/.exec(own) ?? [];
  const under = lines.slice(at + 1).map((line) => line.trim());
  // An empty item, a comment and a blank line end no list.
  const end = under.findIndex((line) => line && line !== "-" && !/^(#|- )/.test(line));
  const items = under.slice(0, end < 0 ? undefined : end).filter((line) => line.startsWith("- ")).map((line) => line.slice(2));
  const first = list === undefined ? [own] : (list.match(/(?:"[^"]*"|'[^']*'|[^,"'])+/g) ?? []);
  return [...first, ...items].map((value) => plain(value)).filter(Boolean).slice(0, 20);
}

/** What its front matter says: an icon, a priority and a due date. */
function frontOf(lines: string[]): Pick<Note, "icon" | "priority" | "due" | "unread"> {
  const said = new Map<string, string>();
  for (const line of lines) {
    const [, key = "", value = ""] = /^(icon|priority|due):[ \t]*(.*?)[ \t]*$/.exec(line) ?? [];
    if (key) said.set(key, plain(value));
  }
  const [icon = "", priority = "", due = ""] = ["icon", "priority", "due"].map((key) => said.get(key) ?? "");
  const good = {
    icon: [...new Intl.Segmenter().segment(icon)].length === 1,
    priority: /^[pP]?[1-3]$/.test(priority),
    due: /^\d{4}-\d\d-\d\d$/.test(due) && dayOf(due) !== null,
  };
  return {
    icon: good.icon ? icon : undefined,
    priority: good.priority ? Number(priority.slice(-1)) : undefined,
    due: good.due ? due : undefined,
    unread: Object.entries(good).filter(([key, read]) => !read && said.get(key)).map(([key]) => key),
  };
}

/** `2027-01-15` as days since 1970; null: there is no such day. */
function dayOf(date: string): number | null {
  const day = new Date(`${date}T00:00Z`);
  return !Number.isNaN(day.getTime()) && day.toISOString().startsWith(date) ? day.getTime() / DAY : null;
}

/** Today as days since 1970, by this Mac's clock. */
function today(): number {
  const now = new Date();
  return Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()) / DAY;
}

/** The folders and notes in `dir`, one of the notes' own. `any`: files of any kind too, and nothing is said of when. */
function notesIn(dir: string, any = false): Note[] {
  if (!stat(dir)?.isDirectory()) return [];
  const md = (name: string) => /\.md$/i.test(name);
  const those = held(dir, Infinity).filter((e) => e.isDirectory() || any || md(e.name)).slice(0, 500);
  return those.map((e): Note => {
    const path = `${dir}/${e.name}`;
    const folder = e.isDirectory();
    const inside = folder ? held(path, 200).filter((file) => file.isFile() && md(file.name)).map(({ name }) => name) : [];
    const own = ["readme.md", "index.md"].flatMap((want) => inside.filter((name) => name.toLowerCase() === want))[0];
    // With neither, the one last changed has its front matter, but no title for the whole folder.
    const time = (name: string) => stat(`${path}/${name}`)?.mtimeMs ?? 0;
    const last = own ?? inside.sort((a, b) => time(b) - time(a))[0];
    const note = folder ? last && `${path}/${last}` : md(e.name) ? path : undefined;
    const { front, lines } = parts(note ? tried(() => start(note), "") : "");
    const name = folder ? e.name : e.name.replace(/\.md$/i, "");
    const title = !folder || own ? lines.map(([, line]) => heading(line)).find((words) => words !== null) : undefined;
    // A heading of any length is one row's.
    return { path, name, folder, note: folder ? own && `${path}/${own}` : note, title: (title || name).slice(0, 120), changed: changed(path, folder), links: any ? [] : linksOf(front), from: dirname(note ?? path), ...frontOf(any ? [] : front) };
  });
}

/** What you placed, in your order, and when each was last opened here: Projects keeps both. */
function kept(): { placed: string[]; used: Record<string, number> } {
  const file = `${process.env.OTTOSPACE_HOME}/projects.json`;
  // One that does not read holds nothing, as in Projects.
  const { placed, used } = tried(() => JSON.parse(readFileSync(file, "utf8")), null) ?? {};
  return { placed: Array.isArray(placed) ? placed : [], used: used ?? {} };
}

/** Those you placed first, then by priority, due date and title. */
function ordered(all: Note[], placed: string[]): Note[] {
  const rank = ({ path }: Note) => (placed.includes(path) ? placed.indexOf(path) : placed.length);
  const due = (note: Note) => note.due ?? "9999-99";
  return [...all].sort(
    (a, b) =>
      rank(a) - rank(b) || (a.priority ?? 9) - (b.priority ?? 9) || names(due(a), due(b)) || names(a.title, b.title) || less(a.path, b.path),
  );
}

/** `3d late`, `due Fri`, and for one a week or more away `15 Jan`. */
function dueSays(due: string): Fact & { near: boolean } {
  const [left, day] = [(dayOf(due) ?? 0) - today(), new Date(`${due}T00:00Z`)];
  const say = (how: Intl.DateTimeFormatOptions) => day.toLocaleDateString("en", { timeZone: "UTC", ...how });
  if (left < 0) return { text: `${-left}d late`, tone: "error", near: true };
  if (left < 7) return { text: left ? `due ${say({ weekday: "short" })}` : "due today", tone: "needs_you", near: true };
  const thisYear = day.getUTCFullYear() === new Date().getFullYear();
  const month = say({ month: "short" });
  return { text: thisYear ? `${day.getUTCDate()} ${month}` : `${month} ${day.getUTCFullYear()}`, near: false };
}

function ago(at: number): string {
  const minutes = Math.max(0, Math.floor((Date.now() - at) / 60_000));
  if (minutes < 1) return "just now";
  return `${minutes < 60 ? `${minutes}m` : minutes < 1440 ? `${Math.floor(minutes / 60)}h` : `${Math.floor(minutes / 1440)}d`} ago`;
}

/** An open task of a project, and the name of its repository. */
type Open = { id: number; group: TaskGroup; repo?: string };

/** Your to-do note on this day, by `todo_note`: `weekly/{year}-w{week}.md` → `weekly/2026-w53.md`. */
function todoNote(dir: string, pattern: string): string {
  const now = new Date(today() * DAY);
  // The week is that of its Thursday, and so is its year.
  const thursday = new Date(now.getTime() + (4 - (now.getUTCDay() || 7)) * DAY);
  const week = Math.ceil(((thursday.getTime() - Date.UTC(thursday.getUTCFullYear(), 0, 1)) / DAY + 1) / 7);
  const year = (pattern.includes("{week}") ? thursday : now).getUTCFullYear();
  const filled = { year, week: String(week).padStart(2, "0"), date: now.toISOString().slice(0, 10) };
  const name = Object.entries(filled).reduce((name, [key, value]) => name.replaceAll(`{${key}}`, String(value)), pattern.trim());
  if (/[{}]/.test(name)) throw new Error("todo_note: only {year}, {week} and {date} stand for something");
  if (name.split("/").some((part) => !part || part.startsWith("."))) throw new Error("todo_note is a path inside your notes folder");
  if (!/\.md$/i.test(name)) throw new Error("todo_note is a Markdown file: its name ends in .md");
  return `${dir}/${name}`;
}

/** `id`: its heading and all its words, as `words` are cut. */
type Todo = { id: string; words: string; under: string; line: number; done: boolean };

/** The to-dos of a note's text, each with the heading it is under. */
function todosIn(text: string): Todo[] {
  let [under, over] = ["", ""];
  return parts(text).lines.flatMap(([at, line]) => {
    const head = heading(line);
    if (head !== null) [under, over] = [/^todos?$/i.test(head.replace(/[^\p{L}\p{N}]/gu, "")) ? "" : head, head];
    const [, mark, words] = BOX.exec(line) ?? [];
    return words?.trim() ? [{ id: hashed(`${over}\n${words.trim()}`), words: words.trim(), under, line: at, done: mark !== " " }] : [];
  });
}

const BOX = /^\s*(?:[-*+]|\d{1,9}[.)])[ \t]+\[([ xX])\][ \t]+(.+)$/;

const hashed = (text: string) => createHash("sha1").update(text).digest("base64url");

/** Where those of the same words are: the same as they were read, or not. */
const places = (those: Todo[]) => hashed(String(those.map(({ line }) => line)));

/** The text of a to-do note, by its real path; null: it is not there. */
function noteText(dir: string, note: string): string | null {
  const is = stat(note);
  if (!is) return null;
  // A link could lead out of your notes.
  if (!is.isFile() || !realpathSync(note).startsWith(`${realpathSync(dir)}/`)) throw new Error("todo_note is a link, a folder or outside your notes");
  if (is.size > NOTE_BYTES) throw new Error("your to-do note is over 256 KB");
  return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(readFileSync(note));
}

/** The open to-dos of your to-do note, 500 at most, as rows by the heading they are under: a click ticks one. */
function todos(dir: string, note: string): Map<string, Row[]> {
  const text = noteText(dir, note);
  const all = text === null ? [] : todosIn(text);
  const alike = Map.groupBy(all, ({ id }) => id);
  const seen = new Map<string, number>();
  const rows = all.flatMap((todo) => {
    const { id, under, line, done } = todo;
    const words = todo.words.slice(0, 500);
    // One of several of its words is known by its turn, ticked ones too.
    const name = `${under}\n${words}`;
    const turn = (seen.get(name) ?? 0) + 1;
    seen.set(name, turn);
    const same = alike.get(id) ?? [];
    const at: Ticked = { note, line, id, alike: same.length > 1 ? places(same) : null };
    return done ? [] : [{
      under,
      row: {
        title: words, key: `${name}\n${turn}`, check: false, press: { run: "tick", with: [at] },
        actions: [
          // A title is 500 characters: a longer one is whole under its start.
          newTask("Start a task…", { text: todo.words === words ? words : `${words.slice(0, 80)}…\n${todo.words.slice(0, 3000)}` }),
          // One that does not fit the line being typed would lose its end.
          ...(todo.words === words ? [{ title: "Edit…", press: { run: "reword", with: [at] }, input: { hint: "To do", text: words } }] : []),
        ],
      },
    }];
  });
  const heads = new Map<string, Row[]>();
  for (const { under, row } of rows.slice(0, 500)) heads.set(under, [...(heads.get(under) ?? []), row]);
  return heads;
}

const newTask = (title: string, of: { project?: string; text?: string }, icon?: "plus"): RowAction => ({
  title, icon, press: { call: "tasks.new", with: [of] },
});

/** A to-do as it was read: its note, its line, and where others of its words were. */
type Ticked = { note: string; line: number; id: string; alike: string | null };

/** Changes the line of a to-do in its note, if it still is where it was read. */
async function change({ note, line, id, alike }: Ticked, to: (line: string, todo: Todo) => string): Promise<void> {
  const dir = await settings.get("notes_dir");
  const was = dir && noteText(dir, note);
  if (!dir || was === null) throw new Error("Your to-do note is not there");
  const same = todosIn(was).filter((todo) => todo.id === id);
  // Moved, but the only one of its words under its heading, then as now; else none of those alike moved.
  const todo = alike === null ? same.length === 1 && same[0] : places(same) === alike && same.find((todo) => todo.line === line);
  if (!todo) throw new Error("That to-do is not where it was in your note: try again");
  const lines = was.split("\n");
  lines[todo.line] = to(lines[todo.line], todo);
  const text = fits(lines.join("\n"));
  if (text !== was) await files.write(realpathSync(note), text, { was, in: realpathSync(dir) });
}

/** One grown over what is read would show no to-do at all. */
function fits(text: string): string {
  if (Buffer.byteLength(text) > NOTE_BYTES) throw new Error("Your to-do note would be over 256 KB");
  return text;
}

/** Ticks a to-do, or unticks it. */
const tick = (at: Ticked, done: boolean) =>
  change(at, (line, todo) => (todo.done === done ? line : line.replace(/\[[ xX]\]/, done ? "[x]" : "[ ]")));

/** Gives a to-do other words; typed on one line, each run of spaces is one. */
const reword = (at: Ticked, words: string) =>
  change(at, (line, todo) => todo.words.replace(/\s+/g, " ") === words ? line : line.replace(/^(\s*\S+[ \t]+\[[ xX]\][ \t]+).*?([ \t]*\r?)$/, (_, before: string, after: string) => before + words + after));

/** `text` with a new to-do after the last line under its to-do heading, which is made if there is none. */
function withTodo(text: string, words: string): string {
  const eol = /^[^\n]*\r\n/.test(text) ? "\r\n" : "\n";
  const item = `- [ ] ${words}${eol}`;
  if (!text.trim()) return `# To do${eol}${eol}${item}`;
  const all = text.split(/(?<=\n)/);
  const heads = parts(text).lines.filter(([, line]) => heading(line) !== null);
  const own = heads.findIndex(([, line]) => /^todos?$/i.test((heading(line) ?? "").replace(/[^\p{L}\p{N}]/gu, "")));
  const [from, to] = own < 0 ? [0, all.length] : [heads[own][0], heads[own + 1]?.[0] ?? all.length];
  // Its section's last line with words: the heading, at least.
  const last = Math.max(from, all.slice(0, to).findLastIndex((line) => line.trim()));
  const before = all.slice(0, last + 1).join("");
  const made = own < 0 ? `${eol}## To do${eol}` : "";
  // Right after a list's line, else a line apart.
  const gap = made || !BOX.test(all[last].trimEnd()) ? eol : "";
  return before + (before.endsWith("\n") ? "" : eol) + made + gap + item + all.slice(last + 1).join("");
}

/** A new to-do, in your to-do note as it is by then. */
async function add(words: string): Promise<void> {
  const dir = await notesDir();
  const note = todoNote(dir, (await settings.get("todo_note")) ?? "todo.md");
  const was = noteText(dir, note);
  const text = fits(withTodo(was ?? "", words));
  if (todosIn(text).length === todosIn(was ?? "").length) throw new Error("A code block in your to-do note is not closed: a to-do there is code");
  await files.write(was === null ? realOf(dir, note) : realpathSync(note), text, { was, in: realpathSync(dir) });
}

async function notesDir(): Promise<string> {
  const dir = await settings.get("notes_dir");
  if (!dir || !stat(dir)) throw new Error("Your notes folder is not there");
  return dir;
}

/** `path`, which is in `dir`, from the real path of that. */
const realOf = (dir: string, path: string) => realpathSync(dir) + path.slice(dir.length);

/** `Offline sync` → `offline-sync`. */
const plainName = (title: string) => title.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).join("-");

/** A new project or area: its folder with a first note, which opens. */
async function make(kind: "projects" | "areas", title: string): Promise<void> {
  const [dir, name] = [await notesDir(), plainName(title)];
  if (!/^\p{L}/u.test(name)) throw new Error("Start the name with a letter: tasks use it as a tag");
  // Tasks go by the name: one for both kinds.
  const taken = ["projects", "areas"].flatMap((of) => held(`${dir}/${of}`, Infinity)).some((e) => e.name.replace(/\.md$/i, "").toLowerCase() === name);
  if (taken) throw new Error("There is a project or area of that name");
  await first(dir, `${dir}/${kind}/${name}/README.md`, title);
}

/** A new note of your words, which opens. */
async function first(dir: string, note: string, title: string): Promise<void> {
  const path = realOf(dir, note);
  if (stat(path)) throw new Error("There is a note of that name");
  await files.write(path, `# ${title}\n\n`, { was: null, in: realpathSync(dir) });
  await open.file(path);
}

/** A new note in one of your folders. */
async function newNote(folder: string, title: string): Promise<void> {
  const name = plainName(title);
  if (!name) throw new Error("Give it a name with a letter or a number");
  await first(await notesDir(), `${folder}/${name}.md`, title);
}

/** A new folder in one of them, by the name as you typed it. */
async function newFolder(folder: string, name: string): Promise<void> {
  const dir = realpathSync(await notesDir());
  if (/[/:]/.test(name) || name.startsWith(".")) throw new Error("A folder's name has no / or : and starts with no dot");
  const into = realpathSync(folder);
  // A link could lead out of your notes.
  if (!into.startsWith(`${dir}/`)) throw new Error("That folder is not in your notes");
  if (stat(`${into}/${name}`)) throw new Error("There is something of that name");
  mkdirSync(`${into}/${name}`);
}

const reveal = async (path: string) => void (await shell.cmd(`open -R '${path.replaceAll("'", `'\\''`)}'`));

/** Its files, where you can move among them: a project's in a workspace of its own. */
const explore = (title: string, folder: string, workspace?: string, file?: string): RowAction => ({
  title, press: { call: "explorer.open", with: [{ folder, workspace, file }] },
});

/** What a folder of yours offers, a project's own among them. */
const inFolder = (path: string): RowAction[] => [
  { title: "New note…", press: { run: "newNote", with: [path] }, input: { hint: "Note title" } },
  { title: "New folder…", press: { run: "newFolder", with: [path] }, input: { hint: "Folder name" } },
  { title: "Reveal in Finder", press: { run: "reveal", with: [path] } },
];

/** What its open tasks are at: `1 needs you +5` on its row, which has little room, and `1 needs you · 2 running · 3 queued`. */
function inFlight(all: TaskGroup[]): { row: string; all: string } {
  const count = (...of: TaskGroup[]) => all.filter((group) => of.includes(group)).length;
  const [needs, runs, waits] = [count("needs_you"), count("running", "sleeping"), count("captured", "on_hold")];
  const said = [needs && `${needs} need${needs === 1 ? "s" : ""} you`, runs && `${runs} running`, waits && `${waits} queued`].filter(Boolean);
  const rest = needs + runs + waits - (needs || runs || waits);
  return { row: `${said[0] ?? ""}${rest ? ` +${rest}` : ""}`, all: said.join(" · ") };
}

/** A project's link: a page, a folder or a file; dimmed, nothing is there, and a click says so. */
function linkRow(note: Note, link: string, at: number): Row {
  const key = `${note.path} link ${at}`;
  // One with no site is no page.
  if (/^https?:\/\/[^\s/?#@\\]+(?:[/?#]|$)/i.test(link)) return { title: link.slice(link.indexOf("://") + 3), key, hover: link, icon: "web", detail: "↗", open: link };
  // Its real path, as Repos and a viewer know it.
  const path = tried(() => realpathSync(resolve(note.from, link.replace(/^~(?=\/|$)/, homedir()))), null);
  const title = link.startsWith("..") ? (link.replace(/\/+$/, "").split("/").pop() ?? link) : link;
  if (!path) return { title, key, hover: `${link} · nothing is there`, icon: { file: link }, detail: "↗", tone: "dim", press: { run: "gone" } };
  const folder = stat(path)?.isDirectory();
  return { title, key, hover: link, icon: folder ? "folder" : { file: path }, detail: "↗", open: folder ? `${path}/` : path };
}

const NEW_TODO: RowAction = { title: "New to-do", icon: "plus", press: { run: "add" }, input: { hint: "To do", again: true } };
const made = (title: string, kind: string, hint: string): RowAction => ({ title, icon: "plus", press: { run: "make", with: [kind] }, input: { hint } });
const NEW_PROJECT = made("New project…", "projects", "Project name");
const NEW_AREA = made("New area…", "areas", "Area name");

section("Projects (config.ts)", {
  icon: "folder",
  empty: "No to-dos, projects, areas or resources yet",
  actions: [NEW_TODO, NEW_PROJECT, NEW_AREA],
  run: {
    tick,
    reword,
    add,
    make,
    newNote,
    newFolder,
    reveal,
    gone: () => {
      throw new Error("Nothing is there: change it in the note");
    },
  },
  rows: async ({ unfolded }) => {
    const [dir, pattern, known, going] = [
      await settings.get("notes_dir"), await settings.get("todo_note"), await projects.list(), await tasks.list(),
    ];
    if (!dir || !stat(dir)) throw new Error("your notes folder is not there");
    const { placed, used } = kept();
    const read = [notesIn(`${dir}/projects`), notesIn(`${dir}/areas`)];
    const [all, areas] = read.map((notes) => ordered(notes, placed));
    const resources = ordered(notesIn(`${dir}/resources`, true), placed);
    const tags = new Map(known.map((tag) => [tag.name.toLowerCase(), tag]));
    const byId = new Map(going.map((task) => [task.id, task]));
    // Of two of one name, the first read has its tasks, wherever it is placed.
    const owners = new Map(read.flat().reverse().map((note) => [note.name.toLowerCase(), note]));
    const tasksOf = (note: Note): Open[] => {
      const open = owners.get(note.name.toLowerCase()) === note ? (tags.get(note.name.toLowerCase())?.tasks ?? []) : [];
      // One snoozed is not in the list of tasks: it waits.
      return open.map(({ id }) => ({ id, group: byId.get(id)?.group ?? "on_hold", repo: byId.get(id)?.repo?.split("/").pop() }));
    };

    let note: string | null = null;
    const todo = (): Row[] => {
      note = todoNote(dir, pattern ?? "todo.md");
      const heads = todos(dir, note);
      if (!stat(note)) note = null;
      const first = heads.get("") ?? [];
      heads.delete("");
      return [...first, ...[...heads].map(([title, rows]): Row => ({
        title, key: `to do: ${title}`, tone: "dim", folded: /backlog|someday|done/i.test(title), rows,
      }))];
    };
    // A to-do note that does not read hides no project.
    const why = (thrown: unknown): Row[] => [{ title: thrown instanceof Error ? thrown.message : String(thrown), tone: "error" }];
    let dos: Row[];
    try { dos = todo(); } catch (thrown) { dos = why(thrown); }

    // A section has 3,000 rows at most: what the rest leaves is for the files of open folders. Each open
    // heading may add one row: a lone note's own, or how many more there are. 5: the headings at the top.
    const sum = (counts: number[]) => counts.reduce((all, one) => all + one, 5);
    let left = 3000 - sum([
      ...dos.map(({ rows }) => 1 + (rows?.length ?? 0)), all.length, areas.length, resources.length, unfolded.length,
      ...known.map(({ tasks }) => tasks.length),
      ...read.flat().filter(({ path }) => unfolded.includes(path)).map(({ links }) => links.length),
    ]);
    // What a folder holds, read once it is open; so are those in it. `deep`: the headings over it. `agents`: an agent wrote
    // it, as all in a project's folder `ai`; null: not said, of a resource.
    const inside = (folder: string, deep: number, agents: boolean | null): Row[] => {
      const first = (name: string) => Number(name.toLowerCase() === "readme.md");
      const files = held(folder, 2000)
        .sort((a, b) => first(b.name) - first(a.name) || Number(b.isDirectory()) - Number(a.isDirectory()) || names(a.name, b.name))
        .slice(0, 500);
      const shown = files.slice(0, Math.max(0, left));
      left -= shown.length;
      const rows = shown.map((e): Row => {
        const path = `${folder}/${e.name}`;
        const row: Row = { title: e.name, key: path, hover: short(path) };
        const theirs = agents === null ? null : agents || (e.isDirectory() && e.name === "ai");
        if (!e.isDirectory()) return { ...row, icon: theirs ? "robot" : { file: e.name }, open: path };
        const icon = theirs ? "robot" : "folder";
        const actions = [explore("Open in explorer", path), ...inFolder(path)];
        // Eight deep at most.
        if (deep > 7) return { ...row, icon, actions };
        return { ...row, icon, actions, folded: true, rows: unfolded.includes(path) ? inside(path, deep + 1, theirs) : "later" };
      });
      const more = files.length - shown.length;
      return more ? [...rows, { title: `${more} more: fold another folder to see them`, tone: "dim" }] : rows;
    };

    const row = (note: Note, tasks: Open[], agents: false | null): Row => {
      const { path, name, title, folder, icon, priority, due, links, unread } = note;
      const [date, pinned] = [due ? dueSays(due) : null, placed.includes(path)];
      const waiting = tasks.some(({ group }) => group === "needs_you");
      const going = inFlight(tasks.map(({ group }) => group));
      const facts: (Fact | false)[] = [
        pinned && { icon: "pin" },
        !!priority && !(tasks.length > 0 && date?.near) && { text: `P${priority}` },
        !!date?.near && { text: date.text, tone: date.tone },
        // What is in flight; else any date.
        tasks.length > 0 ? { text: going.row, tone: waiting ? "needs_you" : undefined }
        : !!date && !date.near && { text: date.text },
      ];
      const about = [
        going.all, priority && `priority ${priority}`, pinned && "pinned", due && `due ${due}`,
        unread.length > 0 && `cannot read ${unread.join(", ")}`, `last used ${ago(Math.max(note.changed, used[path] ?? 0))}`,
      ];
      const actions: RowAction[] = [
        ...(agents === null ? [] : [newTask("New task…", { project: name }, "plus")]),
        ...(folder && note.note ? [{ title: "Open its note", icon: "file" as const, open: note.note }] : []),
        ...(folder ? [explore("Open in a workspace", path, title, note.note ?? undefined), ...inFolder(path)] : [{ title: "Reveal in Finder", press: { run: "reveal", with: [path] } }]),
      ];
      const rows = (): Entry[] => [
        ...links.map((link, at) => linkRow(note, link, at)),
        ...(folder ? inside(path, 2, agents) : [{ title: path.slice(path.lastIndexOf("/") + 1), key: `${path} note`, icon: { file: path }, open: path }]),
        ...tasks.map(({ id, repo }) => ({ task: id, detail: repo })),
      ];
      return {
        title, key: path,
        hover: [about.filter(Boolean).join(" · "), short(path)].filter(Boolean).join("\n"),
        icon: icon ? { emoji: icon } : folder ? "folder" : { file: path },
        facts: facts.filter((fact) => fact !== false),
        actions,
        ...(folder || tasks.length || links.length ? { folded: true, rows: unfolded.includes(path) ? rows() : "later" } : { open: path }),
      };
    };
    const withTasks = (note: Note) => row(note, tasksOf(note), false);
    const active = (note: Note) =>
      placed.includes(note.path) || !!note.priority || !!note.due || Date.now() - note.changed < 30 * DAY ||
      !!tags.get(note.name.toLowerCase())?.focused || tasksOf(note).length > 0;

    // One folded at the start gives its rows once it is open.
    const closed = (title: string, notes: Note[], row: (note: Note) => Row): Row => ({
      title, folded: true, count: notes.length, rows: unfolded.includes(title) ? notes.map(row) : "later",
    });
    const some = all.length + areas.length + resources.length > 0;
    return [
      { title: "To do", rows: dos, actions: [...(note ? [{ title: "Open its note", icon: "file" as const, open: note }] : []), NEW_TODO] },
      { title: "Active", rows: all.filter(active).map(withTasks), actions: [NEW_PROJECT] },
      closed("Quiet", all.filter((note) => !active(note)), withTasks),
      { title: "Areas", rows: areas.map(withTasks), actions: [NEW_AREA] },
      closed("Resources", resources, (note) => row(note, [], null)),
    // To do stays, to add to, once there is anything.
    ].filter(({ title, count, rows }: Row) => (title === "To do" && some) || (count ?? rows?.length));
  },
});
