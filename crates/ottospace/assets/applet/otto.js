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
  const ask = (op, more) => new Promise((yes, no) => {
    const id = ++last, line = JSON.stringify({ token, id, op, ...more });
    if (line.length > 2 << 20) return no(failed("too_big"));
    waiting.push({ id, line, done: { yes, no } });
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
    document.getElementById("otto-theme").textContent = css;
    heard.forEach(fn => fn());
  });
  fixed("otto", Object.freeze({
    ready: () => ask("ready"),
    store: Object.freeze({
      get: key => ask("get", { key }),
      // `undefined` takes the key out, as `null`.
      set: (key, value) => ask("set", { key, value: value === undefined ? null : value }),
    }),
    // Every theme is dark so far.
    theme: Object.freeze({ kind: "dark" }),
    // Hears `name` ("theme") until the function it gives is called.
    on: (name, fn) => {
      if (name !== "theme") throw failed("bad_input");
      heard.add(fn);
      return () => heard.delete(fn);
    },
  }));
})();
