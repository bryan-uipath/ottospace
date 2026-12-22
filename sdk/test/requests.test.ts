// Keeps the client in step with `Request` in `crates/ottospace/src/control.rs`, without the app.
// `requests.jsonl` holds one request per client method, as the client sends it, with every field
// set. A Rust unit test (`the_sdk_fixture_holds_every_request`) parses each line with the real
// `Request`, so a wrong field name or a request with no method fails `cargo test`.
// To write the file again after a change: `UPDATE_FIXTURE=1 npm test`.

import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { Client } from "../src/client.ts";
import type { Transport } from "../src/client.ts";

const FIXTURE = join(import.meta.dirname, "requests.jsonl");
const CONTROL_RS = join(import.meta.dirname, "..", "..", "crates", "ottospace", "src", "control.rs");

/** Every method, with every field the request has. */
const CALLS: Array<(client: Client) => Promise<unknown>> = [
  (c) => c.state(),
  (c) => c.split({ axis: "down", kind: "empty", pane: 1 }),
  (c) => c.type({ pane: 1, text: "ls\r" }),
  (c) => c.close({ pane: 1 }),
  (c) => c.focus({ pane: 1 }),
  (c) => c.focusDir({ dir: "left" }),
  (c) => c.focusCycle({ delta: -1 }),
  (c) => c.resize({ dir: "left" }),
  (c) => c.swap({ dir: "right" }),
  (c) => c.movePane({ pane: 3, tab: 0 }),
  (c) => c.equalize(),
  (c) => c.dropPane({ source: 3, target: 1, zone: "left" }),
  (c) => c.fit({ pane: 2 }),
  (c) => c.openApp({ name: "Safari", axis: "right" }),
  (c) => c.enter({ pane: 1 }),
  (c) => c.leave(),
  (c) => c.section({ section: "tasks" }),
  (c) => c.picker({ axis: "down", new_tab: true }),
  (c) => c.newTab(),
  (c) => c.paneTabNew(),
  (c) => c.selectTab({ index: 0 }),
  (c) => c.cycleTab({ delta: 1 }),
  (c) => c.selectSpace({ index: 1 }),
  (c) => c.hideSpace(),
  (c) => c.hideSpace({ index: 1 }),
  (c) => c.openSpace({ space: { kind: "task", id: 1 } }),
  (c) => c.openSpace({ space: { kind: "home" } }),
  (c) => c.closeTab({ index: 1 }),
  (c) => c.pickerQuery({ query: "term" }),
  (c) => c.pickerMove({ delta: 1 }),
  (c) => c.pickerChoose({ index: 0 }),
  (c) => c.pickerClose(),
  (c) => c.keys(),
  (c) => c.key({ keys: "cmd-c" }),
  (c) => c.key({ keys: "cmd-c", as: "user", repeat: true }),
  (c) => c.mouseDown({ pane: 1, x: 2.5, y: 5, clicks: 2 }),
  (c) => c.mouseDrag({ pane: 1, x: 20, y: 5 }),
  (c) => c.scroll({ pane: 1, lines: 40 }),
  (c) => c.mouse({ action: "down", x: 300, y: 60, clicks: 1, modifiers: ["shift"] }),
  (c) => c.mouse({ action: "down", button: "right", x: 300, y: 60, as: "user" }),
  (c) => c.mouse({ action: "down", button: "middle", x: 300, y: 60, as: "user" }),
  (c) =>
    c.mouse({
      action: "wheel",
      x: 300,
      y: 60,
      clicks: 1,
      modifiers: ["shift"],
      dx: 0,
      dy: -3,
      precise: true,
      as: "user",
    }),
  (c) => c.drag({ from: [300, 60], to: [900, 400], steps: 8 }),
  (c) => c.drag({ from: [300, 60], to: [900, 400], steps: 8, as: "user" }),
  (c) => c.repos(),
  (c) => c.openRepo({ path: "/Users/me/code/app", axis: "down" }),
  (c) => c.openFile({ path: "/Users/me/code/app/README.md", beside: 3 }),
  (c) => c.openFile({ path: "/Users/me/code/app/src/main.rs", line: 12, last: 14 }),
  (c) => c.openFile({ path: "/Users/me/code/app/notes.md", tab: true }),
  (c) => c.repoAdd({ path: "/Users/me/code/app" }),
  (c) =>
    c.taskAdd({
      title: "Fix the zoom flicker",
      priority: 1,
      state: "needs_you",
      tab: 2,
      agent: "codex",
      paths: ["/src/export"],
      skills: ["code-review"],
    }),
  (c) => c.paneFocus({ panes: [1, 2] }),
  (c) => c.taskDecision({
    question: "Ship now?",
    why: "A check failed",
    recommend: "Wait",
    options: ["Wait", "Ship"],
    critical: true,
    proof: [3, 1],
  }),
  (c) => c.taskSetState({ id: 1, state: "running" }),
  (c) => c.taskSnooze({ id: 1, seconds: 3600 }),
  (c) => c.taskSnooze({ id: 1 }),
  (c) => c.taskHold({ id: 1 }),
  (c) => c.taskDismiss({ id: 1 }),
  (c) => c.taskRename({ id: 1, name: "Snooze focus" }),
  (c) => c.taskUndo(),
  (c) => c.taskList(),
  (c) => c.taskNew({ line: "fix zoom flicker #canvas >app @claude p1" }),
  (c) => c.taskNew({ line: "fix the retry #api", body: "It retries at once on 429." }),
  (c) => c.taskHandoff({ summary: "Tests pass", open: ["docs"], verify: ["cargo test"], files: ["src/a.rs"] }),
  (c) => c.agentMemory({ note: "The user wants terse PRs", key: "terse", scope: "general" }),
  (c) => c.handoff({ id: 1 }),
  (c) => c.sessionSearch({ query: "login token", limit: 5 }),
  (c) => c.sessionSend({ to: { task: 7 }, text: "The loop is a retry on 401.", why: "Task 7 adds it" }),
  (c) => c.sessionSend({ to: { runner: "claude", session: "s-1" }, text: "Fixed on main.", why: "It asked" }),
  (c) => c.sessionDrafts(),
  (c) => c.taskEvidence({ id: 1, path: "/w/app/target/after.png", kind: "screenshot", summary: "after: no flicker", subject: "chart", role: "after" }),
  (c) => c.taskEvidence({ id: 1, kind: "snippet", summary: "the 429 path", text: "if status == 429 {\n  retry();\n}", subject: "429" }),
  (c) => c.taskEvidence({ id: 1 }),
  (c) => c.taskGroup({ heading: "later" }),
  (c) => c.sessionAdopt({ runner: "claude", id: "11111111-1111-4111-8111-111111111111" }),
  (c) => c.sessionHide({ runner: "codex", id: "c0de0001-0000-4000-8000-000000000001" }),
  (c) => c.sessionClick({ runner: "claude", id: "11111111-1111-4111-8111-111111111111" }),
  (c) => c.sessionsRange({ range: "week" }),
  (c) => c.compose({ text: "a draft" }),
  (c) => c.composeDrop({ paths: ["/tmp/a.txt"] }),
  (c) => c.composeDrop({ paths: ["/tmp/a b.txt"], pane: 1 }),
  (c) => c.taskPop(),
  (c) => c.taskOpen({ id: 1 }),
  (c) => c.capture({ pane: 1, history: true }),
  (c) => c.paneSnapshot({ pane: 1 }),
  (c) => c.paneRecordStart({ pane: 1, max_s: 30 }),
  (c) => c.paneRecordStop({ pane: 1 }),
  (c) => c.wait({ pane: 1, pattern: "^done$", timeout_ms: 1000 }),
  (c) => c.captureStart({ pane: 1 }),
  (c) => c.bugStart(),
  (c) => c.citySpin(),
  (c) => c.askBar({ text: "fix the login" }),
  (c) => c.askBar({ confirm: true }),
  (c) => c.authAnswer({ ok: true }),
  (c) => c.appActivated(),
  (c) => c.unhide(),
  (c) => c.typingTime({ full: true, busy: true }),
  (c) => c.cityUnder({ pane: 1, opacity: 0.85 }),
  (c) =>
    c.inspectorFixture({
      app: "Fixture",
      tree: { root: { role: "AXWindow", children: [{ role: "AXButton", actions: ["AXPress"] }] }, count: 2, truncated: { depth: false, nodes: false, timeout: false } },
    }),
  (c) => c.taskBrief({ id: 1 }),
  (c) => c.axTree({ pane: 1, depth: 20, nodes: 500 }),
  (c) => c.appRead({ pane: 1, depth: 20, nodes: 500 }),
  (c) => c.appRead({ pane: 1, query: "properties" }),
  (c) => c.appRead({ pane: 1, root: 12, depth: 3 }),
  (c) => c.appLook({ pane: 1 }),
  (c) => c.windows(),
  (c) => c.displays(),
  (c) => c.windowPlace({ window: 41, region: "left" }),
  (c) => c.windowPlace({ window: 41, display: 1, rect: [0, 0, 1200, 800] }),
  (c) => c.windowTile({ windows: [41, 42] }),
  (c) => c.layoutUndo(),
  (c) => c.appOpen({ app: "Notes", region: "right" }),
  (c) => c.appPress({ pane: 1, ref: 3 }),
  (c) => c.appSet({ pane: 1, ref: 5, value: "made-up words" }),
  (c) => c.webClick({ pane: 1, ref: 12 }),
  (c) => c.webType({ pane: 1, ref: 12, text: "made-up words" }),
  (c) => c.webKey({ pane: 1, key: "enter" }),
  (c) => c.webScroll({ pane: 1, dy: 400 }),
  (c) => c.webGo({ pane: 1, url: "https://example.com/" }),
  (c) => c.webOpen({ url: "http://localhost:5174/", profile: "work" }),
  (c) => c.webConsole({ pane: 1 }),
  (c) => c.webNetwork({ pane: 1, pattern: "/api/", limit: 20 }),
  (c) => c.webEval({ pane: 1, expression: "document.title" }),
  (c) => c.webWait({ pane: 1, query: "Saved", gone: true, timeout_ms: 5000 }),
  (c) => c.webWait({ pane: 1, quiet: true, quiet_ms: 800, requests: "/api/" }),
  (c) => c.axOverlay({ refresh: true }),
  (c) => c.sneak(),
  (c) =>
    c.sneakAppTree({
      window: { x: 0, y: 0, w: 400, h: 300 },
      crop: 28,
      content: { x: 60, y: 40, w: 400, h: 272 },
      tree: { role: "AXWindow", children: [{ role: "AXButton", actions: ["AXPress"], frame: { x: 10, y: 40, w: 60, h: 24 } }] },
    }),
  (c) =>
    c.commentFixture({
      windows: [
        { id: 4242, frame: { x: 100, y: 100, w: 800, h: 600 }, app: "Made-up Mail", tree: { role: "AXWindow" } },
      ],
    }),
  (c) => c.commentInput({ input: { at: [150, 210] } }),
  (c) => c.commentInput({ input: { key: "up" } }),
  (c) => c.commentInput({ input: { click: "left" } }),
  (c) => c.calendarCall({ in_call: false }),
  (c) => c.recordStart({ dir: "/tmp/rec" }),
  (c) => c.recordStop(),
  (c) => c.listenEnd({ why: "app_quit" }),
  (c) => c.appFixture({ name: "Mail", user: true }),
  (c) =>
    c.desktopFixture({
      windows: [
        { id: 7, pid: 70, app: "com.example.notes", name: "Notes", frame: { x: 0, y: 0, w: 600, h: 400 }, title: "Made-up", front: false },
      ],
    }),
  (c) => c.axModeFixture({ pane: 1, already: false, filled: true }),
  (c) => c.windowFixture({ pane: 2, size: [900, 700], title: "Meeting" }),
  (c) => c.windowFixtureClose({ window: 800001 }),
  (c) =>
    c.slotWindows({
      look: {
        name: "Meetings",
        running: true,
        windows: [{ pid: 0, window: 700001, title: "Weekly", subrole: "AXStandardWindow", frame: { x: 0, y: 0, w: 900, h: 700 } }],
        displays: [{ x: 0, y: 0, w: 1920, h: 1080 }],
      },
    }),
  (c) => c.slotMake({ pane: 2, slot: { select: { identifier: "zm.meeting.window.main" } } }),
  (c) => c.audioProbeStart(),
  (c) => c.audioProbeStop(),
  (c) => c.windowWidth({ width: 340 }),
  (c) => c.zoomPress(),
  (c) => c.pinch({ x: 400, y: 300, magnification: 0.1, as: "user" }),
  (c) => c.modifierFlags({ changes: [{ at: 0, cmd: true }, { at: 80, cmd: false, others: false, input_at: null }] }),
  (c) => c.optionKey({ down: true }),
  (c) => c.inputMethod({ mark: "に", selected: [1, 1] }),
  (c) => c.displayChange(),
  (c) => c.uiGallery({ on: true }),
  (c) => c.uiGallery({ on: true, page: "dialogs" }),
  (c) =>
    c.displaysSet({
      displays: [
        { uid: "a", frame: [0, 0, 1728, 1117] },
        { uid: "b", frame: [1728, 0, 1920, 1080], scale: 1 },
      ],
      main: "a",
    }),
  (c) => c.calendar({ day: "tomorrow", days: 2 }),
  (c) => c.calendar({ day: "yesterday" }),
  (c) => c.note({ task: 7 }),
  (c) => c.settings(),
  (c) => c.settingsPropose({ key: "opacity", value: 0.8, why: "the city behind your terminals" }),
  (c) =>
    c.decisionFile({
      source: "slack",
      key: "slack:C0MADEUP:1763500000.000100",
      question: "Reply today, or hand it over?",
      options: [{ label: "Draft a reply", act: { draft_reply: { text: "Made-up draft." } } }],
      recommend: 0,
      evidence: [{ kind: "quote", text: "can we flip it?", provenance: { source: "slack", who: "person" } }],
      claims: { person_waits: true },
    }),
  (c) => c.decisionWithdraw({ source: "slack", key: "slack:C0MADEUP:1763500000.000100" }),
  (c) => c.decision({ id: 1763500000000 }),
  (c) => c.weekFocus(),
  (c) =>
    c.focusSet({
      week: "2026-W48",
      areas: [{ name: "Login rewrite", projects: ["atlas"] }, { name: "Hiring" }],
      provenance: { path: "~/notes/weekly/2026-w48.md", lines: [5, 9], quote: "- Login rewrite" },
    }),
  (c) => c.cityFocus({ pane: 3, path: "src", trail: "src/app.rs\nsrc/map.rs" }),
  (c) => c.workspace({ pane: 3 }),
  (c) => c.marks(),
  (c) => c.markAdd({ pane: 1, name: "notes", key: "n" }),
  (c) => c.markGo({ name: "notes", axis: "down" }),
  (c) => c.markRemove({ key: "n" }),
  (c) => c.markRename({ name: "notes", to: "journal" }),
  (c) => c.trace(),
  (c) => c.quit(),
];

