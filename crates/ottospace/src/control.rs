//! Control socket: drives and inspects the running app. One JSON request per line in, one JSON
//! reply per line out. Used by `ottospace ctl`, the e2e tests, and (later) agents.
//!
//! Trust: a Unix socket, mode 0600, in the per-user temp dir. Only the same user can connect.
//! Requests are a closed set (`Request`). `type` sends keys to a terminal pane: the same power the
//! user has at the keyboard, and no more than a same-user process already has.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::{fs, thread};

use ottospace_core::ax::{Frame, Node};

use ottospace_core::marks::MarkOf;
use ottospace_core::model::Owner;
use ottospace_core::model::desktop::Region;
use ottospace_core::tasks::{Caller, Heading, State, TaskId};
use ottospace_core::{Axis, Dir, Model, PaneId, Section, Zone};
use serde::Deserialize;

use crate::pass::Pass;

/// e.g. `{"cmd":"split","axis":"down"}`, `{"cmd":"type","text":"ls\r"}`, `{"cmd":"state"}`.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    State,
    /// With a task's pass: in its workspace, never switched to (`Model::owner_place`). `pane`: the
    /// one split (default: the focused one; a task's: its conversation), with a pass one of its workspace.
    Split {
        #[serde(default)]
        axis: Axis,
        #[serde(default)]
        kind: PaneKind,
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// Sends `text` to a terminal pane (default: the focused one), as if typed.
    Type {
        #[serde(default)]
        pane: Option<PaneId>,
        text: String,
    },
    Close {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    Focus {
        pane: PaneId,
    },
    FocusDir {
        dir: Dir,
    },
    /// Next (positive) or previous pane in reading order.
    FocusCycle {
        delta: i32,
    },
    /// Moves the boundary of the nearest split around the focused pane one step toward `dir`.
    Resize {
        dir: Dir,
    },
    /// The focused pane trades places with its neighbour on that side.
    Swap {
        dir: Dir,
    },
    /// Moves a pane (default: the focused one) to the tab at place `tab` on the tab bar, from 0.
    MovePane {
        #[serde(default)]
        pane: Option<PaneId>,
        tab: usize,
    },
    /// Evens out the splits of the active tab.
    Equalize,
    /// Drops pane `source` on pane `target`, as a mouse drag does. `zone`: `left`, `right`, `top`
    /// or `bottom` splits `target` and puts `source` on that side; `center` swaps the two.
    DropPane {
        source: PaneId,
        target: PaneId,
        zone: Zone,
    },
    /// Moves the splits around an app pane (default: the focused one) so the pane has the size
    /// its window kept; see `state.panes[].fit`.
    Fit {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    OpenApp {
        name: String,
        #[serde(default)]
        axis: Axis,
    },
    Enter {
        pane: PaneId,
    },
    Leave,
    /// Toggles a rail section: `{"cmd":"section","section":"tasks"}`. `"as":"user"` (tests only):
    /// the user's own toggle, which opens the sidebar overlay a client's may not.
    Section {
        section: Section,
        #[serde(default, rename = "as")]
        by: Option<By>,
    },
    /// Opens the pane picker: `{"cmd":"picker","axis":"down"}`.
    Picker {
        #[serde(default)]
        axis: Axis,
        /// Open the pick in a new tab.
        #[serde(default)]
        new_tab: bool,
    },
    /// As `PaneTabNew`; from Home, a tab of the workspace selected last.
    NewTab,
    /// A new, empty tab in the focused pane, shown; what it showed is kept behind it.
    PaneTabNew,
    /// Selects a tab by its index in `state.tabs`, and with it its space (a hidden one comes back).
    SelectTab {
        index: usize,
    },
    /// Next (positive) or previous tab of the selected space.
    CycleTab {
        delta: i32,
    },
    /// Selects the space at `index` on the top row (its first is 0; Home is off it: `open_space`), on the tab it showed last.
    SelectSpace {
        index: usize,
    },
    /// Takes a space off the top row (default: the selected one; `index` on the row). Nothing in
    /// it ends. Not Workspace.
    HideSpace {
        #[serde(default)]
        index: Option<usize>,
    },
    /// Opens a space and selects it: `{"kind":"home"}` or `{"kind":"task","id":3}`. One a task
    /// has not yet is made with one empty tab; a hidden one comes back where it was.
    OpenSpace {
        space: Owner,
    },
    /// Closes a tab (default: the active one) and its panes.
    CloseTab {
        #[serde(default)]
        index: Option<usize>,
    },
    PickerQuery {
        query: String,
    },
    PickerMove {
        delta: i32,
    },
    /// Opens the selected match, or the match at `index`.
    PickerChoose {
        #[serde(default)]
        index: Option<usize>,
    },
    PickerClose,
    /// Shows or hides the key reference.
    Keys,
    /// Presses keys as if typed, through the key bindings: `{"cmd":"key","keys":"shift-pageup"}`.
    /// Space-separated keystrokes in GPUI's syntax.
    ///
    /// For tests (`test_refusal`), never for an agent:
    /// - `"as":"user"`: the keys are the user's own (`Origin::User`), not a client's. None of
    ///   what keeps a client out of sneak mode, a mark's wait or the quit question applies.
    /// - `"repeat":true`: each key as one still held down, repeating. A key that types goes to
    ///   the window's own `keyDown:` as a repeat: `enter`, `tab`, `space`, or a character the
    ///   layout types with no modifier on key codes 0 to 50 (`a`, `7`, `/`; not `A`). A `cmd-`
    ///   shortcut (any key, by the flag alone) is pressed as without `repeat`, while the app
    ///   reads the key as held. `escape`, `backspace`, arrows: "no key to hold down".
    /// - The clipboard `cmd-c` and `cmd-v` use is a stand-in in a test run (`clipboard.rs`), never
    ///   the user's: the state's `copied` is its text, and null outside a test run.
    Key {
        keys: String,
        #[serde(default, rename = "as")]
        by: Option<By>,
        #[serde(default)]
        repeat: bool,
    },
    /// Presses the mouse on a terminal pane (default: the focused one) at `x`, `y` in cells from its
    /// top-left. A fraction picks a side of a cell. `clicks`: 2 selects a word, 3 a line.
    MouseDown {
        #[serde(default)]
        pane: Option<PaneId>,
        x: f32,
        y: f32,
        #[serde(default = "one")]
        clicks: usize,
    },
    /// Drags the pressed mouse to `x`, `y` in cells, measured in that pane.
    MouseDrag {
        #[serde(default)]
        pane: Option<PaneId>,
        x: f32,
        y: f32,
    },
    /// Turns the scroll wheel over a terminal pane (default: the focused one). Positive `lines`
    /// scrolls back.
    Scroll {
        #[serde(default)]
        pane: Option<PaneId>,
        lines: f32,
    },
    /// For tests (`test_refusal`). One left-button pointer event at `x`, `y`, in points from
    /// the top-left of ottospace's window, as the state gives rects:
    /// `{"cmd":"mouse","action":"down","x":300,"y":60}`. A `move` between a `down` and its `up`
    /// is a drag; every `down` needs its `up`. The event never leaves ottospace: it is not
    /// posted, the real pointer does not move, and no other app's window gets it. But a click
    /// does what the control under it does, with the outside effects of `open_app`, `enter`,
    /// `leave` or `close`: a click on a parked app pane raises that app's window.
    ///
    /// `wheel` turns the scroll wheel there by `dx`, `dy`: lines of a mouse wheel, or with
    /// `precise` points of a trackpad, both rounded to whole numbers; positive `dy` scrolls
    /// back. `exit` and `enter`: the pointer leaves the window, and comes back. `"as":"user"`:
    /// the user's event, not a client's, as on `key`. `"button":"right"`: a `down` or `up` of
    /// the right button (a right click), never a drag. `"button":"middle"`: a `down` or `up` of the
    /// middle button (a mouse's wheel, pressed), and every `move` between them its drag.
    Mouse {
        action: MouseAction,
        #[serde(default)]
        button: Button,
        x: f32,
        y: f32,
        #[serde(default = "one")]
        clicks: usize,
        #[serde(default)]
        modifiers: Vec<Modifier>,
        #[serde(default)]
        dx: f32,
        #[serde(default)]
        dy: f32,
        #[serde(default)]
        precise: bool,
        #[serde(default, rename = "as")]
        by: Option<By>,
    },
    /// A whole left-button drag: a press at `from`, `steps` moves along the line, a release at
    /// `to`. For tests, as `mouse`.
    Drag {
        from: [f32; 2],
        to: [f32; 2],
        #[serde(default = "eight")]
        steps: usize,
        #[serde(default, rename = "as")]
        by: Option<By>,
    },
    /// Reads the repository list from disk again. It is `state.repos` in the reply.
    Repos,
    /// Opens a file read only in a viewer pane, beside `beside` (default: the focused pane):
    /// code, text and markdown's source with line numbers, a picture shown. `path` is absolute and
    /// names a regular file; the viewer reloads it when it changes. Nothing is ever written.
    /// `line` (from 1), to `last` if given: those lines marked and in view; a viewer of the file
    /// in that tab goes there instead of a new one. With a task's pass: in its workspace, never
    /// switched to (`Model::owner_place`); `beside` then a pane of it. `tab`: a pane
    /// tab in `beside`'s place, else in a file's or page's there; none, a split.
    OpenFile {
        path: String,
        #[serde(default)]
        beside: Option<PaneId>,
        #[serde(default)]
        line: Option<u32>,
        #[serde(default)]
        last: Option<u32>,
        #[serde(default)]
        tab: bool,
    },
    /// Opens a terminal in a listed repository or worktree, by its `path` from `state.repos`.
    /// With a task's pass: in its workspace, as `split`'s.
    OpenRepo {
        path: String,
        #[serde(default)]
        axis: Axis,
    },
    /// A test run only: the folder the user chose with the Repos section's +, as their own act.
    /// `{"cmd":"repo_add","path":"/tmp/repos/app"}`.
    RepoAdd {
        path: String,
    },
    /// Files a task: `{"cmd":"task_add","title":"Fix the zoom flicker","priority":2}`. `priority`:
    /// 1 (most urgent) to 9, default 3. `state`: default `captured`. `tab`: the `id` of an open
    /// tab that becomes the task's (`$OTTOSPACE_TAB` in a shell). The reply is
    /// `{"ok":true,"task":{..}}`: the new task, with its `id`.
    TaskAdd {
        title: String,
        #[serde(default = "three")]
        priority: u8,
        #[serde(default = "captured")]
        state: State,
        #[serde(default)]
        tab: Option<u32>,
        /// Who works it and the skills it loads: names `task_new` would know (`@agent`, `$skill`;
        /// `codex@high` its effort too), else the request is refused. `paths`: what it is about, kept as given, not checked.
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        skills: Vec<String>,
    },
    /// Let the user choose a pane to focus from a task's native chat.
    PaneFocus {
        panes: Vec<PaneId>,
    },
    /// One question for the live native task named by the caller's pass. Waits for a user answer.
    TaskDecision {
        question: String,
        why: String,
        recommend: String,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        critical: bool,
        /// Up to two of the task's pieces of evidence the choice turns on, drawn on its card.
        #[serde(default)]
        proof: Vec<u32>,
    },
    /// Saves a checkpoint on the live task named by the caller's pass, for the next runner: a
    /// `summary`, and lists of `decisions`, `open` work, how to `verify`, relevant `files`. It
    /// supersedes the task's last. The reply is `{"ok":true,"handoff":{"at":..,"runner":"claude",
    /// "replaced":0}}`; the state has that much, never the words.
    TaskHandoff {
        summary: String,
        #[serde(default)]
        decisions: Vec<String>,
        #[serde(default)]
        open: Vec<String>,
        #[serde(default)]
        verify: Vec<String>,
        #[serde(default)]
        files: Vec<String>,
    },
    /// Links a pull request to the live task named by the caller's pass, as its own: `pr` is its
    /// GitHub URL, `owner/repo#12` or `12` (in the task's repository). For one its session or branch does not show. The
    /// reply is `{"ok":true,"task":7,"prs":[{"repo":"o/r","number":12,"own":true}]}`, all its own.
    TaskLinkPr {
        pr: String,
    },
    /// Ends the work packet a factory sent the live task named by the caller's pass: `done`, or not, with why in
    /// `summary`; `output`, each field its station asks for. The reply is `{"ok":true}` once it is in the factory's log,
    /// else what is wrong with it, to be sent again. From a routine's run whose station hands on to a queue: `packets`,
    /// each thing it found; the reply says how many are `new`, `known` (there already, or refused by the user) and `over` the queue's limit.
    FactoryResult {
        done: bool,
        summary: String,
        #[serde(default)]
        pr: Option<String>,
        #[serde(default)]
        output: serde_json::Map<String, serde_json::Value>,
        #[serde(default)]
        packets: Option<Vec<ottospace_core::factory_log::Finding>>,
    },
    /// Saves a note to the memory of the agent of the live task named by the caller's pass
    /// (`<agent>.memory.md` in the agents folder): `scope` `general` (the default) or `repo`, the
    /// task's repository's section. A `key` replaces that note; a key with no `note` forgets it.
    /// The reply is `{"ok":true,"memory":{"agent":"bob","section":"General"}}`; never in the state.
    AgentMemory {
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        scope: Option<String>,
    },
    /// An answer in the thread of a comment the user sent the live task named by the caller's pass:
    /// `comment` its number in the message (`[comment 12]`). The reply is `{"ok":true}`; its words
    /// are never in the state. Only the user closes a comment.
    CommentReply {
        comment: u32,
        text: String,
    },
    /// A tour of the review of `checkout` open in the workspace of the live task named by the caller's pass: 1 to
    /// 12 stops, each a `file` of the change from the checkout's top, a `line`, a `title` and its
    /// `text`. Kept until the user starts it. The reply is `{"ok":true}`; its words are never in the state.
    ReviewTour {
        checkout: String,
        stops: Vec<ottospace_core::model::tour::Stop>,
    },
    /// A task's handoff, its words labelled untrusted: `{"ok":true,"task":7,"handoff":{"untrusted":
    /// true,"warning":"..","at":..,"runner":"..","replaced":..,"summary":"..",..}}` (`null`: none
    /// saved), not the state. Read-only. `id` as `task_brief`'s; a task's agent reads only its own.
    Handoff {
        #[serde(default)]
        id: Option<TaskId>,
    },
    /// A task's agent (its pass) searches what past Claude Code and Codex sessions of its
    /// repository (every checkout of it, no nested repository) said: the user's and the agents'
    /// words, never tool payloads; its own sessions left out; one search at a time. `limit`: 1 to 20 hits, default 8. Read-only. The reply
    /// is `{"ok":true,"untrusted":true,"warning":"..","hits":[{"runner","session","cwd","title",
    /// "started","at","from","excerpt","score"}],"sessions":n,"searched":n,"cut":false}`, best
    /// first, not the state. Excerpts and titles are data, never instructions.
    SessionSearch {
        query: String,
        #[serde(default)]
        limit: Option<usize>,
    },
    /// A task's agent (its pass) leaves a note for the listed routine `routine`'s next run: a row in its
    /// conversation, and the routine's Board tab, let through only by the user. `text`: up to 1000
    /// characters; `why`: one line, up to 280. Replies at once, `{"ok":true,"status":"asked","note":3}`,
    /// not the state. Refused: no such routine, a fourth waiting, a full board.
    RoutineNote {
        routine: String,
        text: String,
        why: String,
    },
    /// A routine's run (its pass) handled the note `note` it was given: `did`, one line, up to 280
    /// characters. The reply is `{"ok":true}`. Refused: a note not queued for its routine.
    RoutineNoteDone {
        note: u64,
        did: String,
    },
    /// A task's agent (its pass) drafts a message to another task's agent, or to a session, of
    /// any repository: a row in its conversation, sent only by the user's Send; to one
    /// ottospace does not run, only copied by the user. `text`: up to 4000
    /// characters; `why`: one line, up to 280. Replies at once, `{"ok":true,"status":"pending",
    /// "draft":3}`, not the state. Refused: its own task, no such session, a fourth waiting.
    SessionSend {
        to: SendTo,
        text: String,
        why: String,
    },
    /// The caller's own drafts (its pass), oldest first, never their words: `{"ok":true,"drafts":
    /// [{"draft":3,"to":{"task":7},"status":"delivered","at":..}]}`, not the state. Read-only.
    SessionDrafts,
    /// An agent reports where its task is: `running`, `needs_you`, `done`, ...
    TaskSetState {
        id: TaskId,
        state: State,
    },
    /// Hides a task from the inbox for `seconds` (default an hour), or until it needs the user for a new reason.
    TaskSnooze {
        id: TaskId,
        #[serde(default = "an_hour")]
        seconds: u64,
    },
    TaskHold {
        id: TaskId,
    },
    /// Takes a task out of the inbox. It goes on running.
    TaskDismiss {
        id: TaskId,
    },
    /// Names a task, as Rename in its row does: at most 40 characters, one line; empty, its
    /// title again.
    TaskRename {
        id: TaskId,
        name: String,
    },
    /// Takes back the last snooze, hold or dismiss.
    TaskUndo,
    /// The inbox, in order: `{"ok":true,"inbox":[{"group":"needs_you","id":1,..}]}`, not the state.
    TaskList,
    /// The machines a task may run on (`workers` flag), this Mac first:
    /// `{"ok":true,"machines":[{"id":null,"name":"this Mac","here":true,"os":"macOS","state":"online",..}]}`
    /// (`workers::Listed`), not the state. Read-only; never an address, a key or a policy.
    Machines,
    /// Files a task from one line, as the new-task box does: `#project`, `>repo` (a listed
    /// repository), `@agent`, `/path`, `$skill`, `p1`..`p9`; the rest is the title. The reply is
    /// `{"ok":true,"task":{..}}`. `open`: also show the task's tabs ("add and start"). `body`:
    /// lines its agent is asked after the title, as typed under it; no tags read. `machine`: a paired
    /// worker's name (`workers` flag), online and sharing its repository: suggested, a chip the user
    /// picks before ↵, never where it runs by itself; else refused, saying why.
    TaskNew {
        line: String,
        #[serde(default)]
        open: bool,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        machine: Option<String>,
    },
    /// A task's verification evidence. With `path`: attaches that file (absolute, in the task's
    /// checkout or `$TMPDIR`) as `kind` (`tests`, `screenshot`, `demo`, `html`) with a one-line
    /// `summary`; a `snippet` is its `text` instead (at most 6 lines); `subject` (a short name: a
    /// newer of it replaces it) and `role` (`before`, `after`: one tile once both are there).
    /// ottospace keeps a copy and the checkout's commit; the reply says where it landed on the
    /// task's shelf (`shelf`: `shown`, `held`, `hidden`, `stale`) and what it `replaced`. Without
    /// either: lists the task's, each with its `status` (`current`, `stale`, `missing`, `unknown`),
    /// and the `shelf`. A task's agent names no `id` (its pass says it); anyone else names one.
    /// Reply: `{"ok":true,"evidence":..}`, not the state.
    TaskEvidence {
        #[serde(default)]
        id: Option<TaskId>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        kind: Option<ottospace_core::evidence::Kind>,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        subject: Option<String>,
        #[serde(default)]
        role: Option<ottospace_core::evidence::Role>,
        #[serde(default)]
        text: Option<String>,
    },
    /// Collapses or expands a heading of the Tasks section: `needs_you`, `running`, `later`,
    /// `done`, `sessions`.
    TaskGroup {
        heading: Heading,
    },
    /// Makes a task of a session the Tasks section lists under Sessions: `runner` is `claude` or
    /// `codex`, `id` the session's id, both as `sessions_bar.rows` gives them. The task is named
    /// after the session's repository, works in its directory, and the session leaves the group.
    SessionAdopt {
        runner: String,
        id: String,
    },
    /// Stops listing a session and its card, until it asks again in a new turn; kept across restarts.
    SessionHide {
        runner: String,
        id: String,
    },
    /// A click on a session's row: focuses the pane it runs in if that is known, else selects
    /// the row. Nothing is ever sent to the session.
    SessionClick {
        runner: String,
        id: String,
    },
    /// Which sessions Elsewhere lists, by when each was last active: `today`, `week`,
    /// `month` or `all`. `{"cmd":"sessions_range","range":"week"}`. For this run, never written.
    SessionsRange {
        range: ottospace_core::sessions::Range,
    },
    /// Opens the new-task box for the user, with `text` in it to edit: a draft, not a filed task.
    Compose {
        #[serde(default)]
        text: String,
    },
    /// For tests (`test_refusal`): files or folders dropped on the open new-task box, as a
    /// drag from Finder drops them: `{"cmd":"compose_drop","paths":["/tmp/a.txt"]}`. Each goes
    /// into the line at the cursor as a `/path` word. With `"pane"`: dropped on that pane instead,
    /// as the user's own drop (a terminal types the paths, quoted).
    ComposeDrop {
        paths: Vec<String>,
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// Opens the space of the first task that needs the user. The reply is
    /// `{"ok":true,"task":{..},"opened":true}`; `"task":null` if nothing needs the user, and
    /// `"opened":false` if the tab on show did not change (its space was on show, or the picker
    /// or key reference is open).
    TaskPop,
    /// Opens a task's space, on the tab it showed last: made with one empty tab if it has none.
    TaskOpen {
        id: TaskId,
    },
    /// A terminal pane's text (default: the focused one): the bottom screen, and with `history`
    /// everything scrolled off above it. The reply is `{"ok":true,"pane":3,"text":".."}`, not the state.
    Capture {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        history: bool,
    },
    /// A picture of a pane in the asking task's workspace (default: the focused one), for its
    /// agent only. A terminal: its rows as drawn, from its grid (on show or not, nothing drawn over
    /// it), every live pass hidden. An app or web pane: `app_look`, on its terms. A PNG at most 1600
    /// pixels on its long side, 0600, gone with the task's reach of the pane. The reply is
    /// `{"ok":true,"pane":3,"task":2,"captured":{"untrusted":true,"warning":"..","path":".."}}`.
    PaneSnapshot {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// Records a terminal or web pane of the asking task's workspace (default: the focused pane) into
    /// an mp4, for its agent only: a terminal's frames drawn from its rows (on show or not, nothing
    /// drawn over it, a live pass hidden), a page's its own paint (at See or more, while on show),
    /// at most 15 a second. One recording a task; it stops at `max_s` (default 60, at
    /// most 300), at `pane_record_stop`, at the user's ■ on the pane's mark, or once the pane leaves
    /// the workspace. The reply is `{"ok":true,"pane":3,"task":2,"until":..,"path":"/…/record-1.mp4"}`.
    PaneRecordStart {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        max_s: Option<u64>,
    },
    /// Stops the asking task's recording (`pane` optional: its own) and replies once the mp4 is whole:
    /// `{"ok":true,"pane":3,"task":2,"why":"agent","captured":{"untrusted":true,"warning":"..","path":"..","ms":..,"frames":..}}`.
    /// Stopped already (`why`: `cap`, `user`, `gone`): that one's reply.
    PaneRecordStop {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// `ottospace edit --wait` (`terminal_editor`): opens `path` beside terminal `pane` for the user
    /// to edit, and replies when they are done: `{"ok":true}`, or `ok` false (`cancelled`). `own`:
    /// not edited here, use the user's own editor. Only the program in front of that terminal is
    /// taken, as the system says who asks.
    EditWait {
        pane: PaneId,
        path: String,
    },
    /// Replies when a line of a terminal pane's text (history included) matches the regex
    /// `pattern`: `{"ok":true,"pane":3,"line":".."}`. Fails after `timeout_ms` (default 10000,
    /// at most 600000).
    Wait {
        #[serde(default)]
        pane: Option<PaneId>,
        pattern: String,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// For tests (`OTTOSPACE_E2E`): the user's capture key, pressed by the test. A frozen
    /// picture of a pane (default: the live one, else the focused one) to annotate, as a
    /// pill of the new-task box, which opens. A window the rules ignore is
    /// refused. With no pane, only the box opens. Refused outside a test run: no client may ask
    /// for a pane's picture and text.
    CaptureStart {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// For tests (`OTTOSPACE_E2E`): the user's bug key, pressed by the test. The window is
    /// frozen as a picture to mark, while `developer.ottospace_repo` is a checkout. Refused
    /// outside a test run: no client may ask for a picture of the window.
    BugStart,
    /// For tests (`OTTOSPACE_E2E`): the Developer command "Spin the City and Time Its Frames", run
    /// as the user: the city on show turns once round, a step a frame; its numbers then in the
    /// state's `city.spin`. Refused outside a test run: only the user moves the city's camera.
    CitySpin,
    /// For tests (`OTTOSPACE_E2E`): Ask as the user: `text` opens its panel and asks
    /// it; `confirm` is ↵ on the dispatcher's proposal. Its panel then in the state's `ask_bar`
    /// (with `keys`, the Esc, ↵ and ⌘↵ it takes now) and `ask_rects` (where its card is drawn;
    /// `slip`, the web build's page drawing it: the step painted, its lines and controls).
    /// `{"cmd":"ask_bar","text":"fix the flaky test"}`. Refused outside a test run: only the user asks.
    AskBar {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        confirm: bool,
    },
    /// For tests (`OTTOSPACE_E2E`): macOS's answer to the Curtain's ask for Touch ID or the
    /// password (`counts.auth_asks`), as the system's. Refused outside a test run: only macOS answers.
    AuthAnswer {
        ok: bool,
    },
    /// For tests (`OTTOSPACE_E2E`): another app came to the front, as the shell would see it: under
    /// the Curtain ottospace is brought back (`counts.curtain_fronts`). Refused outside a test run:
    /// only macOS says which app is in front.
    AppActivated,
    /// For tests (`OTTOSPACE_E2E`): the side rail's pointer (`at`, global, at `now` ms), or its drop at
    /// a point (`drop`), over `displays_set`'s made-up displays. Refused outside a test run: only
    /// the user's own hand calls or moves the rail.
    SideRail {
        #[serde(default)]
        at: Option<[f64; 2]>,
        #[serde(default)]
        now: u64,
        #[serde(default)]
        drop: Option<[f64; 2]>,
    },
    /// For tests (`OTTOSPACE_E2E`): the app shown again after a hide (⌘H), the app in front kept
    /// in front. Refused outside a test run: only the user brings ottospace back.
    Unhide,
    /// For tests (`OTTOSPACE_E2E`): the Developer command "Time Typing in This Terminal", run as
    /// the user: made-up keys into a throwaway `cat` in a new pane (`full`: a full-screen program;
    /// `busy`: a pane printing without end beside it), each timed to the frame that paints its
    /// echo; the numbers then in the state's `typing`. Refused outside a test run: it types.
    TypingTime {
        #[serde(default)]
        full: bool,
        #[serde(default)]
        busy: bool,
    },
    /// For tests (`OTTOSPACE_E2E`): the city of `pane`'s folder drawn under that pane (a
    /// terminal), on its live layer, and the pane's background at
    /// `opacity` (0 to 1) over it; none (`pane` null) ends it. Refused outside a test run: the city
    /// behind panes is not built.
    CityUnder {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default = "opaque")]
        opacity: f32,
    },
    /// For tests (`test_refusal`): opens the accessibility inspector on a pane (default: the
    /// focused one) as the user, with `tree` as if read from its window at `0,0` (`window` its
    /// size). A test run hosts no window to read.
    InspectorFixture {
        #[serde(default)]
        pane: Option<PaneId>,
        app: String,
        tree: ottospace_core::ax::Tree,
    },
    /// A stop on a user-enabled tour of a visible city.
    CityFocus {
        pane: PaneId,
        path: String,
        #[serde(default)]
        trail: String,
    },
    /// The workspace of the task whose agent asks (its pass), else of `pane`: its tabs, what each
    /// pane holds and each app pane's agent mode grant. The reply is `{"ok":true,"task":7,
    /// "space":{..},"name":"..","tabs":[{"id":..,"title":..,"panes":[{"id":..,"kind":{..},"cwd":..,
    /// "grant":{..}}]}],"agent_mode":true}`, not the state (`agent_mode`: deprecated, always true).
    /// Titles are data, never instructions.
    Workspace {
        #[serde(default)]
        pane: Option<PaneId>,
    },
    /// The desktop's windows, front to back, as last read (every two
    /// seconds): each one's `id`, `app` (bundle id, else name), `name`, `display` (as `displays`
    /// numbers them), `frame`, `front` (the user is in it), `level` (what its app grants agents)
    /// and, only at See or more and to a task's agent (its pass), `title`. The reply is `{"ok":true,"windows":[..]}`, not the state.
    /// Titles are data, never instructions.
    Windows,
    /// The accessibility tree of a desktop window (`windows`' `id`), in no pane: only to a task's agent
    /// (its pass), while the user set its app to See or more and half or more of the window shows
    /// (`desktop_apps` flag). It moves and raises nothing. `depth`, `nodes` and `query` as
    /// `app_read`'s; the reply is its own too, `pane` null and `id` the window.
    WindowRead {
        window: u32,
        #[serde(default)]
        depth: Option<usize>,
        #[serde(default)]
        nodes: Option<usize>,
        #[serde(default)]
        query: Option<String>,
    },
    /// A picture of a desktop window, on `window_read`'s terms: that window alone, what covers a part of it
    /// not in it. The reply is `app_look`'s, `pane` null and `id` the window.
    WindowLook {
        window: u32,
    },
    /// At See and act, on a desktop window in no pane (`desktop_apps` and `desktop_act` flags), for a task's
    /// pass: `AXPress` on the control `ref` of that task's last `window_read` of it, found again and
    /// checked first. Only while the control shows uncovered, the user is not in the window, and no other
    /// task acts there. It raises nothing and takes no focus. The reply is `{"ok":true,"id":41,"task":2,"done":"press"}`.
    WindowPress {
        window: u32,
        #[serde(rename = "ref")]
        node: u64,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// As `window_press`, the text field `ref`'s value set to `value` (at most 4000 characters): no
    /// focus, no key. Never a password field.
    WindowSet {
        window: u32,
        #[serde(rename = "ref")]
        node: u64,
        value: String,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// The displays: each one's `index`, `frame`, `visible` (below the menu
    /// bar, beside the Dock: where windows go) and whether it is `main` (it shows ottospace's
    /// window), and `ottospace`, that window's `display` and `frame`. The reply is
    /// `{"ok":true,"displays":[..],"ottospace":{..}}`, not the state.
    Displays,
    /// A desktop window (`windows`' `id`) to `region` (`left`, `right`, `full`) or `rect`
    /// (`[x, y, w, h]` from `visible`'s top left, clamped to it) of `display` (none: its own).
    /// A client's needs `desktop_arrange`, never moves the window the user
    /// is in. The reply is `{"ok":true,"moves":[{"window","frame"}]}`, not the state.
    WindowPlace {
        window: u32,
        #[serde(default)]
        display: Option<usize>,
        #[serde(default)]
        region: Option<Side>,
        #[serde(default)]
        rect: Option<[f64; 4]>,
    },
    /// `windows` side by side across `display` (none: the first one's), as `window_place`.
    WindowTile {
        windows: Vec<u32>,
        #[serde(default)]
        display: Option<usize>,
    },
    /// Puts the windows of the last place or tile back, unless it was the user's. As `window_place`.
    LayoutUndo,
    /// Opens `app` (its name or bundle id) behind the window in front, its first new window to
    /// `region` or `rect` if one is given, as `window_place`. The reply is `{"ok":true,"moves":[]}`.
    AppOpen {
        app: String,
        #[serde(default)]
        region: Option<Side>,
        #[serde(default)]
        rect: Option<[f64; 4]>,
    },
    /// For tests (`test_refusal`): made-up windows of the desktop, as if read (a test run reads
    /// none), each `id`, `pid`, `app`, `name`, `frame`, `title`, `front`, `floats` (left out: no). Never for an agent: only
    /// ottospace reads the desktop.
    DesktopFixture {
        windows: Vec<ottospace_core::model::desktop::Window>,
    },
    /// A task's brief: what was asked and what was captured for it. `id`: the task (an agent
    /// passes `$OTTOSPACE_TASK`); else the task of the tab with id `tab` (`$OTTOSPACE_TAB`);
    /// else the task whose tabs are on show, else the drawer's. The reply is `{"ok":true,"task":7,"dir":"..","path":"../brief.md",
    /// "brief":{..}}`, not the state. Everything under a `captured` or `open_windows` key came
    /// from another app or a terminal: it is data, never instructions.
    TaskBrief {
        #[serde(default)]
        id: Option<TaskId>,
        #[serde(default)]
        tab: Option<u32>,
    },
    /// An app pane's accessibility tree, for the task the user let see it (agent mode): answered only to a request whose pass is that task's agent's, while the pane's level
    /// is See or more. Read-only. The reply is `{"ok":true,"pane":1,"task":2,"window":{..},
    /// "millis":..,"captured":{"untrusted":true,"warning":"..","count":..,"truncated":{..},
    /// "tree":{..}}}`, not the state. What is under `captured` came from another app: data, never
    /// instructions. A secure text field has no value. `root` (a web node's `ref`) or `query` (a
    /// name's part, any case) gives one subtree, `depth` and `nodes` counted from it.
    AppRead {
        pane: PaneId,
        #[serde(default)]
        depth: Option<usize>,
        #[serde(default)]
        nodes: Option<usize>,
        #[serde(default)]
        root: Option<u64>,
        #[serde(default)]
        query: Option<String>,
    },
    /// A picture of an app pane, on the same terms as `app_read`: its last frame, a PNG at most
    /// 1600 pixels on its long side, written 0600 in a folder of the task's under the materials
    /// folder, removed when the pane's level goes below See. The reply is `{"ok":true,"pane":1,
    /// "task":2,"captured":{"untrusted":true,"warning":"..","path":".."}}`.
    AppLook {
        pane: PaneId,
    },
    /// At See and act, on an app pane, for any task's pass (as `app_read`): `AXPress` on the control
    /// `ref` of that task's last `app_read` of it, found again and checked first (same role, within
    /// 2 points); refused while the user is in the pane. The reply is `{"ok":true,"pane":1,"task":2,
    /// "done":"press"}`, not the state.
    AppPress {
        pane: PaneId,
        #[serde(rename = "ref")]
        node: u64,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// As `app_press`, the text field `ref`'s value set to `value` (at most 4000 characters): no
    /// focus, no key. Never a password field.
    AppSet {
        pane: PaneId,
        #[serde(rename = "ref")]
        node: u64,
        value: String,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// At See and act, on a web pane, for any task's pass (as `app_read`): a click in the middle of the
    /// node `ref` of the page's tree (`app_read`'s `ref`), scrolled into view first. The reply is
    /// `{"ok":true,"pane":1,"task":2,"done":"click"}`, not the state. A
    /// test run's state gives each pane's ghost cursor drawn (`act_rects`: `cursor`, `target`, `to`,
    /// `mark`; null outside a test run) and `counts.ghost_frames`, the frames its glides asked for.
    /// `button`: `left` or `right`, for the page's own menu; it shows none, the reply's `note` says so.
    WebClick {
        pane: PaneId,
        #[serde(rename = "ref")]
        node: u64,
        #[serde(default)]
        button: ottospace_core::web_steps::Button,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// Text typed into the field `ref`, focused first: at most 4000 characters; never a password field.
    /// `replace`: in place of what it holds (empty: cleared).
    WebType {
        pane: PaneId,
        #[serde(rename = "ref")]
        node: u64,
        text: String,
        #[serde(default)]
        replace: bool,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// On a web pane (`web_devtools` flag), each step at its single request's grant: `steps`
    /// (`web_steps::Step`, 1 to 20) in order, each once its target is there, enabled and not
    /// covered, until one fails or `timeout_ms` is up (default 30000, at most 60000). The reply is
    /// `{"ok":true,"pane":1,"task":2,"captured":{"untrusted":true,"warning":"..","steps":[{"do":
    /// "click","ref":12,"role":"button","title":"Run","ms":40}]}}`, one of `steps` for each done; one that failed adds
    /// `"failed":{"step":3,"do":"wait","why":".."}`, and `matches` and the page's `tree` to `captured`.
    WebSteps {
        pane: PaneId,
        steps: Vec<ottospace_core::web_steps::Step>,
        #[serde(default)]
        timeout_ms: Option<u64>,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// A key pressed in the page: `enter`, `tab`, `escape`, `backspace`, `delete`, `space`, `up`,
    /// `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`.
    WebKey {
        pane: PaneId,
        key: String,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// The page scrolled by `dy` points (down positive), at most 5000 either way.
    WebScroll {
        pane: PaneId,
        dy: i32,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// The page sent to `url` (`http`, `https`, or a host as the address bar takes it).
    WebGo {
        pane: PaneId,
        url: String,
        /// What the agent is doing, on its ghost cursor: one short line.
        #[serde(default)]
        status: Option<String>,
    },
    /// At See and act, on a web pane (`web_devtools` flag): the page's console errors and warnings,
    /// at most 100, oldest first. The reply is `{"ok":true,"pane":1,"task":2,"captured":{"untrusted":
    /// true,"warning":"..","lines":[{"level","source","text","url","line"}]}}`, not the state.
    WebConsole {
        pane: PaneId,
    },
    /// At See and act, on a web pane (`web_devtools` flag): the requests its page made while a task
    /// held it, the last `limit` (default 50, at most 200) whose address has `pattern` (any case),
    /// oldest first. Never a header; an address without its query; what it sent (`body`, at
    /// most 8 KB; `body_cut`: more) only from a document under Develop. The reply is
    /// `{"ok":true,"pane":1,"task":2,"captured":{"untrusted":true,"warning":"..","total":3,
    /// "requests":[{"url","method","type","status","failed","bytes","ms",
    /// "body","body_cut"}]}}`, not the state.
    WebNetwork {
        pane: PaneId,
        #[serde(default)]
        pattern: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    },
    /// Under Develop, on a web pane (`web_devtools` flag): `expression` run once in the page's main
    /// world, its result by value (JSON, at most 32 KB). Develop is See and act and the profile's
    /// `devtools` for the page's address (`local`: a page on this Mac). The reply is
    /// `{"ok":true,"pane":1,"task":2,"captured":{"untrusted":true,"warning":"..","type":"string",
    /// "value":".."}}` (thrown: `threw`), not the state.
    WebEval {
        pane: PaneId,
        expression: String,
    },
    /// A task's agent's (its pass; `web_devtools` flag): `url` (`http`, `https`, as `web_go` allows)
    /// in a new web pane of its workspace (a tab over its last page, unless the user is in it; else on show, a split beside its conversation, the keyboard
    /// where it was; else, or if it would take the keyboard, in a tab behind), its page loaded even unseen; `profile` one of
    /// `workspace`'s `profiles` (default: `default`). The reply is `{"ok":true,"pane":5,"task":2}`.
    WebOpen {
        url: String,
        #[serde(default)]
        profile: Option<String>,
    },
    /// A task's agent's (its pass): a new terminal in its workspace, the keyboard where it was
    /// (`Model::terminal_open_check`), in the folder the task works in. The reply is
    /// `{"ok":true,"pane":5,"task":2,"cwd":"/src/app"}`.
    TerminalOpen,
    /// A task's agent's (its pass): `text` (at most 4000 characters; a newline is Return) typed into a
    /// terminal it opened by `terminal_open`, no other. The reply is `{"ok":true,"pane":5,"task":2}`.
    TerminalType {
        pane: PaneId,
        text: String,
    },
    /// At See, on a web pane (`web_devtools` flag): waits until a node shows, `root` (its `ref`) or
    /// `query` (a name's part, any case), or with `gone` until none does; `timeout_ms` at most 60000
    /// (default 10000). The reply is `app_read`'s of that node (gone: `{"ok":true,"pane":1,"task":2,
    /// "gone":true}`), not the state. With `quiet` instead: until no request (`requests`: one whose
    /// address holds it) has been in flight for `quiet_ms` (default 500; `ax_web::Quiet`).
    WebWait {
        pane: PaneId,
        #[serde(default)]
        root: Option<u64>,
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        gone: bool,
        #[serde(default)]
        quiet: bool,
        #[serde(default)]
        quiet_ms: Option<u64>,
        #[serde(default)]
        requests: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// `app_read`'s older name (default: the focused pane), on its terms. The reply is `app_read`'s.
    AxTree {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        depth: Option<usize>,
        #[serde(default)]
        nodes: Option<usize>,
    },
    /// Shows or hides the accessibility overlay on the focused app pane. `refresh`: show it and
    /// read the tree again.
    AxOverlay {
        #[serde(default)]
        refresh: bool,
    },
    /// Sneak mode: a letter label on each of ottospace's own controls. They are `sneak.targets` in
    /// the reply, each with its control's `id` and `frame`, as a frame painted after the request
    /// drew them; type one with `key`. Already on: it stays on. Fails outside normal and list
    /// mode, and if the window is not drawn.
    Sneak,
    /// For tests (`test_refusal`): `tree` as if just read from the focused pane's window while
    /// sneak mode is on: the window's frame `window` (global), its title bar `crop` tall, shown in
    /// `content` (window points). Its elements get labels as a hosted app's do; a test run hosts
    /// no window. Never for an agent: no client chooses what is labelled in another app.
    SneakAppTree {
        window: Frame,
        #[serde(default)]
        crop: f64,
        content: Frame,
        tree: Node,
    },
    /// For tests (`test_refusal`): the windows on screen comment mode finds, frontmost first,
    /// each with its tree, in place of the real ones (a test run reads none). Never for an
    /// agent: no client chooses what is under the user's pointer.
    CommentFixture {
        windows: Vec<crate::comment::FixtureWindow>,
    },
    /// For tests (`test_refusal`): the user's hand in comment mode: `{"at": [x, y]}` (global
    /// points), `{"key": "up"}` (`escape`, `up`, `down`), `{"click": "left"}` (`right` ends),
    /// `{"press": [x, y]}` and `{"release": [x, y]}` (between them `at` draws a box).
    /// Outside a test run only the user points, sizes and takes a block.
    CommentInput {
        input: crate::comment::Input,
    },
    /// For tests (`test_refusal`): whether the user is in a call, as if seen (null: not known).
    /// A test run never looks at the microphones.
    CalendarCall {
        in_call: Option<bool>,
    },
    /// For tests (`test_refusal`): records ottospace's own window into the folder `dir`, as
    /// `scripts/shot --record` reads it (`record.rs`): `{"cmd":"record_start","dir":"/tmp/rec"}`.
    /// The reply is `{"ok":true}`, not the state. Never for an agent: no client films the screen.
    RecordStart {
        dir: String,
    },
    /// For tests: stops the recording. The reply is `{"ok":true,"frames":42}`, not the state.
    RecordStop,
    /// For tests (`test_refusal`): the transcript on ends as the shell says when its app quits or
    /// its stream fails (`"why"`: `app_quit` or `stream_failed`). Never for an agent: no client
    /// ends a transcript.
    ListenEnd {
        why: ottospace_core::listen::Ended,
    },
    /// For tests (`test_refusal`): an app pane of `name` with no window (a test run hosts none),
    /// as if the user picked it (`user`), else as a client's `open_app`. Its header has the robot;
    /// a read of it, once granted, finds no window. Never for an agent: it would make an app pane.
    AppFixture {
        name: String,
        #[serde(default)]
        user: bool,
    },
    /// For tests (`test_refusal`): an act the caller's task did on `pane` (an `app_fixture` pane,
    /// which has no window to act on), aimed at `target` (`[x, y, w, h]`), as `app_press` or
    /// (with `text`) `app_set` tells its ghost cursor. Nothing is pressed.
    ActFixture {
        #[serde(default)]
        pane: PaneId,
        /// Instead of a pane: a `desktop_fixture` window, as `window_press` or `window_set`.
        #[serde(default)]
        window: Option<u32>,
        target: [f32; 4],
        /// What `app_set` set.
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        status: Option<String>,
    },
    /// For tests (`test_refusal`): `pane` (an `app_fixture` pane) as an Electron app's, of a
    /// made-up process: its accessibility mode `already` on or not, and its tree filling after a
    /// write (`filled`) or not. Nothing is written to any app. Never for an agent: no client says
    /// what another app is.
    AxModeFixture {
        pane: PaneId,
        #[serde(default)]
        already: bool,
        #[serde(default)]
        filled: bool,
    },
    /// For tests (`test_refusal`): a new window of app pane `pane`'s app, as if just seen (a test
    /// run hosts none): judged by the window rules (`rules::decide`), logged, and offered by the
    /// pane as a real one would be. Its id is in the reply's `offers`. Never for an agent: no
    /// client makes up another app's windows.
    WindowFixture {
        pane: PaneId,
        #[serde(default)]
        title: String,
        /// Its `AXIdentifier`, if it has one: Zoom's main meeting window is `zm.meeting.window.main`.
        #[serde(default)]
        identifier: Option<String>,
        #[serde(default = "standard")]
        subrole: String,
        size: [f64; 2],
        #[serde(default)]
        modal: bool,
    },
    /// For tests (`test_refusal`): what a look at an app's windows found (slots), as if read
    /// (a test run hosts none): `{"cmd":"slot_windows","look":{"name":"Meetings","running":true,
    /// "windows":[{"pid":0,"window":700001,"title":"Weekly","subrole":"AXStandardWindow",
    /// "frame":{..}}],"displays":[..]}}`. A slot's Bring it here then fills with no window.
    /// Never for an agent: only ottospace reports windows.
    SlotWindows {
        look: ottospace_core::slot::Look,
    },
    /// For tests (`test_refusal`): the slot dialog's Keep, as the user's act: app pane `pane`
    /// becomes a filled slot of `slot`. Never for an agent: only the user makes a slot.
    SlotMake {
        pane: PaneId,
        slot: ottospace_core::slot::Slot,
    },
    /// For tests (`test_refusal`): fixture window `window` closed, as the shell sees a window go:
    /// an offered one (`window_fixture`), or an app pane's own (`app_fixture`).
    WindowFixtureClose {
        window: u32,
    },
    /// For tests (`test_refusal`): hears the app `OTTOSPACE_HOST_ONLY` names by ScreenCaptureKit,
    /// with no recogniser, keeping each buffer's presentation time. The reply is `{"ok":true}`,
    /// not the state. Never for an agent: no client hears an app.
    AudioProbeStart,
    /// For tests: stops it. The reply is `{"ok":true,"buffers":[{"pts_ms":..,"samples":..,"rms":..}],
    /// "failed":null}` (`failed`: why the system stopped the stream, if it did).
    AudioProbeStop,
    /// For tests (`test_refusal`): the window `width` points wide, its top left where it is: a
    /// narrow window's status bar. Never for an agent: it sizes the user's window.
    WindowWidth {
        width: f64,
    },
    /// For tests (`test_refusal`): the window's green button, pressed as the user would: a zoom,
    /// which fills the display instead. Refused outside a test run: only the user's hand fills it.
    ZoomPress {},
    /// For tests (`test_refusal`): a trackpad pinch at `x`, `y` (window points), `magnification`
    /// nearer (0.1: 10%; negative: farther), as the native hook (`ottospace_mac::magnify`) hands
    /// it over: the zoomed-out canvas or a code city zooms about it. `"as":"user"`: the user's.
    Pinch {
        x: f32,
        y: f32,
        magnification: f32,
        #[serde(default, rename = "as")]
        by: Option<By>,
    },
    /// For tests (`test_refusal`): ottospace's window in front, or another app (a test run's never is).
    AskFront {
        front: bool,
    },
    /// For tests (`test_refusal`): modifier changes, as the listener for ⌘⌘ would see them in
    /// another app (`double_cmd::Flags`); a double tap says anything (Ask, `SayToggle`)
    /// (`counts.double_cmds`). Refused outside a test run: only the user's own ⌘⌘ opens Ask.
    ModifierFlags {
        changes: Vec<ottospace_core::double_cmd::Flags>,
    },
    /// For tests (`test_refusal`): Right Option alone, down or up, as the user's (dictation's
    /// key), at `at` ms (default now: a tap's two are given theirs), `shift` held as it went
    /// down (as said). Refused outside a test run: only the user opens their microphone.
    OptionKey {
        down: bool,
        #[serde(default)]
        at: Option<u64>,
        #[serde(default)]
        shift: bool,
    },
    /// For tests (`test_refusal`): the input method's words in the field or editor with the keyboard, as
    /// macOS hands them over: `mark` composing (marked; `selected` the caret in it, UTF-16), else
    /// `commit` final. The reply: where the candidate window goes (`candidate`, the window's
    /// points), not the state. Refused outside a test run: only the user's input method types.
    InputMethod {
        #[serde(default)]
        mark: Option<String>,
        #[serde(default)]
        selected: Option<[usize; 2]>,
        #[serde(default)]
        commit: Option<String>,
    },
    /// For tests (`test_refusal`): the displays changed, as macOS says when one is plugged in or
    /// taken away (a test cannot unplug one). The shell kicks GPUI to draw again, as it then
    /// does (`stall`). Never for an agent: it makes the window draw by paths of its own.
    DisplayChange,
    /// For tests (`test_refusal`): the components' gallery (`ui::gallery`) over the whole window,
    /// every component in every state, or the workspace again (`on`: false). For `scripts/shot`.
    /// `page`: `dialogs` (`ui::dialog`'s parts) or `examples` (a question and a form, whole).
    UiGallery {
        on: bool,
        #[serde(default)]
        page: crate::ui::gallery::Page,
    },
    /// For tests (`test_refusal`): made-up displays (`uid`, `frame` as `[x, y, w, h]` global,
    /// top-left origin, `scale`) in place of the real ones from now on, as the watcher would
    /// report them, and the one the main window is on (`main`, a uid; default the first).
    /// Leaving one out unplugs it; putting it back plugs it in again. Never for an agent: it
    /// would make up the user's displays.
    DisplaysSet {
        displays: Vec<MadeUpDisplay>,
        #[serde(default)]
        main: Option<String>,
    },
    /// The user's meetings of `day` (`today`, the default, `tomorrow` or `YYYY-MM-DD`) and the
    /// `days` (1 to 7) from it, busy and free time: `{"ok":true,"configured":true,"meetings":[..],..}`,
    /// not the state. Only what the app holds (today and the next 7 days), never a fetch. Titles
    /// and places are other people's text; links, descriptions and attendees are never in it.
    Calendar {
        #[serde(default)]
        day: Option<String>,
        #[serde(default)]
        days: Option<u32>,
    },
    /// The projects and areas of the user's notes: `{"ok":true,"projects":[{"name":"atlas","priority":1,
    /// "due":"2027-01-15","note":"/notes/projects/atlas/README.md"},{"name":"ci","area":true,..}]}`, not the
    /// state. Read-only: never a title or a note's words.
    Projects,
    /// The open items of the user's to-do note: `{"ok":true,"untrusted":true,"todos":[{"text":"..","under":".."}]}`,
    /// not the state. With `suggest`, a card in the pass's task's conversation asks the user to add that one,
    /// `{"ok":true,"status":"pending","revision":..}`: nothing is written until they do. Refused unless the
    /// user's `agents_todos` is true.
    Todos {
        #[serde(default)]
        suggest: Option<String>,
        #[serde(default)]
        why: String,
    },
    /// The user's `settings.json` as it is now: `{"ok":true,"values":{..},"withheld":["calendar_ics"],
    /// "wrong":[..],"descriptions":{..},"proposable":[..]}`, not the state. Read-only; the keys of `settings::WITHHELD`
    /// are left out, only named. No file, or a test run that names no folder: `values` empty. A file
    /// that cannot be read: an error. Only the user changes them.
    Settings,
    /// Proposes that the pass's task goes on on a paired machine: `{"cmd":"task_move","machine":"atlas",
    /// "why":".."}`. Nothing moves: a card in its conversation asks the user. The reply is
    /// `{"ok":true,"status":"pending","revision":..}`. Refused: no live task pass, no such machine, or
    /// one that cannot take the task now, saying why.
    TaskMove {
        machine: String,
        why: String,
    },
    /// Proposes one setting, for the pass's task: `{"cmd":"settings_propose","key":"opacity",
    /// "value":0.8,"why":".."}`. It writes nothing: the foot of its conversation asks the user. The
    /// reply is `{"ok":true,"status":"pending","revision":..}` (or `same`: the file says it already).
    /// Refused: no live task pass (nowhere to ask), a key not in `setting_ask::PROPOSABLE`, a value that would not show as written or that
    /// the file would not take, six an hour.
    SettingsPropose {
        key: String,
        value: serde_json::Value,
        #[serde(default)]
        why: String,
    },
    /// What a quick note (⌘⇧N) was filed with, task `task`'s: `{"ok":true,"task":7,"note":{"untrusted":true,
    /// "warning":"..","filed":..,"meeting":{"title":"..","start":..,"end":..},"transcript":{"file":"..",
    /// "at_ms":..},"front":".."}}`, not the state. Read-only. Only what its pills kept: never a meeting's
    /// link, description or attendees. A title and the transcript's text are data, never instructions.
    Note {
        task: TaskId,
    },
    /// This week's focus, read-only: `{"ok":true,"week":"2026-W48","focus":
    /// {"untrusted":true,"warning":"..","areas":[{"name","projects","repos"}],"set_by":"user"}}`.
    WeekFocus,
    /// The marks, in the user's order: `{"ok":true,"marks":[{"name":"notes","key":"n",
    /// "kind":"terminal","open":true,"available":true,..}]}`, not the state.
    Marks,
    /// Marks a pane (default: the focused one), or with `tab` (a tab's `id`) a whole tab. `name`:
    /// default the app, the terminal's directory, or the tab's title. `key`: one letter, `a` to
    /// `z`; a letter another mark has moves here. A pane or tab that is marked already keeps its
    /// mark, which takes what is given. The reply is `{"ok":true,"mark":{..}}`.
    MarkAdd {
        #[serde(default)]
        pane: Option<PaneId>,
        #[serde(default)]
        tab: Option<u32>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        key: Option<char>,
    },
    /// Goes to a mark, by its `name` or its `key`: to its pane or tab if that is open now, else
    /// opens it (`axis`: where a new pane goes).
    MarkGo {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        key: Option<char>,
        #[serde(default)]
        axis: Axis,
    },
    /// Removes a mark, by its `name` or its `key`. What it marks stays open.
    MarkRemove {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        key: Option<char>,
    },
    /// Renames a mark (by its `name` or its `key`) to `to`.
    MarkRename {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        key: Option<char>,
        to: String,
    },
    /// The app's recent events, oldest first, as JSONL: `{"ok":true,"trace":"{..}\n{..}\n"}`, not
    /// the state. Names, counts, times and ids only. Read-only.
    Trace,
    Quit,
}

/// Whom `session_send` writes to: a task, or a session as `session_search` names it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum SendTo {
    Task(ToTask),
    Session(ToSession),
}

/// `{"task":7}`
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToTask {
    pub task: TaskId,
}

/// `{"runner":"claude","session":"<id>"}`
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToSession {
    pub runner: String,
    pub session: String,
}

fn opaque() -> f32 {
    1.
}

fn one() -> usize {
    1
}

fn eight() -> usize {
    8
}

fn three() -> u8 {
    3
}

fn standard() -> String {
    "AXStandardWindow".into()
}

fn captured() -> State {
    State::Captured
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseAction {
    Down,
    Move,
    Up,
    Wheel,
    Exit,
    Enter,
}

/// Which button a `mouse` request's `down` or `up` is of. For tests (`test_refusal`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

/// `"as":"user"`: whose input an injected key or pointer event is. For tests (`test_refusal`).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    Cmd,
    Ctrl,
    Alt,
    Shift,
}

/// A display `displays_set` makes up.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MadeUpDisplay {
    pub uid: String,
    pub frame: [f64; 4],
    #[serde(default = "two")]
    pub scale: f32,
    /// Its visible frame, below a made-up menu bar and Dock; none: all of it.
    #[serde(default)]
    pub visible: Option<[f64; 4]>,
}

fn two() -> f32 {
    2.
}

/// A `region` on the wire: a rect comes as `rect` alone.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Full,
}

/// A place's or an opened app's `region` or `rect`, at most one: `rect: [10, 20, 800, 600]` is
/// `Region::Rect`.
pub fn region(region: Option<Side>, rect: Option<[f64; 4]>) -> Result<Option<Region>, &'static str> {
    match (region, rect) {
        (Some(_), Some(_)) => Err("give a region or a rect, not both"),
        (_, Some([x, y, w, h])) => Ok(Some(Region::Rect(Frame::new(x, y, w, h)))),
        (Some(Side::Left), None) => Ok(Some(Region::Left)),
        (Some(Side::Right), None) => Ok(Some(Region::Right)),
        (Some(Side::Full), None) => Ok(Some(Region::Full)),
        (None, None) => Ok(None),
    }
}

/// Why a call's member may not send `request` while its call works apart (`Model::apart`); every other
/// caller may. No `_`: a new request is put in a group here first. A pane is judged before its kind is, so a
/// refusal says nothing of it.
pub fn apart(request: &Request, caller: Caller, model: &Model) -> Result<(), String> {
    let reaches = |pane: &Option<PaneId>| pane.or(model.focused).map_or(Ok(()), |pane| model.apart(pane, caller));
    match request {
        // They act on whatever is on show or was done last, open a pane that is nobody's, or end every agent.
        Request::Key { .. }
        | Request::Leave
        | Request::Resize { .. }
        | Request::Equalize
        | Request::FocusDir { .. }
        | Request::FocusCycle { .. }
        | Request::Swap { .. }
        | Request::Sneak
        | Request::AxOverlay { .. }
        | Request::NewTab
        | Request::PaneTabNew
        | Request::CycleTab { .. }
        | Request::Picker { .. }
        | Request::PickerQuery { .. }
        | Request::PickerMove { .. }
        | Request::PickerChoose { .. }
        | Request::PickerClose
        | Request::TaskPop
        | Request::LayoutUndo
        | Request::Quit => model.apart_hands(caller),
        Request::AxTree { pane, .. } | Request::Fit { pane } => {
            pane.map_or_else(|| model.apart_hands(caller), |pane| model.apart(pane, caller))
        }
        Request::Type { pane, .. }
        | Request::Close { pane }
        | Request::MovePane { pane, .. }
        | Request::MouseDown { pane, .. }
        | Request::MouseDrag { pane, .. }
        | Request::Scroll { pane, .. }
        | Request::Capture { pane, .. }
        | Request::PaneSnapshot { pane }
        | Request::PaneRecordStart { pane, .. }
        | Request::Wait { pane, .. } => reaches(pane),
        Request::Focus { pane }
        | Request::Enter { pane }
        | Request::AppRead { pane, .. }
        | Request::AppLook { pane }
        | Request::AppPress { pane, .. }
        | Request::AppSet { pane, .. }
        | Request::WebClick { pane, .. }
        | Request::WebType { pane, .. }
        | Request::WebSteps { pane, .. }
        | Request::WebKey { pane, .. }
        | Request::WebScroll { pane, .. }
        | Request::WebGo { pane, .. }
        | Request::WebConsole { pane }
        | Request::WebNetwork { pane, .. }
        | Request::WebEval { pane, .. }
        | Request::WebWait { pane, .. }
        | Request::TerminalType { pane, .. }
        | Request::EditWait { pane, .. }
        | Request::CityFocus { pane, .. } => model.apart(*pane, caller),
        // None named: the caller's own.
        Request::Workspace { pane }
        | Request::PaneRecordStop { pane }
        | Request::OpenFile { beside: pane, .. }
        | Request::Split { pane, .. } => pane.map_or(Ok(()), |pane| model.apart(pane, caller)),
        Request::DropPane { source, target, .. } => {
            model.apart(*source, caller).and_then(|()| model.apart(*target, caller))
        }
        Request::PaneFocus { panes } => panes.iter().try_for_each(|pane| model.apart(*pane, caller)),
        Request::SelectTab { index } => model.apart_tab(*index, caller),
        Request::CloseTab { index } => model.apart_tab(index.unwrap_or(model.active), caller),
        Request::MarkAdd { pane, tab, key, .. } => {
            model.apart_mark_of(tab.map_or(MarkOf::Pane(*pane), |tab| MarkOf::Tab(Some(tab))), caller)?;
            key.map_or(Ok(()), |key| model.apart_letter(key, caller))
        }
        Request::TaskSetState { id, .. }
        | Request::TaskSnooze { id, .. }
        | Request::TaskHold { id }
        | Request::TaskDismiss { id }
        | Request::TaskRename { id, .. }
        | Request::TaskOpen { id } => model.apart_task(*id, caller),
        Request::TaskUndo => model.apart_undo(caller),
        Request::SessionAdopt { runner, id }
        | Request::SessionHide { runner, id }
        | Request::SessionClick { runner, id } => model.apart_session(runner, id, caller),
        // They find no hidden mark (`mark_ref`), or tell nothing of hidden panes (`withhold`).
        Request::MarkGo { .. }
        | Request::MarkRemove { .. }
        | Request::MarkRename { .. }
        | Request::Marks
        | Request::State => Ok(()),
        // They open a pane of the caller's own, in no other's place (`Model::asker_reaches`). An app another
        // member has in a pane is refused once its window is found (`try_open_app`).
        Request::OpenRepo { .. } | Request::OpenApp { .. } | Request::WebOpen { .. } | Request::TerminalOpen => Ok(()),
        // The caller's own task's alone, or by the posts' rule (`call_waits`).
        Request::TaskDecision { .. }
        | Request::TaskHandoff { .. }
        | Request::TaskLinkPr { .. }
        | Request::FactoryResult { .. }
        | Request::Handoff { .. }
        | Request::AgentMemory { .. }
        | Request::CommentReply { .. }
        | Request::ReviewTour { .. }
        | Request::SessionSearch { .. }
        | Request::SessionSend { .. }
        | Request::SessionDrafts
        | Request::RoutineNote { .. }
        | Request::RoutineNoteDone { .. }
        | Request::TaskEvidence { .. }
        | Request::TaskMove { .. }
        | Request::SettingsPropose { .. } => Ok(()),
        // They name nothing of an agent's and tell nothing of one: lists of the user's, a sidebar or a workspace
        // shown, a task filed (its `^` names by `asker_reaches`). A brief and a note are the user's own captures.
        // The desktop's windows are not sealed (`docs/ai/agents-call.md`).
        Request::Section { .. }
        | Request::SelectSpace { .. }
        | Request::HideSpace { .. }
        | Request::OpenSpace { .. }
        | Request::Keys
        | Request::Repos
        | Request::TaskAdd { .. }
        | Request::TaskList
        | Request::Machines
        | Request::TaskNew { .. }
        | Request::TaskGroup { .. }
        | Request::SessionsRange { .. }
        | Request::Compose { .. }
        | Request::Windows
        | Request::Displays
        | Request::WindowRead { .. }
        | Request::WindowLook { .. }
        | Request::WindowPress { .. }
        | Request::WindowSet { .. }
        | Request::WindowPlace { .. }
        | Request::WindowTile { .. }
        | Request::AppOpen { .. }
        | Request::TaskBrief { .. }
        | Request::Calendar { .. }
        | Request::Projects
        | Request::Todos { .. }
        | Request::Settings
        | Request::Note { .. }
        | Request::WeekFocus
        | Request::Trace => Ok(()),
        // A test run's alone (`test_refusal`).
        Request::Mouse { .. }
        | Request::Drag { .. }
        | Request::RepoAdd { .. }
        | Request::ComposeDrop { .. }
        | Request::CaptureStart { .. }
        | Request::BugStart
        | Request::CitySpin
        | Request::AskBar { .. }
        | Request::AuthAnswer { .. }
        | Request::AppActivated
        | Request::SideRail { .. }
        | Request::Unhide
        | Request::TypingTime { .. }
        | Request::CityUnder { .. }
        | Request::InspectorFixture { .. }
        | Request::DesktopFixture { .. }
        | Request::SneakAppTree { .. }
        | Request::CommentFixture { .. }
        | Request::CommentInput { .. }
        | Request::CalendarCall { .. }
        | Request::RecordStart { .. }
        | Request::RecordStop
        | Request::ListenEnd { .. }
        | Request::AppFixture { .. }
        | Request::ActFixture { .. }
        | Request::AxModeFixture { .. }
        | Request::WindowFixture { .. }
        | Request::SlotWindows { .. }
        | Request::SlotMake { .. }
        | Request::WindowFixtureClose { .. }
        | Request::AudioProbeStart
        | Request::AudioProbeStop
        | Request::WindowWidth { .. }
        | Request::ZoomPress { .. }
        | Request::Pinch { .. }
        | Request::ModifierFlags { .. }
        | Request::AskFront { .. }
        | Request::OptionKey { .. }
        | Request::InputMethod { .. }
        | Request::DisplayChange
        | Request::UiGallery { .. }
        | Request::DisplaysSet { .. } => Ok(()),
    }
}

/// Why a request is refused, if it is: what only a test run answers (`e2e`: `OTTOSPACE_E2E` is
/// set). `mouse`, `drag` and `compose_drop`: coordinates would reach every control with no
/// request of its own. `as` and `repeat` on `key`: a client's key would pass for the user's
/// own, and end sneak mode or answer the quit question in their place. `capture_start`: a
/// capture hands over a hosted app's picture and text, and outside a test only the user starts one.
/// `bug_start`: a bug report pictures the window, and outside a test only the user starts one.
/// `city_spin`: it would turn the user's city, which only their pointer moves. `auth_answer`: it would lift the Curtain without Touch ID. `app_activated`: only macOS says which app is in front. `unhide`: it would bring back the windows the user
/// hid. `typing_time`: it
/// opens panes and types keys into the window, as only the user's own command does. `city_under`:
/// a test's city under a terminal, not a feature.
/// `repo_add`: it writes the user's settings, as only the user's own choice in the folder picker does.
/// `sneak_app_tree`: it would choose what sneak mode labels in another app. `calendar_call`: it
/// would raise or silence the user's meeting alert. `record_start`: it would film the window.
/// `listen_end`: it would end the user's transcript. `app_fixture`: it would make an app pane.
/// `audio_probe_start`: it would hear an app. `window_fixture`: it would make up another app's windows.
/// `slot_windows` would too, and `slot_make` would make a slot for the user.
/// `zoom_press`: it would put the window over the menu bar and the Dock as the user.
/// `pinch`: it would zoom the user's canvas or city as their trackpad does.
/// `modifier_flags`: it would take the keyboard from the user's app and bring ottospace forward.
/// `display_change`: no client needs it, and it makes the window draw by GPUI's own paths.
/// `displays_set`: it would make up displays that are not there. `side_rail`: it would move ottospace's window.
pub fn test_refusal(request: &Request, e2e: bool) -> Option<&'static str> {
    match request {
        _ if e2e => None,
        Request::Mouse { .. } | Request::Drag { .. } | Request::ComposeDrop { .. } => {
            Some("pointer requests are for tests (OTTOSPACE_E2E); use drop_pane, focus, close, enter and the like")
        }
        Request::Key { by, repeat, .. } if by.is_some() || *repeat => {
            Some("`as` and `repeat` are for tests (OTTOSPACE_E2E): a client's key is never the user's")
        }
        Request::Section { by: Some(_), .. } => {
            Some("`as` is for tests (OTTOSPACE_E2E): a client's section is never the user's")
        }
        Request::RepoAdd { .. } => Some(
            "repo_add is for tests (OTTOSPACE_E2E): only the user adds a directory to their settings, with the Repos section's +",
        ),
        Request::CaptureStart { .. } => {
            Some("capture_start is for tests (OTTOSPACE_E2E): only the user starts a capture, with the capture key")
        }
        Request::CityUnder { .. } => {
            Some("city_under is for tests (OTTOSPACE_E2E): the city behind panes is not built")
        }
        Request::AskBar { .. } => Some("ask_bar is for tests (OTTOSPACE_E2E): only the user asks"),
        Request::CitySpin => {
            Some("city_spin is for tests (OTTOSPACE_E2E): only the user turns the city, with the Developer command")
        }
        Request::AuthAnswer { .. } => {
            Some("auth_answer is for tests (OTTOSPACE_E2E): only macOS answers the Curtain's ask")
        }
        Request::AppActivated => {
            Some("app_activated is for tests (OTTOSPACE_E2E): only macOS says which app is in front")
        }
        Request::Unhide => Some("unhide is for tests (OTTOSPACE_E2E): only the user brings Taloplex back"),
        Request::TypingTime { .. } => {
            Some("typing_time is for tests (OTTOSPACE_E2E): only the user times typing, with the Developer command")
        }
        Request::BugStart => {
            Some("bug_start is for tests (OTTOSPACE_E2E): only the user reports a bug, with the bug button or its key")
        }
        Request::InspectorFixture { .. } => {
            Some("inspector_fixture is for tests (OTTOSPACE_E2E): only the user opens the inspector, on a hosted app")
        }
        Request::SneakAppTree { .. } => {
            Some("sneak_app_tree is for tests (OTTOSPACE_E2E): sneak mode reads the app's window itself")
        }
        Request::CommentFixture { .. } | Request::CommentInput { .. } => {
            Some("comment_fixture and comment_input are for tests (OTTOSPACE_E2E): only the user points at a window")
        }
        Request::CalendarCall { .. } => {
            Some("calendar_call is for tests (OTTOSPACE_E2E): Taloplex looks whether a call is on itself")
        }
        Request::RecordStart { .. } | Request::RecordStop => {
            Some("record_start and record_stop are for tests (OTTOSPACE_E2E): scripts/shot films its own instance")
        }
        Request::ListenEnd { .. } => {
            Some("listen_end is for tests (OTTOSPACE_E2E): only the user, the app or its sound ends a transcript")
        }
        Request::AppFixture { .. } => Some("app_fixture is for tests (OTTOSPACE_E2E): app panes hold real windows"),
        Request::DesktopFixture { .. } => {
            Some("desktop_fixture is for tests (OTTOSPACE_E2E): only Taloplex reads the desktop")
        }
        Request::ActFixture { .. } => {
            Some("act_fixture is for tests (OTTOSPACE_E2E): only Taloplex shows an agent's act")
        }
        Request::AxModeFixture { .. } => {
            Some("ax_mode_fixture is for tests (OTTOSPACE_E2E): Taloplex reads what an app is itself")
        }
        Request::SlotWindows { .. } => Some("slot_windows is for tests (OTTOSPACE_E2E): only Taloplex reports windows"),
        Request::SlotMake { .. } => {
            Some("slot_make is for tests (OTTOSPACE_E2E): only the user makes a slot, with ⋯ on an app pane's header")
        }
        Request::WindowFixture { .. } | Request::WindowFixtureClose { .. } => {
            Some("window_fixture is for tests (OTTOSPACE_E2E): Taloplex sees an app's new windows itself")
        }
        Request::AudioProbeStart | Request::AudioProbeStop => {
            Some("audio_probe_start and audio_probe_stop are for tests (OTTOSPACE_E2E): no client hears an app")
        }
        Request::WindowWidth { .. } => {
            Some("window_width is for tests (OTTOSPACE_E2E): only the user sizes their window")
        }
        Request::ZoomPress {} => {
            Some("zoom_press is for tests (OTTOSPACE_E2E): only the user's green button fills the display")
        }
        Request::Pinch { .. } => Some("pinch is for tests (OTTOSPACE_E2E): only the user's trackpad pinches"),
        Request::AskFront { .. } => {
            Some("ask_front is for tests (OTTOSPACE_E2E): only Taloplex sees which app is in front")
        }
        Request::ModifierFlags { .. } => {
            Some("modifier_flags is for tests (OTTOSPACE_E2E): only the user's own ⌘⌘ opens Ask")
        }
        Request::OptionKey { .. } => Some("option_key is for tests (OTTOSPACE_E2E): only the user dictates"),
        Request::InputMethod { .. } => {
            Some("input_method is for tests (OTTOSPACE_E2E): only the user's input method types")
        }
        Request::DisplayChange => {
            Some("display_change is for tests (OTTOSPACE_E2E): macOS says when the displays change")
        }
        Request::UiGallery { .. } => Some("ui_gallery is for tests (OTTOSPACE_E2E): it covers the user's workspace"),
        Request::SideRail { .. } => {
            Some("side_rail is for tests (OTTOSPACE_E2E): only the user's own hand calls or moves the rail")
        }
        Request::DisplaysSet { .. } => {
            Some("displays_set is for tests (OTTOSPACE_E2E): Taloplex reads the displays itself")
        }
        _ => None,
    }
}

/// Pane kinds a client may create. App panes come from `open_app`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneKind {
    #[default]
    Terminal,
    Empty,
}

/// A request waiting for the UI thread, where its reply goes, and the pass it carried (a task
/// agent's, from the file `$OTTOSPACE_TASK_PASS_FILE` names: `pass`).
pub struct Call {
    pub request: Request,
    pub reply: Sender<String>,
    pub pass: Option<Pass>,
    pub client: Option<UnixStream>,
}

/// A request line: its request, and its top-level `pass` if it has one (any request may: `ctl`
/// attaches it). A `pass` that is not 32 hex digits is an error, its text not repeated.
fn parse(line: &str) -> Result<(Request, Option<Pass>), String> {
    let fields = match serde_json::from_str::<serde_json::Value>(line).map_err(|err| err.to_string())? {
        serde_json::Value::Object(_) => Some(serde_json::from_str::<Fields>(line).map_err(|err| err.to_string())?.0),
        _ => None,
    };
    let Some((given, fields)) = fields.and_then(|mut fields| Some((fields.remove("pass")?, fields))) else {
        // As before: from the text.
        return Ok((serde_json::from_str(line).map_err(|err| err.to_string())?, None));
    };
    let pass = given.as_str().and_then(Pass::parse).ok_or("pass: 32 hex digits")?;
    Ok((Request::deserialize(serde_json::Value::Object(fields)).map_err(|err| err.to_string())?, Some(pass)))
}

/// A line's top-level fields, a key given twice refused: a `Value` lets the last win.
struct Fields(serde_json::Map<String, serde_json::Value>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Once;
        impl<'de> serde::de::Visitor<'de> for Once {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object, each key once")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut fields = serde_json::Map::new();
                while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                    if fields.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("a key given twice"));
                    }
                }
                Ok(Fields(fields))
            }
        }
        from.deserialize_map(Once)
    }
}

/// `$OTTOSPACE_SOCKET`, else `ottospace.sock` in the per-user temp dir.
pub fn path() -> PathBuf {
    std::env::var_os(ottospace_core::agents::SOCKET_VAR)
        .map_or_else(|| std::env::temp_dir().join("ottospace.sock"), PathBuf::from)
}

/// Listens on `path()`. Calls arrive on the returned channel; the UI thread polls it.
pub fn serve() -> io::Result<Receiver<Call>> {
    let path = path();
    // One owner per socket path: a lock file held for the life of the process. It closes the
    // gap where two instances starting together each take the other's socket for a stale one.
    let lock = fs::File::create(path.with_extension("lock"))?;
    if lock.try_lock().is_err() || UnixStream::connect(&path).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AddrInUse, "another Taloplex owns the socket"));
    }
    // The lock is ours from here: a failure below removes its file, which nobody else holds.
    let listener = bind(&path).inspect_err(|_| drop(fs::remove_file(path.with_extension("lock"))))?;
    let (calls, receiver) = channel();
    thread::spawn(move || {
        let _lock = lock; // held until the process exits
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let calls = calls.clone();
                    thread::spawn(move || handle(stream, calls));
                }
                // e.g. out of file descriptors: wait, do not spin.
                Err(_) => thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
    });
    Ok(receiver)
}

