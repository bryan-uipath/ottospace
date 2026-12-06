//! Workbooks: saved, named sets of tabs for a context that comes back ("Maestro DRI"). Each tab
//! is recorded as a tab's mark is, less window titles; one file each. Design: `docs/ai/workbook.md`.

use serde::{Deserialize, Serialize};

use crate::edit::{Edit, Field};
use crate::layout::Node;
use crate::marks::{self, Extra, MAX_NAME, MarkInput, Need, PaneRecord, RecordKind, TabRecord};
use crate::model::{Action, Effect, Kind, Model, Origin, Owner, PaneId, Section, Space, Tab};
use crate::notice::{self, Notice};
use crate::tasks::{NOTICE_MS, TaskId};

pub type WorkbookId = u32;

/// The `version` of a workbook's file this build writes. It reads 1 too: stage 1's, one tab.
pub const VERSION: u32 = 2;

/// The most tabs a workbook keeps.
pub const MAX_TABS: usize = 32;

/// The largest file a workbook may have: the shell reads no larger one. A save that would
/// write one is refused, so what is saved always reads back. Room for `MAX_BOOK_HISTORY` of
/// terminal history, as JSON.
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

const TOO_LARGE: &str = "the workspace would be too large to read back";
const EMPTY: &str = "a tab with nothing in it has nothing to save";

/// Why a client's workbook action does nothing: they are the user's files and apps.
pub const USERS_ALONE: &str = "only the user makes, saves, opens, renames or deletes a workspace";
/// Why a client's step that would put a closing workspace back on the row is refused.
pub const CLOSING: &str = "that workspace is closing: only the user's Undo brings it back";
/// Why a step not the user's that would open a pane in a closing workspace is refused.
pub const CLOSING_OPENS: &str = "that workspace is closing: nothing opens in it";
/// Why a client's list of workspaces is refused: ottospace reads them from the folder, at start.
pub const READ_ALONE: &str = "only ottospace reads the workspaces folder";

/// What the shell read of its terminals at a save: each one's directory, and its history.
type Read<'a> = (&'a [(PaneId, String)], &'a [(PaneId, History)]);

/// The lines of a terminal's history a workbook keeps by default (`workbook_scrollback_lines`), and at most.
pub const HISTORY_LINES: usize = 500;
pub const MAX_HISTORY_LINES: usize = 2000;
/// The longest line kept, in characters, and the most bytes of one terminal's lines.
const MAX_LINE: usize = 1000;
const MAX_HISTORY_BYTES: usize = 64 * 1024;
/// The most bytes of history one workbook keeps, its terminals together: its file stays small.
pub const MAX_BOOK_HISTORY: usize = 1024 * 1024;
/// The longest command kept, in characters. A longer one is not kept: cut, it would run something else.
pub const MAX_COMMAND: usize = 1024;
/// Above any place a drag gives (`Workbook::order`).
const MAX_ORDER: u32 = 1 << 20;

/// What a terminal showed when its workbook was saved, and the program it ran then: kept in its
/// pane's record as `history`. Untrusted when read (another program may have written the
/// file): cleaned when kept, and again whenever it is used. Never in the state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub lines: Vec<String>,
    /// The command line of the program in front, e.g. "npm run dev". Typed on the prompt when
    /// the workbook opens, never run: the user presses ↵.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// When it was saved, in ms since 1970.
    #[serde(default)]
    pub saved: u64,
}

/// `text` without escape sequences (CSI, OSC, DCS and the like) and characters that do not
/// show; a tab is a space. e.g. "\x1b[31mred\x1b[0m" → "red".
fn plain_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_escape(&mut chars),
            '\t' => out.push(' '),
            c if crate::capture::shows(c) => out.push(c),
            _ => {}
        }
    }
    out
}

/// Skips the rest of a terminal escape sequence whose ESC was just read: CSI to its final
/// byte; OSC, DCS, SOS, PM and APC to BEL or `ESC \`; anything else, one character.
pub fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars>) {
    match chars.next() {
        // CSI: parameters, then one final byte from @ to ~.
        Some('[') => {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            while let Some(c) = chars.next() {
                if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                    break;
                }
            }
        }
        _ => {}
    }
}

impl History {
    /// As a workbook keeps it: the last `most` lines (at most `MAX_HISTORY_LINES`), each plain,
    /// cut to `MAX_LINE` and its secrets hidden, `MAX_HISTORY_BYTES` in all; and a command that is one plain line
    /// of at most `MAX_COMMAND` characters with nothing credential-shaped in it, else none.
    pub fn kept(&self, most: usize) -> History {
        let most = most.min(MAX_HISTORY_LINES);
        let lines = self.lines.iter().flat_map(|text| text.split(['\n', '\r']));
        let lines: Vec<String> = lines.map(|line| plain_text(line).chars().take(MAX_LINE).collect()).collect();
        // Credential-shaped text hidden, best effort (`secrets`).
        let lines = crate::secrets::hide_lines(lines);
        let mut lines: Vec<String> = lines[lines.len().saturating_sub(most)..].to_vec();
        while lines.iter().map(String::len).sum::<usize>() > MAX_HISTORY_BYTES {
            lines.remove(0);
        }
        let command = self.command.as_deref().map(str::trim).filter(|command| {
            !command.is_empty()
                && command.chars().count() <= MAX_COMMAND
                && command.chars().all(crate::capture::shows)
                && !crate::secrets::holds_secret(command)
        });
        History { lines, command: command.map(String::from), saved: self.saved }
    }

    fn bytes(&self) -> usize {
        self.lines.iter().map(String::len).sum::<usize>() + self.command.as_ref().map_or(0, String::len)
    }
}

/// A terminal record's history, as it is used: cleaned again. `None`: none, or none that reads.
pub fn history_of(pane: &PaneRecord) -> Option<History> {
    let kept: History = serde_json::from_value(pane.extra.get("history")?.clone()).ok()?;
    let kept = kept.kept(MAX_HISTORY_LINES);
    (pane.kind == RecordKind::Terminal && (!kept.lines.is_empty() || kept.command.is_some())).then_some(kept)
}