/** Not requests: the connection's own methods. */
const NOT_REQUESTS = ["constructor", "disconnect", "send", "over", "snapshot", "waitForReply"];

/** Keeps each line the client sends, and refuses it. */
async function record(): Promise<string[]> {
  const lines: string[] = [];
  const transport: Transport = {
    send: async (line) => {
      lines.push(line);
      return '{"ok":false,"error":"recorded"}';
    },
    close: () => {},
  };
  const client = new Client(transport, async () => transport);
  // Run by a task's agent: its pass would be in the fixture, and committed.
  const pass = process.env.OTTOSPACE_TASK_PASS_FILE;
  delete process.env.OTTOSPACE_TASK_PASS_FILE;
  try {
    for (const call of CALLS) await assert.rejects(call(client), /recorded/);
  } finally {
    if (pass !== undefined) process.env.OTTOSPACE_TASK_PASS_FILE = pass;
  }
  return lines;
}

function command(line: string): string {
  const request: unknown = JSON.parse(line);
  if (typeof request === "object" && request !== null && "cmd" in request && typeof request.cmd === "string") {
    return request.cmd;
  }
  throw new Error(`no cmd in ${line}`);
}

/** `taskAdd` → `task_add`. */
function snake(name: string): string {
  return name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
}

test("the fixture holds what the client sends", async () => {
  const sent = `${(await record()).join("\n")}\n`;
  if (process.env.UPDATE_FIXTURE) writeFileSync(FIXTURE, sent);
  assert.equal(sent, readFileSync(FIXTURE, "utf8"), "run `UPDATE_FIXTURE=1 npm test` and commit requests.jsonl");
});

