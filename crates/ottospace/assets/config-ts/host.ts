// Runs `config.ts` beside it, then the command whose title it is given, if any. Says what the file registered, or
// what failed: one line of JSON, the last on stdout.
import { writeSync } from "node:fs";
import { registered } from "taloplex";

type Said = { commands: string[] } | { error: string; line?: number };

const title = process.argv[2];
let said: Said;
try {
  await import("./config.ts");
  if (title !== undefined) {
    const chosen = registered.find((command) => command.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    await chosen.run();
  }
  said = { commands: registered.map((command) => command.title) };
} catch (thrown) {
  // A file that does not parse throws its messages together, each with its place.
  const first = thrown instanceof AggregateError ? thrown.errors[0] : thrown;
  // Where it threw: the innermost frame in config.ts.
  const frame = /config\.ts:(\d+)/.exec(String(first?.stack))?.[1];
  said = { error: String(first?.message ?? first), line: first?.position?.line ?? (frame && Number(frame)) };
}
writeSync(1, `\n${JSON.stringify(said)}\n`);
process.exit(0);
