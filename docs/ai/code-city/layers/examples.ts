// The three layers of plan.md, in the proposed API: `cityLayer` and `review.tour` are not built.
import { cityLayer, command, review, shell, store, workspace } from "taloplex";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

// 1. Sentry: a pin at the line each of the 20 most frequent open errors was thrown from. `sentry auth login` first.
const PROJECTS: Record<string, string> = { app: "web" }; // a repository's name: its Sentry project
cityLayer("Sentry", {
  pins: async ({ name, folder }) => {
    const project = PROJECTS[name];
    if (!project) throw new Error(`no Sentry project for ${name}: add it to PROJECTS`);
    const api = async (path: string) => JSON.parse((await shell.cmd(`sentry api '${path}'`, { timeout: 20 })).out);
    const issues = await api(`organizations/acme/issues/?project=${project}&sort=freq&statsPeriod=14d&limit=20`);
    const pins = await Promise.all(issues.map(async (issue: any) => {
      // It goes into a shell line: digits alone.
      if (!/^\d+$/.test(issue.id)) return [];
      const event = await api(`organizations/acme/issues/${issue.id}/events/latest/`);
      const thrown = event.entries.find((entry: any) => entry.type === "exception")?.data.values.at(-1);
      const frame = thrown?.stacktrace?.frames.findLast((frame: any) => frame.inApp);
      if (!frame) return [];
      return [{
        // `app:///src/pay.ts`, `webpack:///./src/pay.ts`, `./src/pay.ts`, or a full path of this checkout.
        path: frame.filename.replace(`${folder}/`, "").replace(/^(app|webpack):\/\/\//, "").replace(/^\.\//, ""),
        line: frame.lineNo, title: `${issue.count} errors`, hover: issue.title, tone: "error" as const,
        value: Number(issue.count), url: issue.permalink,
      }];
    }));
    return pins.flat();
  },
});

// 2. The review's tour as a road.
cityLayer("Tour", { road: ({ folder }) => review.tour(folder) });

// 3. A CPU profile (`node --cpu-prof`, or a trace saved in Chrome) as heat: each sample is charged to the function
// of this repository nearest the top of its stack, so a library's time counts for the callback that called it.
command("Choose trace…", async () => {
  const here = await workspace.current();
  if (!here) throw new Error("this workspace has no folder");
  const { out } = await shell.cmd(`osascript -e 'POSIX path of (choose file with prompt "A .cpuprofile, or a Chrome trace")'`, { timeout: 60 });
  await store.set("traces", { ...(await store.get("traces") as object | null), [here.folder]: out.trim() });
});
cityLayer("Trace", {
  heat: async ({ folder }) => {
    const file = (await store.get("traces") as Record<string, string> | null)?.[folder];
    if (!file) throw new Error("run Choose trace… in this workspace first");
    const read = JSON.parse(readFileSync(file, "utf8"));
    // A page and its workers are a profile each, their nodes numbered from 1 in each.
    const profiles = new Map<string, any[]>(read.nodes ? [["", [{ cpuProfile: read, timeDeltas: read.timeDeltas }]]] : []);
    for (const { name, pid, id, args } of read.traceEvents ?? []) {
      if (name === "ProfileChunk") profiles.set(`${pid} ${id}`, [...(profiles.get(`${pid} ${id}`) ?? []), args.data]);
    }
    const files = new Set((await shell.cmd("git ls-files -co --exclude-standard -z", { cwd: folder })).out.split("\0"));
    const own = (url: string) => {
      try {
        const path = url.startsWith("file:") ? fileURLToPath(url) : url.startsWith("/") ? url : decodeURIComponent(new URL(url).pathname);
        return [path.replace(`${folder}/`, ""), path.slice(1)].find((path) => files.has(path));
      } catch {} // e.g. "", `node:fs`
    };
    const heat = new Map<string, { path: string; line: number; name: string; value: number }>();
    for (const chunks of profiles.values()) {
      const nodes = chunks.flatMap((chunk) => chunk.cpuProfile?.nodes ?? []);
      const byId = new Map<number, any>(nodes.map((node) => [node.id, node]));
      for (const node of nodes) for (const child of node.children ?? []) byId.get(child).parent = node.id;
      const deltas = chunks.flatMap((chunk) => chunk.timeDeltas ?? []);
      chunks.flatMap((chunk) => chunk.cpuProfile?.samples ?? []).forEach((id, n) => {
        let node = byId.get(id);
        while (node && !own(node.callFrame.url)) node = byId.get(node.parent);
        if (!node) return;
        const { url, lineNumber, columnNumber, functionName } = node.callFrame;
        const [path, line] = [own(url)!, lineNumber + 1];
        const key = `${path}:${line}:${columnNumber}`;
        const spot = heat.get(key) ?? { path, line, name: functionName || "(anonymous)", value: 0 };
        // A clock may step back.
        spot.value += Math.max(0, deltas[n]) / 1000;
        heat.set(key, spot);
      });
    }
    return [...heat.values()].map(({ name, ...spot }) => ({ ...spot, title: `${name} ${Math.round(spot.value)} ms` }));
  },
});
