import { section, tasks } from "taloplex";

section("Waiting", {
  icon: "list",
  empty: "Nothing waits",
  rows: async () => {
    const all = await tasks.list();
    return [...Map.groupBy(all, ({ repo }) => repo ?? "No repository")].map(([title, of]) => ({
      title,
      rows: of.map(({ title, priority, runner }) => ({ title, detail: `p${priority}`, runners: runner ? [runner] : [] })),
    }));
  },
});
