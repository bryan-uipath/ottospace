// `otto`: what an app's page may ask of ottospace (docs/ai/apps/api.md). Runs before the page's own
// scripts. An ask is a marked console line; the answer comes by `__otto`, run in the page.
(() => {
  "use strict";
  const say = console.log.bind(console), bytes = crypto.getRandomValues(new Uint8Array(8));
  // This document's own: an answer to the one before a reload is not for it.
  const token = [...bytes].map(b => b.toString(16).padStart(2, "0")).join("");
  const asked = new Map(), waiting = [], heard = new Set();
  // Which load of it in Design this is; none: the app as it is kept.
  const load = window.__ottoLoad, view = "__ottoView";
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
    if (!["ready", "broke", "picked"].includes(op) && !(typeof key === "string" && key.length <= 200 && key.isWellFormed())) return no(failed("bad_input"));
    if (value !== undefined && new TextEncoder().encode(value).length > 1 << 20) return no(failed("too_big"));
    const id = ++last;
    waiting.push({ id, line: JSON.stringify({ token, load, id, op, key, value }), done: { yes, no } });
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
  // In Design an error or a refused load means the draft does not work.
  if (load) {
    const broke = why => ask("broke", undefined, String(why).slice(0, 500).toWellFormed()).catch(() => {});
    addEventListener("error", e => broke(e.message || "a part of the page did not load"), true);
    addEventListener("unhandledrejection", e => broke(e.reason?.message ?? e.reason));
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
    const of = e.isTrusted && !pointing && !picks && e.target.closest?.("summary")?.parentElement;
    if (of) mine.add(of);
  }, true);
  // Nothing taken up here yet (it broke, or another edit came first): what was held stays.
  let drew = false;
  // Pointing, in Design: what is under the pointer is outlined, a click picks it and reaches nothing else.
  // `over` is outlined, `deep` what was under the pointer, `answers` the ask to answer, `picks` a click that picked.
  let pointing = false, picks = false, over = null, deep = null, answers = 0, spot = [0, 0], ring = null;
  const outline = () => {
    ring?.remove();
    ring = null;
    if (!over?.isConnected) return;
    const { left, top, width, height } = over.getBoundingClientRect();
    ring = document.createElement("div");
    // A popover: over the app's own dialogs too.
    ring.popover = "manual";
    ring.style.cssText = `all:initial;position:fixed;pointer-events:none;box-sizing:border-box;margin:0;inset:auto;
      left:${left - 2}px;top:${top - 2}px;width:${width + 4}px;height:${height + 4}px;background:none;border:2px solid var(--otto-accent);border-radius:4px;box-shadow:0 0 0 1px #0008,inset 0 0 0 1px #0008`;
    document.documentElement.append(ring);
    ring.showPopover();
  };
  const crosshair = document.createElement("style");
  crosshair.textContent = "*{cursor:crosshair!important}";
  const pick = () => {
    // As text: half an emoji where it was cut is no JSON the app reads.
    const answer = said => ask("picked", undefined, JSON.stringify([answers, said]).toWellFormed()).catch(() => {});
    if (!over?.isConnected) return answer(null);
    const tag = over.tagName.toLowerCase(), box = over.getBoundingClientRect(), steps = [];
    const words = (over.getAttribute("aria-label") || over.innerText || (over.matches("[type=button],[type=submit]") && over.value) || over.placeholder || over.alt || "").trim().replace(/\s+/g, " ");
    // A selector, from the nearest id down: it finds the part again in the next version.
    for (let at = over; at !== document.documentElement; at = at.parentElement) {
      const same = [...at.parentElement.children].filter(of => of.tagName === at.tagName);
      const nth = same.length > 1 ? `:nth-of-type(${same.indexOf(at) + 1})` : "";
      const names = [...at.classList].slice(0, 2).map(name => "." + CSS.escape(name)).join("");
      steps.unshift(CSS.escape(at.localName) + (at.id ? "#" + CSS.escape(at.id) : names + nth));
      if (at.id) break;
    }
    // A picture has no parts to name: where in it.
    const part = (n, from, size) => Math.round(100 * (n - from) / size) + "%";
    const drawn = over.matches("canvas,img,svg,video");
    const at = drawn ? `${part(spot[0], box.left, box.width)} across, ${part(spot[1], box.top, box.height)} down` : "";
    const cut = [...words].slice(0, 30).join("") + ([...words].length > 30 ? "…" : "");
    // The app cuts the HTML: here only so that it can be sent.
    answer({ label: cut ? `${tag} “${cut}”` : tag, html: over.outerHTML.slice(0, 9999), path: steps.join(" > "), at });
  };
  const point = to => {
    pointing = to;
    to ? document.documentElement.append(crosshair) : crosshair.remove();
  };
  // Below a short page is the page.
  const part = e => e.target === document.documentElement ? document.body : e.target;
  for (const name of ["pointermove", "pointerdown", "pointerup", "mousedown", "mouseup", "mousemove", "click", "dblclick", "auxclick", "contextmenu"]) {
    addEventListener(name, e => {
      if (!(pointing || picks) || !e.isTrusted) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!pointing) return;
      if (name === "pointermove") {
        over = deep = part(e);
        outline();
      }
      // Not `click`: a disabled button has none.
      if (name !== "pointerup" || e.button !== 0) return;
      // As outlined: ↑ may have taken what holds it.
      if (deep !== part(e)) over = deep = part(e);
      spot = [e.clientX, e.clientY];
      point(false);
      // The click this release makes comes in the same turn.
      picks = true;
      setTimeout(() => picks = false);
      outline();
      pick();
    }, true);
  }
  for (const name of ["scroll", "resize"]) addEventListener(name, outline, true);
  fixed("__ottoPoint", (to, n) => {
    answers = n;
    if (to === "on" || to === "off") {
      point(to === "on");
      over = deep = null;
      return outline();
    }
    if (to.again) over = deep = document.querySelector(to.again);
    if (to === "wider" && over !== document.body) over = over?.parentElement;
    // Down towards what was under the pointer.
    if (to === "narrower" && over) over = [...over.children].find(of => of.contains(deep)) ?? over;
    outline();
    if (!pointing) pick();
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
  fixed("otto", Object.freeze({
    ready: async () => {
      if (load && !drew) resume();
      drew = true;
      // In Design after what else runs now: an error right behind it comes first.
      if (load) await new Promise(done => setTimeout(done));
      return ask("ready");
    },
    store: Object.freeze({
      get: key => ask("get", key),
      // Its JSON, kept as written. `undefined` takes the key out, as `null`.
      set: async (key, value) => ask("set", key, JSON.stringify(value) ?? "null"),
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
