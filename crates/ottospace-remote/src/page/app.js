// The phone's page for the remote dev transport (docs/ai/remote-devices/plan.md, "The phone's page").
// Served at /v1/<token>/: every request is relative to it. Text from the Mac goes in by
// textContent only: an agent's words are data, never markup.
'use strict';

const S = {
  grants: {}, seq: 0, epoch: null, live: false,
  tasks: [], repos: [], cards: [], status: null, prs: null, agents: null, routines: null,
  conv: {}, brief: {}, changes: {}, diff: {}, work: {}, screens: {}, screenSeq: {},
  open: {}, calls: {}, picks: {}, pane: {},
  say: null, draft: {},
};
let route = parse();

// ---- helpers

function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat(Infinity)) if (kid != null && kid !== false) el.append(kid instanceof Node ? kid : String(kid));
  return el;
}

async function api(path, body) {
  const init = body === undefined ? { cache: 'no-store' }
    : { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
  const res = await fetch(path, init);
  let json = null;
  try { json = await res.json(); } catch { /* an empty body */ }
  if (!res.ok) throw Object.assign(new Error((json && json.error) || `HTTP ${res.status}`), { status: res.status });
  return json;
}

let toastTimer;
function toast(text, bad) {
  document.querySelector('.toast')?.remove();
  const el = h('div', { class: bad ? 'toast bad' : 'toast', role: 'status' }, text);
  document.body.append(el);
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.remove(), 3500);
}

// A POST that says why it failed. Returns its JSON, or null.
async function act(path, body, done) {
  try {
    const json = await api(path, body || {});
    if (done) toast(done);
    return json;
  } catch (err) {
    toast(err.message, true);
    if (err.status === 403) grants();
    return null;
  }
}

