import { cityLayer } from "taloplex";

// A made-up trace: every third file ran, a few of them for most of the time.
cityLayer("Trace", {
  actions: { "Choose trace…": () => {} },
  heat: ({ folder }) => {
    const wide = (path: string) => Number(/f(13|140)\.rs$/.test(path)); // The hottest, wide enough to see.
    const all = [...new Bun.Glob("**/*.rs").scanSync(folder)].sort();
    const files = all.filter((path, n) => n % 3 === 0 || wide(path)).sort((a, b) => wide(b) - wide(a));
    const spots = files.map((path, n) => ({ path, line: 12, title: `on_event ${Math.round(900 / ((n * 7) % files.length + 1))} ms`, value: 900 / ((n * 7) % files.length + 1) }));
    return [...spots, { path: files[0], line: 40, title: "redraw 90 ms", value: 90 }, { path: "node_modules/lib.js", value: 5 }];
  },
});

cityLayer("Sentry", {
  pins: () => [{ path: "m4/core/part2/f10.rs", line: 12, title: "Card declined twice", value: 41 }],
});
