// The commands, sections and status bar items that come with Taloplex. To change one, copy it to `~/.ottospace/config.ts`: yours is run in place of
// ours of the same title. Taloplex keeps a copy of this file in `~/.ottospace/node_modules/taloplex` to read; what
// runs is its own.
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname } from "node:path";
import { type Row, type Skill, command, runners, section, shell, skills, status, workspace } from "taloplex";

// Your Dock settings while it is hidden: the file the `hide_dock` setting keeps them in (`dock.rs`), so the next start
// of Taloplex puts them back. `started: 0`: put there by this command.
const kept = `${process.env.OTTOSPACE_HOME}/dock.json`;
// Hidden: auto-hide on, shown only after the pointer rests at the edge this many seconds. Never a delay of yours.
const HIDDEN = 1000;

/** One of the Dock's settings; null: it is not set. Throws if it cannot tell: a guess would be put back as yours. */
async function read(key: string, known: RegExp): Promise<string | null> {
  const { code, out, err } = await shell.cmd(`defaults read com.apple.dock ${key}`, { ok: [0, 1] });
  if (code && err.includes("does not exist")) return null;
  if (code || !known.test(out.trim())) throw new Error(`the Dock's ${key} could not be read`);
  return out.trim();
}

async function autohide(to?: boolean | null): Promise<boolean | null> {
  const now = await read("autohide", /^(0|1|true|false)$/);
  if (to === null && now !== null) await shell.cmd("defaults delete com.apple.dock autohide");
  if (typeof to === "boolean") await shell.cmd(`defaults write com.apple.dock autohide -bool ${to}`);
  return now && ["1", "true"].includes(now);
}

async function delay(to?: number | null): Promise<number | null> {
  const now = await read("autohide-delay", /^\d*\.?\d+$/);
  if (to === null && now !== null) await shell.cmd("defaults delete com.apple.dock autohide-delay");
  if (typeof to === "number") await shell.cmd(`defaults write com.apple.dock autohide-delay -float ${to}`);
  return now && Number(now);
}

// The delay is the first set and the last put back: while it is ours, what is kept is still yours, however far one got.
command("Toggle Dock", async () => {
  const now = { autohide: await autohide(), delay: await delay() };
  const record = existsSync(kept) ? JSON.parse(readFileSync(kept, "utf8")) : null;
  if (now.autohide && now.delay === HIDDEN) {
    await autohide(record?.saved.autohide ?? null);
    await delay(record?.saved.delay ?? null);
    await shell.cmd("killall Dock");
    if (record?.started === 0) rmSync(kept);
  } else {
    const saved = now.delay === HIDDEN ? (record?.saved ?? { ...now, delay: null }) : now;
    writeFileSync(`${kept}.draft`, JSON.stringify({ pid: process.pid, started: 0, ...record, saved }), { mode: 0o600 });
    renameSync(`${kept}.draft`, kept);
    await delay(HIDDEN);
    await autohide(true);
    await shell.cmd("killall Dock");
  }
}, { key: "cmd-ctrl-shift-d" });

// `~/…` for a path in your home.
const short = (path: string) => (path.startsWith(`${homedir()}/`) ? `~${path.slice(homedir().length)}` : path);

// What tells two copies apart. One that did not read (too large, no text) is like no other, and is not read again.
const text = ({ file, error }: Skill) => {
  try { return error ? file : readFileSync(file, "utf8"); } catch { return file; }
};

/** One row for the skills of one name; not all alike: a heading over its copies. `within`: the folder their titles leave out. */
function row(name: string, all: Skill[], within: string): Row {
  // A folder linked into another is one file.
  const copies = [...Map.groupBy(all, ({ file }) => file).values()];
  const one = (title: string, of: Skill[]): Row => {
    const error = of.find(({ error }) => error)?.error;
    const hover = [
      of.find(({ description }) => description)?.description,
      error && `Can't read: ${error}`,
      ...new Set(of.map(({ file }) => short(file))),
      ...of.flatMap(({ source, at }) => (source ? [`Linked into ${short(dirname(at))}`] : [])),
    ];
    return {
      title,
      key: title === name ? undefined : of[0].file,
      hover: hover.filter(Boolean).join("\n"),
      runners: [...new Set(of.flatMap(({ runners }) => runners))],
      open: of[0].file,
      ...(error ? { detail: "can't read", tone: "error" } : {}),
    };
  };
  if (copies.length < 2 || new Set(copies.map(([skill]) => text(skill))).size < 2) return one(name, all);
  const folder = (path: string) => short(path.startsWith(within) ? path.slice(within.length) : path);
  const rows = copies.map((of) => one(folder(dirname(of[0].file)), of));
  return { detail: "differs", ...one(name, all), open: undefined, folded: true, rows };
}

