// ---- The conversation, on the app's own page (`window.chat`), with made-up rows ----
const spans = a => a.map(x => typeof x === 'string' ? { t: x } : x);
const P = (...a) => ({ k: 'p', s: spans(a) });
const C = t => ({ t, c: true }), B = t => ({ t, b: true });
const UL = (...items) => ({ k: 'list', start: null, items: items.map(i => ({ b: [P(...[].concat(i))], task: null })) });
let ids = 1;
const you = text => ({ kind: 'you', id: ids++, text });
const say = (...blocks) => ({ kind: 'say', id: ids++, blocks: blocks.map(b => typeof b === 'string' ? P(b) : b) });
const call = (icon, tool, words, o = {}) => ({ kind: 'call', id: ids++, icon, tool, words, time: '1s', state: 'done', added: 0, removed: 0, ...o });
const group = (title, calls, o = {}) => ({ kind: 'group', id: ids++, title, count: calls.length, time: '4s', done: calls.length, failed: 0, running: 0, open: false, calls, ...o });
const uses = (app, pane, ...steps) => ({ kind: 'uses', id: ids++, app, steps, pane, refused: null, looks: [] });
const permit = (what, command, claim, why) => ({ ticket: ids++, icon: 'shell', what, tool: 'Bash', more: 0, lines: [['command', command]], diff: null, cut: null, expanded: false, claim, why, allowable: true, can_note: true, note: null });
const question = (title, rows, context = []) => ({ ticket: ids++, tab: 0, tabs: [], review: false, context, asked: [P(title)], title, of: 'Question 1 of 1', more: 0, multi: false, proof: null, cursor: 0, hint: '1–9 pick · ↵ send · esc decline', decline: 'Decline', submit: 'Submit',
  rows: rows.map(([label, description, rec]) => ({ label, description, rec: !!rec, picked: false, other: null, missing: false })) });
// A command as the header says it: `git push`.
const short = cmd => cmd.split(' ').slice(0, 2).filter(w => !w.startsWith('-')).join(' ');
const STATIONS = ['you', 'model', 'memory', 'files', 'shell', 'network', 'mcp', 'agents', 'skills'];

class Chat {
  constructor(frame, o) {
    Object.assign(this, { frame, rows: [], sent: new Map(), used: ['you', 'model', 'files'], working: null, card: null, ask: null, queue: [], draft: null, model: 'worker · opus-5.5', serial: 0, clicks: 0, placeholder: 'Write the next message', context: .22, ...o });
    this.line ??= { icon: 'model', text: 'Model', time: '0:12' };
    frame.srcdoc = CHAT_PAGE; frame.title = 'Conversation: ' + this.title;
    this.ready = new Promise(ok => frame.addEventListener('load', () => {
      const w = this.w = frame.contentWindow;
      w.__post = m => this.heard(m);
      w.document.body.tabIndex = -1; w.document.documentElement.classList.toggle('phone', phone.matches);
      w.addEventListener('keydown', e => this.key(e));
      // A question hides the field: a redraw would only take the focus from its answers.
      const field = () => { if (!this.card && !this.ask) this.push(); };
      w.addEventListener('focus', () => { this.focused = true; this.draft ??= { text: '', caret: 0 }; this.onfocus?.(); field(); });
      w.addEventListener('blur', () => { this.focused = false; if (!this.draft?.text) this.draft = null; field(); });
      this.up = true; this.push(); ok();
    }, { once: true }));
  }
  state() { return this.card || this.ask ? 'need' : this.working || this.busy ? 'run' : this.over ? 'done' : 'idle'; }
  head() {
    const st = this.state(), need = st === 'need', done = st === 'done', rest = need || st === 'run' ? null : this.last(), on = rest?.icon ?? this.line.icon;
    return { badge: this.badge, number: this.number ?? null, state: st, title: this.title, prompt: null, tip: this.title, place: { repo: this.repo, path: null, pr: this.pr ?? null, pr_merged: false, branch: this.branch ?? null, full: '~/code/' + this.repo }, drawer: false, pulled: false, view: !this.working, strip: true, collapsed: !!this.lanes, faces: this.faces ?? null, lanes: this.lanes ?? [], spent: null,
      controls: [...(need || done || this.parked ? [] : [{ id: 'talk-snooze', label: 'Snooze ▾', kbd: null, tip: 'Snooze', look: 'plain' }]), ...(need || st === 'run' ? [{ id: 'chat-stop', label: 'Stop', kbd: 'esc', tip: 'Stop', look: 'stop' }] : []), ...(done ? [] : [{ id: 'talk-done', label: '✓ Done', kbd: '⌘↵', tip: 'Done', look: 'done' }]), { id: 'talk-more', label: '⋯', kbd: null, tip: 'More', look: 'plain' }],
      status: need ? { key: 'need', tone: 'wait', icon: 'you', act: null, text: 'Needs you · ' + (this.card ? short(this.card.lines[0][1]) : 'AskUserQuestion'), time: null } : { key: st + on + this.line.text, tone: st === 'run' ? 'run' : 'idle', icon: on, act: null, text: st === 'run' ? this.line.text : rest.text, time: st === 'run' ? this.line.time : null },
      dots: STATIONS.map(s => ({ station: s, tip: s, lit: need && s === 'you' ? 'wait' : st === 'run' && s === on ? 'on' : this.used.includes(s) ? 'used' : 'none' })),
      context: { used: this.context, level: 'calm', tip: 'Context' } };
  }
  // At rest the header says the last call or message, and when; over, how many calls it took.
  last() {
    const all = this.rows.flatMap(r => r.calls ?? [r]), c = all.findLast(r => ['call', 'answer', 'you'].includes(r.kind)), icon = { read: 'files', edit: 'files', search: 'files', shell: 'shell', web: 'network' }[c?.icon] ?? 'you';
    const n = all.filter(r => r.kind === 'call').length, what = c?.icon === 'ask' ? 'AskUserQuestion' : icon === 'shell' ? short(c.code ?? c.what ?? c.words) : c?.file ? c.words.split('/').slice(-2).join('/') : c?.words;
    return { icon, text: this.over ? `Done · ${n} call${n === 1 ? '' : 's'}` : [icon[0].toUpperCase() + icon.slice(1), what, 'just now'].filter(Boolean).join(' · ') };
  }
  foot() {
    const run = !!this.working;
    return { draft: this.focused && !this.card && !this.ask ? { text: this.draft?.text ?? '', caret: this.draft?.caret ?? 0, sel: [this.draft?.caret ?? 0, this.draft?.caret ?? 0], marked: null, keys: true } : null, placeholder: this.placeholder, ghost: false, editing: null, chips: [], images: [], comments: [], picks: [], start: null, offer: null, unread: null, unread_open: false, task: null, mention: null, brief: this.brief ?? null, handoff: null, to: this.to ?? null,
      queue: this.queue.length ? { when: null, now: 'Send now', rows: this.queue } : null, model: this.model, switch: true, effort: this.model && 'effort', mode: this.model?.includes('opus') ? 'manual' : null, mode_switch: true, bypass: false, mic: false, comment: true, hint: run ? '↵ queues · ⌘↵ sends now · esc stops' : '↵ sends' };
  }
  // Only what changed goes over, as the app does.
  push() {
    if (!this.up) return;
    const rows = {}, reset = !this.sent.size;
    for (const r of this.rows) { const j = JSON.stringify(r); if (this.sent.get(r.id) !== j) { rows[r.id] = r; this.sent.set(r.id, j); } }
    this.w.chat({ reset, key: this.badge, revision: ++this.serial, serial: this.serial, clicks: this.clicks, still: RM.matches || !!this.away || !!(this.card || this.ask), calm: false, quiet: false, clear: false, kept: true, rows, order: this.rows.map(r => r.id), dropped: 0, working: this.working, said: null, foot: this.foot(), card: this.card, ask: this.ask, menu: null, head: this.head() });
  }
  set(o) {
    Object.assign(this, o);
    if (o.working) this.began = performance.now() - o.working.elapsed_ms;
    else if (o.line && this.working) this.working = { label: 'Working · ' + o.line.text.toLowerCase(), elapsed_ms: performance.now() - this.began, tokens: '' };
    this.push(); return this;
  }
  add(...rows) { this.rows.push(...rows); this.push(); return rows[0]; }
  fresh(o) { this.sent.clear(); this.rows = []; this.card = this.ask = this.working = null; this.over = this.parked = false; this.queue = []; this.set(o); }
  answer(verdict, words, message) {
    const c = this.card ?? this.ask; if (!c) return;
    const icon = this.card ? 'shell' : 'ask', what = this.card ? c.lines[0][1] : c.title;
    this.card = this.ask = null;
    this.rows.push({ kind: 'answer', id: ids++, verdict, icon, tool: this.card ? 'Bash' : 'Question', words: words ?? what, what, message: message ?? null, after: '6s', win: { level: this.level ?? 1, fresh: true, count: this.count ?? null }, stale: false });
    this.push(); this.onanswer?.(verdict, words);
  }
  pick(n) { this.ask.rows.forEach((r, i) => { r.picked = i === n; }); this.ask.cursor = n; this.push(); }
  submit() { const r = this.ask.rows.find(r => r.picked) ?? this.ask.rows[this.ask.cursor]; r.picked = true; this.answer('answered', r.label); }
  heard(m) {
    if (m.t === 'group') { const g = this.rows.find(r => r.id === m.id); if (g) { g.open = !g.open; this.clicks = m.n; this.push(); } }
    else if (m.t === 'row') { for (const r of this.rows) for (const c of r.calls ?? [r]) if (c.id === m.id && c.kind === 'call' && (c.output || c.diff)) { c.open = !c.open; this.push(); } }
    else if (m.t === 'card' && this.card) { if (m.do === 'allow') this.answer('allowed'); else if (m.do === 'deny') this.answer('denied'); else if (m.do === 'note') { this.card.note = { text: '', caret: 0, keys: true }; this.push(); this.w.focus(); } else if (m.do === 'send') this.answer('denied', null, this.card.note?.text); }
    else if (m.t === 'ask' && this.ask) { if (m.do === 'row') this.pick(m.row); else if (m.do === 'submit') this.submit(); else if (m.do === 'decline') this.answer('declined'); }
    else if (m.t === 'head' && m.id.startsWith('lane:')) this.onlane?.(+m.id.slice(5));
    else if (m.t === 'keys' || m.t === 'press') { this.w.focus(); }
    else if (m.t === 'queue') { this.queue = this.queue.filter(q => q.id !== m.id); this.push(); }
  }
  key(e) {
    if (goNext(e)) return;
    // A step's own row, focused, keeps its keys.
    if (e.metaKey || e.ctrlKey || e.altKey || e.key === 'Tab' || (e.key === 'Enter' || e.key === ' ') && e.target.closest?.('summary')) return;
    const note = this.card?.note;
    if (this.card && !note) { const act = { a: 'allow', d: 'deny', m: 'note' }[e.key]; if (act) { e.preventDefault(); this.heard({ t: 'card', do: act }); } return; }
    if (this.ask) {
      const a = this.ask, n = +e.key;
      if (n >= 1 && n <= a.rows.length) this.pick(n - 1);
      else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { a.cursor = (a.cursor + (e.key === 'ArrowDown' ? 1 : a.rows.length - 1)) % a.rows.length; this.push(); }
      else if (e.key === 'Enter') this.submit(); else if (e.key === 'Escape') this.answer('declined'); else return;
      e.preventDefault(); return;
    }
    const d = note ?? (this.draft ??= { text: '', caret: 0 });
    if (e.key.length === 1) { d.text = d.text.slice(0, d.caret) + e.key + d.text.slice(d.caret); d.caret++; }
    else if (e.key === 'Backspace' && d.caret) { d.text = d.text.slice(0, d.caret - 1) + d.text.slice(d.caret); d.caret--; }
    else if (e.key === 'ArrowLeft') d.caret = Math.max(0, d.caret - 1); else if (e.key === 'ArrowRight') d.caret = Math.min(d.text.length, d.caret + 1);
    else if (e.key === 'Escape') { if (note) this.card.note = null; else return; }
    else if (e.key === 'Enter') { if (note) return this.answer('denied', null, note.text || null); if (!d.text.trim()) return; this.send(d.text.trim()); this.draft = { text: '', caret: 0 }; }
    else return;
    e.preventDefault(); this.push();
  }
  send(text) {
    if (this.working) this.queue.push({ id: ids++, text, edit: true });
    else this.rows.push(you(text), { kind: 'notice', id: ids++, text: 'A demo: no agent reads this.', divider: true });
    this.push();
  }
}

