// The phone's page for the remote dev transport (docs/ai/remote-devices/plan.md, "The phone's page").
// Served at /v1/<token>/: every request is relative to it. Text from the Mac goes in by
// textContent only: an agent's words are data, never markup.
'use strict';

const S = {
  grants: {}, seq: 0, epoch: null, live: false,
  tasks: [], repos: [], cards: [], status: null,
  conv: {}, brief: {}, changes: {}, diff: {}, work: {}, screens: {},
  open: {}, calls: {}, picks: {}, pane: {},
};
let route = parse();
let socket = null;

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
  if (!res.ok) throw new Error((json && json.error) || `HTTP ${res.status}`);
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
    return null;
  }
}

function ago(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  return s < 60 ? 'now' : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`;
}

// A plain https link, opened with no Referer (the page's URL holds the token).
function link(url, label) {
  if (!/^https:\/\//.test(url || '')) return null;
  return h('a', { href: url, target: '_blank', rel: 'noreferrer noopener' }, label);
}

// ---- routes: #/  #/new  #/t/<id>/<chat|changes|term>  #/t/<id>/diff/<path>

function parse() {
  const parts = location.hash.replace(/^#\/?/, '').split('/');
  if (parts[0] === 'new') return { view: 'new' };
  if (parts[0] === 't' && /^\d+$/.test(parts[1] || '')) {
    const task = Number(parts[1]);
    if (parts[2] === 'diff') return { view: 'diff', task, path: decodeURIComponent(parts.slice(3).join('/')) };
    return { view: ['changes', 'term'].includes(parts[2]) ? parts[2] : 'chat', task };
  }
  return { view: 'home' };
}

function go(hash) { location.hash = hash; }

// The topics the view on show reads.
function topics() {
  const t = route.task;
  switch (route.view) {
    case 'home': return ['tasks', 'cards', 'status'];
    case 'new': return ['tasks'];
    case 'chat': return ['tasks', 'cards', `conversation/${t}`, `brief/${t}`];
    case 'changes': return ['tasks', `changes/${t}`];
    case 'diff': return ['tasks', `changes/${t}`];
    case 'term': return ['tasks', `workspace/${t}`];
  }
  return [];
}

async function load(topic) {
  const [kind, id] = topic.split('/');
  switch (kind) {
    case 'tasks': { const j = await api('tasks'); S.tasks = j.tasks; S.repos = j.repos || []; break; }
    case 'cards': S.cards = (await api('cards')).cards; break;
    case 'status': S.status = await api('status'); break;
    case 'conversation': S.conv[id] = await api(`tasks/${id}/conversation`); break;
    case 'brief': S.brief[id] = await api(`tasks/${id}/brief`); break;
    case 'changes':
      S.changes[id] = await api(`tasks/${id}/changes`);
      if (route.view === 'diff' && route.task == id) await loadDiff();
      break;
    case 'workspace': S.work[id] = await api(`tasks/${id}/workspace`); break;
  }
}

async function loadDiff() {
  const { task, path } = route;
  S.diff[task] = { path, ...(await api(`tasks/${task}/changes/file?path=${encodeURIComponent(path)}`)) };
}

// Reads `wanted` (the view's topics by default) and paints once.
async function refresh(wanted) {
  const mine = topics();
  const list = (wanted || mine).filter((t) => mine.includes(t));
  if (!list.length) return;
  try {
    await Promise.all(list.map(load));
  } catch (err) {
    toast(err.message, true);
  }
  paint();
}

// ---- live: the WebSocket, else long polls of `changes`

function changed(msg) {
  if (msg.resync || (S.epoch && msg.epoch !== S.epoch)) {
    S.epoch = msg.epoch;
    S.seq = msg.seq;
    return refresh();
  }
  S.seq = Math.max(S.seq, msg.seq);
  if (msg.changed?.length) refresh(msg.changed);
}

function connect() {
  if (socket) return;
  const url = new URL(`events?since=${S.seq}&epoch=${S.epoch || ''}`, location.href);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  let hello = false;
  try { socket = new WebSocket(url); } catch { socket = null; return poll(); }
  // No hello in 5 s (a proxy holding the upgrade): give up on it, and poll.
  const ws = socket;
  setTimeout(() => { if (!hello) ws.close(); }, 5000);
  socket.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.type === 'hello') { hello = true; setLive(true); }
    else if (msg.type === 'changes') changed(msg);
    else if (msg.type === 'terminal') { S.screens[msg.pane] = msg.screen; if (route.view === 'term') paint(); }
  };
  socket.onclose = () => {
    socket = null;
    setLive(false);
    // Never upgraded (a CSP or proxy refusing ws:): poll instead. Else try again soon.
    if (!hello) poll();
    else if (!document.hidden) setTimeout(connect, 2000);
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
  document.getElementById('app').replaceChildren(h('main', null, h('p', { class: 'empty' }, 'This link no longer works: run `ottospace remote` on the Mac for the new one.')));
}

function setLive(on) {
  S.live = on;
  document.querySelector('.live')?.classList.toggle('on', on);
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden) return;
  // Back from sleep: what changed meanwhile, then live again.
  refresh();
  if (!socket && !polling) connect();
});

// ---- painting

function task(id) { return S.tasks.find((t) => t.id === id); }

function header(title, back) {
  const st = S.status;
  return h('header', null,
    back ? h('button', { class: 'quiet back', onclick: () => go(back), 'aria-label': 'Back' }, '‹') : null,
    h('h1', null, title),
    st && route.view === 'home' ? h('div', { class: 'counts' },
      h('span', null, h('b', { class: st.needs_you ? 'n' : '' }, st.needs_you), ' needs you'),
      h('span', null, h('b', null, st.working), ' working')) : null,
    h('span', { class: S.live ? 'live on' : 'live', title: 'live' }));
}

function cardView(card, inTask) {
  const key = `${card.task}:${card.run}:${card.ticket}`;
  const picks = (S.picks[key] ||= card.questions.map(() => []));
  const ready = picks.every((p) => p.length);
  return h('div', { class: 'card' },
    inTask ? null : h('div', { class: 'task', onclick: () => go(`#/t/${card.task}/chat`) }, `${card.title} · ${ago(card.since)} ›`),
    card.questions.map((q, qi) => [
      h('div', { class: 'q' }, q.question || q.header),
      h('div', { class: 'opts' }, q.options.map((o, oi) => h('button', {
        class: 'opt', 'aria-pressed': String(picks[qi].includes(oi)), disabled: !S.grants.answer,
        onclick: () => {
          picks[qi] = q.multi ? (picks[qi].includes(oi) ? picks[qi].filter((x) => x !== oi) : [...picks[qi], oi]) : [oi];
          paint();
        },
      }, o.label, o.description ? h('small', null, o.description) : null))),
    ]),
    S.grants.answer ? h('button', {
      class: 'primary send', disabled: !ready,
      onclick: async () => {
        const ok = await act(`cards/${card.task}/answer`, { ticket: card.ticket, run: card.run, answers: picks }, 'Answered');
        if (ok) { delete S.picks[key]; refresh(['cards', 'tasks', `conversation/${card.task}`]); }
      },
    }, 'Answer') : null);
}