function ago(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  return s < 60 ? 'now' : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`;
}

// A plain https link, opened with no Referer (the page's URL holds the token).
function link(url, props, ...kids) {
  if (!/^https:\/\//.test(url || '')) return null;
  return h('a', { ...props, href: url, target: '_blank', rel: 'noreferrer noopener' }, kids);
}

// Static icons, built as SVG nodes (the CSP allows no markup from strings). A string is a
// path; `c` a circle (cx, cy, r); `r` a rect (x, y, w, h, rx). The PR icons are the
// conversation page's (assets/conversation/page.html); the tools' are plainer ones of its own.
const ICONS = {
  menu: ['M2.5 5.5h11M2.5 10.5h7'], back: ['M10 3L5 8l5 5'], chev: ['M6 3l5 5-5 5'], more: ['M3.5 8h0M8 8h0M12.5 8h0'],
  up: ['M8 13V3M3.5 7.5L8 3l4.5 4.5'], stop: [{ r: [4.5, 4.5, 7, 7, 1] }], check: ['M3 8.5l3 3 7-7'],
  enter: ['M6 6.5l-3 3 3 3M3 9.5h7a3 3 0 0 0 3-3V3'], ext: ['M6.5 3H3v10h10V9.5M9.5 3H13v3.5M13 3L7.5 8.5'],
  tasks: ['M5.5 4h8M5.5 8h8M5.5 12h8M2.5 4h0M2.5 8h0M2.5 12h0'], pen: ['M10.5 2.5l3 3-8 8H2.5v-3z M9 4l3 3'],
  shell: ['M2.5 4.5l3.5 3.5-3.5 3.5M8 12h5.5'], read: ['M4 1.5h5l3 3v10H4z M9 1.5v3h3'], edit: ['M10.5 2.5l3 3-8 8H2.5v-3z'],
  search: [{ c: [7, 7, 4.5] }, 'M10.5 10.5l3.5 3.5'], web: [{ c: [8, 8, 6] }, 'M2 8h12M8 2c2 2 2 10 0 12M8 2c-2 2-2 10 0 12'],
  agent: [{ r: [3, 5, 10, 8, 2] }, 'M8 2.5V5M6 9h0M10 9h0'], tool: [{ c: [8, 8, 2] }, 'M8 2v2.5M8 11.5V14M2 8h2.5M11.5 8H14'],
  mcp: ['M6 1.5v4M10 1.5v4M4 5.5h8v2a4 4 0 0 1-8 0zM8 11.5v3'], ask: [{ c: [8, 8, 6] }, 'M6.2 6.3a1.9 1.9 0 0 1 3.7.5c0 1.3-1.9 1.6-1.9 2.7M8 11.6h0'],
  pr: [{ c: [4, 3.5, 1.5] }, { c: [4, 12.5, 1.5] }, { c: [12, 12.5, 1.5] }, 'M4 5v6M12 11V6.5a2 2 0 0 0-2-2H7.5M9 3l-1.5 1.5L9 6'],
  merged: [{ c: [4, 3.5, 1.6] }, { c: [4, 12.5, 1.6] }, { c: [12, 8, 1.6] }, 'M4 5.1v5.8M4 5.1c0 2 2 2.9 4 2.9h2.4'],
  clock: [{ c: [8, 8, 6] }, 'M8 4.5V8l2.5 1.5'], mic: [{ r: [6, 1.5, 4, 8, 2] }, 'M3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2.5'],
  close: ['M4 4l8 8M12 4l-8 8'], skill: ['M8 1.5l1.6 4.3 4.4.2-3.4 2.8 1.2 4.3L8 10.6l-3.8 2.5 1.2-4.3L2 6l4.4-.2z'],
};
function icon(name, size = 20, cls) {
  const NS = 'http://www.w3.org/2000/svg';
  const make = (tag, attrs) => {
    const el = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    return el;
  };
  const svg = make('svg', { width: size, height: size, viewBox: '0 0 16 16', fill: name === 'stop' ? 'currentColor' : 'none', stroke: 'currentColor',
    'stroke-width': name === 'more' ? 2.2 : 1.6, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' });
  if (cls) svg.setAttribute('class', cls);
  for (const s of ICONS[name]) {
    svg.append(typeof s === 'string' ? make('path', { d: s })
      : s.c ? make('circle', { cx: s.c[0], cy: s.c[1], r: s.c[2] })
        : make('rect', { x: s.r[0], y: s.r[1], width: s.r[2], height: s.r[3], rx: s.r[4] }));
  }
  return svg;
}

// As the core's `chat_page::tool_icon`, plus `mcp__*` and AskUserQuestion.
const TOOL_ICONS = new Map([['Bash', 'shell'], ['PowerShell', 'shell'], ['BashOutput', 'shell'], ['KillShell', 'shell'],
  ['Read', 'read'], ['NotebookRead', 'read'], ['LS', 'read'], ['Skill', 'skill'], ['Edit', 'edit'], ['Write', 'edit'], ['MultiEdit', 'edit'], ['NotebookEdit', 'edit'],
  ['Grep', 'search'], ['Glob', 'search'], ['WebFetch', 'web'], ['WebSearch', 'web'], ['Task', 'agent'], ['Agent', 'agent'], ['AskUserQuestion', 'ask']]);
function toolIcon(tool) { return String(tool).startsWith('mcp__') ? 'mcp' : TOOL_ICONS.get(tool) || 'tool'; }

// A tool's name as words: "AskUserQuestion" → "Asked a question", "WebFetch" → "Web fetch".
function toolWords(tool) {
  if (tool === 'AskUserQuestion') return 'Asked a question';
  const words = String(tool).replace(/^mcp__/, '').replace(/[_-]+/g, ' ').replace(/([a-z])([A-Z])/g, '$1 $2').toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

// What an agent does now, for a row's muted line.
function doingWords(doing) {
  if (!doing) return null;
  return doing === 'AskUserQuestion' ? 'Waiting for your answer' : /^\w+$/.test(doing) ? `${toolWords(doing)}…` : doing;
}

function plural(n, one) { return `${n} ${one}${n === 1 ? '' : 's'}`; }

function task(id) { return S.tasks.find((t) => t.id === id); }

// A task's terminals, and the one on show: what is drawn and what input goes to.
function terminals(id) { return (S.work[id]?.panes || []).flatMap((p) => p.tabs).filter((t) => t.kind === 'terminal'); }
// The terminal picked (or typed into) closed: input waits for another pick.
function lostPane(id) { return S.pane[id] != null && !terminals(id).some((t) => t.id === S.pane[id]); }
function shownPane(id) {
  const terms = terminals(id);
  return (terms.find((t) => t.id === S.pane[id]) || terms[0])?.id ?? null;
}

// ---- routes: #/  #/repos  #/agents  #/routines  #/new  #/say  #/t/<id>/<chat|changes|term>  #/t/<id>/diff/<path>

function parse() {
  const parts = location.hash.replace(/^#\/?/, '').split('/');
  if (['new', 'repos', 'agents', 'routines', 'say'].includes(parts[0])) return { view: parts[0] };
  if (parts[0] === 't' && /^\d+$/.test(parts[1] || '')) {
    const task = Number(parts[1]);
    if (parts[2] === 'diff') {
      // A bad escape (`%`) or no path names no file: the task's Changes instead.
      let path = '';
      try { path = decodeURIComponent(parts.slice(3).join('/')); } catch { /* not a path */ }
      return path ? { view: 'diff', task, path } : { view: 'changes', task };
    }
    return { view: ['changes', 'term'].includes(parts[2]) ? parts[2] : 'chat', task };
  }
  return { view: 'home' };
}

function go(hash) { location.hash = hash; }

// ---- reading: what the view on show reads, each by a key

// The keys: the transport's topics, and two of the page's own: `tools/<task>/<group>` (an open
// group's calls) and `diff/<task>` (the file on show).
function loads() {
  const t = route.task;
  switch (route.view) {
    case 'home': return ['tasks', 'cards', 'status'];
    case 'repos': return ['prs', 'status'];
    case 'agents': return ['agents', 'tasks', 'status'];
    case 'routines': return ['routines', 'status'];
    case 'new': return ['tasks'];
    case 'say': return ['tasks'];
    case 'chat': return ['tasks', 'cards', `conversation/${t}`, `brief/${t}`, ...Object.keys(S.open).filter((k) => k.startsWith(`${t}/`)).map((k) => `tools/${k}`)];
    case 'changes': return ['tasks', `changes/${t}`];
    case 'diff': return ['tasks', `changes/${t}`, `diff/${t}`];
    case 'term': {
      const pane = shownPane(t);
      return ['tasks', `workspace/${t}`, ...(pane == null ? [] : [`terminal/${pane}`])];
    }
  }
  return [];
}

// The topic whose change makes a key stale.
function source(key) {
  const [kind, id] = key.split('/');
  return kind === 'tools' ? `conversation/${id}` : kind === 'diff' ? `changes/${id}` : key;
}

function read(key) {
  const [kind, id, sub] = key.split('/');
  switch (kind) {
    case 'conversation': case 'brief': case 'changes': case 'workspace': return api(`tasks/${id}/${kind}`);
    case 'tools': return api(`tasks/${id}/conversation/tools/${sub}`);
    case 'terminal': return api(`terminals/${id}`);
    case 'diff': {
      const path = route.path;
      return api(`tasks/${id}/changes/file?path=${encodeURIComponent(path)}`).then((json) => ({ ...json, path }));
    }
  }
  return api(kind);
}

function store(key, data) {
  const [kind, id, sub] = key.split('/');
  switch (kind) {
    case 'tasks': S.tasks = data.tasks; S.repos = data.repos || []; break;
    case 'cards': S.cards = data.cards; break;
    case 'status': S.status = data; break;
    case 'prs': S.prs = data.repos; break;
    case 'agents': S.agents = data.agents; break;
    case 'routines': S.routines = data; break;
    case 'conversation': {
      S.conv[id] = data;
      // A group that is gone is no longer open.
      const groups = new Set(data.entries.filter((e) => e.kind === 'tools').map((e) => `${id}/${e.group}`));
      for (const k of Object.keys(S.open)) if (k.startsWith(`${id}/`) && !groups.has(k)) { delete S.open[k]; delete S.calls[k]; }
      break;
    }
    case 'workspace':
      S.work[id] = data;
      // Its tabs carry their screens: pushed ones older than it go.
      for (const t of terminals(id)) if (!(S.screenSeq[t.id] > data.seq)) delete S.screens[t.id];
      break;
    case 'terminal': S.screens[id] = data; S.screenSeq[id] = data.seq; break;
    case 'tools': if (S.open[`${id}/${sub}`]) S.calls[`${id}/${sub}`] = data; break;
    default: S[kind][id] = data;
  }
}

// Each key's requests are numbered: a response older than the newest applied is dropped.
const asked = {};
const applied = {};
async function load(key) {
  const n = asked[key] = (asked[key] || 0) + 1;
  const data = await read(key);
  if (n < (applied[key] || 0)) return;
  applied[key] = n;
  store(key, data);
}

// Reads the view's keys (those `changed` makes stale, when given) and paints once.
async function refresh(changed) {
  // A full read's workspace carries each terminal's screen.
  // A live socket pushes each terminal's screen: no read of it.
  const list = loads().filter((k) => (changed && !(S.live && k.startsWith('terminal/')) ? changed.includes(source(k)) : !k.startsWith('terminal/')));
  if (!list.length) return;
  const done = await Promise.allSettled(list.map(load));
  // A checkout or file no longer there (404) says so in its view, not as a toast.
  done.forEach((d, i) => {
    const [kind, id] = list[i].split('/');
    if (d.status === 'rejected' && d.reason.status === 404 && (kind === 'changes' || kind === 'diff')) S[kind][id] = { gone: true, path: route.path };
  });
  // An open group whose calls cannot be read (it is gone) says nothing.
  const bad = done.find((d, i) => d.status === 'rejected' && !list[i].startsWith('tools/') && !S[list[i].split('/')[0]]?.[list[i].split('/')[1]]?.gone);
  if (bad) toast(bad.reason.message, true);
  paint();
}

// What belongs to an epoch (tickets, groups, panes) goes with it.
function forget() {
  S.picks = {}; S.screens = {}; S.screenSeq = {}; S.open = {}; S.calls = {}; S.pane = {}; S.work = {}; S.cards = [];
}

// ---- live: the WebSocket, else long polls of `changes`

function changed(msg) {
  if (msg.resync || (S.epoch && msg.epoch !== S.epoch)) {
    S.epoch = msg.epoch;
    S.seq = msg.seq;
    forget();
    return refresh();
  }
  S.seq = Math.max(S.seq, msg.seq);
  if (msg.changed?.length) refresh(msg.changed);
}

let socket = null;
let everHello = false; // a socket has upgraded once: a drop is retried, never polled
let pollOnly = false; // the socket never upgrades here (a proxy, a CSP refusing ws:)
let tries = 0;
let again;

function listen() { if (pollOnly) poll(); else connect(); }

function connect() {
  if (socket || document.hidden) return;
  const url = new URL(`events?since=${S.seq}&epoch=${S.epoch || ''}`, location.href);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  let ws;
  try { ws = new WebSocket(url); } catch { pollOnly = true; return poll(); }
  socket = ws;
  let hello = false;
  // No hello in 5 s (a proxy holding the upgrade): give up on this one.
  const timer = setTimeout(() => { if (!hello) ws.close(); }, 5000);
  ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.type === 'hello') { hello = everHello = true; tries = 0; setLive(true); grants(); }
    else if (msg.type === 'changes') changed(msg);
    else if (msg.type === 'terminal') {
      // Newer than any read of it still on its way.
      const key = `terminal/${msg.pane}`;
      asked[key] = applied[key] = (asked[key] || 0) + 1;
      S.screens[msg.pane] = msg.screen;
      S.screenSeq[msg.pane] = msg.seq;
      // Only the screen is drawn again: a whole repaint would replace a button under a finger.
      if (route.view === 'term' && shownPane(route.task) === msg.pane) ui?.main.querySelector('.term')?.replaceWith(screen(msg.screen));
    }
  };
  ws.onclose = () => {
    clearTimeout(timer);
    if (socket === ws) socket = null;
    setLive(false);
    if (!everHello) { pollOnly = true; return poll(); }
    // It worked before: try again, 1 s, 2 s, 4 s… 30 s at most.
    clearTimeout(again);
    if (!document.hidden) again = setTimeout(connect, Math.min(30000, 1000 * 2 ** tries++));
  };
}

let polling = false;
async function poll() {
  if (polling) return;
  polling = true;
  setLive(true);
  while (!document.hidden) {
    try {
      changed(await api(`changes?since=${S.seq}&wait=25000&epoch=${S.epoch || ''}`));
    } catch (err) {
      setLive(false);
      // Another token (or the listener restarted with a new one): this page's URL is dead.
      if (err.message === 'Not Found') return dead();
      await new Promise((r) => setTimeout(r, 3000));
      setLive(true);
    }
  }
  polling = false;
  setLive(false);
}

function dead() {
  polling = false;
  ui = null;
  document.getElementById('app').replaceChildren(h('main', null, h('p', { class: 'empty' }, 'This link no longer works: run `ottospace remote` on the Mac for the new one.')));
}

function setLive(on) {
  S.live = on;
  for (const el of document.querySelectorAll('.live')) el.classList.toggle('ok', on);
  for (const el of document.querySelectorAll('.livetext')) el.textContent = on ? 'live' : 'offline';
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden || !ui) return;
  // Back from sleep: what changed meanwhile, then live again.
  refresh();
  grants();
  tries = 0;
  clearTimeout(again);
  if (!socket && !polling) listen();
});

// ---- painting

function live() { return h('i', { class: S.live ? 'led live ok' : 'led live', title: 'Live' }); }

// A top bar: its left button, its title, its action; under it the task's views, when `under`.
function bar(left, title, right, under) {
  return [h('div', { class: 'bar' }, left, h('h1', null, live(), h('span', null, title)), right || h('span')), under];
}

function backButton(hash) { return h('button', { class: 'icon', onclick: () => go(hash), 'aria-label': 'Back' }, icon('back')); }

// A section's bar: the menu, its name, a new task.
function sectionBar(title) {
  return bar(h('button', { class: 'icon', onclick: () => menu(true), 'aria-label': 'Menu' }, icon('menu')), title,
    S.grants.start ? h('button', { class: 'icon', onclick: () => go('#/new'), 'aria-label': 'New task' }, icon('pen')) : null);
}

function counts() {
  const st = S.status;
  return st ? [st.needs_you ? [h('b', null, `${st.needs_you} ${st.needs_you === 1 ? 'needs' : 'need'} you`), ' · '] : null, `${st.working} working`,
    st.background ? ` · ${st.background} in background` : null, st.queued ? ` · ${st.queued} queued` : null] : null;
}

// The drawer: the sections, the live status, a new task.
function side() {
  const st = S.status;
  const item = (view, hash, name, label, count, hot) => h('button', {
    class: 'item', 'aria-current': route.view === view ? 'page' : null, onclick: () => { menu(false); go(hash); },
  }, icon(name), h('span', null, label), count ? h('small', { class: hot ? 'n' : null }, count) : null);
  return [
    h('div', { class: 'name' }, 'Taloplex'),
    h('div', { class: 'status' }, live(), h('span', { class: 'livetext' }, S.live ? 'live' : 'offline'), st ? h('span', null, '· ', counts()) : null),
    S.grants.start ? h('button', { class: 'start', onclick: () => { menu(false); go('#/new'); } }, icon('pen', 18), 'New task') : null,
    item('home', '#/', 'tasks', 'Tasks', st?.needs_you, true),
    item('repos', '#/repos', 'pr', 'Repos'),
    item('agents', '#/agents', 'agent', 'Agents', st?.working),
    item('routines', '#/routines', 'clock', 'Routines'),
  ];
}

function menu(on) {
  if (!ui) return;
  ui.nav.classList.toggle('open', on);
  ui.side.inert = !on;
}

function tabs(id) {
  const tab = (view, label) => h('button', { role: 'tab', 'aria-selected': String(route.view === view), onclick: () => go(`#/t/${id}/${view}`) }, label);
  return h('div', { class: 'seg', role: 'tablist' }, tab('chat', 'Chat'), tab('changes', 'Changes'), tab('term', 'Terminal'));
}

