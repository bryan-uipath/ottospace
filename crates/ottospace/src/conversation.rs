//! Shell half of the native conversation: runs Claude Code through `ottospace-agents`
//! (`claude -p`, stream-json in and out), turns its events into the core's (`AgentEvents`),
//! carries out sends, answers and interrupts, and draws the transcript, the permission card
//! and the composer in the drawer. The core decides; this translates and draws. Everything the
//! model or a tool wrote is untrusted: drawn as text, never fetched, never run; a link opens
//! only on the user's click. See `docs/ai/agent-runners.md`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use gpui::{
    AnyElement, AnyView, Context, Div, ElementId, FontStyle, FontWeight, HighlightStyle, ImageSource, InteractiveText,
    KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, ScrollHandle, ScrollWheelEvent, StrikethroughStyle,
    UnderlineStyle, Window, div, img, prelude::*, px, rgb,
};
use ottospace_agents::driver::Driver;
use ottospace_agents::{Answer, Event as Said, Input, Process, Race, Ticket};
use ottospace_core::activity::Station;
use ottospace_core::agents::{self, Start};
use ottospace_core::ask::{Act, Form};
use ottospace_core::diff::{self, Change, Diff, Sign};
use ottospace_core::gist;
use ottospace_core::links::Target;
use ottospace_core::model::chat::{self, Key, Primary};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::scrollbar::LATEST;
use ottospace_core::summary::{self, Row};
use ottospace_core::talk::Subject;
use ottospace_core::tasks::{Pasted, TaskId};
use ottospace_core::transcript::{By, Call, Entry, Event, Group, Item, MAX_CARDS, Notice, Text, Uses, View, clean};
use ottospace_core::{Action, Origin, compose, theme, working};

use crate::highlight;
use crate::markdown::{self, Align, Block, Callout, Span};
use crate::scrollbar::{Axis, Fade, extent};
use crate::text_runs::Runs;
use crate::{Tooltip, Workspace};

/// Whose markdown is drawn, for its links and pictures: a conversation's (inside its task's
/// repository), or a file viewer's (inside the file's folder).
#[derive(Clone)]
pub(crate) enum Links {
    Chat(Subject),
    File { pane: ottospace_core::PaneId, dir: String },
}

impl Links {
    /// The conversation whose text this is: selectable there (`chat_select`). None for a file's.
    pub(crate) fn subject(&self) -> Option<&Subject> {
        match self {
            Links::Chat(subject) => Some(subject),
            Links::File { .. } => None,
        }
    }
}

/// A call's part shown open: what it was given, or what it gave back.
#[derive(Clone, Copy)]
enum Part {
    Input,
    Output,
}

/// A native agent: its process, the requests it waits on by our number, and when it started.
pub struct Native {
    driver: Box<dyn Process>,
    /// Its CLI's process id, read before the driver was boxed.
    pid: i32,
    tickets: Vec<(u64, Ticket)>,
    // MCP answers return over the requesting socket, never the runner's permission channel.
    decision: Option<(u64, Sender<String>, std::os::unix::net::UnixStream)>,
    next: u64,
    pub since: Instant,
    /// What the header names: the model, else the runner.
    pub model: String,
    /// The runner and the id it was started with, if the id was chosen here, and where it runs:
    /// to see, once it ends, whether its session was written (`session_missing`).
    pub session: Option<(ottospace_core::runner::RunnerId, String)>,
    pub cwd: Option<String>,
    /// Its task's pass, while it runs (`pass`): none for a session's agent, nor once it moved.
    pub(crate) pass: Option<crate::pass::Live>,
}

/// What the drawer keeps of a conversation's look, not its state: where it is scrolled, the
/// rows opened, the replies laid out.
#[derive(Default)]
pub struct Look {
    scroll: ScrollHandle,
    /// The user scrolled up: new text does not pull the view down.
    away: bool,
    open: HashSet<u64>,
    /// Groups of calls the user opened, by their first row's id (`transcript::groups`).
    groups: HashSet<u64>,
    /// Each reply's blocks, by entry, with the revision they were made from (`Item::rev`) and the
    /// grammars' queries built by then (`syntax::built`): a fence's lexer colours, made again.
    parsed: HashMap<u64, ((u64, usize), Rc<Vec<Block>>)>,
    /// The user opened the ended agent's stderr (`Drawer::details`), or the lines not understood.
    details: bool,
    pub(crate) unread: bool,
    /// A question card's options, scrolled; the cursor last brought into view (ticket, tab, row);
    /// the contexts opened in full (ticket, question).
    ask_scroll: ScrollHandle,
    ask_seen: std::cell::Cell<Option<(u64, usize, usize)>>,
    ask_open: HashSet<(u64, usize)>,
    /// Text selected in it (`chat_select`).
    pub(crate) select: crate::chat_select::Selecting,
    /// Its context dot's list is open: what ottospace added to the agent's run.
    pub(crate) context: bool,
    /// The rows drawn last, to measure from (`Rows`).
    rows: std::cell::RefCell<Rows>,
}

impl Look {
    /// The user opened row `id`, or a group holding it (`transcript::groups`).
    pub(crate) fn opened(&self, id: u64) -> bool {
        self.open.contains(&id) || self.groups.contains(&id)
    }

    /// The user opened row `id` itself.
    pub(crate) fn row_open(&self, id: u64) -> bool {
        self.open.contains(&id)
    }

    /// Reply `id`'s blocks as laid out, if they were.
    pub(crate) fn blocks(&self, id: u64) -> Option<Rc<Vec<Block>>> {
        self.parsed.get(&id).map(|(_, blocks)| blocks.clone())
    }
}

/// The rows of a transcript as drawn last: each row's id, its child's place in the scroll and what
/// it showed (`Item::look`, opened); the scroll's size and the sub-agent drilled into then. A
/// row's height is known again only while all of it is as it was.
#[derive(Clone, Default, PartialEq)]
struct Rows {
    placed: Vec<(u64, usize, RowLook)>,
    size: (f32, f32),
    drilled: Option<String>,
}

/// An item's look, whether it is open, and the newest revision of the uses its row stands for
/// (`transcript::uses`).
type RowLook = ((u64, usize, Option<ottospace_core::transcript::Call>, bool), bool, u64);

/// The last rows of a transcript, always drawn in full: a reply growing at its foot while scrolled away.
const LAST_ROWS: usize = 2;

/// A question's context past this many lines folds behind "Show all".
const FOLD_LINES: usize = 6;
/// The working line's height, and the summary row's that takes its place when the turn ends:
/// nothing under the transcript moves.
const FOOT_ROW: f32 = 26.;

/// A question's markdown, parsed whole: the blocks before the question (context), and the
/// question itself, its last block. `None`: drawn as plain text, as it came (a line past what
/// markdown draws of one, so no word is cut; or no block at all).
pub(crate) fn question_blocks(text: &str) -> (Vec<Block>, Option<Block>) {
    let whole = text.lines().all(|line| line.chars().count() <= markdown::MAX_LINE);
    let mut blocks = if whole { markdown::parse(text, None) } else { Vec::new() };
    // Footnotes are drawn last but are not the question: they stay with its context.
    let at = blocks.iter().rposition(|block| !matches!(block, Block::Footnotes(_)));
    let asked = at.map(|at| blocks.remove(at));
    (blocks, asked)
}

/// About how many rows `text` takes as drawn in a card: a long line wraps.
fn rows_drawn(text: &str) -> usize {
    text.lines().map(|line| line.chars().count() / 60 + 1).sum()
}

/// The card of a message between agents, or of a proposed setting: a robot in its sender's colour,
/// as a call is led by its icon; who, its status, what it answers, then `words`. A child goes under them.
/// `#rrggbb`, else muted.
pub(crate) fn hex(colour: &str) -> u32 {
    u32::from_str_radix(colour.trim_start_matches('#'), 16).unwrap_or(theme::MUTED)
}

/// A card drawn: whose, in which run of its agent (its tickets start again at each), its ticket.
pub(crate) type Seen = (Subject, u64, u64);

/// `card` was drawn by the surface on show: the page's record while it is `paged`, else the native's.
fn saw_card(paged: bool, native: Option<&Seen>, page: Option<&Seen>, card: &Seen) -> bool {
    (if paged { page } else { native }) == Some(card)
}

fn message_card(
    colour: &str,
    who: String,
    status: Option<gpui::SharedString>,
    reply: Option<String>,
    words: impl IntoElement,
) -> Div {
    let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
    let colour = hex(colour);
    let robot =
        gpui::svg().path("icons/robot.svg").size(px(16.)).absolute().left_2().top(px(6.)).text_color(rgb(colour));
    div()
        .relative()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .pl(px(32.))
        .pr_2()
        .py_1()
        .text_sm()
        .child(robot)
        .child(
            // Too narrow for both: the status goes under the name, never cut.
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .child(muted(who).flex_1().min_w(px(80.)))
                .children(status.map(|status| muted(status.to_string()).flex_none())),
        )
        .children(reply.map(muted))
        .child(words)
}

/// A local image's thumbnail: being read, read, or not to be drawn.
pub enum Thumb {
    Reading(Receiver<Option<Arc<gpui::Image>>>),
    Ready(Arc<gpui::Image>),
    None,
}

/// An agent stopped for a switch of view: its process, until it is gone. Never two processes
/// on one session: the other view starts only after.
pub struct Stopping {
    terminal: Option<crate::terminal::Terminal>,
    native: Option<Native>,
    since: Instant,
    /// The TUI's job when its shell runs it (`Terminal::job`): it is gone only once that is.
    job: Option<i32>,
}

/// Sends `signal` to process group `group`. False: no process is in it.
fn signal_group(group: i32, signal: i32) -> bool {
    // SAFETY: plain integers.
    unsafe { libc::killpg(group, signal) == 0 }
}

/// How long a hung-up TUI has to end before it is killed.
const HANG_UP_MS: u128 = 3000;

impl Stopping {
    /// Hangs up on the TUI, kills the structured process's group (its tools with it).
    pub fn new(terminal: Option<crate::terminal::Terminal>, mut native: Option<Native>) -> Self {
        let job = terminal.as_ref().and_then(crate::terminal::Terminal::job);
        if let Some(terminal) = &terminal {
            terminal.signal(libc::SIGHUP);
        }
        job.map(|group| signal_group(group, libc::SIGHUP));
        if let Some(native) = &mut native {
            // Stopped, its pass goes now: its file too, though its stdout may stay open.
            native.pass = None;
            native.end_decision();
            let _ = native.driver.kill();
        }
        Self { terminal, native, since: Instant::now(), job }
    }

    /// True once every process of it has exited. A TUI that ignores the hang-up is killed.
    fn gone(&mut self) -> bool {
        let late = self.since.elapsed().as_millis() > HANG_UP_MS;
        let terminal = self.terminal.as_ref().is_none_or(|terminal| {
            if late {
                terminal.signal(libc::SIGKILL);
            }
            terminal.exited()
        });
        let job = self.job.is_none_or(|group| !signal_group(group, if late { libc::SIGKILL } else { 0 }));
        let native = match &self.native {
            None => true,
            Some(native) => native.driver.events().try_iter().any(|said| matches!(said, Said::Exited { .. })),
        };
        if native {
            self.native = None;
        }
        terminal && job && self.native.is_none()
    }
}

/// A watched session's file, followed on a thread of its own: what it says, as the core's events.
pub struct Watch {
    subject: Subject,
    read: Receiver<Vec<Event>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    /// The last look found its file and read it: the header says "Watching" only then.
    following: Arc<std::sync::atomic::AtomicBool>,
    /// What the header last drew of `following`: a change is drawn though nothing was read.
    told: std::cell::Cell<bool>,
    /// Its messages' images are kept (`Follow::images`).
    images: bool,
}

/// How often a watched session's file is read again, and how much of it at once.
const WATCH_MS: u64 = 1000;
const WATCH_BUDGET: u64 = 4 << 20;

/// A watched session's file as followed: found in its folder, then read on from `cursor`.
struct Follow {
    id: String,
    cwd: std::path::PathBuf,
    session: Option<ottospace_sessions::SessionRef>,
    cursor: ottospace_sessions::Cursor,
    /// Its first read was given: `WatchFromStart` went with it.
    begun: bool,
    /// Read to its end since its start: `CaughtUp` went with it.
    caught: bool,
    /// Its messages' images are kept (`kept_images`): a drawer's, which draws them; never a code
    /// city's, which draws none and would leave copies no transcript holds.
    images: bool,
}

impl Follow {
    fn new(id: String, cwd: String) -> Self {
        let cursor = ottospace_sessions::Cursor::with_words();
        Self { id, cwd: cwd.into(), session: None, cursor, begun: false, caught: false, images: true }
    }

    /// One look: what its file says since the last, and whether more is there now. `Err`: not
    /// found or not read this time, tried again at the next look (a folder or file briefly gone).
    /// A failed read looks the session up again at the next look (its file moved): the cursor
    /// stays, and the reader starts over if the file it finds is another.
    fn step(&mut self, reader: &dyn ottospace_sessions::SessionReader) -> Result<(Vec<Event>, bool), ()> {
        let session = match self.session.take() {
            Some(session) => session,
            None => {
                let sessions = reader.sessions(std::slice::from_ref(&self.cwd)).map_err(drop)?;
                sessions.into_iter().find(|session| session.id == self.id).ok_or(())?
            }
        };
        let batch = reader.read(&session, self.cursor.clone(), WATCH_BUDGET).map_err(drop)?;
        self.session = Some(session);
        // Its first read, or its file replaced or cut short: what an earlier watch built goes first.
        let mut events = Vec::new();
        if !std::mem::replace(&mut self.begun, true) || batch.restarted {
            events.push(Event::WatchFromStart);
            self.caught = false;
        }
        self.cursor = batch.cursor;
        events.extend(batch.events.iter().flat_map(|event| watched(event, self.images)));
        // Its end reached: what came before is its history, what comes after happens now.
        if !batch.more && !std::mem::replace(&mut self.caught, true) {
            events.push(Event::CaughtUp);
        }
        Ok((events, batch.more))
    }
}

/// A session's whole file as a watched one's events, read once: its past, before a resume.
/// A read that fails keeps what came before it.
pub(crate) fn past_of(
    reader: &dyn ottospace_sessions::SessionReader,
    session: &ottospace_sessions::SessionRef,
) -> Vec<Event> {
    let (mut events, mut cursor) = (vec![Event::WatchFromStart], ottospace_sessions::Cursor::with_words());
    while let Ok(batch) = reader.read(session, cursor, WATCH_BUDGET) {
        // Replaced or cut short since the last batch: read again from its start.
        if batch.restarted {
            events.truncate(1);
        }
        events.extend(batch.events.iter().flat_map(|event| watched(event, true)));
        cursor = batch.cursor;
        if !batch.more {
            break;
        }
    }
    events.push(Event::CaughtUp);
    events
}

