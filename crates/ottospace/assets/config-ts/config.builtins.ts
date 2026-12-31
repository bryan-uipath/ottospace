// The commands and sections that come with Taloplex. To change one, copy it to `~/.ottospace/config.ts`: yours is run in place of
// ours of the same title. Taloplex keeps a copy of this file in `~/.ottospace/node_modules/taloplex` to read; what
// runs is its own.
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { type Row, type Skill, command, section, shell, skills, workspace } from "taloplex";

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

const FOLDERS = { agents: "Agents", claude: "Claude", codex: "Codex", plugins: "Claude plugins" };

function row({ name, description, file, source, error }: Skill): Row {
  const hover = [description, source && `Linked from ${short(source)}`, error && `Can't read: ${error}`, short(file)];
  return {
    title: name,
    // Two folders may name one skill: the row chosen stays its own as another is added.
    key: file,
    hover: hover.filter(Boolean).join("\n"),
    icon: source ? "link" : undefined,
    tone: error ? "error" : source ? "dim" : undefined,
    detail: error ? "can't read" : undefined,
    open: file,
  };
}

// The skills your agents can load: the workspace's under its repository's name, then your own; in each, by whose folder.
section("Skills", {
  icon: "book",
  empty: "No skills yet: each folder with a SKILL.md in ~/.claude/skills, ~/.codex/skills or ~/.agents/skills is one.",
  rows: async () => {
    const [all, here] = [await skills.list(), await workspace.current()];
    // By folder: two repositories of one name fold apart.
    const scopes = [
      { scope: "workspace", key: here?.folder, title: here?.name ?? "Workspace", hover: `${short(here?.folder ?? "")}: .claude/skills, .codex/skills, .agents/skills` },
      { scope: "global", key: "global", title: "Global", hover: "Your home's skills folders and installed plugins" },
    ];
    return scopes.flatMap(({ scope, key, title, hover }) => {
      const those = all.filter((skill) => skill.scope === scope);
      const folders = Object.entries(FOLDERS).map(([folder, title]) => ({
        title,
        rows: those.filter((skill) => skill.folder === folder).map(row),
      }));
      return those.length ? [{ title, key, hover, rows: folders.filter(({ rows }) => rows.length) }] : [];
    });
  },
});