function cardView(card, inTask) {
  const key = `${card.task}:${card.run}:${card.ticket}`;
  const picks = (S.picks[key] ||= card.questions.map(() => []));
  const ready = picks.every((p) => p.length);
  return h('div', { class: 'card' },
    inTask ? null : h('button', { class: 'task', onclick: () => go(`#/t/${card.host}/chat`) },
      h('span', null, card.title), h('span', null, ago(card.since)), icon('chev', 14, 'chev')),
    card.questions.map((q, qi) => [
      q.header && q.question ? h('div', { class: 'hd' }, q.header) : null,
      h('div', { class: 'q' }, q.question || q.header),
      h('div', { class: 'opts' }, q.options.map((o, oi) => h('button', {
        class: 'opt', 'aria-pressed': String(picks[qi].includes(oi)), disabled: !S.grants.answer,
        onclick: () => {
          picks[qi] = q.multi ? (picks[qi].includes(oi) ? picks[qi].filter((x) => x !== oi) : [...picks[qi], oi]) : [oi];
          paint();
        },
      }, h('span', null, o.label, o.description ? h('small', null, o.description) : null),
      h('span', { class: q.multi ? 'pick multi' : 'pick' }, icon('check', 13))))),
    ]),
    S.grants.answer ? h('button', {
      class: 'pill', disabled: !ready,
      onclick: async (ev) => {
        const button = ev.currentTarget;
        button.disabled = true;
        const ok = await act(`cards/${card.task}/answer`, { ticket: card.ticket, run: card.run, answers: picks }, 'Answered');
        button.disabled = false;
        if (ok) { delete S.picks[key]; refresh(['cards', 'tasks', `conversation/${card.host}`]); }
      },
    }, 'Answer') : null);
}

const GROUPS = [['needs_you', 'Needs you', 'warn'], ['running', 'Running', 'run'], ['sleeping', 'Sleeping', 'ring'], ['captured', 'Captured', 'ring'], ['on_hold', 'On hold', ''], ['done', 'Done', 'ok']];

function taskRow(t, led) {
  const sub = [doingWords(t.doing), t.repo?.split('/').pop(), t.agent && `@${t.agent}`, t.needs && 'needs a reply'].filter(Boolean).join(' · ');
  return h('button', { class: 'row', onclick: () => go(`#/t/${t.id}/chat`) },
    h('i', { class: `led ${led}` }),
    h('span', { class: 'body' }, h('span', { class: 'title' }, t.title), sub ? h('span', { class: 'sub' }, sub) : null),
    // Only what stands out: P3 is every task's default.
    t.priority && t.priority < 3 ? h('span', { class: 'pri' }, `P${t.priority}`) : null,
    icon('chev', 14, 'chev'));
}

function home() {
  const carded = new Set(S.cards.map((c) => c.host));
  return {
    head: sectionBar('Tasks'),
    body: [
      S.status ? h('p', { class: 'summary' }, counts()) : null,
      GROUPS.map(([g, title, led]) => {
        const rows = S.tasks.filter((t) => t.group === g && !(g === 'needs_you' && carded.has(t.id)));
        const cards = g === 'needs_you' ? S.cards : [];
        if (!rows.length && !cards.length) return null;
        return [h('h2', null, title), cards.map((c) => cardView(c)), rows.map((t) => taskRow(t, led))];
      }),
      !S.cards.length && !S.tasks.length ? h('p', { class: 'empty' }, 'No tasks.') : null],
  };
}

// A pull request: its task's chat on a tap, GitHub by the arrow.
function prRow(pr) {
  const state = pr.state === 'open' && pr.draft ? 'draft' : pr.state;
  const checks = new Map([['pending', ['Checks running', 't-warn']], ['passing', ['Checks passed', 't-ok']], ['failing', ['Checks failed', 't-err']]]).get(pr.checks);
  const said = new Map([['draft', 'Draft'], ['merged', 'Merged'], ['closed', 'Closed']]).get(state);
  const inside = [
    h('span', { class: `pr ${['open', 'draft', 'merged', 'closed'].includes(state) ? state : ''}` }, icon(state === 'merged' ? 'merged' : 'pr', 18)),
    h('span', { class: 'body' },
      h('span', { class: 'title' }, pr.title || pr.branch || `#${pr.number}`),
      h('span', { class: 'sub' }, [`#${pr.number}`, said].filter(Boolean).join(' · '), checks ? [' · ', h('span', { class: checks[1] }, checks[0])] : null,
        pr.branch && pr.title ? [' · ', h('code', null, pr.branch)] : null))];
  if (pr.task == null) return link(pr.url, { class: 'row flat' }, inside, icon('ext', 16, 'chev')) || h('div', { class: 'row flat' }, inside);
  return h('div', { class: 'row flat' },
    h('button', { class: 'hit', onclick: () => go(`#/t/${pr.task}/chat`) }, inside),
    link(pr.url, { class: 'ext', 'aria-label': 'Open on GitHub' }, icon('ext', 16)),
    icon('chev', 14, 'chev'));
}

function repos() {
  const list = S.prs;
  return {
    head: sectionBar('Repos'),
    body: !list ? h('p', { class: 'empty' }, 'Loading…') : !list.length ? h('p', { class: 'empty' }, 'No repositories listed.')
      : list.map((r) => [h('h2', null, r.name),
        !r.read ? h('p', { class: 'quiet' }, 'Not read yet.') : !r.prs.length ? h('p', { class: 'quiet' }, 'No pull requests.') : r.prs.map(prRow)]),
  };
}

