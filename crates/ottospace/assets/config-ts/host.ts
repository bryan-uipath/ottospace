// Runs `config.ts` beside it, then the command whose title it is given, if any, or with `rows` after it the section's
// `rows`, told what `asked.json` says is unfolded, with `press` what `asked.json` names of its `run`, with `item` the status item of that id, with `tags` that list of tags, with `context` what lists say of the tags in `asked.json`, or with `pins`, a folder and its repository's name the city layer's `pins` or `heat`,
// its button named after them run first.
// Says what the file registered, the rows, the item, the tags, the pins, or what failed, in `said.json`.
import { readFileSync, writeFileSync } from "node:fs";
import {
  type Command,
  type Item,
  type Pin,
  type Placed,
  type Section,
  type Service,
  type Status,
  type Tag,
  type Tags,
  begin,
  checked,
  checkedItem,
  checkedTags,
  contextOf,
  failed,
  hold,
  idle,
  layers,
  lines,
  pinned,
  registered,
  repoAt,
  sections,
  services,
  statuses,
  tagLists,
  workspace,
} from "taloplex";

type Said =
  | {
      commands: Command[];
      sections: Section[];
      statuses: Status[];
      layers: { title: string; heat: boolean; actions: string[]; repo?: string }[];
      tags: Tags[];
      services: Service[];
      lines: Placed[];
    }
  | { rows: ReturnType<typeof checked> }
  | { pressed: true }
  | { item: Item | null }
  | { tagged: Tag[] }
  | { contexts: { text?: string; error?: string }[] }
  | { pins: Pin[] }
  | { error: string; line?: number };

// `boxed.rs` names it so. Not a variable: an older bun sees none in the box.
const boxed = import.meta.file === "boxed.ts";
if (boxed) hold();

function end(said: Said): never {
  // In the box (`boxed.rs`) nothing is written: it goes by the pipe.
  writeFileSync(boxed ? 3 : `${import.meta.dir}/said.json`, boxed ? `${JSON.stringify({ said })}\n` : JSON.stringify(said));
  process.exit(0);
}

function fail(thrown: unknown): never {
  end(failed(thrown));
}

// What nothing awaits fails the command too.
process.on("unhandledRejection", fail);
process.on("uncaughtException", fail);

const [title, reads, folder = "", name = "", only = "", button] = process.argv.slice(2);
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
    const unfolded: string[] = JSON.parse(readFileSync(`${import.meta.dir}/asked.json`, "utf8"));
    begin();
    const said = checked(await chosen.rows({ unfolded }), chosen.run);
    await idle();
    end({ rows: said });
  } else if (reads === "press") {
    const { run, with: given } = JSON.parse(readFileSync(`${import.meta.dir}/asked.json`, "utf8"));
    const chosen = Object.entries(sections.find((section) => section.title === title)?.run ?? {}).find(([name]) => name === run)?.[1];
    if (!chosen) throw new Error(`config.ts did not register its "${run}" this time`);
    begin();
    await chosen(...given);
    await idle();
    end({ pressed: true });
  } else if (reads === "tags") {
    const chosen = tagLists.find((list) => list.title === title);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    const said = checkedTags(await chosen.list(), chosen.mark);
    await idle();
    end({ tagged: said });
  } else if (reads === "context") {
    const asked: [string, Tag][] = JSON.parse(readFileSync(`${import.meta.dir}/asked.json`, "utf8"));
    begin();
    const contexts = await Promise.all(asked.map(([list, tag]) => contextOf(list, tag)));
    // One that hangs is not waited for.
    if (!contexts.some((context) => context.error)) await idle();
    end({ contexts });
  } else if (reads === "pins") {
    // For the same repository as when it was picked: a link `forRepo` names may lead to another now.
    const chosen = layers.find((layer) => layer.title === title && (layer.repo ?? "") === only);
    if (!chosen) throw new Error("config.ts did not register it this time");
    begin();
    // An object for each: what an action does to its own is not the read's.
    const repo = repoAt(name, folder);
    if (button !== undefined) {
      // By name: this run may register others, or in another order.
      const run = Object.entries(chosen.actions ?? {}).find(([known]) => known === button)?.[1];
      if (!run) throw new Error(`config.ts did not register its action "${button}" this time`);
      await run({ ...repo });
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
end({ commands: registered, sections, statuses, layers: layers.map(({ title, heat, actions, repo }) => ({ title, repo, heat: !!heat, actions: Object.keys(actions ?? {}) })), tags: tagLists, services, lines });