impl Watch {
    /// Finds the session in its folder, then reads its file from the start and on as it grows.
    /// A look that fails is tried again: the watch ends only when it is dropped.
    fn start(
        subject: Subject,
        runner: ottospace_core::runner::RunnerId,
        id: String,
        cwd: String,
        dirs: ottospace_sessions::ConfigDirs,
        images: bool,
    ) -> Self {
        let (send, read) = std::sync::mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let following = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (stopped, followed) = (stop.clone(), following.clone());
        std::thread::spawn(move || {
            let Some(reader) = ottospace_sessions::reader(runner, &dirs) else { return };
            let mut follow = Follow { images, ..Follow::new(id, cwd) };
            while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                let step = follow.step(reader.as_ref());
                if followed.swap(step.is_ok(), std::sync::atomic::Ordering::Relaxed) != step.is_ok() {
                    ottospace_mac::wake::post();
                }
                let more = match step {
                    Ok((events, more)) if !events.is_empty() => {
                        if send.send(events).is_err() {
                            return;
                        }
                        ottospace_mac::wake::post();
                        more
                    }
                    Ok((_, more)) => more,
                    Err(()) => false,
                };
                if !more {
                    std::thread::sleep(std::time::Duration::from_millis(WATCH_MS));
                }
            }
        });
        Self { subject, read, stop, following, told: std::cell::Cell::new(false), images }
    }

    /// Its file was found and read at the last look.
    pub(crate) fn following(&self) -> bool {
        self.following.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// What a session file's event shows in a watched transcript: as a live chat shows it, the
/// user's and the model's words too. Untrusted text, drawn only: never in the state or a log.
/// `keep`: a message's images kept and named (else none).
fn watched(event: &ottospace_sessions::Event, keep: bool) -> Vec<Event> {
    use ottospace_sessions::What;
    let said = match &event.what {
        What::UserMessage => vec![Event::MessageElsewhere],
        What::Words { user: true, text, images } => {
            let kept = if keep { kept_images(images) } else { Vec::new() };
            vec![Event::UserText { text: text.clone(), images: kept }]
        }
        What::Peer { name, text } => vec![Event::Peer { name: name.clone(), text: text.clone() }],
        What::Words { user: false, text, .. } => vec![Event::Text { text: text.clone() }],
        What::ModelStep { model, usage, window } => {
            let context = usage.map(|usage| usage.input.saturating_add(usage.output));
            let usage = Event::Usage { context, window: *window, cost_micro_usd: None, output: None };
            let started = model.clone().map(|model| Event::Started { session: None, model: Some(model), mode: None });
            started.into_iter().chain([usage]).collect()
        }
        What::ToolStart { id, tool, station, summary, detail, diff, gist } => {
            let (tool, station, label, diff, gist) =
                (tool.clone(), *station, summary.clone(), diff.clone(), gist.clone());
            // Its input's words, as a live chat's row has them: a glance reads its file or command.
            let detail = detail.clone().unwrap_or_default();
            vec![Event::ToolStart { id: id.clone(), parent: None, tool, station, label, detail, diff, gist }]
        }
        What::ToolEnd { id, failed, output, .. } => {
            vec![Event::ToolEnd { id: id.clone(), failed: *failed, output: output.clone() }]
        }
        What::Error { kind } => vec![Event::Error { kind: kind.clone(), retrying: false }],
        What::SubAgentStart { id, label } => {
            let (tool, label, station) = ("Agent".to_string(), label.clone(), Station::Agents);
            vec![Event::ToolStart {
                id: id.clone(),
                // Its parent call is not in the file's line: a sub-agent's all the same.
                parent: Some(String::new()),
                tool,
                station,
                label,
                detail: Text::default(),
                diff: None,
                gist: None,
            }]
        }
        What::SubAgentEnd { id } => vec![Event::ToolEnd { id: id.clone(), failed: false, output: None }],
        What::TaskNotice { status, summary } => {
            let summary = summary.clone().unwrap_or_default();
            match status {
                Some(status) => vec![Event::SubtaskEnded { id: None, status: *status, summary }],
                None => vec![Event::Note { text: summary }],
            }
        }
        What::Compaction { .. } => vec![Event::Compaction],
        What::ModelChange { to, .. } => vec![Event::Started { session: None, model: Some(to.clone()), mode: None }],
        What::Cwd { .. } => Vec::new(),
    };
    // Each record is timed by its own time, not by when the file was read (0: it has no time): a
    // prompt timed at the read made a month-old session's hover say 620h.
    let recorded = (!said.is_empty()).then_some(Event::Recorded { at: event.at });
    recorded.into_iter().chain(said).collect()
}

/// A call's time at its row's right: dim, mono (`41s`, running `0:41`).
fn call_time(time: String) -> Div {
    div().flex_none().font_family(crate::terminal::font_family()).text_size(px(11.)).opacity(0.7).child(time)
}

/// The largest pasted image, in bytes: what an agent's API takes in one image.
pub(crate) const MAX_PASTED: u64 = 5 << 20;
/// The most of a comment's note read: its captured text is capped far below this (`capture::MAX_CAPTURED`).
const NOTE_MOST: u64 = 64 << 10;
/// Its largest side, and most pixels: drawn as a thumbnail, it is decoded whole.
const MAX_SIDE: u32 = 8000;
const MAX_PIXELS: u64 = 25_000_000;
/// Why a pasted image was not attached.
const TOO_BIG: &str = "Only a PNG, JPEG, GIF or WebP image of at most 5 MB and 8000 pixels a side is attached";

/// The largest image file drawn as a thumbnail.
const MAX_THUMB: u64 = 8 << 20;
/// The most events taken from one agent per tick.
const BATCH: usize = 500;

/// What `bytes` are, if an image of at most `most` bytes small enough to draw: header-checked,
/// nothing decoded here.
pub(crate) fn fitting(bytes: &[u8], most: u64) -> Option<ottospace_agents::Media> {
    let small = |(w, h): (u32, u32)| w > 0 && h > 0 && w.max(h) <= MAX_SIDE && w as u64 * h as u64 <= MAX_PIXELS;
    let media = ottospace_agents::Media::sniff(bytes)?;
    (bytes.len() as u64 <= most && media.size(bytes).is_some_and(small)).then_some(media)
}

/// A session file's images, decoded and checked as a paste is (at most `MAX_THUMB`), each kept in
/// the private images folder named by its bytes' hash (`tasks::Pasted`): read again, it is not
/// written again. Kept, not held in memory: a long session's pictures would be tens of MB; the core
/// drops each once no transcript shows it, and `clean_images` the rest at start. One not an image,
/// too large, or with no folder (a test run that named none): left out. The user's file is only read.
/// How long an image file a watcher kept is safe from a drop.
const FRESH: std::time::Duration = std::time::Duration::from_secs(10);

fn kept_images(images: &[ottospace_sessions::Image]) -> Vec<Pasted> {
    use base64::Engine;
    use std::hash::{Hash, Hasher};
    let Some(dir) = crate::config::images_dir() else { return Vec::new() };
    if std::fs::symlink_metadata(&dir).is_ok_and(|meta| !meta.file_type().is_dir()) {
        return Vec::new();
    }
    let keep = |image: &ottospace_sessions::Image| {
        let bytes = base64::engine::general_purpose::STANDARD.decode(image.base64.as_bytes()).ok()?;
        // Its kind as its bytes say, never as the file claims.
        let kind = fitting(&bytes, MAX_THUMB)?.mime().trim_start_matches("image/");
        let mut hasher = std::hash::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let pasted = Pasted::new(&format!("{:016x}", hasher.finish()), kind)?;
        match image_file(&dir, &pasted) {
            // Touched: a drop racing this read leaves it (`FRESH`).
            Some(path) => {
                let file = std::fs::File::options().write(true).open(path).ok()?;
                file.set_modified(std::time::SystemTime::now()).ok()?;
            }
            None => crate::config::write_private(&dir, &pasted.file(), &bytes).ok()?,
        }
        Some(pasted)
    };
    images.iter().filter_map(keep).collect()
}

/// The private images folder: a real one (or none yet: the write makes it), never a link elsewhere.
pub(crate) fn real_images_dir() -> Option<std::path::PathBuf> {
    crate::config::images_dir().filter(|dir| !std::fs::symlink_metadata(dir).is_ok_and(|meta| !meta.is_dir()))
}

/// A new kept image's id.
pub(crate) fn new_image_id() -> Option<String> {
    crate::talk::new_uuid().map(|uuid| uuid.replace('-', "")[..16].to_string())
}

/// `bytes`, an image ottospace made, kept under a new name in the private images folder.
pub(crate) fn keep_image(bytes: &[u8]) -> Option<Pasted> {
    let dir = real_images_dir()?;
    let kind = fitting(bytes, MAX_THUMB)?.mime().trim_start_matches("image/");
    let image = Pasted::new(&new_image_id()?, kind)?;
    crate::config::write_private(&dir, &image.file(), bytes).ok()?;
    Some(image)
}

/// Each skill `names` asks for as a worker's agent is told it (`skills::page`). The user's own first, as
/// Claude Code picks between two of one name.
fn skill_pages(
    runner: ottospace_core::runner::RunnerId,
    names: &[String],
    repo: Option<&str>,
) -> Vec<(String, Result<String, String>)> {
    use ottospace_core::skills::Scope;
    use ottospace_routines::skills;
    if names.is_empty() {
        return Vec::new();
    }
    let listed = skills::read(&crate::config::skills_globals().unwrap_or_default(), repo.map(Path::new));
    let loads = |s: &&ottospace_core::skills::Skill| ottospace_core::skills::loads(Some(runner), s.runner);
    let page = |name: &String| {
        let found = listed.iter().filter(loads).filter(|s| s.name == *name).min_by_key(|s| s.scope != Scope::Global);
        (name.clone(), found.ok_or_else(|| "not found".to_string()).and_then(skills::page))
    };
    names.iter().map(page).collect()
}

impl Workspace {
    /// The pasted images' files, read as an agent takes them; one gone or no longer an image is
    /// left out.
    pub(crate) fn images_of(&self, pasted: &[ottospace_core::tasks::Pasted]) -> Vec<ottospace_agents::Image> {
        let Some(dir) = crate::config::images_dir() else { return Vec::new() };
        let path = |image| image_file(&dir, image);
        pasted.iter().filter_map(|image| ottospace_agents::Image::load(&path(image)?).ok()).collect()
    }

    /// A message as its agent gets it: `pasted`'s images read from their files, and `text` with
    /// each read comment's note after it, numbered by the images that go (one not read: nor its
    /// note). A note is read as `image_file` reads a picture: a regular file in the folder itself.
    pub(crate) fn message_of(
        &self,
        text: &str,
        pasted: &[ottospace_core::tasks::Pasted],
    ) -> (String, Vec<ottospace_agents::Image>) {
        let Some(dir) = crate::config::images_dir() else { return (text.to_string(), Vec::new()) };
        let note = |image: &ottospace_core::tasks::Pasted| {
            let path = dir.join(image.note_file()?);
            std::fs::symlink_metadata(&path).ok()?.is_file().then_some(())?;
            let mut read = String::new();
            let file = std::fs::File::open(path).ok()?;
            std::io::Read::read_to_string(&mut std::io::Read::take(file, NOTE_MOST), &mut read).ok()?;
            Some(read)
        };
        let (mut images, mut notes) = (Vec::new(), Vec::new());
        for image in pasted {
            let Some(read) = image_file(&dir, image).and_then(|path| ottospace_agents::Image::load(&path).ok()) else {
                continue;
            };
            images.push(read);
            notes.extend(note(image).map(|note| (images.len(), note)));
        }
        (ottospace_core::capture::with_comments(text, &notes), images)
    }

    /// The image on the clipboard, for the message being written: saved under a name made here
    /// (never one from the clipboard) in the private images folder, then offered to the core,
    /// which takes it or says why not. False: no image there, or none could be kept.
    pub(crate) fn paste_image(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        // Only the user's ⌘V: a client's writes no file (the core would refuse it after).
        if self.input != Origin::User {
            return false;
        }
        let Some(bytes) = self.clipboard.image(cx) else { return false };
        let Some(dir) = real_images_dir() else { return false };
        let kind = match fitting(&bytes, MAX_PASTED) {
            Some(media) => media.mime().trim_start_matches("image/"),
            None => {
                self.error = Some(TOO_BIG.into());
                return true;
            }
        };
        let Some(pasted) = new_image_id().and_then(|id| ottospace_core::tasks::Pasted::new(&id, kind)) else {
            return false;
        };
        if let Err(err) = crate::config::write_private(&dir, &pasted.file(), &bytes) {
            self.error = Some(format!("The image could not be kept: {err}"));
            return true;
        }
        let paste = Action::ImagePaste { id: pasted.id().into(), kind: pasted.kind().into() };
        drop(self.dispatch(paste, self.input, window, cx));
        true
    }

    /// Images nothing holds any more: their files go.
    pub(crate) fn drop_images(&self, images: &[ottospace_core::tasks::Pasted], cx: &mut Context<Self>) {
        let Some(dir) = crate::config::images_dir() else { return };
        let mut fresh = Vec::new();
        for image in images.iter().filter(|image| !self.model.holds_image(image)) {
            if let Some(path) = image_file(&dir, image) {
                // Maybe kept by a watcher just now, its message not yet in the model: asked again once it is not fresh.
                let age =
                    std::fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
                if age.is_some_and(|age| age < FRESH) {
                    fresh.push(image.clone());
                    continue;
                }
                let _ = std::fs::remove_file(path);
                if let Some(note) = image.note_file() {
                    let _ = std::fs::remove_file(dir.join(note));
                }
            }
        }
        if !fresh.is_empty() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FRESH).await;
                let _ = this.update(cx, |this, cx| this.drop_images(&fresh, cx));
            })
            .detach();
        }
    }

    /// Starts a conversation's Claude Code in its structured mode: the argv from the agents
    /// crate's fixed table, through the login shell for its `PATH`, the prompt on stdin.
    /// Returns the new session's id, or why nothing started.
    pub(crate) fn start_native(
        &mut self,
        subject: &Subject,
        start: &Start,
        cwd: Option<&str>,
        brief: Option<&str>,
        command_text: Option<&str>,
    ) -> Result<Option<String>, String> {
        // Its own, for its tool shells' `ottospace ctl` and its MCP server: the user's shells in the
        // task's tab have none.
        let pass = subject.task().map(|_| crate::pass::Live::mint()).transpose()?;
        let server = pass.as_ref().and_then(crate::talk::mcp_server);
        // The box's images, with the first message of a new session.
        let images = match start {
            Start::New(launch) => self.images_of(&launch.images),
            Start::Resume { .. } => Vec::new(),
        };
        let (runner, begin, session, model, prompt, added) = match start {
            Start::New(launch) => {
                let id = crate::talk::new_uuid().ok_or("no random bytes for a session id")?;
                let model = launch.model.clone();
                let prompt = agents::prompt(&launch.title, launch.body.as_deref(), brief, &launch.skills);
                let told = launch.instructions.as_deref();
                let mut added = agents::run_args(launch.runner, server.as_ref(), told);
                added.extend(launch.mode_args());
                added.extend(start.effort_args());
                let chosen = launch.runner.spec().chooses_session().then(|| id.clone());
                (launch.runner, ottospace_agents::Start::New { id }, chosen, model, Some(prompt), added)
            }
            Start::Resume { runner, session, model, .. } => {
                let own = subject.task().and_then(|id| self.model.tasks.get(id)).and_then(|task| task.repo.as_deref());
                if let Some(dir) = cwd.filter(|dir| Some(*dir) != own) {
                    self.resumes_in(subject.task(), dir)?;
                }
                let told = subject.task().and_then(|id| self.model.task_instructions(id));
                let mut added =
                    crate::talk::resumed(subject.task().is_some(), told.as_deref(), *runner, server.as_ref());
                added.extend(start.effort_args());
                (*runner, ottospace_agents::Start::Resume { id: session.clone() }, None, model.clone(), None, added)
            }
        };
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let dir = cwd.or(home.as_deref()).filter(|dir| Path::new(dir).is_dir());
        let (argv, wire) =
            ottospace_agents::structured(runner, Path::new(dir.unwrap_or("/")), model.as_deref(), &begin, added)
                .ok_or("no structured command for this agent")?;
        let (script, argv, path) = crate::talk::shell_run(argv.program, &argv.args, command_text)?;
        // As the terminal runs it: the user's login shell finds the program, which gets its
        // arguments as positional parameters. The script is fixed text.
        let (shell, flags) = crate::terminal::script_shell();
        let mut command = Command::new(shell);
        command.args([flags, script, "ottospace-agent"]).args(&argv);
        command.envs(path);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        if let Some(task) = subject.task() {
            command.env("OTTOSPACE_TASK", task.to_string());
        }
        if let Some(pass) = &pass {
            command.env(crate::pass::VAR, pass.file());
        }
        command.envs(self.run_vars(subject.task(), matches!(start, Start::New(_))));
        // An empty key is no key: passed on, the CLI could take it for one and fail.
        if std::env::var_os("ANTHROPIC_API_KEY").is_some_and(|key| key.is_empty()) {
            command.env_remove("ANTHROPIC_API_KEY");
        }
        let name = runner.name();
        let driver = Driver::spawn(command, wire).map_err(|err| format!("{name}: {err}"))?;
        // Fits: `spawn` refused a unix pid past `i32`.
        let pid = driver.pid() as i32;
        if let Some(text) = prompt {
            driver.send(Input::Send { text, images }).map_err(|err| format!("{name}: {err}"))?;
        }
        let model = model.unwrap_or_else(|| name.into());
        let given = session.clone().map(|id| (runner, id));
        let (tickets, since, cwd) = (Vec::new(), Instant::now(), dir.map(str::to_string));
        let native = Native {
            driver: Box::new(driver),
            pid,
            tickets,
            decision: None,
            next: 0,
            since,
            model,
            session: given,
            cwd,
            pass,
        };
        self.drawer.native.insert(subject.clone(), native);
        Ok(session)
    }

    /// A task's agent on `worker` (plan §7): its `Start` queued for the worker's link, its
    /// conversation drawn natively from what the worker sends. Only a new session: a worker's
    /// session is never resumed here.
    pub(crate) fn start_remote(
        &mut self,
        subject: &Subject,
        worker: ottospace_core::workers::WorkerId,
        start: &Start,
    ) -> Result<Option<String>, String> {
        let Start::New(launch) = start else { return Err("a worker's session goes on only while it runs".into()) };
        let w = self.model.workers.iter().find(|w| w.id == worker).ok_or("its worker is not paired")?;
        let task_id = subject.task().ok_or("a worker runs tasks only")?;
        let task = self.model.tasks.get(task_id).ok_or("a worker runs tasks only")?;
        // Its kept job (after a quit) goes on under its own id: the worker's journal runs it once.
        let kept = task.job.clone().filter(|j| j.resumes() && j.worker == worker);
        let fresh = kept.is_none();
        let mut left = Vec::new();
        let record = match kept {
            Some(record) => record,
            None => {
                // The worker grants a folder by its repository's name: the alias its routing checked.
                let alias = task.alias.clone().ok_or("a worker needs its repository")?;
                let pages = skill_pages(launch.runner, &launch.skills, task.repo.as_deref());
                let told = ottospace_core::workers::tell(launch.instructions.as_deref(), pages);
                left = told.left;
                ottospace_core::workers::Job {
                    id: crate::talk::new_uuid().ok_or("no random bytes for a job id")?,
                    worker,
                    runner: launch.runner.spec().terminal.program.into(),
                    model: launch.model.clone(),
                    alias,
                    prompt: agents::prompt(&launch.title, launch.body.as_deref(), None, &[]),
                    policy_rev: w.policy_rev,
                    effort: launch.effort.clone(),
                    told: told.text,
                    stage: ottospace_core::workers::JobState::Unsent,
                    stopped: false,
                }
            }
        };
        let job = ottospace_link::msg::JobId(record.id.clone());
        let unsent = record.stage == ottospace_core::workers::JobState::Unsent;
        let (name, up) = (w.name.clone(), w.link == ottospace_core::workers::Link::Up);
        let remote = self.workers.jobs.start(worker, task_id, record);
        // What a worker's `Start` cannot carry is said, never dropped unseen.
        if fresh && !launch.images.is_empty() {
            left.push("its images".into());
        }
        if !left.is_empty() {
            self.workers.jobs.note(&job, &format!("Not sent to the worker: {}.", left.join("; ")));
        }
        // Unsent: the worker cannot have it, so Run here is offered. Else it may run there now.
        if !up {
            let text = match unsent {
                true => format!(
                    "Waiting for {name}: it starts there once {name} connects. {}",
                    crate::workers::job::RUN_HERE
                ),
                false => format!("Waiting for {name}: it may be running there; followed again once {name} connects."),
            };
            self.workers.jobs.note(&job, &text);
        }
        let model = launch.model.clone().unwrap_or_else(|| format!("{} on {name}", launch.runner.name()));
        let native = Native {
            driver: Box::new(remote),
            pid: 0,
            tickets: Vec::new(),
            decision: None,
            next: 0,
            since: Instant::now(),
            model,
            session: None,
            cwd: None,
            pass: None,
        };
        self.drawer.native.insert(subject.clone(), native);
        Ok(None)
    }

    /// True if the conversation is drawn natively: its agent runs so; or no terminal of it does
    /// and its transcript is left, natively or watched.
    pub(crate) fn is_native(&self, subject: &Subject) -> bool {
        // A preview whose start failed, nothing written: Not running, with Edit as new task (`talk_body`).
        let failed = |chat: &chat::Chat| {
            chat.transcript.preview && chat.draft.text().is_empty() && self.drawer.failed.contains(subject)
        };
        let kept = self.model.chat(subject).is_some_and(|chat| {
            !failed(chat) && (chat.transcript.watched || self.model.talk_view(subject) == View::Native)
        });
        self.drawer.native.contains_key(subject) || (kept && !self.drawer.agents.contains_key(subject))
    }

    pub(crate) fn task_decision(
        &mut self,
        id: TaskId,
        question: ottospace_core::ask::TaskQuestion,
        reply: Sender<String>,
        client: Option<std::os::unix::net::UnixStream>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = client else { return };
        let subject = Subject::Task(id);
        let Some(native) = self.drawer.native.get_mut(&subject) else {
            return drop(reply.send(crate::control::error("task_decision requires native chat")));
        };
        native.next += 1;
        let ticket = native.next;
        self.dispatch(Action::TaskDecision { id, ticket, question: Box::new(question) }, Origin::Socket, window, cx);
        let shown = self.model.chat(&subject).and_then(|chat| chat.transcript.cards.front());
        if shown.is_some_and(|card| card.ticket == ticket)
            && let Some(native) = self.drawer.native.get_mut(&subject)
        {
            native.decision = Some((ticket, reply, client));
        } else {
            let _ = reply.send(crate::control::error("requires an active, unsnoozed turn with no pending card"));
        }
    }

    /// A message, an answer or an interrupt the core asked for, to the agent.
    /// False: a message it could not write (no agent, or its pipe broke as it ended).
    pub(crate) fn native_input(&mut self, subject: &Subject, input: NativeInput) -> bool {
        let sends = matches!(input, NativeInput::Send(..));
        let Some(native) = self.drawer.native.get_mut(subject) else { return !sends };
        let input = match input {
            NativeInput::Send(text, images) => Input::Send { text, images },
            NativeInput::Interrupt => Input::Interrupt,
            NativeInput::SetModel(model) => Input::SetModel { model },
            NativeInput::ReadLimits => Input::ReadLimits,
            NativeInput::Answer { ticket: n, allow, message } => {
                if native.reply_decision(n, serde_json::json!({"ok": true, "declined": true})) {
                    return true;
                }
                let answer = if allow { Answer::Allow } else { Answer::Deny { message } };
                let Some(ticket) = native.take(n) else { return true };
                Input::Answer { ticket, answer }
            }
            NativeInput::Answers { ticket: n, answers } => {
                if let Some(choice) = answers.first()
                    && native.reply_decision(n, serde_json::json!({
                        "ok": true, "declined": false, "option": choice.options.first().map(|i| i + 1), "other": choice.other,
                    }))
                {
                    return true;
                }
                let Some(ticket) = native.take(n) else { return true };
                Input::Answer { ticket, answer: Answer::Questions(answers) }
            }
        };
        // The limits' read is ours: one that fails is not the user's to know.
        let quiet = matches!(input, Input::ReadLimits);
        if let Err(err) = native.driver.send(input)
            && !quiet
        {
            self.broke(err.to_string());
            return !sends;
        }
        true
    }

    /// A btw's question to the agent, beside its turn. `BtwFailed` if it could not be sent.
    pub(crate) fn side_question(
        &mut self,
        subject: &Subject,
        id: u64,
        question: &str,
        history: &[(String, String)],
    ) -> Option<Action> {
        let input = Input::SideQuestion { id, question: question.to_string(), history: history.to_vec() };
        let sent = self.drawer.native.get(subject).map(|native| native.driver.send(input));
        (!matches!(sent, Some(Ok(())))).then(|| Action::BtwFailed { task: subject.clone(), id })
    }

    /// Takes what each native agent said since the last tick to the core, and tells it of an
    /// agent that ended. Lays out the replies that changed.
    pub(crate) fn sync_native(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut news: Vec<(Subject, Vec<Event>)> = Vec::new();
        // What came of side questions: beside the transcript, never in it.
        let mut sides: Vec<Action> = Vec::new();
        let mut ended = Vec::new();
        let mut details = Vec::new();
        for (subject, native) in &mut self.drawer.native {
            // Its process gone, its pass goes: the file too, and the pass is no longer hidden.
            if native.reaped() {
                native.pass = None;
            }
            let mut events = Vec::new();
            if let Some((ticket, _, _)) = native.decision.take_if(|(_, _, client)| {
                use std::os::fd::AsRawFd;
                let mut fd = libc::pollfd { fd: client.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one live fd, checked without blocking the UI.
                unsafe { libc::poll(&mut fd, 1, 0) > 0 && fd.revents & (libc::POLLHUP | libc::POLLERR) != 0 }
            }) {
                events.push(Event::PermissionClosed { ticket });
            }
            while let Ok(said) = native.driver.events().try_recv() {
                let task = subject.clone();
                match said {
                    Said::SideAnswer { id, text, synthetic } => {
                        let plain = Text::new(&crate::markdown::plain_line(text.text()));
                        let text = Text::new(text.text());
                        sides.push(Action::BtwAnswered { task, id, text, plain, synthetic });
                        continue;
                    }
                    Said::SideFailed { id } => {
                        sides.push(Action::BtwFailed { task, id });
                        continue;
                    }
                    Said::Race(race) => {
                        let (name, fields) = race_fields(&task, race);
                        crate::event_log::event(name, fields);
                        continue;
                    }
                    _ => {}
                }
                let mut kept = false;
                if let Said::Exited { stderr, .. } = &said {
                    ended.push(subject.clone());
                    // Its stderr may hold tokens: kept here for the user's click, never in the core.
                    let shown = ottospace_core::transcript::details(stderr.text());
                    kept = !shown.is_empty();
                    details.push((subject.clone(), shown));
                }
                events.extend(translate(native, said, kept));
                if events.len() >= BATCH {
                    break;
                }
            }
            if !events.is_empty() {
                news.push((subject.clone(), events));
            }
        }
        let changed = !news.is_empty() || !ended.is_empty() || !sides.is_empty();
        for (subject, shown) in details {
            self.drawer.looks.entry(subject.clone()).or_default().details = false;
            match shown.is_empty() {
                true => self.drawer.details.remove(&subject),
                false => self.drawer.details.insert(subject, shown),
            };
        }
        for (task, events) in news {
            self.dispatch(Action::AgentEvents { task, events, at: crate::now_ms() }, Origin::System, window, cx);
        }
        for side in sides {
            self.dispatch(side, Origin::System, window, cx);
        }
        for task in ended {
            // A session id it never wrote is not followed: the next click starts a new one.
            let missing = self.session_missing(&task);
            self.drawer.native.remove(&task);
            for action in missing.into_iter().chain([Action::AgentExited { task }]) {
                self.dispatch(action, Origin::System, window, cx);
            }
        }
        // A process stopped for a switch: the core hears it ended only once it has.
        let mut gone = Vec::new();
        self.drawer.stopping.retain_mut(|(subject, stopping)| {
            let done = stopping.gone();
            if done {
                gone.push(subject.clone());
            }
            !done
        });
        for task in gone {
            self.dispatch(Action::AgentExited { task }, Origin::System, window, cx);
        }
        let changed = self.sync_watch(window, cx) || changed;
        let changed = self.sync_follows(window, cx) || changed;
        let changed = self.lay_out() || changed;
        if changed {
            cx.notify();
        }
    }

    /// Parses the replies whose text changed, and reads the local images they and the user's
    /// messages show. True if a picture was read, or a reply's fences gained their grammar's
    /// colours: drawn now.
    fn lay_out(&mut self) -> bool {
        let mut wanted: Vec<(String, Option<String>)> = Vec::new();
        let (images_dir, mut pasted) = (crate::config::images_dir(), Vec::new());
        let shared = crate::config::shared_dir().map(|dir| dir.to_string_lossy().into_owned());
        let mut recoloured = false;
        let subjects: Vec<Subject> = self.drawer.looks.keys().cloned().collect();
        for subject in subjects.iter().chain(&self.model.talk_lane()) {
            let Some(chat) = self.model.chat(subject) else { continue };
            let repo = self.repo_of(subject);
            let look = self.drawer.looks.entry(subject.clone()).or_default();
            let ids: HashSet<u64> = chat.transcript.items().map(|item| item.id).collect();
            look.parsed.retain(|id, _| ids.contains(id));
            for item in chat.transcript.items() {
                if let Some(dir) = &images_dir {
                    pasted.extend(item.entry.images().iter().map(|image| (message_image(dir, image), image.clone())));
                }
                let Entry::Assistant { text, streaming } = &item.entry else { continue };
                // By its revision: a reply replaced in place (a watched file read anew) is parsed again.
                let made = (item.rev, crate::syntax::built());
                if look.parsed.get(&item.id).is_some_and(|(was, _)| *was == made) {
                    continue;
                }
                recoloured |= look.parsed.get(&item.id).is_some_and(|((rev, _), _)| *rev == item.rev);
                let text = ottospace_core::chat_page::settled(text.text(), *streaming);
                let blocks = markdown::parse_reply(text, repo.as_deref(), shared.as_deref());
                images(&blocks, &mut |path| wanted.push((path.to_string(), repo.clone())));
                look.parsed.insert(item.id, (made, Rc::new(blocks)));
            }
        }
        for (path, repo) in wanted {
            self.drawer.thumbs.entry(path.clone()).or_insert_with(|| read_thumb(path, repo));
        }
        // Read message images no transcript on show (nor Quick Look) holds are let go.
        if let Some(dir) = &images_dir {
            let look = self.model.quick_look.as_ref().map_or(&[][..], |look| &look.pictures[..]);
            let kept = |path: &String| {
                !Path::new(path).starts_with(dir) || pasted.iter().any(|(p, _)| p == path) || look.contains(path)
            };
            self.drawer.thumbs.retain(|path, _| kept(path));
            self.drawer.page_thumbs.retain(|path, _| kept(path));
        }
        for (path, image) in pasted {
            self.drawer.thumbs.entry(path.clone()).or_insert_with(|| read_message_image(image.clone()));
            self.drawer.page_thumbs.entry(path).or_insert_with(|| read_page_thumb(image));
        }
        let mut read_one = false;
        for thumb in self.drawer.thumbs.values_mut().chain(self.drawer.page_thumbs.values_mut()) {
            if let Thumb::Reading(read) = thumb
                && let Ok(image) = read.try_recv()
            {
                *thumb = image.map_or(Thumb::None, Thumb::Ready);
                read_one = true;
            }
        }
        read_one || recoloured
    }

    /// Follows the session the core says to watch, read-only, from its file: starts or ends the
    /// reader as the target changes, and gives the core what it read. True if it read anything.
    fn sync_watch(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let target = self.model.watch_target();
        // History's look keeps no copies of its images (`kept_images`): a change of look starts again.
        let images = |subject: &Subject| !self.model.history_inspects(subject);
        let same = |watch: &Watch| {
            target.as_ref().is_some_and(|(subject, ..)| *subject == watch.subject && images(subject) == watch.images)
        };
        if self.drawer.watch.as_ref().is_some_and(|watch| !same(watch)) {
            self.drawer.watch = None;
        }
        if let (None, Some((subject, runner, id, cwd))) = (&self.drawer.watch, target) {
            let images = images(&subject);
            self.drawer.watch =
                crate::config::session_dirs().map(|dirs| Watch::start(subject, runner, id, cwd, dirs, images));
        }
        let Some(watch) = &self.drawer.watch else { return false };
        let following = watch.following();
        let turned = watch.told.replace(following) != following;
        let events: Vec<Event> = watch.read.try_iter().flatten().collect();
        if events.is_empty() {
            return turned;
        }
        let task = watch.subject.clone();
        // Built again from the start: rows opened in what was built before are other rows now.
        if events.contains(&Event::WatchFromStart)
            && let Some(look) = self.drawer.looks.get_mut(&task)
        {
            (look.open, look.groups, look.parsed) = (HashSet::new(), HashSet::new(), HashMap::new());
        }
        self.dispatch(Action::AgentEvents { task, events, at: crate::now_ms() }, Origin::System, window, cx);
        true
    }

    /// Follows, by their files, the sessions the code cities on show and the kept Terminal-view
    /// conversations follow (`session_follows`):
    /// starts and ends a reader as they change, and gives the core what each read. True if one
    /// read anything.
    fn sync_follows(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        // No page to draw them (Chromium off): only the cities' follows.
        let wanted = if self.chat_page_on() { self.model.session_follows() } else { self.model.city_follows() };
        let key = |runner: &ottospace_core::runner::RunnerId, id: &str| (runner.name().to_string(), id.to_string());
        let keys: Vec<(String, String)> = wanted.iter().map(|(runner, id, _)| key(runner, id)).collect();
        self.drawer.follows.retain(|k, _| keys.contains(k));
        for (runner, id, cwd) in wanted {
            let k = key(&runner, &id);
            if self.drawer.follows.contains_key(&k) {
                continue;
            }
            // Its config folders, read for each new reader (`ConfigDirs` is no `Clone`).
            if let Some(dirs) = crate::config::session_dirs() {
                let subject = Subject::Session { runner: k.0.clone(), id: id.clone() };
                self.drawer.follows.insert(k, Watch::start(subject, runner, id, cwd, dirs, false));
            }
        }
        let read: Vec<((String, String), Vec<Event>)> = (self.drawer.follows.iter())
            .map(|(k, watch)| (k.clone(), watch.read.try_iter().flatten().collect::<Vec<_>>()))
            .filter(|(_, events)| !events.is_empty())
            .collect();
        let any = !read.is_empty();
        for ((runner, id), events) in read {
            self.dispatch(
                Action::SessionEvents { runner, id, events, at: crate::now_ms() },
                Origin::System,
                window,
                cx,
            );
        }
        any
    }

    /// The repository a conversation's links and images may be in, and its agent runs in.
    pub(crate) fn repo_of(&self, subject: &Subject) -> Option<String> {
        match subject {
            Subject::Task(id) => self.model.tasks.get(*id)?.repo.clone(),
            Subject::Session { runner, id } => self.model.session_repo(runner, id),
        }
    }

    /// The user saw card `ticket` of `of`: what is on show, the page or the native drawer, drew it,
    /// in this run of its agent.
    fn card_drawn(&self, of: &Subject, ticket: u64) -> bool {
        let Some(chat) = self.model.chat(of) else { return false };
        // The editor's body draws the card natively; else the page, where it is the one to draw it.
        let lane = self.model.talk_lane().filter(|_| !self.model.editor_shown());
        let paged = lane.as_ref().is_some_and(|lane| self.chat_page_draws(lane));
        // Under its cover nobody sees the page's card.
        if paged && !lane.is_some_and(|lane| self.chat_page_footed(&lane)) {
            return false;
        }
        let page = self.drawer.page.borrow();
        saw_card(paged, self.drawer.carded.borrow().as_ref(), page.drawn_card(), &(of.clone(), chat.run, ticket))
    }

    /// A click on the native card: for the card it was drawn on, in that run of its agent.
    fn card_act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if action.card().is_some_and(|(of, ticket)| self.card_drawn(of, ticket)) {
            self.dispatch(action, self.input, window, cx);
        }
    }

    /// The card on show the user saw: what a control's label or a client's test presses.
    pub(crate) fn drawn_card(&self) -> Option<(Subject, u64)> {
        let chat = self.model.shown_chat()?;
        let card = (chat.subject.clone(), chat.transcript.cards.front()?.ticket);
        self.card_drawn(&card.0, card.1).then_some(card)
    }

    /// A key while a native conversation has the keyboard. Only the user's: a client's key
    /// reaches nothing here, as in the terminal.
    pub(crate) fn chat_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(chat) = self.model.shown_draft_chat() else { return };
        let subject = chat.subject.clone();
        let (key, mods) = (&event.keystroke.key, crate::mods(event.keystroke.modifiers));
        // ↵ held on a question card: one answer, not the next tab's and Send's too.
        // Nor, on the `@` dropdown or the tag it just finished, the send of a tag alone.
        if event.is_held && key == "enter" && (chat.form().is_some() || self.model.mention_holds()) {
            return cx.stop_propagation();
        }
        // Esc held: one press. Its repeat would back out of a sub-agent, then stop the turn.
        if key == "escape" && (event.is_held || ottospace_mac::window::key_repeating()) {
            return cx.stop_propagation();
        }
        // A shown suggestion's ⇥ or ⌥1–3 first (`suggestion_key`); else the key's own.
        // ↑ edits the last queued only where the page draws the composer (`queue_key`).
        let footed = self.model.talk_lane().is_some_and(|lane| self.chat_page_footed(&lane));
        let queued = || self.model.queue_key(key, mods).filter(|_| footed);
        // The `@` dropdown's ↑ ↓ ↵ ⇥ Esc before all (`mention.rs`).
        let suggested = || self.model.suggestion_key(key, mods);
        let what = self.model.mention_key(key, mods).or_else(suggested).or_else(queued);
        let what = what.map_or_else(|| chat.key(key, mods), Key::Act);
        // A feature that is off has no key: ⌘⇧K goes on to its binding without `side_questions`.
        let what = match what {
            Key::Act(action) if self.model.disabled(&action).is_some() => Key::Pass,
            // A card not drawn yet takes no key: it was meant for what was on show.
            Key::Act(action) if action.card().is_some_and(|(of, ticket)| !self.card_drawn(of, ticket)) => Key::Swallow,
            what => what,
        };
        // Timed from here to its echo drawn (`chat_page::Sent::echoes`), the page's or the field's.
        self.drawer.page.borrow_mut().keyed(std::time::Instant::now());
        crate::chat_trace::mark("key", || serde_json::json!({}));
        if self.transcript_escape(key, mods) {
            cx.notify();
            return cx.stop_propagation();
        }
        let key = what;
        // Typing goes to the composer: the keys are no longer the transcript's.
        let took = matches!(key, Key::Act(Action::Brief { does: summary::Act::Take(_), .. }));
        if (took || matches!(key, Key::Field | Key::Newline | Key::Act(Action::BtwOpen)))
            && let Some(look) = self.drawer.looks.get_mut(&subject)
        {
            look.select.keys = false;
        }
        match key {
            Key::Pass => return,
            Key::Act(action) => drop(self.dispatch(action, self.input, window, cx)),
            Key::Newline => {
                let edit = ottospace_core::edit::Edit::Replace { range: None, text: "\n".into() };
                self.dispatch(Action::FieldEdit { edit }, self.input, window, cx);
            }
            Key::Field => {
                // Typed text comes by the input method; an editing key is the field's.
                if !self.field_key(event, window, cx) {
                    return;
                }
            }
            Key::Swallow => {}
        }
        cx.stop_propagation();
    }

    /// A click on a link: a web page in a pane (⌘: the default browser), an HTML file in a pane, a file of
    /// the repository (or of the viewed file's folder) revealed in Finder; with ⌘ (`cmd`), a text
    /// or markdown file opens in the viewer instead (`viewer::opens_on_click`). Only the user's
    /// click, and only what `links::target` gave; a file is checked again with its links
    /// resolved, so a symlink cannot lead out of the folder.
    pub(crate) fn open_link(
        &mut self,
        of: &Links,
        target: &Target,
        cmd: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.input != Origin::User {
            self.error = Some("only the user's click opens a link".into());
            return;
        }
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        match target {
            // The core decides, as for a terminal's link: a pane beside, or with ⌘ the browser.
            // A local HTML file too, as if typed in a web pane's address: never the browser.
            Target::Web(_) | Target::Page(_) => {
                self.drawer.opened.push("web");
                let pane = match of {
                    Links::File { pane, .. } => Some(*pane),
                    Links::Chat(_) => None,
                };
                let (url, browser) = match target {
                    Target::Web(url) => (url.clone(), cmd),
                    Target::Page(path) | Target::File(path) => (path.clone(), false),
                };
                drop(self.dispatch(Action::LinkOpen { url, pane, browser }, Origin::User, window, cx));
            }
            Target::File(path) => {
                let real = std::fs::canonicalize(path).ok();
                let root = match of {
                    Links::Chat(subject) => self.repo_of(subject),
                    Links::File { dir, .. } => Some(dir.clone()),
                };
                let root = root.and_then(|root| std::fs::canonicalize(root).ok());
                match real.zip(root).filter(|(real, root)| real.starts_with(root)) {
                    Some((real, _)) if cmd && ottospace_core::viewer::opens_on_click(&real.to_string_lossy()) => {
                        self.drawer.opened.push("viewer");
                        let path = real.to_string_lossy().into_owned();
                        // A viewer's link goes to the viewer it opened, beside it.
                        let (beside, reuse) = match of {
                            Links::File { pane, .. } => (Some(*pane), true),
                            Links::Chat(_) => (None, false),
                        };
                        let open = Action::OpenFile {
                            path,
                            axis: ottospace_core::Axis::Right,
                            beside,
                            reuse,
                            at: None,
                            owner: None,
                            tab: false,
                        };
                        self.dispatch(open, Origin::User, window, cx);
                    }
                    Some((real, _)) => {
                        self.drawer.opened.push("file");
                        if !test {
                            cx.reveal_path(&real);
                        }
                    }
                    None => self.error = Some("that file is not in the task's repository".into()),
                }
            }
        }
        cx.notify();
    }

    /// The file a call read or wrote, opened beside as the user's click: any folder, as the call named it.
    /// Row `id`'s, by its click or sneak label.
    pub(crate) fn open_call_file(&mut self, subject: &Subject, id: u64, window: &Window, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            self.error = Some("only the user's click opens a file".into());
            return cx.notify();
        }
        let repo = self.repo_of(subject);
        let path = self.model.kept_transcript(subject).and_then(|transcript| {
            let item = transcript.items().find(|item| item.id == id)?;
            let Entry::Tool { gist: Some(gist), .. } = &item.entry else { return None };
            gist.file(repo.as_deref()).map(str::to_string)
        });
        let Some(path) = path else { return };
        if let Some(why) = crate::viewer::open_refusal(&path) {
            self.error = Some(why.into());
            return cx.notify();
        }
        self.drawer.opened.push("viewer");
        let open = Action::OpenFile {
            path,
            axis: ottospace_core::Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        self.dispatch(open, Origin::User, window, cx);
        cx.notify();
    }

    /// The wheel over the transcript: scrolled up, it stays; back at the bottom, it follows again.
    /// The user scrolled the transcript: `up`, back from the latest, leaves it however little
    /// (a trackpad's first points are fewer than `LATEST`, and the next frame would pin it back),
    /// when there is anything to leave it for.
    fn chat_wheel(&mut self, subject: &Subject, up: bool, cx: &mut Context<Self>) {
        if let Some(look) = self.drawer.looks.get_mut(subject) {
            let extent = extent(&look.scroll, Axis::Down);
            look.away = (up && extent.content > extent.viewport) || extent.beyond(LATEST).1;
        }
        cx.notify();
    }

    fn chat_latest(&mut self, subject: &Subject, cx: &mut Context<Self>) {
        if let Some(look) = self.drawer.looks.get_mut(subject) {
            look.away = false;
            look.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(crate) fn toggle_context(&mut self, subject: &Subject, cx: &mut Context<Self>) {
        let look = self.drawer.looks.entry(subject.clone()).or_default();
        look.context = !look.context;
        cx.notify();
    }

    /// A dot before the first message for what ottospace added to the agent's run beside the
    /// user's words (`agents::Added`); a click lists it. Nothing of the list is built while shut.
    pub(crate) fn context_dot(
        &self,
        subject: &Subject,
        key: &str,
        added: &agents::Added,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.context);
        let control = format!("chat-context:{key}");
        let count = added.count();
        let dot = div()
            .id(ElementId::Name(control.clone().into()))
            .flex()
            .items_center()
            .gap_1p5()
            .cursor_pointer()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().size(px(6.)).rounded_full().bg(rgb(theme::MUTED)))
            .child(format!("ottospace context · {count}"))
            .child(self.controls.mark(control))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("What ottospace added for the agent".into()))))
            .on_click(cx.listener({
                let subject = subject.clone();
                move |this, _, _, cx| this.toggle_context(&subject, cx)
            }));
        let list = open.then(|| {
            // Whole widths, so a long value wraps under its label instead of running off the drawer.
            let small = |text: String| div().w_full().min_w_0().text_xs().child(text);
            let via = match added.via {
                agents::Via::Server => "the MCP server's instructions",
                agents::Via::SystemPrompt => "its system prompt",
                agents::Via::Nowhere => "nowhere",
            };
            let guidance = added.guidance.clone().map(|text| {
                let said = div().w_full().min_w_0().flex().flex_col().child(small(format!("in {via}")));
                let said = said.child(muted(text).w_full().min_w_0());
                crate::ui::dialog::row("Guidance", said)
            });
            let tools = (!added.tools.is_empty()).then(|| {
                crate::ui::dialog::row("MCP server", small(format!("ottospace_task: {}", added.tools.join(", "))))
            });
            let brief = added
                .briefed
                .then(|| crate::ui::dialog::row("Brief", small("its file, named in the first message".into())));
            let skills = (!added.skills.is_empty())
                .then(|| crate::ui::dialog::row("Skills", small(format!("asked for: {}", added.skills.join(", ")))));
            let sent =
                crate::ui::dialog::row("Sent", small("`Task: ` before your words, the tags read out of them".into()));
            let folder = added.folder.clone().map(|folder| crate::ui::dialog::row("Folder", small(folder)));
            let routine = added
                .authoring
                .then(|| crate::ui::dialog::row("Routine", small("how to write one, in its instructions".into())));
            let rows = div().flex().flex_col().gap_1().pl_3().child(sent).children(guidance).children(tools);
            rows.children(brief).children(skills).children(folder).children(routine)
        });
        div().flex().flex_col().gap_1().child(dot).children(list).into_any_element()
    }

    pub(crate) fn toggle_row(&mut self, subject: &Subject, id: u64, cx: &mut Context<Self>) {
        let open = &mut self.drawer.looks.entry(subject.clone()).or_default().open;
        if !open.remove(&id) {
            open.insert(id);
        }
        cx.notify();
    }

    /// Opens or closes the group with row `id`: every row's id kept, so it stays open when its
    /// first is dropped. Closed, its rows are closed too: a row opened keeps a group open.
    pub(crate) fn toggle_group(&mut self, subject: &Subject, id: u64, cx: &mut Context<Self>) {
        crate::chat_trace::mark("toggle", || serde_json::json!({ "id": id }));
        // A call's board: no transcript's row.
        if id == ottospace_core::model::lanes::BOARD {
            let look = self.drawer.looks.entry(subject.clone()).or_default();
            if !look.groups.remove(&id) {
                look.groups.insert(id);
            }
            return cx.notify();
        }
        // A kept Terminal-view one's: the transcript its page draws (`kept_transcript`).
        let Some(transcript) = self.model.kept_transcript(subject) else { return };
        let all = ottospace_core::transcript::drawn(transcript.items().collect());
        let look = self.drawer.looks.entry(subject.clone()).or_default();
        let groups = ottospace_core::transcript::groups(&all, |id| look.opened(id));
        let Some(group) = groups.iter().find(|group| all[group.items.clone()].iter().any(|item| item.id == id)) else {
            return;
        };
        let ids: Vec<u64> = all[group.items.clone()].iter().map(|item| item.id).collect();
        crate::chat_trace::mark("toggle_open", || serde_json::json!({ "open": !group.open }));
        if group.open {
            look.groups.retain(|id| !ids.contains(id));
            look.open.retain(|id| !ids.contains(id));
        } else {
            look.groups.extend(ids);
        }
        cx.notify();
    }

    /// The conversation drawn natively: the transcript, the working row, the first card, the composer.
    pub(crate) fn chat_body(&self, subject: &Subject, cx: &mut Context<Self>) -> AnyElement {
        let Some(chat) = self.model.chat(subject) else {
            let dock = self.asks_dock(subject, cx);
            return div().flex_1().min_h_0().flex().flex_col().justify_end().children(dock).into_any_element();
        };
        let t = &chat.transcript;
        let key = crate::talk::key(subject);
        // Its page stopped (`web::PageStop`): why, in place of the conversation.
        if self.chat_page_held().as_ref() == Some(subject)
            && let Some(stop) = self.page_stop_at(None)
        {
            // The transcript's place only: its cards and composer stay native, the user's to answer.
            let rows = self.page_stop_body(None, stop, cx);
            return self.chat_frame(subject, chat, rows, Vec::new(), cx);
        }
        // The page draws the whole of it, the composer too; native stay the context dot (with the
        // page's header it is over the page: `chat_page_body`), the watch banner and an ended agent's
        // details. Until the page is laid out it takes the keys all the same, under its cover.
        if self.chat_page_draws(subject) {
            let page = self.chat_page_body(subject, cx).unwrap_or_else(|| {
                let input = self.page_input("talk", None, None, false, cx);
                div().relative().flex_1().min_h_0().child(input).into_any_element()
            });
            let watching = (t.watched && !t.live).then(|| self.watch_banner(subject, cx));
            let drilled = chat.drilled().is_some() || self.chat_page_heads(subject);
            let context =
                chat.added.as_ref().filter(|_| !drilled).map(|added| self.context_dot(subject, &key, added, cx));
            return div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .children(watching)
                .children(context.map(|dot| div().px_3().pt_2().child(dot)))
                .child(page)
                .children(self.chat_ended(subject, chat, cx))
                .children(self.chat_cover(subject, cx))
                .into_any_element();
        }
        // No Chromium to draw it: why, in the transcript's place. Its cards and composer stay native.
        if let Some((why, again)) = self.web.off() {
            let rows = self.chromium_off_body(why, again, cx);
            let restart = chat.drilled().is_none().then(|| self.restart_line(subject, cx)).flatten();
            let restart = restart.map(|line| div().px_3().py_1().child(line).into_any_element());
            let working = self.chat_working(subject, chat).map(IntoElement::into_any_element);
            return self.chat_frame(subject, chat, rows, restart.into_iter().chain(working).collect(), cx);
        }
        self.chat_body_native(subject, chat, cx)
    }

    /// A call's board, natively: its head (a click folds it), its steps, each post in its writer's colour.
    fn board_native(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        use ottospace_core::board::StepState;
        use ottospace_core::model::lanes::BOARD;
        let toggled = self.drawer.looks.get(subject).is_some_and(|look| look.opened(BOARD));
        let (open, board) = self.model.board_on_show(subject, toggled)?;
        let (of, key) = (subject.clone(), crate::talk::key(subject));
        let what = board.what.into_iter().map(|(text, colour)| {
            div().whitespace_nowrap().when_some(colour, |d, colour| d.text_color(rgb(hex(&colour)))).child(text)
        });
        let head = div()
            .id("chat-board")
            .flex()
            .flex_wrap()
            .gap_x_2()
            .cursor_pointer()
            .text_sm()
            .child(muted(if open { "▾" } else { "▸" }.to_string()))
            .child(div().flex_1().min_w(px(120.)).flex().children(what))
            .child(muted(format!("{} · {}", board.meta, board.time)))
            .child(self.controls.mark(format!("chat-group:{key}:{BOARD}")))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(&of, BOARD, cx)));
        let card = div().rounded_md().border_1().border_color(rgb(theme::BORDER)).px_2().py_1().child(head);
        if !open {
            return Some(card);
        }
        let steps = board.steps.into_iter().map(|step| {
            let colour = match step.state {
                StepState::Done => theme::PICK,
                StepState::On => theme::PRIMARY,
                StepState::Todo => theme::BORDER_STRONG,
            };
            div().flex_1().min_w_0().border_t_2().border_color(rgb(colour)).child(muted(step.name))
        });
        let posts = board.posts.into_iter().map(|post| {
            let n = post.n.map(|n| format!("#{n} ")).unwrap_or_default();
            let to = post.to.map(|to| format!(" → {to}")).unwrap_or_default();
            message_card(
                &post.colour,
                format!("{n}{}{to}", post.who),
                Some(post.status.into()),
                None,
                clean(&post.text),
            )
        });
        let note = board.note.map(muted);
        Some(
            card.flex().flex_col().gap_2().child(div().flex().gap_1p5().children(steps)).children(posts).children(note),
        )
    }

    /// The conversation drawn natively, every part of it.
    fn chat_body_native(&self, subject: &Subject, chat: &chat::Chat, cx: &mut Context<Self>) -> AnyElement {
        self.native_chats.set(self.native_chats.get() + 1);
        let t = &chat.transcript;
        let key = crate::talk::key(subject);
        self.drawer.texts.begin(subject);
        let look = self.drawer.looks.get(subject);
        let scroll = look.map(|look| look.scroll.clone()).unwrap_or_default();
        let away = look.is_some_and(|look| look.away);
        if !away {
            scroll.scroll_to_bottom();
        }
        let dropped = (t.dropped > 0)
            .then(|| muted(format!("{} earlier entries are not kept here; the session's file has them.", t.dropped)));
        let context = chat.added.as_ref().map(|added| self.context_dot(subject, &key, added, cx));
        // A sub-agent's view: its own calls alone.
        let drilled = chat.drilled().map(|face| face.id.clone());
        let unpaused = self.model.lane_unpaused(subject);
        let mine = |item: &&ottospace_core::transcript::Item| match (&drilled, &item.entry) {
            (None, Entry::Notice(ottospace_core::transcript::Notice::Paused)) => !unpaused,
            (None, _) => true,
            (Some(id), Entry::Tool { parent: Some(of), .. }) => of == id,
            _ => false,
        };
        let all = ottospace_core::transcript::drawn(t.items().filter(mine).collect());
        // A closed group's rows are not drawn: its head stands for them.
        // A sub-agent's view: its calls as rows (`chat_page::view` decides the same).
        let groups = match &drilled {
            Some(_) => Vec::new(),
            None => ottospace_core::transcript::groups(&all, |id| look.is_some_and(|look| look.opened(id))),
        };
        let in_group = |n: usize| groups.iter().find(|group| group.items.contains(&n));
        // A run of uses of an app pane is one row, at its first.
        let uses = ottospace_core::transcript::uses(&all);
        let used = |n: usize| uses.iter().find(|run| run.items.contains(&n));
        let joined =
            |n: usize| used(n).and_then(|run| all[run.items.clone()].iter().map(|item| item.rev).max()).unwrap_or(0);
        let (at, items): (Vec<usize>, Vec<&Item>) = all
            .iter()
            .enumerate()
            .filter(|(n, _)| in_group(*n).is_none_or(|group| group.open))
            .filter(|(n, _)| used(*n).is_none_or(|run| run.items.start == *n))
            // What waits for the user is docked over the composer alone (`asks_dock`).
            .filter(|(_, item)| !ottospace_core::chat_page::held_at_foot(&self.model, subject, item))
            .map(|(n, i)| (n, *i))
            .unzip();
        let mut heads = groups.iter().peekable();
        // An open group's card, gathering its rows: drawn whole, never standing in.
        let mut card: Option<(&Group, Vec<AnyElement>)> = None;
        // Rows far from the view stand in at their last height: a frame lays out what is seen.
        let was = look.map(|look| look.rows.borrow().clone()).unwrap_or_default();
        let view = scroll.bounds();
        let size = (f32::from(view.size.width), f32::from(view.size.height));
        let opened = |id: u64| look.is_some_and(|look| look.open.contains(&id));
        let last: HashMap<u64, (usize, RowLook)> = (was.size == size && was.drilled == drilled)
            .then(|| was.placed.iter().map(|(id, at, row)| (*id, (*at, *row))).collect())
            .unwrap_or_default();
        // As it was: the same look, at its place then. Else not measured.
        let rows: Vec<ottospace_core::shown_rows::Laid> = items
            .iter()
            .zip(&at)
            .map(|(item, n)| {
                let look = (item.look(), opened(item.id), joined(*n));
                let (at, _) = last.get(&item.id).filter(|(_, row)| *row == look)?;
                let b = scroll.bounds_for_item(*at)?;
                Some((f32::from(b.top() - view.top()), f32::from(b.size.height)))
            })
            .collect();
        // Following the latest, the view is the foot (`scroll_to_bottom` moves it at prepaint).
        let foot = rows.iter().flatten().map(|(at, tall)| at + tall).fold(0., f32::max);
        let top = if away { f32::from(-scroll.offset().y) } else { (foot - size.1).max(0.) };
        let shown = ottospace_core::shown_rows::shown(&rows, (top, size.1), LAST_ROWS);
        self.drawer.texts.retain(subject, &items.iter().map(|item| item.id).collect());
        let before = usize::from(dropped.is_some()) + usize::from(context.is_some() && drilled.is_none());
        let (mut children, mut placed) = (Vec::new(), Vec::new());
        for (((item, shown), row), n) in items.iter().zip(shown).zip(&rows).zip(&at) {
            if let Some((group, rows)) = card.take_if(|(group, _)| !group.items.contains(n)) {
                children.push(self.group_card(subject, &key, all[group.items.start].id, group, &all, rows, cx));
            }
            while let Some(group) = heads.next_if(|group| group.items.start <= *n) {
                match group.open {
                    true => card = Some((group, Vec::new())),
                    false => children.push(self.group_card(
                        subject,
                        &key,
                        all[group.items.start].id,
                        group,
                        &all,
                        vec![],
                        cx,
                    )),
                }
            }
            if let Some((_, rows)) = card.as_mut() {
                rows.push(self.drawer.texts.row(subject, item.id));
                rows.push(self.chat_item(subject, &key, item, cx));
                continue;
            }
            // Only a row whose texts are kept stands in: ⌘A and ⌘C still take all of them.
            let stand = row.filter(|_| !shown && self.drawer.texts.kept(subject, item.id));
            placed.push((
                item.id,
                before + children.len() + usize::from(stand.is_none()),
                (item.look(), opened(item.id), joined(*n)),
            ));
            match stand {
                Some((_, height)) => children.push(self.drawer.texts.stand_in(item.id, px(height))),
                None => {
                    children.push(self.drawer.texts.row(subject, item.id));
                    children.push(match used(*n) {
                        Some(run) => self.uses_row(subject, &key, item.id, run, cx),
                        None => self.chat_item(subject, &key, item, cx),
                    });
                }
            }
        }
        if let Some((group, rows)) = card {
            children.push(self.group_card(subject, &key, all[group.items.start].id, group, &all, rows, cx));
        }
        for group in heads {
            children.push(self.group_card(subject, &key, all[group.items.start].id, group, &all, vec![], cx));
        }
        if let Some(look) = look {
            look.rows.replace(Rows { placed, size, drilled: drilled.clone() });
        }
        let list = div()
            .id(ElementId::Name(format!("chat-scroll:{key}").into()))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .children(dropped)
            .children(context.filter(|_| drilled.is_none()))
            .children(self.board_native(subject, cx))
            .children(children)
            .child(self.drawer.texts.rows_end())
            .children(drilled.is_none().then(|| self.restart_line(subject, cx)).flatten())
            .children((t.unread_lines() > 0).then(|| self.chat_unread(subject, t, cx)))
            .on_scroll_wheel(cx.listener({
                let subject = subject.clone();
                move |this, e: &ScrollWheelEvent, window, cx| {
                    // Up, and mostly up: a sideways swipe over a code block leaves the latest alone.
                    let d = e.delta.pixel_delta(window.line_height());
                    let up = d.y > px(0.) && d.y.abs() > d.x.abs();
                    this.chat_wheel(&subject, up, cx)
                }
            }))
            // A press selects text, as in a text field; one elsewhere takes the keys from it.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let subject = subject.clone();
                    move |this, event: &MouseDownEvent, _, cx| this.transcript_press(&subject, event, cx)
                }),
            )
            .on_mouse_down_out(cx.listener({
                let subject = subject.clone();
                move |this, _: &MouseDownEvent, _, _| this.transcript_leave(&subject)
            }))
            .child(self.transcript_listener(subject, cx));
        // A drag or a page of the bar leaves the latest, as a wheel does.
        let (this, who) = (cx.entity().downgrade(), subject.clone());
        let moved = move |cx: &mut gpui::App| drop(this.update(cx, |this, cx| this.chat_wheel(&who, false, cx)));
        let bar = self.bars.follow(
            &format!("chat:{key}"),
            Axis::Down,
            &scroll,
            // On its latest within `LATEST`, as `chat_wheel` says: no fade at its foot then. In a
            // see-through pane, as see-through (`city_behind`).
            Fade { within: LATEST, through: self.talk_through(subject), ..Fade::to(theme::BACKGROUND) },
            !away,
            moved,
        );
        let latest = away.then(|| {
            let subject = subject.clone();
            self.talk_button("chat-latest", "↓ Jump to latest", "Back to the newest message")
                .on_click(cx.listener(move |this, _, _, cx| this.chat_latest(&subject, cx)))
        });
        let latest = latest.map(|button| div().flex().justify_center().py_0p5().child(button).into_any_element());
        let working = self.chat_working(subject, chat).map(IntoElement::into_any_element);
        let rows =
            div().relative().flex_1().min_h_0().min_w_0().flex().flex_col().child(list).child(bar).into_any_element();
        self.chat_frame(subject, chat, rows, latest.into_iter().chain(working).collect(), cx)
    }

    /// The drawer round its transcript (`rows`: native, or the page): the watch banner
    /// above, the open brief under it, then `under`, the summary, the card, the ended line and the
    /// composer. One place: both renderers get every part.
    fn chat_frame(
        &self,
        subject: &Subject,
        chat: &chat::Chat,
        rows: AnyElement,
        under: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = &chat.transcript;
        // Its composer and card are whom it writes to: a call's member that asks shows on every tab.
        let to = self.model.addressed(&self.model.hosted(subject));
        let foot = self.model.chat(&to).unwrap_or(chat);
        // The open brief takes its own room under the transcript, which ends above it (`brief_panel`).
        let brief = subject.task().filter(|id| self.model.brief_open(*id)).and_then(|id| self.brief_panel(id, cx));
        let list = div().relative().flex_1().min_h_0().min_w_0().flex().flex_col().child(rows);
        let watching = (t.watched && !t.live).then(|| self.watch_banner(subject, cx));
        // As wide as the drawer, never wider: text wraps, code scrolls sideways.
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .children(watching)
            .child(list)
            .children(subject.task().and_then(|id| self.handoff_card(id, cx)))
            .children(brief)
            .children(under)
            .children(self.asks_dock(subject, cx))
            .children(self.chat_summary(subject, chat, cx))
            .children(self.chat_card(&to, foot, cx))
            .children(self.chat_ended(subject, chat, cx))
            .child(self.chat_composer(&to, foot, cx))
            .into_any_element()
    }

    /// Lines the runner sent that no rule reads: counted, their kinds (labels) on a click.
    fn chat_unread(
        &self,
        subject: &Subject,
        t: &ottospace_core::transcript::Transcript,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.unread);
        let n = t.unread_lines();
        // Diagnostics, not conversation: a small mark at the end, its words on hover and click.
        let tip: gpui::SharedString =
            format!("{n} line{} from the agent not understood", if n == 1 { "" } else { "s" }).into();
        let subject = subject.clone();
        let kinds = open.then(|| t.unread.iter().map(|(kind, n)| muted(format!("{} × {n}", clean(kind)))));
        div()
            .flex()
            .flex_col()
            .items_end()
            .child(
                div()
                    .id("chat-unread")
                    .relative()
                    .cursor_pointer()
                    .px_1()
                    .rounded_sm()
                    .text_color(gpui::Hsla::from(rgb(theme::MUTED)).opacity(0.7))
                    .hover(|s| s.bg(rgb(theme::SELECTED)))
                    .child(div().text_xs().child(format!("? {n}")))
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                    .child(self.controls.mark("talk:chat-unread".to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let look = this.drawer.looks.entry(subject.clone()).or_default();
                        look.unread = !look.unread;
                        cx.notify();
                    })),
            )
            .children(kinds.into_iter().flatten())
    }

    /// Under a transcript whose agent ended: Show details, which opens the end of its stderr,
    /// cleaned and its tokens hidden. Only on the user's click: it may say what the model must not.
    fn chat_ended(&self, subject: &Subject, chat: &chat::Chat, cx: &mut Context<Self>) -> Option<Div> {
        let t = &chat.transcript;
        if t.live || t.watched {
            return None;
        }
        // Resume and Start are the composer's (`composer_button`): here only its details.
        let details = self.drawer.details.get(subject)?;
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.details);
        let label = if open { "Hide details" } else { "Show details" };
        let who = subject.clone();
        let button = self
            .talk_button("chat-details", label, "What the agent's program printed last (stderr)")
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.input != Origin::User {
                    this.error = Some("only the user's click shows an agent's details".into());
                    return cx.notify();
                }
                let look = this.drawer.looks.entry(who.clone()).or_default();
                look.details = !look.details;
                cx.notify();
            }));
        let body = open.then(|| {
            div()
                .id("chat-details-text")
                .max_h(px(160.))
                .overflow_y_scroll()
                .mt_1()
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::RAISED))
                .children(details.lines().map(code_text))
        });
        let row = div().flex().items_center().gap_1().child(button);
        Some(div().px_3().py_1().flex().flex_col().child(row).children(body))
    }

    /// Over a watched transcript: it is read-only, and Take over goes on with the session here
    /// once it is idle (the user's click: the same as on its row).
    fn watch_banner(&self, subject: &Subject, cx: &mut Context<Self>) -> Div {
        let banner = div()
            .px_3()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED));
        // History's look: nothing to take over.
        if self.model.history_inspects(subject) {
            let line = div().w_full().min_w_0().child("Read-only: from History.");
            return banner.flex_col().items_start().gap_1().child(line).children(self.history_usage_strip(subject));
        }
        let ready = self.model.take_over_ready(subject);
        // Not ready: the line says how, by the runner's spec. One that records its holder
        // (Claude Code) is ready once quit there; one that doesn't (Codex), once idle.
        let held = self.model.runner_of(subject).is_some_and(|r| r.spec().disk.held);
        let (line, tip) = match (ready, held) {
            // No terminal to quit it in: Take over stops it.
            _ if self.model.stray(subject).is_some() => (
                "Read-only: an earlier ottospace left its agent running. Take over stops it and goes on here.",
                "Stop the agent an earlier ottospace left running, and go on with it here",
            ),
            (true, _) => (
                "Read-only: from another terminal. Take over to go on here.",
                "Track it as a task and go on with it here",
            ),
            (false, true) => (
                "Read-only: another terminal runs it. Quit it there to take over here.",
                "Possible once it has quit in the other terminal",
            ),
            (false, false) => (
                "Read-only: another terminal runs it. Take over once it is idle there.",
                "Possible once it is idle in the other terminal",
            ),
        };
        let subject = subject.clone();
        let take = self.talk_button("chat-take-over", "Take over", tip).when(!ready, |b| b.opacity(0.4)).on_click(
            cx.listener(move |this, _, window, cx| {
                // Held by an earlier ottospace's agent: stopped, and gone on with once read free.
                if let Some(stray) = this.model.stray(&subject) {
                    let (runner, id) = (stray.runner.clone(), stray.id.clone());
                    this.dispatch(Action::StrayStop { runner, id }, this.input, window, cx);
                    return;
                }
                if this.model.take_over_ready(&subject) {
                    // A session no task has becomes one, gone on with here (as its card's Take over);
                    // one that cannot be tracked now (hidden, not listed) is gone on with as before.
                    let action = match &subject {
                        Subject::Session { runner, id } if this.model.session_listed(runner, id) => {
                            Action::SessionAdopt { runner: runner.clone(), id: id.clone() }
                        }
                        _ => Action::TalkStart,
                    };
                    this.dispatch(action, this.input, window, cx);
                }
            }),
        );
        banner.child(div().flex_1().min_w_0().child(line)).child(take)
    }

    /// The header's chip on a watched conversation: it follows another process's file, a
    /// message at a time, not streamed. None on one ottospace runs.
    pub(crate) fn watch_chip(&self, subject: &Subject) -> Option<gpui::Stateful<Div>> {
        let t = &self.model.chat(subject)?.transcript;
        // Taken over in a terminal, its transcript stays as watched: the agent is ours now.
        if !t.watched || t.live || self.model.agent_runs(subject) {
            return None;
        }
        let colour = subject.task().and_then(|id| self.model.tasks.get(id)).map(|task| task.colour);
        // Followed now, its file read at the last look; else it says so, never "Watching".
        let following = self.drawer.watch.as_ref().is_some_and(|watch| watch.subject == *subject && watch.following());
        let (label, tip) = match (self.model.watched_ended(subject), self.model.watching(subject) && following) {
            (Some(ended), _) => (
                ended.line(crate::now_ms()),
                "Nothing holds this session now: what shows is its file, read as it was left",
            ),
            (None, true) => (
                "Watching · updates per message".into(),
                "Another process holds this session: each reply shows here once that message is complete",
            ),
            (None, false) => {
                ("Not updating".into(), "ottospace cannot read this session's file now: what shows is as last read")
            }
        };
        Some(
            div()
                .id("talk-watching")
                .relative()
                .flex_none()
                .px_1p5()
                .h(px(18.))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(rgb(theme::identity(colour.flatten())))
                .bg(rgb(theme::SELECTED))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(label)
                .child(self.controls.mark("talk:talk-watching".to_string()))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into())))),
        )
    }

    fn chat_item(&self, subject: &Subject, key: &str, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let id = item.id;
        // A `task_evidence` call: a row of the piece it attached.
        if let Entry::Tool { tool, .. } = &item.entry
            && tool == ottospace_core::evidence::TOOL
            && let Some(row) = self.proof_row(subject, id)
        {
            return self.proof_call(key, id, row, cx);
        }
        if let Some(row) = self.model.call_link(subject, item, self.repo_of(subject).as_deref()) {
            return self.link_call(subject, key, id, row, cx);
        }
        // An agent's message, sent or received: neither a call nor the user's words.
        if let Some(message) = ottospace_core::chat_page::message_row(&self.model, subject, item) {
            return self.message(subject, key, message);
        }
        match &item.entry {
            Entry::User { text, images } => {
                let copy = text.text().to_string();
                // The task's first message: the user's line, its tags as pills in place.
                let asked = self.model.chat(subject).and_then(|chat| chat.asked.as_ref()).filter(|(at, _)| *at == id);
                let words = match asked {
                    Some((_, parts)) => div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x_1()
                        .children(parts.iter().map(|part| match part {
                            // min_w_0: GPUI's min-content text is one unwrapped line; without it a long part overflows.
                            compose::Part::Text(text) => div().min_w_0().child(text.trim().to_string()),
                            compose::Part::Tag { mark, word } => {
                                crate::ui::chip(word.clone(), Some(crate::new_task::tag_color(*mark)))
                            }
                        }))
                        .into_any_element(),
                    None => self.picked_text(Some(subject), &format!("msg:{id}"), text.text()).into_any_element(),
                };
                let body = div()
                    .rounded_md()
                    .bg(rgb(theme::SELECTED))
                    .px_2()
                    .py_1()
                    .text_sm()
                    .child(div().text_xs().text_color(rgb(theme::MUTED)).child("You"))
                    .when(!text.text().trim().is_empty(), |d| d.child(words))
                    .children((!images.is_empty()).then(|| self.message_images(key, id, images, cx)));
                self.with_copy(key, id, body, copy.clone(), copy, cx)
            }
            // Drawn above, by `message_row`.
            Entry::Peer { .. } => div().into_any_element(),
            Entry::Assistant { text, streaming } => {
                let blocks =
                    self.drawer.looks.get(subject).and_then(|look| look.parsed.get(&id)).map(|(_, b)| b.clone());
                let blocks = blocks.unwrap_or_else(|| Rc::new(markdown::parse(text.text(), None)));
                let plain = markdown::plain(&blocks);
                let (at, of) = (format!("{key}:{id}"), Links::Chat(subject.clone()));
                let (pictures, through) = (self.shown_pictures(&blocks), self.talk_through(subject));
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .text_sm()
                    .children(
                        blocks
                            .iter()
                            .enumerate()
                            .map(|(n, block)| self.block(&of, &at, n, block, &pictures, through, cx)),
                    )
                    .children(streaming.then(|| div().text_xs().text_color(rgb(theme::MUTED)).child("…")));
                self.with_copy(key, id, body, plain, text.text().to_string(), cx)
            }
            Entry::Tool { parent, tool, label, detail, state, task, diff, gist, output, .. } => {
                let mark = self.call_mark(subject, state.with(*task));
                // A running clock ticks on the spinner's frames: none while it is still, so no time then.
                let ticks = !self.working_still(subject);
                let time = item.entry.took(crate::now_ms()).filter(|(_, running)| !running || ticks);
                let time = time.map(ottospace_core::transcript::call_time);
                let open = self.drawer.looks.get(subject).is_some_and(|look| look.open.contains(&id));
                // A save to the agent's memory: what and where, its note's words when open.
                let repo = self.repo_of(subject);
                let memory = (tool == ottospace_core::memory::TOOL)
                    .then(|| {
                        let place = repo.as_deref().and_then(|repo| self.model.memory_place(repo));
                        ottospace_core::memory::row(detail.text(), *state, place)
                    })
                    .flatten();
                let row = match (memory, gist) {
                    (Some((line, words)), _) => self.row(subject, key, id, mark, line, &words, time, cx),
                    (None, Some(gist)) => {
                        let line = gist.line(repo.as_deref());
                        let words = match gist.kind {
                            gist::Kind::Command => code_text(&line).truncate().text_color(rgb(theme::TEXT)),
                            _ => div().truncate().child(line),
                        };
                        // A read or written file's path: a click opens it beside, the row stays as it was.
                        let words = match gist.file(repo.as_deref()) {
                            Some(_) => {
                                let (who, control) = (subject.clone(), format!("chat-file:{key}:{id}"));
                                div()
                                    .id(ElementId::Name(control.clone().into()))
                                    .relative()
                                    .min_w_0()
                                    .child(self.controls.mark(control))
                                    .cursor_pointer()
                                    .hover(|style| style.text_color(rgb(theme::TEXT)).underline())
                                    .child(words)
                                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        if !crate::chat_select::dragged(e) {
                                            this.open_call_file(&who, id, window, cx)
                                        }
                                    }))
                                    .into_any_element()
                            }
                            None => words.into_any_element(),
                        };
                        let head = div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(div().flex_none().child(gist.lead(tool)))
                                    .child(div().min_w_0().child(words)),
                            )
                            .children(gist.note().map(|note| div().truncate().opacity(0.75).child(note)));
                        // Open: the command whole and what it printed; another call, its detail.
                        let body = open.then(|| match gist.command() {
                            Some(command) => {
                                // As an agent's stderr is shown: cleaned, credential-shaped parts hidden.
                                let printed = output.as_ref().map(|output| {
                                    let printed = ottospace_core::transcript::details(output.text());
                                    // A tab drawn as four spaces: cut again to what was kept.
                                    ottospace_core::transcript::cut(&printed, gist::MAX_OUTPUT).to_string()
                                });
                                div()
                                    .id(ElementId::Name(format!("chat-row-body:{key}:{id}").into()))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(self.tool_part(subject, key, id, Part::Input, &command, cx))
                                    .children(
                                        printed.map(|out| self.tool_part(subject, key, id, Part::Output, &out, cx)),
                                    )
                            }
                            None => div()
                                .id(ElementId::Name(format!("chat-row-body:{key}:{id}").into()))
                                .child(self.tool_part(subject, key, id, Part::Input, detail.text(), cx)),
                        });
                        self.gist_row(subject, key, id, mark, head, body, time, cx)
                    }
                    (None, None) => {
                        let line = ottospace_core::chat_page::tool_line(tool, label);
                        self.row(subject, key, id, mark, line, detail.text(), time, cx)
                    }
                };
                // A sub-agent's calls sit under the row that started it.
                let row = if parent.is_some() { div().ml_4().child(row).into_any_element() } else { row };
                match diff {
                    Some(diff) => {
                        div().flex().flex_col().gap_1().child(row).child(self.diff_card(subject, key, id, diff, cx))
                    }
                    None => return row,
                }
                .into_any_element()
            }
            Entry::Note { note, text } => {
                // Untrusted words on one line, after fixed ones.
                let words = ottospace_core::chat_page::note_words(text.text());
                let lead = ottospace_core::chat_page::note_lead(*note, words.is_empty());
                div()
                    .id(ElementId::Name(format!("chat-note:{key}:{id}").into()))
                    .flex()
                    .gap_1p5()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(div().flex_none().child(lead))
                    .child(self.picked_text(Some(subject), &format!("note:{id}"), &words).truncate().min_w_0())
                    .into_any_element()
            }
            Entry::AutoDenied { tool, label, reason, detail } => {
                let line = ottospace_core::chat_page::denied_line(reason, tool, label);
                let mark = div().text_color(rgb(theme::ERROR)).child("✕");
                self.row(subject, key, id, mark, line, detail.text(), None, cx)
            }
            Entry::Notice(notice) => match divider(notice) {
                Some((word, tip)) => {
                    let rule = || div().flex_1().h(px(1.)).bg(rgb(theme::BORDER));
                    let line = div().id(ElementId::Name(format!("chat-divider:{key}:{id}").into()));
                    let line = line.flex().items_center().gap_2().text_xs().text_color(rgb(theme::MUTED));
                    let line = line.child(rule()).child(word).child(rule());
                    match tip {
                        Some(tip) => line
                            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                            .into_any_element(),
                        None => line.into_any_element(),
                    }
                }
                None => self
                    .picked_text(Some(subject), &format!("notice:{id}"), &notice_text(notice))
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .into_any_element(),
            },
        }
    }

    /// A run of the task's uses of an app pane: the robot, the app, what it did there in order
    /// (what only read is dimmer), the pane; refused, why, in red; its looks' pictures under it.
    fn uses_row(&self, subject: &Subject, key: &str, id: u64, run: &Uses, cx: &mut Context<Self>) -> AnyElement {
        let text = |part: &str, words: &str| self.picked_text(Some(subject), &format!("{part}:{id}"), words);
        let refused = run.refused.is_some();
        let steps = run.steps.iter().enumerate().map(|(n, step)| {
            let color = if refused || !step.acts { theme::MUTED } else { theme::TEXT };
            let chip = text(&format!("use-step-{n}"), &step.said()).max_w_full().truncate().px_1p5().rounded(px(4.));
            chip.border_1().border_color(rgb(theme::BORDER)).text_color(rgb(color))
        });
        let robot = if refused { theme::ERROR } else { theme::PRIMARY };
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(gpui::svg().path("icons/robot.svg").flex_none().size(px(14.)).text_color(rgb(robot)))
            .child(
                text("use-app", &run.app)
                    .flex_none()
                    .max_w(gpui::relative(0.4))
                    .truncate()
                    .text_color(rgb(theme::TEXT)),
            )
            .child(div().flex().flex_1().min_w_0().flex_wrap().gap_1().children(steps))
            .child(text("use-pane", &format!("pane {}", run.pane)).flex_none());
        let why = run
            .refused
            .as_ref()
            .map(|why| text("use-why", &format!("Refused: {why}")).pl(px(22.)).text_color(rgb(theme::ERROR)));
        let row = div().flex().flex_col().gap_1().min_w_0().px_3().text_xs().text_color(rgb(theme::MUTED));
        let looks: Vec<AnyElement> = run
            .looks
            .iter()
            .map(|look| self.message_images(key, look.id, std::slice::from_ref(&look.image), cx))
            .collect();
        let looks = (!looks.is_empty()).then(|| div().flex().flex_wrap().gap_1p5().pl(px(22.)).children(looks));
        row.child(head).children(why).children(looks).into_any_element()
    }

    /// A call's state as a braille cell: done ⠿ dim, failed ⠿ red, running a spinner.
    fn call_mark(&self, subject: &Subject, state: Call) -> Div {
        let cell = |color| div().font_family(crate::terminal::font_family()).text_color(rgb(color)).child("⠿");
        match state {
            Call::Running => self.spinner(subject),
            Call::Done => cell(theme::PICK).opacity(0.6),
            Call::Failed => cell(theme::ERROR),
        }
    }

    /// A running call's spinner, on the working line's frames (`ui::Sweep`) while it sweeps; still
    /// when it does not (Reduce Motion, waiting on the user, a background shell after its turn).
    fn spinner(&self, subject: &Subject) -> Div {
        self.spinner_glyph(self.working_still(subject))
    }

    /// The braille spinner, turning on the working line's frames unless `still`.
    pub(crate) fn spinner_glyph(&self, still: bool) -> Div {
        let frame = if still { 0 } else { (crate::now_ms() / 100 % 10) as usize };
        let next = self.sweep.now(still).map(|(_, next)| next);
        let glyph = ottospace_core::transcript::SPINNER[frame];
        div()
            .relative()
            .font_family(crate::terminal::font_family())
            .text_color(rgb(theme::PRIMARY))
            .child(glyph.to_string())
            .children(next)
    }

    /// A group as a raised card: its head, its title (else its count), at the right a dot a call
    /// (`transcript::dots`; done green, failed red, a spinner while one runs) beside the count;
    /// open, its rows under a rule. Only the user's click or label opens it.
    #[allow(clippy::too_many_arguments)]
    fn group_card(
        &self,
        subject: &Subject,
        key: &str,
        id: u64,
        group: &Group,
        all: &[&Item],
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = |state| group.calls.iter().filter(|call| **call == state).count();
        let (done, failed, n) = (count(Call::Done), count(Call::Failed), group.calls.len());
        // `6 calls · 48s`: its first call's start to its last's end, or now while one runs.
        let ticks = count(Call::Running) == 0 || !self.working_still(subject);
        let calls = match group.took(all, crate::now_ms()).filter(|_| ticks) {
            Some(ms) => format!("{n} calls · {}", ottospace_core::transcript::lasted(ms)),
            None => format!("{n} calls"),
        };
        let (title, meta) = match &group.title {
            Some(title) => (title.clone(), Some(calls)),
            None => (calls, None),
        };
        let chevron = if group.open { "icons/codicons/chevron-down.svg" } else { "icons/codicons/chevron-right.svg" };
        let dots = |n, color| div().text_color(rgb(color)).child(ottospace_core::transcript::dots(n));
        let meter = div()
            .flex()
            .text_size(px(15.))
            .line_height(px(15.))
            .font_family(crate::terminal::font_family())
            .child(dots(done, theme::PICK).opacity(0.8))
            .child(dots(failed, theme::ERROR))
            .children((count(Call::Running) > 0).then(|| self.spinner(subject)));
        let failures = (failed > 0).then(|| div().text_color(rgb(theme::ERROR)).child(format!("{failed} failed")));
        let (who, control) = (subject.clone(), format!("chat-group:{key}:{id}"));
        let head = div()
            .id(ElementId::Name(control.clone().into()))
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .px_3()
            .py_2()
            .cursor_pointer()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(self.controls.mark(control))
            .child(gpui::svg().path(chevron).flex_none().size(px(14.)).text_color(rgb(theme::MUTED)))
            .child(div().flex_1().min_w_0().truncate().text_sm().text_color(rgb(theme::TEXT)).child(title))
            .child(div().flex().flex_none().items_center().gap(px(10.)).child(meter).children(meta).children(failures))
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                if !crate::chat_select::dragged(e) {
                    this.toggle_group(&who, id, cx)
                }
            }));
        let body = (!rows.is_empty()).then(|| {
            div().flex().flex_col().gap_2().px_3().py_2().border_t_1().border_color(rgb(theme::BORDER)).children(rows)
        });
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(rgb(theme::RAISED))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .rounded(px(8.))
            .child(head)
            .children(body)
            .into_any_element()
    }

    /// A call whose gist shows: its words as the core gave them, its body below while open. A
    /// click (or its sneak label) opens and closes it; only a read or written file's path is a link.
    #[allow(clippy::too_many_arguments)]
    fn gist_row(
        &self,
        subject: &Subject,
        key: &str,
        id: u64,
        mark: Div,
        head: Div,
        body: Option<gpui::Stateful<Div>>,
        time: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subject = subject.clone();
        let control = format!("chat-row:{key}:{id}");
        div()
            .id(ElementId::Name(control.clone().into()))
            .relative()
            .flex()
            .flex_col()
            .child(self.controls.mark(control.clone()))
            // Its head opens and closes it: a click in what it printed leaves it open.
            .child(
                div()
                    .id(ElementId::Name(format!("{control}:head").into()))
                    .flex()
                    .gap_1p5()
                    .min_w_0()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(mark.flex_none())
                    .child(head.flex_1())
                    .children(time.map(call_time))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        if !crate::chat_select::dragged(e) {
                            this.toggle_row(&subject, id, cx)
                        }
                    })),
            )
            .children(body.map(|body| body.ml_4().mt_0p5()))
            .into_any_element()
    }

    /// A tool call as one compact row; a click opens its detail as plain text.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        subject: &Subject,
        key: &str,
        id: u64,
        mark: Div,
        line: String,
        detail: &str,
        time: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.open.contains(&id));
        let body = open.then(|| self.tool_part(subject, key, id, Part::Input, detail, cx).ml_4().mt_0p5());
        let who = subject.clone();
        let control = format!("chat-row:{key}:{id}");
        div()
            .id(ElementId::Name(control.clone().into()))
            .relative()
            .flex()
            .flex_col()
            .child(self.controls.mark(control.clone()))
            // Its head opens and closes it: a click or a drag in its input leaves it open.
            .child(
                div()
                    .id(ElementId::Name(format!("{control}:head").into()))
                    .flex()
                    .gap_1p5()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(mark)
                    .child(div().flex_1().truncate().child(clean(&line)))
                    .children(time.map(call_time))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        if !crate::chat_select::dragged(e) {
                            this.toggle_row(&who, id, cx)
                        }
                    })),
            )
            .children(body)
            .into_any_element()
    }

    /// An open call's input (wrapped: JSON comes pretty-printed) or output (scrolls sideways, as
    /// code does), selectable, with Copy on hover.
    fn tool_part(&self, subject: &Subject, key: &str, id: u64, part: Part, text: &str, cx: &mut Context<Self>) -> Div {
        let (name, tip) = match part {
            Part::Input => ("in", "Copy the call's input (or select part of it and ⌘C)"),
            Part::Output => ("out", "Copy what it printed (or select part of it and ⌘C)"),
        };
        let shown = self.picked_text(Some(subject), &format!("{name}:{id}"), text);
        let shown = match part {
            Part::Input => shown
                .font_family(crate::terminal::font_family())
                .text_xs()
                .min_w_0()
                .text_color(rgb(theme::TEXT))
                .into_any_element(),
            Part::Output => div()
                .id(ElementId::Name(format!("chat-out:{key}:{id}").into()))
                .overflow_x_scroll()
                .child(code_style(shown))
                .into_any_element(),
        };
        let copy = clean(text);
        let word = self.word(
            format!("chat-io-copy:{key}:{id}:{name}"),
            ("Copy", tip),
            move |this, _, cx| this.copy_untrusted(copy.clone(), cx),
            cx,
        );
        let words = crate::words::words("chat-io", false).top(px(-2.)).child(word);
        div().group("chat-io").relative().min_w_0().child(shown).child(words)
    }

    /// An edit's change under its call: each file's path (a click reveals it, if `File::target`
    /// allows), then its lines, −/+ coloured. Plain monospaced text, as the core cut and cleaned it.
    fn diff_card(&self, subject: &Subject, key: &str, id: u64, diff: &Diff, cx: &mut Context<Self>) -> Div {
        let repo = self.repo_of(subject);
        let files = diff.files.iter().enumerate().map(|(n, file)| {
            let target = file.target(repo.as_deref());
            let path = div()
                .id(ElementId::Name(format!("chat-diff-path:{key}:{id}:{n}").into()))
                .min_w_0()
                .truncate()
                .text_color(rgb(theme::TEXT))
                .child(file.shown(repo.as_deref()));
            let path = match target {
                Some(target) => {
                    let of = Links::Chat(subject.clone());
                    path.cursor_pointer().hover(|s| s.text_color(rgb(theme::PRIMARY))).on_click(cx.listener(
                        move |this, e: &gpui::ClickEvent, window, cx| {
                            this.open_link(&of, &target, e.modifiers().platform, window, cx)
                        },
                    ))
                }
                None => path,
            };
            let what = match file.change {
                Change::Add => Some("new file"),
                Change::Delete => Some("deleted"),
                Change::Write => Some("written whole"),
                Change::Edit => None,
            };
            let to = file.to.as_ref().map(|to| format!("→ {}", diff::shown_path(to.text(), repo.as_deref())));
            let header = div()
                .flex()
                .items_center()
                .gap_1p5()
                .px_2()
                .py_0p5()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(path)
                .children(to.map(crate::cut_text))
                .children(what.or(file.all.then_some("every occurrence")).map(|what| div().flex_none().child(what)))
                .child(div().flex_1())
                .child(div().flex_none().text_color(rgb(theme::PICK)).child(format!("+{}", file.added)))
                .child(div().flex_none().text_color(rgb(theme::ERROR)).child(format!("−{}", file.removed)));
            let lines = file.lines.iter().map(|line| {
                let (sign, color) = match line.sign {
                    Sign::Added => ("+", theme::PICK),
                    Sign::Removed => ("−", theme::ERROR),
                    Sign::Context => (" ", theme::MUTED),
                    Sign::Hunk => ("", theme::BORDER_STRONG),
                };
                code_text(&format!("{sign} {}", line.text.text())).text_color(rgb(color))
            });
            let body = div()
                .id(ElementId::Name(format!("chat-diff:{key}:{id}:{n}").into()))
                .overflow_x_scroll()
                .px_2()
                .py_1()
                .children(lines);
            let more = (file.more > 0).then(|| muted(format!("… {} more lines", file.more)).px_2().pb_1());
            div()
                .flex()
                .flex_col()
                .when(n > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
                .child(header)
                .child(body)
                .children(more)
        });
        let more_files =
            (diff.more_files > 0).then(|| muted(format!("… {} more files", diff.more_files)).px_2().py_0p5());
        div()
            .ml_4()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::RAISED))
            .flex()
            .flex_col()
            .children(files)
            .children(more_files)
    }

    /// A message with its hover words: Copy (plain text) and Copy as Markdown.
    fn with_copy(
        &self,
        key: &str,
        id: u64,
        body: Div,
        plain: String,
        raw: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let copy = self.word(
            format!("chat-copy:{key}:{id}"),
            ("Copy", "Copy as plain text (or select part of it and ⌘C)"),
            move |this, _, cx| this.copy_untrusted(plain.clone(), cx),
            cx,
        );
        let markdown = self.word(
            format!("chat-copy-md:{key}:{id}"),
            ("Copy as Markdown", "Copy the message as its author wrote it"),
            move |this, _, cx| this.copy_untrusted(raw.clone(), cx),
            cx,
        );
        let words = crate::words::words("chat-msg", false).top(px(-2.)).child(copy).child(markdown);
        div().group("chat-msg").relative().child(body).child(words).into_any_element()
    }

    /// One block of a reply, or of a viewed markdown file. `pictures`: its message's, drawn
    /// (`shown_pictures`); a click on one shows them over the window (Quick Look). `through`: its
    /// pane's `1 - opacity` (`city_behind`), 0 on an opaque background.
    pub(crate) fn block(
        &self,
        of: &Links,
        at: &str,
        n: usize,
        block: &Block,
        pictures: &[String],
        through: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = format!("{at}.{n}");
        let blocks = |blocks: &[Block], at: &str, cx: &mut Context<Self>| {
            let drawn: Vec<AnyElement> = blocks
                .iter()
                .enumerate()
                .map(|(i, block)| self.block(of, at, i, block, pictures, through, cx))
                .collect();
            div().flex_1().min_w_0().flex().flex_col().gap_1().children(drawn)
        };
        match block {
            Block::Para(spans) => self.spans(of, &at, spans, cx),
            Block::Heading { level, spans, .. } => {
                // h1 and h2 ruled under, as GitHub draws them; h6 quieter than text.
                let size = [22., 19., 16.5, 15., 14., 13.][usize::from(level.clamp(&1, &6) - 1)];
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(size))
                    .when(*level <= 2, |d| d.pb_1().border_b_1().border_color(rgb(theme::BORDER)))
                    .when(*level == 6, |d| d.text_color(rgb(theme::MUTED)))
                    .child(self.spans(of, &at, spans, cx))
                    .into_any_element()
            }
            Block::Code { label, shown, copy, more, marks } => {
                let prose = markdown::plain_fence(label.as_deref());
                let copy = copy.clone();
                let button = self.word(
                    format!("chat-code-copy:{at}"),
                    match of.subject() {
                        Some(_) => ("Copy", "Copy the code (or select part of it and ⌘C)"),
                        None => ("Copy", "Copy the code"),
                    },
                    move |this, _, cx| this.copy_untrusted(copy.clone(), cx),
                    cx,
                );
                let header = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    // A plain fence (none, `text`) is prose: no label, and it wraps.
                    .child(label.clone().filter(|_| !prose).unwrap_or_default())
                    .child(button);
                let id = format!("chat-code:{at}");
                // Selectable as `picked_text` draws it, coloured where cleaning left the text as marked.
                let cleaned = clean(shown);
                let styles = if cleaned == *shown {
                    let style = |token| HighlightStyle {
                        color: Some(rgb(highlight::colour(token)).into()),
                        ..Default::default()
                    };
                    marks.iter().map(|(range, token)| (range.clone(), style(*token))).collect()
                } else {
                    Vec::new()
                };
                let (styled, note) = self.picked(of.subject(), &format!("code:{at}"), cleaned, styles);
                let code = div().relative().cursor_text().child(styled).children(note);
                let body = match prose {
                    // Wrapped to the drawer: nothing to scroll across.
                    true => div().child(code_font(code).px_2().py_1()),
                    false => {
                        let body = div()
                            .id(ElementId::Name(id.clone().into()))
                            .overflow_x_scroll()
                            .flex()
                            .child(code_style(code).flex_none().px_2().py_1());
                        // A line past the edge fades there: the cue that it scrolls across.
                        self.bars.across(&id, body, Fade::to(theme::RAISED))
                    }
                };
                let more = (*more > 0).then(|| muted(format!("… {more} more lines; Copy takes them all")).px_2());
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .bg(rgb(theme::RAISED))
                    .child(header)
                    .child(body)
                    .children(more)
                    .into_any_element()
            }
            Block::Quote { callout: None, blocks: inner } => div()
                .border_l_2()
                .border_color(rgb(theme::BORDER_STRONG))
                .pl_2()
                .text_color(rgb(theme::MUTED))
                .child(blocks(inner, &at, cx))
                .into_any_element(),
            Block::Quote { callout: Some(callout), blocks: inner } => {
                let (word, colour) = match callout {
                    Callout::Note => ("Note", theme::MARK),
                    Callout::Tip => ("Tip", theme::PICK),
                    Callout::Important => ("Important", theme::VISUAL),
                    Callout::Warning => ("Warning", theme::SNEAK),
                    Callout::Caution => ("Caution", theme::ERROR),
                };
                div()
                    .border_l_2()
                    .border_color(rgb(colour))
                    .pl_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(colour)).child(word))
                    .child(blocks(inner, &at, cx))
                    .into_any_element()
            }
            Block::List { start, items } => {
                // One column for the marks, as wide as the widest number: `9.` and `10.` end on
                // one edge, and every item's text starts on one.
                let last = start.map(|n| n + items.len().saturating_sub(1) as u64);
                // A bullet's, or a task box's (12, kept square).
                let marks = if items.iter().any(|item| item.task.is_some()) { 14. } else { 10. };
                let column = last.map_or(marks, |n| (n.to_string().len() + 1) as f32 * 8. + 2.);
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(items.iter().enumerate().map(|(i, item)| {
                        let mark = match (item.task, start) {
                            (Some(done), _) => task_box(done),
                            (None, Some(n)) => div().child(format!("{}.", n + i as u64)),
                            (None, None) => div().child("•"),
                        };
                        let at = format!("{at}.{i}");
                        div()
                            .flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(column))
                                    .flex()
                                    .justify_end()
                                    .text_color(rgb(theme::MUTED))
                                    .child(mark),
                            )
                            .child(blocks(&item.blocks, &at, cx))
                    }))
                    .into_any_element()
            }
            Block::Table { align, widths, rows } => {
                let table = div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded_md()
                    .text_xs()
                    .children(rows.iter().enumerate().map(|(r, row)| {
                        div()
                            .flex()
                            .when(r == 0, |d| d.font_weight(FontWeight::SEMIBOLD).bg(rgb(theme::RAISED)))
                            .when(r > 0, |d| d.border_t_1().border_color(rgb(theme::BORDER)))
                            .children(row.iter().enumerate().map(|(c, cell)| {
                                let at = format!("{at}.{r}.{c}");
                                // Its widest cell's characters, at about a character's width each.
                                let chars = widths.get(c).copied().unwrap_or(3) as f32;
                                let cell = div()
                                    .flex_none()
                                    .w(px(chars * TABLE_CHAR + 12.))
                                    .px_1p5()
                                    .py_0p5()
                                    .child(self.spans(of, &at, cell, cx));
                                match align.get(c).copied().unwrap_or_default() {
                                    Align::Left => cell,
                                    Align::Center => cell.text_center(),
                                    Align::Right => cell.text_right(),
                                }
                            }))
                    }));
                let id = format!("chat-table:{at}");
                let row = div().id(ElementId::Name(id.clone().into())).overflow_x_scroll().flex().child(table);
                // Over a see-through pane's city, as see-through (`city_behind`).
                let fade = Fade { through, ..Fade::to(theme::BACKGROUND) };
                self.bars.across(&id, row, fade).into_any_element()
            }
            Block::Image { path, alt } => match self.drawer.thumbs.get(path) {
                Some(Thumb::Ready(image)) => {
                    let (w, h) = crate::picture::size(&image.bytes)
                        .map_or(crate::picture::MAX, |(w, h)| crate::picture::shown(w, h));
                    let picture = img(ImageSource::Image(image.clone())).w(px(w)).h(px(h)).rounded_md();
                    match pictures.iter().position(|shown| shown == path) {
                        Some(_) => self.picture_button(of, &at, path, pictures, picture, cx),
                        None => picture.into_any_element(),
                    }
                }
                _ => muted(format!("[image: {alt}]")).into_any_element(),
            },
            Block::Rule => div().h(px(1.)).bg(rgb(theme::BORDER)).into_any_element(),
            Block::Footnotes(notes) => div()
                .mt_2()
                .pt_2()
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .flex()
                .flex_col()
                .gap_1()
                .children(notes.iter().map(|note| {
                    let at = format!("{at}.{}", note.n);
                    div().flex().gap_1p5().child(div().flex_none().child(format!("{}.", note.n))).child(blocks(
                        &note.blocks,
                        &at,
                        cx,
                    ))
                }))
                .into_any_element(),
            Block::Cut { blocks } => {
                muted(format!("… {blocks} more blocks not shown; Copy takes them")).into_any_element()
            }
        }
    }

    /// A run of spans as one text: styles by range, links clickable with their target on hover,
    /// inline code in the monospace family on its box (`Style::look`: code wins inside bold).
    /// In a viewer, a `#heading` or footnote link scrolls to it.
    fn spans(&self, of: &Links, at: &str, spans: &[Span], cx: &mut Context<Self>) -> AnyElement {
        let mut text = String::new();
        let (mut styles, mut links, mut mono) = (Vec::new(), Vec::new(), Vec::new());
        let viewer = matches!(of, Links::File { .. });
        for span in spans {
            // Cleaned as a selectable text is drawn (`picked_text`), each span on its own.
            let shown = clean(&span.text);
            let range = text.len()..text.len() + shown.len();
            text.push_str(&shown);
            let anchor = span.anchor.clone().filter(|_| viewer);
            let link = span.link.is_some() || anchor.is_some();
            let look = span.style.look();
            let style = HighlightStyle {
                color: (link || span.style.mention).then(|| rgb(theme::PRIMARY).into()),
                // Code at its regular weight and upright, also in a heading or a bold table head.
                font_weight: if look.mono { Some(FontWeight::NORMAL) } else { look.bold.then_some(FontWeight::BOLD) },
                font_style: if look.mono { Some(FontStyle::Normal) } else { look.italic.then_some(FontStyle::Italic) },
                background_color: look.boxed.then(|| rgb(theme::SELECTED).into()),
                underline: link.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
                strikethrough: span
                    .style
                    .strike
                    .then(|| StrikethroughStyle { thickness: px(1.), ..Default::default() }),
                ..Default::default()
            };
            if look.mono && !range.is_empty() {
                mono.push(range.clone());
            }
            if style != HighlightStyle::default() {
                styles.push((range.clone(), style));
            }
            match (&span.link, anchor) {
                (Some(link), _) => links.push((range, Goes::Link(link.clone()))),
                (None, Some(anchor)) => links.push((range, Goes::Anchor(anchor))),
                (None, None) => {}
            }
        }
        let (styled, text, styles, note) = self.picked_parts(of.subject(), at, text, styles);
        let family = (!mono.is_empty()).then(|| (crate::terminal::font_family(), mono));
        let host = div().relative().when(note.is_some(), |d| d.cursor_text());
        if links.is_empty() {
            let runs = Runs::new(styled, text, styles, family, |styled| styled.into_any_element());
            return host.child(runs).children(note).into_any_element();
        }
        let ranges: Vec<_> = links.iter().map(|(range, _)| range.clone()).collect();
        let (targets, tips) = (Rc::new(links), ranges.clone());
        let (workspace, of) = (cx.entity().downgrade(), of.clone());
        let clicked = targets.clone();
        // A right press on a link: its menu at the pointer (Open link, Copy link). Taken before the
        // text sees it, whose click is any button's: no right click opens a link or an anchor.
        let (layout, menu_targets, menu_space) = (styled.layout().clone(), targets.clone(), workspace.clone());
        let pane = match &of {
            Links::File { pane, .. } => Some(*pane),
            Links::Chat(_) => None,
        };
        let host = host.capture_any_mouse_down(move |e: &MouseDownEvent, window, cx| {
            let Some(index) = layout.index_for_position(e.position).ok().filter(|_| e.button == MouseButton::Right)
            else {
                return;
            };
            let Some((_, goes)) = menu_targets.iter().find(|(range, _)| range.contains(&index)) else { return };
            cx.stop_propagation();
            if let Goes::Link(link) = goes {
                let row = MenuOf::Link(link.target.clone(), pane);
                let _ = menu_space.update(cx, |this, cx| this.open_row_menu_at(row, e.position, window, cx));
            }
        });
        let id = ElementId::Name(format!("chat-text:{at}").into());
        let wrap = move |styled: gpui::StyledText| {
            InteractiveText::new(id, styled)
                .on_click(ranges, move |n, window, cx| {
                    let Some((_, goes)) = clicked.get(n) else { return };
                    let cmd = window.modifiers().platform;
                    let _ = workspace.update(cx, |this, cx| match (goes, &of) {
                        // A drag that selected the link's words opens nothing.
                        _ if of.subject().is_some_and(|subject| this.transcript_has_selection(subject)) => {}
                        (Goes::Link(link), _) => this.open_link(&of, &link.target, cmd, window, cx),
                        (Goes::Anchor(anchor), Links::File { pane, .. }) => this.viewer_anchor(*pane, anchor, cx),
                        (Goes::Anchor(_), Links::Chat(_)) => {}
                    });
                })
                .tooltip(move |index, _, cx| {
                    let n = tips.iter().position(|range| range.contains(&index))?;
                    let tip = match targets.get(n).map(|(_, goes)| goes)? {
                        Goes::Link(link) => link.raw.clone(),
                        Goes::Anchor(anchor) => format!("#{anchor}"),
                    };
                    Some(AnyView::from(cx.new(|_| Tooltip(tip.into()))))
                })
                .into_any_element()
        };
        host.child(Runs::new(styled, text, styles, family, wrap)).children(note).into_any_element()
    }

    /// While a turn runs: what it waits on, else a verb, swept while it works (`ui::shimmer`); and
    /// for how long. Stop is at the composer. Waiting on the user: still, as the card says why.
    /// The turn over, a background task running: what it waits on, still.
    fn chat_working(&self, subject: &Subject, chat: &chat::Chat) -> Option<Div> {
        let (now, still) = (crate::now_ms(), self.working_still(subject));
        let (said, clock) = match (chat.transcript.turn.as_ref(), chat.waiting()) {
            (Some(turn), _) => (
                working::line(turn.tool.as_deref(), turn.since, now, crate::dial::calm()),
                working::clock(turn.since, now, turn.tokens),
            ),
            (None, Some((open, more))) => (working::waiting(&open.label, more), working::clock(open.since, now, None)),
            (None, None) => return None,
        };
        let said = gpui::SharedString::from(said);
        let (phase, next) = self.sweep.now(still).unzip();
        Some(
            div()
                .h(px(FOOT_ROW))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(crate::home::dot(theme::task(ottospace_core::tasks::Group::Running)))
                .child(crate::cut_over(said.clone(), crate::ui::shimmer(said, phase)))
                .child(div().flex_1().child(clock))
                .children(next),
        )
    }

    /// Under a task's transcript while it needs you for a reply (`task_summaries`): its brief,
    /// `status · next`; `…` on its way, `—` none coming. Model text, drawn only.
    /// Held, blank, from a turn's end until a reply needs you (a background task may run on), so
    /// the foot never shifts.
    /// A new brief comes open under the transcript (`brief_panel`); a click folds or opens it.
    fn chat_summary(&self, subject: &Subject, chat: &chat::Chat, cx: &mut Context<Self>) -> Option<Div> {
        let id = subject.task()?;
        let t = &chat.transcript;
        // Waiting on a background task, `chat_working` has this row's place.
        let taken = t.turn.is_some() || chat.waiting().is_some();
        if !self.model.briefing().briefs || taken || t.items().next().is_none() {
            return None;
        }
        // `Summary::parse` cleaned its text. A click opens a brief, or asks again for a failed one.
        let row = self.model.brief_row(id);
        let (said, next, click) = match row {
            Some(Row::Ready(brief)) => {
                let next = (!brief.next.is_empty()).then_some(brief.next.as_str());
                (brief.status.as_str(), next, Some(("brief-toggle", summary::Act::Toggle)))
            }
            Some(Row::Pending) => ("…", None, None),
            Some(Row::Failed) => ("— ↻", None, Some(("brief-refresh", summary::Act::Refresh))),
            None => ("", None, None),
        };
        let next = next.map(|next| div().text_color(rgb(theme::MUTED)).child(format!(" · {next}")));
        let line = div().id("chat-summary").flex_1().flex().min_w_0().truncate().child(said.to_string()).children(next);
        // Folded, its proof as glyphs after its words: `◧ ✓812 ▤`.
        let glyphs = (!self.model.brief_open(id))
            .then(|| ottospace_core::chat_page::brief_shelf(&self.model, id))
            .flatten()
            .map(|shelf| div().flex_none().pl_2().text_color(rgb(theme::MUTED)).child(shelf.glyphs));
        let line = match click {
            Some((name, act)) => line
                .cursor_pointer()
                .child(self.controls.mark(format!("talk:{name}")))
                .on_click(cx.listener(move |this, _, window, cx| this.brief(id, act, window, cx))),
            None => line,
        };
        Some(
            div()
                .relative()
                .h(px(FOOT_ROW))
                .px_3()
                .flex()
                .items_center()
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .child(line)
                .children(glyphs),
        )
    }

    /// The open brief, under the transcript, scrolling past half the drawer. What it
    /// needs from you, its links (a checked one opens in the browser, else text), Copy and ↻.
    fn brief_panel(&self, id: ottospace_core::tasks::TaskId, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let brief = self.model.brief(id)?;
        let labelled = |label: &str, text: &str| {
            div()
                .flex()
                .gap_1()
                .child(div().flex_none().text_color(rgb(theme::MUTED)).child(format!("{label}:")))
                .child(div().flex_1().min_w_0().child(text.to_string()))
        };
        let shelf =
            ottospace_core::chat_page::brief_shelf(&self.model, id).map(|shelf| self.proof_shelf(id, shelf, cx));
        let links = self.model.brief_links(id);
        let chips = brief.artifacts.iter().zip(links).enumerate().map(|(n, (artifact, link))| {
            let linked = link.is_some();
            let chip = crate::ui::button(
                ("brief-link", n),
                crate::ui::Button::Secondary(artifact.label.clone().into()),
                crate::ui::State::Rest,
            );
            if linked {
                chip.child(self.controls.mark(format!("talk:brief-link:{n}")))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                        let browser = e.modifiers().platform;
                        this.brief(id, summary::Act::Open { n, browser }, window, cx)
                    }))
                    .into_any_element()
            } else {
                div().px_1().text_color(rgb(theme::MUTED)).child(artifact.label.clone()).into_any_element()
            }
        });
        let copy = self
            .talk_button("brief-copy", "Copy", "The brief as Markdown, its checked links as links")
            .on_click(cx.listener(move |this, _, window, cx| this.brief(id, summary::Act::Copy, window, cx)));
        let again = self
            .talk_button("brief-refresh", "↻", "Ask for the brief again")
            .on_click(cx.listener(move |this, _, window, cx| this.brief(id, summary::Act::Refresh, window, cx)));
        let panel = div()
            .id("brief-panel")
            // Gives way before the composer does.
            .min_h(px(FOOT_ROW))
            .max_h(gpui::relative(0.5))
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .border_t_1()
            .border_color(rgb(theme::BORDER_STRONG))
            .bg(rgb(theme::RAISED))
            .text_color(rgb(theme::TEXT))
            .occlude()
            .child(brief.status.clone())
            .children((!brief.next.is_empty()).then(|| labelled("Next", &brief.next)))
            .children(brief.needs_you.as_deref().map(|needs| labelled("Needs you", needs)))
            .children(shelf)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .pt_1()
                    .children(chips)
                    .child(div().flex_1())
                    .child(copy)
                    .child(again),
            );
        Some(panel)
    }

    /// Task `id`'s handoff (`task_handoff`): one row, folded; the user's click opens its parts.
    /// Another agent's words, drawn as text.
    fn handoff_card(&self, id: ottospace_core::tasks::TaskId, cx: &mut Context<Self>) -> Option<Div> {
        let card = ottospace_core::chat_page::handoff(&self.model, id)?;
        let mut said = vec![card.when.clone()];
        said.splice(0..0, card.runner.clone());
        if card.replaced > 0 {
            said.push(format!("replaced {}", card.replaced));
        }
        let first = card.summary.lines().next().unwrap_or_default().to_string();
        let row = div()
            .id("handoff-row")
            .relative()
            .h(px(FOOT_ROW))
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .cursor_pointer()
            .text_xs()
            .child(div().flex_none().text_color(rgb(theme::MUTED)).child("Handoff"))
            .child(div().flex_none().child(format!("\u{a0}· {}", said.join(" · "))))
            .children(
                (!card.open).then(|| {
                    div().flex_1().min_w_0().truncate().text_color(rgb(theme::MUTED)).child(format!("· {first}"))
                }),
            )
            .child(div().flex_none().ml_auto().child(crate::ui::fold_mark(card.open).text_color(rgb(theme::MUTED))))
            .child(self.controls.mark("talk:handoff-toggle"))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Saved by the task's agent for the next runner".into()))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::HandoffFold { id }, this.input, window, cx);
                cx.notify();
            }));
        let labelled = |label: &str, items: &[String]| {
            (!items.is_empty()).then(|| {
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_none().w(px(64.)).text_color(rgb(theme::MUTED)).child(label.to_string()))
                    .child(div().flex_1().min_w_0().flex().flex_col().children(items.iter().map(|item| item.clone())))
            })
        };
        let body = card.open.then(|| {
            div()
                .id("handoff-panel")
                .flex_none()
                .max_h(gpui::relative(0.5))
                .overflow_y_scroll()
                .px_3()
                .pb_2()
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .children(labelled("Summary", std::slice::from_ref(&card.summary)))
                .children(labelled("Decisions", &card.decisions))
                .children(labelled("Open", &card.left))
                .children(labelled("Verify", &card.verify))
                .children(labelled("Files", &card.files))
                // The next runner takes the task over, this checkpoint its first message.
                .children(card.next.as_ref().map(|next| {
                    let label = format!("Continue with {next}");
                    let tip = "A new session of the other runner, told this checkpoint";
                    let button = self.talk_action("handoff-continue", &label, tip).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.dispatch(Action::HandoffContinue { id, agent: None }, this.input, window, cx);
                            cx.notify();
                        },
                    ));
                    div().flex().pt_1().child(button)
                }))
        });
        Some(
            div()
                .flex_none()
                .border_t_1()
                .border_color(rgb(theme::BORDER))
                .bg(rgb(theme::RAISED))
                .text_color(rgb(theme::TEXT))
                .occlude()
                .child(row)
                .children(body),
        )
    }

    /// Proof tiles, a pair's two pictures, a run's counts: the brief's shelf's, or a question
    /// card's (`card`). A click opens a piece beside.
    fn proof_tiles(
        &self,
        id: ottospace_core::tasks::TaskId,
        tiles: &[ottospace_core::chat_page::ProofTile],
        card: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let mark = if card { "talk:card-proof" } else { "talk:proof" };
        use ottospace_core::evidence::Kind;
        let copy = |n: u32| crate::evidence::kept_copy(&self.model, id, n);
        // One picture, or a glyph where there is none to draw; its caption under it.
        let face = |n: u32, caption: &str, glyph: Option<(String, u32)>, gone: bool| {
            let picture = match glyph {
                Some((glyph, color)) => div()
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .text_lg()
                    .text_color(rgb(color))
                    .child(glyph)
                    .into_any_element(),
                None => match copy(n).filter(|_| !gone) {
                    Some(path) => img(path).w(px(96.)).h(px(56.)).object_fit(ObjectFit::Contain).into_any_element(),
                    None => div().h(px(56.)).into_any_element(),
                },
            };
            let face = div()
                .id(ElementId::Name(format!("{mark}:{n}").into()))
                .flex()
                .flex_col()
                .items_center()
                .gap_0p5()
                .child(self.controls.mark(format!("{mark}:{n}")))
                .child(picture)
                .child(div().text_xs().text_color(rgb(theme::MUTED)).child(caption.to_string()));
            if gone {
                return face;
            }
            face.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| match card {
                // The card's: any piece it names; the shelf's: one on it.
                true => drop(this.dispatch(Action::EvidenceOpen { task: id, n }, this.input, window, cx)),
                false => this.brief(id, summary::Act::Proof(n), window, cx),
            }))
        };
        let tiles = tiles.iter().map(|t| {
            // A video has no picture here: its glyph, a pair's too.
            let play = || (t.kind == Kind::Demo).then(|| ("▶".to_string(), theme::TEXT));
            // A card's tile says its age; a gone copy draws no picture and opens nothing.
            let said = t.said.clone();
            let faces: Vec<_> = match (t.kind, t.before) {
                (_, Some(before)) => vec![face(before, "before", play(), t.gone), face(t.n, "after", play(), t.gone)],
                (Kind::Tests, _) => {
                    let color = match (&t.verdict, t.failing) {
                        (None, _) => theme::TEXT,
                        (_, true) => theme::ERROR,
                        _ => theme::PICK,
                    };
                    vec![face(
                        t.n,
                        "tests",
                        Some((t.verdict.clone().unwrap_or_else(|| t.glyph.clone()), color)),
                        t.gone,
                    )]
                }
                (Kind::Demo, _) => vec![face(t.n, "demo", Some(("▶".into(), theme::TEXT)), t.gone)],
                (Kind::Html, _) => vec![face(t.n, "page", Some(("▤".into(), theme::TEXT)), t.gone)],
                (Kind::Snippet, _) => vec![face(t.n, "snippet", Some(("❝".into(), theme::TEXT)), t.gone)],
                _ => vec![face(t.n, "screenshot", t.gone.then(|| ("▣".to_string(), theme::MUTED)), t.gone)],
            };
            div()
                .p_1p5()
                .flex()
                .flex_col()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(if t.failing { theme::ERROR } else { theme::BORDER_STRONG }))
                .bg(rgb(theme::WELL))
                .child(div().flex().gap_1p5().children(faces))
                .child(crate::cut_text(t.label.clone()).max_w(px(200.)).text_xs())
                .children(said.map(|said| div().text_xs().text_color(rgb(theme::MUTED)).child(said)))
        });
        tiles.collect()
    }

    /// The brief's proof (`docs/ai/proof-shelf.md`): its tiles, a pair's two pictures, a run's
    /// counts; its snippet; a chip for each piece of older code. A click opens a piece beside.
    fn proof_shelf(
        &self,
        id: ottospace_core::tasks::TaskId,
        shelf: ottospace_core::chat_page::BriefShelf,
        cx: &mut Context<Self>,
    ) -> Div {
        let tiles = self.proof_tiles(id, &shelf.tiles, false, cx);
        let snippet = shelf.snippet.map(|s| {
            div()
                .p_1p5()
                .rounded_md()
                .bg(rgb(theme::WELL))
                .font_family(crate::terminal::font_family())
                .text_xs()
                .child(s.text)
        });
        // Named, never a bare count: each opens the copy kept then.
        let chips: Vec<_> = shelf
            .stale
            .into_iter()
            .map(|s| {
                let n = s.n;
                div()
                    .id(ElementId::Name(format!("talk:proof:{n}").into()))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_xs()
                    .cursor_pointer()
                    .child(self.controls.mark(format!("talk:proof:{n}")))
                    .child(div().text_color(rgb(theme::MUTED)).child(s.glyph))
                    .child(crate::cut_text(s.label).max_w(px(260.)))
                    .children(s.commit.map(|commit| div().text_color(rgb(theme::MUTED)).child(commit)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.brief(id, summary::Act::Proof(n), window, cx)),
                    )
            })
            .collect();
        let stale = (!chips.is_empty()).then(|| {
            let words = div().text_xs().text_color(rgb(theme::MUTED)).child(ottospace_core::chat_page::STALE_WORDS);
            div().flex().flex_col().gap_1().child(words).child(div().flex().flex_wrap().gap_1().children(chips))
        });
        div()
            .pt_1()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().flex().flex_wrap().gap_1p5().children(tiles))
            .children(snippet)
            .children(stale)
    }

    /// A message between agents: who, what it answers, its status, then its words. Plain text: data,
    /// never followed.
    fn message(&self, subject: &Subject, key: &str, row: ottospace_core::chat_page::MessageRow) -> AnyElement {
        let words = self.picked_text(Some(subject), &format!("msg:{}", row.id), &row.text);
        message_card(&row.colour, row.who, row.status.map(Into::into), row.reply, words)
            .child(self.controls.mark(format!("chat-message:{key}:{}", row.id)))
            .into_any_element()
    }

    /// What waits for the user in `subject`'s conversation (`foot_rows`), docked outside the scroll:
    /// over the composer, or under the terminal. At most part of the drawer: more scrolls.
    pub(crate) fn asks_dock(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = ottospace_core::chat_page::foot_rows(&self.model, subject);
        if rows.is_empty() {
            return None;
        }
        let key = crate::talk::key(subject);
        // Long words scroll in a box of their own, a share of the drawer (under the terminal, whose
        // body gives way to this, a fixed one): the buttons stay in view.
        let (native, body) = (self.is_native(subject), self.drawer.body.get().size);
        let (width, height) = (f32::from(body.width), f32::from(body.height));
        let most = if native { (height * 0.22).clamp(60., 160.) } else { 100. };
        // A small pane: why and what Send does scroll with the words, or they push the buttons out.
        let tight = width < 360. || (native && height < 360.);
        let most = if tight && native { (height * 0.5 - 130.).max(60.) } else { most };
        let wrap = ((width - 70.) / 7.).max(10.) as usize;
        let rows: Vec<Div> = rows
            .into_iter()
            .map(|row| {
                let said = self.row_said(&row.asks);
                let more =
                    if tight { format!("{}{}", row.asks.why, row.asks.advice).chars().count() / wrap + 3 } else { 0 };
                let rows: usize = row.text.lines().map(|line| line.chars().count() / wrap + 1).sum();
                let long = (rows + more) as f32 * 20. > most;
                let (inside, under) = if tight { (Some(said), None) } else { (None, Some(said)) };
                let words = div()
                    .id(ElementId::Name(format!("chat-asks-words:{}:{}", row.asks.of, row.asks.id).into()))
                    .when(long, |d| d.h(px(most)).overflow_y_scroll())
                    .child(row.text)
                    .children(inside);
                message_card(&row.colour, row.who, Some(row.status.into()), row.reply, words)
                    .flex_none()
                    .bg(rgb(theme::RAISED))
                    .children(under)
                    .child(self.row_acts(&key, row.asks, long, cx))
            })
            .collect();
        let dock = div()
            .id(ElementId::Name(format!("chat-asks:{key}").into()))
            .relative()
            // With the brief open too, it gives way before the composer does.
            .min_h(px(72.))
            .max_h(gpui::relative(0.5))
            .overflow_y_scroll()
            .px_3()
            .py_1()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.controls.mark(format!("chat-asks:{key}")))
            .children(rows);
        Some(dock.into_any_element())
    }

    /// A waiting row's question under its words: why, and what its button does.
    fn row_said(&self, asks: &ottospace_core::chat_page::RowAsks) -> Div {
        div()
            .mt_2()
            .flex()
            .flex_col()
            .gap_1()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .children((!asks.why.is_empty()).then(|| format!("Why: “{}”", asks.why)))
            .child(asks.advice.clone())
    }

    /// A waiting row's buttons. `long`: its words go on out of view, said beside them, so none is
    /// sent half read.
    fn row_acts(&self, key: &str, asks: ottospace_core::chat_page::RowAsks, long: bool, cx: &mut Context<Self>) -> Div {
        use crate::ui;
        use ottospace_core::chat_page::RowAct;
        let (of, id) = (asks.of, asks.id);
        let button = |act: RowAct, kind: ui::Button| {
            let control = format!("chat-{of}:{key}:{id}:{}", act.name());
            ui::button(ElementId::Name(control.clone().into()), kind, ui::State::Rest)
                .child(self.controls.mark(control))
                // The press must not reach the drawer, which takes the keyboard on a press.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(act.action(id), this.input, window, cx);
                }))
        };
        // Drawn dimmed while it cannot go: Decline never slides under a click meant for it.
        let label = asks.act.label().into();
        let act = match asks.ready {
            true => button(asks.act, ui::Button::Primary(label)),
            false => ui::button("chat-row-not-now", ui::Button::Secondary(label), ui::State::Disabled),
        };
        let refuse = button(asks.refuse, ui::Button::Secondary(asks.refuse.label().into()));
        div()
            .mt_2()
            .mb_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(act)
            .child(refuse)
            .children(long.then_some("↑ Scroll its words for the rest"))
    }

    /// Item `id`'s piece of proof, if it is a `task_evidence` call of a task that kept one.
    pub(crate) fn proof_row(&self, subject: &Subject, id: u64) -> Option<ottospace_core::chat_page::ProofRow> {
        let (task, t) = (subject.task()?, self.model.kept_transcript(subject)?);
        let rows = ottospace_core::chat_page::proof_rows(&self.model, task, t);
        rows.into_iter().find(|(at, _)| *at == id).map(|(_, row)| row)
    }

    /// A proof row: the piece's picture or lead, its summary, its commit and place. The user's
    /// click opens it beside.
    fn proof_call(
        &self,
        key: &str,
        id: u64,
        row: ottospace_core::chat_page::ProofRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use ottospace_core::evidence::Kind;
        // Its copy gone: the lead, not a broken picture.
        let gone = row.place == Some(ottospace_core::evidence::Place::Missing);
        let picture = (row.kind == Kind::Screenshot && !gone)
            .then(|| crate::evidence::kept_copy(&self.model, row.task, row.n))
            .flatten();
        let color = match (row.failing, row.verdict.is_some()) {
            (true, _) => theme::ERROR,
            (false, true) => theme::PICK,
            _ => theme::MUTED,
        };
        let lead = match picture {
            Some(path) => img(path).w(px(48.)).h(px(28.)).object_fit(ObjectFit::Contain).into_any_element(),
            None => div().text_color(rgb(color)).child(row.lead.clone()).into_any_element(),
        };
        let snippet = row.snippet.clone().map(|line| code_text(&line).truncate().text_color(rgb(theme::MUTED)));
        let (task, n) = (row.task, row.n);
        div()
            .id(ElementId::Name(format!("chat-proof:{key}:{id}").into()))
            .relative()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_xs()
            .cursor_pointer()
            .child(self.controls.mark(format!("chat-proof:{key}:{id}")))
            .child(div().flex_none().mr_1().child(lead))
            .child(crate::cut_text(row.label).min_w_0().text_color(rgb(theme::TEXT)))
            .children(snippet)
            .child(div().flex_none().ml_auto().text_color(rgb(theme::MUTED)).child(row.said))
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                if !crate::chat_select::dragged(e) {
                    this.dispatch(Action::EvidenceOpen { task, n }, this.input, window, cx);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// A call whose row says what it did and how it stands. The user's click goes there, if it `goes`.
    fn link_call(
        &self,
        subject: &Subject,
        key: &str,
        id: u64,
        row: ottospace_core::model::call_rows::Link,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (who, control) = (subject.clone(), format!("chat-row:{key}:{id}"));
        let said = if row.lit { theme::TEXT } else { theme::MUTED };
        div()
            .id(ElementId::Name(control.clone().into()))
            .relative()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_xs()
            .when(row.goes, |d| d.child(self.controls.mark(control)))
            .child(div().flex_none().mr_1().text_color(rgb(theme::MUTED)).child(row.mark))
            .child(crate::cut_text(row.label).min_w_0().text_color(rgb(theme::TEXT)))
            .child(div().flex_none().ml_auto().text_color(rgb(said)).child(row.said))
            .when(row.goes, |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if !crate::chat_select::dragged(e) {
                        this.call_go(&who, id, window, cx);
                    }
                }))
            })
            .into_any_element()
    }

    /// Where row `id` leads, as the user's click. False: nowhere.
    pub(crate) fn call_go(&mut self, subject: &Subject, id: u64, window: &Window, cx: &mut Context<Self>) -> bool {
        use ottospace_core::model::call_rows::{Go, Opened, go};
        let item = self.model.kept_transcript(subject).and_then(|t| t.items().find(|item| item.id == id));
        // One that leads nowhere now (its task dismissed) is an ordinary call.
        let item = item.filter(|item| self.model.call_link(subject, item, None).is_some());
        let Some(mut go) = item.and_then(go) else { return false };
        // No pane left on it: the file is read again.
        if let Go::Pane(opened) = &mut go
            && self.model.opened_pane(opened).is_none()
            && let Opened::File { path, page } = opened
        {
            *page = self.draws_as_page(path);
            // Gone since: said, not an empty viewer.
            if let Some(why) = crate::viewer::open_refusal(path) {
                self.error = Some(why.into());
                cx.notify();
                return true;
            }
        }
        self.dispatch(Action::CallGo { go }, self.input, window, cx);
        cx.notify();
        true
    }

    /// Whether the file at `path` opens as a web page: HTML, while Chromium runs, a file it
    /// reads (plain, no symlink, at most `MAX_PAGE`) and a path an address takes (`/a\b.html`: none).
    pub(crate) fn draws_as_page(&self, path: &str) -> bool {
        ottospace_core::viewer::lang_of(path) == Some(ottospace_core::viewer::Lang::Html)
            && self.web.running()
            && ottospace_core::model::web::address(path).is_some()
            && crate::collect::read_plain(std::path::Path::new(path), crate::web::MAX_PAGE).is_some()
    }

    /// The user's `act` on task `id`'s summary row.
    fn brief(
        &mut self,
        id: ottospace_core::tasks::TaskId,
        does: summary::Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(Action::Brief { id, does }, self.input, window, cx);
        cx.notify();
    }

    /// What the state says of the summary row: which, and its links by kind. Never its words.
    fn summary_snapshot(&self, subject: &Subject) -> serde_json::Value {
        let Some(row) = subject.task().and_then(|id| self.model.brief_row(id)) else { return serde_json::Value::Null };
        let (state, artifacts) = match row {
            Row::Pending => ("pending", Vec::new()),
            Row::Failed => ("failed", Vec::new()),
            Row::Ready(brief) => ("ready", brief.artifacts.iter().map(|a| a.kind).collect()),
        };
        let id = subject.task().unwrap_or_default();
        let links = self.model.brief_links(id).into_iter().flatten().count();
        let suggestion = match self.model.suggestion(id) {
            Some(summary::Suggestion::Reply(_)) => serde_json::json!({ "kind": "reply" }),
            Some(summary::Suggestion::Choices(choices, recommended)) => {
                serde_json::json!({ "kind": "choices", "count": choices.len(), "recommended": recommended })
            }
            None => serde_json::Value::Null,
        };
        let open = self.model.brief_open(id);
        let shelf = ottospace_core::chat_page::brief_shelf(&self.model, id).as_ref().map(shelf_json);
        serde_json::json!({ "state": state, "artifacts": artifacts, "open": open, "links": links, "suggestion": suggestion, "shelf": shelf })
    }

    /// What the state says of the working line: the verb it shows (null: what it waits on, the
    /// turn's), and whether it sweeps. Null with no turn.
    fn working_snapshot(&self, subject: &Subject, chat: &chat::Chat) -> serde_json::Value {
        let Some(turn) = chat.transcript.turn.as_ref() else { return serde_json::Value::Null };
        let verb = working::waits_on(turn.tool.as_deref())
            .is_none()
            .then(|| working::verb(turn.since, crate::now_ms(), crate::dial::calm()));
        serde_json::json!({ "verb": verb, "shimmer": !self.working_still(subject), "tokens": turn.tokens })
    }

    /// A working line drawn still: Reduce Motion, or something waits on the user (`working_sweeps`).
    pub(crate) fn working_still(&self, subject: &Subject) -> bool {
        crate::dial::calm() || !self.model.working_sweeps(subject)
    }

    /// The first permission request: what it would do, as the CLI asked it, one labelled line
    /// per field; the agent's own words apart; Allow and Deny. Allow waits for "Show all" on a
    /// cut request. ↵ does nothing here.
    pub(crate) fn chat_card(&self, subject: &Subject, chat: &chat::Chat, cx: &mut Context<Self>) -> Option<Div> {
        let card = chat.transcript.cards.front()?;
        // Forgotten as each frame begins (`render_talk`): only what this one draws counts.
        *self.drawer.carded.borrow_mut() = Some((subject.clone(), chat.run, card.ticket));
        if let Some(form) = chat.form() {
            return Some(self.ask_card(subject, chat, form, card.ticket, cx));
        }
        let full = card.expanded.then(|| self.drawer.native.get(subject).and_then(|n| n.full(card.ticket))).flatten();
        let payload = full.unwrap_or_else(|| card.detail.text().to_string());
        let lines = payload.lines().map(|line| {
            let (label, value) = line.split_once(": ").unwrap_or(("", line));
            div()
                .flex()
                .gap_1p5()
                .child(div().flex_none().text_color(rgb(theme::MUTED)).child(format!("{label}:")))
                .child(div().flex_1().min_w_0().child(clean(value)))
        });
        // A few lines as they are; more scroll in a box of fixed height (a scroll box grows to its cap).
        // Rows as drawn, about: a long line wraps.
        let rows = rows_drawn(&payload);
        let most = if card.expanded { 16 } else { 8 };
        let body = div()
            .id("chat-card-payload")
            .when(rows > most, |d| d.h(px(18. * most as f32)).overflow_y_scroll())
            .font_family(crate::terminal::font_family())
            .text_xs()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(lines);
        // Each button names the card drawn: one the CLI withdrew meanwhile takes its click along.
        let (ticket, of) = (card.ticket, subject.clone());
        let expand = Action::TalkExpand { of: of.clone(), ticket };
        let answer = |allow| Action::TalkAnswer { of: of.clone(), allow, ticket };
        let (yes, no, why) = (answer(true), answer(false), Action::TalkDenyNote { of: of.clone(), ticket });
        let cut = (card.cut && !card.expanded).then(|| {
            let show = self
                .talk_button("chat-show-all", "Show all (s)", "See all of it before you allow it")
                .on_click(cx.listener(move |this, _, window, cx| this.card_act(expand.clone(), window, cx)));
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(theme::SNEAK))
                .child(format!("Cut: {} bytes in all. Allow opens once you have seen all of it.", card.len))
                .child(show)
        });
        let claim = (!card.claim.is_empty()).then(|| {
            div()
                .text_xs()
                .italic()
                .text_color(rgb(theme::MUTED))
                .child(format!("The agent says: {}", clean(card.claim.text())))
        });
        let allowable = card.allowable();
        let allow = self
            .talk_button("chat-allow", "Allow (a)", "Allow this one request, as shown")
            .when(allowable, |b| b.text_color(rgb(theme::PICK)))
            .when(!allowable, |b| b.opacity(0.4))
            .on_click(cx.listener(move |this, _, window, cx| this.card_act(yes.clone(), window, cx)));
        let deny = self
            .talk_button("chat-deny", "Deny (d)", "Deny it; the agent goes on without it")
            .text_color(rgb(theme::ERROR))
            .on_click(cx.listener(move |this, _, window, cx| this.card_act(no.clone(), window, cx)));
        let note = self
            .talk_button("chat-deny-note", "Deny with a message (m)", "Tell the agent why")
            .on_click(cx.listener(move |this, _, window, cx| this.card_act(why.clone(), window, cx)));
        let queued = chat.transcript.cards.len() - 1;
        Some(
            div()
                .mx_3()
                .mb_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::SNEAK))
                .bg(rgb(theme::RAISED))
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .text_sm()
                        .children(self.asker_name(subject))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Allow {}?", card.tool)))
                        .child(crate::cut_text(card.label.clone()).flex_1().text_color(rgb(theme::MUTED)))
                        .children((queued > 0).then(|| muted(format!("{queued} more waiting")))),
                )
                .child(body)
                .children(cut)
                .children(claim)
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(allow)
                        .child(deny)
                        .children(self.model.can_deny_note(subject).then_some(note)),
                ),
        )
    }

    /// The call's member whose card it is, its name in its colour.
    fn asker_name(&self, subject: &Subject) -> Option<Div> {
        let (name, colour) = self.model.asker(subject)?;
        Some(div().flex_none().text_sm().text_color(rgb(hex(&colour))).child(name))
    }

    /// A question card. Several questions show one at a time, each header a tab (✓ once
    /// answered), a thin bar a segment per question, and Review last: every answer, a row back to
    /// its question, Send. A question is markdown: its last paragraph the question, what comes
    /// before it context, folded past `FOLD_LINES`. The options scroll with the cursor's row in
    /// view; the foot stays. The card grows to the drawer's height.
    pub(crate) fn ask_card(
        &self,
        subject: &Subject,
        chat: &chat::Chat,
        form: &Form,
        ticket: u64,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = self.drawer.looks.get(subject);
        let (tab, row) = form.cursor;
        let n = form.questions.len();
        let tabs = (form.tabs() > 0).then(|| {
            let mut buttons: Vec<gpui::Stateful<Div>> = Vec::new();
            for at in 0..=n {
                buttons.push(self.ask_tab(form, at, (subject, ticket), cx));
            }
            let review = buttons.pop();
            // Many tabs scroll sideways: Review stays reachable.
            div()
                .id(ElementId::Name(format!("chat-ask-tabs:{ticket}").into()))
                .overflow_x_scroll()
                .flex_none()
                .flex()
                .gap_0p5()
                .px_1p5()
                .pt_1p5()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .children(buttons)
                .child(div().flex_1())
                .children(review)
        });
        // A segment per question: green answered, the accent on show, amber on Review if left, grey to come.
        let bar = (form.tabs() > 0).then(|| {
            let segment = |q: usize| {
                let (color, faint) = match () {
                    _ if form.answered(q) => (theme::PICK, false),
                    _ if q == tab => (theme::PRIMARY, true),
                    _ if form.review() => (theme::SNEAK, false),
                    _ => (theme::BORDER_STRONG, false),
                };
                div().flex_1().h(px(3.)).rounded_sm().bg(rgb(color)).when(faint, |d| d.opacity(0.55))
            };
            div().flex_none().flex().gap(px(3.)).px_3().pt_2().children((0..n).map(segment))
        });
        let scroll = look.map(|look| look.ask_scroll.clone()).unwrap_or_default();
        // The cursor's row in view, once each time it moves.
        if let Some(look) = look
            && look.ask_seen.replace(Some((ticket, tab, row))) != Some((ticket, tab, row))
        {
            scroll.scroll_to_item(row);
        }
        let rows: Vec<AnyElement> = match form.review() {
            true => (0..n).map(|q| self.review_row(form, q, (subject, ticket), cx)).collect(),
            false => (0..form.rows(tab)).map(|r| self.ask_row(form, tab, r, (subject, ticket), cx)).collect(),
        };
        let rows = div()
            .id(ElementId::Name(format!("chat-ask-rows:{ticket}:{tab}").into()))
            .flex_shrink()
            .min_h(px(40.))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .pb_1()
            .children(rows);
        let question = (!form.review()).then(|| self.ask_question(subject, form, tab, ticket, cx));
        // A task decision's proof, above its options (`docs/ai/proof-shelf.md`).
        let proof = subject.task().and_then(|id| {
            let shelf = ottospace_core::chat_page::card_shelf(&self.model, id)?;
            let tiles = self.proof_tiles(id, &shelf.tiles, true, cx);
            Some(div().flex_none().flex().flex_wrap().gap_1p5().px_3().pt_2().children(tiles))
        });
        let primary = |label: &'static str, tip: &'static str, act: Act| {
            let act = Action::TalkAsk { of: subject.clone(), ticket, act };
            self.talk_button("chat-ask-send", label, tip)
                .bg(rgb(theme::PRIMARY))
                .text_color(rgb(theme::BACKGROUND))
                .font_weight(FontWeight::SEMIBOLD)
                .on_click(cx.listener(move |this, _, window, cx| this.card_act(act.clone(), window, cx)))
        };
        let (hint, send) = match () {
            _ if form.tabs() == 0 => {
                ("↵ send · Esc decline".to_string(), primary("Send", "Send the answer to the agent", Act::Submit))
            }
            _ if form.review() => (
                "a row goes back to it · ↵ send · Esc decline".into(),
                primary("Send", "Send these answers; one left goes as no answer", Act::Submit),
            ),
            _ => (
                format!("{} of {n} · ↵ next · ⇥ / ⇧⇥ between · Esc decline", tab + 1),
                primary("Next", "Answer this one and go on", Act::Submit),
            ),
        };
        let declined = Action::TalkAsk { of: subject.clone(), ticket, act: Act::Decline };
        let decline = self
            .talk_button(
                "chat-ask-decline",
                if form.tabs() > 0 { "Decline all" } else { "Decline" },
                "Answer nothing; the agent goes on",
            )
            .on_click(cx.listener(move |this, _, window, cx| this.card_act(declined.clone(), window, cx)));
        let queued = chat.transcript.cards.len() - 1;
        let foot = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .child(muted(hint).flex_1().min_w_0())
            .children((queued > 0).then(|| muted(format!("{queued} more waiting"))))
            .child(decline)
            .child(send);
        div()
            .mx_3()
            .mb_2()
            .flex_shrink()
            .min_h_0()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::PRIMARY))
            .bg(rgb(theme::RAISED))
            .flex()
            .flex_col()
            .children(tabs)
            .children(bar)
            .children(question.into_iter().flatten())
            .children(proof)
            .child(rows)
            .child(foot)
    }

    /// A question's tab, or Review's (`at` = the questions' count): ✓ once answered, amber on
    /// Review if left, underlined while on show. A click shows it.
    fn ask_tab(
        &self,
        form: &Form,
        at: usize,
        (of, ticket): (&Subject, u64),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let n = form.questions.len();
        let answered = form.answered(at);
        let label = if at < n { clean(&form.name(at)) } else { "Review".to_string() };
        let shown = form.cursor.0 == at;
        let color = match () {
            _ if shown => theme::TEXT,
            _ if answered => theme::PICK,
            _ if form.review() && at < n => theme::SNEAK,
            _ => theme::MUTED,
        };
        let show = Action::TalkAsk { of: of.clone(), ticket, act: Act::Show { tab: at } };
        div()
            .id(ElementId::Name(format!("chat-ask-tab:{at}").into()))
            .relative()
            .px_2p5()
            .py_1p5()
            .text_xs()
            .cursor_pointer()
            .text_color(rgb(color))
            .when(shown, |d| d.border_b_2().border_color(rgb(theme::PRIMARY)))
            .child(if answered { format!("✓ {label}") } else { label })
            .child(self.controls.mark(format!("talk:chat-ask-tab:{at}")))
            .on_click(cx.listener(move |this, _, window, cx| this.card_act(show.clone(), window, cx)))
    }

    /// A question as markdown: its last paragraph the question, in bold; what comes before it
    /// context, folded behind "Show all · N lines" past `FOLD_LINES`. With no tabs, its header too.
    /// Its parts are the card's own children: in a short drawer the shown context alone shrinks
    /// (with the options), so the question, the options and the foot keep their room.
    fn ask_question(&self, subject: &Subject, form: &Form, q: usize, ticket: u64, cx: &mut Context<Self>) -> Vec<Div> {
        let question = &form.questions[q];
        let of = Links::Chat(subject.clone());
        let at = format!("ask:{ticket}:{q}");
        let text = question.question.text();
        let (blocks, asked) = question_blocks(text);
        // Parsed with no repository: no local picture to show big.
        let draw = |blocks: &[Block], from: usize, cx: &mut Context<Self>| {
            let drawn: Vec<AnyElement> =
                blocks.iter().enumerate().map(|(i, b)| self.block(&of, &at, from + i, b, &[], 0., cx)).collect();
            div().flex().flex_col().gap_1p5().children(drawn)
        };
        let header = (form.tabs() == 0 && !question.header.is_empty()).then(|| {
            div()
                .px_1p5()
                .rounded_sm()
                .bg(rgb(theme::SELECTED))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child(clean(question.header.text()))
        });
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.ask_open.contains(&(ticket, q)));
        let context = (!blocks.is_empty()).then(|| {
            let lines = rows_drawn(&markdown::plain(&blocks));
            let folds = lines > FOLD_LINES && !open;
            let body = draw(&blocks, 0, cx)
                .text_sm()
                .text_color(rgb(theme::MUTED))
                .when(folds, |d| d.max_h(px(18. * FOLD_LINES as f32)).overflow_hidden());
            // Shown in full it scrolls in a box of its own: the question under it stays in view.
            let body = div()
                .id(ElementId::Name(format!("chat-ask-context:{ticket}:{q}").into()))
                .when(open, |d| d.max_h(px(18. * 2. * FOLD_LINES as f32)).overflow_y_scroll())
                .child(body);
            let who = subject.clone();
            let show = (lines > FOLD_LINES).then(|| {
                let label = if open { "Show less".to_string() } else { format!("Show all · {lines} lines") };
                div()
                    .id("chat-ask-show-all")
                    .relative()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(rgb(theme::PRIMARY))
                    .child(label)
                    .child(self.controls.mark(format!("talk:chat-ask-show-all")))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_ask_context(&who, ticket, q, cx)))
            });
            (body, show)
        });
        let asked = match asked {
            Some(asked) => draw(std::slice::from_ref(&asked), blocks.len(), cx),
            None => div().child(clean(text)),
        };
        let asked = asked.text_sm().font_weight(FontWeight::SEMIBOLD);
        // The question in view whatever the context: a long one scrolls in a box of its own,
        // so the options and the foot stay in the card.
        let asked = div()
            .id(ElementId::Name(format!("chat-ask-asked:{ticket}:{q}").into()))
            .max_h(px(18. * (FOLD_LINES as f32 + 2.)))
            .overflow_y_scroll()
            .child(asked);
        // Spaced as a column of `gap_2` (Show all `gap_1` under its context), padded `px_3 pt_2 pb_1p5`.
        let part = |d: AnyElement| div().flex_none().px_3().pt_2().child(d);
        let mut parts: Vec<Div> =
            header.map(|chip| part(div().flex().child(chip).into_any_element())).into_iter().collect();
        if let Some((body, show)) = context {
            parts.push(match open {
                true => div().flex_shrink().min_h_0().flex().flex_col().px_3().pt_2().child(body),
                // Folded, its context gives way first when the card is short of room (a small
                // window): Show all, the question and the foot stay on show.
                false => div().flex_shrink().min_h(px(18.)).overflow_hidden().px_3().pt_2().child(body),
            });
            parts.extend(show.map(|show| div().flex_none().px_3().pt_1().child(show)));
        }
        parts.push(part(asked.into_any_element()));
        parts.extend(question.multi.then(|| part(muted("pick any".into()).into_any_element())));
        if let Some(last) = parts.pop() {
            parts.push(last.pb_1p5());
        }
        parts
    }

    /// Review's row for a question: its header and its answer, or "Not answered" in amber. A
    /// click goes back to it.
    fn review_row(&self, form: &Form, q: usize, (of, ticket): (&Subject, u64), cx: &mut Context<Self>) -> AnyElement {
        let name = clean(&form.name(q));
        let here = form.cursor.1 == q;
        let parts: Vec<String> = form.parts(q).iter().map(|part| clean(part)).collect();
        let answered = form.answered(q);
        let answer = match answered {
            true => div().flex_1().min_w_0().text_sm().child(parts.join(", ")),
            false => div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(rgb(theme::SNEAK))
                .child("Not answered · goes as “no answer”"),
        };
        let n = form.questions.len();
        let id = format!("chat-ask:{n}:{q}");
        div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
            .flex()
            .gap_2p5()
            .px_3()
            .py_1p5()
            .cursor_pointer()
            .when(here, |d| d.bg(rgb(theme::SELECTED)))
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(div().flex_none().w(px(80.)).truncate().text_sm().text_color(rgb(theme::MUTED)).child(name))
            .child(answer)
            .child(self.controls.mark(format!("talk:{id}")))
            .on_click(cx.listener({
                let act = Action::TalkAsk { of: of.clone(), ticket, act: Act::Row { question: n, row: q } };
                move |this, _, window, cx| this.card_act(act.clone(), window, cx)
            }))
            .into_any_element()
    }

    /// "Show all" on a question's context, or less again. The drawer's look, not the card's state.
    pub(crate) fn toggle_ask_context(&mut self, subject: &Subject, ticket: u64, q: usize, cx: &mut Context<Self>) {
        // The user's card: a client's click changes nothing of it.
        if self.input != Origin::User {
            self.error = Some(chat::USERS_ALONE.into());
            return cx.notify();
        }
        let look = self.drawer.looks.entry(subject.clone()).or_default();
        if !look.ask_open.remove(&(ticket, q)) {
            look.ask_open.insert((ticket, q));
        }
        // The options' room changed: the cursor's row is brought into view again.
        look.ask_seen.set(None);
        cx.notify();
    }

    /// One row of a question: its mark, its number key, its label and description; "Other…"
    /// last, its words in a field while the cursor is on it. A click picks it.
    fn ask_row(
        &self,
        form: &Form,
        q: usize,
        row: usize,
        (of, ticket): (&Subject, u64),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let question = &form.questions[q];
        let (here, picked) = (form.cursor == (q, row), form.picked(q, row));
        let mark = match (question.multi, picked) {
            (true, true) => "☑",
            (true, false) => "☐",
            (false, true) => "●",
            (false, false) => "○",
        };
        let other = row == question.options.len();
        let words = form.other(q).map(|field| field.text()).unwrap_or_default();
        let body = match question.options.get(row) {
            Some(choice) => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child({
                    // The agent's recommendation: its "(Recommended)" drawn as a tag, as the page's.
                    let (label, rec) = ottospace_core::ask::shown(choice.label.text());
                    let tag = rec.then(|| div().text_xs().text_color(rgb(theme::PRIMARY)).child("rec"));
                    div().flex().gap_2().items_center().text_sm().child(clean(label)).children(tag)
                })
                .children((!choice.description.is_empty()).then(|| muted(clean(choice.description.text())))),
            None if here => {
                div().flex_1().min_w_0().text_sm().child(self.render_field_of("talk", "Other: type your answer", cx))
            }
            None if words.is_empty() => div().flex_1().text_sm().text_color(rgb(theme::MUTED)).child("Other…"),
            None => div().flex_1().min_w_0().text_sm().child(clean(words)),
        };
        let number = (row < 9).then(|| (row + 1).to_string()).unwrap_or_default();
        let id = format!("chat-ask:{q}:{row}");
        div()
            .id(ElementId::Name(id.clone().into()))
            .relative()
            .flex()
            .flex_none()
            .items_start()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_l_2()
            .border_color(rgb(theme::RAISED))
            .cursor_pointer()
            .when(here, |d| d.bg(rgb(theme::SELECTED)).border_color(rgb(theme::PRIMARY)))
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .child(
                div()
                    .flex_none()
                    .w(px(12.))
                    .text_sm()
                    .text_color(rgb(if picked { theme::PICK } else { theme::MUTED }))
                    .child(mark),
            )
            .child(div().flex_none().w(px(10.)).text_xs().text_color(rgb(theme::MUTED)).child(number))
            .child(body)
            // The press goes on to the drawer, which takes the keyboard: "Other…" is typed in next.
            .child(self.controls.mark(format!("talk:{id}")))
            // The field takes clicks in its own row: a click there places the cursor.
            .when(!(other && here), |d| {
                d.on_click(cx.listener({
                    let act = Action::TalkAsk { of: of.clone(), ticket, act: Act::Row { question: q, row } };
                    move |this, _, window, cx| this.card_act(act.clone(), window, cx)
                }))
            })
            .into_any_element()
    }

    /// The composer: the draft, what ↵ does now, and at its right the one button the core
    /// names (`composer_button`): Stop while a turn runs, Resume or Start once the agent ended.
    pub(crate) fn chat_composer(&self, subject: &Subject, chat: &chat::Chat, cx: &mut Context<Self>) -> Div {
        let card = !chat.transcript.cards.is_empty();
        // The user's editor has the draft: the composer says so, and takes no typing.
        let editing = self.model.edits(subject).then(|| muted(self.editing_words()).text_sm().py_0p5());
        let (placeholder, hint, _) = self.composer_words(subject, chat);
        self.drawer.page.borrow_mut().echo_native();
        let suggestion = subject.task().and_then(|id| Some((id, self.model.suggestion(id)?)));
        let chips = suggestion.and_then(|(id, suggestion)| self.suggestion_chips(id, suggestion, cx));
        let open = chat.transcript.live || self.model.shown_draft_chat().is_some();
        let field = (open && (!card || chat.deny) && editing.is_none())
            .then(|| self.render_field_with("talk", placeholder, cx));
        self.composer_rest(subject, chat, field, editing, hint, chips, cx)
    }

    /// What the composer says now: its placeholder, what its keys do, and whether the placeholder is
    /// the brief's suggested reply (ghost text). The native composer's and the page's.
    pub(crate) fn composer_words(
        &self,
        subject: &Subject,
        chat: &chat::Chat,
    ) -> (gpui::SharedString, &'static str, bool) {
        let card = !chat.transcript.cards.is_empty();
        let ending = self.model.is_ending(subject);
        let editing = self.model.edits(subject);
        // Only what is not how every text box works: the card's buttons show their own keys.
        let (placeholder, hint): (&'static str, &'static str) = match () {
            _ if editing && self.model.editor_keys() => ("", "save and quit puts it back here, unsent"),
            _ if editing => ("", "⌃G back to the editor"),
            // ↵ meanwhile: sent once the session is gone on with, after the process is gone.
            _ if ending => ("Stopping…", ""),
            _ if card && chat.deny => ("Why deny it?", "↵ denies with this message · esc back to the request"),
            _ if card => ("", ""),
            // No task keeps a queue: ↵ goes into the turn.
            _ if chat.transcript.turn.is_some() && subject.task().is_none() => {
                ("Write the next message", "↵ sends into the turn · esc stops")
            }
            // ↵ queues; ⌘↵ sends now: into the turn, or after stopping it (the runner's capability).
            _ if chat.transcript.turn.is_some() && self.model.send_now_stops(subject) => {
                ("Write the next message", "↵ queues · ⌘↵ stops the turn and sends · esc stops")
            }
            _ if chat.transcript.turn.is_some() => ("Write the next message", "↵ queues · ⌘↵ sends now · esc stops"),
            _ if chat.queued.is_some() => ("Starting the agent…", "your message goes once it runs"),
            _ if chat.transcript.preview => ("Add to its task…", "↵ starts it with this, after its task"),
            // Another terminal writes it: nothing is typed here, and the banner above says so.
            _ if chat.transcript.watched && !chat.transcript.live => ("", ""),
            // Sending resumes the session.
            _ if !chat.transcript.live && self.model.draft_open(&chat.subject) => ("Resume…", ""),
            _ if !chat.transcript.live => ("The agent ended", "Read-only here"),
            _ => ("Message", ""),
        };
        // A call's: who takes it.
        let calls = (!card && !editing && !ending).then(|| self.model.addressed_words(subject)).flatten();
        if let Some(to) = calls {
            let everyone = self.model.everyone(subject);
            let hint = if everyone.is_some() { "↵ send · @ for one" } else { hint };
            let who = everyone.unwrap_or_else(|| to.trim_start_matches("to ").to_string());
            return (format!("Message {who}…").into(), hint, false);
        }
        // Its last message tagged several agents: sent as typed; a call of them comes later.
        let hint = self.model.mention_hint(subject).filter(|_| !editing && !card).unwrap_or(hint);
        // The brief's suggestion (`suggested_reply`): the free reply as ghost text, or choices as chips.
        let suggestion = subject.task().and_then(|id| self.model.suggestion(id));
        match suggestion {
            Some(summary::Suggestion::Reply(text)) => (text.to_string().into(), "⇥ takes the suggestion", true),
            Some(summary::Suggestion::Choices(..)) if hint.is_empty() => {
                (placeholder.into(), "⌥1–3 take a choice", false)
            }
            _ => (placeholder.into(), hint, false),
        }
    }

    /// The composer around its field: the queue, chips, images, the mic, Start, the hint and btw.
    #[allow(clippy::too_many_arguments)]
    fn composer_rest(
        &self,
        subject: &Subject,
        chat: &chat::Chat,
        field: Option<impl IntoElement>,
        editing: Option<Div>,
        hint: &'static str,
        chips: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        // Stop is the header's, in Done's slot (`talk_header`).
        let button = self.model.composer_button().and_then(|primary| match primary {
            Primary::Stop => None,
            Primary::Resume | Primary::Start => self.start_button(cx),
        });
        let btw = self.btw_button(subject, cx);
        // A card waits and no turn to stop: nothing to write and nothing to say, so no empty strip.
        let queued = !self.model.queue_of(subject).is_empty();
        if field.is_none()
            && editing.is_none()
            && hint.is_empty()
            && button.is_none()
            && btw.is_none()
            && !queued
            && self.model.dictation.is_none()
        {
            return div();
        }
        // The foot: the hint, and "btw" at its end.
        let foot = (!hint.is_empty() || btw.is_some()).then(|| {
            let hint = div().flex_1().min_w_0().text_xs().text_color(rgb(theme::MUTED)).child(hint);
            div().flex().items_center().gap_2().child(hint).children(btw)
        });
        // While dictating into it, the strip floats above the composer: nothing in it moves.
        let strip = self.dictate_strip(crate::dictate::Spot::Reply, cx).map(|strip| {
            let float = div().absolute().left_3().right_3().top(px(-40.)).h(px(36.)).flex().rounded_md();
            float.bg(rgb(theme::RAISED)).border_1().border_color(rgb(theme::BORDER_STRONG)).child(strip)
        });
        let takes_drops = field.is_some();
        div()
            .relative()
            .flex_none()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .flex()
            .flex_col()
            .gap_1()
            // Files from Finder, while the message can be written: their paths go into it, quoted.
            .when(takes_drops, |composer| {
                composer.drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED))).on_drop(
                    cx.listener(|this, dropped: &gpui::ExternalPaths, window, cx| {
                        let (paths, unreadable) = crate::dropped_names(dropped.paths());
                        drop(this.dispatch(Action::TalkDrop { paths, unreadable }, this.input, window, cx));
                    }),
                )
            })
            .children(self.queue_rows(chat, cx))
            .children(chips)
            // The images pasted for the message being written.
            .when(!chat.images.is_empty(), |composer| {
                composer.child(div().flex().flex_wrap().gap_1().children(self.image_chips(
                    &chat.images,
                    "talk-image",
                    cx,
                )))
            })
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .children(field)
                            .children(editing)
                            .children(self.dictate_ring(crate::dictate::Spot::Reply)),
                    )
                    .children(self.composer_comment(&chat.subject, cx))
                    .children(self.dictate_mic(crate::dictate::Spot::Reply, cx))
                    .children(button.map(|button| button.flex_none())),
            )
            .children(foot)
            .children(strip)
            .children(self.mention_list(cx))
    }

    /// The `@` dropdown over the composer (`Model::mention_menu`): each agent's dot, its name,
    /// what it runs. A click takes the row, as ↵ does; the field keeps the keyboard.
    fn mention_list(&self, cx: &mut Context<Self>) -> Option<gpui::Deferred> {
        let menu = self.model.mention_menu()?;
        let most = ottospace_core::complete::MAX_ROWS;
        let from = menu.selected.unwrap_or(0).saturating_sub(most - 1).min(menu.rows.len().saturating_sub(most));
        let rows = menu.rows.iter().enumerate().skip(from).take(most).map(|(index, row)| {
            let colour = self.model.mention_colour(&row.name);
            let dot = div()
                .size(px(10.))
                .flex_none()
                .children(colour.map(|colour| crate::home::dot(theme::identity(Some(colour))).size(px(10.))));
            let control = format!("talk:mention:{index}");
            div()
                .id(("talk-mention", index))
                .relative()
                .h(px(theme::CONTROL))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .cursor_pointer()
                .when(menu.selected == Some(index), |d| d.bg(rgb(theme::SELECTED)))
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(dot)
                .child(div().flex_none().text_color(rgb(theme::TEXT)).child(format!("@{}", row.name)))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(theme::MUTED)).child(row.detail.clone()))
                .child(self.controls.mark(control))
                // On the press: the field keeps the keyboard and its cursor.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        let act = ottospace_core::model::mention::Mention::Take { index };
                        this.dispatch(Action::TalkMention { act }, this.input, window, cx);
                        cx.stop_propagation();
                    }),
                )
        });
        let list = div()
            .absolute()
            .left_3()
            .bottom_full()
            .mb_1()
            .w(px(340.))
            .py_1()
            .flex()
            .flex_col()
            .rounded_md()
            .bg(rgb(theme::BACKGROUND))
            .border_1()
            .border_color(rgb(theme::BORDER_STRONG))
            .shadow(crate::dialog::shadow())
            .occlude()
            .children(rows)
            .children(menu.rows.len().checked_sub(most).filter(|more| *more > 0).map(|more| {
                let note = format!("{more} more: ↑ ↓");
                div()
                    .h(px(theme::CONTROL))
                    .px_2()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .child(note)
            }));
        Some(gpui::deferred(list))
    }

    /// The brief's choices over the empty composer, the recommended one lit: a click or ⌥1–3 puts
    /// that one in the composer, unsent. Model text: drawn only.
    fn suggestion_chips(&self, id: TaskId, suggestion: summary::Suggestion, cx: &mut Context<Self>) -> Option<Div> {
        let summary::Suggestion::Choices(choices, recommended) = suggestion else { return None };
        let chips = choices.iter().enumerate().map(|(n, text)| {
            let lit = recommended == Some(n);
            div()
                .id(("suggest", n))
                .h(px(theme::CONTROL))
                .px(px(theme::SPACE_1_5))
                .min_w_0()
                .max_w_full()
                .flex()
                .items_center()
                .gap_1()
                .rounded(px(theme::RADIUS_SM))
                .border_1()
                .border_color(rgb(if lit { theme::PRIMARY } else { theme::BORDER_STRONG }))
                .bg(rgb(if lit { theme::SELECTED } else { theme::RAISED }))
                .text_xs()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(div().flex_none().text_color(rgb(theme::MUTED)).child(format!("⌥{}", n + 1)))
                .child(div().min_w_0().truncate().child(text.clone()))
                .child(self.controls.mark(format!("talk:suggest:{n}")))
                // The press must not reach the drawer, which takes the keyboard on a press.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.brief(id, summary::Act::Take(Some(n)), window, cx)),
                )
        });
        Some(div().flex().flex_wrap().gap_1().children(chips))
    }

    /// The messages queued while the agent works, above the composer: "Queued", Send now (all of
    /// them as one message), and each on one line with Edit and × on its hover.
    fn queue_rows(&self, chat: &chat::Chat, cx: &mut Context<Self>) -> Option<Div> {
        let queue = self.model.queue_of(&chat.subject);
        if queue.is_empty() {
            return None;
        }
        // Said only when they do not simply go once the agent is done.
        let when = ottospace_core::chat_page::queue_when(chat);
        let stops = self.model.send_now_stops(&chat.subject);
        let now_tip = ottospace_core::chat_page::send_now_tip(stops);
        let button = |mark: String, label: &'static str, tip: &'static str, action: Action| {
            crate::ui::button(
                ElementId::Name(mark.clone().into()),
                crate::ui::Button::Ghost(crate::ui::Face::Label(label.into())),
                crate::ui::State::Rest,
            )
            .child(self.controls.mark(mark))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(
                cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
            )
        };
        // A row's Edit and × show on its hover; all of them while sneak labels them.
        let labelled = self.model.sneak.is_some();
        let rows = queue.iter().map(|queued| {
            let at = queued.id;
            let hover = |kind: &str, label, tip, action| {
                button(format!("talk:{kind}:{at}"), label, tip, action)
                    .when(!labelled, |b| b.invisible().group_hover("queue-row", |s| s.visible()))
            };
            // One line of it: the first, cut; its actions beside it, not at the far edge.
            let line = self.model.queued_line(queued);
            // An agent's words are never the user's to edit.
            let own = queued.draft.is_none();
            div()
                .group("queue-row")
                .flex()
                .items_center()
                .gap_1()
                .child(div().min_w_0().truncate().text_xs().text_color(rgb(theme::TEXT)).child(line))
                .when(own, |row| {
                    let tip = "Back in the composer, unsent";
                    row.child(hover("queue-edit", "Edit", tip, Action::QueueEdit { id: at }))
                })
                .child(hover("queue-remove", "×", "Remove it, unsent", Action::QueueRemove { id: at }))
        });
        let head = div()
            .flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child("Queued")
            .children(when.map(|when| format!("· {when}")))
            .child(div().flex_1())
            .when(self.model.queue_sends(&chat.subject), |head| {
                head.child(button("talk:queue-now".into(), "Send now", now_tip, Action::QueueSendAll))
            });
        Some(div().flex().flex_col().gap_0p5().child(head).children(rows))
    }

    /// The header's Chat | Terminal switch, for a Claude Code
    /// conversation. Greyed while it cannot switch (a turn runs, a card waits).
    pub(crate) fn view_switch(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<Div> {
        if !self.model.drawable(subject) {
            return None;
        }
        let shows = self.model.talk_view(subject);
        let able = self.model.talk_switchable();
        let button = |name: &'static str, label: &'static str, view: View| {
            let on = shows == view;
            self.talk_button(name, label, "Show this conversation natively, or in the CLI's own terminal")
                .when(on, |b| b.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                .when(!able && !on, |b| b.opacity(0.4))
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(Action::TalkView { shows: view }, this.input, window, cx))
                }))
        };
        // The permission mode is on the title's hover, and at the foot when it acts unasked.
        Some(div().flex().items_center().gap_0p5().child(button("view-chat", "Chat", View::Native)).child(button(
            "view-terminal",
            "Terminal",
            View::Terminal,
        )))
    }

    /// What the state reply says of native conversations: structure, counts and labels, never
    /// what the model or a tool wrote.
    pub(crate) fn chats_snapshot(&self) -> serde_json::Value {
        // The conversations of the spaces on the row, hidden ones too, and the drawer's.
        // Every conversation of a space: a session's, each task of a workspace.
        let of = |space: &ottospace_core::model::Space| -> Vec<Subject> {
            let tasks = self.model.members(&space.of).into_iter().map(Subject::Task);
            let own = self.model.space_subject(&space.of).filter(|subject| subject.task().is_none());
            tasks.chain(own).collect()
        };
        let subjects = self.model.spaces().iter().flat_map(of);
        let mut subjects: Vec<Subject> = subjects.chain(self.model.talk.as_ref().map(|t| t.task.clone())).collect();
        subjects.dedup();
        let mut out = serde_json::Map::new();
        let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
        for subject in subjects {
            let Some(chat) = self.model.chat(&subject) else { continue };
            let look = self.drawer.looks.get(&subject);
            let blocks: Vec<serde_json::Value> = chat
                .transcript
                .items()
                .filter_map(|item| look?.parsed.get(&item.id).map(|(_, blocks)| shape(blocks)))
                .collect();
            // Each call's row says whether the user opened it.
            let mut transcript = serde_json::to_value(chat.transcript.summary()).unwrap_or_default();
            // A test run's: each proof row's piece and place, never its words.
            let proofs = subject
                .task()
                .filter(|_| test_run)
                .map(|task| ottospace_core::chat_page::proof_rows(&self.model, task, &chat.transcript))
                .unwrap_or_default();
            if let Some(entries) = transcript["entries"].as_array_mut() {
                for (entry, item) in entries.iter_mut().zip(chat.transcript.items()) {
                    if entry["kind"] == "tool" {
                        entry["expanded"] = look.is_some_and(|look| look.open.contains(&item.id)).into();
                    }
                    // A test run's: a memory row's act once done, never its words or where.
                    if let Entry::Tool { tool, detail, state: state @ ottospace_core::transcript::Call::Done, .. } =
                        &item.entry
                        && test_run
                        && tool == ottospace_core::memory::TOOL
                        && let Some((line, _)) = ottospace_core::memory::row(detail.text(), *state, None)
                    {
                        entry["memory"] = line.split(' ').next().unwrap_or_default().to_lowercase().into();
                    }
                    if let Some((_, row)) = proofs.iter().find(|(at, _)| *at == item.id) {
                        entry["proof"] = serde_json::json!({ "n": row.n, "place": row.place, "row": item.id });
                    }
                    // A test run's: how many images a message (or a look's row) carries, and of them how many are read
                    // (drawn as thumbnails); never their names.
                    let images = item.entry.images();
                    if test_run && (matches!(item.entry, Entry::User { .. }) || !images.is_empty()) {
                        entry["images"] = images.len().into();
                        entry["images_read"] = self.message_shown(images, 0).0.len().into();
                    }
                }
            }
            // A test run's: the first card's proof by number, its age, never its words.
            if let Some(card) = transcript["cards"].get_mut(0)
                && let Some(shelf) = subject
                    .task()
                    .filter(|_| test_run)
                    .and_then(|task| ottospace_core::chat_page::card_shelf(&self.model, task))
            {
                let tiles = shelf
                    .tiles
                    .iter()
                    .map(|t| serde_json::json!({ "n": t.n, "before": t.before, "old": t.old, "gone": t.gone }));
                card["proof"] = tiles.collect::<Vec<_>>().into();
            }
            // And each group, whether it is open (`transcript::groups`, in the summary's order).
            let items = ottospace_core::transcript::drawn(chat.transcript.items().collect());
            let open = ottospace_core::transcript::groups(&items, |id| look.is_some_and(|look| look.opened(id)));
            if let Some(groups) = transcript["groups"].as_array_mut() {
                for (group, open) in groups.iter_mut().zip(open) {
                    group["expanded"] = open.open.into();
                }
            }
            out.insert(
                crate::talk::key(&subject),
                serde_json::json!({
                    "view": self.model.talk_view(&subject),
                    "native": self.drawer.native.contains_key(&subject),
                    "transcript": transcript,
                    "replies": blocks,
                    "draft_chars": chat.draft.text().chars().count(),
                    // Messages queued while the agent works: how many, never their words; and whether the user's stop holds them.
                    "queued": self.model.queue_of(&subject).len(),
                    // Images pasted for the message being written: how many, never their names.
                    "images": chat.images.len(),
                    "held": chat.held,
                    // The user's editor has its draft (⌃G).
                    "editing": self.model.edits(&subject),
                    "deny": chat.deny,
                    "away": look.is_some_and(|look| look.away),
                    // That the ended agent left details, and whether they show: never what they say.
                    "details": self.drawer.details.contains_key(&subject),
                    "details_open": look.is_some_and(|look| look.details),
                    "unread_open": look.is_some_and(|look| look.unread),
                    "dial": self.dial_snapshot(&subject),
                    "working": self.working_snapshot(&subject, chat),
                    // The summary row (`task_summaries`): pending, ready or failed, its links' kinds.
                    "summary": self.summary_snapshot(&subject),
                    // The handoff card: whose, how many it replaced, open; never its words.
                    "handoff": subject.task().and_then(|id| Some((id, self.model.tasks.get(id)?.handoff.as_ref()?)))
                        .map(|(id, h)| serde_json::json!({ "runner": h.runner, "replaced": h.replaced, "open": self.model.handoffs_open.contains(&id),
                            "next": self.model.handoff_next(id).map(|runner| runner.spec().display) })),
                    // How much of the transcript is selected, never its text; whether it has the keys.
                    "selection": self.selection_snapshot(&subject),
                    "btw": crate::btw::snapshot(&self.model, &subject),
                    // What ottospace added to the run, by kind and count: never its words or paths.
                    // The first message's tags drawn as pills: a count, never the words.
                    "asked_tags": chat.asked.as_ref().map_or(0, |(_, parts)| {
                        parts.iter().filter(|part| matches!(part, compose::Part::Tag { .. })).count()
                    }),
                    "context": chat.added.as_ref().map(|added| serde_json::json!({
                        "items": added.count(), "via": added.via, "tools": added.tools.len(),
                        "briefed": added.briefed, "folder": added.folder.is_some(),
                        "open": look.is_some_and(|look| look.context),
                    })),
                }),
            );
        }
        serde_json::json!({ "chats": out, "opened": self.drawer.opened })
    }
}

