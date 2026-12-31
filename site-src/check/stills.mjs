// The city's stills and the link preview, from the built page's live city; prints city.js's ROOFS.
// node site-src/check/stills.mjs   writes site/city-1600.jpg, city-760.jpg, share.jpg
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const root = execFileSync('npm', ['root', '-g']).toString().trim();
const { chromium } = createRequire(join(root, 'x.js'))('playwright');
const site = resolve(import.meta.dirname, '../../site'), url = pathToFileURL(join(site, 'index.html')).href;
const browser = await chromium.launch({ channel: 'chrome' });
const open = async (width, height, deviceScaleFactor) => {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor });
  page.on('pageerror', e => console.log(e.message));
  await page.goto(url);
  await page.waitForSelector('#city.up', { timeout: 30000 });
  await page.waitForTimeout(2000);
  return page;
};
// The city alone, filling the window; the still's place in it is the picture's own box (style.css).
const page = await open(1440, 900, 2);
const { box, roofs } = await page.evaluate(async () => {
  document.body.append(host);
  for (const e of document.body.children) if (e !== host) e.style.display = 'none';
  host.style.cssText = 'position:fixed;inset:0;background:#000';
  city.resize(); await city.glideTo(null, { ms: 0 });
  await new Promise(done => setTimeout(done, 1500));
  const img = host.querySelector('img'); img.style.transform = '';
  const b = img.getBoundingClientRect(), k = img.getAttribute('width') / b.width;
  const paths = [...AGENTS.map(a => a.path), inCore + 'model/tests/prop.rs'];
  img.style.display = 'none';
  return { box: { x: b.x, y: b.y, width: b.width, height: b.height },
    roofs: paths.map(p => { const q = city.project(p); if (!q.visible) throw Error(`${p} is not in the city: run site-src/build.sh first`); return `${p}: { x: ${Math.round((q.x - b.x) * k)}, y: ${Math.round((q.y - b.y) * k)} }`; }) };
});
console.log(roofs.join('\n'));
const whole = (await page.screenshot()).toString('base64');
for (const width of [1600, 760]) {
  // Drawn on black: the box is a few points wider than the window.
  const data = await page.evaluate(async ([png, b, width]) => {
    const img = new Image(); img.src = 'data:image/png;base64,' + png; await img.decode();
    const c = document.createElement('canvas'), s = width / b.width; c.width = width; c.height = Math.round(b.height * s);
    const g = c.getContext('2d'); g.imageSmoothingQuality = 'high'; g.fillRect(0, 0, c.width, c.height);
    g.drawImage(img, -b.x * s, -b.y * s, innerWidth * s, innerHeight * s);
    return c.toDataURL('image/jpeg', .86).split(',')[1];
  }, [whole, box, width]);
  writeFileSync(join(site, `city-${width}.jpg`), Buffer.from(data, 'base64'));
}
await (await open(1200, 630, 1)).screenshot({ path: join(site, 'share.jpg'), type: 'jpeg', quality: 90 });
await browser.close();
