// README's pictures: the hero with its question open, then each demo's window, from the built page.
// node site-src/check/readme.mjs   writes site/shots/*.jpg
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const root = execFileSync('npm', ['root', '-g']).toString().trim();
const { chromium } = createRequire(join(root, 'x.js'))('playwright');
const site = resolve(import.meta.dirname, '../../site');
const browser = await chromium.launch({ channel: 'chrome' });
const shoot = async (name, sel, act, height = 900) => {
  const page = await browser.newPage({ viewport: { width: 1280, height }, deviceScaleFactor: 1.5 });
  page.on('pageerror', e => console.log(`${name}: ${e.message}`));
  await page.goto(pathToFileURL(join(site, 'index.html')).href);
  await page.waitForTimeout(3500);
  const o = { path: join(site, 'shots', name + '.jpg'), type: 'jpeg', quality: 86 };
  if (sel) {
    // Twice: the windows above are built as they near, which moves this one.
    for (let i = 0; i < 2; i++) { await page.locator(sel).evaluate(e => e.scrollIntoView({ block: 'center', behavior: 'instant' })); await page.waitForTimeout(1200); }
    // The page's own bar floats over a tall window.
    await page.addStyleTag({ content: '.line{display:none!important}' });
  }
  await act?.(page);
  await (sel ? page.locator(sel) : page).screenshot(o);
  console.log(name);
};
await Promise.all([
  shoot('hero', null, async p => { await p.click('#next'); await p.waitForTimeout(2500); }, 720),
  shoot('bug', '[data-demo=bug]', p => p.waitForTimeout(16000)),
  shoot('needs-you', '[data-demo=fleet]'),
  shoot('routines', '[data-demo=routines]'),
  shoot('agents', '[data-demo=personas]'),
  shoot('several', '[data-demo=call]', async p => { for (let i = 0; i < 2; i++) await p.click('[data-act=call]'); await p.waitForTimeout(600); }),
  shoot('review', '[data-demo=review]', p => p.waitForTimeout(4000)),
]);
await browser.close();