/// `ms` since 1970 as a minute of the time zone `offset` seconds east of UTC (the shell reads
/// it): "2026-11-13 15:02".
fn local_minute(ms: u64, offset: i64) -> String {
    let at = (ms / 1000) as i64 + offset;
    let (days, secs) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    let (year, month, day) = crate::ics::civil(days);
    format!("{year}-{month:02}-{day:02} {:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// What the shell writes into a restored terminal's view, before its shell starts: the saved
/// lines in grey, then a divider that says when, and what is typed on the prompt below it.
/// Written to the view, never to the shell: nothing of it runs. `offset`: the local time zone's,
/// in seconds east of UTC, for the date.
pub fn history_view(history: &History, offset: i64) -> Vec<u8> {
    let history = history.kept(MAX_HISTORY_LINES);
    let mut text = String::new();
    for line in &history.lines {
        text.push_str(&format!("\x1b[90m{line}\x1b[0m\r\n"));
    }
    text.push_str(&format!("\x1b[90m{}\x1b[0m\r\n", divider(&history, offset, true)));
    text.into_bytes()
}

/// The divider below a history: "── saved 2026-11-13 15:02 ──", naming its command if `command`.
fn divider(history: &History, offset: i64, command: bool) -> String {
    let typed =
        history.command.as_ref().filter(|_| command).map(|command| format!(" · on the prompt, ↵ runs: {command}"));
    format!("── saved {}{} ──", local_minute(history.saved, offset), typed.unwrap_or_default())
}

/// What a terminal's history is saved as, its command aside. `opened`: the history it opened
/// with (`offset` as for `history_view`); `text`: all it shows now, that view included; `typed`:
/// the user typed into it. The opened lines are carried as they were, once; a block of what this
/// run printed below their divider is added only if the user typed and it printed something.
/// e.g. opened ["a"], text "a\n── saved … ──\n$ ls\nb", typed → ["a", "── saved … ──", "$ ls", "b"].
pub fn next_history(opened: Option<&History>, offset: i64, text: &str, typed: bool, now: u64, most: usize) -> History {
    let lines: Vec<&str> = if most == 0 { Vec::new() } else { text.lines().collect() };
    let Some(opened) = opened.filter(|_| most > 0).map(|opened| opened.kept(MAX_HISTORY_LINES)) else {
        let lines = if typed { lines.iter().map(|line| line.to_string()).collect() } else { Vec::new() };
        return History { lines, command: None, saved: now }.kept(most);
    };
    // The view's divider: below its lines, or below their last ones if the oldest scrolled out
    // (a `clear` took them all: none is). Not found, all is new.
    let (shown, count) = (divider(&opened, offset, true), opened.lines.len());
    let view = |at: usize| {
        let tail = opened.lines[count - at..].iter().map(|line| line.trim_end());
        lines.get(at) == Some(&shown.as_str())
            && (at == count || lines[..at].iter().map(|line| line.trim_end()).eq(tail))
    };
    let below = (0..=count).rev().find(|at| view(*at)).map_or(0, |at| at + 1);
    let new = &lines[below..];
    if !typed || new.iter().all(|line| line.trim().is_empty()) {
        return History { command: None, ..opened }.kept(most);
    }
    let mut kept = opened.lines.clone();
    kept.push(divider(&opened, offset, false));
    kept.extend(new.iter().map(|line| line.to_string()));
    History { lines: kept, command: None, saved: now }.kept(most)
}

/// A workbook's histories fitted: to `MAX_BOOK_HISTORY`, then the last ones dropped until its
/// file is small enough to read back (JSON adds to each line). A file too large without any
/// history is still too large: `sized` refuses it.
fn fit(book: &mut Workbook) {
    fit_history(&mut book.tabs);
    while sized(book).is_err() {
        let held = book
            .tabs
            .iter_mut()
            .flat_map(|tab| tab.panes.iter_mut())
            .rev()
            .find(|pane| pane.extra.contains_key("history"));
        match held {
            Some(pane) => drop(pane.extra.remove("history")),
            None => break,
        }
    }
}

/// Each terminal's history in `tabs`, cleaned, until `MAX_BOOK_HISTORY` is spent: later ones keep none.
pub(crate) fn fit_history(tabs: &mut [TabRecord]) {
    let mut left = MAX_BOOK_HISTORY;
    for pane in tabs.iter_mut().flat_map(|tab| tab.panes.iter_mut()) {
        let Some(history) = history_of(pane) else {
            pane.extra.remove("history");
            continue;
        };
        match history.bytes() <= left {
            true => {
                left -= history.bytes();
                pane.extra.insert("history".into(), serde_json::json!(history));
            }
            false => drop(pane.extra.remove("history")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workbook {
    /// This run's name for it. Not kept.
    #[serde(skip)]
    pub id: WorkbookId,
    pub version: u32,
    /// Its name for good, and its file's: `<uid>.json`. 16 hex digits, made up by the shell.
    #[serde(rename = "id")]
    pub uid: String,
    pub name: String,
    /// Its tabs, in the order they open.
    pub tabs: Vec<TabRecord>,
    /// The task it is bound to: started in it by the user's ↵, the workspace is that task's
    /// space until the task is dismissed or gone. One workspace a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// Its default worktree: a repository's checkout (its own folder counts) where its new
    /// terminals and tasks start. Set by the user's Repos click; `None`: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Its place in the Workspaces section once the user dragged one there (`Workbooks::renumber`).
    /// None in every file before that: the section is by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    /// The id of each tab's open tab, this run, by place in `tabs`. Shorter than `tabs`: the rest are closed.
    #[serde(skip)]
    pub live: Vec<Option<u32>>,
    /// Kept: its file is written and it stays listed once closed. A new one (+, a pane put on
    /// Home) is temporary until renamed, saved into, kept (`WorkbookKeep`) or given a task or a
    /// default worktree; never temporary again. A file read is kept.
    #[serde(skip)]
    pub kept: bool,
    /// Closed by the user while temporary: off the list, its space hidden, until this time (ms)
    /// its Undo is offered for. Then its tabs close and it goes; × on the offer ends it at once.
    #[serde(skip)]
    pub closing: Option<u64>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// True if `uid` may name a file: exactly 16 lowercase hex digits. e.g. "9f3a61c2d4e5b708".
pub fn valid_uid(uid: &str) -> bool {
    uid.len() == 16 && uid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Reads one workbook's file. `stem`: the file's name without `.json`, which must be the id
/// inside: `x copy.json` is not `x`. A version 1 file reads as version 2: the same shape.
pub fn parse(text: &str, stem: &str) -> Result<Workbook, String> {
    let mut book: Workbook = serde_json::from_str(text).map_err(|err| err.to_string())?;
    if !matches!(book.version, 1 | VERSION) {
        return Err(format!("version {} is not one this build reads", book.version));
    }
    // Stage 1 never saved a history: one in such a file was put there by something else.
    if book.version == 1 {
        book.tabs.iter_mut().flat_map(|tab| tab.panes.iter_mut()).for_each(|pane| drop(pane.extra.remove("history")));
    }
    book.version = VERSION;
    fit_history(&mut book.tabs);
    if !valid_uid(&book.uid) || book.uid != stem {
        return Err("its id is not its file's name".into());
    }
    book.name = marks::clean(&book.name);
    // A default that could be no folder reads as none.
    book.worktree = book.worktree.take().filter(|path| crate::tasks::folder_fits(path));
    // A place no drag gives reads as none, so one more never overflows.
    book.order = book.order.filter(|order| *order < MAX_ORDER);
    // Written before temporary workspaces were: kept, as every file is.
    book.kept = true;
    match book.unsound() {
        Some(wrong) => Err(wrong.into()),
        None => Ok(book),
    }
}

/// The text of a workbook's file.
pub fn write(book: &Workbook) -> String {
    crate::pretty_json(book)
}

/// `Ok` if `book`'s file reads back: no larger than `MAX_FILE_BYTES`, with room for its id and a
/// name of `MAX_NAME` characters it may not have yet.
fn sized(book: &Workbook) -> Result<(), String> {
    (write(book).len() + 256 <= MAX_FILE_BYTES).then_some(()).ok_or_else(|| TOO_LARGE.into())
}

impl Workbook {
    fn new(uid: String, name: String, tabs: Vec<TabRecord>) -> Self {
        let (live, extra) = (Vec::new(), Extra::new());
        let (kept, closing) = (false, None);
        let (task, worktree, order) = (None, None, None);
        Workbook { id: 0, version: VERSION, uid, name, tabs, task, worktree, order, live, kept, closing, extra }
    }

    /// What is wrong with it as read from disk, if anything.
    fn unsound(&self) -> Option<&'static str> {
        if self.name.is_empty() {
            return Some("it has no name");
        }
        // No tab: a new one (+), nothing saved into it yet.
        match self.tabs.len() {
            n if n > MAX_TABS => Some("it has too many tabs"),
            _ => self.tabs.iter().find_map(TabRecord::unsound),
        }
    }

    /// The panes its tabs hold, tab by tab: on show, then kept behind.
    fn panes(&self) -> Vec<&PaneRecord> {
        self.tabs.iter().flat_map(TabRecord::held).collect()
    }

    /// Everything it is opened with: each terminal's directory, each app.
    pub fn needs(&self) -> Vec<Need> {
        self.panes().into_iter().filter_map(PaneRecord::needs).collect()
    }

    /// The open tab of its tab at `at`.
    pub fn live(&self, at: usize) -> Option<u32> {
        self.live.get(at).copied().flatten()
    }

    pub(crate) fn set_live(&mut self, at: usize, tab: Option<u32>) {
        if self.live.len() <= at {
            self.live.resize(at + 1, None);
        }
        self.live[at] = tab;
    }

    /// The place among its tabs of the open tab `tab`.
    fn place_of(&self, tab: u32) -> Option<usize> {
        self.live.iter().position(|live| *live == Some(tab))
    }

    /// The title its tab at `at` opens with: a workbook of one tab names it, as stage 1 did.
    fn title(&self, at: usize) -> String {
        match self.tabs.len() {
            1 => self.name.clone(),
            _ => self.tabs.get(at).map(|tab| tab.title.clone()).unwrap_or_default(),
        }
    }
}

/// What the section offers to take back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Deleted,
    Updated,
    /// A temporary workspace closed: it goes when the offer ends.
    Closed,
}

impl Change {
    pub fn title(self) -> &'static str {
        match self {
            Change::Deleted => "Workspace deleted",
            Change::Updated => "Workspace updated",
            Change::Closed => "Workspace closed",
        }
    }
}

/// The last delete or update, and the workbook as it was.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    change: Change,
    before: Workbook,
    until: u64,
    /// Deleted: the tabs that were in its space, and the workspace made for them, if one was.
    tabs: Vec<u32>,
    made: Option<WorkbookId>,
    /// Saved again or added to: what the save kept, said in place of "Workspace updated".
    note: Option<String>,
}

/// A pane of a workbook's tab, as the state lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowPane {
    /// `terminal`, `app` or `empty`.
    pub kind: &'static str,
    /// An app pane's app, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// A terminal's saved history: how many lines, and whether a command waits on its prompt.
    /// Counts only: the text is never in the state.
    #[serde(skip_serializing_if = "is_zero")]
    pub lines: usize,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_command: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One tab of a workbook, as its row lists it when unfolded.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RowTab {
    pub title: String,
    pub panes: Vec<RowPane>,
    /// e.g. "2 terminals · Chrome".
    pub summary: String,
    /// It is open now: `tab` is that tab's `id`.
    pub open: bool,
    pub tab: Option<u32>,
}

/// A workbook as the bar and the state show it. No directory: the state names kinds only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkbookRow {
    pub id: WorkbookId,
    pub name: String,
    /// The panes of all its tabs, tab by tab.
    pub panes: Vec<RowPane>,
    /// e.g. "3 tabs · 4 terminals · Chrome, Slack"; one tab: "2 terminals · Chrome, Slack".
    pub summary: String,
    /// Its space is on the top row, or one of its tabs is open: `tab` is the first open one's `id`.
    pub open: bool,
    pub tab: Option<u32>,
    pub tabs: Vec<RowTab>,
    /// Its tabs are listed under it. Only a workbook of more than one tab unfolds.
    pub unfolded: bool,
    /// The task it is bound to: its space on the top row is that task's.
    pub task: Option<TaskId>,
    /// The badge its row shows: its space's task not done (`Model::space_task`). Drawn only.
    #[serde(skip)]
    pub badge: Option<TaskId>,
}

/// A closing temporary workspace, as the section lists it with its Undo.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClosingRow {
    pub id: WorkbookId,
    pub name: String,
}

/// The workbooks, by name (a folder of files has no order of its own) until the user drags one:
/// then in the user's order (`Workbook::order`), a new one last.
#[derive(Debug, Default)]
pub struct Workbooks {
    pub list: Vec<Workbook>,
    next: WorkbookId,
    offer: Option<Offer>,
    /// The workbooks whose tabs are listed under them, this run.
    unfolded: Vec<WorkbookId>,
}

impl Workbooks {
    pub fn get(&self, id: WorkbookId) -> Option<&Workbook> {
        self.list.iter().find(|book| book.id == id)
    }

    fn get_mut(&mut self, id: WorkbookId) -> Option<&mut Workbook> {
        self.list.iter_mut().find(|book| book.id == id)
    }

    /// `name`, or `name 2`, `name 3`: no two workbooks share a name, nor one the name of a
    /// workbook an undo may bring back.
    fn unique_name(&self, name: &str, but: Option<WorkbookId>) -> String {
        let books = || self.list.iter().chain(self.deleted());
        let taken = |name: &str| books().any(|book| Some(book.id) != but && book.name == name);
        marks::unique_name(name, "workspace", taken)
    }

    /// Adds a workbook, with a name no other has. `id` 0: a new id.
    pub(crate) fn add(&mut self, mut book: Workbook) -> WorkbookId {
        if book.id == 0 {
            self.next += 1;
            book.id = self.next;
        }
        book.name = self.unique_name(&book.name, None);
        // A place another has since (an undo's, after a drag): it goes last.
        if self.list.iter().any(|other| other.order.is_some() && other.order == book.order) {
            book.order = None;
        }
        let id = book.id;
        self.list.push(book);
        self.sort();
        id
    }

    fn sort(&mut self) {
        if self.list.iter().all(|book| book.order.is_none()) {
            return self.list.sort_by_key(|book| book.name.to_lowercase());
        }
        self.list.sort_by_key(|book| book.order.unwrap_or(u32::MAX));
        // One with no place (new, or from an older build's file) takes the next, after the others.
        for at in 0..self.list.len() {
            if self.list[at].order.is_none() {
                let next = self.list.iter().filter_map(|book| book.order).max().map_or(0, |last| last + 1);
                self.list[at].order = Some(next);
            }
        }
    }

    /// The order as it is now becomes the user's: each place numbered, kept in its file.
    pub(crate) fn renumber(&mut self) {
        (0..).zip(&mut self.list).for_each(|(at, book)| book.order = Some(at));
    }

    /// The workspace `made` took tabs `ids` of no space: if they are the deleted one's, its undo
    /// takes them back and `made` with them.
    pub(crate) fn note_made(&mut self, ids: &[u32], made: WorkbookId) {
        let offer = self.offer.as_mut().filter(|offer| offer.change == Change::Deleted);
        if let Some(offer) = offer.filter(|offer| offer.tabs.iter().any(|tab| ids.contains(tab))) {
            offer.made = Some(made);
        }
    }

    /// Takes workbook `id` off the list: its file goes at the next store.
    pub(crate) fn take(&mut self, id: WorkbookId) -> Option<Workbook> {
        let at = self.list.iter().position(|book| book.id == id)?;
        Some(self.list.remove(at))
    }

    /// The workbook bound to task `task`.
    pub fn bound_to(&self, task: TaskId) -> Option<WorkbookId> {
        self.list.iter().find(|book| book.task == Some(task)).map(|book| book.id)
    }

    /// A done task's own worktree at `path` was removed: a workspace whose default it was falls
    /// back to the repository it came from, so a new task there starts in a folder that is.
    /// Which ones, for an Undo to give back (`default_back`).
    pub(crate) fn default_gone(&mut self, path: &str, repo: &str) -> Vec<WorkbookId> {
        let books = self.list.iter_mut().filter(|book| book.worktree.as_deref() == Some(path));
        books.map(|book| (book.worktree = Some(repo.to_string()), book.id).1).collect()
    }

    /// The worktree is back: each of `ids` still on `repo` has it as its default again.
    pub(crate) fn default_back(&mut self, ids: &[WorkbookId], repo: &str, path: &str) {
        let books =
            self.list.iter_mut().filter(|book| ids.contains(&book.id) && book.worktree.as_deref() == Some(repo));
        books.for_each(|book| book.worktree = Some(path.to_string()));
    }

    /// Binds a workbook to a task, or (`None`) unbinds it. Bound, it is kept. A closing one is
    /// bound to none: it goes when its Undo runs out.
    pub(crate) fn bind(&mut self, id: WorkbookId, task: Option<TaskId>) {
        if let Some(book) = self.get_mut(id).filter(|book| task.is_none() || book.closing.is_none()) {
            book.task = task;
            book.kept |= task.is_some();
        }
    }

    /// Sets a workbook's default worktree, or (`None`) clears it. With one, it is kept.
    pub(crate) fn set_worktree(&mut self, id: WorkbookId, worktree: Option<String>) {
        if let Some(book) = self.get_mut(id) {
            book.worktree = worktree.filter(|path| crate::tasks::folder_fits(path));
            book.kept |= book.worktree.is_some();
        }
    }

    /// Whether workbook `id` is kept: false for a temporary one, and for none.
    pub fn is_kept(&self, id: WorkbookId) -> bool {
        self.get(id).is_some_and(|book| book.kept)
    }

    /// Whether workbook `id` is a temporary one the user closed, its Undo still offered.
    pub fn closing(&self, id: WorkbookId) -> bool {
        self.get(id).is_some_and(|book| book.closing.is_some())
    }

    /// The workbooks the section lists: all but those closing.
    pub fn listed(&self) -> impl Iterator<Item = &Workbook> {
        self.list.iter().filter(|book| book.closing.is_none())
    }

    /// The temporary workspaces the user closed whose Undo still stands, in the list's order: the section
    /// lists each under the others with its own Undo (`WorkbookReopen`), until its time is up.
    pub fn closing_rows(&self) -> Vec<ClosingRow> {
        let closing = self.list.iter().filter(|book| book.closing.is_some());
        closing.map(|book| ClosingRow { id: book.id, name: book.name.clone() }).collect()
    }

    /// The workbooks whose files the shell writes: the kept ones. A temporary one has none.
    pub fn stored(&self) -> impl Iterator<Item = &Workbook> {
        self.list.iter().filter(|book| book.kept)
    }

    /// Unbinds each workbook for which `loose` says so, of its id and its task.
    pub(crate) fn unbind_where(&mut self, loose: impl Fn(WorkbookId, TaskId) -> bool) {
        for book in &mut self.list {
            book.task = book.task.filter(|task| !loose(book.id, *task));
        }
    }

    /// The space a workbook's tabs are of: its own, or its task's while it is bound to one.
    pub(crate) fn space_of(&self, of: &Owner) -> Owner {
        let task = match of {
            Owner::Workbook { id } => self.get(*id).and_then(|book| book.task),
            _ => None,
        };
        task.map_or(of.clone(), |id| Owner::Task { id })
    }

    /// The workbook whose delete may still be taken back.
    fn deleted(&self) -> Option<&Workbook> {
        self.offer.as_ref().filter(|offer| offer.change == Change::Deleted).map(|offer| &offer.before)
    }

    /// Whether a file name is one's: a listed workbook's, or one's that an undo may bring back.
    fn holds(&self, uid: &str) -> bool {
        self.list.iter().chain(self.deleted()).any(|book| book.uid == uid)
    }

    /// A closed tab is no workbook's any more: a later tab may get its id. Also a tab saved
    /// into another workbook: a tab stands for one workbook's tab at most.
    pub(crate) fn forget_tab(&mut self, tab: u32) {
        let books = self.list.iter_mut().chain(self.offer.as_mut().map(|offer| &mut offer.before));
        books.flat_map(|book| book.live.iter_mut()).filter(|live| **live == Some(tab)).for_each(|live| *live = None);
        // Its id may be a later tab's: a delete's undo takes back none of that one.
        if let Some(offer) = self.offer.as_mut() {
            offer.tabs.retain(|id| *id != tab);
        }
    }

    /// The workbook and place of the open tab `tab`.
    pub fn entry_of(&self, tab: u32) -> Option<(WorkbookId, usize)> {
        self.list.iter().find_map(|book| Some((book.id, book.place_of(tab)?)))
    }

    /// True if its tabs are listed under it.
    pub fn unfolded(&self, id: WorkbookId) -> bool {
        self.unfolded.contains(&id) && self.get(id).is_some_and(|book| book.tabs.len() > 1)
    }

    /// The change the section offers to take back, while it offers.
    pub fn offered(&self) -> Option<Change> {
        self.offer.as_ref().map(|offer| offer.change)
    }

    /// The offer as the toast says it: nothing in the section moves.
    pub fn notice(&self) -> Option<Notice> {
        let offer = self.offer.as_ref()?;
        let text = offer.note.clone().unwrap_or_else(|| offer.change.title().into());
        Some(Notice { kind: notice::Kind::Undo, text })
    }

    /// × on the bar: the offer it says ends, as when its time is up. One said since stays.
    pub(crate) fn dismiss(&mut self, text: &str) {
        if self.notice().is_some_and(|said| said.text == text) {
            // A closed temporary workspace's: it goes now, as when its time is up.
            let closed = self.offer.take().filter(|offer| offer.change == Change::Closed);
            if let Some(book) = closed.and_then(|offer| self.get_mut(offer.before.id)) {
                book.closing = book.closing.map(|_| 0);
            }
        }
    }

    /// True if the offer's time is up at `now`, or a closed temporary workspace's (its offer
    /// may have been taken by another since).
    pub(crate) fn due(&self, now: u64) -> bool {
        let closed = self.list.iter().any(|book| book.closing.is_some_and(|until| until <= now));
        closed || self.offer.as_ref().is_some_and(|offer| offer.until <= now)
    }

    /// When `due` turns true next.
    pub(crate) fn next_due(&self) -> Option<u64> {
        let closing = self.list.iter().filter_map(|book| book.closing);
        closing.chain(self.offer.as_ref().map(|offer| offer.until)).min()
    }

    pub(crate) fn tick(&mut self, now: u64) {
        self.offer = self.offer.take().filter(|offer| offer.until > now);
    }

    /// Everything the workbooks need, for the shell to look for on this machine.
    pub fn needs(&self) -> Vec<Need> {
        self.list.iter().flat_map(Workbook::needs).collect()
    }
}

/// "2 terminals · Chrome, Slack": what some panes hold, for a row.
fn summary(panes: &[RowPane]) -> String {
    let terminals = panes.iter().filter(|pane| pane.kind == "terminal").count();
    let mut apps: Vec<&str> = Vec::new();
    for app in panes.iter().filter_map(|pane| pane.app.as_deref()) {
        if !apps.contains(&app) {
            apps.push(app);
        }
    }
    let terminals = match terminals {
        0 => None,
        1 => Some("1 terminal".to_string()),
        n => Some(format!("{n} terminals")),
    };
    let apps = (!apps.is_empty()).then(|| apps.join(", "));
    let parts: Vec<String> = terminals.into_iter().chain(apps).collect();
    if parts.is_empty() { "empty".into() } else { parts.join(" · ") }
}

fn row_pane(pane: &PaneRecord) -> RowPane {
    // Counted where it is kept, cleaned when it was saved or read: rows are drawn every frame.
    let history = pane.extra.get("history");
    let lines = history.and_then(|history| history.get("lines")).and_then(|lines| lines.as_array()).map_or(0, Vec::len);
    let has_command = history.and_then(|history| history.get("command")).is_some_and(|command| command.is_string());
    match &pane.kind {
        RecordKind::Terminal => RowPane { kind: "terminal", app: None, lines, has_command },
        RecordKind::App { name, .. } => RowPane { kind: "app", app: Some(name.clone()), lines: 0, has_command: false },
        RecordKind::Empty if pane.web().is_some() => RowPane { kind: "web", app: None, lines: 0, has_command: false },
        RecordKind::Empty => RowPane { kind: "empty", app: None, lines: 0, has_command: false },
        RecordKind::File { .. } => RowPane { kind: "file", app: None, lines: 0, has_command: false },
        RecordKind::Explorer { .. } => RowPane { kind: "explorer", app: None, lines: 0, has_command: false },
    }
}

impl Model {
    /// The workbooks as the bar lists them.
    pub fn workbook_rows(&self) -> Vec<WorkbookRow> {
        let open = |tab: Option<u32>| self.tabs.iter().find(|open| Some(open.id) == tab).map(|open| open.id);
        let row = |book: &Workbook| {
            let tab = |(at, record): (usize, &TabRecord)| {
                let panes: Vec<RowPane> = record.held().into_iter().map(row_pane).collect();
                let (summary, tab) = (summary(&panes), open(book.live(at)));
                RowTab { title: book.title(at), panes, summary, open: tab.is_some(), tab }
            };
            let tabs: Vec<RowTab> = book.tabs.iter().enumerate().map(tab).collect();
            let panes: Vec<RowPane> = tabs.iter().flat_map(|tab| tab.panes.clone()).collect();
            let summary = match tabs.len() {
                0 => "no saved tabs".into(),
                1 => summary(&panes),
                n => format!("{n} tabs · {}", summary(&panes)),
            };
            // Saved terminal text is never a surprise: the row says it holds some.
            let held = panes.iter().any(|pane| pane.lines > 0 || pane.has_command);
            let summary = if held { format!("{summary} · history") } else { summary };
            let tab = tabs.iter().find_map(|tab| tab.tab);
            let (id, name, unfolded) = (book.id, book.name.clone(), self.workbooks.unfolded(book.id));
            let of = self.workbooks.space_of(&Owner::Workbook { id });
            let shown = self.spaces.iter().any(|space| space.of == of && !space.hidden);
            let (task, badge) = (book.task, book.task.and_then(|_| self.space_task(&of)));
            let open = tab.is_some() || shown;
            WorkbookRow { id, name, panes, summary, open, tab, tabs, unfolded, task, badge }
        };
        self.workbooks.listed().map(row).collect()
    }

    /// What the last save kept, for the status bar: `Saved "DRI": 2 tabs, 500 lines of history,
    /// 1 command`. Of the tab on show's workbook, else of the one whose name is being typed.
    pub fn workbook_saved_note(&self) -> Option<String> {
        let typing = match &self.mark_input {
            Some(MarkInput::Workbook { workbook, .. }) => Some(*workbook),
            _ => None,
        };
        let book = self.workbooks.get(self.workbook_of_tab().or(typing)?)?;
        let histories: Vec<History> =
            book.tabs.iter().flat_map(|tab| tab.panes.iter()).filter_map(history_of).collect();
        let lines: usize = histories.iter().map(|history| history.lines.len()).sum();
        let commands = histories.iter().filter(|history| history.command.is_some()).count();
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let tabs = count(book.tabs.len(), "tab", "tabs");
        let lines = count(lines, "line of history", "lines of history");
        Some(format!("Saved \"{}\": {tabs}, {lines}, {}", book.name, count(commands, "command", "commands")))
    }

    /// The workbook the tab on show came from, or was saved into.
    pub fn workbook_of_tab(&self) -> Option<WorkbookId> {
        let tab = self.tabs.get(self.active)?.id;
        self.workbooks.entry_of(tab).map(|(id, _)| id)
    }

    /// The workbook of the selected row in list mode, and the place of its tab on a tab's row.
    pub fn selected_workbook(&self) -> Option<(WorkbookId, Option<usize>)> {
        match self.list.and_then(|at| self.list_rows().into_iter().nth(at)) {
            Some(crate::list::ListRow::Workbook(id)) => Some((id, None)),
            Some(crate::list::ListRow::WorkbookTab(id, at)) => Some((id, Some(at))),
            _ => None,
        }
    }

    /// The tab at `index` as a workbook keeps it: splits, directories, apps by bundle id and
    /// name. No window title: it can hold other people's text.
    /// `histories`: what each terminal showed, and ran, as the shell read it.
    fn workbook_record(
        &self,
        index: usize,
        cwds: &[(PaneId, String)],
        histories: &[(PaneId, History)],
    ) -> Result<TabRecord, String> {
        // Decisions ends with its run: none of it is kept.
        if self.tabs.get(index).is_some_and(|tab| tab.space == crate::model::Owner::Decisions) {
            return Err(crate::model::decisions::UNKEPT.into());
        }
        // A workbook's tab opens in that workbook's space: its checkout is the layout file's alone.
        let record = TabRecord { folder: None, ..self.tab_record(index, cwds, histories).ok_or("no tab to save")? };
        if record.panes.iter().all(|pane| pane.kind == RecordKind::Empty) {
            return Err(EMPTY.into());
        }
        match record.unsound() {
            Some(wrong) => Err(format!("this tab cannot be saved: {wrong}")),
            None => Ok(record),
        }
    }

    /// The tab at `index` as a record of no task, whatever is in it: what a workbook and the
    /// layout file keep of a tab. No window title, no keys a waiting pane kept from its file.
    pub(crate) fn tab_record(
        &self,
        index: usize,
        cwds: &[(PaneId, String)],
        histories: &[(PaneId, History)],
    ) -> Option<TabRecord> {
        let tab = self.tabs.get(index)?;
        let (layout, focused) = match index == self.active {
            true => (self.layout.clone(), self.focused),
            false => (tab.layout.clone(), tab.focused),
        };
        let leaves = layout.as_ref().map(Node::leaves).unwrap_or_default();
        // A pane still waiting for its window or directory is saved as what it waits for, not as empty.
        let waiting = |id: PaneId| self.marks.unfilled().iter().find(|empty| empty.pane == id);
        let record = |pane: &crate::model::Pane| match waiting(pane.id) {
            Some(empty) => PaneRecord { id: pane.id, ..empty.record.clone() },
            None => self.record(pane, cwds),
        };
        // Tabs kept behind a pane's shown one too, and the stacks that say so (`pane_tabs`).
        let stacks: Vec<Vec<u32>> = leaves.iter().filter_map(|id| Some(self.stack_shown(*id)?.tabs.clone())).collect();
        let held = self.with_stacked(leaves);
        let mut panes: Vec<PaneRecord> = held.iter().filter_map(|id| self.pane(*id)).map(record).collect();
        // A saved pane is a new record: no keys a waiting one kept from its file (a URL, say). A
        // web page's address alone is kept, checked (`PaneRecord::web`), on disk only.
        for pane in &mut panes {
            let (web, profile) = match self.pane(pane.id).map(|open| &open.kind) {
                Some(crate::model::Kind::Web { url, profile }) => (crate::model::web::web_url(url), profile.clone()),
                _ => (pane.web(), pane.web_profile()),
            };
            pane.extra.clear();
            if let Some(url) = web.filter(|_| pane.kind == RecordKind::Empty) {
                pane.extra.insert("web".into(), serde_json::json!(url));
                if let Some(profile) = profile {
                    pane.extra.insert("web_profile".into(), serde_json::json!(profile));
                }
            }
            if let RecordKind::App { title, extra, .. } = &mut pane.kind {
                title.clear();
                extra.clear();
                // A slot's own: what it selects (its title pattern is the user's, cut down by them).
                extra.extend(self.slot_record(pane.id).map(|slot| ("slot".to_string(), slot)));
            }
            let history =
                histories.iter().find(|(id, _)| *id == pane.id).map(|(_, history)| history.kept(MAX_HISTORY_LINES));
            if let Some(history) = history.filter(|_| pane.kind == RecordKind::Terminal) {
                pane.extra.insert("history".into(), serde_json::json!(history));
            }
        }
        let title = marks::kept_title(&tab.title, 256);
        let folder = tab.folder.clone();
        Some(TabRecord { title, task: None, focused, layout, panes, folder, stacks, extra: Extra::new() })
    }

    /// Why the tab on show cannot be saved, for the shell to say.
    pub fn workbook_save_refusal(&self) -> Option<String> {
        let record = match self.workbook_record(self.active, &[], &[]) {
            Ok(record) => record,
            Err(why) => return Some(why),
        };
        let tab = self.tabs.get(self.active)?;
        match self.workbook_to_save(tab) {
            Some((id, at)) => self.workbook_with(id, at, record).err(),
            None => {
                let mut book = Workbook::new(String::new(), tab.title.clone(), vec![record]);
                fit(&mut book);
                sized(&book).err()
            }
        }
    }

    /// Why the tab on show cannot be added to workbook `id`, for the shell to say.
    pub fn workbook_add_refusal(&self, id: WorkbookId) -> Option<String> {
        let tab = self.tabs.get(self.active).map(|tab| tab.id)?;
        let at = self.workbooks.get(id)?.place_of(tab);
        match self.workbook_record(self.active, &[], &[]) {
            Ok(record) => self.workbook_with(id, at, record).err(),
            Err(why) => Some(why),
        }
    }

    /// Why the selected space's tabs cannot be saved as a workbook, for the shell to say.
    pub fn workbook_save_all_refusal(&self) -> Option<String> {
        self.workbook_all_records((&[], &[])).err()
    }

    /// Each tab of the selected space as a workbook keeps it, in order, but those with nothing in
    /// them. Refused whole rather than saved in part: more than `MAX_TABS`, or one that cannot be kept.
    fn workbook_all_records(&self, read: Read) -> Result<Vec<(u32, TabRecord)>, String> {
        let mut tabs = Vec::new();
        for at in self.space_tabs(self.space()) {
            match self.workbook_record(at, read.0, read.1) {
                Ok(record) => tabs.push((self.tabs[at].id, record)),
                Err(why) if why == EMPTY => {}
                Err(why) => return Err(format!("{}: {why}", self.tabs[at].title)),
            }
        }
        match tabs.len() {
            0 => Err("no tab of this space has anything to save".into()),
            n if n > MAX_TABS => Err(format!("{n} tabs in this space; a workspace keeps {MAX_TABS} at most")),
            _ => {
                let mut book =
                    Workbook::new(String::new(), String::new(), tabs.iter().map(|(_, r)| r.clone()).collect());
                fit(&mut book);
                sized(&book).map(|_| tabs)
            }
        }
    }

    /// Workbook `id` with its tab at `at` (`None`: a new one at the end) replaced by `record`,
    /// or why it cannot be.
    fn workbook_with(&self, id: WorkbookId, at: Option<usize>, record: TabRecord) -> Result<Workbook, String> {
        let mut book = self.workbooks.get(id).cloned().ok_or("no such workspace")?;
        match at.filter(|at| *at < book.tabs.len()) {
            Some(at) => {
                // The tab's keys this build does not know stay.
                let kept = &mut book.tabs[at];
                *kept = TabRecord { extra: std::mem::take(&mut kept.extra), ..record };
            }
            None if book.tabs.len() < MAX_TABS => {
                // Its first tab opened under the workbook's name, and goes on doing so.
                if let [only] = book.tabs.as_mut_slice() {
                    only.title = book.name.clone();
                }
                book.tabs.push(record);
            }
            None => return Err(format!("a workspace keeps {MAX_TABS} tabs at most")),
        }
        fit(&mut book);
        sized(&book).map(|_| book)
    }

    /// The section shows workbook `id`, its row selected in list mode.
    fn show_workbook(&mut self, id: WorkbookId) {
        self.sidebar = Some(Section::Workbook);
        let row = self.list_rows().iter().position(|row| *row == crate::list::ListRow::Workbook(id));
        self.list = self.list.map(|_| row.unwrap_or(0));
    }

    /// Replaces the record of workbook `id`'s tab at `at` (`None`: adds one) with `record`, open
    /// as tab `tab`, and offers the old workbook back.
    fn workbook_put(&mut self, id: WorkbookId, at: Option<usize>, record: TabRecord, tab: u32) {
        let until = self.now.saturating_add(NOTICE_MS);
        let (Some(before), Ok(mut after)) = (self.workbooks.get(id).cloned(), self.workbook_with(id, at, record))
        else {
            return;
        };
        // A tab stands for one workbook's tab at most.
        self.workbooks.forget_tab(tab);
        after.live = self.workbooks.get(id).map(|book| book.live.clone()).unwrap_or_default();
        after.set_live(at.filter(|at| *at < before.tabs.len()).unwrap_or(after.tabs.len() - 1), Some(tab));
        if let Some(book) = self.workbooks.get_mut(id) {
            // Saved into by the user: kept.
            *book = Workbook { kept: true, ..after };
        }
        let note = self.workbook_saved_note();
        self.workbooks.offer =
            Some(Offer { change: Change::Updated, before, until, tabs: Vec::new(), made: None, note });
    }

    /// Where a save of `tab` goes: its tab of the workbook it stands for, else a new tab (`None`)
    /// of the workbook whose space it is in. Neither: a new workbook.
    fn workbook_to_save(&self, tab: &Tab) -> Option<(WorkbookId, Option<usize>)> {
        // A workspace bound to a task: the task's space is its.
        let space = match &tab.space {
            Owner::Workbook { id } => Some((*id, None)),
            Owner::Task { id } => self.workbooks.bound_to(*id).map(|book| (book, None)),
            _ => None,
        };
        self.workbooks.entry_of(tab.id).map(|(id, at)| (id, Some(at))).or(space)
    }

    /// The lowest "Workspace n" from 2 that no workbook has: "Workspace" is the one an older
    /// layout's first space became.
    fn free_name(&self) -> String {
        // Nor the name of one whose delete may still be taken back: it comes back under it.
        let books = self.workbooks.list.iter().chain(self.workbooks.deleted());
        let names: Vec<&str> = books.map(|book| book.name.as_str()).collect();
        let taken = |n: &u32| names.contains(&format!("Workspace {n}").as_str());
        format!("Workspace {}", (2..).find(|n| !taken(n)).unwrap_or(2))
    }

    /// A workspace for tabs that may not be Home's, kept like any other: named `name` (a
    /// folder's, "Workspace" for an older layout's first space), numbered if another has it,
    /// else as + names one. Its file's name is made from the clock and a count: no other
    /// workbook's.
    pub(crate) fn stray_workspace(&mut self, name: Option<String>) -> Owner {
        let name = name.map(|name| marks::clean(&name)).filter(|name| !name.is_empty());
        let name = name.map_or_else(|| self.free_name(), |name| self.workbooks.unique_name(&name, None));
        let uid = (0u64..).map(|n| format!("{:012x}{:04x}", self.now & 0xffff_ffff_ffff, n & 0xffff));
        let uid = uid.take(0x1_0000).find(|uid| !self.workbooks.holds(uid)).unwrap_or_default();
        let id = self.workbooks.add(Workbook::new(uid, name, Vec::new()));
        Owner::Workbook { id }
    }

    /// +: a new workbook of no tab, its space after the selected one with one empty tab,
    /// selected. Nothing of the tab on show is taken or recorded.
    pub(crate) fn workbook_make(&mut self, uid: String, effects: &mut Vec<Effect>) {
        if !valid_uid(&uid) || self.workbooks.holds(&uid) {
            return;
        }
        let id = self.workbooks.add(Workbook::new(uid, self.free_name(), Vec::new()));
        let after = self.spaces.iter().position(|space| space.of == *self.space());
        let space = Space::new(Owner::Workbook { id });
        self.spaces.insert(after.map_or(self.spaces.len(), |at| at + 1), space);
        self.list = None;
        self.open_space(Owner::Workbook { id }, effects);
    }

    /// Saves the tab on show: updates its tab of the workbook it came from (the old one is
    /// offered back), or adds it to the workbook whose space it is in, else adds a workbook of
    /// that tab, named for it, and starts typing its name. `uid`: a new one's file name.
    pub(crate) fn workbook_save(&mut self, uid: String, read: Read, effects: &mut Vec<Effect>) {
        let Ok(record) = self.workbook_record(self.active, read.0, read.1) else { return };
        let Some((tab, title)) = self.tabs.get(self.active).map(|tab| (tab.id, tab.title.clone())) else { return };
        let saved = match self.tabs.get(self.active).and_then(|tab| self.workbook_to_save(tab)) {
            Some((id, at)) => {
                self.workbook_put(id, at, record, tab);
                id
            }
            None => match self.workbook_new(uid, title, vec![(tab, record)], effects) {
                Some(id) => id,
                None => return,
            },
        };
        self.show_workbook(saved);
    }

    /// Adds the tab on show to workbook `id`, or updates it there if it is one of its tabs.
    /// A tab of another workbook is that one's no longer: it stands for its tab here.
    pub(crate) fn workbook_add_tab(&mut self, id: WorkbookId, read: Read) {
        if self.workbooks.closing(id) {
            return;
        }
        let Ok(record) = self.workbook_record(self.active, read.0, read.1) else { return };
        let Some(tab) = self.tabs.get(self.active).map(|tab| tab.id) else { return };
        let Some(at) = self.workbooks.get(id).map(|book| book.place_of(tab)) else { return };
        self.workbook_put(id, at, record, tab);
        self.show_workbook(id);
    }

    /// Saves every tab on the bar that has something in it as one new workbook, in bar order.
    pub(crate) fn workbook_save_all(&mut self, uid: String, read: Read, effects: &mut Vec<Effect>) {
        let Ok(tabs) = self.workbook_all_records(read) else { return };
        if let Some(id) = self.workbook_new(uid, self.free_name(), tabs, effects) {
            self.show_workbook(id);
        }
    }

    /// A new workbook of `tabs` (each with the open tab it stands for), and the typing of its name.
    fn workbook_new(
        &mut self,
        uid: String,
        name: String,
        tabs: Vec<(u32, TabRecord)>,
        effects: &mut Vec<Effect>,
    ) -> Option<WorkbookId> {
        if !valid_uid(&uid) || self.workbooks.holds(&uid) {
            return None;
        }
        let live = tabs.iter().map(|(tab, _)| Some(*tab)).collect();
        let records = tabs.iter().map(|(_, record)| record.clone()).collect();
        let mut book = Workbook { live, kept: true, ..Workbook::new(uid, name, records) };
        fit(&mut book);
        sized(&book).ok()?;
        for (tab, _) in &tabs {
            self.workbooks.forget_tab(*tab);
        }
        let id = self.workbooks.add(book);
        self.workbooks.offer = None;
        self.leave(effects);
        self.workbook_edit(id, None);
        Some(id)
    }

    /// The directories of a workbook's closed tabs' terminals that are gone, for the shell to
    /// say. `tab`: of that tab alone.
    pub fn workbook_gone(&self, id: WorkbookId, tab: Option<usize>) -> Vec<String> {
        let Some(book) = self.workbooks.get(id) else { return Vec::new() };
        let closed = |at: &usize| self.open_tab(book.live(*at)).is_none() && tab.is_none_or(|tab| tab == *at);
        let records = (0..book.tabs.len()).filter(closed).flat_map(|at| book.tabs[at].held());
        let dirs = records.filter(|pane| pane.kind == RecordKind::Terminal).filter_map(|pane| pane.cwd.clone());
        let mut gone: Vec<String> = Vec::new();
        for dir in dirs.filter(|dir| self.marks.missing().contains(&Need::Dir(dir.clone()))) {
            if !gone.contains(&dir) {
                gone.push(dir);
            }
        }
        gone
    }

    /// The index of the open tab `tab`.
    fn open_tab(&self, tab: Option<u32>) -> Option<usize> {
        self.tabs.iter().position(|open| Some(open.id) == tab)
    }

    /// Opens a workbook as a space: its tabs (`tab`: that one alone) in order, each built as a
    /// tab's mark is (`rebuild_tab`), and selects the first. One that is open is kept where it
    /// is, not built again. `home`: where a terminal starts whose directory is gone.
    pub(crate) fn workbook_open(
        &mut self,
        id: WorkbookId,
        tab: Option<usize>,
        home: Option<String>,
        effects: &mut Vec<Effect>,
    ) {
        let Some(book) = self.workbooks.get(id).filter(|book| book.closing.is_none()).cloned() else { return };
        // Bound to a task: its space is that task's, and its tabs open there. That space gone
        // (its last tab closed, no layout restored): unbound, it opens as its own.
        let of = self.workbooks.space_of(&Owner::Workbook { id });
        let of = if self.spaces.iter().any(|space| space.of == of) {
            of
        } else {
            self.workbooks.bind(id, None);
            Owner::Workbook { id }
        };
        // Tabs in panes: its saved tabs fold into one space, so one of them opens all; else a later
        // one's click finds the space open and builds nothing (saved with the flag off).
        let tab = tab.filter(|_| !self.features.on(crate::features::Feature::PaneTabs));
        let places: Vec<usize> = match tab {
            Some(at) if at < book.tabs.len() => vec![at],
            Some(_) => return,
            None => (0..book.tabs.len()).collect(),
        };
        // No tab saved in it: its space as it is, else with one empty tab.
        let Some(&first) = places.first() else {
            self.list = None;
            return self.open_space(of, effects);
        };
        // Tabs in panes: its space open is all of it (a place folded there is open), so none is built.
        if self.features.on(crate::features::Feature::PaneTabs) && !self.space_tabs(&of).is_empty() {
            self.list = None;
            return self.open_space(of, effects);
        }
        let was_open = self.open_tab(book.live(first)).is_some();
        let missing = self.marks.missing().to_vec();
        let closed: Vec<usize> = places.into_iter().filter(|at| self.open_tab(book.live(*at)).is_none()).collect();
        for at in closed {
            let mut record = TabRecord { title: book.title(at), task: None, ..book.tabs[at].clone() };
            for pane in record.panes.iter_mut().filter(|pane| pane.kind == RecordKind::Terminal) {
                if pane.cwd.as_ref().is_some_and(|dir| missing.contains(&Need::Dir(dir.clone()))) {
                    pane.cwd = home.clone();
                }
            }
            // Each tab asks for its windows as it is built; the shell parks those of tabs not on show.
            let base = self.next_id;
            let tab = self.rebuild_tab(&record, of.clone(), effects);
            // Each terminal that started shows its history, in panes numbered from `base` in reading order.
            for (pane, kept) in (base + 1..).zip(record.held()) {
                let started = self.pane(pane).is_some_and(|open| open.kind == Kind::Terminal);
                if let Some(history) = history_of(kept).filter(|_| started) {
                    effects.push(Effect::History { pane, history });
                }
            }
            if let Some(book) = self.workbooks.get_mut(id) {
                book.set_live(at, Some(tab));
            }
        }
        self.list = None;
        // A tab of its that is open in another space stays that space's.
        let first = self.workbooks.get(id).and_then(|book| self.open_tab(book.live(first)));
        if let Some(index) = first {
            self.select_tab(index, effects);
        }
        // Its first tab was open: its empty panes are tried again, as a tab's mark does.
        if was_open {
            self.retry_unfilled(effects);
        }
    }

    /// Starts typing a workbook's name in its row (`tab`: the title of that tab), all selected.
    pub(crate) fn workbook_edit(&mut self, id: WorkbookId, tab: Option<usize>) {
        let may = |book: &&Workbook| book.closing.is_none() && self.mark_input_may_start();
        let Some(book) = self.workbooks.get(id).filter(may) else { return };
        let name = match tab {
            None => book.name.clone(),
            Some(at) if at < book.tabs.len() && book.tabs.len() > 1 => book.tabs[at].title.clone(),
            Some(_) => return,
        };
        let mut text = Field::new(&name, MAX_NAME);
        text.apply(Edit::SelectAll);
        self.mark_input = Some(MarkInput::Workbook { workbook: id, tab, text, top: false });
    }

    /// Keeps a typed name, unless it is empty once cleaned. Its open tab takes the name too: a
    /// tab's title, or a workbook's name when it has one tab.
    pub(crate) fn workbook_rename(&mut self, id: WorkbookId, tab: Option<usize>, name: &str) {
        let name = marks::clean(name);
        if name.is_empty() {
            return;
        }
        let name = match tab {
            None => self.workbooks.unique_name(&name, Some(id)),
            Some(_) => name,
        };
        let Some(book) = self.workbooks.get_mut(id) else { return };
        // The empty tab a new one opened with has its name as its title: it takes the new name.
        let was = Some(book.name.clone()).filter(|_| book.tabs.is_empty());
        let of = Owner::Workbook { id };
        let named = |open: &&mut Tab| open.space == of && Some(open.auto_title()) == was.as_deref();
        let named = self.tabs.iter_mut().find(named).map(|open| open.id);
        let live = match tab {
            // One tab opens under the workbook's name: it keeps that title once a second is added.
            None if book.tabs.len() == 1 => {
                book.tabs[0].title = name.clone();
                book.live(0)
            }
            None => named,
            Some(at) => match book.tabs.get_mut(at) {
                Some(record) => {
                    record.title = name.clone();
                    book.live(at)
                }
                None => return,
            },
        };
        // Named by the user: kept.
        book.kept = true;
        if tab.is_none() {
            book.name = name.clone();
            self.workbooks.sort();
        }
        // A tab's own title the user typed names its open tab as Rename Tab does.
        if let Some(open) = self.tabs.iter_mut().find(|open| Some(open.id) == live) {
            if tab.is_some() { open.rename(&name) } else { open.set_auto(name) }
        }
    }

    /// Deletes a workbook (`tab`: that tab of it; its last tab, the workbook), and offers for a
    /// few seconds to put it back. Its open tabs stay.
    pub(crate) fn workbook_remove(&mut self, id: WorkbookId, tab: Option<usize>) {
        let Some(at) = self.workbooks.list.iter().position(|book| book.id == id && book.closing.is_none()) else {
            return;
        };
        let until = self.now.saturating_add(NOTICE_MS);
        let book = &mut self.workbooks.list[at];
        match tab {
            Some(place) if place >= book.tabs.len() => return,
            Some(place) if book.tabs.len() > 1 => {
                let before = book.clone();
                book.tabs.remove(place);
                if place < book.live.len() {
                    book.live.remove(place);
                }
                self.workbooks.offer =
                    Some(Offer { change: Change::Updated, before, until, tabs: Vec::new(), made: None, note: None });
            }
            _ => {
                let before = self.workbooks.list.remove(at);
                let of = Owner::Workbook { id };
                let tabs = self.space_tabs(&of).into_iter().map(|at| self.tabs[at].id).collect();
                self.workbooks.offer =
                    Some(Offer { change: Change::Deleted, before, until, tabs, made: None, note: None });
            }
        }
        // The name being typed is of a workbook or a tab that is gone, or has moved.
        if matches!(&self.mark_input, Some(MarkInput::Workbook { workbook, .. }) if *workbook == id) {
            self.mark_input = None;
        }
    }

    /// Lists a workbook's tabs under it, or stops.
    pub(crate) fn workbook_fold(&mut self, id: WorkbookId) {
        let known = self.workbooks.get(id).is_some();
        let unfolded = &mut self.workbooks.unfolded;
        match unfolded.iter().position(|book| *book == id) {
            Some(at) => drop(unfolded.remove(at)),
            None if known => unfolded.push(id),
            None => {}
        }
    }

    /// Takes the last delete or update back. A name given since stays. A tab it stood for that
    /// is closed, or stands for another workbook's tab now, is not its tab again.
    pub(crate) fn workbook_undo(&mut self, effects: &mut Vec<Effect>) {
        let Some(Offer { change, mut before, tabs, made, .. }) = self.workbooks.offer.take() else { return };
        // A temporary workspace closed: back on the row, selected, as it was.
        if change == Change::Closed {
            return self.workbook_reopen(before.id, effects);
        }
        let id = before.id;
        let claimed = |tab: u32| self.workbooks.list.iter().any(|book| book.id != id && book.place_of(tab).is_some());
        let keep = |tab: &u32| self.tabs.iter().any(|open| open.id == *tab) && !claimed(*tab);
        let live: Vec<Option<u32>> = before.live.iter().map(|live| live.filter(keep)).collect();
        before.live = live;
        match change {
            Change::Deleted => {
                self.workbooks.add(before);
                // Its tabs come back into its space; the workspace made for them goes, if they
                // were all it held.
                for tab in self.tabs.iter_mut().filter(|tab| tabs.contains(&tab.id)) {
                    tab.space = Owner::Workbook { id };
                }
                let held = |of: &Owner| self.tabs.iter().any(|tab| tab.space == *of);
                let made = made.filter(|made| !held(&Owner::Workbook { id: *made }));
                if let Some(at) = made.and_then(|made| self.workbooks.list.iter().position(|book| book.id == made)) {
                    if self.workbooks.list[at].tabs.is_empty() {
                        self.workbooks.list.remove(at);
                    }
                }
                // One workspace a task: one bound to it since keeps it.
                let task = self.workbooks.get(id).and_then(|book| book.task);
                if task.is_some_and(|task| self.workbooks.list.iter().any(|b| b.id != id && b.task == Some(task))) {
                    self.workbooks.bind(id, None);
                }
            }
            Change::Updated => {
                if let Some(book) = self.workbooks.get_mut(id) {
                    (book.tabs, book.live) = (before.tabs, before.live);
                }
            }
            Change::Closed => {}
        }
        if let Some(MarkInput::Workbook { workbook, tab: Some(_), .. }) = &self.mark_input
            && *workbook == id
        {
            self.mark_input = None;
        }
    }

    /// A closing temporary workspace back on the row, selected, as it was; the bar's offer of it goes.
    pub(crate) fn workbook_reopen(&mut self, id: WorkbookId, effects: &mut Vec<Effect>) {
        let Some(book) = self.workbooks.get_mut(id).filter(|book| book.closing.is_some()) else { return };
        book.closing = None;
        if self.workbooks.offer.as_ref().is_some_and(|o| o.change == Change::Closed && o.before.id == id) {
            self.workbooks.offer = None;
        }
        self.open_space(Owner::Workbook { id }, effects);
    }

    /// The user's Keep: a temporary workspace is kept from now on, its file written.
    pub(crate) fn workbook_keep(&mut self, id: WorkbookId) {
        if let Some(book) = self.workbooks.get_mut(id).filter(|book| book.closing.is_none()) {
            book.kept = true;
        }
    }

    /// The user closed temporary workspace `id`: off the list, its space hidden, its tabs kept
    /// until the Undo offered for a few seconds runs out (`settle_closing`).
    fn workbook_close(&mut self, id: WorkbookId) {
        let until = self.now.saturating_add(NOTICE_MS);
        let Some(book) = self.workbooks.get_mut(id).filter(|book| !book.kept && book.closing.is_none()) else {
            return;
        };
        book.closing = Some(until);
        let before = book.clone();
        self.workbooks.offer =
            Some(Offer { change: Change::Closed, before, until, tabs: Vec::new(), made: None, note: None });
        if matches!(&self.mark_input, Some(MarkInput::Workbook { workbook, .. }) if *workbook == id) {
            self.mark_input = None;
        }
        self.workbooks.unfolded.retain(|book| *book != id);
    }

    /// Whether `action` would bring a closing workspace back or change what it keeps for its Undo:
    /// a tab of it selected or closed; a pane of it focused, entered, closed or moved,
    /// or one moved into it; a mark in it gone to. Refused from a client (`CLOSING`); any other
    /// step not the user's that puts it on the row is undone (`keep_closing`).
    pub(crate) fn touches_closing(&self, action: &Action) -> bool {
        let closing_space = |of: &Owner| matches!(of, Owner::Workbook { id } if self.workbooks.closing(*id));
        let closing =
            |index: Option<usize>| index.and_then(|at| self.tabs.get(at)).is_some_and(|t| closing_space(&t.space));
        let of_pane = |pane: PaneId| self.tab_of(pane).and_then(|tab| self.tabs.iter().position(|t| t.id == tab));
        match action {
            Action::SelectTab { index } => closing(Some(*index)),
            Action::CloseTab { index } => closing(Some(index.unwrap_or(self.active))),
            Action::Focus { pane } | Action::Enter { pane } => closing(of_pane(*pane)),
            Action::Close { pane } => closing(pane.or(self.focused).and_then(of_pane)),
            Action::MovePane { pane, tab } => closing(Some(*tab)) || closing(pane.or(self.focused).and_then(of_pane)),
            Action::DropPane { source, target, .. } => closing(of_pane(*source)) || closing(of_pane(*target)),
            Action::MarkGo { mark, .. } => {
                let Some(mark) = self.marks.find(mark).and_then(|id| self.marks.get(id)) else { return false };
                closing(self.mark_pane(mark).and_then(of_pane).or_else(|| self.mark_tab(mark)))
            }
            _ => false,
        }
    }

    /// Whether `action` from `origin` would open or put a pane in a closing workspace, or show
    /// another file in one: split from, fill or drop on a pane of it, or move one to its tab
    /// (`Open`, `OpenFile`, `OpenDiff`, ⌃G's editor, `DropPane`, `MovePane`; a client's `Fill`: the shell's
    /// gives a waiting pane its window). Nor drop or move one of its panes out: a drop swaps.
    /// Refused (`CLOSING_OPENS`): `keep_closing` puts its tab away again, not a new pane.
    pub(crate) fn opens_in_closing(&self, action: &Action, origin: Origin) -> bool {
        let pane = match action {
            Action::Open { beside, .. } | Action::OpenFile { beside, .. } | Action::OpenDiff { beside, .. } => {
                beside.or(self.focused)
            }
            Action::ViewerEdit { pane } => pane.or(self.focused),
            Action::DropPane { source, target, .. } => return self.in_closing(*source) || self.in_closing(*target),
            Action::Fill { pane, .. } if origin == Origin::Socket => Some(*pane),
            Action::MovePane { pane, tab } => {
                let space = self.tabs.get(*tab).map(|tab| &tab.space);
                let out = pane.or(self.focused).is_some_and(|pane| self.in_closing(pane));
                return out
                    || space.is_some_and(|of| matches!(of, Owner::Workbook { id } if self.workbooks.closing(*id)));
            }
            _ => None,
        };
        pane.is_some_and(|pane| self.in_closing(pane))
    }

    /// Whether pane `pane` is in a tab of a closing workspace.
    pub(crate) fn in_closing(&self, pane: PaneId) -> bool {
        let tab = self.tab_of(pane).and_then(|tab| self.tabs.iter().find(|t| t.id == tab));
        tab.is_some_and(|t| matches!(t.space, Owner::Workbook { id } if self.workbooks.closing(id)))
    }

    /// Whether workbook `id`'s space is on the row with a tab, or its tab is on show.
    fn on_row(&self, id: WorkbookId) -> bool {
        let of = Owner::Workbook { id };
        let shown = self.spaces.iter().any(|space| space.of == of && !space.hidden);
        (shown && self.tabs.iter().any(|tab| tab.space == of)) || *self.space() == of
    }

    /// Whether the user's step taking workspace `id` off the row would close it: temporary, on the row.
    pub(crate) fn closable(&self, id: WorkbookId) -> bool {
        self.workbooks.get(id).is_some_and(|book| !book.kept && book.closing.is_none()) && self.on_row(id)
    }

    /// A temporary workspace read back from `layout.json`, which alone keeps it: named `name`,
    /// its file name `uid`. None if `uid` is no file name or is taken.
    pub(crate) fn temporary_workspace(&mut self, uid: &str, name: &str) {
        let name = marks::clean(name);
        if valid_uid(uid) && !self.workbooks.holds(uid) && !name.is_empty() {
            self.workbooks.add(Workbook::new(uid.into(), name, Vec::new()));
        }
    }

    /// The temporary workspaces on the row before a step: the user's step that takes one off
    /// (×, its last tab closed or moved away) closes it.
    pub(crate) fn temporary_shown(&self) -> Vec<WorkbookId> {
        let temporary = self.workbooks.listed().filter(|book| !book.kept);
        temporary.map(|book| book.id).filter(|id| self.on_row(*id)).collect()
    }

    /// After every step: a temporary workspace of `before` the user's step took off the row
    /// closes. One closing that is on the row again (a tab of it selected) is back; one whose
    /// time is up at a `tick` goes, and its tabs close: only time passing ends one.
    pub(crate) fn settle_closing(
        &mut self,
        user: bool,
        tick: bool,
        (before, on_show): (&[WorkbookId], Option<u32>),
        effects: &mut Vec<Effect>,
    ) {
        for id in before.iter().copied().filter(|_| user) {
            if !self.workbooks.is_kept(id) && !self.on_row(id) {
                self.workbook_close(id);
            }
        }
        let closing: Vec<(WorkbookId, u64)> =
            self.workbooks.list.iter().filter_map(|book| Some((book.id, book.closing?))).collect();
        for (id, until) in closing {
            // Only the user's step brings one back: a client's or the system's (a pane moved
            // into it, a tab cycled to) leaves it closing, off the row, the tab before on show.
            if self.on_row(id) && !user {
                self.keep_closing(id, on_show, effects);
            }
            if self.on_row(id) {
                if let Some(book) = self.workbooks.get_mut(id) {
                    book.closing = None;
                }
                if self.workbooks.offer.as_ref().is_some_and(|o| o.change == Change::Closed && o.before.id == id) {
                    self.workbooks.offer = None;
                }
                continue;
            }
            if !tick || until > self.now {
                continue;
            }
            let of = Owner::Workbook { id };
            // Never on show (it would be back on the row): what the user is in stays as it is.
            while let Some(at) = (0..self.tabs.len()).find(|at| self.tabs[*at].space == of && *at != self.active) {
                self.close_background_tab(at, effects);
            }
            self.workbooks.list.retain(|book| book.id != id);
        }
    }

    /// Closing workspace `id` off the row again: its space hidden and, on show, the tab that was
    /// (`on_show`), else the one beside it.
    fn keep_closing(&mut self, id: WorkbookId, on_show: Option<u32>, effects: &mut Vec<Effect>) {
        let of = Owner::Workbook { id };
        if *self.space() == of {
            let before = self.tabs.iter().position(|tab| Some(tab.id) == on_show && tab.space != of);
            // Else Home's own tab, always there and on the row.
            let other = || self.tabs.iter().position(|tab| tab.id == crate::model::spaces::HOME_TAB);
            if let Some(at) = before.or_else(|| self.space_after(&of)).or_else(other) {
                self.select_tab(at, effects);
            }
        }
        if let Some(space) = self.spaces.iter_mut().find(|space| space.of == of) {
            space.hidden = true;
        }
    }

    /// Replaces the workbooks with those kept on disk. One that was here (by `uid`) keeps its
    /// id and open tabs; an unsound one, or a second of one `uid`, is left out.
    pub(crate) fn restore_workbooks(&mut self, books: Vec<Workbook>) {
        let before = std::mem::take(&mut self.workbooks.list);
        self.workbooks.offer = None;
        // Those with a place first: one with none (an older build's) is placed after them all.
        let mut books = books;
        books.sort_by_key(|book| book.order.is_none());
        for mut book in books {
            let known = self.workbooks.list.iter().any(|other| other.uid == book.uid);
            // A closing one stays as it is: only the user's Undo brings it back.
            let closing = before.iter().any(|old| old.uid == book.uid && old.closing.is_some());
            if !valid_uid(&book.uid) || known || closing || book.version != VERSION || book.unsound().is_some() {
                continue;
            }
            let was = before.iter().find(|old| old.uid == book.uid);
            let open = |tab: &u32| self.tabs.iter().any(|open| open.id == *tab);
            let mut live: Vec<Option<u32>> = was.map(|old| old.live.clone()).unwrap_or_default();
            live.truncate(book.tabs.len());
            (book.id, book.live) = (was.map_or(0, |old| old.id), live.into_iter().map(|l| l.filter(open)).collect());
            // One workspace a task: the first read keeps it.
            book.task = book.task.filter(|task| self.workbooks.bound_to(*task).is_none());
            self.workbooks.add(book);
        }
        // A temporary one has no file: it stays, unless a file of its name came.
        for book in before.into_iter().filter(|book| !book.kept) {
            if !self.workbooks.holds(&book.uid) {
                self.workbooks.add(book);
            }
        }
        let list = &self.workbooks.list;
        self.workbooks.unfolded.retain(|id| list.iter().any(|book| book.id == *id));
        if let Some(MarkInput::Workbook { workbook, tab, .. }) = &self.mark_input {
            let book = self.workbooks.get(*workbook);
            if book.is_none_or(|book| tab.is_some_and(|at| at >= book.tabs.len() || book.tabs.len() < 2)) {
                self.mark_input = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis::{Down, Right};
    use crate::model::{Action, Kind, Mode, Origin, Running};

    const UID: &str = "9f3a61c2d4e5b708";
    const UID_2: &str = "1b7c0e9a55d2f346";
    /// The file of the first workspace made for a pane put on Home, at time 0 (`stray_workspace`).
    const MADE: &str = "0000000000000000";

    fn slack(window: u32) -> Kind {
        Kind::App {
            window,
            title: "alice: the secret plan".into(),
            bundle: Some("com.slack".into()),
            name: "Slack".into(),
        }
    }

    fn save(m: &mut Model, uid: &str, cwds: &[(PaneId, &str)]) -> Vec<Effect> {
        let cwds = cwds.iter().map(|(pane, dir)| (*pane, dir.to_string())).collect();
        m.update(Action::WorkbookSave { uid: uid.into(), cwds, histories: Vec::new() })
    }

    /// A terminal beside Slack over an empty pane, in the workspace made for it from Home
    /// ("Workspace 2", file `MADE`), saved into it; its name is being typed.
    fn saved() -> Model {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::Open { kind: slack(7), axis: Right, beside: None });
        m.update(Action::Split { axis: Down, kind: Kind::Empty });
        m.update(Action::Resize { dir: crate::Dir::Up });
        save(&mut m, UID, &[(1, "/code/app")]);
        m.update(Action::WorkbookEdit { workbook: 1, tab: None });
        m
    }

    fn names(m: &Model) -> Vec<&str> {
        m.workbooks.listed().map(|book| book.name.as_str()).collect()
    }

    #[test]
    fn saving_a_tab_records_its_splits_directories_and_apps_and_no_title() {
        let m = saved();
        let book = &m.workbooks.list[0];
        assert_eq!((book.name.as_str(), book.uid.as_str(), &book.live), ("Workspace 2", MADE, &vec![Some(1)]));
        let tab = &book.tabs[0];
        assert_eq!((tab.layout.as_ref(), tab.task), (m.layout.as_ref(), None));
        let app = RecordKind::App {
            bundle: Some("com.slack".into()),
            name: "Slack".into(),
            title: "".into(),
            extra: Extra::new(),
        };
        let kinds: Vec<(&RecordKind, Option<&str>)> = tab.panes.iter().map(|p| (&p.kind, p.cwd.as_deref())).collect();
        assert_eq!(kinds, [(&RecordKind::Terminal, Some("/code/app")), (&app, None), (&RecordKind::Empty, None)]);
        // The file holds no window title, and reads back as it was written.
        let text = write(book);
        assert!(!text.contains("secret") && !text.contains("title\": \"alice"), "{text}");
        assert_eq!(
            parse(&text, MADE).map(|read| Workbook { id: book.id, live: book.live.clone(), ..read }).as_ref(),
            Ok(book)
        );
        // The section opens on it, and its name is typed there, all selected.
        assert_eq!((m.sidebar, m.mode()), (Some(Section::Workbook), Mode::Mark));
        let field = m.field().map(|(of, field)| (of, field.text(), field.selected()));
        assert_eq!(field, Some(("workbook", "Workspace 2", "Workspace 2")));
        let row = &m.workbook_rows()[0];
        assert_eq!((row.summary.as_str(), row.open, row.tab), ("1 terminal · Slack", true, Some(1)));
    }

    #[test]
    fn a_tab_split_too_deep_to_read_back_is_not_saved() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        for _ in 0..63 {
            m.update(Action::Split { axis: Down, kind: Kind::Terminal });
        }
        save(&mut m, UID, &[]);
        let refused = Some("this tab cannot be saved: its splits are nested too deep");
        assert_eq!((m.workbook_save_refusal().as_deref(), m.workbooks.list[0].tabs.len()), (refused, 0));
        // As deep as is kept, it reads back.
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        for _ in 0..48 {
            m.update(Action::Split { axis: Down, kind: Kind::Terminal });
        }
        save(&mut m, UID, &[]);
        assert_eq!(parse(&write(&m.workbooks.list[0]), MADE).map(|book| book.tabs.len()), Ok(1));
    }

    #[test]
    fn a_tab_with_nothing_in_it_is_not_saved_nor_one_with_an_id_that_is_no_file_name() {
        let mut m = Model::default();
        save(&mut m, UID, &[]);
        assert_eq!(m.workbook_save_refusal().as_deref(), Some("a tab with nothing in it has nothing to save"));
        // A tab of a task's own space is saved as a new workspace: under a file's name only.
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeEnter);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        assert_eq!(m.space(), &Owner::Task { id: 1 });
        for uid in ["", "../../etc/passwd", "9F3A61C2D4E5B708", "9f3a61c2d4e5b70", "9f3a61c2d4e5b708/"] {
            save(&mut m, uid, &[]);
        }
        assert_eq!((names(&m), m.sidebar), (vec![], None));
        save(&mut m, UID, &[]);
        assert_eq!((names(&m), m.sidebar, m.mode()), (vec!["fix zoom"], Some(Section::Workbook), Mode::Mark));
    }

    #[test]
    fn typing_a_name_renames_it_and_its_open_tab_and_no_two_share_a_name() {
        let mut m = saved();
        m.update(Action::FieldEdit { edit: Edit::Insert("Maestro DRI".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!((names(&m), m.tabs[0].title.as_str(), m.mode()), (vec!["Maestro DRI"], "Maestro DRI", Mode::List));
        // A second workspace given the same name is numbered.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::WorkbookEdit { workbook: 2, tab: None });
        m.update(Action::FieldEdit { edit: Edit::Insert("Maestro DRI".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(names(&m), ["Maestro DRI", "Maestro DRI 2"]);
        // Esc keeps the name it had; an empty name too.
        m.update(Action::WorkbookEdit { workbook: 2, tab: None });
        m.update(Action::FieldEdit { edit: Edit::Insert("x".into()) });
        m.update(Action::MarkCancel);
        m.update(Action::WorkbookEdit { workbook: 2, tab: None });
        m.update(Action::FieldEdit { edit: Edit::Insert(" ".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(names(&m), ["Maestro DRI", "Maestro DRI 2"]);
    }

    #[test]
    fn saving_a_workbooks_tab_again_updates_it_and_offers_the_old_one_back() {
        let mut m = saved();
        m.update(Action::MarkCancel);
        let before = m.workbooks.list[0].tabs.clone();
        m.update(Action::Tick { now: 1_000 });
        m.update(Action::Close { pane: Some(3) });
        save(&mut m, UID_2, &[(1, "/code/other")]);
        let book = &m.workbooks.list[0];
        assert_eq!((names(&m), book.uid.as_str(), book.tabs[0].panes.len()), (vec!["Workspace 2"], MADE, 2));
        assert_eq!((book.tabs[0].panes[0].cwd.as_deref(), m.mode()), (Some("/code/other"), Mode::List));
        assert_eq!((m.workbooks.offered(), m.due(1_000 + NOTICE_MS)), (Some(Change::Updated), true));
        m.update(Action::WorkbookUndo);
        assert_eq!((&m.workbooks.list[0].tabs, m.workbooks.offered()), (&before, None));
        // The offer goes when its time is up.
        save(&mut m, UID_2, &[]);
        m.update(Action::Tick { now: 1_000 + NOTICE_MS }.sent_by(Origin::System));
        assert_eq!(m.workbooks.offered(), None);
    }

    /// What opening `saved()`'s workbook asks of the shell, into panes `term` and `app`.
    fn opened(term: PaneId, app: PaneId) -> Vec<Effect> {
        let (bundle, name, title) = (Some("com.slack".to_string()), "Slack".to_string(), String::new());
        vec![
            Effect::Opened(term),
            Effect::HostWindow { mark: None, bundle, name, title, into: Some(app), axis: Right, launch: true },
        ]
    }

    #[test]
    fn opening_builds_a_tab_of_that_name_and_an_open_one_is_selected() {
        let mut m = saved();
        m.update(Action::MarkCancel);
        m.update(Action::WorkbookEdit { workbook: 1, tab: None });
        m.update(Action::FieldEdit { edit: Edit::Insert("DRI".into()) });
        m.update(Action::MarkSubmit);
        let shares = m.layout.clone();
        // Its tab is open: it comes forward, and no second one is built.
        m.update(Action::NewTab);
        assert_eq!(
            (m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None }), m.active, m.tabs.len()),
            (vec![], 0, 3)
        );
        assert_eq!(m.space(), &Owner::Workbook { id: 1 });
        // Closed, it is built again: the splits and ratios, a terminal in its directory, the
        // app asked of the shell as a mark's tab asks, and the empty pane empty.
        m.update(Action::CloseTab { index: Some(1) });
        m.update(Action::CloseTab { index: Some(0) });
        assert_eq!(m.workbook_rows()[0].open, false);
        m.workbooks.list[0].tabs[0].panes[1].extra.insert("url".into(), serde_json::json!("https://x"));
        let effects = m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        assert_eq!(effects, opened(4, 5));
        let tab = &m.tabs[m.active];
        let owner = Owner::Workbook { id: 1 };
        assert_eq!((tab.title.as_str(), &tab.space, m.workbook_rows()[0].tab), ("DRI", &owner, Some(tab.id)));
        let renumbered = |tree: &Node| format!("{tree:?}").replace("Leaf(4)", "Leaf(1)").replace("Leaf(5)", "Leaf(2)");
        let same = m.layout.as_ref().map(renumbered).map(|tree| tree.replace("Leaf(6)", "Leaf(3)"));
        assert_eq!(same, shares.as_ref().map(|tree| format!("{tree:?}")));
        let panes: Vec<(&Kind, Option<&str>)> = m.panes.iter().map(|p| (&p.kind, p.cwd.as_deref())).collect();
        assert_eq!(
            &panes[panes.len() - 3..],
            [(&Kind::Terminal, Some("/code/app")), (&Kind::Empty, None), (&Kind::Empty, None)]
        );
        // Saving it now updates the same workbook. The pane still waiting for Slack's window
        // is saved as Slack's, not as empty, and a key of the tab this build does not know stays.
        m.workbooks.list[0].tabs[0].extra.insert("pinned".into(), serde_json::json!(true));
        save(&mut m, UID_2, &[]);
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["DRI"], Some(Change::Updated)));
        let tab = &m.workbooks.list[0].tabs[0];
        let kinds: Vec<&str> = m.workbook_rows()[0].panes.iter().map(|pane| pane.kind).collect();
        assert_eq!(
            (kinds, tab.extra.get("pinned")),
            (vec!["terminal", "app", "empty"], Some(&serde_json::json!(true)))
        );
        // The waiting pane is a new record: the URL its file held is not kept.
        assert!(!write(&m.workbooks.list[0]).contains("https://x"));
    }

    /// The owner's report: + took the tab on show, and a second + said "Updated".
    #[test]
    fn plus_makes_a_new_empty_workspace_each_time_and_takes_no_tab() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // The terminal is in a workspace made for it, "Workspace 2".
        let before = (m.tabs[0].id, m.layout.clone(), m.panes.clone());
        let space = |m: &Model| (m.space().clone(), m.layout.is_none(), m.space_tabs(m.space()).len());
        assert_eq!(m.update(Action::WorkbookNew { uid: UID.into() }), []);
        assert_eq!(space(&m), (Owner::Workbook { id: 2 }, true, 1));
        // Renamed with nothing saved: its empty tab, opened under its name, takes the new one.
        for (name, listed) in [("dri", ["dri", "Workspace 2"]), ("Workspace 3", ["Workspace 2", "Workspace 3"])] {
            m.update(Action::WorkbookEdit { workbook: 2, tab: None });
            m.update(Action::FieldEdit { edit: Edit::Insert(name.into()) });
            m.update(Action::MarkSubmit);
            assert_eq!((m.tabs[m.active].title.as_str(), names(&m)), (name, listed.to_vec()));
        }
        // Again, from the new one: another, after it on the row. Nothing is "Updated".
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        assert_eq!((space(&m), m.workbooks.offered()), ((Owner::Workbook { id: 3 }, true, 1), None));
        assert_eq!((names(&m), m.mark_input.is_none()), (vec!["Workspace 2", "Workspace 3", "Workspace 4"], true));
        let row: Vec<String> = m.spaces().iter().map(|space| m.space_title(&space.of)).collect();
        assert_eq!(row, ["Home", "Workspace 2", "Workspace 3", "Workspace 4"]);
        // No tab was taken or recorded: the first workspace's is as it was, and no file holds one.
        assert!(m.workbooks.list.iter().all(|book| book.tabs.is_empty() && book.live.is_empty()));
        m.update(Action::SpaceSelect { index: 1 });
        assert_eq!((m.tabs[0].id, m.layout.clone(), m.panes.clone()), before);
        // The lowest number free, once the delete can no longer be taken back; a file's name used
        // again, or one that is no file name: nothing.
        m.update(Action::WorkbookRemove { workbook: 2, tab: None });
        m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookNew { uid: "../x".into() });
        assert_eq!(names(&m), ["Workspace 2", "Workspace 3", "Workspace 4"]);
        // Its file reads back with no tab.
        let book = &m.workbooks.list[0];
        assert_eq!(parse(&write(book), &book.uid).map(|read| read.tabs.len()), Ok(0));
    }

    #[test]
    fn a_new_workspace_is_the_users_alone_and_kept_hidden_or_closed_it_stays_listed_and_opens_again() {
        let mut m = Model::default();
        let theirs = Action::WorkbookNew { uid: UID.into() };
        assert_eq!(m.refusal(&theirs, Origin::Socket), Some(USERS_ALONE));
        m.update(theirs.clone().sent_by(Origin::Socket));
        assert_eq!((m.workbooks.list.len(), m.spaces().len()), (0, 1));
        m.update(theirs);
        m.update(Action::WorkbookKeep { workbook: 1 });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // × takes it off the row: its pane stays, and its row opens it as it was.
        m.update(Action::SpaceHide { index: None });
        assert_eq!((m.space(), m.shown_spaces().len(), m.panes.len()), (&Owner::Home, 1, 1));
        assert_eq!(m.workbook_rows().iter().map(|row| row.summary.as_str()).collect::<Vec<_>>(), ["no saved tabs"]);
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        assert_eq!((m.space(), m.focused, m.tabs.len()), (&Owner::Workbook { id: 1 }, Some(1), 2));
        // Its last tab closed: off the row, still listed; opened, it has one empty tab.
        m.update(Action::CloseTab { index: None });
        assert_eq!((m.space(), names(&m), m.panes.len()), (&Owner::Home, vec!["Workspace 2"], 0));
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        assert_eq!((m.space(), m.layout.is_none(), m.tabs.len()), (&Owner::Workbook { id: 1 }, true, 2));
    }

    #[test]
    fn saving_a_tab_in_a_workspaces_space_adds_it_to_that_workspace() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        assert_eq!(m.workbook_save_refusal(), None);
        save(&mut m, UID_2, &[(1, "/code/app")]);
        let kept =
            |m: &Model| m.workbooks.list.iter().map(|book| (book.name.clone(), book.tabs.len())).collect::<Vec<_>>();
        assert_eq!(
            (kept(&m), m.workbook_of_tab(), m.mark_input.is_none()),
            (vec![("Workspace 2".into(), 1)], Some(1), true)
        );
        // Again: updated in place. A second tab of the space: its second.
        save(&mut m, UID_2, &[(1, "/code/app")]);
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID_2, &[]);
        assert_eq!(kept(&m), [("Workspace 2".into(), 2)]);
    }

    /// Review: a bound workspace's row only showed the task's space, so a saved tab closed there
    /// could not be opened again while the task lived.
    #[test]
    fn a_closed_tab_of_a_bound_workspace_opens_again_in_the_tasks_space() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID_2, &[(1, "/code/app")]);
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID_2, &[]);
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeEnter);
        let of = Owner::Task { id: 1 };
        assert_eq!((m.workbooks.list[0].task, m.space_tabs(&of).len()), (Some(1), 2));
        m.update(Action::CloseTab { index: None });
        assert_eq!(m.space_tabs(&of).len(), 1);
        m.update(Action::WorkbookOpen { workbook: 1, tab: Some(1), home: None });
        assert_eq!((m.space(), m.space_tabs(&of).len(), m.workbooks.list[0].task), (&of, 2, Some(1)));
        assert!(!m.spaces().iter().any(|space| space.of == Owner::Workbook { id: 1 }));
    }

    /// Seed 2831, and what a user does with no clash of file names: delete "Workspace 2", +,
    /// undo. Two workspaces of one name, or of one file.
    #[test]
    fn plus_takes_neither_the_name_nor_the_file_of_a_workspace_an_undo_may_bring_back() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        // Its file name again: nothing, while the delete can be taken back. So for a save.
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeEnter);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID, &[]);
        assert!(names(&m).is_empty() && m.space() == &Owner::Task { id: 1 });
        // Another: it skips the name of the deleted one, which comes back under its own.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        assert_eq!(names(&m), ["Workspace 3"]);
        m.update(Action::WorkbookUndo);
        assert_eq!(names(&m), ["Workspace 2", "Workspace 3"]);
        let uids: Vec<&str> = m.workbooks.list.iter().map(|book| book.uid.as_str()).collect();
        assert_eq!(uids, [UID, UID_2]);
        // The offer run out, the name and the file name are free again.
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        assert_eq!(m.workbooks.offered(), None);
        m.update(Action::WorkbookNew { uid: UID.into() });
        assert_eq!(names(&m), ["Workspace 2", "Workspace 3"]);
    }

    /// A rename does not take it either: the deleted one comes back under its own name.
    #[test]
    fn a_rename_takes_no_name_an_undo_may_bring_back() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        m.workbook_rename(2, None, "Workspace 2");
        assert_eq!(names(&m), ["Workspace 2 2"]);
        m.update(Action::WorkbookUndo);
        assert_eq!(names(&m), ["Workspace 2", "Workspace 2 2"]);
    }

    #[test]
    fn a_terminal_whose_directory_is_gone_starts_in_the_users_folder() {
        let mut m = saved();
        m.update(Action::MarkCancel);
        m.update(Action::CloseTab { index: None });
        m.update(Action::MarksChecked { missing: vec![Need::Dir("/code/app".into())] }.sent_by(Origin::System));
        assert_eq!(m.workbook_gone(1, None), ["/code/app"]);
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: Some("/Users/me".into()) });
        let terminal = m.panes.iter().find(|pane| pane.kind == Kind::Terminal).and_then(|pane| pane.cwd.as_deref());
        assert_eq!((terminal, m.workbook_gone(1, None)), (Some("/Users/me"), vec![]));
    }

    #[test]
    fn a_deleted_workbook_taken_back_leaves_its_task_to_the_workspace_bound_to_it_since() {
        let bound = |m: &Model| m.workbooks.list.iter().map(|book| (book.id, book.task)).collect::<Vec<_>>();
        let mut m = Model::default();
        m.update(Action::Open { kind: slack(3), axis: Right, beside: None });
        let known = crate::compose::Known::default();
        m.update(Action::TaskFromLine { line: "fix it".into(), known, open: true });
        m.update(Action::AgentExited { task: crate::talk::Subject::Task(1) });
        m.update(Action::WorkbookSaveAll { uid: UID.into(), cwds: Vec::new(), histories: Vec::new() });
        assert_eq!(bound(&m), vec![(1, Some(1)), (2, None)]);
        // Its workspace deleted, the task dismissed and taken back: workspace 2 is its now.
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        m.update(Action::RowDismiss { id: 1 });
        m.update(Action::TaskUndo);
        assert_eq!(bound(&m), vec![(2, Some(1))]);
        // The deleted one taken back too: it comes back bound to none.
        m.update(Action::WorkbookUndo);
        assert_eq!(bound(&m), vec![(1, None), (2, Some(1))]);
    }

    #[test]
    fn deleting_offers_the_workbook_back_and_its_undo_takes_its_tab_back_from_the_workspace_made_for_it() {
        let mut m = saved();
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        // No other workspace to take its tab: one is made, under a name the undo does not need.
        assert_eq!((names(&m), m.mode(), m.tabs.len()), (vec!["Workspace 3"], Mode::Normal, 2));
        assert_eq!((m.space(), m.focused, m.panes.len()), (&Owner::Workbook { id: 2 }, Some(3), 3));
        assert_eq!((m.workbooks.offered(), m.workbook_of_tab()), (Some(Change::Deleted), None));
        // Taken back: its tab is in its space again, and the workspace made for it is gone.
        m.update(Action::WorkbookUndo);
        let back = (vec!["Workspace 2"], Some(1), None, &Owner::Workbook { id: 1 });
        assert_eq!((names(&m), m.workbook_of_tab(), m.workbooks.offered(), m.space()), back);
        // Its tab closed and its id given to a new tab: the undo takes that one nowhere. (The
        // workspace made for the tab kept: a temporary one closed would offer its own undo.)
        let keep = |m: &mut Model| {
            if let Owner::Workbook { id } = m.space().clone() {
                m.update(Action::WorkbookKeep { workbook: id });
            }
        };
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        keep(&mut m);
        m.update(Action::CloseTab { index: None });
        m.update(Action::NewTab);
        let new = |m: &Model| m.tabs.iter().find(|tab| tab.id == 1).map(|tab| tab.space.clone());
        let before = new(&m);
        m.update(Action::WorkbookUndo);
        assert_eq!((new(&m), before.is_some()), (before, true));
        // Put back after its tab closed, it stands for no tab: a later tab may get that id.
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        keep(&mut m);
        m.update(Action::CloseTab { index: None });
        m.update(Action::WorkbookUndo);
        let book = m.workbooks.get(1).map(|book| book.live.clone());
        assert_eq!((book, m.workbook_of_tab()), (Some(vec![None]), None));
    }

    #[test]
    fn a_delete_is_offered_back_on_a_toast_and_only_the_user_takes_it_or_dismisses_it() {
        use crate::notice::{Kind as Notices, Level, Offer};
        let dismiss = |text: &str| Action::NoticeDismiss { notice: Notices::Undo, text: text.into() };
        let mut m = saved();
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        // Information at the window's foot, with Undo beside it: no line in the section.
        let said = m.workbooks.notice().expect("offered");
        assert_eq!(
            (said.text.as_str(), said.level(), said.kind.offer()),
            ("Workspace deleted", Level::Info, Some(Offer::Undo))
        );
        // A client's Undo or × is refused: the offer stands.
        for action in [Action::WorkbookUndo, dismiss("Workspace deleted")] {
            assert!(m.refusal(&action, Origin::Socket).is_some(), "{action:?}");
            m.update(action.sent_by(Origin::Socket));
        }
        assert_eq!((names(&m), m.workbooks.notice()), (vec!["Workspace 3"], Some(said.clone())));
        // The user's × on an offer said before ends none; on this one, it ends it: no undo after.
        m.update(dismiss("Workspace updated"));
        assert_eq!(m.workbooks.notice(), Some(said));
        m.update(dismiss("Workspace deleted"));
        m.update(Action::WorkbookUndo);
        assert_eq!((names(&m), m.workbooks.notice()), (vec!["Workspace 3"], None));
        // A tab added: what the save kept, so it is not hidden under the Undo. A tab removed:
        // "Workspace updated". The user's Undo takes either back; its time up, it goes.
        let mut m = saved();
        m.update(Action::MarkCancel);
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::WorkbookAddTab { workbook: 1, cwds: vec![], histories: Vec::new() });
        let note = m.workbook_saved_note();
        assert!(note.as_ref().is_some_and(|note| note.starts_with("Saved ")), "{note:?}");
        assert_eq!(m.workbooks.notice().map(|n| n.text), note.clone());
        m.update(dismiss("Workspace updated"));
        assert!(m.workbooks.notice().is_some(), "not the text on the bar");
        m.update(Action::WorkbookRemove { workbook: 1, tab: Some(1) });
        assert_eq!(m.workbooks.notice().map(|n| n.text), Some("Workspace updated".into()));
        m.update(Action::WorkbookUndo);
        assert_eq!(m.workbooks.list[0].tabs.len(), 2);
        m.update(Action::WorkbookRemove { workbook: 1, tab: None });
        assert!(m.workbooks.notice().is_some());
        m.update(Action::Tick { now: m.now + NOTICE_MS }.sent_by(Origin::System));
        assert_eq!(m.workbooks.notice(), None);
    }

    #[test]
    fn list_mode_opens_renames_deletes_and_puts_back() {
        let mut m = saved();
        m.update(Action::MarkCancel);
        m.update(Action::CloseTab { index: None });
        // The tab closed under it closed the sidebar: the user opens it again, on its list.
        m.update(Action::ToggleSection { section: Section::Workbook });
        assert_eq!((m.sidebar, m.list_rows()), (Some(Section::Workbook), vec![crate::list::ListRow::Workbook(1)]));
        m.update(Action::ListMarkEdit { field: marks::Field::Name });
        assert_eq!(m.field().map(|(of, _)| of), Some("workbook"));
        m.update(Action::MarkCancel);
        m.update(Action::ListDismiss);
        m.update(Action::ListUndo);
        assert_eq!(names(&m), ["Workspace 2"]);
        assert_eq!((m.update(Action::ListChoose { axis: Right }), m.mode()), (opened(4, 5), Mode::Normal));
        // Tab reaches the section after Tasks.
        // The user's opening gives the list the keyboard.
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(Action::ListSection { delta: 1 });
        assert_eq!(m.sidebar, Some(Section::Workbook));
    }

    #[test]
    fn saving_from_another_sections_list_selects_the_row_saved() {
        let mut m = saved();
        m.update(Action::FieldEdit { edit: Edit::Insert("Beta".into()) });
        m.update(Action::MarkSubmit);
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID_2, &[]);
        m.update(Action::FieldEdit { edit: Edit::Insert("Alpha".into()) });
        m.update(Action::MarkSubmit);
        // List mode in Tasks, Beta's tab on show: the section turns to Beta's row, not Alpha's.
        m.update(Action::SelectTab { index: 0 });
        m.update(Action::ToggleSection { section: Section::Tasks });
        m.update(Action::FocusList);
        save(&mut m, UID, &[]);
        assert_eq!((m.sidebar, m.workbooks.offered()), (Some(Section::Workbook), Some(Change::Updated)));
        assert_eq!(m.selected_workbook(), Some((1, None)));
    }

    #[test]
    fn only_the_user_saves_opens_renames_or_deletes() {
        for origin in [Origin::Socket, Origin::System] {
            let mut m = saved();
            let before = format!("{m:?}");
            // A client's key in the name being typed, its ↵ and its Esc, are refused as well.
            let typed = [
                Action::FieldEdit { edit: Edit::Insert("x".into()) },
                Action::MarkSubmit,
                Action::MarkBackspace,
                Action::MarkCancel,
                Action::MarkPrefix,
            ];
            for action in typed {
                assert_eq!(m.refusal(&action, origin), Some(USERS_ALONE), "{action:?}");
            }
            // The keys back on the list.
            m.update(Action::MarkCancel);
            let own = [
                Action::WorkbookSave { uid: UID_2.into(), cwds: vec![], histories: Vec::new() },
                Action::WorkbookOpen { workbook: 1, tab: None, home: None },
                Action::WorkbookEdit { workbook: 1, tab: None },
                Action::WorkbookRemove { workbook: 1, tab: None },
                Action::WorkbookUndo,
                Action::ListChoose { axis: Right },
                Action::ListDismiss,
                Action::ListUndo,
                Action::ListMarkEdit { field: marks::Field::Name },
            ];
            for action in own {
                assert_eq!(m.refusal(&action, origin), Some(USERS_ALONE), "{action:?}");
                assert_eq!(m.update(action.clone().sent_by(origin)), vec![], "{action:?}");
            }
            // Esc would close the sidebar: the name is typed again from its list.
            m.update(Action::WorkbookEdit { workbook: 1, tab: None });
            assert_eq!(format!("{m:?}"), before);
        }
    }

    #[test]
    fn a_file_is_read_only_under_its_own_id_and_unknown_keys_are_kept() {
        let text = r#"{"version": 1, "id": "9f3a61c2d4e5b708", "name": " DRI ", "colour": "red",
            "tabs": [{"title": "t", "pinned": true, "layout": {"leaf": 1},
                      "panes": [{"id": 1, "kind": {"type": "terminal"}, "cwd": "/code/app", "shell": "zsh"}]},
                     {"title": "later", "panes": []}]}"#;
        let book = parse(text, UID).expect("it reads");
        assert_eq!((book.name.as_str(), book.tabs.len()), ("DRI", 2));
        let written = write(&book);
        for kept in ["\"colour\": \"red\"", "\"pinned\": true", "\"shell\": \"zsh\"", "\"later\""] {
            assert!(written.contains(kept), "{kept} in {written}");
        }
        assert_eq!(parse(text, UID_2), Err("its id is not its file's name".into()));
        assert_eq!(parse(&text.replace("\"version\": 1", "\"version\": 3"), UID).is_err(), true);
        let wrong = [
            ("\"/code/app\"", "\"code/app\"", "its directory is not an absolute path"),
            ("{\"leaf\": 1}", "{\"leaf\": 2}", "its layout names a pane it does not list once"),
            ("\" DRI \"", "\" \"", "it has no name"),
        ];
        for (from, to, why) in wrong {
            assert_eq!(parse(&text.replace(from, to), UID), Err(why.into()));
        }
        assert_eq!(parse(&text.replace("9f3a61c2d4e5b708", "../../../x"), "../../../x").is_err(), true);
    }

    #[test]
    fn restoring_keeps_an_open_tab_by_id_and_leaves_out_what_is_unsound() {
        let mut m = saved();
        let kept = m.workbooks.list[0].clone();
        let stray = Workbook { uid: "nope".into(), ..kept.clone() };
        let other = Workbook { id: 0, live: vec![Some(99)], uid: UID_2.into(), ..kept.clone() };
        let fresh = Workbook { id: 0, live: vec![], ..kept.clone() };
        m.update(
            Action::RestoreWorkbooks { workbooks: vec![fresh.clone(), fresh, stray, other] }.sent_by(Origin::System),
        );
        let list: Vec<(u32, &str, Option<u32>)> =
            m.workbooks.list.iter().map(|book| (book.id, book.name.as_str(), book.live(0))).collect();
        assert_eq!(list, [(1, "Workspace 2", Some(1)), (2, "Workspace 2 2", None)]);
        // The one whose name was being typed is still there: the typing goes on.
        assert_eq!(m.mode(), Mode::Mark);
        // Its file gone, with its tab open: a workspace is made for the tab, with nothing saved.
        m.update(Action::RestoreWorkbooks { workbooks: vec![] }.sent_by(Origin::System));
        let made: Vec<(&str, usize)> =
            m.workbooks.list.iter().map(|book| (book.name.as_str(), book.tabs.len())).collect();
        // The typing ends: the keys back on the open sidebar's list.
        assert_eq!((m.mode(), made, m.panes.len()), (Mode::List, vec![("Workspace 2", 0)], 3));
    }

    /// Two tabs of a workspace, the first a terminal beside Slack, the second a terminal, not
    /// saved.
    fn two_open() -> Model {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::Open { kind: slack(7), axis: Right, beside: None });
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::SelectTab { index: 0 });
        m
    }

    /// `two_open`, its workspace named "DRI" and each tab saved into it; the first on show.
    fn two_tabs() -> Model {
        let mut m = two_open();
        m.update(Action::WorkbookEdit { workbook: 1, tab: None });
        m.update(Action::FieldEdit { edit: Edit::Insert("DRI".into()) });
        m.update(Action::MarkSubmit);
        save(&mut m, UID, &[(1, "/code/app")]);
        m.update(Action::SelectTab { index: 1 });
        save(&mut m, UID, &[(3, "/logs")]);
        m.update(Action::SelectTab { index: 0 });
        m
    }

    #[test]
    fn saving_all_tabs_keeps_each_in_bar_order_and_each_tab_stands_for_its_own() {
        // As one new workspace, beside the one the tabs are in: its name is typed.
        let mut m = two_open();
        m.update(Action::WorkbookSaveAll {
            uid: UID.into(),
            cwds: vec![(1, "/code/app".into()), (3, "/logs".into())],
            histories: Vec::new(),
        });
        m.update(Action::FieldEdit { edit: Edit::Insert("DRI".into()) });
        m.update(Action::MarkSubmit);
        // The list is in name order: "DRI" before "Workspace 2".
        let book = &m.workbooks.list[0];
        let titles: Vec<&str> = book.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!((book.name.as_str(), titles, &book.live), ("DRI", vec!["Tab 1", "Tab 2"], &vec![Some(1), Some(2)]));
        assert_eq!(book.uid, UID);
        let row = &m.workbook_rows()[0];
        assert_eq!((row.summary.as_str(), row.open, row.tab), ("2 tabs · 2 terminals · Slack", true, Some(1)));
        // A workbook of more than one tab names neither of its open tabs: those keep their titles.
        assert_eq!(m.tabs.iter().map(|tab| tab.title.as_str()).collect::<Vec<_>>(), ["Tab 1", "Tab 2", "Home"]);
        // Saving the second tab updates its own place, not the first.
        m.update(Action::SelectTab { index: 1 });
        m.update(Action::Split { axis: Down, kind: Kind::Terminal });
        save(&mut m, UID_2, &[]);
        let book = &m.workbooks.list[0];
        let saved = (names(&m), book.tabs[0].panes.len(), book.tabs[1].panes.len());
        assert_eq!(saved, (vec!["DRI", "Workspace 2"], 2, 2));
        assert_eq!(m.workbooks.offered(), Some(Change::Updated));
        // An empty bar has nothing to save.
        let empty = Model::default();
        assert_eq!(empty.workbook_save_all_refusal().as_deref(), Some("no tab of this space has anything to save"));
    }

    #[test]
    fn with_tabs_in_panes_reopening_a_workspace_open_builds_none_of_its_tabs() {
        let mut m = two_tabs();
        let panes = m.panes.len();
        m.update(Action::SetFeatures { features: crate::features::Features::all() });
        for tab in [None, Some(1)] {
            let effects = m.update(Action::WorkbookOpen { workbook: 1, tab, home: None });
            assert!(!effects.iter().any(|effect| matches!(effect, Effect::Opened(_))), "{effects:?}");
            assert_eq!(m.panes.len(), panes);
        }
    }

    #[test]
    fn opening_builds_every_closed_tab_in_order_keeps_the_open_ones_and_selects_the_first() {
        let mut m = two_tabs();
        m.update(Action::CloseTab { index: Some(0) });
        assert_eq!(
            (m.tabs.len(), m.workbook_rows()[0].tabs[0].open, m.workbook_rows()[0].tabs[1].open),
            (2, false, true)
        );
        let effects = m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        // Only the closed tab is built: its terminal starts, and Slack is asked for, into it.
        let titles: Vec<&str> = m.tabs.iter().map(|tab| tab.title.as_str()).collect();
        // After the open one, in its space; Home's own tab after all. The first tab saved
        // into a workspace is kept under the workspace's name.
        assert_eq!((titles, m.active, m.tabs.len()), (vec!["Tab 2", "DRI", "Home"], 1, 3));
        assert_eq!(effects.len(), 2, "{effects:?}");
        assert!(
            matches!(&effects[1], Effect::HostWindow { into: Some(_), name, .. } if name == "Slack"),
            "{effects:?}"
        );
        // Everything is open: the first comes forward again, nothing is built, and its empty
        // pane asks for Slack again, as a tab's mark does.
        m.update(Action::SelectTab { index: 0 });
        let again = m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        assert_eq!((again, m.active, m.tabs.len()), (vec![effects[1].clone()], 1, 3));
        // All closed: both are built, in order, and the first is on show.
        m.update(Action::CloseTab { index: Some(1) });
        m.update(Action::CloseTab { index: Some(0) });
        assert_eq!((m.space(), m.tabs.len()), (&Owner::Home, 1));
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        let titles: Vec<&str> = m.tabs.iter().map(|tab| tab.title.as_str()).collect();
        assert_eq!((titles, m.active), (vec!["DRI", "Tab 2", "Home"], 0));
        let row = &m.workbook_rows()[0];
        assert_eq!((row.tabs[0].tab, row.tabs[1].tab), (Some(m.tabs[0].id), Some(m.tabs[1].id)));
        // One tab alone, by its place.
        m.update(Action::CloseTab { index: Some(1) });
        m.update(Action::WorkbookOpen { workbook: 1, tab: Some(1), home: None });
        assert_eq!((m.tabs.len(), m.tabs[m.active].title.as_str()), (3, "Tab 2"));
        assert_eq!(m.update(Action::WorkbookOpen { workbook: 1, tab: Some(2), home: None }), vec![]);
    }

    #[test]
    fn a_tab_is_added_to_a_workbook_and_stands_for_one_workbooks_tab_at_most() {
        let mut m = saved();
        m.update(Action::MarkCancel);
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // A tab with nothing in it is not added.
        m.update(Action::NewTab);
        assert!(m.workbook_add_refusal(1).is_some());
        m.update(Action::WorkbookAddTab { workbook: 1, cwds: vec![], histories: Vec::new() });
        assert_eq!(m.workbooks.list[0].tabs.len(), 1);
        m.update(Action::CloseTab { index: None });
        m.update(Action::WorkbookAddTab { workbook: 1, cwds: vec![(4, "/logs".into())], histories: Vec::new() });
        let book = &m.workbooks.list[0];
        assert_eq!((book.tabs.len(), book.tabs[1].panes[0].cwd.as_deref(), book.live(1)), (2, Some("/logs"), Some(2)));
        assert_eq!(
            (m.workbooks.offered(), m.sidebar, m.mode()),
            (Some(Change::Updated), Some(Section::Workbook), Mode::List)
        );
        // Undo takes the tab out again, and the open tab stands for nothing.
        m.update(Action::WorkbookUndo);
        assert_eq!((m.workbooks.list[0].tabs.len(), m.workbook_of_tab()), (1, None));
        // Saved in a new workspace (with the other tab), then added to the first: it is the first's only.
        m.update(Action::WorkbookSaveAll { uid: UID_2.into(), cwds: vec![], histories: Vec::new() });
        m.update(Action::MarkCancel);
        let lives = |m: &Model| m.workbooks.list.iter().map(|book| book.live.clone()).collect::<Vec<_>>();
        assert_eq!(lives(&m), [vec![None], vec![Some(1), Some(2)]]);
        m.update(Action::WorkbookAddTab { workbook: 1, cwds: vec![], histories: Vec::new() });
        assert_eq!(lives(&m), [vec![None, Some(2)], vec![Some(1), None]]);
        // A workbook is full at MAX_TABS.
        m.workbooks.list[0].tabs = vec![m.workbooks.list[0].tabs[0].clone(); MAX_TABS];
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let full = format!("a workspace keeps {MAX_TABS} tabs at most");
        assert_eq!(m.workbook_add_refusal(1), Some(full));
        m.update(Action::WorkbookAddTab { workbook: 1, cwds: vec![], histories: Vec::new() });
        assert_eq!(m.workbooks.list[0].tabs.len(), MAX_TABS);
    }

    /// Saved with the flag off, its two tabs open as one space with tabs in panes: a tab's row
    /// builds both, folded, so the other's is there too.
    #[test]
    fn with_tabs_in_panes_one_saved_tabs_open_builds_them_all() {
        let mut m = two_tabs();
        m.update(Action::CloseTab { index: Some(1) });
        m.update(Action::CloseTab { index: Some(0) });
        let cwds = |m: &Model| {
            let mut cwds: Vec<String> = m.panes.iter().filter_map(|p| p.cwd.clone()).collect();
            cwds.sort();
            cwds
        };
        assert!(!cwds(&m).contains(&"/logs".to_string()), "closed: {:?}", cwds(&m));
        m.update(Action::SetFeatures {
            features: crate::features::Features::all().with(crate::features::Feature::PlaceBox, false),
        });
        m.update(Action::WorkbookOpen { workbook: 1, tab: Some(0), home: None });
        let shown = cwds(&m);
        assert!(["/code/app", "/logs"].iter().all(|dir| shown.contains(&dir.to_string())), "{shown:?}");
    }

    #[test]
    fn an_unfolded_workbook_lists_its_tabs_each_opened_renamed_or_removed_alone() {
        let mut m = two_tabs();
        m.update(Action::ToggleSection { section: Section::Workbook });
        assert_eq!(m.list_rows(), [crate::list::ListRow::Workbook(1)]);
        m.update(Action::WorkbookFold { workbook: 1 });
        use crate::list::ListRow::{Workbook as Book, WorkbookTab};
        assert_eq!(
            (m.list_rows(), m.workbook_rows()[0].unfolded),
            (vec![Book(1), WorkbookTab(1, 0), WorkbookTab(1, 1)], true)
        );
        // R on a tab's row types its title; its open tab takes it.
        m.update(Action::ListMove { delta: 2 });
        assert_eq!(m.selected_workbook(), Some((1, Some(1))));
        m.update(Action::ListMarkEdit { field: marks::Field::Name });
        assert_eq!(m.field().map(|(of, field)| (of, field.text())), Some(("workbook", "Tab 2")));
        m.update(Action::FieldEdit { edit: Edit::Insert("logs".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!((m.workbooks.list[0].tabs[1].title.as_str(), m.tabs[1].title.as_str()), ("logs", "logs"));
        // X removes that tab; the workbook stays, and folds no more with one tab.
        m.update(Action::ListDismiss);
        assert_eq!(
            (names(&m), m.workbooks.list[0].tabs.len(), m.workbooks.offered()),
            (vec!["DRI"], 1, Some(Change::Updated))
        );
        assert_eq!(m.list_rows(), [Book(1)]);
        // U puts it back, open as it was.
        m.update(Action::ListUndo);
        assert_eq!((m.workbooks.list[0].tabs.len(), m.workbooks.list[0].live(1)), (2, Some(2)));
        // ↵ on a tab's row opens that one alone.
        m.update(Action::CloseTab { index: Some(1) });
        m.list = Some(2);
        m.update(Action::ListChoose { axis: Right });
        // Both its tabs in its space now; Workspace keeps one of its own.
        assert_eq!((m.tabs.len(), m.tabs[m.active].title.as_str()), (3, "logs"));
        // Removing a workbook's last tab deletes it.
        m.update(Action::WorkbookRemove { workbook: 1, tab: Some(0) });
        m.update(Action::WorkbookRemove { workbook: 1, tab: Some(0) });
        // Its open tabs are a workspace's still: one made for them.
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["Workspace 2"], Some(Change::Deleted)));
    }

    /// The owner: "if we close that kind of workspace - no task or repo associated - it doesn't
    /// need to persist by default". Temporary until renamed, saved into, kept, bound or given a
    /// worktree; never temporary again by itself. Only a kept one has a file.
    #[test]
    fn a_new_workspace_is_temporary_until_named_saved_kept_bound_or_given_a_worktree() {
        let stored = |m: &Model| m.workbooks.stored().map(|book| book.name.clone()).collect::<Vec<_>>();
        let mut m = Model::default();
        for uid in ["00000000000000a1", "00000000000000a2", "00000000000000a3", "00000000000000a4"] {
            m.update(Action::WorkbookNew { uid: uid.into() });
        }
        assert_eq!((m.workbooks.list.iter().filter(|b| b.kept).count(), stored(&m).len()), (0, 0));
        assert!(!m.space_rows().iter().find(|row| row.of == Owner::Workbook { id: 1 }).is_some_and(|row| row.kept));
        // Renamed: kept.
        m.workbook_rename(1, None, "ops");
        // Kept with the menu's Keep, the user's alone.
        m.update(Action::WorkbookKeep { workbook: 2 }.sent_by(Origin::Socket));
        assert!(!m.workbooks.is_kept(2));
        m.update(Action::WorkbookKeep { workbook: 2 });
        // A default worktree: kept, and still kept once it is cleared.
        m.workbooks.set_worktree(3, Some("/code/app".into()));
        m.workbooks.set_worktree(3, None);
        // A tab saved into it: kept.
        m.update(Action::SelectTab { index: m.space_tabs(&Owner::Workbook { id: 4 })[0] });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        save(&mut m, UID, &[]);
        assert_eq!(stored(&m), ["ops", "Workspace 3", "Workspace 4", "Workspace 5"]);
        assert!(m.space_rows().iter().all(|row| row.kept));
        // Bound to a task, then unbound: kept.
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.workbooks.bind(1, Some(7));
        m.workbooks.bind(1, None);
        assert!(m.workbooks.is_kept(1));
        // A file read is kept: it was saved before workspaces could be temporary.
        let book = Workbook::new(UID_2.into(), "Workspace 2".into(), Vec::new());
        assert!(parse(&write(&book), UID_2).is_ok_and(|read| read.kept));
    }

    /// Closed by the user, a temporary workspace goes: off the list and the row at once, its
    /// panes running until its Undo runs out, which brings it back as it was.
    #[test]
    fn closing_a_temporary_workspace_discards_it_after_an_undo_that_brings_it_back() {
        let shown = |m: &Model| m.shown_spaces().len();
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // A client's × hides it, and closes nothing: it stays listed.
        m.update(Action::SpaceHide { index: None }.sent_by(Origin::Socket));
        assert_eq!((names(&m), m.workbooks.offered(), shown(&m)), (vec!["Workspace 2"], None, 1));
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        // The user's: off the list, Undo offered; its terminal runs on meanwhile.
        let effects = m.update(Action::SpaceHide { index: None });
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Closed(_))));
        assert_eq!((names(&m), m.workbooks.offered(), m.panes.len()), (Vec::<&str>::new(), Some(Change::Closed), 1));
        assert_eq!(m.workbooks.notice().map(|notice| notice.text), Some("Workspace closed".into()));
        assert!(m.workbook_rows().is_empty() && m.workbooks.stored().next().is_none());
        // Its name is the undo's while it is offered: + takes the next.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::SpaceSelect { index: 0 });
        assert_eq!(names(&m), ["Workspace 3"]);
        // A client's undo is refused; the user's brings it back, selected, its terminal there.
        m.update(Action::WorkbookUndo.sent_by(Origin::Socket));
        assert_eq!(m.workbooks.offered(), Some(Change::Closed));
        m.update(Action::WorkbookUndo);
        assert_eq!(
            (m.space(), m.focused, names(&m)),
            (&Owner::Workbook { id: 1 }, Some(1), vec!["Workspace 2", "Workspace 3"])
        );
        // Closed again and its time up: gone, its terminal closed, its number free for +.
        m.update(Action::SpaceHide { index: None });
        m.update(Action::Tick { now: NOTICE_MS - 1 }.sent_by(Origin::System));
        assert_eq!(m.panes.len(), 1);
        let effects = m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Closed(pane) if pane.id == 1)));
        assert_eq!((m.panes.len(), m.workbooks.list.len(), m.workbooks.offered()), (0, 1, None));
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        assert_eq!(names(&m), ["Workspace 2", "Workspace 3"]);
        // Its last tab closed by the user: closed too. × on the offer: it goes at the next tick.
        m.update(Action::CloseTab { index: None });
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["Workspace 3"], Some(Change::Closed)));
        let text = "Workspace closed".to_string();
        m.update(Action::NoticeDismiss { notice: crate::notice::Kind::Undo, text });
        assert_eq!((m.workbooks.offered(), m.workbooks.list.len()), (None, 2));
        m.update(Action::Tick { now: NOTICE_MS + 2 }.sent_by(Origin::System));
        assert_eq!((names(&m), m.workbooks.list.len()), (vec!["Workspace 3"], 1));
        // A kept one closes as before: listed, its file kept.
        m.update(Action::WorkbookKeep { workbook: 2 });
        m.update(Action::WorkbookOpen { workbook: 2, tab: None, home: None });
        m.update(Action::SpaceHide { index: None });
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["Workspace 3"], None));
    }

    /// Review: × on a temporary workspace whose terminal ran vim ended vim once the Undo ran
    /// out, unasked. The user's × asks first, as quit does; a kept one, or nothing running, does not.
    #[test]
    fn closing_a_temporary_workspace_whose_terminal_runs_asks_first() {
        let vim = |pane| vec![Running { pane, program: Some("vim".into()), background: false }];
        let ask = |running| Action::SpaceHideAsked { index: None, running };
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // A client's × hides it: listed, nothing asked.
        m.update(ask(vim(1)).sent_by(Origin::Socket));
        assert_eq!((m.mode(), names(&m), m.workbooks.offered()), (Mode::Normal, vec!["Workspace 2"], None));
        m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        // The user's: asked, nothing closed yet. Esc: still on the row.
        m.update(ask(vim(1)));
        let asked = m.confirm.as_ref().map(|confirm| (confirm.close, confirm.running.clone(), confirm.title()));
        assert_eq!(asked, Some((Some(1), vim(1), "Close this workspace?".into())));
        assert_eq!((m.mode(), names(&m), m.workbooks.offered()), (Mode::Confirm, vec!["Workspace 2"], None));
        assert_eq!(m.refusal(&Action::QuitConfirm, Origin::Socket), Some(USERS_ALONE));
        m.update(Action::QuitCancel);
        assert_eq!(
            (m.confirm.is_none(), m.space(), names(&m)),
            (true, &Owner::Workbook { id: 1 }, vec!["Workspace 2"])
        );
        // ↵: closed as by ×, Undo offered, vim running until it runs out.
        m.update(ask(vim(1)));
        let effects = m.update(Action::QuitConfirm);
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Quit | Effect::Closed(_))), "{effects:?}");
        assert_eq!((names(&m), m.workbooks.offered(), m.panes.len()), (Vec::<&str>::new(), Some(Change::Closed), 1));
        // A program in no pane of it: closed at once.
        m.update(Action::WorkbookUndo);
        m.update(ask(vim(9)));
        assert_eq!((m.confirm.is_none(), m.workbooks.offered()), (true, Some(Change::Closed)));
        // A kept one: hidden as before, nothing asked.
        m.update(Action::WorkbookUndo);
        m.update(Action::WorkbookKeep { workbook: 1 });
        m.update(ask(vim(1)));
        assert_eq!((m.confirm.is_none(), names(&m), m.workbooks.offered()), (true, vec!["Workspace 2"], None));
    }

    /// Review: its time up, the closed workspace's tabs closed as ⌘⇧W does, which parked the
    /// app the user was in elsewhere. Only its own panes go.
    #[test]
    fn a_closed_workspace_going_leaves_the_app_the_user_is_in_alone() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::SpaceHide { index: None });
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        let app = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
        m.update(Action::Open { kind: app, axis: Right, beside: None });
        m.update(Action::Enter { pane: 2 });
        let effects = m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        assert_eq!((m.live, m.panes.len(), m.workbooks.list.len()), (Some(2), 1, 1));
        let closed: Vec<&Effect> = effects.iter().filter(|e| !matches!(e, Effect::Closed(p) if p.id == 1)).collect();
        assert!(closed.iter().all(|e| !matches!(e, Effect::Parked(_) | Effect::Closed(_))), "{effects:?}");
    }

    /// Review: A closed, then B closed and its Undo taken: no offer left, so the shell's timer
    /// never asked for the tick that ends A. Its own time is due.
    #[test]
    fn a_closed_workspace_whose_offer_another_took_is_still_due() {
        let mut m = Model::default();
        for uid in [UID, UID_2] {
            m.update(Action::WorkbookNew { uid: uid.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m.update(Action::SpaceHide { index: None });
        }
        m.update(Action::WorkbookUndo);
        assert_eq!((m.workbooks.offered(), m.workbooks.closing(1)), (None, true));
        assert_eq!((m.due(NOTICE_MS - 1), m.due(NOTICE_MS)), (false, true));
    }

    /// Whatever a client's or the system's step does (a pane moved or dropped into it, a tab
    /// cycled or closed beside it, its tab selected), a closing workspace stays closing, off the
    /// row, and the tab on show before stays.
    #[test]
    fn only_the_users_step_brings_a_closing_workspace_back() {
        let setup = || {
            let mut m = Model::default();
            m.update(Action::WorkbookNew { uid: UID.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m.update(Action::SpaceHide { index: None });
            m.update(Action::WorkbookNew { uid: UID_2.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m
        };
        let of = Owner::Workbook { id: 1 };
        let tab_of_a = |m: &Model| m.tabs.iter().position(|tab| tab.space == of).unwrap_or_default();
        let steps: [fn(&Model, usize) -> Action; 6] = [
            |_, a| Action::MovePane { pane: Some(2), tab: a },
            |_, _| Action::DropPane { source: 1, target: 2, zone: crate::layout::Zone::Right },
            |_, _| Action::DropPane { source: 2, target: 1, zone: crate::layout::Zone::Center },
            |_, _| Action::CycleTab { delta: 1 },
            |_, _| Action::CloseTab { index: None },
            |_, a| Action::SelectTab { index: a },
        ];
        for origin in [Origin::Socket, Origin::System] {
            for step in steps {
                let mut m = setup();
                let on_show = m.tabs[m.active].id;
                let action = step(&m, tab_of_a(&m));
                m.update(action.clone().sent_by(origin));
                assert!(m.workbooks.closing(1), "{origin:?} {action:?}");
                assert!(*m.space() != of && m.shown_spaces().iter().all(|s| s.of != of), "{origin:?} {action:?}");
                let kept = !matches!(action, Action::CloseTab { .. }) && m.tabs.iter().any(|tab| tab.id == on_show);
                assert!(!kept || m.tabs[m.active].id == on_show, "{origin:?} {action:?}");
            }
        }
        // A client's move of a pane into or out of it, or its close of its tab or pane, is refused:
        // the user's pane stays where it was, and what the Undo would bring back is all there.
        let mut m = setup();
        let a = tab_of_a(&m);
        let theirs = [
            Action::MovePane { pane: Some(2), tab: a },
            Action::MovePane { pane: Some(1), tab: m.active },
            Action::DropPane { source: 2, target: 1, zone: crate::layout::Zone::Right },
            Action::CloseTab { index: Some(a) },
            Action::Close { pane: Some(1) },
        ];
        for action in theirs {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(CLOSING), "{action:?}");
            m.update(action.sent_by(Origin::Socket));
        }
        let tab_of = |m: &Model, pane| {
            m.tab_of(pane).and_then(|id| m.tabs.iter().find(|tab| tab.id == id)).map(|t| t.space.clone())
        };
        assert_eq!((tab_of(&m, 1), tab_of(&m, 2)), (Some(of.clone()), Some(Owner::Workbook { id: 2 })));
        // A window the shell adopts beside a pane of it joins the tab on show instead.
        let adopt = Action::Adopt { kind: Kind::Terminal, beside: Some(1), seen: None };
        m.update(adopt.sent_by(Origin::System));
        assert_eq!(tab_of(&m, m.next_id), Some(Owner::Workbook { id: 2 }));
        // Nor does anyone but the user open a pane in it, or another file in its viewer.
        let file = |beside, reuse| Action::OpenFile { path: "/w/a.md".into(), axis: Right, beside, reuse, at: None };
        let opens = [
            Action::Open { kind: Kind::Terminal, axis: Right, beside: Some(1) },
            file(Some(1), false),
            file(Some(1), true),
            Action::ViewerEdit { pane: Some(1) },
        ];
        for origin in [Origin::Socket, Origin::System] {
            for action in &opens {
                assert_eq!(m.refusal(action, origin), Some(CLOSING_OPENS), "{origin:?} {action:?}");
            }
        }
        // Nor moves one in or out (seed 4049: a drop out swaps the target in).
        let moves = [
            Action::DropPane { source: 2, target: 1, zone: crate::layout::Zone::Center },
            Action::MovePane { pane: Some(2), tab: a },
            Action::DropPane { source: 1, target: 2, zone: crate::layout::Zone::Center },
            Action::MovePane { pane: Some(1), tab: m.active },
        ];
        assert!(moves.iter().all(|action| m.refusal(action, Origin::System) == Some(CLOSING_OPENS)));
        let fill = Action::Fill { pane: 1, kind: Kind::Terminal };
        assert_eq!((m.refusal(&fill, Origin::Socket), m.refusal(&fill, Origin::System)), (Some(CLOSING_OPENS), None));
        assert_eq!(m.refusal(&file(Some(1), false), Origin::User), None);
    }

    /// The user's close of the last tab of a temporary workspace whose terminal runs asks, as its
    /// × does; yes closes the workspace with its Undo. Nothing running, a client's or another
    /// tab: the tab closes at once.
    #[test]
    fn closing_the_last_tab_of_a_temporary_workspace_whose_terminal_runs_asks_first() {
        let running = vec![Running { pane: 1, program: Some("cargo".into()), background: false }];
        let ask = |running: &Vec<Running>| Action::CloseTabAsked { index: None, running: running.clone() };
        let setup = || {
            let mut m = Model::default();
            m.update(Action::WorkbookNew { uid: UID.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m
        };
        let mut m = setup();
        m.update(ask(&running));
        assert_eq!((m.mode(), m.confirm.as_ref().and_then(|c| c.close), m.panes.len()), (Mode::Confirm, Some(1), 1));
        m.update(Action::QuitConfirm);
        assert_eq!((names(&m), m.workbooks.offered(), m.panes.len()), (Vec::<&str>::new(), Some(Change::Closed), 1));
        // Undo: back with its tab and its terminal.
        m.update(Action::WorkbookUndo);
        assert_eq!((names(&m), m.space(), m.panes.len()), (vec!["Workspace 2"], &Owner::Workbook { id: 1 }, 1));
        // Nothing running there, or a client's: the tab closes, and its terminal with it.
        for (running, origin) in [(Vec::new(), Origin::User), (running.clone(), Origin::Socket)] {
            let mut m = setup();
            m.update(ask(&running).sent_by(origin));
            assert_eq!((m.confirm.is_none(), m.panes.len()), (true, 0), "{origin:?}");
        }
        // Not its last tab: closes at once.
        let mut m = setup();
        m.update(Action::NewTab);
        m.update(ask(&running));
        assert_eq!((m.confirm.is_none(), m.space_tabs(&Owner::Workbook { id: 1 }).len()), (true, 1));
    }

    /// Each closing workspace keeps its own Undo: a later close takes the bar, and A is still
    /// listed as closing with its Undo, the user's alone, until its own time is up.
    #[test]
    fn each_closing_workspace_keeps_its_own_undo() {
        let mut m = Model::default();
        for uid in [UID, UID_2] {
            m.update(Action::WorkbookNew { uid: uid.into() });
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
            m.update(Action::SpaceHide { index: None });
        }
        let rows = |m: &Model| m.workbooks.closing_rows().into_iter().map(|row| row.name).collect::<Vec<_>>();
        assert_eq!(
            (rows(&m), m.workbooks.notice().map(|n| n.text)),
            (vec!["Workspace 2".to_string(), "Workspace 3".into()], Some("Workspace closed".into()))
        );
        let reopen = Action::WorkbookReopen { workbook: 1 };
        assert_eq!(m.refusal(&reopen, Origin::Socket), Some(USERS_ALONE));
        m.update(reopen.clone().sent_by(Origin::Socket));
        assert!(m.workbooks.closing(1));
        // The user's Undo on A's row: A is back, selected; B's offer stays on the bar.
        m.update(reopen);
        assert_eq!(
            (names(&m), m.space(), rows(&m)),
            (vec!["Workspace 2"], &Owner::Workbook { id: 1 }, vec!["Workspace 3".to_string()])
        );
        assert_eq!(m.workbooks.offered(), Some(Change::Closed));
        // Reopening B takes its offer off the bar too; one not closing is nothing.
        m.update(Action::WorkbookReopen { workbook: 2 });
        assert_eq!((rows(&m), m.workbooks.offered()), (Vec::<String>::new(), None));
        assert_eq!(m.update(Action::WorkbookReopen { workbook: 2 }), vec![]);
    }

    /// A tab of a temporary workspace being closed selected again by the user: it is back on the
    /// row, and its Undo is no longer offered. A client's selection, focus or mark is refused.
    #[test]
    fn a_closing_workspace_whose_tab_is_selected_is_back() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::SpaceHide { index: None });
        let at = m.space_tabs(&Owner::Workbook { id: 1 })[0];
        for action in [Action::SelectTab { index: at }, Action::Focus { pane }, Action::Enter { pane }] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(CLOSING), "{action:?}");
            m.update(action.sent_by(Origin::Socket));
            assert_eq!((names(&m), m.workbooks.offered()), (Vec::<&str>::new(), Some(Change::Closed)));
        }
        m.update(Action::SelectTab { index: at });
        assert_eq!(
            (names(&m), m.workbooks.offered(), m.space()),
            (vec!["Workspace 2"], None, &Owner::Workbook { id: 1 })
        );
    }

    #[test]
    fn a_stage_1_file_reads_as_a_workbook_of_one_tab_and_is_written_as_version_2() {
        let text = r#"{"version": 1, "id": "9f3a61c2d4e5b708", "name": "DRI",
            "tabs": [{"title": "t", "layout": {"leaf": 1}, "panes": [{"id": 1, "kind": {"type": "terminal"}, "cwd": "/code/app"}]}]}"#;
        let book = parse(text, UID).expect("it reads");
        assert_eq!((book.version, book.tabs.len()), (VERSION, 1));
        assert!(write(&book).contains("\"version\": 2"));
        // Every tab must be sound now, not the first alone, and there are not too many.
        let two = text.replace("}]}]}", "}]}, {\"title\": \"x\", \"layout\": {\"leaf\": 9}, \"panes\": []}]}");
        assert_eq!(parse(&two, UID), Err("its layout names a pane it does not list once".into()));
        let tab = r#"{"title": "t", "layout": {"leaf": 1}, "panes": [{"id": 1, "kind": {"type": "terminal"}}]}"#;
        let many =
            format!(r#"{{"version": 2, "id": "{UID}", "name": "x", "tabs": [{}]}}"#, vec![tab; MAX_TABS + 1].join(","));
        assert_eq!(parse(&many, UID), Err("it has too many tabs".into()));
    }

    /// A workspace's default worktree is in its file; an older file, or one that could be no
    /// folder, reads as none.
    #[test]
    fn a_default_worktree_reads_back_and_an_older_file_has_none() {
        let text = format!(r#"{{"version": 2, "id": "{UID}", "name": "fix", "tabs": []}}"#);
        assert_eq!(parse(&text, UID).map(|book| book.worktree), Ok(None));
        let book = Workbook { worktree: Some("/code/app-2".into()), ..parse(&text, UID).expect("it reads") };
        assert_eq!(parse(&write(&book), UID).map(|read| read.worktree), Ok(Some("/code/app-2".into())));
        for wrong in ["relative", "/a\u{7}b"] {
            let text = text.replace("\"tabs\"", &format!("\"worktree\": {}, \"tabs\"", serde_json::json!(wrong)));
            assert_eq!(parse(&text, UID).map(|book| book.worktree), Ok(None), "{wrong:?}");
        }
    }

    fn history(lines: &[&str], command: Option<&str>) -> History {
        History {
            lines: lines.iter().map(|line| line.to_string()).collect(),
            command: command.map(String::from),
            saved: 0,
        }
    }

    #[test]
    fn saved_text_is_plain_and_capped_and_a_command_is_one_line_or_none() {
        // Escape sequences, controls and characters that draw nothing go; a tab is a space.
        let dirty =
            history(&["\x1b[31mred\x1b[0m\tok", "\x1b]0;title\x07after", "a\u{202e}b\u{7}c\x1b]8;;u\x1b\\link"], None);
        assert_eq!(dirty.kept(500).lines, ["red ok", "after", "abclink"]);
        // A line break inside a line is two lines; the last `most` lines are kept.
        let many = history(&["1\n2\r3", "4"], None);
        assert_eq!(many.kept(2).lines, ["3", "4"]);
        assert_eq!(many.kept(0).lines, Vec::<String>::new());
        assert_eq!(many.kept(usize::MAX).lines.len(), 4);
        // Lines are cut, and the oldest go past the byte cap.
        let long = "x".repeat(5000);
        let kept = history(&vec![long.as_str(); 200], None).kept(MAX_HISTORY_LINES);
        assert!(kept.lines.iter().all(|line| line.len() == MAX_LINE) && kept.bytes() <= MAX_HISTORY_BYTES);
        // A command of two lines, of controls, too long or blank is not kept; one line is, trimmed.
        for wrong in ["make\nrm -rf ~", "ls\x1b[2J", "a\u{202e}b", " ", &"y".repeat(MAX_COMMAND + 1)] {
            assert_eq!(history(&[], Some(wrong)).kept(500).command, None, "{wrong:?}");
        }
        assert_eq!(history(&[], Some(" npm run dev ")).kept(500).command.as_deref(), Some("npm run dev"));
    }

    #[test]
    fn a_terminal_saves_what_it_opened_with_once_and_a_block_only_for_a_run_the_user_typed_in() {
        const AT: u64 = 1_763_042_520_000; // 2025-11-13 14:02 UTC
        let opened = History { saved: AT, ..history(&["$ make", "built"], None) };
        let shown = "── saved 2025-11-13 14:02 ──";
        let view = format!("$ make\nbuilt\n{shown}\nLast login: Sat\n$");
        let ran = format!("{view} ls\nfile\n$");
        let new = |lines: &[&str]| History { saved: AT + 60_000, ..history(lines, None) };
        let block = ["$ make", "built", shown, "Last login: Sat", "$ ls", "file", "$"];
        // Name, opened with, text now, typed, lines kept: what is saved.
        type Case<'a> = (&'a str, Option<&'a History>, String, bool, usize, History);
        let cases: Vec<Case> = vec![
            ("no typing: unchanged", Some(&opened), view.clone(), false, 500, opened.clone()),
            (
                "typed, nothing new below: unchanged",
                Some(&opened),
                format!("$ make\nbuilt\n{shown}\n \n"),
                true,
                500,
                opened.clone(),
            ),
            ("typed: one block, one divider", Some(&opened), ran.clone(), true, 500, new(&block)),
            ("over the cap: oldest go", Some(&opened), ran.clone(), true, 3, new(&block[4..])),
            ("the oldest scrolled out: found above", Some(&opened), ran[7..].to_string(), true, 500, new(&block)),
            ("0 keeps nothing", Some(&opened), ran.clone(), true, 0, new(&[])),
            ("fresh, no typing: nothing", None, "Last login: Sat\n$".into(), false, 500, new(&[])),
            ("fresh, typed: all of it", None, "$ ls\nfile".into(), true, 500, new(&["$ ls", "file"])),
            // Printed text like a divider is output, not where the view ends.
            (
                "a divider printed below is output",
                Some(&opened),
                format!("{view} echo\n{shown}\n$"),
                true,
                500,
                new(&["$ make", "built", shown, "Last login: Sat", "$ echo", shown, "$"]),
            ),
            // After a `clear` the view is gone: a divider printed near the top is output too.
            (
                "cleared, then a divider printed",
                Some(&opened),
                format!("$ printf\n{shown}\n$"),
                true,
                500,
                new(&["$ make", "built", shown, "$ printf", shown, "$"]),
            ),
            ("empty text", Some(&opened), String::new(), true, 500, opened.clone()),
        ];
        for (name, opened, text, typed, most, want) in cases {
            assert_eq!(next_history(opened, 0, &text, typed, AT + 60_000, most), want, "{name}");
        }
        // Restarted three times, typing nothing: the same history each time.
        let mut kept = next_history(Some(&opened), 0, &ran, true, AT + 60_000, 500);
        for _ in 0..3 {
            let text = format!("{}\n{}\nLast login: Sun\n$", kept.lines.join("\n"), divider(&kept, 0, true));
            assert_eq!(next_history(Some(&kept), 0, &text, false, AT + 120_000, 500), kept);
            kept = next_history(Some(&kept), 0, &text, false, AT + 120_000, 500);
        }
    }

    #[test]
    fn the_view_shows_the_lines_and_a_divider_naming_the_command_and_holds_no_escape_of_the_file() {
        let saved = History { saved: 1_763_042_520_000, ..history(&["$ make", "\x1b[2Jbuilt"], Some("npm run dev")) };
        let view = String::from_utf8(history_view(&saved, 3600)).unwrap();
        assert_eq!(
            view,
            "\x1b[90m$ make\x1b[0m\r\n\x1b[90mbuilt\x1b[0m\r\n\
             \x1b[90m── saved 2025-11-13 15:02 · on the prompt, ↵ runs: npm run dev ──\x1b[0m\r\n"
        );
        // Only its own colour codes: nothing that clears, moves or titles.
        assert!(!view.replace("\x1b[90m", "").replace("\x1b[0m", "").contains('\x1b'));
        assert_eq!(
            (local_minute(0, 0), local_minute(951_782_400_000, 0), local_minute(0, -3600)),
            ("1970-01-01 00:00".into(), "2000-02-29 00:00".into(), "1969-12-31 23:00".into())
        );
    }

    #[test]
    fn a_terminals_history_is_saved_with_its_pane_and_shown_when_it_opens_and_only_counted_in_the_state() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::Open { kind: slack(7), axis: Right, beside: None });
        // Slack's pane has no history, whatever the shell sends.
        let histories =
            vec![(1, history(&["secret-token-1", "$ "], Some("sleep 293"))), (2, history(&["x"], Some("y")))];
        m.update(Action::WorkbookSave { uid: UID.into(), cwds: vec![(1, "/code/app".into())], histories });
        m.update(Action::MarkCancel);
        let text = write(&m.workbooks.list[0]);
        assert!(text.contains("secret-token-1") && text.contains("sleep 293") && !text.contains("\"y\""), "{text}");
        let rows = serde_json::to_string(&m.workbook_rows()).unwrap();
        assert!(!rows.contains("secret") && !rows.contains("sleep"), "{rows}");
        let pane = &m.workbook_rows()[0].panes[0];
        assert_eq!((pane.lines, pane.has_command), (2, true));
        assert!(rows.contains("\"lines\":2,\"has_command\":true"), "{rows}");
        // Opened again, its terminal starts, then shows the history; nothing is typed by the core.
        m.update(Action::CloseTab { index: None });
        let effects = m.update(Action::WorkbookOpen { workbook: 1, tab: None, home: None });
        let shown = history(&["secret-token-1", "$ "], Some("sleep 293"));
        assert_eq!(
            (&effects[0], effects.last()),
            (&Effect::Opened(3), Some(&Effect::History { pane: 3, history: shown }))
        );
        assert!(!serde_json::to_string(&m).unwrap().contains("secret"));
        // A setting of 0 lines: the shell sends none, and nothing is kept.
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::WorkbookSave { uid: UID.into(), cwds: vec![], histories: vec![] });
        assert!(!write(&m.workbooks.list[0]).contains("history"));
    }

    #[test]
    fn a_history_in_a_stage_1_file_is_dropped_and_one_from_another_program_is_cleaned() {
        let file = |version: u32| {
            format!(
                r#"{{"version": {version}, "id": "{UID}", "name": "x", "tabs": [{{"title": "t", "layout": {{"leaf": 1}},
                "panes": [{{"id": 1, "kind": {{"type": "terminal"}}, "history": {{"lines": ["\u001b[2Jhi"], "command": "rm -rf ~\nls"}}}}]}}]}}"#
            )
        };
        let old = parse(&file(1), UID).expect("it reads");
        assert_eq!(history_of(&old.tabs[0].panes[0]), None);
        let new = parse(&file(2), UID).expect("it reads");
        assert_eq!(history_of(&new.tabs[0].panes[0]), Some(history(&["hi"], None)));
        assert!(!write(&new).contains("rm -rf"));
    }

    #[test]
    fn a_workbook_keeps_so_much_history_in_all_and_later_terminals_keep_none() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        for _ in 0..19 {
            m.update(Action::Split { axis: Down, kind: Kind::Terminal });
        }
        let line = "z".repeat(MAX_LINE);
        let full = history(&vec![line.as_str(); 64], None);
        let histories = (1..=20).map(|pane| (pane, full.clone())).collect();
        m.update(Action::WorkbookSave { uid: UID.into(), cwds: vec![], histories });
        let lines: Vec<usize> = m.workbook_rows()[0].panes.iter().map(|pane| pane.lines).collect();
        let kept: usize = m.workbooks.list[0].tabs[0].panes.iter().filter_map(history_of).map(|h| h.bytes()).sum();
        assert!(kept <= MAX_BOOK_HISTORY && lines[0] == 64 && lines[19] == 0, "{lines:?}");
    }

    #[test]
    fn the_row_says_a_workbook_holds_history_and_the_save_says_how_much() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let histories = vec![(1, history(&["a", "export API_TOKEN=s3cr3t", "b"], Some("psql postgres://u:pw@db")))];
        m.update(Action::WorkbookSave { uid: UID.into(), cwds: vec![], histories });
        assert_eq!(
            m.workbook_saved_note().as_deref(),
            Some("Saved \"Workspace 2\": 1 tab, 3 lines of history, 0 commands")
        );
        assert_eq!(m.workbook_rows()[0].summary, "1 terminal · history");
        // The secret is hidden in the line, and a command holding one is not kept at all.
        let text = write(&m.workbooks.list[0]);
        assert!(text.contains("API_TOKEN=[hidden]") && !text.contains("s3cr3t") && !text.contains("psql"), "{text}");
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::WorkbookSave {
            uid: UID.into(),
            cwds: vec![],
            histories: vec![(1, history(&[], Some("k9s")))],
        });
        assert_eq!(
            m.workbook_saved_note().as_deref(),
            Some("Saved \"Workspace 2\": 1 tab, 0 lines of history, 1 command")
        );
    }

    #[test]
    fn save_all_refuses_rather_than_leave_a_tab_out_and_no_save_writes_a_file_too_large_to_read() {
        let mut m = Model::default();
        for _ in 0..=MAX_TABS {
            m.update(Action::NewTab);
            m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        }
        let refused = Some(format!("{} tabs in this space; a workspace keeps {MAX_TABS} at most", MAX_TABS + 1));
        assert_eq!(m.workbook_save_all_refusal(), refused);
        m.update(Action::WorkbookSaveAll { uid: UID.into(), cwds: vec![], histories: Vec::new() });
        assert_eq!(names(&m), ["Workspace 2"], "the one the tabs are in, and no other");
        // Long directories in many panes: the file would pass the reader's cap. Not saved.
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        for _ in 0..39 {
            m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        }
        let dir = format!("/{}", "d".repeat(1000));
        let cwds: Vec<(PaneId, String)> = (1..=40).map(|pane| (pane, dir.clone())).collect();
        m.update(Action::WorkbookSave { uid: UID.into(), cwds: cwds.clone(), histories: Vec::new() });
        let first = write(&m.workbooks.list[0]).len();
        assert!(first < MAX_FILE_BYTES, "{first}");
        // Added again and again under the cap, then refused with the reason.
        let mut added = 1;
        while m.workbook_add_refusal(1).is_none() && added < MAX_TABS {
            m.update(Action::NewTab);
            for pane in 0..40 {
                let kind = Kind::Terminal;
                if pane == 0 {
                    m.update(Action::Open { kind, axis: Right, beside: None });
                } else {
                    m.update(Action::Split { axis: Right, kind });
                }
            }
            let ids: Vec<PaneId> = m.layout.as_ref().map(Node::leaves).unwrap_or_default();
            let cwds: Vec<(PaneId, String)> = ids.iter().map(|id| (*id, dir.clone())).collect();
            m.update(Action::WorkbookAddTab { workbook: 1, cwds, histories: Vec::new() });
            added += 1;
        }
        // With room for history, the tab cap comes first: the file still reads back.
        assert_eq!(m.workbooks.list[0].tabs.len(), MAX_TABS);
        assert!(write(&m.workbooks.list[0]).len() <= MAX_FILE_BYTES);
    }
}
