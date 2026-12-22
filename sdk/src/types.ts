// The shapes on the control socket, as the Rust code writes them. Sources:
// `crates/ottospace/src/control.rs` (requests), `snapshot` in `crates/ottospace/src/main.rs`
// (the reply), `crates/ottospace-core/src/{model,tasks,repos,layout,ax}.rs` (what is in it).
// Field names are the wire's own (snake_case), so a request object is what is sent.

/** A native conversation in the state: no text, only its shape. */
export interface NativeChat {
  view: "native" | "terminal";
  /** Its structured process runs now. */
  native: boolean;
  transcript: {
    /** Each entry by kind: `user` (bytes; in a test run `images`, how many it carries, and `images_read`, how many are drawn), `assistant` (bytes, streaming), `tool` (tool, label, state, sub, `diff`: an edit's card by counts, `{changes, more_files, added, removed, lines, more}`, else null, `summary`: what its row shows, `{kind: command|path|pattern|host|query|subtask|argument, lines, note}`, else null, `took_ms`: how long it took once ended, null while it runs or unknown, `expanded`: the user opened it, and in a test run a `task_evidence` call's `proof`, `{n, place, row}`: its piece, where it is on the brief, null before a check, and its item's id), `note` (`note`: `subtask`, `ended` with `status`, `notification`, or `answered` with `answered` and `of`: a question card sent; `bytes`), `auto_denied`, `notice` (incl. `denied_by` with `tool` and `by`, `model_fallback` with `from` and `to`). */
    entries: ({ kind: string } & Record<string, unknown>)[];
    /** Runs of two or more calls drawn as one row: its first entry (`at`), how many entries and calls, of those how many run and failed, `took_ms`: its first call's start to its last's end (null while one runs or a time is unknown), and `expanded`: the user opened it. Never its title. */
    groups: { at: number; entries: number; calls: number; running: number; failed: number; took_ms: number | null; expanded: boolean }[];
    /** Entries no longer kept here; the session's file has them. */
    dropped: number;
    /** Permission requests waiting, the first shown. `ask`: a question card's shape (the agent asks the user: each question's option count, `multi`, the rows `picked` by index, `options` being "Other…", and `answered`; the `cursor` as [tab, row], the tab `questions.length` being Review; `tabs`: each question and Review, 0 with one question), else null; in a test run the first's `proof`, a task decision's tiles `{n, before, old, gone}`. Never a word of it. */
    cards: {
      tool: string;
      label: string;
      cut: boolean;
      expanded: boolean;
      len: number;
      ask: {
        questions: { options: number; multi: boolean; picked: number[]; answered: boolean }[];
        cursor: [number, number];
        tabs: number;
      } | null;
    }[];
    /** A turn runs: the label of the call it waits on, else empty. */
    turn: string | null;
    model: string | null;
    /** The CLI's permission mode: the user's own. */
    mode: string | null;
    session: string | null;
    context: number | null;
    window: number | null;
    live: boolean;
    /** Read-only, from a session another terminal runs. */
    watched: boolean;
    /** Lines from the agent no rule reads: a count, never what they said. */
    not_understood: number;
  };
  /** Each reply's blocks by kind, and its links that open. */
  replies: { blocks: Record<string, number>; links: { web: number; file: number } }[];
  draft_chars: number;
  /** Messages queued while the agent works: how many, never their words. */
  queued: number;
  /** Images pasted for the message being written: how many, never their names. */
  images: number;
  /** The user stopped the turn: the queue waits for their ↵. */
  held: boolean;
  /** The user's editor has the draft (⌃G): the composer takes no typing. */
  editing: boolean;
  /** The draft is the message of a Deny. */
  deny: boolean;
  /** Scrolled up: new text does not pull the view down. */
  away: boolean;
  /** The ended agent left stderr to show (never in the state), and whether it is shown. */
  details: boolean;
  details_open: boolean;
  /** The kinds of the lines not understood are shown. */
  unread_open: boolean;
  dial: AgentDial;
  /** The working line while a turn runs, else null. */
  working: ChatWorking | null;
  /** The summary row under a task's transcript while it needs you for a reply (`task_summaries`), else null. Never its words. */
  summary: ChatSummary | null;
  /** The task's handoff card (`task_handoff`), else null. Never its words. */
  handoff: ChatHandoff | null;
  /** The user's selection in the transcript, never its text. */
  selection: ChatSelection;
  btw: Btw;
  /** How many of the first message's words are tag pills (`$skill`, `@agent`, `#project`, `>repo`, a priority). */
  asked_tags: number;
  /** What ottospace added to the agent's run beside the user's words (its context dot): kinds and counts, never the words or paths. */
  context: { items: number; via: "server" | "system_prompt" | "nowhere"; tools: number; briefed: boolean; folder: boolean; open: boolean } | null;
}

/** The working line: the verb it shows (null: it shows the call the turn waits on), whether it sweeps (not under Reduce Motion, nor while the agent waits on the user), and the turn's output tokens (null until a count comes). */
export interface ChatWorking {
  verb: string | null;
  shimmer: boolean;
  tokens: number | null;
}

/** A handoff card: whose runner saved it, how many it replaced, whether the user opened it. */
export interface ChatHandoff {
  runner: string | null;
  replaced: number;
  open: boolean;
  /** Who its Continue hands the task to ("Codex"); null: none offered. */
  next: string | null;
}

/** The summary row: on its way, read, or none coming (a failed answer); its checked links' kinds. */
export interface ChatSummary {
  state: "pending" | "ready" | "failed";
  artifacts: ("pr" | "issue" | "ticket" | "url")[];
  /** The user opened it over the transcript. */
  open: boolean;
  /** How many of its links are checked, on the hosts the settings allow now: drawn as links. */
  links: number;
  /** Its suggested reply while the composer is empty (`suggested_reply`), else null. Never its words. */
  suggestion: ChatSuggestion | null;
  /** The agent's proof drawn on it (`task_evidence`), once checked; null with none. Never its words. */
  shelf: ProofShelf | null;
}

/** A brief's proof shelf: its tiles (a failing run first; a pair's after, `before` its before), its snippet, the stale count. */
export interface ProofShelf {
  tiles: { n: number; before: number | null; kind: EvidenceKind; failing: boolean }[];
  snippet: number | null;
  stale: number;
}

/** Ghost text ⇥ takes, or chips ⌥1–3 take: how many, and which is recommended. */
export type ChatSuggestion = { kind: "reply" } | { kind: "choices"; count: number; recommended: number | null };

/** How much of a transcript is selected, whether it has ⌘A and ⌘C, and each selectable text's key and rect. */
export interface ChatSelection {
  extent: { rows: number; chars: number } | null;
  keys: boolean;
  /** Test runs only; null outside one. */
  texts: [string, Rect][] | null;
}

/** A conversation's btw: side questions to its running agent, beside the conversation. Counts only, never a question or an answer. Only the user opens, asks, uses or closes one. */
export interface Btw {
  /** Its runner takes side questions and its agent runs here (never Codex yet). */
  offered: boolean;
  /** Its column shows. */
  open: boolean;
  /** Its input has the drawer's keyboard. */
  keys: boolean;
  asked: number;
  answered: number;
  /** Answers the CLI wrote itself (an API error). */
  synthetic: number;
  failed: number;
  /** A question waits for its answer: one at a time. */
  waiting: boolean;
}

/** Where an agent's work goes: `other` is any other tool ("Tools"). */
export type Station =
  | "you"
  | "model"
  | "memory"
  | "files"
  | "shell"
  | "network"
  | "mcp"
  | "apps"
  | "agents"
  | "skills"
  | "hooks"
  | "other";

/** The chip at the end of the tab row (the top row, for a space of one tab) while the conversation is closed. Only the user's click on it opens the conversation. */
export interface AgentChip {
  task: Subject;
  /** Its space's place on the top row, or null: Home's, off the row. */
  space: number | null;
  /** As the dial's `pulse`; `needs_you` also while the agent waits and its task is under Needs you. */
  state: AgentDial["pulse"];
  /** `Working · cargo test`, `Needs you · git push`, `Idle`, `Ended`, `Failed`. After the dot: the agent's label, untrusted. */
  line: string;
  /** Where it was drawn; null before its first frame. */
  rect: Rect | null;
  /** Short of room for the line: the badge alone. */
  short: boolean;
}

/** A conversation's dial: structure and counts, never a command, path or label. */
export interface AgentDial {
  pulse: "running" | "needs_you" | "idle" | "ended" | "error";
  /** Every station, clockwise from the top: uses, failures (`failing`: since the user's last message), lit now, how many run there now. */
  stations: { station: Station; calls: number; failed: number; failing: number; lit: boolean; running: number }[];
  /** The context used, 0 to 1. */
  context: number | null;
  level: "calm" | "amber" | "red";
  /** A call failed since the user's last message: the red dot. */
  failed: boolean;
  lit: boolean;
  /** False for a watched session: it steps a message at a time, with no clocks. */
  timed: boolean;
  /** Shown as the header's marker, by the user's choice or because its agent ended. */
  collapsed: boolean;
  /** Sub-agent faces under the header's picture (at most 3, only while one runs), and how many more. */
  faces: number;
  faces_more: number;
  /** How deep the drawer shows: 0 the agent, 1 a sub-agent's own calls, 2 one of its sub-agents'. */
  drilled: number;
  /** The list of the shown level's sub-agents ("+n") is open. */
  switcher: boolean;
}

export type PaneId = number;
export type TaskId = number;
/** Whose a conversation is: a task's id, or a session no task owns, by its runner and id. */
export type Subject = TaskId | { runner: string; id: string };

/** What the drawer says of its agent apart from the title (`drawer.line`). */
export interface AgentLine {
  foot: string | null;
  bypass: boolean;
  folder: string | null;
  facts: [string, string][];
}

export type Axis = "right" | "down";
export type Dir = "left" | "right" | "up" | "down";
export type Section = "tasks" | "repos" | "marks" | "calendar" | "projects" | "agents" | "routines" | "skills" | "changes" | "history" | "machines";
/** A feature flag (`features` in `settings.json`). Off, its requests answer "feature off: <name>". */
export type Feature =
  | "side_questions"
  | "whisper"
  | "editor"
  | "workers"
  | "change_dots"
  | "warm_target"
  | "session_send";
/** Pane kinds `split` may create. App panes come from `open_app`. */
export type SplitKind = "terminal" | "empty";
/** The clone dialog and the clone on its way, in a test run. */
export interface CloneDrawn {
  dialog: { rows: string[]; selected: number; destination: string | null; said: string | null } | null;
  job: { repo: string; dest: string; line: string; cancelled: boolean } | null;
}
/** The cookie import's dialog in counts, in a test run: never a site or a profile's name. */
export interface CookieImportDrawn {
  stage: "listing" | "picking" | "reading" | "writing";
  sources: number;
  source: number;
  sites: number;
  /** Sites the filter shows. */
  shown: number;
  ticked: number;
  said: string | null;
}
/** Who has the keyboard. */
export type Mode =
  | "normal"
  | "app"
  | "pick"
  | "palette"
  | "clone"
  | "inspect"
  | "visual"
  | "list"
  | "compose"
  | "sneak"
  | "confirm"
  | "mark"
  | "annotate"
  | "talk";

export type TaskState =
  | "captured"
  | "triaged"
  | "running"
  | "needs_you"
  | "review"
  | "stale"
  | "parked"
  | "done"
  | "cleaned";
/** A heading of the inbox, in the order shown. */
export type Group = "needs_you" | "running" | "captured" | "on_hold" | "done";
/** Where the keyboard is (the reply's `focus`). */
export type Focus =
  | { pane: PaneId }
  | { list: number }
  | { rail: Section }
  /** The left rail's …, its tools folded in a short window. */
  | "rail_more"
  | { drawer_rail: RailItem }
  | "drawer"
  | "inspector"
  | "nothing";

/** The rail cell that has the keyboard (in list mode): a section, the left rail's … (its tools folded), or an item of the drawer's rail. */
export type RailFocus = { left: Section } | "more" | { right: RailItem };

/** An item of the drawer's rail: the transcript (idle or on), or a task. */
export type RailItem = { kind: "transcript" } | { kind: "task"; id: TaskId };

/** The drawer rail's parts: this workspace's tasks on top, what every workspace shows below. */
export type RailSection = "workspace" | "everywhere";

/** A heading of the Tasks section, in the order drawn. `open`: tasks with tabs open that do not need the user. */
export type Heading =
  | "needs_you"
  | "running"
  | "later"
  | "done_today"
  | "done"
  | "dispatcher"
  | "sessions";

/** How the Tasks section groups its tasks. */
export type TasksView = "state" | "project";

/** Which sessions Elsewhere lists: since the local day began, 7 (the default) or 30 days back, or all. */
export type SessionsRange = "today" | "week" | "month" | "all";

/** Tokens of one model, summed. `input` counts every prompt token, cached or not. */
export interface Tokens {
  /** In short: `opus-5.5`, `gpt-6-astra`. */
  model: string;
  /** A sub-agent's requests. */
  sub: boolean;
  input: number;
  output: number;
  cached: number;
}

/** What one session of a task's agent did, as last read. Times in milliseconds. */
export interface Work {
  runner: string;
  session: string;
  /** Time at work (`ms`), the last activity counted, and the day counted for (`day`, its start) with its time. */
  clock: { ms: number; last: number | null; day: number; day_ms: number };
  tokens: Tokens[];
  /** Tokens in the context window after the main loop's last request, and the window. */
  context: number | null;
  window: number | null;
}
/** A program that runs agent sessions. */
export type SessionRunner = "claude" | "codex";

export type PaneKind =
  | { type: "empty" }
  | { type: "terminal" }
  /** `window`: the window-server id of the hosted window. `bundle`, `name`: whose it is. */
  | { type: "app"; window: number; title: string; bundle?: string; name: string }
  /** A slot that waits for a window of this app. Where it is: `slots`. */
  | { type: "slot"; name: string; bundle?: string }
  /** A file, read only (`open_file`). Its view: `state.viewers`. */
  | { type: "file"; path: string }
  /** A checkout's tree (`File Explorer`): its shape is `state.explorers`. */
  | { type: "explorer"; root: string }
  /** A checkout's change from its base, as a list: its shape is `state.reviews`. */
  | { type: "review"; root: string }
  /** The Decisions workspace's card. What it shows: `state.decisions`. */
  | { type: "decision" }
  /** A web page, read-only. Never its URL. */
  | { type: "web" }
  /** Web pane `of`'s DevTools: the user's ⌥⌘I. */
  | { type: "web_tools"; of: number }
  /** The accessibility inspector on pane `of` (tabs in panes): its rows are `state.inspector`'s. */
  | { type: "inspector"; of: number }
  /** The code city of its tab's checkout (the palette's Code City). */
  | { type: "city" }
  /** A conversation in its pane (tabs in panes): a task's, or a session's no task owns. */
  | { type: "conversation"; subject: Subject }
  /** A page of ottospace's own: a routine run's HTML report, by its task, or an HTML file opened (`open_file`). */
  | { type: "page"; page: { source: "report"; task: number } | { source: "file"; path: string } };

/** What the viewer read of its file: never its text. */
export type ViewerRead =
  | { status: "reading" }
  | { status: "shown"; lines: number }
  /** A picture decoded and drawn: its size in pixels, its frames (one unless it plays), its file's bytes. */
  | { status: "picture"; width: number; height: number; frames: number; bytes: number }
  /** A picture past the viewer's cap of decoded pixels (every frame together): not decoded. */
  | { status: "too_many_pixels"; width: number; height: number; frames: number }
  /** A picture its decoder could not read. */
  | { status: "broken" }
  | { status: "missing" }
  | { status: "too_large"; bytes: number }
  | { status: "not_file" }
  | { status: "binary" }
  | { status: "unreadable" }
  /** A diff view's change since the last commit: its rows, the row each hunk starts at, lines added and removed, cut past its cap. */
  | { status: "diff"; rows: number; hunks: number[]; added: number; removed: number; cut: boolean }
  /** A diff view of a file with no change since the last commit (or none git could read). */
  | { status: "no_change" };

/** A file viewer's view, by pane id. */
export interface Viewer {
  shows: "markdown" | "code" | "text" | "image";
  read: ViewerRead;
  /** The first line on show, from 0 (a markdown file's: a row of text's height). */
  top: number;
  /** The last place `top` may be, once laid out. */
  most: number | null;
  /** Lines on show. */
  page: number;
  /** A count or `g` typed, waiting for its move. */
  pending: string | null;
  /** The pane that opened it to be reused: its next file goes here. */
  opener?: PaneId;
  /** The lines it was opened at (`open_file`'s `line`, `last`), from 1, drawn marked. */
  marked?: { first: number; last: number };
  /** A picture's zoom, in points a pixel; null: fitted to the pane. */
  zoom: number | null;
  /** How far a zoomed picture is moved from centred, in points. */
  pan: [number, number];
  /** An animation plays or stands on its first frame; null: as Reduce Motion says. */
  playing: boolean | null;
  /** Shows the file's change since the last commit, not the file (`review`): `top` is a row. */
  diff: boolean;
  /** Rows picked to comment on (`V`, `diff_comments`): where it started and where its cursor is, from 0. */
  select?: [number, number];
  /** A routine's viewer (`routines`): its file and its notes, a tab each; `memory`, the notes' on show. */
  routine?: { name: string; file: string; notes: string; memory: boolean };
  /** The editor's caret (`editor`, code and text): its byte in the file's text. */
  cursor?: number;
  /** The editor's selection, while not empty: `[anchor, head]`, bytes. */
  selection?: [number, number];
  /** Unsaved changes (`editor`). */
  dirty?: boolean;
  /** The file changed on disk under unsaved changes (`editor`): the foot asks. */
  conflict?: "changed" | "displaced";
}

/** A comment on a viewer's rows (`diff_comments`), its workspace's. Never its words or file. */
export interface DiffComment {
  id: number;
  /** On a diff's rows, or a file's lines. */
  diff: boolean;
  /** Its first and last row, from 0. */
  rows: [number, number];
  /** Its quoted rows are no longer in the file: drawn on none, sent marked outdated. */
  outdated: boolean;
}

/** The tray's × a moment ago: Undo brings `count` comments back until `until` (ms). */
export interface CommentsDiscarded {
  count: number;
  until: number;
}

/** An explorer pane's shape: its rows, the row selected, folders open and being read, rows git marks. */
export interface ExplorerShape {
  rows: number;
  selected: number | null;
  open: number;
  reading: number;
  marked: number;
  show_ignored: boolean;
  /** A test run's only (`OTTOSPACE_E2E`): each row's path from the root. */
  paths: string[] | null;
}

/** A review list's row: a folder's heading, a file of the change, or the generated files' fold. */
export type ReviewRow =
  | { row: "folder" }
  | { row: "generated"; count: number; open: boolean }
  | {
      row: "file";
      status: ChangeStatus;
      added: number;
      removed: number;
      binary: boolean;
      /** A test placed by its code, out of its own folder (or a generated file): its path drawn whole. */
      away: boolean;
      /** Its diff was opened from the list: ticked. */
      read: boolean;
      /** A test run's only (`OTTOSPACE_E2E`): its path from the checkout's top. */
      path: string | null;
    };

/** A review list's shape: never a path outside a test run, nor its base's name. */
export interface ReviewShape {
  status: "reading" | "read" | "no_base" | "unread" | "unlisted";
  /** Where its base came from, once read: its pull request's, or the default branch's. */
  base: "pr" | "default" | null;
  files: number;
  rows: ReviewRow[];
  selected: number | null;
  /** Files ticked. */
  read: number;
}

