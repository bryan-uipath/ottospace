//! `taloplex.fetch` in the shell: an app's request looked at against its files as they are now, asked of the core
//! (`Action::AppletUse`), then made by `/usr/bin/curl`, or by the user's `gh` for a line with its login; and the card
//! the user answers. The page never connects, and ottospace holds no token.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};

use gpui::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use ottospace_core::applets::fetch::{self, Request};
use ottospace_core::applets::gh::{self, Asked};
use ottospace_core::applets::grants::{Line, Use};
use ottospace_core::applets::log::{Did, SLOW_MS, Said, Who};
use ottospace_core::applets::{self, Ask, Refused};
use ottospace_core::{Action, Origin, PaneId, calendar, theme};

use super::{Bound, Listed, Place, STORE, Work, script};
use crate::{Workspace, ui, web};

/// A card takes no click this soon after it came: one meant for the page under it.
const ARMED: Duration = Duration::from_millis(ottospace_core::model::ask_bar::ARM_MS);

/// A request on its way through: looked at, asked of the core, made.
pub(super) struct Call {
    pub(super) pane: PaneId,
    pub(super) ask: Ask,
    pub(super) request: Request,
    /// Its address as parsed, and that one's host.
    url: String,
    host: String,
    /// As its line says, `gh` makes it.
    gh: Option<Asked>,
    /// Whose it is, for the log; and its app.json lists `host`: else that is the page's words.
    who: Who,
    listed: bool,
}

/// What an app's files said as its page asked.
pub(super) struct Looked {
    app: String,
    call: Call,
    /// Its page was a draft in Design.
    draft: bool,
    /// The repository it is of.
    repo: Option<String>,
    /// Its lines, stamp and whether it keeps something; or why it is refused.
    found: Result<(Vec<Line>, String, bool), Refused>,
}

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

#[derive(Default)]
pub(super) struct Network {
    last: u64,
    waiting: HashMap<u64, (String, Call)>,
    running: HashMap<u64, Running>,
    /// When each card was first drawn.
    seen: std::cell::RefCell<HashMap<(PaneId, u64), (Instant, bool)>>,
}

/// An address and its host, as it is asked for: `https:`, a name, no port or login of its own. No fragment.
fn target(url: &str) -> Option<(String, String)> {
    let mut url = url::Url::parse(url).ok()?;
    let plain =
        url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none();
    let Some(url::Host::Domain(host)) = url.host().filter(|_| plain) else { return None };
    let host = host.to_string();
    url.set_fragment(None);
    Some((url.into(), host))
}

impl Call {
    pub(super) fn new(who: Who, pane: PaneId, ask: Ask, request: Request) -> Result<Self, Refused> {
        let (url, host) = target(&request.url).ok_or(Refused::BadInput)?;
        Ok(Self { pane, ask, request, url, host, gh: None, who, listed: false })
    }

    /// App `id`'s files now, on the thread that answers pages. `design`: as in `Work`;
    /// `served`: the page the user saw (a draft's: the one Design was opened on), which a repository's file must still
    /// be; `bound`: where it keeps its data.
    pub(super) fn look(
        mut self,
        app: String,
        place: &Place,
        design: Option<Listed>,
        served: Option<Arc<[u8]>>,
        bound: &Bound,
    ) -> Looked {
        let found = (|| {
            if place.linked() {
                return None;
            }
            let stamp = || ottospace_routines::applets::contents(&place.dir);
            let before = place.in_a_repo().then(stamp);
            let uses = super::uses(place, design.as_ref()).ok()?;
            // It may have read what every checkout keeps: opened again, it has its own.
            if bound.shared && !uses.is_empty() {
                return None;
            }
            let stamp = if place.in_a_repo() {
                // The page shown may be of the files before a pull: it has no part in what is allowed now.
                let file = crate::collect::read_plain(&place.page(), web::MAX_PAGE)?;
                if served.as_deref() != Some(&file[..]) {
                    return None;
                }
                // Read twice: a pull between is no part of what is asked.
                before.flatten().filter(|before| stamp().as_ref() == Some(before))?
            } else {
                ottospace_routines::applets::which(&place.dir)?
            };
            // All it may have read: the checkouts' too, by a page of it before it listed anything.
            let kept = |dir: &PathBuf| dir.join(STORE).symlink_metadata().is_ok_and(|meta| meta.len() > 2);
            let keeps = [&bound.data, &place.shared, &place.alone].into_iter().any(kept);
            Some((uses, stamp, keeps))
        })();
        let found = found.ok_or(Refused::Unavailable).and_then(|found| {
            self.listed = found.0.iter().any(|line| line.host == self.host);
            // Parsed before it is asked: whether it writes is in its document.
            if found.0.iter().any(|line| line.host == self.host && line.login.is_some()) {
                self.gh = Some(gh::asked(&self.request, &self.url)?);
            }
            Ok(found)
        });
        Looked { app, call: self, draft: design.is_some(), repo: place.repo.clone(), found }
    }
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
    pub(super) fn applet_fetch(&mut self, app: &str, call: Call) {
        let pane = call.pane;
        let Some(place) = self.applet_place(app) else { return };
        let design = self.applet_listed(pane);
        let served = if design.is_some() { self.applet_seen() } else { self.web.served(pane) };
        let _ = self.applets.calls.send(Work::Look(app.to_string(), Box::new(call), place, design, served));
    }

