//! Shell half of the native conversation: runs Claude Code through `ottospace-agents`
//! (`claude -p`, stream-json in and out), turns its events into the core's (`AgentEvents`),
//! carries out sends, answers and interrupts, and places the page that draws them (`chat_page`) in
//! the drawer. The core decides; this translates. Everything the
//! model or a tool wrote is untrusted: drawn as text, never fetched, never run; a link opens
//! only on the user's click. See `docs/ai/agent-runners.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::{
    AnyElement, AnyView, Context, Div, ElementId, FontStyle, FontWeight, HighlightStyle, ImageSource, InteractiveText,
    KeyDownEvent, MouseButton, MouseDownEvent, SharedString, StrikethroughStyle, StyledText, UnderlineStyle, Window,
    div, img, prelude::*, px,
};
use ottospace_agents::driver::Driver;
use ottospace_agents::{Answer, Event as Said, Input, Process, Race, Ticket};
use ottospace_core::activity::Station;
use ottospace_core::agents::{self, Start};
use ottospace_core::chat_page::{Picture, captured, pictures};
use ottospace_core::links::Target;
use ottospace_core::model::chat::{self, CardId, Key};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::summary::{self, Row};
use ottospace_core::talk::Subject;
use ottospace_core::tasks::{Pasted, State, TaskId};
use ottospace_core::transcript::{By, Entry, Event, MAX_CARDS, Notice, Text, View, clean};
use ottospace_core::{Action, Origin, compose, theme, working};

use crate::highlight;
use crate::look::rgb;
use crate::markdown::{self, Align, Block, Callout, Span};
use crate::scrollbar::Fade;
use crate::text_runs::Runs;
use crate::workers::briefs::Given;
use crate::{Tooltip, Workspace};

