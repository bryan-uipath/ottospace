#!/usr/bin/env python3
# A made-up agent for `call-in-task.jsonl`: speaks either CLI's structured mode, says scripted lines. No model runs.
import json, os, shutil, socket, sys, time
codex = os.path.basename(sys.argv[1]) == "codex"
root, cwd = sys.argv[2], os.getcwd()
who = next((w for w in ("astra", "fable", "opus") if cwd.endswith("-" + w)), "host")
model = {"astra": "gpt-6.3-astra", "fable": "claude-fable-5-2"}.get(who, "claude-opus-5-6")
rec = f"{root}/record"; os.makedirs(rec, exist_ok=True)
if who == "host": open(f"{rec}/cwd", "w").write(cwd + "\n")
DOC = "docs/offline-drafts.md"
READ = ("Read", {"file_path": f"{cwd}/{DOC}"})
HOST = [
 [1.2, "I'll read how drafts are saved today, then write it up.", 1, ("Grep", {"pattern": "saveDraft", "path": cwd}), 1.2,
  ("Write", {"file_path": f"{cwd}/{DOC}", "content": open(f"{root}/story/v1.md").read()}), "v1.md", 1,
  "The proposal is in `docs/offline-drafts.md`: save drafts on the device, send them once back online, last write wins.", 0],
 [1.6, "All three read it on their own. **Nothing is changed yet.**\n\n| | Suggested edit | Raised by |\n|---|---|---|\n| **1** | Keep both versions on a conflict, not last write wins | astra, fable |\n| **2** | IndexedDB, not `localStorage` (5 MB cap) | astra |\n| **3** | A key per draft, so a retry never sends twice | opus |\n| **4** | Roll out behind a flag | opus |\n\nI'd adopt 1, 2 and 3. 4 is your call. Which should I take?", 0],
 [1.6, "**All three would ship it.** Their first-round points are resolved.\n\n| | Left over | Raised by |\n|---|---|---|\n| **5** | Say when an unsent draft expires: 30 days | opus |\n\nWant me to add that line?", 0],
]
REVIEW = {
 "astra": [[3, "**Two changes before this ships.**\n\n- Last write wins drops edits from a second device. Keep both versions and ask.\n- `localStorage` stops at 5 MB. Use IndexedDB.", 0],
           [3, "**Ship it.** Both of my points are resolved, and I found no new ones.", 0]],
 "fable": [[5, "**One change.** Step 3 can silently lose someone's writing, the very problem this sets out to fix. Keep both versions.", 0],
           [4.4, "**Ship it.** Nobody loses writing now.", 0]],
 "opus": [[6.6, "**Two changes.**\n\n- A retry after a timeout can send the same draft twice. Give each draft a key.\n- Put it behind a flag for the first week.", 0],
          [5.8, "**Ship it, with one line added.** Say when an unsent draft expires. I'd pick 30 days.", 0]],
}
# The handoff its agent is asked for before a round: saved over the socket by its pass, as the real one's tool does.
def handoff():
    say = {"cmd": "task_handoff", "pass": open(os.environ["OTTOSPACE_TASK_PASS_FILE"]).read().strip(),
           "summary": "The proposal is written; nothing else changed.", "files": [DOC]}
    with socket.socket(socket.AF_UNIX) as s:
        s.connect(os.environ["OTTOSPACE_SOCKET"]); s.sendall((json.dumps(say) + "\n").encode()); s.makefile().readline()
    return [1.5, "Handoff saved.", 0]
def out(o): print(json.dumps(o), flush=True)
def lines(steps):
    n = 0
    for s in steps:
        if isinstance(s, (int, float)): time.sleep(s)
        elif isinstance(s, str) and s.endswith(".md") and " " not in s:
            os.makedirs(f"{cwd}/docs", exist_ok=True); shutil.copy(f"{root}/story/{s}", f"{cwd}/{DOC}")
        else: yield s
sid = "8f14e45f-ceea-467f-a8d3-0242ac13" + {"host": "0001", "astra": "0002", "fable": "0003", "opus": "0004"}[who]
turns = 0
def script(asked):
    global turns
    if who == "host":
        if "task_handoff" in asked: return handoff()
        turns += 1; return HOST[min(turns, len(HOST)) - 1]
    p = f"{rec}/{who}"; n = int(open(p).read()) if os.path.exists(p) else 0
    open(p, "w").write(str(n + 1)); return [1.5, READ] + REVIEW[who][min(n, 1)]
def claude(line):
    d = json.loads(line)
    if d.get("type") == "control_request":
        return out({"type": "control_response", "response": {"subtype": "success", "request_id": d["request_id"], "response": {}}})
    if d.get("type") != "user": return
    out({"type": "system", "subtype": "init", "model": model, "permissionMode": "auto", "session_id": sid})
    msg = lambda c: {"type": "assistant", "parent_tool_use_id": None, "session_id": sid, "message": {"content": [c]}}
    last = ""
    for i, s in enumerate(lines(script(line))):
        if isinstance(s, str): last = s; out(msg({"type": "text", "text": s}))
        else:
            t = f"toolu_{turns}_{i}"; out(msg({"type": "tool_use", "id": t, "name": s[0], "input": s[1]})); time.sleep(.7)
            out({"type": "user", "parent_tool_use_id": None, "message": {"content": [{"type": "tool_result", "tool_use_id": t, "content": "ok", "is_error": False}]}})
    out({"type": "result", "subtype": "success", "is_error": False, "result": last, "session_id": sid, "usage": {"input_tokens": 9000, "output_tokens": 400}})
def codexed(line):
    d = json.loads(line); m, i = d.get("method"), d.get("id")
    th = "019a2b3c-4d5e-7f60-8a9b-0c1d2e3f4a5b"
    if m == "initialize": out({"id": i, "result": {"userAgent": "fake/0.179.0"}})
    elif m == "thread/start":
        out({"id": i, "result": {"thread": {"id": th, "cwd": cwd, "status": "idle", "turns": []}, "model": model, "modelProvider": "openai", "cwd": cwd, "approvalPolicy": "on-request", "approvalsReviewer": "user", "sandbox": {"type": "workspaceWrite"}}})
        out({"method": "thread/started", "params": {"thread": {"id": th}}})
    elif m == "turn/start":
        turn = {"id": "turn-1", "status": "inProgress", "items": []}
        out({"id": i, "result": {"turn": turn}}); out({"method": "turn/started", "params": {"threadId": th, "turn": turn}})
        for k, s in enumerate(lines(script(line))):
            now = int(time.time() * 1000); base = {"threadId": th, "turnId": "turn-1"}
            if isinstance(s, str): item = {"type": "agentMessage", "id": f"i{k}", "text": s}; first = {**item, "text": ""}
            else:
                item = {"type": "commandExecution", "id": f"i{k}", "command": f"cat {DOC}", "commandActions": [], "cwd": cwd, "status": "completed", "exitCode": 0, "aggregatedOutput": "ok"}
                first = {**item, "status": "inProgress"}; first.pop("exitCode"); first.pop("aggregatedOutput")
            out({"method": "item/started", "params": {**base, "startedAtMs": now, "item": first}}); time.sleep(.5)
            out({"method": "item/completed", "params": {**base, "completedAtMs": now + 500, "item": item}})
        out({"method": "turn/completed", "params": {"threadId": th, "turn": {"id": "turn-1", "status": "completed", "items": []}}})
    elif i is not None and m: out({"id": i, "result": {}})
for line in sys.stdin:
    if line.strip(): (codexed if codex else claude)(line)
