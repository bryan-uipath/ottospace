// Runs `config.ts` beside it, then the command whose title it is given, if any. Says what the file registered, or
// what failed, in `said.json`.
import { writeFileSync } from "node:fs";
import { begin, idle, registered } from "taloplex";

type Said = { commands: { title: string; key?: string }[] } | { error: string; line?: number };

function end(said: Said): never {
  writeFileSync(`${import.meta.dir}/said.json`, JSON.stringify(said));
  process.exit(0);
}

function fail(thrown: any): never {
  // A file that does not parse throws its messages together, each with its place.
  const first = thrown instanceof AggregateError ? thrown.errors[0] : thrown;
  // Where it threw: the innermost frame in config.ts.
  const frame = /config\.ts:(\d+)/.exec(String(first?.stack))?.[1];
  end({ error: String(first?.message ?? first), line: first?.position?.line ?? (frame && Number(frame)) });
}

// What nothing awaits fails the command too.
process.on("unhandledRejection", fail);
process.on("uncaughtException", fail);

const title = process.argv[2];
try {
  await import("./config.ts");
  if (title !== undefined) {
    const chosen = registered.find((command) => command.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    await chosen.run();
    await idle();
  }
} catch (thrown) {
  fail(thrown);
}
end({ commands: registered.map(({ title, key }) => ({ title, key })) });