const WAITS = new Map([['question', 'Waiting for your answer'], ['permission', 'Waiting for permission'], ['input', 'Waiting for input'], ['turn', 'Waiting for your message']]);

// A live session: its task, what it does, how full its context is.
function agentRow(a) {
  const t = a.task == null ? null : task(a.task);
  const waiting = a.state === 'waiting';
  const subs = a.subagents?.count;
  const inside = [
    h('i', { class: `led ${a.state === 'working' ? 'run' : waiting ? 'warn' : ''}` }),
    h('span', { class: 'body' },
      h('span', { class: 'title' }, a.task == null ? 'No task' : t ? t.title : `Task ${a.task}`),
      h('span', { class: 'sub' }, waiting ? WAITS.get(a.waits_for) || 'Waiting' : a.state === 'working' ? 'Working' : a.state === 'sleeping' ? 'Sleeping' : a.state,
        a.file ? [' · ', h('code', null, a.file)] : null, subs ? ` · ${plural(subs, 'sub-agent')}` : null),
      h('span', { class: 'sub mono' }, [a.runner, a.model].filter(Boolean).join(' · '))),
    a.context == null ? null : h('span', { class: `ctx ${a.context_level === 'red' ? 't-err' : a.context_level === 'amber' ? 't-warn' : ''}`, title: 'Context used' }, `${Math.round(a.context * 100)}%`)];
  return a.task == null ? h('div', { class: 'row' }, inside)
    : h('button', { class: 'row', onclick: () => go(`#/t/${a.task}/chat`) }, inside, icon('chev', 14, 'chev'));
}

function agents() {
  const list = S.agents;
  return {
    head: sectionBar('Agents'),
    body: !list ? h('p', { class: 'empty' }, 'Loading…') : !list.length ? h('p', { class: 'empty' }, 'No agent is running.')
      : [h('p', { class: 'summary' }, plural(list.length, 'live session')), h('div', { class: 'gap' }), list.map(agentRow)],
  };
}

// A routine: its schedule and next fire, whether it is armed, its latest run.
const ARMED = new Map([['on', ['run', 'Armed']], ['changed', ['warn', 'Changed since armed']], ['off', ['', 'Off']]]);
const RUN_LEVELS = new Map([['critical', 't-warn'], ['immediate', 't-err']]);
function routineRow(r) {
  const [led, armed] = ARMED.get(r.armed) || ['', r.armed];
  const next = r.next_fire == null ? null : new Date(r.next_fire).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' });
  const run = r.run;
  const inside = [
    h('i', { class: `led ${led}` }),
    h('span', { class: 'body' },
      h('span', { class: 'title' }, r.name),
      h('span', { class: 'sub' }, armed, r.missed ? h('span', { class: 't-warn' }, ' · missed a fire') : null,
        r.armed === 'on' && next ? ` · next ${next}` : null, r.bypass ? h('span', { class: 't-warn' }, ' · bypasses permissions') : null),
      h('span', { class: 'sub mono' }, r.schedule || r.kind,
        run ? [' · last run ', h('span', { class: run.limited ? 't-warn' : RUN_LEVELS.get(run.level) || null }, run.limited ? 'usage limit' : run.level || run.state.replace('_', ' '))] : null))];
  return run ? h('button', { class: 'row', onclick: () => go(`#/t/${run.task}/chat`) }, inside, icon('chev', 14, 'chev'))
    : h('div', { class: 'row' }, inside);
}

function routines() {
  const d = S.routines;
  // By the Mac's groups: two repositories of one name stay two.
  const groups = new Map();
  for (const r of d?.routines || []) groups.set(r.group, [...(groups.get(r.group) || []), r]);
  return {
    head: sectionBar('Routines'),
    body: !d ? h('p', { class: 'empty' }, 'Loading…') : !d.on ? h('p', { class: 'empty' }, 'Routines are off on the Mac.')
      : [d.paused ? h('p', { class: 'summary t-warn' }, 'Paused on the Mac: none fires.') : null,
        d.broken ? h('p', { class: 'quiet' }, `${plural(d.broken, 'routine file')} could not be read.`) : null,
        !d.routines.length ? h('p', { class: 'empty' }, 'No routines.')
          : [...groups.values()].map((rows) => [h('h2', null, rows[0].repo ?? 'Global'), rows.map(routineRow)])],
  };
}

function briefView(id) {
  const b = S.brief[id];
  if (!b) return null;
  const brief = b.summary?.brief;
  const needs = b.needs || brief?.needs_you;
  const lines = [needs && h('div', { class: 'needs' }, needs), brief?.status && h('div', null, brief.status), brief?.next && h('div', { class: 'sub' }, `Next: ${brief.next}`)].filter(Boolean);
  const links = (brief?.artifacts || []).map((a) => link(a.url, null, a.label)).filter(Boolean);
  if (!lines.length && !links.length) return null;
  return h('div', { class: 'brief' }, lines, links.length ? h('div', { class: 'links' }, links) : null);
}

