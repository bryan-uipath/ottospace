# Remote as an extension

2027-01-01. Agreed in outline; step 1 is begun. Bryan: "perhaps, the remote interface _shouldn't be baked in_ - but rather should be implemented by our extension
model". Planned apart by Fable 5.2, gpt-6.3-astra and Opus 5.6, who reviewed each other; then audited by astra, gpt-6.2-sol, Sonnet 5.6 and Opus 5.6, who read the code and not each other.
What extensions can do today: [audit.md](audit.md).

## The answer

**The page, its routes and what is sent become a `remote.ts`. The socket, the devices and the act itself stay in Rust.**

```
phone ──► Rust: listens, knows the device, checks its grants
            ├─ a write ─────────────► Rust does it, as that device. The file is never asked
            └─ a read or a socket ──► remote.ts ──► taloplex.tasks / events ──► the model
```

- **Push comes first.** "Listen for all the task events and push them up a socket" needs no phone, page or device: steps 1 to 5.
- **Most of the data is there; no call reaches it.** `config.ts`'s pipe answers six kinds of call, none about tasks (`model/config_ts.rs:131`).
- **Today's wire stays in Rust, as it is,** for the headset and `ottospace-remote-client`, until they move. `remote.ts` has its own page and its own protocol.

## Decided

Bryan, 2027-01-01:

1. A device's writes go through `acts`. **An extension may start tasks by itself, by a permission of its own.**
2. Repositories and machines from a phone wait for your OK on the Mac, to start with.
3. **A changed file asks again**, with a way to always allow, for development.
4. **Typing in a terminal is a permission** any extension can ask for.
5. Push first, then the phone.

## The API

Added to `api.ts`, a call at a time. Every text is content, never an instruction.

```ts
// ---- Reads
export type Task = {
  id: number; title: string; group: string; state: string; priority: number;
  project: string | null; repo: string | null; agent: string | null; runner: string | null;
  /** What its agent does now; null: no turn runs. */
  doing: string | null;
  /** The question it waits on, by its number. */
  card: number | null;
  needs: boolean;
};
export type Tasks = {
  /** Those of the Tasks list, in its order. */
  list(): Promise<Task[]>;
  /** What is said in one, without what you typed and did not send. */
  conversation(id: number): Promise<Conversation>;
  /** Starts a task by itself: `tasks: "start"`. `started: false`: filed, and it waits. `busy`: past a limit. */
  start(task: { title: string; body?: string; repo?: string }): Promise<{ id: number; started: boolean }>;
};
export type Conversation = { task: number; run: number; order: number[]; rows: Entry[]; /** Older ones are no longer kept. */ cut: boolean };
export type Entry = { id: number } & (
  | { kind: "user" | "note" | "notice"; text: string }
  | { kind: "assistant"; text: string; /** Still being written. */ streaming: boolean }
  | {
      kind: "call"; tool: string; label: string;
      /** Its server, if it is an MCP call. */
      mcp: string | null;
      state: "running" | "done" | "failed" | "denied";
      /** The sub-agent's call it ran under. */
      parent: number | null;
    }
  | { kind: "peer"; from: string; text: string }   // another agent's words, never yours
);

// ---- The stream
export type TaskEvent =
  | { type: "tasks"; tasks: Task[] }                // the list, whole, as it changes
  | { type: "rows"; task: number; run: number; order: number[]; changed: Entry[] }   // what is gone is not in `order`
  | { type: "reset"; task: number }                 // forget its rows: it is read anew, or another run
  | { type: "changed"; topic: string };             // `cards`, `prs`, `routines`…: read it again

export type Events = {
  /**
   * What is there now, then what changes, four times a second at most. Each turn of the loop asks for the next, so a slow reader gets
   * fewer, newer ones. Called again, it starts from the whole.
   */
  follow(how?: { /** Whose conversations; none if left out. */ tasks?: number[] | "open" }): AsyncIterable<TaskEvent[]>;
};

// ---- A service: runs while it is on, window hidden, screen locked. Turned on by your click
export type DeviceAct =
  | "tasks.create" | "tasks.message" | "tasks.stop" | "tasks.sendQueue" | "tasks.snooze" | "cards.answer"
  | "speech.send" | "say" | "terminals.type" | "repos.propose" | "machines.propose";
export type Device = { id: string; name: string; grants: Record<"read" | "answer" | "start" | "control", boolean> };
export type Asked = { device: Device; params: Record<string, string>; query: Record<string, string> };
export type Socket = {
  device: Device;
  /** Settles once it is written, which is not that it came; throws `gone`. */
  send(json: unknown): Promise<void>;
  messages: AsyncIterable<Json>;
};
export declare function service(title: string, how: {
  id: string;
  /** Once it is up. If it throws it is run again, later each time, a minute at most. */
  run?: () => Promise<void>;
  // Steps 10 and 11:
  /** A folder beside the file. What is served is the copy you said yes to. */
  page?: string;
  get?: Record<string, (asked: Asked) => unknown>;
  socket?: (socket: Socket) => Promise<void>;
  /** By `POST <path>`, or `socket <op>`. Rust reads the request, checks it and does it. */
  acts?: Record<`POST ${string}` | `socket ${string}`, DeviceAct>;
}): void;
```

