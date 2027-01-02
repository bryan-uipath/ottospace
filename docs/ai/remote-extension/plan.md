# Remote as an extension

2027-01-01. Agreed in outline; step 1 is begun. Bryan: "perhaps, the remote interface _shouldn't be baked in_ - but rather should be implemented by our extension
model". Planned apart by Fable 5.2, gpt-6.3-astra and Opus 5.6, who reviewed each other; then audited by astra, gpt-6.2-sol, Sonnet 5.6 and Opus 5.6, who read the code and not each other.
What extensions can do today: [audit.md](audit.md).

## The answer

**You trust the extension; it decides where it is hosted and who connects.** Bryan, 2027-01-01: "you trust the extension (by approving the permission or implementing it yourself in config.ts), and then you can decide where its
hosted (is it lcoal? cloudflare tunnel, etc) and then an arbitrary client coudl connect to it (phone app, vr headset, etc)".

```
phone, headset, bot ──► remote.ts: listens or dials out, knows its clients, its own protocol
                          └─ taloplex.tasks / cards / terminals / events ──► Rust: is this extension allowed it? ──► the model
```

Rust knows extensions and their permissions, not phones. An earlier draft kept the socket, the devices and their acts in Rust; that is gone.

- **Push comes first.** "Listen for all the task events and push them up a socket" needs no phone, page or device: steps 1 to 6.
- **Most of the data is there; no call reaches it.** `config.ts`'s pipe answers six kinds of call, none about tasks (`model/config_ts.rs:131`).
- **Today's wire stays in Rust, as it is,** for the headset and `ottospace-remote-client`, until they move to `remote.ts`.

## Decided

Bryan, 2027-01-01:

1. **An extension acts by itself, by permission**: it starts tasks, messages any task and answers its questions, which a phone needs to steer.
2. Adding a repository or a machine waits for your OK on the Mac, to start with.
3. **A changed file asks again**, with a way to always allow, for development.
4. **Typing in a terminal is a permission** any extension can ask for. A phone types through the extension, so the extension types.
5. Push first, then the phone.
6. **Hosting and clients are the extension's**: local, a tunnel or a relay; a phone, a headset or a bot.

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
  /** Permission `tasks: "start"`. `started: false`: filed, and it waits. `busy`: past a limit. `repo`: its folder. */
  start(task: { title: string; body?: string; repo?: string; /** A saved agent's name, else a runner's; one there is not is refused. */ agent?: string; project?: string; priority?: number }): Promise<{ id: number; started: boolean }>;
  /** Permission `tasks: "steer"`, as are the two below. Queued if its agent works. */
  message(id: number, text: string): Promise<void>;
  /** Ends its turn. */
  stop(id: number): Promise<void>;
  snooze(id: number, until: number): Promise<void>;
};
export type Cards = {
  /** The questions that wait on you. */
  list(): Promise<Card[]>;
  /** Permission `cards: "answer"`. `run` and `card` as `list` gave them; `stale`: no longer the one asked. */
  answer(answer: { task: number; run: number; card: number; picks: number[][] }): Promise<void>;
};
/** Not one that shows panes to compare: those are answered on the Mac alone, as today. */
export type Card = {
  task: number; run: number; card: number; title: string;
  /** The task it shows under: another, if a member of its asks. */
  host: number;
  questions: { question: string; multi: boolean; options: { label: string; description: string }[] }[];
};
export type Terminals = {
  list(): Promise<{ id: number; title: string; task: number | null }[]>;
  /** Permission `terminals: "read"`. Each line in runs of one look. */
  screen(id: number): Promise<{ lines: { text: string; fg?: string; bg?: string; bold?: boolean }[][]; cursor: [number, number] | null }>;
  /** Permission `terminals: "type"`: as strong as a shell. */
  type(id: number, text: string): Promise<void>;
};
export type Conversation = { task: number; run: number; /** `terminal`: its agent is in one, so you type there, by `terminals.type`. */ mode: "chat" | "terminal"; rows: Entry[]; /** Older ones are no longer kept. */ cut: boolean };
export type Entry = { id: number } & (
  | { kind: "user" | "notice"; text: string }
  | { kind: "assistant"; text: string; /** Still being written. */ streaming: boolean }
  | {
      kind: "call"; tool: string; label: string;
      /** Its server, if it is an MCP call. */
      mcp: string | null;
      state: "running" | "done" | "failed";   // a denial is a notice
      /** The sub-agent's call it ran under. */
      parent: number | null;
    }
  | { kind: "peer"; from: string; text: string }   // another agent's words, never yours
);