/// What the core asked to reach an agent.
pub enum NativeInput {
    Send(String, Vec<ottospace_agents::Image>),
    Answer { ticket: u64, allow: bool, message: Option<String> },
    Answers { ticket: u64, answers: Vec<ottospace_core::ask::Chosen> },
    Interrupt,
    SetModel(String),
    ReadLimits,
}

impl Native {
    /// Its CLI's process id: none for a worker's, whose CLI is not on this Mac.
    pub(crate) fn pid(&self) -> Option<i32> {
        (self.pid > 0).then_some(self.pid)
    }

    /// Its process has exited.
    pub(crate) fn reaped(&self) -> bool {
        self.driver.reaped()
    }

    fn end_decision(&mut self) {
        if let Some((_, reply, _)) = self.decision.take() {
            let _ = reply.send(crate::control::error("turn ended before the user answered"));
        }
    }

    fn reply_decision(&mut self, ticket: u64, result: serde_json::Value) -> bool {
        if let Some((_, reply, _)) = self.decision.take_if(|(n, _, _)| *n == ticket) {
            let _ = reply.send(result.to_string());
            return true;
        }
        false
    }

    /// The request numbered `n`, to answer once.
    fn take(&mut self, n: u64) -> Option<Ticket> {
        let at = self.tickets.iter().position(|(of, _)| *of == n)?;
        Some(self.tickets.remove(at).1)
    }

