import { command, service, shell, tasks } from "taloplex";

command("Open Today's Note", () => shell.cmd("true"), { key: "cmd-ctrl-y" });

service("Board", {
  id: "board",
  run: async () => {
    Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: async () => Response.json(await tasks.list()) });
    await new Promise(() => {});
  },
});

service("Push", {
  id: "push",
  run: async () => {
    throw new Error("no PUSH_TOKEN in the environment");
  },
});

service("Chat", { id: "chat", run: () => new Promise(() => {}) });
