// Runs `config.ts` beside it, then the command whose title it is given, if any, or with `rows` after it the section's
// `rows`, with `item` the status item of that id, or with `pins`, a folder and its repository's name the city layer's `pins`.
// Says what the file registered, the rows, the item, the pins, or what failed, in `said.json`.
import { writeFileSync } from "node:fs";
import {
  type CityLayer,
  type Command,
  type Item,
  type Pin,
  type Placed,
  type Row,
  type Section,
  type Status,
  begin,
  checked,
  checkedItem,
  idle,
  layers,
  lines,
  pinned,
  registered,
  sections,
  statuses,
  workspace,
} from "taloplex";

type Said =
  | { commands: Command[]; sections: Section[]; statuses: Status[]; layers: CityLayer[]; lines: Placed[] }
  | { rows: Row[] }
  | { item: Item | null }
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

const [title, reads, folder = "", name = ""] = process.argv.slice(2);
try {
  await import("./config.ts");
  if (reads === "item") {
    const chosen = statuses.find((status) => status.id === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    const said = checkedItem(await chosen.item(chosen.workspace ? { workspace: await workspace.current() } : {}));
    await idle();
    end({ item: said });
  } else if (reads === "rows") {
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
    const said = pinned(await chosen.pins({ name, folder }));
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
end({ commands: registered, sections, statuses, layers, lines });
