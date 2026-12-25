// `otto`: what an app's page may ask of ottospace (docs/ai/apps/api.md). Runs before the page's own
// scripts. An ask is a marked console line; the answer comes by `__otto`, run in the page.
(() => {
  "use strict";
  const say = console.log.bind(console), bytes = crypto.getRandomValues(new Uint8Array(8));
  // This document's own: an answer to the one before a reload is not for it.
  const token = [...bytes].map(b => b.toString(16).padStart(2, "0")).join("");
  const asked = new Map(), waiting = [], heard = new Set();
  let last = 0;
  const failed = code => Object.assign(new Error("otto: " + code), { code });
  // At most 64 on their way: the app drops lines past its queue.
  const next = () => {
    while (asked.size < 64 && waiting.length) {
      const { id, line, done } = waiting.shift();
      asked.set(id, done);
      say("ottospace-applet:" + line);
    }
  };
  // Each line sent is answered: one the app could not read (half an emoji in a key, a value past
  // 1 MB) is refused here.
  const ask = (op, key, value) => new Promise((yes, no) => {
    if (op !== "ready" && !(typeof key === "string" && key.length <= 200 && key.isWellFormed())) return no(failed("bad_input"));
    if (value !== undefined && new TextEncoder().encode(value).length > 1 << 20) return no(failed("too_big"));
    const id = ++last;
    waiting.push({ id, line: JSON.stringify({ token, id, op, key, value }), done: { yes, no } });
    next();
  });
  const fixed = (name, value) => Object.defineProperty(window, name, { value });
  fixed("__otto", (of, id, value, code) => {
    const done = of === token && asked.get(id);
    if (!done) return;
    asked.delete(id);
    code ? done.no(failed(code)) : done.yes(JSON.parse(value));
    next();
  });
  // Another theme: its colours, then whoever listens.
  fixed("__ottoTheme", css => {
    const style = document.getElementById("otto-theme");
    if (style.textContent === css) return;
    style.textContent = css;
    heard.forEach(fn => fn());
  });
  fixed("otto", Object.freeze({
    ready: () => ask("ready"),
    store: Object.freeze({
      get: key => ask("get", key),
      // Its JSON, kept as written. `undefined` takes the key out, as `null`.
      set: async (key, value) => ask("set", key, JSON.stringify(value) ?? "null"),
    }),
    theme: Object.freeze({
      // As the colours given last say.
      get kind() { return document.getElementById("otto-theme").textContent.startsWith(":root{color-scheme:light") ? "light" : "dark"; },
    }),
    // Hears `name` ("theme") until the function it gives is called.
    on: (name, fn) => {
      if (name !== "theme") throw failed("bad_input");
      heard.add(fn);
      return () => heard.delete(fn);
    },
  }));
})();