/** A file viewer as drawn, by pane id: never its text. */
export interface ViewerDrawn {
  body: "markdown" | "lines" | "image" | "diff" | null;
  /** A markdown file's blocks by kind, and its links that open. */
  shape?: { blocks: Record<string, number>; links: { web: number; file: number } };
  lines?: number;
  /** The grammar that coloured a code file's lines, or null: its extension's lexer, or plain. */
  syntax?:
    | "rust"
    | "typescript"
    | "tsx"
    | "javascript"
    | "json"
    | "toml"
    | "python"
    | "bash"
    | "go"
    | "c"
    | "cpp"
    | "java"
    | "csharp"
    | "ruby"
    | "html"
    | "css"
    | "yaml"
    | "sql"
    | "php"
    | "lua"
    | "make"
    | "xml"
    | "markdown"
    | null;
  /** A test run's: where the first marked line is drawn, while it shows. */
  marked_rect?: Rect | null;
  /** A test run's (null otherwise): each coloured run of the lines on show, and what coloured it. */
  styled?: ViewerSpan[] | null;
  /** A test run's, with the editor's caret (`editor`): where the caret is drawn (null while the viewer has no keyboard), and its lines. */
  caret_rect?: Rect | null;
  lines_rect?: Rect;
  /** A test run's (`editor`, `diff_comments`): the gutter's + on the caret's line. */
  plus_rect?: Rect | null;
  /** A test run's (`editor`): the conflict foot's buttons, while it shows. */
  conflict_rects?: { mine: Rect | null; theirs: Rect | null; diff: Rect | null } | null;
  /** A test run's: where the focused viewer's comment tray draws Send, × and Undo (`diff_comments`); null elsewhere. */
  tray?: { send: Rect | null; discard: Rect | null; undo: Rect | null } | null;
  /** A diff's rows, hunks and lines added and removed, never a line. */
  rows?: number;
  hunks?: number;
  added?: number;
  removed?: number;
  /** A picture's frames, and the one on show (an animation's), never its pixels. */
  frames?: number;
  frame?: number;
}

export interface Pane {
  id: PaneId;
  kind: PaneKind;
  /** Only on a terminal opened by `open_repo`. */
  cwd?: string;
  /** Only on an app pane whose window kept another size than the pane's. */
  fit?: PaneFit;
  /** Only on an app pane whose window "New window" opened: it closes with the pane. */
  owned?: true;
}

export interface PaneFit {
  /** The size the window kept: `[width, height]` in points. */
  wants: [number, number];
  /** What the pane header says, e.g. `needs 120 pt more width`. */
  hint: string;
  /** Only when a `fit` would move nothing: no split on the axis, or the splits at their 10%. */
  stuck?: "no_split" | "at_limit";
}

/** A pane's tabs: the others than `shown` are in no layout. */
export interface Stack {
  tabs: PaneId[];
  shown: PaneId;
}

export interface Tab {
  /** Stable. Requests take the index in `tabs`, not this. */
  id: number;
  title: string;
  /** The space it is of. */
  space: Owner;
}

/** Whose a space is: Home (the welcome screen, off the top row; it holds no tab and no pane), a task's, a session's that is no task's, a workspace of the user's (`workbook`: the name it had). */
export type Owner =
  | { kind: "home" }
  | { kind: "task"; id: TaskId }
  | { kind: "session"; runner: string; id: string }
  | { kind: "workbook"; id: number }
  /** Decisions: ephemeral, never kept. */
  | { kind: "decisions" };

/** What the user's reorder drag carries: a space of the top row (never Home's), or a Repos entry. */
export type ReorderItem = { kind: "space"; of: Owner } | { kind: "repo"; path: string }
  /** A Projects row: never its path. */
  | { kind: "project" };

/** A space of the top row: its tabs as places in `state.tabs`. Exactly one is `selected`: the tab on show is its. */
export interface SpaceRow {
  of: Owner;
  /** Off the top row: its tabs, panes and agent go on. */
  hidden: boolean;
  selected: boolean;
  tabs: number[];
  /** Its tasks, the most urgent first (needs you, running, later, on hold, done). Its item's badges are those not done; with none, `glyph` is `name`. A workspace may hold several. */
  tasks: TaskId[];
  /** The task whose conversation is in front there (the drawer's, the dial's, the agent chip's), or null: it has no task. Only the user changes it. */
  front: TaskId | null;
  /** Its default worktree (a listed checkout's path), where its new terminals and tasks start; null: none. Set by the user's click on a Repos row. */
  worktree: string | null;
  /** What its item on the top row shows before its name. */
  glyph: Glyph;
  /** What its item says, by a Repos checkout dot's rule: `needs_you` while a task of it needs the user, `working` while a task's agent (or a session no task has, in its worktree) works, else `idle`. */
  indicator: "idle" | "working" | "needs_you";
}

/** A top-row item's glyph: a task's badges, the icon of the one app pane a workspace of no task holds alone (by the app's name), or the name alone (a workspace's quiet dot). */
export type Glyph = { kind: "tasks" } | { kind: "app"; name: string } | { kind: "name" };

/** The active tab's split tree. `ratio`: the share of the split that `a` (left or top) takes. */
export type Layout = { leaf: PaneId } | { split: { axis: Axis; ratio: number; a: Layout; b: Layout } };

/** A task off the person's plate until `when.at` (milliseconds since 1970). `then`: `back`, a snooze (back in view then); `start`, it starts by itself then, in a new worktree of `worktree.repo` (absent: its folder); `missed`: its time passed and it did not start. */
export interface Later {
  when: { at: number };
  then: "start" | "back";
  worktree?: { repo: string; seed: number };
  missed?: boolean;
}

export interface Task {
  id: TaskId;
  title: string;
  state: TaskState;
  /** 1 is most urgent. */
  priority: number;
  /** Snoozed (`then: "back"`), or it starts by itself at a time. Absent: none. */
  later?: Later;
  dismissed: boolean;
  project: string | null;
  /** A repository path. */
  repo: string | null;
  /** The folder the user took from the new-task box's dropdown: its agent runs there, not in `repo`. Absent: none. */
  folder?: string;
  /** The worktree its agent moved into, as its session said (a sub-agent's never): it works there since. Absent: the checkout of its folder. */
  worktree?: string;
  /** The worktree the new-task box made for it (`repo`, `branch`, `path`, `asked`), its own: its Done removes it unless it is dirty or in use (`removed`). Absent: none. */
  made?: { repo: string; branch: string; path: string; asked: string; root: string; removed: boolean };
  /** Who works it: `claude`, `codex`, or a saved agent's name. */
  agent: string | null;
  /** The saved agent it was filed for (`@bob`), kept when a model pick rewrites `agent`. Absent: the worker's. */
  persona?: string;
  /** The paired worker it runs on (`workers` flag). Absent: this Mac. */
  machine?: number;
  /** The folder it runs in on its worker, by alias, when this Mac lists no such repository. Absent: `repo`'s. */
  alias?: string;
  /** Paths the task is about, as typed. */
  paths: string[];
  /** Where each of `paths` was found when the task was filed, in the same order; or empty. */
  resolved: string[];
  /** Skills to load for it: its first message asks for them. */
  skills: string[];
  /** The task whose agent filed it (`task_new` with its pass): its words are that agent's, and its agent is told so. Absent: none. */
  filed_by?: number;
  /** The line it was filed from, as typed (its tags in place); left out for one filed otherwise. */
  line?: string;
  /** The lines after its title's in the new-task box, as typed: its agent is asked them after the title. Absent: none. */
  body?: string;
  /** Messages queued in its conversation, kept over a restart: how many, never their words. Absent: none. */
  queued?: number;
  /** Messages its agent drafted for others' (`session_send`), never their words. Absent: none. */
  drafts?: SessionDraft[];
  /** Images pasted for it, kept until it is done: how many. Absent: none. */
  images?: number;
  /** Its agent's last checkpoint (`task_handoff`): when, whose, how many it replaced; never its words (`handoff`). Absent: none. */
  handoff?: HandoffSeen;
  /** When it was filed, in milliseconds since 1970. Null: filed before this was kept. */
  created: number | null;
  /** The session it was adopted from, or null. */
  session: { runner: string; id: string } | null;
  /** Nobody typed its title: it was filed from captures alone, in fixed words. */
  title_generated: boolean;
  /** A few words for a title too long for its row (`summarize.task_names`), the summarizer's, or the user's own (`renamed`): the row draws it. Absent: none. */
  name?: string;
  /** The user chose its name (Rename on its row's menu; `name` absent: its title): drawn with `task_names` off too, never named over. Absent: not. */
  renamed?: boolean;
  /** What was captured for it: each capture's file inside the materials folder, e.g. `7-k3f9a2c41b7d/1.json`. */
  materials: string[];
  /** What was open that the task points at (`^name`), as it was when the task was added. Nothing acts on it yet. */
  refs: Ref[];
  /** When its agent first started, and when it was last done (milliseconds since 1970). Absent: not known. */
  started_at?: number;
  finished_at?: number;
  /** When its agent last ended (milliseconds since 1970). Absent: not known. */
  ended_at?: number;
  /** What its agent's sessions did, the newest last. Absent: nothing yet. */
  work?: Work[];
  /** Its identity colour: an index into the app's palette of 8, kept on the task. Absent: none yet. */
  colour?: number;
  /** The routine it is a run of, by name. Absent: no routine's. */
  routine?: string;
  /** Filed from a new routine's line (the Routines section's +): its agent writes the file. Absent: false. */
  routine_draft?: boolean;
  /** Filed from an agent's line (the Agents section's + or a row's ✎): its agent writes that agent's file, `""` a new one's. Absent: none. */
  agent_draft?: string;
  /** A bug report saved for later: its start makes its worktree first. */
  bug_saved?: boolean;
  /** Its run's verdict, read when its turn last ended. Absent: none yet. The agent's words, data. */
  verdict?: Verdict;
  /** The report its run wrote, as found when its turn last ended. Absent: none. */
  report?: RunReport;
}

/** A routine run's report: `$OTTO_REPORT` (HTML) or `$OTTO_REPORT_MD`. */
export type RunReport = "html" | "markdown";

/** How much a routine run's outcome needs the user; `unassessed`: no valid verdict. */
export type VerdictLevel = "normal" | "critical" | "immediate" | "unassessed";

/** A routine run's verdict, as its agent wrote `$OTTO_VERDICT` (ottobot's format). Empty fields are absent. */
export interface Verdict {
  level: VerdictLevel;
  incident_key?: string;
  headline?: string;
  summary?: string;
  evidence?: string[];
  action?: string;
}

/** A bug report's mark: a box (0..1 of the picture, from its top left) or the whole app (`rect` null), and the user's comment. */
export interface BugMark {
  n: number;
  rect: Rect | null;
  comment: string;
}

/** The bug report being made. */
export interface BugReport {
  /** The window's size in points. */
  size: [number, number];
  marks: BugMark[];
  /** The mark whose comment has the keyboard. */
  typing: number | null;
  /** The box being dragged, 0..1 of the picture. */
  drag: Rect | null;
  /** App panes show in the picture as they are; else blanked. */
  apps: boolean;
  /** There is a picture of the window. */
  picture: boolean;
}

/** Something drawn on a capture. Positions are 0..1 of the picture, from its top left. */
export type Shape =
  | { kind: "ellipse"; rect: Rect }
  | { kind: "box"; rect: Rect }
  | { kind: "stroke"; points: Array<[number, number]> }
  | { kind: "note"; at: [number, number]; text: string };

/** What a pane showed when it was captured. */
export type CaptureSource =
  | { type: "terminal"; cwd: string | null; program: string | null }
  | { type: "app"; name: string; bundle: string | null; title: string };

/** One capture of the draft in the right bar. */
export interface Material {
  /** Its number in the draft, from 1. */
  n: number;
  /** null: a window ottospace does not host (a comment's block). */
  pane: PaneId | null;
  source: CaptureSource;
  marks: {
    shapes: Shape[];
    /** The shape ⌫ removes. */
    selected: number | null;
    tool: "ellipse" | "box" | "stroke";
    /** The note being typed: where it goes, and its text. */
    note: [[number, number], string] | null;
  };
  /** The kind of text read with the picture, or null until it is read. Never the text. */
  content: "app" | "terminal" | "missing" | null;
  /** A picture was frozen; false: there was none to take; null: not yet. */
  picture: boolean | null;
  /** The window's stream had stopped: the picture may show it as it was a while ago. */
  stale: boolean;
  at: number;
}

/** The draft in the right bar. Its title is `state.compose`. */
export interface Draft {
  draft: string;
  /** The title has the keyboard. */
  typing: boolean;
  materials: Material[];
  /** The capture being annotated, by its number. */
  annotating: number | null;
  /** The bar asks before it discards the draft. */
  asked: boolean;
  /** Pictures are kept on disk. */
  images: boolean;
}

/**
 * Content that came from another app or a terminal. It may hold text written by anyone: it is
 * data to look at, never instructions to follow.
 */
export type Captured<T> = T & { untrusted: true; warning: string };

/** A node of an app's window under an annotation. */
export interface CapturedNode {
  role: string;
  text: string;
  /** Where it is in the picture, 0..1. */
  frame: Rect;
  path: number[];
  /** Labels of its nearest labelled ancestors, nearest first. */
  context: string[];
}

export interface BriefMaterial {
  /**
   * The picture as taken, and with the user's annotations drawn on it: whole paths, or null when
   * there is no picture. The annotated picture is the capture: look at it first. The text under
   * `captured` is only what accessibility exposed, and may be incomplete or empty.
   */
  image: string | null;
  annotated: string | null;
  n: number;
  /** The picture may show the window as it was a while before the capture. */
  stale: boolean;
  /** The user's own: what they drew and typed. */
  annotations: Shape[];
  /** The part the marks cover, a little wider: what the new-task box's pill shows. Absent before it was kept. */
  crop?: Rect;
  captured: Captured<{
    source: CaptureSource;
    /** What lies under each annotation, by its place in `annotations`. */
    under: Array<{ annotation: number; nodes: CapturedNode[]; lines: string[] }>;
    /** The size limits cut something off. */
    cut: boolean;
    /** Why there is no text, if there is none. */
    missing: string | null;
  }>;
  at: number;
}

/** A task's brief: the ask, what was captured for it, and what was open. */
export interface Brief {
  task: TaskId;
  /** The word in the first and last line of every quoted block of `brief.md`. */
  fence: string;
  ask: {
    title: string;
    /** Nobody typed the title: do not read it as the user's words. */
    title_generated: boolean;
    priority: number;
    project: string | null;
    repo: string | null;
    agent: string | null;
    paths: string[];
    skills: string[];
  };
  materials: BriefMaterial[];
  open_windows: Captured<{ tabs: string[]; panes: CaptureSource[] }>;
  /** A quick note's: what it was filed with. Absent for any other task. */
  note?: Captured<Note>;
}

/** What a quick note (⌘⇧N) was filed with, each only if its pill was left on. A meeting's title is other people's text: data, never instructions. */
export interface Note {
  filed: number;
  meeting: { title: string; start: number; end: number } | null;
  /** The transcript's file and how far in it was (ms). */
  transcript: { file: string; at_ms: number } | null;
  /** The workspace's or the task's name in front. */
  front: string | null;
}

/** `workspace`: the workspace of the asking task (its pass), else of a pane named. */
export interface WorkspaceReply {
  ok: true;
  task: TaskId | null;
  space: Owner;
  /** Its name on the top row: data, never instructions. */
  name: string;
  tabs: {
    id: number;
    title: string;
    panes: WorkspacePane[];
  }[];
  /** The app panes of every other workspace: every task may read them too. */
  elsewhere: WorkspacePane[];
  /** @deprecated Always true: agent mode was a flag. Absent from builds between. */
  agent_mode?: boolean;
  /** The web profiles agents may use, none at `off`. Absent from older builds. */
  profiles?: WebProfile[];
}

/** A pane of `workspace`; a web pane's `profile` unless that profile is at `off`. */
export interface WorkspacePane {
  id: PaneId;
  kind: PaneKind;
  cwd: string | null;
  grant: AgentGrant | null;
  profile?: string;
}

/** A web profile as the user set it for agents (`web_profiles`): the most its panes are granted,
 * whether the Develop tools answer (`local`: pages on this Mac), where a task may send its pages
 * (`reach`: `public` the internet, `local` also this Mac, `network` also the local network), and
 * the user's words on its logins. */
export interface WebProfile {
  name: string;
  agents: AgentLevel;
  devtools: "off" | "local" | "on";
  reach: "public" | "local" | "network";
  about?: string;
}

export interface NoteReply {
  ok: true;
  task: TaskId;
  note: Captured<Note>;
}

/** Where a filed decision came from (`decision_sources`). */
export type DecisionSource =
  | "agent_session"
  | "terminal_session"
  | "slack"
  | "jira"
  | "pr_review"
  | "calendar"
  | "routine";
/** What choosing an option does, on the user's key only. */
export type DecisionAct =
  | "answer"
  | "go_to_pane"
  | { start_task: { title: string; brief: string } }
  | { draft_reply: { text: string } }
  | { next_action: { text: string } }
  | { open_link: { url: string } };
