// ---- The page: the flight, the question beside its agent, the demos ----
const RM = matchMedia('(prefers-reduced-motion: reduce)'), phone = matchMedia('(max-width:900px)');
const $ = (q, el = document) => el.querySelector(q), $$ = (q, el = document) => [...el.querySelectorAll(q)];
const esc = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const mainRs = 'crates/ottospace/src/main.rs', inCore = 'crates/ottospace-core/src/', e2e = 'crates/ottospace/tests/e2e.rs';
// The agents over ottospace's own source. Their tasks are made up.
const AGENTS = [
  { id: 'NT', name: 'Names on tabs', c: 'var(--t-IdentityTeal)', path: inCore + 'model.rs', st: 'run' },
  { id: 'FS', name: 'Faster smoke run', c: 'var(--t-IdentityPurple)', path: e2e, st: 'run' },
  { id: 'QL', name: 'Quieter launch', c: 'var(--t-IdentityRed)', path: mainRs, st: 'need', wants: 'Wants to run: git push', q: { title: 'It wants to push a branch', text: 'The window opened before its first picture was ready. It waits for the picture now, and the smoke tests pass.', cmd: 'git push origin quieter-launch' }, then: ['Pushing it now.', 'It stays on this Mac.'] },
  { id: 'KR', name: 'Key reference', c: 'var(--t-IdentityOrange)', path: 'docs/reference.md', st: 'need', wants: 'Asks: one table, or by place?', q: { title: 'How should the keys be listed?', text: 'The page is hard to scan as one long table.', opts: [['By where you are', 'Panes, city, conversation. Short tables.', 1], ['One long table', 'One place to search. Slower to read.']] }, then: ['Splitting it by place.', 'Keeping it as one table.'] },
];
const stage = $('#stage'), layer = $('#agents'), host = $('#city'), askEl = $('#ask'), body = document.body, demos = {};
let at = 'hero', asking = null, inPane = null;

layer.innerHTML = AGENTS.map(a => `<div class="ag" id="ag-${a.id}"><svg viewBox="0 0 120 136"><defs><linearGradient id="g-${a.id}" x1="0" y1="0" x2="0" y2="1"><stop stop-color="currentColor" stop-opacity=".55"/><stop offset="1" stop-color="currentColor" stop-opacity=".16"/></linearGradient></defs><path d="M54 18h12l24 92a30 17 0 0 1-60 0z" fill="url(#g-${a.id})"/><path d="M60 24v88" stroke="currentColor" stroke-width="1.6"/><ellipse class="ping" cx="60" cy="112" rx="30" ry="17" fill="none" stroke="currentColor" stroke-width="1.5"/><ellipse cx="60" cy="112" rx="30" ry="17" fill="none" stroke="currentColor" stroke-width="2"/><circle cx="60" cy="112" r="2.6" fill="currentColor"/></svg><span class="dots"><i></i><i></i><i></i></span><span class="disc">${a.id}</span><span class="name"></span></div>`).join('');

