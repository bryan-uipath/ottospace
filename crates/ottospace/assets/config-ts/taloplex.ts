// What `~/.ottospace/config.ts` imports as "taloplex". Taloplex keeps a copy in
// `~/.ottospace/node_modules/taloplex` for your editor alone; what runs is its own.
import { type ChildProcess, execFile } from "node:child_process";
import { read, realpathSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { promisify } from "node:util";
import type {
  Act,
  Agent,
  Agents,
  AppWindow,
  Card,
  Cards,
  CityRepo,
  Conversation,
  Entry,
  Events,
  Fact,
  Failure,
  Files,
  Item,
  Line,
  ListedRepo,
  Machine,
  Machines,
  Model,
  Open,
  Heat,
  Pin,
  Project,
  Projects,
  Prs,
  PullRequest,
  Question,
  Repo,
  RepoPrs,
  Repos,
  Routine,
  Routines,
  Row,
  RowAction,
  Runner,
  Runners,
  Settings,
  Skill,
  Skills,
  Spot,
  Store,
  Tag,
  Task,
  TaskEvent,
  TaskGroup,
  Tasks,
  TextPart,
  Windows,
  Workspaces,
} from "./api";

export type { Agent, AppWindow, Card, CityRepo, Conversation, Entry, Fact, Failure, Heat, Item, Line, ListedRepo, Machine, Model, Pin, Project, PullRequest, Question, Repo, RepoPrs, Routine, Row, RowAction, Runner, Skill, Spot, Tag, Task, TaskEvent, TaskGroup, TextPart };

export type Command = { title: string; run: () => unknown; key?: string };

export type CommandOptions = {
  /**
   * The key that runs it while Taloplex has the keyboard: ⌘⌃ and a letter, with ⇧ too if you like, e.g. `cmd-ctrl-y` or
   * `cmd-ctrl-shift-y`. One that is Taloplex's own or macOS's stays so: `ottospace config check` says which.
   */
  key?: string;
};

/** The commands registered so far: `host.ts` reads them. */
export const registered: Command[] = [];

/** A title on one line, if it is one of `what`. */
function titled(what: string, given: unknown): string {
  if (only !== undefined && !what.includes("cityLayer")) throw new Error(`${what}: forRepo takes city layers alone for now`);
  if (typeof given !== "string" || !given.replace(/[\s\p{Cc}]/gu, "")) throw new Error(`${what}: its title is empty`);
  // Half an emoji, cut by the file, is no JSON to Taloplex.
  const title = given.replace(/[\s\p{Cc}]+/gu, " ").trim().toWellFormed();
  if ([...title].length > 80) throw new Error(`${what}: its title is longer than 80 characters`);
  return title;
}

/**
 * Adds a command: a row of the palette (⌘⇧P), run as you choose it or press its key.
 * The file is run again at each press, so keep nothing in a variable between two.
 */
export function command(title: string, run: () => unknown, { key }: CommandOptions = {}): void {
  title = titled("command", title);
  if (typeof run !== "function") throw new Error(`command "${title}": its second argument is not a function`);
  if (registered.some((known) => known.title === title)) throw new Error(`command "${title}" is there twice`);
  if (key !== undefined) {
    // In one order, so two that are the same key read the same.
    const [letter, ...held] = (typeof key === "string" ? key : "").split("-").reverse();
    key = [...held.sort(), letter].join("-");
    if (!/^cmd-ctrl-(shift-)?[a-z]$/.test(key)) {
      throw new Error(`command "${title}": its key is not cmd-ctrl- and a letter, or cmd-ctrl-shift- and a letter`);
    }
    const other = registered.find((known) => known.key === key);
    if (other) throw new Error(`command "${title}": ${key} is the key of "${other.title}"`);
  }
  registered.push({ title, run, key });
  placed("command", title);
}

/** Where one is registered, for What Runs…: a status item by its id. */
export type Placed = { of: "command" | "section" | "status" | "layer" | "service"; id: string; line: number; file?: string };

export const lines: Placed[] = [];

function placed(of: Placed["of"], id: string): void {
  // The innermost frame in the file: the line that calls `command`, `section` or `status`.
  const [, file, line] = /(config|\w+\.builtins)\.ts:(\d+)/.exec(new Error().stack ?? "") ?? [];
  if (line) lines.push({ of, id, line: Number(line), file: file === "config" ? undefined : `${file}.ts` });
}

/** What was thrown, and its line in the file: `host.ts` and `live-thread.ts` say it. */
export function failed(thrown: any): { error: string; line?: number } {
  // A file that does not parse throws its messages together, each with its place.
  const first = thrown instanceof AggregateError ? thrown.errors[0] : thrown;
  // Where it threw: the innermost frame in config.ts.
  const frame = /config\.ts:(\d+)/.exec(String(first?.stack))?.[1];
  return { error: String(first?.message ?? first), line: first?.position?.line ?? (frame && Number(frame)) };
}

const ICONS = ["book", "clock", "folder", "list", "robot", "web"] as const;

export type SectionOptions = {
  /** Its button's, in the left rail. */
  icon: (typeof ICONS)[number];
  /**
   * Its rows: run as the section opens, as the workspace changes, as you open a heading whose rows are `"later"`, and every
   * 10 seconds while it is open. 5 seconds at most. `unfolded`: the headings that are open, by key, else title.
   */
  rows: (now: { unfolded: string[] }) => Entry[] | Promise<Entry[]>;
  /** What it says while there is no row. */
  empty?: string;
  /** What its header's + offers, a menu if there are more than one; also its rows while it has none. 8 at most. */
  actions?: RowAction[];
  /**
   * What a row's `press` runs, by name: given its `with`, then for a box whether it is now ticked. You see the tick at once;
   * it runs after, one press at a time, 60 seconds at most, and then the rows are read again. If it throws, the box is as it was and a card says why.
   */
  run?: Record<string, (...given: any[]) => unknown>;
};

export type Section = { title: string } & SectionOptions;

/** The sections registered so far: `host.ts` reads them. */
export const sections: Section[] = [];

/** Adds a section: a button in the left rail that opens a list. 8 at most. Its rows are looked at here, before Taloplex draws them. */
export function section(title: string, { icon, rows, empty, actions, run }: SectionOptions): void {
  title = titled("section", title);
  if (!ICONS.includes(icon)) throw new Error(`section "${title}": its icon is none of ${ICONS.join(", ")}`);
  if (typeof rows !== "function") throw new Error(`section "${title}": its rows are not a function`);
  if (empty !== undefined && typeof empty !== "string") throw new Error(`section "${title}": its empty is no text`);
  if (run !== undefined && !(run && Object.values(run).every((one) => typeof one === "function"))) throw new Error(`section "${title}": its run holds more than functions`);
  if (sections.some((known) => known.title === title)) throw new Error(`section "${title}" is there twice`);
  if (sections.length === 8) throw new Error(`section "${title}": there are 8 already`);
  const wrong = (what: string) => new Error(`section "${title}": ${what}`);
  sections.push({ title, icon, rows, empty: empty?.toWellFormed(), actions: offered(actions, run, wrong), run });
  placed("section", title);
}

const ROW_ICONS = ["link", "web", "folder", "robot"];
const FACT_TONES = ["warning", "needs_you", "error"];

/** JSON with no half emoji in it, which would fail the whole list. */
const sound = (value: unknown) => JSON.parse(JSON.stringify(value ?? null, (_, of) => (typeof of === "string" ? of.toWellFormed() : of)));

/** A press of one of `run`'s, or a call of Taloplex's, if it is right. */
function pressed(press: any, run: SectionOptions["run"] = {}, wrong: (what: string) => Error): Act {
  const { run: name, call, with: given = [] } = press;
  if (call !== undefined && (!["tasks.new", "explorer.open"].includes(call) || name !== undefined)) throw wrong("its press's call is not tasks.new or explorer.open alone");
  if (call === "explorer.open" && !(typeof given?.[0]?.folder === "string" && given[0].folder.startsWith("/"))) throw wrong("its explorer.open has no folder by its full path");
  if (call === undefined && (typeof name !== "string" || !Object.hasOwn(run, name))) throw wrong("its press runs nothing of its section's run");
  if (!Array.isArray(given) || JSON.stringify(given).length > 4000) throw wrong("its press's with is not a list of 4,000 characters of JSON at most");
  return { ...(call ? { call } : { run: name }), with: given.map(sound) } as Act;
}

const opens = (open: unknown) => typeof open === "string" && /^(\/|https?:\/\/)/i.test(open);

/** A row's actions, or a section's, if they are right. */
function offered(all: any, run: SectionOptions["run"], wrong: (what: string) => Error): RowAction[] | undefined {
  if (all == null) return undefined;
  if (!Array.isArray(all) || all.length > 8) throw wrong("its actions are not a list of 8 at most");
  return all.map((action) => {
    if (typeof action?.title !== "string" || !action.title.trim()) throw wrong("one of its actions has no title");
    const { title, icon, open, press, input } = action;
    const not = (what: string) => wrong(`its action "${title.slice(0, 60)}": ${what}`);
    if (icon != null && icon !== "plus" && icon !== "file") throw not("its icon is neither plus nor file");
    if ((open == null) === (press == null)) throw not("it has one of open and press");
    if (open != null && !opens(open)) throw not("its open is neither a full path nor a page");
    if (input != null && (press?.run === undefined || typeof input.hint !== "string" || (input.text != null && typeof input.text !== "string") || (input.again != null && typeof input.again !== "boolean"))) {
      throw not("its input has no hint, or it runs nothing");
    }
    return {
      title: title.toWellFormed(), icon: icon ?? undefined, open: open?.toWellFormed(), press: press ? pressed(press, run, not) : undefined,
      input: input ? sound(input) : undefined,
    };
  });
}

/** An entry as Taloplex reads it: rows to come are none, and `later`. */
type Given = Omit<Row, "rows"> & { rows?: (Given | { task: number; detail?: string })[]; later?: true };

/** What a section's `rows` gave, if it is right, its presses in `run`: `host.ts` asks. */
export function checked(all: unknown, run: SectionOptions["run"] = {}): (Given | { task: number; detail?: string })[] {
  let count = 0;
  const texts = ["key", "detail", "hover", "open"] as const;
  const look = (rows: unknown, depth: number): (Given | { task: number; detail?: string })[] => {
    if (!Array.isArray(rows)) throw new Error("rows: they are not a list");
    if (depth > 8) throw new Error("rows: a heading is more than eight deep");
    // A tick stays with its box by this name.
    const boxes = new Set<string>();
    const twice = rows.filter((row) => row?.check != null && row.press != null).map((row) => row.key ?? row.title)
      .find((name) => boxes.size === boxes.add(name).size);
    if (twice !== undefined) throw new Error(`row "${twice}": another box beside it has its name: give each a key of its own`);
    return rows.map((row) => {
      if (++count > 3000) throw new Error("rows: more than 3,000");
      if (row?.task !== undefined) {
        if (!Number.isInteger(row.task) || row.task < 0 || row.task >= 2 ** 32) throw new Error("rows: one's task is no task's id");
        if (row.detail != null && typeof row.detail !== "string") throw new Error(`rows: the detail of task ${row.task} is no text`);
        return { task: row.task, detail: row.detail?.toWellFormed() };
      }
      if (typeof row?.title !== "string") throw new Error("rows: one has no title");
      const wrong = (what: string) => new Error(`row "${row.title.slice(0, 60)}": ${what}`);
      for (const text of texts) {
        if (row[text] != null && typeof row[text] !== "string") throw wrong(`its ${text} is no text`);
      }
      if (row.open != null && !opens(row.open)) throw wrong("its open is neither a full path nor a page");
      if (row.press != null && (row.open != null || row.rows != null)) throw wrong("it has a press, so no open and no rows");
      const { emoji, file } = row.icon ?? {};
      if (row.icon != null && !ROW_ICONS.includes(row.icon) && typeof (emoji ?? file) !== "string") {
        throw wrong(`its icon is none of ${ROW_ICONS.join(", ")}, { emoji } and { file }`);
      }
      if (row.check != null && typeof row.check !== "boolean") throw wrong("its check is neither true nor false");
      if (row.check != null && row.rows != null) throw wrong("a heading has no check");
      if (row.count != null && !(Number.isSafeInteger(row.count) && row.count >= 0)) throw wrong("its count is not a whole number");
      if (row.facts != null && !(Array.isArray(row.facts) && row.facts.length <= 3)) throw wrong("its facts are not a list of 3 at most");
      for (const fact of row.facts ?? []) {
        if (fact?.icon != null && fact.icon !== "pin") throw wrong("a fact's icon is not pin");
        if (fact?.tone != null && !FACT_TONES.includes(fact.tone)) throw wrong(`a fact's tone is none of ${FACT_TONES.join(", ")}`);
        if (typeof fact?.text !== "string" && (fact?.text != null || !fact?.icon)) throw wrong("a fact has no text");
      }
      if (row.tone != null && row.tone !== "dim" && row.tone !== "error") throw wrong("its tone is neither dim nor error");
      if (row.folded != null && typeof row.folded !== "boolean") throw wrong("its folded is neither true nor false");
      if (row.runners != null && !(Array.isArray(row.runners) && row.runners.every((name: unknown) => typeof name === "string"))) {
        throw wrong("its runners are not a list of names");
      }
      const { title, key, detail, hover, icon, tone, open, press } = row;
      // Half an emoji, cut by the file, would fail the whole list.
      const whole = (text?: string | null) => text?.toWellFormed();
      const later = row.rows === "later";
      return {
        title: title.toWellFormed(), key: whole(key), detail: whole(detail), hover: whole(hover), tone, open: whole(open),
        press: press != null ? pressed(press, run, wrong) : undefined, actions: offered(row.actions, run, wrong),
        icon: typeof emoji === "string" ? { emoji: emoji.toWellFormed() } : typeof file === "string" ? { file: file.toWellFormed() } : icon,
        check: row.check ?? undefined, count: row.count ?? undefined,
        facts: row.facts?.map(({ text, icon, tone }: Fact) => ({ text: whole(text) ?? "", icon, tone })),
        runners: row.runners?.map((name: string) => name.toWellFormed()), folded: row.folded ?? undefined,
        rows: row.rows == null ? undefined : look(later ? [] : row.rows, depth + 1), later: later || undefined,
      };
    });
  };
  return look(all, 0);
}

/** The Mac's load, as the status bar's own is: shares in whole percent, sizes in bytes; null: not read. */
export type Load = {
  cpu: number | null;
  /** Each core's; none: not read. */
  cores: number[];
  gpu: number | null;
  memory: number | null;
  ram: { used: number; size: number } | null;
  disk: { free: number; size: number } | null;
  /** Bytes a second, while the `network_usage` flag is on. */
  network: { down: number; up: number } | null;
  /** The tasks and terminals using the most CPU, by title. */
  busiest: { name: string; cpu: number }[];
};

type Shown = Item | null | Promise<Item | null>;

type AnyStatus = {
  /** What it is known by; its title if left out. */
  id?: string;
  /** Its place's width, in digits: 12 if left out, 4 to 24, a live one's to 90. It never changes, so nothing beside it moves. */
  chars?: number;
};

export type TimedStatus = AnyStatus & {
  /** How often it is read, counted from the end of the last read: `30s`, `5m`, `2h`. 10 seconds at least, a day at most. */
  every: string;
  live?: undefined;
  /** Read as you switch workspace too: `item` is given it. */
  on?: readonly "workspace"[];
  /** What it shows now; null: nothing, its place stays empty. 15 seconds at most. */
  item: (now: { workspace?: Awaited<ReturnType<Workspaces["current"]>> }) => Shown;
};

export type LiveStatus = AnyStatus & {
  /**
   * Called as what is in `on` changes, in a process that stays up: `on: ["mac.load"]`, each 2 seconds. It says how a value looks, in a
   * second at most: no `shell.cmd` and no other call of Taloplex, and nothing kept between two, as the process may start again.
   */
  live: true;
  on: readonly ["mac.load"];
  every?: undefined;
  /** What it shows of the load now; null: nothing, its place stays empty. */
  item: (now: { load: Load }) => Shown;
};

/** An item as registered; `every` in ms, 0 of a live one. */
export type Status = { title: string; id: string; every: number; live: boolean; chars: number; workspace: boolean; item: (now: any) => Shown };

/** The items registered so far: `host.ts` reads them. */
export const statuses: Status[] = [];

const UNITS = { s: 1_000, m: 60_000, h: 3_600_000 };

/** `5m` in ms, from 10 seconds to a day; null for any other. */
function msOf(every: string): number | null {
  const [, count, unit] = /^(\d+)([smh])$/.exec(every) ?? [];
  const ms = Number(count) * UNITS[unit as keyof typeof UNITS];
  return ms >= 10_000 && ms <= 86_400_000 ? ms : null;
}

const WRONG_EVERY = "its every is not from 10s to 24h, e.g. 30s, 5m or 2h";

/**
 * Adds an item to the status bar, read by itself while the bar is on show; it only shows: no notice, no sound.
 * The first 4 have a place. The file is run again at each read, so keep nothing in a variable between two: use `store`.
 */
export function status(title: string, options: TimedStatus): void;
export function status(title: string, options: LiveStatus): void;
export function status(title: string, { every, live, id, on: names = [], item, chars = 12 }: TimedStatus | LiveStatus): void {
  const on: readonly string[] = names;
  title = titled("status", title);
  const wrong = (what: string) => new Error(`status "${title}": ${what}`);
  const ms = live ? 0 : msOf(every ?? "");
  if (live !== undefined && live !== true) throw wrong("its live is not true");
  if (live && every !== undefined) throw wrong("it is live, so it has no every");
  if (ms === null) throw wrong(WRONG_EVERY);
  if (typeof item !== "function") throw wrong("its item is not a function");
  if (!Array.isArray(on)) throw wrong("its on is not a list");
  if (live && String(on) !== "mac.load") throw wrong('it is live, so its on is ["mac.load"]');
  if (!live && on.includes("mac.load")) throw wrong('"mac.load" is for a live one: live: true');
  if (!live && on.some((what) => what !== "workspace")) throw wrong('its on is not ["workspace"]');
  const widest = live ? 90 : 24;
  if (!Number.isInteger(chars) || chars < 4 || chars > widest) throw wrong(`its chars is not a whole number from 4 to ${widest}`);
  id = id === undefined ? title : titled("status, by id", id);
  if (statuses.some((known) => known.id === id)) throw wrong(id === title ? "is there twice" : `its id ${id} is there twice`);
  statuses.push({ title, id, every: ms, live: !!live, chars, workspace: on.includes("workspace"), item });
  placed("status", id);
}

const ITEM_ICONS = ["check", "x", "warning", "clock", "robot", "web"];
const ITEM_TONES = ["dim", "warning", "error"];

/** An address as Taloplex takes it (`calendar::joinable`), e.g. `/東京` encoded; null for one it would not open. */
function page(open: string): string | null {
  if (!URL.canParse(open)) return null;
  const url = new URL(open);
  const href = url.href.replace(/["'<>\\`{}|^]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
  return url.username || url.password || href.length > 2000 ? null : href;
}

/** One of the parts of an item's text, if it is right. */
function part(given: any): TextPart {
  const wrong = (what: string) => new Error(`item: a part of its text ${what}`);
  if (typeof given?.text !== "string") throw wrong("has no text");
  const { text, tone } = given;
  // Copied, so that a hole is seen too.
  const dots = Array.isArray(given.dots ?? []) ? Array.from(given.dots ?? []) : [NaN];
  if (tone != null && !ITEM_TONES.includes(tone)) throw wrong(`has a tone that is none of ${ITEM_TONES.join(", ")}`);
  if (!dots.every((share) => typeof share === "number" && share >= 0 && share <= 100)) throw wrong("has dots that are not numbers from 0 to 100");
  return { text: text.toWellFormed(), tone, dots: dots.map((share) => Math.round(Number(share))) };
}

/** What an item's `item` gave, if it is right: `host.ts` asks. */
export function checkedItem(given: any): (Omit<Item, "text"> & { text: string; parts?: TextPart[] }) | null {
  if (given == null) return null;
  const wrong = (what: string) => new Error(`item: ${what}`);
  const { icon, tone, hover, open } = given;
  const parts = Array.isArray(given.text) ? Array.from(given.text, part) : undefined;
  // Of parts, Taloplex makes the whole.
  const text = parts ? "" : given.text;
  if (typeof text !== "string" || parts?.length === 0) throw wrong("it has no text");
  if (icon != null && !ITEM_ICONS.includes(icon)) throw wrong(`its icon is none of ${ITEM_ICONS.join(", ")}`);
  if (tone != null && !ITEM_TONES.includes(tone)) throw wrong(`its tone is none of ${ITEM_TONES.join(", ")}`);
  if (hover != null && typeof hover !== "string") throw wrong("its hover is no text");
  if (open != null && !(typeof open === "string" && /^(https:\/\/|\/)/.test(open))) {
    throw wrong("its open is neither an https:// address nor a full path");
  }
  const opens = open?.startsWith("https://") ? page(open) : open?.toWellFormed();
  if (opens === null) throw wrong("its open is no address Taloplex opens");
  return { text: text.toWellFormed(), parts, icon, tone, hover: hover?.toWellFormed(), open: opens };
}

export type TagsOptions = {
  /** `#`: what a task is part of, one a task. `^`: what it points at, e.g. a ticket, up to 20 a task. */
  mark: "#" | "^";
  /** The names, the likelier first; 500 at most, in 15 seconds at most. */
  list: () => Tag[] | Promise<Tag[]>;
  /**
   * What the agent of a task with `tag` is told about it, read once as its session starts: 8,000 characters at most, in about
   * 4 seconds, or it starts without. It is given as data, so it may quote anyone. null: nothing. `tag` is as `list` last
   * gave it: none is asked about once it is listed no more.
   */
  context?: (tag: Tag) => string | null | undefined | Promise<string | null | undefined>;
  /** How often it is read while the names show, counted from the end of the last read: `5m`; `10s` if left out. */
  every?: string;
};

/** A list of tags as registered; `every` in ms. `context`: it has one, `about`. */
export type Tags = { title: string; mark: "#" | "^"; every: number; context: boolean; list: TagsOptions["list"]; about: TagsOptions["context"] };

/** The lists registered so far: `host.ts` reads them. */
export const tagLists: Tags[] = [];

/**
 * Gives names to tag a task with, for `#` beside your notes' projects, for `^` beside what is open: 8 lists at most. Read by itself, as Taloplex starts and
 * while the names show; the last answer is kept. Of two of one name the notes' (or what is open) is first, then the list added first.
 */
export function tags(title: string, { mark, list, context, every = "10s" }: TagsOptions): void {
  title = titled("tags", title);
  const wrong = (what: string) => new Error(`tags "${title}": ${what}`);
  if (mark !== "#" && mark !== "^") throw wrong("its mark is neither # nor ^");
  if (typeof list !== "function") throw wrong("its list is not a function");
  if (context !== undefined && typeof context !== "function") throw wrong("its context is not a function");
  const ms = msOf(every);
  if (ms === null) throw wrong(WRONG_EVERY);
  if (tagLists.some((known) => known.title === title)) throw wrong("is there twice");
  if (tagLists.length === 8) throw wrong("there are 8 already");
  tagLists.push({ title, mark, every: ms, context: context !== undefined, list, about: context });
}

/** What a list of tags gave, if it is right: `host.ts` asks. */
export function checkedTags(all: unknown, mark: "#" | "^"): Tag[] {
  if (!Array.isArray(all)) throw new Error("list: it gave no list");
  if (all.length > 500) throw new Error("list: more than 500");
  return all.map((tag) => {
    if (typeof tag?.name !== "string" || !tag.name.trim() || /\p{Cc}/u.test(tag.name)) throw new Error("list: one has no name of one line");
    const wrong = (what: string) => new Error(`tag "${tag.name.slice(0, 60)}": ${what}`);
    if ([...tag.name].length > 100) throw wrong("its name is longer than 100 characters");
    if (tag.title != null && typeof tag.title !== "string") throw wrong("its title is no text");
    if (tag.kind != null && typeof tag.kind !== "string") throw wrong("its kind is no text");
    if (mark === "#" && tag.kind != null && tag.kind !== "project" && tag.kind !== "area") throw wrong("its kind is neither project nor area");
    for (const path of ["folder", "note"] as const) {
      if (tag[path] != null && !(typeof tag[path] === "string" && tag[path].startsWith("/"))) throw wrong(`its ${path} is not a full path`);
    }
    if (tag.links != null && !(Array.isArray(tag.links) && tag.links.every((link: any) => typeof link?.text === "string" && typeof link.open === "string"))) {
      throw wrong("its links are not a list of { text, open }");
    }
    const about = Object.entries(tag.about ?? {});
    if (typeof (tag.about ?? {}) !== "object" || about.some(([, value]) => typeof value !== "string")) throw wrong("its about is not all texts");
    const { name, title, kind, folder, note, links } = tag;
    const whole = (text?: string | null) => text?.toWellFormed();
    return {
      name: name.trim().replace(/\s+/g, " ").toWellFormed(), title: whole(title), kind: whole(kind), folder: whole(folder), note: whole(note),
      links: links?.map(({ text, open }: { text: string; open: string }) => ({ text: text.toWellFormed(), open: open.toWellFormed() })),
      about: tag.about == null ? undefined : Object.fromEntries(about.map(([key, value]) => [key.toWellFormed(), String(value).toWellFormed()])),
    };
  });
}

/** What the list `title` tells an agent about `tag`, or why not: `host.ts` asks. The run ends 5 s after it began. */
export async function contextOf(title: string, tag: Tag): Promise<{ text?: string; error?: string }> {
  const late = new Promise<never>((_, no) => {
    setTimeout(() => no(new Error("it took too long")), Math.max(0, 4_300 - performance.now()));
  });
  try {
    const list = tagLists.find((list) => list.title === title);
    if (!list) throw new Error("config.ts did not register it this time");
    const text = await Promise.race([list.about?.(tag), late]);
    if (text == null) return {};
    if (typeof text !== "string") throw new Error("it gave no text");
    // Taloplex cuts it to what is told.
    return { text: text.slice(0, 20_000).toWellFormed() };
  } catch (thrown: any) {
    return { error: String(thrown?.message ?? thrown) };
  }
}

/** What it gives, for the checkout the city is of: run as you pick the layer there, on Refresh, and once this file is another. 60 seconds at most. */
export type CityLayerOptions = {
  /**
   * Buttons on its line in the city, by name, 2 at most: one runs as you press it, and may ask what `pins` may; then the layer
   * is read again. Two minutes at most for both.
   */
  actions?: Record<string, (repo: CityRepo) => unknown>;
} & (
  | { /** Its dots. */ pins: (repo: CityRepo) => Pin[] | Promise<Pin[]>; heat?: never }
  | { /** Its buildings' colours, from slate to coral, in place of Taloplex's own. */ heat: (repo: CityRepo) => Heat[] | Promise<Heat[]>; pins?: never }
);

export type CityLayer = { title: string; /** The folder of the one repository it is for (`forRepo`). */ repo?: string } & CityLayerOptions;

/** The city layers registered so far: `host.ts` reads them. */
export const layers: CityLayer[] = [];

/** The folder of the repository `forRepo` registers for now. */
let only: string | undefined;

/**
 * Registers what `add` does for one repository alone, by its folder on this Mac (`~/code/web`): in its cities and its worktrees',
 * and in no other's. City layers alone for now. The repository is one of those listed in Repos.
 */
export function forRepo(folder: string, add: () => void): void {
  const wrong = (what: string) => new Error(`forRepo "${folder}": ${what}`);
  if (typeof folder !== "string" || !/^(~\/|\/)/.test(folder)) throw wrong("its folder is not a full path, or one from ~/");
  if (typeof add !== "function") throw wrong("what it adds is not a function");
  if (only !== undefined) throw wrong("it is in another forRepo");
  const path = folder.replace(/^~(?=\/)/, () => homedir()).replace(/(?<=.)\/+$/, "");
  try {
    // As Repos lists it: links followed.
    only = realpathSync(path);
  } catch {
    only = path; // Not there now, e.g. a disk that is out: no city of it either.
  }
  try {
    // What came after an `await` would be for every repository.
    if (typeof (add() as any)?.then === "function") throw wrong("what it adds is async");
  } finally {
    only = undefined;
  }
}

/** Adds a layer to the code city: a row of its layers menu, off until you pick it. 8 at most. */
export function cityLayer(title: string, options: CityLayerOptions): void {
  title = titled("cityLayer", title);
  const given = (["pins", "heat"] as const).filter((kind) => options?.[kind] !== undefined);
  if (given.length !== 1) throw new Error(`cityLayer "${title}": it gives pins or heat, one of them`);
  if (typeof options[given[0]] !== "function") throw new Error(`cityLayer "${title}": its ${given[0]} is not a function`);
  if (layers.some((known) => known.title === title)) throw new Error(`cityLayer "${title}" is there twice`);
  if (layers.length === 8) throw new Error(`cityLayer "${title}": there are 8 already`);
  const actions = Object.entries(options.actions ?? {}).map(([name, run]) => {
    if (typeof run !== "function") throw new Error(`cityLayer "${title}": its action "${name}" is not a function`);
    return [titled("an action of cityLayer", name), run] as const;
  });
  const twice = actions.find(([name], n) => actions.findIndex(([known]) => known === name) !== n);
  if (twice) throw new Error(`cityLayer "${title}": its action "${twice[0]}" is there twice`);
  if (actions.length > 2) throw new Error(`cityLayer "${title}": ${actions.length} actions, over the 2 it may have`);
  const [kind] = given;
  layers.push({ title, [kind]: options[kind], actions: Object.fromEntries(actions), repo: only } as CityLayer);
  placed("layer", title);
}

/** What a layer's `pins`, or its `heat`, gave, if it is right: `host.ts` asks. */
export function pinned(all: unknown, heat = false): Pin[] {
  const [kind, most] = heat ? ["heat", 20_000] : ["pins", 500];
  if (!Array.isArray(all)) throw new Error(`${kind}: not a list`);
  if (all.length > most) throw new Error(`${kind}: ${all.length}, over the ${most} a layer may have`);
  return all.map((pin) => {
    if (typeof pin?.path !== "string" || !pin.path) throw new Error(`${kind}: one has no path`);
    const { path, line, title } = pin;
    const { hover, tone, url } = heat ? ({} as Pin) : (pin as Pin);
    const value = heat ? (pin.value ?? NaN) : pin.value;
    const wrong = (what: string) => new Error(`${heat ? "heat" : "pin"} "${path.slice(-60)}": ${what}`);
    for (const [name, text] of Object.entries({ title, hover, url })) {
      if (text != null && typeof text !== "string") throw wrong(`its ${name} is no text`);
    }
    if (line != null && !(Number.isInteger(line) && line > 0 && line < 2 ** 32)) throw wrong("its line is no line number");
    if (tone != null && tone !== "dim" && tone !== "error") throw wrong("its tone is neither dim nor error");
    if (value != null && !(Number.isFinite(value) && value >= 0)) throw wrong("its value is not a number from 0");
    if (url != null && !/^https:\/\//i.test(url)) throw wrong("its url is not https");
    // Cut as Taloplex cuts them: all that is said has a limit of its own.
    const whole = (text?: string | null) => text?.slice(0, heat ? 200 : 1000).toWellFormed();
    return { path: path.toWellFormed(), line, title: whole(title), hover: whole(hover), tone, value, url: url?.toWellFormed() };
  });
}

export type Service = {
  title: string;
  /** What it is known by. */
  id: string;
  run: () => unknown;
};

/** The services registered so far: `host.ts` and `service.ts` read them. */
export const services: Service[] = [];

/**
 * Adds a service: a process of its own, up while `config.ts` is on, the window hidden or the screen locked too. `run` is what it
 * does: once it throws or is done, it is run again in a new process, 1 second later, then 2, 4, a minute at most. One that stays
 * up never ends its `run`, e.g. `await new Promise(() => {})`. 4 at most.
 */
export function service(title: string, { id, run }: { id: string; run: () => unknown }): void {
  title = titled("service", title);
  id = titled("service, by id", id);
  if (typeof run !== "function") throw new Error(`service "${title}": its run is not a function`);
  if (services.some((known) => known.id === id)) throw new Error(`service "${title}": its id ${id} is there twice`);
  if (services.length === 4) throw new Error(`service "${title}": there are 4 already`);
  services.push({ title, id, run });
  placed("service", id);
}

/** In the live process, whose items say how a value looks and ask nothing: `live-thread.ts` says so. */
let stays = false;
export const stay = () => void (stays = true);
const STAYS = "not in a live item: read it by `every`";

/** In the box (`boxed.rs`), where nothing is started: `host.ts` says so. */
let held = false;
export const hold = () => void (held = true);

/** The calls that go on now. */
let running = 0;

/** Once none goes on: `host.ts` waits for those a command did not await. */
export async function idle(): Promise<void> {
  const tick = () => new Promise((next) => setTimeout(next, 5));
  while (running > 0) await tick();
  // Then for what the last one threw to be heard.
  await tick();
}

export type Ran = { out: string; err: string; code: number };

export type CmdOptions = {
  /** The exit codes that are no failure; [0] if left out. */
  ok?: number[];
  /** The most seconds it may take; 10 if left out, 60 at most, as a command has in all. What `line` started besides ends as the
   * command does. */
  timeout?: number;
  /** Where it runs; your home folder if left out. */
  cwd?: string;
};

export const shell = {
  /** Runs a line of `sh`, as you: `(await shell.cmd("date")).out`. Throws a `Failure` if it fails: `failed` or `timeout`. */
  cmd(line: string, { ok = [0], timeout = 10, cwd }: CmdOptions = {}): Promise<Ran> {
    // Made here, so it holds the line of config.ts that asked.
    const failure: Failure = Object.assign(new Error(), { code: "failed" as const });
    if (stays) {
      failure.message = `shell.cmd: ${STAYS}`;
      return Promise.reject(failure);
    }
    if (held) {
      failure.code = "not_approved";
      failure.message = "shell.cmd: a repository's config.ts runs no command for now";
      return Promise.reject(failure);
    }
    // An app started from the Dock has a short PATH.
    const env = { ...process.env, PATH: `${process.env.PATH}:/opt/homebrew/bin:/usr/local/bin` };
    // Not longer than the command itself; a larger number would overflow the timer.
    const most = Math.min(timeout, 60);
    running++;
    return new Promise<Ran>((done, failed) => {
      const fail = (why: string) => {
        // Too late already: the end of the line it killed is no second failure.
        if (failure.message) return;
        failure.message = `\`${line.length > 60 ? `${line.slice(0, 59)}…` : line}\` ${why}`;
        failed(failure);
      };
      let child: ChildProcess;
      try {
        child = execFile("/bin/sh", ["-c", line], { cwd: cwd ?? homedir(), env, maxBuffer: 10 << 20 }, (error, out, err) => {
          clearTimeout(late);
          const code = error ? error.code : 0;
          if (typeof code !== "number") return fail(`did not run: ${error?.message}`);
          if (!ok.includes(code)) return fail(`ended with ${code}${err.trim() && `: ${err.trim()}`}`);
          done({ out, err, code });
        });
      } catch (thrown: any) {
        // e.g. a line too long, or a `cwd` that is a file.
        return fail(`did not run: ${thrown?.message}`);
      }
      const late = setTimeout(() => {
        child.kill("SIGKILL");
        failure.code = "timeout";
        fail(`took longer than ${most} seconds`);
      }, most * 1000);
      child.stdin?.end();
    }).finally(() => running--);
  },
};

type Answer = { value: string } | { code: Failure["code"] };

const hear = promisify(read);

/** Our end of the pipe to Taloplex, both ways. */
const PIPE = 3;

/** A line to Taloplex and its answer. */
async function exchange(line: string): Promise<Answer> {
  writeFileSync(PIPE, `${line}\n`);
  return new Promise((done, failed) => {
    asker = { done, failed };
    void listen();
  });
}

type Waits<T> = { done: (said: T) => void; failed: (why: unknown) => void };
/** Who waits for the answer, and which `follow`s for what is new: both come by the one pipe, a line each. */
let asker: Waits<Answer> | null = null;
const news = new Map<number, Waits<TaskEvent[] | null>>();
/** What came of a line that has no end yet. */
let half: string[] = [];
let listens = false;

/** Reads while someone waits: a read nobody waits for would keep the process up. */
async function listen() {
  if (listens) return;
  listens = true;
  const [bytes, decoder] = [new Uint8Array(1 << 16), new TextDecoder()];
  try {
    while (asker || news.size) {
      const { bytesRead } = await hear(PIPE, bytes, 0, bytes.length, null);
      if (!bytesRead) throw new Error("it ended");
      const [first, ...more] = decoder.decode(bytes.subarray(0, bytesRead), { stream: true }).split("\n");
      half.push(first!);
      for (const next of more) {
        told(JSON.parse(half.join("")));
        half = [next];
      }
    }
  } catch (thrown) {
    asker?.failed(thrown);
    asker = null;
    for (const one of news.values()) one.failed(thrown);
    news.clear();
  }
  listens = false;
}

function told(line: Answer | { follow: number; new: TaskEvent[] }) {
  if ("follow" in line) {
    // None: that `follow` is over.
    news.get(line.follow)?.done(line.new);
    news.delete(line.follow);
    return;
  }
  const waits = asker;
  asker = null;
  waits?.done(line);
}

/** A command runs: `host.ts` says so once the file is read. */
let runs = false;
export const begin = () => void (runs = true);

/** The exchange before: one at a time, as two long lines at once, one each way, would wait for each other for good. */
let last: Promise<unknown> = Promise.resolve();

function ask<T>(call: string, line: () => object): Promise<T> {
  // Made here, so it holds the line of config.ts that asked.
  const failure: Failure = Object.assign(new Error(), { code: "unavailable" as const });
  const fail = (code: Failure["code"], why: string): never => {
    failure.code = code;
    failure.message = `${call}: ${why}`;
    throw failure;
  };
  const answered = async (): Promise<T> => {
    if (stays) fail("unavailable", STAYS);
    // The file is only read yet, which any client may ask for: `ottospace config check`.
    if (!runs) fail("unavailable", "only in a command, a section's rows, a status item, a list of tags, its context, a city layer's pins or heat, or a service, as they run");
    let said: string;
    try {
      said = JSON.stringify(line());
    } catch {
      return fail("bad_input", "it has no JSON");
    }
    const turn = last.then(() => exchange(said));
    last = turn.catch(() => {});
    const answer = await turn.catch((): Answer => ({ code: "unavailable" }));
    return "code" in answer ? fail(answer.code, answer.code) : JSON.parse(answer.value);
  };
  running++;
  return answered().finally(() => running--);
}

/** Of a service's process, `service.ts`: waits until Taloplex lets it read the file; then says, with no answer, that it still runs. */
export const mayBegin = () => exchange(JSON.stringify({ op: "begin" }));
export const alive = () => writeFileSync(PIPE, `${JSON.stringify({ op: "alive" })}\n`);

let follows = 0;
export const events: Events = {
  // No generator: the `return` of one waits for the `next` before it, and so for something new.
  follow({ tasks } = {}) {
    const n = ++follows;
    const over = { done: true, value: undefined } as const;
    let ended = false;
    let before: Promise<unknown> = Promise.resolve();
    const end = () => {
      if (ended) return;
      ended = true;
      news.get(n)?.done(null);
      news.delete(n);
      ask("events.follow", () => ({ op: "unfollow", n })).catch(() => {});
    };
    const next = async (): Promise<IteratorResult<TaskEvent[], undefined>> => {
      if (ended) return over;
      try {
        const batch = new Promise<TaskEvent[] | null>((done, failed) => news.set(n, { done, failed }));
        // Refused, the ask says so.
        batch.catch(() => {});
        const asked = ask("events.follow", () => ({ op: "follow", n, tasks }));
        // Ended meanwhile: not held by a slow call before it on the pipe.
        const value = await Promise.race([batch, asked.then(() => batch)]);
        return value ? { done: false, value } : over;
      } catch (thrown) {
        end();
        throw thrown;
      }
    };
    return {
      next: () => {
        const turn = before.then(next);
        before = turn.catch(() => {});
        return turn;
      },
      return: async () => {
        end();
        return over;
      },
      [Symbol.asyncIterator]() {
        return this;
      },
    };
  },
};

/** Keeps JSON from one run to the next, for `config.ts` alone. */
export const store: Store = {
  get: (key) => ask("store.get", () => ({ op: "get", key })),
  set: (key, value) => ask("store.set", () => ({ op: "set", key, value: JSON.stringify(value) ?? "null" })),
};

/** What a layer is given: `host.ts` asks. */
export const repoAt = (name: string, folder: string): CityRepo => ({
  name,
  folder,
  files: () => ask("repo.files", () => ({ op: "repo_files" })),
  read: (paths) => ask("repo.read", () => ({ op: "repo_read", paths })),
});

export const windows: Windows = { list: () => ask("windows.list", () => ({ op: "windows" })) };

export const runners: Runners = { list: () => ask("runners.list", () => ({ op: "runners" })) };

export const skills: Skills = { list: () => ask("skills.list", () => ({ op: "skills" })) };

export const projects: Projects = { list: () => ask("projects.list", () => ({ op: "projects" })) };

export const settings: Settings = { get: (key) => ask("settings.get", () => ({ op: "setting", key })) };

export const workspace: Workspaces = { current: () => ask("workspace.current", () => ({ op: "workspace" })) };

const WHY: Partial<Record<Failure["code"], string>> = {
  changed: "The file changed since it was read: try again",
  unsaved: "It has unsaved changes: save them first",
  bad_input: "The file is a link, or not in that folder",
  unavailable: "The file could not be written now",
};

export const files: Files = {
  write: (path, text, { was, in: folder }) =>
    ask<void>("files.write", () => ({ op: "write", path, text, was, in: folder })).catch((failure: Failure) => {
      failure.message = WHY[failure.code] ?? failure.message;
      throw failure;
    }),
};

export const tasks: Tasks = {
  list: () => ask("tasks.list", () => ({ op: "tasks" })),
  conversation: (id) => ask("tasks.conversation", () => ({ op: "conversation", id })),
};

export const repos: Repos = { list: () => ask("repos.list", () => ({ op: "repos" })) };

export const agents: Agents = { list: () => ask("agents.list", () => ({ op: "agents" })) };

export const cards: Cards = { list: () => ask("cards.list", () => ({ op: "cards" })) };

export const machines: Machines = { list: () => ask("machines.list", () => ({ op: "machines" })) };

export const routines: Routines = { list: () => ask("routines.list", () => ({ op: "routines" })) };

export const prs: Prs = { list: () => ask("prs.list", () => ({ op: "prs" })) };

export const open: Open = { file: (path) => ask("open.file", () => ({ op: "open", path })) };