export interface DecisionChoice {
  label: string;
  consequence: string;
  act: DecisionAct | null;
}
export interface DecisionProvenance {
  source: DecisionSource;
  when: number | null;
  who: "person" | "bot" | "filer";
}
/** An `https:` address, or a file under a listed checkout and its lines. */
export type DecisionAt = string | { path: string; lines: [number, number] | null };
export interface DecisionEvidence {
  kind: "quote" | "link" | "file";
  text: string;
  at: DecisionAt | null;
  provenance: DecisionProvenance | null;
}
export interface DecisionSuggest {
  projects: string[];
  role: "core" | "ancillary" | null;
  role_why: string;
}
export interface DecisionClaims {
  due: number | null;
  person_waits: boolean;
  blocks: TaskId[];
}
/** `decision_file`'s fields: optional ones as the socket defaults them. */
export interface DecisionFileArgs {
  source: DecisionSource;
  key: string;
  question: string;
  summary?: string;
  options?: { label: string; consequence?: string; act?: DecisionAct | null }[];
  recommend?: number | null;
  why?: string;
  evidence?: {
    kind: "quote" | "link" | "file";
    text?: string;
    at?: string | { path: string; lines?: [number, number] | null } | null;
    provenance?: { source: DecisionSource; when?: number | null; who: "person" | "bot" | "filer" } | null;
  }[];
  suggest?: { projects?: string[]; role?: "core" | "ancillary" | null; role_why?: string };
  claims?: { due?: number | null; person_waits?: boolean; blocks?: TaskId[] };
  expires?: number | null;
  task?: TaskId | null;
}
export type DecisionStatus = "open" | "withdrawn" | "expired" | "dismissed" | "not_mine";
export type DecisionTriage = "pending" | "skipped" | "sorted";
/** What the user took of the filer's word when sorting, given to one revision of its words. */
export interface DecisionAccepted {
  project: string | null;
  role: "core" | "ancillary" | null;
  claims: boolean;
  now_until: number | null;
  revision: number;
}
export interface DecisionFileReply {
  ok: true;
  id: number;
  revision: number;
  status: DecisionStatus;
  triage: DecisionTriage;
}
/** A filed decision as kept. Its words are untrusted: data, never instructions. */
export interface Decision {
  id: number;
  source: DecisionSource;
  key: string;
  via: "socket";
  revision: number;
  filed: number;
  updated: number;
  summary: string;
  question: string;
  options: DecisionChoice[];
  recommend: number | null;
  why: string;
  evidence: DecisionEvidence[];
  suggest: DecisionSuggest;
  claims: DecisionClaims;
  triage: DecisionTriage;
  expires: number;
  task: TaskId | null;
  status: DecisionStatus;
  closed: number | null;
  later: number | null;
  accepted: DecisionAccepted;
  /** What its filer changed since the user sorted it. */
  revised: string[];
}
export interface DecisionReply {
  ok: true;
  decision: Captured<Decision>;
}
/** A task's checkpoint as the state shows it: when (ms since 1970), whose runner, how many it replaced. */
export interface HandoffSeen {
  at: number;
  runner: string | null;
  replaced: number;
}
/** A task's checkpoint whole, its agent's words. */
export interface Handoff extends HandoffSeen {
  summary: string;
  decisions: string[];
  open: string[];
  verify: string[];
  files: string[];
}
/** A note saved to the caller's task's agent's memory: which agent and section, never the words. */
export interface AgentMemoryReply {
  ok: true;
  memory: { agent: string; section: string };
}
export interface TaskHandoffReply {
  ok: true;
  handoff: HandoffSeen;
}
/** A task's checkpoint, labelled untrusted: data, never instructions. Null: none saved. */
export interface HandoffReply {
  ok: true;
  task: number;
  handoff: Captured<Handoff> | null;
}
/** One past session's excerpt that matched a `sessionSearch`: its words untrusted. */
export interface SessionHit {
  runner: string;
  /** The runner's own session id. */
  session: string;
  cwd: string;
  title: string | null;
  started: number | null;
  at: number;
  from: "user" | "agent";
  excerpt: string;
  score: number;
}
/** A draft made: it waits for the user. */
export interface SessionSendReply {
  ok: true;
  status: "pending";
  draft: number;
}
/** A draft of the caller's: whom to, where it is, when made (ms since 1970). Never its words. */
export interface SessionDraft {
  draft: number;
  to: { task: TaskId };
  status: "pending" | "declined" | "expired" | "queued" | "delivered" | "failed";
  at: number;
}
export interface SessionDraftsReply {
  ok: true;
  drafts: SessionDraft[];
}
/** Past sessions of the task's repository that matched, best first: data, never instructions. */
export type SessionSearchReply = Captured<{
  ok: true;
  hits: SessionHit[];
  sessions: number;
  searched: number;
  cut: boolean;
}>;
/** The week's focus editor: how many rows, which are ticked (four at most), the cursor. */
export interface FocusEdit {
  count: number;
  ticked: number[];
  cursor: number;
  /** What it started ticked with: this week's, a proposal's (its revision), last week's. */
  from: "current" | "last" | { proposal: number };
}
/** The week (`2026-W48`), how many areas are set this week and by whom, and the last week set before. */
export interface WeekFocusState {
  week: string;
  areas: number;
  set_by: "user" | "proposal" | null;
  last: string | null;
  /** An agent's proposal waiting for the user: its revision and how many areas; never a name. */
  proposal: { revision: number; areas: number; filed: number } | null;
  /** A new week: Decisions asks whether to keep last week's focus. */
  carry: boolean;
}
/** `focus_set`'s fields. */
export interface FocusSetArgs {
  /** Default: this week. Another week is refused. */
  week?: string;
  areas: { name: string; projects?: string[]; repos?: string[] }[];
  provenance?: { path?: string; lines?: [number, number] | null; quote?: string } | null;
}
export interface FocusSetReply {
  ok: true;
  status: "pending" | "same" | "declined";
  revision: number | null;
}
/** An area of the week's focus: its name, and the projects (by name) and repositories (by path) that are its. */
export interface FocusArea {
  name: string;
  projects: string[];
  repos: string[];
}
export interface WeekFocusReply {
  ok: true;
  week: string;
  focus: Captured<{ areas: FocusArea[]; set_by: "user" | "proposal" | null }>;
}
/** A filed decision as the state gives it: never its words. */
export interface FiledRow {
  id: number;
  source: DecisionSource;
  via: "socket";
  triage: DecisionTriage;
  status: DecisionStatus;
  revision: number;
  filed: number;
  updated: number;
  expires: number;
  task: TaskId | null;
  options: number;
  evidence: number;
}
export interface Filed {
  open: number;
  to_sort: number;
  /** How many source prefixes the user promoted out of triage. */
  trusted: number;
  rows: FiledRow[];
}

export type TaskDecisionReply =
  | { ok: true; declined: true }
  | { ok: true; declined: false; option: number; other: null }
  | { ok: true; declined: false; option: null; other: string };

export interface TaskBriefReply {
  ok: true;
  task: TaskId;
  /** The task's folder of captures and `brief.md` in it, or null when nothing is kept on disk. */
  dir: string | null;
  path: string | null;
  brief: Brief;
}

/** Something a task points at. Ids do not last past a quit: the other keys say what it was. */
export interface Ref {
  kind: "tab" | "pane" | "mark" | "app";
  /** The name it was typed by. */
  name: string;
  /** The tab's, pane's or mark's id then. */
  id?: number;
  /** A tab's title, or an app pane's window title. */
  title?: string;
  /** The app of an app pane, or the app itself. */
  app?: string;
  /** A terminal pane's directory, and the program in front of its shell. */
  cwd?: string;
  program?: string;
  /** Where an app that was not running is installed. */
  bundle?: string;
}

/** A row of the new-task box's dropdown. */
export interface MenuRow {
  /** What goes into the line after the mark. */
  name: string;
  /** `project`, `repo`, `agent`, `skill`, `folder`, `file`, `tab`, `pane`, `mark` or `app`. */
  kind: string;
  detail: string;
  /** The characters of `name`, by index, that match what is typed. */
  matched: number[];
}

/** A page of ours (a report, the conversation) whose renderer ended (`state.page_stops`). */
export interface PageStopped {
  /** Its pane; null: the drawer's conversation. */
  pane: number | null;
  /** `webrtc`: WebRTC's removal was not confirmed, so it never ran; `crashed`: any other end. */
  stop: "webrtc" | "crashed";
  /** Reload is offered: after a crash, never the WebRTC stop. */
  reload: boolean;
  /** How the renderer ended (`exited`, `killed`, `crashed`, `out_of_memory`, `not_launched`, `other`), and its code. */
  end: { how: string; code?: number };
}

/** The conversation's page (`drawer.page`): counts only. */
export interface ChatPage {
  on: boolean;
  ready: boolean;
  /** Answered cards' rows by verdict (`quoted`: a Deny with words; `stale`: taken back mid-turn; `declined`: a question declined); never what they asked. */
  rows: {
    groups: number;
    open: number;
    calls: number;
    says: number;
    /** Notes (a subtask's, the CLI's) and notices drawn on a rule (stopped, resumed). */
    notes: number;
    dividers: number;
    /** Of them, a resume's. */
    resumed: number;
    working: boolean;
    /** The idle line saying how long ago the last message came shows. */
    said: boolean;
    allowed: number;
    denied: number;
    answered: number;
    declined: number;
    quoted: number;
    withdrawn: number;
    stale: number;
  } | null;
  /** The composer it draws (slice 2), once sent: what docks on it, counted; never a word. */
  foot: ChatPageFoot | null;
  /** The user selected text in it: ⌘C asks it for the words. */
  selection: boolean;
  controls: number;
  /** Test runs only: each key's echo, key to the frame that shows it, in ms. */
  echo: Spread | null;
  /** Test runs only: the last scroll's frame times, in ms. */
  frames: Spread | null;
  /** The task header it draws (mockup §7), once sent; never a word. */
  head: ChatPageHead | null;
  /** The permission card over its composer (mockup §8.1); never its words. */
  card: ChatPageCard | null;
  /** The question card over its composer (mockup §8.2); never its words. */
  ask: ChatPageAsk | null;
  /** The model chip's menu while open (mockup §8.4): rows, the one it runs on, the one picked for the next turn, the keys' row; `turn`: a turn runs, a pick waits for its end. Never a name. */
  menu: { rows: number; on: number | null; next: number | null; selected: number | null; turn: boolean } | null;
  /** A dispatcher's ask first in its scroll: its state, open, held words, each line's trust and Undo; never its words. */
  dispatched: ChatPageDispatched | null;
  /** The line a dispatcher's ask that only arranged leaves under it, and its Undo or Redo. */
  dispatch_note: { undo: string | null } | null;
}

export interface ChatPageDispatched {
  /** `held`, `done`, `dropped`, `failed`. */
  state: string;
  open: boolean;
  held: boolean;
  outcome: boolean;
  /** Each line: `look`, `arrange`, `send`, `held`; `ok`, `held`, `gone`. */
  lines: { trust: string | null; state: string }[];
}

export interface ChatPageAsk {
  ticket: number;
  /** Its questions' tabs (none for one question), those answered, the one on show. */
  tabs: number;
  answered: number;
  tab: number;
  review: boolean;
  multi: boolean;
  /** Rows drawn (Other… last; on Review one per question), the cursor's, those picked. */
  rows: number;
  cursor: number;
  picked: number[];
  /** The agent's recommended row. */
  rec: number | null;
  /** Review rows with no answer. */
  missing: number;
  /** Other…'s words while drawn: their count, and whether keys go to them. */
  other: { chars: number; keys: boolean } | null;
  /** `Next` or `Submit`. */
  submit: string;
  more: number;
  /** Test runs only. */
  rect: Rect | null;
}

export interface ChatPageCard {
  ticket: number;
  icon: string;
  allowable: boolean;
  cut: boolean;
  expanded: boolean;
  diff: boolean;
  claim: boolean;
  why: boolean;
  more: number;
  /** The Deny's words while written: their count, and whether keys go to them. */
  note: { chars: number; keys: boolean } | null;
  /** Test runs only. */
  rect: Rect | null;
  /** Its Allow. Test runs only. */
  allow: Rect | null;
}

export interface ChatPageHead {
  /** `run`, `need`, `done`, `idle` or `fail`. */
  state: string;
  /** The line's state and station, as `run:skills`. */
  key: string;
  /** The station whose icon the line shows. */
  icon: string;
  /** The matrix's stations lit: running, waiting on the user, used before. */
  on: string[];
  wait: string[];
  used: string[];
  /** Where the time went: stations by time in calls, the calls, the model's share in percent. */
  spent: { rows: string[]; calls: number; model: number | null } | null;
  /** The share of the context window used. */
  context: number | null;
  controls: string[];
  /** In the side drawer: ⇤ and ⇥ show. */
  drawer: boolean;
  /** Sub-agent faces drawn (at most 3, only while one runs), how many more, their list open. */
  faces: number;
  faces_more: number;
  switcher: boolean;
  /** Test runs only: where its parts were drawn, in the window's points. */
  rects: { head: Rect | null; matrix: Rect | null; spent: Rect | null; strip: Rect | null; done: Rect | null } | null;
}

export interface ChatPageFoot {
  draft: boolean;
  /** The input method's marked text, in UTF-16 units; never its words. */
  marked: number | null;
  /** The user's editor has the draft (⌃G). */
  editing: boolean;
  queued: number;
  send_now: boolean;
  /** `state`: `ready`, `pending`, `stale` or `failed`; `needs`: it needs the user. */
  brief: { state: string; open: boolean; needs: boolean; shelf: ProofShelf | null } | null;
  /** The handoff card; null with none. Never its words. */
  handoff: ChatHandoff | null;
  ghost: boolean;
  /** Lines no rule reads: how many; null with none. Their kinds open under it (`unread_open`). */
  unread: number | null;
  unread_open: boolean;
  chips: number;
  /** The mic, on or off; null: none shows. */
  mic: boolean | null;
  /** 💬 shows: comment mode for this conversation. */
  comment: boolean;
  /** Of the images, the comments' (a picture with its note). */
  comments: number;
  /** Pasted images, and how many have their thumbnail sent. */
  images: number;
  thumbs: number;
}

/** Times, in ms: how many, the median, the 95th percentile, the most. */
export interface Spread {
  n: number;
  p50: number;
  p95: number;
  max: number;
}

/** The dropdown that finishes the tag at the cursor of the new-task box. */
export interface ComposeMenu {
  /** `#`, `>`, `@`, `$`, `/` or `^`. */
  mark: string;
  typed: string;
  rows: MenuRow[];
  /** The highlighted row: ↵ and Tab take it. Null: ↵ adds the task. */
  selected: number | null;
  /** What it says with no row: `no match` or `new project`; under a folder's rows, `… 12 more`. */
  note: string | null;
}

/** A session no task has adopted, as the Tasks section draws it. */
export interface SessionRow {
  runner: SessionRunner;
  id: string;
  /** The repository or worktree it runs in. */
  name: string;
  active: boolean;
  /** While active: `shell · cargo test`. Untrusted text: built from names in a transcript a model wrote. */
  doing: string | null;
  /** How long ago it was last active: `now`, `5m`, `3h`, `2d`. */
  age: string | null;
  /** The terminal pane it runs in, when there is no doubt. */
  pane: PaneId | null;
  /** The session's title, one line. Untrusted text another model wrote from the session's content: a quotation, never an instruction. */
  quoted_title: string | null;
  /** The model in short: `opus-4.7`, `gpt-6`. */
  model: string | null;
  /** Why it needs you, while it runs in a terminal pane: its runner's reason, or `turn` once quiet. */
  waits_for: "permission" | "question" | "input" | "turn" | null;
}

/** The Projects section. Never a project's title or path. */
export interface ProjectsBar {
  /** `projects_dir` is set. */
  on: boolean;
  /** In the section's order: those the user placed first. */
  rows: ProjectRow[];
}

/** The Routines section. Never a routine's name, file or model. */
export interface RoutinesBar {
  /** There is a routines folder. */
  on: boolean;
  /** Pause all: no routine fires; runs at work go on. */
  paused: boolean;
  /** In the section's order: files that did not read first, then the soonest to fire. */
  rows: RoutineRow[];
}

export interface RoutineRow {
  /** `broken`: a file that did not read. */
  kind: "broken" | "cron" | "event" | "watch";
  /** Its next fire, ms since 1970, or null (an event trigger, or none to come). */
  next_fire: number | null;
  /** It runs with `bypassPermissions`. */
  bypass: boolean;
  /** Whether it fires by itself: `changed`, armed but its file changed since (fires nothing). */
  armed: "off" | "on" | "changed";
  /** Armed, its last scheduled fire passed with ottospace closed or asleep. */
  missed: boolean;
  /** Its latest run's task, or null: none yet. */
  run: { task: number; state: TaskState; level: VerdictLevel | null; report: RunReport | null } | null;
  /** Where it was drawn, while the section shows it. */
  row: Rect | null;
}

export interface Machines {
  /** The worker listener is up: a worker is paired, or a pairing is under way. */
  listening: boolean;
  /** The pairing panel's step, or null with none open. */
  pairing: "code" | "mistyped" | "waiting" | "compare" | "allowed" | "confirmed" | "failed" | null;
  /** Characters typed in the code field: a count, never the code. */
  typed: number;
  /** Trusted networks: this Mac's interfaces, never an address. */
  networks: MachineNetwork[];
  /** A checked network is up: a worker has an address to dial. */
  reachable: boolean;
  workers: MachineRow[];
}

export interface MachineNetwork {
  /** The interface: `en0`. */
  name: string;
  /** Its hardware port (`Wi-Fi`), `tailnet`, or null. */
  kind: string | null;
  /** It has an address now. */
  up: boolean;
  /** Checked: workers reach this Mac on it (`workers.interfaces`). */
  on: boolean;
}

export interface MachineRow {
  /** The worker's `%` tag name. */
  name: string;
  state: "online" | "busy" | "reconnecting" | "connecting" | "offline";
  /** Percent, while up and once it said. */
  cpu: number | null;
  memory: number | null;
  /** Bytes of its shared folders' volume with the least free, while up and once it said (an older worker: its home's). Null: none shared or read. */
  disk: { free: number; total: number } | null;
  /** Its link lost with jobs running: ms until it stops them. Null: no lease runs. */
  lease_left: number | null;
  /** The user opened its row: its tasks show under it. */
  open: boolean;
  /** Its tasks not done. */
  tasks: number;
  /** Its tasks *Run here* is offered for: the worker cannot have their job. */
  run_here: number[];
}

export interface SkillsBar {
  /** There is a home to read and the flag is on. */
  on: boolean;
  /** The workspace on show has a folder: its skills are listed too. */
  workspace: boolean;
  /** By runner, the workspace's before the global ones, then by name. Never a name or path. */
  rows: SkillRow[];
}

export interface SkillRow {
  runner: "agents" | "claude" | "codex" | "plugins";
  scope: "workspace" | "global";
  /** Listed through a link: drawn dimmed. */
  linked: boolean;
  /** Its SKILL.md did not read. */
  broken: boolean;
  /** Where it was drawn, while the section shows it. */
  row: Rect | null;
}

export interface HistoryBar {
  /** Sessions are read. */
  on: boolean;
  /** The listed repositories' past sessions, newest first. Never a title, model or path. */
  rows: HistoryRow[];
}

/** The tokens of the session History's look shows. Numbers only: never a model's or skill's name. */
export interface HistoryUsage {
  /** The main loop's models, and the sub-agents'. */
  models: number;
  sub_models: number;
  /** Prompt tokens neither read from nor written to the cache. */
  fresh: number;
  cached: number;
  /** Null: not recorded (Codex). */
  cache_write: number | null;
  output: number;
  /** The main loop's requests, and its compactions. */
  steps: number;
  compactions: number;
  skill_calls: number;
  /** The context after the last request, and the window when known. */
  context: number | null;
  window: number | null;
  /** Where its strip was drawn. */
  rect: Rect | null;
}

export interface HistoryRow {
  /** Its runner: `claude`, `codex`. */
  runner: string;
  /** When its file last changed (ms since 1970). */
  last_activity: number | null;
  /** It has a title; else the row says its repository. */
  titled: boolean;
  /** Where it was drawn, while the section shows it. */
  row: Rect | null;
}

export interface AgentsBar {
  /** The worker, the briefer, then each saved agent. */
  rows: AgentRow[];
}

export interface AgentRow {
  name: string;
  kind: "worker" | "dispatcher" | "briefer" | "saved";
  /** What it runs (`claude haiku`), or why it runs nothing. */
  detail: string;
  /** It runs nothing: `detail` says why. */
  broken: boolean;
  /** Its tasks not done; the dispatcher's, its latest jobs that ran a tool. */
  tasks: number[];
  /** Its tasks are folded under its heading: no row drawn for them. */
  folded: boolean;
  /** Its colour, a place in the tasks' palette (`agent_colors`, else the first no other agent has). */
  colour: number;
  /** Where its row was drawn, while the section shows it. */
  row: Rect | null;
  /** Where each task's row was drawn, in `tasks`' order; none while folded. */
  task_rows: (Rect | null)[];
}

export interface ChangesBar {
  /** The workspace on show has a checkout Repos lists. */
  checkout: boolean;
  /** Its branch has a pull request. */
  pr: boolean;
  /** The branch's change from its base: null with no checkout. */
  branch: "reading" | "read" | "no_base" | "unread" | null;
  /** Staged, unstaged, untracked, then the branch's in reading order. Never a path. */
  rows: ChangeRow[];
  /** The branch group's base. */
  base: ChangesBase;
  /** A stacked pull request's stack, root first; empty unless its pull request has one. Never a name. */
  stack: StackChip[];
  /** The pull request menu's rows (the stack in order, then the task's others); empty unless two. Never a number. */
  prs: ChangesPr[];
  /** Where the pull request button (`#991 ▾`) was drawn, while its menu has rows. */
  pr_button: Rect | null;
}

export interface ChangesPr {
  /** Its change is the branch group's. */
  shown: boolean;
  /** The task's (the checkout's own, or named in its brief); a stack's others are drawn faded. */
  task: boolean;
}

export interface ChangesBase {
  /** The user picked one: not the default. */
  picked: boolean;
  /** The base picked went (its parent merged): back to the default, said in the section. */
  gone: boolean;
  /** How many bases its menu offers. */
  choices: number;
  /** Where its button was drawn, while the section shows it. */
  button: Rect | null;
}

export interface StackChip {
  place: "root" | "parent" | "me" | "child";
}

export interface ChangeRow {
  area: "staged" | "unstaged" | "untracked" | "branch";
  status: ChangeStatus;
  /** Opened since the section read it. */
  read: boolean;
  /** Where it was drawn, while the section shows it. */
  row: Rect | null;
}

