// Your to-dos, projects, areas and resources, read from your notes folder. You tick and open here; to add, pin or
// archive, use Projects, which it is to take the place of.
import { closeSync, lstatSync, openSync, readFileSync, readSync, readdirSync, realpathSync } from "node:fs";
import { createHash } from "node:crypto";
import { homedir } from "node:os";
import { dirname, resolve } from "node:path";
import { type Entry, type Fact, type Project, type Row, files, projects, section, settings } from "taloplex";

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
    return { path, name, folder, title: (title || name).slice(0, 120), changed: changed(path, folder), links: any ? [] : linksOf(front), from: dirname(note ?? path), ...frontOf(any ? [] : front) };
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

function age(at: number): string {
  const minutes = Math.max(0, Math.floor((Date.now() - at) / 60_000));
  if (minutes < 1) return "now";
  return minutes < 60 ? `${minutes}m` : minutes < 1440 ? `${Math.floor(minutes / 60)}h` : `${Math.floor(minutes / 1440)}d`;
}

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
    return words?.trim() ? [{ id: hashed(`${over}\n${words.trim()}`), words: words.trim().slice(0, 500), under, line: at, done: mark !== " " }] : [];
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
function todos(dir: string, pattern: string): Map<string, Row[]> {
  const note = todoNote(dir, pattern);
  const text = noteText(dir, note);
  const all = text === null ? [] : todosIn(text);
  const alike = Map.groupBy(all, ({ id }) => id);
  const seen = new Map<string, number>();
  const rows = all.flatMap((todo) => {
    const { id, words, under, line, done } = todo;
    // One of several of its words is known by its turn, ticked ones too.
    const name = `${under}\n${words}`;
    const turn = (seen.get(name) ?? 0) + 1;
    seen.set(name, turn);
    const same = alike.get(id) ?? [];
    const at: Ticked = { note, line, id, alike: same.length > 1 ? places(same) : null };
    return done ? [] : [{ under, row: { title: words, key: `${name}\n${turn}`, check: false, press: { run: "tick", with: [at] } } }];
  });
  const heads = new Map<string, Row[]>();
  for (const { under, row } of rows.slice(0, 500)) heads.set(under, [...(heads.get(under) ?? []), row]);
  return heads;
}

/** A to-do as it was read: its note, its line, and where others of its words were. */
type Ticked = { note: string; line: number; id: string; alike: string | null };

/** Ticks a to-do in its note, or unticks it. */
async function tick({ note, line, id, alike }: Ticked, done: boolean): Promise<void> {
  const dir = await settings.get("notes_dir");
  const was = dir && noteText(dir, note);
  if (!dir || was === null) throw new Error("your to-do note is not there");
  const same = todosIn(was).filter((todo) => todo.id === id);
  // Moved, but the only one of its words under its heading, then as now; else none of those alike moved.
  const todo = alike === null ? same.length === 1 && same[0] : places(same) === alike && same.find((todo) => todo.line === line);
  if (!todo) throw new Error("that to-do is not where it was in your note: try again");
  if (todo.done === done) return;
  const lines = was.split("\n");
  lines[todo.line] = lines[todo.line].replace(/\[[ xX]\]/, done ? "[x]" : "[ ]");
  await files.write(realpathSync(note), lines.join("\n"), { was, in: realpathSync(dir) });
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

section("Projects (config.ts)", {
  icon: "folder",
  empty: "No to-dos, projects, areas or resources yet: Projects adds them",
  run: {
    tick,
    gone: () => {
      throw new Error("Nothing is there: change it in the note");
    },
  },
  rows: async ({ unfolded }) => {
    const [dir, pattern, known] = [await settings.get("notes_dir"), await settings.get("todo_note"), await projects.list()];
    if (!dir || !stat(dir)) throw new Error("your notes folder is not there");
    const { placed, used } = kept();
    const read = [notesIn(`${dir}/projects`), notesIn(`${dir}/areas`)];
    const [all, areas] = read.map((notes) => ordered(notes, placed));
    const resources = ordered(notesIn(`${dir}/resources`, true), placed);
    const tags = new Map(known.map((tag) => [tag.name.toLowerCase(), tag]));
    // Of two of one name, the first read has its tasks, wherever it is placed.
    const owners = new Map(read.flat().reverse().map((note) => [note.name.toLowerCase(), note]));
    const tasksOf = (note: Note) => (owners.get(note.name.toLowerCase()) === note ? (tags.get(note.name.toLowerCase())?.tasks ?? []) : []);

    const todo = (): Row[] => {
      const heads = todos(dir, pattern ?? "todo.md");
      const first = heads.get("") ?? [];
      heads.delete("");
      return [...first, ...[...heads].map(([title, rows]): Row => ({
        title, key: `to do: ${title}`, folded: /backlog|someday|done/i.test(title), rows,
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
        // Eight deep at most.
        if (deep > 7) return { ...row, icon };
        return { ...row, icon, folded: true, rows: unfolded.includes(path) ? inside(path, deep + 1, theirs) : "later" };
      });
      const more = files.length - shown.length;
      return more ? [...rows, { title: `${more} more: fold another folder to see them`, tone: "dim" }] : rows;
    };

    const row = (note: Note, tasks: Project["tasks"], agents: false | null): Row => {
      const { path, title, folder, icon, priority, due, links, unread } = note;
      const [date, pinned] = [due ? dueSays(due) : null, placed.includes(path)];
      const waiting = tasks.filter(({ needsYou }) => needsYou).length;
      const facts: (Fact | false)[] = [
        pinned && { icon: "pin" },
        !!priority && !(waiting && date?.near) && { text: `P${priority}` },
        !!date?.near && { text: date.text, tone: date.tone },
        // What needs you; else a date near or past says enough; else what is open, any date, how long ago it was used.
        waiting ? { text: `${waiting} need${waiting === 1 ? "s" : ""} you`, tone: "needs_you" }
        : !date?.near && { text: tasks.length ? `${tasks.length} open` : (date?.text ?? age(Math.max(note.changed, used[path] ?? 0))) },
      ];
      const about = [
        priority && `priority ${priority}`, pinned && "pinned", due && `due ${due}`,
        unread.length > 0 && `cannot read ${unread.join(", ")}`,
      ];
      const rows = (): Entry[] => [
        ...links.map((link, at) => linkRow(note, link, at)),
        ...(folder ? inside(path, 2, agents) : [{ title: path.slice(path.lastIndexOf("/") + 1), key: `${path} note`, icon: { file: path }, open: path }]),
        ...tasks.map(({ id }) => ({ task: id })),
      ];
      return {
        title, key: path,
        hover: [about.filter(Boolean).join(" · "), short(path)].filter(Boolean).join("\n"),
        icon: icon ? { emoji: icon } : folder ? "folder" : { file: path },
        facts: facts.filter((fact) => fact !== false),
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
    return [
      { title: "To do", rows: dos },
      { title: "Active", rows: all.filter(active).map(withTasks) },
      closed("Quiet", all.filter((note) => !active(note)), withTasks),
      { title: "Areas", rows: areas.map(withTasks) },
      closed("Resources", resources, (note) => row(note, [], null)),
    ].filter(({ count, rows }: Row) => count ?? rows?.length);
  },
});