// An assistant's text: a fenced block as code (a fence is ``` at a line's start, closed by one
// alone on a later line; any other ``` is text), `code` and **bold** inline, the rest as written.
function prose(text) {
  const lines = text.split('\n');
  const out = [];
  let para = [];
  const flush = () => {
    const said = para.join('\n').replace(/^\n+|\n+$/g, '');
    if (said) out.push(h('p', null, inline(said)));
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const end = lines[i].startsWith('```') ? lines.findIndex((l, j) => j > i && /^```\s*$/.test(l)) : -1;
    if (end < 0) { para.push(lines[i]); continue; }
    flush();
    out.push(h('pre', null, lines.slice(i + 1, end).join('\n')));
    i = end;
  }
  flush();
  return out;
}

function inline(text) {
  // Matches sit at odd indices; an unmatched ` or ** stays as written.
  return text.split(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/).map((bit, i) =>
    i % 2 === 0 ? bit : bit[0] === '`' ? h('code', null, bit.slice(1, -1)) : h('b', null, bit.slice(2, -2)));
}

function notice(n) {
  const what = new Map([['interrupted', 'Interrupted'], ['compacted', 'Context compacted'], ['failed', `Failed: ${n.kind}`], ['error', `Error: ${n.kind}${n.retrying ? ' (retrying)' : ''}`],
    ['allowed', `Allowed ${n.tool} ${n.label || ''}`], ['denied', `Denied ${n.tool} ${n.label || ''}`]]).get(n.notice);
  return h('div', { class: ['failed', 'error', 'denied'].includes(n.notice) ? 'note bad' : 'note' }, what || String(n.notice).replace('_', ' '));
}

// One call as words: its tool, then what it was given.
function callWords(c) {
  return [toolWords(c.tool), c.label && c.label !== c.tool ? h('code', null, c.label) : null, c.state === 'failed' ? h('span', { class: 'failed' }, ' failed') : null];
}

function callsView(key) {
  const calls = S.calls[key];
  if (!calls) return h('div', { class: 'calls' }, h('div', { class: 'call' }, h('i', { class: 'spin' }), h('span', { class: 'desc' }, 'Loading…')));
  return h('div', { class: 'calls' }, calls.calls.map((c) => h('div', { class: c.sub ? 'call sub' : 'call' },
    icon(toolIcon(c.tool), 16),
    h('div', { class: 'desc' }, callWords(c), c.output ? h('pre', null, c.output + (c.output_cut ? '\n…' : '')) : null))));
}

// A run of calls as one bordered row: "Used 2 tools ›", its calls on a tap.
function groupView(id, e) {
  const key = `${id}/${e.group}`;
  const open = !!S.open[key];
  return h('div', { class: 'group' },
    h('button', {
      'aria-expanded': String(open), title: e.title, onclick: async () => {
        if (S.open[key]) { delete S.open[key]; delete S.calls[key]; return paint(); }
        S.open[key] = true;
        paint();
        try { await load(`tools/${key}`); } catch (err) { toast(err.message, true); }
        paint();
      },
    }, e.running ? h('i', { class: 'spin' }) : icon('tool', 16),
    h('span', { class: 'what' }, `${e.running ? 'Using' : 'Used'} ${plural(e.calls, 'tool')}`),
    h('span', { class: 'meta' }, e.failed ? h('span', { class: 'failed' }, `${e.failed} failed`) : null, icon('chev', 14, 'chev'))),
    open ? callsView(key) : null);
}

function chat(id) {
  const c = S.conv[id];
  // Its own agent's card, and its members'.
  const cards = S.cards.filter((k) => k.host === id);
  const card = cards.find((k) => k.task === id);
  if (!c) return [briefView(id), h('p', { class: 'empty' }, 'Loading…')];
  if (!c.native) return [briefView(id), h('p', { class: 'empty' }, 'This task runs in a terminal: see Terminal.'), cards.map((k) => cardView(k, true))];
  const body = [];
  if (!c.entries.length && !c.queued.length && !cards.length) body.push(h('p', { class: 'empty' }, 'No messages yet.'));
  let shown = false; // what it does now is already a row
  for (const e of c.entries) {
    // Its tags (`>app`) as the Mac's pills, beside the label.
    if (e.kind === 'user') body.push(h('div', { class: 'you' }, h('span', { class: 'lbl' }, 'You', (e.tags || []).map((t) => h('span', { class: 'tag' }, t))), e.text));
    else if (e.kind === 'assistant') body.push(h('div', { class: 'say' }, prose(e.text)));
    else if (e.kind === 'note') body.push(h('div', { class: 'note' }, e.text));
    else if (e.kind === 'notice') body.push(notice(e.notice));
    else if (e.kind === 'tools') body.push(groupView(id, e));
    else if (e.kind === 'tool') {
      const running = e.state === 'running';
      if (running && e.tool === c.doing) shown = true;
      // Its question is the card below.
      if (running && card && e.tool === 'AskUserQuestion') continue;
      body.push(h('div', { class: running ? 'tool now' : 'tool' }, running ? h('i', { class: 'spin' }) : icon(toolIcon(e.tool), 16),
        h('span', { class: 'what' }, running && e.tool === 'AskUserQuestion' ? 'Waiting for your answer' : callWords(e))));
    }
  }
  // The cards it waits on, where they were asked; what its own agent does now, unless that asks.
  body.push(cards.map((k) => cardView(k, true)));
  if (!card && c.doing && !shown) body.push(h('div', { class: 'tool now' }, h('i', { class: 'spin' }), h('span', { class: 'what' }, doingWords(c.doing))));
  c.queued.forEach((q, i) => body.push(h('div', { class: 'you queued' },
    h('span', { class: 'lbl' }, c.held ? 'Queued · waiting for you' : 'Queued',
      !i && S.grants.answer ? h('button', { onclick: () => act(`tasks/${id}/queue/send`, {}, 'Sent') }, 'Send now') : null), q.text)));
  return [briefView(id), h('div', { class: 'stream' }, body)];
}

function changesView(id) {
  const c = S.changes[id];
  if (!c) return [h('p', { class: 'empty' }, 'Loading…')];
  if (c.gone) return [h('p', { class: 'empty' }, 'No checkout to read for this task.')];
  if (!c.files.length) return [h('p', { class: 'empty' }, `No changes from ${c.base || 'its base'}.`)];
  const body = [h('div', { class: 'meta-line' }, h('span', null, `${plural(c.totals.files, 'file')} changed from ${c.base}`),
    h('span', { class: 'path' }), h('span', { class: 'add' }, `+${c.totals.added}`), h('span', { class: 'rem' }, `−${c.totals.removed}`))];
  body.push(c.files.map((f) => {
    const cut = f.path.lastIndexOf('/');
    return h('button', { class: 'row flat', onclick: () => go(`#/t/${id}/diff/${encodeURIComponent(f.path)}`) },
      h('span', { class: 'body' }, h('span', { class: 'title' }, f.path.slice(cut + 1)),
        h('span', { class: 'sub mono' }, [cut > 0 ? f.path.slice(0, cut) : null, f.kind].filter(Boolean).join(' · '))),
      f.binary ? h('span', { class: 'tag' }, 'binary') : h('span', { class: 'count' },
        f.added || !f.removed ? h('span', { class: 'add' }, `+${f.added}`) : null, f.removed ? h('span', { class: 'rem' }, `−${f.removed}`) : null),
      icon('chev', 14, 'chev'));
  }));
  if (c.truncated) body.push(h('p', { class: 'empty' }, 'More files than listed.'));
  return body;
}

function diffView(id) {
  const d = S.diff[id];
  const f = S.changes[id]?.files?.find((x) => x.path === route.path);
  const body = [h('div', { class: 'meta-line' }, h('span', { class: 'path' }, route.path),
    f && !f.binary ? [h('span', { class: 'add' }, `+${f.added}`), h('span', { class: 'rem' }, `−${f.removed}`)] : null)];
  if (!d || d.path !== route.path) return body.concat(h('p', { class: 'empty' }, 'Loading…'));
  if (d.gone) return body.concat(h('p', { class: 'empty' }, 'No longer changed.'));
  if (d.binary) return body.concat(h('p', { class: 'empty' }, 'A binary file.'));
  body.push(h('div', { class: 'diff' }, h('div', null, d.hunks.map((hk, i) => [
    i || hk.skipped ? h('div', { class: 'hunk' }, hk.skipped ? `⋯ ${plural(hk.skipped, 'line')} skipped` : '⋯') : null,
    hk.lines.map((l) => h('div', { class: `ln ${l.kind}` }, h('i', null, l.new ?? ''), h('b', null, l.kind === 'add' ? '+' : l.kind === 'remove' ? '−' : ' '), l.text)),
  ]))));
  if (d.truncated) body.push(h('p', { class: 'empty' }, `Cut at ${d.max_lines} lines.`));
  return body;
}

function screen(s) {
  if (!s) return h('div', { class: 'term' }, '…');
  // Without the blank rows under the last line written.
  let end = s.lines.length;
  while (end > 1 && !s.lines[end - 1].some((run) => run.text.trim())) end--;
  return h('div', { class: 'term' }, s.lines.slice(0, end).map((row, i) => [
    row.map((run) => h('span', { class: [run.fg, run.bold && 'b', run.inverse && 'inv'].filter(Boolean).join(' ') || null }, run.text)),
    i < end - 1 ? '\n' : null,
  ]));
}

function termView(id) {
  if (!S.work[id]) return [h('p', { class: 'empty' }, 'Loading…')];
  const terms = terminals(id);
  const pane = shownPane(id);
  if (pane == null) return [h('p', { class: 'empty' }, 'No terminal in this task.')];
  const pick = (t) => { S.pane[id] = t.id; paint(); load(`terminal/${t.id}`).then(paint, () => {}); };
  return [
    terms.length > 1 || lostPane(id) ? h('div', { class: 'seg panes' }, terms.map((t) => h('button', { 'aria-selected': String(t.id === pane && !lostPane(id)), onclick: () => pick(t) }, t.title))) : null,
    screen(S.screens[pane] || terms.find((t) => t.id === pane).screen)];
}

// The new-task form, built once per visit (a repaint keeps what's typed); `fill` lists the
// repositories once they are read.
function newTask() {
  const text = h('textarea', { rows: 4, placeholder: 'Describe the task', 'aria-label': 'Task' });
  const name = h('span', null, 'No repository');
  const repo = h('select', { 'aria-label': 'Repository' });
  const chip = h('label', { class: 'chip', hidden: true }, name, icon('chev', 12), repo);
  repo.addEventListener('change', () => { name.textContent = repo.selectedOptions[0].textContent; });
  let busy = false;
  const sync = () => { start.disabled = busy || !text.value.trim(); };
  const start = h('button', {
    class: 'round', disabled: true, 'aria-label': 'Start task', onclick: async () => {
      if (busy || !text.value.trim()) return;
      busy = true;
      sync();
      const made = await act('tasks', { text: text.value, ...(repo.value ? { repo: repo.value } : {}) }, 'Task started');
      busy = false;
      sync();
      if (made) go(`#/t/${made.task}/chat`);
    },
  }, icon('up', 18));
  text.addEventListener('input', sync);
  setTimeout(() => text.focus());
  const fill = () => {
    if (repo.dataset.list === S.repos.join('\n')) return;
    repo.dataset.list = S.repos.join('\n');
    const was = repo.value;
    repo.replaceChildren(h('option', { value: '' }, 'No repository'), ...S.repos.map((r) => h('option', { value: r }, r.split('/').pop())));
    repo.value = S.repos.includes(was) ? was : '';
    name.textContent = repo.selectedOptions[0].textContent;
    chip.hidden = !S.repos.length;
  };
  return { fill, body: [h('h2', null, 'What should the agent do?'), h('div', { class: 'compose' }, text, h('div', { class: 'foot' }, chip, h('span'), start))] };
}

// The composer under a task: to its agent, or typed into the terminal on show. It is built
// once per view and stays mounted (a repaint never takes the keyboard away); `sync` sets its
// button. A send clears the field only if it still holds what was sent, and waits for its POST.
function dock(id) {
  const field = (props) => {
    const input = h('textarea', { rows: 1, ...props });
    input.addEventListener('input', () => { input.style.height = 'auto'; input.style.height = `${input.scrollHeight}px`; });
    return input;
  };
  const clear = (input, sent) => { if (input.value === sent) { input.value = ''; input.style.height = ''; } };
  let busy = false;
  if (route.view === 'term') {
    if (!S.grants.control) return null;
    const input = field({ placeholder: 'Type a command', 'aria-label': 'Terminal input', autocapitalize: 'off', autocorrect: 'off', spellcheck: 'false' });
    const sync = () => {
      button.disabled = busy || shownPane(id) == null || lostPane(id);
      input.placeholder = lostPane(id) ? 'That terminal closed: pick another' : 'Type a command';
    };
    // What's typed is for the terminal on show, even if another is shown first later.
    input.addEventListener('input', () => { if (S.pane[id] == null) S.pane[id] = shownPane(id); });
    const button = h('button', {
      class: 'round', 'aria-label': 'Enter', onclick: async () => {
        const pane = shownPane(id);
        if (busy || pane == null || lostPane(id)) return;
        const sent = input.value;
        busy = true;
        sync();
        if (await act(`terminals/${pane}/input`, { text: `${sent}\r` })) clear(input, sent);
        busy = false;
        sync();
      },
    }, icon('enter', 18));
    // Return runs the line, as in a terminal (the phone keyboard's return key).
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); button.click(); }
    });
    return { el: h('div', { class: 'dock over' }, h('div', { class: 'field mono' }, input, button)), sync };
  }
  if (route.view !== 'chat' || !S.grants.answer) return null;
  const input = field({ placeholder: 'Message the agent', 'aria-label': 'Message' });
  // The dispatcher's held words, to edit before they are sent (the slip's Edit).
  if (S.draft[id] != null) { input.value = S.draft[id]; delete S.draft[id]; setTimeout(() => input.focus()); }
  // Stop while the agent works and nothing is typed, else send.
  let stops = null;
  const sync = () => {
    const typed = !!input.value.trim();
    const stop = !typed && !!S.conv[id]?.doing;
    button.disabled = busy || (!typed && !stop);
    if (stop === stops) return;
    stops = stop;
    button.dataset.mode = stop ? 'stop' : 'send';
    button.setAttribute('aria-label', stop ? 'Stop' : 'Send');
    button.replaceChildren(icon(stop ? 'stop' : 'up', 18));
  };
  const button = h('button', {
    class: 'round', onclick: async () => {
      if (busy) return;
      const stop = stops;
      const sent = input.value;
      busy = true;
      sync();
      if (stop) await act(`tasks/${id}/stop`, {}, 'Stopped');
      else if (await act(`tasks/${id}/message`, { text: sent })) clear(input, sent);
      busy = false;
      sync();
    },
  });
  input.addEventListener('input', sync);
  sync();
  return { el: h('div', { class: 'dock' }, h('div', { class: 'field' }, input, button)), sync };
}

