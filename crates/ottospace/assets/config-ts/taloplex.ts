// What `~/.ottospace/config.ts` imports as "taloplex".

export type Command = { title: string; run: () => unknown };

/** The commands registered so far: `host.ts` reads them. */
export const registered: Command[] = [];

/** Adds a command, e.g. `command("Toggle Dock", async () => { … })`. */
export function command(title: string, run: () => unknown): void {
  if (typeof title !== "string" || !title.trim()) throw new Error("command: its title is empty");
  if (typeof run !== "function") throw new Error(`command "${title}": its second argument is not a function`);
  if (registered.some((known) => known.title === title)) throw new Error(`command "${title}" is there twice`);
  registered.push({ title, run });
}