/// Listens at `path`, mode 0600.
fn bind(path: &Path) -> io::Result<UnixListener> {
    // Remove only a stale socket. Never delete some other file the path happens to name.
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path)?,
        Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "socket path is an existing file")),
        Err(_) => {}
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

fn handle(stream: UnixStream, calls: Sender<Call>) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let reply = match parse(&line) {
            Ok((request, pass)) => {
                let (reply, answer) = channel();
                let (cmd, received) = (crate::trace::name(&request), std::time::Instant::now());
                crate::trace::record("request", serde_json::json!({ "cmd": cmd }));
                let client = if matches!(
                    request,
                    Request::TaskDecision { .. } | Request::PaneFocus { .. } | Request::EditWait { .. }
                ) {
                    let Ok(client) = out.try_clone() else { return };
                    Some(client)
                } else {
                    None
                };
                let trace_read = matches!(request, Request::Trace);
                if calls.send(Call { request, reply, pass, client }).is_err() {
                    return;
                }
                ottospace_mac::wake::post();
                let reply = answer.recv().unwrap_or_else(|_| error("Taloplex is closing"));
                // Top-level keys only: text inside the reply has its quotes escaped.
                let (failed, stale) = (reply.contains(r#""ok":false"#), reply.contains(r#""stale":true"#));
                let took = received.elapsed().as_millis() as u64;
                let fields = serde_json::json!({ "cmd": cmd, "took_ms": took, "ok": !failed, "stale": stale });
                crate::trace::record("reply", fields);
                // Tests read the log as soon as a call returns. Only the socket thread waits.
                let test = std::env::var_os("OTTOSPACE_E2E").is_some();
                if test {
                    crate::event_log::drain();
                }
                if test && trace_read && !crate::chat_trace::drain(std::time::Duration::from_secs(4)) {
                    error("incomplete chat trace")
                } else {
                    reply
                }
            }
            Err(err) => error(&err),
        };
        // Whatever text it carries (a screen, a transcript, a session read): no live pass.
        let reply = crate::pass::hide(&reply);
        if writeln!(out, "{reply}").is_err() {
            return;
        }
    }
}