// ---- the dispatcher: words said, its slip the whole screen (docs/ai/desktop-tools.md, "the dispatch slip")

// Hold to talk only where the browser gives a microphone (localhost, or HTTPS): plain http:// from
// another device is not a secure context, and the keyboard's own dictation types instead.
const MIC = window.isSecureContext && !!navigator.mediaDevices?.getUserMedia;
const TRUST_WORDS = { send: 'Send', arrange: 'Arrange', held: 'Held' };
let held = null; // the clip being recorded: { stop, cancel }

// `{phase, …}`: `typing`, `recording` (since `t0`), `hearing` (the clip on its way: the Mac writes it
// down, then routes it), `routing` (typed words), `done` (`heard`, `reply`, `status`, `ms`).
function sayReset() { S.say = { phase: 'typing' }; }

// The clip as `voice` takes it: 16 kHz mono 16-bit PCM WAV, averaged down from the mic's rate.
function wav(chunks, rate) {
  const all = new Float32Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) { all.set(c, at); at += c.length; }
  const step = rate / 16000;
  const pcm = new Int16Array(Math.floor(all.length / step));
  for (let i = 0; i < pcm.length; i++) {
    let sum = 0, n = 0;
    for (let j = Math.floor(i * step); j < Math.floor((i + 1) * step) && j < all.length; j++) { sum += all[j]; n++; }
    pcm[i] = Math.max(-1, Math.min(1, n ? sum / n : 0)) * 0x7fff;
  }
  const head = new DataView(new ArrayBuffer(44));
  const text = (o, s) => [...s].forEach((ch, i) => head.setUint8(o + i, ch.charCodeAt(0)));
  text(0, 'RIFF'); head.setUint32(4, 36 + pcm.byteLength, true); text(8, 'WAVE'); text(12, 'fmt ');
  head.setUint32(16, 16, true); head.setUint16(20, 1, true); head.setUint16(22, 1, true);
  head.setUint32(24, 16000, true); head.setUint32(28, 32000, true); head.setUint16(32, 2, true); head.setUint16(34, 16, true);
  text(36, 'data'); head.setUint32(40, pcm.byteLength, true);
  return new Blob([head, pcm], { type: 'audio/wav' });
}

async function record() {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
  const ctx = new AudioContext();
  const src = ctx.createMediaStreamSource(stream);
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks = [];
  node.onaudioprocess = (e) => chunks.push(new Float32Array(e.inputBuffer.getChannelData(0)));
  src.connect(node);
  node.connect(ctx.destination);
  const end = async () => { node.disconnect(); src.disconnect(); stream.getTracks().forEach((t) => t.stop()); await ctx.close(); };
  return { stop: async () => { const rate = ctx.sampleRate; await end(); return wav(chunks, rate); }, cancel: end };
}

// Pressed: the slip opens recording; let go on the button to send, off it to cancel. A minute at
// most. Each press is a session (`S.say`): leaving the slip, or a release before the mic opened
// (its permission asked), cancels it, and a stream that opens late is stopped at once.
async function talkDown(ev) {
  ev.preventDefault();
  if (S.say?.phase === 'recording' || S.say?.phase === 'hearing') return;
  const session = S.say = { phase: 'recording', t0: Date.now() };
  const pressed = ev.currentTarget.getBoundingClientRect();
  let up = null;
  const release = (e) => {
    if (e.pointerId !== ev.pointerId) return;
    window.removeEventListener('pointerup', release);
    window.removeEventListener('pointercancel', release);
    // On the button pressed, or the slip's as drawn now, with a little slack.
    const on = (r) => !!r && e.clientX >= r.left - 16 && e.clientX <= r.right + 16 && e.clientY >= r.top - 16 && e.clientY <= r.bottom + 16;
    up = e.type === 'pointerup' && (on(pressed) || on(document.querySelector('.talk')?.getBoundingClientRect()));
    if (held && S.say === session) talkUp(up);
  };
  window.addEventListener('pointerup', release);
  window.addEventListener('pointercancel', release);
  if (route.view !== 'say') go('#/say'); else paint();
  let clip;
  try { clip = await record(); } catch (err) {
    if (S.say === session) { S.say = { phase: 'typing', error: `No microphone: ${err.message}` }; paint(); }
    return;
  }
  if (S.say !== session || up !== null) {
    await clip.cancel();
    if (S.say === session) { sayReset(); paint(); }
    return;
  }
  held = clip;
  const tick = setInterval(() => {
    if (S.say !== session) return clearInterval(tick);
    if (Date.now() - session.t0 > 59000) return talkUp(true);
    const t = ui?.main.querySelector('.rec-t');
    if (t) t.textContent = clock(Date.now() - session.t0);
  }, 250);
}

async function talkUp(send) {
  const clip = held;
  held = null;
  if (!clip) return;
  if (!send) { await clip.cancel(); sayReset(); return paint(); }
  S.say = { phase: 'hearing', t0: Date.now() };
  paint();
  say(await clip.stop());
}

function clock(ms) { const s = Math.floor(ms / 1000); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; }