    /// A request's whole payload, for "Show all".
    pub(crate) fn full(&self, ticket: u64) -> Option<String> {
        self.tickets.iter().find(|(n, _)| *n == ticket).map(|(_, t)| t.full().text().to_string())
    }
}

/// A runner's event as the core's, its requests numbered. `None`: nothing the drawer shows.
fn translate(native: &mut Native, said: Said, details: bool) -> Option<Event> {
    if matches!(said, Said::TurnFinished { .. } | Said::Exited { .. }) {
        native.end_decision();
    }
    let text = |u: &ottospace_agents::Untrusted| Text::new(u.text());
    Some(match said {
        Said::Started { session, model, mode } => {
            if let Some(model) = &model {
                native.model = model.clone();
            }
            Event::Started { session, model, mode }
        }
        // Past `MAX_CARDS` waiting, denied at once: no request is left waiting unseen.
        Said::Permission { ticket, tool, label, detail, .. }
            if native.tickets.len() + usize::from(native.decision.is_some()) >= MAX_CARDS =>
        {
            let answer = Answer::Deny { message: Some("Too many requests at once: ask again.".into()) };
            let _ = native.driver.send(Input::Answer { ticket, answer });
            let reason = "too many requests at once".to_string();
            Event::AutoDenied { tool, label, reason, detail: text(&detail) }
        }
        Said::Permission { ticket, tool, label, detail, len, cut, claim, questions, .. } => {
            native.next += 1;
            native.tickets.push((native.next, ticket));
            let (detail, claim) = (text(&detail), text(&claim));
            Event::Permission { ticket: native.next, tool, label, detail, len, cut, claim, questions }
        }
        Said::PermissionClosed { ticket } => {
            let at = native.tickets.iter().position(|(_, t)| *t == ticket)?;
            let (n, _) = native.tickets.remove(at);
            Event::PermissionClosed { ticket: n }
        }
        said => return event_of(said, details),
    })
}

