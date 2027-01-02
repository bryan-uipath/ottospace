//! `taloplex.fetch` and `taloplex.open` in the shell: an app's request looked at against its files as they are now,
//! asked of the core (`Action::AppletUse`), then made by `/usr/bin/curl`, or by the user's `gh` for a line with its
//! login, or its page opened; and the dialog the user answers, asked as an app opens. The page never connects, and
//! ottospace holds no token.

use std::cell::RefCell;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

use gpui::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::applets::fetch::{self, Request};
use ottospace_core::applets::gh::{self, Asked};
use ottospace_core::applets::grants::{Access, Called, Card, Line, Use};
use ottospace_core::applets::log::{Did, SLOW_MS, Said, Who};
use ottospace_core::applets::{Ask, Refused};
use ottospace_core::{Action, Effect, Origin, PaneId, calendar, theme};

use super::{Bound, Listed, Place, Work, script};
use crate::look::rgb;
use crate::{Workspace, ui, web};

/// A dialog takes no click this soon after it came: one meant for the page under it.
const ARMED: Duration = Duration::from_millis(ottospace_core::model::ask_bar::ARM_MS);

/// A request on its way through: looked at, asked of the core, made.
pub(super) struct Call {
    pub(super) pane: PaneId,
    pub(super) ask: Ask,
    what: What,
    /// Its address as parsed, and that one's host.
    url: String,
    host: String,
    /// Whose it is, for the log; and its app.json lists `host`: else that is the page's words.
    who: Who,
    listed: bool,
    /// By whose answers it is made (`Place::repository`).
    repository: Option<String>,
}

/// What a call is for.
pub(super) enum What {
    /// `gh`: as its line says, that makes it.
    Fetch { request: Request, gh: Option<Asked> },
    /// Its page opened, in the user's browser or a pane beside: as their click says, never the app.
    Open { click: web::Click },
}

/// What an app's files said as it opened, or its page asked.
pub(super) struct Looked {
    app: String,
    pane: PaneId,
    doc: String,
    /// None: it opened.
    call: Option<Box<Call>>,
    /// Its page was a draft in Design.
    draft: bool,
    /// The repository it is of.
    repo: Option<String>,
    found: Result<Found, Refused>,
}

/// An app's lines, its stamp, and for a repository's which it is (`Place::repository`).
type Found = (Vec<Line>, String, Option<String>);

/// One being made.
struct Running {
    app: String,
    call: Call,
    since: Instant,
    stop: Arc<AtomicBool>,
}

/// What came of one: as its page is told, and for the log.
pub(super) struct Answer {
    text: String,
    status: u16,
    bytes: usize,
}

impl Answer {
    fn new(status: u16, body: &str) -> Self {
        let text = serde_json::json!({ "status": status, "body": body }).to_string();
        Self { text, status, bytes: body.len() }
    }
}

/// How a request ended, and how long it took (ms), read as it ends: the window may be late to hear.
pub(super) struct Came {
    answer: Result<Answer, Refused>,
    ms: u64,
}

/// A part of the dialog, clicked.
#[derive(Clone, Copy)]
enum Press {
    Allow,
    Block,
    /// ×
    Later,
    Switch(usize),
}

#[derive(Default)]
pub(super) struct Network {
    last: u64,
    waiting: HashMap<u64, (String, Call)>,
    running: HashMap<u64, Running>,
    /// The dialog drawn over each pane.
    seen: RefCell<HashMap<PaneId, Seen>>,
    /// The document last looked at as it opened, by pane.
    opened: HashMap<PaneId, String>,
}

/// The window a frame is of: each draws apart from the other.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    Main,
    /// Display two's, one pane.
    Stage,
}

/// A dialog as drawn.
struct Seen {
    /// Its number (`Card.n`).
    n: u64,
    /// The window whose last frame had it. None: that window has drawn none with it since.
    drawn: Option<Frame>,
    /// Since when it is up, and since when every line of it was seen (`Card::seen`): again each time it comes back.
    since: Instant,
    whole: Option<Instant>,
    fits: Fits,
    lines: gpui::ScrollHandle,
    /// The lines the log was told were asked.
    told: Vec<Line>,
}

impl Seen {
    fn new(n: u64) -> Self {
        let lines = gpui::ScrollHandle::new();
        Self { n, drawn: None, since: Instant::now(), whole: None, fits: Fits::Unknown, lines, told: Vec::new() }
    }

    /// A frame of `of` begins. Left out of the last one (behind another tab), it was not in front of the user; nor
    /// once its pane is not on display two (`staged`), which may draw no more.
    fn begins(&mut self, of: Frame, staged: bool, now: Instant) {
        let on = self.drawn.filter(|on| *on == Frame::Main || staged);
        match on {
            Some(on) if on == of => self.drawn = None,
            Some(_) => {}
            None => (self.since, self.whole) = (now, self.whole.map(|_| now)),
        }
    }
}