// `POST say`: typed words (JSON) or a clip (WAV). Its reply, refused or not, is the slip of the
// session that asked: a reply to one left or replaced is dropped.
async function say(what, context) {
  const t0 = Date.now();
  if (typeof what === 'string') S.say = { phase: 'routing', said: what, t0 };
  const session = S.say;
  paint();
  const init = typeof what === 'string'
    ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ text: what, context: context || {} }) }
    : { method: 'POST', headers: { 'Content-Type': 'audio/wav' }, body: what };
  let status = 0, reply = null;
  try {
    const res = await fetch('say', init);
    status = res.status;
    reply = await res.json().catch(() => null);
  } catch (err) { reply = { error: err.message }; }
  if (S.say !== session) return;
  // No words back (a clip not heard, the router silent): the composer again, saying why.
  if (!reply?.text) { S.say = { phase: 'typing', error: reply?.error || `HTTP ${status}`, said: typeof what === 'string' ? what : '' }; return paint(); }
  S.say = { phase: 'done', heard: reply.text, reply, status, ms: Date.now() - t0 };
  paint();
  refresh(['tasks']);
}

// Open tasks as chips, at most three and "+N", the one it went to lit; a device that may not read
// sees how many, never their titles.
function openChips(lit) {
  const open = S.tasks.filter((t) => t.group !== 'done');
  if (!S.grants.read) return h('p', { class: 'quiet' }, `${plural(open.length, 'open task')} on the Mac`);
  if (!open.length) return null;
  const first = open.filter((t) => t.id === lit).concat(open.filter((t) => t.id !== lit)).slice(0, 3);
  return h('div', { class: 'tags' }, first.map((t) => h('span', { class: lit == null ? 'tag' : t.id === lit ? 'tag lit' : 'tag off' }, t.title)),
    open.length > 3 ? h('span', { class: 'tag off' }, `+${open.length - 3}`) : null);
}

const SAY_ICONS = { message: 'agent', new_task: 'pen', snooze: 'clock' };

// The decision as one line: what, its words, its trust tag (the core's, `show.trust`); held while
// the Mac left it for this device to send.
function willLine(show, heldNow, s) {
  const name = show.title || (show.task != null ? `task ${show.task}` : '');
  const what = { message: `Message ${name}`, new_task: `New task ${name}`, snooze: `Snooze ${name}` }[show.action];
  const trust = heldNow ? 'held' : s.dropped ? null : show.trust;
  const whose = s.sent ? 'the dispatcher\u2019s words \u00b7 you sent them' : s.dropped ? 'the dispatcher\u2019s words \u00b7 dropped'
    : heldNow ? 'the dispatcher\u2019s words' : 'your words, as said';
  // A message's words are the held card's; a snooze says how long.
  const code = show.action === 'message' ? whose : `${show.text} \u00b7 ${whose}`;
  return h('div', { class: 'call' }, icon(SAY_ICONS[show.action] || 'tool', 16),
    h('div', { class: s.dropped ? 'desc gone' : 'desc' }, what, h('code', null, code),
      trust ? h('span', { class: `tag ${trust}` }, TRUST_WORDS[trust] + (trust === 'arrange' ? ' \u00b7 on the Mac' : '')) : null));
}

function sayView() {
  const s = S.say || (sayReset(), S.say);
  const body = [];
  if (s.phase === 'typing' || s.phase === 'routing') {
    // Words typed (or the keyboard's dictation): the composer is the view.
    if (!ui.sayForm) ui.sayForm = sayForm();
    ui.sayForm.text.disabled = s.phase === 'routing';
    ui.sayForm.sync();
    return { led: s.phase === 'routing' ? 'run' : 'ok', body: [s.error ? h('p', { class: 'note bad' }, s.error) : null, ui.sayForm.el,
      s.phase === 'routing' ? h('div', { class: 'tool now' }, h('i', { class: 'spin' }), h('span', { class: 'what' }, 'The dispatcher is deciding\u2026')) : null,
      h('h2', null, 'Open on the Mac'), h('div', { class: 'say-open' }, openChips(null))] };
  }
  ui.sayForm = null;
  if (s.phase === 'recording') {
    body.push(h('div', { class: 'card' }, h('p', { class: 'hd rec' }, 'Recording \u00b7 ', h('span', { class: 'rec-t' }, clock(Date.now() - s.t0))),
      h('p', { class: 'quiet' }, 'The Mac writes it down when you let go.')), h('h2', null, 'Open on the Mac'), openChips(null));
    return { led: 'run', body, foot: h('p', { class: 'note' }, 'Let go to send \u00b7 slide off to cancel') };
  }
  if (s.phase === 'hearing') {
    // Honest: nothing is heard here; the Mac writes the clip down, then the dispatcher decides.
    body.push(h('div', { class: 'tool now' }, h('i', { class: 'spin' }), h('span', { class: 'what' }, 'Sent the clip: the Mac writes it down, then decides\u2026')));
    return { led: 'run', body: [body, h('h2', null, 'Open on the Mac'), openChips(null)] };
  }
  const { reply, status } = s;
  const show = reply.show || {};
  const done = reply.did && !['none', 'reply', 'ask'].includes(reply.did);
  const heldNow = !done && status === 200 && !!show.route && !s.sent && !s.dropped;
  body.push(h('div', { class: 'you' }, h('span', { class: 'lbl' }, 'Heard', h('span', { class: 't' }, `${(s.ms / 1000).toFixed(1)} s`)), s.heard));
  const target = reply.task ?? show.task ?? s.made ?? null;
  body.push(openChips(target));
  // Refused by the Mac: no line says it will be done; the outcome says why.
  if (SAY_ICONS[show.action] && status === 200) {
    body.push(h('h2', null, done || s.sent ? 'Did' : 'Will do'), willLine(show, heldNow, s));
    // A new task shows what Send files: its line with its tags, and where.
    const words = show.action === 'new_task' ? show.body?.text || show.text : show.text;
    const where = show.action === 'new_task' && show.body?.repo ? `in ${show.body.repo}` : null;
    if (heldNow) body.push(h('div', { class: 'card held' }, h('p', { class: 'hd' }, `Held \u00b7 ${show.action === 'new_task' ? 'a new task' : `to ${show.title || `task ${show.task}`}`}`),
      h('p', { class: 'q' }, words), where ? h('p', { class: 'quiet' }, where) : null,
      h('p', { class: 'quiet' }, 'The dispatcher\u2019s words: nothing is sent until you do.')));
  }
  if (show.action === 'reply') body.push(h('h2', null, 'Reply'), h('div', { class: 'say' }, prose(show.text)));
  if (show.action === 'ask') {
    body.push(h('h2', null, 'Which one?'), h('p', { class: 'say' }, show.text),
      h('div', { class: 'opts' }, (show.choices || []).map((c) => h('button', { class: 'opt', onclick: () => say(s.heard, { task: c.task }) },
        h('span', null, c.title || `Task ${c.task}`)))));
  }
  const name = show.title || (show.task != null ? `task ${show.task}` : 'it');
  const out = status !== 200 ? [false, `Not done: ${reply.error || `HTTP ${status}`}`]
    : s.dropped ? [false, 'Dropped: nothing sent']
      : [reply.did, s.sent && show.action].includes('message') ? [true, `Sent to ${name}`]
        : [reply.did, s.sent && show.action].includes('new_task') ? [true, `Filed ${name}`]
          : [reply.did, s.sent && show.action].includes('snooze') ? [true, `Snoozed ${name} on the Mac`]
            : reply.did === 'none' && !heldNow ? [false, `Nothing done${show.text ? `: ${show.text}` : ''}`] : null;
  // The seal plays once, as the outcome lands: a repaint in its first 600 ms plays it on, later ones draw it still.
  if (out?.[0]) s.sealed ??= Date.now();
  const seal = out?.[0] ? (Date.now() - s.sealed < 600 ? 'seal in' : 'seal') : 'seal no';
  if (out) body.push(h('h2', null, 'Outcome'), h('p', { class: 'out' }, h('span', { class: seal }, out[0] ? '\u2713' : '\u00d7'), out[1]));
  // Under the thumb: Send, then Edit and Drop; else Done (and the task it went to).
  // While Send's request is out, none of the three acts again (a repaint draws them anew).
  const foot = heldNow ? h('div', { class: 'thumb' },
    h('button', { class: 'pill', disabled: !!s.sending, onclick: async () => {
      if (s.sending) return;
      s.sending = true;
      paint();
      const made = await act(show.route, show.body);
      s.sending = false;
      if (made) { s.sent = true; s.made = made.task ?? null; refresh(['tasks']); }
      paint();
    } }, 'Send'),
    show.action === 'message' ? h('button', { class: 'pill ghost', disabled: !!s.sending, onclick: () => { if (!s.sending) { S.draft[show.task] = show.text; go(`#/t/${show.task}/chat`); } } }, 'Edit') : null,
    h('button', { class: 'pill ghost drop', disabled: !!s.sending, onclick: () => { if (!s.sending) { s.dropped = true; paint(); } } }, 'Drop'))
    : h('div', { class: 'thumb' }, target != null && S.grants.read && out?.[0] ? h('button', { class: 'pill ghost', onclick: () => go(`#/t/${target}/chat`) }, 'Open task') : null,
      h('button', { class: 'pill ghost', onclick: () => { sayReset(); go('#/'); } }, 'Done'));
  return { led: heldNow ? 'warn' : out?.[0] ? 'ok' : out ? 'err' : 'run', body, foot };
}

