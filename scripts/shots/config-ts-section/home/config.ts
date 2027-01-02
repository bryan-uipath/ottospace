import { section, skills, workspace } from "taloplex";

const notes = `${process.env.OTTOSPACE_HOME}/../notes`;

section("Notes", {
  icon: "folder",
  rows: async () => [
    {
      title: (await workspace.current())?.name ?? "Global",
      rows: [
        { title: "This week", rows: [
          { title: "Standup", detail: "4m", hover: "What to say tomorrow", open: `${notes}/standup.md` },
          { title: "Release checklist", detail: "2h", open: `${notes}/release.md` },
        ] },
        { title: "Older", rows: [
          { title: "Roadmap", icon: "link", tone: "dim", open: `${notes}/roadmap.md` },
          { title: "Retro", detail: "can't read", tone: "error" },
        ] },
        { title: "Shared", rows: [
          { title: "How we review", runners: ["claude", "codex"], open: `${notes}/release.md` },
          { title: "Release voice", detail: "differs", runners: ["claude", "codex"], folded: true, rows: [
            { title: "~/.claude", runners: ["claude"], open: `${notes}/release.md` },
            { title: "~/.codex", runners: ["codex"], open: `${notes}/release.md` },
          ] },
        ] },
      ],
    },
    { title: "Skills", rows: (await skills.list()).map((s) => ({ title: s.name, hover: s.description, open: s.file })) },
  ],
});

section("Drafts", { icon: "book", empty: "No drafts yet", rows: () => [] });

section("Broken", {
  icon: "web",
  rows: () => {
    throw new Error("the made-up service did not answer");
  },
});
