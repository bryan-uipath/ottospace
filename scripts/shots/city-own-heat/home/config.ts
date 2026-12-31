import { cityLayer } from "taloplex";

// A made-up trace: every third file ran, a few of them for most of the time.
cityLayer("Trace", {
  heat: ({ folder }) => {
    const files = [...new Bun.Glob("**/*.rs").scanSync(folder)].sort().filter((_, n) => n % 3 === 0);
    const spots = files.map((path, n) => ({ path, line: 12, title: `on_event ${Math.round(900 / ((n * 7) % files.length + 1))} ms`, value: 900 / ((n * 7) % files.length + 1) }));
    return [...spots, { path: files[0], line: 40, title: "redraw 90 ms", value: 90 }, { path: "node_modules/lib.js", value: 5 }];
  },
});

cityLayer("Sentry", {
  pins: () => [{ path: "m4/core/part2/f10.rs", line: 12, title: "Card declined twice", value: 41 }],
});
