// Pictures of the page, a screenful at a time, desktop and phone, side by side in time.
// node site-src/check/shot.mjs <file.html> [outdir]   prints console errors and sideways overflow
import { createRequire } from 'node:module';
import { execSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { basename, resolve, join } from 'node:path';
import { tmpdir } from 'node:os';
const root = execSync('npm root -g').toString().trim();
const { chromium } = createRequire(join(root, 'x.js'))('playwright');
const file = resolve(process.argv[2]);
const name = basename(file, '.html');
const out = resolve(process.argv[3] ?? join(tmpdir(), 'ottospace-site', name));
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: 'chrome' });
await Promise.all([['desktop', 1440, 900], ['phone', 390, 844]].map(async ([kind, width, height]) => {
  const page = await browser.newPage({ viewport: { width, height } });
  page.on('console', m => m.type() === 'error' && console.log(`${kind} console: ${m.text()}`));
  page.on('pageerror', e => console.log(`${kind} error: ${e.message}`));
  await page.goto('file://' + file, { waitUntil: 'load' });
  await page.waitForTimeout(1500);
  const { tall, wide } = await page.evaluate(() => ({ tall: document.documentElement.scrollHeight, wide: document.documentElement.scrollWidth }));
  if (wide > width) console.log(`${kind}: sideways overflow, ${wide} > ${width}`);
  const shots = Math.min(Math.ceil(tall / height), 14);
  for (let i = 0; i < shots; i++) {
    await page.evaluate(y => window.scrollTo({ top: y, behavior: 'instant' }), i * height);
    await page.waitForTimeout(700);
    await page.screenshot({ path: join(out, `${kind}-${String(i + 1).padStart(2, '0')}.png`) });
  }
  console.log(`${kind}: ${tall}px tall, ${shots} pictures in ${out}`);
}));
await browser.close();
