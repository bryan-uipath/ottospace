// The three layers of plan.md, in the proposed API: `cityLayer` and `review.tour` are not built.
import { cityLayer, command, review, shell, store } from "taloplex";
import { readFileSync } from "node:fs";

// 1. Sentry: a red pin at the line each of the 20 most frequent errors was thrown from. `sentry auth login` first.
cityLayer("Sentry", {
  pins: async () => {
    const api = async (path: string) => JSON.parse((await shell.cmd(`sentry api '${path}'`, { timeout: 20 })).out);
    const issues = await api("organizations/acme/issues/?project=web&sort=freq&statsPeriod=14d&limit=20");
    const pins = await Promise.all(issues.map(async (issue: any) => {
      // It goes into a shell line: digits alone.
      if (!/^\d+$/.test(issue.id)) return [];
      const event = await api(`organizations/acme/issues/${issue.id}/events/latest/`);
      const thrown = event.entries.find((entry: any) => entry.type === "exception")?.data.values.at(-1);
      const frame = thrown?.stacktrace?.frames.findLast((frame: any) => frame.inApp);
      if (!frame) return [];
      return [{
        path: frame.filename.replace(/^(app|webpack):\/\/\/?/, "").replace(/^\.?\//, ""), line: frame.lineNo,
        title: `${issue.count} errors`, hover: issue.title, tone: "error" as const, weight: Number(issue.count), url: issue.permalink,
      }];
    }));
    return pins.flat();
  },
});

// 2. The review's tour as a road.
cityLayer("Tour", { road: async () => (await review.tour())?.stops ?? [] });

// 3. A CPU profile (`node --cpu-prof`, or a trace saved in Chrome) as heat: each sample is charged to the function
// of this repository nearest the top of its stack, so a library's time counts for the callback that called it.
command("Choose trace…", async () => {
  const { out } = await shell.cmd(`osascript -e 'POSIX path of (choose file with prompt "A .cpuprofile, or a Chrome trace")'`, { timeout: 60 });
  await store.set("trace", out.trim());
});
cityLayer("Trace", {
  heat: async ({ folder }) => {
    const file = await store.get("trace");
    if (typeof file !== "string") throw new Error("run Choose trace… first");
    const read = JSON.parse(readFileSync(file, "utf8"));
    const chunks = (read.traceEvents ?? []).filter((e: any) => e.name === "ProfileChunk").map((e: any) => e.args.data);
    const nodes = read.nodes ?? chunks.flatMap((c: any) => c.cpuProfile?.nodes ?? []);
    const samples: number[] = read.samples ?? chunks.flatMap((c: any) => c.cpuProfile?.samples ?? []);
    const deltas: number[] = read.timeDeltas ?? chunks.flatMap((c: any) => c.timeDeltas ?? []);
    const byId = new Map<number, any>(nodes.map((node: any) => [node.id, node]));
    for (const node of nodes) for (const child of node.children ?? []) byId.get(child).parent = node.id;
    const own = (url: string) => {
      const path = url.replace(`file://${folder}/`, "").replace(/^https?:\/\/localhost(:\d+)?\//, "").replace(/\?.*/, "");
      return path && !path.includes("node_modules/") && !path.includes(":") ? path : null;
    };
    const heat = new Map<string, { path: string; line: number; name: string; value: number }>();
    samples.forEach((id, n) => {
      let node = byId.get(id);
      while (node && !own(node.callFrame.url)) node = byId.get(node.parent);
      if (!node) return;
      const { url, lineNumber, functionName } = node.callFrame;
      const [path, line] = [own(url)!, lineNumber + 1];
      const spot = heat.get(`${path}:${line}`) ?? { path, line, name: functionName || "(anonymous)", value: 0 };
      spot.value += deltas[n] / 1000;
      heat.set(`${path}:${line}`, spot);
    });
    return [...heat.values()].map(({ name, ...spot }) => ({ ...spot, title: `${name} ${Math.round(spot.value)} ms` }));
  },
});
