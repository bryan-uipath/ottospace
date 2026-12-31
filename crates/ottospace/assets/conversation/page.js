// The conversation's transcript and composer, drawn from what the app pushes (`window.chat`).
// Every word a model or tool wrote goes in as text (textContent), never as markup. What the user's
// hand does goes back as one of a closed set of messages (`post`); the app checks each. The draft
// is the app's: keys go to the app, which pushes the draft back; the page only draws it.
"use strict";
(() => {
  // Measuring (`OTTOSPACE_CHAT_TRACE`: the app sets `__trace`): stages in epoch µs, the app's clock.
  const T = () => (performance.timeOrigin + performance.now()) * 1000;
  const trace = (ev, f) => { if (window.__trace) console.log("ottospace-trace:" + JSON.stringify({ ev, us: T(), ...f })); };
  window.__ping = r => trace("pong", { r });
  const SPIN = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";
  // No account_switch: how to get Try another account.
  const UNSET = "Set account_switch in settings.json to try another account";
  // A resume's local time, as the native line's (`finish::resume_time`): 16:41, or Mon 16 Nov 16:41.
  const when = ms => {
    const d = new Date(ms), pad = n => String(n).padStart(2, "0"), hm = pad(d.getHours()) + ":" + pad(d.getMinutes());
    if (d.toDateString() === new Date().toDateString()) return hm;
    const day = d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" }).replace(",", "");
    return day + " " + hm;
  };
  // Braille cell with n dots lit, filled column by column (1,2,3,7 then 4,5,6,8): the mockup's.
  const BITS = [0x01, 0x02, 0x04, 0x40, 0x08, 0x10, 0x20, 0x80];
  const cells = n => { let out = ""; for (; n > 0; n -= 8) out += String.fromCharCode(0x2800 + BITS.slice(0, Math.min(n, 8)).reduce((a, b) => a | b, 0)); return out; };
  const scroll = document.getElementById("scroll"), stream = document.getElementById("stream"), foot = document.getElementById("foot");
  const headBox = document.getElementById("head");
  const asksBox = document.getElementById("asks");
  const slipBox = document.getElementById("slip");
  const SVG = "http://www.w3.org/2000/svg";
  // Each row's element and the JSON it was drawn from, by id.
  const rows = new Map();
  let key = "", revision = 0, still = false, quiet = false, working = null, workingEl = null, droppedEl = null, said = null, saidEl = null, composer = null;
  // The permission card waiting first (`card`), drawn over the composer.
  let card = null, ask = null, menu = null;
  // The push whose draft the composer shows: its places are measured on it.
  let footSerial = 0;
  // A kept conversation pane's page (`patch.kept`), not the shown one's.
  let keptPage = false;
  // Each pasted image's thumbnail (a `data:` URL), by id: sent once.
  const thumbs = new Map();
  // Each look's picture made small (`src`, `w`, `h`), by its entry's id: sent once.
  const lookPics = new Map();
  // The shelf's pictures (a `data:` URL), by `<task>:<n>`: sent once, never changed.
  const proofThumbs = new Map();
  // The row the user's click opened or closed, and where it was: kept in place after the redraw.
  let anchor = null;
  // Groups the user opened or closed, drawn so at once (each closed group's calls are here), by
  // id: until a push says the app read that click (`clicks`), then as the push has it.
  const held = new Map();
  let clicks = 0;

  // Each says whose page it was and the revision drawn: a click heard after a switch, or on a row
  // changed since, is refused, not read as the next one's.
  const post = m => console.log("ottospace-chat:" + JSON.stringify({ ...m, key, rev: revision }));
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const icon = (name, cls) => { const s = document.createElementNS(SVG, "svg"); s.setAttribute("class", cls); const u = document.createElementNS(SVG, "use"); u.setAttribute("href", "#i-" + name); s.appendChild(u); return s; };
  const reduced = () => still || matchMedia("(prefers-reduced-motion: reduce)").matches;
  // Spinners' shared frame (10 fps, the interval's). A spinner made by a push starts on it, not on
  // frame 0: pushes many a second (streaming) would otherwise flick it back and spin it fast.
  let frame = 0;
  const spun = (kind, calm = reduced()) => calm ? (kind === "think" ? "●" : "⠿") : SPIN[frame % SPIN.length];
  // The header's motion: Reduce Motion alone (`still` also stills a working line while a card waits).
  let calm = false;
  const headStill = () => calm || matchMedia("(prefers-reduced-motion: reduce)").matches;
  // A control the app knows by its native id (sneak labels, tests' clicks).
  const ctl = (e, id) => { e.dataset.control = id; return e; };

  // A call's status cell: a running one spins, a done one is a still ⠿, a failed one a red ⠿.
  function dm(state) {
    const d = el("span", "dm " + (state === "running" ? "run" : state === "failed" ? "fail" : "ok"), state === "running" ? spun("") : "⠿");
    if (state === "running") d.dataset.spin = "";
    return d;
  }

  function spans(parent, list) {
    for (const s of list) {
      let e;
      if (s.a != null) {
        // A path in code that opens (`~/r/index.html`): still code, inside its link.
        e = s.c ? el("a") : el("a", null, s.t);
        if (s.c) e.appendChild(el("code", null, s.t));
        e.dataset.link = s.a; if (s.raw) e.title = s.raw;
      }
      else if (s.c) e = el("code", null, s.t);
      else e = document.createTextNode(s.t);
      let w = e;
      if (s.b) { const b = el("strong"); b.appendChild(w); w = b; }
      if (s.i) { const i = el("em"); i.appendChild(w); w = i; }
      if (s.s) { const d = el("del"); d.appendChild(w); w = d; }
      parent.appendChild(w);
    }
  }

  // A Copy, as the brief's: what the app copies is its own (`Ask::Copy`), never the page's text.
  function copyBtn(id, of, title, cls) {
    const b = el("span", "ib " + (cls || "copy"));
    b.title = title; b.dataset.copy = of; b.dataset.id = id;
    if (!cls) b.appendChild(icon("copy", "ic"));
    return b;
  }
  // A message's Copy and Copy as Markdown, over its top right while hovered.
  function copies(d, id) {
    const w = el("span", "copies");
    w.appendChild(ctl(copyBtn(id, "plain", "Copy as plain text (or select part of it and ⌘C)"), "chat-copy:" + key + ":" + id));
    w.appendChild(ctl(copyBtn(id, "md", "Copy as Markdown, as its author wrote it", "md"), "chat-copy-md:" + key + ":" + id));
    d.prepend(w);
  }

  // `pics` counts a reply's pictures in the order the app lists them: a click names one by number;
  // `codes` its code blocks, alike.
  function blocks(parent, list, pics) {
    for (const b of list) {
      switch (b.k) {
        case "p": { const p = el("p"); spans(p, b.s); parent.appendChild(p); break; }
        case "h": { const h = el("h" + Math.min(Math.max(b.l | 0, 1), 6)); spans(h, b.s); parent.appendChild(h); break; }
        case "code": {
          const pre = el("pre");
          if (b.label) pre.appendChild(el("span", "label", b.label));
          const code = pre.appendChild(el("code"));
          for (const [text, colour] of b.runs) code.appendChild(el("span", null, text)).style.color = colour || "";
          if (b.more) pre.appendChild(el("span", "cut", "\n… " + b.more + " more lines"));
          // A question's or a post's code has no Copy: the app copies a reply's by its row.
          if (pics.bare) { parent.appendChild(pre); break; }
          const c = pics.codes++;
          const copy = ctl(copyBtn(pics.id, "code", "Copy the code (or select part of it and ⌘C)"), "chat-code-copy:" + key + ":" + pics.id + ":" + c);
          copy.dataset.n = c;
          const w = el("div", "codebox"); w.appendChild(pre); w.appendChild(copy);
          parent.appendChild(w); break;
        }
        case "quote": { const q = el("blockquote"); blocks(q, b.b, pics); parent.appendChild(q); break; }
        case "list": {
          const l = el(b.start != null ? "ol" : "ul");
          if (b.start != null) l.start = b.start;
          for (const item of b.items) {
            const li = el("li", item.task != null ? "task" : null);
            if (item.task != null) li.appendChild(document.createTextNode(item.task ? "☑ " : "☐ "));
            blocks(li, item.b, pics);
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
        case "img": {
          const n = pics.n++;
          if (!b.pic) { parent.appendChild(el("p", "cut", "[image: " + b.alt + "]")); break; }
          const img = ctl(el("img", "pic"), "chat-picture:" + key + ":" + pics.id + ":" + n);
          img.src = b.pic.src; img.alt = b.alt; img.width = b.pic.w; img.height = b.pic.h; img.dataset.pic = n;
          if (b.pic.anim) img.dataset.anim = "";
          img.title = "Show it big";
          parent.appendChild(img); break;
        }
        case "hr": parent.appendChild(el("hr")); break;
        case "notes": for (const n of b.notes) { const d = el("div", "cut", "[" + n.n + "] "); blocks(d, n.b, pics); parent.appendChild(d); } break;
        case "cut": parent.appendChild(el("p", "cut", "… " + b.blocks + " more blocks")); break;
      }
    }
  }

  // An edit's change: each file's path (a click reveals it, if the app checked it) and its lines.
  function diff(c) {
    const card = el("div", "diffcard");
    c.diff.files.forEach((f, n) => {
      const head = el("div", "dh");
      const p = el("span", "p" + (f.linked ? " link" : ""), f.path + (f.to ? " → " + f.to : ""));
      if (f.linked) { p.dataset.diffpath = n; p.dataset.call = c.id; }
      head.appendChild(p);
      if (f.what) head.appendChild(el("span", null, f.what));
      const counts = el("span", "n");
      counts.appendChild(el("span", "a", "+" + f.added)); counts.appendChild(document.createTextNode(" ")); counts.appendChild(el("span", "r", "−" + f.removed));
      head.appendChild(counts);
      card.appendChild(head);
      const body = el("div", "dl");
      for (const [sign, text] of f.lines) {
        const cls = sign === "+" ? "add" : sign === "−" ? "del" : sign === "@" ? "hunk" : "ctx";
        body.appendChild(el("div", "l " + cls, (sign === "@" ? "" : sign + " ") + text));
      }
      card.appendChild(body);
      if (f.more) card.appendChild(el("div", "more", "… " + f.more + " more lines"));
    });
    if (c.diff.more_files) card.appendChild(el("div", "more", "… " + c.diff.more_files + " more files"));
    return card;
  }

  // A `task_evidence` call: its piece's picture or lead, summary, commit and place; a click opens it.
  function proof(c) {
    const p = c.proof;
    const r = el("div", "call proof" + (c.sub ? " sub" : ""));
    r.dataset.row = c.id;
    ctl(r, "chat-proof:" + key + ":" + c.id);
    const lead = el("span", "plead" + (p.failing ? " fail" : p.verdict ? " pass" : ""), p.lead);
    if (p.kind === "screenshot") lead.dataset.proof = p.task + ":" + p.n;
    r.appendChild(lead);
    const desc = el("span", "desc");
    desc.appendChild(el("span", "words", p.label));
    if (p.snippet) desc.appendChild(el("code", null, p.snippet));
    r.appendChild(desc);
    r.appendChild(el("span", "dur", p.said));
    pictured(r);
    return r;
  }

  // A call whose row leads somewhere (`call_rows::Link`): what it did, how it stands; a click goes there.
  function link(c) {
    const l = c.link, r = el("div", "call proof" + (c.sub ? " sub" : "") + (l.goes ? "" : " still"));
    if (l.goes) { r.dataset.row = c.id; ctl(r, "chat-row:" + key + ":" + c.id); }
    r.appendChild(el("span", "plead", l.mark));
    const desc = el("span", "desc");
    desc.appendChild(el("span", "words", l.label));
    r.appendChild(desc);
    r.appendChild(el("span", "dur" + (l.lit ? " lit" : ""), l.said));
    return r;
  }

  // A proof row's lead becomes its picture once the app sent it.
  function pictured(root) {
    for (const s of root.querySelectorAll(".plead[data-proof]")) {
      const src = proofThumbs.get(s.dataset.proof);
      if (!src) continue;
      const i = el("img", "pthumb"); i.src = src; i.alt = "";
      s.replaceWith(i);
    }
  }

  function call(c) {
    if (c.proof) return proof(c);
    if (c.link) return link(c);
    const r = el("div", "call" + (c.sub ? " sub" : ""));
    r.dataset.row = c.id;
    ctl(r, "chat-row:" + key + ":" + c.id);
    r.appendChild(dm(c.state));
    const ic = icon(c.icon, "ic"); ic.appendChild(document.createElementNS(SVG, "title")).textContent = c.tool; r.appendChild(ic);
    const desc = el("span", "desc");
    const words = desc.appendChild(el("span", "words" + (c.mono ? " mono" : ""), c.file ? null : c.words));
    // The file it names: a click opens it beside; elsewhere on the row, the row.
    if (c.file) {
      words.appendChild(ctl(el("span", "file", c.words), "chat-file:" + key + ":" + c.id)).title = "Open it beside";
    }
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
    // Each with its Copy over its top right while hovered, as the native one's.
    const io = (part, text, title) => {
      const w = el("div", "io"); w.appendChild(el("div", "out" + (part === "in" ? " in" : ""), text));
      w.appendChild(ctl(copyBtn(c.id, part, title), "chat-io-copy:" + key + ":" + c.id + ":" + part));
      return w;
    };
    if (c.input) box.appendChild(io("in", c.input, "Copy the call's input (or select part of it and ⌘C)"));
    if (c.output) box.appendChild(io("out", c.output, "Copy what it printed (or select part of it and ⌘C)"));
    if (c.diff) box.appendChild(diff(c));
    return box;
  }

  function meter(g) {
    const m = el("span", "meter");
    m.appendChild(el("span", "ok", cells(g.done)));
    if (g.failed) m.appendChild(el("span", "fail", cells(g.failed)));
    if (g.running) { const r = el("span", "run", spun("")); r.dataset.spin = ""; m.appendChild(r); }
    return m;
  }

  function group(g) {
    const d = el("details", "group");
    d.open = held.has(String(g.id)) ? held.get(String(g.id)).open : g.open;
    d.dataset.group = g.id;
    const s = el("summary");
    ctl(s, "chat-group:" + key + ":" + g.id);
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
    // Closed, its calls are drawn too, hidden by the <details>: a click shows them in its own frame.
    const calls = el("div", "calls");
    for (const c of g.calls) calls.appendChild(call(c));
    d.appendChild(calls);
    return d;
  }

  // What the runner did that is no row of its own: a count, each kind under it.
  function activity(r) {
    const d = el("details", "group activity");
    d.open = held.has(String(r.id)) ? held.get(String(r.id)).open : r.open;
    d.dataset.group = r.id;
    const s = ctl(d.appendChild(el("summary")), "chat-activity:" + key + ":" + r.id);
    s.appendChild(el("span", "chev", "›"));
    s.appendChild(el("span", "what", "Runner activity · " + r.count));
    for (const line of r.did) d.appendChild(el("div", "note", line));
    return d;
  }

  // A run of the task's uses of an app pane: the robot, the app, each step a chip (`Clicked ×2`),
  // the pane (0: a window in none); refused, why. Kept in the audit, a click shows it there: a chip its own use, the row its first.
  function uses(r) {
    const d = el("div", "uses" + (r.refused == null ? "" : " refused"));
    d.appendChild(icon("robot", "ic"));
    d.appendChild(el("span", "app", r.app));
    const steps = el("span", "steps");
    for (const [said, acts, opens] of r.steps) {
      const s = steps.appendChild(el("span", "step" + (acts ? " acts" : ""), said));
      if (opens == null) continue;
      goes(ctl(s, "chat-step:" + key + ":" + opens), opens);
      if (d.dataset.step == null) goes(d, opens);
    }
    d.appendChild(steps);
    d.appendChild(el("span", "pane", r.pane ? "pane " + r.pane : "its own window"));
    if (r.refused != null) d.appendChild(el("span", "why", "Refused: " + r.refused));
    // Its looks' pictures, each by its own entry's id.
    if (r.looks.length) { const looks = el("span", "looks"); for (const l of r.looks) looks.appendChild(shots({ id: l.id, said: l.said, pics: [lookPics.get(String(l.id))] })); d.appendChild(looks); }
    return d;
  }

  // A click on `e` shows use `id` in its task's audit.
  function goes(e, id) { e.dataset.step = id; e.title = "Show what it did"; }

  // A turn's acts in the desktop's windows, at its end.
  function acted(r) {
    const d = ctl(el("div", "acted"), "chat-acted:" + key + ":" + r.opens);
    d.appendChild(icon("robot", "ic"));
    d.appendChild(el("span", "", r.said));
    d.appendChild(el("span", "", "→"));
    goes(d, r.opens);
    return d;
  }

  // A message's images under its words (or a look's picture), by place: a thumbnail once read, else its number
  // (`false`, a capture not read: nothing).
  function shots(r) {
    const s = el("div", "shots"); s.dataset.you = r.id;
    r.pics.forEach((p, n) => {
      if (p === false) return;
      if (!p) { s.appendChild(ctl(el("span", "shot-n", "Image " + (n + 1)), "chat-image:" + key + ":" + r.id + ":" + n)); return; }
      const img = ctl(el("img", "shot"), "chat-image:" + key + ":" + r.id + ":" + n);
      img.src = p.src; img.alt = r.said || "Image " + (n + 1); img.width = p.w; img.height = p.h; img.dataset.pic = n;
      if (p.anim) img.dataset.anim = "";
      img.title = (r.said ? r.said + " · " : "") + "Show it big";
      s.appendChild(img);
    });
    return s;
  }

  // A waiting row's question under its words (`RowAsks`): why, what its button does, its buttons.
  function rowAsks(a) {
    const box = el("div", "amsg-q");
    if (a.why) box.appendChild(el("div", null, "Why: “" + a.why + "”"));
    box.appendChild(el("div", null, a.advice));
    const acts = el("div", "amsg-a");
    const button = (act, cls) => {
      const b = ctl(el("button", "c8-btn " + cls, act.label), "chat-" + a.of + ":" + key + ":" + a.id + ":" + act.name);
      b.addEventListener("mousedown", e => { if (e.button === 0) e.preventDefault(); });
      b.addEventListener("click", () => post({ t: "row-ask", of: a.of, id: a.id, do: act.name }));
      acts.appendChild(b);
    };
    // Drawn dimmed while it cannot go: Decline never slides under a click meant for it.
    if (a.ready) button(a.act, "prim");
    else { const b = el("button", "c8-btn", a.act.label); b.disabled = true; b.style.opacity = ".5"; acts.appendChild(b); }
    button(a.refuse, "deny");
    return [box, acts];
  }

  // A message between agents, or a waiting row (`FootRow`): the robot in its sender's colour, who, its words.
  function message(r) {
    const d = el("div", "amsg"), ic = icon("robot", "ic"), b = el("div", "amsg-b"), h = el("div", "amsg-h");
    ic.style.color = r.colour;
    d.appendChild(ic);
    const who = h.appendChild(el("span", "amsg-w"));
    // Who it is from or to: a click opens that conversation.
    if (r.goes) {
      const to = ctl(el("span", "amsg-to", r.who + " →"), "chat-row:" + key + ":" + r.id);
      to.dataset.row = r.id; to.title = "Open this conversation";
      who.appendChild(to);
    } else who.textContent = r.who;
    if (r.status) h.appendChild(el("span", "amsg-s", r.status));
    b.appendChild(h);
    if (r.reply) b.appendChild(el("div", "amsg-h", r.reply));
    const words = el("div", "amsg-t", r.text);
    if (r.asks) {
      // One box for the words and the question: a small pane scrolls both, its buttons in view.
      const said = b.appendChild(el("div", "amsg-in")), [box, acts] = rowAsks(r.asks);
      said.append(words, box);
      b.appendChild(acts);
    } else b.appendChild(words);
    d.appendChild(b);
    return d;
  }

  // What waits for the user, docked over the composer; each one's scroll kept as it is drawn anew.
  function drawAsks(list) {
    const at = asksBox.scrollTop;
    asksBox.textContent = "";
    if (list.length) ctl(asksBox, "chat-asks:" + key); else delete asksBox.dataset.control;
    for (const r of list) {
      const d = asksBox.appendChild(message(r));
      d.querySelector(".amsg-a").appendChild(el("span", "amsg-more", "↑ Scroll its words for the rest"));
    }
    cutAsks();
    asksBox.scrollTop = at;
  }

  // Words out of view are said, so none is sent half read: asked again at each new size.
  function cutAsks() {
    for (const d of asksBox.children) {
      const cut = [".amsg-t", ".amsg-in"].some(of => { const t = d.querySelector(of); return t.scrollHeight > t.clientHeight + 1; });
      d.querySelector(".amsg-more").hidden = !cut;
    }
  }

  // A board (`board::Board`): its steps, then each speaker's posts, in their colours, or a line for
  // each thing that happened. Folded as a group of calls, but one that holds words for Send. A long
  // post shows its start until its Show all; `whole`: those shown whole.
  const whole = new Set();
  function board(r) {
    const d = el("details", "group board");
    d.open = held.has(String(r.id)) ? held.get(String(r.id)).open : r.open;
    d.dataset.group = r.id;
    const s = d.appendChild(el("summary", r.held ? "still" : null));
    if (!r.held) ctl(s, "chat-group:" + key + ":" + r.id);
    s.appendChild(el("span", "chev", r.held ? "" : "›"));
    const what = s.appendChild(el("span", "what"));
    for (const [text, colour] of r.what) what.appendChild(el("span", null, text)).style.color = colour || "";
    s.appendChild(el("span", "meta")).appendChild(el("span", null, r.meta + (r.time ? " · " + r.time : ""))).dataset.time = "";
    d.appendChild(rounds(r.steps));
    if (r.lines.length) {
      const list = d.appendChild(lineList(r.lines, key + ":" + r.id, n => "chat-line:" + key + ":" + r.id + ":" + n));
      if (r.held) list.appendChild(sendOrDrop((e, act) => dispatchCtl(e, r.held.ask, act), "nothing is sent until you press Send"));
      return d;
    }
    const posts = d.appendChild(el("div", "posts"));
    r.posts.forEach((p, i) => posts.appendChild(boardPost(r, p, i)));
    if (r.note) posts.appendChild(el("div", "note", r.note));
    return d;
  }
  function rounds(list) {
    const steps = el("div", "rounds");
    for (const step of list) steps.appendChild(el("span", step.state, step.name));
    return steps;
  }
  // What happened (`board::Line`), in order: a click opens a line, to its exact text or to plain words with that
  // one click further (`raw`). Every word is
  // text, never markup: a model's or another person's. `lineOpen`: those open, by name.
  const lineOpen = new Set();
  function lineList(lines, name, control) {
    const list = el("div", "posts lines");
    lines.forEach((l, n) => list.appendChild(line(l, name + ":" + (l.name ?? n), control(n))));
    return list;
  }
  function line(l, name, control) {
    const opens = l.facts.length || l.tasks.length || l.body != null || l.left != null;
    const d = el("details", "line " + l.look + (opens ? "" : " flat"));
    d.open = !!opens && lineOpen.has(name);
    d.dataset.line = name;
    const s = d.appendChild(ctl(el("summary"), control));
    s.appendChild(icon(l.icon, "ic"));
    const text = s.appendChild(el("span", "lt", l.text));
    if (l.quiet) { text.appendChild(document.createTextNode(" ")); text.appendChild(el("span", "q", l.quiet)); }
    s.appendChild(el("span", "d", l.time));
    if (l.facts.length) {
      const facts = d.appendChild(el("div", "facts"));
      for (const [k, v] of l.facts) { facts.appendChild(el("span", "k", k)); facts.appendChild(el("span", null, v)); }
    }
    // A list's tasks: how each stands, its title, its repository dimmer.
    if (l.tasks.length) {
      const tasks = d.appendChild(el("div", "facts"));
      for (const [state, title, repo] of l.tasks) {
        tasks.appendChild(el("span", "k", state));
        const t = tasks.appendChild(el("span", null, title));
        if (repo) t.append(" ", el("span", "repo", repo));
      }
    }
    if (l.body != null) d.appendChild(el("pre", null, l.body));
    if (l.left != null) d.appendChild(el("div", "left", l.left));
    // Its exact words, fence and all, said to be so.
    if (l.raw != null) {
      const r = d.appendChild(el("details", "raw"));
      r.dataset.line = name + ":raw";
      r.open = lineOpen.has(r.dataset.line);
      r.appendChild(ctl(el("summary", null, "Exact text the dispatcher was given"), control + ":raw"));
      r.appendChild(el("pre", null, l.raw));
    }
    return d;
  }
  // A click on a line's head: its <details> opens after this, and is so when drawn again. False: none's.
  function lineClick(e) {
    const s = e.target.closest(".line > summary, .raw > summary");
    if (!s) return false;
    const d = s.parentElement;
    if (d.classList.contains("flat")) e.preventDefault();
    else if (d.open) lineOpen.delete(d.dataset.line); else lineOpen.add(d.dataset.line);
    return true;
  }
  function sendOrDrop(control, hint) {
    const acts = el("div", "c8-acts");
    acts.appendChild(control(el("button", "c8-btn prim", "Send"), "send"));
    acts.appendChild(control(el("button", "c8-btn deny", "Drop"), "drop"));
    acts.appendChild(el("span", "hint", hint));
    return acts;
  }
  function boardPost(r, p, i) {
    const d = el("div", "amsg post" + (p.n == null ? " pend" : ""));
    d.style.setProperty("--who", p.colour);
    d.appendChild(icon("robot", "ic bot"));
    const b = d.appendChild(el("div", "amsg-b")), h = b.appendChild(el("div", "amsg-h")), w = h.appendChild(el("span", "amsg-w"));
    if (p.n != null) w.appendChild(el("span", "no", "#" + p.n));
    w.appendChild(el("b", null, p.who));
    if (p.to) w.appendChild(document.createTextNode(" → " + p.to));
    if (p.status) h.appendChild(el("span", "amsg-s", p.status));
    const words = b.appendChild(el("div", "say"));
    words.dataset.say = r.id;
    blocks(words, p.blocks, { n: 0, bare: true });
    const name = key + ":" + i;
    if (p.long && !whole.has(name)) {
      words.classList.add("clip");
      const more = b.appendChild(el("span", "act more", "Show all"));
      more.addEventListener("click", () => { whole.add(name); words.classList.remove("clip"); more.remove(); report(); });
    }
    return d;
  }

  function row(r) {
    switch (r.kind) {
      case "board": return board(r);
      case "rule": return el("div", "rule said", r.text);
      case "you": { const d = el("div", "you"); d.appendChild(el("span", "lbl", "You")); d.appendChild(document.createTextNode(r.text)); if (r.pics) d.appendChild(shots(r)); copies(d, r.id); return d; }
      case "message": return ctl(message(r), "chat-message:" + key + ":" + r.id);
      case "say": { const d = el("div", "say"); d.dataset.say = r.id; blocks(d, r.blocks, { n: 0, codes: 0, id: r.id }); if (r.streaming) d.appendChild(el("span", "streaming", "…")); copies(d, r.id); return d; }
      case "group": return group(r);
      case "activity": return activity(r);
      case "call": return call(r);
      case "note": { const d = el("div", "note"); d.appendChild(document.createTextNode(r.lead + " " + r.text)); return d; }
      case "notice": return r.divider ? el("div", "rule", r.text) : el("div", r.move ? "notice move " + r.move.at : "notice", r.text);
      case "uses": return uses(r);
      case "acted": return acted(r);
      case "denied": return el("div", "denied", r.line);
      case "answer": return r.stale ? staleCard(r) : answered(r);
    }
    return el("div");
  }

  // ---- A dispatcher's ask: its Send and Drop ----

  // The answers whose mark was drawn: it plays once, as it lands.
  const sealed = new Set();
  const dispatchCtl = (e, d, act) => { e.dataset.dispatch = act; e.dataset.dask = d; return ctl(e, "chat-dispatch:" + key + ":" + act); };
  stream.addEventListener("mousedown", e => {
    const t = e.button === 0 && e.target.closest("[data-dispatch]");
    if (!t) return;
    e.preventDefault();
    post({ t: "dispatch", id: +t.dataset.dask, do: t.dataset.dispatch });
  });

  // ---- Ask's card (`ask`, `Model::ask_slip`): the slip alone, its steps and lines a board's ----

  // Its box (`ask-slip`, the panel's size), each line drawn, and its controls, for the app and tests.
  const slipPart = (e, name) => ctl(e, name ? "ask-slip:" + name : "ask-slip");
  const slipCtl = (e, s, act) => { e.dataset.slip = act; e.dataset.sask = s.id; return slipPart(e, act); };
  function slipMeter(a) {
    const m = el("span", "lvl");
    for (let i = 0; i < 5; i++) { const b = el("i", i < a.meter ? "on" : null); b.style.height = 4 + 2 * i + "px"; m.appendChild(b); }
    return m;
  }
  // How long the card still shows (`Life`), its words and its bar: a receipt's runs down, a
  // proposal's steps each second (half a minute of frames for nothing else).
  function slipLife(s) {
    const l = s.life, v = el("span", "life", !l ? "" : l.paused ? "paused"
      : (l.keeps ? "moves to Needs you" : "closes") + " in " + l.left + " s");
    if (!l) return [v];
    const bar = el("i", "lifebar" + (l.keeps ? " warn" : "") + (s.held || l.paused || reduced() ? "" : " run"));
    bar.style.setProperty("--a", l.left / l.of);
    bar.style.setProperty("--b", Math.max(0, l.left - 1) / l.of);
    return [slipPart(v, "life"), bar];
  }
  let slipDrawn = "";
  // The card is one element while Ask is open: a step changes what is in it, and its height eases to the
  // new one, its top edge and width where they were. `slipWrap` is what the panel shows (`ask-slip`): the
  // card and room round it for its glow, never smaller than the card while it moves.
  let slipWrap = null, slipCard = null;
  // The height it eases to; null at rest.
  let slipTo = null;
  function slipFit(was) {
    // Its own height, whatever it eases through: drawn again on the way, it goes on.
    const now = Math.round(slipCard.lastFlow.offsetTop + slipCard.lastFlow.offsetHeight + 2 * slipCard.clientTop);
    if (slipTo !== null && Math.abs(now - slipTo) < 2) return;
    slipCard.style.cssText = "";
    slipWrap.style.height = "";
    slipTo = null;
    if (!was || reduced() || Math.abs(now - was) < 2) return;
    slipTo = now;
    slipWrap.style.height = slipWrap.offsetHeight + Math.max(0, was - now) + "px";
    slipCard.style.height = was + "px";
    slipCard.offsetHeight;
    slipCard.style.transition = "height .2s cubic-bezier(.2,.8,.2,1)";
    slipCard.style.height = now + "px";
  }
  const slipFitted = e => {
    if (e.target !== slipCard || e.propertyName !== "height") return;
    slipTo = null;
    slipCard.style.cssText = "";
    slipWrap.style.height = "";
    report();
  };
  // Dispatched: the mark flies off along the top edge and confetti falls from the seal, once. An idea
  // kept: stars. Over a card already drawn as done; it takes no click.
  function slipCheer(kind) {
    const cheer = el("div", "cheer " + kind);
    if (kind === "go") cheer.appendChild(el("i", "comet"));
    const n = kind === "go" ? 18 : 9;
    for (let i = 0; i < n; i++) {
      const p = el("i", "bit b" + i % 5, kind === "idea" ? "✦" : null), turn = (i / n) * 2 * Math.PI, far = 26 + (i * 37) % 44;
      p.style.setProperty("--x", Math.cos(turn) * far * 1.6 + "px");
      p.style.setProperty("--y", Math.sin(turn) * far * .6 + 14 + "px");
      p.style.setProperty("--r", (i * 97) % 360 + "deg");
      cheer.appendChild(p);
    }
    slipWrap.appendChild(cheer);
    setTimeout(() => cheer.remove(), 1100);
  }
  // Where typing goes, always said in one place: to the card, the app in front, or ottospace's pane.
  const AT = { here: "keys here", app: "keys in your app", pane: "keys in your pane" };
  // What moves while a step stays: its time left, its seconds, the meter as you talk.
  function slipMoves(a) {
    const s = a.slip, parts = s.life ? slipLife(s) : [];
    if (s.step === "asking") parts.push(el("span", "slip-time", s.time));
    if (s.step === "listening" && a.meter != null) parts.push(slipMeter(a), el("span", "slip-time", a.clock));
    return parts;
  }
  function drawSlip(a) {
    const s = a && a.slip;
    // Only those moved: the rest stays, its scroll and shimmer too.
    const drawn = s ? JSON.stringify({ ...a, meter: a.meter != null, clock: 0, slip: { ...s, life: !!s.life, time: 0 } }) : "";
    if (s && drawn === slipDrawn) {
      const moves = slipMoves(a), old = moves.map(e => slipBox.querySelector("." + e.classList[0]));
      if (old.every(Boolean)) {
        moves.forEach((e, i) => old[i].replaceWith(e));
        if (s.step === "listening") slipBox.querySelector(".dmark").style.setProperty("--loud", (a.meter || 0) / 5);
        return;
      }
    }
    slipDrawn = drawn;
    if (!s) { slipBox.textContent = ""; slipWrap = slipCard = slipTo = null; return; }
    if (!slipWrap || !slipWrap.isConnected) {
      slipBox.textContent = "";
      slipTo = null;
      slipWrap = slipPart(el("div", "slip-wrap"));
      slipCard = el("div");
      slipCard.addEventListener("transitionend", slipFitted);
      slipWrap.appendChild(slipCard);
      slipBox.appendChild(slipWrap);
    }
    const was = slipCard.childElementCount ? slipCard.getBoundingClientRect().height : 0;
    const held = s.held, listening = s.step === "listening", asking = s.step === "asking";
    const done = s.step === "done", failed = s.step === "failed", keys = a.keys || {};
    // Where the reader was in this ask's lines: from the one open, as others may join above it.
    const place = list => list.scrollTop - (list.querySelector(".line[open]")?.offsetTop ?? list.offsetTop);
    const read = slipCard.querySelector(".lines"), from = read && read.dataset.ask === String(s.id) ? place(read) : null;
    slipCard.className = "c8-card slip " + s.step + (held ? " wait" : "") + (keys.at === "here" ? " here" : "");
    slipCard.textContent = "";
    // The head says the step in words: what it asks, does or did.
    const head = el("div", "slip-head");
    const fresh = done && !sealed.has("a" + s.id + s.status) && !reduced();
    let mark;
    if (done || failed) mark = slipPart(el("span", "seal" + (failed ? " no" : "") + (fresh ? " in" : ""), failed ? "×" : "✓"), "seal");
    else mark = el("span", "dmark" + (listening ? " rec" : ""), listening ? "●" : "↳");
    if (listening) mark.style.setProperty("--loud", (a.meter || 0) / 5);
    head.appendChild(mark);
    head.appendChild(el("span", "slip-what" + (asking || s.step === "sent" ? " shimmer" : ""), asking ? s.line : s.status));
    if (a.loading) head.appendChild(el("span", "slip-side", "loading " + a.loading));
    const more = el("span", "slip-side end");
    if (listening || asking) more.append(...slipMoves(a));
    if (keys.at) more.appendChild(el("span", "keys-at " + keys.at, AT[keys.at]));
    more.appendChild(slipCtl(el("span", "ib", "×"), s, "close"));
    head.appendChild(more);
    slipCard.appendChild(head);
    if (s.steps.length) slipCard.appendChild(rounds(s.steps));
    if (s.replies) slipCard.appendChild(slipPart(el("div", "slip-note", s.replies), "replies"));
    if (s.about) slipCard.appendChild(slipPart(el("div", "slip-note about", s.about), "about"));
    let heard = null;
    if (listening) {
      heard = slipCard.appendChild(slipPart(el("div", "heard live slip-field", s.heard), "heard"));
      if (s.guess) heard.appendChild(el("i", null, (s.heard ? " " : "") + s.guess));
      heard.appendChild(el("span", "caret"));
      if (!s.heard && !s.guess) heard.appendChild(el("i", null, "Say what you need: work to start, a message, an idea…"));
    } else if (asking && s.heard) slipCard.appendChild(el("div", "heard slip-field", s.heard));
    const list = s.lines.length ? slipCard.appendChild(lineList(s.lines, "ask:" + s.id, n => "ask-slip:line:" + n)) : null;
    if (list) list.dataset.ask = s.id;
    // The foot, on every step: what can be done, each with its key, and how long it stays.
    const f = el("div", "slip-foot");
    const act = (label, name, key, prim) => {
      const b = el("button", "c8-btn" + (prim ? " prim" : ""), label);
      if (key) { b.appendChild(document.createTextNode(" ")); b.appendChild(el("kbd", null, key)); }
      f.appendChild(slipCtl(b, s, name));
    };
    const hint = (key, label) => { const h = el("span", "keyhint"); h.appendChild(el("kbd", null, key)); h.appendChild(document.createTextNode(" " + label)); f.appendChild(h); };
    if (held) { act(s.verb, "send", keys.go, true); if (s.offers.includes("here")) act(s.stay, "here"); if (s.offers.includes("task")) act("New task", "task"); act("Drop", "drop", keys.close); }
    for (const [task, name] of s.choices) act(name, "pick-" + task);
    if (s.offers.includes("open")) act("Open", "open");
    if (s.offers.includes("undo")) act("Undo", "undo");
    if (s.offers.includes("reply")) act("Reply", "reply", "⌘⌘", !asking && !s.choices.length);
    if (!held && s.offers.includes("task")) act("Make it a task", "task", keys.go);
    if (listening && keys.go) hint(keys.go, "ask");
    if (!held) act(listening || asking ? "Cancel" : "Close", "esc", keys.close);
    if (!listening && !asking) f.appendChild(slipLife(s)[0]);
    slipCard.lastFlow = slipCard.appendChild(f);
    if (s.life) slipCard.appendChild(slipLife(s)[1]);
    if (list) {
      // No taller than the page leaves it: the foot stays on the card.
      const rest = f.offsetTop + f.offsetHeight - list.offsetHeight;
      list.style.maxHeight = Math.max(80, Math.min(380, innerHeight - 42 - rest)) + "px";
      if (from !== null) list.scrollTop += from - place(list);
    }
    // Its newest words in view while it listens (the line scrolls past its cap).
    if (heard) heard.scrollTop = heard.scrollHeight;
    slipFit(was);
    // The one reward, for what it made, the first time it is drawn: never an answer or a filing on its way.
    if (done) sealed.add("a" + s.id + s.status);
    if (fresh && s.cheer) slipCheer(s.cheer);
  }
  slipBox.addEventListener("mousedown", e => {
    const t = e.button === 0 && e.target.closest("[data-slip]");
    if (!t) return;
    e.preventDefault();
    post({ t: "slip", id: +t.dataset.sask, do: t.dataset.slip });
  });

  // A line opened to read, one at a time (the card is small): the app keeps the card meanwhile.
  slipBox.addEventListener("click", e => {
    if (!lineClick(e)) return;
    const d = e.target.closest(".line"), list = d.parentElement;
    if (d.classList.contains("flat")) return;
    for (const other of list.children) if (other !== d && other.open) { other.open = false; lineOpen.delete(other.dataset.line); }
    post({ t: "slip", id: +list.dataset.ask, do: "read" });
    requestAnimationFrame(report);
  });

  // ---- Cards (mockup §8) ----

  // The request as lines: a command after a glowing `$`, any other field after its dim name.
  function request(lines, cls) {
    const q = el("div", "c8-req" + (cls ? " " + cls : ""));
    lines.forEach(([k, v], n) => {
      if (n) q.appendChild(document.createTextNode("\n"));
      if (k === "command") q.appendChild(el("span", "p", "$"));
      else if (k) q.appendChild(el("span", "k", k));
      q.appendChild(document.createTextNode((k ? " " : "") + v));
    });
    return q;
  }

  // An edit's request is its change: the path on top, its lines red and green.
  function changeReq(d) {
    const q = el("div", "c8-req");
    d.files.forEach((f, n) => {
      if (n) q.appendChild(document.createTextNode("\n"));
      // What it does beyond its lines, e.g. `every occurrence`: never left unsaid.
      q.appendChild(el("span", "k", f.path + (f.to ? " → " + f.to : "") + (f.what ? " · " + f.what : "")));
      for (const [sign, text] of f.lines) {
        q.appendChild(document.createTextNode("\n"));
        // The break between two edits.
        if (sign === "@") { q.appendChild(el("span", "k", "⋯")); continue; }
        if (sign === "+") q.appendChild(el("span", "a", "+ " + text));
        else if (sign === "−") q.appendChild(el("span", "r", "- " + text));
        else { q.appendChild(el("span", "k", " ")); q.appendChild(document.createTextNode(" " + text)); }
      }
      if (f.more) { q.appendChild(document.createTextNode("\n")); q.appendChild(el("span", "k", "… " + f.more + " more lines")); }
    });
    return q;
  }

  const cardHead = (icn, what, tool, more, waiting) => {
    const h = el("div", "c8-head");
    h.appendChild(icon(icn, "sic " + (waiting ? "wait" : "idle")));
    h.appendChild(el("span", "c8-what", what));
    h.appendChild(el("span", "c8-tool", tool));
    const m = el("span", "c8-more", more || null);
    m.appendChild(el("span", "led " + (waiting ? "warn" : "idle")));
    h.appendChild(m);
    return h;
  };
  const cardBtn = (cls, text, k, id, act) => {
    const b = el("span", "c8-btn" + (cls ? " " + cls : ""), text);
    b.appendChild(el("kbd", null, k));
    if (act) { ctl(b, "talk:" + id); b.dataset.card = act; }
    return b;
  };

  // The permission card waiting first: what it will do, the request, the agent's words and why it
  // asks, then the choice. ↵ is inert: an Allow is never a reflex.
  function cardEl(c) {
    const d = ctl(el("div", "c8-card wait"), "talk:chat-card");
    d.dataset.ticket = c.ticket;
    // A call's member: `bob wants to run a shell command`.
    const what = c.who ? c.who[0] + " wants to " + c.what[0].toLowerCase() + c.what.slice(1) : c.what;
    const head = d.appendChild(cardHead(c.who ? "robot" : c.icon, what, c.tool, c.more ? c.more + " more waiting" : "", true));
    if (c.who) { const i = head.querySelector(".sic"); i.setAttribute("class", "sic bot"); i.style.color = c.who[1]; }
    const req = c.diff ? changeReq(c.diff) : request(c.lines, c.cut != null ? "cut" : c.expanded ? "all" : "");
    d.appendChild(ctl(req, "talk:chat-card-payload"));
    if (c.cut != null) {
      const bar = el("div", "c8-cutbar");
      bar.appendChild(el("span", null, "Cut · " + c.cut.toLocaleString("en-US") + " bytes in all"));
      bar.appendChild(cardBtn("", "Show all", "s", "chat-show-all", "all"));
      d.appendChild(bar);
    }
    if (c.claim || c.why) {
      const says = el("div", "c8-says");
      if (c.claim) { says.appendChild(el("span", "k", (c.who ? c.who[0] : "The agent") + " says")); says.appendChild(el("span", "v", c.claim)); }
      if (c.why) { says.appendChild(el("span", "k", "Why it asks")); says.appendChild(el("span", "v dim", c.why)); }
      d.appendChild(says);
    }
    const acts = el("div", "c8-acts");
    const allow = cardBtn("allow" + (c.allowable ? "" : " off"), "Allow", "a", "chat-allow", c.allowable ? "allow" : null);
    if (!c.allowable) { ctl(allow, "talk:chat-allow"); allow.title = "Opens once you have seen all of it"; }
    acts.appendChild(allow);
    acts.appendChild(cardBtn("deny", "Deny", "d", "chat-deny", "deny"));
    if (!c.note) {
      if (c.can_note) acts.appendChild(cardBtn("", "Deny with a message", "m", "chat-deny-note", "note"));
      acts.appendChild(el("span", "hint", "↵ does nothing here"));
    }
    d.appendChild(acts);
    if (c.note) d.appendChild(noteEl(c.note));
    return d;
  }

  // The Deny's words, typed in the card: the app's field, its caret our own; ↵ denies with them.
  function noteEl(t) {
    const n = el("div", "c8-note");
    n.appendChild(el("span", "k", "Deny ·"));
    const box = ctl(el("span", "words" + (t.keys ? " keys" : "")), "talk:deny-note");
    box.appendChild(document.createTextNode(t.text.slice(0, t.caret)));
    box.appendChild(el("span", "caret"));
    box.appendChild(document.createTextNode(t.text.slice(t.caret)));
    if (!t.text) box.appendChild(el("span", "ph", "Why deny it?"));
    n.appendChild(box);
    const send = ctl(el("kbd", "send", "↵"), "talk:chat-deny-send");
    send.dataset.card = "send"; send.title = "Deny with this message · esc back";
    n.appendChild(send);
    return n;
  }

  // The question card waiting first: its tabs (several questions), the question, its options and
  // Other…, the two buttons. The cursor starts on the agent's recommendation; nothing is picked.
  function askEl(a) {
    const d = ctl(el("div", "c8-card wait"), "talk:chat-ask");
    d.dataset.ticket = a.ticket;
    // All but its buttons: scrolls whole in a pane too short for its parts' least heights.
    const top = d.appendChild(el("div", "c8-body"));
    const press = (e, act, tab, row) => { e.dataset.ask = act; if (tab != null) e.dataset.tab = tab; if (row != null) e.dataset.row = row; return e; };
    if (a.tabs.length) {
      const tabs = el("div", "c8-tabs");
      a.tabs.forEach(([name, done], n) => {
        const t = press(ctl(el("span", "c8-tab" + (!a.review && n === a.tab ? " on" : "")), "talk:chat-ask-tab:" + n), "tab", n);
        if (done) t.appendChild(el("span", "ck", "✓"));
        else if (!a.review && n === a.tab) t.appendChild(icon("ask", "sic wait"));
        t.appendChild(document.createTextNode(name));
        tabs.appendChild(t);
      });
      tabs.appendChild(press(ctl(el("span", "c8-tab rev" + (a.review ? " on" : ""), "Review"), "talk:chat-ask-tab:" + a.tabs.length), "tab", a.tabs.length));
      top.appendChild(tabs);
      const prog = el("div", "c8-prog");
      a.tabs.forEach(([, done], n) => prog.appendChild(el("i", done ? "done" : !a.review && n === a.tab ? "on" : null)));
      top.appendChild(prog);
    }
    if (a.who) { const w = top.appendChild(el("div", "c8-who")), i = w.appendChild(icon("robot", "sic bot")); i.style.color = a.who[1]; w.appendChild(document.createTextNode(a.who[0] + " asks")); }
    const named = JSON.stringify([a.by, a.run, a.ticket, a.tab]);
    // The question is its last block; what comes before it, context in a scroll box of its own.
    if (a.context && a.context.length) {
      const c = ctl(el("div", "c8-ctx say"), "talk:chat-ask-context");
      c.dataset.asked = named + ":context";
      blocks(c, a.context, { bare: true });
      top.appendChild(c);
    }
    // Words no block could be made of (a very long line) are plain, in the same scroll box.
    const q = el("div", "c8-q"), t = q.appendChild(el("div", a.asked ? "say" : "say plain", a.asked ? null : a.title));
    t.dataset.asked = named;
    if (a.asked) blocks(t, a.asked, { bare: true });
    q.appendChild(el("small", null, a.of + (a.more ? " · " + a.more + " more waiting" : "")));
    top.appendChild(q);
    // A task decision's proof, above its options.
    if (a.proof) { const p = shelf(a.proof, true); p.classList.add("c8-proof"); top.appendChild(p); }
    const opts = el("div", "c8-opts");
    a.rows.forEach((r, n) => {
      const id = "talk:chat-ask:" + a.tab + ":" + n;
      if (a.review) {
        const rv = press(ctl(el("div", "c8-rv" + (n === a.cursor ? " cur" : "")), id), "row", a.tab, n);
        rv.appendChild(el("span", "k", r.label));
        const v = el("span", "v");
        if (r.missing) v.appendChild(el("i", null, r.description)); else v.textContent = r.description;
        rv.appendChild(v);
        rv.appendChild(el("span", "go", n + 1 + " ›"));
        opts.appendChild(rv);
        return;
      }
      // Typing in Other…: a click in its words is the field's, never a pick.
      const o = ctl(el("div", "c8-opt" + (n === a.cursor ? " cur" : "")), id);
      if (!(r.other && n === a.cursor)) press(o, "row", a.tab, n);
      o.appendChild(el("span", "n", String(n + 1)));
      o.appendChild(el("span", "c8-mk" + (a.multi ? " sq" : "") + (r.picked ? " on" : ""), a.multi && r.picked ? "✓" : null));
      const body = el("span");
      if (r.other) {
        // On Other… the row is the field: the app's words, its caret our own.
        const t = r.other, box = ctl(el("span", "c8-other"), "talk:ask-other");
        box.appendChild(document.createTextNode(t.text.slice(0, t.caret)));
        if (t.keys) box.appendChild(el("span", "caret"));
        box.appendChild(document.createTextNode(t.text.slice(t.caret)));
        body.appendChild(box);
      } else {
        const l = el("span", "l", r.label);
        if (n === a.rows.length - 1) l.style.color = "var(--muted)";
        if (r.rec) l.appendChild(el("span", "badge", "rec"));
        body.appendChild(l);
        if (r.description) body.appendChild(el("span", "d", r.description));
      }
      o.appendChild(body);
      o.appendChild(el("span"));
      opts.appendChild(o);
    });
    top.appendChild(opts);
    const f = el("div", "c8-foot");
    f.appendChild(el("span", "hint", a.hint));
    f.appendChild(press(ctl(el("span", "c8-btn", a.decline), "talk:chat-ask-decline"), "decline"));
    const go = press(ctl(el("span", "c8-btn prim", a.submit), "talk:chat-ask-send"), "submit", a.tab);
    go.appendChild(el("kbd", null, "↵"));
    f.appendChild(go);
    d.appendChild(f);
    return d;
  }

  // The model's or effort's chip menu (mockup §8.4), opened upward over the transcript: nothing
  // moves. The one it runs on checked, the one picked for the next turn said, when a pick takes effect.
  function menuEl(m) {
    const d = ctl(el("div", "c8-menu c8-up"), "talk:menu");
    const h = el("div", "h");
    h.appendChild(el("span", null, m.head));
    d.appendChild(h);
    m.rows.forEach((r, n) => {
      const i = ctl(el("div", "c8-mi" + (n === m.selected ? " cur" : "")), "row-menu:" + n);
      i.dataset.menu = n;
      i.appendChild(el("span", "ck", r.on ? "✓" : null));
      const nm = el("span", "nm", r.name);
      // An agent: its colour.
      if (r.colour) {
        const dot = el("span", "c8-dot");
        dot.style.background = r.colour;
        nm.prepend(dot);
      }
      if (r.next) nm.appendChild(el("small", null, r.handover ? "Next message" : "Next turn"));
      i.appendChild(nm);
      i.appendChild(el("span"));
      d.appendChild(i);
    });
    d.appendChild(el("div", "c8-mf", m.foot));
    d.addEventListener("scroll", report, { passive: true });
    return d;
  }

  // The composer's @ list (`foot.mention`), upward as the model menu: each agent's dot, name, what it runs.
  function mentionEl(m) {
    const d = ctl(el("div", "c8-menu c8-up"), "talk:menu");
    m.rows.forEach((r, n) => {
      const i = ctl(el("div", "c8-mi" + (n === m.selected ? " cur" : "")), "talk:mention:" + n);
      i.dataset.mention = n;
      i.appendChild(el("span", "ck"));
      const nm = el("span", "nm", r.name);
      if (r.colour) { const dot = el("span", "c8-dot"); dot.style.background = r.colour; nm.prepend(dot); }
      nm.appendChild(el("small", null, m.details[n]));
      i.appendChild(nm);
      i.appendChild(el("span"));
      d.appendChild(i);
    });
    d.addEventListener("scroll", report, { passive: true });
    return d;
  }

  const VERDICT = { allowed: ["ok", "Allowed"], denied: ["no", "Denied"], answered: ["ok", "Answered"], declined: ["no", "Declined"], withdrawn: ["skip", "Withdrawn"] };
  // An answered card, folded into the transcript: its verdict, what it asked, your words if any.
  function answered(r) {
    const d = el("div", "call answer");
    const [cls, word] = VERDICT[r.verdict];
    const won = r.win;
    const mark = el("span", "dm " + (cls === "ok" ? "ok" : cls === "no" ? "fail" : "gone"), won ? "" : "⠿");
    if (won) {
      // Your last answer: its mark glows, brighter along a run, and plays once as it lands.
      const id = "w" + key + ":" + r.id;
      const fresh = won.fresh && !sealed.has(id) && !headStill();
      sealed.add(id);
      mark.appendChild(el("span", "win l" + won.level + (fresh ? " in" : ""), cls === "no" ? "×" : "✓"));
    }
    d.appendChild(mark);
    const ic = icon(r.icon, "ic"); ic.appendChild(document.createElementNS(SVG, "title")).textContent = r.tool; d.appendChild(ic);
    const desc = el("span", "desc");
    const w = el("span", "words");
    w.appendChild(el("span", "c8-v " + cls, word));
    w.appendChild(document.createTextNode(r.words || r.what));
    desc.appendChild(w);
    if (r.message) desc.appendChild(el("span", "c8-quote", "“" + r.message + "”"));
    else if (r.verdict === "allowed" || r.verdict === "answered") desc.appendChild(el("code", null, r.after ? "you · " + r.after + " after it asked" : "you"));
    else if (r.verdict === "withdrawn") desc.appendChild(el("code", null, "the agent stopped waiting"));
    d.appendChild(desc);
    // Where a call's time is: how far into the run.
    d.appendChild(el("span", "dur", won && won.count && won.count.join(" of ")));
    return d;
  }

  // A card the agent took back while its turn runs: dashed and dimmed, one line saying why.
  function staleCard(r) {
    const d = el("div", "c8-card stale");
    d.appendChild(cardHead(r.icon, r.what, r.tool, "", false));
    d.appendChild(request([[r.icon === "shell" ? "command" : "", r.words]]));
    // A question's has no Allow or Deny to grey out.
    if (r.icon !== "ask") {
      const acts = el("div", "c8-acts");
      acts.appendChild(cardBtn("allow off", "Allow", "a"));
      acts.appendChild(cardBtn("off", "Deny", "d"));
      acts.appendChild(cardBtn("off", "Deny with a message", "m"));
      d.appendChild(acts);
    }
    const gone = el("div", "c8-gone");
    gone.appendChild(el("span", "dm gone", "⠿"));
    gone.appendChild(document.createTextNode("Withdrawn: the agent stopped waiting. Nothing to answer."));
    d.appendChild(gone);
    return d;
  }

  // The thinking line: a ticking glyph, the word under a light sweep, the time, how to stop it.
  function think(w) {
    if (w.wakes != null) return asleep(w);
    // Waiting on a background task, or its machine away: a breathing ● (`breathe`), its words, its clock; nothing to stop.
    const d = el("div", w.waits ? "think waits" : "think");
    const g = el("span", "glyph", spun("think", w.waits || reduced()));
    if (!w.waits) g.dataset.spin = "think";
    d.appendChild(g);
    d.appendChild(el("span", w.waits ? "what" : "shimmer", w.label));
    const meta = el("span", "meta");
    const time = el("span", "elapsed");
    meta.appendChild(time);
    meta.appendChild(el("span", "tokens", w.tokens));
    if (!w.waits) {
      const stop = el("span");
      stop.appendChild(el("kbd", null, "esc")); stop.appendChild(document.createTextNode(" stop"));
      meta.appendChild(stop);
    }
    d.appendChild(meta);
    return d;
  }

  // Its agent asleep until its own wake: when (`tick`), why, and Wake now.
  function asleep(w) {
    const d = el("div", "think waits asleep");
    d.appendChild(el("span", "glyph", "◷"));
    d.appendChild(el("span", "elapsed"));
    d.appendChild(el("span", "what", w.label && "· " + w.label));
    const now = ctl(el("a", "again", "Wake now"), "talk:offer-wake");
    now.dataset.offer = "wake";
    d.appendChild(now);
    return d;
  }

  // Minutes in one unit, as the core's `tasks::age`: 5m, 3h, 2d.
  const age = m => m < 60 ? m + "m" : m < 1440 ? Math.floor(m / 60) + "h" : Math.floor(m / 1440) + "d";

  // As the core's `tasks::wakes`: minutes rounded up, `Waking` once its time is past.
  function wakes(at) {
    const left = at - Date.now(), m = Math.floor((left + 59999) / 60000);
    return left <= 0 ? "Waking" : "Wakes in " + age(m);
  }

  function tick() {
    if (!working || !workingEl) return;
    if (working.wakes != null) {
      const e = workingEl.querySelector(".elapsed"), said = wakes(working.wakes);
      if (e.textContent !== said) e.textContent = said;
      return;
    }
    const s = Math.floor((working.elapsed_ms + performance.now() - working.at) / 1000);
    // As the core's `activity::clock`: 0:14, 12:05, from an hour 1h02.
    const said = s < 3600 ? Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0") : Math.floor(s / 3600) + "h" + String(Math.floor(s / 60) % 60).padStart(2, "0");
    const e = workingEl.querySelector(".elapsed");
    if (e.textContent !== said) e.textContent = said;
    return breathe();
  }

  // A wait's ● fades to 0.4 and back every 2.4 s, as its row's dot (`ui::breath`); lit under Reduce
  // Motion, and while the user types elsewhere (`quiet`). On the timer, not a CSS animation: a wait may last hours, and one draws at the display's rate.
  // True if it moved in view.
  function breathe() {
    if (!working.waits) return false;
    const g = workingEl.querySelector(".glyph");
    if (headStill() || quiet) { g.style.opacity = ""; return false; }
    g.style.opacity = (0.7 + 0.3 * Math.cos(Date.now() % 2400 / 2400 * 2 * Math.PI)).toFixed(2);
    return g.getBoundingClientRect().top < scroll.getBoundingClientRect().bottom;
  }

  // As the core's `tasks::age`, by this page's clock: just now, 5m ago, 3h ago, 2d ago.
  // True if its words changed. A conversation page draws only on a frame asked for: the timer asks.
  function ago() {
    if (!said || !saidEl) return false;
    const m = Math.floor(Math.max(0, Date.now() - said) / 60000);
    const words = m < 1 ? "just now" : age(m) + " ago";
    if (saidEl.textContent === words) return false;
    saidEl.textContent = words;
    return true;
  }
  setInterval(() => { if (ago()) post({ t: "frame" }); }, 30000);

  // ---- The composer (mockup §3 to §5) ----

  const KIND_ICON = { pr: "pr", issue: "ticket", ticket: "ticket", url: "link" };

  // The brief's proof: its tiles (a pair's two pictures, a run's counts), its snippet, one line
  // for those of older code, unfolded a chip each. A click opens a piece beside, as the native drawer's.
  // On a question card (`card`): a tile says its age, and one whose copy is gone opens nothing.
  function shelf(s, card) {
    const w = el("div", "shelf");
    const tiles = el("div", "tiles");
    let gone = false;
    const face = (n, cap, glyph, cls) => {
      const f = ctl(el("span", "face" + (gone ? " gone" : "")), (card ? "talk:card-proof:" : "talk:proof:") + n);
      if (card) { if (!gone) f.dataset.cardProof = n; }
      else { f.dataset.brief = "proof"; f.dataset.n = n; }
      if (gone && !glyph) glyph = "▣";
      if (glyph) f.appendChild(el("span", "glyph" + (cls ? " " + cls : ""), glyph));
      else if (proofThumbs.has(s.task + ":" + n)) { const i = el("img"); i.src = proofThumbs.get(s.task + ":" + n); i.alt = ""; f.appendChild(i); }
      else f.appendChild(el("span", "glyph", "▣"));
      f.appendChild(el("span", "cap", cap));
      return f;
    };
    s.tiles.forEach(t => {
      gone = !!t.gone;
      const tile = el("div", "tile" + (t.failing ? " failing" : ""));
      const faces = el("div", "faces");
      // A video has no picture here: its glyph, a pair's too.
      const play = t.kind === "demo" ? "▶" : null;
      if (t.before != null) { faces.appendChild(face(t.before, "before", play)); faces.appendChild(face(t.n, "after", play)); }
      else if (t.kind === "tests") faces.appendChild(face(t.n, "tests", t.verdict || t.glyph, !t.verdict ? null : t.failing ? "fail" : "pass"));
      else if (t.kind === "demo") faces.appendChild(face(t.n, "demo", "▶"));
      else if (t.kind === "html") faces.appendChild(face(t.n, "page", "▤"));
      else if (t.kind === "snippet") faces.appendChild(face(t.n, "snippet", "❝"));
      else faces.appendChild(face(t.n, "screenshot"));
      tile.appendChild(faces);
      tile.appendChild(el("div", "label", t.label));
      if (t.said) tile.appendChild(el("div", "age", t.said));
      tiles.appendChild(tile);
    });
    w.appendChild(tiles);
    if (s.snippet) w.appendChild(el("pre", "snippet", s.snippet.text));
    if (s.stale.length) {
      // One line counts them; unfolded, each chip opens the copy kept then.
      const fold = ctl(el("div", "stale", s.stale.length + (s.stale.length === 1 ? " proof" : " proofs") + " from older code " + (s.stale_open ? "▾" : "▸")), "talk:old-proof");
      fold.dataset.brief = "old-proof";
      w.appendChild(fold);
    }
    if (s.stale_open) {
      const chips = el("div", "olds");
      s.stale.forEach(p => {
        const c = ctl(el("span", "old"), "talk:proof:" + p.n);
        c.dataset.brief = "proof"; c.dataset.n = p.n;
        c.appendChild(el("span", "at", p.glyph));
        c.appendChild(el("span", "label", p.label));
        if (p.commit) c.appendChild(el("span", "at", p.commit));
        chips.appendChild(c);
      });
      w.appendChild(chips);
    }
    return w;
  }

  // The brief's readout: one LED, its words; open unless the user folded it, its fields and links.
  function brief(b) {
    const slot = el("div", "briefslot");
    const box = el("div", "brief" + (b.open ? " open" : ""));
    const r = el("div", "brief-row");
    const led = b.state === "failed" ? "fail" : b.needs ? "warn" : b.state === "ready" ? "" : "idle";
    r.appendChild(el("span", "led " + led));
    r.appendChild(el("span", "lbl", "Brief"));
    const txt = el("span", "txt");
    let chev = "";
    if (b.state === "ready") {
      txt.appendChild(document.createTextNode(b.status));
      const more = b.needs ? " · Needs: " + b.needs_you : b.next ? " · " + b.next : "";
      if (more && !b.open) txt.appendChild(el("i", null, more));
      chev = b.open ? "▾" : "▴";
      ctl(r, "talk:brief-toggle"); r.dataset.brief = "toggle";
    } else if (b.state === "stale") {
      // The previous reply's brief, dim: open unless the user folded it, while the next is on its way.
      txt.appendChild(el("i", null, b.status + " · previous turn · " + b.age));
      chev = b.open ? "▾" : "▴";
      ctl(r, "talk:brief-toggle"); r.dataset.brief = "toggle";
    } else if (b.state === "failed") {
      txt.appendChild(el("i", null, "No brief"));
      chev = "↻";
      ctl(r, "talk:brief-refresh"); r.dataset.brief = "refresh";
    } else {
      txt.appendChild(el("i", null, "…"));
      r.classList.add("still");
    }
    r.appendChild(txt);
    // Folded, its proof as glyphs after its words: `◧ ✓812 ▤`.
    if (!b.open && b.shelf && b.shelf.glyphs) r.appendChild(el("span", "glyphs", b.shelf.glyphs));
    r.appendChild(el("span", "chev", chev));
    box.appendChild(r);
    if (b.open) {
      const body = el("div", "brief-body");
      const field = (k, v, cls) => { body.appendChild(el("span", "k", k)); body.appendChild(el("span", "v" + (cls ? " " + cls : ""), v)); };
      if (b.next) field("Next", b.next);
      if (b.needs_you) field("Needs you", b.needs_you, "need");
      if (b.shelf) body.appendChild(shelf(b.shelf));
      const f = el("div", "brief-foot");
      b.links.forEach((l, n) => {
        if (!l.linked) { const a = el("span", "art plain", l.label); a.title = "Not a checked link: drawn as text"; f.appendChild(a); return; }
        const a = ctl(el("span", "art"), "talk:brief-link:" + n);
        a.dataset.brief = "open"; a.dataset.n = n;
        a.appendChild(icon(KIND_ICON[l.kind] || "link", "ic"));
        a.appendChild(document.createTextNode(l.label));
        f.appendChild(a);
      });
      f.appendChild(el("span", "sp"));
      if (b.state === "ready") {
        const copy = ctl(el("span", "ib"), "talk:brief-copy"); copy.title = "Copy as Markdown"; copy.dataset.brief = "copy"; copy.appendChild(icon("copy", "ic"));
        const again = ctl(el("span", "ib"), "talk:brief-refresh"); again.title = "Ask again"; again.dataset.brief = "refresh"; again.appendChild(icon("again", "ic"));
        f.appendChild(copy); f.appendChild(again);
      }
      body.appendChild(f);
      box.appendChild(body);
    }
    slot.appendChild(box);
    return slot;
  }

  // The task's handoff (`task_handoff`): folded to one row unless the user opened it. Another
  // agent's words: text nodes only, never markup.
  function handoff(h) {
    const slot = el("div", "briefslot handoffslot");
    const box = el("div", "brief handoff" + (h.open ? " open" : ""));
    const r = el("div", "brief-row");
    ctl(r, "talk:handoff-toggle"); r.dataset.act = "handoff";
    r.title = "Saved by the task's agent for the next runner";
    r.appendChild(el("span", "led idle"));
    r.appendChild(el("span", "lbl", "Handoff"));
    const said = [h.runner, h.when].concat(h.replaced ? ["replaced " + h.replaced] : []).filter(Boolean);
    const txt = el("span", "txt", said.join(" · "));
    if (!h.open) txt.appendChild(el("i", null, " · " + h.summary.split("\n")[0]));
    r.appendChild(txt);
    // Opened: the next runner takes the task over, this checkpoint its first message. In the row,
    // so a long checkpoint's scroll never hides it.
    if (h.open && h.next) {
      const go = ctl(el("span", "act", "Continue with " + h.next), "talk:handoff-continue");
      go.dataset.act = "handoff_continue"; go.title = "A new session of the other runner, told this checkpoint";
      r.appendChild(go);
    }
    r.appendChild(el("span", "chev", h.open ? "▾" : "▴"));
    box.appendChild(r);
    if (h.open) {
      const body = el("div", "brief-body");
      const field = (k, v) => { body.appendChild(el("span", "k", k)); body.appendChild(v); };
      field("Summary", el("span", "v pre", h.summary));
      const list = (k, items) => {
        if (!items.length) return;
        const v = el("span", "v");
        items.forEach((item) => v.appendChild(el("div", null, item)));
        field(k, v);
      };
      list("Decisions", h.decisions); list("Open", h.left); list("Verify", h.verify); list("Files", h.files);
      box.appendChild(body);
    }
    slot.appendChild(box);
    return slot;
  }

  function queue(q) {
    const d = el("div", "queue");
    const head = el("div", "qhead", "Queued");
    if (q.when) head.appendChild(el("span", "when", "· " + q.when));
    if (q.now) {
      const send = ctl(el("span", "send", "Send now"), "talk:queue-now");
      send.title = q.now; send.dataset.act = "queue_now";
      send.appendChild(el("kbd", null, "⌘↵"));
      head.appendChild(send);
    }
    d.appendChild(head);
    // Scrolls past a few: the field stays in reach.
    const list = el("div", "rows");
    d.appendChild(list);
    q.rows.forEach((r, n) => {
      const item = el("div", "qitem");
      item.appendChild(el("span", "n", String(n + 1)));
      item.appendChild(el("span", "txt", r.text));
      const acts = el("span", "acts");
      const edit = ctl(el("span", "ib", "✎"), "talk:queue-edit:" + r.id); edit.title = "Back in the composer, unsent"; edit.dataset.queue = r.id; edit.dataset.edit = "1";
      const x = ctl(el("span", "ib", "×"), "talk:queue-remove:" + r.id); x.title = "Remove it, unsent"; x.dataset.queue = r.id;
      if (r.edit) acts.appendChild(edit); // an agent's words are never the user's to edit
      acts.appendChild(x);
      item.appendChild(acts);
      list.appendChild(item);
    });
    return d;
  }

  // The draft as the app holds it: text with its selection and composition marked, the caret ours.
  function draft(f) {
    const t = f.draft;
    const box = ctl(el("span", "text" + (t.keys ? " keys" : "")), "talk:field");
    // Words being dictated, at the caret as they will land: the draft has them once kept.
    const said = t.said && (t.said.settled || t.said.guess) ? t.said : null;
    const heard = before => {
      const v = ctl(el("span", "heard", (/\S$/.test(before) ? " " : "") + said.settled), "talk:heard");
      if (said.guess) v.appendChild(el("i", null, (said.settled ? " " : "") + said.guess));
      box.appendChild(v);
      box.appendChild(ctl(el("span", "caret"), "talk:caret"));
    };
    if (!t.text && said) { heard(""); return box; }
    if (!t.text) {
      box.classList.add("empty");
      box.appendChild(ctl(el("span", "caret"), "talk:caret"));
      const said = el("span", f.ghost ? "ghost" : null);
      if (f.ghost) said.appendChild(el("b", null, f.placeholder)); else said.textContent = f.placeholder;
      box.appendChild(said);
      if (f.ghost) { const tip = ctl(el("span", "kbdtip", "⇥"), "talk:suggestion"); tip.dataset.brief = "take"; tip.title = "Take the suggestion"; box.appendChild(tip); }
      return box;
    }
    const [s0, s1] = t.sel, [m0, m1] = t.marked || [-1, -1];
    // The new-task box's tags it understands, in their colours (`TaskBox::tags`).
    const tags = (f.task && f.task.tags) || [];
    const tagAt = at => tags.find(g => at >= g[0] && at < g[1]);
    const cuts = [...new Set([0, s0, s1, m0, m1, t.caret, t.text.length, ...tags.flatMap(g => [g[0], g[1]])].filter(c => c >= 0 && c <= t.text.length))].sort((a, b) => a - b);
    for (let i = 0; i < cuts.length; i++) {
      const at = cuts[i];
      if (said) { if (at === s1) heard(t.text.slice(0, s0)); }
      else if (at === t.caret) box.appendChild(ctl(el("span", s0 === s1 ? "caret" : "caret hide"), "talk:caret"));
      if (i + 1 >= cuts.length) break;
      const part = t.text.slice(at, cuts[i + 1]);
      const tag = tagAt(at);
      const cls = [at >= s0 && at < s1 ? "sel" : "", at >= m0 && at < m1 ? "mark" : "", tag ? TAG[tag[2]] || "" : ""].join(" ").trim();
      const span = cls ? el("span", cls, part) : document.createTextNode(part);
      // The composition's first span, where the app's tests find it drawn.
      if (at === m0 && at < m1) ctl(span, "talk:marked");
      box.appendChild(span);
    }
    return box;
  }

  // The new-task box (`TaskBox`): closed, one line; open, the field in its inset with one row (+, the mic,
  // comment, what it points at, Start), then the dropdowns and the hint. Each control by its native id.
  const TAG = { "#": "t-proj", ">": "t-repo", "@": "t-agent", "%": "t-mach", "+": "t-agent", "^": "t-ref" };
  const PICK_TIP = { "=": "Its name; none: its page's title", ">": "Where · type >", "@": "Who · type @", "#": "Project · type #", "~": "When it starts", "!": "Effort · type @agent@high", "?": "Permission mode", "%": "Machine · type %" };
  const BOX_CHIPS = 2; // as `chat_page::BOX_CHIPS`
  function boxEl(f) {
    const t = f.task;
    const c = ctl(el("div", "composer"), "new-task-box");
    if (t.idle) {
      const r = ctl(el("div", "collapsed"), "place-box");
      r.dataset.act = "open";
      r.appendChild(el("span", "text" + (t.lines.length ? " kept" : ""), t.lines[0] || f.placeholder));
      if (f.hint) r.appendChild(el("kbd", null, f.hint));
      c.appendChild(r);
      return c;
    }
    for (const line of t.lines) c.appendChild(el("div", "boxline", line));
    if (t.goes) {
      const line = el("div", "boxline", t.goes[0] + " · ");
      const to = ctl(el("span", "to", t.goes[1]), "compose-switch"); to.dataset.act = "switch";
      line.appendChild(to); c.appendChild(line);
    }
    const inset = el("div", "inset"), field = el("div", "field");
    if (t.native_height) {
      const slot = ctl(el("otto-text-field"), "talk:field");
      slot.style.cssText = `flex:1;height:${t.native_height}px`;
      field.appendChild(slot);
    } else if (f.draft) field.appendChild(draft(f));
    inset.appendChild(field);
    const row = ctl(el("div", "tools"), "compose-edge");
    const tool = (name, id, tip) => {
      const b = ctl(el("span", "ib"), id);
      b.appendChild(icon(name, "ti")); b.title = tip;
      row.appendChild(b);
      return b;
    };
    tool("plus", "compose-attach", "Attach a file, a snapshot; write in your editor").dataset.more = "+";
    if (f.mic != null) {
      const mic = tool("mic", "dictate-mic", "Dictate · Right ⌥");
      mic.classList.toggle("on", f.mic); mic.dataset.act = "mic";
    }
    if (f.comment) tool("comment", "compose-comment", "Point at something in any app, for this task").dataset.act = "comment";
    // What it points at, the first few; the rest behind "+2", whose list takes each away.
    const mid = el("span", "mid"), arts = [];
    for (const chip of t.chips) {
      const a = el("span", "art");
      if (chip.crop && thumbs.has(chip.crop[0])) {
        const [x, y, w, h] = chip.crop[1], at = (from, size) => (size < 1 ? from / (1 - size) * 100 : 0) + "%";
        const i = el("span", "thumb");
        i.style.backgroundImage = `url(${thumbs.get(chip.crop[0])})`;
        i.style.backgroundSize = `${100 / Math.max(w, .01)}% ${100 / Math.max(h, .01)}%`;
        i.style.backgroundPosition = `${at(x, w)} ${at(y, h)}`;
        a.appendChild(i);
      }
      a.appendChild(el("span", "t", chip.text)); a.title = chip.text;
      const x = ctl(el("span", "x", "×"), chip.id);
      x.dataset.chip = chip.id; x.title = "Leave it out";
      a.appendChild(x); arts.push(a);
    }
    f.images.forEach((id, n) => {
      const a = el("span", "art");
      if (thumbs.has(id)) { const i = el("img", "thumb"); i.src = thumbs.get(id); i.alt = ""; a.appendChild(i); }
      a.appendChild(el("span", "t", (f.comments.includes(id) ? "Comment " : "Image ") + (n + 1)));
      const x = ctl(el("span", "x", "×"), "talk-image:" + n); x.dataset.image = id; x.title = "Remove it";
      a.appendChild(x); arts.push(a);
    });
    arts.slice(0, BOX_CHIPS).forEach((a) => mid.appendChild(a));
    if (arts.length > BOX_CHIPS) {
      const more = ctl(el("span", "over", "+" + (arts.length - BOX_CHIPS)), "picker:&");
      more.dataset.more = "&"; more.title = "All it points at";
      mid.appendChild(more);
    }
    row.appendChild(mid);
    if (f.start) { const b = ctl(el("span", "start" + (t.waits ? " quiet" : ""), f.start), "compose-start"); b.dataset.act = "start"; row.appendChild(b); }
    // A line that calls several agents: what each step does.
    if (t.call) {
      const steps = inset.appendChild(ctl(el("div", "rounds"), "compose-call"));
      for (const [name, what] of t.call.steps) steps.appendChild(el("span", null, name)).appendChild(el("small", null, what));
    }
    inset.appendChild(row);
    c.appendChild(inset);
    if (t.note) c.appendChild(el("div", "boxnote", t.note));
    // No room here: what ↵ does, the machine that would start it now, and Start now, over the limit.
    if (t.waits) {
      const w = el("div", "boxwaits");
      w.appendChild(el("span", "w", t.waits.line));
      if (t.waits.on) {
        const b = ctl(el("span", "there"), "compose-there");
        b.appendChild(el("span", "dot")); b.appendChild(el("span", "n", "Start on " + t.waits.on)); b.appendChild(el("kbd", null, "⌃↵"));
        b.dataset.there = t.waits.on; b.title = "Starts it on " + t.waits.on + ", which takes no place here";
        w.appendChild(b);
      }
      const now = ctl(el("span", "there"), "compose-now");
      now.appendChild(el("span", "n", "Start now")); now.appendChild(el("kbd", null, "⌘↵"));
      now.dataset.act = "now"; now.title = "Starts it at once, over the limit";
      w.appendChild(now);
      c.appendChild(w);
    }
    // Each dropdown: what ↵ uses, muted while the default; those with no room behind "…" (`fitBox`).
    const picks = ctl(el("div", "picks"), "compose-tags");
    for (const p of t.picks) {
      const b = ctl(el("span", "pick" + (p.set ? " set" : "") + (p.mark === ">" ? " where" : "")), "picker:" + p.mark);
      if (p.colour) { const dot = el("span", "dot"); dot.style.background = p.colour; b.appendChild(dot); }
      if (p.badge) b.appendChild(icon(p.badge, "ti"));
      b.appendChild(el("span", "l", p.label));
      if (p.branch) b.appendChild(el("span", "b", "· " + p.branch));
      b.dataset.more = p.mark; b.title = PICK_TIP[p.mark] + (p.mark === ">" && t.flips ? " · ⌥⌘N switches it" : "");
      picks.appendChild(b);
    }
    const over = ctl(el("span", "pick over", "…"), "picker:…");
    over.dataset.over = "1"; over.title = "The rest"; over.hidden = true;
    picks.appendChild(over);
    picks.appendChild(el("span", "sp"));
    if (f.hint) picks.appendChild(el("span", "hint" + (t.naming ? " keep" : ""), f.hint));
    const tags = ctl(el("span", "ib", "?"), "compose-sheet");
    tags.dataset.act = "sheet"; tags.title = "Tags you can type · ⌘/";
    picks.appendChild(tags);
    c.appendChild(picks);
    if (t.caps.length) {
      const caps = el("div", "caps");
      for (const [key, word] of t.caps) {
        const cap = ctl(el("span", "cap"), "compose:tag:" + key);
        cap.appendChild(el("kbd", null, key)); cap.appendChild(document.createTextNode(word));
        if ([...key].length === 1) cap.dataset.tag = key;
        caps.appendChild(cap);
      }
      c.appendChild(caps);
    }
    // On a line of its own: never what a narrow box leaves out.
    if (t.call) c.appendChild(el("div", "cost", t.call.cost));
    return c;
  }

  // The box's row in its width: short of room the hint goes, then its dropdowns into "…", the
  // defaults before what the user chose; where and who stay longest. While the name is typed, its keys and it stay.
  function fitBox() {
    const row = foot.querySelector("body.box .picks");
    if (!row) return;
    const hint = row.querySelector(".hint"), over = row.querySelector(".over");
    const all = [...row.querySelectorAll("[data-more]")], where = row.querySelector(".where");
    where?.classList.remove("cut");
    all.forEach((p) => p.hidden = false);
    if (hint) hint.hidden = false;
    over.hidden = true; over.classList.remove("set");
    const tight = () => row.scrollWidth > row.clientWidth + 1;
    const naming = hint?.classList.contains("keep");
    if (tight() && hint && !naming) hint.hidden = true;
    const order = ["#", "%", "~", "?", "!", "@"];
    const rank = (p) => order.indexOf(p.dataset.more) + (p.classList.contains("set") ? order.length : 0);
    for (const p of all.filter((p) => p.dataset.more !== ">" && !(naming && p.dataset.more === "=")).sort((a, b) => rank(a) - rank(b))) {
      if (!tight()) break;
      over.hidden = false; p.hidden = true;
      if (p.classList.contains("set")) over.classList.add("set");
    }
    // Still short: where's name is cut, so "…" and "?" stay in reach.
    if (tight()) where?.classList.add("cut");
  }

  function composerEl(f) {
    if (f.task) return boxEl(f);
    const c = ctl(el("div", "composer"), "talk:composer");
    if (f.queue) c.appendChild(queue(f.queue));
    if (f.chips.length) {
      const s = el("div", "sugs");
      f.chips.forEach((chip, n) => {
        const e = ctl(el("span", "sug" + (chip.lit ? " rec" : "")), "talk:suggest:" + n);
        e.dataset.brief = "take"; e.dataset.n = n;
        e.appendChild(el("span", "n", "⌥" + (n + 1)));
        e.appendChild(document.createTextNode(chip.text));
        s.appendChild(e);
      });
      c.appendChild(s);
    }
    if (f.images.length) {
      const imgs = el("div", "images");
      f.images.forEach((id, n) => {
        const chip = el("span", "img");
        // Its thumbnail, as the native chip's, once the app sent it (`thumbs`).
        if (thumbs.has(id)) { const t = el("img", "thumb"); t.src = thumbs.get(id); t.alt = ""; chip.appendChild(t); }
        // A comment's picture (its note goes with it): 💬 marks it.
        chip.appendChild(document.createTextNode((f.comments.includes(id) ? "💬 Comment " : "Image ") + (n + 1)));
        const x = ctl(el("span", "x", "×"), "talk-image:" + n); x.dataset.image = id; x.title = "Remove it";
        chip.appendChild(x); imgs.appendChild(chip);
      });
      c.appendChild(imgs);
    }
    const field = el("div", "field");
    if (f.draft) field.appendChild(draft(f));
    else field.appendChild(el("span", "text" + (f.editing ? " editing" : " empty"), f.editing || f.placeholder));
    if (f.start) {
      const b = ctl(el("span", "startbtn", f.start), "talk:talk-start");
      b.dataset.act = "start"; b.title = f.start_tip || "";
      if (f.start_key) b.appendChild(el("kbd", null, "⌘↵"));
      field.appendChild(b);
    }
    if (f.comment) {
      const b = ctl(icon("comment", "mic"), "talk:talk-comment");
      b.dataset.act = "comment";
      b.appendChild(document.createElementNS(SVG, "title")).textContent = "Comment on any window: its picture and text join the message";
      field.appendChild(b);
    }
    if (f.mic != null) {
      const mic = ctl(icon("mic", "mic" + (f.mic ? " on" : "")), "dictate-mic");
      mic.dataset.act = "mic";
      mic.appendChild(document.createElementNS(SVG, "title")).textContent = "Dictate · Right ⌥";
      field.appendChild(mic);
    }
    c.appendChild(field);
    const cf = el("div", "cfoot");
    // A task not started: its agent, repository and worktree, each a menu.
    for (const p of f.picks || []) {
      const on = !!menu && menu.head === p.title;
      const b = ctl(el("span", "chip switch pick" + (on ? " c8-on" : ""), p.label + (on ? " ▴" : " ▾")), "talk:" + p.id);
      b.dataset.act = p.id; b.title = p.tip;
      cf.appendChild(b);
    }
    const mOn = menu && menu.head === "Model", eOn = menu && menu.head === "Effort", pOn = menu && menu.head === "Mode";
    if (f.to) cf.appendChild(el("span", "chip to", f.to)).title = "Who gets this message: the tab's agent";
    if (f.model) { const m = el("span", "chip model" + (f.switch ? " switch" : "") + (mOn ? " c8-on" : ""), f.model + (f.switch ? (mOn ? " ▴" : " ▾") : "")); if (f.switch) { ctl(m, "talk:talk-model"); m.dataset.act = "model"; m.title = "Change model: from the next turn"; } cf.appendChild(m); }
    if (f.effort) { const e = ctl(el("span", "chip switch" + (eOn ? " c8-on" : ""), f.effort + (eOn ? " ▴" : " ▾")), "talk:talk-effort"); e.dataset.act = "effort"; e.title = "Change effort"; cf.appendChild(e); }
    if (f.mode) { const p = el("span", "chip" + (f.mode_switch ? " switch" : "") + (f.bypass ? " warn" : "") + (pOn ? " c8-on" : ""), f.mode + (f.mode_switch ? (pOn ? " ▴" : " ▾") : "")); if (f.mode_switch) { ctl(p, "talk:talk-mode"); p.dataset.act = "mode"; p.title = "Change permission mode"; } cf.appendChild(p); }
    cf.appendChild(el("span", "hint", f.hint));
    c.appendChild(cf);
    return c;
  }

  function offer(f) {
    if (!f.offer) return null;
    const d = el("div", "offerline");
    const link = (cls, text, name, act) => { const a = ctl(el("a", cls, text), "talk:" + name); a.dataset.offer = act; return a; };
    const o = f.offer;
    // Spans, not text nodes: adjacent text is one flex item, with no gap between.
    const say = t => d.appendChild(el("span", "", t));
    say("Hit a usage limit");
    if (o.resume != null) { say("·"); d.appendChild(link("again", "Resume at " + when(o.resume), "offer-resume", "resume")); }
    if (o.resuming != null) { say("·"); say("Resumes at " + when(o.resuming)); d.appendChild(link("again", "Cancel", "offer-resume-cancel", "resume-cancel")); }
    say("·");
    if (o.restart) d.appendChild(link("again", "Try another account", "offer-restart", "restart"));
    else say(UNSET);
    return d;
  }

  // The composer's dock, drawn anew from the app's `foot`; none: the app draws it natively.
  function drawFoot(f) {
    composer = f;
    const was = foot.querySelector(".field .text"), top = was ? was.scrollTop : 0;
    const req = foot.querySelector(".c8-req"), reqTop = req ? req.scrollTop : 0;
    const hand = foot.querySelector(".handoff"), handTop = hand ? hand.scrollTop : 0;
    // A question's scroll boxes: its context, and its own words.
    const boxes = () => [...foot.querySelectorAll("[data-asked]")], tops = boxes().map(b => [b.dataset.asked, b.scrollTop]);
    // The brief's too, while it is the same one: unfolding its older proof keeps the line in view.
    const read = () => foot.querySelector(".briefslot:not(.handoffslot) > .brief"), said = (b) => b.querySelector(".txt").textContent;
    const shown = read(), briefTop = shown ? shown.scrollTop : 0;
    foot.classList.toggle("asking", !!(f && ask));
    foot.textContent = "";
    if (!f) return;
    const o = offer(f);
    if (o) foot.appendChild(o);
    // Its scroll kept across redraws: a key in the draft keeps Verify in view.
    if (f.handoff) { foot.appendChild(handoff(f.handoff)); const h = foot.querySelector(".handoff"); if (h) h.scrollTop = handTop; }
    if (f.brief) { foot.appendChild(brief(f.brief)); const b = read(); if (shown && said(shown) === said(b)) b.scrollTop = briefTop; }
    // A card docks over the composer, in the queue's and brief's slot: the composer never moves.
    if (card) { foot.appendChild(cardEl(card)); const r = foot.querySelector(".c8-req"); if (r) r.scrollTop = reqTop; }
    if (menu) {
      foot.appendChild(menuEl(menu));
      // A long menu scrolls: the keys' row kept in view.
      const cur = foot.querySelector(".c8-mi.cur");
      if (cur) cur.scrollIntoView({ block: "nearest" });
    }
    if (f.mention && !menu) {
      foot.appendChild(mentionEl(f.mention));
      const cur = foot.querySelector(".c8-mi.cur");
      if (cur) cur.scrollIntoView({ block: "nearest" });
    }
    if (ask) {
      foot.appendChild(askEl(ask));
    }
    // Once all is laid out: their scroll kept while the same question shows, and the cursor's row in view.
    const settle = () => {
      for (const b of boxes()) { const was = tops.find(([of]) => of === b.dataset.asked); if (was) b.scrollTop = was[1]; }
      const cur = foot.querySelector(".c8-opts .cur");
      if (cur) cur.scrollIntoView({ block: "nearest" });
    };
    // Nothing to write or say (a session another terminal writes): no empty box, as the native composer.
    const bare = !f.task && !f.draft && !f.editing && !f.placeholder && !f.hint && !f.start && !f.queue && f.mic == null && !f.chips.length && !f.images.length;
    if (key === "city" || (bare && !card)) return settle();
    foot.appendChild(composerEl(f));
    settle();
    // The field's scroll kept across redraws, and the caret scrolled into it: a long draft's end shows.
    const box = foot.querySelector(".field .text"), c = box && box.querySelector(".caret");
    if (!box) return;
    box.scrollTop = top;
    if (c) {
      const r = c.getBoundingClientRect(), b = box.getBoundingClientRect();
      if (r.bottom > b.bottom) box.scrollTop += r.bottom - b.bottom;
      else if (r.top < b.top) box.scrollTop -= b.top - r.top;
    }
  }

  // ---- The task header (mockup §7) ----

  // Each station's icon, by the core's id; the matrix's three folded ones (apps, hooks, other) too.
  const STATION_ICON = { you: "you", model: "model", memory: "memory", files: "read", shell: "shell", network: "web", mcp: "mcp", agents: "agent", skills: "skill", apps: "apps", hooks: "hooks", other: "tool" };
  const LED = { run: "led run", need: "led warn", done: "led", idle: "led idle", fail: "led fail" };
  // The flip's length, and the least a line shows before the next replaces it (several calls a
  // second coalesce: never a flicker).
  const FLIP_MS = 520, HOLD_MS = 600;
  // What the header shows: the push's head, its line's key and element, when it last turned, the
  // line waiting for its turn, and the conversation it is of.
  let head = null, lineKey = null, lineEl = null, flipped = 0, pending = null, pendingTimer = 0, headOf = "";
  let tipOn = false;

  const headCtl = (e, id) => { e.dataset.head = id; return ctl(e, "talk:" + id); };

  // The status line's item: the station's icon (cyan running, amber waiting, dim otherwise), the words, the time.
  function lineItem(s) {
    const it = el("span", "it" + (s.tone === "wait" ? " need" : ""));
    it.appendChild(icon(s.act || STATION_ICON[s.icon] || "tool", "sic" + (s.tone === "wait" ? " wait" : s.tone === "idle" ? " idle" : "")));
    it.appendChild(el("span", null, s.text));
    if (s.time) it.appendChild(el("span", "t", s.time));
    return it;
  }

  // The line turns over (the flip: out about its top edge while the next turns in) only when the
  // state or the station changes; a tick or a count changes its words in place. Under Reduce Motion at once.
  function drawLine(line, s, first) {
    if (first || !lineEl || !line.contains(lineEl)) {
      line.textContent = "";
      lineEl = line.appendChild(lineItem(s));
      lineKey = s.key;
      return;
    }
    if (s.key === lineKey) {
      // Back on what shows: a turn still waiting is stale.
      clearTimeout(pendingTimer); pendingTimer = 0; pending = null;
      const fresh = lineItem(s);
      if (lineEl.className !== fresh.className || lineEl.childElementCount !== fresh.childElementCount) { lineEl.replaceWith(fresh); lineEl = fresh; return; }
      const [a, b] = [lineEl.children, fresh.children];
      if (a[1].textContent !== b[1].textContent) a[1].textContent = b[1].textContent;
      if (a[2] && a[2].textContent !== b[2].textContent) a[2].textContent = b[2].textContent;
      // Last: it takes the icon out of `fresh`.
      if (!a[0].isEqualNode(b[0])) a[0].replaceWith(b[0]);
      return;
    }
    const wait = flipped + HOLD_MS - performance.now();
    if (wait > 0 && !headStill()) {
      pending = s;
      if (!pendingTimer) pendingTimer = setTimeout(() => { pendingTimer = 0; const p = pending; pending = null; if (p && head) turn(line, p); }, wait);
      return;
    }
    turn(line, s);
  }

  function turn(line, s) {
    const next = lineItem(s);
    lineKey = s.key;
    flipped = performance.now();
    // One left leaving (its animation cancelled, so never ended) goes now.
    line.querySelectorAll(".it.leave").forEach(o => o.remove());
    for (const o of line.querySelectorAll(".it:not(.leave)")) {
      o.getAnimations().forEach(a => a.finish());
      o.classList.remove("enter");
      if (headStill()) { o.remove(); continue; }
      o.classList.add("leave");
      for (const ev of ["animationend", "animationcancel"]) o.addEventListener(ev, () => o.remove(), { once: true });
    }
    if (!headStill()) {
      next.classList.add("enter");
      for (const ev of ["animationend", "animationcancel"]) next.addEventListener(ev, () => next.classList.remove("enter"), { once: true });
    }
    lineEl = line.appendChild(next);
  }

  // The matrix: a dot each, lit as the core says; the one that just lit flares once.
  function drawDots(mx, dots, first) {
    if (mx.children.length !== dots.length) { mx.textContent = ""; for (let i = 0; i < dots.length; i++) mx.appendChild(el("i")); first = true; }
    dots.forEach((dot, i) => {
      const d = mx.children[i], want = dot.lit === "none" ? "" : dot.lit, was = d.dataset.s || "";
      d.title = dot.tip;
      if (want === was && !first) return;
      d.dataset.s = want;
      d.className = want;
      if (!first && !headStill() && (want === "on" || want === "wait")) { void d.offsetWidth; d.classList.add("flare"); d.addEventListener("animationend", () => d.classList.remove("flare"), { once: true }); }
    });
  }

  // The machine it runs on: its link's dot, its name and state.
  function machine(m) {
    const d = el("span", "machine " + m.link);
    d.appendChild(el("i", "dot"));
    d.appendChild(document.createTextNode(m.name + " · " + m.said));
    return d;
  }

  // Where it runs: the place cut to fit, the pull request after it never cut (it is a button).
  function placeLine(h) {
    const p = h.place, line = el("span", "place");
    if (h.machine) line.appendChild(machine(h.machine));
    if (!p) return line;
    const where = line.appendChild(el("span", "where"));
    where.title = p.full;
    if (p.repo) { where.appendChild(el("i", null, p.repo)); if (p.path) where.appendChild(document.createTextNode(" › ")); }
    if (p.path) where.appendChild(document.createTextNode(p.path));
    if (p.branch) where.appendChild(document.createTextNode(" · " + p.branch));
    if (p.pr) { line.appendChild(document.createTextNode(" · ")); const pr = headCtl(el("span", p.pr_merged ? "pr merged" : "pr", p.pr), "talk-pr"); pr.title = "Open the pull request"; if (p.pr_merged) pr.prepend(icon("merged", "ic")); line.appendChild(pr); }
    return line;
  }

  function ctxBar(h) {
    const c = h.context;
    if (!c) return null;
    const bar = el("div", "ctxbar" + (c.level === "amber" ? " w" : c.level === "red" ? " r" : ""));
    bar.style.width = (Math.min(Math.max(c.used, 0), 1) * 100).toFixed(1) + "%";
    bar.title = c.tip;
    return bar;
  }

  // A header button, by its native id: its words, key hint and hover.
  function act(c) {
    const a = headCtl(el("span", "act" + (c.look === "stop" ? " stop" : c.look === "done" ? " done" : ""), c.label), c.id);
    a.title = c.tip;
    if (c.kbd) { a.appendChild(document.createTextNode(" ")); a.appendChild(el("kbd", null, c.kbd)); }
    return a;
  }

  // The task's number before its title, as its ghost cursor says it.
  function number(h, title) {
    if (h.number) title.prepend(el("span", "num", h.number));
  }

  // Collapsed (⌘⇧A): one row, the LED, the title, the running station, its time, Snooze, Done and ⋯
  // (the header is their only place), ⌄ opens it.
  function compact(h) {
    const row = ctl(el("div", "compact"), "talk:head");
    row.appendChild(el("span", LED[h.state]));
    const t = row.appendChild(el("b", null, h.title)); t.title = h.tip; number(h, t);
    if (h.machine) row.appendChild(machine(h.machine));
    const s = h.status;
    row.appendChild(icon(s.act || STATION_ICON[s.icon] || "tool", "sic" + (s.tone === "wait" ? " wait" : s.tone === "idle" ? " idle" : "")));
    if (s.time) row.appendChild(el("span", null, s.time));
    for (const c of h.controls) if (["talk-snooze", "talk-cancel", "talk-done", "talk-more"].includes(c.id)) row.appendChild(act(c));
    const open = headCtl(el("span", "ib", "⌄"), "dial"); open.title = "Open the readout · ⌘⇧A";
    row.appendChild(open);
    const bar = ctxBar(h);
    if (bar) row.appendChild(bar);
    return row;
  }

  function expanded(h) {
    const box = ctl(el("div", "hdr"), "talk:head");
    const r1 = box.appendChild(el("div", "r1"));
    const av = headCtl(el("span", "av " + (h.state === "idle" || h.state === "fail" ? "" : h.state), h.badge), "dial");
    av.title = "Collapse the readout · ⌘⇧A";
    av.appendChild(el("span", LED[h.state]));
    r1.appendChild(av);
    const ttl = r1.appendChild(el("span", "ttl"));
    const b = ttl.appendChild(el("b", null, h.title)); b.title = h.tip; number(h, b);
    // A named task's prompt, under its name.
    if (h.prompt) ttl.appendChild(el("span", "prompt", h.prompt)).title = h.prompt;
    ttl.appendChild(placeLine(h));
    if (h.drawer) {
      const win = r1.appendChild(el("span", "win"));
      const pull = headCtl(el("span", "ib", "⇤"), "talk-wide"); pull.title = h.pulled ? "Back to its width · ⌘⌥R" : "Pull out over the panes · ⌘⌥R";
      const rail = headCtl(el("span", "ib", "⇥"), "talk-close"); rail.title = "Collapse into the rail · ⌘⇧R";
      win.appendChild(pull); win.appendChild(rail);
    }
    const r2 = box.appendChild(el("div", "r2"));
    const mx = r2.appendChild(ctl(el("span", "mx"), "talk:matrix"));
    mx.addEventListener("mouseenter", () => { tipOn = true; drawTip(); });
    mx.addEventListener("mouseleave", () => { tipOn = false; drawTip(); });
    r2.appendChild(el("span", "tline flip"));
    const r3 = box.appendChild(el("div", "r3"));
    if (h.view != null) {
      const seg = r3.appendChild(el("span", "seg2"));
      seg.appendChild(headCtl(el("span", "on", "Chat"), "view-chat")).title = "Show this conversation natively, or in the CLI's own terminal";
      const term = seg.appendChild(headCtl(el("span", h.view ? null : "off", "Terminal"), "view-terminal"));
      term.title = "Show this conversation natively, or in the CLI's own terminal";
    }
    const acts = r3.appendChild(el("span", "acts"));
    for (const c of h.controls) acts.appendChild(act(c));
    return box;
  }

  // A sub-agent's face: its type's letter in a ring, dimmer once done.
  const faceMark = f => el("span", "fmark" + (f.running ? "" : " done"), f.letter);

  // The sub-agents' faces, as the native row: at most three, then `+n`; its list floats under it
  // while open. Built anew when they change; a tick changes only their times, in place (hovers stay).
  function drawFaces(box, f) {
    let row = box.querySelector(":scope > .faces");
    const shape = f && JSON.stringify([f.shown.map(x => [x.letter, x.running]), f.more, f.list && f.list.map(x => [x.letter, x.running, x.what])]);
    if (!f) { if (row) row.remove(); return; }
    const tip = x => x.what + " · " + x.when + " · click to open";
    if (row && row.dataset.shape === shape) {
      row.querySelectorAll(":scope > .fmark").forEach((m, i) => { m.title = tip(f.shown[i]); });
      row.querySelectorAll(".frow .when").forEach((w, i) => { w.textContent = f.list[i].when; });
      return;
    }
    const fresh = el("div", "faces");
    fresh.dataset.shape = shape;
    const face = (e, x, id) => { headCtl(e, id).dataset.face = x.id; return e; };
    f.shown.forEach((x, i) => { face(fresh.appendChild(faceMark(x)), x, "face:" + i).title = tip(x); });
    if (f.more) fresh.appendChild(headCtl(el("span", "more", "+" + f.more), "faces-more"));
    if (f.list) {
      const list = fresh.appendChild(el("div", "fswitch")), rows = list.appendChild(el("div", "rows"));
      f.list.forEach((x, i) => {
        const r = rows.appendChild(face(el("div", "frow"), x, "switch:" + i));
        r.appendChild(faceMark(x));
        r.appendChild(el("span", "what", x.what));
        r.appendChild(el("span", "when", x.when));
      });
      list.appendChild(el("div", "hint", "esc closes"));
      rows.addEventListener("scroll", report, { passive: true });
    }
    if (row) row.replaceWith(fresh); else box.insertBefore(fresh, box.querySelector(":scope > .r3"));
    // Long, the list scrolls within what is left of the page under it (the hint's 30px kept).
    const rows = fresh.querySelector(".fswitch .rows");
    if (rows) rows.style.maxHeight = Math.max(40, Math.min(260, innerHeight - rows.getBoundingClientRect().top - 30)) + "px";
  }

  // A call's tabs, its mediator's first: who, what it does, its light. A line that does not fit is
  // dropped from all (`tight`): the light and the tip still say it.
  let lanesOf = "";
  function drawLanes(list) {
    let box = headBox.querySelector(":scope > .lanes");
    const now = JSON.stringify(list);
    if (!list.length) { if (box) box.remove(); return; }
    if (box && now === lanesOf) return;
    lanesOf = now;
    const fresh = el("div", "lanes");
    for (const l of list) {
      const t = fresh.appendChild(headCtl(el("span", "lane" + (l.on ? " on" : "")), "lane:" + l.task));
      t.style.setProperty("--who", l.colour);
      t.title = l.tip + "\n" + l.line;
      t.appendChild(icon("robot", "ic bot"));
      const n = t.appendChild(el("span", "who", l.name));
      n.appendChild(el("small", l.state === "need" ? "need" : null, l.line));
      t.appendChild(el("span", LED[l.state]));
    }
    // Over the tab's own faces and strip: no tab moves as another is picked.
    if (box) box.replaceWith(fresh); else headBox.insertBefore(fresh, headBox.querySelector(":scope > .under, :scope > .strip"));
    fitLanes();
  }
  function fitLanes() {
    const box = headBox.querySelector(":scope > .lanes");
    if (!box) return;
    box.classList.remove("tight");
    box.classList.toggle("tight", [...box.querySelectorAll("small")].some(s => s.scrollWidth > s.clientWidth));
  }
  addEventListener("resize", fitLanes);

  // The header, drawn from the app's `head`; none: the app draws it natively. Its frame stays
  // across pushes so the line can turn and the dots flare; a change of shape draws it anew.
  function drawHead(h) {
    const first = !head || headOf !== key || !headBox.firstChild;
    const shape = h && [h.collapsed, h.badge, h.title, h.prompt, h.tip, JSON.stringify(h.place), JSON.stringify(h.machine), JSON.stringify(h.controls), h.view, h.drawer, h.pulled, h.strip].join("\u0001");
    const wasShape = head && head.shape;
    head = h ? { ...h, shape } : null;
    headOf = key;
    if (!h) { headBox.textContent = ""; lineEl = null; tipOn = false; return; }
    if (first || shape !== wasShape) {
      headBox.textContent = "";
      headBox.appendChild(h.collapsed ? compact(h) : expanded(h));
      if (h.strip) headBox.appendChild(ctl(el("div", "strip"), "talk:strip"));
      lineEl = null;
    }
    const box = headBox.firstChild;
    if (!h.collapsed) {
      const av = box.querySelector(".av");
      av.className = "av " + (h.state === "idle" || h.state === "fail" ? "" : h.state);
      av.querySelector(".led").className = LED[h.state];
      av.querySelector(".led").style.opacity = h.state === "done" ? 0 : 1;
      drawDots(box.querySelector(".mx"), h.dots, first);
      drawLine(box.querySelector(".tline"), h.status, first || !lineEl);
      drawFaces(box, h.lanes.length ? null : h.faces);
      const was = box.querySelector(":scope > .ctxbar"), bar = ctxBar(h);
      if (was && bar) { was.className = bar.className; was.style.width = bar.style.width; was.title = bar.title; }
      else if (was) was.remove();
      else if (bar) box.appendChild(bar);
    } else {
      const fresh = compact(h);
      box.replaceWith(fresh);
    }
    drawLanes(h.lanes);
    // In a call the faces are the picked tab's: under the tabs.
    let under = headBox.querySelector(":scope > .under");
    if (h.lanes.length && h.faces) {
      under ??= headBox.insertBefore(el("div", "under"), headBox.querySelector(":scope > .strip"));
      drawFaces(under, h.faces);
    } else if (under) under.remove();
    drawTip();
  }

  // The matrix's hover: where the time went, each station used, most first; the footer, the calls
  // and the model's share. Words are the core's, as text.
  function drawTip() {
    let tip = headBox.querySelector(".mxtip");
    const w = head && !head.collapsed && head.spent;
    if (!tipOn || !w) { if (tip) { tip.remove(); report(); } return; }
    const fresh = ctl(el("div", "mxtip"), "talk:spent");
    const top = fresh.appendChild(el("div", "h"));
    top.appendChild(el("span", null, "Where the time went"));
    if (w.total) top.appendChild(el("span", null, w.total));
    for (const r of w.rows) {
      const row = fresh.appendChild(el("div", "mxrow" + (r.on || r.wait ? " on" : "")));
      row.appendChild(icon(STATION_ICON[r.station] || "tool", "ic"));
      const nm = row.appendChild(el("span", "nm", r.name));
      if (r.tops) nm.appendChild(el("small", null, r.tops));
      row.appendChild(el("span", "n", r.calls + "×"));
      row.appendChild(el("span", "pc", r.pct == null ? "–" : r.pct + "%"));
      const bar = row.appendChild(el("span", "bar")).appendChild(el("i"));
      bar.style.width = Math.round(Math.min(Math.max(r.bar, 0), 1) * 100) + "%";
    }
    const f = fresh.appendChild(el("div", "f"));
    f.appendChild(el("span", null, w.calls + (w.calls === 1 ? " call" : " calls") + (w.model == null ? "" : " · model " + w.model + "% of the time")));
    if (tip) tip.replaceWith(fresh); else headBox.appendChild(fresh);
    placeTip();
    report();
  }

  // Under the matrix, kept inside the page.
  function placeTip() {
    const tip = headBox.querySelector(".mxtip"), mx = headBox.querySelector(".mx");
    if (!tip || !mx) return;
    const at = mx.getBoundingClientRect(), box = headBox.getBoundingClientRect();
    tip.style.left = Math.max(8, Math.min(at.left - box.left, innerWidth - tip.offsetWidth - 8)) + "px";
    tip.style.top = (at.bottom - box.top + 6) + "px";
  }

  // The header's clicks: each button by its native id, as its click. By id from press to release, not
  // `click`: a push that redraws the header between them would lose it.
  let pressed = null;
  headBox.addEventListener("mousedown", e => {
    const b = e.target.closest("[data-head]");
    pressed = b && !b.classList.contains("off") ? { id: b.dataset.head, of: key } : null;
    // A kept pane's Done: the press focuses it and redraws its header (Stop comes), so it acts now.
    if (pressed && keptPage && pressed.id === "talk-done") {
      post({ t: "head", id: pressed.id });
      pressed = null;
    }
  });
  headBox.addEventListener("mouseup", e => {
    const b = e.target.closest("[data-head]"), was = pressed;
    pressed = null;
    // Released on the button pressed, in the conversation pressed in.
    if (!b || !was || b.dataset.head !== was.id || was.of !== key || b.classList.contains("off")) return;
    post(b.dataset.face ? { t: "head", id: was.id, face: b.dataset.face } : { t: "head", id: was.id, cmd: e.metaKey });
  });
  headBox.addEventListener("click", e => { if (e.target.closest("[data-head]")) e.preventDefault(); });


  // ---- Places in the draft ----

  const textBox = () => foot.querySelector(".field .text.keys, .field .text");
  // The UTF-16 place of DOM point (node, offset) in the draft's text: the caret element counts none.
  function placeOf(node, offset) {
    const box = textBox();
    if (!box || !composer || !composer.draft || !box.contains(node)) return null;
    if (!composer.draft.text) return 0;
    let at = 0;
    const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (n.parentElement.closest(".ghost, .kbdtip")) continue;
      if (n === node) return at + offset;
      at += n.length;
    }
    // An element's place: the text before its child `offset`.
    if (node.nodeType === 1) {
      const range = document.createRange(); range.setStart(box, 0); range.setEnd(node, offset);
      return range.toString().length;
    }
    return at;
  }
  function placeAt(x, y) {
    const p = document.caretPositionFromPoint ? document.caretPositionFromPoint(x, y) : null;
    if (p) return placeOf(p.offsetNode, p.offset);
    const r = document.caretRangeFromPoint(x, y);
    return r ? placeOf(r.startContainer, r.startOffset) : null;
  }

  // Where the caret is, and the places straight above and below it: the app's ↑ and ↓.
  let caretSaid = "";
  function caret() {
    const c = foot.querySelector(".text .caret"), box = textBox();
    if (!c || !box) return;
    const r = c.getBoundingClientRect(), b = box.getBoundingClientRect();
    const line = 20;
    const up = r.top - line >= b.top - 1 ? placeAt(r.left, r.top + r.height / 2 - line) : null;
    const down = r.bottom + line <= b.bottom + 1 ? placeAt(r.left, r.top + r.height / 2 + line) : null;
    const said = JSON.stringify([Math.round(r.left), Math.round(r.top), up, down]);
    if (said === caretSaid) return;
    caretSaid = said;
    post({ t: "caret", rect: [r.left, r.top, r.width, r.height], up, down, seen: footSerial });
  }

  // A row's JSON without its times.
  const untimed = r => JSON.stringify(r, (k, v) => (k === "time" ? undefined : v));

  const atFoot = () => scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 24;
  // At the foot, it stays there as the view or its rows change size outside a push (the dock or
  // window shrinks, a narrower page rewraps): only a scroll moves it off. `stuckAt`: where it was
  // then; a scroll elsewhere (the user's) decides again, our own scroll to it does not.
  let stuck = true, stuckAt = 0;
  const stick = at => { stuck = at; stuckAt = scroll.scrollTop; };
  // Only the user's hand leaves the foot: a press held in the transcript or its bar, or a vertical
  // wheel over it in the last second (a slow page scrolls late). The browser's own scroll (a clamp,
  // a reflow) goes back.
  let holding = false, wheeled = -Infinity;
  scroll.addEventListener("pointerdown", () => { holding = true; }, { capture: true, passive: true });
  for (const ev of ["pointerup", "pointercancel"]) addEventListener(ev, () => { holding = false; }, { capture: true, passive: true });
  addEventListener("wheel", e => {
    if (e.deltaY !== 0 && (scroll.contains(e.target) || latestEl.contains(e.target))) wheeled = performance.now();
  }, { capture: true, passive: true });
  const byHand = () => holding || performance.now() - wheeled < 1000;
  // Still following: nothing scrolled since, or only the browser did.
  const keep = () => stuck && !anchor && (scroll.scrollTop === stuckAt || !byHand());
  const toFoot = () => { scroll.scrollTop = scroll.scrollHeight; stick(true); };
  scroll.addEventListener("scroll", () => {
    if (scroll.scrollTop === stuckAt) return;
    if (keep()) toFoot(); else stick(atFoot());
  }, { passive: true });
  const restick = new ResizeObserver(() => { if (keep()) toFoot(); });
  restick.observe(scroll);
  restick.observe(stream);

  // ↓ Jump to latest: over the stream's foot while scrolled away from the newest; nothing moves.
  const latestEl = ctl(el("span", "act latest", "↓ Jump to latest"), "talk:chat-latest");
  latestEl.title = "Back to the newest message";
  latestEl.hidden = true;
  foot.parentElement.appendChild(latestEl);
  // Shown with a composer (the app knows the control then), never under an open menu or list.
  function latest() {
    const away = !atFoot() && rows.size > 0 && !!composer && !menu && !document.querySelector(".fswitch");
    latestEl.hidden = !away;
    if (away) latestEl.style.bottom = foot.offsetHeight + asksBox.offsetHeight + 10 + "px";
  }
  const toLatest = () => { scroll.scrollTop = scroll.scrollHeight; latest(); report(); };
  // Its sneak label, as its press.
  window.chatLatest = toLatest;
  // Another theme: its colours, by variable (`theme_json`).
  window.chatTheme = colours => {
    for (const [name, value] of Object.entries(colours)) document.documentElement.style.setProperty(name, value);
  };
  latestEl.addEventListener("mousedown", e => { if (e.button !== 0) return; e.preventDefault(); toLatest(); });
  // A wheel over it scrolls the transcript under it.
  latestEl.addEventListener("wheel", e => { e.preventDefault(); scroll.scrollTop += e.deltaY; }, { passive: false });
  // A resize, or the foot growing, may leave the newest out of view without a scroll.
  new ResizeObserver(() => latest()).observe(scroll);

  // What the app pushes: rows changed (by id) and the order of all of them, the working line, the
  // composer when it changed. After its frame, the page says it drew it (`drew`): an echo's time.
  // The push waiting for its frame to say it drew; each group's open, as drawn.
  let drew = null;
  // The rows' order last placed (`window.chat`).
  let placed = "";
  // A `data-first` row drawn once has its size remembered (`contain-intrinsic-size: auto`): skipped
  // from then on. One round at a time: a hidden page's pushes (no frames) keep no replaced rows.
  let clearing = false;
  function firstsDrawn() {
    if (clearing) return;
    clearing = true;
    requestAnimationFrame(() => {
      // Laid out in this frame, cleared at the next; one made meanwhile waits for another round.
      const drawn = [...stream.querySelectorAll(":scope > [data-first]")];
      requestAnimationFrame(() => {
        clearing = false;
        drawn.forEach(e => delete e.dataset.first);
        if (stream.querySelector(":scope > [data-first]")) firstsDrawn();
      });
    });
  }
  const opens = e => [...e.querySelectorAll("details[data-group]")].map(d => d.open).join();
  window.chat = patch => {
    const tin = T(), sent = window.__sent;
    // The view shrunk since (no scroll): still following.
    const follow = !anchor && (atFoot() || keep());
    const kept = anchor && rows.get(anchor.id);
    const was = kept ? kept.el.getBoundingClientRect().top : 0;
    const anew = patch.reset || patch.key !== key;
    if (anew) { rows.clear(); stream.textContent = ""; slipBox.textContent = ""; asksBox.textContent = ""; workingEl = null; droppedEl = null; saidEl = null; card = null; ask = null; menu = null; placed = ""; }
    // The app read these clicks: its rows say how the groups are now.
    for (const [id, h] of held) if (h.n <= (patch.clicks || 0) || patch.key !== key) held.delete(id);
    key = patch.key;
    keptPage = !!patch.kept;
    // The new-task box's page: its composer alone (`boxEl`).
    document.documentElement.classList.toggle("box", key === "box");
    document.body.classList.toggle("box", key === "box");
    // Ask's card (`drawSlip`): the slip alone.
    document.documentElement.classList.toggle("ask", key === "ask");
    document.body.classList.toggle("ask", key === "ask");
    // A waiting agent's card in a code city: the card alone, no composer.
    document.documentElement.classList.toggle("city", key === "city");
    document.body.classList.toggle("city", key === "city");
    revision = patch.revision;
    still = patch.still;
    quiet = !!patch.quiet;
    document.body.classList.toggle("still", still);
    document.body.classList.toggle("clear", !!patch.clear);
    calm = !!patch.calm;
    document.body.classList.toggle("calm", calm);
    let made = false;
    // The looks' pictures before their rows; those let go forgotten (ids are a conversation's own).
    if (patch.reset) lookPics.clear();
    if (patch.looks) {
      for (const [id, pic] of Object.entries(patch.looks.new)) lookPics.set(id, pic);
      const ids = new Set(patch.looks.ids.map(String));
      for (const id of lookPics.keys()) if (!ids.has(id)) lookPics.delete(id);
    }
    for (const [id, r] of Object.entries(patch.rows)) {
      const old = rows.get(id);
      const e = row(r);
      // Only a clock moved: its words change in place, so a selection or scroll in the row stays.
      const before = old && old.el.querySelectorAll("[data-time]"), after = e.querySelectorAll("[data-time]");
      // A group opened by a click the app refused is drawn again, closed.
      if (old && untimed(old.r) === untimed(r) && before.length === after.length && opens(old.el) === opens(e)) {
        before.forEach((t, n) => { if (t.textContent !== after[n].textContent) t.textContent = after[n].textContent; });
        old.r = r;
        continue;
      }
      if (old) old.el.replaceWith(e);
      rows.set(id, { el: e, r });
      // Laid out whole until drawn once (`data-first`): skipped, it would measure 60px here (anchor,
      // foot). Not a whole new transcript's: the latest are followed, the rest stay skipped.
      if (!anew) { e.dataset.first = ""; made = true; }
    }
    const order = patch.order.map(String);
    const on = new Set(order);
    for (const [id, r] of rows) if (!on.has(id)) { r.el.remove(); rows.delete(id); }
    // Its count as of this push; gone at none.
    if (droppedEl && !patch.dropped) { droppedEl.remove(); droppedEl = null; }
    if (patch.dropped) {
      droppedEl = droppedEl || el("div", "dropped");
      const said = patch.dropped + " earlier entries are not kept here; the session's file has them.";
      if (droppedEl.textContent !== said) droppedEl.textContent = said;
    }
    // The rows' places, only when their order changed: a key's push (the composer alone) leaves them.
    const placing = order.join() + "|" + !!patch.dropped;
    if (placing !== placed) {
      let at = 0;
      const place = e => { if (stream.children[at] !== e) stream.insertBefore(e, stream.children[at] || null); at++; };
      if (patch.dropped && droppedEl) place(droppedEl);
      for (const id of order) place(rows.get(id).el);
      placed = placing;
    }
    // The working line kept while its words are (its shimmer runs on), its clock from this push.
    const same = workingEl && patch.working && working && patch.working.label === working.label && patch.working.waits === working.waits && patch.working.wakes === working.wakes;
    working = patch.working ? { ...patch.working, at: performance.now() } : null;
    if (!same) {
      if (workingEl) workingEl.remove();
      workingEl = working ? think(working) : null;
      if (workingEl) stream.appendChild(workingEl);
    } else if (working.wakes == null) {
      // Its glyph as `still` says now: a turn waiting on the user draws ●.
      const g = workingEl.querySelector(".glyph"), now = spun("think", working.waits || reduced());
      if (g.textContent !== now) g.textContent = now;
      const n = workingEl.querySelector(".tokens"), count = working.tokens || "";
      if (n.textContent !== count) n.textContent = count;
    }
    if (workingEl) tick();
    // While idle, how long ago the last message came (`View::said`), under the last row.
    said = patch.said ?? null;
    if (!said && saidEl) { saidEl.remove(); saidEl = null; }
    if (said) {
      saidEl = saidEl || el("div", "rule said");
      ago();
      if (stream.lastElementChild !== saidEl) stream.appendChild(saidEl);
    }
    for (const [id, src] of Object.entries(patch.thumbs || {})) thumbs.set(id, src);
    for (const [id, src] of Object.entries(patch.proof_thumbs || {})) proofThumbs.set(id, src);
    if (patch.proof_thumbs) pictured(stream);
    // A removed image's thumbnail forgotten, as the app forgets it.
    if ("foot" in patch) for (const id of thumbs.keys()) if (!(patch.foot && (patch.foot.images.includes(id) || patch.foot.task && patch.foot.task.chips.some((c) => c.crop && c.crop[0] === id)))) thumbs.delete(id);
    if ("card" in patch) card = patch.card;
    if ("ask" in patch) ask = patch.ask;
    if ("menu" in patch) menu = patch.menu;
    if ("foot" in patch) drawFoot(patch.foot);
    else if ("card" in patch || patch.proof_thumbs) drawFoot(composer);
    if ("head" in patch) drawHead(patch.head);
    if ("asks" in patch) drawAsks(patch.asks);
    if ("slip" in patch) drawSlip(patch.slip);
    const anchored = kept && rows.get(anchor.id);
    if (anchored) scroll.scrollTop += anchored.el.getBoundingClientRect().top - was;
    else if (follow) scroll.scrollTop = scroll.scrollHeight;
    anchor = null;
    // A row the user opened stays put: stuck only if it left the view at its very foot.
    stick(anchored ? scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 1 : atFoot());
    if (made) firstsDrawn();
    latest();
    report();
    const serial = patch.serial;
    if (patch.foot !== undefined || patch.slip !== undefined) footSerial = serial;
    const dom = T();
    // One `drew` a frame, the newest push's: a hidden page's pushes wait for its next frame.
    const first = !drew;
    drew = { serial, tin, dom, sent };
    if (first) requestAnimationFrame(() => {
      const d = drew;
      drew = null;
      post({ t: "drew", serial: d.serial });
      motion();
      const raf = T();
      if (window.__trace) {
        const event = key === "box" ? "p_box" : "p_chat";
        setTimeout(() => trace(event, { in: d.tin, dom: d.dom, raf, after: T(), serial: d.serial, sent: d.sent }), 0);
      }
    });
  };

  // The stream's controls near the view: its rows stack in order, so the first is found by halving
  // and the rest read until one is below it. Not every control of a long transcript, each key.
  function streamControls(clip) {
    const kids = stream.children, slack = 40;
    let lo = 0, hi = kids.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (kids[mid].getBoundingClientRect().bottom < clip.top - slack) lo = mid + 1; else hi = mid;
    }
    const out = [];
    for (let i = lo; i < kids.length && kids[i].getBoundingClientRect().top <= clip.bottom + slack; i++) {
      if (kids[i].dataset.control) out.push(kids[i]);
      out.push(...kids[i].querySelectorAll("[data-control]"));
    }
    return out;
  }

  // Where each control is, in the page's points, the part on show: the app's sneak labels and tests.
  let reporting = false;
  function report() {
    if (reporting) return;
    reporting = true;
    requestAnimationFrame(() => {
      reporting = false;
      if (key === "box") fitBox();
      const view = document.body.getBoundingClientRect(), out = [];
      placeTip();
      const clip = scroll.getBoundingClientRect();
      // In the page's order: the head's, the stream's near the view, the dock's, Jump to latest.
      const all = [...slipBox.querySelectorAll("[data-control]"), ...headBox.querySelectorAll("[data-control]"), ...streamControls(clip), ...(asksBox.firstChild ? [asksBox, ...asksBox.querySelectorAll("[data-control]")] : []), ...foot.querySelectorAll("[data-control]"), latestEl];
      for (const e of all) {
        // A closed group's calls are laid out, not drawn; one opened before the app read the click
        // is not on show to it yet.
        const calls = e.closest("details > .calls");
        if (calls && (!calls.parentElement.open || held.has(calls.parentElement.dataset.group))) continue;
        // So is a shut line's exact text.
        if (e.closest(".line:not([open]) > .raw")) continue;
        const r = e.getBoundingClientRect();
        // The transcript's own are cut by its scroll; the dock's by the page.
        const list = e.closest(".fswitch .rows, .c8-menu, .c8-opts, .c8-body, .slip > .lines");
        const by = scroll.contains(e) ? clip : asksBox.contains(e) ? asksBox.getBoundingClientRect() : list ? list.getBoundingClientRect() : view;
        // A question's rows are cut by their own scroll and by the card's.
        const whole = list && list.matches(".c8-opts") ? list.parentElement.getBoundingClientRect() : by;
        const top = Math.max(r.top, by.top, whole.top), bottom = Math.min(r.bottom, by.bottom, whole.bottom);
        const left = Math.max(r.left, by.left), right = Math.min(r.right, by.right);
        if (bottom - top > 1 && right - left > 1) out.push([e.dataset.control, left, top, right - left, bottom - top]);
      }
      post({ t: "controls", rects: out, seen: key === "box" || key === "ask" || key === "city" ? footSerial : undefined });
      caret();
    });
  }
  scroll.addEventListener("scroll", () => { latest(); report(); }, { passive: true });
  asksBox.addEventListener("scroll", () => report(), { passive: true });
  // Its lines' own scroll, which does not bubble.
  slipBox.addEventListener("scroll", () => report(), { passive: true, capture: true });
  addEventListener("resize", () => { cutAsks(); latest(); report(); });
  new ResizeObserver(() => { cutAsks(); latest(); }).observe(asksBox);

  // ---- The user's hand ----

  // The transcript's clicks: a group's head, a call's row or file, a link, a picture, a diff's path. The app
  // opens and closes; the page keeps what was clicked where it was.
  stream.addEventListener("click", e => {
    trace("p_click", {});
    const copy = e.target.closest("[data-copy]");
    if (copy) {
      const n = copy.dataset.n;
      post(n == null ? { t: "copy", id: +copy.dataset.id, of: copy.dataset.copy } : { t: "copy", id: +copy.dataset.id, of: "code", n: +n });
      return;
    }
    // Wake now, on the sleeping agent's line: the dock's offers have their own listener.
    const wake = e.target.closest("[data-offer]");
    if (wake) return post({ t: "offer", do: wake.dataset.offer });
    const link = e.target.closest("a[data-link]");
    if (link) {
      e.preventDefault();
      const say = link.closest("[data-say]");
      if (say) post({ t: "link", id: +say.dataset.say, n: +link.dataset.link, cmd: e.metaKey });
      return;
    }
    const pic = e.target.closest("img[data-pic]");
    if (pic) {
      const say = pic.closest("[data-say]"), you = pic.closest("[data-you]");
      const id = say ? +say.dataset.say : you ? +you.dataset.you : null;
      if (id !== null) post({ t: "picture", id, n: +pic.dataset.pic, cmd: e.metaKey });
      return;
    }
    const path = e.target.closest("[data-diffpath]");
    if (path) { post({ t: "diff_path", id: +path.dataset.call, file: +path.dataset.diffpath, cmd: e.metaKey }); return; }
    const step = e.target.closest("[data-step]");
    if (step && !getSelection().toString()) { post({ t: "step", id: +step.dataset.step }); return; }
    // A block's line opens in place: nothing the app holds, and the view stays where it is.
    if (lineClick(e)) {
      stick(false);
      requestAnimationFrame(() => { stick(atFoot()); latest(); report(); });
      return;
    }
    const head = e.target.closest("summary");
    if (head) {
      // One that holds words for Send never folds.
      if (head.classList.contains("still")) { e.preventDefault(); return; }
      const g = head.parentElement;
      // Its <details> opens or closes after this handler: held so until the app reads the click.
      held.set(g.dataset.group, { open: !g.open, n: ++clicks });
      if (window.__trace) setTimeout(() => trace("p_toggled", { open: g.open, calls: g.querySelectorAll(".call").length }), 0);
      anchor = { id: g.dataset.group };
      post({ t: "group", id: +g.dataset.group, n: clicks });
      return;
    }
    const r = e.target.closest(".call[data-row], .amsg-to[data-row]");
    if (r && !getSelection().toString()) {
      if (e.target.closest(".file")) { post({ t: "call_file", id: +r.dataset.row }); return; }
      const top = r.closest("[data-group]") || r.parentElement.closest(".stream > *") || r;
      anchor = { id: (top.dataset.group || top.dataset.row || r.dataset.row) };
      post({ t: "row", id: +r.dataset.row });
    }
  });

  // A line's sneak label, as its click.
  window.chatLine = name => {
    const at = [...stream.querySelectorAll(".line > summary, .raw > summary")].find(s => s.dataset.control === "chat-line:" + name);
    if (at) at.click();
  };

  // The dock's presses: each control acts on the press, as the native ones, and the field keeps
  // the keyboard; a press in the text places the caret there (the app's draft), a drag selects.
  foot.addEventListener("scroll", report, { capture: true, passive: true });
  let dragging = false, dragAt = null;
  // A link in the question on show: the app opens the one it parsed there, by number.
  const askLink = (a, how) => ask && post({ t: "ask_link", by: ask.by, run: ask.run, ticket: ask.ticket, tab: ask.tab, n: +a.dataset.link, ...how });
  foot.addEventListener("mousedown", e => {
    if (e.button !== 0) return;
    const t = e.target;
    const act = t.closest("[data-act]"), q = t.closest("[data-queue]"), b = t.closest("[data-brief]"), cp = t.closest("[data-card-proof]");
    const o = t.closest("[data-offer]"), img = t.closest("[data-image]"), c = t.closest("[data-card]");
    const k = t.closest("[data-ask]"), mi = t.closest("[data-menu]"), mn = t.closest("[data-mention]");
    const mo = t.closest("[data-more]"), ov = t.closest("[data-over]"), tg = t.closest("[data-tag]"), ch = t.closest("[data-chip]"), th = t.closest("[data-there]");
    if (th) { e.preventDefault(); return post({ t: "there", on: th.dataset.there }); }
    if (act || q || b || cp || o || img || c || k || mi || mn || mo || ov || tg || ch) e.preventDefault();
    const ln = t.closest("a[data-link]");
    if (ln) { e.preventDefault(); return askLink(ln, { cmd: e.metaKey }); }
    if (mi) return post({ t: "menu", n: +mi.dataset.menu });
    if (mn) return post({ t: "mention", n: +mn.dataset.mention });
    if (mo) return post({ t: "more", mark: mo.dataset.more });
    if (ov) return post({ t: "over", marks: [...foot.querySelectorAll(".picks [data-more]")].filter((p) => p.hidden).map((p) => p.dataset.more) });
    if (tg) return post({ t: "tag", mark: tg.dataset.tag });
    if (ch) return post({ t: "chip", id: ch.dataset.chip });
    if (c) return post({ t: "card", by: card && card.by, run: card && card.run, ticket: card ? card.ticket : -1, do: c.dataset.card });
    if (k) {
      const m = { t: "ask", by: ask && ask.by, run: ask && ask.run, ticket: ask ? ask.ticket : -1, do: k.dataset.ask };
      if (k.dataset.tab != null) m.tab = +k.dataset.tab;
      if (k.dataset.row != null) m.row = +k.dataset.row;
      return post(m);
    }
    if (act) return post({ t: act.dataset.act });
    if (q) return post({ t: "queue", id: +q.dataset.queue, edit: q.dataset.edit === "1" });
    if (cp) return post({ t: "card_proof", n: +cp.dataset.cardProof });
    if (b) { const n = b.dataset.n; return post(n == null ? { t: "brief", do: b.dataset.brief } : { t: "brief", do: b.dataset.brief, n: +n, cmd: e.metaKey }); }
    if (o) return post({ t: "offer", do: o.dataset.offer });
    if (img) return post({ t: "image_remove", image: img.dataset.image });
    if (t.closest(".field .text") && composer && composer.draft) {
      e.preventDefault();
      const at = composer.draft.text ? placeAt(e.clientX, e.clientY) : 0;
      if (at != null) { dragging = true; dragAt = at; post({ t: "press", at, count: Math.min(e.detail || 1, 3), shift: e.shiftKey, seen: footSerial }); }
      return;
    }
    if (t.closest(".composer")) { e.preventDefault(); post({ t: "keys" }); }
  });
  addEventListener("mousemove", e => {
    // The field gone under a drag (a redraw with no draft): the drag ends.
    const field = dragging && (e.buttons & 1) ? textBox() : null;
    if (!field) { dragging = false; return; }
    const box = field.getBoundingClientRect();
    const x = Math.min(Math.max(e.clientX, box.left + 1), box.right - 1), y = Math.min(Math.max(e.clientY, box.top + 1), box.bottom - 1);
    const at = placeAt(x, y);
    if (at != null && at !== dragAt) { dragAt = at; post({ t: "drag", at, seen: footSerial }); }
  });
  addEventListener("mouseup", () => { dragging = false; });

  // The transcript's selection: the app's ⌘C asks for it (`chatCopy`).
  let selected = false;
  document.addEventListener("selectionchange", () => {
    const s = getSelection();
    const has = !s.isCollapsed && stream.contains(s.anchorNode) && s.toString().length > 0;
    if (has !== selected) { selected = has; post({ t: "selection", has }); }
  });
  // Where the last press was: ⌘A is the transcript's after one in it (the app's `chatSelectAll`).
  document.addEventListener("mousedown", e => {
    if (e.button === 0 && !["box", "ask", "city"].includes(key)) post({ t: "pressed", in: scroll.contains(e.target) });
  }, true);
  window.chatSelectAll = () => getSelection().selectAllChildren(stream);
  window.chatDeselect = () => getSelection().removeAllRanges();
  // A right press at a place on the page: a link there has a menu, the app's.
  window.chatMenu = (x, y) => {
    const at = document.elementFromPoint(x, y), link = at && at.closest("a[data-link]"), say = link && link.closest("[data-say]");
    if (say) post({ t: "link", id: +say.dataset.say, n: +link.dataset.link, menu: true });
    else if (link && foot.contains(link)) askLink(link, { menu: true });
  };
  // In parts of 32,768 UTF-16 units, each under the app's message limit, a pair never split; the
  // app asks for each after the one before (`chatCopyPart`). MOST is the core's `MAX_COPY_PARTS`.
  let copying = null;
  window.chatCopy = serial => {
    const text = getSelection().toString(), PART = 32768, MOST = 512, parts = [];
    for (let at = 0; at < text.length;) {
      let end = Math.min(at + PART, text.length);
      if (end < text.length && /[\uD800-\uDBFF]/.test(text[end - 1])) end--;
      parts.push(text.slice(at, end)); at = end;
    }
    if (!parts.length) parts.push("");
    copying = null;
    if (parts.length > MOST) return post({ t: "copied", serial, part: 0, of: 0, text: "" });
    copying = { serial, parts };
    window.chatCopyPart(serial, 0);
  };
  window.chatCopyPart = (serial, n) => {
    if (!copying || copying.serial !== serial || n >= copying.parts.length) return;
    const of = copying.parts.length, text = copying.parts[n];
    if (n === of - 1) copying = null;
    post({ t: "copied", serial, part: n, of, text });
  };

  // A scroll's frame times, once it settles: the app's measure of smooth scrolling.
  // One rAF at a time (`asked`): a scroll after a settle whose last rAF still waits would count twice, 0 ms apart.
  let frames = [], last = 0, settle = 0, counting = false, asked = false;
  function count(now) {
    asked = false;
    if (!counting) return;
    if (last) frames.push(now - last);
    last = now;
    asked = true;
    requestAnimationFrame(count);
  }
  scroll.addEventListener("scroll", () => {
    if (!counting) { counting = true; last = 0; if (!asked) { asked = true; requestAnimationFrame(count); } }
    clearTimeout(settle);
    settle = setTimeout(() => {
      counting = false;
      const sorted = frames.slice().sort((a, b) => a - b);
      frames = [];
      if (!sorted.length) return;
      const at = p => sorted[Math.round((sorted.length - 1) * p)];
      post({ t: "frames", n: sorted.length, p50: at(0.5), p95: at(0.95), max: sorted[sorted.length - 1] });
    }, 300);
  }, { passive: true });

  // The app begins this page's frames: at once on a push or the user's hand, and at the display's
  // rate while something moves (a spinner, the shimmer, a caret's blink, a transition). Said when
  // that changes; a change of its own otherwise (the clock) asks for one frame.
  let moving = false;
  // A GIF that plays (`anim`, the app's) steps only on frames: one in view moves (else it steps only at a push, e.g. a key).
  function gifInView() {
    const v = scroll.getBoundingClientRect();
    return [...document.querySelectorAll("img[data-anim]")].some(g => { const r = g.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom && r.right > v.left && r.left < v.right; });
  }
  function motion() {
    const now = (!reduced() && !!document.querySelector("[data-spin]")) || document.getAnimations().some(a => a.playState === "running") || gifInView();
    if (now !== moving) { moving = now; post({ t: "moving", on: now }); }
  }
  for (const ev of ["animationstart", "animationend", "animationcancel", "transitionrun", "transitionend", "transitioncancel"]) {
    document.addEventListener(ev, () => setTimeout(motion, 0));
  }
  // A GIF scrolled into view or out: at once, not at the next second's check.
  scroll.addEventListener("scroll", motion, { passive: true });

  // Spinners at 10 fps; still under Reduce Motion (a still ● for the thinking glyph, ⠿ for a call).
  // Off show (`__shown`, the app's) its clock and spinners wait: nothing of it is drawn.
  setInterval(() => {
    if (window.__shown === false) return;
    const was = workingEl && workingEl.querySelector(".elapsed").textContent;
    const breathed = tick();
    if (frame % 10 === 0) motion();
    frame++;
    const calm = reduced();
    for (const s of document.querySelectorAll("[data-spin]")) s.textContent = spun(s.dataset.spin, calm);
    if (!moving && workingEl && (breathed || workingEl.querySelector(".elapsed").textContent !== was)) post({ t: "frame" });
  }, 100);

  post({ t: "ready" });
})();
