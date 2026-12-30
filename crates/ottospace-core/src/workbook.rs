//! Workbooks (the user reads "workspace"): named spaces of the top row, made by +, a Repos click,
//! a task or the new-task box. Each closes when emptied, with an Undo; `layout.json` alone keeps
//! the ones open at quit (`layout_file`). Terminal history kept there is cleaned here (`History`).

use serde::{Deserialize, Serialize};

use crate::edit::{Edit, Field};
use crate::layout::Node;
use crate::marks::{self, Extra, MAX_NAME, MarkInput, PaneRecord, RecordKind, TabRecord};
use crate::model::{Action, Effect, Model, Origin, Owner, PaneId, Space};
use crate::notice::{self, Notice};
use crate::tasks::{NOTICE_MS, TaskId};

pub type WorkbookId = u32;

/// Why a client's workbook action does nothing: they are the user's.
pub const USERS_ALONE: &str = "only the user makes, opens or renames a workspace, or undoes its close";
/// Why a client's step that would put a closing workspace back on the row is refused.
pub const CLOSING: &str = "that workspace is closing: only the user's Undo brings it back";
/// Why a step not the user's that would open a pane in a closing workspace is refused.
pub const CLOSING_OPENS: &str = "that workspace is closing: nothing opens in it";

/// The lines of a terminal's history `layout.json` keeps by default (`workbook_scrollback_lines`), and at most.
pub const HISTORY_LINES: usize = 500;
pub const MAX_HISTORY_LINES: usize = 2000;
/// The longest line kept, in characters, and the most bytes of one terminal's lines.
const MAX_LINE: usize = 1000;
const MAX_HISTORY_BYTES: usize = 64 * 1024;
/// The most bytes of history `layout.json` keeps, its terminals together: the file stays small.
pub const MAX_BOOK_HISTORY: usize = 1024 * 1024;
/// The longest command kept, in characters. A longer one is not kept: cut, it would run something else.
pub const MAX_COMMAND: usize = 1024;

/// What a terminal showed when the layout was saved, and the program it ran then: kept in its
/// pane's record as `history`. Untrusted when read (another program may have written the
/// file): cleaned when kept, and again whenever it is used. Never in the state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default)]
    pub lines: Vec<String>,
    /// The command line of the program in front, e.g. "npm run dev". Typed on the prompt when
    /// the terminal opens again, never run: the user presses ↵.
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
    /// As the layout keeps it: the last `most` lines (at most `MAX_HISTORY_LINES`), each plain,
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

#[derive(Clone, Debug, PartialEq)]
pub struct Workbook {
    /// This run's name for it.
    pub id: WorkbookId,
    /// Its name in `layout.json`: 16 hex digits, made up by the shell.
    pub uid: String,
    pub name: String,
    /// The task it is bound to: started in it by the user's ↵, the workspace is that task's
    /// space until the task is dismissed or gone. One workspace a task.
    pub task: Option<TaskId>,
    /// Its default worktree: a repository's checkout (its own folder counts) where its new
    /// terminals and tasks start. Set by the user's Repos click; `None`: none.
    pub worktree: Option<String>,
    /// Its place among the workspaces once the user dragged one on the top row (`Workbooks::renumber`).
    pub order: Option<u32>,
    /// Closed by the user: off the list, its space hidden, until this time (ms) its Undo is
    /// offered for. Then its tabs close and it goes; × on the offer ends it at once.
    pub closing: Option<u64>,
}

/// True if `uid` may name a workbook: exactly 16 lowercase hex digits. e.g. "9f3a61c2d4e5b708".
pub(crate) fn valid_uid(uid: &str) -> bool {
    uid.len() == 16 && uid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Workbook {
    fn new(uid: String, name: String) -> Self {
        Workbook { id: 0, uid, name, task: None, worktree: None, order: None, closing: None }
    }
}

/// What the toast offers to take back: a workspace closed, which goes when the offer ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Closed,
}

/// The last workspace closed, while its Undo is offered.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    id: WorkbookId,
    until: u64,
}

