import { tags } from "taloplex";

// Offline-Sync is the notes' too: theirs is used.
tags("Work", {
  mark: "#",
  list: () => [
    { name: "office-move", title: "Office move", folder: "/tmp" },
    { name: "Offline-Sync", title: "Not this one" },
    { name: "offsite-plan", title: "Offsite plan" },
  ],
});