/// A runner's event as the core's, of those that need no process: a live chat's and a replay's
/// (`city_replay`). `None`: nothing the drawer shows, or one only a process answers.
pub(crate) fn event_of(said: Said, details: bool) -> Option<Event> {
    let text = |u: &ottospace_agents::Untrusted| Text::new(u.text());
    Some(match said {
        Said::TurnStarted => Event::TurnStarted,
        Said::TextDelta { text: t } => Event::TextDelta { text: text(&t) },
        Said::Text { text: t } => Event::Text { text: text(&t) },
        Said::ToolStart { id, parent, tool, station, label, detail, diff, gist } => {
            Event::ToolStart { id, parent, tool, station, label, detail: text(&detail), diff, gist }
        }
        Said::ToolEnd { id, failed, output } => {
            Event::ToolEnd { id, failed, output: Some(text(&output)).filter(|output| !output.is_empty()) }
        }
        Said::Subtask { id, description } => Event::Subtask { id, description: text(&description) },
        Said::SubtaskEnded { id, status, summary } => Event::SubtaskEnded { id, status, summary: text(&summary) },
        Said::Note { text: t } => Event::Note { text: text(&t) },
        Said::Peer { name, text: t } => Event::Peer { name: text(&name), text: text(&t) },
        Said::DeniedBy { tool, by } => Event::DeniedBy { tool, by },
        Said::ModelFallback { from, to } => Event::ModelFallback { from, to },
        Said::AutoDenied { tool, label, reason, detail } => {
            Event::AutoDenied { tool, label, reason: reason.into(), detail: text(&detail) }
        }
        Said::Usage { context, window, cost_micro_usd, output } => {
            Event::Usage { context, window, cost_micro_usd, output }
        }
        Said::Compaction => Event::Compaction,
        Said::Limit { resets } => Event::Limit { resets },
        Said::Windows { windows, whole } => Event::Windows { windows, whole },
        Said::TurnFinished { outcome } => Event::TurnFinished { outcome },
        Said::Error { kind, retrying } => Event::Error { kind, retrying },
        // A side question's: `sync_native` takes them aside; one started is nothing to show.
        Said::SideStarted { .. } | Said::SideAnswer { .. } | Said::SideFailed { .. } => return None,
        // Its stderr may hold tokens: the core hears only that there is some.
        Said::Exited { code, signal, .. } => Event::Exited { code, signal, details },
        // A hook of the user's that starts: the dial's Hooks station. Its other lines are quiet.
        Said::Unknown { kind } if kind == "system.hook_started" => Event::Hook,
        Said::Unknown { kind } if ottospace_agents::is_quiet(&kind) => return None,
        Said::Unknown { kind } => Event::Unknown { kind },
        Said::Started { .. } | Said::Permission { .. } | Said::PermissionClosed { .. } | Said::Race(_) => return None,
    })
}