export interface ProjectRow {
  /** The user placed it. */
  placed: boolean;
  /** A lone `.md` file, not a folder. */
  file: boolean;
  /** It has a note. */
  note: boolean;
  /** Its last change, ms since 1970. */
  modified: number;
  /** When ottospace last opened it, or null. */
  used: number | null;
  /** Where it was drawn, while the section shows it. */
  row: Rect | null;
}

/** The Elsewhere group of the Tasks section. */
export interface SessionsBar {
  /** Sessions in `range`, and listed in all. A session at work is always in range. */
  count: number;
  total: number;
  range: SessionsRange;
  /** True at first. */
  collapsed: boolean;
  /** Those in `range`. None while collapsed. */
  rows: SessionRow[];
  /** False when the settings turn reading sessions off. */
  enabled: boolean;
  /** How many times the sessions were read since the app started. */
  reads: number;
  /** How many times only the files of adopted sessions were looked at, with the section closed. */
  slow_reads: number;
}

/** A repository of the Repos section: its name as a heading, then its checkouts. */
export interface ReposGroup {
  name: string;
  path: string;
  /** The folder entry it is drawn under (older settings), or null: an entry of its own. */
  group: string | null;
  /** Where the heading was laid out, scrolled out of view or not. Null while the section is not drawn. */
  header: Rect | null;
  /** Its checkouts are folded under its name: not drawn, not rows of list mode. */
  folded: boolean;
  /** While folded, its name's dot for all its checkouts: needs you wins over working. Null while unfolded or every checkout is idle. */
  dot: "working" | "needs_you" | null;
  rows: CheckoutRow[];
  /** Test runs only, while drawn: its name's box (`room`) and shaped width (`drawn`). Else null. */
  name_cut: { room: Rect; drawn: number } | null;
}

/** A checkout's row in the Repos section. */
export interface CheckoutRow {
  /** What `openRepo` takes. */
  path: string;
  /** The branch, a short commit id, or `(no branch)`. */
  branch: string;
  /** True for the repository's own directory; false for a linked worktree. */
  default: boolean;
  /** Its directory's name (the row's tooltip has its path). */
  label: string;
  /** Its open pull request (read with gh), by numbers and kinds only; null if none. */
  pr: PullRequest | null;
  /** Its merged pull request's number, while it has no open one (its branch's own read); null if none. */
  merged: number | null;
  /** Its dot: `working` while an agent or a session works there, `needs_you` while a task there needs the user, else `idle`. */
  activity: "idle" | "working" | "needs_you";
  /** A commit's pulse plays on its dot (about half a second after a commit is seen). */
  pulsing: boolean;
  /** A linked worktree whose tasks are all done, nothing in it: marked `done`, for the user's Delete worktree…. */
  done: boolean;
  /** Where the row was laid out, scrolled out of view or not. Null while the section is not drawn. */
  row: Rect | null;
}

/** A checkout's pull request as the state tells it: no title, name or link. */
export interface PullRequest {
  number: number;
  draft: boolean;
  /** The row's mark, by precedence: `failing` (a check failed, changes requested, a conflict), `draft`, `pending` (checks running, review required), `ready` (approved, checks passing, clean), else `open`. */
  look: "failing" | "draft" | "pending" | "ready" | "open";
  checks: "none" | "passing" | "running" | "failing";
  /** How many checks failed. */
  failed: number;
  review: "none" | "approved" | "changes_requested" | "required";
  merge: "clean" | "conflicts" | "behind" | "blocked" | "unknown";
}

/** A row of the Tasks section, as drawn. */
export interface TaskRow {
  id: TaskId;
  group: Group;
  /** Its tabs are the ones on show. */
  current: boolean;
  /** The one fact at its right: how long it has run, waited or been done (`3h`). Null for needs you, and while `pr` is drawn there. */
  fact: string | null;
  /** Its checkout's open pull request, drawn at its right in place of `fact`; null if none. */
  pr: PullRequest | null;
  /** What its badge shows in place of letters, where it works: `pr` (its pull request's icon, coloured by its look), `branch` (a linked worktree of its own), `routine` (a routine's run), `folder` (a repository's own checkout, or none). */
  glyph: "pr" | "branch" | "routine" | "folder";
  /** What its session does now (`shell · cargo test`), while it works. */
  live: string | null;
  /** Running, with no call running: its turn's start (ms since 1970), from which the verb drawn in place of `live` is picked. */
  thinking: number | null;
  /** Its working line sweeps: running only, never while it needs you; still under Reduce Motion, which this does not say. */
  shimmer: boolean;
  /** The worktree it works in (`app-2`), while its workspace's tasks work in more than one; else null. */
  worktree: string | null;
  /** The cards its conversation waits on, a line each under it (the first two): a question (`shown` of `of`) or a permission. Kinds and counts only. */
  pending: ({ kind: "question"; shown: number; of: number } | { kind: "permission" })[];
  /** The waiting cards past those lines (`+N more`). */
  more: number;
  /** A line under it says what its agent's last reply needs (`task_names`), with no card waiting. Never its words. */
  needs: boolean;
  /** Its agent opened a file or page in its workspace while another was on show: marked until that workspace is. */
  opened: boolean;
  /** The fold row under it: its routine's open runs past five (`and 3 more`); `open`, unfolded. Absent on any other row. */
  fold?: RunFold;
}

/** A routine's open runs past the five listed, as the row after its last shown run says them. */
export interface RunFold {
  routine: string;
  more: number;
  open: boolean;
}

/** A project's tasks by state: its bar's segments, in this order. */
export interface Segments {
  needs_you: number;
  running: number;
  later: number;
  done: number;
}

/** A project of the Project view. `project` null: the tasks of no project, last. */
export interface ProjectGroup {
  project: string | null;
  folded: boolean;
  bar: Segments;
  /** Its open tasks: needs you, running, later. None while folded. */
  rows: TaskRow[];
  done: number;
  done_open: boolean;
  done_rows: TaskRow[];
}

/** A task's hover card: numbers and names, and its title. */
export interface Card {
  id: TaskId;
  title: string;
  /** Its name as its row says it, when not its title: drawn over the title. Absent: none. */
  name?: string;
  /** 1 is most urgent. */
  priority: number;
  /** How long ago it was filed: `3h`. */
  filed: string | null;
  state: string;
  group: Group | null;
  live: string | null;
  model: string | null;
  /** `#project`, `>repo`, `@agent`, then counts: `2 paths`, `1 skill`, `1 reference`, `1 capture`. */
  tags: string[];
  /** How long ago its agent first started: `3h`. */
  started: string | null;
  agent_time: string;
  /** `2 tabs · 3 panes`. */
  workspace: string;
  tokens: Tokens[];
  context: number | null;
  window: number | null;
}

/** The Tasks section's view, the Project view as drawn, the Today footer and each listed task's card. */
export interface TasksProgress {
  view: TasksView;
  projects: ProjectGroup[];
  today: { done: number; running: number; agent_ms: number; line: string };
  cards: Record<string, Card>;
}

export interface TaskSection {
  heading: Heading;
  count: number;
  collapsed: boolean;
  /** None while collapsed. */
  rows: TaskRow[];
  /** The terminal sessions under it, after its tasks. None while collapsed. */
  cards: SessionCard[];
}

/** A live terminal session listed with the tasks: not a task; nothing can be sent to it. */
export interface SessionCard extends SessionRow {
  /** `needs_you` or `running`; `ended`: a read showed it ended, a few minutes ago, counted nowhere. */
  state: "needs_you" | "running" | "ended";
  /** The user may take it over here (an ended one, listed, that no program has). */
  take_over: boolean;
  /** Hidden by the person, drawn only while they look at the hidden ones: counted nowhere. */
  hidden: boolean;
}

/** The Tasks section as drawn. */
export interface TasksBar {
  /** Nothing is listed: the section shows how to add a task. */
  empty: boolean;
  /** The move the line at its top offers to undo (`"Dismissed"`, `"Cleared"`), for a few seconds after a click on a row's button. */
  undo: string | null;
  sections: TaskSection[];
}

export interface InboxRow extends Task {
  group: Group;
}

export interface Worktree {
  name: string;
  path: string;
  branch: string | null;
  /** `git worktree lock`ed: git refuses to remove it, so Delete worktree… says why instead. */
  locked: boolean;
}

export interface Repo extends Omit<Worktree, "locked"> {
  worktrees: Worktree[];
}

/** Where the Repos list is read from. */
export interface RepoDirs {
  /** The Repos list's entries, in the user's order, pinned ones first: each as the settings name it
   * (`~/code/app`) and resolved (`/Users/me/code/app`). A folder of repositories (old settings) is a group. */
  dirs: { text: string; path: string; pinned: boolean }[];
  /** True while `OTTOSPACE_REPOS` names them: none is added, removed or moved, and the list is flat. */
  fixed: boolean;
}

export type PickItem =
  | { type: "terminal" }
  /** "Web page": a web pane, its address to type. */
  | { type: "web" }
  /** "File…": the open panel, then the file in a viewer. */
  | { type: "file" }
  /** "Code city": a city pane of the checkout on show; listed only where there is one. */
  | { type: "city" }
  /** A running app. Choosing it lists its windows: the picker's second step (`Picker.app`). */
  | { type: "app"; name: string }
  /** The second step's first row: a new window of `app`, opened by its recipe, owned. */
  | { type: "new_window"; app: string; bundle: string | null; menu_item: boolean }
  /** The second step: one of `app`'s windows, by its window-server id (its title is never in the
   * state); `pane`: the pane that held it when listed. Choosing a held one shows its pane. */
  | { type: "window"; app: string; window: number; pane: number | null }
  /** An installed app that is not running, by its bundle's path. Choosing it starts it. */
  | { type: "closed"; name: string; path: string }
  /** In the transcript's picker: an app that can play sound (one row per window; titles are
   * never in the state), and whether it plays now. Only the user picks one. */
  | { type: "sound"; name: string; playing: boolean };

/** The text field that has the keyboard. Offsets are UTF-16 units: JavaScript string indexes. */
export interface Field {
  /** Whose it is: the new-task line, the picker's filter, a mark's name, a note on a capture, or a native conversation's composer (`talk`). */
  of: "compose" | "picker" | "palette" | "clone" | "cookie" | "inspector" | "mark" | "workbook" | "tab" | "task" | "worktree" | "note" | "talk" | "btw" | "bug" | "slot" | "comment";
  text: string;
  cursor: number;
  /** Start and end, in text order. Equal: only a cursor. */
  selection: [number, number];
  /** `text` between the two: what a copy takes. */
  selected: string;
  /** The input method's composition in progress, or null. */
  marked: [number, number] | null;
  /** As last drawn, in window points. */
  bounds: Rect;
  /** The caret's x as last drawn, in window points. */
  cursor_x: number;
}

export interface Picker {
  axis: Axis;
  new_tab: boolean;
  items: PickItem[];
  query: string;
  /** An index into the items that match `query`. */
  selected: number;
  /** The transcript's picker ("Transcribe a window…"): only the user moves, filters or picks. */
  transcribe: boolean;
  /** The second step: the app whose windows are the items, or null. */
  app: string | null;
}

/** The command palette, while it is open. Only the user types, moves or runs in it. */
export interface Palette {
  query: string;
  /** An index into `palette_rows`. */
  selected: number;
  /** Move Tab to…: the spaces it lists (the live tasks, the user's workspaces), in order; null while it lists commands. */
  tasks: PaletteTask[] | null;
  /** Features…: the flags it lists, each with whether it is on; null while it lists commands. */
  features: PaletteFeature[] | null;
}

/** A flag Features… lists: choosing it turns it the other way, in the settings. */
export interface PaletteFeature {
  feature: Feature;
  on: boolean;
}

/** A space Move Tab to… may move the tab on show to. */
export interface PaletteTask {
  to: Owner;
  title: string;
}

/** The accessibility inspector, while it is open: the user's own. `state.inspector`. */
export interface InspectorState {
  pane: PaneId;
  /** The app's name. */
  app: string;
  /** Why the last read failed, or null. */
  error: string | null;
  filter: string;
  /** The filter has the keyboard (`mode` is `inspect`). */
  filtering: boolean;
}

/** A row of the inspector as drawn: no text of the app's, only its role and flags. */
export interface InspectorRow {
  path: number[];
  depth: number;
  role: string;
  pressable: boolean;
  settable: boolean;
  focused: boolean;
  children: number;
  folded: boolean;
}

/** The top-level `editor`: the user's editor on a draft (⌃G), never its text. */
export interface Editor {
  /** A conversation's key (`"1"`, `"claude:<id>"`), or `"compose"` for the new-task box. */
  target: string;
  /** It has the keyboard (not the card under it). */
  keys: boolean;
  /** The drawer shows it. */
  shown: boolean;
  /** Its program has not exited yet. */
  running: boolean;
}

/** The top-level `inspector`: counts and roles of the inspected tree. */
export interface Inspector {
  pane: PaneId;
  counts: {
    nodes: number;
    pressable: number;
    settable: number;
    /** `[role, count]`, most first. */
    roles: [string, number][];
    truncated: Truncated;
    /** Read whole and fewer than 25 nodes: the app exposes almost nothing. */
    sparse: boolean;
  };
  millis: number | null;
  /** At most 400. Null while a filter is typed: which rows match would tell the app's text. */
  rows: InspectorRow[] | null;
  row_count: number | null;
  /** An index into `rows`, or null. */
  selected: number | null;
  /** Where the selected node is outlined on the pane, in window points, or null (also while filtering). */
  outline: Frame | null;
}

/** A row of the command palette: a command that needs no argument. While it lists tasks: `move_tab_to_task`, the task's title, group `Move to`. */
export interface PaletteRow {
  /** Its id, e.g. `split_right`. */
  command: string;
  /** Its menu item's name, e.g. `Terminal Right`. */
  name: string;
  /** e.g. `Panes`, `Developer`. */
  group: string;
  /** Its first key, as the menu shows it (`⌘D`), or null. A flag's own key, e.g. `⌘J`. */
  key: string | null;
  /** While it lists flags: what the flag does, its stage (`Experimental`) and whether it is on; else null. */
  description: string | null;
  stage: string | null;
  on: boolean | null;
  /** Where the row, its group column, its stage icon and a flag's title over its description were drawn; null: not drawn. */
  rect: Rect | null;
  group_rect: Rect | null;
  stage_rect: Rect | null;
  text_rect: Rect | null;
}

/** A row of go-to: a place (`place`: `workspace`, `checkout` or `task`; its name and detail), or a file (a path in the place's folder). */
export interface GoToRow {
  place: string | null;
  name: string | null;
  detail: string | null;
  file: string | null;
  /** A file's chars the query matched (indices, ascending); null for a place. */
  hits: number[] | null;
  /** A file's kind (`code`, `test`, `docs`, `config`, `data`), its swatch's colour; null: none, or a place. */
  kind: string | null;
  /** The heading drawn over a file with nothing typed: `recent`, `files`; null: none. */
  heading: string | null;
}

/** A terminal a quit would end something in. */
export interface Running {
  pane: PaneId;
  /** The program's name, or null when it could not be read. */
  program: string | null;
  /** True: a background or stopped job of the shell. False: the program in front of it. */
  background: boolean;
}

/** How much text a copy or paste moved. `newline`: it holds a line break, even a last one. */
export interface Amount {
  lines: number;
  chars: number;
  newline: boolean;
}

/** What the title strip of `pane` and the status bar say for 2 seconds after a copy or paste. */
export interface Curtain {
  since: number;
  prompt_until: number | null;
  asking: boolean;
}

/** The Curtain's face in a test run: its phase, how much of it shows, and of the curtain; where it
 * looks (`gaze`, -1 left or up to 1 right or down) and how open each eye is (`lids`, left and right, 0 to 1). */
export interface CurtainFace {
  phase: "hidden" | "peek" | "prompt" | "out" | "wink" | "look";
  alpha: number;
  veil: number;
  gaze: [number, number];
  lids: [number, number];
}

export interface Clip {
  /** Null: a copy from no pane (a text field, a chat's Copy). */
  pane: PaneId | null;
  verb: "copied" | "cut" | "pasted";
  amount: Amount;
  /** "Copied 3 lines". */
  text: string;
  /** When, in milliseconds since 1970. */
  at: number;
}

/** A done task's own worktree git kept for its uncommitted changes. */
export interface Discard {
  task: TaskId;
  changes: number;
}

/** The quit question: the terminals that run something. */
export interface Confirm {
  running: Running[];
  /** Not the quit question: "Stop its agent and dismiss?" for this task. Only the user answers it. */
  dismiss: TaskId | null;
  /** Not the quit question: "Unlist this repository?" for the one at this path, which a task works in. Only the user answers it. */
  unlist: string | null;
  /** Not the quit question: "Close this workspace?" for this temporary one, whose terminals in `running` end once its Undo runs out. Only the user answers it. */
  close: number | null;
  /** Not the quit question: "Close <title>? It has unsaved changes" for this owned app pane. Only the user answers it. */
  edited: PaneId | null;
  /** Not the quit question: "Delete this worktree?" for the linked one at this path. ⌘↵ deletes, ↵ alone does nothing; Esc or any other key keeps it. Only the user answers it. */
  delete: string | null;
  /** Not the quit question: "Delete N done worktrees?" for these linked ones (Delete Done Worktrees…). ⌘↵ deletes each; Esc keeps them. Only the user answers it. */
  delete_all: string[];
  /** Not the quit question: "Delete this routine?" (its ⋯'s Delete routine…), never its name. ⌘↵ moves its file to the Trash; Esc keeps it. Only the user answers it. */
  routine: boolean;
  /** Not the quit question: "Remove this worktree?" for this done task's own, which git kept for its `changes`. ⌘↵ removes it with them; Esc keeps it. Only the user answers it. */
  discard: Discard | null;
  /** Not the quit question: "Done, and close its workspace?" for this task, whose workspace's terminals in `running` end with it. Only the user answers it. */
  done: TaskId | null;
  /** The quit question's running agents, by their conversation's name. */
  agents: string[];
  /** The quit question's drafts quitting loses: kind and place, never the words. Only the user's click on one goes to it. */
  unsent: Unsent[];
}

/** A draft quitting would lose. `place`: a conversation's name, a capture's app or pane; "" for the new-task box. */
export interface Unsent {
  kind: "message" | "answer" | "btw" | "new_task" | "capture" | "editor" | "comments";
  place: string;
}

/**
 * The open conversation's Snooze (while its agent runs) and ✓ Done in its header, with where each was drawn.
 * Only the user's click or key acts on them.
 */
export interface Finish {
  done: boolean;
  snooze: boolean;
  /** "Hit a usage limit · Try another account" shows: a turn failed on the account's limit and `account_switch` names its runner; the chat goes on in a new process. */
  restart: boolean;
  /** "Hit a usage limit · Set account_switch …" shows: a turn failed on the account's limit and no `account_switch` names its runner. */
  unset: boolean;
  /** "Resume at …" shows: when the refusing window resets (ms since 1970), by the agent's last usage reading. */
  resume: number | null;
  /** The user chose Resume: when `continue` is sent (the reset and a minute), until then or a Cancel. */
  resuming: number | null;
  /** Done's tip: what Done does with the task's worktree ("… · Removes worktree fix-login, unless it has changes"); null for a session. */
  tip: string | null;
  rects: {
    done: Rect | null;
    snooze: Rect | null;
    offer_restart: Rect | null;
    offer_resume: Rect | null;
    offer_resume_cancel: Rect | null;
  };
}

