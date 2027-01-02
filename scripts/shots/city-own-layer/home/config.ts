import { cityLayer } from "taloplex";

// Made-up errors: most in one file, one small, and one whose file is not here.
const errors = [
  ["m0/ui/part0/f24.rs", 40, "Timeout in checkout", 128],
  ["m4/core/part2/f10.rs", 12, "Card declined twice", 41],
  ["m2/part2/f2.rs", 7, "Empty basket", 12],
  ["m5/part1/f5.rs", 90, "Late webhook", 5],
  ["dist/bundle.js", 1, "Unmapped", 3],
] as const;

cityLayer("Sentry", {
  pins: () =>
    errors.map(([path, line, title, value]) => ({
      path, line, title, value, tone: value > 100 ? ("error" as const) : undefined,
      hover: `${value} events in the last 24 hours`, url: "https://acme.example/issues/1",
    })),
});

cityLayer("Broken", {
  pins: () => {
    throw new Error("the made-up service did not answer");
  },
});