/// A workbook as the state shows it. No directory: the state names none.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkbookRow {
    pub id: WorkbookId,
    pub name: String,
    /// Its space is on the top row.
    pub open: bool,
    /// The task it is bound to: its space on the top row is that task's.
    pub task: Option<TaskId>,
}

/// A closing workspace, as the state lists it with its Undo.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClosingRow {
    pub id: WorkbookId,
    pub name: String,
}

/// The workbooks, by name until the user drags one: then in the user's order
/// (`Workbook::order`), a new one last.
#[derive(Debug, Default)]
pub struct Workbooks {
    pub list: Vec<Workbook>,
    next: WorkbookId,
    offer: Option<Offer>,
}

impl Workbooks {
    pub fn get(&self, id: WorkbookId) -> Option<&Workbook> {
        self.list.iter().find(|book| book.id == id)
    }

    fn get_mut(&mut self, id: WorkbookId) -> Option<&mut Workbook> {
        self.list.iter_mut().find(|book| book.id == id)
    }

    /// `name`, or `name 2`, `name 3`: no two workbooks share a name.
    fn unique_name(&self, name: &str, but: Option<WorkbookId>) -> String {
        let taken = |name: &str| self.list.iter().any(|book| Some(book.id) != but && book.name == name);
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
        // One with no place (new) takes the next, after the others.
        for at in 0..self.list.len() {
            if self.list[at].order.is_none() {
                let next = self.list.iter().filter_map(|book| book.order).max().map_or(0, |last| last + 1);
                self.list[at].order = Some(next);
            }
        }
    }

    /// The order as it is now becomes the user's: each place numbered.
    pub(crate) fn renumber(&mut self) {
        (0..).zip(&mut self.list).for_each(|(at, book)| book.order = Some(at));
    }

    /// The list as a restart read it: `row`, the row's workspaces with their kept places. By
    /// those places if any (#787: even one by name), else in the row's order, the user's if not
    /// by name. The row is laid out in the list's order (`settle_space_order`).
    pub(crate) fn arrange(&mut self, row: &[(WorkbookId, Option<u32>)]) {
        let by_name: Vec<WorkbookId> = self.list.iter().map(|book| book.id).collect();
        let at = |id: WorkbookId| row.iter().position(|(other, _)| *other == id);
        let kept = |id: WorkbookId| at(id).and_then(|at| row[at].1);
        if row.iter().any(|(_, order)| order.is_some()) {
            self.list.sort_by_key(|book| (kept(book.id).unwrap_or(u32::MAX), at(book.id)));
            return self.renumber();
        }
        self.list.sort_by_key(|book| at(book.id));
        if self.list.iter().map(|book| book.id).ne(by_name) {
            self.renumber();
        }
    }

    /// Takes workbook `id` off the list.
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

    /// Binds a workbook to a task, or (`None`) unbinds it. A closing one is bound to none: it
    /// goes when its Undo runs out.
    pub(crate) fn bind(&mut self, id: WorkbookId, task: Option<TaskId>) {
        if let Some(book) = self.get_mut(id).filter(|book| task.is_none() || book.closing.is_none()) {
            book.task = task;
        }
    }

    /// Sets a workbook's default worktree, or (`None`) clears it.
    pub(crate) fn set_worktree(&mut self, id: WorkbookId, worktree: Option<String>) {
        if let Some(book) = self.get_mut(id) {
            book.worktree = worktree.filter(|path| crate::tasks::folder_fits(path));
        }
    }

    /// Whether workbook `id` is one the user closed, its Undo still offered.
    pub fn closing(&self, id: WorkbookId) -> bool {
        self.get(id).is_some_and(|book| book.closing.is_some())
    }

    /// The workbooks listed: all but those closing.
    pub fn listed(&self) -> impl Iterator<Item = &Workbook> {
        self.list.iter().filter(|book| book.closing.is_none())
    }

