// One file's thread in the live process: reads the file, then calls its live items as it is asked. A call that loops is stopped
// after a second, and says where it was.
import { samplingProfilerStackTraces, startSamplingProfiler } from "bun:jsc";
import vm from "node:vm";
import { checkedItem, failed, statuses, stay } from "taloplex";

declare var self: Worker;

type Frame = { name: string; sourceURL?: string; line?: number };

const MOST = 100_000;
const [, , file] = process.argv;

/** e.g. "smooth < item, config.ts:9", of the last look at a function of the file. */
function where(): string {
  const { traces } = samplingProfilerStackTraces() as unknown as { traces: { frames: Frame[] }[] };
  const own = ({ sourceURL }: Frame) => sourceURL?.endsWith("/config.ts");
  const frames = traces.findLast((trace) => trace.frames.some(own))?.frames.filter(own) ?? [];
  // A function compiled as it looped has lost its line.
  const said = frames.slice(0, 4).map(({ name, line }) => `${name || "a function"}${line && line < 1e6 ? `, config.ts:${line}` : ""}`);
  return said.length ? `: ${said.join(" < ")}` : "";
}

startSamplingProfiler();
stay();
try {
  await import(`./${file}/config.ts`);
} catch (thrown) {
  const { error, line } = failed(thrown);
  postMessage({ broke: line ? `line ${line}: ${error}` : error });
  process.exit(0);
}

self.onmessage = async ({ data: { n, id, now } }) => {
  try {
    const chosen = statuses.find((status) => status.id === id);
    if (!chosen) throw new Error("config.ts did not register it this time");
    const item = checkedItem(await vm.runInNewContext("item(now)", { item: chosen.item, now }, { timeout: 1000 }));
    if (JSON.stringify(item).length > MOST) throw new Error("item: it is over 100 KB");
    // Of calls that end nothing is kept.
    samplingProfilerStackTraces();
    postMessage({ n, item });
  } catch (thrown: any) {
    if (thrown?.code === "ERR_SCRIPT_EXECUTION_TIMEOUT") {
      postMessage({ n, froze: `it did not end in a second${where()}` });
    } else {
      postMessage({ n, ...failed(thrown) });
    }
  }
};
postMessage({ up: true });