const place = () => { for (const a of AGENTS) { const p = city.project(a.path), e = a.el ??= $('#ag-' + a.id); e.style.transform = `translate(${p.x}px,${p.y}px) scale(var(--z,1))`; e.classList.toggle('gone', !p.visible); e.classList.toggle('flip', p.x + (phone.matches ? 0 : innerWidth * .19) + 40 + $('.name', e).textContent.length * 7.4 > innerWidth); e.classList.toggle('off', !!asking && asking !== a); } };
const city = createCity(host, { calm: () => RM.matches, onframe: () => { inPane ? inPane.beam() : place(); framed?.(); } });
// The city never moves by itself while the page scrolls: it keeps its place, and the scroll alone
// turns it, a little over the whole page. On a phone it stays behind, with the first screen.
const TURN = -26;
let yaw = 34, turning = 0, flying = 0, flights = 0, framed = null;
const facing = () => phone.matches || RM.matches ? 34 : 34 - TURN * Math.min(1, scrollY / Math.max(1, document.documentElement.scrollHeight - innerHeight));
const turn = () => {
  if (turning || !city.live || inPane || flying || asking) return;
  let was = 0;
  turning = requestAnimationFrame(function step(now) {
    turning = 0; if (inPane || flying || asking) return;
    const far = facing() - yaw; if (Math.abs(far) < .01) return;
    yaw = Math.abs(far) < .03 ? facing() : yaw + far * (1 - Math.exp(-(was ? Math.min(now - was, 50) : 16) / 110)); was = now;
    city.setView({ yaw, pitch: 38, zoom: 1, pan: [0, 0], lift: 0, elevation: 0 }); turning = requestAnimationFrame(step);
  });
};
addEventListener('scroll', turn, { passive: true });
const fly = async (path, zoom = 1) => { if (inPane) return; const me = flying = ++flights; if (!path) yaw = facing(); await city.glideTo(path, { ms: path ? 1500 : 900, zoom, yaw }); if (flying === me) { flying = 0; turn(); } };
const shift = () => { stage.style.setProperty('--sx', phone.matches ? '0px' : asking ? '15vw' : '19vw'); stage.style.setProperty('--sy', !phone.matches ? '1svh' : asking ? '-22svh' : '20svh'); };
function go(name) { if (name === at) return; at = name; if (asking) shut(); }

function counts() {
  const n = st => AGENTS.filter(a => a.st === st).length, need = n('need');
  $('#nrun').textContent = n('run'); $('#nneed').textContent = need; $('#next .need').hidden = !need; $('#next .clear').hidden = need > 0;
  for (const a of AGENTS) { const e = $('#ag-' + a.id); e.className = 'ag ' + a.st + (a === AGENTS.find(a => a.st === 'need') ? ' next' : ''); e.style.setProperty('--c', a.st === 'need' ? '#ffb900' : a.c); $('.name', e).textContent = a.st === 'need' ? a.wants : a.name; }
}
const wave = a => { if (RM.matches || inPane) return; const p = city.project(a.path), w = $('#wave'); w.style.setProperty('--x', p.x + 'px'); w.style.setProperty('--y', p.y + 'px'); w.classList.remove('go'); requestAnimationFrame(() => w.classList.add('go')); };
$('#wave').addEventListener('animationend', e => e.target.classList.remove('go'));

// The question opens beside its agent; the city stays.
function open(a) {
  asking = a; body.classList.add('asking'); shift(); const file = a.path.split('/').pop(), q = a.q; $('#spot').textContent = file; fly(a.path, phone.matches ? .5 : .46);
  askEl.className = '';
  askEl.innerHTML = `<header><span class="d">${a.id}</span><span><b>${a.name}</b><small>${file}</small></span><button aria-label="Close" data-shut>✕</button></header><div class="in" aria-live="polite"><b>${q.title}</b><p>${q.text}</p>${q.cmd ? `<pre><i>$</i> ${q.cmd}</pre><div class="two"><button data-a="0">Allow <kbd>a</kbd></button><button data-a="1">Deny <kbd>d</kbd></button></div>` : `<div class="opts">${q.opts.map(([l, d, r], i) => `<button data-a="${i}"><i>${i + 1}</i><span>${l}${r ? '<em>rec</em>' : ''}<small>${d}</small></span></button>`).join('')}</div>`}<p class="soon"><b>Coming soon:</b> answering from the city. Today the question opens in its conversation.</p></div>`;
  askEl.hidden = false; $('[data-a]', askEl).focus({ preventScroll: true, focusVisible: false });
}
function shut() { asking = null; askEl.hidden = true; body.classList.remove('asking'); shift(); $('#spot').textContent = 'code city'; fly(null); place(); }
function answer(i) {
  const a = asking; if (a?.st !== 'need') return;
  a.st = 'run'; counts(); place(); wave(a); askEl.className = 'done';
  $('.in', askEl).innerHTML = `<p class="ok"><b>✓</b> ${a.q.cmd ? ['Allowed', 'Denied'][i] : 'Answered: ' + a.q.opts[i][0]}</p><p>${a.then[i]}</p><div class="two">${AGENTS.some(a => a.st === 'need') ? '<button data-on>Next question <kbd>⌘J</kbd></button>' : '<button data-shut>All clear. Back to the city</button>'}</div>`;
  $('.two button', askEl).focus({ preventScroll: true, focusVisible: false });
}
askEl.addEventListener('click', e => { const b = e.target.closest('button'); if (!b) return; if ('shut' in b.dataset) { shut(); $('#next').focus({ preventScroll: true, focusVisible: false }); } else if ('on' in b.dataset) next(); else answer(+b.dataset.a); });

