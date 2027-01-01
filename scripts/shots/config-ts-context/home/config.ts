import { tags } from "taloplex";

const tickets = [
  { name: "APP-212", title: "The export drops the last row", kind: "ticket" },
  { name: "APP-230", title: "Dark mode for the login page", kind: "ticket" },
];

tags("Tickets", {
  mark: "^",
  list: () => tickets,
  context: async ({ name, title }) => (name === "APP-230" ? new Promise(() => {}) : `${title}. Reported by two customers.`),
});
