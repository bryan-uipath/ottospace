// Types in each demo's message box: the words stay, no error. Then the group demo's tabs by keyboard, its drafts and times.
import { createRequire } from 'node:module'; import { execFileSync } from 'node:child_process';
const { chromium } = createRequire(execFileSync('npm', ['root', '-g']).toString().trim() + '/x.js')('playwright');
const b = await chromium.launch({ channel: 'chrome' }), url = process.argv[2] ?? 'file://' + process.cwd() + '/site/index.html';
await Promise.all(['bug', 'personas', 'review', 'call'].map(async d => {
  const p = await b.newPage({ viewport: { width: 1440, height: 900 } }), errs = new Set(); p.on('pageerror', e => errs.add(e.message));
  await p.goto(url); await p.waitForTimeout(800); const at = `[data-demo=${d}]`;
  if (!await p.locator(at).count()) { console.log(d, 'not on this page'); return; }
  for (let i = 0; i < 2; i++) { await p.locator(at).evaluate(e => e.scrollIntoView({ block: 'center', behavior: 'instant' })); await p.waitForTimeout(1500); }
  const f = p.frameLocator(at + ' iframe'), body = f.locator('body'), text = async () => (await body.innerText()).replace(/\s+/g, ' ');
  if (d === 'bug') await p.waitForTimeout(9000);
  await body.focus(); await p.keyboard.type('hello there'); await p.waitForTimeout(300);
  console.log((await text()).includes('hello there') && !errs.size ? 'ok  ' : 'FAIL', d, 'typing', [...errs]);
  if (d === 'call') {
    const lane = n => f.locator('.lane').nth(n), ok = (n, v) => console.log(v ? 'ok  ' : 'FAIL', 'call', n);
    await lane(1).click(); await p.waitForTimeout(300); ok('a draft stays on its tab', !(await text()).includes('hello there'));
    await lane(0).click(); await p.waitForTimeout(300); ok('and is there again', (await text()).includes('hello there'));
    await p.locator('[data-act=call]').click(); await p.waitForTimeout(300);
    await lane(2).focus().catch(() => {}); await p.keyboard.press('Enter'); await p.waitForTimeout(300);
    const t = await text(); ok('a tab opens by keyboard', t.includes('to max') && t.includes('own worktree'));
    ok('one time', /working 0:4[89]/.test(t) && /Working 0:4[89]/.test(t) && !t.includes('0:12') && !t.includes('0:31')); console.log('    ', t.slice(0, 330));
    ok('focus stays on the tab', await lane(2).evaluate(e => e.ownerDocument.activeElement === e));
  }
}));
await b.close();