/// A steering race's log line (#525): its name, the race's number in the issue and whose it was.
fn race_fields(subject: &Subject, race: Race) -> (&'static str, serde_json::Value) {
    let (name, n) = match race {
        Race::StopCarried { between: true } => ("steer_stop_carried", 1),
        Race::StopCarried { between: false } => ("steer_stop_carried", 3),
        Race::QueueEarly => ("steer_queue_early", 2),
    };
    let whose = match subject {
        Subject::Task(id) => serde_json::json!({ "race": n, "task": id }),
        Subject::Session { runner, id } => serde_json::json!({ "race": n, "runner": runner, "session": id }),
    };
    (name, whose)
}

/// The file of a pasted image in `dir`, checked again here: its name is one component ottospace
/// makes (`Pasted::new`), the path's folder is `dir` itself, and it is a regular file there, not a
/// symlink (never followed, to read or to remove). `None`: none such.
pub(crate) fn image_file(dir: &Path, image: &ottospace_core::tasks::Pasted) -> Option<std::path::PathBuf> {
    let image = ottospace_core::tasks::Pasted::new(image.id(), image.kind())?;
    // The folder itself a folder, not a symlink to one elsewhere.
    if !std::fs::symlink_metadata(dir).ok()?.file_type().is_dir() {
        return None;
    }
    let path = dir.join(image.file());
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (path.parent() == Some(dir) && meta.file_type().is_file()).then_some(path)
}