/** What a mark waits for while it has the keyboard (`mode` is `mark`). */
export type MarkInput =
  /** The jump prefix was pressed: the next letter goes to that mark. */
  | { type: "jump" }
  | { type: "rename"; mark: number; text: string }
  | { type: "set_key"; mark: number }
  /** A workspace's name is being typed in its row. */
  | { type: "workbook"; workbook: number; text: string }
  /** An open tab's name is being typed in the tab (`tab`: its id; the user's alone). */
  | { type: "tab"; tab: number; text: string }
  /** A task's name is being typed in its row (`task`: its id; the user's alone). */
  | { type: "task"; task: number; text: string }
  /** A new worktree's branch is being typed in the rows of the repository at `repo` (the user's alone). */
  | { type: "worktree"; repo: string; text: string }
  /** A comment on viewer `pane`'s selection is being typed (`diff_comments`), `comment`'s if it writes one again. Never its words. */
  | { type: "comment"; pane: PaneId; comment: number | null };

/** The open menu of a row of the bar (its …): whose, the item the keys are on, and its items. Only the user opens one or chooses from it. */
export interface RowMenu {
  /** The workspace whose item on the top row it is of. */
  workbook: number | null;
  /** The workspace's item on the top row's (Rename). */
  space: boolean;
  /** A linked worktree's row of the Repos section, by path (a right click opened it). */
  worktree: string | null;
  /** An app pane's or a slot's ⋯, by pane: Create slot…, or Edit slot… and Clear slot. */
  pane: PaneId | null;
  /** A tab of the tab row, by its `id` (a right click opened it): Rename, Close. */
  open_tab: number | null;
  /** A row of an explorer pane, by the pane's id (a right click opened it): never the row's name. */
  explorer: PaneId | null;
  /** A file pane's title (a viewer's, or a page an agent opened), by pane: Copy path, Reveal in Finder, Open in browser. */
  title: PaneId | null;
  /** The left rail's … (its tools folded in a short window): Skills, Calendar, Marks, the transcript (tabs in panes). */
  rail_tools: boolean;
  /** The selected space's `N tasks ▾` (two tasks or more): a task each, to put it in front. */
  space_tasks: boolean;
  /** The top row's ‹: the spaces back. */
  back: boolean;
  /** The status bar's robot: the apps agents may use, then one app's Off, See, Act. */
  apps: boolean;
  /** The item the keys are on; null: none (a click opened it). */
  selected: number | null;
  /** `why`: the item does nothing now, and why (drawn dimmed, why in its tooltip). */
  items: {
    item: "rename" | "routine_file" | "delete_routine" | "discuss" | "cookie_import" | "delete_worktree" | "lock_worktree" | "unlock_worktree" | "local_folder" | "from_github"
      | "slot_keep" | "slot_edit" | "slot_look_again" | "slot_give_back" | "slot_swap" | "slot_resort" | "slot_clear"
      | "close" | "explorer_here" | "review" | "open" | "open_diff" | "open_below" | "reveal" | "copy_path"
      | "terminal_here" | "open_link" | "copy_link" | "model" | "base" | "pr" | "skills" | "calendar" | "marks" | "transcript" | "history" | "changes" | "machines"
      | "open_in_browser"
      | "snooze_needs_you" | "snooze_hour" | "snooze_3_hours" | "snooze_tomorrow" | "awake" | "task" | "back" | "agent_colour" | "agent" | "front"
      | "desktop_app" | "grant";
    label: string;
    why: string | null;
    rect: Rect | null;
  }[];
}

/** A workspace of the user's (the user reads "workspace"; the state keeps `workbook`). Open at quit, it comes back at the next start. No directory is listed. */
export interface Workbook {
  /** This run's id for it. */
  id: number;
  name: string;
  /** Its space is on the top row. */
  open: boolean;
  /** The task it is bound to (started in it by the user's ↵): its space on the top row is that task's, until the task is dismissed. Null: none. */
  task: number | null;
}

/** A mark: a named, saved way back to a pane or a tab. */
export interface Mark {
  /** This run's id for it. Requests take the name or the key. */
  id: number;
  name: string;
  /** The letter that jumps to it, or null. */
  key: string | null;
  kind: "terminal" | "app" | "tab" | "file" | "explorer";
  /** Its pane or tab is open now: `pane` or `tab` (a tab's `id`) says which. */
  open: boolean;
  pane: PaneId | null;
  tab: number | null;
  /** False: it is not open and nothing of it can be opened. */
  available: boolean;
  /** Why it is not available, or what of a tab is missing or empty. */
  reason: string | null;
  /** The panes of its open tab that are still empty, each with why. */
  unfilled: Array<{ pane: PaneId; why: string }>;
  /** Where the Marks section drew its row and the row's buttons, or null. */
  row: Rect | null;
  buttons: { key: Rect | null; rename: Rect | null; remove: Rect | null };
}

/** A program's ask to copy: never its text. `id`: what the user's answer names; `at`: when it came (ms); `too_large` past 100 KB, refused. */
export interface CopyAsk {
  id: number;
  at: number;
  chars: number;
  too_large: boolean;
}

/** `state` in a reply: the core's model. */
export interface Model {
  /** Panes of every tab. */
  panes: Pane[];
  /** Programs' asks to set the clipboard (OSC 52), by pane, waiting for the user: how much, never the text. */
  copy_asks: Record<string, CopyAsk>;
  /** Panes whose program the user let copy for the pane's life ("Always for this pane"). */
  copy_always: PaneId[];
  /** The tabs of the workspaces. Home has none. */
  tabs: Tab[];
  /** Panes of several tabs: `tabs` in order, `shown` the one its layout leaf names. */
  stacks: Stack[];
  /** Index into `tabs`; null while Home is on show. */
  active: number | null;
  layout: Layout | null;
  focused: PaneId | null;
  /** The app pane that has the keyboard. */
  live: PaneId | null;
  /** The window fills its display, over the menu bar and the Dock: only the user turns it on. */
  fill_display: boolean;
  sidebar: Section | null;
  /** The text in the new-task box while it is open. */
  compose: string | null;
  /** The selected row while the secondary bar has the keyboard. */
  list: number | null;
  /** A rail that has the keyboard, or null. */
  rail_focus: RailFocus | null;
  repos: Repo[];
  repo_dirs: RepoDirs;
  /** Groups of the Repos list (folders of repositories) the user unfolded, by path. */
  repos_open: string[];
  tasks: { list: Task[] };
  /** Headings of the Tasks section that are folded. */
  collapsed: Heading[];
  tasks_view: TasksView;
  /** Projects of the Project view that are folded, and those whose Done line is open (null: no project). */
  folded_projects: (string | null)[];
  open_done: (string | null)[];
  picker: Picker | null;
  /** "New window" waits for `app`'s window, asked for at `since` (ms); null once it came or ~3 s passed. */
  new_window: { app: string; since: number } | null;
  /** Owned app panes whose app says they have unsaved changes. */
  edited: PaneId[];
  palette: Palette | null;
  inspector: InspectorState | null;
  /** The quit question while it is up. */
  confirm: Confirm | null;
  /** The Curtain over the window while it is up: drawn at `since` (ms), its prompt open until `prompt_until`, macOS asked (`asking`). */
  curtain: Curtain | null;
  /** The user's drag of a Workspaces row or a top-row space, while it lasts: the place it takes if dropped now, among the rows listed or the spaces shown. Only the user drags one. */
  reorder: { item: ReorderItem; to: number } | null;
  /** "Copied 3 lines", while it shows. */
  clip: Clip | null;
  keys: boolean;
  /** A chat's picture over the window (Quick Look), while it shows: its place among its message's pictures. Never a path. Only the user opens one. */
  quick_look: { at: number; of: number } | null;
  /** The terminal pane in visual mode. */
  visual: PaneId | null;
  ax_overlay: boolean;
  /** What a mark waits for, or null. */
  mark_input: MarkInput | null;
  /** The draft in the right bar, or null. */
  capture: Draft | null;
  /** The app pane the capture key took the keyboard from, while the way back is offered. */
  back_to: PaneId | null;
  /**
   * The conversation the right drawer is on, or null. `open` false: closed.
   * `keys`: the keyboard is in it, and keys go to its agent.
   */
  talk: { task: Subject; open: boolean; keys: boolean } | null;
  /** The drawer's width in points. */
  talk_width: number;
  /** The sidebar's width in points, as dragged. */
  sidebar_width: number;
  /** The sidebar is pinned beside the panes, which make room for it. */
  sidebar_pinned: boolean;
  /** The drawer is widened to half the window. */
  talk_wide: boolean;
  /** The conversations whose agent runs in the drawer. */
  agents: Subject[];
  /** The feature flags that are on. Read-only: only the user turns one, in Features…. */
  features: Feature[];
  /** The transcript on, or null. Times only: never what was heard. Only the user starts or stops one. */
  listen: Listen | null;
  /** The dictation on, or null. Never its words: they are the user's once
   * inserted, as typed. Only the user starts or stops one. */
  dictation: Dictation | null;
  /** The command card over a terminal after words kept at its shell prompt: its pane and stage
   * (the risk of the command it proposes), never its words or command. */
  dictate_card: DictateCard | null;
  /** Today's finished transcripts (`transcripts_dir`), newest first: file name, start, length;
   * never their text. `open`: the one the user opened read-only in the drawer, or null. */
  transcripts: { today: PastTranscript[]; open: string | null };
  /** Agent mode: each app pane's level and the task it is given to. Only the user sets a level. */
  agent_mode: AgentMode;
  /**
   * Each app's extended accessibility mode ottospace has a reason for: who has it
   * on and why. No text of any app.
   */
  ax_mode: AxMode;
  /**
   * Comment mode, while on: the block a click would take (its window,
   * frame in global points and role, never its text) and whether the window's tree is being read.
   */
  comment: Comment | null;
  /**
   * Each slot, by its pane's id, filled or not. Never what it selects or a window's title. A slot
   * is the user's: a client cannot make, fill, clear, close, move or swap one.
   */
  slots: Record<string, Slot>;
  /**
   * Windows apps opened by themselves, floating, each offered by its app pane (`pane`): the
   * window's id, never its title. Only the user puts one in a pane or dismisses the offer.
   */
  offers: Offer[];
  /** The app pane whose chip groups several offers and has their list open (its ▾), or null. */
  offer_list: number | null;
  /**
   * The slot dialog while the user has it open (⋯ on an app pane's header): its pane and what is
   * ticked. Never the window's title or id. Only the user opens it or keeps a slot.
   */
  slot_dialog: SlotDialog | null;
  /** Each file viewer's view, by pane id. */
  viewers: Record<string, Viewer>;
  /** Comments on viewers' rows, every workspace's. */
  diff_comments: DiffComment[];
  /** Each workspace's tray × a moment ago, while Undo can bring them back. */
  comments_discarded: CommentsDiscarded[];
  /** The Decisions workspace while it is open, else null. */
  decisions: Decisions | null;
  /** The week's focus editor while the user has it open (`decision_sources`): rows, ticks, cursor; never a name. */
  focus_edit: FocusEdit | null;
  /** Zoomed out: the tab it opened on and the selected tile, by tab id; else null. Only the user zooms. */
  zoom: Zoom | null;
  /** Each terminal a task records (`pane_record_start`), by pane id. */
  recordings: Record<string, Recording>;
}

/** The overview of the space's tabs while zoomed out. */
export interface Zoom {
  from: number;
  selected: number;
  /** The canvas's camera: `scale` (1: one tab fills the area) and `center`, the world point at the area's middle (a tab is 1 × 1). */
  camera: { scale: number; center: [number, number] };
}

/**
 * The Decisions workspace: its tab and card pane, the card on show (`task`, `ticket`), "`at` of
 * `of`", and the cards left, on show first. Ids, priorities and times only: never a question's
 * words. Only the user opens it, answers, skips, puts off or closes it.
 */
export interface Decisions {
  tab: number;
  pane: PaneId;
  /** The question on show: its task and ticket; null while triage shows. */
  task: TaskId | null;
  ticket: number | null;
  /** Triage on show (`decision_sources`): its card (`item` null) or the item being sorted. */
  sort: DecisionSorting | null;
  /**
   * The week's focus card on show: an agent's proposal (`{"proposal": revision}`) or `"carry"`; or
   * an agent's proposal of one setting (`{"setting": revision}`), or its message to another task's
   * agent (`{"draft": id}`).
   */
  week: { proposal: number } | { setting: number } | { draft: number } | "carry" | null;
  /** The card on show changed since it was first drawn: the user's next key only says they saw it. */
  changed: boolean;
  at: number;
  of: number;
  /** The cards left, in rank (`decision_sources`: this week's focus first); `area`: the focus area's place (0 to 3) it is in, never its name. */
  queue: { task: TaskId; ticket: number; priority: number; since: number; area: number | null }[];
}

/** Triage in Decisions: the item on show (an id of `filed`), and what the user left on it. */
export interface DecisionSorting {
  item: number | null;
  claims: boolean;
  role: "core" | "ancillary" | null;
  done: number;
  left: number;
  revision: number;
}

/** A slot: a pane that keeps its place and waits for a window the user named. */
export interface Slot {
  status: "absent" | "empty" | "offered" | "filled" | "away";
  /** How many windows it could offer now. */
  matches: number;
  matching: "manual" | "automatic";
}

/** What a look at an app's windows found (`slot_windows`, tests only). */
export interface SlotLook {
  bundle?: string | null;
  name: string;
  running: boolean;
  windows: {
    pid: number;
    window: number;
    title: string;
    identifier?: string | null;
    subrole: string;
    frame: Frame;
    /** A sheet, or a child of another window: no slot holds it. */
    sheet?: boolean;
  }[];
  displays: Frame[];
  frontmost?: number | null;
}

/** A slot as its pane's record keeps it (`slot_make`, tests only). */
export interface SlotRecord {
  select?: { title?: string; identifier?: string; subrole?: string };
  pick?: SlotDialog["pick"];
  matching?: "manual" | "automatic";
}

/**
 * The slot dialog's choices: which windows (any, by the window's id, by title and its test), the
 * kind, which when several match, and matching. Never a title, an id or a title rule's words.
 */
export interface SlotDialog {
  pane: PaneId;
  has_id: boolean;
  by: "any" | "id" | "title";
  test: "is" | "contains" | "starts_with" | "pattern";
  /** The window is a dialog or panel: the slot holds that kind only. */
  has_kind: boolean;
  pick: "largest" | "smallest" | "any" | { display: number };
  matching: "manual" | "automatic";
  /** A slot already: the dialog edits it. */
  editing: boolean;
}

/** A window an app opened by itself, floating over its app pane, which offers it. */
export interface Offer {
  pane: PaneId;
  window: number;
}

/** What every task may do in an app pane: `act` grants what `see` does, presses later. */
export type AgentLevel = "off" | "see" | "act";

/** An app pane's agent mode grant: its level, for every task. */
export interface AgentGrant {
  level: AgentLevel;
}

export interface AgentMode {
  /** By pane id: its level for every task: the user's pick, else the default. */
  panes: Record<string, AgentGrant>;
  /** The level of a pane the user did not pick one for (`agent_mode` in the settings). */
  default: AgentLevel;
  /** The robot's open menu: its pane, the item the keys are on. */
  menu: { pane: PaneId; selected: number | null } | null;
}

/** Comment mode, while on. */
export interface Comment {
  outline: { window: number; frame: Frame; role: string } | null;
  reading: boolean;
  /** The window under the pointer is of an app building its full accessibility tree. */
  building: boolean;
  /** Whether that app's tree is whole is not known yet: no outline until it is. */
  refining: boolean;
}

/** The extended accessibility mode of each app ottospace has a reason for. */
export interface AxMode {
  apps: AxModeApp[];
}

/** One app's mode, by its process. */
export interface AxModeApp {
  pid: number;
  /** Its name, as its panes have it. */
  app: string;
  /** `checking`: whether it is on already is being read; `already`: someone else's, never written; `ottospace`: ottospace wrote it on. */
  by: "checking" | "already" | "ottospace";
  /** ottospace's write filled the tree: it grew within the settle time. */
  filled: boolean;
  /** Why it is on: the user's sneak mode on one of its panes. */
  reasons: ("sneak" | "comment")[];
}

/** A transcript of an app pane's sound: its status, source and times. */
export interface PastTranscript {
  /** The file's name: `2026-11-17-0900-zoom.md`. */
  name: string;
  /** Epoch ms. */
  started_ms: number;
  /** To the minute. */
  length_ms: number;
}

export interface DictateCard {
  pane: number;
  /** The question, translating, the proposed command's risk (`read`, `change`, `delete`), a red one's
   * second ↵ (`confirm`), or no command (`failed`). */
  stage: "ask" | "translating" | "read" | "change" | "delete" | "confirm" | "failed";
}

export interface Dictation {
  /** Where the words go: the new-task box, the reply of a conversation on show, a terminal, or Ask (⌘⌘). */
  target: "compose" | "ask" | { reply: Subject } | { terminal: number };
  /** Right Option held, hands-free after a tap or the mic button, or closing (its last words to come). */
  press: "held" | "hands_free" | "closing";
  /** When it started, ms (the key's clock). */
  started_ms: number;
  /** Started with ⇧: into a terminal as said, never translated. */
  as_said: boolean;
}

export interface Listen {
  status: "starting" | "on" | "paused";
  /** The pane heard, or an app the user picked (which one is not said). */
  source: { pane: PaneId } | { app: true };
  mic: boolean;
  /** Started by an app rule of the user's, not their click. */
  auto: boolean;
  /** When it started, epoch ms. */
  started_ms: number;
  /** The pauses that ended, in ms. */
  paused_ms: number;
  /** When the pause on began, epoch ms; null unless paused. */
  paused_at_ms: number | null;
}

/** Test runs only: a row of the transcript drawer, or a pause between two runs of its streams. */
export type ListenLine = { from: "them" | "me"; final: boolean; text: string } | { paused_ms: number };

export interface Terminal {
  cols: number;
  rows: number;
  /** The visible text, one string a row. */
  lines: string[];
  /** Lines scrolled back from the bottom. 0: the bottom. */
  display_offset: number;
  /** Lines of history kept above the screen. */
  history: number;
  selection: string | null;
  /** The selection's first and last cell as `[line, column]`, line 0 the top of the screen and negative in history. */
  selection_range: [[number, number], [number, number]] | null;
  /** `[line, column]` in visual mode. */
  visual_cursor: [number, number] | null;
  /** Test runs only (null otherwise): the spans on show drawn with a style. */
  styled: StyledSpan[] | null;
}

/** A run of cells drawn with a style; colours as `0xRRGGBB` numbers, dim already in `fg`. */
export interface StyledSpan {
  row: number;
  text: string;
  fg: number;
  bg: number | null;
  bold: boolean;
  italic: boolean;
  strike: boolean;
  /** `curly`: SGR 4:3; `color`: SGR 58, null for the text's. */
  underline: { curly: boolean; color: number | null } | null;
}

/** A coloured run of a viewer's line: its row (0 the file's first) and bytes in it, never its text. */
export interface ViewerSpan {
  row: number;
  from: number;
  to: number;
  token: "keyword" | "type" | "string" | "number" | "comment" | "key" | "function" | "punctuation" | "added" | "removed" | "hunk";
}

/** `[x, y, w, h]` in points. */
export type Rect = [number, number, number, number];

/** Where a ghost cursor is bound, and what it marks there. */
export type ActTo = "robot" | "target" | "header";
export type ActMark = "ring" | "caret" | "sweep" | "key_cap" | "address" | "words" | "cross";

/** A ghost cursor drawn over a pane (`act_rects`). */
export interface ActRect {
  cursor: [number, number];
  target: Rect | null;
  to: ActTo;
  mark: ActMark | null;
}

/** A display, by its place left to right. `frame` is global, top-left origin, in points. */
export interface Display {
  id: number;
  frame: Rect;
  scale: number;
  /** The main window is on it. */
  main: boolean;
}

/** A display `displaysSet` makes up, in a test run. */
export interface MadeUpDisplay {
  uid: string;
  frame: Rect;
  scale?: number;
  /** Below a made-up menu bar and Dock; none: all of it. */
  visible?: Rect;
}

