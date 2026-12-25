// Clicks every visible button of the page once, on desktop, phone and with reduced motion.
// node site-src/check/poke.mjs <file.html>...   prints errors, sideways overflow and buttons it could not click
import { createRequire } from 'node:module';
import { execSync } from 'node:child_process';
import { basename, dirname, join, resolve } from 'node:path';
const root = execSync('npm root -g').toString().trim();
const { chromium } = createRequire(join(root, 'x.js'))('playwright');
const browser = await chromium.launch({ channel: 'chrome' });
const modes = [['desktop', 1440, 900, 'no-preference'], ['phone', 390, 844, 'no-preference'], ['still', 1440, 900, 'reduce']];

async function poke(file, [kind, width, height, reducedMotion]) {
  const context = await browser.newContext({ viewport: { width, height }, reducedMotion });
  const page = await context.newPage();
  const errors = new Set();
  page.on('pageerror', e => errors.add(e.message));
  page.on('console', m => { if (m.type() === 'error') errors.add(m.text()); });
  await page.goto('file://' + resolve(file));
  await page.waitForTimeout(500);
  const seen = new Set();
  const missed = [];
  let clicked = 0;
  const end = Date.now() + 40000;
  // Several passes: a click may show new buttons.
  for (let pass = 0; pass < 4; pass++) {
    for (const button of await page.$$('button')) {
      if (Date.now() > end) break;
      const name = await button.evaluate(b => [b.id, b.innerText.trim().slice(0, 40), b.getAttribute('aria-label')].join('|')).catch(() => null);
      if (!name || seen.has(name)) continue;
      if (!(await button.isVisible().catch(() => false)) || !(await button.isEnabled().catch(() => false))) continue;
      seen.add(name);
      try { await button.click({ timeout: 900 }); clicked++; } catch { missed.push(name); }
      await page.waitForTimeout(40);
      const past = await page.evaluate(limit => {
        if (document.documentElement.scrollWidth <= limit) return [];
        const all = [...document.querySelectorAll('body *')].filter(e => e.getBoundingClientRect().right > limit + 1);
        return all.slice(0, 6).map(e => e.tagName + '#' + e.id + '.' + e.className);
      }, width);
      if (past.length && !missed.wide) { missed.wide = true; console.log(`${kind} ${basename(file)}: too wide after "${name}": ${past.join(' ')}`); }
    }
  }
  for (const key of ['Meta+j', 'Escape', 'Tab']) await page.keyboard.press(key);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth);
  const where = `${basename(dirname(resolve(file)))}/${basename(file)} ${kind}`;
  console.log(`${where}: ${clicked} clicked, missed ${JSON.stringify(missed.slice(0, 5))}, ${wide > width ? 'OVERFLOW ' + wide : 'fits'}, errors ${JSON.stringify([...errors])}`);
  await context.close();
}

await Promise.all(process.argv.slice(2).flatMap(file => modes.map(mode => poke(file, mode))));
await browser.close();