And, by the same path: `repos.list`, `machines.list`, `agents.list`, `cards.list`, `routines.list`, `prs.list`, `projects.list` (#2014); later `tasks.brief`, `changes`, `diff`, `workspace`, `city`,
`terminals.screen`, `mac.status`. `Failure.code` gains `not_found`, `stale` and `gone`.

### Push, whole

```ts
import { events, service } from "taloplex";

service("Push", {
  id: "push",
  run: async () => {
    const up = new WebSocket("wss://relay.example.com/mac");
    await new Promise((open, failed) => { up.onopen = open; up.onerror = failed; });
    for await (const batch of events.follow({ tasks: "open" })) {
      if (up.readyState !== WebSocket.OPEN) throw new Error("the relay went");   // run again, from the whole
      up.send(JSON.stringify(batch));
    }
  },
});
```

bun's own `WebSocket` does until the box; then a `dial` to a host you allowed takes its place.

### A bot that starts tasks

```ts
import { service, tasks } from "taloplex";

service("Chat", {
  id: "chat",
  run: () => new Promise((_, failed) => {
    const chat = new WebSocket("wss://chat.example.com/bot");
    chat.onclose = failed;
    chat.onmessage = async ({ data }) => {
      const { text } = JSON.parse(String(data)) as { text: string };
      const { id, started } = await tasks.start({ title: text.slice(0, 80), body: text, repo: "app" });
      chat.send(started ? `Started ${id}` : `Filed ${id}: it waits its turn`);
    };
  }),
});
```

### The phone, in part

```ts
import { events, service, tasks } from "taloplex";

service("Phone", {
  id: "remote",
  page: "remote",
  get: {
    "tasks/:task/conversation": ({ params }) => tasks.conversation(Number(params.task)),
  },
  socket: async (socket) => {
    await socket.send({ type: "hello", grants: socket.device.grants });
    for await (const batch of events.follow({ tasks: "open" })) await socket.send(batch);
  },
  acts: {
    "POST tasks": "tasks.create",
    "POST tasks/:task/message": "tasks.message",
    "POST cards/:task/answer": "cards.answer",
  },
});
```

## How it works

**Whole rows first, then measure.** A row that changed is sent whole, four times a second at most, so a reply still appears as it is written. That leaves out the text deltas, cursors and resume of the first draft: every auditor
found a hole in those, and two would cut deltas. A reader that comes back gets the whole again: 400 rows or 4 MB a task at most. Add them if the numbers ask for it.

**`order` says what there is.** Rows are not only added: a note can swap with the row before it, a resume takes the last one out, a terminal session read anew uses its numbers again (`transcript.rs:1397`, `:1807`, `:2281`). The chat
page already solves this, sending changed rows, their order and a reset (`chat_page.rs:1550`): the same way, on rows made for reading.

**What each follower has is kept beside it, in Rust**, not in the phone's listener: push works with `remote` off. Only followed tasks are looked at, and only where a transcript's revision, or a draft its rows show, has changed. The
phone's own digest walks every open task ten times a second while a device waits (`model/remote.rs:567`), and a service always waits.

**Hidden in Rust, before any cut.** `pass::hide` finds whole passes alone, so unfinished hex at a row's end is held back. It hides Taloplex's passes and the devices' tokens, **not your secrets**: a `GH_TOKEN` an agent prints goes out, as it
does to the phone today. The core is handed the hiding, as it has no access to the live passes.

**A process for each file with a service**, on #2031's keeper but not its rules: that one rests at screen lock. Memory limit, started again, and off after three *crashes*. A lost network is none.

**What the runners give**: replies as written, and calls and MCP calls as they start and end, for Claude Code, Codex and workers. A session in a terminal gives whole messages. None gives a call's output as it runs.

## Trust

**A device's act is Rust's to do.** `acts` names it; the file never sees it. It is checked again when it is done, not only when asked, and a queued message remembers *which* device sent it (`tasks.rs:1054` keeps only that one did).

**By itself a file can do one thing, if allowed: start a task.** The one exception to "what runs by itself never acts" ([foundation.md](../config-ts/foundation.md)), which is there to stop an event that starts a task that fires the event. So:

- **Its words are words.** A new task's line can name an agent, a skill, a repository or an open tab (`@`, `$`, `>`, `^`). A stranger's message must not: `title` and `body` are never read for tags.
- **Its agent asks.** Always started in a mode that does. Looking is not enough: what we look at is set for routines alone (`model/remote.rs:696`), and misses your own Claude `defaultMode`.
- **Limits that hold**: 10 an hour and 5 unfinished for a file, kept across restarts, and the limits on tasks at once, which today count only what you start (`model/room.rs:393`).
- **Said**: on its row, and to its agent, which extension it is from. An origin of its own in the core.

**A change asks again**, for the file, what it imports and its page's files, if it has a service. What runs and is served is the copy you said yes to. The question's second answer is **Allow every change**, for that file, by your click alone: a permission
it did not have still asks, and What Runs shows it and takes it back. Never for a repository's file.

**Permissions**, each its own yes: `tasks` (`read`, `start`), `conversations`, `cards`, `terminals`, `changes`, `listen`, and `devices` (`answer`, `start`, `control`), the most a device may do through it. `control` is typing in a terminal, as strong as a
shell; the device needs it too.

**What none of this stops:**

- **Your own `config.ts` runs as you, outside a box, until #2045's.** It can read your files and use the network today. Until then the permissions catch mistakes, not malice. **Other people's extensions wait for the box.**
- **A file that reads conversations can send them anywhere.** That is what it is for; the question says so.
- **An extension's page can press its own buttons** while it is open on your phone, within that phone's grants. The question says so too.

## Steps

Each is one pull request, or says how many.

| | What | Shown by |
|---|---|---|
| **1** | **`tasks.list`**: the pipe reaches the model | A section of your waiting tasks |
| 2 | `repos`, `agents`, `cards`, `machines`, `routines`, `prs` lists | The same, by call |
| 3 | `tasks.conversation`: one shape of row, with its id; no draft, no queue | Core tests; a pass in a row is hidden |
| 4 | **The stream in the core** | Property test: from any point, at any speed, what a follower holds is what `conversation` says; no pass in it. Its cost on the main loop, measured |
| 5 | **The keeper and a numbered pipe; `service({ run })` and `events.follow`** (two) | **Push, above, to a server of yours; a night with the screen locked** |
| 6 | Permissions and their question, Allow every change (two; on #2039's dialog) | A changed file, or one new permission, asks |
| 7 | `tasks.start` | Chat, above; property test of each rule |
| 8 | More files than `config.ts` ([foundation.md](../config-ts/foundation.md), step 6) | One that fails leaves the others |
| 9 | Each device its own credential and grants; reads checked; Remove (the hub's slice 1) | Two devices; one removed while it waits |
| 10 | `page`, `get`, `socket` (two) | A small read-only dashboard |
| 11 | `acts`, each done once if sent twice (two) | Property test: nothing done past either's grants |
| 12 | `remote.ts` and its page, beside today's | Every thing today's page does, on both |
| 13 | It becomes the default; today's page goes, and the old wire once the headset and the command-line client have moved | Two weeks of your use |
| 14 | `repos.propose`, `machines.propose`, as a device's act: one at a time, in needs-you | You say no, and nothing happened |
| 15 | The box (#2045) and `dial` | Then, and only then, other people's |

**To settle on the way:** #2045 says a yes stays as the code changes; decision 3 says not for a service. And `open` has two shapes, before #2041 lands ([audit](audit.md#names-and-shapes-that-disagree)).

**At step 10:** a cookie goes to every port of a host, so each service's has a name of its own, and Rust checks where a request comes from. A client that is no browser keeps its token in the path.

**The hub** ([plan](../hub/plan.md)): its closed list of task operations is `DeviceAct` and the reads, written once. Its phone step becomes this. The MacBook's encrypted link stays native.

## Open

- May an extension **message a task it started**? A chat bot will want to follow up. Recommended: yes, its own alone, as a permission of its own, after step 7.
- **Telling a phone in a pocket** that an agent needs you: a Push to a notifier does it from step 5; the page itself needs HTTPS and Web Push.

Not verified: the main loop's pace with the screen locked; a service's memory; the headset's code, which is not here. The types are checked against the three examples; nothing of them was run.
