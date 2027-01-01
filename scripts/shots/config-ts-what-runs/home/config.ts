import { command, shell, status } from "taloplex";

command("Open Today's Note", () => shell.cmd("true"), { key: "cmd-ctrl-y" });

status("CI", {
  every: "5m",
  item: () => {
    throw new Error("`gh run list…` ended with 1");
  },
});

status("On call", { every: "1h", item: () => ({ text: "Sam on call", icon: "clock" }) });

status("Spend", { every: "1h", item: () => ({ text: "$14 today" }) });