const GROUPS = [['needs_you', 'Needs you'], ['running', 'Running'], ['captured', 'Captured'], ['on_hold', 'On hold'], ['done', 'Done']];

function home() {
  const carded = new Set(S.cards.map((c) => c.task));
  const main = h('main', null,
    S.cards.length ? [h('h2', null, 'Decisions'), S.cards.map((c) => cardView(c))] : null,
    GROUPS.map(([g, title]) => {
      const rows = S.tasks.filter((t) => t.group === g && !(g === 'needs_you' && carded.has(t.id)));
      if (!rows.length) return null;
      return [h('h2', null, title), rows.map((t) => h('div', { class: `row ${t.group}`, onclick: () => go(`#/t/${t.id}/chat`) },
        h('span', { class: 'dot' }),
        h('div', { class: 'body' },
          h('div', { class: 'title' }, t.title),
          h('div', { class: 'sub' }, [t.doing, t.repo?.split('/').pop(), t.agent && `@${t.agent}`, t.needs && 'needs a reply'].filter(Boolean).join(' · ') || t.state.replace('_', ' '))),
        t.priority ? h('span', { class: 'tag' }, `P${t.priority}`) : null,
        h('span', { class: 'chev' }, '›')))];
    }),
    !S.cards.length && !S.tasks.length ? h('p', { class: 'empty' }, 'No tasks.') : null);
  return [header('ottospace'), main,
    S.grants.start ? h('button', { class: 'primary fab', onclick: () => go('#/new'), 'aria-label': 'New task' }, '+') : null];
}

