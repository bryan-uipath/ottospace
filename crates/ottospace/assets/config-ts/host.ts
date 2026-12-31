// Runs `config.ts` beside it, then the command whose title it is given, if any, or with `rows` after it the section's
// `rows`, or with `pins`, a folder and its repository's name the city layer's `pins` or `heat`,
// a button of it at the place after them run first. Says what the file registered, the
// rows, the pins, or what failed, in `said.json`.
import { writeFileSync } from "node:fs";
import {
  type Command,
  type Pin,
  type Row,
  type Section,
  begin,
  checked,
  idle,
  layers,
  pinned,
  registered,
  sections,
} from "taloplex";

type Said =
  | { commands: Command[]; sections: Section[]; layers: { title: string; heat: boolean; actions: string[] }[] }
  | { rows: Row[] }
  | { pins: Pin[] }
  | { error: string; line?: number };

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

const [title, reads, folder = "", name = "", button] = process.argv.slice(2);
try {
  await import("./config.ts");
  if (reads === "rows") {
    const chosen = sections.find((section) => section.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    const said = checked(await chosen.rows());
    await idle();
    end({ rows: said });
  } else if (reads === "pins") {
    const chosen = layers.find((layer) => layer.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    const repo = { name, folder };
    if (button !== undefined) {
      await Object.values(chosen.actions ?? {})[Number(button)](repo);
      await idle();
    }
    const said = chosen.heat ? pinned(await chosen.heat(repo), true) : pinned(await chosen.pins(repo));
    await idle();
    end({ pins: said });
  } else if (title !== undefined) {
    const chosen = registered.find((command) => command.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    await chosen.run();
    await idle();
  }
} catch (thrown) {
  fail(thrown);
}
// JSON leaves out what each runs.
end({ commands: registered, sections, layers: layers.map(({ title, heat, actions }) => ({ title, heat: !!heat, actions: Object.keys(actions ?? {}) })) });
