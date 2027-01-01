import { status } from "taloplex";

const load = { live: true, on: ["mac.load"] } as const;

status("Load", {
  ...load,
  chars: 20,
  item: ({ load: { cpu, gpu, memory } }) => ({ text: `CPU ${cpu} GPU ${gpu} MEM ${memory}`, icon: "clock" }),
});

status("Busiest core", {
  ...load,
  chars: 10,
  item: ({ load: { cores } }) => {
    const most = Math.max(...cores);
    return { text: `core ${most}%`, tone: most > 90 ? "warning" : undefined, hover: `${cores.filter((core) => core > 90).length} over 90%` };
  },
});

// Never ends.
function smooth(x: number): number {
  while (true) x = Math.sin(x) + 1;
}

status("Smooth load", {
  ...load,
  item: ({ load }) => {
    return { text: String(smooth(load.cpu ?? 0)) };
  },
});