    /// An app's files were read: its call goes to the core, which says whether it may (`applet_may`).
    pub(super) fn applet_looked(&mut self, looked: Looked, window: &Window, cx: &mut Context<Self>) {
        let Looked { app, call, draft, repo, found } = looked;
        // Its page is another meanwhile, or in Design or out of it: what was read is not of what it is now.
        let same = self.web.applet_doc(call.pane, &call.ask.doc).is_some() && self.applet_draft_in(call.pane) == draft;
        let (uses, stamp, keeps) = match found {
            Ok(found) if same => found,
            Ok(_) => return self.applet_refused(&call, Refused::Unavailable),
            Err(why) => return self.applet_refused(&call, why),
        };
        let network = &mut self.applets.network;
        network.last += 1;
        let (n, pane) = (network.last, call.pane);
        let (host, writes) = (call.host.clone(), call.gh.as_ref().map_or(!call.request.method.reads(), |gh| gh.writes));
        network.waiting.insert(n, (app.clone(), call));
        let asks = Use { n, pane, app, host, writes, uses, stamp, draft, keeps, repo };
        self.dispatch(Action::AppletUse(asks), Origin::System, window, cx);
        cx.notify();
    }

    /// Each card drawn, to the log, once: one behind another in its pane was not asked yet.
    pub(super) fn applets_asked(&mut self) {
        let seen = self.applets.network.seen.get_mut();
        let new = |card: &&applets::grants::Card| {
            let of = card.calls.first().and_then(|n| seen.get_mut(&(card.pane, *n)));
            of.is_some_and(|(_, told)| !std::mem::replace(told, true))
        };
        for card in self.model.applets.cards.iter().filter(new).cloned().collect::<Vec<_>>() {
            self.applet_card_said(card, Did::Asked);
        }
    }

    fn applet_card_said(&mut self, card: applets::grants::Card, did: Did) {
        let who = self.applet_who(&card.app, Some(card.pane));
        self.applet_said(&who, &Said::Permission { host: card.line.host.clone(), line: Some(card.line), did });
    }

    fn applet_refused(&mut self, call: &Call, why: Refused) {
        self.applet_fetched(call, Err(why), 0, 0);
        self.web.applet_run(call.pane, &script(&call.ask, Err(why)));
    }

    /// A call is over: the log is told of one that failed, was refused or was slow.
    fn applet_fetched(&mut self, call: &Call, came: Result<u16, Refused>, ms: u64, bytes: usize) {
        let host = call.listed.then(|| call.host.clone());
        if let Some(said) = Said::fetch(host, call.gh.is_some(), came, ms, bytes) {
            self.applet_said(&call.who, &said);
        }
    }

