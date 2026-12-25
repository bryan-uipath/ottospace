// The largest step the city's agents take between frames at a steady scroll, and any drift after it.
// node site-src/check/scroll.mjs <absolute file.html>
import { createRequire } from 'node:module';
import { execSync } from 'node:child_process';
const root = execSync('npm root -g', { stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim();
const { chromium } = createRequire(root + '/x.js')('playwright');
const [, , file] = process.argv;
const b = await chromium.launch({ channel: 'chrome' });
const p = await b.newPage({ viewport: { width: 1440, height: 900 } });
p.on('pageerror', e => console.log('error', e.message));
p.on('console', m => ['error', 'warning'].includes(m.type()) && console.log(m.text()));
await p.goto('file://' + file); await p.waitForTimeout(3000);
// Where each agent stands every frame at a steady scroll: the largest step, and any drift after the stop.
const r = await p.evaluate(async () => {
  const pos = () => ['NT', 'FS', 'QL', 'KR'].map(i => { const q = document.querySelector('#ag-' + i).getBoundingClientRect(); return [q.x, q.y]; });
  const gap = (a, b) => Math.max(...a.map((q, i) => Math.hypot(q[0] - b[i][0], q[1] - b[i][1])));
  const f = () => new Promise(r => requestAnimationFrame(r));
  let was = pos(), max = 0, sum = 0, n = 0; const end = document.documentElement.scrollHeight - innerHeight, jumps = [];
  for (const dir of [1, -1]) for (let y = 0; y <= end; y += 25) {
    scrollTo({ top: dir > 0 ? y : end - y, behavior: 'instant' }); await f();
    const now = pos(), g = gap(now, was); if (g > 6) jumps.push([Math.round(scrollY), +g.toFixed(1)]);
    max = Math.max(max, g); sum += g; n++; was = now;
  }
  await new Promise(r => setTimeout(r, 900)); const a = pos(); await new Promise(r => setTimeout(r, 700));
  return { frames: n, largest: +max.toFixed(1), mean: +(sum / n).toFixed(2), jumps: jumps.length, first: jumps.slice(0, 12), driftAtRest: gap(a, pos()) };
});
console.log(JSON.stringify(r));
await b.close();
