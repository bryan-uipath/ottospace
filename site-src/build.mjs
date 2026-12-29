// Assembles index.html: src/ plus the app's own conversation page, icons, theme and report styles,
// read from crates/ so the panes stay the app's. Run: node site-src/build.mjs (site-src/build.sh makes the city too)
import { readFileSync as read, writeFileSync, readdirSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
const here = dirname(fileURLToPath(import.meta.url)), repo = join(here, '..'), site = join(repo, 'site');
const at = p => read(join(repo, p), 'utf8'), src = p => read(join(here, 'src', p), 'utf8');
const conv = 'crates/ottospace/assets/conversation/', icons = 'crates/ottospace/assets/icons/';

// The dark theme's tokens, as `{{THEME}}` has them.
const theme = {};
for (const [, name, hex] of at('crates/ottospace-core/src/theme.rs').matchAll(/^ {4}(\w+) = 0x([0-9a-f]{6}) \/ 0x[0-9a-f]{6},/gm)) theme[name] ??= '#' + hex;
const T = n => { if (!theme[n]) throw Error('no token ' + n); return theme[n]; };
// The page's own names for them, from the app's `theme_vars`.
const consts = Object.fromEntries([...at('crates/ottospace-core/src/theme.rs').matchAll(/^pub const (\w+): Token = (?:Token::)?(\w+);/gm)].map(m => [m[1], m[2]]));
const token = n => theme[n] ? n : token(consts[n] ?? T(n));
const alias = Object.fromEntries([...at('crates/ottospace/src/chat_page.rs').matchAll(/^ {8}\("([\w-]+)", theme::(?:Token::)?(\w+)\),/gm)].map(m => [m[1], token(m[2])]));
if (!alias.surface) throw Error('chat_page.rs: theme_vars has changed');
const vars = Object.entries(theme).map(([n, h]) => `--t-${n}:${h};`).join('') + Object.entries(alias).map(([n, t]) => `--${n}:${T(t)};`).join('') + '--shade:1;--sheen:white;';

const inner = s => s.replace(/<\?xml.*?\?>/, '').replace(/<!--[\s\S]*?-->/g, '').replace(/^[\s\S]*?<svg[^>]*>/, '').replace(/<\/svg>\s*$/, '').replace(/#000\b/g, 'currentColor').trim();
const RENAME = { agents: 'agent', skills: 'skill' };
const files = readdirSync(join(repo, icons)).filter(f => f.endsWith('.svg'));
const tools = files.filter(f => f.startsWith('tool-')).map(f => { const n = f.slice(5, -4); return `<symbol id="i-${RENAME[n] ?? n}" viewBox="0 0 16 16">${inner(at(icons + f))}</symbol>`; }).join('');
const attrs = s => (s.match(/<svg[^>]*>/)[0].match(/\b(fill|stroke|stroke-width|stroke-linecap|stroke-linejoin)="[^"]*"/g) ?? []).join(' ').replace(/#000\b/g, 'currentColor');
const USED = [...new Set([...(src('page.html') + src('site.js') + src('demos.js')).matchAll(/ic\('([\w-]+)'/g)].map(m => m[1]).concat('repos', 'tasks', 'agents', 'routines', 'marks', 'changes', 'machines', 'comment', 'split-right', 'split-down', 'fill-expand', 'folder'))];
const sprite = USED.map(n => { const s = at(icons + n + '.svg'); return `<symbol id="ic-${n}" viewBox="${s.match(/viewBox="([^"]*)"/)[1]}"><g ${attrs(s)}>${inner(s)}</g></symbol>`; }).join('');

const js = at(conv + 'page.js').replace('console.log("ottospace-chat:" + JSON.stringify({ ...m, key, rev: revision }))', 'window.__post && window.__post({ ...m, key, rev: revision })');
if (!js.includes('__post')) throw Error('page.js: post has changed');
// Its presses are the pointer's (`mousedown`); the answers get them from a keyboard too, and keep
// it when a redraw replaces them.
const reach = `const ANSWERS='[data-card],[data-ask],.lane';let held=null;const same=e=>JSON.stringify({...e.dataset});addEventListener('focusin',e=>{held=e.target.matches(ANSWERS)?same(e.target):null});addEventListener('pointerdown',()=>{held=null},true);new MutationObserver(()=>{for(const e of document.querySelectorAll(ANSWERS))if(!e.hasAttribute('role')){e.setAttribute('role','button');e.tabIndex=0}if(held&&document.activeElement===document.body)[...document.querySelectorAll(ANSWERS)].find(e=>same(e)===held)?.focus({preventScroll:true})}).observe(document.body,{childList:true,subtree:true});addEventListener('keydown',e=>{if((e.key==='Enter'||e.key===' ')&&e.target.matches?.(ANSWERS)){e.preventDefault();e.stopImmediatePropagation();const at=e.target,ups=at.matches('.lane')?['mousedown','mouseup']:['mousedown'];for(const t of ups)at.dispatchEvent(new MouseEvent(t,{bubbles:true,cancelable:true,button:0}))}},true);`;
const fill = (s, m) => s.replace(/\{\{(\w+)\}\}/g, (all, k) => k in m ? m[k] : all);
const page = fill(at(conv + 'page.html').replace(/<meta http-equiv[^>]*>/, ''), { NONCE: '', THEME: vars, MOCKUP_CSS: at(conv + 'mockup.css'), PAGE_CSS: at(conv + 'page.css') + src('chat.css'), TOOL_ICONS: tools, PAGE_JS: js + reach });

// An agent's beacon, as the app draws it: `{{BEACON_RING}}`. `0.55` is `.55`, `0x0b0b12` is `#0b0b12`.
const beacon = Object.fromEntries([...at('crates/ottospace-core/src/beacon.rs').matchAll(/^pub const (\w+): \w+ = ([\w.]+);/gm)].map(([, n, v]) => ['BEACON_' + n, v.startsWith('0x') ? '#' + v.slice(2) : String(Number(v)).replace(/^0\./, '.')]));
const lit = p => fill(src(p), beacon).replace(/\{\{BEACON_\w+\}\}/, k => { throw Error('beacon.rs has no ' + k); });

const rust = at('crates/ottospace-core/src/routines.rs'), css = rust.match(/const REPORT_CSS: &str = "([\s\S]*?)";/)[1].replace(/\\\n\s*/g, '');
// The page, its scripts, and the demos (with the app's page in them), read when near.
const out = { 'icon.svg': at('crates/ottospace/assets/icon-small.svg'), 'index.html': fill(src('page.html'), { VARS: vars, CSS: lit('style.css'), SPRITE: sprite }), 'site.js': lit('site.js'), 'city.js': read(join(here, 'city.js'), 'utf8'), 'panes.js': `const CHAT_PAGE = ${JSON.stringify(page)};\nconst REPORT_CSS = ${JSON.stringify(css)};\n` + src('demos.js') };
for (const [name, text] of Object.entries(out)) { writeFileSync(join(site, name), text); console.log(`${name} ${(text.length / 1024).toFixed(0)} KB`); }
