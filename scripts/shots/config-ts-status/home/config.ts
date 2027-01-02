import { status, store } from "taloplex";

// Fails from its second read on.
status("CI", {
  every: "10s",
  item: async () => {
    if (await store.get("read")) throw new Error("`gh run list…` ended with 1");
    await store.set("read", true);
    return { text: "main red", icon: "x", tone: "error", open: "https://example.com/" };
  },
});

status("On call", { every: "1h", chars: 14, item: () => ({ text: "Sam on call", icon: "clock", hover: "Until Monday 09:00" }) });

status("Spend", { every: "1h", chars: 10, item: () => ({ text: "$14 today", icon: "robot" }) });