    /// `Effect::AppletMay`: the request is made, or its page told why not.
    pub(crate) fn applet_may(&mut self, n: u64, may: Result<(), Refused>) {
        let Some((app, call)) = self.applets.network.waiting.remove(&n) else { return };
        self.applets_fetched();
        let running = &mut self.applets.network.running;
        let full = running.values().filter(|one| one.app == app).count() >= fetch::AT_ONCE;
        if let Err(why) = may.and(if full { Err(Refused::Busy) } else { Ok(()) }) {
            return self.applet_refused(&call, why);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (request, url, host, gh) = (call.request.clone(), call.url.clone(), call.host.clone(), call.gh.clone());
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

    /// `Effect::AppletStop`: `app`'s requests to `host` end now, unanswered by it.
    pub(crate) fn applet_stop(&mut self, app: &str, host: &str) {
        let taken = Said::Permission { host: host.into(), line: None, did: Did::TakenBack };
        self.applet_said(&self.applet_who(app, None), &taken);
        let ended = self.applets.network.running.extract_if(|_, one| one.app == app && one.call.host == host);
        let ended: Vec<Running> = ended.map(|(_, one)| one).collect();
        for Running { call, stop, .. } in ended {
            stop.store(true, SeqCst);
            self.applet_refused(&call, Refused::NotApproved);
        }
    }

    /// A button of `pane`'s card (`applet-<name>:<pane>`), clicked: it has no sneak label (`sneak::permission`).
    fn click_applet_card(&mut self, name: &str, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        let first = |card: &&applets::grants::Card| card.pane == pane;
        let card = self.model.applets.cards.iter().find(first);
        let Some((n, card)) = card.and_then(|card| Some((*card.calls.first()?, card.clone()))) else { return };
        let seen = self.applets.network.seen.borrow().get(&(pane, n)).copied();
        if seen.is_some_and(|(since, _)| since.elapsed() >= ARMED) {
            self.applets_asked();
            // × is no answer: neither yes nor no.
            let (allowed, did) = match name {
                "allow" => (Some(true), Did::Allowed),
                "block" => (Some(false), Did::Refused),
                _ => (None, Did::Later),
            };
            self.dispatch(Action::AppletAnswer { pane, n, allowed }, self.input, window, cx);
            // Only the user's is taken: the card is then gone.
            if !self.model.applets.cards.iter().any(|card| card.calls.first() == Some(&n)) {
                self.applet_card_said(card, did);
            }
            cx.notify();
        }
    }

    /// The user's press in `pane`'s page, before the page hears it: an app may ask again for what they put off.
    pub(crate) fn applet_pressed(&mut self, pane: PaneId, window: &Window, cx: &mut Context<Self>) {
        // While a picture is annotated the page gets no press (`web_body`).
        let heard = self.input == Origin::User && self.model.annotated().is_none();
        if heard && self.model.applets.put_off(pane) {
            self.dispatch(Action::AppletClicked { pane }, self.input, window, cx);
        }
    }

    /// `pane`'s oldest card, over the top of its app. It takes no key: ↵ typed for the app answers nothing.
    pub(crate) fn render_applet_card(&self, pane: PaneId, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let cards = &self.model.applets.cards;
        let card = cards.iter().find(|card| card.pane == pane)?;
        let n = *card.calls.first()?;
        let mut seen = self.applets.network.seen.borrow_mut();
        seen.retain(|(of, n), _| cards.iter().any(|card| card.pane == *of && card.calls.first() == Some(n)));
        seen.entry((pane, n)).or_insert_with(|| (Instant::now(), false));
        let mark = |name: &str| self.controls.mark(format!("applet-{name}:{pane}"));
        let click = |name: &'static str| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                this.click_applet_card(name, pane, window, cx);
            })
        };
        let button = |id: &'static str, name: &'static str, look: ui::Button| {
            let action = ui::dialog::action(id, look, &[], ui::State::Rest);
            action.child(mark(name)).on_click(click(name)).into_any_element()
        };
        let close = ui::dialog::close("applet-later", ui::State::Rest).child(mark("later")).on_click(click("later"));
        let block = button("applet-block", "block", ui::Button::Secondary("Block".into()));
        let allow = button("applet-allow", "allow", ui::Button::Primary("Allow".into()));
        let actions = ui::dialog::actions(None, None, vec![block, allow]);
        let title = card.title(self.model.applets.name(&card.app));
        let words = card.consequence();
        let card = ui::dialog::frame(ui::dialog::QUESTION, title, Some(words.into()), close, None, actions);
        let place = div().absolute().top_0().left_0().w_full().p(px(theme::SPACE_2)).flex();
        Some(place.child(card.max_w_full().occlude()))
    }

    /// Test runs only: the cards up, by pane and line, and where Allow is drawn.
    pub(super) fn applet_cards_json(&self) -> serde_json::Value {
        let card = |card: &applets::grants::Card| {
            let allow = self.controls.bounds(&format!("applet-allow:{}", card.pane)).map(crate::rect);
            serde_json::json!({ "pane": card.pane, "asks": card.line.words(), "allow": allow })
        };
        self.model.applets.cards.iter().map(card).collect()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Whether an app at `place`, its page `served`, may go on to be asked for: then whether it already keeps something.
    pub(crate) fn looked(place: &Place, design: Option<Listed>, served: Option<&[u8]>, bound: &Bound) -> Option<bool> {
        let ask = r#"{"token":"0123456789abcdef","id":1,"op":"fetch","value":"{\"url\":\"https://a.example.com/\",\"method\":\"GET\",\"headers\":[]}"}"#;
        let ask = applets::ask(ask).unwrap();
        let Ok(applets::Call::Fetch(request)) = ask.call.clone() else { panic!("{ask:?}") };
        let who = Who { app: "1a2b3c4d".into(), draft: false, repo: false };
        let call = Call::new(who, 1, ask, request).unwrap();
        call.look("a".into(), place, design, served.map(Arc::from), bound).found.ok().map(|(_, _, keeps)| keeps)
    }

    #[test]
    fn an_address_is_https_to_a_named_host_and_nothing_else() {
        let host = |url: &str| target(url).map(|(_, host)| host);
        assert_eq!(host("https://API.example.com/a?b#c").as_deref(), Some("api.example.com"));
        assert_eq!(target("https://api.example.com/a/../b?q=\"#c").unwrap().0, "https://api.example.com/b?q=%22");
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