// ⌘J: the window in view if its agent waits, else the city's, else the fleet's.
function next() {
  const here = demos[at]; if (here?.need?.()) return here.next();
  const wait = AGENTS.filter(a => a.st === 'need');
  if (wait.length) {
    if (at !== 'hero') { scrollTo({ top: 0, behavior: 'instant' }); go('hero'); if (inPane) lend(null); }
    return open(wait[(wait.indexOf(asking) + 1) % wait.length]);
  }
  if (asking) shut();
  if (at !== 'fleet' && (!demos.fleet || demos.fleet.need())) $('#fleet .win').scrollIntoView({ block: 'center' }); else wave(AGENTS[2]);
}
function goNext(e) { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'j') { e.preventDefault(); next(); return true; } return false; }
addEventListener('keydown', e => {
  if (e.defaultPrevented || goNext(e) || !asking || e.metaKey || e.ctrlKey) return;
  if (e.key === 'Escape') shut();
  else if (asking.st === 'need') { const q = asking.q, i = q.cmd ? { a: 0, d: 1 }[e.key] : q.opts[+e.key - 1] ? +e.key - 1 : undefined; if (i !== undefined) { e.preventDefault(); answer(i); } }
});
$('#next').addEventListener('click', next);

// The demos' code is read when the first one is near, and each window is built as it comes near.
let panes; const script = src => new Promise((ok, no) => { const s = document.createElement('script'); s.src = src; s.onload = ok; s.onerror = no; document.head.append(s); });
const soon = new IntersectionObserver(list => { for (const { isIntersecting, target } of list) if (isIntersecting) { soon.unobserve(target); (panes ??= script('panes.js')).then(() => { demos[target.dataset.demo] = DEMOS[target.dataset.demo](target); seen.observe(target); }); } }, { rootMargin: '60% 0px' });
// In view: it plays once, moves only then, and the city stands in the review's pane while that shows.
const seen = new IntersectionObserver(list => {
  for (const { isIntersecting, intersectionRatio: r, target } of list) {
    const d = demos[target.dataset.demo], on = isIntersecting && r > .02;
    target.classList.toggle('away', !on); if (d.chat && d.chat.away !== !on) { d.chat.away = !on; d.chat.push(); }
    if (r > .4 && !d.played) { d.played = true; if (!d.once) d.play(); }
    if (d.cityPane) { if (r > .3 && !inPane) lend(d); else if (r < .12) { framed = null; if (inPane) lend(null); } }
    d.cover = r > .4; body.classList.toggle('covered', Object.values(demos).some(d => d.cover));
  }
}, { threshold: [0, .03, .12, .3, .4, .5] });
// While the review has the city, its last picture stays behind the page: nothing blinks or jumps.
const left = document.createElement('canvas'); left.className = 'left';
function lend(d) {
  const move = () => {
    framed = null; const was = inPane; inPane = null; if (was) was.cityIn(false);
    if (d) { inPane = d; d.cityPane.prepend(host); city.resize(); d.cityIn(true); return; }
    stage.prepend(host); city.resize(); flying = 0; city.glideTo(null, { ms: 0, yaw }).then(() => { left.remove(); turn(); });
  };
  const live = $('.live', host); if (!d || !city.live || phone.matches) return move();
  // Copied as it is drawn: a WebGL canvas is empty after.
  framed = () => { left.width = live.width; left.height = live.height; left.getContext('2d').drawImage(live, 0, 0); host.after(left); move(); };
  city.render();
}
$$('.win').forEach(w => soon.observe(w));
addEventListener('click', e => { const b = e.target.closest('[data-play],[data-next],[data-act]'); if (!b) return; const { play, next: n, act } = b.dataset; demos[play]?.play(); demos[n]?.next(); demos[act]?.act(); });