/// Whether a pane has the room to ask: for any one line whole, with the buttons.
#[derive(Clone, Copy, PartialEq)]
enum Fits {
    /// Not laid out yet.
    Unknown,
    No,
    Yes,
}

/// What of a dialog a frame laid out whole: its lines, and how many of its parts can't be.
#[derive(Default)]
struct Laid {
    whole: Vec<usize>,
    cut: usize,
}

/// Notes in `laid` whether what it covers is whole on show: line `at`, or (none) a part that never scrolls.
fn lays(laid: &Rc<RefCell<Laid>>, at: Option<usize>) -> impl IntoElement + use<> {
    let laid = laid.clone();
    let note = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, _: &mut gpui::App| {
        let mask = window.content_mask().bounds;
        let slack = px(0.5);
        let across = bounds.left() >= mask.left() - slack && bounds.right() <= mask.right() + slack;
        let whole = across && bounds.top() >= mask.top() - slack && bounds.bottom() <= mask.bottom() + slack;
        let mut laid = laid.borrow_mut();
        match at {
            Some(at) if whole => laid.whole.push(at),
            // Scrolled out of view, it may yet be; taller than its room, never.
            Some(_) => laid.cut += usize::from(!across || bounds.size.height > mask.size.height + slack),
            None => laid.cut += usize::from(!whole),
        }
    };
    gpui::canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// An address and its host, as it is asked for: `https:`, a name, no port or login of its own.
fn target(url: &str) -> Option<(String, String)> {
    let url = url::Url::parse(url).ok()?;
    let plain =
        url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none();
    let Some(url::Host::Domain(host)) = url.host().filter(|_| plain) else { return None };
    let host = host.to_string();
    Some((url.into(), host))
}

impl Call {
    pub(super) fn fetch(who: Who, pane: PaneId, ask: Ask, request: Request) -> Result<Self, Refused> {
        let (mut url, host) = target(&request.url).ok_or(Refused::BadInput)?;
        // A fragment is the page's own: no host is sent one.
        url.truncate(url.find('#').unwrap_or(url.len()));
        let what = What::Fetch { request, gh: None };
        Ok(Self { pane, ask, what, url, host, who, listed: false, repository: None })
    }

    /// `click`: the user's that asks for it. None: they made none, or it opened a page already.
    pub(super) fn open(
        who: Who,
        pane: PaneId,
        ask: Ask,
        url: &str,
        click: Option<web::Click>,
    ) -> Result<Self, Refused> {
        let (url, host) = target(url).ok_or(Refused::BadInput)?;
        // As `Action::AppletLink` reads it.
        ottospace_core::model::web::web_url(&url).ok_or(Refused::BadInput)?;
        let what = What::Open { click: click.ok_or(Refused::Unavailable)? };
        Ok(Self { pane, ask, what, url, host, who, listed: false, repository: None })
    }

    fn does(&self) -> Access {
        match &self.what {
            What::Open { .. } => Access::Open,
            What::Fetch { request, gh } => {
                let writes = gh.as_ref().map_or(!request.method.reads(), |gh| gh.writes);
                if writes { Access::Write } else { Access::Read }
            }
        }
    }

    /// Whether it may be asked of the core, by what was `found`; and who makes it.
    fn fits(&mut self, found: Found) -> Result<Found, Refused> {
        let opens = matches!(self.what, What::Open { .. });
        let its = |line: &&Line| line.host == self.host && (line.access == Access::Open) == opens;
        let line = found.0.iter().find(its);
        self.listed = line.is_some();
        // Parsed before it is asked: whether it writes is in its document.
        if let What::Fetch { request, gh } = &mut self.what
            && line.is_some_and(|line| line.login.is_some())
        {
            *gh = Some(gh::asked(request, &self.url)?);
        }
        Ok(found)
    }
}

/// The files of the app at `place` now, on the thread that answers pages. `design`: as in `Work`;
/// `served`: the page the user saw (a draft's: the one Design was opened on), which a repository's file must still
/// be; `bound`: where it keeps its data.
fn found(place: &Place, design: Option<&Listed>, served: Option<&[u8]>, bound: &Bound) -> Option<Found> {
    if place.linked() {
        return None;
    }
    let stamp = || ottospace_routines::applets::contents(&place.dir);
    let before = place.in_a_repo().then(stamp);
    let uses = super::uses(place, design).ok()?;
    // It may have read what every checkout keeps: opened again, it has its own.
    if bound.shared && !uses.is_empty() {
        return None;
    }
    let stamp = if place.in_a_repo() {
        // The page shown may be of the files before a pull: it has no part in what is allowed now.
        let file = crate::collect::read_plain(&place.page(), web::MAX_PAGE)?;
        if served != Some(&file[..]) {
            return None;
        }
        // Read twice: a pull between is no part of what is asked.
        before.flatten().filter(|before| stamp().as_ref() == Some(before))?
    } else {
        ottospace_routines::applets::which(&place.dir)?
    };
    let repository = place.repository();
    if place.in_a_repo() && repository.is_none() {
        return None;
    }
    Some((uses, stamp, repository))
}

/// App `app`'s files, for its `call` or as it opened (`found`). None: it opened and lists nothing.
pub(super) fn look(of: super::Look, design: Option<&Listed>, bound: &Bound) -> Option<Looked> {
    let super::Look { app, pane, doc, mut call, place, served } = of;
    if call.is_none() && super::uses(&place, design).is_ok_and(|uses| uses.is_empty()) {
        return None;
    }
    let found = found(&place, design, served.as_deref(), bound).ok_or(Refused::Unavailable);
    let found = found.and_then(|found| match &mut call {
        Some(call) => call.fits(found),
        None => Ok(found),
    });
    Some(Looked { app, pane, doc, call, draft: design.is_some(), repo: place.repo, found })
}

/// A file only this user reads, gone with its guard: a body, which curl reads by its path.
struct Held(PathBuf);

impl Held {
    fn new(bytes: &[u8]) -> std::io::Result<Self> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        static N: AtomicU64 = AtomicU64::new(0);
        let name = format!("ottospace-applet-{}-{}", std::process::id(), N.fetch_add(1, SeqCst));
        let path = std::env::temp_dir().join(name);
        // One a crash left under this name is ours: never written through a link.
        let _ = std::fs::remove_file(&path);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let held = Self(path);
        file.write_all(bytes)?;
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `host`'s addresses, every one public: this Mac and its network are never asked.
fn addresses(host: &str) -> Option<Vec<IpAddr>> {
    use std::net::ToSocketAddrs;
    let found: Vec<IpAddr> = (host, 443).to_socket_addrs().ok()?.map(|at| at.ip()).collect();
    calendar::may_pin(&found).then_some(found)
}

/// The request made, until `stop`. Why it failed goes no further than its code.
fn made(call: &Request, url: &str, host: &str, stop: &AtomicBool) -> Result<Answer, Refused> {
    // A test run's stand-in for curl reads the same config; nothing is looked up.
    let test = std::env::var_os("OTTOSPACE_E2E").and(std::env::var_os("OTTOSPACE_CURL"));
    let pins = if test.is_some() { Vec::new() } else { addresses(host).ok_or(Refused::Unavailable)? };
    let program = test.map_or_else(|| PathBuf::from("/usr/bin/curl"), PathBuf::from);
    sent(&program, call, url, host, &pins, stop)
}

fn sent(
    program: &Path,
    call: &Request,
    url: &str,
    host: &str,
    pins: &[IpAddr],
    stop: &AtomicBool,
) -> Result<Answer, Refused> {
    let body =
        call.body.as_ref().map(|body| Held::new(body.as_bytes())).transpose().map_err(|_| Refused::Unavailable)?;
    let file = body.as_ref().map(|held| held.0.to_str().ok_or(Refused::Unavailable)).transpose()?;
    // Taken back as its host was looked up.
    if stop.load(SeqCst) {
        return Err(Refused::Unavailable);
    }
    let config = fetch::curl_config(call, url, host, pins, file);
    let mut curl = Command::new(program);
    // `-q` first: no `.curlrc` of the user's applies.
    curl.args(["-q", "--config", "-"]);
    let time = Duration::from_secs(fetch::MAX_SECS + 2);
    let said = crate::child::run_fed(curl, Some(config), time, fetch::MAX_ANSWER + 1, &|| stop.load(SeqCst), false)
        .map_err(|_| Refused::Unavailable)?;
    // Over the cap by what was read, or by what curl was told of it (63).
    if said.out.len() as u64 > fetch::MAX_ANSWER || said.code == Some(63) {
        return Err(Refused::TooBig);
    }
    match said.err.trim().parse::<u16>() {
        Ok(status @ 100..) if said.ok => Ok(Answer::new(status, &said.out)),
        _ => Err(Refused::Unavailable),
    }
}

/// The request made by the user's `gh`, its token never seen here: what it says on stderr is dropped, and of its answer
/// the headers. In no repository's folder: gh would read its config.
fn by_gh(asked: Asked, stop: &AtomicBool) -> Result<Answer, Refused> {
    let gh = crate::prs::found().ok_or(Refused::Unavailable)?;
    let mut command = crate::prs::command(&gh);
    // Its debug log has requests in it; another host or repository the shell names is not for this one.
    for name in ["GH_DEBUG", "DEBUG", "GH_HOST", "GH_REPO", "GH_FORCE_TTY", "CLICOLOR_FORCE", "GH_PAGER", "PAGER"] {
        command.env_remove(name);
    }
    command.current_dir("/").args(&asked.args);
    let time = Duration::from_secs(fetch::MAX_SECS);
    let stop = || stop.load(SeqCst);
    // Over by the headers too: a few KB.
    let most = fetch::MAX_ANSWER + (64 << 10);
    let said =
        crate::child::run_fed(command, asked.body, time, most, &stop, false).map_err(|_| Refused::Unavailable)?;
    // gh fails on a 404, and on GraphQL's own errors: an answer all the same.
    let (status, body) = gh::answered(&said.out).ok_or(Refused::Unavailable)?;
    if body.len() as u64 > fetch::MAX_ANSWER || said.out.len() as u64 >= most {
        return Err(Refused::TooBig);
    }
    Ok(Answer::new(status, body))
}

impl Workspace {
    /// A page's request, to be looked at on the thread that answers pages.
    pub(super) fn applet_call(&mut self, app: &str, call: Call) {
        self.applet_look(app, call.pane, call.ask.doc.clone(), Some(Box::new(call)));
    }

    fn applet_look(&mut self, app: &str, pane: PaneId, doc: String, call: Option<Box<Call>>) {
        let Some(place) = self.applet_place(app) else { return };
        let design = self.applet_listed(pane);
        let served = if design.is_some() { self.applet_seen() } else { self.web.served(pane) };
        let look = super::Look { app: app.into(), pane, doc, call, place, served };
        let _ = self.applets.calls.send(Work::Look(Box::new(look), design));
    }

    /// Each app page that is another document since the last look: what it lists and is not answered is asked.
    pub(super) fn applets_opened(&mut self, window: &Window, cx: &mut Context<Self>) {
        let of = |pane: PaneId| Some((pane, self.applet_in(pane)?, self.web.applet_doc_of(pane)?));
        let open: Vec<_> = self.model.panes.iter().filter_map(|pane| of(pane.id)).collect();
        let gone = |pane: &PaneId, _: &mut String| open.iter().all(|(of, ..)| of != pane);
        let gone: Vec<PaneId> = self.applets.network.opened.extract_if(gone).map(|(pane, _)| pane).collect();
        for pane in gone {
            self.dispatch(Action::AppletGone { pane }, Origin::System, window, cx);
        }
        for (pane, app, doc) in open {
            if self.applets.network.opened.insert(pane, doc.clone()).as_ref() != Some(&doc) {
                self.applet_look(&app, pane, doc, None);
            }
        }
    }

    /// An app's files were read: the core asks what it lists, or says whether its call may (`applet_may`).
    pub(super) fn applet_looked(&mut self, looked: Looked, window: &Window, cx: &mut Context<Self>) {
        let Looked { app, pane, doc, call, draft, repo, found } = looked;
        // Its page is another meanwhile, or in Design or out of it: what was read is not of what it is now.
        let same = self.web.applet_doc(pane, &doc).is_some() && self.applet_draft_in(pane) == draft;
        let (uses, stamp, repository) = match found.and_then(|found| same.then_some(found).ok_or(Refused::Unavailable))
        {
            Ok(found) => found,
            Err(why) => {
                if let Some(call) = call {
                    self.applet_refused(&call, why);
                }
                return;
            }
        };
        let network = &mut self.applets.network;
        let call = call.map(|mut call| {
            network.last += 1;
            call.repository.clone_from(&repository);
            let called = Called { n: network.last, host: call.host.clone(), does: call.does() };
            network.waiting.insert(called.n, (app.clone(), *call));
            called
        });
        let asks = Use { call, pane, app, uses, stamp, draft, repo, repository };
        self.dispatch(Action::AppletUse(asks), Origin::System, window, cx);
        cx.notify();
    }

    /// Each line of a dialog drawn, to the log, once: one behind another tab was not asked yet.
    pub(super) fn applets_asked(&mut self) {
        let seen = self.applets.network.seen.get_mut();
        let mut asked = Vec::new();
        for card in &self.model.applets.cards {
            let drawn = |seen: &&mut Seen| seen.n == card.n && seen.fits == Fits::Yes;
            let Some(seen) = seen.get_mut(&card.pane).filter(drawn) else { continue };
            for line in card.lines.iter().map(|asked| &asked.line) {
                if !seen.told.contains(line) {
                    seen.told.push(line.clone());
                    asked.push((card.app.clone(), card.pane, line.clone()));
                }
            }
        }
        for (app, pane, line) in asked {
            self.applet_line_said(&app, pane, line, Did::Asked);
        }
    }

    fn applet_line_said(&mut self, app: &str, pane: PaneId, line: Line, did: Did) {
        let who = self.applet_who(app, Some(pane));
        self.applet_said(&who, &Said::Permission { line, did });
    }

    fn applet_refused(&mut self, call: &Call, why: Refused) {
        self.applet_fetched(call, Err(why), 0, 0);
        self.web.applet_run(call.pane, &script(&call.ask, Err(why)));
    }

    /// A call is over: the log is told of one that failed, was refused or was slow.
    fn applet_fetched(&mut self, call: &Call, came: Result<u16, Refused>, ms: u64, bytes: usize) {
        let host = call.listed.then(|| call.host.clone());
        let said = match &call.what {
            What::Fetch { gh, .. } => Said::fetch(host, gh.is_some(), came, ms, bytes),
            What::Open { .. } => came.err().map(|code| Said::Open { host, code }),
        };
        if let Some(said) = said {
            self.applet_said(&call.who, &said);
        }
    }

    /// A page opens: in the user's `browser`, or in the web pane beside the app that its links share.
    fn applet_open(&mut self, call: &Call, browser: bool, window: &Window, cx: &mut Context<Self>) {
        let (pane, url) = (call.pane, call.url.clone());
        let theirs = self.model.applets.beside.get(&pane).is_some_and(|web| web::used(*web));
        // The click was theirs (`Pages::applet_clicked`).
        for effect in self.dispatch(Action::AppletLink { pane, url, browser, theirs }, Origin::User, window, cx) {
            // Sent there by the app's link: nothing of the user's is in it yet.
            if let Effect::WebLoad { pane, .. } = effect {
                web::unused(pane);
            }
        }
        self.web.applet_run(call.pane, &script(&call.ask, Ok("null".into())));
    }

    /// `Effect::AppletMay`: the request is made, or its page told why not.
    pub(crate) fn applet_may(&mut self, n: u64, may: Result<(), Refused>, window: &Window, cx: &mut Context<Self>) {
        let Some((app, call)) = self.applets.network.waiting.remove(&n) else { return };
        let (request, gh) = match &call.what {
            What::Fetch { request, gh } => (request.clone(), gh.clone()),
            What::Open { click } => {
                // Its files were slow to read: the user, or the page, is elsewhere by now.
                let holds = self.web.applet_click_holds(call.pane, click);
                return match may.and(if holds { Ok(()) } else { Err(Refused::Unavailable) }) {
                    Ok(()) => self.applet_open(&call, click.cmd, window, cx),
                    Err(why) => self.applet_refused(&call, why),
                };
            }
        };
        self.applets_fetched();
        let running = &mut self.applets.network.running;
        let full = running.values().filter(|one| one.app == app).count() >= fetch::AT_ONCE;
        if let Err(why) = may.and(if full { Err(Refused::Busy) } else { Ok(()) }) {
            return self.applet_refused(&call, why);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (url, host) = (call.url.clone(), call.host.clone());
        running.insert(n, Running { app, call, since: Instant::now(), stop: stop.clone() });
        let done = self.applets.fetched.0.clone();
        std::thread::spawn(move || {
            let began = Instant::now();
            let answer = match gh {
                Some(asked) => by_gh(asked, &stop),
                None => made(&request, &url, &host, &stop),
            };
            let _ = done.send((n, Came { answer, ms: began.elapsed().as_millis() as u64 }));
            web::PAINTED.ring();
        });
    }

    /// The requests of a document no longer there end: they are nobody's, and none of the next one's four. One that hung
    /// until then is told as slow.
    fn applet_calls_gone(&mut self) {
        let web = &self.web;
        let gone = |_: &u64, one: &mut Running| web.applet_doc(one.call.pane, &one.call.ask.doc).is_none();
        let ended: Vec<Running> = self.applets.network.running.extract_if(gone).map(|(_, one)| one).collect();
        for Running { call, since, stop, .. } in ended {
            stop.store(true, SeqCst);
            let ms = since.elapsed().as_millis() as u64;
            if ms >= SLOW_MS {
                self.applet_fetched(&call, Err(Refused::Unavailable), ms, 0);
            }
        }
    }

    /// The requests that are over, to their pages; the log is told of one whose page went meanwhile too.
    pub(super) fn applets_fetched(&mut self) {
        while let Ok((n, Came { answer, ms })) = self.applets.fetched.1.try_recv() {
            if let Some(Running { call, .. }) = self.applets.network.running.remove(&n) {
                let came = answer.as_ref().map(|answer| answer.status).map_err(|why| *why);
                let bytes = answer.as_ref().map_or(0, |answer| answer.bytes);
                self.applet_fetched(&call, came, ms, bytes);
                self.web.applet_run(call.pane, &script(&call.ask, answer.map(|answer| answer.text)));
            }
        }
        self.applet_calls_gone();
        self.applets_asked();
    }

    /// `Effect::AppletStop`: `app`'s requests to `line`'s host end now, unanswered by it; a repository's in all its
    /// worktrees. Pages open at once: none is on its way.
    pub(crate) fn applet_stop(&mut self, app: &str, repository: Option<&str>, line: &Line) {
        let taken = Said::Permission { line: line.clone(), did: Did::TakenBack };
        self.applet_said(&self.applet_who(app, None), &taken);
        if line.access == Access::Open {
            return;
        }
        let its = |one: &Running| match repository {
            Some(of) => one.call.repository.as_deref() == Some(of),
            None => one.app == app,
        };
        let ended = self.applets.network.running.extract_if(|_, one| its(one) && one.call.host == line.host);
        let ended: Vec<Running> = ended.map(|(_, one)| one).collect();
        for Running { call, stop, .. } in ended {
            stop.store(true, SeqCst);
            self.applet_refused(&call, Refused::NotApproved);
        }
    }

    /// A button or switch of `pane`'s dialog (`applet-<name>:<pane>`), clicked: it has no sneak label
    /// (`sneak::permission`).
    fn click_applet_card(&mut self, press: Press, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        let Some(card) = self.model.applets.cards.iter().find(|card| card.pane == pane).cloned() else { return };
        let n = card.n;
        let past = |since: Instant| since.elapsed() >= ARMED;
        let armed = |seen: &Seen| {
            let all = !matches!(press, Press::Allow) || seen.whole.is_some_and(past);
            seen.n == n && seen.fits == Fits::Yes && past(seen.since) && all
        };
        if !self.applets.network.seen.borrow().get(&pane).is_some_and(armed) {
            return;
        }
        self.applets_asked();
        // × is no answer: neither yes nor no.
        let allowed = match press {
            Press::Switch(at) => {
                self.dispatch(Action::AppletSwitch { pane, n, at }, self.input, window, cx);
                return cx.notify();
            }
            Press::Allow => Some(true),
            Press::Block => Some(false),
            Press::Later => None,
        };
        self.dispatch(Action::AppletAnswer { pane, n, allowed }, self.input, window, cx);
        // Only the user's is taken: the dialog is then gone. A click before it opens nothing by this answer.
        if !self.model.applets.cards.iter().any(|card| card.n == n) {
            self.web.applets_turn();
            let one = card.lines.len() == 1;
            for asked in card.lines {
                let did = match allowed {
                    None => Did::Later,
                    Some(true) if asked.on || one => Did::Allowed,
                    Some(_) => Did::Refused,
                };
                self.applet_line_said(&card.app, pane, asked.line, did);
            }
        }
        cx.notify();
    }

    /// What a frame laid out of dialog `n` of `pane`: whether its pane has the room, and the lines drawn whole.
    fn applet_laid(&mut self, pane: PaneId, n: u64, laid: &Laid, window: &Window, cx: &mut Context<Self>) {
        let fits = if laid.cut > 0 { Fits::No } else { Fits::Yes };
        let mut all = self.applets.network.seen.borrow_mut();
        let Some(seen) = all.get_mut(&pane).filter(|seen| seen.n == n) else { return };
        if seen.fits != fits {
            (seen.fits, seen.since) = (fits, Instant::now());
            return cx.notify();
        }
        drop(all);
        let card = self.model.applets.cards.iter().find(|card| card.pane == pane && card.n == n);
        let new = |at: &usize| card.is_some_and(|card| card.lines.get(*at).is_some_and(|asked| !asked.seen));
        let rows: Vec<usize> = laid.whole.iter().copied().filter(new).collect();
        if fits == Fits::Yes && !rows.is_empty() {
            self.dispatch(Action::AppletSeen { pane, n, rows }, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// Before a frame of `of` is drawn.
    pub(crate) fn applets_frame(&self, of: Frame) {
        let (now, stage) = (Instant::now(), self.model.stage());
        for (pane, seen) in self.applets.network.seen.borrow_mut().iter_mut() {
            seen.begins(of, stage == Some(*pane), now);
        }
    }

    /// `pane`'s dialog, over the top of its app. It takes no key: ↵ typed for the app answers nothing. Allow does nothing
    /// until each line was whole on show; in a pane with no room for that, it asks for a larger one instead.
    pub(crate) fn render_applet_card(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let cards = &self.model.applets.cards;
        let mut seen = self.applets.network.seen.borrow_mut();
        seen.retain(|of, _| cards.iter().any(|card| card.pane == *of));
        let card = cards.iter().find(|card| card.pane == pane)?;
        let n = card.n;
        let seen = seen.entry(pane).or_insert_with(|| Seen::new(n));
        if seen.n != n {
            *seen = Seen { told: std::mem::take(&mut seen.told), fits: seen.fits, ..Seen::new(n) };
        }
        seen.drawn = Some(if self.model.stage() == Some(pane) { Frame::Stage } else { Frame::Main });
        if card.seen() && seen.whole.is_none() {
            seen.whole = Some(Instant::now());
        }
        let (fits, lines) = (seen.fits, seen.lines.clone());
        let laid = Rc::new(RefCell::new(Laid::default()));
        let mark = |name: &str| self.controls.mark(format!("applet-{name}:{pane}"));
        let click = |press: Press| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.click_applet_card(press, pane, window, cx);
            })
        };
        // Neither is filled: what the user lets an app do is theirs to weigh (`docs/ai/ui.md`).
        let button = |id: &'static str, name: &'static str, label: &'static str, press: Press, state: ui::State| {
            let action = ui::dialog::action(id, ui::Button::Secondary(label.into()), &[], state).flex_none();
            action.child(mark(name)).child(lays(&laid, None)).on_click(click(press)).into_any_element()
        };
        let close = ui::dialog::close("applet-later", ui::State::Rest).child(mark("later"));
        let close = close.on_click(click(Press::Later));
        let one = card.lines.len() == 1;
        let (block, allow) = if one { ("Block", "Allow") } else { ("Block all", "Allow selected") };
        let (state, why) = match card.seen() {
            true => (ui::State::Rest, None),
            false => (ui::State::Disabled, (!one).then(|| format!("Scroll to see all {}", card.lines.len()).into())),
        };
        let actions = vec![
            button("applet-block", "block", block, Press::Block, ui::State::Rest),
            button("applet-allow", "allow", allow, Press::Allow, state),
        ];
        let actions = ui::dialog::actions(None, why, actions).flex_none().relative().child(lays(&laid, None));
        let muted = |text: String| div().text_size(px(theme::TEXT_XS)).text_color(rgb(theme::MUTED)).child(text);
        let goes = div().text_size(px(theme::TEXT_XS)).font_weight(gpui::FontWeight::SEMIBOLD).child(card.goes());
        let row = |(at, asked): (usize, &ottospace_core::applets::grants::Asked)| {
            if one {
                let means = muted(asked.line.means().into());
                return means.relative().flex_none().child(lays(&laid, Some(at))).into_any_element();
            }
            let (label, says) = (asked.line.label(), asked.line.means());
            let row = ui::dialog::switch_row(("applet-switch", at), asked.on, label, says, ui::State::Rest);
            let row = row.child(self.controls.mark(format!("applet-switch:{pane}:{at}"))).child(lays(&laid, Some(at)));
            row.on_click(click(Press::Switch(at))).into_any_element()
        };
        let rows = div().id("applet-lines").min_h_0().flex().flex_col().gap(px(theme::SPACE_1)).overflow_y_scroll();
        // As wide as the dialog: it clips, its rows reach past the text, and its bar is beside their switches.
        let rows = rows.px(px(theme::SPACE_4));
        let rows = rows.track_scroll(&lines).children(card.lines.iter().enumerate().map(row));
        let rows = self.bars.tracked(&format!("applet-lines:{pane}"), rows, &lines, theme::RAISED);
        let rows = rows.mx(px(-theme::SPACE_4));
        // Never under a fold: where it could go is read before a yes.
        let foot = div().flex_none().relative().flex().flex_col().gap(px(theme::SPACE_1_5)).child(goes);
        let foot = foot.child(muted(card.until())).child(lays(&laid, None));
        let body = div().min_h_0().child(rows).child(foot);
        let shown = ui::dialog::frame(
            ui::dialog::QUESTION,
            card.title(),
            card.why().map(Into::into),
            close,
            Some(body),
            actions,
        );
        let shown = shown.relative().max_w_full().max_h_full().child(lays(&laid, None));
        let shown = if fits == Fits::Yes { shown.occlude() } else { shown.invisible() };
        let small = (fits == Fits::No).then(|| {
            let says = format!(
                "“{}” needs your answer. Make this pane larger to see what it asks.",
                card.name.replace('”', "'")
            );
            let says = crate::dialog::floating(ui::dialog::QUESTION).p(px(theme::SPACE_2)).child(muted(says));
            div().absolute().top_0().left_0().w_full().p(px(theme::SPACE_2)).child(says.max_w_full().occlude())
        });
        // After the rest is laid out: what of it was whole.
        let this = cx.entity().downgrade();
        let over = move |_, window: &mut Window, cx: &mut gpui::App| {
            window.defer(cx, move |window, cx| {
                let laid = laid.take();
                let _ = this.update(cx, |this, cx| this.applet_laid(pane, n, &laid, window, cx));
            });
        };
        let over = gpui::canvas(over, |_, _, _, _| {}).absolute().size_0();
        let place = div().absolute().top_0().left_0().size_full().overflow_hidden().p(px(theme::SPACE_2));
        Some(place.flex().items_start().child(shown).children(small).child(over))
    }

    /// Test runs only: the dialogs up, by pane, each line with its switch, and where Allow is drawn.
    pub(super) fn applet_cards_json(&self) -> serde_json::Value {
        let card = |card: &Card| {
            let allow = self.controls.bounds(&format!("applet-allow:{}", card.pane)).map(crate::rect);
            let line = |of: &ottospace_core::applets::grants::Asked| serde_json::json!({ "asks": of.line.words(), "on": of.on });
            let lines: Vec<serde_json::Value> = card.lines.iter().map(line).collect();
            let seen = self.applets.network.seen.borrow();
            let small = seen.get(&card.pane).is_some_and(|seen| seen.fits == Fits::No);
            serde_json::json!({ "pane": card.pane, "lines": lines, "allow": allow, "seen": card.seen(), "small": small, "why": card.why(), "goes": card.goes() })
        };
        self.model.applets.cards.iter().map(card).collect()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use ottospace_core::applets;

    use super::*;

    /// Whether an app at `place`, its page `served`, may go on to be asked for.
    pub(crate) fn looked(place: &Place, design: Option<Listed>, served: Option<&[u8]>, bound: &Bound) -> bool {
        found(place, design.as_ref(), served, bound).is_some()
    }

    #[test]
    fn a_dialogs_moment_starts_anew_when_a_frame_left_it_out() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let frame = |seen: &mut Seen, staged: bool, of: Frame, ms: u64, drawn: bool| {
            seen.begins(of, staged, at(ms));
            if drawn {
                seen.drawn = Some(of);
            }
        };
        for (of, other) in [(Frame::Main, Frame::Stage), (Frame::Stage, Frame::Main)] {
            let mut seen = Seen { drawn: Some(of), since: start, whole: Some(start), ..Seen::new(1) };
            frame(&mut seen, of == Frame::Stage, of, 100, true);
            // The other window's frames never have it.
            frame(&mut seen, of == Frame::Stage, other, 200, false);
            frame(&mut seen, of == Frame::Stage, other, 300, false);
            frame(&mut seen, of == Frame::Stage, of, 400, true);
            assert!((seen.since, seen.whole) == (start, Some(start)), "on show all along");
            frame(&mut seen, of == Frame::Stage, of, 500, false);
            frame(&mut seen, of == Frame::Stage, of, 900, true);
            assert!((seen.since, seen.whole) == (at(900), Some(at(900))), "back after one without it");
        }
        // Display two's pane brought back behind another tab: no frame of that window tells.
        let mut seen = Seen { drawn: Some(Frame::Stage), since: start, whole: Some(start), ..Seen::new(1) };
        frame(&mut seen, false, Frame::Main, 900, false);
        assert!((seen.since, seen.whole) == (at(900), Some(at(900))));
        // Not every line of it seen yet: still so.
        let mut seen = Seen::new(1);
        frame(&mut seen, false, Frame::Main, 900, true);
        assert!((seen.since, seen.whole) == (at(900), None));
    }

    #[test]
    fn an_address_is_https_to_a_named_host_and_nothing_else() {
        let host = |url: &str| target(url).map(|(_, host)| host);
        assert_eq!(host("https://API.example.com/a?b#c").as_deref(), Some("api.example.com"));
        assert_eq!(target("https://api.example.com/a/../b?q=\"#c").unwrap().0, "https://api.example.com/b?q=%22#c");
        // Read as a browser does: what looks like one host and is another is that other.
        assert_eq!(host("https://api.example.com\\@evil.example/").as_deref(), Some("api.example.com"));
        assert_eq!(host("https://evil.example/\\api.example.com").as_deref(), Some("evil.example"));
        for bad in [
            "http://api.example.com/",
            "https://me@api.example.com/",
            "https://api.example.com:8443/",
            "https://127.0.0.1/",
            "https://2130706433/",
            "https://[::1]/",
            "file:///etc/passwd",
            "/a",
            "",
        ] {
            assert_eq!(target(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_name_of_this_mac_is_never_asked() {
        assert_eq!(addresses("localhost"), None);
    }

    /// The real curl, held as an app's is: a redirect is the answer, and only what the config pins is asked.
    #[test]
    fn curl_reads_the_body_and_the_config_of_an_app() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::scratch::Scratch::dir(&format!("ottospace-applet-curl-{}", std::process::id()));
        let curl = dir.join("curl");
        // Says its config and the body it was pointed at.
        let told = "#!/bin/sh\nconfig=$(cat)\nfile=$(printf '%s\\n' \"$config\" | sed -n 's/^data-binary = \"@\\(.*\\)\"$/\\1/p')\nprintf '%s' \"$*|\"\ncat \"$file\"\nstat -f '|%Lp' \"$file\"\nprintf 302 >&2\n";
        std::fs::write(&curl, told).unwrap();
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ask = r#"{"token":"0123456789abcdef","id":1,"op":"fetch","value":"{\"url\":\"https://a.example/\",\"method\":\"POST\",\"headers\":[],\"body\":\"secret\"}"}"#;
        let Some(Ok(applets::Call::Fetch(request))) = applets::ask(ask).map(|ask| ask.call) else { panic!() };
        let go = |stop: bool| sent(&curl, &request, "https://a.example/", "a.example", &[], &AtomicBool::new(stop));
        let answer: serde_json::Value = serde_json::from_str(&go(false).unwrap().text).unwrap();
        assert_eq!(answer, serde_json::json!({ "status": 302, "body": "-q --config -|secret|600\n" }));
        let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten();
        let ours = format!("ottospace-applet-{}-", std::process::id());
        assert_eq!(left.filter(|e| e.file_name().to_string_lossy().starts_with(&ours)).count(), 0, "a body is left");
        std::fs::write(&curl, "#!/bin/sh\nexec sleep 20\n").unwrap();
        let began = Instant::now();
        assert_eq!(go(true).err(), Some(Refused::Unavailable));
        assert!(began.elapsed() < Duration::from_secs(10), "taken back, it ends");
        std::fs::write(&curl, "#!/bin/sh\nhead -c 6000000 /dev/zero | tr '\\0' a\nprintf 200 >&2\n").unwrap();
        assert_eq!(go(false).err(), Some(Refused::TooBig));
    }
}