// The words' composer, built once per visit: a repaint keeps what is typed.
function sayForm() {
  const text = h('textarea', { rows: 3, placeholder: 'What should happen?', 'aria-label': 'Say' });
  text.value = S.say?.said || '';
  const sync = () => { button.disabled = S.say?.phase === 'routing' || !text.value.trim(); };
  const button = h('button', { class: 'round', 'aria-label': 'Send to the dispatcher', onclick: () => { if (text.value.trim()) say(text.value.trim()); } }, icon('up', 18));
  text.addEventListener('input', sync);
  text.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); button.click(); } });
  setTimeout(() => text.focus());
  return { text, sync, el: h('div', { class: 'compose' }, text, h('div', { class: 'foot' }, h('span'), button)) };
}

// Home's way in: tap for words, hold to talk where there is a microphone.
function sayDock() {
  if (!S.grants.answer && !S.grants.start) return null;
  const open = h('button', { class: 'ask', onclick: () => { sayReset(); go('#/say'); } }, icon('agent', 18), h('span', null, 'Tell the dispatcher'));
  const talk = MIC ? h('button', { class: 'round', 'aria-label': 'Hold to talk', onpointerdown: talkDown, oncontextmenu: (e) => e.preventDefault() }, icon('mic', 18)) : null;
  return { el: h('div', { class: 'dock' }, h('div', { class: 'field' }, open, talk)), sync: () => {} };
}

function snooze(id) {
  const close = () => sheet.remove();
  const pick = (minutes, label) => h('button', { onclick: async () => { close(); if (await act(`tasks/${id}/snooze`, { minutes }, `Snoozed for ${label}`)) go('#/'); } }, label);
  const sheet = h('div', { class: 'sheet', onclick: (e) => e.target === sheet && close() },
    h('div', null, h('div', { class: 'set' }, h('p', null, 'Snooze this task for'), pick(30, '30 minutes'), pick(120, '2 hours'), pick(480, '8 hours'), pick(1440, '1 day')),
      h('button', { class: 'cancel', onclick: close }, 'Cancel')));
  document.body.append(sheet);
}

// The page's frame, built once: the bar, the view, the composer, the drawer. A repaint fills
// the bar and the view; the composer and the new-task form are replaced only with their view.
let ui = null;
function frame() {
  ui = { head: h('header'), main: h('main'), dock: h('div'), nav: h('div', { class: 'nav' }), side: h('aside', { inert: true }), dockKey: null, docked: null, form: null };
  ui.nav.append(h('button', { class: 'scrim', 'aria-label': 'Close menu', tabindex: '-1', onclick: () => menu(false) }), ui.side);
  document.getElementById('app').replaceChildren(ui.head, ui.main, ui.dock, ui.nav);
}

function fill(el, kids) { el.replaceChildren(...[kids].flat(Infinity).filter((k) => k != null && k !== false)); }

function paint() {
  if (!ui) return;
  const nearBottom = window.innerHeight + window.scrollY >= document.body.scrollHeight - 80;
  const id = route.task;
  const key = ['chat', 'term'].includes(route.view) ? `${route.view}:${id}` : route.view === 'home' ? 'home' : route.view === 'say' ? 'say' : null;
  if (key !== ui.dockKey) {
    ui.dockKey = key;
    ui.docked = key === 'home' ? sayDock() : key === 'say' ? null : key ? dock(id) : null;
    fill(ui.dock, ui.docked?.el);
  }
  ui.docked?.sync();
  // Toasts sit over the composer when one shows (`--dock`), else at the bottom: never over the tabs.
  const docked = ui.dock.firstElementChild?.getBoundingClientRect().height;
  document.documentElement.style.setProperty('--dock', docked ? `${docked - 8}px` : '');
  if (route.view === 'new') {
    fill(ui.head, bar(backButton('#/'), 'New task'));
    if (!ui.form) {
      ui.form = newTask();
      ui.main.className = 'new';
      fill(ui.main, ui.form.body);
    }
    return ui.form.fill();
  }
  ui.form = null;
  if (route.view === 'say') return paintSay();
  ui.sayKey = null;
  const section = { home, repos, agents, routines }[route.view];
  if (section) {
    const view = section();
    fill(ui.head, view.head);
    ui.main.className = ui.docked ? 'docked' : '';
    fill(ui.main, view.body);
    return fill(ui.side, side());
  }
  const t = task(id);
  const diff = route.view === 'diff';
  const more = S.grants.answer && !diff ? h('button', { class: 'icon', onclick: () => snooze(id), 'aria-label': 'Snooze' }, icon('more')) : null;
  fill(ui.head, bar(backButton(diff ? `#/t/${id}/changes` : '#/'), diff ? route.path.split('/').pop() : t ? t.title : `Task ${id}`, more, diff ? null : tabs(id)));
  ui.main.className = [ui.docked && 'docked', route.view === 'term' && 'screen'].filter(Boolean).join(' ');
  fill(ui.main, { chat, changes: changesView, diff: diffView, term: termView }[route.view](id));
  if (route.view === 'chat' && nearBottom) window.scrollTo(0, document.body.scrollHeight);
}

// The slip is the screen: its bar, its lines, its foot under the thumb. The composer is filled once
// per phase (a repaint never takes the keyboard away).
function paintSay() {
  const view = sayView();
  const close = h('button', { class: 'icon', 'aria-label': 'Close', onclick: () => { talkUp(false); sayReset(); go('#/'); } }, icon('close'));
  fill(ui.head, [h('div', { class: 'bar' }, close, h('h1', null, h('i', { class: `led ${view.led}` }), h('span', null, 'Dispatcher')), h('span'))]);
  const talk = MIC && ['typing', 'recording'].includes(S.say.phase)
    ? h('button', { class: 'talk', 'aria-label': 'Hold to talk', onpointerdown: talkDown, oncontextmenu: (e) => e.preventDefault() }, icon('mic', 30)) : null;
  const foot = [talk, view.foot].filter(Boolean);
  const key = `${S.say.phase}:${S.say.error || ''}`;
  // Typing: only the open tasks change under the composer.
  if (key === ui.sayKey && S.say.phase === 'recording') return;
  if (key === ui.sayKey && S.say.phase === 'typing') {
    const open = ui.main.querySelector('.say-open');
    return open && fill(open, openChips(null));
  }
  ui.sayKey = S.say.phase === 'done' ? null : key;
  fill(ui.dock, foot.length ? h('div', { class: 'dock' }, h('div', { class: 'slipfoot' }, foot)) : null);
  ui.main.className = foot.length ? 'slip docked' : 'slip';
  fill(ui.main, view.body);
}

function bottom() { if (route.view === 'chat') window.scrollTo(0, document.body.scrollHeight); }

// A device's read keeps the Mac reading the routines folder for ten minutes: read again before.
setInterval(() => { if (route.view === 'routines' && !document.hidden) load('routines').then(paint, () => {}); }, 5 * 60 * 1000);

window.addEventListener('hashchange', () => {
  route = parse();
  // Leaving the slip ends its session: a recording is dropped, a reply on its way finds none.
  if (route.view !== 'say' && S.say && S.say.phase !== 'typing') { if (held) talkUp(false); else sayReset(); }
  menu(false);
  window.scrollTo(0, 0);
  paint();
  refresh().then(bottom);
});

// The Mac's grants change without a restart: read again on hello, waking, a 403. A change
// builds the composer again.
async function grants() {
  let machine;
  try { machine = await api('machine'); } catch { return; }
  const was = JSON.stringify(S.grants);
  S.grants = machine.grants || {};
  if (JSON.stringify(S.grants) !== was && ui) { ui.dockKey = ui.sayKey = null; paint(); }
}

async function start() {
  try {
    const machine = await api('machine');
    S.grants = machine.grants || {};
    S.seq = machine.seq;
    S.epoch = machine.epoch;
  } catch (err) {
    document.getElementById('app').replaceChildren(h('main', null, h('p', { class: 'empty' }, `Cannot reach the Mac: ${err.message}`)));
    return;
  }
  frame();
  paint();
  await refresh();
  bottom();
  listen();
}

start();