    /// The workspaces the user closed that have not closed for good yet, in the list's order.
    pub fn closing_rows(&self) -> Vec<ClosingRow> {
        let closing = self.list.iter().filter(|book| book.closing.is_some());
        closing.map(|book| ClosingRow { id: book.id, name: book.name.clone() }).collect()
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

    /// Whether a uid is a listed workbook's.
    fn holds(&self, uid: &str) -> bool {
        self.list.iter().any(|book| book.uid == uid)
    }

    /// The change the toast offers to take back, while it offers.
    pub fn offered(&self) -> Option<Change> {
        self.offer.as_ref().map(|_| Change::Closed)
    }

    /// The offer as the toast says it: nothing on the row moves.
    pub fn notice(&self) -> Option<Notice> {
        self.offer.as_ref()?;
        Some(Notice { kind: notice::Kind::Undo, text: "Workspace closed".into() })
    }

    /// When the offer ends (ms since 1970).
    pub(crate) fn offer_until(&self) -> Option<u64> {
        self.offer.as_ref().map(|offer| offer.until)
    }

    /// × on the bar: the closed workspace it says goes now, as when its time is up.
    pub(crate) fn dismiss(&mut self, text: &str) {
        if self.notice().is_some_and(|said| said.text == text)
            && let Some(book) = self.offer.take().and_then(|offer| self.get_mut(offer.id))
        {
            book.closing = book.closing.map(|_| 0);
        }
    }

    /// True if the offer's time is up at `now`, or a closed workspace's (its offer may have been
    /// taken by another since).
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
}

impl Model {
    /// The workbooks as the state lists them.
    pub fn workbook_rows(&self) -> Vec<WorkbookRow> {
        let row = |book: &Workbook| {
            let of = self.workbooks.space_of(&Owner::Workbook { id: book.id });
            let open = self.spaces.iter().any(|space| space.of == of && !space.hidden);
            WorkbookRow { id: book.id, name: book.name.clone(), open, task: book.task }
        };
        self.workbooks.listed().map(row).collect()
    }