/// At start: the pasted images no task or queued message names (a draft's, before a quit or a
/// crash) are removed. Only regular files named as ottospace names one; nothing else is touched.
pub(crate) fn clean_images(tasks: &[ottospace_core::tasks::Task]) {
    let Some(dir) = crate::config::images_dir() else { return };
    let named: std::collections::BTreeSet<String> = tasks
        .iter()
        .flat_map(|task| task.images.iter().chain(task.queued.iter().flat_map(|queued| queued.images.iter())))
        .map(|image| image.file())
        .collect();
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // A comment's note (`<id>.note.txt`) goes with its picture.
        if let Some(id) = name.strip_suffix(".note.txt") {
            let picture = ottospace_core::tasks::Pasted::comment(id, "png");
            let gone = picture.is_some_and(|picture| !named.contains(&picture.file()));
            if gone && entry.file_type().is_ok_and(|kind| kind.is_file()) {
                let _ = std::fs::remove_file(entry.path());
            }
            continue;
        }
        let ours = name.split_once('.').and_then(|(id, kind)| ottospace_core::tasks::Pasted::new(id, kind));
        if let Some(image) = ours.filter(|image| !named.contains(&image.file())) {
            if let Some(path) = image_file(&dir, &image) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// A picture's file, links resolved (`real`), may be shown: inside `root` (the task's checkout),
/// or in ottospace's shared folder, where an agent puts a picture to show. The folder only while
/// it is a folder of its own: a link put in its place would make another folder's pictures drawn.
fn may_show(real: &std::path::Path, root: Option<&std::path::Path>) -> bool {
    let shared = crate::config::shared_dir()
        .filter(|dir| std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()))
        .and_then(|dir| std::fs::canonicalize(dir).ok());
    root.is_some_and(|root| real.starts_with(root)) || shared.is_some_and(|shared| real.starts_with(shared))
}

/// Reads a local image for a thumbnail, off the main thread: inside the repository once its
/// links are resolved, a regular file of at most `MAX_THUMB`, a PNG, JPEG, GIF or WebP by its
/// first bytes. Never a URL: nothing is fetched.
pub(crate) fn read_thumb(path: String, repo: Option<String>) -> Thumb {
    reading(move || {
        let real = std::fs::canonicalize(&path).ok()?;
        let root = repo.and_then(|repo| std::fs::canonicalize(repo).ok());
        if !may_show(&real, root.as_deref()) {
            return None;
        }
        picture(&real)
    })
}

/// A message's image's path, as its thumbnail is known by (`Drawer::thumbs`) and Quick Look shows it.
pub(crate) fn message_image(dir: &Path, image: &Pasted) -> String {
    dir.join(image.file()).to_string_lossy().into_owned()
}

/// Reads a message's image from the private images folder, off the main thread: checked as a
/// send reads it (`image_file`), then as `read_thumb` reads one.
pub(crate) fn read_message_image(image: Pasted) -> Thumb {
    reading(move || picture(&image_file(&crate::config::images_dir()?, &image)?))
}

/// A message's image made small for the page, which re-sends a row whole (at most `PAGE_THUMB`, a PNG):
/// as it is if already that small.
pub(crate) fn read_page_thumb(image: Pasted) -> Thumb {
    reading(move || {
        let full = picture(&image_file(&crate::config::images_dir()?, &image)?)?;
        let read = image::load_from_memory(&full.bytes).ok()?;
        let (w, h) = PAGE_THUMB;
        if read.width() <= w && read.height() <= h {
            return Some(full);
        }
        let mut png = std::io::Cursor::new(Vec::new());
        read.thumbnail(w, h).write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png.into_inner())))
    })
}

/// A page thumbnail's most, in pixels: `picture::THUMB` at twice its points.
const PAGE_THUMB: (u32, u32) = (320, 144);

/// `read` on a thread of its own: its picture, once read, wakes the window.
fn reading(read: impl FnOnce() -> Option<Arc<gpui::Image>> + Send + 'static) -> Thumb {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(read());
        ottospace_mac::wake::post();
    });
    Thumb::Reading(receive)
}