function tabs(id) {
  const tab = (view, label) => h('button', { 'aria-selected': String(route.view === view || (view === 'changes' && route.view === 'diff')), onclick: () => go(`#/t/${id}/${view}`) }, label);
  return h('div', { class: 'tabs', role: 'tablist' }, tab('chat', 'Chat'), tab('changes', 'Changes'), tab('term', 'Terminal'));
}

function briefView(id) {
  const b = S.brief[id];
  if (!b) return null;
  const brief = b.summary?.brief;
  const needs = b.needs || brief?.needs_you;
  const lines = [needs && h('div', { class: 'needs' }, needs), brief?.status && h('div', null, brief.status), brief?.next && h('div', { class: 'sub' }, `Next: ${brief.next}`)].filter(Boolean);
  const links = (brief?.artifacts || []).map((a) => link(a.url, a.label)).filter(Boolean);
  if (!lines.length && !links.length) return null;
  return h('div', { class: 'brief' }, lines, links.length ? h('div', { class: 'links' }, links) : null);
}

// An assistant's text: fenced blocks as code, `code` and **bold** inline, the rest as written.
function prose(text) {
  return text.split(/```[^\n]*\n?/).map((part, i) => (i % 2 ? h('pre', null, part.replace(/\n$/, '')) : inline(part.replace(/^\n+|\n+$/g, ''))));
}

function inline(text) {
  return text.split(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/).map((bit) =>
    bit.startsWith('`') && bit.length > 2 ? h('code', null, bit.slice(1, -1))
      : bit.startsWith('**') && bit.length > 4 ? h('b', null, bit.slice(2, -2)) : bit);
}

function notice(n) {
  const what = { interrupted: 'Interrupted', compacted: 'Context compacted', failed: `Failed: ${n.kind}`, error: `Error: ${n.kind}${n.retrying ? ' (retrying)' : ''}`, allowed: `Allowed ${n.tool} ${n.label || ''}`, denied: `Denied ${n.tool} ${n.label || ''}` }[n.notice];
  return h('div', { class: `msg notice ${['failed', 'error', 'denied'].includes(n.notice) ? 'bad' : ''}` }, what || n.notice.replace('_', ' '));
}

function callsView(id, group) {
  const calls = S.calls[`${id}:${group}`];
  if (!calls) return h('div', { class: 'calls' }, h('div', { class: 'call' }, '…'));
  return h('div', { class: 'calls' }, calls.calls.map((c) => h('div', { class: c.sub ? 'call sub' : 'call' },
    h('span', { class: 'name' }, c.tool), ' ', c.label, c.state === 'failed' ? h('span', { class: 'rem' }, ' ✕') : null,
    c.output ? h('pre', null, c.output + (c.output_cut ? '\n…' : '')) : null)));
}

function chat(id) {
  const c = S.conv[id];
  const card = S.cards.find((k) => k.task === id);
  const body = [briefView(id), tabs(id)];
  if (!c) return body.concat(h('p', { class: 'empty' }, '…'));
  if (!c.native) return body.concat(h('p', { class: 'empty' }, 'This task runs in a terminal: see Terminal.'));
  for (const e of c.entries) {
    if (e.kind === 'user') body.push(h('div', { class: 'msg user' }, e.text));
    else if (e.kind === 'assistant') body.push(h('div', { class: 'msg assistant' }, prose(e.text)));
    else if (e.kind === 'note') body.push(h('div', { class: 'msg note' }, e.text));
    else if (e.kind === 'notice') body.push(notice(e.notice));
    else if (e.kind === 'tool') body.push(h('div', { class: 'tool' }, h('span', null, e.tool), h('span', { class: 'label' }, e.label === e.tool ? '' : e.label), h('span', { class: `st ${e.state}` }, e.state === 'running' ? '●' : e.state === 'failed' ? '✕' : '')));
    else if (e.kind === 'tools') {
      const key = `${id}:${e.group}`;
      body.push(h('button', {
        class: 'tool', onclick: async () => {
          S.open[key] = !S.open[key];
          paint();
          if (S.open[key]) {
            try { S.calls[key] = await api(`tasks/${id}/conversation/tools/${e.group}`); } catch (err) { toast(err.message, true); }
            paint();
          }
        },
      }, h('span', null, S.open[key] ? '▾' : '▸'), h('span', { class: 'label' }, e.title || `${e.calls} calls`),
      h('span', { class: `st ${e.running ? 'running' : e.failed ? 'failed' : ''}` }, e.running ? '●' : e.failed ? `${e.failed} ✕` : e.calls)));
      if (S.open[key]) body.push(callsView(id, e.group));
    }
  }
  // The card it waits on, where it was asked; else what it does now.
  if (card) body.push(cardView(card, true));
  else if (c.doing) body.push(h('div', { class: 'working' }, `● ${c.doing}`));
  if (c.queued.length) {
    body.push(h('div', { class: 'queued' }, c.held ? 'Queued, waiting for you:' : 'Queued:',
      c.queued.map((q) => h('div', { class: 'item' }, q.text)),
      S.grants.answer ? h('button', { onclick: () => act(`tasks/${id}/queue/send`, {}, 'Sent') }, 'Send now') : null));
  }
  return body;
}