test("every client method is in the fixture", async () => {
  const methods = Object.getOwnPropertyNames(Client.prototype).filter((name) => !NOT_REQUESTS.includes(name));
  // `key`, `mouse` and `drag` are there twice: plain, and with the fields for tests.
  const sent = [...new Set((await record()).map(command))];
  assert.deepEqual(sent.toSorted(), methods.map(snake).toSorted());
});

test("an agent's pass rides on every request, and finds its task's brief", async () => {
  const lines: string[] = [];
  const transport: Transport = {
    send: async (line) => {
      lines.push(line);
      return '{"ok":false,"error":"recorded"}';
    },
    close: () => {},
  };
  const client = new Client(transport, async () => transport);
  const before = { file: process.env.OTTOSPACE_TASK_PASS_FILE, task: process.env.OTTOSPACE_TASK };
  const pass = "0123456789abcdef0123456789abcdef";
  // The environment names a file; the pass is in it.
  const dir = mkdtempSync(join(tmpdir(), "ottospace-sdk-pass-"));
  const file = join(dir, "pass");
  writeFileSync(file, pass, { mode: 0o600 });
  try {
    process.env.OTTOSPACE_TASK_PASS_FILE = file;
    process.env.OTTOSPACE_TASK = "7";
    await assert.rejects(client.state(), /recorded/);
    // No id: the pass says whose; `$OTTOSPACE_TASK` is not sent for it.
    await assert.rejects(client.taskBrief(), /recorded/);
    await assert.rejects(client.taskBrief({ id: 2 }), /recorded/);
    // Its file gone (the agent ended): a pass never minted, refused as dead, not none.
    rmSync(file);
    await assert.rejects(client.state(), /recorded/);
    delete process.env.OTTOSPACE_TASK_PASS_FILE;
    await assert.rejects(client.state(), /recorded/);
    await assert.rejects(client.taskBrief(), /recorded/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    for (const [name, value] of [["OTTOSPACE_TASK_PASS_FILE", before.file], ["OTTOSPACE_TASK", before.task]] as const) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
  assert.deepEqual(lines.map((line) => JSON.parse(line)), [
    { cmd: "state", pass },
    { cmd: "task_brief", pass },
    { cmd: "task_brief", id: 2, pass },
    { cmd: "state", pass: "0".repeat(32) },
    { cmd: "state" },
    { cmd: "task_brief", id: 7 },
  ]);
});

test("every Request variant in control.rs has a client method", () => {
  const source = readFileSync(CONTROL_RS, "utf8");
  const body = source.slice(source.indexOf("pub enum Request {"), source.indexOf("\n}\n", source.indexOf("pub enum Request {")));
  // Variants sit at one level of indentation: `    TaskAdd {` or `    Leave,`.
  const variants = [...body.matchAll(/^ {4}([A-Z][A-Za-z]*)\b/gm)].map((match) => match[1] ?? "");
  assert.ok(variants.length > 20, `read ${variants.length} variants from control.rs`);
  const methods = Object.getOwnPropertyNames(Client.prototype).filter((name) => !NOT_REQUESTS.includes(name));
  const pascal = (name: string) => name.charAt(0).toUpperCase() + name.slice(1);
  assert.deepEqual(methods.map(pascal).toSorted(), variants.toSorted());
});