// The skills your agents can load: the workspace's under its repository's name, then your own; in each, those two or more
// runners load, then each runner's own.
section("Skills", {
  icon: "book",
  empty: "No skills yet: each folder with a SKILL.md in ~/.claude/skills, ~/.codex/skills or ~/.agents/skills is one.",
  rows: async () => {
    const [all, here, known] = [await skills.list(), await workspace.current(), await runners.list()];
    // By folder: two repositories of one name fold apart.
    const scopes = [
      { scope: "workspace", key: here?.folder, title: here?.name ?? "Workspace", within: `${here?.folder}/`, hover: `${short(here?.folder ?? "")}: .claude/skills, .codex/skills, .agents/skills` },
      { scope: "global", key: "global", title: "Global", within: "~/", hover: "Your home's skills folders and installed plugins" },
    ];
    return scopes.flatMap(({ scope, key, title, within, hover }) => {
      const named = Map.groupBy(all.filter((skill) => skill.scope === scope), ({ name }) => name);
      const those = [...named].sort(([a], [b]) => (a.toLowerCase() < b.toLowerCase() ? -1 : 1)).map(([name, of]) => row(name, of, within));
      const groups = [
        { title: "Common", hover: "Two or more runners load these", rows: those.filter(({ runners }) => (runners?.length ?? 0) > 1) },
        ...known.map(({ name, title }) => ({
          title: `${title} only`,
          rows: those.filter(({ runners }) => runners?.length === 1 && runners[0] === name),
        })),
      ];
      return those.length ? [{ title, key, hover, rows: groups.filter(({ rows }) => rows.length) }] : [];
    });
  },
});

// How full a share is, as a figure is coloured: amber from 85%, red from 95%.
const full = (share: number): "error" | "warning" | undefined => (share >= 95 ? "error" : share >= 85 ? "warning" : undefined);
const share = (name: string, of: number | null) => (of === null ? [] : [{ text: `${name} ${of}%`, tone: full(of) }]);
// As Finder has them (1 GB = 10⁹), and memory as macOS has it.
const size = (bytes: number) => (bytes >= 1e12 ? `${(bytes / 1e12).toFixed(1)} TB` : `${(bytes / 1e9).toFixed(bytes < 1e10 ? 1 : 0)} GB`);
const gib = (bytes: number) => (bytes / 2 ** 30).toFixed(1);

// The Mac's load, beside the one drawn by the app itself, until this one is as good.
status("Mac load", {
  live: true,
  on: ["mac.load"],
  chars: 52,
  item: ({ load: { cpu, cores, gpu, memory, ram, disk, busiest } }) => {
    const mem = ram && memory !== null ? [{ text: `Mem ${gib(ram.used)}/${gib(ram.size).replace(".0", "")} GB`, tone: full(memory) }] : share("Mem", memory);
    const used = disk && disk.size > 0 ? Math.floor((100 * (disk.size - disk.free)) / disk.size) : 100;
    const text = [
      ...share("CPU", cpu).map((part) => ({ ...part, dots: cores })),
      ...share("GPU", gpu),
      ...mem,
      ...(disk ? [{ text: `${size(disk.free)} free`, tone: full(used) }] : []),
    ];
    return text.length ? { text, hover: busiest.map(({ name, cpu }) => `${name} ${cpu}%`).join("\n") } : null;
  },
});

// Your to-dos, projects, areas and resources: a file of its own.
await import("./projects.builtins.ts");
