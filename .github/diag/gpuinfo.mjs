// DIAG #869: wait for CEF's remote debugging port, dump SystemInfo.getInfo.
import { writeFileSync } from "node:fs";
const port = process.argv[2] || "9333", out = process.argv[3];
const sleep = ms => new Promise(r => setTimeout(r, ms));
let ver;
for (let i = 0; i < 600 && !ver; i++) {
  try { ver = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json(); } catch { await sleep(200); }
}
if (!ver) { console.error("no CDP"); process.exit(1); }
const ws = new WebSocket(ver.webSocketDebuggerUrl);
await new Promise(r => ws.addEventListener("open", r));
const ask = (id, method) => new Promise(r => {
  ws.addEventListener("message", e => { const m = JSON.parse(e.data); if (m.id === id) r(m); });
  ws.send(JSON.stringify({ id, method }));
});
await sleep(3000);
const info = await ask(1, "SystemInfo.getInfo");
const pinfo = await ask(2, "SystemInfo.getProcessInfo");
writeFileSync(out, JSON.stringify({ version: ver, info: info.result || info, processes: pinfo.result || pinfo }, null, 1));
const g = (info.result || {}).gpu || {};
console.log("GPU devices:", JSON.stringify(g.devices));
console.log("featureStatus:", JSON.stringify(g.featureStatus));
console.log("aux:", JSON.stringify(g.auxAttributes));
console.log("workarounds:", JSON.stringify(g.driverBugWorkarounds));
ws.close();