/// Whose markdown is drawn, for its links and pictures: a conversation's (inside its task's
/// repository), or a file viewer's (inside the file's folder).
#[derive(Clone)]
pub(crate) enum Links {
    Chat(Subject),
    File { pane: ottospace_core::PaneId, dir: String },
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

/// What the drawer keeps of a conversation's look, not its state: the rows opened, the replies laid out.
#[derive(Default)]
pub struct Look {
    open: HashSet<u64>,
    /// Groups of calls the user opened, by their first row's id (`transcript::groups`).
    groups: HashSet<u64>,
    /// Each reply's blocks, by entry, with the revision they were made from (`Item::rev`) and the
    /// grammars' queries built by then (`syntax::built`): a fence's lexer colours, made again.
    parsed: HashMap<u64, ((u64, usize), Rc<Vec<Block>>)>,
    /// The machine's pieces kept here as `parsed` was made, by number.
    pieces: Vec<u32>,
    /// The user opened the ended agent's stderr (`Drawer::details`).
    details: bool,
    /// Its context dot's list is open: what ottospace added to the agent's run.
    pub(crate) context: bool,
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

/// Why a client's Copy in a conversation puts nothing on the clipboard.
const USERS_COPY: &str = "only the user copies from a conversation";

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

/// The question itself, in plain words, as the card shows it in bold.
pub(crate) fn asked(text: &str) -> String {
    let question = match question_blocks(text).1 {
        Some(asked) => markdown::plain(std::slice::from_ref(&asked)),
        None => text.to_string(),
    };
    ottospace_core::transcript::clean(&question)
}

/// The card of a message between agents, or of a proposed setting: a robot in its sender's colour,
/// as a call is led by its icon; who, its status, what it answers, then `words`. A child goes under them.
fn message_card(
    colour: theme::Token,
    who: String,
    status: Option<&'static str>,
    reply: Option<String>,
    words: impl IntoElement,
) -> Div {
    let muted = |text: String| div().text_xs().text_color(rgb(theme::MUTED)).child(text);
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
                .children(status.map(|status| muted(status.into()).flex_none())),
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
        What::Peer { name, text, msg } => {
            vec![Event::Peer { name: name.clone(), text: text.clone(), msg: msg.clone() }]
        }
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
        What::Cwd { .. } | What::Prs { .. } => Vec::new(),
    };
    // Each record is timed by its own time, not by when the file was read (0: it has no time): a
    // prompt timed at the read made a month-old session's hover say 620h.
    let recorded = (!said.is_empty()).then_some(Event::Recorded { at: event.at });
    recorded.into_iter().chain(said).collect()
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

/// Why a reviewer does not start.
const NO_READER: &str = "this agent can't be held to reading only";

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
        let server = pass.as_ref().and_then(|pass| crate::talk::mcp_server(pass, self.model.bug_repo.clone()));
        // The box's images, with the first message of a new session.
        let images = match start {
            Start::New(launch) => self.images_of(&launch.images),
            Start::Resume { .. } => Vec::new(),
        };
        // A factory's reviewer changes nothing, gone on with too.
        let reads = subject.task().is_some_and(|id| self.model.task_reads(id));
        let (runner, begin, session, model, prompt, added) = match start {
            Start::New(launch) => {
                let id = crate::talk::new_uuid().ok_or("no random bytes for a session id")?;
                let model = launch.model.clone();
                let prompt = agents::prompt(&launch.title, launch.body.as_deref(), brief, &launch.skills);
                let told = launch.instructions.as_deref();
                let mut added = match reads {
                    true => agents::reader_args(launch.runner, server.as_ref(), told).ok_or(NO_READER)?,
                    false => agents::run_args(launch.runner, server.as_ref(), told),
                };
                added.extend(launch.mode_args().into_iter().filter(|_| !reads));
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
                let mut added = match reads {
                    true => agents::reader_args(*runner, server.as_ref(), told.as_deref()).ok_or(NO_READER)?,
                    false => crate::talk::resumed(subject.task().is_some(), told.as_deref(), *runner, server.as_ref()),
                };
                added.extend(start.effort_args());
                added.extend(start.mode_args().into_iter().filter(|_| !reads));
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
        if reads {
            let dir = dir.ok_or("a review has no worktree")?;
            crate::child::git_only_reads(&mut command, std::path::Path::new(dir))?;
        }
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
        brief: Option<&str>,
    ) -> Result<Option<String>, String> {
        let Start::New(launch) = start else { return Err("a worker's session goes on only while it runs".into()) };
        let task_id = subject.task().ok_or("a worker runs tasks only")?;
        // A moved task's agent has them told already: its kept job says so after a quit. Still being written: they
        // join its job then (`captures_kept`).
        let kept = self.model.tasks.get(task_id).and_then(|task| task.job.as_ref());
        let resumed = kept.is_some_and(|j| j.resumes() && j.worker == worker && j.work.is_some());
        let moved = resumed || self.model.work_of(task_id).is_some();
        let brief = brief.filter(|_| !moved && !self.workers.jobs.waits(task_id));
        let mut given = brief.map(|_| self.given_of(task_id, launch.images.len())).unwrap_or_default();
        let w = self.model.workers.iter().find(|w| w.id == worker).ok_or("its worker is not paired")?;
        let task = self.model.tasks.get(task_id).ok_or("a worker runs tasks only")?;
        // Its kept job (after a quit) goes on under its own id: the worker's journal runs it once.
        let moved = self.model.work_of(task_id);
        let kept = task.job.clone().filter(|j| moved.is_none() && j.resumes() && j.worker == worker);
        let fresh = kept.is_none();
        let mut left = Vec::new();
        let record = match kept {
            // Kept with no brief (a quit while its captures were written, or an older build): told now if its worker
            // cannot have it, else its pictures would go unnamed.
            Some(mut record) if !record.prompt.contains(agents::BRIEF_BELOW) => {
                match record.stage {
                    ottospace_core::workers::JobState::Unsent => record.prompt += &given.text,
                    // Its prompt is sent again as it was, so without them.
                    _ => {
                        if !std::mem::take(&mut given.images).is_empty() {
                            left.push("its captures (an older Taloplex sent it)".into());
                        }
                    }
                }
                record
            }
            Some(record) => record,
            None => {
                // The worker grants a folder by its repository's name: the alias its routing checked.
                let alias = task.alias.clone().ok_or("a worker needs its repository")?;
                let pages = skill_pages(launch.runner, &launch.skills, task.repo.as_deref());
                let told = ottospace_core::workers::tell(launch.instructions.as_deref(), pages);
                left = told.left;
                ottospace_core::workers::Job {
                    // A moved task's work is there under its job's id.
                    id: match moved {
                        Some(moved) => moved.job.clone(),
                        None => crate::talk::new_uuid().ok_or("no random bytes for a job id")?,
                    },
                    worker,
                    runner: launch.runner.spec().terminal.program.into(),
                    model: launch.model.clone(),
                    // A moved one's work brings its own; the home folder is no repository.
                    own: (moved.is_none() && alias != ottospace_core::workers::HOME_ALIAS)
                        .then(|| launch.title.clone()),
                    alias,
                    prompt: agents::prompt(&launch.title, launch.body.as_deref(), None, &[]) + &given.text,
                    policy_rev: w.policy_rev,
                    effort: launch.effort.clone(),
                    told: told.text,
                    work: moved.map(|m| m.work.clone()),
                    access: task.access,
                    branch: None,
                    stage: ottospace_core::workers::JobState::Unsent,
                    stopped: false,
                }
            }
        };
        let job = ottospace_link::msg::JobId(record.id.clone());
        let unsent = record.stage == ottospace_core::workers::JobState::Unsent;
        left.extend(given.left.into_iter().filter(|_| unsent));
        let (name, up) = (w.name.clone(), w.link == ottospace_core::workers::Link::Up);
        // As the brief names them: its own first.
        let images = [given.images, self.images_of(&launch.images)].concat();
        let remote = self.workers.jobs.start(worker, task_id, record);
        self.workers.jobs.picture(&job, &images);
        // What a worker's `Start` cannot carry is said, never dropped unseen.
        if !left.is_empty() {
            self.workers.jobs.note(&job, &format!("Not sent to the worker: {}.", left.join("; ")));
        }
        if let Some(access) = task.access.filter(|_| fresh) {
            self.workers.jobs.note(&job, &format!("For this task alone, on {name}: {}.", access.label()));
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

    /// Task `id`'s captures for a machine, beside `pasted` images.
    fn given_of(&mut self, id: TaskId, pasted: usize) -> Given {
        self.brief_of(id).map_or_else(Given::gone, |shown| Given::of(shown, pasted))
    }

    /// Task `id`'s captures are written: a job of its that waited for them has them, and may start.
    pub(crate) fn captures_kept(&mut self, id: TaskId) {
        let pasted = self.model.tasks.get(id).map(|task| task.images.clone()).unwrap_or_default();
        if self.workers.jobs.unsent(id) {
            let given = self.given_of(id, pasted.len());
            let images = [given.images, self.images_of(&pasted)].concat();
            self.workers.jobs.captured(id, &given.text, &images, &given.left);
        }
        self.workers.jobs.wait(id, false);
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
            NativeInput::SetPermission(mode) => Input::SetPermission { mode },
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
            if let Some((ticket, _, _)) = native.decision.take_if(|(_, _, client)| crate::program_edit::hung_up(client))
            {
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
                    Said::Unknown { ref kind } => log_unknown(&task, kind),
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
        let mut pictured: Vec<(String, Picture)> = Vec::new();
        let shared = crate::config::shared_dir().map(|dir| dir.to_string_lossy().into_owned());
        let mut recoloured = false;
        // The pictures of `t`'s messages, to read.
        let mut picture = |subject: &Subject, t: &ottospace_core::transcript::Transcript| {
            let captured = captured(&self.model, subject, t);
            let shown = t.items().flat_map(|item| pictures(item, captured.as_ref()));
            pictured.extend(shown.filter_map(|picture| Some((message_image(&picture)?, picture))));
        };
        // A kept Terminal-view conversation's page draws its session's file, not its chat.
        for (subject, ..) in self.model.talks_kept_read() {
            self.model.kept_transcript(&subject).into_iter().for_each(|t| picture(&subject, t));
        }
        let subjects: Vec<Subject> = self.drawer.looks.keys().cloned().collect();
        for subject in subjects.iter().chain(&self.model.talk_lane()) {
            let Some(chat) = self.model.chat(subject) else { continue };
            let repo = self.repo_of(subject);
            let task = subject.task();
            let kept = |p: &ottospace_core::evidence::Proof| p.there.is_some().then_some(p.n);
            let pieces: Vec<u32> =
                task.into_iter().flat_map(|id| self.model.evidence.of(id)).filter_map(kept).collect();
            let evidence = task.and_then(evidence_of);
            let look = self.drawer.looks.entry(subject.clone()).or_default();
            let ids: HashSet<u64> = chat.transcript.items().map(|item| item.id).collect();
            look.parsed.retain(|id, _| ids.contains(id));
            // A piece may be kept, or let go, after the reply that names it was read.
            let changed = look.pieces != pieces;
            look.pieces = pieces;
            picture(subject, &chat.transcript);
            for item in chat.transcript.items() {
                let Entry::Assistant { text, streaming } = &item.entry else { continue };
                // By its revision: a reply replaced in place (a watched file read anew) is parsed again.
                let made = (item.rev, crate::syntax::built());
                let away = task.zip(item.there);
                let again = changed && away.is_some() && text.text().contains("![");
                if !again && look.parsed.get(&item.id).is_some_and(|(was, _)| *was == made) {
                    continue;
                }
                recoloured |= look.parsed.get(&item.id).is_some_and(|((rev, _), _)| *rev == item.rev);
                let text = ottospace_core::chat_page::settled(text.text(), *streaming);
                let blocks = match away {
                    Some((task, newest)) => markdown::parse_away(text, repo.as_deref(), &|raw| {
                        let n = self.model.evidence.called(task, raw, newest)?.n;
                        Some(crate::evidence::kept_copy(&self.model, task, n)?.to_string_lossy().into_owned())
                    }),
                    None => markdown::parse_reply(text, repo.as_deref(), shared.as_deref()),
                };
                let root = if away.is_some() { &evidence } else { &repo };
                images(&blocks, &mut |path| wanted.push((path.to_string(), root.clone())));
                look.parsed.insert(item.id, (made, Rc::new(blocks)));
            }
        }
        for (path, repo) in wanted {
            self.drawer.thumbs.entry(path.clone()).or_insert_with(|| read_thumb(path, repo));
        }
        // Read message images no transcript on show (nor Quick Look) holds are let go.
        let dirs = [crate::config::images_dir(), crate::config::materials_dir()];
        let look = self.model.quick_look.as_ref().map_or(&[][..], |look| &look.pictures[..]);
        // A machine's piece let go: its picture too.
        let evidence = crate::config::evidence_dir();
        let gone = |path: &String| {
            evidence.as_ref().is_some_and(|dir| Path::new(path).starts_with(dir))
                && !crate::evidence::keeps(&self.model, path)
        };
        let kept = |path: &String| {
            if gone(path) {
                return look.contains(path);
            }
            !dirs.iter().flatten().any(|dir| Path::new(path).starts_with(dir))
                || pictured.iter().any(|(p, _)| p == path)
                || look.contains(path)
        };
        self.drawer.thumbs.retain(|path, _| kept(path));
        self.drawer.page_thumbs.retain(|path, _| kept(path));
        for (path, image) in pictured {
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

    /// The page painted `card`, and shows: the one gate a key, a label and a client's test pass. Not one
    /// that came since its last paint (as ⌃G's editor closed over it), nor another run's of the same ticket,
    /// nor one opened whole (`s`) and painted only cut.
    pub(crate) fn card_drawn(&self, card: &CardId) -> bool {
        let footed = self.model.talk_lane().is_some_and(|lane| self.chat_page_footed(&lane));
        let look = self.model.chat(&card.of).and_then(|chat| chat.card_look());
        footed && look.is_some_and(|look| look.0 == *card && self.drawer.page.borrow().drawn_card() == Some(&look))
    }

    /// The user's press in the shown conversation's page was on `card` as they saw it: drawn, and as it
    /// looks now, in the app's frame when it went down. Painted since is not enough.
    pub(crate) fn card_pressed(&self, card: &CardId) -> bool {
        let look = self.model.chat(&card.of).and_then(|chat| chat.card_look()).filter(|look| look.0 == *card);
        look.is_some_and(|look| self.drawer.page.borrow().pressed_on(&look))
    }

    /// The card on show the user saw: what a control's label or a client's test presses.
    pub(crate) fn drawn_card(&self) -> Option<CardId> {
        self.model.shown_chat()?.card_shown().filter(|card| self.card_drawn(card))
    }

    /// A key while a native conversation has the keyboard. Only the user's: a client's key
    /// reaches nothing here, as in the terminal.
    pub(crate) fn chat_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(chat) = self.model.shown_draft_chat() else { return };
        let (key, mods) = (&event.keystroke.key, crate::mods(event.keystroke.modifiers));
        // ↵ held on a question card: one answer, not the next tab's and Send's too.
        // Nor, on the `@` dropdown or the tag it just finished, the send of a tag alone.
        if event.is_held && key == "enter" && (chat.form().is_some() || self.model.mention_holds()) {
            return cx.stop_propagation();
        }
        let held = event.is_held || ottospace_mac::window::key_repeating();
        // Esc held: one press. Its repeat would back out of a sub-agent, then stop the turn.
        if key == "escape" && held {
            return cx.stop_propagation();
        }
        // Text selected in the transcript: Esc clears it, before it stops a turn.
        if self.chat_page_key(key, mods) {
            return cx.stop_propagation();
        }
        // A shown suggestion's ⇥ or ⌥1–3 first (`suggestion_key`); else the key's own.
        // ↑ edits the last queued only where the page draws the composer (`queue_key`).
        let lane = self.model.talk_lane();
        let footed = lane.as_ref().is_some_and(|lane| self.chat_page_footed(lane));
        let drawn = lane.as_ref().is_some_and(|lane| self.chat_page_draws(lane));
        let queued = || self.model.queue_key(key, mods).filter(|_| footed);
        // The `@` dropdown's ↑ ↓ ↵ ⇥ Esc before all (`mention.rs`).
        let suggested = || self.model.suggestion_key(key, mods).filter(|_| drawn);
        let what = self.model.mention_key(key, mods).filter(|_| drawn).or_else(suggested).or_else(queued);
        let what = what.map_or_else(|| chat.key(key, mods), Key::Act);
        // A feature that is off has no key: ⌘⇧K goes on to its binding without `side_questions`.
        let what = match what {
            Key::Act(action) if self.model.disabled(&action).is_some() => Key::Pass,
            // Held: one answer, never the next card's too. The question's cursor and tabs go on.
            Key::Act(action) if action.card().is_some() && !action.repeats() && held => Key::Swallow,
            // A card not drawn takes no answer: nobody saw what it asks. Esc still leaves, or stops the turn.
            Key::Act(action) if action.card().is_some_and(|card| !self.card_drawn(card)) => {
                if key == "escape" {
                    Key::Act(Action::TalkEscape)
                } else {
                    Key::Swallow
                }
            }
            // Nor is a draft with no page to show it written (`draft_unseen`); btw's column is drawn natively.
            Key::Newline | Key::Field if !drawn && !self.model.btw_typing() => Key::Swallow,
            what => what,
        };
        // Timed from here to its echo drawn (`chat_page::Sent::echoes`).
        self.drawer.page.borrow_mut().keyed(std::time::Instant::now());
        crate::chat_trace::mark("key", || serde_json::json!({}));
        match what {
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

    /// The user's `action` would write or send the shown conversation's draft, or the new-task box's line,
    /// while nothing draws it (its page stopped, or no Chromium), by any way in: ⌘V, ⌘↵, dictation, a menu.
    pub(crate) fn draft_unseen(&self, action: &Action) -> bool {
        let writes = match action {
            Action::FieldEdit { .. } | Action::ImagePaste { .. } | Action::EditorOpen => true,
            // One on already may stop.
            Action::DictateKey { down: true, .. } | Action::DictateToggle { .. } => self.model.dictation.is_none(),
            _ => false,
        };
        let field = self.model.field().map(|(of, _)| of).filter(|_| writes);
        // The city's card's words: once its page painted it.
        if field == Some("card") && !self.city_card_drawn() {
            return true;
        }
        if self.box_unseen(action) || (field == Some("compose") && self.box_page_off()) {
            return true;
        }
        let drafts = match action {
            Action::TalkSend | Action::TalkSendNow | Action::TalkMention { .. } => true,
            Action::Brief { does: ottospace_core::summary::Act::Take(_), .. } => true,
            _ => field == Some("talk"),
        };
        drafts
            && self.model.shown_draft_chat().is_some()
            && !self.model.talk_lane().is_some_and(|lane| self.chat_page_draws(&lane))
    }

    /// The file call `id` read or wrote, opened beside: any folder, as the call named it. By its click or
    /// sneak label, the user's alone (`CallGo`). HTML as its source: a page the agent only read (a download)
    /// runs nothing.
    pub(crate) fn open_call_file(&mut self, subject: &Subject, id: u64, window: &Window, cx: &mut Context<Self>) {
        use ottospace_core::model::call_rows::{Go, Opened};
        // A worker's file is not this Mac's.
        if self.model.on_worker(subject) {
            return;
        }
        let repo = self.repo_of(subject);
        let path = self.model.kept_transcript(subject).and_then(|transcript| {
            let item = transcript.items().find(|item| item.id == id)?;
            let Entry::Tool { gist: Some(gist), .. } = &item.entry else { return None };
            gist.file(repo.as_deref()).map(str::to_string)
        });
        if let Some(path) = path {
            self.go_to(Go::Pane(Opened::File { path, page: false }), window, cx);
        }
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
                // A machine's page without Chromium: its source.
                if let Target::Page(path) = target
                    && ottospace_core::model::web::sealed(path)
                    && !self.web.running()
                {
                    let open = Action::OpenFile {
                        path: path.clone(),
                        axis: ottospace_core::Axis::Right,
                        beside: pane,
                        reuse: false,
                        at: None,
                        owner: None,
                        tab: false,
                    };
                    drop(self.dispatch(open, Origin::User, window, cx));
                    return;
                }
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

    pub(crate) fn toggle_context(&mut self, subject: &Subject, cx: &mut Context<Self>) {
        let look = self.drawer.looks.entry(subject.clone()).or_default();
        look.context = !look.context;
        cx.notify();
    }

    /// A dot before the first message for what ottospace added to the agent's run beside the
    /// user's words (`agents::Added`); a click lists it, at most `room` points tall. Nothing of the list is
    /// built while shut.
    pub(crate) fn context_dot(
        &self,
        subject: &Subject,
        key: &str,
        added: &agents::Added,
        room: f32,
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
            .child(format!("Taloplex context · {count}"))
            .child(self.controls.mark(control))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("What Taloplex added for the agent".into()))))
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
            let context = (!added.context.is_empty()).then(|| {
                let said = |(name, gave): &(String, bool)| {
                    if *gave { name.clone() } else { format!("{name} (nothing given)") }
                };
                let all: Vec<String> = added.context.iter().map(said).collect();
                crate::ui::dialog::row("Tags", small(format!("what config.ts gave of {}", all.join(", "))))
            });
            let routine = added
                .authoring
                .then(|| crate::ui::dialog::row("Routine", small("how to write one, in its instructions".into())));
            // Past its room it scrolls: it never covers the message box.
            let rows = div().id("chat-context-rows").max_h(px(room.clamp(0., 240.))).overflow_y_scroll();
            let rows =
                rows.flex().flex_col().gap_1().pl_3().child(sent).children(context).children(guidance).children(tools);
            let rows = rows.children(brief).children(skills).children(folder).children(routine);
            let id = format!("chat-context-list:{key}");
            // Marked only in a test run: a mark is a sneak target, and the list does nothing.
            let test_run = std::env::var_os("OTTOSPACE_E2E").is_some();
            let list = div().relative().child(self.bars.area(&id, rows, theme::BACKGROUND));
            list.when(test_run, |d| d.child(self.controls.mark(id)))
        });
        // The dot as wide as its words: the strip beside it opens nothing.
        let dot = div().flex().child(dot);
        div().w_full().min_w_0().flex().flex_col().gap_1().child(dot).children(list).into_any_element()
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
        if ottospace_core::model::lanes::is_board(id) {
            return self.toggle_row(subject, id, cx);
        }
        // A kept Terminal-view one's: the transcript its page draws (`kept_transcript`).
        let Some(transcript) = self.model.kept_transcript(subject) else { return };
        // What the runner did: no item's, a row by itself.
        if transcript.did().iter().any(|did| did.id == id) {
            return self.toggle_row(subject, id, cx);
        }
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

    /// The conversation: its page; where none draws it (stopped, or no Chromium), why.
    pub(crate) fn chat_body(&self, subject: &Subject, cx: &mut Context<Self>) -> AnyElement {
        let Some(chat) = self.model.chat(subject) else {
            let dock = self.asks_dock(subject, cx);
            return div().flex_1().min_h_0().flex().flex_col().justify_end().children(dock).into_any_element();
        };
        let t = &chat.transcript;
        let key = crate::talk::key(subject);
        // A done task's look has its Resume before its file is read, too.
        let looked = self.model.looked_task(subject).is_some();
        let watching =
            |cx: &mut Context<Self>| (looked || t.watched && !t.live).then(|| self.watch_banner(subject, cx));
        // Nothing to draw it in: why, in its place. Its agent runs on, and a request waits (`chat_key`).
        let held = self.chat_page_held().as_ref() == Some(subject);
        let notice = match (self.page_stop_at(None).filter(|_| held), self.web.off()) {
            (Some(stop), _) => Some(self.page_stop_body(None, Some(subject), stop, cx)),
            (_, Some((why, again))) => Some(self.chromium_off_body(subject, why, again, cx)),
            _ => None,
        };
        if let Some(notice) = notice {
            // What is native goes on beside it: Take over, the rows that ask, an ended agent's details.
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .children(watching(cx))
                .child(div().flex_1().min_h_0().child(notice))
                .children(self.asks_dock(subject, cx))
                .children(self.chat_ended(subject, chat, cx))
                .into_any_element();
        }
        // The page draws the whole of it, the composer too; native stay the context dot (with the
        // page's header it is over the page: `chat_page_body`), the watch banner and an ended agent's
        // details. Until the page is laid out it takes the keys all the same, under its cover.
        if self.chat_page_draws(subject) {
            let page = self.chat_page_body(subject, cx).unwrap_or_else(|| {
                let input = self.page_input("talk", None, None, false, cx);
                div().relative().flex_1().min_h_0().child(input).into_any_element()
            });
            let watching = watching(cx);
            let drilled = chat.drilled().is_some() || self.chat_page_heads(subject);
            let context = chat
                .added
                .as_ref()
                .filter(|_| !drilled)
                .map(|added| self.context_dot(subject, &key, added, f32::MAX, cx));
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
        // Chromium still starts.
        div().flex_1().into_any_element()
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
    pub(crate) fn watch_banner(&self, subject: &Subject, cx: &mut Context<Self>) -> Div {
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
        // A done task's: the task is taken up again from here.
        if let Some(id) = self.model.looked_task(subject) {
            let resume = self.talk_button("chat-task-resume", "Resume", "Take the task up again: its agent goes on");
            let resume = resume.on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::TalkStart, this.input, window, cx);
            }));
            let state = self.model.tasks.get(id).map(|task| task.state);
            let done = if state == Some(State::Done) { "done" } else { "dismissed" };
            let line = format!("Read-only: this task is {done}.");
            let line = div().w_full().flex().items_center().gap_2().child(div().flex_1().min_w_0().child(line));
            let usage = self.history_usage_strip(subject);
            return banner.flex_col().items_start().gap_1().child(line.child(resume)).children(usage);
        }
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
                "Read-only: an earlier Taloplex left its agent running. Take over stops it and goes on here.",
                "Stop the agent an earlier Taloplex left running, and go on with it here",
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
                ("Not updating".into(), "Taloplex cannot read this session's file now: what shows is as last read")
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
                    ("Copy", "Copy the code"),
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
                let code = coloured(shown, marks);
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
                    Callout::Tip => ("Tip", theme::DONE),
                    Callout::Important => ("Important", theme::VISUAL),
                    Callout::Warning => ("Warning", theme::WARNING),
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
            // Cleaned, each span on its own.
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
        let text = SharedString::from(text);
        let styled = StyledText::new(text.clone());
        let family = (!mono.is_empty()).then(|| (crate::terminal::font_family(), mono));
        let host = div();
        if links.is_empty() {
            let runs = Runs::new(styled, text, styles, family, |styled| styled.into_any_element());
            return host.child(runs).into_any_element();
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
        host.child(Runs::new(styled, text, styles, family, wrap)).into_any_element()
    }

    /// Copies what a model or a tool wrote, as every copy goes (`copy_text`): the user's act
    /// only. The state reply's `copied` shows only a test run's stand-in clipboard.
    pub(crate) fn copy_untrusted(&mut self, text: String, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            self.error = Some(USERS_COPY.into());
            return cx.notify();
        }
        self.copy_text(text, None, ottospace_core::clip::Verb::Copied, cx);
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
                message_card(row.colour, row.who, Some(row.status), row.reply, words)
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

    /// Where row `id` leads, as the user's click. False: nowhere.
    pub(crate) fn call_go(&mut self, subject: &Subject, id: u64, window: &Window, cx: &mut Context<Self>) -> bool {
        use ottospace_core::model::call_rows::{Go, Opened, go};
        let item = self.model.kept_transcript(subject).and_then(|t| t.items().find(|item| item.id == id));
        // A message between agents: its other end. A call that leads nowhere now (its task
        // dismissed) is an ordinary one.
        let to = item.and_then(|item| {
            let call = || self.model.call_link(subject, item, None).and_then(|_| go(item));
            self.model.message_go(subject, item).or_else(call)
        });
        let Some(mut go) = to else { return false };
        // A client's is refused below, before any file is read.
        let known = |runner: &str, id: &str| self.model.session_task(runner, id).is_some();
        if self.input == Origin::User
            && (matches!(go, Go::Sender { .. })
                || matches!(&go, Go::Session { runner, id, found: None } if !known(runner, id)))
        {
            self.seek_session(go);
            return true;
        }
        if let Go::Pane(Opened::File { path, page }) = &mut go {
            *page = self.draws_as_page(path);
        }
        self.go_to(go, window, cx);
        true
    }

    /// `go`, as the user's click: its pane focused, else opened beside.
    fn go_to(&mut self, go: ottospace_core::model::call_rows::Go, window: &Window, cx: &mut Context<Self>) {
        use ottospace_core::model::call_rows::{Go, Opened};
        // No pane left on it: the file is read again.
        if let Go::Pane(opened) = &go
            && self.model.opened_pane(opened).is_none()
            && let Opened::File { path, .. } = opened
        {
            // Gone since: said, not an empty viewer.
            if let Some(why) = crate::viewer::open_refusal(path) {
                self.error = Some(why.into());
                return cx.notify();
            }
        }
        self.dispatch(Action::CallGo { go }, self.input, window, cx);
        cx.notify();
    }

    /// Whether the file at `path` opens as a web page: HTML, while Chromium runs, a file it
    /// reads (plain, no symlink, at most `MAX_PAGE`) and a path an address takes (`/a\b.html`: none).
    pub(crate) fn draws_as_page(&self, path: &str) -> bool {
        ottospace_core::viewer::lang_of(path) == Some(ottospace_core::viewer::Lang::Html)
            && self.web.running()
            && ottospace_core::model::web::address(path).is_some()
            && crate::collect::read_plain(std::path::Path::new(path), crate::web::MAX_PAGE).is_some()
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
    /// turn's), whether it sweeps, and its machine's link while it is down (`away`). Null with no turn.
    fn working_snapshot(&self, subject: &Subject, chat: &chat::Chat) -> serde_json::Value {
        let Some(turn) = chat.transcript.turn.as_ref() else { return serde_json::Value::Null };
        let verb = working::waits_on(turn.tool.as_deref())
            .is_none()
            .then(|| working::verb(turn.since, crate::now_ms(), crate::dial::calm()));
        let away = self.model.away_worker(subject).map(|worker| worker.state_text(crate::now_ms()));
        serde_json::json!({ "verb": verb, "shimmer": !self.working_still(subject), "tokens": turn.tokens, "away": away })
    }

    /// A working line drawn still: Reduce Motion, or something waits on the user (`working_sweeps`).
    pub(crate) fn working_still(&self, subject: &Subject) -> bool {
        crate::dial::calm() || !self.model.working_sweeps(subject)
    }

    /// What the composer says now: its placeholder, what its keys do, and whether the placeholder is
    /// the brief's suggested reply (ghost text).
    pub(crate) fn composer_words(
        &self,
        subject: &Subject,
        chat: &chat::Chat,
    ) -> (gpui::SharedString, &'static str, bool) {
        let card = !chat.transcript.cards.is_empty();
        let ending = self.model.is_ending(subject);
        let editing = self.model.edits(subject);
        // Nothing written: ⌘↵ is Done's, and sends nothing.
        let done_key = subject.task().is_some_and(|id| self.model.key_finishes(id));
        // Only what is not how every text box works: the card's buttons show their own keys.
        let (placeholder, hint): (&'static str, &'static str) = match () {
            _ if editing => ("", "⌃G back to the editor"),
            // ↵ meanwhile: sent once the session is gone on with, after the process is gone.
            _ if ending => ("Stopping…", ""),
            _ if card && chat.deny => ("Why deny it?", "↵ denies with this message · esc back to the request"),
            _ if card => ("", ""),
            // Its machine away: ↵ still queues for the turn's end, ⌘↵ waits for the link alone.
            _ if chat.transcript.live && self.model.away_worker(subject).is_some() => {
                match chat.transcript.turn.is_some() {
                    true => ("Write the next message", "↵ queues · ⌘↵ goes once its machine reconnects"),
                    false => ("Message", "its machine is offline"),
                }
            }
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
            // As many tasks run as may: its turn comes by priority.
            _ if self.model.reply_waits(subject) && done_key => ("Message", "↵ waits for room"),
            _ if self.model.reply_waits(subject) => ("Message", "↵ waits for room · ⌘↵ sends now"),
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
            Some(summary::Suggestion::Reply(text)) if self.model.reply_waits(subject) => {
                let hint = match done_key {
                    true => "⇥ takes the suggestion · ↵ waits for room",
                    false => "⇥ takes the suggestion · ↵ waits for room · ⌘↵ sends now",
                };
                (text.to_string().into(), hint, true)
            }
            Some(summary::Suggestion::Reply(text)) => (text.to_string().into(), "⇥ takes the suggestion", true),
            Some(summary::Suggestion::Choices(..)) if hint.is_empty() => {
                (placeholder.into(), "⌥1–3 take a choice", false)
            }
            _ => (placeholder.into(), hint, false),
        }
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
            let captured = captured(&self.model, &subject, &chat.transcript);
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
                    let images = pictures(item, captured.as_ref());
                    if test_run && (matches!(item.entry, Entry::User { .. }) || !images.is_empty()) {
                        entry["images"] = images.len().into();
                        entry["images_read"] = self.message_shown(&images, 0).0.len().into();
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
                    // Its queue waits for room (`max_running_tasks`).
                    "lined": chat.lined,
                    // The user's editor has its draft (⌃G).
                    "editing": self.model.edits(&subject),
                    "deny": chat.deny,
                    // That the ended agent left details, and whether they show: never what they say.
                    "details": self.drawer.details.contains_key(&subject),
                    "details_open": look.is_some_and(|look| look.details),
                    "dial": self.dial_snapshot(&subject),
                    "working": self.working_snapshot(&subject, chat),
                    // The summary row (`task_summaries`): pending, ready or failed, its links' kinds.
                    "summary": self.summary_snapshot(&subject),
                    // The handoff card: whose, how many it replaced, open; never its words.
                    "handoff": subject.task().and_then(|id| Some((id, self.model.tasks.get(id)?.handoff.as_ref()?)))
                        .map(|(id, h)| serde_json::json!({ "runner": h.runner, "replaced": h.replaced, "open": self.model.handoffs_open.contains(&id),
                            "next": self.model.handoff_next(id).map(|runner| runner.spec().display) })),
                    "btw": crate::btw::snapshot(&self.model, &subject),
                    // What ottospace added to the run, by kind and count: never its words or paths.
                    // The first message's tags drawn as pills: a count, never the words.
                    "asked_tags": chat.asked.as_ref().map_or(0, |(_, parts)| {
                        parts.iter().filter(|part| matches!(part, compose::Part::Tag { .. })).count()
                    }),
                    "context": chat.added.as_ref().map(|added| serde_json::json!({
                        "items": added.count(), "via": added.via, "tools": added.tools.len(),
                        "briefed": added.briefed, "folder": added.folder.is_some(),
                        "tags": added.context.iter().map(|(_, gave)| gave).collect::<Vec<_>>(),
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
    SetPermission(agents::Permission),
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
        Said::Wakes { slot, at, reason } => Event::Wakes { slot, at, reason: text(&reason) },
        Said::WakeOver { slot } => Event::WakeOver { slot },
        Said::Note { text: t } => Event::Note { text: text(&t) },
        Said::Peer { name, text: t, msg } => Event::Peer { name: text(&name), text: text(&t), msg },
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
        Said::Unknown { kind } if ottospace_agents::is_quiet(&kind) => {
            return ottospace_agents::activity(&kind).map(|what| Event::Did { what: what.into() });
        }
        Said::Unknown { kind } => Event::Unknown { kind },
        Said::Started { .. } | Said::Permission { .. } | Said::PermissionClosed { .. } | Said::Race(_) => return None,
        // A worker's alone: no session here is given those tools.
        Said::Attach { .. } | Said::Query { .. } | Said::Apps { .. } => return None,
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

/// Logs a line that is no row of its own (`quiet_output`), or that no rule reads (`unknown_output`),
/// for the owner to teach the app its kind: by its kind alone, at that
/// kind's 1st, 2nd, 4th, 8th.. time, so one that comes every 30 s does not fill the log.
fn log_unknown(subject: &Subject, kind: &str) {
    static SEEN: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());
    let n = crate::event_log::nth(&mut SEEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), kind);
    if let Some(n) = n {
        let mut fields = ottospace_core::drafts::whom(subject);
        (fields["kind"], fields["n"]) = (kind.into(), n.into());
        // One known and quiet is no warning.
        let quiet = ottospace_agents::is_quiet(kind);
        if !quiet {
            fields["level"] = "WARN".into();
        }
        crate::event_log::event(if quiet { "quiet_output" } else { "unknown_output" }, fields);
    }
}

/// The file of a pasted image in `dir`, checked again here: its name is one component ottospace
/// makes (`Pasted::new`), the path's folder is `dir` itself, and it is a regular file there, not a
/// symlink (never followed, to read or to remove). `None`: none such.
pub(crate) fn image_file(dir: &Path, image: &ottospace_core::tasks::Pasted) -> Option<std::path::PathBuf> {
    let image = ottospace_core::tasks::Pasted::new(image.id(), image.kind())?;
    plain_file(dir, &image.file())
}

/// `name` in `dir`: a regular file in a folder, neither a symlink.
pub(crate) fn plain_file(dir: &Path, name: &str) -> Option<std::path::PathBuf> {
    // The folder itself a folder, not a symlink to one elsewhere.
    if !std::fs::symlink_metadata(dir).ok()?.file_type().is_dir() {
        return None;
    }
    let path = dir.join(name);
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

/// The folder of `task`'s kept evidence.
fn evidence_of(task: ottospace_core::tasks::TaskId) -> Option<String> {
    Some(crate::config::evidence_dir()?.join(task.to_string()).to_string_lossy().into_owned())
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
pub(crate) fn message_image(picture: &Picture) -> Option<String> {
    let path = match picture {
        Picture::Pasted(image) => crate::config::images_dir()?.join(image.file()),
        Picture::Captured { dir, n } => crate::config::materials_dir()?.join(dir).join(format!("{n}.annotated.png")),
    };
    Some(path.to_string_lossy().into_owned())
}

/// The file `picture` is read from, checked: a pasted image as a send reads it (`image_file`); a
/// capture with its marks, `<n>.annotated.png` or a bug report's, a regular file in a folder, no link.
fn message_file(picture: &Picture) -> Option<std::path::PathBuf> {
    match picture {
        Picture::Pasted(image) => image_file(&crate::config::images_dir()?, image),
        Picture::Captured { dir, n } => {
            let dir = crate::config::materials_dir()?.join(dir);
            plain_file(&dir, &format!("{n}.annotated.png")).or_else(|| plain_file(&dir, "report.annotated.png"))
        }
    }
}

/// `picture` read whole. A capture is not cut to a paste's size: a detailed window's is larger.
fn message_picture(of: &Picture) -> Option<Arc<gpui::Image>> {
    let most = if matches!(of, Picture::Captured { .. }) { ottospace_agents::MAX_IMAGE } else { MAX_THUMB };
    picture_within(&message_file(of)?, most)
}

/// Reads a message's image, off the main thread: its file checked (`message_file`), then as
/// `read_thumb` reads one.
pub(crate) fn read_message_image(image: Picture) -> Thumb {
    reading(move || message_picture(&image))
}

/// A message's image made small for the page, which re-sends a row whole (at most `PAGE_THUMB`, a PNG):
/// as it is if already that small.
pub(crate) fn read_page_thumb(image: Picture) -> Thumb {
    reading(move || {
        let full = message_picture(&image)?;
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
    picture_within(path, MAX_THUMB)
}

/// The same, of at most `most` bytes.
fn picture_within(path: &Path, most: u64) -> Option<Arc<gpui::Image>> {
    if std::fs::metadata(path).ok()?.len() > most {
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

    /// Of a message's `images`, the paths of those read (drawn), and where the `n`th is among
    /// them, if it is: a repeated image is each place's own.
    pub(crate) fn message_shown(&self, images: &[Picture], n: usize) -> (Vec<String>, Option<usize>) {
        let read = |image: &Picture| {
            let path = message_image(image)?;
            matches!(self.drawer.thumbs.get(&path), Some(Thumb::Ready(_))).then_some(path)
        };
        let paths: Vec<Option<String>> = images.iter().map(read).collect();
        let at = paths.get(n).and_then(Option::as_ref).map(|_| paths[..n].iter().flatten().count());
        (paths.into_iter().flatten().collect(), at)
    }

    /// A task's captures were written in `dir` after its message may have been drawn: read again.
    pub(crate) fn captures_written(&mut self, dir: &Path) {
        self.drawer.thumbs.retain(|path, _| !Path::new(path).starts_with(dir));
        self.drawer.page_thumbs.retain(|path, _| !Path::new(path).starts_with(dir));
    }

    /// Image `n` of a message's `images`, as its click: Quick Look over the read ones, from it.
    pub(crate) fn open_message_image(&mut self, images: &[Picture], n: usize, window: &Window, cx: &mut Context<Self>) {
        let (pictures, at) = self.message_shown(images, n);
        if let Some(at) = at {
            self.dispatch(Action::QuickLookOpen { pictures, at, pane: false }, self.input, window, cx);
        }
    }

    /// Picture `path` of `pictures` (a reply's, as drawn), as its click: Quick Look over them all;
    /// `cmd`: open beside. Only one in the task's repository, its kept evidence or the shared folder.
    pub(crate) fn open_picture(
        &mut self,
        of: &Links,
        path: &str,
        pictures: &[String],
        cmd: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let roots = match of {
            Links::Chat(subject) => [self.repo_of(subject), subject.task().and_then(evidence_of)],
            Links::File { .. } => [None, None],
        };
        let roots = roots.map(|root| root.and_then(|root| std::fs::canonicalize(root).ok()));
        let inside = |shown: &String| {
            let may = |real: &std::path::PathBuf| roots.iter().any(|root| may_show(real, root.as_deref()));
            let real = std::fs::canonicalize(shown).ok().filter(may)?;
            Some((shown.clone(), real.to_string_lossy().into_owned()))
        };
        let checked: Vec<(String, String)> = pictures.iter().filter_map(inside).collect();
        let Some(place) = checked.iter().position(|(shown, _)| *shown == path) else {
            self.error = Some("that picture is not in the task's repository or Taloplex's shared folder".into());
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
                d.child(button("prev", "←", "Previous picture · ←", Action::QuickLookStep { delta: -1 }))
                    .child(format!("{} of {of}", at + 1))
                    .child(button("next", "→", "Next picture · →", Action::QuickLookStep { delta: 1 }))
            })
            .when(look.pane, |d| {
                d.child(button(
                    "pane",
                    "Open in Pane",
                    "In a viewer beside, to zoom and keep · ↵",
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
        Notice::NoWake { ended: false } => "The agent did not wake at its time. Tell it to go on.".into(),
        Notice::NoWake { ended: true } => "The agent's wake-up was lost: its process ended.".into(),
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
        Notice::Move { to, stage } => ottospace_core::transcript::move_text(to, stage),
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

/// A fence's code, coloured where cleaning left the text as marked.
fn coloured(shown: &str, marks: &[(std::ops::Range<usize>, highlight::Token)]) -> Div {
    let cleaned = clean(shown);
    let styles = if cleaned == *shown {
        let style = |token| HighlightStyle { color: Some(rgb(highlight::colour(token)).into()), ..Default::default() };
        marks.iter().map(|(range, token)| (range.clone(), style(*token))).collect()
    } else {
        Vec::new()
    };
    div().child(StyledText::new(cleaned).with_highlights(styles))
}

/// `block` if it is a fence, its code alone and wrapped: no box, name or Copy.
pub(crate) fn bare_code(block: &Block) -> Option<Div> {
    let Block::Code { shown, marks, .. } = block else { return None };
    Some(code_font(coloured(shown, marks)))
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

/// A task item's box, ticked when done; a reviewed file's.
pub(crate) fn task_box(done: bool) -> Div {
    let tick = div().text_size(px(9.)).text_color(rgb(theme::ON_ACCENT)).child("✓");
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