// ---- The stream
export type TaskEvent =
  | { type: "list"; list: "tasks"; rows: Task[] }   // and `agents`, `cards`, `prs`, `repos`; later `machines`, `routines`: each whole, as it changes
  | { type: "rows"; task: number; run: number; order: number[]; mode: "chat" | "terminal"; changed: Entry[]; cut: boolean }   // what is gone is not in `order`
  | { type: "gone"; task: number }                  // forget its rows: it is no more, or no longer among those followed

export type Events = {
  /**
   * What is there now, then what changes, four times a second at most. Each turn of the loop asks for the next, so a slow reader gets
   * fewer, newer ones. Called again, it starts from the whole.
   */
  follow(how?: { /** Whose conversations; none if left out. */ tasks?: number[] | "open" }): AsyncIterableIterator<TaskEvent[]>;
};

// ---- A service: runs while it is on, window hidden, screen locked. Turned on by your click
export declare function service(title: string, how: {
  id: string;
  /** Once it is up. If it throws or ends it is run again, later each time, a minute at most: its `follow`s end first. */
  run: () => Promise<void>;
}): void;
```

And, by the same path: `repos.list`, `machines.list`, `agents.list`, `routines.list`, `prs.list`, `projects.list` (#2014); later (step 10) `tasks.queue` and `sendQueued`, `tasks.output` (a call's), `say`, `tasks.brief`, `changes`, `diff`, `workspace`, `city`,
`mac.status`; `repos.propose`, `machines.propose`. `Failure.code` gains `not_found`, `stale` and `gone`.

### Push, whole

```ts
import { events, service } from "taloplex";

service("Push", {
  id: "push",
  run: async () => {
    const up = new WebSocket("wss://relay.example.com/mac");
    const gone = new Promise<never>((_, failed) => { up.onclose = () => failed(new Error("the relay went")); });
    const sent = async () => {
      await new Promise((open) => { up.onopen = open; });
      for await (const batch of events.follow({ tasks: "open" })) {
        // Run again, from the whole.
        if (up.bufferedAmount > 8e6) throw new Error("the relay is too slow");
        up.send(JSON.stringify(batch));
      }
    };
    try { await Promise.race([gone, sent()]); } finally { up.close(); }
  },
});
```

bun's own `WebSocket` does until the box; then a `dial` to a host you allowed, and a `listen`, take its place.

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

### A phone, in part

```ts
import { cards, events, service, tasks, terminals } from "taloplex";

