// What `~/.ottospace/config.ts` imports as "taloplex". Taloplex keeps a copy in
// `~/.ottospace/node_modules/taloplex` for your editor alone; what runs is its own.
import { execFile } from "node:child_process";
import { homedir } from "node:os";

export type Command = { title: string; run: () => unknown };

/** The commands registered so far: `host.ts` reads them. */
export const registered: Command[] = [];

/**
 * Adds a command: a row of the palette (⌘⇧P), run as you choose it.
 * The file is run again at each press, so keep nothing in a variable between two.
 */
export function command(title: string, run: () => unknown): void {
  if (typeof title !== "string" || !title.trim()) throw new Error("command: its title is empty");
  title = title.trim().replace(/\s+/g, " ");
  if ([...title].length > 80) throw new Error("command: its title is longer than 80 characters");
  if (typeof run !== "function") throw new Error(`command "${title}": its second argument is not a function`);
  if (registered.some((known) => known.title === title)) throw new Error(`command "${title}" is there twice`);
  registered.push({ title, run });
}

export type Ran = { out: string; err: string; code: number };

export type CmdOptions = {
  /** The exit codes that are no failure; [0] if left out. */
  ok?: number[];
  /** The most seconds it may take; 10 if left out. A command has 60 in all. */
  timeout?: number;
  /** Where it runs; your home folder if left out. */
  cwd?: string;
};

export const shell = {
  /** Runs a line of `sh`, as you. Throws if it fails: `(await shell.cmd("date")).out`. */
  cmd(line: string, { ok = [0], timeout = 10, cwd = homedir() }: CmdOptions = {}): Promise<Ran> {
    // Made here, so it holds the line of config.ts that asked.
    const failure = new Error();
    // An app started from the Dock has a short PATH.
    const env = { ...process.env, PATH: `${process.env.PATH}:/opt/homebrew/bin:/usr/local/bin` };
    return new Promise((done, failed) => {
      const fail = (why: string) => {
        failure.message = `\`${line.length > 60 ? `${line.slice(0, 59)}…` : line}\` ${why}`;
        failed(failure);
      };
      const child = execFile("/bin/sh", ["-c", line], { cwd, env, maxBuffer: 10 << 20 }, (error, out, err) => {
        clearTimeout(late);
        const code = error ? error.code : 0;
        if (typeof code !== "number") return fail(`did not run: ${error?.message}`);
        if (!ok.includes(code)) return fail(`ended with ${code}${err.trim() && `: ${err.trim()}`}`);
        done({ out, err, code });
      });
      const late = setTimeout(() => {
        child.kill("SIGKILL");
        fail(`took longer than ${timeout} seconds`);
      }, timeout * 1000);
      child.stdin?.end();
    });
  },
};