    /// The tab at `index` as a record of no task, whatever is in it: what the
    /// layout file keeps of a tab. No window title, no keys a waiting pane kept from its file.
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
        // Tabs kept behind a pane's shown one too, and the stacks that say so.
        let stacks: Vec<Vec<u32>> = leaves.iter().filter_map(|id| Some(self.stack_shown(*id)?.tabs.clone())).collect();
        let held = self.with_stacked(leaves);
        let mut panes: Vec<PaneRecord> = held.iter().filter_map(|id| self.pane(*id)).map(record).collect();
        // A saved pane is a new record: no keys a waiting one kept from its file (a URL, say). A
        // web page's address alone is kept, checked (`PaneRecord::web`), on disk only.
        for pane in &mut panes {
            let (web, profile) = match self.pane(pane.id).map(|open| &open.kind) {
                Some(crate::model::Kind::Web { url, profile }) => (crate::model::web::page_url(url), profile.clone()),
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

    /// The lowest "Workspace n" from 2 that no workbook has: "Workspace" is the one an older
    /// layout's first space became.
    fn free_name(&self) -> String {
        let names: Vec<&str> = self.workbooks.list.iter().map(|book| book.name.as_str()).collect();
        let taken = |n: &u32| names.contains(&format!("Workspace {n}").as_str());
        format!("Workspace {}", (2..).find(|n| !taken(n)).unwrap_or(2))
    }

    /// A workspace for tabs that may not be Home's: named `name` (a folder's, "Workspace" for an
    /// older layout's first space), numbered if another has it, else as + names one. Its uid is
    /// made from the clock and a count: no other workbook's.
    pub(crate) fn stray_workspace(&mut self, name: Option<String>) -> Owner {
        let name = name.map(|name| marks::clean(&name)).filter(|name| !name.is_empty());
        let name = name.map_or_else(|| self.free_name(), |name| self.workbooks.unique_name(&name, None));
        let uid = (0u64..).map(|n| format!("{:012x}{:04x}", self.now & 0xffff_ffff_ffff, n & 0xffff));
        let uid = uid.take(0x1_0000).find(|uid| !self.workbooks.holds(uid)).unwrap_or_default();
        let id = self.workbooks.add(Workbook::new(uid, name));
        Owner::Workbook { id }
    }

    /// +: a new workbook, its space after the selected one with one empty tab, selected.
    /// Nothing of the tab on show is taken.
    pub(crate) fn workbook_make(&mut self, uid: String, effects: &mut Vec<Effect>) -> bool {
        if !valid_uid(&uid) || self.workbooks.holds(&uid) {
            return false;
        }
        let id = self.workbooks.add(Workbook::new(uid, self.free_name()));
        let after = self.spaces.iter().position(|space| space.of == *self.space());
        let space = Space::new(Owner::Workbook { id });
        self.spaces.insert(after.map_or(self.spaces.len(), |at| at + 1), space);
        self.list = None;
        self.open_space(Owner::Workbook { id }, effects);
        true
    }

    /// Opens a workbook's space (its task's while bound to one), selected.
    pub(crate) fn workbook_open(&mut self, id: WorkbookId, effects: &mut Vec<Effect>) {
        if self.workbooks.get(id).is_none_or(|book| book.closing.is_some()) {
            return;
        }
        self.list = None;
        self.open_space(self.workbooks.space_of(&Owner::Workbook { id }), effects);
    }

    /// Starts typing a workbook's name, all selected.
    pub(crate) fn workbook_edit(&mut self, id: WorkbookId) {
        let may = |book: &&Workbook| book.closing.is_none() && self.mark_input_may_start();
        let Some(book) = self.workbooks.get(id).filter(may) else { return };
        let mut text = Field::new(&book.name, MAX_NAME);
        text.apply(Edit::SelectAll);
        self.mark_input = Some(MarkInput::Workbook { workbook: id, text });
    }

    /// Keeps a typed name, unless it is empty once cleaned. The tab that opened under its old
    /// name takes the new one.
    pub(crate) fn workbook_rename(&mut self, id: WorkbookId, name: &str) {
        let name = marks::clean(name);
        if name.is_empty() {
            return;
        }
        let name = self.workbooks.unique_name(&name, Some(id));
        let Some(book) = self.workbooks.get_mut(id) else { return };
        let was = std::mem::replace(&mut book.name, name.clone());
        self.workbooks.sort();
        let of = Owner::Workbook { id };
        if let Some(open) = self.tabs.iter_mut().find(|open| open.space == of && open.auto_title() == was) {
            open.set_auto(name);
        }
    }

    /// Takes the last close back.
    pub(crate) fn workbook_undo(&mut self, effects: &mut Vec<Effect>) {
        if let Some(offer) = self.workbooks.offer.take() {
            self.workbook_reopen(offer.id, effects);
        }
    }

    /// A closing workspace back on the row, selected, as it was; the bar's offer of it goes.
    pub(crate) fn workbook_reopen(&mut self, id: WorkbookId, effects: &mut Vec<Effect>) {
        let Some(book) = self.workbooks.get_mut(id).filter(|book| book.closing.is_some()) else { return };
        book.closing = None;
        if self.workbooks.offer.as_ref().is_some_and(|offer| offer.id == id) {
            self.workbooks.offer = None;
        }
        self.open_space(Owner::Workbook { id }, effects);
    }

    /// The user closed workspace `id`: off the list, its space hidden, its tabs kept until the
    /// Undo offered for a few seconds runs out (`settle_closing`). One bound to a task is not.
    fn workbook_close(&mut self, id: WorkbookId) {
        let until = self.now.saturating_add(NOTICE_MS);
        let open = |book: &&mut Workbook| book.closing.is_none() && book.task.is_none();
        let Some(book) = self.workbooks.get_mut(id).filter(open) else { return };
        book.closing = Some(until);
        self.workbooks.offer = Some(Offer { id, until });
        if matches!(&self.mark_input, Some(MarkInput::Workbook { workbook, .. }) if *workbook == id) {
            self.mark_input = None;
        }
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

    /// Whether the user's step taking workspace `id` off the row would close it: on the row, of no task.
    pub(crate) fn closable(&self, id: WorkbookId) -> bool {
        self.workbooks.get(id).is_some_and(|book| book.closing.is_none() && book.task.is_none()) && self.on_row(id)
    }

    /// A workspace read back from `layout.json`: named `name` (none: an older build's kept one,
    /// named as + names one), uid `uid`. None if `uid` is no id or is taken.
    pub(crate) fn restored_workspace(&mut self, uid: &str, name: Option<&str>) -> Option<WorkbookId> {
        if !valid_uid(uid) || self.workbooks.holds(uid) {
            return None;
        }
        let name = name.map(marks::clean).filter(|name| !name.is_empty()).unwrap_or_else(|| self.free_name());
        Some(self.workbooks.add(Workbook::new(uid.into(), name)))
    }

    /// The workspaces on the row before a step: the user's step that takes one off (×, its last
    /// tab closed or moved away) closes it.
    pub(crate) fn workspaces_shown(&self) -> Vec<WorkbookId> {
        self.workbooks.listed().map(|book| book.id).filter(|id| self.on_row(*id)).collect()
    }

    /// After every step: a workspace of `before` the user's step took off the row closes. One closing that is on the row again (a tab of it selected) is back; one whose
    /// time is up at a `tick` goes, and its tabs close. One left with no tab goes.
    pub(crate) fn settle_closing(
        &mut self,
        user: bool,
        tick: bool,
        (before, on_show): (&[WorkbookId], Option<u32>),
        effects: &mut Vec<Effect>,
    ) {
        for id in before.iter().copied().filter(|_| user) {
            if !self.on_row(id) {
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
                if self.workbooks.offer.as_ref().is_some_and(|offer| offer.id == id) {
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
        self.drop_stranded();
    }

    /// One left with no tab by another's step (a client's close_tab of its last, its task
    /// dismissed after a system's close of its tab) goes: nothing could show it again.
    pub(crate) fn drop_stranded(&mut self) {
        let tabs = &self.tabs;
        let stranded = |book: &Workbook| {
            book.closing.is_none()
                && book.task.is_none()
                && !tabs.iter().any(|t| t.space == Owner::Workbook { id: book.id })
        };
        let gone: Vec<WorkbookId> =
            self.workbooks.list.iter().filter(|book| stranded(book)).map(|book| book.id).collect();
        self.workbooks.list.retain(|book| !gone.contains(&book.id));
        if matches!(&self.mark_input, Some(MarkInput::Workbook { workbook, .. }) if gone.contains(workbook)) {
            self.mark_input = None;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Axis::Right;
    use crate::model::{Kind, Mode, Running};

    const UID: &str = "9f3a61c2d4e5b708";
    const UID_2: &str = "1b7c0e9a55d2f346";

    /// An empty workspace, named or not, closes once left; not one that holds a terminal, whose name is being
    /// typed, or never yet on show (a client's, about to be filled). Nor is one on show.
    #[test]
    fn an_empty_workspace_closes_once_left() {
        let tick = |m: &mut Model| {
            assert!(m.due(m.now) || m.spent_spaces().is_empty(), "the shell looks at once");
            m.update(Action::Tick { now: m.now }.sent_by(Origin::System));
        };
        let home = Action::SpaceOpen { space: Owner::Home };
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        let id = m.workbooks.list[0].id;
        m.workbooks.list[0].name = "Budget".into();
        tick(&mut m);
        assert_eq!(names(&m), ["Budget"], "on show");
        m.update(home.clone());
        m.mark_input = Some(MarkInput::Workbook { workbook: id, text: Field::default() });
        assert_eq!(m.spent_spaces(), [], "its name is being typed");
        m.mark_input = None;
        tick(&mut m);
        assert!(names(&m).is_empty() && m.space_tabs(&Owner::Workbook { id }).is_empty());
        assert_eq!(m.workbooks.notice(), None, "nothing is said");
        // A terminal in it.
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        m.update(home);
        tick(&mut m);
        assert_eq!(names(&m).len(), 1);
        // One not seen yet.
        let book = m.workbooks.add(Workbook::new(UID_2.into(), "Later".into()));
        let of = Owner::Workbook { id: book };
        m.spaces.push(crate::model::Space::new(of.clone()));
        assert_eq!(m.spent_spaces(), []);
        m.spaces.iter_mut().filter(|space| space.of == of).for_each(|space| space.seen = true);
        assert_eq!(m.spent_spaces(), [of.clone()]);
        // A window on its way there, and a question on show: it waits.
        let (axis, tab_of) = (Right, Some(of.clone()));
        m.new_window =
            Some(crate::model::NewWindowWait { app: "Notes".into(), since: 0, axis, tab_of, tab: 0, beside: None });
        assert_eq!(m.spent_spaces(), []);
        m.new_window = None;
        m.confirm = Some(crate::model::Confirm::default());
        assert_eq!(m.spent_spaces(), []);
        m.confirm = None;
        // Bound to a task: with it, once done.
        let task = m.tasks.add("plan".into(), 3, crate::tasks::State::NeedsYou);
        m.workbooks.bind(book, Some(task));
        m.spaces.iter_mut().filter(|space| space.of == of).for_each(|space| space.of = Owner::Task { id: task });
        assert_eq!(m.spent_spaces(), []);
        m.tasks.set_state(task, crate::tasks::State::Done);
        assert_eq!(m.spent_spaces(), [Owner::Task { id: task }]);
        m.close_spent_spaces(&mut Vec::new());
        assert_eq!(m.workbooks.bound_to(task), None);
    }

    fn names(m: &Model) -> Vec<&str> {
        m.workbooks.listed().map(|book| book.name.as_str()).collect()
    }

    /// The name typed in its item: ↵ keeps it, and its tab opened under the old name takes it.
    #[test]
    fn typing_a_name_renames_it_and_its_open_tab_and_no_two_share_a_name() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookEdit { workbook: 1 });
        m.update(Action::FieldEdit { edit: Edit::Insert("Maestro DRI".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!((names(&m), m.tabs[m.active].title.as_str()), (vec!["Maestro DRI"], "Maestro DRI"));
        // A second workspace given the same name is numbered.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::WorkbookEdit { workbook: 2 });
        m.update(Action::FieldEdit { edit: Edit::Insert("Maestro DRI".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(names(&m), ["Maestro DRI", "Maestro DRI 2"]);
        // Esc keeps the name it had; an empty name too.
        m.update(Action::WorkbookEdit { workbook: 2 });
        m.update(Action::FieldEdit { edit: Edit::Insert("x".into()) });
        m.update(Action::MarkCancel);
        m.update(Action::WorkbookEdit { workbook: 2 });
        m.update(Action::FieldEdit { edit: Edit::Insert(" ".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(names(&m), ["Maestro DRI", "Maestro DRI 2"]);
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
        // Renamed: its empty tab, opened under its name, takes the new one.
        for (name, listed) in [("dri", ["dri", "Workspace 2"]), ("Workspace 3", ["Workspace 2", "Workspace 3"])] {
            m.update(Action::WorkbookEdit { workbook: 2 });
            m.update(Action::FieldEdit { edit: Edit::Insert(name.into()) });
            m.update(Action::MarkSubmit);
            assert_eq!((m.tabs[m.active].title.as_str(), names(&m)), (name, listed.to_vec()));
        }
        // Again, from the new one: another, after it on the row. Nothing is offered back.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        assert_eq!((space(&m), m.workbooks.offered()), ((Owner::Workbook { id: 3 }, true, 1), None));
        assert_eq!((names(&m), m.mark_input.is_none()), (vec!["Workspace 2", "Workspace 3", "Workspace 4"], true));
        let row: Vec<String> = m.spaces().iter().map(|space| m.space_title(&space.of)).collect();
        assert_eq!(row, ["Welcome", "Workspace 2", "Workspace 3", "Workspace 4"]);
        // No tab was taken: the first workspace's is as it was.
        m.update(Action::SpaceSelect { index: 0 });
        assert_eq!((m.tabs[0].id, m.layout.clone(), m.panes.clone()), before);
        // A uid used again, or one that is no id: nothing.
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookNew { uid: "../x".into() });
        assert_eq!(names(&m), ["Workspace 2", "Workspace 3", "Workspace 4"]);
    }

    #[test]
    fn only_the_user_makes_opens_or_renames() {
        for origin in [Origin::Socket, Origin::System] {
            let mut m = Model::default();
            m.update(Action::WorkbookNew { uid: UID.into() });
            m.update(Action::WorkbookEdit { workbook: 1 });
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
            m.update(Action::MarkCancel);
            let own = [
                Action::WorkbookNew { uid: UID_2.into() },
                Action::SpaceOpen { space: Owner::Workbook { id: 1 } },
                Action::WorkbookEdit { workbook: 1 },
                Action::WorkbookUndo,
            ];
            for action in own {
                assert_eq!(m.refusal(&action, origin), Some(USERS_ALONE), "{action:?}");
                assert_eq!(m.update(action.clone().sent_by(origin)), vec![], "{action:?}");
            }
            m.update(Action::WorkbookEdit { workbook: 1 });
            assert_eq!(format!("{m:?}"), before);
        }
    }

    /// A client's close of a workspace's last tab leaves it no tab: it goes at once, no Undo,
    /// as nothing could show it again. A client's hide keeps its tab: it stays.
    #[test]
    fn a_workspace_a_client_leaves_with_no_tab_goes() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::SpaceHide { index: None }.sent_by(Origin::Socket));
        let ids: Vec<WorkbookId> = m.workbooks.listed().map(|book| book.id).collect();
        assert_eq!((ids, names(&m)), (vec![1, 2], vec!["Workspace 2", "Workspace 3"]));
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 1 } });
        m.update(Action::CloseTab { index: None }.sent_by(Origin::Socket));
        assert!(!m.tabs.iter().any(|tab| tab.space == Owner::Workbook { id: 1 }));
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["Workspace 3"], None));
    }

    /// Closed by the user, a workspace goes: off the list and the row at once, its panes running
    /// until its Undo runs out, which brings it back as it was. Renamed, given a worktree: the same.
    #[test]
    fn closing_a_workspace_discards_it_after_an_undo_that_brings_it_back() {
        let shown = |m: &Model| m.shown_spaces().len();
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.workbook_rename(1, "ops");
        m.workbooks.set_worktree(1, Some("/code/app".into()));
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // A client's × hides it, and closes nothing: it stays listed.
        m.update(Action::SpaceHide { index: None }.sent_by(Origin::Socket));
        assert_eq!((names(&m), m.workbooks.offered(), shown(&m)), (vec!["ops"], None, 0));
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 1 } });
        // The user's: off the list, Undo offered; its terminal runs on meanwhile.
        let effects = m.update(Action::SpaceHide { index: None });
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Closed(_))));
        assert_eq!((names(&m), m.workbooks.offered(), m.panes.len()), (Vec::<&str>::new(), Some(Change::Closed), 1));
        assert_eq!(m.workbooks.notice().map(|notice| notice.text), Some("Workspace closed".into()));
        assert!(m.workbook_rows().is_empty());
        // + takes the next free name.
        m.update(Action::WorkbookNew { uid: UID_2.into() });
        m.update(Action::SpaceOpen { space: Owner::Home });
        assert_eq!(names(&m), ["Workspace 2"]);
        // A client's undo is refused; the user's brings it back, selected, its terminal there.
        m.update(Action::WorkbookUndo.sent_by(Origin::Socket));
        assert_eq!(m.workbooks.offered(), Some(Change::Closed));
        m.update(Action::WorkbookUndo);
        assert_eq!(
            (m.space(), m.focused, names(&m)),
            (&Owner::Workbook { id: 1 }, Some(1), vec!["ops", "Workspace 2"])
        );
        // Closed again and its time up: gone, its terminal closed.
        m.update(Action::SpaceHide { index: None });
        m.update(Action::Tick { now: NOTICE_MS - 1 }.sent_by(Origin::System));
        assert_eq!(m.panes.len(), 1);
        let effects = m.update(Action::Tick { now: NOTICE_MS + 1 }.sent_by(Origin::System));
        assert!(effects.iter().any(|effect| matches!(effect, Effect::Closed(pane) if pane.id == 1)));
        assert_eq!((m.panes.len(), m.workbooks.list.len(), m.workbooks.offered()), (0, 1, None));
        // Its last tab closed by the user: closed too. × on the offer: it goes at the next tick.
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 2 } });
        m.update(Action::CloseTab { index: None });
        assert_eq!((names(&m), m.workbooks.offered()), (Vec::<&str>::new(), Some(Change::Closed)));
        let text = "Workspace closed".to_string();
        m.update(Action::NoticeDismiss { notice: crate::notice::Kind::Undo, text });
        assert_eq!((m.workbooks.offered(), m.workbooks.list.len()), (None, 1));
        m.update(Action::Tick { now: NOTICE_MS + 2 }.sent_by(Origin::System));
        assert!(m.workbooks.list.is_empty());
    }

    /// One bound to a task is that task's space: a step that takes the space off the row closes
    /// nothing, and the task dismissed gives its tabs back to it, on the row.
    #[test]
    fn a_workspace_bound_to_a_task_is_not_closed() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeWorktree { new: Some(false) });
        m.update(Action::ComposeEnter);
        assert_eq!((m.space(), m.workbooks.bound_to(1)), (&Owner::Task { id: 1 }, Some(1)));
        assert!(!m.closable(1));
        m.update(Action::SpaceHide { index: None });
        assert_eq!((names(&m), m.workbooks.offered()), (vec!["Workspace 2"], None));
    }

    /// Review: × on a workspace whose terminal ran vim ended vim once the Undo ran out, unasked.
    /// The user's × asks first, as quit does; nothing running does not.
    #[test]
    fn closing_a_workspace_whose_terminal_runs_asks_first() {
        let vim = |pane| vec![Running { pane, program: Some("vim".into()), background: false }];
        let ask = |running| Action::SpaceHideAsked { index: None, running };
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        // A client's × hides it: listed, nothing asked.
        m.update(ask(vim(1)).sent_by(Origin::Socket));
        assert_eq!((m.mode(), names(&m), m.workbooks.offered()), (Mode::Normal, vec!["Workspace 2"], None));
        m.update(Action::SpaceOpen { space: Owner::Workbook { id: 1 } });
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
        let file = |beside, reuse| Action::OpenFile {
            path: "/w/a.md".into(),
            axis: Right,
            beside,
            reuse,
            at: None,
            owner: None,
            tab: false,
        };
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

    /// The user's close of the last tab of a workspace whose terminal runs asks, as its
    /// × does; yes closes the workspace with its Undo. Nothing running, a client's or another
    /// tab: the tab closes at once.
    #[test]
    fn closing_the_last_tab_of_a_workspace_whose_terminal_runs_asks_first() {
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
        // Nothing running there: closed at once, its terminal kept for the Undo (#784).
        let mut m = setup();
        m.update(ask(&Vec::new()));
        assert_eq!((m.confirm.is_none(), m.workbooks.offered(), m.panes.len()), (true, Some(Change::Closed), 1));
        // A client's: the tab closes, and its terminal with it.
        let mut m = setup();
        m.update(ask(&running).sent_by(Origin::Socket));
        assert_eq!((m.confirm.is_none(), m.panes.len()), (true, 0));
    }

    /// #784: the user's close of a workspace's last tab, nothing running, ended its idle terminal at
    /// once and Undo brought back an empty tab. It closes as × does: the terminal kept for the Undo.
    #[test]
    fn closing_the_last_tab_of_a_workspace_keeps_its_terminals_for_the_undo() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: UID.into() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let effects = m.update(Action::CloseTabAsked { index: None, running: Vec::new() });
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::Closed(_))), "{effects:?}");
        assert_eq!((m.workbooks.offered(), m.panes.len()), (Some(Change::Closed), 1));
        m.update(Action::WorkbookUndo);
        assert_eq!((m.space(), m.focused), (&Owner::Workbook { id: 1 }, Some(1)));
    }

    /// A tab of a workspace being closed selected again by the user: it is back on the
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
}