const spots = new IntersectionObserver(list => { for (const { isIntersecting, target } of list) if (isIntersecting) go(target.dataset.stop); }, { rootMargin: '-49% 0px -49% 0px' });
counts(); place(); $$('[data-stop]').forEach(s => spots.observe(s));
let wide = innerWidth; addEventListener('resize', () => { if (phone.matches && innerWidth === wide) return; wide = innerWidth; shift(); city.resize(); turn(); });

// The live city: after load, when idle, and never on a slow or saving connection.
const net = navigator.connection, thin = net?.saveData || /2g/.test(net?.effectiveType ?? '');
const idle = window.requestIdleCallback ?? (f => setTimeout(f, 400));
if (!thin) addEventListener('load', () => setTimeout(() => idle(() => { city.start('city-wasm.js').then(turn).catch(e => { console.warn('The city stays a picture:', e?.message ?? e); }); }, { timeout: 4000 }), 300));

// The group, as designed: apart, then cross-talk, then one answers.
const CALL = [['@ada', '#c084fc', 'apart', 'One file each. People copy, back up and send loops, and a file does all three.'], ['@max', '#d6a77a', 'apart', 'One database. A crash halfway through a save cannot leave half a loop.'], ['@ada', '#c084fc', 'agrees with #2, in part', 'Then write beside the old file and swap the two. No half loops, still files.'], ['@max', '#d6a77a', 'agrees with #3', 'That closes it. I tried to break the swap and could not.'], ['@bob answers you', '#5eead4', 'read all four', 'One file each, written beside the old one and swapped. An index speeds up the list.']];
const STEP = [0, 0, 1, 1, 2], board = $('.board'), callB = $('[data-call]'); let shown = 2;
const drawCall = fresh => { const now = STEP[shown - 1]; board.innerHTML = `<div class="steps">${['Apart', 'Cross-talk', '@bob answers'].map((s, i) => `<span class="${i === now ? 'on' : i < now ? 'was' : ''}">${s}</span>`).join('')}</div>` + CALL.slice(0, shown).map(([w, c, s, t], i) => `<div class="post" style="--c:${c}${i < fresh ? ';animation:none' : ''}"><i>#${i + 1}</i><div><b>${w}</b><small>${s}</small><p>${t}</p></div></div>`).join(''); callB.textContent = shown === CALL.length ? 'Start over' : 'Next post'; };
callB.addEventListener('click', () => { const was = shown; shown = was === CALL.length ? 2 : was + 1; drawCall(was); }); drawCall(9);

// Copy, and the app's own seal for a thing done.
$('[data-copy]').addEventListener('click', async e => {
  const b = e.currentTarget, code = $('.cmd code'); let ok = true;
  try { await navigator.clipboard.writeText(code.textContent); } catch { getSelection().selectAllChildren(code); ok = document.execCommand('copy'); }
  b.textContent = ok ? 'Copied' : 'Press ⌘C'; setTimeout(() => { b.textContent = 'Copy'; }, 2600); if (!ok) return;
  const bits = Array.from({ length: 14 }, (_, i) => { const a = Math.PI * (1.05 + i / 14 * .9), r = 60 + i * 37 % 50; return `<path d="${['M46 46h8v8h-8z', 'M50 45l5 9H45z', 'M46 50h9'][i % 3]}" stroke="${['#ff3d9a', '#22d3ee', '#ffb347', '#8b5cf6'][i % 4]}" style="--x:${Math.cos(a) * r}px;--y:${Math.sin(a) * r}px;--r:${i * 60}deg"/>`; }).join('');
  $('.seal').innerHTML = `<svg viewBox="0 0 100 100"><defs><linearGradient id="sun" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#ffb347"/><stop offset=".5" stop-color="#ff3d9a"/><stop offset="1" stop-color="#8b5cf6"/></linearGradient></defs><g>${bits}</g><circle cx="50" cy="50" r="40"/><path class="k" d="M33 52l12 12 23-26"/></svg>`;
});