function changesView(id) {
  const c = S.changes[id];
  const body = [tabs(id)];
  if (!c) return body.concat(h('p', { class: 'empty' }, '…'));
  if (!c.files.length) return body.concat(h('p', { class: 'empty' }, `No changes from ${c.base || 'its base'}.`));
  body.push(h('h2', null, `${c.totals.files} files `, h('span', { class: 'add' }, `+${c.totals.added}`), ' ', h('span', { class: 'rem' }, `−${c.totals.removed}`), ` from ${c.base}`));
  body.push(c.files.map((f) => h('div', { class: 'row file', onclick: () => go(`#/t/${id}/diff/${encodeURIComponent(f.path)}`) },
    h('span', { class: 'path', title: f.path }, `\u200e${f.path}`),
    f.binary ? h('span', { class: 'tag' }, 'binary') : [h('span', { class: 'add' }, `+${f.added}`), h('span', { class: 'rem' }, `−${f.removed}`)])));
  if (c.truncated) body.push(h('p', { class: 'empty' }, 'More files than listed.'));
  return body;
}

function diffView(id) {
  const d = S.diff[id];
  const body = [tabs(id), h('h2', { class: 'path' }, route.path)];
  if (!d || d.path !== route.path) return body.concat(h('p', { class: 'empty' }, '…'));
  if (d.binary) return body.concat(h('p', { class: 'empty' }, 'A binary file.'));
  body.push(h('div', { class: 'diff' }, d.hunks.map((hk) => [
    h('div', { class: 'hunk' }, `@@ ${hk.old_start ?? ''} → ${hk.new_start ?? ''}${hk.skipped ? ` · ${hk.skipped} lines skipped` : ''}`),
    hk.lines.map((l) => h('div', { class: `ln ${l.kind}` }, `${l.kind === 'add' ? '+' : l.kind === 'remove' ? '−' : ' '} ${l.text}`)),
  ])));
  if (d.truncated) body.push(h('p', { class: 'empty' }, `Cut at ${d.max_lines} lines.`));
  return body;
}

function screen(s) {
  if (!s) return h('div', { class: 'term' }, '…');
  return h('div', { class: 'term' }, s.lines.map((row, i) => [
    row.map((run) => h('span', { class: [run.fg, run.bold && 'b', run.inverse && 'inv'].filter(Boolean).join(' ') || null }, run.text)),
    i < s.lines.length - 1 ? '\n' : null,
  ]));
}

function termView(id) {
  const w = S.work[id];
  const body = [tabs(id)];
  if (!w) return body.concat(h('p', { class: 'empty' }, '…'));
  const terms = w.panes.flatMap((p) => p.tabs).filter((t) => t.kind === 'terminal');
  if (!terms.length) return body.concat(h('p', { class: 'empty' }, 'No terminal in this task.'));
  const pane = terms.some((t) => t.id === S.pane[id]) ? S.pane[id] : terms[0].id;
  if (terms.length > 1) {
    body.push(h('div', { class: 'tabs' }, terms.map((t) => h('button', { 'aria-selected': String(t.id === pane), onclick: () => { S.pane[id] = t.id; paint(); } }, t.title))));
  }
  const tab = terms.find((t) => t.id === pane);
  body.push(screen(S.screens[pane] || tab.screen));
  return body;
}

function newTask() {
  const text = h('textarea', { rows: 5, placeholder: 'What should the agent do?', 'aria-label': 'Task' });
  const repo = h('select', { 'aria-label': 'Repository' }, h('option', { value: '' }, 'No repository'), S.repos.map((r) => h('option', { value: r }, r)));
  const start = h('button', {
    class: 'primary', onclick: async () => {
      if (!text.value.trim()) return;
      start.disabled = true;
      const made = await act('tasks', { text: text.value, ...(repo.value ? { repo: repo.value } : {}) }, 'Task started');
      start.disabled = false;
      if (made) go(`#/t/${made.task}/chat`);
    },
  }, 'Start task');
  setTimeout(() => text.focus());
  return [header('New task', '#/'), h('main', null, h('div', { class: 'form' }, text, h('label', null, 'Repository'), repo, start))];
}