/// The picture at `path`: a regular file of at most `MAX_THUMB`, a PNG, JPEG, GIF or WebP by its
/// first bytes.
fn picture(path: &Path) -> Option<Arc<gpui::Image>> {
    if std::fs::metadata(path).ok()?.len() > MAX_THUMB {
        return None;
    }
    let image = ottospace_agents::Image::load(path).ok()?;
    let format = match image.media {
        ottospace_agents::Media::Png => gpui::ImageFormat::Png,
        ottospace_agents::Media::Jpeg => gpui::ImageFormat::Jpeg,
        ottospace_agents::Media::Gif => gpui::ImageFormat::Gif,
        ottospace_agents::Media::Webp => gpui::ImageFormat::Webp,
    };
    Some(Arc::new(gpui::Image::from_bytes(format, image.bytes)))
}

impl Workspace {
    /// A message's pictures that are drawn (read, and in its checkout): what Quick Look steps through.
    pub(crate) fn shown_pictures(&self, blocks: &[Block]) -> Vec<String> {
        let mut shown: Vec<String> = Vec::new();
        images(blocks, &mut |path| {
            if matches!(self.drawer.thumbs.get(path), Some(Thumb::Ready(_))) && !shown.iter().any(|p| p == path) {
                shown.push(path.to_string());
            }
        });
        shown
    }

    /// A drawn picture, clickable: the user's click shows its message's pictures over the window
    /// from this one (`QuickLookOpen`); with ⌘, it opens in a viewer beside instead. Each is
    /// checked again at the click, its links resolved, inside this chat's checkout (as a link is):
    /// a thumbnail read for another task, or a file swapped for a link since, opens nothing.
    fn picture_button(
        &self,
        of: &Links,
        at: &str,
        path: &str,
        pictures: &[String],
        picture: gpui::Img,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = format!("chat-picture:{at}");
        let (path, pictures, of) = (path.to_string(), pictures.to_vec(), of.clone());
        div()
            .id(ElementId::Name(control.clone().into()))
            .flex_none()
            .cursor_pointer()
            .rounded_md()
            .hover(|s| s.opacity(0.85))
            .child(picture)
            .child(self.controls.mark(control))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Show it big · ⌘-click: open beside".into()))))
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.open_picture(&of, &path, &pictures, e.modifiers().platform, window, cx);
            }))
            .into_any_element()
    }

    /// A message's images, a row of thumbnails under its words; one not read yet (or no longer
    /// there) is its number. The user's click shows the read ones over the window from this one
    /// (Quick Look, with no Open in Pane: a private file). `chat-image:<key>:<id>:<n>`, where each is drawn.
    fn message_images(&self, key: &str, id: u64, images: &[Pasted], cx: &mut Context<Self>) -> AnyElement {
        let Some(dir) = crate::config::images_dir() else { return div().into_any_element() };
        let thumb = |n: usize, image: &Pasted| {
            let control = format!("chat-image:{key}:{id}:{n}");
            let Some(Thumb::Ready(read)) = self.drawer.thumbs.get(&message_image(&dir, image)) else {
                let chip = crate::ui::chip(format!("Image {}", n + 1), None);
                return chip.child(self.controls.mark(control)).into_any_element();
            };
            let (w, h) =
                crate::picture::size(&read.bytes).map_or(crate::picture::THUMB, |(w, h)| crate::picture::thumb(w, h));
            let images = images.to_vec();
            div()
                .id(ElementId::Name(control.clone().into()))
                .flex_none()
                .cursor_pointer()
                .rounded_md()
                .overflow_hidden()
                .border_1()
                .border_color(rgb(theme::BORDER))
                .hover(|s| s.opacity(0.85))
                .child(img(ImageSource::Image(read.clone())).w(px(w)).h(px(h)))
                .child(self.controls.mark(control))
                .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Show it big".into()))))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_message_image(&images, n, window, cx);
                }))
                .into_any_element()
        };
        let row = images.iter().enumerate().map(|(n, image)| thumb(n, image));
        div().flex().flex_wrap().gap_1p5().pt_1().children(row).into_any_element()
    }

    /// Of a message's `images`, the paths of those read (drawn), and where the `n`th is among
    /// them, if it is: a repeated image is each place's own.
    pub(crate) fn message_shown(&self, images: &[Pasted], n: usize) -> (Vec<String>, Option<usize>) {
        let Some(dir) = crate::config::images_dir() else { return (Vec::new(), None) };
        let read = |image: &Pasted| {
            let path = message_image(&dir, image);
            matches!(self.drawer.thumbs.get(&path), Some(Thumb::Ready(_))).then_some(path)
        };
        let paths: Vec<Option<String>> = images.iter().map(read).collect();
        let at = paths.get(n).and_then(Option::as_ref).map(|_| paths[..n].iter().flatten().count());
        (paths.into_iter().flatten().collect(), at)
    }

    /// Image `n` of a message's `images`, as its click: Quick Look over the read ones, from it.
    pub(crate) fn open_message_image(&mut self, images: &[Pasted], n: usize, window: &Window, cx: &mut Context<Self>) {
        let (pictures, at) = self.message_shown(images, n);
        if let Some(at) = at {
            self.dispatch(Action::QuickLookOpen { pictures, at, pane: false }, self.input, window, cx);
        }
    }

    /// Picture `path` of `pictures` (a reply's, as drawn), as its click: Quick Look over them all;
    /// `cmd`: open beside. Only one in the task's repository or the shared folder.
    pub(crate) fn open_picture(
        &mut self,
        of: &Links,
        path: &str,
        pictures: &[String],
        cmd: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let root = match of {
            Links::Chat(subject) => self.repo_of(subject).and_then(|root| std::fs::canonicalize(root).ok()),
            Links::File { .. } => None,
        };
        let inside = |shown: &String| {
            let real = std::fs::canonicalize(shown).ok().filter(|real| may_show(real, root.as_deref()))?;
            Some((shown.clone(), real.to_string_lossy().into_owned()))
        };
        let checked: Vec<(String, String)> = pictures.iter().filter_map(inside).collect();
        let Some(place) = checked.iter().position(|(shown, _)| *shown == path) else {
            self.error = Some("that picture is not in the task's repository or ottospace's shared folder".into());
            return cx.notify();
        };
        // Each drawn under its checked path too: what Quick Look draws.
        for (shown, real) in &checked {
            if let Some(Thumb::Ready(image)) = self.drawer.thumbs.get(shown) {
                let image = image.clone();
                self.drawer.thumbs.insert(real.clone(), Thumb::Ready(image));
            }
        }
        let action = if cmd {
            let path = checked[place].1.clone();
            Action::OpenFile {
                path,
                axis: ottospace_core::Axis::Right,
                beside: None,
                reuse: false,
                at: None,
                owner: None,
                tab: false,
            }
        } else {
            let pictures = checked.into_iter().map(|(_, real)| real).collect();
            Action::QuickLookOpen { pictures, at: place, pane: true }
        };
        self.dispatch(action, self.input, window, cx);
    }
}

impl Workspace {
    /// Quick Look: the picture on show over the window, fitted inside a margin, dimmed behind;
    /// its place among its message's, and Open in Pane. A click outside closes it.
    pub(crate) fn render_quick_look(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = self.model.quick_look.as_ref()?;
        let path = look.shown()?;
        // The window less a margin and the foot's row; never larger than the picture itself.
        let room = window.viewport_size();
        let (most_w, most_h) = ((f32::from(room.width) - 96.).max(1.), (f32::from(room.height) - 140.).max(1.));
        let image = match self.drawer.thumbs.get(path) {
            Some(Thumb::Ready(image)) => {
                let (w, h) = crate::picture::size(&image.bytes).map_or((most_w, most_h), |(w, h)| {
                    let scale = crate::viewer_picture::fit((most_w, most_h), w, h);
                    (w as f32 * scale, h as f32 * scale)
                });
                img(ImageSource::Image(image.clone())).w(px(w)).h(px(h)).into_any_element()
            }
            // Being read again (a viewer of it reloaded): the overlay stays, and says so.
            _ => muted("Reading the picture…".to_string()).p_6().into_any_element(),
        };
        let picture = div()
            .relative()
            .rounded_md()
            .overflow_hidden()
            .shadow_lg()
            // A click on the picture is not one outside it.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(image)
            .child(self.controls.mark("quick-look:picture"));
        let button = |id: &'static str, label: &'static str, tip: &'static str, action: Action| {
            crate::ui::button(id, crate::ui::Button::Secondary(label.into()), crate::ui::State::Rest)
                .child(self.controls.mark(format!("quick-look:{id}")))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(
                    cx.listener(move |this, _, window, cx| drop(this.dispatch(action.clone(), this.input, window, cx))),
                )
        };
        let (at, of) = (look.at, look.pictures.len());
        let foot = div()
            .flex()
            .items_center()
            .gap_3()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .when(of > 1, |d| {
                d.child(button("prev", "←", "Previous picture (←)", Action::QuickLookStep { delta: -1 }))
                    .child(format!("{} of {of}", at + 1))
                    .child(button("next", "→", "Next picture (→)", Action::QuickLookStep { delta: 1 }))
            })
            .when(look.pane, |d| {
                d.child(button(
                    "pane",
                    "Open in Pane",
                    "In a viewer beside, to zoom and keep (↵)",
                    Action::QuickLookPane,
                ))
            })
            .child("esc closes");
        Some(
            crate::dialog::backdrop("quick-look", crate::ui::dialog::DIM, Action::QuickLookClose, cx)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(picture)
                .child(foot),
        )
    }
}

/// The local images among `blocks`.
pub(crate) fn images(blocks: &[Block], each: &mut impl FnMut(&str)) {
    for block in blocks {
        if let Block::Image { path, .. } = block {
            each(path)
        }
        markdown::inner(block).into_iter().for_each(|blocks| images(blocks, each));
    }
}

/// Each code block's text to copy, in the order the page numbers them (as `images`).
pub(crate) fn codes(blocks: &[Block], each: &mut impl FnMut(&str)) {
    for block in blocks {
        if let Block::Code { copy, .. } = block {
            each(copy)
        }
        markdown::inner(block).into_iter().for_each(|blocks| codes(blocks, each));
    }
}

/// A reply's structure for the state: how many blocks of each kind (and list items with a task
/// box, `task`), and links. No text.
pub(crate) fn shape(blocks: &[Block]) -> serde_json::Value {
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    fn count(blocks: &[Block], counts: &mut std::collections::BTreeMap<&str, usize>) {
        for block in blocks {
            if let Block::List { items, .. } = block {
                let tasks = items.iter().filter(|item| item.task.is_some()).count();
                if tasks > 0 {
                    *counts.entry("task").or_default() += tasks;
                }
            }
            markdown::inner(block).into_iter().for_each(|blocks| count(blocks, counts));
            *counts.entry(markdown::kind(block)).or_default() += 1;
        }
    }
    count(blocks, &mut counts);
    let links = markdown::links_of(blocks);
    let web = links.iter().filter(|link| matches!(link.target, Target::Web(_))).count();
    serde_json::json!({ "blocks": counts, "links": { "web": web, "file": links.len() - web } })
}

/// A notice drawn as a thin rule with a word, not a sentence: the user's stop, and a resume
/// with the turns above it. The word, and how it ended, for the hover.
pub(crate) fn divider(notice: &Notice) -> Option<(&'static str, Option<String>)> {
    match notice {
        Notice::Ended { by_user: true, code, signal, .. } => Some(("stopped", how(*code, *signal))),
        Notice::Resumed { here: true, ended: Some(end) } if end.by_user => {
            Some(("stopped · resumed", how(end.code, end.signal)))
        }
        Notice::Resumed { here: true, ended: Some(end) } => {
            let how = how(end.code, end.signal).map_or(String::new(), |how| format!(" ({how})"));
            Some(("ended · resumed", Some(format!("The agent ended{how}"))))
        }
        Notice::Resumed { here: true, ended: None } => Some(("resumed", None)),
        Notice::Paused => Some(("paused", Some("Not started: Start sends its task".into()))),
        _ => None,
    }
}

/// How an agent ended, when its program said: `exit 1`, `signal 9`.
fn how(code: Option<i32>, signal: Option<i32>) -> Option<String> {
    match (code, signal) {
        (_, Some(signal)) => Some(format!("signal {signal}")),
        (Some(code), None) => Some(format!("exit {code}")),
        (None, None) => None,
    }
}

/// The fixed words a notice says.
pub(crate) fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::Interrupted => "Stopped. The session goes on.".into(),
        Notice::Failed { kind } => format!("The agent reported: {kind}. The turn failed."),
        Notice::Error { kind, retrying: true } => format!("{kind}: trying again."),
        Notice::Error { kind, .. } => format!("The agent reported: {kind}."),
        Notice::Compacted => "The context was compacted.".into(),
        Notice::Allowed { tool, label, .. } => {
            format!("You allowed {}.", ottospace_core::chat_page::tool_line(tool, label))
        }
        Notice::Denied { tool, label, .. } => {
            format!("You denied {}.", ottospace_core::chat_page::tool_line(tool, label))
        }
        Notice::Withdrawn { question: true, .. } => "The agent went on without your answer.".into(),
        Notice::Withdrawn { tool, label, .. } => {
            format!("Withdrawn: {}. The agent stopped waiting.", ottospace_core::chat_page::tool_line(tool, label))
        }
        Notice::Declined => "You declined to answer.".into(),
        Notice::DeniedBy { tool, by } => {
            let by = match by {
                By::Settings => " by your settings",
                By::Mode => " by the permission mode",
                By::AutoMode => " by auto mode",
                By::Hook => " by a hook",
                By::Folder => ": outside the folders it may use",
                By::Safety => " by a safety check",
                By::Sandbox => " by the sandbox",
                By::Nobody => ": nobody could be asked",
                By::Other => "",
            };
            format!("Denied: {tool}{by}.")
        }
        Notice::ModelFallback { from: Some(from), to } => format!("The model changed: {from} → {to}."),
        Notice::ModelFallback { from: None, to } => format!("The model changed to {to}."),
        Notice::Resumed { here: true, .. } => "Resumed.".into(),
        Notice::Resumed { here: false, .. } => {
            "Session resumed. Earlier turns are in its file: Terminal shows them.".into()
        }
        Notice::Paused => "Paused.".into(),
        Notice::MessageElsewhere => "A message, in the other terminal.".into(),
        Notice::MessageBefore => "A message. Its words are in the session's file: Terminal shows them.".into(),
        // Drawn as a row of its own (`uses_row`), never by these words.
        Notice::AppUsed { what, app, .. } => format!("The task {} {app}.", what.verb()),
        Notice::Ended { by_user: true, .. } => "Stopped.".into(),
        Notice::Ended { code, signal, replied, .. } => {
            let how = how(*code, *signal).map_or(String::new(), |how| format!(" ({how})"));
            match replied {
                true => format!("The agent ended{how}."),
                false => format!("The agent ended before replying{how}. Terminal view may show why."),
            }
        }
    }
}

fn muted(text: String) -> Div {
    div().text_xs().text_color(rgb(theme::MUTED)).child(text)
}

/// Plain text in the terminal's font, lines kept, not wrapped.
fn code_text(text: &str) -> Div {
    code_style(div()).child(text.to_string())
}

/// `code_text`'s look on a div of its own (a selectable text's).
fn code_style(d: Div) -> Div {
    code_font(d).whitespace_nowrap()
}

/// Code's family and size: a fence's, wrapped or not.
fn code_font(d: Div) -> Div {
    d.font_family(crate::terminal::font_family()).text_xs()
}

/// A task item's box, ticked when done.
fn task_box(done: bool) -> Div {
    let tick = div().text_size(px(9.)).text_color(rgb(theme::BACKGROUND)).child("✓");
    div()
        .flex_none()
        .mt(px(4.))
        .size(px(12.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(if done { theme::PRIMARY } else { theme::BORDER_STRONG }))
        .when(done, |d| d.bg(rgb(theme::PRIMARY)))
        .flex()
        .items_center()
        .justify_center()
        .children(done.then_some(tick))
}

/// What a link in a run of text does: opens, or (in a viewer) scrolls to a heading or footnote.
enum Goes {
    Link(markdown::Link),
    Anchor(String),
}

/// About how wide a table's character is drawn, in points (`text_xs`).
const TABLE_CHAR: f32 = 7.6;

#[cfg(test)]
mod tests {

    #[test]
    fn a_card_counts_as_seen_only_on_the_surface_on_show_and_in_its_run() {
        let card = |run| (Subject::Task(7), run, 1);
        let (old, new) = (card(1), card(2));
        assert!(saw_card(false, Some(&old), None, &old));
        // The native drawer drew it, the page took over and has not: nothing until it does.
        assert!(!saw_card(true, Some(&old), None, &old));
        assert!(saw_card(true, None, Some(&old), &old));
        // Nor the page's, once the native drawer is back.
        assert!(!saw_card(false, None, Some(&old), &old));
        // Its agent started again and asks with the same ticket: another card, on either.
        assert!(!saw_card(false, Some(&old), None, &new));
        assert!(!saw_card(true, None, Some(&old), &new));
        // Another agent's with the same run and ticket.
        assert!(!saw_card(true, None, Some(&(Subject::Task(8), 1, 1)), &old));
    }

    /// A file read a month on: its prompt and calls take their records' times, so the hover says
    /// the minute the session took, not the month since.
    #[test]
    fn a_files_prompt_is_timed_by_its_record_not_the_read() {
        use super::*;
        use ottospace_sessions::What;
        let file = [
            (
                1_000,
                What::Words {
                    user: true,
                    text: ottospace_core::transcript::Text::new("made-up prompt"),
                    images: Vec::new(),
                },
            ),
            (
                2_000,
                What::ToolStart {
                    id: "a".into(),
                    tool: "Bash".into(),
                    station: Station::Shell,
                    summary: "cargo".into(),
                    detail: None,
                    diff: None,
                    gist: None,
                },
            ),
            (7_000, What::ToolEnd { id: "a".into(), failed: false, station: None, summary: None, output: None }),
        ];
        let month = 30 * 24 * 3_600_000;
        let mut t = ottospace_core::transcript::Transcript::default();
        for (at, what) in file {
            for event in watched(&ottospace_sessions::Event { at, what }, false) {
                t.fold(event, month);
            }
        }
        let w = t.spent.view(month, None, false, false).unwrap_or_else(|| panic!("a call"));
        // The model's 1 s before the call, its 5 s; never the month.
        assert_eq!((w.total.as_deref(), w.model), (Some("5s"), Some(17)));
    }

    /// Each race of #525 is logged by its name and number, with ids alone.
    #[test]
    fn a_steering_race_is_logged_by_name_and_id() {
        use super::*;
        let task = Subject::Task(7);
        let fields = |race| race_fields(&task, race);
        assert_eq!(
            fields(Race::StopCarried { between: true }),
            ("steer_stop_carried", serde_json::json!({"race": 1, "task": 7}))
        );
        assert_eq!(fields(Race::StopCarried { between: false }).1["race"], 3);
        assert_eq!(fields(Race::QueueEarly), ("steer_queue_early", serde_json::json!({"race": 2, "task": 7})));
        let session = Subject::Session { runner: "claude".into(), id: "8f14e45f".into() };
        assert_eq!(
            race_fields(&session, Race::QueueEarly).1,
            serde_json::json!({"race": 2, "runner": "claude", "session": "8f14e45f"})
        );
    }

    /// A pasted image's file is only a regular file named as ottospace names one, in the folder
    /// itself: a symlink planted there (to a file outside) is neither read nor removed through.
    #[test]
    fn an_image_file_is_never_a_symlink_or_outside_its_folder() {
        struct Dir(std::path::PathBuf);
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let root = Dir(std::env::temp_dir().join(format!("ottospace-images-{}", std::process::id())));
        let (dir, outside) = (root.0.join("images"), root.0.join("secret.txt"));
        std::fs::create_dir_all(&dir).expect("a folder");
        std::fs::write(&outside, "made-up").expect("a file");
        let image = |id: &str| ottospace_core::tasks::Pasted::new(id, "png").expect("a name");
        std::fs::write(dir.join("00000000000000a1.png"), [0x89, b'P', b'N', b'G']).expect("an image");
        std::os::unix::fs::symlink(&outside, dir.join("00000000000000a2.png")).expect("a symlink");
        assert_eq!(super::image_file(&dir, &image("00000000000000a1")), Some(dir.join("00000000000000a1.png")));
        assert_eq!(super::image_file(&dir, &image("00000000000000a2")), None, "a symlink");
        assert_eq!(super::image_file(&dir, &image("00000000000000a3")), None, "none there");
        assert!(outside.exists());
    }
    use super::*;

    #[test]
    fn a_question_with_a_footnote_is_still_its_last_block() {
        let (context, asked) = question_blocks("Some context.\n\nUse option A?[^1]\n\n[^1]: A keeps the cache.");
        assert_eq!(asked.map(|asked| markdown::plain(&[asked])).as_deref(), Some("Use option A?[1]"));
        assert!(matches!(&context[..], [Block::Para(_), Block::Footnotes(_)]), "{context:#?}");
    }

    /// A made-up Claude Code session in `cwd`, under `config`: its file, from its first record.
    fn session_file(config: &Path, cwd: &Path, id: &str) -> std::path::PathBuf {
        let file = config.join("projects").join(ottospace_sessions::claude::slug(cwd)).join(format!("{id}.jsonl"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let first = serde_json::json!({"type": "user", "message": {"role": "user", "content": "made-up prompt"},
            "timestamp": "2026-11-13T09:00:00.000Z", "cwd": cwd, "sessionId": id});
        std::fs::write(&file, format!("{first}\n")).unwrap();
        file
    }

    /// A tool call's record, as Claude Code writes one: `n` names its call and message.
    fn call(n: usize) -> String {
        let block = serde_json::json!({"type": "tool_use", "id": format!("toolu_{n}"), "name": "Read",
            "input": {"file_path": format!("/made/up/src/f{n}.rs")}});
        let message = serde_json::json!({"id": format!("msg_{n}"), "model": "claude-opus-5-5", "content": [block]});
        serde_json::json!({"type": "assistant", "message": message, "timestamp": "2026-11-13T09:00:01.000Z"})
            .to_string()
    }

    fn append(file: &Path, text: &str) {
        let mut log = std::fs::OpenOptions::new().append(true).open(file).unwrap();
        std::io::Write::write_all(&mut log, text.as_bytes()).unwrap();
    }

    fn calls(events: &[Event]) -> usize {
        events.iter().filter(|event| matches!(event, Event::ToolStart { .. })).count()
    }

    /// The owner's case: a watch that showed everything up to its opening then nothing more. It
    /// goes on as the file grows, a record written half then whole included, and a look that
    /// fails (the file briefly gone) is tried again, never the end of the watch.
    #[test]
    fn a_watch_follows_a_growing_file_through_half_written_lines_and_failed_looks() {
        let root = crate::scratch::Scratch::dir(&format!("ottospace-watch-grow-{}", std::process::id()));
        let (config, cwd) = (root.as_ref().join("claude"), root.as_ref().join("app"));
        std::fs::create_dir_all(&cwd).unwrap();
        let id = "55555555-5555-4555-8555-555555555555";
        let file = session_file(&config, &cwd, id);
        let reader = ottospace_sessions::claude::Claude::new(vec![config.clone()]);
        let mut follow = Follow::new(id.into(), cwd.to_string_lossy().into_owned());
        let (events, more) = follow.step(&reader).unwrap();
        let said = Event::UserText { text: Text::new("made-up prompt"), images: Vec::new() };
        // Its end reached at once: caught up, once.
        let first = matches!(&events[..], [Event::WatchFromStart, Event::Recorded { .. }, first, Event::CaughtUp] if *first == said);
        assert!(first && !more, "{events:?}");
        // Half a record: nothing yet. Its end: the call.
        let line = call(1);
        let (half, rest) = line.split_at(line.len() / 2);
        append(&file, half);
        assert_eq!(calls(&follow.step(&reader).unwrap().0), 0);
        append(&file, &format!("{rest}\n"));
        assert_eq!(calls(&follow.step(&reader).unwrap().0), 1);
        // Gone for a look: that look fails; back, the watch goes on where it was.
        let aside = file.with_extension("aside");
        std::fs::rename(&file, &aside).unwrap();
        assert!(follow.step(&reader).is_err());
        std::fs::rename(&aside, &file).unwrap();
        append(&file, &format!("{}\n", call(2)));
        let later = follow.step(&reader).unwrap().0;
        assert_eq!(calls(&later), 1, "only the new call");
        assert!(!later.contains(&Event::CaughtUp), "caught up once, not again: {later:?}");
        // A reply: its words, as a chat shows them.
        let message = serde_json::json!({"id": "msg_r", "content": [{"type": "text", "text": "made-up reply"}]});
        append(&file, &format!("{}\n", serde_json::json!({"type": "assistant", "message": message})));
        let reply = Event::Text { text: Text::new("made-up reply") };
        let events = follow.step(&reader).unwrap().0;
        assert_eq!(events.into_iter().filter(|e| matches!(e, Event::Text { .. })).collect::<Vec<_>>(), [reply]);
    }

    /// A first read that fails (its file moved since it was found) finds it again at the next
    /// look, and still starts the transcript over: nothing an earlier watch built is doubled.
    #[test]
    fn a_watch_whose_first_read_fails_finds_its_file_again_and_starts_over() {
        let root = crate::scratch::Scratch::dir(&format!("ottospace-watch-moved-{}", std::process::id()));
        let (config, cwd) = (root.as_ref().join("claude"), root.as_ref().join("app"));
        std::fs::create_dir_all(&cwd).unwrap();
        let id = "88888888-8888-4888-8888-888888888888";
        let file = session_file(&config, &cwd, id);
        let reader = ottospace_sessions::claude::Claude::new(vec![config.clone()]);
        let mut follow = Follow::new(id.into(), cwd.to_string_lossy().into_owned());
        let found =
            ottospace_sessions::SessionReader::sessions(&reader, std::slice::from_ref(&follow.cwd)).unwrap().remove(0);
        follow.session = Some(ottospace_sessions::SessionRef { path: file.with_extension("gone"), ..found });
        assert!(follow.step(&reader).is_err());
        let (events, _) = follow.step(&reader).unwrap();
        assert!(
            matches!(
                events[..],
                [Event::WatchFromStart, Event::Recorded { .. }, Event::UserText { .. }, Event::CaughtUp]
            ),
            "{events:?}"
        );
    }

    /// A large file (the owner's was 45 MB) is read whole in budget-sized looks, then followed.
    #[test]
    fn a_watch_reads_a_large_file_in_slices_then_follows_it() {
        let root = crate::scratch::Scratch::dir(&format!("ottospace-watch-large-{}", std::process::id()));
        let (config, cwd) = (root.as_ref().join("claude"), root.as_ref().join("app"));
        std::fs::create_dir_all(&cwd).unwrap();
        let id = "66666666-6666-4666-8666-666666666666";
        let file = session_file(&config, &cwd, id);
        // Calls padded by request logs (most of a real file's bytes): about 3 budgets in all.
        let log = format!(r#"{{"type":"api-request","pad":"{}"}}"#, "x".repeat(64 << 10));
        let mut text = String::new();
        let n = (3 * WATCH_BUDGET as usize) / log.len();
        for i in 0..n {
            text.push_str(&format!("{}\n{log}\n", call(i)));
        }
        append(&file, &text);
        let reader = ottospace_sessions::claude::Claude::new(vec![config.clone()]);
        let mut follow = Follow::new(id.into(), cwd.to_string_lossy().into_owned());
        let (mut seen, mut looks) = (0, 0);
        loop {
            let (events, more) = follow.step(&reader).unwrap();
            (seen, looks) = (seen + calls(&events), looks + 1);
            if !more {
                break;
            }
        }
        assert_eq!(seen, n);
        assert!(looks >= 3, "{looks} looks");
        append(&file, &format!("{}\n", call(n)));
        assert_eq!(calls(&follow.step(&reader).unwrap().0), 1);
    }
}

/// A brief's shelf as the state says it: its pieces by number and kind, never their words.
pub(crate) fn shelf_json(shelf: &ottospace_core::chat_page::BriefShelf) -> serde_json::Value {
    let tiles: Vec<_> = shelf
        .tiles
        .iter()
        .map(|t| serde_json::json!({ "n": t.n, "before": t.before, "kind": t.kind, "failing": t.failing }))
        .collect();
    serde_json::json!({ "tiles": tiles, "snippet": shelf.snippet.as_ref().map(|s| s.n), "stale": shelf.stale.len() })
}