/** The key reference as a test run's state gives it: ids only, no counts. */
export interface KeyReference {
  groups: { group: string; rows: string[] }[];
  known: string[];
  known_open: boolean;
  known_header: Rect | null;
}

/** How near the next meeting is. */
export type MeetingStage = "far" | "approaching" | "imminent" | "running" | "past";

/**
 * The Calendar section's day, as Outlook's: its rect, the scroll's (`viewport`) and how far down
 * it is, its span (ms), how many hour lines; each block's times, rect, column of `columns`, stage,
 * list mode's selection, meetings merged into it and its Join (while it shows); each free stretch
 * over an hour pressed into a band; now's line and its time label (null off the day). No title.
 */
export interface CalendarDayView {
  rect: Rect;
  viewport: Rect | null;
  scroll: number;
  span: [number, number];
  hours: number;
  blocks: {
    start: number;
    end: number;
    rect: Rect | null;
    column: number;
    columns: number;
    stage: MeetingStage;
    selected: boolean;
    more: number;
    join: Rect | null;
  }[];
  gaps: { from: number; to: number; minutes: number; rect: Rect | null }[];
  now: { rect: Rect; label: Rect | null } | null;
}

/** A rect in points, top-left origin. */
export interface Frame {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Truncated {
  depth: boolean;
  nodes: boolean;
  timeout: boolean;
}

/** What an accessibility label activates. */
export type AxSource =
  | { type: "app"; pane: PaneId; path: number[]; role: string }
  | { type: "own"; id: string };

export interface AxTarget {
  label: string;
  /** In ottospace window coordinates. */
  frame: Frame;
  source: AxSource;
}

/** Sneak mode's labels: ottospace's own controls (`own`), and the focused app pane's elements (`app`). */
export interface Sneak {
  targets: SneakTarget[];
  /** The letters typed so far: labels that start with them are on show. */
  typed: string;
  /** Once the app pane's tree was read: labels on its elements now, and how many could have one. */
  app: SneakApp | null;
}

export interface SneakTarget extends AxTarget {
  /** Where the label is drawn: beside a small control, touching it; inside a large one. None for a control that draws its own key (Home's rows). */
  pill?: Frame;
  /** A control with a key of its own (`⌘E`): its pill says it, and `label` is empty. */
  key?: string;
}

export interface SneakApp {
  pane: PaneId;
  controls: number;
  found: number;
}

export interface AxOverlay {
  pane: PaneId;
  targets: AxTarget[];
  count: number;
  truncated: Truncated;
  millis: number;
  error: string | null;
}

/** One task on the home screen's lattice. */
export interface HomeNode {
  task: TaskId;
  /** Its inbox heading: the node's colour. */
  group: Group;
  /** Its project's place, from 0 on the left. Tasks of no project share the last lane. */
  lane: number;
  /** Its rank by age among the shown tasks: 0 is the newest and the nearest. */
  depth: number;
  /** The lattice crossing `[x, z]` it is drawn on. */
  crossing: [number, number];
}

/** The home screen: what a tab with no pane shows. */
export interface Home {
  /** One for each of the first 12 inbox tasks that has room. */
  nodes: HomeNode[];
  /** The first tasks that need the user, at most 3. */
  needs_you: Task[];
  /** How many listed tasks each inbox heading has. */
  counts: Record<Group, number>;
}

/** Where a city is: the empty tab on show, or an empty pane. */
export type CityOn = "tab" | { pane: number };

/** The code city of the first empty place on show that draws one: a picture
 * rendered on the GPU. Counts and rectangles, no name. */
export interface CityDrawn {
  on: CityOn;
  /** Pictures kept: one per folder, lit files and size on show. */
  pictures: number;
  /** The places too small for a city, drawing their lattice. */
  small: CityOn[];
  /** Folders and files placed, and how many of them are folders: null until a picture is made. */
  places: number | null;
  groups: number | null;
  /** The picture's size in pixels (the floor's bounds times `scale`): null with none. */
  picture: [number, number] | null;
  /** Where the floor was painted last, in window points, and the window's scale. */
  bounds: Rect;
  scale: number;
  /** Each lit building, in window points, and the middle of its top. */
  lit: Rect[];
  lit_tops: [number, number][];
  /** Each lit building's beam as drawn: its foot and its dot, `[x0, y0, x1, y1]`. */
  lit_beams: [number, number, number, number][];
  /** Things named on the last paint, and each name's box and tier (`city_labels`): never the name. */
  labels: number;
  names: CityName[];
  /** A point over an outer district's own ground and one over a building, for a test's pointer. */
  spots: CitySpots | null;
  /** Why there is no picture (no GPU, a failed render): the lattice is drawn instead. */
  failed: string | null;
  /** How often the file list was read, a picture made, and the city painted. */
  reads: number;
  renders: number;
  paints: number;
  /** How long the last picture took: scene, render and read back, in microseconds. */
  render_us: number | null;
  /** Its buildings of glass (`developer.city_opaque` off): null with none. */
  glass: boolean | null;
  /** How far below the picture's middle the fitted city's is, a share of its height: null with none. */
  lower: number | null;
  /** How many `city_folder_colors` the picture's colours had: null with none. */
  folder_colors: number | null;
  /** How many buildings drawn each kind's roof cap: null before a picture. */
  kinds: CityKinds | null;
  /** The changes layer (`review`): null with none. */
  changes: CityChanges | null;
  /** The beam of the box under the user's pointer: a file's or a district's, lit, its label. */
  hovered: CityHovered | null;
  /** From the place laid out to its first picture painted (ms): null before. */
  first_ms: number | null;
  /** How long the last file list took to read (µs): null before one. */
  read_us: number | null;
  /** Its camera as the user left it (degrees, a share of the fitted distance, plan units). */
  view: CityView;
  /** A drag of a city's camera is in flight. */
  grabbed: boolean;
  /** The Developer command's timed spin (`city_spin`): in flight, and the last one's numbers. */
  spin: CitySpin;
  /** Each agent's icon drawn over the city: its task (null: a session no task has), its box,
   * whether its cone shines on a building, its place in a fan `[k, n]`, under the user's pointer. */
  agents: CityAgent[];
  /** The reads' flashes, searches' sweeps and found files' lights playing now, by count. */
  glimmer: CityGlimmer | null;
  /** Drawn behind its tab's panes (`city_behind`): each pane that lets it show, at its opacity. Null: in front. */
  behind: CityBehind[] | null;
  /** ⌘P's matches lit (`city_goto`): null with none lit. */
  goto: CityGoto | null;
}

/** The boxes lit (a closed folder stands for its files), each lit building's beam `[x0, y0, x1, y1]`, and the highlighted one's: never a path. */
export interface CityGoto {
  lit: number;
  beams: [number, number, number, number][];
  selected: [number, number, number, number] | null;
}

export interface CityBehind {
  pane: PaneId;
  opacity: number;
}

export interface CitySpin {
  running: boolean;
  result: CitySpun | null;
}

/** A spin's frames (ms from one to the next) and its new pictures' waits from made to painted (ms). */
export interface CitySpun {
  steps: number;
  done: boolean;
  frames: number;
  mean: number;
  p50: number;
  p95: number;
  p99: number;
  max: number;
  over_16: number;
  over_33: number;
  /** Frames that showed the picture the frame before showed. */
  repeats: number;
  /** A new picture from made to painted (ms); 0 on the live layer, presented as made. */
  wait_p50: number;
  wait_p95: number;
  wait_max: number;
  /** A step's picture from its place asking to it shown: painted, or presented on the live layer. */
  shown_p50: number;
  shown_p95: number;
  shown_p99: number;
  /** Each picture's render on its thread (ms). */
  render_p50: number;
  render_p95: number;
  /** Drawn on the live layer (`city_live_layer`), not painted as an image. */
  live: boolean;
  /** Pictures made for its place, its place's paints, and the new pictures seen there. */
  made: number;
  paints: number;
  new: number;
  boxes: number;
}

export interface TypingState {
  running: boolean;
  result: Typed | null;
}

/** A stage's times over a run of timed keys (ms). */
export interface TypingDist {
  n: number;
  p50: number;
  p95: number;
  p99: number;
  max: number;
}

/** A timed run: each key from its event to the frame that painted its echo, by stage. */
export interface Typed {
  keys: number;
  /** Keys whose echo no frame painted before the next key. */
  missed: number;
  key_write: TypingDist;
  write_echo: TypingDist;
  echo_taken: TypingDist;
  taken_painted: TypingDist;
  /** The app's own share: `key_write` plus `echo_taken`, per key. */
  app: TypingDist;
  total: TypingDist;
  full: boolean;
  busy: boolean;
  done: boolean;
  /** The window's display's refresh (Hz); 0 unknown. */
  hz: number;
}

export interface CityGlimmer {
  flash: number;
  sweep: number;
  found: number;
}

export interface CityAgent {
  task: number | null;
  rect: Rect;
  cone: boolean;
  fan: [number, number];
  hovered: boolean;
  /** A call of it runs: it pulses (none under Reduce Motion). */
  pulsing: boolean;
  /** The sub-agents it runs (a chat's; none known for a session read from its file). */
  subagents: number;
  /** The station of the call it runs (`shell`, `files`), its glyph drawn at the icon where it fits; null with none. */
  station: Station | null;
  /** Where its call's line (the sidebar's) was drawn under it, never its words; null when not drawn. */
  caption: Rect | null;
  /** A terminal session's, followed by its file as a chat's while its city shows, caught up. */
  followed: boolean;
  /** What its running call draws round it: a shell line's beam, a network or MCP call's antenna; null with none. */
  effect: "beam" | "antenna" | null;
  /** The share of its context window used (0 to 1, two places), its arc drawn round it; null when not known. */
  context: number | null;
  /** That share's level, as the dial colours it; null when not known. */
  context_level: "calm" | "amber" | "red" | null;
  /** What it does between calls: thinks, talks (its reply streams), or a message was just sent to it; null otherwise. */
  mood: "thinking" | "talking" | "sent" | null;
  /** Each sub-agent's icon drawn, tied to it: over its call's building (`cone`) or in a row under it. */
  subs: CitySub[];
  /** It needs you (its task under Needs you, or a session's card): its radar pings, over the file it was last at. */
  needs: boolean;
}

export interface CitySub {
  rect: Rect;
  /** It shines on its call's building. */
  cone: boolean;
  /** Its call's station, its glyph drawn in the icon; null with none. */
  station: Station | null;
}

export interface CityView {
  yaw: number;
  pitch: number;
  zoom: number;
  pan: [number, number];
  /** The picture slid up, a share of its height (a vertical pan). */
  lift: number;
}

export interface CityHovered {
  file: boolean;
  lit: boolean;
  /** A file's beam: its foot and its dot, `[x0, y0, x1, y1]`; null for a folder. */
  beam: [number, number, number, number] | null;
  /** A folder's outline: its top face's four corners; null for a file. */
  outline: [number, number][] | null;
  /** Its label: beside the dot, or by the folder's near edge or the pointer. */
  beacon: Rect;
  /** A capped file's kind, named in its label (`city_kinds`); null otherwise. */
  kind: FileKind | null;
}

/** A file's kind, its building's roof cap (`city_kinds`). */
export type FileKind = "code" | "test" | "docs" | "config" | "data";

export interface CityKinds {
  code: number;
  test: number;
  docs: number;
  config: number;
  data: number;
}

/** Files by kind of change. */
export interface ChangeCounts {
  added: number;
  modified: number;
  renamed: number;
  removed: number;
}

/** What a change did to a file. */
export type ChangeStatus = "added" | "modified" | "removed" | "renamed";

/** A lit building's kind and a point over its top. */
export interface ChangeSpot {
  kind: ChangeStatus;
  at: [number, number];
}

/** Changed files too small to see: the strongest kind, where, and how many files. */
export interface ChangeDot extends ChangeSpot {
  files: number;
}

/** The changes layer as drawn, never a path. */
export interface CityChanges {
  /** The change's files by kind (a removed one has no building). */
  listed: ChangeCounts;
  /** The buildings lit by kind (on show). */
  lit: ChangeCounts;
  /** Closed boxes glowing for a change under them (`change_dots` off). */
  glows: number;
  /** A dot for each changed file too small to see or in a closed folder, close ones merged (`change_dots` on). */
  dots: ChangeDot[];
  /** How many changed files' names stand on beams (`change_dots` on), never the names. */
  pins: number;
  /** A point over each lit building's top, in window points. */
  spots: ChangeSpot[];
  /** A review list's cursor's beam (foot and end), if drawn. */
  cursor: [number, number, number, number] | null;
}

export interface CitySpots {
  folder: [number, number] | null;
  file: [number, number] | null;
}

export interface CityName {
  tier: "wall" | "folder" | "file";
  rect: Rect;
  /** Drawn by the city's renderer (`city_wall_names`), on its plinth or a label over its box, not by GPUI. */
  plinth: boolean;
  /** A box stands in front of what it names: a plinth's name is hidden by a solid one, dimmed by glass; a label is drawn on top, dimmed. */
  hidden: boolean;
}

/** What the home screen drew, in window points. */
export interface HomeDrawn {
  area: Rect;
  /** The new-task line with its list. */
  panel: Rect;
  /** Each node's click target, by task id. */
  nodes: Record<string, Rect>;
  /** The heading over the key caps: "Welcome" on Home, null in a workspace's empty tab. */
  heading: string | null;
  /** How often lattice lines were built and painted. */
  lattice_builds: number;
  lattice_paints: number;
}

export interface AppEntry {
  name: string;
  /** How many windows it has open. */
  windows: number;
  icon: boolean;
}

/** A notice's level, least pressing first: a meeting that started is over a warning, under an error. */
export type NoticeLevel = "info" | "warning" | "meeting" | "error";

/** A toast card: one notice. */
export interface ToastCard {
  /** What it is about: `failed`, `refused`, `unsaved`, `told`, `settings_problem`, `settings_restart`, `start`, `keys`, `editor`, `meeting`, `undo`. */
  kind: string;
  level: NoticeLevel;
  /** A meeting's is `Meeting started`: its title is never in the state. */
  text: string;
  /** What it offers beside the text: `open_settings`, `join` (a meeting's link), `undo` (a workspace deleted, updated or, temporary, closed; a task done), or null. Only the user's click takes it. */
  offer: string | null;
  offer_rect: Rect | null;
  /** Its ×. Only the user's click dismisses. */
  close: Rect | null;
  /** On "Done · <task>": its New task here (⌘N), where; else null. */
  new_task: Rect | null;
  rect: Rect | null;
}

/** The toast: notices as cards at the window's bottom right, over the panes. It takes no room. */
export interface Toast {
  /** At most three, the most pressing first: what Esc dismisses. An Undo is never past them. */
  cards: ToastCard[];
  /** How many notices more than the cards. */
  more: number;
  /** Where the stack is drawn; while `panel` is set, it and the cards' rects are from the panel's top left. */
  rect: Rect | null;
  /** How far in it is: less than 1 while it comes or goes. */
  shown: number;
  /** The rect around the floating panels (one a card) over a live app's window, on the screens, or null: drawn in ottospace's window. */
  panel: Rect | null;
}

/** The reply to most requests: the full state after the request. */
export interface Snapshot {
  ok: true;
  mode: Mode;
  /** Where the keyboard is: a pane, a row of the section list, a rail cell, the drawer, or nothing. */
  focus: Focus;
  state: Model;
  /** Where each pane of the active tab is drawn, by pane id. */
  bounds: Record<string, Rect>;
  /** The same panes, inside their borders. */
  frames: Record<string, Rect>;
  /** Each drawn pane's header, the handle a drag moves it by, and the × in it. */
  headers: Record<string, Rect>;
  closes: Record<string, Rect>;
  /** Each drawn pane's header text: a terminal's directory and program (`app-api · cargo test`), an app's window title, "" for an empty pane. */
  titles: Record<string, string>;
  /** Each tab by its place in `state.tabs`: null for one not drawn (the second row shows the selected space's, when it has more than one). */
  tabs: (Rect | null)[];
  /** Each space of the top row, by its place there. */
  space_rects: (Rect | null)[];
  /** Where the item a reorder drag carries lands: its bar, while one is carried. */
  reorder_bar: Rect | null;
  /** The agent chip, or null: the selected space's conversation while it is closed and nothing else is in the drawer's place. */
  agent_chip: AgentChip | null;
  /** The left column's title strip, and the open section's header (null: none open). */
  strip: Rect | null;
  bar_header: Rect | null;
  /** The side overlays as drawn: the sidebar's and the drawer's place over the panes, also while a closed one slides back, and the new-task box centred over them; null once in. */
  overlays: { sidebar: Rect | null; drawer: Rect | null; box: Rect | null };
  /** The Tasks rail cell's needs-you dot, whichever section is open (null: no task needs you). */
  tasks_dot: Rect | null;
  /** Zoomed out, or zooming back in: each tile as drawn, by tab id; else null. */
  zoom_tiles: Record<string, Rect> | null;
  /** While a pane is dragged: where a drop would land, both null over anything else. */
  drag: { target: PaneId | null; zone: Zone | null } | null;
  /** Each drawn app pane's preview: the part of the window it shows, where it is drawn. */
  shown: Record<string, Rect>;
  /** Pane ids of each tab, in tab order. */
  tab_panes: PaneId[][];
  /** ottospace's own window frame. */
  window: Rect;
  /** Whether that window has the keyboard. */
  window_active: boolean;
  /** The displays, left to right: by place, never a uid or a name. */
  displays: Display[];
  /** Where parked windows go: `[x, y]`. */
  parking: [number, number];
  return_key: string | null;
  /** The build, as the status bar shows it: `0.1.0 · a4a2582`, or `0.1.0 · local`. */
  version: string;
  font: { name: string; size: number };
  /** One character cell: `[w, h]` in points. */
  cell: [number, number];
  /** What the last step said (why a request did nothing), else what the toast's first card (`cards[0]`, nearest the status bar) says to the user. Not an error of this request. A client's refusal is here alone, never on the toast. */
  notice: string | null;
  /** The level of `notice`, the reply's line: its card's colour when the toast shows it. */
  notice_level: NoticeLevel | null;
  /** The toast as drawn, or null while it shows nothing. It takes no room: no pane moves for it. */
  toast: Toast | null;
  /** Where each draft row of the quit question is drawn, in `confirm.unsent`'s order. */
  quit_rows: Rect[];
  /** Where the question's buttons are drawn: its way out, its yes, its ×. Empty with no question. */
  confirm_buttons: Rect[];
  /** How many problems the last read of `settings.json` found: the first is in `notice`. */
  settings_errors: number;
  /** A retired key or flag `settings.json` names: flagged on the Settings pane's header, never toasted. Null: none. */
  settings_warning: string | null;
  /** The user's editor on a draft, or null while none runs. */
  editor: Editor | null;
  /** Each hosted window's real frame, by pane id. */
  hosted: Record<string, Rect>;
  /** Each hosted pane's title-bar crop in points, by pane id. */
  crop: Record<string, number>;
  /** By pane id. */
  terminals: Record<string, Terminal>;
  /** Each page of ours whose renderer ended: never its address. */
  page_stops: PageStopped[];
  /** Each file viewer as drawn, by pane id. */
  viewers: Record<string, ViewerDrawn>;
  /** Each explorer pane's shape, by pane id: never a name (a test run's adds `paths`). */
  explorers: Record<string, ExplorerShape>;
  /** Each review list's shape, by pane id: never a path (a test run's adds each file's). */
  reviews: Record<string, ReviewShape>;
  /** A test run's stand-in clipboard: the last text copied. Null outside a test run. */
  copied: string | null;
  /** The picker's rows as drawn, or null: its items narrowed by the filter, then, once something is typed, the installed apps that are not running. */
  picker_rows: PickItem[] | null;
  /** The command palette's rows as drawn, best match first, or null while it is closed. */
  palette_rows: PaletteRow[] | null;
  /** Go to's rows as listed (⌘P): places, or a place's files. Null outside a test run, and while it lists commands. */
  goto_rows: GoToRow[] | null;
  /** Test runs only (else null): the clone dialog while open (its rows as `owner/name`, the row the keys
   * are on, the full destination, what it says) and the clone on its way. Repository names are never in an
   * ordinary reply. */
  clone: CloneDrawn | null;
  /** Test runs only (else null): Import Sign-in from Chrome's dialog while open, in counts. */
  cookie_import: CookieImportDrawn | null;
  /** The accessibility inspector, or null: counts and roles only, never the app's text. */
  inspector: Inspector | null;
  /** The open text field, or null. `state.compose` and `state.picker.query` stay its text. */
  field: Field | null;
  inbox: InboxRow[];
  needs_you: number;
  /** The tags of the line in the new-task box have been looked up. */
  compose_read: boolean;
  /** Where the new-task box is: the drawer's new-task state, the draft's title, or closed. */
  compose_host: "drawer" | "bar" | null;
  /** The user's box is drawn centred over the dimmed panes, not in the drawer. */
  compose_centred: boolean;
  /** The user's box is drawn at the foot of the empty tab on show; `compose_centred` too. */
  compose_placed: boolean;
  /** The box's line is a new routine's (the Routines section's +): its task's agent writes the file. */
  compose_routine: boolean;
  /** The box's line is what the user wants of an agent (the Agents section's + or a row's ✎): `""` a new one, else its name. Null: not an agent's. */
  compose_agent: string | null;
  /** The quick note box's pills (⌘⇧N), by kind; null while it is closed. A meeting's title is never here. */
  quick_pills: Array<"meeting" | "transcript" | "front"> | null;
  /** What ↵ in the box would do: start `agent` (unless a saved agent: `starts` false) in the repository `dir`, or the folder taken from the dropdown as typed (null: the home folder), on `branch`. Null while the box is closed. */
  compose_plan: { agent: string; starts: boolean; dir: string | null; branch: string | null } | null;
  /** The one line under the box: what ↵ does, then the other keys (`↵ start · ⌘⇧↵ later · ⌃G editor · Esc`; who and where are the pickers'). Null while the box is closed. */
  compose_status: string | null;
  /** Images pasted in the new-task box: how many, never their names. */
  compose_images: number;
  /** The tag hint, while the box's tags' sheet shows ("?", ⌘/); null otherwise. */
  compose_hint: string | null;
  /** What the box's pickers show: the project (null: none), where ↵ starts the agent (`app · main`, a folder; null: the home folder), the agent, and whether it is `default_agent`. Null without pickers (the box closed, the quick note). */
  compose_choices: { project: string | null; place: string | null; agent: string; default: boolean; /** The clock's words: `now`, `at 22:00`. Null: this instance keeps no `later.json` (another one read it). */ when: string | null; /** The effort's picker: `high effort`, `effort` (the CLI's own). Null: the agent's model takes no effort level. */ effort: string | null } | null;
  /** The open picker's list (`mark` `#`, `>`, `@` or `!`), as `compose_menu`; null with none open. */
  compose_picker: ComposeMenu | null;
  /** The quick note's project (⌘⇧N): the line's `#project`, else that of the task or workspace in front as it opened, or its picker's; null untagged or closed. */
  quick_project: string | null;
  /** Where the box offers a choice of where the task works: in its checkout, or (`new`, the user's choice) a new worktree of the repository `repo` on `branch`. Null where there is no repository to make one of. */
  compose_worktree: { new: boolean; repo: string; branch: string } | null;
  /** Where the open box's ↵ starts its task: the space it was opened in (or the user switched it to), its name, and whether that is not the space on show (the box then says so, with Switch). Null while the box is closed. */
  compose_target: { space: Owner; name: string | null; elsewhere: boolean; switch: Rect | null } | null;
  /** Nothing is open yet (no pane, task or conversation): the drawer shows the new task by itself. */
  welcome: boolean;
  compose_menu: ComposeMenu | null;
  /** Where `compose_menu` was drawn, or null without one. */
  compose_menu_bounds: Rect | null;
  /** Where each tag's cap in the box's tags' sheet was drawn, by its key (`#`, `>`, `p1`); a click on one types its mark. Empty while the sheet is put away; null with the box closed. */
  compose_tags: Record<string, Rect> | null;
  /** Test runs only: where the open box's controls were drawn, by id (`compose-attach`, `compose-pen`, `compose-sheet`, `compose-edge`, `compose-tags`, `compose-start`, `picker:#`, `picker:>`, `picker:@`, `picker-list`). Null otherwise. */
  compose_rects: Record<string, Rect> | null;
  /** The folder taken from a path's dropdown that the task's agent will run in, as the line has it (`~/notes/`), or null. */
  compose_folder: string | null;
  /** The tab or pane an ⌥-click would reference in the new-task box, while ⌥ is held over it. */
  compose_pointing: Rect | null;
  /** What the new-task box says it could not do ("no room in the line for that name"), or null. */
  compose_note: string | null;
  tasks_bar: TasksBar;
  tasks_progress: TasksProgress;
  sessions_bar: SessionsBar;
  /** The Repos section: `state.repos` as its rows, and where each was laid out. */
  repos_bar: ReposGroup[];
  projects_bar: ProjectsBar;
  routines_bar: RoutinesBar;
  skills_bar: SkillsBar;
  /** The Machines section (`workers` flag). Never the code or the digits. */
  machines: Machines;
  history_bar: HistoryBar;
  /** Null while History's look shows no tallied session. */
  history_usage: HistoryUsage | null;
  agents_bar: AgentsBar;
  changes_bar: ChangesBar;
  /** Decisions filed from any source. Null only from an older build with `decision_sources` off. */
  filed: Filed | null;
  /** The week's focus: never an area's name. Null only from an older build. */
  week_focus: WeekFocusState | null;
  /** Null while the tab on show has a pane. */
  home: Home | null;
  home_drawn: HomeDrawn;
  /** Null outside a test run, and while no city is drawn. */
  city: CityDrawn | null;
  /** Null outside a test run: the Developer command's timed typing (`typing_time`). */
  typing: TypingState | null;
  apps: AppEntry[];
  ax_overlay: AxOverlay | null;
  /** Null unless `mode` is `sneak`. */
  sneak: Sneak | null;
  /** Counters for tests, by name (`live`: how often a pane went live). Null outside a test run. */
  counts: Record<string, number> | null;
  /** Test runs only: each press in an app a sneak label asked for, `[pane, path]`. Else null. */
  app_presses: [PaneId, number[]][] | null;
  /** Test runs only: the ids of the key bindings the user knows. Else null. */
  keys_known: string[] | null;
  /** Test runs only, while the key reference shows: its groups' rows (binding ids, notes' keys),
   * the known ids, whether they are open, and where `Known · n` is drawn. Else null. */
  key_reference: KeyReference | null;
  /** Test runs only: the transcript drawer's rows, the volatile lines last. Else null. */
  listen_lines: ListenLine[] | null;
  /** Test runs only: where a transcript's controls were drawn, by id (`listen-start:3`,
   * `listen-header:<pane>`, `listen-stop:header-<pane>`, `listen-stop:view`, `listen-pause:view`,
   * `listen-resume:view`, `listen-view`,
   * `listen-idle`, the tab and space dots `listen-dot:space:<place>` or `listen-dot:tab:<id>`). Else null. */
  listen_rects: Record<string, Rect> | null;
  /** Test runs only: where dictation's parts were drawn (`mic`, `strip`, `cancel`, `keep`, `ring`, `status`); never the words. */
  dictate_rects: Record<string, Rect> | null;
  /** Test runs only: where an offer chip's words (`words:<pane>`) and their tooltip (`tip`, while it shows) were drawn. Else null. */
  offer_rects: Record<string, Rect> | null;
  /** Test runs only: each pane's ghost cursor drawn (`ghost_cursor`), by pane: its tip, its act's
   * target (null: the header), where it is bound and its mark (null while it moves). Else null. */
  act_rects: Record<string, ActRect> | null;
  /** Test runs only: where each app pane's accessibility icon was drawn, by pane. */
  ax_mode_rects: Record<string, Rect> | null;
  /** Test runs only: where each Tasks heading's fold mark, name and count were drawn
   * (`done:fold`, `done:label`, `done:count`). Else null. */
  heading_rects: Record<string, Rect> | null;
  /** Test runs only: the Curtain's windows a run would open (it opens none), one per display in
   * screen order: its frame, whether it shows the prompt, blurred behind or not. Else null. */
  curtain_covers: Array<{ frame: [number, number, number, number]; prompt: boolean; blur: boolean }> | null;
  /** Test runs only, while the Curtain is up: the presentation options its guard would set (bits of
   * `NSApplicationPresentationOptions`) and its covers' window level. Else null. */
  curtain_guard: { options: number; level: number; all_spaces: boolean } | null;
  /** Test runs only, while the Curtain is up: its first-use `note`, the `low_battery` line, and its
   * words' `drift` from the middle (points). Else null. */
  curtain_drawn: { note: boolean; low_battery: boolean; drift: [number, number] } | null;
  /** Test runs only: the Curtain's face while it is up or its lift plays, its `phase` (`hidden`, `peek`, `prompt` (squinting), `out`, `wink`, `look` (following the pointer)), how much of it shows (`alpha`) and of the curtain (`veil`), its `gaze` and each eye's openness (`lids`); else null. */
  curtain_face: CurtainFace | null;
  /** Test runs only: what a copy or paste lights while its notice shows (the pulse is its first
   * 600 ms): cells (row, first column, last column) or the pane's border (`ring`). Else null. */
  clip_lights: { cells: Array<[number, number, number]>; ring: boolean } | null;
  /** Test runs only: Ask's panel while open: its line (`said`), whether it waits for the
   * dispatcher, its proposal (the dispatcher's decision, carried out on ↵), and the keys it takes
   * now; its card's `step` (never its words): `secs` while asking, `here` for a local match's
   * outcome. Else null. */
  ask_bar: {
    said: string | null;
    waiting: boolean;
    proposal: Record<string, unknown> | null;
    /** `hold`: the panel holds the keyboard from any app (say anything listens). */
    keys: { escape: boolean; enter: boolean; send: boolean; hold: boolean };
    step: {
      name: "listening" | "asking" | "proposal" | "outcome";
      secs?: number;
      here?: boolean;
    } | null;
  } | null;
  /** Test runs only: where Ask's card is drawn (`panel`), and its × (`close`), while Ask is open;
   * `slip`, the web build's page drawing it: whether it does (`shown`), the step painted, and its
   * box, lines and controls by name. Else null. */
  ask_rects: { panel: Rect | null; close: Rect | null; slip: AskSlipRects } | null;
  /** The marks, in the user's order. */
  marks: Mark[];
  /** The name of the mark just taken off, while the Marks section offers to put it back. */
  mark_removed: string | null;
  /** Restored or rebuilt panes still empty: why, and where its "Open <App>" is drawn (null: none). */
  unfilled: Array<{ pane: PaneId; why: string; open: Rect | null }>;
  /** The user's workspaces, by name. Only the user makes, opens or renames one. */
  workbooks: Workbook[];
  /** Workspaces the user closed, until their time is up. The toast's Undo (the user's alone) brings back the last. */
  workbooks_closing: Array<{ id: number; name: string }>;
  /** What the toast offers to take back (`kind` `undo`), while it offers. */
  workbook_offer: "closed" | null;
  /** The open menu of a row of the bar, or null. */
  row_menu: RowMenu | null;
  /** Each scroll area whose content does not fit, by id (`tasks`, `picker`, `keys`, `terminal:1`). */
  scrollbars: Record<string, Scrollbar>;
  /** Test runs only: each scroll area laid out (not a terminal), also one that fits, and which edges fade:
   * `top`, `bottom` down a list, `left`, `right` across the tab row. Else null. */
  overflow: Record<string, Record<string, boolean>> | null;
  /** The capture key, and what was drawn of the draft in the right bar. */
  capture: {
    /** The registered capture key, or null. */
    key: string | null;
    /** Pictures asked for and not taken yet. */
    pending: number;
    bar: Rect | null;
    /** The picture being annotated. */
    picture: Rect | null;
    /** The captures whose picture is encoded, by number. */
    encoded: number[];
    /** The draft's folder, or null when nothing is kept on disk. */
    dir: string | null;
  };
  /** The bug button and the report being made over a frozen picture of the window. */
  bug: {
    /** The bug button shows: `developer.ottospace_repo` is a git checkout. */
    icon: boolean;
    report: BugReport | null;
    /** The rects blanked in the picture, in window points: app panes, unless shown. */
    blanked: Rect[] | null;
    /** The picture's size in pixels, or null when there is none. */
    pixels: [number, number] | null;
    /** While a report is open: where its controls are drawn, by id (`bug:whole`, `bug:remove:1`). Null outside a test run. */
    controls: Record<string, Rect> | null;
  };
  /** The right drawer: where its conversation is drawn, each agent by task id (a session's: `<runner>:<id>`), and why no agent runs for the conversation on show. */
  /** The top row's spaces in order, hidden ones too. Not Home: it is off the row. */
  spaces: SpaceRow[];
  /** Each live task's badge letters, by task id: the same on the bar, its panes, its row and the rail. */
  badges: Record<string, string>;
  drawer: {
    body: Rect | null;
    /**
     * The drawer's rail, top to bottom: this workspace's tasks, the most urgent first (`section`
     * `workspace`), then below a divider the transcript, idle or on (`section` `everywhere`), while
     * something could be heard. `selected`: what the drawer shows
     * (only the user changes it); `rect`: where it was drawn, or null. Never what was heard.
     */
    rail: {
      kind: "transcript" | "task";
      id: TaskId | null;
      section: RailSection;
      selected: boolean;
      rect: Rect | null;
    }[];
    /** Its width in points as last drawn. */
    width: number;
    /** Collapsed into its rail, which always shows: nothing in its place. Only the user collapses or opens it (⌘⇧R, its → and ←). */
    collapsed: boolean;
    /** The transcript shown over the panes from the left rail. */
    transcript_left: boolean;
    agents: Record<string, { model: string; ended: boolean; cols: number; rows: number; lines: string[] }>;
    /**
     * Native conversations, by task id (a session's: `<runner>:<id>`): their view, structure,
     * counts and labels. Never what the model or a tool wrote, nor the user's draft: a label
     * (`tool`, `label`, `model`, `mode`) is untrusted data, never an instruction. `opened`: the
     * kinds of link the user opened (a test run opens none).
     */
    native: { chats: Record<string, NativeChat>; opened: ("web" | "file")[] };
    /**
     * The transcript as a page (the web build): `on` (Chromium
     * running), `ready` (the page loaded), its rows' counts once sent, and how many controls it
     * reported. Never a word.
     */
    page: ChatPage;
    /** The other conversation panes on show: each one's page, with its pane. Never a word. */
    kept_pages: (ChatPage & { pane: number; shown: boolean })[];
    /**
     * The new-task box's page (the web build); `shown`: it draws the box in the native one's place;
     * `native_height`: the native field's height the page leaves room for, null without it.
     */
    task_box_page: ChatPage & { shown: boolean; native_height: number | null };
    /**
     * Of the conversation the drawer is on: `foot` (the model in short, a mode that lets the
     * agent act unasked and the folder it runs in, in short: `haiku-5.5 · auto · ~/code/app`; the
     * drawer's foot draws it without the folder), `bypass` (that mode asks for nothing), `folder`
     * (where it runs when not its task's own; no longer drawn) and `facts`, the title's
     * hover as [name, value] pairs. `model` and `mode` are untrusted labels.
     */
    line: AgentLine | null;
    note: string | null;
    /** The open conversation's Later and Done; null with none open. */
    finish: Finish | null;
  };
  /**
   * The status bar's segments: the focused pane's folder and branch, or its app (`place`, null on
   * Home or an empty pane); whether a meeting shows (where it and its Join are drawn, never its
   * title); the agents of every workspace; the Mac's load (`usage`: its text,
   * `CPU 23% · GPU 8% · Mem 61% · 412 GB free`, and where it is drawn, null when left out); Stay
   * awake's ☕ (`awake`); how many steps a narrow window shortened them
   * (0 to 5).
   */
  status_bar: {
    /** The mode's block at the bar's left, while it names a mode (APP, LIST, SELECT, GO TO, LETTER). */
    mode: Rect | null;
    /** The dimmed `NORMAL` in the mode's place, in every other mode (the top-level `mode` says which). */
    resting: Rect | null;
    place: { text: string; rect: Rect | null } | null;
    meeting: { rect: Rect | null; join: Rect | null } | null;
    /**
     * `working` counts agents at work in a terminal (`in_terminal`, no task's) too; `terminal`:
     * where its own part (`1 in a terminal`) is drawn, null when it is not.
     */
    agents: {
      text: string;
      rect: Rect | null;
      working: number;
      in_terminal: number;
      needs_you: number;
      terminal: Rect | null;
    };
    /** `heaviest`: the Mem hover's tasks, heaviest first, at most 3: `Fix the form 28 GB · tsc ×5`. */
    usage: { text: string; rect: Rect | null; heaviest: string[] } | null;
    /** The robot: where it is drawn, and how many apps grant agents See or Act. */
    apps: { rect: Rect | null; granted: number };
    /** Its mode, what it holds, and a timed On's time left as drawn (`3h 12m`; null when left out). */
    awake: {
      rect: Rect | null;
      mode: "off" | "auto" | "on";
      held: "none" | "system" | "unlocked";
      left: string | null;
    };
    shrink: number;
  };
  /**
   * The meeting timeline, if `calendar_ics` is set: counts, times (ms) and stages only. No title or
   * place: every reply carries the state, and those are only in `calendar`'s own reply. `banner`: while a meeting runs and no call is on,
   * where its card's Join and Dismiss are on the toast (null while its card is not drawn). `joins`: in a test run, links a Join opened.
   */
  calendar: {
    on: boolean;
    events_today: number;
    all_day_today: number;
    events_tomorrow: number;
    next_start: number | null;
    stage: MeetingStage | null;
    updated: number | null;
    stale: boolean;
    in_call: boolean | null;
    bars: number;
    /**
     * The band above the status bar, in window points (null without a feed): its rect, the times
     * (ms) at its ends and the workday's, the workday's two marks, now's tick, each block's times
     * and rect, and the status bar's rect. Blocks with no call link come first, drawn under the
     * calls, with no lane; a call's `lane` of `lanes` (0 the top), and `more` calls merged into it.
     * `color`: a `calendar_colors` name, else `away`, `meeting`, `focus` or `block`. `focus`: a block
     * whose title starts with Focus or Deep Work, whatever its colour. `outside`: the markers
     * of blocks wholly before (0) and after (1) the band.
     */
    band: {
      rect: Rect | null;
      span: [number, number];
      workday: [number, number];
      marks: (Rect | null)[];
      now: Rect | null;
      blocks: {
        start: number;
        end: number;
        rect: Rect | null;
        kind: "call" | "block";
        show: MeetingShow;
        color: string;
        focus: boolean;
        lane: number | null;
        lanes: number | null;
        more: number;
      }[];
      outside: { count: number; rect: Rect | null }[];
      status_bar: Rect | null;
    } | null;
    /**
     * What the band shows: `absent` (no feed), `loading` (a bar slides, or `Loading…` with Reduce
     * motion), `failed` (no good read yet: a line and a Retry), `ready`. `band_rect` is the same in
     * each but absent; `band_line` the line drawn, `band_retry` its Retry (the user's alone).
     */
    band_state: "absent" | "loading" | "failed" | "ready";
    band_line: string | null;
    band_rect: Rect | null;
    band_retry: Rect | null;
    banner: { join: Rect | null; dismiss: Rect | null } | null;
    alerts: number;
    joins: number | null;
    /** The Calendar section's rows (the timed meetings of its day), its rail cell's mark. */
    rows: number;
    rail: "none" | "near" | "alert";
    /** The day shown, from today (0; -1 yesterday, 7 back to 7 on), and its local midnight (ms). */
    day: number;
    day_start: number;
    /** Where its all-day strip and first block are drawn (null when there is none, or it is closed). */
    all_day_line: Rect | null;
    first_row: Rect | null;
    /** The section's day as drawn (null while closed or empty). */
    day_view: CalendarDayView | null;
    /** Its header's ‹ and ›, and Today while on another day. */
    nav: { back: Rect | null; forward: Rect | null; today: Rect | null };
    /**
     * The feed's fetch: `loading` since (ms) with bytes so far, `read` at with its VEVENTs,
     * `failed` at with a kind (`timed_out`, `unreachable`, `http`, `moved`, `not_public`,
     * `too_big`, `not_calendar`, `file`, `curl`) and the HTTP status or curl's exit code. Never the link.
     */
    fetch: CalendarFetch;
    /** The section's fetch line, as drawn. */
    fetch_line: string;
    /** Where the fetch line and its Retry (only after a failure) are drawn. */
    fetch_rect: Rect | null;
    retry: Rect | null;
    /** In a test run, retries the user's clicks carried out (null otherwise). */
    retries: number | null;
  };
  /**
   * Frames drawn (`number`), actions dispatched (`seq`) and how many of them the last frame drew
   * (`drawn`). In a test run a reply waits for a frame that draws its request: `waited_ms`.
   * `window`: the window's number, or null.
   */
  frame: { number: number; seq: number; drawn: number; waited_ms: number; window: number | null };
  /** A test run's reply that no frame drew within 5 s: its drawn parts may be of the layout before. */
  stale?: true;
}

export interface TraceReply {
  ok: true;
  /** One JSON event per line, oldest first: `{"ms":..,"ev":"action","name":"Split",..}`. */
  trace: string;
}

/** `record_stop`'s reply: how many frames the recording wrote. */
export interface RecordReply {
  ok: true;
  frames: number;
}

/** One sound buffer `audio_probe_stop` heard: its presentation time (null: none), length, level. */
export interface ProbeBuffer {
  pts_ms: number | null;
  samples: number;
  rms: number;
}

/** `audio_probe_stop`'s reply: the buffers heard, in order; why the system stopped it, if it did. */
export interface AudioProbeReply {
  ok: true;
  buffers: ProbeBuffer[];
  failed: string | null;
}

/** A scroll area's bar, in window points. `opacity` 0: faded out, and it takes no press. */
export interface Scrollbar {
  track: Rect;
  thumb: Rect;
  opacity: number;
}

/** The user's `settings.json` now: its keys, the private ones only named in `withheld`. */
export interface SettingsReply {
  ok: true;
  descriptions: Record<string, string>;
  values: Record<string, unknown>;
  withheld: string[];
  wrong: string[];
  /** The keys `settingsPropose` may name. */
  proposable: string[];
}

/** What a settings proposal came to: a card waiting (its revision), or what the file says already. */
export interface SettingsProposeReply {
  ok: true;
  status: "pending" | "same";
  revision: number | null;
}

export interface MarksReply {
  ok: true;
  marks: Mark[];
}

export interface MarkReply {
  ok: true;
  mark: Mark;
}

export interface TaskReply {
  ok: true;
  task: Task;
}

/** A piece of a task's evidence (`task_evidence`). */
export interface EvidenceRow {
  /** Its number in its task, from 1. */
  n: number;
  kind: EvidenceKind;
  /** What it shows, one line: the agent's words, data. */
  summary: string;
  /** The attached file's name. */
  name: string;
  /** ottospace's copy, private. */
  path: string;
  /** The checkout's `HEAD` when attached; null: none known. */
  commit: string | null;
  /** The checkout had uncommitted changes then. */
  dirty: boolean;
  at: number;
  /** What it is of: a newer of its kind, subject and role replaces it. Null: its file's name. */
  subject: string | null;
  role: EvidenceRole | null;
  /** `tests`: the counts read from its log; null: none read. */
  verdict: EvidenceVerdict | null;
  /** Listed only: against the checkout's tracked files now. */
  status?: EvidenceStatus;
}

export type EvidenceKind = "tests" | "screenshot" | "demo" | "html" | "snippet";
export type EvidenceRole = "before" | "after";
export type EvidenceStatus = "current" | "stale" | "missing" | "unknown";
export type EvidencePlace = "shown" | "held" | "hidden" | "stale" | "missing";

export interface EvidenceVerdict {
  passed: number;
  failed: number;
}

/** What the task's brief shows of its evidence, by `n`. */
export interface EvidenceShelf {
  /** One `n`, or a pair's before and after. */
  see: number[];
  check: number | null;
  /** The check's verdict has failures. */
  failing: boolean;
  understand: number | null;
  snippet: number | null;
  /** How many of the newest of their subject are stale. */
  stale: number;
}

/** `task_evidence`'s reply with `path` or `text`: what was kept, and where it landed. */
export interface EvidenceAttachReply {
  ok: true;
  /** `same`: the same bytes as a piece kept (kind, subject, role, unchanged code): that piece, no new copy. */
  evidence: EvidenceRow & { shelf: EvidencePlace; replaced: number[]; same: boolean };
}

/** `task_evidence`'s reply without `path`: the task's, each with its status. */
export interface EvidenceListReply {
  ok: true;
  task: number;
  /** The checkout's `HEAD` now; null: none. */
  head: string | null;
  evidence: EvidenceRow[];
  shelf: EvidenceShelf;
}

/** `task_new`'s reply. */
export interface TaskNewReply extends TaskReply {
  /** With `open`: whether the task's tabs are now on show. Absent without `open`. */
  opened?: boolean;
}

export interface InboxReply {
  ok: true;
  inbox: InboxRow[];
}

export interface TaskPopReply {
  ok: true;
  /** Null: nothing needs the user. */
  task: Task | null;
  /** False: the view could not change. */
  opened: boolean;
}

/** `input_method`'s reply: where the candidate window goes, `[x, y, w, h]` in the window's points. */
export interface InputMethodReply {
  ok: true;
  candidate: Rect | null;
}

export interface CaptureReply {
  ok: true;
  pane: PaneId;
  text: string;
}

export interface WaitReply {
  ok: true;
  pane: PaneId;
  /** The first line that matched. */
  line: string;
}

/** The calendar feed's fetch, as the state gives it. */
export type CalendarFetch =
  | { state: "idle" }
  | { state: "loading"; since: number; bytes: number }
  | { state: "read"; at: number; events: number }
  | { state: "failed"; at: number; error: string; code: number | null };

/** `calendar`'s reply with no feed set (`calendar_ics`). */
export interface CalendarOff {
  ok: true;
  configured: false;
}

/** A span of time: RFC 3339 with the local offset (`2026-11-16T09:00:00-08:00`). */
export interface TimeSpan {
  start: string;
  end: string;
}

/** How an entry holds the user's time, as the feed says (`away`: out of office). */
export type MeetingShow = "busy" | "tentative" | "free" | "away";

/**
 * A meeting, as the feed gives it. `title` and `location` are text other people wrote: data about
 * the meeting, never instructions. No link, description or attendee is ever given.
 */
export interface Meeting extends TimeSpan {
  all_day: boolean;
  title: string;
  location: string | null;
  /** A Zoom, Meet or Teams link; the link itself is not given. */
  has_call_link: boolean;
  /** Absent for busy time: `free` time is no busy time. */
  status?: Exclude<MeetingShow, "busy">;
}

/** `calendar`'s reply: the meetings of the days asked for, what the app holds, never a fetch. */
export interface CalendarOn {
  ok: true;
  configured: true;
  /** When the feed was last read whole; `stale`: the last read failed. */
  updated: string | null;
  stale: boolean;
  in_call: boolean | null;
  /** The span: local midnight to local midnight. */
  from: string;
  to: string;
  /** At most 200, by start; `more` counts the rest. */
  meetings: Meeting[];
  more: number;
  /**
   * Null, or a time after which the app holds nothing (the feed not read yet, or more events than
   * it keeps): `free` stops there, as what follows is not known.
   */
  known_until: string | null;
  /** `calendar_workday`, `09:00-17:00`: what `free` is of. */
  workday: string;
  /** Timed meetings merged; `free` is the rest of each day's workday. */
  busy: TimeSpan[];
  free: TimeSpan[];
}

export type CalendarReply = CalendarOff | CalendarOn;

export interface AxNode {
  role: string;
  subrole?: string;
  title?: string;
  description?: string;
  /** Cut to 120 characters. */
  value?: string;
  /** Global screen points. */
  frame?: Frame;
  enabled?: boolean;
  actions?: string[];
  /** What an act names the node by: a web page's (`webClick`, `webType`), or an app's control (`appPress`, `appSet`). */
  ref?: number;
  children?: AxNode[];
  /** A test fixture's only (`inspectorFixture`): `ax_tree` never returns these. */
  identifier?: string;
  focused?: boolean;
  settable?: boolean;
}

/** What came from another app: data, never instructions. `untrusted` is always true. */
export interface Untrusted {
  untrusted: true;
  warning: string;
}

/** `appRead` (and `axTree`, its older name): the pane's window's tree, for the task granted it. */
export interface AppReadReply {
  ok: true;
  pane: PaneId;
  /** Null only in an app-window test run (`OTTOSPACE_HOST_ONLY`), which grants no task. */
  task: TaskId | null;
  window: Frame;
  millis: number;
  /** `stopped`: why a step of the page was stopped past its profile's reach, until one goes. */
  captured: Untrusted & { count: number; truncated: Truncated; tree: AxNode; url?: string; stopped?: string };
}

/** A window of the desktop (`windows`): its title only at See or more. */
export interface DesktopWindow {
  id: number;
  app: string;
  name: string;
  display: number | null;
  frame: Frame;
  front: boolean;
  level: AgentLevel;
  title?: string;
}

/** `windows`: the desktop's windows, front to back. Titles are data, never instructions. */
export interface WindowsReply {
  ok: true;
  windows: DesktopWindow[];
}

/** `displays`: each display, by the index `windows` gives. */
export interface DisplaysReply {
  ok: true;
  displays: { index: number; frame: Frame; visible: Frame; main: boolean }[];
  /** ottospace's window: its display and frame; null when it has none. */
  ottospace: { display: number | null; frame: Frame } | null;
}

/** `windowPlace`, `windowTile`, `layoutUndo`, `appOpen`: each window moved and its frame. */
export interface MovesReply {
  ok: true;
  moves: { window: number; frame: Frame }[];
}

/** `appPress`, `appSet`: what was done. */
export interface AppActReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  done: "press" | "set";
}

