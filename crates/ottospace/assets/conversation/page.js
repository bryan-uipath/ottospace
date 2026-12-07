// The conversation's transcript, drawn from what the app pushes (`window.chat`). Every word a
// model or tool wrote goes in as text (textContent), never as markup. What the user's hand does
// goes back as one of a closed set of messages (`post`); the app checks each.
"use strict";
(() => {
  const SPIN = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";
  // Braille cell with n dots lit, filled column by column (1,2,3,7 then 4,5,6,8): the mockup's.
  const BITS = [0x01, 0x02, 0x04, 0x40, 0x08, 0x10, 0x20, 0x80];
  const cells = n => { let out = ""; for (; n > 0; n -= 8) out += String.fromCharCode(0x2800 + BITS.slice(0, Math.min(n, 8)).reduce((a, b) => a | b, 0)); return out; };
  const scroll = document.getElementById("scroll"), stream = document.getElementById("stream");
  const SVG = "http://www.w3.org/2000/svg";
  // Each row's element and the JSON it was drawn from, by id.
  const rows = new Map();
  let key = "", revision = 0, still = false, working = null, workingEl = null, droppedEl = null;
  // The row the user's click opened or closed, and where it was: kept in place after the redraw.
  let anchor = null;

  // Each says whose page it was and the revision drawn: a click heard after a switch, or on a row
  // changed since, is refused, not read as the next one's.
  const post = m => console.log("ottospace-chat:" + JSON.stringify({ ...m, key, rev: revision }));
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const icon = (name, cls) => { const s = document.createElementNS(SVG, "svg"); s.setAttribute("class", cls); const u = document.createElementNS(SVG, "use"); u.setAttribute("href", "#i-" + name); s.appendChild(u); return s; };
  const reduced = () => still || matchMedia("(prefers-reduced-motion: reduce)").matches;

  // A call's status cell: a running one spins, a done one is a still ⠿, a failed one a red ⠿.
  function dm(state) {
    const d = el("span", "dm " + (state === "running" ? "run" : state === "failed" ? "fail" : "ok"), "⠿");
    if (state === "running") d.dataset.spin = "";
    return d;
  }

  function spans(parent, list, links) {
    for (const s of list) {
      let e;
      if (s.a != null) { e = el("a", null, s.t); e.dataset.link = s.a; if (s.raw) e.title = s.raw; }
      else if (s.c) e = el("code", null, s.t);
      else e = document.createTextNode(s.t);
      let w = e;
      if (s.b) { const b = el("strong"); b.appendChild(w); w = b; }
      if (s.i) { const i = el("em"); i.appendChild(w); w = i; }
      if (s.s) { const d = el("del"); d.appendChild(w); w = d; }
      parent.appendChild(w);
    }
  }

  function blocks(parent, list) {
    for (const b of list) {
      switch (b.k) {
        case "p": { const p = el("p"); spans(p, b.s); parent.appendChild(p); break; }
        case "h": { const h = el("h" + Math.min(Math.max(b.l | 0, 1), 6)); spans(h, b.s); parent.appendChild(h); break; }
        case "code": {
          const pre = el("pre");
          if (b.label) pre.appendChild(el("span", "label", b.label));
          pre.appendChild(el("code", null, b.text));
          if (b.more) pre.appendChild(el("span", "cut", "\n… " + b.more + " more lines"));
          parent.appendChild(pre); break;
        }
        case "quote": { const q = el("blockquote"); blocks(q, b.b); parent.appendChild(q); break; }
        case "list": {
          const l = el(b.start != null ? "ol" : "ul");
          if (b.start != null) l.start = b.start;
          for (const item of b.items) {
            const li = el("li", item.task != null ? "task" : null);
            if (item.task != null) li.appendChild(document.createTextNode(item.task ? "☑ " : "☐ "));
            blocks(li, item.b);
            l.appendChild(li);
          }
          parent.appendChild(l); break;
        }
        case "table": {
          const t = el("table");
          b.rows.forEach((row, n) => {
            const tr = el("tr");
            row.forEach((cell, c) => { const td = el(n === 0 ? "th" : "td"); td.style.textAlign = b.align[c] || "left"; spans(td, cell); tr.appendChild(td); });
            t.appendChild(tr);
          });
          parent.appendChild(t); break;
        }
        case "img": parent.appendChild(el("p", "cut", "[" + b.alt + "]")); break;
        case "hr": parent.appendChild(el("hr")); break;
        case "notes": for (const n of b.notes) { const d = el("div", "cut", "[" + n.n + "] "); blocks(d, n.b); parent.appendChild(d); } break;
        case "cut": parent.appendChild(el("p", "cut", "… " + b.blocks + " more blocks")); break;
      }
    }
  }

  function call(c) {
    const r = el("div", "call" + (c.sub ? " sub" : ""));
    r.dataset.row = c.id;
    r.dataset.control = "chat-row:" + key + ":" + c.id;
    r.appendChild(dm(c.state));
    const ic = icon(c.icon, "ic"); ic.appendChild(document.createElementNS(SVG, "title")).textContent = c.tool; r.appendChild(ic);
    const desc = el("span", "desc");
    desc.appendChild(el("span", "words" + (c.mono ? " mono" : ""), c.words));
    if (c.added || c.removed) {
      const w = desc.firstChild;
      w.appendChild(document.createTextNode(" "));
      w.appendChild(el("span", "add", "+" + c.added));
      w.appendChild(document.createTextNode(" "));
      w.appendChild(el("span", "del", "−" + c.removed));
    }
    if (c.background) desc.firstChild.appendChild(el("span", "badge", "bg"));
    if (c.code) desc.appendChild(el("code", null, c.code));
    r.appendChild(desc);
    // Its time at the right, dim mono (`41s`, running `0:41`); open, a ▾ after.
    r.appendChild(el("span", "dur", [c.time, c.open ? "▾" : null].filter(Boolean).join(" "))).dataset.time = "";
    if (!c.open) return r;
    const box = el("div");
    box.appendChild(r);
    if (c.input) box.appendChild(el("div", "out in", c.input));
    if (c.output) box.appendChild(el("div", "out", c.output));
    return box;
  }

  function meter(g) {
    const m = el("span", "meter");
    m.appendChild(el("span", "ok", cells(g.done)));
    if (g.failed) m.appendChild(el("span", "fail", cells(g.failed)));
    if (g.running) { const r = el("span", "run", "⠋"); r.dataset.spin = ""; m.appendChild(r); }
    return m;
  }

  function group(g) {
    const d = el("details", "group");
    d.open = g.open;
    d.dataset.group = g.id;
    const s = el("summary");
    s.dataset.control = "chat-group:" + key + ":" + g.id;
    s.appendChild(el("span", "chev", "›"));
    // No description: its count is its title, as the native drawer's.
    // `6 calls · 48s`, as the native head.
    const counted = g.count + " calls" + (g.time ? " · " + g.time : "");
    const what = s.appendChild(el("span", "what", g.title == null ? counted : g.title));
    const meta = el("span", "meta");
    meta.appendChild(meter(g));
    if (g.title != null) meta.appendChild(el("span", null, counted)).dataset.time = "";
    else what.dataset.time = "";
    if (g.failed) meta.appendChild(el("span", "failed", g.failed + " failed"));
    s.appendChild(meta);
    d.appendChild(s);
    if (g.open) {
      const calls = el("div", "calls");
      for (const c of g.calls) calls.appendChild(call(c));
      d.appendChild(calls);
    }
    return d;
  }

  function row(r) {
    switch (r.kind) {
      case "you": { const d = el("div", "you"); d.appendChild(el("span", "lbl", "You")); d.appendChild(document.createTextNode(r.text)); return d; }
      case "say": { const d = el("div", "say"); d.dataset.say = r.id; blocks(d, r.blocks); if (r.streaming) d.appendChild(el("span", "streaming", "…")); return d; }
      case "group": return group(r);
      case "call": return call(r);
      case "note": { const d = el("div", "note"); d.appendChild(document.createTextNode(r.lead + " " + r.text)); return d; }
      case "notice": return r.divider ? el("div", "rule", r.text) : el("div", "notice", r.text);
      case "denied": return el("div", "denied", r.line);
    }
    return el("div");
  }

  // The thinking line: a ticking glyph, the word under a light sweep, the time, how to stop it.
  function think(w) {
    const d = el("div", "think");
    const g = el("span", "glyph", reduced() ? "●" : SPIN[0]);
    g.dataset.spin = "think";
    d.appendChild(g);
    d.appendChild(el("span", "shimmer", w.label));
    const meta = el("span", "meta");
    const time = el("span", "elapsed");
    meta.appendChild(time);
    if (w.tokens) meta.appendChild(el("span", null, w.tokens));
    const stop = el("span");
    stop.appendChild(el("kbd", null, "esc")); stop.appendChild(document.createTextNode(" ")); stop.appendChild(el("kbd", null, "esc")); stop.appendChild(document.createTextNode(" stop"));
    meta.appendChild(stop);
    d.appendChild(meta);
    return d;
  }

  function tick() {
    if (!working || !workingEl) return;
    const s = Math.floor((working.elapsed_ms + performance.now() - working.at) / 1000);
    // As the core's `activity::clock`: 0:14, 12:05, from an hour 1h02.
    const said = s < 3600 ? Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0") : Math.floor(s / 3600) + "h" + String(Math.floor(s / 60) % 60).padStart(2, "0");
    const e = workingEl.querySelector(".elapsed");
    if (e.textContent !== said) e.textContent = said;
  }

  // A row's JSON without its times.
  const untimed = r => JSON.stringify(r, (k, v) => (k === "time" ? undefined : v));

  const atFoot = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 24;

  // What the app pushes: rows changed (by id) and the order of all of them, the working line.
  window.chat = patch => {
    const follow = atFoot() && !anchor;
    const kept = anchor && rows.get(anchor.id);
    const was = kept ? kept.el.getBoundingClientRect().top : 0;
    if (patch.reset || patch.key !== key) { rows.clear(); stream.textContent = ""; workingEl = null; droppedEl = null; }
    key = patch.key;
    revision = patch.revision;
    still = patch.still;
    document.body.classList.toggle("still", still);
    for (const [id, r] of Object.entries(patch.rows)) {
      const old = rows.get(id);
      const e = row(r);
      // Only a clock moved: its words change in place, so a selection or scroll in the row stays.
      const before = old && old.el.querySelectorAll("[data-time]"), after = e.querySelectorAll("[data-time]");
      if (old && untimed(old.r) === untimed(r) && before.length === after.length) {
        before.forEach((t, n) => { if (t.textContent !== after[n].textContent) t.textContent = after[n].textContent; });
        old.r = r;
        continue;
      }
      if (old) old.el.replaceWith(e);
      rows.set(id, { el: e, r });
    }
    const order = patch.order.map(String);
    const on = new Set(order);
    for (const [id, r] of rows) if (!on.has(id)) { r.el.remove(); rows.delete(id); }
    // Its count as of this push; gone at none.
    if (droppedEl && !patch.dropped) { droppedEl.remove(); droppedEl = null; }
    if (patch.dropped) {
      droppedEl = droppedEl || el("div", "dropped");
      droppedEl.textContent = patch.dropped + " earlier entries are not kept here; the session's file has them.";
    }
    let at = 0;
    const place = e => { if (stream.children[at] !== e) stream.insertBefore(e, stream.children[at] || null); at++; };
    if (patch.dropped && droppedEl) place(droppedEl);
    for (const id of order) place(rows.get(id).el);
    if (workingEl) workingEl.remove();
    working = patch.working ? { ...patch.working, at: performance.now() } : null;
    workingEl = working ? think(working) : null;
    if (workingEl) { stream.appendChild(workingEl); tick(); }
    if (kept && rows.get(anchor.id)) scroll.scrollTop += rows.get(anchor.id).el.getBoundingClientRect().top - was;
    else if (follow) scroll.scrollTop = scroll.scrollHeight;
    anchor = null;
    report();
  };

  // Where each control is, in the page's points, the part on show: the app's sneak labels and tests.
  let reporting = false;
  function report() {
    if (reporting) return;
    reporting = true;
    requestAnimationFrame(() => {
      reporting = false;
      const view = scroll.getBoundingClientRect(), out = [];
      for (const e of stream.querySelectorAll("[data-control]")) {
        const r = e.getBoundingClientRect();
        const top = Math.max(r.top, view.top), bottom = Math.min(r.bottom, view.bottom);
        const left = Math.max(r.left, view.left), right = Math.min(r.right, view.right);
        if (bottom - top > 1 && right - left > 1) out.push([e.dataset.control, left, top, right - left, bottom - top]);
      }
      post({ t: "controls", rects: out });
    });
  }
  scroll.addEventListener("scroll", report, { passive: true });
  addEventListener("resize", report);

  // The user's clicks: a group's head, a call's row, a link. The app opens and closes; the page
  // opens a group at once (the app's redraw agrees) and keeps what was clicked where it was.
  stream.addEventListener("click", e => {
    const link = e.target.closest("a[data-link]");
    if (link) {
      e.preventDefault();
      const say = link.closest("[data-say]");
      if (say) post({ t: "link", id: +say.dataset.say, n: +link.dataset.link, cmd: e.metaKey });
      return;
    }
    const head = e.target.closest("summary");
    if (head) {
      const g = head.parentElement;
      anchor = { id: g.dataset.group };
      post({ t: "group", id: +g.dataset.group });
      return;
    }
    const r = e.target.closest(".call[data-row]");
    if (r && !getSelection().toString()) {
      const top = r.closest("[data-group]") || r.parentElement.closest(".stream > *") || r;
      anchor = { id: (top.dataset.group || top.dataset.row || r.dataset.row) };
      post({ t: "row", id: +r.dataset.row });
    }
  });

  // Spinners at 10 fps; still under Reduce Motion (a still ● for the thinking glyph, ⠿ for a call).
  let frame = 0;
  setInterval(() => {
    tick();
    if (reduced()) { for (const s of document.querySelectorAll("[data-spin]")) s.textContent = s.dataset.spin === "think" ? "●" : "⠿"; return; }
    frame++;
    for (const s of document.querySelectorAll("[data-spin]")) s.textContent = SPIN[frame % SPIN.length];
  }, 100);

  post({ t: "ready" });
})();