// ---- The window's chrome ----
const ic = (n, cls = '') => `<svg class="ic ${cls}" aria-hidden="true"><use href="#ic-${n}"/></svg>`;
const ID = Object.fromEntries(['Red','Indigo','Orange','Pink','Lime','Purple','Tan','Teal'].map(n => [n.toLowerCase(), `var(--t-Identity${n})`]));
const DOT = { need: 'var(--warn)', run: 'var(--run)', done: 'var(--ok)', later: 'var(--t-ScrollThumbHeld)' };
const badge = (colour, state, icon = 'folder') => `<span class="tb" style="color:${ID[colour] ?? colour}">${ic(icon)}${state ? `<i style="background:${DOT[state]}"></i>` : ''}</span>`;
const RAIL = ['repos', 'projects', 'tasks', 'agents', 'routines'], LOW = ['marks', 'changes'];
// The shown conversation's usage limits: how much is used, a tick at the time gone.
const LIMITS = [['5h', 38, 75], ['wk', 22, 40]].map(([n, used, gone]) => `<span class="lim">${n}<i style="--u:${used}%;--g:${gone}%"></i>${used}%</span>`).join('');
const pane = (id, title, body, o = {}) => `<section class="pane ${o.cls ?? ''}" data-pane="${id}" data-tab="${esc(o.tab ?? title)}" aria-label="${esc(o.tab ?? title)}">${o.head ?? `<header class="ph"><b>${title}</b>${o.right ?? ''}<span class="x">×</span></header>`}<div class="pb">${body}</div></section>`;
const frame = `<iframe class="chat" loading="eager"></iframe>`;

function windowOf(el, o) {
  el.innerHTML = `<div class="app">
    <header class="tbar"><span class="lights"><i></i><i></i><i></i></span><span class="nav">${ic('go-back')}${ic('go-forward', 'dim')}</span>${o.space ? `<b class="space">${o.space}</b>` : ''}<span class="where"></span><span class="tools">${['comment', 'split-right', 'split-down', 'fill-expand'].map(n => ic(n)).join('')}</span></header>
    <div class="tabs" role="tablist"></div>
    <div class="body"><nav class="rail" aria-hidden="true">${RAIL.map(n => `<span class="${n === o.section ? 'on' : ''}" data-r="${n}">${ic(n)}</span>`).join('')}<hr>${LOW.map(n => `<span data-r="${n}">${ic(n)}</span>`).join('')}</nav>
    <div class="panes ${o.cls}">${o.panes}</div></div>
    <footer class="sbar"><span class="mode">NORMAL</span><span class="path">${o.path ? ic('folder') + '~/code/' + o.path : ''}</span>${o.branch ? `<span class="path">${ic('repos')}${o.branch}</span>` : ''}${o.limits === false ? '' : LIMITS}<span class="say"></span><span class="counts" aria-live="polite"></span>${ic('bell')}${ic('coffee', 'hot')}${ic('robot')}</footer></div>`;
  const app = $('.app', el), tabs = $('.tabs', app);
  const win = {
    app, picked: false,
    where(b, title) { $('.where', app).innerHTML = b + `<span>${esc(title)}</span>`; },
    counts({ run = 0, need = 0, clear }) {
      $('.counts', app).innerHTML = clear ? '<span class="clear">✓ all clear</span>' : [run && `<span class="run"><i></i>${run} working</span>`, need && `<span class="need"><i></i>${need} needs you</span>`].filter(Boolean).join('<em>·</em>') || 'No agents';
      $('[data-r=tasks]', app).classList.toggle('ping', need > 0);
      if (clear && !RM.matches) { app.classList.remove('sweep'); void app.offsetWidth; app.classList.add('sweep'); }
    },
    say(t) { $('.say', app).textContent = t; },
    // On a phone one pane shows at a time: this one, unless the visitor chose.
    show(id, by) { if (by) win.picked = true; else if (win.picked) return; $$('.pane', app).forEach(p => p.classList.toggle('on', p.dataset.pane === id)); $$('button', tabs).forEach(b => b.setAttribute('aria-selected', b.dataset.to === id)); },
    focus(id) { $$('.pane', app).forEach(p => p.classList.toggle('focus', p.dataset.pane === id)); },
  };
  tabs.innerHTML = $$('.pane', app).map(p => `<button role="tab" data-to="${p.dataset.pane}">${p.dataset.tab}</button>`).join('');
  tabs.addEventListener('click', e => { const b = e.target.closest('button'); if (b) win.show(b.dataset.to, true); });
  app.addEventListener('pointerdown', e => { const p = e.target.closest('.pane'); if (p) win.focus(p.dataset.pane); });
  win.show(o.first ?? $('.pane', app).dataset.pane);
  win.focus(o.first ?? $('.pane', app).dataset.pane);
  return win;
}