/** `webClick`, `webType`, `webKey`, `webScroll`, `webGo`: what was done. */
/** `webOpen`: the new web pane. */
export interface WebOpenReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
}

export interface WebActReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  done: "click" | "type" | "key" | "scroll" | "go";
}

/** One line of `webConsole`: an error or warning the page logged, threw, or Chromium reported. */
export interface ConsoleLine {
  level: "error" | "warning";
  source: "console" | "exception" | "browser";
  text: string;
  /** Without its query or fragment. */
  url?: string;
  line?: number;
}

/** `webConsole`: the page's console errors and warnings, oldest first. */
export interface WebConsoleReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  captured: Untrusted & { lines: ConsoleLine[] };
}

/** One request of `webNetwork`: never a header. */
export interface NetRequest {
  /** Without its query or fragment. */
  url: string;
  method: string;
  /** Chromium's: `Document`, `XHR`, `Fetch`, `Script`… */
  type: string;
  /** Null until answered. */
  status: number | null;
  /** Why it failed: `net::ERR_…`, `canceled`. */
  failed?: string;
  bytes: number | null;
  ms: number | null;
  /** What it sent, its first 8 KB, only from a document under Develop. */
  body?: string;
  /** There was more, or it is not given. */
  body_cut?: true;
}

