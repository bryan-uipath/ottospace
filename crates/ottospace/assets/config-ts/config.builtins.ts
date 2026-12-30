// The commands that come with Taloplex. To change one, copy it to `~/.ottospace/config.ts`: yours is run in place of
// ours of the same title. Taloplex keeps a copy of this file in `~/.ottospace/node_modules/taloplex` to read; what
// runs is its own.
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { command, shell } from "taloplex";

type Dock = { autohide: boolean | null; delay: number | null };

// Your Dock settings while it is hidden: the file the `hide_dock` setting keeps them in (`dock.rs`), so the next start
// of Taloplex puts them back. `started: 0`: put there by this command.
const kept = `${process.env.OTTOSPACE_HOME || `${homedir()}/.ottospace`}/dock.json`;

async function dock(): Promise<Dock> {
  const read = async (key: string) => {
    const { code, out } = await shell.cmd(`defaults read com.apple.dock ${key}`, { ok: [0, 1] });
    return code ? null : out.trim();
  };
  const [autohide, delay] = [await read("autohide"), await read("autohide-delay")];
  return { autohide: autohide && ["1", "true"].includes(autohide), delay: delay && Number(delay) } as Dock;
}

async function setDock({ autohide, delay }: Dock): Promise<void> {
  const line = (key: string, value: string | null) =>
    value ? `defaults write com.apple.dock ${key} ${value}` : `{ defaults delete com.apple.dock ${key} 2>/dev/null || true; }`;
  const hides = line("autohide", autohide === null ? null : `-bool ${autohide}`);
  await shell.cmd(`${hides} && ${line("autohide-delay", delay === null ? null : `-float ${delay}`)} && killall Dock`);
}

// Hidden: auto-hide on, shown only after the pointer rests at the edge 1000 s.
command("Toggle Dock", async () => {
  const now = await dock();
  const record = existsSync(kept) ? JSON.parse(readFileSync(kept, "utf8")) : null;
  const ours = !record || record.started === 0;
  if (now.autohide && now.delay === 1000) {
    await setDock(record?.saved ?? { autohide: null, delay: null });
    if (ours) rmSync(kept, { force: true });
  } else {
    if (ours) writeFileSync(kept, JSON.stringify({ pid: process.pid, started: 0, saved: now }), { mode: 0o600 });
    await setDock({ autohide: true, delay: 1000 });
  }
});