// A run of steps that a new run, or Replay, cuts short. With reduced motion every wait is nothing.
class Run {
  constructor() { this.n = 0; }
  start(f) { const me = ++this.n; const wait = ms => new Promise((ok, no) => setTimeout(() => me === this.n ? ok() : no('cut'), RM.matches ? 0 : ms)); f(wait).catch(e => { if (e !== 'cut') throw e; }); }
}

// Rust, Markdown and TypeScript, coloured as the app's viewer does.
const KW = /^(pub|fn|let|mut|self|if|else|for|in|match|return|use|const|struct|impl|async|await|export|function|import|from|new)$/;
const code = s => esc(s).replace(/(\/\/.*$)|(&quot;.*?&quot;|'[^']*')|\b(\d+)\b|\b([A-Za-z_]\w*)\b(\()?/gm, (all, com, str, num, word, open) => com ? `<i class="co">${com}</i>` : str ? `<i class="st">${str}</i>` : num ? `<i class="nu">${num}</i>` : KW.test(word) ? `<i class="kw">${word}</i>${open ?? ''}` : open ? `<i class="fn">${word}</i>(` : /^[A-Z]/.test(word) ? `<i class="ty">${word}</i>` : word);

const DEMOS = {};

// ---- 1. A bug, together ----
DEMOS.bug = el => {
  const web = `<div class="web"><div class="echo"><div class="etop"><strong>echo</strong><span>Loops</span><span>Library</span><em>All changes saved here, on this Mac</em></div>
    <h4>Night bus</h4><svg class="wave" viewBox="0 0 480 90" preserveAspectRatio="none" aria-hidden="true">${Array.from({ length: 96 }, (_, i) => { const h = 6 + Math.abs(Math.sin(i * .37) * 30 + Math.sin(i * 1.7) * 14) * (0.55 + 0.45 * Math.sin(i * .065 + .4)); return `<rect x="${i * 5}" y="${45 - h}" width="3" height="${h * 2}" rx="1.5"/>`; }).join('')}<path d="M0 0V90"/></svg>
    <div class="erow"><label>Tempo <span class="tempo"><button aria-label="Slower">−</button><output>96</output><button aria-label="Faster">+</button></span> bpm</label><label>Bars <b>4</b></label><button class="save">Save loop</button></div>
    <p class="said" role="status">Not saved yet</p>
    <ul><li><b>Kitchen drums</b><span>112 bpm</span></li><li><b>Rain, slower</b><span>74 bpm</span></li><li><b>Two chords</b><span>88 bpm</span></li></ul></div>
    <div class="ghost"><p>${ic('runner-claude')}<b>T7</b> Saving a loop<small></small></p><svg viewBox="0 0 17 17" width="17" height="17"><path d="M1.5 1.5 15 6 6 15z" stroke-width="3" stroke-linejoin="round"/></svg></div></div>`;
  const win = windowOf(el, { cls: 'two', space: 'echo', path: 'echo', branch: 'fix/save-tempo', first: 'chat',
    panes: pane('chat', 'Saving resets the tempo', frame, { tab: 'Conversation' }) + pane('web', '', web, { cls: 'webpane', tab: 'Web page', head: `<header class="ph wh"><span>‹</span><span>›</span><span>↻</span><b class="prof">default</b><b>localhost:5173/loops</b><span class="act">↗</span><span class="acts">${ic('robot')}Act ▾</span><span class="dim">⋯</span><span class="x">×</span></header>` }) + pane('term', 'npm test · echo', '<pre class="term"></pre>', { tab: 'Terminal' }) });
  win.where(badge('red', null), 'Saving resets the tempo');
  const chat = new Chat($('iframe', win.app), { badge: 'SR', number: 'T7', title: 'Saving resets the tempo', repo: 'echo', branch: 'fix/save-tempo', onfocus: () => win.focus('chat') });
  const term = $('.term', win.app), out = $('output', win.app), said = $('.said', win.app), ghost = $('.ghost', win.app), webEl = $('.web', win.app), run = new Run();
  let tempo = 96, fixed = false;
  const g = t => `<i class="g">${t}</i>`, r = t => `<i class="r">${t}</i>`, d = t => `<i class="d">${t}</i>`;
  const prompt = cmd => `${`<i class="c">~/code/echo</i> ${d('fix/save-tempo')} $`} ${cmd}\n`;
  const print = (t, clear) => { term.innerHTML = (clear ? '' : term.innerHTML.replace(/<u><\/u>$/, '')) + t + '<u></u>'; term.scrollTop = 1e5; };
  const tell = () => { out.textContent = tempo; };
  const save = () => {
    const was = tempo; if (!fixed) tempo = 120; tell();
    said.className = 'said ' + (tempo === was ? 'good' : 'bad');
    said.textContent = tempo === was ? `Saved at ${tempo} bpm` : `Saved at ${tempo} bpm. You set ${was}.`;
    out.classList.remove('jump'); void out.offsetWidth; out.classList.add('jump');
  };
  $$('.tempo button', win.app).forEach((b, i) => b.addEventListener('click', () => { tempo = Math.min(200, Math.max(40, tempo + (i ? 1 : -1) * 4)); tell(); said.className = 'said'; said.textContent = 'Not saved yet'; }));
  $('.save', win.app).addEventListener('click', save);
  const aim = q => { const t = $(q, webEl).getBoundingClientRect(), w = webEl.getBoundingClientRect(); const x = t.left - w.left + t.width * .55, tag = $('p', ghost), wide = tag.offsetWidth; ghost.style.transform = `translate(${x}px,${t.top - w.top + t.height * .5}px)`; tag.style.left = Math.max(4, Math.min(x + 7.5 - wide / 2, w.width - 4 - wide)) - x + 'px'; };
  const mark = (q, did) => { const t = $(q, webEl); $('small', ghost).textContent = did; t.classList.add('held'); setTimeout(() => t.classList.remove('held'), RM.matches ? 0 : 900); };
  const start = () => {
    fixed = false; tempo = 96; tell(); said.className = 'said'; said.textContent = 'Not saved yet'; win.picked = false; win.show('chat'); win.focus('chat');
    print(prompt('npm run dev') + `\n  ${g('➜')}  Local:   <i class="c">http://localhost:5173/</i>\n\n${d('12:04:18')} [vite] page reload src/loops.ts\n`, true);
    chat.fresh({ line: { icon: 'network', text: 'Web page', time: '0:03' }, used: ['you', 'model', 'files'], working: { label: 'Working · web page', elapsed_ms: 9000, tokens: '' },
      rows: [you('saving a loop puts the tempo back to 120. can you see it?'), say('I’ll open the page beside us and save a loop myself, then look at the code.'), group('Read how a loop is saved', [call('read', 'Read', 'src/loops.ts', { file: true, time: '0s' }), call('search', 'Grep', 'tempo in src/', { time: '0s' }), call('read', 'Read', 'src/loops.test.ts', { file: true, time: '0s' })], { time: '2s' }), uses('Web page', 2, ['Read', false], ['Typed 96', true])] });
    win.counts({ run: 1 }); $('small', ghost).textContent = 'typed “96”'; aim('.tempo');
  };
  const play = () => run.start(async wait => {
    start(); await chat.ready; await wait(1200);
    win.show('web'); aim('.save'); await wait(950); mark('.save', 'clicked'); save();
    chat.rows.at(-1).steps.push(['Clicked', true]); chat.push(); await wait(1500);
    chat.add(say(P('Reproduced: I set ', C('96'), ', saved, and it came back as ', C('120'), '.')));
    chat.set({ line: { icon: 'shell', text: 'Shell · npm test', time: '0:02' }, used: ['you', 'model', 'files', 'network'] }); await wait(900);
    win.show('term'); print('\n' + prompt('npm test -- loops') + `\n ${r('FAIL')}  src/loops.test.ts\n   ${r('×')} keeps the tempo you set\n     ${r('expected 120 to be 96')}\n\n ${d('Tests')}  ${r('1 failed')} | 6 passed\n`);
    chat.add(call('shell', 'terminal_type', 'npm test -- loops', { time: '2s', output: 'expected 120 to be 96' })); await wait(1900);
    win.show('chat'); chat.set({ line: { icon: 'files', text: 'Edit · loops.ts', time: '0:01' } });
    chat.add(call('edit', 'Edit', 'src/loops.ts', { file: true, added: 1, removed: 1, time: '1s', open: true, diff: { files: [{ path: 'src/loops.ts', to: null, what: null, added: 1, removed: 1, linked: false, lines: [[' ', 'export function save(loop: Loop) {'], ['−', '  store.put({ ...loop, tempo: DEFAULT_TEMPO });'], ['+', '  store.put({ ...loop, tempo: loop.tempo ?? DEFAULT_TEMPO });'], [' ', '}']], more: 0 }], more_files: 0 } }));
    fixed = true; await wait(2100);
    win.show('term'); print('\n' + prompt('npm test') + `\n ${g('✓')} src/loops.test.ts ${d('(7)')}\n ${g('✓')} src/player.test.ts ${d('(12)')}\n\n ${d('Tests')}  ${g('19 passed')}\n`);
    chat.add(call('shell', 'terminal_type', 'npm test', { time: '3s', output: '19 passed' })); await wait(1400);
    win.show('web'); aim('.tempo'); await wait(700); mark('.tempo', 'typed “96”'); tempo = 96; tell(); said.className = 'said'; said.textContent = 'Not saved yet'; await wait(500);
    aim('.save'); await wait(800); mark('.save', 'clicked'); save(); chat.add(uses('Web page', 2, ['Typed 96', true], ['Clicked', true], ['Read', false])); await wait(1500);
    win.show('chat'); chat.add(say('Fixed: 96 stays 96. The change and its test are committed on this branch.'));
    chat.set({ working: null, card: permit('Push the branch', 'git push origin fix/save-tempo', 'Puts the fix where a pull request can start.', 'It leaves this Mac') });
    win.counts({ need: 1 }); win.where(badge('var(--warn)', null), 'Saving resets the tempo');
  });
  chat.onanswer = v => {
    win.where(badge('red', null), 'Saving resets the tempo');
    chat.add(say(v === 'allowed' ? 'Pushed. Your page still runs the fix: try another tempo.' : 'Not pushed. The branch stays on this Mac.')); chat.set({ card: null });
    win.counts({ clear: true });
  };
  start();
  return { chat, play, need: () => chat.card, next: () => { win.show('chat', true); win.focus('chat'); chat.frame.focus(); } };
};

// ---- 2. The fleet ----
DEMOS.fleet = el => {
  const T = [
    { id: 'LR', c: 'red', t: 'Login redirect', st: 'need', p: 'P1', repo: 'app', branch: 'fix/login-redirect', needs: 'Wants to run: git push',
      rows: () => [you('after login people land on the home page, not where they were going'), say('The return path was dropped when the session refreshed. It is now kept in the session, with a test for it.'), group('Kept the return path', [call('edit', 'Edit', 'src/session.ts', { file: true, added: 9, removed: 3 }), call('edit', 'Edit', 'src/session.test.ts', { file: true, added: 21, removed: 0 }), call('shell', 'Bash', 'The session tests', { code: 'npm test -- session', time: '6s' })], { time: '41s', open: true }), say('All 34 tests pass.')],
      card: () => permit('Push the branch', 'git push origin fix/login-redirect', 'The fix is ready for a pull request.', 'It leaves this Mac'), then: ['Pushing the branch, then the draft pull request.', 'Not pushed. Tell me what to change first.'], line: { icon: 'shell', text: 'Shell · git push', time: '0:02' } },
    { id: 'FE', c: 'indigo', t: 'Faster export', st: 'need', repo: 'app', branch: 'export-stream', needs: 'Choose: stream it, or write it first?',
      rows: () => [you('exporting a big project takes 40 seconds. make it feel instant'), say(P('Most of the time goes to one place: ', C('buildArchive'), ' holds the whole project in memory before the first byte leaves.'), UL([B('Reading'), ': 3 s'], [B('Packing in memory'), ': 31 s'], [B('Writing'), ': 6 s']))],
      ask: () => question('How should an export leave the app?', [['Stream it', 'The first byte goes at once. A failure late on leaves a partial file, which I would mark.', 1], ['Write it first, then move it', 'Never a partial file. Still about 9 seconds before anything shows.'], ['Chat about it', '']]), then: ['Streaming it. I’ll mark a partial file so a retry can find it.', 'Writing it first, then moving it. I’ll show the progress meanwhile.', 'Sure. How often does an export fail late today?'], line: { icon: 'files', text: 'Edit · export.ts', time: '0:04' } },
    { id: 'DN', c: 'purple', t: 'Drop Node 18', st: 'need', repo: 'tools', branch: 'node-20', needs: 'Choose: now, or with 3.0?',
      rows: () => [you('are we still able to drop node 18?'), group(null, [call('search', 'Grep', 'engines in every package.json'), call('web', 'Fetch', 'The release schedule')], { time: '8s' }), say('Yes. Two scripts still ask for it, and nothing else does. It would be a breaking change for anyone who runs them on 18.')],
      ask: () => question('When should Node 18 go?', [['With 3.0', 'It is breaking, and 3.0 is the next release that may break things.', 1], ['Now, in 2.9', 'Sooner. Someone on 18 finds out from an error.'], ['Chat about it', '']]), then: ['Filed for 3.0. The two scripts are ready on this branch.', 'Taking it out for 2.9. The error will name the version to install.', 'Sure. Do you know anyone still on 18?'], line: { icon: 'model', text: 'Model', time: '0:03' } },
    { id: 'IS', c: 'orange', t: 'Index samples', st: 'run', repo: 'echo', branch: 'sample-index', rows: () => [you('search should find samples by how they sound'), say('Building the index now. 2,140 of 3,000 samples read.'), call('shell', 'Bash', 'Read each sample once', { code: 'npm run index -- --resume', state: 'running', time: '1:12' })], line: { icon: 'shell', text: 'Shell · npm run index', time: '1:12' } },
    { id: 'RP', c: 'teal', t: 'Render peaks', st: 'run', repo: 'echo', branch: 'peaks', rows: () => [you('draw the waveform from peaks, not samples'), say('Peaks are written beside each loop now. I’m drawing from them.'), call('edit', 'Edit', 'src/wave.ts', { file: true, added: 34, removed: 58, time: '2s' })], line: { icon: 'files', text: 'Edit · wave.ts', time: '0:18' } },
    { id: 'ID', c: 'pink', t: 'Icons for dark mode', st: 'later', at: '9:00', repo: 'app', rows: () => [you('redraw the icons that vanish in dark mode')] },
    { id: 'RN', c: 'lime', t: 'Release notes', st: 'done', at: '10:12', repo: 'app', rows: () => [you('write the notes for 2.8'), call('shell', 'Bash', 'The pull requests since 2.7', { code: 'gh pr list --state merged' }), say('Written, from the 14 pull requests since 2.7.')] },
    { id: 'FT', c: 'tan', t: 'Flaky player test', st: 'done', at: '9:41', repo: 'echo', rows: () => [you('the player test fails one run in ten'), group('Found it, and fixed it', [call('read', 'Read', 'src/player.test.ts', { file: true }), call('edit', 'Edit', 'src/player.test.ts', { file: true, added: 2, removed: 2 }), call('shell', 'Bash', 'The test, 200 times', { code: 'npm test -- player', time: '48s' })], { time: '1m' }), say('It read the clock twice. It reads it once now, and passed 200 runs in a row.')] },
  ];
  const GROUPS = [['need', 'Needs you'], ['run', 'Running'], ['later', 'Later'], ['done', 'Done today']];
  const win = windowOf(el, { cls: 'side', section: 'tasks', space: 'app', path: 'app', first: 'list',
    panes: `<aside class="pane list" data-pane="list" data-tab="Tasks" aria-label="Tasks"><header class="lh">TASKS<b class="n"></b><span class="seg"><i class="on">State</i><i>Project</i></span><span class="ends">${ic('plus')}${ic('pin')}</span></header><div class="lb"></div><footer class="lf"></footer></aside>` + pane('chat', '', frame, { tab: 'Conversation' }) });
  let now, answered = 0, total = 3;
  const chat = new Chat($('iframe', win.app), { badge: 'LR', title: 'Login redirect', repo: 'app', onfocus: () => win.focus('chat') });
  const draw = () => {
    const by = st => T.filter(t => t.st === st), need = by('need').length;
    $('.lb', win.app).innerHTML = GROUPS.map(([st, name]) => { const rows = by(st); return rows.length ? `<div class="gh ${st}"><span>▾</span>${name} <em>· ${rows.length}</em></div><div class="gr">` + rows.map(t => `<button class="tr${t === now ? ' on' : ''}" data-id="${t.id}">${badge(t.c, t.st)}<span class="tt">${t.p ? `<b>${t.p}</b>` : ''}${t.t}${t.st === 'need' ? `<small>${t.needs}</small>` : ''}</span>${t.at ? `<time>${t.at}</time>` : ''}</button>`).join('') + '</div>' : ''; }).join('');
    const n = $('.lh .n', win.app); n.textContent = need; n.hidden = !need;
    $('.lf', win.app).innerHTML = `<b>Today</b> ${by('done').length} done · ${by('run').length} running`;
    win.counts(need ? { run: by('run').length, need } : { clear: answered > 0, run: by('run').length });
  };
  const open = (t, by) => {
    now = t; const run = t.st === 'run';
    chat.fresh({ badge: t.id, number: 'T' + (21 + T.indexOf(t)), title: t.t, repo: t.repo, branch: t.branch ?? null, rows: t.kept ?? (t.kept = t.rows()), line: t.line ?? { icon: 'model', text: 'Model', time: null }, working: run ? { label: 'Working', elapsed_ms: 72000, tokens: '' } : null, over: t.st === 'done', parked: t.st === 'later',
      card: t.st === 'need' && t.card ? t.q ??= t.card() : null, ask: t.st === 'need' && t.ask ? t.q ??= t.ask() : null, count: [answered + 1, total], level: Math.min(answered + 1, 3) });
    // The app shows limits only for an agent that lives.
    win.app.classList.toggle('nolim', t.st === 'done' || t.st === 'later');
    $('[data-pane=chat] .ph b', win.app).textContent = t.t; win.where(badge(t.st === 'need' ? 'var(--warn)' : t.c), t.t); draw();
    if (by) { win.show('chat', true); win.focus('chat'); }
  };
  chat.onanswer = (v, words) => {
    const t = now, i = t.ask && v === 'answered' ? t.q.rows.findIndex(r => r.label === words) : v === 'denied' ? 1 : 0, no = v !== 'allowed' && v !== 'answered' || i === 2; answered++;
    t.st = no ? 'later' : 'run'; t.at = no ? 'now' : null;
    chat.add(say(v === 'declined' ? 'All right, I’ll wait for you on this one.' : t.then[i]));
    chat.set({ working: no ? null : { label: 'Working', elapsed_ms: 0, tokens: '' }, line: t.line });
    win.where(badge(t.c), t.t); draw(); onNeeds();
  };
  $('.lb', win.app).addEventListener('click', e => { const b = e.target.closest('[data-id]'); if (b) open(T.find(t => t.id === b.dataset.id), true); });
  const next = () => { const w = T.filter(t => t.st === 'need'); if (!w.length) return; open(w[(w.indexOf(now) + 1) % w.length], true); chat.frame.focus(); };
  const reset = () => { answered = 0; T.forEach((t, i) => { t.st = ['need', 'need', 'need', 'run', 'run', 'later', 'done', 'done'][i]; if (i < 6) t.at = i === 5 ? '9:00' : null; t.kept = t.q = null; }); win.picked = false; open(T[0]); win.show('list'); onNeeds(); };
  const strip = el.nextElementSibling, onNeeds = () => { const b = $('.nextb', strip); if (b) b.disabled = !T.some(t => t.st === 'need'); };
  reset();
  return { chat, play: reset, once: true, need: () => T.some(t => t.st === 'need'), next };
};

// ---- 3. Routines ----
DEMOS.routines = el => {
  const card = (cls, h, chip, body) => `<div class="card ${cls}"><b>${h}</b> <span class="chip ${cls}">${chip}</span>${body}</div>`;
  const R = [
    { n: 'nightly-ci', who: 'claude', when: 'Every night, 2:00', runs: [
      { s: 'critical', age: '6h', h: 'Export breaks on PC', doc: `<h1>Nightly · Dec 23 <span class="chip err">red</span></h1><p class="muted">Looked at 42 runs on main since the last report. 1 thing needs you.</p><div class="card"><b>What to do first</b><br>Revert one line in <a>export.ts</a>, or hold the release.<pre>git revert 4b1d07e</pre></div><h2>Findings</h2>${card('err', '1. Export fails on Windows', 'critical', '<ul><li>Every run since yesterday 16:20. The path is joined with <code>/</code>.</li><li>Nobody has it yet.</li></ul>')}${card('warn', '2. The player test failed twice, then passed', 'watch', '<ul><li>Two runs in 42. It reads the clock twice.</li></ul>')}${card('ok', '3. The upload test is steady again', 'fixed', '<ul><li>40 runs in a row since the retry was removed.</li></ul>')}` },
      { s: 'done', age: '1d', h: 'Green, 38 runs', doc: `<h1>Nightly · Dec 22 <span class="chip ok">green</span></h1><p class="muted">Looked at 38 runs on main. Nothing needs you.</p>${card('ok', 'All 38 passed', 'green', '<ul><li>Slowest: the export suite, 4m 10s.</li></ul>')}` },
      { s: 'done', age: '2d', h: 'Green, 51 runs', doc: `<h1>Nightly · Dec 21 <span class="chip ok">green</span></h1><p class="muted">Looked at 51 runs on main. Nothing needs you.</p>${card('ok', 'All 51 passed', 'green', '')}` }] },
    { n: 'dependency-watch', who: 'codex', when: 'Mondays, 8:00', runs: [
      { s: 'done', age: '3d', h: '2 updates to take', doc: `<h1>Dependencies · week 52 <span class="chip info">2 to take</span></h1><p class="muted">Read 11 changelogs. Nothing here breaks you.</p><table><tr><th>Package</th><th>From</th><th>To</th><th>Why</th></tr><tr><td>made-up-audio</td><td>4.1</td><td>4.3</td><td>Fixes the click at a loop’s end</td></tr><tr><td>made-up-store</td><td>2.0</td><td>2.2</td><td>Half the time to open a big project</td></tr></table>` }] },
    { n: 'morning-digest', who: 'claude', when: 'Weekdays, 8:30', runs: [
      { s: 'done', age: '30m', h: '3 PRs wait for you', doc: `<h1>Good morning <span class="chip info">3 to read</span></h1><p class="muted">Since you left last night.</p><h2>Waits for you</h2>${card('warn', 'Keep the return path after login', 'small', '<ul><li>+30 −3 in two files. Tests pass.</li></ul>')}${card('', 'Draw the waveform from peaks', 'read slowly', '<ul><li>+212 −340. Touches the player.</li></ul>')}<h2>Landed overnight</h2><ul><li>Release notes for 2.8</li><li>The flaky player test</li></ul>` }] },
  ];
  const first = R.map(r => r.runs), fresh = { s: 'done', age: 'now', h: 'Export works again', doc: `<h1>Nightly · just now <span class="chip ok">green</span></h1><p class="muted">Ran again because you asked. Looked at 3 runs on main.</p>${card('ok', '1. Export passes on Windows', 'fixed', '<ul><li>The line was reverted in <code>9c20e1a</code>. All three runs since then pass.</li></ul>')}` };
  const win = windowOf(el, { cls: 'side', section: 'routines', first: 'list', path: 'routines', limits: false,
    panes: `<aside class="pane list" data-pane="list" data-tab="Routines" aria-label="Routines"><header class="lh">ROUTINES<span class="ends"><i>Pause</i>${ic('plus')}${ic('pin')}</span></header><div class="lb rt"></div></aside>` + pane('report', '', '<iframe class="report" title="The run’s report"></iframe>', { tab: 'Report' }) });
  let open = new Set([0]), cur, running = null, timer; const frame = $('iframe.report', win.app);
  const icon = r => r.s === 'critical' ? ic('run-critical', 'warn') : r.s === 'run' ? '<span class="spin"></span>' : ic('run-done', 'ok');
  const draw = () => {
    $('.lb', win.app).innerHTML = `<div class="gh"><span>▾</span>Global <em>· ${R.length}</em></div><div class="gr">` + R.map((r, i) => `<div class="rr"><button class="fold" data-fold="${i}" aria-expanded="${open.has(i)}"><i class="arm"></i><span>${open.has(i) ? '▾' : '▸'}</span>${r.n}${r.runs[0].s === 'critical' ? ic('run-critical') : ''}<small>${r.who}</small></button><button class="go" data-go="${i}" aria-label="Run ${r.n} now" title="Run it now">▶</button></div>` + (open.has(i) ? r.runs.map((x, j) => `<button class="run${cur === x ? ' on' : ''}" data-run="${i}.${j}">${icon(x)}<time>${x.age}</time><span>${x.h}</span></button>`).join('') : '')).join('') + '</div>';
    win.counts(running ? { run: 1 } : R[0].runs[0].s === 'critical' ? { need: 1 } : { clear: R[0].runs[0] === fresh });
  };
  const show = (i, j, by) => {
    const r = R[i], x = r.runs[j]; cur = x;
    frame.srcdoc = `<!doctype html><style>${REPORT_CSS} .card ul{margin:6px 0 2px;padding-left:20px}</style><body>${x.doc}`;
    frame.addEventListener('load', () => frame.contentWindow?.addEventListener('keydown', goNext), { once: true });
    $('[data-pane=report] .ph b', win.app).textContent = 'report · ' + r.n; win.where(badge(x.s === 'critical' ? 'var(--warn)' : 'purple', null, 'routines'), `${r.n} · ${r.when}`); draw(); if (by) win.show('report', true);
  };
  const again = i => {
    if (running) return; open.add(i); const r = R[i], x = { s: 'run', age: 'now', h: 'Reading the runs…', doc: '<p class="muted">Running. Its report opens here.</p>' }; running = x; r.runs = [x, ...r.runs]; draw();
    timer = setTimeout(() => { running = null; r.runs[0] = i === 0 ? fresh : { ...r.runs[1], age: 'now' }; show(i, 0); }, RM.matches ? 0 : 2600);
  };
  $('.lb', win.app).addEventListener('click', e => {
    const b = e.target.closest('button'); if (!b) return; const { fold, go, run } = b.dataset;
    if (fold) { open.has(+fold) ? open.delete(+fold) : open.add(+fold); draw(); $(`[data-fold="${fold}"]`, win.app).focus(); }
    if (go) again(+go); if (run) { const [i, j] = run.split('.').map(Number); if (R[i].runs[j] !== running) show(i, j, true); }
  });
  const reset = () => { clearTimeout(timer); running = null; R.forEach((r, i) => { r.runs = first[i]; }); open = new Set([0]); win.picked = false; show(0, 0); win.show('list'); };
  reset();
  return { play: reset, once: true, act: () => again(0) };
};

// ---- 4. Personas ----
DEMOS.personas = el => {
  const A = {
    ada: { c: 'purple', run: 'codex gpt-6-astra · high', model: '@ada · gpt-6-astra', badge: 'WL', no: 'T31', task: 'Where saved loops live', st: 'idle', md: ['runner: codex', 'model: gpt-6-astra', 'effort: high'], body: ['You design how data is kept.', '', 'Ask what happens when it breaks before', 'you ask how fast it is. Name what you', 'would not build. End with one choice,', 'and what would change your mind.'],
      rows: () => [you('where should saved loops live? one file each, or one database  @ada'), group('Read how loops are kept today', [call('read', 'Read', 'src/store.ts', { file: true }), call('search', 'Grep', 'every caller of store.put'), call('shell', 'Bash', 'How big a real library gets', { code: 'du -sh fixtures/library', time: '1s' })], { time: '14s' }), say(P(B('One file each.'), ' A loop is something people copy, back up and send to each other. A file already does all three.'), UL([B('When it breaks'), ': one bad file loses one loop, not the library.'], [B('What it costs'), ': listing 5,000 loops needs a small index. It can be rebuilt from the files.'], [B('What I would not build'), ': a sync layer. A folder has one.']), P('A search across every loop’s notes would change my mind.'))] },
    max: { c: 'tan', run: 'claude opus-5.5 · medium', model: '@max · opus-5.5', badge: 'BE', no: 'T32', task: 'Break the new export', st: 'run', md: ['runner: claude', 'model: claude-opus-5-5', 'effort: medium'], body: ['You try to break things.', '', 'Start from what a tired person would do.', 'One finding at a time, each with the', 'least steps that still show it. Never', 'fix it: say what you saw.'],
      rows: () => [you('try to break the new export  @max'), say('Three tries in. One finding so far.'), call('shell', 'Bash', 'Pull the plug halfway through', { code: 'npm run export & sleep 1; kill %1', state: 'failed', time: '2s', output: 'out/night-bus.zip: 0 bytes' }), say(P(B('An export stopped halfway leaves an empty file that looks finished.'), ' Two steps: start an export, quit the app. The folder shows ', C('night-bus.zip'), ' as if it worked.'))] },
    worker: { c: 'red', run: 'claude', model: 'worker · opus-5.5', badge: 'IS', no: 'T24', task: 'Index samples', st: 'run', builtin: true, md: ['runner: claude'], body: ['Built in. It works every task that names', 'nobody else.'], rows: () => [you('search should find samples by how they sound'), say('Building the index now. 2,140 of 3,000 samples read.')] },
  };
  const win = windowOf(el, { cls: 'side three', section: 'agents', space: 'echo', path: 'echo', first: 'chat',
    panes: `<aside class="pane list" data-pane="list" data-tab="Agents" aria-label="Agents"><header class="lh">AGENTS<span class="ends">${ic('plus')}${ic('pin')}</span></header><div class="lb"></div></aside>` + pane('chat', '', frame, { tab: 'Conversation' }) + pane('file', '', '<div class="picks"></div><div class="src"></div>', { tab: 'Its file' }) });
  let cur = 'ada';
  const chat = new Chat($('iframe', win.app), { badge: 'WL', title: '', repo: 'echo', onfocus: () => win.focus('chat') });
  const row = (n, tag, k) => `<button class="ar${cur === k ? ' on' : ''}" data-a="${k ?? ''}"${k ? '' : ' disabled'}>${k ? '<span>▾</span>' : ''}<i style="background:${ID[tag[0]]}"></i>${n}${k ? ' <b>1</b>' : ''}<small>${tag[1]}</small></button>` + (k ? `<div class="at"><i class="${A[k].st}"></i>${A[k].task}</div>` : '');
  const pick = (k, by) => {
    cur = k; const a = A[k];
    $('.lb', win.app).innerHTML = `<div class="gr"><div class="gh">Built-in <em>· 3</em></div>${row('worker', ['red', 'claude'], 'worker')}${row('dispatcher', ['indigo', 'claude haiku'])}${row('briefer', ['orange', 'claude haiku'])}<div class="gh">Yours <em>· 2</em></div>${row('ada', ['purple', A.ada.run], 'ada')}${row('max', ['tan', A.max.run], 'max')}</div>`;
    chat.fresh({ badge: a.badge, number: a.no, title: a.task, model: a.model, rows: a.kept ??= a.rows(), working: a.st === 'run' ? { label: 'Working', elapsed_ms: 74000, tokens: '' } : null, line: { icon: 'model', text: 'Model', time: '0:12' } });
    $('[data-pane=chat] .ph b', win.app).textContent = a.task; $('[data-pane=file] .ph b', win.app).textContent = k + '.md';
    $('.picks', win.app).innerHTML = ['runner', 'model', 'effort'].map(n => `<span>${a.md.find(l => l.startsWith(n))?.split(': ')[1].replace('claude-opus-5-5', 'opus-5.5') ?? 'default'} ▾</span>`).join('');
    const lines = ['---', ...a.md, '---', '', ...a.body];
    $('.src', win.app).innerHTML = lines.map((l, i) => `<div><b>${i + 1}</b><span>${l === '---' ? `<i class="co">---</i>` : i <= a.md.length ? l.replace(/^(\w+:)(.*)/, '<i class="ke">$1</i><i class="st">$2</i>') : esc(l) || ' '}</span></div>`).join('');
    win.where(badge(a.c), a.task); win.counts({ run: 2 }); if (by) win.show('chat', true);
  };
  $('.lb', win.app).addEventListener('click', e => { const b = e.target.closest('[data-a]'); if (b?.dataset.a) { pick(b.dataset.a, true); $(`[data-a="${b.dataset.a}"]`, win.app).focus(); } });
  pick('ada');
  return { chat, play: () => { win.picked = false; pick('ada'); win.show('chat'); }, once: true };
};

// ---- 4b. A call: several agents on one task (`calls`), its tabs and board as the app sends them (`model/lanes.rs`) ----
DEMOS.call = el => {
  el.innerHTML = frame;
  const title = 'where should saved loops live? decide, then do it';
  const M = [
    { n: 'ada', c: ID.purple, other: 'max', model: '@ada · gpt-6-astra', doing: 'src/store.ts', icon: 'files', branch: 'loops-ada', time: '0:48', did: call('read', 'Read', 'src/store.ts', { file: true }), said: 'One file each. People copy, back up and send loops, and a file does all three.' },
    { n: 'max', c: ID.tan, other: 'ada', model: '@max · opus-5.5', doing: 'Pull the plug halfway through a save', icon: 'shell', branch: 'loops-max', time: '1:10', did: call('shell', 'Bash', 'Pull the plug halfway through a save', { code: 'npm run save & sleep 1; kill %1', time: '2s' }), said: 'Whichever you pick, write beside the old copy and swap the two. Killed halfway through a save, today’s code leaves half a loop.' },
  ];
  const yours = you(title), id = ids++;
  const answer = [say('Both hold. I took ada’s files and max’s swap.'), call('edit', 'Edit', 'src/store.ts', { file: true, added: 21, removed: 9 }), say(P(B('One file per loop'), ', written beside the old one, then swapped. A save killed halfway now keeps the old loop.'))];
  // Steps: both work; ada is through; both are, the worker works; it has answered.
  let step = 0, tab = 1, kept = {};
  const chat = new Chat($('iframe', el), { badge: 'WL', number: 'T31', title, repo: 'echo' });
  const draw = () => {
    const given = step > 1, over = step > 2, through = i => step > i, me = M[tab - 2], mine = me && through(tab - 2), now = ['0:31', '0:48'][step];
    const board = { kind: 'board', id, open: !over, lines: [], what: [['Call with ', null], ['ada', M[0].c], [' and ', null], ['max', M[1].c]], meta: given ? '2 posts' : `${step} of 2 answered`, time: now ?? '1:12',
      steps: [{ name: 'Apart', state: given ? 'done' : 'on' }, { name: 'worker answers', state: over ? 'done' : given ? 'on' : 'todo' }],
      posts: M.map((m, i) => ({ n: through(i) ? i + 1 : null, who: m.n, to: null, colour: m.c, status: !through(i) ? 'no answer yet' : given ? 'for worker' : 'hidden from ' + m.other, blocks: [P(through(i) ? m.said : m.doing)], long: false })),
      note: given ? null : 'None sees another’s answer. worker reads them once both are in.' };
    const lane = (task, name, colour, state, line, tip) => ({ task, name, colour, state, line, on: task === tab, tip });
    const lanes = [lane(1, 'worker', ID.red, over ? 'done' : given ? 'run' : 'idle', over ? 'answered' : given ? 'working 0:04' : 'waiting', 'The task: the call’s posts, then the answer'),
      ...M.map((m, i) => lane(i + 2, m.n, m.c, through(i) ? 'done' : 'run', through(i) ? 'answered ' + m.time : 'working ' + now, m.n + '’s own conversation'))];
    const works = me ? !mine : given && !over;
    chat.fresh({ lanes, to: me ? 'to ' + me.n : given ? null : 'to everyone', working: works ? { label: 'Working', elapsed_ms: me ? [31000, 48000][step] : 4000, tokens: '' } : null,
      // While the worker waits, its header says what a member does.
      busy: !me && !given, line: me ? { icon: me.icon, text: me.doing, time: now } : given ? { icon: 'model', text: 'Model', time: '0:04' } : { icon: M[step].icon, text: `${M[step].n}: ${M[step].doing}`, time: now },
      draft: null, queue: [], ...kept[tab],
      model: me ? me.model : given ? 'worker · opus-5.5' : null,
      rows: me ? [{ kind: 'rule', id: me.n, text: `${me.n}’s own worktree · ${me.branch}` }, yours, me.did, ...(mine ? [say(me.said)] : [])] : [yours, board, ...(over ? answer : [])] });
    $('[data-act=call]').textContent = over ? 'Start over' : 'Next step';
  };
  // Each tab keeps its own draft and queue.
  chat.onlane = n => { kept[tab] = { draft: chat.draft, queue: chat.queue }; tab = n; draw(); };
  draw();
  return { chat, once: true, act: () => { step = (step + 1) % 4; tab = 1; kept = {}; draw(); } };
};

// ---- 5. Review ----
DEMOS.review = el => {
  const core = 'crates/ottospace-core/src/';
  const F = [
    { path: core + 'model.rs', dir: core, n: 'model.rs', a: 4, r: 1, stop: { at: 5, title: 'A snoozed question is no longer next', text: '⌘J took the first question in the list, snoozed or not. It now skips the ones you put off until later.' },
      lines: [[' ', 410, '    /// The question ⌘J opens next.'], [' ', 411, '    pub fn next_needs(&self) -> Option<TaskId> {'], ['−', 412, '        self.asks.first().map(|ask| ask.task)'], ['+', 412, '        let now = self.now;'], ['+', 413, '        self.asks.iter()'], ['+', 414, '            .find(|ask| !ask.snoozed(now))'], ['+', 415, '            .map(|ask| ask.task)'], [' ', 416, '    }'], [' ', 417, ''], [' ', 418, '    pub fn needs_count(&self) -> usize {'], [' ', 419, '        self.asks.len()'], [' ', 420, '    }']] },
    { path: core + 'model/tests/prop.rs', dir: core + 'model/tests/', n: 'prop.rs', a: 4, r: 0, stop: { at: 5, title: 'Checked after every random step', text: 'The random test now holds this rule at each of its steps. Without the fix it fails within a few hundred.' },
      lines: [[' ', 88, 'fn check(m: &Model) {'], [' ', 89, '    check_focus(m);'], ['+', 90, '    // What ⌘J opens is never put off.'], ['+', 91, '    if let Some(id) = m.next_needs() {'], ['+', 92, '        let ask = m.ask_of(id);'], ['+', 93, '        assert!(!ask.snoozed(m.now));'], [' ', 94, '    }'], [' ', 95, '    check_members(m);'], [' ', 96, '}']] },
    { path: 'docs/reference.md', dir: 'docs/', n: 'reference.md', a: 1, r: 1, md: true, stop: { at: 3, title: 'The page people read says so', text: 'One line. The status bar still counts a snoozed question, so the words say which is which.' },
      lines: [[' ', 57, '| Key | What it does |'], [' ', 58, '|---|---|'], ['−', 59, '| ⌘J | Go to the next question |'], ['+', 59, '| ⌘J | Go to the next question, past snoozed ones |'], [' ', 60, '| ⌘P | Go to a place or a file |']] }];
  const win = windowOf(el, { cls: 'review', space: 'ottospace', path: 'ottospace', branch: 'skip-snoozed', first: 'diff',
    panes: pane('chat', 'Skip snoozed questions', frame, { tab: 'Conversation' }) + pane('files', 'Review · ottospace', '<div class="rv"></div>', { tab: 'Files' }) + pane('diff', '', '<div class="df" tabindex="0"></div>', { tab: 'Diff', right: '<span class="r at"></span><span class="r">Only changes</span><span class="r">Edit</span>' }) + pane('city', 'City · ottospace', '<div class="cp" tabindex="0" role="group" aria-label="The code city. Drag it, or use the arrow keys, to turn it."><div class="over"></div><span class="ctl"></span></div>', { tab: 'City' }) });
  win.where(badge('teal', null), 'Skip snoozed questions'); win.counts({ run: 1 });
  $('.ctl', win.app).innerHTML = ic('stack') + `<button aria-label="Back to the tour’s stop">${ic('city-follow')}</button>`;
  const chat = new Chat($('iframe', win.app), { badge: 'SS', number: 'T40', title: 'Skip snoozed questions', repo: 'ottospace', branch: 'skip-snoozed', onfocus: () => win.focus('chat') });
  chat.set({ rows: [you('⌘J should skip a question I snoozed'), say(P('Done, in one place: ', C('next_needs'), ' now passes over a snoozed question. The status bar still counts it.')), group('Changed it, and tested it', [call('edit', 'Edit', 'model.rs', { file: true, added: 4, removed: 1 }), call('edit', 'Edit', 'model/tests/prop.rs', { file: true, added: 4 }), call('edit', 'Edit', 'reference.md', { file: true, added: 1, removed: 1 }), call('shell', 'Bash', 'The core’s tests', { code: 'cargo test -p ottospace-core', time: '19s' })], { time: '38s', open: true }), say('The tour is ready: three places worth your eyes.')], used: ['you', 'model', 'files', 'shell'] });
  let n = 0, seen = new Set(), here = false, ended = false, notes = {};
  const over = $('.over', win.app);
  const beam = () => {
    if (!here) return;
    over.innerHTML = F.map((f, i) => { const p = city.project(f.path); return p.visible ? `<span class="pin${i === n && !ended ? ' on' : ''}" style="transform:translate(${p.x}px,${p.y}px)"><i></i><b>${f.n}</b>${i === n && !ended ? `<u>${n + 1}</u>` : ''}</span>` : ''; }).join('');
  };
  const draw = move => {
    const f = F[n], mine = win.app.contains(document.activeElement);
    $('.rv', win.app).innerHTML = `<div class="rh"><span>ottospace · from main · 3 files · +9 −2</span><button class="tour">${ended ? 'Tour · 3' : `Tour ${n + 1} of 3 ›`}</button></div><div class="prog">${F.map((_, i) => `<i class="${!ended && i === n ? 'on' : i < n || ended ? 'was' : ''}"></i>`).join('')}</div>` + F.map((f, i) => (i === 0 || F[i - 1].dir !== f.dir ? `<div class="dir">${f.dir}</div>` : '') + `<div class="fr${i === n ? ' on' : ''}"><button class="ck" role="checkbox" aria-checked="${seen.has(i)}" aria-label="Seen ${f.n}" data-ck="${i}">${seen.has(i) ? '✓' : ''}</button><button class="fn" data-f="${i}"><b>M</b>${f.n}<span><i>+${f.a}</i> <u>−${f.r}</u></span></button></div>`).join('');
    $('[data-pane=diff] .ph b', win.app).textContent = f.n + ' · diff'; $('.at', win.app).textContent = (seen.has(n) ? '☑' : '☐') + ' 1/1';
    $('.df', win.app).innerHTML = f.lines.map(([s, num, t], i) => `<div class="l ${s === '+' ? 'add' : s === '−' ? 'del' : ''}${!ended && i === f.stop.at ? ' stop' : ''}"><b>${num}</b><s>${s === ' ' ? '' : s}</s><span>${f.md ? esc(t) || ' ' : code(t) || ' '}</span></div>` + (!ended && i === f.stop.at ? `<div class="note"><em>Agent</em><div><button class="of">Tour ${n + 1} of 3</button><strong>${f.stop.title}</strong><p>${f.stop.text}</p>${(notes[n] ?? []).map(t => `<p class="mine"><b>You</b> ${esc(t)}</p>`).join('')}<form><input aria-label="Reply" placeholder="Reply" maxlength="160"><kbd>r</kbd></form><small>Collapse&ensp;Close</small></div></div>` : '')).join('');
    win.say(ended ? 'tour over · gt again' : `tour ${n + 1} of 3 · ]t ${n < 2 ? 'next' : 'ends it'} · r asks · esc ends`);
    // What had the keyboard was drawn anew: the diff takes it, so the tour's keys go on.
    if (mine && !win.app.contains(document.activeElement)) $('.df', win.app).focus({ preventScroll: true });
    if (here) { light(); if (move) fly(); else beam(); }
  };
  const light = () => city.setLit(F.map((f, i) => ({ path: f.path, colour: i === n && !ended ? '#00b8db' : '#0b6478' })));
  const fly = () => city.glideTo(ended ? null : F[n].path, { ms: 1300, zoom: ended ? 1 : .34 });
  const to = i => { ended = i >= F.length; n = Math.min(Math.max(i, 0), 2); draw(true); };
  const reply = t => { (notes[n] ??= []).push(t); chat.queue.push({ id: ids++, text: `${F[n].n}: ${t}`, edit: true }); chat.set({ working: { label: 'Working', elapsed_ms: 0, tokens: '' }, line: { icon: 'model', text: 'Model', time: '0:01' } }); draw(); };
  let bracket = 0;
  const key = e => {
    if (goNext(e)) return true; if (e.target.matches?.('input') && e.key !== 'Escape' || e.metaKey || e.ctrlKey) return false;
    if (e.key === ']' || e.key === '[') { bracket = e.key === ']' ? 1 : -1; e.preventDefault(); return true; }
    if (e.key === 't' && bracket) { to(ended && bracket > 0 ? 0 : n + bracket); bracket = 0; e.preventDefault(); return true; }
    bracket = 0;
    if (e.key === 'r' && !ended) { $('.note input', win.app)?.focus(); e.preventDefault(); return true; }
    if (e.key === 'Escape') { to(3); return true; }
    return false;
  };
  win.app.addEventListener('keydown', key);
  win.app.addEventListener('click', e => {
    const ck = e.target.closest('[data-ck]'), f = e.target.closest('[data-f]');
    if (ck) { const i = +ck.dataset.ck; seen.has(i) ? seen.delete(i) : seen.add(i); draw(); $(`[data-ck="${i}"]`, win.app).focus(); }
    else if (f) { to(+f.dataset.f); win.show('diff', true); }
    else if (e.target.closest('.tour')) to(ended ? 0 : n + 1);
    else if (e.target.closest('.of')) to(n + 1);
  });
  win.app.addEventListener('submit', e => { e.preventDefault(); const t = $('input', e.target).value.trim(); if (t) reply(t); });
  draw();
  // The page's one city stands in this pane while the window is in view (`cityIn`). A drag turns it.
  const cp = $('.cp', win.app); let from = null, turned = 0;
  cp.addEventListener('pointerdown', e => { if (e.target.closest('.ctl')) return; from = [e.clientX, e.clientY]; turned = 0; if (e.pointerType === 'mouse') cp.setPointerCapture(e.pointerId); });
  cp.addEventListener('pointermove', e => { if (!from) return; const dx = e.clientX - from[0], dy = e.clientY - from[1]; turned += Math.abs(dx) + Math.abs(dy); from = [e.clientX, e.clientY]; city.orbit(-dx * .35, e.pointerType === 'mouse' ? dy * .25 : 0); });
  cp.addEventListener('pointerup', e => { const b = $('#city', cp).getBoundingClientRect(), hit = from && turned < 5 && city.pick(e.clientX - b.left, e.clientY - b.top), i = F.findIndex(f => f.path === hit); from = null; if (i >= 0) to(i); });
  cp.addEventListener('pointercancel', () => { from = null; });
  cp.addEventListener('wheel', e => { if (!e.ctrlKey) return; e.preventDefault(); const b = $('#city', cp).getBoundingClientRect(); city.zoom(Math.exp(e.deltaY * .01), e.clientX - b.left, e.clientY - b.top); }, { passive: false });
  cp.addEventListener('keydown', e => { const d = { ArrowLeft: [-8, 0], ArrowRight: [8, 0], ArrowUp: [0, 5], ArrowDown: [0, -5] }[e.key]; if (d) { e.preventDefault(); city.orbit(...d); } });
  $('.ctl', win.app).addEventListener('click', e => { if (e.target.closest('button')) fly(); });
  return { chat, play: () => { win.picked = false; seen.clear(); notes = {}; chat.queue = []; chat.set({ working: null }); to(0); win.show('diff'); }, once: true, act: () => to(ended ? 0 : n + 1), cityPane: cp, beam, cityIn(on) { here = on; if (on) { light(); fly(); } else { over.innerHTML = ''; city.setLit([]); } } };
};
