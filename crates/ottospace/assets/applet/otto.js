// `taloplex`: what an app's page may ask of ottospace (docs/ai/apps/api.md). Runs before the page's own
// scripts. An ask is a marked console line; the answer comes by `__otto`, run in the page.
(() => {
  "use strict";
  const say = console.log.bind(console), bytes = crypto.getRandomValues(new Uint8Array(8));
  // This document's own: an answer to the one before a reload is not for it.
  const token = [...bytes].map(b => b.toString(16).padStart(2, "0")).join("");
  const asked = new Map(), waiting = [], heard = new Set();
  // Whether it is loaded in Design, and which document this is.
  const load = window.__ottoLoad, doc = window.__ottoDoc, view = "__ottoView";
  let last = 0;
  // Its words are the first name's: an app of then may match them.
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
  // Those refusals are for Taloplex's log too, which never sees the call.
  const unsent = (op, code) => {
    if (["get", "set", "fetch", "open"].includes(op)) ask("unsent", op, code).catch(() => {});
    return failed(code);
  };
  const ask = (op, key, value) => new Promise((yes, no) => {
    if (!["ready", "broke", "error", "parts", "fetch", "open"].includes(op) && !(typeof key === "string" && key.length <= 200 && key.isWellFormed())) return no(unsent(op, "bad_input"));
    if (value !== undefined && new TextEncoder().encode(value).length > 1 << 20) return no(unsent(op, "too_big"));
    const id = ++last;
    waiting.push({ id, line: JSON.stringify({ token, doc, id, op, key, value }), done: { yes, no } });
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
  // Every error, for Taloplex's log (its kind and place) and the app's own file of them (its words). One is on its way at
  // a time: a page in a loop holds the rest back, the same ones counted, past 20 others their number alone.
  const above = window.__ottoAbove;
  const held = new Map();
  let telling = false, lost = 0;
  const send = () => {
    const [first] = held;
    telling = !!first;
    if (!first) return;
    held.delete(first[0]);
    const value = JSON.stringify({ ...first[1], lost });
    lost = 0;
    ask("error", undefined, value).catch(() => {}).finally(send);
  };
  const tell = (kind, of, at = 0, col = 0) => {
    // What a page throws may be anything, one that throws as it is read too.
    try {
      // Lines as the app's file has them, less what is put before it.
      let line = Math.max(0, at - above);
      const stack = String(of?.stack ?? "").slice(0, 4000).replace(/\(?ottospace:[^\s)]*?:(\d+):(\d+)\)?/g, (_, l, c) => {
        if (l <= above) return "taloplex";
        if (!line) [line, col] = [l - above, +c];
        return `line ${l - above}:${c}`;
      });
      const word = of => typeof of === "string" ? of.slice(0, 40).toWellFormed() : undefined;
      let text = stack;
      // `Object.create(null)` has no words, and is an error all the same.
      try { text ||= String(of?.message ?? of); } catch { text = "no words"; }
      text = text.slice(0, 4000).toWellFormed();
      const said = { kind, name: word(of?.name), code: word(of?.code), line, col: line && col, text };
      const key = JSON.stringify(said), had = held.get(key);
      if (had) had.times++;
      else if (held.size < 20) held.set(key, { ...said, times: 1 });
      else lost++;
      if (!telling) send();
    } catch {}
  };
  addEventListener("error", e => e instanceof ErrorEvent ? tell("error", e.error ?? e.message, e.lineno, e.colno) : tell("load", `${e.target?.localName} ${e.target?.src ?? e.target?.href ?? ""}`), true);
  addEventListener("unhandledrejection", e => tell("rejection", e.reason));
  addEventListener("securitypolicyviolation", e => tell("refused", `${e.effectiveDirective} ${e.blockedURI}`, e.lineNumber, e.columnNumber));
  // In Design an error or a refused load means the draft does not work.
  if (load) {
    const broke = why => ask("broke", undefined, String(why).slice(0, 500).toWellFormed()).catch(() => {});
    addEventListener("error", e => broke(e.message || "a part of the page did not load"), true);
    // The user's Block or ×, or a host that is down, is no fault of the draft.
    addEventListener("unhandledrejection", e => ["not_approved", "unavailable"].includes(e.reason?.code) || broke(e.reason?.message ?? e.reason));
    addEventListener("securitypolicyviolation", e => broke(`refused: ${e.effectiveDirective} ${e.blockedURI}`));
  }
  // An element's place in the page, for the next version of it: its id, else its steps down from the body.
  const place = at => {
    const steps = [];
    for (; at && at !== document.body && !at.id; at = at.parentElement) steps.unshift([...at.parentElement.children].indexOf(at));
    return [at?.id || "", steps];
  };
  const placed = ([id, steps]) => steps.reduce((at, n) => at?.children[n], id ? document.getElementById(id) : document.body);
  const typed = at => at.matches("input:not([type=file],[type=password]),textarea,select");
  const ticks = at => at.matches("[type=checkbox],[type=radio]");
  // What the user changed here: only that is held, else an old default would undo the change asked for.
  const mine = new WeakSet();
  addEventListener("input", e => e.isTrusted && mine.add(e.target), true);
  addEventListener("click", e => {
    const of = e.isTrusted && e.target.closest?.("summary")?.parentElement;
    if (of) mine.add(of);
  }, true);
  // Nothing taken up here yet (it broke, or another edit came first): what was held stays.
  let drew = false;
  // Comment mode's pointer is here: what is under it, the page first, for the app to outline and pick from.
  const roles = { BUTTON: "AXButton", SUMMARY: "AXButton", A: "AXLink", INPUT: "AXTextField", TEXTAREA: "AXTextArea", SELECT: "AXPopUpButton",
    UL: "AXList", OL: "AXList", TR: "AXRow", TD: "AXCell", TH: "AXCell", H1: "AXHeading", H2: "AXHeading", H3: "AXHeading", H4: "AXHeading" };
  const under = (x, y) => {
    const chain = [document.body], parts = [];
    for (let at = document.elementFromPoint(x, y); at && !at.contains(document.body); at = at.parentElement) chain.splice(1, 0, at);
    for (const at of chain) {
      const same = [...at.parentElement.children].filter(of => of.tagName === at.tagName);
      const nth = same.length > 1 ? `:nth-of-type(${same.indexOf(at) + 1})` : "";
      const names = [...at.classList].slice(0, 2).map(name => "." + CSS.escape(name)).join("");
      const step = CSS.escape(at.localName) + (at.id ? "#" + CSS.escape(at.id) : names + nth), above = parts.at(-1)?.path;
      const said = at.getAttribute("aria-label") || at.innerText || (at.matches("[type=button],[type=submit]") && at.value) || at.placeholder || at.alt || "";
      const words = [...said.slice(0, 200).toWellFormed().trim().replace(/\s+/g, " ")], { left, top, width, height } = at.getBoundingClientRect();
      parts.push({
        role: roles[at.tagName] ?? "AXGroup",
        label: at.localName + (words.length ? ` “${words.slice(0, 30).join("")}${words.length > 30 ? "…" : ""}”` : ""),
        tag: at.cloneNode().outerHTML.replace(/<\/[^<]*>$/, "").slice(0, 1000).toWellFormed(),
        // The nearest steps: cut from the front, it is a selector still.
        path: at.id || !above ? step : [...above.split(" > ").slice(-5), step].join(" > "),
        // The page is all that shows, also below its last line.
        rect: at === document.body ? [0, 0, innerWidth, innerHeight] : [left, top, width, height],
      });
    }
    ask("parts", undefined, JSON.stringify(parts.slice(-64))).catch(() => {});
  };
  // Not drawn yet, or a form whose fields are named as what is read here: nothing. An error would say its draft is broken.
  fixed("__ottoAt", (x, y) => {
    try { under(x, y); } catch {}
  });
  // Before another version loads: what is scrolled, typed and open here.
  fixed("__ottoHold", () => {
    if (!drew && sessionStorage.getItem(view)) return;
    const kept = [];
    for (const at of document.body.querySelectorAll("*")) {
      const of = { at: null, tag: at.tagName };
      if (at.scrollTop || at.scrollLeft) of.scroll = [at.scrollLeft, at.scrollTop];
      // A tick by its own id alone: by its place, another row would be ticked once the list is sorted.
      if (mine.has(at) && typed(at) && (!ticks(at) || at.id)) [of.value, of.checked] = [at.value, at.checked];
      if (mine.has(at) && at.tagName === "DETAILS") of.open = at.open;
      if (Object.keys(of).length > 2) kept.push({ ...of, at: place(at) });
    }
    sessionStorage.setItem(view, JSON.stringify({ page: [scrollX, scrollY], kept }));
  });
  // Drawn: taken up again, each where it still is, the app told of a value as if typed.
  const resume = () => {
    const held = sessionStorage.getItem(view);
    sessionStorage.removeItem(view);
    if (!held) return;
    const { page, kept } = JSON.parse(held);
    for (const of of kept) {
      const at = placed(of.at);
      if (at?.tagName !== of.tag) continue;
      if (of.open !== undefined || of.value !== undefined) mine.add(at);
      if (of.open !== undefined) at.open = of.open;
      if (of.value !== undefined && typed(at) && (at.value !== of.value || at.checked !== of.checked)) {
        [at.value, at.checked] = [of.value, of.checked];
        // No `change` for text: the user is not done typing it.
        const said = ticks(at) || at.tagName === "SELECT" ? ["input", "change"] : ["input"];
        for (const name of said) at.dispatchEvent(new Event(name, { bubbles: true }));
      }
      if (of.scroll) at.scrollTo(...of.scroll);
    }
    scrollTo(...page);
  };
  // A link opens as `open` does: the page itself goes nowhere. After the app's own handlers, which may prevent it.
  addEventListener("click", e => {
    const at = e.isTrusted && e.composedPath().find(at => at instanceof HTMLAnchorElement && at.protocol === "https:");
    // As it is clicked: a handler may use the element for another page.
    const url = at && at.href;
    if (url) setTimeout(() => e.defaultPrevented || ask("open", undefined, url).catch(() => {}));
  }, true);
  // Four at a time, as Taloplex makes them: the rest wait here, not refused as busy.
  let out = 0;
  const line = [];
  const turn = async made => {
    if (out >= 4) await new Promise(go => line.push(go));
    else out++;
    try { return await made(); } finally { line.length ? line.shift()() : out--; }
  };
  // Not `fixed`: an app of before may have a `taloplex` of its own.
  // Its types, which a test holds it to: `ottospace-core/assets/api.ts`.
  window.taloplex = Object.freeze(/** @satisfies {import("./api").App} */ ({
    ready: async () => {
      if (load && !drew) resume();
      drew = true;
      // In Design after what else runs now: an error right behind it comes first.
      if (load) await new Promise(done => setTimeout(done));
      return ask("ready");
    },
    store: Object.freeze(/** @satisfies {import("./api").Store} */ ({
      get: key => ask("get", key),
      // Its JSON, kept as written. `undefined` takes the key out, as `null`.
      set: async (key, value) => {
        let json;
        // One that holds itself has none.
        try { json = JSON.stringify(value) ?? "null"; } catch { throw unsent("set", "bad_input"); }
        return ask("set", key, json);
      },
    })),
    // The network, by Taloplex: only a host in `uses` of `app.json` the user allowed.
    fetch: async (url, { method = "GET", headers = {}, body } = {}) => {
      const asks = { url: String(url), method: String(method).toUpperCase(), headers: Object.entries(headers).map(([k, v]) => [k, String(v)]), body };
      if (body !== undefined && typeof body !== "string") throw unsent("fetch", "bad_input");
      return turn(() => ask("fetch", undefined, JSON.stringify(asks)));
    },
    // A page of a site in `links` of `app.json` the user allowed: beside, or with ⌘ in their browser. Once for each click.
    open: async url => ask("open", undefined, String(url).toWellFormed()),
    // A line in Taloplex's log: a word, and numbers, yes or no by word. Past its few an hour it is counted, not refused.
    log: async (name, fields = {}) => ask("log", name, JSON.stringify(fields)),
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
  // Its name before: apps written with it still run.
  fixed("otto", window.taloplex);
})();