service("Phone", {
  id: "remote",
  run: async () => {
    const secret = process.env.REMOTE_SECRET;
    if (!secret) throw new Error("no REMOTE_SECRET");
    const act: Record<string, (said: any) => Promise<unknown>> = {
      start: ({ title }) => tasks.start({ title }),
      message: ({ task, text }) => tasks.message(task, text),
      answer: (said) => cards.answer(said),
      type: ({ terminal, text }) => terminals.type(terminal, text),
    };
    const follows = new WeakMap<object, AsyncIterableIterator<unknown>>();
    // On this Mac alone: `cloudflared tunnel --url http://127.0.0.1:7900`, or Tailscale, takes it further.
    Bun.serve({
      hostname: "127.0.0.1",
      port: 7900,
      fetch: (asked, server) =>
        asked.headers.get("authorization") === `Bearer ${secret}` && server.upgrade(asked) ? undefined : new Response("no", { status: 401 }),
      websocket: {
        // Each its own follower: it starts from the whole.
        open: async (client) => {
          const latest = events.follow({ tasks: "open" });
          follows.set(client, latest);
          for await (const batch of latest) {
            if (client.getBufferedAmount() > 8e6) return client.close();
            client.send(JSON.stringify(batch));
          }
        },
        // At once: while nothing is new, the loop above waits.
        close: (client) => void follows.get(client)?.return?.(),
        message: async (client, text) => {
          const said = JSON.parse(String(text));
          try { client.send(JSON.stringify({ re: said.re, ok: await act[said.op](said) })); }
          catch (why) { client.send(JSON.stringify({ re: said.re, failed: String(why) })); }
        },
      },
    });
    await new Promise(() => {});   // until it is turned off
  },
});
```

Ours adds what this leaves out: the page, and each client paired by a code with a credential of its own, kept in `store`. Removing one closes its connection and refuses what it asks after; a message Rust already took is still given to its agent, and the removal says so. It is plain TypeScript, to copy.

**An act whose answer was lost is not sent again by itself**: it may have been done. The client says so and reads the task. The same message id sent twice while it runs is done once.

## How it works

**Whole rows first, then measure.** A row that changed is sent whole, four times a second at most, so a reply still appears as it is written. That leaves out the text deltas, cursors and resume of the first draft: every auditor
found a hole in those, and two would cut deltas. A reader that comes back gets the whole again: 400 rows or 4 MB a task at most. Add them if the numbers ask for it.

**`order` says what there is.** Rows are not only added: a note can swap with the row before it, a resume takes the last one out, a terminal session read anew uses its numbers again (`transcript.rs:1397`, `:1807`, `:2281`). The chat
page already solves this, sending changed rows, their order and a reset (`chat_page.rs:1550`): the same way, on rows made for reading. With no reset (`model/follow.rs`): a row is known by its entry's revision, which no other of any record has, so one under a used `id` is sent as a changed row. Nor is a list only said to have changed: a reader could read it between two changes that undo each other, and keep it.

**What each follower has is kept beside it, in Rust**, not in today's listener: push works with `remote` off. Only followed tasks are looked at, and only where a transcript's revision, or a draft its rows show, has changed. The
phone's own digest walks every open task ten times a second while a device waits (`model/remote.rs:567`), and a service always waits.

**Hidden in Rust, before any cut.** `pass::hide` finds whole passes alone, so unfinished hex at a row's end is held back. It hides Taloplex's passes and today's remote token, **not your secrets**: a `GH_TOKEN` an agent prints goes out, as it
does to the phone today. The core is handed the hiding, as it has no access to the live passes. A terminal's screen is hidden as today's is, across its lines and its edge, before it is cut into runs (`terminal.rs:1258`).

**A process for each service** (`model/own_service.rs` its rules, `service.rs` its keeper), not one for a file: run again in the same process, a port or a socket of the run before would still be held. Memory limit, started again, and off after three *crashes*. A lost network is none. The live items' process (#2031) is apart: it rests at screen lock.

**What the runners give**: replies as written, and calls and MCP calls as they start and end, for Claude Code, Codex and workers. A session in a terminal gives whole messages. None gives a call's output as it runs.

## Trust

**The permission is the boundary, and Rust keeps it.** Each call is checked against what you allowed that file, each time. What the file does with it, and for whom, is the file's.

**So whoever an extension lets in can do all it may.** Rust cannot tell your phone from a stranger the extension took for it. The question says so in those words, and a tunnel makes it matter: with `terminals: "type"`, a leaked secret is a shell on
this Mac. Ours gives each client its own credential; someone else's may not.

**Where it is hosted is part of that.** A tunnel or a relay that ends the encryption (Cloudflare's does) reads all that passes, the client's secret too, and could act as it. Tailscale's does not.
Ours signs each message, with a number that only goes up and is kept in `store`, so the secret never crosses and an old message is refused: that stops a relay acting later as your phone, and no more. It still reads what passes, and if it serves the page it can change the page. A relay you do not trust needs encryption end to end and a
client that came another way, an app. Ours has neither to start with, and its setup says so.

**Steering is more than words.** A message directs an agent with its repository, its tools and your logins, and some of what it does asks nobody. So `steer` without `terminals: "type"` still makes commands run; its question says so.

**"What runs by itself never acts"** ([foundation.md](../config-ts/foundation.md)) becomes "acts only as you allowed". The rule is there to stop an event that starts a task that fires the event, and a stranger's words that become orders. So:

- **Words are words.** A new task's line, or a message, can name an agent, a skill, a repository or an open tab (`@`, `$`, `>`, `^`). From an extension none is read for tags.
- **A task it starts asks.** Always started in a mode that does. Looking is not enough: what we look at is set for routines alone (`model/remote.rs:696`), and misses your own Claude `defaultMode`. To start one that does not ask, or to message one, is a permission apart (`tasks: "unasked"`), by the mode it is really in: as it starts, as it resumes, and as a queued message is given to it.
- **Limits on starting**: 10 an hour and 5 unfinished for a file, yours to raise, kept across restarts, and the limits on tasks at once: today all count, but only your own starts wait for room (`model/room.rs:393`). A message that wakes an idle agent is a start here.
- **Said**: on the task's row, by a message, and to its agent, which extension it is from. An origin of its own in the core (`Origin::Extension`); a queued message remembers it.

**A change asks again**, for the file and what it imports, if it has a service. What runs is the copy you said yes to. The question's second answer is **Allow every change**, for that file, by your click alone: a permission
it did not have still asks, and What Runs shows it and takes it back. Never for a repository's file.

**Permissions**, in `uses` ([permissions.md](../permissions.md)), each its own yes. Every call and topic has one; a call with none is refused:

| | |
|---|---|
| `tasks` | `read`: `list`, `brief`, and the lists of repositories, agents, machines, routines, projects and pull requests. `start`. `steer`: `message`, `stop`, `snooze`, the queue. `unasked`. |
| `say` | To have words, or a recording, read: it runs no tool and gives back what it would do. Each act is then a call, with its own permission and limits. It is told of your tasks, projects, repositories and agents only with `tasks: read`, and of a conversation only with `conversations` |
| `conversations` | `read`: `conversation`, `output`, and their events |
| `cards`, `terminals` | `read`, and `answer` or `type` |
| `changes` | `read`: `changes`, `diff`, `workspace` (its panes by name; a screen is `terminals`' alone), `city` |
| `repos`, `machines` | `propose` |
| `mac` | `read`: `mac.status` |
| `alone` | To run as a service at all |
| `listen`, `network` | With the box: a port of this Mac's; a host to dial |

**What none of this stops:**

- **Your own `config.ts` runs as you, outside a box, until #2045's.** It can read your files and use the network today. Until then the permissions catch mistakes, not malice. **Other people's extensions wait for the box.**
- **A file that reads conversations can send them anywhere.** That is what it is for; the question says so.

## Steps

Each is one pull request, or says how many.

| | What | Shown by |
|---|---|---|
| **1** | **`tasks.list`**: the pipe reaches the model | A section of your waiting tasks |
| 2 | `repos`, `agents`, `cards`, `machines`, `routines`, `prs` lists | The same, by call |
| 3 | **Permissions**, checked at each call; their question; a changed file; Allow every change (two; on #2039's dialog) | A changed file, or one new permission, asks; a call with no yes is refused |
| 4 | `tasks.conversation`: one shape of row, with its id; no draft, no queue | Core tests; a pass in a row is hidden |
| 5 | **The stream in the core** | Property test: from any point, through a cut, a reset and a return, at any speed, what a follower holds is what `conversation` says; no pass in it. Its cost on the main loop, measured |
| 6 | **The keeper and `service({ run })`; then a numbered pipe and `events.follow`** (two; built, the yes the file's until 3) | **Push, above, to a server of yours; a night with the screen locked** |
| 7 | `tasks.start`, `Origin::Extension` | Chat, above; property test of each rule |
| 8 | `tasks.message`, `stop`, `snooze`; `cards.answer` (two) | The same property test; a stale answer does nothing |
| 9 | `terminals.list`, `screen`, `type` | Without the permission, nothing typed |
| 10 | **What today's page has and nothing above gives** (three): messages that wait, and send now; a call's output; `say` and speech; `tasks.brief`, `changes`, `diff`, `workspace`, `city`, `mac.status` | A list of the page's requests, each with its call; none left |
| 11 | More files than `config.ts` ([foundation.md](../config-ts/foundation.md), step 6) | One that fails leaves the others |
| 12 | **`remote.ts`: hosting, pairing, its page**, beside today's (two) | Every thing today's page does, on both; one client removed while it waits |
| 13 | It becomes the default; today's page goes, and the old wire once the headset and the command-line client have moved | Two weeks of your use |
| 14 | `repos.propose`, `machines.propose`: one at a time, in needs-you | You say no, and nothing happened |
| 15 | The box (#2045), `listen` and `dial` | Then, and only then, other people's |

Steps 1 and 2 are for the `config.ts` you turned on, which runs as you already, as `skills.list` is.

**One exception to [permissions.md](../permissions.md)**, which has a yes stay as the code changes: a file with a service asks again (decision 3), and step 3 writes it there.

**To settle on the way:** `open` has two shapes, before #2041 lands ([audit](audit.md#names-and-shapes-that-disagree)).

**The hub** ([plan](../hub/plan.md)): its phone step, and its credential for each device, become `remote.ts`'s. The MacBook's encrypted link stays native.

## Open

- **Telling a phone in a pocket** that an agent needs you: a Push to a notifier does it from step 6; the page itself needs HTTPS and Web Push.

Not verified: the main loop's pace with the screen locked; a service's memory; the headset's code, which is not here. The types are checked against the three examples; nothing of them was run.