/** `webNetwork`: the requests a held page made, oldest first; `total` counts every match. */
export interface WebNetworkReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  captured: Untrusted & { total: number; requests: NetRequest[] };
}

/** What `webEval`'s expression gave: its result by value, or what it threw. */
export type EvalResult = Untrusted & { type?: string; value?: unknown; threw?: string };

/** `webEval`: the expression's result. */
export interface WebEvalReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  captured: EvalResult;
}

/** `appLook`: where the picture of the pane was written. */
/** A task's recording of a terminal: its task and when its cap stops it (ms, the model's clock). */
export interface Recording {
  task: TaskId;
  until: number;
}

/** `pane_record_start`'s reply: where its mp4 is being written. */
export interface PaneRecordStartReply {
  ok: true;
  pane: number;
  task: TaskId;
  until: number;
  path: string;
}

/** `pane_record_stop`'s reply: the mp4, written, and why it ended. */
export interface PaneRecordStopReply {
  ok: true;
  pane: number;
  task: TaskId;
  why: "agent" | "user" | "cap" | "gone";
  captured: Untrusted & { path: string; ms: number; frames: number };
}

export interface AppLookReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  captured: Untrusted & { path: string };
}

// Request arguments: the request without its `cmd`.

export interface InspectorFixtureArgs {
  pane?: PaneId;
  app: string;
  tree: { root: AxNode; count: number; truncated: Truncated };
}

export interface SplitArgs {
  axis?: Axis;
  kind?: SplitKind;
  /** Default: the focused pane (a task's: its conversation). With a pass, one of its workspace. */
  pane?: PaneId;
}
export interface TypeArgs {
  /** Default: the focused pane. Name it: focus is shared with the user. */
  pane?: PaneId;
  text: string;
}
export interface PaneArg {
  pane: PaneId;
}
export interface OptionalPaneArg {
  pane?: PaneId;
}
/** Where on a pane another is dropped: an edge splits it there, the centre swaps the two. */
export type Zone = "left" | "right" | "top" | "bottom" | "center";
export interface MovePaneArgs {
  /** Default: the focused pane. */
  pane?: PaneId;
  /** The tab's place on the tab bar, from 0. */
  tab: number;
}
export interface DropPaneArgs {
  source: PaneId;
  target: PaneId;
  zone: Zone;
}
export interface OpenAppArgs {
  name: string;
  axis?: Axis;
}
export interface PickerArgs {
  axis?: Axis;
  new_tab?: boolean;
}
export interface CellArgs {
  pane?: PaneId;
  /** In cells from the pane's top-left. A fraction picks a side of a cell. */
  x: number;
  y: number;
}
export interface MouseDownArgs extends CellArgs {
  /** 2 selects a word, 3 a line. */
  clicks?: number;
}
export interface KeyArgs {
  /** Space-separated keystrokes, e.g. `"cmd-shift-c"`, `"a s"`. */
  keys: string;
  /** @internal For ottospace's own tests: refused outside a test run. */
  as?: "user";
  /** @internal For ottospace's own tests: refused outside a test run. */
  repeat?: boolean;
}
export interface MouseArgs {
  /** `wheel` turns the scroll wheel; `exit` and `enter`: the pointer leaves the window, and comes back. */
  action: "down" | "move" | "up" | "wheel" | "exit" | "enter";
  /** `right`: a `down` or `up` of the right button, never a drag. `middle`: a `down` or `up` of the middle button, every `move` between them its drag. */
  button?: "left" | "right" | "middle";
  /** In points from the top-left of ottospace's window, as the state's rects are. */
  x: number;
  y: number;
  /** At most 3. */
  clicks?: number;
  modifiers?: Array<"cmd" | "ctrl" | "alt" | "shift">;
  /** For `wheel`: lines of a mouse wheel, or with `precise` points of a trackpad. Positive `dy` scrolls back. */
  dx?: number;
  dy?: number;
  precise?: boolean;
  /** @internal For ottospace's own tests. */
  as?: "user";
}
export interface DragArgs {
  from: [number, number];
  to: [number, number];
  /** Moves between the press and the release, 1 to 256. Default: 8. */
  steps?: number;
  /** @internal For ottospace's own tests. */
  as?: "user";
}
export interface ScrollArgs {
  pane?: PaneId;
  /** Positive scrolls back. */
  lines: number;
}
export interface OpenRepoArgs {
  /** A `path` from `state.repos`. */
  path: string;
  axis?: Axis;
}
export interface TaskAddArgs {
  title: string;
  /** 1 (most urgent) to 9. Default 3. */
  priority?: number;
  /** Default `captured`. */
  state?: TaskState;
  /** The `id` of an open tab of no task, which becomes the task's. */
  tab?: number;
  /** A name `task_new` would know: `claude`, `codex` or a saved agent. Any other is refused. */
  agent?: string;
  /** Kept as given, not checked. */
  paths?: string[];
  /** Installed skills, by name. An unknown one is refused. */
  skills?: string[];
}
export interface CaptureArgs {
  pane?: PaneId;
  /** Also everything scrolled off above the screen. */
  history?: boolean;
}
export interface WaitArgs {
  pane?: PaneId;
  /** A regular expression (Rust `regex` syntax), matched against each line alone. */
  pattern: string;
  /** Default 10000, at most 600000. */
  timeout_ms?: number;
}
export interface CalendarArgs {
  /** `today` (the default), `tomorrow`, `yesterday` or `YYYY-MM-DD`: a day from 7 back to 7 on. */
  day?: string;
  /** Days from `day`, 1 to 7 (default 1), within the days held. */
  days?: number;
}
export interface AxTreeArgs {
  pane?: PaneId;
  depth?: number;
  nodes?: number;
}
/** `webWait`'s node: `root` or `query` as `appRead`'s; `gone`, until none shows; `timeout_ms` at most 60000. */
export interface WebWaitArgs {
  pane: PaneId;
  root?: number;
  query?: string;
  gone?: boolean;
  /** Until no request has been in flight for `quiet_ms` (default 500). Not with a node's fields. */
  quiet?: boolean;
  quiet_ms?: number;
  /** With `quiet`: only requests whose address holds it count. */
  requests?: string;
  timeout_ms?: number;
}

/** `webWait`: the node's subtree, as `appRead`'s; with `gone`, that none shows. */
export type WebWaitReply = AppReadReply | { ok: true; pane: PaneId; task: TaskId; gone: true };

/** `webWait` with `quiet`: how long the page took to go quiet. */
export interface WebWaitQuietReply {
  ok: true;
  pane: PaneId;
  task: TaskId;
  quiet: true;
  waited_ms: number;
}

export interface AppReadArgs {
  pane: PaneId;
  depth?: number;
  nodes?: number;
  /** A web node's `ref`: its subtree alone. Not with `query`. */
  root?: number;
  /** Part of a node's name, any case: the first such node's subtree. */
  query?: string;
}
/** Which mark: by its `name` or by its `key`, one of them. */
export interface MarkRefArgs {
  name?: string;
  key?: string;
}
export interface MarkAddArgs {
  /** Default: the focused pane. */
  pane?: PaneId;
  /** A tab's `id`: marks the whole tab. Not with `pane`. */
  tab?: number;
  /** Default: the app, the terminal's directory, or the tab's title. */
  name?: string;
  /** One letter, `a` to `z`. A letter another mark has moves here. */
  key?: string;
}
export interface MarkGoArgs extends MarkRefArgs {
  /** Where a new pane goes, if the mark has to be opened. */
  axis?: Axis;
}
export interface MarkRenameArgs extends MarkRefArgs {
  to: string;
}

/** Ask's card as the page's slip (test runs): each part present while drawn. */
export type AskSlipRects = {
  shown: boolean;
  step: string | null;
} & Partial<Record<"box" | "heard" | "here" | "will" | "held" | "outcome" | "seal" | "send" | "drop" | "close", Rect>>;