// The composer under a task: to its agent, or typed into its terminal.
function dock(id) {
  if (route.view === 'term') {
    if (!S.grants.control) return null;
    const input = h('textarea', { rows: 1, placeholder: 'Type into the terminal', 'aria-label': 'Terminal input', autocapitalize: 'off', autocorrect: 'off', spellcheck: 'false' });
    const send = async () => {
      const w = S.work[id];
      const pane = S.pane[id] ?? w?.panes.flatMap((p) => p.tabs).find((t) => t.kind === 'terminal')?.id;
      if (pane == null) return;
      if (await act(`terminals/${pane}/input`, { text: `${input.value}\r` })) input.value = '';
    };
    return h('div', { class: 'dock' }, input, h('button', { class: 'primary', onclick: send }, '⏎'));
  }
  if (route.view !== 'chat' || !S.grants.answer) return null;
  const input = h('textarea', { rows: 1, placeholder: 'Message the agent', 'aria-label': 'Message' });
  input.addEventListener('input', () => { input.style.height = 'auto'; input.style.height = `${input.scrollHeight}px`; });
  const send = h('button', {
    class: 'primary', onclick: async () => {
      if (!input.value.trim()) return;
      send.disabled = true;
      if (await act(`tasks/${id}/message`, { text: input.value })) { input.value = ''; input.style.height = ''; }
      send.disabled = false;
    },
  }, 'Send');
  const stop = h('button', { class: 'stop', onclick: () => act(`tasks/${id}/stop`, {}, 'Stopped') }, 'Stop');
  const more = h('button', { class: 'quiet', onclick: () => snooze(id), 'aria-label': 'Snooze' }, '⋯');
  return h('div', { class: 'dock' }, more, input, stop, send);
}

function snooze(id) {
  const close = () => sheet.remove();
  const pick = (minutes, label) => h('button', { onclick: async () => { close(); if (await act(`tasks/${id}/snooze`, { minutes }, `Snoozed ${label}`)) go('#/'); } }, `Snooze ${label}`);
  const sheet = h('div', { class: 'sheet', onclick: (e) => e.target === sheet && close() },
    h('div', null, pick(30, '30 min'), pick(120, '2 hours'), pick(480, '8 hours'), pick(1440, '1 day'), h('button', { class: 'quiet', onclick: close }, 'Cancel')));
  document.body.append(sheet);
}

// The view on show, its dock kept while the route stays (what's typed survives a repaint).
let shownDock = { key: null, el: null };
function paint() {
  const app = document.getElementById('app');
  const nearBottom = window.innerHeight + window.scrollY >= document.body.scrollHeight - 80;
  const id = route.task;
  let parts;
  if (route.view === 'home') parts = home();
  else if (route.view === 'new') parts = newTask();
  else {
    const t = task(id);
    const content = { chat, changes: changesView, diff: diffView, term: termView }[route.view](id);
    const key = `${route.view}:${id}`;
    if (shownDock.key !== key) shownDock = { key, el: dock(id) };
    const stop = shownDock.el?.querySelector('.stop');
    if (stop) stop.hidden = !S.conv[id]?.doing;
    parts = [header(t ? t.title : `Task ${id}`, route.view === 'diff' ? `#/t/${id}/changes` : '#/'), h('main', null, content), shownDock.el];
  }
  if (route.view === 'new' && app.dataset.view === 'new') return;
  app.dataset.view = route.view;
  app.replaceChildren(...parts.flat(Infinity).filter(Boolean));
  if (route.view === 'chat' && nearBottom) window.scrollTo(0, document.body.scrollHeight);
}

window.addEventListener('hashchange', () => {
  route = parse();
  shownDock = { key: null, el: null };
  window.scrollTo(0, 0);
  paint();
  if (route.view === 'diff') loadDiff().then(paint, (err) => toast(err.message, true));
  refresh().then(() => { if (route.view === 'chat') window.scrollTo(0, document.body.scrollHeight); });
});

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
  paint();
  if (route.view === 'diff') await loadDiff().catch(() => {});
  await refresh();
  if (route.view === 'chat') window.scrollTo(0, document.body.scrollHeight);
  connect();
}

start();