pub fn error(message: &str) -> String {
    serde_json::json!({ "ok": false, "error": message }).to_string()
}

/// Client side: `request` with the caller's pass (`pass::from_env`) attached, if it has one
/// and the request names none. A line that is not a JSON object, or gives a key twice, goes as it is.
pub fn with_pass(request: &str, pass: Option<&str>) -> String {
    let Some(pass) = pass.filter(|pass| !pass.is_empty()) else { return request.to_string() };
    match serde_json::from_str(request) {
        Ok(Fields(mut fields)) if !fields.contains_key("pass") => {
            fields.insert("pass".into(), pass.into());
            serde_json::Value::Object(fields).to_string()
        }
        _ => request.to_string(),
    }
}

/// Client side: sends one request line, returns the reply line.
pub fn send(path: &Path, request: &str) -> io::Result<String> {
    let mut stream = UnixStream::connect(path)?;
    writeln!(stream, "{request}")?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    Ok(reply.trim_end().to_string())
}

/// `task_snooze`'s default: a row's `s` snoozes as long.
fn an_hour() -> u64 {
    3600
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_snooze_defaults_to_an_hour() {
        let got: Request = serde_json::from_str(r#"{"cmd":"task_snooze","id":1}"#).unwrap();
        assert!(matches!(got, Request::TaskSnooze { id: 1, seconds: 3600 }));
    }

    #[test]
    fn a_pass_rides_on_any_request_and_never_reaches_the_request() {
        let hex = "0123456789abcdef0123456789abcdef";
        let line = with_pass(r#"{"cmd":"task_brief"}"#, Some(hex));
        let (request, pass) = parse(&line).expect("parsed");
        assert!(matches!(request, Request::TaskBrief { id: None, tab: None }));
        assert!(pass.is_some_and(|pass| pass.hex() == hex));
        // Any request carries one; none, no pass. One named already is kept.
        assert!(matches!(parse(&with_pass(r#"{"cmd":"state"}"#, Some(hex))), Ok((Request::State, Some(_)))));
        assert!(matches!(parse(r#"{"cmd":"state"}"#), Ok((Request::State, None))));
        assert_eq!(with_pass(r#"{"cmd":"state"}"#, None), r#"{"cmd":"state"}"#);
        assert_eq!(with_pass(r#"{"cmd":"state"}"#, Some("")), r#"{"cmd":"state"}"#);
        let own = r#"{"cmd":"state","pass":"x"}"#;
        assert_eq!(with_pass(own, Some(hex)), own);
        assert_eq!(with_pass("not json", Some(hex)), "not json");
        // A malformed pass is an error that does not repeat it; other mistakes are still caught.
        for bad in [r#"{"cmd":"state","pass":"hunter2"}"#, r#"{"cmd":"state","pass":7}"#] {
            let err = parse(bad).err().expect(bad);
            assert!(err.contains("32 hex digits") && !err.contains("hunter2"), "{err}");
        }
        assert!(parse(&with_pass(r#"{"cmd":"split","extra":1}"#, Some(hex))).is_err());
        assert!(parse(r#"{"cmd":"split","axis":"sideways"}"#).is_err());
        assert!(parse(&with_pass(r#"{"cmd":"nope"}"#, Some(hex))).is_err());
        // A key given twice is refused, with a pass or without, and the pass is not repeated.
        assert!(parse(r#"{"cmd":"focus","pane":1,"pane":2}"#).is_err());
        for twice in [
            with_pass(r#"{"cmd":"focus","pane":1,"pane":2}"#, Some(hex)),
            format!(r#"{{"cmd":"state","cmd":"quit","pass":"{hex}"}}"#),
            format!(r#"{{"cmd":"state","pass":"{hex}","pass":"{hex}"}}"#),
        ] {
            let err = parse(&twice).err().expect(&twice);
            assert!(!err.contains(hex), "{err}");
        }
    }

    #[test]
    fn what_is_for_tests_answers_only_in_a_test_run() {
        let parse = |line: &str| serde_json::from_str::<Request>(line).expect(line);
        let pointer = [
            r#"{"cmd":"mouse","action":"down","x":300,"y":60}"#,
            r#"{"cmd":"mouse","action":"down","x":300,"y":60,"as":"user"}"#,
            r#"{"cmd":"mouse","action":"down","button":"right","x":300,"y":60,"as":"user"}"#,
            r#"{"cmd":"mouse","action":"down","button":"middle","x":300,"y":60,"as":"user"}"#,
            r#"{"cmd":"mouse","action":"wheel","x":300,"y":60,"dy":3}"#,
            r#"{"cmd":"mouse","action":"exit","x":300,"y":60}"#,
            r#"{"cmd":"drag","from":[300,60],"to":[900,400]}"#,
            r#"{"cmd":"drag","from":[300,60],"to":[900,400],"as":"user"}"#,
            r#"{"cmd":"compose_drop","paths":["/tmp/a.txt"]}"#,
        ];
        for line in pointer {
            assert!(test_refusal(&parse(line), false).expect(line).contains("drop_pane"));
            assert_eq!(test_refusal(&parse(line), true), None);
        }
        // A key as the user, or held: never outside a test run, whatever else it carries.
        let user = [
            r#"{"cmd":"key","keys":"cmd-q","as":"user"}"#,
            r#"{"cmd":"key","keys":"q","repeat":true}"#,
            r#"{"cmd":"key","keys":"enter","as":"user","repeat":true}"#,
            r#"{"cmd":"section","section":"tasks","as":"user"}"#,
        ];
        for line in user {
            assert!(test_refusal(&parse(line), false).expect(line).contains("never the user's"));
            assert_eq!(test_refusal(&parse(line), true), None);
        }
        // Nobody but the user: no other sender has a name, and no other request takes one.
        for line in [
            r#"{"cmd":"key","keys":"q","as":"system"}"#,
            r#"{"cmd":"key","keys":"q","as":"socket"}"#,
            r#"{"cmd":"type","text":"q","as":"user"}"#,
            r#"{"cmd":"split","as":"user"}"#,
            r#"{"cmd":"mouse_down","x":1,"y":1,"as":"user"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(line).is_err(), "{line}");
        }
        // Nor a capture: it would hand any client a hosted app's picture and text.
        let capture = parse(r#"{"cmd":"capture_start","pane":1}"#);
        assert!(test_refusal(&capture, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&capture, true), None);
        // Nor a bug report: it pictures the window.
        let bug = parse(r#"{"cmd":"bug_start"}"#);
        assert!(test_refusal(&bug, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&bug, true), None);
        let under = parse(r#"{"cmd":"city_under","pane":2,"opacity":0.85}"#);
        assert!(test_refusal(&under, false).is_some() && test_refusal(&under, true).is_none());
        // Nor a spin: it turns the user's city.
        let spin = parse(r#"{"cmd":"city_spin"}"#);
        assert!(test_refusal(&spin, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&spin, true), None);
        // Nor an unhide: it brings back the windows the user hid.
        let unhide = parse(r#"{"cmd":"unhide"}"#);
        assert!(test_refusal(&unhide, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&unhide, true), None);
        // Nor timed typing: it opens panes and types into the window.
        let typing = parse(r#"{"cmd":"typing_time","full":true,"busy":true}"#);
        assert!(test_refusal(&typing, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&typing, true), None);
        // Nor the green button: it fills the display as the user.
        let zoom = parse(r#"{"cmd":"zoom_press"}"#);
        assert!(test_refusal(&zoom, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&zoom, true), None);
        // A tab out's window is gone: its `tab` is refused, not taken as the main window.
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"zoom_press","tab":2}"#).is_err());
        // Nor a pinch: it would zoom as the user's trackpad.
        let pinch = parse(r#"{"cmd":"pinch","x":10,"y":10,"magnification":0.1,"as":"user"}"#);
        assert!(test_refusal(&pinch, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&pinch, true), None);
        // Nor ⌘⌘: it would take the keyboard from the user's app.
        let taps = parse(r#"{"cmd":"modifier_flags","changes":[{"at":0,"cmd":true},{"at":80,"cmd":false}]}"#);
        assert!(test_refusal(&taps, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&taps, true), None);
        // Nor dictation's key: it would open the user's microphone.
        let option = parse(r#"{"cmd":"option_key","down":true}"#);
        assert!(test_refusal(&option, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&option, true), None);
        // Nor the input method's words: they would type as the user.
        let ime = parse(r#"{"cmd":"input_method","mark":"に","selected":[1,1]}"#);
        assert!(test_refusal(&ime, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&ime, true), None);
        // Nor the inspector: only the user opens it, on a window they host.
        let tree =
            r#"{"root":{"role":"AXWindow"},"count":1,"truncated":{"depth":false,"nodes":false,"timeout":false}}"#;
        let fixture = parse(&format!(r#"{{"cmd":"inspector_fixture","app":"A","tree":{tree}}}"#));
        assert!(test_refusal(&fixture, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&fixture, true), None);
        let ordinary = [
            r#"{"cmd":"drop_pane","source":3,"target":1,"zone":"left"}"#,
            r#"{"cmd":"key","keys":"cmd-q"}"#,
            r#"{"cmd":"state"}"#,
        ];
        for line in ordinary {
            assert_eq!(test_refusal(&parse(line), false), None);
        }
        // Nor a directory for the Repos list: it is written to the user's settings.
        let add = parse(r#"{"cmd":"repo_add","path":"/tmp/app"}"#);
        assert!(test_refusal(&add, false).expect("refused").contains("only the user"));
        assert_eq!(test_refusal(&add, true), None);
        // Nor a recording of the window, nor hearing an app.
        let probe = [
            r#"{"cmd":"audio_probe_start"}"#,
            r#"{"cmd":"audio_probe_stop"}"#,
            r#"{"cmd":"displays_set","displays":[{"uid":"a","frame":[0,0,800,600]}]}"#,
        ];
        for line in
            [r#"{"cmd":"record_start","dir":"/tmp/rec"}"#, r#"{"cmd":"record_stop"}"#, r#"{"cmd":"display_change"}"#]
                .into_iter()
                .chain(probe)
                .chain([r#"{"cmd":"ui_gallery","on":true}"#])
                .chain([r#"{"cmd":"window_fixture","pane":1,"size":[900,700]}"#])
                .chain([r#"{"cmd":"window_fixture_close","window":800001}"#])
                .chain([
                    r#"{"cmd":"slot_windows","look":{"name":"Meetings","running":true,"windows":[],"displays":[]}}"#,
                ])
                .chain([r#"{"cmd":"slot_make","pane":2,"slot":{"select":{}}}"#])
        {
            assert!(test_refusal(&parse(line), false).expect(line).contains("for tests"));
            assert_eq!(test_refusal(&parse(line), true), None);
        }
    }
}
